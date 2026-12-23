//! Child Link's first person Slingshot (`Player_OverrideLimbDrawGameplayFirstPerson`, `unk_6AD` 2): the right shoulder and the
//! hand holding the Slingshot out, posed by `gPlayerAnim_link_bow_bow_wait`, and the drawn string (`tools/oot-extract` build_sling_bank).

use crate::skeleton::Skm;

pub struct Bank<'a> {
    /// The shoulder and the hand with the Slingshot, and the clip (anim 0).
    pub arm: Skm<'a>,
    /// The string on the hand, fully drawn (`unk_858` 1).
    pub string: Skm<'a>,
}

impl<'a> Bank<'a> {
    #[optimize(size)]
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.get(..4)? != b"SLB1" { return None; }
        let arm_len = psx_math::le::get_u32_inline(bytes, 4)? as usize;
        let string_len = psx_math::le::get_u32_inline(bytes, 8)? as usize;
        let arm = Skm::new(bytes.get(12..12 + arm_len)?)?;
        let string = Skm::new(bytes.get(12 + arm_len..12 + arm_len + string_len)?)?;
        if arm.num_limbs != 21 || arm.num_anims != 1 || string.num_limbs != 21 || 12 + arm_len + string_len != bytes.len() {
            return None;
        }
        Some(Self { arm, string })
    }
}
