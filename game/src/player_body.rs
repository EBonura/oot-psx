//! Player's resident, copied prior-gameplay-draw body cylinder.
//! z_player.c12030..12073, z_player_lib.c1284/1315/1655 and Collider_UpdateCylinder.
use crate::{fixed, nf::{S, W}};

pub const DEAD:u32=1<<7;
pub const SHIELDING:u32=1<<22;
pub const LOCKED_28:u32=1<<28;
pub const LOCKED_29:u32=1<<29;
/// Sliding shutter and the halting cutscene after its bars fall
/// (z_player.c:5413,5930,12073). Keep this bit distinct from talk and
/// GetItem locks whose actor/parent exceptions differ in Actor_UpdateAll.
#[inline]
pub fn door_flags(walking:bool,surprised:bool)->u32 {
    if walking || surprised {LOCKED_29} else {0}
}
#[derive(Clone,Copy,Default)]
pub struct State {pub flags1:u32,pub flags2:u32,pub invincibility:i16}
impl State {
    /// Actor_UpdateAll, z_actor.c:2369..2391,2471..2479. Only for ENEMY
    /// actors with no possible relationship exception (held, talk, parent).
    #[inline]
    pub fn active_enemy<T>(self, enemy: Option<&mut T>) -> Option<&mut T> {
        const TALKING: u32 = 1 << 6;
        enemy.filter(|_| self.flags1 & (TALKING | DEAD | LOCKED_28 | LOCKED_29) == 0)
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cylinder {
    pub pos:[i16;3], pub radius:i16, pub height:i16, pub y_shift:i16,
    pub oc:bool,pub ac:bool,pub at:bool,pub immovable:bool,
}
/// Body parts are world-space origins written by the actual gameplay draw.
/// Zero initialization is original Actor allocation, not an invented standing pose.
#[derive(Clone,Copy)]
pub struct Body {draw_y:[W;3],cylinder:Cylinder}
/// `(value as i32) as i16` on a length.
fn s16(value:W)->i16 {value.s16()}
impl Body {
    // z_player.c sCylinderInit (10463..10482): radius12, height60, yShift0.
    // Registration is performed by the first update, not allocation.
    pub const fn new()->Self {Self {draw_y:[W::ZERO;3],cylinder:Cylinder{
        pos:[0;3],radius:12,height:60,y_shift:0,oc:false,ac:false,at:false,immovable:false,
    }}}
    pub fn record_draw(&mut self,feet_y:[W;2],head_y:W) {self.draw_y=[feet_y[0],feet_y[1],head_y];}
    pub fn draw_head_y(&self)->W {self.draw_y[2]}
    pub fn cylinder(&self)->Cylinder {self.cylinder}
    pub fn publish(&mut self,world_q8:[i32;3],previous_q8:[i32;3],state:State) {
        let world_y=W(world_q8[1]);
        let dy=W(world_q8[1]-previous_q8[1]);
        let mut bottom=(self.draw_y[0]+self.draw_y[1])*S::ratio(1,2)+dy;
        let top=self.draw_y[2]+W::units(10)+dy;
        // Native stores signed16 height BEFORE testing its sign.
        let mut height=s16(top-bottom);
        if height<0 {bottom=top;height=height.wrapping_neg();}
        let y_shift=s16(bottom-world_y);
        if state.flags1&SHIELDING!=0 {height=(i32::from(height)*4/5) as i16;}
        let context_enabled=state.flags2&(1<<14)==0;
        let oc=context_enabled&&state.flags1&(DEAD|(1<<13)|(1<<14)|(1<<23))==0;
        let ac=context_enabled&&state.flags1&(DEAD|(1<<26))==0&&state.invincibility<=0;
        self.cylinder=Cylinder {pos:world_q8.map(|v|(v/256) as i16),radius:12,height,y_shift,
            oc,ac,at:ac&&state.invincibility<0,immovable:state.flags1&(DEAD|LOCKED_28|LOCKED_29)!=0};
    }
}
impl Cylinder {
    /// Obj_Syokudai's sCylInitStand, registered with MASS_IMMOVABLE.
    #[inline(always)]
    pub fn torch_stand_oc(self, center: [i32; 3]) -> [i32; 2] {
        self.immovable_oc(center, 12, 45)
    }

    /// Whether a cylinder at `x`, `z` with a radius of at most 255 may touch this one: a cheap reject for a walk of the whole
    /// actor pool before [`Self::immovable_oc`], which returns no push for any it refuses.
    #[inline(always)]
    pub fn may_touch(&self, x: i16, z: i16) -> bool {
        let reach = i32::from(self.radius) + 255;
        (i32::from(self.pos[0]) - i32::from(x)).abs() <= reach && (i32::from(self.pos[2]) - i32::from(z)).abs() <= reach
    }

    /// Copied registration snapshot against an immovable cylinder. No Player
    /// fixed::hypot/Q8 resolution is the inherited port approximation, not
    /// byte-exact N64 sqrtf. Signed16 centers and tangent inclusion are native.
    /// movement occurs here; caller queues the result for next Actor_UpdatePos.
    #[inline(never)] // resident: with the root out of line the Forest image took its own copy
    pub fn immovable_oc(self,center:[i32;3],radius:i16,height:i16)->[i32;2] {
        if !self.oc||self.immovable {return[0;2];}
        let base=i32::from(self.pos[1])+i32::from(self.y_shift);
        if center[1]+i32::from(height)<base||base+i32::from(self.height)<center[1]{return[0;2];}
        let dx=(i32::from(self.pos[0])-center[0])*256;
        let dz=(i32::from(self.pos[2])-center[2])*256;
        let combined=(i32::from(self.radius)+i32::from(radius))*256;
        if dx.abs()>combined||dz.abs()>combined{return[0;2];}
        let distance=fixed::hypot(dx,dz);
        if distance>combined{return[0;2];}
        let overlap=combined-distance;
        if distance!=0 {[crate::wdiv::mul_div(dx,overlap,distance),
            crate::wdiv::mul_div(dz,overlap,distance)]}
        else if overlap!=0 {[-overlap,0]}else{[-256,0]}
    }
}
#[cfg(test)]mod tests {
 use super::*;
 #[test]fn skulltula_contacts_reject_every_published_enemy_lock(){
  // main maps both talking and waiting for a chest to LOCKED_29.
  for lock in [0, DEAD, LOCKED_28, LOCKED_29, door_flags(true,false), door_flags(false,true)] {
   for extra in [0, SHIELDING, 1<<26, SHIELDING | (1<<26)] {
    for invincibility in [-1,0,10] {
     let mut b=Body::new();
     let state=State{flags1:lock|extra,flags2:0,invincibility};
     b.publish([0;3],[0;3],state);
     let registered=crate::shield_collision::Body::from_cylinder(b.cylinder());
     let update=state.active_enemy(Some(&mut ())).is_some();
     assert_eq!(update, lock==0);
     assert_eq!(registered.oc && !registered.immovable, update);
    }
   }
  }
 }
 #[test]fn native_initial_zero_draw_cast_order_and_shield_height(){
  let mut b=Body::new();assert_eq!(b.cylinder().height,60);assert!(!b.cylinder().oc);
  b.publish([0,178*256,0],[0,178*256,0],State::default());
  assert_eq!((b.cylinder().height,b.cylinder().y_shift),(10,-178));
  b.record_draw([W::ratio(81,4),W::ratio(85,4)],W::ratio(17,2));
  b.publish([0,20*256,0],[0,18*256,0],State{flags1:SHIELDING,..State::default()});
  assert_eq!((b.cylinder().height,b.cylinder().y_shift),(1,0));
  assert!(b.cylinder().oc&&b.cylinder().ac&&!b.cylinder().at);
  // Multiple catch-up updates retain the last actual draw points.
  b.publish([0,22*256,0],[0,20*256,0],State::default());
  assert_eq!((b.cylinder().height,b.cylinder().y_shift),(2,-1));
  b.publish([0,32769*256,0],[0,32769*256,0],State::default());
  assert_eq!(b.cylinder().pos[1],-32767); // native signed16 wrap, not saturation
 }
 #[test]
 fn torch_stand_uses_the_registered_height_sidedness_and_oc_locks() {
  let mut b = Body::new();
  let stand = [0, 100, 0];
  let pos = [0, 100*256, 0];
  assert_eq!(b.cylinder().torch_stand_oc(stand), [0; 2]);
  b.record_draw([W::units(145); 2], W::units(180));
  b.publish(pos, pos, State::default());
  let body = b.cylinder();
  assert_eq!(body.torch_stand_oc(stand), [-24*256, 0]);
  assert_eq!(body.torch_stand_oc([0, 99, 0]), [0; 2]);
  assert_eq!(body.torch_stand_oc([0, 100, -23]), [0, 256]);
  assert_eq!(body.torch_stand_oc([24, 100, 0]), [0; 2]);
  b.publish(pos, pos, State { flags1: LOCKED_29, ..State::default() });
  assert_eq!(b.cylinder().torch_stand_oc(stand), [0; 2]);
  b.publish(pos, pos, State { flags2: 1 << 14, ..State::default() });
  assert_eq!(b.cylinder().torch_stand_oc(stand), [0; 2]);
 }
 #[test]fn native_registration_masks_and_prior_snapshot_oc(){
  let mut b=Body::new();b.record_draw([W::units(100);2],W::units(140));
  b.publish([0,100*256,0],[0,100*256,0],State{invincibility:-1,..State::default()});
  let snapshot=b.cylinder();assert!(snapshot.oc&&snapshot.ac&&snapshot.at);
  assert_eq!(snapshot.immovable_oc([0,100,0],12,44),[-24*256,0]);
  b.publish([100*256;3],[100*256;3],State{flags1:DEAD,..State::default()});
  assert!(!b.cylinder().oc&&!b.cylinder().ac&&!b.cylinder().at);
  assert_eq!(snapshot.pos,[0,100,0]);
  b.publish([0,100*256,0],[0,100*256,0],State{flags1:LOCKED_29,..State::default()});
  assert!(b.cylinder().oc&&b.cylinder().immovable);
  assert_eq!(b.cylinder().immovable_oc([0,100,0],12,44),[0;2]);
  b.publish([0;3],[0;3],State{flags2:1<<14,..State::default()});
  assert!(!b.cylinder().oc&&!b.cylinder().ac&&!b.cylinder().at);
  b.publish([0;3],[0;3],State{flags1:1<<26,..State::default()});
  assert!(b.cylinder().oc&&!b.cylinder().ac);
 }
}
