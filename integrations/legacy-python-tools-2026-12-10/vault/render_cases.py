#!/usr/bin/env python3
"""把案例库渲染成一个自包含 HTML 页面（单文件，无外部依赖，可直接分享/打印）。

用法：
    python3 render_cases.py                      # 输出到 <vault>/40-OUTPUTS/案例库/案例库.html
    python3 render_cases.py --out /tmp/cases.html
    python3 render_cases.py --project assay      # 只渲染某个项目

为什么不做小程序/网站：案例库还只有个位数条目时，那些是空壳。
先把「能看、能分享」这一层跑通，数据攒起来再谈发布形态。
"""

from __future__ import annotations

import argparse
import html
import json
import re
import sys
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True  # 不产生 __pycache__：中间件不留
import check_case  # noqa: E402

STATUS_CLASS = {"采纳": "ok", "部分采纳": "mid", "拒绝": "no", "评估完成": "mid"}


def inline(text: str) -> str:
    """行内标记：先转义，再处理 code / bold / wiki 链接。"""
    out = html.escape(text)
    out = re.sub(r"`([^`]+)`", r"<code>\1</code>", out)
    out = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", out)
    out = re.sub(r"\[\[([^\]]+)\]\]", r'<span class="wiki">\1</span>', out)
    return out


def md_to_html(md: str) -> str:
    """够用就好的 Markdown 渲染：标题 / 表格 / 列表 / 引用 / 分隔线。"""
    lines = md.splitlines()
    out: list[str] = []
    i = 0
    n = len(lines)
    while i < n:
        line = lines[i]
        s = line.strip()

        if not s:
            i += 1
            continue

        if s.startswith("|"):
            rows = []
            while i < n and lines[i].strip().startswith("|"):
                rows.append(lines[i].strip())
                i += 1
            out.append(render_table(rows))
            continue

        m = re.match(r"^(#{1,6})\s+(.*)$", s)
        if m:
            # 正文标题整体下移一级：案例标题已占 h2，小节从 h3 起，避免层级和字重撞车
            level = min(len(m.group(1)) + 1, 5)
            out.append(f"<h{level}>{inline(m.group(2))}</h{level}>")
            i += 1
            continue

        if s.startswith(">"):
            buf = []
            while i < n and lines[i].strip().startswith(">"):
                buf.append(lines[i].strip().lstrip(">").strip())
                i += 1
            out.append(f"<blockquote>{inline(' '.join(buf))}</blockquote>")
            continue

        if re.match(r"^-{3,}$", s):
            out.append("<hr>")
            i += 1
            continue

        if re.match(r"^[-*]\s+", s):
            items = []
            while i < n and re.match(r"^[-*]\s+", lines[i].strip()):
                items.append(re.sub(r"^[-*]\s+", "", lines[i].strip()))
                i += 1
            lis = "".join(f"<li>{inline(x)}</li>" for x in items)
            out.append(f"<ul>{lis}</ul>")
            continue

        if re.match(r"^\d+\.\s+", s):
            items = []
            while i < n and re.match(r"^\d+\.\s+", lines[i].strip()):
                items.append(re.sub(r"^\d+\.\s+", "", lines[i].strip()))
                i += 1
            lis = "".join(f"<li>{inline(x)}</li>" for x in items)
            out.append(f"<ol>{lis}</ol>")
            continue

        buf = []
        while i < n and lines[i].strip() and not re.match(
            r"^(#|\||>|-{3,}|[-*]\s|\d+\.\s)", lines[i].strip()
        ):
            buf.append(lines[i].strip())
            i += 1
        out.append(f"<p>{inline(' '.join(buf))}</p>")

    return "\n".join(out)


def render_table(rows: list[str]) -> str:
    cells = [[c.strip() for c in r.strip("|").split("|")] for r in rows]
    if len(cells) >= 2 and all(re.match(r"^:?-{2,}:?$", c) for c in cells[1] if c):
        head, body = cells[0], cells[2:]
    else:
        head, body = cells[0], cells[1:]
    th = "".join(f"<th>{inline(c)}</th>" for c in head)
    trs = "".join(
        "<tr>" + "".join(f"<td>{inline(c)}</td>" for c in row) + "</tr>" for row in body
    )
    return f"<table><thead><tr>{th}</tr></thead><tbody>{trs}</tbody></table>"


CSS = """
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
"""


def build(cases: list[dict], title: str) -> str:
    by_project: dict[str, list[dict]] = {}
    for c in cases:
        by_project.setdefault(c["project"], []).append(c)

    blocks = []
    for proj in sorted(by_project):
        for c in sorted(by_project[proj], key=lambda x: x["date"]):
            cls = STATUS_CLASS.get(c["status"], "")
            impl = "已实施" if c["implemented"].lower() == "true" else "未实施"
            tags = [f'<span class="tag {cls}">{html.escape(c["status"] or "未标注")}</span>']
            tags.append(f'<span class="tag">{impl}</span>')
            tags.append(f'<span class="tag">{html.escape(c["project"])}</span>')
            for p in c["patterns"][:5]:
                tags.append(f'<span class="tag">{html.escape(str(p))}</span>')

            body = c["body"]
            body = re.sub(r"^---.*?---\s*", "", body, count=1, flags=re.S)
            body = re.sub(r"^#\s+.*$", "", body, count=1, flags=re.M)

            blocks.append(
                f'<article class="case">\n<h2>{html.escape(c["title"])}</h2>\n'
                f'<div class="meta">{"".join(tags)}</div>\n'
                f"{md_to_html(body)}\n"
                f'<p class="src">来源: {html.escape(c["source"] or "—")}<br>'
                f'文件: {html.escape(c["file"])}</p>\n</article>'
            )

    counts = {}
    for c in cases:
        counts[c["status"] or "未标注"] = counts.get(c["status"] or "未标注", 0) + 1
    pills = "".join(
        f'<span class="pill">{html.escape(k)} {v}</span>' for k, v in sorted(counts.items())
    )
    pills += f'<span class="pill">{len(by_project)} 个项目</span>'

    now = datetime.now().strftime("%Y-%m-%d %H:%M")
    return f"""<!DOCTYPE html>
<html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{html.escape(title)}</title><style>{CSS}</style></head>
<body><div class="wrap">
<h1>{html.escape(title)}</h1>
<div class="sub">从外部来源蒸馏出可迁移模式，再对着具体项目做采纳/拒绝判决。拒绝的案例比采纳的更有价值。</div>
<div class="summary">{pills}</div>
{"".join(blocks)}
<footer>生成于 {now} · 源自 Obsidian 案例库 <code>20-WIKI/案例库/</code> · 本页为静态快照，改案例请改原文件后重新生成</footer>
</div></body></html>
"""


def main() -> int:
    ap = argparse.ArgumentParser(description="把案例库渲染成单文件 HTML")
    ap.add_argument("--vault", default=None, help="vault 路径")
    ap.add_argument("--project", default=None, help="只渲染某个项目")
    ap.add_argument("--out", default=None, help="输出路径")
    ap.add_argument("--title", default="案例库", help="页面标题")
    args = ap.parse_args()

    vault = check_case.resolve_vault(args.vault)
    cases, dataless = check_case.collect(vault)
    if args.project:
        cases = [c for c in cases if args.project.lower() in c["project"].lower()]

    if not cases:
        print("案例库为空，无法生成页面。", file=sys.stderr)
        if dataless:
            print(f"（另有 {len(dataless)} 个案例文件被 iCloud 收走，先同步）", file=sys.stderr)
        return 1

    out = Path(args.out) if args.out else vault / "40-OUTPUTS" / "案例库" / "案例库.html"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(build(cases, args.title), encoding="utf-8")

    print(f"已生成: {out}")
    print(f"  案例 {len(cases)} 条 · 项目 {len({c['project'] for c in cases})} 个 · {out.stat().st_size} bytes")
    if dataless:
        print(f"  ⚠ 另有 {len(dataless)} 个案例未落地，未纳入页面", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
