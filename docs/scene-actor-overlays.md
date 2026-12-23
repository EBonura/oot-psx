# Scene actor module preparation

Baseline 3a1484d8. These are ordinary Rust boundaries; shared SDK admission,
relocations, exports and code eviction are pending. No guest fit or RAM saving
is claimed. Baba is source-integrated and has not linked successfully.

| Group | Behavior source | Persistent state | Resource ownership |
| --- | --- | --- | --- |
| Forest props: grass, gossip, signs, rupees | actors/forest.rs, grass.rs, collectible.rs | Play ActorSystem: 96 fixed slots, 90 original placements, six dynamic slots | grass40; exact gossip/sign/green/blue/red models57–61 |
| Meadow Baba | karebaba.rs, karebaba_actor.rs, karebaba_draw.rs | Play World: five copied native placements/poses/AC flags | bank43, stick44; stick text0037 currently resident |
| Mido | mido.rs | Play Mido pose/action/dialogue identity | model32, original OPTH and messages currently resident |
| Shop keeper | shopkeeper_actor.rs, shopkeeper.rs | Play Keeper/conversation | model35; scene20–22, shield36, shelves37, panorama39 |
| Shared forest villagers | actors.rs EnKo branches | Same fixed placement slots | boy/girl banks and animation frame service |

`scene_actors::forest` owns shared nearest grass/Baba hit selection and the
ordered Mido tick, ordinary prop/Baba update/draw, and flythrough prop draw. `scene_actors::shop` owns the keeper animation/eye tick.
Both borrow state and services for a call. The two sword owners are selected
before any flags mutate; a module swap must not split this pass. Forest prop initialization, rupee update/destruction, grass cut/regrowth and
prop draw are separate behavior leaves in actors/forest.rs; slot admission,
lifecycle and culling stay in actors.rs. The Baba implementations remain separate native sources behind these call roots;
constructor, offer and dialogue calls now use forest/shop call roots as well.
The supported SDK export form remains pending.

Actor placements now retain a small ProfileKind identity instead of a static
profile pointer. Resident dispatch veneers resolve each call; profile metadata
contains no function pointers. Destroy remains once-only, including Drop.
This prevents retained callback addresses; it does not yet admit or evict code.
Wallet/equipment/item-get awards stay in Play, after actor events, exactly once.
Dynamic currency retains native room -1 and room transitions preserve placed
rupee consumption; room reentry resets grass according to existing semantics.

Boot admission is required before forest::create_props (from_oact/admit_room): those
execute native init before nightmare resources release. The opening flythrough
also calls draw_unculled before normal gameplay. No resident fallback init is
introduced. SDK integration must either admit the forest module for these calls
or defer init through an explicit state transition preserving slots and original
placements. Admission must fit the unchanged arena1105920 and stack32768.

Kokiri actor state survives LinkHome/Shop asset swaps. A scene handoff must finish
actor callbacks, dialogue borrowing and pending CPU rendering before eviction.
Messages and native behavior tables are currently resident; moving their rodata
requires a valid lease or copied view. GPU ordering tables hold resident primitive
buffers; ordinary submission/flush remains required. Resident Drop veneers must
never invoke an evicted destructor. Shop resource validation and actor factory
calls happen during admission; failures must preserve the current scene.

Host validation (tools/actor-check, deleted 2026-11-16: it did not build; its tests are covered by the journeys or listed in the commit that removed it), formerly including native room2
admission/reentry, once-only rupees, roomless drops, nearest sword hits and
once-only destruction. Main boundary wiring has not been guest compiled.
