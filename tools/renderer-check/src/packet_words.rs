use crate::{BlendMode, TexSlot, TextureMaterial, TextureWindow, TexturedGouraudPacketMaterial};
#[test]
fn words_and_material_match_sdk_for_all_modes_and_windows() {
    for seed in 0..65536u32 {
        for blend in [
            BlendMode::Opaque,
            BlendMode::Average,
            BlendMode::Add,
            BlendMode::Subtract,
            BlendMode::AddQuarter,
        ] {
            for raw in [false, true] {
                for dither in [false, true] {
                    let m = TextureMaterial::new((seed * 521) as u16, (seed * 13) as u16)
                        .with_texture_window(TextureWindow::new(
                            (seed & 31) as u8,
                            ((seed * 7) & 31) as u8,
                            ((seed * 13) & 31) as u8,
                            ((seed * 19) & 31) as u8,
                        ))
                        .with_blend_mode(blend)
                        .with_raw_texture(raw)
                        .with_dither(dither);
                    let slot = TexSlot {
                        packet: TexturedGouraudPacketMaterial::from_texture(m),
                        u_off: 0,
                        v_off: 0,
                        valid: true,
                        mip: [255; 3],
                        fog_inv: [256; 3],
                    };
                    assert_eq!(std::mem::size_of::<TexSlot>(), 28);
                    assert_eq!(
                        TexturedGouraudPacketMaterial::from_texture(slot.material()),
                        TexturedGouraudPacketMaterial::from_texture(m)
                    );
                    for target in [
                        BlendMode::Opaque,
                        BlendMode::Average,
                        BlendMode::Add,
                        BlendMode::Subtract,
                        BlendMode::AddQuarter,
                    ] {
                        let p = TexturedGouraudPacketMaterial::from_texture(
                            if target == BlendMode::Opaque {
                                m
                            } else {
                                m.with_blend_mode(target)
                            },
                        );
                        assert_eq!(
                            slot.packet_words(target),
                            [
                                p.tex_window_word,
                                p.color0_command_word,
                                p.clut_high_word,
                                p.tpage_high_word
                            ]
                        );
                    }
                }
            }
        }
    }
}

mod material_keys {
    use super::*;
    use crate::prm::{TRI_DECAL_SUB, TRI_MODE_DECB, TRI_MODE_XLU};

    static mut CHUNK_HAZE: u8 = 0;
    static mut XLU_ADDITIVE: bool = false;
    fn haze_word(_: &TexSlot, _: u32) -> u32 {
        unreachable!("This test only drives the cache, not CLUT replacement")
    }
    include!(concat!(env!("OUT_DIR"), "/mat_check.rs"));

    #[test]
    fn resolved_slots_are_distinct_over_all_flags_and_valid_texture_ids() {
        let slots: [TexSlot; 256] = core::array::from_fn(|i| TexSlot {
            packet: TexturedGouraudPacketMaterial::from_texture(
                TextureMaterial::new(i as u16, i as u16),
            ),
            u_off: 0,
            v_off: 0,
            valid: true,
            mip: [255; 3],
            fog_inv: [256; 3],
        });
        for additive in [true, false] {
            let mut cache = MAT_NONE;
            let mut seen = std::collections::HashMap::new();
            // SAFETY: only this test accesses this private copy of XLU_ADDITIVE.
            unsafe { XLU_ADDITIVE = additive };
            for flags in 0..=u8::MAX {
                for (id, slot) in slots.iter().enumerate() {
                    let expected = slot.packet_words(blend_of(flags));
                    let entry = cache.get(slot, flags);
                    assert_eq!(entry.words, expected);
                    assert_ne!(entry.key, MAT_NONE.key);
                    let k = (id, flags & (crate::prm::TRI_MODE_MASK | TRI_DECAL_SUB));
                    assert_eq!(*seen.entry(entry.key).or_insert(k), k);
                    // Unused bits differ. A repeated resolved slot must hit.
                    assert_eq!(cache.get(slot, flags ^ 0x7c).words, expected);
                }
            }
            assert_eq!(seen.len(), 256 * 8);

            // Skeletons keep the slots and blend state fixed during a draw.
            // Compare a first visit and a hit for every possible index. Then
            // interleave invalid slots with good ones on both sides of 32.
            for len in [0, 1, 16, 31, 32, 33, 96, 256] {
                let mut local = slots;
                for i in (1..len).step_by(3) { local[i].valid = false; }
                let mut bones = MAT_NONE;
                for tex in (0..=u8::MAX).chain((0..=u8::MAX).rev()) {
                    let wanted = local[..len].get(usize::from(tex))
                        .filter(|s| s.valid)
                        .map(|s| s.packet_words(blend_of(0)));
                    for _ in 0..2 {
                        assert_eq!(bones.skeleton(&local[..len], tex, 0).map(|m| m.words), wanted);
                    }
                }
            }
        }
    }
}
