//! The real OoT skydome (`OSKB`, extractor `--skybox`): the four `vr_fine`
//! configs (0 dawn, 1 day, 2 sunset, 3 night) as 4-bit face textures, drawn as
//! the same eye-centred cube OoT builds in `Skybox_CalculateFace128`
//! (z_vr_box.c): faces -z, +z, -x, +x, +y, each a grid of textured quads, the
//! side textures mirrored below the horizon (their T rows run 0,62,124,62,0),
//! and two configs cross-faded by `skyboxBlend` (`Environment_UpdateSkybox`).
//!
//! PS1 mapping: config `c` lives at u 64c..64c+63 of one 4-bit tpage (X 768,
//! Y 256 -- the actor band, unused by the title's actors), the
//! four 64x32 sides stacked at v 0/32/64/96 and the 64x64 top at v 128; its
//! 16-colour CLUT (one palette for the five faces, chosen jointly by the extractor) sits
//! on row `CLUT_Y0 + c` at X 768..783. The blend `A*(1-t) + B*t` is one
//! opaque pass of A modulated by `(1-t)` plus one additive pass of B modulated
//! by `t` (the GPU's `texel * colour / 128` is linear, so this is exact).
//!
//! No floats, no heap: 9x9 vertex grids per face are projected through the GTE
//! with the camera ROTATION only (the cube is centred on the eye), and quads
//! with a vertex behind the near plane or at the GTE clamp are skipped (they
//! are always outside the view anyway with this subdivision).


use psx_gpu::material::{BlendMode, TextureMaterial};
use psx_gpu::{self as gpu};
use psx_gte::math::{Mat3I16, Vec3I16, Vec3I32};
use psx_gte::scene;
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::vram_map::{self, ACT8};

/// Tpage (4-bit) the four configs share, and the CLUT rows below the faces.
const PAGE_X: u16 = 768;
const PAGE_Y: u16 = 256;
const CLUT_X: u16 = 768;
const CLUT_Y0: u16 = 448;
/// Slots 0..3 are the normal sky's four configs (`vr_fine0..3`, the boot upload); 4 and 5 hold the cutscene map's `vr_holy0` and
/// `vr_holy1` ([`upload`]) on the next 4-bit tpage (X 832): their stacks at u 0 and 64, their bottom faces at u 128 and 192.
const MAX_CFG: usize = 6;
const PAGE2_X: u16 = 832;
/// Face sizes (texels) after the extractor's 2x downsample.
const SIDE_W: usize = 64;
const SIDE_H: usize = 32;
const TOP: usize = 64;
const CFG_BYTES: usize = 32 + (4 * SIDE_W * SIDE_H + TOP * TOP) / 2;
/// Cube half-size in world units (OoT's is 64; the depth is irrelevant, the
/// sky is drawn first with no depth test, so pick a size the GTE likes).
const HALF: i32 = 1024;
/// Quads per face edge (OoT uses 4; 8 keeps every visible quad inside the
/// GTE's +-1024 screen clamp at the widest title fov and halves the affine warp).
const N: usize = 8;

#[derive(Clone, Copy)]
struct Cfg {
    opaque: TextureMaterial,
    add: TextureMaterial,
    valid: bool,
    /// The config's column in its tpage (u of its stacked faces), and whether it has a bottom face (at u `u0 + 128`).
    u0: u8,
    bottom: bool,
}

const EMPTY: Cfg = Cfg {
    opaque: TextureMaterial::new(0, 0),
    add: TextureMaterial::new(0, 0),
    valid: false,
    u0: 0,
    bottom: false,
};

static mut CFGS: [Cfg; MAX_CFG] = [EMPTY; MAX_CFG];

/// Upload every config's faces + CLUT. Call once after the title actors are
/// uploaded (the faces sit in the 8-bit band below them).
pub fn init(blob: &[u8]) {
    if blob.len() < 8 || &blob[0..6] != b"OSKB\x02\x00" {
        return;
    }
    let count = (psx_math::le::read_u16(blob, 6) as usize).min(4);
    for c in 0..count {
        let Some(rec) = blob.get(8 + c * CFG_BYTES..8 + (c + 1) * CFG_BYTES) else {
            break;
        };
        put_config(c, rec, false);
    }
}

/// Upload an `OSKB` version 3 blob (the creation story's skies, `oot-extract --story-sky`): its configs into the slots from its
/// first, with the bottom face when it has six. The actor band they share is uploaded again by the next scene load.
#[inline(never)]
#[optimize(size)]
pub fn upload(blob: &[u8]) {
    if blob.len() < 12 || &blob[0..6] != b"OSKB\x03\x00" {
        return;
    }
    let count = psx_math::le::read_u16(blob, 6) as usize;
    let (first, bottom) = (usize::from(blob[8]), blob[9] == 6);
    let size = CFG_BYTES + if bottom { TOP * TOP / 2 } else { 0 };
    for c in 0..count {
        let slot = first + c;
        let Some(rec) = blob.get(12 + c * size..12 + (c + 1) * size) else {
            break;
        };
        if slot < MAX_CFG {
            put_config(slot, rec, bottom);
        }
    }
}

/// One config into `slot`: CLUT row `CLUT_Y0 + slot`, the four sides and the top stacked in its column, the bottom face (slots 4
/// and 5 only) in the second tpage's right half.
#[optimize(size)]
fn put_config(slot: usize, rec: &[u8], bottom: bool) {
    let (page_x, col) = if slot < 4 { (PAGE_X, slot) } else { (PAGE2_X, slot - 4) };
    let tpage = TexturePage::new(page_x, PAGE_Y, TextureDepth::Bit4);
    let clut_y = CLUT_Y0 + slot as u16;
    vram_map::put(ACT8, VramRect::new(CLUT_X, clut_y, 16, 1), &rec[0..32]);
    // 4-bit texels: 4 per VRAM halfword, so a 64-texel face row is 16 px.
    let px = page_x + (col * SIDE_W / 4) as u16;
    let mut off = 32;
    for f in 0..4 {
        let rect = VramRect::new(px, PAGE_Y + (f * SIDE_H) as u16, (SIDE_W / 4) as u16, SIDE_H as u16);
        vram_map::put(ACT8, rect, &rec[off..off + SIDE_W * SIDE_H / 2]);
        off += SIDE_W * SIDE_H / 2;
    }
    let rect = VramRect::new(px, PAGE_Y + (4 * SIDE_H) as u16, (TOP / 4) as u16, TOP as u16);
    vram_map::put(ACT8, rect, &rec[off..off + TOP * TOP / 2]);
    off += TOP * TOP / 2;
    let bottom = bottom && slot >= 4;
    if bottom {
        let rect = VramRect::new(px + (2 * SIDE_W / 4) as u16, PAGE_Y, (TOP / 4) as u16, TOP as u16);
        vram_map::put(ACT8, rect, &rec[off..off + TOP * TOP / 2]);
    }
    let clut = Clut::new(CLUT_X, clut_y);
    let mat = TextureMaterial::new(clut.uv_word(), tpage.uv_word(0));
    unsafe {
        CFGS[slot] = Cfg {
            opaque: mat.with_blend_mode(BlendMode::Opaque),
            add: mat.with_blend_mode(BlendMode::Add),
            valid: true,
            u0: (col * SIDE_W) as u8,
            bottom,
        };
    }
}

/// `true` once at least the first config uploaded.
pub fn ready() -> bool {
    unsafe { CFGS[0].valid }
}

/// One face's 9x9 projected grid: screen x/y, and whether the vertex is usable.
struct Grid {
    sx: [[i16; N + 1]; N + 1],
    sy: [[i16; N + 1]; N + 1],
    ok: [[bool; N + 1]; N + 1],
}

/// Face `f` vertex `(i, j)` in OoT world space (`sSkybox128FaceParams`):
/// 0 -z, 1 +z, 2 -x, 3 +x, 4 +y, 5 -y. `i` runs along the face's outer axis (y for
/// sides, z for the top), `j` along the inner one.
#[inline]
fn face_vertex(f: usize, i: usize, j: usize) -> Vec3I16 {
    let step = 2 * HALF / N as i32;
    let a = (-HALF + step * j as i32) as i16; // inner, ascending
    let d = (HALF - step * j as i32) as i16; // inner, descending
    let y = (HALF - step * i as i32) as i16; // outer for sides: +HALF down to -HALF
    match f {
        0 => Vec3I16::new(a, y, -HALF as i16),
        1 => Vec3I16::new(d, y, HALF as i16),
        2 => Vec3I16::new(-HALF as i16, y, d),
        3 => Vec3I16::new(HALF as i16, y, a),
        4 => Vec3I16::new(a, HALF as i16, y), // top: z from +HALF down to -HALF
        _ => Vec3I16::new(a, -HALF as i16, -y), // bottom (`{ -64, -64, -64, 32, 32 }`): z from -HALF up to +HALF
    }
}

#[inline(always)]
fn project_face(f: usize, g: &mut Grid) {
    for i in 0..N + 1 {
        for j in 0..N + 1 {
            let p = scene::project_vertex(face_vertex(f, i, j));
            g.sx[i][j] = p.sx;
            g.sy[i][j] = p.sy;
            // Behind the near plane (sz saturates to 0) or at the GTE clamp.
            g.ok[i][j] = p.sz != 0 && p.sx.abs() < 1023 && p.sy.abs() < 1023;
        }
    }
}

/// Texel coordinates of vertex `(i, j)` on face `f`, inside the 64-wide face.
/// OoT samples S 0..124 of 128 (5 columns 31 apart after `gSPTexture` 0.5), the
/// side T rows mirror around the horizon (0,31,62,31,0 -> here 0..31..0) and the
/// top's T runs 0..124 -- all halved for the 2x-downsampled faces.
#[inline]
fn face_uv(f: usize, i: usize, j: usize) -> (u8, u8) {
    let u = (62 * j / N) as u8;
    let v = if f >= 4 {
        (62 * i / N) as u8
    } else {
        let k = if i <= N / 2 { i } else { N - i };
        (31 * k * 2 / N) as u8
    };
    (u, v)
}

#[optimize(size)]
fn draw_config(c: usize, tint: (u8, u8, u8), additive: bool, grids: &[Grid]) {
    let cfg = unsafe { CFGS[c] };
    if !cfg.valid {
        return;
    }
    let mat = if additive { cfg.add } else { cfg.opaque };
    for (f, g) in grids.iter().enumerate().take(if cfg.bottom { 6 } else { 5 }) {
        let (u0, v0) = match f {
            5 => (cfg.u0 + 2 * SIDE_W as u8, 0),
            4 => (cfg.u0, (4 * SIDE_H) as u8),
            _ => (cfg.u0, (f * SIDE_H) as u8),
        };
        for i in 0..N {
            for j in 0..N {
                if !(g.ok[i][j] && g.ok[i][j + 1] && g.ok[i + 1][j] && g.ok[i + 1][j + 1]) {
                    continue;
                }
                let verts = [
                    (g.sx[i][j], g.sy[i][j]),
                    (g.sx[i][j + 1], g.sy[i][j + 1]),
                    (g.sx[i + 1][j], g.sy[i + 1][j]),
                    (g.sx[i + 1][j + 1], g.sy[i + 1][j + 1]),
                ];
                // Whole quad off-screen: skip (cheap AABB test).
                let minx = verts.iter().map(|v| v.0).min().unwrap_or(0);
                let maxx = verts.iter().map(|v| v.0).max().unwrap_or(0);
                let miny = verts.iter().map(|v| v.1).min().unwrap_or(0);
                let maxy = verts.iter().map(|v| v.1).max().unwrap_or(0);
                if maxx < 0 || minx > 319 || maxy < 0 || miny > 239 {
                    continue;
                }
                let uv = |ii: usize, jj: usize| {
                    let (u, v) = face_uv(f, ii, jj);
                    (u0 + u, v0 + v)
                };
                let uvs = [uv(i, j), uv(i, j + 1), uv(i + 1, j), uv(i + 1, j + 1)];
                gpu::draw_quad_textured_gouraud_material(verts, uvs, [tint; 4], mat);
            }
        }
    }
}

/// Draw the sky for the loaded view rotation `r` (translation ignored: the cube
/// is eye-centred): config `a` blended toward config `b` by `blend` (0..255,
/// OoT's `skyboxBlend`). Draw first in the frame, before any geometry.
/// Only the front end draws it (the title and the file select): inlined into their title-bank code, nothing resident.
#[inline(always)]
pub fn draw(r: &Mat3I16, a: usize, b: usize, blend: u8) {
    draw_faces::<5>(r, a, b, blend);
}

/// [`draw`] with `F` faces projected: 6 for a config with a bottom face (the cutscene map's, `Skybox_Draw` with
/// `SKYBOX_CUTSCENE_MAP`).
#[inline(always)]
pub fn draw_faces<const F: usize>(r: &Mat3I16, a: usize, b: usize, blend: u8) {
    // Each config is checked where it is drawn (`draw_config`): the creation story's skies (`upload`) fill slots 1, 4 and 5 whether
    // or not the title's `init` filled slot 0 (a build that skips the front end never runs it).
    scene::load_rotation(r);
    scene::load_translation(Vec3I32::new(0, 0, 0));
    let mut grids: [Grid; F] = core::array::from_fn(|_| Grid {
        sx: [[0; N + 1]; N + 1],
        sy: [[0; N + 1]; N + 1],
        ok: [[false; N + 1]; N + 1],
    });
    for (f, g) in grids.iter_mut().enumerate() {
        project_face(f, g);
    }
    let a = a.min(MAX_CFG - 1);
    let b = b.min(MAX_CFG - 1);
    if blend == 0 || a == b {
        draw_config(a, (128, 128, 128), false, &grids);
        return;
    }
    let tb = (128 * blend as i32 / 255) as u8;
    let ta = 128 - tb;
    draw_config(a, (ta, ta, ta), false, &grids);
    draw_config(b, (tb, tb, tb), true, &grids);
}
