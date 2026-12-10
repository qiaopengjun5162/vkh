//! 现场扫描 vault，汇总「已归档了什么」。
//!
//! 刻意不读 `video-notes-index.json`：那个索引会被 iCloud 收走，而笔记不会。
//! 所有结论都现场算，所以「归档完就能查到」不需要维护索引。
//!
//! 五类归档的扫描顺序沿用历史 `check_video.py`：
//! 结构化笔记 → 视频逐字稿 → 音视频转写 → 网页剪藏 → 文档蒸馏。
//! 顺序有语义：先扫到的 `title` / `url` 会占住字段（`set_url` 只填空值），
//! 所谓「先到先得」——调换顺序会改变最终标题，进而让查重结果不一样。

use crate::id::{self, BV_RE, normalize_url, source_id};
use crate::vault::{
    ATTACH_DIR, AV_DIR, CLIPPINGS_DIR, DOCS_DIR, NOTES_DIR, TRANSCRIPTS_DIR, fm_str,
    is_icloud_placeholder, parse_frontmatter, read_safe,
};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 一条成果文件。
#[derive(Debug, Clone, Serialize)]
pub struct FileRef {
    pub kind: String,
    pub path: String,
}

/// 一条已归档来源。
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub id: String,
    pub title: String,
    /// 同一来源被多类扫描到的其它标题（如人工笔记标题 + 抓取原题）。
    /// 查重时对它们也做子串匹配，避免标题被“先到先得”收走后另一种叫法查不中。
    pub aliases: Vec<String>,
    pub url: String,
    pub url_norm: String,
    pub source_kind: String,
    pub speaker: String,
    pub date: String,
    pub files: Vec<FileRef>,
    pub kinds: Vec<String>,
}

impl Entry {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            title: String::new(),
            aliases: Vec::new(),
            url: String::new(),
            url_norm: String::new(),
            source_kind: String::new(),
            speaker: String::new(),
            date: String::new(),
            files: Vec::new(),
            kinds: Vec::new(),
        }
    }

    /// 只填第一个非空 url（与 Python `set_url` 的 `if url and not e["url"]` 一致）。
    fn set_url(&mut self, url: &str) {
        if !url.is_empty() && self.url.is_empty() {
            self.url = url.to_string();
            self.url_norm = normalize_url(url);
            let sid = source_id(url);
            self.source_kind = sid
                .split_once(':')
                .map(|(k, _)| k.to_string())
                .unwrap_or_default();
        }
    }

    /// 主标题先到先得，其余非空标题收进 aliases。
    ///
    /// 结构化笔记第 1 类先扫，标题含人工整理的主题词；文档蒸馏第 5 类后扫，
    /// 标题是抓取原题。主标题保留先到的主题词，原题进 aliases——
    /// 这样 `vkh check "主题词"` 和 `vkh check "原题"` 都能命中，谁也不丢。
    fn set_title(&mut self, primary: &str, fallback: &str) {
        // fallback 只是"连标题都没有"时的兜底文件名，永不作为别名收录。
        if primary.is_empty() {
            if self.title.is_empty() && !fallback.is_empty() {
                self.title = fallback.to_string();
            }
            return;
        }
        if self.title.is_empty() {
            self.title = primary.to_string();
        } else if primary != self.title && !self.aliases.iter().any(|a| a == primary) {
            self.aliases.push(primary.to_string());
        }
    }
}

/// 结构化笔记的来源 ID：B 站笔记沿用裸 BV；其它来源（文章 / GitHub）用统一 source_id，
/// 避免同名笔记和文档蒸馏被拆成两条来源。
fn note_id(source: &str, stem: &str) -> String {
    if let Some(c) = BV_RE.captures(source) {
        return c[1].to_string();
    }
    let sid = source_id(source);
    if sid.is_empty() {
        stem.to_string()
    } else {
        sid
    }
}

/// 扫描结果。
#[derive(Debug, Default)]
pub struct Collected {
    pub entries: Vec<Entry>,
    /// 被 iCloud 收走的路径（相对 vault）。不是「不存在」，不能当「没处理过」。
    pub dataless: Vec<String>,
    /// 能读到但解析失败的文件（不是 iCloud 问题）。
    pub errors: Vec<String>,
}

/// 相对路径字符串；失败时退回文件名。
fn rel(vault: &Path, p: &Path) -> String {
    p.strip_prefix(vault)
        .map(|x| x.to_string_lossy().into_owned())
        .unwrap_or_else(|_| p.to_string_lossy().into_owned())
}

/// iCloud 未落地文件的可读标题：文件名去掉日期前缀与 `_逐字稿`/`_口述稿`/`-开发笔记` 后缀。
/// 内容读不到时用它做查重关键词——文件名还在磁盘上，这是唯一可靠的线索。
fn dataless_title(stem: &str) -> String {
    let mut s = stem.trim();
    // 去掉 `YYYY-MM-DD_` 前缀
    if s.len() > 11
        && s.as_bytes().get(4) == Some(&b'-')
        && s.as_bytes().get(7) == Some(&b'-')
        && s.as_bytes().get(10) == Some(&b'_')
    {
        s = &s[11..];
    }
    for suffix in ["_逐字稿", "_口述稿", "_转写稿", "-开发笔记", "-逐字稿"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped;
            break;
        }
    }
    s.to_string()
}

/// 列目录并按路径排序（等价 `sorted(glob(...))`），出错给空表。
fn sorted_entries(dir: &Path, suffix: Option<&str>) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| match suffix {
            Some(s) => p.extension().is_some_and(|x| x == s) && p.is_file(),
            None => p.is_dir(),
        })
        .collect();
    out.sort();
    out
}

/// 现场扫描 vault，汇总所有已归档来源。
pub fn collect(vault: &Path) -> Collected {
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut order: Vec<Entry> = Vec::new();
    let mut dataless: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    // 拿 entry 的可变引用；不存在就按插入顺序新建。
    macro_rules! entry {
        ($eid:expr) => {{
            let eid: String = $eid;
            let idx = *by_id.entry(eid.clone()).or_insert_with(|| {
                order.push(Entry::new(&eid));
                order.len() - 1
            });
            &mut order[idx]
        }};
    }

    // ── 1) 结构化笔记 ──
    for md in sorted_entries(&vault.join(NOTES_DIR), Some("md")) {
        let (text, dl) = read_safe(&md);
        if dl {
            dataless.push(rel(vault, &md));
            // 读不到 frontmatter，但文件名可读：按 stem 建一条存疑命中，
            // 让按标题关键词的查重能发现「处理过、只是没落地」，不要误判新视频。
            let stem = md
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let title = dataless_title(&stem);
            let e = entry!(format!("dataless:{stem}"));
            if e.title.is_empty() {
                e.title = title;
            }
            e.kinds.push("结构化笔记".to_string());
            e.files.push(FileRef {
                kind: "structured_notes".to_string(),
                path: rel(vault, &md),
            });
            continue;
        }
        let Some(text) = text else {
            errors.push(format!("{}: 非 UTF-8 内容", rel(vault, &md)));
            continue;
        };
        let fm = parse_frontmatter(&text);
        if fm_str(&fm, "pipeline") != "video-to-project-notes" {
            continue;
        }
        let source = fm_str(&fm, "source");
        let stem = md
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let eid = note_id(source, &stem);

        let e = entry!(eid);
        e.set_title(fm_str(&fm, "title"), &stem);
        e.set_url(source);
        let sp = fm_str(&fm, "speaker");
        if !sp.is_empty() {
            e.speaker = sp.to_string();
        }
        let d = fm_str(&fm, "date");
        if !d.is_empty() {
            e.date = d.to_string();
        }
        e.kinds.push("结构化笔记".to_string());
        e.files.push(FileRef {
            kind: "structured_notes".to_string(),
            path: rel(vault, &md),
        });
        let raw = fm_str(&fm, "raw").trim();
        if !raw.is_empty() {
            e.files.push(FileRef {
                kind: "transcript".to_string(),
                path: raw.to_string(),
            });
        }
    }

    // ── 2) 视频逐字稿：正文前 2000 字符里找 BV ──
    for md in sorted_entries(&vault.join(TRANSCRIPTS_DIR), Some("md")) {
        let (text, dl) = read_safe(&md);
        if dl {
            dataless.push(rel(vault, &md));
            let stem = md
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let title = dataless_title(&stem);
            let e = entry!(format!("dataless:{stem}"));
            if e.title.is_empty() {
                e.title = title;
            }
            e.kinds.push("逐字稿".to_string());
            e.files.push(FileRef {
                kind: "transcript".to_string(),
                path: rel(vault, &md),
            });
            continue;
        }
        let Some(text) = text else {
            errors.push(format!("{}: 非 UTF-8 内容", rel(vault, &md)));
            continue;
        };
        let head: String = text.chars().take(2000).collect();
        let stem = md
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let eid = BV_RE
            .captures(&head)
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| stem.clone());
        let e = entry!(eid);
        if e.title.is_empty() {
            e.title = stem;
        }
        e.kinds.push("逐字稿".to_string());
        e.files.push(FileRef {
            kind: "transcript".to_string(),
            path: rel(vault, &md),
        });
    }

    // ── 3) 音视频转写：<id>/meta.json ──
    for sub in sorted_entries(&vault.join(AV_DIR), None) {
        let meta_path = sub.join("meta.json");
        let meta = read_meta(&meta_path, vault, &mut dataless, &mut errors);
        let source = meta
            .get("source")
            .and_then(|v| v.as_str())
            .or_else(|| meta.get("url").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        let name = sub
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let eid = BV_RE
            .captures(&source)
            .or_else(|| BV_RE.captures(&name))
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| name.clone());

        let e = entry!(eid);
        e.set_title(
            meta.get("title").and_then(|v| v.as_str()).unwrap_or(""),
            &name,
        );
        e.set_url(&source);
        e.kinds.push("音视频转写".to_string());
        if let Ok(rd) = std::fs::read_dir(&sub) {
            let mut files: Vec<PathBuf> = rd
                .flatten()
                .map(|x| x.path())
                .filter(|x| x.is_file())
                .collect();
            files.sort();
            for f in files {
                e.files.push(FileRef {
                    kind: "av_transcript".to_string(),
                    path: rel(vault, &f),
                });
            }
        }
    }

    // ── 4) 网页剪藏 ──
    for md in sorted_entries(&vault.join(CLIPPINGS_DIR), Some("md")) {
        let (text, dl) = read_safe(&md);
        if dl {
            dataless.push(rel(vault, &md));
            let stem = md
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let e = entry!(format!("dataless:{stem}"));
            if e.title.is_empty() {
                e.title = stem;
            }
            e.kinds.push("网页剪藏".to_string());
            e.files.push(FileRef {
                kind: "clipping".to_string(),
                path: rel(vault, &md),
            });
            continue;
        }
        let Some(text) = text else {
            errors.push(format!("{}: 非 UTF-8 内容", rel(vault, &md)));
            continue;
        };
        let fm = parse_frontmatter(&text);
        let url = ["source", "url", "link"]
            .iter()
            .map(|k| fm_str(&fm, k))
            .find(|s| !s.is_empty())
            .unwrap_or("");
        let stem = md
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sid = source_id(url);
        let eid = if sid.is_empty() {
            format!("clip:{stem}")
        } else {
            sid
        };

        let e = entry!(eid);
        e.set_title(fm_str(&fm, "title"), &stem);
        e.set_url(url);
        let d = [fm_str(&fm, "created"), fm_str(&fm, "date")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("");
        if !d.is_empty() {
            e.date = d.to_string();
        }
        e.kinds.push("网页剪藏".to_string());
        e.files.push(FileRef {
            kind: "clipping".to_string(),
            path: rel(vault, &md),
        });
    }

    // ── 5) 文档蒸馏：<id>/{meta.json, 原文, 笔记} ──
    for sub in sorted_entries(&vault.join(DOCS_DIR), None) {
        let meta_path = sub.join("meta.json");
        let meta = read_meta(&meta_path, vault, &mut dataless, &mut errors);
        let url = meta
            .get("source")
            .and_then(|v| v.as_str())
            .or_else(|| meta.get("url").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        let name = sub
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sid = source_id(&url);
        let meta_id = meta.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let eid = if !sid.is_empty() {
            sid
        } else if !meta_id.is_empty() {
            meta_id.to_string()
        } else {
            format!("doc:{name}")
        };

        let e = entry!(eid);
        e.set_title(
            meta.get("title").and_then(|v| v.as_str()).unwrap_or(""),
            &name,
        );
        e.set_url(&url);
        let d = meta.get("date").and_then(|v| v.as_str()).unwrap_or("");
        if !d.is_empty() {
            e.date = d.to_string();
        }
        e.kinds.push("文档蒸馏".to_string());
        if let Ok(rd) = std::fs::read_dir(&sub) {
            let mut files: Vec<PathBuf> = rd
                .flatten()
                .map(|x| x.path())
                .filter(|x| x.is_file())
                .collect();
            files.sort();
            for f in files {
                e.files.push(FileRef {
                    kind: "doc_distill".to_string(),
                    path: rel(vault, &f),
                });
            }
        }
    }

    // ── 去重：同一路径可能被两处扫到；kinds 保序去重 ──
    for e in order.iter_mut() {
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut uniq: Vec<FileRef> = Vec::new();
        for f in e.files.drain(..) {
            if seen.contains(&f.path) {
                continue;
            }
            seen.insert(f.path.clone());
            uniq.push(f);
        }
        e.files = uniq;

        let mut kinds: Vec<String> = Vec::new();
        for k in e.kinds.drain(..) {
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        e.kinds = kinds;
    }

    // 排序键与 Python 一致：(date, id)
    order.sort_by(|a, b| (a.date.as_str(), a.id.as_str()).cmp(&(b.date.as_str(), b.id.as_str())));

    Collected {
        entries: order,
        dataless,
        errors,
    }
}

/// 读 meta.json；被 iCloud 收走或坏 JSON 都退化成空表（不让一条烂元数据毁掉整轮扫描）。
fn read_meta(
    path: &Path,
    vault: &Path,
    dataless: &mut Vec<String>,
    errors: &mut Vec<String>,
) -> serde_json::Map<String, serde_json::Value> {
    let empty = serde_json::Map::new();
    if !path.exists() {
        return empty;
    }
    let (text, dl) = read_safe(path);
    if dl {
        dataless.push(rel(vault, path));
        return empty;
    }
    let Some(text) = text else {
        errors.push(format!("{}: 非 UTF-8 内容", rel(vault, path)));
        return empty;
    };
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(serde_json::Value::Object(m)) => m,
        Ok(_) => empty,
        Err(e) => {
            errors.push(format!("{}: meta.json 解析失败 {e}", rel(vault, path)));
            empty
        }
    }
}

/// 查重。匹配顺序与 Python 一致，**越靠前越可信**：
/// 1. 平台 ID（bili / yt / gh）
/// 2. 规范化 URL
/// 3. 原样 ID
/// 4. 标题 / 讲者子串
pub fn match_entries<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let q = query.trim();

    let sid = source_id(q).to_lowercase();
    if !sid.is_empty() {
        let hits: Vec<&Entry> = entries
            .iter()
            .filter(|e| id::ids_match(&e.id, &sid))
            .collect();
        if !hits.is_empty() {
            return hits;
        }
    }

    let norm = normalize_url(q);
    if !norm.is_empty() {
        let hits: Vec<&Entry> = entries.iter().filter(|e| e.url_norm == norm).collect();
        if !hits.is_empty() {
            return hits;
        }
    }

    let needle = q.to_lowercase();
    let hits: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.id.to_lowercase() == needle)
        .collect();
    if !hits.is_empty() {
        return hits;
    }

    entries
        .iter()
        .filter(|e| {
            e.title.to_lowercase().contains(&needle)
                || e.speaker.to_lowercase().contains(&needle)
                || e.aliases.iter().any(|a| a.to_lowercase().contains(&needle))
        })
        .collect()
}

/// 成果文件的实际状态。
#[derive(Debug, Clone, Serialize)]
pub struct RenderedFile {
    pub kind: String,
    pub rel: String,
    pub abs: String,
    pub exists: bool,
    pub dataless: bool,
}

/// 给输出用的条目：files 换成带绝对路径与存在性的版本。
#[derive(Debug, Clone, Serialize)]
pub struct RenderedEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub url_norm: String,
    pub source_kind: String,
    pub speaker: String,
    pub date: String,
    pub kinds: Vec<String>,
    pub files: Vec<RenderedFile>,
}

/// 把条目渲染成带绝对路径的形态（JSON 与人类可读输出共用）。
pub fn render_entry(vault: &Path, e: &Entry) -> RenderedEntry {
    let files = e
        .files
        .iter()
        .map(|f| {
            let p = vault.join(&f.path);
            let dataless = is_icloud_placeholder(&p);
            RenderedFile {
                kind: f.kind.clone(),
                rel: f.path.clone(),
                abs: std::fs::canonicalize(&p)
                    .map(|x| x.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| p.to_string_lossy().into_owned()),
                exists: p.exists() && !dataless,
                dataless,
            }
        })
        .collect();
    RenderedEntry {
        id: e.id.clone(),
        title: e.title.clone(),
        url: e.url.clone(),
        url_norm: e.url_norm.clone(),
        source_kind: e.source_kind.clone(),
        speaker: e.speaker.clone(),
        date: e.date.clone(),
        kinds: e.kinds.clone(),
        files,
    }
}

/// 人类可读的一段输出。
pub fn render_human(vault: &Path, e: &Entry) -> String {
    let r = render_entry(vault, e);
    let mut lines = vec![
        format!(
            "[{}] {}",
            r.id,
            if r.title.is_empty() {
                "(无标题)"
            } else {
                &r.title
            }
        ),
        format!("  已有成果: {}", r.kinds.join(", ")),
        format!("  来源: {}", if r.url.is_empty() { "—" } else { &r.url }),
    ];
    for f in &r.files {
        let mark = if f.exists {
            "可读"
        } else if f.dataless {
            "iCloud未落地"
        } else {
            "缺"
        };
        lines.push(format!("    {:16} [{}] {}", f.kind, mark, f.abs));
    }
    lines.join("\n")
}

/// 体检：列出缺项与被收走的文件。
pub fn verify(vault: &Path, entries: &[Entry]) -> (Vec<String>, usize) {
    let mut bad = Vec::new();
    let mut total = 0usize;
    for e in entries {
        for f in &e.files {
            total += 1;
            let p = vault.join(&f.path);
            if !p.exists() {
                bad.push(format!("{}/{}: 路径不存在 {}", e.id, f.kind, f.path));
            } else if is_icloud_placeholder(&p) {
                bad.push(format!("{}/{}: iCloud 未落地 {}", e.id, f.kind, f.path));
            }
        }
    }
    (bad, total)
}

/// 附件目录是否有内容（locate 的状态判定用）。
pub fn attachments_ready(vault: &Path, id: &str) -> bool {
    let dir = vault.join(ATTACH_DIR).join(id);
    dir.is_dir()
        && std::fs::read_dir(&dir)
            .map(|mut rd| rd.next().is_some())
            .unwrap_or(false)
}

/// 定位某一类资料的绝对路径（对齐 `locate.py --path`）。
///
/// `attachments` 只在目录非空时才算「有」——空目录等于没有附件。
pub fn locate_path(vault: &Path, e: &Entry, kind: &str) -> Option<PathBuf> {
    match kind {
        "transcript" => e
            .files
            .iter()
            .find(|f| f.kind == "transcript")
            .map(|f| vault.join(&f.path)),
        "notes" => e
            .files
            .iter()
            .find(|f| f.kind == "structured_notes")
            .map(|f| vault.join(&f.path)),
        "attachments" => {
            if attachments_ready(vault, &e.id) {
                Some(vault.join(ATTACH_DIR).join(&e.id))
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, dataless_title, note_id};

    #[test]
    fn title_is_first_wins_and_keeps_aliases() {
        // 笔记先到（含主题词），文档蒸馏后到（原题）：主标题保留先到的，原题进 aliases。
        let mut e = Entry::new("web:example");
        e.set_title("看理想·梁捷 — 一人公司、AI 能力前沿", "笔记文件名");
        e.set_title("经济下行期裸辞的人，都在怎么赚钱？", "蒸馏目录名");
        assert_eq!(e.title, "看理想·梁捷 — 一人公司、AI 能力前沿");
        assert_eq!(e.aliases, vec!["经济下行期裸辞的人，都在怎么赚钱？"]);

        // 重复标题不重复收；primary 为空退回 fallback，也不覆盖主标题。
        e.set_title("经济下行期裸辞的人，都在怎么赚钱？", "蒸馏目录名");
        e.set_title("", "不该生效");
        assert_eq!(e.aliases.len(), 1);
        assert_eq!(e.title, "看理想·梁捷 — 一人公司、AI 能力前沿");
    }

    #[test]
    fn title_falls_back_when_primary_empty() {
        let mut e = Entry::new("bili:BVx");
        e.set_title("", "文件名兜底");
        assert_eq!(e.title, "文件名兜底");
    }

    #[test]
    fn dataless_title_strips_date_and_suffix() {
        assert_eq!(
            dataless_title("2026-12-04_Curvine分布式缓存文件系统_逐字稿"),
            "Curvine分布式缓存文件系统"
        );
        assert_eq!(dataless_title("把Rust带进vLLM-开发笔记"), "把Rust带进vLLM");
    }

    #[test]
    fn dataless_title_keeps_plain_names() {
        assert_eq!(
            dataless_title("hermes-agent-docs-homepage"),
            "hermes-agent-docs-homepage"
        );
        // 日期前缀只在格式完整时剥，否则原样保留
        assert_eq!(dataless_title("2026-1-2_短日期"), "2026-1-2_短日期");
    }

    #[test]
    fn note_id_merges_article_note_with_doc_distill() {
        let url = "https://mp.weixin.qq.com/s/8OzIAR32pEDG7omQWAjtrA";
        assert_eq!(
            note_id(url, "看理想-一人公司"),
            "web:mp.weixin.qq.com/s/8OzIAR32pEDG7omQWAjtrA"
        );
        // B 站笔记仍用裸 BV，不改历史行为
        assert_eq!(
            note_id(
                "https://www.bilibili.com/video/BV12NkBzrEmo?spm_id_from=333",
                "MicroTS"
            ),
            "BV12NkBzrEmo"
        );
        // 没有来源时退回文件名，保持旧行为
        assert_eq!(note_id("", "本地笔记"), "本地笔记");
    }
}
