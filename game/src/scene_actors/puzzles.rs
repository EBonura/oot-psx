//! The Puzzles owner (module 19, WORLD chunk 233, mirror 0x80528000): the room puzzle actors (`room_puzzles`: the switches and the
//! other fixed-function actors a room's puzzle is built from), one typed root that builds, ticks or draws a room's set (`room_puzzles::Op`),
//! called under a lease like the other Deku Tree owners'. The image is installed last in the Tree workspace (see `layout.rs`).
use crate::room_puzzles::Op;
pub const MODULE_ID:u32=19;
pub const CHUNK:u32=233;
pub const LINK:u32=0x80528000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_puzzles.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(puzzles_run,oot_puzzles_call_run,"oot_puzzles_run",(op:Op<'_,'_,'_>)->(),{
 crate::room_puzzles::run(op)
});

pub const RUN:u32=0;
pub const CALL_COUNT:usize=1;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_PUZZLES_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_PUZZLES_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_PUZZLES_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_PUZZLES_CALLS).cast(),CALL_COUNT)
}
