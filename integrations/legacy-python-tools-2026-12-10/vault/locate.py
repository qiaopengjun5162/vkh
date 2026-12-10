#!/usr/bin/env python3
"""按 BV 号 / 视频链接 / 标题关键词，定位已归档的视频资料（不重新解析、不重新下载）。

这是「统一存 Obsidian」版本：数据唯一事实源是 vault 里的笔记 frontmatter，
本脚本现场扫描现算，不依赖会被 iCloud 收走的 video-notes-index.json。
纯标准库，不依赖 WorkBuddy；换机器只要 vault 同步下来就能用。

用法：
    python3 locate.py BV1hzkBzEEUX
    python3 locate.py https://www.bilibili.com/video/BV1hzkBzEEK9
    python3 locate.py vLLM
    python3 locate.py --list
    python3 locate.py BV1hzkBzEEUX --json
    python3 locate.py BV1hzkBzEEUX --path notes
    python3 locate.py --check

vault 定位优先级：--vault > 环境变量 OBSIDIAN_VAULT > 脚本所在位置向上两级
（脚本放在 <vault>/00-CONFIG/video-notes-tools/ 时自动找到 vault）。

退出码：0=找到且齐全 / 1=未找到（才该去生产）/ 2=参数或结构错误 /
        3=找到了但缺项，或有笔记被 iCloud 收走（不要重跑，先同步或补文件）
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path

NOTES_DIR = Path("20-WIKI/视频笔记")
ATTACH_DIR = Path("Attachments/视频笔记")
BV_RE = re.compile(r"(BV[0-9A-Za-z]{10})")
KINDS = ("transcript", "notes", "attachments")


def default_vault() -> Path:
    """脚本在 <vault>/00-CONFIG/video-notes-tools/ 时，向上两级即 vault。"""
    env = os.environ.get("OBSIDIAN_VAULT")
    if env:
        return Path(env).expanduser()
    here = Path(__file__).resolve().parents[2]
    if (here / NOTES_DIR).is_dir():
        return here
    # 从 WorkBuddy skill 目录等其它位置调用时的兜底
    return Path(
        "/Users/qiaopengjun/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain"
    )


def is_icloud_placeholder(path: Path) -> bool:
    """iCloud 收走的文件：st_size>0 但 st_blocks==0，直接读会卡几十秒超时。"""
    try:
        st = path.stat()
    except OSError:
        return False
    return st.st_size > 0 and st.st_blocks == 0


def parse_frontmatter(path: Path) -> dict:
    """解析本 vault 笔记使用的极简 YAML frontmatter（key: value + 列表项）。"""
    text = path.read_text(encoding="utf-8")
    if not text.startswith("---"):
        return {}
    parts = text.split("---", 2)
    if len(parts) < 3:
        return {}
    data: dict = {}
    list_key = None
    for line in parts[1].splitlines():
        m = re.match(r"^([A-Za-z_][\w-]*):\s*(.*)$", line)
        if m:
            key, val = m.group(1), m.group(2).strip()
            if val == "":
                data[key] = []
                list_key = key
            else:
                data[key] = val.strip("\"'")
                list_key = None
            continue
        m2 = re.match(r"^\s+-\s+(.+)$", line)
        if m2 and list_key:
            data[list_key].append(m2.group(1).strip().strip("\"'"))
    return data


def build_entries(vault: Path) -> tuple[list[dict], list[str], list[str]]:
    """现场扫描笔记算资料清单。返回 (entries, 未落地笔记, 其它错误)。"""
    notes_root = vault / NOTES_DIR
    if not notes_root.is_dir():
        raise SystemExit(
            f"找不到笔记目录: {notes_root}\n用 --vault 或 OBSIDIAN_VAULT 指定 vault 根目录"
        )

    entries: list[dict] = []
    dataless: list[str] = []
    errors: list[str] = []

    for md in sorted(notes_root.glob("*.md")):
        rel_note = str(md.relative_to(vault))
        if is_icloud_placeholder(md):
            dataless.append(rel_note)
            continue
        try:
            fm = parse_frontmatter(md)
        except (OSError, UnicodeDecodeError) as exc:
            errors.append(f"{rel_note}: 读取失败 {exc}")
            continue
        if fm.get("pipeline") != "video-to-project-notes":
            continue

        source = fm.get("source", "")
        m = BV_RE.search(source or "")
        bv = m.group(1) if m else md.stem
        raw_rel = (fm.get("raw") or "").strip()

        transcript_ok = bool(raw_rel) and (vault / raw_rel).is_file()
        att_dir = vault / ATTACH_DIR / bv
        att_ok = att_dir.is_dir() and any(att_dir.iterdir())

        entries.append(
            {
                "id": bv,
                "url": source,
                "title": fm.get("title") or md.stem,
                "speaker": fm.get("speaker", ""),
                "date": fm.get("date", ""),
                "pipeline": "video-to-project-notes",
                "status": "complete" if transcript_ok and att_ok else "partial",
                "paths": {
                    "transcript": raw_rel or None,
                    "notes": rel_note,
                    "attachments": str(att_dir.relative_to(vault)) if att_ok else None,
                },
            }
        )

    entries.sort(key=lambda e: (e["date"], e["id"]))
    return entries, dataless, errors


def warn_dataless(dataless: list[str], errors: list[str]) -> None:
    if dataless:
        print(
            f"⚠ {len(dataless)} 条笔记被 iCloud 收走，本次跳过"
            "（不是「未找到」，不要重新下载或转写）:",
            file=sys.stderr,
        )
        for rel in dataless:
            print(f"    - {rel}", file=sys.stderr)
        print(
            "  → 本机打开 Obsidian 下载，或 `brctl download <文件>` 后重试",
            file=sys.stderr,
        )
    for err in errors:
        print(f"⚠ {err}", file=sys.stderr)


def match_entries(entries: list[dict], query: str) -> list[dict]:
    q = query.strip()
    bv_match = BV_RE.search(q)
    if bv_match:
        bv = bv_match.group(1).lower()
        hits = [e for e in entries if e["id"].lower() == bv]
        if hits:
            return hits
        q = bv

    hits = [e for e in entries if e["id"].lower() == q.lower()]
    if hits:
        return hits
    hits = [e for e in entries if e.get("url", "") == q]
    if hits:
        return hits
    needle = q.lower()
    return [
        e
        for e in entries
        if needle in (e.get("title") or "").lower()
        or needle in (e.get("speaker") or "").lower()
    ]


def abs_path(vault: Path, entry: dict, kind: str) -> Path | None:
    rel = (entry.get("paths") or {}).get(kind)
    return (vault / rel).resolve() if rel else None


def render_human(vault: Path, entry: dict) -> str:
    lines = [
        f"[{entry['id']}] {entry['title']}",
        f"  讲者: {entry.get('speaker') or '—'}   日期: {entry.get('date') or '—'}   状态: {entry['status']}",
        f"  来源: {entry.get('url') or '—'}",
    ]
    for kind in KINDS:
        p = abs_path(vault, entry, kind)
        mark = "有" if p and p.exists() else "缺"
        lines.append(f"  {kind:11s}: {p or '—'}  [{mark}]")
    return "\n".join(lines)


def render_json(vault: Path, entry: dict) -> dict:
    out = dict(entry)
    out["paths_abs"] = {}
    out["exists"] = {}
    for kind in KINDS:
        p = abs_path(vault, entry, kind)
        out["paths_abs"][kind] = str(p) if p else None
        out["exists"][kind] = bool(p and p.exists())
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("query", nargs="?", help="BV 号 / 视频链接 / 标题关键词")
    ap.add_argument("--vault", type=Path, default=default_vault(), help="Obsidian vault 根目录")
    ap.add_argument("--list", action="store_true", help="列出全部已归档视频")
    ap.add_argument("--json", action="store_true", help="输出 JSON（供程序读取）")
    ap.add_argument("--path", choices=KINDS, help="只输出某一类资料的绝对路径")
    ap.add_argument("--check", action="store_true", help="校验已落地条目的文件是否齐全")
    args = ap.parse_args()

    vault = args.vault.expanduser().resolve()
    entries, dataless, errors = build_entries(vault)
    warn_dataless(dataless, errors)

    if args.check:
        # fail-closed：每一项都要有值、存在，附件目录非空。
        bad: list[str] = []
        for e in entries:
            for kind in KINDS:
                rel = (e.get("paths") or {}).get(kind)
                if not rel:
                    bad.append(
                        f"{e['id']} / {kind}: 清单里没有这一项（status={e.get('status')}）"
                    )
                    continue
                p = vault / rel
                if not p.exists():
                    bad.append(f"{e['id']} / {kind}: 路径不存在 {p}")
                elif kind == "attachments" and p.is_dir() and not any(p.iterdir()):
                    bad.append(f"{e['id']} / {kind}: 目录是空的 {p}")
        if bad or dataless or errors:
            print("体检未通过：", file=sys.stderr)
            for item in bad:
                print("  " + item, file=sys.stderr)
            for rel in dataless:
                print(f"  iCloud 未落地 → {rel}", file=sys.stderr)
            print(
                "\n修法：在本机打开 Obsidian 等文件下载完，或补齐缺失文件后重试。\n"
                "      资料已在 vault，不要重新下载视频或重新转写。",
                file=sys.stderr,
            )
            return 3
        total = len(entries) * len(KINDS)
        print(f"全部 {len(entries)} 条、{total} 项资料齐全，清单与笔记一致")
        return 0

    if args.list:
        found = entries
        if not entries:
            print("清单为空：检查 20-WIKI/视频笔记/ 里是否有 pipeline=video-to-project-notes 的笔记")
            return 1
    else:
        if not args.query:
            ap.error("请提供 BV 号 / 视频链接 / 标题关键词，或使用 --list / --check")
        found = match_entries(entries, args.query)

    if not found:
        # 若只是被 iCloud 收走导致查不到，不能说「未找到」让人去重跑
        if dataless:
            print(
                f"当前无法确认是否已有资料：有 {len(dataless)} 条笔记被 iCloud 收走。\n"
                "先在本机同步 vault 再查，不要重新下载或转写。",
                file=sys.stderr,
            )
            return 3
        print(f"未找到已归档资料: {args.query}", file=sys.stderr)
        print(
            "如需新增，走 video-to-project-notes 完整流程；归档后现场扫描会自动收录，无需维护索引",
            file=sys.stderr,
        )
        return 1

    if args.json:
        payload = [render_json(vault, e) for e in found]
        print(
            json.dumps(
                payload if len(payload) > 1 else payload[0],
                ensure_ascii=False,
                indent=2,
            )
        )
        return 0

    if args.path:
        if len(found) > 1:
            print(
                f"注意：匹配到 {len(found)} 条，下面会输出多行，脚本请改用完整 BV 号",
                file=sys.stderr,
            )
        missing = []
        for e in found:
            p = abs_path(vault, e, args.path)
            if p:
                print(p)
            else:
                missing.append(e["id"])
        if missing:
            print(
                f"这些条目没有 {args.path} 这一类资料: {', '.join(missing)}",
                file=sys.stderr,
            )
            return 3
        return 0

    for i, e in enumerate(found):
        if i:
            print()
        print(render_human(vault, e))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
