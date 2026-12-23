//! The World owner (module 24, WORLD chunk 142, mirror 0x80578000): Kokiri Forest's props with state beyond their placement, the
//! hidden rupees (En_Wonder_Item), Navi's text spots (En_Wonder_Talk2), the cuttable signs (En_Kanban) and the rolling boulder
//! (En_Goroiwa) (`crate::actors`'s world.rs, `crate::wonder`, `crate::kanban`, `crate::goroiwa`). Its own image, read in one
//! request with the Camera, Sword and Arrow owners (chunks 139, 140 and 141) and installed after them in Kokiri Forest's rooms 0 and 2 only,
//! the rooms with these actors (`layout.rs` row 1, `Consumer::ensure`): there it fills windows the workspace already has, and the
//! meadow (room 1), where the Deku Baba's install is the tightest moment of the arena, never holds it. Four roots: the tick after the Forest's prop update, the talk offer, the step of
//! the pieces and the boulder before the dropped currency's pass, and the draw after the Forest's.
pub const MODULE_ID:u32=24;
pub const CHUNK:u32=142;
pub const LINK:u32=0x80578000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_world.text")]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
/// The props of `room` after the Forest's prop update in the same tick; the rupee value given at once.
root!(world_tick,oot_world_call_tick,"oot_world_tick",(props:&mut crate::actors::ActorSystem,player:&crate::player::Player,room:u8)->u16,
    {props.world_tick(player.pos_units(),room,player.talk_actor(),player.is_talking())});
/// The Talk2 spots' offers, after the Forest's.
root!(world_offer,oot_world_call_offer,"oot_world_offer",(props:&crate::actors::ActorSystem,player:&mut crate::player::Player)->(),
    {props.world_offer(player)});
/// The sign pieces in flight and the boulder, just before the dropped currency's pass (the same floor and wall probe as its drops).
root!(world_step,oot_world_call_step,"oot_world_step",(props:&mut crate::actors::ActorSystem,player:[i32;3],frame:&crate::shield_collision::Frame,random:&mut crate::collectible::Random,
    col:Option<&crate::collision::Col<'_>>,hurt:&mut crate::player_hit::Hurt)->(),
    {props.world_step(player,frame,random,hurt,&mut |previous,next|step_background(col,previous,next))});
/// `world_step`'s probe of the background for a piece or the boulder, in this image (a closure body is a symbol of its own,
/// linked in the resident code).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_world.text")]
#[optimize(size)]
fn step_background(col:Option<&crate::collision::Col<'_>>,previous:[crate::nf::W;3],mut next:[crate::nf::W;3])->([crate::nf::W;3],bool){
    let Some(col)=col else{return(next,false);};
    use crate::nf::W;
    let p=previous.map(W::trunc);let n=next.map(W::trunc);
    if let Some((resolved,_))=col.sph_vs_wall(n,p,10,15){
        next[0]+=W::units(resolved[0]-n[0]);next[2]+=W::units(resolved[2]-n[2]);
    }
    if let Some((y,_))=col.entity_floor(next[0].trunc(),(next[1]+W::units(50)).trunc(),next[2].trunc()){
        if next[1]<=W::units(y){let grounded=next[1]<=previous[1];next[1]=W::units(y);return(next,grounded);}
    }
    (next,false)
}
/// The cut signs, the pieces and the boulder, after the Forest's draw.
root!(world_draw,oot_world_call_draw,"oot_world_draw",(props:&crate::actors::ActorSystem,models:&crate::actors::Models<'_, '_>,
    cam_r:&psx_gte::math::Mat3I16,cam_t:[i32;3])->(),{props.world_draw(models,cam_r,cam_t)});
pub const TICK:u32=0;
pub const OFFER:u32=1;
pub const STEP:u32=2;
pub const DRAW:u32=3;
pub const CALL_COUNT:usize=4;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_WORLD_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_WORLD_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_WORLD_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_WORLD_CALLS).cast(),CALL_COUNT)
}
