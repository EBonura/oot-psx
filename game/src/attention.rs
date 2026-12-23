//! Original attention selection and Player_UpdateZTargeting numeric ownership.
//! z_actor.c1649–1736,3433–3566; z_player.c3862–4020.
//! Candidate/projection/LOS views are loans for one Player-category update only.
//!
//! No float: world positions are Q8 `i32` (the format of `Player::pos`), and squared distances are
//! `u32` in Q8 square units (`1.0 unit^2 == 256`, saturating at `u32::MAX`, which is farther than
//! every attention range). `u32::MAX` also stands where the original used `f32::MAX`.
use psx_math::{Wide,WideU};
use crate::dyna_owners::ActorOwner;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
#[repr(u8)]
pub enum Setting {Switch=0,Hold=1}
impl Setting {pub fn from_saved_header(value:u8)->Self{if value&1!=0{Self::Hold}else{Self::Switch}}}
#[derive(Clone,Copy)]
pub struct Candidate {
 pub owner:ActorOwner,pub category:u8,pub active:bool,pub enabled:bool,
 pub hostile:bool,pub lock_disabled:bool,pub range:u8,pub priority:i32,
 // Actor_UpdateAll caches distance/yaw BEFORE each original actor update.
 // Do not recompute them from its later action-motion world position.
 pub world:[i32;3],pub focus:[i32;3],pub xyz_distance_sq:u32,pub yaw_towards_player:i16,
 pub screen:[i16;2],
}
/// An attention range: `distance_sq` in Q8 square units, and the leash scale as the exact ratio
/// `leash_num / leash_den` of the original `f32` division (`70/140` is `1/2`).
#[derive(Clone,Copy)]
pub struct Range {pub distance_sq:u32,pub leash_num:u32,pub leash_den:u32}
impl Range {
 const fn new(radius:u32,leash_num:u32,leash_den:u32)->Self{Self{distance_sq:radius*radius*256,leash_num,leash_den}}
 /// `xyz_distance_sq * leash_scale >= distance_sq`, exactly.
 fn leashed(&self,xyz_distance_sq:u32)->bool{
  WideU::mul(xyz_distance_sq,self.leash_num)>=WideU::mul(self.distance_sq,self.leash_den)
 }
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.rodata")]
static RANGES:[Range;10]=[
 Range::new(70,1,2),
 Range::new(170,2,3),
 Range::new(280,1,20),
 Range::new(350,2,3),
 Range::new(700,2,3),
 Range::new(1000,2,3),
 Range::new(100,10_000_000,10_536_842),
 Range::new(140,14_000_000,16_333_333),
 Range::new(240,5,12),
 Range::new(280,1,1000),
];
// Original category numbers; SWITCH appears twice in the native order.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.rodata")]
static ORDER:[u8;12]=[9,5,1,3,4,7,11,0,6,8,10,0];
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
fn distance_sq(a:[i32;3],b:[i32;3])->u32{
 let x=a[0]-b[0];let y=a[1]-b[1];let z=a[2]-b[2];
 sat_q8_sq(Wide::mul(x,x).mul_add(y,y).mul_add(z,z))
}
/// A Q16 square length as the stored Q8 `u32`, rounded to nearest and saturating.
#[inline(always)]
fn sat_q8_sq(q16:Wide)->u32{
 q16.plus(128).sar(8).saturate_u32()
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
fn weighted(c:&Candidate,_player:[i32;3],yaw:i16,focused:bool)->u32 {
 // ABS is narrowed back to s16 in the original: -32768 stays negative.
 let diff=c.yaw_towards_player.wrapping_sub(i16::MIN).wrapping_sub(yaw);
 let abs=(i32::from(diff).abs()) as i16;
 let d=c.xyz_distance_sq;
 // d - d * 0.8 * (k / 32768) = d * (40960 - k) / 40960, with k = 0x4000 - abs. k reaches 0xC000 only for
 // the narrowed abs of -32768, where the original's weight goes negative; here it bottoms out at zero.
 if focused {if abs>0x4000||c.lock_disabled{u32::MAX}else{psx_math::int32::mul_div_u32(d,(40960-(0x4000-i32::from(abs))).max(0) as u32,40960)}}
 else if abs>0x2aaa{u32::MAX}else{d}
}
#[derive(Clone,Copy,Default)]
pub struct Selection {pub arrow:Option<ActorOwner>,pub navi:Option<ActorOwner>,pub enemy_music:Option<ActorOwner>,pub searched:bool}
/// Owned numeric streaming reduction. Eight-row publications are transport
/// batches, never the maximum scene candidate count. A producer visits the
/// original category order and submits every eligible actor before advancing.
pub struct Search {
 player:[i32;3],shape_yaw:i16,focus:Option<ActorOwner>,searched:bool,
 nearest:Option<ActorOwner>,priority:Option<ActorOwner>,best:u32,best_priority:i32,
 enemy:Option<ActorOwner>,enemy_dist:u32,
}
impl Search {
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn new(player:[i32;3],shape_yaw:i16,focus:Option<ActorOwner>,in_cutscene:bool,backward:bool)->Self {
  Self{player,shape_yaw,focus,searched:!in_cutscene&&!(focus.is_some()&&backward),
   nearest:None,priority:None,best:u32::MAX,best_priority:i32::MAX,enemy:None,enemy_dist:u32::MAX}
 }
 /// Native first-three-category short circuit occurs only at order index3.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn category(&self,index:usize)->Option<u8>{
  if !self.searched||(index==3&&self.nearest.is_some()){None}else{ORDER.get(index).copied()}
 }
 /// `visible` runs the closest-hit camera line test only after original
 /// weighted-distance/range/screen checks. IGNORE_PROJECTILES is inspected
 /// on that closest hit, not removed before the query.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn offer(&mut self,category:u8,c:&Candidate,mut valid:impl FnMut(ActorOwner)->bool,
  mut screen:impl FnMut(&Candidate)->[i16;2],mut visible:impl FnMut(&Candidate)->bool){
  if !self.searched||c.category!=category||!c.active||!c.enabled||!valid(c.owner){return;}
  let d=c.xyz_distance_sq;
  if category==5&&c.hostile&&d<500*500*256&&d<self.enemy_dist{self.enemy=Some(c.owner);self.enemy_dist=d;}
  if Some(c.owner)==self.focus{return;}
  let w=weighted(c,self.player,self.shape_yaw,self.focus.is_some());
  let Some(range)=RANGES.get(c.range as usize)else{return;};
  // The screen position is projected only for a candidate that got this far (most actors are out of range).
  if w<self.best&&w<range.distance_sq&&{let sc=screen(c);sc[0]>-20&&sc[0]<340&&sc[1]>-160&&sc[1]<400}&&visible(c){
   if c.priority!=0{if c.priority<self.best_priority{self.priority=Some(c.owner);self.best_priority=c.priority;}}
   else{self.nearest=Some(c.owner);self.best=w;}
  }
 }
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn finish(self,mut valid:impl FnMut(ActorOwner)->bool)->Selection{
  let arrow=if self.searched{self.nearest.or(self.priority)}else{None};
  Selection{arrow,navi:self.focus.filter(|k|valid(*k)).or(arrow),enemy_music:self.enemy,searched:self.searched}
 }
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
pub fn select(candidates:&[Candidate],player:[i32;3],shape_yaw:i16,focus:Option<ActorOwner>,
 in_cutscene:bool,backward:bool,mut valid:impl FnMut(ActorOwner)->bool,
 mut visible:impl FnMut(&Candidate)->bool)->Selection {
 let mut search=Search::new(player,shape_yaw,focus,in_cutscene,backward);
 for index in 0..ORDER.len(){
  let Some(category)=search.category(index)else{break;};
  for c in candidates.iter().filter(|c|c.category==category){search.offer(category,c,&mut valid,|c|c.screen,&mut visible);}
 }
 search.finish(valid)
}
#[derive(Clone,Copy,Default)]
pub struct State {pub focus:Option<ActorOwner>,pub timer:u8,pub switch_lock:bool,
 pub forced_release:bool,pub parallel:bool,pub targeting:bool,pub friendly:bool,pub parallel_yaw:i16}
#[derive(Clone,Copy)]
pub struct Conditions {pub held:bool,pub pressed:bool,pub prohibited:bool,pub talking:bool,
 pub closing_speaker:Option<ActorOwner>,
 pub charging:bool,pub boomerang:bool,pub fishing_blocked:bool,pub carrying:bool,
 pub auto_focus:Option<ActorOwner>,pub clear_airborne_flags:bool}
impl State {
 /// Keep all focus, speaker and selection comparisons on the same full
 /// profile, slot and generation identity, including absent owners.
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 fn same_focus(&self, other:&Option<ActorOwner>)->bool { self.focus == *other }
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn release(&mut self){self.focus=None;self.switch_lock=false;}
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn clear(&mut self,clear_flags:bool){if clear_flags{self.targeting=false;self.friendly=false;self.parallel=false;self.forced_release=false;}self.release();}
 /// Resolver must revalidate profile/slot/generation on EVERY access. No
 /// Candidate reference or cold pointer persists beyond this synchronous call.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn update(&mut self,setting:Setting,input:Conditions,selection:Selection,_player:[i32;3],shape_yaw:i16,
  mut resolve:impl FnMut(ActorOwner)->Option<Candidate>){
  if !input.held{self.forced_release=false;}
  // Player_SetupTalk sets PLAYER_STATE1_29. During Talk focus remains
  // visible to the camera, but there is no lock-on timer to carry out.
  if input.prohibited || input.talking {self.timer=0;}
  else if input.held||self.switch_lock||input.auto_focus.is_some(){if self.timer<=5{self.timer=5;}else{self.timer-=1;}}
  else if self.parallel{self.timer=0;}else if self.timer!=0{self.timer-=1;}
  let ignore_leash=self.timer>=6;
  if input.talking||self.timer!=0||input.charging||input.boomerang {
   if !input.talking {
    if !input.boomerang&&!input.fishing_blocked&&input.pressed {
     self.targeting=true;
     if selection.navi.and_then(&mut resolve).is_some_and(|c|!c.lock_disabled){
      let key=if self.same_focus(&selection.navi) {
       selection.arrow.and_then(&mut resolve).map(|c|c.owner)
      } else {selection.navi};
      if !self.same_focus(&key){if setting==Setting::Switch{self.switch_lock=true;}self.focus=key;self.timer=15;}
      else if setting==Setting::Switch{self.release();}
      self.forced_release=false;
     }else if !self.parallel&&!self.forced_release{self.parallel=true;self.parallel_yaw=shape_yaw;}
    }
   }
   // One synchronous, validated sample for leash, friendliness and Talk.
   // No actor updates run between these uses. Auto-focus cannot replace a
   // focus released by this update, or change the speaker during Talk.
   let key = if input.talking { self.focus } else { self.focus.or(input.auto_focus) };
   let target = key.and_then(&mut resolve);
   if !input.talking && self.focus.is_some() && !self.same_focus(&input.auto_focus) &&
    target.as_ref().map_or(true,|c|!c.active||!c.enabled||(!ignore_leash&&RANGES.get(c.range as usize).map_or(true,|r|r.leashed(c.xyz_distance_sq)))) {
    self.release();
    self.forced_release=true;
   } else if let Some(c)=target {
    self.focus=Some(c.owner);
    self.parallel=false;self.friendly=input.carrying||!(c.enabled&&c.hostile);
    // Player_Action_Talk clears the Switch latch, not the focus itself.
    // Held Z can still sustain the focus on the following player update.
    if input.talking && !(c.enabled && c.hostile) && self.same_focus(&input.closing_speaker) {
     self.switch_lock=false;
    }
    return;
   }
   if self.parallel{self.switch_lock=false;}else{self.clear(input.clear_airborne_flags);}
  }else{self.clear(input.clear_airborne_flags);}
 }
}

#[cfg(test)]pub(crate) mod tests{
 use super::*;
 fn key(slot:u8)->ActorOwner{ActorOwner{profile:0x3e,slot,generation:1}}
 /// World positions in whole units, stored Q8.
 fn q8(v:[i32;3])->[i32;3]{v.map(|n|n<<8)}
 pub(crate) fn candidate(slot:u8,category:u8,world:[i32;3])->Candidate{let world=q8(world);Candidate{owner:key(slot),category,active:true,enabled:true,hostile:category==5,lock_disabled:false,range:5,priority:0,world,focus:world,xyz_distance_sq:distance_sq(world,[0;3]),yaw_towards_player:i16::MIN,screen:[160,120]}}
 #[test]fn one_focus_resolution_covers_leash_and_hostility_without_auto_replacement() {
  let current = candidate(13, 5, [0,0,1300]);
  let auto = candidate(2, 4, [0,0,10]);
  let mut state = State {focus:Some(current.owner), timer:5, switch_lock:true, ..State::default()};
  let input = Conditions {held:false, pressed:false, prohibited:false, talking:false,
   closing_speaker:None, charging:false, boomerang:false, fishing_blocked:false,
   carrying:false, auto_focus:Some(auto.owner), clear_airborne_flags:false};
  let tick = |state:&mut State, expected| {
   let mut calls = 0;
   state.update(Setting::Switch, input, Selection::default(), [0;3], 0, |k|{
    calls+=1;
    assert_eq!(k, expected);
    [current,auto].into_iter().find(|actor|actor.owner==k)
   });
   assert_eq!(calls, 1);
  };
  tick(&mut state, current.owner);
  assert_eq!(state.focus, None);
  assert!(state.forced_release);
  tick(&mut state, auto.owner);
  assert_eq!(state.focus, Some(auto.owner));
  assert!(state.friendly);
 }
 #[test]fn talk_closes_a_switch_lock_only_for_the_friendly_speaker() {
  let speaker = key(13);
  for (hostile, closing, held) in [
   (false, speaker, false), (false, speaker, true), (true, speaker, false),
   (false, key(14), false), (false, ActorOwner { generation: 2, ..speaker }, false),
   (false, ActorOwner { profile: 0x146, ..speaker }, false),
  ] {
   let actor = candidate(13, if hostile {5} else {4}, [0, 0, 60]);
   let mut state = State::default();
   let select = Selection { navi: Some(speaker), ..Selection::default() };
   let tick = |state: &mut State, held, pressed, talking, closing_speaker| {
    state.update(Setting::Switch, Conditions { held, pressed, talking, closing_speaker,
     prohibited:false, charging:false, boomerang:false, fishing_blocked:false, carrying:false,
     auto_focus:None, clear_airborne_flags:true }, select, [0;3], 0,
     |k| (k == speaker).then_some(actor));
   };
   tick(&mut state, true, true, false, None);
   assert!(state.switch_lock);
   tick(&mut state, false, false, true, None);
   assert_eq!(state.timer, 0);
   assert!(state.switch_lock);
   assert_eq!(state.focus, Some(speaker));
   tick(&mut state, held, false, true, Some(closing));
   let latched = hostile || closing != speaker;
   assert_eq!(state.switch_lock, latched);
   assert_eq!(state.focus, Some(speaker));
   tick(&mut state, held, false, false, None);
   assert_eq!(state.focus.is_some(), held || latched);
   for _ in 0..5 { tick(&mut state, false, false, false, None); }
   assert_eq!(state.focus.is_some(), latched);
  }
 }
 #[test]fn original_first_three_categories_precede_closer_npc_and_strict_edges(){
 let mut c=[candidate(0,1,[0,0,100]),candidate(1,4,[0,0,1])];
 let pick=|c:&[Candidate]|select(c,[0;3],0,None,false,false, |_|true, |_|true);
 assert_eq!(pick(&c).arrow,Some(key(0)));c[0].screen[0]=-20;
 assert_eq!(pick(&c).arrow,Some(key(1)));c[0].screen[0]=-19;
 assert_eq!(pick(&c).arrow,Some(key(0)));
 }
 #[test]fn native_leash_is_scale_on_squared_distance(){
 let c=candidate(0,1,[0,0,1300]);
 // 1300 exceeds effective sqrt(1000²/(1000/1500)), despite radius1500.
 assert!(RANGES[5].leashed(distance_sq(c.world,[0;3])));
 // 1224 does not (1000 * sqrt(1.5) = 1224.7).
 assert!(!RANGES[5].leashed(distance_sq(q8([0,0,1224]),[0;3])));
 }
 #[test]fn streaming_category_search_keeps_candidate_beyond_first_eight(){
 let candidates:Vec<_>=(0..19).map(|slot|candidate(slot,6,[0,0,100-slot as i32])).collect();
 let full=select(&candidates,[0;3],0,None,false,false, |_|true, |_|true);
 let mut stream=Search::new([0;3],0,None,false,false);
 for index in 0..ORDER.len(){let Some(category)=stream.category(index)else{break;};
  for batch in candidates.chunks(8){for c in batch{stream.offer(category,c, |_|true, |_|[0,0], |_|true);}}
 }
 let result=stream.finish(|_|true);assert_eq!(result.arrow,full.arrow);
 assert_eq!(result.arrow,Some(key(18)));assert!(result.searched);
 }
 #[test]fn invalid_generation_and_los_never_select(){
 let c=[candidate(0,1,[0,0,100])];
 assert_eq!(select(&c,[0;3],0,None,false,false, |_|false, |_|true).arrow,None);
 assert_eq!(select(&c,[0;3],0,None,false,false, |_|true, |_|false).arrow,None);
 }
}

/// Actor_UpdateAll's copied distance/yaw cache, computed by shared Player
/// engine code before the actor action moves its world position.
#[derive(Clone,Copy)]
pub struct ActorCache {pub xyz_distance_sq:u32,pub yaw_towards_player:i16}
impl ActorCache {
 pub const EMPTY:Self=Self{xyz_distance_sq:0,yaw_towards_player:0};
 /// `world` and `player_q8` are both Q8 world positions.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn native(world:[i32;3],player_q8:[i32;3])->Self {
  let dx=player_q8[0]-world[0];let dz=player_q8[2]-world[2];
  Self{xyz_distance_sq:distance_sq(player_q8,world),yaw_towards_player:crate::attention_math::atan2_s(dz,dx)}
 }
}

/// Owned publication from an original actor category. No code/model/COL view.
#[repr(C)]
#[derive(Clone,Copy)]
pub struct Snapshot {
 pub owner:ActorOwner,pub world:[i32;3],pub focus:[i32;3],
 pub cached_world:[i32;3],pub cached_player_q8:[i32;3],
 pub category:u8,pub enabled:bool,pub hostile:bool,pub lock_disabled:bool,
 pub range:u8,pub priority:u8,pub active:bool,
}
impl Snapshot {pub const EMPTY:Self=Self{owner:ActorOwner{profile:0,slot:0,generation:0},world:[0;3],focus:[0;3],cached_world:[0;3],cached_player_q8:[0;3],category:0,enabled:false,hostile:false,lock_disabled:false,range:0,priority:0,active:false};}
const _:()=assert!(core::mem::size_of::<Snapshot>()==64);
/// Eight copied rows per meadow publication / streaming batch. Forest cannot
/// treat this as a full-scene candidate bank: flush complete batches into Search
/// before refilling, retaining category traversal position until all actors fed.
#[repr(C)]
pub struct Frame {pub rows:[Snapshot;8],pub len:u8}
impl Frame {
 pub const fn new()->Self{Self{rows:[Snapshot::EMPTY;8],len:0}}
 pub fn clear(&mut self){self.len=0;}
 pub fn push(&mut self,row:Snapshot)->Result<(),()>{
  if self.len as usize==self.rows.len()||self.rows[..usize::from(self.len)].iter().any(|r|r.owner==row.owner){return Err(());}
  self.rows[usize::from(self.len)]=row;self.len+=1;Ok(())
 }
 pub fn rows(&self)->&[Snapshot]{&self.rows[..usize::from(self.len)]}
}
