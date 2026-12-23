# Deterministic journeys: the `gatelock` build

A journey is a list of pad steps and checks that `psoxide-gate` plays against a disc. The gate counts
VBlanks (60 a second); the game counts simulation ticks (20 a second at the real cadence) and catches up
after a slow frame. So the tick at which a pad change lands used to depend on how fast the build renders,
and every perf commit moved some route to a new failure. The `gatelock` feature removes that dependence.
It is test-only: the shipping disc never has it, and a shipping build is byte identical with or without
this code in the tree.

## What `gatelock` does (`game/src/frametime.rs`, module `lock`)

* One simulation tick per frame. The game clock (`psx_tick::FixedClock`) is fed its own next deadline, so
  a frame owes exactly one tick however long it took. There is no catch-up and no dropped time.
* A frame lasts `PERIOD` VBlanks and ends on the absolute VBlank grid (default 20, build-time
  `OOT_GATE_PERIOD`). The slowest ordinary gameplay frames of the eight routes are 17 VBlanks (the chest
  opening) and 19 (the first frames inside the Deku Tree); 3 to 9 elsewhere (the Shop takes 12). The pad is read once per frame, at the start of
  the next tick.
* A pad hold of `k * PERIOD` VBlanks is therefore read by exactly `k` ticks at any phase, and a hold that
  ends on a RAM condition (`hold_until`) is released before the next read: the game state it checks is
  published at the end of the tick, the gate looks every VBlank, and the frame has idle VBlanks left.
* A frame that outruns `PERIOD` is counted in `OOT_GATE_LOCK[4]` and ends on the next grid point; the slowest
  is `OOT_GATE_LOCK[5]`. Scene changes and room swaps always do (25 to 320 VBlanks), so keep pad input neutral
  around them. `gate-lock stat --period 20 run.log` fails when an ordinary frame (under 24 VBlanks) outran
  the period: the holds of that scene are then no longer exact multiples of a frame and the period must go up.
* `OOT_STACK_DEPTH` (gate builds only) is the stack watermark: `run_game` paints the free RAM between
  the statics and the stack with a pattern, and every 16th frame the deepest overwritten word is
  turned into a depth below the top of RAM. Every tick journey ends with a step asserting it is
  `<= 44864`, 256 bytes inside the 44 KB stack reserve the link enforces (`STACK_RESERVE` in
  `game/build_layout.rs`). A stack that reaches the statics overwrites the runtime's own words and the
  game hangs on a LOADING screen, so a journey that fails this step has found a path whose frames
  outgrew the reserve: shrink the frames or free statics, then raise the reserve and the limit together.
* `OOT_GATE_LOCK` also holds a hash chain (`[3]`) of everything the journeys observe (position, camera,
  flags, sword, chest, shop, message, pause, Mido, Baba, keeper, camera matrix; not what was drawn) folded in after every tick.
  With `gatetrace` each tick prints `GL <frame> <chain> <busy VBlanks>` to the guest TTY, which the gate
  passes through. Two builds that play the same route print the same chain on every line.

## Writing and running routes in ticks

Route files in `tests/` use simulation ticks after the line `# gate-lock: ticks` (put it before the
`[[step]]` it applies to) and VBlanks before it or after `# gate-lock: vblanks` (boot, menus and
cutscenes run on wall time). In tick mode `hold`, `wait`, `timeout` and the `window` of an assert count
ticks; a step that presses or tilts without `hold` or `hold_until` holds one tick. `tools/gate-lock expand`
multiplies them by the build's period for the gate, `tools/qualified/run-lock-journey.sh` does that and
runs it:

```sh
OOT_GATE_PERIOD=12 OOT_FEATURES=gatelock,gateseed tools/qualified/build-disc.sh $PWD out/lock
tools/qualified/run-lock-journey.sh out/lock ledge-climb out/lock-report > out/lock-ledge.log
tools/gate-lock/target/release/gate-lock stat out/lock-ledge.log     # frames, slowest frame, final chain (needs a gatetrace build, see below)
```

The test-hook journeys need their own feature on top (`mouthtest` for deku-mouth, `dekutest` for
deku-admission, `dekutest,webtest` for deku-web, `skipfront,skipprologue,dekutest,babatest` for the two Baba journeys,
`skipfront,skipprologue,dekutest,skulltest` for deku-skulltula, `skipfront,skipprologue,dekutest,swtest` for deku-skullwall, `skipfront,skipprologue,nomusic,dekutest,doortest` for deku-door,
`skipfront,skipprologue,scenetest,cdfault,savecheck` for save-fault); `skipfront,skipprologue,fieldtest` for field-enter (Hyrule Field through the manifest alone). See `docs/deku-tree-enemies.md`.

Recording a new route on the gate build:

1. Build with `gatelock,gateseed` (plus the journey's test feature). That is the gate configuration: it links with the same slack as the shipping build. `gatetrace` (the `GL`/`GT` lines `gate-lock stat`, `diff` and `perf` read) is a measurement add-on, not part of the gate configuration: with it the image overshoots the link bound by 580 B (text +15.8 KB, data +2,160 B), so a trace build needs `LINK_RELAX=1` (measurement only) until the resident statics shrink.
2. Write the steps in ticks. Walk with `press`/`lstick` and `hold_until` on a position or state word
   (`OOT_PLAYER_POS`, `OOT_CAMERA_YAW`, `OOT_*_STATE`), then release with a short neutral hold. A fixed
   `hold = n` is exactly n ticks. Do not add settle steps to absorb timing: the same route plays the same
   ticks on every build, so a position that is missed once is missed always.
3. Run it and read the `GL` lines: `gate-lock stat` shows the slowest frame; if it nears `PERIOD`, raise
   `OOT_GATE_PERIOD` (routes are in ticks and do not change).
4. To prove a change did not alter the game, run the route on the old and the new build and
   `gate-lock diff old.log new.log`: it prints `IDENTICAL n frames` or the first tick that differs.
5. Use `wait_until` on RAM words for anything the game decides (loads, fades, dialogue), not fixed waits.
   Pixel waits are fine outside gameplay.

`gate-lock migrate old.toml new.toml <line>` converts an old VBlank route to ticks from a line on
(hold/wait rounded from VBlanks to ticks, timeouts rounded up); the eight gated routes were converted
this way.

## Checking inputs on a free-running disc

Use `expand-polls` for a diagnostic against a disc without the fixed frame
period. In tick sections it counts eligible input and wait durations by
controller polls. The last argument scales timeouts in VBlanks. A value
of 20 gives a 40-tick condition up to 800 VBlanks to complete. Boot and
other VBlank sections keep their original timing. Display windows and
checkpoint holds stay in VBlanks. For poll-based conditions, put
`kind = "ram"` or `kind = "expr"` first in the inline table.

From the repository root, expand into a temporary directory. Set the
expanded file's `disc` and `symbols` to the matching absolute paths before
checking it. The symbol check runs without starting emulation and includes
unused blocks. It requires a gate that provides `check-symbols`.

```sh
work=$(mktemp -d)
tools/gate-lock/target/release/gate-lock expand-polls \
  tests/journey-full-a.toml "$work/route.toml" 20
# Set disc and symbols in "$work/route.toml" for this build.
psoxide-gate check-symbols "$work/route.toml"
```

The expander preserves every assertion. Some builds omit development
instrumentation such as `OOT_STACK_DEPTH`. Record any omitted observations
in separate diagnostic results. A poll can span multiple simulation
updates, so replay the entire route before accepting a timing change.

## Replaying a section of route A

For controller edits, a gate with `probe-suffix` can replay from a checkpoint in
the same process. Bind the control and the candidate to one build and keep
both files in the same directory. This example uses a build in `out/lock`.

```sh
bind=tools/gate-lock/target/release/gate-lock
work=$(mktemp -d)
"$bind" bind out/lock "$work" tests/journey-full-a.toml
cp "$work/journey-full-a.toml" "$work/control.toml"
# Edit the route source. Regenerate tests/route-full-a.toml with
# tests/walks/route-full-a.sh after changes to its walk or TOML fragments.
"$bind" bind out/lock "$work" tests/journey-full-a.toml
PSOXIDE_CHECK_GPU_LL_FIFO=1 psoxide-gate probe-suffix \
  --after native-mido-original-passage-earned-equipped \
  --through deku-lobby-spawn \
  --watch X=OOT_PLAYER_POS+0,Y=OOT_PLAYER_POS+4,Z=OOT_PLAYER_POS+8,CAM=OOT_CAMERA_YAW+0 \
  "$work/control.toml" "$work/journey-full-a.toml"
```

The gate cold-boots once, plays through the first named checkpoint, and
compares the control with its restored repeat before trying the candidate.
The journey header, named blocks and all steps through `--after` must match.
Add `--stdin` to keep the session open for more bound files, one path per line.
The diagnostic issues no release receipt. Replay the accepted inputs from
cold boot before treating the route as verified.

| Checkpoint | Boundary |
|---|---|
| `kokiri-after-shop-return` | Back from buying equipment |
| `native-mido-original-passage-earned-equipped` | Past Mido |
| `deku-meeting-theme` | The Tree's music begins |
| `deku-lobby-spawn` | Inside the Tree with sequence 28 |
| `deku-slingshot-earned` | Item and 30 seeds in inventory |
| `deku-ladder-fallen` | Ladder reaches its fallen state |
| `deku-web-descent` | Below the third-floor rim, before the basement check |

## Gohma's lair

* `journey-gohma-room` (build `skipfront,skipprologue,dekutest,bosstest`): Mouth exit, the tree, the lair through entrance 0x40F, the walk to the meeting.
* `journey-gohma-fight` (build `skipfront,skipprologue,dekutest,bosstest,bosspilot`): the whole fight and what follows it. The `bosspilot` bot
  (`boss_pilot` in `game/src/main.rs`, test-only) takes the places a player takes (a throw from Gohma, in front of the stunned eye, at a larva) and
  presses the real buttons: R2 looks up (the first person view the meeting waits for), Triangle throws the Deku Nut, Square swings, Cross turns the heart's text.
  It tops the life up, so the journey is about the fight's logic, not Link's health. The receipts are `OOT_GOHMA_STATE` (see `gohma_world.rs`).

## Open items

* kokiri-opening plays the Mido passage again after the Shop return (see its comments and oot-features/NOTES.md): the wall at x 975..982, z 650 was the original collision (poly 14, a wall over the south edge of the bridge ramp), reached by a stick path that ran into it, not a port bug.
* Fixed `hold`s in gameplay scenes where a frame outruns the period (none in the eight routes) would be off.

* `journey-through-gohma` (build `dekutest,bosstest,bosspilot,gatelock,gateseed`; no `vramcheck`, the image does not fit with it, and no skip features): the OoT video milestone in one run. A cold boot through the title, File 1, the opening, the prologue and the Navi dialogue (the first part of `journey-deku-admission`), then the fight and everything after it up to the blue warp and the white fade to Kokiri Forest (`journey-gohma-fight`). The Deku Tree interior between the mouth and the boss door is stood in for by the `dekutest`/`bosstest` hooks; the deku-* journeys cover those rooms. Every wait after the prologue is on game state. 100,723 ticks.

## Walks: rehearsed real-input routes (`tools/oot-walk`, `tests/walks`)

A section of the game is a walk: goals (`goto X Z`), not recorded input. `tools/oot-walk` runs the walk on the host with the real Player,
FollowCam and scene collision (the harness of `tools/player-check`), steering Link to each goal from the camera's input yaw, and compiles
the pad bytes it used to tick-denominated gate steps: short stick holds (at most 4 ticks each), every hold ending when Link reaches the
position the host had him at (the axis he moved most along; a different run speed does not shift later legs), and a position and camera
check after every leg. A divergence fails at the leg where it happens and says where Link was. Directives: `scene`, `start X Y|auto Z YAW`,
`wait`, `goto X Z [r R] [cap N] [label ...]`, `hold SX SY until py ge|le V` / `for N`, `check`, `autocheck TOL [EVERY]`, `probe NAME`,
`autoprobe EVERY` (calibration: a checkpoint that always fails and reports the guest's x y z, camera yaw, health and the Player action word).
Events the host cannot model are driven by guest RAM: `hold SX SY until ram SYM[+OFF] OP V [timeout N] [host N] [buttons B,B]`, `wait until ram ...`
(OP: eq ne ge le), `press BTN[,BTN] [hold N] [wait M] [sx X|keep] [sy Y]` (a press with the stick held through it; `press l1` also swings the host
camera behind Link as the game's Z does), `probe NAME SYM[+OFF] ...` (extra words in the report), `include FILE.walk` (a section starts where the
earlier walk ends), `place X Y Z YAW` (put the host's Link where the guest was probed after a door walk or cutscene) and a second `start`
(a new Link and camera). Lessons: (1) a Player action word of 23 (Cutscene) means a script owns Link: the forest Meeting with the Great Deku Tree
starts by itself 1658 units from the Mouth, about x 2540, not at the hook's x 3500; (2) the host camera restarts fresh at a `start`, but the
guest's keeps its history (its setting, its swing state), so after an unmodeled event the next leg can drift: keep the host continuous with
`place` or end such a section on a known camera state; (3) a door accepts A only with Link on its axis and facing it, and a fresh stop against
the door wall loses the facing, so press A while the stick still pushes (`press cross ... sx keep`).

```sh
cargo build --release --manifest-path tools/oot-walk/Cargo.toml      # needs data/ (make extract)
tests/walks/make.sh deku-lobby              # tests/walks/deku-lobby.head.toml + legs + .tail.toml -> tests/journey-deku-lobby-walk.toml
```

`deku-lobby-walk` (build `skipfront,skipprologue,dekutest,walktest,gatelock,gateseed`; `walktest` only carries Link into the Deku Tree, with no
items, no placement and no forced walk): the vine, the ledge spiral, the ring and the way round to the 2F door, pad only. `kokiri-to-lobby.sh`
chains the whole real route (journey-deku-entry, the forest walk, journey-deku-mouth's Meeting and entry, the lobby walk) with no test feature.
The next section (room 1, the Slingshot room, B1, Gohma's door) is a new `.walk` on the same scene data. Rehearsal limits: actors the host does
not model (Dekubabas, Mido, bushes) are what the position checks catch; a leg that must react to one needs a state-read condition
(the gate's `expr`, emulator 1d4f6d4e) and a published raw word, not a new guest sense.

## Room 3's floor switch and the golden torch (`tests/walks/deku-room3-switch.walk`)

`journey-deku-room3-switch-walk` (build `nomusic,dekutest,doortest,torchtest,itemtest,gatelock,gateseed`): a cold New Game, the door tour to room 3,
the pack (stick on C-down, nut on C-left: the pause flow is not driven in the door tour builds), SQUARE sets Link on the pool bed where the lobby
web's fall leaves him (the port has no swimming), then the rehearsed walk over the shelf onto the -845 platform and onto the floor switch (scene
flag 2: `Obj_Switch`, Puzzles owner), the stick comes out, and the idle stick's tip walks into the golden torch the flag lights. The retail source of fire
in room 3; the permanent torches' flames are 107 above the shore, out of reach of any ported swing. `OOT_PUZZLE_STATE`: torches lit, stick burn,
ignitions, torch y, switches down, scene switch flag 2. `tests/walks/make.sh` splits a walk at its `wait 41` step when a `.mid.toml` exists.

## Real-time stall check: journey-player-zrelease-walk

A stretch of VBlanks without a presented frame is a read from the CD in the middle of play. The gate counts ticks, not frames, so a gatelock build cannot see it. This journey is
for a SHIPPING-feature disc with a tick log; the longest run of tick-log rows between two `flipped` rows must stay small (about 10 VBlanks, a few slow frames):

    psoxide-gate run tests/journey-player-zrelease-walk.toml --disc oot-psx.cue --no-hw --tick-log log.csv

Cold boot to Kokiri Forest, then three times: Z held while walking, Z released while walking, stop. The ledge clips used to be demand-loaded at the first wall contact, a 54 VBlank
stall on the library disc 93b38ed (what Manny saw as a freeze after releasing Z); the universal clip bank loaded at scene entry removed it.

## Swim, ladder top and kneel journeys (oot-player, parked on branch lane/oot-player, see oot-player/NOTES.md)

`journey-deku-swim-walk` (`skipfront,skipprologue,nomusic,dekutest,doortest,torchtest,gatelock,gateseed`): door tour to room 3, SQUARE on the pool bed, the swim action (24), a rehearsed walk
(`room 3` in the walk, tools/oot-walk) to the north shore and the climb out. `journey-kokiri-ladder-walk` (`skipfront,skipprologue,dekutest,walktest,forestwalk,walkgear,nomusic,gatelock,gateseed`
with OOT_PLAYER_START="-29 -80 940 0"): up Kokiri's ladder and down by the top start (clip 41). `journey-deku-kneel` (`nomusic,dekutest,doortest,torchtest,itemtest,gatelock,gateseed`).

## One, two and three ticks a frame (`ticktest`)

The original draws after every update, and the next update reads what the draw left (Link's hands and waist, the place of what he carries, the view actors
are culled against). A slow frame here runs two or three ticks and draws once, so each tick without a picture has to leave the same state. A build with
`slotkit,castgear,pausemem,guard-stab,moving-guard,gatelock,skipfront,skipprologue,ticktest,nomusic,gateseed` and `OOT_GATE_PERIOD=24` plays a script driven
by the tick number (`game/src/tick_lab.rs`). The pad held at boot picks the run: LEFT 2 ticks a frame, DOWN 3, else 1; R1 the behaviour without the repair;
L2 the Kokiri rock, R2 the scrub of the Tree's room 1, else room 0 (Babas, Deku Nut and Stick, Skulltula, Skullwalltulas, Slingshot, falls). Log
`OOT_TICK_LAB` and compare rows by its word 0, only where word 39 equals it (the tick is whole). Runs of 2 and 3 ticks must equal the run of 1 on every tick
they share. Gohma's fight: `bosspilot` builds with `OOT_GATE_TICKS` 1, 2 and 3, on the raw tick of `OOT_GATE_LOCK`.
