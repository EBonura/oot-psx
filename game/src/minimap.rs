//! The overworld and Deku Tree minimaps: the area map at the bottom right and the two compass arrows (z_map_exp.c `Minimap_Draw`,
//! `Minimap_DrawCompassIcons`). Kokiri Forest and Hyrule Field (area 0, in the Field's bundle and put up with its kit).
//!
//! Cooked by `tools/oot-extract --minimap` (`tools/oot-extract/src/minimap.rs`): an `MMP1` blob in WORLD chunk 241 with the
//! map's place and size, the area's compass row, the arrow's three vertices, the texture (4-bit) and its CLUT. [`init`]
//! copies the texture to VRAM once, with the other HUD sprites, and keeps the 32-byte header; the blob is not kept.
//!
//! HUD page at (960, 0), CLUT at (1008, 0). Dungeon room uploads replace the overworld map.
//! The two lobby squares use u128..255 v32..95. Their shared layer's strip uses u128..191
//! v96..119, leaving the message icon at u224 v96 intact.
//!
//! The arrows: Link's (yellow green) at his x/z, the spawn's (red) where he entered the scene, each turned by
//! `(0x7FFF - shape.rot.y) / 0x400` tenths of a radian as the original does (64 steps). The N64 draws them at
//! `minimapAlpha >= 170` only, the map at any alpha; the PS1 draws the map from half that alpha up
//! ([`crate::talk_math::Interface::minimap_alpha`]).

use psx_gpu::material::{BlendMode, TextureMaterial};
use psx_gpu::{self as gpu};
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::scene_runtime::SceneId;
use crate::vram_map;

const PAGE_X: u16 = 960;
const PAGE_Y: u16 = 0;
const U: u8 = 128;
const V: u8 = 32;
const CLUT: (u16, u16) = (1008, 0);
/// The tallest map the page slot holds (v 32..127).
const MAX_H: u16 = 96;
const HEADER: usize = 32;

/// What the captured frame's minimap shows: Link's and the spawn's map x, z and turn step, and the scene the spawn belongs
/// to (`Map_SavePlayerInitialInfo` at `Player_Init`).
struct View {
    link: [i16; 3],
    spawn: [i16; 3],
    scene: Option<SceneId>,
    shown: bool,
    items: u8,
    chest: u32,
    /// infTable word 0x1A at the capture: which dungeons were entered (the entrance icon, `sync_entrance`).
    entered: u16,
}

#[derive(Clone, Copy)]
struct Map {
    /// x, y, w, h on screen; compass scale x, scale z, offset x, offset y; the arrow's (x, z) times 0.4 in Q8 pixels.
    header: [i16; 14],
    /// The rectangles drawn (map texels x0, y0, x1, y1), `count` of them.
    spans: [[u8; 4]; SPANS],
    count: u8,
    valid: bool,
    /// The dungeon entrance icon (`Minimap_Draw`'s `gMapDungeonEntranceIconTex`): the map's texels under it with the icon over them,
    /// its VRAM rectangle (x, y, w, h), the infTable word 0x1A bit that shows it (0xFFFF always, none when `rect` is zero wide), and
    /// whether it is in VRAM now.
    entrance: [u8; ENTRANCE_BYTES],
    entrance_rect: [u16; 4],
    entrance_flag: u16,
    entrance_up: bool,
    /// The fade's CLUTs are in VRAM ([`FADE_ADD`], [`FADE_SUB`]).
    fades: bool,
}

const SPANS: usize = 16;
/// The largest entrance patch: 12 texels (three VRAM halfwords) by 8 rows.
const ENTRANCE_BYTES: usize = 48;
static mut MAP: Map = Map { header: [0; 14], spans: [[0; 4]; SPANS], count: 0, valid: false, entrance: [0; ENTRANCE_BYTES],
    entrance_rect: [0; 4], entrance_flag: 0, entrance_up: false, fades: false };
/// The fade's CLUTs (`put`), free cells of the HUD page's CLUT column beside the map's.
const FADE_ADD: (u16, u16) = (1008, 1);
const FADE_SUB: (u16, u16) = (1008, 3);
const FADE_ADD_MATERIAL: TextureMaterial = TextureMaterial::new(Clut::new(FADE_ADD.0, FADE_ADD.1).uv_word(), TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit4).uv_word(0))
    .with_blend_mode(BlendMode::Add);
const FADE_SUB_MATERIAL: TextureMaterial = TextureMaterial::new(Clut::new(FADE_SUB.0, FADE_SUB.1).uv_word(), TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit4).uv_word(0))
    .with_blend_mode(BlendMode::Subtract);
/// The map's page, CLUT and the average blend.
const MATERIAL: TextureMaterial = TextureMaterial::new(Clut::new(CLUT.0, CLUT.1).uv_word(), TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit4).uv_word(0))
    .with_blend_mode(BlendMode::Average);
static mut VIEW: View = View { link: [0; 3], spawn: [0; 3], scene: None, shown: false, items: 0, chest: 0, entered: 0 };
/// `R_MINIMAP_DISABLED`: the player turned the map off ([`toggle`]).
static mut DISABLED: bool = false;

/// The map button pressed outside cutscene mode in a scene with a map (`Minimap_Draw`): NA_SE_SY_CAMERA_ZOOM_UP as the map
/// goes off, NA_SE_SY_CAMERA_ZOOM_DOWN as it comes back, and `R_MINIMAP_DISABLED ^= 1`. The N64's L has no PS1 button of
/// its own (L1 is Z, R1 is R, L2 is C-right): SELECT, free in play, stands in for it.
#[optimize(size)]
pub fn toggle() {
    // SAFETY: single-threaded.
    let off = unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(DISABLED), !DISABLED) };
    #[cfg(target_arch = "mips")]
    crate::sfx::play_id(if off { 0x4814 } else { 0x4813 });
    #[cfg(not(target_arch = "mips"))]
    let _ = off;
}

/// The original id of the scene whose map is in VRAM (0: Deku Tree or uninitialized). Kokiri Forest's goes up at boot; Hyrule Field's with its kit, which
/// Kokiri Forest's kit then puts back (`gameplay_objects::field_views`).
static mut LOADED: u8 = 0;

/// The original id of the scene whose map is in VRAM (0: Deku Tree or uninitialized).
pub fn loaded() -> u8 {
    // SAFETY: single-threaded.
    unsafe { LOADED }
}

/// Copy Kokiri Forest's cooked map to VRAM (once, with the HUD sprites; the blob is released after).
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init(blob: &[u8]) {
    put(blob, 0x55);
}

/// Copy scene `scene`'s cooked map (original id) to VRAM in place of the one there, with the scene's kit (the Mode image).
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
pub fn load(blob: &[u8], scene: u8) {
    put(blob, scene);
}

#[inline(always)]
fn put(blob: &[u8], scene: u8) {
    if blob.get(..4) != Some(b"MMP1") || blob.len() < HEADER {
        return;
    }
    // The header's i16s are little endian, as the CPU's.
    // SAFETY: single-threaded; the length is checked above.
    let map = unsafe { &mut *core::ptr::addr_of_mut!(MAP) };
    unsafe { core::ptr::copy_nonoverlapping(blob.as_ptr().add(4), map.header.as_mut_ptr().cast::<u8>(), 28) };
    let (w, h) = (map.header[2] as u16, map.header[3] as u16);
    let pixels = HEADER + usize::from(w) * usize::from(h) / 2;
    let count = usize::from(*blob.get(pixels + 32).unwrap_or(&0xFF));
    if w > 128 || h > MAX_H || count > SPANS || blob.len() < pixels + 33 + 4 * count {
        return;
    }
    // SAFETY: the length is checked above.
    unsafe { core::ptr::copy_nonoverlapping(blob.as_ptr().add(pixels + 33), map.spans.as_mut_ptr().cast::<u8>(), 4 * count) };
    map.count = count as u8;
    // The entrance patch after the spans (tools/oot-extract/src/minimap.rs): present, x0, y0, w, h (texels), the flag bit, texels.
    let at = pixels + 33 + 4 * count;
    map.entrance_rect = [0; 4];
    map.entrance_up = false;
    let mut fade = at + 1;
    if let Some(&[1, x0, y0, pw, ph, f0, f1]) = blob.get(at..at + 7) {
        let bytes = usize::from(pw) * usize::from(ph) / 2;
        fade = at + 7 + bytes;
        if let (true, Some(texels)) = (bytes <= ENTRANCE_BYTES, blob.get(at + 7..at + 7 + bytes)) {
            map.entrance[..bytes].copy_from_slice(texels);
            map.entrance_rect = [PAGE_X + (u16::from(U) + u16::from(x0)) / 4, PAGE_Y + u16::from(V) + u16::from(y0), u16::from(pw) / 4, u16::from(ph)];
            map.entrance_flag = u16::from_le_bytes([f0, f1]);
        }
    }
    vram_map::put(vram_map::HUD, VramRect::new(PAGE_X + u16::from(U) / 4, PAGE_Y + u16::from(V), w / 4, h), &blob[HEADER..pixels]);
    vram_map::put(vram_map::HUD, VramRect::new(CLUT.0, CLUT.1, 16, 1), &blob[pixels..pixels + 32]);
    // The fade's additive and subtractive CLUTs (an overworld map's last 64 bytes; none: the map waits for alpha 170).
    map.fades = false;
    if let Some(cluts) = blob.get(fade..fade + 64) {
        vram_map::put(vram_map::HUD, VramRect::new(FADE_ADD.0, FADE_ADD.1, 16, 1), &cluts[..32]);
        vram_map::put(vram_map::HUD, VramRect::new(FADE_SUB.0, FADE_SUB.1, 16, 1), &cluts[32..]);
        map.fades = true;
    }
    map.valid = true;
    // SAFETY: single-threaded.
    unsafe { LOADED = scene; }
    #[cfg(feature = "gatelock")]
    unsafe { crate::field::OOT_FIELD[3] = u32::from(scene); }
}

const BACKGROUND: u8 = 1 << crate::pause::DUNGEON_MAP;
const COMPASS: u8 = 1 << crate::pause::DUNGEON_COMPASS;

struct Dungeon {
    room: u8,
    layer: u8,
    side: u8,
    offsets: [[i16; 2]; 3],
}
static mut DUNGEON: Dungeon = Dungeon { room: 0, layer: 0, side: 0, offsets: [[0; 2]; 3] };

/// Strip the extractor's DMAP prefix before the normal PSXT upload. Both the
/// startup and door streams use this path. The texture table decides upload order.
#[inline(never)]
#[optimize(size)]
pub fn room_texture(blob: &[u8]) -> &[u8] {
    if blob.len() < 68 || &blob[..4] != b"DMAP" {
        return blob;
    }
    let (room, id, w, h) = (blob[4], blob[5], blob[6], blob[7]);
    let lobby = matches!(room, 0 | 11);
    if !(if lobby { matches!(id, 0 | 11 | 12) && w == 64 } else { room <= 10 && id == room && matches!(w, 48 | 64 | 72) })
        || h != if id == 11 { 24 } else { w } {
        return &[];
    }
    let end = 68 + usize::from(w) * usize::from(h) / 2;
    let marked = matches!(id, 0 | 2 | 3 | 9 | 10);
    let Some(texture) = blob.get(end + if marked { 128 } else { 0 }..) else { return &[] };
    let (x, y) = match id { 11 => (992, 96), 12 => (1008, 32), _ => (992, 32) };
    vram_map::put(vram_map::HUD, VramRect::new(x, y, u16::from(w) / 4, u16::from(h)), &blob[68..end]);
    if marked {
        vram_map::put(vram_map::HUD, VramRect::new(1008, 96, 8, 8), &blob[end..end + 128]);
    }
    // SAFETY: single-threaded room upload, before capture. All records have
    // the same palette, scale and arrow shape but their offsets differ.
    unsafe {
        let d = &mut *core::ptr::addr_of_mut!(DUNGEON);
        let map = &mut *core::ptr::addr_of_mut!(MAP);
        d.room = room;
        d.layer = room;
        d.side = w;
        core::ptr::copy_nonoverlapping(blob.as_ptr().add(8), map.header.as_mut_ptr().cast::<u8>(), 28);
        d.offsets[id.saturating_sub(10) as usize] = [map.header[6], map.header[7]];
        if room == id {
            vram_map::put(vram_map::HUD, VramRect::new(CLUT.0, CLUT.1, 16, 1), &blob[36..68]);
        }
        LOADED = 0;
        map.valid = true;
    }
    texture
}

/// Directed rows in z_map_data.c, including the implicit zero destination.
fn layer(previous: u8, floor: u8) -> u8 {
    match (previous, floor) {
        (11 | 0, 3) => 12,
        (0 | 12, 4) => 11,
        (11, 5) => 0,
        _ => previous,
    }
}

/// The turn step of a facing: `(0x7FFF - rot) / 0x400`, 0..63 tenths of a radian.
#[inline(always)]
fn step(yaw: i16) -> i16 {
    ((0x7FFF - i32::from(yaw)) / 0x400) as i16
}

/// Capture this frame's minimap, drawn with the frame's overlay at the next present (none outside the scenes that have one).
/// Records the spawn on the first frame of a scene. `pos` is Link's position in Q8 units.
#[inline(never)]
pub fn capture(scene: SceneId, pos: &[i32; 3], yaw: i16, room: u8, items: u8, chest: u32, entered: u16) {
    // SAFETY: single-threaded.
    let v = unsafe { &mut *core::ptr::addr_of_mut!(VIEW) };
    v.entered = entered;
    let deku = scene == SceneId::DekuTree;
    // SAFETY: the room stream has finished and draw runs after capture.
    let d = unsafe { &mut *core::ptr::addr_of_mut!(DUNGEON) };
    v.shown = (matches!(scene, SceneId::Kokiri | SceneId::HyruleField | SceneId::LostWoods) || (deku && room == d.room))
        && scene.original_id() == loaded() && unsafe { MAP.valid };
    v.chest = chest;
    v.items = if deku { items } else { BACKGROUND | COMPASS };
    if !v.shown {
        // Returning from an interior to the same overworld scene is a new spawn.
        // A hidden HUD may skip draw entirely, leaving the previous map in telemetry.
        v.scene = None;
        #[cfg(any(feature = "scenecheck", feature = "gatelock"))]
        unsafe { OOT_MINIMAP = [0; 2]; }
        return;
    }
    let link = [(pos[0] >> 8) as i16, (pos[2] >> 8) as i16, step(yaw)];
    if deku {
        let next = layer(d.layer, crate::pause::deku_map::floor_at_q8(pos[1]));
        if next != d.layer {
            v.spawn = link;
            d.layer = next;
        }
        let [x, y] = d.offsets[next.saturating_sub(10) as usize];
        unsafe { MAP.header[6] = x; MAP.header[7] = y; }
    }
    if v.scene != Some(scene) {
        v.scene = Some(scene);
        v.spawn = link;
    }
    v.link = link;
}

/// One compass arrow at map x/z with turn step `k` (`Minimap_DrawCompassIcons`).
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
fn arrow(m: &[i16; 14], [x, z, k]: [i16; 3], rgb: (u8, u8, u8)) {
    // Screen centre: (160 + (offset x + x / scale x) / 10, 120 - (offset y - z / scale z) / 10), the overlay's ortho view.
    let cx = 160 * 10 + i32::from(m[6]) + i32::from(x) / i32::from(m[4]).max(1);
    let cy = 120 * 10 - i32::from(m[7]) + i32::from(z) / i32::from(m[5]).max(1);
    // k tenths of a radian as a binang (65536 / 20 pi = 1043.04 a step).
    let a = (i32::from(k) * 1043) as i16;
    let (s, c) = (crate::fixed::sin(a), crate::fixed::cos(a));
    let mut corners = [(0i16, 0i16); 3];
    for (i, corner) in corners.iter_mut().enumerate() {
        let (vx, vz) = (i32::from(m[8 + 2 * i]), i32::from(m[9 + 2 * i]));
        // Matrix_RotateY then Matrix_RotateX(-1.6): screen x = x cos + z sin, screen up = -x sin + z cos (Q8 x Q12).
        let sx = (vx * c + vz * s) >> 12;
        let sy = (vz * c - vx * s) >> 12;
        *corner = ((cx * 256 / 10 + sx + 128 >> 8) as i16, (cy * 256 / 10 - sy + 128 >> 8) as i16);
    }
    // The blended entry point with an opaque mode: the HUD's reticle already links it (no new resident code).
    gpu::draw_tri_flat_blended(corners, rgb.0, rgb.1, rgb.2, BlendMode::Opaque);
}

/// The overworld map's dungeon entrance icon once its dungeon was entered (infTable word 0x1A, set at Player_Init): its texels go
/// over the map's in VRAM the first frame the flag allows it. The map's own upload takes them away again.
/// From `draw`, before the map's tiles go to the GPU. Resident: the HUD image's room is what the overworld runs short of.
#[inline(never)]
#[optimize(size)]
fn sync_entrance(entered: u16) {
    // SAFETY: single-threaded; `put` writes `MAP` only at a kit load.
    let map = unsafe { &mut *core::ptr::addr_of_mut!(MAP) };
    let [x, y, w, h] = map.entrance_rect;
    if w != 0 && !map.entrance_up && map.valid && loaded() != 0 && (map.entrance_flag == 0xFFFF || entered >> (map.entrance_flag & 15) & 1 != 0) {
        vram_map::put(vram_map::HUD, VramRect::new(x, y, w, h), &map.entrance[..usize::from(w) * 2 * usize::from(h)]);
        map.entrance_up = true;
    }
}

/// What the last frame drew: 1 map | 2 arrows | `minimapAlpha` << 8; Link's arrow centre x << 16 | y (journeys).
#[cfg(any(feature = "scenecheck", feature = "gatelock"))]
#[no_mangle]
pub static mut OOT_MINIMAP: [u32; 2] = [0; 2];

/// Whether [`draw`] at `alpha` draws anything (the map, and the arrows with it).
pub fn draws(alpha: u8) -> bool {
    // SAFETY: single-threaded; as `draw`.
    let (map, v) = unsafe { (&*core::ptr::addr_of!(MAP), &*core::ptr::addr_of!(VIEW)) };
    v.shown && map.valid && alpha >= if map.fades { 1 } else { 85 } && unsafe { !DISABLED }
        && (v.items & BACKGROUND != 0 || (v.items & COMPASS != 0 && (alpha >= 170 || loaded() == 0)))
}

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
fn tile(x: i16, y: i16, u: u8, v: u8, w: u8, h: u8, material: TextureMaterial) {
    tile_tinted(x, y, u, v, w, h, material, 128);
}

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
fn tile_tinted(x: i16, y: i16, u: u8, v: u8, w: u8, h: u8, material: TextureMaterial, k: u8) {
    let (r, b) = (x + i16::from(w), y + i16::from(h));
    let (s, t) = (u + (w - 1), v + (h - 1));
    gpu::draw_quad_textured_gouraud_material([(x, y), (r, y), (x, b), (r, b)],
        [(u, v), (s, v), (u, t), (s, t)], [(k, k, k); 4], material);
}

/// Map and compass are independent pickups.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
pub fn draw(alpha: u8) {
    // SAFETY: single-threaded; no reference to `MAP` or `VIEW` is held across this call.
    sync_entrance(unsafe { VIEW.entered });
    // SAFETY: single-threaded; `MAP` is written once by `init`, `VIEW` by `capture` between draws.
    let (map, v) = unsafe { (&*core::ptr::addr_of!(MAP), &*core::ptr::addr_of!(VIEW)) };
    if !v.shown {
        return;
    }
    // SAFETY: single-threaded.
    let shown = draws(alpha);
    let background = v.items & BACKGROUND != 0;
    let arrows = v.items & COMPASS != 0 && alpha >= 170;
    #[cfg(any(feature = "scenecheck", feature = "gatelock"))]
    unsafe {
        let m = &map.header;
        let cx = (1600 + i32::from(m[6]) + i32::from(v.link[0]) / i32::from(m[4]).max(1)) / 10;
        let cy = (1200 - i32::from(m[7]) + i32::from(v.link[1]) / i32::from(m[5]).max(1)) / 10;
        OOT_MINIMAP = [if shown { u32::from(background) | u32::from(arrows) << 1 | u32::from(alpha) << 8 } else { 0 }, (cx as u32) << 16 | cy as u32];
    }
    if !shown {
        return;
    }
    let m = &map.header;
    if background && loaded() == 0 {
        let d = unsafe { &*core::ptr::addr_of!(DUNGEON) };
        if d.layer == 11 {
            tile(236, 161, U, V, 64, 24, MATERIAL);
            tile(236, 185, U, 96, 64, 24, MATERIAL);
            tile(236, 209, 192, 80, 64, 16, MATERIAL);
        } else {
            let side = i16::from(d.side);
            tile(300 - side, 225 - side, if d.layer == 12 { 192 } else { U }, V, d.side, d.side, MATERIAL);
        }
    } else if background {
        for &[x, y, r, b] in &map.spans[..usize::from(map.count)] {
            let (sx, sy) = (m[0] + i16::from(x), m[1] + i16::from(y));
            if alpha >= 170 {
                tile(sx, sy, U + x, V + y, r - x, b - y, MATERIAL);
            } else {
                // The fade: `B + a (C - FLOOR)` as an additive and a subtractive pass at the tint a (128 is 1.0).
                let k = alpha >> 1;
                tile_tinted(sx, sy, U + x, V + y, r - x, b - y, FADE_ADD_MATERIAL, k);
                tile_tinted(sx, sy, U + x, V + y, r - x, b - y, FADE_SUB_MATERIAL, k);
            }
        }
    }
    if loaded() == 0 && v.items & COMPASS != 0 {
        // z_map_mark_data.c, Deku Tree. The boss has no chest flag.
        const MARKS: [(u8, u8, u8, u8); 7] = [
            (0, 3, 71, 50), (2, 1, 64, 62), (2, 5, 71, 69), (3, 4, 76, 37),
            (9, 255, 50, 23), (10, 2, 46, 50), (10, 6, 58, 60),
        ];
        const ICON: TextureMaterial = TextureMaterial::new(0, TexturePage::new(PAGE_X, PAGE_Y, TextureDepth::Bit15).uv_word(0));
        for (id, flag, x, y) in MARKS {
            if id == unsafe { DUNGEON.layer } && (flag == 255 || v.chest & (1 << flag) == 0) {
                tile(204 + i16::from(x), 140 + i16::from(y), 48, 96, 8, 8, ICON);
            }
        }
    }
    if arrows {
        arrow(m, v.link, (200, 255, 0));
        arrow(m, v.spawn, (200, 0, 0));
    }
}
