use crate::prm;

#[test]
fn packed_triangle_words_match_legacy_for_all_flags() {
    assert_eq!(std::mem::size_of::<prm::Tri>(), 8);
    assert_eq!(std::mem::align_of::<prm::Tri>(), 4);
    for flags in 0..=255u8 {
        for seed in 0..=255u8 {
            let t = prm::Tri {
                v0: seed,
                v1: seed.wrapping_add(1),
                v2: 255 - seed,
                tex_id: seed,
                flags,
                prim_r: seed,
                prim_g: seed.wrapping_mul(71),
                prim_b: seed.wrapping_mul(183),
            };
            assert_eq!(t.indices(), [t.v0 as usize, t.v1 as usize, t.v2 as usize]);
            for use_tex in [false, true] {
                for fog2 in [false, true] {
                    for actor in [false, true] {
                        let legacy = ((t.flags & 0x34) as u64)
                            | ((use_tex as u64) << 6)
                            | ((fog2 as u64) << 7)
                            | ((t.prim_r as u64) << 8)
                            | ((t.prim_g as u64) << 16)
                            | ((t.prim_b as u64) << 24)
                            | (if use_tex { (t.tex_id as u64) << 32 } else { 0 })
                            | (if actor && use_tex && t.flags & 16 != 0 {
                                1 << 40
                            } else {
                                0
                            });
                        let packed = (t.color_word() & 0xffffff34) as u64
                            | ((use_tex as u64) << 6)
                            | ((fog2 as u64) << 7)
                            | (if use_tex { (t.tex_id as u64) << 32 } else { 0 })
                            | (if actor && use_tex && t.flags & 16 != 0 {
                                1 << 40
                            } else {
                                0
                            });
                        assert_eq!(legacy, packed);
                    }
                }
            }
        }
    }
}
#[test]
fn legacy_decoder_rejects_unaligned_chunk_words() {
    #[repr(align(4))]
    struct Blob([u8; 88]);
    let mut b = Blob([0; 88]);
    b.0[..4].copy_from_slice(b"PRM\x04");
    b.0[4..6].copy_from_slice(&1u16.to_le_bytes());
    b.0[6..8].copy_from_slice(&3u16.to_le_bytes());
    b.0[8..10].copy_from_slice(&1u16.to_le_bytes());
    b.0[12..16].copy_from_slice(&36u32.to_le_bytes());
    b.0[16..20].copy_from_slice(&88u32.to_le_bytes());
    b.0[28..30].copy_from_slice(&3u16.to_le_bytes());
    b.0[30..32].copy_from_slice(&1u16.to_le_bytes());
    for v in [3, 4] {
        b.0[3] = v;
        let p = prm::Prm::new(&b.0).unwrap();
        let ts = p.triangles(&p.chunks()[0]);
        assert_eq!(ts.len(), 1);
        assert_eq!(ts.as_ptr() as usize % 4, 0);
    }
    // Valid headers at unaligned bases must fail before any slice cast.
    #[repr(align(4))]
    struct Shifted([u8; 92]);
    for shift in 1..=3 {
        let mut shifted = Shifted([0; 92]);
        shifted.0[shift..shift + 88].copy_from_slice(&b.0);
        assert!(prm::Prm::new(&shifted.0[shift..shift + 88]).is_none());
    }
    assert!(prm::Prm::new(&b.0[..87]).is_none());
    b.0[4..6].copy_from_slice(&2u16.to_le_bytes());
    assert!(prm::Prm::new(&b.0).is_none());
    b.0[4..6].copy_from_slice(&1u16.to_le_bytes());
    for offset in [4, u32::MAX - 3] {
        b.0[32..36].copy_from_slice(&offset.to_le_bytes());
        assert!(prm::Prm::new(&b.0).is_none());
    }
    b.0[32..36].copy_from_slice(&0u32.to_le_bytes());
    b.0[16..20].copy_from_slice(&32u32.to_le_bytes());
    assert!(prm::Prm::new(&b.0).is_none());
    b.0[16..20].copy_from_slice(&88u32.to_le_bytes());
    b.0[32..36].copy_from_slice(&1u32.to_le_bytes());
    assert!(prm::Prm::new(&b.0).is_none());
    b.0[32..36].copy_from_slice(&0u32.to_le_bytes());
    b.0[12..16].copy_from_slice(&37u32.to_le_bytes());
    assert!(prm::Prm::new(&b.0).is_none());
    b.0[12..16].copy_from_slice(&36u32.to_le_bytes());
    b.0[16..20].copy_from_slice(&87u32.to_le_bytes());
    assert!(prm::Prm::new(&b.0).is_none());
}
