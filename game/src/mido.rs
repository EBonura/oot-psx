//! Kokiri En_Md placement, gate and actor-owned conversation state.
//! Native contracts: ovl_En_Md/z_en_md.c, BlockPath and UpdateTalkState.
pub const ACTOR_ID:u16=0x016D;
use psx_math::Wide;
use crate::actors::{Entry, Oact};
use crate::collision::Col;
use crate::fixed;
use crate::message::{Dialogue, Terminal, Update};
use crate::player::{Player, TalkOffer};
use crate::save::SaveContext;
use crate::npc_track::{self, smooth_step as smooth_native, Blink, Tracking};
use crate::skeleton::{self, LimbOverride, Skm};

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.rodata")]
static FRAMES: [u16; 14] = [16, 16, 6, 18, 12, 24, 16, 4, 14, 3, 16, 17, 9, 7];

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub fn resources_supported(model: &Skm<'_>) -> bool {
    model.num_limbs == 16
        && model.textures().len() == 16
        && model.anims().len() == FRAMES.len()
        && model
            .anims()
            .iter()
            .zip(FRAMES)
            .all(|(animation, count)| animation.frame_count == count)
        && model.swap_target() == Some((15, 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn original() -> (Vec<u8>, Vec<u8>) {
        let root = std::env::var("OOT_MIDO_DATA").expect("actual cooked native data required");
        (
            std::fs::read(format!("{root}/scenes/spot04_room_0.oact")).unwrap(),
            std::fs::read(format!("{root}/scenes/spot04_path_1.opth")).unwrap(),
        )
    }

    #[test]
    fn midos_fairy_follows_him_and_restarts_at_home() {
        use crate::villager::{Life, NO_FAIRY, VILLAGER_FAIRIES as SLOT};
        let mut life = Life::NEW;
        let mut rng = 77;
        let (actors, points) = original();
        let mut save = SaveContext::new_game();
        let mut forest = Mido::from_oact(&Oact::new(&actors).unwrap(), &Path::new(&points).unwrap(), &save).unwrap();
        life.follow_mido(Some(&forest), &mut rng);
        assert_eq!(life.fairies[SLOT].timer, 1);
        let start = life.fairies[SLOT];
        forest.pos[0] -= 90*256;
        for _ in 0..32 { life.follow_mido(Some(&forest), &mut rng); }
        assert!(life.fairies[SLOT].pos[0] < start.pos[0] - 40*16);
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let house = std::fs::read(format!("{root}/scenes/kokiri_home4_room_0.oact")).unwrap();
        save.set_event_check(0x1C, true).unwrap();
        let home = Mido::spawn(&Oact::new(&house).unwrap(), None, &save).unwrap();
        life.follow_mido(Some(&home), &mut rng);
        assert_eq!(life.fairies[SLOT].timer, 1);
        assert!((life.fairies[SLOT].pos[0] - 3*16).abs() <= 3*16);
        life.follow_mido(None, &mut rng);
        assert_eq!(life.fairies, [NO_FAIRY; SLOT+1]);
    }

    #[test]
    fn mido_returns_home_with_the_original_house_dialogue_and_pose() {
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let house = std::fs::read(format!("{root}/scenes/kokiri_home4_room_0.oact")).unwrap();
        let house = Oact::new(&house).unwrap();
        let bytes = std::fs::read(format!("{root}/actors/mido.skm")).unwrap();
        let model = Skm::new(&bytes).unwrap();
        let mut save = SaveContext::new_game();
        assert!(Mido::spawn(&house, None, &save).is_none());
        save.set_event_check(0x1C, true).unwrap();
        let mut actor = Mido::spawn(&house, None, &save).unwrap();
        assert!(actor.action == Action::House);
        assert_eq!(actor.pos, [3 * 256, 48 * 256, 134 * 256]);
        actor.initialise_pose(&model);
        actor.alpha_tick([1000 * 256, 0, 0], false);
        assert_eq!(actor.alpha, 255);
        assert_eq!(actor.talk_text(&save), 0x1046);
        actor.begin_talk(actor.talk_text(&save));
        assert_eq!(actor.animation, 9);
        for _ in 0..3 { actor.animation_tick(&model); }
        assert_eq!(actor.animation, 6);
        actor.close_talk(&mut save);
        assert!(actor.reverse);
        for _ in 0..3 { actor.animation_tick(&model); }
        assert_eq!(actor.animation, 10);
        assert!(!save.event_check(0x0F).unwrap());
        save.set_event_check(0x1C, false).unwrap();
        save.set_event_check(0x40, true).unwrap();
        let mut later = Mido::spawn(&house, None, &save).unwrap();
        assert_eq!(later.talk_text(&save), 0x1028);
        later.begin_talk(later.talk_text(&save));
        assert!(!save.event_check(0x0F).unwrap());
        later.close_talk(&mut save);
        assert!(save.event_check(0x0F).unwrap());
    }

    #[test]
    fn forest_entry_only_requires_mido_before_departure_after_save_reload() {
        let (actors, points) = original();
        let actors = Oact::new(&actors).unwrap();
        let path = Path::new(&points).unwrap();
        let mut save = SaveContext::new_game();
        for (left, later) in [(false, false), (true, false), (false, true), (true, true)] {
            save.set_event_check(0x1C, left).unwrap();
            save.set_event_check(0x40, later).unwrap();
            let mut payload = [0; crate::save::codec::SIZE];
            crate::save::codec::encode(&save, &mut payload).unwrap();
            let mut loaded = SaveContext::new_game();
            crate::save::codec::decode(&payload, &mut loaded).unwrap();
            assert_eq!(forest_spawn_required(&loaded), !left && !later);
            assert_eq!(Mido::from_oact(&actors, &path, &loaded).is_some(), !left && !later);
        }
    }

    #[test]
    fn mido_lock_extends_the_offer_without_skipping_tracking_or_head_visibility() {
        use crate::{dyna_owners::ActorOwner, villager::TalkView};
        let (actors, points) = original();
        let save = SaveContext::new_game();
        let mut mido = Mido::from_oact(&Oact::new(&actors).unwrap(), &Path::new(&points).unwrap(), &save).unwrap();
        let owner = ActorOwner { profile: ACTOR_ID, slot: 17, generation: 9 };
        let mut test = |action, dx, dy, lock, head_y, expected| {
            mido.action = action;
            let mut link = Player::new([0; 3], 0);
            link.pos = [mido.pos[0] - dx, mido.pos[1] - dy, mido.pos[2]];
            let head = [mido.pos[0], mido.pos[1] + head_y * 256, mido.pos[2]];
            let view = TalkView { lock: &lock, rotation: &psx_gte::math::Mat3I16::IDENTITY.m,
                translation: &[-1522, 0, 55], plane: 160 };
            mido.offer(&mut link, &save, &view, owner, head);
            assert_eq!(link.talk_offer_is_npc(), if expected { Some(true) } else { None },
                "dx={dx} dy={dy} lock={lock:?} head_y={head_y}");
        };
        // EnMd_UpdateTalking gates before the ordinary cylinder check in Actor_OfferTalkExchange.
        test(Action::Block, 77 * 256, 0, None, 45, false);
        test(Action::Block, 77 * 256, 0, Some(owner), 45, true);
        for stale in [ActorOwner { slot: 16, ..owner }, ActorOwner { generation: 8, ..owner },
            ActorOwner { profile: 0x163, ..owner }] {
            test(Action::Block, 77 * 256, 0, Some(stale), 45, false);
        }
        test(Action::Block, 66 * 256, 66 * 256, None, 45, true);
        test(Action::Block, 66 * 256 + 1, 0, None, 45, false);
        test(Action::Block, 0, 66 * 256 + 1, None, 45, false);
        test(Action::Block, 170 * 256 - 1, 67 * 256, Some(owner), 45, true);
        test(Action::Block, 170 * 256, 0, Some(owner), 45, false);
        test(Action::Idle, 170 * 256 + 1, 0, Some(owner), 45, false);
        test(Action::Watch, 171 * 256, 0, Some(owner), 45, true);
        test(Action::Walk, 20 * 256, 0, Some(owner), 45, false);
        test(Action::Block, 20 * 256, 0, Some(owner), 121, false);
    }

    #[test]
    fn actual_original_placement_and_closed_denial_contract() {
        let (actors, points) = original();
        let actors = Oact::new(&actors).unwrap();
        let path = Path::new(&points).unwrap();
        let mut save = SaveContext::new_game();
        let mut mido = Mido::from_oact(&actors, &path, &save).unwrap();
        assert_eq!(mido.placement, 17);
        assert_eq!(mido.home, [1522 * 256, 0, 105 * 256]);
        assert_eq!(text_id(&save), 0x102F);
        mido.begin_talk(0x102F);
        assert!(!save.event_check(2).unwrap());
        for _ in 0..10 {
            mido.advance_message();
        }
        mido.close_talk(&mut save);
        assert!(save.event_check(2).unwrap());
        assert!(save.info(0x0C).unwrap());
        assert!(!save.event_check(4).unwrap());
        assert_eq!(text_id(&save), 0x1030);
        assert!(mido.action == Action::Block);
    }

    #[test]
    fn native_pause_selection_and_item_give_share_mido_equipment_predicate() {
        use crate::pause::{Age, EquipmentSlot, EquipResult};
        let mut save = SaveContext::new_game();
        save.give_item(0x3B, None).unwrap();
        assert!(!save.mido_equipment_ready());
        assert_eq!(text_id(&save), 0x102F);
        assert_eq!(
            EquipmentSlot { row: 0, value: 1 }.equip(&mut save, Age::Child),
            EquipResult::Equipped
        );
        assert_eq!(save.equipment.button_items[0], 0x3B);
        assert_eq!(save.equipment.current, 0x1101);
        assert!(!save.mido_equipment_ready());
        assert_eq!(text_id(&save), 0x102F);
        // Contract coverage of shield selection, not a guest acquisition claim.
        save.give_item(0x3E, None).unwrap();
        assert!(!save.mido_equipment_ready());
        assert_eq!(text_id(&save), 0x102F);
        assert_eq!(
            EquipmentSlot { row: 1, value: 1 }.equip(&mut save, Age::Child),
            EquipResult::Equipped
        );
        assert!(save.mido_equipment_ready());
        assert_eq!(text_id(&save), 0x1033);
    }

    #[test]
    fn native_precedence_checks_equipped_items_then_passed_then_emerald() {
        let mut save = SaveContext::new_game();
        save.inventory.owned_equipment = u16::MAX;
        assert_eq!(text_id(&save), 0x102F);
        save.equipment.current = 0x11;
        assert_eq!(text_id(&save), 0x1033);
        save.set_info(0x0C, true).unwrap();
        assert_eq!(text_id(&save), 0x1033);
        save.set_event_check(4, true).unwrap();
        assert_eq!(text_id(&save), 0x1034);
        save.inventory.quest_items |= 1 << 18;
        assert_eq!(text_id(&save), 0x1045);
    }

    #[test]
    fn home_circle_is_sixty_units_and_talk_freezes_block_action() {
        let (actors, points) = original();
        let actors = Oact::new(&actors).unwrap();
        let path = Path::new(&points).unwrap();
        let mut mido = Mido::from_oact(&actors, &path, &SaveContext::new_game()).unwrap();
        mido.block_tick([mido.home[0], 0, mido.home[2] + 100 * 256]);
        assert_eq!(mido.pos, [mido.home[0], 0, mido.home[2] + 60 * 256]);
        mido.begin_talk(0x102F);
        let position = mido.pos;
        mido.block_tick([mido.home[0] - 100 * 256, 0, mido.home[2]]);
        assert_eq!(mido.pos, position);
    }

    #[test]
    fn passed_emerald_reentry_blocks_at_original_home() {
        let (actors, points) = original();
        let actors = Oact::new(&actors).unwrap();
        let path = Path::new(&points).unwrap();
        let mut save = SaveContext::new_game();
        save.set_event_check(4, true).unwrap();
        let passed = Mido::from_oact(&actors, &path, &save).unwrap();
        assert!(passed.action == Action::Idle);
        assert_eq!(passed.pos, path.point(path.count - 1).unwrap());
        save.inventory.quest_items |= 1 << 18;
        let emerald = Mido::from_oact(&actors, &path, &save).unwrap();
        assert!(emerald.action == Action::Block);
        assert_eq!(emerald.pos, emerald.home);
    }

    #[test]
    fn native_resource_guard_and_empty_override_preserve_pose() {
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let bytes = std::fs::read(format!("{root}/actors/mido.skm")).unwrap();
        let model = Skm::new(&bytes).unwrap();
        assert!(resources_supported(&model));
        let frame = model.frame(4, 5).unwrap();
        let rotation = skeleton::rot_y16(-17476);
        let mut ordinary = skeleton::Pose::new();
        let mut override_pose = skeleton::Pose::new();
        assert!(ordinary.compute_joint_table(&model, frame, &rotation));
        assert!(override_pose.compute_joint_table_overrides(&model, frame, &rotation, &[]));
        assert_eq!(ordinary.root, override_pose.root);
        assert_eq!(ordinary.pos, override_pose.pos);
        for (a, b) in ordinary.rot.iter().zip(override_pose.rot) {
            assert_eq!(a.m, b.m);
        }
    }

    #[test]
    fn immovable_cylinder_queues_then_consumes_displacement_once() {
        let (actors, points) = original();
        let actors = Oact::new(&actors).unwrap();
        let path = Path::new(&points).unwrap();
        let mido = Mido::from_oact(&actors, &path, &SaveContext::new_game()).unwrap();
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let bytes = std::fs::read(format!("{root}/link.skm")).unwrap();
        let model = Skm::new(&bytes).unwrap();
        let mut player = Player::new([1522, 0, 105], 0);
        // A new Player has no body collision (its cylinder registers with the first publication, `player_body::Body::new`); run_game publishes it
        // after the Player's motion and before Mido's collision is queued.
        player.publish_body(crate::player_body::State::default());
        mido.queue_collision(&mut player);
        assert_eq!(player.pos[0], 1522 * 256);
        player.update(&crate::player::Input::default(), 0, None, &model);
        assert_eq!(player.pos[0], (1522 - 48) * 256);
        player.update(&crate::player::Input::default(), 0, None, &model);
        assert_eq!(player.pos[0], (1522 - 48) * 256);
    }

    #[test]
    fn emerald_event_waits_for_advance_and_the_last_waypoint_before_retiring_mido() {
        let (actors, points) = original();
        let actors = Oact::new(&actors).unwrap();
        let path = Path::new(&points).unwrap();
        let mut save = SaveContext::new_game();
        save.set_event_check(4, true).unwrap();
        save.inventory.quest_items |= 1 << 18;
        let mut mido = Mido::from_oact(&actors, &path, &save).unwrap();
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let bytes = std::fs::read(format!("{root}/text/msg_0x1045.omsg")).unwrap();
        let mut dialogue = Dialogue::new(crate::message::Message::new(&bytes).unwrap());
        assert!(!dialogue.message.gameplay_supported(), "EVENT needs the actor's own handler");
        mido.begin_talk(text_id(&save));
        for _ in 0..1000 {
            let press = dialogue.awaiting_input();
            if mido.update_dialogue(&mut dialogue, press, false) == Update::Event { break; }
        }
        assert_eq!(mido.message_entry, 2);
        assert_eq!(mido.update_dialogue(&mut dialogue, false, false), Update::Event);
        assert!(mido.action == Action::Block);
        assert_ne!(mido.update_dialogue(&mut dialogue, true, false), Update::Closed);
        assert!(mido.action == Action::Walk);
        for _ in 0..300 {
            assert!(!save.event_check(0x1C).unwrap());
            mido.walk_tick(&path, None);
            let update = mido.update_dialogue(&mut dialogue, true, false);
            if update == Update::Closed {
                assert_eq!(mido.waypoint, 0);
                mido.close_talk(&mut save);
                assert!(save.event_check(0x1C).unwrap());
                assert!(Mido::from_oact(&actors, &path, &save).is_none());
                let mut payload = [0; crate::save::codec::SIZE];
                crate::save::codec::encode(&save, &mut payload).unwrap();
                let mut resumed = SaveContext::new_game();
                crate::save::codec::decode(&payload, &mut resumed).unwrap();
                assert!(resumed.event_check(0x1C).unwrap());
                assert_eq!(text_id(&resumed), 0x1045);
                assert!(Mido::from_oact(&actors, &path, &resumed).is_none());
                return;
            }
        }
        panic!("the final event must close when Mido leaves");
    }

    #[test]
    fn actual_linked_denial_and_equipped_dialogue_count_each_boundary_once() {
        let (actors, points) = original();
        let actors = Oact::new(&actors).unwrap();
        let path = Path::new(&points).unwrap();
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        for (text, expected) in [(0x102F, 10u16), (0x1033, 8u16)] {
            let bytes = std::fs::read(format!("{root}/text/msg_0x{text:04X}.omsg")).unwrap();
            let mut dialogue = Dialogue::new(crate::message::Message::new(&bytes).unwrap());
            let mut mido = Mido::from_oact(&actors, &path, &SaveContext::new_game()).unwrap();
            mido.begin_talk(text);
            assert_eq!(
                mido.update_dialogue(&mut dialogue, true, true),
                Update::Active
            );
            assert_eq!(
                mido.message_entry, 0,
                "reveal input cannot count as continuation"
            );
            let mut closed = false;
            for _ in 0..10000 {
                let waiting = dialogue.awaiting_input();
                let linked = waiting && dialogue.message.terminal == Terminal::Linked;
                let before = mido.message_entry;
                let result = mido.update_dialogue(&mut dialogue, waiting, false);
                if linked {
                    assert_eq!(mido.message_entry, before + 1);
                    for _ in 0..3 {
                        mido.update_dialogue(&mut dialogue, false, false);
                    }
                    assert_eq!(
                        mido.message_entry,
                        before + 1,
                        "delayed page change must not count again"
                    );
                }
                if result == Update::Closed {
                    closed = true;
                    break;
                }
            }
            assert!(closed);
            assert_eq!(mido.message_entry, expected);
        }
    }
}

pub struct Path<'a> {
    bytes: &'a [u8],
    pub count: usize,
}

impl<'a> Path<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        if bytes.get(..4)? != b"OPTH" || bytes.get(4..6)? != [1, 0] {
            return None;
        }
        let count = u16::from_le_bytes([*bytes.get(6)?, *bytes.get(7)?]) as usize;
        if count < 2 || bytes.len() != 8 + count * 6 {
            return None;
        }
        Some(Self { bytes, count })
    }

    pub fn point(&self, index: usize) -> Option<[i32; 3]> {
        if index >= self.count {
            return None;
        }
        let mut point = [0; 3];
        for (axis, coordinate) in point.iter_mut().enumerate() {
            let offset = 8 + index * 6 + axis * 2;
            *coordinate =
                i16::from_le_bytes([self.bytes[offset], self.bytes[offset + 1]]) as i32 * 256;
        }
        Some(point)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Block,
    Walk,
    Watch,
    Idle,
    House,
}

pub struct Mido {
    pub placement: u16,
    pub home: [i32; 3],
    pub pos: [i32; 3],
    pub yaw: i16,
    pub action: Action,
    pub offered_text: Option<u16>,
    pub waypoint: usize,
    pub animation: usize,
    pub frame_q12: i32,
    next_animation: Option<usize>,
    reverse: bool,
    pub message_entry: u16,
    blink: Blink,
    random: u32,
    pub joints: [i16; 51],
    morph: [i16; 51],
    morph_weight: i32,
    morph_rate: i32,
    track: Tracking,
    fidget_frame: u32,
    pub alpha: i16,
}

/// Mido's cooked head and torso limbs (`MIDO_LIMB_HEAD` and `MIDO_LIMB_TORSO` in `EnMd_OverrideLimbDraw`).
pub const HEAD_LIMB: usize = 15;
pub const TORSO_LIMB: usize = 8;

/// Mido's torso turn (`RotateX(torsoRot.x)`, `RotateY(torsoRot.y)`) as the two Euler triples `euler_pair` takes.
#[inline(always)]
pub fn torso_turn(track: &Tracking) -> ((i16, i16, i16), (i16, i16, i16)) {
    ((track.torso[0], 0, 0), (0, track.torso[1], 0))
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn text_id(save: &SaveContext) -> u16 {
    if save.inventory.quest_items & (1 << 18) != 0 {
        0x1045
    } else if save.event_check(4).unwrap_or(false) {
        0x1034
    } else if save.equipment.current & 0xFF == 0x11 {
        0x1033
    } else if save.info(0x0C).unwrap_or(false) {
        0x1030
    } else {
        0x102F
    }
}

/// EnMd_ShouldSpawn in Kokiri Forest. Closing the emerald conversation
/// sets 1C, so an ordinary saved game can legitimately have no Mido.
#[inline(always)]
pub fn forest_spawn_required(save: &SaveContext) -> bool {
    !save.event_check(0x1C).unwrap_or(false) && !save.event_check(0x40).unwrap_or(false)
}

impl Mido {
    #[cfg(test)]
    fn from_oact(oact: &Oact<'_>, path: &Path<'_>, save: &SaveContext) -> Option<Self> {
        Self::spawn(oact, Some(path), save)
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn spawn(oact: &Oact<'_>, path: Option<&Path<'_>>, save: &SaveContext) -> Option<Self> {
        // The child placements are mutually exclusive. The house has no path.
        if path.is_some() != forest_spawn_required(save) {
            return None;
        }
        let (placement, entry) = oact
            .entries()
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.id == ACTOR_ID)?;
        Self::from_entry(placement as u16, entry, path, save)
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    fn from_entry(
        placement: u16,
        entry: &Entry,
        path: Option<&Path<'_>>,
        save: &SaveContext,
    ) -> Option<Self> {
        // Kokiri Forest selects path 1. The interior uses the no-path sentinel.
        if entry.params >> 8 != if path.is_some() { 1 } else { 0xff } {
            return None;
        }
        let home = [
            entry.pos_x as i32 * 256,
            entry.pos_y as i32 * 256,
            entry.pos_z as i32 * 256,
        ];
        let passed = save.event_check(4).ok()?;
        let blocks = !passed || save.inventory.quest_items & (1 << 18) != 0;
        Some(Self {
            placement,
            home,
            pos: if blocks || path.is_none() {
                home
            } else {
                path?.point(path?.count - 1)?
            },
            yaw: entry.rot_y,
            action: if path.is_none() { Action::House } else if blocks { Action::Block } else { Action::Idle },
            offered_text: None,
            waypoint: 1,
            animation: 0,
            frame_q12: 0,
            next_animation: None,
            reverse: false,
            message_entry: 0,
            blink: Blink::OPEN,
            random: 1,
            joints: [0; 51],
            morph: [0; 51],
            morph_weight: 0,
            morph_rate: 4096,
            track: Tracking::ZERO,
            fidget_frame: 0,
            alpha: 255,
        })
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn talk_text(&self, save: &SaveContext) -> u16 {
        if self.action != Action::House { return text_id(save); }
        if save.event_check(0x40).unwrap_or(false) { 0x1028 } else { 0x1046 }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn offer(&self, player: &mut Player, save: &SaveContext, view: &crate::villager::TalkView<'_>,
        owner: crate::dyna_owners::ActorOwner, head: [i32; 3]) {
        if self.action == Action::Walk || self.offered_text.is_some() {
            return;
        }
        let dx = player.pos[0] - self.pos[0];
        let dz = player.pos[2] - self.pos[2];
        let distance_sq = Wide::mul(dx, dx).mul_add(dz, dz);
        // EnMd_UpdateTalking checks the 170-unit tracking range before Npc_UpdateTalking.
        // Only Watch can offer farther away. A lock bypasses the ordinary 36 + 30 cylinder.
        if self.action != Action::Watch && distance_sq >= Wide::mul(170 * 256, 170 * 256) {
            return;
        }
        let locked_on = *view.lock == Some(owner);
        if (locked_on || (distance_sq <= Wide::mul(66 * 256, 66 * 256)
            && (player.pos[1] - self.pos[1]).abs() <= 66 * 256)) && view.on_screen(head) {
            crate::villager::publish_talk(player, TalkOffer {
                actor: self.placement,
                text_id: self.talk_text(save),
                xz_dist: fixed::hypot(dx / 256, dz / 256),
                npc: true,
                auto: false,
            }, locked_on);
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn set_animation(&mut self, animation: usize, next: Option<usize>, reverse: bool) {
        self.morph = self.joints;
        self.morph_weight = 4096;
        self.morph_rate = if animation == 10 {
            512
        } else if animation == 1 {
            410
        } else {
            4096
        };
        self.animation = animation;
        self.frame_q12 = if reverse {
            (FRAMES[animation] as i32 - 1) * 4096
        } else {
            0
        };
        self.next_animation = next;
        self.reverse = reverse;
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn begin_talk(&mut self, offered: u16) {
        self.offered_text = Some(offered);
        self.message_entry = 0;
        match offered {
            0x1046 => self.set_animation(9, Some(6), false),
            0x1028 => {}
            _ => self.set_animation(2, Some(3), false),
        }
    }

    /// A native awaiting/linked terminal changed to the next text state.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn advance_message(&mut self) {
        self.message_entry = self.message_entry.saturating_add(1);
        match (self.offered_text, self.message_entry) {
            (Some(0x102F), 2) | (Some(0x1033), 1) => self.set_animation(4, Some(5), false),
            (Some(0x102F), 5) => self.set_animation(11, Some(6), false),
            (Some(0x1033), 5) => self.set_animation(13, Some(6), false),
            (Some(0x102F), 11) | (Some(0x1033), 7) => self.set_animation(12, Some(3), false),
            _ => {}
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn update_dialogue(
        &mut self,
        dialogue: &mut Dialogue<'_>,
        advance: bool,
        skip: bool,
    ) -> Update {
        let continues = dialogue.awaiting_input()
            && advance
            && matches!(dialogue.message.terminal, Terminal::Next | Terminal::Linked);
        // EnMd_BlockPath pauses 0x1045 on its final EVENT. Keep the box and
        // player talk state until EnMd_Walk reaches the last waypoint.
        if self.offered_text == Some(0x1045) {
            match self.action {
                Action::Walk => return Update::Active,
                Action::Watch => return Update::Closed,
                _ => {}
            }
        }
        let result = dialogue.update(advance, skip);
        if result == Update::Event && advance && self.offered_text == Some(0x1045) {
            self.start_walk();
            return Update::Active;
        }
        // Linked acceptance leaves DONE_HAS_NEXT for its continuation delay;
        // count the acceptance once, not the later page change or reveal skip.
        if continues {
            self.advance_message();
        }
        result
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn start_walk(&mut self) {
        self.action = Action::Walk;
        self.waypoint = 1;
        self.set_animation(2, Some(7), true);
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn close_talk(&mut self, save: &mut SaveContext) {
        let text = self.offered_text.take();
        // House conversations never advance the forest path. Keeping the two
        // cases separate also avoids a resident jump table into the overlay.
        if self.action == Action::House {
            if text == Some(0x1046) {
                self.set_animation(9, Some(10), true);
            } else if text == Some(0x1028) {
                let _ = save.set_event_check(0x0F, true);
            }
            return;
        }
        match text {
            Some(0x102F) => {
                let _ = save.set_event_check(2, true);
                let _ = save.set_info(0x0C, true);
            }
            Some(0x1033) => {
                let _ = save.set_event_check(4, true);
                self.start_walk();
            }
            Some(0x1045) if self.action == Action::Watch => {
                let _ = save.set_event_check(0x1C, true);
                return;
            }
            _ => {}
        }
        if self.action != Action::Walk {
            self.set_animation(10, None, false);
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn initialise_pose(&mut self, model: &Skm<'_>) {
        if let Some(frame) = model.frame(0, 0) {
            if frame.len() == self.joints.len() {
                self.joints.copy_from_slice(frame);
            }
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn sample_pose(&mut self, model: &Skm<'_>) {
        let Some(frame) = model.frame(self.animation, (self.frame_q12 / 4096) as usize) else {
            return;
        };
        if frame.len() != self.joints.len() {
            return;
        }
        self.joints.copy_from_slice(frame);
        self.morph_weight = (self.morph_weight - self.morph_rate).max(0);
        if self.morph_weight != 0 {
            for (joint, old) in self.joints.iter_mut().zip(self.morph) {
                let difference = old.wrapping_sub(*joint) as i32;
                *joint = joint.wrapping_add((difference * self.morph_weight / 4096) as i16);
            }
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn animation_tick(&mut self, model: &Skm<'_>) {
        self.blink.tick(&mut self.random);
        if matches!(self.animation, 0 | 1 | 10) {
            self.sample_pose(model);
            return;
        }
        let end = (FRAMES[self.animation] as i32 - 1) * 4096;
        self.frame_q12 += if self.reverse { -4096 } else { 4096 };
        let reached = if self.reverse {
            self.frame_q12 <= 0
        } else {
            self.frame_q12 >= end
        };
        if matches!(self.animation, 3 | 5 | 6 | 8 | 11 | 13) && self.next_animation.is_none() {
            self.frame_q12 %= FRAMES[self.animation] as i32 * 4096;
        } else {
            self.frame_q12 = self.frame_q12.clamp(0, end);
        }
        self.sample_pose(model);
        if reached {
            if let Some(next) = self.next_animation {
                self.set_animation(next, if next == 7 { Some(8) } else { None }, false);
            } else if matches!(self.animation, 3 | 5 | 6 | 8 | 11 | 13) {
                self.frame_q12 %= FRAMES[self.animation] as i32 * 4096;
            } else {
                self.frame_q12 = end;
            }
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn fidget_tick(&mut self, gameplay_frame: u32) {
        if self.action == Action::Walk || matches!(self.animation, 0 | 1 | 10) {
            self.fidget_frame = gameplay_frame;
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn tracking_tick(&mut self, player: [i32; 3]) {
        let dx = (player[0] - self.pos[0]) / 256;
        let dz = (player[2] - self.pos[2]) / 256;
        let (target_yaw, pitch, ground) = npc_track::angles_forest(dx, (self.pos[1] - player[1]) / 256, dz);
        let body_difference = target_yaw.wrapping_sub(self.yaw) as i32;
        let full_body = self.offered_text.is_some() || self.action == Action::Watch;
        let tracks = self.action != Action::Walk
            && (full_body || (ground < 170 && body_difference.abs() <= 0x3FFC));
        npc_track::track_forest(&mut self.track, &mut self.yaw, target_yaw, pitch, &npc_track::PRESET_2, tracks, full_body);
    }

    /// The eye texture shown (0 open, 1 half, 2 closed).
    pub fn eye(&self) -> usize {
        usize::from(self.blink.eye)
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn alpha_tick(&mut self, reference: [i32; 3], cutscene: bool) {
        if self.action == Action::House { return; }
        let difference = [0, 1, 2].map(|axis| (reference[axis] - self.pos[axis]) / 256);
        let distance_squared = Wide::mul(difference[0], difference[0])
            .mul_add(difference[1], difference[1])
            .mul_add(difference[2], difference[2]);
        let radius = if cutscene { 1600 } else { 400 };
        smooth_native(
            &mut self.alpha,
            if distance_squared > Wide::mul(radius, radius) {
                0
            } else {
                255
            },
            6,
            20,
        );
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn draw_joints(&self) -> [i16; 51] {
        let mut joints = self.joints;
        for limb in [9usize, 10, 13] {
            let y = self.fidget_frame.wrapping_mul(0x814 + 0x32 * limb as u32) as i16;
            let z = self.fidget_frame.wrapping_mul(0x940 + 0x32 * limb as u32) as i16;
            joints[limb * 3 + 1] =
                joints[limb * 3 + 1].wrapping_add((200 * fixed::sin(y) / 4096) as i16);
            joints[limb * 3 + 2] =
                joints[limb * 3 + 2].wrapping_add((200 * fixed::cos(z) / 4096) as i16);
        }
        joints
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn limb_overrides(&self) -> [LimbOverride; 2] {
        npc_track::overrides_forest(&self.track, false)
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn block_tick(&mut self, player_pos: [i32; 3]) {
        if self.action != Action::Block || self.offered_text.is_some() {
            return;
        }
        self.yaw = fixed::yaw_of(
            (player_pos[0] - self.pos[0]) / 256,
            (player_pos[2] - self.pos[2]) / 256,
        );
        let home_yaw = fixed::yaw_of(
            (player_pos[0] - self.home[0]) / 256,
            (player_pos[2] - self.home[2]) / 256,
        );
        self.pos[0] = self.home[0] + ((60 * 256 * fixed::sin(home_yaw)) >> 12);
        self.pos[2] = self.home[2] + ((60 * 256 * fixed::cos(home_yaw)) >> 12);
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn walk_tick(&mut self, path: &Path<'_>, collision: Option<&Col<'_>>) {
        if self.action != Action::Walk {
            return;
        }
        // Actor_MoveXZGravity precedes FollowPath: native speed1.5 is integrated
        // at R_UPDATE_RATE*0.5, giving2.25 units per tick in the previous yaw.
        self.pos[0] += (576 * fixed::sin(self.yaw)) >> 12;
        self.pos[2] += (576 * fixed::cos(self.yaw)) >> 12;
        if let Some(floor) = collision.and_then(|col| {
            col.entity_floor(self.pos[0] / 256, self.pos[1] / 256 + 50, self.pos[2] / 256)
        }) {
            self.pos[1] = floor.0 * 256;
        }
        let Some(point) = path.point(self.waypoint) else {
            return;
        };
        let dx = point[0] - self.pos[0];
        let dz = point[2] - self.pos[2];
        let target = fixed::yaw_of(dx / 256, dz / 256);
        let difference = target.wrapping_sub(self.yaw) as i32;
        // Math_SmoothStepToS has no scaled-step multiplier.
        let step = (difference / 4).clamp(-4000, 4000);
        self.yaw = if difference.abs() <= 1 {
            target
        } else {
            self.yaw
                .wrapping_add(if step == 0 { difference.signum() } else { step } as i16)
        };
        if dx.abs() < 10 * 256 && dz.abs() < 10 * 256 && dx * dx + dz * dz < 100 * 256 * 256 {
            self.waypoint += 1;
            if self.waypoint >= path.count {
                self.waypoint = 0;
                self.action = Action::Watch;
                self.home = self.pos;
                self.set_animation(7, Some(10), true);
            }
        }
    }

    /// Native Mido immovable radius36/height46 against the shared copied body.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn queue_collision(&self, player: &mut Player) {
        let center=self.pos.map(|v|((v/256) as i16) as i32);
        let push=player.body_cylinder().immovable_oc(center,36,46);
        player.queue_oc_displacement(push);
    }

}

