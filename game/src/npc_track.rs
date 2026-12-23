//! The head and torso turn every talking villager shares (`Npc_TrackPointWithLimits`, z_actor.c), the
//! blink of an actor with three eye textures (`EnKo_Blink` z_en_ko.c, `EnMd_UpdateEyes` z_en_md.c), and
//! the head limb's pivot (`EnKo_OverrideLimbDraw`, `EnMd_OverrideLimbDraw`: translate 1200 along the
//! head's x, rotate, translate back). Mido and the Kokiri use the same code.
use crate::skeleton::{self, LimbOverride};
use psx_gte::math::{Mat3I16, Vec3I16};

/// One row of `sNpcTrackingPresets` (z_actor.c): the largest head and torso turns.
pub struct Limits {
    pub head_yaw: i32,
    /// `(minHeadPitch, maxHeadPitch)`.
    pub head_pitch: (i32, i32),
    pub torso_yaw: i32,
    /// `(minTorsoPitch, maxTorsoPitch)`.
    pub torso_pitch: (i32, i32),
}

/// `sNpcTrackingPresets[2]`: Mido and most Kokiri.
pub const PRESET_2: Limits = Limits { head_yaw: 0x31C4, head_pitch: (-0x1C70, 0x0E38), torso_yaw: 0x0E38, torso_pitch: (-0x0E38, 0x071C) };
/// `sNpcTrackingPresets[5]`: the Kokiri of types 2 and 4 (`func_80A98034`, `func_80A97F70`).
pub const PRESET_5: Limits = Limits { head_yaw: 0, head_pitch: (-0x1C70, 0x2AA8), torso_yaw: 0x3FFC, torso_pitch: (-0x0E38, 0x0E38) };

/// `NpcInteractInfo.headRot` and `.torsoRot`, `[x (pitch), y (yaw)]` each.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct Tracking {
    pub head: [i16; 2],
    pub torso: [i16; 2],
}

impl Tracking {
    pub const ZERO: Tracking = Tracking { head: [0; 2], torso: [0; 2] };

    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    /// `Npc_TrackPointWithLimits`: `body_difference` is the yaw toward the target minus the body's yaw,
    /// `pitch` the pitch toward it. `tracks` false is `NPC_TRACKING_NONE` (every limit zero: the head and
    /// torso settle back); `rotate_yaw` is `NPC_TRACKING_FULL_BODY` (the body turns to `target_yaw` too).
    // Inlined into each caller's image (Mido in the Forest image, the villagers in the Villager image).
    #[inline(always)]
    pub fn track(&mut self, yaw: &mut i16, target_yaw: i16, pitch: i32, limits: &Limits, tracks: bool, rotate_yaw: bool) {
        let body_difference = target_yaw.wrapping_sub(*yaw) as i32;
        let head_limit = if tracks { limits.head_yaw } else { 0 };
        let torso_limit = if tracks { limits.torso_yaw } else { 0 };
        smooth_step(&mut self.head[1], body_difference.clamp(-head_limit, head_limit) as i16, 6, 2000);
        let absolute = if body_difference.abs() >= 0x8000 { 0 } else { body_difference.abs() };
        self.head[1] = (self.head[1] as i32).clamp(-absolute, absolute) as i16;
        let remaining = body_difference - self.head[1] as i32;
        smooth_step(&mut self.torso[1], remaining.clamp(-torso_limit, torso_limit) as i16, 6, 2000);
        let absolute = if remaining.abs() >= 0x8000 { 0 } else { remaining.abs() };
        self.torso[1] = (self.torso[1] as i32).clamp(-absolute, absolute) as i16;
        if rotate_yaw {
            smooth_step(yaw, target_yaw, 6, 2000);
        }
        let target = if tracks { pitch.clamp(limits.head_pitch.0, limits.head_pitch.1) } else { 0 };
        smooth_step(&mut self.head[0], target as i16, 6, 2000);
        let target = if tracks { (pitch - self.head[0] as i32).clamp(limits.torso_pitch.0, limits.torso_pitch.1) } else { 0 };
        smooth_step(&mut self.torso[0], target as i16, 6, 2000);
    }

    /// The head limb's override: `Matrix_Translate(1200, 0, 0)`, `RotateX(headRot.y)`,
    /// `RotateZ(headRot.x)`, `Matrix_Translate(-1200, 0, 0)` (`limb` is the cooked limb index).
    // Inlined into each caller's image (Mido in the Forest image, the villagers in the Villager image).
    /// `turn` is the caller image's own copy of [`skeleton::euler_pair`] ([`turn_forest`] or [`turn_villager`]).
    #[inline(always)]
    pub fn head_override(&self, limb: usize, turn: fn((i16, i16, i16), (i16, i16, i16)) -> Mat3I16) -> LimbOverride {
        self.head_override_at(limb, 1200, turn)
    }

    /// [`Self::head_override`] about `(pivot, 0, 0)` of the head limb (Saria's head turns about 900: `EnSa_OverrideLimbDraw`).
    #[inline(always)]
    pub fn head_override_at(&self, limb: usize, pivot: i16, turn: fn((i16, i16, i16), (i16, i16, i16)) -> Mat3I16) -> LimbOverride {
        let head = turn((self.head[1], 0, 0), (0, 0, self.head[0]));
        let at = head.transform(Vec3I16::new(pivot, 0, 0));
        LimbOverride { limb, rotation: head, translation: [(i32::from(pivot) - at[0]) as i16, -at[1] as i16, -at[2] as i16] }
    }
}

/// `Math_SmoothStepToS(value, target, scale, maximum, 1)`.
#[inline(always)]
pub fn smooth_step(value: &mut i16, target: i16, scale: i32, maximum: i32) {
    let difference = target.wrapping_sub(*value) as i32;
    let step = (difference / scale).clamp(-maximum, maximum);
    *value = if difference.abs() <= 1 {
        target
    } else {
        value.wrapping_add(if step == 0 { difference.signum() } else { step } as i16)
    };
}

/// `Actor_UpdateFidgetTables` read back by an override (`EnKo_OverrideLimbDraw`, `EnMd_OverrideLimbDraw`): each of `limbs` (joint
/// table indices, the root translation being 0) turns by `sin(frame * (0x814 + 0x32 * limb)) * 200` about y and
/// `cos(frame * (0x940 + 0x32 * limb)) * 200` about z (`FIDGET_FREQ_Y`, `FIDGET_FREQ_Z`, `FIDGET_FREQ_LIMB`, `FIDGET_AMPLITUDE`),
/// `frame` being the `gameplayFrames` of the actor's last table update. Inlined into each caller's image.
#[inline(always)]
pub fn add_fidget<const N: usize>(joints: &mut [i16; N], frame: u32, limbs: [usize; 3]) {
    for limb in limbs {
        let y = frame.wrapping_mul(0x814 + 0x32 * limb as u32) as i16;
        let z = frame.wrapping_mul(0x940 + 0x32 * limb as u32) as i16;
        joints[limb * 3 + 1] = joints[limb * 3 + 1].wrapping_add((200 * crate::fixed::sin(y) / 4096) as i16);
        joints[limb * 3 + 2] = joints[limb * 3 + 2].wrapping_add((200 * crate::fixed::cos(z) / 4096) as i16);
    }
}

/// Three eye textures (open, half, closed): at zero the timer moves the eye on one texture a tick, and past
/// the last one it opens them again and waits `Rand_S16Offset(30, 30)` ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Blink {
    pub eye: u8,
    pub timer: u8,
}

impl Blink {
    pub const OPEN: Blink = Blink { eye: 0, timer: 0 };

    /// One tick; `random` is the caller's LCG state (stepped only when a new wait is drawn).
    // Inlined into each caller's image (Mido in the Forest image, the villagers in the Villager image).
    #[inline(always)]
    pub fn tick(&mut self, random: &mut u32) {
        self.timer = self.timer.saturating_sub(1);
        if self.timer == 0 {
            self.eye += 1;
            if self.eye > 2 {
                self.eye = 0;
                *random = psx_fx::NrLcg::step(*random);
                self.timer = 30 + ((*random >> 16) % 30) as u8;
            }
        }
    }
}

/// [`skeleton::euler_pair`] outlined once in the Forest image (Mido's head and torso).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
#[inline(never)]
#[optimize(size)]
pub fn turn_forest(a: (i16, i16, i16), b: (i16, i16, i16)) -> Mat3I16 {
    skeleton::euler_pair(a, b)
}

/// [`skeleton::euler_pair`] outlined once in the Villager image (the villagers' head and torso).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
#[inline(never)]
#[optimize(size)]
pub fn turn_villager(a: (i16, i16, i16), b: (i16, i16, i16)) -> Mat3I16 {
    skeleton::euler_pair(a, b)
}

/// [`Tracking::track`] outlined once in the Forest image: Mido's look.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
#[inline(never)]
#[optimize(size)]
pub fn track_forest(track: &mut Tracking, yaw: &mut i16, target_yaw: i16, pitch: i32, limits: &Limits, tracks: bool, rotate_yaw: bool) {
    track.track(yaw, target_yaw, pitch, limits, tracks, rotate_yaw);
}

/// The yaw, pitch and ground distance from an actor to a point `(dx, dy, dz)` away (`dy` the actor's look height minus the
/// point's): `Math_Vec3f_Yaw` and `Math_Vec3f_Pitch` as `Npc_TrackPointWithLimits` takes them. Outlined once in the Forest
/// image for Mido's look (two atan2 and a root each).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
#[inline(never)]
#[optimize(size)]
pub fn angles_forest(dx: i32, dy: i32, dz: i32) -> (i16, i32, i32) {
    let ground = crate::fixed::hypot(dx, dz);
    (crate::fixed::yaw_of(dx, dz), crate::fixed::atan2s(ground, dy) as i32, ground)
}

/// The head and torso overrides in the Forest image: En_Ko's (`villager::limb_overrides`'s limbs and torso turn) when `ko`, Mido's
/// (`EnMd_OverrideLimbDraw`) otherwise. Only Mido calls it since the flight moved to the Prologue image ([`overrides_prologue`]).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
#[inline(never)]
#[optimize(size)]
pub fn overrides_forest(track: &Tracking, ko: bool) -> [LimbOverride; 2] {
    let (head, torso, (a, b)) = if ko {
        (crate::villager::HEAD_LIMB, crate::villager::TORSO_LIMB, crate::villager::torso_turn(track))
    } else {
        (crate::mido::HEAD_LIMB, crate::mido::TORSO_LIMB, crate::mido::torso_turn(track))
    };
    [track.head_override(head, turn_forest), LimbOverride { limb: torso, rotation: turn_forest(a, b), translation: [0; 3] }]
}

/// [`turn_forest`], [`track_forest`], [`angles_forest`] and [`overrides_forest`] outlined once more in the Prologue image, for the
/// flight's villagers and Mido (`villager::cutscene_look`, `draw_flight_kids`): an owner image cannot call into another one.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
#[inline(never)]
#[optimize(size)]
pub fn turn_prologue(a: (i16, i16, i16), b: (i16, i16, i16)) -> Mat3I16 {
    skeleton::euler_pair(a, b)
}

/// [`Tracking::track`] in the Prologue image (see [`turn_prologue`]).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
#[inline(never)]
#[optimize(size)]
pub fn track_prologue(track: &mut Tracking, yaw: &mut i16, target_yaw: i16, pitch: i32, limits: &Limits, tracks: bool, rotate_yaw: bool) {
    track.track(yaw, target_yaw, pitch, limits, tracks, rotate_yaw);
}

/// [`angles_forest`] in the Prologue image (see [`turn_prologue`]).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
#[inline(never)]
#[optimize(size)]
pub fn angles_prologue(dx: i32, dy: i32, dz: i32) -> (i16, i32, i32) {
    let ground = crate::fixed::hypot(dx, dz);
    (crate::fixed::yaw_of(dx, dz), crate::fixed::atan2s(ground, dy) as i32, ground)
}

/// [`overrides_forest`] in the Prologue image (see [`turn_prologue`]).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
#[inline(never)]
#[optimize(size)]
pub fn overrides_prologue(track: &Tracking, ko: bool) -> [LimbOverride; 2] {
    let (head, torso, (a, b)) = if ko {
        (crate::villager::HEAD_LIMB, crate::villager::TORSO_LIMB, crate::villager::torso_turn(track))
    } else {
        (crate::mido::HEAD_LIMB, crate::mido::TORSO_LIMB, crate::mido::torso_turn(track))
    };
    [track.head_override(head, turn_prologue), LimbOverride { limb: torso, rotation: turn_prologue(a, b), translation: [0; 3] }]
}
