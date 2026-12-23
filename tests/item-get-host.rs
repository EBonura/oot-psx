//! Run with tools/player-check/run-tests.sh item_get_host.
use crate::{actors::{Entry, Oact}, chest_motion, pause, player, save, shield, shop_goods, shop_purchase};
use save::{inventory, item_get};
#[path = "../game/src/actors/chest.rs"]
pub(super) mod chest;
#[path = "../game/src/actors/chest_room.rs"]
mod chest_room;

// These fixtures use Q8 coordinates including sub-unit boundary cases.
fn player_at(pos: [i32; 3]) -> player::Player {
    let mut player = player::Player::new(pos.map(|v| v >> 8), 0);
    player.pos = pos;
    player
}

use inventory::{give, GrantError, Item};
use item_get::{ChestAnimation, Error, ItemGet, OfferSource, Presentation, Reward};
use save::{SaveContext, ITEM_NONE};

#[test]
fn original_source_review_is_bound_to_complete_reward_inputs() {
    let root = std::env::var_os("OOT_ORIGINAL_SOURCE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../third_party/oot").into());
    for (path, expected) in [
        ("src/code/z_parameter.c", 0xcd5c5ab8ef9a021f),
        (
            "src/overlays/actors/ovl_player_actor/z_player.c",
            0x8cfc9c16e4ccabd4,
        ),
        ("src/code/z_inventory.c", 0x2a2b6eb49af6fe00),
        ("include/item.h", 0x552c5de7fca34a39),
        (
            "src/overlays/actors/ovl_En_Md/z_en_md.c",
            0x402e6a980facb7cd,
        ),
        (
            "src/overlays/actors/ovl_En_Box/z_en_box.c",
            0xf23346943ed55169,
        ),
        (
            "src/overlays/actors/ovl_En_Box/z_en_box.h",
            0x17b7b8e7b42f596b,
        ),
    ] {
        let bytes =
            std::fs::read(root.join(path)).expect("original reward source required for review");
        let hash = bytes.into_iter().fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        assert_eq!(hash, expected, "original source changed: {path}");
    }
}

#[test]
fn earned_equipment_does_not_skip_pause_equipping_or_mido_action_gate() {
    let mut save = SaveContext::new_game();
    give(&mut save, Item::KokiriSword, None).unwrap();
    give(&mut save, Item::DekuShield, None).unwrap();
    assert_eq!(save.inventory.owned_equipment, 0x1111);
    assert_eq!(save.equipment.current, 0x1100);
    assert_eq!(save.equipment.button_items[0], ITEM_NONE);
    assert!(!inventory::mido_equipment_ready(&save));
    save.equipment.current |= 1;
    assert!(!inventory::mido_equipment_ready(&save));
    save.equipment.current |= 0x10;
    assert!(inventory::mido_equipment_ready(&save));
    assert!(!save.event_check(4).unwrap());
}

#[test]
fn chest_and_actor_duplicate_shield_contracts_differ() {
    let mut save = SaveContext::new_game();
    let first = item_get::resolve(-0x29, &save).unwrap();
    assert_eq!(
        (first.reward, first.text_id),
        (Reward::Item(Item::DekuShield), 0x4c)
    );
    give(&mut save, Item::DekuShield, None).unwrap();
    let chest = item_get::resolve(-0x29, &save).unwrap();
    assert_eq!(
        (chest.original_get_id, chest.reward, chest.text_id),
        (0x4d, Reward::BlueRupee, 0xcc)
    );
    let actor = item_get::resolve(0x29, &save).unwrap();
    assert_eq!(chest.source, OfferSource::Chest);
    assert_eq!(actor.source, OfferSource::Actor);
    assert_eq!(actor.reward, Reward::Item(Item::DekuShield));
    assert_eq!(actor.presentation, Presentation::Immediate);
    give(&mut save, Item::KokiriSword, None).unwrap();
    let sword = item_get::resolve(-0x27, &save).unwrap();
    assert_eq!(sword.reward, Reward::Item(Item::KokiriSword));
    assert_eq!(sword.chest_animation, ChestAnimation::Short);
}

#[test]
fn item_award_occurs_once_at_presentation_and_reserves_owner() {
    let mut save = SaveContext::new_game();
    let mut flow = ItemGet::new();
    let contract = flow.accept(7, -0x05, &save).unwrap();
    assert_eq!(
        (contract.text_id, contract.chest_animation),
        (0x30, ChestAnimation::Long)
    );
    assert_eq!(save.inventory.items[6], ITEM_NONE);
    assert_eq!(flow.owner(), Some(7));
    assert_eq!(flow.accept(8, -0x41, &save), Err(Error::Busy));
    assert!(!flow.cancel_unawarded(8));
    assert_eq!(flow.finish(), Err(Error::NoAcceptedReward));
    flow.award(&mut save, None).unwrap();
    assert_eq!((save.inventory.items[6], save.inventory.ammo[6]), (6, 30));
    save.inventory.ammo[6] = 23;
    assert_eq!(flow.award(&mut save, None), Err(Error::AlreadyAwarded));
    assert_eq!(save.inventory.ammo[6], 23);
    assert!(!flow.cancel_unawarded(7));
    flow.finish().unwrap();
    assert_eq!(flow.owner(), None);
}

#[test]
fn failed_reward_keeps_transaction_retryable_and_dungeon_scoped() {
    let mut save = SaveContext::new_game();
    let mut flow = ItemGet::new();
    flow.accept(9, -0x41, &save).unwrap();
    assert_eq!(
        flow.award(&mut save, None),
        Err(Error::Award(GrantError::MissingDungeon))
    );
    assert_eq!(save.inventory.dungeon_items, [0; 20]);
    flow.award(&mut save, Some(0)).unwrap();
    assert_eq!(save.inventory.dungeon_items[0], 4);
    assert_eq!(save.inventory.dungeon_items[1], 0);
    flow.finish().unwrap();
    give(&mut save, Item::Compass, Some(0)).unwrap();
    assert_eq!(save.inventory.dungeon_items[0], 6);
    assert_eq!(
        give(&mut save, Item::SmallKey, Some(19)),
        Err(GrantError::DungeonOutOfRange)
    );
    give(&mut save, Item::SmallKey, Some(0)).unwrap();
    give(&mut save, Item::SmallKey, Some(0)).unwrap();
    assert_eq!(save.inventory.dungeon_keys[0], 2);
    assert_eq!(save.inventory.dungeon_keys[1], -1);
}

#[test]
fn slingshot_and_seed_rewards_preserve_upgrade_fields_and_first_seed_flag() {
    let mut save = SaveContext::new_game();
    save.inventory.upgrades = 2 << 17;
    give(&mut save, Item::Slingshot, None).unwrap();
    assert_eq!(save.inventory.upgrades, (2 << 17) | (1 << 14));
    save.inventory.ammo[6] = 28;
    assert_eq!(
        give(&mut save, Item::DekuSeeds, None)
            .unwrap()
            .previous_item,
        ITEM_NONE
    );
    assert_eq!(save.inventory.ammo[6], 30);
    assert!(save.item_get(0x13).unwrap());
    save.inventory.upgrades = (save.inventory.upgrades & !(7 << 14)) | (3 << 14);
    save.inventory.ammo[6] = 24;
    assert_eq!(
        give(&mut save, Item::DekuSeeds30, None)
            .unwrap()
            .previous_item,
        0x58
    );
    assert_eq!(save.inventory.ammo[6], 50);
    assert_eq!((save.inventory.upgrades >> 17) & 7, 2);
}

#[test]
fn first_and_repeated_ammo_rewards_use_original_slot_and_capacity() {
    let mut save = SaveContext::new_game();
    assert_eq!(
        give(&mut save, Item::DekuSticks5, None)
            .unwrap()
            .previous_item,
        ITEM_NONE
    );
    assert_eq!((save.inventory.items[0], save.inventory.ammo[0]), (0, 5));
    assert_eq!(
        give(&mut save, Item::DekuSticks10, None)
            .unwrap()
            .previous_item,
        0
    );
    assert_eq!(save.inventory.ammo[0], 10);
    save.inventory.upgrades = (save.inventory.upgrades & !(7 << 17)) | (2 << 17);
    give(&mut save, Item::DekuSticks10, None).unwrap();
    assert_eq!(save.inventory.ammo[0], 20);
    give(&mut save, Item::DekuNuts10, None).unwrap();
    assert_eq!((save.inventory.items[1], save.inventory.ammo[1]), (1, 10));
    give(&mut save, Item::DekuNuts10, None).unwrap();
    give(&mut save, Item::DekuNut, None).unwrap();
    assert_eq!(save.inventory.ammo[1], 20);
}

#[test]
fn unsupported_ids_and_invalid_state_cannot_fabricate_rewards() {
    let mut save = SaveContext::new_game();
    let mut flow = ItemGet::new();
    for id in [0, i16::MIN, 0x7fff, -0x7fff, 0x3d] {
        assert_eq!(
            flow.accept(1, id, &save),
            Err(Error::UnsupportedGetItem(id))
        );
        assert_eq!(flow.owner(), None);
    }
    assert_eq!(
        Item::from_original(0xff),
        Err(GrantError::UnsupportedItem(0xff))
    );
    save.inventory.upgrades = 7 << 14;
    assert_eq!(
        give(&mut save, Item::DekuSeeds, None),
        Err(GrantError::InvalidUpgrade)
    );
    assert!(!save.item_get(0x13).unwrap());
    assert_eq!(save.inventory.items[6], ITEM_NONE);
    assert_eq!(save.inventory.ammo[6], 0);
}

#[test]
fn cancellation_and_duplicate_rupee_award_do_not_double_pay() {
    let mut save = SaveContext::new_game();
    let mut flow = ItemGet::new();
    flow.accept(3, -0x27, &save).unwrap();
    assert!(flow.cancel_unawarded(3));
    assert_eq!(save.inventory.owned_equipment, 0x1100);
    flow.accept(4, 0x4d, &save).unwrap();
    flow.award(&mut save, None).unwrap();
    assert_eq!(flow.award(&mut save, None), Err(Error::AlreadyAwarded));
    save.fill_wallet(0);
    assert_eq!(save.rupees(), 5);
}

#[test]
fn production_save_entry_uses_original_wallet_capacities() {
    let mut save = SaveContext::new_game();
    for (level, expected) in [(0, 99), (1, 200), (2, 500), (3, 500)] {
        save.reset_new_game();
        save.inventory.upgrades = level << 12;
        save.fill_wallet(u16::MAX);
        assert_eq!(save.rupees(), expected);
        save.fill_wallet(5);
        assert_eq!(save.rupees(), expected);
    }
    save.give_item(0x3b, None).unwrap();
    assert_eq!(save.inventory.owned_equipment & 1, 1);
    assert!(!save.mido_equipment_ready());
}

#[test]
fn chest_native_offer_uses_strict_local_box_and_facing() {
    let save = SaveContext::new_game();
    let flags = save.enter_scene(0x55).unwrap();
    let chest = chest::Chest::new(0x27 << 5, &flags).unwrap();
    assert!(chest.offers([0, 0, -256], true));
    assert!(!chest.offers([0, 0, -256], false));
    for pos in [
        [20 * 256, 0, -256],
        [-20 * 256, 0, -256],
        [0, 10 * 256, -256],
        [0, -10 * 256, -256],
        [0, 0, 0],
        [0, 0, -50 * 256],
    ] {
        assert!(!chest.offers(pos, true));
    }
    assert!(chest.offers([20 * 256 - 1, 10 * 256 - 1, -50 * 256 + 1], true));
    // EnBoxType 2 (decorated big) and 5 (small) have the same offer rules as 0.
    for kind in [2, 5] {
        let variant = chest::Chest::new((kind << 12) | (0x27 << 5), &flags).unwrap();
        assert_eq!(variant, chest);
        assert!(variant.offers([0, 0, -256], true));
        assert!(!variant.offers([0, 0, -256], false));
    }
    for kind in [1, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15] {
        assert_eq!(
            chest::Chest::new((kind << 12) | (0x27 << 5), &flags),
            Err(chest::Error::UnsupportedType(kind as u8))
        );
    }
}

#[test]
fn chest_sets_treasure_at_opening_but_awards_only_on_presentation() {
    let mut save = SaveContext::new_game();
    let mut flags = save.enter_scene(0x55).unwrap();
    let params = (0x27 << 5) | 3;
    let mut chest = chest::Chest::new(params, &flags).unwrap();
    let mut flow = ItemGet::new();
    chest
        .begin_open(5, &mut flow, &mut flags, &save, |_| true)
        .unwrap();
    assert!(flags.chest(3).unwrap());
    assert_eq!(chest.state(), chest::State::Opening);
    assert_eq!(save.inventory.owned_equipment & 1, 0);
    flow.award(&mut save, None).unwrap();
    chest.finish_open_animation().unwrap();
    assert_eq!(chest.state(), chest::State::Open);
    assert_eq!(save.inventory.owned_equipment & 1, 1);
    assert_eq!(
        chest.begin_open(5, &mut flow, &mut flags, &save, |_| true),
        Err(chest::Error::NotReady)
    );
    save.leave_scene(0x55, &flags).unwrap();
    let reconstructed = chest::Chest::new(params, &save.enter_scene(0x55).unwrap()).unwrap();
    assert_eq!(reconstructed.state(), chest::State::Open);
}

#[test]
fn missing_resolved_chest_presentation_preserves_owner_and_treasure() {
    let mut save = SaveContext::new_game();
    save.give_item(0x3e, None).unwrap();
    let mut flags = save.enter_scene(0x55).unwrap();
    let mut chest = chest::Chest::new((0x29 << 5) | 4, &flags).unwrap();
    let mut flow = ItemGet::new();
    let result = chest.begin_open(7, &mut flow, &mut flags, &save, |contract| {
        assert_eq!(contract.text_id, 0xcc);
        false
    });
    assert_eq!(result, Err(chest::Error::UnavailablePresentation));
    assert_eq!(flow.owner(), None);
    assert!(!flags.chest(4).unwrap());
    assert_eq!(chest.state(), chest::State::Closed);
}

#[test]
fn original_room_placement_offer_rejects_world_boundaries_and_inactive_rooms() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/scenes/spot04_room_2.oact")).unwrap();
    let actors = Oact::new(&bytes).unwrap();
    let save = SaveContext::new_game();
    let flags = save.enter_scene(0x55).unwrap();
    let room = chest_room::ChestRoom::from_oact(0x55, 2, &actors, &flags).unwrap();
    let placed = room.chest.as_ref().unwrap();
    assert_eq!(placed.placement, 11);
    assert_eq!(placed.entry.pos(), [-232, 178, 2245]);
    let base = placed.entry.pos().map(|v| v * 256);
    let offer = |offset: [i32; 3]| {
        let player = player_at([
            base[0] + offset[0],
            base[1] + offset[1],
            base[2] + offset[2],
        ]);
        room.offers(&player, 0x55, 2)
    };
    assert!(offer([0, 0, -256]));
    assert!(offer([0, 0, -50 * 256 + 1]));
    assert!(!offer([0, 0, -50 * 256]));
    // EnBox_WaitOpen accepts the rectangle, then Actor_OfferGetItemNearby
    // applies its own strict 50-unit radius. 14² + 48² = 50².
    for side in [1,-1] {
        assert!(!offer([side*19*256, 0, -49*256]));
        assert!(!offer([side*14*256, 0, -48*256]));
        assert!(offer([side*(14*256-1), 0, -48*256]));
    }
    assert!(!offer([0, 0, 0]));
    assert!(!offer([20 * 256, 0, -40 * 256]));
    assert!(!offer([-20 * 256, 0, -40 * 256]));
    assert!(!offer([0, 10 * 256, -256]));
    assert!(!offer([0, -10 * 256, -256]));
    assert!(offer([20 * 256 - 1, 10 * 256 - 1, -40 * 256]));
    let player = player_at([base[0], base[1], base[2] - 256]);
    assert!(!room.offers(&player, 0x55, 0));
    assert!(!room.offers(&player, 0x34, 2));
}

#[test]
fn chest_movement_uses_native_age_reset_then_raw_world_axes() {
    let mut player = player_at([1000, 2000, 3000]);
    let motion = chest_motion::ChestMotion::begin(&player);
    motion.apply(&mut player, [-36, 2161, 0]);
    assert_eq!(player.pos, [1000, 2000, 3000]);
    motion.apply(&mut player, [64, 2261, 100]);
    assert_eq!(player.pos, [1256, 2256, 3256]);
    motion.apply(&mut player, [64, 2261, 100]);
    assert_eq!(player.pos, [1256, 2256, 3256]);
    motion.finish(&mut player, 0x4000);
    assert_eq!(player.shape_yaw, 0x4000);
    assert_eq!(player.yaw, 0x4000);
}

// State-level integration only: collection events supply the wallet here;
// actual sword/cut/ordinary pickup route remains a guest qualification.
#[test]
fn paid_shield_pause_models_and_mido_gate_survive_scene_handoff() {
    let mut save = SaveContext::new_game();
    let mut reward = ItemGet::new();
    reward.accept(3, -0x27, &save).unwrap();
    reward.award(&mut save, None).unwrap();
    reward.finish().unwrap();
    assert_eq!(save.inventory.owned_equipment, 0x1101);
    assert_eq!(pause::EquipmentSlot { row: 0, value: 1 }.equip(&mut save, pause::Age::Child), pause::EquipResult::Equipped);
    for _ in 0..40 { save.fill_wallet(1); }
    let mut purchase = shop_purchase::Purchase::new();
    purchase.offer(7, 0, &save, |_| true).unwrap();
    purchase.accept_by_player(7, &mut reward, &save).unwrap();
    purchase.award_at_textbox_start(7, &mut reward, &mut save).unwrap();
    assert_eq!(save.inventory.owned_equipment, 0x1111);
    assert_eq!(save.equipment.current, 0x1101);
    assert!(!shield::Equipment::read(&save, true).deku);
    assert!(!save.mido_equipment_ready());
    purchase.finish_reward_and_charge(7, &mut reward, &mut save).unwrap();
    for _ in 0..40 { save.update_rupees(); }
    purchase.close_paid(&mut reward).unwrap();
    assert_eq!(save.rupees(), 0);
    assert_eq!(pause::EquipmentSlot { row: 1, value: 1 }.equip(&mut save, pause::Age::Child), pause::EquipResult::Equipped);
    assert_eq!(save.equipment.current, 0x1111);
    let gear = shield::Equipment::read(&save, true);
    assert!(gear.deku && gear.kokiri_on_b);
    assert_eq!(shield::models(gear, false, false).unwrap().back, shield::Back::ShieldSwordAndSheath);
    assert!(save.mido_equipment_ready());
    assert!(!save.event_check(4).unwrap()); // equipment never opens Mido by itself
    let shop_flags = save.enter_scene(0x2d).unwrap();
    save.leave_scene(0x2d, &shop_flags).unwrap();
    let _forest_flags = save.enter_scene(0x55).unwrap();
    assert_eq!((save.rupees(), save.inventory.owned_equipment, save.equipment.current), (0, 0x1111, 0x1111));
    assert!(!save.event_check(4).unwrap());
    assert_eq!(shop_goods::can_buy(0, &save), shop_goods::CanBuy::CantGetNow);
}
