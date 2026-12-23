//! The Gohma owner (module 16, WORLD chunk 207, mirror 0x80508000): Boss_Goma and its children, the heart and the warp (`gohma_world`).
//! One typed root, called under a lease like the Door owner's (each typed bridge costs about 450 bytes of resident code); the
//! image sits in the tail of the lair's live group (see `layout.rs`).
use crate::gohma_world::{run, Op, Out};
pub const MODULE_ID: u32 = 16;
pub const CHUNK: u32 = 207;
pub const LINK: u32 = 0x80508000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_gohma.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(gohma_run,oot_gohma_call_run,"oot_gohma_run",(op:Op<'_,'_>)->Out,{
 run(op)
});

pub const RUN:u32=0;
pub const CALL_COUNT:usize=1;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_GOHMA_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_GOHMA_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_GOHMA_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_GOHMA_CALLS).cast(),CALL_COUNT)
}
