//! Animated room textures: the scene draw config's scrolls, flipbooks and
//! two-tile composites, played back every frame.
//!
//! OoT animates room materials from `z_scene_table.c` by rebinding segments
//! 0x08..0x0D each frame. The extractor resolves those bindings
//! (`tools/oot-extract/src/scenecfg.rs`) and leaves a `TANM` trailer in the PRM
//! with one record per animated material:
//!
//! - **Composite**: a two-tile material (`(TEXEL1 - TEXEL0) * ENV_ALPHA + TEXEL0`)
//!   whose tile origins scroll: the water, lava, the Water Temple's water
//!   levels. The PS1 has one texture per primitive and no combiner, so instead
//!   of drawing each triangle twice we redraw the composite itself: the
//!   material owns a 15bpp VRAM rect, and every frame the GPU draws two
//!   textured quads into it (layer 0, then layer 1 averaged on top, which is
//!   exactly the env-128 lerp; other env alphas use modulated passes with
//!   additive blending). The room's triangles sample that rect.
//! - **UV scroll**: a single-tile scroll (`Gfx_TexScroll`): the texture slot's
//!   UV origin slides inside its texture window. No GPU or CPU texel work.
//! - **Flipbook**: the slot is repointed at one of N cooked frames.
//!
//! The PRM's own textures are the frame-0 state, so a path that never calls
//! [`update`] still draws a correct frozen frame.
//!
//! An actor model can carry a composite record too (the recovery heart's and
//! the Kokiri Emerald gem's two-tile scrolls, bound by their draw functions):
//! [`bind_actor`] keeps it for the model's slot table while that table holds
//! the model, and [`update`] redraws it the same way after the room's, below
//! them and the treasure light's layers (when those fit). A sum record adds its
//! layers at full weight instead of lerping them.
//!
//! VRAM: composites live in the 15bpp page at X 640, in up to eight 64x64
//! rects (X 640/704, Y 0..255), free during gameplay but in an interior, whose box is there ([`update_actors`]).

use psx_gpu::framebuf::FrameBuffer;
use psx_gpu::material::{BlendMode, TextureMaterial, TextureWindow};
use psx_gpu::{self as gpu};
use psx_vram::{TextureDepth, TexturePage};

use crate::prm::Prm;
use crate::vram::{self, TexSlot, NO_MIP};

use crate::comp_region::{alloc_rect, PAGE_X, REGION_H};

const MAX_COMPOSITES: usize = 8;
const MAX_ACTORS: usize = 4;
const MAX_SCROLLS: usize = 32;
const MAX_FLIPS: usize = 4;
const MAX_FRAMES: usize = 8;

/// One admitted treasure child owns both primary/secondary destinations until
/// resource retirement. Reuse the SAME physical-region allocator and room
/// occupancy; no room STATE reset or overwriting a live room composite.
#[inline(always)]
pub fn treasure_rects()->Option<[(u16,u16);2]>{
    let room=unsafe{&*core::ptr::addr_of!(STATE)};
    let mut tops=[0u16;2];
    for c in &room.comps[..room.n_comps]{
        if !crate::comp_region::note_placed(&mut tops,c.x,c.y,c.w,c.h){return None;}
    }
    crate::comp_region::treasure_pair(&mut tops)
}

/// One axis of a tile origin: `(c + sign * ((k * f) % m)) % 2048` quarter
/// texels (`scenecfg::Axis`).
#[derive(Clone, Copy)]
struct Axis {
    c: i16,
    k: i16,
    m: u16,
    neg: bool,
}

impl Axis {
    /// Whole-texel origin at game frame `f` (point sampling drops the quarter).
    #[inline]
    fn texels(&self, f: u32) -> i32 {
        let m = self.m.max(1) as u32;
        let v = ((self.k as i32).rem_euclid(m as i32) as u32 * (f % m)) % m;
        let v = if self.neg { self.c as i32 - v as i32 } else { self.c as i32 + v as i32 };
        v.rem_euclid(2048) >> 2
    }
}

#[derive(Clone, Copy)]
struct Layer {
    src: u8,
    /// log2 tile texels per composite texel (negative = magnified).
    sh_s: i8,
    sh_t: i8,
    s: Axis,
    t: Axis,
}

const NO_AXIS: Axis = Axis { c: 0, k: 0, m: 1, neg: false };
const NO_LAYER: Layer = Layer { src: 0, sh_s: 0, sh_t: 0, s: NO_AXIS, t: NO_AXIS };

#[derive(Clone, Copy)]
struct Composite {
    w: u16,
    h: u16,
    env_a: u8,
    /// The scene segment the material is bound through (its env alpha may be set at run time: [`set_env`]).
    seg: u8,
    /// Add the layers at full weight (record byte 6) instead of lerping them by `env_a`.
    sum: bool,
    layers: [Layer; 2],
    src: [TextureMaterial; 2],
    tile: [(u16, u16); 2],
    x: u16,
    y: u16,
}

#[derive(Clone, Copy)]
struct Scroll {
    tex: u8,
    layer: Layer,
    base: TexSlot,
    tw: u16,
    th: u16,
}

#[derive(Clone, Copy)]
struct Flip {
    base: u8,
    n: u8,
    mask: u8,
    shift: u8,
    frames: [TexSlot; MAX_FRAMES],
}

const EMPTY_SLOT: TexSlot = TexSlot {
    packet: psx_gpu::material::TexturedGouraudPacketMaterial::from_texture(TextureMaterial::new(0, 0)),
    u_off: 0,
    v_off: 0,
    valid: false,
    mip: [NO_MIP; 3],
    fog_inv: [256; 3],
};

struct State {
    comps: [Composite; MAX_COMPOSITES],
    n_comps: usize,
    scrolls: [Scroll; MAX_SCROLLS],
    n_scrolls: usize,
    flips: [Flip; MAX_FLIPS],
    n_flips: usize,
}

const NO_COMP: Composite = Composite {
    w: 0,
    h: 0,
    env_a: 0,
    seg: 0,
    sum: false,
    layers: [NO_LAYER; 2],
    src: [TextureMaterial::new(0, 0); 2],
    tile: [(0, 0); 2],
    x: 0,
    y: 0,
};

static mut STATE: State = State {
    comps: [NO_COMP; MAX_COMPOSITES],
    n_comps: 0,
    scrolls: [Scroll { tex: 0, layer: NO_LAYER, base: EMPTY_SLOT, tw: 0, th: 0 }; MAX_SCROLLS],
    n_scrolls: 0,
    flips: [Flip { base: 0, n: 0, mask: 0, shift: 0, frames: [EMPTY_SLOT; MAX_FRAMES] }; MAX_FLIPS],
    n_flips: 0,
};

fn u16_le(b: &[u8], o: usize) -> u16 {
    psx_math::le::read_u16(b, o)
}

fn axis(b: &[u8], o: usize) -> Axis {
    Axis { c: u16_le(b, o) as i16, k: u16_le(b, o + 2) as i16, m: u16_le(b, o + 4), neg: b[o + 6] != 0 }
}

fn layer(b: &[u8], o: usize) -> Layer {
    Layer { src: b[o], sh_s: b[o + 1] as i8, sh_t: b[o + 2] as i8, s: axis(b, o + 4), t: axis(b, o + 12) }
}

/// The texture-window size (texels) a slot material wraps at.
#[optimize(size)]
fn window_size(m: &TextureMaterial) -> (u16, u16) {
    // GP0(E2): mask x bits 0..4, mask y bits 5..9, in 8-texel units; a
    // power-of-two window of n texels has mask (256 - n) / 8.
    let w = m.texture_window_word();
    let size = |mask: u16| if mask == 0 { 256 } else { 256 - mask * 8 };
    (size((w & 0x1F) as u16), size(((w >> 5) & 0x1F) as u16))
}

/// Read the PRM's animation trailer and wire every record to the room's
/// texture slots. Call right after [`vram::upload`] for the same room (the
/// upload rebuilds every slot). Draws frame 0 so the room renders correctly
/// even before the first [`update`].
#[optimize(size)]
pub fn setup(prm: &Prm, fb: &FrameBuffer) {
    let st = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    st.n_comps = 0;
    st.n_scrolls = 0;
    st.n_flips = 0;
    let b = prm.bytes();
    let n = b.len();
    if n < 12 || &b[n - 4..] != b"TANM" || u16_le(b, n - 6) != 2 {
        return;
    }
    let start = psx_math::le::read_u32(b, n - 12) as usize;
    let count = u16_le(b, n - 8) as usize;
    if start + count * 48 > n - 12 {
        return;
    }
    crate::vram_map::claim_for_scene(crate::vram_map::COMP);
    let slots = vram::slots();
    let mut tops = [0u16; 2];
    let slot = |i: u8| slots.get(i as usize).copied().filter(|s| s.valid);
    for i in 0..count {
        let e = &b[start + i * 48..start + i * 48 + 48];
        match e[0] {
            1 if st.n_comps < MAX_COMPOSITES => {
                let (w, h) = (1u16 << e[2], 1u16 << e[3]);
                let layers = [layer(e, 8), layer(e, 28)];
                let (Some(s0), Some(s1)) = (slot(layers[0].src), slot(layers[1].src)) else { continue };
                if w > 128 || h > 128 || w < 8 || h < 8 {
                    continue;
                }
                let k = st.n_comps;
                let Some((x, y)) = alloc_rect(&mut tops, w, h) else { continue };
                let tpage = TexturePage::new(PAGE_X, 0, TextureDepth::Bit15);
                let (u_off, v_off) = ((x - PAGE_X) as u8, y as u8);
                let window = TextureWindow::power_of_two_tile(u_off, v_off, w as u8, h as u8);
                vram::set_slot(
                    e[1] as usize,
                    TexSlot {
                        packet: psx_gpu::material::TexturedGouraudPacketMaterial::from_texture(
                            TextureMaterial::new(0, tpage.uv_word(0)).with_texture_window(window)),
                        u_off,
                        v_off,
                        valid: true,
                        mip: [NO_MIP; 3],
                        fog_inv: s0.fog_inv,
                    },
                );
                st.comps[k] = Composite {
                    w,
                    h,
                    env_a: e[4],
                    seg: e[5],
                    sum: e[6] != 0,
                    layers,
                    src: [s0.material(), s1.material()],
                    tile: [window_size(&s0.material()), window_size(&s1.material())],
                    x,
                    y,
                };
                st.n_comps += 1;
            }
            2 if st.n_scrolls < MAX_SCROLLS => {
                let Some(base) = slot(e[1]) else { continue };
                let (tw, th) = window_size(&base.material());
                st.scrolls[st.n_scrolls] = Scroll { tex: e[1], layer: layer(e, 8), base, tw, th };
                st.n_scrolls += 1;
            }
            3 if st.n_flips < MAX_FLIPS => {
                let nf = (e[2] as usize).min(MAX_FRAMES);
                let mut f = Flip { base: e[1], n: nf as u8, mask: e[4], shift: e[3], frames: [EMPTY_SLOT; MAX_FRAMES] };
                let mut ok = nf > 0;
                for j in 0..nf {
                    match slot(e[8 + j]) {
                        Some(s) => f.frames[j] = s,
                        None => ok = false,
                    }
                }
                if ok {
                    st.flips[st.n_flips] = f;
                    st.n_flips += 1;
                }
            }
            _ => {}
        }
    }
    update(0, fb);
}

/// The env alpha of every composite bound through scene segment `seg` (Kokiri Forest's 0x0B, `Scene_DrawConfigKokiriForest`: the Deku
/// Tree's bark, `spA0 * 0.1`), from the next [`update`] on.
pub fn set_env(seg: u8, a: u8) {
    let st = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    for c in st.comps[..st.n_comps].iter_mut().filter(|c| c.seg == seg) {
        c.env_a = a;
    }
}

/// Texel-space UVs a layer covers across a `w` x `h` quad at frame `f`, the
/// start wrapped into the source tile (the texture window keeps it there).
#[inline]
fn layer_uvs(l: &Layer, w: u16, h: u16, tile: (u16, u16), f: u32) -> Option<(u8, u8, u8, u8)> {
    let span = |n: u16, sh: i8| if sh >= 0 { (n as i32) << sh } else { (n as i32) >> (-sh) };
    let u0 = (-l.s.texels(f)).rem_euclid(tile.0 as i32);
    let v0 = (-l.t.texels(f)).rem_euclid(tile.1 as i32);
    let (u1, v1) = (u0 + span(w, l.sh_s), v0 + span(h, l.sh_t));
    if u1 > 255 || v1 > 255 {
        return None;
    }
    Some((u0 as u8, v0 as u8, u1 as u8, v1 as u8))
}

/// Play every animation record at game frame `frame` (OoT's `gameplayFrames`,
/// 20 Hz): redraw the composites, slide the scrolled slots, flip the
/// flipbooks; then restore the framebuffer draw target. Call once per frame
/// before the room is drawn.
pub fn update(frame: u32, fb: &FrameBuffer) {
    let st = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    for i in 0..st.n_scrolls {
        let s = &st.scrolls[i];
        let du = (-s.layer.s.texels(frame)).rem_euclid(s.tw as i32) as u8;
        let dv = (-s.layer.t.texels(frame)).rem_euclid(s.th as i32) as u8;
        let mut slot = s.base;
        slot.u_off = slot.u_off.wrapping_add(du);
        slot.v_off = slot.v_off.wrapping_add(dv);
        vram::set_slot(s.tex as usize, slot);
    }
    for i in 0..st.n_flips {
        let f = &st.flips[i];
        let k = (((frame & f.mask as u32) >> f.shift) as usize).min(f.n as usize - 1);
        vram::set_slot(f.base as usize, f.frames[k]);
    }
    let actors = unsafe { &mut *core::ptr::addr_of_mut!(ACTORS) };
    #[cfg(feature = "scenecheck")]
    unsafe { OOT_ACTOR_COMPOSITES = [0; 2]; }
    if st.n_comps == 0 && actors.iter().all(|a| a.is_none()) {
        return;
    }
    for i in 0..st.n_comps {
        draw(&st.comps[i], frame);
    }
    update_actors(st, actors, frame);
    fb.apply_draw_target();
}

/// Redraw composite `c` at frame `f` into its rect: layer 0, then layer 1 averaged, weighed or added on top.
fn draw(c: &Composite, frame: u32) {
    gpu::set_draw_area(c.x, c.y, c.x + c.w - 1, c.y + c.h - 1);
    gpu::set_draw_offset(c.x as i16, c.y as i16);
    let (w, h) = (c.w as i16, c.h as i16);
    let a = c.env_a as u16;
    for li in 0..2 {
        let Some((u0, v0, u1, v1)) = layer_uvs(&c.layers[li], c.w, c.h, c.tile[li], frame) else { continue };
        // env 128 is the exact average; anything else weighs each layer by
        // modulating it ((255 - a) / 255 then a / 255) and adds the second.
        // A sum adds both whole.
        let src = c.src[li];
        let mat = if c.sum || a == 128 {
            let raw = src.with_raw_texture(true);
            match (li, c.sum) {
                (0, _) => raw,
                (_, true) => raw.with_blend_mode(BlendMode::Add),
                _ => raw.with_blend_mode(BlendMode::Average),
            }
        } else {
            let wgt = if li == 0 { 255 - a } else { a };
            let t = ((wgt * 128 + 127) / 255) as u8;
            let m = src.with_tint((t, t, t));
            if li == 0 {
                m
            } else {
                m.with_blend_mode(BlendMode::Add)
            }
        };
        gpu::draw_quad_textured_material([(0, 0), (w, 0), (0, h), (w, h)], [(u0, v0), (u1, v0), (u0, v1), (u1, v1)], mat);
    }
}

/// An actor model's composite: the slot table that holds the model, the slot its tris sample and that slot's frame-0 bake (drawn
/// when the region has no room left for the composite).
#[derive(Clone, Copy)]
struct Actor {
    slots: *mut TexSlot,
    len: usize,
    comp: u8,
    base: TexSlot,
    c: Composite,
    live: bool,
}

static mut ACTORS: [Option<Actor>; MAX_ACTORS] = [None; MAX_ACTORS];

/// The actor composites the last [`update`] drew (`scenecheck`): [0] how many, [1] the first one's rect, x | y << 16.
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_ACTOR_COMPOSITES: [u32; 2] = [0; 2];

/// Keep the first composite record of actor model `prm` for its slot table `slots`, just uploaded ([`forget`] drops it when the
/// table is cleared). Its frame-0 bake stays in the slot until the next [`update`] has drawn the composite.
pub fn bind_actor(prm: &Prm, slots: &mut [TexSlot]) {
    let b = prm.bytes();
    let n = b.len();
    if n < 12 || &b[n - 4..] != b"TANM" || u16_le(b, n - 6) != 2 {
        return;
    }
    let start = psx_math::le::read_u32(b, n - 12) as usize;
    let count = u16_le(b, n - 8) as usize;
    if start + count * 48 > n - 12 {
        return;
    }
    let Some(e) = (0..count).map(|i| &b[start + i * 48..start + i * 48 + 48]).find(|e| e[0] == 1) else { return };
    let (w, h) = (1u16 << e[2].min(7), 1u16 << e[3].min(7));
    let layers = [layer(e, 8), layer(e, 28)];
    let slot = |i: u8| slots.get(i as usize).copied().filter(|s| s.valid);
    let (Some(base), Some(s0), Some(s1)) = (slot(e[1]), slot(layers[0].src), slot(layers[1].src)) else { return };
    if w < 8 || h < 8 {
        return;
    }
    let actors = unsafe { &mut *core::ptr::addr_of_mut!(ACTORS) };
    let key = slots.as_mut_ptr();
    let Some(free) = actors.iter_mut().find(|a| a.map_or(true, |a| a.slots == key)) else { return };
    *free = Some(Actor {
        slots: key,
        len: slots.len(),
        comp: e[1],
        base,
        c: Composite {
            w,
            h,
            env_a: e[4],
            seg: e[5],
            sum: e[6] != 0,
            layers,
            src: [s0.material(), s1.material()],
            tile: [window_size(&s0.material()), window_size(&s1.material())],
            x: 0,
            y: 0,
        },
        live: false,
    });
}

/// Drop the composite kept for slot table `slots` (it is being cleared for another model).
pub fn forget(slots: *const TexSlot) {
    let actors = unsafe { &mut *core::ptr::addr_of_mut!(ACTORS) };
    for a in actors.iter_mut().filter(|a| a.is_some_and(|a| a.slots as *const TexSlot == slots)) {
        *a = None;
    }
}

/// Is slot table `slots` drawing its model's composite (not the frame-0 bake)?
pub fn actor_live(slots: &[TexSlot]) -> bool {
    let actors = unsafe { &*core::ptr::addr_of!(ACTORS) };
    actors.iter().flatten().any(|a| a.slots as *const TexSlot == slots.as_ptr() && a.live)
}

/// Place and redraw the actor composites below the room's (and below the treasure light's two layers when those fit, so a light
/// admitted later finds them free), each in its slot; one without room keeps its frame-0 bake.
#[inline(never)]
#[optimize(size)]
fn update_actors(st: &State, actors: &mut [Option<Actor>; MAX_ACTORS], frame: u32) {
    if actors.iter().all(|a| a.is_none()) {
        return;
    }
    let mut tops = [0u16; 2];
    for c in &st.comps[..st.n_comps] {
        crate::comp_region::note_placed(&mut tops, c.x, c.y, c.w, c.h);
    }
    // An interior's box covers the region: they go to the free column of the actor 8-bit band beside the boot sky, above the CLUT rows.
    let boxed = crate::panorama::bound();
    let (tpage, end) = if boxed {
        tops = [0, REGION_H];
        (const { TexturePage::new(PAGE_X + 192, 256, TextureDepth::Bit15).uv_word(0) }, 224)
    } else {
        (const { TexturePage::new(PAGE_X, 0, TextureDepth::Bit15).uv_word(0) }, REGION_H)
    };
    let mut with_light = tops;
    if crate::comp_region::treasure_pair(&mut with_light).is_some() {
        tops = with_light;
    }
    for a in actors.iter_mut().flatten() {
        // SAFETY: single-threaded; the table is a static that `forget` unbinds before it holds another model.
        let slots = unsafe { core::slice::from_raw_parts_mut(a.slots, a.len) };
        let Some((x, y)) = alloc_rect(&mut tops, a.c.w, a.c.h).filter(|p| p.1 + a.c.h <= end) else {
            slots[a.comp as usize] = a.base;
            a.live = false;
            continue;
        };
        let (u_off, v_off) = ((x - PAGE_X) as u8, y as u8);
        let (x, y) = if boxed { (x + 192, y + 256) } else { (x, y) };
        a.c.x = x;
        a.c.y = y;
        // Clear first: a clear texel (0x0000) of a layer leaves the pixel under it.
        gpu::fill_rect(x, y, a.c.w, a.c.h, 0, 0, 0);
        draw(&a.c, frame);
        let window = TextureWindow::power_of_two_tile(u_off, v_off, a.c.w as u8, a.c.h as u8);
        slots[a.comp as usize] = TexSlot {
            packet: psx_gpu::material::TexturedGouraudPacketMaterial::from_texture(
                TextureMaterial::new(0, tpage).with_texture_window(window)),
            u_off,
            v_off,
            valid: true,
            mip: [NO_MIP; 3],
            fog_inv: a.base.fog_inv,
        };
        a.live = true;
        #[cfg(feature = "scenecheck")]
        unsafe {
            if OOT_ACTOR_COMPOSITES[0] == 0 { OOT_ACTOR_COMPOSITES[1] = u32::from(x) | u32::from(y) << 16; }
            OOT_ACTOR_COMPOSITES[0] += 1;
        }
    }
}
