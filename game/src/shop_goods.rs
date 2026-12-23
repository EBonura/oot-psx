//! The Kokiri shop's eight shelf slots: `sShopkeeperStores[OSSAN_TYPE_KOKIRI]` (z_en_ossan.c) and each slot's `sShopItemEntries`
//! row (z_en_girla.c: price, count, description and buy prompt, get-item, `CanBuy` and `ItemGive`).
//!
//! The rules here run in the shop image; the models and messages are `shop_assets.rs`.
use crate::save::{inventory::{self, Item}, SaveContext};

/// The get-item models the shelf draws (`GetItem_Draw`'s `giDrawId`): bundle part order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Model {
    /// `GID_SHIELD_DEKU`: the shop's own `deku_shield.prm`, not in the bundle.
    Shield = 0xFF,
    /// `GID_DEKU_NUTS` (gGiNutDL), `GID_DEKU_STICK` (gGiStickDL), `GID_DEKU_SEEDS` (gGiSeedDL).
    Nut = 0,
    Stick = 1,
    Seed = 2,
    /// `GID_ARROWS_5` (gGiArrowSmallDL) and `GID_ARROWS_10` (gGiArrowMediumDL).
    ArrowsSmall = 3,
    ArrowsMedium = 4,
    /// `GID_RECOVERY_HEART` (gGiRecoveryHeartDL).
    Heart = 5,
}
pub const MODELS: usize = 6;

/// `canBuyFunc`: which `EnGirlA_CanBuy_*` a slot runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule { DekuShield, DekuNuts, DekuSticks, DekuSeeds, Arrows, RecoveryHeart }

/// One shelf slot.
#[derive(Clone, Copy, Debug)]
pub struct Goods {
    /// `ShopItem` x/y/z offset from the shelves actor.
    pub offset: [i16; 3],
    pub price: u16,
    pub count: u8,
    /// `itemDescTextId`, `itemBuyPromptTextId`.
    pub description: u16,
    pub prompt: u16,
    /// `getItemId` and its get-item text (`sGetItemTable`): the fanfare's reward.
    pub get_id: u8,
    pub get_text: u16,
    pub rule: Rule,
    pub model: Model,
    /// `hiliteFunc` is set (func_8002EBCC / func_8002ED80): the model takes the reflection hilite.
    pub hilite: bool,
}

const fn goods(offset: [i16; 3], price: u16, count: u8, description: u16, prompt: u16, get_id: u8, get_text: u16,
    rule: Rule, model: Model, hilite: bool) -> Goods {
    Goods { offset, price, count, description, prompt, get_id, get_text, rule, model, hilite }
}

/// `sShopkeeperStores[OSSAN_TYPE_KOKIRI]`: slots 0..3 the right shelf (camera -30 degrees), 4..7 the left (+30); even slots the
/// lower board, odd the upper.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.rodata")]
pub static SLOTS: [Goods; 8] = [
    goods([50, 52, -20], 40, 1, 0x009F, 0x0089, 0x29, 0x004C, Rule::DekuShield, Model::Shield, true),     // SI_DEKU_SHIELD
    goods([50, 76, -20], 15, 5, 0x00B2, 0x007F, 0x63, 0x0034, Rule::DekuNuts, Model::Nut, true),          // SI_DEKU_NUTS_5
    goods([80, 52, -3], 30, 10, 0x00A2, 0x0087, 0x64, 0x0034, Rule::DekuNuts, Model::Nut, true),          // SI_DEKU_NUTS_10
    goods([80, 76, -3], 10, 1, 0x00A1, 0x0088, 0x07, 0x0037, Rule::DekuSticks, Model::Stick, false),      // SI_DEKU_STICK
    goods([-50, 52, -20], 30, 30, 0x00DF, 0x00DE, 0x69, 0x00DC, Rule::DekuSeeds, Model::Seed, true),      // SI_DEKU_SEEDS_30
    goods([-50, 76, -20], 20, 10, 0x00A0, 0x008A, 0x49, 0x00E6, Rule::Arrows, Model::ArrowsSmall, true),  // SI_ARROWS_10
    goods([-80, 52, -3], 60, 30, 0x00C1, 0x009B, 0x4A, 0x00E6, Rule::Arrows, Model::ArrowsMedium, true), // SI_ARROWS_30
    goods([-80, 76, -3], 10, 16, 0x00AC, 0x0095, 0x48, 0x0055, Rule::RecoveryHeart, Model::Heart, false), // SI_RECOVERY_HEART
];

/// `sItemShelfRot`: the right shelf's items face -0x1554, the left's +0x1554.
#[inline(always)]
pub fn shelf_yaw(slot: usize) -> i16 { if slot < 4 { 0xEAACu16 as i16 } else { 0x1554 } }

/// The model a shop get-item presents: the fanfare slots' `getItemId`s ([`SLOTS`] lives in the shop image, which resident code may
/// not read, so the resident get-item draw maps the id itself; `kokiri_store_matches_the_original_tables` checks the two agree).
#[inline(always)]
pub fn presented(get_id: Option<u8>) -> Model {
    match get_id {
        Some(0x63 | 0x64) => Model::Nut,
        Some(0x07) => Model::Stick,
        Some(0x69) => Model::Seed,
        _ => Model::Shield,
    }
}

/// `EnOssan_HandleCanBuyItem`'s answers. `CANBUY_RESULT_CANT_GET_NOW_5` opens the same text as `CANT_GET_NOW` (0x86).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanBuy {
    /// `CANBUY_RESULT_SUCCESS_FANFARE`: the item-get presentation.
    Fanfare,
    /// `CANBUY_RESULT_SUCCESS`: `itemGiveFunc` now, then textbox 0x84.
    Success,
    NeedRupees,
    CantGetNow,
}

/// The Kokiri shop's quick-buy thanks (`EnOssan_SetStateQuickBuyDialog(play, this, 0x84)`).
pub const THANKS: u16 = 0x0084;

/// `CUR_CAPACITY` of an upgrade (`gUpgradeShifts`, `gUpgradeCapacities`).
#[inline(always)]
fn capacity(save: &SaveContext, shift: u32, levels: [i8; 4]) -> i8 {
    levels[((save.inventory.upgrades >> shift) & 3) as usize]
}

/// `EnGirlA_CanBuy_*` for slot `slot`.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub fn can_buy(slot: usize, save: &SaveContext) -> CanBuy {
    let goods = &SLOTS[slot];
    let poor = save.rupees() < goods.price;
    let inv = &save.inventory;
    // (full, first): the "can't carry more" check and Item_CheckObtainability == ITEM_NONE.
    let (full, first) = match goods.rule {
        Rule::DekuShield => (inv.owned_equipment & 0x10 != 0, true),
        Rule::DekuNuts => {
            let cap = capacity(save, 20, [0, 20, 30, 40]);
            (cap != 0 && inv.ammo[1] >= cap, inv.items[1] == crate::save::ITEM_NONE)
        }
        Rule::DekuSticks => {
            let cap = capacity(save, 17, [0, 10, 20, 30]);
            (cap != 0 && inv.ammo[0] >= cap, inv.items[0] == crate::save::ITEM_NONE)
        }
        // No bullet bag is a capacity of 0, so the seeds cannot be carried.
        Rule::DekuSeeds => (inv.ammo[6] >= capacity(save, 14, [0, 30, 40, 50]), !save.item_get(0x13).unwrap_or(false)),
        Rule::Arrows => {
            // No quiver: Item_CheckObtainability(ITEM_BOW) is ITEM_NONE, CANBUY_RESULT_CANT_GET_NOW_5, before the wallet.
            let cap = capacity(save, 0, [0, 30, 40, 50]);
            (cap == 0 || inv.ammo[3] >= cap, false)
        }
        Rule::RecoveryHeart => (save.health_capacity == save.health, false),
    };
    if full {
        CanBuy::CantGetNow
    } else if poor {
        CanBuy::NeedRupees
    } else if first {
        CanBuy::Fanfare
    } else {
        CanBuy::Success
    }
}

/// `itemGiveFunc` of a `CANBUY_RESULT_SUCCESS` purchase and its `Rupees_ChangeBy(-basePrice)`. `false` (nothing changed) when
/// the wallet cannot pay.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub fn quick_buy(slot: usize, save: &mut SaveContext) -> bool {
    let goods = &SLOTS[slot];
    if save.rupees() < goods.price {
        return false;
    }
    let item = match goods.rule {
        Rule::DekuNuts => Some(if goods.count == 5 { Item::DekuNuts5 } else { Item::DekuNuts10 }),
        Rule::DekuSticks => Some(Item::DekuStick),
        Rule::DekuSeeds => Some(Item::DekuSeeds30),
        Rule::Arrows => {
            // Inventory_ChangeAmmo(ITEM_BOW, itemCount), held to the quiver.
            let cap = capacity(save, 0, [0, 30, 40, 50]);
            save.inventory.ammo[3] = save.inventory.ammo[3].saturating_add(goods.count as i8).min(cap);
            None
        }
        // Health_ChangeBy(play, itemCount).
        Rule::RecoveryHeart => { save.queue_health(u16::from(goods.count)); None }
        Rule::DekuShield => Some(Item::DekuShield),
    };
    if let Some(item) = item {
        if inventory::give(save, item, None).is_err() {
            return false;
        }
    }
    save.queue_rupee_spend_checked(goods.price)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kokiri_store_matches_the_original_tables() {
        // Prices from sShopItemEntries, in the shelf order of sShopkeeperStores[OSSAN_TYPE_KOKIRI].
        let prices: Vec<u16> = SLOTS.iter().map(|goods| goods.price).collect();
        assert_eq!(prices, [40, 15, 30, 10, 30, 20, 60, 10]);
        let gets: Vec<u8> = SLOTS.iter().map(|goods| goods.get_id).collect();
        assert_eq!(gets, [0x29, 0x63, 0x64, 0x07, 0x69, 0x49, 0x4A, 0x48]);
        for (slot, goods) in SLOTS.iter().enumerate() {
            let fanfare = matches!(goods.rule, Rule::DekuShield | Rule::DekuNuts | Rule::DekuSticks | Rule::DekuSeeds);
            assert_eq!(presented(Some(goods.get_id)), if fanfare { goods.model } else { Model::Shield }, "slot {slot} get-item model");
            assert_eq!(goods.offset[0] > 0, slot < 4, "slot {slot} side");
            assert_eq!(goods.offset[1] == 76, slot & 1 == 1, "slot {slot} board");
        }
    }

    #[test]
    fn fresh_save_answers() {
        let mut save = SaveContext::new_game();
        // No rupees: everything Link can carry asks for money; seeds (no bag) and arrows (no quiver) refuse first.
        let answers: Vec<CanBuy> = (0..8).map(|slot| can_buy(slot, &save)).collect();
        assert_eq!(answers, [CanBuy::NeedRupees, CanBuy::NeedRupees, CanBuy::NeedRupees, CanBuy::NeedRupees,
            CanBuy::CantGetNow, CanBuy::CantGetNow, CanBuy::CantGetNow, CanBuy::CantGetNow]);
        save.fill_wallet(99);
        assert_eq!(can_buy(1, &save), CanBuy::Fanfare);
        assert_eq!(can_buy(3, &save), CanBuy::Fanfare);
        // A hurt Link can buy a heart straight away.
        save.health -= 16;
        assert_eq!(can_buy(7, &save), CanBuy::Success);
    }

    #[test]
    fn owned_nuts_buy_without_fanfare_until_the_bag_is_full() {
        let mut save = SaveContext::new_game();
        save.fill_wallet(99);
        inventory::give(&mut save, Item::DekuNuts5, None).unwrap();
        assert_eq!(can_buy(2, &save), CanBuy::Success);
        assert!(quick_buy(2, &mut save));
        assert_eq!(save.inventory.ammo[1], 15);
        for _ in 0..30 { save.update_rupees(); }
        assert_eq!(save.rupees(), 69);
        assert!(quick_buy(1, &mut save));
        assert_eq!(save.inventory.ammo[1], 20);
        // Capacity 20 reached: CANBUY_RESULT_CANT_GET_NOW before the wallet.
        assert_eq!(can_buy(1, &save), CanBuy::CantGetNow);
    }

    #[test]
    fn heart_refill_and_seed_bag() {
        let mut save = SaveContext::new_game();
        save.fill_wallet(50);
        save.health -= 32;
        assert!(quick_buy(7, &mut save));
        for _ in 0..10 { save.update_rupees(); }
        assert_eq!(save.health, save.health_capacity - 16);
        assert_eq!(save.rupees(), 40);
        // The slingshot's bag holds 30 and comes full: still CANT_GET_NOW.
        inventory::give(&mut save, Item::Slingshot, None).unwrap();
        assert_eq!(can_buy(4, &save), CanBuy::CantGetNow);
        save.inventory.ammo[6] = 5;
        assert_eq!(can_buy(4, &save), CanBuy::Fanfare);
    }
}

