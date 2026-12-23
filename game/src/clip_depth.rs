//! Near-plane depth interpolation with a checked denominator.

/// Model-space interpolation parameter for a genuine front-to-behind edge.
/// `None` means both effective depths are on the same side after rounding.
#[inline]
pub fn crossing_q12(front_z: i32, behind_z: i32, near_z: i32) -> Option<i32> {
    let front_z = front_z.min(0xFFFF);
    let behind_z = behind_z.max(-0xFFFF);
    if front_z <= behind_z {
        None
    } else {
        Some((((front_z - near_z) << 12) / (front_z - behind_z)).clamp(0, 4096))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contradictory_guest_pair_selects_finite_endpoint() {
        // Guest repro at frame 627: front p=(241,209,0), effective z=10;
        // other p=(100,366,122), projected z=0 but unsafe transform z=122.
        // If it reaches the clipper with these contradictory depths, it must
        // select the finite front endpoint instead of dividing by zero.
        let front_p = [241, 209, 0];
        let other_p = [100, 366, 122];
        let selected = match crossing_q12(10, 122, 10) {
            Some(t) => [0, 1, 2].map(|i| front_p[i] + ((other_p[i] - front_p[i]) * t >> 12)),
            None => front_p,
        };
        assert_eq!(selected, front_p);
    }

    #[test]
    fn real_crossing_remains_on_the_near_plane() {
        assert_eq!(crossing_q12(30, -10, 10), Some(2048));
    }
}
