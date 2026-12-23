//! Original Demo_Tre_Lgt00AA child, not a generic glow. Only copied state is
//! retained; OBJECT_BOX curve/geometry/slots are scoped draw loans.
//! Sources: z_demo_tre_lgt.c and z_fcurve_data_skelanime.c.
#[derive(Clone,Copy,Default)]
pub struct Events { pub flash_sound:bool, pub finished:bool }
#[derive(Clone,Copy)]
pub struct Light {
    pub frame_q12:i32,
    pub alpha_main:u8,
    pub alpha_secondary:u8,
    spawned:bool,
    animating:bool,
    flash_played:bool,
}
impl Light {
    #[inline(always)]
    pub const fn empty()->Self {
        Self{frame_q12:0,alpha_main:255,alpha_secondary:255,
            spawned:false,animating:false,flash_played:false}
    }
    /// Called only on an accepted long, non-small chest opening. A failed
    /// child allocation must not invent another actor or replay the fanfare.
    #[inline(always)]
    pub fn spawn(&mut self){*self=Self{spawned:true,..Self::empty()};}
    #[inline(always)]
    pub fn visible(&self)->bool{self.spawned&&self.animating}
    #[inline(always)]
    pub fn alive(&self)->bool{self.spawned}
    /// ITEMACTION precedes CHEST. Sample the parent's preceding actual actor
    /// clock, not Link's2.25 clock or a later draw frame. WAIT performs the
    /// setup's first SkelCurve_Update but not ANIMATE's flash/alpha callback.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treasure_light.text")]
    pub fn update(&mut self,parent_frame_q12:i32,parent_speed_q12:i32)->Events {
        if !self.spawned{return Events::default();}
        if !self.animating {
            if parent_speed_q12>0 && parent_frame_q12-parent_speed_q12<10*4096
                && parent_frame_q12>=10*4096 {
                self.animating=true;
                self.frame_q12=parent_frame_q12+6144;
            }
            return Events::default();
        }
        // frame = frame_q12 / 4096. The alphas are linear ramps, 255 * (end - frame) / length,
        // truncated like the float casts.
        let frame=self.frame_q12;
        self.alpha_main=if frame<136*4096{255}else if frame<=356*4096{
            crate::wdiv::mul_div(255,356*4096-frame,220*4096)as u8
        }else{0};
        self.alpha_secondary=if frame<50*4096{255}else if frame<60*4096{
            crate::wdiv::mul_div(255,60*4096-frame,10*4096)as u8
        }else{0};
        let flash_sound=frame>30*4096&&!self.flash_played;
        self.flash_played|=flash_sound;
        self.frame_q12+=6144;
        let finished=self.frame_q12>356*4096;
        if finished {self.frame_q12=356*4096;self.spawned=false;}
        Events{flash_sound,finished}
    }
    /// Native override retains prior primitive alpha for unlisted limbs.
    /// Call in the original depth-first draw order, with an initial alpha255.
    #[inline(always)]
    pub fn primitive_alpha(&self,limb:usize,previous:u8)->u8{
        match limb{1=>self.alpha_main,4|7|10|13=>self.alpha_secondary,_=>previous}
    }
}
