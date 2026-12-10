#!/usr/bin/env bash
# Extract keyframes from a local video at given timestamps (seconds).
# Usage: extract_frames.sh <video-file> <out-dir> <t1> [t2 ...]
set -euo pipefail

VIDEO="${1:?video file required}"
OUT="${2:?output dir required}"
shift 2

mkdir -p "$OUT"
for t in "$@"; do
  ffmpeg -loglevel error -ss "$t" -i "$VIDEO" -frames:v 1 -q:v 2 "$OUT/f_${t}.jpg" -y
  echo "frame at ${t}s -> $OUT/f_${t}.jpg"
done
echo "--- files ---"
ls -lh "$OUT"
