#!/usr/bin/env python3
"""案例库查询：别的项目做过同类移植吗？做过就直接读判决，别再从头评估。

扫 <vault>/20-WIKI/案例库/<项目>/*.md，按项目 / 模式 / 关键词匹配。

用法：
    python3 check_case.py --project assay        # 这个项目的全部案例
    python3 check_case.py --pattern 门禁          # 所有项目里沾这个模式的
    python3 check_case.py "按需加载"              # 关键词全文匹配
    python3 check_case.py --all                  # 列出全部
    python3 check_case.py --project assay --json # 给程序读

退出码：
    0 = 有案例（先读判决，再决定要不要重开评估）
    1 = 没有先例（可以自由评估）
    2 = 参数 / vault 错误
    3 = 命中但文件被 iCloud 收走（先同步，别当成没有）

纯标准库，系统 python3 即可。
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path

CASES_DIR = Path("20-WIKI/案例库")


def resolve_vault(explicit: str | None) -> Path:
    if explicit:
        return Path(explicit).expanduser()
    env = os.environ.get("OBSIDIAN_VAULT")
    if env:
        return Path(env).expanduser()
    guess = Path(__file__).resolve().parents[2]
    if (guess / "00-CONFIG" / "video-notes-tools").is_dir():
        return guess
    return Path("~/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain").expanduser()


def is_dataless(p: Path) -> bool:
    try:
        st = p.stat()
    except OSError:
        return False
    return st.st_size > 0 and st.st_blocks == 0


def parse_frontmatter(text: str) -> dict:
    if not text.startswith("---"):
        return {}
    parts = text.split("---", 2)
    if len(parts) < 3:
        return {}
    out: dict = {}
    key = None
    for line in parts[1].splitlines():
        m = re.match(r"^([A-Za-z_][\w-]*):\s*(.*)$", line)
        if m:
            key, val = m.group(1), m.group(2).strip()
            out[key] = val.strip("\"'")
        elif key and re.match(r"^\s+-\s+", line):
            item = re.sub(r"^\s+-\s+", "", line).strip().strip("\"'")
            if isinstance(out.get(key), list):
                out[key].append(item)
            elif not out.get(key):
                out[key] = [item]
            else:
                out[key] = [out[key], item]
    return out


def collect(vault: Path) -> tuple[list[dict], list[str]]:
    root = vault / CASES_DIR
    cases: list[dict] = []
    dataless: list[str] = []
    if not root.is_dir():
        return cases, dataless
    for proj_dir in sorted(p for p in root.iterdir() if p.is_dir()):
        for md in sorted(proj_dir.glob("*.md")):
            if is_dataless(md):
                dataless.append(str(md.relative_to(vault)))
                continue
            try:
                text = md.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError):
                dataless.append(str(md.relative_to(vault)))
                continue
            fm = parse_frontmatter(text)
            pats = fm.get("patterns") or []
            if isinstance(pats, str):
                pats = [pats]
            cases.append(
                {
                    "file": str(md.relative_to(vault)),
                    "project": str(fm.get("project") or proj_dir.name),
                    "title": str(fm.get("title") or md.stem),
                    "date": str(fm.get("date") or ""),
                    "status": str(fm.get("status") or ""),
                    "implemented": str(fm.get("implemented") or ""),
                    "source": str(fm.get("source") or ""),
                    "patterns": pats,
                    "body": text,
                }
            )
    return cases, dataless


def match(cases: list[dict], args) -> list[dict]:
    hits = cases
    if args.project:
        p = args.project.lower()
        hits = [c for c in hits if p in c["project"].lower()]
    if args.pattern:
        p = args.pattern.lower()
        hits = [
            c
            for c in hits
            if any(p in str(x).lower() for x in c["patterns"])
            or p in c["body"].lower()
        ]
    if args.query:
        q = args.query.lower()
        hits = [
            c
            for c in hits
            if q in c["title"].lower()
            or q in c["body"].lower()
            or any(q in str(x).lower() for x in c["patterns"])
        ]
    return hits


def brief(c: dict) -> str:
    impl = {"true": "已实施", "false": "未实施"}.get(c["implemented"].lower(), "")
    tag = " / ".join(x for x in (c["status"], impl) if x)
    pats = "、".join(str(p) for p in c["patterns"][:4])
    return (
        f"[{c['project']}] {c['title']}\n"
        f"  判决: {tag or '—'}\n"
        f"  模式: {pats or '—'}\n"
        f"  文件: {c['file']}"
    )


def main() -> int:
    ap = argparse.ArgumentParser(
        description="查案例库：同类问题在这个项目上判过吗",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    ap.add_argument("query", nargs="?", help="关键词")
    ap.add_argument("--project", help="按项目过滤，如 assay")
    ap.add_argument("--pattern", help="按模式过滤，如 门禁")
    ap.add_argument("--all", action="store_true", help="列出全部案例")
    ap.add_argument("--json", action="store_true", help="输出 JSON")
    ap.add_argument("--vault", default=None, help="vault 路径")
    args = ap.parse_args()

    vault = resolve_vault(args.vault)
    cases, dataless = collect(vault)

    if dataless:
        print(f"⚠ {len(dataless)} 个案例文件被 iCloud 收走，未纳入本次扫描:", file=sys.stderr)
        for rel in dataless[:8]:
            print(f"    - {rel}", file=sys.stderr)

    if not (args.all or args.project or args.pattern or args.query):
        ap.error("请给 --all / --project / --pattern / 关键词 之一")

    found = cases if args.all else match(cases, args)
    found = sorted(found, key=lambda c: (c["project"], c["date"]))

    if args.json:
        payload = [{k: v for k, v in c.items() if k != "body"} for c in found]
        print(json.dumps(payload, ensure_ascii=False, indent=2))
    elif found:
        print(f"有 {len(found)} 条先例 —— 先读判决，再决定要不要重开评估：\n")
        for i, c in enumerate(found):
            if i:
                print()
            print(brief(c))
    else:
        print("没有先例 —— 可以自由评估，评估完记得写一条案例。", file=sys.stderr)

    if found:
        return 0
    if dataless:
        print("注：有案例被 iCloud 收走，无法确认是否真的没有；先同步再查。", file=sys.stderr)
        return 3
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
