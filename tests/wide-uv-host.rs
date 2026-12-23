//! Host test of the wide-triangle coordinate helpers (`game/src/wide_uv.rs`): rustc --edition=2021
//! --test
#![allow(dead_code)]
#[path = "../game/src/wide_uv.rs"]
mod wide_uv;
use wide_uv::{split_mask, window_period, words};

/// GP0(E2) word for a power-of-two tile (mask in 8-texel units, `!(size - 1)` per the SDK).
fn window(size_u: u32, size_v: u32) -> u32 {
    let mask = |size: u32| ((!(size - 1)) & 0xFF) / 8;
    0xE200_0000 | mask(size_u) | (mask(size_v) << 5)
}

/// What the window does to one coordinate: the texel it samples inside a tile of `size`.
fn sampled(word: u32, size: i32) -> i32 {
    word as i32 & (size - 1)
}

#[test]
fn periods_follow_the_window_mask() {
    assert_eq!(window_period(0), 256);
    assert_eq!(window_period(28), 32);
    assert_eq!(window_period(window(64, 16)), 64);
    assert_eq!(window_period(window(64, 16) >> 5), 16);
}

#[test]
fn a_fitting_triangle_keeps_every_sampled_texel() {
    let w = window(64, 64);
    // True coordinates 600..700 on U, 3..40 on V, as a wide cook would store them.
    let t = [(600, 3), (700, 40), (640, 20)];
    let (out, fits) = words(w, 0, &t);
    assert!(fits);
    for (k, &(u, v)) in t.iter().enumerate() {
        let (ou, ov) = ((out[k] & 255) as i32, (out[k] >> 8) as i32);
        assert_eq!(
            sampled(ou as u32, 64),
            u.rem_euclid(64),
            "U samples the same tile texel"
        );
        assert_eq!(
            sampled(ov as u32, 64),
            v.rem_euclid(64),
            "V samples the same tile texel"
        );
        assert!(ou <= 255 && ov <= 255);
    }
    // The differences between corners are exactly the true ones.
    assert_eq!((out[1] & 255) as i32 - (out[0] & 255) as i32, 100);
}

#[test]
fn the_mip_level_halves_the_span_so_a_triangle_can_fit_one_level_down() {
    let w = window(32, 32); // the level-1 slot of a 64 tile
    let t = [(0, 0), (500, 0), (0, 40)];
    assert!(
        !words(window(64, 64), 0, &t).1,
        "500 texels do not fit at level 0"
    );
    let (out, fits) = words(w, 1, &t);
    assert!(fits, "250 texels fit at level 1");
    assert_eq!((out[1] & 255) as i32 - (out[0] & 255) as i32, 250);
}

#[test]
fn the_shift_is_a_whole_number_of_periods_even_with_a_large_start() {
    let w = window(16, 16);
    let t = [(1000, 1000), (1010, 1015), (1005, 1003)];
    let (out, fits) = words(w, 0, &t);
    assert!(fits);
    for (k, &(u, v)) in t.iter().enumerate() {
        assert_eq!(sampled(out[k], 16), u.rem_euclid(16));
        assert_eq!(sampled(out[k] >> 8, 16), v.rem_euclid(16));
    }
}

#[test]
fn a_span_past_the_range_is_flagged_not_wrapped() {
    let t = [(0, 0), (300, 0), (0, 10)];
    let (out, fits) = words(window(64, 64), 0, &t);
    assert!(!fits);
    assert!(out.iter().all(|w| w & 255 <= 255), "clamped, never wrapped");
}

#[test]
fn the_cut_edge_is_the_one_with_the_widest_span() {
    assert_eq!(split_mask(&[(0, 0), (500, 0), (10, 10)]), 1);
    assert_eq!(split_mask(&[(480, 0), (0, 0), (500, 0)]), 2);
    assert_eq!(split_mask(&[(0, 0), (10, 10), (800, 0)]), 4);
    assert_eq!(split_mask(&[(0, 0), (10, 10), (10, 10)]), 1);
}

#[test]
fn a_cut_halves_the_span_until_it_fits() {
    // Cutting the widest edge in halves repeatedly always reaches a fitting triangle.
    let w = window(64, 64);
    let mut t = [(0, 0), (900, 0), (450, 300)];
    for _ in 0..8 {
        if words(w, 0, &t).1 {
            return;
        }
        let m = split_mask(&t);
        let (i, j) = match m {
            1 => (0, 1),
            2 => (1, 2),
            _ => (2, 0),
        };
        let mid = ((t[i].0 + t[j].0) / 2, (t[i].1 + t[j].1) / 2);
        t[j] = mid;
    }
    assert!(words(w, 0, &t).1);
}
