# Measure the Kokiri walk during an existing controller replay

The tuned build reached **11.59 fps moving** in the calibrated NTSC emulator. The eastern floor and the turn that follows it still miss 15 fps every frame. The comparison used local builds on the same code and assets. It needs console confirmation.

| Controller movement | Previous order | Tuned order |
|---|---:|---:|
| Whole walk | 11.401 | 11.588 |
| Northwest lower floor | 10.778 | 10.946 |
| North village ramp | 12.652 | 12.809 |
| North ramp bend | 12.921 | 13.261 |
| West ramp | 11.245 | 11.557 |
| South upper ramp | 11.352 | 11.550 |
| East upper floor | 9.734 | 9.881 |
| South upper bend | 9.122 | 9.260 |
| Intervals at four video fields or fewer | 28 of 170 | 36 of 172 |
| Longest interval in fields | 7 | 7 |

<details><summary>Apply the measured link order</summary>

From the project root, run the normal non-PGO release build with this environment variable set.

```sh
export OOT_PLAIN_ORDER="$(cat tools/perf-gate/kokiri-aligned.order)"
```

The control used `kokiri-static.order`. Unset `OOT_PLAIN_ORDER` for the game’s default order. The two local images used commit `c3dea372` and a 2 MB target. The tuned layout leaves 588 resident bytes and 2,476 bytes in the tightest overlay. Check the link map again after compiler, scene, or SDK changes. This order came from the SDK instruction cache simulator using the first 14 functions and function groups of the previous file. The final three loader and VRAM groups stayed in place.

The control was n20gc. The tuned image was n20gd. The preceding pair, n20fz and n20ga, improved from 11.347 to 11.524 fps with the same layout change. Their extra room files had a vertex colour conflict fixed in the later pair. Use the later pair for visual comparisons. Input timing and camera position vary with the frame rate.

</details>

<details><summary>Reuse a full Classic or Modern route</summary>

Run the existing gate in verbose mode, recording both its console output and the tick CSV. Keep the usual assertions and include these watches in the gate arguments.

```sh
-v --tick-log trace.csv \
  --tick-log-ram LOAD=OOT_LOAD_ERROR --tick-log-ram MUSIC=OOT_MUSIC_LOAD_ERROR \
  --tick-log-ram SCENE=OOT_SCENE_ID --tick-log-ram PAUSE=OOT_PAUSE_STATE \
  --tick-log-ram X=OOT_PLAYER_POS --tick-log-ram Z=OOT_PLAYER_POS+8
```

From the project root, feed the saved output to the analyzer.

```sh
cargo run --release --locked --manifest-path tools/perf-gate/Cargo.toml \
  --example kokiri-motion -- run.log trace.csv
```

The analyzer finds the seven named legs beginning at `northwest lower floor`. Their starting step differs between the two control schemes. It checks the scene, load and music flags, pause state and final position. For each pair of consecutive presented frames within a leg it measures elapsed CPU cycles if Link moved in the horizontal plane. A stationary pair contributes to a separate count. Each frame rate is 33,868,800 multiplied by the number of moving intervals and divided by their total cycles. Field counts use the NTSC emulator calibration of 571,236 cycles. Cross-leg gaps, stationary frames, menus and transitions are outside this metric. These checks cover only the measured window. Read the journey verdict separately.

On n20gd the full Classic and Modern logs gave 11.616 and 11.590 fps respectively. Both had 37 of 173 moving intervals at four fields or fewer. Older reports combined the two northern steps and grouped the final southern turn with the eastern floor. Splitting them exposes that turn as the slowest part of this walk.

</details>
