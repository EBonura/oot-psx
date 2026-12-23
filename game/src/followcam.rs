//! The gameplay third-person camera: `Camera_Normal1` (`z_camera.c`) ported to
//! fixed point, with the parts of `Camera_Update` / `Camera_InitDataUsingPlayer`
//! that feed it, and the Z-button `Camera_Parallel1` swing.
//!
//! | z_camera.c                                    | here                              |
//! |-----------------------------------------------|-----------------------------------|
//! | `Camera_InitDataUsingPlayer`                  | [`FollowCam::new`]                |
//! | `Camera_Update` (player tracking, view build) | [`FollowCam::update`] / [`FollowCam::view`] |
//! | `Camera_Normal1`                              | [`FollowCam::normal1`]            |
//! | `Camera_Parallel1` (CAM_MODE_Z_PARALLEL)      | [`FollowCam::parallel1`]          |
//! | `Camera_CalcAtDefault` + `Camera_CalcSlopeYAdj`| [`FollowCam::calc_at_default`]   |
//! | `Camera_ClampDist`                            | [`FollowCam::clamp_dist`]         |
//! | `Camera_CalcDefaultPitch` / `Camera_CalcDefaultYaw` | [`FollowCam::default_pitch`] / [`FollowCam::default_yaw`] |
//! | `Camera_GetPitchAdjFromFloorHeightDiffs`      | [`FollowCam::pitch_adj_from_floor`] |
//! | `Camera_BGCheckInfo` / `Camera_BGCheck`       | [`FollowCam::bg_check_info`]      |
//! | `func_80046E20` / `func_80045508` (swing)     | [`FollowCam::swing`]              |
//! | `Camera_LERPCeilF/S`, `Camera_InterpolateCurve`| [`lerp_ceil`] / [`lerp_ceil_s`] / [`interpolate_curve`] |
//! | `OLib_Vec3fDiffToVecGeo` / `Camera_AddVecGeoToVec3f` | [`geo_between`] / [`add_geo`] |
//!
//! Positions are Q8 world units, scalars Q12, angles s16 binang. One
//! [`FollowCam::update`] is one 20 Hz tick, after the player's.
//!
//! Camera setting data: `sSetNormal0ModeNormalData` (CAM_SET_NORMAL0, the
//! scene-default for a ROOM_TYPE_NORMAL room like Kokiri Forest) and the
//! NORMAL1, NORMAL4 and DUNGEON0..2 Normal rows. A floor poly whose `BgCamInfo.setting` is one
//! of those switches the data (`Camera_RequestBgCam`). PIVOT_IN_FRONT (the
//! balcony, `Camera_Fixed4`), START0/START1 (`Camera_Unique0`), CRAWLSPACE
//! (`Camera_Subj4`) and the door camera DOORC (`Camera_Special9`, asked for by
//! `Camera_ChangeDoorCam`) have their functions. TOWER_CLIMB around Saria's
//! house uses Normal2. Camera swing checks both sides of a static corner.
//!
//! Still missing water camera settings and `Camera_Normal1`'s
//! `NORMAL1_FLAG_5/7` at-modes (not set for these settings).

#![allow(dead_code)]

use psx_gte::math::Mat3I16;

use crate::collision::{Col, BGCHECK_Y_MIN};
use crate::fixed::{self, ONE};
use crate::player::{HEIGHT as PLAYER_HEIGHT, swim::CAM_SET_PIVOT_WATER_SURFACE};
use crate::titlecam;

// ── Global camera constants (`z_camera.c`, non-debug values) ────────────────
const CAM_XZ_OFFSET_UPDATE_RATE: i32 = (5 * ONE) / 100; // .05
const CAM_Y_OFFSET_UPDATE_RATE: i32 = (5 * ONE) / 100;
const CAM_FOV_UPDATE_RATE: i32 = (5 * ONE) / 100;
const CAM_MAX_PITCH: i32 = 14500;
const CAM_R_UPDATE_RATE_INV: i32 = 20 * ONE;
const CAM_PITCH_UPDATE_RATE_INV: i32 = 16 * ONE;
const CAM_SLOPE_Y_ADJ_AMOUNT: i32 = 25;
const CAM_GLOBAL_21: i32 = 30;
const CAM_GLOBAL_22: i32 = (12 * ONE) / 10; // 1.2
const CAM_DEFAULT_ANIM_TIME: i32 = 4;
const CAM_UPDATE_RATE_STEP_SCALE_XZ: i32 = ONE / 2; // .50
const CAM_UPDATE_RATE_STEP_SCALE_Y: i32 = ONE / 5; // .20
const CAM_GLOBAL_27: i32 = 1800;
const CAM_AT_LERP_STEP_SCALE_MIN: i32 = (12 * ONE) / 100; // 0.12
const CAM_AT_LERP_STEP_SCALE_FAC: i32 = (11 * ONE) / 10; // 1.1
const CAM_YOFFSET_NORM: i32 = -ONE / 10; // -0.1
// Player height is fixed in this build. Preserve Q12 rounding at the same
// steps as Camera_Normal1, especially the signed shift in the correction.
const Y_NORMAL: i32 = ONE + CAM_YOFFSET_NORM - ((CAM_YOFFSET_NORM * (68 * ONE / PLAYER_HEIGHT)) >> 12);
const CAMERA_SCALE: i32 = PLAYER_HEIGHT * Y_NORMAL;
const CAMERA_PERCENT: i32 = (Y_NORMAL * (PLAYER_HEIGHT * ONE / 100)) >> 12;
const CAM_GLOBAL_48: i32 = (3 * ONE) / 10; // 0.3
const CAM_GLOBAL_49: i32 = (7 * ONE) / 10; // 0.7
const CAM_GLOBAL_50: i32 = 20;
const CAM_GLOBAL_51: i32 = 20;
const CAM_GLOBAL_52: i32 = 20;
const CAM_GLOBAL_8: i32 = (15 * ONE) / 10; // 1.5 (speedRatio denominator scale)
const CAM_PITCH_FLOOR_CHECK_NEAR_DIST_FAC: i32 = ONE; // 1.0
const CAM_PITCH_FLOOR_CHECK_FAR_DIST_FAC: i32 = (25 * ONE) / 10; // 2.5
const CAM_PITCH_FLOOR_CHECK_OFFSET_Y_FAC: i32 = (12 * ONE) / 10; // 1.2
const CAM_MIN_PITCH_1: i32 = -5460;

/// `R_RUN_SPEED_LIMIT / 100` for child Link on foot (`func_8002DCE4`).
const RUN_SPEED_LIMIT: i32 = (550 * ONE) / 100;

pub const CAM_SET_NORMAL0: u16 = 1;
pub const CAM_SET_NORMAL1: u16 = 2;
pub const CAM_SET_DUNGEON0: u16 = 3;
pub const CAM_SET_DUNGEON1: u16 = 4;
pub const CAM_SET_DUNGEON2: u16 = 62;
pub const CAM_SET_NORMAL4: u16 = 65;
/// `CAM_SET_NORMAL3`, the setting of a water box's `BgCamInfo`: the swim camera.
pub const CAM_SET_NORMAL3: u16 = 5;

/// `CAM_SET_PIVOT_IN_FRONT`: Kokiri Forest's bgcam 4, the balcony outside Link's door (`sCamSetPivotInFrontModes`: Normal runs
/// `Camera_Fixed4`, Z-parallel, talk and Z-target keep NORMAL0's rows).
pub const CAM_SET_PIVOT_IN_FRONT: u16 = 24;
/// `CAM_SET_START0` / `CAM_SET_START1`: a spawn's start camera (`Play_Init`: `Camera_RequestBgCam(startBgCamIndex)`), both `Camera_Unique0`;
/// START1 holds its shot for the bgcam's timer and until Link moves 10 units (`UNIQUE0_FLAG_0`), START0 until he moves at all.
pub const CAM_SET_START0: u16 = 31;
pub const CAM_SET_START1: u16 = 32;
/// `CAM_SET_DOORC`: the default door camera (`Camera_ChangeDoorCam` with bgCamIndex -1), `Camera_Special9` in its Normal and Z-parallel rows.
pub const CAM_SET_DOORC: u16 = 29;
/// `CAM_SET_CRAWLSPACE`: a crawlspace floor's setting (spot04 bgcam 9, ydan bgcam 2), `Camera_Subj4` in its only (Normal) row.
pub const CAM_SET_CRAWLSPACE: u16 = 30;
/// `CAM_SET_TOWER_CLIMB`: the spiral floor around Saria's house (spot04 bgcam 6). Its Normal row runs `Camera_Normal2`; the Z-parallel,
/// climb, ledge and charge rows are NORMAL0's (`sCamSetTowerClimbModes`).
pub const CAM_SET_TOWER_CLIMB: u16 = 18;

/// `Camera_ChangeDoorCam(camera, doorActor, bgCamIndex, 0, timer1, timer2, timer3)`: what an opening door asks of the camera. `yaw` is
/// the door actor's `shape.rot.y`; `bgcam` the transition side's bgCamIndex (-1: CAM_SET_DOORC, else that camera's own setting).
#[derive(Clone, Copy)]
pub struct DoorCam {
    pub yaw: i16,
    pub bgcam: i8,
    pub timers: [u8; 3],
}

/// The settings whose `sCameraSettings` flags carry 0x40000000: leaving them does not overwrite `prevSetting`.
#[inline(always)]
fn keeps_prev_setting(setting: u16) -> bool {
    matches!(setting, CAM_SET_DOORC | CAM_SET_CRAWLSPACE | CAM_SET_START0 | CAM_SET_START1)
}
/// Bits of the request word [`FollowCam::update`] takes above the setting (bits 0..7): the bgcam index (bits 8..13; `Camera_RequestBgCam`
/// passes the index, whose `BgCamFuncData` the start camera reads), `PLAYER_STATE1_29` (bit 14: the arrival walk) and, with the climb
/// camera built in, `PLAYER_STATE1_21` (bit 15).
pub const REQUEST_BGCAM_SHIFT: u16 = 8;
pub const REQUEST_ARRIVAL_WALK: u16 = 0x4000;

/// `BgCamFuncData.pos` of spot04's PIVOT_IN_FRONT camera (bgcam 4), cooked from the scene's camera list (`oot-extract --bgcam
/// --viewpoint-camera-index 4`): `Camera_Fixed4`'s `eyeTarget`. The only camera with that setting in the scenes the port loads.
static BALCONY_BGCAM: &[u8] = include_bytes!("../../data/scenes/spot04_balcony.bgcam");
/// `BgCamFuncData` of spot04's TOWER_CLIMB camera (bgcam 6, `--viewpoint-camera-index 6`): the axis `Camera_Normal2` keeps the eye
/// outside of, its rotation, field of view and flags. The only camera with that setting in the scenes the port loads.
static TOWER_BGCAM: &[u8; 20] = include_bytes!("../../data/scenes/spot04_tower.bgcam");

/// `sSetPivotInFrontAndFromSideModeNormalData`: `CAM_FUNCDATA_FIXD4(-40, 50, 80, 60, FIXED4_FLAG_2)`, scaled by `RELOAD_PARAMS`
/// (yOffset by `playerHeight * yNormal`, the next two by 0.01). FIXED4_FLAG_2 is set, so `func_80043B60` is not called.
const FIXD4_Y_OFFSET: i32 = -40;
const FIXD4_SPEED_TO_EYE: i32 = ONE / 2;
const FIXD4_FOLLOW: i32 = (8 * ONE) / 10;
const FIXD4_FOV: i32 = 60 * ONE;

/// `CAM_FUNCDATA_NORM1` as written in `z_camera_data.inc.c` (raw values; the
/// per-player-height scaling happens in [`Normal1Ro::from_data`]).
#[derive(Clone, Copy)]
struct Norm1Data {
    y_offset: i8,
    dist_min: u16,
    dist_max: u16,
    pitch_target_deg: u8,
    swing_update_rate: u8, // unk_0C
    unk_10: u8,
    unk_14_pct: u8, // scaled (/100)
    fov: u8,
    at_lerp_scale_max_pct: u8, // scaled (/100)
    slope_pitch_adj: bool,      // NORMAL1_FLAG_0
}

/// `sSetNormal0ModeNormalData`.
const NORMAL0_DATA: Norm1Data = Norm1Data {
    y_offset: -20,
    dist_min: 200,
    dist_max: 300,
    pitch_target_deg: 10,
    swing_update_rate: 12,
    unk_10: 10,
    unk_14_pct: 35,
    fov: 60,
    at_lerp_scale_max_pct: 60,
    slope_pitch_adj: true,
};

/// `sSetNormal1ModeNormalData`, including Hyrule Field.
const NORMAL1_DATA: Norm1Data = Norm1Data {
    y_offset: 0,
    dist_max: 400,
    unk_10: 20,
    unk_14_pct: 40,
    ..NORMAL0_DATA
};

/// `sSetNormal2and4ModeNormalData` disables the slope adjustment.
const NORMAL4_DATA: Norm1Data = Norm1Data {
    slope_pitch_adj: false,
    ..NORMAL0_DATA
};

/// `sSetDungeon0ModeNormalData`.
const DUNGEON0_DATA: Norm1Data = Norm1Data {
    y_offset: -10,
    dist_min: 150,
    dist_max: 250,
    pitch_target_deg: 5,
    swing_update_rate: 10,
    unk_10: 5,
    unk_14_pct: 30,
    fov: 60,
    at_lerp_scale_max_pct: 60,
    slope_pitch_adj: true,
};

/// `sSetDungeon1ModeNormalData`.
const DUNGEON1_DATA: Norm1Data = Norm1Data {
    y_offset: -40,
    dist_max: 150,
    pitch_target_deg: 0,
    ..DUNGEON0_DATA
};

/// `sSetDungeon2ModeNormalData` on the upper shelf after the Deku Tree crawlspace.
const DUNGEON2_DATA: Norm1Data = Norm1Data {
    y_offset: -20,
    dist_min: 350,
    dist_max: 350,
    pitch_target_deg: 20,
    swing_update_rate: 15,
    ..DUNGEON0_DATA
};

/// `sSetNormal3ModeNormalData` (`CAM_FUNCDATA_JUMP3`; Jump3's read-only fields are `Norm1Data`'s), run by the Normal1 code.
const NORMAL3_DATA: Norm1Data = Norm1Data {
    y_offset: -20,
    dist_min: 280,
    dist_max: 300,
    pitch_target_deg: 20,
    swing_update_rate: 15,
    unk_10: 5,
    unk_14_pct: 40,
    fov: 60,
    at_lerp_scale_max_pct: 100,
    slope_pitch_adj: false,
};

/// `Normal1ReadOnlyData` after the `RELOAD_PARAMS` scaling.
#[derive(Clone, Copy)]
struct Normal1Ro {
    y_offset: i32,   // Q12 units
    dist_min: i32,   // Q12 units
    dist_max: i32,   // Q12 units
    pitch_target: i16,
    unk_0c: i32,     // Q12
    unk_10: i32,     // Q12
    unk_14: i32,     // Q12
    fov_target: i32, // Q12 degrees
    at_lerp_scale_max: i32, // Q12
    slope_pitch_adj: bool,
}

impl Normal1Ro {
    /// `Camera_Normal1`'s parameter reload: `yNormal = 1 + CAM_YOFFSET_NORM -
    /// CAM_YOFFSET_NORM * (68 / playerHeight)`, `sp94 = yNormal *
    /// playerHeight * 0.01`, and the first three values scale by `sp94`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn from_data(d: &Norm1Data) -> Normal1Ro {
        let sp94 = CAMERA_PERCENT;
        Normal1Ro {
            y_offset: i32::from(d.y_offset) * sp94,
            dist_min: i32::from(d.dist_min) * sp94,
            dist_max: i32::from(d.dist_max) * sp94,
            pitch_target: deg_to_binang(i32::from(d.pitch_target_deg)),
            unk_0c: i32::from(d.swing_update_rate) * ONE,
            unk_10: i32::from(d.unk_10) * ONE,
            unk_14: (i32::from(d.unk_14_pct) * ONE) / 100,
            fov_target: i32::from(d.fov) * ONE,
            at_lerp_scale_max: (i32::from(d.at_lerp_scale_max_pct) * ONE) / 100,
            slope_pitch_adj: d.slope_pitch_adj,
        }
    }
}

/// A setting's `CAM_FUNCDATA_UNIQ1` row for CAM_MODE_LEDGE_HANG (`z`: CAM_MODE_Z_LEDGE_HANG), `z_camera_data.inc.c`: y offset and
/// distances in percent of the scaled player height, pitch in binangs, fov in degrees, the at step's cap in Q12. `None`: the
/// setting has no such mode.
#[cfg(feature = "climbcam")]
#[derive(Clone, Copy)]
struct Unique1Row {
    y_offset: i32,
    dist_min: i32,
    dist_max: i32,
    pitch: i16,
    fov: i32,
    at_lerp_scale_max: i32,
}

/// The ordinary Jump2 and Unique1 rows share the same distance band.
/// Z ledge hang uses the far endpoint for both bounds.
#[cfg(feature = "climbcam")]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
fn climb_distances(setting: u16) -> Option<(i32, i32)> {
    match setting {
        CAM_SET_NORMAL0 | CAM_SET_NORMAL3 | CAM_SET_NORMAL4 | 7..=11 | CAM_SET_TOWER_CLIMB => Some((200, 300)),
        // Keep distance data here. A separate arm per setting makes LLVM
        // put a jump table of Unique1 overlay addresses in resident data.
        CAM_SET_NORMAL1..=CAM_SET_DUNGEON1 => {
            const BANDS: [(u16, u16); 3] = [(200, 400), (150, 250), (150, 150)];
            let (min, max) = BANDS[usize::from(setting - CAM_SET_NORMAL1)];
            Some((i32::from(min), i32::from(max)))
        }
        CAM_SET_DUNGEON2 => Some((350, 350)),
        _ => None,
    }
}

#[cfg(feature = "climbcam")]
fn unique1_row(setting: u16, z: bool) -> Option<Unique1Row> {
    let (min, max) = climb_distances(setting)?;
    let high = setting == CAM_SET_DUNGEON2;
    Some(if z {
        Unique1Row { y_offset: if high { -100 } else { -120 }, dist_min: max, dist_max: max,
            pitch: deg_to_binang(70), fov: 45, at_lerp_scale_max: ONE / 10 }
    } else {
        Unique1Row { y_offset: if high { -50 } else { -80 }, dist_min: min, dist_max: max,
            pitch: deg_to_binang(40), fov: 60, at_lerp_scale_max: ONE / 10 }
    })
}

// CAM_DEG_TO_BINANG rounds with +0.5 before truncating. The camera rows use whole degrees.
#[inline]
fn deg_to_binang(deg: i32) -> i16 {
    ((deg * 65535 + 180) / 360) as i16
}

/// `VecGeo`: spherical offset (r in Q8 units, pitch = elevation, yaw).
#[derive(Clone, Copy, Default)]
pub struct Geo {
    pub r: i32,
    pub pitch: i16,
    pub yaw: i16,
}

/// `OLib_Vec3fDiffToVecGeo(a, b)`: the geo of `b - a` (Q8 inputs).
pub fn geo_between(a: [i32; 3], b: [i32; 3]) -> Geo {
    let dx = (b[0] - a[0]) >> 8;
    let dy = (b[1] - a[1]) >> 8;
    let dz = (b[2] - a[2]) >> 8;
    geo_of(dx, dy, dz)
}

/// `OLib_Vec3fToVecGeo` on integer-unit deltas.
#[inline(never)] // resident: with the root out of line the Camera image took its own copy
pub fn geo_of(dx: i32, dy: i32, dz: i32) -> Geo {
    let dist_xz = fixed::hypot(dx, dz);
    let r = fixed::hypot(dist_xz, dy);
    // sph.pitch = atan2(distXZ, y) from +Y (polar); geo.pitch = 0x3FFF - polar
    // = the elevation Math_Atan2S(distXZ, y) gives directly.
    let pitch = if dist_xz == 0 && dy == 0 {
        0
    } else {
        fixed::atan2s(dist_xz, dy)
    };
    let yaw = if dx == 0 && dz == 0 {
        0
    } else {
        fixed::yaw_of(dx, dz)
    };
    Geo {
        r: r << 8,
        pitch,
        yaw,
    }
}

/// `Camera_AddVecGeoToVec3f`: `a + OLib_VecGeoToVec3f(geo)` (Q8).
pub fn add_geo(a: [i32; 3], g: &Geo) -> [i32; 3] {
    // v = (r cosP sinY, r sinP, r cosP cosY)
    let cp = fixed::cos(g.pitch);
    let sp = fixed::sin(g.pitch);
    let cy = fixed::cos(g.yaw);
    let sy = fixed::sin(g.yaw);
    let r = g.r;
    [
        a[0] + fixed::mul(fixed::mul(r, cp), sy),
        a[1] + fixed::mul(r, sp),
        a[2] + fixed::mul(fixed::mul(r, cp), cy),
    ]
}

/// `Camera_LERPCeilF`: `cur + (target - cur) * step_scale`, snapping to
/// `target` within `min_diff` (all Q12).
#[inline(never)]
#[optimize(size)]
pub fn lerp_ceil(target: i32, cur: i32, step_scale: i32, min_diff: i32) -> i32 {
    let diff = target - cur;
    if diff.abs() >= min_diff {
        cur + fixed::mul(diff, step_scale)
    } else {
        target
    }
}

/// `Camera_LERPCeilS` (`step_scale` Q12, `min_diff` binang).
pub fn lerp_ceil_s(target: i16, cur: i16, step_scale: i32, min_diff: i16) -> i16 {
    crate::focus_camera::lerp_angle(target, cur, crate::nf::S(step_scale), min_diff)
}

/// `Camera_InterpolateCurve(a, b)` (Q12).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
pub fn interpolate_curve(a: i32, b: i32) -> i32 {
    let t = (4 * ONE) / 10; // 0.4
    let abs_b = b.abs();
    if a < abs_b {
        return ONE;
    }
    let t2 = ONE - t; // 0.6
    let a_t2 = fixed::mul(a, t2);
    if a_t2 > abs_b {
        // t3 = b^2 * 0.6; t4 = (a * 0.6)^2
        let t3 = fixed::mul(fixed::mul(b, b), t2);
        let t4 = fixed::mul(a_t2, a_t2);
        if t4 == 0 {
            return 0;
        }
        fixed::div(t3, t4)
    } else {
        // t3 = (a - |b|)^2 * 0.4; t4 = (0.4 a)^2
        let d = a - abs_b;
        let t3 = fixed::mul(fixed::mul(d, d), t);
        let a_t = fixed::mul(t, a);
        let t4 = fixed::mul(a_t, a_t);
        if t4 == 0 {
            return ONE;
        }
        ONE - fixed::div(t3, t4)
    }
}

/// `OLib_ClampMaxDist`.
#[inline]
fn clamp_max(v: i32, max: i32) -> i32 {
    if v > max {
        max
    } else {
        v
    }
}

/// `CamColChk`: the result of a camera collision probe.
#[derive(Clone, Copy)]
struct ColChk {
    pos: [i32; 3], // Q8
    norm: [i32; 3], // Q12 unit
    poly: Option<u16>,
    geo_norm: Geo,
}

/// `SwingAnimation` (Normal1's `rwData.swing`).
#[derive(Clone, Copy, Default)]
struct Swing {
    unk_14: i16,
    unk_16: i16,
    unk_18: i16,
    swing_update_rate: i32, // Q12
    swing_update_rate_timer: i32,
    at_eye_poly: Option<u16>,
}

/// `Normal1ReadWriteData`.
#[derive(Clone, Copy, Default)]
struct Normal1Rw {
    swing: Swing,
    unk_20: i32, // Q12 (last xzSpeed)
    swing_yaw_target: i16,
    unk_28: i32,
    slope_pitch_adj: i16,
    start_swing_timer: i32,
}

/// `Parallel1ReadWriteData` (the subset the Z swing uses).
#[derive(Clone, Copy, Default)]
struct Parallel1Rw {
    anim_timer: i32,
    yaw_target: i16,
    slope_pitch_adj: i16, // unk_10
}

/// Which camera function is active (`CAM_MODE_NORMAL` vs `CAM_MODE_Z_PARALLEL`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    ZParallel,
    /// `CAM_MODE_WALL_CLIMB` (`PLAYER_STATE1_21`, a ladder or vine climb): `Camera_Jump2`.
    #[cfg(feature = "climbcam")]
    WallClimb { z: bool },
    /// `CAM_MODE_LEDGE_HANG` (`PLAYER_STATE1_13 | 14`: a ledge climb or hang), or with Z `CAM_MODE_Z_LEDGE_HANG`: `Camera_Unique1`.
    #[cfg(feature = "climbcam")]
    LedgeHang { z: bool },
    /// `CAM_MODE_CHARGE` (`PLAYER_STATE1_CHARGING_SPIN_ATTACK` with no focus actor): `Camera_Battle4`.
    Charge,
}

/// `Unique1ReadWriteData`.
#[cfg(feature = "climbcam")]
#[derive(Clone, Copy, Default)]
struct Unique1Rw {
    yaw_target: i16,
    yaw_target_adj: i16,
    timer: i16,
}

/// `Unique0ReadWriteData`: the start camera's timer and where Link stood when it last held (Q8).
#[cfg(feature = "startcam")]
#[derive(Clone, Copy, Default)]
struct Unique0Rw {
    anim_timer: i32,
    initial_pos: [i32; 3],
}

/// `Special9ReadWriteData` + `DoorParams`: the door's yaw and three timers, the yaw the camera turns to, and whether the door row's
/// interface (letterbox large, no HUD) is up.
#[cfg(feature = "doorcam")]
#[derive(Clone, Copy, Default)]
struct Special9Rw {
    target_yaw: i16,
    door_yaw: i16,
    timers: [i32; 3],
    ui: bool,
}

/// `Subj4ReadWriteData`: the crawl line (`crawlspaceLine`: a point, Q8, and the direction into the crawlspace, whole units), the yaw
/// along it, the zoom timer and the eye's bob phase. The crawl sound the N64 plays from here is not cooked.
#[cfg(feature = "crawlcam")]
#[derive(Clone, Copy, Default)]
struct Subj4Rw {
    point: [i32; 3],
    dir: [i32; 3],
    forward_yaw: i16,
    zoom_timer: i32,
    eye_lerp_phase: u16,
}

/// `Jump2ReadWriteData`.
#[cfg(feature = "climbcam")]
#[derive(Clone, Copy, Default)]
struct Jump2Rw {
    floor_y: i32, // Q8
    yaw_target: i16,
    anim_timer: i32,
    at_y_offset: i32, // Q12 units, taken at the reload (its sign follows the climb direction then)
}

pub struct FollowCam {
    pub eye: [i32; 3],      // Q8
    pub at: [i32; 3],       // Q8
    pub eye_next: [i32; 3], // Q8
    /// `camera->playerPosRot` (Q8 pos + shape yaw) from the last tick.
    player_pos: [i32; 3],
    player_yaw: i16,
    player_ground_y: i32, // Q8
    floor_norm: [i32; 3], // Q12 unit
    xz_speed: i32,        // Q12
    speed_ratio: i32,     // Q12
    player_to_at_offset: [i32; 3], // Q8
    pub dist: i32,        // Q12 units
    pub fov: i32,         // Q12 degrees
    pub(crate) roll: i16,
    pub owl: bool,
    /// `camera->inputDir` (the yaw player movement is relative to).
    pub input_dir_yaw: i16,
    pub input_dir_pitch: i16,
    /// Current Modern right stick, centered on Classic and digital pads.
    pub orbit: [u8; 2],
    r_update_rate_inv: i32,
    yaw_update_rate_inv: i32,
    pitch_update_rate_inv: i32,
    xz_offset_update_rate: i32,
    y_offset_update_rate: i32,
    fov_update_rate: i32,
    at_lerp_step_scale: i32,
    anim_state: i32,
    setting: u16,
    ro: Normal1Ro,
    rw: Normal1Rw,
    para: Parallel1Rw,
    #[cfg(feature = "climbcam")]
    jump2: Jump2Rw,
    #[cfg(feature = "climbcam")]
    uniq1: Unique1Rw,
    /// Set by the caller before each update: Link is in `PLAYER_STATE1_13 | 14` ([`crate::player::Player::is_ledge_hang_state`]),
    /// and his waist from the last draw (Q8, `bodyPartsPos[PLAYER_BODYPART_WAIST]`).
    #[cfg(feature = "climbcam")]
    pub ledge_hang: bool,
    #[cfg(feature = "climbcam")]
    pub waist: [i32; 3],
    /// Set by the caller before each update: `PLAYER_STATE1_CHARGING_SPIN_ATTACK` after this tick's action
    /// (`Player_UpdateCamAndSeqModes` asks for `CAM_MODE_CHARGE`), and `Battle4ReadWriteData.animTimer`.
    pub charging: bool,
    /// `PLAYER_STATE1_18`: Link is in a jump (an auto-jump off a ledge, a hop, a jump slash), set by the game before each update.
    pub jumping: bool,
    /// `PLAYER_STATE1_19`. Free fall latches across the last 100 units of a drop.
    pub free_fall: bool,
    /// Height Link last stood at (Q8), shared by Normal2 and Jump1.
    jump_y: i32,
    /// Selected air row. Tower jumps keep their Normal2 implementation.
    jump_row: bool,
    fall_row: bool,
    charge_timer: u8,
    /// The charge and tower rows' `at`-to-eye offset of the last update: the original reads it back from its float `at` and `eye` before
    /// it moves `at`, which whole-unit deltas would round away (a fiftieth of the remaining distance a tick, a held pitch).
    held_geo: Geo,
    #[cfg(feature = "startcam")]
    uniq0: Unique0Rw,
    #[cfg(feature = "doorcam")]
    spec9: Special9Rw,
    #[cfg(feature = "crawlcam")]
    subj4: Subj4Rw,
    /// `camera->prevSetting`, `camera->bgCamIndex` and `!(stateFlags & CAM_STATE_CHECK_BG)` (the start and door cameras ignore the floor's
    /// settings).
    #[cfg(any(feature = "startcam", feature = "doorcam"))]
    prev_setting: u16,
    #[cfg(feature = "startcam")]
    bgcam: u16,
    #[cfg(any(feature = "startcam", feature = "doorcam"))]
    bg_settings_off: bool,
    /// A door's `Camera_ChangeDoorCam`, taken by the next [`FollowCam::update`].
    pub door: Option<DoorCam>,
    /// A one-point cutscene's sub camera (`CAM_SET_CS_C`): while it runs the main camera is frozen and the view is the sub camera's.
    #[cfg(feature = "onepointcam")]
    pub onepoint: Option<crate::onepoint::OnePoint>,
    /// `Play_Init`'s `Camera_RequestBgCam(startBgCamIndex)`: the spawn's setting and bgcam (the request word's low 14 bits), set on the
    /// arrival's fresh camera and taken by the next [`FollowCam::update`] in place of that tick's floor request.
    pub start_request: u16,
    /// `Camera_Subj4` moves Link onto the crawl line (Q8, y on the floor) and turns him along it: the main loop applies it after the update.
    pub crawl_snap: Option<([i32; 3], i16)>,
    /// `camera->playerPosDelta.y` (Q8) of the last tick.
    pos_delta_y: i32,
    mode: Mode,
    /// `Camera_GetPitchAdjFromFloorHeightDiffs` statics.
    floor_y_near: i32, // Q8
    floor_y_far: i32,  // Q8
    far_chk: ColChk,
    frames: u32,
    /// `Camera_KeepOn3`'s state (the talk camera runs in the focused camera's phase).
    pub talk: crate::talk_camera::Talk,
    /// The camera rows' interface field: the letterbox and the HUD's button alphas.
    pub interface: crate::talk_camera::Interface,
    /// The quake on this camera ([`FollowCam::request_quake`]) and the eye and at offset it gives the view (Q8, y only).
    quake: Quake,
    quake_y: i32,
    /// Obj_Lift's type-1 quake runs independently of the damped type-3 request.
    lift_timer: u8,
    lift_y: i8,
    /// `gSaveContext.health`, set by the caller before each update (Camera_Normal1's low-health wiggle and narrower view).
    pub health: u16,
    /// `Rand_ZeroOne`'s seed for the wiggle.
    wiggle_seed: u32,
}

/// A `QUAKE_TYPE_3` request (`z_quake.c`), used for: `Player_RequestQuake` (a fall that hurts) and
/// `Actor_RequestQuake` (Gohma), both with a y perturbation alone. One slot: a new request replaces the one running (the
/// original keeps four and takes, per axis, the largest offset).
#[derive(Clone, Copy, Default)]
struct Quake {
    speed: i16,
    y: i16,
    timer: i16,
    duration: i16,
}

/// [`FollowCam::first_person`] ran last: the mode that takes over starts afresh, looking at a point 12.5 units in front of the eye
/// (Subj3's eyeDist is 14) where the aim's own `at` stands 100 units off.
const FIRST_PERSON: i32 = 30;

impl FollowCam {
    /// `Quake_Request(camera, QUAKE_TYPE_3)`, `Quake_SetSpeed(speed)`, `Quake_SetPerturbations(y, 0, 0, 0)`,
    /// `Quake_SetDuration(duration)`.
    pub fn request_quake(&mut self, speed: i16, y: i16, duration: i16) {
        self.quake = Quake { speed, y, timer: duration, duration };
    }

    /// ObjLift_Wait requests an undamped, screen-relative y quake at speed 10000.
    #[inline(always)]
    pub fn request_lift_quake(&mut self) {
        self.lift_timer = crate::room_actors::Lift::SHAKE_TICKS as u8;
    }

    /// `Quake_Update` as `Camera_Update` runs it: `Quake_CallbackType3` gives `sin(speed * timer) * timer / duration`, which
    /// `Quake_UpdateShakeInfo` (not relative to the screen, x 0) turns into an eye and at offset of `y` times it, straight up;
    /// the request ends, unapplied, on the update its timer reaches 0.
    #[inline(always)] // Keep both quake updates inside the camera overlay.
    fn quake_tick(&mut self) {
        // Quake_CallbackType1 samples before decrement. Quake_Update discards
        // the final sample. The random horizontal component has zero amplitude.
        self.lift_y = 0;
        if self.lift_timer != 0 {
            let phase = i16::from(self.lift_timer).wrapping_mul(10000);
            self.lift_timer -= 1;
            if self.lift_timer != 0 {
                self.lift_y = ((fixed::sin(phase) * 2 + ONE / 2) >> 12) as i8;
            }
        }
        let q = &mut self.quake;
        self.quake_y = 0;
        if q.timer > 0 {
            let s = fixed::sin(q.speed.wrapping_mul(q.timer));
            let y = (i32::from(q.y) << 8) * s / ONE * i32::from(q.timer) / i32::from(q.duration.max(1));
            q.timer -= 1;
            if q.timer > 0 {
                self.quake_y = y;
            }
        }
    }

    /// Copy the live numeric camera fields for native KeepOn/Battle mode change.
    /// Conversion occurs only at the existing fixed-point renderer boundary.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
    pub fn focus_state(&self)->crate::focus_camera::Camera {
        use crate::nf::{S,W,w3};
        crate::focus_camera::Camera {
            eye:w3(self.eye),eye_next:w3(self.eye_next),
            at:w3(self.at),player_to_at:w3(self.player_to_at_offset),
            xz_rate:S(self.xz_offset_update_rate),y_rate:S(self.y_offset_update_rate),
            fov:S(self.fov),at_lerp:S(self.at_lerp_step_scale),
            // `dist` is a Q12 length; the focus camera keeps lengths in Q8.
            distance:W((self.dist+8)>>4),radius_rate_inverse:S(self.r_update_rate_inv),
            fov_rate:S(self.fov_update_rate),roll:self.roll,
            input_pitch:self.input_dir_pitch,input_yaw:self.input_dir_yaw,
        }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
    pub fn apply_focus_state(&mut self,state:&crate::focus_camera::Camera,player:crate::focus_camera::PlayerFrame){
        use crate::nf::raw3;
        self.eye=raw3(state.eye);self.eye_next=raw3(state.eye_next);
        self.at=raw3(state.at);self.player_to_at_offset=raw3(state.player_to_at);
        self.xz_offset_update_rate=state.xz_rate.0;self.y_offset_update_rate=state.y_rate.0;
        self.fov=state.fov.0;self.at_lerp_step_scale=state.at_lerp.0;
        self.dist=state.distance.0<<4;self.r_update_rate_inv=state.radius_rate_inverse.0;
        self.fov_update_rate=state.fov_rate.0;self.roll=state.roll;
        self.input_dir_pitch=state.input_pitch;self.input_dir_yaw=state.input_yaw;
        self.player_pos=raw3(player.position);self.player_yaw=player.shape_yaw;
        self.player_ground_y=player.ground_y.0;
        self.floor_norm=player.floor_normal.map(|n|n.0);
        // Returning from focused mode must reload the original Normal/Parallel
        // private mode data even when its prior enum value matches.
        self.anim_state=0;
    }
    /// The item camera hands the view back (`Camera_KeepOn4` finishing: `Camera_RequestSettingImpl(prevSetting)`, whose `Camera_CopyDataToRegs` sets
    /// `animState = 0`): the next [`FollowCam::update`] re-initialises the swing state, so the camera holds still for the start-swing timer before it
    /// swings round behind Link, instead of carrying the state it had when the chest was opened.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    pub fn resume_after_item(&mut self, eye: [i32; 3], at: [i32; 3]) {
        self.eye = eye;
        self.eye_next = eye;
        self.at = at;
        self.anim_state = 0;
    }
    /// `Camera_Subj3` while Link aims or looks from his eyes (the Play loop writes `eye` and `at` after this): the view narrows to 45 degrees
    /// and the state Normal1 takes over from is the original's, `dist` at eyeNextDist (50) and `rUpdateRateInv` 1, so that the camera draws back
    /// from behind his head instead of from the point he looked at, through it.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn first_person(&mut self, letterbox: u8) {
        self.dist = 50 * ONE;
        self.r_update_rate_inv = ONE;
        self.at_lerp_step_scale = 0;
        self.roll = 0;
        self.fov = lerp_ceil(45 * ONE, self.fov, ONE / 4, ONE);
        self.anim_state = FIRST_PERSON;
        self.interface.step(letterbox, false);
    }
    /// `Camera_Init` + `Camera_InitDataUsingPlayer`: 180 units behind the
    /// player, 10 degrees up, aimed at `pos + (0, playerHeight, 0)`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[optimize(size)]
    pub fn new(player_pos_units: [i32; 3], player_yaw: i16) -> FollowCam {
        // A one-point shot asked before this camera existed belongs to the play state it was asked in.
        #[cfg(feature = "onepointcam")]
        crate::onepoint::clear();
        let pos = [player_pos_units[0] << 8, player_pos_units[1] << 8, player_pos_units[2] << 8];
        let at = [pos[0], pos[1] + (PLAYER_HEIGHT << 8), pos[2]];
        let geo = Geo {
            r: 180 << 8,
            pitch: 0x71C,
            yaw: player_yaw.wrapping_sub(0x7FFF),
        };
        let eye = add_geo(at, &geo);
        FollowCam {
            eye,
            at,
            eye_next: eye,
            player_pos: pos,
            player_yaw,
            player_ground_y: pos[1],
            floor_norm: [0, ONE, 0],
            xz_speed: 0,
            speed_ratio: 0,
            player_to_at_offset: [0, PLAYER_HEIGHT << 8, 0],
            dist: 180 * ONE,
            fov: 60 * ONE,
            roll: 0, owl: false,
            input_dir_yaw: player_yaw,
            input_dir_pitch: 0x71C,
            orbit: [128; 2],
            r_update_rate_inv: 10 * ONE,
            yaw_update_rate_inv: 10 * ONE,
            pitch_update_rate_inv: CAM_PITCH_UPDATE_RATE_INV,
            xz_offset_update_rate: CAM_XZ_OFFSET_UPDATE_RATE,
            y_offset_update_rate: CAM_Y_OFFSET_UPDATE_RATE,
            fov_update_rate: CAM_FOV_UPDATE_RATE,
            at_lerp_step_scale: ONE,
            anim_state: 0,
            setting: CAM_SET_NORMAL0,
            ro: Normal1Ro::from_data(&NORMAL0_DATA),
            rw: Normal1Rw::default(),
            para: Parallel1Rw::default(),
            #[cfg(feature = "climbcam")]
            jump2: Jump2Rw::default(),
            #[cfg(feature = "climbcam")]
            uniq1: Unique1Rw::default(),
            #[cfg(feature = "climbcam")]
            ledge_hang: false,
            #[cfg(feature = "climbcam")]
            waist: pos,
            charging: false,
            jumping: false,
            jump_y: 0,
            jump_row: false,
            free_fall: false,
            fall_row: false,
            charge_timer: 0,
            held_geo: Geo { r: 0, pitch: 0, yaw: 0 },
            #[cfg(feature = "startcam")]
            uniq0: Unique0Rw::default(),
            #[cfg(feature = "doorcam")]
            spec9: Special9Rw::default(),
            #[cfg(feature = "crawlcam")]
            subj4: Subj4Rw::default(),
            #[cfg(any(feature = "startcam", feature = "doorcam"))]
            prev_setting: CAM_SET_NORMAL0,
            #[cfg(feature = "startcam")]
            bgcam: 0,
            #[cfg(any(feature = "startcam", feature = "doorcam"))]
            bg_settings_off: false,
            door: None,
            #[cfg(feature = "onepointcam")]
            onepoint: None,
            start_request: 0,
            crawl_snap: None,
            pos_delta_y: 0,
            mode: Mode::Normal,
            floor_y_near: pos[1],
            floor_y_far: pos[1],
            far_chk: ColChk {
                pos,
                norm: [0, 0, 0],
                poly: None,
                geo_norm: Geo::default(),
            },
            frames: 0,
            talk: crate::talk_camera::Talk::new(),
            interface: crate::talk_camera::Interface::new(),
            quake: Quake { speed: 0, y: 0, timer: 0, duration: 0 },
            quake_y: 0,
            lift_timer: 0,
            lift_y: 0,
            health: 0x30,
            wiggle_seed: 1,
        }
    }

    /// `Camera_RequestBgCam` / `Camera_RequestSettingImpl`: a floor poly's
    /// camera setting. `CAM_SET_NONE` and unknown settings keep the current
    /// data (illegal / unported settings, see the module docs).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn request_setting(&mut self, setting: u16) {
        if setting == self.setting {
            return;
        }
        // The start, door and crawlspace cameras keep the Normal1 data of the setting they hand back to (`camera->prevSetting`, which
        // `Camera_RequestSettingImpl` leaves alone when the current setting is one of them).
        if (cfg!(feature = "startcam") && matches!(setting, CAM_SET_START0 | CAM_SET_START1))
            || (cfg!(feature = "doorcam") && setting == CAM_SET_DOORC)
            || (cfg!(feature = "crawlcam") && setting == CAM_SET_CRAWLSPACE)
        {
            #[cfg(any(feature = "startcam", feature = "doorcam"))]
            if !keeps_prev_setting(self.setting) {
                self.prev_setting = self.setting;
            }
            self.setting = setting;
            self.anim_state = 0;
            return;
        }
        let data = match setting {
            // PIVOT_IN_FRONT: only the Normal mode's function changes (Camera_Fixed4, which reads no Normal1 data); its other rows are NORMAL0's.
            // TOWER_CLIMB likewise (Camera_Normal2 reads its own row).
            CAM_SET_NORMAL0 | CAM_SET_PIVOT_IN_FRONT | CAM_SET_TOWER_CLIMB => &NORMAL0_DATA,
            CAM_SET_NORMAL1 => &NORMAL1_DATA,
            CAM_SET_NORMAL4 => &NORMAL4_DATA,
            CAM_SET_DUNGEON1 => &DUNGEON1_DATA,
            CAM_SET_DUNGEON0 => &DUNGEON0_DATA,
            CAM_SET_DUNGEON2 => &DUNGEON2_DATA,
            CAM_SET_NORMAL3 | CAM_SET_PIVOT_WATER_SURFACE => &NORMAL3_DATA,
            _ => return,
        };
        self.setting = setting;
        self.ro = Normal1Ro::from_data(data);
        // Camera_CopyDataToRegs -> animState = 0 (re-init the rw data).
        self.anim_state = 0;
    }

    /// `Camera_Update` (the player-tracking half) + the active camera function.
    /// `z_held` is the Z (L1) button: `CAM_MODE_Z_PARALLEL` while held with no
    /// lock-on target.
    ///
    /// `player_floor` is the player's own floor probe result this tick
    /// (`actor.floorHeight` / `floorPoly` from `BgCheck_EntityRaycastDown5`);
    /// `Camera_Update` re-raycasts from `pos + playerHeight` to the same floor,
    /// so the port shares the result instead of scanning the mesh twice.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    pub fn update(
        &mut self,
        player_pos_units: [i32; 3],
        player_yaw: i16,
        player_floor: Option<(i32, u16)>,
        z_held: bool,
        col: Option<&Col>,
        request: u16,
    ) {
        #[cfg(feature = "onepointcam")]
        if self.onepoint_update(col, player_pos_units, player_yaw) {
            return;
        }
        // The arrival's start request stands in for the floor's of the first update that runs: the camera does not run while the scene
        // change owns the frame, and every Player update before it writes its own floor request.
        let request = match core::mem::take(&mut self.start_request) { 0 => request, start => (request & !0x3FFF) | start };
        // With the climb camera built in, bit 15 of the request carries PLAYER_STATE1_21 (Link climbs).
        #[cfg(feature = "climbcam")]
        let (climbing, request) = (request & 0x8000 != 0, request & 0x7FFF);
        #[cfg(feature = "startcam")]
        let (walking_in, request) = {
            let bgcam = (request >> REQUEST_BGCAM_SHIFT) & 0x3F;
            if matches!(request & 0xFF, CAM_SET_START0 | CAM_SET_START1) {
                self.bgcam = bgcam;
            }
            (request & REQUEST_ARRIVAL_WALK != 0, request & 0xFF)
        };
        #[cfg(not(feature = "startcam"))]
        let request = request & 0xFF;
        self.frames = self.frames.wrapping_add(1);
        if self.anim_state == FIRST_PERSON {
            self.anim_state = 0;
            self.eye_next = self.eye;
            for k in 0..3 {
                self.at[k] = self.eye[k] + ((self.at[k] - self.eye[k]) >> 3);
                self.player_to_at_offset[k] = self.at[k] - self.player_pos[k];
            }
        }
        let cur = [player_pos_units[0] << 8, player_pos_units[1] << 8, player_pos_units[2] << 8];

        // xzSpeed = OLib_Vec3fDistXZ(cur, playerPosRot.pos); speedRatio =
        // clamp(xzSpeed / (runSpeedLimit * 1.5), 1).
        let dx = (cur[0] - self.player_pos[0]) >> 4; // Q4
        let dz = (cur[2] - self.player_pos[2]) >> 4;
        self.xz_speed = fixed::hypot(dx, dz) << 8; // Q4 -> Q12
        let denom = fixed::mul(RUN_SPEED_LIMIT, CAM_GLOBAL_8);
        self.speed_ratio = clamp_max(fixed::div(self.xz_speed, denom), ONE);
        self.pos_delta_y = cur[1] - self.player_pos[1];
        self.player_pos = cur;
        self.player_yaw = player_yaw;

        // playerGroundY + floorNorm from a raycast at pos + playerHeight
        // (BgCheck_EntityRaycastDown5), and the floor's camera setting
        // (Camera_GetBgCamIndex path, only while on that floor).
        if let Some(c) = col {
            match player_floor {
                Some((fy, poly)) => {
                    let n = c.normal(poly);
                    self.floor_norm = [n[0] >> 3, n[1] >> 3, n[2] >> 3]; // Q15 -> Q12
                    self.player_ground_y = fy << 8;
                }
                None => {
                    self.floor_norm = [0, ONE, 0];
                }
            }
        }

        // Camera_Update changes the setting from the floor only while CAM_STATE_CHECK_BG is set (a start or door camera clears it).
        #[cfg(any(feature = "startcam", feature = "doorcam"))]
        let request = if self.bg_settings_off && !(cfg!(feature = "startcam") && matches!(request, CAM_SET_START0 | CAM_SET_START1)) {
            0
        } else {
            request
        };
        if request != 0 {
            self.request_setting(request);
        }
        // An opening door's Camera_ChangeDoorCam (its actor update runs before Camera_Update; the door setting's priority keeps the
        // floor's request of the same frame out).
        #[cfg(feature = "doorcam")]
        if let Some(door) = self.door.take() {
            self.change_door_cam(door, col);
        }

        // Z ends a start camera's shot (CAMERA_CHECK_BTN(BTN_Z) in Camera_Unique0) before the mode follows it.
        #[cfg(feature = "startcam")]
        if z_held && self.start_shot() {
            self.start_hand_back();
        }
        // Camera_RequestMode: Z with no target -> Z_PARALLEL; release -> NORMAL.
        // Player_UpdateCamAndSeqModes: climbing (PLAYER_STATE1_21) asks for CAM_MODE_WALL_CLIMB (with Z held CAM_MODE_Z_WALL_CLIMB,
        // which reloads the Jump2 distance and yaw restrictions).
        // The ledge states come first (PLAYER_STATE1_13 | 14, Z held: CAM_MODE_Z_LEDGE_HANG); Camera_CheckValidMode keeps the mode
        // where the setting has no such row (only the NORMAL, DUNGEON and boss settings do).
        #[cfg(feature = "climbcam")]
        let want = if self.ledge_hang && climb_distances(self.setting).is_some() {
            Mode::LedgeHang { z: z_held }
        } else if climbing {
            Mode::WallClimb { z: z_held }
        } else if z_held {
            Mode::ZParallel
        } else {
            Mode::Normal
        };
        #[cfg(not(feature = "climbcam"))]
        let want = if z_held { Mode::ZParallel } else { Mode::Normal };
        // Player_UpdateCamAndSeqModes asks for CAM_MODE_CHARGE ahead of the ledge, parallel and climb modes. The start, door and
        // crawlspace settings have no such row (Camera_RequestModeImpl refuses it and the mode asked before stays).
        let want = if self.charging && !keeps_prev_setting(self.setting) { Mode::Charge } else { want };
        // Camera_CheckValidMode: the crawlspace setting has its Normal row only.
        let want = if cfg!(feature = "crawlcam") && self.setting == CAM_SET_CRAWLSPACE { Mode::Normal } else { want };
        // Player_UpdateCamAndSeqModes requests jump after charge, climbing and Z modes.
        let air_row = want == Mode::Normal && matches!(self.setting,
            CAM_SET_NORMAL0..=CAM_SET_NORMAL3 | 7..=11 | CAM_SET_TOWER_CLIMB | CAM_SET_DUNGEON2 | CAM_SET_NORMAL4);
        let jump = air_row && self.jumping;
        let fall = air_row && !jump && self.free_fall;
        if want != self.mode || jump != self.jump_row || fall != self.fall_row {
            self.mode = want;
            self.jump_row = jump;
            self.fall_row = fall;
            self.anim_state = 0;
        }

        self.talk.active = false;
        #[allow(unused_mut)]
        let mut door_ui = false;
        match self.mode {
            Mode::Normal | Mode::ZParallel if self.setting == CAM_SET_PIVOT_WATER_SURFACE => self.unique2(col, z_held),
            // The door setting's Normal and Z-parallel rows (sCamSetDoorCModes: CAM_FUNC_SPEC9; the Z row hands back once done).
            #[cfg(feature = "doorcam")]
            Mode::Normal | Mode::ZParallel if self.setting == CAM_SET_DOORC => door_ui = self.special9(col, z_held),
            // A crawlspace floor (sCamSetCrawlspaceModes: CAM_FUNC_SUBJ4).
            #[cfg(feature = "crawlcam")]
            Mode::Normal if self.setting == CAM_SET_CRAWLSPACE => {
                let poly = match player_floor { Some((_, poly)) => Some(poly), None => None };
                self.subj4(col, poly)
            }
            // The balcony's PIVOT_IN_FRONT setting (sCameraSettings: CAM_FUNC_FIXED4 for its NORMAL mode).
            Mode::Normal if self.setting == CAM_SET_PIVOT_IN_FRONT => self.fixed4(),
            #[cfg(feature = "startcam")]
            Mode::Normal if matches!(self.setting, CAM_SET_START0 | CAM_SET_START1) => self.unique0(col, walking_in, z_held),
            // The spiral around Saria's house (sCamSetTowerClimbModes: CAM_FUNC_NORM2 for its NORMAL mode).
            Mode::Normal if self.setting == CAM_SET_TOWER_CLIMB && !fall => self.normal2(col),
            Mode::Normal if jump || fall => self.jump1(col),
            Mode::Normal => self.normal1(col),
            Mode::ZParallel => self.parallel1(col),
            Mode::Charge => self.battle4(),
            #[cfg(feature = "climbcam")]
            Mode::WallClimb { z } => self.jump2(col, z),
            #[cfg(feature = "climbcam")]
            Mode::LedgeHang { z } => self.unique1(col, z),
        }
        // NORMAL0 and DUNGEON0 Normal rows: CAM_LETTERBOX_NONE; Z_PARALLEL: CAM_LETTERBOX_MEDIUM; the door rows until they finish:
        // CAM_LETTERBOX_LARGE and CAM_HUD_VISIBILITY_NOTHING_ALT (the HUD comes back as the row hands back).
        self.interface.step(
            if door_ui {
                crate::talk_camera::LETTERBOX_LARGE
            } else if self.mode == Mode::Charge {
                // CAM_LETTERBOX_IGNORE: the charge row leaves the letterbox where the row before it asked.
                self.interface.letterbox_target()
            } else if self.mode == Mode::ZParallel || self.z_climb() {
                crate::talk_camera::LETTERBOX_MEDIUM
            } else {
                crate::talk_camera::LETTERBOX_NONE
            },
            false,
        );
        #[cfg(feature = "doorcam")]
        if door_ui != self.spec9.ui {
            self.spec9.ui = door_ui;
            self.interface.hidden = door_ui;
        }
        self.quake_tick();
    }

    /// The balcony's PIVOT_IN_FRONT setting runs `Camera_Fixed4` ([`FollowCam::fixed4`]) instead of Normal1.
    pub fn pivot_in_front(&self) -> bool {
        self.setting == CAM_SET_PIVOT_IN_FRONT && self.mode == Mode::Normal
    }

    /// Trace helpers: the current at->eye pitch and the slope pitch adjustment.
    pub fn debug_pitches(&self) -> (i16, i16) {
        (geo_between(self.at, self.eye).pitch, self.rw.slope_pitch_adj)
    }

    /// Camera_Update uses the active camera's roll when building its up vector.
    /// Apply it to the level eye/at view, before the screen-space vertical lift.
    /// Out of line: once a frame, inlined at five sites (4.4 KB of resident text).
    #[inline(never)]
    pub fn view(&self) -> (Mat3I16, [i32; 3], u16) {
        // Camera_Update's view: eye and at moved by the quake's offset.
        let q4 = |p: [i32; 3]| [p[0] >> 4, (p[1] + self.quake_y) >> 4, p[2] >> 4];
        #[cfg(feature = "onepointcam")]
        let (eye, at, fov) = match &self.onepoint { Some(op) => (op.eye, op.at, op.fov), None => (self.eye, self.at, self.fov) };
        #[cfg(not(feature = "onepointcam"))]
        let (eye, at, fov) = (self.eye, self.at, self.fov);
        let mut view = titlecam::look_at(q4(eye), q4(at));
        #[cfg(feature = "onepointcam")]
        let roll = self.onepoint.as_ref().map_or(self.roll, |op| op.roll);
        #[cfg(not(feature = "onepointcam"))]
        let roll = self.roll;
        if roll != 0 { titlecam::apply_roll(&mut view, i32::from(roll)); }
        let (r, mut t) = view;
        // Raising eye and at along screen up adds to the screen-down translation.
        t[1] += i32::from(self.lift_y);
        (r, t, titlecam::proj_for_fov(fov))
    }

    /// Player_UpdateItems checks activeCamId == CAM_ID_MAIN. Even the 3010
    /// ladder shot that lets Link move owns a subcamera until it finishes.
    #[inline(always)]
    pub fn item_buttons_active(&self) -> bool {
        if self.owl { return false; }
        #[cfg(feature = "onepointcam")]
        return self.onepoint.is_none() && !crate::onepoint::queued();
        #[cfg(not(feature = "onepointcam"))]
        true
    }

    /// A one-point cutscene that halts Link (`Player_SetCsActionWithHaltedActors`) is running: his pad is held.
    #[inline(always)]
    pub fn onepoint_halts(&self) -> bool {
        if self.owl { return true; }
        #[cfg(feature = "onepointcam")]
        return self.onepoint.as_ref().is_some_and(|op| op.halts) || crate::onepoint::queued();
        #[cfg(not(feature = "onepointcam"))]
        false
    }

    /// An actor's `OnePointCutscene_Init` starts the sub camera from the view; while it runs the main camera does not update
    /// (`CAM_STAT_UNK3`). When it ends (`Camera_Finish`) the view is the main camera's again, or (action 18, `Camera_Copy`) the main
    /// camera takes the sub camera's eye, at and fov. Returns whether the sub camera owns this update.
    #[cfg(feature = "onepointcam")]
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    pub(crate) fn onepoint_update(&mut self, col: Option<&Col>, player_pos_units: [i32; 3], player_yaw: i16) -> bool {
        use crate::onepoint::{self as onept, OnePoint};
        let f = onept::Frame { player: [player_pos_units[0] << 8, player_pos_units[1] << 8, player_pos_units[2] << 8], yaw: player_yaw };
        if let Some(r) = onept::next(self.onepoint.as_ref().map(|o| (o.cs, o.cat))) {
            // The next shot starts from the main camera's view (frozen while the shots before it ran); an attention shot tests the line
            // from Link's head to its target first (Camera_Demo5's Camera_BGCheck).
            let head = [f.player[0], f.player[1] + (onept::HEAD << 8), f.player[2]];
            let blocked = r.cs == onept::CS_ATTENTION && self.item_eye_check(head, OnePoint::probe(&r, &f), col).1;
            // The camera phase leases the Door owner with the camera's where it is installed (the CAMERA_NORMAL call in main.rs).
            #[cfg(target_arch = "mips")]
            crate::scene_actors::calls::oot_door_call_run(crate::tree_door::Op::Shot {
                request: &r, frame: &f, view: &[self.eye, self.at], fov: self.fov, frames: self.frames, last: !onept::queued(), blocked, out: &mut self.onepoint,
            });
            #[cfg(not(target_arch = "mips"))]
            {
                self.onepoint = OnePoint::start(&r, &f, self.eye, self.at, self.fov, self.frames, !onept::queued(), blocked);
            }
        }
        let Some(mut shot) = self.onepoint.take() else { return false };
        self.frames = self.frames.wrapping_add(1);
        let (running, check) = shot.update(&f);
        if shot.cs == onept::CS_ENTRY_PAN {
            #[cfg(target_arch = "mips")]
            crate::scene_actors::calls::oot_door_call_run(crate::tree_door::Op::Pan(&mut shot));
            #[cfg(not(target_arch = "mips"))]
            shot.pan();
        }
        if check {
            shot.eye = self.item_eye_check(shot.at, shot.eye, col).0;
        }
        #[cfg(feature = "dekutest")]
        onept::record_pose(&shot, running);
        onept::set_halting((running && shot.halts) || onept::queued());
        if running {
            self.onepoint = Some(shot);
            // CAM_SET_CS_C: CAM_LETTERBOX_LARGE; OnePointCutscene_Init hides the HUD (HUD_VISIBILITY_NOTHING_ALT).
            self.interface.step(crate::talk_camera::LETTERBOX_LARGE, false);
            self.interface.hidden = true;
            return true;
        }
        if shot.copy_to_main {
            // Camera_Copy: at, eye and eyeNext, dist, fov; the setting's function starts afresh.
            self.at = shot.at;
            self.eye = shot.eye;
            self.eye_next = shot.eye;
            self.fov = shot.fov;
            self.roll = shot.roll;
            self.dist = geo_between(self.at, self.eye).r << 4;
        }
        if shot.last {
            // Camera_Finish: the main camera, the shot's parent, starts its setting's function afresh.
            self.anim_state = 0;
        }
        if onept::queued() {
            // The next shot of the chain starts on the next update; the main camera stays frozen, the letterbox and the hidden HUD stay.
            return true;
        }
        self.interface.hidden = false;
        false
    }

    /// Reuse the native background check for the chest's item camera.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    pub fn item_eye_check(&self, from: [i32; 3], eye: [i32; 3], col: Option<&Col>) -> ([i32; 3], bool) {
        let mut check = ColChk { pos: eye, norm: [0; 3], poly: None, geo_norm: Geo::default() };
        let hit = self.bg_check_info(from, &mut check, col) != 0;
        (check.pos, hit)
    }

    /// Camera_Unique2. The camera keeps its entry anchor at the surface and
    /// looks down after the swimmer. Z pulls the eye toward Link for a wide view.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn unique2(&mut self, col: Option<&Col>, z: bool) {
        if self.anim_state == 0 {
            self.anim_state = 1;
            self.r_update_rate_inv = CAM_GLOBAL_27 * ONE;
            self.yaw_update_rate_inv = CAM_GLOBAL_27 * ONE;
            self.pitch_update_rate_inv = CAM_GLOBAL_27 * ONE;
            self.xz_offset_update_rate = ONE / 1000;
            self.y_offset_update_rate = ONE / 1000;
            self.fov_update_rate = ONE / 1000;
        }
        let prev = self.at;
        let scale = fixed::mul(if z { ONE } else { self.speed_ratio }, 3 * ONE / 5);
        for k in [0, 2] {
            self.at[k] += fixed::mul(self.player_pos[k] - self.at[k], scale);
        }
        let offset = (if z { -30 } else { -40 }) * CAMERA_PERCENT;
        let y = self.player_pos[1] + (PLAYER_HEIGHT << 8) + (offset >> 4);
        self.at[1] += fixed::mul(y - self.at[1], 2 * ONE / 5);

        let dx = self.eye_next[0] - self.at[0];
        let dz = self.eye_next[2] - self.at[2];
        const NEAR: i32 = 60 << 8;
        if !z && dx.abs() < NEAR && dz.abs() < NEAR && dx * dx + dz * dz < NEAR * NEAR {
            let yaw = lerp_ceil_s(Self::parallel_ray(self.at, self.eye_next).yaw, Self::parallel_ray(prev, self.eye).yaw, ONE / 10, 10);
            self.eye = add_geo(self.at, &Geo { r: NEAR, pitch: 0, yaw });
            self.eye[1] = self.eye_next[1];
        } else {
            let target = if z {
                let mut dir = Self::parallel_ray(self.at, self.eye_next);
                dir.r = 45 << 8;
                add_geo(self.at, &dir)
            } else {
                self.eye_next
            };
            for k in 0..3 {
                self.eye[k] = lerp_ceil(target[k], self.eye[k], ONE / 4, 256 / 5);
            }
        }
        self.eye = self.item_eye_check(self.at, self.eye, col).0;
        self.dist = Self::parallel_ray(self.at, self.eye).r << 4;
        self.fov = lerp_ceil(if z { 100 * ONE } else { 60 * ONE }, self.fov, ONE / 5, ONE / 10);
        self.at_lerp_step_scale = self.clamp_lerp_scale(ONE);
    }

    // ── Camera_Jump2 ────────────────────────────────────────────────────────

    /// `Camera_Jump2` swings behind Link, allowing 20% slack around the
    /// setting's distance band. Holding Z tightens the yaw limit.
    #[cfg(feature = "climbcam")]
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn jump2(&mut self, col: Option<&Col>, z: bool) {
        let scale = CAMERA_SCALE;
        let (min, max) = climb_distances(self.setting).unwrap_or((200, 300));
        let min = if z && matches!(self.setting, CAM_SET_NORMAL1 | CAM_SET_DUNGEON0) { 250 } else { min };
        // All ratios are multiples of 50 percent.
        let min_dist = min * scale / 100;
        let max_dist = max * scale / 100;
        let yaw_limit: i16 = if z { 0xA } else { 0x2710 };
        let min_max_factor = ONE / 5;
        let at_eye_next = geo_between(self.at, self.eye_next);
        if self.anim_state == 0 {
            // RELOAD_PARAMS: the at offset is 10 units lower while Link climbs up, 10 higher while he climbs down.
            let sp90 = if self.pos_delta_y > 0 { -10 } else { 10 };
            let offset = match self.setting {
                CAM_SET_DUNGEON0 | CAM_SET_DUNGEON1 | CAM_SET_DUNGEON2 => -40,
                _ => -20,
            };
            self.jump2.at_y_offset = fixed::mul((sp90 + offset) * ONE / 100, scale);
            self.jump2.floor_y = col
                .and_then(|c| c.floor_y(self.player_pos[0] >> 8, self.player_pos[2] >> 8, self.player_pos[1] >> 8))
                .map_or(self.player_pos[1] - (1000 << 8), |y| y << 8);
            self.jump2.yaw_target = at_eye_next.yaw;
            self.jump2.anim_timer = CAM_DEFAULT_ANIM_TIME;
            self.anim_state = 1;
            self.at_lerp_step_scale = (4 * ONE) / 10;
        }
        let sp90 = fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_XZ, self.speed_ratio);
        let sp8c = fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_Y, self.speed_ratio);
        self.yaw_update_rate_inv = lerp_ceil(if z { 999 * ONE } else { 5 * ONE }, self.yaw_update_rate_inv, sp90, ONE / 10);
        self.xz_offset_update_rate = lerp_ceil(ONE / 20, self.xz_offset_update_rate, sp90, ONE / 10);
        self.y_offset_update_rate = lerp_ceil(CAM_Y_OFFSET_UPDATE_RATE, self.y_offset_update_rate, sp8c, ONE / 10);
        self.fov_update_rate = lerp_ceil(CAM_FOV_UPDATE_RATE, self.y_offset_update_rate, fixed::mul(self.speed_ratio, ONE / 20), ONE / 10);
        self.r_update_rate_inv = CAM_GLOBAL_27 * ONE;

        self.calc_at_default(&at_eye_next, self.jump2.at_y_offset, false);
        let mut adj = geo_between(self.at, self.eye);
        let far = (max_dist + fixed::mul(max_dist, min_max_factor)) >> 4;
        let near = (min_dist - fixed::mul(min_dist, min_max_factor)) >> 4;
        adj.r = adj.r.clamp(near, far);

        let behind = self.player_yaw.wrapping_sub(0x7FFF);
        let yaw_diff = behind.wrapping_sub(adj.yaw);
        if self.jump2.anim_timer != 0 {
            self.jump2.yaw_target = behind;
            self.jump2.anim_timer -= 1;
            adj.yaw = lerp_ceil_s(self.jump2.yaw_target, at_eye_next.yaw, ONE / 2, 0xA);
        } else if yaw_diff.unsigned_abs() > yaw_limit as u16 {
            // JUMP2_FLAG_1 narrows yawAdj. Camera_LERPFloorS does not round.
            let goal = if yaw_diff < 0 { behind.wrapping_add(yaw_limit) } else { behind.wrapping_sub(yaw_limit) };
            let diff = goal.wrapping_sub(at_eye_next.yaw) as i32;
            adj.yaw = if diff.abs() >= 0xA { at_eye_next.yaw.wrapping_add(((diff * (ONE / 10)) >> 12) as i16) } else { goal };
        } else {
            adj.yaw = lerp_ceil_s(adj.yaw, at_eye_next.yaw, ONE / 4, 0xA);
        }

        // The floor at the top of the climb: 25 units ahead, 2.2 player heights up.
        let ahead = [
            (self.player_pos[0] >> 8) + ((fixed::sin(self.player_yaw) * 25) >> 12),
            (self.player_pos[1] >> 8) + (PLAYER_HEIGHT * 22) / 10,
            (self.player_pos[2] >> 8) + ((fixed::cos(self.player_yaw) * 25) >> 12),
        ];
        let top = col.and_then(|c| c.floor_y(ahead[0], ahead[2], ahead[1]));
        let near_top = top.map_or(false, |y| (self.player_pos[1] >> 8) < y);
        if near_top || (self.player_pos[1] - self.jump2.floor_y) < (PLAYER_HEIGHT << 8) {
            self.pitch_update_rate_inv = lerp_ceil(20 * ONE, self.pitch_update_rate_inv, CAM_UPDATE_RATE_STEP_SCALE_Y, ONE / 10);
            self.r_update_rate_inv = lerp_ceil(20 * ONE, self.r_update_rate_inv, CAM_UPDATE_RATE_STEP_SCALE_Y, ONE / 10);
            adj.pitch = lerp_ceil_s(0x1F4, at_eye_next.pitch, fixed::div(ONE, self.pitch_update_rate_inv), 0xA);
        } else {
            self.pitch_update_rate_inv = 100 * ONE;
            self.r_update_rate_inv = 100 * ONE;
        }
        adj.pitch = adj.pitch.clamp(-0x2AF8, 0x2AF8);

        self.eye_next = add_geo(self.at, &adj);
        let (hit, blocked) = self.item_eye_check(self.at, self.eye_next, col);
        self.eye = if !blocked {
            self.eye_next
        } else if self.item_eye_check(self.at, add_geo(self.at, &Geo { r: adj.r, pitch: 0, yaw: adj.yaw }), col).1 {
            // A wall between at and the eye, and the level line at the same yaw is blocked too: the eye stops at the first hit.
            hit
        } else {
            // Otherwise the pitch eases to level (and the eye is checked once more).
            adj.pitch = lerp_ceil_s(0, adj.pitch, ONE / 5, 0xA);
            self.item_eye_check(self.at, add_geo(self.at, &adj), col).0
        };
        self.dist = adj.r << 4;
        self.fov = lerp_ceil(60 * ONE, self.fov, self.fov_update_rate, ONE);
        self.roll = lerp_ceil_s(0, self.roll, ONE / 2, 0xA);
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
    }

    /// The Z row of a climb or ledge camera is up (its letterbox is CAM_LETTERBOX_MEDIUM).
    fn z_climb(&self) -> bool {
        #[cfg(feature = "climbcam")]
        return matches!(self.mode, Mode::LedgeHang { z: true } | Mode::WallClimb { z: true });
        #[cfg(not(feature = "climbcam"))]
        false
    }

    // ── Camera_Unique1 (CAM_MODE_LEDGE_HANG) ────────────────────────────────

    /// `Camera_Unique1` (z_camera.c): the at point sinks to the setting's y offset (below the ledge) and the eye keeps its distance
    /// and, slowly, eases to the row's pitch; on entry the yaw target turns 3/4 of the way toward the side Link's waist hangs on when
    /// that is more than 0x3A98 from the view (over the first 4 updates), and the eye follows it in half steps while it is more than
    /// 10000 away. The row's `distMin..distMax` only sets `camera->dist`: the eye keeps the at-to-eye distance it had.
    #[cfg(feature = "climbcam")]
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn unique1(&mut self, col: Option<&Col>, z: bool) {
        let Some(row) = unique1_row(self.setting, z) else { return };
        let scale = CAMERA_SCALE;
        let y_offset = scale * row.y_offset / 100;
        let (dist_min, dist_max) = (scale * row.dist_min / 100, scale * row.dist_max / 100);
        let at_eye = geo_between(self.at, self.eye);
        let at_eye_next = geo_between(self.at, self.eye_next);
        if self.anim_state == 0 {
            self.player_to_at_offset[1] -= self.pos_delta_y;
            self.uniq1.yaw_target = at_eye_next.yaw;
            let waist_yaw = geo_between(self.player_pos, self.waist).yaw;
            self.uniq1.timer = CAM_DEFAULT_ANIM_TIME as i16;
            let d = waist_yaw.wrapping_sub(at_eye.yaw);
            self.uniq1.yaw_target_adj = if (d as i32).abs() < 0x3A98 { 0 } else { ((d / self.uniq1.timer) / 4) * 3 };
            self.anim_state = 1;
        }
        self.yaw_update_rate_inv = lerp_ceil(100 * ONE, self.yaw_update_rate_inv, CAM_UPDATE_RATE_STEP_SCALE_XZ, ONE / 10);
        self.pitch_update_rate_inv = lerp_ceil(100 * ONE, self.pitch_update_rate_inv, CAM_UPDATE_RATE_STEP_SCALE_XZ, ONE / 10);
        self.xz_offset_update_rate = lerp_ceil(ONE * 5 / 1000, self.xz_offset_update_rate, CAM_UPDATE_RATE_STEP_SCALE_XZ, ONE / 100);
        self.y_offset_update_rate = lerp_ceil(ONE / 100, self.y_offset_update_rate, CAM_UPDATE_RATE_STEP_SCALE_Y, ONE / 100);
        self.fov_update_rate = lerp_ceil(CAM_FOV_UPDATE_RATE, self.fov_update_rate, ONE / 20, ONE / 10);

        self.calc_at_default(&at_eye_next, y_offset, true);
        let mut adj = geo_between(self.at, self.eye_next);
        self.dist = self.clamp_dist(adj.r << 4, dist_min, dist_max, 0);
        adj.pitch = lerp_ceil_s(row.pitch, at_eye_next.pitch, fixed::div(ONE, self.pitch_update_rate_inv), 0xA)
            .clamp(-CAM_MAX_PITCH as i16, CAM_MAX_PITCH as i16);
        if self.uniq1.timer != 0 {
            self.uniq1.yaw_target = self.uniq1.yaw_target.wrapping_add(self.uniq1.yaw_target_adj);
            self.uniq1.timer -= 1;
        }
        // Camera_LERPFloorS(target, cur, 0.5, 0x2710): under the threshold the yaw stays.
        let diff = self.uniq1.yaw_target.wrapping_sub(at_eye_next.yaw) as i32;
        adj.yaw = if diff.abs() >= 0x2710 { at_eye_next.yaw.wrapping_add(((diff * (ONE / 2) + ONE / 2) / ONE) as i16) } else { at_eye_next.yaw };
        self.eye_next = add_geo(self.at, &adj);
        let mut probe = ColChk { pos: self.eye_next, norm: [0, 0, 0], poly: None, geo_norm: Geo::default() };
        self.bg_check_info(self.at, &mut probe, col);
        self.eye = probe.pos;
        self.fov = lerp_ceil(row.fov * ONE, self.fov, self.fov_update_rate, ONE);
        self.roll = 0;
        self.at_lerp_step_scale = self.clamp_lerp_scale(row.at_lerp_scale_max);
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
    }

    // ── Camera_Unique0 (CAM_SET_START0 / CAM_SET_START1) ───────────────────

    /// `Camera_Unique0` (z_camera.c), a spawn's start camera: the eye sits at the bgcam's position (`BgCamFuncData.pos`, fov from its fov)
    /// and looks at the point of its view line (`rot`) closest to Link's feet (`Math3D_LineClosestToPoint`), both fixed for the shot.
    /// START1 (`sSetStart1ModeNormalData`: `UNIQUE0_FLAG_0`) holds for the bgcam's timer, then until Link stands 10 units (XZ) from where he
    /// stood when it last held; START0 until he moves at all. While he walks in on arrival (`PLAYER_STATE1_29`) that point follows him.
    /// Z hands back too; the A, B, C and R presses that also end the shot on the N64 are not seen by the camera here.
    #[cfg(feature = "startcam")]
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn unique0(&mut self, col: Option<&Col>, walking_in: bool, z_held: bool) {
        if self.anim_state == 0 {
            // (No closure: its generated function could leave the Camera image.)
            let data = match col { Some(c) => c.bgcam_data(usize::from(self.bgcam)), None => None };
            let Some(d) = data else {
                // No camera data in this blob: the shot cannot be placed, so the setting from before stays.
                self.start_hand_back();
                return;
            };
            self.bg_settings_off = true;
            let eye = [i32::from(d[0]) << 8, i32::from(d[1]) << 8, i32::from(d[2]) << 8];
            self.eye = eye;
            self.eye_next = eye;
            if d[6] != -1 {
                // fov <= 360: degrees, else hundredths of a degree (CAM_DATA_SCALED).
                let fov = i32::from(d[6]);
                self.fov = if fov <= 360 { fov * ONE } else { fov * ONE / 100 };
            }
            // timer -1 takes the door's timers (doorParams), which a spawn has none of.
            self.uniq0.anim_timer = i32::from(d[7]).max(0);
            // The view line: from the eye along (yaw rot.y, pitch -rot.x); 256 units of it as the direction.
            let dir = add_geo([0; 3], &Geo { r: 256 << 8, pitch: d[3].wrapping_neg(), yaw: d[4] });
            let to = [(self.player_pos[0] - eye[0]) >> 8, (self.player_pos[1] - eye[1]) >> 8, (self.player_pos[2] - eye[2]) >> 8];
            let du = [dir[0] >> 8, dir[1] >> 8, dir[2] >> 8];
            // t (in 1/256 of the direction) = (to . dir) / 256.
            let t = (to[0] * du[0] + to[1] * du[1] + to[2] * du[2]) >> 8;
            self.at = [eye[0] + ((dir[0] >> 8) * t), eye[1] + ((dir[1] >> 8) * t), eye[2] + ((dir[2] >> 8) * t)];
            self.uniq0.initial_pos = self.player_pos;
            self.anim_state = 1;
        }
        if walking_in {
            self.uniq0.initial_pos = self.player_pos;
        }
        let leave = if self.setting == CAM_SET_START1 {
            if self.uniq0.anim_timer > 0 {
                self.uniq0.anim_timer -= 1;
                self.uniq0.initial_pos = self.player_pos;
                false
            } else {
                let dx = (self.player_pos[0] - self.uniq0.initial_pos[0]) >> 4;
                let dz = (self.player_pos[2] - self.uniq0.initial_pos[2]) >> 4;
                !walking_in && (fixed::hypot(dx, dz) >= 10 << 4 || z_held)
            }
        } else {
            if self.uniq0.anim_timer > 0 {
                self.uniq0.anim_timer -= 1;
            } else {
                self.uniq0.initial_pos = self.player_pos;
            }
            !walking_in && (self.xz_speed > 4 || z_held)
        };
        if leave {
            self.start_hand_back();
        }
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
    }

    /// The end of a start camera's shot (`Camera_Unique0`): `dist` and `playerToAtOffset` from the shot, `atLERPStepScale` 0, CAM_STATE_CHECK_BG
    /// set again and `Camera_RequestSettingImpl(prevSetting)`, whose reload makes the next update start that setting's function afresh.
    #[cfg(feature = "startcam")]
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn start_hand_back(&mut self) {
        self.dist = geo_between(self.at, self.eye).r << 4;
        self.player_to_at_offset = [self.at[0] - self.player_pos[0], self.at[1] - self.player_pos[1], self.at[2] - self.player_pos[2]];
        self.at_lerp_step_scale = 0;
        self.restore_prev_setting();
    }

    /// The door camera (CAM_SET_DOORC) or the crawlspace camera (CAM_SET_CRAWLSPACE) is the setting.
    pub fn setting_is(&self, setting: u16) -> bool {
        self.setting == setting
    }

    /// The start camera is up (journeys: [`FollowCam::receipt`]).
    #[cfg(feature = "startcam")]
    pub fn start_shot(&self) -> bool {
        matches!(self.setting, CAM_SET_START0 | CAM_SET_START1)
    }

    // ── Camera_ChangeDoorCam / Camera_Special9 ──────────────────────────────

    /// `Camera_ChangeDoorCam`: nothing while the door camera is already up; otherwise the door's yaw and timers, and the setting (bgCamIndex
    /// -1: CAM_SET_DOORC; an index: that camera's setting, which keeps the current one when the port has no function for it).
    /// `Camera_CopyDataToRegs` restarts the setting's function.
    #[cfg(feature = "doorcam")]
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn change_door_cam(&mut self, door: DoorCam, col: Option<&Col>) {
        if self.setting == CAM_SET_DOORC {
            return;
        }
        self.spec9.door_yaw = door.yaw;
        self.spec9.timers = [i32::from(door.timers[0]), i32::from(door.timers[1]), i32::from(door.timers[2])];
        let setting = if door.bgcam < 0 {
            CAM_SET_DOORC
        } else {
            match col {
                Some(c) => c.bgcam_setting_at(door.bgcam as usize).unwrap_or(0),
                None => 0,
            }
        };
        if setting != 0 {
            self.request_setting(setting);
        }
        if self.setting == CAM_SET_DOORC {
            self.bg_settings_off = true;
        }
        self.anim_state = 0;
    }

    /// `Camera_Special9` with `sSetDoorCModeNormalData` = `CAM_FUNCDATA_SPEC9(-5, 60, SPECIAL9_FLAG_1)` (the Z-parallel row adds
    /// SPECIAL9_FLAG_3): the camera holds still for the door's first timer, then jumps 200 units (x yNormal) off the at point, 20 degrees up
    /// and 15 degrees to a side (the side alternates with the frame; the other one when the first is behind a wall, `Camera_CheckOOB`),
    /// looking along the door's facing on Link's side. Its at point eases to Link's head over the second timer, then the eye swings round
    /// to 60 units behind him on the far side, 15 degrees up, over the third. Once done it hands back to the setting from before as soon as
    /// Link moves (or Z is held; the A, B, C and R presses that also do it on the N64 are not seen by the camera here). Returns whether the
    /// door row's interface (letterbox large, no HUD) is up.
    #[cfg(feature = "doorcam")]
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn special9(&mut self, col: Option<&Col>, z_held: bool) -> bool {
        // roData->yOffset = -0.05 * playerHeight * yNormal (Q8 units); the at target is Link's head plus it.
        let head = (PLAYER_HEIGHT << 8) + (fixed::mul((-5 * ONE / 100) * PLAYER_HEIGHT, Y_NORMAL) >> 4);
        let at_eye = geo_between(self.at, self.eye);
        if self.anim_state == 0 {
            self.bg_settings_off = true;
            self.anim_state = 1;
            // The N64 takes ABS of the int difference without the s16 cast (its @bug): kept.
            let door_yaw = self.spec9.door_yaw;
            self.spec9.target_yaw = if (i32::from(self.player_yaw) - i32::from(door_yaw)).abs() >= 0x4000 {
                door_yaw.wrapping_sub(0x7FFF)
            } else {
                door_yaw
            };
        }
        if self.anim_state == 1 {
            self.spec9.timers[0] -= 1;
            if self.spec9.timers[0] > 0 {
                return self.special9_end();
            }
            self.anim_state = 2;
            let side: i16 = if self.frames & 1 != 0 { 0xAAA } else { -0xAAA };
            let r = (200 * Y_NORMAL) >> 4;
            let target_yaw = self.spec9.target_yaw;
            self.eye_next = add_geo(self.at, &Geo { r, pitch: 0xE38, yaw: target_yaw.wrapping_add(side) });
            self.eye = self.eye_next;
            if self.check_oob(self.eye, self.player_pos, col) {
                self.eye_next = add_geo(self.at, &Geo { r, pitch: 0xE38, yaw: target_yaw.wrapping_sub(side) });
                self.eye = self.eye_next;
            }
        }
        let target = [self.player_pos[0], self.player_pos[1] + head, self.player_pos[2]];
        if self.anim_state == 2 {
            for i in 0..3 {
                self.at[i] = lerp_ceil(target[i], self.at[i], ONE / 4, 26);
            }
            self.spec9.timers[1] -= 1;
            if self.spec9.timers[1] > 0 {
                return self.special9_end();
            }
            self.anim_state = 3;
            self.spec9.target_yaw = self.spec9.target_yaw.wrapping_sub(0x7FFF);
        }
        if self.anim_state == 3 {
            for i in 0..3 {
                self.at[i] = lerp_ceil(target[i], self.at[i], ONE / 2, 26);
            }
            let rate = 3 * ONE / 10;
            let g = Geo {
                r: lerp_ceil(60 << 8, at_eye.r, rate, 1 << 8),
                pitch: lerp_ceil_s(0xAAA, at_eye.pitch, rate, 0xA),
                yaw: lerp_ceil_s(self.spec9.target_yaw, at_eye.yaw, rate, 0xA),
            };
            self.eye_next = add_geo(self.at, &g);
            self.eye = self.eye_next;
            self.spec9.timers[2] -= 1;
            if self.spec9.timers[2] > 0 {
                return self.special9_end();
            }
            self.anim_state = 4;
        }
        if self.anim_state == 4 {
            self.anim_state = 5;
        }
        // Done (CAM_STATE_CAM_FUNC_FINISH): CAM_INTERFACE_FIELD(CAM_LETTERBOX_NONE, CAM_HUD_VISIBILITY_ALL, 0), and the setting from
        // before as soon as Link moves (xzSpeed > 0.001) or Z is held; the Z-parallel row (SPECIAL9_FLAG_3) at once.
        if self.xz_speed > 4 || z_held || self.mode == Mode::ZParallel {
            self.special9_end();
            self.restore_prev_setting();
            return false;
        }
        self.special9_end();
        false
    }

    /// `Camera_Special9`'s tail: `dist` from Link's head to the eye, `playerToAtOffset`, and the stick's view (`inputDir`). Returns true
    /// (the door row's interface is still up) for the early returns of the timers.
    #[cfg(feature = "doorcam")]
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[optimize(size)]
    fn special9_end(&mut self) -> bool {
        let p = self.player_pos;
        self.dist = geo_between([p[0], p[1] + (PLAYER_HEIGHT << 8), p[2]], self.eye).r << 4;
        self.player_to_at_offset = [self.at[0] - p[0], self.at[1] - p[1], self.at[2] - p[2]];
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
        true
    }

    /// `Camera_CheckOOB(camera, from, to)`: a camera-mesh poly lies between `from` and `to` (Q8) and `from` is behind it.
    #[cfg(feature = "doorcam")]
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn check_oob(&self, from: [i32; 3], to: [i32; 3], col: Option<&Col>) -> bool {
        let Some(c) = col else { return false };
        let a = [from[0] >> 8, from[1] >> 8, from[2] >> 8];
        let Some(hit) = c.camera_line_test(a, [to[0] >> 8, to[1] >> 8, to[2] >> 8]) else { return false };
        // CollisionPoly_GetPointDistanceFromPlane: normal . from + dist (normals Q15).
        let n = c.normal(hit.poly);
        let side = (n[0] * a[0] + n[1] * a[1] + n[2] * a[2]) / 32767 + i32::from(c.polys()[hit.poly as usize].dist);
        side < 0
    }

    /// `Camera_RequestSettingImpl(camera, camera->prevSetting, CAM_REQUEST_SETTING_IGNORE_PRIORITY)` with CAM_STATE_CHECK_BG set again:
    /// the reload makes the next update start that setting's function afresh.
    #[cfg(any(feature = "startcam", feature = "doorcam"))]
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn restore_prev_setting(&mut self) {
        self.bg_settings_off = false;
        let prev = self.prev_setting;
        self.setting = 0;
        self.request_setting(prev);
        self.setting = prev;
        self.anim_state = 0;
    }

    // ── Camera_Subj4 ────────────────────────────────────────────────────────

    /// `Camera_Subj4`, the crawlspace camera. On its first update it takes the crawl line of the floor's camera
    /// (`Camera_GetBgCamFuncDataUnderPlayer`: `points[1]` and `points[count - 2]`), starting at the end Link is nearer and pointing into
    /// the crawlspace. Over 10 updates it zooms from where it was to Link's eyes: the at point eases to 10 units ahead of him (50 degrees
    /// up) and the eye comes in along the at->eye geometry, turning to his back. Then, while he moves (xzSpeed >= 0.5), the eye sits on
    /// the line beside him and bobs up to 5 units toward its forward point (|cos| of a phase that grows 0xBB8 an update), looking 10
    /// units ahead with a sway of 100 x cos x xzSpeed; Link is put on the line, on the floor, facing along it. The crawl sound
    /// (NA_SE_PL_CRAWL at the bob's peak) is not played: it is not cooked. CAM_INTERFACE_FIELD(NONE, ALL, 0): no letterbox, the HUD stays.
    #[cfg(feature = "crawlcam")]
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn subj4(&mut self, col: Option<&Col>, floor: Option<u16>) {
        let p = self.player_pos;
        if self.anim_state == 0 {
            let line = match (col, floor) {
                (Some(c), Some(poly)) => c.crawl_line(c.surface(poly).bgcam_index() as u16),
                _ => None,
            };
            // No line in this blob (cooked before the crawl lines): the camera holds where it is.
            let Some((front, back)) = line else { return };
            let front = [front[0] << 8, front[1] << 8, front[2] << 8];
            let back = [back[0] << 8, back[1] << 8, back[2] << 8];
            let rw = &mut self.subj4;
            // Camera_XZAngle(back, front): the yaw from the exit to the entrance.
            let mut yaw = fixed::yaw_of((front[0] - back[0]) >> 8, (front[2] - back[2]) >> 8);
            if geo_between(p, back).r < geo_between(p, front).r {
                // Entering from the exit end.
                rw.dir = [(front[0] - back[0]) >> 8, (front[1] - back[1]) >> 8, (front[2] - back[2]) >> 8];
                rw.point = back;
            } else {
                rw.dir = [(back[0] - front[0]) >> 8, (back[1] - front[1]) >> 8, (back[2] - front[2]) >> 8];
                rw.point = front;
                yaw = yaw.wrapping_sub(0x7FFF);
            }
            rw.forward_yaw = yaw;
            rw.zoom_timer = 10;
            rw.eye_lerp_phase = 0;
            self.anim_state = 1;
        }
        let forward_yaw = self.subj4.forward_yaw;
        if self.subj4.zoom_timer != 0 {
            let timer = self.subj4.zoom_timer;
            let mut g = geo_between(self.at, self.eye);
            let target = add_geo(p, &Geo { r: 10 << 8, pitch: 0x238C, yaw: forward_yaw });
            for i in 0..3 {
                self.at[i] += (target[i] - self.at[i]) / (timer + 1);
            }
            g.r -= g.r / (timer + 1);
            // BINANG_LERPIMPINV(v0, v1, t) = v0 + (s16)(v1 - v0) / t; Link's shape pitch is 0.
            g.yaw = g.yaw.wrapping_add((i32::from(self.player_yaw.wrapping_sub(0x7FFF).wrapping_sub(g.yaw)) / timer) as i16);
            g.pitch = g.pitch.wrapping_add((i32::from(g.pitch.wrapping_neg()) / timer) as i16);
            self.eye_next = add_geo(self.at, &g);
            self.eye = self.eye_next;
            self.subj4.zoom_timer -= 1;
        } else if self.xz_speed >= ONE / 2 {
            // Math3D_LineClosestToPoint(crawlspaceLine, Link): the line point plus dir * (rel . dir) / |dir|^2.
            let rw = self.subj4;
            let d = rw.dir;
            let rel = [p[0] - rw.point[0], p[1] - rw.point[1], p[2] - rw.point[2]];
            let dot = rel[0] * d[0] + rel[1] * d[1] + rel[2] * d[2];
            let len_sq = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            if len_sq != 0 {
                for i in 0..3 {
                    self.eye_next[i] = rw.point[i] + crate::wdiv::mul_div(d[i], dot, len_sq);
                }
            }
            let target = add_geo(self.eye_next, &Geo { r: 5 << 8, pitch: 0x238C, yaw: forward_yaw });
            self.subj4.eye_lerp_phase = rw.eye_lerp_phase.wrapping_add(0xBB8);
            let eye_lerp = fixed::cos(self.subj4.eye_lerp_phase as i16);
            for i in 0..3 {
                self.eye[i] = self.eye_next[i] + fixed::mul(target[i] - self.eye_next[i], eye_lerp.abs());
            }
            self.crawl_snap = Some(([self.eye_next[0], self.player_ground_y, self.eye_next[2]], forward_yaw));
            // (240 * eyeLerp) * (xzSpeed * 0.416667): 100 * cos * xzSpeed, a binang.
            let sway = fixed::mul(fixed::mul(100 * ONE, eye_lerp), self.xz_speed) >> 12;
            let look = forward_yaw.wrapping_add(sway as i16);
            self.at = [
                self.eye[0] + fixed::sin(look) * 10 / 16,
                self.eye[1],
                self.eye[2] + fixed::cos(look) * 10 / 16,
            ];
            self.roll = lerp_ceil_s(0, self.roll, ONE / 2, 0xA);
        }
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
    }

    // ── Camera_Fixed4 ───────────────────────────────────────────────────────

    /// `Camera_Fixed4` (z_camera.c): the eye eases halfway to the bgcam's position each tick, the at point eases halfway to the
    /// player's head and the at->eye geometry follows it (its angles only as fast as the player moves: `followSpeed * speedRatio`).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn fixed4(&mut self) {
        let rd = |o: usize| (i16::from_le_bytes([BALCONY_BGCAM[o], BALCONY_BGCAM[o + 1]]) as i32) << 8;
        let eye_target = [rd(0), rd(2), rd(4)];
        // roData->yOffset = -0.40 * playerHeight * yNormal (Q8 units).
        let y_offset = fixed::mul((FIXD4_Y_OFFSET * ONE / 100) * PLAYER_HEIGHT, Y_NORMAL) >> 4;
        self.anim_state = 1;
        // Camera_LERPCeilVec3f(&target, &playerToAtOffset, 0.1, 0.1, 0.1): Q8 offsets, a minimum step of 0.1 unit.
        let target = [0, y_offset + (PLAYER_HEIGHT << 8), 0];
        let mut at_target = [0; 3];
        for i in 0..3 {
            self.eye_next[i] += fixed::mul(eye_target[i] - self.eye_next[i], FIXD4_SPEED_TO_EYE);
            self.player_to_at_offset[i] = lerp_ceil(target[i], self.player_to_at_offset[i], ONE / 10, 26);
            at_target[i] = self.at[i] + fixed::mul(self.player_pos[i] + self.player_to_at_offset[i] - self.at[i], ONE / 2);
        }
        self.eye = self.eye_next;
        let mut geo = geo_between(self.eye_next, self.at);
        let goal = geo_between(self.eye_next, at_target);
        geo.r += fixed::mul(goal.r - geo.r, FIXD4_FOLLOW);
        let rate = fixed::mul(FIXD4_FOLLOW, self.speed_ratio);
        geo.pitch = lerp_ceil_s(goal.pitch, geo.pitch, rate, 0xA);
        geo.yaw = lerp_ceil_s(goal.yaw, geo.yaw, rate, 0xA);
        self.at = add_geo(self.eye_next, &geo);
        self.dist = (geo_between(self.at, self.eye).r) << 4;
        self.roll = 0;
        self.fov = FIXD4_FOV;
        // Camera_ClampLERPScale(camera, 1.0)
        self.at_lerp_step_scale = ONE;
        // Camera_Update's default inputDir: Link's stick is read relative to this view.
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn orbit_eye(&mut self, eye_adj: &mut Geo, at_eye_next: Geo) {
        // Orbit during free follow, including jumps. Change the proposed eye before the usual
        // pitch limits, scenery collision and movement reference calculation.
        // Right rotates the view clockwise. Up lowers the eye to look up.
        let [x, y] = self.orbit.map(|v| {
            let axis = i16::from(v) - 128;
            axis - axis.clamp(-24, 24)
        });
        if x != 0 || y != 0 {
            self.rw.start_swing_timer = CAM_GLOBAL_50 + CAM_GLOBAL_51;
            eye_adj.yaw = at_eye_next.yaw.wrapping_sub(x * 12);
            eye_adj.pitch = at_eye_next.pitch.saturating_add(y * 8).clamp(-0x1800, 0x3000);
        }
    }

    /// Camera_Jump1. Jump and FreeFall values from z_camera_data.inc.c.
    /// The tower's jump is Normal2. Its fall and the other shared settings
    /// use Normal0's jump values even in the free-fall slot.
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn jump1(&mut self, col: Option<&Col>) {
        // Y offset, distance band, yaw rate inverse, yaw speed, at interpolation.
        // The seventh original value, FOV 60, is read but never applied by Jump1.
        const ROWS: [[i16; 6]; 10] = [
            [-20, 200, 300, 12, 35, 40], [-20, 200, 300, 15, 80, 20],
            [0, 250, 400, 15, 50, 30], [0, 200, 400, 30, 80, 20],
            [-10, 150, 250, 10, 50, 40], [-10, 150, 250, 10, 80, 20],
            [-40, 150, 150, 10, 50, 40], [-40, 150, 180, 12, 80, 20],
            [-20, 350, 350, 10, 50, 40], [-20, 350, 350, 15, 80, 20],
        ];
        let fall = usize::from(self.fall_row);
        let row = match self.setting {
            CAM_SET_NORMAL0..=CAM_SET_DUNGEON1 => 2 * usize::from(self.setting - CAM_SET_NORMAL0) + fall,
            CAM_SET_DUNGEON2 => 8 + fall,
            _ => 0,
        };
        let [offset, min, max, rate, yaw, lerp] = ROWS[row].map(i32::from);
        let (min, max, rate) = (min * CAMERA_PERCENT, max * CAMERA_PERCENT, rate * ONE);
        let eye = geo_between(self.at, self.eye);
        let next = geo_between(self.at, self.eye_next);
        if self.anim_state != 1 {
            self.rw.swing = Swing { swing_update_rate: rate, ..Swing::default() };
            self.jump_y = self.player_pos[1] - self.pos_delta_y;
            self.player_to_at_offset[1] -= self.pos_delta_y;
            self.xz_offset_update_rate = 0; // 1 / 10000 rounds below one Q12 step.
            self.anim_state = 1;
        }
        let timer = self.rw.swing.swing_update_rate_timer;
        if timer > 0 { self.rw.swing.swing_update_rate_timer -= 1; }
        self.yaw_update_rate_inv = lerp_ceil(rate + timer * ONE, self.yaw_update_rate_inv, CAM_UPDATE_RATE_STEP_SCALE_Y, ONE / 10);
        self.pitch_update_rate_inv = lerp_ceil(CAM_PITCH_UPDATE_RATE_INV + timer * ONE, self.pitch_update_rate_inv, CAM_UPDATE_RATE_STEP_SCALE_Y, ONE / 10);
        self.xz_offset_update_rate = lerp_ceil(CAM_XZ_OFFSET_UPDATE_RATE, self.xz_offset_update_rate, CAM_UPDATE_RATE_STEP_SCALE_XZ, ONE / 10);
        self.y_offset_update_rate = lerp_ceil(CAM_Y_OFFSET_UPDATE_RATE, self.y_offset_update_rate, CAM_UPDATE_RATE_STEP_SCALE_Y, ONE / 10);
        self.fov_update_rate = lerp_ceil(CAM_FOV_UPDATE_RATE, self.y_offset_update_rate, ONE / 20, ONE / 10);
        self.calc_at_jump(offset * CAMERA_PERCENT);
        let target = geo_between(self.at, self.eye);
        let mut adj = eye;
        adj.r = lerp_ceil(target.r, eye.r, ONE / 2, 1 << 8).clamp(min >> 4, max >> 4);
        if self.rw.swing.unk_18 != 0 {
            let inv = fixed::div(ONE, self.yaw_update_rate_inv);
            adj.yaw = lerp_ceil_s(self.rw.swing.unk_16, next.yaw, inv, 10);
            adj.pitch = lerp_ceil_s(self.rw.swing.unk_14, next.pitch, inv, 10);
        } else {
            adj.yaw = self.default_yaw(next.yaw, self.player_yaw, yaw * ONE / 100, 0);
            adj.pitch = lerp_ceil_s(target.pitch, eye.pitch, ONE / 2, 10);
        }
        self.orbit_eye(&mut adj, next);
        adj.pitch = adj.pitch.clamp(-9100, CAM_MAX_PITCH as i16);
        let old_y = self.eye_next[1];
        self.eye_next = add_geo(self.at, &adj);
        self.eye_next[1] = old_y + (self.eye_next[1] - old_y) / 5;
        let mut ratio = ONE;
        self.swing(&adj, min, rate, &mut ratio, col);
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
        if self.rw.swing.unk_18 != 0 {
            let goal = self.rw.swing.unk_16.wrapping_sub(0x7fff);
            self.input_dir_yaw = lerp_ceil_s(goal, g.yaw, ONE - fixed::mul(99 * ONE / 100, ratio), 10);
        }
        self.dist = g.r << 4;
        self.roll = lerp_ceil_s(0, self.roll, ONE / 2, 10);
        self.at_lerp_step_scale = self.clamp_lerp_scale(lerp * ONE / 100);
    }

    // ── Camera_Normal1 ──────────────────────────────────────────────────────

    // Built for size like the other rows since the tower and charge rows joined this image: it runs once a tick, and at full
    // inlining it left the Deku Tree's workspace 1.6 KB short with them.
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn normal1(&mut self, col: Option<&Col>) {
        let ro = self.ro;
        let rate = ONE / 10; // 0.1 minDiff

        let at_eye = geo_between(self.at, self.eye);
        let at_eye_next = geo_between(self.at, self.eye_next);

        if self.anim_state == 0 || self.anim_state == 10 || self.anim_state == 20 || self.anim_state == 25 {
            if self.anim_state == 20 {
                self.yaw_update_rate_inv = CAM_GLOBAL_27 * ONE;
                self.pitch_update_rate_inv = CAM_GLOBAL_27 * ONE;
            }
            self.rw.swing.at_eye_poly = None;
            self.rw.slope_pitch_adj = 0;
            self.rw.unk_28 = 10;
            self.rw.swing.unk_16 = 0;
            self.rw.swing.unk_14 = 0;
            self.rw.swing.unk_18 = 0;
            self.rw.swing.swing_update_rate = ro.unk_0c;
            self.rw.unk_20 = self.xz_speed;
            self.rw.swing.swing_update_rate_timer = 0;
            self.rw.swing_yaw_target = at_eye.yaw;
            self.rw.start_swing_timer = CAM_GLOBAL_50 + CAM_GLOBAL_51;
        }
        self.anim_state = 1;

        if self.rw.unk_28 != 0 {
            self.rw.unk_28 -= 1;
        }

        if self.xz_speed > 4 {
            // > 0.001
            self.rw.start_swing_timer = CAM_GLOBAL_50 + CAM_GLOBAL_51;
        } else if self.rw.start_swing_timer > 0 {
            if self.rw.start_swing_timer > CAM_GLOBAL_50 {
                let behind = self.player_yaw.wrapping_sub(0x7FFF);
                let d = behind.wrapping_sub(at_eye.yaw) as i32 / self.rw.start_swing_timer;
                self.rw.swing_yaw_target = at_eye.yaw.wrapping_add(d as i16);
            }
            self.rw.start_swing_timer -= 1;
        }

        let sp_a0 = fixed::mul(self.speed_ratio, CAM_UPDATE_RATE_STEP_SCALE_XZ);
        let sp_9c = fixed::mul(self.speed_ratio, CAM_UPDATE_RATE_STEP_SCALE_Y);
        let sp_98 = if self.rw.swing.unk_18 != 0 {
            CAM_UPDATE_RATE_STEP_SCALE_XZ
        } else {
            sp_a0
        };

        // sp94 = (xzSpeed - unk_20) / 3, then the decomp's clamp leaves -1.0
        // for anything above -1.0 (`if (sp94 > -1.0f) sp94 = -1.0f`).
        let mut sp_94 = fixed::mul(self.xz_speed - self.rw.unk_20, (ONE * 333333) / 1000000);
        if sp_94 > ONE {
            sp_94 = ONE;
        }
        if sp_94 > -ONE {
            sp_94 = -ONE;
        }
        self.rw.unk_20 = self.xz_speed;

        if self.rw.swing.swing_update_rate_timer != 0 {
            self.yaw_update_rate_inv = lerp_ceil(
                self.rw.swing.swing_update_rate + self.rw.swing.swing_update_rate_timer * 2 * ONE,
                self.yaw_update_rate_inv,
                sp_98,
                rate,
            );
            self.pitch_update_rate_inv = lerp_ceil(
                CAM_PITCH_UPDATE_RATE_INV + self.rw.swing.swing_update_rate_timer * 2 * ONE,
                self.pitch_update_rate_inv,
                sp_9c,
                rate,
            );
            self.rw.swing.swing_update_rate_timer -= 1;
        } else {
            let target = self.rw.swing.swing_update_rate
                - fixed::mul(fixed::mul(self.rw.swing.swing_update_rate, CAM_GLOBAL_49), sp_94);
            self.yaw_update_rate_inv = lerp_ceil(target, self.yaw_update_rate_inv, sp_98, rate);
            self.pitch_update_rate_inv =
                lerp_ceil(CAM_PITCH_UPDATE_RATE_INV, self.pitch_update_rate_inv, sp_9c, rate);
        }
        self.pitch_update_rate_inv = lerp_ceil(CAM_PITCH_UPDATE_RATE_INV, self.pitch_update_rate_inv, sp_9c, rate);
        self.xz_offset_update_rate = lerp_ceil(CAM_XZ_OFFSET_UPDATE_RATE, self.xz_offset_update_rate, sp_a0, rate);
        self.y_offset_update_rate = lerp_ceil(CAM_Y_OFFSET_UPDATE_RATE, self.y_offset_update_rate, sp_9c, rate);
        // (decomp reads yOffsetUpdateRate here)
        self.fov_update_rate = lerp_ceil(
            CAM_FOV_UPDATE_RATE,
            self.y_offset_update_rate,
            fixed::mul(self.speed_ratio, ONE / 20),
            rate,
        );

        if ro.slope_pitch_adj {
            let t = self.pitch_adj_from_floor(at_eye.yaw.wrapping_sub(0x7FFF), false, col);
            let inv = fixed::div(ONE, ro.unk_10);
            let half = fixed::mul(inv, ONE / 2);
            let sp = fixed::mul(half, ONE - self.speed_ratio);
            self.rw.slope_pitch_adj = lerp_ceil_s(t, self.rw.slope_pitch_adj, half + sp, 0xF);
        } else {
            self.rw.slope_pitch_adj = 0;
        }

        let y_offset = if self.rw.swing.unk_18 != 0 && ro.y_offset > -40 * ONE {
            let s = fixed::sin(self.rw.swing.unk_14);
            fixed::mul(-40 * ONE, s) + fixed::mul(ro.y_offset, ONE - s)
        } else {
            ro.y_offset
        };

        // NORMAL1_FLAG_7 / FLAG_5 at-modes are not set for these settings.
        self.calc_at_default(&at_eye_next, y_offset, ro.slope_pitch_adj);

        let mut eye_adj = geo_between(self.at, self.eye_next);
        let r_units = eye_adj.r << 4; // Q8 -> Q12
        self.dist = self.clamp_dist(r_units, ro.dist_min, ro.dist_max, self.rw.unk_28);
        eye_adj.r = self.dist >> 4; // Q12 -> Q8

        if self.rw.start_swing_timer <= 0 {
            eye_adj.pitch = at_eye_next.pitch;
            eye_adj.yaw = lerp_ceil_s(
                self.rw.swing_yaw_target,
                at_eye_next.yaw,
                fixed::div(ONE, self.yaw_update_rate_inv),
                0xA,
            );
        } else if self.rw.swing.unk_18 != 0 {
            let inv = fixed::div(ONE, self.yaw_update_rate_inv);
            eye_adj.yaw = lerp_ceil_s(self.rw.swing.unk_16, at_eye_next.yaw, inv, 0xA);
            eye_adj.pitch = lerp_ceil_s(self.rw.swing.unk_14, at_eye_next.pitch, inv, 0xA);
        } else {
            eye_adj.yaw = self.default_yaw(at_eye_next.yaw, self.player_yaw, ro.unk_14, sp_94);
            eye_adj.pitch = self.default_pitch(at_eye_next.pitch, ro.pitch_target, self.rw.slope_pitch_adj);
        }

        self.orbit_eye(&mut eye_adj, at_eye_next);

        // 79.65 degrees .. -85 degrees
        if eye_adj.pitch > 0x38A4 {
            eye_adj.pitch = 0x38A4;
        }
        if eye_adj.pitch < -0x3C8C {
            eye_adj.pitch = -0x3C8C;
        }

        self.eye_next = add_geo(self.at, &eye_adj);

        // CAM_STAT_ACTIVE, !NORMAL1_FLAG_4:
        self.rw.swing_yaw_target = self.player_yaw.wrapping_sub(0x7FFF);
        if self.rw.start_swing_timer > 0 {
            let mut sp_98v = sp_98;
            self.swing(&eye_adj, ro.dist_min, ro.unk_0c, &mut sp_98v, col);
            // (sp98 feeds only the inputDir blend below)
            if self.rw.swing.unk_18 != 0 {
                let target = self.rw.swing.unk_16.wrapping_sub(0x7FFF);
                let cur = self.input_dir_yaw;
                self.input_dir_yaw =
                    lerp_ceil_s(cur.wrapping_add(target.wrapping_sub(cur)), cur, ONE - fixed::mul((99 * ONE) / 100, sp_98v), 0xA);
            }
        } else {
            self.rw.swing.swing_update_rate = fixed::mul(ro.unk_0c, 2 * ONE);
            self.yaw_update_rate_inv = self.rw.swing.swing_update_rate;
            let mut probe = ColChk {
                pos: self.eye_next,
                norm: [0, 0, 0],
                poly: None,
                geo_norm: Geo::default(),
            };
            if self.bg_check_info(self.at, &mut probe, col) != 0 {
                self.rw.swing_yaw_target = at_eye_next.yaw;
                self.rw.start_swing_timer = -1;
            } else {
                self.eye = self.eye_next;
            }
            self.rw.swing.unk_18 = 0;
        }

        // NORMAL1_FLAG_2 not set: inputDir = eye -> at.
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
        // The crit wiggle: at a heart or less, every 256th frame turns the stick's reference yaw by up to 10000 (Rand_ZeroOne() * 10000).
        // The frame count is this camera's updates (the original's `play->state.frames`).
        let low = self.health <= 16;
        if low && self.frames % 256 == 0 {
            self.wiggle_seed = psx_fx::NrLcg::step(self.wiggle_seed);
            self.input_dir_yaw = self.input_dir_yaw.wrapping_add(((((self.wiggle_seed & 0x7F_FFFF) >> 8) * 10000) >> 15) as i16);
        }

        // At a heart or less the view narrows to 0.8 of the setting's fov.
        let fov_target = if low { ro.fov_target * 4 / 5 } else { ro.fov_target };
        self.fov = lerp_ceil(fov_target, self.fov, self.fov_update_rate, ONE);
        self.roll = lerp_ceil_s(0, self.roll, ONE / 2, 0xA);
        self.at_lerp_step_scale = self.clamp_lerp_scale(ro.at_lerp_scale_max);
    }

    // ── Camera_Normal2 (CAM_SET_TOWER_CLIMB's NORMAL mode) ──────────────────

    /// `sSetTowerClimbModeNormalData`: `CAM_FUNCDATA_NORM2(0, 120, 280, 60, 8, 40, 60, 50, 0)`. The eye keeps within 60 degrees of the
    /// line from the bgcam's axis through `at`, so it stays outside the tower as Link goes round it. No NORMAL2 flag is set: the at is
    /// `Camera_CalcAtDefault` without the slope term and the axis is the bgcam's own position. The room's skybox is enabled, so the eye
    /// is checked with `Camera_BGCheckInfo`. (`rwData->unk_24` feeds only the JUMP row, a mode the port does not run.)
    /// The bgcam's flags and field of view are both -1 (none: the row's 60 degrees on both counts, the host test holds the data to
    /// that), so only its position is read. Built for size: the Deku Tree's workspace has 1.5 KB to spare with this image in it.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn normal2(&mut self, col: Option<&Col>) {
        let rd = |o: usize| i16::from_le_bytes([TOWER_BGCAM[o], TOWER_BGCAM[o + 1]]);
        // The offset as the last update left it, unless a wall moved the eye or the row starts.
        let mut at_eye = self.held_geo;
        if matches!(self.anim_state, 0 | 10 | 20 | 25) {
            self.anim_state = 1;
            self.yaw_update_rate_inv = 50 * ONE;
            at_eye.r = 0;
            self.jump_y = self.player_pos[1];
        } else if self.player_ground_y == self.player_pos[1] {
            self.jump_y = self.player_pos[1];
        }
        if at_eye.r == 0 || self.eye != self.eye_next {
            at_eye = geo_between(self.at, self.eye);
        }

        self.speed_ratio /= 2;
        let sp_a4 = fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_XZ, self.speed_ratio);
        let sp_a0 = fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_Y, self.speed_ratio);
        let rate = ONE / 10;
        // The original scales the current rate by speedRatio before stepping it to unk_0C (8).
        self.yaw_update_rate_inv =
            lerp_ceil(8 * ONE, fixed::mul(self.yaw_update_rate_inv, self.speed_ratio), CAM_UPDATE_RATE_STEP_SCALE_XZ, rate);
        self.pitch_update_rate_inv = lerp_ceil(CAM_PITCH_UPDATE_RATE_INV, self.pitch_update_rate_inv, sp_a0, rate);
        self.xz_offset_update_rate = lerp_ceil(CAM_XZ_OFFSET_UPDATE_RATE, self.xz_offset_update_rate, sp_a4, rate);
        self.y_offset_update_rate = lerp_ceil(CAM_Y_OFFSET_UPDATE_RATE, self.y_offset_update_rate, sp_a0, rate);
        // As written in the original: the fov rate steps from the y offset rate.
        self.fov_update_rate = lerp_ceil(CAM_FOV_UPDATE_RATE, self.y_offset_update_rate, fixed::mul(self.speed_ratio, ONE / 20), rate);

        let at_was = self.at;
        // No slope term: the direction is not read. The jump row (NORMAL2_FLAG_7) is func_800458D4.
        if self.jump_row {
            self.calc_at_jump(0);
        } else {
            self.calc_at_default(&at_eye, 0, false);
        }

        let axis = [i32::from(rd(0)) << 8, self.player_pos[1], i32::from(rd(4)) << 8];
        let axis_at = geo_between(axis, self.at);
        // `at` to the last eyeNext. With `at` at rest that is the held offset; else it is taken in sixteenths of a unit, so the
        // distance step below does not lose a whole unit to every update and the angles keep their float precision.
        let next = if self.at == at_was && at_eye.r == self.held_geo.r {
            self.held_geo
        } else {
            let d = [0, 1, 2].map(|k| (self.eye_next[k] - self.at[k] + 8) >> 4);
            let g = geo_of(d[0], d[1], d[2]);
            Geo { r: g.r >> 4, ..g }
        };
        let limit = deg_to_binang(60);
        let off = next.yaw.wrapping_sub(axis_at.yaw);
        let mut adj = next;
        if i32::from(off).abs() > i32::from(limit) {
            let side = if off < 0 { limit.wrapping_neg() } else { limit };
            adj.yaw = lerp_ceil_s(
                side.wrapping_add(axis_at.yaw),
                at_eye.yaw,
                fixed::mul(fixed::div(ONE, self.yaw_update_rate_inv), self.speed_ratio),
                0xA,
            );
            adj.pitch = at_eye.pitch;
        }
        self.dist = self.clamp_dist(next.r << 4, 120 * CAMERA_PERCENT, 280 * CAMERA_PERCENT, 0);
        adj.r = self.dist >> 4;
        if adj.pitch >= 0xE39 {
            adj.pitch += (0xE38 - adj.pitch) >> 2;
        }
        if adj.pitch < 0 {
            adj.pitch += (-0x38E - adj.pitch) >> 2;
        }
        self.held_geo = adj;
        self.eye_next = add_geo(self.at, &adj);
        let mut probe = ColChk { pos: self.eye_next, norm: [0, 0, 0], poly: None, geo_norm: Geo::default() };
        self.bg_check_info(self.at, &mut probe, col);
        self.eye = probe.pos;

        self.fov = lerp_ceil(60 * ONE, self.fov, self.fov_update_rate, ONE);
        self.roll = lerp_ceil_s(0, self.roll, ONE / 2, 0xA);
        self.row_end(ONE / 2);
    }

    /// The end the tower and charge rows share: the `at` step scale and `Camera_Update`'s default inputDir (sUpdateCameraDirection 0).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn row_end(&mut self, scale: i32) {
        self.at_lerp_step_scale = self.clamp_lerp_scale(scale);
        let g = geo_between(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
    }

    // ── Camera_Battle4 (CAM_MODE_CHARGE) ────────────────────────────────────

    /// `CAM_FUNCDATA_BATT4(yOffset, 300, 50, 2, 80, 20)`: NORMAL0's row has y offset -20 (the tower, the balcony, NORMAL3, NORMAL4
    /// and DUNGEON2 use it too), NORMAL1's 0, DUNGEON0's -10, DUNGEON1's -40 with distance 200. The view holds for 50 updates, then
    /// rises to 50 degrees and backs off to the row's distance at 0.02 a tick while the field of view opens to 80. No collision check.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn battle4(&mut self) {
        let (y, r): (i8, u8) = match self.setting {
            CAM_SET_NORMAL1 => (0, 3),
            CAM_SET_DUNGEON0 => (-10, 3),
            CAM_SET_DUNGEON1 => (-40, 2),
            _ => (-20, 3),
        };
        let at_eye_next = geo_between(self.at, self.eye_next);
        let at_eye = if matches!(self.anim_state, 0 | 10 | 20) {
            self.charge_timer = 50;
            self.anim_state += 1;
            geo_between(self.at, self.eye)
        } else {
            self.held_geo
        };
        let step = ONE / 50; // lerpUpdateRate 0.02
        self.yaw_update_rate_inv =
            lerp_ceil(step, self.yaw_update_rate_inv, fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_XZ, self.speed_ratio), ONE / 10);
        self.r_update_rate_inv = 1000 * ONE;
        self.pitch_update_rate_inv = 1000 * ONE;
        self.xz_offset_update_rate = lerp_ceil(ONE / 40, self.xz_offset_update_rate, CAM_UPDATE_RATE_STEP_SCALE_XZ, ONE / 10);
        self.y_offset_update_rate = lerp_ceil(
            CAM_Y_OFFSET_UPDATE_RATE,
            self.y_offset_update_rate,
            fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_Y, self.speed_ratio),
            ONE / 10,
        );
        self.fov_update_rate = 0; // 0.0001
        self.calc_at_default(&at_eye_next, i32::from(y) * CAMERA_PERCENT, true);
        let mut next = at_eye;
        if self.charge_timer != 0 {
            self.charge_timer -= 1;
        } else {
            next.pitch = lerp_ceil_s(deg_to_binang(50), at_eye.pitch, 82, 2);
            // rTarget in Q8; a fiftieth of the difference is the 0.02 step without the Q12 rate's rounding.
            next.r += ((i32::from(r) * 100 * CAMERA_PERCENT >> 4) - at_eye.r) / 50;
        }
        self.held_geo = next;
        self.eye_next = add_geo(self.at, &next);
        self.eye = self.eye_next;
        self.dist = next.r << 4;
        let open = 80 * ONE - self.fov;
        self.fov = if open.abs() >= ONE { self.fov + open / 50 } else { 80 * ONE };
        self.roll = 0;
        self.row_end(ONE / 5);
    }

    // ── Camera_Parallel1 (CAM_SET_NORMAL0's Z_PARALLEL mode) ────────────────

    /// `sSetNormal0ModeZParallelData` (the dungeon rows differ only in distance): yOffset -20, dist 250, pitch 0, yaw 0
    /// (behind the player: PARALLEL1_FLAG_1), unk_08 5, unk_0C 5, fov 45,
    /// unk_14 0.50, flags 3|1, unk_18 -40, unk_1C 0.20.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn parallel1(&mut self, col: Option<&Col>) {
        let scale = CAMERA_SCALE;
        let swim = self.setting == CAM_SET_NORMAL3;
        let y_offset = if swim { -scale / 2 } else if self.setting == CAM_SET_NORMAL1 { 0 } else { fixed::mul((-20 * ONE) / 100, scale) };
        let distance = match self.setting {
            CAM_SET_DUNGEON0 | CAM_SET_DUNGEON1 => 3 * ONE / 2,
            CAM_SET_DUNGEON2 => 2 * ONE,
            _ => 5 * ONE / 2,
        };
        let dist_target = fixed::mul(distance, scale);
        let pitch_target = if swim { deg_to_binang(70) } else { 0 };
        let unk_08 = if swim { 15 * ONE } else { 5 * ONE };
        let fov_target = if swim { 60 * ONE } else { 45 * ONE };
        let unk_14 = if swim { ONE } else { ONE / 2 };

        let at_eye = Self::parallel_ray(self.at, self.eye);
        let at_eye_next = Self::parallel_ray(self.at, self.eye_next);

        if self.anim_state == 0 {
            self.para.slope_pitch_adj = 0;
            self.para.anim_timer = CAM_DEFAULT_ANIM_TIME;
            self.jump_y = self.player_pos[1] - self.pos_delta_y;
            self.anim_state = 1;
        }
        if self.para.anim_timer != 0 {
            // PARALLEL1_FLAG_1: rotate to `yawTarget` degrees from behind the player.
            self.para.yaw_target = self.player_yaw.wrapping_sub(0x7FFF);
        }

        let sp_b8 = fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_XZ, self.speed_ratio);
        let sp_b4 = fixed::mul(CAM_UPDATE_RATE_STEP_SCALE_Y, self.speed_ratio);
        self.r_update_rate_inv = lerp_ceil(CAM_R_UPDATE_RATE_INV, self.r_update_rate_inv, sp_b8, ONE / 10);
        self.yaw_update_rate_inv = lerp_ceil(unk_08, self.yaw_update_rate_inv, sp_b8, ONE / 10);
        self.pitch_update_rate_inv = lerp_ceil(2 * ONE, self.pitch_update_rate_inv, sp_b4, ONE / 10);
        self.xz_offset_update_rate = lerp_ceil(CAM_XZ_OFFSET_UPDATE_RATE, self.xz_offset_update_rate, sp_b8, ONE / 10);
        self.y_offset_update_rate = lerp_ceil(CAM_Y_OFFSET_UPDATE_RATE, self.y_offset_update_rate, sp_b4, ONE / 10);
        self.fov_update_rate = lerp_ceil(
            CAM_FOV_UPDATE_RATE,
            self.fov_update_rate,
            fixed::mul(self.speed_ratio, ONE / 20),
            ONE / 10,
        );

        // PARALLEL1_FLAG_0 (slope pitch) is not set for this data.
        self.para.slope_pitch_adj = 0;

        // Camera_Parallel1 saves the last grounded height. The airborne
        // branch shares func_800458D4 with Jump1, with its own lower offset
        // and slower at-target scale. Swimming uses the grounded branch.
        let grounded = swim || self.player_pos[1] == self.player_ground_y;
        if grounded {
            self.jump_y = self.player_pos[1];
            self.calc_at_default(&at_eye_next, y_offset, false);
        } else {
            self.calc_at_jump(fixed::mul((-40 * ONE) / 100, scale));
        }

        let mut sp_a8;
        if self.para.anim_timer != 0 {
            let t = self.para.anim_timer;
            let tangle = ((t + 1) * t) >> 1;
            let d = self.para.yaw_target.wrapping_sub(at_eye.yaw) as i32;
            sp_a8 = Geo {
                yaw: at_eye.yaw.wrapping_add(((d / tangle) * t) as i16),
                pitch: at_eye.pitch,
                r: at_eye.r,
            };
            self.para.anim_timer -= 1;
        } else {
            self.dist = lerp_ceil(dist_target, self.dist, fixed::div(ONE, self.r_update_rate_inv), 2 * ONE);
            sp_a8 = at_eye_next;
            sp_a8.r = self.dist >> 4;
            sp_a8.yaw = lerp_ceil_s(self.para.yaw_target, at_eye_next.yaw, (8 * ONE) / 10, 0xA);
            sp_a8.pitch = lerp_ceil_s(
                pitch_target,
                at_eye_next.pitch,
                fixed::div(ONE, self.pitch_update_rate_inv),
                4,
            );
            if sp_a8.pitch as i32 > CAM_MAX_PITCH {
                sp_a8.pitch = CAM_MAX_PITCH as i16;
            }
            if (sp_a8.pitch as i32) < CAM_MIN_PITCH_1 {
                sp_a8.pitch = CAM_MIN_PITCH_1 as i16;
            }
        }
        self.eye_next = add_geo(self.at, &sp_a8);
        let mut probe = ColChk {
            pos: self.eye_next,
            norm: [0, 0, 0],
            poly: None,
            geo_norm: Geo::default(),
        };
        self.bg_check_info(self.at, &mut probe, col);
        self.eye = probe.pos;

        self.fov = lerp_ceil(fov_target, self.fov, self.fov_update_rate, ONE);
        self.roll = lerp_ceil_s(0, self.roll, ONE / 2, 0xA);
        self.at_lerp_step_scale = self.clamp_lerp_scale(if grounded { unk_14 } else { ONE / 5 });

        // Camera_Update's default inputDir (sUpdateCameraDirection == 0).
        let g = Self::parallel_ray(self.eye, self.at);
        self.input_dir_pitch = g.pitch;
        self.input_dir_yaw = g.yaw;
    }

    /// The Z swing can put the eye within 12 units of a wall. Keep four
    /// fractional bits here so a sub-unit sideways offset cannot turn
    /// into an entire unit of yaw error. Longer rays use normal world
    /// precision to keep the sum of all three squares within i32.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn parallel_ray(a: [i32; 3], b: [i32; 3]) -> Geo {
        let d = |i: usize| b[i] - a[i];
        let (x, y, z) = (d(0), d(1), d(2));
        if (x.unsigned_abs() | y.unsigned_abs() | z.unsigned_abs()) >= 1024 << 8 {
            return geo_between(a, b);
        }
        let mut g = geo_of((x + 8) >> 4, (y + 8) >> 4, (z + 8) >> 4);
        g.r >>= 4;
        g
    }

    // ── Helpers ─────────────────────────────────────────────────────────────

    /// `Camera_CalcAtDefault`.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn calc_at_default(&mut self, eye_at_dir: &Geo, y_offset: i32, calc_slope_y_adj: bool) {
        let mut target_y = PLAYER_HEIGHT * ONE + y_offset; // Q12
        if calc_slope_y_adj {
            let adj = self.calc_slope_y_adj(self.player_yaw, eye_at_dir.yaw, CAM_SLOPE_Y_ADJ_AMOUNT);
            target_y -= clamp_max(adj, PLAYER_HEIGHT * ONE);
        }
        self.at_step(target_y >> 4, self.y_offset_update_rate, self.xz_offset_update_rate);
    }

    /// `func_800458D4` with no slope term. The offset's height target loses the height
    /// Link gained since he last stood (`jump_y`): all of it while the line from the eye to that height is between OREG(33) and
    /// OREG(32) (-10 and 20 degrees), less by the sine of the excess beyond. The offset steps at OREG(29) and OREG(30), 0.5.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn calc_at_jump(&mut self, y_offset: i32) {
        let delta = self.player_pos[1] - self.jump_y; // Q8
        let xz = fixed::hypot((self.at[0] - self.eye[0]) >> 4, (self.at[2] - self.eye[2]) >> 4); // Q4
        let angle = i32::from(fixed::atan2s(xz, delta >> 4));
        let (up, down) = (3641, -1820);
        let part = if angle > up { ONE - fixed::sin((angle - up) as i16) } else if angle < down { ONE - fixed::sin((down - angle) as i16) } else { ONE };
        self.at_step((PLAYER_HEIGHT << 8) + (y_offset >> 4) - fixed::mul(delta, part), ONE / 2, ONE / 2);
    }

    /// The end `Camera_CalcAtDefault` and `func_800458D4` share: the offset steps to (0, `target_y`, 0) (Q8) at the two rates
    /// (`Camera_LERPCeilVec3f`, 0.1), then `at` steps to Link plus the offset.
    #[inline(never)]
    #[optimize(size)]
    // Keep this shared interpolation helper resident to fit the Tree room 5 camera lease.
    fn at_step(&mut self, target_y: i32, y_rate: i32, xz_rate: i32) {
        let min = ONE / 10 >> 4; // 0.1 unit in Q8
        self.player_to_at_offset[0] = lerp_ceil(0, self.player_to_at_offset[0], xz_rate, min);
        self.player_to_at_offset[1] = lerp_ceil(target_y, self.player_to_at_offset[1], y_rate, min);
        self.player_to_at_offset[2] = lerp_ceil(0, self.player_to_at_offset[2], xz_rate, min);
        let at_target = [
            self.player_pos[0] + self.player_to_at_offset[0],
            self.player_pos[1] + self.player_to_at_offset[1],
            self.player_pos[2] + self.player_to_at_offset[2],
        ];
        let min2 = (ONE / 5) >> 4; // 0.2 unit in Q8
        for i in 0..3 {
            self.at[i] = lerp_ceil(at_target[i], self.at[i], self.at_lerp_step_scale, min2);
        }
    }

    /// `Camera_CalcSlopeYAdj(floorNorm, playerYRot, eyeAtYaw, adjAmt)` (Q12).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn calc_slope_y_adj(&self, player_yaw: i16, eye_at_yaw: i16, adj_amt: i32) -> i32 {
        let n = self.floor_norm;
        // OLib_Vec3fToVecGeo(floorNorm): pitch = elevation, yaw = atan2(x, z).
        let g = geo_of(n[0], n[1], n[2]);
        let tmp = fixed::mul(fixed::cos(g.pitch), fixed::cos(player_yaw.wrapping_sub(g.yaw)));
        fixed::mul(tmp.abs() * adj_amt, fixed::cos(player_yaw.wrapping_sub(eye_at_yaw)))
    }

    /// `Camera_ClampDist` (Q12 units).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn clamp_dist(&mut self, dist: i32, min: i32, max: i32, timer: i32) -> i32 {
        let (dist_target, r_target) = if dist < min {
            (min, if timer != 0 { CAM_R_UPDATE_RATE_INV / 2 } else { CAM_R_UPDATE_RATE_INV })
        } else if max < dist {
            (max, if timer != 0 { CAM_R_UPDATE_RATE_INV / 2 } else { CAM_R_UPDATE_RATE_INV })
        } else {
            (dist, if timer != 0 { CAM_R_UPDATE_RATE_INV } else { ONE })
        };
        self.r_update_rate_inv = lerp_ceil(r_target, self.r_update_rate_inv, CAM_UPDATE_RATE_STEP_SCALE_XZ, ONE / 10);
        lerp_ceil(dist_target, self.dist, fixed::div(ONE, self.r_update_rate_inv), ONE / 5)
    }

    /// `Camera_CalcDefaultPitch`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn default_pitch(&self, cur: i16, pitch_target: i16, slope_adj: i16) -> i16 {
        let abs_cur = cur.unsigned_abs() as i32;
        let phi = if slope_adj > 0 {
            (fixed::mul(fixed::cos(slope_adj), slope_adj as i32)) as i16
        } else {
            slope_adj
        };
        let target = pitch_target.wrapping_sub(phi);
        let step_scale = if (target.unsigned_abs() as i32) < abs_cur {
            fixed::mul(fixed::div(ONE, self.pitch_update_rate_inv), 3 * ONE)
        } else {
            let t = fixed::div(abs_cur * ONE, CAM_MAX_PITCH * ONE);
            let pad = interpolate_curve((8 * ONE) / 10, ONE - t);
            fixed::mul(fixed::div(ONE, self.pitch_update_rate_inv), pad)
        };
        lerp_ceil_s(target, cur, step_scale, 0xA)
    }

    /// `Camera_CalcDefaultYaw`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn default_yaw(&self, cur: i16, target: i16, arg3: i32, accel: i32) -> i16 {
        let ang_delta = target.wrapping_sub(cur.wrapping_sub(0x7FFF)) as i32;
        let speed_t = if self.xz_speed > 4 {
            // COLPOLY_GET_NORMAL((s16)(angDelta - 0x7FFF)) = that / 32767
            let v = (ang_delta as i16).wrapping_sub(0x7FFF) as i32;
            (v << 12) / 32767
        } else {
            CAM_GLOBAL_48
        };
        let upd_speed = interpolate_curve(arg3, speed_t);
        let mut velocity = upd_speed + fixed::mul(ONE - upd_speed, accel);
        if velocity < 0 {
            velocity = 0;
        }
        let vel_factor = interpolate_curve(ONE / 2, self.speed_ratio);
        let yaw_upd_rate = fixed::div(ONE, self.yaw_update_rate_inv);
        let step = fixed::mul(fixed::mul(fixed::mul(ang_delta * ONE, velocity), vel_factor), yaw_upd_rate) >> 12;
        cur.wrapping_add(step as i16)
    }

    /// `Camera_ClampLERPScale`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn clamp_lerp_scale(&self, max: i32) -> i32 {
        if self.at_lerp_step_scale < CAM_AT_LERP_STEP_SCALE_MIN {
            CAM_AT_LERP_STEP_SCALE_MIN
        } else if self.at_lerp_step_scale >= max {
            max
        } else {
            fixed::mul(CAM_AT_LERP_STEP_SCALE_FAC, self.at_lerp_step_scale)
        }
    }

    /// `Camera_GetPitchAdjFromFloorHeightDiffs`: look up/down the slope ahead
    /// by sampling the floor 1x and 2.5x the player height along `view_yaw`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn pitch_adj_from_floor(&mut self, view_yaw: i16, init: bool, col: Option<&Col>) -> i16 {
        let fx = fixed::sin(view_yaw);
        let fz = fixed::cos(view_yaw);
        let ph = PLAYER_HEIGHT * ONE;
        let check_offset_y = fixed::mul(ph, CAM_PITCH_FLOOR_CHECK_OFFSET_Y_FAC) >> 4; // Q8
        let mut near_dist = fixed::mul(ph, CAM_PITCH_FLOOR_CHECK_NEAR_DIST_FAC); // Q12
        let far_dist = fixed::mul(ph, CAM_PITCH_FLOOR_CHECK_FAR_DIST_FAC); // Q12
        let player_pos = [self.player_pos[0], self.player_ground_y + check_offset_y, self.player_pos[2]];
        let near_pos = [
            player_pos[0] + (fixed::mul(near_dist, fx) >> 4),
            player_pos[1],
            player_pos[2] + (fixed::mul(near_dist, fz) >> 4),
        ];
        if init || self.frames % 2 == 0 {
            self.far_chk.pos = [
                player_pos[0] + (fixed::mul(far_dist, fx) >> 4),
                player_pos[1],
                player_pos[2] + (fixed::mul(far_dist, fz) >> 4),
            ];
            let mut chk = self.far_chk;
            self.bg_check_info(player_pos, &mut chk, col);
            self.far_chk = chk;
            if init {
                self.floor_y_near = self.player_ground_y;
                self.floor_y_far = self.player_ground_y;
            }
        } else {
            let dx = (self.far_chk.pos[0] - player_pos[0]) >> 8;
            let dz = (self.far_chk.pos[2] - player_pos[2]) >> 8;
            let far_actual = fixed::hypot(dx, dz) * ONE;
            let n = self.far_chk.norm;
            self.far_chk.pos[0] += (n[0] * 5) >> 4;
            self.far_chk.pos[1] += (n[1] * 5) >> 4;
            self.far_chk.pos[2] += (n[2] * 5) >> 4;
            // Camera_GetFloorYLayer: reject a "floor" above the player's ground
            // that is not a real floor poly (a wall the ray clipped), and look
            // below a non-solid FLOOR_TYPE_1 surface, up to 3 times.
            let ground_y = self.player_ground_y;
            if near_dist > far_actual {
                near_dist = far_actual;
                let y = camera_floor_at(col, ground_y, self.far_chk.pos);
                self.floor_y_near = y;
                self.floor_y_far = y;
            } else {
                self.floor_y_near = camera_floor_at(col, ground_y, near_pos);
                self.floor_y_far = camera_floor_at(col, ground_y, self.far_chk.pos);
            }
            if self.floor_y_near == BGCHECK_Y_MIN << 8 {
                self.floor_y_near = self.player_ground_y;
            }
            if self.floor_y_far == BGCHECK_Y_MIN << 8 {
                self.floor_y_far = self.floor_y_near;
            }
        }
        // pitchNear = atan(0.8 * (nearY - groundY) / nearDist), pitchFar likewise
        // with 0.2 (integer units for the atan).
        let dn = ((self.floor_y_near - self.player_ground_y) >> 8) * 8 / 10;
        let df = ((self.floor_y_far - self.player_ground_y) >> 8) * 2 / 10;
        let pitch_near = fixed::atan2s(near_dist >> 12, dn);
        let pitch_far = fixed::atan2s(far_dist >> 12, df);
        pitch_near.wrapping_add(pitch_far)
    }

    /// `Camera_BGCheckInfo(from, to)`: line-test `from -> to` (8 units past
    /// `to`) against the camera mesh; on a hit move `to` one unit off the poly
    /// along its normal and return non-zero. With no hit, also refuse to sink
    /// below the floor under `to` (`BgCheck_CameraRaycastDown2`).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn bg_check_info(&self, from: [i32; 3], to: &mut ColChk, col: Option<&Col>) -> i32 {
        let Some(c) = col else {
            let d = geo_between(from, to.pos);
            let dir = unit_of(from, to.pos);
            to.norm = [-dir[0], -dir[1], -dir[2]];
            let _ = d;
            return 0;
        };
        let mut g = geo_between(from, to.pos);
        g.r += 8 << 8;
        let to_point = add_geo(from, &g);
        let a = [from[0] >> 8, from[1] >> 8, from[2] >> 8];
        let b = [to_point[0] >> 8, to_point[1] >> 8, to_point[2] >> 8];
        let (new_pos, poly) = match c.camera_bg_line_test(a, b) {
            Some(hit) => ([hit.pos[0] << 8, hit.pos[1] << 8, hit.pos[2] << 8], hit.poly),
            None => {
                let dir = unit_of(from, to.pos);
                to.norm = [-dir[0], -dir[1], -dir[2]];
                let p = [to.pos[0] >> 8, (to.pos[1] >> 8) + 5, to.pos[2] >> 8];
                match c.camera_floor(p[0], p[1], p[2]) {
                    Some((fy, fpoly)) if (to.pos[1] >> 8) - fy <= 5 => {
                        // Sitting on / under the floor: lift onto it.
                        ([to.pos[0], (fy + 1) << 8, to.pos[2]], fpoly)
                    }
                    _ => {
                        to.pos[0] += to.norm[0] >> 4;
                        to.pos[1] += to.norm[1] >> 4;
                        to.pos[2] += to.norm[2] >> 4;
                        return 0;
                    }
                }
            }
        };
        let n = c.normal(poly);
        to.norm = [n[0] >> 3, n[1] >> 3, n[2] >> 3]; // Q15 -> Q12
        to.poly = Some(poly);
        to.pos = [
            new_pos[0] + (to.norm[0] >> 4),
            new_pos[1] + (to.norm[1] >> 4),
            new_pos[2] + (to.norm[2] >> 4),
        ];
        1
    }

    /// `func_80045508` and the two corner cases in `func_80046E20`.
    /// A reverse ray must hit a different face at 60..120 degrees to
    /// the first. All polygons returned by bg_check_info are static.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[inline(never)]
    #[optimize(size)]
    fn peek_corner(&mut self, col: &Col, front: &mut ColChk, adj: &Geo) -> bool {
        let mut back = *front;
        back.pos = self.at;
        // func_80045508 keeps the zero eyeAtBgId after an eyeNext miss.
        // Even a hit from the previous eye then differs from atEyeBgId,
        // so the result stays case 3. The extra ray has no side effects.
        if self.bg_check_info(self.eye_next, &mut back, Some(col)) == 0 { return false; }
        let (Some(i), Some(j)) = (front.poly, back.poly) else { return false };
        if i == j { return false; }
        let Some(corner) = corner_point(self.at, self.eye_next, &col.polys()[i as usize], &col.polys()[j as usize]) else {
            return false;
        };
        self.rw.swing.swing_update_rate = ONE * 3 / 2; // CAM_GLOBAL_10
        self.rw.swing.unk_18 = 1;
        self.rw.swing.at_eye_poly = back.poly;
        let mut near = corner;
        let mut far = corner;
        for k in 0..3 {
            let step = (front.norm[k] + back.norm[k]) >> 4;
            near[k] += step;
            far[k] -= step;
        }
        let mut peek = geo_between(self.at, near);
        peek.r = adj.r;
        let mut probe = ColChk { pos: add_geo(self.at, &peek), geo_norm: Geo::default(), ..back };
        if self.bg_check_info(self.at, &mut probe, Some(col)) != 0 {
            // The new eye would be obstructed. The ordinary response uses
            // this hit and restores the previous swing timer.
            self.eye = probe.pos;
            *front = probe;
            return false;
        }
        peek.yaw = peek.yaw.wrapping_add(adj.yaw.wrapping_sub(peek.yaw) >> 1);
        peek.pitch = peek.pitch.wrapping_add(adj.pitch.wrapping_sub(peek.pitch) >> 1);
        self.eye = add_geo(self.at, &peek);
        let aim = if front.geo_norm.pitch < 0x2AA8 { &peek } else { adj };
        self.rw.swing.unk_16 = aim.yaw;
        self.rw.swing.unk_14 = aim.pitch;
        peek = geo_between(self.at, far);
        peek.r = adj.r;
        self.eye_next = add_geo(self.at, &peek);
        true
    }

    /// `func_80046E20` with `func_80045508`: the moving-camera collision response.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    fn swing(&mut self, eye_adj: &Geo, min_dist: i32, arg3: i32, arg4: &mut i32, col: Option<&Col>) {
        // func_80045508: at -> eyeNext.
        let mut at_eye_chk = ColChk {
            pos: self.eye_next,
            norm: [0, 0, 0],
            poly: None,
            geo_norm: Geo::default(),
        };
        let at_eye_hit = self.bg_check_info(self.at, &mut at_eye_chk, col);
        let mut case = 0;
        if at_eye_hit != 0 {
            at_eye_chk.geo_norm = geo_of(at_eye_chk.norm[0], at_eye_chk.norm[1], at_eye_chk.norm[2]);
            if at_eye_chk.geo_norm.pitch >= 0x2EE1 {
                at_eye_chk.geo_norm.yaw = eye_adj.yaw;
            }
            case = if col.is_some_and(|c| self.peek_corner(c, &mut at_eye_chk, eye_adj)) { 2 } else { 3 };
        }

        match case {
            2 | 3 | 6 => {
                let d = geo_between(self.at, at_eye_chk.pos).r;
                *arg4 = if d >= min_dist >> 4 { ONE } else { fixed::div(d << 4, min_dist) };
                if case == 2 { return; }
                let d = d >> 8;
                if self.rw.swing.unk_18 != 0 {
                    self.rw.swing.swing_update_rate_timer = CAM_GLOBAL_52;
                    self.rw.swing.unk_18 = 0;
                    self.eye_next = self.eye;
                }
                // Never 0, however near the wall: the turn's step divides by it (the original's floats give an endless step there).
                self.rw.swing.swing_update_rate = fixed::mul(*arg4, arg3).max(ONE / 16);
                // eye = colChk.pos + norm * 1
                self.eye = [
                    at_eye_chk.pos[0] + (at_eye_chk.norm[0] >> 4),
                    at_eye_chk.pos[1] + (at_eye_chk.norm[1] >> 4),
                    at_eye_chk.pos[2] + (at_eye_chk.norm[2] >> 4),
                ];
                self.rw.swing.at_eye_poly = None;
                if d < CAM_GLOBAL_21 {
                    let g = Geo {
                        yaw: eye_adj.yaw,
                        pitch: (fixed::mul(fixed::sin(at_eye_chk.geo_norm.pitch.wrapping_add(0x3FFF)), 16380 * ONE) >> 12)
                            as i16,
                        r: fixed::mul((CAM_GLOBAL_21 - d) * ONE, CAM_GLOBAL_22) >> 4,
                    };
                    self.eye = add_geo(self.eye, &g);
                }
            }
            _ => {
                if self.rw.swing.unk_18 != 0 {
                    self.rw.swing.swing_update_rate_timer = CAM_GLOBAL_52;
                    self.eye_next = self.eye;
                    self.rw.swing.unk_18 = 0;
                }
                self.rw.swing.swing_update_rate = arg3;
                self.rw.swing.at_eye_poly = None;
                self.eye = [
                    at_eye_chk.pos[0] + (at_eye_chk.norm[0] >> 4),
                    at_eye_chk.pos[1] + (at_eye_chk.norm[1] >> 4),
                    at_eye_chk.pos[2] + (at_eye_chk.norm[2] >> 4),
                ];
            }
        }
    }
}

/// `Math3D_PlaneVsLineSegClosestPoint`. Find a point on the planes'
/// intersection closest to the line through at and eye. Relative to at,
/// write it as t*d + k*(v*n - u*m), where n and m are the plane normals,
/// u = n.d and v = m.d. The second term is perpendicular to both the
/// sight line and the corner edge. Solve the two plane equations for t,k.
/// Positions are Q8. Scale d by 1/256 to keep dot products in Q12.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
#[inline(never)]
#[optimize(size)]
fn corner_point(at: [i32; 3], eye: [i32; 3], a: &crate::collision::Poly, b: &crate::collision::Poly) -> Option<[i32; 3]> {
    use fixed::mul;
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[inline(never)]
    #[optimize(size)]
    fn plane(p: &crate::collision::Poly, at: [i32; 3]) -> ([i32; 3], i32) {
        let n = [p.nx as i32, p.ny as i32, p.nz as i32];
        let h = -((p.dist as i32) << 8) - psx_math::Wide::dot3(n, at).shr_i32(15);
        ([n[0] >> 3, n[1] >> 3, n[2] >> 3], h)
    }
    let (n, h) = plane(a, at);
    let (m, j) = plane(b, at);
    let dot = |x: [i32; 3], y: [i32; 3]| (x[0] * y[0] + x[1] * y[1] + x[2] * y[2]) >> 12;
    let g = dot(n, m);
    if g.abs() > ONE / 2 { return None; }
    let d = [(eye[0] - at[0]) >> 4, (eye[1] - at[1]) >> 4, (eye[2] - at[2]) >> 4];
    let (u, v) = (dot(n, d), dot(m, d));
    let (alpha, beta) = (u - mul(g, v), v - mul(g, u));
    let den = mul(u, alpha) + mul(v, beta);
    if den <= 0 { return None; }
    let t = fixed::div(mul(alpha, h) + mul(beta, j), den);
    let k = fixed::div(mul(v, h) - mul(u, j), den);
    let mut p = at;
    for i in 0..3 {
        p[i] += mul(t, d[i]) + mul(k, mul(v, n[i]) - mul(u, m[i]));
    }
    Some(p)
}

/// Unit direction `from -> to` (Q12) from Q8 points.
fn unit_of(from: [i32; 3], to: [i32; 3]) -> [i32; 3] {
    let d = [(to[0] - from[0]) >> 4, (to[1] - from[1]) >> 4, (to[2] - from[2]) >> 4]; // Q4
    let l = fixed::isqrt(((d[0] >> 4) * (d[0] >> 4)) + ((d[1] >> 4) * (d[1] >> 4)) + ((d[2] >> 4) * (d[2] >> 4)))
        .max(1); // units
    [(d[0] << 8) / l, (d[1] << 8) / l, (d[2] << 8) / l]
}

/// Original floor-layer query, explicitly owned by the camera bank rather
/// than a closure whose generated function can escape the parent section.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
fn camera_floor_at(col: Option<&Col>, ground_y: i32, p: [i32; 3]) -> i32 {
    let Some(c) = col else {
        return BGCHECK_Y_MIN << 8;
    };
    let mut y = p[1] >> 8;
    for _ in 0..3 {
        match c.camera_floor(p[0] >> 8, y, p[2] >> 8) {
            None => return BGCHECK_Y_MIN << 8,
            Some((fy, poly)) => {
                let ny = c.normal(poly)[1];
                if (fy << 8) > ground_y && ny <= 16383 {
                    return BGCHECK_Y_MIN << 8;
                }
                if c.surface(poly).floor_type() == 1 {
                    y = fy - 10;
                    continue;
                }
                return fy << 8;
            }
        }
    }
    BGCHECK_Y_MIN << 8
}

#[cfg(test)]
mod setting_tests {
    use super::*;

    #[test]
    fn battle_roll_turns_the_view_and_preserves_the_aim_and_field_of_view() {
        let mut cam = FollowCam::new([120, 60, -210], 0);
        cam.eye = [120 << 8, 95 << 8, -280 << 8];
        cam.at = [120 << 8, 95 << 8, -180 << 8];
        let level = cam.view();
        for angle in [-1091, -363, 0, 182, 364] {
            cam.roll = angle;
            let (r, t, fov) = cam.view();
            let mut expected = (level.0, level.1);
            titlecam::apply_roll(&mut expected, i32::from(angle));
            assert_eq!(r.m, expected.0.m);
            assert_eq!(t, expected.1);
            assert_eq!(r.m[2], level.0.m[2]);
            assert_eq!(fov, level.2);
        }
    }

    #[test]
    fn corner_projection_matches_perpendicular_planes_and_rejects_parallel_views() {
        use crate::collision::Poly;
        let x = Poly { v0: 0, v1: 1, v2: 2, ty: 0, nx: 32767, ny: 0, nz: 0, dist: -40 };
        let y = Poly { nx: 0, ny: 32767, dist: -50, ..x };
        let eye = [100 << 8; 3];
        let p = corner_point([0; 3], eye, &x, &y).unwrap();
        for (got, want) in p.into_iter().zip([40, 50, 45]) {
            assert!((got - (want << 8)).abs() < 64, "{p:?}");
        }
        assert_eq!(corner_point([0; 3], eye, &x, &x), None);
        assert_eq!(corner_point([0; 3], eye, &x, &Poly { nx: -32767, ..x }), None);
        assert_eq!(corner_point([0; 3], [0, 0, 200 << 8], &x, &y), None);
    }

    #[test]
    fn single_sided_obstruction_cannot_borrow_a_corner_from_the_previous_eye() {
        let bytes = std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap();
        let c = Col::new(&bytes).unwrap();
        let mut cam = FollowCam::new([-1300, 120, 220], 0);
        cam.at = [-1300, 162, 220].map(|v| v << 8);
        cam.eye = [-1100, 190, 220].map(|v| v << 8);
        cam.eye_next = [-1260, 190, 250].map(|v| v << 8);
        let mut front = ColChk { pos: cam.eye_next, norm: [0; 3], poly: None, geo_norm: Geo::default() };
        let mut back = ColChk { pos: cam.at, ..front };
        assert_ne!(cam.bg_check_info(cam.at, &mut front, Some(&c)), 0);
        assert_eq!(cam.bg_check_info(cam.eye_next, &mut back, Some(&c)), 0);
        back.pos = cam.at;
        assert_ne!(cam.bg_check_info(cam.eye, &mut back, Some(&c)), 0);
        assert_ne!(front.poly, back.poly);
        let adj = geo_between(cam.at, cam.eye_next);
        assert!(!cam.peek_corner(&c, &mut front, &adj));
        assert_eq!(cam.rw.swing.unk_18, 0);
    }

    #[test]
    fn kokiri_peek_tracks_oblique_walls_and_clears_after_collision() {
        let bytes = std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap();
        let c = Col::new(&bytes).unwrap();
        // Reference points (Q8) from the original closest-line calculation.
        // These cover a floor edge and both sides of the slanted wall.
        for (at, eye, i, j, expected) in [
            ([-1300, 42, -820], [-1160, 70, -960], 486, 293, [-327146, 15360, -214950]),
            ([-1300, 162, 60], [-1160, 190, 200], 232, 229, [-307197, 46923, 40394]),
            ([-1300, 162, 180], [-1100, 190, 180], 232, 229, [-307076, 49011, 42948]),
            ([-1300, 162, 220], [-1100, 190, 220], 232, 229, [-306782, 54101, 49173]),
            ([-1300, 162, 220], [-1300, 190, 420], 231, 256, [-342240, 53758, 87272]),
            ([-1300, 162, 260], [-1300, 190, 460], 231, 256, [-342938, 52828, 86668]),
        ] {
            assert_eq!(c.camera_bg_line_test(at, eye).unwrap().poly, i);
            assert_eq!(c.camera_bg_line_test(eye, at).unwrap().poly, j);
            let mut cam = FollowCam::new([at[0], at[1] - 42, at[2]], 0);
            cam.at = at.map(|v| v << 8);
            cam.eye_next = eye.map(|v| v << 8);
            cam.eye = cam.eye_next;
            let got = corner_point(cam.at, cam.eye_next, &c.polys()[i as usize], &c.polys()[j as usize]).unwrap();
            for (x, y) in got.into_iter().zip(expected) {
                assert!((x - y).abs() <= 256, "{at:?}: {got:?} vs {expected:?}");
            }
            let geo = geo_between(cam.at, cam.eye_next);
            let mut rate = ONE;
            cam.swing(&geo, 150 * ONE, ONE, &mut rate, Some(&c));
            assert_eq!(cam.rw.swing.unk_18, 1);
            assert_eq!(cam.rw.swing.at_eye_poly, Some(j));
            assert_eq!(cam.rw.swing.swing_update_rate, ONE * 3 / 2);
            assert_ne!(cam.eye, cam.eye_next);
            assert!((0..=ONE).contains(&rate));
            cam.swing(&geo, 150 * ONE, ONE, &mut rate, None);
            assert_eq!(cam.rw.swing.unk_18, 0);
            assert_eq!(cam.rw.swing.swing_update_rate_timer, CAM_GLOBAL_52);
            assert_eq!(cam.rw.swing.at_eye_poly, None);
        }
    }

    #[test]
    fn z_parallel_short_rays_retain_sub_unit_yaw_and_big_rays_stay_in_bounds() {
        for x in -2..=2 {
            let d = [x, 0, 12 << 8];
            let g = FollowCam::parallel_ray([0;3], d);
            assert_eq!(g.yaw, 0);
            assert_eq!(g.r, 12 << 8);
        }
        for x in [1023, 1024, 4400] {
            let d = [x << 8, -x << 8, x << 8];
            let g = FollowCam::parallel_ray([0;3], d);
            assert!((i32::from(g.yaw)-8192).abs() < 8);
            let r = (x as f64 * 3f64.sqrt() * 256.0) as i32;
            assert!((g.r-r).abs() < if x<1024 { 32 } else { 512 });
        }
    }

    #[test]
    fn z_parallel_tracks_the_takeoff_height_and_swimming_uses_its_own_row() {
        for setting in [CAM_SET_NORMAL0, CAM_SET_NORMAL1, CAM_SET_DUNGEON0, CAM_SET_DUNGEON1, CAM_SET_DUNGEON2] {
            let mut cam = FollowCam::new([0, 80, 0], 0);
            cam.setting = setting;
            cam.player_pos[1] += 10 << 8;
            cam.pos_delta_y = 10 << 8;
            cam.at_lerp_step_scale = ONE / 2;
            cam.parallel1(None);
            assert_eq!(cam.jump_y, 80 << 8);
            assert_eq!(cam.at_lerp_step_scale, ONE / 5);
            let lower = (PLAYER_HEIGHT << 8) + (fixed::mul((-40 * ONE) / 100, CAMERA_SCALE) >> 4) - (10 << 8);
            assert_eq!(cam.player_to_at_offset[1], ((PLAYER_HEIGHT << 8) + lower) / 2);
            cam.player_ground_y = cam.player_pos[1];
            cam.parallel1(None);
            assert_eq!(cam.jump_y, 90 << 8);
        }
        let mut cam = FollowCam::new([0, 80, 0], 0);
        cam.setting = CAM_SET_NORMAL3;
        cam.player_ground_y = 0;
        cam.speed_ratio = ONE;
        for _ in 0..60 { cam.parallel1(None); }
        assert_eq!(cam.fov, 60 * ONE);
        assert_eq!(cam.jump_y, 80 << 8);
        assert_eq!(cam.at_lerp_step_scale, ONE);
        let pitch = FollowCam::parallel_ray(cam.at, cam.eye).pitch;
        assert!((pitch - deg_to_binang(70)).abs() < 48, "{pitch}");
    }

    #[test]
    fn dive_pivots_at_the_water_surface_and_releases_on_ascent() {
        let mut c = FollowCam::new([0, 80, 0], 0);
        c.at = [0, 80 << 8, 0];
        c.eye = [0, 120 << 8, 40 << 8];
        c.eye_next = c.eye;
        let anchor = c.eye;
        for _ in 0..50 { c.update([0, -10, 0], 0, None, false, None, CAM_SET_PIVOT_WATER_SURFACE); }
        assert_eq!(c.eye_next, anchor);
        assert!((c.eye[1] - anchor[1]).abs() < 256);
        assert!((c.eye[2] - (60 << 8)).abs() < 256);
        assert!(c.at[1] < 30 << 8);
        assert_eq!(c.fov, 60 * ONE);
        for _ in 0..50 { c.update([0, -10, 0], 0, None, true, None, CAM_SET_PIVOT_WATER_SURFACE); }
        assert_eq!(c.eye_next, anchor);
        assert_eq!(c.fov, 100 * ONE);
        assert!((c.dist - 45 * ONE).abs() < ONE);
        c.update([0, 80, 0], 0, None, false, None, CAM_SET_NORMAL3);
        assert_eq!(c.setting, CAM_SET_NORMAL3);
        assert_ne!(c.eye_next, anchor);
    }

    #[test]
    fn modern_orbit_respects_dead_zone_and_target_lock() {
        for (stick, lock) in [([152, 104], false), ([255, 0], true)] {
            let mut base = FollowCam::new([0; 3], 0);
            let mut cam = FollowCam::new([0; 3], 0);
            cam.orbit = stick;
            for _ in 0..60 {
                base.update([0; 3], 0, None, lock, None, CAM_SET_NORMAL0);
                cam.update([0; 3], 0, None, lock, None, CAM_SET_NORMAL0);
                assert_eq!((cam.eye, cam.at, cam.input_dir_yaw), (base.eye, base.at, base.input_dir_yaw));
            }
        }
    }

    #[test]
    fn modern_orbit_turns_in_both_directions_and_stops_at_pitch_limits() {
        for (x, y, sign) in [(255, 0, -1), (0, 255, 1)] {
            let mut cam = FollowCam::new([0; 3], 0);
            for _ in 0..60 { cam.update([0; 3], 0, None, false, None, CAM_SET_NORMAL0); }
            cam.orbit = [x, y];
            for _ in 0..40 {
                let before = cam.input_dir_yaw;
                cam.update([0; 3], 0, None, false, None, CAM_SET_NORMAL0);
                let delta = cam.input_dir_yaw.wrapping_sub(before);
                assert!((800..1600).contains(&(sign * delta)), "delta {delta}");
            }
            let pitch = FollowCam::parallel_ray(cam.at, cam.eye).pitch;
            let limit = if y == 0 { -0x1800 } else { 0x3000 };
            assert!((pitch - limit).abs() < 128, "pitch {pitch}");
        }
    }

    #[test]
    fn signed_camera_lerp_matches_native_binary_angle_steps() {
        // z_camera.c Camera_LERPCeilS narrows target - current first.
        // Include fractional negative steps, both sides of minDiff, and
        // large products where float multiplication rounds before the cast.
        let mut errors = [0usize; 2];
        for scale in [82, 102, 205, 409, 512, 819, 1024, 2048, 3276, 4096] {
            for delta in i16::MIN..=i16::MAX {
                let cur = if delta < 0 { i16::MIN + 15 } else { i16::MAX - 15 };
                let target = cur.wrapping_add(delta);
                let expected = if delta.unsigned_abs() < 10 { target } else {
                    let step = f32::from(delta) * (scale as f32 / 4096.0) + 0.5;
                    cur.wrapping_add(step as i16)
                };
                errors[0] += usize::from(lerp_ceil_s(target, cur, scale, 10) != expected);
                let focus = crate::focus_camera::lerp_angle(target, cur, crate::nf::S(scale), 10);
                errors[1] += usize::from(focus != expected);
            }
        }
        assert_eq!(errors, [0, 0], "follow and focused camera errors");
    }

    #[test]
    fn lift_quake_offsets_only_screen_y_for_the_original_timer_window() {
        let mut cam = FollowCam::new([0; 3], 0);
        cam.eye = [120 << 8, 90 << 8, 40 << 8];
        let (r, t, h) = cam.view();
        cam.request_lift_quake();
        // Nearest world unit to 2*sin(timer*10000), timer 20..2, expiry and idle.
        for dy in [1, -1, -2, -1, 1, 2, 2, 0, -2, -2, 0, 1, 2, 1, -1, -2, -1, 1, 2, 0, 0] {
            cam.quake_tick();
            let (rotation, translation, projection) = cam.view();
            assert_eq!(rotation.m, r.m);
            assert_eq!(translation, [t[0], t[1] + dy, t[2]]);
            assert_eq!(projection, h);
        }
    }

    #[test]
    fn pitch_targets_match_camera_rounding() {
        for (deg, pitch) in [(0, 0), (5, 910), (10, 1820), (20, 3641), (40, 7282), (70, 12743)] {
            assert_eq!(deg_to_binang(deg), pitch);
        }
    }

    #[test]
    fn compact_rows_preserve_the_height_reload_rounding() {
        assert!(core::mem::size_of::<Norm1Data>() <= 12);
        let h = PLAYER_HEIGHT * ONE;
        let norm = ONE + CAM_YOFFSET_NORM - fixed::mul(CAM_YOFFSET_NORM, fixed::div(68 * ONE, h));
        assert_eq!(Y_NORMAL, norm);
        assert_eq!(CAMERA_SCALE, fixed::mul(h, norm));
        assert_eq!(CAMERA_PERCENT, fixed::mul(norm, h / 100));
    }

    #[test]
    fn field_and_dungeon_floors_replace_crawl_parameters() {
        let mut cam = FollowCam::new([0; 3], 0);
        for (setting, offset, min, max, slope) in [
            (2, 0, 200, 400, true),
            (4, -40, 150, 150, true),
            (62, -20, 350, 350, true),
            (65, -20, 200, 300, false),
        ] {
            cam.request_setting(CAM_SET_CRAWLSPACE);
            cam.request_setting(setting);
            assert_eq!(cam.setting, setting);
            assert_eq!(cam.ro.y_offset, offset * CAMERA_PERCENT);
            assert_eq!(cam.ro.dist_min, min * CAMERA_PERCENT);
            assert_eq!(cam.ro.dist_max, max * CAMERA_PERCENT);
            assert_eq!(cam.ro.slope_pitch_adj, slope);
        }
    }

    /// The original's float arithmetic for the two rows below (z_camera.c), without collision: a host reference for the Q12 port.
    struct Reference {
        at: [f64; 3], eye: [f64; 3], eye_next: [f64; 3], pos: [f64; 3], offset: [f64; 3],
        speed_ratio: f64, yaw_inv: f64, r_inv: f64, pitch_inv: f64, xz_rate: f64, y_rate: f64, fov_rate: f64, at_scale: f64,
        dist: f64, fov: f64, timer: i32, anim: i32, jump_y: f64,
    }
    fn height() -> f64 { f64::from(PLAYER_HEIGHT) }
    fn y_normal() -> f64 { 1.0 - 0.1 + 0.1 * (68.0 / height()) }
    // Nearest, where CAM_DEG_TO_BINANG adds 0.5 and truncates: a negative angle read back every update would creep a binang a tick
    // here, which the original's table sines hide and which is far below what a player sees (0.005 degrees).
    fn binang(radians: f64) -> i16 { (radians.to_degrees() * (65536.0 / 360.0)).round() as i32 as i16 }
    fn radians(angle: i16) -> f64 { f64::from(angle) * (core::f64::consts::PI / 32768.0) }
    fn geo(a: [f64; 3], b: [f64; 3]) -> (f64, i16, i16) {
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let xz = (d[0] * d[0] + d[2] * d[2]).sqrt();
        ((xz * xz + d[1] * d[1]).sqrt(), binang(d[1].atan2(xz)), binang(d[0].atan2(d[2])))
    }
    fn add(a: [f64; 3], (r, pitch, yaw): (f64, i16, i16)) -> [f64; 3] {
        let (p, y) = (radians(pitch), radians(yaw));
        [a[0] + r * p.cos() * y.sin(), a[1] + r * p.sin(), a[2] + r * p.cos() * y.cos()]
    }
    fn lerp(target: f64, cur: f64, scale: f64, min: f64) -> f64 {
        if (target - cur).abs() >= min { cur + (target - cur) * scale } else { target }
    }
    fn lerp_s(target: i16, cur: i16, scale: f64, min: i16) -> i16 {
        let diff = target.wrapping_sub(cur);
        if diff.unsigned_abs() >= min as u16 { cur.wrapping_add((f64::from(diff) * scale + 0.5) as i32 as i16) } else { target }
    }
    impl Reference {
        fn new(pos: [i32; 3], yaw: i16) -> Self {
            let pos = pos.map(f64::from);
            let at = [pos[0], pos[1] + height(), pos[2]];
            let eye = add(at, (180.0, 0x71C, yaw.wrapping_sub(0x7FFF)));
            Reference { at, eye, eye_next: eye, pos, offset: [0.0, height(), 0.0], speed_ratio: 0.0, yaw_inv: 10.0, r_inv: 10.0,
                pitch_inv: 16.0, xz_rate: 0.05, y_rate: 0.05, fov_rate: 0.05, at_scale: 1.0, dist: 180.0, fov: 60.0, timer: 0, anim: 0, jump_y: pos[1] }
        }
        fn track(&mut self, pos: [i32; 3]) {
            let pos = pos.map(f64::from);
            let speed = ((pos[0] - self.pos[0]).powi(2) + (pos[2] - self.pos[2]).powi(2)).sqrt();
            self.speed_ratio = (speed / (5.5 * 1.5)).min(1.0);
            self.pos = pos;
        }
        /// `Camera_CalcAtDefault` on a level floor.
        fn at_default(&mut self, y_offset: f64) {
            let target = [0.0, height() + y_offset, 0.0];
            for k in 0..3 {
                self.offset[k] = lerp(target[k], self.offset[k], if k == 1 { self.y_rate } else { self.xz_rate }, 0.1);
                self.at[k] = lerp(self.pos[k] + self.offset[k], self.at[k], self.at_scale, 0.2);
            }
        }
        /// `func_800458D4` on a level floor: the offset loses the height gained since `held` (all of it while the line from the eye
        /// to that height stays between OREG(33) and OREG(32), -10 and 20 degrees; less beyond), at OREG(29) and OREG(30), 0.5.
        fn at_jump(&mut self, y_offset: f64) {
            let delta = self.pos[1] - self.jump_y;
            let xz = ((self.at[0] - self.eye[0]).powi(2) + (self.at[2] - self.eye[2]).powi(2)).sqrt();
            let angle = delta.atan2(xz);
            let (up, down) = (20.0_f64.to_radians(), (-10.0_f64).to_radians());
            let part = if angle > up { 1.0 - (angle - up).sin() } else if angle < down { 1.0 - (down - angle).sin() } else { 1.0 };
            let target = [0.0, height() + y_offset - delta * part, 0.0];
            for k in 0..3 {
                self.offset[k] = lerp(target[k], self.offset[k], 0.5, 0.1);
                self.at[k] = lerp(self.pos[k] + self.offset[k], self.at[k], self.at_scale, 0.2);
            }
        }
        fn clamp_scale(&mut self, max: f64) {
            self.at_scale = if self.at_scale < 0.12 { 0.12 } else if self.at_scale >= max { max } else { 1.1 * self.at_scale };
        }
        /// `jump`: the JUMP row (NORMAL2_FLAG_7); `ground`: Link stands on the floor (`playerGroundY == pos.y`).
        fn normal2(&mut self, axis: [f64; 2], jump: bool, ground: bool) {
            if self.anim == 0 { self.anim = 1; self.yaw_inv = 50.0; self.jump_y = self.pos[1]; } else if ground { self.jump_y = self.pos[1]; }
            let at_eye = geo(self.at, self.eye);
            self.speed_ratio *= 0.5;
            let (xz, y) = (0.5 * self.speed_ratio, 0.2 * self.speed_ratio);
            self.yaw_inv = lerp(8.0, self.yaw_inv * self.speed_ratio, 0.5, 0.1);
            self.pitch_inv = lerp(16.0, self.pitch_inv, y, 0.1);
            self.xz_rate = lerp(0.05, self.xz_rate, xz, 0.1);
            self.y_rate = lerp(0.05, self.y_rate, y, 0.1);
            self.fov_rate = lerp(0.05, self.y_rate, self.speed_ratio * 0.05, 0.1);
            if jump { self.at_jump(0.0); } else { self.at_default(0.0); }
            let axis_at = geo([axis[0], self.pos[1], axis[1]], self.at);
            let next = geo(self.at, self.eye_next);
            let limit = 0x2AAA_i16;
            let off = next.2.wrapping_sub(axis_at.2);
            let mut adj = next;
            if i32::from(off).abs() > i32::from(limit) {
                let side = if off < 0 { -limit } else { limit };
                adj.2 = lerp_s(side.wrapping_add(axis_at.2), at_eye.2, (1.0 / self.yaw_inv) * self.speed_ratio, 0xA);
                adj.1 = at_eye.1;
            }
            let (min, max) = (1.2 * height() * y_normal(), 2.8 * height() * y_normal());
            let (target, rate) = if next.0 < min { (min, 20.0) } else if next.0 > max { (max, 20.0) } else { (next.0, 1.0) };
            self.r_inv = lerp(rate, self.r_inv, 0.5, 0.1);
            self.dist = lerp(target, self.dist, 1.0 / self.r_inv, 0.2);
            adj.0 = self.dist;
            if adj.1 >= 0xE39 { adj.1 += (0xE38 - adj.1) >> 2; }
            if adj.1 < 0 { adj.1 += (-0x38E - adj.1) >> 2; }
            self.eye_next = add(self.at, adj);
            self.eye = self.eye_next;
            self.fov = lerp(60.0, self.fov, self.fov_rate, 1.0);
            self.clamp_scale(0.5);
        }
        fn battle4(&mut self) {
            let at_eye = geo(self.at, self.eye);
            if self.anim == 0 { self.timer = 50; self.anim = 1; }
            self.yaw_inv = lerp(0.02, self.yaw_inv, 0.5 * self.speed_ratio, 0.1);
            self.xz_rate = lerp(0.025, self.xz_rate, 0.5, 0.1);
            self.y_rate = lerp(0.05, self.y_rate, 0.2 * self.speed_ratio, 0.1);
            self.at_default(-0.2 * height() * y_normal());
            let mut next = at_eye;
            if self.timer != 0 { self.timer -= 1; } else {
                next.1 = lerp_s(0x238E, at_eye.1, 0.02, 2);
                next.0 = lerp(3.0 * height() * y_normal(), at_eye.0, 0.02, 0.001);
            }
            self.eye_next = add(self.at, next);
            self.eye = self.eye_next;
            self.dist = next.0;
            self.fov = lerp(80.0, self.fov, 0.02, 1.0);
            self.clamp_scale(0.2);
        }
    }
    fn worst(cam: &FollowCam, reference: &Reference) -> f64 {
        (0..3).map(|k| (f64::from(cam.eye[k]) / 256.0 - reference.eye[k]).abs().max((f64::from(cam.at[k]) / 256.0 - reference.at[k]).abs()))
            .fold(0.0, f64::max)
    }

    #[test]
    fn jump_and_free_fall_use_their_own_follow_height_radius_and_release() {
        // Float Camera_Jump1 with vertical motion only. No horizontal speed
        // means the default yaw is held. Test all distinct height and radius
        // rows, including free-fall slots that use Normal0's jump data.
        for (setting, falling, y, lo, hi, yaw_rate, scale) in [
            (CAM_SET_NORMAL0, false, -20., 200., 300., 12., 0.4),
            (CAM_SET_NORMAL0, true, -20., 200., 300., 15., 0.2),
            (CAM_SET_NORMAL1, false, 0., 250., 400., 15., 0.3),
            (CAM_SET_NORMAL1, true, 0., 200., 400., 30., 0.2),
            (CAM_SET_DUNGEON0, false, -10., 150., 250., 10., 0.4),
            (CAM_SET_DUNGEON0, true, -10., 150., 250., 10., 0.2),
            (CAM_SET_DUNGEON1, false, -40., 150., 150., 10., 0.4),
            (CAM_SET_DUNGEON1, true, -40., 150., 180., 12., 0.2),
            (CAM_SET_DUNGEON2, false, -20., 350., 350., 10., 0.4),
            (CAM_SET_DUNGEON2, true, -20., 350., 350., 15., 0.2),
            (CAM_SET_TOWER_CLIMB, true, -20., 200., 300., 12., 0.4),
            (CAM_SET_NORMAL4, true, -20., 200., 300., 12., 0.4),
        ] {
            let mut cam = FollowCam::new([0; 3], 0);
            let mut f = Reference::new([0; 3], 0);
            let unit = height() * y_normal() / 100.;
            let mut error = 0.0f64;
            for frame in 1..=16 {
                let pos = [0, if falling { -frame * frame } else { frame * (16 - frame) }, 0];
                cam.jumping = !falling;
                cam.free_fall = falling;
                cam.update(pos, 0, None, false, None, setting);
                assert_eq!((cam.jump_row, cam.fall_row), (!falling, falling));
                assert_eq!(cam.jump_y, 0);
                let old = geo(f.at, f.eye);
                let next = geo(f.at, f.eye_next);
                if frame == 1 { f.offset[1] -= f64::from(pos[1]); }
                f.track(pos);
                f.yaw_inv = lerp(yaw_rate, f.yaw_inv, 0.2, 0.1);
                f.at_jump(y * unit);
                let target = geo(f.at, f.eye);
                let r = lerp(target.0, old.0, 0.5, 1.).clamp(lo * unit, hi * unit);
                let pitch = lerp_s(target.1, old.1, 0.5, 10).clamp(-9100, 14500);
                let mut dest = add(f.at, (r, pitch, next.2));
                dest[1] = f.eye_next[1] + (dest[1] - f.eye_next[1]) * 0.2;
                f.eye_next = dest;
                // bg_check_info with no collision map supplies a single
                // unit step from the proposed eye towards the target.
                let dist = geo(f.at, dest).0;
                for k in 0..3 { f.eye[k] = dest[k] + (f.at[k] - dest[k]) / dist; }
                f.clamp_scale(scale);
                error = error.max(worst(&cam, &f));
                assert!((cam.yaw_update_rate_inv as f64 / ONE as f64 - f.yaw_inv).abs() < 0.02);
            }
            assert!(error < 3.0, "setting {setting}, falling {falling}, worst {error} units");
            cam.update([0; 3], 0, None, true, None, setting);
            assert!(cam.mode == Mode::ZParallel && !cam.jump_row && !cam.fall_row);
            cam.jumping = false;
            cam.free_fall = false;
            cam.update([0; 3], 0, None, false, None, setting);
            assert!(cam.mode == Mode::Normal && !cam.jump_row && !cam.fall_row);
        }
    }

    #[test]
    fn tower_floor_runs_normal2_outside_the_bgcam_axis() {
        // z_camera_data.inc.c sCamSetTowerClimbModes NORMAL: CAM_FUNC_NORM2 with CAM_FUNCDATA_NORM2(0, 120, 280, 60, 8, 40, 60, 50, 0).
        let rd = |o: usize| i32::from(i16::from_le_bytes([TOWER_BGCAM[o], TOWER_BGCAM[o + 1]]));
        let axis = [rd(0), rd(4)];
        assert_eq!((rd(12), rd(14)), (-1, -1), "normal2 reads no bgcam fov or flags: port them before this data changes");
        let spot = |turn: i32| {
            let a = radians((turn * 348) as i16);
            [axis[0] + (150.0 * a.sin()) as i32, 100, axis[1] + (150.0 * a.cos()) as i32]
        };
        let mut cam = FollowCam::new(spot(0), 0x4000);
        let mut reference = Reference::new(spot(0), 0x4000);
        let mut error = 0.0_f64;
        // Round the tower one way, a stop, then back the other way.
        for tick in 0..420 {
            let turn = if tick < 200 { tick } else if tick < 240 { 200 } else { 440 - tick };
            cam.update(spot(turn), 0x4000, None, false, None, CAM_SET_TOWER_CLIMB);
            assert_eq!(cam.setting, CAM_SET_TOWER_CLIMB, "the floor's request is taken");
            reference.track(spot(turn));
            reference.normal2(axis.map(f64::from), false, true);
            error = error.max(worst(&cam, &reference));
        }
        // The pass close by the eye on the way back (a third of the usual distance) is the worst moment; the rest stays within 1.5.
        assert!(error < 6.0, "worst eye or at difference from the float reference: {error} units");
        assert!(worst(&cam, &reference) < 2.0, "settled difference {}", worst(&cam, &reference));
        assert!(cam.dist >= 120 * CAMERA_PERCENT - ONE && cam.dist <= 280 * CAMERA_PERCENT + ONE);
        assert_eq!(cam.fov, 60 * ONE);
        // A NORMAL0 floor hands back to Camera_Normal1's data.
        cam.update(spot(20), 0x4000, None, false, None, CAM_SET_NORMAL0);
        assert_eq!((cam.setting, cam.anim_state), (CAM_SET_NORMAL0, 1));
        assert_eq!(climb_distances(CAM_SET_TOWER_CLIMB), Some((200, 300)));
    }

    /// sCamSetTowerClimbModes JUMP: CAM_FUNC_NORM2 with the NORMAL row's values and NORMAL2_FLAG_7, so `at` comes from
    /// func_800458D4 against the height Link left (`rwData->unk_24`): the view does not rise and fall with a jump off the ramp.
    /// Player_UpdateCamAndSeqModes asks for it under PLAYER_STATE1_18; the row starts over at each change of mode.
    #[test]
    fn a_jump_on_the_tower_floor_holds_the_view_at_the_height_link_left() {
        let rd = |o: usize| i32::from(i16::from_le_bytes([TOWER_BGCAM[o], TOWER_BGCAM[o + 1]]));
        let axis = [rd(0), rd(4)];
        let spot = |turn: i32, up: i32| {
            let a = radians((turn * 348) as i16);
            [axis[0] + (150.0 * a.sin()) as i32, 100 + up, axis[1] + (150.0 * a.cos()) as i32]
        };
        let mut cam = FollowCam::new(spot(0, 0), 0x4000);
        let mut reference = Reference::new(spot(0, 0), 0x4000);
        let mut plain = Reference::new(spot(0, 0), 0x4000);
        let (mut error, mut apart) = (0.0_f64, 0.0_f64);
        for tick in 0..120 {
            // A walk, a jump of 16 updates that peaks 64 units up, the landing and the walk on.
            let air = tick - 60;
            let jump = (0..16).contains(&air);
            let pos = spot(tick, if jump { air * (16 - air) } else { 0 });
            cam.jumping = jump;
            // The camera's floor (playerGroundY) stays at the ramp: no collision is given, as in the test above.
            cam.update(pos, 0x4000, None, false, None, CAM_SET_TOWER_CLIMB);
            assert!(cam.mode == Mode::Normal && cam.jump_row == jump, "tick {tick}");
            if tick == 60 || tick == 76 { reference.anim = 0; }
            for (r, row) in [(&mut reference, jump), (&mut plain, false)] {
                r.track(pos);
                r.normal2(axis.map(f64::from), row, pos[1] == 100);
            }
            error = error.max(worst(&cam, &reference));
            apart = apart.max((reference.at[1] - plain.at[1]).abs());
        }
        assert!(error < 3.0, "worst eye or at difference from the float reference: {error} units");
        assert!(apart > 20.0, "the jump row and the normal row differ by {apart} units at most: the test does not tell them apart");
        // Away from the tower the Jump1 row takes over.
        cam.jumping = true;
        cam.update(spot(120, 0), 0x4000, None, false, None, CAM_SET_NORMAL0);
        assert!(cam.mode == Mode::Normal && cam.jump_row);
    }

    #[test]
    fn spin_charge_without_a_target_runs_battle4() {
        // z_player.c:11389 asks for CAM_MODE_CHARGE; NORMAL0's row is CAM_FUNCDATA_BATT4(-20, 300, 50, 2, 80, 20).
        let mut cam = FollowCam::new([0; 3], 0);
        let mut reference = Reference::new([0; 3], 0);
        for _ in 0..30 {
            cam.update([0; 3], 0, None, false, None, CAM_SET_NORMAL0);
        }
        reference.at = cam.at.map(|v| f64::from(v) / 256.0);
        reference.eye = cam.eye.map(|v| f64::from(v) / 256.0);
        reference.eye_next = reference.eye;
        reference.offset = cam.player_to_at_offset.map(|v| f64::from(v) / 256.0);
        reference.at_scale = f64::from(cam.at_lerp_step_scale) / 4096.0;
        reference.yaw_inv = f64::from(cam.yaw_update_rate_inv) / 4096.0;
        reference.xz_rate = f64::from(cam.xz_offset_update_rate) / 4096.0;
        reference.y_rate = f64::from(cam.y_offset_update_rate) / 4096.0;
        reference.fov = f64::from(cam.fov) / 4096.0;
        cam.charging = true;
        let mut error = 0.0_f64;
        let mut held = 0;
        for tick in 0..400 {
            cam.update([0; 3], 0, None, false, None, CAM_SET_NORMAL0);
            assert!(cam.mode == Mode::Charge);
            reference.track([0; 3]);
            reference.battle4();
            error = error.max(worst(&cam, &reference));
            assert!((f64::from(cam.fov) / 4096.0 - reference.fov).abs() < 0.25, "fov at tick {tick}");
            if tick == 0 {
                held = geo_between(cam.at, cam.eye).pitch;
            }
            if tick == 49 {
                assert!((geo_between(cam.at, cam.eye).pitch - held).abs() < 0x40, "the view holds for 50 updates");
            }
        }
        assert!(error < 3.0, "worst eye or at difference from the float reference: {error} units");
        assert_eq!(cam.fov, 80 * ONE);
        assert!((geo_between(cam.at, cam.eye).pitch as i32 - i32::from(deg_to_binang(50))).abs() < 0x80);
        assert!((cam.dist - 300 * CAMERA_PERCENT).abs() < 2 * ONE);
        // The release hands back to the Normal row with its data reloaded; a start camera has no charge row.
        cam.charging = false;
        cam.update([0; 3], 0, None, false, None, CAM_SET_NORMAL0);
        assert!(cam.mode == Mode::Normal && cam.anim_state == 1);
        cam.charging = true;
        cam.request_setting(CAM_SET_DOORC);
        cam.update([0; 3], 0, None, false, None, 0);
        assert!(cam.mode != Mode::Charge);
    }

    #[cfg(feature = "climbcam")]
    #[test]
    fn climb_bands_keep_their_setting_boundaries() {
        for (setting, band) in [
            (1, (200, 300)), (2, (200, 400)), (3, (150, 250)), (4, (150, 150)),
            (5, (200, 300)), (7, (200, 300)), (11, (200, 300)), (62, (350, 350)), (65, (200, 300)),
        ] {
            assert_eq!(climb_distances(setting), Some(band));
        }
        for setting in [0, 6, 12, CAM_SET_CRAWLSPACE, u16::MAX] {
            assert_eq!(climb_distances(setting), None);
        }
    }

    #[cfg(feature = "climbcam")]
    #[test]
    fn shelf_reloads_climb_and_ledge_modes_when_z_changes() {
        let mut cam = FollowCam::new([0; 3], 0);
        for z in [false, true, false] {
            cam.update([0; 3], 0, None, z, None, CAM_SET_DUNGEON2 | 0x8000);
            assert!(cam.mode == Mode::WallClimb { z });
            assert_eq!(cam.z_climb(), z);
        }
        cam.ledge_hang = true;
        for (z, offset) in [(false, -50), (true, -100)] {
            cam.update([0; 3], 0, None, z, None, CAM_SET_DUNGEON2);
            assert!(cam.mode == Mode::LedgeHang { z });
            let row = unique1_row(cam.setting, z).unwrap();
            assert_eq!((row.y_offset, row.dist_min, row.dist_max), (offset, 350, 350));
        }
    }
}
