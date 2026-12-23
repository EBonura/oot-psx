//! Ordinary child Bg_Treemouth admission, from z_bg_treemouth.c152–239.
//! Camera/text execution reports native CS_STATE_STOP to this actor; closing
//! a page alone cannot open the mouth or authorise a dungeon handoff.
use crate::oracle::save::SaveContext;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Script {Meeting,Choice,Opening,AskAgain}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Action {Wait,AwaitChoice,Opening,PulseOut,PulseIn,Open}
#[derive(Clone,Copy)]
pub struct Mouth {action:Action,pub amount:f32,pub pos:[i32;3],pub opening_sound:bool,pub attention_enabled:bool,pub attention_priority:u8,pub cache:crate::oracle::attention::ActorCache}
impl Mouth {
 pub const fn new()->Self {Self{action:Action::Wait,amount:0.0,pos:[3882,-171,-1161],opening_sound:false,attention_enabled:false,attention_priority:0,cache:crate::oracle::attention::ActorCache::EMPTY}}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 fn near_facing(&self,player:[i32;3],range:i32,limit:i32)->bool {
  let _=player; // cached before this actor update, exactly Actor_UpdateAll.
  i32::from(self.cache.yaw_towards_player).abs()<limit && self.cache.xyz_distance_sq<(range as f32)*(range as f32)
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn update(&mut self,save:&mut SaveContext,player:[i32;3],locked_on:bool,stopped:bool,choice:u8,cue:u16)->Option<Script> {
  let mut start=None;self.opening_sound=false;
  match self.action {
   Action::Wait=>{
    if save.event_check(5).unwrap_or(false) {self.amount=1.0;self.action=Action::Open;}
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
   Action::PulseOut=>{self.amount+=0.05;if self.amount>=0.8{self.action=Action::PulseIn;}},
   Action::PulseIn=>{self.amount-=0.03;if self.amount<=0.0{self.action=Action::Opening;}},
   Action::Open=>{if self.amount<1.0 {self.amount+=0.01;}else{self.amount=1.0;}}
  }
  self.pos=[(-160.0*self.amount+4029.0)as i32,(-399.0*self.amount+136.0)as i32,(92.0*self.amount-1255.0)as i32];
  start
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn needs_attention(&self,save:&SaveContext,player:[i32;3])->bool {
  let _=(save,player);self.attention_enabled
 }
 pub fn entry_ready(&self,save:&SaveContext)->bool {save.event_check(5).unwrap_or(false)&&self.amount>=1.0}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn choice_player_reposition(&self,player:[i32;3])->Option<[i32;3]> {
  (self.action==Action::AwaitChoice&&self.near_facing(player,350,0x7530)).then_some([3827,-161,-1142])
 }
}

