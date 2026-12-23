//! Borrowed original Baba head, leaves, stem sections and stick mesh containers.
//! No runtime caller or asset upload is enabled by this prerequisite.
use crate::skeleton::Skm;
pub const MAX_BYTES: usize = 65536;
/// The six parts are parsed once here: a draw asks for several of them per actor per frame.
pub struct Bank<'a> {
    #[allow(dead_code)] // the host tests read the part extents
    spans: [(usize, usize); 6],
    parts: [Skm<'a>; 6],
}
impl<'a> Bank<'a> {
    #[optimize(size)]
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 28 || bytes.len() > MAX_BYTES
            || bytes.as_ptr() as usize % 4 != 0 || &bytes[..4] != b"DBB1" { return None; }
        let mut cursor = 28usize;
        let mut spans = [(0, 0); 6];
        let mut parts: [Option<Skm<'a>>; 6] = [None; 6];
        for (index, span) in spans.iter_mut().enumerate() {
            let at = 4 + index * 4;
            let len = psx_math::le::get_u32_inline(bytes, at)? as usize;
            if len == 0 || len % 4 != 0 { return None; }
            let end = cursor.checked_add(len)?;
            let skm = Skm::new(bytes.get(cursor..end)?)?;
            if skm.num_textures > 4 {return None;}
            if (index == 0 && (skm.num_limbs != 7 || skm.num_anims != 2))
                || (index != 0 && (skm.num_limbs != 1 || skm.num_anims != 0)) { return None; }
            *span = (cursor, end);
            parts[index] = Some(skm);
            cursor = end;
        }
        if cursor != bytes.len() { return None; }
        let [Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)] = parts else { return None; };
        Some(Self { spans, parts: [a, b, c, d, e, f] })
    }
    pub fn part(&self, index: usize) -> Option<Skm<'a>> {
        self.parts.get(index).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[repr(C, align(4))]
    struct Aligned<const N: usize>([u8; N]);
    static ORIGINAL: Aligned<{ include_bytes!("../../data/actors/dekubaba.dbb").len() }> =
        Aligned(*include_bytes!("../../data/actors/dekubaba.dbb"));

    #[test]
    fn original_complete_bank_keeps_every_mesh_normal_and_animation() {
        let bank = Bank::new(&ORIGINAL.0).unwrap();
        let body = bank.part(0).unwrap();
        assert_eq!(body.anims().iter().map(|anim| anim.frame_count).collect::<Vec<_>>(), [116, 24]);
        let expected = [(119, 50), (63, 21), (16, 6), (36, 24), (16, 8), (98, 36)];
        for (index, (verts, triangles)) in expected.into_iter().enumerate() {
            let skm = bank.part(index).unwrap();
            assert!(!skm.materials().is_empty());
            let mut off = 0;
            let mut totals = (0, 0);
            for limb in 0..skm.num_limbs as usize {
                let mesh = skm.limb_mesh_at(limb, off);
                off = mesh.next;
                totals.0 += mesh.pos.len();
                totals.1 += mesh.tris.len();
                assert!(mesh.pos.iter().all(|position| position.nz != crate::skeleton::UNLIT));
            }
            assert_eq!(totals, (verts, triangles));
        }
        let (a,b) = bank.spans[0];
        assert_eq!(&ORIGINAL.0[a..b], include_bytes!("../../data/actors/dekubaba.skm"));
        assert!(bank.part(6).is_none());
    }

    #[test]
    fn every_cooked_position_and_normal_matches_original_object_vertex_bytes() {
        let source = include_bytes!("../../data/actors/dekubaba-object.bin");
        // Authored object_dekubaba XML vertex arrays, not parser-generated truth.
        let spans: [&[(usize,usize)]; 6] = [
            &[(0x2D0,43),(0x6A8,76)], &[(0xD00,63)], &[(0x1230,16)],
            &[(0x13E8,36)], &[(0x1728,16)], &[(0x2A50,98)],
        ];
        let bank = Bank::new(&ORIGINAL.0).unwrap();
        for (part, arrays) in spans.into_iter().enumerate() {
            let skm = bank.part(part).unwrap();
            let mut off = 0;
            for limb in 0..skm.num_limbs as usize {
                let mesh = skm.limb_mesh_at(limb, off);
                off = mesh.next;
                for (position, &[nx,ny]) in mesh.pos.iter().zip(mesh.nxy) {
                    let normal = [nx,ny,position.nz].map(|n| crate::skeleton::normal_s8(n) as u8);
                    assert!(arrays.iter().any(|&(at,count)| (0..count).any(|vertex| {
                        let bytes = &source[at + vertex * 16..at + (vertex + 1) * 16];
                        let xyz = core::array::from_fn::<_,3,_>(|axis|
                            i16::from_be_bytes([bytes[axis*2],bytes[axis*2+1]]) >> 2);
                        xyz == [position.x,position.y,position.z]
                            && normal == bytes[12..15]
                    })), "cooked part{part} vertex must retain an original position and normal");
                }
            }
        }
    }

    #[test]
    fn truncated_trailing_and_misaligned_bank_extents_are_rejected() {
        assert!(Bank::new(&ORIGINAL.0[..ORIGINAL.0.len() - 4]).is_none());
        assert!(Bank::new(&ORIGINAL.0[1..]).is_none());
        let mut words = vec![0u32; ORIGINAL.0.len() / 4 + 1];
        let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 4) };
        bytes[..ORIGINAL.0.len()].copy_from_slice(&ORIGINAL.0);
        assert!(Bank::new(bytes).is_none(), "trailing data must not hide an incomplete bank");
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Bank::new(&bytes[..ORIGINAL.0.len()]).is_none());
    }
}
