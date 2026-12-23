#!/bin/sh
# Fail when guest source names a 64/128-bit integer or a float type (the SDK's `psoxide-dev no64-scan`, from the
# hydrated .psoxide, holds the rules and the allow marker). There is no exempt file: wide arithmetic is
# psx_math::Wide, enforced in the SDK. Run from anywhere. The link-map symbol gate
# (.psoxide/tools/guest_symbol_gate.sh, the SDK copy) is the other half: it proves no 64-bit divide or soft-float routine is linked.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cargo run -q --release --manifest-path "$root/.psoxide/Cargo.toml" -p psoxide-dev --target-dir "$root/.psoxide/target" -- no64-scan "$root/game/src"
