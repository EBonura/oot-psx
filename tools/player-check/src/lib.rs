//! Host tests import the actual gameplay player, collision and animation implementations.
#![allow(dead_code)]
#![feature(optimize_attribute)]
#[cfg(test)]
#[path = "../../../game/src/chunk_bundle.rs"]
mod chunk_bundle;
#[cfg(not(feature="focusedconsumer"))]
#[path = "../../../game/src/karebaba.rs"]
mod karebaba;
#[cfg(test)]
#[path = "../../../game/src/dekubaba.rs"]
mod dekubaba;
#[path = "../../../game/src/dekubaba_bank.rs"]
mod dekubaba_bank;
#[path = "../../../game/src/finishing.rs"]
mod finishing;
#[path = "../../../game/src/transitions.rs"]
pub mod transitions;
#[path = "../../../game/src/collision.rs"]
pub mod collision;
#[path = "../../../game/src/fixed.rs"]
pub mod fixed;
#[path = "../../../game/src/wdiv.rs"]
pub mod wdiv;
#[path = "../../../game/src/river_sound.rs"]
pub mod river_sound;
#[path = "../../../game/src/nf.rs"]
pub mod nf;
#[allow(dead_code)]
#[path = "../../../game/bindings.rs"]
pub mod bind;
#[path = "../../../game/src/player.rs"]
pub mod player;
#[path = "../../../game/src/skeleton.rs"]
pub mod skeleton;
#[path = "../../../game/src/egg_pose.rs"]
pub mod egg_pose;
#[path = "../../../game/src/sword.rs"]
pub mod sword;
#[path = "../../../game/src/rumble.rs"]
pub mod rumble;
#[path = "../../../game/src/shield_particles.rs"]
pub mod shield_particles;
#[path = "../../../game/src/hit_mark.rs"]
pub mod hit_mark;
#[path = "../../../game/src/death_fx.rs"]
pub mod death_fx;
#[path = "../../../game/src/gossip.rs"]
pub mod gossip;
#[path = "../../../game/src/sfx_ids.rs"]
pub mod sfx_ids;
#[cfg(test)]
#[path = "../../../game/src/sfx_pending.rs"]
mod sfx_pending;
#[path = "../../../game/src/sword_collision.rs"]
pub mod sword_collision;
#[path = "../../../game/src/sword_material.rs"]
pub mod sword_material;
#[path = "../../../game/src/skm_material.rs"]
pub mod skm_material;
#[path = "../../../game/src/titlecam.rs"]
pub mod titlecam;
#[path = "../../../game/src/house_view.rs"]
pub mod house_view;
/// The in-play cutscene player (its engine call to the Player code is left out on the host).
#[cfg(test)]
#[path = "../../../game/src/cutscene.rs"]
pub mod cutscene;
/// Navi under a script's channel-8 cues (the ending's).
#[path = "../../../game/src/navi_cs.rs"]
pub mod navi_cs;
/// The Great Deku Tree's ending: the three Kokiri parts and where each one sends play.
#[cfg(test)]
#[path = "../../../game/src/ending.rs"]
pub mod ending;
/// Scene light settings (OENV) and a script's light cues, for the ending's parts.
#[cfg(test)]
#[path = "../../../game/src/env.rs"]
pub mod env;
/// Saria's farewell on the bridge: its trigger and its script's routing.
#[cfg(test)]
#[path = "../../../game/src/farewell.rs"]
pub mod farewell;
/// Hyrule Field's first arrival: its trigger and the pan's script.
#[cfg(test)]
#[path = "../../../game/src/field.rs"]
pub mod field;

#[path = "../../../game/src/actors/data.rs"]
mod actors_data;
pub mod actors {
    pub use crate::actors_data::*;
    /// Host stand-ins for game/src/actors.rs's pool: `tree_sequence.rs` takes its place there in `init`, which no check calls.
    #[derive(Clone, Copy)]
    pub struct BackgroundHandle { pub slot: u8, pub generation: u32 }
    pub struct ActorSystem;
    impl ActorSystem {
        pub fn bind_background(&mut self, _: Entry, _: u8) -> Option<BackgroundHandle> { None }
        pub fn release_background_after_destroy(&mut self, _: BackgroundHandle) -> bool { false }
        pub fn record_actor_focus(&mut self, _: crate::dyna_owners::ActorOwner, _: [i32; 3]) -> bool { false }
    }
}
/// Host stand-in for game/src/music.rs: what the Deku Tree's scripts ask of it.
pub mod music {
    pub fn play_mouth() {}
    pub fn stop(_vblanks: u16) {}
    pub fn set_dialogue(_on: bool) {}
}
#[cfg(test)]
#[path = "../../../game/src/collectible.rs"]
mod collectible;
#[path = "../../../game/src/actors/chest_motion.rs"]
pub mod chest_motion;

#[test]
fn room_two_chest_offer_follows_the_last_controller_turn() {
    use crate::{player::{Action, Input, Player}, save::{ActiveSceneFlags, SavedSceneFlags}};
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let scene = std::fs::read(root.join("scenes/ydan_scene.col")).unwrap();
    let col = collision::Col::new(&scene).unwrap();
    let placements = std::fs::read(root.join("scenes/ydan_room_2.oact")).unwrap();
    let entry = actors::Oact::new(&placements).unwrap().entries().iter()
        .find(|e| e.id == 10 && e.params == 0x00a1).unwrap();
    assert_eq!(entry.pos(), [-1391, 480, 1391]);
    let chest = item_get_host::chest::Chest::new(entry.params,
        &ActiveSceneFlags::new(SavedSceneFlags::EMPTY)).unwrap();
    let body = std::fs::read(root.join("link.skm")).unwrap();
    let skm = skeleton::Skm::new(&body).unwrap();
    let offered = |p: &Player| chest.offers_at(entry.pos().map(|v| v * 256),
        entry.rot_y, p.pos, p.shape_yaw);
    let mut link = Player::new([-1365, 480, 1366], entry.rot_y);
    link.on_ground = true;
    assert!(offered(&link));
    // Last walk correction in n99crosssettle, camera -11010. The target
    // point is already behind Link. This sample can turn him away in place.
    let input = |x, y| Input { stick_x: (x - 128) * 70 / 127,
        stick_y: (128 - y) * 70 / 127, ..Input::default() };
    link.update(&input(170, 170), -11010, Some(&col), &skm);
    assert_eq!(link.shape_yaw, 29950);
    assert_eq!(link.action, Action::Run);
    assert_eq!(link.pos_units(), [-1365, 480, 1366]);
    assert!(!offered(&link));
    for _ in 0..3 { link.update(&Input::default(), -11010, Some(&col), &skm); }
    assert!(!offered(&link));
    for _ in 0..8 {
        link.update(&input(145, 72), -11010, Some(&col), &skm);
        if offered(&link) { break; }
    }
    assert!(offered(&link));
    link.align_for_chest(entry.pos().map(|v| v * 256), entry.rot_y);
    assert!(offered(&link));
}

#[test]
fn running_chest_putaway_retains_the_accepted_offer() {
    use crate::{player::{Action, Input, Player}, save::{ActiveSceneFlags,SavedSceneFlags},
        sword::{Bank,Phase,Sword}};
    let root=std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let scene=std::fs::read(root.join("scenes/ydan_scene.col")).unwrap();
    let col=collision::Col::new(&scene).unwrap();
    let placements=std::fs::read(root.join("scenes/ydan_room_10.oact")).unwrap();
    let entry=actors::Oact::new(&placements).unwrap().entries().iter()
        .find(|e| e.id==10 && e.params==0x5906).unwrap();
    assert_eq!(entry.rot_y,0);
    let [x,y,z]=entry.pos();
    let chest=item_get_host::chest::Chest::new(entry.params,&ActiveSceneFlags::new(SavedSceneFlags::EMPTY)).unwrap();
    let body=std::fs::read(root.join("link.skm")).unwrap();
    let skm=skeleton::Skm::new(&body).unwrap();
    let bytes=std::fs::read(root.join("sword.swb")).unwrap();
    let bank=Bank::parse(&bytes).unwrap();
    let offered=|p:&Player| chest.offers_at(entry.pos().map(|v|v*256),entry.rot_y,p.pos,p.shape_yaw);
    for side in [1,-1] {
        let mut link=Player::new([x+side*19,y,z-45],(side*0x1600) as i16);
        link.on_ground=true;
        link.action=Action::Run;
        link.speed_xz=6*fixed::ONE;
        let mut sword=Sword::new();
        assert!(sword.press(&bank,true,true,true,false));
        for _ in 0..40 {sword.advance(&bank);}
        assert_eq!(sword.phase,Phase::Held);
        let mut interrupted=true;
        assert!(!sword.take_pending_chest(&mut interrupted) && !interrupted);
        assert!(offered(&link));
        // A pending push from the previous registration must not displace
        // the accepted pose when bit 29 takes effect.
        link.queue_oc_displacement([side*22*256,0]);
        sword.begin_putaway(&bank);
        link.align_for_chest(entry.pos().map(|v| v*256),entry.rot_y);
        let mut pending=true;
        link.action=Action::Sword;
        assert_eq!(link.pos,[x*256,y*256,z*256-7535]);
        assert_eq!((link.speed_xz,link.yaw,link.shape_yaw),(0,0,0));
        for _ in 0..8 {
            assert!(!sword.take_pending_chest(&mut pending) && pending);
            link.update(&Input::default(),0,Some(&col),&skm);
            sword.advance(&bank);
            if sword.ready_for_item_get(){break;}
        }
        assert!(sword.ready_for_item_get());
        assert!(sword.take_pending_chest(&mut pending));
        assert!(link.on_ground && offered(&link));
        assert_eq!(link.pos[0],x*256);
        // Even if a later geometry or resource check fails, input is free.
        assert!(!pending && !sword.take_pending_chest(&mut pending));
    }
}
#[path = "../../../game/src/save.rs"]
pub mod save;
#[path = "../../../game/src/mido.rs"]
pub mod mido;
#[path = "../../../game/src/npc_track.rs"]
pub mod npc_track;
#[path = "../../../game/src/villager.rs"]
pub mod villager;
#[cfg(test)]
mod villager_tests;
#[cfg(test)]
mod start_camera_tests;
#[cfg(test)]
mod door_crawl_camera_tests;
#[path = "../../../game/src/ko_text.rs"]
pub mod ko_text;
#[path = "../../../game/src/navi.rs"]
pub mod navi;
#[path = "../../../game/src/lintel.rs"]
mod lintel;
#[path = "../../../game/src/water_fx.rs"]
pub mod water_fx;
#[path = "../../../game/src/pause.rs"]
pub mod pause;
#[path = "../../../game/src/c_items.rs"]
pub mod c_items;

#[test]
fn swimming_disables_both_item_layouts_and_leaves_dive_on_cross() {
    let slots = [0x3b, c_items::STICK, c_items::SLINGSHOT, c_items::OCARINA_FAIRY];
    for (modern, sticks) in [(false, true), (true, true), (true, false)] {
        let (state, _) = bind::poll((false, false, false), modern, sticks, 0);
        assert_eq!(state.1, modern && sticks);
        for (index, key) in [bind::B, bind::C_LEFT, bind::C_DOWN, bind::C_RIGHT].into_iter().enumerate() {
            let raw = bind::physical(key, state.1);
            assert_eq!(bind::poll(state, modern, sticks, raw).1 & key, key);
            let bit = 1 << index;
            assert_eq!(c_items::gameplay_buttons([0; 3], &slots, true) & bit, 0);
            assert_eq!(c_items::gameplay_buttons([0; 3], &slots, false) & bit, bit);
        }
        assert_eq!(bind::poll(state, modern, sticks, bind::A).1, bind::A);
    }
}
#[path = "../../../game/src/skel_anim.rs"]
#[macro_use]
pub mod skel_anim;
#[cfg(test)]
#[path = "../../../game/src/skulltula.rs"]
mod skulltula;

#[test]
fn chest_holds_skulltula_until_player_unlocks() {
    use crate::{actor_owner::ActorOwner, nf::W, player_body::*, skulltula as st};
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let scene = std::fs::read(root.join("scenes/ydan_scene.col")).unwrap();
    let col = collision::Col::new(&scene).unwrap();
    let placements = std::fs::read(root.join("scenes/ydan_room_10.oact")).unwrap();
    let room = actors::Oact::new(&placements).unwrap();
    let chest = room.entries().iter().find(|e| e.id == 10 && e.params == 0x5906).unwrap();
    let entry = room.entries().iter().find(|e| e.id == st::ACTOR_ID).unwrap();
    let [x, y, z] = entry.pos();
    let ceiling = col.line_test([x,y,z], [x,y+1000,z], collision::CHECK_CEILING, collision::IGNORE_ENTITY)
        .map_or([W::ZERO; 3], |hit| hit.pos.map(W::units));
    let model = std::fs::read(root.join("actors/skulltula.skm")).unwrap();
    let skm = skeleton::Skm::new(&model).unwrap();
    let owner = ActorOwner { profile: entry.id, slot: 0, generation: 1 };
    let mut spider = st::State::new(owner, *entry, ceiling).unwrap();
    spider.start(&skm).unwrap();

    let mut link = player::Player::new(chest.pos(), 0);
    link.align_for_chest(chest.pos().map(|v| v*256), chest.rot_y);
    let player = link.pos.map(W);
    assert_eq!(player[0], spider.pos[0]);
    let distance = player[2] - spider.pos[2];
    assert_eq!(distance, W::units(119) - W(7535));
    let mut ctx = st::Context { distance, player, player_yaw: 0, frames: 0 };
    let mut far = ctx;
    far.distance = W::units(300);
    far.player[2] = spider.pos[2] + far.distance;
    spider.update(&skm, &far, Some(&col)).unwrap();
    assert_eq!(spider.action, st::Action::WaitCeiling);
    let start = spider.pos;
    for flags1 in [LOCKED_29, door_flags(true,false), door_flags(false,true), LOCKED_28, DEAD, 1 << 6] {
        ctx.frames += 1;
        let body = State { flags1, ..Default::default() };
        if let Some(active) = body.active_enemy(Some(&mut spider)) {
            active.update(&skm, &ctx, Some(&col)).unwrap();
        }
        assert_eq!(spider.action, st::Action::WaitCeiling);
        assert_eq!(spider.pos, start);
    }
    // R and ordinary damage invulnerability alone do not pause enemies.
    let released = State { flags1: SHIELDING, invincibility: 5, ..Default::default() };
    ctx.frames += 1;
    released.active_enemy(Some(&mut spider)).unwrap().update(&skm, &ctx, Some(&col)).unwrap();
    assert_eq!(spider.action, st::Action::MoveToGround);
    // Walking to the chest can also start the drop before A is pressed.
    let dropping = spider.pos;
    let chest_lock = State { flags1: LOCKED_29, ..Default::default() };
    for _ in 0..10 {
        ctx.frames += 1;
        if let Some(active) = chest_lock.active_enemy(Some(&mut spider)) {
            active.update(&skm, &ctx, Some(&col)).unwrap();
        }
        assert_eq!(spider.pos, dropping);
    }
    ctx.frames += 1;
    State::default().active_enemy(Some(&mut spider)).unwrap().update(&skm, &ctx, Some(&col)).unwrap();
    assert!(spider.pos[1] < dropping[1]);
}
#[cfg(test)]
#[path = "../../../game/src/hintnuts.rs"]
mod hintnuts;
#[cfg(not(feature="focusedconsumer"))]
#[test]
fn room_six_baba_waits_for_door_control_to_return() {
    use crate::{karebaba::{Event, Stage, State}, nf::W};
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let rooms = std::fs::read(root.join("scenes/ydan_scene.trn")).unwrap();
    let door = transitions::Trn::new(&rooms).unwrap().entries().iter()
        .find(|d| (d.front_room, d.back_room, d.id) == (5, 6, 0x2e)).unwrap();
    assert_eq!((door.pos_x, door.pos_y, door.pos_z, door.rot_y), (-1535, -760, 1070, -0x4000));
    let actors = std::fs::read(root.join("scenes/ydan_room_6.oact")).unwrap();
    let entry = actors::Oact::new(&actors).unwrap().entries().iter()
        .find(|e| e.id == karebaba::ACTOR_ID && e.pos() == [-1674, -760, 1248]).unwrap();
    // The measured R5->R6 stopping X. The original walk carries the
    // accepted lateral offset through the shutter instead of snapping it.
    for (offset, expected) in [(0, Event::AwakenFastChomp), (-5, Event::None)] {
        let mut baba = State::from_entry(entry).unwrap();
        let p = [-1592, i32::from(door.pos_y), i32::from(door.pos_z) + offset];
        let dx = baba.pos[0] - W::units(p[0]);
        let dz = baba.pos[2] - W::units(p[2]);
        let distance = (dx * dx + dz * dz).sqrt();
        let height = W::units(p[1]) - baba.pos[1];
        let mut body = player_body::Body::new();
        let pos = p.map(|v| v * 256);
        for (walk, surprise) in [(true, false), (false, true), (false, false)] {
            let flags1 = player_body::door_flags(walk, surprise);
            body.publish(pos, pos, player_body::State { flags1, ..Default::default() });
            let event = if flags1 == 0 { baba.tick(distance, height, false).unwrap() } else { Event::None };
            if walk || surprise {
                assert_eq!(baba.stage, Stage::Idle);
                assert!(body.cylinder().immovable);
            } else {
                assert_eq!(event, expected);
                assert!(!body.cylinder().immovable);
            }
        }
    }
}
#[test]
fn scrub_waits_during_the_barred_door_and_resumes_on_the_same_frame() {
    use crate::hintnuts::{CAT_ENEMY, Context, Scrub};
    use crate::nf::W;
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let mesh = std::fs::read(root.join("scenes/ydan_scene.col")).unwrap();
    let col = collision::Col::new(&mesh).unwrap();
    let clips = std::fs::read(root.join("actors/hintnuts.skm")).unwrap();
    let skm = skeleton::Skm::new(&clips).unwrap();
    let actors = std::fs::read(root.join("scenes/ydan_room_1.oact")).unwrap();
    let entry = actors::Oact::new(&actors).unwrap().entries().iter()
        .find(|e| e.id == hintnuts::ACTOR_ID).unwrap();
    let initial = Scrub::new(0, entry, &skm, 0x1000, 0x109b, false, 10).unwrap();
    let mut running = initial;
    running.always_update = true;
    assert!(running.paused_by_door(true));
    running.category = hintnuts::CAT_BG;
    assert!(!running.paused_by_door(true));
    let ctx = Context { player:[-500, 400, 501].map(W::units), ..Context::default() };
    let run = |pause| {
        let mut scrub = initial;
        let mut counter = 0;
        let mut flower = CAT_ENEMY;
        let mut shots = Vec::new();
        for tick in 0..(pause + 110) {
            if scrub.paused_by_door(tick < pause) { continue; }
            let events = scrub.update(&skm, &ctx, &mut counter, &mut flower, Some(&col)).unwrap();
            if let Some(shot) = events.nut { shots.push((tick as i32 - pause as i32, shot)); }
        }
        (shots, scrub.act, scrub.pos, scrub.anim.frame, counter, flower)
    };
    let baseline = run(0);
    assert!(!baseline.0.is_empty());
    // Walk-in followed by DoorShutter_WaitPlayerSurprised's 32 updates.
    assert_eq!(run(32 + 32), baseline);
}
#[test]
fn scrub_nut_resolves_walls_at_the_original_ten_unit_height() {
    use crate::hintnuts::{Nut, NutContact, NutStep};
    use crate::nf::W;
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let mesh = std::fs::read(root.join("scenes/ydan_scene.col")).unwrap();
    let col = collision::Col::new(&mesh).unwrap();
    // Western scrub in Room 9. The original's float pass leaves the nut at (-839.23, -951.00) here.
    let yaw = 27584;
    let mut nut = Nut::spawn([
        W(-946 * 256 + ((nf::sin_q15(yaw) * (23 * 256)) >> 15)),
        W::units(-1880 + 12),
        W(-767 * 256 + ((nf::cos_q15(yaw) * (23 * 256)) >> 15)),
    ], yaw);
    for _ in 0..13 {
        assert_eq!(nut.update(Some(&col), false), NutStep::Register);
    }
    assert_eq!(nut.contact, NutContact::Hit);
    assert_eq!(nut.pos.map(W::trunc), [-839, -1868, -951]);
    assert_eq!(nut.update(Some(&col), false), NutStep::Impact);
}
#[test]
fn room9_scrub_uses_the_wall_probe_height_instead_of_the_cylinder_height() {
    use crate::hintnuts::{Context, Scrub, Strike};
    use crate::nf::W;
    use crate::skeleton::Skm;
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let mesh = std::fs::read(root.join("scenes/ydan_scene.col")).unwrap();
    let col = collision::Col::new(&mesh).unwrap();
    let clips = std::fs::read(root.join("actors/hintnuts.skm")).unwrap();
    let skm = Skm::new(&clips).unwrap();
    let actors = std::fs::read(root.join("scenes/ydan_room_9.oact")).unwrap();
    let entry = actors::Oact::new(&actors)
        .unwrap()
        .entries()
        .iter()
        .find(|e| e.id == hintnuts::ACTOR_ID && e.params == 0x9c03)
        .unwrap();
    let mut scrub = Scrub::new(2, entry, &skm, 0x1000, 0x109b, false, 10).unwrap();
    let mut counter = 2;
    let mut flower = hintnuts::CAT_ENEMY;
    // The third reflected hit, with Link standing south of the scrub.
    scrub.pending = Strike::Nut;
    let mut ctx = Context {
        player: [-942, -1880, -522].map(W::units),
        ..Context::default()
    };
    for _ in 0..100 {
        let prev = scrub.pos.map(W::trunc);
        ctx.in_water = col
            .water_surface(prev[0], prev[2], 9)
            .is_some_and(|(y, _)| prev[1] <= y);
        // Run the same tick without background resolution to get the unbiased endpoint.
        let (mut raw, mut count, mut child) = (scrub, counter, flower);
        raw.update(&skm, &ctx, &mut count, &mut child, None).unwrap();
        scrub.update(&skm, &ctx, &mut counter, &mut flower, Some(&col)).unwrap();
        if scrub.wall.is_some() {
            let next = raw.pos.map(W::trunc);
            let contact = |radius, height| {
                let (hit, _) = col.sph_vs_wall(next, prev, radius, height).unwrap();
                [hit[0], hit[2]]
            };
            // EnHintnuts_Update supplies wall height 20 and cylinder radius 18. The original's float pass gives (-997.8, -864.1)
            // from these whole units, at the cylinder's height 32 too.
            let expected = contact(18, 20);
            assert_ne!(expected, contact(20, 18));
            let [x, _, z] = scrub.pos.map(W::trunc);
            assert_eq!([x, z], expected);
            return;
        }
    }
    panic!("the running scrub did not reach the wall");
}
#[path = "../../../game/src/skullwall.rs"]
pub mod skullwall;
#[path = "../../../game/src/gold.rs"]
pub mod gold;
#[path = "../../../game/src/item_hits.rs"]
pub mod item_hits;
#[path = "../../../game/src/seed.rs"]
pub mod seed;
#[path = "../../../game/src/held_items.rs"]
pub mod held_items;
#[path = "../../../game/src/player_items.rs"]
pub mod player_items;
#[path = "../../../game/src/message_data.rs"]
pub mod message;
#[path = "../../../game/src/shopkeeper.rs"]
pub mod shopkeeper;
#[path = "../../../game/src/shopkeeper_actor.rs"]
pub mod shopkeeper_actor;
#[path = "../../../game/src/chest_camera.rs"]
pub mod chest_camera;
#[path = "../../../game/src/followcam.rs"]
pub mod followcam;
#[path = "../../../game/src/onepoint.rs"]
pub mod onepoint;
#[path = "../../../game/src/shop_goods.rs"]
pub mod shop_goods;
#[path = "../../../game/src/shop_purchase.rs"]
pub mod shop_purchase;
#[path = "../../../game/src/kanban.rs"]
pub mod kanban;
#[path = "../../../game/src/goroiwa.rs"]
pub mod goroiwa;
#[path = "../../../game/src/comp_region.rs"]
pub mod comp_region;

#[cfg(test)]
mod chest_pose_tests {
    use super::skeleton::{Pose, Skm};
    use psx_gte::math::Mat3I16;

    #[test]
    fn cooked_child_chest_indices_and_native_root_restoration_match_runtime() {
        let raw = std::fs::read(std::env::var("OOT_CRAWL_SKM").unwrap()).unwrap();
        let words: Vec<u32> = raw
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) };
        let skm = Skm::new(bytes).unwrap();
        let clips = skm.anims();
        // Shop appends native GetItemB at23; original chest clips stay19..22. The held-item stance clips follow (player_stance.rs
        // FIGHTER_WAIT_LONG..FIGHTER_RUN_LONG are 26..28 of this bank), then the six idle fidgets (player.rs FIDGET_LOOK..FIDGET_HEAT2,
        // 29..34), so the cooked bank has 35 clips.
        assert_eq!(clips.len(), 35);
        assert_eq!(clips[29..35].iter().map(|c| c.frame_count).collect::<Vec<_>>(), [184, 138, 90, 100, 36, 24]);
        assert_eq!(clips[23].frame_count, 22);
        for (i, count) in [(19, 80), (20, 71), (21, 133), (22, 22), ] {
            assert_eq!(clips[i].frame_count, count);
        }
        let mut pose = Pose::new();
        pose.root_scale = 2621;
        assert!(pose.compute_q12_chest(&skm, 21, 100 * 4096, &Mat3I16::IDENTITY));
        assert_eq!(pose.root, [-57, 3377, 0]);
        assert!(pose.compute_q12_with_root(
            &skm,
            19,
            20 * 4096,
            &Mat3I16::IDENTITY,
            Some(([-57, 0], true))
        ));
        assert_eq!([pose.root[0], pose.root[2]], [-57, 0]);
        assert_ne!(pose.root[1], 3377);
    }
}

#[cfg(test)]
mod keeper_visual_probe {
    use super::{collision::Col, skeleton::{rot_y16, Pose, Skm}};

    #[test]
    fn original_keeper_floor_and_jumping_pose() {
        // The tests run in the crate directory: name the cooked files from the repository root.
        let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data");
        let bytes = std::fs::read(format!("{data}/scenes/kokiri_shop_scene.col")).unwrap();
        let col = Col::new(&bytes).unwrap();
        assert_eq!(col.entity_floor(0, 50, -26), Some((0, 47)));
        let bytes = std::fs::read(format!("{data}/actors/kokiri_keeper.skm")).unwrap();
        let skm = Skm::new(&bytes).unwrap();
        let mut pose = Pose::new();
        assert!(pose.compute(&skm, 0, 0, &rot_y16(0)));
        assert_eq!(pose.root, [0, 2433, -248]);
        assert_eq!(pose.pos[14], [0, 3776, -383]);
        // Original object_masterkokiri idle jumps above the native counter.
        // Retain its full root-motion range rather than raising actor placement.
        assert_eq!(skm.anims()[0].frame_count, 30);
        let roots: Vec<_> = (0..30)
            .map(|frame| skm.frame(0, frame).unwrap()[1])
            .collect();
        assert_eq!(roots.iter().min(), Some(&2148));
        assert_eq!(roots.iter().max(), Some(&3614));
    }
}

#[cfg(test)]
mod sword_original_geometry {
    use super::{collision::Col, player::{Action, Input, Player}, skeleton::{rot_y16, Pose, Skm}, sword::{Bank, Sword}, sword_collision::grass_hit_distance};

    #[test]
    fn authored_child_slash_reaches_original_grass_cylinder_after_draw() {
        for simulation_collision in [false, true] {
        for batch in 1..=4 {
        let col_bytes = std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap();
        let col = Col::new(&col_bytes).unwrap();
        let skm_bytes = std::fs::read(std::env::var("OOT_CRAWL_SKM").unwrap()).unwrap();
        let skm = Skm::new(&skm_bytes).unwrap();
        let bank_bytes = std::fs::read(std::env::var("OOT_SWORD_BANK").unwrap()).unwrap();
        let bank = Bank::parse(&bank_bytes).unwrap();
        // Original spot04 room0 placement60, En_Kusa params0x0200.
        let grass = [-835, col.entity_floor(-835, 150, 605).unwrap().0, 605];
        let mut player = Player::new([-835, 120, 635], -32768);
        let mut sword = Sword::new();
        let mut pose = Pose::new();
        pose.root_scale = 2621;
        assert!(sword.press(&bank, true, true, true, false));
        let mut hits = 0;
        let mut active_draws = 0;
        let mut quads = 0;
        for tick in 0..36 {
            // The actual outer AT pass consumes the preceding draw's quads.
            for sweep in &mut sword.sweeps {
                if let Some(quad) = sweep.take() {
                    quads += 1;
                    hits += usize::from(grass_hit_distance(&quad, grass, crate::nf::Sq::MAX).is_some());
                }
            }
            player.update(&Input::default(), 0, Some(&col), &skm);
            sword.advance(&bank);
            sword.apply_motion(&bank, &mut player);
            player.action = if sword.busy() { Action::Sword } else { Action::Idle };
            if simulation_collision { sword.register_tick(&bank, &player); }
            if sword.busy() && (tick + 1) % batch == 0 {
                assert!(pose.compute_q12_with_root(&bank.held, sword.animation.anim as usize,
                    (sword.animation.frame.max(0) as u32) & !4095,
                    &rot_y16(player.shape_yaw), sword.pose_root()));
                active_draws += usize::from(sword.weapon_active());
                if !simulation_collision { sword.register_draw(&pose, player.pos); }
            }
        }
        println!("simulation collision={simulation_collision}, ticks per draw={batch}: active draws={active_draws}, quads={quads}, hits={hits}");
        if simulation_collision { assert_eq!(hits, 4, "native collision must survive presentation batching"); }
        else if batch >= 3 { assert_eq!(quads, 0, "old draw-only path reproduces starvation"); }
        else { assert!(hits > 0, "authored hand matrices must hit original grass"); }
        // Deactivation must discard both pending AT and its preceding position:
        // reactivation primes a new blade instead of sweeping from an old pose.
        if simulation_collision {
            for sweep in &mut sword.sweeps {
                sweep.register([crate::nf::W::units(1), crate::nf::W::ZERO, crate::nf::W::ZERO], [crate::nf::W::units(0), crate::nf::W::ZERO, crate::nf::W::ZERO]);
                sweep.register([crate::nf::W::units(2), crate::nf::W::ZERO, crate::nf::W::ZERO], [crate::nf::W::units(1), crate::nf::W::ZERO, crate::nf::W::ZERO]);
                assert!(sweep.pending.is_some());
            }
            sword.collider_active = false;
            sword.register_tick(&bank, &player);
            for sweep in &mut sword.sweeps {
                assert!(sweep.pending.is_none());
                sweep.register([crate::nf::W::units(100), crate::nf::W::ZERO, crate::nf::W::ZERO], [crate::nf::W::units(99), crate::nf::W::ZERO, crate::nf::W::ZERO]);
                assert!(sweep.pending.is_none(), "inactive tick must clear old position");
            }
        }
        }
        }
    }
}

#[cfg(test)]
mod baba_reward_tests {
    #[test]
    fn original_single_stick_short_first_award_and_owned_immediate_award_are_once_only() {
        use crate::save::{SaveContext,item_get::{ItemGet,Presentation,ChestAnimation,Reward},inventory::Item};
        let mut save=SaveContext::new_game();let mut flow=ItemGet::new();
        let contract=flow.accept(0xC700_0000,7,&save).unwrap();
        assert_eq!(contract.reward,Reward::Item(Item::DekuStick));
        assert_eq!((contract.text_id,contract.chest_animation,contract.presentation),(0x37,ChestAnimation::Short,Presentation::Textbox));
        flow.award(&mut save,None).unwrap();assert_eq!((save.inventory.items[0],save.inventory.ammo[0]),(0,1));
        assert!(flow.award(&mut save,None).is_err());flow.finish().unwrap();
        assert_eq!(flow.accept(0xC700_0001,7,&save).unwrap().presentation,Presentation::Immediate);
        flow.award(&mut save,None).unwrap();flow.finish().unwrap();assert_eq!(save.inventory.ammo[0],2);
    }

    /// GI 0x48 is GI_RECOVERY_HEART (z_player.c sGetItemTable): text 0x55, chest chime, Health_ChangeBy 0x10 up to the capacity. Its table entry
    /// says CHEST_ANIM_LONG, but Item_CheckObtainability never returns ITEM_NONE for it, so Player_ActionHandler_2 opens its chest short.
    #[test]
    fn the_small_chest_reward_0x48_is_a_recovery_heart() {
        use crate::save::{SaveContext,item_get::{ItemGet,ChestAnimation,Reward}};
        let mut save=SaveContext::new_game();let mut flow=ItemGet::new();save.health=0x18;
        let contract=flow.accept(0x0A00_0000,-0x48,&save).unwrap();
        assert_eq!((contract.reward,contract.text_id,contract.chest_animation),(Reward::RecoveryHeart,0x55,ChestAnimation::Short));
        assert!(flow.is_currency());
        flow.award(&mut save,Some(0)).unwrap();flow.finish().unwrap();assert_eq!(save.health,0x28);
        flow.accept(0x0A00_0001,-0x48,&save).unwrap();flow.award(&mut save,Some(0)).unwrap();assert_eq!(save.health,0x30);
    }

    /// Mido's small chests: GI 0x4C GI_RUPEE_GREEN (text 0x6F) and 0x4D GI_RUPEE_BLUE (text 0xCC), short chest animation, chest chime.
    #[test]
    fn small_chest_rupees_are_green_and_blue() {
        use crate::save::{SaveContext,item_get::{ItemGet,ChestAnimation,Reward}};
        let mut save=SaveContext::new_game();let mut flow=ItemGet::new();
        let before=save.rupees();
        let contract=flow.accept(0x0A00_0002,-0x4c,&save).unwrap();
        assert_eq!((contract.reward,contract.text_id,contract.chest_animation),(Reward::GreenRupee,0x6f,ChestAnimation::Short));
        assert!(flow.is_currency());flow.award(&mut save,None).unwrap();flow.finish().unwrap();
        let contract=flow.accept(0x0A00_0003,-0x4d,&save).unwrap();
        assert_eq!((contract.reward,contract.text_id,contract.chest_animation),(Reward::BlueRupee,0xcc,ChestAnimation::Short));
        flow.award(&mut save,None).unwrap();flow.finish().unwrap();
        save.fill_wallet(0);assert_eq!(save.rupees(),before+6);
    }
}

#[path = "../../../game/src/world_directory.rs"]
pub mod world_directory;

#[path = "../../../game/src/prm.rs"]
pub mod prm;
#[path = "../../../game/src/skin.rs"]
pub mod skin;
#[cfg(test)]
mod skin_tests;
#[path = "../../../game/src/shield_models.rs"]
pub mod shield_models;

#[path = "../../../game/src/shield.rs"]
pub mod shield;

#[path = "../../../game/src/player_body.rs"]
pub mod player_body;

/// Existing host adapter retains the production full-angle pose transform.
pub fn body_pose_rotation(yaw:i16)->psx_gte::math::Mat3I16 {skeleton::rot_y16(yaw)}
#[path = "../../../game/src/shield_collision.rs"]
pub mod shield_collision;
#[path = "../../../game/src/shield_guard.rs"]
pub mod shield_guard;
#[cfg(all(test, feature = "crouch-check"))]
mod crouch;
// Independent fixture until the targeting bank and action can be admitted together.
#[path = "../../../game/src/target_guard.rs"]
pub mod target_guard;

#[path = "../../../game/src/player_hit.rs"]
pub mod player_hit;

#[path = "../../../game/src/game_over.rs"]
pub mod game_over;

#[path = "../../../game/src/manual_save.rs"]
pub mod manual_save;

#[path = "../../../game/src/pause_asset.rs"]
pub mod pause_asset;
#[path = "../../../game/src/game_over_asset.rs"]
pub mod game_over_asset;

#[path = "../../../game/src/save_startup.rs"]
pub mod save_startup;

#[path = "../../../game/src/name_entry.rs"]
pub mod name_entry;
#[path = "../../../game/src/file_window.rs"]
pub mod file_window;
#[cfg(test)]
#[path = "../../../game/src/treemouth.rs"]
pub mod treemouth;
#[cfg(test)]
#[path = "../../../game/src/treemouth_bank.rs"]
pub mod treemouth_bank;
#[cfg(test)]
#[path = "../../../game/src/tree_sequence.rs"]
pub mod tree_sequence;

// scene_runtime includes the generated scene table, which names the game's Kit and workspace Class. The host crate carries copies of those two
// fieldless enums (the variants the table uses; a variant the table names that is missing here fails the build).
pub mod gameplay_objects {
    /// Host copy of game/src/gameplay_objects.rs `Kit`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kit { Forest, Interior, House, Shop, Dungeon, Boss, Retired }
}
pub mod scene_actors {
    /// Host copy of game/src/scene_actors/layout.rs `Class`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Class { Overworld, Tree, Nightmare }
    /// Host stand-in for game/src/scene_actors/ocarina.rs: the ocarina is never out in these checks.
    pub mod ocarina { pub fn active() -> bool { false } }
}
/// Host stand-in for game/src/frametime.rs: the music the card's paced frames keep playing.
pub mod frametime { pub fn pump_music() {} }
/// Host stand-in for game/src/scene_data.rs (the game reads the blobs from its pack; the host checks do not need them).
pub mod scene_data {
    pub struct Blobs { pub spawns: &'static [u8], pub env: &'static [u8], pub bgcam: &'static [u8], pub card: &'static [u8] }
    pub fn get(_scene: crate::scene_runtime::SceneId) -> Blobs { Blobs { spawns: &[], env: &[], bgcam: &[], card: &[] } }
}
#[path = "../../../game/src/scene_runtime.rs"]
pub mod scene_runtime;

#[test]
#[ignore = "requires cooked follow-scene environments beside OOT_COL"]
fn battle_collision_uses_room_flags_not_skybox_id() {
    use scene_runtime::SceneId as Id;
    let col = std::path::PathBuf::from(std::env::var_os("OOT_COL").unwrap());
    // Scene command 0x11 byte 4 and room command 0x12 byte 4. Room
    // flags agree across the 31 base rooms in the eight follow scenes.
    let cases = [
        (Id::Kokiri, "spot04", 0x1d, false),
        (Id::LostWoods, "spot10", 0x1d, false),
        (Id::DekuTree, "ydan", 0x1d, true),
        (Id::DekuBoss, "ydan_boss", 0x1d, true),
        (Id::HyruleField, "spot00", 1, false),
        (Id::GerudoValley, "spot09", 1, false),
        (Id::DeathMountainTrail, "spot16", 1, false),
        (Id::CutsceneMap, "hiral_demo", 5, false),
    ];
    assert_eq!((0..scene_runtime::SCENE_COUNT).filter(|i| Id::from_index(*i as u8).follow_camera()).count(), cases.len());
    for (scene, name, id, disabled) in cases {
        assert!(scene.follow_camera());
        let bytes = std::fs::read(col.with_file_name(format!("{name}_scene.oenv"))).unwrap();
        assert_eq!(crate::env::Env::new(&bytes).unwrap().skybox_id(), Some(id), "{name}");
        assert_eq!(scene.battle_skybox_disabled(), disabled, "{name}");
    }
}

#[path="../../../game/src/dyna_owners.rs"]
pub mod dyna_owners;
#[path="../../../game/src/dyna_pool.rs"]
pub mod dyna_pool;
#[path="../../../game/src/dynamic_floor.rs"]
pub mod dynamic_floor;
#[path="../../../game/src/actors/chest_clock.rs"]
pub mod chest_clock;

#[path="../../../game/src/actor_owner.rs"]
pub mod actor_owner;

#[path="../../../game/src/player_focus_bank.rs"]pub mod player_focus_bank;
#[path="../../../game/src/attention_math.rs"]pub mod attention_math;
#[path="../../../game/src/cam_roll.rs"]pub mod cam_roll;
#[cfg(test)]
#[path="../../../game/src/attention.rs"]pub mod attention;
#[path="../../../game/src/focus_math.rs"]pub mod focus_math;

#[cfg(feature="focusedconsumer")]
#[path="native_math_binding.rs"]pub mod karebaba;
#[path="../../../game/src/focus_camera.rs"]pub mod focus_camera;
#[path="../../../game/src/talk_math.rs"]pub mod talk_math;
#[path="../../../game/src/lift_math.rs"]pub mod lift_math;
/// What the follow camera holds of the talk camera. `talk_camera.rs` itself needs the game's actor pool, which this crate
/// does not build, so only the state the follow camera touches is declared here.
pub mod talk_camera {
    pub use crate::talk_math::{Interface, LETTERBOX_LARGE, LETTERBOX_MEDIUM, LETTERBOX_NONE, AROUND_PITCH, AROUND_YAW};
    #[derive(Clone, Copy)]
    pub struct Talk { pub active: bool }
    impl Talk { pub const fn new() -> Self { Self { active: false } } }
}

#[cfg(feature="scene-bundle")]
#[path="scene_bundle_fixture.rs"]
pub mod loader;
#[cfg(feature="scene-bundle")]
#[path="../../../game/src/scene_bundle.rs"]
pub mod scene_bundle;

#[path="../../../game/src/gohma_bank.rs"]
pub mod gohma_bank;
#[cfg(test)]
mod gohma_checks {
    use super::*;
    #[repr(C, align(4))]
    struct Aligned<const N: usize>([u8; N]);
    static BANK: Aligned<{ include_bytes!("../../../data/actors/gohma.gmb").len() }> =
        Aligned(*include_bytes!("../../../data/actors/gohma.gmb"));
    #[test]
    fn the_cooked_bank_parses_and_samples() {
        let mut slot = core::mem::MaybeUninit::<gohma_bank::Bank>::uninit();
        // Her name card follows the bank in the chunk (the bank's length is its header's word at 20), as gohma_world reads it.
        let declared = u32::from_le_bytes([BANK.0[20], BANK.0[21], BANK.0[22], BANK.0[23]]) as usize;
        assert!(declared <= BANK.0.len(), "declared");
        assert!(gohma_bank::Bank::new_at(slot.as_mut_ptr(), &BANK.0[..declared]), "bank");
        // SAFETY: `new_at` returned true, so it wrote the whole bank.
        let bank = unsafe { slot.assume_init_ref() };
        assert_eq!(bank.anims, 19);
        let parts = bank.parts.iter().flatten().count();
        assert!(parts >= 3);
        for clip in 0..bank.anims {
            let frames = bank.frames(clip).unwrap();
            assert!(bank.joints(clip, 0).is_some());
            assert!(bank.joints(clip, frames as usize - 1).is_some());
            assert!(bank.joints(clip, frames as usize).is_none());
        }
        assert_eq!(bank.limb(0).joint, [0, 4000, 0]);
    }
}

/// Saved scene flags: the collectible getter queries the saved bit, the setter does not create one at flag 0 (moved from the
/// deleted tools/actor-check, `opening_lifecycle`).
#[cfg(test)]
mod scene_flag_tests {
    use crate::save::{ActiveSceneFlags, SavedSceneFlags};

    #[test]
    fn flag_zero_getter_queries_saved_bit_but_setter_does_not_create_it() {
        let mut flags = ActiveSceneFlags::new(SavedSceneFlags::EMPTY);
        flags.set_collectible(0).unwrap();
        assert!(!flags.collectible(0).unwrap());
        assert_eq!(flags.saved.collect, 0);
        // This is an input to the native getter, not a pickup-produced kill mask.
        let mut loaded = ActiveSceneFlags::new(SavedSceneFlags { collect: 1, ..SavedSceneFlags::EMPTY });
        assert!(loaded.collectible(0).unwrap());
        loaded.set_collectible(0).unwrap();
        assert_eq!(loaded.saved.collect, 1);
        for flag in [31, 32, 63] {
            flags.set_collectible(flag).unwrap();
            assert!(flags.collectible(flag).unwrap());
        }
        assert_eq!(flags.saved.collect, 1u32 << 31);
        let reloaded = ActiveSceneFlags::new(flags.saved);
        assert!(reloaded.collectible(31).unwrap());
        assert!(!reloaded.collectible(32).unwrap());
        assert!(!reloaded.collectible(63).unwrap());
    }

    /// A collected flag below 32 is saved with the scene, one at 32 and above is temporary: after the scene is left and a second
    /// scene entered and left, only the saved one is restored (native Play_SaveSceneFlags stores collect, not tempCollect). From the
    /// deleted tools/actor-check `opening_lifecycle`, minus its ActorSystem half.
    #[test]
    fn saved_collectible_flags_survive_a_scene_change_and_temporary_ones_do_not() {
        use crate::save::SaveContext;
        let mut save = SaveContext::new_game();
        let mut flags = save.enter_scene(0x55).unwrap();
        flags.set_collectible(18).unwrap();
        flags.set_collectible(36).unwrap();
        assert!(flags.collectible(18).unwrap() && flags.collectible(36).unwrap());
        save.leave_scene(0x55, &flags).unwrap();
        let shop = save.enter_scene(0x2d).unwrap();
        save.leave_scene(0x2d, &shop).unwrap();
        let returned = save.enter_scene(0x55).unwrap();
        assert!(returned.collectible(18).unwrap());
        assert!(!returned.collectible(36).unwrap());
    }
}

/// How far the two arctangents the game computes with stray from the original's `Math_Atan2S` (sys_math_atan.c: a 1025-entry table on `y / x`,
/// which `attention_math::atan2_s` follows exactly). Measured on a grid of integer vectors up to 64,000 units out (32,805 vectors over five scales):
/// `fixed::yaw_of` (every actor's heading, through `titlecam::atan2_s16`'s rational form) is off by up to 20 binang (mean 10, 0.11 degrees at most),
/// `nf::atan2_binang` (the minimax polynomial) by up to 6 (mean 1.9). Unifying on the table moves every actor's yaw by that much, so every tick-locked
/// route and golden would be re-proven first; this test pins the drift so a change in either direction is noticed.
#[cfg(test)]
mod atan_drift_against_the_original_table {
    use super::{attention_math::atan2_s, fixed, nf::atan2_binang};

    fn distance(a: i16, b: i16) -> i32 {
        (a.wrapping_sub(b) as i32).abs()
    }

    #[test]
    fn yaw_of_is_within_20_binang_and_nf_within_6() {
        let (mut worst_yaw_of, mut worst_nf) = (0, 0);
        for scale in [1i32, 7, 100, 1000, 1600] {
            for dx in (-40..=40).map(|v| v * scale) {
                for dz in (-40..=40).map(|v| v * scale + 3) {
                    if dx == 0 && dz == 0 {
                        continue;
                    }
                    let original = atan2_s(dz, dx);
                    worst_yaw_of = worst_yaw_of.max(distance(fixed::yaw_of(dx, dz), original));
                    worst_nf = worst_nf.max(distance(atan2_binang(dz, dx), original));
                }
            }
        }
        assert_eq!((worst_yaw_of, worst_nf), (20, 6));
    }
}

#[cfg(test)]
mod message_sound_tests {
    use crate::message::{player_name, Dialogue, Message, Update, HOST_NAME_CODES};

    /// One OMSG page (`tools/oot-extract/src/msg.rs` write_pages): `line` (format 0 timing), an END, `flags`, then the item
    /// icon (bit 2) and the sound with the character it plays at (bit 1).
    fn page_with(version: u8, flags: u8, line: &[u8], icon: Option<u8>, sfx: Option<(u16, u16)>) -> Vec<u8> {
        let mut record = vec![0, 0, 0x95, 0x10, 0, 1, 0x02, flags, 0, 0, 1, 0, line.len() as u8];
        record.extend_from_slice(line);
        if let Some(item) = icon {
            record.push(item);
            record.extend_from_slice(b"OSPR");
            record.extend_from_slice(&[0; 556]);
        }
        if let Some((id, at)) = sfx {
            record.extend_from_slice(&at.to_le_bytes());
            record.extend_from_slice(&id.to_le_bytes());
        }
        let length = record.len() as u16;
        record[..2].copy_from_slice(&length.to_le_bytes());
        let mut out = b"OMSG".to_vec();
        out.extend_from_slice(&[version, 0, 0x95, 0x10, 0, 1, 1, 0]);
        out.extend_from_slice(&record);
        out
    }

    fn page(sfx: Option<u16>) -> Vec<u8> {
        page_with(2, u8::from(sfx.is_some()) << 1, b"Hi", None, sfx.map(|id| (id, 0)))
    }

    /// `MESSAGE_TIME`'s five (token, place) pairs are part of a line the page accepts (text 0x71B1), and a place byte past the
    /// line's end or past 0x7F is not.
    #[test]
    fn the_clock_tokens_of_a_line_are_accepted_and_a_cut_one_is_not() {
        let line = b"time: \x0c\x00\x0c\x01\x0c\x02\x0c\x03\x0c\x04!";
        let blob = page_with(3, 0, line, None, None);
        let message = Message::new(&blob).expect("a line with the clock parses");
        assert!(message.gameplay_supported());
        assert_eq!(message.line(0).as_bytes(), line);
        assert!(Message::new(&page_with(3, 0, b"time: \x0c", None, None)).is_none(), "a token cut off by the line's end");
        assert!(Message::new(&page_with(3, 0, b"time: \x0c\x90", None, None)).is_none(), "a place past 0x7F");
    }

    /// A choice page: a question line, then `options` (OMSG4, terminal 0x1B, argument = first option line << 8 | option count).
    fn choice_page(options: &[&[u8]]) -> Vec<u8> {
        let lines: Vec<&[u8]> = core::iter::once(&b"What?"[..]).chain(options.iter().copied()).collect();
        let mut record = vec![0, 0, 0x95, 0x10, 0, 1, 0x1b, 0, options.len() as u8, 1, lines.len() as u8, 0];
        for line in &lines {
            record.push(line.len() as u8);
            record.extend_from_slice(line);
        }
        let length = record.len() as u16;
        record[..2].copy_from_slice(&length.to_le_bytes());
        let mut out = b"OMSG".to_vec();
        out.extend_from_slice(&[4, 0, 0x95, 0x10, 0, 1, 1, 0]);
        out.extend_from_slice(&record);
        out
    }

    #[test]
    fn a_three_option_choice_walks_to_its_third_option_and_no_further() {
        use crate::message::{ChoiceInput, Terminal};
        let blob = choice_page(&[b"Map", b"Items", b"None"]);
        let message = Message::new(&blob).expect("a three-choice page parses");
        assert_eq!(message.terminal, Terminal::Choice { first_line: 1 });
        assert_eq!(message.choices(), 3);
        // An option count that does not match the lines is refused, as is an empty option.
        let mut bad = choice_page(&[b"Map", b"Items", b"None"]);
        bad[12 + 8] = 2;
        assert!(Message::new(&bad).is_none());
        assert!(Message::new(&choice_page(&[b"Map", b"", b"None"])).is_none());
        let two = choice_page(&[b"Yes", b"No"]);
        assert_eq!(Message::new(&two).unwrap().choices(), 2);
        let mut dialogue = Dialogue::new(message);
        let mut input = ChoiceInput::new();
        for _ in 0..40 {
            dialogue.update_owned(false, false, 0, &mut input);
        }
        // One step per stick excursion past -30, to the last option and no further.
        for want in [1, 2, 2] {
            dialogue.update_owned(false, false, -60, &mut input);
            dialogue.update_owned(false, false, 0, &mut input);
            assert_eq!(dialogue.choice_index(), Some(want));
        }
        assert_eq!(dialogue.update_owned(true, false, 0, &mut input), Update::Choice(2));
        // Two options stop at the second.
        let mut dialogue = Dialogue::new(Message::new(&two).unwrap());
        for _ in 0..40 {
            dialogue.update_owned(false, false, 0, &mut input);
        }
        for want in [1, 1] {
            dialogue.update_owned(false, false, -60, &mut input);
            dialogue.update_owned(false, false, 0, &mut input);
            assert_eq!(dialogue.choice_index(), Some(want));
        }
    }

    #[test]
    fn a_page_reads_its_sound_and_keeps_its_text() {
        let with = page(Some(0x6844));
        let message = Message::new(&with).expect("a page with a sound parses");
        assert_eq!(message.sfx(), Some((0x6844, 0)));
        assert_eq!(message.line(0), "Hi");
        assert!(!message.unskippable);
        let without = page(None);
        assert_eq!(Message::new(&without).expect("a page without one parses").sfx(), None);
        // The id is not text: the record must end right after it.
        let mut longer = page(Some(0x6844));
        longer.push(0);
        longer[12] += 1;
        assert!(Message::new(&longer).is_none());
        // The page still runs to its close.
        let mut dialogue = Dialogue::new(message);
        let mut closed = false;
        for _ in 0..20 {
            closed |= dialogue.update(true, false) == Update::Closed;
        }
        assert!(closed);
    }

    #[test]
    fn tokens_need_omsg3_and_a_shift_keeps_its_count_in_the_line() {
        let line = b"\x0d\x1fA\x07B";
        assert!(Message::new(&page_with(2, 0, line, None, None)).is_none());
        let blob = page_with(3, 0, line, None, None);
        let message = Message::new(&blob).expect("tokens parse in OMSG3");
        assert_eq!(message.total_chars(), 5);
        // A count of 0x1F is a shift, not a name slot: all five bytes come out one a tick.
        assert_eq!(message.revealed_after(5), 5);
        assert!(Message::new(&page_with(3, 0, b"\x0d", None, None)).is_none());
        assert!(Message::new(&page_with(3, 0, b"\x0d\x90", None, None)).is_none());
        // The icon's place needs the page's icon.
        assert!(Message::new(&page_with(3, 0, b"\x0eHi", None, None)).is_none());
        let iconic = page_with(3, 4, b"\x0eHi", Some(0x3b), None);
        let message = Message::new(&iconic).expect("an icon page parses");
        assert_eq!(message.icon().map(|(item, ospr)| (item, ospr.len())), Some((0x3b, 560)));
    }

    #[test]
    fn name_slots_past_the_name_take_no_time() {
        // "Hi, " + eight name slots + "!": a four-letter name ends at tick 8, the "!" at 9.
        let line = b"Hi, \x18\x19\x1a\x1b\x1c\x1d\x1e\x1f!";
        let blob = page_with(3, 0, line, None, None);
        let message = Message::new(&blob).unwrap();
        // SAFETY: host tests in this module are the only writers of the host name.
        unsafe { HOST_NAME_CODES = [0xDF; 8] };
        assert_eq!(player_name(), (*b"Link    ", 4));
        assert_eq!(message.revealed_after(8), 12);
        assert_eq!(message.revealed_after(9), 13);
        // "Al": a name the file select typed (FILENAME_UPPERCASE('A'), FILENAME_LOWERCASE('l')).
        unsafe { HOST_NAME_CODES = [0xAB, 0xC5 + 11, 0xDF, 0xDF, 0xDF, 0xDF, 0xDF, 0xDF] };
        assert_eq!(player_name().1, 2);
        assert_eq!(&player_name().0[..2], b"Al");
        assert_eq!(message.revealed_after(6), 12);
        assert_eq!(message.revealed_after(7), 13);
        unsafe { HOST_NAME_CODES = [0xDF; 8] };
    }

    #[test]
    fn the_text_reaches_the_sound_character_one_tick_at_a_time() {
        let blob = page_with(2, 2, b"Hey! Go", None, Some((0x6844, 5)));
        let mut dialogue = Dialogue::new(Message::new(&blob).unwrap());
        // Nothing plays before the box is open and the text has reached the fifth character.
        for _ in 0..13 {
            dialogue.update(false, false);
            assert!(dialogue.revealed() <= 5);
        }
        assert_eq!(dialogue.revealed(), 5);
        dialogue.update(false, false);
        assert_eq!(dialogue.revealed(), 6);
    }
}

/// Host stand-ins for the draw and sound sides of the Puzzles owner (the host checks run its Init and Tick).
pub mod vram {
    pub struct TexSlot;
}
pub mod sfx {
    #[cfg(test)]
    std::thread_local! {
        static REQUESTS: std::cell::RefCell<Vec<u16>> = const { std::cell::RefCell::new(Vec::new()) };
        static TIMES: std::cell::RefCell<Vec<(u16, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    pub fn play_id(_id: u16) {
        #[cfg(test)]
        REQUESTS.with(|ids| ids.borrow_mut().push(_id));
    }
    pub fn play_if_held(id: u16) {
        play_id(id);
    }
    /// A sound held while it is asked for, and one struck at a VBlank to come.
    pub fn sustain(id: u16) {
        play_id(id);
    }
    pub fn hold_at(id: u16, _gain_q8: i32, _pan: i32) {
        play_id(id);
    }
    pub fn play_at(id: u16, _at: u32) {
        play_id(id);
        #[cfg(test)]
        TIMES.with(|t| t.borrow_mut().push((id, _at)));
    }
    #[cfg(test)]
    pub fn take_requests() -> Vec<u16> {
        REQUESTS.with(|ids| ids.take())
    }
    #[cfg(test)]
    pub fn take_times() -> Vec<(u16, u32)> {
        TIMES.with(|t| t.take())
    }
}
/// The VBlank counter, where a test puts it.
pub mod vbl {
    std::thread_local! {
        static COUNT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    pub fn count() -> u32 {
        COUNT.get()
    }
    pub fn set(to: u32) {
        COUNT.set(to);
    }
    /// A VBlank goes by.
    pub fn wait() {
        COUNT.set(COUNT.get() + 1);
    }
}
pub mod room {
    pub fn set_additive(_: bool) {}
    pub fn render_actor_scrolled(_: &crate::prm::Prm, _: &[crate::vram::TexSlot], _: &psx_gte::math::Mat3I16, _: [i32; 3], _: [i32; 3], _: &psx_gte::math::Mat3I16, _: (u8, u8), _: bool, _: usize) {}
    pub fn render_actor_axes(_: &crate::prm::Prm, _: &[crate::vram::TexSlot], _: &psx_gte::math::Mat3I16, _: [i32; 3], _: [i32; 3], _: i16, _: [i32; 3], _: i32) {}
    pub fn render_actor_rotated(_: &crate::prm::Prm, _: &[crate::vram::TexSlot], _: &psx_gte::math::Mat3I16, _: [i32; 3], _: [i32; 3], _: &psx_gte::math::Mat3I16) {}
}
#[cfg(test)]
#[path = "../../../game/src/room_color.rs"]
mod room_color;
#[cfg(test)]
#[path = "../../../game/src/room_projection.rs"]
mod room_projection;
#[cfg(test)]
#[path = "../../../game/src/room_point.rs"]
mod room_point;
#[cfg(test)]
mod room_point_check;
#[path = "../../../game/src/room_puzzles.rs"]
pub mod room_puzzles;
#[path = "../../../game/src/room_actors.rs"]
pub mod room_actors;
#[path = "../../../game/src/chest_site.rs"]
pub mod chest_site;
#[path = "../../../game/src/steer.rs"]
pub mod steer;

#[cfg(test)]
mod steer_tests {
    use crate::{fixed, player::Input, steer};
    use psx_pad::{AnalogSticks, ButtonState, PadMode, PadState};

    fn pad(lx: u8, ly: u8) -> PadState {
        PadState { buttons: ButtonState::NONE, mode: PadMode::Analog, sticks: AnalogSticks { left_x: lx, left_y: ly, ..AnalogSticks::CENTERED }, id_low: 0x73, negcon: None }
    }

    /// The stick the hook sends walks Link the way it wants: Player's own reading of it (`Input::from_pad`, then
    /// `Math_Atan2S(stick_y, -stick_x)` plus the camera input yaw) lands within 300 binang (under two degrees) of the wanted yaw.
    #[test]
    fn steer_stick_reads_back_as_the_wanted_yaw() {
        let mut worst = 0i32;
        for cam in (-32768..32768).step_by(1500) {
            for yaw in (-32768..32768).step_by(700) {
                let (lx, ly) = steer::stick_for(yaw as i16, cam as i16, 60);
                let input = Input::from_pad(&pad(lx, ly), &PadState::NONE);
                let angle = fixed::atan2s(input.stick_y, -input.stick_x);
                let got = (cam as i16).wrapping_add(angle);
                worst = worst.max(i32::from(got.wrapping_sub(yaw as i16)).abs());
                let mag = fixed::hypot(input.stick_x, input.stick_y);
                assert!((55..=62).contains(&mag), "deflection {mag}");
            }
        }
        assert!(worst < 300, "worst {worst}");
    }

    /// The second pad's bytes decode to the waypoint the journey wrote: x in the left stick, z in the right, the radius in the d-pad.
    #[test]
    fn steer_waypoint_decodes_the_second_pad() {
        let [xl, xh] = (-1491i16).to_le_bytes();
        let [zl, zh] = 840i16.to_le_bytes();
        let cmd = PadState {
            buttons: ButtonState::from_bits(psx_pad::button::R1 | psx_pad::button::RIGHT | psx_pad::button::L1),
            mode: PadMode::Analog,
            sticks: AnalogSticks { left_x: xl, left_y: xh, right_x: zl, right_y: zh },
            id_low: 0x73,
            negcon: None,
        };
        assert_eq!(steer::waypoint(&cmd), Some((-1491, 840, 8 * (1 + 2), true, false)));
        assert_eq!(steer::waypoint(&PadState::NONE), None);
    }
}

/// The hit mark of a blade on a hard collider (`EffectSsHitMark`, `CollisionCheck_HitSolid`).
#[cfg(test)]
mod hit_mark_tests {
    use crate::hit_mark::{self, Kind};

    #[test]
    fn torch_metal_and_wood_contacts_are_distinct() {
        use crate::{sfx, sfx_ids, shield_particles, sword::Sword, sword_collision::HardHit};
        hit_mark::reset();
        for _ in 0..64 { shield_particles::tick(); }
        sfx::take_requests();
        let at = [-465, -740, 430];
        Sword::hard_effect(HardHit::Metal(at), false);
        assert_eq!(sfx::take_requests(), [0x1808]);
        assert!(shield_particles::live());
        let mut seen = vec![];
        while hit_mark::live() {
            hit_mark::each(|pos, kind, tex, prim, env| {
                assert_eq!((pos, kind, prim), (at, Kind::Metal, [255; 3]));
                seen.push((tex, env));
            });
            hit_mark::tick();
        }
        assert_eq!(seen.len(), 9);
        assert_eq!(seen[0], (0, [0, 255, 200]));
        assert_eq!(seen[8], (7, [150, 0, 255]));
        for _ in 0..64 { shield_particles::tick(); }
        Sword::hard_effect(HardHit::Metal(at), true);
        assert_eq!(sfx::take_requests(), [sfx_ids::NA_SE_IT_REFLECTION_WOOD]);
        assert!(!shield_particles::live());
        assert!(hit_mark::live());
        hit_mark::each(|_, kind, _, _, _| assert_eq!(kind, Kind::Dust));
        hit_mark::reset();
    }

    /// `EffectSs_UpdateAll` and `EffectSsHitMark_Update` written out from their source for the white mark: life 8 at the spawn, then
    /// each tick life - 1, `rTexIndex = 7 - life`, and from the second picture `env` stepped by `EffectSs_LerpInv` toward red.
    #[test]
    fn the_white_mark_runs_its_eight_pictures_and_its_fringe_turns_red() {
        hit_mark::reset();
        hit_mark::spawn([1, 2, 3], Kind::White);
        let mut seen = vec![];
        let mut fringe = vec![];
        loop {
            let mut any = false;
            hit_mark::each(|pos, kind, tex, prim, env| {
                assert_eq!((pos, kind, prim), ([1, 2, 3], Kind::White, [255, 255, 255]));
                seen.push(tex);
                fringe.push(env[1]);
                any = true;
            });
            if !any { break; }
            hit_mark::tick();
        }
        // Drawn on the spawn tick and eight more: pictures 0, 0, 1 .. 7.
        assert_eq!(seen, [0, 0, 1, 2, 3, 4, 5, 6, 7]);
        // green: 255 -> 0 by (0 - g) / (life + 1) a tick, truncated: life 6 .. 0.
        let mut g = 255i32;
        let mut want = vec![255, 255];
        for life in (0..=6).rev() { g += (0 - g) / (life + 1); want.push(g as u8); }
        assert_eq!(fringe, want);
        assert_eq!(*fringe.last().unwrap(), 0);
        assert!(!hit_mark::live());
    }

    /// `EffectSsStone1_Draw` picks `sDrawInfo[life]` after the update took the life to 7: white in cyan first, yellow fourth.
    #[test]
    fn a_burst_runs_its_four_pictures_and_goes() {
        hit_mark::reset();
        hit_mark::spawn([4, 5, 6], Kind::Burst);
        let mut seen = vec![];
        while hit_mark::live() {
            hit_mark::each(|pos, kind, tex, prim, env| {
                assert_eq!((pos, kind), ([4, 5, 6], Kind::Burst));
                seen.push((tex, prim, env));
            });
            hit_mark::tick();
        }
        assert_eq!(seen, [(0, [255; 3], [0, 255, 255]), (1, [255; 3], [0, 255, 0]), (2, [255; 3], [255, 255, 0]), (3, [255, 255, 150], [255, 150, 0])]);
        hit_mark::reset();
    }

    /// The Deku Stick's dust mark lives sixteen ticks, two of them a picture (`(15 - life) / 2`).
    #[test]
    fn the_dust_mark_lives_sixteen_ticks() {
        hit_mark::reset();
        hit_mark::spawn([0; 3], Kind::Dust);
        let mut ticks = 0;
        while hit_mark::live() { hit_mark::tick(); ticks += 1; }
        assert_eq!(ticks, 17);
        assert_eq!(hit_mark::probe() >> 24, 1);
    }
}

/// The death effects (`EffectSsDeadDb`, `EffectSsDust`, `EffectSsHahen`) as `EffectSs_UpdateAll` runs them.
#[cfg(test)]
mod death_fx_tests {
    use crate::death_fx as fx;

    #[test]
    fn overlapping_basement_webs_keep_each_burst_until_expiry() {
        // Stress all three room 3 placements, both simultaneous and
        // staggered. A switch can start a wall independently of the tip.
        for starts in [[0, 0, 0], [0, 1, 2]] {
            fx::reset();
            let _ = crate::sfx::take_requests();
            let mut peak = 0;
            for tick in 0..=41 {
                for (web, start) in starts.into_iter().enumerate() {
                    let age = tick - start;
                    if (0..27).contains(&age) && age % 3 == 0 {
                        match web {
                            0 => fx::burn_floor_web([-635 << 8, -820 << 8, 0], [-635 << 8, -820 << 8, 0]),
                            1 => fx::burn_wall_web([21, -850, -277], [21, -770, -277], -10923),
                            _ => fx::burn_wall_web([-82, -880, 517], [-82, -800, 517], -27489),
                        }
                    }
                }
                let mut counts = [[0; 15]; 3];
                for f in fx::flames() {
                    let web = if f.pos[0] < -350 << 8 { 0 } else if f.pos[2] < 0 { 1 } else { 2 };
                    counts[web][(14 - f.life) as usize] += 1;
                }
                for (web, row) in counts.into_iter().enumerate() {
                    for (age, count) in row.into_iter().enumerate() {
                        let birth = tick - starts[web] - age as i32;
                        assert_eq!(count, if (0..27).contains(&birth) && birth % 3 == 0 { 6 } else { 0 });
                    }
                }
                peak = peak.max(fx::probe() >> 24);
                fx::tick(0);
            }
            assert_eq!(peak, 90);
            assert_eq!(fx::probe() & 255, 162);
            assert!(!fx::live());
            assert_eq!(crate::sfx::take_requests(), vec![fx::SFX_EXTINCT; 54]);
        }
    }

    #[test]
    fn floor_web_fire_keeps_all_nine_bursts_and_enemy_flames() {
        fx::reset();
        let _ = crate::sfx::take_requests();
        for _ in 0..8 {
            fx::flame([0; 3], 100, 0, [255; 3], [255, 0, 0], 50, false, false);
        }
        let center = [-635 << 8, -820 << 8, 0];
        let home = [-593 << 8, -820 << 8, -56 << 8];
        for tick in 0..=39 {
            if tick < 27 && tick % 3 == 0 {
                fx::burn_floor_web(center, home);
            }
            let mut ages = [0; 15];
            for f in fx::flames().skip(8) {
                let age = (14 - f.life) as usize;
                ages[age] += 1;
                assert_eq!(f.pos[1], home[1]);
                assert_eq!(f.scale, 60 + age as i16 * 6);
                assert_eq!(f.tex, (age * 9 / 14) as u8);
                assert_eq!(f.prim[2], 150 - age as u8 * 10);
                // The 84-unit reversal threshold and 190-unit maximum
                // distance bound speed to 4.9..11.09 units per update.
                let dx = f.pos[0] - home[0];
                let dz = f.pos[2] - home[2];
                let squared = dx * dx + dz * dz;
                assert!(((1250 * age as i32).pow(2)..=(2840 * age as i32).pow(2)).contains(&squared));
            }
            for (age, count) in ages.into_iter().enumerate() {
                let birth = tick - age as i32;
                assert_eq!(count, if (0..27).contains(&birth) && birth % 3 == 0 { 6 } else { 0 });
            }
            assert_eq!(fx::probe() >> 24, fx::flames().count() as u32);
            fx::tick(0);
        }
        assert_eq!(fx::probe() & 255, 8 + 54);
        assert_eq!(fx::flames().count(), 8);
        assert_eq!(crate::sfx::take_requests(), vec![fx::SFX_EXTINCT; 18]);
        fx::reset();
        assert!(!fx::live());
    }

    #[test]
    fn broken_web_dust_samples_the_sagging_floor() {
        fx::reset();
        let at = [-156 * 256, -198 * 256 + 17, 412 * 256];
        fx::break_web(at);
        assert_eq!(fx::puffs().count(), 6);
        for (i, d) in fx::puffs().enumerate() {
            let a = (i as i16).wrapping_mul(0x2aaa);
            let offset = |angle| (crate::karebaba::native::sin(angle) * 60.0 * 256.0).round() as i32;
            assert_eq!(d.pos, [at[0] + offset(a), at[1] - 60 * 256, at[2] + offset(a.wrapping_add(0x4000))]);
            assert_eq!((d.prim, d.env, d.flags), ([250; 3], [180; 3], 0));
        }
        for tick in 1..=10 {
            fx::tick(0);
            assert_eq!(fx::puffs().count(), 6);
            for d in fx::puffs() {
                assert_eq!(d.pos[1], at[1] - 60 * 256);
                assert_eq!((d.life, d.scale, d.tex), (10 - tick, 1000 + i16::from(tick) * 10, tick.min(7) as u8));
            }
        }
        fx::tick(0);
        assert_eq!(fx::puffs().count(), 0);
    }

    #[test]
    fn broken_platform_shares_the_fragment_pool_without_drawing_as_leaves() {
        fx::reset();
        let at = [-1188 << 8, 287 << 8, 1190 << 8];
        fx::burst(at, 3 * 256, 12, 5, 15, 10);
        fx::break_lift(at);
        assert_eq!(fx::leaves().count(), 15);
        assert_eq!(fx::puffs().count(), 13);
        assert_eq!(core::mem::size_of::<fx::Leaf>(), 40);
        let pieces: Vec<_> = fx::lift_fragments().copied().collect();
        assert_eq!(pieces.len(), 9);
        for (i, f) in pieces.iter().enumerate() {
            let x = 1 - i as i32 / 3;
            let z = i as i32 % 3 - 1;
            assert_eq!(f.pos, [at[0] + x * 3072, at[1], at[2] + z * 3072]);
            assert!((5..10).contains(&f.scale));
        }
        for n in 1..=50 {
            fx::tick(280 << 8);
            assert_eq!(fx::lift_fragments().count(), 9);
            for (f, start) in fx::lift_fragments().zip(&pieces) {
                assert_eq!(f.life, 50 - n);
                let turn = (f.pitch.wrapping_sub(start.pitch), f.yaw.wrapping_sub(start.yaw));
                assert!(turn == (65 * n, 11 * n) || turn == (11 * n, 3 * n));
                if n == 1 {
                    let delta = |k: usize| f.pos[k] - start.pos[k];
                    assert_eq!(delta(0), (start.pos[0] - at[0]).signum() * 2458);
                    assert_eq!(delta(2), (start.pos[2] - at[2]).signum() * 2458);
                    assert!((6 * 256..=16 * 256).contains(&delta(1)));
                }
            }
        }
        fx::tick(280 << 8);
        assert_eq!(fx::lift_fragments().count(), 0);
        fx::reset();
    }

    /// The Skulltula's flame: life 9, pictures `(9 - life) * 9 / 9` (0 at the spawn, then 1 .. 9), both colours down 10 a tick.
    #[test]
    fn a_flame_shows_its_ten_pictures_and_fades() {
        fx::reset();
        fx::flame([0; 3], 100, 0, [255, 255, 255], [255, 0, 0], 9, true, false);
        let mut seen = vec![];
        while fx::live() {
            let f = fx::flames().next().unwrap();
            seen.push((f.tex, f.prim[0], f.env[0]));
            fx::tick(0);
        }
        assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(seen[9], (9, 165, 165));
        assert_eq!(fx::probe() & 0xFF, 1);
    }

    /// `func_800286CC`: ten ticks, the puff's picture its age (`rLifespan - life`), its size `scale + step` a tick.
    #[test]
    fn a_brown_puff_runs_its_eight_pictures_and_grows() {
        fx::reset();
        fx::brown([0; 3], 500, 50);
        let mut seen = vec![];
        while fx::live() {
            let d = fx::puffs().next().unwrap();
            seen.push((d.tex, d.scale));
            fx::tick(0);
        }
        assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6, 7, 7, 7, 7]);
        assert_eq!(seen[10].1, 1000);
    }

    /// `EffectSsHahen_SpawnBurst(pos, 3, 0, 12, 5, 15, ...)`: fifteen leaves of size 12..16 that rise, fall back and go at Link's
    /// floor once ten ticks have passed.
    #[test]
    fn a_burst_of_leaves_falls_to_the_floor_and_goes() {
        fx::reset();
        fx::burst([0, 10 * 256, 0], 3 * 256, 12, 5, 15, 10);
        assert_eq!(fx::leaves().count(), 15);
        assert!(fx::leaves().all(|l| (12..17).contains(&l.scale)));
        let mut ticks = 0;
        while fx::live() {
            fx::tick(0);
            ticks += 1;
            assert!(ticks < 200);
        }
        // vy <= 3 and -0.21 a tick: from 10 up it is back below 0 within 40 ticks.
        assert!(ticks > 10 && ticks < 45, "{ticks}");
        assert_eq!(fx::probe() >> 16 & 0xFF, 15);
    }
}

/// The wall rebound's sparks (`EffectShieldParticle`) and the pad rumble it requests (`Player_RequestRumble(this, 180, 20, 100, 0)`).
#[cfg(test)]
mod shield_spark_tests {
    use crate::{
        rumble::{self, Rumble},
        shield_particles::{self as sparks, Kind},
    };

    /// `z_eff_shield_particle.c`'s update for one element, written out in the test from its source: `(end_x, start_x, end_dx, start_dx)`.
    fn reference(speed: i32, ticks: u32) -> (i32, i32, i32, i32) {
        let (mut end_x, mut start_x, mut end_dx, mut start_dx) = (0, 0, speed, 0);
        for _ in 0..ticks {
            end_dx = (end_dx - 538).max(0);
            if start_dx > 0 {
                start_dx = (start_dx - 538).max(0);
            }
            end_x += end_dx;
            start_x += start_dx;
            if start_dx == 0 && 30 * 256 < end_x - start_x {
                start_dx = speed;
            }
        }
        (end_x, start_x, end_dx, start_dx)
    }

    #[test]
    fn elements_follow_the_update_formulas_and_the_effect_ends_after_the_duration() {
        sparks::clear();
        sparks::spawn([100, 50, -30], Kind::Metal);
        assert_eq!(sparks::count(), 1);
        let speeds: Vec<i32> = (0..16).map(|i| sparks::element(0, i).0).collect();
        // Half to all of `maxInitialSpeed` 35 (Q8), moving at its initial speed and not yet apart.
        assert!(speeds.iter().all(|s| (35 * 128..=35 * 256).contains(s)), "{speeds:?}");
        assert!(speeds.iter().any(|s| *s != speeds[0]));
        for i in 0..16 {
            assert_eq!(sparks::element(0, i), (speeds[i], 0, 0, speeds[i], 0));
        }
        let mut cut_off = false;
        for tick in 1..=8u32 {
            sparks::tick();
            assert_eq!(sparks::count(), 1, "alive through the duration (tick {tick})");
            for i in 0..16 {
                let (speed, end_x, start_x, end_dx, start_dx) = sparks::element(0, i);
                assert_eq!((end_x, start_x, end_dx, start_dx), reference(speeds[i], tick), "element {i} after {tick} ticks");
                assert_eq!(speed, speeds[i]);
                cut_off |= start_x > 0;
            }
            assert_eq!(sparks::newest_timer(), tick as u8);
        }
        // The tails do start moving for the fast streaks.
        assert!(cut_off);
        sparks::tick();
        assert_eq!(sparks::count(), 0, "gone after duration + 1 ticks");
        assert!(!sparks::live());
    }

    #[test]
    fn first_tick_moves_each_element_by_its_speed_less_the_deceleration() {
        sparks::clear();
        sparks::spawn([0, 0, 0], Kind::Wood);
        let speeds: Vec<i32> = (0..16).map(|i| sparks::element(0, i).0).collect();
        sparks::tick();
        for i in 0..16 {
            let (_, end_x, start_x, end_dx, _) = sparks::element(0, i);
            assert_eq!((end_x, end_dx, start_x), (speeds[i] - 538, speeds[i] - 538, 0));
        }
        // The streaks' ends, in units: head `end_x` out along a unit direction from the spawn point.
        let mut seen = 0;
        sparks::streaks(|tail, head, _| {
            let d = [head[0] - tail[0], head[1] - tail[1], head[2] - tail[2]];
            let len2 = d.iter().map(|v| v * v).sum::<i32>();
            let want = speeds[seen] - 538;
            let want = want / 256;
            assert!((len2 as f64).sqrt() >= want as f64 - 2.0 && (len2 as f64).sqrt() <= want as f64 + 2.0, "{d:?} vs {want}");
            seen += 1;
        });
        assert_eq!(seen, 16);
    }

    #[test]
    fn colour_runs_start_mid_end_over_the_duration() {
        let (prim, env) = sparks::color(0);
        assert_eq!((prim, env), ([0, 200, 255, 255], [255, 255, 255, 255]));
        let (prim, env) = sparks::color(4);
        assert_eq!((prim, env), ([255, 255, 128, 255], [255, 255, 0, 255]));
        let (prim, env) = sparks::color(8);
        assert_eq!((prim, env), ([255, 64, 0, 200], [255, 0, 0, 255]));
        let (prim, env) = sparks::color(2);
        assert_eq!((prim, env), ([127, 227, 192, 255], [255, 255, 128, 255]));
        let (prim, _) = sparks::color(6);
        assert_eq!(prim, [255, 160, 64, 228]);
    }

    #[test]
    fn three_effects_at_most_and_only_metal_carries_a_light() {
        sparks::clear();
        sparks::spawn([100, 10, 5], Kind::Metal);
        sparks::spawn([0; 3], Kind::Wood);
        sparks::spawn([0; 3], Kind::Metal);
        sparks::spawn([0; 3], Kind::Metal);
        assert_eq!(sparks::count(), 3);
        assert_eq!((sparks::light_radius(0), sparks::light_radius(1), sparks::light_radius(2)), (300, 0, 300));
        let lit = sparks::lights().collect::<Vec<_>>();
        assert_eq!(lit, vec![([100, 10, 5], 300, (0, 128, 255)), ([0; 3], 300, (0, 128, 255))]);
        let at = [-100, 10, 5];
        let sample = crate::room_point::sample(&lit[0], at);
        assert_eq!(sample.colour[0], 0);
        assert!(sample.colour[2] > sample.colour[1] && sample.colour[1] > 0);
        sparks::tick();
        assert_eq!((sparks::light_radius(0), sparks::light_radius(1)), (150, 0));
        assert_eq!(crate::room_point::sample(&sparks::lights().next().unwrap(), at).peak(), 0);
        for _ in 0..8 { sparks::tick(); }
        assert!(sparks::lights().next().is_none());
        sparks::clear();
    }

    #[test]
    fn wall_rebound_rumble_runs_full_then_falls_to_nothing() {
        rumble::reset();
        // The gameplay tick: `step` first, then the request of the tick that struck.
        let mut levels = Vec::new();
        rumble::step();
        rumble::request(Rumble { strength: 180, duration: 20, decrease: 100 });
        levels.push(rumble::strength());
        for _ in 0..24 {
            rumble::step();
            levels.push(rumble::strength());
        }
        // The struck tick and the 20 frames of its duration at 180, then 80, then 0.
        assert_eq!(&levels[..21], &[180; 21]);
        assert_eq!(&levels[21..], &[80, 0, 0, 0]);
        // A request that would never end is ignored.
        rumble::request(Rumble { strength: 90, duration: 5, decrease: 0 });
        assert_eq!(rumble::strength(), 0);
        rumble::request(Rumble { strength: 90, duration: 5, decrease: 50 });
        assert_eq!((rumble::strength(), rumble::duration()), (90, 5));
        rumble::reset();
        assert_eq!(rumble::strength(), 0);
    }
}

/// The Forest's per-tick room call (game/src/scene_actors/forest.rs `enter_room` with `finish`) snaps grass to the floor only
/// when the room changes. That is exact because one snap (`ActorSystem::snap_grass_floor`: `Col::grass_floor` from 30 units
/// above the placement) already leaves every En_Kusa of every cooked room on its fixpoint: a second snap, which the old
/// per-tick call made, moves none and kills none.
#[cfg(test)]
mod grass_snap {
    fn words(raw: &[u8]) -> Vec<u32> {
        raw.chunks(4).map(|b| { let mut w = [0u8; 4]; w[..b.len()].copy_from_slice(b); u32::from_le_bytes(w) }).collect()
    }
    #[test]
    fn one_grass_snap_is_a_fixpoint_in_every_cooked_room() {
        let dir = format!("{}/scenes", std::env::var("OOT_MIDO_DATA").unwrap());
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        let (mut rooms, mut grass) = (0, 0);
        for name in names.iter().filter(|n| n.ends_with(".oact")) {
            let raw = std::fs::read(format!("{dir}/{name}")).unwrap();
            let w = words(&raw);
            let bytes = unsafe { core::slice::from_raw_parts(w.as_ptr().cast::<u8>(), raw.len()) };
            let Some(oact) = crate::actors::Oact::new(bytes) else { continue };
            let kusa: Vec<_> = oact.entries().iter().filter(|e| e.id == 0x0125).collect();
            if kusa.is_empty() { continue; }
            // The scene's collision: the longest `<prefix>_scene.col` the room file's name starts with.
            let stem = name.trim_end_matches(".oact");
            let col_raw = (1..=stem.len()).rev().find_map(|k| std::fs::read(format!("{dir}/{}_scene.col", &stem[..k])).ok())
                .unwrap_or_else(|| panic!("{name}: grass without a scene collision file"));
            let cw = words(&col_raw);
            let col_bytes = unsafe { core::slice::from_raw_parts(cw.as_ptr().cast::<u8>(), col_raw.len()) };
            let col = crate::collision::Col::new(col_bytes).unwrap();
            for e in kusa {
                let p = e.pos();
                let Some(once) = col.grass_floor([p[0], p[1] + 30, p[2]]).filter(|y| i16::try_from(*y).is_ok()) else { continue };
                let twice = col.grass_floor([p[0], once + 30, p[2]]);
                assert_eq!(twice, Some(once), "{name}: En_Kusa at {p:?} moves again on a second snap");
                grass += 1;
            }
            rooms += 1;
        }
        assert!(rooms >= 3 && grass >= 20, "Kokiri Forest's rooms hold grass ({rooms} rooms, {grass} snapped)");
    }
}

#[cfg(test)]
#[path = "../../../tests/item-get-host.rs"]
mod item_get_host;
#[test]
fn first_stick_get_keeps_putaway_progress_under_a_drawn_guard() {
    use crate::{player::{Input,Player}, shield::Equipment, shield_guard::Guard,
        skeleton::Skm, save::{SaveContext,item_get::{ItemGet,Presentation}}, sword::{Bank,Phase,Sword}};
    let guard_bank=crate::shield_guard::test_bank();
    let sword_bytes=std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
    let bank=Bank::parse(&sword_bytes).unwrap();
    for guarded in [false,true] {
        let mut save=SaveContext::new_game();
        let mut flow=ItemGet::new();
        let mut player=Player::new([0;3],0);
        player.on_ground=true;
        let mut guard=Guard::new(player.pos);
        let equip=Equipment{deku:true,kokiri_on_b:true};
        let mut sword=Sword::new();
        assert!(sword.press(&bank,true,true,true,false));
        for _ in 0..40 {sword.advance(&bank);}
        assert!(sword.in_hand && sword.phase==Phase::Held);
        let hurt=crate::player_hit::Hurt::new();
        for frame in 0..3 {
            guard.tick(&mut player,&Input::default(),0,equip,Some(&guard_bank),guarded,true,false,false,sword.in_hand,false);
            assert_eq!(guard.can_accept_drop(&hurt),!guarded || frame>0);
        }
        assert_eq!(guard.shielding(),guarded);
        let contract=flow.accept(0xC700_0000,7,&save).unwrap();
        assert_eq!(contract.presentation,Presentation::Textbox);
        sword.begin_drop_putaway(&bank,&mut guard);
        // main.rs: phase 10 skips player update. Only a free Sword owner can advance.
        let mut waited=0;
        while waited<60 && !sword.ready_for_item_get() {
            if !guard.owns_player(){sword.advance(&bank);}
            if !sword.ready_for_item_get(){sword.begin_putaway(&bank);}
            waited+=1;
        }
        assert_eq!(waited,7,"guarded={guarded}");
        assert!(sword.ready_for_item_get(),"waiting for the sword stalled");
        assert!(!guard.owns_player());
        flow.award(&mut save,None).unwrap();
        assert!(flow.award(&mut save,None).is_err());
        flow.finish().unwrap();
        assert_eq!(save.inventory.ammo[0],1);
    }
}

#[cfg(all(test,feature="moving-guard"))]
mod moving;

#[cfg(test)]
mod egg_pose_check;

#[cfg(test)]
mod actor_integration;

#[test]
fn field_kit_has_no_push_surfaces_or_baba_spawns() {
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let scene = std::fs::read(root.join("scenes/spot00_play_scene.col")).unwrap();
    let col = collision::Col::new(&scene).unwrap();
    assert_eq!(col.polys().len(), 1579);
    assert!((0..col.polys().len()).all(|i| col.surface(i as u16).wall_type() != 7));
    let placements = std::fs::read(root.join("scenes/spot00_play_room_0.oact")).unwrap();
    let actors = actors::Oact::new(&placements).unwrap();
    let mut owls = 0;
    for e in actors.entries() {
        // Reviewed Field roster. Fail if a new dynamic-wall or enemy owner enters this bank.
        assert!(matches!(e.id, 0x1D | 0x39 | 0x3B | 0x4A | 0x77 | 0x9B | 0xA7 |
            0x112 | 0x127 | 0x14D | 0x14E | 0x151 | 0x183), "new Field actor {:04X}", e.id);
        if e.id == 0x39 { assert_eq!(e.params & 0xff, 10); } // En_A_Obj arrow signs
        if e.id == 0x14d && (e.params >> 6) & 63 == 1 {
            owls += 1;
            assert_eq!((e.pos_x, e.pos_y, e.pos_z, e.rot_y, e.params & 63), (4284, 182, 7877, 0, 12));
        }
    }
    assert_eq!(owls, 1);
}

#[test]
fn field_owl_range_repeat_departure_and_reentry() {
    use field::{Owl, Stage, OWL_POS};
    let [x, y, z] = OWL_POS;
    let p = [x + 123, -160, z + 331];
    let mut spent = Owl::new();
    assert!(spent.offer([x + 360, y, z]).is_none());
    assert!(spent.offer([x + 300, y, z + 200]).is_none());
    assert!(spent.offer([x, y + 1000, z]).is_none());
    assert_eq!(spent.offer([x, y - 999, z + 359]), Some(359));
    spent.step(p, true, 20);
    assert_eq!(spent.stage, Stage::Gone);
    assert!(spent.offer(p).is_none());

    for right in [false, true] {
        let mut owl = Owl::new();
        let mut cam = followcam::FollowCam::new(p, 0);
        let original = (cam.eye, cam.at, cam.fov);
        assert_eq!(owl.offer(p), Some(353));
        owl.step(p, false, 20);
        let initial = owl.yaw;
        owl.greet(right);
        assert!(owl.offer(p).is_none());
        for _ in 0..200 {
            assert!(!owl.step(p, false, 20));
            owl.camera(&mut cam, p, 0);
            assert!(cam.owl && cam.onepoint_halts() && !cam.item_buttons_active());
        }
        // 8700 holds at action 16 through as many repeats as the player wants.
        let closeup = (cam.eye, cam.at, cam.fov);
        assert!((cam.fov - (50 << 12)).abs() < 4096);
        assert!(cam.eye[1] > y << 8);
        for _ in 0..200 {
            owl.step(p, false, 20);
            owl.camera(&mut cam, p, 0);
            assert_eq!((cam.eye, cam.at, cam.fov), closeup);
        }
        owl.leave();
        let mut wings = Vec::new();
        for tick in 1..=550 {
            if owl.step(p, true, [15,60,15,2][owl.clip()]) {
                wings.push((owl.stage, owl.frame));
            }
            owl.camera(&mut cam, p, 0);
            if tick == 15 { assert_eq!(owl.stage, Stage::Takeoff); }
            if tick == 75 { assert_eq!(owl.stage, Stage::Flap); }
            if tick == 180 { assert_eq!(owl.stage, Stage::Glide); }
            assert_eq!(cam.owl, tick <= 210);
            if tick > 210 { assert_eq!((cam.eye, cam.at, cam.fov), original); }
            if owl.stage == Stage::Gone { break; }
        }
        assert_eq!(owl.stage, Stage::Gone);
        assert_eq!(owl.yaw.wrapping_sub(initial), if right { 0x6000 } else { -0x6000 });
        assert_eq!(wings[..5], [2, 9, 23, 40, 58].map(|f| (Stage::Takeoff, f)));
        assert!(wings.len() >= 12 && wings[5..].iter().all(|x| *x == (Stage::Flap, 4)));
    }
}

#[cfg(test)]
mod cursor_feedback {
    #[test]
    fn shelf_turns_and_moves_sound_once_but_edges_and_rests_are_silent() {
        use crate::shop_purchase::{Shelf, ShelfInput, ShelfState};
        let save = crate::save::SaveContext::new_game();
        for left in [false, true] {
            let mut shelf = Shelf::open(left, 0);
            let x = if left { -55 } else { 55 };
            let _ = crate::sfx::take_requests();
            for _ in 0..16 {
                shelf.update(true, false, false, None, &ShelfInput::new(), &save);
            }
            assert_eq!(shelf.state, ShelfState::Browse);
            assert!(crate::sfx::take_requests().is_empty());
            for (stick, moved) in [(x, true), (x, false), (0, false), (-x, true), (-x, true)] {
                let mut input = ShelfInput::new();
                input.update(stick, 0);
                shelf.update(true, false, false, None, &input, &save);
                let expected: &[u16] = if moved { &[0x4809] } else { &[] };
                assert_eq!(crate::sfx::take_requests(), expected);
            }
            assert_eq!(shelf.state, ShelfState::LookFront);
        }
    }

    #[test]
    fn game_over_cues_only_a_change_of_choice() {
        use crate::game_over::{GameOver, Input, Phase};
        for phase in [Phase::SavePrompt, Phase::ContinuePrompt] {
            let mut over = GameOver::new();
            over.phase = phase;
            let _ = crate::sfx::take_requests();
            for x in [-30, 29, 30, 30, 30, -29, -30, -30] {
                over.tick(true, Input { x, ..Input::default() });
            }
            assert_eq!(crate::sfx::take_requests(), [0x4809, 0x4809]);
            assert_eq!(over.choice, 0);
        }
    }
}

#[cfg(test)]
mod shared_fixed_helpers {
    use crate::{fixed, skeleton};

    #[test]
    fn every_binang_uses_the_same_q12_interpolation_as_the_skeleton() {
        for a in i16::MIN..=i16::MAX {
            assert_eq!(fixed::sin(a), i32::from(skeleton::sin16(a)));
            assert_eq!(fixed::cos(a), i32::from(skeleton::cos16(a)));
        }
    }

    #[test]
    fn shared_root_matches_sdk_at_every_signed_square_boundary() {
        for i in 0..=46340 {
            let square = i * i;
            for v in [square - 1, square, square + 1] {
                assert_eq!(fixed::isqrt(v), psx_math::int32::isqrt_i32(v));
            }
        }
        for v in [i32::MIN, -65536, i32::MAX] {
            assert_eq!(fixed::isqrt(v), psx_math::int32::isqrt_i32(v));
        }
    }
}

#[cfg(test)]
#[path = "../../../game/src/story/fire.rs"]
mod vision_fire;

#[test]
fn vision_fire_matches_each_draw_through_the_last_actor_cue() {
    use crate::{collectible::Random, vision_fire::Fire};
    let mut fires = [Fire::default(); 20];
    let (mut random, mut reference) = (Random(0), Random(0));
    let mut factors = [0f32; 20];
    let mut z = [0; 20];
    let mut scales = [0; 20];
    for frame in 0..963 {
        for (i, fire) in fires.iter_mut().enumerate() {
            fire.tick(i, &mut random);
            if frame == 0 || factors[i] >= 1.0 {
                let roll = reference.zero_one() as f32 / 8388608.0;
                scales[i] = ((12.0 + roll * 5.0) * 0.001 * 4096.0).round() as u8;
                factors[i] = if frame == 0 { (i / 2) as f32 * 0.1 } else { 0.0 };
            } else {
                factors[i] = (factors[i] + 0.01).min(1.0);
                z[i] = (400.0 - 800.0 * factors[i]).round() as i32;
            }
            let at = if frame == 0 { [0; 3] }
                else { [if i % 2 == 0 { 100 } else { -100 }, -420, z[i]] };
            assert_eq!((fire.position(i), fire.scale), (at, scales[i]), "frame {frame}, fire {i}");
        }
    }
}

/// Walking into the 60 unit shelf past the pushed block (Deku Tree basement) climbs it. The wall contact has to last the six ticks of
/// `ledgeClimbDelayTimer`: a face towards -X used to push Link one unit out of reach every other tick, so he never climbed.
#[test]
fn walking_into_the_basement_shelf_climbs_it() {
    use crate::player::{Input, LedgeTick, Player};
    let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
    let scene = std::fs::read(root.join("scenes/ydan_scene.col")).unwrap();
    let col = collision::Col::new(&scene).unwrap();
    let body = std::fs::read(root.join("link.skm")).unwrap();
    let skm = skeleton::Skm::new(&body).unwrap();
    let data = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
    let bank = skeleton::Skm::new(&data).unwrap();
    let tick = LedgeTick { bank: Some(&bank), bank_free: true, in_hand: false, leased: true };
    for manual in [false, true] {
        for stick_y in [33, 70] {
            for z in -297..=-283 {
                let mut link = Player::new([-240, -905, z], 0x4000);
                link.on_ground = true;
                link.manual = manual;
                let climbs = (0..30).any(|_| {
                    link.update_with_ledge(&Input { stick_y, ..Input::default() }, 0x4000, Some(&col), &skm, Some(tick));
                    link.is_ledge_action()
                });
                assert!(climbs, "manual {manual} stick {stick_y} z {z}: {:?}", link.pos_units());
                assert_eq!(link.pos_units()[0], -229, "14 units off the face at -215");
            }
        }
    }
}

/// Walking into a vertical wall of any angle, Link stays in contact on every tick and rests at the radius: the original's float push leaves
/// him exactly there, a push rounded to whole units lost the contact on most oblique walls.
#[test]
fn every_wall_angle_keeps_its_contact() {
    let mut held = [0; 4];
    for name in std::env::var("OOT_COL_SCENES").unwrap().split(',') {
        let scene = std::fs::read(name).unwrap();
        let col = collision::Col::new(&scene).unwrap();
        for (i, poly) in col.polys().iter().enumerate() {
            if poly.ny != 0 { continue; }
            let [a, b, c] = [poly.v0, poly.v1, poly.v2].map(|v| col.vertices()[(v & 0x1fff) as usize]);
            // A narrower wall is out of reach past its edge at the radius, in the original as here.
            let wide = |a: i16, b: i16, c: i16| (a.max(b).max(c) as i32 - a.min(b).min(c) as i32).pow(2);
            if wide(a.x, b.x, c.x) + wide(a.z, b.z, c.z) < 60 * 60 { continue; }
            let (nx, nz) = (poly.nx as f64 / 32767.0, poly.nz as f64 / 32767.0);
            let centre = |a: i16, b: i16, c: i16| (a as f64 + b as f64 + c as f64) / 3.0;
            let (x, y, z) = (centre(a.x, b.x, c.x), centre(a.y, b.y, c.y), centre(a.z, b.z, c.z));
            let at = |d: f64| [x + nx * d, y - 26.0, z + nz * d].map(|v| (v * 256.0) as i32);
            // Only this wall's plane in reach: the push from 11 units in lands at the radius of 14 in front of it.
            let mut pos = at(11.0);
            match col.sph_vs_wall_q8(pos, pos.map(|v| v >> 8), 14, 26) {
                Some((next, _)) if next.iter().zip(at(14.0)).all(|(a, b)| (a - b).abs() <= 3) => pos = next,
                _ => continue,
            }
            let rest = pos;
            // A tenth of a unit into the wall per tick (the speed cap against it), and standing still.
            for step in [26.0, 26.0, 0.0, 0.0, 26.0, 0.0] {
                let prev = pos.map(|v| v >> 8);
                pos[0] -= (nx * step) as i32;
                pos[2] -= (nz * step) as i32;
                let (next, _) = col.sph_vs_wall_q8(pos, prev, 14, 26).unwrap_or_else(|| panic!("{name} wall {i} lost at {pos:?}"));
                pos = next;
                assert!(pos.iter().zip(rest).all(|(a, b)| (a - b).abs() <= 3), "{name} wall {i}: {rest:?} to {pos:?}");
            }
            held[(nx.abs().min(nz.abs()).atan2(nx.abs().max(nz.abs())).to_degrees() / 15.0).ceil().min(3.0) as usize] += 1;
        }
    }
    assert!(held.iter().all(|walls| *walls > 5), "walls per angle: {held:?}");
}
