# Kokiri occlusion audit

**Local only.** No new runtime mask or draw suppression. On the moving e87
replay the existing renderer averaged 10.554 FPS and met the four-refresh
budget on 7 of 157 intervals. A separate offline visibility pass found no
whole groups or villager proxies to reject across the 36 PVS1 intervals.

## Reproduce

Use a PRM4 room with the PVS1 table from visibility.rs, the matching
spot04_room_0.oact, and a fresh moving views trace. From the port root run

```sh
rustc --edition=2021 --test tools/perf-gate/examples/occlusion.rs -o /tmp/occ-tests
/tmp/occ-tests
rustc --edition=2021 -O tools/perf-gate/examples/occlusion.rs -o /tmp/occ
/tmp/occ "$ROOM" data/scenes/spot04_room_0.oact "$TRACE" > "$REPORT"
```

The gate trace needs X, Z, flipped and step from the usual Kokiri replay.
Add these words to the same gate run. Resolve SOFT_PROJ_H from the matching
game map. W16 holds the first two NPC IDs and the first packet count. W20 holds the
second count in its low half. For three residents, W20 also holds the third
ID in its high half, and W68 holds the third packet count.

```sh
for i in 4 8 12 16 20 36 40 44 48 52 56 60 64; do
  args+=(--tick-log-ram "W$i=OOT_GATE_STATE+$i")
done
args+=(--tick-log-ram "H=$SOFT_PROJ_H")
```

Use the last fully published camera before each moving flip. Compare the
endpoint and pace with a normal run. One sample per same-step moving pair.
Rows for different modes repeat the same views. Never sum across modes.

## How to interpret the results

The offline pass decodes 1,220 static triangles in 59 groups, with 906
candidate opaque faces after checking blend flags, texture pixels, palettes
and mip levels. It stores farthest blocker depth at each covered pixel.
A target needs all pixels of its projected rectangle covered, with more
than 64 depth units of separation. This guard is a heuristic. The tool does
not model exact OT ties, saturation, animated materials, packet exhaustion,
GTE rounding or every split. Output is diagnostic only.

| Mode | Views | Candidate hidden triangles | Whole groups | Hidden NPC start volumes |
|---|---:|---:|---:|---:|
| Ideal projected coverage | 157 | 15,075 | 352 | 28 |
| Erode individual edges | 157 | 5,133 | 89 | 5 |
| Require fully on-screen blockers | 157 | 914 | 3 | 0 |
| Exclude potential splits | 157 | 396 | 0 | 0 |
| One tight interval per sample | 157 | 6 | 0 | 0 |
| Existing camera intervals | 36 | 0 | 0 | 0 |
| Existing intervals with relaxed blocker rules | 36 | 0 | 0 | 0 |

Counts are occurrences, including repeated objects. The two interval rows
use fitted camera boxes, independent of frame counts. The tight row uses
±1 in each rotation and translation component. The audit tests individual
blocker interiors. It leaves gaps around shared edges. An offline method
that proves coverage across connected surfaces could give different results.

The NPC test uses 100-unit envelopes around ten OACT starts, expanded to
104 for intervals. Actual EnKo and Saria submissions come from the frame
snapshot. Across 157 frames, ID 14 and ID 72 appeared 13 times each and
accounted for 6,365 packets in total. No submitted ID's spawn proxy was
fully covered even in the ideal mode. Spawn positions can differ from live
positions. The gate list excludes Link, Mido and other separate passes.
Do not use this list as a runtime mask. Any integration needs current pose
bounds, and must preserve updates, focus, attention and shadow work.

## Connected surfaces and the moving replay

Pass a new OBJ path after "$TRACE" to export the private diagnostic mesh.
The cooker welds 906 eligible opaque triangles at 587 distinct positions.
At each depth threshold it cancels opposing shared edges before eroding
uncertain boundaries. Both directions use identical endpoint ordering
for raster arithmetic. Seven host tests cover seams, gaps, clipping,
animation bounds and depth, including 256 shared-edge variations.

| Strict coverage test | Mean pixels covered | Possible additional group skips |
| --- | ---: | ---: |
| Individual views | 22,507 | 18 |
| ±1 rotation and translation | 13,587 | 0 |
| 36 PVS camera intervals | 3,443 | 0 |

The previous isolated interiors covered 642 pixels per interval. Even
individual views saved only 184 of 167,266 candidate vertex references
after off-screen rejection. No submitted villager matched a covered
spawn proxy. Depth guards, ordering, clipping, subdivision, live poses
and packet exhaustion still preclude promoting these estimates to masks.

### Separate off-screen table experiment

Append `--weighted` after the output path in the visibility example to
prioritize intervals by projected work. The default reproduces the
baseline room byte for byte. The optional table fits the same 123,536-byte
room and uses the identical executable. Neither version uses the shell.

| e87 emulator | Moving FPS | Within 4 refreshes | Worst refreshes | Moving east FPS |
| --- | ---: | ---: | ---: | ---: |
| k114 baseline | 10.554 | 7/157 | 8 | 8.830 |
| k128 weighted | 10.549 | 9/158 | 8 | 8.893 |

Both k128 journeys passed. Seventeen of twenty snapshots matched exactly.
Village 3, village 6 and the held east view differed. Checkpoints are
input-timed and visual parity remains unproven. Keep the baseline.
