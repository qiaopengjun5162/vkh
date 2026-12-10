#!/usr/bin/env python3
"""ASR 专有名词批量纠正（合并自 av-transcript-summary 的热词双通道思路）。

与直接照搬不同，这里做两级处理：
  auto   —— 高置信误识，自动替换；
  review —— 低置信（常见词可能是真词），只报告命中行号，交人工确认，绝不自动改。

用法：
  python3 correct_terms.py <逐字稿.md> [--terms terms_zh.json] [--inplace] [--report report.json]

默认只打印报告，不改文件；--inplace 才写回。报告含每条规则的命中次数（命中体检）：
转写完一次都没命中的规则是废规则，该删；命中多的值得扩写近义写法。
"""
import argparse
import json
import os
import sys


DEFAULT_TERMS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "terms_zh.json")


def load_terms(path=DEFAULT_TERMS, extra=None):
    with open(path, encoding="utf-8") as fh:
        data = json.load(fh)
    auto = dict(data.get("auto") or {})
    review = dict(data.get("review") or {})
    if extra:
        with open(extra, encoding="utf-8") as fh:
            user = json.load(fh)
        auto.update(user.get("auto") or {})
        review.update(user.get("review") or {})
    return auto, review


def apply_auto(text, auto):
    """返回 (新文本, {误识词: 次数})。按误识词长度降序替换，避免短词先替换掉长词的一部分。"""
    hits = {}
    for wrong in sorted(auto, key=len, reverse=True):
        n = text.count(wrong)
        if n:
            hits[wrong] = n
            text = text.replace(wrong, auto[wrong])
    return text, hits


def scan_review(text, review):
    """只报告不替换。返回 {误识词: 次数}。"""
    return {w: text.count(w) for w in review if text.count(w)}


def main():
    ap = argparse.ArgumentParser(description="ASR 热词纠正：自动改高置信词，只报告低置信词")
    ap.add_argument("input", help="逐字稿文件路径")
    ap.add_argument("--terms", default=DEFAULT_TERMS, help="热词表 JSON（默认随脚本）")
    ap.add_argument("--extra", help="追加/覆盖的自定义热词表 JSON")
    ap.add_argument("--inplace", action="store_true", help="写回原文件（默认只打印报告）")
    ap.add_argument("--report", help="把命中体检报告写成 JSON 文件")
    ap.add_argument("--no-auto", action="store_true", help="只报告，不做自动替换（调试用）")
    args = ap.parse_args()

    auto, review = load_terms(args.terms, args.extra)
    with open(args.input, encoding="utf-8") as fh:
        original = fh.read()

    corrected = original
    auto_hits = {}
    if not args.no_auto:
        corrected, auto_hits = apply_auto(original, auto)
    review_hits = scan_review(corrected, review)

    print(f"[热词] 自动规则 {len(auto)} 条，命中 {len(auto_hits)} 条：{auto_hits}")
    print(f"[热词] 待人工确认 {len(review)} 条，命中 {len(review_hits)} 条：{review_hits}")
    unused = [w for w in auto if w not in auto_hits]
    if unused:
        print(f"[热词体检] {len(unused)}/{len(auto)} 条自动规则未命中（可考虑删除或扩写）：{unused}")
    if review_hits:
        print("[提示] review 命中处绝不自动改；请人工核对上下文后决定是否替换，拿不准标 [待确认]。")

    if args.inplace and corrected != original:
        with open(args.input, "w", encoding="utf-8") as fh:
            fh.write(corrected)
        print(f"[写入] 已更新 {args.input}")
    elif not args.inplace:
        print("[ dry-run ] 未改动文件；加 --inplace 才写回。")

    if args.report:
        with open(args.report, "w", encoding="utf-8") as fh:
            json.dump({"auto_hits": auto_hits, "review_hits": review_hits,
                       "unused_auto": unused}, fh, ensure_ascii=False, indent=2)
        print(f"[报告] {args.report}")


if __name__ == "__main__":
    main()
