//! Native Kokiri En_Ossan placement, idle animation and eye cycle.
//! Blink delays use a private RNG; coupling to the original global RNG is not
//! implemented by this greeting/dialogue slice.
use crate::actors::Oact;
use crate::fixed;
use crate::player::{Player, TalkOffer};
use crate::shopkeeper::{Conversation, HELLO};
use crate::skeleton::Skm;
use crate::villager::{fairy_follow, fairy_init, Fairy};

pub struct Keeper {
    pub placement: u16,
    pub pos: [i32; 3],
    pub yaw: i16,
    pub frame_q12: u32,
    pub eye: usize,
    pub conversation: Conversation,
    /// `EnOssan_InitKokiriShopkeeper` spawns an En_Elf of type `FAIRY_KOKIRI` as his child, as every Kokiri has.
    pub fairy: Fairy,
    blink_ticks: u16,
    blinking: bool,
    random: u32,
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub fn resources_supported(model: &Skm<'_>) -> bool {
    model.num_limbs == 15
        && model.num_anims == 1
        && model.textures().len() == 16
        && model.anims()[0].frame_count > 1
        && model.swap_target() == Some((15, 2))
}

/// The keeper's talk handle. Not his placement index: the shop's actor list numbers its own actors from 0 (the girl, En_Ko type
/// 10), and a talk with her must not open the keeper's conversation. Navi's is 0xFFFF.
pub const TALK_HANDLE: u16 = 0xFFFE;

impl Keeper {
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    /// `seed` starts his random draws (his fairy's colour differs from visit to visit).
    pub fn from_oact(actors: &Oact<'_>, seed: u32) -> Option<Self> {
        let (index, entry) = actors
            .entries()
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.id == 0x003d && entry.params == 0)?;
        let mut pos = entry.pos();
        // sShopkeeperPositionOffsets[OSSAN_TYPE_KOKIRI], original +33 Z.
        pos[2] += 33;
        let mut random = seed;
        Some(Self {
            fairy: fairy_init(0, pos, &mut random),
            placement: index as u16,
            pos,
            yaw: entry.rot_y,
            frame_q12: 0,
            eye: 0,
            conversation: Conversation::new(),
            blink_ticks: 20,
            blinking: false,
            random,
        })
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn offer(&self, player: &mut Player) {
        if self.conversation.active() {
            return;
        }
        let pos = player.pos_units();
        let distance = fixed::hypot(pos[0] - self.pos[0], pos[2] - self.pos[2]);
        if distance < 100 && (pos[1] - self.pos[1]).abs() <= 100 {
            player.offer_talk(TalkOffer {
                actor: TALK_HANDLE,
                text_id: HELLO,
                xz_dist: distance,
                npc: true,
                auto: false,
            });
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn update(&mut self, model: &Skm<'_>) {
        fairy_follow(&mut self.fairy, self.pos);
        // Generic SkelAnime_LoopFull uses R_UPDATE_RATE / 3, one frame at
        // normal rate3. Link's separate animation path uses a different rate.
        let length = model.anims()[0].frame_count as u32 * 4096;
        self.frame_q12 += 4096;
        if self.frame_q12 >= length {
            self.frame_q12 -= length;
        }
        // Native WaitForBlink leaves timer=1 when it changes the action.
        if self.blink_ticks > 1 {
            self.blink_ticks -= 1;
        } else if !self.blinking {
            self.blinking = true;
        } else {
            self.eye += 1;
            if self.eye > 2 {
                self.eye = 0;
                self.random = psx_fx::NrLcg::step(self.random);
                self.blink_ticks = 20 + (((self.random >> 9) * 60) >> 23) as u16;
                self.blinking = false;
            } else {
                self.blink_ticks = 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeper_native_placement_and_blink_timing() {
        let bytes = std::fs::read(std::env::var("OOT_KEEPER_OACT").unwrap()).unwrap();
        let actors = Oact::new(&bytes).unwrap();
        let mut keeper = Keeper::from_oact(&actors, 1).unwrap();
        assert_eq!(keeper.placement, 0);
        assert_eq!(keeper.pos, [0, 0, -26]);
        assert_eq!(keeper.yaw, 0);
        let bytes = std::fs::read(std::env::var("OOT_KEEPER_MODEL").unwrap()).unwrap();
        let model = Skm::new(&bytes).unwrap();
        assert!(resources_supported(&model));
        for tick in 1..=20 {
            keeper.update(&model);
            assert_eq!(keeper.eye, 0, "WaitForBlink update {tick}");
            assert_eq!(keeper.frame_q12, (tick % model.anims()[0].frame_count as u32) * 4096);
        }
        keeper.update(&model);
        assert_eq!(keeper.eye, 1);
        keeper.update(&model);
        assert_eq!(keeper.eye, 2);
        keeper.update(&model);
        assert_eq!(keeper.eye, 0);
        assert!((20..80).contains(&keeper.blink_ticks));
        assert!(keeper.frame_q12 < model.anims()[0].frame_count as u32 * 4096);
    }
}
