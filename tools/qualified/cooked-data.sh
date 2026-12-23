#!/bin/sh
# data/ is cooked from the ROM by hand (make extract, make guard-extract), is never committed, and the disc build takes it as it is.
# A cooker change therefore reaches a disc only where someone cooked again. cooked-data.sha256 is the committed list of what
# the committed cooker writes: its first line names the cooker's sources, every other line one cooked file by content.
#   tools/qualified/cooked-data.sh check    stop unless data/ is what this cooker writes (the disc build runs this)
#   tools/qualified/cooked-data.sh stamp    rewrite the list after a full cook with a changed cooker; commit it with the change
# File times say nothing here (a copy or a clone renews them), so only contents count. The .txt reports never reach a disc.
set -eu
export LC_ALL=C
R=$(cd "$(dirname "$0")/../.." && pwd)
LIST=$R/tools/qualified/cooked-data.sha256
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT

# The extractor, the shared crates it is built from, the scene table and the recipes that call it (without their comments).
cooker() {
  cd "$R"
  {
    find tools/oot-extract/src -type f; echo tools/oot-extract/Cargo.lock; echo tools/oot-extract/Cargo.toml; echo scenes/scenes.toml
    awk '/^\[\[package\]\]/ {n = ""; s = 0} /^name = / {gsub(/"/, "", $3); n = $3} /^source = / {s = 1} /^$/ {if (n && !s) print n; n = ""} END {if (n && !s) print n}' \
      tools/oot-extract/Cargo.lock | grep -v '^oot-extract$' | while read -r crate; do
      d=
      for at in .psoxide/crates .psoxide/sdk/crates; do [ ! -f $at/$crate/Cargo.toml ] || d=$at/$crate; done
      [ -n "$d" ] || { echo "cooked-data: shared crate $crate is not in .psoxide" >&2; echo missing/$crate; continue; }
      find -L $d -type f \( -name '*.rs' -o -name Cargo.toml \) -not -path '*/target/*'
    done
  } | sort | tr '\n' '\0' | xargs -0 shasum -a 256 > "$T/cooker"
  awk '/^extract:/ {on = 1} (on || /^[A-Z_]*_IDS *[:?]?=/ || /^(ROOM|SCENE) *[:?]?=/) && !/^[ \t]*#/' Makefile >> "$T/cooker"
  shasum -a 256 < "$T/cooker" | cut -d' ' -f1
}
files() { cd "$R/data" && find . -type f ! -name '*.txt' ! -name .DS_Store | sed 's#^\./##' | sort | tr '\n' '\0' | xargs -0 shasum -a 256; }

case "${1:-}" in
  check)
    [ -d "$R/data" ] || { echo "data/ is missing: run the extract commands in README.md" >&2; exit 1; }
    bad=0
    if [ "$(sed -n 's/^cooker //p' "$LIST")" != "$(cooker)" ]; then
      echo "The cooker (tools/oot-extract, its shared crates, scenes/scenes.toml or the Makefile's extract recipes) is newer than the" >&2
      echo "list of what it writes. Run the two extract commands in README.md, then tools/qualified/cooked-data.sh stamp, and commit the list." >&2; bad=1
    fi
    files > "$T/now"; grep -v '^cooker ' "$LIST" > "$T/want" || true
    # A file outside the list is left over from an older cooker: the list names all a full cook writes, so nothing can need it.
    awk 'NR == FNR {want[$2] = $1; next} {if (!($2 in want)) print "leftover, unused: data/" $2 > "/dev/stderr"; else if (want[$2] != $1) print "  stale    " $2; seen[$2] = 1}
         END {for (f in want) if (!(f in seen)) print "  missing  " f}' "$T/want" "$T/now" | sort > "$T/bad"
    if [ -s "$T/bad" ]; then
      echo "data/ is not what the committed cooker writes ($(wc -l < "$T/bad" | tr -d ' ') files). Cook again with the two extract commands in README.md:" >&2
      head -40 "$T/bad" >&2; bad=1
    fi
    [ $bad = 0 ] || exit 1
    echo "cooked data: $(wc -l < "$T/want" | tr -d ' ') files match the committed cooker" ;;
  stamp)
    c=$(cooker); files > "$T/now"; { echo "cooker $c"; cat "$T/now"; } > "$T/list"
    [ ! -f "$LIST" ] || diff "$LIST" "$T/list" | sed -n 's/^> [0-9a-f]\{64\}  /  now  /p; s/^< [0-9a-f]\{64\}  /  was  /p' || true
    cp "$T/list" "$LIST"; echo "stamped $(wc -l < "$T/now" | tr -d ' ') files" ;;
  *) echo "usage: $0 check|stamp" >&2; exit 2 ;;
esac
