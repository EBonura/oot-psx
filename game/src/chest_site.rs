//! What the chest flow reads out of an En_Box placement and a get-item id, as data: no scene, room or item is named in the flow itself.
//! `params` of a placement: bits 12..15 chest type, 5..11 get-item id (negated for a chest offer), 0..4 treasure flag
//! (`z_en_box.h`: `ENBOX_TYPE_*`).

use crate::save::{item_get, SaveContext};

/// The actor id of En_Box in a room's actor list.
pub const BOX_ACTOR: u16 = 0x000a;

/// How a chest is built and drawn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// `ENBOX_TYPE_BIG_DEFAULT`: the big chest, always present.
    Big,
    /// `ENBOX_TYPE_DECORATED_BIG`: the boss-key chest, the big chest's model with the decorated front.
    BossKey,
    /// `ENBOX_TYPE_SMALL`: the small chest, the big chest's skeleton drawn at half the size ([`scale_percent`]).
    Small,
}

/// The chest types the flow knows; the appear-on-condition types (room clear, switch flag, songs) are not ported.
pub fn kind(params: u16) -> Option<Kind> {
    match params >> 12 {
        0 => Some(Kind::Big),
        2 => Some(Kind::BossKey),
        5 => Some(Kind::Small),
        _ => None,
    }
}

/// Whether the actor can be made and drawn today (the types [`kind`] knows).
pub fn admitted(params: u16) -> bool {
    kind(params).is_some()
}

/// How many En_Box a room holds at once (`box_actor::Chests`): the Deku Tree's rooms 2 and 10 have a big chest and a small one, Mido's
/// house four small ones.
pub const CHESTS: usize = 4;

/// `Actor_SetScale` of the type (`EnBox_Init`) in hundredths of the model's 0.01: the big chests 100, the small ones 50 (0.005).
pub fn scale_percent(kind: Kind) -> i32 {
    match kind {
        Kind::Small => 50,
        Kind::Big | Kind::BossKey => 100,
    }
}

/// `Actor_SetFocus` (`EnBox_Update`): the focus 40 over a big chest, 20 over a small one.
pub fn focus_height(kind: Kind) -> i32 {
    match kind {
        Kind::Small => 20,
        Kind::Big | Kind::BossKey => 40,
    }
}

/// `EnBox_WaitOpen`: a long opening (`unk_1F4 > 0`, the reward's `CHEST_ANIM_LONG`) of a big chest spawns the light (`Demo_Tre_Lgt`) and plays
/// the chest fanfare; a small chest never does, whatever its reward.
pub fn light_and_fanfare(kind: Kind, long: bool) -> bool {
    long && kind != Kind::Small
}

/// The chest's opening clip in the cooked chest skeleton (`data/actors/chest.skm`: `--anim-off 0x128,0x43C`): `sAnimations[(unk_1F4 < 0 ? 2 :
/// 0) + linkAge]` for the child is gTreasureChestAnim_000128 (clip 0) for a long opening and gTreasureChestAnim_00043C (clip 1) for a short one.
pub fn open_clip(long: bool) -> usize {
    usize::from(!long)
}

/// The original get-item id a placement holds (`GI_*`).
pub fn get_item_id(params: u16) -> u8 {
    ((params >> 5) & 127) as u8
}

/// The treasure flag (`SCENE_FLAGS chest`) the placement sets when opened.
pub fn treasure_flag(params: u16) -> u8 {
    (params & 31) as u8
}

/// The text a chest placement's reward opens with, 0 when its get-item is not in the table.
pub fn text_id(params: Option<u16>, save: &SaveContext) -> u16 {
    params.and_then(|p| item_get::resolve(-i16::from(get_item_id(p)), save).ok()).map_or(0, |contract| contract.text_id)
}

/// The dungeon (map index) a chest reward counts for: the keys, compass and map of the Deku Tree and Gohma's lair are the Deku Tree's.
pub fn dungeon_of(scene: crate::scene_runtime::SceneId) -> Option<u8> {
    use crate::scene_runtime::SceneId;
    match scene {
        SceneId::DekuTree | SceneId::DekuBoss => Some(0),
        _ => None,
    }
}

/// The chest bundle of a Kokiri house whose actor list places En_Box (original scene id): the chest skeleton and collision, then
/// [`HOUSE_PARTS`]. Only Mido's house (kokiri_home4, 0x28) has chests: four small ones (0x59A0/0x59A1 blue rupees, 0x5982 a green one,
/// 0x5903 a recovery heart), read with the house kit (`gameplay_objects::Models::load`), so the house needs no room kit.
pub fn house_bundle(scene: u8) -> Option<u32> {
    (scene == 0x28).then_some(HOUSE_CHEST_BUNDLE)
}

/// The house chest bundle chunk (`Makefile`, pack-assets: the chest skeleton 33, the collision 132, then [`HOUSE_PARTS`]).
pub const HOUSE_CHEST_BUNDLE: u32 = 266;

/// The parts of a house chest bundle after the chest skeleton and collision: the get-item models of the green and the blue rupee
/// (object_gi_rupy, `GetItem_DrawSmallRupee`), then the messages of the green rupee, the blue rupee and the recovery heart. The heart's
/// model is the house kit's own placed heart (`gameplay_objects::HEART_GET`).
pub const HOUSE_PARTS: [HousePart; 5] = [HousePart::Model(0x4c), HousePart::Model(0x4d), HousePart::Text(0x6f), HousePart::Text(0xcc), HousePart::Text(0x55)];

/// A part of a house chest bundle (see [`HOUSE_PARTS`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HousePart {
    /// A get-item model, by get-item id.
    Model(u8),
    /// A message, by text id.
    Text(u16),
}

/// The scale a get-item model is held up at (`Player_DrawGetItemImpl`: 0.2, in Q12), times the draw function's own: the small rupees'
/// `GetItem_DrawSmallRupee` applies `Matrix_Scale(0.7)` first.
pub fn held_scale_q12(get_item: u8) -> i32 {
    if matches!(get_item, 0x4c | 0x4d) { 819 * 7 / 10 } else { 819 }
}

/// Whether the reward's model and message come with the room kit (see [`reward_bundle`]).
pub fn is_kit_reward(get_item: u8) -> bool {
    get_item == 0x05 || get_item == 0x3f || (0x40..=0x42).contains(&get_item) || get_item == 0x48
}

/// The kit bundle of a chest whose reward has a cooked model and message: one chunk holding the chest set ([`KIT_PARTS`]), the reward's model and its
/// message, in that order (the `Makefile` builds them, pack-assets). The items whose model and text live in the resident image (the sword, the
/// stick, the nut, the shield) have none: they are read from there, and their chests use [`PLAIN_KIT_BUNDLE`].
pub fn reward_bundle(get_item: u8) -> Option<u32> {
    match get_item {
        0x05 => Some(252), // Slingshot: gGiSlingshotDL, text 0x30
        0x41 => Some(253), // Dungeon Map: gGiDungeonMapDL, text 0x66
        0x40 => Some(254), // Compass: gGiCompassDL + glass, text 0x67
        0x42 => Some(255), // Small key: gGiSmallKeyDL, text 0x60
        0x3f => Some(256), // Boss key: gGiBossKeyDL + gem, text 0xc7
        0x48 => Some(257), // Recovery Heart: gGiRecoveryHeartDL, text 0x55
        _ => None,
    }
}

/// A model a Deku Tree room's own bundle carries (cooked from the ROM like every model; `Makefile`, the room bundles).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoomModel {
    /// `gGoldenTorchDL` (Obj_Syokudai type 0).
    GoldenTorch,
    /// `gTimedTorchDL` (Obj_Syokudai type 1).
    TimedTorch,
    /// `gDTRisingPlatformsDL` (Bg_Ydan_Hasi type 2).
    RisingPlatforms,
    /// `gDTSlidingPlatformDL` (Bg_Ydan_Hasi type 0).
    SlidingPlatform,
    /// `gDTRollingSpikeTrapDL` (Bg_Ydan_Maruta type 0).
    SpikeLog,
    /// `gDTWaterPlaneDL` (Bg_Ydan_Hasi type 1).
    WaterPlane,
    /// `gDTFallingLadderDL` (Bg_Ydan_Maruta type 1).
    FallingLadder,
    /// `gCollapsingPlatformDL` (Obj_Lift).
    CollapsingPlatform,
    /// `object_bwall_DL_000040` (Bg_Breakwall wall types 0 and 1).
    BombableWall,
}

/// The models a Deku Tree room's bundle carries, in part order (model `k` is part [`room_model_part`]). A room with a bundle of its own
/// ([`list_bundle`]) has it in its actor list chunk (`CHUNK_YDAN_ACTORS + room`): the room change reads the list and the models with the one read
/// it already made for the list, so no seek is added. Room 2, whose Slingshot chest is admitted, has them after the chest set and the reward in
/// the Slingshot's kit bundle (the only chest that holds it), so its one kit read brings them too.
pub fn room_models(room: u8) -> &'static [RoomModel] {
    use RoomModel::*;
    match room {
        2 => &[FallingLadder, CollapsingPlatform],
        3 => &[GoldenTorch],
        5 => &[SlidingPlatform, SpikeLog, WaterPlane],
        6 => &[TimedTorch],
        7 => &[BombableWall],
        10 => &[TimedTorch, RisingPlatforms],
        _ => &[],
    }
}

/// Rooms without an admitted chest whose actor list also carries models, eggs or dive clips.
pub fn list_bundle(room: u8) -> bool {
    matches!(room, 5 | 6 | 7 | 8 | 9)
}

/// The room whose models a chest's kit bundle carries after the chest set and the reward: the one room each of these chests stands in (room 2
/// the Slingshot's, room 10 the Compass's, room 3 the only chest of its own, a small recovery heart chest), so the room's one kit read brings its
/// models too. Every other recovery heart chest (Kokiri Forest's houses) reads the same bundle and leaves room 3's torch stand unused.
pub fn kit_room(get_item: u8) -> Option<u8> {
    match get_item {
        0x05 => Some(2),
        0x40 => Some(10),
        0x48 => Some(3),
        _ => None,
    }
}

/// Whether a chest's kit bundle also carries the room's second reward after its models: the recovery heart's message (text 0x55) for the small
/// chest that stands beside the big one (rooms 2 and 10). Its model is the Dungeon kit's placed heart ([`heart_reward`]).
pub fn kit_heart(get_item: u8) -> bool {
    matches!(get_item, 0x05 | 0x40)
}

/// The room whose kit bundle `bundle` carries a heart after the room's models ([`kit_heart`]): 252 (room 2) and 254 (room 10).
pub fn heart_bundle_room(bundle: u32) -> Option<u8> {
    [0x05u8, 0x40].into_iter().find(|&g| reward_bundle(g) == Some(bundle)).and_then(kit_room)
}

/// The bundle part of a kit's second reward's message ([`kit_heart`]), after the room's models.
pub fn heart_text(room: u8) -> usize {
    KIT_PARTS.len() + 2 + room_models(room).len()
}

/// Whether kit `bundle`'s reward is a recovery heart (257): its model is the Dungeon kit's placed heart (`gameplay_objects::HEART_GET`, the
/// same cook of object_gi_heart, its textures already in VRAM), so the bundle has none and its message is part 4.
pub fn heart_reward(bundle: u32) -> bool {
    reward_bundle(0x48) == Some(bundle)
}

/// The room model a kit reads as a chunk of its own once its bundle has settled (`gameplay_objects::Models::room_kit_load`): room 3's
/// golden torch stand, whose texture bytes would otherwise come in the same read as the chest's. Its chunk, its part (the part
/// [`room_model_part`] names) and its slot set.
pub fn kit_model_chunk(bundle: u32) -> Option<(u32, usize, usize)> {
    heart_reward(bundle).then(|| (KIT_TORCH_CHUNK, room_model_part(3, 0), 0))
}

/// Room 3's golden torch stand (`gGoldenTorchDL`), a chunk of its own ([`kit_model_chunk`]).
pub const KIT_TORCH_CHUNK: u32 = 279;

/// The Gold Skulltulas' set (`gold::Set`) as the two chunks the kit reads after its own parts (`chunk_bundle::split_head`): the set's head
/// with the gold limbs and the message, then the token.
pub const GOLD_CHUNKS: [u32; 2] = [280, 281];

/// The part of a room's kit that holds its Gold Skulltulas' set (`gold::Set`: the spider's gold limbs, text 0xB4, the token, one bundle of
/// its own, read as [`GOLD_CHUNKS`] once the kit has settled): rooms 3 and 10 place them in their chest's room, room 8 has nothing else
/// beside its list. A part after every other one of the kit.
pub fn gold_part(room: u8) -> Option<usize> {
    match room {
        3 => Some(7),
        8 => Some(1),
        10 => Some(10),
        _ => None,
    }
}

/// [`gold_part`] of the room whose kit `bundle` is.
pub fn bundle_gold(bundle: u32) -> Option<usize> {
    match bundle {
        257 => gold_part(3),
        184 => gold_part(8),
        254 => gold_part(10),
        _ => None,
    }
}

/// The room model slot set the gold set's textures take: the last of the four, which no room with gold fills.
pub const GOLD_SLOTS: usize = 3;

/// The bundle part of a room's model `k`: after the actor list in a list bundle, after the chest set and the reward in a chest kit.
pub fn room_model_part(room: u8, k: usize) -> usize {
    if list_bundle(room) { k + 1 } else { KIT_PARTS.len() + 2 + k }
}

/// Whether a Deku Tree room places Withered Babas (En_Karebaba: rooms 3, 6, 7 and 10). A chest room among them installs their owner before
/// the chest's (main.rs `change_tree_room`, `layout.rs` row 5); `construct_tree_room` installs it in the others once the list is read.
pub fn withered_babas(room: u8) -> bool {
    matches!(room, 3 | 6 | 7 | 10)
}

/// Whether a Deku Tree room places actors of the Room owner (`room_actors`: Bg_Ydan_Hasi, Bg_Ydan_Maruta, Obj_Lift), which installs with it.
pub fn room_actors(room: u8) -> bool {
    matches!(room, 2 | 5 | 10)
}

/// The dive clips follow the actor list and any room models. Room 5 has a submerged floor switch and
/// three models. Room 9 has underwater recovery hearts and no models.
pub fn dive_part(room: u8) -> Option<usize> {
    matches!(room, 5 | 9).then(|| room_models(room).len() + 1)
}

/// The first of the three bundle parts after a room's models that hold its placed Gohma eggs' set (En_Goma params 6 to 9): the larva
/// skeleton, the egg and the shell fragment, in that order. Room 7 places three eggs on its ceiling.
pub fn eggs_part(room: u8) -> Option<usize> {
    (room == 7).then(|| room_models(room).len() + 1)
}

/// The first of the three room model slot sets the eggs' set takes (the larva's, the egg's, the fragment's): after the room's own models,
/// whose slot set is their index (as the kit heart's set comes after them).
pub fn eggs_slots(room: u8) -> usize {
    room_models(room).len()
}

/// The bundle's part count: the list, the models, the dive clips and the eggs' set.
pub fn room_parts(room: u8) -> usize {
    room_models(room).len() + 1 + usize::from(dive_part(room).is_some()) + 3 * usize::from(eggs_part(room).is_some())
}

/// The index of `model` among the room's bundle models.
pub fn room_model_index(room: u8, model: RoomModel) -> Option<usize> {
    room_models(room).iter().position(|m| *m == model)
}

/// The first and last WORLD chunk of the Deku Tree's room actor lists (`CHUNK_YDAN_ACTORS + room`, rooms 1..11): a room kit loaded from one of them
/// is a room bundle (no chest set to bind).
pub const ROOM_LIST_CHUNKS: core::ops::RangeInclusive<u32> = 177..=187;

/// The chest set every chest room's kit starts with: the chest skeleton, its collision, the light's curve and geometry (the first four parts of every
/// kit bundle; also chunks of their own, which the Kokiri forest's resident kit loads).
pub const KIT_PARTS: [u32; 4] = [33, 132, 138, 137];

/// The kit bundle of a chest whose reward comes from the resident image: the chest set alone.
pub const PLAIN_KIT_BUNDLE: u32 = 258;

/// The kit bundle chunk of a chest room and how many parts it holds; the last is the chest skeleton's texel tail (`chunk-cp --texel-tail`).
/// One CD read brings the kit; room 3's torch stand ([`kit_model_chunk`]) and the gold ([`GOLD_CHUNKS`]) follow it. A room's kit is its
/// first chest's (`tree_chest_params` in main.rs): rooms 2 and 10 list the big chest first, and its bundle carries the small chest's heart
/// message too ([`kit_heart`]).
pub fn kit_bundle(params: u16) -> (u32, usize) {
    let get_item = get_item_id(params);
    match reward_bundle(get_item) {
        // The heart's chest is room 3's: no model ([`heart_reward`]) and its torch stand read on its own.
        Some(bundle) if heart_reward(bundle) => (bundle, KIT_PARTS.len() + 2),
        // The Slingshot's chest is room 2's and the Compass's room 10's: their bundles also carry the room's models and the heart's text.
        Some(bundle) => (bundle, KIT_PARTS.len() + 3 + kit_room(get_item).map_or(0, |r| room_models(r).len()) + usize::from(kit_heart(get_item))),
        None => (PLAIN_KIT_BUNDLE, KIT_PARTS.len() + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placements_in_the_ports_rooms_decode() {
        // Kokiri room 2 sword chest, the Deku Tree Slingshot chest, Map (room 0) and Compass (room 10).
        assert_eq!((get_item_id(0x04e0), treasure_flag(0x04e0), kind(0x04e0)), (0x27, 0, Some(Kind::Big)));
        assert_eq!((get_item_id(0x00a1), treasure_flag(0x00a1), kind(0x00a1)), (0x05, 1, Some(Kind::Big)));
        assert_eq!((get_item_id(0x0823), treasure_flag(0x0823)), (0x41, 3));
        assert_eq!((get_item_id(0x0802), treasure_flag(0x0802)), (0x40, 2));
        // A small recovery heart chest: type 5, get-item 0x48 (the Deku Tree's rooms 2, 3 and 10).
        assert_eq!((kind(0x5000 | (0x48 << 5)), get_item_id(0x5000 | (0x48 << 5))), (Some(Kind::Small), 0x48));
        assert!(admitted(0x00a1) && admitted(0x2000) && admitted(0x5000) && !admitted(0x3000));
        // The Deku Tree's small heart chests: room 2 (5905), room 3 (5904), room 10 (5906).
        for (params, flag) in [(0x5905u16, 5), (0x5904, 4), (0x5906, 6)] {
            assert_eq!((kind(params), get_item_id(params), treasure_flag(params)), (Some(Kind::Small), 0x48, flag));
        }
    }

    #[test]
    fn every_reward_the_chests_hold_has_a_contract_and_cooked_assets() {
        let save = SaveContext::new_game();
        for id in [0x05u8, 0x40, 0x41, 0x42, 0x3f, 0x48] {
            let contract = item_get::resolve(-i16::from(id), &save).expect("contract");
            assert_ne!(contract.text_id, 0);
            assert!(reward_bundle(id).is_some() && is_kit_reward(id), "get-item {id:#x}");
        }
        // The sword is read from the resident texts and model.
        assert_eq!(item_get::resolve(-0x27, &save).unwrap().text_id, 0xa4);
        assert!(reward_bundle(0x27).is_none() && !is_kit_reward(0x27) && !is_kit_reward(0x07));
        assert_eq!(text_id(Some(0x00a1), &save), 0x30);
        assert_eq!(text_id(None, &save), 0);
    }
    #[test]
    fn small_chests_are_half_size_quiet_and_open_short_or_long() {
        let small = kind(0x5903).unwrap();
        assert_eq!((small, get_item_id(0x5903), treasure_flag(0x5903)), (Kind::Small, 0x48, 3), "Mido's heart chest");
        assert_eq!((get_item_id(0x59a0), get_item_id(0x5982)), (0x4d, 0x4c), "Mido's blue and green rupee chests");
        assert_eq!((scale_percent(small), focus_height(small)), (50, 20));
        assert_eq!((scale_percent(Kind::Big), focus_height(Kind::BossKey)), (100, 40));
        // Only a big chest's long opening has the light and the fanfare (a small chest's recovery heart opens short: item_get::resolve).
        assert!(!light_and_fanfare(small, true) && light_and_fanfare(Kind::Big, true) && !light_and_fanfare(Kind::Big, false));
        assert_eq!((open_clip(true), open_clip(false)), (0, 1));
    }

    #[test]
    fn mido_s_house_reads_its_four_chests_with_the_house_kit() {
        // kokiri_home4's actor list: four ENBOX_TYPE_SMALL, treasure flags 0..3; every one fits `box_actor::Chests`.
        let placements = [0x59a0u16, 0x59a1, 0x5982, 0x5903];
        assert!(placements.len() <= CHESTS);
        assert_eq!(placements.map(treasure_flag), [0, 1, 2, 3]);
        assert!(placements.iter().all(|&p| kind(p) == Some(Kind::Small)));
        assert_eq!((house_bundle(0x28), house_bundle(0x29), house_bundle(0x34)), (Some(266), None, None));
        // Every reward has its part in the bundle (the heart's model is the kit's placed heart) and a contract whose text is there too.
        let save = SaveContext::new_game();
        for &p in &placements {
            let id = get_item_id(p);
            let contract = item_get::resolve(-i16::from(id), &save).expect("contract");
            assert!(HOUSE_PARTS.contains(&HousePart::Text(contract.text_id)), "text of get-item {id:#x}");
            assert!(id == 0x48 || HOUSE_PARTS.contains(&HousePart::Model(id)), "model of get-item {id:#x}");
            // Item_CheckObtainability never returns ITEM_NONE for a rupee or a heart: Link kicks every one open.
            assert_eq!(contract.chest_animation, item_get::ChestAnimation::Short);
        }
        assert!(!is_kit_reward(0x4c) && !is_kit_reward(0x4d) && reward_bundle(0x4c).is_none());
        assert_eq!((held_scale_q12(0x4c), held_scale_q12(0x4d), held_scale_q12(0x48), held_scale_q12(0x27)), (573, 573, 819, 819));
    }

    #[test]
    fn dive_clips_follow_the_room_models_and_stay_out_of_chest_kits() {
        assert!(list_bundle(5) && room_actors(5));
        assert_eq!((dive_part(5), room_parts(5)), (Some(4), 5));
        assert!(list_bundle(9) && !room_actors(9));
        assert_eq!((dive_part(9), room_parts(9)), (Some(1), 2));
        for room in 0..12 {
            assert_eq!(dive_part(room).is_some(), matches!(room, 5 | 9));
        }
    }

    #[test]
    fn kit_bundles_of_the_chests() {
        // The Slingshot's bundle: chest set, reward, message, room 2's ladder and lift, the small chest's heart message, the texel tail.
        assert_eq!(kit_bundle(0x00a1), (252, 10));
        assert_eq!(room_model_part(2, 1), 7);
        assert_eq!(heart_text(2), 8);
        assert_eq!(room_model_part(5, 0), 1);
        // The Compass's bundle carries room 10's timed torch stand and rising platforms after the reward, then the heart's message.
        assert_eq!(kit_bundle(0x0802), (254, 10));
        assert_eq!(room_model_part(10, 1), 7);
        assert_eq!(heart_text(10), 8);
        assert_eq!((heart_bundle_room(252), heart_bundle_room(254), heart_bundle_room(257), heart_bundle_room(253)), (Some(2), Some(10), None, None));
        // Room 3's kit is its small heart chest's: chest set, message (the heart is the placed heart's model), texel tail; the golden torch
        // stand is read next, into part 6.
        assert!(!list_bundle(3) && heart_reward(257) && !heart_reward(254));
        assert_eq!(kit_bundle(0x5904), (257, 6));
        assert_eq!(room_model_part(3, 0), 6);
        assert_eq!((kit_model_chunk(257), kit_model_chunk(254), kit_model_chunk(258)), (Some((KIT_TORCH_CHUNK, 6, 0)), None, None));
        assert!(!list_bundle(10) && room_actors(10));
        // Room 7's list bundle: the list, the bombable wall, then the larva skeleton, the egg and the fragment; no Room owner. The wall takes
        // room model slot set 0, the eggs' set the three after it.
        assert!(list_bundle(7) && !room_actors(7));
        assert_eq!((eggs_part(7), room_parts(7), eggs_part(6)), (Some(2), 5, None));
        assert_eq!((room_model_index(7, RoomModel::BombableWall), room_model_part(7, 0), eggs_slots(7)), (Some(0), 1, 1));
        assert_eq!(kit_bundle(0x0027 << 5), (PLAIN_KIT_BUNDLE, 5));
        assert_eq!(kit_bundle(0x0041 << 5).1, 7);
        // The gold set takes the part after every other one of its three rooms' kits (the torch stand's, in room 3) and a slot set none of
        // their models use.
        assert_eq!(kit_bundle(0x0802).1, gold_part(10).unwrap());
        assert_eq!(room_model_part(3, 0) + 1, gold_part(3).unwrap());
        assert!(list_bundle(8) && room_parts(8) == gold_part(8).unwrap());
        for room in (0..12u8).filter(|&r| gold_part(r).is_some()) {
            assert!(room_models(room).len() < GOLD_SLOTS && eggs_part(room).is_none());
            assert!(gold_part(room).unwrap() < 12, "gameplay_objects::MAX_ROOM_KIT_CHUNKS");
        }
        // New chunks at ids nothing else uses.
        for id in [KIT_TORCH_CHUNK, GOLD_CHUNKS[0], GOLD_CHUNKS[1]] {
            assert!(!(252..=258).contains(&id) && !ROOM_LIST_CHUNKS.contains(&id) && id != HOUSE_CHEST_BUNDLE);
        }
        for (params, room) in [(0x5904u16, 3), (0x0802, 10)] { assert_eq!(bundle_gold(kit_bundle(params).0), gold_part(room)); }
        assert_eq!(bundle_gold(176 + 8), gold_part(8));
        // One bundle per reward, none of them a chunk the game or the pack uses otherwise.
        let mut ids: Vec<u32> = [0x05u8, 0x40, 0x41, 0x42, 0x3f, 0x48].iter().map(|&g| reward_bundle(g).unwrap()).collect();
        ids.push(PLAIN_KIT_BUNDLE);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 7);
    }
}
