//! Runtime reader for the **OENV** scene environment blob (the extractor's
//! `--env` output): OoT's `EnvLightSettings` -- ambient + two directional
//! lights + fog colour / near / far -- parsed zero-copy from an embedded blob.
//!
//! These are the real per-scene values OoT feeds the RSP. We use the fog colour
//! (+ near/far) to depth-blend geometry toward the horizon haze that defines
//! Hyrule Field, and the ambient/fog colours to tint the sky, so a room reads as
//! the actual place instead of flat dark geometry.

#![allow(dead_code)]

/// One environment setting (24 B in the blob; see `tools/oot-extract/src/env.rs`).
#[derive(Clone, Copy)]
pub struct EnvSetting {
    pub ambient: (u8, u8, u8),
    pub light1_dir: (i8, i8, i8),
    pub light1_color: (u8, u8, u8),
    pub light2_dir: (i8, i8, i8),
    pub light2_color: (u8, u8, u8),
    pub fog_color: (u8, u8, u8),
    pub fog_near: u16,
    pub z_far: i16,
    /// `ENV_LIGHT_SETTINGS_BLEND_RATE_U8`: `lightBlend` step per frame in 1/255
    /// when this setting is the TARGET of a light-setting switch (z_kankyo.c
    /// `Environment_Update`; 0 is bumped to 1). Record pad byte 0x03.
    pub blend_rate: u8,
}

const HEADER: usize = 8;
// One OENV record is 28 bytes: six 4-byte (rgb+pad) colour/dir fields (0x00..0x18)
// then fog_near u16 (0x18) and z_far i16 (0x1A). Must match the extractor's
// `write_oenv`; a wrong stride corrupts every setting past index 0.
const REC: usize = 28;

/// Borrowed view over an OENV blob.
pub struct Env<'a> {
    bytes: &'a [u8],
    count: usize,
}

impl<'a> Env<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Env<'a>> {
        if bytes.len() < HEADER || &bytes[0..4] != b"OENV" {
            return None;
        }
        let count = psx_math::le::read_u16(bytes, 6) as usize;
        if HEADER + count * REC > bytes.len() {
            return None;
        }
        Some(Env { bytes, count })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// The light setting OoT applies at `day_time` for a `LIGHT_MODE_TIME`
    /// scene on light config 0 (the default `envCtx->lightConfig`, z_kankyo.c
    /// `Environment_Init`): `sTimeBasedLightConfigs[0]` picks the row whose
    /// `[startTime, endTime)` holds the time, then blends `lightSetting` toward
    /// `nextLightSetting` by the time's position in the row
    /// (`Environment_LerpWeight`, z_kankyo.c `Environment_Update`).
    #[optimize(size)]
    #[inline(never)] pub fn time_setting(&self, day_time: u16) -> EnvSetting { // one copy: scene entry and Navi's talk lights share it
        // { startTime, endTime, lightSetting, nextLightSetting } -- config 0.
        // 3 = night, 0 = dawn, 1 = day, 2 = dusk.
        const T: [(u16, u16, usize, usize); 7] = [
            (clock_time(0, 0), clock_time(4, 0) + 1, 3, 3),
            (clock_time(4, 0) + 1, clock_time(6, 0), 3, 0),
            (clock_time(6, 0), clock_time(8, 0) + 1, 0, 1),
            (clock_time(8, 0) + 1, clock_time(16, 0), 1, 1),
            (clock_time(16, 0), clock_time(17, 0) + 1, 1, 2),
            (clock_time(17, 0) + 1, clock_time(19, 0) + 1, 2, 3),
            (clock_time(19, 0) + 1, 0xFFFF, 3, 3), // CLOCK_TIME(24, 0) - 1
        ];
        let mut row = T[T.len() - 1];
        for r in T {
            if day_time >= r.0 && day_time < r.1 {
                row = r;
                break;
            }
        }
        let a = self.get(row.2);
        let b = self.get(row.3);
        if row.2 == row.3 {
            let (light1_dir, light2_dir) = sun_dirs(day_time);
            return EnvSetting { light1_dir, light2_dir, ..a };
        }
        // Environment_LerpWeight(endTime, startTime, time): 0..1 across the row, Q8.
        let span = (row.1 - row.0) as i32;
        let w = if span > 0 { (((day_time - row.0) as i32) << 8) / span } else { 0 };
        let mix = |x: u8, y: u8| ((x as i32 * (256 - w) + y as i32 * w) >> 8) as u8;
        let mix3 = |x: (u8, u8, u8), y: (u8, u8, u8)| (mix(x.0, y.0), mix(x.1, y.1), mix(x.2, y.2));
        // OoT lerps colours, fog near and zFar; the light directions are not
        // blended, they follow the sun (see `sun_dirs`).
        let (light1_dir, light2_dir) = sun_dirs(day_time);
        EnvSetting {
            ambient: mix3(a.ambient, b.ambient),
            light1_dir,
            light1_color: mix3(a.light1_color, b.light1_color),
            light2_dir,
            light2_color: mix3(a.light2_color, b.light2_color),
            fog_color: mix3(a.fog_color, b.fog_color),
            fog_near: ((a.fog_near as i32 * (256 - w) + b.fog_near as i32 * w) >> 8) as u16,
            z_far: ((a.z_far as i32 * (256 - w) + b.z_far as i32 * w) >> 8) as i16,
            blend_rate: b.blend_rate,
        }
    }

    /// The scene's skybox id (scene command 0x11), when the blob carries the
    /// extractor's trailer after the last record. Blobs cooked before the trailer
    /// existed return `None`, and callers keep their old behaviour for them.
    pub fn skybox_id(&self) -> Option<u8> {
        let t = HEADER + self.count * REC;
        let tail = self.bytes.get(t..t + 5)?;
        if &tail[0..4] == b"SKYB" {
            Some(tail[4])
        } else {
            None
        }
    }

    /// Whether the header's lights hold one setting (`LIGHT_MODE_SETTINGS`, scene command 0x11 byte 6) instead of following the
    /// clock: the trailer's byte after the skybox id. Each scene layer has its own header (Kokiri Forest's ending layers 4 to 6 hold
    /// theirs while its play layer follows the clock). `false` for a blob without the trailer.
    pub fn holds_setting(&self) -> bool {
        let t = HEADER + self.count * REC;
        self.bytes.get(t..t + 6).is_some_and(|tail| &tail[0..4] == b"SKYB" && tail[5] != 0)
    }

    /// The setting the header shows with no override (`Environment_Update`): setting 0 (`envCtx->lightSetting`, 0 from
    /// `Environment_Init`) under `LIGHT_MODE_SETTINGS`, else the clock's ([`Env::time_setting`]).
    #[inline(never)]
    pub fn start_setting(&self, day_time: u16) -> EnvSetting {
        if self.holds_setting() { self.get(0) } else { self.time_setting(day_time) }
    }

    /// Setting `i` (clamped to the last if out of range).
    pub fn get(&self, i: usize) -> EnvSetting {
        let i = i.min(self.count.saturating_sub(1));
        let o = HEADER + i * REC;
        let b = self.bytes;
        let u3 = |k: usize| (b[o + k], b[o + k + 1], b[o + k + 2]);
        let i3 = |k: usize| (b[o + k] as i8, b[o + k + 1] as i8, b[o + k + 2] as i8);
        EnvSetting {
            ambient: u3(0x00),
            light1_dir: i3(0x04),
            light1_color: u3(0x08),
            light2_dir: i3(0x0C),
            light2_color: u3(0x10),
            fog_color: u3(0x14),
            fog_near: psx_math::le::read_u16(b, o + 0x18),
            z_far: psx_math::le::read_i16(b, o + 0x1A),
            blend_rate: b[o + 0x03].max(1),
        }
    }
}

/// `SKYBOX_UNSET_1D`: the skybox id of Kokiri Forest and the Deku Tree. The
/// game draws no skybox for it; the screen is filled with the scene's fog
/// colour instead (the fog filter runs at full strength for exactly this id).
pub const SKYBOX_UNSET_1D: u8 = 0x1D;

/// Directions of the two scene lights for a time-driven (`LIGHT_MODE_TIME`)
/// scene, as `(light 1, light 2)`.
///
/// The sun sweeps a circle in the X/Y plane with the day clock, leaning a
/// little toward +Z: with `a` the clock's distance from noon as a binary
/// angle, it points at `x = -sin(a) * 120`, `y = cos(a) * 120`,
/// `z = cos(a) * 20`, each truncated toward zero into a signed byte. Light 2
/// is the moon, straight opposite. The room settings' own direction fields
/// are ignored in this mode. Integer only: the trig is the skeleton's Q12
/// table, so a component can sit one step off the float original.
pub fn sun_dirs(day_time: u16) -> ((i8, i8, i8), (i8, i8, i8)) {
    let a = day_time.wrapping_sub(clock_time(12, 0)) as i16;
    let (s, c) = (crate::fixed::sin(a), crate::fixed::cos(a));
    let x = -(s * 120) / 4096;
    let y = (c * 120) / 4096;
    let z = (c * 20) / 4096;
    ((x as i8, y as i8, z as i8), (-x as i8, -y as i8, -z as i8))
}

/// Time-of-day sky configs in an `OSKY` blob (sunrise, day, sunset, night), each
/// a (zenith, horizon) colour pair sampled from OoT's real skydome textures.
pub const SKY_SUNRISE: usize = 0;
pub const SKY_DAY: usize = 1;
pub const SKY_NIGHT: usize = 3;

const SKY_HEADER: usize = 8;
const SKY_REC: usize = 6;

/// Borrowed view over an `OSKY` blob: per-config (zenith, horizon) sky colours.
pub struct Sky<'a> {
    bytes: &'a [u8],
    count: usize,
}

impl<'a> Sky<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Sky<'a>> {
        if bytes.len() < SKY_HEADER || &bytes[0..4] != b"OSKY" {
            return None;
        }
        let count = psx_math::le::read_u16(bytes, 6) as usize;
        if SKY_HEADER + count * SKY_REC > bytes.len() {
            return None;
        }
        Some(Sky { bytes, count })
    }

    /// (zenith, horizon) colours for config `i` (clamped).
    pub fn config(&self, i: usize) -> ((u8, u8, u8), (u8, u8, u8)) {
        let i = i.min(self.count.saturating_sub(1));
        let o = SKY_HEADER + i * SKY_REC;
        let b = self.bytes;
        ((b[o], b[o + 1], b[o + 2]), (b[o + 3], b[o + 4], b[o + 5]))
    }
}

/// Linearly blend two colours, `t` in 0..256 (0 = a, 256 = b). Used to cross-fade
/// environment settings (e.g. the title's night -> day) without floats.
#[inline]
pub fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: i32) -> (u8, u8, u8) {
    let t = t.clamp(0, 256);
    let mix = |x: u8, y: u8| ((x as i32 * (256 - t) + y as i32 * t) >> 8) as u8;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// Blend two whole settings (ambient + the two light colours + fog colour;
/// directions / near / far take `a`'s). The light colours are crossfaded too so
/// the title's night->dusk lighting (the dominant directional sun, e.g. dusk's
/// orange `(250,135,50)`) ramps with the ambient instead of being frozen at the
/// start setting.
#[inline]
pub fn lerp_setting(a: &EnvSetting, b: &EnvSetting, t: i32) -> EnvSetting {
    let tt = t.clamp(0, 256);
    // Lerp the directional dirs too. The title opens with dir (0,0,0) (no sun) and
    // the gallop turns on (90,8,88)/(-39,70,-98); with the old `..*a` the dirs
    // stuck at zero and the gallop sun never faded in.
    let ld = |x: (i8, i8, i8), y: (i8, i8, i8)| {
        let c = |p: i8, q: i8| ((p as i32 * (256 - tt) + q as i32 * tt) >> 8) as i8;
        (c(x.0, y.0), c(x.1, y.1), c(x.2, y.2))
    };
    EnvSetting {
        ambient: lerp_rgb(a.ambient, b.ambient, t),
        light1_dir: ld(a.light1_dir, b.light1_dir),
        light1_color: lerp_rgb(a.light1_color, b.light1_color, t),
        light2_dir: ld(a.light2_dir, b.light2_dir),
        light2_color: lerp_rgb(a.light2_color, b.light2_color, t),
        fog_color: lerp_rgb(a.fog_color, b.fog_color, t),
        fog_near: ((a.fog_near as i32 * (256 - tt) + b.fog_near as i32 * tt) >> 8) as u16,
        z_far: ((a.z_far as i32 * (256 - tt) + b.z_far as i32 * tt) >> 8) as i16,
        blend_rate: b.blend_rate,
    }
}

/// OoT `CLOCK_TIME(hr, min)`: a day is 0x10000 units.
pub const fn clock_time(hr: u32, min: u32) -> u16 {
    (((hr * 60 + min) * 0x10000) / (24 * 60)) as u16
}

/// A cutscene layer's lighting: the layer header's own `EnvLightSettings` list (the title's spot00 layer 7,
/// `--title-env`; the Deku Tree ending's spot04 layers 4 to 6, `--scene-layer-env`), switched by the script's
/// `CS_CMD_LIGHT_SETTING`s (read by [`light_cues`]; the title's: setting 0 at frame 0, 1 at 201, 3 at 1505) and
/// blended exactly as `Environment_Update` (z_kankyo.c) does: on a switch
/// `lightBlend` restarts at 0 and grows by the TARGET setting's blend rate per
/// frame (252/255 for settings 1 -> 2 frames; 8/255 for setting 3 -> 32 frames),
/// LERPing every field (colours, dirs, fogNear, zFar) from the previous setting.
/// Verified against the N64's live `lightCtx` (RAM dumps at cs150/cs265/cs865).
pub(crate) type LightCues = [(u32, usize); 4];

/// A script's light settings in script order (the title's, the Deku Tree ending's; `CutsceneCmd_SetLightSetting`: `(start frame, setting)`, unused rows at
/// `u32::MAX`).
#[inline(always)]
pub(crate) fn light_cues(script: Option<&crate::cutscene::Commands>) -> LightCues {
    let mut cues = [(u32::MAX, 0usize); 4];
    for (n, cue) in cues.iter_mut().enumerate() {
        if let Some((frame, setting)) = script.and_then(|s| s.light_entry(n)) {
            *cue = (u32::from(frame), usize::from(setting));
        }
    }
    cues
}

/// A layer's environment setting for this cutscene frame under the script's light settings `cues`
/// ([`light_cues`]), from the first cue on. `None` without the env blob.
#[inline(never)]
#[optimize(size)]
pub(crate) fn cue_setting(env: Option<&Env>, frame: u32, cues: &LightCues) -> Option<EnvSetting> {
    let env = env?;
    let mut prev = cues[0].1;
    let mut cur = cues[0].1;
    let mut since = frame;
    for &(f, idx) in cues.iter() {
        if frame >= f {
            prev = cur;
            cur = idx;
            since = frame - f;
        }
    }
    let target = env.get(cur);
    if prev == cur {
        return Some(target);
    }
    // lightBlend after `since + 1` updates of `+= blendRate / 255` (the switch
    // frame itself already blends once), in 0..256.
    let t = ((since as i32 + 1) * target.blend_rate as i32 * 256 / 255).min(256);
    Some(lerp_setting(&env.get(prev), &target, t))
}

