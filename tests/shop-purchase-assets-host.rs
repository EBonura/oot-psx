#![allow(dead_code)]
#[path = "../tools/oot-extract/src/n64.rs"]
mod n64;
#[path = "../tools/oot-extract/src/rom.rs"]
mod rom;
#[path = "../tools/oot-extract/src/col.rs"]
mod cook_col;
#[path = "../game/src/prm.rs"]
mod prm;
#[path = "../tools/oot-extract/src/sky.rs"]
mod sky;
extern crate self as psx_gte;
pub mod math {
    #[derive(Clone, Copy)]
    pub struct Mat3I16 { pub m: [[i16; 3]; 3] }
    impl Mat3I16 {
        pub const IDENTITY: Self = Self { m: [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]] };
    }
}
mod fixed {
    pub fn cos(angle: i16) -> i32 { (f64::cos(f64::from(angle) * std::f64::consts::TAU / 65536.0) * 4096.0).round() as i32 }
    pub fn sin(angle: i16) -> i32 { (f64::sin(f64::from(angle) * std::f64::consts::TAU / 65536.0) * 4096.0).round() as i32 }
    pub fn isqrt(value: i32) -> i32 { f64::sqrt(f64::from(value)).floor() as i32 }
}
mod skeleton {
    pub fn rot_y16(angle: i16) -> crate::math::Mat3I16 {
        let (sin, cos) = (crate::fixed::sin(angle) as i16, crate::fixed::cos(angle) as i16);
        crate::math::Mat3I16 { m: [[cos, 0, sin], [0, 4096, 0], [-sin, 0, cos]] }
    }
}
#[path = "../game/src/shield_material.rs"]
mod shield_material;

#[test]
fn native_shop_panorama_preserves_both_drawn_faces_and_all_palette_colors() {
    let original = rom::Rom::load(std::path::Path::new(&std::env::var("OOT_MESSAGE_ROM").unwrap()),
        std::path::Path::new(&std::env::var("OOT_MESSAGE_SEGMENTS").unwrap())).unwrap();
    let pixels = original.file_by_name("vr_KSVR_static").unwrap();
    let palettes = original.file_by_name("vr_KSVR_pal_static").unwrap();
    let cooked = sky::extract_shop_panorama(&original).unwrap();
    assert_eq!(cooked.len(), 132104);
    assert_eq!(cooked, std::fs::read("data/scenes/kokiri_shop.oshp").unwrap());
    for face in 0..2 {
        let base = 8 + face * (512 + 65536);
        assert_eq!(&cooked[base + 512..base + 512 + 65536],
            &pixels[face * 65536..(face + 1) * 65536]);
        for entry in 0..256 {
            let offset = face * 512 + entry * 2;
            let rgba = u16::from_be_bytes([palettes[offset], palettes[offset + 1]]);
            let rgb = (rgba >> 11) | (((rgba >> 6) & 31) << 5) | (((rgba >> 1) & 31) << 10);
            let color = u16::from_le_bytes([cooked[base + entry * 2], cooked[base + entry * 2 + 1]]);
            assert_eq!(color, if rgb == 0 { 0x8000 } else { rgb });
        }
    }
}

#[test]
fn native_shop_viewpoint_preserves_fixed_camera_and_rejects_non_camera_records() {
    let rom_path = std::env::var("OOT_MESSAGE_ROM").unwrap();
    let segments = std::env::var("OOT_MESSAGE_SEGMENTS").unwrap();
    let original = rom::Rom::load(std::path::Path::new(&rom_path),
        std::path::Path::new(&segments)).unwrap();
    let mut scene = rom::Segments::new();
    scene.set(2, original.file_by_name("kokiri_shop_scene").unwrap());
    assert_eq!(cook_col::extract_bgcam(&scene).unwrap(),
        std::fs::read("data/scenes/kokiri_shop_scene.bgcam").unwrap());
    let browsing = cook_col::extract_viewpoint_camera(&scene, 1).unwrap();
    let words: Vec<_> = browsing.chunks_exact(2)
        .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]])).collect();
    assert_eq!(words, [0, 60, 40, 0, -32768, 0, -1, -1, -1, 0]);
    assert_eq!(browsing, std::fs::read("data/scenes/kokiri_shop_browsing.bgcam").unwrap());
    assert!(cook_col::extract_viewpoint_camera(&scene, 2).is_none());
    assert!(cook_col::extract_viewpoint_camera(&scene, 3).is_none());
    assert!(cook_col::extract_viewpoint_camera(&scene, usize::MAX).is_none());
}

#[test]
fn actual_shelf_and_shield_models_fit_the_existing_two_transient_atlas_slots() {
    for (path, texture_count) in [
        ("data/actors/deku_shield.prm", 4),
        ("data/actors/kokiri_shop_shelves.prm", 3),
    ] {
        let bytes = std::fs::read(path).unwrap();
        let model = prm::Prm::new(&bytes).unwrap();
        assert_eq!(model.num_textures, texture_count);
        assert_eq!(model.num_chunks, 1);
        for index in 0..texture_count {
            assert!(model.texture_blob(index as usize).is_some());
        }
    }
}

#[test]
fn actual_four_texture_shield_can_enter_presentation_without_a_fifth_slot() {
    let bytes = std::fs::read("data/actors/deku_shield.prm").unwrap();
    let model = prm::Prm::new(&bytes).unwrap();
    let ready = [true, true, true, true, false, false, false, false];
    assert!(shield_material::textures_ready(model.num_textures, ready.into_iter()));
    for missing in 0..usize::from(model.num_textures) {
        let mut slots = ready;
        slots[missing] = false;
        slots[4] = true;
        assert!(!shield_material::textures_ready(model.num_textures, slots.into_iter()));
    }
    assert!(!shield_material::textures_ready(5, [true; 8].into_iter()));
    assert!(!shield_material::textures_ready(model.num_textures, [true; 3].into_iter()));
}

#[test]
fn shield_lighting_normals_are_original_bytes_not_texture_average_tints() {
    let original = rom::Rom::load(std::path::Path::new(&std::env::var("OOT_MESSAGE_ROM").unwrap()),
        std::path::Path::new(&std::env::var("OOT_MESSAGE_SEGMENTS").unwrap())).unwrap();
    let native = original.file_by_name("object_gi_shield_1").unwrap();
    let cooked = std::fs::read("data/actors/deku_shield.prm").unwrap();
    assert_eq!(cooked[3], 5);
    let model = prm::Prm::new(&cooked).unwrap();
    let mut generated = 0;
    for chunk in model.chunks() {
        for (position, color) in model.positions(chunk).iter().zip(model.colors(chunk)) {
            assert!(native[0x400..0xa50].chunks_exact(16).any(|source| {
                let rd = |offset| i16::from_be_bytes([source[offset], source[offset + 1]]);
                [position.x, position.y, position.z] == [rd(0), rd(2), rd(4)]
                    && [color.r, color.g, color.b] == [source[12], source[13], source[14]]
            }));
            generated += usize::from(color.a == 2);
        }
    }
    assert!(generated > 0 && generated < model.num_verts as usize);
    // Existing formats keep ordinary alpha bytes; no reserved control is implied.
    let mut legacy = cooked.clone();
    legacy[3] = 4;
    assert!(prm::Prm::new(&legacy).is_some());
    legacy[3] = 6;
    assert!(prm::Prm::new(&legacy).is_none());
}
