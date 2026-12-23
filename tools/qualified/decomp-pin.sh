#!/bin/sh
# The zeldaret/oot commit every disc is built with. The extractor reads its tables and texture descriptions, so another commit
# can change the assets, and the disc is then not the one that was tested.
#   tools/qualified/decomp-pin.sh fetch    clone it into third_party/oot (one commit deep)
#   tools/qualified/decomp-pin.sh check    stop unless third_party/oot is an unmodified checkout of it
set -eu
PIN=269d03016cd0e3d7a0b8925e02b97a319c1d0e8d
URL=https://github.com/zeldaret/oot.git
D=$(cd "$(dirname "$0")/../.." && pwd)/third_party/oot

have() { [ -e "$D/.git" ] && git -C "$D" rev-parse -q --verify 'HEAD^{commit}' 2>/dev/null || echo none; }
stop() {
  echo "third_party/oot $1" >&2
  echo "This build needs zeldaret/oot at $PIN." >&2
  echo "Move $D away, then run: make decomp" >&2
  echo "After that, run make extract again: assets extracted with another checkout can differ." >&2
  exit 1
}
check() {
  at=$(have)
  [ "$at" != none ] || stop "is missing or is not a git checkout."
  [ "$at" = "$PIN" ] || stop "is at commit $at."
  [ -z "$(git -C "$D" status --porcelain --untracked-files=no)" ] || stop "has local changes."
}

case "${1:-}" in
  check) check ;;
  fetch)
    if [ -e "$D/.git" ] && [ "$(have)" = none ] || [ ! -e "$D" ]; then
      echo "Fetching zeldaret/oot $PIN -> $D"
      git init -q "$D"
      git -C "$D" fetch -q --depth 1 "$URL" "$PIN"
      git -C "$D" -c advice.detachedHead=false checkout -q --detach FETCH_HEAD
    fi
    check
    echo "decomp at $PIN" ;;
  *) echo "usage: $0 fetch|check" >&2; exit 2 ;;
esac
