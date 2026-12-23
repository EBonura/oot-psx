//! The per-chunk part of the room and actor ordering-table policy.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Order {
    Room = 0,
    Treasure,
    Nearest,
    Entity,
}

impl Order {
    #[inline(always)]
    pub fn standard(sort_far: bool) -> Self {
        if sort_far { Self::Room } else { Self::Entity }
    }

    #[inline(always)]
    pub fn is_room(self) -> bool {
        self != Self::Entity
    }

    /// Opaque scenery sorts by the far corner. Decals and translucent layers
    /// in the room use the nearest, so water stays in front of its bed.
    /// Treasure light can force nearest, or average its opaque triangles.
    #[inline(always)]
    pub fn depth(self, mode: u8, a: u32, b: u32, c: u32) -> u32 {
        if (self as u8 | mode) == 0 {
            a.max(b).max(c)
        } else if self.is_room() && (mode != 0 || self == Self::Nearest) {
            a.min(b).min(c)
        } else {
            (a + b + c) / 3
        }
    }
}

/// The GTE already saturates all three depths. Clipped and software
/// projections can exceed 16 bits and still require a per-corner cap.
#[inline(always)]
pub fn corners(a: i32, b: i32, c: i32) -> (u32, u32, u32) {
    if (a | b | c) as u32 <= 0xffff {
        (a as u32, b as u32, c as u32)
    } else {
        (a.min(0xffff) as u32, b.min(0xffff) as u32, c.min(0xffff) as u32)
    }
}

#[test]
fn every_depth_rule_matches_the_per_triangle_reference() {
    for far in [false, true] {
        for last in 0..=2 {
            let order = match (far, last) {
                (true, 1) => Order::Treasure,
                (true, 2) => Order::Nearest,
                _ => Order::standard(far),
            };
            assert_eq!(order.is_room(), far);
            for mode in 0..4 {
                let depths = [0, 1, 31, 63, 64, 255, 4096, 16384, 32767, 32768, 65534, 65535, 65536, i32::MAX];
                for a in depths {
                    for b in depths {
                        for c in depths {
                            let expected = [a, b, c].map(|z| z.min(65535) as u32);
                            let (p, q, r) = corners(a, b, c);
                            assert_eq!([p, q, r], expected);
                            let ref_z = if far && (mode != 0 || last == 2) {
                                *expected.iter().min().unwrap()
                            } else if far && last == 0 {
                                *expected.iter().max().unwrap()
                            } else {
                                expected.iter().sum::<u32>() / 3
                            };
                            assert_eq!(order.depth(mode, p, q, r), ref_z);
                        }
                    }
                }
            }
        }
    }
}
