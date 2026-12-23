//! The C buttons' items: which item ids the Deku slice can put on a C button, how the pause menu assigns
//! one (`z_kaleido_item.c`), and what the HUD shows for it (`Interface_DrawAmmoCount`). Pure data and
//! arithmetic on the save's arrays, so the pause menu, the HUD and the item code agree and a host test
//! can check them.
//!
//! Button numbering: `0..=2` are C-left, C-down and C-right, the original's `buttonItems[1..=3]`.

/// `ITEM_NONE`: nothing on the button.
pub const NONE: u8 = 0xFF;
pub const STICK: u8 = 0x00;
pub const NUT: u8 = 0x01;
pub const SLINGSHOT: u8 = 0x06;
/// `ITEM_OCARINA_FAIRY`: Saria's gift. It goes on a C button and shows its icon (no ammo count); pressing that button starts free play (`scene_actors::ocarina`).
pub const OCARINA_FAIRY: u8 = 0x07;
/// [`CItem::ammo`] of an item without a count (the ocarina): the HUD draws its icon alone (`Interface_DrawAmmoCount` skips it).
pub const NO_COUNT: u8 = 0xFF;

/// The HUD icon index of each item id 0..=7 as a nibble (0xF: not a C item): stick 0, nut 1, slingshot 2, fairy ocarina 3. Each of
/// these items lives in the inventory slot of its own id (`gItemSlots`), so one word answers all three questions without a table.
const ICONS: u32 = 0x32FF_FF10;

/// The HUD icon index (0 stick, 1 nut, 2 slingshot, 3 fairy ocarina) of an item, if it has one.
#[inline(always)]
pub const fn icon_of(item: u8) -> Option<usize> {
    if item >= 8 {
        return None;
    }
    let icon = (ICONS >> (item as u32 * 4)) & 0xF;
    if icon == 0xF { None } else { Some(icon as usize) }
}

/// The inventory slot an item lives in (`gItemSlots`), if it is one of the Deku slice's C items.
#[inline(always)]
pub const fn slot_of(item: u8) -> Option<usize> {
    match icon_of(item) {
        Some(_) => Some(item as usize),
        None => None,
    }
}

/// The item a pause-menu grid slot holds, if it can go on a C button.
#[inline(always)]
pub const fn item_of_slot(slot: usize) -> Option<u8> {
    if slot < 8 && icon_of(slot as u8).is_some() { Some(slot as u8) } else { None }
}

/// What the HUD draws on one C button.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CItem {
    /// 0 empty, else `1 + icon index` (1 stick, 2 nut, 3 slingshot, 4 fairy ocarina).
    pub icon: u8,
    /// The count drawn under the icon; [`NO_COUNT`]: none.
    pub ammo: u8,
    /// The pack is full: the count is drawn green. An empty one is drawn grey.
    pub full: bool,
}

pub const EMPTY: CItem = CItem { icon: 0, ammo: 0, full: false };

/// `CUR_CAPACITY` of the item's pack: sticks, nuts and the bullet bag, from the upgrade field.
#[inline(always)]
pub fn capacity(upgrades: u32, item: u8) -> i16 {
    let (shift, table): (u32, [i16; 4]) = match item {
        STICK => (17, [0, 10, 20, 30]),
        NUT => (20, [0, 20, 30, 40]),
        SLINGSHOT => (14, [0, 30, 40, 50]),
        _ => return 0,
    };
    table[((upgrades >> shift) & 7).min(3) as usize]
}

/// The HUD's reading of C button `c` (0..=2). Its two callers are the HUD image and the pause image: each holds its own
/// copy (`hud::c_view`, `hud::paused_c_view`), so the body is not resident.
#[inline(always)]
pub fn view(button_items: &[u8; 4], ammo: &[i8; 16], upgrades: u32, c: usize) -> CItem {
    let item = button_items[1 + c];
    let Some(slot) = slot_of(item) else { return EMPTY };
    let count = i16::from(ammo[slot]).max(0);
    CItem {
        icon: 1 + icon_of(item).unwrap_or(0) as u8,
        ammo: if item == OCARINA_FAIRY { NO_COUNT } else { count.min(99) as u8 },
        full: count > 0 && count == capacity(upgrades, item),
    }
}

/// func_80083108 checks ocarinas separately from the general C-item restriction.
/// The opening's scenes leave bottles and trade items enabled.
#[inline(always)]
pub const fn c_enabled(restrictions: [u8; 3], item: u8) -> bool {
    match item {
        OCARINA_FAIRY | 0x08 => restrictions[1] & 0x0c == 0,
        0x14..=0x37 => true,
        _ => restrictions[2] & 3 == 0,
    }
}

/// Which of B, C-left, C-down and C-right (bits 0..3) `func_80083108` leaves enabled (`BTN_ENABLED`, alpha 255) under the scene's
/// `restrictions` (`sRestrictionFlags`): `bButton` 1 disables a B button holding anything but the slingshot, bow or bombchus (an
/// empty B stays enabled); `all` disables every C button but the ocarinas, bottles and trade items, empty ones too.
#[optimize(size)]
pub fn enabled(restrictions: [u8; 3], button_items: &[u8; 4]) -> u8 {
    let b_off = (restrictions[0] >> 4) & 3 == 1 && !matches!(button_items[0], 0x03 | 0x06 | 0x09 | NONE);
    let mut on = u8::from(!b_off);
    for c in 0..3 {
        if c_enabled(restrictions, button_items[1 + c]) {
            on |= 2 << c;
        }
    }
    on
}

/// func_80083108 disables B and every C slot for PLAYER_ENV_HAZARD_SWIMMING.
/// This is a temporary HUD state. Link keeps the items and can still press A to dive.
#[inline(always)]
pub fn gameplay_buttons(restrictions: [u8; 3], button_items: &[u8; 4], swimming: bool) -> u8 {
    if swimming { 0 } else { enabled(restrictions, button_items) }
}

/// Put `item` on C button `c` (0..=2) as the pause menu does: an item already on another C button trades
/// places with the one this button held.
#[inline(always)]
#[optimize(size)]
pub fn assign(button_items: &mut [u8; 4], slots: &mut [u8; 3], c: usize, item: u8) {
    let Some(slot) = slot_of(item) else { return };
    for other in 0..3 {
        if other != c && button_items[1 + other] == item {
            button_items[1 + other] = button_items[1 + c];
            slots[other] = slots[c];
        }
    }
    button_items[1 + c] = item;
    slots[c] = slot as u8;
}

/// Which C button (0..=2) has `item`, if any.
#[optimize(size)]
pub fn button_of(button_items: &[u8; 4], item: u8) -> Option<usize> {
    (0..3).find(|&c| button_items[1 + c] == item)
}

/// Whether a C press of `item` puts a Deku Stick in Link's hand away. Only the Slingshot does (its raise changes the held item);
/// a second stick press requests a melee attack. Nothing else does: an empty C button is ignored (`Player_ProcessItemButtons`
/// skips items at or above ITEM_NONE_FE), a Deku Nut is thrown through `Player_SetupAction` with `itemAction == heldItemAction`
/// (`func_8083C61C`), and the ocarinas take `Player_UseItem`'s cutscene-item branch, which keeps `heldItemAction` while the
/// ocarina plays and hands the stick back after it (`func_8008EC70`).
pub const fn puts_stick_away(item: u8) -> bool {
    item == SLINGSHOT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_restrictions_enable_buttons_as_func_80083108_does() {
        const HOUSE: [u8; 3] = [0x10, 0x10, 0x15];
        const FOREST: [u8; 3] = [0x00, 0x00, 0x10];
        // Kokiri Forest: everything enabled, empty buttons too.
        assert_eq!(enabled(FOREST, &[NONE; 4]), 0b1111);
        assert_eq!(enabled(FOREST, &[0x3B, NUT, STICK, NONE]), 0b1111);
        // A house: the C buttons off, empty or not; an empty B stays on, the sword on B does not.
        assert_eq!(enabled(HOUSE, &[NONE; 4]), 0b0001);
        assert_eq!(enabled(HOUSE, &[0x3B, NUT, NONE, NONE]), 0b0000);
        // The slingshot on B, a bottle and the fairy ocarina on C are left alone.
        assert_eq!(enabled(HOUSE, &[0x06, 0x14, 0x07, NUT]), 0b0111);
    }

    #[test]
    fn assigning_an_item_already_on_another_button_swaps_them() {
        let mut items = [0x3B, NONE, NONE, NONE];
        let mut slots = [NONE; 3];
        assign(&mut items, &mut slots, 0, NUT);
        assert_eq!((items[1], slots[0]), (NUT, 1));
        assign(&mut items, &mut slots, 1, STICK);
        assert_eq!(items, [0x3B, NUT, STICK, NONE]);
        // The stick moves to C-left: the nut goes to the button the stick left.
        assign(&mut items, &mut slots, 0, STICK);
        assert_eq!(items, [0x3B, STICK, NUT, NONE]);
        assert_eq!(slots, [0, 1, NONE]);
        // Putting an item on the button it is already on changes nothing.
        assign(&mut items, &mut slots, 0, STICK);
        assert_eq!(items, [0x3B, STICK, NUT, NONE]);
        // Items outside the slice are refused (Kokiri's Emerald, a quest item, is never a C item).
        assign(&mut items, &mut slots, 2, 0x6C);
        assert_eq!(items[3], NONE);
        // The Fairy Ocarina goes on any button and displaces what was there.
        assign(&mut items, &mut slots, 0, OCARINA_FAIRY);
        assert_eq!(items, [0x3B, OCARINA_FAIRY, NUT, NONE]);
        assert_eq!(slots, [7, 1, NONE]);
        assign(&mut items, &mut slots, 2, OCARINA_FAIRY);
        assert_eq!(items, [0x3B, NONE, NUT, OCARINA_FAIRY]);
        assert_eq!(slots, [NONE, 1, 7]);
        assign(&mut items, &mut slots, 1, OCARINA_FAIRY);
        assert_eq!(items, [0x3B, NONE, OCARINA_FAIRY, NUT]);
        assert_eq!(slots, [NONE, 7, 1]);
        assert_eq!(button_of(&items, NUT), Some(2));
        assert_eq!(button_of(&items, SLINGSHOT), None);
    }

    #[test]
    fn a_c_press_puts_a_stick_away_only_for_the_slingshot() {
        assert!(!puts_stick_away(OCARINA_FAIRY));
        assert!(!puts_stick_away(NUT));
        assert!(!puts_stick_away(NONE));
        assert!(puts_stick_away(SLINGSHOT));
    }

    #[test]
    fn only_the_four_c_items_have_icons_and_each_lives_in_its_own_slot() {
        for item in 0..=255u8 {
            let want = match item {
                STICK => Some(0),
                NUT => Some(1),
                SLINGSHOT => Some(2),
                OCARINA_FAIRY => Some(3),
                _ => None,
            };
            assert_eq!(icon_of(item), want, "item {item:#x}");
            assert_eq!(slot_of(item), want.map(|_| usize::from(item)));
            assert_eq!(item_of_slot(usize::from(item)), want.map(|_| item));
        }
    }

    #[test]
    fn the_hud_view_counts_ammo_and_marks_a_full_or_empty_pack() {
        let mut ammo = [0i8; 16];
        let items = [0x3B, STICK, NUT, SLINGSHOT];
        // Sticks: capacity 10 at level 1 (upgrade field bits 17..19).
        let upgrades = (1 << 17) | (1 << 20) | (1 << 14);
        ammo[0] = 10;
        ammo[1] = 7;
        ammo[6] = 0;
        assert_eq!(view(&items, &ammo, upgrades, 0), CItem { icon: 1, ammo: 10, full: true });
        assert_eq!(view(&items, &ammo, upgrades, 1), CItem { icon: 2, ammo: 7, full: false });
        assert_eq!(view(&items, &ammo, upgrades, 2), CItem { icon: 3, ammo: 0, full: false });
        assert_eq!(view(&[0x3B, NONE, 0x07, 0], &ammo, upgrades, 0), EMPTY);
        // The ocarina: its own icon and no count.
        assert_eq!(view(&[0x3B, NONE, OCARINA_FAIRY, 0], &ammo, upgrades, 1), CItem { icon: 4, ammo: NO_COUNT, full: false });
        assert_eq!(capacity(upgrades, SLINGSHOT), 30);
        assert_eq!(capacity(2 << 20, NUT), 30);
    }
}
