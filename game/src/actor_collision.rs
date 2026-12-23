//! Shared engine arbitration over copied original collider registrations.
//! No profile code/data pointer is invoked or retained by these services.
use crate::{actors::ActorSystem,dyna_owners::ActorOwner,
 scene_actors::karebaba_profile::Registration,karebaba_actor::MAX_PLACED,
 nf::{Sq,W},sword_collision::{Quad,cylinder_hit_distance}};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SwordWinner{Scrub,Grass(usize),Torch(usize),Karebaba(ActorOwner)}
pub fn sword_winners(pool:&ActorSystem,records:&[Option<Registration>;MAX_PLACED],
 quads:[Option<Quad>;2],bounds:[Sq;2],mut prop:impl FnMut(&Quad,Sq)->Option<SwordWinner>)->[Option<SwordWinner>;2]{
 let blade=pool.blade_flags();
 core::array::from_fn(|index|{
  let quad=quads[index].as_ref()?;let mut nearest=None;let mut distance=bounds[index];
  // Original ENEMY insertion order; records themselves need not be sorted.
  // A moved MISC actor cannot retain its former Enemy registration priority.
  for slot in pool.category_slots(5){
   let Some(key)=pool.attention_owner(slot)else{continue;};
   let Some(record)=records.iter().flatten().find(|r|r.owner==key)else{continue;};
   if !record.ac||!crate::karebaba::accepts_blade(record.damage_mask,blade)||!pool.native_enemy_active(record.owner){continue;}
   if let Some(hit)=cylinder_hit_distance(quad,record.home,W::units(i32::from(record.body_radius)),
    W::units(i32::from(record.body_height)),distance){nearest=Some(record.owner);distance=hit;}
  }
  prop(quad,distance)
   .or_else(||nearest.map(SwordWinner::Karebaba))
 })
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_collision_engine.text")]
pub fn player_contacts(pool:&ActorSystem,records:&[Option<Registration>;MAX_PLACED],
 frame:crate::shield_collision::Frame,player:&mut crate::player::Player,
 guard:&mut crate::shield_guard::Guard,hurt:&mut crate::player_hit::Hurt){
 for record in records.iter().rev().flatten(){
  if !pool.native_enemy_active(record.owner){continue;}
  let radius=W::units(i32::from(record.head_radius));let height=W::units(i32::from(record.head_height));
  if record.oc{if let Some(displacement)=frame.heavy_oc(record.home,radius,height){player.queue_oc_displacement(displacement);}}
  if !record.at{continue;}
  match frame.enemy_cylinder(record.home,radius,height,0xffcfffff,true){
   Some(hit@crate::shield_collision::Hit::Bounce{..})=>guard.record_hit(hit),
   Some(crate::shield_collision::Hit::BodyHit)=>hurt.record_hit(record.attacker,8),_=>{},
  }
 }
}
