//! Borrowed original Demo_Tre_Lgt child curve data (OCVL2). Retain this view only
//! with the OBJECT_BOX resource loan; sampling returns copied nine-component
//! native scale/rotation/translation joint values, never a curve/code pointer.
#[derive(Clone, Copy)]
pub struct Curve<'a> { bytes: &'a [u8], limbs: usize }
#[inline(always)]
fn word(b:&[u8],at:usize)->Option<u16>{Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))}
#[inline(always)]
fn long(b:&[u8],at:usize)->Option<u32>{Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))}
#[inline(always)]
fn knot(b:&[u8],at:usize)->Option<(u16,f32,f32,f32,f32)>{
    let y=f32::from_bits(long(b,at+8)?);if !y.is_finite(){return None}
    Some((word(b,at)?,word(b,at+2)? as i16 as f32,word(b,at+4)? as i16 as f32,
          word(b,at+6)? as i16 as f32,y))
}
impl<'a> Curve<'a>{
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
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
            if n==0{word(bytes,at)?;}else{for k in 0..n{
                let a=knot(bytes,at+k*12)?;
                if k>0&&a.1<=knot(bytes,at+(k-1)*12)?.1{return None}
            }}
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
    pub fn joint(&self,limb:usize,frame_q12:i32)->Option<[i16;9]>{
        if limb>=self.limbs||!(0..=356*4096).contains(&frame_q12){return None}
        let mut out=[0;9];let frame=frame_q12 as f32/4096.0;
        for (component,target) in out.iter_mut().enumerate(){
            let d=16+self.limbs*12+(limb*9+component)*8;
            let n=word(self.bytes,d)? as usize;let at=long(self.bytes,d+4)? as usize;
            if n==0{*target=word(self.bytes,at)? as i16;continue}
            let raw=self.interpolate(at,n,frame)?;
            let scaled=match component/3{0=>raw*1024.0,1=>raw*(32768.0/180.0),_=>raw*100.0};
            if !scaled.is_finite()||scaled<i32::MIN as f32||scaled>i32::MAX as f32{return None}
            *target=scaled as i32 as i16;
        }
        Some(out)
    }
    #[inline(always)]
    fn interpolate(&self,at:usize,n:usize,frame:f32)->Option<f32>{
        let first=knot(self.bytes,at)?;let last=knot(self.bytes,at+(n.checked_sub(1)?)*12)?;
        if frame<=first.1{return Some(first.4)}if frame>=last.1{return Some(last.4)}
        for i in 0..n-1{
            let a=knot(self.bytes,at+i*12)?;let z=knot(self.bytes,at+(i+1)*12)?;
            if frame<z.1{
                if a.0&1!=0{return Some(a.4)}
                let t=(frame-a.1)/(z.1-a.1);
                if a.0&2!=0{return Some(a.4+t*(z.4-a.4))}
                let t2=t*t;let t3=t2*t;let t3x2=t3*2.0;let t2x3=t2*3.0;
                let h00=t3x2-t2x3+1.0;let h01=t2x3-t3x2;
                let h10=t3-t2*2.0+t;let h11=t3-t2;
                let interval=(z.1-a.1)*(1.0/30.0);
                let mut value=h00*a.4;value+=h01*z.4;value+=h10*a.3*interval;value+=h11*z.2*interval;
                return value.is_finite().then_some(value)
            }
        }
        None
    }
}
