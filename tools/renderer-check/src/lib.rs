#![feature(optimize_attribute)]
//! Host checks against the shipping parser and extracted packet methods.
#[path = "../../../game/src/prm.rs"]
#[rustfmt::skip]
pub mod prm;
#[cfg(test)]
#[path = "../../../game/src/wide_uv.rs"]
#[rustfmt::skip]
mod wide_uv;
#[path = "../../../game/src/skm_material.rs"]
#[rustfmt::skip]
pub mod skm_material;
#[path = "../../../game/src/skeleton.rs"]
#[rustfmt::skip]
pub mod skeleton;
#[cfg(test)]
#[path = "../../../game/src/skeleton_depth.rs"]
mod skeleton_depth;
#[cfg(test)]
mod skm_parser;
// Copy declarations/methods from the current source during the host build so
// tests exercise the shipping implementation without importing PSX uploads.
#[cfg(feature = "recovery")]
include!(concat!(env!("OUT_DIR"), "/tex_slot.rs"));
#[cfg(all(test,feature = "recovery"))]
include!(concat!(env!("OUT_DIR"), "/sk_color.rs"));
#[cfg(all(test, feature = "recovery"))]
include!(concat!(env!("OUT_DIR"), "/sk_pose_range.rs"));
#[cfg(all(test, feature = "recovery"))]
mod native_words;
#[cfg(all(test, feature = "recovery"))]
mod packet_words;
#[cfg(all(test, feature = "recovery"))]
mod sk_runs;

#[cfg(feature = "recovery")]
#[test]
fn actual_scratch_entry_guard_bounds_the_limb_range() {
    assert!(!sk_pose_range_ok(0, 0));
    assert!(!sk_pose_range_ok(0, 1));
    assert!(!sk_pose_range_ok(1, 0));
    assert!(!sk_pose_range_ok(15, 16));
    assert!(!sk_pose_range_ok(16, 15));
    assert!(sk_pose_range_ok(1, 1));
    assert!(sk_pose_range_ok(32, 32));
    assert!(!sk_pose_range_ok(33, 33));
    assert!(!sk_pose_range_ok(255, 255));
}

#[cfg(all(test, feature = "recovery"))]
mod flat_dispatch {
    use super::{pack_vertex, sk_xy, SkVert};
    use psx_gpu::prim::TriGouraud;
    use std::cell::Cell;

    static mut SKEL_LIT: bool = false;
    static mut SKEL_TINT: (u8, u8, u8) = (128, 128, 128);
    struct LimbScratch { llm: [usize; 32] }
    struct DrawScratch { skeleton: LimbScratch }
    static mut MV_SCRATCH: DrawScratch = DrawScratch { skeleton: LimbScratch { llm: [0; 32] } };
    thread_local! {
        static MATRIX: Cell<Option<usize>> = const { Cell::new(None) };
        static NORMALS: Cell<Option<[u32; 2]>> = const { Cell::new(None) };
    }
    mod scene {
        pub fn load_light_matrix(matrix: &usize) {
            super::MATRIX.with(|m| m.set(Some(*matrix)));
        }
    }
    fn light_one(xy: u32, z: u32) -> u32 {
        NORMALS.with(|n| n.set(Some([xy, z])));
        0xA1C0_FFEE
    }
    include!(concat!(env!("OUT_DIR"), "/sk_flat_shade.rs"));
    include!(concat!(env!("OUT_DIR"), "/sk_shaded_flat.rs"));

    #[test]
    fn actual_flat_helper_selects_authored_or_flagged_flex_lighting() {
        use crate::skeleton::{Color, LimbMesh, Pos, UNLIT};
        let colors = [[0x7F, 1, 0x81, 0], [1, 3, 5, 0xFF], [0x1F, 0x1B, 0x17, 0]];
        let word = |k: usize| u32::from_le_bytes(colors[k]) & 0x00FF_FFFF;
        let col = colors.map(|[r, g, b, a]| Color { r, g, b, a });
        let pos = [UNLIT, 4095, -4096].map(|nz| Pos { x: 9, y: 9, z: 9, nz });
        let nxy = [[0i16, 0], [-4064, 33], [17, -1]];
        let mesh = LimbMesh { pos: &pos, col: &col, uv: &[], tris: &[], mtx: &[2, 7, 31], nxy: &nxy, next: 0 };
        unsafe {
            MV_SCRATCH.skeleton.llm = core::array::from_fn(|m| m);
            for lit in [false, true] {
                SKEL_LIT = lit;
                for k in 0..3 {
                    MATRIX.with(|m| m.set(None));
                    NORMALS.with(|n| n.set(None));
                    let got = sk_flat_shade(&mesh, k);
                    if lit && k != 0 {
                        assert_eq!(got, 0x00C0_FFEE);
                        MATRIX.with(|m| assert_eq!(m.get(), Some(mesh.mtx[k] as usize)));
                        let [x, y] = nxy[k].map(|v| u32::from(v as u16));
                        NORMALS.with(|n| assert_eq!(n.get(), Some([x | y << 16, u32::from(pos[k].nz as u16)])));
                    } else {
                        assert_eq!(got, word(k));
                        MATRIX.with(|m| assert_eq!(m.get(), None));
                        NORMALS.with(|n| assert_eq!(n.get(), None));
                    }
                }
            }

            // Exercise the actual packet helper on all shipping flat
            // faces. Coordinates are a bounded synthetic projection fixture,
            // not a claim about the retail camera or GTE projection.
            SKEL_LIT = false;
            let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"),
                "/../../data/actors/ganondorf_horse.skm")).unwrap();
            let skm = crate::skeleton::Skm::new(&bytes).unwrap();
            let mut count = 0;
            let mut words = String::new();
            let mut block = 0;
            for limb in 0..skm.num_limbs as usize {
                let mesh = skm.limb_mesh_at(limb, block);
                block = mesh.next;
                for tri in mesh.tris {
                    let material = skm.materials()[(tri.tex_id & 127) as usize];
                    if material >> 24 != 1 { continue; }
                    let x = 4 + (count % 5) * 64;
                    let y = 4 + (count / 5) * 60;
                    let positions = [(x, y), (x + 48, y + 50), (x + 52, y)];
                    let mut sv = vec![SkVert { xy: 0, col: 0 }; mesh.col.len()];
                    for (k, (sx, sy)) in [tri.v0, tri.v1, tri.v2].into_iter()
                        .zip(positions) {
                        sv[k as usize].xy = pack_vertex(sx, sy);
                    }
                    let tw = u32::from_le_bytes([tri.v0, tri.v1, tri.v2, tri.tex_id]);
                    let packet = sk_shaded_flat(&sv, &mesh, tw, material);
                    assert_eq!(packet.tag, 0);
                    assert_eq!([packet.v0, packet.v1, packet.v2].map(sk_xy), positions);
                    assert_eq!(packet.color0_cmd >> 24, 0x30);
                    for (k, word) in [tri.v0, tri.v1, tri.v2].into_iter()
                        .zip([packet.color0_cmd, packet.color1, packet.color2]) {
                        let c = mesh.col[k as usize];
                        let expected = [c.r, c.g, c.b].into_iter().enumerate()
                            .fold(0u32, |out, (channel, shade)| {
                                out | ((shade as u32 * ((material >> (channel * 8)) & 255)
                                    / 255) << (channel * 8))
                            });
                        assert_eq!(word & 0x00FF_FFFF, expected);
                    }
                    for word in [packet.color0_cmd, packet.v0, packet.color1,
                        packet.v1, packet.color2, packet.v2] {
                        words.push_str(&format!("{word:08x}\n"));
                    }
                    count += 1;
                }
            }
            assert_eq!(count, 19);
            if let Some(path) = std::env::var_os("OOT_FLAT_FIXTURE_WORDS") {
                std::fs::write(path, words).unwrap();
            }
        }
    }
}

#[cfg(feature = "recovery")]
#[test]
fn actual_textured_vertex_cache_keeps_original_rounding() {
    assert_eq!(core::mem::size_of::<SkVert>(),8);
    let p=Projected {sx:-1022,sy:1022,sz:20};
    for s in 0..=255u32 { for t in 0..=255u8 {
        let shade=s | (s<<8) | (s<<16);
        let tint=(t,t,t); let neutral=t==128;
        let cached=sk_vert(&p,shade,tint,neutral);
        assert_eq!(skm_material::packet_color(shade,tint),cached.col);
        assert_eq!(sk_xy(cached.xy), (p.sx, p.sy));
        assert!(!sk_any_bad(cached.xy, cached.xy, cached.xy));
    } }
}

#[cfg(all(test, feature = "recovery"))]
#[path = "../../../game/src/room_color.rs"]
mod room_color;

#[cfg(feature = "recovery")]
#[test]
fn projected_vertices_reject_clamps_and_keep_full_depth() {
    let depth = [20u16, 65535, 65534];
    // SAFETY: all three indices address initialized entries of depth.
    assert_eq!(unsafe { sk_sz_sum(depth.as_ptr(), 0, 1, 2) }, 20 + 65535 + 65534);
    for sx in [-1023, -1022, 0, 1022, 1023] {
        for sy in [-1023, -1022, 0, 1022, 1023] {
            for sz in [0, 1, 65535] {
                let p = Projected { sx, sy, sz };
                let xy = sk_vert(&p, 0, (128, 128, 128), true).xy;
                let bad = sz == 0 || sx.abs() > 1022 || sy.abs() > 1022;
                assert_eq!(sk_any_bad(xy, 0, 0), bad);
                assert_eq!(sk_any_bad(0, xy, 0), bad);
                assert_eq!(sk_any_bad(0, 0, xy), bad);
                if !bad { assert_eq!(sk_xy(xy), (sx, sy)); }
            }
        }
    }
}

#[test]
fn legacy_and_current_headers_decode_triangle_bytes() {
    #[repr(align(4))]
    struct Blob([u8; 88]);
    let mut b = Blob([0; 88]);
    b.0[..4].copy_from_slice(b"PRM\x04");
    b.0[4..6].copy_from_slice(&1u16.to_le_bytes());
    b.0[6..8].copy_from_slice(&3u16.to_le_bytes());
    b.0[8..10].copy_from_slice(&1u16.to_le_bytes());
    b.0[12..16].copy_from_slice(&36u32.to_le_bytes());
    b.0[16..20].copy_from_slice(&88u32.to_le_bytes());
    b.0[28..30].copy_from_slice(&3u16.to_le_bytes());
    b.0[30..32].copy_from_slice(&1u16.to_le_bytes());
    b.0[80..88].copy_from_slice(&[0, 1, 2, 7, 0x34, 41, 67, 93]);
    for version in [3, 4] {
        b.0[3] = version;
        let p = prm::Prm::new(&b.0).unwrap();
        let t = &p.triangles(&p.chunks()[0])[0];
        assert_eq!([t.v0, t.v1, t.v2, t.tex_id, t.flags, t.prim_r, t.prim_g, t.prim_b],
                   [0, 1, 2, 7, 0x34, 41, 67, 93]);
    }
}

#[cfg(all(test, feature = "recovery"))]
mod vertex;

#[cfg(all(test, feature = "recovery"))]
#[path = "../../../game/src/room_projection.rs"]
mod room_projection;
#[cfg(all(test, feature = "recovery"))]
use room_projection::any_bad as sk_any_bad;

#[cfg(all(test, feature = "recovery"))]
mod single_normal {
    include!(concat!(env!("OUT_DIR"), "/sk_light.rs"));
    use psx_gte::host;

    #[test]
    fn single_normal_matches_first_nct_lane_for_every_packed_axis() {
        // Include asymmetric light matrices, a coloured background and a
        // different code byte each time. Exercise saturation and back faces.
        host::reset();
        let mut state = 0xCAFE_BABEu32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state
        };
        let mut varying = false;
        for _ in 0..64 {
            for r in 8..=12 { host::write_control(r, (next() & 0x1fff_1fff).wrapping_sub(0x1000_1000)); }
            for r in 13..=15 { host::write_control(r, next() & 0x3ff); }
            for r in 16..=20 { host::write_control(r, next() & 0x7ff0_7ff0); }
            let mut prior = None;
            for k in 0..256 {
                let n = (k | (((k * 43) & 255) << 8) | (((k * 73) & 255) << 16)) | 0x0100_0000;
                host::write_data(6, next());
                let xy = nrm_q12(n, 0) | (nrm_q12(n, 8) << 16);
                let a = light_one(xy, nrm_q12(n, 16));
                let b = unsafe { light_three(n, 0, 0) }[0];
                assert_eq!(a, b, "packed normal {n:08x}");
                varying |= prior.is_some_and(|p| p != (a & 0x00ff_ffff));
                prior = Some(a & 0x00ff_ffff);
            }
        }
        assert!(varying);
    }
}

#[cfg(test)]
#[path = "../../../game/src/room_depth.rs"]
mod room_depth;

#[cfg(test)]
mod fixed {
    pub use psx_math::int32::isqrt_u32;
}

#[cfg(test)]
#[path = "../../../game/src/room_lights.rs"]
mod room_lights;

/// The GTE's product in integers, for the test below.
#[cfg(test)]
fn product(l: &psx_gte::math::Mat3I16, m: &psx_gte::math::Mat3I16) -> psx_gte::math::Mat3I16 {
    let cell = |r: usize, c: usize| (0..3).map(|k| i32::from(l.m[r][k]) * i32::from(m.m[k][c])).sum::<i32>() >> 12;
    psx_gte::math::Mat3I16 { m: core::array::from_fn(|r| core::array::from_fn(|c| i16::try_from(cell(r, c)).unwrap())) }
}

/// Against F3DEX2's `normalize(transpose(M) * L)` in floating point.
#[test]
fn lights_turn_into_the_models_space() {
    use psx_gte::math::Mat3I16;
    let rig = Mat3I16 { m: [[2365, 2365, 2365], [-3277, 0, 2458], [0; 3]] };
    let check = |m: &Mat3I16, tolerance: f64| {
        let mut got = product(&rig, &room_lights::raise(m));
        room_lights::unit(&mut got);
        for row in 0..2 {
            let l = rig.m[row].map(f64::from);
            let d: [f64; 3] = core::array::from_fn(|c| (0..3).map(|k| l[k] * f64::from(m.m[k][c])).sum());
            let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
            for (g, e) in got.m[row].iter().zip(d) {
                assert!((f64::from(*g) - e * 4096.0 / len).abs() <= tolerance, "{m:?} row {row}: {got:?} against {d:?}");
            }
        }
        assert_eq!(got.m[2], [0; 3]);
    };
    for angle in 0..256u16 {
        let yaw = Mat3I16::rotate_y(angle);
        // A turn alone keeps the length: the renderer takes the product as it is.
        let turned = product(&rig, &yaw);
        for (row, l) in turned.m[..2].iter().zip(rig.m) {
            let len = |v: &[i16; 3]| v.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
            assert!((len(row) - len(&l)).abs() < 6.0);
        }
        let model = yaw.mul(&Mat3I16::rotate_z(angle.wrapping_mul(7) & 255));
        check(&model, 8.0);
        // At a sign's 0.01, and unevenly as the regrowing grass.
        for scale in [[41, 41, 41], [1640, 410, 1640], [9830, 9830, 9830]] {
            let mut m = model;
            for row in &mut m.m {
                *row = core::array::from_fn(|c| ((i32::from(row[c]) * scale[c]) >> 12).clamp(-32768, 32767) as i16);
            }
            check(&m, 12.0);
            // The same model as its turn and an uneven scale apart; an even one needs only the turn.
            if scale[0] != scale[1] {
                let mut apart = product(&rig, &model);
                room_lights::stretch(&mut apart, &scale);
                let mut whole = product(&rig, &room_lights::raise(&m));
                room_lights::unit(&mut whole);
                for (a, w) in apart.m.as_flattened().iter().zip(whole.m.as_flattened()) {
                    assert!((a - w).abs() <= 16, "{scale:?}: {apart:?} against {whole:?}");
                }
            }
        }
    }
    assert_eq!(room_lights::raise(&Mat3I16 { m: [[0; 3]; 3] }).m, [[0; 3]; 3]);
}
