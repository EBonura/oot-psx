//! Skybox colour sampler -> `OSKY` blob.
//!
//! OoT's "normal sky" is a textured skydome with four time-of-day configs
//! (sunrise `vr_fine0`, day `vr_fine1`, sunset `vr_fine2`, night `vr_fine3`),
//! each five CI8 textures + an RGBA16 TLUT. Rendering the full dome on the PS1
//! is overkill for a backdrop, so we sample the real **zenith** and **horizon**
//! colours from each config's textures and emit them; the runtime draws a
//! faithful gouraud sky gradient (cheap, no VRAM) and crossfades configs by
//! time of day. The colours are the actual asset's, so the sky reads as OoT's.
//!
//! Skydome texture layout (per config file): tex1..4 are 128x64 horizon-band
//! tiles at 0x0/0x2000/0x4000/0x6000; tex5 is the 128x128 zenith cap at 0x8000.

use crate::rom::Rom;

/// A scene's VR box, cooked: what its background's chunk carries, and the pixels, a file of their own.
pub struct Panorama {
    /// `OSHP` version 5: the 8-byte header (`faces` at 6), every face's palettes (512 B each), every face's quad map (256 B each).
    pub head: Vec<u8>,
    /// The faces' 4-bit pixels, 32,768 B each: a 2048-byte sector is 16 rows of a face, so a disc read can put each straight in VRAM.
    pub pixels: Vec<u8>,
}

fn cook_panorama(name: &str, faces: usize, pixels: &[u8], palettes: &[u8]) -> Result<Panorama, String> {
    if pixels.len() < faces * 65536 || palettes.len() < faces * 512 {
        return Err(format!("truncated native VR box {name}"));
    }
    let mut out = Panorama { head: vec![b'O', b'S', b'H', b'P', 5, 0, faces as u8, 0], pixels: Vec::new() };
    let mut maps = Vec::new();
    for face in 0..faces {
        let cooked = crate::panorama::cook_face(name, face, &palettes[face * 512..(face + 1) * 512], &pixels[face * 65536..(face + 1) * 65536])?;
        out.head.extend_from_slice(&cooked[..512]);
        maps.extend_from_slice(&cooked[512..512 + 256]);
        out.pixels.extend_from_slice(&cooked[512 + 256..]);
    }
    out.head.extend(maps);
    Ok(out)
}

/// The VR box of a house, by the skybox id of its scene header (`Skybox_Setup`): SKYBOX_HOUSE_LINK, _KNOW_IT_ALL_BROTHERS, _OF_TWINS,
/// _MIDO and _SARIA.
const HOUSE_BOXES: [(u8, &str); 5] = [(7, "LHVR"), (12, "KHVR"), (14, "K3VR"), (32, "K4VR"), (33, "K5VR")];

/// The VR box of a scene that draws one around the eye in place of its JPEG: a house's pivot view (`SCENE_CAM_TYPE_FIXED_TOGGLE_VIEWPOINT`)
/// and the Kokiri Shop's shelf (`SCENE_CAM_TYPE_FIXED_SHOP_VIEWPOINT`). Two to four 256x256 CI8 faces (z -126, x +126, z +126, x -126), each
/// with its own 256-entry palette. None for a scene without such a camera.
pub fn extract_panorama(rom: &Rom, scene: &[u8]) -> Result<Option<Panorama>, String> {
    let command = |id: u8| scene.chunks_exact(8).take_while(|c| c[0] != 0x14).find(|c| c[0] == id);
    // SCENE_CMD_MISC_SETTINGS (sceneCamType), SCENE_CMD_SKYBOX_SETTINGS (skyboxId).
    let name = match command(0x19).map(|c| c[1]) {
        Some(0x10) => "KSVR",
        Some(0x20) => {
            let id = command(0x11).map_or(0, |c| c[4]);
            HOUSE_BOXES.iter().find(|(skybox, _)| *skybox == id).ok_or_else(|| format!("no VR box known for skybox {id}"))?.1
        }
        _ => return Ok(None),
    };
    let pixels = rom.file_by_name(&format!("vr_{name}_static"))?;
    let palettes = rom.file_by_name(&format!("vr_{name}_pal_static"))?;
    let faces = pixels.len() / 65536;
    if !(2..=4).contains(&faces) {
        return Err(format!("vr_{name} has {faces} faces"));
    }
    cook_panorama(name, faces, &pixels, &palettes).map(Some)
}

/// Config DMA files in time order: sunrise, day, sunset, night.
const CONFIGS: [(&str, &str); 4] = [
    ("vr_fine0_static", "vr_fine0_pal_static"),
    ("vr_fine1_static", "vr_fine1_pal_static"),
    ("vr_fine2_static", "vr_fine2_pal_static"),
    ("vr_fine3_static", "vr_fine3_pal_static"),
];

#[inline]
fn rgba16_to_rgb(c: u16) -> (u8, u8, u8) {
    let r = ((c >> 11) & 0x1F) as u32;
    let g = ((c >> 6) & 0x1F) as u32;
    let b = ((c >> 1) & 0x1F) as u32;
    (
        (r * 255 / 31) as u8,
        (g * 255 / 31) as u8,
        (b * 255 / 31) as u8,
    )
}

/// Average RGB of texture row `y` (width 128), CI8 indexed through `pal`.
fn row_avg(tex: &[u8], off: usize, w: usize, y: usize, pal: &[(u8, u8, u8)]) -> (u8, u8, u8) {
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for x in 0..w {
        let p = off + y * w + x;
        if p >= tex.len() {
            break;
        }
        let c = pal[(tex[p] as usize) % pal.len().max(1)];
        r += c.0 as u32;
        g += c.1 as u32;
        b += c.2 as u32;
    }
    let n = w as u32;
    ((r / n) as u8, (g / n) as u8, (b / n) as u8)
}

/// Extract per-config (zenith, horizon) sky colours into an `OSKY` blob, and
/// print them for inspection.
pub fn extract_sky(rom: &Rom) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"OSKY");
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&(CONFIGS.len() as u16).to_le_bytes());

    eprintln!("sky: config (zenith / horizon):");
    let names = ["sunrise", "day", "sunset", "night"];
    for (ci, (tex_name, pal_name)) in CONFIGS.iter().enumerate() {
        let tex = rom.file_by_name(tex_name).ok()?;
        let tlut = rom.file_by_name(pal_name).ok()?;
        // 128-entry RGBA16 TLUT (big-endian).
        let pal: Vec<(u8, u8, u8)> = (0..128)
            .map(|i| {
                let o = i * 2;
                let c = if o + 1 < tlut.len() {
                    ((tlut[o] as u16) << 8) | tlut[o + 1] as u16
                } else {
                    0
                };
                rgba16_to_rgb(c)
            })
            .collect();
        // Zenith = centre of the 128x128 cap (tex5 @ 0x8000); horizon = bottom of
        // the first 128x64 band (tex1 @ 0x0).
        let zenith = row_avg(&tex, 0x8000, 128, 64, &pal);
        let horizon = row_avg(&tex, 0x0, 128, 63, &pal);
        eprintln!(
            "  {:7} zenith={:?} horizon={:?}",
            names[ci], zenith, horizon
        );
        out.extend_from_slice(&[
            zenith.0, zenith.1, zenith.2, horizon.0, horizon.1, horizon.2,
        ]);
    }
    Some(out)
}

// ── Textured skybox (`OSKB`) ────────────────────────────────────────────────
//
// The real thing: OoT's normal sky is a cube around the eye (z_vr_box.c
// `Skybox_CalculateFace128`, faces -z, +z, -x, +x, +y) textured with the config's
// five CI8 faces (four 128x64 sides at 0x0/0x2000/0x4000/0x6000, the 128x128 top
// at 0x8000) through one 128-entry RGBA16 palette, and two configs are blended
// by `skyboxBlend` as the time of day crosses a `gTimeBasedSkyboxConfigs` row.
// For the PS1 each face is box-filtered 2x (sides 64x32, top 64x64), every pixel
// snapped back to the config's OWN palette (no new colours, no re-quantization
// banding), and emitted 8-bit with a 256-entry PS1 CLUT (the 128 palette entries
// then 128 unused). 12800 B per config.
//
// ```text
//   "OSKB" u16 version=2 u16 count
//   per config: u16[16] CLUT (BGR555, STP set), one 16-colour palette for all five faces
//               4-bit pixels, 64 texels (32 bytes) a row, low nibble first:
//               64x32 face 0 (-z), face 1 (+z), face 2 (-x), face 3 (+x), then 64x64 face 4 (+y)
// ```

/// Per-config face sizes after the 2x downsample.
pub const SKB_SIDE_W: usize = 64;
pub const SKB_SIDE_H: usize = 32;
pub const SKB_TOP: usize = 64;

fn rgba16_to_bgr555(c: u16) -> u16 {
    let r = (c >> 11) & 0x1F;
    let g = (c >> 6) & 0x1F;
    let b = (c >> 1) & 0x1F;
    // STP set on every entry: PS1 semi-transparency is per texel (a CLUT entry
    // without STP draws opaque even on an additive polygon), and the skybox
    // cross-fade needs the second config drawn additively. Opaque polygons
    // ignore the bit, and it also keeps pure black from reading as transparent.
    0x8000 | r | (g << 5) | (b << 10)
}

/// Downsample one CI8 face 2x and snap to the palette (nearest RGB).
fn cook_face(
    tex: &[u8],
    off: usize,
    w: usize,
    h: usize,
    pal: &[(u8, u8, u8)],
    lo: usize,
) -> Vec<u8> {
    let (ow, oh) = (w / 2, h / 2);
    // OoT only ever samples 125 columns (and 63 rows of a side / 125 of the top)
    // of each face -- the rest is unused filler that must not leak into the
    // face's last texel column/row (it drew as a dark seam at every cube edge).
    let (max_x, max_y) = (w - 4, if h == w { h - 4 } else { h - 2 });
    let mut out = vec![0u8; ow * oh];
    for y in 0..oh {
        for x in 0..ow {
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for dy in 0..2 {
                for dx in 0..2 {
                    let p = off + (y * 2 + dy).min(max_y) * w + (x * 2 + dx).min(max_x);
                    let i = if p < tex.len() { tex[p] as usize } else { 0 };
                    let c = pal[i % pal.len().max(1)]; // 128..255 -> 0..127
                    r += c.0 as u32;
                    g += c.1 as u32;
                    b += c.2 as u32;
                }
            }
            let (r, g, b) = ((r / 4) as i32, (g / 4) as i32, (b / 4) as i32);
            let mut best = 0usize;
            let mut best_d = i32::MAX;
            for (i, c) in pal.iter().enumerate() {
                let d = (c.0 as i32 - r).pow(2) + (c.1 as i32 - g).pow(2) + (c.2 as i32 - b).pow(2);
                if d < best_d {
                    best_d = d;
                    best = i;
                }
            }
            // Index within the CLUT: this config's palette half (`lo` = 0 or 128).
            out[y * ow + x] = (lo + best) as u8;
        }
    }
    out
}

/// Extract the four normal-sky configs into an `OSKB` blob.
pub fn extract_skybox(rom: &Rom) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"OSKB");
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&(CONFIGS.len() as u16).to_le_bytes());
    for (ci, (tex_name, pal_name)) in CONFIGS.iter().enumerate() {
        out.extend(cook_config(rom, ci, tex_name, pal_name, false)?);
    }
    Some(out)
}

/// The skybox files the ending's creation story draws, as an `OSKB` version 3 blob (`game/src/skybox.rs` upload): `(first slot,
/// files, bottom face)`. Death Mountain Trail's layer 4 is `SKYBOX_NORMAL_SKY` at 10:00, the day sky alone (`vr_fine1`, slot 1);
/// the cutscene map's layers 4 and 6 are `SKYBOX_CUTSCENE_MAP` (z_vr_box.c Skybox_Setup: `vr_holy0` and `vr_holy1`, six faces with
/// the bottom one, `Skybox_Calculate128(skyboxCtx, 6)`), slots 4 and 5.
pub fn extract_story_sky(rom: &Rom, which: &str) -> Option<Vec<u8>> {
    let (first, files, bottom): (u8, &[(&str, &str)], bool) = match which {
        "day" => (1, &CONFIGS[1..2], false),
        // The cutscene map's layer 5 (Ganondorf's vision): SKYBOX_NORMAL_SKY with skyboxConfig 1, whose 8:00 to 16:00 row is
        // gNormalSkyFiles[5] alone (z_kankyo.c gTimeBasedSkyboxConfigs[1]).
        "cloud" => (1, &[("vr_cloud1_static", "vr_cloud1_pal_static")], false),
        "holy" => (4, &[("vr_holy0_static", "vr_holy0_pal_static"), ("vr_holy1_static", "vr_holy1_pal_static")], true),
        _ => return None,
    };
    // Version 3: count, then the first slot and the face count (5, or 6 with the bottom after the top).
    let mut out: Vec<u8> = b"OSKB\x03\x00".to_vec();
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.push(first);
    out.push(if bottom { 6 } else { 5 });
    out.extend_from_slice(&[0, 0]);
    for (ci, (tex_name, pal_name)) in files.iter().enumerate() {
        out.extend(cook_config(rom, ci, tex_name, pal_name, bottom)?);
    }
    Some(out)
}

/// One config: its 16-colour CLUT, then the four sides and the top (and the bottom, `Gfx 0xC000`) as 4-bit texels, 64 a row.
fn cook_config(rom: &Rom, ci: usize, tex_name: &str, pal_name: &str, bottom: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let tex = rom.file_by_name(tex_name).ok()?;
        let tlut = rom.file_by_name(pal_name).ok()?;
        let raw: Vec<u16> = (0..128)
            .map(|i| {
                let o = i * 2;
                if o + 1 < tlut.len() {
                    ((tlut[o] as u16) << 8) | tlut[o + 1] as u16
                } else {
                    0
                }
            })
            .collect();
        let pal: Vec<(u8, u8, u8)> = raw.iter().map(|&c| rgba16_to_rgb(c)).collect();
        // The CI8 data of vr_fine0/2 indexes 128..255 (their palette is loaded into
        // the upper TLUT half on the N64, fine1/3 into the lower). Every config is
        // remapped to 0..127 here so the runtime only needs a 128-entry CLUT
        // (128 VRAM px, which fits beside the faces in the 8-bit band).
        let lo = 0usize;
        let mut clut = [0u16; 128];
        for i in 0..128 {
            clut[i] = rgba16_to_bgr555(raw[i]);
        }
        // The four sides and the top share the config's palette, so they are collapsed together
        // (64 x 192 stacked) to ONE 16-colour palette, 4-bit pixels, 64 texels (16 halfwords) a row.
        let mut indices: Vec<u8> = Vec::with_capacity(64 * 256);
        for f in 0..4 {
            indices.extend(cook_face(&tex, f * 0x2000, 128, 64, &pal, lo));
        }
        indices.extend(cook_face(&tex, 0x8000, 128, 128, &pal, lo));
        if bottom {
            indices.extend(cook_face(&tex, 0xC000, 128, 128, &pal, lo));
        }
        let rows = indices.len() / 64;
        let colors: Vec<u16> = indices.iter().map(|&i| clut[usize::from(i)]).collect();
        let conv = crate::quant::collapse_colors(&colors, 64, rows, 0.0);
        let got: Vec<u16> = conv.indices.iter().map(|&i| conv.palette[usize::from(i)]).collect();
        crate::panorama::report("skybox", &format!("config {ci} ({tex_name})"), &colors, &got).ok()?;
        for e in 0..16 {
            out.extend_from_slice(&conv.palette.get(e).copied().unwrap_or(0x8000).to_le_bytes());
        }
        out.extend_from_slice(&crate::panorama::pack(&conv.indices));
        eprintln!("skybox: config {ci} ({tex_name}) cooked, palette half {lo}");
    }
    Some(out)
}
