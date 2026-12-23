//! Bg_Treemouth actor -> scripted text/CS stop -> Camera_Demo1 ownership.
use crate::{treemouth::{Mouth,Script},treemouth_bank::Bank,message::{Dialogue,ChoiceInput,Update},
 save::SaveContext,titlecam::{self,SplineState},player::{Player,Action},skeleton::Skm,collision::Col};
use psx_gte::math::Mat3I16;
/// `gDekuTreeMeetingCs`'s `CS_START_SEQ(NA_BGM_DEKU_TREE_CS)` frame.
const MEETING_THEME:u32=140;
/// Interior eviction preserves only quiescent numeric actor state. No bank,
/// text page, camera spline view or callback survives the resource retirement.
#[derive(Clone,Copy)]
pub struct Snapshot{mouth:Mouth}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum InitError{Bank,Placement,ActorCapacity,CollisionCapacity}
pub struct Sequence<'a>{pub owner:Option<crate::actors::BackgroundHandle>,pub background:Option<crate::dyna_owners::Handle>,pub mouth:Mouth,pub dialogue:Option<Dialogue<'a>>,pub script:Option<Script>,
 pub frame:u32,pub bank:Bank<'a>,spline:SplineState,choice:u8,seen_text:u16,stopped:bool,cue:u16,
 /// The clock frame the last `script_tick` ran (`csCtx.curFrame` that game frame; `frame` is one on unless the text held it).
 tick:u32,
 /// Navi's cue at `tick` (channel 8: position, action id; id 0 none), for `Navi::cue`.
 navi:[i16;4]}
impl<'a> Sequence<'a>{
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn new(bank:Bank<'a>)->Self {Self{owner:None,background:None,mouth:Mouth::new(),dialogue:None,script:None,frame:0,bank,
  spline:SplineState::new(),choice:0,seen_text:0,stopped:false,cue:0,tick:0,navi:[0;4]}}
 /// Original placement Init publishes its generation only after complete bank validation.
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn init(bytes:&'a[u8],actors:&mut crate::actors::ActorSystem,placements:&crate::actors::Oact,owners:&mut crate::dyna_owners::Owners<'_>)
     ->Result<Self,InitError>{
  let bank=Bank::new(bytes).ok_or(InitError::Bank)?;
  let mut original=placements.entries().iter().filter(|entry|entry.id==0x003e);
  let entry=*original.next().ok_or(InitError::Placement)?;
  if original.next().is_some(){return Err(InitError::Placement);}
  let owner=actors.bind_background(entry,1).ok_or(InitError::ActorCapacity)?;let mut actor=Self::new(bank);actor.owner=Some(owner);
  let identity=crate::dyna_owners::ActorOwner{profile:0x003e,slot:owner.slot,generation:owner.generation};
  let transform=crate::dynamic_floor::Transform{pos:entry.pos().map(|n|n*256),rot:[entry.rot_x,entry.rot_y,entry.rot_z]};
  actor.background=owners.register(crate::dyna_owners::Registration{actor:identity,previous:transform,current:transform,
   scale:[1;3],enabled:true,ceiling_enabled:true,carry_position:false});
  if actor.background.is_none(){assert!(actors.release_background_after_destroy(owner));return Err(InitError::CollisionCapacity);}
  // z_bg_treemouth.c Init calls Actor_SetFocus(50) once, before
  // Update moves world.pos. Preserve that original initialized focus,
  // rather than deriving it from the later mouth deformation position.
  let mut focus=entry.pos().map(|v|v<<8);focus[1]+=50<<8;
  assert!(actors.record_actor_focus(identity,focus));
  Ok(actor)
 }
 /// Collider views and actor state end while this original profile code is admitted.
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 #[optimize(size)]
 pub fn destroy(tree:&mut Option<Self>,collision:&mut Option<Col<'a>>,actors:&mut crate::actors::ActorSystem,owners:&mut crate::dyna_owners::Owners<'_>){
  *collision=None;
  if let Some(mut actor)=tree.take(){
   actor.dialogue=None;actor.script=None;
   if let Some(owner)=actor.owner.take(){
    let identity=crate::dyna_owners::ActorOwner{profile:0x003e,slot:owner.slot,generation:owner.generation};
    if let Some(background)=actor.background.take(){assert!(owners.remove(background,identity));}
    assert!(actors.release_background_after_destroy(owner));
   }
  }
 }
 pub fn snapshot_quiescent(&self)->Option<Snapshot>{
  (!self.active()&&self.dialogue.is_none()&&!self.stopped).then_some(Snapshot{mouth:self.mouth})
 }
 pub fn restore_quiescent(&mut self,snapshot:Snapshot){self.mouth=snapshot.mouth;}
 pub fn active(&self)->bool{self.script.is_some()}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 #[cfg(test)]
 pub fn actor_tick(&mut self,save:&mut SaveContext,player:&mut Player,locked_on:bool){
  let cache=crate::attention::ActorCache::native(self.mouth.pos.map(|n|n<<8),player.pos);
  self.actor_tick_cached(save,player,locked_on,cache);
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn actor_tick_cached(&mut self,save:&mut SaveContext,player:&mut Player,locked_on:bool,cache:crate::attention::ActorCache){
  self.mouth.cache=cache;
  // Original actor observes prior CS_STATE_STOP, repositions BEFORE replacement.
  if self.stopped {if let Some(pos)=self.mouth.choice_player_reposition(player.pos_units()){player.set_pos_units(pos);}}
  let cue=self.script.and_then(|script|self.bank.camera(script)).and_then(|camera|camera.actor_cue(0,self.frame)).map_or(0,|cue|cue.2);
  if let Some(script)=self.mouth.update(save,player.pos_units(),locked_on&&!self.active(),self.stopped,self.choice,cue){
   self.script=Some(script);self.frame=0;self.tick=0;self.spline=SplineState::new();self.dialogue=None;self.seen_text=0;self.cue=0;self.stopped=false;
  } else if self.stopped {self.script=None;self.stopped=false;self.dialogue=None;player.speed_xz=0;player.action=Action::Idle;}
  // BgTreemouth plays the centered door sound once, on entering cue 3.
  if self.mouth.opening_sound {crate::music::play_mouth();}
  // The Great Deku Tree's talk has his own music (`NA_BGM_DEKU_TREE_CS`); the music pump acts on it. The Meeting fades the forest's
  // out from frame 0 over 20 updates and starts his at 140, once Navi has flown up to him; the other scripts start it at 0.
  let before=self.script==Some(Script::Meeting)&&self.tick<MEETING_THEME;
  if before&&self.frame==0 {crate::music::stop(20*9);}
  crate::music::set_dialogue(self.script.is_some()&&!before);
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn script_tick(&mut self,edges:u16,stick_y:i32,choices:&mut ChoiceInput){
  let Some(script)=self.script else{return;};if self.stopped{return;}
  let text=self.bank.commands(script).text(self.frame);
  if let Some(text)=text {if text.id!=self.seen_text {self.seen_text=text.id;self.dialogue=self.bank.message(text.id).map(Dialogue::new);}}
  if let Some(dialogue)=self.dialogue.as_mut(){match dialogue.update_owned(crate::bind::message_advance(edges)&&(!matches!(dialogue.message.terminal,crate::message::Terminal::Choice{..})||text.map_or(false,|text|self.frame>=text.end as u32)),edges & (crate::bind::A | crate::bind::B) != 0,stick_y,choices){
   Update::Choice(choice)=>{self.choice=choice;self.dialogue=None;},Update::Closed=>self.dialogue=None,_=>{}
  }}
  // Native CutsceneCmd_Text holds only at its end frame while text owns input.
  let hold=text.map_or(false,|text|self.frame>=text.end as u32&&self.dialogue.is_some());
  self.tick=self.frame;
  if !hold {self.frame+=1;}
  if self.bank.commands(script).stop_frame().map_or(false,|frame|self.frame>=frame as u32){self.stopped=true;}
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 // Camera_Demo1 steps once a game frame, held text or not, in the shot applied at that frame's clock (`cutscene::camera_step`).
 pub fn camera_tick(&mut self){
  self.navi=[0;4];
  // SAFETY: single-threaded.
  unsafe{use crate::cutscene::TREE_BARS as BARS;BARS=if self.active(){((BARS.0+10).min(crate::talk_math::LETTERBOX_LARGE),true)}else{(BARS.0.saturating_sub(10),false)};}
  if let Some(camera)=self.script.and_then(|script|self.bank.camera(script)){
   crate::cutscene::camera_step(&camera,&mut self.spline,self.tick);
   if let Some((pos,_,id))=camera.actor_cue(8,self.tick){self.navi=[pos[0]as i16,pos[1]as i16,pos[2]as i16,id as i16];}
  }
 }
 /// Navi's cue while the script gives her one.
 #[inline(always)]
 pub fn navi_cue(&self)->Option<([i32;3],u16)>{let [x,y,z,id]=self.navi;(id!=0).then_some(([x as i32,y as i32,z as i32],id as u16))}
 #[inline(never)]
 #[optimize(size)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn view(&self,player:&Player)->Option<(Mat3I16,[i32;3],u16)>{
  let camera=self.bank.camera(self.script?)?;Some(titlecam::cutscene_view(&camera,self.tick.saturating_sub(1),&self.spline,player.pos_units(),player.yaw))
 }
 /// Link under the script's player cues: the shared `Player_UpdateCutscene` walk (`cutscene::player_cue_tick`).
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn player_tick(&mut self,player:&mut Player,col:Option<&Col>,model:&Skm,dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>){
  let command=self.script.and_then(|script|self.bank.camera(script)).and_then(|camera|camera.player_command(self.frame));
  crate::cutscene::player_cue_tick(&mut self.cue,command,self.frame,player,col,model,dynamic,crate::scene_runtime::SceneId::Kokiri);
 }
}
#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn native_player_meeting_no_retry_yes_keeps_cs_stop_and_text_clocks_separate(){
  let root=std::env::var("OOT_TREE_DATA").unwrap();
  let data=std::fs::read(format!("{root}/actors/deku_tree_mouth.tmb")).unwrap();
  let words:Vec<u32>=data.chunks_exact(4).map(|b|u32::from_le_bytes(b.try_into().unwrap())).collect();
  let bytes=unsafe{core::slice::from_raw_parts(words.as_ptr().cast(),words.len()*4)};
  let mut sequence=Sequence::new(Bank::new(bytes).unwrap());
  let cb=std::fs::read(format!("{root}/scenes/spot04_scene.col")).unwrap();let col=Col::new(&cb).unwrap();
  let sb=std::fs::read(format!("{root}/link.skm")).unwrap();let skm=Skm::new(&sb).unwrap();
  let mut player=Player::new([2800,0,-400],0);let mut save=SaveContext::new_game();let mut choice=ChoiceInput::new();
  sequence.actor_tick(&mut save,&mut player,false);assert_eq!(sequence.script,Some(Script::Meeting));
  for _ in 0..8000 {
   sequence.player_tick(&mut player,Some(&col),&skm,None);sequence.actor_tick(&mut save,&mut player,false);
   let press=sequence.dialogue.as_ref().map_or(false,|dialogue|dialogue.awaiting_input());
   sequence.script_tick(if press {crate::bind::A} else {0},-70,&mut choice);sequence.camera_tick();
   if sequence.script==Some(Script::AskAgain){break;}
  }
  assert_eq!(unsafe{crate::cutscene::TREE_BARS},(crate::talk_math::LETTERBOX_LARGE,true));
  assert_eq!(sequence.script,Some(Script::AskAgain));assert!(!save.event_check(5).unwrap());
  for _ in 0..8000 {sequence.actor_tick(&mut save,&mut player,false);
   let press=sequence.dialogue.as_ref().map_or(false,|dialogue|dialogue.awaiting_input());
   sequence.script_tick(if press {crate::bind::A} else {0},0,&mut choice);sequence.camera_tick();if !sequence.active(){break;}}
  assert!(!sequence.active());for _ in 0..4 {sequence.camera_tick();}assert_eq!(unsafe{crate::cutscene::TREE_BARS},(0,false));sequence.actor_tick(&mut save,&mut player,true);assert_eq!(sequence.script,Some(Script::Choice));
  for _ in 0..8000 {
   sequence.actor_tick(&mut save,&mut player,true);
   let press=sequence.dialogue.as_ref().map_or(false,|dialogue|dialogue.awaiting_input());
   sequence.script_tick(if press {crate::bind::A} else {0},0,&mut choice);sequence.camera_tick();if sequence.script==Some(Script::Opening){break;}
  }
  assert_eq!(sequence.script,Some(Script::Opening));assert!(save.event_check(5).unwrap());assert!(!sequence.mouth.entry_ready(&save));
  for _ in 0..400 {sequence.actor_tick(&mut save,&mut player,false);sequence.script_tick(0,0,&mut choice);sequence.camera_tick();}
  assert_eq!(sequence.frame,60,"original1017 holds CS frame while unread");assert!(sequence.mouth.entry_ready(&save),"mouth keeps updating while text freezes CS");
  assert!(sequence.active());assert!(sequence.dialogue.is_some());
 }
}
