//! The Story owner (module 30, chunk 116, mirror 0x805D8000): the creation story's own actors (`crate::story`), the ones the Deku
//! Tree's ending shows outside Kokiri Forest (the cutscene map, Gerudo Valley, Death Mountain Trail). Installed last in those scenes
//! only (`layout.rs` row 15), so no other scene's live group holds it. Two roots: the tick (no view) or the draw (the camera's view), and the part's skybox.
use crate::ending::Ending;
use psx_gte::math::Mat3I16;
pub const MODULE_ID: u32 = 30;
pub const CHUNK: u32 = 116;
pub const LINK: u32 = 0x805D8000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_story.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(story_run_root,oot_story_call_run,"oot_story_run",(e:&Ending,view:Option<(&Mat3I16,&[i32;3])>)->(),{
 match view { Some((cr,ct)) => crate::story::draw(e,cr,*ct), None => crate::story::tick(e) }
});

// The part's skybox (`main::ending_sky_play`), then its storm: only the creation scenes draw one (`ending::Ending::sky` is `Fill` in Kokiri Forest),
// and those are the scenes that install this owner.
root!(story_sky_root,oot_story_call_sky,"oot_story_sky",(e:&Ending,cam_r:&Mat3I16,cam_t:&[i32;3])->(),{ crate::ending_sky_play(e,cam_r); crate::story::storm(e,cam_r,cam_t) });

pub const RUN:u32=0;
pub const SKY:u32=1;
pub const CALL_COUNT:usize=2;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_STORY_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_STORY_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_STORY_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_STORY_CALLS).cast(),CALL_COUNT)
}
