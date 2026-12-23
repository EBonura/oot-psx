//! The Villager owner (module 23, WORLD chunk 135, mirror 0x80568000): the Kokiri villagers' fade, look and blink (`crate::villager`)
//! and their posed draw. Its own small image, read together with the Lift owner (chunk 134: the Villager is the Lift's companion, the pair's second chunk) and installed after it in
//! Kokiri Forest only (`layout.rs` rows 0 and 1), so the Forest image (which the Deku Tree and the lair share) does not carry it.
//! In the Kokiri houses (kit `House`) it is installed the same way, with the Forest owner that runs their actor lists.
//! Nine roots: the tick, in the actor-update phase's lease just before the Forest's prop update; the pose of a drawn villager; the
//! house construction's spawn rules; the talk of a house Kokiri (its choices); and the overworld's script players below.
pub const MODULE_ID:u32=23;
pub const CHUNK:u32=135;
pub const LINK:u32=0x80568000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
/// One villager update (fade, look, blink) before the Forest's prop update in the same tick.
/// `msg`: the open box's text id and page (0 for none), for Saria's talk gestures.
root!(villager_tick,oot_villager_call_tick,"oot_villager_tick",(props:&mut crate::actors::ActorSystem,player:&crate::player::Player,room:u8,frame:u32,
    save:&crate::save::SaveContext,kokiri:bool,msg:(u16,u8),mido:Option<&crate::mido::Mido>)->(),
    {let hands_back=save.info(0x01).unwrap_or(false)||save.info(0x03).unwrap_or(false);
     props.villager_tick(player.pos.map(|v|v/256),room,player.talk_actor(),frame,save.inventory.quest_items&(1<<18)!=0,kokiri,msg,hands_back,mido)});
/// Pose one drawn villager (a record of `ActorSystem::npc_draws`).
root!(villager_pose,oot_villager_call_pose,"oot_villager_pose",(props:&crate::actors::ActorSystem,draw:&crate::actors::NpcDraw,
    model:&crate::skeleton::Skm<'_>,pose:&mut crate::skeleton::Pose)->bool,
    {props.pose_villager(draw.actor_index,model,pose,draw.anim,draw.frame_q12,draw.rot_y,draw.girl,draw.fado)});
/// A Kokiri house's placements after the Forest owner built them (`reconstruct_scene`): the ones whose Init kills them for the child
/// Link go (`crate::villager::house_spawns`: `EnKo_CanSpawn`, `EnSa_GetType`), before the first tick.
root!(house_spawns,oot_villager_call_house_spawns,"oot_villager_house_spawns",(props:&mut crate::actors::ActorSystem,scene:u8,
    save:&crate::save::SaveContext)->(),
    {let (ocarina,event_40)=(save.inventory.items[7]==0x07,save.event_check(0x40).unwrap_or(false));
     if scene==crate::villager::SCENE_SARIAS_HOUSE {
         // EnSa_Init starts a standing pose, never a lingering greeting cue.
         crate::villager::life().saria=crate::villager::Gesture::NEW;
         unsafe{crate::actors::SARIA_CLIP=crate::ko_text::SARIA_ANIM_IDLE;crate::actors::SARIA_CUE=false;}
     }
     props.unspawn_where(|id,params,rot_z|{
         if scene==0x55 {id!=crate::actors::EN_SA || save.inventory.quest_items&(1<<18)==0}
         else {crate::villager::house_spawns(scene,id,params,rot_z,ocarina,event_40)}
     })});
/// One tick of a house Kokiri's talk: the box with its choice (`Message_HandleChoiceSelection`), and on a choice the text
/// `EnKo_UpdateTalkState` continues with (`Message_ContinueTextbox`: the box stays open), read from the kit's text pack.
root!(house_dialogue,oot_villager_call_house_dialogue,"oot_villager_house_dialogue",(dialogue:&mut crate::message::Dialogue<'static>,
    advance:bool,fill:bool,stick_y:i32,choice:&mut crate::message::ChoiceInput,texts:Option<&'static [u8]>)->crate::message::Update,
    {let result=dialogue.update_owned(advance,fill,stick_y,choice);
     match result {
      crate::message::Update::Choice(index)=>match crate::villager::house_choice_next(dialogue.message.text_id,index)
       .and_then(|id|crate::text_pack::message(texts,id)) {
        Some(next)=>{*dialogue=crate::message::Dialogue::continued(next);crate::message::Update::Active}
        None=>crate::message::Update::Closed},
      other=>other}});
// The overworld's script players (`cutscene.rs`): Saria's greeting and the Deku Tree's ending in Kokiri Forest, Saria's farewell on
// the Lost Woods bridge. Each runs only with the Forest kit, where this image goes in just before the Camera's (`Consumer::ensure`: as the Lift's
// companion in Kokiri Forest, the houses and Hyrule Field, on its own in Lost Woods), and none in the Deku Tree, so they cost the Tree's workspace nothing.
// Saria's greeting (a ROM script over live play, `cutscene.rs`): the script player runs in this owner (`crate::greeting_update`).
root!(saria_greeting,oot_villager_call_greeting,"oot_villager_greeting",(play:&mut Option<crate::cutscene::Play<'static>>,msg:&mut Option<crate::message::Dialogue<'_>>,objects:&crate::gameplay_objects::Models,actors:&mut crate::actors::ActorSystem,oact:Option<&crate::actors::Oact>,save:&mut crate::save::SaveContext,camera:&mut crate::followcam::FollowCam,link:&mut crate::player::Player,start:bool)->(),{
    crate::greeting_update(play,msg,objects,actors,oact,save,camera,link,start)
});
// The Deku Tree's ending (`ending.rs`, the same script player): its Kokiri parts and the way back to play (`crate::ending_update`).
root!(deku_ending,oot_villager_call_ending,"oot_villager_ending",(ending:&mut Option<crate::ending::Ending>,msg:&mut Option<crate::message::Dialogue<'_>>,objects:&crate::gameplay_objects::Models,camera:&mut crate::followcam::FollowCam,link:&mut crate::player::Player,col:Option<&crate::collision::Col>,start:bool)->bool,{
    crate::ending_update(ending,msg,objects,camera,link,col,start)
});
// Saria's farewell on the bridge (`farewell.rs`, the same script player): her script, her cues and the way on to Hyrule Field
// (`crate::farewell_update`).
root!(saria_farewell,oot_villager_call_farewell,"oot_villager_farewell",(farewell:&mut Option<crate::farewell::Farewell>,msg:&mut Option<crate::message::Dialogue<'_>>,objects:&crate::gameplay_objects::Models,link:&mut crate::player::Player,start:bool)->bool,{
    crate::farewell_update(farewell,msg,objects,link,start)
});
// The Deku Tree's ending around its part's tick, in Kokiri Forest only: the frame's sounds, cutscene commands and lights
// before it (`crate::ending_listen_play`; the reload check stays resident), and its Demo_Effect actors over the frame after it
// (`crate::ending_effects_draw_play`: the Kokiri Emerald, Farore and her showers, Part9's light). Out of the Forest image, which every
// Deku Tree room carries.
root!(ending_listen,oot_villager_call_ending_listen,"oot_villager_ending_listen",(ending:&mut crate::ending::Ending)->(),
    {crate::ending_listen_play(ending)});
root!(ending_effects_draw,oot_villager_call_ending_effects_draw,"oot_villager_ending_effects_draw",(ending:&crate::ending::Ending,
    objects:&crate::gameplay_objects::Models,rotation:&psx_gte::math::Mat3I16,translation:[i32;3])->(),
    {crate::ending_effects_draw_play(ending,objects,rotation,translation)});
pub const TICK:u32=0;
pub const POSE:u32=1;
pub const HOUSE_SPAWNS:u32=2;
pub const HOUSE_DIALOGUE:u32=3;
pub const GREETING:u32=4;
pub const ENDING:u32=5;
pub const FAREWELL:u32=6;
pub const ENDING_LISTEN:u32=7;
pub const ENDING_EFFECTS_DRAW:u32=8;
/// Only Kokiri Forest spawns Object_Kankyo. Keep the effects with the
/// villagers so a dungeon needing the prop owner does not also load them.
root!(fairies_tick,oot_villager_call_fairies_tick,"oot_villager_fairies_tick",(props:&crate::actors::ActorSystem,player:&crate::player::Player)->(),
    {crate::kankyo::tick(props,player)});
root!(fairies_draw,oot_villager_call_fairies_draw,"oot_villager_fairies_draw",(rotation:&psx_gte::math::Mat3I16,translation:[i32;3])->(),
    {crate::kankyo::draw_play(rotation,translation)});
pub const FAIRIES_TICK:u32=9;
pub const FAIRIES_DRAW:u32=10;
pub const CALL_COUNT:usize=11;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_VILLAGER_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_VILLAGER_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_VILLAGER_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_VILLAGER_CALLS).cast(),CALL_COUNT)
}
