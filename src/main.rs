//! vkh 命令行。
//!
//! 退出码语义是稳定契约（历史 Python 脚本同码），调用方
//! （MoonPub / Hermes / 别的编辑器里的 agent）只需要看码，不需要解析人话：
//!
//! - `0` 命中且有成果 → 直接复用，不要重跑
//! - `1` 确实没有 → 才走生产流程
//! - `2` 参数 / 结构错误
//! - `3` 命中但缺文件，或有归档被 iCloud 收走 → 不要重跑，先同步或补齐

use clap::{Parser, Subcommand, ValueEnum};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vkh::collect::{
    Collected, collect, locate_path, match_entries, render_entry, render_human, verify,
};
use vkh::id::{normalize_url, source_id};
use vkh::vault::resolve_vault;

#[derive(Parser)]
#[command(
    name = "vkh",
    version,
    about = "视频知识库：查重 / 定位 / 归档（唯一事实源是 Obsidian vault）",
    long_about = None
)]
struct Cli {
    /// 覆盖 vault 根目录。默认 $OBSIDIAN_VAULT，其次从当前目录向上探测，最后用 iCloud 默认路径。
    #[arg(long, global = true, value_name = "DIR")]
    vault: Option<PathBuf>,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 查重：命中就直接复用，不要重跑
    Check {
        /// BV 号 / 视频链接 / 文章链接 / 标题关键词
        query: Option<String>,
        /// 列出全部已归档来源
        #[arg(long)]
        list: bool,
        /// 输出 JSON（给程序读）
        #[arg(long)]
        json: bool,
        /// 体检命中项的成果文件是否齐全
        #[arg(long = "check")]
        verify_hit: bool,
    },
    /// 列出全部已归档来源
    List {
        #[arg(long)]
        json: bool,
    },
    /// 定位某一类资料的绝对路径
    Locate {
        /// BV 号 / 视频链接 / 标题关键词
        query: String,
        /// 只输出某一类资料
        #[arg(long, value_enum)]
        path: Option<Kind>,
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 体检：已归档的成果文件是否齐全可读
    Verify {
        #[arg(long)]
        json: bool,
    },
    /// 归档转写产物（transcript.txt 等）到 vault
    Archive {
        /// transcribe 产物目录
        workdir: PathBuf,
        /// 原视频 / 音频链接（用于提取 BV 号并登记来源）
        #[arg(long, default_value = "")]
        source: String,
        /// 标题（默认用目录名）
        #[arg(long, default_value = "")]
        title: String,
    },
    /// 把「先查重」规范注入编辑器全局记忆（幂等）
    InstallRules {
        #[arg(long = "globals")]
        globals: bool,
        #[arg(long)]
        scan: Option<String>,
        #[arg(long)]
        project: Vec<String>,
        #[arg(long, default_value = "2")]
        depth: usize,
        #[arg(long, default_value = "AGENTS.md,CLAUDE.md")]
        files: String,
        #[arg(long)]
        vault: Option<String>,
        #[arg(long = "dry-run")]
        dry_run: bool,
    },
    /// Intake：查重 + 分析 + 定范围（收到链接的第一条命令）
    Intake {
        /// 视频链接 / BV 号 / 文档链接 / 标题关键词
        query: String,
        #[arg(long)]
        vault: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        #[arg(long = "no-fetch")]
        no_fetch: bool,
    },
    /// 案例库：查判决 / 渲染 HTML
    Case {
        #[command(subcommand)]
        action: CaseCmd,
    },
    /// ASR 热词纠正：auto 级自动替换，review 级只报告
    Terms {
        /// 逐字稿文件
        input: PathBuf,
        /// 热词表 JSON（默认随二进制或 vault）
        #[arg(long)]
        terms: Option<PathBuf>,
        /// 追加/覆盖的自定义热词表
        #[arg(long)]
        extra: Option<PathBuf>,
        /// 写回原文件（默认只报告）
        #[arg(long = "inplace")]
        inplace: bool,
        /// 命中体检报告写成 JSON
        #[arg(long)]
        report: Option<PathBuf>,
        /// 只报告，不自动替换（调试用）
        #[arg(long = "no-auto")]
        no_auto: bool,
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 检查 yt-dlp 元信息，推荐最小音轨与低清视频流
    Meta { file: PathBuf },
    /// ffmpeg 抽帧：<video> <out-dir> <t1> [t2 ...]
    Frames {
        video: PathBuf,
        out_dir: PathBuf,
        times: Vec<String>,
    },
    /// tesseract 幻灯片 OCR：<帧目录> [输出文件]
    Ocr { dir: PathBuf, out: Option<PathBuf> },
    /// 打印归一化 ID（调试 / 集成用）
    Id { query: String },
    /// 打印归一化 URL（调试 / 集成用）
    Url { url: String },
}

#[derive(Subcommand)]
enum CaseCmd {
    /// 查案例：这个项目判过同类问题吗
    Query {
        /// 关键词
        query: Option<String>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        pattern: Option<String>,
        #[arg(long = "all")]
        all: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        vault: Option<PathBuf>,
    },
    /// 渲染案例库成单文件 HTML
    Render {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "案例库")]
        title: String,
        #[arg(long)]
        vault: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Transcript,
    Notes,
    Attachments,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Transcript => "transcript",
            Kind::Notes => "notes",
            Kind::Attachments => "attachments",
        }
    }
}

/// install-rules 子命令用的默认 vault 字面量（历史 Python 脚本 DEFAULT_VAULT 同值）。
const DEFAULT_VAULT_PLACEHOLDER: &str =
    "~/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain";

fn main() -> ExitCode {
    let cli = Cli::parse();
    let vault = resolve_vault(cli.vault.as_deref());

    match cli.cmd {
        Cmd::Check {
            query,
            list,
            json,
            verify_hit,
        } => run_check(&vault, query.as_deref(), list, json, verify_hit),
        Cmd::List { json } => run_check(&vault, None, true, json, false),
        Cmd::Locate { query, path, json } => run_locate(&vault, &query, path, json),
        Cmd::Verify { json } => run_verify(&vault, json),
        Cmd::Archive {
            workdir,
            source,
            title,
        } => run_archive(&vault, &workdir, &source, &title),
        Cmd::InstallRules {
            globals,
            scan,
            project,
            depth,
            files,
            vault: v_opt,
            dry_run,
        } => {
            let v = v_opt.unwrap_or_else(|| DEFAULT_VAULT_PLACEHOLDER.to_string());
            let file_list: Vec<String> = files
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let opts = vkh::rules::InstallOptions {
                globals,
                scan: scan.as_deref(),
                projects: &project,
                depth,
                files: &file_list,
                vault: &v,
                dry_run,
            };
            match vkh::rules::run(&opts) {
                Ok(s) => {
                    println!("{s}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Intake {
            query,
            vault: override_vault,
            json,
            no_fetch,
        } => {
            let v = override_vault
                .map(|p| resolve_vault(Some(p.as_path())))
                .unwrap_or_else(|| vault.to_path_buf());
            let opts = vkh::intake::IntakeOptions {
                query: &query,
                vault: &v,
                json,
                no_fetch,
            };
            let (code, out) = vkh::intake::run(&opts);
            if json {
                if let Some(o) = out {
                    println!("{}", serde_json::to_string(&o).unwrap_or_default());
                }
            } else if let Some(o) = &out {
                vkh::intake::print_human(code, o);
            }
            ExitCode::from(code)
        }
        Cmd::Case { action } => run_case(&vault, action),
        Cmd::Terms {
            input,
            terms,
            extra,
            inplace,
            report,
            no_auto,
            json,
        } => run_terms(
            &input,
            terms.as_deref(),
            extra.as_deref(),
            inplace,
            report.as_deref(),
            no_auto,
            json,
        ),
        Cmd::Meta { file } => match vkh::tools::inspect_meta(&file) {
            Ok(s) => {
                print!("{s}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        },
        Cmd::Frames {
            video,
            out_dir,
            times,
        } => match vkh::tools::extract_frames(&video, &out_dir, &times) {
            Ok(lines) => {
                for l in lines {
                    println!("{l}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        },
        Cmd::Ocr { dir, out } => match vkh::tools::ocr_slides(&dir, out.as_deref()) {
            Ok(s) => {
                println!("{s}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        },
        Cmd::Id { query } => {
            println!("{}", source_id(&query));
            ExitCode::SUCCESS
        }
        Cmd::Url { url } => {
            println!("{}", normalize_url(&url));
            ExitCode::SUCCESS
        }
    }
}

/// 统一的告警：被 iCloud 收走的文件不是「不存在」，必须说清楚。
fn warn(c: &Collected) {
    if !c.dataless.is_empty() {
        eprintln!(
            "⚠ {} 个归档文件被 iCloud 收走（不是不存在，不要重跑）:",
            c.dataless.len()
        );
        for rel in c.dataless.iter().take(10) {
            eprintln!("    - {rel}");
        }
        if c.dataless.len() > 10 {
            eprintln!("    ...另有 {}", c.dataless.len() - 10);
        }
    }
    for err in &c.errors {
        eprintln!("⚠ {err}");
    }
}

/// 序列化：1 条给对象、多条给数组（与旧脚本 `--json` 的形态一致）。
fn print_json<T: serde::Serialize>(payload: &[T]) -> Result<(), serde_json::Error> {
    let value = if payload.len() == 1 {
        serde_json::to_value(&payload[0])?
    } else {
        serde_json::to_value(payload)?
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

fn run_check(
    vault: &Path,
    query: Option<&str>,
    list: bool,
    json: bool,
    verify_hit: bool,
) -> ExitCode {
    let c = collect(vault);
    warn(&c);

    let found: Vec<&vkh::collect::Entry> = if list {
        c.entries.iter().collect()
    } else {
        match query {
            Some(q) if !q.trim().is_empty() => match_entries(&c.entries, q),
            _ => {
                eprintln!("请提供链接 / BV号 / 标题关键词，或用 --list");
                return ExitCode::from(2);
            }
        }
    };

    if found.is_empty() {
        let label = query.unwrap_or("(空)");
        // `--json` 时 stdout 必须是可解析 JSON：调用方即使拿到退出码 1，
        // 也要能读到「有无被 iCloud 收走的归档」再决定是同步还是生产。
        // 人话提示一律走 stderr，保持 stdout 只给机器读。
        if json {
            let payload = serde_json::json!({
                "found": false,
                "query": label,
                "dataless": c.dataless,
                "hint": if c.dataless.is_empty() {
                    "no archived result; safe to start production"
                } else {
                    "some archives are iCloud-only; sync vault before reprocessing"
                }
            });
            if let Err(e) = serde_json::to_writer(std::io::stdout(), &payload) {
                eprintln!("JSON 序列化失败: {e}");
                return ExitCode::from(2);
            }
            println!();
        }
        eprintln!("未找到已归档成果: {label}");
        if !c.dataless.is_empty() {
            eprintln!(
                "注：有 {} 个归档文件被 iCloud 收走、未纳入本次扫描。\n  \
                 · 若这条你之前处理过 → 先在本机同步 vault 再查一次，避免重复转写；\n  \
                 · 若是新视频 → 可直接走生产流程。",
                c.dataless.len()
            );
        }
        eprintln!("→ 走生产流程；产出后归档到 vault，下次这里就能查到。");
        return ExitCode::from(1);
    }

    if verify_hit {
        let owned: Vec<vkh::collect::Entry> = found.iter().map(|e| (*e).clone()).collect();
        let (bad, _) = verify(vault, &owned);
        if !bad.is_empty() || !c.dataless.is_empty() {
            eprintln!("体检未通过：");
            for item in &bad {
                eprintln!("  {item}");
            }
            return ExitCode::from(3);
        }
        println!("命中 {} 条，成果文件齐全可读", found.len());
        return ExitCode::SUCCESS;
    }

    if json {
        let payload: Vec<_> = found.iter().map(|e| render_entry(vault, e)).collect();
        if let Err(e) = print_json(&payload) {
            eprintln!("JSON 序列化失败: {e}");
            return ExitCode::from(2);
        }
    } else {
        for (i, e) in found.iter().enumerate() {
            if i > 0 {
                println!();
            }
            println!("{}", render_human(vault, e));
        }
    }
    ExitCode::SUCCESS
}

fn run_locate(vault: &Path, query: &str, kind: Option<Kind>, json: bool) -> ExitCode {
    let c = collect(vault);
    warn(&c);

    let found = match_entries(&c.entries, query);
    if found.is_empty() {
        if !c.dataless.is_empty() {
            eprintln!(
                "当前无法确认是否已有资料：有 {} 条被 iCloud 收走。\n先在本机同步 vault 再查，不要重新下载或转写。",
                c.dataless.len()
            );
            return ExitCode::from(3);
        }
        eprintln!("未找到已归档资料: {query}");
        eprintln!("如需新增，走完整流程；归档后现场扫描会自动收录，无需维护索引");
        return ExitCode::from(1);
    }

    if json {
        let payload: Vec<_> = found.iter().map(|e| render_entry(vault, e)).collect();
        if let Err(e) = print_json(&payload) {
            eprintln!("JSON 序列化失败: {e}");
            return ExitCode::from(2);
        }
        return ExitCode::SUCCESS;
    }

    if let Some(k) = kind {
        if found.len() > 1 {
            eprintln!(
                "注意：匹配到 {} 条，下面会输出多行，脚本请改用完整 BV 号",
                found.len()
            );
        }
        let mut missing = Vec::new();
        for e in &found {
            match locate_path(vault, e, k.as_str()) {
                Some(p) => println!("{}", p.display()),
                None => missing.push(e.id.clone()),
            }
        }
        if !missing.is_empty() {
            eprintln!(
                "这些条目没有 {} 这一类资料: {}",
                k.as_str(),
                missing.join(", ")
            );
            return ExitCode::from(3);
        }
        return ExitCode::SUCCESS;
    }

    for (i, e) in found.iter().enumerate() {
        if i > 0 {
            println!();
        }
        println!("{}", render_human(vault, e));
    }
    ExitCode::SUCCESS
}

fn run_verify(vault: &Path, json: bool) -> ExitCode {
    let c = collect(vault);
    warn(&c);
    let (bad, total) = verify(vault, &c.entries);
    let ok = bad.is_empty() && c.dataless.is_empty();

    if json {
        let payload = serde_json::json!({
            "ok": ok,
            "entries": c.entries.len(),
            "files": total,
            "problems": bad,
            "dataless": c.dataless,
            "errors": c.errors,
        });
        if let Ok(s) = serde_json::to_string_pretty(&payload) {
            println!("{s}");
        }
        return if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        };
    }

    if !ok || !c.errors.is_empty() {
        eprintln!("体检未通过：");
        for item in &bad {
            eprintln!("  {item}");
        }
        for rel in &c.dataless {
            eprintln!("  iCloud 未落地 → {rel}");
        }
        eprintln!(
            "\n修法：在本机打开 Obsidian 等文件下载完，或补齐缺失文件后重试。\n      \
             资料已在 vault，不要重新下载视频或重新转写。"
        );
        return ExitCode::from(3);
    }

    println!(
        "全部 {} 条、{} 项资料齐全，清单与笔记一致",
        c.entries.len(),
        total
    );
    ExitCode::SUCCESS
}

fn run_archive(vault: &Path, workdir: &Path, source: &str, title: &str) -> ExitCode {
    match vkh::archive::archive(workdir, source, title, vault) {
        Ok(a) => {
            println!("已归档: {}", a.target.display());
            println!("  文件: {}", a.copied.join(", "));
            println!(
                "  来源: {}",
                if a.source.is_empty() {
                    "（未登记，建议传 --source）".to_string()
                } else {
                    a.source
                }
            );
            println!("下次在任意项目跑 `vkh check` 即可查到，不要重复转写。");
            ExitCode::SUCCESS
        }
        Err(e @ vkh::archive::ArchiveError::MissingTranscript(_)) => {
            eprintln!("{e}");
            ExitCode::from(3)
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

/// 热词纠正：默认只报告，--inplace 才写回；review 级词绝不自动替换。
fn run_terms(
    input: &Path,
    terms: Option<&Path>,
    extra: Option<&Path>,
    inplace: bool,
    report: Option<&Path>,
    no_auto: bool,
    json: bool,
) -> ExitCode {
    let terms_path = terms
        .map(|p| p.to_path_buf())
        .unwrap_or_else(vkh::tools::default_terms_path);
    let original = match std::fs::read_to_string(input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("读逐字稿失败 {}: {e}", input.display());
            return ExitCode::from(2);
        }
    };
    let r = match vkh::tools::apply_terms(&original, &terms_path, extra, no_auto) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };

    if json {
        let payload = serde_json::json!({
            "auto_hits": r.auto_hits,
            "review_hits": r.review_hits,
            "unused_auto": r.unused_auto,
            "changed": r.changed,
        });
        let _ = serde_json::to_writer(std::io::stdout(), &payload);
        println!();
    } else {
        println!(
            "[热词] 自动规则 {} 条，命中 {} 条：{:?}",
            r.auto_hits.len() + r.unused_auto.len(),
            r.auto_hits.len(),
            r.auto_hits
        );
        println!(
            "[热词] 待人工确认命中 {} 条：{:?}",
            r.review_hits.len(),
            r.review_hits
        );
        if !r.unused_auto.is_empty() {
            println!(
                "[热词体检] {}/{} 条自动规则未命中（可考虑删除或扩写）：{:?}",
                r.unused_auto.len(),
                r.unused_auto.len() + r.auto_hits.len(),
                r.unused_auto
            );
        }
        if !r.review_hits.is_empty() {
            println!(
                "[提示] review 命中处绝不自动改；请人工核对上下文后决定是否替换，拿不准标 [待确认]。"
            );
        }
    }

    if inplace && r.changed {
        if let Err(e) = std::fs::write(input, &r.corrected) {
            eprintln!("写回失败 {}: {e}", input.display());
            return ExitCode::from(2);
        }
        if !json {
            println!("[写入] 已更新 {}", input.display());
        }
    } else if !inplace && !json {
        println!("[ dry-run ] 未改动文件；加 --inplace 才写回。");
    }

    if let Some(p) = report {
        let payload = serde_json::json!({
            "auto_hits": r.auto_hits,
            "review_hits": r.review_hits,
            "unused_auto": r.unused_auto,
        });
        match serde_json::to_string_pretty(&payload) {
            Ok(s) => match std::fs::write(p, s) {
                Ok(_) => {
                    if !json {
                        println!("[报告] {}", p.display())
                    }
                }
                Err(e) => {
                    eprintln!("写报告失败: {e}");
                    return ExitCode::from(2);
                }
            },
            Err(e) => {
                eprintln!("报告序列化失败: {e}");
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::SUCCESS
}

/// 案例库：查询判决 / 渲染 HTML。
fn run_case(vault: &Path, action: CaseCmd) -> ExitCode {
    match action {
        CaseCmd::Query {
            query,
            project,
            pattern,
            all,
            json,
            vault: override_vault,
        } => {
            let v = override_vault
                .map(|p| resolve_vault(Some(p.as_path())))
                .unwrap_or_else(|| vault.to_path_buf());
            let c = vkh::cases::collect(&v);
            if !c.dataless.is_empty() {
                eprintln!(
                    "⚠ {} 个案例文件被 iCloud 收走，未纳入本次扫描:",
                    c.dataless.len()
                );
                for rel in c.dataless.iter().take(8) {
                    eprintln!("    - {rel}");
                }
            }
            if !(all || project.is_some() || pattern.is_some() || query.is_some()) {
                eprintln!("请给 --all / --project / --pattern / 关键词 之一");
                return ExitCode::from(2);
            }
            let filter = vkh::cases::CaseFilter {
                project,
                pattern,
                query,
                all,
            };
            let found = vkh::cases::filter(&c.cases, &filter);
            if json {
                // serde 已对 body 标 skip，直接序列化即可
                match serde_json::to_string_pretty(&found) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        eprintln!("JSON 序列化失败: {e}");
                        return ExitCode::from(2);
                    }
                }
            } else if !found.is_empty() {
                println!(
                    "有 {} 条先例 —— 先读判决，再决定要不要重开评估：\n",
                    found.len()
                );
                for (i, case) in found.iter().enumerate() {
                    if i > 0 {
                        println!();
                    }
                    println!("{}", vkh::cases::brief(case));
                }
            } else {
                eprintln!("没有先例 —— 可以自由评估，评估完记得写一条案例。");
            }
            if !found.is_empty() {
                ExitCode::SUCCESS
            } else if !c.dataless.is_empty() {
                eprintln!("注：有案例被 iCloud 收走，无法确认是否真的没有；先同步再查。");
                ExitCode::from(3)
            } else {
                ExitCode::from(1)
            }
        }
        CaseCmd::Render {
            project,
            out,
            title,
            vault: override_vault,
        } => {
            let v = override_vault
                .map(|p| resolve_vault(Some(p.as_path())))
                .unwrap_or_else(|| vault.to_path_buf());
            let c = vkh::cases::collect(&v);
            let cases: Vec<_> = match project {
                Some(p) => c
                    .cases
                    .into_iter()
                    .filter(|x| x.project.to_lowercase().contains(&p.to_lowercase()))
                    .collect(),
                None => c.cases,
            };
            if cases.is_empty() {
                eprintln!("案例库为空，无法生成页面。");
                if !c.dataless.is_empty() {
                    eprintln!(
                        "（另有 {} 个案例文件被 iCloud 收走，先同步）",
                        c.dataless.len()
                    );
                }
                return ExitCode::from(1);
            }
            let dest = out.unwrap_or_else(|| v.join("40-OUTPUTS/案例库/案例库.html"));
            if let Some(parent) = dest.parent()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                eprintln!("建输出目录失败: {e}");
                return ExitCode::from(2);
            }
            // 与 Python datetime.now().strftime("%Y-%m-%d %H:%M") 对齐：用本机本地时间。
            let now = match std::process::Command::new("date")
                .arg("+%Y-%m-%d %H:%M")
                .output()
            {
                Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
                Err(_) => String::new(),
            };
            let html = vkh::cases::render_html(&cases, &title, &now);
            if let Err(e) = std::fs::write(&dest, &html) {
                eprintln!("写 HTML 失败: {e}");
                return ExitCode::from(2);
            }
            let projects: std::collections::BTreeSet<_> =
                cases.iter().map(|x| &x.project).collect();
            println!("已生成: {}", dest.display());
            println!(
                "  案例 {} 条 · 项目 {} 个 · {} bytes",
                cases.len(),
                projects.len(),
                html.len()
            );
            if !c.dataless.is_empty() {
                eprintln!("  ⚠ 另有 {} 个案例未落地，未纳入页面", c.dataless.len());
            }
            ExitCode::SUCCESS
        }
    }
}
