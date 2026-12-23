//! The talk camera's pure parts: the OC line test of `Camera_KeepOn3`'s eye search (`CollisionCheck_LineOCCheck` over
//! cylinders, `Math3D_CylVsLineSeg`) and the camera rows' interface (letterbox and button alphas). No collision or actor
//! types, so `tools/fixed-check` checks them on the host against the original's float forms.
use crate::nf::W;

/// One OC cylinder (`Cylinder16`): world position in whole units, radius, height and y shift.
#[derive(Clone, Copy)]
pub struct Cylinder {
    pub position: [i32; 3],
    pub radius: i16,
    pub height: i16,
    pub y_shift: i16,
}

/// `Math3D_CylVsLineSeg(...) != 0`: both ends inside the cylinder, or the segment crosses its side between its base
/// and top (an end cap alone returns no intersection in the original). Evaluated in 1/16 units; the talk camera's
/// segments are under 560 units long, so a cylinder 600 units from both ends cannot meet one and is skipped first,
/// which keeps every coefficient in 32 bits and their products in `Wide`.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
pub fn segment_meets_cylinder(a: [W; 3], b: [W; 3], cylinder: Cylinder) -> bool {
    use psx_math::Wide;
    let base = [cylinder.position[0], cylinder.position[1] + i32::from(cylinder.y_shift), cylinder.position[2]];
    let far = |p: [W; 3]| (p[0].trunc() - base[0]).abs() > 600 || (p[2].trunc() - base[2]).abs() > 600;
    if far(a) && far(b) {
        return false;
    }
    // Q8 to Q4, relative to the base centre.
    let relative = |p: [W; 3]| [(p[0].0 >> 4) - base[0] * 16, (p[1].0 >> 4) - base[1] * 16, (p[2].0 >> 4) - base[2] * 16];
    let (pa, pb) = (relative(a), relative(b));
    let radius = i32::from(cylinder.radius) * 16;
    let height = i32::from(cylinder.height) * 16;
    let inside = |p: [i32; 3]| p[0] * p[0] + p[2] * p[2] < radius * radius && 0 < p[1] && p[1] < height;
    if inside(pa) && inside(pb) {
        return true;
    }
    let d = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
    // f(t) = a t^2 + b t + c: the xz distance squared less the radius squared along A + t D.
    let qa = d[0] * d[0] + d[2] * d[2];
    if qa == 0 {
        return false;
    }
    let qb = 2 * (d[0] * pa[0] + d[2] * pa[2]);
    let qc = pa[0] * pa[0] + pa[2] * pa[2] - radius * radius;
    let discriminant = Wide::mul(qb, qb) - Wide::mul(qa, qc).times(4);
    if discriminant.is_negative() {
        return false;
    }
    let root = discriminant.isqrt() as i32;
    // t = numerator / (2a): valid when 0 <= t <= 1 and the crossing's height is within 0..height.
    let denominator = 2 * qa;
    let valid = |numerator: i32| {
        numerator >= 0 && numerator <= denominator && {
            let y = Wide::mul(pa[1], denominator) + Wide::mul(numerator, d[1]);
            !y.is_negative() && !(Wide::mul(height, denominator) - y).is_negative()
        }
    };
    valid(root - qb) || (!discriminant.is_zero() && valid(-qb - root))
}

/// `sCameraInterfaceField` applied (`Camera_UpdateInterface`), then `Letterbox_Update(R_UPDATE_RATE 3)` and the button
/// alphas of `Interface_UpdateHudAlphas`, once a gameplay tick.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Interface {
    /// `sLetterboxSize` and its target, in lines (320x240 frame).
    pub letterbox: u8,
    letterbox_target: u8,
    /// `HUD_VISIBILITY_A_HEARTS_MAGIC_FORCE` (the talk row) instead of `HUD_VISIBILITY_ALL`.
    talk_hud: bool,
    /// `hudVisibilityModeTimer`.
    hud_timer: u8,
    /// `HUD_VISIBILITY_NOTHING` while a cutscene script plays (`CutsceneHandler_StartScript`).
    pub hidden: bool,
}

/// The interface field's letterbox: `CAM_LETTERBOX_NONE` 0, `SMALL` 26, `MEDIUM` 27, `LARGE` 32.
pub const LETTERBOX_NONE: u8 = 0;
pub const LETTERBOX_MEDIUM: u8 = 27;
pub const LETTERBOX_LARGE: u8 = 32;

/// How the B and C buttons draw while the HUD dims or rises (the PS1 draws a button opaque, at its dimmed look or not
/// at all: a disabled button's alpha 70 and the 255 of a live one, stepped by the original's 32 a tick).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonFade {
    Shown,
    /// A live (item) C button between alpha 64 and 159: drawn at the dimmed look.
    Dim,
    Hidden,
}

impl Interface {
    /// A settled HUD and no letterbox (`Letterbox_Init`; the buttons at their resting alphas).
    pub const fn new() -> Self {
        Self { letterbox: 0, letterbox_target: 0, talk_hud: false, hud_timer: 9, hidden: false }
    }

    /// The letterbox the last row asked for (a `CAM_LETTERBOX_IGNORE` row keeps it).
    #[inline(always)]
    pub fn letterbox_target(&self) -> u8 {
        self.letterbox_target
    }

    /// One tick with this camera row's interface: `letterbox` lines and whether it is the talk row.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    pub fn step(&mut self, letterbox: u8, talk_hud: bool) {
        self.step_local(letterbox, talk_hud);
    }

    /// Forest owns the owl's subcamera. Inline this row into that owner
    /// as well so no camera-overlay call crosses an actor lease.
    #[inline(always)]
    pub(crate) fn step_local(&mut self, letterbox: u8, talk_hud: bool) {
        self.letterbox_target = letterbox;
        if talk_hud != self.talk_hud {
            // Interface_ChangeHudVisibilityMode restarts the timer.
            self.talk_hud = talk_hud;
            self.hud_timer = 0;
        }
        self.hud_timer = self.hud_timer.saturating_add(1).min(9);
        // Letterbox_Update: 10 lines a tick toward the target.
        self.letterbox = if self.letterbox < self.letterbox_target {
            (self.letterbox + 10).min(self.letterbox_target)
        } else if self.letterbox > self.letterbox_target {
            self.letterbox.saturating_sub(10).max(self.letterbox_target)
        } else {
            self.letterbox
        };
    }

    /// `minimapAlpha` this tick (`Interface_UpdateHudAlphas`): the overworld map rises to 170 with the HUD and falls with the
    /// dimming alpha in the talk row.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
    pub fn minimap_alpha(&self) -> u8 {
        let t = i32::from(self.hud_timer.max(1)) - 1;
        let dimming = (255 - 32 * t).max(0);
        (if self.talk_hud { dimming } else { 255 - dimming }).min(170) as u8
    }

    /// A B or C button's look this tick; `live` is a button with an item (alpha 255) rather than a disabled one (70).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
    pub fn button(&self, live: bool) -> ButtonFade {
        // The timer ran once before the alpha it set was drawn: the dimming alpha of the drawn frame is 255 - 32 (t - 1).
        let t = i32::from(self.hud_timer.max(1)) - 1;
        let dimming = (255 - 32 * t).max(0);
        let alpha = if self.talk_hud {
            if live { dimming } else { dimming.min(70) }
        } else if live {
            (255 - dimming).min(255)
        } else {
            70
        };
        if alpha >= 160 || (!live && alpha >= 48) {
            ButtonFade::Shown
        } else if live && alpha >= 64 {
            ButtonFade::Dim
        } else {
            ButtonFade::Hidden
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn q8(v: [i32; 3]) -> [W; 3] {
        v.map(W::units)
    }
    const BUSH: Cylinder = Cylinder { position: [0, 0, 0], radius: 12, height: 44, y_shift: 0 };
    #[test]
    fn line_through_the_side_meets_the_cylinder() {
        assert!(segment_meets_cylinder(q8([-40, 20, 0]), q8([40, 20, 0]), BUSH));
        assert!(segment_meets_cylinder(q8([-40, 20, 0]), q8([0, 20, 0]), BUSH));
    }
    #[test]
    fn line_beside_above_or_short_misses() {
        assert!(!segment_meets_cylinder(q8([-40, 20, 13]), q8([40, 20, 13]), BUSH));
        assert!(!segment_meets_cylinder(q8([-40, 50, 0]), q8([40, 50, 0]), BUSH));
        assert!(!segment_meets_cylinder(q8([-40, 20, 0]), q8([-13, 20, 0]), BUSH));
    }
    #[test]
    fn both_ends_inside_meet_and_cap_only_does_not() {
        assert!(segment_meets_cylinder(q8([-5, 20, 0]), q8([5, 21, 0]), BUSH));
        // Straight down through the top cap into the cylinder: no side crossing, as Math3D_CylVsLineSeg returns 0.
        assert!(!segment_meets_cylinder(q8([0, 60, 0]), q8([1, 30, 0]), BUSH));
    }
    #[test]
    fn interface_letterbox_steps_ten_lines() {
        let mut i = Interface::new();
        for want in [10, 20, 30, 32, 32] {
            i.step(LETTERBOX_LARGE, true);
            assert_eq!(i.letterbox, want);
        }
        for want in [22, 12, 2, 0] {
            i.step(LETTERBOX_NONE, false);
            assert_eq!(i.letterbox, want);
        }
    }
    #[test]
    fn disabled_buttons_vanish_late_in_the_dim_and_return_at_once() {
        let mut i = Interface::new();
        let mut looks = [ButtonFade::Shown; 9];
        for look in &mut looks {
            i.step(LETTERBOX_LARGE, true);
            *look = i.button(false);
        }
        assert_eq!(looks[5], ButtonFade::Shown);
        assert_eq!(looks[6], ButtonFade::Shown);
        assert_eq!(looks[7], ButtonFade::Hidden);
        i.step(LETTERBOX_NONE, false);
        assert_eq!(i.button(false), ButtonFade::Shown);
    }
}

/// `sCamCheckAroundOffsetsYaw` / `sCamCheckAroundOffsetsPitch` (z_camera_data.inc.c): the eye directions `Camera_KeepOn3` and
/// `Camera_KeepOn4` try in turn when the first is blocked.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.rodata")]
pub static AROUND_YAW: [i16; 14] = [
    0x0AAA, -0x0AAA, 0x1555, -0x1555, 0x2AAA, -0x2AAA, 0x3FFF, -0x3FFF, 0x5555, -0x5555, 0x6AAA, -0x6AAA, 0x7FFF, 0,
];
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.rodata")]
pub static AROUND_PITCH: [i16; 14] = [0, 0x02C6, 0x058C, 0, 0, -0x02C6, 0, 0x0852, 0, 0, 0x0B18, 0x02C6, -0x058C, 0];
