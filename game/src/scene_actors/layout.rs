//! Max real SDK placement across explicit scene/profile install orders.
use psx_residency::overlay;
use super::admission::Scene;
pub const ALL:[Scene;31]=[Scene::Ocarina,Scene::Story,Scene::Eggs,Scene::Prologue,Scene::Dive,Scene::Room,Scene::Pause,Scene::Sword,Scene::World,Scene::Villager,Scene::Lift,Scene::Arrow,Scene::Puzzles,Scene::Nightmare,Scene::Gohma,Scene::Door,Scene::Skullwall,Scene::Skulltula,Scene::Forest,Scene::Shop,Scene::Dungeon,Scene::Mode,Scene::Player,Scene::Treemouth,Scene::Box,Scene::Karebaba,Scene::TreasureLight,Scene::Camera,Scene::CollisionEngine,Scene::PlayerAction,Scene::Hud];
pub const LIVE_GROUPS:[[Option<Scene>;18];17]=[
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Lift),Some(Scene::Villager),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Karebaba),Some(Scene::Treemouth),None,None,None,None,None],
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Lift),Some(Scene::Villager),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::World),Some(Scene::Box),Some(Scene::TreasureLight),None,None,None,None],
 // The Kokiri Shop: the Forest owner (its actor list: the girl, En_Ko type 10, and the hidden rupee, En_Wonder_Item 0x1250), the Shop
 // owner, the Player's owners, then the Camera's read with the Villager owner before it (`villager_room`, no Lift owner: the shop has
 // nothing to lift, and with the Lift the group outgrows row 1 by 3,388 B) and the Sword, Arrow and World owners after it.
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Shop),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Villager),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::World),None,None,None,None,None,None],
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),None,None,None,None,None,None,None,None,None,None,None],
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Mode),None,None,None,None,None,None,None,None,None,None,None,None,None,None,None],
 // Inside the Deku Tree, a chest room (the Withered Babas' Karebaba owner of rooms 3 and 10 first, main.rs `change_tree_room`, then the chest's
 // Box owner, room 2's and 10's Room owner and the chest's TreasureLight owner, `admit_tree_chest`; the Room owner is not last because its
 // package's streamed fixups end past its image, and the image last in this, the largest group, ends at the workspace end, `overrun_ok`): after the scene's own owners (main.rs: Forest, Player,
 // PlayerAction, CollisionEngine, Camera at the scene start) the room owners every room keeps, in `construct_tree_room`'s order: Dungeon,
 // Skullwall, Skulltula, Door, Puzzles. This list must stay equal to that order: the workspace is sized by laying the images out in it
 // (`capacity`). That order and the Karebaba owner before the chest's take about 54 KB less workspace, with the Eggs owner, than the old
 // order (Dungeon, Skulltula, Skullwall, Door, Puzzles; Box, TreasureLight, Room, Karebaba), and they read in disc order
 // (chunks 125, 127, 128, 145, 233 since Skullwall and Skulltula swapped chunk ids): Door first cost the scene
 // entry about a second of CD seeks.
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Dungeon),Some(Scene::Skullwall),Some(Scene::Skulltula),Some(Scene::Door),Some(Scene::Puzzles),Some(Scene::Karebaba),Some(Scene::Box),Some(Scene::Room),Some(Scene::TreasureLight)],
 // The Pause owner follows the HUD owner in every gameplay group: it stays installed all play (`Consumer::ensure` of the HUD brings it).
 // The Arrow owner (Navi's hover arrow) follows the Camera owner in every scene that runs the attention search (the rows with the Forest owner).
 // The Lift owner and the Villager owner (read together) go in just before the Camera owner in Kokiri Forest only (rows 0 and 1; `Consumer::ensure`);
 // A Kokiri house (kit `House`) installs Hud, Pause, Forest, Player, PlayerAction, CollisionEngine, Lift, Villager, Camera and Arrow in that
 // order: row 0 without its last two, so it needs no row of its own and the overworld workspace is unchanged.
 // the World owner rides the Camera's read after the Arrow's in rooms 0 and 2 (row 1; room 0 is its prefix), never in the meadow (row 0).
 // The Sword owner (the sword's frame) rides the Camera's read and follows it in every group that has the Player.
 // Gohma's lair: the boss kit has the Forest owner's bushes, Gohma's own owner and the lair's door (after Gohma: the Door owner also carries the scrubs, and
 // an install order with it before Gohma costs a whole 64 KB window of workspace), then the Dive owner for Gohma's blue warp (`gohma_warp`); no dungeon owner is live in it.
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Gohma),Some(Scene::Door),Some(Scene::Dive),None,None,None,None,None,None],
 // The new game's nightmare beat: its assets leave the loader arena room for one small image and nothing else.
 [Some(Scene::Nightmare),None,None,None,None,None,None,None,None,None,None,None,None,None,None,None,None,None],
 // The dive rooms install Dive last. Room 9 skips the preceding Room owner, leaving at least the free ranges
 // of room 5 for the final install. Neither has a chest, so no Box or
 // TreasureLight, and the dive's image does not grow the chest rooms' group above.
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Dungeon),Some(Scene::Skullwall),Some(Scene::Skulltula),Some(Scene::Door),Some(Scene::Puzzles),Some(Scene::Room),Some(Scene::Dive),None,None],
 // The new game's prologue beats (the sleep narration, the flight over Kokiri Forest, Navi waking Link): the Prologue owner is installed for
 // one beat (main.rs `scoped_opening!`) beside the HUD, the Pause and the Forest owners, and retired at its end. Far smaller than the gameplay
 // groups, so it does not size the overworld workspace.
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Prologue),None,None,None,None,None,None,None,None,None,None,None,None,None,None],
 // Deku Tree room 7 (no chest, no Room owner): the Eggs owner runs the room's placed eggs (main.rs `construct_eggs`; goma.rs compiled into
 // its own image, so Boss_Goma's 65 KB image stays in the lair), installed before the Withered Babas' Karebaba owner (main.rs `change_tree_room`).
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Dungeon),Some(Scene::Skullwall),Some(Scene::Skulltula),Some(Scene::Door),Some(Scene::Puzzles),Some(Scene::Eggs),Some(Scene::Karebaba),None,None],
 // The chest rooms' own subsets of row 5 (each must fit as installed, not only the full row): a chest alone, room 2 (the chest and the Room
 // owner), room 3 (the Withered Babas and the chest).
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Dungeon),Some(Scene::Skullwall),Some(Scene::Skulltula),Some(Scene::Door),Some(Scene::Puzzles),Some(Scene::Box),Some(Scene::TreasureLight),None,None],
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Dungeon),Some(Scene::Skullwall),Some(Scene::Skulltula),Some(Scene::Door),Some(Scene::Puzzles),Some(Scene::Box),Some(Scene::Room),Some(Scene::TreasureLight),None],
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::Dungeon),Some(Scene::Skullwall),Some(Scene::Skulltula),Some(Scene::Door),Some(Scene::Puzzles),Some(Scene::Karebaba),Some(Scene::Box),Some(Scene::TreasureLight),None],
 // Lost Woods: the Deku Tree's class with the Forest owner, and the Villager owner read before the Camera's for Saria's farewell on the
 // bridge (`Consumer::ensure` with `villager_room`; the farewell's root and the overworld script player are in that image).
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Villager),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),None,None,None,None,None,None,None,None],
 // The creation story's scenes (the cutscene map, Gerudo Valley, Death Mountain Trail): row 1's owners without the chest's (they load with
 // the Forest kit outside the meadow, so the World owner rides the Camera's read), then the Story owner (the parts' own actors, `story.rs`),
 // installed last at the scene load (scene_change.rs, `admit_treasure_materials`).
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Lift),Some(Scene::Villager),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::World),Some(Scene::Story),None,None,None,None,None],
 // Kokiri Forest room 0 during gameplay. The brook uses Dive in the same slot as the ending's Story.
 [Some(Scene::Hud),Some(Scene::Pause),Some(Scene::Forest),Some(Scene::Player),Some(Scene::PlayerAction),Some(Scene::CollisionEngine),Some(Scene::Lift),Some(Scene::Villager),Some(Scene::Camera),Some(Scene::Sword),Some(Scene::Arrow),Some(Scene::World),Some(Scene::Dive),None,None,None,None,None],
];
/// Which live groups a code workspace must hold. A scene reserves the workspace of its own class, so the Deku Tree's larger
/// span is taken from the arena only while Link is inside it (`Consumer::resize` at the scene change).
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Class{
 /// Kokiri, its houses, the shop, Link's house, the Mode owner alone (group 4), the prologue beats (group 9) and the creation story's scenes (group 15).
 Overworld,
 /// The Deku Tree (room 7's eggs, group 10; the chest rooms' subsets, 11 to 13), Gohma's lair (and the Mode owner alone, which loads the next scene) and Lost Woods (group 14: Saria's farewell plays from the Villager image).
 Tree,
 /// The new game's nightmare beat: the Nightmare owner admitted alone (its own `Consumer`, the beat's assets are loaded).
 Nightmare,
}
impl Class{
 /// Bit per index of `LIVE_GROUPS`.
 pub const fn groups(self)->u32{match self{Self::Overworld=>0b1_1000_0010_0001_1111,Self::Tree=>0b111_1101_0111_0000,Self::Nightmare=>0b00_1000_0000}}
}
/// Free play borrows the Pause slot. It may never overlap a published Pause image.
pub fn permits(mask:u32)->bool{
 const BOTH:u32=(1<<(Scene::Pause as u8))|(1<<(Scene::Ocarina as u8));
 mask&BOTH!=BOTH&&LIVE_GROUPS.iter().any(|group|{
 let allowed=group.iter().flatten().fold(1u32<<(Scene::Ocarina as u8),|bits,scene|bits|(1<<(*scene as u8)));mask&!allowed==0
})}
/// WORLD chunk with the two workspace sizes `capacity` found for this exact link (written by `tools/qualified/runtime-capacity.rs.tmpl`, packed
/// by the Makefile): the guest reads them instead of carrying the search (about 900 B of resident code). Layout: "CAPS", the overworld
/// size, the Deku Tree size, the nightmare beat's size, little-endian u32 words.
pub const TABLE_CHUNK:u32=232;
pub fn from_table(bytes:&[u8],class:Class)->Option<u32>{
 if bytes.len()<16||&bytes[..4]!=b"CAPS"{return None;}
 let at=match class{Class::Overworld=>4,Class::Tree=>8,Class::Nightmare=>12};
 let n=u32::from_le_bytes([bytes[at],bytes[at+1],bytes[at+2],bytes[at+3]]);
 (n!=0&&n&3==0).then_some(n)
}
/// The smallest workspace (bytes, ending at `end`) in which every live group of `class` installs in order, window by window.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn capacity(floor:u32,end:u32,sizes:[Option<u32>;31],class:Class)->Option<u32>{
 let wanted=class.groups();
 if floor&3!=0||end&3!=0||floor>end||sizes.iter().flatten().any(|&n|n==0||n&3!=0||n>0x10000){return None;}
 let mut minimum=0u32;
 for(index,group)in LIVE_GROUPS.iter().enumerate(){
  if wanted>>index&1==0{continue;}
  let mut sum=0u32;
  for scene in group.iter().flatten(){if let Some(n)=sizes[*scene as usize]{sum=sum.checked_add(n)?;}}
  minimum=minimum.max(sum);
 }
 if minimum==0{return None;}
 let mut start=end.checked_sub(minimum)?;
 loop{
  if start<floor{return None;}
  let mut fits=true;
  for(index,group)in LIVE_GROUPS.iter().enumerate(){
   if wanted>>index&1==0{continue;}
   // The SDK's placement (`psx_residency::arena`, `place`): each image goes to the first spot, scanning up from the workspace start, that
   // lies inside one window and clear of the images already placed, so a later (smaller) image fills an earlier gap.
   let mut runs=[(0u32,0u32);18];let mut count=0usize;
   for scene in group.iter().flatten(){
    let Some(size)=sizes[*scene as usize] else{continue};
    let mut at=start;
    loop{
     at=overlay::next_place(at,size,true,true)?;
     let to=at.checked_add(size)?;
     let clash=runs[..count].iter().find(|r|at<r.1&&r.0<to);
     match clash{Some(r)=>at=r.1,None=>break}
    }
    let to=at.checked_add(size)?;
    if to>end{fits=false;break;}
    runs[count]=(at,to);count+=1;
   }
   if !fits{break;}
  }
  if fits{return Some(end-start);}
  start=start.checked_sub(4)?;
 }
}
