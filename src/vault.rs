//! vault 定位、frontmatter 解析、iCloud 占位检测。
//!
//! 三个坑都在这层：
//! 1. **vault 不一定在当前目录**：Python 版靠「脚本所在位置向上两级」找，
//!    Rust 二进制会被挪走，所以改成「显式参数 > 环境变量 > 从 cwd 向上找特征目录 > 兜底」。
//! 2. **frontmatter 不是 YAML**：vault 里用的是极简 `key: value`，还有列表项。
//!    上完整 YAML 解析器会引入和 Python 版不一致的行为（比如把 `a: b: c` 解读成嵌套）。
//! 3. **iCloud 未落地文件不能直接读**：`st_size > 0 && st_blocks == 0` 的文件
//!    一读就卡几十秒。必须先 stat 判掉，否则整个扫描会因为一个文件超时。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 笔记目录：结构化成果的唯一入口。
pub const NOTES_DIR: &str = "20-WIKI/视频笔记";
/// 逐字稿目录。
pub const TRANSCRIPTS_DIR: &str = "10-RAW/视频逐字稿";
/// 音视频转写目录。
pub const AV_DIR: &str = "10-RAW/音视频转写";
/// 网页剪藏目录。
pub const CLIPPINGS_DIR: &str = "10-RAW/Clippings";
/// 文档蒸馏目录。
pub const DOCS_DIR: &str = "10-RAW/文档蒸馏";
/// 附件目录。
pub const ATTACH_DIR: &str = "Attachments/视频笔记";
/// 工具目录（判断「这个 vault 是不是那一个」的特征目录）。
const TOOLS_DIR: &str = "00-CONFIG/video-notes-tools";

/// frontmatter 的一个值：标量或列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FmValue {
    Scalar(String),
    List(Vec<String>),
}

impl FmValue {
    /// 取标量；列表返回 `None`（调用方要的 `pipeline` / `source` 这些都是标量）。
    pub fn as_str(&self) -> Option<&str> {
        match self {
            FmValue::Scalar(s) => Some(s.as_str()),
            FmValue::List(_) => None,
        }
    }
}

/// 极简 frontmatter：保持插入顺序，方便排查。
pub type Frontmatter = BTreeMap<String, FmValue>;

/// 定位 vault 根目录。
///
/// 优先级：`explicit` > `OBSIDIAN_VAULT` > 从当前目录向上找特征目录 > 默认 iCloud 路径。
/// 都找不到时返回默认路径（不报错）——由调用方在扫描时给出「找不到笔记目录」的明确错误。
pub fn resolve_vault(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return expand_home(p);
    }
    if let Ok(env) = std::env::var("OBSIDIAN_VAULT") {
        let trimmed = env.trim();
        if !trimmed.is_empty() {
            return expand_home(Path::new(trimmed));
        }
    }
    if let Some(found) = find_vault_from_cwd() {
        return found;
    }
    default_vault_path()
}

/// 默认 vault：iCloud 里的那个。
pub fn default_vault_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(format!(
        "{home}/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain"
    ))
}

/// 从当前目录逐级向上找，最多 6 层。
fn find_vault_from_cwd() -> Option<PathBuf> {
    let mut cur = std::env::current_dir().ok()?;
    for _ in 0..6 {
        if looks_like_vault(&cur) {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

/// 一个目录「像 vault」的判据：有工具目录，或已有笔记目录。
pub fn looks_like_vault(p: &Path) -> bool {
    p.join(TOOLS_DIR).is_dir() || p.join(NOTES_DIR).is_dir()
}

/// 把 `~/x` 展开成 `$HOME/x`。
pub fn expand_home(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        return PathBuf::from(format!("{home}/{rest}"));
    }
    if s == "~" {
        return PathBuf::from(std::env::var("HOME").unwrap_or_default());
    }
    p.to_path_buf()
}

/// iCloud 占位文件：有大小但没占磁盘块，说明只是「索引」，内容还在云上。
///
/// 直接读会卡几十秒超时，所以所有读取路径都必须先过这一道。
pub fn is_icloud_placeholder(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match std::fs::metadata(path) {
            Ok(m) => m.size() > 0 && m.blocks() == 0,
            Err(_) => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// 安全读取：返回 `(内容, 是否被 iCloud 收走)`。
///
/// 非 UTF-8 的文件不当作「被收走」——那是真错误，交给调用方的 errors 列表。
pub fn read_safe(path: &Path) -> (Option<String>, bool) {
    if is_icloud_placeholder(path) {
        return (None, true);
    }
    match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => (Some(text), false),
            Err(_) => (None, false),
        },
        Err(_) => (None, true),
    }
}

/// 解析 vault 笔记的极简 frontmatter。
///
/// 只认两种行：
/// - 标量：`^([A-Za-z_][\w-]*):\s*(.*)$`
/// - 列表项：`^\s+-\s+(.+)$`（挂在上一个空值 key 下面）
///
/// 刻意不引 YAML：vault 里的写法很稳定，而 YAML 的嵌套与类型推断会让两边分叉。
pub fn parse_frontmatter(text: &str) -> Frontmatter {
    let mut out = Frontmatter::new();
    if !text.starts_with("---") {
        return out;
    }
    let mut parts = text.splitn(3, "---");
    let _ = parts.next();
    let (Some(body), Some(_tail)) = (parts.next(), parts.next()) else {
        return out;
    };

    let key_re = regex::Regex::new(r"^([A-Za-z_][\w-]*):\s*(.*)$").expect("frontmatter key 正则");
    let item_re = regex::Regex::new(r"^\s+-\s+(.+)$").expect("frontmatter 列表项正则");
    let mut list_key: Option<String> = None;

    for line in body.lines() {
        if let Some(c) = key_re.captures(line) {
            let key = c[1].to_string();
            let val = c[2].trim();
            if val.is_empty() {
                out.insert(key.clone(), FmValue::List(Vec::new()));
                list_key = Some(key);
            } else {
                out.insert(key, FmValue::Scalar(unquote(val)));
                list_key = None;
            }
            continue;
        }
        if let Some(c) = item_re.captures(line)
            && let Some(k) = list_key.as_ref()
            && let Some(FmValue::List(items)) = out.get_mut(k)
        {
            items.push(unquote(c[1].trim()));
        }
    }
    out
}

/// 去掉一层首尾引号，与 Python `val.strip("\"'")` 对齐。
fn unquote(v: &str) -> String {
    v.trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// 从 frontmatter 取标量字符串（缺失或为列表时给空串）。
pub fn fm_str<'a>(fm: &'a Frontmatter, key: &str) -> &'a str {
    fm.get(key).and_then(FmValue::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_reads_scalars() {
        let text =
            "---\ntitle: 一个视频\npipeline: video-to-project-notes\nraw: 10-RAW/x.md\n---\n正文\n";
        let fm = parse_frontmatter(text);
        assert_eq!(fm_str(&fm, "title"), "一个视频");
        assert_eq!(fm_str(&fm, "pipeline"), "video-to-project-notes");
        assert_eq!(fm_str(&fm, "raw"), "10-RAW/x.md");
    }

    #[test]
    fn frontmatter_strips_quotes() {
        let fm = parse_frontmatter("---\ntitle: \"带引号的标题\"\n---\n");
        assert_eq!(fm_str(&fm, "title"), "带引号的标题");
    }

    #[test]
    fn frontmatter_collects_list_items() {
        let text = "---\ntags:\n  - rust\n  - 视频\n---\n";
        let fm = parse_frontmatter(text);
        assert_eq!(
            fm.get("tags"),
            Some(&FmValue::List(vec!["rust".to_string(), "视频".to_string()]))
        );
    }

    #[test]
    fn frontmatter_requires_leading_fence() {
        assert!(parse_frontmatter("title: x\n").is_empty());
        assert!(parse_frontmatter("---\ntitle: x\n").is_empty());
    }

    #[test]
    fn frontmatter_survives_body_containing_dashes() {
        let text = "---\ntitle: x\n---\n正文 --- 中间的双横线\n";
        let fm = parse_frontmatter(text);
        assert_eq!(fm_str(&fm, "title"), "x");
    }

    #[test]
    fn expand_home_resolves_tilde() {
        let home = std::env::var("HOME").unwrap_or_default();
        assert_eq!(
            expand_home(Path::new("~/vault")),
            PathBuf::from(format!("{home}/vault"))
        );
        assert_eq!(expand_home(Path::new("~")), PathBuf::from(home));
        assert_eq!(expand_home(Path::new("/abs/x")), PathBuf::from("/abs/x"));
    }

    #[test]
    fn missing_file_is_not_dataless() {
        assert!(!is_icloud_placeholder(Path::new("/definitely/not/here.md")));
    }
}
