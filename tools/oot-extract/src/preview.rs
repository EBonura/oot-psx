//! Host-side reference renderer for extracted models (`--skm-preview`,
//! `--prm-preview`).
//!
//! Software-rasterises an [`SkmBuild`] (a posed flex skeleton) or a list of
//! PRM chunks with floats, a z-buffer and perspective-correct texturing: the
//! ground truth for "what this model should look like given our extracted
//! data", independent of the PS1 renderer's fixed-point/GTE/ordering-table
//! limits. It writes a contact sheet of four views (front / left / back / top),
//! two rows each:
//!
//!   * row 0: textures as the N64 RDP decodes them ([`TruthTex`]) and the OoT
//!     lighting model, `shade = ambient + diffuse * max(0, n . L)` on the
//!     vertex normals rotated into world space by the limb pose;
//!   * row 1: the cooked PS1 textures (4/8-bit CLUT, after the palette crush)
//!     modulated by the per-vertex shade the SKM stores (the extractor's baked
//!     grey), i.e. exactly the inputs the PS1 draws, minus its precision.
//!
//! A difference between the rows is a texture-crush or a lighting-bake
//! problem; a defect present in BOTH rows is in the extracted geometry / UVs /
//! limb transforms. A defect visible only on the PS1 capture is a runtime bug.
//!
//! The camera convention is `game/src/camera.rs`'s exactly (so the PS1
//! `modeltest` scene frames each model the same way): view rotation
//! `Rx(pitch) * Ry(yaw)` with rows 0 and 1 negated (N64 right-handed Y-up ->
//! PS1 X-right/Y-down/Z-forward), forward = row 2, eye = target - forward *
//! dist, projection `sx = 160 + 180 * vx / vz`. Yaw/pitch are the SDK's
//! 256-per-revolution units. OoT actors face +Z at yaw 0, so the FRONT view is
//! camera yaw 128 (eye on +Z).

use std::path::Path;

use crate::model::{Chunk, Ps1Texture, TRI_FLAT_COLOR, TRI_LIT};
use crate::skm::{Limb, SkmBuild, TruthTex};
use crate::texture::{cooked_rgba, Rgba8};

/// Native PS1 frame the preview mimics.
const NATIVE_W: usize = 320;
const NATIVE_H: usize = 240;
/// Projection focal length (`scene::set_projection_plane(180)` in the game).
const H_PROJ: f32 = 180.0;
/// Pixel scale of each view over the native frame.
const SCALE: usize = 2;

/// Camera-distance multiplier over the model's largest posed extent. Shared
/// verbatim with the PS1 `modeltest` scene (`FIT_NUM / FIT_DEN` there): at
/// H=180 the visible half-height at distance d is d * 120/180, so a model of
/// height `size` fills ~53% of the frame.
pub const FIT_NUM: i32 = 5;
pub const FIT_DEN: i32 = 4;

/// The four canned views `(name, yaw, pitch)`, 256-per-revolution. Shared with
/// the PS1 `modeltest` view presets (SQUARE cycles them in this order).
pub const VIEWS: [(&str, u16, i16); 4] = [
    ("FRONT", 128, 0),
    ("LEFT", 64, 0),
    ("BACK", 0, 0),
    ("TOP", 128, -60),
];

/// One directional light + ambient, the N64 `Lights1` rig OoT gives the player.
#[derive(Clone, Copy, Debug)]
pub struct LightRig {
    /// Ambient colour (0..255 per channel).
    pub ambient: [f32; 3],
    /// Directional light colour (0..255).
    pub diffuse: [f32; 3],
    /// World-space direction TOWARD the light (normalised at use).
    pub dir: [f32; 3],
}

impl LightRig {
    /// Same rig the extractor bakes into the SKM shade (`skm::LIGHT_DIR`,
    /// `SHADE_AMBIENT`, `SHADE_DIFFUSE`), so row 0 and row 1 of the sheet agree
    /// in absolute brightness whenever the limb rotation is identity; the
    /// remaining difference is the bake's fixed (limb-local) light direction.
    pub const fn default_rig() -> Self {
        Self {
            ambient: [120.0, 120.0, 120.0],
            diffuse: [135.0, 135.0, 135.0],
            dir: [40.0, 96.0, 70.0],
        }
    }

    /// Parse `amb=r,g,b;col=r,g,b;dir=x,y,z` (any subset) over the default.
    pub fn parse(s: &str) -> Self {
        let mut rig = Self::default_rig();
        for item in s.split(';') {
            let Some((k, v)) = item.split_once('=') else {
                continue;
            };
            let vals: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if vals.len() != 3 {
                continue;
            }
            let arr = [vals[0], vals[1], vals[2]];
            match k.trim() {
                "amb" | "ambient" => rig.ambient = arr,
                "col" | "diffuse" => rig.diffuse = arr,
                "dir" => rig.dir = arr,
                _ => {}
            }
        }
        rig
    }
}

/// A model the previewer can draw: a limb tree (empty = one implicit root at
/// the origin) with one mesh chunk per limb, or -- for PRM models -- any number
/// of chunks all under the root.
pub struct PreviewModel<'a> {
    pub limbs: &'a [Limb],
    /// `(chunk, limb index, per-vertex normals)`. `normals` is `None` when the
    /// chunk's tris carry `TRI_LIT` in their flags and the colour bytes ARE the
    /// normal (PRM convention), or when the chunk is unlit.
    pub meshes: Vec<(&'a Chunk, usize, Option<&'a [Option<[i8; 3]>]>)>,
    pub textures: &'a [Ps1Texture],
    pub truth: &'a [TruthTex],
}

/// World pose: per-limb rotation (row-major 3x3) + translation, model units.
struct Pose {
    rot: Vec<[[f32; 3]; 3]>,
    pos: Vec<[f32; 3]>,
}

fn identity() -> [[f32; 3]; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
}

fn mat_mul(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut m = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    m
}

fn mat_vec(a: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        a[0][0] * v[0] + a[0][1] * v[1] + a[0][2] * v[2],
        a[1][0] * v[0] + a[1][1] * v[1] + a[1][2] * v[2],
        a[2][0] * v[0] + a[2][1] * v[1] + a[2][2] * v[2],
    ]
}

/// OoT s16 binary angle (65536 per revolution) -> radians.
fn bin_to_rad(a: i16) -> f32 {
    a as f32 * (std::f32::consts::TAU / 65536.0)
}

/// SDK 256-per-revolution angle -> radians.
fn u8ang_to_rad(a: i32) -> f32 {
    a as f32 * (std::f32::consts::TAU / 256.0)
}

fn rot_x(r: f32) -> [[f32; 3]; 3] {
    let (s, c) = r.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}
fn rot_y(r: f32) -> [[f32; 3]; 3] {
    let (s, c) = r.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}
fn rot_z(r: f32) -> [[f32; 3]; 3] {
    let (s, c) = r.sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// `Matrix_RotateZYX`: `Rz * Ry * Rx`, the same composition `skeleton.rs`
/// uses (`euler_zyx`).
fn euler_zyx(rx: i16, ry: i16, rz: i16) -> [[f32; 3]; 3] {
    mat_mul(&mat_mul(&rot_z(bin_to_rad(rz)), &rot_y(bin_to_rad(ry))), &rot_x(bin_to_rad(rx)))
}

/// Forward kinematics for one frame (`None` = bind pose). Mirrors
/// `skeleton::Pose::pose_from_frame` / `recurse`: root = frame translation +
/// its own rotation, children `world = parent * local`, `pos = parent_pos +
/// parent_rot * joint`.
fn compute_pose(limbs: &[Limb], frame: Option<&[i16]>) -> Pose {
    let n = limbs.len().max(1);
    let mut pose = Pose {
        rot: vec![identity(); n],
        pos: vec![[0.0; 3]; n],
    };
    if limbs.is_empty() {
        return pose;
    }
    let limb_rot = |i: usize| -> [[f32; 3]; 3] {
        match frame {
            Some(f) if f.len() >= 6 + i * 3 => euler_zyx(f[3 + i * 3], f[4 + i * 3], f[5 + i * 3]),
            _ => identity(),
        }
    };
    pose.rot[0] = limb_rot(0);
    pose.pos[0] = match frame {
        Some(f) if f.len() >= 3 => [f[0] as f32, f[1] as f32, f[2] as f32],
        _ => [0.0; 3],
    };
    fn recurse(limbs: &[Limb], pose: &mut Pose, limb: usize, parent: usize, depth: usize, rot_of: &dyn Fn(usize) -> [[f32; 3]; 3]) {
        if depth > 64 || limb >= limbs.len() {
            return;
        }
        let l = &limbs[limb];
        pose.rot[limb] = mat_mul(&pose.rot[parent], &rot_of(limb));
        let j = [l.joint[0] as f32, l.joint[1] as f32, l.joint[2] as f32];
        let off = mat_vec(&pose.rot[parent], j);
        pose.pos[limb] = [
            pose.pos[parent][0] + off[0],
            pose.pos[parent][1] + off[1],
            pose.pos[parent][2] + off[2],
        ];
        if l.child != 0xFF {
            recurse(limbs, pose, l.child as usize, limb, depth + 1, rot_of);
        }
        if l.sibling != 0xFF {
            recurse(limbs, pose, l.sibling as usize, parent, depth + 1, rot_of);
        }
    }
    if limbs[0].child != 0xFF {
        recurse(limbs, &mut pose, limbs[0].child as usize, 0, 0, &limb_rot);
    }
    pose
}

/// A vertex ready to rasterise: screen x/y, 1/z, texel u/v (already over z),
/// and the lit colour (0..255).
#[derive(Clone, Copy)]
struct SVert {
    x: f32,
    y: f32,
    inv_z: f32,
    u_z: f32,
    v_z: f32,
    col: [f32; 3],
}

struct Canvas {
    w: usize,
    h: usize,
    rgb: Vec<[u8; 3]>,
    depth: Vec<f32>,
}

impl Canvas {
    fn new(w: usize, h: usize, bg: [u8; 3]) -> Self {
        Self {
            w,
            h,
            rgb: vec![bg; w * h],
            depth: vec![0.0; w * h],
        }
    }
}

/// How a triangle samples its texture.
enum Sampler<'a> {
    Flat,
    Truth(&'a TruthTex),
    Cooked {
        w: usize,
        h: usize,
        rgba: &'a [Rgba8],
    },
}

fn wrap_coord(c: i32, n: i32, mode: u8) -> i32 {
    match mode {
        2 => c.clamp(0, n - 1), // G_TX_CLAMP
        1 => {
            // G_TX_MIRROR
            let p = c.rem_euclid(2 * n);
            if p < n {
                p
            } else {
                2 * n - 1 - p
            }
        }
        _ => c.rem_euclid(n),
    }
}

impl Sampler<'_> {
    /// Texel at (u, v) in texel units, or `None` for a transparent one.
    fn sample(&self, u: f32, v: f32) -> Option<[f32; 3]> {
        match self {
            Sampler::Flat => Some([255.0, 255.0, 255.0]),
            Sampler::Truth(t) => {
                let w = t.width as i32;
                let h = t.height as i32;
                if w == 0 || h == 0 {
                    return None;
                }
                let x = wrap_coord(u.floor() as i32, w, t.wrap_s);
                let y = wrap_coord(v.floor() as i32, h, t.wrap_t);
                let c = t.rgba.get((y * w + x) as usize)?;
                // Alpha is honoured for the formats where the RDP would cut
                // out (CI/RGBA/IA); intensity textures replicate I into alpha
                // and are drawn opaque with an env-colour combiner.
                if t.fmt != crate::texture::FMT_I && c[3] < 128 {
                    return None;
                }
                Some([c[0] as f32, c[1] as f32, c[2] as f32])
            }
            Sampler::Cooked { w, h, rgba } => {
                if *w == 0 || *h == 0 {
                    return None;
                }
                // PS1 texture window: power-of-two wrap on both axes.
                let x = (u.floor() as i32).rem_euclid(*w as i32) as usize;
                let y = (v.floor() as i32).rem_euclid(*h as i32) as usize;
                let c = rgba.get(y * w + x)?;
                if c[3] == 0 {
                    return None; // texel 0x0000: always transparent on the PS1
                }
                Some([c[0] as f32, c[1] as f32, c[2] as f32])
            }
        }
    }
}

/// Screen-space back-face test with the same sense as the PS1 renderers
/// (`room::back_facing`: `cross >= 0` is back).
fn back_facing(a: &SVert, b: &SVert, c: &SVert) -> bool {
    let dx0 = b.x - a.x;
    let dy0 = b.y - a.y;
    let dx1 = c.x - a.x;
    let dy1 = c.y - a.y;
    dx0 * dy1 - dx1 * dy0 >= 0.0
}

/// Rasterise one triangle with perspective-correct u/v/colour and a 1/z buffer.
fn raster_tri(cv: &mut Canvas, v: [SVert; 3], smp: &Sampler, modulate: bool) {
    let min_x = v.iter().map(|p| p.x).fold(f32::INFINITY, f32::min).floor().max(0.0) as i32;
    let max_x = v.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max).ceil().min(cv.w as f32 - 1.0) as i32;
    let min_y = v.iter().map(|p| p.y).fold(f32::INFINITY, f32::min).floor().max(0.0) as i32;
    let max_y = v.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max).ceil().min(cv.h as f32 - 1.0) as i32;
    if min_x > max_x || min_y > max_y {
        return;
    }
    let area = (v[1].x - v[0].x) * (v[2].y - v[0].y) - (v[2].x - v[0].x) * (v[1].y - v[0].y);
    if area.abs() < 1e-6 {
        return;
    }
    let inv_area = 1.0 / area;
    for py in min_y..=max_y {
        let yf = py as f32 + 0.5;
        for px in min_x..=max_x {
            let xf = px as f32 + 0.5;
            let w0 = ((v[1].x - xf) * (v[2].y - yf) - (v[2].x - xf) * (v[1].y - yf)) * inv_area;
            let w1 = ((v[2].x - xf) * (v[0].y - yf) - (v[0].x - xf) * (v[2].y - yf)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let inv_z = w0 * v[0].inv_z + w1 * v[1].inv_z + w2 * v[2].inv_z;
            let idx = py as usize * cv.w + px as usize;
            if inv_z <= cv.depth[idx] {
                continue;
            }
            let z = 1.0 / inv_z;
            let u = (w0 * v[0].u_z + w1 * v[1].u_z + w2 * v[2].u_z) * z;
            let vv = (w0 * v[0].v_z + w1 * v[1].v_z + w2 * v[2].v_z) * z;
            let Some(tex) = smp.sample(u, vv) else {
                continue;
            };
            let mut out = [0u8; 3];
            for k in 0..3 {
                let shade = w0 * v[0].col[k] + w1 * v[1].col[k] + w2 * v[2].col[k];
                let c = if modulate { tex[k] * shade / 255.0 } else { shade };
                out[k] = c.round().clamp(0.0, 255.0) as u8;
            }
            cv.depth[idx] = inv_z;
            cv.rgb[idx] = out;
        }
    }
}

/// View camera in the PS1 convention (see the module doc).
struct View {
    r: [[f32; 3]; 3],
    eye: [f32; 3],
}

fn make_view(target: [f32; 3], dist: f32, yaw: u16, pitch: i16) -> View {
    let look = mat_mul(&rot_x(u8ang_to_rad(pitch as i32)), &rot_y(u8ang_to_rad(yaw as i32)));
    let mut r = look;
    for j in 0..3 {
        r[0][j] = -r[0][j];
        r[1][j] = -r[1][j];
    }
    let fwd = r[2];
    let eye = [
        target[0] - fwd[0] * dist,
        target[1] - fwd[1] * dist,
        target[2] - fwd[2] * dist,
    ];
    View { r, eye }
}

/// Which row of the sheet is being drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    /// RDP-truth textures, N.L lighting on world-space normals.
    Truth,
    /// Cooked PS1 textures, the SKM's baked per-vertex shade.
    Cooked,
}

/// Draw `model` in `pose` from `view` into a `NATIVE_W*SCALE x NATIVE_H*SCALE`
/// canvas.
fn render_view(
    model: &PreviewModel,
    pose: &Pose,
    view: &View,
    row: Row,
    rig: &LightRig,
    cull: bool,
    cooked_rgba: &[(usize, usize, Vec<Rgba8>)],
) -> Canvas {
    let w = NATIVE_W * SCALE;
    let h = NATIVE_H * SCALE;
    let bg = if row == Row::Truth { [24, 24, 40] } else { [12, 12, 20] };
    let mut cv = Canvas::new(w, h, bg);
    let sc = SCALE as f32;
    let ox = 160.0 * sc;
    let oy = 120.0 * sc;
    let hp = H_PROJ * sc;
    let ldir = {
        let n = (rig.dir[0] * rig.dir[0] + rig.dir[1] * rig.dir[1] + rig.dir[2] * rig.dir[2]).sqrt().max(1e-6);
        [rig.dir[0] / n, rig.dir[1] / n, rig.dir[2] / n]
    };

    for &(chunk, limb_idx, normals) in &model.meshes {
        let nv = chunk.verts.len();
        // Project every vertex under its matrix limb (flex tag), computing its
        // lit colour.
        let mut sv: Vec<Option<SVert>> = Vec::with_capacity(nv);
        for k in 0..nv {
            let m = chunk.mtx.get(k).map_or(limb_idx, |&t| (t as usize).min(pose.rot.len() - 1));
            let p = chunk.verts[k];
            let local = [p.x as f32, p.y as f32, p.z as f32];
            let wr = mat_vec(&pose.rot[m], local);
            let world = [wr[0] + pose.pos[m][0], wr[1] + pose.pos[m][1], wr[2] + pose.pos[m][2]];
            let rel = [world[0] - view.eye[0], world[1] - view.eye[1], world[2] - view.eye[2]];
            let v = mat_vec(&view.r, rel);
            if v[2] <= 1.0 {
                sv.push(None);
                continue;
            }
            let inv_z = 1.0 / v[2];
            let x = ox + hp * v[0] * inv_z;
            let y = oy + hp * v[1] * inv_z;
            // Texel coordinates: the SKM/PRM u8 UV is `(s >> 5) + 128` wrapped.
            let uv = chunk.uvs[k];
            let u = (uv.u as i32 - 128) as f32;
            let vt = (uv.v as i32 - 128) as f32;
            // Colour: lit (normal) or baked/vertex colour.
            let c = chunk.colors[k];
            let normal: Option<[i8; 3]> = match normals {
                Some(ns) => ns.get(k).copied().flatten(),
                None => {
                    // PRM convention: TRI_LIT tris carry the normal in the colour bytes.
                    let lit = chunk.tris.iter().any(|t| t.flags & TRI_LIT != 0);
                    if lit {
                        Some([c.r as i8, c.g as i8, c.b as i8])
                    } else {
                        None
                    }
                }
            };
            let col = match (row, normal) {
                (Row::Truth, Some(n)) => {
                    let nl = [n[0] as f32 / 127.0, n[1] as f32 / 127.0, n[2] as f32 / 127.0];
                    let nw = mat_vec(&pose.rot[m], nl);
                    let dot = (nw[0] * ldir[0] + nw[1] * ldir[1] + nw[2] * ldir[2]).max(0.0);
                    [
                        (rig.ambient[0] + rig.diffuse[0] * dot).min(255.0),
                        (rig.ambient[1] + rig.diffuse[1] * dot).min(255.0),
                        (rig.ambient[2] + rig.diffuse[2] * dot).min(255.0),
                    ]
                }
                // Cooked row (and unlit verts): the stored colour bytes.
                _ => {
                    if normals.is_none() && normal.is_some() {
                        // PRM lit chunk on the cooked row: light it too (the PS1
                        // relights these at runtime, there is no baked shade).
                        let n = normal.unwrap();
                        let nl = [n[0] as f32 / 127.0, n[1] as f32 / 127.0, n[2] as f32 / 127.0];
                        let nw = mat_vec(&pose.rot[m], nl);
                        let dot = (nw[0] * ldir[0] + nw[1] * ldir[1] + nw[2] * ldir[2]).max(0.0);
                        [
                            (rig.ambient[0] + rig.diffuse[0] * dot).min(255.0),
                            (rig.ambient[1] + rig.diffuse[1] * dot).min(255.0),
                            (rig.ambient[2] + rig.diffuse[2] * dot).min(255.0),
                        ]
                    } else {
                        [c.r as f32, c.g as f32, c.b as f32]
                    }
                }
            };
            sv.push(Some(SVert {
                x,
                y,
                inv_z,
                u_z: u * inv_z,
                v_z: vt * inv_z,
                col,
            }));
        }

        for t in &chunk.tris {
            let (Some(a), Some(b), Some(c)) = (
                sv.get(t.v0 as usize).copied().flatten(),
                sv.get(t.v1 as usize).copied().flatten(),
                sv.get(t.v2 as usize).copied().flatten(),
            ) else {
                continue;
            };
            if cull && back_facing(&a, &b, &c) {
                continue;
            }
            let flat = t.flags & TRI_FLAT_COLOR != 0;
            let tid = t.tex_id as usize;
            let (smp, modulate) = if flat {
                (Sampler::Flat, false)
            } else {
                match row {
                    Row::Truth => match model.truth.get(tid) {
                        Some(tt) => (Sampler::Truth(tt), true),
                        None => (Sampler::Flat, false),
                    },
                    Row::Cooked => match cooked_rgba.get(tid) {
                        Some((cw, ch, rgba)) => (
                            Sampler::Cooked {
                                w: *cw,
                                h: *ch,
                                rgba,
                            },
                            true,
                        ),
                        None => (Sampler::Flat, false),
                    },
                }
            };
            // Flat tris: the PS1 draws the vertex colours as-is (Gouraud). The
            // N64 would multiply by PRIM for some combiners; keep the vertex
            // shade, tinted by prim when it isn't white.
            let mut tri = [a, b, c];
            if flat && t.prim != [255, 255, 255] && t.prim != [0, 0, 0] {
                for p in &mut tri {
                    for k in 0..3 {
                        p.col[k] = p.col[k] * t.prim[k] as f32 / 255.0;
                    }
                }
            }
            raster_tri(&mut cv, tri, &smp, modulate);
        }
    }
    cv
}

/// Posed-vertex AABB centre and largest extent, model units.
fn bounds(model: &PreviewModel, pose: &Pose) -> ([f32; 3], f32) {
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    for &(chunk, limb_idx, _) in &model.meshes {
        for (k, p) in chunk.verts.iter().enumerate() {
            let m = chunk.mtx.get(k).map_or(limb_idx, |&t| (t as usize).min(pose.rot.len() - 1));
            let wr = mat_vec(&pose.rot[m], [p.x as f32, p.y as f32, p.z as f32]);
            for a in 0..3 {
                let w = wr[a] + pose.pos[m][a];
                mn[a] = mn[a].min(w);
                mx[a] = mx[a].max(w);
            }
        }
    }
    if mn[0] > mx[0] {
        return ([0.0; 3], 1000.0);
    }
    let c = [(mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5, (mn[2] + mx[2]) * 0.5];
    let size = (mx[0] - mn[0]).max(mx[1] - mn[1]).max(mx[2] - mn[2]).max(1.0);
    (c, size)
}

/// Render options for one sheet.
pub struct SheetOpts {
    pub rig: LightRig,
    pub cull: bool,
    /// Extra label (e.g. the model name) drawn top-left.
    pub title: String,
}

/// Render a two-row, four-view contact sheet of `model` posed at `frame`
/// (`None` = bind pose) and write it as `out` (PNG). Returns `(centre, size)`
/// of the posed model in model units (what the PS1 scene should auto-fit).
pub fn render_sheet(
    model: &PreviewModel,
    limbs: &[Limb],
    frame: Option<&[i16]>,
    opts: &SheetOpts,
    out: &Path,
) -> Result<([f32; 3], f32), String> {
    let pose = compute_pose(limbs, frame);
    let (centre, size) = bounds(model, &pose);
    let dist = size * FIT_NUM as f32 / FIT_DEN as f32;
    let cooked: Vec<(usize, usize, Vec<Rgba8>)> = model.textures.iter().map(cooked_rgba).collect();

    let vw = NATIVE_W * SCALE;
    let vh = NATIVE_H * SCALE;
    let sheet_w = vw * VIEWS.len();
    // Third row: every texture, RDP truth above the cooked PS1 version, 2x.
    let strip_h = texture_strip_height(model);
    let sheet_h = vh * 2 + strip_h;
    let mut sheet = vec![[0u8; 3]; sheet_w * sheet_h];
    draw_texture_strip(&mut sheet, sheet_w, vh * 2, model, &cooked);

    for (vi, &(name, yaw, pitch)) in VIEWS.iter().enumerate() {
        let view = make_view(centre, dist, yaw, pitch);
        for (ri, row) in [Row::Truth, Row::Cooked].iter().enumerate() {
            let cv = render_view(model, &pose, &view, *row, &opts.rig, opts.cull, &cooked);
            for y in 0..vh {
                let dst = (ri * vh + y) * sheet_w + vi * vw;
                sheet[dst..dst + vw].copy_from_slice(&cv.rgb[y * vw..(y + 1) * vw]);
            }
            let label = format!(
                "{} {}",
                name,
                if *row == Row::Truth { "N64 TEX + N.L" } else { "PS1 TEX + BAKED" }
            );
            draw_text(&mut sheet, sheet_w, vi * vw + 4, ri * vh + 4, &label, [255, 220, 90]);
        }
    }
    let info = format!(
        "{}  SIZE {}  DIST {}  CENTRE {} {} {}",
        opts.title,
        size.round(),
        dist.round(),
        centre[0].round(),
        centre[1].round(),
        centre[2].round()
    );
    draw_text(&mut sheet, sheet_w, 4, vh - 12, &info, [140, 200, 255]);

    write_png(out, sheet_w, sheet_h, &sheet)?;
    Ok((centre, size))
}

/// Build the [`PreviewModel`] of an [`SkmBuild`].
pub fn skm_model(b: &SkmBuild) -> PreviewModel<'_> {
    PreviewModel {
        limbs: &b.limbs,
        meshes: b
            .meshes
            .iter()
            .enumerate()
            .map(|(i, m)| (m, i, Some(b.normals[i].as_slice())))
            .collect(),
        textures: &b.textures,
        truth: &b.tex_truth,
    }
}

/// Build the [`PreviewModel`] of a static chunk list (PRM model): every chunk
/// under one implicit root.
pub fn prm_model<'a>(chunks: &'a [Chunk], textures: &'a [Ps1Texture], truth: &'a [TruthTex]) -> PreviewModel<'a> {
    PreviewModel {
        limbs: &[],
        meshes: chunks.iter().map(|c| (c, 0usize, None)).collect(),
        textures,
        truth,
    }
}

// ── Texture strip ───────────────────────────────────────────────────────────

/// Texture cell scale in the strip.
const STRIP_SCALE: usize = 2;
/// Height of the texture strip row (two stacked images per texture + labels).
fn texture_strip_height(model: &PreviewModel) -> usize {
    let tallest = model.truth.iter().map(|t| t.height as usize).max().unwrap_or(0);
    if tallest == 0 {
        0
    } else {
        tallest * STRIP_SCALE * 2 + 40
    }
}

/// Draw each texture (index label, truth on top, cooked below) left to right,
/// wrapping to the available width.
fn draw_texture_strip(
    sheet: &mut [[u8; 3]],
    sheet_w: usize,
    y0: usize,
    model: &PreviewModel,
    cooked: &[(usize, usize, Vec<Rgba8>)],
) {
    let sheet_h = sheet.len() / sheet_w;
    let tallest = model.truth.iter().map(|t| t.height as usize).max().unwrap_or(0) * STRIP_SCALE;
    let mut x = 4;
    for (i, t) in model.truth.iter().enumerate() {
        let w = t.width as usize;
        let cell_w = (w * STRIP_SCALE).max(40) + 8;
        if x + cell_w > sheet_w {
            break;
        }
        draw_text(sheet, sheet_w, x, y0 + 4, &format!("T{i}"), [255, 220, 90]);
        let blit = |sheet: &mut [[u8; 3]], ty: usize, w: usize, h: usize, px: &dyn Fn(usize, usize) -> Option<[u8; 3]>| {
            for yy in 0..h * STRIP_SCALE {
                for xx in 0..w * STRIP_SCALE {
                    let sx = x + xx;
                    let sy = ty + yy;
                    if sx < sheet_w && sy < sheet_h {
                        let c = px(xx / STRIP_SCALE, yy / STRIP_SCALE).unwrap_or_else(|| {
                            if (xx / 4 + yy / 4) % 2 == 0 { [90, 40, 90] } else { [40, 40, 40] }
                        });
                        sheet[sy * sheet_w + sx] = c;
                    }
                }
            }
        };
        let h = t.height as usize;
        blit(sheet, y0 + 16, w, h, &|px, py| {
            let c = t.rgba.get(py * w + px)?;
            if t.fmt != crate::texture::FMT_I && c[3] < 128 {
                None
            } else {
                Some([c[0], c[1], c[2]])
            }
        });
        if let Some((cw, ch, rgba)) = cooked.get(i) {
            let ty = y0 + 16 + tallest + 8;
            blit(sheet, ty, *cw, *ch, &|px, py| {
                let c = rgba.get(py * cw + px)?;
                if c[3] == 0 {
                    None
                } else {
                    Some([c[0], c[1], c[2]])
                }
            });
        }
        x += cell_w;
    }
}

// ── PNG + a 3x5 label font ──────────────────────────────────────────────────

fn write_png(path: &Path, w: usize, h: usize, rgb: &[[u8; 3]]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    let flat: Vec<u8> = rgb.iter().flat_map(|p| p.iter().copied()).collect();
    wr.write_image_data(&flat).map_err(|e| e.to_string())
}

/// 3x5 glyphs for `0-9 A-Z . + -` (row bits, MSB = left), 2x scaled on draw.
fn glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b001, 0b001, 0b001],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        'N' => [0b110, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        'Q' => [0b010, 0b101, 0b101, 0b111, 0b011],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
        '-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        '_' => [0b000, 0b000, 0b000, 0b000, 0b111],
        _ => [0; 5],
    }
}

fn draw_text(img: &mut [[u8; 3]], w: usize, x0: usize, y0: usize, text: &str, col: [u8; 3]) {
    let h = img.len() / w.max(1);
    let mut x = x0;
    for c in text.chars() {
        let g = glyph(c);
        for (gy, row) in g.iter().enumerate() {
            for gx in 0..3 {
                if row & (0b100 >> gx) != 0 {
                    for dy in 0..2 {
                        for dx in 0..2 {
                            let px = x + gx * 2 + dx;
                            let py = y0 + gy * 2 + dy;
                            if px < w && py < h {
                                img[py * w + px] = col;
                            }
                        }
                    }
                }
            }
        }
        x += 8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_view_looks_down_minus_z_from_plus_z() {
        // Yaw 128 = camera on +Z looking toward -Z: a point in front of the
        // model (+Z) projects nearer the eye than one behind it.
        let v = make_view([0.0, 0.0, 0.0], 100.0, 128, 0);
        assert!(v.eye[2] > 99.0 && v.eye[0].abs() < 1.0);
        let near = mat_vec(&v.r, [0.0, 0.0, 10.0 - v.eye[2]]);
        let far = mat_vec(&v.r, [0.0, 0.0, -10.0 - v.eye[2]]);
        assert!(near[2] < far[2]);
        // +Y (up) maps to negative screen y (PS1 Y-down).
        let up = mat_vec(&v.r, [0.0, 10.0, -v.eye[2]]);
        assert!(up[1] < 0.0);
    }

    #[test]
    fn fk_translates_child_by_parent_rotated_joint() {
        let limbs = vec![
            Limb { joint: [0, 0, 0], child: 1, sibling: 0xFF, dl_near: 0, matrix: true },
            Limb { joint: [100, 0, 0], child: 0xFF, sibling: 0xFF, dl_near: 0, matrix: true },
        ];
        // Root rotated 90 deg about Y: the child's +X joint offset lands on -Z
        // (rot_y layout: x' = c*x + s*z, z' = -s*x + c*z).
        let frame = [0i16, 0, 0, 0, 0x4000, 0, 0, 0, 0];
        let p = compute_pose(&limbs, Some(&frame));
        assert!((p.pos[1][0]).abs() < 0.01, "{:?}", p.pos[1]);
        assert!((p.pos[1][2] + 100.0).abs() < 0.01, "{:?}", p.pos[1]);
    }

    #[test]
    fn raster_writes_covered_pixels_with_depth() {
        let mut cv = Canvas::new(16, 16, [0, 0, 0]);
        let mk = |x: f32, y: f32| SVert { x, y, inv_z: 0.5, u_z: 0.0, v_z: 0.0, col: [200.0, 100.0, 50.0] };
        // Counter-clockwise on screen (y down) so it is NOT back-facing.
        raster_tri(&mut cv, [mk(1.0, 1.0), mk(1.0, 14.0), mk(14.0, 14.0)], &Sampler::Flat, false);
        assert_eq!(cv.rgb[8 * 16 + 4], [200, 100, 50]);
        assert_eq!(cv.rgb[2 * 16 + 12], [0, 0, 0]);
        assert!(cv.depth[8 * 16 + 4] > 0.0);
    }
}
