//! The Skullwalltula owner (module 4, WORLD chunk 127, mirror 0x80458000): En_Sw, the wall crawlers of the Deku Tree. One typed
//! root per original actor callback, called under a lease like the Skulltula owner's; no root keeps a code or data reference after it
//! returns. Its image sits in the free part of the window of the camera owner (see `layout.rs`), so it costs no code capacity while it
//! stays under about 13 KB.
use psx_gte::math::Mat3I16;
use crate::{actors::{ActorSystem,Oact},collision::Col,skeleton::{Pose,Skm},vram::TexSlot,nf::Sq,sword_collision::Quad,
 skullwall_world::{World as Walls,Output as SwOut,Error as SwError,SwordHit},shield_collision::Frame,player::Player,shield_guard::Guard,player_hit::Hurt,item_hits::ItemHits};
pub const MODULE_ID:u32=4;
pub const CHUNK:u32=127;
pub const LINK:u32=0x80458000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_skullwall.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(sw_init,oot_skullwall_call_init,"oot_skullwall_init",(slot:&mut Option<Walls>,pool:&mut ActorSystem,placements:&Oact<'_>,model:&Skm<'_>,col:Option<&Col<'_>>,room:u8)->Result<(),SwError>,{
 Walls::init(slot,pool,placements,model,col,room)
});
root!(sw_update,oot_skullwall_call_update,"oot_skullwall_update",(world:&mut Walls,pool:&mut ActorSystem,player:[i32;3],camera:&crate::followcam::FollowCam,col:Option<&Col<'_>>,model:&Skm<'_>,hits:&mut ItemHits)->Result<SwOut,SwError>,{
 let mut out=SwOut::default();
 world.update(pool,player,camera.eye,col,model,hits,&mut out)?;
 Ok(out)
});
root!(sw_draw,oot_skullwall_call_draw,"oot_skullwall_draw",(world:&Walls,pool:&ActorSystem,model:&Skm<'_>,slots:&[TexSlot],pose:&mut Pose,camera:&Mat3I16,camera_t:[i32;3],plane:u16)->(),{
 world.draw(pool,model,slots,pose,camera,camera_t,plane)
});
root!(sw_destroy,oot_skullwall_call_destroy,"oot_skullwall_destroy",(world:&mut Option<Walls>,pool:&mut ActorSystem)->(),{
 Walls::destroy(world,pool)
});
root!(sw_nearest,oot_skullwall_call_nearest,"oot_skullwall_nearest",(world:&Walls,pool:&ActorSystem,quads:&[Option<Quad>;2])->[Option<SwordHit>;2],{
 core::array::from_fn(|i|quads[i].as_ref().and_then(|quad|world.nearest_sword(pool,quad,Sq::MAX)))
});
root!(sw_apply,oot_skullwall_call_apply,"oot_skullwall_apply",(world:&mut Walls,pool:&ActorSystem,hit:SwordHit)->bool,{
 world.register_sword(pool,hit)
});
root!(sw_contacts,oot_skullwall_call_contacts,"oot_skullwall_contacts",(world:&mut Walls,pool:&ActorSystem,frame:Frame,player:&mut Player,guard:&mut Guard,hurt:&mut Hurt)->(),{
 world.publish_player_contacts(pool,frame,player,guard,hurt)
});

pub const INIT:u32=0;pub const UPDATE:u32=1;pub const DRAW:u32=2;pub const DESTROY:u32=3;
pub const NEAREST:u32=4;pub const APPLY:u32=5;pub const CONTACTS:u32=6;
pub const CALL_COUNT:usize=7;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_SKULLWALL_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_SKULLWALL_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_SKULLWALL_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_SKULLWALL_CALLS).cast(),CALL_COUNT)
}
