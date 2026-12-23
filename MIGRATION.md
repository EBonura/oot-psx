# OoT renderer migration status

The port keeps its OoT-specific renderer where the shared engine does not reduce
measured work. Changes must preserve the selected visual policy and pass normal
cold gameplay journeys as well as source-bound renderer comparisons.

## Current architecture and pins

`components.lock.json` pins SDK `6f7381576a2bb4306bb28f36e42ccdf67feb3946`
and editor engine `6a5ae2868f78721c4d00f90bf593fcd522c10f77`. The pinned SDK
provides GTE projection/lighting, GPU packets, VRAM allocation and Rust build,
profile, hazard and stack checks. OoT owns room subdivision, material/fog rules,
scene draw configurations, collision, actors and texture animation.

Rooms retain PRM indexed triangles and the OoT packet writer. Original vertices
are projected once per chunk. Adaptive subdivision uses the harmonic screen
midpoint, canonical endpoint order and integer rounding at every recursive level.
The current policy is `WARP_PX = 8` (3 until 2026-11-10; 8 was chosen from the subdivision sweep), `SPLIT_MIN_PX = 12` and a 4,000-split frame
budget. Visibility, draw distance, LOD and material behavior are not optimization
controls. Existing N64 constant texture factors are baked at cook time.

SKM v4 uses a validated four-byte tagged material table without growing faces.
Legacy SKM versions remain supported. All seven shipping models are recooked;
All 145 textured records have a proven identity slot mapping. Only the six
identity-only tables use direct access; Ganondorf's mixed table retains the
general lookup, including its four shaded-flat faces.

## Completed work

| Concern | Current result |
|---|---|
| Component migration | Pinned SDK/engine replace the historical submodule; build tools and safety checks are shared. |
| Shared room writer trial | Retired as a shipping candidate: its apparent gain depended on a different subdivision policy, and its packet/sort behavior did not improve the equivalent OoT path. |
| Collision | OoT static lookup grid replaces full polygon scans. |
| Presentation | Pending presentation overlaps frame construction; observer metadata must be associated with the following completed display flip. |
| Room words | Native aligned triangle words, prepacked neutral texture packet words and a source-bound normal profile recover room performance. |
| Scene runtime | Normal New Game and House round-trip gates cover scene transitions, contacts, arena budgets and CPU/HW presentation. |
| Impa geometry | Complete logical cache loads and exact decoded-vertex compaction correct four faces; other source tuples remain unchanged. |
| Room texture coordinates | The cook used to store every coordinate in the GPU's 8 bits and moved each corner of a triangle on its own towards the median, so a tile repeated many times over one triangle drew stretched (about a third of the forest's ground and trunk pixels). A coordinate is now `u8 + 256 * bits` (the vertex's spare halfword, up to 1023 texels), one shift of whole tile periods per triangle, copies reused where neighbours agree (forest rooms 1.5 KB smaller, field 0.7 KB smaller). The renderer sends the few triangles with a corner past 8 bits through the splitting emitter, picks their mip level from the true coordinates, cuts one that does not fit 8 bits at that level along its widest edge and packs each piece with one period shift (`wide_uv.rs`). Triangles wider than 1023 texels are cut at cook time along shared edges (14 in the title field). `OOT_UVAUDIT_OUT` writes a per-triangle census of stored coordinates against the ROM's. |
| Actor constant color | Observed factors are baked for 95 adult and 36 boy faces; four Ganondorf faces use explicit flat materials. Geometry, UVs, normals, matrices and animation remain exact. The other 3,624 faces retain decoded texture samples; six existing room cooks remain byte-identical. |

The current source-bound material build passes ordinary 63/63, settled 59/59 and
House 61/61 strict checks. Installed ordinary also passes 63/63. Its matched
visible H259 view measures 8.16916360 fps: 4.89% above the accepted historical
matched target of 7.78801361, with a measured 0.57% cost against the preceding
8.21615817 control. These finite-window measurements are not general scene parity
or zero-cost claims. Fresh profile binding accepts 1,328 functions with no missing
or ambiguous entries; hazards are zero, scratch is 520/556 and image margin is
36,468 bytes. Detailed source, asset, performance and contact evidence is in the
material review (local notes, not published)
and landing receipt (local notes, not published).

## Open stage 3: cooked room work

Cook-time subdivision attributes and per-chunk fan plans remain uncompleted.
Two canonical-edge cache trials were rejected: 292 of 1,825 lookups hit, while
1,533 stores and 327,040 tag clears added work. Generation tags and one-use edge
bypass still regressed the matched view. See the
rejected fan receipts (local notes, not published).

The next package must remove work structurally. Static endpoint attributes and
ordered topology can be cooked; camera-dependent harmonic parameters, adaptive
edge decisions, projection, clipping and recursive rounding remain runtime work.
Measure the current matched room cost before selecting a representation. Preserve
primitive order and interpolation; do not introduce quad merging that changes
pixels, lower the visual policy or restore low-hit memoization. Any new format
needs explicit versioning, malformed-input coverage, legacy decoding, live-set
and scratch budgets, and full same-state CPU1/HW1/native-HW3 proof with every
entity measured. Normal-input ordinary, settled and House gates remain required.

Variable alpha, cull policy, disabled inherited-texture fallback, horse lighting,
scene gaps and the existing displaced/translucent native-HW3 House HUD circles
remain separate visual concerns. Retail reference captures are windowless Rust
captures with explicit scene/camera/phase limits; unmatched images do not establish
pixel parity.

## Detailed history and receipts

The complete pre-condensation document is preserved byte-for-byte in
MIGRATION-history-e9a57a64.md (local notes, not published),
SHA256 `6c4c386bd892c6e98c3e7fc4aa0ffc056b900ce4e84eb41b4eff49c9f62e1730`.
It retains every historical measurement, trial and limitation, including superseded
views and targets. Use current source-bound receipts for acceptance:

- Scene runtime state (local notes, not published)
- Room word review (local notes, not published)
- Impa landing (local notes, not published)
- Material review and known limits (local notes, not published)
