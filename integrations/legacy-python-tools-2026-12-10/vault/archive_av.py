#!/usr/bin/env python3
"""把 av-transcript-summary 的转写产物归档到 vault，供跨项目查重复用。

转写脚本 transcribe.py 的产物默认落在当前项目目录的 <名字>_转写/，
脱离 vault 后别的项目查不到。本脚本把它复制到 vault 统一位置并登记来源：

    <vault>/10-RAW/音视频转写/<BV号或slug>/
        transcript.txt   transcript.srt   review.txt   meta.json（补写 source/title）

这样 check_video.py 在任何项目都能按 BV 号/标题查到，命中就直接复用。

用法：
    python3 archive_av.py <转写产物目录> [--source "<原视频链接>"] [--title "<标题>"]
    python3 archive_av.py /path/to/xxx_转写 --source "https://www.bilibili.com/video/BVxxx"

vault 定位：--vault > 环境变量 OBSIDIAN_VAULT > 脚本所在位置向上两级 > 硬编码兜底。
退出码：0=归档成功 / 3=产物缺关键文件 / 2=参数错误
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import sys
from datetime import date
from pathlib import Path

AV_DIR = Path("10-RAW/音视频转写")
BV_RE = re.compile(r"(BV[0-9A-Za-z]{10})")
KEEP = ("transcript.txt", "transcript.srt", "review.txt", "meta.json")


def default_vault() -> Path:
    env = os.environ.get("OBSIDIAN_VAULT")
    if env:
        return Path(env).expanduser()
    here = Path(__file__).resolve().parents[2]
    if (here / "20-WIKI/视频笔记").is_dir():
        return here
    return Path(
        "/Users/qiaopengjun/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain"
    )


def pick_id(source: str, workdir: Path) -> str:
    m = BV_RE.search(source or "")
    if m:
        return m.group(1)
    m = BV_RE.search(workdir.name)
    if m:
        return m.group(1)
    # 去掉常见后缀做 slug
    slug = workdir.stem if workdir.suffix else workdir.name
    slug = re.sub(r"_转写$", "", slug)
    return re.sub(r"[^0-9A-Za-z\u4e00-\u9fff_-]+", "-", slug).strip("-") or "untitled"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("workdir", type=Path, help="transcribe.py 的产物目录（含 transcript.txt / meta.json）")
    ap.add_argument("--source", default="", help="原视频/音频链接，用于提取 BV 号并登记来源")
    ap.add_argument("--title", default="", help="标题（可选，默认用目录名）")
    ap.add_argument("--vault", type=Path, default=default_vault(), help="Obsidian vault 根目录")
    args = ap.parse_args()

    workdir = args.workdir.expanduser().resolve()
    if not workdir.is_dir():
        print(f"产物目录不存在: {workdir}", file=sys.stderr)
        return 2
    if not (workdir / "transcript.txt").is_file():
        print(f"缺 transcript.txt，不是有效转写产物: {workdir}", file=sys.stderr)
        return 3

    vault = args.vault.expanduser().resolve()
    eid = pick_id(args.source, workdir)
    target = vault / AV_DIR / eid
    target.mkdir(parents=True, exist_ok=True)

    copied = []
    for name in KEEP:
        src = workdir / name
        if src.is_file():
            shutil.copy2(src, target / name)
            copied.append(name)

    # 补写来源信息，check_video.py 靠它匹配
    meta_path = target / "meta.json"
    meta: dict = {}
    if meta_path.is_file():
        try:
            meta = json.loads(meta_path.read_text(encoding="utf-8"))
        except json.JSONDecodeError:
            meta = {}
    meta.update(
        {
            "source": args.source or meta.get("source", ""),
            "title": args.title or meta.get("title", "") or workdir.name,
            "archived": date.today().isoformat(),
            "pipeline": "av-transcript-summary",
        }
    )
    meta_path.write_text(json.dumps(meta, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    print(f"已归档: {target}")
    print(f"  文件: {', '.join(copied)}")
    print(f"  来源: {meta['source'] or '（未登记，建议传 --source）'}")
    print(f"下次在任意项目跑 check_video.py 即可查到，不要重复转写。")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
