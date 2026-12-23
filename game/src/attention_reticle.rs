//! Original z_actor.c Attention_Update/Draw reticle. Numeric camera-owned state;
//! actor identity is copied, and no actor, bank or cold-code loan is retained.
//! Fixed point (see `nf`): screen and world lengths are `W` (Q8), matrix terms `S` (Q12).
//! The f32 version this replaced is the host-test oracle in
//! `tools/fixed-check/oracle/attention_reticle_f32.rs`.
use psx_math::Wide;
use crate::{actor_owner::ActorOwner, nf::{self, S, W}};

/// A point in clip space, `clip` in units like the original, and the clamped view depth `w`
/// (`1 / inverse_w`, at least one unit).
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Projected { pub clip: [W; 3], pub w: W }
impl Projected {
    /// PS1 view rows use downward Y; the original overlay uses upward Y.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    pub fn from_psx(view: [W; 3], plane: u16) -> Self {
        let plane = i32::from(plane);
        Self { clip: [W(crate::wdiv::mul_div(view[0].0, plane, 160)), W(-crate::wdiv::mul_div(view[1].0, plane, 120)),
            W(crate::wdiv::mul_div(view[2].0, 12810, 12790)) - W(5124)],
            w: view[2].max(W::units(1)) }
    }
    #[inline(always)]
    fn inside(self) -> bool {
        // clip[2] > 0 && |clip[0] / w| < 1 && |clip[1] / w| < 1, with w > 0.
        self.clip[2] > W::ZERO && self.clip[0].abs() < self.w && self.clip[1].abs() < self.w
    }
}
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Target {
    pub owner: ActorOwner,
    pub category: u8,
    pub hostile: bool,
    pub world: [W; 3],
    pub focus: [W; 3],
    pub shape_y_offset_scaled: W,
    pub projected_focus: Projected,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
// Carry the native sound ID out of the state transition. A separate
// dispatch here makes the MIPS compiler emit a table of overlay addresses.
pub enum Cue { None = 0, LockHostile = 0x4830, LockFriendly = 0x4810, Unlock = 0x480F }
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Ring { pub position: [W; 3], pub radius: W, pub color: [u8; 3] }
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Reticle {
    pub owner: Option<ActorOwner>,
    pub rings: [Ring; 3],
    pub position: [W; 3],
    focus: [W; 3],
    pub radius: W,
    pub fade: i16,
    pub spin: i16,
    pub current: u8,
}
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Triangle { pub xy: [[i16; 2]; 3], pub color: [u8; 3], pub alpha: u8 }

// NTSC1.2 gameplay_keep: exact gLockOnReticleTriangleVtx at0x52998.
// DL0x52980 loads these three vertices and issues triangle0,1,2, then ends.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.rodata")]
pub static ORIGINAL_TRIANGLE: [[i16; 3]; 3] = [[-31,-31,0],[32,-31,0],[-31,32,0]];
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.rodata")]
static COLORS: [[u8; 3]; 13] = [[0,255,0],[0,255,0],[255,255,255],[0,255,0],
    [150,150,255],[255,255,0],[0,255,0],[0,255,0],[0,255,0],[255,255,0],
    [0,255,0],[0,255,0],[0,255,0]];

impl Reticle {
    pub const fn new() -> Self {
        Self { owner: None, rings: [Ring { position:[W::ZERO;3],radius:W::units(500),color:[255;3] };3],
            position:[W::ZERO;3],focus:[W::ZERO;3],radius:W::units(500),fade:256,spin:0,current:0 }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    pub fn initialize(&mut self, eye: [W;3]) {
        *self=Self::new();self.position=eye;
    }
    /// Actor_UpdateAll gate: focus validity and zTargetActiveTimer>=5 are
    /// caller-owned. Offscreen rejection below does not clear gameplay focus.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    pub fn update(&mut self, target: Option<Target>, active_timer: u8, eye: [W;3]) -> Cue {
        let mut target = if active_timer >= 5 { target } else { None };
        let mut cue = Cue::None;
        if target.is_none() && self.spin != 0 { self.spin=0;cue=Cue::Unlock; }
        if self.spin == 0 && target.is_some_and(|t| !t.projected_focus.inside()) { target=None; }
        if let Some(t) = target {
            if self.owner != Some(t.owner) {
                self.position=eye;self.radius=W::units(500);self.fade=256;
                let color=COLORS.get(t.category as usize).copied().unwrap_or(COLORS[12]);
                self.rings=[Ring {position:[W::ZERO;3],radius:W::units(500),color};3];
                self.owner=Some(t.owner);
                // InitReticle does not reset spin or history index.
                if t.owner.profile == 0x0032 { self.fade=0; } // ACTOR_EN_BOOM
                cue=if t.hostile { Cue::LockHostile } else { Cue::LockFriendly };
            }
            self.position=[t.world[0],t.world[1]-t.shape_y_offset_scaled,t.world[2]];
            self.focus=t.focus;
            if self.spin == 0 {
                let step=((W::units(500)-self.radius)*3).0.clamp(W::units(30).0,W::units(100).0);
                self.radius=(self.radius-W(step)).max(W::units(80));
                if self.radius == W::units(80) { self.spin=self.spin.wrapping_add(1); }
            } else {
                self.spin=self.spin.wrapping_add(3)|0x80;self.radius=W::units(120);
            }
        } else { self.owner=None;self.radius=(self.radius+W::units(80)).min(W::units(500)); }
        cue
    }
    /// Called exactly once by native Draw, even if talking suppresses packets.
    /// Alpha fade and three-ring history advance belong to this draw phase.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    pub fn draw(&mut self, talking: bool, focus_owner: Option<ActorOwner>, project: impl FnOnce([W;3])->Projected,
        mut emit: impl FnMut(Triangle)) {
        if self.fade == 0 { return; }
        let mut alpha=255i16;
        let mut scale=S::ONE;
        let count=if self.spin != 0 {1} else {3};
        if self.owner.is_some() { self.position=self.focus;scale=(W::units(500)-self.radius)/W::units(420); }
        else { self.fade=(self.fade-120).max(0);alpha=self.fade; }
        let projected=project(self.position);
        // 160 * (clip.x / w) * scale, clamped to the screen half-extent.
        let screen=|clip:W,half:i32|->W{
            // clip and w are both Q8 lengths, so their ratio carries no units: * half pixels, in Q8.
            let ndc=W(crate::wdiv::div_nearest(Wide::mul(clip.0,half).times(256),projected.w.0));
            let scaled=ndc*scale;
            W(scaled.0.clamp(-W::units(2*half).0,W::units(2*half).0))
        };
        let pos=[screen(projected.clip[0],160),screen(projected.clip[1],120),projected.clip[2]*scale];
        self.current=if self.current==0 {2} else {self.current-1};
        let at=self.current as usize;
        self.rings[at].position=pos;self.rings[at].radius=self.radius;
        if talking && focus_owner == self.owner { return; }
        for i in 0..count {
            let ring=self.rings[(at+i)%3];
            if ring.radius < W::units(500) {
                let sx=if ring.radius<=W::units(120) {S::ratio(15,100)}
                    else {S(crate::wdiv::div_nearest(Wide::mul((ring.radius-W::units(120)).0,4096),256_000))+S::ratio(15,100)};
                // sys_matrix.c Matrix_Translate then Scale, followed by
                // Matrix_RotateZ spin and four sequential quarter rotations.
                let mut matrix=[[sx,S::ZERO],[S::ZERO,S::ratio(15,100)]];
                // spin & 0x7f is in 1/128 turns.
                let angle=((self.spin as u16 & 0x7f) * 512) as i16;
                rotate_z(&mut matrix,angle);
                for _ in 0..4 {
                    rotate_z(&mut matrix,0x4000);
                    let tx=ring.radius*matrix[0][0]+ring.radius*matrix[0][1]+ring.position[0];
                    let ty=ring.radius*matrix[1][0]+ring.radius*matrix[1][1]+ring.position[1];
                    let xy=ORIGINAL_TRIANGLE.map(|v| {
                        let (vx,vy)=(W::units(i32::from(v[0])),W::units(i32::from(v[1])));
                        [(W::units(160)+(vx*matrix[0][0]+vy*matrix[0][1]+tx)).trunc() as i16,
                            (W::units(120)-(vx*matrix[1][0]+vy*matrix[1][1]+ty)).trunc() as i16]
                    });
                    emit(Triangle {xy,color:ring.color,alpha:alpha as u8});
                }
            }
            alpha=(alpha-85).max(0);
        }
    }
}

#[inline(always)]
fn rotate_z(matrix: &mut [[S;2];2], angle: i16) {
    if angle != 0 {
        let sin=nf::sin_s(angle);let cos=nf::cos_s(angle);
        for row in matrix {
            let first=row[0];let second=row[1];
            row[0]=first*cos+second*sin;
            row[1]=second*cos-first*sin;
        }
    }
}

#[cfg(test)]
mod matrix_tests {
    use super::*;
    #[test]
    fn quarter_turns_apply_sequentially() {
        let mut matrix=[[S::ratio(15,100),S::ZERO],[S::ZERO,S::ratio(15,100)]];
        rotate_z(&mut matrix,0x4000);
        // A quarter turn swaps the axes: cos is exactly zero in the table, where the libultra float
        // cosf(PI/2) leaves a 1e-8 residue.
        assert_eq!(matrix[0][0],S::ZERO);
        assert_eq!(matrix[0][1],-S::ratio(15,100));
        let first=matrix;
        rotate_z(&mut matrix,0x4000);
        assert_eq!(matrix[0][0],-S::ratio(15,100));
        assert_ne!(matrix,first);
    }
}
