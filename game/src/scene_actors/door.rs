//! The Door owner (module 15, WORLD chunk 145, mirror 0x804A8000): the Deku Tree's Door_Shutters (`tree_door`) and, since oot-puzzles, the room's puzzle actors (`puzzle_world`: the torches, reached through `tree_door::Op::Puzzle` so they cost no root). Two typed roots, the
//! per-room set constructor and one tick-or-draw root, called under a lease like the other Deku Tree owners'. The image sits after
//! the Dungeon owner's in the tail of the Deku group (see `layout.rs`), so it costs no code capacity while it stays small.
use crate::{save::ActiveSceneFlags,transitions::Trn,tree_door::{Op,Out,Set}};
pub const MODULE_ID:u32=15;
pub const CHUNK:u32=145;
pub const LINK:u32=0x804A8000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_door.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(door_init,oot_door_call_init,"oot_door_init",(trn:&Trn<'_>,room:u8,flags:&ActiveSceneFlags,old:&Set,puzzles:Option<(&mut crate::puzzle_world::Set,&crate::actors::Oact<'_>)>)->Set,{
 // The room's puzzle actors are built with its doors (a separate root, or a variant of the run root, costs the resident image more than it saves).
 if let Some((set,placements))=puzzles{crate::puzzle_world::run(crate::puzzle_world::Op::Init{set,placements,flags});}
 Set::for_room(trn,room,flags,old)
});
root!(door_run,oot_door_call_run,"oot_door_run",(op:Op<'_,'_>)->Out,{
 crate::tree_door::run(op)
});

pub const INIT:u32=0;pub const RUN:u32=1;
pub const CALL_COUNT:usize=2;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_DOOR_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_DOOR_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_DOOR_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_DOOR_CALLS).cast(),CALL_COUNT)
}
