//! 把转写产物归档进 vault，供跨项目查重。
//!
//! 转写脚本的产物默认落在当前项目目录，脱离 vault 后别的项目查不到。
//! 归档后 `vkh check` 在任意项目都能按 BV 号 / 标题命中，命中就直接复用。

use crate::id::BV_RE;
use crate::vault::AV_DIR;
use std::path::{Path, PathBuf};

/// 随归档一起复制的文件白名单。
const KEEP: [&str; 4] = [
    "transcript.txt",
    "transcript.srt",
    "review.txt",
    "meta.json",
];

/// 归档失败的原因（对应 Python 版的退出码）。
#[derive(Debug)]
pub enum ArchiveError {
    /// 产物目录不存在 / 不是目录 → 退出码 2
    BadWorkdir(PathBuf),
    /// 缺 transcript.txt → 退出码 3
    MissingTranscript(PathBuf),
    Io(std::io::Error),
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::BadWorkdir(p) => write!(f, "产物目录不存在: {}", p.display()),
            ArchiveError::MissingTranscript(p) => {
                write!(f, "缺 transcript.txt，不是有效转写产物: {}", p.display())
            }
            ArchiveError::Io(e) => write!(f, "IO 失败: {e}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

impl From<std::io::Error> for ArchiveError {
    fn from(e: std::io::Error) -> Self {
        ArchiveError::Io(e)
    }
}

/// 归档结果。
#[derive(Debug)]
pub struct Archived {
    pub target: PathBuf,
    pub copied: Vec<String>,
    pub source: String,
}

/// 从来源链接 / 目录名里挑一个稳定 ID：BV 优先，其次 slug。
pub fn pick_id(source: &str, workdir: &Path) -> String {
    if let Some(c) = BV_RE.captures(source) {
        return c[1].to_string();
    }
    let name = workdir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(c) = BV_RE.captures(&name) {
        return c[1].to_string();
    }
    // 去掉 `_转写` 后缀，把非 [字母数字汉字_-] 折成 '-'
    let stem = name.strip_suffix("_转写").unwrap_or(&name);
    let slug: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric()
                || c == '_'
                || c == '-'
                || ('\u{4e00}'..='\u{9fff}').contains(&c)
            {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "untitled".to_string()
    } else {
        slug
    }
}

/// 归档：复制白名单文件到 `<vault>/10-RAW/音视频转写/<id>/`，并补写 meta.json。
pub fn archive(
    workdir: &Path,
    source: &str,
    title: &str,
    vault: &Path,
) -> Result<Archived, ArchiveError> {
    if !workdir.is_dir() {
        return Err(ArchiveError::BadWorkdir(workdir.to_path_buf()));
    }
    if !workdir.join("transcript.txt").is_file() {
        return Err(ArchiveError::MissingTranscript(workdir.to_path_buf()));
    }

    let eid = pick_id(source, workdir);
    let target = vault.join(AV_DIR).join(&eid);
    std::fs::create_dir_all(&target)?;

    let mut copied = Vec::new();
    for name in KEEP {
        let src = workdir.join(name);
        if src.is_file() {
            std::fs::copy(&src, target.join(name))?;
            copied.push(name.to_string());
        }
    }

    // 补写来源信息——`vkh check` 靠它匹配，缺了就只能按标题猜
    let meta_path = target.join("meta.json");
    let mut meta: serde_json::Map<String, serde_json::Value> = if meta_path.is_file() {
        std::fs::read_to_string(&meta_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    } else {
        serde_json::Map::new()
    };

    let existing_source = meta
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let existing_title = meta
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let dir_name = workdir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let final_source = if source.is_empty() {
        existing_source
    } else {
        source.to_string()
    };
    let final_title = if !title.is_empty() {
        title.to_string()
    } else if !existing_title.is_empty() {
        existing_title
    } else {
        dir_name
    };

    meta.insert(
        "source".into(),
        serde_json::Value::String(final_source.clone()),
    );
    meta.insert("title".into(), serde_json::Value::String(final_title));
    meta.insert("archived".into(), serde_json::Value::String(today_iso()));
    meta.insert(
        "pipeline".into(),
        serde_json::Value::String("av-transcript-summary".to_string()),
    );

    let body = serde_json::to_string_pretty(&serde_json::Value::Object(meta))
        .unwrap_or_else(|_| "{}".to_string());
    std::fs::write(&meta_path, format!("{body}\n"))?;

    Ok(Archived {
        target,
        copied,
        source: final_source,
    })
}

/// 今天的日期（UTC）。只用于 `archived` 记录字段，不参与查重判断。
fn today_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Howard Hinnant 的 civil_from_days：days since 1970-01-01 → (年, 月, 日)。
///
/// 与 assay 的不变量 14 是同一套算法：公历日期只有一处实现，别在别处再手写一遍。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bv_from_source_wins() {
        let id = pick_id(
            "https://www.bilibili.com/video/BV1hzkBzEEK9",
            Path::new("/tmp/任何目录"),
        );
        assert_eq!(id, "BV1hzkBzEEK9");
    }

    #[test]
    fn bv_from_directory_name_is_used_when_source_empty() {
        let id = pick_id("", Path::new("/tmp/BV1hzkBzEEK9_转写"));
        assert_eq!(id, "BV1hzkBzEEK9");
    }

    #[test]
    fn chinese_directory_name_becomes_slug() {
        let id = pick_id("", Path::new("/tmp/某个视频_转写"));
        assert_eq!(id, "某个视频");
    }

    #[test]
    fn weird_characters_collapse_to_dash() {
        let id = pick_id("", Path::new("/tmp/a b/c:d"));
        assert_eq!(id, "c-d");
    }

    #[test]
    fn empty_name_falls_back_to_untitled() {
        assert_eq!(pick_id("", Path::new("/")), "untitled");
    }

    #[test]
    fn civil_date_known_values() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_431), (2025, 12, 9));
    }
}
