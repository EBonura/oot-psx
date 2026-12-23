//! Original Bg_Ydan_Sp floor action, z_bg_ydan_sp.c193–360.
//! Prepared math is a copied Engine loan, not a cold function pointer.
//! The caller owns actual ActorOwner/Dyna registration and switch publication.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Action { Idle, Breaking, Broken, Burning, Dead }
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct State {
    pub home:[f32;3], pub position:[f32;3], pub collider_origin:[f32;3], pub amplitude:f32,
    pub timer:i16, pub action:Action, pub destroyed_switch:u8,
    pub burn_switch:u8, pub room:i8, pub update_culling_disabled:bool,
}
#[derive(Clone,Copy)]
pub struct Context {
    pub player_on_top:bool, pub fall_distance:f32, pub sqrt_fall_distance:f32,
    pub player_distance_xz:f32, pub player_speed:f32,
    /// Player_IsBurningStickInRange(webY-50,70XZ,50Y), actual weapon tip.
    pub burning_stick_tip:Option<[f32;3]>, pub ac_hit:bool,
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct WaveRequest { pub radians:f32 }
#[derive(Clone,Copy)]
pub struct WaveSample { pub request:WaveRequest, pub sine:f32 }
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Events {
    pub set_destroyed_switch:bool, pub disable_collision:bool, pub kill:bool,
    pub broken_sound:bool, pub correct_chime:bool,
    pub vibration_sound:bool, pub stop_vibration:bool,
    pub burn_particle_burst:bool, pub break_particle_burst:bool,
    pub register_ac:bool,
}
#[derive(Clone,Copy)]
pub struct Prepared { original:State, next:State, pub wave:Option<WaveRequest>, events:Events }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error { Type, Data, Stale, Math }
impl State {
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn new(params:u16,position:[f32;3],room:i8,destroyed:bool)->Result<Self,Error>{
        if params>>12!=0{return Err(Error::Type);}
        if !position.iter().all(|v|v.is_finite()){return Err(Error::Data);}
        Ok(Self{home:position,position,collider_origin:position,amplitude:0.0,timer:0,
            action:if destroyed{Action::Dead}else{Action::Idle},
            destroyed_switch:(params&63)as u8,burn_switch:((params>>6)&63)as u8,
            room,update_culling_disabled:false})
    }
    /// One original BG action. No clocks/collision are published until finish.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn prepare(&self,c:Context)->Result<Prepared,Error>{
        if ![c.fall_distance,c.sqrt_fall_distance,c.player_distance_xz,c.player_speed]
            .iter().all(|v|v.is_finite()){return Err(Error::Data);}
        let mut next=*self; let mut events=Events::default();let mut wave=None;
        match self.action {
            Action::Idle=>{
                if c.burning_stick_tip.is_some()||c.ac_hit {
                    if let Some(tip)=c.burning_stick_tip{
                        // Native floor burn moves only homeX/Z to the weapon tip.
                        next.home[0]=tip[0];next.home[2]=tip[2];
                    }
                    next.timer=30;next.action=Action::Burning;
                    events.correct_chime=true;events.set_destroyed_switch=true;
                }else if c.player_on_top&&c.fall_distance>750.0&&c.player_distance_xz<80.0 {
                    next.amplitude=200.0;next.room=-1;next.update_culling_disabled=true;
                    next.timer=40;next.action=Action::Breaking;events.broken_sound=true;
                }else{
                    if c.player_on_top {
                        let amplitude=c.sqrt_fall_distance+c.sqrt_fall_distance;
                        if next.amplitude<amplitude&&amplitude>2.0{
                            next.amplitude=amplitude;next.timer=14;
                        }
                        if c.player_speed!=0.0 {
                            if next.amplitude<0.1{next.timer=14;}
                            next.amplitude=next.amplitude.max(2.0);
                        }
                    }
                    if next.timer!=0{next.timer-=1;}
                    if next.timer==0{next.timer=14;}
                    wave=Some(WaveRequest{radians:f32::from(next.timer)*(core::f32::consts::PI/7.0)});
                    events.register_ac=true;
                }
            }
            Action::Breaking=>{
                if next.timer!=0{next.timer-=1;}
                wave=Some(WaveRequest{radians:f32::from(next.timer)*(core::f32::consts::PI/20.0)});
            }
            Action::Broken|Action::Burning=>{
                if next.timer!=0{next.timer-=1;}
                if next.timer==0{next.action=Action::Dead;events.kill=true;}
                else if self.action==Action::Burning&&next.timer%3==0{events.burn_particle_burst=true;}
            }
            Action::Dead=>{}
        }
        Ok(Prepared{original:*self,next,wave,events})
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn finish(&mut self,prepared:Prepared,sample:Option<WaveSample>)->Result<Events,Error>{
        if *self!=prepared.original{return Err(Error::Stale);}
        let mut next=prepared.next;let mut events=prepared.events;
        match(prepared.wave,sample){
            (Some(request),Some(sample)) if request.radians.to_bits()==sample.request.radians.to_bits()
                && sample.sine.is_finite()=>{
                next.position[1]=sample.sine*next.amplitude+next.home[1];
                if prepared.original.action==Action::Breaking {
                    if next.home[1]-next.position[1]>190.0 {
                        events.disable_collision=true;next.timer=40;events.correct_chime=true;
                        events.set_destroyed_switch=true;events.break_particle_burst=true;
                        next.action=Action::Broken;
                    }
                }else{
                    next.amplitude=if next.amplitude>0.8{next.amplitude-0.8}else{0.0};
                    if next.timer==13 {
                        events.vibration_sound=next.amplitude>3.0;
                        events.stop_vibration=!events.vibration_sound;
                    }
                }
            }
            (None,None)=>{},_=>return Err(Error::Math),
        }
        *self=next;Ok(events)
    }
    /// Original Init collider remains at authored positions throughout wobble.
    /// It is not a replacement for the deforming solid Dyna floor.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn ac_triangles(&self)->[[[f32;3];3];2]{
        let p=self.collider_origin;
        let a=[p[0]+75.0,p[1]-8.0,p[2]+75.0];
        let b=[p[0]-75.0,p[1]-8.0,p[2]+75.0];
        let c=[p[0]-75.0,p[1]-8.0,p[2]-75.0];
        let d=[a[0],a[1],c[2]];
        [[a,b,c],[a,c,d]]
    }
    pub const AC_DAMAGE_MASK:u32=0x0002_0800;
    /// Source-order Draw matrix operations; no geometry/material substitution.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn draw_plan(&self)->DrawPlan{
        let broken=self.action==Action::Broken;
        DrawPlan{
            floor:(!broken||self.timer==40)&&self.action!=Action::Dead,
            translate_y:(self.home[1]-self.position[1])*10.0,
            scale_y:self.floor_scale_y(),
            broken_fragments:if broken{8}else{0},
        }
    }
    /// Original eight vertices cancel world Y motion at the fixed outer rim.
    /// Apply to owned mutable source COL before the shared Engine transform.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn rim_y(&self)->i16{((self.home[1]-self.position[1])*10.0)as i16}
    pub const RIM_VERTICES:[usize;8]=[14,12,10,9,6,5,1,0];
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn floor_scale_y(&self)->f32{((self.home[1]-self.position[1])+10.0)*0.1}
}
/// Apply after the original actor position/shape-yaw/.1 base matrix.
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct DrawPlan{pub floor:bool,pub translate_y:f32,pub scale_y:f32,pub broken_fragments:u8}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct FragmentPlan{pub rotation:[i16;3],pub translation:[f32;3],pub scale:[f32;3]}
impl DrawPlan{
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_web.text")]
    pub fn fragment(self,index:u8)->Option<FragmentPlan>{
        if index>=self.broken_fragments{return None;}
        Some(FragmentPlan{rotation:[-0x5a0,(u16::from(index)*0x2000)as i16,0],
            translation:[0.0,700.0,-900.0],scale:[3.5,5.0,1.0]})
    }
}
#[cfg(test)]mod tests{
 use super::*;
 fn context()->Context{Context{player_on_top:false,fall_distance:0.0,sqrt_fall_distance:0.0,
 player_distance_xz:0.0,player_speed:0.0,burning_stick_tip:None,ac_hit:false}}
 #[test]fn original_room0_params_and_strict_break_bounds(){
  let mut s=State::new(0x0fc5,[0.0;3],0,false).unwrap();assert_eq!(s.destroyed_switch,5);assert_eq!(s.burn_switch,63);
  let mut c=context();c.player_on_top=true;c.fall_distance=750.0;c.sqrt_fall_distance=27.0;
  let p=s.prepare(c).unwrap();assert_eq!(p.next.action,Action::Idle);
  c.fall_distance=751.0;c.player_distance_xz=80.0;assert_eq!(s.prepare(c).unwrap().next.action,Action::Idle);
  c.player_distance_xz=79.0;let p=s.prepare(c).unwrap();assert!(p.wave.is_none());
  let e=s.finish(p,None).unwrap();assert!(e.broken_sound&&!e.disable_collision);assert_eq!(s.room,-1);
 }
 #[test]fn collision_disable_switch_then_original_forty_tick_lifetime(){
  let mut s=State::new(0x0fc5,[0.0;3],0,false).unwrap();s.action=Action::Breaking;s.timer=31;s.amplitude=200.0;
  let p=s.prepare(context()).unwrap();let w=p.wave.unwrap();let e=s.finish(p,Some(WaveSample{request:w,sine:-1.0})).unwrap();
  assert!(e.disable_collision&&e.set_destroyed_switch);assert_eq!(s.rim_y(),2000);assert_eq!(s.action,Action::Broken);
  for _ in 0..39{let p=s.prepare(context()).unwrap();assert!(!s.finish(p,None).unwrap().kill);}
  let p=s.prepare(context()).unwrap();assert!(s.finish(p,None).unwrap().kill);
 }
 #[test]fn burn_uses_weapon_tip_and_keeps_collision_until_destroy(){
  let mut s=State::new(0x0fc5,[0.0;3],0,false).unwrap();let mut c=context();c.burning_stick_tip=Some([12.0,99.0,34.0]);
  let p=s.prepare(c).unwrap();let e=s.finish(p,None).unwrap();assert!(e.set_destroyed_switch&&!e.disable_collision);
  assert_eq!(s.home,[12.0,0.0,34.0]);assert_eq!(s.timer,30);
  for _ in 0..29{let p=s.prepare(context()).unwrap();assert!(!s.finish(p,None).unwrap().kill);}
  let p=s.prepare(context()).unwrap();assert!(s.finish(p,None).unwrap().kill);
 }
}
