//! Original En_Karebaba00C7 owner. Engine identity stays in the same pool;
//! registration outputs contain values and generation keys, never code/views.
use crate::{actors::{ActorSystem,Oact},karebaba_actor::{World,MAX_PLACED},
 dyna_owners::ActorOwner,skeleton::{Skm,Pose},collision::Col};
use psx_gte::math::Mat3I16;
pub const MODULE_ID:u32=6;
pub const CHUNK:u32=130;
pub const LINK:u32=0x80478000;
#[derive(Clone,Copy)]
pub struct Registration {
 pub owner:ActorOwner,pub home:[i32;3],pub attacker:[i32;3],pub damage_mask:u32,
 pub body_radius:i16,pub body_height:i16,pub head_radius:i16,pub head_height:i16,
 pub ac:bool,pub at:bool,pub oc:bool,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum InitError{Data,Identity}
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(init,oot_en_karebaba_call_init,"oot_en_karebaba_init",(pool:&mut ActorSystem,placements:&Oact<'_>,model:&Skm<'_>,room:u8)->Result<World,InitError>,{
 let mut world=World::new(placements,model,room).ok_or(InitError::Data)?;
 // bind_identity rolls back ONLY owners created by this new World, and
 // refuses to replace a preexisting profile's admitted placement owner.
 if !world.bind_identity(pool,placements){return Err(InitError::Identity);}
 Ok(world)
});
root!(destroy,oot_en_karebaba_call_destroy,"oot_en_karebaba_destroy",(world:&mut Option<World>,pool:&mut ActorSystem)->(),{
 if let Some(actor)=world.as_mut(){actor.destroy_owned(pool);}*world=None;
});
root!(update,oot_en_karebaba_call_update,"oot_en_karebaba_update",(world:&mut World,player_q8:[i32;3],pool:&mut ActorSystem,flags:&mut crate::save::ActiveSceneFlags,model:&Skm<'_>,col:Option<&Col<'_>>,hits:&mut crate::item_hits::ItemHits)->(),{
 world.cache_attention(player_q8);
 // The payload survives Killed for Destroy; only live same-generation
 // actors may run an Update callback or publish its resulting category.
 for actor in world.actors.iter_mut().flatten(){
  if !pool.native_enemy_active(actor.owner){continue;}
  if actor.update_q8(player_q8,model,col)==crate::karebaba::Event::Dying{world.cuts=world.cuts.wrapping_add(1);crate::enemy_finish();}
  actor.state.register_items(actor.owner,hits);
 }
 // Preserve the current callback batch's subsequent category-publication
 // phase; a complete Actor_UpdateAll dispatcher remains separate work.
 for actor in world.actors.iter().flatten(){
  if !pool.native_enemy_active(actor.owner){continue;}
  let old=pool.native_enemy_category(actor.owner).expect("C7 update lineage");
  let next=if matches!(actor.state.stage,crate::karebaba::Stage::DeadItemDrop|crate::karebaba::Stage::Dead|crate::karebaba::Stage::Regrow){8}else{5};
  if old!=next{assert!(pool.change_native_enemy_category(actor.owner,next));
   // Actor_UpdateAll: the room with no enemy left is cleared (Flags_SetTempClear of the current room).
   if old==5&&pool.category_empty(5){flags.set_temp_clear(world.room,true).expect("original room clear flag");}}
 }
});
root!(draw,oot_en_karebaba_call_draw,"oot_en_karebaba_draw",(world:&World,pool:&ActorSystem,bank:&crate::dekubaba_bank::Bank<'_>,pose:&mut Pose,rotation:&Mat3I16,translation:[i32;3])->(),{
 // One stale/inactive actor must not hide other valid original placements.
 crate::karebaba_draw::draw_owned(world,pool,bank,pose,rotation,translation);
});
root!(register,oot_en_karebaba_call_register,"oot_en_karebaba_register",(world:&World,pool:&ActorSystem)->[Option<Registration>;MAX_PLACED],{
 core::array::from_fn(|index|{
  let actor=world.actors[index].as_ref()?;
  if !pool.native_enemy_active(actor.owner){return None;}
  let s=&actor.state;let ac=actor.collision_enabled();
  Some(Registration{owner:actor.owner,home:s.home.map(|v|i32::from(v.s16())),
   attacker:s.pos.map(crate::nf::W::trunc),damage_mask:s.damage_mask,
   body_radius:s.body_radius,body_height:s.body_height,head_radius:s.head_radius,head_height:s.head_height,
   ac,at:ac,oc:!matches!(s.stage,crate::karebaba::Stage::Dying|crate::karebaba::Stage::Dead|crate::karebaba::Stage::DeadItemDrop)})
 })
});
root!(apply_ac,oot_en_karebaba_call_apply_ac,"oot_en_karebaba_apply_ac",(world:&mut World,pool:&ActorSystem,owner:ActorOwner)->bool,{
 if !pool.native_enemy_active(owner){return false;}
 let Some(index)=world.actors.iter().position(|a|a.as_ref().map_or(false,|a|a.owner==owner))else{return false;};
 world.register_at(index);true
});
root!(offer,oot_en_karebaba_call_offer,"oot_en_karebaba_offer",(world:&World,pool:&ActorSystem,player_q8:[i32;3])->Option<ActorOwner>,{
 world.offered_stick(player_q8,pool.category_slots(8),|owner|pool.native_enemy_active(owner))
});
root!(parent,oot_en_karebaba_call_parent,"oot_en_karebaba_parent",(world:&mut World,pool:&ActorSystem,owner:ActorOwner)->bool,{
 if !pool.native_enemy_active(owner){return false;}
 let Some(index)=world.actors.iter().position(|a|a.as_ref().map_or(false,|a|a.owner==owner))else{return false;};
 world.parent_stick(index)
});

pub const INIT:u32=0;pub const DESTROY:u32=1;pub const UPDATE:u32=2;pub const DRAW:u32=3;
pub const REGISTER:u32=4;pub const APPLY_AC:u32=5;pub const OFFER:u32=6;pub const PARENT:u32=7;
pub const CALL_COUNT:usize=8;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_EN_KAREBABA_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_EN_KAREBABA_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_EN_KAREBABA_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_EN_KAREBABA_CALLS).cast(),CALL_COUNT)
}
