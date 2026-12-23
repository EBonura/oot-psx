//! Reference arithmetic from z_lights.c Lights_BindPoint. Check the words
//! actually sent to the GTE, including colour and signed-direction truncation.
use crate::room_point::sample;

#[test]
fn every_active_radius_matches_point_light_to_one_source_unit() {
    let mut seed = 15559_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for r in (10..=200).step_by(10).chain([255, 300, 75, 37, 18, 9, 4, 2, 1]) {
        let at = [203, -249, -58];
        for i in 0..4096 {
            let d = if i <= r {
                [i, 0, 0]
            } else {
                [0; 3].map(|_| (next() % (2 * r + 1) as u32) as i32 - r)
            };
            let light = [d[0] + at[0], d[1] + at[1], d[2] + at[2]];
            let rgb = [255, next() as u8, 0];
            let got = sample(&(light, r, (rgb[0], rgb[1], rgb[2])), at);
            let squared = d.iter().map(|v| v * v).sum::<i32>();
            if squared >= r * r {
                assert_eq!(got.peak(), 0);
                continue;
            }
            let distance = (squared as f32).sqrt();
            let scale = distance / r as f32;
            for j in 0..3 {
                let colour = (rgb[j] as f32 * (1.0 - scale * scale)) as i32;
                let signed = (d[j] as f32 * (120.0 / distance.max(1.0))) as i32;
                assert!((i32::from(got.colour[j]) - colour * 16).abs() <= 16);
                assert!((i32::from(got.direction[j]) - signed * 4096 / 127).abs() <= 33);
            }
            if i > 0 && i < r {
                assert_eq!(i32::from(got.direction[0]), 120 * 4096 / 127);
            }
        }
    }
    assert_eq!(sample(&([1; 3], 0, (255, 255, 255)), [1; 3]).peak(), 0);
}
