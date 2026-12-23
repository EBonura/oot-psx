//! The Eggs owner (module 29, WORLD chunk 119, mirror 0x805C8000): the Gohma eggs Deku Tree room 7 places (En_Goma params 6 to 9),
//! their larvae and the fragments of their shells (`goma_eggs`, goma.rs compiled into this image). Its own image so the room's live
//! group does not hold Boss_Goma's (`layout.rs` row 10); one typed root, called under a lease like the Gohma owner's.
use crate::goma_eggs::{eggs_run, EggsOp};
use crate::gohma_world::Out;
pub const MODULE_ID: u32 = 29;
pub const CHUNK: u32 = 119;
pub const LINK: u32 = 0x805C8000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_eggs.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(eggs_root,oot_eggs_call_run,"oot_eggs_run",(op:EggsOp<'_,'_>)->Out,{
 eggs_run(op)
});

pub const RUN:u32=0;
pub const CALL_COUNT:usize=1;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_EGGS_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_EGGS_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_EGGS_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_EGGS_CALLS).cast(),CALL_COUNT)
}
