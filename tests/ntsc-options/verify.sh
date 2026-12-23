#!/bin/sh
# Pass a fresh output directory, outside the checkout. Host-only differential test.
set -eu
out=${1:?provide a fresh test output directory}
mkdir "$out"
out=$(cd "$out" && pwd)
cd "$(dirname "$0")"
src=../../third_party/oot/src/overlays/gamestates/ovl_file_choose/z_file_nameset.c
sed -n '/^static u8 sSelectedSetting;/,/^}/p' "$src" >"$out/original.inc"
sha256sum "$src" "$out/original.inc" options.rs driver.c compare.rs
cc -std=c11 -Wall -Werror -I"$out" driver.c -o "$out/oracle"
rustc --edition 2021 compare.rs -o "$out/candidate"
cd "$out"
./oracle >expected
./candidate >actual
test "$(wc -l < expected)" -eq 3136
cmp expected actual
echo '3136 NTSC menu transitions and ordered sound events passed'
