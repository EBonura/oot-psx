# Kokiri Forest cache layout trial

Use the order from the repository root for a non-PGO build.

```sh
export OOT_PLAIN_ORDER="$(cat tools/perf-gate/kokiri.order)"
```

Unset the variable to return to the default. Check the new link map each
time. The first three functions after the entry point in this trial are
split_model, set_proj and emit_fast_core. Keep the closure patterns before
the general render_chunk_colored match and leave the last three loader
and VRAM patterns together. The layout was selected by reducing collisions
between frequently sampled 16-byte code lines in the 4 KiB instruction
cache. The emulator replay measures whether this actually helps.

| Controller route | Default p89 | Reordered k94 |
| --- | ---: | ---: |
| Balcony ladder to eastern bend | 11.38 fps | 11.57 fps |
| Lower floor through eastern bend | 9.90 fps | 10.14 fps |
| East approach | 8.18 fps | 8.47 fps |
| Hold at the fence | 7.35 fps | 7.62 fps |
| Walking intervals within four refreshes | 102/370 | 120/378 |
| Longest walking interval | 8 refreshes | 9 refreshes |

These are local e87 emulator results. The walk uses controller polls and
position thresholds, ending at X -584, Z 668. The fence adds 165 neutral
polls. Frame intervals use emulated bus cycles between buffer flips.
The nine-refresh interval on the eastern bend and the house's slower
95th percentile warrant more testing before changing the default.
