//! Streamed original child Deku Shield model groups, sharing Link's live pose.

use crate::shield::{Back, Models};
use crate::skeleton::Skm;

pub struct Bank<'a> {
    pub hand: Skm<'a>,
    pub sword_back: Skm<'a>,
    pub shield_back: Skm<'a>,
}

impl<'a> Bank<'a> {
    #[optimize(size)]
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.get(..4)? != b"DSB1" { return None; }
        let mut cursor = 16usize;
        let mut spans = [(0, 0); 3];
        for (i, span) in spans.iter_mut().enumerate() {
            let offset = 4 + i * 4;
            let len = psx_math::le::get_u32_inline(bytes, offset)? as usize;
            let end = cursor.checked_add(len)?;
            *span = (cursor, end);
            cursor = end;
        }
        if cursor != bytes.len() { return None; }
        let hand = Skm::new(bytes.get(spans[0].0..spans[0].1)?)?;
        let sword_back = Skm::new(bytes.get(spans[1].0..spans[1].1)?)?;
        let shield_back = Skm::new(bytes.get(spans[2].0..spans[2].1)?)?;
        for (model, textures) in [(&hand, 3), (&sword_back, 4), (&shield_back, 2)] {
            if model.num_limbs != 21 || model.num_anims != 0
                || model.num_textures != textures { return None; }
        }
        Some(Self { hand, sword_back, shield_back })
    }

    pub fn back(&self, selection: Models) -> Option<&Skm<'a>> {
        match selection.back {
            Back::ShieldSwordAndSheath => Some(&self.sword_back),
            Back::ShieldOnly => Some(&self.shield_back),
            // Sword-owned groups supply the empty/full sheath while the
            // Shield is in the right hand. They are not duplicated here.
            _ => None,
        }
    }
}
