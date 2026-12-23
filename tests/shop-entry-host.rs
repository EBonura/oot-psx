#[allow(dead_code)]
mod fixed {
    pub fn div_i64_i32(a: i64, b: i32) -> i32 { (a / i64::from(b)) as i32 }
}
#[allow(dead_code)]
#[path = "../game/src/collision.rs"]
mod collision;
#[allow(dead_code)]
#[path = "../game/src/scene_runtime.rs"]
mod scene_runtime;

#[test]
fn owner_rom_scene_assets_match_native_shop_pair() {
    let shop_bytes = std::fs::read("data/scenes/kokiri_shop_scene.col").unwrap();
    let village_bytes = std::fs::read("data/scenes/spot04_scene.col").unwrap();
    let shop = collision::Col::new(&shop_bytes).unwrap();
    let village = collision::Col::new(&village_bytes).unwrap();
    assert!(shop.polys().iter().enumerate().any(|(i, _)| shop.exit_entrance(i as u16) == Some(0x266)));
    assert!(village.polys().iter().enumerate().any(|(i, _)| village.exit_entrance(i as u16) == Some(0x0c1)));
    let spawn = std::fs::read("data/scenes/kokiri_shop_scene.spawns").unwrap();
    assert_eq!(spawn.len(), 12);
    let words: Vec<_> = spawn.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    assert_eq!(words, [0, 0, 109, 0, -32768, 0]);
    let bg = std::fs::read("data/rooms/kokiri_shop_room_0.bg").unwrap();
    assert_eq!(&bg[..8], b"OBG1\x40\x01\xf0\x00");
    assert_eq!(bg.len(), 8 + 320 * 240 * 2);
    for (label, col, entrance) in [("village", &village, 0x0c1), ("shop", &shop, 0x266)] {
        for (i, poly) in col.polys().iter().enumerate() {
            if col.exit_entrance(i as u16) == Some(entrance) {
                let vertices = col.vertices();
                let points = [poly.v0, poly.v1, poly.v2].map(|j| {
                    let v = &vertices[(j & 0x1fff) as usize]; [v.x, v.y, v.z]
                });
                println!("{label} exit poly{i}: {points:?}");
            }
        }
    }
}

#[path = "../game/src/save.rs"]
mod save;

#[test]
fn shop_handoff_preserves_play_owned_state_and_distinct_scene_flags() {
    let mut save = save::SaveContext::new_game();
    save.fill_wallet(7);
    let mut village = save.enter_scene(0x55).unwrap();
    village.set_switch(3, true).unwrap();
    save.leave_scene(0x55, &village).unwrap();
    let mut shop = save.enter_scene(0x2d).unwrap();
    assert!(!shop.switch(3).unwrap());
    shop.set_switch(4, true).unwrap();
    save.leave_scene(0x2d, &shop).unwrap();
    let village = save.enter_scene(0x55).unwrap();
    assert!(village.switch(3).unwrap());
    assert!(!village.switch(4).unwrap());
    assert_eq!(save.rupees(), 7);
    assert_eq!(save.inventory.owned_equipment, 0x1100);
    assert_eq!(save.equipment.current, 0x1100);
}
