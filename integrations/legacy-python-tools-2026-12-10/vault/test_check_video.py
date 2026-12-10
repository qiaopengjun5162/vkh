#!/usr/bin/env python3
"""check_video.py 查重归一化的回归测试（stdlib unittest，无第三方依赖）。

背景：带 `spm_id_from` + `trackid` 的 B 站分享链接曾被误判成「新视频」，
导致同一条内容差点被重复转写。根因两处：
  1. id_aliases() 没把裸 BV 号映射出 `bili:` 前缀，source_id() 的前缀版对不上归档的裸号；
  2. trackid 不在 TRACKING_PARAMS，URL 规范化后仍带追踪参数。
本测试钉住这两个修复点，防止下次加分享参数又退化。

用法：python3 test_check_video.py  (从任意目录运行)
"""
from __future__ import annotations

import importlib.util
import sys
import unittest
from pathlib import Path

# 按脚本自身位置定位正本，不依赖 cwd（工具随 vault 走）
HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_video", HERE / "check_video.py")
cv = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cv)


class NormalizationTest(unittest.TestCase):
    BV = "BV12NkBzrEmo"
    FULL_URL = (
        "https://www.bilibili.com/video/BV12NkBzrEmo"
        "?spm_id_from=333.788.player.switch"
        "&vd_source=bba3c74b0f6a3741d178163e8828d21b"
        "&trackid=web_related_0.router-related-2589621-48s8n.1796713036937.103"
    )

    def test_trackid_is_a_tracking_param(self):
        self.assertIn("trackid", cv.TRACKING_PARAMS)

    def test_normalize_url_strips_tracking_params(self):
        self.assertEqual(
            cv.normalize_url(self.FULL_URL),
            "www.bilibili.com/video/BV12NkBzrEmo",
        )

    def test_source_id_extracts_bv_from_full_url(self):
        self.assertEqual(cv.source_id(self.FULL_URL), f"bili:{self.BV}")

    def test_bare_bv_alias_includes_bili_prefix(self):
        # 归档用裸 BV 号、查询用 bili: 前缀 —— 修复前这里漏
        self.assertEqual(
            cv.id_aliases(self.BV),
            {self.BV.lower(), f"bili:{self.BV.lower()}"},
        )

    def test_prefixed_bv_alias_includes_bare(self):
        # 反方向：归档用 bili: 前缀、查询用裸 BV 号
        self.assertEqual(
            cv.id_aliases(f"bili:{self.BV}"),
            {self.BV.lower(), f"bili:{self.BV.lower()}"},
        )

    def test_full_url_hits_archive_by_platform_id(self):
        """端到端：带完整追踪参数的分享链接必须命中归档条目。"""
        entries = [{
            "id": self.BV,  # 历史归档存的裸号
            "url": "https://www.bilibili.com/video/BV12NkBzrEmo",
            "url_norm": "www.bilibili.com/video/BV12NkBzrEmo",
            "title": "MicroTS Rust 嵌入式 UI",
            "speaker": "半塘",
            "date": "2026-12-08",
            "files": [],
            "kinds": ["结构化笔记"],
        }]
        hits = cv.match(entries, self.FULL_URL)
        self.assertEqual(len(hits), 1, f"带追踪参数的链接未命中：{hits}")
        self.assertEqual(hits[0]["id"], self.BV)

    def test_non_tracking_query_is_preserved(self):
        # 白名单不能过宽：有效 query（如分P p=）不能被误剔
        norm = cv.normalize_url("https://www.bilibili.com/video/BV12NkBzrEmo?p=2")
        self.assertIn("p=2", norm)


if __name__ == "__main__":
    unittest.main(verbosity=2)
