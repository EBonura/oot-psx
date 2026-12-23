# House pad fragments

These PXITAPE2 fragments contain ordinary analog pad bytes recorded from a full
cold New Game run. No RAM writes, teleports, saved states or gameplay changes
were used. The gate first follows the full original prologue and reaches exported
camera depth 798; the approach starts at completed poll 3388. The House fade and
strict entry checks remain between approach and return. The return starts at
poll 3632. Header poll binding prevents an arbitrary shifted replay.

Final source base aa1f97f2f12cd7982f6f8a50b7ffac9355fc552f plus native room words,
neutral packet words, guarded PRM decoding and normal-only nopgso profile.
Final BIN SHA256: 066deccd8eb737de3132a202c1bd6c5c81d02b54700780ac9f2245a4addbd108.
Full cold tape SHA256: e3f9d3479a959dba3a320eca076924b457a40d0078e966519421df3b4cfa7a0c.

| Fragment | SHA256 |
| --- | --- |
| room-word-house-approach.pxtape | c9ea412e0a1834938ec01121ccde55e8aa52ec7e5be3b1058b8d31ea33af8c45 |
| room-word-house-return.pxtape | 2bd3b38dc47f60df461097865f8215aa5afe5145aa92a1f3c7ddeebec3be7ab9 |

Recorder sources and exact dependency linkage are retained with the measurement
package `oot-room-perf-2026-10-11`: adaptive2-controller.rs SHA256
a5ba8f2ccfcd4f94ec369e81f345b99aca3329345a213190c5790b7eee60cb08;
adaptive-return.rs SHA256 3aad166f73a17751f458c4e1fb7d348a69be66d5cb8e6468679eba835ef5af98.
ADAPTIVE-DEPENDENCIES.md binds their 90fe66e emulator source and native-JIT
dependencies. The unchanged WP02 control uses its original maintained House
route. Both cold routes pass all 61 strict checks and enter and leave the same
scenes with two contacts and two handoffs.

## Complete Impa loads

The Impa cook correction changes prologue vertex work and normal pad cadence.
The existing controller sources and dependency binding above recorded new full
cold runs. The maintained House journey uses the following fragments, with
completed poll bindings 3389 for approach and 3633 for return. No state writes
or gameplay edits were used. Both the controlled asset-only diagnostic and the
fresh source build pass the same 61 strict checks, including entry and exit.

Fresh BIN SHA256: d3bb3d9a29454eddc9020f36318f7cffc61313a74553d3d043f5a2c186c80b55.
Full approach recording SHA256: a25284377eba8c57d70cc4ca7fbe201ddf96e9687a404e35b9dc2799ccf61599.
Full return recording SHA256: 197548fe9b3614dc587e736903230e93dfe02917b37f4e0c155f0d712982e374.

| Fragment | SHA256 |
| --- | --- |
| impa-load-house-approach.pxtape | 66d4dc5fae921b2f1e95b4fb429c5cb20e3a62f3ddbee2f57bda27cfc59dd1bd |
| impa-load-house-return.pxtape | f3297d2648b645461fc5c0607d837f2fabdd3e8b9130bfe3a4ef2f4eb8b89455 |

The original room-word files above remain intact. Detailed source-load oracle,
recook hashes, provenance and gate receipts live in `oot-material-cook-2026-10-11`.
# Stable camera fragments

These fragments were recorded cold on unchanged main 8e908c24, installed BIN
`d3bb3d9a29454eddc9020f36318f7cffc61313a74553d3d043f5a2c186c80b55`,
with ordinary controller input and read-only pose/camera guidance. They begin
after gameplay frame 80, published camera z808. The walking fragment is shared
between builds. House fragments bind this control's cold recording.
`tape_rebase = true` moves the poll origin at each step;
the sample sequence and original files remain unchanged.

| Fragment | Original polls | Samples | SHA256 |
| --- | --- | --- | --- |
| stable-camera-walk.pxtape | 3437..3598 | 161 | af04fef5453f7d404bf35a445121f02a43a5546ec9d812e3d4cf3af73fd0060a |
| stable-camera-house-approach.pxtape | 3437..3558 | 121 | 08889afea1990f629fd7f054d85a476822d8bdffcb9076e568c992ea4f7138dc |
| stable-camera-house-return.pxtape | 3677..3706 | 29 | 1f643aca9ce217581438a4afc96d310bb42c7d62b618637d92bdae8b5792a6b9 |

Walking has 80 moving samples followed by 81 neutral samples, recorded over
240 neutral route ticks. Link reaches [146,-59,689]. The camera's persistent
state can differ across builds, so the destination provides semantic and full
renderer coverage without claiming a matched-camera golden. House navigation
follows the source collision spiral, recognizes the upper corridor only at
height >=95, and then reaches the same doorway and return. No state writes,
teleport, physics edits or saved-state starts were used.

## Tagged material build

The material build's House tapes use the same frozen ordinary-pad navigation
policy as the stable control: source SHA256
`97aacab8162f17c918a1dd9b30ad2b5ea76550fdaf1050d2719224d16398a828`,
binary `79035a1cf9fad9cde4879bf8f39c117967753422bbbafb48eba14e19f7228491`.
They were recorded cold on material BIN
`635dc38b92bc3f3dcd7b770d985589a6823aba9c9e61288085c30a496d247d13`.
The controller's regions and deadlines are unchanged. Input bytes differ from
the control fragments, so no trajectory or cross-build pixel parity is claimed.
Both cold journeys pass all 61 original scene/entrance/contact/handoff/arena and
strict CPU1/HW1/native HW3 checks. HOUSE-POLICY.md in the measurement package
retains full source/dependency binding and the earlier shared-tape failure.

| Fragment | Original polls | Samples | SHA256 |
| --- | --- | --- | --- |
| material-camera-house-approach.pxtape | 3541..3657 | 116 | 7eaba748a34697e0c1421f60be241c7000b5c16a76a294c8e6611fe4110d7b54 |
| material-camera-house-return.pxtape | 3777..3806 | 29 | 11041731f013ba258488056f773e478bc9d08f7d41af5037ed5633580d83f945 |
