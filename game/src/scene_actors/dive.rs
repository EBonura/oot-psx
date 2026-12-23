//! The Dive owner (module 27, WORLD chunk 151, mirror 0x805A8000): Link's dive (`player::dive`). It is installed only while Link is in a room whose
//! bundle carries the dive clips (`chest_site::dive_part`). The room change installs it last and retires it on the way out, so the
//! dive's code is neither resident nor in the Room image, and the chest rooms' workspace does not hold it (its live group has no chest owners).
//! Gohma's lair installs it too, after its Door, for Gohma's blue warp (`gohma_warp`): the only image outside the Deku Tree rooms' groups with room.
use crate::{gameplay_objects::Models, player::{Input, Player}, skeleton::Pose, water_fx};
use psx_gte::{math::Vec3I32, scene};
pub const MODULE_ID:u32=27;
pub const CHUNK:u32=151;
pub const LINK:u32=0x805A8000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_dive.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
// One dive tick before the Player tick: the room's dive bank (the last part of its bundle) and the universal clip bank.
root!(dive_run,oot_dive_call_run,"oot_dive_run",(link:&mut Player,input:&Input,cam_yaw:i16,room:u8,objects:&Models)->(),{
 if let (Some(dive),Some(bank))=(objects.dive_bank(room),objects.ledge_bank.as_ref()){link.dive_tick(input,cam_yaw,&dive,bank);}
});

// Without a camera the dive's pitch on Link's pose, before anything reads his limbs; with one the water's splashes, ripples, bubbles and
// sounds after the Player tick, drawn.
root!(dive_frame,oot_dive_call_frame,"oot_dive_frame",(link:&Player,pose:&mut Pose,view:Option<water_fx::View<'_>>)->(),{
 let Some((cam_r,cam_t,cam_h,under,water))=view else{return water_fx::pitch_pose(link,pose)};
 scene::load_rotation(cam_r);
 scene::load_translation(Vec3I32::new(cam_t[0],cam_t[1],cam_t[2]));
 scene::set_projection_plane(cam_h);
 water_fx::run(link,pose,under,water)
});

// Gohma's blue warp and Link's poses in the lair's own clips.
root!(dive_warp,oot_dive_call_warp,"oot_dive_warp",(op:crate::gohma_warp::Op<'_,'_>)->(),{crate::gohma_warp::run(op)});

pub const RUN:u32=0;
pub const FRAME:u32=1;
pub const WARP:u32=2;
pub const CALL_COUNT:usize=3;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_DIVE_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_DIVE_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_DIVE_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_DIVE_CALLS).cast(),CALL_COUNT)
}
