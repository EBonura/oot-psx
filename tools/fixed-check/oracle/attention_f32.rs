//! Original attention selection and Player_UpdateZTargeting numeric ownership.
//! z_actor.c1649–1736,3433–3566; z_player.c3862–4020.
//! Candidate/projection/LOS views are loans for one Player-category update only.
use crate::oracle::dyna_owners::ActorOwner;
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
 pub world:[f32;3],pub focus:[f32;3],pub xyz_distance_sq:f32,pub yaw_towards_player:i16,
 pub screen:[i16;2],
}
#[derive(Clone,Copy)]
pub struct Range {pub distance_sq:f32,pub leash_scale:f32}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.rodata")]
static RANGES:[Range;10]=[
 Range{distance_sq:70.0*70.0,leash_scale:70.0/140.0},
 Range{distance_sq:170.0*170.0,leash_scale:170.0/255.0},
 Range{distance_sq:280.0*280.0,leash_scale:280.0/5600.0},
 Range{distance_sq:350.0*350.0,leash_scale:350.0/525.0},
 Range{distance_sq:700.0*700.0,leash_scale:700.0/1050.0},
 Range{distance_sq:1000.0*1000.0,leash_scale:1000.0/1500.0},
 Range{distance_sq:100.0*100.0,leash_scale:100.0/105.36842},
 Range{distance_sq:140.0*140.0,leash_scale:140.0/163.33333},
 Range{distance_sq:240.0*240.0,leash_scale:240.0/576.0},
 Range{distance_sq:280.0*280.0,leash_scale:280.0/280000.0},
];
// Original category numbers; SWITCH appears twice in the native order.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.rodata")]
static ORDER:[u8;12]=[9,5,1,3,4,7,11,0,6,8,10,0];
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
fn distance_sq(a:[f32;3],b:[f32;3])->f32{let x=a[0]-b[0];let y=a[1]-b[1];let z=a[2]-b[2];x*x+y*y+z*z}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
fn weighted(c:&Candidate,player:[f32;3],yaw:i16,focused:bool)->f32 {
 // ABS is narrowed back to s16 in the original: -32768 stays negative.
 let diff=c.yaw_towards_player.wrapping_sub(i16::MIN).wrapping_sub(yaw);
 let abs=(i32::from(diff).abs()) as i16;
 let d=c.xyz_distance_sq;
 if focused {if abs>0x4000||c.lock_disabled{f32::MAX}else{d-d*0.8*((0x4000-i32::from(abs)) as f32*(1.0/32768.0))}}
 else if abs>0x2aaa{f32::MAX}else{d}
}
#[derive(Clone,Copy,Default)]
pub struct Selection {pub arrow:Option<ActorOwner>,pub navi:Option<ActorOwner>,pub enemy_music:Option<ActorOwner>,pub searched:bool}
/// Owned numeric streaming reduction. Eight-row publications are transport
/// batches, never the maximum scene candidate count. A producer visits the
/// original category order and submits every eligible actor before advancing.
pub struct Search {
 player:[f32;3],shape_yaw:i16,focus:Option<ActorOwner>,searched:bool,
 nearest:Option<ActorOwner>,priority:Option<ActorOwner>,best:f32,best_priority:i32,
 enemy:Option<ActorOwner>,enemy_dist:f32,
}
impl Search {
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn new(player:[f32;3],shape_yaw:i16,focus:Option<ActorOwner>,in_cutscene:bool,backward:bool)->Self {
  Self{player,shape_yaw,focus,searched:!in_cutscene&&!(focus.is_some()&&backward),
   nearest:None,priority:None,best:f32::MAX,best_priority:i32::MAX,enemy:None,enemy_dist:f32::MAX}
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
  mut visible:impl FnMut(&Candidate)->bool){
  if !self.searched||c.category!=category||!c.active||!c.enabled||!valid(c.owner){return;}
  let d=c.xyz_distance_sq;
  if category==5&&c.hostile&&d<500.0*500.0&&d<self.enemy_dist{self.enemy=Some(c.owner);self.enemy_dist=d;}
  if Some(c.owner)==self.focus{return;}
  let w=weighted(c,self.player,self.shape_yaw,self.focus.is_some());
  let Some(range)=RANGES.get(c.range as usize)else{return;};
  if w<self.best&&w<range.distance_sq&&c.screen[0]>-20&&c.screen[0]<340&&c.screen[1]>-160&&c.screen[1]<400&&visible(c){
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
pub fn select(candidates:&[Candidate],player:[f32;3],shape_yaw:i16,focus:Option<ActorOwner>,
 in_cutscene:bool,backward:bool,mut valid:impl FnMut(ActorOwner)->bool,
 mut visible:impl FnMut(&Candidate)->bool)->Selection {
 let mut search=Search::new(player,shape_yaw,focus,in_cutscene,backward);
 for index in 0..ORDER.len(){
  let Some(category)=search.category(index)else{break;};
  for c in candidates.iter().filter(|c|c.category==category){search.offer(category,c,&mut valid,&mut visible);}
 }
 search.finish(valid)
}
#[derive(Clone,Copy,Default)]
pub struct State {pub focus:Option<ActorOwner>,pub timer:u8,pub switch_lock:bool,
 pub forced_release:bool,pub parallel:bool,pub targeting:bool,pub friendly:bool,pub parallel_yaw:i16}
#[derive(Clone,Copy)]
pub struct Conditions {pub held:bool,pub pressed:bool,pub prohibited:bool,pub talking:bool,
 pub charging:bool,pub boomerang:bool,pub fishing_blocked:bool,pub carrying:bool,
 pub auto_focus:Option<ActorOwner>,pub clear_airborne_flags:bool}
impl State {
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn release(&mut self){self.focus=None;self.switch_lock=false;}
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn clear(&mut self,clear_flags:bool){if clear_flags{self.targeting=false;self.friendly=false;self.parallel=false;self.forced_release=false;}self.release();}
 /// Resolver must revalidate profile/slot/generation on EVERY access. No
 /// Candidate reference or cold pointer persists beyond this synchronous call.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn update(&mut self,setting:Setting,input:Conditions,selection:Selection,player:[f32;3],shape_yaw:i16,
  mut resolve:impl FnMut(ActorOwner)->Option<Candidate>){
  if !input.held{self.forced_release=false;}
  if input.prohibited{self.timer=0;}
  else if input.held||self.switch_lock||input.auto_focus.is_some(){if self.timer<=5{self.timer=5;}else{self.timer-=1;}}
  else if self.parallel{self.timer=0;}else if self.timer!=0{self.timer-=1;}
  let ignore_leash=self.timer>=6;
  if input.talking||self.timer!=0||input.charging||input.boomerang {
   if !input.talking {
    if !input.boomerang&&!input.fishing_blocked&&input.pressed {
     let mut next=selection.navi.and_then(|key|resolve(key));self.targeting=true;
     if next.as_ref().map_or(false,|c|!c.lock_disabled){
      if next.as_ref().map(|c|c.owner)==self.focus{next=selection.arrow.and_then(|key|resolve(key));}
      let key=next.as_ref().map(|c|c.owner);
      if key!=self.focus{if setting==Setting::Switch{self.switch_lock=true;}self.focus=key;self.timer=15;}
      else if setting==Setting::Switch{self.release();}
      self.forced_release=false;
     }else if !self.parallel&&!self.forced_release{self.parallel=true;self.parallel_yaw=shape_yaw;}
    }
    if let Some(key)=self.focus{
     let c=resolve(key);
     let release=match c{None=>true,Some(c)=>!c.active||!c.enabled||(!ignore_leash&&RANGES.get(c.range as usize).map_or(true,|r|c.xyz_distance_sq*r.leash_scale>=r.distance_sq))};
     if Some(key)!=input.auto_focus&&release{self.release();self.forced_release=true;}
    }else if input.auto_focus.is_some(){self.focus=input.auto_focus.filter(|k|resolve(*k).is_some());}
   }
   if let Some(c)=self.focus.and_then(|k|resolve(k)){self.parallel=false;self.friendly=input.carrying||!(c.enabled&&c.hostile);}
   else if self.parallel{self.switch_lock=false;}else{self.clear(input.clear_airborne_flags);}
  }else{self.clear(input.clear_airborne_flags);}
 }
}



/// Actor_UpdateAll's copied distance/yaw cache, computed by shared Player
/// engine code before the actor action moves its world position.
#[derive(Clone,Copy)]
pub struct ActorCache {pub xyz_distance_sq:f32,pub yaw_towards_player:i16}
impl ActorCache {
 pub const EMPTY:Self=Self{xyz_distance_sq:0.0,yaw_towards_player:0};
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
 pub fn native(world:[f32;3],player_q8:[i32;3])->Self {
  let dx=player_q8[0] as f32/256.0-world[0];let dy=player_q8[1] as f32/256.0-world[1];let dz=player_q8[2] as f32/256.0-world[2];
  let xz=crate::oracle::focus_math::sqrt_nonnegative(dx*dx+dz*dz).unwrap_or(f32::NAN);
  Self{xyz_distance_sq:xz*xz+dy*dy,yaw_towards_player:crate::oracle::attention_math::atan2_s(dz,dx)}
 }
}

/// Owned publication from an original actor category. No code/model/COL view.
#[repr(C)]
#[derive(Clone,Copy)]
pub struct Snapshot {
 pub owner:ActorOwner,pub world:[f32;3],pub focus:[f32;3],
 pub cached_world:[f32;3],pub cached_player_q8:[i32;3],
 pub category:u8,pub enabled:bool,pub hostile:bool,pub lock_disabled:bool,
 pub range:u8,pub priority:u8,pub active:bool,
}
impl Snapshot {pub const EMPTY:Self=Self{owner:ActorOwner{profile:0,slot:0,generation:0},world:[0.0;3],focus:[0.0;3],cached_world:[0.0;3],cached_player_q8:[0;3],category:0,enabled:false,hostile:false,lock_disabled:false,range:0,priority:0,active:false};}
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
