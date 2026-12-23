//! Model-inspection test scene: every character skeleton (and a couple of
//! static models) on a reference grid, framed EXACTLY like the extractor's
//! host reference renderer (`oot-extract --skm-preview`), so a headless PS1
//! capture can be laid next to the reference sheet and any difference is a
//! runtime bug (see `tools/modelcheck.sh`).
//!
//! Enabled with the `modeltest` cargo feature (`make modeltest`); it replaces
//! the normal title/gameplay flow.
//!
//! Camera convention (shared with `tools/oot-extract/src/preview.rs`): the
//! game's `Camera::looking_at` (`Rx(pitch) * Ry(yaw)`, rows 0/1 negated,
//! H=180 at 320x240) aimed at the posed model's AABB centre from
//! `size * FIT_NUM / FIT_DEN`; view presets FRONT (yaw 128: OoT actors face +Z),
//! LEFT (64), BACK (0), TOP (128, pitch -60). Skeletons draw through the real
//! `room::render_skeleton` path at the gameplay 1/100 scale, so what you see is
//! what gameplay draws (joint precision, texture windows, OT sorting), only the
//! ordering-table depth shift is adapted to the model's small depth range.
//!
//! Controls (port 1):
//!   Cross      next model            Circle     next animation
//!   L2 / R2    frame -1 / +1         Start      play / pause the animation
//!   Square     next view preset      D-pad      free orbit (yaw + pitch)
//!   R1 / L1    zoom out / in         Triangle   backface cull (cube / PRM)
//!   Select     reset the camera to the FRONT preset


use psx_gpu::framebuf::FrameBuffer;
use psx_gpu::{self as gpu};
use psx_gte::math::{Mat3I16, Vec3I16};
use psx_gte::scene;
use psx_pad::{button, ButtonState};
use crate::padtap::read_pad;

use crate::camera::Camera;
use crate::font;
use crate::prm::Prm;
use crate::room;
use crate::skeleton::{Pose, Skm};
use crate::telemetry;
use crate::vram;

/// A skeleton the scene can show: display name + its SKM blob.
pub struct SkelEntry {
    pub name: &'static str,
    pub blob: &'static [u8],
}

/// Model units -> world units divisor for the viewer. Gameplay draws Link at
/// `Actor_SetScale(0.01)` = 1/100 (`room::SKEL_SCALE_DEFAULT`), but at that
/// scale a fitted camera (`dist = 1.25 * size`, ~53 units for child Link)
/// puts every vertex inside the GTE's divide-overflow zone (`SZ3 < H / 2 = 90`:
/// RTPS clamps the projection ratio, the model shrinks and flattens). Ten
/// times the gameplay scale keeps the framing identical to the host preview
/// (the distance scales with the size) with the nearest vertex ~300 units out.
/// Hold L1 to bring the camera in and see the near-clip behaviour on purpose.
const SKEL_DIV: i32 = 10;

/// Camera distance = largest posed extent * FIT_NUM / FIT_DEN (same constants as
/// `preview::FIT_NUM/FIT_DEN`; the model fills ~53% of the frame at H=180).
const FIT_NUM: i32 = 5;
const FIT_DEN: i32 = 4;

/// View presets `(name, yaw, pitch)`, 256 per revolution -- `preview::VIEWS`.
const VIEWS: [(&str, u16, i16); 4] = [
    ("FRONT", 128, 0),
    ("LEFT", 64, 0),
    ("BACK", 0, 0),
    ("TOP", 128, -60),
];

/// Reusable pose buffer (1 KB, kept out of the small PS1 stack).
static mut MT_POSE: Pose = Pose::new();

/// Projection focal length (matches `main`).
const H_PROJ: u16 = 180;
/// Half-size of the procedural reference cube, in world units.
const CUBE_S: i32 = 256;

/// Capture aid: `OOT_MT="model yaw pitch"` at build time starts the viewer on
/// that model and orbit angle (256 per revolution) instead of FRONT, so a
/// headless run needs no pad input. Absent: model 0, FRONT.
fn boot_pose() -> (usize, Option<u16>, Option<i16>) {
    let Some(s) = option_env!("OOT_MT") else { return (0, None, None) };
    let mut v = [0i32; 3];
    let mut n = 0;
    for w in s.split(' ').filter(|w| !w.is_empty()) {
        if n == 3 {
            return (0, None, None);
        }
        let (neg, d) = match w.strip_prefix('-') {
            Some(d) => (true, d),
            None => (false, w),
        };
        let mut x = 0i32;
        for c in d.bytes() {
            x = x * 10 + (c.wrapping_sub(b'0')) as i32;
        }
        v[n] = if neg { -x } else { x };
        n += 1;
    }
    if n != 3 {
        return (0, None, None);
    }
    (v[0] as usize, Some(v[1] as u16), Some(v[2] as i16))
}

/// Run the model viewer. Never returns (it owns the main loop). `skels` are
/// shown first (in order), then the reference cube and the Epona PRM.
pub fn run(fb: &mut FrameBuffer, skels: &[SkelEntry], epona: &'static [u8], font_blob: &'static [u8]) -> ! {
    scene::set_screen_offset(160 << 16, 120 << 16);
    scene::set_projection_plane(H_PROJ);
    font::init(font_blob);

    let n_skel = skels.len();
    let n_models = n_skel + 2; // + cube + epona
    let epona_prm = Prm::new(epona);

    let (mt_model, mt_yaw, mt_pitch) = boot_pose();
    let mut idx: usize = mt_model; // boot on the first skeleton at the FRONT preset
    let mut anim: usize = 0;
    let mut frame: usize = 0;
    let mut playing = false;
    let mut view: usize = 0;
    let mut cull = true;
    let (mut yaw, mut pitch) = (mt_yaw.unwrap_or(VIEWS[0].1), mt_pitch.unwrap_or(VIEWS[0].2));
    let mut zoom: i32 = 100; // percent of the auto-fit distance
    let mut tex_for: usize = usize::MAX; // which model's textures are in VRAM
    let mut prev = ButtonState::NONE;
    let mut tick: u32 = 0;

    loop {
        telemetry::frame_begin(tick);
        let st = read_pad();
        let b = st.buttons;

        // ── input ──
        if b.is_held(button::RIGHT) {
            yaw = yaw.wrapping_add(3);
        }
        if b.is_held(button::LEFT) {
            yaw = yaw.wrapping_sub(3);
        }
        if b.is_held(button::UP) {
            pitch = (pitch + 3).min(63);
        }
        if b.is_held(button::DOWN) {
            pitch = (pitch - 3).max(-63);
        }
        if b.is_held(button::R1) {
            zoom = (zoom + 4).min(400);
        }
        if b.is_held(button::L1) {
            zoom = (zoom - 4).max(20);
        }
        if pressed(b, prev, button::CROSS) {
            idx = (idx + 1) % n_models;
            anim = 0;
            frame = 0;
        }
        if pressed(b, prev, button::CIRCLE) {
            anim += 1;
            frame = 0;
        }
        if pressed(b, prev, button::R2) {
            frame += 1;
        }
        if pressed(b, prev, button::L2) {
            frame = frame.saturating_sub(1);
        }
        if pressed(b, prev, button::START) {
            playing = !playing;
        }
        if pressed(b, prev, button::SQUARE) {
            view = (view + 1) % VIEWS.len();
            yaw = VIEWS[view].1;
            pitch = VIEWS[view].2;
            zoom = 100;
        }
        if pressed(b, prev, button::TRIANGLE) {
            cull = !cull;
        }
        if pressed(b, prev, button::SELECT) {
            view = 0;
            yaw = VIEWS[0].1;
            pitch = VIEWS[0].2;
            zoom = 100;
        }
        prev = b;

        // ── the current model: pose it, bound it, fit the camera ──
        let skm = if idx < n_skel { Skm::new(skels[idx].blob) } else { None };
        let (center, size, anim_count, frame_count) = match &skm {
            Some(s) => {
                let na = s.num_anims as usize;
                if na > 0 {
                    anim %= na;
                }
                let fc = s.anims().get(anim).map_or(0, |a| a.frame_count as usize);
                if fc > 0 {
                    frame %= fc;
                }
                unsafe {
                    let posed = MT_POSE.compute(s, anim, frame, &Mat3I16::IDENTITY);
                    if !posed {
                        MT_POSE.compute_bind(s, &Mat3I16::IDENTITY);
                    }
                    let (c, sz) = skel_bounds(s, &MT_POSE);
                    (c, sz, na, fc)
                }
            }
            None if idx == n_skel => ([0, 0, 0], CUBE_S * 2, 0, 0),
            None => match &epona_prm {
                Some(p) => {
                    let (c, s) = prm_bounds(p);
                    (c, s, 0, 0)
                }
                None => ([0, 0, 0], 400, 0, 0),
            },
        };
        let dist = (size * FIT_NUM / FIT_DEN).max(8) * zoom / 100;
        let cam = Camera::looking_at(center, dist, yaw, pitch);
        cam.load();
        // Spread the model's [dist - size, dist + size] depth range across the
        // ordering table: at the 1/100 gameplay scale Link is ~40 units deep and
        // the gameplay shift (12) would fold him into a dozen buckets.
        room::set_ot_shift(ot_shift_for(dist + size));

        // Upload the current model's textures once (the SKM/PRM upload re-runs
        // the CLUT allocator; re-establish the font afterwards).
        if idx != tex_for {
            match &skm {
                Some(s) => vram::upload_skm(s),
                None => {
                    if let Some(p) = &epona_prm {
                        vram::upload(p);
                    }
                }
            }
            font::init(font_blob);
            tex_for = idx;
        }

        // ── draw ──
        fb.clear(12, 12, 20);
        room::begin();
        draw_grid(center, size);
        match &skm {
            Some(s) => {
                room::set_skel_scale(SKEL_DIV);
                let (cr, ct) = cam.view();
                unsafe {
                    room::render_skeleton(s, &MT_POSE, vram::skm_slots(), &cr, ct, [0, 0, 0]);
                }
            }
            None if idx == n_skel => draw_cube(cull),
            None => {
                if let Some(p) = &epona_prm {
                    let _ = room::render(p, vram::slots(), cull, 1);
                }
            }
        }
        draw_axes(center, size); // after the model, so the gizmo stays visible
        room::flush();

        let name = if idx < n_skel {
            skels[idx].name
        } else if idx == n_skel {
            "CUBE (ref)"
        } else {
            "EPONA"
        };
        draw_hud(name, idx, anim, anim_count, frame, frame_count, VIEWS[view].0, size, yaw, pitch, dist);

        if playing && frame_count > 0 {
            frame = (frame + 1) % frame_count;
        }
        crate::vbl::wait();
        fb.swap(); crate::hud::note_draw_target(&fb);
        telemetry::visual_frame();
        tick = tick.wrapping_add(1);
    }
}

#[inline]
fn pressed(b: ButtonState, prev: ButtonState, mask: u16) -> bool {
    b.is_held(mask) && !prev.is_held(mask)
}

/// Smallest OT shift that keeps `(far_z * OT_LEN) >> shift` inside the table.
fn ot_shift_for(far_z: i32) -> u32 {
    let mut shift = 0u32;
    let far = psx_math::WideU::mul(far_z.max(1) as u32, room::OT_LEN as u32);
    while far.shr_by(shift) >= psx_math::WideU::of(room::OT_LEN as u32) && shift < 20 {
        shift += 1;
    }
    shift
}

/// Project a world point; `None` if it is at/behind the near plane.
#[inline]
fn proj(p: [i32; 3]) -> Option<(i16, i16)> {
    let r = scene::project_vertex(Vec3I16::new(p[0] as i16, p[1] as i16, p[2] as i16));
    if r.sz == 0 {
        None
    } else {
        Some((r.sx, r.sy))
    }
}

/// AABB centre + largest dimension of a PRM (over its actual vertices).
fn prm_bounds(prm: &Prm) -> ([i32; 3], i32) {
    let (mut mn, mut mx) = ([i32::MAX; 3], [i32::MIN; 3]);
    for c in prm.chunks() {
        for v in prm.positions(c) {
            let p = [v.x as i32, v.y as i32, v.z as i32];
            for k in 0..3 {
                mn[k] = mn[k].min(p[k]);
                mx[k] = mx[k].max(p[k]);
            }
        }
    }
    finish_bounds(mn, mx)
}

/// AABB centre + largest dimension of a POSED skeleton in world units (model
/// units / `SKEL_DIV`), over every mesh vertex under its flex matrix limb --
/// the same bound `preview::bounds` fits its camera to.
fn skel_bounds(skm: &Skm, pose: &Pose) -> ([i32; 3], i32) {
    let (mut mn, mut mx) = ([i32::MAX; 3], [i32::MIN; 3]);
    let nl = pose.num_limbs as usize;
    for i in 0..nl {
        let mtx = skm.mtx(i);
        for (k, p) in skm.positions(i).iter().enumerate() {
            let m = (mtx[k] as usize).min(nl.saturating_sub(1));
            let r = pose.rot[m].transform(Vec3I16::new(p.x, p.y, p.z)).map(|v| v << crate::room::SKEL_VSHIFT);
            for a in 0..3 {
                let w = (r[a] + pose.pos[m][a]) / SKEL_DIV;
                mn[a] = mn[a].min(w);
                mx[a] = mx[a].max(w);
            }
        }
    }
    finish_bounds(mn, mx)
}

fn finish_bounds(mn: [i32; 3], mx: [i32; 3]) -> ([i32; 3], i32) {
    if mn[0] > mx[0] {
        return ([0, 0, 0], 400);
    }
    let center = [
        (mn[0] + mx[0]) / 2,
        (mn[1] + mx[1]) / 2,
        (mn[2] + mx[2]) / 2,
    ];
    let size = (mx[0] - mn[0]).max(mx[1] - mn[1]).max(mx[2] - mn[2]).max(1);
    (center, size)
}

/// A faint floor grid on the X/Z plane through the model's lowest point,
/// spanning ~the model size, for scale + orientation reference.
fn draw_grid(center: [i32; 3], size: i32) {
    const LINES: i32 = 8;
    let half = size.max(8);
    let step = (2 * half) / LINES;
    let y = center[1] - size / 2;
    let col = (40, 40, 64);
    let mut i = 0;
    while i <= LINES {
        let off = -half + i * step;
        line(
            [center[0] + off, y, center[2] - half],
            [center[0] + off, y, center[2] + half],
            col,
        );
        line(
            [center[0] - half, y, center[2] + off],
            [center[0] + half, y, center[2] + off],
            col,
        );
        i += 1;
    }
}

/// RGB axis gizmo at the model's grid origin: +X red, +Y green, +Z blue.
fn draw_axes(center: [i32; 3], size: i32) {
    let len = (size / 2).max(4);
    let o = [center[0], center[1] - size / 2, center[2]];
    line(o, [o[0] + len, o[1], o[2]], (255, 40, 40));
    line(o, [o[0], o[1] + len, o[2]], (40, 255, 40));
    line(o, [o[0], o[1], o[2] + len], (60, 80, 255));
}

/// Project both endpoints and draw a line; skipped if either is behind the eye.
fn line(a: [i32; 3], b: [i32; 3], c: (u8, u8, u8)) {
    if let (Some((x0, y0)), Some((x1, y1))) = (proj(a), proj(b)) {
        gpu::draw_line_mono(x0, y0, x1, y1, c.0, c.1, c.2);
    }
}

/// The procedural reference cube: six coloured faces (+X red, -X dark red,
/// +Y green, -Y dark green, +Z blue, -Z dark blue). From the FRONT preset you
/// must see the bright blue +Z face with red (+X) on the right.
/// Backface-culled with the same `cross >= 0 == back` test the room renderer
/// uses, so toggling `cull` reveals (and validates) the winding convention.
fn draw_cube(cull: bool) {
    const S: i32 = CUBE_S;
    let v = [
        [-S, -S, -S],
        [S, -S, -S],
        [S, S, -S],
        [-S, S, -S],
        [-S, -S, S],
        [S, -S, S],
        [S, S, S],
        [-S, S, S],
    ];
    // 4 corner indices per face, CCW seen from outside in the right-handed
    // N64 world -- the winding the F3DEX2 limb DLs use, which the skeleton
    // path's `back_facing` test accepts once the camera's row flip is applied.
    let faces: [([usize; 4], (u8, u8, u8)); 6] = [
        ([2, 6, 5, 1], (200, 40, 40)), // +X red
        ([7, 3, 0, 4], (90, 20, 20)),  // -X dark red
        ([7, 6, 2, 3], (40, 200, 40)), // +Y green
        ([0, 1, 5, 4], (20, 90, 20)),  // -Y dark green
        ([6, 7, 4, 5], (50, 70, 220)), // +Z blue
        ([3, 2, 1, 0], (25, 35, 110)), // -Z dark blue
    ];
    let mut p = [None; 8];
    for i in 0..8 {
        p[i] = proj(v[i]);
    }
    for (idx, col) in faces.iter() {
        let q = [p[idx[0]], p[idx[1]], p[idx[2]], p[idx[3]]];
        let (Some(a), Some(b), Some(c), Some(d)) = (q[0], q[1], q[2], q[3]) else {
            continue;
        };
        if cull && back_facing(a, b, c) {
            continue;
        }
        let col = [*col, *col, *col];
        gpu::draw_tri_gouraud([a, b, c], col);
        gpu::draw_tri_gouraud([a, c, d], col);
    }
}

#[inline]
fn back_facing(a: (i16, i16), b: (i16, i16), c: (i16, i16)) -> bool {
    let dx0 = b.0 as i32 - a.0 as i32;
    let dy0 = b.1 as i32 - a.1 as i32;
    let dx1 = c.0 as i32 - a.0 as i32;
    let dy1 = c.1 as i32 - a.1 as i32;
    dx0 * dy1 - dx1 * dy0 >= 0
}

/// Stats + control overlay.
#[allow(clippy::too_many_arguments)]
fn draw_hud(
    name: &str,
    idx: usize,
    anim: usize,
    anim_count: usize,
    frame: usize,
    frame_count: usize,
    view: &str,
    size: i32,
    yaw: u16,
    pitch: i16,
    dist: i32,
) {
    if !font::ready() {
        return;
    }
    let gold = (0xE0, 0xC0, 0x40);
    let grey = (0x70, 0x70, 0x80);

    font::draw_text(4, 4, name, gold);
    label(4, 16, "M", idx as i32);
    if anim_count > 0 {
        label(40, 16, "ANIM", anim as i32);
        label(112, 16, "F", frame as i32);
        label(148, 16, "OF", frame_count as i32);
    }
    font::draw_text(4, 28, view, grey);
    label(60, 28, "SIZE", size);
    label(4, 40, "YAW", yaw as i32);
    label(80, 40, "PIT", pitch as i32);
    label(160, 40, "D", dist);
    // Projection probe: where the (+size/2, 0, +size/2) corner of the model's
    // box lands on screen, and its view depth (must stay >= H/2 = 90 or the
    // GTE divide overflows and the projection clamps).
    let r = scene::project_vertex(Vec3I16::new((size / 2) as i16, 0, (size / 2) as i16));
    label(4, 52, "PX", r.sx as i32);
    label(80, 52, "PY", r.sy as i32);
    label(160, 52, "PZ", r.sz as i32);
    font::draw_text(4, 224, "X MODEL O ANIM L2/R2 FRAME [] VIEW", grey);
}

/// Draw `name value` at `(x, y)`.
fn label(x: i16, y: i16, name: &str, value: i32) {
    let grey = (0x70, 0x70, 0x80);
    let blue = (0x80, 0xC0, 0xE0);
    font::draw_text(x, y, name, grey);
    font::draw_text(
        x + (name.len() as i16) * 8 + 4,
        y,
        font::dec_i32(value).as_str(),
        blue,
    );
}
