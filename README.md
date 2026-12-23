# oot-psx

A native PlayStation port of *The Legend of Zelda: Ocarina of Time*, written
in Rust with [PSoXide](https://github.com/EBonura/PSoXide). The port is in
progress. Today it is playable from Link's house through the Great Deku Tree
and Gohma to Saria's farewell and the first steps on Hyrule Field.

## Build a private disc from your ROM

Use your own **NTSC 1.2** cartridge dump in big-endian `.z64` format
(33,554,432 bytes). Renaming another byte order does not convert it.
Keep the ROM, converted assets and disc image private.

Use a checkout path without spaces. On macOS, install the command line
tools, Git, Make, rustup, Python 3 and zsh. Keep at least 7 GiB free
through the build. The first run needs internet access. Rustup selects
the pinned nightly and builds the target from source.

```sh
git clone https://github.com/EBonura/oot-psx.git
cd oot-psx
rustup show
mkdir -p rom
cp "/path/to/your/NTSC-1.2.z64" rom/baserom.z64
make components
make decomp
make extract
```

Replace the quoted path with your file. The SDK goes in `.psoxide/`.
The decompilation checkout supplies tables and texture descriptions.
`make decomp` fetches the one commit this build is tested with, and the
build stops if the checkout is at another one.
If `segments.csv` or XML files are missing, check that `make decomp`
finished before retrying extraction.

Run the following from the same repository root. Use an empty output
directory for a new build. This script creates all overlays from the same
link and checks memory, hazards and the stack before packing the CD.

```sh
export OOT_FEATURES=slotkit,castgear,pausemem,routecheck,guard-stab,moving-guard
export OOT_INLINE_THRESHOLD=55 OOT_PGO=0
make guard-extract FEATURES="$OOT_FEATURES"
tools/qualified/build-disc.sh "$PWD" "$PWD/build/retail"
```

The build stops if `data/` is not what this version's extractor writes,
for example after an update. Run both extract commands again then.

Open **build/retail/disc/oot-psx.cue**. Leave the matching BIN next to
it. Look for the final `DISC` line. A partial output after a failed
guard is unusable. The older `make build` and `make disc` targets use
a different link path that overflows the current memory layout.

## Layout

```text
game/                 The Rust PSX-EXE crate
tools/                Rust host tools: oot-extract (ROM to PS1 formats), checks, build scripts
tests/                Gate journeys and recorded inputs for the emulator checks
docs/                 Notes on scenes, memory and the Deku Tree
scenes/, pgo/         Load plans, pack order and the committed function order
.psoxide/             Pinned PSoXide SDK and host tools (make components; git-ignored)
rom/                  Put baserom.z64 here (git-ignored)
```

The crate lives under `game/` (not the repo root) so its PSX-target
`.cargo/config.toml` can't leak onto host tools like `mkisopsx`.

## Credits

This port closely follows the [zeldaret/oot](https://github.com/zeldaret/oot)
decompilation. Most game logic was written by reading it: the order of the
code, many function and variable names, constants and tables come from it,
and the build reads its segment tables and asset descriptions to convert
your ROM. The port wouldn't exist without the work of the zeldaret
contributors. Their repository isn't included here; `make decomp` fetches
one pinned commit of it.

[PSoXide](https://github.com/EBonura/PSoXide) is the Rust PS1 SDK and
emulator the game is built and tested with.

This is an unofficial fan project, not affiliated with or endorsed by
Nintendo.

## License

The original code in this repository is licensed under
[GPL-2.0-or-later](LICENSE). That licence covers only what the author
wrote. It doesn't cover Nintendo's game or the decompilation, whose
reconstruction of Nintendo's code is published without a licence; see
the notice at the end of [LICENSE](LICENSE). No ROM, ISO or Nintendo
asset is included. Everything in `data/` and `build/` is made from your
own ROM at build time and stays private.
