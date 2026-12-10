//! vkh 命令行。
//!
//! 退出码语义与 Python 正本完全一致，调用方（MoonPub / Hermes / 别的编辑器里的 agent）
//! 只需要看码，不需要解析人话：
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
    /// 打印归一化 ID（调试 / 集成用）
    Id { query: String },
    /// 打印归一化 URL（调试 / 集成用）
    Url { url: String },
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

/// 序列化：1 条给对象、多条给数组（与正本 `--json` 的形态一致）。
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
        // 人话提示一律走 stderr，保持与 Python 正本一致。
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
