//! Title / intro scene: the Hyrule Field fly-through that opens Ocarina of Time.
//!
//! The real game shows Link riding Epona across Hyrule Field while the camera
//! sweeps along a scripted spline (`gHyruleFieldTitleScreenCs` in the ROM), with
//! the shield logo and a blinking "PRESS START" overlaid. This module renders
//! the field room under that camera and draws the overlay; START/CROSS leaves
//! the intro and hands control to gameplay.
//!
//! ## Camera source
//!
//! The choreographed camera is extracted from the ROM as a spline blob (see the
//! `--titlecam` extractor + `titlecam.rs` runtime). Until that is wired, the
//! camera does a slow orbit of the field's bounding box so the render path can
//! be verified end-to-end. Swapping in the spline is a one-line change in
//! [`run`] (replace [`orbit_camera`] with the spline evaluator).
//!
//! ## VRAM / setup contract
//!
//! `run` assumes the caller has already, in this order:
//!   1. configured the GTE projection (`scene::set_screen_offset` + plane),
//!   2. uploaded the field room's textures (`vram::upload(field)`),
//!   3. initialised the HUD font (`font::init`) -- *after* the field upload, so
//!      the font's CLUT slot wins the one cell it shares with the field band.
//! It only drives the per-frame loop; nothing here persists into gameplay (the
//! gameplay room re-uploads the texture region from X=320 on the way out).

#![allow(dead_code)]

use psx_gpu::framebuf::FrameBuffer;
use crate::lightning::Lightning;
use psx_gpu::material::BlendMode;
use psx_gpu::{self as gpu};
use psx_pad::button;
use crate::padtap::read_pad;

use psx_gte::math::{Mat3I16, Vec3I16, Vec3I32};
use psx_gte::scene;

use crate::camera::Camera;
use crate::env::{cue_setting, light_cues, lerp_rgb, Env, EnvSetting, Sky, SKY_NIGHT, SKY_SUNRISE};
use crate::font;
use crate::prm::{Pos, Prm};
use crate::skin::PrmSkin;

/// Epona on the title: her skinned skeleton and the workspace it is posed in (reserved with the front end's assets).
pub struct TitleHorse<'a> {
    pub skin: PrmSkin<'a>,
    pub ws: &'a mut [u32],
}
use crate::room;
use crate::skeleton::{self, Pose, Skm};
use crate::skybox;
use crate::telemetry;
use crate::title;
use crate::titlecam::{look_at_fine, SplineState, TitleCam};
use crate::vram;

/// Projection focal length (matches `main.rs`).
const H_PROJ: u16 = 180;
/// Affine-warp subdivision depth for the field (room.rs `subdiv`). The low
/// title camera puts one grass tri across most of the screen spanning z
/// 194..1814, which needs five screen-midpoint levels to get its texel error
/// under ~4px; the per-edge criterion stops far/face-on tris much earlier.
const TITLE_SUBDIV: u8 = 5;

/// Dawn-sky gradient the field flies through: deep blue overhead, a warm haze
/// band at the horizon, a dusky ground tone below -- approximating OoT's title
/// sky with three gouraud stops (no skybox texture needed).
const SKY_TOP: (u8, u8, u8) = (18, 26, 66);
const SKY_HORIZON: (u8, u8, u8) = (150, 104, 86);
const SKY_GROUND: (u8, u8, u8) = (40, 36, 56);
/// Screen row the warm horizon band sits on.
const HORIZON_Y: i16 = 128;

/// OoT's clock during the attract, read from the N64 (`gSaveContext.save.dayTime`
/// RAM dumps): the title starts at `CLOCK_TIME(4,0)` = 10922 and `Environment_Update`
/// advances it by `gTimeSpeed * 2` = 10 per frame while it is night
/// (`dayTime < CLOCK_TIME(6,30)` = 17749) and by 5 afterwards; the clock had run
/// 6 frames before cutscene frame 0. Exact at every sample: cs150 -> 12482,
/// cs265 -> 13632, cs865 -> 18692, cs1505 -> 21892. This drives the skybox
/// (`gTimeBasedSkyboxConfigs[0]`) and the sun/moon; the title's LIGHTS are the
/// cutscene's own settings (see [`light_cues`]), not time-based.
const TITLE_DAY_TIME0: u32 = 10922;
const TITLE_CLOCK_LEAD: u32 = 6;
const TITLE_NIGHT_FRAMES: u32 = 683; // first frame with dayTime >= CLOCK_TIME(6,30)
fn title_day_time(frame: u32) -> u16 {
    let n = frame + TITLE_CLOCK_LEAD;
    let t = if n <= TITLE_NIGHT_FRAMES {
        TITLE_DAY_TIME0 + 10 * n
    } else {
        TITLE_DAY_TIME0 + 10 * TITLE_NIGHT_FRAMES + 5 * (n - TITLE_NIGHT_FRAMES)
    };
    t.min(0xFFFF) as u16
}

/// `CLOCK_TIME(hr, min)` rounded as the decomp macro does.
const fn clock(hr: u32, min: u32) -> u32 {
    ((hr * 60 + min) * 0x10000 * 2 / (24 * 60) + 1) / 2
}

/// `gTimeBasedSkyboxConfigs[0]` (z_kankyo.c): (start, end, changeSkybox,
/// skybox1, skybox2) with `vr_fine` indices 0 dawn, 1 day, 2 sunset, 3 night.
const SKYBOX_ROWS: [(u32, u32, bool, u8, u8); 9] = [
    (clock(0, 0), clock(4, 0) + 1, false, 3, 3),
    (clock(4, 0) + 1, clock(5, 0) + 1, true, 3, 0),
    (clock(5, 0) + 1, clock(6, 0), false, 0, 0),
    (clock(6, 0), clock(8, 0) + 1, true, 0, 1),
    (clock(8, 0) + 1, clock(16, 0), false, 1, 1),
    (clock(16, 0), clock(17, 0) + 1, true, 1, 2),
    (clock(17, 0) + 1, clock(18, 0) + 1, false, 2, 2),
    (clock(18, 0) + 1, clock(19, 0) + 1, true, 2, 3),
    (clock(19, 0) + 1, clock(24, 0) - 1, false, 3, 3),
];

/// `Environment_UpdateSkybox` for the normal sky: the two `vr_fine` configs and
/// the 0..255 blend (`Environment_LerpWeight(end, start, skyboxTime) * 255`,
/// only while the row's `changeSkybox` is set).
fn skybox_state(day_time: u16) -> (usize, usize, u8) {
    let t = day_time as u32;
    for &(start, end, change, a, b) in SKYBOX_ROWS.iter() {
        if t >= start && t < end {
            let blend = if change && end > start {
                ((t - start) * 255 / (end - start)).min(255) as u8
            } else {
                0
            };
            return (a as usize, b as usize, blend);
        }
    }
    (3, 3, 0)
}

/// Sky-gradient fallback progress (0 night .. 256 dawn) from the real clock, for
/// builds without the skybox blob: the night->dawn skybox row (4:00-5:00).
#[inline]
fn tod(frame: u32) -> i32 {
    let t = title_day_time(frame) as i32;
    ((t - clock(4, 0) as i32) * 256 / (clock(5, 0) - clock(4, 0)) as i32).clamp(0, 256)
}


#[optimize(size)]
fn apply_room_setting(setting: Option<EnvSetting>) {
    match setting {
        Some(s) => {
            // Use the field's REAL fog distances (env fog_near ~993, z_far 12800),
            // not a short hardcoded ramp -- Hyrule Field is ~18000 units deep, so a
            // 4096 full-fog cutoff hid the distant terrain + the castle that the N64
            // draws out to z_far. The OT depth range is widened to match below.
            room::set_fog(s.fog_color, s.fog_near as i32, s.z_far as i32);
            // Spread the deep field across the ordering table (view-Z ~18000) so
            // the distant terrain sorts instead of collapsing into the last slot.
            room::set_ot_shift(14);
            // Relight from the scene rig: ambient + two directional lights.
            room::set_env_lights(
                s.ambient,
                s.light1_dir,
                s.light1_color,
                s.light2_dir,
                s.light2_color,
            );
            // Non-lit tris use plain ambient, matching the lit path's base shade.
            room::set_ambient(s.ambient);
            room::set_fog_floor(0);
        }
        None => {
            room::clear_fog();
            room::set_env_lights((255, 255, 255), (0, 0, 0), (0, 0, 0), (0, 0, 0), (0, 0, 0));
            room::set_ambient((255, 255, 255));
        }
    }
}

/// Title moon (`Environment_DrawSunAndMoon`, z_kankyo.c): the `gMoonDL`
/// billboard at `view.eye - envCtx.sunPos`, prim (240,255,180) at alpha
/// `min(1, -sunPos.y/25/80) * 255`, scaled `-15 * max(0, -sunPos.y/25/120) + 25`
/// on a 63-unit quad. While a cutscene runs, `sunPos` is not the clock's sun
/// vector but a `Math_SmoothStepToF` chase of it, 0.8 units per frame -- with the
/// decomp's `@bug` that steps `y` a second time toward the z target, so
/// `x = 2598 + 0.8n`, `y = -1500 + 1.6n`, `z = -250` (n = frames since the clock
/// started, `TITLE_CLOCK_LEAD` before cs0), until `y` overtakes the clock's
/// `cos(dayTime - 12:00) * 3000` and tracks it. N64 RAM at cs150: sunPos =
/// (2722.9, -1250.3, -250.0), exactly this model.
///
/// SCREEN PLACEMENT: both mupen64plus video plugins (glide64mk2 and rice) put
/// the moon 7 degrees from `-sunPos` (elev 19.4 vs 24.6 deg, azimuth -79.3 vs
/// -84.8) and 2.35x smaller than this quad projects through the RAM camera; the
/// cause is not in z_kankyo.c/z_play.c/z_view.c (billboard = transposed viewing
/// rotation, uniform `View` scale, verified). So the direction and size are
/// SOLVED to the N64 frame at cs150 (glide64 and rice both: yellow-disc bbox
/// centre (224, 43.5), 59 px), and then MOVED per frame by the model's `sunPos`
/// delta -- the golden's moon drift (20 px down over cs65..cs150) matches the
/// model's exactly. Offset re-solved through the RAM view (tools/n64ref).
const MOON_OFFSET_CS150: [i32; 3] = [-2860, 1019, 627];
const MOON_MODEL_N0: i32 = 156; // n at cs150
/// Half the draw box: the measured 59 px disc at cs150 (the texture's disc
/// fills 56/64 of the quad).
const MOON_RADIUS: i16 = 39;
/// Decomp prim colour (240,255,180) on the GPU's fixed 50/50 blend, scaled so
/// the disc's mean matches the N64's (golden (153,156,125) vs a first
/// (120,128,90) tint's (138,144,90)).
const MOON_TINT: (u8, u8, u8) = (133, 138, 125);

/// The chased `sunPos` for cutscene frame `frame` (see [`draw_moon`]), Q0 units.
fn title_sun_pos(frame: u32) -> [i32; 3] {
    let n = (frame + TITLE_CLOCK_LEAD) as i32;
    let a = (title_day_time(frame) as i32 - clock(12, 0) as i32) as i16;
    let x_target = -crate::fixed::sin(a) * 3000 >> 12;
    let y_target = crate::fixed::cos(a) * 3000 >> 12;
    let x = (2598 + n * 4 / 5).min(x_target.max(2598));
    let y = (-1500 + n * 8 / 5).min(y_target.max(-1500));
    [x, y, -250]
}

/// Draw the title moon (see the notes above). Drawn after the sky, before the
/// field, 50% blended.
fn draw_moon(eye: [i32; 3], frame: u32) {
    let sun = title_sun_pos(frame);
    // Alpha `-sunPos.y/25/80`: the moon is gone once the sun clears the horizon.
    if sun[1] >= 0 {
        return;
    }
    let sun150 = {
        let n = MOON_MODEL_N0;
        [2598 + n * 4 / 5, -1500 + n * 8 / 5, -250]
    };
    let c16 = |v: i32| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    let m = Vec3I16::new(
        c16(eye[0] + MOON_OFFSET_CS150[0] - (sun[0] - sun150[0])),
        c16(eye[1] + MOON_OFFSET_CS150[1] - (sun[1] - sun150[1])),
        c16(eye[2] + MOON_OFFSET_CS150[2] - (sun[2] - sun150[2])),
    );
    let p = scene::project_vertex(m);
    if p.sz == 0 || p.sx < -64 || p.sx > 384 || p.sy < -64 || p.sy > 304 {
        return;
    }
    // Size follows the decomp scale `-15 * color + 25`, `color = -y/25/120`,
    // relative to cs150's 18.75 (solved radius 30).
    let color_q8 = ((-sun[1] * 256) / (25 * 120)).clamp(0, 256);
    let scale_q8 = 25 * 256 - 15 * color_q8;
    let r = ((MOON_RADIUS as i32 * scale_q8) / (4800)).max(8) as i16; // 18.75*256
    let d = r * 2;
    crate::hud::draw_moon_sprite_blended(p.sx - r, p.sy - r, d, d, MOON_TINT);
}

/// Darken a colour to `num/8` of full (the band below the horizon line).
#[inline]
fn darken(c: (u8, u8, u8), num: i32) -> (u8, u8, u8) {
    let s = |x: u8| ((x as i32 * num) >> 3) as u8;
    (s(c.0), s(c.1), s(c.2))
}

/// Sky gradient (top, horizon, ground) for this frame: the real OoT skydome
/// zenith/horizon colours, crossfading night -> day over the title (same curve
/// as the env). `None` (no blob) leaves the legacy gradient.
fn sky_gradient(
    sky: Option<&Sky>,
    frame: u32,
) -> Option<((u8, u8, u8), (u8, u8, u8), (u8, u8, u8))> {
    let sky = sky?;
    let (night_zenith, night_horizon) = sky.config(SKY_NIGHT);
    let (sunrise_zenith, sunrise_horizon) = sky.config(SKY_SUNRISE);
    let t = tod(frame);
    let top = lerp_rgb(night_zenith, sunrise_zenith, t);
    let horizon = lerp_rgb(night_horizon, sunrise_horizon, t);
    // Below the horizon line, use a muted terrain-haze colour rather than just a
    // darkened sky colour. Our extracted single-room field can leave lower-screen
    // gaps in the low title shots; on N64 those read as fogged hillside, not as a
    // saturated blue "water" void.
    let ground = lerp_rgb((18, 18, 30), (82, 76, 70), t);
    Some((top, horizon, ground))
}

/// Orbit speed of the fallback camera, in angle-units (256 / revolution) per
/// 4 frames -- ~1 revolution every ~17 s at 60 Hz. Only used if the spline blob
/// is missing/bad.
const ORBIT_STEP_NUM: u32 = 1;
const ORBIT_STEP_DEN: u32 = 4;

/// Fade-in / fade-out duration in rendered frames. Kept short: the field renders
/// below 60 Hz, so a long fade (in RENDER frames) spans many cutscene frames and
/// swallows the night establishing shot (cutscene 0..200, where the moon frames)
/// in black -- the N64 fades in within ~1 s.
const FADE_FRAMES: u32 = 16;


/// Epona model-units -> world-units divisor, and a downward shift so the hooves
/// sit on the path ground rather than the model origin.
// Epona's render scale. The N64 En_Horse actor uses Actor.scale = 0.01 (read from
// RAM, tools/n64ref/n64dump: En_Horse @ ACTORCAT_BG, scale field +0x50 == 0.01 at
// both cs150 and cs323), i.e. Q12 (4096*0.01) ~= 41. The old 137 (3.3x too big)
// was eyeballed against the broken look_at + the wrong cue position, so Epona
// filled the frame. Now sourced from the real actor scale.
const EPONA_SCALE_Q12: i32 = 41;
/// Epona's saddle: limb 30 and the offset in its space `EnHorse_PostDraw` seats the rider at (`Skin_GetLimbPos`).
pub(crate) const EPONA_RIDER_LIMB: usize = 30;
const EPONA_RIDER_OFFSET: [i16; 3] = [600, -1670, 0];
#[cfg(feature = "emulator-telemetry")]
const EPONA_FEET_DROP: i32 = 51;

/// Link riding Epona. The riding pose is anim index 5 in link.skm
/// (gPlayerAnim_link_uma fastrun -- the gallop). The N64 seats Player from
/// Epona's animated saddle/rider anchor and then subtracts 27 world units from Y.
const RIDE_ANIM: u8 = 5;
const ZELDA_RIDE_ANIM: u8 = 0;
const ZELDA_ALERT_ANIM: u8 = 1;
const IMPA_RIDE_ANIM: u8 = 0;
const IMPA_ALERT_ANIM: u8 = 1;
const GANONDORF_IDLE_ANIM: u8 = 0;
const GANONDORF_REAR_ANIM: u8 = 1;
const GANONDORF_LOOK_START_ANIM: u8 = 2;
const GANONDORF_LOOK_LOOP_ANIM: u8 = 3;
const GANONDORF_MAGIC_LOOP_ANIM: u8 = 5;
const GANONDORF_RIDE_ANIM: u8 = 6;
const LINK_SKEL_SCALE: i32 = 100;
const ZELDA_SKEL_SCALE: i32 = 100;
const IMPA_SKEL_SCALE: i32 = 100;
const GANONDORF_SKEL_SCALE: i32 = 100;
/// EnViewer init data gives young Ganondorf yOffset = -6, multiplied by 100 and
/// then by actor scale 0.01 at draw time, i.e. -6 world units.
const GANONDORF_SHAPE_Y_OFFSET: i32 = -6;
/// Player_InitCommon's `sSkeletonBaseTransl` (z_player.c:10645). LinkAnimation
/// loads riding limb rotations, then SkelAnime anim-movement resets jointTable[0]
/// to this base translation before draw; the raw ride anim's root is much taller.
const PLAYER_BASE_TRANSL: [i32; 3] = [-57, 3377, 0];
const RIDER_PLAYER_Y_OFFSET: i32 = -27;
/// Link's SKM carries a BAKED directional shade (skm.rs: `SHADE_AMBIENT` +
/// `SHADE_DIFFUSE * max(0, N.L)` for one fixed light), not normals, so the title
/// cannot relight him per vertex like Epona. Re-expose that bake to the scene's
/// live rig instead: the mean of `max(0, N.L)` over all normal directions is
/// exactly 1/4, so the bake's mean shade is `SHADE_AMBIENT + SHADE_DIFFUSE/4` and
/// OoT's is `ambient + (light1 + light2)/4`; the ratio is the skel tint (128 =
/// neutral). Keeps the bake's shading while matching the N64's brightness/hue.
const SKM_SHADE_AMBIENT: i32 = 120;
const SKM_SHADE_DIFFUSE: i32 = 135;
fn rider_env_tint(s: &EnvSetting) -> (u8, u8, u8) {
    let skm_mean = SKM_SHADE_AMBIENT + SKM_SHADE_DIFFUSE / 4;
    let ch = |a: u8, l1: u8, l2: u8| {
        let m = a as i32 + (l1 as i32 + l2 as i32) / 4;
        (m * 128 / skm_mean).clamp(0, 255) as u8
    };
    (
        ch(s.ambient.0, s.light1_color.0, s.light2_color.0),
        ch(s.ambient.1, s.light1_color.1, s.light2_color.1),
        ch(s.ambient.2, s.light1_color.2, s.light2_color.2),
    )
}

/// Riding pose scratch storage. The title uses it for Link's saddle-anchor pose;
/// the nightmare uses it for Ganondorf's own horseback animation.
pub(crate) static mut RIDE_POSE: Pose = Pose::new();


/// Shared gallop phase (Q12 animation-frame), driving BOTH Epona's flipbook and
/// Link's interpolated rider pose off ONE clock -- OoT forces `link.curFrame =
/// epona.curFrame` (z_player.c:13294). Advanced per CUTSCENE frame (not per
/// fill-bound render) so the gallop runs at true wall-clock speed; both consumers
/// wrap it to their own frame count. `GALLOP_RATE` = animation frames per cutscene
/// frame (Q12): 4096 = 1.0/frame -> the 24-frame gallop loops in ~0.4 s at 60 fps,
/// a realistic stride. (The N64's curFrame resets at shot cuts and varies with
/// Epona's speed; a steady stride is the faithful, simulation-free approximation.)
static mut GALLOP_PHASE: u32 = 0;
/// `EnHorse_CsMoveToPoint` plays the gallop at `playSpeed = speed * 0.3` = 2.4,
/// and `SkelAnime_Update` advances `curFrame` by `playSpeed * R_UPDATE_RATE *
/// 0.5` = 3.6 animation frames per cutscene frame while she runs (the 24-frame
/// cycle takes 6.7 updates, a third of a second); a stopped horse freezes.
const GALLOP_RATE: u32 = (36 * 4096) / 10;

/// Result of running the intro: why the loop exited (always START for now, but
/// leaves room for "demo timed out -> attract loop" later).
pub enum IntroExit {
    Start,
}

#[derive(Clone, Copy)]
struct NightmareCue {
    pos: [i32; 3],
    yaw: i16,
    id: u16,
    start: u32,
    end: u32,
}

/// Run the title/intro loop until START (or CROSS) is pressed. Renders the
/// `field` room every frame under the choreographed title camera (`tc`), with
/// the shield logo + "PRESS START" overlaid. Falls back to a slow orbit if the
/// spline blob failed to parse.
// This entry returns before the title's arena allocation is released. Keep its
// code separate from the persistent gameplay loop and shared nightmare helpers.
#[inline(never)]
#[link_section = ".text.oot_boot"]
#[cfg_attr(target_arch="mips",optimize(size))]
pub fn run(
    fb: &mut FrameBuffer,
    field: &Prm,
    tc: Option<&TitleCam>,
    mut epona: Option<&mut TitleHorse>,
    link: Option<&Skm>,
    env: Option<&Env>,
    sky: Option<&Sky>,
) -> IntroExit {
    let (center, dist) = framing(field);
    // Loop at the cutscene's `CS_CMD_DESTINATION` frame (1600, read from the ROM
    // script; the header's 3000 `total_frames` is never reached): the N64 fades
    // to black there and hands off to the attract demos (Spirit Temple, ...) before
    // returning to this cutscene. We have no demos, so fade out and restart.
    let script = crate::boot_assets::title_script();
    let loop_at = tc.map(|t| t.total_frames().min(script.and_then(|s| s.destination()).map_or(u32::MAX, |d| u32::from(d.1)))).unwrap_or(u32::MAX);
    let light_cues = light_cues(script.as_ref());
    let mut spline = SplineState::new();
    let mut frame: u32 = 0;
    // Monotonic (not looped) -- drives the fade-in.
    let mut elapsed: u32 = 0;
    // z_en_mag.c EnMag_Update: the logo is "displayed" once it has faded in (copyright alpha 255, `flag3 + 201` frames on) or on the first
    // press, which only reveals it; a press 20 ticks after that leaves for the file select.
    let (flag3, _) = title_flag_frames(tc);
    let mut display = false;
    let mut delay: u32 = 0;
    // Every button held when the title starts counts as held, so a press must be new (`input->press`).
    let mut held_before: u16 = button::START | button::CROSS | button::SQUARE;
    let mut last_frame: u32 = 0;
    unsafe { LOGO_FLOOR = 0 };
    unsafe { OOT_TITLE_LOGO = 0 };
    // Step the stateful spline through every elapsed frame, then evaluate its
    // fractional pose for the predicted presentation time.
    #[cfg(not(feature = "titlesync"))]
    let mut clock = crate::pace::CutClock::hblank();
    #[cfg(not(feature = "titlesync"))]
    let mut last_cs = 0u32;

    loop {
        telemetry::frame_begin(elapsed);
        let st = read_pad();

        // Advance the cutscene by real elapsed wall-clock (OoT's 20 fps), not per
        // rendered frame: our fill-bound field render is slow AND variable AND
        // differs across emulators, so a fixed per-render step plays at the wrong
        // speed (a fast loop on a faster emulator). `advance` = cutscene frames
        // elapsed since the last render; the camera stays frame-exact at each.
        // Clamp so a long stall can't spin the whole cutscene in one step.
        // Capture mode: advance exactly ONE cutscene frame per rendered frame, so a
        // diagnostic visual-frame capture lands on the same title cutscene frame
        // without depending on emulator wall-clock speed.
        #[cfg(feature = "titlesync")]
        let advance = 1;
        #[cfg(not(feature = "titlesync"))]
        let (cs_now, frac_q12) = clock.time();
        #[cfg(not(feature = "titlesync"))]
        let advance = {
            let advance = cs_now.wrapping_sub(last_cs).min(64);
            last_cs = cs_now;
            advance
        };
        if let Some(t) = tc {
            for _ in 0..advance {
                frame = frame.wrapping_add(1);
                if frame >= loop_at {
                    frame = 0;
                    spline = SplineState::new();
                    elapsed = 0; // replay the fade-in
                }
                // CutsceneCmd_UpdateCamEyeSpline applies a shot once curFrame is past its start frame and Camera_Demo1 steps it
                // once a game frame: at clock F the spline is stepped for F - 1 (`cutscene::camera_step`; here the clock starts
                // at 1, so clock 1 starts the first shot). The loop's restart at 0 leaves the camera to the fade-in.
                if frame > 0 {
                    t.step(&mut spline, frame - 1);
                }
                t.step_epona(&mut spline, frame);
            }
        } else {
            frame = frame.wrapping_add(advance);
            if frame >= loop_at {
                frame = 0;
                elapsed = 0;
            }
        }

        // The cutscene restarted (the attract-demo loop): the logo starts over, as a fresh En_Mag does.
        if frame < last_frame {
            display = false;
            unsafe { LOGO_FLOOR = 0 };
        }
        last_frame = frame;
        crate::cs_mark(5, frame);
        if !display && frame >= flag3 + LOGO_SETTLED {
            display = true;
            delay = 20;
        }
        delay = delay.saturating_sub(advance);
        // EnMag_Update: a new press of START, A (Cross) or B (Square), each button on its own edge.
        let held = [button::START, button::CROSS, button::SQUARE].into_iter().filter(|&b| st.buttons.is_held(b)).fold(0, |m, b| m | b);
        let mut leave = false;
        if held & !held_before != 0 {
            if !display || delay == 0 { crate::sfx::play_id(crate::sfx_ids::NA_SE_SY_PIECE_OF_HEART); }
            if !display {
                display = true;
                delay = 20;
                unsafe { LOGO_FLOOR = flag3 + LOGO_SETTLED };
            } else if delay == 0 {
                leave = true;
            }
        }
        held_before = held;
        unsafe { OOT_TITLE_LOGO = if !display { 0 } else if delay > 0 { 1 } else { 2 } };

        // Advance the shared gallop on the CUTSCENE clock (Epona + Link, one phase),
        // so it plays at true speed regardless of the fill-bound render rate.
        if spline.epona_moving() {
            unsafe { GALLOP_PHASE = GALLOP_PHASE.wrapping_add(advance.wrapping_mul(GALLOP_RATE)) };
        }

        // Sub-frame interpolation: the field is fill-bound (~7-8 fps) while the
        // cutscene clock is 20 fps, so each render advances ~2-3 whole cutscene
        // frames. Snapping the camera to whole frames makes it lurch unevenly (the
        // "oscillating between two positions" look). Interpolate eye/at/fov + Epona
        // to the predicted fractional cutscene position so motion is even at
        // whatever rate we render.
        #[cfg(feature = "titlesync")]
        let frac_q12 = 0i32; // frame-exact capture: no interpolation
        let (r, t, eye, epona_world, proj_h) = match tc {
            Some(tcam) => {
                // eval_interp returns eye/at at Q4 (world * 16) for a precise,
                // non-dithering look direction; render_scene wants world-unit eye.
                let (eye_q4, at_q4, fov, epona) =
                    tcam.eval_interp(&spline, frame.saturating_sub(1), frac_q12, loop_at - 1);
                // The title builds its own view, so it records the camera for the journeys as `titlecam::cutscene_view` does.
                #[cfg(any(feature = "gatelock", feature = "csview"))]
                unsafe { crate::OOT_CS_VIEW = [eye_q4[0], eye_q4[1], eye_q4[2], at_q4[0], at_q4[1], at_q4[2], frame as i32, crate::vbl::count() as i32]; }
                let h = crate::titlecam::proj_for_fov(fov);
                scene::set_projection_plane(h);
                room::set_proj_h(h as i32);
                let (r, t) = look_at_fine(eye_q4, at_q4);
                let eye = [eye_q4[0] >> 4, eye_q4[1] >> 4, eye_q4[2] >> 4];
                (r, t, eye, epona, h as i32)
            }
            None => {
                let (r, t) = title_view(None, &mut spline, frame, center, dist);
                let e = spline.eye;
                (
                    r,
                    t,
                    [e[0] >> 4, e[1] >> 4, e[2] >> 4],
                    spline.epona(),
                    H_PROJ as i32,
                )
            }
        };
        // Floor-snap Epona to the field terrain. The cue path is flat (~-34); the
        // N64 snaps the horse to the Hyrule Field collision (Y ~70-379 over hills),
        // so without it she sinks into rising ground. Sample the visible terrain
        // mesh at her (interpolated) XZ and override only the displayed Y -- the XZ
        // drive state is untouched. Link rides the saddle, so he follows.
        let epona_world = epona_world.map(|(mut p, rot)| {
            if let Some(fy) = field_floor_y(field, p[0], p[2]) {
                p[1] = fy;
            }
            (p, rot)
        });

        // Debug-log the per-frame camera state to the emulator's guest debug-log
        // (read via `--guest-debug-log`); diagnoses the vertical bob without OCR.
        #[cfg(feature = "emulator-telemetry")]
        {
            let (shot, kf, cf) = crate::titlecam::TitleCam::debug_state(&spline);
            let d = |v: i32| font::dec_i32(v);
            telemetry::dprint("CSDBG f=");
            telemetry::dprint(d(frame as i32).as_str());
            telemetry::dprint(" shot=");
            telemetry::dprint(d(shot as i32).as_str());
            telemetry::dprint(" kf=");
            telemetry::dprint(d(kf).as_str());
            telemetry::dprint(" cf=");
            telemetry::dprint(d(cf).as_str());
            telemetry::dprint(" eyeY=");
            telemetry::dprint(d(spline.eye[1] >> 4).as_str());
            telemetry::dprint(" atY=");
            telemetry::dprint(d(spline.at[1] >> 4).as_str());
            telemetry::dprint(" eyeX=");
            telemetry::dprint(d(eye[0]).as_str());
            telemetry::dprint(" eyeZ=");
            telemetry::dprint(d(eye[2]).as_str());
            telemetry::dprint(" atX=");
            telemetry::dprint(d(spline.at[0] >> 4).as_str());
            telemetry::dprint(" atZ=");
            telemetry::dprint(d(spline.at[2] >> 4).as_str());
            telemetry::dprint(" fov=");
            telemetry::dprint(d(spline.fov).as_str());
            if let Some((ep, er)) = epona_world {
                telemetry::dprint(" EPX=");
                telemetry::dprint(d(ep[0]).as_str());
                telemetry::dprint(" EPY=");
                telemetry::dprint(d(ep[1]).as_str());
                telemetry::dprint(" EPZ=");
                telemetry::dprint(d(ep[2]).as_str());
                telemetry::dprint(" EPR=");
                telemetry::dprint(d(er as i32).as_str());
                let dot = |row: &[i16; 3], p: &[i32; 3]| -> i32 {
                    ((row[0] as i32 * p[0]) + (row[1] as i32 * p[1]) + (row[2] as i32 * p[2])) >> 12
                };
                let vz = dot(&r.m[2], &ep) + t[2];
                telemetry::dprint(" EPVZ=");
                telemetry::dprint(d(vz).as_str());
                if vz > 0 {
                    let vx = dot(&r.m[0], &ep) + t[0];
                    let vy = dot(&r.m[1], &ep) + t[1];
                    telemetry::dprint(" EPSX=");
                    telemetry::dprint(d(160 + vx * proj_h / vz).as_str());
                    telemetry::dprint(" EPSY=");
                    telemetry::dprint(d(120 + vy * proj_h / vz).as_str());
                }
            }
            telemetry::dprint("\n");
        }

        telemetry::jit("title", frame * 48 + (frac_q12 as u32 * 48 >> 12));
        let setting = cue_setting(env, frame, &light_cues);
        let sky_grad = sky_gradient(sky, frame);
        // (Link's gallop now advances via the shared GALLOP_PHASE above.)
        render_scene(
            fb,
            field,
            tc,
            epona.as_deref_mut(),
            link,
            frame,
            eye,
            epona_world,
            &r,
            t,
            proj_h,
            setting,
            sky_grad,
        );

        // Fade in from black over the first FADE_FRAMES.
        if elapsed < FADE_FRAMES {
            fade_to_black((255 * (FADE_FRAMES - elapsed) / FADE_FRAMES) as i32);
        }
        // Fade to black into the loop point (see `loop_at`).
        if loop_at != u32::MAX && frame + LOOP_FADE_FRAMES >= loop_at {
            let left = loop_at.saturating_sub(frame);
            fade_to_black((255 * (LOOP_FADE_FRAMES - left.min(LOOP_FADE_FRAMES)) / LOOP_FADE_FRAMES) as i32);
        }

        crate::frametime::pump_music();
        let shown = fb.buffer_y(fb.drawing);
        let _ = fb.begin_deferred_swap();
        crate::hud::note_draw_target(fb);
        psx_rt::present::show_drawn((0, shown));
        telemetry::visual_frame();
        #[cfg(not(feature = "titlesync"))]
        clock.presented();

        if leave {
            // Fade out to black on the held frame (camera frozen), then hand off.
            for i in 1..=FADE_FRAMES {
                telemetry::frame_begin(elapsed.saturating_add(i));
                let _ = read_pad();
                render_scene(
                    fb,
                    field,
                    tc,
                    epona.as_deref_mut(),
                    link,
                    frame,
                    eye,
                    epona_world,
                    &r,
                    t,
                    proj_h,
                    setting,
                    sky_grad,
                );
                fade_to_black((255 * i / FADE_FRAMES) as i32);
                crate::frametime::pump_music();
                crate::vbl::wait();
                fb.swap(); crate::hud::note_draw_target(&fb);
                telemetry::visual_frame();
            }
            // The nightmare draws the same field on its own layer, which has none of the title's props.
            room::forget_room_caches();
            return IntroExit::Start;
        }
        elapsed = elapsed.saturating_add(1);
    }
}

/// Run the new-game Hyrule Field nightmare beat (`gHyruleFieldIntroNightmareCs`):
/// field camera from the real cutscene, plus En_Viewer channel 0 and 1 paths
/// drawn with En_Viewer's real Zelda/Ganondorf horse assets and Ganondorf's
/// horseback skeleton.
#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] pub fn run_nightmare(
    fb: &mut FrameBuffer,
    field: &Prm,
    cs_blob: &[u8],
    zelda_horse: Option<&PrmSkin>,
    ganon_horse: Option<&PrmSkin>,
    skin_ws: &mut [u32],
    zelda: Option<&Skm>,
    impa: Option<&Skm>,
    ganondorf: Option<&Skm>,
    link: Option<&Skm>,
    env: Option<&Env>,
    sky: Option<&Sky>,
) {
    let Some(cs) = TitleCam::new(cs_blob) else {
        return;
    };
    let mut spline = SplineState::new();
    #[cfg(feature = "nightmareganon")]
    let start_frame: u32 = 401;
    #[cfg(not(feature = "nightmareganon"))]
    let start_frame: u32 = 0;
    let mut frame = start_frame;
    // The script's CS_DESTINATION (CS_DEST_KOKIRI_FOREST_INTRO) ends the beat; the header's 3000 is only the lifetime.
    let script = nightmare_script();
    let Some((dest, end)) = script.destination() else { return };
    let end = u32::from(end);
    // The script frame whose music and rumble commands were acted on last (`crate::cutscene::events`).
    let mut acted = 0u32;

    // Capture-only fast starts must still advance the stateful B-spline camera
    // through skipped frames; otherwise frame 220 would render with shot-local
    // keyframe state from frame 0.
    for seed in 0..start_frame {
        crate::cutscene::camera_step(&cs, &mut spline, seed);
    }

    // The beat runs on the cutscene clock (20 Hz, three vblanks a frame) read at the time each
    // picture will be on screen, not once per rendered frame: the field costs 3 to 16 vblanks a
    // frame, so a per-frame step played the beat at a third of its speed and lurched with the render
    // time. Frames in between the clock's whole frames are interpolated (camera, cues, poses).
    // The fanfare's bank is read before the beat's clock starts (a disc read mid-beat would skip frames).
    crate::music::preload(crate::music::Cue::OpeningGanon);
    let mut clock = crate::pace::CutClock::hblank();
    // The beat's sound sheet (rain, thunder, the cut stings, the horses), cooked with the fanfare's bank: its rows
    // play on this clock's frames from `sfx::tick` (`frametime::pump_music`).
    crate::sfx::cue_begin(start_frame);
    let mut stepped = start_frame;
    let mut lightning = Lightning::default();
    loop {
        let (cf, frac) = clock.time();
        frame = start_frame + cf;
        crate::cs_mark(1, frame);
        if frame >= end {
            break;
        }
        // The script's music (`START_SEQ` at 330: `NA_BGM_OPENING_GANON`, Ganondorf's arrival) and rumble, on the frames crossed.
        crate::cutscene::events(&script, &mut acted, frame, 1);
        telemetry::frame_begin(frame);
        let st = read_pad();

        // The spline is stateful: step it through every frame the clock has crossed.
        while stepped <= frame {
            crate::cutscene::camera_step(&cs, &mut spline, stepped);
            stepped += 1;
        }
        // The spline is in the shot applied at the frame before the clock's (`cutscene::camera_step`).
        let (eye_q4, at_q4, fov, _) = cs.eval_interp(&spline, frame.saturating_sub(1), frac, end - 1);
        nightmare_waterfall(frame, eye_q4, at_q4);
        telemetry::jit("nightmare", frame * 48 + ((frac as u32 * 48) >> 12));
        let h = crate::titlecam::proj_for_fov(fov);
        scene::set_projection_plane(h);
        room::set_proj_h(h as i32);
        let mut view = look_at_fine(eye_q4, at_q4);
        crate::titlecam::apply_roll(&mut view, spline.roll);
        #[cfg(feature = "gatelock")]
        unsafe { crate::OOT_CS_CAMERA = [eye_q4[0], eye_q4[1], eye_q4[2], at_q4[0], at_q4[1], at_q4[2], fov, spline.roll as i32]; }
        // The nightmare builds its own view, so it records the camera for the journeys as `titlecam::cutscene_view` does.
        #[cfg(any(feature = "gatelock", feature = "csview"))]
        unsafe { crate::OOT_CS_VIEW = [eye_q4[0], eye_q4[1], eye_q4[2], at_q4[0], at_q4[1], at_q4[2], frame as i32, crate::vbl::count() as i32]; }
        // The skeleton close-ups place themselves to 1/16 unit (the view's translation is in whole units: about two units, 25
        // pixels, on Link's face at cutscene frame 484).
        room::set_skel_view_q4(Some(room::view_translation_q4(&view.0, eye_q4)));
        let (r, t) = view;
        let setting = nightmare_env_setting(env, frame);
        let sky_grad = nightmare_sky_gradient(sky, frame);

        unsafe { GALLOP_PHASE = frame.wrapping_mul(GALLOP_RATE) };
        render_nightmare_scene(
            fb,
            field,
            &cs,
            zelda_horse,
            ganon_horse,
            &mut *skin_ws,
            zelda,
            impa,
            ganondorf,
            link,
            frame,
            frac,
            &r,
            t,
            h as i32,
            setting,
            sky_grad,
            (&mut lightning, eye_q4, at_q4),
        );

        room::set_skel_view_q4(None);
        draw_nightmare_torches(&r, t, h as i32, frame); #[cfg(not(any(feature = "skipprologue")))] draw_nightmare_rain(&r, t, h as i32, eye_q4, at_q4, cs.player_command(frame).map(|c| if c.id == 1 { c.to[1] } else { c.from[1] }), frame); if let Some(c) = cs.player_command(frame).filter(|_| frame >= 176) { let p = if c.id == 1 { c.to } else { c.from }; crate::draw_navi_glow_world_nightmare(&r, t, h as i32, crate::navi_cs::idle_hover([p[0], p[1] + 55, p[2]], frame), frame, { let w = (frame << 12) + frac as u32; (w, w, crate::navi_cs::idle_hover_yaw(frame)) }); } // Navi hovers over Link's head from frame 176 (no channel-8 cue: hover case 0)
        // The script's 23 fills (`CutsceneCmd_Transition`): black cuts between the shots, the gray at its end.
        let (gray, alpha) = script.fill((frame << 12) + frac as u32).map_or((false, 0), |(c, a)| (c == crate::cutscene::FillColor::Gray, a));
        crate::cutscene::mark_fill(1, gray, alpha);
        screen_fill_nightmare(gray, alpha);
        letterbox();

        crate::frametime::pump_music();
        crate::vbl::wait();
        fb.swap(); crate::hud::note_draw_target(&fb);
        telemetry::visual_frame();
        clock.presented();

        if frame > 30 && st.buttons.is_held(button::START) {
            crate::loading_text::show(fb);
            break;
        }
    }
    crate::sfx::cue_end();
    crate::cutscene::rumble_off();
    if frame >= end {
        crate::cutscene::mark_destination(1, dest, end);
    }
}


/// The castle gate's two torches (`BgSpot00Hanebasi_DrawTorches`): a flame billboard at
/// (+-260, 128, 690) of the Hyrule Field scene, scaled 0.008 on the cutscene layer, with a point-glow
/// halo around it. The flame (`gEffFire1DL`, an animated fire texture) is drawn as additive
/// triangles: orange body, yellow core, a dim disc for the glow, sized from the measured retail
/// frames (about 40 units tall, a 55 unit halo) and swaying a little per cutscene frame.
#[inline(never)]
#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn draw_nightmare_torches(r: &Mat3I16, t: [i32; 3], proj_h: i32, frame: u32) {
    for side in 0..2i32 {
        let p = [if side == 0 { 260 } else { -260 }, 128, 690];
        let vx = (mdot_torch(&r.m[0], &p)) + t[0];
        let vy = (mdot_torch(&r.m[1], &p)) + t[1];
        let vz = (mdot_torch(&r.m[2], &p)) + t[2];
        if vz < 24 || proj_h <= 0 {
            continue;
        }
        let sx = 160 + vx * proj_h / vz;
        let sy = 120 + vy * proj_h / vz;
        // Pixels per unit, Q8: a unit at depth `vz` covers `proj_h / vz` pixels.
        let k = (proj_h << 8) / vz;
        let px = |units: i32| ((units * k) >> 8) as i16;
        if sx < -80 || sx > 400 || sy < -80 || sy > 320 {
            continue;
        }
        let (sx, sy) = (sx as i16, sy as i16);
        let ph = (frame as i32 + side * 7) * 0x0900;
        let lick = 30 + ((skeleton::sin16((ph * 2) as i16) as i32 * 4) >> 12);
        // The glow is four stacked additive discs (`draw_soft_glow`): the soft round halo the scene's point
        // light puts around the flame, 72 units across at the measured retail size. The flame
        // (`draw_torch_flame`, at the end of the file) is a ragged teardrop of gouraud triangles, yellow at
        // the core and red at the tip, 52 units tall, whose upper edge licks about with the cutscene frame
        // in place of the animated fire texture of `gEffFire1DL`. Each torch runs seven frames apart from
        // its twin. Retail draws the flame translucent over the dark stone; additive discs under an opaque
        // flame come close enough at this size and cost a few dozen small primitives a torch, not a quad.
        // The original turns the billboard to face the camera (`Camera_GetCamDirYaw` + 0x8000) and scrolls
        // the fire texture by 20 texels a frame, 128 texels apart for the second torch; on the screen that
        // is a flame that stays upright and flickers, so only the projected centre matters here. The sizes
        // scale with the distance (`px`), the phase does not: a flame twice as far away flickers at the
        // same rate. The glow is not part of this actor in the original (the scene's point lights give it)
        // but it is drawn from here because it is placed with the flame. The torches exist on the cutscene
        // layer only (`IS_CUTSCENE_LAYER`), which is the only place this function runs.
        //
        crate::room::fx::draw_halo(sx, sy, px(80), (106, 106, 9)); // the eight stacked discs this replaces summed to about (106, 106, 9) at the middle
        draw_torch_flame(sx, sy, px(18), px(lick), ph);
    }
}

/// `ACTOR_EN_VIEWER` (z_en_viewer.c).
pub(crate) const EN_VIEWER: u16 = 0x002A;
/// `ACTOR_BG_SPOT00_HANEBASI` (z_bg_spot00_hanebasi.c).
pub(crate) const BG_SPOT00_HANEBASI: u16 = 0x004A;

/// The actors of Hyrule Field's nightmare layer (scene layer 4, spot00 room 0), `(id, position, params)` in the list's order. The
/// drawbridge is `Bg_Spot00_Hanebasi` params -1 (`DT_DRAWBRIDGE`). The five `En_Viewer` take their type from `params >> 8`
/// (`EnViewer_Init`: `PARAMS_GET_NOMASK(params, 8)`): 0 Zelda's horse, 1 Impa, 2 Zelda, 3 young Ganondorf, 4 his horse. The viewers'
/// own positions only seed `EnViewer_UpdatePosition`, which puts each on its cue channel (0 for types 0 to 2, 1 for 3 and 4). The
/// cook's `the_field_nightmare_and_title_cast_match_the_game_tables_when_the_rom_is_present` test pins this list to the ROM.
const NIGHTMARE_CAST: [(u16, [i16; 3], u16); 6] = [
    (BG_SPOT00_HANEBASI, [0, -10, 670], 0xFFFF),
    (EN_VIEWER, [2313, -11, 2013], 0x0000),
    (EN_VIEWER, [2398, -12, 2017], 0x0101),
    (EN_VIEWER, [2313, -7, 2098], 0x0202),
    (EN_VIEWER, [2395, -2, 2098], 0x0303),
    (EN_VIEWER, [2361, -9, 2062], 0x0404),
];

/// En_River_Sound of the nightmare's layer (spot00 room 0, params 1: the small waterfall below the castle): `EnRiverSound_Draw` asks
/// for NA_SE_EV_WATER_WALL on every frame from frame 2 (the retail trace of the nightmare), heard from the cutscene camera.
const NIGHTMARE_WATERFALL: [i32; 3] = [-2862, -315, -500];
const NIGHTMARE_WATERFALL_FRAME: u32 = 2;

/// Hold the nightmare's waterfall this frame at where it is from the cutscene camera (eye and at, Q4), as the flight holds its own
/// (`main.rs` flight_waterfall): its sound travels with the nightmare's bank (`nightmare_sfx.rs` NA_SE_EV_WATER_WALL).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.text")]
fn nightmare_waterfall(frame: u32, eye: [i32; 3], at: [i32; 3]) {
    if frame < NIGHTMARE_WATERFALL_FRAME {
        return;
    }
    let yaw = crate::fixed::yaw_of(at[0] - eye[0], at[2] - eye[2]);
    let (gain, pan) = crate::river_sound::listen(NIGHTMARE_WATERFALL, eye.map(|v| v >> 4), yaw);
    crate::sfx::hold_at(crate::river_sound::NA_SE_EV_WATER_WALL, gain, pan);
}

/// The nightmare layer's `En_Viewer` of `type_` (`ENVIEWER_TYPE_*`), if it stands one.
#[inline(always)]
fn viewer_placed(type_: u16) -> bool {
    // A plain loop, inlined into the Nightmare image: `iter().any` left its search out of line in resident code.
    for a in &NIGHTMARE_CAST {
        if a.0 == EN_VIEWER && a.2 >> 8 == type_ {
            return true;
        }
    }
    false
}

/// The castle drawbridge (`Bg_Spot00_Hanebasi`, spot00 layer 4 room 0: params -1 at (0, -10, 670), unturned) and its two chains
/// (params 0 and 1, spawned as its children). On this layer `BgSpot00Hanebasi_Init` raises the bridge (rot.x -0x4000) and tilts the
/// chains (0xF020); the script's `CS_MISC_SET_CSFLAG_0` (frames 10..11) makes `BgSpot00Hanebasi_DrawbridgeWait` lower it, and
/// `BgSpot00Hanebasi_DrawbridgeRiseAndFall` steps it 80 a tick (`Math_ScaledStepToS`) while the chains follow at 80 * 0.4 once the
/// bridge is past -0x27D8. `BgSpot00Hanebasi_Draw` hangs each chain at (+-158, 10, 400) of the bridge's own frame.
#[cfg(not(any(feature = "skipprologue")))]
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.text")]
fn draw_drawbridge(r: &Mat3I16, t: [i32; 3], frame: u32) {
    let Some(&(_, at, _)) = NIGHTMARE_CAST.iter().find(|a| a.0 == BG_SPOT00_HANEBASI && a.2 == 0xFFFF) else { return };
    let origin = [i32::from(at[0]), i32::from(at[1]), i32::from(at[2])];
    let Some((model, slots)) = vram::drawbridge() else { return };
    let (mut bridge, mut chain, mut lowering) = (-0x4000i16, -0xFE0i16, false);
    // The script's `CS_MISC_SET_CSFLAG_0` entry (frame 10): the drawbridge starts down.
    let csflag_0 = nightmare_script().misc_window(MISC_SET_CSFLAG_0).map_or(u32::MAX, |w| u32::from(w.0));
    for f in 0..=frame {
        if lowering {
            lowering = !crate::fixed::scaled_step_to_s(&mut bridge, 0, 80);
            if bridge >= -0x27D8 {
                crate::fixed::scaled_step_to_s(&mut chain, 0, 32);
            }
        } else if bridge != 0 && f > csflag_0 {
            // Play_Update runs Actor_UpdateAll before Cutscene_UpdateScripted, so DrawbridgeWait sees the flag set on frame 10
            // one update later (11) and RiseAndFall takes its first step on the update after that (12).
            lowering = true;
        }
    }
    let turn = skeleton::rot_x16(bridge);
    // The model's chunk 0 is the chain, the rest the bridge (the cook's `--part-dl-off`).
    room::set_chunk_mask(!1);
    room::render_actor_rotated(model, slots, r, t, origin, &turn);
    room::set_chunk_mask(1);
    let hang = skeleton::rot_x16(chain);
    for x in [158, -158] {
        let p = [x, 10, 400];
        let hung = [origin[0] + mdot_torch(&turn.m[0], &p), origin[1] + mdot_torch(&turn.m[1], &p), origin[2] + mdot_torch(&turn.m[2], &p)];
        room::render_actor_rotated(model, slots, r, t, hung, &hang);
    }
    room::set_chunk_mask(u32::MAX);
}

/// The nightmare's lightning (`lightning.rs`).
#[cfg(not(any(feature = "skipprologue")))]
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.text")]
fn draw_nightmare_lightning(l: &mut Lightning, r: &Mat3I16, t: [i32; 3], proj_h: i32, eye_q4: [i32; 3], at_q4: [i32; 3], frame: u32) {
    let started = nightmare_script().misc_started(crate::lightning::MISC, l.next, frame);
    let yaw = crate::fixed::yaw_of(at_q4[0] - eye_q4[0], at_q4[2] - eye_q4[2]);
    crate::lightning::draw(l, started, frame, [eye_q4[0] >> 4, eye_q4[2] >> 4], yaw, vram::lightning(), #[inline(always)] |p| rain_screen(r, t, proj_h, p));
}

/// The nightmare's rain (`Environment_DrawRain`, z_kankyo.c). The script's `CS_MISC_RAIN` at frame 0 sets the rain to 20 drops and
/// `Environment_UpdateRain` raises the count 2 every 8 frames. Each frame every drop is placed anew at random within a 100-unit box
/// around the point 50 units down the view (`(Rand_ZeroOne() - 0.7) * 100` an axis): `gRaindropDL`, a sliver 64 units tall scaled
/// (0.4, 1.2, 0.4), leant along the wind (80, 80, 80) plus 500..700 up, in prim (150, 255, 255) at alpha 30 over the scene. While
/// Link stands below the eye as many ripples (`gEffShockwaveDL`, a 63-unit ring quad) lie at his feet + 2 within 140 of the point
/// 280 down the view, scaled 0.1 (0.02 when the eye is within 30 of the ground), white at alpha 120. Additive here: the drop's
/// colour is its prim times its alpha, the ripple's white times its alpha times its ring texels (about 150 of 255).
#[cfg(not(any(feature = "skipprologue")))]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
fn draw_nightmare_rain(r: &Mat3I16, t: [i32; 3], proj_h: i32, eye_q4: [i32; 3], at_q4: [i32; 3], link_y: Option<i32>, frame: u32) {
    let count = (2 * (frame / 8 + 1)).min(20);
    let mut eye = [0; 3];
    let mut d = [0; 3];
    for i in 0..3 {
        eye[i] = eye_q4[i] >> 4;
        d[i] = (at_q4[i] - eye_q4[i]) >> 4;
    }
    let len = crate::fixed::isqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    if len == 0 || proj_h <= 0 {
        return;
    }
    // Rand_ZeroOne as Q12, one sequence a cutscene frame (the drops hold for the frame's three fields).
    let mut seed = frame.wrapping_mul(0x9E37_79B1) ^ 0x2545_F491;
    for _ in 0..count {
        let mut ends = [[0; 3]; 2];
        let up = 80 + 500 + (rain_rand(&mut seed) * 200 >> 12);
        let n = crate::fixed::isqrt(2 * 80 * 80 + up * up);
        let half = [80 * 38 / n, up * 38 / n, -80 * 38 / n];
        for i in 0..3 {
            let p = eye[i] + d[i] * 50 / len + ((rain_rand(&mut seed) - 2867) * 100 >> 12);
            ends[0][i] = p + half[i];
            ends[1][i] = p - half[i];
        }
        if let (Some(a), Some(b)) = (rain_screen(r, t, proj_h, ends[0]), rain_screen(r, t, proj_h, ends[1])) {
            crate::add_tri([a, (a.0 + 1, a.1), b], (18, 30, 30));
        }
    }
    let Some(y) = link_y.filter(|y| *y < eye[1]) else { return };
    let radius = if y + 2 - eye[1] > -30 { 1 } else { 3 };
    for _ in 0..count {
        let c = [
            eye[0] + d[0] * 280 / len + ((rain_rand(&mut seed) - 2048) * 280 >> 12),
            y + 2,
            eye[2] + d[2] * 280 / len + ((rain_rand(&mut seed) - 2048) * 280 >> 12),
        ];
        let corners = [(radius, 0), (0, radius), (-radius, 0), (0, -radius)];
        for k in 0..4 {
            let (a, b) = (corners[k], corners[(k + 1) & 3]);
            if let (Some(a), Some(b)) = (rain_screen(r, t, proj_h, [c[0] + a.0, c[1], c[2] + a.1]), rain_screen(r, t, proj_h, [c[0] + b.0, c[1], c[2] + b.1])) {
                crate::add_tri([a, (a.0 + 1, a.1 + 1), b], (70, 70, 70));
            }
        }
    }
}

/// `Rand_ZeroOne` for the rain, Q12 (the LCG of `Rand_Next`).
#[cfg(not(any(feature = "skipprologue")))]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
fn rain_rand(seed: &mut u32) -> i32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 20) as i32
}

/// A world point on the screen, or `None` behind the near plane.
#[cfg(not(any(feature = "skipprologue")))]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
fn rain_screen(r: &Mat3I16, t: [i32; 3], proj_h: i32, p: [i32; 3]) -> Option<(i16, i16)> {
    let z = mdot_torch(&r.m[2], &p) + t[2];
    if z < 16 {
        return None;
    }
    let x = (160 + (mdot_torch(&r.m[0], &p) + t[0]) * proj_h / z).clamp(-1000, 1000);
    let y = (120 + (mdot_torch(&r.m[1], &p) + t[1]) * proj_h / z).clamp(-1000, 1000);
    Some((x as i16, y as i16))
}

#[inline]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn mdot_torch(row: &[i16; 3], v: &[i32; 3]) -> i32 {
    ((row[0] as i32 * v[0]) + (row[1] as i32 * v[1]) + (row[2] as i32 * v[2])) >> 12
}

/// The scene's own cutscene-layer light setting (`spot00_scene` layer 4, entry 0): the teal rig
/// retail draws the nightmare with.
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn nightmare_env_setting(env: Option<&Env>, _frame: u32) -> EnvSetting {
    match env {
        Some(e) => e.get(0),
        None => EnvSetting {
            ambient: (10, 10, 60),
            light1_dir: (73, -73, 73),
            light1_color: (155, 235, 235),
            light2_dir: (-73, 73, -73),
            light2_color: (135, 180, 190),
            fog_color: (0, 20, 35),
            fog_near: 960,
            z_far: 12800,
            blend_rate: 4,
        },
    }
}

#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn nightmare_sky_gradient(
    sky: Option<&Sky>,
    _frame: u32,
) -> Option<((u8, u8, u8), (u8, u8, u8), (u8, u8, u8))> {
    // Retail's nightmare sky reads (11, 26, 40) through the beat's haze (measured over the paired frames), a good deal lighter than the
    // night sky darkened by the factors this used to take (about (1, 10, 27)): the gradient runs from a little darker above to a little
    // lighter at the horizon around that.
    let _ = sky?;
    Some(((7, 21, 36), (13, 28, 43), (11, 26, 40)))
}

#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn render_nightmare_scene(
    fb: &mut FrameBuffer,
    field: &Prm,
    cs: &TitleCam,
    zelda_horse: Option<&PrmSkin>,
    ganon_horse: Option<&PrmSkin>,
    skin_ws: &mut [u32],
    zelda: Option<&Skm>,
    impa: Option<&Skm>,
    ganondorf: Option<&Skm>,
    link: Option<&Skm>,
    frame: u32,
    frac: i32,
    r: &Mat3I16,
    t: [i32; 3],
    proj_h: i32,
    setting: EnvSetting,
    sky_grad: Option<((u8, u8, u8), (u8, u8, u8), (u8, u8, u8))>,
    lightning: (&mut Lightning, [i32; 3], [i32; 3]),
) {
    #[cfg(not(feature = "emulator-telemetry"))]
    let _ = proj_h;

    scene::load_rotation(r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));

    let (sky_top, sky_horizon, sky_ground) =
        sky_grad.unwrap_or(((8, 10, 28), (30, 28, 42), (6, 6, 14)));
    fb.clear(sky_top.0, sky_top.1, sky_top.2);
    draw_sky(sky_top, sky_horizon, sky_ground);
    #[cfg(not(any(feature = "skipprologue")))]
    draw_nightmare_lightning(lightning.0, r, t, proj_h, lightning.1, lightning.2, frame);

    room::begin();
    apply_room_setting(Some(setting));
    room::set_fog_floor(0);
    let _ = room::render(field, vram::slots(), true, TITLE_SUBDIV);
    // The drawbridge goes into the room's ordering table, not the foreground pass below: its chains run back through the holes
    // above the gate into the gatehouse (a raised bridge's chains end 550 units inside it), and only the walls drawn over them
    // in this table hide that part, as the N64's depth buffer does. Each of the cooked chain's triangles takes its own slot.
    #[cfg(not(any(feature = "skipprologue")))]
    draw_drawbridge(r, t, frame);
    room::flush();

    // The cue actors (En_Viewer riders) draw as a foreground pass so the closed room mesh does not bury them.
    let ch0 = nightmare_cue(cs, 0, frame, frac);
    let ch1 = nightmare_cue(cs, 1, frame, frac);
    #[cfg(feature = "emulator-telemetry")]
    emit_nightmare_debug(frame, r, t, proj_h, ch0, ch1);
    let (impa_anim, impa_rate) = nightmare_impa_anim(ch0);
    let (zelda_anim, zelda_rate) = nightmare_zelda_anim(ch0);
    let (ganondorf_cue, ganondorf_anim, ganondorf_rate) = nightmare_ganondorf_clip(cs, ch1, frame);

    room::begin();
    apply_room_setting(Some(setting));
    if viewer_placed(0) {
        draw_nightmare_channel(
            zelda_horse,
            &mut *skin_ws,
            vram::zelda_horse_slots(),
            ch0,
            frame,
            frac,
            r,
            t,
            EPONA_SCALE_Q12,
            (128, 128, 128),
            None,
        );
    }
    if viewer_placed(1) {
        draw_nightmare_skeleton(
            impa,
            vram::impa_rider_slots(),
            ch0,
            frame,
            frac,
            r,
            t,
            impa_anim,
            impa_rate,
            IMPA_SKEL_SCALE,
            0,
            0,
        );
    }
    if viewer_placed(2) {
        if let Some(z) = zelda { unsafe { (*core::ptr::addr_of_mut!(vram::ZELDA_FACE)).show(z, zelda_face(frame)) } }
        draw_nightmare_skeleton(
            zelda,
            vram::zelda_rider_slots(),
            ch0,
            frame,
            frac,
            r,
            t,
            zelda_anim,
            zelda_rate,
            ZELDA_SKEL_SCALE,
            0,
            0,
        );
    }
    if viewer_placed(4) {
        draw_nightmare_channel(
            ganon_horse,
            &mut *skin_ws,
            vram::ganon_horse_slots(),
            ch1,
            frame,
            frac,
            r,
            t,
            EPONA_SCALE_Q12,
            (128, 128, 128),
            Some(cs),
        );
    }
    if viewer_placed(3) {
        draw_nightmare_skeleton(
            ganondorf,
            vram::ganon_rider_slots(),
            ganondorf_cue,
            frame,
            frac,
            r,
            t,
            ganondorf_anim,
            ganondorf_rate,
            GANONDORF_SKEL_SCALE,
            GANONDORF_SHAPE_Y_OFFSET,
            ganondorf_hidden_limbs(frame),
        );
    }
    draw_nightmare_link(link, cs, frame, frac, r, t);
    room::set_model_tint((128, 128, 128));
    room::set_skel_tint((128, 128, 128));
    room::set_skel_scale(100);
    room::flush();
}

/// Child Link from the script's player cue stream (`CS_CMD_PLAYER_CUE`). `sCueToCsActionMap` maps
/// cue id 5 to `PLAYER_CSACTION_8` (`func_808515A4`: the child "nwait" idle at 2/3 speed, root yaw
/// zeroed), id 6 to `PLAYER_CSACTION_9` (`gPlayerAnim_link_demo_furimuki`: he turns to look back,
/// played once and held) and id 1 to `PLAYER_CSACTION_3`, the one-frame move that places him at the
/// cue's end point. Each new cue restarts its clip.
#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn draw_nightmare_link(link: Option<&Skm>, cs: &TitleCam, frame: u32, frac: i32, r: &Mat3I16, t: [i32; 3]) {
    const NWAIT: usize = 25;
    const FURIMUKI: usize = 24;
    let (Some(s), Some(cue)) = (link, cs.player_command(frame)) else {
        return;
    };
    if s.anims().len() <= NWAIT {
        return;
    }
    let pos = if cue.id == 1 { cue.to } else { cue.from };
    // Each cue plays its clip from its own start (the retail trace restarts `curFrame` there). `gPlayerAnim_sude_nwait` runs one clip
    // frame per cutscene frame (baked every fifth of its 45 frames: a key per five); the `furimuki` turn runs 1.5 (baked every
    // fourth of 80: 0.375 keys per frame). Both measured on the retail trace (`retail-capture --trace`, the `link` lines).
    #[inline(always)]
    fn clip_at(s: &Skm, c: &crate::titlecam::PlayerCommand, t_q12: u32) -> (usize, u32) {
        // The trace counts from the frame after the cue's start (retail curFrame is 1.0 two frames after the cue start: the cue is
        // active from start + 1 and the first update plays frame 1).
        let since = t_q12.saturating_sub((c.start as u32 + 1) * 4096);
        if c.id == 6 {
            (FURIMUKI, (since * 3 / 8).min((s.anims()[FURIMUKI].frame_count as u32 - 1) << 12))
        } else {
            (NWAIT, since / 5)
        }
    }
    let now_q12 = (frame << 12) + frac as u32;
    let (anim, at) = clip_at(s, &cue, now_q12);
    // A new cue blends from the old cue's last pose (`LinkAnimation_Change` with negative `morphFrames`), as the retail trace shows
    // (root translation glides over cs223..226): the weight falls by 1.5 / |morphFrames| a frame, -4 for `nwait` and -6 for `furimuki`.
    let (since_start, morph_q12) = (now_q12.saturating_sub(cue.start as u32 * 4096), if cue.id == 6 { 6 * 4096 * 2 / 3 } else { 4 * 4096 * 2 / 3 });
    let morph_from = if since_start < morph_q12 && cue.start > 0 {
        cs.player_command(cue.start as u32 - 1).map(|old| clip_at(s, &old, cue.start as u32 * 4096))
    } else {
        None
    };
    #[cfg(feature = "gatelock")]
    unsafe { crate::OOT_CS_LINK = [pos[0], pos[1], pos[2], i32::from(cue.yaw), anim as i32, at as i32, i32::from(cue.id), cue.start as i32]; }
    room::set_skel_tint((128, 128, 128));
    // Player is lit by the scene's light setting like any actor (the cutscene layer's teal rig), not the blob's baked grey: the
    // baked shade drew him at about 0.6 of retail in red and green at the close-up.
    let lit = room::skel_lit();
    room::set_skel_lit(true);
    // Navi's glow (`EnElf_UpdateLights`: a white point light of radius 100) is bound to Player too, at the height the beat draws
    // her (frame 176 on, over his head): at the close-up she lights his face from above at about 0.7 of white.
    if frame >= 176 {
        room::set_world_point_light(Some(([pos[0], pos[1] + 55, pos[2]], 100, (255, 255, 255))));
    }
    unsafe {
        // OoT draws child Link's limbs with the animation's root translation scaled to 0.64.
        let riders_scale = RIDE_POSE.root_scale;
        RIDE_POSE.root_scale = 2621;
        skeleton::ZERO_ROOT_LIMB_YAW = true;
        match morph_from {
            Some(old) => { RIDE_POSE.compute_q12_morph(s, (s, old.0, old.1), (s, anim, at), (since_start * 4096 / morph_q12) as i32, &Mat3I16::rotate_y((cue.yaw as u16) >> 8)); }
            None => { RIDE_POSE.compute_q12(s, anim, at, &Mat3I16::rotate_y((cue.yaw as u16) >> 8)); }
        }
        skeleton::ZERO_ROOT_LIMB_YAW = false;
        RIDE_POSE.root_scale = riders_scale;
        // Player's focus point, as `Player_PostLimbDraw` takes it: (1100, -700, 0) in the head limb (index 10), world Q4.
        #[cfg(feature = "gatelock")]
        {
            let (r, p) = (&RIDE_POSE.rot[10], RIDE_POSE.pos[10]);
            let head = core::array::from_fn::<i32, 3, _>(|k| {
                let local = (i32::from(r.m[k][0]) * 1100 - i32::from(r.m[k][1]) * 700) >> 12;
                pos[k] * 16 + (p[k] + local) * 16 / 100
            });
            crate::OOT_CS_HEAD = head;
            for m in 0..21 { crate::OOT_CS_LIMBS[m] = core::array::from_fn(|k| pos[k] * 16 + RIDE_POSE.pos[m][k] * 16 / 100); }
        }
        // Player_DrawImpl: the eyes and mouth the clip's face byte names (the pose just noted it), else the blink. The blink is
        // skeleton::Blink's six-frame shape (half, half, closed x3, half) once every 60 cutscene frames, from the frame alone: no state.
        let timer = 60 - (frame % 60) as i32;
        let blink = if timer > 6 { 0 } else if timer > 4 || timer < 2 { 1 } else { 2 };
        vram::skm_swap_texture(s, usize::from(skeleton::face_state(blink)));
        room::render_skeleton(s, &RIDE_POSE, vram::skm_slots(), r, t, pos);
    }
    room::set_world_point_light(None);
    room::set_skel_lit(lit);
}

/// The cue of `channel` `frac` (Q12) of the way from cutscene frame `frame` to the next: the
/// position and heading are blended with the next frame's while it is the same cue (a new cue is a
/// cut, not a glide).
#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn nightmare_cue(cs: &TitleCam, channel: u16, frame: u32, frac: i32) -> Option<NightmareCue> {
    let (pos, yaw, id, start, end) = cs.actor_cue_window(channel, frame)?;
    let mut cue = NightmareCue { pos, yaw, id, start, end };
    if frac > 0 {
        if let Some((p1, y1, id1, s1, _)) = cs.actor_cue_window(channel, frame + 1) {
            if id1 == id && s1 == start {
                let l = |a: i32, b: i32| a + (((b - a) * frac) >> 12);
                cue.pos = [l(pos[0], p1[0]), l(pos[1], p1[1]), l(pos[2], p1[2])];
                cue.yaw = yaw.wrapping_add((((y1.wrapping_sub(yaw)) as i32 * frac) >> 12) as i16);
            }
        }
    }
    Some(cue)
}

#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn nightmare_zelda_anim(cue: Option<NightmareCue>) -> (u8, u32) {
    match cue.map(|c| c.id) {
        Some(6) => (ZELDA_ALERT_ANIM, 2),
        _ => (ZELDA_RIDE_ANIM, 3),
    }
}

#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn nightmare_impa_anim(cue: Option<NightmareCue>) -> (u8, u32) {
    match cue.map(|c| c.id) {
        Some(6) => (IMPA_ALERT_ANIM, 2),
        _ => (IMPA_RIDE_ANIM, 3),
    }
}

#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn nightmare_ganondorf_anim(cue: Option<NightmareCue>) -> (u8, u32) {
    match cue.map(|c| c.id) {
        Some(1) => (GANONDORF_REAR_ANIM, 1),
        Some(4) => (GANONDORF_LOOK_START_ANIM, 1),
        Some(5) => (GANONDORF_MAGIC_LOOP_ANIM, 1),
        Some(11) => (GANONDORF_LOOK_LOOP_ANIM, 1),
        Some(12) => (GANONDORF_RIDE_ANIM, 3),
        _ => (GANONDORF_IDLE_ANIM, 1),
    }
}

/// Frames Ganondorf keeps rearing into the cue 2 that follows a cue 1. `EnViewer_UpdateImpl` sets the shared `sTimer` to 100 on
/// every frame of cue 1 and each of the beat's five En_Viewer actors counts it down once a frame; cue 2 starts the idle loop only at 0.
const GANONDORF_REAR_HOLD: u32 = 21;

/// Ganondorf's clip and the cue whose start times it: after a rear (cue 1) he rears on through the first frames of the next cue 2,
/// then starts the idle loop from its first frame there (retail RDRAM at VI 9126, cutscene frame 400: gYoungGanondorfHorsebackIdleAnim
/// at curFrame 4; the cue 2 window starts at 375). The cue's position and heading are unchanged.
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn nightmare_ganondorf_clip(cs: &TitleCam, ch1: Option<NightmareCue>, frame: u32) -> (Option<NightmareCue>, u8, u32) {
    let (anim, rate) = nightmare_ganondorf_anim(ch1);
    if let Some(mut cue) = ch1.filter(|c| c.id == 2 && c.start > 0) {
        if let Some((_, _, 1, rear_start, _)) = cs.actor_cue_window(1, cue.start - 1) {
            if frame < cue.start + GANONDORF_REAR_HOLD {
                cue.start = rear_start;
                return (Some(cue), GANONDORF_REAR_ANIM, 1);
            }
            cue.start += GANONDORF_REAR_HOLD;
            return (Some(cue), anim, rate);
        }
    }
    (ch1, anim, rate)
}

/// Ganondorf's horse state across cutscene frames: the next frame to step, the clip (0 rearing once, 1 idle, 2 rearing
/// looped), its frame, and the shared `sTimer`.
static mut GANON_HORSE: [u32; 4] = [0; 4];
/// The cutscene frame of the horse's first `EnViewer_UpdateImpl` (the extractor's `HORSE_GANON_FIRST_UPDATE`, read off
/// the retail trace).
const GANON_HORSE_FIRST_UPDATE: u32 = 2;

/// Ganondorf's horse (`ENVIEWER_TYPE_4_HORSE_GANONDORF`, z_en_viewer.c `EnViewer_UpdateImpl`) on cutscene frame `frame`,
/// as a flipbook frame of its PRMA (clip 0 `gHorseGanonRearingAnim`, clip 1 `gHorseGanonIdleAnim`). It spawns rearing
/// once and holds the last frame; cue 1 sets `sTimer` to 100 and restarts the rearing as a loop if it was idle; cue 2
/// starts the idle loop once `sTimer` is 0. `sTimer` is shared by the beat's five En_Viewer actors, each counting it down
/// once a frame, updated newest first. Each clip advances one frame a cutscene frame. Steps forward from the last frame
/// it saw, and starts over when the frame goes back.
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
fn ganon_horse_frame(cs: &TitleCam, horse: &PrmSkin, frame: u32) -> usize {
    let (Some((rear_at, rear_len)), Some((idle_at, idle_len))) = (horse.clip(0), horse.clip(1)) else {
        return 0;
    };
    let (rear_len, idle_len) = (rear_len as u32, idle_len as u32);
    let st = unsafe { &mut *core::ptr::addr_of_mut!(GANON_HORSE) };
    if frame + 1 < st[0] {
        *st = [0; 4];
    }
    let [next, mut clip, mut cur, mut timer] = *st;
    for c in next..=frame {
        let cue = cs.actor_cue_id(1, c);
        for viewer in (0..5u32).rev() {
            let horse = viewer == 4 && c >= GANON_HORSE_FIRST_UPDATE;
            timer = timer.saturating_sub(1);
            if horse {
                cur = match clip {
                    0 => (cur + 1).min(rear_len - 1),
                    1 => (cur + 1) % idle_len,
                    _ => (cur + 1) % rear_len,
                };
            }
            if viewer == 3 || horse {
                match cue {
                    Some(2) if timer == 0 && horse && clip != 1 => (clip, cur) = (1, 0),
                    Some(1) => {
                        timer = 100;
                        if horse && clip == 1 {
                            (clip, cur) = (2, 0);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    *st = [frame.max(next.saturating_sub(1)) + 1, clip, cur, timer];
    cur as usize + if clip == 1 { idle_at } else { rear_at }
}

/// Both gate torches reach actors near the midpoint. They are point lights on the cutscene
/// layer (`BgSpot00Hanebasi_SetTorchLightInfo`: at (+-260, 168, 690), radius 300 at the cutscene's flame scale 0.008, yellow at a
/// random 128..255 every frame); `Actor_Draw` binds them to every actor, horse and rider alike, by its position.
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
fn nightmare_torches(frame: u32) {
    let torch = |side: i32| {
        let k = 128 + ((frame.wrapping_mul(0x9E37_79B9).wrapping_add(side as u32 * 0x85EB_CA6B) >> 25) as u8);
        ([if side == 0 { 260 } else { -260 }, 168, 690], 300, (k, k, 0))
    };
    room::set_gate_lights(torch(0), torch(1));
}

#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn draw_nightmare_channel(
    horse: Option<&PrmSkin>,
    skin_ws: &mut [u32],
    horse_slots: &[vram::TexSlot],
    cue: Option<NightmareCue>,
    frame: u32,
    frac: i32,
    r: &Mat3I16,
    t: [i32; 3],
    horse_scale: i32,
    horse_tint: (u8, u8, u8),
    ganon_cs: Option<&TitleCam>,
) {
    let Some(cue) = cue else {
        return;
    };
    let Some(horse) = horse else {
        return;
    };
    let gallop = match ganon_cs {
        Some(cs) => ganon_horse_frame(cs, horse, frame),
        None => (((frame as usize * 3) << 12) + frac as usize * 3) >> 12,
    };

    room::set_model_tint(horse_tint);
    nightmare_torches(frame);
    room::render_actor_skinned(
        horse,
        gallop,
        skin_ws,
        horse_slots,
        r,
        t,
        cue.pos,
        cue.yaw,
        horse_scale,
    );
    room::set_world_point_light(None);
    room::set_model_tint((128, 128, 128));
}

#[optimize(size)]
/// Child Zelda's face in the nightmare (`EnViewer_DrawZelda`, Hyrule Field, layer 4), as `vram::Face` states: right eye (segment 8:
/// 0 `gChildZeldaEyeInTex`, 1 blink, 2 shut, 3 wide), left eye (segment 9: 0 `gChildZeldaEyeOutTex`, then the same three), mouth
/// (segment 10: 0 `gChildZeldaMouthWorriedTex`, 1 surprised). The cook's `--face-swaps` lists the alternates in that order.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
fn zelda_face(frame: u32) -> [u8; 3] {
    let eyes = match frame {
        0..=770 => 0,
        771 | 791 => 1,
        772 | 792 => 2,
        773..=790 => 3,
        _ => 0,
    };
    let mouth = u8::from((758..848).contains(&frame));
    [eyes, eyes, mouth]
}

/// Young Ganondorf's hidden limb (0-based): `EnViewer_Ganondorf3OverrideLimbDraw` draws his left hand (limb 5, 1-based) as
/// `gYoungGanondorfOpenLeftHandDL` from cutscene frame 400 of layer 4. The cook appends the open hand as limb 23 (`--limb-alt 5:0xE1A8`).
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
fn ganondorf_hidden_limbs(frame: u32) -> u32 {
    const LEFT_HAND: u32 = 4;
    const OPEN_LEFT_HAND: u32 = 23;
    if frame >= 400 { 1 << LEFT_HAND } else { 1 << OPEN_LEFT_HAND }
}

#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn draw_nightmare_skeleton(
    skm: Option<&Skm>,
    slots: &[vram::TexSlot],
    cue: Option<NightmareCue>,
    frame: u32,
    frac: i32,
    r: &Mat3I16,
    t: [i32; 3],
    anim: u8,
    frame_rate: u32,
    scale: i32,
    y_offset: i32,
    hidden: u32,
) {
    let Some(s) = skm else {
        return;
    };
    let Some(cue) = cue else {
        return;
    };
    let mut pos = cue.pos;
    pos[1] += y_offset;

    room::set_skel_scale(scale);
    // Lit as `Actor_Draw` lights every En_Viewer: the scene's rig through the normals the cook keeps, and both gate torches
    // bound at the origin the skeleton draw is given.
    room::set_skel_tint((128, 128, 128));
    let lit = room::skel_lit();
    room::set_skel_lit(true);
    nightmare_torches(frame);
    unsafe {
        let local_frame = frame.saturating_sub(cue.start);
        RIDE_POSE.compute_q12(
            s,
            anim as usize,
            ((local_frame << 12) + frac as u32).wrapping_mul(frame_rate),
            &Mat3I16::rotate_y((cue.yaw as u16) >> 8),
        );
        room::render_skeleton_hidden(s, &RIDE_POSE, slots, r, t, pos, hidden);
    }
    room::set_world_point_light(None);
    room::set_skel_lit(lit);
    room::set_skel_scale(100);
}

#[cfg(feature = "emulator-telemetry")]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn emit_nightmare_debug(
    frame: u32,
    r: &Mat3I16,
    t: [i32; 3],
    proj_h: i32,
    ch0: Option<NightmareCue>,
    ch1: Option<NightmareCue>,
) {
    const KEY_FRAMES: [u32; 16] = [
        50, 60, 70, 120, 145, 180, 220, 260, 300, 340, 360, 375, 401, 418, 430, 488,
    ];
    if frame % 20 != 0 && !KEY_FRAMES.contains(&frame) {
        return;
    }

    let d = |v: i32| font::dec_i32(v);
    telemetry::dprint("NMDBG f=");
    telemetry::dprint(d(frame as i32).as_str());

    let emit = |label: &str, cue: Option<NightmareCue>| {
        telemetry::dprint(label);
        let Some(c) = cue else {
            telemetry::dprint(" none");
            return;
        };
        telemetry::dprint(" id=");
        telemetry::dprint(d(c.id as i32).as_str());
        telemetry::dprint(" cue=");
        telemetry::dprint(d(c.start as i32).as_str());
        telemetry::dprint("-");
        telemetry::dprint(d(c.end as i32).as_str());
        telemetry::dprint(" yaw=");
        telemetry::dprint(d(c.yaw as i32).as_str());
        telemetry::dprint(" pos=");
        telemetry::dprint(d(c.pos[0]).as_str());
        telemetry::dprint(",");
        telemetry::dprint(d(c.pos[1]).as_str());
        telemetry::dprint(",");
        telemetry::dprint(d(c.pos[2]).as_str());
        if let Some((sx, sy, vz)) = project_title_point(r, t, proj_h, c.pos) {
            telemetry::dprint(" screen=");
            telemetry::dprint(d(sx).as_str());
            telemetry::dprint(",");
            telemetry::dprint(d(sy).as_str());
            telemetry::dprint(" vz=");
            telemetry::dprint(d(vz).as_str());
        } else {
            telemetry::dprint(" offscreen");
        }
    };

    emit(" ch0", ch0);
    emit(" ch1", ch1);
    telemetry::dprint("\n");
}

/// `gHyruleFieldIntroNightmareCs`'s own commands (fills, music, rumble, MISC, destination; `oot-extract --cs-script-of nightmare`),
/// in the Nightmare image that plays them.
#[repr(C, align(4))]
struct NightmareScript([u8; include_bytes!("../../data/scenes/spot00_intro_nightmare.ocs").len()]);
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.rodata")]
static NIGHTMARE_SCRIPT: NightmareScript = NightmareScript(*include_bytes!("../../data/scenes/spot00_intro_nightmare.ocs"));
/// `CS_MISC_SET_CSFLAG_0` (`CutsceneMiscType` 3).
const MISC_SET_CSFLAG_0: u16 = 3;

/// The nightmare's script (checked by its host test against the cook).
#[inline(always)]
fn nightmare_script() -> crate::cutscene::Commands<'static> {
    crate::cutscene::Commands::checked(&NIGHTMARE_SCRIPT.0)
}

/// Cinematic bars: `Letterbox_SetSizeTarget(32)` in every cutscene. Inlined: only the Prologue and Nightmare images call it.
#[inline(always)]
pub(crate) fn letterbox() {
    gpu::draw_rect_flat(0, 0, 320, 32, 0, 0, 0);
    gpu::draw_rect_flat(0, 208, 320, 32, 0, 0, 0);
}

/// Two full-screen triangles of colour `c` in `mode`.
#[inline(always)]
fn full_screen(mode: BlendMode, c: u8) {
    gpu::draw_tri_flat_blended([(0, 0), (320, 0), (0, 240)], c, c, c, mode);
    gpu::draw_tri_flat_blended([(320, 0), (320, 240), (0, 240)], c, c, c, mode);
}

/// Alpha-blend a full-screen fill of black or gray 160 (`envCtx.screenFillColor`) as best the
/// GPU's blend modes allow: subtract for near-black or near-clear, half blends in between.
/// The Prologue image's copy; [`screen_fill_nightmare`] is the Nightmare image's (neither image can call the other).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
pub(crate) fn screen_fill(gray: bool, alpha: u8) {
    screen_fill_body(gray, alpha);
}

/// [`screen_fill`] for the nightmare.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.text")]
fn screen_fill_nightmare(gray: bool, alpha: u8) {
    screen_fill_body(gray, alpha);
}

#[inline(always)]
fn screen_fill_body(gray: bool, alpha: u8) {
    if gray {
        if alpha == 255 {
            gpu::draw_rect_flat(0, 0, 320, 240, 160, 160, 160);
        } else {
            // scene * 0.5^n + 160 * (1 - 0.5^n)
            for _ in 0..((alpha as u32 * 4 + 128) / 255).min(3) {
                full_screen(BlendMode::Average, 160);
            }
        }
    } else if alpha >= 192 || alpha < 64 {
        fade_to_black(alpha as i32);
    } else {
        full_screen(BlendMode::Average, 0);
    }
}

/// This title frame's view matrix: the faithful cutscene spline's eye->at look
/// when a spline blob is present, else the fallback slow orbit of the field.
fn title_view(
    tc: Option<&TitleCam>,
    spline: &mut SplineState,
    frame: u32,
    center: [i32; 3],
    dist: i32,
) -> (Mat3I16, [i32; 3]) {
    match tc {
        Some(_) => {
            // The spline is already stepped to `frame` by the caller; just project.
            // Faithful per-frame fov: set the projection plane from the spline's
            // interpolated viewAngle so our zoom matches OoT's (the data runs
            // 40-60 deg; our old fixed H=180 was ~83 deg, far too wide).
            let h = crate::titlecam::proj_for_fov(spline.fov);
            scene::set_projection_plane(h);
            room::set_proj_h(h as i32);
            look_at_fine(spline.eye, spline.at)
        }
        None => {
            scene::set_projection_plane(H_PROJ);
            room::set_proj_h(H_PROJ as i32);
            orbit_camera(center, dist, frame).view()
        }
    }
}

/// EnHorse_CsWarpRearing plays the rear once, then repeats idle at 1.5
/// animation frames per cutscene tick. Other cues use the shared rider phase.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn title_horse_frame(tc: &TitleCam, horse: &PrmSkin, frame: u32, phase: usize) -> usize {
    if let Some(cue) = tc.player_command(frame) {
        if cue.id == 65 {
            if let (Some((rear, count)), Some((idle, len))) = (horse.clip(1), horse.clip(2)) {
                let tick = (frame - cue.start as u32) as usize;
                let last = count - 1;
                let switch = (last * 2).div_ceil(3) + 1;
                if tick < switch {
                    return rear + (tick * 3 / 2).min(last);
                }
                return idle + ((tick - switch) % (len * 2).div_ceil(3)) * 3 / 2;
            }
        }
    }
    phase % horse.clip(0).map_or(1, |(_, len)| len)
}

/// Render one intro frame: load the camera (spline or orbit fallback), clear to
/// the dawn sky, draw the field, and composite the logo/text overlay. Split out
/// so the fade-out can keep drawing the held frame while it darkens.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn render_scene(
    fb: &mut FrameBuffer,
    field: &Prm,
    tc: Option<&TitleCam>,
    epona: Option<&mut TitleHorse>,
    link: Option<&Skm>,
    frame: u32,
    eye: [i32; 3],
    epona_world: Option<([i32; 3], i16)>,
    r: &Mat3I16,
    t: [i32; 3],
    proj_h: i32,
    setting: Option<EnvSetting>,
    sky_grad: Option<((u8, u8, u8), (u8, u8, u8), (u8, u8, u8))>,
) {
    #[cfg(not(feature = "emulator-telemetry"))]
    let _ = proj_h;

    // Load the faithful spline camera into the GTE for the field projection.
    scene::load_rotation(r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));

    // Sky gradient from the real skydome colours (zenith -> horizon), falling
    // back to the legacy hardcoded gradient.
    let (sky_top, sky_horizon, sky_ground) = sky_grad.unwrap_or((SKY_TOP, SKY_HORIZON, SKY_GROUND));

    // The field owns the resident terrain texture set for the whole title; Epona
    // uses the actor texture slots uploaded alongside the title assets.
    // Subdivide the big grazing terrain tris: the low title camera makes the
    // foreground span huge depth, so affine mapping smears the grass badly. This
    // used to be off because a slower render stalled the cutscene, but the
    // cutscene now advances by vblanks (VBLANKS_PER_CS_FRAME), independent of
    // render rate -- a slower frame just draws fewer times, it no longer freezes
    // the camera. room.rs only splits edges whose affine error passes its
    // per-edge test, at perspective-correct screen midpoints, so the cost is
    // bounded and concentrated on the near ground (TITLE_SUBDIV levels).
    // First ordering table: the landscape. The horse/rider pass follows in its own
    // table; the title card (En_Mag) goes last so it sits over the field AND the
    // riders.
    // The title plays on Hyrule Field's layer 7 (`gHyruleFieldTitleScreenCs`): its own trees, bushes and rocks (En_Wood02,
    // Obj_Mure2), baked into the field as that layer's instances.
    room::show_layer_instances(field);
    // The river close-up in gHyruleFieldTitleScreenCs looks up from y=-37,
    // between the water (-60) and the bank rim (-20). The exposed slope
    // fills the bottom of the frame. Camera segments use frame - 1.
    room::set_exposed_bank(frame > 1080 && frame <= 1105);
    room::begin();
    apply_room_setting(setting);
    #[cfg(feature = "emulator-telemetry")]
    let field_stats = room::render(field, vram::slots(), true, TITLE_SUBDIV);
    #[cfg(not(feature = "emulator-telemetry"))]
    let _ = room::render(field, vram::slots(), true, TITLE_SUBDIV);
    #[cfg(feature = "emulator-telemetry")]
    {
        let d = |v: i32| font::dec_i32(v);
        telemetry::dprint("RSDBG f=");
        telemetry::dprint(d(frame as i32).as_str());
        telemetry::dprint(" tex=");
        telemetry::dprint(d(field_stats.textured as i32).as_str());
        telemetry::dprint(" flat=");
        telemetry::dprint(d(field_stats.flat as i32).as_str());
        telemetry::dprint(" near=");
        telemetry::dprint(d(field_stats.near as i32).as_str());
        telemetry::dprint(" back=");
        telemetry::dprint(d(field_stats.back as i32).as_str());
        telemetry::dprint(" budget=");
        telemetry::dprint(d(field_stats.budget as i32).as_str());
        telemetry::dprint(" chunks=");
        telemetry::dprint(d(field_stats.chunks as i32).as_str());
        telemetry::dprint(" cnear=");
        telemetry::dprint(d(field_stats.chunk_near as i32).as_str());
        telemetry::dprint(" cfar=");
        telemetry::dprint(d(field_stats.chunk_far as i32).as_str());
        telemetry::dprint(" cscreen=");
        telemetry::dprint(d(field_stats.chunk_screen as i32).as_str());
        telemetry::dprint("\n");
    }
    room::set_exposed_bank(false);
    // Field preparation only writes CPU-side packets. Keep the previous
    // buffer on screen until VBlank, then select the other target before
    // the first GP0 command. Restore the camera after terrain projection.
    psx_rt::present::wait_drawn_idle();
    fb.apply_draw_target();
    scene::load_rotation(r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    if skybox::ready() {
        // The real vr_fine skydome, blended by the title clock exactly as
        // `Environment_UpdateSkybox` does (night -> dawn 4:00-5:00, dawn -> day
        // 6:00-8:00). Nothing else needs clearing: the cube covers the frame.
        let (a, b, blend) = skybox_state(title_day_time(frame));
        // The cube's rasteriser edge rule can leave the first row and column uncovered on
        // silicon, which then keep the previous frame's pixels: clear first.
        fb.clear(sky_top.0, sky_top.1, sky_top.2);
        skybox::draw(r, a, b, blend);
        scene::load_rotation(r);
        scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    } else {
        fb.clear(sky_top.0, sky_top.1, sky_top.2);
        draw_sky(sky_top, sky_horizon, sky_ground);
    }
    // The moon, projected through the loaded view and stamped over the night sky
    // (only with a real env -- the orbit fallback has no faithful eye). Drawn
    // before the field so the terrain occludes it below the horizon.
    if setting.is_some() {
        draw_moon(eye, frame);
    }
    room::flush();

    // Epona moving along the cutscene's player-cue path at her current
    // flipbook frame. Drawn BEFORE the title card: the logo and "PRESS START"
    // sit over the whole 3D scene, so the rider passes behind them.
    if let (Some(tc), Some(ep)) = (tc, epona) {
        if let Some((epos, eyaw)) = epona_world {
            apply_room_setting(setting);
            room::begin();
            #[cfg(feature = "emulator-telemetry")]
            let feet = [epos[0], epos[1] - EPONA_FEET_DROP, epos[2]];
            let horse_frame = title_horse_frame(tc, &ep.skin, frame, unsafe { GALLOP_PHASE >> 12 } as usize);
            room::set_model_tint((128, 128, 128));
            let posed = room::render_actor_skinned(&ep.skin, horse_frame, &mut *ep.ws, vram::epona_slots(), r, t, epos, eyaw,
                EPONA_SCALE_Q12);
            room::set_model_tint((128, 128, 128));
            // Her rider's seat, `Skin_GetLimbPos(skin, 30, {600, -1670, 0})` (`EnHorse_PostDraw`), from this pose (posed now
            // if she was out of view and not drawn).
            let rider_anchor = match posed {
                Some(p) => crate::skin::limb_point(&p, EPONA_RIDER_LIMB, EPONA_RIDER_OFFSET),
                None => ep.skin.pose_limb(horse_frame, &mut *ep.ws, EPONA_RIDER_LIMB).and_then(|p| crate::skin::limb_point(&p, EPONA_RIDER_LIMB, EPONA_RIDER_OFFSET)),
            };

            // Link riding her: pose the skeleton with the gallop-ride animation and
            // seat it from Epona's animated rider anchor, matching EnHorse_PostDraw
            // + Player's rideActor placement. His textures are uploaded alongside
            // Epona's, so he renders with his tunic/skin.
            if let (Some(s), Some(anchor)) = (link, rider_anchor) {
                room::set_skel_scale(LINK_SKEL_SCALE);
                room::set_skel_tint(setting.map_or((128, 128, 128), |s| rider_env_tint(&s)));
                unsafe {
                    // Interpolated pose at the SHARED gallop phase -- same clock as
                    // Epona, sub-frame blended (the N64 reads curFrame fractional).
                    RIDE_POSE.compute_q12(
                        s,
                        RIDE_ANIM as usize,
                        GALLOP_PHASE,
                        &Mat3I16::rotate_y((eyaw as u16) >> 8),
                    );
                    override_pose_root(&mut RIDE_POSE, PLAYER_BASE_TRANSL, eyaw);
                    let mut rider_origin_actor =
                        epona_model_point_world(epos, eyaw, EPONA_SCALE_Q12, anchor);
                    rider_origin_actor[1] += RIDER_PLAYER_Y_OFFSET;
                    #[cfg(feature = "emulator-telemetry")]
                    let mut rider_origin_feet =
                        epona_model_point_world(feet, eyaw, EPONA_SCALE_Q12, anchor);
                    #[cfg(feature = "emulator-telemetry")]
                    {
                        rider_origin_feet[1] += RIDER_PLAYER_Y_OFFSET;
                    }
                    #[cfg(feature = "emulator-telemetry")]
                    emit_rider_debug(
                        frame,
                        horse_frame,
                        GALLOP_PHASE,
                        epos,
                        feet,
                        eyaw,
                        anchor,
                        rider_origin_actor,
                        rider_origin_feet,
                        &RIDE_POSE,
                        r,
                        t,
                        proj_h,
                    );
                    room::render_skeleton(
                        s,
                        &RIDE_POSE,
                        vram::skm_slots(),
                        r,
                        t,
                        rider_origin_actor,
                    );
                }
                room::set_skel_tint((128, 128, 128));
                room::set_skel_scale(100);
            }
            room::flush();
        }
    }
    overlay(frame, tc);
}

fn epona_model_point_world(origin: [i32; 3], yaw: i16, scale_q12: i32, p: Pos) -> [i32; 3] {
    let rot = Mat3I16::rotate_y((yaw as u16) >> 8);
    let v = rot.transform(Vec3I16::new(p.x, p.y, p.z));
    [
        origin[0] + ((v[0] * scale_q12) >> 12),
        origin[1] + ((v[1] * scale_q12) >> 12),
        origin[2] + ((v[2] * scale_q12) >> 12),
    ]
}

fn override_pose_root(pose: &mut Pose, root: [i32; 3], yaw: i16) {
    let old = pose.pos[0];
    let rot = Mat3I16::rotate_y((yaw as u16) >> 8);
    let new = rot.transform(Vec3I16::new(root[0] as i16, root[1] as i16, root[2] as i16));
    let delta = [new[0] - old[0], new[1] - old[1], new[2] - old[2]];
    pose.root = root;
    for i in 0..pose.num_limbs as usize {
        pose.pos[i][0] += delta[0];
        pose.pos[i][1] += delta[1];
        pose.pos[i][2] += delta[2];
    }
}

#[cfg(feature = "emulator-telemetry")]
fn emit_rider_debug(
    frame: u32,
    gallop: usize,
    phase_q12: u32,
    epos: [i32; 3],
    feet: [i32; 3],
    eyaw: i16,
    anchor: Pos,
    rider_actor: [i32; 3],
    rider_feet: [i32; 3],
    pose: &Pose,
    r: &Mat3I16,
    t: [i32; 3],
    proj_h: i32,
) {
    let d = |v: i32| font::dec_i32(v);
    let vec = |label: &str, v: [i32; 3]| {
        telemetry::dprint(label);
        telemetry::dprint("(");
        telemetry::dprint(d(v[0]).as_str());
        telemetry::dprint(",");
        telemetry::dprint(d(v[1]).as_str());
        telemetry::dprint(",");
        telemetry::dprint(d(v[2]).as_str());
        telemetry::dprint(")");
    };
    let screen = |label: &str, p: [i32; 3]| {
        telemetry::dprint(label);
        match project_title_point(r, t, proj_h, p) {
            Some((sx, sy, vz)) => {
                telemetry::dprint("(");
                telemetry::dprint(d(sx).as_str());
                telemetry::dprint(",");
                telemetry::dprint(d(sy).as_str());
                telemetry::dprint(",");
                telemetry::dprint(d(vz).as_str());
                telemetry::dprint(")");
            }
            None => telemetry::dprint("(off)"),
        }
    };
    let pelvis = room::pelvis_offset(pose);
    let root_world_actor = [
        rider_actor[0] + pelvis[0],
        rider_actor[1] + pelvis[1],
        rider_actor[2] + pelvis[2],
    ];
    let root_world_feet = [
        rider_feet[0] + pelvis[0],
        rider_feet[1] + pelvis[1],
        rider_feet[2] + pelvis[2],
    ];

    telemetry::dprint("RIDDBG f=");
    telemetry::dprint(d(frame as i32).as_str());
    telemetry::dprint(" gal=");
    telemetry::dprint(d(gallop as i32).as_str());
    telemetry::dprint(" ph=");
    telemetry::dprint(d(phase_q12 as i32).as_str());
    telemetry::dprint(" yaw=");
    telemetry::dprint(d(eyaw as i32).as_str());
    vec(" ep=", epos);
    vec(" feet=", feet);
    vec(
        " anch=",
        [anchor.x as i32, anchor.y as i32, anchor.z as i32],
    );
    vec(" ridA=", rider_actor);
    vec(" ridF=", rider_feet);
    vec(" root=", pose.root);
    vec(" pel=", pelvis);
    vec(" rwA=", root_world_actor);
    vec(" rwF=", root_world_feet);
    telemetry::dprint(" dY=");
    telemetry::dprint(d(rider_actor[1] - rider_feet[1]).as_str());
    screen(" epS=", epos);
    screen(" ftS=", feet);
    screen(" ridAS=", rider_actor);
    screen(" ridFS=", rider_feet);
    screen(" rwAS=", root_world_actor);
    screen(" rwFS=", root_world_feet);
    telemetry::dprint("\n");
}

#[cfg(feature = "emulator-telemetry")]
fn project_title_point(
    r: &Mat3I16,
    t: [i32; 3],
    proj_h: i32,
    p: [i32; 3],
) -> Option<(i32, i32, i32)> {
    let vx = mdot_title(&r.m[0], &p) + t[0];
    let vy = mdot_title(&r.m[1], &p) + t[1];
    let vz = mdot_title(&r.m[2], &p) + t[2];
    if vz <= 0 || proj_h <= 0 {
        return None;
    }
    Some((160 + vx * proj_h / vz, 120 + vy * proj_h / vz, vz))
}

#[cfg(feature = "emulator-telemetry")]
fn mdot_title(row: &[i16; 3], v: &[i32; 3]) -> i32 {
    ((row[0] as i32 * v[0]) + (row[1] as i32 * v[1]) + (row[2] as i32 * v[2])) >> 12
}

/// Darken the whole frame by `v` (0..255) via a full-screen subtractive quad.
/// `v == 255` is full black; `0` is a no-op. Drawn last, so logo + text fade too. Inlined into every caller (the title and both
/// [`screen_fill`] copies), so no resident copy stays.
#[inline(always)]
pub(crate) fn fade_to_black(v: i32) {
    let v = v.clamp(0, 255) as u8;
    if v == 0 {
        return;
    }
    const W: i16 = 320;
    const H: i16 = 240;
    gpu::draw_tri_flat_blended([(0, 0), (W, 0), (0, H)], v, v, v, BlendMode::Subtract);
    gpu::draw_tri_flat_blended([(W, 0), (W, H), (0, H)], v, v, v, BlendMode::Subtract);
}

/// Fill the framebuffer with the dawn-sky gradient, drawn before the field so the terrain composites over it.
pub fn draw_sky(top: (u8, u8, u8), horizon: (u8, u8, u8), ground: (u8, u8, u8)) {
    for (corners, colors) in sky(top, horizon, ground) {
        gpu::draw_tri_gouraud(corners, colors);
    }
}

/// The screen-filling sky gradient: two gouraud bands meeting at the horizon. The gameplay loop links it behind the scene
/// (`room::set_sky`) for the day sky.
#[inline(always)]
pub fn sky(top: (u8, u8, u8), horizon: (u8, u8, u8), ground: (u8, u8, u8)) -> [([(i16, i16); 3], [(u8, u8, u8); 3]); 4] {
    const W: i16 = 320;
    const H: i16 = 240;
    [
        // Overhead -> horizon haze.
        ([(0, 0), (W, 0), (0, HORIZON_Y)], [top, top, horizon]),
        ([(W, 0), (W, HORIZON_Y), (0, HORIZON_Y)], [top, horizon, horizon]),
        // Horizon haze -> dusky ground.
        ([(0, HORIZON_Y), (W, HORIZON_Y), (0, H)], [horizon, horizon, ground]),
        ([(W, HORIZON_Y), (W, H), (0, H)], [horizon, ground, ground]),
    ]
}

/// Placeholder camera: a slow orbit of the field centre, pitched slightly down,
/// at a fraction of the full-framing distance so the field fills the frame.
fn orbit_camera(center: [i32; 3], dist: i32, frame: u32) -> Camera {
    let yaw = ((frame * ORBIT_STEP_NUM) / ORBIT_STEP_DEN) as u16;
    // Pull in from the whole-AABB framing so the field reads as scenery, not a
    // distant speck; look slightly downward over it.
    let d = (dist / 2).max(2000);
    Camera::looking_at(center, d, yaw, -20)
}

/// Draw the 2D overlay: the textured shield logo + title text (the real
/// title-pack graphics, relocated into spare VRAM by `title::init_at`), and
/// "PRESS START" from the ordered font. The cutscene sets
/// `CS_MISC_SET_CSFLAG_3` at frame 230 and `CS_MISC_SET_CSFLAG_4` at 1270
/// (`gHyruleFieldTitleScreenCs`, carried in the OTCM header), then `En_Mag`'s
/// fade-in / fade-out states control when the card is actually visible.
/// Fallback for flag 3 when the OTCM blob predates the header field.
const LOGO_APPEAR: u32 = 230;

/// The script's CSFLAG_3 / CSFLAG_4 cue frames from the OTCM header, falling
/// back to the known frame-230 cue for flag 3 (flag 4 then never fires).
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
fn title_flag_frames(tc: Option<&TitleCam>) -> (u32, u32) {
    match tc {
        Some(t) if t.flag3_frame() != 0 => (t.flag3_frame(), t.flag4_frame()),
        _ => (LOGO_APPEAR, 0),
    }
}
/// The N64 frame at cs1601 is already ~37% bright: a fade of about this length
/// ends at the destination frame.
const LOOP_FADE_FRAMES: u32 = 16;

/// Frames after the logo's cue at which it has fully faded in (copyright alpha 255: `title::intro_logo_alphas`).
const LOGO_SETTLED: u32 = 201;
/// The earliest frame the logo is drawn at: a press before it faded in shows it settled (0: no press yet).
static mut LOGO_FLOOR: u32 = 0;
/// The title's En_Mag state for journeys: 0 while the logo is fading in, 1 once it is displayed (faded in, or shown by the first
/// press) while the 20 tick delay runs, 2 once a press leaves for the file select.
#[no_mangle]
pub static mut OOT_TITLE_LOGO: u32 = 0;

fn overlay(frame: u32, tc: Option<&TitleCam>) {
    if !title::logo_placed() {
        return;
    }
    let (flag3, flag4) = title_flag_frames(tc);
    let frame = frame.max(unsafe { LOGO_FLOOR });
    if frame < flag3 {
        return;
    }
    let alphas = title::intro_logo_alphas(frame, flag3, flag4);
    if title::ready() {
        let _ = title::draw_intro_logo(frame, flag3, flag4);
    }

    // "PRESS START" -- the decomp draws it RED (YREG 4/5/6 = 255,30,30) at
    // x=119 y=174 (En_Mag), with the same 26-frame breathing alpha, and only
    // while copyrightAlpha >= 200 (so it is the first thing to go in the fade).
    if font::ready() {
        press_start_text(alphas.prompt);
    }
}

/// "PRESS" and the Start prompt, placed as `EnMag_DrawInner` places "PRESS START": each glyph is the ordered font's
/// 16x16 `FILENAME_UPPERCASE` texture (`Font_LoadOrderedFont`: the `kanji`
/// fullwidth letters) drawn at `YREG(2)` = 16 * 63/100 = 10 px, advancing
/// `YREG(8)` = 7 px (the cells overlap) with a `YREG(9)` = 5 px gap after
/// "PRESS", from x = `YREG(7)` = 119, y = `YREG(10)` + 171 = 174; a black copy
/// at (+1,+1) first, then `YREG(4..6)` red (255,30,30), both at the 26-frame
/// breathing alpha (`textFadeTimer * 10`).
fn press_start_text(alpha: u8) {
    if alpha == 0 {
        return;
    }
    const CELL: i16 = 10; // YREG(2) = 16 * 63 / 100
    const ADVANCE: i16 = 7; // YREG(8)
    const GAP: i16 = 5; // YREG(9)
    // YREG(7) is 119 for the eleven letters of "PRESS START" (82 px, centred on 160). "PRESS" (35 px), the gap, 2 px and the
    // 12 px prompt are 54 px: centred on 160 the same way.
    const X: i16 = 133;
    const Y: i16 = 174; // YREG(10) + 171
    // The black copy blends `bg * (1 - a)`; the PS1 draws it as a subtraction (`font::draw_cell`), which takes all of the
    // dark title background away under every lit texel (hard black edges). Retail's shadow keeps the background about 22
    // levels darker (s1204 shadowmeas.py, n64-002130: 50 -> 28). Measured on our frame (background 43), a subtraction of 28
    // at most takes 12 away and 50 takes 25 (the cooked cells' soft texels and the 5-bit buffer absorb part), so 42:
    // the shadow reads 22.6 on a background of 42.7 (20 levels).
    const SHADOW_DEPTH: u32 = 42;
    let shadow = (u32::from(alpha) * SHADOW_DEPTH / 255) as u8;
    for (dx, dy, c, a) in [(1, 1, (0, 0, 0), shadow), (0, 0, (0xFF, 0x1E, 0x1E), alpha)] {
        font::draw_ordered_text(X + dx, Y + dy, "PRESS", CELL, ADVANCE, c, a);
        // The button is its controller prompt (12 px, a row above the 10 px letters' top), where "START" began.
        font::draw_start_prompt(X + 5 * ADVANCE + GAP + 2 + dx, Y - 1 + dy, c, a);
    }
}

/// Bounding-box centre + a framing distance for the placeholder orbit, from the
/// chunk bounding spheres (same method as `main::compute_framing`).
/// Terrain height (world Y) of the field render mesh under `(px, pz)`, or `None`
/// if no triangle covers that XZ. The N64 floor-snaps the title horse to the
/// Hyrule Field collision; we don't load it, so we sample the visible terrain
/// mesh (which is that ground) instead -- brute force over the field's triangles
/// (~once/frame, CPU is idle while the GPU is fill-bound). Returns the HIGHEST
/// covering surface (the open gallop path has a single layer). All math stays in
/// i32 by working in a v0-local frame and reducing the barycentric weights before
/// the Y interpolation (the target MISCOMPILES i64 division).
fn field_floor_y(field: &Prm, px: i32, pz: i32) -> Option<i32> {
    let mut best: Option<i32> = None;
    for c in field.chunks() {
        // Skip chunks whose bounding sphere cannot cover (px, pz) in XZ: the
        // field is chunked spatially, so this leaves a handful of the ~200.
        let dx = px - c.cx as i32;
        let dz = pz - c.cz as i32;
        let r = c.radius as i32;
        if dx * dx + dz * dz > r * r {
            continue;
        }
        let pos = field.positions(c);
        for t in field.triangles(c) {
            let (ia, ib, ic) = (t.v0 as usize, t.v1 as usize, t.v2 as usize);
            if ia >= pos.len() || ib >= pos.len() || ic >= pos.len() {
                continue;
            }
            let (v0, v1, v2) = (&pos[ia], &pos[ib], &pos[ic]);
            // Edges + query point relative to v0 (small -> i32-safe products).
            let e1x = v1.x as i32 - v0.x as i32;
            let e1z = v1.z as i32 - v0.z as i32;
            let e2x = v2.x as i32 - v0.x as i32;
            let e2z = v2.z as i32 - v0.z as i32;
            let qx = px - v0.x as i32;
            let qz = pz - v0.z as i32;
            let det = e1x * e2z - e2x * e1z;
            if det == 0 {
                continue;
            }
            // Barycentric numerators (weight of v1, v2), each scaled by det.
            let mut an = qx * e2z - e2x * qz;
            let mut bn = e1x * qz - qx * e1z;
            let mut dd = det;
            if dd < 0 {
                an = -an;
                bn = -bn;
                dd = -dd;
            }
            if an < 0 || bn < 0 || an + bn > dd {
                continue; // (px,pz) outside this triangle's XZ projection
            }
            // y = v0.y + (an*dy1 + bn*dy2)/det; reduce by 8 bits to stay in i32.
            let dy1 = v1.y as i32 - v0.y as i32;
            let dy2 = v2.y as i32 - v0.y as i32;
            let r = dd >> 8;
            let y = if r != 0 {
                v0.y as i32 + ((an >> 8) * dy1 + (bn >> 8) * dy2) / r
            } else {
                v0.y as i32
            };
            best = Some(best.map_or(y, |b| b.max(y)));
        }
    }
    best
}

fn framing(prm: &Prm) -> ([i32; 3], i32) {
    let (mut minx, mut miny, mut minz) = (i32::MAX, i32::MAX, i32::MAX);
    let (mut maxx, mut maxy, mut maxz) = (i32::MIN, i32::MIN, i32::MIN);
    for c in prm.chunks() {
        let r = c.radius as i32;
        minx = minx.min(c.cx as i32 - r);
        maxx = maxx.max(c.cx as i32 + r);
        miny = miny.min(c.cy as i32 - r);
        maxy = maxy.max(c.cy as i32 + r);
        minz = minz.min(c.cz as i32 - r);
        maxz = maxz.max(c.cz as i32 + r);
    }
    if minx > maxx {
        return ([0, 0, 0], 8000);
    }
    let center = [(minx + maxx) / 2, (miny + maxy) / 2, (minz + maxz) / 2];
    let half = ((maxx - minx).max(maxy - miny).max(maxz - minz)) / 2;
    let dist = (half * H_PROJ as i32) / 110;
    (center, dist)
}

/// The flame of a castle-gate torch: a ragged teardrop `wide` pixels either side and `tall` high, drawn as
/// a gouraud fan from a yellow core to a red tip. The rim points sit at fixed fractions of the size
/// (percent of `wide`, percent of `tall`, colour); the upper ones lick about with `ph`, the cutscene
/// frame's phase (each torch has its own), by the pixel amounts in the last column.
#[inline(never)]
#[optimize(size)]
#[inline(never)] #[optimize(size)] #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")] fn draw_torch_flame(sx: i16, sy: i16, wide: i16, tall: i16, ph: i32) {
    const RIM: [(i32, i32, [u8; 3], i32); 8] = [
        (0, 45, [255, 190, 30], 0),
        (100, 10, [245, 130, 10], 0),
        (75, -40, [235, 95, 0], 1),
        (38, -100, [200, 50, 0], 2),
        (0, -45, [235, 100, 0], 1),
        (-34, -92, [200, 50, 0], 2),
        (-75, -40, [235, 95, 0], 1),
        (-100, 10, [245, 130, 10], 0),
    ];
    let mut pts = [(0i16, 0i16); 8];
    for (i, p) in pts.iter_mut().enumerate() {
        let (dx, dy, _, amp) = RIM[i];
        let lick = (i32::from(skeleton::sin16((ph * (3 + i as i32) + i as i32 * 0x2000) as i16)) * amp) >> 12;
        *p = (sx + (dx * i32::from(wide) / 100 + lick) as i16, sy + (dy * i32::from(tall) / 100) as i16);
    }
    let core = (sx, sy + (8 * i32::from(tall) / 100) as i16);
    for i in 0..8 {
        let j = (i + 1) % 8;
        let c = |k: usize| (RIM[k].2[0], RIM[k].2[1], RIM[k].2[2]);
        gpu::draw_tri_gouraud([core, pts[i], pts[j]], [(255, 240, 110), c(i), c(j)]);
    }
}
