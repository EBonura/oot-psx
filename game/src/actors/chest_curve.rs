//! Borrowed original Demo_Tre_Lgt child curve data (OCVL2). Retain this view only
//! with the OBJECT_BOX resource loan; sampling returns copied nine-component
//! native scale/rotation/translation joint values, never a curve/code pointer.
use psx_math::Wide;
#[derive(Clone, Copy)]
pub struct Curve<'a> { bytes: &'a [u8], limbs: usize }
#[inline(always)]
fn word(b:&[u8],at:usize)->Option<u16>{psx_math::le::get_u16_inline(b,at)}
#[inline(always)]
fn long(b:&[u8],at:usize)->Option<u32>{psx_math::le::get_u32_inline(b,at)}
/// One keyframe: flags, time in frames, incoming and outgoing tangents, and the value in Q16.
#[derive(Clone,Copy)]
struct Knot{flags:u16,time:i32,tangent_in:i32,tangent_out:i32,value:i32}
#[inline(always)]
fn knot(b:&[u8],at:usize)->Option<Knot>{
    let value=crate::nf::q16_from_f32_bits(long(b,at+8)?)?;
    Some(Knot{flags:word(b,at)?,time:word(b,at+2)? as i16 as i32,tangent_in:word(b,at+4)? as i16 as i32,
          tangent_out:word(b,at+6)? as i16 as i32,value})
}
impl<'a> Curve<'a>{
    #[inline(always)]
    pub fn new(bytes:&'a[u8])->Option<Self>{
        if bytes.get(..4)?!=b"OCVL"||word(bytes,4)?!=2||word(bytes,8)?!=356
            ||word(bytes,10)?!=0||long(bytes,12)?!=0{return None}
        let limbs=word(bytes,6)? as usize;if limbs==0||limbs>32{return None}
        let data=16+limbs*12+limbs*9*8;bytes.get(..data)?;
        for i in 0..limbs{
            let child=*bytes.get(16+i*12)?;let sibling=*bytes.get(17+i*12)?;
            if (child!=255&&child as usize>=limbs)||(sibling!=255&&sibling as usize>=limbs){return None}
        }
        for i in 0..limbs*9{
            let d=16+limbs*12+i*8;let n=word(bytes,d)? as usize;
            if word(bytes,d+2)?!=0{return None}
            let at=long(bytes,d+4)? as usize;if at<data||at%4!=0{return None}
            if n==0{word(bytes,at)?;}
            let mut last=i32::MIN;
            for k in 0..n{
                let time=knot(bytes,at+k*12)?.time;
                if time<=last{return None}
                last=time;
            }
        }
        let curve=Self{bytes,limbs};
        let mut order=[0;32];curve.draw_order(&mut order)?;
        Some(curve)
    }
    #[inline(always)]
    pub fn limbs(&self)->usize{self.limbs}
    #[inline(always)]
    pub fn links(&self,limb:usize)->Option<(u8,u8)>{
        if limb>=self.limbs{return None;}
        Some((self.bytes[16+limb*12],self.bytes[17+limb*12]))
    }
    /// Original SkelCurve_DrawLimb visits self, child subtree, then sibling.
    /// This order also owns primitive-alpha inheritance between actual limbs.
    /// Validate a complete bounded tree before publishing any geometry view.
    #[inline(always)]
    pub fn draw_order(&self,out:&mut[u8;32])->Option<usize>{
        let mut stack=[0u8;32];let mut pending=1;let mut count=0;
        let mut seen=0u32;
        while pending!=0 {
            pending-=1;let limb=stack[pending]as usize;
            if limb>=self.limbs||seen&(1u32<<limb)!=0{return None;}
            seen|=1u32<<limb;
            *out.get_mut(count)?=limb as u8;count+=1;
            let child=self.bytes[16+limb*12];let sibling=self.bytes[17+limb*12];
            for next in [sibling,child] {
                if next!=255 {*stack.get_mut(pending)?=next;pending+=1;}
            }
        }
        (count==self.limbs).then_some(count)
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treasure_light.text")]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn joint(&self,limb:usize,frame_q12:i32)->Option<[i16;9]>{
        if limb>=self.limbs||!(0..=356*4096).contains(&frame_q12){return None}
        let mut out=[0;9];
        for (component,target) in out.iter_mut().enumerate(){
            let d=16+self.limbs*12+(limb*9+component)*8;
            let n=word(self.bytes,d)? as usize;let at=long(self.bytes,d+4)? as usize;
            if n==0{*target=word(self.bytes,at)? as i16;continue}
            let raw=self.interpolate(at,n,frame_q12)?;
            // raw is Q16: scale * 1024, degrees * (32768 / 180) or length * 100, truncated like the casts.
            let scaled=match component/3{0=>raw/64,1=>raw/360,_=>crate::wdiv::mul_div(raw,100,65536)};
            *target=scaled as i16;
        }
        Some(out)
    }
    /// The Hermite (or linear, or held) value of a knot run at `frame` (Q12 frames), Q16.
    #[inline(always)]
    fn interpolate(&self,at:usize,n:usize,frame:i32)->Option<i32>{
        let first=knot(self.bytes,at)?;let last=knot(self.bytes,at+(n.checked_sub(1)?)*12)?;
        if frame<=first.time*4096{return Some(first.value)}if frame>=last.time*4096{return Some(last.value)}
        for i in 0..n-1{
            let a=knot(self.bytes,at+i*12)?;let z=knot(self.bytes,at+(i+1)*12)?;
            if frame<z.time*4096{
                if a.flags&1!=0{return Some(a.value)}
                let span=z.time-a.time;
                // t in Q16
                let t=crate::wdiv::mul_div(frame-a.time*4096,65536,span*4096);
                let q16=|x:Wide|->i32{x.plus(32768).shr_i32(16)};
                if a.flags&2!=0{return Some(a.value+q16(Wide::mul(t,z.value-a.value)))}
                let t2=q16(Wide::mul(t,t));let t3=q16(Wide::mul(t2,t));
                let h00=2*t3-3*t2+65536;let h01=3*t2-2*t3;
                let h10=t3-2*t2+t;let h11=t3-t2;
                // interval = span / 30 in Q16
                let interval=crate::wdiv::mul_div(span,65536,30);
                let mut value=q16(Wide::mul(h00,a.value));value=value.wrapping_add(q16(Wide::mul(h01,z.value)));
                value=value.wrapping_add(q16(Wide::mul(h10,a.tangent_out).times(interval)));value=value.wrapping_add(q16(Wide::mul(h11,z.tangent_in).times(interval)));
                return Some(value)
            }
        }
        None
    }
}
