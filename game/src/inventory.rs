//! Original early-game reward effects. Presentation and actor acceptance stay
//! with the caller; unsupported items fail before changing progress.

use crate::save::{SaveContext, ITEM_NONE};

/// The existing rupee pickup path also uses the original wallet capacity.
/// z_inventory.c gUpgradeShifts/gUpgradeCapacities define these four levels.
/// `CUR_CAPACITY(UPG_WALLET)`.
pub(super) fn wallet_capacity(save: &SaveContext) -> u16 {
    [99, 200, 500, 500][((save.inventory.upgrades >> 12) & 3) as usize]
}

/// `Rupees_ChangeBy` for a gain: the counter climbs one a gameplay update ([`SaveContext::update_rupees`]).
pub(super) fn credit_rupees(save: &mut SaveContext, amount: u16) {
    save.rupee_accumulator = save.rupee_accumulator.saturating_add_unsigned(amount);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Item {
    DekuStick = 0x00,
    DekuNut = 0x01,
    Slingshot = 0x06,
    FairyOcarina = 0x07,
    KokiriSword = 0x3b,
    DekuShield = 0x3e,
    DekuSeeds = 0x58,
    KokiriEmerald = 0x6c,
    Compass = 0x75,
    DungeonMap = 0x76,
    SmallKey = 0x77,
    BossKey = 0x74,
    DekuSticks5 = 0x8a,
    DekuSticks10 = 0x8b,
    DekuNuts5 = 0x8c,
    DekuNuts10 = 0x8d,
    DekuSeeds30 = 0x95,
}

impl Item {
    pub fn from_original(id: u8) -> Result<Self, GrantError> {
        Ok(match id {
            0x00 => Self::DekuStick,
            0x01 => Self::DekuNut,
            0x06 => Self::Slingshot,
            0x07 => Self::FairyOcarina,
            0x3b => Self::KokiriSword,
            0x3e => Self::DekuShield,
            0x58 => Self::DekuSeeds,
            0x6c => Self::KokiriEmerald,
            0x75 => Self::Compass,
            0x76 => Self::DungeonMap,
            0x77 => Self::SmallKey,
            0x74 => Self::BossKey,
            0x8a => Self::DekuSticks5,
            0x8b => Self::DekuSticks10,
            0x8c => Self::DekuNuts5,
            0x8d => Self::DekuNuts10,
            0x95 => Self::DekuSeeds30,
            _ => return Err(GrantError::UnsupportedItem(id)),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrantError {
    UnsupportedItem(u8),
    MissingDungeon,
    DungeonOutOfRange,
    InvalidUpgrade,
    AmmoOutOfRange,
    KeyOverflow,
}

/// Item_Give's returned item ID is significant: first seed acquisition returns
/// ITEM_NONE; subsequent seed acquisition returns ITEM_DEKU_SEEDS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GrantResult {
    pub previous_item: u8,
}

fn upgrade(save: &SaveContext, shift: u32) -> Result<u8, GrantError> {
    let level = ((save.inventory.upgrades >> shift) & 7) as u8;
    if level > 3 {
        return Err(GrantError::InvalidUpgrade);
    }
    Ok(level)
}

fn change_upgrade(save: &mut SaveContext, shift: u32, level: u32) {
    save.inventory.upgrades = (save.inventory.upgrades & !(7 << shift)) | (level << shift);
}

/// Follows z_parameter.c Item_Give. Inlined into each caller (the get-item award, resident, and the shop's quick buy, in the shop
/// image), so the resident image keeps the one inlined copy it had. Dungeon index is the original mapIndex,
/// supplied by the scene/map owner, rather than guessed from a scene name.
#[inline(always)]
pub fn give(
    save: &mut SaveContext,
    item: Item,
    dungeon: Option<u8>,
) -> Result<GrantResult, GrantError> {
    let mut previous_item = ITEM_NONE;
    match item {
        Item::KokiriSword => save.inventory.owned_equipment |= 1,
        Item::DekuShield => save.inventory.owned_equipment |= 1 << 4,
        Item::KokiriEmerald => save.inventory.quest_items |= 1 << 18,
        Item::FairyOcarina => save.inventory.items[7] = item as u8,
        Item::Slingshot => {
            change_upgrade(save, 14, 1);
            save.inventory.items[6] = item as u8;
            save.inventory.ammo[6] = 30;
        }
        Item::DekuStick
        | Item::DekuSticks5
        | Item::DekuSticks10
        | Item::DekuNut
        | Item::DekuNuts5
        | Item::DekuNuts10 => {
            let (slot, base, shift, capacities, amount) = match item {
                Item::DekuStick => (0, 0, 17, [0, 10, 20, 30], 1),
                Item::DekuSticks5 => (0, 0, 17, [0, 10, 20, 30], 5),
                Item::DekuSticks10 => (0, 0, 17, [0, 10, 20, 30], 10),
                Item::DekuNut => (1, 1, 20, [0, 20, 30, 40], 1),
                Item::DekuNuts5 => (1, 1, 20, [0, 20, 30, 40], 5),
                _ => (1, 1, 20, [0, 20, 30, 40], 10),
            };
            let level = upgrade(save, shift)?;
            let ammo = save.inventory.ammo[slot];
            if ammo < 0 {
                return Err(GrantError::AmmoOutOfRange);
            }
            previous_item = save.inventory.items[slot];
            if previous_item == ITEM_NONE {
                let first_ammo = if slot == 1 && item != Item::DekuNut {
                    i16::from(ammo) + amount
                } else {
                    amount
                };
                if first_ammo > i16::from(i8::MAX) {
                    return Err(GrantError::AmmoOutOfRange);
                }
                change_upgrade(save, shift, 1);
                // Original first nut pack adds to ammo; first stick pack sets it.
                save.inventory.ammo[slot] = first_ammo as i8;
            } else {
                save.inventory.ammo[slot] =
                    (i16::from(ammo) + amount).min(capacities[level as usize]) as i8;
            }
            save.inventory.items[slot] = base;
        }
        Item::DekuSeeds | Item::DekuSeeds30 => {
            let level = upgrade(save, 14)?;
            let capacity = [0, 30, 40, 50][level as usize];
            let ammo = save.inventory.ammo[6];
            if ammo < 0 {
                return Err(GrantError::AmmoOutOfRange);
            }
            let amount = if item == Item::DekuSeeds { 5 } else { 30 };
            let seen = save
                .item_get(0x13)
                .map_err(|_| GrantError::InvalidUpgrade)?;
            save.inventory.ammo[6] = (i16::from(ammo) + amount).min(capacity) as i8;
            save.set_item_get(0x13)
                .map_err(|_| GrantError::InvalidUpgrade)?;
            if seen {
                previous_item = Item::DekuSeeds as u8;
            }
        }
        Item::Compass | Item::DungeonMap | Item::SmallKey | Item::BossKey => {
            let index = dungeon.ok_or(GrantError::MissingDungeon)? as usize;
            if item == Item::SmallKey {
                let count = *save
                    .inventory
                    .dungeon_keys
                    .get(index)
                    .ok_or(GrantError::DungeonOutOfRange)?;
                if count == i8::MAX {
                    return Err(GrantError::KeyOverflow);
                }
                save.inventory.dungeon_keys[index] = if count < 0 { 1 } else { count + 1 };
            } else {
                let flags = save
                    .inventory
                    .dungeon_items
                    .get_mut(index)
                    .ok_or(GrantError::DungeonOutOfRange)?;
                *flags |= match item {
                    Item::BossKey => 1,
                    Item::Compass => 2,
                    _ => 4,
                };
            }
        }
    }
    Ok(GrantResult { previous_item })
}

/// En_Md's equipment comparison concerns currently equipped values, rather
/// than ownership. Dialogue/action and EVENTCHKINF_04 remain separate gates.
pub fn mido_equipment_ready(save: &SaveContext) -> bool {
    save.equipment.current & 0xff == 0x11
}
