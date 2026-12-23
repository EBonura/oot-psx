# Controller prompt icons (vendored source)

`buttons.rs` is the PSoXide SDK's controller prompt module, copied unmodified, and `sticks.rs` its sibling for analogue stick
movement prompts (axes, not the L3 and R3 clicks), copied unmodified as well:

- Origin: `sdk/crates/psx-font/src/buttons.rs` of PSoXide at commit 6b9b55b4cdc897949d2e530614fb7b8ab8c2f374.
- SHA-256: ce00266733c5f6d1c7f6892f43170a19881d127c7ea8430bcc65ecfd90e7aa14 (checked by the test in `game/pad_font.rs`).
- `sticks.rs`: `sdk/crates/psx-font/src/sticks.rs` of PSoXide at commit 703fa3138, SHA-256
  0dbde1f4725b0187ffd1f12a705c1efe52f7978627c4bf41a09a65be7d5b0506 (same test). The text page's control stick cell is its 12 px ink
  tile of the stick the port moves with.
- Licence: GPL-2.0-or-later, as the SDK workspace.
- Why vendored: the SDK pinned by this repository predates the module. It is source only: the bakers take the tiles they need
  from the module's const functions; no tile sheet or palette file is stored. `game/pad_font.rs` (the build script) bakes the
  12 px ink tiles into the text page; `tools/oot-extract/src/pad_icons.rs` (the asset cook) puts the 16 px colour tiles and the
  palette into the HUD atlas, and ink tiles into the pause's page buttons and prompt symbols and the file select's controls
  strip. Which button each prompt shows comes from `game/bindings.rs`, the table the game reads the pad through.
- Update: replace the file with the same path of a newer SDK commit, change the commit and the SHA-256 here and in the test, and
  run `rustc --edition 2021 --test game/pad_font.rs -o <temp>/pad_font_test && <temp>/pad_font_test`
  and `cargo test --manifest-path tools/oot-extract/Cargo.toml pad_icon`. Never edit the file here.

These icons are the game's only controller visualisation. There is no build or player option.
