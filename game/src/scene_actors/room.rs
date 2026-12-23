//! The Room owner (module 26, WORLD chunk 150, mirror 0x80598000): a Deku Tree room's moving actors (`room_actors`: Bg_Ydan_Hasi, Bg_Ydan_Maruta's
//! spiked log). It is installed only while Link is in a room that places them (the room change ensures it with the room's bundle and retires it on
//! the way out), last in the Tree workspace, so neither the Puzzles image nor any other Tree window carries their code.
use crate::room_actors::Op;
pub const MODULE_ID:u32=26;
pub const CHUNK:u32=150;
pub const LINK:u32=0x80598000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_room.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(room_run,oot_room_call_run,"oot_room_run",(op:Op<'_,'_,'_>)->(),{
 crate::room_actors::run(op)
});

pub const RUN:u32=0;
pub const CALL_COUNT:usize=1;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_ROOM_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_ROOM_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_ROOM_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_ROOM_CALLS).cast(),CALL_COUNT)
}
