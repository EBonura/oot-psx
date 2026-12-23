//! The pause portrait walks the packet pool from the high end. The frozen
//! left rectangle owns the low end until the next gameplay frame.
pub const HEIGHT: u16 = 240;
pub const RIGHT: u16 = 128;
pub const LEFT: u16 = 320 - RIGHT;
pub const LEFT_WORDS: usize = LEFT as usize * HEIGHT as usize / 2;
pub const RIGHT_WORDS: usize = RIGHT as usize * HEIGHT as usize / 2;
pub const PACKET_WORDS: usize = 11;
pub const PACKETS: usize = LEFT_WORDS.div_ceil(PACKET_WORDS);
pub const POOL: usize = 3072;
pub const PORTRAIT: usize = POOL - PACKETS;
const _: () = assert!(LEFT_WORDS + RIGHT_WORDS == 320 * 240 / 2);

/// The equipment page draws one child body, with the shield selected by
/// joint poses. A source triangle emits at most one textured packet even
/// with double-sided materials. Reject larger child meshes at pack time.
#[cfg(not(target_arch = "mips"))]
pub fn portrait_triangles(bytes: &[u8]) -> Option<usize> {
    if bytes.get(..4)? != b"SKM\x05" {
        return None;
    }
    let limbs = usize::from(*bytes.get(4)?);
    let descriptors = bytes.get(28..28 + 12 * limbs)?;
    let total = descriptors
        .chunks_exact(12)
        .map(|d| usize::from(u16::from_le_bytes([d[10], d[11]])))
        .sum::<usize>();
    (total > 0 && total <= PORTRAIT).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pixel_survives_the_largest_portrait() {
        let mut pool = vec![0u32; POOL * PACKET_WORDS];
        let mut right = vec![0u32; RIGHT_WORDS];
        let width = (LEFT + RIGHT) as usize / 2;
        let split = LEFT as usize / 2;
        // Two unequal pixels per word, including mask bits and odd rows.
        let source: Vec<u32> = (0..(LEFT_WORDS + RIGHT_WORDS) as u32)
            .map(|i| i.wrapping_mul(0x9e3779b9))
            .collect();
        for (y, row) in source.chunks_exact(width).enumerate() {
            pool[y * split..(y + 1) * split].copy_from_slice(&row[..split]);
            right[y * (width - split)..(y + 1) * (width - split)].copy_from_slice(&row[split..]);
        }
        for i in 0..PORTRAIT {
            let end = (POOL - i) * PACKET_WORDS;
            pool[end - PACKET_WORDS..end].fill(0xffffffff);
        }
        let restored: Vec<_> = pool[..LEFT_WORDS]
            .chunks_exact(split)
            .zip(right.chunks_exact(width - split))
            .flat_map(|(l, r)| l.iter().chain(r).copied())
            .collect();
        assert_eq!(source, restored);
    }

    #[test]
    fn enforce_portrait_limit_across_limbs() {
        let mut link = [0u8; 28 + 24];
        link[..5].copy_from_slice(b"SKM\x05\x02");
        link[38..40].copy_from_slice(&(PORTRAIT as u16).to_le_bytes());
        assert_eq!(portrait_triangles(&link), Some(PORTRAIT));
        link[50] = 1;
        assert_eq!(portrait_triangles(&link), None);
        assert_eq!(portrait_triangles(&link[..51]), None);
    }
}
