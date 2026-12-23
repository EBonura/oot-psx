//! Original Bg_Treemouth003E profile body; object/geometry loans stay scoped.
use crate::{actors::{ActorSystem,Oact},tree_sequence::Sequence,
 player::{Player,Input},save::SaveContext,collision::Col,skeleton::Skm,message::ChoiceInput};
use psx_gte::math::Mat3I16;
use crate::tree_sequence::InitError;
macro_rules! root{($name:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:expr)=>{
 #[inline(never)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 #[cfg_attr(target_arch="mips",export_name=$export)]
 pub fn $name($($arg:$ty),*)->$ret{$body}
};}
root!(init,"oot_treemouth_init",(bytes:&'static[u8],actors:&mut ActorSystem,placements:&Oact,owners:&mut crate::dyna_owners::Owners<'_>)->Result<Sequence<'static>,InitError>,Sequence::init(bytes,actors,placements,owners));
root!(update,"oot_treemouth_update",(tree:&mut Sequence,actors:&ActorSystem,save:&mut SaveContext,player:&mut Player,focus:Option<crate::dyna_owners::ActorOwner>,cache:crate::attention::ActorCache,owners:&mut crate::dyna_owners::Owners<'_>)->(),{
 if let Some(owner)=tree.owner.filter(|&key|actors.background_alive(key)){
  let identity=crate::dyna_owners::ActorOwner{profile:0x003e,slot:owner.slot,generation:owner.generation};
  tree.actor_tick_cached(save,player,focus==Some(identity),cache);
  let entry=actors.background_entry(owner).expect("validated mouth owner");
  let current=crate::dynamic_floor::Transform{pos:tree.mouth.pos.map(|n|n*256),rot:[entry.rot_x,entry.rot_y,entry.rot_z]};
  assert!(owners.update(tree.background.expect("mouth Dyna registration"),identity,current));
 }
});
// The caller leases this root and Player tick together; this body only reaches
// the resident typed Player veneer, never another cold image directly.
root!(player,"oot_treemouth_player",(tree:&mut Sequence,actors:&ActorSystem,player:&mut Player,col:Option<&Col>,model:&Skm,dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>)->(),{
 if tree.owner.map_or(false,|key|actors.background_alive(key)){tree.player_tick(player,col,model,dynamic);}
});
root!(script,"oot_treemouth_script",(tree:&mut Sequence,edges:u16,stick_y:i32,choices:&mut ChoiceInput)->(),tree.script_tick(edges,stick_y,choices));
root!(camera,"oot_treemouth_camera",(tree:&mut Sequence)->(),tree.camera_tick());
root!(view,"oot_treemouth_view",(tree:&Sequence,player:&Player)->Option<(Mat3I16,[i32;3],u16)>,tree.view(player));
root!(collision,"oot_treemouth_collision",(bytes:&'static[u8])->Option<Col<'static>>,crate::treemouth_bank::Bank::new(bytes)?.collision());
root!(draw,"oot_treemouth_draw",(tree:&Sequence,actors:&ActorSystem,model:&crate::prm::Prm,rotation:&Mat3I16,translation:[i32;3])->(),{
 if tree.owner.map_or(false,|key|actors.background_alive(key)){
  crate::room::render_actor(model,crate::vram::actor_model_slots(crate::vram::ACTOR_MODEL_TREE_MOUTH),rotation,translation,tree.mouth.pos,0,4096);
 }
});
root!(destroy,"oot_treemouth_destroy",(tree:&mut Option<Sequence<'static>>,collision:&mut Option<Col<'static>>,actors:&mut ActorSystem,owners:&mut crate::dyna_owners::Owners<'_>)->(),Sequence::destroy(tree,collision,actors,owners));
