//! 案例库：查询判决 + 渲染成单文件 HTML。
//!
//! 等价移植 `check_case.py` 与 `render_cases.py`：
//! - 扫 `<vault>/20-WIKI/案例库/<项目>/*.md`，解析 frontmatter
//! - 按 project / pattern / 关键词过滤，退出码 0 有 / 1 无 / 3 有 iCloud 未落地
//! - HTML 渲染器：Markdown 子集（标题/表格/列表/引用/分隔线/行内 code/bold/wiki 链接）

use crate::vault::{FmValue, fm_str, is_icloud_placeholder, parse_frontmatter};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const CASES_DIR: &str = "20-WIKI/案例库";
const STATUS_CLASS: &[(&str, &str)] = &[
    ("采纳", "ok"),
    ("部分采纳", "mid"),
    ("拒绝", "no"),
    ("评估完成", "mid"),
];

/// 一条案例。body 保留全文（供关键词匹配与 HTML 渲染），JSON 输出时剔除。
#[derive(Debug, Clone, Serialize)]
pub struct Case {
    pub file: String,
    pub project: String,
    pub title: String,
    pub date: String,
    pub status: String,
    pub implemented: String,
    pub source: String,
    pub patterns: Vec<String>,
    #[serde(skip)]
    pub body: String,
}

/// 扫描结果。
#[derive(Debug, Default)]
pub struct CollectedCases {
    pub cases: Vec<Case>,
    pub dataless: Vec<String>,
}

fn rel(vault: &Path, p: &Path) -> String {
    p.strip_prefix(vault)
        .map(|x| x.to_string_lossy().into_owned())
        .unwrap_or_else(|_| p.to_string_lossy().into_owned())
}

fn patterns_of(fm: &crate::vault::Frontmatter) -> Vec<String> {
    match fm.get("patterns") {
        Some(FmValue::List(items)) => items.clone(),
        Some(FmValue::Scalar(s)) => vec![s.clone()],
        None => Vec::new(),
    }
}

/// 现场扫描案例库。
pub fn collect(vault: &Path) -> CollectedCases {
    let mut out = CollectedCases::default();
    let root = vault.join(CASES_DIR);
    let Ok(proj_dirs) = std::fs::read_dir(&root) else {
        return out;
    };
    let mut dirs: Vec<PathBuf> = proj_dirs
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for proj_dir in dirs {
        let proj_name = proj_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let Ok(entries) = std::fs::read_dir(&proj_dir) else {
            continue;
        };
        let mut mds: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "md"))
            .collect();
        mds.sort();
        for md in mds {
            let r = rel(vault, &md);
            if is_icloud_placeholder(&md) {
                out.dataless.push(r);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&md) else {
                out.dataless.push(r);
                continue;
            };
            let fm = parse_frontmatter(&text);
            let stem = md
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            out.cases.push(Case {
                file: r,
                project: {
                    let p = fm_str(&fm, "project");
                    if p.is_empty() {
                        proj_name.clone()
                    } else {
                        p.to_string()
                    }
                },
                title: {
                    let t = fm_str(&fm, "title");
                    if t.is_empty() {
                        stem.clone()
                    } else {
                        t.to_string()
                    }
                },
                date: fm_str(&fm, "date").to_string(),
                status: fm_str(&fm, "status").to_string(),
                implemented: fm_str(&fm, "implemented").to_string(),
                source: fm_str(&fm, "source").to_string(),
                patterns: patterns_of(&fm),
                body: text,
            });
        }
    }
    out
}

/// 过滤条件。
#[derive(Debug, Default)]
pub struct CaseFilter {
    pub project: Option<String>,
    pub pattern: Option<String>,
    pub query: Option<String>,
    pub all: bool,
}

pub fn filter(cases: &[Case], f: &CaseFilter) -> Vec<Case> {
    let mut hits: Vec<Case> = cases.to_vec();
    if let Some(p) = &f.project {
        let p = p.to_lowercase();
        hits.retain(|c| c.project.to_lowercase().contains(&p));
    }
    if let Some(p) = &f.pattern {
        let p = p.to_lowercase();
        hits.retain(|c| {
            c.patterns.iter().any(|x| x.to_lowercase().contains(&p))
                || c.body.to_lowercase().contains(&p)
        });
    }
    if let Some(q) = &f.query {
        let q = q.to_lowercase();
        hits.retain(|c| {
            c.title.to_lowercase().contains(&q)
                || c.body.to_lowercase().contains(&q)
                || c.patterns.iter().any(|x| x.to_lowercase().contains(&q))
        });
    }
    hits.sort_by(|a, b| (&a.project, &a.date).cmp(&(&b.project, &b.date)));
    hits
}

/// 人话简介（与旧脚本 brief() 对齐）。
pub fn brief(c: &Case) -> String {
    let impl_ = match c.implemented.to_lowercase().as_str() {
        "true" => "已实施",
        "false" => "未实施",
        _ => "",
    };
    let tag = [c.status.as_str(), impl_]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    let pats = c
        .patterns
        .iter()
        .take(4)
        .cloned()
        .collect::<Vec<_>>()
        .join("、");
    format!(
        "[{}] {}\n  判决: {}\n  模式: {}\n  文件: {}",
        c.project,
        c.title,
        if tag.is_empty() { "—" } else { &tag },
        if pats.is_empty() { "—" } else { &pats },
        c.file
    )
}

// ── HTML 渲染（render_cases.py 的等价移植）──

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// 行内标记：先转义，再处理 code / bold / wiki 链接。
fn inline(text: &str) -> String {
    // 与旧脚本一致：先 html.escape 整段，再在转义后的串上识别标记。
    let escaped = html_escape(text);
    let mut out = String::new();
    let chars: Vec<char> = escaped.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // `code`
        if chars[i] == '`'
            && let Some(end) = (i + 1..chars.len()).find(|&j| chars[j] == '`')
        {
            out.push_str("<code>");
            out.push_str(&chars[i + 1..end].iter().collect::<String>());
            out.push_str("</code>");
            i = end + 1;
            continue;
        }
        // **bold**
        if chars[i] == '*'
            && i + 1 < chars.len()
            && chars[i + 1] == '*'
            && let Some(end) = (i + 2..chars.len())
                .find(|&j| chars[j] == '*' && j + 1 < chars.len() && chars[j + 1] == '*')
        {
            out.push_str("<strong>");
            out.push_str(&chars[i + 2..end].iter().collect::<String>());
            out.push_str("</strong>");
            i = end + 2;
            continue;
        }
        // [[wiki]]
        if chars[i] == '['
            && i + 1 < chars.len()
            && chars[i + 1] == '['
            && let Some(end) = (i + 2..chars.len())
                .find(|&j| chars[j] == ']' && j + 1 < chars.len() && chars[j + 1] == ']')
        {
            out.push_str("<span class=\"wiki\">");
            out.push_str(&chars[i + 2..end].iter().collect::<String>());
            out.push_str("</span>");
            i = end + 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn render_table(rows: &[String]) -> String {
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            r.trim_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect();
    let is_sep = |row: &[String]| -> bool {
        !row.is_empty()
            && row
                .iter()
                .all(|c| c.is_empty() || (c.len() >= 2 && c.chars().all(|x| x == '-' || x == ':')))
    };
    let (head, body): (&[String], &[Vec<String>]) = if cells.len() >= 2 && is_sep(&cells[1]) {
        (&cells[0], &cells[2..])
    } else {
        (&cells[0], &cells[1..])
    };
    let th = head
        .iter()
        .map(|c| format!("<th>{}</th>", inline(c)))
        .collect::<String>();
    let trs = body
        .iter()
        .map(|row| {
            let tds = row
                .iter()
                .map(|c| format!("<td>{}</td>", inline(c)))
                .collect::<String>();
            format!("<tr>{tds}</tr>")
        })
        .collect::<String>();
    format!("<table><thead><tr>{th}</tr></thead><tbody>{trs}</tbody></table>")
}

fn is_block_start(s: &str) -> bool {
    s.starts_with('#')
        || s.starts_with('|')
        || s.starts_with('>')
        || (s.len() >= 3 && s.chars().all(|c| c == '-'))
        || s.starts_with("- ")
        || s.starts_with("* ")
        || {
            let mut it = s.chars();
            it.next().is_some_and(|c| c.is_ascii_digit())
                && it.find(|c| !c.is_ascii_digit()) == Some('.')
        }
}

fn md_to_html(md: &str) -> String {
    let lines: Vec<&str> = md.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let s = lines[i].trim();
        if s.is_empty() {
            i += 1;
            continue;
        }
        if s.starts_with('|') {
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('|') {
                rows.push(lines[i].trim().to_string());
                i += 1;
            }
            out.push(render_table(&rows));
            continue;
        }
        if s.starts_with('#') {
            let hashes = s.chars().take_while(|c| *c == '#').count();
            let rest = s.trim_start_matches('#').trim_start();
            let level = (hashes + 1).min(5);
            out.push(format!("<h{level}>{}</h{level}>", inline(rest)));
            i += 1;
            continue;
        }
        if s.starts_with('>') {
            let mut buf = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('>') {
                buf.push(lines[i].trim().trim_start_matches('>').trim());
                i += 1;
            }
            out.push(format!(
                "<blockquote>{}</blockquote>",
                inline(&buf.join(" "))
            ));
            continue;
        }
        if s.len() >= 3 && s.chars().all(|c| c == '-') {
            out.push("<hr>".to_string());
            i += 1;
            continue;
        }
        if s.starts_with("- ") || s.starts_with("* ") {
            let mut items = Vec::new();
            while i < lines.len()
                && (lines[i].trim().starts_with("- ") || lines[i].trim().starts_with("* "))
            {
                items.push(lines[i].trim()[2..].to_string());
                i += 1;
            }
            let lis = items
                .iter()
                .map(|x| format!("<li>{}</li>", inline(x)))
                .collect::<String>();
            out.push(format!("<ul>{lis}</ul>"));
            continue;
        }
        // 有序列表
        let ordered = |t: &str| -> bool {
            let mut it = t.chars();
            it.next().is_some_and(|c| c.is_ascii_digit())
                && it.find(|c| !c.is_ascii_digit()) == Some('.')
        };
        if ordered(s) {
            let mut items = Vec::new();
            while i < lines.len() && ordered(lines[i].trim()) {
                let t = lines[i].trim();
                let pos = t.find(". ").unwrap_or(t.len());
                items.push(t[pos + 2..].to_string());
                i += 1;
            }
            let lis = items
                .iter()
                .map(|x| format!("<li>{}</li>", inline(x)))
                .collect::<String>();
            out.push(format!("<ol>{lis}</ol>"));
            continue;
        }
        let mut buf = Vec::new();
        while i < lines.len() && !lines[i].trim().is_empty() && !is_block_start(lines[i].trim()) {
            buf.push(lines[i].trim());
            i += 1;
        }
        if buf.is_empty() {
            // 兜底：避免任何情况下死循环
            buf.push(s);
            i += 1;
        }
        out.push(format!("<p>{}</p>", inline(&buf.join(" "))));
    }
    out.join("\n")
}

const CSS: &str = r#"
:root { --fg:#1a1a1a; --muted:#6b6b6b; --line:#e3e3e3; --bg:#fff; --soft:#f7f7f5;
        --ok:#0f7b3f; --okbg:#e8f5ee; --mid:#8a5a00; --midbg:#fdf3e0; --no:#a32020; --nobg:#fbeaea; }
* { box-sizing:border-box; }
body { margin:0; padding:40px 24px 72px; background:var(--bg); color:var(--fg);
       font:15px/1.75 -apple-system,"PingFang SC","Hiragino Sans GB","Microsoft YaHei",sans-serif; }
.wrap { max-width:860px; margin:0 auto; }
h1 { font-size:26px; margin:0 0 6px; font-weight:600; letter-spacing:-.2px; }
.sub { color:var(--muted); font-size:13px; margin-bottom:28px; }
.summary { display:flex; gap:10px; flex-wrap:wrap; margin:0 0 32px; }
.pill { background:var(--soft); border:1px solid var(--line); border-radius:999px;
        padding:4px 12px; font-size:12.5px; color:var(--muted); }
.case { border:1px solid var(--line); border-radius:12px; padding:22px 24px; margin-bottom:22px; }
.case h2 { font-size:19px; margin:0 0 10px; font-weight:600; }
.meta { display:flex; gap:8px; flex-wrap:wrap; margin-bottom:14px; }
.tag { font-size:12px; border-radius:6px; padding:2px 9px; border:1px solid var(--line); color:var(--muted); }
.tag.ok { color:var(--ok); background:var(--okbg); border-color:transparent; }
.tag.mid { color:var(--mid); background:var(--midbg); border-color:transparent; }
.tag.no { color:var(--no); background:var(--nobg); border-color:transparent; }
.case h3 { font-size:15px; margin:22px 0 8px; font-weight:600; padding-top:16px; border-top:1px solid var(--line); }
.case h3:first-of-type { border-top:none; padding-top:0; }
.case h4 { font-size:14px; margin:16px 0 6px; font-weight:600; color:var(--muted); }
.case p { margin:0 0 12px; }
table { border-collapse:collapse; width:100%; margin:8px 0 16px; font-size:13.5px; }
th, td { border:1px solid var(--line); padding:8px 10px; text-align:left; vertical-align:top; }
th { background:var(--soft); font-weight:600; }
code { background:var(--soft); padding:1px 5px; border-radius:4px;
       font:12.5px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace; }
blockquote { margin:12px 0; padding:10px 14px; background:var(--soft);
             border-left:3px solid var(--line); color:var(--muted); }
ul, ol { margin:8px 0 14px; padding-left:22px; }
li { margin:4px 0; }
.wiki { color:var(--muted); border-bottom:1px dotted var(--line); }
.src { font-size:12.5px; color:var(--muted); word-break:break-all; }
footer { margin-top:40px; padding-top:16px; border-top:1px solid var(--line);
         color:var(--muted); font-size:12.5px; }
@media print { body { padding:0; } .case { break-inside:avoid; } }
"#;

fn strip_frontmatter_and_h1(body: &str) -> String {
    let mut s = body.to_string();
    if s.starts_with("---")
        && let Some(end) = s[3..].find("\n---")
    {
        s = s[end + 4..].to_string();
    }
    // 去掉第一个一级标题行
    if let Some(pos) = s.find("\n# ") {
        let after = pos + 1;
        if let Some(nl) = s[after..].find('\n') {
            s = s[after + nl + 1..].to_string();
        }
    } else if s.starts_with("# ")
        && let Some(nl) = s.find('\n')
    {
        s = s[nl + 1..].to_string();
    }
    s
}

/// 渲染案例库 HTML。now 由调用方传入，保证与旧脚本同一时间格式（可复现）。
pub fn render_html(cases: &[Case], title: &str, now: &str) -> String {
    let mut by_project: BTreeMap<String, Vec<&Case>> = BTreeMap::new();
    for c in cases {
        by_project.entry(c.project.clone()).or_default().push(c);
    }
    let mut blocks = Vec::new();
    for cs in by_project.values() {
        let mut cs: Vec<_> = cs.to_vec();
        cs.sort_by(|a, b| a.date.cmp(&b.date));
        for c in cs {
            let cls = STATUS_CLASS
                .iter()
                .find(|(k, _)| *k == c.status)
                .map(|(_, v)| *v)
                .unwrap_or("");
            let impl_ = if c.implemented.to_lowercase() == "true" {
                "已实施"
            } else {
                "未实施"
            };
            let mut tags = vec![format!(
                "<span class=\"tag {cls}\">{}</span>",
                html_escape(if c.status.is_empty() {
                    "未标注"
                } else {
                    &c.status
                })
            )];
            tags.push(format!("<span class=\"tag\">{impl_}</span>"));
            tags.push(format!(
                "<span class=\"tag\">{}</span>",
                html_escape(&c.project)
            ));
            for p in c.patterns.iter().take(5) {
                tags.push(format!("<span class=\"tag\">{}</span>", html_escape(p)));
            }
            let body = strip_frontmatter_and_h1(&c.body);
            blocks.push(format!(
                "<article class=\"case\">\n<h2>{}</h2>\n<div class=\"meta\">{}</div>\n{}\n<p class=\"src\">来源: {}<br>文件: {}</p>\n</article>",
                html_escape(&c.title),
                tags.join(""),
                md_to_html(&body),
                html_escape(if c.source.is_empty() { "—" } else { &c.source }),
                html_escape(&c.file)
            ));
        }
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for c in cases {
        *counts
            .entry(if c.status.is_empty() {
                "未标注".to_string()
            } else {
                c.status.clone()
            })
            .or_default() += 1;
    }
    let mut pills = counts
        .iter()
        .map(|(k, v)| format!("<span class=\"pill\">{} {v}</span>", html_escape(k)))
        .collect::<String>();
    pills.push_str(&format!(
        "<span class=\"pill\">{} 个项目</span>",
        by_project.len()
    ));

    format!(
        "<!DOCTYPE html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>{title}</title><style>{CSS}</style></head>\n<body><div class=\"wrap\">\n<h1>{title}</h1>\n<div class=\"sub\">从外部来源蒸馏出可迁移模式，再对着具体项目做采纳/拒绝判决。拒绝的案例比采纳的更有价值。</div>\n<div class=\"summary\">{pills}</div>\n{}\n<footer>生成于 {now} · 源自 Obsidian 案例库 <code>20-WIKI/案例库/</code> · 本页为静态快照，改案例请改原文件后重新生成</footer>\n</div></body></html>\n",
        blocks.join(""),
        title = html_escape(title)
    )
}

#[cfg(test)]
mod tests {
    use super::{html_escape, inline, md_to_html};

    #[test]
    fn inline_handles_code_bold_wiki() {
        assert_eq!(
            inline("用 `vkh check` 和 **重点** 与 [[笔记]]"),
            "用 <code>vkh check</code> 和 <strong>重点</strong> 与 <span class=\"wiki\">笔记</span>"
        );
    }

    #[test]
    fn markdown_table_and_lists() {
        let html = md_to_html("| a | b |\n|---|---|\n| 1 | 2 |\n\n- x\n- y\n");
        assert!(html.contains("<table>"));
        assert!(html.contains("<th>a</th>"));
        assert!(html.contains("<li>x</li>"));
    }

    #[test]
    fn escape_before_markup() {
        assert_eq!(html_escape("<a>&\""), "&lt;a&gt;&amp;&quot;");
    }
}
