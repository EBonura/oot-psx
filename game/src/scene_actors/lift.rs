//! The Lift owner (module 21, WORLD chunk 134, mirror 0x80548000): lifting, carrying and throwing in Kokiri Forest (`crate::lift`).
//! Its own small image, installed after the Arrow owner in Kokiri Forest only (`layout.rs` rows 0 and 1), so neither the Forest image
//! (which the Deku Tree and the lair share) nor any Tree-class window carries it. Three roots: the tick, in the talk-offer phase's lease
//! (before Link's own tick: an A or B the lift takes never reaches him), and the draw of the held or flying rock, leased only while
//! there is one, and Link's carry pose, leased only while a carry pose is pending.
pub const MODULE_ID:u32=21;
pub const CHUNK:u32=134;
pub const LINK:u32=0x80548000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_lift.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
/// One lift update before Link's tick, or its same-update detach on accepted defense.
root!(lift_tick,oot_lift_call_tick,"oot_lift_tick",(t:crate::lift::Update<'_, '_>)->u8,{crate::lift::tick(t)});
/// The rock or the pot in Link's hands or in the air.
root!(lift_draw,oot_lift_call_draw,"oot_lift_draw",(prm:&crate::prm::Prm<'_>,pot:Option<&crate::prm::Prm<'_>>,home:Option<&[u8]>,link:&crate::player::Player,pose:&crate::skeleton::Pose,
    cam_r:&psx_gte::math::Mat3I16,cam_t:[i32;3])->(),{crate::lift::draw(prm,pot,home,link,pose,cam_r,cam_t)});
/// Link's pose while he carries a rock (the carry clip, `crate::lift::carry_pose`); false leaves the pose to the PlayerAction image.
root!(lift_pose,oot_lift_call_pose,"oot_lift_pose",(model:&crate::skeleton::Skm<'_>,clip:u8,frame_q12:u32,root:&psx_gte::math::Mat3I16,
    pose:&mut crate::skeleton::Pose)->bool,{crate::lift::carry_pose(model,clip,frame_q12,root,pose)});
pub const TICK:u32=0;
pub const DRAW:u32=1;
pub const POSE:u32=2;
pub const CALL_COUNT:usize=3;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_LIFT_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_LIFT_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_LIFT_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_LIFT_CALLS).cast(),CALL_COUNT)
}
