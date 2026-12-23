//! Borrowed native DynaPoly owner for one bounded moving platform. Scene/pool
//! teardown drops this frame; no callback or asset reference survives admission.
use psx_math::Wide;
use crate::{collision::Col,skeleton};
use psx_gte::math::Mat3I16;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
#[repr(C)]
pub struct Transform{pub pos:[i32;3],pub rot:[i16;3]}
impl Transform{
 #[optimize(size)]
 #[inline(never)] // 2.4 KB at each inlined site
 pub fn rotation(&self)->Mat3I16{
  skeleton::rot_y16(self.rot[1]).mul(&skeleton::rot_x16(self.rot[0])).mul(&skeleton::rot_z16(self.rot[2]))
 }
 /// Obj_Lift's scale remains constant, so the inverse/current scale cancels.
 /// DYNA_TRANSFORM_POS transforms position but does not rotate Link's facing.
 pub fn carry_from(&self,previous:&Self,world:[i32;3])->[i32;3]{
  let before=previous.rotation();let now=self.rotation();let offset=core::array::from_fn::<_,3,_>(|i|world[i]-previous.pos[i]);
  let local=core::array::from_fn::<_,3,_>(|i|crate::wdiv::div_pow2(Wide::mul(before.m[0][i]as i32,offset[0]).mul_add(before.m[1][i]as i32,offset[1]).mul_add(before.m[2][i]as i32,offset[2]),12));
  core::array::from_fn(|i|self.pos[i]+crate::wdiv::div_pow2(local[0].times(now.m[i][0]as i32)+local[1].times(now.m[i][1]as i32)+local[2].times(now.m[i][2]as i32),12).low())
 }
}
pub struct Frame<'a,'b>{pub owner:u32,pub collision:&'a Col<'b>,pub previous:Transform,pub current:Transform}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Contact{pub owner:u32,pub poly:u16}
