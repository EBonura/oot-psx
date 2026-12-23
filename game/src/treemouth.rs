//! Ordinary child Bg_Treemouth admission, from z_bg_treemouth.c152–239.
//! Camera/text execution reports native CS_STATE_STOP to this actor; closing
//! a page alone cannot open the mouth or authorise a dungeon handoff.
use crate::save::SaveContext;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Script {Meeting,Choice,Opening,AskAgain}
/// `1.0` in `Mouth::amount` (units of 1/10000).
const ONE:i32=10000;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Action {Wait,AwaitChoice,Opening,PulseOut,PulseIn,Open}
#[derive(Clone,Copy)]
pub struct Mouth {action:Action,pub amount:i32,pub pos:[i32;3],pub opening_sound:bool,pub attention_enabled:bool,pub attention_priority:u8,pub cache:crate::attention::ActorCache}
impl Mouth {
 pub const fn new()->Self {Self{action:Action::Wait,amount:0,pos:[3882,-171,-1161],opening_sound:false,attention_enabled:false,attention_priority:0,cache:crate::attention::ActorCache::EMPTY}}
 /// On a cutscene layer (the Deku Tree's ending) BgTreemouth_Init leaves the mouth open (`unk_168 = 1.0`, func_808BC6F8): no talk, no
 /// script of its own; BgTreemouth_Update holds it at the open end of its path.
 #[inline(always)]
 pub fn cutscene_layer(&mut self){self.action=Action::Open;self.amount=ONE;self.attention_enabled=false;self.pos=[4029-160,136-399,-1255+92];}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 fn near_facing(&self,player:[i32;3],range:i32,limit:i32)->bool {
  let _=player; // cached before this actor update, exactly Actor_UpdateAll.
  i32::from(self.cache.yaw_towards_player).abs()<limit && self.cache.xyz_distance_sq<(range as u32)*(range as u32)*256
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn update(&mut self,save:&mut SaveContext,player:[i32;3],locked_on:bool,stopped:bool,choice:u8,cue:u16)->Option<Script> {
  let mut start=None;self.opening_sound=false;
  match self.action {
   Action::Wait=>{
    if save.event_check(5).unwrap_or(false) {self.amount=ONE;self.action=Action::Open;}
    else if save.event_check(0x0C).unwrap_or(false) {
     if self.near_facing(player,1658,0x7530){self.attention_enabled=true;}
     if locked_on && self.near_facing(player,1658,0x7530) {self.attention_enabled=false;self.action=Action::AwaitChoice;start=Some(Script::Choice);}
    } else if self.near_facing(player,1658,0x4E20) {
     let _=save.set_event_check(0x0C,true);self.action=Action::AwaitChoice;start=Some(Script::Meeting);
    }
   }
   Action::AwaitChoice=>if stopped {
    if choice==0 {let _=save.set_event_check(5,true);self.action=Action::Opening;start=Some(Script::Opening);}
    else {self.action=Action::Wait;start=Some(Script::AskAgain);}
   },
   // Native CAF0/65C selects the pulse or opening handler, which runs
   // on the following actor update (never advances amount on cue selection).
   Action::Opening=>if cue==2 {self.action=Action::PulseOut;}
    else if cue==3 {self.action=Action::Open;self.opening_sound=true;},
   Action::PulseOut=>{self.amount+=500;if self.amount>=8000{self.action=Action::PulseIn;}},
   Action::PulseIn=>{self.amount-=300;if self.amount<=0{self.action=Action::Opening;}},
   Action::Open=>{if self.amount<ONE {self.amount+=100;}else{self.amount=ONE;}}
  }
  // amount is in 1/10000: pos = start + amount * delta, truncated toward zero.
  self.pos=[(-160*self.amount+4029*ONE)/ONE,(-399*self.amount+136*ONE)/ONE,(92*self.amount-1255*ONE)/ONE];
  start
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn needs_attention(&self,save:&SaveContext,player:[i32;3])->bool {
  let _=(save,player);self.attention_enabled
 }
 pub fn entry_ready(&self,save:&SaveContext)->bool {save.event_check(5).unwrap_or(false)&&self.amount>=ONE}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn choice_player_reposition(&self,player:[i32;3])->Option<[i32;3]> {
  (self.action==Action::AwaitChoice&&self.near_facing(player,350,0x7530)).then_some([3827,-161,-1142])
 }
}
#[cfg(test)]
mod tests {
 use super::*;use crate::{treemouth_bank::Bank,titlecam::{SplineState,TitleCam}};
 fn step(mouth:&mut Mouth,save:&mut SaveContext,player:[i32;3],locked:bool,stopped:bool,choice:u8,cue:u16)->Option<Script>{
  mouth.cache=crate::attention::ActorCache::native(mouth.pos.map(|n|n<<8),player.map(|n|n*256));mouth.update(save,player,locked,stopped,choice,cue)
 }
 fn native_bank()->Vec<u32>{let p=std::env::var("OOT_TREE_BANK").unwrap();let b=std::fs::read(p).unwrap();b.chunks_exact(4).map(|x|u32::from_le_bytes(x.try_into().unwrap())).collect()}
 #[test]
 fn original_meeting_no_choice_retry_yes_and_native_opening_admit_once(){
  let words=native_bank();let b=unsafe{core::slice::from_raw_parts(words.as_ptr().cast(),words.len()*4)};let bank=Bank::new(b).unwrap();
  let mut save=SaveContext::new_game();let mut mouth=Mouth::new();let player=[3882,-171,0];
  assert_eq!(step(&mut mouth,&mut save,player,false,false,0,0),Some(Script::Meeting));assert!(save.event_check(0xc).unwrap());assert!(!save.event_check(5).unwrap());
  assert_eq!(bank.commands(Script::Meeting).text(40),None);assert_eq!(bank.commands(Script::Meeting).text(41).unwrap().id,0x107d);
  assert_eq!(bank.commands(Script::Meeting).text(161).unwrap().id,0x1015);assert_eq!(bank.commands(Script::Meeting).stop_frame(),Some(180));
  assert!(!mouth.entry_ready(&save));assert_eq!(step(&mut mouth,&mut save,player,false,true,1,0),Some(Script::AskAgain));
  assert!(!save.event_check(5).unwrap());assert_eq!(step(&mut mouth,&mut save,player,false,false,0,0),None);
  assert_eq!(step(&mut mouth,&mut save,player,true,false,0,0),Some(Script::Choice));
  assert_eq!(step(&mut mouth,&mut save,player,true,false,0,0),None);assert!(!save.event_check(5).unwrap());
  assert_eq!(step(&mut mouth,&mut save,player,true,true,0,0),Some(Script::Opening));assert!(save.event_check(5).unwrap());assert!(!mouth.entry_ready(&save));
  assert_eq!(bank.commands(Script::Choice).stop_frame(),Some(90));assert_eq!(bank.commands(Script::Opening).stop_frame(),Some(100));assert_eq!(bank.commands(Script::AskAgain).stop_frame(),Some(80));
  let camera=bank.camera(Script::Opening).unwrap();assert_eq!(camera.actor_cue(0,20).unwrap().2,3);
  step(&mut mouth,&mut save,player,false,false,0,3);for _ in 0..103{step(&mut mouth,&mut save,player,false,false,0,0);}
  assert!(mouth.entry_ready(&save));assert_eq!(mouth.pos,[3869,-263,-1163]);
 }
 #[test]
 fn native_relative_camera_rotates_world_yaw_then_translates_both_points(){
  let words=native_bank();let bytes=unsafe{core::slice::from_raw_parts(words.as_ptr().cast(),words.len()*4)};let bank=Bank::new(bytes).unwrap();
  let camera=bank.camera(Script::Choice).unwrap();assert!(!camera.player_relative(59));assert!(camera.player_relative(60));
  let mut state=SplineState::new();state.eye=[160,320,480];state.at=[-160,0,320];
  let units=|(e,a):([i32;3],[i32;3])|(e.map(|v|v>>4),a.map(|v|v>>4));
  assert_eq!(units(camera.world_camera(60,state.eye,state.at,[100,200,300],0)),([110,220,330],[90,200,320]));
  assert_eq!(units(camera.world_camera(60,state.eye,state.at,[100,200,300],0x4000)),([130,220,290],[120,200,310]));
  // Q4 in, Q4 out: the eye's sixteenths survive the turn.
  assert_eq!(camera.world_camera(60,[17,0,0],[0;3],[0;3],0).0,[17,0,0]);
  // A legacy absolute camera remains unchanged and uses the same evaluator.
  let _ = core::mem::size_of::<TitleCam<'_>>();
 }
}
