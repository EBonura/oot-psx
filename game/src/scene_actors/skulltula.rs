//! The Skulltula owner (module 3, WORLD chunk 128, mirror 0x80448000): En_St, the ceiling Skulltulas of the Deku Tree.
//! One typed root per original actor callback, called under a lease like the Dungeon owner's; no root keeps a code or
//! data reference after it returns. Its image sits in the free part of the window of the player action and collision
//! engine owners (see `layout.rs`), so it costs no code capacity while it stays under about 19 KB.
use psx_gte::math::Mat3I16;
use crate::{actors::{ActorSystem,Oact},collision::Col,skeleton::{Pose,Skm},vram::TexSlot,nf::Sq,sword_collision::Quad,
 skulltula_world::{World as Stalls,Output as StOut,Error as StError,SwordHit},shield_collision::Frame,player::Player,item_hits::ItemHits};
pub const MODULE_ID:u32=3;
pub const CHUNK:u32=128;
pub const LINK:u32=0x80448000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_skulltula.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(st_init,oot_skulltula_call_init,"oot_skulltula_init",(slot:&mut Option<Stalls>,pool:&mut ActorSystem,placements:&Oact<'_>,model:&Skm<'_>,col:Option<&Col<'_>>,room:u8)->Result<(),StError>,{
 Stalls::init(slot,pool,placements,model,col,room)
});
root!(st_update,oot_skulltula_call_update,"oot_skulltula_update",(world:&mut Stalls,pool:&mut ActorSystem,player:&[i32;3],frames:u32,col:Option<&Col<'_>>,model:&Skm<'_>,hits:&mut ItemHits)->Result<StOut,StError>,{
 let mut out=StOut::default();
 world.update(pool,*player,frames,col,model,hits,&mut out)?;
 Ok(out)
});
root!(st_draw,oot_skulltula_call_draw,"oot_skulltula_draw",(world:&Stalls,pool:&ActorSystem,model:&Skm<'_>,slots:&[TexSlot],pose:&mut Pose,camera:&Mat3I16,camera_t:[i32;3],plane:u16)->(),{
 world.draw(pool,model,slots,pose,camera,camera_t,plane)
});
root!(st_destroy,oot_skulltula_call_destroy,"oot_skulltula_destroy",(world:&mut Option<Stalls>,pool:&mut ActorSystem)->(),{
 Stalls::destroy(world,pool)
});
root!(st_nearest,oot_skulltula_call_nearest,"oot_skulltula_nearest",(world:&Stalls,pool:&ActorSystem,quads:&[Option<Quad>;2])->[Option<SwordHit>;2],{
 core::array::from_fn(|i|quads[i].as_ref().and_then(|quad|world.nearest_sword(pool,quad,Sq::MAX)))
});
root!(st_apply,oot_skulltula_call_apply,"oot_skulltula_apply",(world:&mut Stalls,pool:&ActorSystem,hit:SwordHit)->bool,{
 world.register_sword(pool,hit)
});
root!(st_contacts,oot_skulltula_call_contacts,"oot_skulltula_contacts",(world:&mut Stalls,pool:&ActorSystem,frame:Frame,player:&mut Player)->(),{
 world.publish_player_contacts(pool,frame,player)
});

pub const INIT:u32=0;pub const UPDATE:u32=1;pub const DRAW:u32=2;pub const DESTROY:u32=3;
pub const NEAREST:u32=4;pub const APPLY:u32=5;pub const CONTACTS:u32=6;
pub const CALL_COUNT:usize=7;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_SKULLTULA_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_SKULLTULA_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_SKULLTULA_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_SKULLTULA_CALLS).cast(),CALL_COUNT)
}
