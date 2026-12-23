//! The Sword owner (module 25, WORLD chunk 140, mirror 0x80588000): the sword's frame (`crate::sword`), the swing and its recovery,
//! the combos, the charge and the spins, the jump slash and the motion they give Link. Its own image, read in one request with the
//! Camera owner (chunk 139, the leader; the Arrow's 141 and the World's 142 follow it in that read where they come) and installed
//! right after it in every group that has the Player (`layout.rs`). The Player image keeps the press that starts a move and the
//! blade's registration (`player_services::sword_register`, the collision stage); this image plays the move (the action stage).
//! It also carries the Camera image's overflow, the attention reticle, and the Player image's: Link's short chest opening (the kick and
//! the get-item turn, `chest_motion::kick`). The script players of the overworld (Saria's greeting, the Deku Tree's ending, Saria's
//! farewell) live in the Villager image, which the Deku Tree never installs.
pub const MODULE_ID:u32=25;
pub const CHUNK:u32=140;
pub const LINK:u32=0x80588000;
use crate::{player::Player,sword::{Sword,Bank}};
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  #[cfg_attr(target_arch="mips",optimize(size))]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
/// The sword's frame after Link's tick: the clip advances, a swing or its recovery moves Link, the jump slash's air ends.
/// The hop's flight (`Player::action_hop`) runs here too, for the same reason: Link's own image has no room for it; and so do the steep
/// slopes' push and slide (`Player::slope_frame`), before it (Player_HandleSlopes comes before the action).
root!(sword_frame,oot_sword_call_frame,"oot_sword_frame",(sword:&mut Sword,bank:&Bank,player:&mut Player,body:&crate::skeleton::Skm)->(),{
    let clips=sword.moves;
    sword.air_jump(bank,player);
    #[cfg(target_arch="mips")] player.foot_dust();
    player.slope_frame(clips.as_ref(),body);
    for id in player.action_hop(body,clips.as_ref()) { if id!=0 { crate::sfx::play_id(id); } }
    sword.advance_lower(bank,player);
    // The jump slash's gravity ends with the slash, a landing or a hit.
    if sword.phase!=crate::sword::Phase::JumpAir&&player.on_ground {player.end_air_move();}
});
pub const FRAME:u32=0;

/// Numeric projection loan from the actual gameplay camera. Never a saved
/// camera-code callback or actor/model address.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
fn project_reticle(position:[crate::nf::W;3],projection:crate::attention_frame::Projection)->crate::attention_reticle::Projected{
    let view=crate::nf::view_of(position,projection.rotation,projection.translation);
    crate::attention_reticle::Projected::from_psx(view,projection.plane)
}
#[derive(Clone,Copy)]
pub struct ReticleTriangles{pub triangles:[crate::attention_reticle::Triangle;12],pub count:u8}
impl ReticleTriangles{
    pub const fn new()->Self{Self{triangles:[crate::attention_reticle::Triangle{xy:[[0;2];3],color:[0;3],alpha:0};12],count:0}}
}
root!(reticle_update,oot_sword_call_reticle_update,"oot_sword_reticle_update",(state:&mut crate::attention_reticle::Reticle,target:Option<crate::attention::Snapshot>,timer:u8,eye:[crate::nf::W;3],projection:crate::attention_frame::Projection,initialize:bool)->crate::attention_reticle::Cue,{
    if initialize{state.initialize(eye);}
    let cue=state.update(target.map(|actor|crate::attention_reticle::Target{
        owner:actor.owner,category:actor.category,hostile:actor.enabled&&actor.hostile,
        world:crate::nf::w3(actor.world),focus:crate::nf::w3(actor.focus),shape_y_offset_scaled:crate::nf::W::ZERO,
        projected_focus:project_reticle(crate::nf::w3(actor.focus),projection),
    }),timer,eye);
    // Attention_Update, as the reticle takes a new actor: NA_SE_SY_LOCK_ON for a hostile one, NA_SE_SY_LOCK_ON_HUMAN for any
    // other. Actor_UpdateAll releases an already spinning reticle exactly once (NA_SE_SY_LOCK_OFF).
    if cue != crate::attention_reticle::Cue::None { crate::sfx::play_id(cue as u16); }
    cue
});
root!(reticle_draw,oot_sword_call_reticle_draw,"oot_sword_reticle_draw",(state:&mut crate::attention_reticle::Reticle,talking:bool,focus:Option<crate::dyna_owners::ActorOwner>,projection:crate::attention_frame::Projection,output:&mut ReticleTriangles)->(),{
    output.count=0;
    state.draw(talking,focus,|position|project_reticle(position,projection),|triangle|{
        assert!((output.count as usize)<output.triangles.len());
        output.triangles[output.count as usize]=triangle;output.count+=1;
    });
});
// Link's short chest opening (z_player.c Player_ActionHandler_2's box_kick, Player_Action_8084E6D4's get_itemB turn): the Player
// image has no room for it (`crate::actors::chest_motion::kick`).
root!(chest_kick,oot_sword_call_chest_kick,"oot_sword_chest_kick",(player:&mut Player,clips:Option<&crate::skeleton::Skm<'_>>,camera:Option<([i32;3],[i32;3])>,get_short:u8)->bool,{
    crate::actors::chest_motion::kick(player,clips,camera,get_short)
});
pub const RETICLE_UPDATE:u32=1;
pub const RETICLE_DRAW:u32=2;
pub const CHEST_KICK:u32=3;
pub const CALL_COUNT:usize=4;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_SWORD_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_SWORD_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_SWORD_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_SWORD_CALLS).cast(),CALL_COUNT)
}
