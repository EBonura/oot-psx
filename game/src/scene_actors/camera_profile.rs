//! Gameplay camera code owner. State is numeric and remains in the caller;
//! collision/target inputs are scoped loans, never retained cold callbacks.
//! Normal/Parallel and item cameras retain their existing behavior. Native
//! KeepOn/Battle roots require real target and collision results from callers.
use crate::{
    chest_camera::ChestCamera,
    collision::Col,
    dyna_owners::ActorOwner,
    focus_camera::{Battle, BattleOutput, Camera, EyeRequest, Friendly, ModeError, PlayerFrame},
    followcam::FollowCam,
    nf::{S, W},
};

pub const MODULE_ID: u32 = 11;
/// The Arrow owner's chunk follows it in the pack: wherever the Forest owner is, one read brings both, this one first (`consumer.rs`).
pub const CHUNK: u32 = 139;
pub const LINK: u32 = 0x804c8000;

pub struct FocusInput {
    pub player: PlayerFrame,
    pub target: Option<(ActorOwner, [W; 3])>,
    pub previous_player_y: W,
    pub speed_ratio: S,
    pub active: bool,
    pub reload: bool,
    /// Link talks to the focus actor (`CAM_MODE_TALK`, the talk camera).
    pub talking: bool,
    /// The room the actor pool's OC cylinders are taken from, and Mido's position (his own controller).
    pub room: u8,
    /// Q8, as `Mido::pos`.
    pub mido: Option<[i32; 3]>,
}

macro_rules! root {
    ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block) => {
        #[inline(never)]
        #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
        #[cfg_attr(target_arch="mips",export_name=$export)]
        pub fn $name($($arg:$ty),*)->$ret $body
        #[inline(never)]
        #[no_mangle]
        #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
        pub fn $veneer($($arg:$ty),*)->$ret {$name($($arg),*)}
    };
}
root!(init,oot_camera_call_init,"oot_camera_init",(position:[i32;3],yaw:i16)->FollowCam,{
    FollowCam::new(position,yaw)
});
root!(normal,oot_camera_call_normal,"oot_camera_normal",(camera:&mut FollowCam,position:[i32;3],yaw:i16,floor:Option<(i32,u16)>,z_held:bool,col:Option<&Col<'_>>,request:u16,talk:&mut Option<ChestCamera>,turn:u8,link:[i32;3],actors:&crate::talk_camera::Occlusion<'_>)->(),{
    /* Navi's C-up talk: the TURN_AROUND row (KeepOn4, CAM_ITEM_TYPE_11), letterbox medium, A and hearts only; `talk` holds it (outside item gets the item camera slot is free), handed back to the follow camera when the talk ends. 2: Link's death, type 12, letterbox large, no HUD, the game over lights. 3 and up: Link aims (the C button less 3) or looks (C-up, 6) from his eyes */ if turn>2{/* A one-point shot (the barred door's, say) takes the view from the aim too: it halts Link, which puts the view away. */ #[cfg(feature = "onepointcam")] if camera.onepoint_update(col,position,yaw){return;} camera.first_person(if turn==6{crate::talk_camera::LETTERBOX_NONE}else{crate::talk_camera::LETTERBOX_MEDIUM});return;} if turn!=0{let eye=camera.eye;let at=camera.at;let death=turn==2;let turn=talk.get_or_insert_with(||if death{ChestCamera::death(eye,at,yaw)}else{ChestCamera::navi_talk(eye,at,yaw)});turn.update(link,col,camera,actors);if death{camera.interface.hidden=true;crate::room::game_over_lights(turn.death_light(),link);}camera.interface.step(if death{crate::talk_camera::LETTERBOX_LARGE}else{crate::talk_camera::LETTERBOX_MEDIUM},true);return;} if let Some(turn)=talk.take(){camera.resume_after_item(turn.eye,turn.at);} camera.update(position,yaw,floor,z_held,col,request);
});
root!(chest_init,oot_camera_call_chest_init,"oot_camera_chest_init",(position:[i32;3],ground_y:i32,yaw:i16,frame:u32,col:Option<&Col<'_>>,camera:&FollowCam)->ChestCamera,{
    ChestCamera::new(position,ground_y,yaw,frame,col,camera)
});
root!(chest_update,oot_camera_call_chest_update,"oot_camera_chest_update",(chest:&mut ChestCamera,position:[i32;3],col:Option<&Col<'_>>,camera:&FollowCam,actors:&crate::talk_camera::Occlusion<'_>)->(),{
    chest.update(position,col,camera,actors);
});
root!(friendly_begin,oot_camera_call_friendly_begin,"oot_camera_friendly_begin",(state:&mut Friendly,camera:&mut Option<Camera>,base:&mut FollowCam,input:&FocusInput,col:Option<&Col<'_>>,pool:&crate::actors::ActorSystem)->Result<Option<EyeRequest>,ModeError>,{
    if camera.is_none(){*camera=Some(base.focus_state());}
    let camera=camera.as_mut().ok_or(ModeError::InvalidNumericState)?;
    if input.talking {
        // CAM_MODE_TALK: Camera_KeepOn3 with the talk row; its own Camera_BGCheck, no KeepOn1 eye request.
        let (owner,target)=input.target.ok_or(ModeError::InvalidTarget)?;
        let mido = input.mido.as_ref().filter(|_| owner.profile != crate::mido::ACTOR_ID);
        let occlusion = crate::talk_camera::Occlusion { pool, room: input.room, mido };
        let scene = crate::talk_camera::Scene { target, player: input.player, col, occlusion, exclude: Some(owner.slot) };
        base.talk.update(camera,&scene)?;
        return Ok(None);
    }
    // Leaving the talk mode reloads the next mode (Camera_ChangeMode sets animState 0).
    let reload=input.reload||base.talk.active;base.talk.active=false;
    state.begin(camera,input.player,input.target,input.previous_player_y,input.speed_ratio,input.active,reload)
});
root!(friendly_finish,oot_camera_call_friendly_finish,"oot_camera_friendly_finish",(state:&mut Friendly,camera:&mut Option<Camera>,base:&mut FollowCam,request:Option<EyeRequest>,resolved:Option<[W;3]>,off_ground:bool,player:PlayerFrame)->Result<(),ModeError>,{
    let camera=camera.as_mut().ok_or(ModeError::InvalidNumericState)?;
    if base.talk.active{base.apply_focus_state(camera,player);base.interface.step(crate::talk_camera::LETTERBOX_LARGE,true);return Ok(());}
    state.finish(camera,request,resolved,off_ground)?;base.apply_focus_state(camera,player);
    base.interface.step(crate::talk_camera::LETTERBOX_MEDIUM,false);Ok(())
});
root!(battle_begin,oot_camera_call_battle_begin,"oot_camera_battle_begin",(state:&mut Battle,camera:&mut Option<Camera>,base:&mut FollowCam,input:&FocusInput,charging:bool,skybox_disabled:bool)->Result<BattleOutput,ModeError>,{
    if camera.is_none(){*camera=Some(base.focus_state());}
    let camera=camera.as_mut().ok_or(ModeError::InvalidNumericState)?;
    let reload=input.reload||base.talk.active;base.talk.active=false;
    state.begin(camera,input.player,input.target,input.previous_player_y,input.speed_ratio,charging,input.active,reload,skybox_disabled)
});
root!(battle_finish,oot_camera_call_battle_finish,"oot_camera_battle_finish",(state:&mut Battle,camera:&mut Option<Camera>,base:&mut FollowCam,output:BattleOutput,resolved:Option<[W;3]>,melee_active:bool,health:u16,player:PlayerFrame)->Result<(),ModeError>,{
    let camera=camera.as_mut().ok_or(ModeError::InvalidNumericState)?;
    state.finish(camera,output,resolved,melee_active,health)?;base.apply_focus_state(camera,player);
    base.interface.step(crate::talk_camera::LETTERBOX_MEDIUM,false);Ok(())
});

pub const INIT: u32 = 0;
pub const NORMAL: u32 = 1;
pub const CHEST_INIT: u32 = 2;
pub const CHEST_UPDATE: u32 = 3;
pub const FRIENDLY_BEGIN: u32 = 4;
pub const FRIENDLY_FINISH: u32 = 5;
pub const BATTLE_BEGIN: u32 = 6;
pub const BATTLE_FINISH: u32 = 7;
pub const CALL_COUNT: usize = 9;

use psx_residency::arena::{PackedCall, PackedDescriptor};
#[used]
#[no_mangle]
#[link_section = ".data.oot_actor_metadata"]
pub static mut OOT_CAMERA_DESCRIPTOR: PackedDescriptor = PackedDescriptor {
    words: 0,
    id: 0,
    linked: 0,
    checksum: 0,
    calls: 0,
};
#[used]
#[no_mangle]
#[link_section = ".data.oot_actor_metadata"]
pub static mut OOT_CAMERA_CALLS: [PackedCall; CALL_COUNT] = [PackedCall {
    selector: 0,
    site: 0,
    offset: 0,
}; CALL_COUNT];
/// Same-final-link publication; shared integration must admit this actual
/// owner before any root and retire it before reusing its workspace.
pub unsafe fn publication() -> super::consumer::Publication {
    super::consumer::Publication::new(
        core::ptr::addr_of!(OOT_CAMERA_DESCRIPTOR).read_volatile(),
        core::ptr::addr_of!(OOT_CAMERA_CALLS).cast(),
        CALL_COUNT,
    )
}

/// z_actor.c Actor_CullingVolumeTest with guPerspectiveF near10/far12800.
/// The supplied rows/H are the actual gameplay projector. PS1 view reverses Y
/// and looks along positive Z, so convert those signs before native clip tests.
root!(culling,oot_camera_call_culling,"oot_camera_culling",(position:[W;3],rotation:&psx_gte::math::Mat3I16,translation:[i32;3],plane:u16,distance:W,scale:W,downward:W)->bool,{
    crate::nf::in_culling_volume(crate::nf::view_of(position,rotation.m,translation),plane,distance,scale,downward)
});
pub const CULLING:u32=8;
