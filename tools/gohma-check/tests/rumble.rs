//! Gohma's rumble against z_rumble.c.

/// Rumble_Request and Rumble_Override: `strength = sourceStrength - (dist * 255) / 1000` for `dist < 1000`, kept when above 0.
#[test]
fn the_rumble_fades_with_gohmas_distance() {
    for (dist, source, want) in [(0, 255, Some(255)), (0, 180, Some(180)), (400, 255, Some(153)), (400, 180, Some(78)), (705, 180, Some(1)), (706, 180, None), (999, 255, Some(1)), (1000, 255, None), (5000, 255, None)] {
        assert_eq!(oot_gohma_check::gohma::rumble_at(dist, source), want, "{dist} {source}");
    }
}
