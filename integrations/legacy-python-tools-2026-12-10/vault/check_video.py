#!/usr/bin/env python3
"""统一来源查重入口：任何项目收到链接（视频 / 文章 / 仓库 / 文档），先跑这个。

命中就直接复用，不要重跑。扫五类归档：
  1. 结构化笔记          <vault>/20-WIKI/视频笔记/*.md        (video-to-project-notes)
  2. 视频逐字稿          <vault>/10-RAW/视频逐字稿/*.md
  3. 音视频转写稿        <vault>/10-RAW/音视频转写/<id>/*     (av-transcript-summary)
  4. 网页剪藏            <vault>/10-RAW/Clippings/*.md        (Obsidian Web Clipper)
  5. 文档蒸馏            <vault>/10-RAW/文档蒸馏/<id>/*       (文档/文章蒸馏归档)

匹配顺序：平台 ID（B站 BV / YouTube 视频 ID / GitHub owner/repo）
        → 规范化 URL 相等 → 标题/讲者关键词。
URL 先去掉 utm_* / spm_id_from / vd_source 等追踪参数再比，否则同一篇文章换个分享链接就查不到。

用法：
    python3 check_video.py "<链接 / BV号 / 标题关键词>"
    python3 check_video.py "<链接>" --json          # 给程序读
    python3 check_video.py --list                    # 列出全部已归档来源
    python3 check_video.py "<链接>" --check          # 体检命中项的成果文件是否齐全

vault 定位：--vault > 环境变量 OBSIDIAN_VAULT > 脚本所在位置向上两级 > 硬编码兜底。

退出码（调用方必须先看码再看输出）：
    0 = 命中且有成果     → 直接拿 paths_abs 用，流程结束，不要下载/转写
    1 = 确实没有         → 才走生产流程
    2 = 参数 / 结构错误
    3 = 命中但缺文件，或有归档被 iCloud 收走 → 不要重跑，先同步或补齐
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path

NOTES_DIR = Path("20-WIKI/视频笔记")
TRANSCRIPTS_DIR = Path("10-RAW/视频逐字稿")
AV_DIR = Path("10-RAW/音视频转写")
CLIPPINGS_DIR = Path("10-RAW/Clippings")
DOCS_DIR = Path("10-RAW/文档蒸馏")
BV_RE = re.compile(r"(BV[0-9A-Za-z]{10})")
YT_RE = re.compile(
    r"(?:youtube\.com/(?:watch\?(?:.*&)?v=|shorts/|embed/)|youtu\.be/)([A-Za-z0-9_-]{11})"
)
GH_RE = re.compile(r"github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)")

# 分享链接里的追踪参数：不剔掉，同一篇文章换个分享渠道就变成「没处理过」
TRACKING_PARAMS = {
    "spm_id_from", "vd_source", "from", "seid", "share_source", "share_medium",
    "share_plat", "share_session_id", "share_tag", "timestamp", "unique_k",
    "utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content",
    "fbclid", "gclid", "ref", "ref_src", "feature", "si", "t", "trackid",
}


def normalize_url(url: str) -> str:
    """去掉协议、末尾斜杠、片段和追踪参数，只保留 host + path + 有效 query。"""
    from urllib.parse import parse_qsl, urlencode, urlparse

    if not url:
        return ""
    u = url.strip()
    if not u.startswith(("http://", "https://")):
        return u.lower()
    p = urlparse(u)
    keep = [(k, v) for k, v in parse_qsl(p.query, keep_blank_values=True)
            if k.lower() not in TRACKING_PARAMS]
    path = p.path.rstrip("/")
    q = urlencode(sorted(keep))
    return f"{p.netloc.lower()}{path}" + (f"?{q}" if q else "")


def source_id(query: str) -> str:
    """把任意链接/关键词归一成稳定 ID：bili:BV… / yt:… / gh:owner/repo / web:host/path。"""
    q = (query or "").strip()
    m = BV_RE.search(q)
    if m:
        return f"bili:{m.group(1)}"
    m = YT_RE.search(q)
    if m:
        return f"yt:{m.group(1)}"
    m = GH_RE.search(q)
    if m:
        repo = m.group(2)
        if repo.endswith(".git"):
            repo = repo[:-4]
        return f"gh:{m.group(1)}/{repo}".lower()
    norm = normalize_url(q)
    if norm and "/" in norm:
        return f"web:{norm[:80]}"
    return ""


def id_aliases(eid: str) -> set[str]:
    """历史归档的 id 有裸 BV 号、也有 bili: 前缀，比对时都认。

    source_id() 对 B 站链接产出带前缀的 `bili:BVxxx`，而历史归档既有裸
    `BVxxx` 也有 `bili:BVxxx`。两个方向都要补齐别名，否则「查询用前缀、
    归档用裸号」时第 1 步平台 ID 比对会漏，退化到 URL 比对又会被追踪参数
    干扰（见 trackid 那次误判）。
    """
    low = eid.lower()
    out = {low}
    if low.startswith("bili:"):
        out.add(low.split(":", 1)[1])
    elif BV_RE.fullmatch(eid):
        out.add(f"bili:{low}")
    return out


def default_vault() -> Path:
    env = os.environ.get("OBSIDIAN_VAULT")
    if env:
        return Path(env).expanduser()
    here = Path(__file__).resolve().parents[2]
    if (here / NOTES_DIR).is_dir():
        return here
    return Path(
        "/Users/qiaopengjun/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain"
    )


def is_icloud_placeholder(path: Path) -> bool:
    try:
        st = path.stat()
    except OSError:
        return False
    return st.st_size > 0 and st.st_blocks == 0


def parse_frontmatter(text: str) -> dict:
    if not text.startswith("---"):
        return {}
    parts = text.split("---", 2)
    if len(parts) < 3:
        return {}
    data: dict = {}
    for line in parts[1].splitlines():
        m = re.match(r"^([A-Za-z_][\w-]*):\s*(.*)$", line)
        if m:
            key, val = m.group(1), m.group(2).strip()
            if val and val in ("[",):
                continue
            data[key] = val.strip("\"'")
    return data


def read_safe(path: Path) -> tuple[str | None, bool]:
    """返回 (文本, 是否被 iCloud 收走)。"""
    if is_icloud_placeholder(path):
        return None, True
    try:
        return path.read_text(encoding="utf-8"), False
    except (OSError, UnicodeDecodeError):
        return None, True


def dataless_title(stem: str) -> str:
    """iCloud 未落地文件的可读标题：去掉日期前缀与 _逐字稿/-开发笔记 等后缀。

    内容读不到时用它做查重关键词——文件名还在磁盘上，这是唯一可靠的线索。
    """
    import re
    s = re.sub(r"^\d{4}-\d{2}-\d{2}_", "", stem.strip())
    for suffix in ("_逐字稿", "_口述稿", "_转写稿", "-开发笔记", "-逐字稿"):
        if s.endswith(suffix):
            s = s[:-len(suffix)]
            break
    return s


def collect(vault: Path) -> tuple[list[dict], list[str]]:
    """汇总所有已归档视频。每条 = {id, title, url, source_kind, files:[...]}。"""
    by_id: dict[str, dict] = {}
    dataless: list[str] = []

    def entry(eid: str) -> dict:
        if eid not in by_id:
            by_id[eid] = {
                "id": eid,
                "title": "",
                "url": "",
                "url_norm": "",
                "source_kind": "",
                "speaker": "",
                "date": "",
                "files": [],
                "kinds": [],
            }
        return by_id[eid]

    def set_url(e: dict, url: str) -> None:
        if url and not e["url"]:
            e["url"] = url
            e["url_norm"] = normalize_url(url)
            sid = source_id(url)
            e["source_kind"] = sid.split(":", 1)[0] if ":" in sid else ""

    # 1) 结构化笔记（含 frontmatter 里的 source / raw / BV 号）
    notes_root = vault / NOTES_DIR
    if notes_root.is_dir():
        for md in sorted(notes_root.glob("*.md")):
            text, dl = read_safe(md)
            if dl:
                dataless.append(str(md.relative_to(vault)))
                title = dataless_title(md.stem)
                e = entry(f"dataless:{md.stem}")
                e["title"] = e["title"] or title
                e["kinds"].append("结构化笔记")
                e["files"].append({"kind": "structured_notes", "path": str(md.relative_to(vault))})
                continue
            fm = parse_frontmatter(text or "")
            if fm.get("pipeline") != "video-to-project-notes":
                continue
            source = fm.get("source", "")
            m = BV_RE.search(source or "")
            eid = m.group(1) if m else md.stem
            e = entry(eid)
            e["title"] = fm.get("title") or e["title"] or md.stem
            set_url(e, source)
            e["speaker"] = fm.get("speaker", "") or e["speaker"]
            e["date"] = fm.get("date", "") or e["date"]
            e["kinds"].append("结构化笔记")
            e["files"].append(
                {"kind": "structured_notes", "path": str(md.relative_to(vault))}
            )
            raw_rel = (fm.get("raw") or "").strip()
            if raw_rel:
                e["files"].append(
                    {"kind": "transcript", "path": raw_rel}
                )

    # 2) 视频逐字稿（文件名含日期_标题_逐字稿.md，按标题/正文里的 BV 号关联）
    tr_root = vault / TRANSCRIPTS_DIR
    if tr_root.is_dir():
        for md in sorted(tr_root.glob("*.md")):
            text, dl = read_safe(md)
            if dl:
                dataless.append(str(md.relative_to(vault)))
                title = dataless_title(md.stem)
                e = entry(f"dataless:{md.stem}")
                e["title"] = e["title"] or title
                e["kinds"].append("逐字稿")
                e["files"].append({"kind": "transcript", "path": str(md.relative_to(vault))})
                continue
            body = text or ""
            m = BV_RE.search(body[:2000])
            eid = m.group(1) if m else md.stem
            e = entry(eid)
            if not e["title"]:
                e["title"] = md.stem
            e["kinds"].append("逐字稿")
            e["files"].append({"kind": "transcript", "path": str(md.relative_to(vault))})

    # 3) 音视频转写稿（av-transcript-summary 归档：<id>/ 目录，meta.json 记 source）
    av_root = vault / AV_DIR
    if av_root.is_dir():
        for sub in sorted(av_root.iterdir()):
            if not sub.is_dir():
                continue
            meta_path = sub / "meta.json"
            meta: dict = {}
            text, dl = read_safe(meta_path) if meta_path.exists() else ("", False)
            if dl:
                dataless.append(str(meta_path.relative_to(vault)))
            elif text:
                try:
                    meta = json.loads(text)
                except json.JSONDecodeError:
                    meta = {}
            source = str(meta.get("source") or meta.get("url") or "")
            m = BV_RE.search(source) or BV_RE.search(sub.name)
            eid = m.group(1) if m else sub.name
            e = entry(eid)
            e["title"] = str(meta.get("title") or "") or e["title"] or sub.name
            set_url(e, source)
            e["kinds"].append("音视频转写")
            for f in sorted(sub.iterdir()):
                if f.is_file():
                    e["files"].append(
                        {"kind": "av_transcript", "path": str(f.relative_to(vault))}
                    )

    # 4) 网页剪藏（Obsidian Web Clipper）：frontmatter 里的 source / url / link
    clip_root = vault / CLIPPINGS_DIR
    if clip_root.is_dir():
        for md in sorted(clip_root.glob("*.md")):
            text, dl = read_safe(md)
            if dl:
                dataless.append(str(md.relative_to(vault)))
                e = entry(f"dataless:{md.stem}")
                e["title"] = e["title"] or md.stem
                e["kinds"].append("网页剪藏")
                e["files"].append({"kind": "clipping", "path": str(md.relative_to(vault))})
                continue
            fm = parse_frontmatter(text or "")
            url = fm.get("source") or fm.get("url") or fm.get("link") or ""
            eid = source_id(url) or f"clip:{md.stem}"
            e = entry(eid)
            e["title"] = fm.get("title") or e["title"] or md.stem
            set_url(e, url)
            e["date"] = str(fm.get("created") or fm.get("date") or "") or e["date"]
            e["kinds"].append("网页剪藏")
            e["files"].append({"kind": "clipping", "path": str(md.relative_to(vault))})

    # 5) 文档蒸馏归档：10-RAW/文档蒸馏/<id>/{meta.json, 原文, 蒸馏笔记}
    doc_root = vault / DOCS_DIR
    if doc_root.is_dir():
        for sub in sorted(doc_root.iterdir()):
            if not sub.is_dir():
                continue
            meta_path = sub / "meta.json"
            meta: dict = {}
            text, dl = read_safe(meta_path) if meta_path.exists() else ("", False)
            if dl:
                dataless.append(str(meta_path.relative_to(vault)))
            elif text:
                try:
                    meta = json.loads(text)
                except json.JSONDecodeError:
                    meta = {}
            url = str(meta.get("source") or meta.get("url") or "")
            eid = source_id(url) or str(meta.get("id") or "") or f"doc:{sub.name}"
            e = entry(eid)
            e["title"] = str(meta.get("title") or "") or e["title"] or sub.name
            set_url(e, url)
            e["date"] = str(meta.get("date") or "") or e["date"]
            e["kinds"].append("文档蒸馏")
            for f in sorted(sub.iterdir()):
                if f.is_file():
                    e["files"].append(
                        {"kind": "doc_distill", "path": str(f.relative_to(vault))}
                    )

    # 去重：同一路径可能被两处扫到（笔记 frontmatter 的 raw + 逐字稿扫描），
    # 也避免逐字稿重复挂到同一个 id 上。kinds 也去重。
    for e in by_id.values():
        seen: set[str] = set()
        uniq = []
        for f in e["files"]:
            if f["path"] in seen:
                continue
            seen.add(f["path"])
            uniq.append(f)
        e["files"] = uniq
        e["kinds"] = list(dict.fromkeys(e["kinds"]))

    entries = sorted(by_id.values(), key=lambda e: (e["date"], e["id"]))
    return entries, dataless


def match(entries: list[dict], query: str) -> list[dict]:
    q = query.strip()
    # 1) 平台 ID 相等（B站 / YouTube / GitHub）：最可靠
    sid = source_id(q).lower()
    if sid:
        hits = [e for e in entries if sid in id_aliases(e["id"])]
        if hits:
            return hits
    # 2) 规范化 URL 相等：同一篇文章换分享链接也算同一条
    norm = normalize_url(q)
    if norm:
        hits = [e for e in entries if e.get("url_norm") == norm]
        if hits:
            return hits
    # 3) 原样 ID / 标题 / 讲者关键词
    needle = q.lower()
    hits = [e for e in entries if e["id"].lower() == needle]
    if hits:
        return hits
    return [
        e
        for e in entries
        if needle in (e.get("title") or "").lower()
        or needle in (e.get("speaker") or "").lower()
    ]


def render(vault: Path, e: dict, as_json: bool) -> dict | str:
    files = []
    for f in e["files"]:
        p = vault / f["path"]
        files.append(
            {
                "kind": f["kind"],
                "rel": f["path"],
                "abs": str(p.resolve()),
                "exists": p.exists() and not is_icloud_placeholder(p),
                "dataless": is_icloud_placeholder(p),
            }
        )
    if as_json:
        return {**e, "files": files}
    lines = [
        f"[{e['id']}] {e['title'] or '(无标题)'}",
        f"  已有成果: {', '.join(e['kinds'])}",
        f"  来源: {e['url'] or '—'}",
    ]
    for f in files:
        mark = "可读" if f["exists"] else ("iCloud未落地" if f["dataless"] else "缺")
        lines.append(f"    {f['kind']:16s} [{mark}] {f['abs']}")
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("query", nargs="?", help="BV号 / 视频链接 / 标题关键词")
    ap.add_argument("--vault", type=Path, default=default_vault(), help="Obsidian vault 根目录")
    ap.add_argument("--list", action="store_true", help="列出全部已归档视频")
    ap.add_argument("--json", action="store_true", help="输出 JSON")
    ap.add_argument("--check", action="store_true", help="体检命中项成果文件是否齐全")
    args = ap.parse_args()

    vault = args.vault.expanduser().resolve()
    entries, dataless = collect(vault)

    if dataless:
        print(
            f"⚠ {len(dataless)} 个归档文件被 iCloud 收走（不是不存在，不要重跑）:",
            file=sys.stderr,
        )
        for rel in dataless[:10]:
            print(f"    - {rel}", file=sys.stderr)
        if len(dataless) > 10:
            print(f"    ...另有 {len(dataless) - 10} 个", file=sys.stderr)

    if args.list:
        found = entries
        if not entries:
            print("归档为空：还没有任何成果")
            return 1
    else:
        if not args.query:
            ap.error("请提供链接 / BV号 / 标题关键词，或用 --list")
        found = match(entries, args.query)

    if not found:
        # 未落地文件只作警告，不阻塞判断：新视频必须能进入生产流程。
        # 否则只要 vault 里有一个 iCloud 未落地文件，全新视频也永远返回 3「不要重跑」，
        # 生产流程会被卡死——那才是真的违背「没有成果就去执行」。
        # `--json` 时 stdout 必须是可解析 JSON：调用方即使拿到退出码 1，
        # 也要能读到「有无被 iCloud 收走的归档」再决定是同步还是生产；人话提示仍走 stderr。
        if args.json:
            print(json.dumps({
                "found": False,
                "query": args.query,
                "dataless": dataless,
                "hint": ("no archived result; safe to start production" if not dataless
                         else "some archives are iCloud-only; sync vault before reprocessing"),
            }, ensure_ascii=False, indent=2))
        print(f"未找到已归档成果: {args.query}", file=sys.stderr)
        if dataless:
            print(
                f"注：有 {len(dataless)} 个归档文件被 iCloud 收走、未纳入本次扫描。\n"
                "  · 若这条视频你之前处理过 → 先在本机同步 vault 再查一次，避免重复转写；\n"
                "  · 若是新视频 → 可直接走生产流程（退出码 1 表示可读归档里确实没有）。",
                file=sys.stderr,
            )
        print("→ 走生产流程；产出后归档到 vault，下次这里就能查到。", file=sys.stderr)
        return 1

    if args.check:
        bad = []
        for e in found:
            for f in e["files"]:
                p = vault / f["path"]
                if not p.exists():
                    bad.append(f"{e['id']}/{f['kind']}: 路径不存在 {f['path']}")
                elif is_icloud_placeholder(p):
                    bad.append(f"{e['id']}/{f['kind']}: iCloud 未落地 {f['path']}")
        if bad or dataless:
            print("体检未通过：", file=sys.stderr)
            for item in bad:
                print("  " + item, file=sys.stderr)
            return 3
        print(f"命中 {len(found)} 条，成果文件齐全可读")
        return 0

    if args.json:
        payload = [render(vault, e, True) for e in found]
        print(json.dumps(payload if len(payload) > 1 else payload[0], ensure_ascii=False, indent=2))
    else:
        for i, e in enumerate(found):
            if i:
                print()
            print(render(vault, e, False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
