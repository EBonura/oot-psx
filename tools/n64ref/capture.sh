#!/usr/bin/env bash
# Compatibility adapter for n64ref title-parity. Captures only software pixels
# from the windowless Rust libretro frontend. Title frame offsets in parity.rs
# are historical and must be aligned by scene before interpreting metrics.
set -euo pipefail

frames="${1:?usage: capture.sh frame[,frame,...] [outdir]}"
outdir="${2:-/tmp/n64ref}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
rom="${ROM:-$repo/rom/baserom.z64}"
core="${N64_CORE:-$HOME/Library/Application Support/RetroArch/cores/mupen64plus_next_libretro.dylib}"

if [ -n "${RETAIL_CAPTURE:-}" ]; then
  capture="$RETAIL_CAPTURE"
elif [ -n "${CARGO_TARGET_DIR:-}" ]; then
  capture="$CARGO_TARGET_DIR/release/retail-capture"
else
  echo "Set RETAIL_CAPTURE to the built windowless Rust frontend, or set CARGO_TARGET_DIR." >&2
  exit 2
fi
if [ ! -x "$capture" ]; then
  echo "Missing retail-capture binary at $capture. Build tools/n64ref with a private CARGO_TARGET_DIR." >&2
  exit 2
fi

"$capture" --core "$core" --rom "$rom" --out "$outdir" --frames "$frames"
IFS=',' read -ra flist <<< "$frames"
for f in "${flist[@]}"; do
  padded="$(printf '%06d' "$f")"
  sips -s format png "$outdir/n64-$padded.ppm" --out "$outdir/n64-$f.png" >/dev/null
  printf '%s\n' "$outdir/n64-$f.png"
done
