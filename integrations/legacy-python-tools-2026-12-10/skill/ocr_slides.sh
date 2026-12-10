#!/usr/bin/env bash
# 对关键帧目录跑中文 OCR，产出可检索的幻灯片文本。
#
# 用法：ocr_slides.sh <帧目录> [输出文件]
#   默认输出：<帧目录>/slides_ocr.txt
#
# 注意（本机实测）：
#   1. tesseract 在本沙盒下读不到 /tmp 里的图片，会把文件当成不存在。
#      因此**先归档到 vault 的 Attachments 目录再跑本脚本**，不要在 /tmp 上跑。
#   2. 360p 抽帧 + 讲者站在画面左侧，OCR 只适合快速定位术语/页码，
#      正式引用必须以 ViewImage 人工读图为准。
set -euo pipefail

DIR="${1:?frame directory required}"
OUT="${2:-$DIR/slides_ocr.txt}"

if ! command -v tesseract >/dev/null 2>&1; then
  echo "找不到 tesseract，跳过 OCR（不影响主流程）" >&2
  exit 0
fi

: > "$OUT"
shopt -s nullglob
for f in "$DIR"/*.jpg "$DIR"/*.png; do
  b="$(basename "$f")"
  echo "=== $b ===" >> "$OUT"
  tesseract "$f" stdout -l chi_sim+eng --psm 6 2>/dev/null | grep -v '^$' >> "$OUT" || true
done
echo "OCR 文本: $OUT ($(wc -l < "$OUT") 行)"
