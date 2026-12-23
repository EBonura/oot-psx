# Static room pipeline

**Local experiment.** The highest average was 10.707 fps in motion. Only
12 of 160 moving intervals fit four refreshes. The east approach needs
about 40% less time for a 15 fps average. No hardware test or release.

| Trial | Moving fps | East fps | Within four | Worst refreshes |
| --- | ---: | ---: | ---: | ---: |
| k132 prior renderer | 10.628 | 8.982 | 19/159 | 8 |
| k134 MIPS vertex staging | 10.652 | 8.830 | 15/159 | 8 |
| k135 single projection routine | 10.561 | 8.805 | 7/158 | 8 |
| k137 combined first run | 10.578 | 8.830 | 7/157 | 8 |
| k138 grouped link order | 10.614 | 8.925 | 14/157 | 8 |
| k139 Rust vertex staging | 10.665 | 8.982 | 9/161 | 7 |
| k140 MIPS leaf texture deltas | 10.707 | 8.983 | 12/160 | 8 |

One cold e87 run per row. Same input script and PVS room. Measure adjacent
flips with actual movement during the same directional step. Timing varies
with the compiled layout and the number of sampled frames. These differences
do not establish a repeatable speedup. Keep k140 experimental.

<details><summary>Build and validation</summary>

Use OOT_PLAIN_ORDER from kokiri-static.order for k138 through k140. The
default order remains unchanged. Build with the normal hazard and stack
guards. The k136 prototype failed at 456/364 bytes. k137 onwards returned
from the classifier before packet submission and passed at 344/364 bytes.
k140 had 6,604 bytes of link headroom and 84 bytes of minimum arena slack.

From the repository root, check the final uncompressed image and matching map.

```sh
rustc --edition 2021 -O tools/perf-gate/examples/room-schedule.rs -o /tmp/room-schedule
rustc --edition 2021 -O tools/perf-gate/examples/room-mip.rs -o /tmp/room-mip
/tmp/room-schedule "$EXE" "$MAP"
/tmp/room-mip "$EXE"
```

The scheduling check counts straight-line instructions in the shared projection
routine. The hand-coded version had 85 and Rust had 65. The texture test
interprets the linked scalar arithmetic for 1,048,576 UV triples. It checks
the GTE command order but cannot measure console timing. A separate host
simulation of the packet dispatcher passed 177,152 queues, including proxy,
split and wide-cut cases. Both k140 routes passed. Four of twenty captures
matched k132 exactly. Camera and animation phase varied. Visual equivalence
requires a comparison at the same simulation state.

</details>
