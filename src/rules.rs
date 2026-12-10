//! 把「先查重」约定注入各编辑器全局记忆（幂等标记块）。
//!
//! 等价移植 `install_video_rules.py`。这是"换窗口不重复"的最后一环：
//! 编辑器的 AI 读的是自己的 CLAUDE.md / AGENTS.md，不读 vault，所以规范必须注入过去。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const BEGIN: &str = "<!-- video-kb:begin -->";
pub const END: &str = "<!-- video-kb:end -->";

const GLOBAL_TARGETS: &[&str] = &[
    "~/.claude/CLAUDE.md",
    "~/.codex/AGENTS.md",
    "~/.codeium/windsurf/memories/global_rules.md",
];

/// 注入的规范块。全部用 vkh，不残留任何 Python 命令——Python 实现会被删除。
pub fn snippet(vault: &str) -> String {
    format!(
        r#"{begin}
## 视频 / 文章 / 仓库：先查重，再动手

用户丢来**视频链接、音频文件、公众号/博客文章、GitHub 仓库**，或要求"转写 / 总结 / 吸收 / 提炼 / 看看这个能不能用到项目里"时，
第一件事是**查重，不是下载**。查重第一命令是 `vkh`（Rust 单二进制，~2ms，任意工作目录可调用；
完整规范在 `{vault}/00-CONFIG/video-notes-tools/AGENTS.md`）：

```bash
vkh check "<任意链接 / BV号 / 标题关键词>"      # 命中退出 0；新来源退出 1；缺文件退出 3
vkh check "<链接>" --json                       # 未命中也返回合法 JSON（found:false + dataless 清单）
```

`vkh` 在 `~/.local/bin/vkh`（源码 `~/Code/Rust/vkh`）。没有就先 `cd ~/Code/Rust/vkh && cargo build --release && cp target/release/vkh ~/.local/bin/`。
查重命中就直接读返回路径，**不要重新下载/转写/抽帧**——换窗口、换项目都不重跑，靠的是这条命令现场扫 vault，不是会话记忆。
未命中（退出码 1）再跑 `vkh intake "<链接>"` 拉元信息、定档位与范围。

| 码 | 动作 |
| --- | --- |
| 0 | 已做过 → 直接读返回路径用，不下载 / 不转写 / 不抽帧 |
| 1 | 确实没有 → 跑 `vkh intake` 定档生产（视频档 / 文档档自动分流） |
| 3 | 已做但缺文件（多为 iCloud 未同步）→ **不要重跑**，先同步 vault |

视频转写引擎不在系统 PATH，用 `~/.workbuddy/binaries/python/envs/default/bin/python`，
否则 `ModuleNotFoundError: faster_whisper`。文档不转写，直接抓正文蒸馏。

落地后要写案例：`vkh case query --project <项目>` 查先例，判决（采纳/部分采纳/拒绝）写进 `20-WIKI/案例库/`。

委派前再判一次 AI 能力前沿：查重 / 抽帧 / OCR / 对账 / 渲染这类结构化任务可直接自动化；
是否采纳、是否改规则、是否进入新场景这类判断任务，AI 只给候选和证据，**人做最终判决**（半人马模式）。
赛博格式高频共创只用于前沿内开放式创新，且要限时、留痕、事后人审；AI 表达越流畅，越不能当成“无需复核”。
{end}"#,
        begin = BEGIN,
        end = END,
        vault = vault.trim_end_matches('/')
    )
}

/// 展开 ~ 为 HOME（不依赖 dirs crate）。
pub fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(p)
    }
}

/// 幂等写入：有标记块就替换，没有就追加/新建。返回动作描述。
pub fn upsert(path: &Path, snippet: &str, dry_run: bool) -> String {
    // 文件不存在时视作空内容（与历史 Python 脚本 `if path.exists()` 同义），才能新建。
    let original = if !path.exists() {
        String::new()
    } else {
        match fs::read_to_string(path) {
            Ok(s) => s,
            Err(_) => return "skipped (读取失败)".to_string(),
        }
    };
    let new_text = if original.contains(BEGIN) && original.contains(END) {
        let head = original.split_once(BEGIN).map(|x| x.0).unwrap_or("");
        let tail = original.split_once(END).map(|x| x.1).unwrap_or("");
        format!("{}{}{}", head, snippet.trim_end(), tail)
    } else if !original.trim().is_empty() {
        format!("{}\n\n{}", original.trim_end(), snippet)
    } else {
        snippet.to_string()
    };
    if new_text == original {
        return "unchanged".to_string();
    }
    if !dry_run {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::write(path, &new_text).is_err() {
            return "skipped (写入失败)".to_string();
        }
    }
    if original.contains(BEGIN) {
        "replaced".to_string()
    } else if original.trim().is_empty() {
        "created".to_string()
    } else {
        "appended".to_string()
    }
}

/// 扫描 root 下的项目根（默认最深两层），跳过第三方/构建目录。
pub fn find_projects(
    root: &Path,
    files: &[String],
    max_depth: usize,
) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let mut found = Vec::new();
    let skip = [
        ".git",
        "node_modules",
        "target",
        "dist",
        "build",
        ".venv",
        "venv",
        "__pycache__",
        ".next",
        "vendor",
        ".worktrees",
        "lib",
        "libs",
        "third_party",
        "thirdparty",
        ".cache",
    ];
    fn walk(
        dir: &Path,
        root: &Path,
        files: &[String],
        max_depth: usize,
        skip: &[&str],
        found: &mut Vec<(PathBuf, Vec<PathBuf>)>,
    ) {
        let depth = dir
            .strip_prefix(root)
            .map(|p| p.components().count())
            .unwrap_or(0);
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut subdirs = Vec::new();
        let mut hits = Vec::new();
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
                if skip.contains(&name) || name.starts_with('.') {
                    continue;
                }
                subdirs.push(p);
            } else if let Some(name) = p.file_name().and_then(|x| x.to_str())
                && files.iter().any(|f| f == name)
            {
                hits.push(p);
            }
        }
        if !hits.is_empty() {
            found.push((dir.to_path_buf(), hits));
        }
        if depth < max_depth {
            subdirs.sort();
            for d in subdirs {
                walk(&d, root, files, max_depth, skip, found);
            }
        }
    }
    walk(root, root, files, max_depth, &skip, &mut found);
    found
}

pub struct InstallOptions<'a> {
    pub globals: bool,
    pub scan: Option<&'a str>,
    pub projects: &'a [String],
    pub depth: usize,
    pub files: &'a [String],
    pub vault: &'a str,
    pub dry_run: bool,
}

pub fn run(opts: &InstallOptions<'_>) -> Result<String, String> {
    let snip = snippet(opts.vault);
    let mut targets: Vec<PathBuf> = Vec::new();
    let mut lines = Vec::new();

    if opts.globals {
        for raw in GLOBAL_TARGETS {
            let p = expand_home(raw);
            if p.parent().is_some_and(|x| x.exists()) {
                targets.push(p);
            } else {
                lines.push(format!("  跳过（编辑器未安装）: {raw}"));
            }
        }
    }
    if let Some(scan) = opts.scan {
        let root = expand_home(scan);
        for (_proj, hits) in find_projects(&root, opts.files, opts.depth) {
            targets.extend(hits);
        }
    }
    for proj in opts.projects {
        for f in opts.files {
            let p = expand_home(proj).join(f);
            if p.exists() {
                targets.push(p);
            } else {
                lines.push(format!("  跳过（不存在）: {}", p.display()));
            }
        }
    }
    if targets.is_empty() {
        return Err("没有找到目标文件。用 --project 指定项目，或检查 --files。".to_string());
    }
    lines.push(format!(
        "{}处理 {} 个文件：\n",
        if opts.dry_run { "[预览] " } else { "" },
        targets.len()
    ));
    targets.sort();
    targets.dedup();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for path in targets {
        let action = upsert(&path, &snip, opts.dry_run);
        let key = action.split(' ').next().unwrap_or("?").to_string();
        *counts.entry(key.clone()).or_default() += 1;
        let mark = match key.as_str() {
            "created" | "appended" => "+",
            "replaced" => "~",
            "unchanged" => "=",
            _ => "!",
        };
        let shown = path
            .strip_prefix(expand_home("~/"))
            .map(|p| format!("~/{}", p.display()))
            .unwrap_or_else(|_| path.display().to_string());
        lines.push(format!("  {mark} {action:<28} {shown}"));
    }
    lines.push(format!(
        "\n汇总: {}",
        counts
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    lines.push(if opts.dry_run {
        "（预览模式，未写入任何文件）".to_string()
    } else {
        "注入完成。标记块可重复运行替换，不会重复叠加。".to_string()
    });
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::{BEGIN, END, snippet, upsert};
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn upsert_is_idempotent_and_replaces_block() {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("vkh_rules_{}_{}.md", std::process::id(), n));
        let snip = snippet("/tmp/vault");
        assert_eq!(upsert(&path, &snip, false), "created");
        assert_eq!(upsert(&path, &snip, false), "unchanged");
        // 块外内容保留
        fs::write(&path, format!("前置\n{BEGIN}\n旧内容\n{END}\n后置\n")).unwrap();
        assert_eq!(upsert(&path, &snip, false), "replaced");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("前置\n"));
        assert!(text.trim_end().ends_with("后置"));
        assert!(text.matches(BEGIN).count() == 1);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn snippet_has_no_python_commands() {
        let s = snippet("/tmp/vault");
        assert!(!s.contains("python3 "), "注入的规范不能残留 Python 命令");
        assert!(s.contains("vkh check"));
        assert!(s.contains("vkh intake"));
        assert!(s.contains("vkh case query"));
        assert!(s.contains("能力前沿"));
        assert!(s.contains("半人马"));
    }
}
