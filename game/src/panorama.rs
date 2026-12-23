//! The VR boxes of the pre-rendered interiors (`SKYBOX_DRAW_256_*FACE`): 256 x 256 CI8 faces, each with its own original palette, drawn
//! around the eye as `Skybox_Draw` does, after the room's untextured proxy and with no depth compare. A view with camera setting
//! PREREND_PIVOT (a house entered, its bed in the sleep and wake-up beats) or PIVOT_SHOP_BROWSING (the shop's shelf) has no JPEG
//! background (`z_room.c` draws it only for PREREND_FIXED): what the player sees there is this box.
//!
//! The faces are z -126, x +126, z +126 and x -126, in that order. The Kokiri shop draws the first two, turned by rot.y 0.8; a house has
//! three or four, not turned. `upload` and `draw` live in the Hud owner (installed all play and with the opening beats), reached through its roots.

use psx_gpu::{self as gpu, material::TextureMaterial};
use psx_gte::{math::{Mat3I16, Vec3I16, Vec3I32}, scene};
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::loader;
use crate::scene_runtime::SceneId;
use crate::vram_map::{self, CUTSCENE, CUTSCENE_CLUTS, PANORAMA, PANORAMA_CLUTS};

const GRID: usize = 16;
/// A face's palettes and quad map, what stays in memory of it.
const FACE_BYTES: usize = 512 + GRID * GRID;
/// First VRAM column of the face pages (64 px of 16-bit words each: 256 4-bit texels). In play, X 640..895: the composites and the
/// 8-bit room band, unused by a room without textures.
pub const PLAY_X: u16 = 640;
/// In the opening beats, X 320..575 over the room texture band: the sleep beat keeps the house's picture right of it.
pub const OPENING_X: u16 = 320;
/// Palette rows (16 panels of 16 colours each) below the framebuffers.
const CLUT_X: u16 = 640;
const CLUT_Y: u16 = 500;

/// The palettes, then the quad maps, of every face of the loaded interior's box: its loader binds them, and [`clear`] ends them before
/// their memory goes. The pixels are in VRAM alone ([`upload`]).
static mut MAPS: &[u8] = &[];

/// The chunk of a scene's pixels (Makefile pack-assets): the shop's shelf and the five houses' pivot views.
pub const fn pixels(scene: SceneId) -> u32 {
    match scene {
        SceneId::LinkHome => 191,
        SceneId::KnowItAllHouse => 282,
        SceneId::TwinsHouse => 283,
        SceneId::MidoHouse => 284,
        SceneId::SariaHouse => 285,
        _ => 39,
    }
}

/// Take the box whose head is `blob` (`OSHP` version 5, two to four faces), what follows its background's picture; `None` when it is not one.
#[inline(never)]
#[optimize(size)]
pub fn bind(blob: &'static [u8]) -> Option<()> {
    let faces = usize::from(*blob.get(6)?);
    if !matches!(faces, 2..=4) || blob.len() != 8 + faces * FACE_BYTES || blob[..5] != *b"OSHP\x05" {
        return None;
    }
    // SAFETY: single-threaded.
    unsafe { MAPS = &blob[8..] };
    Some(())
}

/// Is an interior's box bound? Its faces then fill X 640..895 above row 256 in play, the composites' region too (`texanim`).
#[inline(always)]
pub fn bound() -> bool {
    // SAFETY: single-threaded.
    unsafe { !MAPS.is_empty() }
}

pub fn clear() {
    // SAFETY: single-threaded.
    unsafe { MAPS = &[] };
}

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
unsafe fn place(_: *mut (), _: usize, _: u32) -> Option<*mut u32> {
    None
}

/// Sector `index` of the pixels: 16 rows of face `index / 16`. `page_x` is the first face's column.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
#[optimize(size)]
unsafe fn take(page_x: *mut (), _: usize, index: u32, sector: &[u32], _: usize) -> bool {
    let page_x = *page_x.cast::<u16>();
    let owner = if page_x == OPENING_X { CUTSCENE } else { PANORAMA };
    let (face, rows) = (index as u16 / 16, index as u16 % 16 * 16);
    let bytes = core::slice::from_raw_parts(sector.as_ptr().cast(), sector.len() * 4);
    vram_map::put(owner, VramRect::new(page_x + face * 64, rows, 64, 16), bytes);
    true
}

/// The bound box into VRAM: its palettes, then its pixels (`chunk`) sector by sector from the disc, so they never take arena memory. A
/// read the drive refuses is asked for again until it comes (`loader::require`).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
#[optimize(size)]
pub fn upload(mut page_x: u16, chunk: u32) {
    // SAFETY: single-threaded.
    let maps = unsafe { MAPS };
    let faces = maps.len() / FACE_BYTES;
    let cluts = if page_x == OPENING_X { CUTSCENE_CLUTS } else {
        vram_map::lend(PANORAMA);
        vram_map::lend(PANORAMA_CLUTS);
        PANORAMA_CLUTS
    };
    vram_map::put(cluts, VramRect::new(CLUT_X, CLUT_Y, 256, faces as u16), &maps[..faces * 512]);
    let mut sink = loader::FnSink { ctx: core::ptr::addr_of_mut!(page_x).cast(), place, take };
    loader::require(true);
    let _ = loader::read_into(chunk, 1, &mut sink);
    loader::require(false);
}

/// Each face as 16 x 16 quads through the camera rotation only (the box is centred on the eye): the 253 x 249 texels the original samples.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
#[optimize(size)]
pub fn draw(view: &Mat3I16, page_x: u16) {
    // SAFETY: single-threaded.
    let maps = unsafe { MAPS };
    let faces = maps.len() / FACE_BYTES;
    scene::load_rotation(view);
    scene::load_translation(Vec3I32::new(0, 0, 0));
    let (sin, cos) = if faces == 2 { (crate::fixed::sin(8344), crate::fixed::cos(8344)) } else { (0, 4096) };
    let turned = #[inline(always)] |x: i32, z: i32| ((x * cos + z * sin) >> 12, (z * cos - x * sin) >> 12);
    for face in 0..faces {
        let on_face = #[inline(always)] |along: i32| match face {
            0 => turned(along, -126 * 16),
            1 => turned(126 * 16, along),
            2 => turned(-along, 126 * 16),
            _ => turned(-126 * 16, -along),
        };
        // A face whose middle is behind the eye is outside the picture.
        let (x, z) = on_face(0);
        if i32::from(view.m[2][0]) * x + i32::from(view.m[2][2]) * z < 0 {
            continue;
        }
        let tpage = TexturePage::new(page_x + face as u16 * 64, 0, TextureDepth::Bit4).uv_word(0);
        let panels = &maps[faces * 512 + face * GRID * GRID..][..GRID * GRID];
        // The vertices of the row above: a quad needs two rows, and each vertex is projected once.
        let mut above = [None; GRID + 1];
        for row in 0..=GRID {
            let y = 124 * 16 - 248 * 16 * row as i32 / GRID as i32;
            let mut line = [None; GRID + 1];
            for (column, vertex) in line.iter_mut().enumerate() {
                let (x, z) = on_face(-126 * 16 + 252 * 16 * column as i32 / GRID as i32);
                let p = scene::project_vertex(Vec3I16::new(x as i16, y as i16, z as i16));
                *vertex = (p.sz != 0 && p.sx.abs() < 1023 && p.sy.abs() < 1023).then_some((p.sx, p.sy));
            }
            for column in 0..if row == 0 { 0 } else { GRID } {
                let (Some(a), Some(b), Some(c), Some(d)) = (above[column], above[column + 1], line[column], line[column + 1]) else { continue };
                let screen = [a, b, c, d];
                if screen.iter().all(|p| p.0 < 0) || screen.iter().all(|p| p.0 > 319) || screen.iter().all(|p| p.1 < 0) || screen.iter().all(|p| p.1 > 239) {
                    continue;
                }
                let (u, v) = (|j: usize| (252 * j / GRID) as u8, |i: usize| (248 * i / GRID) as u8);
                // Each quad names one of the face's 16 palettes in the blob's quad map. Beside one of another palette it ends on its own last
                // texel: the GPU rounds to the nearest texel, so the last pixel of a magnified quad samples one further
                // (in its corner the diagonal quad's).
                let at = (row - 1) * GRID + column;
                let panel = u16::from(panels[at]);
                let other = |step: usize| u8::from(panels.get(at + step).is_some_and(|&p| u16::from(p) != panel));
                let (left, right) = (u(column), u(column + 1) - if column + 1 < GRID { other(1) | other(GRID + 1) } else { 0 });
                let (top, bottom) = (v(row - 1), v(row) - other(GRID));
                let uv = [(left, top), (right, top), (left, bottom), (right, bottom)];
                let material = TextureMaterial::new(Clut::new(CLUT_X + panel * 16, CLUT_Y + face as u16).uv_word(), tpage);
                gpu::draw_quad_textured_gouraud_material(screen, uv, [(128, 128, 128); 4], material);
            }
            above = line;
        }
    }
}
