# Kokiri Forest cache trials

**Local only, 15 fps still open.** The retained k132 code averaged 10.628 fps
on the e87 moving replay. It freed 1,504 bytes of link space. The east
approach still needs about 40% less time per frame to reach 15 fps on average.

| Trial | Change | Moving fps | East fps | ≤4 refreshes | Worst |
|---|---|---:|---:|---:|---:|
| k114 | Baseline | 10.554 | 8.830 | 7/157 | 8 |
| k129 | Shared triplet shading and packed sort entries | 10.577 | 8.925 | 9/157 | 7 |
| k130 | k129 plus clear terrain color shortcut | 10.407 | 8.557 | 19/155 | 8 |
| k131 | k130 plus scratchpad links and clip word reads | 10.467 | 8.719 | 5/158 | 8 |
| k132 | k129 plus scratchpad links and clip word reads | 10.628 | 8.982 | 19/159 | 8 |
| k133 | k132 plus room visibility codes in scratchpad | 10.439 | 8.719 | 2/156 | 8 |

The terrain shortcut and outcode queue were reverted. Each build used the
same room, link order and cold input script. Count consecutive flips in a
single directional step with actual player displacement. One run per build
does not establish a repeatable timing gain. The separate stationary east
hold was 7.76 fps on k132 versus 7.70 baseline.

<details><summary>Validation and scope</summary>

All five trials passed both journeys and build guards. Link space increased
from 1,180 to 2,684 bytes. The tightest scene arena still has only 84 bytes.
Projection code shrank from 4,292 to 3,196 bytes and the decoder from 1,076
to 820. Bucket heads occupy 256 bytes and links can use the remaining 768
only after restoring the RAM stack. More than 384 entries use RAM.

Twelve host tests passed across clippack, room_color and skeleton_depth.
Old and new decoders agreed on 1,922,133 values from 29,600 frames in 62
standalone packed banks on k132. A host harness with simulated scratchpad
checked 3,204 lists against stable bucket ordering including overflow.
Eight of 20 input-timed captures matched exactly. Camera and animation phase
differ in others. Rendering equivalence and console timing remain unverified.

</details>
