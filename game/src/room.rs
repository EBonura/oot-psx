//! Room geometry renderer: PRM chunks -> GTE projection -> ordering table.
//!
//! Per chunk the vertices are batch-transformed through the GTE (RTPT in
//! triples, RTPS for the tail) into a scratch array, then each triangle indexes
//! that array, near-plane rejects, optionally backface culls, depth sorts into
//! the ordering table, and emits a primitive:
//!
//! - **textured** (the common case): `TriTexturedGouraud`, modulating the texel
//!   by the pre-halved baked vertex shade (the PS1 GPU does `texel*colour/128`).
//!   XLU triangles get a semi-transparent material; DEC triangles a one-slot
//!   depth bias so coplanar decals draw on top.
//! - **flat-colour / untextured fallback**: `TriGouraud` with the captured prim
//!   colour (or the vertex shade when a texture id is missing).
//!
//! The hard-won extraction-side fixes (mirror baking, UV-wrap direction, +128
//! UV bias) are already in the PRM; at runtime the per-texture GP0(E2) window
//! does the tiling wrap and we re-apply depth sort / near reject / backface /
//! decal here.

use psx_math::{Wide, WideU};
use psx_gpu::material::{BlendMode, TextureMaterial, TexturedGouraudPacketMaterial};
use psx_gpu::ot::OrderingTable;
use psx_gpu::prim::{TriGouraud, TriTexturedGouraud};
use psx_gte::math::{Mat3I16, Vec3I16, Vec3I32};
use psx_gte::scene::{self, Projected};
use psx_vram::{TextureDepth, TexturePage};

use crate::prm::{
    ChunkDesc, Color, Pos, Prm, Tri, Uv, TRI_CUTOUT, TRI_FLAT_COLOR, TRI_FLAT_SHADED, TRI_LIT, TRI_MODE_DEC,
    TRI_MODE_XLU, TRI_MODE_DECB, TRI_DECAL_SUB, TRI_NO_SHADE,
};
use crate::skeleton::{Pose, Skm};
use crate::telemetry::{stage_begin, stage_end};
use crate::vram::{TexSlot, HAZE_CLUTS, NO_MIP};
use psx_telemetry::stage;

/// Ordering-table depth resolution. Matches the proven psn00b `OT_SIZE`.
pub const OT_LEN: usize = 1024;
/// Max vertices in a single chunk (the extractor caps chunks at 255 verts).
const MAX_CHUNK_VERTS: usize = 256;
/// Per-frame textured-primitive arena size. Sized with headroom for the extra
/// triangles near/guard clipping can fan a single source triangle into: the
/// title's Hyrule Field peaks at ~2,100, Kokiri at ~530. (Was 4,608: the
/// title build needed the space for the two-pass fog arena, `PRIMS_FOG`, to
/// stay inside 2 MB.)
/// The skeletons' textured packets come from the same pool, from its top end down
/// ([`skel_tex`]): the room's cap is the pool less what the skeletons hold, the skeletons'
/// the pool less what the room holds (and [`MAX_SKEL_TEX_PRIMS`]).
#[cfg(not(feature = "skelwide"))]
const MAX_TEX_PRIMS: usize = POOL_TEX_PRIMS;
#[cfg(feature = "skelwide")]
const MAX_TEX_PRIMS: usize = POOL_TEX_PRIMS + MAX_SKEL_TEX_PRIMS;
const POOL_TEX_PRIMS: usize = 3072;
/// Per-frame flat/untextured-primitive arena size. The most any drawn room mesh holds is 14 flat triangles (measured on every route: 10 flat
/// primitives in a frame), and a triangle can become a few primitives when it is subdivided: `arena-check` fails the pack when a drawn room
/// mesh has more than a quarter of this many flat triangles. (It was 512, then 128, now 64, 1,792 B of the resident padding: the SDK repin to c75f63928 grew resident text by 4.6 KB and the through-gohma build ran out of padding. The pack check allows 16 flat triangles per room mesh; the largest today has 10.)
const MAX_FLAT_PRIMS: usize = 64;

// ── Software depth fog ───────────────────────────────────────────────────────
//
// The PS1 GPU has no hardware fog, and our room geometry is vertex-coloured (no
// normals), so we can't use the GTE's NCDS depth-cue. Instead we blend each
// vertex's gouraud colour toward the scene's real fog colour (OoT
// `EnvLightSettings.fogColor`) by depth -- the horizon haze that defines Hyrule
// Field.
//
// OoT's fog is PERSPECTIVE: `gSPFogPosition(fogNear, 1000)` (z_play.c) ramps the
// fog factor over the 0..1000 normalised projected-Z (NDC), not over linear
// world-Z. In NDC the far world compresses hard, so most of the haze accumulates
// well before `zFar`. A linear world-Z ramp (what we did) badly under-fogs the
// mid/far field, leaving distant terrain solid and reading too high in frame.
//
// So we reproduce the NDC fog: `f = 256 - FOG_K / z` (clamped 0..256), where
// `FOG_K = 256*1000*zNear / (1000 - fogNear)`. This is the same curve as
// `gSPFogPosition` with the (negligible) `zFar/(zFar-zNear) ~= 1` term dropped --
// fog starts at world-Z `FOG_K/256` and saturates toward `zFar`. `FOG_K == 0`
// disables fog. Set once per frame. `fogNear` is OoT's 0..1000 env coefficient
// (1000 = no fog), NOT a distance.
// ponytail: drops the zFar/(zFar-zNear) factor (~0.08%), so fog tops out ~89% at
// zFar instead of 100%. Add the factor if the far plane looks under-hazed.
static mut FOG_RGB: (u8, u8, u8) = (0, 0, 0);
static mut FOG_K: i32 = 0;
/// Fog ramp offset: `f = FOG_OFS - FOG_K / z` (256 = the old `1 - 2n/z` curve).
static mut FOG_OFS: i32 = 256;
static mut FOG_MIN: i32 = 0;

/// Far cull distance (view-space Z), = the scene's `zFar`. OoT's `Room_DrawCullable`
/// drops any room-mesh entry whose bounding sphere is fully beyond `zFar`
/// (`projectedZ - radius >= zFar`). Without it we drew the far field OoT culls,
/// which filled the upper frame with terrain that should read as sky/horizon.
/// `i32::MAX` = no far cull (set per scene via `set_fog`).
static mut CULL_FAR: i32 = i32::MAX;
/// Extra modulation for PRM room/actor draws. Neutral is `(128,128,128)` to match
/// the PSX textured-gouraud colour convention; presentation scenes can
/// temporarily dim an actor without changing the already-rendered room.
/// Packed `r | g << 8 | b << 16`: [`model_tint`] reads it with one word load (no data cache, each load stalls).
static mut MODEL_TINT: u32 = 0x80_8080;
/// Enable depth fog toward `color`, ramping over view-space depth `z0..z1`
/// (`SVert.z` units). Call once per frame before [`render`]; [`clear_fog`] off.
/// Global ambient-light tint multiplied into every room vertex colour
/// (`out = col * ambient / 256`). The field's baked vertex shade is daytime; the
/// scene's real `EnvLightSettings` ambient darkens/tints it per time-of-day (deep
/// amber at the title's dusk, deep blue at night) -- without it the field stays
/// bright green at every hour. Default white = ~no-op.
static mut AMBIENT_RGB: (u8, u8, u8) = (255, 255, 255);

/// Set the ambient-light tint (the scene's `EnvLightSettings.ambientColor`).
pub fn set_ambient(color: (u8, u8, u8)) {
    unsafe { AMBIENT_RGB = color };
}

/// Translucent (XLU) tris of the next draws add their colour (`B + F`) instead of averaging: a light whose cooked texture
/// is the colour it adds (the blue warp, `DoorWarp1_DrawWarp`). The material cache lives for one chunk, so a draw that sets
/// it around itself never shares a cached material with an averaging one.
static mut XLU_ADDITIVE: bool = false;

/// Set (or clear) [`XLU_ADDITIVE`] for the draws that follow.
pub fn set_additive(on: bool) {
    unsafe { XLU_ADDITIVE = on };
}

/// Override PRM colour modulation. Reset to `(128,128,128)` for normal rendering.
pub fn set_model_tint(tint: (u8, u8, u8)) {
    unsafe { MODEL_TINT = tint.0 as u32 | (tint.1 as u32) << 8 | (tint.2 as u32) << 16 };
}

#[path = "room_depth.rs"]
mod room_depth;
use room_depth::Order;
#[path = "room_projection.rs"]
mod room_projection;
#[path = "room_color.rs"]
mod room_color;
use room_color::fog_blend;

#[inline]
fn model_tint(c: (u8, u8, u8)) -> (u8, u8, u8) {
    room_color::tint(c, unsafe { MODEL_TINT })
}

/// Depth-sort shift: `otz = (avgViewZ * OT_LEN) >> OT_SHIFT`. 12 maps view-Z
/// ~4096 across the table (fine near sorting, for tight scenes like Kokiri). The
/// title's Hyrule Field is ~18000 deep, so it raises this to spread the far
/// terrain across the table instead of collapsing it into the last slot.
static mut OT_SHIFT: u32 = 12;

/// Set the depth-sort shift (larger = longer draw distance, coarser near).
pub fn set_ot_shift(shift: u32) {
    unsafe { OT_SHIFT = shift };
}

/// Depth-sort key for the current `render*` call: `true` = a tri sorts at its
/// FARTHEST vertex (room mesh), `false` = at its average depth (entities).
///
/// The room's floor is made of big tris (and, after affine-warp splitting,
/// pieces that straddle whatever stands on them). A floor piece spanning depths
/// on both sides of Link has an average depth less than his legs', so with
/// average sorting it draws over him (Link vanished into the ground). Sorting
/// the room at its far vertex puts any floor piece behind everything standing
/// on it, while a wall between the camera and an actor still has its far vertex
/// nearer than the actor and keeps occluding it. Entities keep average depth so
/// they win against the floor they stand on.
static mut DEPTH_ORDER: Order = Order::Entity;
/// `render_with_context` sorts an actor by average depth instead (the held stick).
static mut SORT_AVERAGE: bool = false;
/// Which chunks of a model without instances the next draw includes (bit n is chunk n). The cut sign and its pieces draw some of
/// the sign's parts, and the Gossip Stone's model carries the boulder as a second chunk; everything else draws all of them.
static mut CHUNK_MASK: u32 = u32::MAX;
/// Out of line (resident): inlined into an owner image's draw, the store's HI16 was hoisted where the image's relocation pass pairs
/// it with another static's LO16 and refuses it.
#[inline(never)]
pub fn set_chunk_mask(mask: u32) {
    // SAFETY: single-threaded; read once per chunk of the draw below.
    unsafe { CHUNK_MASK = mask };
}

/// Apply the ambient tint to a baked vertex colour (`>> 8` ~= /256, cheap).
/// Used for NON-lit tris (flat-colour decals, and the actors' baked skin shade).
#[inline]
fn lit(c: &Color) -> (i32, i32, i32) {
    let a = unsafe { AMBIENT_RGB };
    let w = color_word(c);
    (
        (w as u8 as i32 * a.0 as i32) >> 8,
        ((w >> 8) as u8 as i32 * a.1 as i32) >> 8,
        ((w >> 16) as u8 as i32 * a.2 as i32) >> 8,
    )
}

/// The four bytes of a vertex colour as one word (one load where the byte reads took three).
#[inline(always)]
fn color_word(c: &Color) -> u32 {
    // SAFETY: `Color` is 4 bytes and 4-aligned.
    unsafe { *(c as *const Color as *const u32) }
}

/// Scene directional lighting for `TRI_LIT` room geometry: an ambient term plus
/// up to two directional lights `(dir, colour)` from the scene's
/// `EnvLightSettings`. Replaces the extractor's baked "noon sun" shade -- this is
/// OoT's RSP model `ambient + Σ colour·max(0, N·L)`, recomputed every frame so the
/// field/landmarks track the real time-of-day instead of being frozen.
static mut ENV_AMB: (i32, i32, i32) = (96, 96, 96);
/// Per light: direction (i8 components) and colour pre-scaled to
/// `colour * 4096 / 16129` so `relight` needs no divide (`N.L` of two ~unit i8
/// vectors tops out at 127*127 = 16129).
static mut ENV_LIGHTS: [([i32; 3], (i32, i32, i32)); 2] =
    [([0, 90, 90], (40, 40, 40)), ([0, -90, -90], (0, 0, 0))];

/// The two env lights as `Lights_BindDirectional` puts them in an actor's list: the s8 direction as the setting gives it (not
/// normalised) and the colour's channel sum, for the foot shadows ([`shadow_lights`]).
static mut ENV_SHADOW_LIGHTS: [([i32; 3], i32); 2] = [([0, 0, 0], 0); 2];

/// Lights an actor's list holds besides the two env lights (`Lights` has seven slots, `Lights_FindSlot`).
pub const SHADOW_POINT_LIGHTS: usize = 5;

/// The light list `Lights_BindAll` binds to an actor at `object` (units), as `ActorShadow_DrawFeet` reads it: each light's s8
/// direction and colour sum. The point lights in reach come first (the list's nodes were inserted after the env lights, at its
/// head): the fairy, metal sparks and lit torches, each as `Lights_BindPoint` binds it (`colour * (1 - (d / radius)^2)`, the direction
/// `diff * 120 / d`); then the two env lights. Returns how many point lights and how many in all.
#[inline(never)]
#[optimize(size)]
pub fn shadow_lights(object: [i32; 3], out: &mut [([i32; 3], i32); SHADOW_POINT_LIGHTS + 2]) -> (usize, usize) {
    let mut n = 0;
    room_points(false, &mut |&(light, radius, colour)| {
        let d = [light[0] - object[0], light[1] - object[1], light[2] - object[2]];
        if n >= SHADOW_POINT_LIGHTS || radius <= 0 || d.iter().any(|v| v.abs() >= radius) {
            return;
        }
        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        if d2 >= radius * radius {
            return;
        }
        let dist = isqrt(d2 as u32) as i32;
        let scale = 4096 - d2 * 64 / (radius * radius) * 64;
        let c = |v: u8| (i32::from(v) * scale) >> 12;
        let dir = if dist < 1 { [d[0] * 120, d[1] * 120, d[2] * 120] } else { [d[0] * 120 / dist, d[1] * 120 / dist, d[2] * 120 / dist] };
        out[n] = (dir, c(colour.0) + c(colour.1) + c(colour.2));
        n += 1;
    });
    let points = n;
    let env = unsafe { ENV_SHADOW_LIGHTS };
    out[n] = env[0];
    out[n + 1] = env[1];
    (points, n + 2)
}

/// Set the env light rig (ambient + two directional lights) for the lit-room path.
#[optimize(size)]
pub fn set_env_lights(
    ambient: (u8, u8, u8),
    l1_dir: (i8, i8, i8),
    l1_col: (u8, u8, u8),
    l2_dir: (i8, i8, i8),
    l2_col: (u8, u8, u8),
) {
    // F3DEX2 NORMALIZES every light direction after transforming it into model
    // space (`light_dir_xfrm`), so only the direction matters, never the length.
    // OoT relies on that: `Environment_Update` (z_kankyo.c) replaces an all-zero
    // setting direction with (1,0,0), which the RSP then lights at FULL strength
    // from +X (the title's opening setting: both lights are "(0,0,0)" -> +X; this
    // is why the N64 lights Epona's flank in the moonlit shot while the upward-
    // facing hill stays dark). Scale to |d| = 127 so `relight`'s Q12 colour
    // pre-scale (127*127) holds.
    let d = |v: (i8, i8, i8)| {
        let (mut x, mut y, mut z) = (v.0 as i32, v.1 as i32, v.2 as i32);
        if x == 0 && y == 0 && z == 0 {
            x = 1;
        }
        let len = isqrt((x * x + y * y + z * z) as u32) as i32;
        if len == 0 {
            return [127, 0, 0];
        }
        [x * 127 / len, y * 127 / len, z * 127 / len]
    };
    // Colour per unit N.L in Q12 (see `ENV_LIGHTS`): `col * 4096 / 16129`.
    let q = |v: (u8, u8, u8)| {
        (
            (v.0 as i32 * 4096) / 16129,
            (v.1 as i32 * 4096) / 16129,
            (v.2 as i32 * 4096) / 16129,
        )
    };
    unsafe {
        ENV_AMB = (ambient.0 as i32, ambient.1 as i32, ambient.2 as i32);
        ENV_LIGHTS = [(d(l1_dir), q(l1_col)), (d(l2_dir), q(l2_col))];
        let raw = |v: (i8, i8, i8), c: (u8, u8, u8)| ([i32::from(v.0), i32::from(v.1), i32::from(v.2)], i32::from(c.0) + i32::from(c.1) + i32::from(c.2));
        ENV_SHADOW_LIGHTS = [raw(l1_dir, l1_col), raw(l2_dir, l2_col)];
        // The same rig in GTE form for NCS (see `relight`): LLM rows = light
        // directions in Q12 (|d| = 127 -> 4096), LCM columns = light colours in
        // IR units (colour * 16), BK = ambient * 16. NCS then computes
        // `BK + LCM * max(0, LLM * N)` and writes it / 16 to RGB2: OoT's
        // `ambient + sum(colour * max(0, N.L))`.
        let (a, b) = (d(l1_dir), d(l2_dir));
        let q12 = |v: i32| (v * 4096 / 127) as i16;
        GTE_LLM = Mat3I16 { m: [[q12(a[0]), q12(a[1]), q12(a[2])], [q12(b[0]), q12(b[1]), q12(b[2])], [0, 0, 0]] };
        let c16 = |v: u8| (v as i16) << 4;
        GTE_LCM = Mat3I16 {
            m: [
                [c16(l1_col.0), c16(l2_col.0), 0],
                [c16(l1_col.1), c16(l2_col.1), 0],
                [c16(l1_col.2), c16(l2_col.2), 0],
            ],
        };
        GTE_BK = Vec3I32::new((ambient.0 as i32) << 4, (ambient.1 as i32) << 4, (ambient.2 as i32) << 4);
    }
}

/// One tick of `Environment_FadeInGameOverLights` outside the fixed-camera rooms (none has a death in it): the ambient and the first
/// light fall by 12, the fog is black, and it closes in (`zFar` by 100 to 900, `fogNear` by 10 to 950). The next scene load sets
/// them again (`apply_scene_env`). `light` is the white light on Link at `link` (Q8). (`ENV_AMB` and `ENV_LIGHTS` have no reader.)
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
#[inline(never)]
#[optimize(size)]
pub fn game_over_lights(light: u8, link: [i32; 3]) {
    unsafe {
        // sSGameOverLightInfo beside him; the rig has one point slot, so Navi's glow goes.
        WORLD_POINT_LIGHT = Some((link.map(|v| (v >> 8) + 10), 255, (light, light, light)));
        let down = |v: &mut i32, by: i32| *v = (*v - by).max(0);
        down(&mut ENV_SHADOW_LIGHTS[0].1, 36);
        for v in [&mut GTE_BK.x, &mut GTE_BK.y, &mut GTE_BK.z] { down(v, 12 << 4); }
        for row in 0..3 { GTE_LCM.m[row][0] = (GTE_LCM.m[row][0] - (12 << 4)).max(0); }
        // `set_fog` keeps the width of the fog band (1000 - fogNear) as its slope.
        let band = if FOG_K == 0 { 0 } else { (256 * 1000 * NEAR_Z + FOG_K / 2) / FOG_K };
        set_fog((0, 0, 0), 1000 - if band < 50 { band + 10 } else { band }, if CULL_FAR > 900 { CULL_FAR.min(12800) - 100 } else { CULL_FAR });
    }
}

#[path = "room_lights.rs"]
mod lights;
#[path = "room_point.rs"]
mod point;
use point::{Light, Sample};

/// The world's point light (the glow light of `Lights_BindAll`'s list: Navi's `EnElf_UpdateLights` glow, white, radius 100):
/// position (units), radius and colour. Every skeleton draw binds it by its origin ([`bind_point_light`]), as `Actor_Draw`
/// binds the list to every actor's `world.pos`, so whoever stands within the radius is lit by it. `None` when the frame has none.
static mut WORLD_POINT_LIGHT: Option<Light> = None;
static mut GATE_LIGHT: Option<Light> = None;

/// Set (or clear with `None`) the world point light the following skeleton draws bind (see [`WORLD_POINT_LIGHT`]).
pub fn set_world_point_light(light: Option<Light>) {
    unsafe {
        WORLD_POINT_LIGHT = light;
        GATE_LIGHT = None;
    }
}

/// The nightmare uses its two gate torches in place of the fairy.
/// The next ordinary assignment, including clearing the lights, ends this pair.
pub fn set_gate_lights(a: Light, b: Light) {
    unsafe {
        WORLD_POINT_LIGHT = Some(a);
        GATE_LIGHT = Some(b);
    }
}

// The ordinary rig holds the two environment directions and one point.
// The extra NCT pass runs only when another light actually reaches the
// actor. At most three torches overlap anywhere in the supplied rooms.
const NO_LIGHTS: Mat3I16 = Mat3I16 { m: [[0; 3]; 3] };
static mut EXTRA_LLM: Mat3I16 = NO_LIGHTS;
static mut EXTRA_LCM: Mat3I16 = NO_LIGHTS;
static mut OVERLAP: bool = false;

/// Visit the frame's point lights in the order both draw paths scan them: the world's, the gate's, the shield's sparks, the torches.
/// A visitor and not an iterator: the chained one was copied three times for every actor drawn.
#[inline(never)]
#[optimize(size)]
fn room_points(include_gate: bool, visit: &mut dyn FnMut(&Light)) {
    // SAFETY: single-threaded, and no visitor changes the lights.
    let (world, gate) = unsafe { (&*core::ptr::addr_of!(WORLD_POINT_LIGHT), &*core::ptr::addr_of!(GATE_LIGHT)) };
    if let Some(light) = world { visit(light); }
    if let (true, Some(light)) = (include_gate, gate) { visit(light); }
    for light in crate::shield_particles::lights() { visit(&light); }
    for torch in unsafe { &(*core::ptr::addr_of!(crate::PUZZLES)).torches }.iter().flatten() { visit(&torch.light()); }
}

/// Keep the strongest point in the main rig for static attachments.
/// Each additional point gets a separate direction and colour column.
#[inline(never)]
#[optimize(size)]
fn bind_world_point_light(object: [i32; 3]) -> bool {
    let mut best = Sample::DARK;
    let mut extra = 0;
    room_points(true, &mut |light| {
        let mut next = point::sample(light, object);
        if next.peak() > best.peak() {
            core::mem::swap(&mut best, &mut next);
        }
        if next.peak() != 0 && extra < 3 {
            if extra == 0 { unsafe { EXTRA_LCM = NO_LIGHTS; } }
            bind_point_light(next, extra);
            extra += 1;
        }
    });
    unsafe { OVERLAP = extra != 0; }
    bind_point_light(best, 3);
    best.peak() != 0
}

#[inline(never)]
#[optimize(size)]
fn bind_point_light(light: Sample, index: usize) {
    unsafe {
        let (llm, lcm, i) = if index < 3 {
            (core::ptr::addr_of_mut!(EXTRA_LLM), core::ptr::addr_of_mut!(EXTRA_LCM), index)
        } else {
            (core::ptr::addr_of_mut!(GTE_LLM), core::ptr::addr_of_mut!(GTE_LCM), 2)
        };
        for j in 0..3 {
            (*llm).m[i][j] = light.direction[j];
            (*lcm).m[j][i] = light.colour[j];
        }
    }
}

/// Empty the point-light slot [`bind_point_light`] fills.
fn clear_point_light() {
    unsafe {
        GTE_LLM.m[2] = [0; 3];
        GTE_LCM.m[0][2] = 0;
        GTE_LCM.m[1][2] = 0;
        GTE_LCM.m[2][2] = 0;
    }
}

/// The rig's directions as a model turned by `yaw`, or placed by `model`, sees them. Both use the GTE's rotation and translation:
/// call them before loading the model's own.
#[inline(never)]
fn yaw_lights(yaw: i16) -> Mat3I16 {
    limb_lights(unsafe { &*core::ptr::addr_of!(GTE_LLM) }, &Mat3I16::rotate_y((yaw as u16) >> 8))
}

#[optimize(size)]
#[inline(never)]
fn model_lights(model: &Mat3I16) -> Mat3I16 {
    let mut lights = limb_lights(unsafe { &*core::ptr::addr_of!(GTE_LLM) }, &lights::raise(model));
    lights::unit(&mut lights);
    lights
}

/// [`set_env_lights`]' rig as GTE light / colour matrices + background colour.
static mut GTE_LLM: Mat3I16 = Mat3I16 { m: [[0, 2896, 2896], [0, -2896, -2896], [0, 0, 0]] };
static mut GTE_LCM: Mat3I16 = Mat3I16 { m: [[640, 0, 0], [640, 0, 0], [640, 0, 0]] };
static mut GTE_BK: Vec3I32 = Vec3I32 { x: 96 << 4, y: 96 << 4, z: 96 << 4 };

/// Load the env light rig into the GTE (LLM, LCM, BK). Nothing else in the
/// game touches those registers, but the room pass reloads them each frame
/// rather than trust it.
fn load_gte_lights() {
    unsafe {
        scene::load_light_matrix(&*core::ptr::addr_of!(GTE_LLM));
        scene::load_light_color_matrix(&*core::ptr::addr_of!(GTE_LCM));
        scene::load_background_color(GTE_BK);
    }
}

/// The env rig's light (0..255) on a world normal in Q12.
#[inline(never)]
#[optimize(size)]
fn light_of(normal: [i32; 3]) -> [u8; 3] {
    load_gte_lights();
    let [r, g, b, _] = light_one(normal[0] as u16 as u32 | (normal[1] as u32) << 16, normal[2] as u16 as u32).to_le_bytes();
    [r, g, b]
}

// Integer square root for the once-per-frame light normalization: the SDK's exact root. The Newton function this replaced
// aborted the guest at u32::MAX (x + 1 wrapped to 0, then n / 0); every other input is equal (checked over all 2^32 inputs).
use crate::fixed::isqrt_u32 as isqrt;

/// Relight a vertex normal (the colour bytes of a `TRI_LIT` tri are the signed
/// N64 normal) from the env rig: OoT's `ambient + sum(light * max(0, N.L))`,
/// as a 0..255 shade like [`lit`] returns for vertex-coloured tris. The consumer
/// rescales it: [`shade`] halves it for the GPU's `texel*colour/128` modulate on
/// textured tris, and flat tris use it directly as their Gouraud colour. (It used
/// to pre-halve here too, so lit geometry drew at half the N64's brightness:
/// title hill 16 vs the N64's 29 mean; see the texture parity notes.)
#[inline]
fn relight(n: &Color) -> u32 {
    let n = color_word(n);
    light_one(nrm_q12(n, 0) | (nrm_q12(n, 8) << 16), nrm_q12(n, 16))
}

/// [`relight`] for three normals in one NCT (lm=1, as there): the three shades, `0x00BBGGRR` each.
#[inline]
fn relight3(a: &Color, b: &Color, c: &Color) -> [u32; 3] {
    let q = |c: u8| {
        let v = c as i8 as i32;
        (v << 5) + (v >> 2)
    };
    let xy = |n: &Color| ((q(n.r) as u32) & 0xFFFF) | ((q(n.g) as u32) << 16);
    let z = |n: &Color| (q(n.b) as u32) & 0xFFFF;
    psx_gte::write_data!(0, xy(a));
    psx_gte::write_data!(1, z(a));
    psx_gte::write_data!(2, xy(b));
    psx_gte::write_data!(3, z(b));
    psx_gte::write_data!(4, xy(c));
    psx_gte::write_data!(5, z(c));
    #[cfg(target_arch = "mips")]
    unsafe {
        core::arch::asm!(".word 0", ".word 0x4AD80420", options(nostack, preserves_flags));
    }
    [psx_gte::read_data!(20), psx_gte::read_data!(21), psx_gte::read_data!(22)]
}

/// Apply the ambient tint to a flat RGB triple (the no-shade terrain's neutral
/// shade and flat-colour prims, which don't go through a vertex colour).
#[inline]
fn ambient_mul(c: (u8, u8, u8)) -> (u8, u8, u8) {
    let a = unsafe { AMBIENT_RGB };
    (
        ((c.0 as u16 * a.0 as u16) >> 8) as u8,
        ((c.1 as u16 * a.1 as u16) >> 8) as u8,
        ((c.2 as u16 * a.2 as u16) >> 8) as u8,
    )
}

/// Enable perspective depth fog toward `color`. `fog_near` is OoT's 0..1000 env
/// fog coefficient (1000 = no fog); `z_far` is the scene `zFar` (view-Z), also the
/// far-cull distance. Call once per frame before [`render`]; [`clear_fog`] off.
#[optimize(size)]
#[inline(never)] // two inlined copies in run_game
pub fn set_fog(color: (u8, u8, u8), fog_near: i32, z_far: i32) {
    let d = 1000 - fog_near; // fog band width on OoT's 0..1000 NDC scale
    unsafe {
        FOG_RGB = color;
        FOG_K = if d > 0 { (256 * 1000 * NEAR_Z) / d } else { 0 };
        // OoT's `gSPFogPosition(fogNear, 1000)` is linear in NDC z, which is
        // `(f+n)/(f-n) - 2fn/((f-n) z)`, not `1 - 2n/z`: the extra
        // `2n/(f-n)` reaches 100% fog exactly at zFar and pulls the whole ramp
        // nearer (Hyrule Field at fogNear 996: 57% at 4000 units, not 37%).
        FOG_OFS = if d > 0 && z_far > NEAR_Z {
            256 + (256 * 1000 * NEAR_Z) / (d * (z_far - NEAR_Z))
        } else {
            256
        };
        CULL_FAR = z_far; // OoT culls room entries fully beyond zFar (== fog far)
    }
    fog_lut_refresh();
}

/// Force a minimum fog blend for special presentation passes. Normal room fog is
/// perspective-only; the title field uses a small floor after the logo cut to
/// reproduce the N64's hazy, VI-softened near hillside.
pub fn set_fog_floor(min: i32) {
    unsafe { FOG_MIN = min.clamp(0, 256) };
    fog_lut_refresh();
}

/// The fog colour of the last [`set_fog`]: what a scene with no skybox shows behind its geometry.
pub fn fog_rgb() -> (u8, u8, u8) {
    unsafe { FOG_RGB }
}

/// Disable depth fog.
pub fn clear_fog() {
    unsafe {
        FOG_K = 0;
        FOG_MIN = 0;
        CULL_FAR = i32::MAX
    };
}

/// Blend `c` toward the active fog colour by perspective depth (`f = FOG_OFS -
/// K/z`), matching OoT's `gSPFogPosition`. No-op when fog off (`FOG_K == 0`) or
/// nearer than the fog start (where `f` clamps to 0). For FLAT (untextured)
/// colours, which the GPU draws as-is.
#[inline]
fn fog_apply(c: (u8, u8, u8), z: i32) -> (u8, u8, u8) {
    let target = unsafe { FOG_RGB };
    fog_mix(c, z, target)
}

/// Fog for a TEXTURED vertex colour (the GPU's `texel * colour / 128`
/// convention): mixes toward `fog * slot.fog_inv`, the colour at which the
/// texture's mean texel equals the fog colour, so a fully fogged surface washes
/// to the N64's flat fog colour instead of a fog-tinted texture (a green field
/// under a (140,120,110) haze read as dark green; the N64's is pale).
#[inline]
fn fog_apply_tex(c: (u8, u8, u8), z: i32, slots: &[TexSlot], key: Key) -> (u8, u8, u8) {
    // The factor first: most vertices sit nearer than the fog start (or fog is
    // off), and then the slot lookup and the target colour are never needed.
    let f = fog_f(z);
    if f == 0 {
        return c;
    }
    let inv = slots.get((key.hi & 0xFF) as usize).map(|s| s.fog_inv).unwrap_or([256; 3]);
    let fog = unsafe { FOG_RGB };
    let t = |f: u8, i: u16| (((f as i32) * ((i & 0x0FFF) as i32)) >> 8).min(255) as u8;
    fog_blend(c, f, (t(fog.0, inv[0]), t(fog.1, inv[1]), t(fog.2, inv[2])))
}

/// The fog factor `FOG_OFS - FOG_K / z` (clamped to `FOG_MIN..=256`) sampled
/// every 128 view-Z units, linearly interpolated between samples: one table
/// build per fog change instead of a divide per vertex.
const FOG_LUT_SHIFT: u32 = 7;
const FOG_LUT_LEN: usize = (0x10000 >> FOG_LUT_SHIFT) + 1;
static mut FOG_LUT: [u16; FOG_LUT_LEN] = [0; FOG_LUT_LEN];
static mut FOG_LUT_FOR: (i32, i32, i32) = (0, 0, -1);
/// Fog factor (of 256) from which a textured tri is fogged in two passes.
const FOG2_MIN_F: u16 = 32;
/// View depth where the fog factor first reaches [`FOG2_MIN_F`].
// Last depth through which both interpolation endpoints are known zero.
static mut CLEAR_THROUGH: i32 = i32::MAX;
static mut FOG2_Z: i32 = i32::MAX;

fn fog_lut_refresh() {
    unsafe {
        let key = (FOG_K, FOG_OFS, FOG_MIN);
        if FOG_LUT_FOR == key {
            return;
        }
        FOG_LUT_FOR = key;
        FOG2_Z = i32::MAX;
        CLEAR_THROUGH = i32::MAX;
        for i in 0..FOG_LUT_LEN {
            let z = (i as i32) << FOG_LUT_SHIFT;
            let f = if z <= 0 { FOG_MIN } else { FOG_OFS - FOG_K / z };
            FOG_LUT[i] = f.clamp(FOG_MIN, 256) as u16;
            if FOG_K != 0 && FOG_LUT[i] != 0 && CLEAR_THROUGH == i32::MAX {
                // Keep the entire interval leading up to the first nonzero sample.
                CLEAR_THROUGH = (z - (1 << FOG_LUT_SHIFT)).max(0);
            }
            if FOG_K != 0 && FOG_LUT[i] >= FOG2_MIN_F && FOG2_Z == i32::MAX {
                FOG2_Z = z;
            }
        }
    }
}

/// Fog factor at view depth `z`, 0 (none) ..= 256 (full); 0 when fog is off.
#[inline(always)]
fn fog_f(z: i32) -> i32 {
    unsafe {
        if FOG_K == 0 || z <= CLEAR_THROUGH {
            return 0;
        }
        let z = z.min(0xFFFF);
        let i = (z >> FOG_LUT_SHIFT) as usize;
        let (a, b) = (FOG_LUT[i] as i32, FOG_LUT[(i + 1).min(FOG_LUT_LEN - 1)] as i32);
        a + (((b - a) * (z & ((1 << FOG_LUT_SHIFT) - 1))) >> FOG_LUT_SHIFT)
    }
}

#[inline]
fn fog_mix(c: (u8, u8, u8), z: i32, target: (u8, u8, u8)) -> (u8, u8, u8) {
    let f = fog_f(z);
    if f == 0 {
        return c;
    }
    fog_blend(c, f, target)
}

const EMPTY_TEX: TriTexturedGouraud = TriTexturedGouraud {
    tag: 0,
    tex_window: 0,
    color0_cmd: 0,
    v0: 0,
    uv0_clut: 0,
    color1: 0,
    v1: 0,
    uv1_tpage: 0,
    color2: 0,
    v2: 0,
    uv2: 0,
};
const EMPTY_FLAT: TriGouraud = TriGouraud {
    tag: 0,
    color0_cmd: 0,
    v0: 0,
    color1: 0,
    v1: 0,
    color2: 0,
    v2: 0,
};

// Render arenas in `.bss` (stable addresses for the DMA walker). `submit()` is
// blocking, so a single un-double-buffered arena is safe.
static mut OT: OrderingTable<OT_LEN> = OrderingTable::new();

/// Link a packet into the ordering table at depth `z` (clamped to the table).
///
/// # Safety
/// `packet` is one of the static packet arenas below: it stays live and
/// untouched until the frame's walk finishes (`submit()` blocks, or
/// `flush_wait` waits for the async walk before the arenas are rewritten).
#[inline(always)]
unsafe fn ot_add<P>(z: usize, packet: &mut P, words: u8) {
    unsafe {
        (*core::ptr::addr_of_mut!(OT))
            .resume_frame()
            .add_raw(z, (packet as *mut P).cast::<u32>(), words)
    };
}
/// The sky gradient behind the scene ([`set_sky`]) and whether this frame shows it.
static mut SKY: ([TriGouraud; 4], bool) = ([EMPTY_FLAT; 4], false);

/// Draw `sky` behind this frame's scene. Call it before the frame's [`begin`]; the previous frame's walk has finished.
#[inline(always)]
pub fn set_sky(sky: [TriGouraud; 4]) {
    // SAFETY: single-threaded; the GPU no longer reads the packets.
    unsafe { SKY = (sky, true) }
}

/// Link a raw packet into slot 0, which no scene packet uses (every depth clamps to 1 or more): walked after the whole
/// scene, for draws that read the finished picture (`hud::queue_textbox_darken`).
///
/// # Safety
/// `packet` is a tag word and `words` payload words that stay live and untouched until the frame's walk has finished;
/// the table is not walking.
pub unsafe fn ot_add_last(packet: *mut u32, words: u8) {
    unsafe { (*core::ptr::addr_of_mut!(OT)).resume_frame().add_raw(0, packet, words) };
}
static mut PRIMS_TEX: [TriTexturedGouraud; MAX_TEX_PRIMS] = [EMPTY_TEX; MAX_TEX_PRIMS];
#[cfg(feature = "pausemem")]
const _: () = {
    use crate::pause_memory as p;
    assert!(core::mem::size_of::<TriTexturedGouraud>() == p::PACKET_WORDS * 4);
    assert!(POOL_TEX_PRIMS == p::POOL && MAX_SKEL_TEX_PRIMS >= p::PORTRAIT);
};

/// The caller has waited for any outstanding DMA and will draw only the pause
/// portrait before releasing this storage. Invalidate any retained proxy OT:
/// both its snapshot and its primitives may be overwritten here.
#[cfg(feature = "pausemem")]
#[inline(always)]
pub fn pause_background() -> *mut u32 {
    // SAFETY: the game uses the packet pool on the main thread only.
    unsafe { RETAINED.valid = false };
    core::ptr::addr_of_mut!(PRIMS_TEX).cast()
}

/// After begin(), keep skel_tex's downward allocation above the frozen words.
#[cfg(feature = "pausemem")]
#[inline(always)]
pub fn reserve_pause_background() {
    // SAFETY: only the portrait renderer uses the OT during the pause.
    unsafe { PRIM_COUNT.tex = crate::pause_memory::PACKETS };
}
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
static mut PRIMS_FLAT: [TriGouraud; MAX_FLAT_PRIMS] = [EMPTY_FLAT; MAX_FLAT_PRIMS];
/// Per-chunk projected vertices for the room path: each chunk vertex's exact
/// screen position / depth / near flag, computed ONCE per chunk (the saturated,
/// far off-screen vertices of big floor tris need a software re-projection,
/// which used to be redone for every tri sharing them).
static mut MV_SCRATCH: DrawScratch = DrawScratch {
    room: RoomScratch { corners: [EMPTY_MV; 3], probe: EMPTY_MV, hot: [HotVert { scr: 0, w: 0 }; MAX_CHUNK_VERTS + 2],
        made: [EMPTY_MV; MADE], leaves: [Leaf3 { v: [core::ptr::null(); 3], lod: 0, words: [0; 3] }; LEAVES],
        parts: [Part { v: [core::ptr::null(); 3], state: 0 }; PARTS] },
};
/// Where [`render_chunk`] keeps the emitters' [`Ctx`]: scratchpad bytes 512..640, above the hot vertices, so every
/// field load of it in the emitters takes one cycle.
const CTX_SP: usize = 512;
const _: () = assert!(core::mem::size_of::<Ctx>() <= 128 && core::mem::align_of::<Ctx>() <= 8);
/// The scratchpad stack of the room pass and the collision tests: bytes 640..1024 (364 of frames), above the hot vertices
/// and the context. Only frames live there, so any code may run on it.
pub(crate) type ROOM_STACK = psx_rt::scratchpad::ScratchpadStack<640, 1024>;
const _: () = psx_rt::scratchpad::assert_disjoint(&[
    psx_rt::scratchpad::Region::new(0, CTX_SP),
    psx_rt::scratchpad::Region::new(CTX_SP, CTX_SP + 128),
    ROOM_STACK::REGION,
]);

// ── Near-plane + guard-band clipping ─────────────────────────────────────────

/// Software-projection focal length: must equal whatever was passed to
/// `scene::set_projection_plane` this frame. Used to re-project near-clipped
/// vertices, so it has to track the per-frame fov (the title/cutscene vary it).
/// Set via [`set_proj_h`] alongside `scene::set_projection_plane`.
static mut SOFT_PROJ_H: i32 = 180;

/// Keep the software near-clip re-projection in step with the GTE projection
/// plane (call with the same `h` you pass to `scene::set_projection_plane`).
/// The projection plane the frame draws with ([`set_proj_h`]). Out of line: the scene images read it through this call.
#[inline(never)]
pub fn proj_h() -> i32 {
    unsafe { SOFT_PROJ_H }
}

pub fn set_proj_h(h: i32) {
    unsafe {
        if SOFT_PROJ_H != h || FRUST_LX == 0 {
            // Side-plane normals (h, 0, OFX) and (0, h, OFY) have these lengths;
            // the sphere test compares plane distances against `r * len`.
            FRUST_LX = isqrt((h * h + OFX * OFX) as u32) as i32;
            FRUST_LY = isqrt((h * h + OFY * OFY) as u32) as i32;
        }
        SOFT_PROJ_H = h;
    }
}

/// Lengths of the left/right (`LX`) and top/bottom (`LY`) frustum plane normals.
static mut FRUST_LX: i32 = 0;
static mut FRUST_LY: i32 = 0;

/// Chunk culling mode: [`CULL_EXACT`] is what ships; the others exist so the
/// culling tour can render the same view three ways and diff the frames.
pub const CULL_EXACT: u8 = 0;
/// Only the far (fog) cull: the reference nothing visible may differ from.
pub const CULL_NONE: u8 = 1;
/// The pre-2026-10-09 test (projected centre +- projected radius).
pub const CULL_LEGACY: u8 = 2;
static mut CULL_MODE: u8 = CULL_EXACT;

/// Select the chunk culling mode (capture tours only).
pub fn set_cull_mode(m: u8) {
    unsafe { CULL_MODE = m };
}
/// Screen-centre offsets, matching `scene::set_screen_offset(160<<16, 120<<16)`.
const OFX: i32 = 160;
const OFY: i32 = 120;
/// View-space near plane. Vertices nearer than this are clipped away; set a
/// little in front of the eye so the perspective divide stays well-defined.
const NEAR_Z: i32 = 10;
/// Guard band: oversized primitives are clipped into this screen rectangle so no
/// edge ever spans the GPU's 1023px (H) / 511px (V) limit. Centred on the
/// screen (160,120), just inside the limit on each axis.
const GX0: i32 = -350;
const GX1: i32 = 670;
const GY0: i32 = -130;
const GY1: i32 = 370;

// ── Affine-warp subdivision ──────────────────────────────────────────────────
//
// The PS1 maps textures affinely (no perspective correction), so a tri edge that
// spans a wide depth range smears its texture: at the screen midpoint of an edge
// with end depths z0 < z1 the GPU samples the texel of parameter t = 1/2 where
// the correct one is t = z0/(z0+z1). In screen terms that error is
//
//     err_px ~= L * (z1 - z0) / (2 * (z1 + z0))        (L = edge length, px)
//
// which is what the eye reads as texture swim when the camera moves. Each split
// puts the new vertex at the point of the edge that projects to its SCREEN
// midpoint: model parameter t = z0 / (z0 + z1), depth 2*z0*z1 / (z0 + z1) (the
// harmonic mean). That halves L on both halves and splits the depth ratio
// evenly on screen, so the error drops ~2.5x per level however deep the edge.
// Splitting at the MODEL midpoint (the earlier rule) does not: on a deep edge
// (z1 >> z0) the model midpoint sits at z1/2, which projects next to the far
// end, so the near half keeps ~all of L and ~all of the error (the title's
// foreground grass tri spans z 194..1814 and kept a 390px worst / 130px mean
// error after two levels; the harmonic split gets it under 4px in five).
//
// The split is decided PER EDGE from the two endpoints only (symmetric in the
// endpoints), and the split point is formed in model space in a canonical
// endpoint order and projected by the GTE like any other vertex, so the two
// tris sharing an edge always agree on whether and where it splits: no
// T-junctions, hence no 1px cracks along subdivision edges. The earliest scheme
// split whole tris at view-space midpoints re-projected in software (a Q12
// reciprocal, so its corners landed up to ~1px away from the GTE-projected
// corners of the unsplit neighbour), and only textured tris, which left a
// dotted seam of backdrop pixels along every subdivided edge.
//
// `subdiv` (the caller's max recursion depth) bounds the cost; the criterion is
// otherwise self-limiting: far edges are short, face-on edges have no depth
// spread, so only near, grazing geometry (floors) actually splits.

/// Split an edge whose affine texel error exceeds this many screen pixels.
///
/// The value trades frame rate against texture swim: a larger tolerance splits
/// fewer edges, so fewer triangles and more frames per second, at the price of
/// more affine texture swim (bent stripes, shifted detail) on large near
/// floors and walls. Measured on the five OoT windows, 8 instead of 3 costs
/// nothing in game state and gains 15 to 25 percent of render cycles.
///
/// 8 was chosen on 2026-11-10 from the subdivision sweep (the earlier
/// value was 3). When this changes, re-collect the PGO profile (pgo/README.md,
/// the profile is keyed by line offsets of this render path) and re-run the
/// full OoT gate set before landing.
const WARP_PX: i32 = 8;
/// Never split an edge shorter than this on screen, whatever its depth spread.
const SPLIT_MIN_PX: i32 = 12;
/// A tri's flag: it is blended with what is behind it ([`TRI_MODE_XLU`] and [`TRI_MODE_DECB`]).
const TRI_BLENDS: u8 = 1;
const _: () = assert!(TRI_MODE_XLU & TRI_MODE_DECB == TRI_BLENDS && crate::prm::TRI_MODE_DEC & TRI_BLENDS == 0);
/// Per-frame cap on split-generated extra triangles (safety valve; the
/// criterion normally stays well under it). When it runs out the remaining tris
/// draw unsplit, which can reintroduce cracks, so it is sized generously.
const SUBDIV_BUDGET: u16 = 4000;

/// A projected vertex with true (unclamped) screen coords, carried through the
/// 2D guard-band clip and into the emitter.
#[derive(Clone, Copy)]
struct SVert {
    x: i32,
    y: i32,
    z: i32,
    rgb: (i32, i32, i32),
    uv: (i32, i32),
    /// Cached final colour (`FIN_VALID | packed rgb`) for an original vertex;
    /// 0 for a vertex the clipper made, which is coloured from `rgb` + depth.
    fin: u32,
}

/// `SVert::fin` flag: the low 24 bits hold a valid packed colour.
const FIN_VALID: u32 = 1 << 31;

/// A subdivision vertex: model-space position (so edge midpoints can be formed
/// exactly and re-projected through the GTE), its GTE projection, and the
/// attributes that interpolate at a split. The raw shade (`rgb`) and the final
/// GPU colour (`fin`) are cached per vertex under the tri material `key` they
/// were computed for (see [`color_key`]), so a vertex shared by six tris is lit,
/// shaded, tinted and fogged once instead of once per tri corner.
/// `repr(C)` in this order: the words first, then `oc` and `behind` side by side at an even offset, so phase A of
/// [`render_chunk`] reads both as one halfword ([`MVert::ocb`]).
#[derive(Clone, Copy)]
#[repr(C)]
struct MVert {
    /// [`color_key`] `rgb`/`fin` were computed for; [`NO_KEY`] = not yet.
    key: Key,
    /// The same texel coords in 12.4 fixed point (split points fall at fractional texels, and
    /// rounding each level to whole texels shifted the texture by up to half a magnified texel per
    /// sub-tri boundary), with half a texel added so a plain `>> 4` rounds: U in bits 0..15, V in
    /// bits 16..31. One word, so [`tri_is_wide`] reads three of them.
    uvq: u32,
    /// Final GPU colour for `key` (shade + prim + tint + fog at `sz`), packed like [`pack_color`]: the
    /// emitters load one word instead of three bytes per vertex.
    fin: u32,
    /// True screen coords (unclamped); meaningless when `behind`. Every decision
    /// (split, cull, cut side) reads these.
    sx: i32,
    sy: i32,
    /// View-space depth (>= `NEAR_Z` unless `behind`).
    sz: i32,
    /// The raster position packed as the GPU vertex word, `pack_vertex(sx + dx, sy + dy)`, set by every
    /// producer of a projected vertex ([`room_vertex`], [`new_vertex`], [`screen_cut`]): the leaf emitter
    /// reads one word instead of four fields.
    scr: u32,
    p: [i16; 3],
    /// Texel coords as packed (u8 with the +128 bias; see `uvq`).
    uv: [u8; 2],
    /// Screen + guard-band outcode (`OC_*`); 0 when `behind`.
    oc: u8,
    /// Behind the near plane: no valid projection, the tri needs near clipping.
    // Written as 0 or 1 by projection. Other draw phases can leave any
    // byte here, so even before projection the storage must admit all bits.
    behind: u8,
    /// Raster offset added to `sx`/`sy` only when the vertex is drawn: a screen-cut
    /// vertex is moved onto its edge's screen line (see `screen_cut`), which must
    /// not change what the two tris sharing that edge decide. 0 everywhere else.
    dx: i8,
    dy: i8,
    /// Screen planes this vertex's RASTER position lies exactly on (bit `k` = plane `k` of [`SCREEN_PLANES`]: 0 left,
    /// 1 right, 2 top, 3 bottom): set by [`screen_cut`] and inherited by split vertices of an edge between two such
    /// vertices, so a polygon's boundary along a screen edge stays on it (see [`snap_planes`]). 0 for every other vertex
    /// ([`room_corners`] clears it with the shade).
    edge: u8,
    /// Raw lit shade (relit normal, or the ambient-tinted vertex colour).
    rgb: [u8; 3],
}

const EMPTY_MV: MVert = MVert {
    p: [0; 3],
    oc: 0,
    behind: 1,
    rgb: [0; 3],
    uv: [0; 2],
    uvq: 0,
    fin: 0,
    key: NO_KEY,
    sx: 0,
    sy: 0,
    dx: 0,
    dy: 0,
    edge: 0,
    sz: 0,
    scr: 0,
};

const _: () = assert!(
    core::mem::size_of::<MVert>() == 48
        && core::mem::offset_of!(MVert, oc) % 2 == 0
        && core::mem::offset_of!(MVert, behind) == core::mem::offset_of!(MVert, oc) + 1
        && core::mem::offset_of!(MVert, uv) % 2 == 0
);

impl MVert {
    /// `uv` from one halfword load.
    #[inline(always)]
    fn uv_word(&self) -> u32 {
        // SAFETY: `uv` is two bytes at an even offset of the 4-aligned struct (asserted above).
        let w = unsafe { *(self.uv.as_ptr() as *const u16) };
        w as u32
    }
    /// Words 8 (`p[0]`, `p[1]`), 9 (`p[2]`, `uv`), 10 (`oc`, `behind`, `dx`, `dy`) and 11 (`edge`, `rgb`), each in one access.
    #[inline(always)]
    fn word<const N: usize>(&self) -> u32 {
        const { assert!(N < 12 && core::mem::offset_of!(MVert, p) == 32 && core::mem::offset_of!(MVert, edge) == 44) };
        // SAFETY: twelve words, 4-aligned, `repr(C)` without padding.
        unsafe { *(self as *const Self as *const u32).add(N) }
    }
    #[inline(always)]
    fn set_word<const N: usize>(&mut self, w: u32) {
        const { assert!(N < 12) };
        // SAFETY: as above; every field admits any bits (`Key` is two words, the rest integers).
        unsafe { *(self as *mut Self as *mut u32).add(N) = w }
    }
    /// `oc | behind << 8`, one halfword load.
    #[inline(always)]
    fn ocb(&self) -> u32 {
        // SAFETY: `oc` and `behind` are adjacent bytes at an even offset of the 4-aligned struct (asserted above).
        unsafe { *(core::ptr::addr_of!(self.oc) as *const u16) as u32 }
    }
    /// The vertex's texel coordinates for a leaf (U | V << 16), rounded from the 12.4 value. For a vertex whose
    /// coordinates fit 8 bits this is exactly the stored `uv`; a wide vertex's carry the extra bits
    /// ([`wide_words`] brings them back into 8).
    #[inline(always)]
    fn texel(&self) -> u32 {
        self.uvq >> 4 & 0x0FFF_0FFF
    }
}

/// Does a tri need the wide path: its corners' texels do not all lie in the same 256-texel block
/// on both axes (a halfword of `uvq` shifted down 12 is the block). Inside one block the stored
/// `uv` (the texel's low 8 bits) are the true coordinates up to a multiple of 256, which every
/// texture window period divides, so the plain path draws it exactly.
#[inline(always)]
fn tri_is_wide(a: &MVert, b: &MVert, c: &MVert) -> bool {
    ((a.uvq ^ b.uvq) | (b.uvq ^ c.uvq)) & 0xF000_F000 != 0
}

// ── Per-vertex outcodes + colour cache ───────────────────────────────────────

/// Outcode bits: beyond a screen edge (a tri with all three vertices beyond the
/// same edge covers no pixel) and beyond a guard-band edge (needs clipping).
const OC_L: u8 = 1;
const OC_R: u8 = 2;
const OC_T: u8 = 4;
const OC_B: u8 = 8;
const OC_SCREEN: u8 = OC_L | OC_R | OC_T | OC_B;
const OC_GUARD: u8 = 0xF0;

/// Outcode of a projected (in-front) vertex.
#[inline(always)]
fn screen_bits(x: i32, y: i32) -> u8 {
    ((x < 0) as u8)
        | (((x >= SCR_W) as u8) << 1)
        | (((y < 0) as u8) << 2)
        | (((y >= SCR_H) as u8) << 3)
}

#[inline]
fn outcode_xy(x: i32, y: i32) -> u8 {
    screen_bits(x, y)
        | (((x < GX0) as u8) << 4)
        | (((x > GX1) as u8) << 5)
        | (((y < GY0) as u8) << 6)
        | (((y > GY1) as u8) << 7)
}

/// Only for [`mv_finish`] after rejecting saturated projections. Both axes are
/// in -1022..=1022. Inside the guard band only the four screen bits matter.
#[inline(always)]
fn projected_outcode(x: i32, y: i32) -> u8 {
    if ((x - GX0) as u32 <= (GX1 - GX0) as u32) & ((y - GY0) as u32 <= (GY1 - GY0) as u32) {
        screen_bits(x, y)
    } else {
        outside_guard(x, y)
    }
}

#[cold]
#[inline(never)]
fn outside_guard(x: i32, y: i32) -> u8 {
    outcode_xy(x, y)
}

#[cfg(test)]
#[test]
fn projected_outcode_matches_every_unsaturated_gte_pair() {
    for y in -1022..=1022 {
        for x in -1022..=1022 {
            assert_eq!(projected_outcode(x, y), outcode_xy(x, y), "({x}, {y})");
        }
    }
}

/// Screen-edge outcode (`OC_SCREEN` bits only) of a view-space point, valid at
/// any depth: the side planes through the eye, in the same sense as
/// [`outcode_xy`] (a point with projected `x < 0` or `x >= SCR_W` is outside).
#[inline]
fn view_outcode(x: i32, y: i32, z: i32, h: i32) -> u8 {
    ((x * h + OFX * z < 0) as u8)
        | (((SCR_W - OFX) * z - x * h <= 0) as u8) << 1
        | (((y * h + OFY * z < 0) as u8) << 2)
        | (((SCR_H - OFY) * z - y * h <= 0) as u8) << 3
}

/// The material key as two words: `lo` is the tri's masked colour word plus the two flag bits below,
/// `hi` the texture id (bits 0..7) and [`KEY_ACTOR_UNLIT`]. Pure bit packing, compared for equality.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    lo: u32,
    hi: u32,
}
/// No colour cached yet (no real key has all of bits 0..7 of `lo` set).
const NO_KEY: Key = Key { lo: u32::MAX, hi: u32::MAX };
/// Key bit (`lo`): the tri draws textured (else flat-shaded).
const KEY_TEX: u32 = 1 << 6;
/// Key bit: an opaque, non-cutout textured tri, fogged in two passes (see
/// [`fog_overlay`]): its own colour fades toward black by the fog factor and
/// an additive Gouraud tri adds `fog * f` on top.
const KEY_FOG2: u32 = 1 << 7;
/// This model's no-shade combiner is TEXEL0 * PRIMITIVE; it must not inherit
/// the room terrain's ambient factor baked into its no-shade fallback.
/// Key bit (`hi`).
const KEY_ACTOR_UNLIT: u32 = 1 << 8;
// `hi` bits 0..7 hold the texture id (textured tris only): the depth fog target
// depends on the texture (`TexSlot::fog_inv`).

/// Everything the final vertex colour depends on besides the vertex itself:
/// the tri's shade flags, whether it draws textured, and its prim colour.
#[inline]
/// Fog this textured tri in two passes? Opaque and decal tris without
/// see-through texels, while two-pass fog is on.
#[inline]
fn fog2(t: &Tri, use_tex: bool) -> bool {
    cfg!(feature = "fog2pass") && use_tex && unsafe { FOG_TWO_PASS && FOG_K != 0 } && t.mode() != TRI_MODE_XLU && t.flags & TRI_CUTOUT == 0
}

/// Two-pass textured fog on/off (off by default; feature `fog2pass`).
static mut FOG_TWO_PASS: bool = false;

/// Turn two-pass textured fog on or off (off = the single-pass `fog_inv` wash).
#[allow(dead_code)]
pub fn set_fog_two_pass(on: bool) {
    unsafe { FOG_TWO_PASS = on };
}

/// The additive fog tri drawn over a two-pass-fogged textured tri: same screen
/// vertices, Gouraud colour `fog * f(z)` per vertex, `B + F` blending (a GP0
/// E1 draw mode in the packet selects it; the next textured packet's own tpage
/// word restores its mode). Inserted before the textured tri in the same OT
/// slot so it draws after it.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
struct FogTri {
    tag: u32,
    draw_mode: u32,
    color0_cmd: u32,
    v0: u32,
    color1: u32,
    v1: u32,
    color2: u32,
    v2: u32,
}

impl FogTri {
    const WORDS: u8 = 7;
}

/// Only the `fog2pass` build carries the arena: without the feature two-pass
/// fog is never switched on, and the space is the title build's RAM headroom.
#[cfg(feature = "fog2pass")]
const MAX_FOG_PRIMS: usize = 1792;
#[cfg(not(feature = "fog2pass"))]
const MAX_FOG_PRIMS: usize = 1;
static mut PRIMS_FOG: [FogTri; MAX_FOG_PRIMS] =
    [FogTri { tag: 0, draw_mode: 0, color0_cmd: 0, v0: 0, color1: 0, v1: 0, color2: 0, v2: 0 }; MAX_FOG_PRIMS];
static mut FOG_COUNT: usize = 0;

/// Queue the additive fog tri for screen vertices `s` at depths `z` into OT
/// slot `otz` (no-op when none of the three is fogged). Returns false when the
/// arena is full.
#[inline]
fn fog_overlay(otz: usize, s: &[(i16, i16); 3], z: [i32; 3]) -> bool {
    let f = [fog_f(z[0]), fog_f(z[1]), fog_f(z[2])];
    if f[0] | f[1] | f[2] == 0 {
        return true;
    }
    unsafe {
        let n = FOG_COUNT;
        if n >= MAX_FOG_PRIMS {
            return false;
        }
        let fog = FOG_RGB;
        let col = |f: i32| {
            pack_color((
                ((fog.0 as i32 * f) >> 8) as u8,
                ((fog.1 as i32 * f) >> 8) as u8,
                ((fog.2 as i32 * f) >> 8) as u8,
            ))
        };
        PRIMS_FOG[n] = FogTri {
            tag: 0,
            draw_mode: FOG_DRAW_MODE,
            // GP0 0x32: Gouraud triangle, semi-transparent.
            color0_cmd: 0x3200_0000 | col(f[0]),
            v0: pack_vertex(s[0].0, s[0].1),
            color1: col(f[1]),
            v1: pack_vertex(s[1].0, s[1].1),
            color2: col(f[2]),
            v2: pack_vertex(s[2].0, s[2].1),
        };
        ot_add(otz, &mut PRIMS_FOG[n], FogTri::WORDS);
        FOG_COUNT = n + 1;
    }
    true
}

/// GP0 E1 for the fog overlay: blend mode `B + F`, drawing to the display area.
const FOG_DRAW_MODE: u32 = psx_gpu::material::TextureMaterial::new(0, 0)
    .with_blend_mode(BlendMode::Add)
    .draw_mode_word();

fn color_key(t: &Tri, use_tex: bool, fog2: bool, actor: bool) -> Key {
    Key {
        lo: (t.color_word() & (0xFFFF_FF00 | (TRI_FLAT_COLOR | TRI_NO_SHADE | TRI_LIT) as u32))
            | ((use_tex as u32) << 6)
            | ((fog2 as u32) << 7),
        hi: (if use_tex { t.tex_id as u32 } else { 0 })
            | (if actor && use_tex && t.flags & TRI_NO_SHADE != 0 { KEY_ACTOR_UNLIT } else { 0 }),
    }
}

/// The GPU vertex colour for raw shade `rgb` under material `key` at depth `z`:
/// textured tris fold the prim colour and pre-halve for the `texel*colour/128`
/// modulate (or draw neutral when the combiner ignored SHADE); flat tris use the
/// prim colour or the shade directly. Then the model tint and the depth fog.
///
/// The two-pass arm calls this function once more, so it exists only in a `fog2pass` build (the only build that
/// ever sets [`KEY_FOG2`]): the SDK's scratchpad stack gate refuses a call tree with a cycle, and the shipping
/// build must pass it. The `fog2pass` build is a measurement build and is not gated. The attribute shares the
/// `if`'s line so that the lines of this function keep their offsets (the sample profile is keyed by them).
#[inline(never)] #[optimize(size)] fn final_color(word: u32, key: Key, z: i32, slots: &[TexSlot]) -> u32 {
    let [r, g, b, _] = word.to_le_bytes();
    let rgb = [r, g, b];
    #[cfg(feature = "fog2pass")] if key.lo & KEY_FOG2 != 0 {
        // Two-pass fog: the texel modulate fades toward black by f; the
        // additive overlay brings `fog * f` back (N64: lerp(texel*shade, fog, f)).
        let c = final_rgb(rgb, Key { lo: key.lo & !KEY_FOG2, hi: key.hi }, 0, slots);
        return pack_color(fog_mix(c, z, (0, 0, 0)));
    }
    let flags = key.lo as u8;
    // Textured tris fog toward the texture's own target (see `fog_apply_tex`).
    // Dominant case (textured, shaded, white prim): the shade just halves.
    if key.lo & (KEY_TEX | (TRI_NO_SHADE as u32) | 0xFFFF_FF00) == KEY_TEX | 0xFFFF_FF00 {
        let tint = unsafe { MODEL_TINT };
        // The GTE already returned packed RGB. A zero fog interval needs no texture lookup.
        if tint == 0x80_8080 && z <= unsafe { CLEAR_THROUGH } {
            return room_color::half_word(word);
        }
        return pack_color(fog_apply_tex(room_color::white_shade(rgb, tint), z, slots, key));
    }
    let prim = ((key.lo >> 8) as u8, (key.lo >> 16) as u8, (key.lo >> 24) as u8);
    let c = if key.lo & KEY_TEX != 0 {
        if flags & TRI_NO_SHADE != 0 {
            // Neutral shade (texel*128/128 = full texture), tinted by the ambient
            // so the two-texture terrain darkens at dusk/night like lit tris do.
            let n = if key.hi & KEY_ACTOR_UNLIT != 0 {
                model_tint((128, 128, 128))
            } else {
                model_tint(ambient_mul((128, 128, 128)))
            };
            if prim == (255, 255, 255) {
                n
            } else {
                // The cook scales the prim of a translucent tri below 50% alpha
                // (the water): the neutral shade follows it.
                let m = |s: u8, p: u8| ((s as u16 * p as u16) / 255) as u8;
                (m(n.0, prim.0), m(n.1, prim.1), m(n.2, prim.2))
            }
        } else {
            model_tint(shade_rgb((rgb[0] as i32, rgb[1] as i32, rgb[2] as i32), prim))
        }
    } else if flags & TRI_FLAT_COLOR != 0 {
        if flags & TRI_FLAT_SHADED != 0 {
            let mul = |s: u8, p: u8| ((s as u16 * p as u16) / 255) as u8;
            model_tint((mul(rgb[0], prim.0), mul(rgb[1], prim.1), mul(rgb[2], prim.2)))
        } else {
            model_tint(ambient_mul(prim))
        }
    } else {
        model_tint((rgb[0], rgb[1], rgb[2]))
    };
    pack_color(if key.lo & KEY_TEX != 0 {
        fog_apply_tex(c, z, slots, key)
    } else {
        fog_apply(c, z)
    })
}

#[inline(always)]
fn final_rgb(rgb: [u8; 3], key: Key, z: i32, slots: &[TexSlot]) -> (u8, u8, u8) {
    let [r, g, b, _] = final_color(u32::from_le_bytes([rgb[0], rgb[1], rgb[2], 0]), key, z, slots).to_le_bytes();
    (r, g, b)
}
const EMPTY_SV: SVert = SVert {
    x: 0,
    y: 0,
    z: 0,
    rgb: (0, 0, 0),
    uv: (0, 0),
    fin: 0,
};

// Keep tallying emitted primitives and budget failures in every build.
// The rejection and subdivision totals are read only by diagnostics.
const TRACE_ROOM: bool = cfg!(any(not(target_arch = "mips"), feature = "emulator-telemetry", feature = "splitlog"));

/// Per-frame counters for tty debugging / parity with the old prototype.
#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub textured: u16,
    pub flat: u16,
    pub near: u16,
    pub back: u16,
    pub budget: u16,
    pub chunks: u16,
    pub chunk_near: u16,
    pub chunk_far: u16,
    pub chunk_screen: u16,
    /// Extra triangles generated by the affine-warp subdivision.
    pub split: u16,
    /// Triangles dropped as wholly off-screen.
    pub offscreen: u16,
    /// Triangles that crossed the near plane (cut in model space).
    pub near_clip: u16,
    /// Triangles that crossed a screen edge (cut in model space).
    pub screen_clip: u16,
    /// Telemetry: chunks drawn that emitted no primitive, and the vertices
    /// projected for them / for all drawn chunks.
    pub chunks_empty: u16,
    pub verts_empty: u32,
    pub verts: u32,
}

/// Per-call render context threaded through the tri emitters (one pointer
/// instead of several arguments per call: the leaves recurse a few levels deep
/// and MIPS passes only four arguments in registers).
struct Ctx<'a> {
    slots: &'a [TexSlot],
    actor: bool,
    /// How many of the made vertices are in the scratchpad ([`FAST`], or 0 while the hot vertices are there).
    fast: u16,
    bg_proxy: bool,
    cull: bool,
    /// Depth-sort key: far vertex (room mesh) or average (entities), see `DEPTH_ORDER`.
    order: Order,
    ot_shift: u32,
    /// The source triangle being emitted (flags, texture, prim colour).
    tri: Tri,
    /// Remaining subdivision levels for the current (sub)triangle.
    depth: u8,
    /// The current tri is fogged in two passes (see [`KEY_FOG2`]).
    fog2: bool,
    /// Some vertex of the chunk carries coordinate bits past 8, so its tris are tested with
    /// [`tri_is_wide`].
    chunk_wide: bool,
    /// The leaf being emitted comes from a wide tri: its texel coordinates are the true ones
    /// (`MVert::texel`), brought into 8 bits at mip level `wide_lod` ([`wide_prepare`]) and packed
    /// again from its own corners. Only a leaf that needs guard-band clipping goes this way;
    /// [`leaf`] decides for itself whether a tri inside the guard band is wide.
    wide: bool,
    wide_lod: u8,
    /// Set by [`wide_resolve`] when the wide tri it was handed does not fit 8 bits at its mip
    /// level and may be cut (it drew nothing): the edge to cut (a split mask), else 0.
    wide_cut: u8,
    /// The U|V words [`wide_resolve`] chose for the wide tri being emitted.
    wide_words: [u32; 3],
    mat: MatCache,
    /// The material of the last triangle drawn, and with it the fog target the GTE's far colour holds.
    m: Material<'a>,
    /// Vertices and leaves in use in [`RoomScratch`].
    made: u16,
    leaves: u16,
    /// The triangle [`subdivide`] is at, one-cycle loads here.
    part: Part,
    c: &'a mut Counts,
    /// The room's textured cap this draw: the shared pool less the skeletons' packets at its top.
    tex_cap: usize,
    st: &'a mut Stats,
}

/// Does the scratchpad's [`Ctx`] serve the next chunk too?
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Kept {
    No,
    /// The room pass is drawing: it will once a chunk has set it up.
    Room,
    Drawn,
}
static mut KEPT: Kept = Kept::No;
/// The haze of the chunk that set it up.
static mut KEPT_HAZE: u32 = 0;

/// The last textured material packed, keyed by `(tex slot, lod, blend)`.
/// Consecutive tris almost always share it, so the four invariant packet words
/// (texture window, command, CLUT, tpage) are copied only at a change.
#[derive(Clone, Copy)]
struct MatCache {
    key: usize,
    words: [u32; 4],
}

const MAT_NONE: MatCache = MatCache {
    key: usize::MAX,
    words: [0; 4],
};

impl MatCache {
    /// Keep the blend bits in place. Only resolve the draw mode on a miss,
    /// since the cache lasts one chunk with a fixed additive and haze state.
    #[inline]
    fn get(&mut self, slot: &TexSlot, flags: u8) -> &MatCache {
        // Every lookup in a chunk uses a single fixed slice. Distinct
        // resolved slots (including mips) in that slice differ within
        // the low address bits, even across a 16 MiB boundary. The high
        // byte therefore has room to mix in the three blend bits. The
        // low bit stays zero, distinct from the empty sentinel.
        const { assert!(core::mem::align_of::<TexSlot>() >= 2); }
        const { assert!(256 * core::mem::size_of::<TexSlot>() < (1usize << 24)); }
        let draw = flags & (crate::prm::TRI_MODE_MASK | TRI_DECAL_SUB);
        let key = core::ptr::from_ref(slot).addr() ^ ((draw as usize) << (usize::BITS - 8));
        if self.key != key {
            self.fill(key, slot, flags);
        }
        self
    }

    /// Skeleton texture slots and haze stay fixed, but a limb under water uses Average.
    /// Cache only a *valid* slot. A miss that cannot draw uses the existing
    /// Gouraud fallback and leaves the previous material available.
    #[inline(always)]
    fn skeleton(&mut self, slots: &[TexSlot], tex: u8, flags:u8) -> Option<&MatCache> {
        let key = usize::from(tex) | (usize::from(flags)<<8);
        if self.key != key {
            let slot = slots.get(usize::from(tex))?;
            if !slot.valid { return None; }
            self.fill(key, slot, flags);
        }
        Some(self)
    }

    #[inline]
    fn fill(&mut self, key: usize, slot: &TexSlot, flags: u8) {
        self.words = slot.packet_words(blend_of(flags));
        // The room chunk's haze CLUT (see `CHUNK_HAZE`); the cache lives for one chunk.
        if unsafe { CHUNK_HAZE } != 0 {
            self.words[2] = haze_word(slot, self.words[2]);
        }
        self.key = key;
    }
}

/// A decal for sorting: the unbaked mask kind (mode 2) or the alpha-baked one (3).
#[inline]
fn is_decal(mode: u8) -> bool {
    mode == TRI_MODE_DEC || mode == TRI_MODE_DECB
}

/// The PS1 blend a tri draws with: water (XLU) and baked decals average, black baked
/// decals subtract (`TRI_DECAL_SUB`), everything else is opaque.
#[inline]
fn blend_of(flags: u8) -> BlendMode {
    match flags & 3 {
        TRI_MODE_XLU if unsafe { XLU_ADDITIVE } => BlendMode::Add,
        TRI_MODE_XLU => BlendMode::Average,
        TRI_MODE_DECB if flags & TRI_DECAL_SUB != 0 => BlendMode::Subtract,
        TRI_MODE_DECB => BlendMode::Average,
        _ => BlendMode::Opaque,
    }
}

#[inline]
fn pack_color(c: (u8, u8, u8)) -> u32 {
    (c.0 as u32) | ((c.1 as u32) << 8) | ((c.2 as u32) << 16)
}

#[inline]
fn pack_vertex(x: i16, y: i16) -> u32 {
    (x as u16 as u32) | ((y as u16 as u32) << 16)
}

struct Counts {
    tex: usize,
    flat: usize,
    /// Remaining per-frame subdivision budget (extra tris).
    split_left: u16,
}

/// Shared primitive counter across the map + every PRM actor in a frame, so they
/// all append into the ONE ordering table (reset by [`begin`]). The skeleton has
/// its own primitive arrays but sorts into the same OT.
static mut PRIM_COUNT: Counts = Counts {
    tex: 0,
    flat: 0,
    split_left: SUBDIV_BUDGET,
};

/// Diagnostic proof that an actor-free Type-1 capture actually emitted its
/// occlusion mesh, rather than matching the background by omitting it.
#[cfg(feature = "noactors")]
#[no_mangle]
pub static mut OOT_BG_PROXY_PRIMS: u32 = 0;

/// Skeleton primitives emitted so far this frame (textured + flat); telemetry.
pub fn skel_prim_count() -> usize {
    unsafe { SKEL_COUNT.tex + SKEL_COUNT.flat }
}

/// `gatetrace`: the frame's primitive counts (room textured, room flat, skeleton textured, skeleton flat) against the
/// pools' sizes (`MAX_TEX_PRIMS`, `MAX_FLAT_PRIMS`, `SKEL_TEX_PRIMS`, `SKEL_FLAT_PRIMS`).
#[cfg(feature = "gatetrace")]
pub fn prim_counts() -> [u32; 4] {
    unsafe { [PRIM_COUNT.tex as u32, PRIM_COUNT.flat as u32, SKEL_COUNT.tex as u32, SKEL_COUNT.flat as u32] }
}

/// Start a frame: clear the ordering table + reset the shared primitive counter.
/// Call ONCE before the frame's first `render*`/`render_skeleton`. The whole frame
/// (map and all entities) then sorts into one OT, so they occlude each other by
/// real depth instead of by draw order (the PS1 has no Z-buffer).
#[cfg(feature = "splitlog")]
static mut SPLOG_FRAME: u32 = 0;

/// `primpeak`: the largest counts of any finished frame (room textured, room flat, skeleton textured, skeleton flat).
#[cfg(feature = "primpeak")]
#[no_mangle]
pub static mut OOT_PRIM_PEAK: [u32; 4] = [0; 4];
/// `primpeak`: the VBlank count of the frame that set each peak, to find the peak frame again.
#[cfg(feature = "primpeak")]
#[no_mangle]
pub static mut OOT_PRIM_PEAK_AT: [u32; 4] = [0; 4];

pub fn begin() {
    #[cfg(feature = "splitlog")]
    unsafe { SPLOG_FRAME += 1 }
    #[cfg(feature = "primpeak")]
    unsafe {
        let now = [PRIM_COUNT.tex as u32, PRIM_COUNT.flat as u32, SKEL_COUNT.tex as u32, SKEL_COUNT.flat as u32];
        for i in 0..4 {
            if now[i] > OOT_PRIM_PEAK[i] {
                OOT_PRIM_PEAK[i] = now[i];
                OOT_PRIM_PEAK_AT[i] = crate::vbl::count();
            }
        }
    }
    unsafe {
        #[cfg(feature = "noactors")]
        { OOT_BG_PROXY_PRIMS = 0; }
        OT.clear();
        FOG_COUNT = 0;
        PRIM_COUNT = Counts {
            tex: if RETAINED.valid { RETAINED.reserved } else { 0 },
            flat: 0,
            split_left: SUBDIV_BUDGET,
        };
        SKEL_COUNT = Counts {
            tex: 0,
            flat: 0,
            split_left: SUBDIV_BUDGET,
        };
    }
}

/// Submit the frame's ordering table to the GPU (back-to-front). Call ONCE after
/// all the frame's `render*` calls.
pub fn flush() {
    stage_begin(stage::OT_SUBMIT);
    unsafe {
        OT.submit();
    }
    stage_end(stage::OT_SUBMIT);
}

/// Start the frame's OT DMA walk and return at once (see [`flush`]). The OT
/// and every primitive arena stay owned by the GPU until [`flush_wait`]: call
/// it before [`begin`] or any immediate GP0 write.
#[inline(never)]
#[optimize(size)]
pub fn flush_async() {
    stage_begin(stage::OT_SUBMIT);
    unsafe {
        // Linked last into the farthest slot, so walked before everything else.
        let sky = &mut *core::ptr::addr_of_mut!(SKY);
        if core::mem::take(&mut sky.1) {
            for t in &mut sky.0 {
                ot_add(OT_LEN - 1, t, TriGouraud::WORDS);
            }
        }
        OT.submit_async();
    }
    stage_end(stage::OT_SUBMIT);
}

/// Wait for a [`flush_async`] walk to finish. Out of line: a wait, inlined at 14 sites (2 KB of resident text).
#[inline(never)]
pub fn flush_wait() {
    psx_gpu::submit_linked_list_wait();
}

/// Build the room/map mesh into the shared ordering table (no clear, no submit --
/// see [`begin`]/[`flush`]). `cull` enables backface rejection.
pub fn render(prm: &Prm, slots: &[TexSlot], cull: bool, subdiv: u8) -> Stats {
    render_with_context(prm, slots, cull, subdiv, None, false)
}

// ── Retained proxy list ──────────────────────────────────────────────────────
//
// A photographed-background room has a fixed camera, so its depth proxy comes out the same every frame: the same
// packets in the same ordering-table slots in the same order. After the first frame the ordering table with only
// those packets linked in is kept (4 KiB, in the pool slots right after the packets), and every later frame starts
// from a copy of it instead of transforming, classifying, clipping and splitting the room again. The packets stay
// where they were built (pool slots `0..reserved`, which `begin` leaves alone while the list is valid), and the
// actors then link in on top exactly as they did after a fresh proxy pass, so the frame is the same packet stream.

struct Retained {
    valid: bool,
    /// Camera, room and depth scale the list was built for.
    key: u32,
    /// Pool slots `0..tex` hold the proxy packets, the next [`OT_SNAP_SLOTS`] the saved ordering table.
    tex: usize,
    reserved: usize,
}
static mut RETAINED: Retained = Retained { valid: false, key: 0, tex: 0, reserved: 0 };
/// Pool slots that hold a copy of the ordering table.
const OT_SNAP_SLOTS: usize = (OT_LEN * 4 + core::mem::size_of::<TriTexturedGouraud>() - 1) / core::mem::size_of::<TriTexturedGouraud>();

/// A key for the view a retained proxy was built under: the room, the camera and the depth scale.
pub fn proxy_key(prm: &Prm, r: &Mat3I16, t: [i32; 3], h: u16) -> u32 {
    // Sixteen words: the room's address and length, the nine matrix entries, the translation, the depth scale and the ordering-table shift.
    let mut words = [0u32; 16];
    words[0] = prm.bytes().as_ptr() as usize as u32;
    words[1] = prm.bytes().len() as u32;
    let mut at = 2;
    for row in &r.m {
        for &e in row {
            words[at] = e as u16 as u32;
            at += 1;
        }
    }
    for v in t {
        words[at] = v as u32;
        at += 1;
    }
    words[at] = u32::from(h);
    words[at + 1] = unsafe { OT_SHIFT };
    psx_pack::WordFnv32::of(&words)
}

/// [`render_bg_proxy`] for a frame whose view is `key`: the retained list when it was built for this view, else a fresh
/// pass that also retains the result.
pub fn render_bg_proxy_retained(prm: &Prm, slots: &[TexSlot], key: u32) -> Stats {
    unsafe {
        let ot = core::ptr::addr_of_mut!(OT).cast::<u32>();
        if RETAINED.valid && RETAINED.key == key {
            let snap = core::ptr::addr_of!(PRIMS_TEX).cast::<TriTexturedGouraud>().add(RETAINED.tex).cast::<u32>();
            core::ptr::copy_nonoverlapping(snap, ot, OT_LEN);
            load_gte_lights();
            return Stats::default();
        }
        PRIM_COUNT.tex = 0;
        let st = render_bg_proxy(prm, slots);
        let n = PRIM_COUNT.tex;
        if PRIM_COUNT.flat == 0 && n + OT_SNAP_SLOTS <= MAX_TEX_PRIMS - SKEL_COUNT.tex {
            let snap = core::ptr::addr_of_mut!(PRIMS_TEX).cast::<TriTexturedGouraud>().add(n).cast::<u32>();
            core::ptr::copy_nonoverlapping(ot, snap, OT_LEN);
            PRIM_COUNT.tex = n + OT_SNAP_SLOTS;
            RETAINED = Retained { valid: true, key, tex: n, reserved: n + OT_SNAP_SLOTS };
        }
        st
    }
}

/// Render a Type-1 image room's polygons as photographed-background samples.
/// The source display list writes proxy colors into a depth pass, while its
/// JPEG supplies the final room color. A flat draw would cover the photograph.
pub fn render_bg_proxy(prm: &Prm, slots: &[TexSlot]) -> Stats {
    render_with_context(prm, slots, true, 0, None, true)
}

#[inline(never)]
fn render_with_context(prm: &Prm, slots: &[TexSlot], cull: bool, subdiv: u8, lights: Option<&Mat3I16>, bg_proxy: bool) -> Stats {
    // An actor model comes with the light directions turned into its space.
    let actor = lights.is_some();
    // A room drawn any other way than from the retained proxy list rewrites the packet pool from its start.
    if !actor {
        unsafe { RETAINED.valid = false };
    }
    stage_begin(stage::ROOM);
    load_gte_lights();
    if let Some(lights) = lights {
        scene::load_light_matrix(lights);
    }
    let c = unsafe { &mut *core::ptr::addr_of_mut!(PRIM_COUNT) };
    let mut st = Stats::default();
    unsafe {
        DEPTH_ORDER = Order::standard(!SORT_AVERAGE);
        KEPT = Kept::Room;
    }
    // Baked static actors (see below) are the chunks past the room's own: draw
    // the room's chunks, then the instances that are switched on.
    let chunks = prm.chunks();
    let inst = prm.instances();
    let own = inst.first().map_or(chunks.len(), |i| (i.first as usize).min(chunks.len()));
    let mask = unsafe { CHUNK_MASK };
    let field = unsafe { FIELD };
    if field {
        field_chunks(prm, &chunks[..own], slots, subdiv, c, &mut st);
    }
    for (n, chunk) in chunks[..if field { 0 } else { own }].iter().enumerate() {
        if n < 32 && mask >> n & 1 == 0 {
            continue;
        }
        // The music is fed wall-clock time; a room can take longer than the engine's catch-up to
        // draw, so it is pumped on the way (a read of Timer 1 when nothing is due).
        if n & 15 == 15 {
            crate::frametime::pump_music();
            unsafe { KEPT = Kept::Room };
        }
        room_chunk(prm, chunk, slots, cull, subdiv, i32::MAX, actor, bg_proxy, c, &mut st);
    }
    if !inst.is_empty() {
        let off = instance_off(prm);
        for (n, i) in inst.iter().enumerate() {
            if n < 32 * INST_WORDS && off[n >> 5] >> (n & 31) & 1 != 0 {
                continue;
            }
            let dist = INSTANCE_DIST[(i.kind_id() as usize).min(INSTANCE_DIST.len() - 1)] as i32 * 50;
            let end = ((i.first as usize) + i.count as usize).min(chunks.len());
            // Small props (everything but the boulder and the trees) skip the affine-warp split:
            // a rock or sign spans a few pixels, and the split costs more than it fixes.
            let sd = if matches!(i.kind_id() & 7, KIND_BOULDER..=KIND_TREE_LARGE) { subdiv } else { 0 };
            for chunk in &chunks[(i.first as usize).min(end)..end] {
                room_chunk(prm, chunk, slots, cull, sd, dist, actor, bg_proxy, c, &mut st);
            }
        }
    }
    unsafe {
        DEPTH_ORDER = Order::Entity;
        KEPT = Kept::No;
    }
    stage_end(stage::ROOM);
    #[cfg(feature = "emulator-telemetry")]
    {
        let d = |v: i32| crate::font::dec_i32(v);
        crate::telemetry::dprint("RMDBG chunks=");
        crate::telemetry::dprint(d(st.chunks as i32).as_str());
        crate::telemetry::dprint(" cn=");
        crate::telemetry::dprint(d(st.chunk_near as i32).as_str());
        crate::telemetry::dprint(" cf=");
        crate::telemetry::dprint(d(st.chunk_far as i32).as_str());
        crate::telemetry::dprint(" cs=");
        crate::telemetry::dprint(d(st.chunk_screen as i32).as_str());
        crate::telemetry::dprint(" empty=");
        crate::telemetry::dprint(d(st.chunks_empty as i32).as_str());
        crate::telemetry::dprint(" verts=");
        crate::telemetry::dprint(d(st.verts as i32).as_str());
        crate::telemetry::dprint(" vempty=");
        crate::telemetry::dprint(d(st.verts_empty as i32).as_str());
        crate::telemetry::dprint(" tex=");
        crate::telemetry::dprint(d(st.textured as i32).as_str());
        crate::telemetry::dprint(" split=");
        crate::telemetry::dprint(d(st.split as i32).as_str());
        crate::telemetry::dprint(" off=");
        crate::telemetry::dprint(d(st.offscreen as i32).as_str());
        crate::telemetry::dprint(" near=");
        crate::telemetry::dprint(d(st.near as i32).as_str());
        crate::telemetry::dprint(" nclip=");
        crate::telemetry::dprint(d(st.near_clip as i32).as_str());
        crate::telemetry::dprint(" sclip=");
        crate::telemetry::dprint(d(st.screen_clip as i32).as_str());
        crate::telemetry::dprint(" area=");
        crate::telemetry::dprint(d(unsafe { AREA_ACC }.low()).as_str());
        crate::telemetry::dprint("\n");
        unsafe { AREA_ACC = Wide::ZERO };
    }
    st
}

/// The room being drawn is the open field ([`render_field`]).
static mut FIELD: bool = false;

/// [`render`] for Hyrule Field, which is seen three times deeper than the ordering table reaches.
pub fn render_field(prm: &Prm, slots: &[TexSlot], subdiv: u8) -> Stats {
    // SAFETY: single-threaded, and the room draw is not reentrant.
    unsafe { FIELD = true };
    let st = render(prm, slots, true, subdiv);
    unsafe { FIELD = false };
    st
}

/// The depth from which a triangle lands in the table's last two slots (gameplay's shift, 12): all there is for the far
/// three quarters of the field, and a slot keeps the order of linking, not of depth.
const FAR_Z: i32 = (OT_LEN as i32 - 2) << 2;
/// The most chunks sorted (recorded play in the field reaches 137); more would draw unsorted.
const FAR_CHUNKS: usize = 160;

/// Draw the field's chunks: those that end before [`FAR_Z`] as they come, then the others from near to far, each behind
/// what the last slot holds already.
#[inline(never)]
fn field_chunks(prm: &Prm, chunks: &[ChunkDesc], slots: &[TexSlot], subdiv: u8, c: &mut Counts, st: &mut Stats) {
    let mut far = [0u32; FAR_CHUNKS];
    let mut n = 0;
    for (i, chunk) in chunks.iter().enumerate() {
        if i & 15 == 15 {
            crate::frametime::pump_music();
            unsafe { KEPT = Kept::Room };
        }
        if TRACE_ROOM { st.chunks = st.chunks.saturating_add(1); }
        let vc = scene::transform_vertex(Vec3I16::new(chunk.cx, chunk.cy, chunk.cz));
        let r = chunk.radius as i32;
        if sphere_culled(vc, r, st) {
            continue;
        }
        // The centre and the radius carry a unit of rounding each.
        if vc.z + r + 2 >= FAR_Z && n < FAR_CHUNKS {
            far[n] = (vc.z.max(0) as u32) << 16 | i as u32;
            n += 1;
        } else {
            seen_chunk(prm, chunk, vc.z, slots, true, subdiv, false, false, c, st);
        }
    }
    let far = &mut far[..n];
    for gap in [13, 4, 1] {
        for i in gap..far.len() {
            let (key, mut at) = (far[i], i);
            while at >= gap && far[at - gap] > key {
                far[at] = far[at - gap];
                at -= gap;
            }
            far[at] = key;
        }
    }
    for (i, key) in far.iter().enumerate() {
        if i & 15 == 15 {
            crate::frametime::pump_music();
            unsafe { KEPT = Kept::Room };
        }
        let chunk = &chunks[(key & 0xFFFF) as usize];
        // SAFETY: single-threaded; the table's words are its slots, and the GPU is not reading them while a frame is built.
        unsafe {
            let last = core::ptr::addr_of_mut!(OT).cast::<u32>().add(OT_LEN - 1);
            let decals = last.sub(1);
            let held = (*last, *decals);
            (*last, *decals) = (LIST_END, LIST_END);
            seen_chunk(prm, chunk, (key >> 16) as i32, slots, true, subdiv, false, false, c, st);
            // The chunk's decals and the bed of its water sit one slot nearer, where they would cover every hill in the
            // last slot: hang them behind the chunk's own ground instead, and what was held behind both.
            let mut tail = last;
            for next in [*decals, held.0] {
                while *tail & LIST_END != LIST_END {
                    tail = (*tail & LIST_END | 0x8000_0000) as *mut u32;
                }
                *tail = *tail & !LIST_END | next & LIST_END;
            }
            *decals = held.1;
        }
    }
}
/// The address field of a packet's tag, and the mark that ends a list.
const LIST_END: u32 = 0xFF_FFFF;

/// Cull one chunk by its bounding sphere (and, for a baked actor, by `max_depth`),
/// then draw it.
#[inline]
fn room_chunk(
    prm: &Prm,
    chunk: &ChunkDesc,
    slots: &[TexSlot],
    cull: bool,
    subdiv: u8,
    max_depth: i32,
    actor: bool,
    bg_proxy: bool,
    c: &mut Counts,
    st: &mut Stats,
) {
    if TRACE_ROOM { st.chunks = st.chunks.saturating_add(1); }
    // Frustum cull the whole chunk by its bounding sphere before paying for
    // its tris (the field is one big room; most chunks are behind/beside the
    // camera each frame). Transform the centre to view space once.
    let vc = scene::transform_vertex(Vec3I16::new(chunk.cx, chunk.cy, chunk.cz));
    if vc.z - chunk.radius as i32 > max_depth || sphere_culled(vc, chunk.radius as i32, st) {
        return;
    }
    seen_chunk(prm, chunk, vc.z, slots, cull, subdiv, actor, bg_proxy, c, st);
}

/// Draw a chunk that is in view, its centre `z` deep.
#[inline(always)]
fn seen_chunk(prm: &Prm, chunk: &ChunkDesc, z: i32, slots: &[TexSlot], cull: bool, subdiv: u8, actor: bool, bg_proxy: bool,
    c: &mut Counts, st: &mut Stats) {
    #[cfg(feature = "emulator-telemetry")]
    let before = c.tex + c.flat;
    let haze = chunk_haze(z);
    unsafe {
        // The materials resolved under another haze are not this chunk's.
        if haze != KEPT_HAZE {
            KEPT = Kept::Room;
            KEPT_HAZE = haze;
        }
        CHUNK_HAZE = haze;
    }
    render_chunk(prm, chunk, prm.positions(chunk), slots, cull, subdiv, actor, bg_proxy, None, c, st);
    unsafe { CHUNK_HAZE = 0 };
    #[cfg(feature = "emulator-telemetry")]
    {
        st.verts += chunk.num_verts as u32;
        if c.tex + c.flat == before {
            st.chunks_empty = st.chunks_empty.saturating_add(1);
            st.verts_empty += chunk.num_verts as u32;
        }
    }
}

// ── Baked static actors (rocks, bushes, signs, soil, the boulder) ────────────
//
// `tools/oot-extract` places them into the room as extra chunks after the room's
// own and lists each one in the PRM's `INST` trailer. They draw like any chunk
// (sphere cull, backface cull, projection per chunk) plus the N64's actor
// culling distance for their kind (`Actor_CullingCheck`: the actor's
// `cullingVolumeDistance` along the view axis), and a switched-off instance is
// skipped. The switches are one bit per instance, kept for one room (the chunk
// table they were built for) and rebuilt from the instances' defaults whenever
// a room with instances is drawn after another.

/// Instance bits kept (128 instances per room; Kokiri room 0 has 26).
const INST_WORDS: usize = 4;
static mut INST_OFF: [u32; INST_WORDS] = [0; INST_WORDS];
/// Address of the chunk table `INST_OFF` was built for.
static mut INST_FOR: usize = 0;

/// View-space draw distance per instance kind, in units of 50 (rock, bush, direction sign, bean soil, boulder, tree,
/// large tree): the actors' `cullingVolumeDistance` (En_Ishi 1200, Obj_Hana 900, En_A_Obj and Obj_Bean the 1000
/// default, En_Goroiwa 1500). `En_Wood02` and the kinds baked from a cutscene layer (`KIND_LAYER` up, instances.rs) add
/// the actor's `cullingVolumeScale`, which `Actor_CullingCheck` adds to the distance: the trees 4000 + 800 (4000 + 2000
/// for the types drawn at 1.5, `EnWood02_Init`), and a cutscene's En_Ishi and En_Kusa 1200 + 1000 (`csCtx.state` not
/// idle in their Init) + 150 and + 100.
const KIND_BOULDER: u8 = 4;
const KIND_TREE_LARGE: u8 = 6;
/// The first kind baked from a cutscene layer: off by default, switched on by [`show_layer_instances`].
const KIND_LAYER: u8 = 8;
const INSTANCE_DIST: [u8; 16] = [24, 18, 20, 20, 30, 96, 120, 20, 47, 46, 20, 20, 30, 96, 120, 20];

/// Build-time kind mask override (`OOT_KINDS`, a decimal mask: bit 0 rocks, 1
/// bushes, 2 direction signs, 3 bean soil, 4 boulder), for per-kind measurement
/// builds. Unset: each instance's own default decides (everything is on).
const KINDS_OVERRIDE: Option<u32> = match option_env!("OOT_KINDS") {
    None => None,
    Some(s) => {
        let b = s.as_bytes();
        let mut v = 0u32;
        let mut i = 0;
        while i < b.len() {
            v = v * 10 + (b[i] - b'0') as u32;
            i += 1;
        }
        Some(v)
    }
};

/// A room mesh was replaced in place (the Deku Tree's room slot): the instance switches built for the old content are stale
/// although the address is the same.
#[optimize(size)]
pub fn forget_room_caches() {
    // SAFETY: single-threaded, like every other static here.
    unsafe {
        INST_FOR = 0;
        // The next scene may reuse a limb table's address for a different mesh.
        // Invalidate the cached vertex ranges.
        SK_RUN_KEY = [0; SK_RUN_SLOTS];
    }
    fx::forget_floors();
}

/// A cutscene of the layer `prm`'s cutscene instances were baked from is drawing it: switch those on and the default
/// layer's off (the cutscene's actor list replaces the default one, z_play.c `Play_InitScene` by `sceneLayer`). Lasts
/// until [`forget_room_caches`], which the cutscene calls as it ends so the room's defaults come back. Inlined into the
/// cutscene's own image.
#[inline(always)]
pub fn show_layer_instances(prm: &Prm) {
    // SAFETY: single-threaded, as every other use of the instance switches.
    unsafe {
        INST_FOR = prm.chunks().as_ptr() as usize;
        INST_OFF = [0; INST_WORDS];
        #[cfg(feature = "gatelock")]
        let cast = &mut *core::ptr::addr_of_mut!(OOT_LAYER_CAST);
        #[cfg(feature = "gatelock")]
        { *cast = [0; 8]; }
        for (n, i) in prm.instances().iter().enumerate().take(32 * INST_WORDS) {
            if i.kind_id() < KIND_LAYER {
                INST_OFF[n >> 5] |= 1 << (n & 31);
            } else {
                #[cfg(feature = "gatelock")]
                { cast[usize::from(i.kind_id() & 7)] += 1; }
            }
        }
    }
}

/// Gate builds: the cutscene cast [`show_layer_instances`] last switched on, one count of layer actors per kind (rock,
/// bush, direction sign, bean soil, boulder, tree, large tree), for the journeys that check a cutscene stands its own props.
#[cfg(feature = "gatelock")]
#[no_mangle]
static mut OOT_LAYER_CAST: [u8; 8] = [0; 8];

/// The switched-off bits for `prm`'s instances, built first if `prm` is a
/// different room from the last one drawn with instances.
fn instance_off(prm: &Prm) -> &'static [u32; INST_WORDS] {
    let key = prm.chunks().as_ptr() as usize;
    // SAFETY: single-threaded; the statics are only touched here and below.
    unsafe {
        if INST_FOR != key {
            INST_OFF = [0; INST_WORDS];
            INST_FOR = key;
            for (n, i) in prm.instances().iter().enumerate().take(32 * INST_WORDS) {
                let on = match KINDS_OVERRIDE {
                    Some(m) => m >> i.kind_id() & 1 != 0,
                    None => i.on_by_default(),
                };
                if !on {
                    INST_OFF[n >> 5] |= 1 << (n & 31);
                }
            }
        }
        &*core::ptr::addr_of!(INST_OFF)
    }
}

/// Telemetry: summed screen-space twice-area of the emitted primitives (a GPU
/// fill estimate; the emulator does not model draw time).
#[cfg(feature = "emulator-telemetry")]
static mut AREA_ACC: Wide = Wide::ZERO;

/// Is a view-space bounding sphere (centre `vc`, radius `r`) outside the view
/// frustum: wholly behind the near plane, beyond the far cull, or past one of the
/// four side planes? Counts into `st`.
///
/// The side planes are tested exactly (signed plane distance of the centre
/// against the radius), so no sphere that touches the frustum is culled. The old
/// test projected the centre and scaled the radius by the centre's depth, which
/// under-estimates the silhouette of a sphere close to the eye and could drop a
/// chunk the camera was standing next to. Every vertex of a chunk lies inside its
/// sphere, so a sphere outside a plane means every tri is.
#[inline(always)]
fn sphere_culled(vc: Vec3I32, r: i32, st: &mut Stats) -> bool {
    let mode = unsafe { CULL_MODE };
    if mode == CULL_LEGACY {
        return sphere_culled_legacy(vc, r, st);
    }
    if vc.z - r >= unsafe { CULL_FAR } {
        if TRACE_ROOM { st.chunk_far = st.chunk_far.saturating_add(1); }
        return true; // entirely beyond zFar -- OoT's Room_DrawCullable far cull
    }
    if mode == CULL_NONE {
        return false;
    }
    // Centre and radius carry the cook's and the GTE's rounding.
    let r = r + 2;
    if vc.z + r < NEAR_Z {
        if TRACE_ROOM { st.chunk_near = st.chunk_near.saturating_add(1); }
        return true; // entirely behind the near plane
    }
    let (h, lx, ly) = unsafe { (SOFT_PROJ_H, FRUST_LX, FRUST_LY) };
    // Inside is `x*h + OFX*z >= 0` (left), `-x*h + (W-OFX)*z >= 0` (right),
    // and likewise for y with the screen height.
    let (x, y, z) = (vc.x, vc.y, vc.z);
    let (rx, ry) = (r * lx, r * ly);
    if x * h + OFX * z < -rx
        || -x * h + (SCR_W - OFX) * z < -rx
        || y * h + OFY * z < -ry
        || -y * h + (SCR_H - OFY) * z < -ry
    {
        if TRACE_ROOM { st.chunk_screen = st.chunk_screen.saturating_add(1); }
        return true;
    }
    false
}

/// [`sphere_culled`] for everything but a room's chunks, whose loop keeps its own copy.
#[inline(never)]
fn out_of_view(vc: Vec3I32, r: i32) -> bool {
    sphere_culled(vc, r, &mut Stats::default())
}

/// The original centre-projection test, kept for the culling tour's comparison.
fn sphere_culled_legacy(vc: Vec3I32, r: i32, st: &mut Stats) -> bool {
    if vc.z + r < NEAR_Z {
        if TRACE_ROOM { st.chunk_near = st.chunk_near.saturating_add(1); }
        return true;
    }
    if vc.z - r >= unsafe { CULL_FAR } {
        if TRACE_ROOM { st.chunk_far = st.chunk_far.saturating_add(1); }
        return true;
    }
    if vc.z > NEAR_Z {
        let inv = (unsafe { SOFT_PROJ_H } << 12) / vc.z;
        let sx = ((vc.x * inv) >> 12) + OFX;
        let sy = ((vc.y * inv) >> 12) + OFY;
        let sr = ((r * inv) >> 12) + 8;
        if sx + sr < 0 || sx - sr > SCR_W || sy + sr < 0 || sy - sr > SCR_H {
            if TRACE_ROOM { st.chunk_screen = st.chunk_screen.saturating_add(1); }
            return true;
        }
    }
    false
}

/// Load a placed model's view and tell whether any of its chunks can show. Most props of a village are out of view, and the lights
/// turned into a model's space (which use the same registers: load the view again after them) cost more than this test, the one
/// [`room_chunk`] makes.
#[inline(never)]
fn place(prm: &Prm, r: &Mat3I16, t: &[i32; 3]) -> bool {
    load_view(r, t);
    prm.chunks().iter().any(|c| {
        let centre = scene::transform_vertex(Vec3I16::new(c.cx, c.cy, c.cz));
        !out_of_view(centre, c.radius as i32)
    })
}

/// [`place`]'s answer from the model's origin alone, before its rotation is made: true when a sphere about the origin that holds
/// every chunk's sphere at any yaw is out of view, so each of them is too. The margin covers the rounding of the plane lengths,
/// the matrices and the GTE.
#[inline(never)]
fn wholly_out(prm: &Prm, t: &[i32; 3], scale_q12: i32) -> bool {
    let reach = prm.chunks().iter().map(|c| {
        let far = i32::from(c.cx).abs() + i32::from(c.cy).abs() + i32::from(c.cz).abs();
        let far = (far * scale_q12) >> 12;
        far + (far >> 7) + i32::from(c.radius)
    }).max().unwrap_or(0) + 4;
    out_of_view(Vec3I32::new(t[0], t[1], t[2]), reach)
}

#[inline(always)]
fn load_view(r: &Mat3I16, t: &[i32; 3]) {
    scene::load_rotation(r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
}

/// Draw a static actor mesh (a baked PRM, e.g. Epona's bind pose) positioned in
/// the world. Composes the model->world->view transform into the GTE matrix the
/// way [`render_skeleton`] does for a limb -- `R = cam_r * rotY(yaw) / scale_div`,
/// `T = cam_r . world_pos + cam_t` -- then runs it through the same clipped
/// renderer (its own ordering table, drawn over whatever is already on screen).
///
/// `yaw` is an OoT s16 binary angle (full circle 65536); `scale_div` shrinks the
/// model units to world units (folded into the rotation, as in `render_skeleton`).
/// Back faces are rejected as the N64 does: every actor drawn here, or by the variants below, sets up with SETUPDL_25 or 26
/// (G_CULL_BACK), and a tri whose display list clears the bit carries [`crate::prm::TRI_DOUBLE_SIDED`]. The dropped items' quads
/// (SETUPDL_66, both sides) keep both.
///
/// The static sibling of [`render_actor_skinned`]; kept for placing non-animated
/// PRM actors (the title's Epona uses the animated path).
pub fn render_actor(
    prm: &Prm,
    slots: &[TexSlot],
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
    world_pos: [i32; 3],
    yaw: i16,
    scale_q12: i32,
) -> Stats {
    let t = view_point(cam_r, cam_t, world_pos);
    if wholly_out(prm, &t, scale_q12) {
        return Stats::default();
    }
    let r = actor_rotation(cam_r, yaw, scale_q12);
    if !place(prm, &r, &t) {
        return Stats::default();
    }
    let lights = yaw_lights(yaw);
    load_view(&r, &t);
    render_with_context(prm, slots, true, 0, Some(&lights), false)
}

/// The native hilite target is actor.world.pos, which can differ from the
/// model translation after shape.yOffset. Keep that distinction explicit.
pub fn render_actor_reflected(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16,
    cam_t: [i32; 3], world_pos: [i32; 3], yaw: i16, scale_q12: i32,
    reflection_position: [i32; 3]) {
    let lights = yaw_lights(yaw);
    let (r, t) = actor_view(cam_r, cam_t, world_pos, yaw, scale_q12);
    scene::load_rotation(&r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    if prm.bytes().get(3) == Some(&5) {
        render_linear_shield(prm, slots, cam_r, cam_t, reflection_position, &crate::skeleton::rot_y16(yaw), (0, 0));
    } else {
        let _ = render_with_context(prm, slots, true, 0, Some(&lights), false);
    }
}

/// [`render_actor_reflected`] with the actor's pitch after its yaw (`Matrix_SetTranslateRotateYXZ`): Demo_Effect's Kokiri Emerald stands
/// on its edge (`shape.rot.x = 0x4000`) and spins about the world's Y.
#[optimize(size)]
pub fn render_actor_reflected_pitched(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16, cam_t: [i32; 3], world_pos: [i32; 3], yaw: i16,
    pitch: i16, scale_q12: i32, scroll: (u8, u8)) {
    let model = crate::skeleton::rot_y16(yaw).mul(&crate::skeleton::rot_x16(pitch));
    let lights = model_lights(&model);
    let (r, t) = actor_view(cam_r, cam_t, world_pos, 0, scale_q12);
    scene::load_rotation(&r.mul(&model));
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    if prm.bytes().get(3) == Some(&5) {
        render_linear_shield(prm, slots, cam_r, cam_t, world_pos, &model, scroll);
    } else {
        let _ = render_with_context(prm, slots, true, 0, Some(&lights), false);
    }
}

/// Generated coordinates remain outside the skeleton's scratch stack. PRM5
/// tags original linear-coordinate normals in Color.a=2, and in a=3 those
/// whose coordinates then move by `scroll` texels (the Kokiri Emerald's gem).
#[inline(never)]
#[optimize(size)]
fn render_linear_shield(prm: &Prm, slots: &[TexSlot], view: &Mat3I16,
    translation: [i32; 3], position: [i32; 3], rotation: &Mat3I16, scroll: (u8, u8)) {
    if prm.num_chunks != 1 || prm.num_verts > 255 { return; }
    let eye = core::array::from_fn(|axis|
        Wide::mul(i32::from(view.m[0][axis]), translation[0])
            .mul_add(i32::from(view.m[1][axis]), translation[1])
            .mul_add(i32::from(view.m[2][axis]), translation[2])
            .shr_i32(8).wrapping_neg());
    let (reflection, _) = crate::titlecam::look_at(eye, position.map(|value| value << 4));
    let rotation = *rotation;
    let chunk = &prm.chunks()[0];
    let mut uv = [crate::prm::Uv { u: 0, v: 0 }; 255];
    let colors = prm.colors(chunk);
    for (index, original) in prm.uvs(chunk).iter().enumerate() {
        uv[index] = *original;
        let tag = colors[index].a;
        if tag == 2 || tag == 3 {
            let generated = crate::shield_material::uv(
                [colors[index].r as i8, colors[index].g as i8, colors[index].b as i8],
                &rotation, &reflection);
            let (du, dv) = if tag == 3 { scroll } else { (0, 0) };
            uv[index] = crate::prm::Uv { u: generated[0].wrapping_add(du), v: generated[1].wrapping_add(dv) };
        }
    }
    load_gte_lights();
    let lights = unsafe { (&*core::ptr::addr_of!(GTE_LLM)).mul(&rotation) };
    scene::load_light_matrix(&lights);
    let counts = unsafe { &mut *core::ptr::addr_of_mut!(PRIM_COUNT) };
    let mut stats = Stats::default();
    unsafe { DEPTH_ORDER = Order::Room; }
    render_chunk(prm, chunk, prm.positions(chunk), slots, false, 0, true, false,
        Some(&uv[..chunk.num_verts as usize]), counts, &mut stats);
    unsafe { DEPTH_ORDER = Order::Entity; }
}

/// One layer of a model with a full Q12 rotation and a wrapping texture window.
/// The story light rings use average depth. Room water retains its far-vertex sort.
/// Shared by two mutually exclusive overlays, so the implementation stays resident.
#[optimize(size)]
#[inline(never)]
pub fn render_actor_scrolled(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16, cam_t: [i32; 3], world_pos: [i32; 3], model: &Mat3I16,
    scroll: (u8, u8), sort_far: bool, layer: usize) {
    const MAX: usize = 32;
    let Some(chunk) = prm.chunks().get(layer) else { return };
    let n = usize::from(chunk.num_verts);
    if n > MAX {
        return;
    }
    let (r, t) = actor_view(cam_r, cam_t, world_pos, 0, 4096);
    scene::load_rotation(&r.mul(model));
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    let mut uv = [crate::prm::Uv { u: 0, v: 0 }; MAX];
    for (out, src) in uv.iter_mut().zip(prm.uvs(chunk)) {
        *out = crate::prm::Uv { u: src.u.wrapping_add(scroll.0), v: src.v.wrapping_add(scroll.1) };
    }
    load_gte_lights();
    let counts = unsafe { &mut *core::ptr::addr_of_mut!(PRIM_COUNT) };
    let mut stats = Stats::default();
    unsafe { DEPTH_ORDER = Order::standard(sort_far) };
    render_chunk_colored(prm, chunk, prm.positions(chunk), None, slots, false, 0, true, false, Some(&uv[..n]), counts, &mut stats);
    unsafe { DEPTH_ORDER = Order::Entity };
}

/// A static model placed with a full model-to-world rotation (Q12, the model scale folded in): the held Deku Stick.
#[optimize(size)]
pub fn render_actor_rotated(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16, cam_t: [i32; 3], world_pos: [i32; 3], model: &Mat3I16) {
    let (r, t) = actor_view(cam_r, cam_t, world_pos, 0, 4096);
    let r = r.mul(model);
    if !place(prm, &r, &t) {
        return;
    }
    let lights = model_lights(model);
    load_view(&r, &t);
    // Sorted as an entity (average depth, a little nearer than the room, like a skeleton): by its far vertex a stick pointing into a
    // wall would sort behind it.
    unsafe { SORT_AVERAGE = true };
    let _ = render_with_context(prm, slots, true, 0, Some(&lights), false);
    unsafe { SORT_AVERAGE = false };
}

/// En_Kusa regrows its native X/Z and Y scales at different rates.
#[optimize(size)]
pub fn render_actor_axes(
    prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16, cam_t: [i32; 3],
    world_pos: [i32; 3], yaw: i16, scale: [i32; 3], shape_y_offset: i32,
) {
    let mut t = view_point(cam_r, cam_t, world_pos);
    if shape_y_offset == 0 && wholly_out(prm, &t, scale[0].max(scale[1]).max(scale[2])) {
        return;
    }
    let mut r = actor_rotation(cam_r, yaw, 4096);
    for axis in 0..3 {
        for column in 0..3 {
            r.m[axis][column] = ((i32::from(r.m[axis][column]) * scale[column]) >> 12) as i16;
        }
        t[axis] += crate::wdiv::div_pow2(
            Wide::mul(i32::from(cam_r.m[axis][1]), scale[1]).times(shape_y_offset), 36).low();
    }
    if !place(prm, &r, &t) {
        return;
    }
    let mut lights = yaw_lights(yaw);
    if scale[0] != scale[1] || scale[1] != scale[2] {
        lights::stretch(&mut lights, &scale);
    }
    load_view(&r, &t);
    let _ = render_with_context(prm, slots, true, 0, Some(&lights), false);
}

/// The blue warp's cone (`DoorWarp1_DrawWarp`, gWarpPortalDL): its first ring of vertices stays on the warp's floor (the matrix of
/// segment 0x0A), its second (cooked y = 1, the matrix of segment 0x09) is lifted `lift` units and scaled `xz` (Q12) on XZ. Every
/// texture coordinate moves by `shift` texels, wrapping in the textures' windows (`Gfx_TwoTexScroll`, both tiles alike). Sorted at
/// each tri's average depth, as an entity: Link stands inside the column.
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")] // the Gohma image is its one caller (the blue warp)
pub fn render_warp_cone(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16, cam_t: [i32; 3], world_pos: [i32; 3], lift: i32, xz: i32,
    shift: (u8, u8)) {
    const RING_VERTS: usize = 32;
    let (r, t) = actor_view(cam_r, cam_t, world_pos, 0, 4096);
    scene::load_rotation(&r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    load_gte_lights();
    let counts = unsafe { &mut *core::ptr::addr_of_mut!(PRIM_COUNT) };
    let mut stats = Stats::default();
    let mut uv = [crate::prm::Uv { u: 0, v: 0 }; RING_VERTS];
    let mut pos = [crate::prm::Pos { x: 0, y: 0, z: 0, pad: 0 }; RING_VERTS];
    for chunk in prm.chunks() {
        let original = prm.uvs(chunk);
        let n = original.len().min(RING_VERTS);
        for (out, src) in uv[..n].iter_mut().zip(original) {
            *out = crate::prm::Uv { u: src.u.wrapping_add(shift.0), v: src.v.wrapping_add(shift.1) };
        }
        for (out, src) in pos[..n].iter_mut().zip(prm.positions(chunk)) {
            *out = if src.y != 0 {
                crate::prm::Pos { x: ((i32::from(src.x) * xz) >> 12) as i16, y: lift as i16, z: ((i32::from(src.z) * xz) >> 12) as i16, pad: 0 }
            } else {
                *src
            };
        }
        render_chunk(prm, chunk, &pos[..n], slots, false, 0, true, false, Some(&uv[..n]), counts, &mut stats);
    }
}

/// A model whose vertices the caller places each frame: the creation story's cape (`story.rs`, `EnGanonMant_UpdateVertices`: the
/// cloth's joints written into its vertices). Each cooked vertex holds its own number as X (`oot-extract` mant.rs); it is drawn at
/// `joints[that number]` (units of `scale_q12` around `origin`), through `scratch`. Sorted at each tri's average depth, as an entity.
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")] // the Story image is its one caller
pub fn render_placed(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16, cam_t: [i32; 3], origin: [i32; 3], scale_q12: i32, joints: &[Pos],
    scratch: &mut [Pos]) {
    let (r, t) = actor_view(cam_r, cam_t, origin, 0, scale_q12);
    scene::load_rotation(&r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    let counts = unsafe { &mut *core::ptr::addr_of_mut!(PRIM_COUNT) };
    let mut stats = Stats::default();
    for chunk in prm.chunks() {
        let cooked = prm.positions(chunk);
        let n = cooked.len().min(scratch.len());
        for (out, src) in scratch[..n].iter_mut().zip(cooked) {
            *out = joints.get(src.x as usize).copied().unwrap_or(*src);
        }
        render_chunk(prm, chunk, &scratch[..n], slots, false, 0, true, false, None, counts, &mut stats);
    }
}

/// En_Item00 currency has native airborne shape-Z rotation and scale growth.
pub fn render_currency_drop(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16,
    cam_t: [i32;3], world_pos: [i32;3], yaw: i16, roll: i16, scale: i32) {
    render_drop_offset(prm, slots, cam_r, cam_t, world_pos, yaw, roll, scale, 750)
}

/// Rupees (750) spin in 3D. Hearts (430), seeds and nuts (320) use gItemDropDL.
#[optimize(size)]
pub fn render_drop_offset(prm: &Prm, slots: &[TexSlot], cam_r: &Mat3I16,
    cam_t: [i32;3], world_pos: [i32;3], yaw: i16, roll: i16, scale: i32, y_offset: i32) {
    // gItemDropDL at 0x41D80 multiplies by segment 1, Play_Draw's transposed
    // viewing rotation. Random launch yaw changes velocity only. Preserve the
    // world-space roll before that matrix. PS1 screen Y and Z oppose N64.
    let sprite = y_offset != 750;
    let (r, mut t) = actor_view(cam_r, cam_t, world_pos, if sprite { 0 } else { yaw }, 4096);
    let roll = Mat3I16::rotate_z((roll as u16) >> 8);
    let mut r = r.mul(&roll);
    let mut lights = limb_lights(&yaw_lights(if sprite { 0 } else { yaw }), &roll);
    if sprite {
        let [x, y, z] = cam_r.m;
        let column = |i: usize| [x[i], -y[i], -z[i]];
        let facing = Mat3I16 { m: [column(0), column(1), column(2)] };
        r = r.mul(&facing);
        lights = limb_lights(&lights, &facing);
    }
    for axis in 0..3 {
        for column in 0..3 { r.m[axis][column] = ((i32::from(r.m[axis][column]) * scale) >> 12) as i16; }
        t[axis] += crate::wdiv::div_pow2(Wide::mul(i32::from(cam_r.m[axis][1]), scale).times(y_offset), 24).low();
    }
    scene::load_rotation(&r);
    scene::load_translation(Vec3I32::new(t[0],t[1],t[2]));
    let _ = render_with_context(prm, slots, !sprite, 0, Some(&lights), false);
}

/// A skinned skeleton (`skin::PrmSkin`, the nightmare's horses) posed at `frame` in the workspace `ws`: each rigid chunk drawn under its limb's
/// matrix (`Skin_DrawLimb`), the skinned chunks at the posed vertex positions under the actor's (`Skin_DrawAnimatedLimb`).
/// Same actor placement, culling, sorting and materials as the other actor draws; its tris wait in `sk_flush` order (nearest first
/// inside every OT slot), like a skeleton's.
///
/// Lit as `Actor_Draw` lights an actor: the scene rig's ambient and two directional lights plus the point light that gives the
/// horse the most at its origin (`Lights_BindAll`), each light direction turned into the space of the normals it meets (always
/// a limb's: a rigid chunk's, or the limb that turns a skinned vertex's normal), as the RSP turns its lights by the loaded matrix.
///
/// The pose stays in `ws` and comes back (`None` for a horse out of view, which is not posed). Resident: the nightmare's horses
/// and the title's Epona share this one copy (the boot bank has no room for a second).
#[inline(never)]
#[optimize(size)]
pub fn render_actor_skinned<'w>(
    skin: &crate::skin::PrmSkin,
    frame: usize,
    ws: &'w mut [u32],
    slots: &[TexSlot],
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
    world_pos: [i32; 3],
    yaw: i16,
    scale_q12: i32,
) -> Option<crate::skin::Posed<'w>> {
    use crate::skin::{compose, place};
    let (r, t) = actor_view(cam_r, cam_t, world_pos, yaw, scale_q12);
    // The whole actor first: a horse out of view is neither posed nor drawn (its reach bounds every frame).
    let mut st = Stats::default();
    let reach = (skin.reach() * scale_q12) >> 12;
    if out_of_view(Vec3I32::new(t[0], t[1], t[2]), reach + 1) {
        return None;
    }
    let mut posed = skin.pose(frame, ws)?;
    let base = skin.base();
    // The unscaled actor rotation, so a limb's rotation composes at full precision before the scale folds in.
    let model = Mat3I16::rotate_y((yaw as u16) >> 8);
    let full = cam_r.mul(&model);
    // The rig's light directions (world space, rows) turned into the model's space: `L * model`.
    let point_lit = bind_world_point_light(world_pos);
    let model_llm = compose(unsafe { &*core::ptr::addr_of!(GTE_LLM) }, &model);
    scene::load_light_color_matrix(unsafe { &*core::ptr::addr_of!(GTE_LCM) });
    scene::load_background_color(unsafe { GTE_BK });
    // Skin_UpdateVertices and the RSP's lighting in one step: a normal turned by its limb and lit in model space meets the
    // same light directions turned into the limb's space (`L * model * R_limb`), so each limb's lit skinned vertices are lit
    // in place under that matrix, three at a time (NCT), and the chunk draw takes their shades as they are.
    for l in 0..skin.limb_count() {
        let group = skin.lit_group(l);
        if group.is_empty() {
            continue;
        }
        let Some(lr) = posed.rot.get(l) else { break };
        scene::load_light_matrix(&compose(&model_llm, lr));
        // The normal list stays inside the colours (PrmSkin::new checks it).
        let cols = &mut *posed.colors;
        let n = cols.len();
        let mut threes = group.chunks_exact(3);
        for t in &mut threes {
            let (i0, i1, i2) = (t[0] as usize, t[1] as usize, t[2] as usize);
            if i0 >= n || i1 >= n || i2 >= n {
                continue;
            }
            let s = relight3(&cols[i0], &cols[i1], &cols[i2]);
            for (i, rgb) in [(i0, s[0]), (i1, s[1]), (i2, s[2])] {
                let c = &mut cols[i];
                (c.r, c.g, c.b) = (rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8);
            }
        }
        for &i in threes.remainder() {
            let Some(c) = cols.get_mut(i as usize) else { continue };
            let [r, g, b, _] = relight(c).to_le_bytes();
            (c.r, c.g, c.b) = (r, g, b);
        }
    }
    stage_begin(stage::MODEL_DRAW);
    let c = unsafe { &mut *core::ptr::addr_of_mut!(PRIM_COUNT) };
    let mut voff = 0usize;
    unsafe {
        ENT_N = 0;
        ENT_DEFER = true;
    }
    for (chunk, &limb) in base.chunks().iter().zip(skin.chunk_limbs()) {
        let (pos, col) = if limb == crate::skin::SKINNED {
            let end = voff + chunk.num_verts as usize;
            let (Some(p), Some(col)) = (posed.verts.get(voff..end), posed.colors.get(voff..end)) else { break };
            voff = end;
            scene::load_rotation(&r);
            scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
            (p, Some(col))
        } else {
            let l = limb as usize;
            let (Some(lr), Some(lp)) = (posed.rot.get(l), posed.pos.get(l)) else { continue };
            scene::load_light_matrix(&compose(&model_llm, lr));
            // view = actor * limb: rotation `full * R_limb` scaled, translation `t + scale * full * T_limb`.
            let mut m = compose(&full, lr);
            for v in m.m.iter_mut().flatten() {
                *v = ((*v as i32 * scale_q12) >> 12) as i16;
            }
            let k = |v: i32| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            let d = place(&full, [0; 3], [k(lp[0]), k(lp[1]), k(lp[2])]);
            let s = |v: i32| (v * scale_q12) >> 12;
            scene::load_rotation(&m);
            scene::load_translation(Vec3I32::new(t[0] + s(d[0]), t[1] + s(d[1]), t[2] + s(d[2])));
            (base.positions(chunk), None)
        };
        let vc = scene::transform_vertex_scheduled(Vec3I16::new(chunk.cx, chunk.cy, chunk.cz));
        let rad = ((chunk.radius as i32) * scale_q12) >> 12;
        if !out_of_view(vc, rad + 1) {
            render_chunk_colored(base, chunk, pos, col, slots, true, 0, true, false, None, c, &mut st);
        }
    }
    unsafe {
        ENT_DEFER = false;
        sk_flush(ENT_N, ENTITY_OT_BIAS, 1);
    }
    // The room pass loads the same rig without the point light.
    if point_lit {
        clear_point_light();
    }
    stage_end(stage::MODEL_DRAW);
    Some(posed)
}

/// Compose the model->view GTE rotation + translation for an actor at
/// `world_pos`, facing `yaw` (OoT s16), scaled by `scale_q12` (a 4.12 fixed-point
/// factor: 4096 = 1.0, e.g. OoT `Actor_SetScale(0.1)` => 410). Given the camera
/// view: `R = cam_r * rotY(yaw) * scale`, `T = cam_r . world_pos + cam_t`.
#[inline(never)]
#[optimize(size)]
fn actor_view(
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
    world_pos: [i32; 3],
    yaw: i16,
    scale_q12: i32,
) -> (Mat3I16, [i32; 3]) {
    (actor_rotation(cam_r, yaw, scale_q12), view_point(cam_r, cam_t, world_pos))
}

/// The translation of [`actor_view`].
#[inline(never)]
fn view_point(cam_r: &Mat3I16, cam_t: [i32; 3], world_pos: [i32; 3]) -> [i32; 3] {
    [
        mdot(&cam_r.m[0], &world_pos) + cam_t[0],
        mdot(&cam_r.m[1], &world_pos) + cam_t[1],
        mdot(&cam_r.m[2], &world_pos) + cam_t[2],
    ]
}

/// The rotation of [`actor_view`].
#[inline(never)]
#[optimize(size)]
fn actor_rotation(cam_r: &Mat3I16, yaw: i16, scale_q12: i32) -> Mat3I16 {
    // The actor's local rotation only mixes X and Z. Keep the same 256-step
    // angle, Q12 rounding, saturation before scaling and final narrowing.
    // Even for arbitrary i16 inputs each sum fits (2 * 32768 * 4096).
    let angle = (yaw as u16) >> 8;
    let mut r = *cam_r;
    if angle != 0 {
        let yaw = Mat3I16::rotate_y(angle);
        let c = i32::from(yaw.m[0][0]);
        let s = i32::from(yaw.m[0][2]);
        let cell = |v: i32| (v >> 12).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        for row in &mut r.m {
            let x = i32::from(row[0]);
            let z = i32::from(row[2]);
            row[0] = cell(x * c - z * s);
            row[2] = cell(x * s + z * c);
        }
    }
    if scale_q12 != 4096 {
        for row in &mut r.m {
            for v in row {
                *v = ((i32::from(*v) * scale_q12) >> 12) as i16;
            }
        }
    }
    r
}
/// Original curve child positions have already received the full native
/// nonuniform hierarchy and actor0.01 scale. Reuse the ordinary material,
/// near-plane, subdivision and OT path with those world-space positions.
/// Primitive alpha modulates the existing translucent packet color; original
/// textures/UVs/indices/blend flags remain the cooked native material.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_treasure_light.text")]
pub fn render_treasure_light_chunk(prm:&Prm,chunk:&ChunkDesc,positions:&[Pos],slots:&[TexSlot],
    camera:&Mat3I16,translation:[i32;3],alpha:u8)->bool{
    if positions.len()!=chunk.num_verts as usize||positions.len()>MAX_CHUNK_VERTS{return false;}
    if alpha==0{return true;}
    // The profile draw root is synchronous and must be outside another
    // skeleton's deferred primitive collection. No intervening draw/yield.
    if unsafe{ENT_DEFER}{return false;}
    scene::load_rotation(camera);
    scene::load_translation(Vec3I32::new(translation[0],translation[1],translation[2]));
    let previous_tint=unsafe{MODEL_TINT};
    let previous_sort=unsafe{DEPTH_ORDER};
    let intensity=((alpha as u16*128+127)/255)as u8;
    set_model_tint((intensity,intensity,intensity));
    unsafe{ENT_N=0;ENT_DEFER=true;}
    stage_begin(stage::MODEL_DRAW);
    let count=unsafe{&mut *core::ptr::addr_of_mut!(PRIM_COUNT)};
    let mut stats=Stats::default();
    // The high camera keeps the rays ahead of the chest interior. At the side
    // use average depth so the chest lip stays in front of the light.
    unsafe { DEPTH_ORDER = if camera.m[2][1] > 1300 { Order::Nearest } else { Order::Treasure }; }
    render_chunk(prm,chunk,positions,slots,true,0,true,false,None,count,&mut stats);
    // The farthest slot this chunk's walls took (the emitters' key, from the depths render_chunk left in the
    // scratch): the chest puts what stands wholly behind the light behind it (see TREASURE_LIGHT_SLOT).
    unsafe{TREASURE_LIGHT_SLOT=TREASURE_LIGHT_SLOT.max(treasure_light_far_slot(prm,chunk));}
    unsafe{ENT_DEFER=false;sk_flush(ENT_N, ENTITY_OT_BIAS, 1);DEPTH_ORDER=previous_sort;MODEL_TINT=previous_tint;}
    stage_end(stage::MODEL_DRAW);
    true
}

/// The farthest slot a treasure-light chunk's triangles took, from the depths `render_chunk` just left in the scratch.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_treasure_light.text")]
#[cfg_attr(target_arch="mips",optimize(size))]
fn treasure_light_far_slot(prm:&Prm,chunk:&ChunkDesc)->u16{
    // SAFETY: the draw has returned and nothing has used its scratch since.
    let hot=unsafe{hot_vertices(chunk.num_verts as usize)};
    let nearest=unsafe { DEPTH_ORDER } == Order::Nearest;
    let mut far=0i32;
    for tri in prm.triangles(chunk){
        // SAFETY: the light's Geometry::new checked every index against its chunk's vertex count.
        let [a,b,c]=tri.indices().map(|i|unsafe{(*hot.add(i)).w&0xFFFF} as i32);
        far=far.max(if nearest{a.min(b).min(c)}else{(a+b+c)/3});
    }
    (((far.clamp(0,0xFFFF) as u32*OT_LEN as u32)>>unsafe{OT_SHIFT}) as u16).clamp(1,OT_LEN as u16-1)
}

/// The farthest ordering-table slot the treasure light's walls took this frame (0: not drawn). The N64 draws the
/// light translucent after the opaque chest with a depth test, so what of the chest lies wholly behind the light
/// shows through it. The light's draw sets it and the chest's draw takes it.
pub static mut TREASURE_LIGHT_SLOT: u16 = 0;
/// A floor every triangle of the skeleton being drawn sorts at or behind (0: none); see [`render_chest`].
static mut SKEL_OTZ_FLOOR: u16 = 0;

/// The lid's limb in the chest skeleton (EnBox_PostLimbDraw's limbIndex 3).
const CHEST_LID_LIMB: u32 = 2;
/// The lid hinge's distance behind the chest's centre in world units (the skeleton's 1982 at the actor's 0.01 scale).
const CHEST_HINGE_Z: i32 = 19;

/// EnBox_Draw, facing `yaw`. EnBox_Draw is opaque and Demo_Tre_Lgt translucent: the N64 draws the light after the
/// chest with a depth test, so a lid wholly behind the light shows only through it. The light's walls stay within
/// 18.7 units of the chest's centre towards its back (the side walls reach that before curve frame 60, the shaft
/// stays at 15.5) and the lid hinges 19.8 units back. While neither the lid's depth axis (hinge to front edge) nor
/// its height axis (the barrel's bulge) points forward, which is lid joint angles 0 to 90 degrees (closed is 180),
/// the whole lid lies behind the hinge plane, and a camera in front of that plane sees the light in front of the
/// lid. Then the lid sorts behind the light's farthest slot ([`TREASURE_LIGHT_SLOT`]), the rest of the chest as
/// before.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_box.text")]
pub fn render_chest(
    skm: &Skm, pose: &Pose, slots: &[TexSlot], cam_r: &Mat3I16,
    cam_t: [i32; 3], origin: [i32; 3], yaw: i16,
) {
    let light = unsafe { core::mem::take(&mut *core::ptr::addr_of_mut!(TREASURE_LIGHT_SLOT)) };
    let (sin, cos) = (crate::fixed::sin(yaw), crate::fixed::cos(yaw));
    // Chest-local +z (towards the hinge) is (sin, 0, cos) in the world.
    let back = |x: i32, z: i32| x * sin + z * cos;
    let lid = &pose.rot[CHEST_LID_LIMB as usize].m;
    let open = back(lid[0][0].into(), lid[2][0].into()) >= 0 && back(lid[0][1].into(), lid[2][1].into()) <= 0;
    // Which side of the hinge plane the eye is on, from the orientation of a triangle in that plane as this camera
    // sees it (the view rows need not be unit length, so no eye position is rebuilt): the plane's point behind the
    // centre and its chest-local x and up directions, crossed, dotted with the view position.
    let m = &cam_r.m;
    let col = |c: usize| [i32::from(m[0][c]), i32::from(m[1][c]), i32::from(m[2][c])];
    let (x, up, z) = (col(0), col(1), col(2));
    let across: [i32; 3] = core::array::from_fn(|i| (x[i] * cos - z[i] * sin) >> 12);
    let hinge = [origin[0] + (CHEST_HINGE_Z * sin >> 12), origin[1], origin[2] + (CHEST_HINGE_Z * cos >> 12)];
    let view: [i32; 3] = core::array::from_fn(|i| ((i32::from(m[i][0]) * hinge[0] + i32::from(m[i][1]) * hinge[1]
        + i32::from(m[i][2]) * hinge[2]) >> 12) + cam_t[i]);
    let normal = [(across[1] * up[2] - across[2] * up[1]) >> 12, (across[2] * up[0] - across[0] * up[2]) >> 12,
        (across[0] * up[1] - across[1] * up[0]) >> 12];
    let front = view[0] * normal[0] + view[1] * normal[1] + view[2] * normal[2] > 0;
    let split = light != 0 && open && front;
    // The whole chest, or the chest without its lid and then the lid alone behind the light.
    unsafe { SKEL_HIDDEN_LIMBS = if split { 1 << CHEST_LID_LIMB } else { 0 }; }
    render_skeleton_context(skm, pose, slots, cam_r, cam_t, origin, true, None);
    if split {
        unsafe { SKEL_HIDDEN_LIMBS = !(1u32 << CHEST_LID_LIMB) & 0x7FFF_FFFF; SKEL_OTZ_FLOOR = light + 1; }
        render_skeleton_context(skm, pose, slots, cam_r, cam_t, origin, true, None);
        unsafe { SKEL_OTZ_FLOOR = 0; }
    }
    unsafe { SKEL_HIDDEN_LIMBS = 0; }
}

#[inline(always)]
fn render_chunk(
    prm: &Prm,
    chunk: &ChunkDesc,
    pos: &[Pos],
    slots: &[TexSlot],
    cull: bool,
    subdiv: u8,
    actor: bool,
    bg_proxy: bool,
    generated_uv: Option<&[crate::prm::Uv]>,
    c: &mut Counts,
    st: &mut Stats,
) {
    render_chunk_colored(prm, chunk, pos, None, slots, cull, subdiv, actor, bg_proxy, generated_uv, c, st)
}

/// [`render_chunk`] with the vertices' colour bytes from `generated_col` when given: colours, and for a lit tri its vertices'
/// final shades (already lit, [`render_actor_skinned`]), which are not relit.
#[inline(never)]
fn render_chunk_colored(
    prm: &Prm,
    chunk: &ChunkDesc,
    pos: &[Pos],
    generated_col: Option<&[crate::prm::Color]>,
    slots: &[TexSlot],
    cull: bool,
    subdiv: u8,
    actor: bool,
    bg_proxy: bool,
    generated_uv: Option<&[crate::prm::Uv]>,
    c: &mut Counts,
    st: &mut Stats,
) {
    let nv = chunk.num_verts as usize;
    if nv == 0 || chunk.num_tris == 0 || nv > MAX_CHUNK_VERTS || pos.len() < nv {
        return;
    }
    let prelit = generated_col.is_some();
    let col = generated_col.unwrap_or_else(|| prm.colors(chunk));
    let uv = generated_uv.unwrap_or_else(|| prm.uvs(chunk));
    let tris = prm.triangles(chunk);
    if col.len() < nv || uv.len() < nv || slots.is_empty() {
        return;
    }

    // Project every vertex, three at a time, into the hot words the draw loop reads: in the scratchpad when they fit.
    stage_begin(stage::ROOM_PROJECT);
    // SAFETY: single-threaded render; the scratch and scratchpad bytes 0..512 are only touched here and by the
    // emitters below, which never re-enter render_chunk. The projection's loop runs on the scratchpad stack, so its
    // spills load in one cycle. `nv` is at most `MAX_CHUNK_VERTS` and within `pos`, and a mesh's triangles (or other
    // game data) follow its vertices.
    let hot = unsafe { hot_vertices(nv) };
    let chunk_wide = unsafe { ROOM_STACK::run(#[inline(always)] || project_hot(hot, pos.as_ptr() as *const u32, nv)) } >> 16 != 0;
    stage_end(stage::ROOM_PROJECT);
    stage_begin(stage::ROOM_SURFACE_DRAW);
    // Ordinary leaves reserve exactly one packet per emitted triangle. Count
    // those once per batch. Background FT3s are packed into GT3 storage, so
    // emit_proxy still tracks their logical count for each allocation.
    let before = (c.tex, c.flat);

    // SAFETY: the context's scratchpad bytes (`CTX_SP`) are disjoint from the tri queue and the room stack, and
    // nothing else uses them while a chunk is drawn (render_chunk is not re-entered).
    let ctx: &mut Ctx = unsafe {
        // Through a register the optimiser cannot see into: a known constant address would be propagated into every
        // emitter, each field access built from it anew (and the emitters inlined differently, 4 KB more code).
        let at = core::hint::black_box(psx_rt::scratchpad::BASE + CTX_SP) as *mut Ctx;
        if KEPT != Kept::Drawn {
            at.write(Ctx {
            slots,
            actor,
            bg_proxy,
            cull,
            order: DEPTH_ORDER,
            ot_shift: unsafe { OT_SHIFT },
            tri: tris[0],
            depth: subdiv,
            fog2: false,
            chunk_wide,
            wide: false,
            wide_lod: 0,
            wide_cut: 0,
            wide_words: [0; 3],
            mat: MAT_NONE,
            m: Material { words: [u32::MAX; 2], base: &slots[0], key: NO_KEY, flat: 0, shade: Shade::Leave },
            made: 0,
            fast: if nv + 2 > HOT_SP { FAST } else { 0 },
            leaves: 0,
            part: Part { v: [core::ptr::null(); 3], state: 0 },
            c,
            tex_cap: MAX_TEX_PRIMS - unsafe { SKEL_COUNT.tex },
            st,
            });
            if KEPT == Kept::Room {
                KEPT = Kept::Drawn;
            }
        } else {
            // The room's chunk before left the rest as this one needs it.
            (*at).depth = subdiv;
            (*at).chunk_wide = chunk_wide;
            (*at).fast = if nv + 2 > HOT_SP { FAST } else { 0 };
        }
        &mut *at
    };
    let mut source = Source { hot, nv, tris, pos, col, uv, prelit, corners: unsafe { corner_vertices(nv) } };
    let mut k = 0;
    // A room's textured packets are linked after they are packed, so the triangles that need their corners or a cut
    // wait for the end of the whole ones' loop: each loop keeps its code in the instruction cache.
    // (A photographed background's proxies link themselves.)
    let room = ctx.order.is_room() && !bg_proxy;
    let mut later = [const { core::mem::MaybeUninit::<Later>::uninit() }; LATER];
    // SAFETY: only the first `n`, written below, are read.
    let later: *mut Later = later.as_mut_ptr().cast();
    let (mut n, mut from) = (0, ctx.c.tex);
    loop {
        // A photographed background's proxy packs its triangles its own way.
        if !bg_proxy {
            // On the scratchpad stack (its frame and spills load in one cycle, not six); what it leaves recurses, so
            // that runs on the ordinary stack. The order of linking is the triangle order throughout.
            // SAFETY: gameplay interrupts use psx-rt's handler, which leaves `$sp` alone, and the post-link stack
            // guard checks the call tree against the budget. The cook writes only valid corner indices.
            k = unsafe { ROOM_STACK::run(#[inline(always)] || draw_whole(ctx, &source, k)) };
        }
        let end = k == tris.len();
        // Flat packets have another pool and are linked at once, so what comes before them must be linked first.
        let now = end || !room || DEV_LEAF || !is_textured(&tris[k], slots);
        if room && (now || n == LATER) {
            // SAFETY: as above; the first `n` were written below.
            unsafe { draw_later(ctx, &mut source, core::slice::from_raw_parts_mut(later, n), from) };
            (n, from) = (0, ctx.c.tex);
        }
        if end {
            break;
        }
        if now {
            // SAFETY: as above.
            unsafe { room_corners(ctx, &source, k) };
            if !DEV_LEAF { from = ctx.c.tex; }
        } else {
            // SAFETY: `n` is below `LATER`.
            unsafe { later.add(n).write(Later { k: k as u16, before: ctx.c.tex as u16, end: 0 }) };
            n += 1;
        }
        k += 1;
    }
    if !bg_proxy {
        ctx.st.textured += (ctx.c.tex - before.0) as u16;
        ctx.st.flat += (ctx.c.flat - before.1) as u16;
    }
    stage_end(stage::ROOM_SURFACE_DRAW);
}

/// A projected chunk vertex as the draw loop reads it: the raster position ([`MVert::scr`]) and one word with the
/// view depth in bits 0..16 and the `HV_*` flags above. The depth is 0 behind the near plane, where nothing reads it.
/// A vertex flagged [`HV_GUARD`] or [`HV_BEHIND`] has only its flags right: [`room_vertex`] projects it again exactly.
#[derive(Clone, Copy)]
#[repr(C)]
struct HotVert {
    scr: u32,
    w: u32,
}

/// Beyond the left, right, top, bottom screen edge: where the packed lane test of [`hot_word`] leaves its bits.
const HV_L: u32 = 1 << 18;
const HV_R: u32 = 1 << 19;
const HV_T: u32 = 1 << 26;
const HV_B: u32 = 1 << 27;
const HV_SCREEN: u32 = HV_L | HV_R | HV_T | HV_B;
/// Outside the guard band.
const HV_GUARD: u32 = 1 << 20;
const HV_BEHIND: u32 = 1 << 21;
/// Behind the eye with its screen edges not worked out: only a triangle that also reaches in front of it asks
/// ([`beyond_one_edge`]).
const HV_LAZY: u32 = 1 << 22;

/// The hot vertices live in the scratchpad (bytes 0..512, one-cycle loads) when the chunk's fit, else in
/// [`RoomScratch`]. The projection writes whole triples, so up to two entries past the last vertex.
const HOT_SP: usize = 64;
/// The corners of the triangle being cut, at the end of the hot vertices' bytes.
const CORNER_SP: usize = CTX_SP - 3 * core::mem::size_of::<MVert>();
/// The made vertices that fit below them once the hot vertices are elsewhere.
const FAST: u16 = (CORNER_SP / core::mem::size_of::<MVert>()) as u16;
/// Where a chunk of `nv` vertices keeps them.
///
/// # Safety
/// The caller owns the scratch for as long as it uses the pointer.
#[inline(always)]
unsafe fn hot_vertices(nv: usize) -> *mut HotVert {
    const { assert!(HOT_SP * core::mem::size_of::<HotVert>() == CTX_SP) };
    if nv + 2 <= HOT_SP {
        psx_rt::scratchpad::BASE as *mut HotVert
    } else {
        core::ptr::addr_of_mut!(MV_SCRATCH.room.hot).cast()
    }
}
/// Where [`room_corners`] builds the corners of a triangle of a chunk of `nv` vertices: at the end of the scratchpad's
/// hot vertices when they leave room (or are not there at all), else in [`RoomScratch`].
///
/// # Safety
/// As for [`hot_vertices`].
#[inline(always)]
unsafe fn corner_vertices(nv: usize) -> *mut [MVert; 3] {
    const FROM: usize = CORNER_SP;
    const { assert!(FROM % core::mem::align_of::<MVert>() == 0) };
    if (nv + 2) * core::mem::size_of::<HotVert>() <= FROM || nv + 2 > HOT_SP {
        (psx_rt::scratchpad::BASE + FROM) as *mut [MVert; 3]
    } else {
        core::ptr::addr_of_mut!(MV_SCRATCH.room.corners)
    }
}
/// The room pass's view of the draw scratch: the three corners of the triangle taken out of the draw loop, one vertex
/// for the projection's slow path, and the hot vertices of a big chunk.
#[derive(Clone, Copy)]
#[repr(C)]
struct RoomScratch {
    corners: [MVert; 3],
    probe: MVert,
    hot: [HotVert; MAX_CHUNK_VERTS + 2],
    /// The vertices the subdivision makes, taken from the front ([`Ctx::made`] are in use).
    made: [MVert; MADE],
    /// The leaves waiting for [`draw_leaves`] ([`Ctx::leaves`] of them).
    leaves: [Leaf3; LEAVES],
    /// The triangles [`subdivide`] has still to do.
    parts: [Part; PARTS],
}

/// Room for a source triangle's made vertices. [`subdivide`] frees them once drawn, and draws once past `MADE_LOW`, so
/// from there one path down the recursion (four levels of up to three, two near cuts, and the screen cuts:
/// at most one per edge of a polygon of 3, 4, 6 and 8 corners) must fit.
const MADE: usize = 64;
const MADE_LOW: usize = MADE - (4 * 3 + 2 + 3 + 4 + 6 + 8);
const LEAVES: usize = 64;

/// A whole triangle of the subdivision: its corners (chunk corners or made vertices), and for a wide one the mip
/// level and texture words [`wide_resolve`] chose, else `lod` is [`LOD_FREE`].
#[derive(Clone, Copy)]
#[repr(C)]
struct Leaf3 {
    v: [*const MVert; 3],
    lod: u32,
    words: [u32; 3],
}
const LOD_FREE: u32 = u32::MAX;

/// [`HotVert::w`] of a GTE vertex from its packed SXY (both in -1024..=1023) and depth: the comparisons of
/// [`outcode_xy`] on both 16-bit lanes at once, offset to 0..=2047 so no lane carries into the other.
#[inline(always)]
fn hot_word(xy: u32, sz: u32) -> u32 {
    let lanes = |x: i32, y: i32| (x as u32) | (y as u32) << 16;
    let p = (xy & 0x07FF_07FF) ^ 0x0400_0400;
    let low = !p & 0x0400_0400;
    let high = (p + const { (1024 - SCR_W) as u32 | ((1024 - SCR_H) as u32) << 16 }) & 0x0800_0800;
    let o = low | high;
    if o == 0 {
        return sz;
    }
    let below = !(p + lanes(1024 - GX0, 1024 - GY0));
    let above = p + lanes(1023 - GX1, 1023 - GY1);
    let guard = if (below | above) & 0x0800_0800 != 0 { HV_GUARD } else { 0 };
    sz | (o << 8) | (o & 0xFFFF_0000) | guard
}

/// The flags of [`HotVert::w`] from an outcode.
#[inline(always)]
fn hot_outcode(oc: u8) -> u32 {
    let oc = oc as u32;
    (oc & (OC_L | OC_R) as u32) << 18 | (oc & (OC_T | OC_B) as u32) << 24 | if oc & OC_GUARD as u32 != 0 { HV_GUARD } else { 0 }
}

/// The same word from an exactly projected vertex.
fn hot_of(m: &MVert) -> HotVert {
    let w = if m.behind != 0 {
        hot_outcode(m.oc) | HV_BEHIND
    } else {
        // A depth past 16 bits takes the exact path too.
        hot_outcode(m.oc) | if m.sz > 0xFFFF { HV_GUARD } else { 0 } | (m.sz as u32 & 0xFFFF)
    };
    HotVert { scr: m.scr, w }
}

/// GTE FLAG bits that make a projected triple's results unusable as they stand: MAC, IR1/IR2 and SZ overflow, and the
/// divide's (`H >= 2 * SZ`, bit 17). A saturated SXY (bits 13, 14) keeps its side of every edge.
const FLAG_ANY: u32 = 0x7F87_8000;
const FLAG_DIVIDE: u32 = 1 << 17;

/// Start RTPT on the three vertices at `p` (x | y, z | extra texel bits); returns the OR of the second words.
#[inline(always)]
unsafe fn start_triple(p: *const u32) -> u32 {
    #[cfg(target_arch = "mips")]
    {
        let hi: u32;
        // SAFETY: six aligned loads inside the caller's array. V2 is written two instructions before RTPT.
        core::arch::asm!(
            ".set push", ".set noreorder",
            "lw $8, 0({p})", "lw $9, 4({p})", "lw $10, 8({p})", "lw $11, 12({p})", "lw $12, 16({p})", "lw $13, 20({p})",
            ".word {a}", ".word {b}", ".word {c}", ".word {d}", ".word {e}", ".word {f}",
            "or $9, $9, $11", "or $9, $9, $13", ".word {rtpt}",
            ".set pop",
            p = in(reg) p,
            a = const psx_hw::gte::mtc2(8, 0), b = const psx_hw::gte::mtc2(9, 1),
            c = const psx_hw::gte::mtc2(10, 2), d = const psx_hw::gte::mtc2(11, 3),
            e = const psx_hw::gte::mtc2(12, 4), f = const psx_hw::gte::mtc2(13, 5),
            rtpt = const psx_hw::gte::command::RTPT,
            out("$8") _, out("$9") hi, out("$10") _, out("$11") _, out("$12") _, out("$13") _,
            options(nostack, readonly, preserves_flags)
        );
        hi
    }
    #[cfg(not(target_arch = "mips"))]
    {
        psx_gte::write_data!(0, *p);
        psx_gte::write_data!(1, *p.add(1));
        psx_gte::write_data!(2, *p.add(2));
        psx_gte::write_data!(3, *p.add(3));
        psx_gte::write_data!(4, *p.add(4));
        psx_gte::write_data!(5, *p.add(5));
        psx_gte::host::execute(psx_gte::encoding::command::RTPT);
        *p.add(1) | *p.add(3) | *p.add(5)
    }
}

/// The started triple: packed SXY, SZ (16 bits each) and FLAG.
#[inline(always)]
fn finish_triple() -> ([u32; 3], [u32; 3], u32) {
    #[cfg(target_arch = "mips")]
    {
        let (a, b, c, d, e, f, g): (u32, u32, u32, u32, u32, u32, u32);
        // SAFETY: register moves only; each load delay is filled by the next move.
        unsafe {
            core::arch::asm!(
                ".word {a}", ".word {b}", ".word {c}", ".word {d}", ".word {e}", ".word {f}", ".word {g}", ".word 0",
                a = const psx_hw::gte::mfc2(8, 12), b = const psx_hw::gte::mfc2(9, 13), c = const psx_hw::gte::mfc2(10, 14),
                d = const psx_hw::gte::mfc2(11, 17), e = const psx_hw::gte::mfc2(12, 18), f = const psx_hw::gte::mfc2(13, 19),
                g = const psx_hw::gte::cfc2(14, 31),
                out("$8") a, out("$9") b, out("$10") c, out("$11") d, out("$12") e, out("$13") f, out("$14") g,
                options(nostack, nomem, preserves_flags)
            );
        }
        ([a, b, c], [d, e, f], g)
    }
    #[cfg(not(target_arch = "mips"))]
    (
        [psx_gte::read_data!(12), psx_gte::read_data!(13), psx_gte::read_data!(14)],
        [psx_gte::read_data!(17), psx_gte::read_data!(18), psx_gte::read_data!(19)],
        psx_gte::read_control!(31),
    )
}

/// Project a chunk's vertices into `hot`, three at a time; returns the OR of their extra texel coordinate bits (bits
/// 16 up; the filler of the last triple can only add bits, which [`tri_is_wide`] then rejects per triangle).
/// One triple is in the GTE while the previous one's outcodes are formed.
///
/// # Safety
/// `pos` holds `nv` vertices with 16 readable bytes after them, `hot` room for `nv + 2` entries.
#[inline(never)]
unsafe fn project_hot(mut hot: *mut HotVert, pos: *const u32, nv: usize) -> u32 {
    let mut p = pos;
    let last = pos.add(2 * nv);
    let mut hi = start_triple(p);
    loop {
        let (xy, sz, flag) = finish_triple();
        let done = p;
        p = p.add(6);
        if p < last {
            hi |= start_triple(p);
        }
        if sz[0] | sz[1] | sz[2] == 0 {
            // The GTE clamps a depth behind the eye to 0.
            let behind = HotVert { scr: 0, w: HV_BEHIND | HV_LAZY };
            hot.write(behind);
            hot.add(1).write(behind);
            hot.add(2).write(behind);
        } else if flag & FLAG_ANY == 0 {
            hot.write(HotVert { scr: xy[0], w: hot_word(xy[0], sz[0]) });
            hot.add(1).write(HotVert { scr: xy[1], w: hot_word(xy[1], sz[1]) });
            hot.add(2).write(HotVert { scr: xy[2], w: hot_word(xy[2], sz[2]) });
        } else {
            project_far(hot, done, &xy, &sz, flag);
            // The exact projection used the GTE: start the next triple again.
            if p < last {
                start_triple(p);
            }
        }
        hot = hot.add(3);
        if p >= last {
            return hi;
        }
    }
}

/// A triple with a vertex behind or near the eye (or out of the GTE's range): those are projected exactly.
#[inline(never)]
unsafe fn project_far(hot: *mut HotVert, p: *const u32, xy: &[u32; 3], sz: &[u32; 3], flag: u32) {
    let h = SOFT_PROJ_H;
    for i in 0..3 {
        let (w0, w1) = (*p.add(2 * i), *p.add(2 * i + 1));
        let at = [w0 as i16, (w0 >> 16) as i16, w1 as i16];
        *hot.add(i) = if sz[i] == 0 {
            HotVert { scr: 0, w: HV_BEHIND | HV_LAZY }
        } else if (sz[i] * 2) as i32 <= h {
            // As [`mv_far`], which has the reasons.
            let v = scene::transform_vertex_scheduled(vp(&at));
            if v.z < NEAR_Z && (sz[i] as i32) < NEAR_Z {
                HotVert { scr: 0, w: HV_BEHIND | HV_LAZY }
            } else {
                let (x, y) = project_view([v.x, v.y, v.z]);
                HotVert { scr: pack_vertex(x as i16, y as i16), w: hot_outcode(outcode_xy(x, y)) | v.z.max(NEAR_Z) as u32 & 0xFFFF }
            }
        } else if flag & FLAG_ANY & !FLAG_DIVIDE != 0 {
            let m = &mut *core::ptr::addr_of_mut!(MV_SCRATCH.room.probe);
            m.p = at;
            mv_finish(m, &Projected { sx: xy[i] as i16, sy: (xy[i] >> 16) as i16, sz: sz[i] as u16 }, h);
            hot_of(m)
        } else {
            HotVert { scr: xy[i], w: hot_word(xy[i], sz[i]) }
        };
    }
}

/// Is a triangle with a corner behind the eye beyond one screen edge with all three? Works out the edges of the corners
/// behind the eye that have not been asked for before.
///
/// # Safety
/// `hot` and `pos` hold the corners `i`, projected by the matrices still in the GTE.
#[inline(never)]
#[optimize(size)]
unsafe fn beyond_one_edge(hot: *mut HotVert, pos: *const Pos, i: u32) -> bool {
    let mut all = HV_SCREEN;
    for shift in [0, 8, 16] {
        let k = (i >> shift & 255) as usize;
        let v = &mut *hot.add(k);
        if v.w & HV_LAZY != 0 {
            let p = pos.add(k) as *const u32;
            let (w0, w1) = (*p, *p.add(1));
            let v3 = scene::transform_vertex_scheduled(Vec3I16::new(w0 as i16, (w0 >> 16) as i16, w1 as i16));
            let oc = if CULL_MODE == CULL_EXACT { view_outcode(v3.x, v3.y, v3.z, SOFT_PROJ_H) } else { 0 };
            v.w = hot_outcode(oc) | HV_BEHIND;
        }
        all &= v.w;
    }
    all != 0
}

/// What the draw loop reads of a chunk.
struct Source<'a> {
    hot: *mut HotVert,
    nv: usize,
    tris: &'a [Tri],
    pos: &'a [Pos],
    col: &'a [crate::prm::Color],
    uv: &'a [Uv],
    prelit: bool,
    corners: *mut [MVert; 3],
}

/// The winding of three packed screen positions (NCLIP), the two words' depths sorted, and the triangle's second word.
struct Facing {
    area: i32,
    material: u32,
    zmin: u32,
    zmax: u32,
}

/// NCLIP on the three corners; the depth range is found and the material word loaded while it runs.
#[inline(always)]
unsafe fn facing(tri: *const u32, xy: [u32; 3], w: [u32; 3]) -> Facing {
    #[cfg(target_arch = "mips")]
    {
        let (area, material, zmin, zmax): (i32, u32, u32, u32);
        // SAFETY: one aligned load of the triangle. SXY2 is written two instructions before NCLIP, MAC0 read eleven after.
        core::arch::asm!(
            ".set push", ".set noreorder",
            ".word {x0}", ".word {x1}", ".word {x2}",
            "andi $8, {w0}, 0xffff", "andi $9, {w1}, 0xffff", ".word {clip}",
            "lw {m}, 4({t})",
            "subu $10, $9, $8", "sra {s}, $10, 31", "and $10, $10, {s}",
            "subu {zmax}, $9, $10", "addu {zmin}, $8, $10",
            "andi $8, {w2}, 0xffff",
            "subu $10, $8, {zmax}", "sra {s}, $10, 31", "and $10, $10, {s}", "subu {zmax}, $8, $10",
            "subu $10, $8, {zmin}", "sra {s}, $10, 31", "and $10, $10, {s}", "addu {zmin}, {zmin}, $10",
            ".word {read}", ".word 0", ".set pop",
            x0 = const psx_hw::gte::mtc2(8, 12), x1 = const psx_hw::gte::mtc2(9, 13), x2 = const psx_hw::gte::mtc2(10, 14),
            clip = const psx_hw::gte::command::NCLIP, read = const psx_hw::gte::mfc2(10, 24),
            t = in(reg) tri, w0 = in(reg) w[0], w1 = in(reg) w[1], w2 = in(reg) w[2],
            m = out(reg) material, zmin = out(reg) zmin, zmax = out(reg) zmax,
            inout("$8") xy[0] => _, inout("$9") xy[1] => _, inout("$10") xy[2] => area, s = out(reg) _,
            options(nostack, readonly, preserves_flags)
        );
        Facing { area, material, zmin, zmax }
    }
    #[cfg(not(target_arch = "mips"))]
    {
        let z = w.map(|w| w & 0xFFFF);
        Facing {
            area: scene::screen_area_scheduled(xy.map(sk_xy)),
            material: *tri.add(1),
            zmin: z[0].min(z[1]).min(z[2]),
            zmax: z[0].max(z[1]).max(z[2]),
        }
    }
}

/// [`tri_may_split`] on the packed corners of a tri inside the guard band.
#[inline(always)]
fn hot_may_split(xy: [u32; 3], zmin: u32, zmax: u32) -> bool {
    let (dz, sum) = ((zmax - zmin) as i32, (zmax + zmin) as i32);
    // No edge inside the guard band reaches 1024 px.
    const { assert!(GX1 - GX0 < 1024 && GY1 - GY0 < 1024) };
    if dz * (1024 / (2 * WARP_PX)) <= sum {
        return false;
    }
    let (x, y) = (xy.map(|v| v as i16 as i32), xy.map(|v| v as i32 >> 16));
    let span = |v: [i32; 3]| v[0].max(v[1]).max(v[2]) - v[0].min(v[1]).min(v[2]);
    let l = span(x).max(span(y));
    l > SPLIT_MIN_PX && l * dz > 2 * WARP_PX * sum
}

/// Depth-cue a vertex colour toward the far colour by `f` (of 256): exactly [`fog_blend`], since both are the floor
/// of the same Q12 sum. The far colour holds the target times 16.
#[inline(always)]
fn cue(colour: u32, f: u32) -> u32 {
    #[cfg(target_arch = "mips")]
    {
        let out: u32;
        // SAFETY: register moves and DPCS. IR0 is written two instructions before it, RGB2 read nine after.
        unsafe {
            core::arch::asm!(
                ".word {c}", ".word {f}", ".word 0", ".word 0", ".word {dpcs}",
                ".word 0", ".word 0", ".word 0", ".word 0", ".word 0", ".word 0", ".word 0", ".word 0",
                ".word {read}", ".word 0",
                c = const psx_hw::gte::mtc2(8, 6), f = const psx_hw::gte::mtc2(9, 8),
                dpcs = const psx_hw::gte::command::DPCS, read = const psx_hw::gte::mfc2(8, 22),
                inout("$8") colour => out, in("$9") f << 4,
                options(nostack, nomem, preserves_flags)
            );
        }
        out
    }
    #[cfg(not(target_arch = "mips"))]
    {
        psx_gte::write_data!(6, colour);
        psx_gte::write_data!(8, f << 4);
        psx_gte::host::execute(psx_gte::encoding::command::DPCS);
        psx_gte::read_data!(22)
    }
}

/// [`cue`] of three colours by [`fog_f`] of their depths (below 0x10000, fog on): the next corner's factor is looked up
/// while the GTE works on the last one's colour. No test for a depth before the fog: the table's samples there are zero.
#[inline(always)]
fn cue_three(colours: [u32; 3], z: [u32; 3]) -> [u32; 3] {
    #[cfg(target_arch = "mips")]
    {
        let [mut a, mut b, mut c] = colours;
        // SAFETY: reads the table within its length and moves registers. IR0 is written two instructions before each DPCS,
        // and eight pass before the next access. The asm names no HI/LO clobber (Rust has no such register): the compiler
        // keeps no product across it, and two instructions separate each `mflo` from the next `mult`.
        unsafe {
            core::arch::asm!(
                ".set push", ".set noreorder",
                "srl {n}, {z0}, 6", "andi {n}, {n}, 0x3FE", "addu {n}, {lut}, {n}", "lhu $11, 0({n})", "lhu {n}, 2({n})",
                "andi {w}, {z0}, 127", "subu {n}, {n}, $11", "mult {n}, {w}",
                "srl {n}, {z1}, 6", "andi {n}, {n}, 0x3FE", "addu {n}, {lut}, {n}", "lhu $12, 0({n})", "lhu {n}, 2({n})",
                "mflo {w}", "sra {w}, {w}, 7", "addu $11, $11, {w}", "sll $11, $11, 4",
                ".word {c0}", ".word {f0}", "andi {w}, {z1}, 127", "subu {n}, {n}, $12", ".word {dpcs}", "mult {n}, {w}",
                "srl {n}, {z2}, 6", "andi {n}, {n}, 0x3FE", "addu {n}, {lut}, {n}", "lhu $13, 0({n})", "lhu {n}, 2({n})",
                "mflo {w}", "sra {w}, {w}, 7", "addu $12, $12, {w}", "sll $12, $12, 4",
                ".word {c1}", ".word {f1}", "andi {w}, {z2}, 127", "subu {n}, {n}, $13", ".word {dpcs}", "mult {n}, {w}",
                "nop", "nop", "nop",
                "mflo {w}", "sra {w}, {w}, 7", "addu $13, $13, {w}", "sll $13, $13, 4",
                ".word {c2}", ".word {f2}", "nop", "nop", ".word {dpcs}",
                "nop", "nop", "nop", "nop", "nop", "nop", "nop", "nop",
                ".word {r0}", ".word {r1}", ".word {r2}", "nop",
                ".set pop",
                c0 = const psx_hw::gte::mtc2(8, 6), f0 = const psx_hw::gte::mtc2(11, 8),
                c1 = const psx_hw::gte::mtc2(9, 6), f1 = const psx_hw::gte::mtc2(12, 8),
                c2 = const psx_hw::gte::mtc2(10, 6), f2 = const psx_hw::gte::mtc2(13, 8),
                r0 = const psx_hw::gte::mfc2(8, 20), r1 = const psx_hw::gte::mfc2(9, 21), r2 = const psx_hw::gte::mfc2(10, 22),
                dpcs = const psx_hw::gte::command::DPCS,
                z0 = in(reg) z[0], z1 = in(reg) z[1], z2 = in(reg) z[2], lut = in(reg) core::ptr::addr_of!(FOG_LUT),
                n = out(reg) _, w = out(reg) _,
                inout("$8") a, inout("$9") b, inout("$10") c, out("$11") _, out("$12") _, out("$13") _,
                options(nostack, readonly, preserves_flags)
            );
        }
        [a, b, c]
    }
    #[cfg(not(target_arch = "mips"))]
    [0, 1, 2].map(|k| cue(colours[k], fog_f(z[k] as i32) as u32))
}
const _: () = assert!(FOG_LUT_SHIFT == 7);

/// How the draw loop shades a material.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Shade {
    /// The vertex shade halved, then fog.
    Half,
    /// The vertex shade times the prim colour, halved, then fog.
    Prim,
    /// One colour for every vertex (`Material::flat`), then fog.
    Constant,
    /// Anything else: [`final_color`] per vertex.
    Full,
    /// Not drawn by the loop.
    Leave,
}

/// What stays the same over a run of triangles with one material word and texture.
struct Material<'a> {
    words: [u32; 2],
    base: &'a TexSlot,
    key: Key,
    flat: u32,
    shade: Shade,
}

/// Resolve the material of the triangle words `t`, unless it is the last one's.
#[inline(always)]
fn material(ctx: &mut Ctx, t: [u32; 2]) {
    if (ctx.m.words[0] ^ t[0]) >> 24 != 0 || ctx.m.words[1] != t[1] {
        new_material(ctx, t);
    }
}

#[inline(never)]
fn new_material(ctx: &mut Ctx, t: [u32; 2]) {
    let slots = ctx.slots;
    let m = &mut ctx.m;
    m.words = t;
    m.shade = Shade::Leave;
    // SAFETY: the two words are a `Tri` read from the mesh.
    let tri: Tri = unsafe { core::mem::transmute(t) };
    let use_tex = is_textured(&tri, slots);
    m.key = color_key(&tri, use_tex, false, ctx.actor);
    if !use_tex || DEV_LEAF {
        return;
    }
    let base = &slots[tri.tex_id as usize];
    m.base = base;
    m.shade = if tri.flags & TRI_NO_SHADE != 0 {
        // The shade is not read: any vertex gives the colour.
        m.flat = unfogged(m.key, slots);
        Shade::Constant
    } else if unsafe { MODEL_TINT } == 0x80_8080 {
        if t[1] >> 8 == 0x00FF_FFFF { Shade::Half } else { Shade::Prim }
    } else {
        Shade::Full
    };
    let fog = unsafe { FOG_RGB };
    let far = |f: u8, i: u16| ((((f as i32) * ((i & 0x0FFF) as i32)) >> 8).min(255) as u32) << 4;
    psx_gte::write_control!(21, far(fog.0, base.fog_inv[0]));
    psx_gte::write_control!(22, far(fog.1, base.fog_inv[1]));
    psx_gte::write_control!(23, far(fog.2, base.fog_inv[2]));
}

/// Does the triangle draw with a texture (else its packets go to the flat pool)?
#[inline(always)]
fn is_textured(t: &Tri, slots: &[TexSlot]) -> bool {
    !t.is_flat_color() && slots.get(t.tex_id as usize).map_or(false, |s| s.valid)
}

/// The diagnostic builds that change what a textured triangle packs use [`emit_plain`] for all of them.
const DEV_LEAF: bool = cfg!(any(feature = "fog2pass", feature = "lodviz"));

/// The final colour of a vertex of the current material: [`final_color`] with the material resolved once.
#[inline(always)]
fn vertex_color(m: &Material, word: u32, z: i32, slots: &[TexSlot]) -> u32 {
    let c = match m.shade {
        Shade::Half => room_color::half_word(word),
        Shade::Prim => room_color::prim_word(word, m.words[1] >> 8),
        Shade::Constant => m.flat,
        _ => return final_color(word, m.key, z, slots),
    };
    if unsafe { FOG_K == 0 || z <= CLEAR_THROUGH } { c } else { cue(c, fog_f(z) as u32) }
}

/// [`final_color`] at the eye, where there is no fog, for a material that ignores the shade.
#[inline(always)]
fn unfogged(key: Key, slots: &[TexSlot]) -> u32 {
    final_color(0, key, 0, slots)
}

/// The three shades of a triangle whose colours are not lit normals.
#[inline(never)]
fn plain_shades(c: [&crate::prm::Color; 3], given: bool) -> [u32; 3] {
    c.map(|c| if given { color_word(c) } else {
        let (r, g, b) = lit(c);
        pack_color((r as u8, g as u8, b as u8))
    })
}

/// Draw the triangles from `from` on, up to the first this loop leaves to [`room_corners`]: one with a corner behind
/// the eye or outside the guard band, one an edge of which may have to split, a wide or an untextured one. Returns its
/// index (or the count). Everything it draws is a whole triangle, packed in order.
/// Rejection, colours and packet share one loop small enough for the instruction cache.
///
/// # Safety
/// The triangles' corners index `s.hot` and the vertex arrays.
#[inline(never)]
unsafe fn draw_whole(ctx: &mut Ctx, s: &Source, from: usize) -> usize {
    let (hot, pos, uv, col) = (s.hot as *const u8, s.pos.as_ptr(), s.uv.as_ptr() as *const u16, s.col.as_ptr());
    let first = s.tris.as_ptr() as *const u32;
    let mut t = first.add(2 * from);
    let end = first.add(2 * s.tris.len());
    while t != end {
        let i = *t;
        let a = &*(hot.add((i << 3 & 0x7F8) as usize) as *const HotVert);
        let b = &*(hot.add((i >> 5 & 0x7F8) as usize) as *const HotVert);
        let c = &*(hot.add((i >> 13 & 0x7F8) as usize) as *const HotVert);
        let w = [a.w, b.w, c.w];
        // Behind the eye, or beyond one screen edge, with all three corners.
        if w[0] & w[1] & w[2] & (HV_SCREEN | HV_BEHIND) != 0 {
            if TRACE_ROOM { ctx.st.offscreen = ctx.st.offscreen.saturating_add(1); }
            t = t.add(2);
            continue;
        }
        let any = w[0] | w[1] | w[2];
        if any & (HV_GUARD | HV_BEHIND) != 0 {
            if any & HV_LAZY == 0 || !beyond_one_edge(s.hot, pos, i) {
                break;
            }
            if TRACE_ROOM { ctx.st.offscreen = ctx.st.offscreen.saturating_add(1); }
            t = t.add(2);
            continue;
        }
        let xy = [a.scr, b.scr, c.scr];
        let f = facing(t, xy, w);
        if f.area >= 0 && ctx.cull && f.material & crate::prm::TRI_DOUBLE_SIDED as u32 == 0 {
            if TRACE_ROOM { ctx.st.back += 1; }
            t = t.add(2);
            continue;
        }
        if ctx.depth != 0 && hot_may_split(xy, f.zmin, f.zmax) {
            break;
        }
        material(ctx, [i, f.material]);
        if ctx.m.shade == Shade::Leave {
            break;
        }
        // A blended tri that hangs over a screen edge is cut like its neighbours (see [`screen_cut`]).
        if f.material & TRI_BLENDS as u32 != 0 && any & HV_SCREEN != 0 {
            break;
        }
        let (ia, ib, ic) = ((i & 255) as usize, (i >> 8 & 255) as usize, (i >> 16 & 255) as usize);
        let mat = &ctx.m;
        let n = ctx.c.tex;
        if n >= ctx.tex_cap {
            ctx.st.budget += 1;
            t = t.add(2);
            continue;
        }
        let z = w.map(|w| w & 0xFFFF);
        let flags = f.material as u8;
        // Shades.
        let mut fin = [mat.flat; 3];
        if mat.shade != Shade::Constant {
            let corner = [&*col.add(ia), &*col.add(ib), &*col.add(ic)];
            let raw = if flags & TRI_LIT != 0 && !s.prelit {
                light_three(color_word(corner[0]), color_word(corner[1]), color_word(corner[2]))
            } else {
                plain_shades(corner, flags & TRI_LIT != 0)
            };
            if mat.shade == Shade::Half {
                fin = raw.map(room_color::half_word);
            } else if mat.shade == Shade::Prim {
                fin = raw.map(#[inline(always)] |c| room_color::prim_word(c, f.material >> 8));
            } else {
                for k in 0..3 {
                    fin[k] = final_color(raw[k], mat.key, z[k] as i32, ctx.slots);
                }
            }
        }
        if mat.shade != Shade::Full && f.zmax as i32 > CLEAR_THROUGH && FOG_K != 0 {
            fin = cue_three(fin, z);
        }
        // Texture words at the mip level the areas pick.
        let extra = |i: usize| (*pos.add(i)).pad;
        let (slot, words) = if ctx.chunk_wide && (extra(ia) ^ extra(ib)) | (extra(ib) ^ extra(ic)) != 0 {
            // A wide tri ([`tri_is_wide`]): [`wide_whole`] picks both, unless it has to be cut.
            let Some(slot) = wide_whole(ctx, s, i, f.area) else { break };
            (slot, ctx.wide_words)
        } else {
            let t3 = [*uv.add(ia) as u32, *uv.add(ib) as u32, *uv.add(ic) as u32];
            let (slot, lod) = if mat.base.mip[0] == NO_MIP {
                (mat.base, 0)
            } else {
                let (u, v) = (t3.map(|w| (w & 255) as i32), t3.map(|w| (w >> 8) as i32));
                let tex2 = (u[1] - u[0]) * (v[2] - v[0]) - (u[2] - u[0]) * (v[1] - v[0]);
                mip_by_area(mat.base, ctx.slots, tex2.abs(), f.area.abs())
            };
            (slot, t3.map(|w| (w >> lod) & (0xFF00 | (255 >> lod))))
        };
        put_packet(ctx, slot, n, flags, xy, z, words, fin);
        t = t.add(2);
    }
    t.offset_from(first) as usize / 2
}

/// [`wide_resolve`] for the triangle with the index word `i`, of the current material and the screen area `area`.
///
/// # Safety
/// The triangle's corners index the vertex arrays.
#[inline(never)]
#[optimize(size)]
unsafe fn wide_whole<'a>(ctx: &mut Ctx<'a>, s: &Source, i: u32, area: i32) -> Option<&'a TexSlot> {
    let texel = |k: u32| {
        let k = (k & 255) as usize;
        let w = *(s.uv.as_ptr().add(k) as *const u16) as u32;
        // `pad` holds bits 8 and 9 of U, then of V ([`mv_prepare`]).
        let e = (*s.pos.as_ptr().add(k)).pad as u32;
        w & 255 | (e & 3) << 8 | (w & 0xFF00) << 8 | (e & 12) << 22
    };
    wide_resolve(ctx, ctx.m.base, [texel(i), texel(i >> 8), texel(i >> 16)], area.abs())
}

/// Pack textured triangle `n` of the pool and link it by its depths `z`.
#[inline(always)]
unsafe fn put_packet(ctx: &mut Ctx, slot: &TexSlot, n: usize, flags: u8, xy: [u32; 3], z: [u32; 3], uv: [u32; 3], fin: [u32; 3]) {
    let m = ctx.mat.get(slot, flags).words;
    let mut otz = (((ctx.order.depth(flags & crate::prm::TRI_MODE_MASK, z[0], z[1], z[2]) * OT_LEN as u32) >> ctx.ot_shift) as usize)
        .clamp(1, OT_LEN - 1);
    if flags & 0x82 != 0 {
        otz = late_slot(flags, otz, ctx.order.is_room());
    }
    if !ctx.order.is_room() {
        otz = otz.saturating_sub(ENTITY_OT_BIAS).max(1);
    }
    core::ptr::addr_of_mut!(PRIMS_TEX).cast::<TriTexturedGouraud>().add(n).write(TriTexturedGouraud {
        tag: 0,
        tex_window: m[0],
        color0_cmd: m[1] | fin[0],
        v0: xy[0],
        uv0_clut: uv[0] | m[2],
        color1: fin[1],
        v1: xy[1],
        uv1_tpage: uv[1] | m[3],
        color2: fin[2],
        v2: xy[2],
        uv2: uv[2],
    });
    entity_put(ctx.order.is_room(), false, n, otz, z[0] + z[1] + z[2], flags);
    ctx.c.tex = n + 1;
}

/// Queue a whole triangle inside the guard band for [`draw_leaves`]. Nonzero: a wide triangle that has to be cut
/// first, along the edge the split mask names.
unsafe fn leaf(ctx: &mut Ctx, a: &MVert, b: &MVert, c: &MVert) -> u8 {
    if ctx.bg_proxy || ctx.m.shade == Shade::Leave {
        ctx.wide_cut = 0;
        emit_plain(ctx, a, b, c);
        return core::mem::take(&mut ctx.wide_cut);
    }
    let n = ctx.leaves as usize;
    if ctx.c.tex + n >= ctx.tex_cap {
        ctx.st.budget += 1;
        return 0;
    }
    let q = core::ptr::addr_of_mut!(MV_SCRATCH.room.leaves).cast::<Leaf3>().add(n);
    (*q).v = [a, b, c];
    (*q).lod = LOD_FREE;
    if ctx.chunk_wide && tri_is_wide(a, b, c) {
        if wide_corners(ctx, a, b, c) {
            return core::mem::take(&mut ctx.wide_cut);
        }
        (*q).lod = ctx.wide_lod as u32;
        (*q).words = ctx.wide_words;
    }
    ctx.leaves = n as u16 + 1;
    if n + 1 == LEAVES {
        flush_leaves(ctx);
    }
    0
}

/// Draw what [`leaf`] queued, on the scratchpad stack.
#[inline(never)]
unsafe fn flush_leaves(ctx: &mut Ctx) {
    if ctx.leaves != 0 {
        // SAFETY: as for `draw_whole`; the callers are on the ordinary stack.
        ROOM_STACK::run(#[inline(always)] || draw_leaves(ctx));
    }
}

#[inline(never)]
unsafe fn draw_leaves(ctx: &mut Ctx) {
    let mut q = core::ptr::addr_of!(MV_SCRATCH.room.leaves).cast::<Leaf3>();
    let end = q.add(ctx.leaves as usize);
    let flags = ctx.m.words[1] as u8;
    let mut n = ctx.c.tex;
    while q != end {
        let l = &*q;
        let (a, b, c) = (&*l.v[0], &*l.v[1], &*l.v[2]);
        let xy = [a.scr, b.scr, c.scr];
        let (slot, words) = if l.lod == LOD_FREE {
            let uv = [a.uv_word(), b.uv_word(), c.uv_word()];
            let (slot, lod) = pick_leaf_mip(ctx.m.base, ctx.slots, uv, xy.map(sk_xy));
            (slot, uv.map(|w| (w >> lod) & (0xFF00 | (255 >> lod))))
        } else {
            (slot_at(ctx.m.base, ctx.slots, l.lod as u8), l.words)
        };
        let z = room_depth::corners(a.sz, b.sz, c.sz);
        put_packet(ctx, slot, n, flags, xy, [z.0, z.1, z.2], words, [a.fin, b.fin, c.fin]);
        n += 1;
        q = q.add(1);
    }
    ctx.leaves = 0;
}

/// The full record of chunk vertex `i` (colour left for [`room_corners`]).
#[inline(never)]
unsafe fn room_vertex(m: &mut MVert, s: &Source, i: usize) {
    let p = s.pos.as_ptr().add(i) as *const u32;
    let (w0, w1) = (*p, *p.add(1));
    mv_prepare(m, w0, w1, *(s.uv.as_ptr().add(i) as *const u16));
    let v = *s.hot.add(i);
    if v.w & (HV_GUARD | HV_BEHIND) != 0 {
        let p = scene::project_vertex_scheduled(Vec3I16::new(w0 as i16, (w0 >> 16) as i16, w1 as i16));
        // No raster offset: the scratch may hold anything.
        m.set_word::<10>(0);
        mv_finish(m, &p, SOFT_PROJ_H);
        return;
    }
    m.sx = v.scr as i16 as i32;
    m.sy = v.scr as i32 >> 16;
    m.sz = (v.w & 0xFFFF) as i32;
    m.scr = v.scr;
    // The outcode, in front of the eye, no raster offset.
    m.set_word::<10>(screen_bits(m.sx, m.sy) as u32);
}

/// A triangle [`draw_whole`] leaves: its corners as full vertices, then the test and the emitter a whole or a cut
/// triangle takes. `ctx.depth` is the draw's subdivision depth.
#[inline(never)]
#[optimize(size)]
unsafe fn room_corners(ctx: &mut Ctx, s: &Source, k: usize) {
    let t = &s.tris[k];
    let i = t.indices();
    let w = i.map(|i| (*s.hot.add(i)).w);
    if w[0] & w[1] & w[2] & (HV_SCREEN | HV_BEHIND) != 0
        || (w[0] | w[1] | w[2]) & HV_LAZY != 0 && beyond_one_edge(s.hot, s.pos.as_ptr(), *(t as *const Tri as *const u32)) {
        return;
    }
    let v = &mut *s.corners;
    for k in 0..3 {
        room_vertex(&mut v[k], s, i[k]);
    }
    let any = w[0] | w[1] | w[2];
    if any & HV_BEHIND == 0 && ctx.cull && !t.is_double_sided() && back_facing_mv(&v[0], &v[1], &v[2]) {
        if TRACE_ROOM { ctx.st.back += 1; }
        return;
    }
    let words: [u32; 2] = core::mem::transmute(*t);
    material(ctx, words);
    #[cfg(feature = "fog2pass")]
    {
        // Two-pass fog only where it shows (see [`FOG2_MIN_F`]).
        ctx.fog2 = fog2(t, ctx.m.key.lo & KEY_TEX != 0) && v[0].sz.max(v[1].sz).max(v[2].sz) >= FOG2_Z;
        ctx.m.key = color_key(t, ctx.m.key.lo & KEY_TEX != 0, ctx.fog2, ctx.actor);
        ctx.m.words[1] = !words[1];
    }
    // A lit tri's colours are normals: relight them from the env rig (or their shades, when given).
    let c = i.map(#[inline(always)] |i| &*s.col.as_ptr().add(i));
    let raw = if t.is_lit() && !s.prelit {
        light_three(color_word(c[0]), color_word(c[1]), color_word(c[2]))
    } else {
        plain_shades(c, t.is_lit())
    };
    for k in 0..3 {
        v[k].set_word::<11>(raw[k] << 8);
        v[k].fin = vertex_color(&ctx.m, raw[k] & 0xFF_FFFF, v[k].sz, ctx.slots);
        v[k].key = ctx.m.key;
    }
    ctx.tri = *t;
    ctx.made = 0;
    let (a, b, c) = (&v[0], &v[1], &v[2]);
    // A wide tri that needs cutting is not queued: the subdivision takes it.
    if any & (HV_BEHIND | HV_GUARD) != 0 || t.flags & TRI_BLENDS != 0 && any & HV_SCREEN != 0 || tri_may_split(ctx.depth, a, b, c)
        || leaf(ctx, a, b, c) != 0 {
        subdivide(ctx, a, b, c);
    }
    flush_leaves(ctx);
}

/// Could any edge of this (in-front) tri pass [`edges_to_split`]? Uses the
/// tri's whole screen extent and depth spread, which bound every edge's, so a
/// `false` here is exact; a `true` just means run the per-edge tests.
#[inline]
fn tri_may_split(depth: u8, a: &MVert, b: &MVert, cc: &MVert) -> bool {
    if depth == 0 {
        return false;
    }
    let xmin = a.sx.min(b.sx).min(cc.sx);
    let xmax = a.sx.max(b.sx).max(cc.sx);
    let ymin = a.sy.min(b.sy).min(cc.sy);
    let ymax = a.sy.max(b.sy).max(cc.sy);
    let l = (xmax - xmin).max(ymax - ymin);
    if l <= SPLIT_MIN_PX {
        return false;
    }
    let zmin = a.sz.min(b.sz).min(cc.sz);
    let zmax = a.sz.max(b.sz).max(cc.sz);
    l * (zmax - zmin) > 2 * WARP_PX * (zmax + zmin)
}

/// Insert one screen-space triangle (true, unclamped coords) into the ordering
/// table as a textured or flat primitive. The slow path for CLIPPED tris:
/// colours arrive as the raw shade + depth and are finalised per corner here
/// (exactly as the per-vertex cache does for unclipped ones); UVs are raw.
#[optimize(size)]
fn emit_tri(ctx: &mut Ctx, sv: &[SVert; 3]) {
    let t = &ctx.tri;
    let use_tex = !t.is_flat_color() && ctx.slots.get(t.tex_id as usize).map_or(false, |s| s.valid);
    let key = color_key(t, use_tex, ctx.fog2, ctx.actor);
    let fin = |s: &SVert| {
        if s.fin & FIN_VALID != 0 {
            return (s.fin as u8, (s.fin >> 8) as u8, (s.fin >> 16) as u8);
        }
        let rgb = [
            s.rgb.0.clamp(0, 255) as u8,
            s.rgb.1.clamp(0, 255) as u8,
            s.rgb.2.clamp(0, 255) as u8,
        ];
        final_rgb(rgb, key, s.z, ctx.slots)
    };
    let leaf = Leaf {
        screen: [
            (sv[0].x as i16, sv[0].y as i16),
            (sv[1].x as i16, sv[1].y as i16),
            (sv[2].x as i16, sv[2].y as i16),
        ],
        uvs: if ctx.wide {
            [sv[0].uv, sv[1].uv, sv[2].uv]
        } else {
            [
                (sv[0].uv.0 as u8 as i32, sv[0].uv.1 as u8 as i32),
                (sv[1].uv.0 as u8 as i32, sv[1].uv.1 as u8 as i32),
                (sv[2].uv.0 as u8 as i32, sv[2].uv.1 as u8 as i32),
            ]
        },
        colors: [fin(&sv[0]), fin(&sv[1]), fin(&sv[2])],
        z: [sv[0].z, sv[1].z, sv[2].z],
    };
    emit_packet(ctx, use_tex, &leaf);
}

/// A screen triangle ready to pack: positions, texel coords, final colours and
/// the depths it sorts by.
struct Leaf {
    screen: [(i16, i16); 3],
    /// Texel coordinates: the stored u8 values widened, or for a wide tri the true ones.
    uvs: [(i32, i32); 3],
    colors: [(u8, u8, u8); 3],
    z: [i32; 3],
}

#[derive(Clone, Copy, Default)]
struct ProxyVert {
    x: i32,
    y: i32,
    z: i32,
}

/// Perspective depth along a projected straight edge. Screen X/Y interpolate
/// linearly, while reciprocal view Z interpolates linearly. Using an ordinary
/// Z lerp would place clipped and subdivided furniture too far away.
#[inline(never)]
fn proxy_screen_z(a: i32, b: i32, num: i32, den: i32) -> i32 {
    if den == 0 || a <= 0 || b <= 0 { return a.max(b); }
    let (n, d) = if den < 0 { (Wide::of(num).negate(), Wide::of(den).negate()) } else { (Wide::of(num), Wide::of(den)) };
    let denom = d.sub_w(n).times(b).add_w(n.times(a));
    if !denom.is_positive() { return a.max(b); }
    crate::wdiv::div_fit(Wide::mul(a, b).mul_w(d).add_w(denom.sar(1)), denom)
}

/// [`proxy_screen_z`] halfway along the edge. Depths up to 32768 take one multiply and one divide.
fn proxy_half_z(a: i32, b: i32) -> i32 {
    if ((a - 1) | (b - 1)) as u32 >= 0x8000 { return proxy_screen_z(a, b, 1, 2); }
    let (a, b) = (a as u32, b as u32);
    ((2 * a * b + (a + b) / 2) / (a + b)) as i32
}

/// Clip a projected proxy polygon to one edge of the two background texture
/// pages. Intersections stay on the same screen-space edge as the photographed
/// pixels. The Z estimate is used only to choose an ordering-table bucket.
fn proxy_clip(src: &[ProxyVert; 8], n: usize, dst: &mut [ProxyVert; 8], axis: u8, edge: i32, keep_ge: bool) -> usize {
    if n == 0 { return 0; }
    let mut m = 0;
    let mut prev = src[n - 1];
    let mut prev_in = if keep_ge { (if axis == 0 { prev.x } else { prev.y }) >= edge } else { (if axis == 0 { prev.x } else { prev.y }) <= edge };
    for &cur in &src[..n] {
        let cur_axis = if axis == 0 { cur.x } else { cur.y };
        let cur_in = if keep_ge { cur_axis >= edge } else { cur_axis <= edge };
        if cur_in != prev_in {
            // From the same end for both triangles of an edge: `mul_div` rounds towards the end it starts from.
            let (from, to) = if prev_in == keep_ge { (cur, prev) } else { (prev, cur) };
            let at = if axis == 0 { from.x } else { from.y };
            // Not 0: one end is inside and the other is not.
            let den = if axis == 0 { to.x } else { to.y } - at;
            let lerp = |a: i32, b: i32| a + crate::wdiv::mul_div(b - a, edge - at, den);
            let z = proxy_screen_z(from.z, to.z, edge - at, den);
            dst[m] = if axis == 0 {
                ProxyVert { x: edge, y: lerp(from.y, to.y), z }
            } else {
                ProxyVert { x: lerp(from.x, to.x), y: edge, z }
            };
            m += 1;
        }
        if cur_in {
            dst[m] = cur;
            m += 1;
        }
        prev = cur;
        prev_in = cur_in;
    }
    m
}

fn proxy_packet(ctx: &mut Ctx, v: [ProxyVert; 3], page: usize) {
    use psx_gpu::prim::TriTextured;
    // Page clipping and the integer split can leave a line on a seam.
    // These screen coordinates are clipped to 320x240, so both products fit.
    if (v[1].x-v[0].x)*(v[2].y-v[0].y) == (v[2].x-v[0].x)*(v[1].y-v[0].y) {
        return;
    }
    // A proxy samples raw texels, so the two extra Gouraud colours are
    // unused. Store FT3 packets consecutively, retaining each E2 command
    // since actor draws can change the window between any two triangles.
    // This pass only emits proxy packets. Keep the public cursor in whole
    // GT3 slots so models and the retained OT always start beyond our tail.
    const FT: usize = core::mem::size_of::<TriTextured>();
    const GT: usize = core::mem::size_of::<TriTexturedGouraud>();
    let n = ctx.st.textured as usize;
    let start = ctx.c.tex - (n * FT).div_ceil(GT);
    let end = start + ((n + 1) * FT).div_ceil(GT);
    if end > ctx.tex_cap {
        ctx.st.budget += 1;
        return;
    }
    let z = [v[0].z, v[1].z, v[2].z];
    let sortz = z[0].max(z[1]).max(z[2]).clamp(0, 0xFFFF) as u32;
    let otz = ((sortz * OT_LEN as u32) >> ctx.ot_shift).clamp(1, (OT_LEN - 1) as u32) as usize;
    // Split inside the first 256-texel page. The x=128 seam and the bottom
    // y=240 boundary are representable UVs, preserving the exact affine
    // screen-to-background mapping at every clipped vertex.
    let page_x = if page == 0 { 320 } else { 448 };
    let tp = TexturePage::new(page_x, 0, TextureDepth::Bit15);
    let packet = TriTextured::with_material(
        v.map(|p| (p.x as i16, p.y as i16)),
        v.map(|p| ((p.x - if page == 0 { 0 } else { 128 }) as u8, p.y as u8)),
        TextureMaterial::new(0, tp.uv_word(0)).with_raw_texture(true),
    );
    // SAFETY: both packet types are word-aligned. The rounded end fits below
    // the live skeleton packets. No other writer reuses this prefix until
    // the GPU has finished and the retained list is retired.
    unsafe {
        let at = core::ptr::addr_of_mut!(PRIMS_TEX).cast::<TriTexturedGouraud>()
            .add(start).cast::<TriTextured>().add(n);
        at.write(packet);
        ot_add(otz, &mut *at, TriTextured::WORDS);
    }
    ctx.c.tex = end;
    ctx.st.textured += 1;
    #[cfg(feature = "noactors")]
    unsafe { OOT_BG_PROXY_PRIMS += 1; }
}

const PROXY_LEFT: u8 = 8;

/// Bound the depth range of a photographed proxy primitive before assigning
/// its OT slot. Sorting a whole furniture face by its farthest vertex leaves
/// its near edge behind Link even when that edge is physically in front.
/// The split changes only ordering: each child still samples its own screen
/// coordinates from the same baked photograph. `level` is the depth of the
/// split, plus [`PROXY_LEFT`] for a face whose cross product is above 0.
#[optimize(size)]
fn proxy_split(ctx: &mut Ctx, v: [ProxyVert; 3], page: usize, level: u8) {
    let dz = [
        (v[0].z - v[1].z).abs(),
        (v[1].z - v[2].z).abs(),
        (v[2].z - v[0].z).abs(),
    ];
    let (edge, span) = if dz[0] >= dz[1] && dz[0] >= dz[2] {
        (0, dz[0])
    } else if dz[1] >= dz[2] {
        (1, dz[1])
    } else {
        (2, dz[2])
    };
    if level & 7 == 4 || span <= 16 {
        proxy_packet(ctx, v, page);
        return;
    }
    let (a, b, c) = match edge {
        0 => (v[0], v[1], v[2]),
        1 => (v[1], v[2], v[0]),
        _ => (v[2], v[0], v[1]),
    };
    let (x, y) = ((a.x + b.x) / 2, (a.y + b.y) / 2);
    if (x == a.x && y == a.y) || (x == b.x && y == b.y) {
        proxy_packet(ctx, v, page);
        return;
    }
    // The neighbour across the edge may be drawn whole: the cut goes on the edge or just outside it, as for a room's wide triangles.
    let (x, y) = crate::wide_uv::half_edge((a.x, a.y), (b.x, b.y), level & PROXY_LEFT != 0);
    let mid = ProxyVert { x, y, z: proxy_half_z(a.z, b.z) };
    proxy_split(ctx, [a, mid, c], page, level + 1);
    proxy_split(ctx, [mid, b, c], page, level + 1);
}

/// The room's mesh is a depth proxy. Texture each projected polygon with the
/// matching background pixel, then sort it beside Link in the normal OT.
#[optimize(size)]
fn emit_proxy(ctx: &mut Ctx, leaf: &Leaf) {
    // Almost every proxy tri lies wholly inside one background page: the page seam is x = 128 and the photograph is
    // 320 x 240. The general path below would then clip the one page that holds it against four edges, change
    // nothing, and clip the other page away at its first edge; this sends the tri straight to the split, which is
    // what that path hands it (the same three vertices in the same order). A vertex ON the seam takes the general
    // path, where both pages see it.
    let s = &leaf.screen;
    let (x0, y0, x1, y1, x2, y2) = (s[0].0 as i32, s[0].1 as i32, s[1].0 as i32, s[1].1 as i32, s[2].0 as i32, s[2].1 as i32);
    let level = if (x1 - x0) * (y2 - y0) > (y1 - y0) * (x2 - x0) { PROXY_LEFT } else { 0 };
    let (ymin, ymax) = (y0.min(y1).min(y2), y0.max(y1).max(y2));
    if ymin >= 0 && ymax <= 240 {
        let (xmin, xmax) = (x0.min(x1).min(x2), x0.max(x1).max(x2));
        let page = if xmin >= 0 && xmax < 128 {
            0
        } else if xmin > 128 && xmax <= 320 {
            1
        } else {
            usize::MAX
        };
        if page != usize::MAX {
            let v = [
                ProxyVert { x: x0, y: y0, z: leaf.z[0] },
                ProxyVert { x: x1, y: y1, z: leaf.z[1] },
                ProxyVert { x: x2, y: y2, z: leaf.z[2] },
            ];
            proxy_split(ctx, v, page, level);
            return;
        }
    }
    for page in 0..2 {
        let mut a = [ProxyVert::default(); 8];
        let mut b = [ProxyVert::default(); 8];
        for (i, (dst, &(x, y))) in a[..3].iter_mut().zip(&leaf.screen).enumerate() {
            *dst = ProxyVert { x: x as i32, y: y as i32, z: leaf.z[i] };
        }
        let mut n = 3;
        let (left, right) = if page == 0 { (0, 128) } else { (128, 320) };
        for (axis, edge, keep_ge) in [(0, left, true), (0, right, false), (1, 0, true), (1, 240, false)] {
            n = proxy_clip(&a, n, &mut b, axis, edge, keep_ge);
            if n < 3 { break; }
            core::mem::swap(&mut a, &mut b);
        }
        if n < 3 { continue; }
        for i in 1..n - 1 {
            proxy_split(ctx, [a[0], a[i], a[i + 1]], page, level);
        }
    }
}

/// A whole triangle inside the guard band that is not a plain textured one: untextured, or of a photographed
/// background's proxy (and in the diagnostic builds of [`DEV_LEAF`], any).
#[inline(never)]
fn emit_plain(ctx: &mut Ctx, a: &MVert, b: &MVert, cc: &MVert) {
    if ctx.bg_proxy {
        let leaf = Leaf {
            screen: [
                ((a.sx + a.dx as i32) as i16, (a.sy + a.dy as i32) as i16),
                ((b.sx + b.dx as i32) as i16, (b.sy + b.dy as i32) as i16),
                ((cc.sx + cc.dx as i32) as i16, (cc.sy + cc.dy as i32) as i16),
            ],
            uvs: [(0, 0); 3],
            colors: [(128, 128, 128); 3],
            z: [a.sz, b.sz, cc.sz],
        };
        emit_proxy(ctx, &leaf);
        return;
    }
    // Depth: far or average view-space Z (see `DEPTH_ORDER`) -> OT slot via
    // (z * OT_LEN) >> OT_SHIFT. Depths are >= NEAR_Z here; cap at 16 bits.
    let (z0, z1, z2) = room_depth::corners(a.sz, b.sz, cc.sz);
    let sortz = ctx.order.depth(ctx.tri.mode(), z0, z1, z2);
    let mut otz = ((sortz * OT_LEN as u32) >> ctx.ot_shift) as usize;
    otz = otz.clamp(1, OT_LEN - 1);
    if ctx.tri.flags & 0x82 != 0 {
        otz = late_slot(ctx.tri.flags, otz, ctx.order.is_room());
    }
    if !ctx.order.is_room() {
        otz = otz.saturating_sub(ENTITY_OT_BIAS).max(1);
    }
    #[cfg(feature = "emulator-telemetry")]
    unsafe {
        let a2 = (b.sx - a.sx) * (cc.sy - a.sy) - (cc.sx - a.sx) * (b.sy - a.sy);
        AREA_ACC = AREA_ACC.plus(a2.abs() / 2);
    }
    // The raster word (`sx + dx`, `sy + dy`) every producer keeps in `scr`; unpacked for the mip choice.
    let screen = [
        (a.scr as i16, (a.scr >> 16) as i16),
        (b.scr as i16, (b.scr >> 16) as i16),
        (cc.scr as i16, (cc.scr >> 16) as i16),
    ];
    if DEV_LEAF && a.key.lo & KEY_TEX != 0 {
        let n = ctx.c.tex;
        if n >= ctx.tex_cap {
            ctx.st.budget += 1;
            return;
        }
        #[cfg(feature = "fog2pass")]
        if a.key.lo & KEY_FOG2 != 0 && !fog_overlay(otz, &screen, [a.sz, b.sz, cc.sz]) {
            ctx.st.budget += 1;
        }
        let tex_id = ctx.tri.tex_id;
        let base = &ctx.slots[tex_id as usize];
        let uvs = [a.uv_word(), b.uv_word(), cc.uv_word()];
        // A wide tri (a corner's texel past 8 bits) gets its level and U|V words from
        // [`wide_resolve`], out of line so the tris that are not wide keep this emitter's registers
        // and frame to themselves.
        let wide = ctx.chunk_wide && tri_is_wide(a, b, cc);
        let (slot, lod) = if wide {
            if wide_corners(ctx, a, b, cc) {
                return;
            }
            (slot_at(base, ctx.slots, ctx.wide_lod), ctx.wide_lod)
        } else {
            pick_leaf_mip(base, ctx.slots, uvs, screen)
        };
        let m = ctx
            .mat
            .get(slot, ctx.tri.flags);
        // See `emit_packet` for the mip-level UV shift and why no origin is added.
        // Scale both byte lanes together. Drop the low V bits shifted
        // into U, giving exactly (u >> lod) | ((v >> lod) << 8).
        let mask = 0xff00u32 | (255 >> lod);
        let uvw = |uv: u32| (uv >> lod) & mask;
        let words = if wide { ctx.wide_words } else { [uvw(uvs[0]), uvw(uvs[1]), uvw(uvs[2])] };
        #[cfg(not(feature = "lodviz"))]
        let (c0, c1, c2) = (
            a.fin,
            b.fin,
            cc.fin,
        );
        #[cfg(feature = "lodviz")]
        let (c0, c1, c2) = {
            let c = pack_color(match lod {
                0 => (128, 128, 128),
                1 => (0, 128, 0),
                2 => (128, 128, 0),
                _ => (128, 0, 0),
            });
            (c, c, c)
        };
        let prim_packet = TriTexturedGouraud {
            tag: 0,
            tex_window: m.words[0],
            color0_cmd: m.words[1] | c0,
            v0: a.scr,
            uv0_clut: words[0] | m.words[2],
            color1: c1,
            v1: b.scr,
            uv1_tpage: words[1] | m.words[3],
            color2: c2,
            v2: cc.scr,
            uv2: words[2],
        };
        unsafe {
            PRIMS_TEX[n] = prim_packet;
            entity_put(ctx.order.is_room(), false, n, otz, z0 + z1 + z2, ctx.tri.flags);
        }
        ctx.c.tex = n + 1;
    } else {
        let n = ctx.c.flat;
        if n >= MAX_FLAT_PRIMS {
            ctx.st.budget += 1;
            return;
        }
        let prim_packet = TriGouraud::new(
            screen,
            [
                (a.fin as u8, (a.fin >> 8) as u8, (a.fin >> 16) as u8),
                (b.fin as u8, (b.fin >> 8) as u8, (b.fin >> 16) as u8),
                (cc.fin as u8, (cc.fin >> 8) as u8, (cc.fin >> 16) as u8),
            ],
        );
        unsafe {
            PRIMS_FLAT[n] = prim_packet;
            entity_put(ctx.order.is_room(), true, n, otz, z0 + z1 + z2, ctx.tri.flags);
        }
        ctx.c.flat = n + 1;
    }
}

/// Depth-sort + pack one primitive into the ordering table.
fn emit_packet(ctx: &mut Ctx, use_tex: bool, l: &Leaf) {
    if ctx.bg_proxy {
        emit_proxy(ctx, l);
        return;
    }
    // Depth: far or average view-space Z (see `DEPTH_ORDER`) -> OT slot via
    // (z * OT_LEN) >> OT_SHIFT. Depths are >= NEAR_Z here; cap at 16 bits.
    let (z0, z1, z2) = room_depth::corners(l.z[0], l.z[1], l.z[2]);
    let sortz = ctx.order.depth(ctx.tri.mode(), z0, z1, z2);
    let mut otz = ((sortz * OT_LEN as u32) >> ctx.ot_shift) as usize;
    otz = otz.clamp(1, OT_LEN - 1);
    if ctx.tri.flags & 0x82 != 0 {
        otz = late_slot(ctx.tri.flags, otz, ctx.order.is_room());
    }
    if !ctx.order.is_room() {
        otz = otz.saturating_sub(ENTITY_OT_BIAS).max(1);
    }
    #[cfg(feature = "emulator-telemetry")]
    unsafe {
        let s = &l.screen;
        let a2 = (s[1].0 as i32 - s[0].0 as i32) * (s[2].1 as i32 - s[0].1 as i32)
            - (s[2].0 as i32 - s[0].0 as i32) * (s[1].1 as i32 - s[0].1 as i32);
        AREA_ACC = AREA_ACC.plus(a2.abs() / 2);
    }

    if use_tex {
        let n = ctx.c.tex;
        if n >= ctx.tex_cap {
            ctx.st.budget += 1;
            return;
        }
        #[cfg(feature = "fog2pass")]
        if ctx.fog2 && !fog_overlay(otz, &l.screen, l.z) {
            ctx.st.budget += 1;
        }
        let tex_id = ctx.tri.tex_id;
        let base = &ctx.slots[tex_id as usize];
        let (slot, lod) = if ctx.wide {
            (slot_at(base, ctx.slots, ctx.wide_lod), ctx.wide_lod)
        } else {
            pick_mip(base, ctx.slots, &l.uvs, &l.screen)
        };
        let m = ctx
            .mat
            .get(slot, ctx.tri.flags);
        // Level `lod` is the base halved `lod` times, so texel coords shift down
        // by `lod`. No slot origin is added: the slot's texture window (GP0 E2)
        // already replaces the coordinate bits above the tile size with the
        // tile's position, and adding the origin as well could push a coordinate
        // past 255, where the GPU's affine u8 interpolation runs backwards across
        // the triangle instead of wrapping (a tile origin of 128 on a 32 texel
        // tile did exactly that on the stepping-stone sides).
        let uvw = |uv: (i32, i32)| (uv.0 as u8 >> lod) as u32 | (((uv.1 as u8 >> lod) as u32) << 8);
        let words = if ctx.wide {
            wide_words(slot, lod, &l.uvs).0
        } else {
            [uvw(l.uvs[0]), uvw(l.uvs[1]), uvw(l.uvs[2])]
        };
        #[cfg(not(feature = "lodviz"))]
        let colors = &l.colors;
        #[cfg(feature = "lodviz")]
        let colors = &{
            let c = match lod {
                0 => (128, 128, 128),
                1 => (0, 128, 0),
                2 => (128, 128, 0),
                _ => (128, 0, 0),
            };
            [c, c, c]
        };
        let s = &l.screen;
        let prim_packet = TriTexturedGouraud {
            tag: 0,
            tex_window: m.words[0],
            color0_cmd: m.words[1] | pack_color(colors[0]),
            v0: pack_vertex(s[0].0, s[0].1),
            uv0_clut: words[0] | m.words[2],
            color1: pack_color(colors[1]),
            v1: pack_vertex(s[1].0, s[1].1),
            uv1_tpage: words[1] | m.words[3],
            color2: pack_color(colors[2]),
            v2: pack_vertex(s[2].0, s[2].1),
            uv2: words[2],
        };
        unsafe {
            PRIMS_TEX[n] = prim_packet;
            entity_put(ctx.order.is_room(), false, n, otz, z0 + z1 + z2, ctx.tri.flags);
        }
        ctx.c.tex = n + 1;
    } else {
        let n = ctx.c.flat;
        if n >= MAX_FLAT_PRIMS {
            ctx.st.budget += 1;
            return;
        }
        let prim_packet = TriGouraud::new(l.screen, l.colors);
        unsafe {
            PRIMS_FLAT[n] = prim_packet;
            entity_put(ctx.order.is_room(), true, n, otz, z0 + z1 + z2, ctx.tri.flags);
        }
        ctx.c.flat = n + 1;
    }
}

// A pass emits one vertex per inside point and one per crossing. Each
// crossing touches one inside and one outside point, so there are at most
// 2*min(inside, outside) crossings. This also bounds nonconvex results
// from rounded intersections. The maximum is floor(3*n/2).
const fn clip_bound(n: usize) -> usize {
    n + n / 2
}

// Four passes at most, alternating destinations B, A, B, A. Starting
// from a triangle gives 4, 6, 9, 13. Skipping planes only shortens this.
// Keep scratch in BSS to avoid clearing arrays per clipped triangle.
const CLIP_B_LEN: usize = clip_bound(clip_bound(clip_bound(3)));
const CLIP_A_LEN: usize = clip_bound(CLIP_B_LEN);
static mut CLIP_A: [SVert; CLIP_A_LEN] = [EMPTY_SV; CLIP_A_LEN];
static mut CLIP_B: [SVert; CLIP_B_LEN] = [EMPTY_SV; CLIP_B_LEN];

#[cfg(test)]
#[test]
fn guard_buffers_cover_every_crossing_pattern() {
    let mut n = 3;
    for capacity in [CLIP_B_LEN, CLIP_A_LEN, CLIP_B_LEN, CLIP_A_LEN] {
        let mut maximum = 0;
        for mask in 0..(1usize << n) {
            let mut src = [EMPTY_SV; CLIP_B_LEN];
            let mut dst = [EMPTY_SV; CLIP_A_LEN];
            for (i, vertex) in src[..n].iter_mut().enumerate() {
                vertex.x = if mask & (1 << i) == 0 { -1 } else { 1 };
            }
            let count = clip_edge(&src, n, &mut dst[..capacity], Axis::X, 0, true);
            maximum = maximum.max(count);
        }
        assert_eq!(maximum, clip_bound(n));
        n = maximum;
    }
}

/// Visible screen rectangle (the GPU draw area), for trivial rejection of
/// triangles that lie wholly beyond one screen edge: they cover no pixel, so
/// they need neither splitting nor clipping nor a GPU packet.
const SCR_W: i32 = 320;
const SCR_H: i32 = 240;

/// Screen-rect outcode of a point: bit per screen edge it lies beyond.
#[inline]
fn scr_outcode(x: i32, y: i32) -> u8 {
    ((x < 0) as u8) | (((x >= SCR_W) as u8) << 1) | (((y < 0) as u8) << 2) | (((y >= SCR_H) as u8) << 3)
}

/// Guard-band outcode of a screen vertex: bit per plane it lies outside.
#[inline]
fn outcode(s: &SVert) -> u8 {
    ((s.x < GX0) as u8) | (((s.x > GX1) as u8) << 1) | (((s.y < GY0) as u8) << 2) | (((s.y > GY1) as u8) << 3)
}

/// Texel-area : screen-area thresholds (both as twice-areas, so the ratio is
/// texels per pixel squared) above which a triangle samples mip level 1 / 2 / 3.
/// Level `l` halves the texture `l` times, i.e. covers 4^l texels per level
/// texel, so the thresholds are 4^l: the level whose texels are closest to one
/// per pixel (the standard LOD rule, no bias). Point sampling a finer level
/// would skip texels (aliasing into the grazing-angle stripes); the N64 samples
/// the base bilinearly, which averages a similar footprint. A +0.5 bias (2, 8,
/// 32) and a far-vertex density estimate were tried against the N64 title
/// goldens and measured identically, so the plain rule stays.
const MIP_RATIO: [i32; 3] = [4, 16, 64];

/// Pick the mip level for a screen triangle from its texel/pixel area ratio:
/// the slot to draw with and the level index (0 = base). Textures without mips
/// (actors, clamped art) always draw the base.
#[inline]
fn pick_mip<'a>(
    base: &'a TexSlot,
    slots: &'a [TexSlot],
    uvs: &[(i32, i32); 3],
    screen: &[(i16, i16); 3],
) -> (&'a TexSlot, u8) {
    if base.mip[0] == NO_MIP || cfg!(feature = "nomip") {
        return (base, 0);
    }
    // UV deltas. The cook stores a tri's three UVs as the ROM's plus one shift (whole tile
    // periods), all inside 0..=255, so a tri's u8 UVs never wrap and a plain difference is its
    // true texel span. (A circular difference read a span over 128 texels as a short one the
    // other way round and picked too fine a level.)
    let wd = |a: i32, b: i32| a - b;
    let du1 = wd(uvs[1].0, uvs[0].0);
    let dv1 = wd(uvs[1].1, uvs[0].1);
    let du2 = wd(uvs[2].0, uvs[0].0);
    let dv2 = wd(uvs[2].1, uvs[0].1);
    let tex2 = (du1 * dv2 - du2 * dv1).abs();
    // The three packed raster positions already fit GTE SXY. MAC0
    // gives the same signed determinant without two CPU multiplies.
    let scr2 = scene::screen_area_scheduled(*screen).abs();
    mip_by_area(base, slots, tex2, scr2)
}

/// Regular (8-bit UV) leaves only. Schedule the ten scalar UV operations
/// into the two SXY input slots and eight MAC0 result slots of NCLIP.
#[inline(always)]
fn pick_leaf_mip<'a>(base: &'a TexSlot, slots: &'a [TexSlot], uv: [u32; 3],
                     screen: [(i16, i16); 3]) -> (&'a TexSlot, u8) {
    #[cfg(not(target_arch = "mips"))]
    return pick_mip(base, slots, &uv.map(|w| ((w & 255) as i32, (w >> 8) as i32)), &screen);
    #[cfg(target_arch = "mips")]
    {
        if base.mip[0] == NO_MIP || cfg!(feature = "nomip") {
            return (base, 0);
        }
        let xy = screen.map(|(x, y)| pack_vertex(x, y));
        let (du1, du2, dv1, dv2, area): (i32, i32, i32, i32, i32);
        // SAFETY: GTE accesses match screen_area_scheduled. After MTC2,
        // $8/$9 hold the first UV and $10 receives MAC0. The UV values
        // are zero-extended u16 words from MVert::uv_word.
        unsafe {
            core::arch::asm!(
                ".set push", ".set noreorder",
                ".word {x0}", ".word {x1}", ".word {x2}",
                "andi $8, {a}, 255", "srl $9, {a}, 8",
                ".word {clip}",
                "andi {du1}, {b}, 255", "andi {du2}, {c}, 255",
                "srl {dv1}, {b}, 8", "srl {dv2}, {c}, 8",
                "subu {du1}, {du1}, $8", "subu {du2}, {du2}, $8",
                "subu {dv1}, {dv1}, $9", "subu {dv2}, {dv2}, $9",
                ".word {read}", ".word 0", ".set pop",
                x0 = const psx_hw::gte::mtc2(8, 12),
                x1 = const psx_hw::gte::mtc2(9, 13),
                x2 = const psx_hw::gte::mtc2(10, 14),
                clip = const psx_hw::gte::command::NCLIP,
                read = const psx_hw::gte::mfc2(10, 24),
                inout("$8") xy[0] => _, inout("$9") xy[1] => _, inout("$10") xy[2] => area,
                a = in(reg) uv[0], b = in(reg) uv[1], c = in(reg) uv[2],
                du1 = out(reg) du1, du2 = out(reg) du2,
                dv1 = out(reg) dv1, dv2 = out(reg) dv2,
                options(nostack, nomem),
            );
        }
        mip_by_area(base, slots, (du1 * dv2 - du2 * dv1).abs(), area.abs())
    }
}

#[inline(always)]
fn mip_by_area<'a>(base: &'a TexSlot, slots: &'a [TexSlot], tex2: i32, scr2: i32) -> (&'a TexSlot, u8) {
    // Level with texels closest to one per pixel: thresholds 4^l (`MIP_RATIO`).
    let want = if tex2 < scr2 * MIP_RATIO[0] {
        0
    } else if tex2 < scr2 * MIP_RATIO[1] {
        1
    } else if tex2 < scr2 * MIP_RATIO[2] {
        2
    } else {
        3
    };
    let mut chosen = base;
    let mut lod = 0u8;
    for l in 0..want {
        let id = base.mip[l];
        if id == NO_MIP {
            break;
        }
        match slots.get(id as usize) {
            Some(s) if s.valid => {
                chosen = s;
                lod = (l + 1) as u8;
            }
            _ => break,
        }
    }
    (chosen, lod)
}

/// The slot a texture draws with at mip level `lod`: the chain [`pick_mip`] walks, stopping at the
/// last valid level.
fn slot_at<'a>(base: &'a TexSlot, slots: &'a [TexSlot], lod: u8) -> &'a TexSlot {
    let mut chosen = base;
    for l in 0..lod as usize {
        let id = base.mip[l];
        match slots.get(id as usize) {
            Some(s) if id != NO_MIP && s.valid => chosen = s,
            _ => break,
        }
    }
    chosen
}

/// A wide triangle's U|V words at mip level `lod` (and whether they fit 8 bits), for the slot's
/// texture window.
#[inline(always)]
fn wide_words(slot: &TexSlot, lod: u8, t: &[(i32, i32); 3]) -> ([u32; 3], bool) {
    crate::wide_uv::words(slot.packet.tex_window_word, lod, t)
}

/// Choose the mip level and U|V words of a wide tri (kept in `ctx.wide_lod` and `ctx.wide_words`), and return the level's slot.
/// `None` when its coordinates do not fit 8 bits at that level and it may be cut: nothing is drawn
/// and `ctx.wide_cut` holds the edge to cut. With no cut left (a shallow render depth, or the
/// frame's split budget spent) a tri that does not fit draws at the next coarser level that does:
/// blurrier, but at the right texel density.
///
/// `base` is the tri's texture, `t` its corners' texels (U | V << 16) and `area` twice its area on screen.
#[inline(never)]
fn wide_resolve<'a>(ctx: &mut Ctx<'a>, base: &'a TexSlot, t: [u32; 3], area: i32) -> Option<&'a TexSlot> {
    let (slot, lod) = if base.mip[0] == NO_MIP || cfg!(feature = "nomip") {
        (base, 0)
    } else {
        let u = |k: usize| (t[k] & 0xFFFF) as i32 - (t[0] & 0xFFFF) as i32;
        let v = |k: usize| (t[k] >> 16) as i32 - (t[0] >> 16) as i32;
        mip_by_area(base, ctx.slots, (u(1) * v(2) - u(2) * v(1)).abs(), area)
    };
    match crate::wide_uv::fit(slot.packet.tex_window_word, lod, t) {
        Some(words) => {
            ctx.wide_lod = lod;
            ctx.wide_words = words;
            Some(slot)
        }
        None => wide_tight(ctx, base, slot, lod, t),
    }
}

/// [`wide_resolve`] for a tri that does not fit at its own level, `slot`.
#[cold]
#[inline(never)]
#[optimize(size)]
fn wide_tight<'a>(ctx: &mut Ctx<'a>, base: &'a TexSlot, slot: &'a TexSlot, lod: u8, t: [u32; 3]) -> Option<&'a TexSlot> {
    let t = t.map(|t| ((t & 0xFFFF) as i32, (t >> 16) as i32));
    if ctx.depth > 0 && ctx.c.split_left >= 1 {
        ctx.wide_cut = crate::wide_uv::split_mask(&t);
        return None;
    }
    // Nothing left to cut: draw at the next coarser level that fits (or the coarsest there is).
    let (mut best, mut level, mut best_words) = (slot, lod, wide_words(slot, lod, &t).0);
    while level < 3 {
        let coarser = slot_at(base, ctx.slots, level + 1);
        if core::ptr::eq(coarser, best) {
            break;
        }
        level += 1;
        let (w, f) = wide_words(coarser, level, &t);
        (best, best_words) = (coarser, w);
        if f {
            break;
        }
    }
    ctx.wide_lod = level;
    ctx.wide_words = best_words;
    Some(best)
}

/// [`wide_resolve`] for full vertices of the current tri.
#[inline(never)]
#[optimize(size)]
fn wide_corners(ctx: &mut Ctx, a: &MVert, b: &MVert, cc: &MVert) -> bool {
    let area = scene::screen_area_scheduled([sk_xy(a.scr), sk_xy(b.scr), sk_xy(cc.scr)]).abs();
    wide_resolve(ctx, &ctx.slots[ctx.tri.tex_id as usize], [a.texel(), b.texel(), cc.texel()], area).is_none()
}

/// For a wide leaf that needs guard-band clipping: the edge to cut when it does not fit 8 bits
/// (0 = draw it, at the level kept in `ctx.wide_lod`).
#[inline(never)]
fn wide_prepare(ctx: &mut Ctx, a: &MVert, b: &MVert, cc: &MVert) -> u8 {
    if ctx.tri.is_flat_color() || !ctx.slots.get(ctx.tri.tex_id as usize).map_or(false, |s| s.valid) {
        return 0;
    }
    if wide_corners(ctx, a, b, cc) {
        let mask = ctx.wide_cut;
        ctx.wide_cut = 0;
        return mask;
    }
    0
}

/// Clip a triangle to the guard band (Sutherland-Hodgman against the four
/// screen-rect edges) so no primitive exceeds the GPU's span limit, then emit
/// the resulting convex polygon as a fan. Only the planes some vertex actually
/// crosses are run. The caller has already dropped wholly off-screen tris and
/// routed guard-band-clean ones to the fast path.
fn guard_and_emit(ctx: &mut Ctx, sv: &[SVert; 3]) {
    if scr_outcode(sv[0].x, sv[0].y) & scr_outcode(sv[1].x, sv[1].y) & scr_outcode(sv[2].x, sv[2].y)
        != 0
    {
        if TRACE_ROOM { ctx.st.offscreen = ctx.st.offscreen.saturating_add(1); }
        return; // wholly beyond one screen edge: invisible
    }
    let oc = outcode(&sv[0]) | outcode(&sv[1]) | outcode(&sv[2]);
    // Common case: the triangle already fits the guard band -> no clip needed.
    if oc == 0 {
        emit_tri(ctx, sv);
        return;
    }
    // SAFETY: single-threaded render; nothing below re-enters guard_and_emit.
    let (a, b) = unsafe {
        (
            &mut *core::ptr::addr_of_mut!(CLIP_A),
            &mut *core::ptr::addr_of_mut!(CLIP_B),
        )
    };
    a[0] = sv[0];
    a[1] = sv[1];
    a[2] = sv[2];
    let mut n = 3;
    // Ping-pong between the two buffers, one pass per crossed plane.
    let mut src_is_a = true;
    let planes: [(u8, Axis, i32, bool); 4] = [
        (1u8, Axis::X, GX0, true),
        (2u8, Axis::X, GX1, false),
        (4u8, Axis::Y, GY0, true),
        (8u8, Axis::Y, GY1, false),
    ];
    for &(bit, axis, bound, keep_ge) in planes.iter() {
        if oc & bit == 0 {
            continue;
        }
        n = if src_is_a {
            clip_edge(a, n, b, axis, bound, keep_ge)
        } else {
            clip_edge(b, n, a, axis, bound, keep_ge)
        };
        if n < 3 {
            return;
        }
        src_is_a = !src_is_a;
    }
    let out: &[SVert] = if src_is_a { a } else { b };
    for k in 1..n - 1 {
        let tri = [out[0], out[k], out[k + 1]];
        emit_tri(ctx, &tri);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    X,
    Y,
}

/// Sutherland-Hodgman clip of an `n`-vertex convex polygon against one
/// axis-aligned half-plane (`coord >= bound` if `keep_ge`, else `coord <= bound`),
/// interpolating screen position + depth + colour + UV at each cut.
#[optimize(size)]
fn clip_edge(
    inp: &[SVert],
    n: usize,
    out: &mut [SVert],
    axis: Axis,
    bound: i32,
    keep_ge: bool,
) -> usize {
    let coord = |s: &SVert| if axis == Axis::X { s.x } else { s.y };
    let inside = |s: &SVert| {
        if keep_ge {
            coord(s) >= bound
        } else {
            coord(s) <= bound
        }
    };
    let mut m = 0;
    for i in 0..n {
        let cur = inp[i];
        let prev = inp[(i + n - 1) % n];
        if inside(&cur) != inside(&prev) {
            out[m] = lerp_sv(&prev, &cur, axis, bound);
            m += 1;
        }
        if inside(&cur) {
            out[m] = cur;
            m += 1;
        }
    }
    m
}

/// Interpolate a screen vertex to where edge `a-b` crosses `axis == bound`.
/// Endpoint order is canonicalised (lower coordinate first) so the two tris
/// sharing the edge, which walk it in opposite directions, compute the SAME
/// cut vertex -- otherwise the Q12 rounding differs and the edge cracks.
fn lerp_sv(a: &SVert, b: &SVert, axis: Axis, bound: i32) -> SVert {
    let (a, b) = if (axis == Axis::X && a.x > b.x) || (axis == Axis::Y && a.y > b.y) {
        (b, a)
    } else {
        (a, b)
    };
    let (a0, b0) = if axis == Axis::X {
        (a.x, b.x)
    } else {
        (a.y, b.y)
    };
    let t = t_q12(bound - a0, b0 - a0);
    SVert {
        x: mix(a.x, b.x, t),
        y: mix(a.y, b.y, t),
        z: mix(a.z, b.z, t),
        rgb: (
            mix(a.rgb.0, b.rgb.0, t),
            mix(a.rgb.1, b.rgb.1, t),
            mix(a.rgb.2, b.rgb.2, t),
        ),
        uv: (mix(a.uv.0, b.uv.0, t), mix(a.uv.1, b.uv.1, t)),
        fin: 0,
    }
}

/// Edge-crossing interpolation factor in Q12 (`0..=4096`), one divide per cut.
/// Screen/view coords stay well under 2^19, so `num << 12` fits i32.
#[inline]
fn t_q12(num: i32, den: i32) -> i32 {
    if den == 0 {
        return 0;
    }
    ((num << 12) / den).clamp(0, 4096)
}

/// Linear blend `x0 + (x1 - x0) * t` for a Q12 `t`. Inputs stay within i32.
#[inline]
fn mix(x0: i32, x1: i32, t: i32) -> i32 {
    x0 + (((x1 - x0) * t) >> 12)
}

/// The GTE's Newton-Raphson perspective divide (`(H << 16) / SZ3`, 17-bit
/// result), bit-exact per PSX-SPX "GTE Division Inaccuracy" -- seed table plus
/// two refinement steps. Used so a software-projected vertex lands on EXACTLY the
/// pixel the GTE gives the same point on a neighbouring triangle (no seams).
fn gte_divide(h: u32, sz3: u32) -> u32 {
    if h >= sz3 * 2 {
        return 0x1FFFF;
    }
    let z = (sz3 as u16).leading_zeros();
    let n = h << z;
    let d = sz3 << z;
    let u = (UNR_TABLE[(d.wrapping_sub(0x7FC0) >> 7) as usize] as u32) + 0x101;
    let d = (0x2000080u32.wrapping_sub(d.wrapping_mul(u))) >> 8;
    let d = (0x80u32.wrapping_add(d.wrapping_mul(u))) >> 8;
    let r = WideU::mul(n, d).add(WideU::of(0x8000)).shr_by(16).saturate_u32();
    if r > 0x1FFFF {
        0x1FFFF
    } else {
        r
    }
}

/// UNR division seed table (PSX-SPX "GTE Division Inaccuracy"), indexed by
/// `(d - 0x7FC0) >> 7` of the left-aligned divisor.
#[rustfmt::skip]
static UNR_TABLE: [u8; 257] = [
    0xFF,0xFD,0xFB,0xF9,0xF7,0xF5,0xF3,0xF1, 0xEF,0xEE,0xEC,0xEA,0xE8,0xE6,0xE4,0xE3,
    0xE1,0xDF,0xDD,0xDC,0xDA,0xD8,0xD6,0xD5, 0xD3,0xD1,0xD0,0xCE,0xCD,0xCB,0xC9,0xC8,
    0xC6,0xC5,0xC3,0xC1,0xC0,0xBE,0xBD,0xBB, 0xBA,0xB8,0xB7,0xB5,0xB4,0xB2,0xB1,0xB0,
    0xAE,0xAD,0xAB,0xAA,0xA9,0xA7,0xA6,0xA4, 0xA3,0xA2,0xA0,0x9F,0x9E,0x9C,0x9B,0x9A,
    0x99,0x97,0x96,0x95,0x94,0x92,0x91,0x90, 0x8F,0x8D,0x8C,0x8B,0x8A,0x89,0x87,0x86,
    0x85,0x84,0x83,0x82,0x81,0x7F,0x7E,0x7D, 0x7C,0x7B,0x7A,0x79,0x78,0x77,0x75,0x74,
    0x73,0x72,0x71,0x70,0x6F,0x6E,0x6D,0x6C, 0x6B,0x6A,0x69,0x68,0x67,0x66,0x65,0x64,
    0x63,0x62,0x61,0x60,0x5F,0x5E,0x5D,0x5D, 0x5C,0x5B,0x5A,0x59,0x58,0x57,0x56,0x55,
    0x54,0x53,0x53,0x52,0x51,0x50,0x4F,0x4E, 0x4D,0x4D,0x4C,0x4B,0x4A,0x49,0x48,0x48,
    0x47,0x46,0x45,0x44,0x43,0x43,0x42,0x41, 0x40,0x3F,0x3F,0x3E,0x3D,0x3C,0x3C,0x3B,
    0x3A,0x39,0x39,0x38,0x37,0x36,0x36,0x35, 0x34,0x33,0x33,0x32,0x31,0x31,0x30,0x2F,
    0x2E,0x2E,0x2D,0x2C,0x2C,0x2B,0x2A,0x2A, 0x29,0x28,0x28,0x27,0x26,0x26,0x25,0x24,
    0x24,0x23,0x22,0x22,0x21,0x20,0x20,0x1F, 0x1E,0x1E,0x1D,0x1D,0x1C,0x1B,0x1B,0x1A,
    0x19,0x19,0x18,0x18,0x17,0x16,0x16,0x15, 0x15,0x14,0x14,0x13,0x12,0x12,0x11,0x11,
    0x10,0x0F,0x0F,0x0E,0x0E,0x0D,0x0D,0x0C, 0x0C,0x0B,0x0A,0x0A,0x09,0x09,0x08,0x08,
    0x07,0x07,0x06,0x06,0x05,0x05,0x04,0x04, 0x03,0x03,0x02,0x02,0x01,0x01,0x00,0x00,
    0x00,
];

/// Project a view-space point to true (unclamped) screen coordinates with the
/// GTE's own arithmetic: `sx = (gte_divide(H, z) * x + (OFX << 16)) >> 16`,
/// mirroring RTPS (17-bit reciprocal, 16.16 offset, floor). For any point the
/// GTE could project unclamped this returns the identical pixel, so clipped /
/// oversized triangles meet their unclipped neighbours without a seam.
///
/// Nearer than `z <= H/2` the GTE's divide overflows (it saturates the
/// reciprocal to 2.0, pulling the vertex toward the screen centre), so those
/// points get an exact `(H << 16) / z` instead; [`gte_usable`] routes every
/// such vertex here so the two never mix on one edge.
#[inline]
fn project_view(v: [i32; 3]) -> (i32, i32) {
    let z = v[2].max(NEAR_Z);
    let h = unsafe { SOFT_PROJ_H };
    // `h << 16` fits i32 (h <= 681), so the near-vertex divide stays 32-bit
    // (the 64-bit `__divdi3` is both slow and miscompiled on this target).
    let n = if z * 2 > h {
        gte_divide(h as u32, z as u32) as i32
    } else {
        (h << 16) / z
    };
    (
        Wide::mul(n, v[0]).add_w(Wide::of(OFX).shl_by(16)).shr_i32(16),
        Wide::mul(n, v[1]).add_w(Wide::of(OFY).shl_by(16)).shr_i32(16),
    )
}

/// Move vertex `m` onto the screen planes in `e` (the bits [`MVert::edge`] holds) and mark it as on them. Used for a
/// vertex made on an edge whose two ends are both on the same plane (a polygon's boundary along a screen edge after
/// [`screen_cut`]'s raster snap): [`new_vertex`] forms the vertex in model space, which rounds to whole model units
/// (`H / z` pixels each, several pixels on the near ground), so left alone it landed a few pixels INSIDE the screen and
/// the boundary of a cut polygon became a ragged polyline that fell short of the screen edge (on the right and
/// bottom one pixel short is a whole uncovered column or row, the GPU leaves the edge pixel out) and moved from
/// frame to frame: the sky showed through as a flickering sliver at the sides of the title and the flights. A line
/// whose endpoints are both on a plane lies in it (projection keeps lines straight). The same holds for the corner
/// where such an edge meets the next plane cut: the exact crossing reads the unsnapped endpoints, which can sit a
/// pixel inside the first plane. Only the raster position moves; every decision still reads `sx`/`sy` (see
/// [`screen_cut`]).
#[inline(never)]
fn snap_planes(m: &mut MVert, e: u8) {
    if e & 1 != 0 {
        m.dx = (-m.sx).clamp(-100, 100) as i8;
    }
    if e & 2 != 0 {
        m.dx = (SCR_W - m.sx).clamp(-100, 100) as i8;
    }
    if e & 4 != 0 {
        m.dy = (-m.sy).clamp(-100, 100) as i8;
    }
    if e & 8 != 0 {
        m.dy = (SCR_H - m.sy).clamp(-100, 100) as i8;
    }
    m.edge = e;
    m.scr = pack_vertex((m.sx + m.dx as i32) as i16, (m.sy + m.dy as i32) as i16);
}

/// An edge's ends in the canonical order: ascending model position (`a.p <= b.p`).
#[inline(always)]
fn in_order<'a>(a: &'a MVert, b: &'a MVert) -> (&'a MVert, &'a MVert) {
    let (wa, wb) = (a.word::<8>(), b.word::<8>());
    let d = match wa as i16 as i32 - wb as i16 as i32 {
        0 => match (wa as i32 >> 16) - (wb as i32 >> 16) {
            0 => a.p[2] as i32 - b.p[2] as i32,
            d => d,
        },
        d => d,
    };
    if d <= 0 { (a, b) } else { (b, a) }
}

/// Split vertex of edge `a-b`: the model-space point that projects to the
/// edge's SCREEN midpoint (see the module notes), `t = za / (za + zb)` from the
/// endpoints' view depths, with its attributes interpolated at `t`. Formed in a
/// canonical endpoint order so both tris sharing the edge build the identical
/// vertex (bit-exact, so no cracks).
#[inline(always)]
unsafe fn midpoint(ctx: &mut Ctx, a: &MVert, b: &MVert) -> &'static mut MVert {
    let (a, b) = in_order(a, b);
    // Depths are >= NEAR_Z (both endpoints are in front); cap so the Q12
    // numerator cannot overflow.
    let za = a.sz.min(0xFFFF);
    let zb = b.sz.min(0xFFFF);
    let m = new_vertex(ctx, a, b, (za << 12) / (za + zb), false);
    if a.edge & b.edge != 0 {
        snap_planes(m, a.edge & b.edge);
    }
    m
}

/// Move `m`, the vertex that cuts edge `a-b` of a wide triangle `a b c`, onto the edge ([`crate::wide_uv::near_edge`]): the neighbour
/// across it does not take part in the decision and may be drawn whole. As for [`screen_cut`], only the raster position moves.
#[inline(never)]
unsafe fn onto_edge(ctx: &Ctx, m: &mut MVert, a: &MVert, b: &MVert, c: &MVert) {
    // On a screen plane it already lies on the polygon's boundary ([`snap_planes`]).
    if m.edge != 0 {
        return;
    }
    // Past 1023 pixels a corner has no packed position: far outside the picture, so the vertex stays.
    let far = |v: &MVert| (v.sx + 1023) as u32 > 2046 || (v.sy + 1023) as u32 > 2046;
    if (a.ocb() | b.ocb() | c.ocb()) & OC_GUARD as u32 != 0 && (far(a) || far(b) || far(c)) {
        return;
    }
    let at = |v: &MVert| (v.scr as i16 as i32, v.scr as i32 >> 16);
    let (x, y) = crate::wide_uv::near_edge(at(a), at(b), at(c), at(m), ctx.tri.flags & TRI_BLENDS != 0);
    m.dx = (x - m.sx) as i8;
    m.dy = (y - m.sy) as i8;
    m.scr = pack_vertex(x as i16, y as i16);
}

/// Make the vertex at Q12 parameter `t` along edge `a -> b`: model position and the
/// attributes that interpolate (shade, Q4 UV) lerped, then projected and coloured
/// like a chunk vertex. Callers pass the endpoints in a canonical order so shared
/// edges yield bit-identical vertices. Both endpoints (or, for `exact`, the point
/// itself) are in front of the near plane, so the vertex is too. If the GTE
/// saturated its screen coords (off-screen by >1023px) or it is nearer than H/2,
/// or for a near-plane cut (`exact`: it sits at `z ~= NEAR_Z`, inside the GTE's
/// divide overflow range), it is projected exactly from view space instead.
/// Model-space rounding may leave a near cut a unit behind the plane; it is
/// treated as in front (depth clamped) so the clip terminates.
#[inline(never)]
unsafe fn new_vertex(ctx: &mut Ctx, a: &MVert, b: &MVert, t: i32, exact: bool) -> &'static mut MVert {
    // SAFETY: `MADE` covers every vertex a source triangle has in use at once (see there).
    let at = if ctx.made < ctx.fast { psx_rt::scratchpad::BASE as *mut MVert } else { core::ptr::addr_of_mut!(MV_SCRATCH.room.made).cast() };
    let m = &mut *at.add(ctx.made as usize);
    ctx.made += 1;
    let lerp = |x: i32, y: i32| x + (((y - x) * t + 2048) >> 12);
    let (a8, b8, a9, b9) = (a.word::<8>(), b.word::<8>(), a.word::<9>(), b.word::<9>());
    let x = lerp(a8 as i16 as i32, b8 as i16 as i32) as i16;
    let y = lerp(a8 as i32 >> 16, b8 as i32 >> 16) as i16;
    let z = lerp(a9 as i16 as i32, b9 as i16 as i32) as i16;
    let at = Vec3I16::new(x, y, z);
    let p = scene::project_vertex_scheduled(at);
    m.set_word::<8>(pack_vertex(x, y));
    // Adding the half texel to both ends adds it to the result, so the packed halves lerp as is.
    let (qa, qb) = (a.uvq, b.uvq);
    let uq = lerp((qa & 0xFFFF) as i32, (qb & 0xFFFF) as i32) as u32;
    let vq = lerp((qa >> 16) as i32, (qb >> 16) as i32) as u32;
    m.uvq = uq | (vq << 16);
    // Packed u8 texel coords of the 12.4 ones (rounded; wrap like the GPU window).
    m.set_word::<9>(z as u16 as u32 | (uq >> 4 & 0xFF) << 16 | (vq >> 4) << 24);
    if exact || !gte_usable(&p) {
        let v = scene::transform_vertex_scheduled(at);
        (m.sx, m.sy) = project_view([v.x, v.y, v.z]);
        m.sz = v.z.max(NEAR_Z);
        m.scr = pack_vertex(m.sx as i16, m.sy as i16);
        m.set_word::<10>(outcode_xy(m.sx, m.sy) as u32);
    } else {
        m.sx = p.sx as i32;
        m.sy = p.sy as i32;
        m.sz = (p.sz as i32).max(NEAR_Z);
        let scr = pack_vertex(p.sx, p.sy);
        m.scr = scr;
        // One guard bit stands for all four: they are only ever tested together.
        let w = hot_word(scr, 0);
        m.set_word::<10>((w >> 18 & 3) | (w >> 24 & 12) | (w & HV_GUARD) >> 16);
    }
    let (ca, cb) = (a.word::<11>(), b.word::<11>());
    let channel = |shift: u32| (lerp((ca >> shift & 0xFF) as i32, (cb >> shift & 0xFF) as i32) as u32 & 0xFF) << (shift - 8);
    let rgb = channel(8) | channel(16) | channel(24);
    m.set_word::<11>(rgb << 8);
    m.key = a.key;
    m.fin = vertex_color(&ctx.m, rgb, m.sz, ctx.slots);
    m
}

#[inline]
fn sv_of(m: &MVert) -> SVert {
    SVert {
        x: m.sx + m.dx as i32,
        y: m.sy + m.dy as i32,
        z: m.sz,
        rgb: (m.rgb[0] as i32, m.rgb[1] as i32, m.rgb[2] as i32),
        uv: ((m.texel() & 0xFFFF) as i32, (m.texel() >> 16) as i32),
        fin: FIN_VALID | m.fin,
    }
}

/// A triangle waiting in [`subdivide`]: its corners, and in `state` the split levels left for it (bits 0..8),
/// [`CUT_SCREEN`] and the made vertices in use when it was formed (bits 16..32), its own corners included: later
/// ones belong to triangles before it, so they are free once those are drawn.
#[derive(Clone, Copy)]
#[repr(C)]
struct Part {
    v: [*const MVert; 3],
    state: u32,
}
/// Cut the triangle at the screen edges it crosses before splitting it ([`screen_split`]). Off for the
/// fan of an already cut tri, so a cut vertex rounded a pixel outside cannot re-clip forever.
const CUT_SCREEN: u32 = 1 << 8;
/// Four levels leave three parts each waiting, a near cut one and a screen cut's fan five.
const PARTS: usize = 4 * 3 + 1 + 5 + 2;

/// Emit a GTE-projected triangle, first splitting any edge that fails the
/// affine-warp test (up to `ctx.depth` levels, budget permitting). Split edges
/// get their model-space midpoint projected through the GTE, so every generated
/// vertex is placed exactly as a real vertex would be. 1, 2 or 3 split edges
/// give 2, 3 or 4 sub-tris, all inheriting the parent's winding (the caller has
/// already backface-culled it). A tri crossing the near plane or a screen edge
/// is first cut against it in model space ([`near_split`], [`screen_split`]),
/// so leaves go to the packed fast path ([`leaf`]); the guard-band clipper remains
/// as the fallback for a vertex that still lands outside it.
///
/// One loop over a list of parts, depth first in triangle order. Corners and made vertices stay where they are
/// until [`flush_leaves`] has drawn the leaves that name them.
#[inline(never)]
unsafe fn subdivide(ctx: &mut Ctx, a: &MVert, b: &MVert, c: &MVert) {
    let levels = ctx.depth;
    let base = core::ptr::addr_of_mut!(MV_SCRATCH.room.parts).cast::<Part>();
    let mut top = base;
    ctx.part = Part { v: [a, b, c], state: levels as u32 | CUT_SCREEN | (ctx.made as u32) << 16 };
    // SAFETY: only this loop writes the part; the cuts it hands it to read it.
    let part = core::ptr::addr_of_mut!(ctx.part);
    loop {
        let (a, b, c) = (&*(*part).v[0], &*(*part).v[1], &*(*part).v[2]);
        // Each vertex's outcode and behind flag in one load: `oc | behind << 8`.
        let (wa, wb, wc) = (a.ocb(), b.ocb(), c.ocb());
        let any = wa | wb | wc;
        // A tri wholly beyond one screen edge covers no pixel: drop it before any
        // split or clip work. (Its shared edges are off-screen too, so skipping its
        // splits cannot open a visible crack.) Tris crossing the near plane have no
        // valid screen coords yet (their outcodes are 0); they are tested after
        // clipping.
        if wa & wb & wc & OC_SCREEN as u32 != 0 {
            if TRACE_ROOM { ctx.st.offscreen = ctx.st.offscreen.saturating_add(1); }
        } else if any & 0x100 != 0 {
            top = near_split(ctx, &*part, top);
        } else if (*part).state & CUT_SCREEN != 0 && any & OC_SCREEN as u32 != 0 {
            top = screen_split(ctx, &*part, top);
        } else {
            let depth = (*part).state & 0xFF;
            let mut mask = if depth != 0 && ctx.c.split_left >= 3 { edges_to_split(a, b, c) } else { 0 };
            let warp = mask != 0;
            if mask == 0 {
                // A leaf. A wide tri's coordinates are brought into 8 bits at the mip level its texel
                // density picks; when they do not fit there it is cut along the edge with the widest
                // texel span first (a piece spans less), as for a warp split.
                ctx.depth = depth as u8;
                mask = if any & OC_GUARD as u32 != 0 { guard_leaf(ctx, a, b, c) } else { leaf(ctx, a, b, c) };
            }
            if mask != 0 {
                // Rotate so one edge is (a, b), two are (a, b) and (b, c): b is their shared corner.
                let (a, b, c) = match mask {
                    2 | 6 => (b, c, a),
                    4 | 5 => (c, a, b),
                    _ => (a, b, c),
                };
                let first = midpoint(ctx, a, b);
                if !warp {
                    onto_edge(ctx, first, a, b, c);
                }
                let first: &MVert = first;
                // The part drawn first goes on from here, the others wait, the last at the bottom.
                if mask & (mask - 1) == 0 {
                    ctx.c.split_left -= 1;
                    if TRACE_ROOM { ctx.st.split = ctx.st.split.saturating_add(1); }
                    let state = (((*part).state & 0xFFFF) - 1) | (ctx.made as u32) << 16;
                    top.write(Part { v: [first, b, c], state });
                    top = top.add(1);
                    *part = Part { v: [a, first, c], state };
                } else {
                    let second = midpoint(ctx, b, c);
                    if mask != 7 {
                        ctx.c.split_left -= 2;
                        if TRACE_ROOM { ctx.st.split = ctx.st.split.saturating_add(2); }
                        let state = (((*part).state & 0xFFFF) - 1) | (ctx.made as u32) << 16;
                        // Corner tri (first, b, second) + quad (a, first, second, c) as two tris.
                        top.write(Part { v: [a, second, c], state });
                        top.add(1).write(Part { v: [a, first, second], state });
                        top = top.add(2);
                        *part = Part { v: [first, b, second], state };
                    } else {
                        let third = midpoint(ctx, c, a);
                        ctx.c.split_left -= 3;
                        if TRACE_ROOM { ctx.st.split = ctx.st.split.saturating_add(3); }
                        let state = (((*part).state & 0xFFFF) - 1) | (ctx.made as u32) << 16;
                        top.write(Part { v: [first, second, third], state });
                        top.add(1).write(Part { v: [third, second, c], state });
                        top.add(2).write(Part { v: [first, b, second], state });
                        top = top.add(3);
                        *part = Part { v: [a, first, third], state };
                    }
                }
                continue;
            }
        }
        if top == base {
            break;
        }
        top = top.sub(1);
        *part = *top;
        if ctx.made as usize > MADE_LOW {
            flush_leaves(ctx);
            ctx.made = ((*part).state >> 16) as u16;
        }
    }
    ctx.depth = levels;
}

/// The edges of a tri in front of the eye to split for affine-warp control, one bit each (bit 0 for `a b`, 1 for
/// `b c`, 2 for `c a`). See the module notes: `L * (zmax - zmin) > 2 * WARP_PX * (zmax + zmin)`, i.e. the affine
/// texel error at the edge midpoint would exceed `WARP_PX` pixels. Symmetric in an edge's ends (so the two tris
/// sharing it agree) and divide-free. (Relaxing the threshold on minified edges was tried and never triggered: a
/// long near-to-far edge's mean texel density is set by its magnified near part.)
#[inline(always)]
fn edges_to_split(a: &MVert, b: &MVert, c: &MVert) -> u8 {
    let (za, zb, zc) = (a.sz, b.sz, c.sz);
    let (lo, hi) = if za < zb { (za, zb) } else { (zb, za) };
    let (lo, hi) = (lo.min(zc), hi.max(zc));
    let (xa, xb, xc) = (a.sx, b.sx, c.sx);
    let (ya, yb, yc) = (a.sy, b.sy, c.sy);
    let span = |a: i32, b: i32, c: i32| {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        hi.max(c) - lo.min(c)
    };
    // [`tri_may_split`] bounds every edge (a false is exact), so a small or face-on sub-tri skips the rest.
    let l = span(xa, xb, xc).max(span(ya, yb, yc));
    if l <= SPLIT_MIN_PX || l * (hi - lo) <= 2 * WARP_PX * (hi + lo) {
        return 0;
    }
    let edge = |dx: i32, dy: i32, z0: i32, z1: i32| {
        let l = dx.abs().max(dy.abs());
        (l > SPLIT_MIN_PX && l * (z0 - z1).abs() > 2 * WARP_PX * (z0 + z1)) as u8
    };
    edge(xa - xb, ya - yb, za, zb) | edge(xb - xc, yb - yc, zb, zc) << 1 | edge(xc - xa, yc - ya, zc, za) << 2
}

/// A leaf that reaches outside the guard band; returns as [`leaf`].
#[inline(never)]
#[optimize(size)]
unsafe fn guard_leaf(ctx: &mut Ctx, a: &MVert, b: &MVert, c: &MVert) -> u8 {
    flush_leaves(ctx);
    let wide = ctx.chunk_wide && tri_is_wide(a, b, c);
    if wide {
        let mask = wide_prepare(ctx, a, b, c);
        if mask != 0 {
            return mask;
        }
    }
    ctx.wide = wide;
    guard_and_emit(ctx, &[sv_of(a), sv_of(b), sv_of(c)]);
    ctx.wide = false;
    0
}

#[inline]
fn vp(p: &[i16; 3]) -> Vec3I16 {
    Vec3I16::new(p[0], p[1], p[2])
}

#[inline(always)]
fn mv_prepare(m: &mut MVert, w0: u32, w1: u32, uvw: u16) {
    m.p = [w0 as i16, (w0 >> 16) as i16, w1 as i16];
    let (u, v) = (uvw as u8, (uvw >> 8) as u8);
    m.uv = [u, v];
    let hi = (w1 >> 16) as u16;
    let (hu, hv) = ((hi & 3) as u32, ((hi >> 2) & 3) as u32);
    m.uvq = (((u as u32) << 4) + 8 + (hu << 12)) | ((((v as u32) << 4) + 8 + (hv << 12)) << 16);
    m.key = NO_KEY;
    m.edge = 0; // No inherited screen-cut planes, even after a skeleton or CD read.
    m.dx = 0;
    m.dy = 0;
}

#[inline(always)]
fn mv_finish(m: &mut MVert, pr: &Projected, h: i32) {
    let sz = pr.sz as i32;
    let sat = ((pr.sx as i32 + 1022) as u32 > 2044) | ((pr.sy as i32 + 1022) as u32 > 2044);
    if sz < NEAR_Z || sat || sz * 2 <= h {
        mv_far(m, sz);
        return;
    }
    m.behind = 0;
    m.sx = pr.sx as i32;
    m.sy = pr.sy as i32;
    m.sz = sz;
    m.scr = pack_vertex(pr.sx, pr.sy);
    m.oc = projected_outcode(m.sx, m.sy);
}

/// [`mv_finish`]'s exact re-projection, for a vertex behind or near the eye or saturated off screen (`sz` = its GTE depth).
#[inline(never)]
fn mv_far(m: &mut MVert, sz: i32) {
    let v = scene::transform_vertex_scheduled(Vec3I16::new(m.p[0], m.p[1], m.p[2]));
    if sz < NEAR_Z {
        // The GTE saturates SZ3 to 0 behind the eye; the near cut needs the unsaturated depth from the scheduled
        // transform (its COP2 input gap avoids stale V0 values on hardware). The side planes pass through the eye, so
        // a behind vertex's side outcodes come straight from its view position. (The culling tour's reference modes
        // keep outcode 0, so the tour proves this test never drops a visible tri.)
        m.sz = v.z;
        m.behind = u8::from(m.sz < NEAR_Z);
        if m.behind == 0 {
            let (x, y) = project_view([v.x, v.y, v.z]);
            m.sx = x;
            m.sy = y;
            m.scr = pack_vertex(x as i16, y as i16);
            m.oc = outcode_xy(x, y);
            return;
        }
        m.oc = if unsafe { CULL_MODE } == CULL_EXACT {
            view_outcode(v.x, v.y, v.z, unsafe { SOFT_PROJ_H })
        } else {
            0
        };
        return;
    }
    m.behind = 0;
    let (x, y) = project_view([v.x, v.y, v.z]);
    m.sx = x;
    m.sy = y;
    m.sz = v.z.max(NEAR_Z);
    m.scr = pack_vertex(m.sx as i16, m.sy as i16);
    m.oc = outcode_xy(m.sx, m.sy);
}


/// A triangle with a vertex behind the near plane: cut it against the plane
/// in MODEL space (each cut vertex is the edge lerped at `t` from the two
/// endpoints' view depths, exactly as [`new_vertex`] forms a split vertex, so
/// the neighbour sharing the edge cuts it at the identical point), backface
/// cull the in-front piece, and put the resulting 1-2 tris on
/// [`subdivide`]'s list as ordinary in-front tris: they get the same affine-warp
/// splitting, guard-band clip and packed emit as everything else.
///
/// This replaced a software path that clipped in view space and emitted the
/// fan directly: once the harmonic split existed, a near tri's in-front edge
/// kept splitting while every sub-tri still carried the behind vertex, so each
/// sliver paid the software clip (cs1065: 305 near clips a frame, +50ms).
#[inline(never)]
#[optimize(size)]
unsafe fn near_split(ctx: &mut Ctx, part: &Part, top: *mut Part) -> *mut Part {
    let (a, b, cc) = (&*part.v[0], &*part.v[1], &*part.v[2]);
    if TRACE_ROOM { ctx.st.near_clip = ctx.st.near_clip.saturating_add(1); }
    let nb = a.behind + b.behind + cc.behind;
    if nb == 3 {
        if TRACE_ROOM { ctx.st.near += 1; }
        return top;
    }
    let cull = ctx.cull && !ctx.tri.is_double_sided();
    if nb == 1 {
        // Rotate so the behind vertex is last: (a, b, x). The in-front quad
        // a, b, bx, ax keeps the winding as tris (a, b, bx) + (a, bx, ax).
        let (a, b, x) = if cc.behind != 0 {
            (a, b, cc)
        } else if a.behind != 0 {
            (b, cc, a)
        } else {
            (cc, a, b)
        };
        let ax = near_cut(ctx, a, x);
        let bx = near_cut(ctx, b, x);
        // The quad faces by its whole signed area. Its first half alone can be a sliver (an in-front corner a few units
        // ahead of the plane sits next to its own cut), whose rounded cut vertex may turn it over and cull the whole tri: on
        // the title's low ride a ground tri whose corner had just crossed the plane vanished for a frame.
        if cull && !screen_area2(a, b, bx).add_w(screen_area2(a, bx, ax)).is_negative() {
            if TRACE_ROOM { ctx.st.back += 1; }
            return top;
        }
        let state = (part.state & 0xFFFF) | (ctx.made as u32) << 16;
        top.write(Part { v: [a, bx, ax], state });
        top.add(1).write(Part { v: [a, b, bx], state });
        top.add(2)
    } else {
        // Rotate so the in-front vertex is first: (x, b, c) -> (x, xb, xc).
        let (x, b, c) = if a.behind == 0 {
            (a, b, cc)
        } else if b.behind == 0 {
            (b, cc, a)
        } else {
            (cc, a, b)
        };
        let xb = near_cut(ctx, x, b);
        let xc = near_cut(ctx, x, c);
        if cull && back_facing_mv(x, xb, xc) {
            if TRACE_ROOM { ctx.st.back += 1; }
            return top;
        }
        top.write(Part { v: [x, xb, xc], state: (part.state & 0xFFFF) | (ctx.made as u32) << 16 });
        top.add(1)
    }
}

/// The vertex where edge `front -> behind` crosses the near plane, formed in
/// model space from the endpoints' view depths (`front.sz >= NEAR_Z >
/// behind.sz`, the latter the true, unsaturated depth: see [`mv_far`]).
/// Attributes interpolate at the same `t`. Both tris sharing the edge see the
/// same front/behind roles, so they build the identical vertex.
#[inline]
unsafe fn near_cut(ctx: &mut Ctx, front: &MVert, behind: &MVert) -> &'static MVert {
    let za = front.sz.min(0xFFFF);
    let zb = behind.sz.max(-0xFFFF);
    // A caller may still present inconsistent endpoint depths. Then the edge
    // has no interior crossing; keep its in-front endpoint without dividing.
    let Some(t) = crate::clip_depth::crossing_q12(za, zb, NEAR_Z) else {
        #[cfg(feature = "jitlog")]
        unsafe {
            static mut REPORTED: bool = false;
            if !REPORTED {
                REPORTED = true;
                let d = crate::font::dec_i32;
                crate::telemetry::dprint("NEARCUT za=");
                crate::telemetry::dprint(d(za).as_str());
                crate::telemetry::dprint(" zb=");
                crate::telemetry::dprint(d(zb).as_str());
                for (tag, v) in [(" front=", front), (" behind=", behind)] {
                    crate::telemetry::dprint(tag);
                    for &p in &v.p {
                        crate::telemetry::dprint(" ");
                        crate::telemetry::dprint(d(p as i32).as_str());
                    }
                }
                crate::telemetry::dprint("\n");
            }
        }
        return new_vertex(ctx, front, behind, 0, true);
    };
    new_vertex(ctx, front, behind, t, true)
}

/// Screen-edge planes for [`screen_split`], in outcode-bit order.
const SCREEN_PLANES: [(u8, u8); 4] = [(OC_L, 0), (OC_R, 1), (OC_T, 2), (OC_B, 3)];

/// Signed "inside" measure of an in-front vertex against screen plane `k`
/// (0 left, 1 right, 2 top, 3 bottom): the view-space plane distance scaled by
/// `h`, i.e. `(screen coord - edge) * z`, positive inside. Linear along a
/// model-space edge, so the crossing parameter is `da / (da - db)`.
#[inline]
fn screen_plane_d(v: &MVert, k: u8) -> Wide {
    let z = v.sz.min(0xFFFF) as i32;
    match k {
        0 => Wide::mul(v.sx, z),
        1 => Wide::mul(SCR_W - v.sx, z),
        2 => Wide::mul(v.sy, z),
        _ => Wide::mul(SCR_H - v.sy, z),
    }
}

/// `screen_plane_d(v, k)` is not negative: the depth factor is positive (`sz >= NEAR_Z`), so only the sign of the
/// coordinate offset matters, and the 64-bit product is not formed to read it.
#[inline(always)]
fn screen_plane_in(v: &MVert, k: u8) -> bool {
    match k {
        0 => v.sx >= 0,
        1 => v.sx <= SCR_W,
        2 => v.sy >= 0,
        _ => v.sy <= SCR_H,
    }
}

/// Q12 crossing parameter `da / (da - db)` for plane measures of opposite sign,
/// reduced to a 32-bit divide (no 64-bit division on this target).
#[inline]
fn plane_t(da: Wide, db: Wide) -> i32 {
    let (ma, mb) = (da.abs(), db.abs());
    let m = if mb > ma { mb } else { ma };
    let lead = if m.high() != 0 { m.high().leading_zeros() } else { 32 + m.low_u32().leading_zeros() };
    let sh = (64 - lead as i32 - 18).max(0) as u32;
    let da = da.sar(sh).low();
    let db = db.sar(sh).low();
    let den = da - db;
    if den == 0 {
        return 0;
    }
    ((da << 12) / den).clamp(0, 4096)
}

/// The vertex where edge `a-b` crosses screen plane `k`, formed in model space
/// (canonical endpoint order) and projected + coloured like a split vertex.
///
/// Its raster position (`dx`, `dy`, drawn as `sx + dx`) is then moved onto the
/// edge's own screen-space line (through the endpoints' exact screen
/// coordinates), rounded along the plane to the side AWAY from the polygon being
/// clipped. A neighbour that is drawn whole (the leaf shortcut emits tris that
/// hang off-screen but stay inside the guard band uncut) rasterises that very
/// line; a cut vertex rounded to the nearest pixel, as the model-space lerp and
/// the GTE projection leave it, can sit up to half a pixel inside it and open a
/// seam of background pixels along the shared edge (the dotted diagonals at the
/// screen corners). On the outer side the cut piece overlaps the neighbour
/// instead and never leaves a gap. Every decision (split, cull, which side of
/// the next plane) keeps reading the unsnapped `sx`/`sy`, so the two tris that
/// share an edge always agree on whether to split it; snapping `sx`/`sy`
/// themselves made them disagree and opened T-junctions (E: 4 crack pixels to 17).
/// A blended surface shows an overlap: each pixel two of its tris both cover is blended twice (the pale lines on the floor of Gohma's
/// lair). Its tris all come through here once they cross a screen edge ([`draw_whole`]), so both sides of an edge make the same cut
/// vertex, and it is the same rounding for both.
/// `inside` is any point of the polygon off the edge (the polygon is convex, so
/// every other vertex is on its inside); "away" is the opposite side of the line.
#[inline]
unsafe fn screen_cut(ctx: &mut Ctx, a: &MVert, b: &MVert, k: u8, inside: (i32, i32)) -> &'static MVert {
    let (a, b) = in_order(a, b);
    let t = plane_t(screen_plane_d(a, k), screen_plane_d(b, k));
    let m = new_vertex(ctx, a, b, t, false);
    let shared = ctx.tri.flags & TRI_BLENDS != 0;
    // Exact crossing of the screen-space line a-b with the plane: the plane
    // fixes one coordinate (`plane`); the other is `num / d_p` along the edge.
    // Only for endpoints within the GTE's own +-1023 range, which keeps every
    // product in 32 bits; an edge that reaches farther is outside the guard
    // band, so its neighbours are all cut (identically) rather than drawn whole.
    let near = |v: i32| (v + 1023) as u32 <= 2046;
    if near(a.sx) && near(a.sy) && near(b.sx) && near(b.sy) {
        let (ax, ay, bx, by) = (a.sx, a.sy, b.sx, b.sy);
        let (plane, a_p, a_c, d_p, d_c) = match k {
            0 => (0, ax, ay, bx - ax, by - ay),
            1 => (SCR_W, ax, ay, bx - ax, by - ay),
            2 => (0, ay, ax, by - ay, bx - ax),
            _ => (SCR_H, ay, ax, by - ay, bx - ax),
        };
        if d_p != 0 {
            // Floor and ceiling of `num / d_p` with a positive divisor
            // (`div_euclid` by a negative one rounds up).
            let num = a_c * d_p + (plane - a_p) * d_c;
            let (num, d_p) = if d_p < 0 { (-num, -d_p) } else { (num, d_p) };
            let lo = num.div_euclid(d_p);
            let hi = if lo * d_p == num { lo } else { lo + 1 };
            // Which candidate lies on the outer side of the edge: opposite to
            // `inside`.
            let cr = |vx: i32, vy: i32| (bx - ax) * (vy - ay) - (by - ay) * (vx - ax);
            let ref_side = cr(inside.0, inside.1).signum();
            let side = |c: i32| {
                let (vx, vy) = if k < 2 { (plane, c) } else { (c, plane) };
                cr(vx, vy) * ref_side
            };
            let c = if side(lo) <= 0 || shared { lo } else { hi };
            let (tx, ty) = if k < 2 { (plane, c) } else { (c, plane) };
            // The snap is at most a couple of pixels: the GTE and the lerp are
            // within one of the exact crossing.
            m.dx = (tx - m.sx).clamp(-100, 100) as i8;
            m.dy = (ty - m.sy).clamp(-100, 100) as i8;
        }
    } else {
        far_snap(m, a, b, k, inside, shared);
    }
    // The cut moved the raster position onto the plane (`dx`, `dy`). An edge between two vertices already on an earlier
    // plane (the polygon's boundary after the left cut, cut again by the top plane) crosses this one at a corner: keep
    // it on that plane too ([`snap_planes`]); then record every plane the vertex is on.
    let (rx, ry) = (m.sx + m.dx as i32, m.sy + m.dy as i32);
    let e = (rx == 0) as u8 | ((rx == SCR_W) as u8) << 1 | ((ry == 0) as u8) << 2 | ((ry == SCR_H) as u8) << 3;
    let corner = a.edge & b.edge;
    if corner != 0 {
        snap_planes(m, e | corner);
    } else {
        m.edge = e;
        m.scr = pack_vertex(rx as i16, ry as i16);
    }
    m
}

/// `floor(a * b / c)` and its remainder for `c < 2^30`, in 32-bit arithmetic only (shift and add over
/// the bits of `b`; the guest has no 64-bit multiply or divide). The caller guarantees the quotient
/// fits 32 bits.
#[inline(never)]
fn muldiv_floor(a: u32, b: u32, c: u32) -> (u32, u32) {
    let q0 = a / c;
    let r = a % c;
    let (mut q, mut rem) = (0u32, 0u32);
    let mut bit = 32;
    while bit > 0 {
        bit -= 1;
        q <<= 1;
        rem <<= 1;
        if rem >= c {
            rem -= c;
            q += 1;
        }
        if (b >> bit) & 1 != 0 {
            rem += r;
            if rem >= c {
                rem -= c;
                q += 1;
            }
        }
    }
    (q0 * b + q, rem)
}

/// Sign of the cross product of `(b - a)` and `(o - a)` for points anywhere in the 32-bit range:
/// the three offsets are shifted down together until their products fit, so only a sliver within a
/// pixel of degenerate can come out wrong (it only picks which side a cut vertex rounds to).
#[inline(never)]
fn cross_sign(a: (i32, i32), b: (i32, i32), o: (i32, i32)) -> i32 {
    let (bx, by, ox, oy) = (b.0 - a.0, b.1 - a.1, o.0 - a.0, o.1 - a.1);
    let m = bx.abs().max(by.abs()).max(ox.abs()).max(oy.abs());
    let sh = (32 - (m as u32).leading_zeros() as i32 - 14).max(0);
    let (bx, by, ox, oy) = (bx >> sh, by >> sh, ox >> sh, oy >> sh);
    (bx * oy - by * ox).signum()
}

/// [`screen_cut`]'s exact raster snap for an edge with an endpoint beyond +-1023 px (a near-plane cut
/// of a floor tri that runs far past the screen). The model-space lerp that placed `m` rounds to whole
/// model units, which is `H / z` pixels each: tens of pixels for a cut a few dozen units from the eye,
/// and it left a ragged strip along the screen edge (the title's bottom corners). The crossing of the
/// screen-space line with the plane has no such error; it is the same value the near branch computes,
/// here with a shift-and-add multiply-divide so every intermediate stays 32-bit.
#[inline(never)]
fn far_snap(m: &mut MVert, a: &MVert, b: &MVert, k: u8, inside: (i32, i32), shared: bool) {
    let (ax, ay, bx, by) = (a.sx, a.sy, b.sx, b.sy);
    let (plane, a_p, a_c, d_p, d_c) = match k {
        0 => (0, ax, ay, bx - ax, by - ay),
        1 => (SCR_W, ax, ay, bx - ax, by - ay),
        2 => (0, ay, ax, by - ay, bx - ax),
        _ => (SCR_H, ay, ax, by - ay, bx - ax),
    };
    // The cut coordinate is `a_c + (plane - a_p) * d_c / d_p`. Edges whose offsets pass 2^30 are
    // not worth snapping: the lerp position stands.
    let (pp, dc, dp) = (plane - a_p, d_c, d_p);
    if dp == 0 || pp.abs() >= 1 << 30 || dc.abs() >= 1 << 30 || dp.abs() >= 1 << 30 {
        return;
    }
    let (q, rem) = muldiv_floor(pp.unsigned_abs(), dc.unsigned_abs(), dp.unsigned_abs());
    let negative = (pp < 0) ^ (dc < 0) ^ (dp < 0);
    let q = q as i32;
    let frac = rem != 0;
    // Floor and ceiling of the exact crossing.
    let (lo, hi) = if negative {
        (a_c - q - frac as i32, a_c - q)
    } else {
        (a_c + q, a_c + q + frac as i32)
    };
    let c = if !frac || shared {
        lo
    } else {
        // cr(vx, vy) of a point on the plane at coordinate `c` has the sign of
        // `sgn * (c - exact)`; the candidate below the exact crossing is on the outer side when
        // `-sgn * ref_side <= 0`, `ref_side` being the side the polygon lies on.
        let sgn = if (dp > 0) == (k < 2) { 1 } else { -1 };
        let ref_side = cross_sign((ax, ay), (bx, by), inside);
        if -sgn * ref_side <= 0 { lo } else { hi }
    };
    let (tx, ty) = if k < 2 { (plane, c) } else { (c, plane) };
    m.dx = (tx - m.sx).clamp(-100, 100) as i8;
    m.dy = (ty - m.sy).clamp(-100, 100) as i8;
}

/// Sutherland-Hodgman step of an `n`-vertex polygon against screen plane `k`.
#[inline(never)]
#[optimize(size)]
unsafe fn screen_clip_poly(ctx: &mut Ctx, poly: &mut [&MVert; 8], n: usize, k: u8) -> usize {
    // Only the corners in use: the whole array would go through memcpy.
    let mut src = [core::mem::MaybeUninit::<&MVert>::uninit(); 8];
    for (to, from) in src.iter_mut().zip(poly.iter()).take(n) {
        to.write(from);
    }
    // SAFETY: the first `n` were just written.
    let src: &[&MVert] = core::slice::from_raw_parts(src.as_ptr().cast(), n.min(8));
    let mut m = 0;
    // Each vertex's side is tested once and carried to the next edge.
    let mut prev = src[n - 1];
    let mut prev_in = screen_plane_in(prev, k);
    for &cur in src {
        let cur_in = screen_plane_in(cur, k);
        if cur_in != prev_in && m < 8 {
            // Any other vertex of the (convex) polygon lies inside the edge. (A far one
            // is skipped here: its products would overflow; see the fallback below.)
            let mut inside = (0i32, 0i32);
            let mut found = false;
            for &o in src {
                // The edge's own ends are on its line.
                if core::ptr::eq(o, prev) || core::ptr::eq(o, cur) {
                    continue;
                }
                if (o.sx + 4096) as u32 > 8192 || (o.sy + 4096) as u32 > 8192 {
                    continue;
                }
                let cr = (cur.sx - prev.sx) * (o.sy - prev.sy) - (cur.sy - prev.sy) * (o.sx - prev.sx);
                if cr != 0 {
                    inside = (o.sx, o.sy);
                    found = true;
                    break;
                }
            }
            if !found {
                // Every other vertex is far: any off-line vertex still names the polygon's side.
                for o in src {
                    if cross_sign((prev.sx, prev.sy), (cur.sx, cur.sy), (o.sx, o.sy)) != 0 {
                        inside = (o.sx, o.sy);
                        break;
                    }
                }
            }
            poly[m] = screen_cut(ctx, prev, cur, k, inside);
            m += 1;
        }
        if cur_in && m < 8 {
            poly[m] = cur;
            m += 1;
        }
        prev = cur;
        prev_in = cur_in;
    }
    m
}

/// An in-front tri with a vertex beyond a screen edge: cut it against the
/// crossed screen-edge planes in MODEL space (each cut vertex an edge lerp,
/// like [`near_split`]'s) and emit the on-screen polygon as a fan of ordinary
/// tris. Nothing off-screen is then ever split, and no sub-tri reaches the
/// software guard-band clip: with the harmonic split the near ground's
/// sub-tris had vertices thousands of pixels below the screen, and clipping
/// them one by one after the fact cost ~28ms a frame (cs150-174 profile).
#[inline(never)]
unsafe fn screen_split(ctx: &mut Ctx, part: &Part, mut top: *mut Part) -> *mut Part {
    let (a, b, cc) = (&*part.v[0], &*part.v[1], &*part.v[2]);
    if TRACE_ROOM { ctx.st.screen_clip = ctx.st.screen_clip.saturating_add(1); }
    let mut poly: [&MVert; 8] = [a, b, cc, a, a, a, a, a];
    let mut n = 3;
    let oc = a.oc | b.oc | cc.oc;
    for &(bit, k) in SCREEN_PLANES.iter() {
        if oc & bit == 0 {
            continue;
        }
        // SAFETY: the subdivision runs on the ordinary stack; this pass returns before the fan.
        n = ROOM_STACK::run(#[inline(always)] || screen_clip_poly(ctx, &mut poly, n, k));
        if n < 3 {
            if TRACE_ROOM { ctx.st.offscreen = ctx.st.offscreen.saturating_add(1); }
            return top;
        }
    }
    let state = (part.state & 0xFF) | (ctx.made as u32) << 16;
    for k in (1..n - 1).rev() {
        top.write(Part { v: [poly[0], poly[k], poly[k + 1]], state });
        top = top.add(1);
    }
    top
}

/// A GTE-projected vertex was saturated to the 11-bit SXY range, so its true
/// screen position is lost and the triangle must be re-projected from view space.
#[inline]
fn is_clamped(p: &Projected) -> bool {
    p.sx <= -1023 || p.sx >= 1023 || p.sy <= -1023 || p.sy >= 1023
}

/// True if the GTE's projection of this (in-front) vertex is trustworthy: not
/// saturated in SXY and not nearer than `H/2`, where RTPS's divide overflows.
#[inline]
fn gte_usable(p: &Projected) -> bool {
    !is_clamped(p) && (p.sz as i32) * 2 > unsafe { SOFT_PROJ_H }
}

#[inline]
fn back_facing(a: &Projected, b: &Projected, c: &Projected) -> bool {
    let dx0 = b.sx as i32 - a.sx as i32;
    let dy0 = b.sy as i32 - a.sy as i32;
    let dx1 = c.sx as i32 - a.sx as i32;
    let dy1 = c.sy as i32 - a.sy as i32;
    dx0 * dy1 - dx1 * dy0 >= 0
}

/// Twice the signed screen area of `a, b, c` (not negative: back-facing, as [`back_facing_mv`]), in 64 bits: a corner just
/// in front of the near plane projects to 10^4 pixels and more.
#[inline]
fn screen_area2(a: &MVert, b: &MVert, c: &MVert) -> Wide {
    Wide::mul(b.sx - a.sx, c.sy - a.sy).sub_w(Wide::mul(c.sx - a.sx, b.sy - a.sy))
}

#[inline]
fn back_facing_mv(a: &MVert, b: &MVert, c: &MVert) -> bool {
    let dx0 = b.sx - a.sx;
    let dy0 = b.sy - a.sy;
    let dx1 = c.sx - a.sx;
    let dy1 = c.sy - a.sy;
    dx0 * dy1 - dx1 * dy0 >= 0
}

/// Apply the prim-colour fold + pre-halve to a wide (clip-interpolated) RGB.
#[inline]
fn shade_rgb(rgb: (i32, i32, i32), prim: (u8, u8, u8)) -> (u8, u8, u8) {
    let c = Color {
        r: rgb.0.clamp(0, 255) as u8,
        g: rgb.1.clamp(0, 255) as u8,
        b: rgb.2.clamp(0, 255) as u8,
        a: 255,
    };
    shade(c, prim)
}

/// Pre-halve the baked N64 vertex shade for the PS1 `texel*colour/128` GPU
/// modulation (shade 255 -> ~127 ~= 1.0). When a non-trivial prim colour is
/// present, fold it in first (`shade * prim / 255`), mirroring the old combiner.
#[inline]
fn shade(c: Color, prim: (u8, u8, u8)) -> (u8, u8, u8) {
    // The cook sends (255, 255, 255) for "the combiner ignores PRIMITIVE"; anything
    // else, black included, is a real prim colour that modulates the texel.
    let use_prim = prim != (255, 255, 255);
    if use_prim {
        let m = |s: u8, p: u8| (((s as u16 * p as u16) / 255) >> 1) as u8;
        (m(c.r, prim.0), m(c.g, prim.1), m(c.b, prim.2))
    } else {
        (c.r >> 1, c.g >> 1, c.b >> 1)
    }
}

#[inline]
fn vv(p: &Pos) -> Vec3I16 {
    Vec3I16::new(p.x, p.y, p.z)
}

// ── Skeletal model (Link) ────────────────────────────────────────────────────

/// Skeleton primitives per FRAME (Link + the visible Kokiri NPCs share these
/// arrays; the counters live in [`SKEL_COUNT`] and reset in [`begin`]).
/// Skeleton textured primitives per frame. The nightmare beat uses 1,113, but three
/// Know-It-All Brothers plus Link hit the old 1,152 ceiling even with 781 room slots
/// unused. Allow actors to use half the pool, still bounded by actual remaining space
/// in draw_skeleton. This does not enlarge the shared packet arrays.
#[cfg(not(feature = "skelwide"))]
const MAX_SKEL_TEX_PRIMS: usize = POOL_TEX_PRIMS / 2;
/// `skelwide` (measurement, with `primpeak` and `nomusic`): a cap wide enough that no route reaches it (the shared pool grows by as much), so `OOT_PRIM_PEAK` is the real demand.
#[cfg(feature = "skelwide")]
const MAX_SKEL_TEX_PRIMS: usize = 2048;
/// Untextured skeleton prims (a tri whose texture slot is invalid): none were
/// seen drawing Link, villagers and the title riders: peak 4 (journey-deku-entry, through-gohma, primpeak), 32 keeps eight times that.
const MAX_SKEL_FLAT_PRIMS: usize = 32;
/// Entity-vs-terrain tie-break. The room sorts by its FAR vertex and entities by
/// their average, but a floor piece ending right under a character's feet has
/// the same far depth as the legs' average, and same-slot OT order draws the
/// later-inserted skeleton first, i.e. UNDER the floor (Link lost his legs on the
/// Kokiri terraces). Pull every entity tri a couple of buckets nearer so ties
/// resolve in its favour; self-ordering is unaffected (uniform per model).
const ENTITY_OT_BIAS: usize = 2;
/// Model-units -> world-units, folded into the per-limb GTE matrix. Child Link
/// is `Actor_SetScale(0.01)` in OoT, i.e. the skeleton's display-list coords
/// (stored ~100x for i16 animation precision) map to world units at **1/100**.
/// (This used to be 20, which drew Link 5x too large vs the 1:1 world; the follow
/// camera in `main.rs` is tuned to this value.)
const SKEL_SCALE_DEFAULT: i32 = 100;
/// Settable skeleton scale divisor (default 1/100 = gameplay child Link). The
/// title sets it bigger so the Epona rider matches her ~1/30 title scale.
static mut SKEL_SCALE: i32 = SKEL_SCALE_DEFAULT;
static mut SKEL_SCALE_RATIO: (i32,i32) = (1,1);
/// Title/gameplay skeleton colour modulation. PSX textured gouraud uses
/// `(128,128,128)` as neutral, so callers can temporarily dim a posed skeleton
/// without changing room lighting for the rest of the frame.
static mut SKEL_TINT: (u8, u8, u8) = (128, 128, 128);
/// Light skeleton vertices from the scene's light rig (the room's GTE sun, moon
/// and ambient) using the normals an SKM v3 carries, instead of the grey shade
/// baked into the blob. On for gameplay; the title and the model viewer keep the
/// baked look they were tuned against.
static mut SKEL_LIT: bool = false;
/// Switch skeleton lighting from the scene rig on or off (see [`SKEL_LIT`]).
pub fn set_skel_lit(on: bool) {
    unsafe { SKEL_LIT = on };
}

/// Is skeleton lighting from the scene rig on (see [`SKEL_LIT`])?
pub fn skel_lit() -> bool {
    unsafe { SKEL_LIT }
}

/// Override the skeleton scale divisor (smaller divisor = bigger Link). Reset to
/// [`SKEL_SCALE_DEFAULT`] for gameplay.
pub fn set_skel_scale(div: i32) {
    unsafe { SKEL_SCALE = div.max(1) };
}

/// Pause's native child transform0.046 relative to gameplay0.01. Geometry only;
/// pose rotations remain orthonormal for scene-rig normal lighting.
pub fn set_skel_scale_ratio(numerator: i32, denominator: i32) {
    unsafe {
        SKEL_SCALE_RATIO = (numerator.max(1), denominator.max(1));
    }
}

/// Draw every skeleton face from both sides (the original clears `G_CULL_BACK` for Gohma's decay), until set back to `false`.
static mut SKEL_NO_CULL: bool = false;
pub fn set_skel_no_cull(on: bool) {
    unsafe { SKEL_NO_CULL = on };
}

/// Override skeleton colour modulation. Reset to `(128,128,128)` for gameplay.
pub fn set_skel_tint(tint: (u8, u8, u8)) {
    unsafe { SKEL_TINT = tint };
}

#[inline]
fn skel_tint(c: (u8, u8, u8)) -> (u8, u8, u8) {
    let t = unsafe { SKEL_TINT };
    (
        ((c.0 as u16 * t.0 as u16) >> 7) as u8,
        ((c.1 as u16 * t.1 as u16) >> 7) as u8,
        ((c.2 as u16 * t.2 as u16) >> 7) as u8,
    )
}

static mut SKEL_PRIMS_FLAT: [TriGouraud; MAX_SKEL_FLAT_PRIMS] = [EMPTY_FLAT; MAX_SKEL_FLAT_PRIMS];
/// Skeleton primitive counters, shared by every `render_skeleton` call in a frame
/// so a second skeleton appends after the first instead of overwriting packets
/// the OT already links to.
static mut SKEL_COUNT: Counts = Counts { tex: 0, flat: 0, split_left: 0 };

/// World offset of the skeleton's root limb (pelvis) from the actor origin for
/// the current `pose` (`pose.pos[0] / SKEL_SCALE`). A cutscene camera that frames
/// the actor can subtract this from its at-point to place the origin so the
/// pelvis lands exactly where the camera looks (our `SKEL_SCALE` lifts the
/// animation's root translation more than OoT's 1/100, so the cue alone misframes
/// a close shot).
pub fn pelvis_offset(pose: &Pose) -> [i32; 3] {
    let s = unsafe { SKEL_SCALE };
    [pose.pos[0][0] / s, pose.pos[0][1] / s, pose.pos[0][2] / s]
}

/// Bit 7 of a skeleton tri's `tex_id`: drawn with both faces (SKM, see
/// `tools/oot-extract/src/skm.rs`).
const SKM_TRI_DOUBLE_SIDED: u8 = 0x80;

/// Most tris one skeleton call orders; any beyond go in unsorted.
const SK_MAX: usize = crate::skeleton_depth::FOREGROUND_CAPACITY;
/// Marks a flat (untextured) packet in a deferred entry's reference.
const SK_FLAT: u16 = 0x1F00;
/// Depth-sort buckets: the skeleton's own depth range is cut into this many.
const SK_BUCKETS: usize = 128;

// One word per queued triangle. Upper 18 bits are the exact sum of three depths.
// The low 14 carry a shared pool reference and the per-triangle decal bias.
// The OT shift stays fixed throughout a draw, so only the linker needs it.
use crate::skeleton_depth::{sort_key, sort_range, link_slot, DECAL};
static mut SK_KEY: [u32; SK_MAX] = [0; SK_MAX];
const SK_END: u16 = u16::MAX;
const _: () = assert!(SK_MAX < SK_END as usize);
/// Scratchpad offset of [`sk_flush`]'s bucket list heads (`SK_BUCKETS` halfwords).
const SK_HEAD_SP: usize = 0;
const _: () = assert!(SK_HEAD_SP + 2 * SK_BUCKETS <= SKEL_STACK_LO, "bucket heads must stay below every scratchpad stack region");

/// Queue one skeleton tri for [`sk_flush`] (`reference` = packet index, or'd
/// with [`SK_FLAT`]); a tri past the cap goes straight into the OT.
#[inline(always)]
fn sk_defer(n: &mut usize, reference: u16, sumz: u32) {
    let key = sort_key(sumz, reference as usize);
    if *n < SK_MAX {
        unsafe {
            SK_KEY[*n] = key;
        }
        *n += 1;
    } else {
        // As before, overflow bypasses both the stable sort and the lid floor.
        // The unbiased Shop keeper is admitted only if all triangles fit.
        sk_overflow(key);
    }
}

#[cold]
#[inline(never)]
fn sk_overflow(key: u32) {
    sk_link(key, unsafe { OT_SHIFT }, ENTITY_OT_BIAS, 1);
}

#[inline(always)]
fn sk_link(key: u32, shift: u32, bias: usize, floor: usize) {
    let reference = (key as u16) & (DECAL - 1);
    let otz = link_slot(key, OT_LEN, shift, bias, floor);
    unsafe {
        if reference < SK_FLAT {
            // The shared texture pool is indexed in the emitter, even when the list overflows.
            ot_add(otz, &mut PRIMS_TEX[reference as usize], TriTexturedGouraud::WORDS);
        } else {
            let i = (reference & !(SK_FLAT | ENT_POOL)) as usize;
            if reference & ENT_POOL == 0 {
                ot_add(otz, &mut SKEL_PRIMS_FLAT[i], TriGouraud::WORDS);
            } else {
                ot_add(otz, &mut PRIMS_FLAT[i], TriGouraud::WORDS);
            }
        }
    }
}

/// Only flat packets have separate entity and skeleton pools.
const ENT_POOL: u16 = 0x80;
const _: () = {
    assert!(MAX_TEX_PRIMS <= SK_FLAT as usize);
    assert!(SK_FLAT + 2 * ENT_POOL == DECAL);
    assert!(MAX_FLAT_PRIMS <= ENT_POOL as usize && MAX_SKEL_FLAT_PRIMS <= ENT_POOL as usize);
};
/// A model draw (`render_actor_skinned`) is collecting its tris for [`sk_flush`], and how many.
static mut ENT_DEFER: bool = false;
static mut ENT_N: usize = 0;

/// Put one entity tri's packet into the OT, or hold it for the model's nearest-first flush while
/// a model draw is collecting (the same ordering the skeletons get). Room tris (`sort_far`) go
/// straight in.
#[inline(always)]
unsafe fn entity_put(sort_far: bool, flat: bool, n: usize, otz: usize, sumz: u32, flags: u8) {
    unsafe {
        if !sort_far && ENT_DEFER {
            let r = n as u16 | if flat { SK_FLAT | ENT_POOL } else { 0 };
            // For a deferred entity, late_slot subtracts one only on flag 2.
            let extra = if flags & 2 != 0 { DECAL } else { 0 };
            sk_defer(&mut *core::ptr::addr_of_mut!(ENT_N), r | extra, sumz);
        } else if flat {
            ot_add(otz, &mut PRIMS_FLAT[n], TriGouraud::WORDS);
        } else if sort_far {
            // Linked by [`link_room`], in triangle order.
            (*core::ptr::addr_of_mut!(PRIMS_TEX).cast::<TriTexturedGouraud>().add(n)).tag = otz as u32;
        } else {
            ot_add(otz, &mut PRIMS_TEX[n], TriTexturedGouraud::WORDS);
        }
    }
}

/// Link the room's textured packets `from..to` of the pool, each by the slot its tag holds ([`entity_put`]): [`ot_add`]
/// in a loop of its own.
#[inline(always)]
unsafe fn link_room(from: *mut TriTexturedGouraud, to: *mut TriTexturedGouraud) {
    let table = core::ptr::addr_of_mut!(OT).cast::<u32>();
    let mut p = from;
    while p != to {
        let slot = table.add((*p).tag as usize);
        (*p).tag = *slot & 0xFF_FFFF | (TriTexturedGouraud::WORDS as u32) << 24;
        *slot = p as u32 & 0xFF_FFFF;
        p = p.add(1);
    }
}

/// The triangles [`draw_whole`] put off, at most [`LATER`] at a time.
const LATER: usize = 32;
#[derive(Clone, Copy)]
struct Later {
    /// The triangle, and the end of the pool's packets when it was put off and once it was drawn.
    k: u16,
    before: u16,
    end: u16,
}

/// Draw the triangles put off (the whole ones between them are packed from `from` on), then link all in triangle order.
#[inline(never)]
unsafe fn draw_later(ctx: &mut Ctx, s: &mut Source, later: &mut [Later], from: usize) {
    let whole = ctx.c.tex;
    if ctx.fast == 0 && !later.is_empty() {
        // Few of the hot vertices are read again: the vertices the cuts make take their place in the scratchpad.
        let to = core::ptr::addr_of_mut!(MV_SCRATCH.room.hot).cast::<HotVert>();
        for i in 0..s.nv {
            to.add(i).write(*s.hot.add(i));
        }
        s.hot = to;
        s.corners = (psx_rt::scratchpad::BASE + CORNER_SP) as *mut [MVert; 3];
        ctx.fast = FAST;
    }
    for l in later.iter_mut() {
        room_corners(ctx, s, l.k as usize);
        l.end = ctx.c.tex as u16;
    }
    let at = |n: usize| core::ptr::addr_of_mut!(PRIMS_TEX).cast::<TriTexturedGouraud>().add(n);
    let (mut p, mut q) = (at(from), at(whole));
    for l in later.iter() {
        let (before, end) = (at(l.before as usize), at(l.end as usize));
        link_room(p, before);
        link_room(q, end);
        (p, q) = (before, end);
    }
    link_room(p, at(whole));
}

/// Put the deferred tris into the ordering table, nearest first.
///
/// The table's slot is a few world units deep (4 at the Kokiri shift), but a
/// character's layers sit closer than that: the hat shell is a fraction of a
/// unit above the head, the collar above the tunic. Tris that share a slot
/// come out in reverse insertion order, so inserting by ascending depth sum
/// draws the far one first inside every slot, which is the order the N64's
/// depth buffer gives. A bucket sort over the skeleton's own depth range
/// does it; it replaced a hand-tuned 48-slot hat bias that pulled the hat in
/// front of the face.
fn sk_flush(n: usize, bias: usize, floor: usize) {
    if n == 0 {
        return;
    }
    debug_assert!(n <= SK_MAX);
    // SAFETY: [`sk_defer`] fills the queue in order and stops at its end.
    let keys = unsafe { core::slice::from_raw_parts(core::ptr::addr_of!(SK_KEY).cast::<u32>(), n) };
    let ot_shift = unsafe { OT_SHIFT };
    let (mut lo, mut hi) = (u32::MAX, 0u32);
    for &key in keys {
        lo = lo.min(key);
        hi = hi.max(key);
    }
    let (lo, shift) = sort_range(lo, hi, SK_BUCKETS as u32);
    // One list per bucket, built from the last tri back so each lists its tris in ascending index order: walking the
    // buckets in order links the tris ascending by bucket, ties in insertion order (the stable counting sort's order).
    // The heads live in the scratchpad (one-cycle loads): every caller runs after its draw kernel, when nothing there
    // is live, and bytes 0..256 lie below every scratchpad stack region.
    // SAFETY: `SK_HEAD_SP + 2 * SK_BUCKETS` is inside the 1 KB scratchpad; the address goes through a register the
    // optimiser cannot see into (a known constant would be rebuilt at every use).
    let head = unsafe {
        core::slice::from_raw_parts_mut(core::hint::black_box(psx_rt::scratchpad::BASE + SK_HEAD_SP) as *mut u16, SK_BUCKETS)
    };
    head.fill(SK_END);
    // SAFETY: the projection kernel has returned. No vertex borrow survives
    // into the sort. Each list entry is written before its index is linked.
    // All callers have restored the RAM stack. Reuse its retired scratchpad
    // region for links when the entire chain fits after the live bucket heads.
    const LINKS: usize = SK_HEAD_SP + 2 * SK_BUCKETS;
    const CAPACITY: usize = (psx_rt::scratchpad::SIZE - LINKS) / 2;
    let next = if n <= CAPACITY {
        // SAFETY: aligned, disjoint from head, bounded by the physical end.
        unsafe {
            core::slice::from_raw_parts_mut(
                core::hint::black_box(psx_rt::scratchpad::BASE + LINKS) as *mut u16, CAPACITY,
            )
        }
    } else {
        unsafe { &mut *core::ptr::addr_of_mut!(MV_SCRATCH.next) as &mut [u16] }
    };
    for (k, &key) in keys.iter().enumerate().rev() {
        let b = ((key - lo) >> shift) as usize;
        // SAFETY: `sort_range` picks the shift that brings the highest key's bucket under `SK_BUCKETS`; both link
        // arrays hold `n` entries.
        unsafe {
            *next.get_unchecked_mut(k) = *head.get_unchecked(b);
            *head.get_unchecked_mut(b) = k as u16;
        }
    }
    for &first in head.iter() {
        let mut k = first;
        while k != SK_END {
            let i = k as usize;
            // SAFETY: the lists hold the indices linked above.
            unsafe {
                sk_link(*keys.get_unchecked(i), ot_shift, bias, floor);
                k = *next.get_unchecked(i);
            }
        }
    }
}

/// One limb's GTE transform for [`render_skeleton`]: rotation =
/// `(camera_view * world_rot) << SKEL_VSHIFT / scale` (rounded), translation =
/// the actor's view position plus `(camera_view . limb position) / (scale *
/// 4096)` (rounded). The product runs on the GTE (MVMVA computes the same
/// `(row . column) >> 12` per cell as `Mat3I16::mul`, saturating the same way).
#[derive(Clone, Copy)]
#[repr(C)]
struct LimbXf {
    r: Mat3I16,
    // Named, initialized storage so reusing the region as vertices never
    // observes implicit padding left by a typed matrix store.
    spare: i16,
    t: [i32; 3],
}

/// [`div_round`] for `d > 0` and `|n| + d / 2` below 2^31, without a branch: one unsigned division of the magnitude.
#[inline(always)]
fn div_near(n: i32, d: i32) -> i32 {
    let sign = n >> 31;
    let q = (((n ^ sign) - sign) as u32 + d as u32 / 2) / d as u32;
    (q as i32 ^ sign) - sign
}

/// `fold`: the view is `1 << fold` times finer ([`skel_fold_shift`]), at most 4 times: a limb within 2^17 model units of
/// the root keeps the shifted products inside an `i32`.
#[inline(always)]
fn limb_xf(mut r: Mat3I16, cam_r: &Mat3I16, pose: &Pose, m: usize, actor_t: &[i32; 3], scale: i32, fold: u32) -> LimbXf {
    for a in 0..3 {
        for b in 0..3 {
            r.m[a][b] = div_near((r.m[a][b] as i32) << (SKEL_VSHIFT + fold), scale) as i16;
        }
    }
    let d = scale << 12;
    let t = [
        actor_t[0] + div_near(mdot_raw(&cam_r.m[0], &pose.pos[m]) << fold, d),
        actor_t[1] + div_near(mdot_raw(&cam_r.m[1], &pose.pos[m]) << fold, d),
        actor_t[2] + div_near(mdot_raw(&cam_r.m[2], &pose.pos[m]) << fold, d),
    ];
    LimbXf { r, spare: 0, t }
}

/// [`limb_xf`] at any scale and ratio.
#[inline(never)]
#[optimize(size)]
fn limb_xf_ratio(
    cam_r: &Mat3I16,
    pose: &Pose,
    m: usize,
    actor_t: &[i32; 3],
    scale: i32,
    numerator: i32,
    denominator: i32,
) -> LimbXf {
    let mut r = limb_lights(cam_r, &pose.rot[m]);
    for a in 0..3 {
        for b in 0..3 {
            r.m[a][b] = div_near(
                (i32::from(r.m[a][b]) << SKEL_VSHIFT) * numerator,
                scale * denominator,
            ) as i16;
        }
    }
    let d = Wide::mul(scale, denominator).shl_by(12);
    let component = |axis| {
        let value = Wide::mul(mdot_raw(&cam_r.m[axis], &pose.pos[m]), numerator);
        actor_t[axis] + crate::wdiv::div_round_fit(value, d)
    };
    LimbXf {
        r,
        spare: 0,
        t: [component(0), component(1), component(2)],
    }
}

/// View-space position of a world point under the caller's loaded view.
fn view_pos(origin: [i32; 3], cam_r: &Mat3I16, cam_t: [i32; 3]) -> Vec3I32 {
    Vec3I32::new(
        mdot(&cam_r.m[0], &origin) + cam_t[0],
        mdot(&cam_r.m[1], &origin) + cam_t[1],
        mdot(&cam_r.m[2], &origin) + cam_t[2],
    )
}

/// Is a world-space sphere (centre `origin`, radius `r`) inside the view the
/// caller loaded (`cam_r`, `cam_t`)? The room's near, fog-far and side-plane
/// culls apply when picking actors worth posing.
pub fn sphere_in_view(origin: [i32; 3], r: i32, cam_r: &Mat3I16, cam_t: [i32; 3]) -> bool {
    let vc = view_pos(origin, cam_r, cam_t);
    !out_of_view(vc, r)
}

#[inline]
fn sk_pose_range_ok(pose_limbs: u8, skeleton_limbs: u8) -> bool {
    pose_limbs != 0
        && pose_limbs == skeleton_limbs
        && pose_limbs as usize <= crate::skeleton::MAX_LIMBS
}

/// Draw a posed skeleton on top of the room. Each limb gets its own GTE matrix
/// (camera_view * limb_world_rot, with the scale folded in) and translation
/// (camera_view applied to the limb's scaled world position), then its mesh is
/// projected + depth-sorted into the shared ordering table.
pub fn render_skeleton(
    skm: &Skm,
    pose: &Pose,
    slots: &[TexSlot],
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
    origin: [i32; 3],
) {
    render_skeleton_context(skm, pose, slots, cam_r, cam_t, origin, true, None);
}

/// A photographed foreground must occlude the actor at its authored depth.
/// The exterior terrain tie-break would pull the keeper through the counter.
pub fn render_skeleton_foreground(
    skm: &Skm,
    pose: &Pose,
    slots: &[TexSlot],
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
    origin: [i32; 3],
) {
    // Foreground correction happens before deferred insertion. A larger
    // model could bypass that path, so reject it rather than claim its depth
    // ordering is correct. The immutable native keeper has 420 triangles.
    let total = skm.limbs().iter().map(|limb| limb.num_tris as usize).sum();
    if !crate::skeleton_depth::foreground_supported(total) {
        return;
    }
    render_skeleton_context(skm, pose, slots, cam_r, cam_t, origin, false, None);
}

/// A red environment colour for a leading run of vertices on one limb.
/// The cooked model must not share those vertices across the material boundary.
#[derive(Clone, Copy)]
pub(crate) struct RedRun {
    pub limb: u8,
    pub vertices: u8,
    pub red: u8,
}

pub(crate) fn render_skeleton_context(
    skm: &Skm,
    pose: &Pose,
    slots: &[TexSlot],
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
    origin: [i32; 3],
    terrain_bias: bool,
    red_run: Option<RedRun>,
) {
    // Validate the limb count/range before entering scratch. Every matrix
    // index below is then a limb index or a flex run clamped to this range.
    if !sk_pose_range_ok(pose.num_limbs, skm.num_limbs) {
        return;
    }
    if skm.has_blade_coordinates() {
        let Some(reflection) = (unsafe { BLADE_LOOK_AT }) else { return; };
        if !prepare_blade_coordinates(skm,pose,&reflection) { return; }
    }
    // The R3000A has no data cache: a main-RAM load stalls about six cycles and
    // the scratchpad loads in one. This draw spills heavily (the stack reloads
    // were 12% of its cycles), so its frames run on the scratchpad stack. Same
    // instructions, same results; the post-link guard checks the whole call
    // tree against the 620-byte budget in region 384..1024 (20 guard bytes).
    // SAFETY: nothing else keeps scratchpad bytes live across this call (the
    // game uses none), no handler pushes onto the interrupted stack (gameplay
    // runs with interrupts off; the title's psx-rt handler touches only k0/k1),
    // and the complete call tree must pass that post-link stack guard.
    let point_lit = bind_world_point_light(origin);
    // The setup runs on that stack first, by itself: its temporaries would widen the draw's frame, and with it take
    // scratchpad from the projected vertices.
    let completion = unsafe {
        match psx_rt::scratchpad::ScratchpadStack::<SKEL_STACK_LO, 1024>::run(#[inline(always)] || skeleton_setup(skm, pose, cam_r, cam_t, origin)) {
            SKELETON_UNSEEN => None,
            fold_shift => psx_rt::scratchpad::ScratchpadStack::<SKEL_STACK_LO, 1024>::run(#[inline(always)] || {
                render_skeleton_body(skm, pose, slots, fold_shift, red_run)
            }),
        }
    };
    // The room pass loads the same rig: the point light lights skeletons only.
    if point_lit {
        clear_point_light();
    }
    // The scratch kernel returns only numbers. Stable sorting and OT linking
    // use their existing persistent arrays, synchronously after SP restoration.
    // Nothing may draw/re-enter or reuse those arrays between these phases.
    if let Some(completion) = completion {
        let floor = unsafe { SKEL_OTZ_FLOOR }.max(1) as usize;
        let bias = if terrain_bias { ENTITY_OT_BIAS } else { 0 };
        sk_flush(completion.deferred, bias, floor);
        let sc = unsafe { &mut *core::ptr::addr_of_mut!(SKEL_COUNT) };
        sc.tex = completion.tex;
        sc.flat = completion.flat;
        stage_end(stage::PLAYER_DRAW);
    }
}

/// Native held-item limb replacement. Mesh blocks still advance for hidden
/// limbs, preserving flex matrix tags and the original skeleton hierarchy.
pub fn render_skeleton_hidden(
    skm: &Skm, pose: &Pose, slots: &[TexSlot], cam_r: &Mat3I16,
    cam_t: [i32; 3], origin: [i32; 3], hidden: u32,
) {
    unsafe { SKEL_HIDDEN_LIMBS = hidden; }
    render_skeleton(skm, pose, slots, cam_r, cam_t, origin);
    unsafe { SKEL_HIDDEN_LIMBS = 0; }
}

/// The water draws between its bed and the banks, earlier than the swimmer. Keep Link and his gear in their
/// ordinary depth slots so the banks still occlude them. Only limbs below this plane blend with the water.
/// Gameplay uses 100 model units per world unit. A plane below every joint switches the effect off.
static mut SWIMMER_PLANE:i32 = i16::MIN as i32 * SKEL_SCALE_DEFAULT;
pub fn set_swimmer_plane(relative_height:i32) {
    unsafe { SWIMMER_PLANE = relative_height * SKEL_SCALE_DEFAULT; }
}

static mut SKEL_HIDDEN_LIMBS: u32 = 0;
pub fn render_skeleton_reflect_hidden(
    skm: &Skm, pose: &Pose, slots: &[TexSlot], camera: &Mat3I16,
    translation: [i32; 3], origin: [i32; 3], eye: [i32; 3], object: [i32; 3], hidden: u32,
) {
    unsafe { SKEL_HIDDEN_LIMBS = hidden; }
    render_skeleton_reflect(skm, pose, slots, camera, translation, origin, eye, object);
    unsafe { SKEL_HIDDEN_LIMBS = 0; }
}
static mut BLADE_LOOK_AT: Option<Mat3I16> = None;


/// Native func_8002EBCC reflects around the Player origin, using the current
/// eye and world-up. Camera.at is a separate gameplay focus and is not used.
pub fn render_skeleton_reflect(
    skm:&Skm, pose:&Pose, slots:&[TexSlot], camera:&Mat3I16,
    translation:[i32;3], origin:[i32;3], eye:[i32;3], object:[i32;3],
) {
    let (reflection,_) = crate::titlecam::look_at(eye.map(|v|v>>4),object.map(|v|v>>4));
    unsafe { BLADE_LOOK_AT=Some(reflection); }
    render_skeleton(skm,pose,slots,camera,translation,origin);
    unsafe { BLADE_LOOK_AT=None; }
}

/// Generated blade coordinates run on the normal stack before entering the
/// unchanged scratch renderer. All authored flex matrix tags are honored.
#[inline(never)]
#[optimize(size)]
fn prepare_blade_coordinates(skm:&Skm, pose:&Pose, camera:&Mat3I16) -> bool {
    let Some(limb)=skm.limbs().get(15) else { return false; };
    if limb.num_verts as usize>MAX_CHUNK_VERTS { return false; }
    let offset=(0..15).fold(0,|offset,index|skm.limb_mesh_at(index,offset).next);
    let mesh=skm.limb_mesh_at(15,offset);
    let mut basis=crate::sword_material::Basis::NONE;
    for (index,(&[x,y],pos)) in mesh.nxy.iter().zip(mesh.pos).enumerate() {
        let matrix=mesh.mtx[index] as usize;
        if matrix>=pose.num_limbs as usize { return false; }
        let generated=basis.uv(matrix,[x,y,pos.nz].map(crate::skeleton::normal_s8),&pose.rot[matrix],camera);
        unsafe { MV_SCRATCH.skeleton.blade_uvs[index]=crate::skeleton::Uv { u:generated[0],v:generated[1] }; }
    }
    true
}

// No scratch pointer, model view or callback can escape the kernel.
struct SkeletonCompletion { deferred: usize, tex: usize, flat: usize }

#[inline(never)]
fn render_skeleton_body(
    skm: &Skm,
    pose: &Pose,
    slots: &[TexSlot],
    fold_shift: u32,
    red_run: Option<RedRun>,
) -> Option<SkeletonCompletion> {
    let sc = unsafe { &mut *core::ptr::addr_of_mut!(SKEL_COUNT) };
    let mut tex_count = sc.tex;
    let mut flat_count = sc.flat;
    let tex_cap = MAX_SKEL_TEX_PRIMS.min(MAX_TEX_PRIMS - unsafe { PRIM_COUNT.tex });
    // The skeleton appends into the SHARED frame OT (its own primitive arrays, but
    // the same OT + depth scale as the map) so Link occludes / is occluded by the
    // terrain and other entities. No clear/submit -- see [`begin`]/[`flush`].
    let limbs = skm.limbs();
    let materials = skm.render_materials();
    // SAFETY: [`skeleton_setup`] filled them; nothing writes them during the draw.
    let xf = unsafe { &*core::ptr::addr_of!(MV_SCRATCH.skeleton.xf) };
    // Each run only swaps the light matrix.
    let lit_skel = unsafe { SKEL_LIT };
    let load_mat = |m: usize| {
        // SAFETY: the entry check bounds pose limbs by MAX_LIMBS; every run
        // matrix is its limb index or a flex tag clamped below nlimbs.
        let transform = unsafe { xf.get_unchecked(m) };
        scene::load_rotation(&transform.r);
        scene::load_translation(Vec3I32::new(transform.t[0], transform.t[1], transform.t[2]));
        if lit_skel {
            scene::load_light_matrix(unsafe { (&*core::ptr::addr_of!(MV_SCRATCH.skeleton.llm)).get_unchecked(m) });
        }
    };
    let tint = unsafe { SKEL_TINT };
    let mut mat = MAT_NONE;
    // SAFETY: single-threaded render; the scratch is private to this function.
    // SAFETY: each limb projects all of its vertices before reading them.
    // sk_flush cannot run until this kernel returns.
    let sv_ram = unsafe { &mut *core::ptr::addr_of_mut!(MV_SCRATCH.skeleton.vertices) };
    let nlimbs = pose.num_limbs as usize;
    let mut block = 0usize;
    // Tris wait here (slot, depth sum) until the whole skeleton is built, then
    // go into the OT nearest first (see `sk_flush`).
    let mut sk_n = 0usize;
    let neutral = tint == (128, 128, 128);
    let no_cull = unsafe { SKEL_NO_CULL };
    let run_slot = sk_run_slot(skm.limbs().as_ptr() as usize);
    for i in 0..nlimbs {
        let limb = &limbs[i];
        let mesh = skm.limb_mesh_at(i, block);
        block = mesh.next;
        // Average the wet limb with the already drawn water. The Link palettes carry STP.
        let water_flags = if pose.pos[i][1] < unsafe { SWIMMER_PLANE } { TRI_MODE_XLU } else { 0 };
        if unsafe { SKEL_HIDDEN_LIMBS } & (1u32 << i) != 0 { continue; }
        let nv = limb.num_verts as usize; let mut origin_sum = if unsafe { SKEL_DEPTH_KEY } == SKEL_KEY_LIMB_CENTRE { 0 } else if unsafe { SKEL_DEPTH_KEY } == SKEL_KEY_AVERAGE { 0 } else { 3 * unsafe { xf.get_unchecked(if unsafe { SKEL_DEPTH_KEY } == SKEL_KEY_FLAT { 0 } else { i }) }.t[2].clamp(1, 0xFFFF) as u32 };
        if nv == 0 || limb.num_tris == 0 || nv > MAX_CHUNK_VERTS {
            continue;
        }
        // Small limbs keep their projected vertices in the scratchpad (one-cycle
        // loads for the tri loop's repeated reads); bigger ones use RAM.
        let sv: &mut [SkVert] = if nv <= SV_SP_N {
            unsafe { core::slice::from_raw_parts_mut(psx_rt::scratchpad::BASE as *mut SkVert, nv) }
        } else {
            &mut sv_ram[..]
        };
        // Pack depth samples directly after the live XY/colour words if
        // both arrays fit below the stack. Each slice covers only nv entries.
        let vertex_bytes = nv * core::mem::size_of::<SkVert>();
        // A limb whose vertices do not fit keeps at least its depths there.
        let sz_at = if vertex_bytes > SKEL_STACK_LO { 0 } else { vertex_bytes };
        let szp = if sz_at + nv * 2 <= SKEL_STACK_LO {
            (psx_rt::scratchpad::BASE + sz_at) as *mut u16
        } else {
            // SAFETY: the limb owns projection scratch. This field is
            // disjoint from sv_ram and the blade UV output.
            unsafe { core::ptr::addr_of_mut!(MV_SCRATCH.skeleton.sz) as *mut u16 }
        };
        let (pos, col, uv, tris) = (mesh.pos, mesh.col, mesh.uv, mesh.tris);
        if pos.len() < nv || col.len() < nv || uv.len() < nv {
            continue;
        }
        // Per-vertex flex matrix. Verts arrive in contiguous matrix-groups:
        // each run loads the GTE once (~2x per limb) and projects three at a
        // time (RTPT).
        let mut project_run = |m: usize, from: usize, to: usize| {
            // Copies in registers: the captured ones are reloaded after every vertex store.
            let (tint, neutral, szp) = (tint, neutral, szp);
            let mut k = from;
            // SAFETY: `pos`, `col` and `uv` hold at least `nv` entries (checked
            // above), `to <= nv <= MAX_CHUNK_VERTS`, and the colour words are
            // 4-aligned (the SKM arrays are).
            unsafe {
                let colw = col.as_ptr() as *const u32;
                let nxy = mesh.nxy.as_ptr() as *const u32;
                let lit = lit_skel;
                let overlap = lit && OVERLAP;
                if overlap {
                    secondary_light(&pose.rot[m], nxy.add(from), pos.as_ptr().add(from), sv.as_mut_ptr().add(from), to - from);
                }
                load_mat(m);
                // Each vertex as its two words (x|y, z|normal z), the first GTE registers' values as they are.
                let pw = pos.as_ptr() as *const u32;
                let at = |k: usize| (*pw.add(2 * k), *pw.add(2 * k + 1));

                while k + 3 <= to {
                    let p;
                    let xy;
                    let colors;
                    if lit {
                        let (a, b, c) = (at(k), at(k + 1), at(k + 2));
                        let flight = scene::start_project_triple(sk_position(a), sk_position(b), sk_position(c));
                        // RTPT owns COP2 while the CPU reads the normals.
                        let n = [*nxy.add(k), a.1 >> 16, *nxy.add(k + 1), b.1 >> 16, *nxy.add(k + 2), c.1 >> 16];
                        #[cfg(target_arch = "mips")]
                        core::arch::asm!("# {0} {1} {2} {3} {4} {5}",
                            in(reg) n[0], in(reg) n[1], in(reg) n[2], in(reg) n[3], in(reg) n[4], in(reg) n[5],
                            options(nostack, preserves_flags));
                        p = flight.read();
                        start_light(n);
                        *szp.add(k) = p[0].sz;
                        *szp.add(k + 1) = p[1].sz;
                        *szp.add(k + 2) = p[2].sz;
                        // Validate projected coordinates while NCT owns COP2.
                        xy = [sk_checked_xy(&p[0]), sk_checked_xy(&p[1]), sk_checked_xy(&p[2])];
                        #[cfg(target_arch = "mips")]
                        core::arch::asm!("# {0} {1} {2}", in(reg) xy[0], in(reg) xy[1], in(reg) xy[2],
                            options(nostack, preserves_flags));
                        let mut light = finish_light();
                        if overlap {
                            for j in 0..3 {
                                light[j] = room_color::add_lights(light[j], sv.get_unchecked(k+j).col);
                            }
                        }
                        let pick = |j: usize, z: u32| if z != SK_UNLIT { light[j] } else { *colw.add(k + j) };
                        colors = [pick(0, n[1]), pick(1, n[3]), pick(2, n[5])];
                    } else {
                        p = scene::project_triangle_scheduled(sk_position(at(k)), sk_position(at(k + 1)), sk_position(at(k + 2)));
                        *szp.add(k) = p[0].sz;
                        *szp.add(k + 1) = p[1].sz;
                        *szp.add(k + 2) = p[2].sz;
                        xy = [sk_checked_xy(&p[0]), sk_checked_xy(&p[1]), sk_checked_xy(&p[2])];
                        colors = [*colw.add(k), *colw.add(k + 1), *colw.add(k + 2)];
                    }
                    // Share the projection checks and tint math across both lighting modes.
                    *sv.get_unchecked_mut(k) = sk_tinted(xy[0], colors[0], tint, neutral);
                    *sv.get_unchecked_mut(k + 1) = sk_tinted(xy[1], colors[1], tint, neutral);
                    *sv.get_unchecked_mut(k + 2) = sk_tinted(xy[2], colors[2], tint, neutral);
                    k += 3;
                }
                while k < to {
                    let v = at(k);
                    let p = scene::project_vertex_scheduled(sk_position(v));
                    *szp.add(k) = p.sz;
                    if lit {
                        let z = v.1 >> 16;
                        let mut c = light_one(*nxy.add(k), z);
                        if overlap { c = room_color::add_lights(c, sv.get_unchecked(k).col); }
                        *sv.get_unchecked_mut(k) = sk_vert(&p, if z != SK_UNLIT { c } else { *colw.add(k) }, tint, neutral);
                    } else {
                        *sv.get_unchecked_mut(k) = sk_vert(&p, *colw.add(k), tint, neutral);
                    }
                    k += 1;
                }
            }
        };
        // The runs of one limb mesh never change: find them once per
        // skeleton (the per-vertex byte scan was a tenth of the draw).
        let tags = mesh.mtx;
        let n = sk_runs(run_slot, i, tags, nv, nlimbs);
        if n != SK_RUNS_SCAN {
            let mut start = 0;
            for r in 0..n {
                let (m, end) = sk_cached_run(run_slot, i, r);
                project_run(m, start, end);
                start = end;
            }
        } else {
            let tag = |k: usize| (tags[k] as usize).min(nlimbs - 1);
            let mut k = 0;
            while k < nv {
                let m = tag(k);
                let mut e = k + 1;
                while e < nv && tag(e) == m {
                    e += 1;
                }
                project_run(m, k, e);
                k = e;
            }
        }

        if let Some(run) = red_run {
            if i == usize::from(run.limb) {
                for v in &mut sv[..nv.min(usize::from(run.vertices))] {
                    v.col = ((v.col & 255) * u32::from(run.red)) / 255;
                }
            }
        }
        if !sk_tris_ok(run_slot, i, tris, nv) {
            continue;
        }
        if unsafe { SKEL_DEPTH_KEY } == SKEL_KEY_LIMB_CENTRE {
            // The mean depth of the limb's own vertices, three times (the sum `sk_sz_sum` gives a triangle).
            // SAFETY: the projection above wrote `nv` entries.
            let sz = unsafe { core::slice::from_raw_parts(szp, nv) };
            origin_sum = (3 * sz.iter().map(|&z| u32::from(z)).sum::<u32>() / nv as u32).max(1);
        }
        for tri in tris {
            // One word load for the four bytes (v0, v1, v2, tex_id; little endian).
            let tw = unsafe { *(tri as *const crate::skeleton::Tri as *const u32) };
            let (ia, ib, ic) = ((tw & 0xFF) as usize, ((tw >> 8) & 0xFF) as usize, ((tw >> 16) & 0xFF) as usize);
            let tri_tex = (tw >> 24) as u8;
            // SAFETY: `sk_tris_ok` checked every index against `nv` (<= the 256
            // vertex scratch) and `pos`/`col`/`uv` hold `nv` entries.
            let (pa, pb, pc) = unsafe { (sv.get_unchecked(ia), sv.get_unchecked(ib), sv.get_unchecked(ic)) };
            // Behind the eye, or a limb straddling the near plane projecting to
            // the GTE's +-1024 clamp (Link "floated" as a smear while Epona,
            // near-clipped per tri, did not). The room mesh clips such tris; the
            // rider just drops them, the N64 shows nothing of a rider that close
            // to the camera either. See `SkVert::xy`.
            let (xa, xb, xc) = (pa.xy, pb.xy, pc.xy);
            let reject = if tri_tex & SKM_TRI_DOUBLE_SIDED == 0 && !no_cull {
                sk_back_or_invalid(xa, xb, xc)
            } else {
                sk_any_bad(xa, xb, xc)
            };
            if reject { continue; }
            let material_id = tri_tex & !SKM_TRI_DOUBLE_SIDED;
            // SAFETY: Skm::new validated every v4 face index against this table.
            let material = materials.map_or(material_id as u32, |m| unsafe {
                *m.get_unchecked(material_id as usize)
            });
            let tex_id = material as u8;
            // Same depth scale as the map (OT_LEN/OT_SHIFT) so the skeleton sorts
            // correctly against the terrain in the shared OT.
            let sumz = (if origin_sum != 0 { origin_sum } else { unsafe { sk_sz_sum(szp, ia, ib, ic) } }) >> fold_shift;
            if material >> 24 == 1 {
                if flat_count >= MAX_SKEL_FLAT_PRIMS {
                    break;
                }
                // SAFETY: Skm::new validated aligned colors/normals and every
                // face/flex index; sk_tris_ok checked this projected cache.
                unsafe {
                    SKEL_PRIMS_FLAT[flat_count] = sk_shaded_flat(
                        sv,
                        &mesh,
                        tw,
                        material,
                    );
                }
                sk_defer(&mut sk_n, flat_count as u16 | SK_FLAT, sumz);
                flat_count += 1;
                continue;
            }
            if let Some(m) = mat.skeleton(slots, tex_id, water_flags) {
                if tex_count >= tex_cap {
                    break;
                }
                // No slot origin added: the texture window positions the tile
                // (see `emit_packet`).
                // `u | v << 8` with one halfword load (Uv is two bytes, 2-aligned).
                let uvp = if material >> 24 == 2 {
                    unsafe { core::ptr::addr_of!(MV_SCRATCH.skeleton.blade_uvs) as *const u16 }
                } else {
                    uv.as_ptr() as *const u16
                };
                // SAFETY: sk_tris_ok checked every index against `nv`, within both tables.
                let uvw = |k: usize| unsafe { *uvp.add(k) } as u32;
                let prim = TriTexturedGouraud {
                    tag: 0,
                    tex_window: m.words[0],
                    color0_cmd: m.words[1] | pa.col,
                    v0: xa,
                    uv0_clut: uvw(ia) | m.words[2],
                    color1: pb.col,
                    v1: xb,
                    uv1_tpage: uvw(ib) | m.words[3],
                    color2: pc.col,
                    v2: xc,
                    uv2: uvw(ic),
                };
                // Skeletons take the high end of the shared pool. Save the same index
                // we just checked, so the sorted walk has one path for all textured tris.
                let index = MAX_TEX_PRIMS - 1 - tex_count;
                unsafe { PRIMS_TEX[index] = prim; }
                sk_defer(&mut sk_n, index as u16, sumz);
                tex_count += 1;
            } else {
                if flat_count >= MAX_SKEL_FLAT_PRIMS {
                    break;
                }
                let (ca, cb, cc) = unsafe { (*col.get_unchecked(ia), *col.get_unchecked(ib), *col.get_unchecked(ic)) };
                let prim = TriGouraud::new(
                    [sk_xy(xa), sk_xy(xb), sk_xy(xc)],
                    [
                        skel_tint((ca.r, ca.g, ca.b)),
                        skel_tint((cb.r, cb.g, cb.b)),
                        skel_tint((cc.r, cc.g, cc.b)),
                    ],
                );
                unsafe {
                    SKEL_PRIMS_FLAT[flat_count] = prim;
                }
                sk_defer(&mut sk_n, flat_count as u16 | SK_FLAT, sumz);
                flat_count += 1;
            }
        }
    }
    Some(SkeletonCompletion { deferred: sk_n, tex: tex_count, flat: flat_count })
}

/// [`skeleton_setup`]'s answer for an actor outside the view.
const SKELETON_UNSEEN: u32 = u32::MAX;

/// Test the posed skeleton's bounds, then fill `MV_SCRATCH.skeleton`'s view transforms and, for a lit draw, its light
/// matrices, and load the rig's colours. Returns the draw's fold shift ([`skel_fold_shift`]), or [`SKELETON_UNSEEN`].
#[inline(never)]
fn skeleton_setup(skm: &Skm, pose: &Pose, cam_r: &Mat3I16, cam_t: [i32; 3], origin: [i32; 3]) -> u32 {
    stage_begin(stage::PLAYER_DRAW);
    // Load limb-matrix `m`'s GTE transform: rotation = (camera_view *
    // world_rot)/SKEL_SCALE, translation = camera applied to the scaled world
    // position. A flex vertex is projected under its OWN matrix-limb (the SKM v2
    // `mtx` tag), not its display list's limb, so the limb mesh stretches to meet
    // its neighbour across the joint (OoT flex skeleton, z_skelanime.c:402).
    // Precision: the model->world scale (1/100) used to be folded into the 4.12
    // matrix by plain truncating division, leaving cells of at most +-41 (a
    // 2.4% step) so limb vertices landed up to ~0.4 world units off and shifted
    // as the pose/camera changed. The cells are now rounded and carry
    // `SKEL_VSHIFT` extra bits, with the vertices pre-shifted to compensate, and
    // the limb translation is rounded from the full-precision product instead
    // of truncating the position to whole world units first.
    let actor_t = [
        mdot(&cam_r.m[0], &origin) + cam_t[0],
        mdot(&cam_r.m[1], &origin) + cam_t[1],
        mdot(&cam_r.m[2], &origin) + cam_t[2],
    ];
    // Whole-actor bounding sphere: the farthest limb origin of this pose plus
    // the mesh's largest vertex reach (both as L1 norms, so conservative), in
    // world units. An off-screen rider (the title's opening shots) then costs
    // nothing instead of ~700 projected + rejected tris.
    let reach;
    {
        let base_radius = skel_bound_radius(pose, skm.reach(), unsafe { SKEL_SCALE });
        let (numerator,denominator)=unsafe { SKEL_SCALE_RATIO };
        let r=(base_radius*numerator+denominator-1)/denominator;
        reach = r;
        let mut st = Stats::default();
        if out_of_view(Vec3I32::new(actor_t[0], actor_t[1], actor_t[2]), r) {
            stage_end(stage::PLAYER_DRAW);
            return SKELETON_UNSEEN;
        }
    }
    // The GTE divide saturates when H/SZ exceeds 2, so a model nearer than H/2 projects as if it stood
    // at H/2: smaller and pulled to the screen centre. Cutscene close-ups put a skeleton well inside
    // that (the nightmare's Link is 30 to 45 units from the camera at H 528). Such a skeleton is drawn
    // in a view space `fold` times finer (all three rows and the translation): the same pixels under
    // the same H, the clamp `fold` times nearer, and the view position carried to 1/fold unit (whole
    // units moved a face 30 units away by up to 15 pixels a unit). Only the skeletons that can reach
    // inside H/2 pay it (Link does while he walks), so every other draw stays bit identical.
    let fold_shift = skel_fold_shift(actor_t[2], reach);
    // Every limb's view transform, computed once (a flex limb's matrix is loaded
    // for several runs of vertices, ~28 loads for 15 to 21 limbs, and each load
    // used to redo the matrix product and the twelve scale divisions).
    // Scene-rig lighting: per-limb light matrices and the rig's colour matrix and ambient, loaded once.
    let lit = unsafe { SKEL_LIT };
    let limbs = skm.limbs();
    // SAFETY: single-threaded; the draw reads both arrays only after this returns.
    let xf = unsafe { &mut *core::ptr::addr_of_mut!(MV_SCRATCH.skeleton.xf) };
    let llm = unsafe { &mut *core::ptr::addr_of_mut!(MV_SCRATCH.skeleton.llm) };
    let skel_scale = unsafe { SKEL_SCALE };
    let hidden = unsafe { SKEL_HIDDEN_LIMBS };
    let flex = skm.is_flex();
    let (numerator, denominator) = unsafe { SKEL_SCALE_RATIO };
    let folded = fold_shift != 0 || numerator != denominator;
    // The gameplay camera holds Link just inside the first fold, so that one is quick too.
    let plain = skel_scale == SKEL_SCALE_DEFAULT && numerator == denominator && fold_shift <= SKEL_FOLD_SHIFT;
    let view_t = if fold_shift != 0 { skel_fine_view(cam_r, cam_t, origin, fold_shift) } else { actor_t };
    for m in 0..(pose.num_limbs as usize).min(xf.len()) {
        // Only a flex mesh reads the matrix of a limb that draws nothing itself. The Deku Baba draws one pose in
        // parts of one or two limbs each, and two of three Skulltula limbs are bare joints.
        if !flex && (hidden >> m & 1 != 0 || limbs[m].num_tris == 0) {
            continue;
        }
        // The default scale is a compile-time divisor in its arm, so the
        // twelve divisions per limb become multiplies.
        xf[m] = if plain {
            limb_xf(scene::compose_rotation_scheduled(cam_r, &pose.rot[m]), cam_r, pose, m, &view_t, SKEL_SCALE_DEFAULT, fold_shift)
        } else {
            limb_xf_ratio(cam_r, pose, m, &view_t, skel_scale, numerator << fold_shift, denominator)
        };
        if lit {
            llm[m] = limb_lights(unsafe { &*core::ptr::addr_of!(GTE_LLM) }, &pose.rot[m]);
        }
    }
    if lit {
        scene::load_light_color_matrix(unsafe { &*core::ptr::addr_of!(GTE_LCM) });
        scene::load_background_color(unsafe { GTE_BK });
    }
    fold_shift
}

/// Smallest fold (as a shift) for a skeleton that can reach inside `H/2`.
const SKEL_FOLD_SHIFT: u32 = 2;
/// Largest fold (as a shift): 32.
const SKEL_FOLD_SHIFT_MAX: u32 = 5;

/// 0 for a skeleton whose origin is past `H/2`. Inside the clamp, the power of two that puts its NEAREST point (the origin minus the whole-actor
/// bounding radius) past `H/2` once folded, at least 4 and at most 32: a cutscene close-up of a big model (Zelda's dress in the
/// nightmare) reaches far nearer than its origin, and the vertices still inside the clamp projected as spikes across the screen.
/// A power of two so the depth keys go back to view units with a shift; smaller when the limb matrix cells would overflow.
#[inline(always)]
fn skel_fold_shift(origin_depth: i32, reach: i32) -> u32 {
    let h = unsafe { SOFT_PROJ_H };
    if h < 8 || origin_depth >= h / 2 {
        return 0;
    }
    let nearest = (origin_depth - reach).max(1);
    let need = (h + 2 * nearest - 1) / (2 * nearest);
    let mut shift = SKEL_FOLD_SHIFT;
    while shift < SKEL_FOLD_SHIFT_MAX && (1 << shift) < need {
        shift += 1;
    }
    // A limb matrix cell is (camera * rotation) << SKEL_VSHIFT * numerator / (scale * denominator): keep it inside i16.
    let (numerator, denominator) = unsafe { SKEL_SCALE_RATIO };
    let limit = 2 * unsafe { SKEL_SCALE } * denominator;
    while shift > 0 && numerator << shift > limit {
        shift -= 1;
    }
    shift
}

/// The camera translation in Q4 world units (`-R * eye` before rounding to whole units) of the view the caller passes to the
/// skeleton draws, when it keeps one: a folded skeleton then places itself to 1/16 unit instead of the whole unit `cam_t` holds.
static mut SKEL_VIEW_T_Q4: Option<[i32; 3]> = None;

/// Set (or clear with `None`) the Q4 translation of the view the next skeleton draws pass as `cam_t` (see [`view_translation_q4`]).
pub fn set_skel_view_q4(t: Option<[i32; 3]>) {
    unsafe { SKEL_VIEW_T_Q4 = t };
}

/// `-R * eye` in Q4 world units for a Q4 eye, rounded: the translation `look_at` rounds down to whole units.
pub fn view_translation_q4(r: &Mat3I16, eye_q4: [i32; 3]) -> [i32; 3] {
    let whole = eye_q4.map(|v| v >> 4);
    let frac = eye_q4.map(|v| v & 15);
    core::array::from_fn(|k| {
        // (R . whole) is Q12 world (Q4 << 8); (R . frac) is Q12 of Q4.
        -(shr_round(mdot_raw(&r.m[k], &whole), 8) + shr_round(mdot_raw(&r.m[k], &frac), 12))
    })
}

/// `x / 2^n` rounded to nearest (n >= 1).
#[inline(always)]
fn shr_round(x: i32, n: u32) -> i32 {
    (x + (1 << (n - 1))) >> n
}

/// The skeleton origin in a view space `1 << shift` times finer: the camera's own Q4 translation when the caller set it
/// ([`set_skel_view_q4`]), else its whole-unit `cam_t`.
#[inline(never)]
fn skel_fine_view(cam_r: &Mat3I16, cam_t: [i32; 3], origin: [i32; 3], shift: u32) -> [i32; 3] {
    let fine_cam = unsafe { SKEL_VIEW_T_Q4 };
    core::array::from_fn(|k| {
        let camera = match fine_cam {
            Some(q4) if shift >= 4 => q4[k] << (shift - 4),
            Some(q4) => shr_round(q4[k], 4 - shift),
            None => cam_t[k] << shift,
        };
        shr_round(mdot_raw(&cam_r.m[k], &origin), 12 - shift) + camera
    })
}

/// Keep the rare explicit flat packet's colors out of the main skeleton loop's
/// live set. It uses the same projected cache, primitive array and OT policy.
#[inline(never)]
#[optimize(size)]
unsafe fn sk_shaded_flat(
    sv: &[SkVert],
    mesh: &crate::skeleton::LimbMesh<'_>,
    tri: u32,
    material: u32,
) -> TriGouraud {
    let ia = (tri & 255) as usize;
    let ib = ((tri >> 8) & 255) as usize;
    let ic = ((tri >> 16) & 255) as usize;
    // SAFETY: the constructor and sk_tris_ok validated all three indices.
    let (pa, pb, pc) = unsafe { (sv.get_unchecked(ia), sv.get_unchecked(ib), sv.get_unchecked(ic)) };
    let tint = unsafe { SKEL_TINT };
    let color = |k| {
        crate::skm_material::flat_color(
            unsafe { sk_flat_shade(mesh, k) }, material, tint,
        )
    };
    TriGouraud::new(
        [sk_xy(pa.xy), sk_xy(pb.xy), sk_xy(pc.xy)],
        [color(ia), color(ib), color(ic)],
    )
}

/// Full SHADE for an explicit flat face. Textured vertices retain their exact
/// original pre-halved cache. NCT uses the same rig, lm=1 and zero far-color
/// interpolation as the projection's own lighting; authored vertices use RGBA.
/// SAFETY: k and every flex tag were validated by Skm::new. The limb light array was
/// prepared for this actor when SKEL_LIT and its normals are enabled.
#[inline]
unsafe fn sk_flat_shade(
    mesh: &crate::skeleton::LimbMesh<'_>,
    k: usize,
) -> u32 {
    unsafe {
        if SKEL_LIT {
            let (z, [x, y]) = (mesh.pos.get_unchecked(k).nz, *mesh.nxy.get_unchecked(k));
            if z != crate::skeleton::UNLIT {
                let m = *mesh.mtx.get_unchecked(k) as usize;
                scene::load_light_matrix((&*core::ptr::addr_of!(MV_SCRATCH.skeleton.llm)).get_unchecked(m));
                return light_one(x as u16 as u32 | (y as u32) << 16, z as u16 as u32) & 0x00FF_FFFF;
            }
        }
        *(mesh.col.as_ptr() as *const u32).add(k) & 0x00FF_FFFF
    }
}

/// World-space bounding radius of a posed skeleton: the farthest limb origin
/// (L1) plus the mesh reach, over the model->world scale divisor.
///
/// Kept out of line on purpose: inlined into `render_skeleton`, the gameplay
/// build (where `SKEL_SCALE` is never written, so the divide folds to a
/// multiply-high by 0x51EB851F) produced a garbage radius from correct inputs
/// (see the title-perf notes); through the call ABI it computes correctly.
#[inline(never)]
fn skel_bound_radius(pose: &Pose, mesh_reach: i32, skel_scale: i32) -> i32 {
    let mut reach = 0i32;
    for m in 0..pose.num_limbs as usize {
        let p = &pose.pos[m];
        reach = reach.max(p[0].abs() + p[1].abs() + p[2].abs());
    }
    (reach + mesh_reach) / skel_scale.max(1) + 1
}

/// A projected skeleton vertex: GTE screen position and the packed tinted,
/// pre-halved vertex colour for the textured modulate, two words (its depth is
/// kept apart in the limb SZ array). Eight bytes, so limbs of up to [`SV_SP_N`]
/// vertices keep them in the scratchpad: the R3000A has no data cache, a main
/// RAM load stalls about five cycles and a scratchpad load takes one.
#[derive(Clone, Copy)]
#[repr(C)]
struct SkVert {
    /// Screen position as the GPU vertex word, `sx | sy << 16` ([`pack_vertex`]),
    /// with a flipped sign bit for an unusable projection behind the eye (SZ
    /// saturated to 0) or on the GTE's +-1023 screen clamp (a limb straddling
    /// the near plane). Any tri using such a vertex is dropped ([`sk_any_bad`]);
    /// testing it once per vertex rather than per tri corner is most of the saving.
    xy: u32,
    col: u32,
}

const EMPTY_SK: SkVert = SkVert {
    xy: SK_BAD_XY,
    col: 0,
};
use room_projection::{any_bad as sk_any_bad, BAD_XY as SK_BAD_XY};

/// Vertices a limb may have to keep its projections in the scratchpad (8 bytes each).
const SV_SP_N: usize = SKEL_STACK_LO / core::mem::size_of::<SkVert>();
/// Where the skeleton draw's scratchpad stack starts, above the projected-vertex scratch.
/// Dual-light draws use 616 stack bytes. Leave the full 20-byte guard
/// intact and keep up to 48 projected vertices below this boundary: most of
/// Link's limbs have 31 to 50.
const SKEL_STACK_LO: usize = 384;
const _: () = assert!(SV_SP_N * core::mem::size_of::<SkVert>() <= SKEL_STACK_LO, "projected-vertex scratch must stay below the scratchpad stack region");
// Room projection and skeleton projection are synchronous. A treasure
// light reads its depths immediately after render_chunk. Once either draw
// returns, only packet indices and sorting keys remain. sk_flush, HUD strip
// upload and CD sector reads all run outside those vertex borrows.
// Every arm consists entirely of initialized integer bytes. These size and
// alignment checks exclude padding and keep the paired UV load aligned.
#[repr(C)]
#[derive(Clone, Copy)]
struct LimbScratch {
    vertices: [SkVert; MAX_CHUNK_VERTS],
    sz: [u16; MAX_CHUNK_VERTS],
    blade_uvs: [crate::skeleton::Uv; MAX_CHUNK_VERTS],
    xf: [LimbXf; crate::skeleton::MAX_LIMBS],
    /// Rotate scene lighting into model space for each limb.
    llm: [Mat3I16; crate::skeleton::MAX_LIMBS],
}

union DrawScratch {
    room: RoomScratch,
    skeleton: LimbScratch,
    next: [u16; SK_MAX],
    hud_strip: [u8; 2048],
    pause_sector: [u32; crate::loader::SECTOR_WORDS],
}
const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    assert!(size_of::<MVert>() == 48);
    assert!(size_of::<Mat3I16>() == 18);
    assert!(size_of::<LimbXf>() == 32);
    assert!(size_of::<LimbScratch>() == 12 * MAX_CHUNK_VERTS + 50 * crate::skeleton::MAX_LIMBS);
    assert!(offset_of!(LimbScratch, blade_uvs) % 2 == 0);
    assert!(align_of::<DrawScratch>() >= 4);
    // The sector and strip views are lent out as whole buffers: keep the union a word multiple of every view.
    assert!(size_of::<DrawScratch>() % 4 == 0 && size_of::<DrawScratch>() >= size_of::<LimbScratch>());
};

/// # Safety
/// No projection, sorting or HUD strip upload during this synchronous read.
pub(crate) unsafe fn pause_sector() -> &'static mut [u32; crate::loader::SECTOR_WORDS] {
    unsafe { &mut *core::ptr::addr_of_mut!(MV_SCRATCH.pause_sector) }
}

/// Decode one HUD image strip after the scene has been submitted.
///
/// # Safety
/// Called only on the main thread outside projection, sorting and pause reads.
pub(crate) unsafe fn hud_strip() -> &'static mut [u8; 2048] {
    // SAFETY: the caller owns the scratch until the synchronous upload ends.
    // The other views are integer arrays and accept every bit pattern.
    unsafe { &mut *core::ptr::addr_of_mut!(MV_SCRATCH.hud_strip) }
}
/// Both passes rotate light directions into the same limb space.
#[inline(never)]
fn limb_lights(rig: &Mat3I16, rot: &Mat3I16) -> Mat3I16 {
    scene::compose_rotation_scheduled(rig, rot)
}

/// Use the projected-vertex scratch before projection replaces its words.
/// The caller validated both arrays for n entries and loads the ordinary
/// transform and light matrix again immediately after this prepass.
#[inline(never)]
#[optimize(size)]
unsafe fn secondary_light(rot: &Mat3I16, mut nxy: *const u32, mut pos: *const crate::skeleton::Pos, mut out: *mut SkVert, mut n: usize) {
    let local = limb_lights(&*core::ptr::addr_of!(EXTRA_LLM), rot);
    scene::load_light_matrix(&local);
    scene::load_light_color_matrix(&*core::ptr::addr_of!(EXTRA_LCM));
    scene::load_background_color(Vec3I32::new(0, 0, 0));
    while n != 0 {
        (*out).col = light_one(*nxy, (*pos).nz as u16 as u32);
        n -= 1;
        out = out.add(1);
        nxy = nxy.add(1);
        pos = pos.add(1);
    }
    load_gte_lights();
}

/// Light just V0, a normal as its two words (x | y, z). NCS writes its result to RGB2, identical to RGB0 after
/// NCT on V0 and two empty normals. Both use sf=1 and lm=1 so light
/// facing away cannot subtract from ambient. No caller needs old FIFO slots.
#[inline(always)]
fn light_one(xy: u32, z: u32) -> u32 {
    #[cfg(target_arch = "mips")]
    unsafe {
        core::arch::asm!(
            ".word {xy}", ".word {z}", ".word 0", ".word 0", ".word 0x4A08041E",
            xy = const psx_gte::encoding::mtc2(2, 0),
            z = const psx_gte::encoding::mtc2(3, 1),
            in("$2") xy, in("$3") z,
            options(nostack, preserves_flags)
        );
    }
    #[cfg(not(target_arch = "mips"))]
    {
        psx_gte::write_data!(0, xy);
        psx_gte::write_data!(1, z);
        psx_gte::host::execute(0x4A08041E);
    }
    psx_gte::read_data!(22)
}

/// A Q12 component of an s8 normal byte (127 -> 4095).
#[inline(always)]
fn nrm_q12(word: u32, shift: u32) -> u32 {
    let v = ((word >> shift) & 0xFF) as u8 as i8 as i32;
    (((v << 5) + (v >> 2)) as u32) & 0xFFFF
}

/// Light three model-space normals (`[nx, ny, nz, lit]` bytes in a word each)
/// with NCT: `shade = ambient + sum(light * max(0, N . L))` from the loaded rig
/// and the per-limb light matrix, returned as the colour words (R | G << 8 |
/// B << 16). lm = 1 (op 0x4A080420) clamps the per-light dot at 0 like OoT's
/// `max(0, N.L)`, as [`relight`] does for the room.
///
/// SAFETY: the caller loaded LLM, LCM and BK for this limb's run.
#[inline(always)]
unsafe fn light_three(n0: u32, n1: u32, n2: u32) -> [u32; 3] {
    start_light(packed_normals(n0, n1, n2));
    finish_light()
}

#[inline(always)]
fn packed_normals(n0: u32, n1: u32, n2: u32) -> [u32; 6] {
    let xy = |v| nrm_q12(v, 0) | (nrm_q12(v, 8) << 16);
    [xy(n0), nrm_q12(n0, 16), xy(n1), nrm_q12(n1, 16), xy(n2), nrm_q12(n2, 16)]
}

#[inline(always)]
unsafe fn start_light(n: [u32; 6]) {
    #[cfg(target_arch = "mips")]
    // The six packed words live across the RTPT read, which uses $8..$13.
    // Load V0..V2 straight from $2..$7, then leave the two commit slots.
    core::arch::asm!(
        ".word {xy0}", ".word {z0}", ".word {xy1}", ".word {z1}", ".word {xy2}", ".word {z2}",
        ".word 0", ".word 0", ".word 0x4A080420",
        xy0 = const psx_gte::encoding::mtc2(2, 0), z0 = const psx_gte::encoding::mtc2(3, 1),
        xy1 = const psx_gte::encoding::mtc2(4, 2), z1 = const psx_gte::encoding::mtc2(5, 3),
        xy2 = const psx_gte::encoding::mtc2(6, 4), z2 = const psx_gte::encoding::mtc2(7, 5),
        in("$2") n[0], in("$3") n[1], in("$4") n[2],
        in("$5") n[3], in("$6") n[4], in("$7") n[5],
        options(nostack, preserves_flags)
    );
    #[cfg(not(target_arch = "mips"))]
    {
        psx_gte::write_data!(0, n[0]);
        psx_gte::write_data!(1, n[1]);
        psx_gte::write_data!(2, n[2]);
        psx_gte::write_data!(3, n[3]);
        psx_gte::write_data!(4, n[4]);
        psx_gte::write_data!(5, n[5]);
        psx_gte::host::execute(0x4A080420);
    }
}

#[inline(always)]
unsafe fn finish_light() -> [u32; 3] {
    #[cfg(target_arch = "mips")]
    {
        let (a, b, c);
        // RGB0 and RGB1 complete during the following independent transfers.
        // RGB2 still needs one explicit load delay before returning to Rust.
        core::arch::asm!(
            ".word {a}", ".word {b}", ".word {c}", ".word 0",
            a = const psx_gte::encoding::mfc2(8, 20),
            b = const psx_gte::encoding::mfc2(9, 21),
            c = const psx_gte::encoding::mfc2(10, 22),
            lateout("$8") a, lateout("$9") b, lateout("$10") c,
            options(nostack, preserves_flags)
        );
        [a, b, c]
    }
    #[cfg(not(target_arch = "mips"))]
    [psx_gte::read_data!(20), psx_gte::read_data!(21), psx_gte::read_data!(22)]
}

/// Project result + the vertex colour word (`R | G << 8 | B << 16 | A << 24`)
/// to a [`SkVert`]: colour = `(c >> 1) * tint / 128` per channel, which for the
/// neutral tint is just `(word >> 1) & 0x7F7F7F`.
#[inline(always)]
fn sk_vert(p: &Projected, cw: u32, tint: (u8, u8, u8), neutral: bool) -> SkVert {
    sk_tinted(sk_checked_xy(p), cw, tint, neutral)
}

#[inline(always)]
fn sk_checked_xy(p: &Projected) -> u32 {
    room_projection::checked_xy(pack_vertex(p.sx, p.sy), p.sz)
}

#[inline(always)]
fn sk_tinted(xy: u32, cw: u32, tint: (u8, u8, u8), neutral: bool) -> SkVert {
    let col = if neutral {
        room_color::half_word(cw)
    } else {
        let m = |v: u32, t: u8| (((v & 0xFF) >> 1) * t as u32) >> 7;
        m(cw, tint.0) | (m(cw >> 8, tint.1) << 8) | (m(cw >> 16, tint.2) << 16)
    };
    SkVert { xy, col }
}

/// The summed depths of three projected vertices (the limb SZ array).
#[inline(always)]
unsafe fn sk_sz_sum(z: *const u16, a: usize, b: usize, c: usize) -> u32 {
    // SAFETY: the callers' indices passed sk_tris_ok (below `nv` <= MAX_CHUNK_VERTS).
    unsafe {

        *z.add(a) as u32 + *z.add(b) as u32 + *z.add(c) as u32
    }
}

/// The limb projection has finished with SXY. Preserve all three packed
/// screen words for the packet and fill NCLIP’s hazard slots with the
/// invalid-vertex test. Ignore MAC0 if any input carries BAD_XY.
#[inline(always)]
fn sk_back_or_invalid(a: u32, b: u32, c: u32) -> bool {
    #[cfg(not(target_arch = "mips"))]
    return sk_any_bad(a, b, c)
        || scene::screen_area_scheduled([sk_xy(a), sk_xy(b), sk_xy(c)]) >= 0;
    #[cfg(target_arch = "mips")]
    {
        let area: i32;
        let bad: u32;
        // SAFETY: all clobbers declared, no memory reads. Two MTC2
        // slots, eight MAC0 slots and the MFC2 load slot stay occupied.
        unsafe {
            core::arch::asm!(
                ".set push", ".set noreorder",
                ".word {x0}", ".word {x1}", ".word {x2}",
                "lui {bias}, 0x0400", "ori {bias}, {bias}, 0x0400",
                ".word {clip}",
                "addu {bad}, $8, {bias}", "addu {tmp}, $9, {bias}",
                "or {bad}, {bad}, {tmp}", "addu {tmp}, $10, {bias}",
                "or {bad}, {bad}, {tmp}", "lui {bias}, 0xf800",
                "ori {bias}, {bias}, 0xf800", "and {bad}, {bad}, {bias}",
                ".word {read}", "sltu {bad}, $zero, {bad}", ".set pop",
                x0 = const psx_hw::gte::mtc2(8, 12),
                x1 = const psx_hw::gte::mtc2(9, 13),
                x2 = const psx_hw::gte::mtc2(10, 14),
                clip = const psx_hw::gte::command::NCLIP,
                read = const psx_hw::gte::mfc2(11, 24),
                in("$8") a, in("$9") b, in("$10") c, out("$11") area,
                bias = out(reg) _, tmp = out(reg) _, bad = out(reg) bad,
                options(nostack, nomem),
            );
        }
        (bad != 0) | (area >= 0)
    }
}

/// A [`SkVert::xy`] word back to `(sx, sy)`.
#[inline(always)]
fn sk_xy(xy: u32) -> (i16, i16) {
    (xy as i16, (xy >> 16) as i16)
}

// The Deku B1 block push cycles through seven skeletons in one frame.
const SK_RUN_SLOTS: usize = 7;
/// Runs one limb mesh is cached with; a mesh with more is scanned each frame.
const SK_RUN_CAP: usize = 6;
const SK_RUNS_SCAN: usize = 0xFF;
const SK_RUNS_UNKNOWN: u8 = 0xFE;
static mut SK_RUN_KEY: [usize; SK_RUN_SLOTS] = [0; SK_RUN_SLOTS];
static mut SK_RUN_N: [[u8; crate::skeleton::MAX_LIMBS]; SK_RUN_SLOTS] =
    [[SK_RUNS_UNKNOWN; crate::skeleton::MAX_LIMBS]; SK_RUN_SLOTS];
/// High byte is the matrix limb. The low byte is the last vertex, inclusive.
/// Every run is nonempty, so exclusive ends 1..=256 fit without a sentinel.
const _: () = assert!(MAX_CHUNK_VERTS <= 256 && crate::skeleton::MAX_LIMBS <= 256);
static mut SK_RUN: [[[u16; SK_RUN_CAP]; crate::skeleton::MAX_LIMBS]; SK_RUN_SLOTS] =
    [[[0; SK_RUN_CAP]; crate::skeleton::MAX_LIMBS]; SK_RUN_SLOTS];
static mut SK_RUN_NEXT: usize = 0;

#[inline(always)]
fn sk_cached_run(slot: usize, i: usize, r: usize) -> (usize, usize) {
    let packed = unsafe { SK_RUN[slot][i][r] } as usize;
    (packed >> 8, (packed & 255) + 1)
}

/// Keyed by the limb table address, evicting round-robin on a miss.
fn sk_run_slot(key: usize) -> usize {
    unsafe {
        for s in 0..SK_RUN_SLOTS {
            if SK_RUN_KEY[s] == key {
                return s;
            }
        }
        let s = SK_RUN_NEXT;
        SK_RUN_NEXT = if s + 1 == SK_RUN_SLOTS { 0 } else { s + 1 };
        SK_RUN_KEY[s] = key;
        SK_RUN_N[s] = [SK_RUNS_UNKNOWN; crate::skeleton::MAX_LIMBS];
        SK_TRI_OK[s] = [0; crate::skeleton::MAX_LIMBS];
        s
    }
}

static mut SK_TRI_OK: [[u8; crate::skeleton::MAX_LIMBS]; SK_RUN_SLOTS] =
    [[0; crate::skeleton::MAX_LIMBS]; SK_RUN_SLOTS];

/// Do all of limb `i`'s tri indices lie below `nv`? Checked once per skeleton
/// (cached next to the runs), so the tri loop indexes unchecked.
fn sk_tris_ok(slot: usize, i: usize, tris: &[crate::skeleton::Tri], nv: usize) -> bool {
    unsafe {
        let c = SK_TRI_OK[slot][i];
        if c != 0 {
            return c == 1;
        }
        let ok = tris
            .iter()
            .all(|t| (t.v0 as usize) < nv && (t.v1 as usize) < nv && (t.v2 as usize) < nv);
        SK_TRI_OK[slot][i] = if ok { 1 } else { 2 };
        ok
    }
}

/// The matrix-tag runs of limb `i`'s mesh (tags clamped to the limb count):
/// returns the run count, or [`SK_RUNS_SCAN`] when there are more than the
/// cache holds.
fn sk_runs(slot: usize, i: usize, tags: &[u8], nv: usize, nlimbs: usize) -> usize {
    unsafe {
        let n = SK_RUN_N[slot][i];
        if n != SK_RUNS_UNKNOWN {
            return if n as usize > SK_RUN_CAP { SK_RUNS_SCAN } else { n as usize };
        }
        let tag = |k: usize| (tags[k] as usize).min(nlimbs - 1);
        let mut runs = 0usize;
        let mut k = 0;
        while k < nv {
            let m = tag(k);
            let mut e = k + 1;
            while e < nv && tag(e) == m {
                e += 1;
            }
            if runs < SK_RUN_CAP {
                SK_RUN[slot][i][runs] = ((m as u16) << 8) | (e - 1) as u16;
            }
            runs += 1;
            k = e;
        }
        SK_RUN_N[slot][i] = runs.min(SK_RUN_CAP + 1) as u8;
        if runs > SK_RUN_CAP {
            SK_RUNS_SCAN
        } else {
            runs
        }
    }
}

/// Extra matrix precision bits for the skeleton path: the limb matrix is
/// scaled up by `1 << SKEL_VSHIFT` and the limb vertices shifted down by it.
/// 2 bits cost 0.03 world units of model precision at the 1/100 scale.
pub const SKEL_VSHIFT: u32 = 2;

/// A [`crate::skeleton::Pos`]'s two words (`x | y << 16`, `z | nz << 16`) for the projection, which takes the position as it is stored.
#[inline(always)]
fn sk_position((xy, z): (u32, u32)) -> Vec3I16 {
    Vec3I16::new(xy as i16, (xy >> 16) as i16, z as i16)
}
/// [`crate::skeleton::UNLIT`] as the high half of a vertex's second word.
const SK_UNLIT: u32 = 0x8000;

/// 4.12 row·vector dot, `(row . v) >> 12`.
#[inline]
fn mdot(row: &[i16; 3], v: &[i32; 3]) -> i32 {
    ((row[0] as i32 * v[0]) + (row[1] as i32 * v[1]) + (row[2] as i32 * v[2])) >> 12
}

/// Unshifted row·vector dot (`row` 4.12, result still scaled by 4096).
#[inline]
fn mdot_raw(row: &[i16; 3], v: &[i32; 3]) -> i32 {
    (row[0] as i32 * v[0]) + (row[1] as i32 * v[1]) + (row[2] as i32 * v[2])
}

/// Round-to-nearest signed division (`/` truncates toward zero).
#[inline]
fn div_round(n: i32, d: i32) -> i32 {
    if n >= 0 {
        (n + d / 2) / d
    } else {
        -((-n + d / 2) / d)
    }
}

/// Slots of the far end of the ordering table the cook's water tags use (tools/oot-extract `water.rs`): the ground under
/// a flat water tri (`TRI_BELOW`, opaque with bit 7) takes the farthest `BELOW_SLOTS` slots in its own depth order, the
/// water (`TRI_WATER`, translucent with bit 7) the slot just before them, and every other tri its own slot. Water thus draws
/// after the ground beneath it and before whatever stands above it, from any camera, which a tri's depth alone cannot say.
const BELOW_SLOTS: usize = 32;
const WATER_OT: usize = OT_LEN - 2 - BELOW_SLOTS;

// A gently sloping bank tagged BELOW by the cook can also stand ABOVE
// the water. In the title's low angle that exposed surface occludes the
// distant scenery, so leave it at its projected depth. Water and decals
// still use their normal slots.
static mut EXPOSED_BANK: bool = false;

pub fn set_exposed_bank(exposed: bool) {
    // SAFETY: only the single-threaded landscape pass sets or reads this.
    unsafe { EXPOSED_BANK = exposed };
}

/// The slot `otz` becomes for a decal (mode 2 or 3: one slot nearer than a tri at its depth, so it draws after it) or a
/// tri the cook tagged with bit 7 (`sort_far`: only a room's own tris are tagged). One test sends only those tris here.
#[inline]
fn late_slot(flags: u8, otz: usize, sort_far: bool) -> usize {
    match flags & 0x83 {
        0x80 if sort_far && !unsafe { EXPOSED_BANK } => WATER_OT + 1 + (otz >> 5),
        0x81 if sort_far => WATER_OT,
        _ if flags & 2 != 0 && otz > 1 => otz - 1,
        _ => otz,
    }
}

// Projected effects (actor shadows, Navi's glow) that link into this OT.
pub mod fx;

/// Which depth a skeleton triangle sorts by: the average of its three vertices (the default, right for small
/// triangles) or the limb origin (every triangle of a limb shares one depth). A skeleton of large overlapping
/// rigid plates (Gohma's armour) opts into the second for its draw and resets it after.
pub const SKEL_KEY_AVERAGE: u8 = 0;
pub const SKEL_KEY_LIMB_ORIGIN: u8 = 1;
/// Every triangle of the skeleton shares the root limb's depth, so they stack in draw (limb) order: for a body of big rigid plates
/// that the original draws in an order its z-buffer made right (Gohma in the fight), where any per-triangle or per-limb depth
/// sort tears the plates apart.
pub const SKEL_KEY_FLAT: u8 = 2;
/// Every triangle of a limb shares the mean depth of that limb's vertices: rigid plates stay whole like with
/// [`SKEL_KEY_LIMB_ORIGIN`], and a long limb (a leg, a tail segment) sorts by where its mesh is, not by its joint.
pub const SKEL_KEY_LIMB_CENTRE: u8 = 3;
static mut SKEL_DEPTH_KEY: u8 = SKEL_KEY_AVERAGE;
pub fn set_skel_depth_key(key: u8) {
    unsafe { SKEL_DEPTH_KEY = key };
}
/// The haze level the room chunk being drawn takes, 0 (the texture as it is) ..= 4 (flat). The N64
/// draws `lerp(texel * shade, fog, f)`: the fog shrinks the texture's contrast to `1 - f` of the
/// shaded texel's. The single-pass wash (`fog_apply_tex`) cannot: its vertex colour keeps the
/// texture's full contrast at the fog's brightness, and a light texel such as the Kokiri canopy's
/// clamps at white. The slot's haze CLUTs ([`HAZE_CLUTS`]) take the contrast down in quarters toward
/// the mean with the same vertex colours. One level per chunk, from the fog factor at the chunk's
/// centre (`f` in quarters, rounded), set by `room_chunk` around its draw: a vertex or tri level cost
/// about 1.5% of the frame.
static mut CHUNK_HAZE: u32 = 0;

/// [`CHUNK_HAZE`] for a chunk centred at view depth `z`: the fog factor in quarters, rounded. Out of
/// line, so the chunk loop keeps its size.
#[inline(never)]
fn chunk_haze(z: i32) -> u32 {
    ((fog_f(z) * 4 + 128) >> 8) as u32
}

/// The CLUT half of a textured packet in a hazy chunk: the slot's haze CLUT [`CHUNK_HAZE`] (CLUT word
/// + level), or its own CLUT when it has none. Inline: the skeleton draw shares the material cache
/// and runs on the scratchpad stack, which has no room for another call.
#[inline(always)]
fn haze_word(slot: &TexSlot, clut: u32) -> u32 {
    if slot.fog_inv[0] & HAZE_CLUTS != 0 {
        clut + (unsafe { CHUNK_HAZE } << 16)
    } else {
        clut
    }
}

// ── Lifted static actors (`lift.rs`) ──────────────────────────────────────────
// A small rock (En_Ishi, or one of an Obj_Mure2 ring) is baked into the room mesh as an `INST` instance. When Link lifts it the
// instance is switched off and the same chunks are drawn again where the actor is: at Link's hands, then in flight. Both run in
// the Lift owner image.

/// Switch instance `n` of `prm` off (`hidden`) or back to its default. Only once the room pass has built the switches for this
/// room (the room is drawn every frame it is the current one): `false` when they are another room's.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
pub fn set_instance_hidden(prm: &Prm, n: usize, hidden: bool) -> bool {
    // SAFETY: single-threaded, as every other use of the instance switches.
    unsafe {
        if INST_FOR != prm.chunks().as_ptr() as usize || n >= 32 * INST_WORDS {
            return false;
        }
        let bit = 1u32 << (n & 31);
        if hidden { INST_OFF[n >> 5] |= bit } else { INST_OFF[n >> 5] &= !bit }
        true
    }
}

/// Is instance `n` of `prm` switched off (`None`: the switches belong to another room).
#[inline(always)]
pub fn instance_hidden(prm: &Prm, n: usize) -> Option<bool> {
    // SAFETY: single-threaded.
    unsafe {
        (INST_FOR == prm.chunks().as_ptr() as usize && n < 32 * INST_WORDS).then(|| INST_OFF[n >> 5] >> (n & 31) & 1 != 0)
    }
}

/// Draw instance `n`'s chunks (room-space vertices around `pivot`, world units) turned by `rot` and moved so `pivot` lands on `pos`:
/// `v' = pos + rot * (v - pivot)`, seen through the camera `(cam_r, cam_t)`.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
#[optimize(size)]
pub fn render_instance_at(prm: &Prm, slots: &[TexSlot], n: usize, cam_r: &Mat3I16, cam_t: [i32; 3],
    rot: &Mat3I16, pivot: [i32; 3], pos: [i32; 3]) {
    let Some(i) = prm.instances().get(n) else { return };
    let chunks = prm.chunks();
    let end = (i.first as usize + i.count as usize).min(chunks.len());
    let r = cam_r.mul(rot);
    let turned = [mdot(&rot.m[0], &pivot), mdot(&rot.m[1], &pivot), mdot(&rot.m[2], &pivot)];
    let d = [pos[0] - turned[0], pos[1] - turned[1], pos[2] - turned[2]];
    let t = [mdot(&cam_r.m[0], &d) + cam_t[0], mdot(&cam_r.m[1], &d) + cam_t[1], mdot(&cam_r.m[2], &d) + cam_t[2]];
    scene::load_rotation(&r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    let c = unsafe { &mut *core::ptr::addr_of_mut!(PRIM_COUNT) };
    let mut st = Stats::default();
    // The chunks straight to the renderer (a rock is a few pixels: no sphere cull, no haze), as `room_chunk` draws them.
    for chunk in &chunks[(i.first as usize).min(end)..end] {
        render_chunk(prm, chunk, prm.positions(chunk), slots, true, 0, false, false, None, c, &mut st);
    }
}
