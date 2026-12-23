# The actor code workspace, sized per scene class

The overlay owners (Forest, Player, Camera, Door, ...) install into one workspace at the tail of the loader arena. Until now one
size covered the largest live group of any scene (the Deku Tree's), so Kokiri paid for the Deku Tree's code and the Kokiri phases had
about 12 KB of arena slack. Owner code could not grow: the capacity is a sawtooth in the arena start (64 KB period, 65 KB tall, see
`scene_actors::layout::capacity`) and the residue the link keeps (`build_layout.rs`, 2 KB) was the whole Deku headroom.

Now there are two workspaces, `layout::Class::Overworld` (the Kokiri groups, the shop, the house, the Mode owner, the nightmare beat)
and `layout::Class::Tree` (the Deku Tree and Gohma's lair, plus the Mode owner alone). The Tree's span is reserved only while Link is
inside it.

* `layout::capacity(floor, end, sizes, class)` finds the smallest workspace that holds every live group of the class, placing the
  images window by window as the runtime does.
* `tools/qualified/runtime-capacity.rs.tmpl` runs it for both classes against the real arena bounds of the link. The two sizes go to
  `make pack-assets` (`ACTOR_CODE_CAPACITY_BYTES`, `ACTOR_TREE_CODE_CAPACITY_BYTES`, for `arena-pack-check`) and into WORLD chunk 232
  (`ACTOR_CAPACITY_TABLE`, "CAPS" + two little-endian u32). The guest reads the chunk (`layout::from_table`) instead of carrying the
  search, which is about 900 B of resident code.
* `Consumer::resize(class)` moves the pinned workspace (`loader::resize_actor_workspace`): every owner must be retired; the HUD owner,
  the first image of every group, leaves with the old workspace and is installed again first in the new one; the SDK registry is
  replaced (nothing is installed, so no generation outlives it).
* The scene change in `run_game` calls it twice. After the gameplay owners are retired and before Mode loads the next bundle:
  `Overworld` (a no-op when the scene was an overworld one). After Mode has left: the class of the scene that starts.
* `tools/arena-pack-check.rs` checks every phase against its class: entering the Tree loads its bundle and kit through Mode under the
  overworld workspace (`deku-bundle`, `deku-kit`), then reserves the Tree workspace above what is loaded (`deku-kit-resident`,
  `deku-hud-reinstall`) and everything after it (clips, ledge clips, every owner install) is checked against the Tree workspace; the
  lair likewise (`boss-*`). Leaving takes the overworld workspace before the Kokiri bundle loads (`deku-return-forest`).

Numbers on main 82a95c2 (shipping build): overworld 316,032 B, Tree 381,568 B (was 381,568 for both). Largest Kokiri phase `ledge-load`
1,028,108 B of 1,105,920 (slack 77.8 KB, was 12.5 KB); largest Deku phase `deku-ledge-load` 993,176 B (slack 112.7 KB); largest
lair phase `boss-ledge-load` 923,232 B. Resident pad spare 4,068 B (the table replaces the search).

Growth rule now: Deku-only owner code costs the Tree workspace and the Deku phases' slack, not Kokiri's. Code in the Hud, Player, Player
action, Collision engine, Camera and Mode owners is in both classes. A single image still has to fit one 64 KB window.
