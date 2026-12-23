//! Original focused-camera calculation. All state is copied numeric data;
//! target identity and collision services are validated scoped caller loans.
//! z_camera.c Camera_CalcAtForLockOn/CalcSlopeYAdj; no Parallel substitution.
//!
//! Fixed point (see `nf`): lengths and positions are `W` (Q8), rates, ratios and degrees are `S`
//! (Q12), angles are `s16` binary angles. The f32 version this replaced is the host-test oracle in
//! `tools/fixed-check/oracle/focus_camera_f32.rs`.
use crate::focus_math::{self as math,Geo};
use crate::nf::{self,S,W,lerp_s,lerp_w};
pub const SLOPE:u16=1;
pub const OFF_GROUND:u16=1<<7;
#[derive(Clone,Copy)]
#[repr(C)]
pub struct PlayerFrame{
 pub position:[W;3],pub shape_yaw:i16,pub height:W,pub ground_y:W,
 pub gravity:S,pub climbing_or_hanging:bool,pub floor_normal:[S;3],
}
#[derive(Clone,Copy)]
#[repr(C)]
pub struct Camera{
 pub eye:[W;3],pub eye_next:[W;3],pub at:[W;3],
 pub player_to_at:[W;3],pub xz_rate:S,pub y_rate:S,
 pub fov:S,pub at_lerp:S,
 pub distance:W,pub radius_rate_inverse:S,pub fov_rate:S,
 pub roll:i16,pub input_pitch:i16,pub input_yaw:i16,
}
// Pure fixed-point utility. Keep a single resident copy so the camera
// image has room for its actor and wall checks in the signed-low window.
#[inline(never)]
pub(crate) fn lerp_angle(target:i16,current:i16,scale:S,minimum:i16)->i16{
 let difference=target.wrapping_sub(current);
 if i32::from(difference).abs()>=i32::from(minimum){
  // Camera_LERPCeilS adds 0.5 then casts toward zero, including on
  // negative steps. At Q12 scales 0..1 the product is at most 2^27.
  // Above 24 significant bits f32 rounds to a multiple of 2, 4 or 8.
  // Only rounding across an integer step affects the cast. Halfway
  // cases round to that boundary (an even multiple of every spacing).
  let product = i32::from(difference) * scale.0;
  let high = product.unsigned_abs() >> 24;
  let half = if high >= 4 { 4 } else if high >= 2 { 2 } else { high as i32 };
  let step = (product + 2048 + if product < 0 { -half } else { half }) / 4096;
  current.wrapping_add(step as i16)
 }else{target}
}
/// `(f32::from(angle) * scale) as i32`: an angle scaled by a ratio, truncated toward zero.
#[inline(always)]
fn scaled(angle:i16,scale:S)->i32{(i32::from(angle)*scale.0)/4096}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub(crate) fn clamp_lerp(current:S,maximum:S)->S{
 if current<S::ratio(12,100){S::ratio(12,100)}else if current>=maximum{maximum}else{S::ratio(11,10)*current}
}
/// Both lock-on modes blend from their initial camera for five updates.
/// The start of a friendly lock aims from Link's head. Battle supplies
/// its own initial target yaw. Preserve both angles for the pitch step.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn enter_lock(camera:&Camera, timer:&mut i16, initial:Geo, eye:Geo, yaw:i16,
              player_target:&mut Geo, desired:&mut Geo)->bool{
 let skip=*timer<1;
 *timer=timer.wrapping_sub(1);
 if skip{return true;}
 *player_target=math::between(camera.at,camera.eye);
 player_target.yaw=yaw.wrapping_sub(0x7fff);
 let radius_step=(initial.r-player_target.r)*S::ratio(1,4);
 let yaw_step=(i32::from(initial.yaw.wrapping_sub(player_target.yaw))/4) as i16;
 let pitch_step=(i32::from(initial.pitch.wrapping_sub(player_target.pitch))/4) as i16;
 desired.r=lerp_w(player_target.r+radius_step*i32::from(*timer),eye.r,S::ratio(1,2),W::units(1));
 desired.yaw=lerp_angle(player_target.yaw.wrapping_add(yaw_step.wrapping_mul(*timer)),eye.yaw,S::ratio(1,2),10);
 desired.pitch=lerp_angle(player_target.pitch.wrapping_add(pitch_step.wrapping_mul(*timer)),eye.pitch,S::ratio(1,2),10);
 false
}

/// Distance-dependent swing shared by Camera_KeepOn1 and Camera_Battle1.
/// Their different inner-angle rates are supplied by the caller.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn lock_yaw(target:Geo, radius:W, yaw:i16, swing:S, inner_scale:S)->i16{
 let delta=target.yaw.wrapping_sub(yaw.wrapping_sub(0x7fff));
 let angle_limit=math::camera_angle(swing);
 if i32::from(delta).abs()>i32::from(angle_limit){
  let angle=math::degrees(delta);
  let limit=swing+S::int(10)*(clamp_signed(target.r,radius)/radius);
  let coefficient=(limit*limit-S::int(2))/(limit-S::int(360));
  let denominator=coefficient*angle+(S::int(2)-S::int(360)*coefficient);
  let correction=math::camera_angle(angle*angle/denominator);
  let change=if delta>=0{correction}else{correction.wrapping_neg()};
  yaw.wrapping_sub(0x7fff).wrapping_add(change).wrapping_sub(0x7fff)
 }else{
  let limit=if delta>=0{angle_limit}else{angle_limit.wrapping_neg()};
  yaw.wrapping_sub(scaled(limit.wrapping_sub(delta),inner_scale) as i16)
 }
}

#[derive(Clone,Copy)]
#[repr(C)]
pub struct Friendly{
 pub target:Option<crate::dyna_owners::ActorOwner>,pub anim_timer:i16,
 pub initial_radius:W,pub initial_yaw:i16,pub initial_pitch:i16,pub y_position_offset:W,
}
#[derive(Clone,Copy)]
pub struct EyeRequest{pub at:[W;3],pub desired:[W;3],pub extended:[W;3],pub reverse_normal:[S;3],pub active:bool,pub kind:CollisionKind}
impl EyeRequest {
 #[optimize(size)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 fn prepare(at:[W;3],desired:[W;3],active:bool,kind:CollisionKind)->Result<Self,ModeError>{
  // z_camera.c377 and z_olib.c56: ray extends eight; normalization keeps its
  // independent x*x+y*y+z*z order and minimum distance 0.01.
  let mut geo=math::between(at,desired);
  let difference=nf::sub3(desired,at);
  let distance=nf::length(difference).max(W::ratio(1,100));
  let reverse_normal=core::array::from_fn(|i|-(difference[i]/distance));
  geo.r+=W::units(8);
  Ok(Self{at,desired,extended:math::add_geo(at,geo),reverse_normal,active,kind})
 }
}
#[derive(Clone,Copy)]
pub enum CollisionKind{BgCheckInfo,Alternate}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum ModeError{InvalidTarget,InvalidNumericState}
impl Friendly{
 pub const fn new()->Self{Self{target:None,anim_timer:0,initial_radius:W::ZERO,initial_yaw:0,initial_pitch:0,y_position_offset:W::ZERO}}
 /// Camera_KeepOn1 with original Normal0 friendly data. Only the original
 /// CAM_VIEW_TARGET actor path is admitted here; other view overrides require
 /// their actual producer before use. The caller revalidates target generation.
 /// Collision is a scoped engine stage between begin and finish, not a fake
 /// clear ray or an additional Player body update.
 // Built for size (once a tick): the Camera image shares the Deku Tree's workspace with the tower and charge rows.
 #[inline(never)]
 #[optimize(size)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn begin(&mut self,camera:&mut Camera,player:PlayerFrame,
  target:Option<(crate::dyna_owners::ActorOwner,[W;3])>,previous_player_y:W,
  speed_ratio:S,active:bool,reload:bool)->Result<Option<EyeRequest>,ModeError>{
  let Some((key,target_position))=target else{self.target=None;return Err(ModeError::InvalidTarget);};
  let eye_geo=math::between(camera.at,camera.eye);
  let next_geo=math::between(camera.at,camera.eye_next);
  // normal = 1.0 - 0.1 - (-0.1 * (68.0 / height))
  let normal=S::ONE-S::ratio(1,10)-(S::ratio(-1,10)*(W::units(68)/player.height));
  let y_offset=S::ratio(-1,5)*player.height*normal;let y_off_ground=S::ratio(-1,2)*player.height*normal;
  if reload{
   self.target=Some(key);self.anim_timer=5;self.initial_yaw=eye_geo.yaw;
   self.initial_pitch=eye_geo.pitch;self.initial_radius=eye_geo.r;self.y_position_offset=previous_player_y;
  }
  if active{camera.input_pitch=eye_geo.pitch.wrapping_neg();camera.input_yaw=eye_geo.yaw.wrapping_sub(0x7fff);}
  if self.target!=Some(key){self.target=Some(key);camera.at_lerp=S::ZERO;}
  camera.xz_rate=lerp_s(S::ONE,camera.xz_rate,S::ratio(1,2)*speed_ratio,S::ratio(1,10));
  camera.y_rate=lerp_s(S::ONE,camera.y_rate,S::ratio(1,5)*speed_ratio,S::ratio(1,10));
  camera.fov_rate=lerp_s(S::ratio(1,20),camera.fov_rate,speed_ratio*S::ratio(1,20),S::ratio(1,10));
  let off_ground=!(player.ground_y==player.position[1]||player.gravity>S::ratio(-1,10)||player.climbing_or_hanging);
  if !off_ground{self.y_position_offset=player.position[1];}
  camera.calc_at_lock_on(player,next_geo,target_position,if off_ground{y_off_ground}else{y_offset},W::units(120),
   &mut self.y_position_offset,SLOPE|if off_ground{OFF_GROUND}else{0},true);
  let head=[player.position[0],player.position[1]+player.height+y_offset,player.position[2]];
  let mut player_target=math::between(head,target_position);
  let ratio=if player_target.r>W::units(120){S::ONE}else{player_target.r/W::units(120)};
  let mut desired=math::between(camera.at,camera.eye_next);
  let (radius_target,radius_inverse)=if desired.r<W::units(120){(W::units(120),S::int(20))}
   else if desired.r>W::units(140){(W::units(140),S::int(20))}else{(desired.r,S::ONE)};
  camera.radius_rate_inverse=lerp_s(radius_inverse,camera.radius_rate_inverse,S::ratio(1,2),S::ratio(1,10));
  camera.distance=lerp_w(radius_target,camera.distance,S::ONE/camera.radius_rate_inverse,W::ratio(1,5));
  desired.r=camera.distance;
  let radius=camera.distance;
  let mut at_target=math::between(camera.at,target_position);
  at_target.r=radius-(if at_target.r<=radius{at_target.r}else{radius})*S::ratio(1,2);
  let swing=S::int(25)+S::int(45-25)*(S::ratio(11,10)-ratio);
  desired.r=lerp_w(radius,camera.distance,S::ratio(6,100),W::units(2));camera.distance=desired.r;
  desired.yaw=next_geo.yaw;
  let skip_eye=if self.anim_timer!=0{
   let initial=Geo{r:self.initial_radius,yaw:self.initial_yaw,pitch:self.initial_pitch};
   enter_lock(camera,&mut self.anim_timer,initial,eye_geo,player_target.yaw,&mut player_target,&mut desired)
  }else{
   desired.yaw=lock_yaw(at_target,desired.r,next_geo.yaw,swing,(S::ONE-speed_ratio)*S::ratio(1,50));
   false
  };
  if skip_eye{return Ok(None);}
  let mut pitch=math::camera_angle(S::int(-5)+S::int(15+5)*ratio);
  pitch=pitch.wrapping_sub(scaled(player_target.pitch,S::ratio(1,2)+ratio*S::ratio(1,2)) as i16);
  pitch=pitch.wrapping_add(scaled(at_target.pitch,S::ratio(15,100)) as i16);
  pitch=pitch.clamp(-0x3200,0x3200);
  desired.pitch=lerp_angle(pitch,next_geo.pitch,S::ratio(1,10),10);
  camera.eye_next=math::add_geo(camera.at,desired);
  Ok(Some(EyeRequest::prepare(camera.at,camera.eye_next,active,CollisionKind::BgCheckInfo)?))
 }
 /// Native Normal0 KEEPON1_FLAG_0 always requests Camera_BGCheckInfo when
 /// active. Supply its actual result; no synthetic unobstructed completion.
 #[optimize(size)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn finish(&mut self,camera:&mut Camera,request:Option<EyeRequest>,resolved:Option<[W;3]>,off_ground:bool)->Result<(),ModeError>{
  if let Some(request)=request{
   camera.eye=if request.active{resolved.ok_or(ModeError::InvalidNumericState)?}else{request.desired};
   let delta=nf::sub3(camera.at,camera.eye);
   let distance=nf::length(delta);
   let distance=if distance.abs()>=W::ratio(1,100){distance}else{W::ratio(1,100)};
   // One unit toward the look-at point.
   for axis in 0..3{camera.eye[axis]+=(delta[axis]/distance).to_w();}
  }
  camera.fov=lerp_s(S::int(45),camera.fov,camera.fov_rate,S::ONE);
  camera.roll=lerp_angle(0,camera.roll,S::ratio(1,2),10);
  camera.at_lerp=clamp_lerp(camera.at_lerp,if off_ground{S::ratio(3,10)}else{S::ratio(1,2)});Ok(())
 }
}

/// Original Camera_Battle1 read/write state. No target pointer survives a call.
#[derive(Clone,Copy)]
#[repr(C)]
pub struct Battle{
 pub target:Option<crate::dyna_owners::ActorOwner>,pub anim_timer:i16,pub charge_timer:i16,
 pub initial_radius:W,pub initial_yaw:i16,pub initial_pitch:i16,pub y_position_offset:W,
 pub pitch_scale:S,pub roll:S,
}
#[derive(Clone,Copy)]
pub enum BattleOutput{
 Reload,
 Frame{eye:Option<EyeRequest>,distance_ratio:S,fov:S,speed_ratio:S},
}
impl Battle{
 pub const fn new()->Self{Self{target:None,anim_timer:0,charge_timer:40,initial_radius:W::ZERO,initial_yaw:0,
  initial_pitch:0,y_position_offset:W::ZERO,pitch_scale:S::ratio(1,10),roll:S::ZERO}}
 /// Original Normal0 BATT1 values, including charge recovery and target-swap
 /// reload. Spin action itself is not invented by implementing its camera arm.
 // Built for size (once a tick): the Camera image shares the Deku Tree's workspace with the tower and charge rows.
 #[inline(never)]
 #[optimize(size)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn begin(&mut self,camera:&mut Camera,player:PlayerFrame,
  target:Option<(crate::dyna_owners::ActorOwner,[W;3])>,previous_player_y:W,
  speed_ratio:S,charging:bool,active:bool,reload:bool,skybox_disabled:bool)->Result<BattleOutput,ModeError>{
  if reload{self.charge_timer=40;self.pitch_scale=S::ratio(1,10);}
  let mut distance=W::units(180);let mut pitch_initial=S::ZERO;let mut pitch_final=S::int(10);let mut fov=S::int(50);
  if charging{
   self.pitch_scale=lerp_s(S::ratio(1,10)*(S::ONE-S::ratio(1,2)),self.pitch_scale,S::ratio(1,2),S::ratio(1,10));
   camera.xz_rate=lerp_s(S::ratio(1,5),camera.xz_rate,S::ratio(1,2),S::ratio(1,10));
   camera.y_rate=lerp_s(S::ratio(1,5),camera.y_rate,S::ratio(1,2),S::ratio(1,10));
   if self.charge_timer> -20{self.charge_timer-=1;}else{distance=W::units(250);pitch_initial=S::int(50);pitch_final=S::int(40);fov=S::int(60);}
  }else if self.charge_timer<0{
   distance=W::units(250);pitch_initial=S::int(50);pitch_final=S::int(40);fov=S::int(60);self.charge_timer+=1;
  }else{
   self.charge_timer=40;self.pitch_scale=lerp_s(S::ratio(1,10),self.pitch_scale,S::ratio(1,2),S::ratio(1,10));
   camera.xz_rate=lerp_s(S::ratio(6,10),camera.xz_rate,S::ratio(1,2)*speed_ratio,S::ratio(1,10));
   camera.y_rate=lerp_s(S::ratio(6,10),camera.y_rate,S::ratio(1,5)*speed_ratio,S::ratio(1,10));
  }
  camera.fov_rate=lerp_s(S::ratio(1,20),camera.fov_rate,speed_ratio*S::ratio(1,20),S::ratio(1,10));
  let eye_geo=math::between(camera.at,camera.eye);
  let next_geo=math::between(camera.at,camera.eye_next);
  let Some((key,target_position))=target else{self.target=None;return Err(ModeError::InvalidTarget);};
  if reload{
   self.roll=S::ZERO;self.target=Some(key);self.anim_timer=5;
   self.initial_yaw=eye_geo.yaw;self.initial_pitch=eye_geo.pitch;
   self.initial_radius=eye_geo.r;self.y_position_offset=previous_player_y;
  }
  if active{camera.input_pitch=eye_geo.pitch.wrapping_neg();camera.input_yaw=eye_geo.yaw.wrapping_sub(0x7fff);}
  let off_ground=!(player.ground_y==player.position[1]||player.gravity>S::ratio(-1,10)||player.climbing_or_hanging);
  if !off_ground{self.y_position_offset=player.position[1];}
  if self.anim_timer==0{camera.at_lerp=clamp_lerp(camera.at_lerp,if off_ground{S::ratio(1,4)}else{S::ratio(8,10)});}
  if self.target!=Some(key){return Ok(BattleOutput::Reload);}
  let normal=S::ONE-S::ratio(1,10)-(S::ratio(-1,10)*(W::units(68)/player.height));
  let y_offset=S::ratio(-1,5)*player.height*normal;let y_air=S::ratio(-2,5)*player.height*normal;
  let initial_target=camera.calc_at_lock_on(player,next_geo,target_position,if off_ground{y_air}else{y_offset},
   distance,&mut self.y_position_offset,SLOPE|2|if off_ground{OFF_GROUND}else{0},true);
  let head=[player.position[0],player.position[1]+player.height+y_offset,player.position[2]];
  let mut player_target=math::between(head,target_position);
  let ratio=if player_target.r>distance{S::ONE}else{player_target.r/distance};
  let mut at_target=math::between(camera.at,target_position);
  at_target.r=distance-(if at_target.r<=distance{at_target.r}else{distance})*S::ratio(1,2);
  let swing=S::int(10)+S::int(80-10)*(S::ratio(11,10)-ratio);
  camera.distance=lerp_w(distance,camera.distance,S::ratio(6,100),W::units(2));
  let mut desired=Geo{r:camera.distance,yaw:next_geo.yaw,pitch:next_geo.pitch};
  let skip=if self.anim_timer!=0{
   let initial=Geo{r:self.initial_radius,yaw:self.initial_yaw,pitch:self.initial_pitch};
   enter_lock(camera,&mut self.anim_timer,initial,eye_geo,initial_target.yaw,&mut player_target,&mut desired)
  }else{
   desired.yaw=lock_yaw(at_target,desired.r,next_geo.yaw,swing,(S::ONE-speed_ratio)*S::ratio(1,20));
   false
  };
  let eye=if skip{None}else{
   let angle=pitch_initial+(pitch_final-pitch_initial)*ratio;
   let mut pitch=math::camera_angle(angle).wrapping_sub(scaled(player_target.pitch,S::ratio(1,2)+ratio*S::ratio(1,2)) as i16);
   pitch=pitch.wrapping_add(scaled(at_target.pitch,S::ratio(1,4)) as i16).clamp(-0x2aa8,0x2aa8);
   desired.pitch=lerp_angle(pitch,next_geo.pitch,self.pitch_scale,10);
   camera.eye_next=math::add_geo(camera.at,desired);
   Some(EyeRequest::prepare(camera.at,camera.eye_next,active,
    if skybox_disabled{CollisionKind::Alternate}else{CollisionKind::BgCheckInfo})?)
  };
  Ok(BattleOutput::Frame{eye,distance_ratio:ratio,fov,speed_ratio})
 }
 /// Supply the real collision result selected in EyeRequest; Battle1 has no
 /// KeepOn1 extra one-unit eye translation. Original roll/FOV always follow.
 #[optimize(size)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn finish(&mut self,camera:&mut Camera,output:BattleOutput,resolved:Option<[W;3]>,
  melee_weapon_state_nonzero:bool,health:u16)->Result<(),ModeError>{
  let BattleOutput::Frame{eye,distance_ratio:ratio,fov,speed_ratio}=output else{return Ok(());};
  if let Some(request)=eye{camera.eye=if request.active{resolved.ok_or(ModeError::InvalidNumericState)?}else{request.desired};}
  self.roll+=((S::int(-6)*speed_ratio*(S::ONE-ratio))-self.roll)*S::ratio(8,100);
  camera.roll=math::camera_angle(self.roll);
  let factor=if melee_weapon_state_nonzero||health<=0x10{S::ratio(8,10)}else{S::ONE};
  camera.fov=lerp_s(factor*(fov-(fov*S::ratio(1,20))*ratio),camera.fov,camera.fov_rate,S::ONE);Ok(())
 }
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn lerp_vector(target:[W;3],current:&mut[W;3],y_scale:S,xz_scale:S,minimum:W){
 current[0]=lerp_w(target[0],current[0],xz_scale,minimum);
 current[1]=lerp_w(target[1],current[1],y_scale,minimum);
 current[2]=lerp_w(target[2],current[2],xz_scale,minimum);
}
/// `value` limited to `[-maximum, maximum]`.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn clamp_signed(value:W,maximum:W)->W{
 if value.abs()<=maximum{value}else if value.0>=0{maximum}else{-maximum}
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn slope_adjustment(normal:[S;3],player_yaw:i16,eye_yaw:i16)->W{
 // Only the direction of the (unit) floor normal matters; its Q12 components are read as lengths.
 let geo=math::between([W::ZERO;3],normal.map(|n|W(n.0)));
 let intermediate=nf::cos_s(geo.pitch)*nf::cos_s(player_yaw.wrapping_sub(geo.yaw));
 W::units(25)*intermediate.abs()*nf::cos_s(player_yaw.wrapping_sub(eye_yaw))
}
impl Camera{
 /// Original Camera_CalcAtForLockOn. Returns the unmodified head→target geo
 /// needed by KeepOn1/Battle1; no actor pointer or target view is retained.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 #[optimize(size)]
 pub fn calc_at_lock_on(&mut self,player:PlayerFrame,eye_at:Geo,target:[W;3],
  y_offset:W,distance:W,y_position_offset:&mut W,flags:u16,
  slope_adjustment_enabled:bool)->Geo{
  let mut desired=[W::ZERO,player.height+y_offset,W::ZERO];
  if slope_adjustment_enabled&&flags&SLOPE!=0{
   desired[1]-=slope_adjustment(player.floor_normal,player.shape_yaw,eye_at.yaw);
  }
  let head=[player.position[0],player.position[1]+player.height,player.position[2]];
  let original_geo=math::between(head,target);let mut geo=original_geo;
  if distance<geo.r{geo.r*=S::ratio(15,100);}
  else{
   let height_ratio=nf::clamp_signed((player.position[1]-player.ground_y)/player.height,S::ONE);
   geo.r=(geo.r*S::ratio(75,100))-((geo.r*S::ratio(75-15,100))*(geo.r/distance));
   geo.r-=(geo.r*height_ratio)*height_ratio;
  }
  if flags&OFF_GROUND!=0{geo.r*=S::ratio(1,5);self.xz_rate=S::ratio(1,100);self.y_rate=S::ratio(1,100);}
  let look_offset=math::add_geo([W::ZERO;3],geo);
  for axis in 0..3{desired[axis]+=look_offset[axis];}
  if player.ground_y==player.position[1]||player.gravity>S::ratio(-1,10)||player.climbing_or_hanging{
   *y_position_offset=lerp_w(player.position[1],*y_position_offset,S::ratio(4,10),W::ratio(1,10));
   desired[1]-=player.position[1]-*y_position_offset;
   lerp_vector(desired,&mut self.player_to_at,self.y_rate,self.xz_rate,W::ratio(1,10));
  }else{
   let mut delta=player.position[1]-*y_position_offset;
   let dx=self.at[0]-self.eye[0];let dz=self.at[2]-self.eye[2];
   let xz=(dx*dx+dz*dz).sqrt();
   if flags&OFF_GROUND==0{
    // limit = tan(fov * 0.4 degrees) * xz. The original's unused FAtan2F result has no state effect.
    let limit=xz*nf::tan_s(math::camera_angle(self.fov*S::ratio(4,10)));
    if limit<delta{*y_position_offset+=delta-limit;delta=limit;}
    else if delta< -limit{*y_position_offset+=delta+limit;delta= -limit;}
    desired[1]-=delta;
   }else{
    let angle=nf::atan2_binang(xz.0,delta.0);
    let high=math::camera_angle(S::int(20));let low=math::camera_angle(S::int(-10));
    let factor=if angle>high{S::ONE-nf::sin_s(angle.wrapping_sub(high))}
     else if angle<low{S::ONE-nf::sin_s(low.wrapping_sub(angle))}else{S::ONE};
    desired[1]-=delta*factor;
   }
   lerp_vector(desired,&mut self.player_to_at,S::ratio(1,2),S::ratio(1,2),W::ratio(1,10));
   self.y_rate=S::ratio(1,2);self.xz_rate=S::ratio(1,2);
  }
  let target_at=[player.position[0]+self.player_to_at[0],player.position[1]+self.player_to_at[1],player.position[2]+self.player_to_at[2]];
  lerp_vector(target_at,&mut self.at,self.at_lerp,self.at_lerp,W::ratio(2,10));
  original_geo
 }
}
