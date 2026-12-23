//! Original focused-camera calculation. All state is copied numeric data;
//! target identity and collision services are validated scoped caller loans.
//! z_camera.c Camera_CalcAtForLockOn/CalcSlopeYAdj; no Parallel substitution.
use crate::oracle::focus_math::{self as math,Geo};
pub const SLOPE:u16=1;
pub const OFF_GROUND:u16=1<<7;
#[derive(Clone,Copy)]
#[repr(C)]
pub struct PlayerFrame{
 pub position:[f32;3],pub shape_yaw:i16,pub height:f32,pub ground_y:f32,
 pub gravity:f32,pub climbing_or_hanging:bool,pub floor_normal:[f32;3],
}
#[derive(Clone,Copy)]
#[repr(C)]
pub struct Camera{
 pub eye:[f32;3],pub eye_next:[f32;3],pub at:[f32;3],
 pub player_to_at:[f32;3],pub xz_rate:f32,pub y_rate:f32,
 pub fov:f32,pub at_lerp:f32,
 pub distance:f32,pub radius_rate_inverse:f32,pub fov_rate:f32,
 pub roll:i16,pub input_pitch:i16,pub input_yaw:i16,
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn lerp(target:f32,current:f32,scale:f32,minimum:f32)->f32{
 let difference=target-current;
 if difference.abs()>=minimum{current+difference*scale}else{target}
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn lerp_angle(target:i16,current:i16,scale:f32,minimum:i16)->i16{
 let difference=target.wrapping_sub(current);
 if i32::from(difference).abs()>=i32::from(minimum){
  let step=((f32::from(difference)*scale+0.5) as i32) as i16;
  current.wrapping_add(step)
 }else{target}
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn clamp_lerp(current:f32,maximum:f32)->f32{
 if current<0.12{0.12}else if current>=maximum{maximum}else{1.1*current}
}
#[derive(Clone,Copy)]
#[repr(C)]
pub struct Friendly{
 pub target:Option<crate::oracle::dyna_owners::ActorOwner>,pub anim_timer:i16,
 pub initial_radius:f32,pub initial_yaw:i16,pub initial_pitch:i16,pub y_position_offset:f32,
}
#[derive(Clone,Copy)]
pub struct EyeRequest{pub at:[f32;3],pub desired:[f32;3],pub extended:[f32;3],pub reverse_normal:[f32;3],pub active:bool,pub kind:CollisionKind}
impl EyeRequest {
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 fn prepare(at:[f32;3],desired:[f32;3],active:bool,kind:CollisionKind)->Result<Self,ModeError>{
  // z_camera.c377 and z_olib.c56: ray extends eight; normalization keeps its
  // independent original x*x+y*y+z*z order and minimum distance 0.01.
  let mut geo=math::between(at,desired).ok_or(ModeError::InvalidNumericState)?;
  let difference:[f32;3]=core::array::from_fn(|i|desired[i]-at[i]);
  let distance=math::sqrt_nonnegative(difference[0]*difference[0]+difference[1]*difference[1]+difference[2]*difference[2]).ok_or(ModeError::InvalidNumericState)?.max(0.01);
  let reverse_normal=core::array::from_fn(|i|-(difference[i]/distance));
  geo.r+=8.0;
  Ok(Self{at,desired,extended:math::add_geo(at,geo),reverse_normal,active,kind})
 }
}
#[derive(Clone,Copy)]
pub enum CollisionKind{BgCheckInfo,Alternate}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum ModeError{InvalidTarget,InvalidNumericState}
impl Friendly{
 pub const fn new()->Self{Self{target:None,anim_timer:0,initial_radius:0.0,initial_yaw:0,initial_pitch:0,y_position_offset:0.0}}
 /// Camera_KeepOn1 with original Normal0 friendly data. Only the original
 /// CAM_VIEW_TARGET actor path is admitted here; other view overrides require
 /// their actual producer before use. The caller revalidates target generation.
 /// Collision is a scoped engine stage between begin and finish, not a fake
 /// clear ray or an additional Player body update.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn begin(&mut self,camera:&mut Camera,player:PlayerFrame,
  target:Option<(crate::oracle::dyna_owners::ActorOwner,[f32;3])>,previous_player_y:f32,
  speed_ratio:f32,active:bool,reload:bool)->Result<Option<EyeRequest>,ModeError>{
  let Some((key,target_position))=target else{self.target=None;return Err(ModeError::InvalidTarget);};
  let eye_geo=math::between(camera.at,camera.eye).ok_or(ModeError::InvalidNumericState)?;
  let next_geo=math::between(camera.at,camera.eye_next).ok_or(ModeError::InvalidNumericState)?;
  let normal=1.0-0.1-(-0.1*(68.0/player.height));
  let y_offset= -0.2*player.height*normal;let y_off_ground= -0.5*player.height*normal;
  if reload{
   self.target=Some(key);self.anim_timer=5;self.initial_yaw=eye_geo.yaw;
   self.initial_pitch=eye_geo.pitch;self.initial_radius=eye_geo.r;self.y_position_offset=previous_player_y;
  }
  if active{camera.input_pitch=eye_geo.pitch.wrapping_neg();camera.input_yaw=eye_geo.yaw.wrapping_sub(0x7fff);}
  if self.target!=Some(key){self.target=Some(key);camera.at_lerp=0.0;}
  camera.xz_rate=lerp(1.0,camera.xz_rate,0.5*speed_ratio,0.1);
  camera.y_rate=lerp(1.0,camera.y_rate,0.2*speed_ratio,0.1);
  camera.fov_rate=lerp(0.05,camera.fov_rate,speed_ratio*0.05,0.1);
  let off_ground=!(player.ground_y==player.position[1]||player.gravity> -0.1||player.climbing_or_hanging);
  if !off_ground{self.y_position_offset=player.position[1];}
  camera.calc_at_lock_on(player,next_geo,target_position,if off_ground{y_off_ground}else{y_offset},120.0,
   &mut self.y_position_offset,SLOPE|if off_ground{OFF_GROUND}else{0},true).ok_or(ModeError::InvalidNumericState)?;
  let head=[player.position[0],player.position[1]+player.height+y_offset,player.position[2]];
  let mut player_target=math::between(head,target_position).ok_or(ModeError::InvalidNumericState)?;
  let ratio=if player_target.r>120.0{1.0}else{player_target.r/120.0};
  let mut desired=math::between(camera.at,camera.eye_next).ok_or(ModeError::InvalidNumericState)?;
  let (radius_target,radius_inverse)=if desired.r<120.0{(120.0,20.0)}else if desired.r>140.0{(140.0,20.0)}else{(desired.r,1.0)};
  camera.radius_rate_inverse=lerp(radius_inverse,camera.radius_rate_inverse,0.5,0.1);
  camera.distance=lerp(radius_target,camera.distance,1.0/camera.radius_rate_inverse,0.2);
  desired.r=camera.distance;
  let radius=camera.distance;
  let mut at_target=math::between(camera.at,target_position).ok_or(ModeError::InvalidNumericState)?;
  at_target.r=radius-(if at_target.r<=radius{at_target.r}else{radius})*0.5;
  let swing=25.0+((45.0-25.0)*(1.1-ratio));let swing_outer=swing+10.0;
  desired.r=lerp(radius,camera.distance,0.06,2.0);camera.distance=desired.r;
  desired.yaw=next_geo.yaw;
  let mut delta=at_target.yaw.wrapping_sub(next_geo.yaw.wrapping_sub(0x7fff));
  let mut skip_eye=false;
  if self.anim_timer!=0{
   if self.anim_timer>=1{
    let timer=self.anim_timer-1;let target_yaw=player_target.yaw;
    player_target=math::between(camera.at,camera.eye).ok_or(ModeError::InvalidNumericState)?;
    player_target.yaw=target_yaw.wrapping_sub(0x7fff);
    let radius_step=(self.initial_radius-player_target.r)*0.25;
    let yaw_step=(f32::from(self.initial_yaw.wrapping_sub(player_target.yaw))*0.25) as i16;
    let pitch_step=(f32::from(self.initial_pitch.wrapping_sub(player_target.pitch))*0.25) as i16;
    desired.r=lerp(player_target.r+radius_step*f32::from(timer),eye_geo.r,0.5,1.0);
    desired.yaw=lerp_angle(player_target.yaw.wrapping_add(yaw_step.wrapping_mul(timer)),eye_geo.yaw,0.5,10);
    desired.pitch=lerp_angle(player_target.pitch.wrapping_add(pitch_step.wrapping_mul(timer)),eye_geo.pitch,0.5,10);
   }else{skip_eye=true;}
   self.anim_timer=self.anim_timer.wrapping_sub(1);
  }else if i32::from(delta).abs()>i32::from(math::camera_angle(swing)){
   let angle=math::degrees(delta);
   let clamp=swing+(swing_outer-swing)*(clamp_signed(at_target.r,desired.r)/desired.r);
   let temp=(clamp*clamp-2.0)/(clamp-360.0);
   let denominator=temp*angle+(2.0-360.0*temp);
   let correction=math::camera_angle(angle*angle/denominator);
   delta=if delta>=0{correction}else{correction.wrapping_neg()};
   desired.yaw=next_geo.yaw.wrapping_sub(0x7fff).wrapping_add(delta).wrapping_sub(0x7fff);
  }else{
   let scale=(1.0-speed_ratio)*0.02;
   let limit=if delta>=0{math::camera_angle(swing)}else{math::camera_angle(swing).wrapping_neg()};
   desired.yaw=next_geo.yaw.wrapping_sub(((f32::from(limit.wrapping_sub(delta))*scale) as i32) as i16);
  }
  if skip_eye{return Ok(None);}
  let mut pitch=math::camera_angle(-5.0+(15.0-(-5.0))*ratio);
  pitch=pitch.wrapping_sub(((f32::from(player_target.pitch)*(0.5+ratio*0.5)) as i32) as i16);
  pitch=pitch.wrapping_add(((f32::from(at_target.pitch)*0.15) as i32) as i16);
  pitch=pitch.clamp(-0x3200,0x3200);
  desired.pitch=lerp_angle(pitch,next_geo.pitch,0.1,10);
  camera.eye_next=math::add_geo(camera.at,desired);
  Ok(Some(EyeRequest::prepare(camera.at,camera.eye_next,active,CollisionKind::BgCheckInfo)?))
 }
 /// Native Normal0 KEEPON1_FLAG_0 always requests Camera_BGCheckInfo when
 /// active. Supply its actual result; no synthetic unobstructed completion.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn finish(&mut self,camera:&mut Camera,request:Option<EyeRequest>,resolved:Option<[f32;3]>,off_ground:bool)->Result<(),ModeError>{
  if let Some(request)=request{
   camera.eye=if request.active{resolved.ok_or(ModeError::InvalidNumericState)?}else{request.desired};
   let delta=[camera.at[0]-camera.eye[0],camera.at[1]-camera.eye[1],camera.at[2]-camera.eye[2]];
   let distance=math::sqrt_nonnegative(delta[0]*delta[0]+delta[1]*delta[1]+delta[2]*delta[2]).ok_or(ModeError::InvalidNumericState)?;
   let distance=if distance.abs()>=0.01{distance}else if distance>=0.0{0.01}else{-0.01};
   for axis in 0..3{camera.eye[axis]+=delta[axis]/distance;}
  }
  camera.fov=lerp(45.0,camera.fov,camera.fov_rate,1.0);
  camera.roll=lerp_angle(0,camera.roll,0.5,10);
  camera.at_lerp=clamp_lerp(camera.at_lerp,if off_ground{0.3}else{0.5});Ok(())
 }
}

/// Original Camera_Battle1 read/write state. No target pointer survives a call.
#[derive(Clone,Copy)]
#[repr(C)]
pub struct Battle{
 pub target:Option<crate::oracle::dyna_owners::ActorOwner>,pub anim_timer:i16,pub charge_timer:i16,
 pub initial_radius:f32,pub initial_yaw:i16,pub initial_pitch:i16,pub y_position_offset:f32,
 pub pitch_scale:f32,pub roll:f32,
}
#[derive(Clone,Copy)]
pub enum BattleOutput{
 Reload,
 Frame{eye:Option<EyeRequest>,distance_ratio:f32,fov:f32,speed_ratio:f32},
}
impl Battle{
 pub const fn new()->Self{Self{target:None,anim_timer:0,charge_timer:40,initial_radius:0.0,initial_yaw:0,
  initial_pitch:0,y_position_offset:0.0,pitch_scale:0.1,roll:0.0}}
 /// Original Normal0 BATT1 values, including charge recovery and target-swap
 /// reload. Spin action itself is not invented by implementing its camera arm.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn begin(&mut self,camera:&mut Camera,player:PlayerFrame,
  target:Option<(crate::oracle::dyna_owners::ActorOwner,[f32;3])>,previous_player_y:f32,
  speed_ratio:f32,charging:bool,active:bool,reload:bool,skybox_disabled:bool)->Result<BattleOutput,ModeError>{
  if reload{self.charge_timer=40;self.pitch_scale=0.1;}
  let mut distance=180.0;let mut pitch_initial=0.0;let mut pitch_final=10.0;let mut fov=50.0;
  if charging{
   self.pitch_scale=lerp(0.1*(1.0-0.5),self.pitch_scale,0.5,0.1);
   camera.xz_rate=lerp(0.2,camera.xz_rate,0.5,0.1);camera.y_rate=lerp(0.2,camera.y_rate,0.5,0.1);
   if self.charge_timer> -20{self.charge_timer-=1;}else{distance=250.0;pitch_initial=50.0;pitch_final=40.0;fov=60.0;}
  }else if self.charge_timer<0{
   distance=250.0;pitch_initial=50.0;pitch_final=40.0;fov=60.0;self.charge_timer+=1;
  }else{
   self.charge_timer=40;self.pitch_scale=lerp(0.1,self.pitch_scale,0.5,0.1);
   camera.xz_rate=lerp(0.6,camera.xz_rate,0.5*speed_ratio,0.1);
   camera.y_rate=lerp(0.6,camera.y_rate,0.2*speed_ratio,0.1);
  }
  camera.fov_rate=lerp(0.05,camera.fov_rate,speed_ratio*0.05,0.1);
  let eye_geo=math::between(camera.at,camera.eye).ok_or(ModeError::InvalidNumericState)?;
  let next_geo=math::between(camera.at,camera.eye_next).ok_or(ModeError::InvalidNumericState)?;
  let Some((key,target_position))=target else{self.target=None;return Err(ModeError::InvalidTarget);};
  if reload{
   self.roll=0.0;self.target=Some(key);self.anim_timer=5;
   self.initial_yaw=eye_geo.yaw;self.initial_pitch=eye_geo.pitch;
   self.initial_radius=eye_geo.r;self.y_position_offset=previous_player_y;
  }
  if active{camera.input_pitch=eye_geo.pitch.wrapping_neg();camera.input_yaw=eye_geo.yaw.wrapping_sub(0x7fff);}
  let off_ground=!(player.ground_y==player.position[1]||player.gravity> -0.1||player.climbing_or_hanging);
  if !off_ground{self.y_position_offset=player.position[1];}
  if self.anim_timer==0{camera.at_lerp=clamp_lerp(camera.at_lerp,if off_ground{0.25}else{0.8});}
  if self.target!=Some(key){return Ok(BattleOutput::Reload);}
  let normal=1.0-0.1-(-0.1*(68.0/player.height));
  let y_offset= -0.2*player.height*normal;let y_air= -0.4*player.height*normal;
  let initial_target=camera.calc_at_lock_on(player,next_geo,target_position,if off_ground{y_air}else{y_offset},
   distance,&mut self.y_position_offset,SLOPE|2|if off_ground{OFF_GROUND}else{0},true).ok_or(ModeError::InvalidNumericState)?;
  let head=[player.position[0],player.position[1]+player.height+y_offset,player.position[2]];
  let mut player_target=math::between(head,target_position).ok_or(ModeError::InvalidNumericState)?;
  let ratio=if player_target.r>distance{1.0}else{player_target.r/distance};
  let mut at_target=math::between(camera.at,target_position).ok_or(ModeError::InvalidNumericState)?;
  at_target.r=distance-(if at_target.r<=distance{at_target.r}else{distance})*0.5;
  let swing=10.0+((80.0-10.0)*(1.1-ratio));let outer=swing+10.0;
  camera.distance=lerp(distance,camera.distance,0.06,2.0);
  let mut desired=Geo{r:camera.distance,yaw:next_geo.yaw,pitch:next_geo.pitch};
  let mut delta=at_target.yaw.wrapping_sub(next_geo.yaw.wrapping_sub(0x7fff));let mut skip=false;
  if self.anim_timer!=0{
   if self.anim_timer>=1{
    let timer=self.anim_timer-1;
    player_target=math::between(camera.at,camera.eye).ok_or(ModeError::InvalidNumericState)?;
    player_target.yaw=initial_target.yaw.wrapping_sub(0x7fff);
    let radius_step=(self.initial_radius-player_target.r)*0.25;
    let yaw_step=(f32::from(self.initial_yaw.wrapping_sub(player_target.yaw))*0.25) as i16;
    let pitch_step=(f32::from(self.initial_pitch.wrapping_sub(player_target.pitch))*0.25) as i16;
    desired.r=lerp(player_target.r+radius_step*f32::from(timer),eye_geo.r,0.5,1.0);
    desired.yaw=lerp_angle(player_target.yaw.wrapping_add(yaw_step.wrapping_mul(timer)),eye_geo.yaw,0.5,10);
    desired.pitch=lerp_angle(player_target.pitch.wrapping_add(pitch_step.wrapping_mul(timer)),eye_geo.pitch,0.5,10);
   }else{skip=true;}self.anim_timer=self.anim_timer.wrapping_sub(1);
  }else if i32::from(delta).abs()>i32::from(math::camera_angle(swing)){
   let angle=math::degrees(delta);let limit=swing+(outer-swing)*(clamp_signed(at_target.r,desired.r)/desired.r);
   let coefficient=(limit*limit-2.0)/(limit-360.0);let denominator=coefficient*angle+(2.0-360.0*coefficient);
   let correction=math::camera_angle(angle*angle/denominator);
   delta=if delta>=0{correction}else{correction.wrapping_neg()};
   desired.yaw=next_geo.yaw.wrapping_sub(0x7fff).wrapping_add(delta).wrapping_sub(0x7fff);
  }else{
   let scale=(1.0-speed_ratio)*0.05;
   let limit=if delta>=0{math::camera_angle(swing)}else{math::camera_angle(swing).wrapping_neg()};
   desired.yaw=next_geo.yaw.wrapping_sub(((f32::from(limit.wrapping_sub(delta))*scale) as i32) as i16);
  }
  let eye=if skip{None}else{
   let angle=pitch_initial+(pitch_final-pitch_initial)*ratio;
   let mut pitch=math::camera_angle(angle).wrapping_sub(((f32::from(player_target.pitch)*(0.5+ratio*0.5)) as i32) as i16);
   pitch=pitch.wrapping_add(((f32::from(at_target.pitch)*0.25) as i32) as i16).clamp(-0x2aa8,0x2aa8);
   desired.pitch=lerp_angle(pitch,next_geo.pitch,self.pitch_scale,10);
   camera.eye_next=math::add_geo(camera.at,desired);
   Some(EyeRequest::prepare(camera.at,camera.eye_next,active,
    if skybox_disabled{CollisionKind::Alternate}else{CollisionKind::BgCheckInfo})?)
  };
  Ok(BattleOutput::Frame{eye,distance_ratio:ratio,fov,speed_ratio})
 }
 /// Supply the real collision result selected in EyeRequest; Battle1 has no
 /// KeepOn1 extra one-unit eye translation. Original roll/FOV always follow.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn finish(&mut self,camera:&mut Camera,output:BattleOutput,resolved:Option<[f32;3]>,
  melee_weapon_state_nonzero:bool,health:u16)->Result<(),ModeError>{
  let BattleOutput::Frame{eye,distance_ratio:ratio,fov,speed_ratio}=output else{return Ok(());};
  if let Some(request)=eye{camera.eye=if request.active{resolved.ok_or(ModeError::InvalidNumericState)?}else{request.desired};}
  self.roll+=((-6.0*speed_ratio*(1.0-ratio))-self.roll)*0.08;
  camera.roll=math::camera_angle(self.roll);
  let factor=if melee_weapon_state_nonzero||health<=0x10{0.8}else{1.0};
  camera.fov=lerp(factor*(fov-(fov*0.05)*ratio),camera.fov,camera.fov_rate,1.0);Ok(())
 }
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn lerp_vector(target:[f32;3],current:&mut[f32;3],y_scale:f32,xz_scale:f32,minimum:f32){
 current[0]=lerp(target[0],current[0],xz_scale,minimum);
 current[1]=lerp(target[1],current[1],y_scale,minimum);
 current[2]=lerp(target[2],current[2],xz_scale,minimum);
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn clamp_signed(value:f32,maximum:f32)->f32{
 if value.abs()<=maximum{value}else if value>=0.0{maximum}else{-maximum}
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn cos(angle:i16)->f32{crate::oracle::karebaba::native::sin(angle.wrapping_add(0x4000))}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn slope_adjustment(normal:[f32;3],player_yaw:i16,eye_yaw:i16)->Option<f32>{
 let geo=math::between([0.0;3],normal)?;
 let intermediate=cos(geo.pitch)*cos(player_yaw.wrapping_sub(geo.yaw));
 Some((intermediate.abs()*25.0)*cos(player_yaw.wrapping_sub(eye_yaw)))
}
impl Camera{
 /// Original Camera_CalcAtForLockOn. Returns the unmodified head→target geo
 /// needed by KeepOn1/Battle1; no actor pointer or target view is retained.
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
 pub fn calc_at_lock_on(&mut self,player:PlayerFrame,eye_at:Geo,target:[f32;3],
  y_offset:f32,distance:f32,y_position_offset:&mut f32,flags:u16,
  slope_adjustment_enabled:bool)->Option<Geo>{
  // Candidate/camera inputs are copied from validated native state. Reject
  // invalid numerical loans before mutating the retained camera transaction.
  if player.height<=0.0||distance<=0.0
   || ![player.height,player.ground_y,player.gravity,y_offset,distance,*y_position_offset,
        self.xz_rate,self.y_rate,self.fov,self.at_lerp].iter().all(|v|v.is_finite())
   || !player.position.iter().chain(player.floor_normal.iter()).chain(target.iter())
        .chain(self.eye.iter()).chain(self.at.iter()).chain(self.player_to_at.iter()).all(|v|v.is_finite()) {return None;}
  let mut desired=[0.0,player.height+y_offset,0.0];
  if slope_adjustment_enabled&&flags&SLOPE!=0{
   desired[1]-=slope_adjustment(player.floor_normal,player.shape_yaw,eye_at.yaw)?;
  }
  let head=[player.position[0],player.position[1]+player.height,player.position[2]];
  let original_geo=math::between(head,target)?;let mut geo=original_geo;
  if distance<geo.r{geo.r*=0.15;}
  else{
   let height_ratio=clamp_signed((player.position[1]-player.ground_y)/player.height,1.0);
   geo.r=(geo.r*0.75)-((geo.r*(0.75-0.15))*(geo.r/distance));
   geo.r-=(geo.r*height_ratio)*height_ratio;
  }
  if flags&OFF_GROUND!=0{geo.r*=0.2;self.xz_rate=0.01;self.y_rate=0.01;}
  let look_offset=math::add_geo([0.0;3],geo);
  for axis in 0..3{desired[axis]+=look_offset[axis];}
  if player.ground_y==player.position[1]||player.gravity> -0.1||player.climbing_or_hanging{
   *y_position_offset=lerp(player.position[1],*y_position_offset,0.4,0.1);
   desired[1]-=player.position[1]-*y_position_offset;
   lerp_vector(desired,&mut self.player_to_at,self.y_rate,self.xz_rate,0.1);
  }else{
   let mut delta=player.position[1]-*y_position_offset;
   let dx=self.at[0]-self.eye[0];let dz=self.at[2]-self.eye[2];
   let xz=math::sqrt_nonnegative(dx*dx+dz*dz)?;
   if flags&OFF_GROUND==0{
    // The original unused FAtan2F result has no state side effect.
    let limit=math::tanf((self.fov*0.4)*(math::PI/180.0))*xz;
    if limit<delta{*y_position_offset+=delta-limit;delta=limit;}
    else if delta< -limit{*y_position_offset+=delta+limit;delta= -limit;}
    desired[1]-=delta;
   }else{
    let angle=math::atan2(delta,xz);
    let high=20.0*(math::PI/180.0);let low= -10.0*(math::PI/180.0);
    let factor=if angle>high{1.0-math::sinf(angle-high)}else if angle<low{1.0-math::sinf(low-angle)}else{1.0};
    desired[1]-=delta*factor;
   }
   lerp_vector(desired,&mut self.player_to_at,0.5,0.5,0.1);
   self.y_rate=0.5;self.xz_rate=0.5;
  }
  let target_at=[player.position[0]+self.player_to_at[0],player.position[1]+self.player_to_at[1],player.position[2]+self.player_to_at[2]];
  lerp_vector(target_at,&mut self.at,self.at_lerp,self.at_lerp,0.2);
  Some(original_geo)
 }
}
