#!/usr/bin/env python3
"""拿到链接后的 intake：一条命令完成「查重 → 分析 → 定范围」。

把"先分析再动手"变成脚本行为，而不是靠 AI 自觉。任何编辑器里的 AI
只要跑这一条，就能拿到该不该重跑、该走哪档、该抓什么。

视频走「视频档」（时长/字幕/合集 → 档位与抽帧策略），
文档/文章/仓库走「文档档」（抓正文 → 蒸馏 → 归档 → 案例），不调用 yt-dlp。

用法：
    python3 intake.py "https://www.bilibili.com/video/BV1xxxx"
    python3 intake.py "https://mp.weixin.qq.com/s/xxxx"   # 文档链接
    python3 intake.py BV1xxxx --json          # 给程序读
    python3 intake.py BV1xxxx --no-fetch      # 只查重，不拉网络元信息

退出码：
    0  已处理过，直接用（不要重跑）
    1  没处理过，已给出分析建议——可以开工
    2  参数/vault 错误
    3  查重发现命中但缺文件（多为 iCloud 未同步）

纯标准库（元信息依赖 yt-dlp，缺失时降级为「只查重」）。
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

DEFAULT_VAULT = "~/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain"
BV_RE = re.compile(r"(BV[0-9A-Za-z]{10})")
VIDEO_HOST_RE = re.compile(
    r"(bilibili\.com|b23\.tv|youtube\.com|youtu\.be|douyin\.com|v\.douyin|tiktok\.com)",
    re.I,
)


def advise_document(url: str) -> dict:
    """文档/文章/仓库：不转写，抓正文 → 蒸馏 → 归档 → 案例。"""
    return {
        "kind": "document",
        "suggested_tier": "文档档",
        "fetch_hint": "先抓正文：Web Clipper / Firecrawl / curl；免费手段抓不到再考虑付费解析",
        "scope_hint": "蒸馏三件套：核心论点 → 可迁移模式 → 对当前项目的具体改动（不采纳也要写理由）",
        "archive_hint": "归档到 10-RAW/文档蒸馏/<source_id>/，meta.json 必须带 source，否则下次查不到",
        "case_hint": "落地后写案例到 20-WIKI/案例库/<项目>/，别的项目先查案例再决定要不要重跑",
    }


def resolve_vault(explicit: str | None) -> Path:
    if explicit:
        return Path(explicit).expanduser()
    env = os.environ.get("OBSIDIAN_VAULT")
    if env:
        return Path(env).expanduser()
    # 脚本在 <vault>/00-CONFIG/video-notes-tools/ 时，向上两级即 vault。
    # 脚本被复制到 WorkBuddy skills 目录时，parents[2] 不是 vault，退回默认路径。
    guess = Path(__file__).resolve().parents[2]
    if (guess / "00-CONFIG" / "video-notes-tools").is_dir():
        return guess
    return Path(DEFAULT_VAULT).expanduser()


def find_ytdlp() -> str | None:
    """优先受管 venv（含依赖与 cookies 配置），再退回 PATH。"""
    candidates = [
        os.path.expanduser("~/.workbuddy/binaries/python/envs/default/bin/yt-dlp"),
    ]
    for c in candidates:
        if os.access(c, os.X_OK):
            return c
    return shutil.which("yt-dlp")


def run_check(vault: Path, query: str) -> tuple[int, dict | None, str]:
    script = vault / "00-CONFIG" / "video-notes-tools" / "check_video.py"
    if not script.exists():
        print(f"找不到查重脚本: {script}", file=sys.stderr)
        return 2, None, ""
    proc = subprocess.run(
        ["/usr/bin/python3", str(script), query, "--json"],
        capture_output=True, text=True, timeout=180,
    )
    data = None
    raw = proc.stdout.strip()
    if raw:
        try:
            data = json.loads(raw)
        except json.JSONDecodeError:
            # 退化处理：从第一个 { 或 [ 起截取，防止前面混入提示行
            start = min((i for i in (raw.find("{"), raw.find("[")) if i >= 0), default=-1)
            if start >= 0:
                try:
                    data = json.loads(raw[start:])
                except json.JSONDecodeError:
                    data = None
    return proc.returncode, data, proc.stderr.strip()


def fetch_meta(url: str, ytdlp: str) -> dict | None:
    env = {k: v for k, v in os.environ.items()
           if k.lower() not in {"http_proxy", "https_proxy", "all_proxy"}}
    cmd = [ytdlp, "--dump-single-json", "--no-playlist", "--skip-download", "--no-update", url]
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=180, env=env)
    except subprocess.TimeoutExpired:
        return None
    if proc.returncode != 0:
        return None
    try:
        return json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None


def has_subtitle(meta: dict) -> bool:
    for key in ("subtitles", "automatic_captions", "requested_subtitles"):
        v = meta.get(key)
        if isinstance(v, dict) and v:
            return True
    return False


def advise(meta: dict) -> dict:
    """根据客观指标给建议；内容类型等主观判断留给调用方。"""
    dur = int(meta.get("duration") or 0)
    minutes = round(dur / 60, 1)
    subs = has_subtitle(meta)
    entries = meta.get("entries") or []

    if entries:
        tier = "playlist"
        scope = f"合集共 {len(entries)} 集——先和用户确认处理哪几集，别默认全量"
    elif minutes >= 20:
        tier = "完整档"
        scope = "长内容：只抽讲者提到图/架构/数据的时间点，不逐页扫"
    elif minutes >= 8:
        tier = "看诉求"
        scope = "中等长度：用户说'提炼经验'走完整档，只说'总结'走快速档"
    else:
        tier = "快速档"
        scope = "短内容：转写 + 结构化总结即可，抽帧收益低"

    return {
        "duration_minutes": minutes,
        "has_subtitle": subs,
        "subtitle_hint": ("有字幕：先抓字幕，可省掉整轮 ASR" if subs
                          else "无字幕：必须 ASR，用受管 venv 的 python"),
        "suggested_tier": tier,
        "scope_hint": scope,
        "frame_points_hint": ("按讲者提示的时间点抽帧，抽完逐张读图核对；"
                              "口播数字与幻灯片冲突时以图为准" if dur >= 600 else
                              "短内容可只抽 3-5 帧确认关键结论"),
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="视频 intake：查重 + 分析 + 定范围")
    ap.add_argument("query", help="视频链接、BV 号或标题关键词")
    ap.add_argument("--vault", default=None, help="Obsidian vault 路径")
    ap.add_argument("--json", action="store_true", help="输出 JSON")
    ap.add_argument("--no-fetch", action="store_true", help="只查重，不拉元信息")
    args = ap.parse_args()

    vault = resolve_vault(args.vault)
    code, dup, err = run_check(vault, args.query)

    out: dict = {"query": args.query, "vault": str(vault), "check_exit": code}

    if code == 0:
        out["decision"] = "already-processed"
        out["action"] = "直接读已有成果，不要下载/转写/抽帧"
        out["existing"] = dup
        if args.json:
            print(json.dumps(out, ensure_ascii=False))
        else:
            print("已处理过 —— 直接用，不要重跑\n")
            print(json.dumps(dup, ensure_ascii=False, indent=2))
        return 0

    if code == 3:
        out["decision"] = "incomplete"
        out["action"] = "已处理但缺文件（多为 iCloud 未同步），先同步，不要重跑"
        print(json.dumps(out, ensure_ascii=False) if args.json else
              "命中但缺文件 —— 先同步 vault，不要重跑", file=sys.stderr)
        return 3

    # code == 1：没处理过
    out["decision"] = "new"
    if args.no_fetch:
        out["action"] = "未处理过；已跳过元信息（--no-fetch），需要时再拉"
        print(json.dumps(out, ensure_ascii=False) if args.json else out["action"])
        return 1

    url = args.query if args.query.startswith("http") else None
    bv = BV_RE.search(args.query)
    if url is None and bv:
        url = f"https://www.bilibili.com/video/{bv.group(1)}"

    # 非视频平台：走文档档，别浪费一次 yt-dlp 调用
    if url and not VIDEO_HOST_RE.search(url):
        adv = advise_document(url)
        out["advice"] = adv
        if args.json:
            print(json.dumps(out, ensure_ascii=False))
            return 1
        print("未处理过 —— 文档来源，按文档档处理\n")
        print(f"  抓取    {adv['fetch_hint']}")
        print(f"  蒸馏    {adv['scope_hint']}")
        print(f"  归档    {adv['archive_hint']}")
        print(f"  案例    {adv['case_hint']}")
        print("\n  下一步：抓正文 → 蒸馏 → 归档 → 写案例；中间件不留。")
        return 1

    ytdlp = find_ytdlp()
    if not ytdlp or not url:
        out["action"] = "未处理过；元信息未取到（无 yt-dlp 或非链接），按诉求定档"
        print(json.dumps(out, ensure_ascii=False) if args.json else out["action"])
        return 1

    meta = fetch_meta(url, ytdlp)
    if not meta:
        out["action"] = "未处理过；元信息拉取失败（网络/代理/权限），按诉求定档"
        print(json.dumps(out, ensure_ascii=False) if args.json else out["action"], file=sys.stderr)
        return 1

    brief = {
        "title": meta.get("title"),
        "uploader": meta.get("uploader") or meta.get("channel"),
        "upload_date": meta.get("upload_date"),
        "duration": meta.get("duration"),
        "view_count": meta.get("view_count"),
        "webpage_url": meta.get("webpage_url"),
        "is_playlist": bool(meta.get("entries")),
    }
    out["meta"] = brief
    out["advice"] = advise(meta)

    if args.json:
        print(json.dumps(out, ensure_ascii=False))
        return 1

    a = out["advice"]
    print("未处理过 —— 新视频，可以开工\n")
    print(f"  标题    {brief['title']}")
    print(f"  UP 主   {brief['uploader']}")
    print(f"  时长    {a['duration_minutes']} 分钟")
    print(f"  字幕    {a['subtitle_hint']}")
    print(f"  建议档  {a['suggested_tier']}")
    print(f"  范围    {a['scope_hint']}")
    print(f"  抽帧    {a['frame_points_hint']}")
    print("\n  下一步：按上面范围生产；完成后归档并清理中间件（只留逐字稿/笔记/被引用的帧）。")
    return 1


if __name__ == "__main__":
    sys.exit(main())
