# N64 RAM ground-truth dumper

Reads the real N64's RAM to settle parity questions (camera eye/at/fov, actor
positions) instead of eyeballing frames. Used to PROVE the title camera is
faithful (cs150 eye/at/fov match the PS1 port exactly).

## One-time setup (debugger-enabled mupen core)

The brew `mupen64plus` core is NOT built with the debugger API, so
`DebugMemGetPointer` returns UNSUPPORTED. Rebuild the core with `DEBUGGER=1`:

```bash
brew install binutils            # provides libopcodes/libbfd for the debugger
git clone --depth 1 --branch 2.6.0 https://github.com/mupen64plus/mupen64plus-core.git /tmp/mupen64plus-core
cd /tmp/mupen64plus-core/projects/unix
export PKG_CONFIG_PATH=/opt/homebrew/lib/pkgconfig
export CPATH=/opt/homebrew/include:/opt/homebrew/opt/binutils/include
export LIBRARY_PATH=/opt/homebrew/lib:/opt/homebrew/opt/binutils/lib
make all DEBUGGER=1 OSD=0 NEW_DYNAREC=0 -j4
```

## The readers (Rust, std only)

`cd tools/n64ref && cargo build --release` builds `n64ref`: `csframe`, `find-cam`,
`posframe`, `print-rider`, `rider-mount` read a dump, and `title-parity` runs the PS1
vs N64 title capture loop (it needs `warpcheck` built for the compare panels).

## Build + run the dumper

```bash
clang tools/n64ref/n64dump.c -I/tmp/mupen64plus-core/src/api -o /tmp/n64dump
# dump full 8MB RDRAM at an emulator VI frame (from power-on; emu = cs + 235):
/tmp/n64dump rom/baserom.z64 558 /tmp/rdram.bin    # 558 = title cs323
tools/n64ref/target/release/n64ref find-cam /tmp/rdram.bin cs323
```

RDRAM is 32-bit word-byteswapped: read as little-endian `<f4`/`<u4` and floats
come out correct. The OoT `Camera` struct is `at`@+0x50, `eye`@+0x5C, `up`@+0x68,
`eyeNext`@+0x74, `fov`@+0xFC (see third_party/oot/include/camera.h). `n64ref find-cam`
locates it by the structural signature (unit `up`, fov in range, eye≈eyeNext).

## Rider skeleton comparison (n64ref print-rider)

The title Link-on-Epona rider is too motion-blurred / logo-occluded to compare
visually, so diff the skeleton DATA instead:

```bash
/tmp/n64dump rom/baserom.z64 570 /tmp/rd.bin            # cs335 (emu = cs + 235)
tools/n64ref/target/release/n64ref print-rider /tmp/rd.bin
```

Prints the live SkelAnime jointTable (per-limb joint rotations) + curFrame for the
Player and En_Horse actors. NTSC-1.2 offsets (found empirically by SkelAnime
signature, 0x10 less than the decomp headers): Player skelAnime @actor+0x1A4,
En_Horse skin.skelAnime @actor+0x19C. Note both share curFrame (rider clock ==
Epona clock, z_player.c) and it is FRACTIONAL (e.g. 19.20) -- the N64 interpolates
joints sub-frame. Diff these angles against our extracted SKM anim frame / runtime
pose to validate the rider bone-for-bone.
