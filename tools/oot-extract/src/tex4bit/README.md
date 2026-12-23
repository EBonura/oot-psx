# 4-bit texture rules (oot-extract)

Every texture the cook emits is 4-bit (16 colours, palette index 0 = 0x0000 transparent when
needed). Anything with more colours is collapsed by `quant.rs`: k-means in Oklab weighted by
texel count, centres snapped to the 15-bit lattice, no dither (`CookOpts::dither` is 0).

Exceptions, on purpose:

- The title shield (`title.rs`, 160x160, 256 colours) stays 8-bit.
- Link's adult Hylian shield (a 32x64 MIRROR tile in the Link skeleton cook) is dithered
  (`CookOpts::dither`, strength 0.5).

## Pre-rendered backgrounds and panoramas (the rule)

Pre-rendered backgrounds are the textures most likely to look wrong at 16 colours, and OoT will
add more of them (market, castle grounds, shops, houses). `panorama.rs` treats them as a class:

1. Each 256x256 face is cut into the runtime's 16 x 16 quads. Every quad uses one of the face's 16
   palettes of 16 colours; the cook chooses which (it starts from 4 x 4 blocks, then moves each
   quad to the palette that renders it best, preferring its neighbours' palette), so a smooth patch
   such as a window's haze is not cut by a fixed block border. The blob carries the 16 x 16 map.
2. The cook prints two lines per face: how many quad borders change palette and the colour step
   across them (Oklab dE x 100, about 2 is just noticeable), and
   `background <name> face <n>: ... mean dE ..., p95 ...`.
3. A face over `REVIEW_MEAN_DE` (2.5, Oklab dE x 100) or `REVIEW_P95_DE` (6.0) makes the cook
   fail with the face named. A person looks at it (`tex4bit pano <data>` prints the error for 1,
   2 and 4 starting blocks per axis; the study page shows the 8-bit and 4-bit faces side by
   side), then sets `OOT_ALLOW_BACKGROUND_REVIEW=1` to accept it.
4. A new background must use `cook_face`; do not add a path that converts one silently.

`tex4bit` (this directory) is the study tool: `inventory`, `study`, `rewrite`, `pano`, `page`,
`diff`. It shares `quant.rs`, `color.rs` and `panorama.rs` with the cook.
