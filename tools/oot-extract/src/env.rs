//! Scene **environment light-settings** extractor (`OENV` blob).
//!
//! Walks the scene header bound to segment 2 for `SCENE_CMD_ID_LIGHT_SETTINGS_LIST`
//! (`0x0F`), reads the `EnvLightSettings` array (`include/environment.h`, 0x16 B
//! each), and emits a PS1-native little-endian blob the runtime reads to light
//! and fog the room exactly as OoT does (ambient + 2 directional lights + fog
//! colour / near / far). These are the values OoT's `Environment_*` feeds the
//! RSP per frame; reproducing them is what makes a room read as the real place
//! instead of flat dark geometry.
//!
//! N64 `EnvLightSettings` (big-endian, 0x16 B):
//! ```text
//!   0x00 u8[3] ambientColor
//!   0x03 s8[3] light1Dir      (diffuse 1 direction, signed)
//!   0x06 u8[3] light1Color
//!   0x09 s8[3] light2Dir
//!   0x0C u8[3] light2Color
//!   0x0F u8[3] fogColor
//!   0x12 s16   blendRateAndFogNear  (fogNear = & 0x3FF)
//!   0x14 s16   zFar          (== fogFar)
//! ```
//!
//! `OENV` output (little-endian):
//! ```text
//!   0x00 u8[4] magic "OENV"
//!   0x04 u16   version (1)
//!   0x06 u16   count
//!   per setting (24 B):
//!     0x00 u8[3] ambient        0x03 u8 blend_rate (was pad)
//!     0x04 s8[3] light1_dir     0x07 u8 pad
//!     0x08 u8[3] light1_color   0x0B u8 pad
//!     0x0C s8[3] light2_dir     0x0F u8 pad
//!     0x10 u8[3] light2_color   0x13 u8 pad
//!     0x14 u8[3] fog_color      0x17 u8 pad
//!     ... fog_near u16, z_far i16 packed into the pad? no -- appended:
//!   (fog packed after the colour block, see writer)
//!   optional trailer (8 B) after the last setting, read by game/src/env.rs:
//!     0x00 u8[4] magic "SKYB"   0x04 u8 skybox_id (scene cmd 0x11)   0x05 u8 envLightMode (the same command's byte 6:
//!     0 LIGHT_MODE_TIME, the clock picks the setting; 1 LIGHT_MODE_SETTINGS, setting 0 until something switches it)   0x06 u8[2] pad
//! ```
//! A reader that does not know the trailer stops at `count` records and ignores it.

use crate::n64::{be_s16, be_u32};
use crate::rom::{Rom, Segments};

const CMD_END: u8 = 0x14;
const CMD_LIGHT_SETTINGS: u8 = 0x0F;
/// `SCENE_CMD_ID_SKYBOX_SETTINGS`: byte 4 skyboxId, byte 5 skyboxConfig, byte 6 envLightMode.
const CMD_SKYBOX_SETTINGS: u8 = 0x11;
const CMD_ALTERNATE_HEADER_LIST: u8 = 0x18;
const ENV_LIGHT_SETTINGS_SIZE: usize = 0x16;

/// One parsed environment light setting.
#[derive(Clone, Copy)]
pub struct EnvLight {
    pub ambient: [u8; 3],
    pub light1_dir: [i8; 3],
    pub light1_color: [u8; 3],
    pub light2_dir: [i8; 3],
    pub light2_color: [u8; 3],
    pub fog_color: [u8; 3],
    pub fog_near: u16,
    pub z_far: i16,
    /// `ENV_LIGHT_SETTINGS_BLEND_RATE_U8`: per-frame `lightBlend` step in 1/255
    /// units when this setting becomes the target of a light-setting switch
    /// (`Environment_Update`, z_kankyo.c; 0 is bumped to 1 there).
    pub blend_rate: u8,
}

/// Read the scene's `EnvLightSettings` list (segment 2). Returns `None` if the
/// scene has no light-settings command or the pointer is malformed.
pub fn read_lights(segs: &Segments) -> Option<Vec<EnvLight>> {
    let (scene, scene_off) = segs.resolve(0x0200_0000)?;
    if scene_off != 0 {
        return None;
    }
    read_lights_at(scene, 0)
}

/// The skyboxId and envLightMode of the scene header starting at `header_off` (0 = the base header). Each scene layer has its own
/// header, so a cutscene layer can light its scene differently from play (Kokiri Forest's ending layers 4 to 6 are LIGHT_MODE_SETTINGS).
fn read_skybox_id_at(scene: &[u8], header_off: usize) -> Option<(u8, u8)> {
    let mut off = header_off;
    while off + 8 <= scene.len() {
        match scene[off] {
            CMD_END => break,
            CMD_SKYBOX_SETTINGS => return Some((scene[off + 4], scene[off + 6])),
            _ => {}
        }
        off += 8;
    }
    None
}

/// The fog colour of the light setting the scene shows by default: setting 1 (day) for a scene whose
/// lights follow the clock (`LIGHT_MODE_TIME` with the four time-of-day settings), else setting 0. It is
/// the colour a translucent surface of the room most often stands against (the haze the far geometry
/// fades into), the reference the soft-alpha bake blends toward. `None` without a light-settings list.
pub fn default_fog_color(segs: &Segments) -> Option<[u8; 3]> {
    let (scene, scene_off) = segs.resolve(0x0200_0000)?;
    if scene_off != 0 {
        return None;
    }
    let lights = read_lights_at(scene, 0)?;
    let mut light_mode = 0;
    let mut off = 0;
    while off + 8 <= scene.len() && scene[off] != CMD_END {
        if scene[off] == CMD_SKYBOX_SETTINGS {
            light_mode = scene[off + 6];
        }
        off += 8;
    }
    let index = if light_mode == 0 && lights.len() >= 4 { 1 } else { 0 };
    Some(lights[index].fog_color)
}

/// Read the `EnvLightSettings` list of the scene header starting at `header_off`
/// (0 = the base header; an alternate header for a cutscene layer).
fn read_lights_at(scene: &[u8], header_off: usize) -> Option<Vec<EnvLight>> {
    let mut ptr = None;
    let mut count = 0usize;
    let mut off = header_off;
    while off + 8 <= scene.len() {
        match scene[off] {
            CMD_END => break,
            CMD_LIGHT_SETTINGS => {
                count = scene[off + 1] as usize;
                ptr = Some(be_u32(scene, off + 4));
            }
            _ => {}
        }
        off += 8;
    }
    let ptr = ptr?;
    let seg = (ptr >> 24) & 0xFF;
    let base = (ptr & 0x00FF_FFFF) as usize;
    if seg != 2 {
        return None;
    }

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = base + i * ENV_LIGHT_SETTINGS_SIZE;
        if o + ENV_LIGHT_SETTINGS_SIZE > scene.len() {
            break;
        }
        let u3 = |b: usize| [scene[o + b], scene[o + b + 1], scene[o + b + 2]];
        let i3 = |b: usize| {
            [
                scene[o + b] as i8,
                scene[o + b + 1] as i8,
                scene[o + b + 2] as i8,
            ]
        };
        let blend_fog = be_s16(scene, o + 0x12) as u16;
        out.push(EnvLight {
            ambient: u3(0x00),
            light1_dir: i3(0x03),
            light1_color: u3(0x06),
            light2_dir: i3(0x09),
            light2_color: u3(0x0C),
            fog_color: u3(0x0F),
            fog_near: blend_fog & 0x03FF,
            z_far: be_s16(scene, o + 0x14),
            blend_rate: ((blend_fog >> 10) as u32 * 4).min(255) as u8,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Extract the light settings of a scene's cutscene-layer header (`layer` >= 1:
/// `altHeaders[layer - 1]`, `Scene_CommandAlternateHeaderList`). The title
/// attract runs spot00 on layer 7 (`cutsceneIndex` 0xFFF3 -> 4 + 3), whose own
/// 4-entry list the cutscene's `CS_CMD_LIGHT_SETTING`s index -- NOT the base
/// header's time-of-day list.
pub fn extract_layer_env(rom: &Rom, scene_name: &str, layer: usize) -> Option<Vec<u8>> {
    let scene = rom.file_by_name(scene_name).ok()?;
    let mut alt = None;
    let mut off = 0usize;
    while off + 8 <= scene.len() {
        match scene[off] {
            CMD_END => break,
            CMD_ALTERNATE_HEADER_LIST => alt = Some((be_u32(&scene, off + 4) & 0x00FF_FFFF) as usize),
            _ => {}
        }
        off += 8;
    }
    let entry = alt? + (layer.checked_sub(1)?) * 4;
    if entry + 4 > scene.len() {
        return None;
    }
    let hdr = be_u32(&scene, entry);
    if hdr == 0 {
        return None;
    }
    let lights = read_lights_at(&scene, (hdr & 0x00FF_FFFF) as usize)?;
    eprintln!("env: {scene_name} layer {layer}: {} light setting(s):", lights.len());
    print_lights(&lights);
    Some(write_oenv(&lights, read_skybox_id_at(&scene, (hdr & 0x00FF_FFFF) as usize)))
}

fn print_lights(lights: &[EnvLight]) {
    for (i, l) in lights.iter().enumerate() {
        eprintln!(
            "  [{i}] amb{:?} l1{:?}/{:?} l2{:?}/{:?} fog{:?} near={} zfar={} blend={}",
            l.ambient,
            l.light1_color,
            l.light1_dir,
            l.light2_color,
            l.light2_dir,
            l.fog_color,
            l.fog_near,
            l.z_far,
            l.blend_rate
        );
    }
}

/// Extract the scene's environment light settings into an `OENV` blob, and print
/// the parsed values to stderr (so they can be eyeballed against the N64).
pub fn extract_env(segs: &Segments, first: Option<usize>) -> Option<Vec<u8>> {
    let mut lights = read_lights(segs)?;
    // A scene that holds one light setting for its whole run (a LIGHT_MODE_SETTINGS dungeon
    // at its starting setting) ships only that prefix.
    if let Some(count) = first {
        lights.truncate(count.max(1));
    }
    let skybox = segs.resolve(0x0200_0000).and_then(|(scene, _)| read_skybox_id_at(scene, 0));
    eprintln!("env: {} light setting(s), skybox id {:?}:", lights.len(), skybox);
    for (i, l) in lights.iter().enumerate() {
        eprintln!(
            "  [{i}] amb{:?} l1{:?}/{:?} l2{:?}/{:?} fog{:?} near={} zfar={}",
            l.ambient,
            l.light1_color,
            l.light1_dir,
            l.light2_color,
            l.light2_dir,
            l.fog_color,
            l.fog_near,
            l.z_far
        );
    }
    Some(write_oenv(&lights, skybox))
}

/// Serialize light settings into an `OENV` v1 blob (24 B header-light record).
fn write_oenv(lights: &[EnvLight], skybox: Option<(u8, u8)>) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + lights.len() * 24);
    out.extend_from_slice(b"OENV");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(lights.len() as u16).to_le_bytes());
    for l in lights {
        out.extend_from_slice(&l.ambient);
        out.push(l.blend_rate); // pad byte 0x03 carries the blend rate
        out.extend_from_slice(&[
            l.light1_dir[0] as u8,
            l.light1_dir[1] as u8,
            l.light1_dir[2] as u8,
        ]);
        out.push(0);
        out.extend_from_slice(&l.light1_color);
        out.push(0);
        out.extend_from_slice(&[
            l.light2_dir[0] as u8,
            l.light2_dir[1] as u8,
            l.light2_dir[2] as u8,
        ]);
        out.push(0);
        out.extend_from_slice(&l.light2_color);
        out.push(0);
        out.extend_from_slice(&l.fog_color);
        out.push(0);
        out.extend_from_slice(&l.fog_near.to_le_bytes());
        out.extend_from_slice(&l.z_far.to_le_bytes());
    }
    if let Some((id, light_mode)) = skybox {
        out.extend_from_slice(b"SKYB");
        out.extend_from_slice(&[id, light_mode, 0, 0]);
    }
    out
}
