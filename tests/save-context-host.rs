#[path = "../game/src/save.rs"]
mod save;
#[path = "../game/src/scene_runtime.rs"]
mod scene_runtime;

use save::*;

#[test]
fn fresh_save_uses_original_inventory_and_equipment_defaults() {
    let mut s = SaveContext::new_game();
    assert_eq!((s.health, s.health_capacity, s.rupees()), (0x30, 0x30, 0));
    assert_eq!(s.inventory.items, [ITEM_NONE; 24]);
    assert_eq!(s.inventory.ammo, [0; 16]);
    assert_eq!(s.inventory.dungeon_keys, [-1; 19]);
    assert_eq!(s.inventory.owned_equipment, 0x1100);
    assert_eq!(s.equipment.current, 0x1100);
    assert_eq!(s.equipment.button_items, [ITEM_NONE; 4]);
    assert_eq!(s.equipment.c_button_slots, [ITEM_NONE; 3]);
    assert!(s.info(0x1d0).unwrap());
    assert!(!s.info(0x1cf).unwrap());
    assert!(!s.info(0x1d1).unwrap());
    assert_eq!(s.enter_scene(0x05).unwrap().saved.switch, 0x40000000);
    assert_eq!(s.enter_scene(0x04).unwrap().saved.switch, 0);
    s.inventory.owned_equipment |= 0x10;
    assert_eq!(s.equipment.current, 0x1100);
    s.equipment.current |= 0x10;
    assert_eq!(s.inventory.owned_equipment, 0x1110);
    s.equipment.current &= !0x100;
    assert_eq!(s.inventory.owned_equipment, 0x1110);
    assert_eq!(s.equipment.current, 0x1010);
}

#[test]
fn reset_restores_post_table_defaults_and_clears_previous_progress() {
    let mut s = SaveContext::new_game();
    s.fill_wallet(50);
    s.health = 1;
    s.inventory.items[0] = 0;
    s.inventory.dungeon_keys[0] = 5;
    s.equipment.current = 0;
    s.set_info(0x1d0, false).unwrap();
    s.set_event_check(1, true).unwrap();
    s.set_item_get(1).unwrap();
    let mut a = s.enter_scene(0x05).unwrap();
    a.set_switch(30, false).unwrap();
    a.set_chest(3).unwrap();
    s.leave_scene(0x05, &a).unwrap();
    s.reset_new_game();
    assert_eq!((s.health, s.health_capacity, s.rupees()), (0x30, 0x30, 0));
    assert_eq!(s.inventory.items, [ITEM_NONE; 24]);
    assert_eq!(s.inventory.dungeon_keys, [-1; 19]);
    assert_eq!(s.equipment.current, 0x1100);
    assert!(s.info(0x1d0).unwrap());
    assert!(!s.event_check(1).unwrap());
    assert!(!s.item_get(1).unwrap());
    let a = s.enter_scene(0x05).unwrap();
    assert_eq!(a.saved.switch, 0x40000000);
    assert_eq!(a.saved.chest, 0);
}

#[test]
fn pickup_saturates_without_integer_overflow() {
    let mut s = SaveContext::new_game();
    s.fill_wallet(1);
    s.fill_wallet(5);
    s.fill_wallet(20);
    assert_eq!(s.rupees(), 26);
    s.fill_wallet(u16::MAX);
    assert_eq!(s.rupees(), 99);
}

#[test]
fn persistent_flags_survive_reconstruction_but_temporary_flags_reset() {
    let mut s = SaveContext::new_game();
    let kokiri = scene_runtime::SceneId::Kokiri.original_id();
    let house = scene_runtime::SceneId::LinkHome.original_id();
    assert_eq!((kokiri, house), (0x55, 0x34));
    {
        let mut a = s.enter_scene(kokiri).unwrap();
        a.set_switch(31, true).unwrap();
        a.set_switch(32, true).unwrap();
        a.set_collectible(31).unwrap();
        a.set_collectible(32).unwrap();
        a.set_chest(31).unwrap();
        a.set_clear(31, true).unwrap();
        a.set_temp_clear(31, true).unwrap();
        s.leave_scene(kokiri, &a).unwrap();
    }
    let mut a = s.enter_scene(house).unwrap();
    assert!(!a.switch(31).unwrap());
    a.set_switch(1, true).unwrap();
    s.leave_scene(house, &a).unwrap();
    let a = s.enter_scene(kokiri).unwrap();
    assert!(a.switch(31).unwrap());
    assert!(!a.switch(32).unwrap());
    assert!(a.collectible(31).unwrap());
    assert!(!a.collectible(32).unwrap());
    assert!(a.chest(31).unwrap());
    assert!(a.clear(31).unwrap());
    assert!(!a.temp_clear(31).unwrap());
    assert!(!a.switch(1).unwrap());
    assert!(s.enter_scene(house).unwrap().switch(1).unwrap());
}

#[test]
fn flag_boundaries_reject_out_of_range_and_preserve_neighbors() {
    let mut a = ActiveSceneFlags::new(SavedSceneFlags::EMPTY);
    a.set_collectible(0).unwrap();
    assert!(!a.collectible(0).unwrap());
    a.set_switch(63, true).unwrap();
    assert!(a.switch(63).unwrap());
    assert_eq!(a.set_switch(64, true), Err(FlagError::OutOfRange));
    assert_eq!(a.switch(255), Err(FlagError::OutOfRange));
    assert_eq!(a.set_collectible(64), Err(FlagError::OutOfRange));
    assert_eq!(a.set_chest(32), Err(FlagError::OutOfRange));
    a.set_switch(63, false).unwrap();
    assert!(!a.switch(63).unwrap());
    let mut s = SaveContext::new_game();
    assert!(s.enter_scene(123).is_ok());
    assert!(s.enter_scene(124).is_err());
    assert_eq!(s.leave_scene(124, &a), Err(FlagError::OutOfRange));
}

#[test]
fn global_word_masks_are_independent_and_bounded() {
    let mut s = SaveContext::new_game();
    for flag in [0, 15, 16, 223] { s.set_event_check(flag, true).unwrap(); }
    assert!(s.event_check(15).unwrap());
    assert!(!s.event_check(14).unwrap());
    s.set_event_check(15, false).unwrap();
    assert!(!s.event_check(15).unwrap());
    assert!(s.event_check(16).unwrap());
    assert_eq!(s.set_event_check(224, true), Err(FlagError::OutOfRange));
    s.set_item_get(63).unwrap();
    assert!(s.item_get(63).unwrap());
    assert_eq!(s.set_item_get(64), Err(FlagError::OutOfRange));
    s.set_info(479, true).unwrap();
    assert!(s.info(479).unwrap());
    assert_eq!(s.set_info(480, true), Err(FlagError::OutOfRange));
    assert!(!s.event_check(63).unwrap());
}
