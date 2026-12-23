use super::egg_pose::pose;

fn rotate(mut v: [f64; 3], angle: f64, i: usize, j: usize) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    (v[i], v[j]) = (v[i] * c - v[j] * s, v[i] * s + v[j] * c);
    v
}

#[test]
fn moving_egg_axes_and_offset_match_the_original_matrix_stack() {
    // Apply the individual EnGoma_Draw calls right to left to each basis vector
    // without using the rank-one simplification in the game.
    for i in 0..4096 {
        let yaw = (i * 269) as i16;
        let phase = i * 1317;
        let amount = i % 411;
        let pitch = i * 95;
        let stretch = [3072, 4096, 6144][i as usize % 3];
        let offset = (i % 21 - 10) * 150;
        let (m, d) = pose(yaw, phase, amount, stretch, offset << 12, pitch);
        let p = f64::from(phase) / 4096.0;
        let w = f64::from(stretch) / 4096.0;
        let a = 0.95 - f64::from(amount) / 4096.0;
        for col in 0..4 {
            let mut v = [0.0; 3];
            if col == 3 {
                v[1] = f64::from(offset);
            } else {
                v[col] = 4096.0;
                v = rotate(v, f64::from(pitch) / 4096.0, 1, 2);
            }
            v = rotate(v, -p * 0.15, 2, 0);
            v = rotate(v, -p * 0.10, 0, 1);
            v = [v[0] * a, v[1] * (2.0 - a), v[2] * a];
            v = rotate(v, p * 0.10, 0, 1);
            v = rotate(v, p * 0.15, 2, 0);
            v = [v[0] * w, v[1] / w, v[2] * w];
            v = rotate(v, f64::from(yaw) * std::f64::consts::PI / 32768.0, 2, 0);
            for r in 0..3 {
                let actual = if col == 3 { f64::from(d[r]) } else { f64::from(m.m[r][col]) };
                let error = (actual - v[r] * 0.01).abs();
                assert!(error <= if col == 3 { 1.05 } else { 0.62 }, "case {i}, row {r}, col {col}, error {error}");
            }
        }
    }
}
