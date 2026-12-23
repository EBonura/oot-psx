//! Original z_actor.c Attention_Update/Draw reticle. Numeric camera-owned state;
//! actor identity is copied, and no actor, bank or cold-code loan is retained.
use crate::oracle::{actor_owner::ActorOwner, focus_math};

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Projected { pub clip: [f32; 3], pub inverse_w: f32 }
impl Projected {
    /// PS1 view rows use downward Y; the original overlay uses upward Y.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
    pub fn from_psx(view: [f32; 3], plane: u16) -> Self {
        Self { clip: [view[0] * (plane as f32 / 160.0), -view[1] * (plane as f32 / 120.0),
            view[2] * (12810.0 / 12790.0) - (256000.0 / 12790.0)],
            inverse_w: if view[2] < 1.0 { 1.0 } else { 1.0 / view[2] } }
    }
    #[inline(always)]
    fn inside(self) -> bool {
        self.clip[2] > 0.0 && (self.clip[0] * self.inverse_w).abs() < 1.0
            && (self.clip[1] * self.inverse_w).abs() < 1.0
    }
}
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Target {
    pub owner: ActorOwner,
    pub category: u8,
    pub hostile: bool,
    pub world: [f32; 3],
    pub focus: [f32; 3],
    pub shape_y_offset_scaled: f32,
    pub projected_focus: Projected,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue { None, LockHostile, LockFriendly, Unlock }
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Ring { pub position: [f32; 3], pub radius: f32, pub color: [u8; 3] }
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Reticle {
    pub owner: Option<ActorOwner>,
    pub rings: [Ring; 3],
    pub position: [f32; 3],
    focus: [f32; 3],
    pub radius: f32,
    pub fade: i16,
    pub spin: i16,
    pub current: u8,
}
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Triangle { pub xy: [[i16; 2]; 3], pub color: [u8; 3], pub alpha: u8 }

// NTSC1.2 gameplay_keep: exact gLockOnReticleTriangleVtx at0x52998.
// DL0x52980 loads these three vertices and issues triangle0,1,2, then ends.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.rodata")]
pub static ORIGINAL_TRIANGLE: [[i16; 3]; 3] = [[-31,-31,0],[32,-31,0],[-31,32,0]];
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.rodata")]
static COLORS: [[u8; 3]; 13] = [[0,255,0],[0,255,0],[255,255,255],[0,255,0],
    [150,150,255],[255,255,0],[0,255,0],[0,255,0],[0,255,0],[255,255,0],
    [0,255,0],[0,255,0],[0,255,0]];

impl Reticle {
    pub const fn new() -> Self {
        Self { owner: None, rings: [Ring { position:[0.0;3],radius:500.0,color:[255;3] };3],
            position:[0.0;3],focus:[0.0;3],radius:500.0,fade:256,spin:0,current:0 }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
    pub fn initialize(&mut self, eye: [f32;3]) {
        *self=Self::new();self.position=eye;
    }
    /// Actor_UpdateAll gate: focus validity and zTargetActiveTimer>=5 are
    /// caller-owned. Offscreen rejection below does not clear gameplay focus.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
    pub fn update(&mut self, target: Option<Target>, active_timer: u8, eye: [f32;3]) -> Cue {
        let mut target = if active_timer >= 5 { target } else { None };
        let mut cue = Cue::None;
        if target.is_none() && self.spin != 0 { self.spin=0;cue=Cue::Unlock; }
        if self.spin == 0 && target.is_some_and(|t| !t.projected_focus.inside()) { target=None; }
        if let Some(t) = target {
            if self.owner != Some(t.owner) {
                self.position=eye;self.radius=500.0;self.fade=256;
                let color=COLORS.get(t.category as usize).copied().unwrap_or(COLORS[12]);
                self.rings=[Ring {position:[0.0;3],radius:500.0,color};3];
                self.owner=Some(t.owner);
                // InitReticle does not reset spin or history index.
                if t.owner.profile == 0x0032 { self.fade=0; } // ACTOR_EN_BOOM
                cue=if t.hostile { Cue::LockHostile } else { Cue::LockFriendly };
            }
            self.position=[t.world[0],t.world[1]-t.shape_y_offset_scaled,t.world[2]];
            self.focus=t.focus;
            if self.spin == 0 {
                let step=((500.0-self.radius)*3.0).clamp(30.0,100.0);
                self.radius=(self.radius-step).max(80.0);
                if self.radius == 80.0 { self.spin=self.spin.wrapping_add(1); }
            } else {
                self.spin=self.spin.wrapping_add(3)|0x80;self.radius=120.0;
            }
        } else { self.owner=None;self.radius=(self.radius+80.0).min(500.0); }
        cue
    }
    /// Called exactly once by native Draw, even if talking suppresses packets.
    /// Alpha fade and three-ring history advance belong to this draw phase.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
    pub fn draw(&mut self, talking: bool, focus_owner: Option<ActorOwner>, project: impl FnOnce([f32;3])->Projected,
        mut emit: impl FnMut(Triangle)) {
        if self.fade == 0 { return; }
        let mut alpha=255i16;
        let mut scale=1.0;
        let count=if self.spin != 0 {1} else {3};
        if self.owner.is_some() { self.position=self.focus;scale=(500.0-self.radius)/420.0; }
        else { self.fade=(self.fade-120).max(0);alpha=self.fade; }
        let projected=project(self.position);
        let pos=[((160.0*(projected.clip[0]*projected.inverse_w))*scale).clamp(-320.0,320.0),
            ((120.0*(projected.clip[1]*projected.inverse_w))*scale).clamp(-240.0,240.0),projected.clip[2]*scale];
        self.current=if self.current==0 {2} else {self.current-1};
        let at=self.current as usize;
        self.rings[at].position=pos;self.rings[at].radius=self.radius;
        if talking && focus_owner == self.owner { return; }
        for i in 0..count {
            let ring=self.rings[(at+i)%3];
            if ring.radius < 500.0 {
                let sx=if ring.radius<=120.0 {0.15} else {(ring.radius-120.0)*0.001+0.15};
                // sys_matrix.c Matrix_Translate then Scale, followed by
                // Matrix_RotateZ spin and four sequential quarter rotations.
                let mut matrix=[[sx,0.0],[0.0,0.15]];
                let angle=(self.spin as u16 & 0x7f) as f32 * (focus_math::PI / 64.0);
                rotate_z(&mut matrix,angle);
                for _ in 0..4 {
                    rotate_z(&mut matrix,focus_math::PI / 2.0);
                    let tx=matrix[0][0]*ring.radius+matrix[0][1]*ring.radius+ring.position[0];
                    let ty=matrix[1][0]*ring.radius+matrix[1][1]*ring.radius+ring.position[1];
                    let xy=ORIGINAL_TRIANGLE.map(|v| {
                        [(160.0+(matrix[0][0]*v[0] as f32+matrix[0][1]*v[1] as f32+tx)) as i16,
                            (120.0-(matrix[1][0]*v[0] as f32+matrix[1][1]*v[1] as f32+ty)) as i16]
                    });
                    emit(Triangle {xy,color:ring.color,alpha:alpha as u8});
                }
            }
            alpha=(alpha-85).max(0);
        }
    }
}

#[inline(always)]
fn rotate_z(matrix: &mut [[f32;2];2], angle: f32) {
    if angle != 0.0 {
        let sin=focus_math::sinf(angle);let cos=focus_math::cosf(angle);
        for row in matrix {
            let first=row[0];let second=row[1];
            row[0]=first*cos+second*sin;
            row[1]=second*cos-first*sin;
        }
    }
}


