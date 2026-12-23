//! Reward selection and one-time award at textbox start. Native animation,
//! actor parenting, object/model loading and textbox rendering are caller-owned.

use crate::save::{
    inventory::{GrantError, GrantResult, Item},
    SaveContext,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reward {
    Item(Item),
    /// `GI_RUPEE_GREEN`: one rupee (`ITEM_RUPEE_GREEN`, `Rupees_ChangeBy(1)`).
    GreenRupee,
    BlueRupee,
    /// `GI_HEART_CONTAINER_2`: one more heart, and the life refilled.
    HeartContainer,
    /// `GI_RECOVERY_HEART` (`ITEM_RECOVERY_HEART`: `Health_ChangeBy(play, 0x10)`).
    RecoveryHeart,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Presentation {
    Textbox,
    Immediate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChestAnimation {
    Long,
    Short,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OfferSource {
    Actor,
    Chest,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Contract {
    pub source: OfferSource,
    pub original_get_id: u8,
    pub reward: Reward,
    pub text_id: u16,
    pub presentation: Presentation,
    pub chest_animation: ChestAnimation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedGetItem(i16),
    Busy,
    NoAcceptedReward,
    AlreadyAwarded,
    Award(GrantError),
}

/// Positive IDs are actor offers; negative IDs are chest offers, as in
/// Player_ActionHandler_2. Replacement is resolved before any state mutation.
#[cfg_attr(target_arch="mips",optimize(size))]
pub fn resolve(raw: i16, save: &SaveContext) -> Result<Contract, Error> {
    let id = raw
        .checked_abs()
        .and_then(|id| u8::try_from(id).ok())
        .ok_or(Error::UnsupportedGetItem(raw))?;
    let (item, text_id, long, owned) = match id {
        0x02 => (Reward::Item(Item::DekuNuts5), 0x34, false, save.inventory.items[1] != crate::save::ITEM_NONE),
        0x07 => (Reward::Item(Item::DekuStick), 0x37, false, save.inventory.items[0] != crate::save::ITEM_NONE),
        0x05 => (Reward::Item(Item::Slingshot), 0x30, true, false),
        0x27 => (
            Reward::Item(Item::KokiriSword),
            0xa4,
            true,
            save.inventory.owned_equipment & 1 != 0,
        ),
        0x29 => (
            Reward::Item(Item::DekuShield),
            0x4c,
            false,
            save.inventory.owned_equipment & 0x10 != 0,
        ),
        0x3f => (Reward::Item(Item::BossKey), 0xc7, true, false),
        0x40 => (Reward::Item(Item::Compass), 0x67, true, false),
        0x41 => (Reward::Item(Item::DungeonMap), 0x66, true, false),
        0x42 => (Reward::Item(Item::SmallKey), 0x60, false, false),
        // GI_RECOVERY_HEART (z_player.c sGetItemTable): text 0x55, CHEST_ANIM_LONG in the table, but Item_CheckObtainability returns
        // ITEM_RECOVERY_HEART for it, never ITEM_NONE, so Player_ActionHandler_2 always takes the short opening (box_kick) and an actor's
        // offer gives it at once. The small chests of the Deku Tree and Mido's house hold it.
        0x48 => (Reward::RecoveryHeart, 0x55, true, true),
        // The shop's nut packs and seed bag (GI_DEKU_NUTS_5_2, GI_DEKU_NUTS_10, GI_DEKU_SEEDS_30; z_en_girla.c), with their
        // sGetItemTable texts.
        0x63 => (Reward::Item(Item::DekuNuts5), 0x34, false, save.inventory.items[1] != crate::save::ITEM_NONE),
        0x64 => (Reward::Item(Item::DekuNuts10), 0x34, false, save.inventory.items[1] != crate::save::ITEM_NONE),
        // En_Item00 offers GI_DEKU_SEEDS_5. Only the first acquisition
        // presents the bag, shared with the shop's GI_DEKU_SEEDS_30.
        0x3c | 0x69 => (
            Reward::Item(if id == 0x3c { Item::DekuSeeds } else { Item::DekuSeeds30 }),
            0xdc, false, save.item_get(0x13).unwrap_or(false),
        ),
        // GI_RUPEE_GREEN / GI_RUPEE_BLUE (sGetItemTable: texts 0x6F / 0xCC, the short chest animation): Mido's small chests hold them.
        0x4c => (Reward::GreenRupee, 0x6f, false, false),
        0x4d => (Reward::BlueRupee, 0xcc, false, false),
        0x4f => (Reward::HeartContainer, 0xc6, true, false),
        _ => return Err(Error::UnsupportedGetItem(raw)),
    };
    // Deku shield's original table field0xA0 includes duplicate replacement
    // bit0x20. Sword field0x80 does not. Positive offers never use chest fallback.
    if raw < 0 && id == 0x29 && owned {
        return Ok(Contract {
            source: OfferSource::Chest,
            original_get_id: 0x4d,
            reward: Reward::BlueRupee,
            text_id: 0xcc,
            presentation: Presentation::Textbox,
            chest_animation: ChestAnimation::Short,
        });
    }
    Ok(Contract {
        source: if raw < 0 {
            OfferSource::Chest
        } else {
            OfferSource::Actor
        },
        original_get_id: id,
        reward: item,
        text_id,
        presentation: if raw > 0 && owned {
            Presentation::Immediate
        } else {
            Presentation::Textbox
        },
        chest_animation: if long && !owned {
            ChestAnimation::Long
        } else {
            ChestAnimation::Short
        },
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Accepted {
    owner: u32,
    contract: Contract,
    awarded: bool,
}

pub struct ItemGet {
    accepted: Option<Accepted>,
}

impl ItemGet {
    pub const fn new() -> Self {
        Self { accepted: None }
    }

    pub fn accept(&mut self, owner: u32, raw: i16, save: &SaveContext) -> Result<Contract, Error> {
        if self.accepted.is_some() {
            return Err(Error::Busy);
        }
        let contract = resolve(raw, save)?;
        self.accepted = Some(Accepted {
            owner,
            contract,
            awarded: false,
        });
        Ok(contract)
    }

    /// The presentation owner calls this when its native animation has reached
    /// textbox start (or when an immediate offer is accepted). A failed reward
    /// leaves the accepted transaction unawarded and can be retried.
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn award(
        &mut self,
        save: &mut SaveContext,
        dungeon: Option<u8>,
    ) -> Result<GrantResult, Error> {
        let accepted = self.accepted.as_mut().ok_or(Error::NoAcceptedReward)?;
        if accepted.awarded {
            return Err(Error::AlreadyAwarded);
        }
        let result = match accepted.contract.reward {
            Reward::Item(item) => save.give_item(item as u8, dungeon).map_err(Error::Award)?,
            Reward::GreenRupee => {
                save.collect_rupees(1);
                GrantResult {
                    previous_item: crate::save::ITEM_NONE,
                }
            }
            Reward::BlueRupee => {
                save.collect_rupees(5);
                GrantResult {
                    previous_item: crate::save::ITEM_NONE,
                }
            }
            Reward::RecoveryHeart => {
                // `Item_Give` ITEM_RECOVERY_HEART: `Health_ChangeBy(play, 0x10)`, at most the capacity.
                save.health = (save.health + 0x10).min(save.health_capacity);
                GrantResult {
                    previous_item: crate::save::ITEM_NONE,
                }
            }
            Reward::HeartContainer => {
                // `Health_GiveHearts(1)`: the capacity grows by a heart (16), at most 20 hearts, and the life fills.
                save.health_capacity = (save.health_capacity + 0x10).min(0x140);
                save.health = save.health_capacity;
                GrantResult {
                    previous_item: crate::save::ITEM_NONE,
                }
            }
        };
        accepted.awarded = true;
        Ok(result)
    }

    pub fn owner(&self) -> Option<u32> {
        self.accepted.map(|accepted| accepted.owner)
    }

    /// Is the accepted reward currency (the rupee) or a recovery heart, which the original announces with the chest chime
    /// instead of an item fanfare (`func_8084DFF4`: rupees and `GI_RECOVERY_HEART` play NA_SE_SY_GET_BOXITEM)?
    pub fn is_currency(&self) -> bool {
        self.accepted.is_some_and(|accepted| matches!(accepted.contract.reward, Reward::GreenRupee | Reward::BlueRupee | Reward::RecoveryHeart))
    }

    /// Is the accepted reward a recovery heart, whose `Item_Give` (`Health_ChangeBy`) plays NA_SE_SY_HP_RECOVER beside the chime?
    pub fn heals(&self) -> bool {
        self.accepted.is_some_and(|accepted| matches!(accepted.contract.reward, Reward::RecoveryHeart))
    }

    /// The message the accepted transaction opens with.
    pub fn text_id(&self) -> Option<u16> {
        self.accepted.map(|accepted| accepted.contract.text_id)
    }

    /// The clip Link lifts the accepted item with after a chest opens.
    pub fn chest_animation(&self) -> Option<ChestAnimation> {
        self.accepted.map(|accepted| accepted.contract.chest_animation)
    }

    /// The original get-item id of the accepted transaction.
    pub fn original_get_id(&self) -> Option<u8> {
        self.accepted.map(|accepted| accepted.contract.original_get_id)
    }

    /// Called on TEXT_STATE_CLOSING, or after an immediate offer award. Input
    /// ownership and terminal decoding stay with the actual message path.
    pub fn finish(&mut self) -> Result<(), Error> {
        if !self.accepted.is_some_and(|accepted| accepted.awarded) {
            return Err(Error::NoAcceptedReward);
        }
        self.accepted = None;
        Ok(())
    }

    pub fn cancel_unawarded(&mut self, owner: u32) -> bool {
        if self
            .accepted
            .is_some_and(|accepted| accepted.owner == owner && !accepted.awarded)
        {
            self.accepted = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_seeds_and_the_shop_bag_share_only_the_first_presentation() {
        for (first, amount, second) in [(0x3c,5,0x69),(0x69,30,0x3c)] {
            let mut save = SaveContext::new_game();
            save.give_item(Item::Slingshot as u8, None).unwrap();
            save.inventory.ammo[6] = 0;
            let mut flow = ItemGet::new();
            let offer = flow.accept(23, first, &save).unwrap();
            assert_eq!(offer.presentation,Presentation::Textbox);
            assert_eq!(offer.text_id,0xdc);
            assert_eq!(offer.chest_animation,ChestAnimation::Short);
            assert_eq!(save.inventory.ammo[6],0);
            assert!(!save.item_get(0x13).unwrap());
            assert_eq!(flow.award(&mut save,None).unwrap().previous_item,crate::save::ITEM_NONE);
            assert_eq!(save.inventory.ammo[6],amount);
            assert!(save.item_get(0x13).unwrap());
            assert!(matches!(flow.award(&mut save,None),Err(Error::AlreadyAwarded)));
            flow.finish().unwrap();
            save.inventory.ammo[6]=29;
            assert_eq!(flow.accept(24,second,&save).unwrap().presentation,Presentation::Immediate);
            assert_eq!(flow.award(&mut save,None).unwrap().previous_item,Item::DekuSeeds as u8);
            assert_eq!(save.inventory.ammo[6],30);
        }
    }

    #[test]
    fn chest_chime_and_heal_sound_follow_the_reward() {
        // func_8084DFF4: a rupee or recovery heart reward plays NA_SE_SY_GET_BOXITEM, anything else the item fanfare; the heart's
        // Item_Give (Health_ChangeBy) adds NA_SE_SY_HP_RECOVER.
        let save = SaveContext::new_game();
        for (raw, currency, heals) in [(-0x4c, true, false), (-0x4d, true, false), (-0x48, true, true), (-0x05, false, false)] {
            let mut flow = ItemGet::new();
            flow.accept(1, raw, &save).unwrap();
            assert_eq!((flow.is_currency(), flow.heals()), (currency, heals), "{raw:#x}");
        }
    }
}
