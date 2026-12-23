//! Shared original background geometry and copied actor-collider services.
//! Main stages these admitted operations outside the sole Player update.
//! No actor callback, code pointer or owner-bank view is invoked or retained.
use crate::{actors::ActorSystem,collision::Col,player::Player,
 scene_actors::karebaba_profile::Registration,karebaba_actor::MAX_PLACED};
use psx_residency::arena::{PackedCall,PackedDescriptor};
pub const MODULE_ID:u32=12;
pub const CHUNK:u32=136;
pub const LINK:u32=0x804d8000;
pub const BACKGROUND_TRANSFORM:u32=0;
pub const PLAYER_CONTACTS:u32=1;
pub const CAMERA_QUERY:u32=2;
pub const CALL_COUNT:usize=3;
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_collision_engine.text")]
#[cfg_attr(target_arch="mips",export_name="oot_collision_engine_background_transform")]
pub fn background_transform<'a>(col:&Col,words:&'a mut[u32],rotation:&psx_gte::math::Mat3I16,
 origin:[i32;3],scale_divisor:i32,y_edit:Option<(u32,i16)>)->Option<Col<'a>>{
 col.transform_background_vertices_owned(words,rotation,origin,scale_divisor,y_edit)
}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_collision_engine_call_background_transform<'a>(col:&Col,words:&'a mut[u32],rotation:&psx_gte::math::Mat3I16,
 origin:[i32;3],scale_divisor:i32,y_edit:Option<(u32,i16)>)->Option<Col<'a>>{background_transform(col,words,rotation,origin,scale_divisor,y_edit)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_collision_engine.text")]
#[cfg_attr(target_arch="mips",export_name="oot_collision_engine_player_contacts")]
pub fn player_contacts(pool:&ActorSystem,records:&[Option<Registration>;MAX_PLACED],
 frame:crate::shield_collision::Frame,player:&mut Player,guard:&mut crate::shield_guard::Guard,
 hurt:&mut crate::player_hit::Hurt){crate::actor_collision::player_contacts(pool,records,frame,player,guard,hurt)}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_collision_engine_call_player_contacts(pool:&ActorSystem,records:&[Option<Registration>;MAX_PLACED],
 frame:crate::shield_collision::Frame,player:&mut Player,guard:&mut crate::shield_guard::Guard,
 hurt:&mut crate::player_hit::Hurt){player_contacts(pool,records,frame,player,guard,hurt)}
/// Both operations return copied numbers; the caller holds the complete geometry
/// loan only for this admitted query, after all current actor updates.
pub enum CameraQuery {Floor(Option<(Option<(crate::dyna_owners::Handle,crate::dyna_owners::ActorOwner)>,u16)>),Eye(crate::camera_collision::EyeQuery)}
pub enum CameraResult {Floor(Option<crate::camera_collision::Plane>),Eye(Option<[crate::nf::W;3]>)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_collision_engine.text")]
#[cfg_attr(target_arch="mips",export_name="oot_collision_engine_camera_query")]
pub fn camera_query(col:&Col,set:&crate::dyna_owners::CollisionSet<'_,'_,'_>,query:CameraQuery)->CameraResult {
 match query {CameraQuery::Floor(key)=>CameraResult::Floor(crate::camera_collision::player_floor(col,set,key)),
 CameraQuery::Eye(query)=>CameraResult::Eye(crate::camera_collision::eye(col,set,query))}
}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_collision_engine_call_camera_query(col:&Col,set:&crate::dyna_owners::CollisionSet<'_,'_,'_>,query:CameraQuery)->CameraResult {camera_query(col,set,query)}
#[used] #[no_mangle] #[link_section=".data.oot_actor_metadata"]
pub static mut OOT_COLLISION_ENGINE_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used] #[no_mangle] #[link_section=".data.oot_actor_metadata"]
pub static mut OOT_COLLISION_ENGINE_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_COLLISION_ENGINE_DESCRIPTOR).read_volatile(),
  core::ptr::addr_of!(OOT_COLLISION_ENGINE_CALLS).cast(),CALL_COUNT)
}
