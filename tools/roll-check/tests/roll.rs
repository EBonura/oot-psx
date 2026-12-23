//! `titlecam::apply_roll`: the spline's camera roll turns the level `look_at` view about its forward axis.
use oot_roll_check::cam_roll::apply_roll;

fn view() -> (psx_gte::math::Mat3I16, [i32; 3]) {
    // A level look-at along -Z turned 30 degrees about Y and pitched a little: an orthonormal, not axis aligned basis in Q12.
    let (c, s) = (3547i32, 2048i32);
    let mut m = psx_gte::math::Mat3I16::default();
    m.m = [[c as i16, 0, s as i16], [-(s * 410 >> 12) as i16, 4075, (c * 410 >> 12) as i16], [-(s * 4075 >> 12) as i16, -410, (c * 4075 >> 12) as i16]];
    (m, [120, -340, 5000])
}

#[test]
fn zero_roll_is_identity() {
    let (m, t) = view();
    let mut v = (m, t);
    apply_roll(&mut v, 0);
    assert_eq!(v.0.m, m.m);
    assert_eq!(v.1, t);
}

#[test]
fn quarter_turn_swaps_right_and_down() {
    let (m, t) = view();
    let mut v = (m, t);
    apply_roll(&mut v, 0x4000);
    for k in 0..3 {
        // right' = -down, down' = right (within one rounding step of the Q12 products)
        assert!((v.0.m[0][k] as i32 + m.m[1][k] as i32).abs() <= 2, "row 0 col {k}");
        assert!((v.0.m[1][k] as i32 - m.m[0][k] as i32).abs() <= 2, "row 1 col {k}");
        assert_eq!(v.0.m[2][k], m.m[2][k], "forward must not move");
    }
    assert!((v.1[0] + t[1]).abs() <= 2 && (v.1[1] - t[0]).abs() <= 2 && v.1[2] == t[2]);
}

#[test]
fn any_roll_keeps_the_view_orthonormal() {
    let (m, _) = view();
    let mut v = (m, [0, 0, 0]);
    apply_roll(&mut v, 0x1234);
    let dot = |a: &[i16; 3], b: &[i16; 3]| (0..3).map(|k| a[k] as i64 * b[k] as i64).sum::<i64>() >> 12;
    for (i, j, want) in [(0, 0, 4096), (1, 1, 4096), (2, 2, 4096), (0, 1, 0), (0, 2, 0), (1, 2, 0)] {
        let d = dot(&v.0.m[i], &v.0.m[j]);
        assert!((d - want).abs() < 40, "rows {i},{j}: {d}");
    }
}
