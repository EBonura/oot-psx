# Renderer word checks

Run after the pinned SDK is present:

```sh
cargo test --release --manifest-path tools/renderer-check/Cargo.toml
```

The host package imports the actual shipping PRM parser and checks legacy/current
triangle decoding. The default recovery feature activates its build script to extract
the current TexSlot declaration and methods without PSX upload code.
Additional recovery tests cover base/section/chunk alignment and bounds,
eight-byte triangle layout, all flag/material-key combinations, and all
16-bit CLUT/page patterns across supported blend/raw/dither/window modes.
The PSX target and these host checks use little-endian native PRM arrays;
triangle word helpers explicitly interpret their packed words as little endian.

Packet reconstruction requires neutral tint. All actual slot constructors use
TextureMaterial::new; animation copies the whole slot. Composite draw tint is
applied only to a temporary material. Opaque override preserves a stored
nonopaque mode, matching the previous path. The test exercises that case.

The imported guest module is excluded from host formatting. Its source locations
belong to the portable sample profile; incidental formatting changes require a
new binding/build/performance receipt even when Rust semantics are unchanged.

SKM checks import the shipping v5 parser and exercise malformed section,
tree, face, matrix, normal, animation, texture and swap references before
typed slices. All 128 material entries and index127 are valid. Reserved tags
and fields reject. A nonzero texture tail offset leaves only the palette in
the SKM. The tests check palette bounds and decode offsets in four-byte units.
The extracted renderer helpers check every shade/tint byte pair for legacy
rounding, the eight-byte projected vertex for clamp rejection, and separate
depth storage for full-width summation. Explicit flat faces evaluate full SHADE
separately. A recording stub checks the flat helper's authored and flagged
normal dispatch and flex matrix selection without modeling GTE arithmetic.
All 19 flat faces in the cooked Ganondorf horse mesh exercise
the flat packet helper under synthetic screen coordinates. Setting
OOT_FLAT_FIXTURE_WORDS writes their GP0 words for a bounded raster fixture.
This is no claim about retail projection, pose or lighting. Identity material
tables bypass render-time loads only after constructor validation; permuted
and flat tables retain the general lookup. The actual scratch-entry guard rejects
zero, mismatched and over-limit limb counts before matrix-indexed work.

Set OOT_SKM_BASELINE_DIR and OOT_SKM_CANDIDATE_DIR to directories containing
all seven named shipping assets to additionally check that the parser takes them.
