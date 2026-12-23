//! Exercise the guest capture and draw code with a recording GPU.
#![feature(optimize_attribute)]
#![allow(dead_code, unexpected_cfgs)]
extern crate self as psx_gpu;
extern crate self as psx_vram;
use oot_pause_check::pause;
#[path = "../../../game/src/minimap.rs"]
mod minimap;

mod scene_runtime {
    #[derive(Clone, Copy, PartialEq)]
    pub enum SceneId {
        DekuTree = 0,
        DekuBoss = 17,
        Kokiri = 85,
        HyruleField = 81,
        LostWoods = 91,
    }
    impl SceneId {
        pub fn original_id(self) -> u8 {
            self as u8
        }
    }
}
mod fixed {
    pub fn sin(_: i16) -> i32 {
        0
    }
    pub fn cos(_: i16) -> i32 {
        4096
    }
}
pub mod material {
    pub enum BlendMode {
        Average,
        Add,
        Subtract,
        Opaque,
    }
    #[derive(Clone, Copy)]
    pub struct TextureMaterial;
    impl TextureMaterial {
        pub const fn new(_: u16, _: u16) -> Self {
            Self
        }
        pub const fn with_blend_mode(self, _: BlendMode) -> Self {
            self
        }
    }
}
pub enum TextureDepth {
    Bit4,
    Bit15,
}
pub struct TexturePage;
impl TexturePage {
    pub const fn new(_: u16, _: u16, _: TextureDepth) -> Self {
        Self
    }
    pub const fn uv_word(self, _: u16) -> u16 {
        0
    }
}
pub struct Clut;
impl Clut {
    pub const fn new(_: u16, _: u16) -> Self {
        Self
    }
    pub const fn uv_word(self) -> u16 {
        0
    }
}
pub struct VramRect(u16, u16, u16, u16);
impl VramRect {
    pub fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self(x, y, w, h)
    }
}
mod vram_map {
    use super::VramRect;
    pub const HUD: () = ();
    pub fn put(_: (), VramRect(x, y, w, h): VramRect, data: &[u8]) {
        assert_eq!(data.len(), usize::from(w * h) * 2);
        assert!(x >= 992 && x + w <= 1024 && y + h <= 128);
        assert!(x + w <= 1016 || y + h <= 96, "message icon overlap");
    }
}
type Point = (i16, i16);
#[derive(Debug, PartialEq, Copy, Clone)]
enum Draw {
    Quad(Point, (u8, u8), (u8, u8)),
    Arrow(Point),
}
static CALLS: std::sync::Mutex<Vec<Draw>> = std::sync::Mutex::new(Vec::new());
pub fn draw_quad_textured_gouraud_material(
    xy: [Point; 4],
    uv: [(u8, u8); 4],
    _: [(u8, u8, u8); 4],
    _: material::TextureMaterial,
) {
    CALLS.lock().unwrap().push(Draw::Quad(xy[0], uv[0], uv[3]));
}
pub fn draw_tri_flat_blended(xy: [Point; 3], _: u8, _: u8, _: u8, _: material::BlendMode) {
    CALLS.lock().unwrap().push(Draw::Arrow(xy[0]));
}

fn upload(room: u8, id: u8) {
    let h = if id == 11 { 24 } else { 64 };
    let mut b = b"DMAP".to_vec();
    b.extend([room, id, 64, h]);
    b.resize(
        68 + 32 * h as usize
            + if matches!(id, 0 | 2 | 3 | 9 | 10) {
                128
            } else {
                0
            },
        0,
    );
    b[16] = 3;
    b[18] = 3;
    b[20] = id * 10;
    b.extend(b"PSXT");
    assert_eq!(minimap::room_texture(&b), b"PSXT");
}

#[test]
fn deku_hud() {
    use scene_runtime::SceneId::*;
    use Draw::*;
    let frame = |room, y, items, opened, alpha| {
        // Vary x with height to distinguish the entrance arrow from Link.
        minimap::capture(DekuTree, &[y * 256, y * 256, 0], 0, room, items, opened, 0);
        minimap::draw(alpha);
        std::mem::take(&mut *CALLS.lock().unwrap())
    };
    assert!(frame(0, 0, 6, 0, 255).is_empty());
    for id in [12, 0, 11] {
        upload(0, id);
    }
    assert!(frame(0, 0, 0, 0, 255).is_empty());
    let low = Quad((236, 161), (128, 32), (191, 95));
    let high = Quad((236, 161), (192, 32), (255, 95));
    let middle = [
        Quad((236, 161), (128, 32), (191, 55)),
        Quad((236, 185), (128, 96), (191, 119)),
        Quad((236, 209), (192, 80), (255, 95)),
    ];
    assert_eq!(frame(0, 0, 4, 0, 255), [low]);
    assert_eq!(
        frame(0, 0, 2, 0, 169),
        [Quad((275, 190), (48, 96), (55, 103))]
    );
    assert_eq!(
        frame(0, 0, 2, 8, 170),
        [Arrow((160, 120)), Arrow((160, 120))]
    );
    assert_eq!(frame(0, 400, 4, 0, 255), middle);
    assert_eq!(
        frame(0, 800, 6, 0, 255),
        [high, Arrow((199, 120)), Arrow((199, 120))]
    );
    assert_eq!(
        frame(0, 0, 2, 0, 255),
        [Arrow((172, 120)), Arrow((199, 120))]
    );
    assert_eq!(frame(0, 0, 4, 0, 255), [high]);
    assert_eq!(frame(0, 400, 4, 0, 255), middle);
    assert_eq!(frame(0, 0, 4, 0, 255), [low]);
    assert_eq!(frame(0, 800, 4, 0, 255), [high]);
    minimap::toggle();
    assert!(frame(0, 800, 6, 0, 255).is_empty());
    minimap::toggle();
    for id in [11, 12, 0] {
        upload(11, id);
    }
    assert_eq!(frame(11, 400, 4, 0, 255), middle);
    for (room, flags) in [(2, 34u32), (3, 16), (10, 68)] {
        upload(room, room);
        assert_eq!(frame(room, 0, 2, 0, 100).len(), flags.count_ones() as usize);
        assert!(frame(room, 0, 2, flags, 100).is_empty());
    }
    upload(9, 9);
    assert_eq!(
        frame(9, 0, 2, u32::MAX, 100),
        [Quad((254, 163), (48, 96), (55, 103))]
    );
    assert!(frame(2, 0, 6, 0, 255).is_empty());
    minimap::capture(DekuBoss, &[0; 3], 0, 1, 6, 0, 0);
    assert!(!minimap::draws(255));
}
