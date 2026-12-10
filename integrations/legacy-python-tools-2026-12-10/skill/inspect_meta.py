#!/usr/bin/env python3
"""Parse yt-dlp --dump-single-json output; print concise metadata and recommend
the smallest audio-only format and a low-resolution video format for framing.

Usage:
    python3 inspect_meta.py /tmp/meta.json
"""
import json
import sys


def human(n):
    if n is None:
        return "?"
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024:
            return f"{n:.0f}{unit}"
        n /= 1024
    return f"{n:.1f}TB"


def main():
    if len(sys.argv) < 2:
        print("Usage: inspect_meta.py <meta.json>", file=sys.stderr)
        sys.exit(2)
    d = json.load(open(sys.argv[1], encoding="utf-8"))
    print("标题:", d.get("title"))
    print("UP主:", d.get("uploader"))
    print("时长(秒):", d.get("duration"))
    print("发布日期:", d.get("upload_date"))
    print("字幕轨:", list((d.get("subtitles") or {}).keys()))
    print("自动字幕轨:", list((d.get("automatic_captions") or {}).keys())[:8])

    audio, video = [], []
    for f in d.get("formats") or []:
        if f.get("vcodec") == "none" and f.get("acodec") != "none":
            audio.append(f)
        elif f.get("vcodec") != "none" and f.get("acodec") == "none":
            video.append(f)

    def size(f):
        return f.get("filesize") or f.get("filesize_approx") or 0

    audio.sort(key=lambda f: f.get("abr") or size(f) or 9999)
    video.sort(key=lambda f: size(f) or 9999)

    print("\n推荐音轨(最小码率, 识别用):")
    for f in audio[:3]:
        print(f"  -f {f.get('format_id'):>6}  ext={f.get('ext')}  abr={f.get('abr')}  ~{human(size(f))}")
    print("推荐视频流(低清, 抽帧用):")
    for f in video[:3]:
        print(f"  -f {f.get('format_id'):>6}  ext={f.get('ext')}  {f.get('resolution')}  ~{human(size(f))}")

    if audio:
        print("\nSUBTITLE_HINT: " + ("有字幕, 优先下字幕" if (d.get("subtitles") or d.get("automatic_captions")) else "无字幕, 必须走 ASR"))


if __name__ == "__main__":
    main()
