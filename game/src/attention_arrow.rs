//! The arrow over the actor Navi offers (`Attention_Draw`'s second half, z_actor.c): `gLockOnArrowDL`
//! from gameplay_keep, `lockOnArrowOffset * scale.y + 17` units over the actor's focus, turning 3000
//! binang a gameplay frame, scaled (0.035, 0.06, 0.05), in the actor category's attention colour. It is
//! drawn whenever `arrowHoverActor` is set (`Attention_FindActor`, which skips the lock-on target); holding
//! the stick back while locked on clears it.
//!
//! The model (positions already scaled), the texture and the texgen tables come from
//! `tools/oot-extract --lock-on-arrow` (see `tools/oot-extract/src/lock_on_arrow.rs`). The N64 colours each
//! pixel by the `gHilite3Tex` texel its linear texgen picks from the normal and the LookAt, times the
//! attention colour. The PS1 has no texgen: each corner takes the texel its own vertex normal picks and the
//! triangle is Gouraud shaded between the three. The list has no depth compare, so the triangles are 2D
//! overlay triangles over the scene in display-list order, back faces dropped (`G_CULL_BACK`). [`draw`]
//! builds them with the frame (they travel in its `Overlay`), [`present`] (resident) draws them when that frame is
//! presented, just before the HUD (so under the lock-on reticle).
//!
//! The lookup and the draw live in the Arrow code owner (`scene_actors::arrow`, its own small image beside the Camera's in the scenes that run the
//! attention search). The Player image, where the attention search snapshots actors, has 60 B of window slack, so the hover
//! actor is looked up here ([`Actors::find`]) from the sources `attention_frame::Sources::snapshot` reads.
use crate::dyna_owners::ActorOwner;

const RAW: &[u8] = include_bytes!("../../data/camera/lock_on_arrow.bin");
const LEN: usize = RAW.len();
const POSITIONS: usize = RAW[0] as usize;
pub const TRIANGLES: usize = RAW[1] as usize;
const AT_TRIANGLES: usize = 4 + POSITIONS * 6;
const AT_TEXTURE: usize = AT_TRIANGLES + TRIANGLES * 12;
const AT_S: usize = AT_TEXTURE + 64;
const AT_T: usize = AT_S + BINS;
/// Bins of the texgen tables over the dot -1..1.
const BINS: usize = 32;
const _: () = assert!(AT_T + BINS == LEN && POSITIONS <= 32);

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_arrow.rodata")]
static DATA: [u8; LEN] = *include_bytes!("../../data/camera/lock_on_arrow.bin");

/// `sAttentionColors[category].primary`, categories 0..12 (the reticle's table).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_arrow.rodata")]
static COLORS: [[u8; 3]; 13] = [[0, 255, 0], [0, 255, 0], [255, 255, 255], [0, 255, 0], [150, 150, 255], [255, 255, 0],
    [0, 255, 0], [0, 255, 0], [0, 255, 0], [255, 255, 0], [0, 255, 0], [0, 255, 0], [0, 255, 0]];

/// One front-facing triangle of the arrow: screen corners and their colours.
#[derive(Clone, Copy)]
pub struct Triangle {
    pub xy: [[i16; 2]; 3],
    pub rgb: [[u8; 3]; 3],
}
/// The arrow of one frame (`count` triangles, none when no actor is hovered). Only the first `count` are written: a new list
/// sets nothing else (zeroing all of them was 2 KB of stores in the resident frame loop).
pub struct Triangles {
    triangles: [core::mem::MaybeUninit<Triangle>; TRIANGLES],
    pub count: u8,
}
impl Triangles {
    pub const fn new() -> Self {
        Self { triangles: [const { core::mem::MaybeUninit::uninit() }; TRIANGLES], count: 0 }
    }
    /// The `count` triangles written so far.
    #[inline(always)]
    pub fn as_slice(&self) -> &[Triangle] {
        // SAFETY: the first `count` (at most TRIANGLES) were written by `draw`.
        unsafe { core::slice::from_raw_parts(self.triangles.as_ptr().cast::<Triangle>(), usize::from(self.count).min(TRIANGLES)) }
    }
}

/// The hover actor as the draw needs it: focus (Q8), `lockOnArrowOffset * scale.y` (Q8), category.
#[derive(Clone, Copy)]
pub struct Target {
    pub focus: [i32; 3],
    pub lift: i32,
    pub category: u8,
}

/// A byte of [`DATA`]. Every offset below is inside it by the layout asserted above (no bounds-check code).
#[inline(always)]
fn byte(at: usize) -> u8 {
    debug_assert!(at < LEN);
    unsafe { *DATA.get_unchecked(at) }
}
#[inline(always)]
fn half(at: usize) -> i32 {
    i32::from(i16::from_le_bytes([byte(at), byte(at + 1)]))
}

/// The arrow's front triangles for `target` into `out`. Nothing is drawn if a corner is nearer the eye than
/// the near plane or far off screen.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_arrow.text")]
pub fn draw(target: Target, frames: u32, projection: crate::attention_frame::Projection, out: &mut Triangles) {
    out.count = 0;
    let angle = frames.wrapping_mul(3000) as i16;
    // Q12 sine and cosine (the Q15 table without its last three bits).
    let (sin, cos) = (crate::nf::sin_q15(angle) >> 3, crate::nf::sin_q15(angle.wrapping_add(0x4000)) >> 3);
    let r = projection.rotation;
    // View rows times Matrix_RotateY: the model's axes in view space, Q12.
    let mut m = [[0i32; 3]; 3];
    for i in 0..3 {
        let (a, b, c) = (i32::from(r[i][0]), i32::from(r[i][1]), i32::from(r[i][2]));
        m[i] = [(a * cos - c * sin) >> 12, b, (a * sin + c * cos) >> 12];
    }
    // The arrow's origin in view space, Q8: the rows times the world point in Q4 (inside i32), plus the
    // translation (whole units).
    let world = [target.focus[0] >> 4, (target.focus[1] + target.lift + (17 << 8)) >> 4, target.focus[2] >> 4];
    let mut origin = [0i32; 3];
    for i in 0..3 {
        origin[i] = ((i32::from(r[i][0]) * world[0] + i32::from(r[i][1]) * world[1] + i32::from(r[i][2]) * world[2]) >> 8)
            + (projection.translation[i] << 8);
    }
    let plane = i32::from(projection.plane);
    let mut screen = [[0i16; 2]; POSITIONS];
    for k in 0..POSITIONS {
        let at = 4 + k * 6;
        let (x, y, z) = (half(at), half(at + 2), half(at + 4));
        let mut v = [0i32; 3];
        for i in 0..3 {
            v[i] = origin[i] + ((m[i][0] * x + m[i][1] * y + m[i][2] * z) >> 12);
        }
        if v[2] < 10 << 8 {
            return;
        }
        // As `nf::project_screen`: (view * plane + centre * z) / z.
        let sx = (v[0] * plane + 160 * v[2]) / v[2];
        let sy = (v[1] * plane + 120 * v[2]) / v[2];
        if !(-320..640).contains(&sx) || !(-240..480).contains(&sy) {
            return;
        }
        screen[k] = [sx as i16, sy as i16];
    }
    // The LookAt's x (screen right) and y (screen up: the PS1 view's y points down) taken into the model's space
    // as the RSP does, by the transposed model matrix (Scale * RotY^-1), which is the first two rows of `m`
    // scaled; the dot with a 127-long normal over 127 times its length gives the bin of -1..1 in 32 steps.
    let mut axes = [([0i32; 3], 0i32); 2];
    for i in 0..2 {
        let sign = if i == 0 { 1 } else { -1 };
        let v = [sign * m[i][0] * 35 >> 4, sign * m[i][1] * 60 >> 4, sign * m[i][2] * 50 >> 4];
        let length = crate::nf::isqrt64(psx_math::WideU::of((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) as u32)) as i32;
        axes[i] = (v, 127 * length.max(1));
    }
    let color = COLORS[usize::from(target.category).min(12)];
    for t in 0..TRIANGLES {
        let at = AT_TRIANGLES + t * 12;
        let [a, b, c] = [0, 1, 2].map(|k| unsafe { *screen.get_unchecked(usize::from(byte(at + k))) });
        // G_CULL_BACK: front faces turn counter-clockwise with y up, so this y-down cross product is negative.
        let cross = (i32::from(b[0]) - i32::from(a[0])) * (i32::from(c[1]) - i32::from(a[1]))
            - (i32::from(b[1]) - i32::from(a[1])) * (i32::from(c[0]) - i32::from(a[0]));
        if cross >= 0 {
            continue;
        }
        // Each corner: the texel its normal's texgen coordinates pick, TEXEL0 * PRIMITIVE as
        // (texel + 1) * colour >> 8 (equal for 0 and 255, within one level between).
        let rgb = [0, 1, 2].map(|corner| {
            let n = [0, 1, 2].map(|k| i32::from(byte(at + 3 + corner * 3 + k) as i8));
            let mut bins = [0usize; 2];
            for i in 0..2 {
                let (v, scale) = axes[i];
                let dot = n[0] * v[0] + n[1] * v[1] + n[2] * v[2];
                bins[i] = ((BINS as i32 / 2 * (dot + scale)).max(0) / scale).min(BINS as i32 - 1) as usize;
            }
            let texel = u32::from(byte(AT_TEXTURE + usize::from(byte(AT_T + bins[1]) & 7) * 8 + usize::from(byte(AT_S + bins[0]) & 7)));
            color.map(|k| ((u32::from(k) * (texel + 1)) >> 8) as u8)
        });
        // At most TRIANGLES front triangles, so the index stays inside `out`.
        out.triangles[usize::from(out.count)] = core::mem::MaybeUninit::new(Triangle { xy: [a, b, c], rgb });
        out.count += 1;
    }
}

/// Draw the arrow of the frame being presented (Gouraud triangles, before the HUD). Resident: a lease to run this loop in the
/// Arrow image would cost more resident code than the loop.
#[inline(never)]
#[optimize(size)]
#[allow(deprecated)]
pub fn present(arrow: &Triangles) {
    for t in arrow.as_slice() {
        psx_gpu::draw_tri_gouraud(t.xy.map(|p| (p[0], p[1])), t.rgb.map(|c| (c[0], c[1], c[2])));
    }
}

/// The controllers the arrow's actor may live in.
pub struct Actors<'a> {
    pub pool: &'a crate::actors::ActorSystem,
    pub babas: &'a Option<crate::karebaba_actor::World>,
    pub deku: &'a Option<crate::dekubaba_world::World>,
    pub stalls: &'a Option<crate::skulltula_world::World>,
    pub walls: &'a Option<crate::skullwall_world::World>,
    /// The room's Gohma eggs and their larvae (En_Goma), when the room has them.
    pub eggs: Option<&'a crate::goma_eggs::Eggs>,
    pub boss: Option<&'a crate::gohma_world::World>,
}
impl Actors<'_> {
    /// The arrow's [`Target`] for actor `key`: its focus and category as the attention search reads them, and
    /// its lift. No actor the port offers sets ACTOR_FLAG_LOCK_ON_DISABLED, so that test is not made.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_arrow.text")]
    pub fn find(&self, key: ActorOwner) -> Option<Target> {
        let pool = self.pool;
        // Checked once here: the category and focus reads below take the key as valid (the pool does not change during the search).
        if !pool.attention_owner_valid(key) {
            return None;
        }
        // lockOnArrowOffset * scale.y in Q8: En_A_Obj signposts 500 (EnAObj_Init) at 0.01; En_Karebaba 2500 and
        // En_Dekubaba 1500 (ICHAIN) at their run-time scale (millionths); En_Ko, En_Md, En_Kanban, En_Gs, En_St,
        // En_Sw and Bg_Treemouth none (the Actor is zeroed at spawn).
        let mut lift = 0;
        let mut focus = None;
        let profile = key.profile;
        if profile == crate::karebaba::ACTOR_ID {
            for a in self.babas.as_ref()?.actors.iter() {
                if let Some(a) = a {
                    if a.owner == key {
                        focus = Some(a.focus);
                        lift = a.state.scale * 16 / 25;
                    }
                }
            }
        } else if profile == crate::dekubaba::ACTOR_ID {
            for a in self.deku.as_ref()?.actors.iter() {
                if let Some(a) = a {
                    if a.s.owner == key {
                        focus = Some(a.s.focus);
                        lift = a.s.scale * 48 / 125;
                    }
                }
            }
        } else if profile == crate::skulltula::ACTOR_ID {
            for a in self.stalls.as_ref()?.actors.iter() {
                if let Some(a) = a {
                    if a.s.owner == key {
                        focus = Some(a.s.focus);
                    }
                }
            }
        } else if profile == crate::skullwall::ACTOR_ID {
            for a in self.walls.as_ref()?.actors.iter() {
                if let Some(a) = a {
                    if a.s.owner == key {
                        focus = Some(a.s.pos);
                    }
                }
            }
        } else if profile == crate::gohma::ACTOR_ID {
            let world = self.boss.filter(|w| w.owner == key && !w.boss.killed && w.boss.attention)?;
            focus = Some(world.boss.focus);
        } else if profile == crate::gohma_world::EGG_ACTOR_ID {
            // En_Goma's larva: focus 20 units over it (Actor_SetFocus in EnGoma_Update), lockOnArrowOffset 20 (ICHAIN) at the
            // hatched scale 0.005 (EnGoma_SetupHatch): 0.1 units.
            if self.boss.is_some() {
                return Some(Target { focus: pool.checked_actor_focus(key), lift: 26, category: 5 });
            }
            let brood = &self.eggs?.brood;
            let i = brood.owners.iter().position(|o| *o == key)?;
            let mut f = crate::nf::raw3(brood.larvae[i].as_ref()?.pos);
            f[1] += 20 << 8;
            return Some(Target { focus: f, lift: 26, category: pool.checked_attention_category(key)? });
        } else if profile == crate::actors::EN_A_OBJ {
            lift = 5 << 8;
        }
        let focus = match focus {
            Some(f) => crate::nf::raw3(f),
            // The pool's props, villagers, Mido and the Mouth: the focus their updates publish.
            None => pool.checked_actor_focus(key),
        };
        // Bg_Treemouth is ACTORCAT_BG and Mido ACTORCAT_NPC (as `attention_frame::Sources::snapshot`).
        let category = match key.profile {
            0x003e => 1,
            crate::mido::ACTOR_ID => 4,
            _ => pool.checked_attention_category(key)?,
        };
        Some(Target { focus, lift, category })
    }
}
