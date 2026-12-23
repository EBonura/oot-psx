//! Checks for the static room scratch used for consecutive chunks.
#![allow(dead_code)]
use crate::prm::{Tri, TRI_FLAT_COLOR, TRI_LIT, TRI_NO_SHADE};
include!(concat!(env!("OUT_DIR"), "/vertex.rs"));

#[test]
fn all_uv_values_and_block_bits_survive_reuse() {
    let mut m = EMPTY_MV;
    for block in 0..16u32 {
        for uv in 0..=u16::MAX {
            m.edge = 0xff;
            m.dx = -1;
            m.dy = 1;
            m.key = Key {
                lo: 0,
                hi: uv as u32,
            };
            mv_prepare(&mut m, 0xfffe_0001, (block << 16) | 0x8000, uv);
            assert_eq!((m.dx, m.dy, m.edge), (0, 0, 0));
            assert_eq!(m.p, [1, -2, i16::MIN]);
            assert_eq!(m.uv_word(), u32::from(uv));
            let u = u32::from(uv & 255) + (block & 3) * 256;
            let v = u32::from(uv >> 8) + (block >> 2) * 256;
            assert_eq!(m.texel(), u | v << 16);
            assert_eq!(m.uvq, (u * 16 + 8) | ((v * 16 + 8) << 16));
            assert_eq!(m.key.lo, NO_KEY.lo);
        }
    }
}

#[test]
fn no_real_material_can_hit_an_invalidated_vertex() {
    // White gives the maximum possible upper 24 bits. Exercise every flag combination.
    for flags in 0..=255 {
        for config in 0..8 {
            let t = Tri {
                v0: 0,
                v1: 1,
                v2: 2,
                tex_id: 255,
                flags,
                prim_r: 255,
                prim_g: 255,
                prim_b: 255,
            };
            let key = color_key(&t, config & 1 != 0, config & 2 != 0, config & 4 != 0);
            assert_ne!(key.lo, NO_KEY.lo);
        }
    }
}

#[test]
fn hot_word_matches_the_outcode_of_every_unsaturated_gte_pair() {
    for x in -1024..=1023i32 {
        for y in -1024..=1023i32 {
            let oc = outcode_xy(x, y) as u32;
            let wanted = 0xABCD | (oc & 3) << 18 | (oc & 12) << 24 | if oc & OC_GUARD as u32 != 0 { HV_GUARD } else { 0 };
            assert_eq!(hot_word(x as u16 as u32 | (y as u32) << 16, 0xABCD), wanted, "{x} {y}");
        }
    }
}

#[test]
fn depth_cue_is_the_fog_blend_for_every_colour_target_and_factor() {
    for target in 0..=255u32 {
        for reg in 21..=23 {
            psx_gte::host::write_control(reg, target << 4);
        }
        for c in (0..=255u32).step_by(3) {
            for f in 0..=256u32 {
                let [r, g, b] = [c, (c + 1).min(255), (c + 2).min(255)];
                let t = target as u8;
                let wanted = crate::room_color::fog_blend((r as u8, g as u8, b as u8), f as i32, (t, t, t));
                let got = cue(r | g << 8 | b << 16, f).to_le_bytes();
                assert_eq!((got[0], got[1], got[2]), wanted);
            }
        }
    }
}
