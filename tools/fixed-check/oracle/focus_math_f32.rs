//! Original N64 camera scalar/geometry operations, not host libm substitutes.
//! math64.c Math_FAtanContFracF/FAtan2F; libultra gu/{sin,cos}f.c;
//! z_olib.c OLib_Vec3fToVecSph/VecGeoToVec3f; z_math.h camera conversions.
//! Double polynomial intermediates are intentional. Attribute emitted soft-
//! double helpers and the shared 2048B Math_SinS table in the same-ELF audit.
pub const PI:f32=3.14159265358979323846f32;
#[derive(Clone,Copy,Default)]
pub struct Geo{pub r:f32,pub pitch:i16,pub yaw:i16}

/// Correctly rounded positive IEEE-f32 sqrt, including subnormal inputs.
/// N64 geometry uses sqrt.s; PSX has no FPU. Integer remainder rounding avoids
/// silently replacing that operation with a finite Newton approximation.
// Shared by the Player attention pass and camera. Keep one resident kernel;
// neither admitted owner may call directly into the other.
#[inline(never)]
pub fn sqrt_nonnegative(value:f32)->Option<f32>{
 let bits=value.to_bits();if bits&0x7fff_ffff==0{return Some(value);}
 if bits&0x8000_0000!=0{return None;}
 let exponent=(bits>>23)&255;let fraction=bits&0x7f_ffff;
 if exponent==255{return if fraction==0{Some(value)}else{None};}
 let mut significand=if exponent==0{fraction}else{fraction|0x80_0000};
 let mut power=if exponent==0{-126}else{exponent as i32-127};
 while significand<0x80_0000{significand<<=1;power-=1;}
 if power&1!=0{significand<<=1;power-=1;}
 let original=u64::from(significand)<<23;
 let mut remainder=original;let mut root=0u64;let mut bit=1u64<<46;
 while bit>remainder{bit>>=2;}
 while bit!=0{
  if remainder>=root+bit{remainder-=root+bit;root=(root>>1)+bit;}else{root>>=1;}
  bit>>=2;
 }
 // n is integral: sqrt(n)-floor(sqrt(n)) > .5 iff remainder > root.
 if original-root*root>root{root+=1;}
 let mut output_power=power/2+127;
 if root==0x100_0000{root>>=1;output_power+=1;}
 Some(f32::from_bits(((output_power as u32)<<23)|((root as u32)&0x7f_ffff)))
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
fn atan_fraction(mut x:f32)->f32{
 let sector=if x>1.0{x=1.0/x;1}else if x< -1.0{x=1.0/x;-1}else{0};
 let square=x*x;let mut conv=0.0;let mut z=24.0;
 for _ in 0..24{conv=(z*z)*square/(2.0*z+1.0+conv);z-=1.0;}
 if sector>0{PI/2.0-x/(1.0+conv)}else if sector<0{-PI/2.0-x/(1.0+conv)}else{x/(1.0+conv)}
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn atan2(y:f32,x:f32)->f32{
 if y==0.0&&x==0.0{return 0.0;}
 if x==0.0{if y<0.0{-PI/2.0}else{PI/2.0}}
 else if x<0.0{if y<0.0{-(PI-atan_fraction((y/x).abs()))}else{PI-atan_fraction((y/x).abs())}}
 else{atan_fraction(y/x)}
}
#[inline(always)]
fn polynomial(dx:f64)->f64{
 let square=dx*dx;
 let poly=((f64::from_bits(0x3ec5dbdf0e314bfe)*square+f64::from_bits(0xbf29f6ffeea56814))*square
  +f64::from_bits(0x3f8110ed3804c2a0))*square+f64::from_bits(0xbfc55554bc83656d);
 dx+(dx*square)*poly
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn sinf(angle:f32)->f32{
 let exponent=(angle.to_bits()>>22)&0x1ff;
 if exponent<0xff{if exponent<0xe6{return angle;}return polynomial(f64::from(angle)) as f32;}
 if exponent<0x136{
  let mut dx=f64::from(angle);let scaled=dx*f64::from_bits(0x3fd45f306dc9c883);
  let n=(if scaled>=0.0{scaled+0.5}else{scaled-0.5}) as i32;let dn=f64::from(n);
  dx-=dn*f64::from_bits(0x400921fb50000000);dx-=dn*f64::from_bits(0x3e6110b4611a6263);
  let result=polynomial(dx) as f32;return if n&1==0{result}else{-result};
 }
 if angle.is_nan(){f32::from_bits(0x7f810000)}else{0.0}
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn cosf(angle:f32)->f32{
 let exponent=(angle.to_bits()>>22)&0x1ff;
 if exponent<0x136{
  let mut dx=f64::from(if angle>0.0{angle}else{-angle});
  let scaled=dx*f64::from_bits(0x3fd45f306dc9c883)+0.5;
  let n=(if scaled>=0.0{scaled+0.5}else{scaled-0.5}) as i32;let dn=f64::from(n)-0.5;
  dx-=dn*f64::from_bits(0x400921fb50000000);dx-=dn*f64::from_bits(0x3e6110b4611a6263);
  let result=polynomial(dx) as f32;return if n&1==0{result}else{-result};
 }
 if angle.is_nan(){f32::from_bits(0x7f810000)}else{0.0}
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn tanf(angle:f32)->f32{sinf(angle)/cosf(angle)}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn camera_angle(degrees:f32)->i16{((degrees*182.04167+0.5) as i32) as i16}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn degrees(angle:i16)->f32{f32::from(angle)*(360.0001525/65535.0)}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn between(a:[f32;3],b:[f32;3])->Option<Geo>{
 let d=[b[0]-a[0],b[1]-a[1],b[2]-a[2]];let xz_square=d[0]*d[0]+d[2]*d[2];
 let xz=sqrt_nonnegative(xz_square)?;
 let sph_pitch=if xz==0.0&&d[1]==0.0{0}else{camera_angle(atan2(xz,d[1])*(180.0/PI))};
 Some(Geo{r:sqrt_nonnegative(d[1]*d[1]+xz_square)?,pitch:0x3fffi16.wrapping_sub(sph_pitch),
  yaw:if d[0]==0.0&&d[2]==0.0{0}else{camera_angle(atan2(d[0],d[2])*(180.0/PI))}})
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
pub fn add_geo(origin:[f32;3],geo:Geo)->[f32;3]{
 let sph_pitch=0x3fffi16.wrapping_sub(geo.pitch);
 let sin_pitch=crate::oracle::karebaba::native::sin(sph_pitch);
 let cos_pitch=crate::oracle::karebaba::native::sin(sph_pitch.wrapping_add(0x4000));
 let sin_yaw=crate::oracle::karebaba::native::sin(geo.yaw);
 let cos_yaw=crate::oracle::karebaba::native::sin(geo.yaw.wrapping_add(0x4000));
 [origin[0]+geo.r*sin_pitch*sin_yaw,origin[1]+geo.r*cos_pitch,origin[2]+geo.r*sin_pitch*cos_yaw]
}


