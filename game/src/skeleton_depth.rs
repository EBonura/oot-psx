//! Skeleton ordering against terrain or a photographed foreground proxy.
pub const FOREGROUND_CAPACITY: usize = 768;

pub fn foreground_supported(total_triangles: usize) -> bool {
    total_triangles <= FOREGROUND_CAPACITY
}

#[cfg(test)]
#[inline(always)]
pub fn bucket(sum_z: u32, ot_len: usize, shift: u32, terrain_bias: bool) -> usize {
    let depth = (((sum_z / 3) * ot_len as u32) >> shift) as usize;
    depth.clamp(1, ot_len - 1)
        .saturating_sub(if terrain_bias { 2 } else { 0 })
        .max(1)
}

/// Three individually clamped unsigned GTE depths use at most 18 bits.
/// The low bits hold the packet index, the flat pool marker and a decal flag.
pub const SLOT_BITS: u32 = 14;
pub const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;
const _: () = assert!(3 * (u16::MAX as u32) <= u32::MAX >> SLOT_BITS);

#[inline(always)]
pub const fn sort_key(sum: u32, slot: usize) -> u32 {
    (sum << SLOT_BITS) | slot as u32
}

/// Deferred entity packets can have one extra step toward the viewer.
pub const DECAL: u16 = 1 << (SLOT_BITS - 1);

/// Reconstruct the slot for the original, unfolded depth. Nearest-first
/// order is computed independently from the exact pre-division sum.
#[inline(always)]
pub fn link_slot(key: u32, len: usize, shift: u32, bias: usize, floor: usize) -> usize {
    let depth = (((key >> SLOT_BITS) / 3) * len as u32) >> shift;
    let extra = ((key >> (SLOT_BITS - 1)) & 1) as usize;
    (depth as usize).min(len - 1).saturating_sub(bias + extra).max(floor)
}

/// Recover the exact bucket origin and shift without unpacking every depth.
/// Clear packet metadata at the origin, otherwise a smaller packet index at a
/// boundary can borrow from the depth. A full right shift discards every
/// other packet index, including the one on the upper bound.
#[inline(always)]
pub fn sort_range(low: u32, high: u32, buckets: u32) -> (u32, u32) {
    let base = low & !SLOT_MASK;
    let mut shift = SLOT_BITS;
    while ((high - base) >> shift) >= buckets {
        shift += 1;
    }
    (base, shift)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_counter_remains_in_front_of_keeper_lower_body() {
        // Original counter top, clipped by the production proxy path:
        // vertex depths 44/60/60, far-depth OT bucket 15. Actual keeper
        // lower-body triangles cover the same pixels at depths 62..68.
        let counter = (60 * 1024) >> 12;
        for depths in [[68, 65, 65], [65, 62, 63], [62, 65, 63]] {
            let sum = depths.into_iter().sum();
            assert!(bucket(sum, 1024, 12, false) >= counter);
            assert!(bucket(sum, 1024, 12, true) < counter);
        }
        // At equal depth bucket, the later-inserted skeleton is drawn
        // first and therefore remains underneath the room proxy.
        assert_eq!(bucket(65 + 62 + 63, 1024, 12, false), counter);
    }

    #[test]
    fn exterior_terrain_bias_and_near_clamp_are_preserved() {
        assert_eq!(bucket(3 * 66, 1024, 12, true), 14);
        assert_eq!(bucket(0, 1024, 12, true), 1);
        assert_eq!(bucket(0, 1024, 12, false), 1);
    }

    #[test]
    fn foreground_rejects_a_model_that_can_bypass_deferred_ordering() {
        assert!(foreground_supported(420));
        assert!(foreground_supported(768));
        assert!(!foreground_supported(769));
        assert!(!foreground_supported(usize::MAX));
    }
}

#[cfg(test)]
mod packed {
    use super::*;

    #[test]
    fn depth_buckets_ignore_slot_order_and_retain_extreme_sums() {
        let max = 3 * u16::MAX as u32;
        for z in 0..=max {
            for slot in [0usize, 1, 1023, 1024, SLOT_MASK as usize] {
                let entry = sort_key(z, slot);
                assert_eq!(entry >> SLOT_BITS, z);
                assert_eq!(entry & SLOT_MASK, slot as u32);
            }
            let min = max - z;
            let mut shift = 0;
            while (z >> shift) >= 128 {
                shift += 1;
            }
            let a = sort_key(min, 1023);
            let b = sort_key(max, 1);
            let (base, bits) = sort_range(a.min(b), a.max(b), 128);
            for depth in [min, min + z/2, max] {
                for slot in [0, 1, 1024] {
                    assert_eq!((sort_key(depth, slot) - base) >> bits, (depth - min) >> shift);
                }
            }
        }
    }
}

#[test]
fn deferred_slot_matches_early_ordering_at_every_depth() {
    for sum in 0..=3 * u32::from(u16::MAX) {
        for shift in 10..=16 {
            let base = bucket(sum, 1024, shift, false);
            for (reference, bias, floor) in [(0, 0, 1), (5119, 2, 1), (0x1f1f, 2, 719), (0x1fbf, 2, 1024), ((0x1fbf | DECAL) as usize, 2, 1)] {
                let expected = base.saturating_sub(usize::from(reference & 0x2000 != 0)).saturating_sub(bias).max(floor);
                let entry = sort_key(sum, reference);
                assert_eq!(entry & 0x1fff, (reference as u32) & 0x1fff);
                assert_eq!(link_slot(entry, 1024, shift, bias, floor), expected);
            }
        }
    }
}
