//! Intake：拿到链接后的「查重 → 分析 → 定范围」一条命令。
//!
//! 等价移植 `intake.py`。vkh check 负责查重（本模块直接调内部函数，不再起子进程）；
//! 未命中时用 yt-dlp 拉元信息，按客观指标（时长/字幕/合集）给档位与抽帧范围建议。
//! 视频走视频档，文档/文章/仓库走文档档（不调 yt-dlp）。
//!
//! 退出码：0 已处理 / 1 新来源（已给建议）/ 2 参数错 / 3 命中但缺文件。

use crate::collect::{collect, match_entries, render_entry};
use crate::id::BV_RE;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

/// 文档来源：不转写，抓正文 → 蒸馏 → 归档 → 案例。
fn advise_document() -> Value {
    json!({
        "kind": "document",
        "suggested_tier": "文档档",
        "fetch_hint": "先抓正文：Web Clipper / Firecrawl / curl；免费手段抓不到再考虑付费解析",
        "scope_hint": "蒸馏三件套：核心论点 → 可迁移模式 → 对当前项目的具体改动（不采纳也要写理由）",
        "archive_hint": "归档到 10-RAW/文档蒸馏/<source_id>/，meta.json 必须带 source，否则下次查不到",
        "case_hint": "落地后写案例到 20-WIKI/案例库/<项目>/，别的项目先查案例再决定要不要重跑",
    })
}

fn is_video_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    [
        "bilibili.com",
        "b23.tv",
        "youtube.com",
        "youtu.be",
        "douyin.com",
        "v.douyin",
        "tiktok.com",
    ]
    .iter()
    .any(|h| lower.contains(h))
}

fn find_ytdlp() -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let managed = format!("{home}/.workbuddy/binaries/python/envs/default/bin/yt-dlp");
    if std::path::Path::new(&managed).exists() {
        return Some(managed);
    }
    // 退回 PATH：which yt-dlp
    let out = Command::new("sh")
        .arg("-c")
        .arg("command -v yt-dlp")
        .output()
        .ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// 拉元信息：清掉代理环境变量（B站国内直连），与旧脚本一致。
fn fetch_meta(url: &str, ytdlp: &str) -> Option<Value> {
    let out = Command::new(ytdlp)
        .args([
            "--dump-single-json",
            "--no-playlist",
            "--skip-download",
            "--no-update",
            url,
        ])
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

fn has_subtitle(meta: &Value) -> bool {
    ["subtitles", "automatic_captions", "requested_subtitles"]
        .iter()
        .any(|k| {
            meta.get(k)
                .and_then(Value::as_object)
                .is_some_and(|o| !o.is_empty())
        })
}

fn advise(meta: &Value) -> Value {
    // yt-dlp 的 duration 可能是整数也可能是浮点（如 210.0），用 as_f64 兼容两种。
    let dur = meta.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
    let minutes = (dur / 60.0 * 10.0).round() / 10.0;
    let subs = has_subtitle(meta);
    let entries = meta.get("entries").and_then(Value::as_array);
    let (tier, scope) = if let Some(es) = entries {
        (
            "playlist".to_string(),
            format!("合集共 {} 集——先和用户确认处理哪几集，别默认全量", es.len()),
        )
    } else if minutes >= 20.0 {
        (
            "完整档".to_string(),
            "长内容：只抽讲者提到图/架构/数据的时间点，不逐页扫".to_string(),
        )
    } else if minutes >= 8.0 {
        (
            "看诉求".to_string(),
            "中等长度：用户说'提炼经验'走完整档，只说'总结'走快速档".to_string(),
        )
    } else {
        (
            "快速档".to_string(),
            "短内容：转写 + 结构化总结即可，抽帧收益低".to_string(),
        )
    };
    let frame_hint = if dur >= 600.0 {
        "按讲者提示的时间点抽帧，抽完逐张读图核对；口播数字与幻灯片冲突时以图为准"
    } else {
        "短内容可只抽 3-5 帧确认关键结论"
    };
    json!({
        "duration_minutes": minutes,
        "has_subtitle": subs,
        "subtitle_hint": if subs { "有字幕：先抓字幕，可省掉整轮 ASR" } else { "无字幕：必须 ASR，用受管 venv 的 python" },
        "suggested_tier": tier,
        "scope_hint": scope,
        "frame_points_hint": frame_hint,
    })
}

pub struct IntakeOptions<'a> {
    pub query: &'a str,
    pub vault: &'a Path,
    pub json: bool,
    pub no_fetch: bool,
}

/// 执行 intake。返回 (退出码, JSON 输出)；人话输出直接打印到 stdout/stderr。
pub fn run(opts: &IntakeOptions<'_>) -> (u8, Option<Value>) {
    let c = collect(opts.vault);
    let found = match_entries(&c.entries, opts.query);

    if !found.is_empty() {
        // 命中：检查文件是否齐全（verify 语义：dataless 或缺路径 → 3）
        let bad = found.iter().any(|e| {
            e.files.iter().any(|f| {
                let p = opts.vault.join(&f.path);
                !p.exists() || crate::vault::is_icloud_placeholder(&p)
            })
        });
        // 与历史 check_video.py --json / vkh check --json 同形：1 条给对象，多条给数组。
        let rendered: Vec<_> = found.iter().map(|e| render_entry(opts.vault, e)).collect();
        let existing = if rendered.len() == 1 {
            json!(rendered[0])
        } else {
            json!(rendered)
        };
        if bad {
            let out = json!({
                "query": opts.query,
                "vault": opts.vault.to_string_lossy(),
                "check_exit": 3,
                "decision": "incomplete",
                "action": "已处理但缺文件（多为 iCloud 未同步），先同步，不要重跑",
                "existing": existing,
            });
            return (3, Some(out));
        }
        let out = json!({
            "query": opts.query,
            "vault": opts.vault.to_string_lossy(),
            "check_exit": 0,
            "decision": "already-processed",
            "action": "直接读已有成果，不要下载/转写/抽帧",
            "existing": existing,
        });
        return (0, Some(out));
    }

    let mut out = json!({
        "query": opts.query,
        "vault": opts.vault.to_string_lossy(),
        "check_exit": 1,
        "decision": "new",
    });

    if opts.no_fetch {
        out["action"] = json!("未处理过；已跳过元信息（--no-fetch），需要时再拉");
        return (1, Some(out));
    }

    // 构造 URL：直接给链接，或 BV 号拼 B站
    let url = if opts.query.starts_with("http") {
        Some(opts.query.to_string())
    } else {
        BV_RE
            .captures(opts.query)
            .map(|c| format!("https://www.bilibili.com/video/{}", &c[1]))
    };

    // 非视频平台 → 文档档
    if let Some(u) = &url
        && !is_video_url(u)
    {
        out["advice"] = advise_document();
        return (1, Some(out));
    }

    let ytdlp = match find_ytdlp() {
        Some(y) => y,
        None => {
            out["action"] = json!("未处理过；元信息未取到（无 yt-dlp 或非链接），按诉求定档");
            return (1, Some(out));
        }
    };
    if url.is_none() {
        out["action"] = json!("未处理过；元信息未取到（无 yt-dlp 或非链接），按诉求定档");
        return (1, Some(out));
    }

    let meta = match fetch_meta(url.as_deref().unwrap(), &ytdlp) {
        Some(m) => m,
        None => {
            out["action"] = json!("未处理过；元信息拉取失败（网络/代理/权限），按诉求定档");
            return (1, Some(out));
        }
    };
    let brief = json!({
        "title": meta.get("title"),
        "uploader": meta.get("uploader").or_else(|| meta.get("channel")),
        "upload_date": meta.get("upload_date"),
        "duration": meta.get("duration"),
        "view_count": meta.get("view_count"),
        "webpage_url": meta.get("webpage_url"),
        "is_playlist": meta.get("entries").and_then(Value::as_array).is_some_and(|e| !e.is_empty()),
    });
    out["meta"] = brief;
    out["advice"] = advise(&meta);
    (1, Some(out))
}

/// 打印人话输出（与旧脚本 format 对齐）。
pub fn print_human(code: u8, out: &Value) {
    match code {
        0 => {
            println!("已处理过 —— 直接用，不要重跑\n");
            if let Some(existing) = out.get("existing") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(existing).unwrap_or_default()
                );
            }
        }
        3 => {
            eprintln!("命中但缺文件 —— 先同步 vault，不要重跑");
        }
        _ => {
            if let Some(advice) = out.get("advice") {
                let kind = advice.get("kind").and_then(Value::as_str).unwrap_or("");
                if kind == "document" {
                    println!("未处理过 —— 文档来源，按文档档处理\n");
                    let g = |k: &str| advice.get(k).and_then(Value::as_str).unwrap_or("");
                    println!("  抓取    {}", g("fetch_hint"));
                    println!("  蒸馏    {}", g("scope_hint"));
                    println!("  归档    {}", g("archive_hint"));
                    println!("  案例    {}", g("case_hint"));
                    println!("\n  下一步：抓正文 → 蒸馏 → 归档 → 写案例；中间件不留。");
                } else {
                    let meta = out.get("meta");
                    let g = |k: &str| {
                        meta.and_then(|m| m.get(k))
                            .and_then(Value::as_str)
                            .unwrap_or("?")
                    };
                    let gs = |k: &str| advice.get(k).and_then(Value::as_str).unwrap_or("");
                    let mins = advice
                        .get("duration_minutes")
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "?".into());
                    println!("未处理过 —— 新视频，可以开工\n");
                    println!("  标题    {}", g("title"));
                    println!("  UP 主   {}", g("uploader"));
                    println!("  时长    {mins} 分钟");
                    println!("  字幕    {}", gs("subtitle_hint"));
                    println!("  建议档  {}", gs("suggested_tier"));
                    println!("  范围    {}", gs("scope_hint"));
                    println!("  抽帧    {}", gs("frame_points_hint"));
                    println!(
                        "\n  下一步：按上面范围生产；完成后归档并清理中间件（只留逐字稿/笔记/被引用的帧）。"
                    );
                }
            } else if let Some(action) = out.get("action").and_then(Value::as_str) {
                println!("{action}");
            }
        }
    }
}
