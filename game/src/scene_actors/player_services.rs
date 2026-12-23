//! Original Player gameplay owner; numeric controllers remain in resident Play.
//! All loans end synchronously, no bank/pose/code reference escapes a root.
use crate::{player::{Player,Input,Events},collision::Col,skeleton::{Skm,Pose},sword::{Sword,Bank}};
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_tick")]
pub fn tick(player:&mut Player,input:&Input,yaw:i16,col:Option<&Col>,skm:&Skm,
    guard:Option<(&mut crate::shield_guard::Guard,crate::shield_guard::Tick<'_, '_>)>,
    hit:Option<crate::player_hit::Tick<'_, '_>>,melee:Option<crate::sword::Tick<'_, '_>>,dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>,focus:Option<crate::player::focus::FocusTick<'_>>,
    ledge:Option<crate::player::LedgeTick<'_>>)->Events {
    player.update_tick_focus_background(input,yaw,col,skm,guard,hit,melee,dynamic,focus,ledge)
}
/// The blade's registration for the tick (the collision stage); the sword's frame is the Sword owner's root (`super::sword::sword_frame`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_sword_register")]
pub fn sword_register(sword:&mut Sword,bank:&Bank,player:&mut Player){sword.register_tick(bank,player);}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_publish_body")]
pub fn publish_body(player:&mut Player,state:crate::player_body::State){player.publish_body(state);}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_record_body_draw")]
pub fn record_body_draw(player:&mut Player,pose:&Pose,origin:[i32;3]){player.record_body_draw(pose,origin);}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_actor_cache")]
pub fn actor_cache(world:[i32;3],player_q8:[i32;3])->crate::attention::ActorCache{
 crate::attention::ActorCache::native(world,player_q8)
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_attention_frame")]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn attention_frame(call:crate::attention_frame::Call<'_, '_, '_>)
 ->Result<Option<crate::dyna_owners::ActorOwner>,crate::attention_frame::Error>{crate::attention_frame::dispatch(call)}

/// Original Player shield/body publication at its existing post-actor point.
/// All geometry is copied into Guard::collision for the next actor tick.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_guard_register")]
pub fn guard_register(guard:&mut crate::shield_guard::Guard,bank:Option<&Skm<'_>>,
    player:&Player,previous_pose:&mut Pose,body_enabled:bool,
    #[cfg(feature="guard-stab")] blade:&mut crate::sword::Sword){
    #[cfg(feature="guard-stab")]
    if blade.guarded {
        // Publish both hands from this simulation tick even on a skipped draw.
        guard.register_pose(bank,player,previous_pose,true);
        blade.register_draw(previous_pose,player.pos);
        return;
    }
    guard.register_tick(bank,player,previous_pose,body_enabled);
}

/// Original defense pose at the caller's unchanged pre-draw pose point.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_guard_pose")]
pub fn guard_pose(guard:&crate::shield_guard::Guard,bank:&Skm,player:&Player,pose:&mut Pose)->bool{
 guard.compute_pose(bank,player,pose)
}

/// The Deku Tree ending's and Saria's farewell's screen fill (`crate::ending_fill_play`, CutsceneCmd_Transition).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_ending_fill")]
pub fn ending_fill(ending:Option<&crate::ending::Ending>,farewell:Option<&crate::farewell::Farewell>)->Option<(crate::scene_runtime::Fade,u8)>{
    crate::ending_fill_play(ending,farewell)
}

/// Saria on the bridge over the farewell (`crate::farewell_draw_play`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_farewell_draw")]
pub fn farewell_draw(farewell:&crate::farewell::Farewell,col:Option<&crate::collision::Col>,rotation:&psx_gte::math::Mat3I16,translation:[i32;3]){
    crate::farewell_draw_play(farewell,col,rotation,translation)
}

/// Link's right hand holding the Fairy Ocarina over the farewell (`crate::farewell_hand_play`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_farewell_hand")]
pub fn farewell_hand(hand:&crate::prm::Prm<'_>,origin:[i32;3],rotation:&psx_gte::math::Mat3I16,translation:[i32;3]){
    crate::farewell_hand_play(hand,origin,rotation,translation)
}

/// Saria's fairy over the farewell (`crate::farewell_fairy_play`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_farewell_fairy")]
pub fn farewell_fairy(farewell:&crate::farewell::Farewell){crate::farewell_fairy_play(farewell)}

/// A box the Deku Tree's ending or Saria's farewell opened (`crate::ending_dialogue`: a choice line's answer opens the line the script names).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
#[cfg_attr(target_arch="mips",export_name="oot_player_ending_dialogue")]
pub fn ending_dialogue(play:&crate::cutscene::Play<'_>,dialogue:&mut crate::message::Dialogue<'_>,advance:bool,fill:bool,stick_y:i32,
    choices:&mut crate::message::ChoiceInput,objects:&crate::gameplay_objects::Models)->crate::message::Update{
    crate::ending_dialogue(play,dialogue,advance,fill,stick_y,choices,objects)
}
