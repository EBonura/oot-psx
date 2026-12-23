//! Host differential tests for the no-float, no-64-bit-divide conversion.
//!
//! Each converted game module is included by path and compared with the verbatim
//! f32 / 64-bit module it replaced, kept under `oracle/` (copied from the git history, never
//! linked into the guest). `cargo test --release --manifest-path tools/fixed-check/Cargo.toml`.
#![allow(dead_code)]
#![feature(optimize_attribute)]
#[path = "../../../game/src/wdiv.rs"]
pub mod wdiv;
#[path = "../../../game/src/skm_material.rs"]
pub mod skm_material;
#[path = "../../../game/src/skeleton.rs"]
pub mod skeleton;
#[path = "../../../game/src/death_fx.rs"]
pub mod death_fx;
// As in items-check, effects have no SPU on the host.
pub mod sfx {
    pub fn play_id(_: u16) {}
}
#[path = "../../../game/src/actors/data.rs"]
pub mod actors;
#[path = "../../../game/src/fixed.rs"]
pub mod fixed;
#[path = "../../../game/src/titlecam.rs"]
pub mod titlecam;
#[path = "../../../game/src/cam_roll.rs"]
pub mod cam_roll;
#[path = "../../../game/src/prm.rs"]
pub mod prm;
#[path = "../../../game/src/item_hits.rs"] pub mod item_hits;
#[path = "../../../game/src/karebaba.rs"]
pub mod karebaba;
#[path = "../../../game/src/collectible.rs"]
pub mod collectible;
#[path = "../../../game/src/grass.rs"]
pub mod grass;
#[path = "../../../game/src/nf.rs"]
pub mod nf;
#[path = "../../../game/src/web_floor.rs"]
pub mod web_floor;
#[path = "../../../game/src/wonder.rs"]
pub mod wonder;

/// Stand-ins for the identity types the converted modules name. The fields are the real ones.
pub mod dyna_owners {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct ActorOwner {
        pub profile: u16,
        pub slot: u8,
        pub generation: u32,
    }
}
pub mod actor_owner {
    pub use super::dyna_owners::ActorOwner;
}
#[path = "../../../game/src/attention_math.rs"]
pub mod attention_math;
#[path = "../../../game/src/attention.rs"]
pub mod attention;
#[path = "../../../game/src/focus_math.rs"]
pub mod focus_math;
#[path = "../../../game/src/focus_camera.rs"]
pub mod focus_camera;
#[path = "../../../game/src/attention_reticle.rs"]
pub mod attention_reticle;
#[path = "../../../game/src/sword_collision.rs"]
pub mod sword_collision;
#[path = "../../../game/src/actors/chest_curve.rs"]
pub mod chest_curve;
#[path = "../../../game/src/actors/chest_light.rs"]
pub mod chest_light;

/// The f32 modules these replaced, verbatim from a790b54 with only their `crate::` paths retargeted
/// to `crate::oracle`. Host-test oracles; never linked into the guest.
#[allow(warnings)]
#[path = "../oracle/attention_math_f32.rs"]
pub mod o_attention_math;
#[allow(warnings)]
#[path = "../oracle/attention_f32.rs"]
pub mod o_attention;
#[allow(warnings)]
#[path = "../oracle/focus_math_f32.rs"]
pub mod o_focus_math;
#[allow(warnings)]
#[path = "../oracle/focus_camera_f32.rs"]
pub mod o_focus_camera;
#[allow(warnings)]
#[path = "../oracle/attention_reticle_f32.rs"]
pub mod o_attention_reticle;
#[allow(warnings)]
#[path = "../oracle/sword_collision_f32.rs"]
pub mod o_sword_collision;
#[allow(warnings)]
#[path = "../oracle/karebaba_f32.rs"]
pub mod o_karebaba;
#[allow(warnings)]
#[path = "../oracle/collectible_f32.rs"]
pub mod o_collectible;
#[allow(warnings)]
#[path = "../oracle/grass_f32.rs"]
pub mod o_grass;
#[allow(warnings)]
#[path = "../oracle/web_floor_f32.rs"]
pub mod o_web_floor;
#[allow(warnings)]
#[path = "../oracle/chest_curve_f32.rs"]
pub mod o_chest_curve;
#[allow(warnings)]
#[path = "../oracle/chest_light_f32.rs"]
pub mod o_chest_light;
pub mod oracle {
    pub use super::{actor_owner, actors, dyna_owners, fixed};
    pub use super::o_karebaba as karebaba;
    pub use super::o_collectible as collectible;
    pub use super::o_grass as grass;
    pub use super::o_attention_math as attention_math;
    pub use super::o_attention as attention;
    pub use super::o_focus_math as focus_math;
    pub use super::o_focus_camera as focus_camera;
    pub use super::o_attention_reticle as attention_reticle;
    pub use super::o_sword_collision as sword_collision;
    pub use super::o_chest_curve as chest_curve;
    pub use super::o_chest_light as chest_light;
}

#[cfg(test)]
mod cluster;


/// The 28 integer 64-bit divide sites OoT linked (`__divdi3`/`__udivdi3`), each as the original
/// expression against the 32-bit form that replaced it, over the ranges the game can reach.
#[cfg(test)]
mod divide_sites {
    use super::wdiv::{div_fit as div_fit_w, div_round_fit as div_round_fit_w, div_wrap as div_wrap_w};
    use psx_math::Wide;

    fn w(n: i64) -> Wide {
        Wide::from_parts((n >> 32) as i32, n as u32)
    }
    fn div_wrap(n: i64, d: i32) -> i32 {
        div_wrap_w(w(n), d)
    }
    fn div_fit(n: i64, d: i64) -> i32 {
        div_fit_w(w(n), w(d))
    }
    fn div_round_fit(n: i64, d: i64) -> i32 {
        div_round_fit_w(w(n), w(d))
    }
    use super::wdiv::mul_div as mul_div_i32;

    fn next(seed: &mut u64) -> i64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 16) as i64
    }
    fn range(seed: &mut u64, lo: i64, hi: i64) -> i32 {
        (lo + next(seed).rem_euclid(hi - lo + 1)) as i32
    }

    #[test]
    fn collision_background_vertex_transform() {
        let mut s = 1;
        for _ in 0..300_000 {
            let m = [range(&mut s, -4096, 4096), range(&mut s, -4096, 4096), range(&mut s, -4096, 4096)];
            let v = [range(&mut s, -32768, 32767), range(&mut s, -32768, 32767), range(&mut s, -32768, 32767)];
            let origin = range(&mut s, -8_000_000, 8_000_000);
            let sd = range(&mut s, 1, 1000);
            let want = i64::from(origin) + (0..3).map(|j| m[j] as i64 * v[j] as i64 * 256).sum::<i64>() / (4096 * i64::from(sd));
            let got = origin + div_wrap((0..3).map(|j| m[j] as i64 * v[j] as i64 * 256).sum::<i64>(), 4096 * sd);
            assert_eq!(i64::from(got), want);
        }
    }

    #[test]
    fn crawl_entry_and_root_motion() {
        let mut s = 2;
        for _ in 0..300_000 {
            let n = [range(&mut s, -32767, 32767), range(&mut s, -32767, 32767), range(&mut s, -32767, 32767)];
            let (px, py, pz) = (range(&mut s, -8_000_000, 8_000_000), range(&mut s, -8_000_000, 8_000_000), range(&mut s, -8_000_000, 8_000_000));
            let (cx, cz) = (range(&mut s, -8_000_000, 8_000_000), range(&mut s, -8_000_000, 8_000_000));
            let pdist = range(&mut s, -32768, 32767) as i16;
            let side_old = (((px - cx) as i64 * n[2] as i64 - (pz - cz) as i64 * n[0] as i64) / 32767) as i32;
            let side_new = div_wrap((px - cx) as i64 * n[2] as i64 - (pz - cz) as i64 * n[0] as i64, 32767);
            assert_eq!(side_old, side_new);
            let dist_old = ((px as i64 * n[0] as i64 + py as i64 * n[1] as i64 + pz as i64 * n[2] as i64) / 32767 + pdist as i64 * 256).abs() as i32;
            let along = div_wrap(px as i64 * n[0] as i64 + py as i64 * n[1] as i64 + pz as i64 * n[2] as i64, 32767);
            let dist_new = (along as i64 + pdist as i64 * 256).abs() as i32;
            assert_eq!(dist_old, dist_new);
            assert_eq!(cx + ((dist_old as i64 * n[0] as i64) / 32767) as i32, cx + mul_div_i32(dist_new, n[0], 32767));
            let (dx, dz) = (range(&mut s, -400_000, 400_000) as i64, range(&mut s, -400_000, 400_000) as i64);
            let (sin, cos) = (range(&mut s, -4096, 4096) as i64, range(&mut s, -4096, 4096) as i64);
            assert_eq!(((dx * cos + dz * sin) * 256 / (4096 * 100)) as i32, div_wrap((dx * cos + dz * sin) * 256, 4096 * 100));
            assert_eq!(((dz * cos - dx * sin) * 256 / 409600) as i32, div_wrap((dz * cos - dx * sin) * 256, 409600));
        }
    }

    #[test]
    fn grass_displacement() {
        let mut s = 3;
        for _ in 0..300_000 {
            let combined = range(&mut s, 1, 200 * 256);
            let dx = range(&mut s, -combined as i64, combined as i64);
            let dz = range(&mut s, -combined as i64, combined as i64);
            let distance = range(&mut s, 1, combined as i64);
            let overlap = combined - distance;
            assert_eq!((i64::from(dx) * i64::from(overlap) / i64::from(distance)) as i32, mul_div_i32(dx, overlap, distance));
            assert_eq!((i64::from(dz) * i64::from(overlap) / i64::from(distance)) as i32, mul_div_i32(dz, overlap, distance));
        }
    }

    #[test]
    fn proxy_screen_z_and_edge_lerp() {
        let mut s = 4;
        for _ in 0..500_000 {
            let a = range(&mut s, 1, 65535);
            let b = range(&mut s, 1, 65535);
            let den = range(&mut s, 1, 4096);
            let num = range(&mut s, 0, den as i64);
            let (n, d) = (num as i64, den as i64);
            let (za, zb) = (a as i64, b as i64);
            let denom = zb * (d - n) + za * n;
            if denom <= 0 {
                continue;
            }
            assert_eq!(((za * zb * d + denom / 2) / denom) as i32, div_fit(za * zb * d + denom / 2, denom));
            let (prev_y, cur_y) = (range(&mut s, -2000, 2000), range(&mut s, -2000, 2000));
            assert_eq!(prev_y + (((cur_y - prev_y) as i64 * num as i64) / den as i64) as i32, prev_y + mul_div_i32(cur_y - prev_y, num, den));
        }
    }

    #[test]
    fn skeleton_ratio_rounding() {
        let mut s = 5;
        for _ in 0..500_000 {
            let scale = range(&mut s, 1, 120);
            let denominator = range(&mut s, 1, 10_000);
            let numerator = range(&mut s, 1, 3_000_000);
            let dot = range(&mut s, -(1 << 30), 1 << 30);
            let d = i64::from(scale) * i64::from(denominator) << 12;
            let value = i64::from(dot) * i64::from(numerator);
            let want = if value >= 0 { (value + d / 2) / d } else { -((-value + d / 2) / d) } as i32;
            assert_eq!(div_round_fit(value, d), want);
        }
    }
}

#[cfg(test)]
mod nf_checks {
    use super::nf::*;

    #[test]
    fn atan2_binang_is_within_a_binang_and_a_half_of_the_exact_angle() {
        let mut worst = 0.0f64;
        let mut seed = 7u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as i64) as f64
        };
        for i in 0..400_000 {
            let scale = 1i64 << (i % 24);
            let x = ((next() as i64 % 2001 - 1000) * scale) as i32 / 8;
            let y = ((next() as i64 % 2001 - 1000) * scale) as i32 / 8;
            if x == 0 && y == 0 {
                continue;
            }
            let exact = (f64::from(y)).atan2(f64::from(x)) / (2.0 * core::f64::consts::PI) * 65536.0;
            let got = f64::from(atan2_binang(x, y));
            let mut d = (got - exact).rem_euclid(65536.0);
            if d > 32768.0 {
                d -= 65536.0;
            }
            worst = worst.max(d.abs());
        }
        assert!(worst < 1.5, "worst error {worst} binang");
    }

    #[test]
    fn atan2_binang_axes() {
        assert_eq!(atan2_binang(1, 0), 0);
        assert_eq!(atan2_binang(0, 1), 0x4000);
        assert_eq!(atan2_binang(-1, 0), i16::MIN);
        assert_eq!(atan2_binang(0, -1), -0x4000);
        assert_eq!(atan2_binang(5, 5), 0x2000);
    }

    #[test]
    fn degrees_and_binang_follow_the_decomp_macros() {
        // CAM_DEG_TO_BINANG: (s16)(deg * 182.04167f + .5f)
        for deg in [-180.0f32, -90.0, -10.0, -0.7, 0.0, 0.5, 5.0, 17.5, 45.0, 90.0, 179.9] {
            let want = ((deg * 182.04167 + 0.5) as i32) as i16;
            let got = deg_to_binang(S((deg * 4096.0) as i32));
            assert!((i32::from(got) - i32::from(want)).abs() <= 1, "{deg}: {got} vs {want}");
        }
        for a in [-32768i16, -12345, -1, 0, 1, 777, 0x4000, 32767] {
            let want = f32::from(a) * (360.0001525 / 65535.0);
            let got = binang_to_deg(a).0 as f32 / 4096.0;
            assert!((got - want).abs() < 0.001, "{a}: {got} vs {want}");
        }
    }

    #[test]
    fn sine_is_the_libultra_table() {
        for a in (-32768i32..32768).step_by(257) {
            let a = a as i16;
            let want = (f64::from(a) * core::f64::consts::PI / 32768.0).sin();
            let got = f64::from(sin_q15(a)) / 32767.0;
            assert!((got - want).abs() < 0.002, "{a}: {got} vs {want}");
        }
        assert_eq!(sin_q15(0), 0);
        assert_eq!(cos_q15(0), 32767);
    }
}

#[path = "../../../game/src/talk_math.rs"]
pub mod talk_math;
#[allow(warnings)]
#[path = "../oracle/cyl_line_f32.rs"]
pub mod o_cyl_line;

/// The talk camera's eye-line OC test against the original's float `Math3D_CylVsLineSeg`, over segments and cylinders
/// the talk camera meets (eye lines up to 300 units, the cylinders of the Kokiri Forest actors).
#[cfg(test)]
mod talk_line {
    use super::nf::W;
    use super::o_cyl_line::{cyl_vs_line_seg, Cylinder16};
    use super::talk_math::{segment_meets_cylinder, Cylinder};
    #[test]
    fn segment_meets_cylinder_matches_math3d() {
        let mut seed = 7u64;
        let mut next = |lo: i32, hi: i32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            lo + ((seed >> 24) % (hi - lo + 1) as u64) as i32
        };
        let shapes = [(12, 44, 0), (20, 46, 0), (20, 50, 5), (25, 60, 0), (21, 48, 0), (36, 46, 0)];
        let (mut checked, mut hits, mut disagree) = (0u32, 0u32, 0u32);
        for _ in 0..400_000 {
            let (radius, height, y_shift) = shapes[next(0, 5) as usize];
            let pos = [next(-60, 60), next(-10, 10), next(-60, 60)];
            // Q8 endpoints with fractional parts, as the camera produces them.
            let a = [next(-200 * 256, 200 * 256), next(-20 * 256, 90 * 256), next(-200 * 256, 200 * 256)];
            let b = [a[0] + next(-200 * 256, 200 * 256), a[1] + next(-80 * 256, 80 * 256), a[2] + next(-200 * 256, 200 * 256)];
            let f = |p: [i32; 3]| p.map(|v| v as f32 / 256.0);
            let original = Cylinder16 { radius, height, y_shift, pos: pos.map(|v| v as i16) };
            let want = cyl_vs_line_seg(&original, f(a), f(b));
            let got = segment_meets_cylinder(a.map(W), b.map(W), Cylinder { position: pos, radius, height, y_shift });
            checked += 1;
            hits += u32::from(want);
            disagree += u32::from(want != got);
        }
        // A disagreement is a grazing segment: the fixed form drops the endpoints' last four fraction bits.
        assert!(hits > 5_000, "too few hits to mean anything: {hits} of {checked}");
        assert!(disagree * 1000 <= checked, "{disagree} of {checked} differ ({hits} hits)");
        eprintln!("talk line: {disagree} of {checked} differ, {hits} hits");
    }
}
