//! The villagers' look, eyes and fade (game/src/npc_track.rs, game/src/villager.rs).
use crate::actors::Oact;
use crate::npc_track::{self, smooth_step, Blink, Tracking};
use crate::skeleton::{self, Pose, Skm};
use crate::villager::{self, Mode};
use crate::fixed;
use psx_gte::math::{Mat3I16, Vec3I16};

fn data() -> &'static str {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../data")
}

/// The cooked file at `path` in 4-aligned storage (the readers reinterpret it in place).
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap_or_else(|_| panic!("{path}"));
    let mut words = vec![0u32; raw.len().div_ceil(4)];
    unsafe { core::ptr::copy_nonoverlapping(raw.as_ptr(), words.as_mut_ptr().cast::<u8>(), raw.len()) };
    words
}
fn bytes(words: &[u32]) -> &[u8] {
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
}

/// Mido's look as it stood before the shared code (mido.rs tracking_tick and limb_overrides), the reference the
/// shared `Tracking` must equal step for step.
struct Before { yaw: i16, head: [i16; 2], torso: [i16; 2] }
impl Before {
    fn tick(&mut self, pos: [i32; 3], player: [i32; 3], walking: bool, full_body: bool) {
        let dx = (player[0] - pos[0]) / 256;
        let dz = (player[2] - pos[2]) / 256;
        let target_yaw = fixed::yaw_of(dx, dz);
        let body_difference = target_yaw.wrapping_sub(self.yaw) as i32;
        let tracks = !walking && (full_body || (fixed::hypot(dx, dz) < 170 && body_difference.abs() <= 0x3FFC));
        let head_limit = if tracks { 0x31C4 } else { 0 };
        let torso_limit = if tracks { 0x0E38 } else { 0 };
        smooth_step(&mut self.head[1], body_difference.clamp(-head_limit, head_limit) as i16, 6, 2000);
        let absolute = if body_difference.abs() >= 0x8000 { 0 } else { body_difference.abs() };
        self.head[1] = (self.head[1] as i32).clamp(-absolute, absolute) as i16;
        let remaining = body_difference - self.head[1] as i32;
        smooth_step(&mut self.torso[1], remaining.clamp(-torso_limit, torso_limit) as i16, 6, 2000);
        let absolute = if remaining.abs() >= 0x8000 { 0 } else { remaining.abs() };
        self.torso[1] = (self.torso[1] as i32).clamp(-absolute, absolute) as i16;
        if full_body {
            smooth_step(&mut self.yaw, target_yaw, 6, 2000);
        }
        let pitch = fixed::atan2s(fixed::hypot(dx, dz), (pos[1] - player[1]) / 256) as i32;
        let target = if tracks { pitch.clamp(-0x1C70, 0x0E38) } else { 0 };
        smooth_step(&mut self.head[0], target as i16, 6, 2000);
        let target = if tracks { (pitch - self.head[0] as i32).clamp(-0x0E38, 0x071C) } else { 0 };
        smooth_step(&mut self.torso[0], target as i16, 6, 2000);
    }
}

struct Lcg(u32);
impl Lcg {
    fn next(&mut self, range: i32) -> i32 {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((self.0 >> 8) as i32).rem_euclid(2 * range + 1) - range
    }
}

#[test]
fn mido_look_is_unchanged_by_the_shared_tracking() {
    let mut random = Lcg(7);
    for run in 0..200 {
        let pos = [random.next(800) * 256, random.next(60) * 256, random.next(800) * 256];
        let yaw = random.next(32767) as i16;
        let (walking, full_body) = (run % 7 == 0, run % 3 == 0);
        let mut before = Before { yaw, head: [0; 2], torso: [0; 2] };
        let (mut after_yaw, mut after) = (yaw, Tracking::ZERO);
        let mut player = [pos[0] + random.next(400) * 256, pos[1] + random.next(40) * 256, pos[2] + random.next(400) * 256];
        for _ in 0..120 {
            for axis in [0, 2] { player[axis] += random.next(12) * 256; }
            before.tick(pos, player, walking, full_body);
            let dx = (player[0] - pos[0]) / 256;
            let dz = (player[2] - pos[2]) / 256;
            let target_yaw = fixed::yaw_of(dx, dz);
            let difference = target_yaw.wrapping_sub(after_yaw) as i32;
            let tracks = !walking && (full_body || (fixed::hypot(dx, dz) < 170 && difference.abs() <= 0x3FFC));
            let pitch = fixed::atan2s(fixed::hypot(dx, dz), (pos[1] - player[1]) / 256) as i32;
            after.track(&mut after_yaw, target_yaw, pitch, &npc_track::PRESET_2, tracks, full_body);
            assert_eq!((before.yaw, before.head, before.torso), (after_yaw, after.head, after.torso), "run {run}");
        }
        // The head override as limb_overrides built it.
        let head = skeleton::euler_zyx((before.head[1], 0, 0)).mul(&skeleton::euler_zyx((0, 0, before.head[0])));
        let pivot = head.transform(Vec3I16::new(1200, 0, 0));
        let shared = after.head_override(15, npc_track::turn_forest);
        assert_eq!((shared.limb, shared.rotation.m, shared.translation),
            (15, head.m, [(1200 - pivot[0]) as i16, -pivot[1] as i16, -pivot[2] as i16]));
    }
}

#[test]
fn blink_runs_open_half_closed_then_waits_thirty_to_sixty_ticks() {
    let (mut blink, mut random) = (Blink::OPEN, 1u32);
    let mut eyes = Vec::new();
    for _ in 0..400 { blink.tick(&mut random); eyes.push(blink.eye); }
    assert_eq!(&eyes[..3], &[1, 2, 0]);
    let closes: Vec<usize> = eyes.iter().enumerate().filter(|(_, eye)| **eye == 2).map(|(tick, _)| tick).collect();
    assert!(closes.len() >= 6);
    for gap in closes.windows(2) { assert!((32..=62).contains(&(gap[1] - gap[0])), "{gap:?}"); }
}

#[test]
fn fade_follows_the_smooth_step_and_the_thresholds() {
    let mut alpha = 0u8;
    let mut ins = Vec::new();
    while alpha != 255 { alpha = villager::fade(alpha, true); ins.push(alpha); }
    // +40 a tick while 30% of the gap is over 40, then 30% of the gap, then single steps.
    assert_eq!(&ins[..6], &[40, 80, 120, 160, 188, 208]);
    assert!(ins.len() < 20);
    let drawn = ins.iter().position(|a| *a >= villager::DRAW_ALPHA).unwrap() + 1;
    assert_eq!(drawn, 4, "drawn from the fourth tick of the fade in");
    let mut outs = Vec::new();
    while alpha != 0 { alpha = villager::fade(alpha, false); outs.push(alpha); }
    assert_eq!(&outs[..4], &[215, 175, 135, 95]);
    assert!(outs.len() < 40);
    assert_eq!(villager::fade(0, false), 0);
    assert_eq!(villager::fade(255, true), 255);
}

#[test]
fn tracking_modes_follow_enko_child_start() {
    use villager::child_start;
    for ty in [0u8, 4] {
        assert_eq!(child_start(ty, true, 10, false).0, Mode::None);
        assert_eq!(child_start(ty, false, 10, true).0, Mode::HeadAndTorso);
    }
    assert_eq!(child_start(2, true, 10, false).0, Mode::None);
    assert_eq!(child_start(2, true, 10, true).0, Mode::HeadAndTorso);
    assert_eq!(child_start(2, false, 10, true).0, Mode::None);
    assert_eq!(child_start(6, false, 900, false).0, Mode::FullBody);
    for ty in [1u8, 3, 10, villager::TYPE_FADO] {
        assert_eq!(child_start(ty, true, 50, false).0, Mode::HeadAndTorso);
        assert_eq!(child_start(ty, true, 51, false).0, Mode::None);
        assert_eq!(child_start(ty, false, 20, true).0, Mode::FullBody);
    }
    for ty in [5u8, 7, 8, 9, 11] {
        assert_eq!(child_start(ty, true, 900, false).0, Mode::HeadAndTorso);
        assert_eq!(child_start(ty, false, 10, false).0, Mode::None);
    }
    assert_eq!(child_start(4, true, 0, true).1.head_yaw, 0); // sNpcTrackingPresets[5]
}

/// EnKo_ChildStone (Link has the Kokiri Emerald): types 0 and 1 turn their whole body always (func_80A98124), type 3 looks inside the
/// talk angle at any distance (func_80A97EB0), the rest keep EnKo_ChildStart's rule; type 0 no longer changes clip while talking and
/// updates its fidget tables; type 3 looks from 10 above its origin (func_80A97BC0's stone column).
#[test]
fn tracking_modes_follow_enko_child_stone() {
    use villager::{child_start, child_stone, fidgets, full_body_always, talk_clips, y_offset};
    for ty in [0u8, 1] {
        assert_eq!(child_stone(ty, false, 900, false).0, Mode::FullBody);
        assert!(full_body_always(ty, true) && !full_body_always(ty, false));
    }
    assert_eq!(child_stone(3, true, 900, false).0, Mode::HeadAndTorso);
    assert_eq!(child_stone(3, false, 20, true).0, Mode::None);
    for ty in [2u8, 4, 5, 6, 7, 8, 9, 10, 11, villager::TYPE_FADO] {
        for (a, xz, t) in [(true, 10, false), (false, 10, true), (true, 900, false), (true, 51, false)] {
            assert_eq!(child_stone(ty, a, xz, t).0, child_start(ty, a, xz, t).0, "type {ty}");
        }
    }
    assert!(full_body_always(6, false) && full_body_always(6, true) && !full_body_always(3, true));
    assert_eq!(talk_clips(0, true), None);
    assert!(talk_clips(2, true).is_some() && talk_clips(4, true).is_some());
    assert!(fidgets(0, false, true));
    assert_eq!((y_offset(3, false), y_offset(3, true), y_offset(7, true), y_offset(8, true)), (-10, 10, 10, -10));
}

#[test]
fn a_villager_turns_its_head_to_link_and_back() {
    // Type 10 (func_80A97E18) at the origin facing +Z, Link 40 units off to the front left, then gone.
    let (mut yaw, mut look) = (0i16, Tracking::ZERO);
    for _ in 0..80 { villager::track(10, false, [0, 0, 0], &mut yaw, &mut look, [28, 0, 28], 40, false); }
    assert_eq!(yaw, 0, "head and torso only");
    assert!(look.head[1] > 0x1800 && look.head[1] as i32 <= 0x31C4, "{look:?}");
    assert_eq!(look.head[1] as i32 + look.torso[1] as i32, fixed::yaw_of(28, 28) as i32, "head and torso share the turn");
    for _ in 0..80 { villager::track(10, false, [0, 0, 0], &mut yaw, &mut look, [280, 0, 280], 396, false); }
    assert!(look.is_zero(), "{look:?}");
    // Type 6 turns its whole body.
    let mut yaw = 0i16;
    for _ in 0..80 { villager::track(6, false, [0, 0, 0], &mut yaw, &mut Tracking::ZERO, [-500, 0, 0], 500, false); }
    assert!((yaw as i32 + 0x4000).abs() < 64, "{yaw:#x}");
}

#[test]
fn in_a_cutscene_a_villager_watches_the_camera_with_head_and_torso() {
    // func_80A9877C: the eye 500 units to the villager's right and 60 above its look height; the body keeps its yaw.
    let mut look = Tracking::ZERO;
    for _ in 0..60 { villager::cutscene_look(&mut look, [0, 0, 0], 0, [500, 100, 0]); }
    assert_eq!((look.head[1], look.torso[1]), (0x31C4, 0x0E38), "preset 2 limits share the quarter turn: {look:?}");
    let pitch = fixed::atan2s(500, -60) as i32;
    assert!(pitch < 0 && look.head[0] as i32 == pitch.max(-0x1C70), "{look:?}");
    assert_eq!(npc_track::overrides_forest(&Tracking::ZERO, false).map(|o| (o.rotation.m, o.translation)),
        [(Mat3I16::IDENTITY.m, [0; 3]); 2], "Mido at rest");
}

#[test]
fn near_table_claims_and_drops() {
    let mut table = [villager::FREE; villager::NEAR];
    assert!(villager::near_entry(&mut table, 3, false).is_none());
    villager::near_entry(&mut table, 3, true).unwrap().track.head = [1, 2];
    assert_eq!(villager::near_entry(&mut table, 3, false).unwrap().track.head, [1, 2]);
    villager::near_entry(&mut table, 9, true).unwrap();
    villager::near_entry(&mut table, 11, true).unwrap().track.head = [7, 8];
    assert_eq!(villager::near_entry(&mut table, 3, false).unwrap().track.head, [1, 2]);
    assert_eq!(villager::near_entry(&mut table, 11, false).unwrap().track.head, [7, 8]);
    assert!(villager::near_entry(&mut table, 12, true).is_none(), "full");
}

/// A villager at rest (no look) poses exactly as `Pose::compute_q12` did, so its frames do not change.
#[test]
fn saria_focus_uses_rotated_head_offset_in_the_forest() {
    use crate::nf;
    let words = aligned(&format!("{}/scenes/spot04_room_0.oact", data()));
    let room = Oact::new(bytes(&words)).unwrap();
    let saria = room.entries().iter().find(|a| a.id == 0x146).unwrap();
    let pos = saria.pos();
    let model = aligned(&format!("{}/actors/saria.skm", data()));
    let skm = Skm::new(bytes(&model)).unwrap();
    let yaw = skeleton::rot_y16(saria.rot_y);
    let mut poses = 0;
    for (anim, clip) in skm.anims().iter().enumerate() {
        for frame in [0, (clip.frame_count as u32 - 1) << 12] {
            let mut joints = [0i16; 3 + skeleton::MAX_LIMBS * 3];
            let n = villager::sample(&skm, anim, frame, &mut joints);
            for look in [Tracking::ZERO, Tracking { head: [0x0800, 0x1a00], torso: [-0x0400, 0x0700] }] {
                let mut pose = Pose::new();
                assert!(pose.compute_joint_table_overrides(&skm, &joints[..n], &yaw, &villager::saria_overrides(&look)));
                let got = villager::npc_focus_q8(pos, crate::ko_text::SARIA_ANIM | anim as u8, &pose);
                // EnSa_PostLimbDraw limb 16, model units at scale 0.01.
                for i in 0..3 {
                    let local = f64::from(pose.pos[15][i]) + f64::from(pose.rot[15].m[i][0]) * 400.0 / 4096.0;
                    let expected = (f64::from(pos[i]) + local * 0.01) * 256.0;
                    assert!((f64::from(got[i]) - expected).abs() <= 0.501, "clip {anim} frame {frame} axis {i}: {got:?} want {expected}");
                }
                if poses < 2 {
                    let old = core::array::from_fn(|i| nf::W::centi(pos[i], pose.pos[15][i]).0);
                    let eye = [pos[0], pos[1] + 50, pos[2] + 120].map(|v| v << 4);
                    let (rotation, translation) = crate::titlecam::look_at(eye, old.map(|v| v >> 4));
                    let pixel = |p| nf::project_screen(nf::view_of(nf::w3(p), rotation.m, translation), 180);
                    eprintln!("{old:?} -> {got:?}, test projection {:?} -> {:?}", pixel(old), pixel(got));
                    assert_ne!(pixel(old), pixel(got));
                }
                poses += 1;
            }
        }
    }
    assert!(poses > 0);
    eprintln!("{poses} Saria poses checked");
}

#[test]
fn saria_focus_keeps_ordinary_kokiri_at_the_head_origin() {
    for name in ["kokiri_boy", "kokiri_girl"] {
        let model = aligned(&format!("{}/actors/{name}.skm", data()));
        let skm = Skm::new(bytes(&model)).unwrap();
        for anim in 0..skm.anims().len() {
            let mut pose = Pose::new();
            assert!(pose.compute_q12(&skm, anim, 0, &skeleton::rot_y16(-7282)));
            let pos = [853, 100, -311];
            let old = core::array::from_fn(|i| crate::nf::W::centi(pos[i], pose.pos[14][i]).0);
            assert_eq!(villager::npc_focus_q8(pos, anim as u8, &pose), old);
        }
    }
}

#[test]
fn a_villager_at_rest_poses_as_before() {
    for name in ["kokiri_boy", "kokiri_girl"] {
        let words = aligned(&format!("{}/actors/{name}.skm", data()));
        let skm = Skm::new(bytes(&words)).unwrap();
        let rest = villager::limb_overrides(&Tracking::ZERO);
        for (index, over) in rest.iter().enumerate() {
            assert_eq!((over.rotation.m, over.translation), (Mat3I16::IDENTITY.m, [0; 3]), "override {index}");
        }
        for anim in 0..skm.anims().len() {
            let frames = skm.anims()[anim].frame_count as u32;
            for step in 0..frames * 2 {
                let frame_q12 = step * 2048;
                for yaw in [0i16, 0x3456, -0x7000] {
                    let (mut before, mut after) = (Pose::new(), Pose::new());
                    assert!(before.compute_q12(&skm, anim, frame_q12, &skeleton::rot_y16(yaw)));
                    let mut joints = [0i16; 3 + skeleton::MAX_LIMBS * 3];
                    let count = villager::sample(&skm, anim, frame_q12, &mut joints);
                    assert!(after.compute_joint_table_overrides(&skm, &joints[..count], &skeleton::rot_y16(yaw), &rest));
                    let n = usize::from(before.num_limbs);
                    assert_eq!((before.root, &before.pos[..n]), (after.root, &after.pos[..n]), "{name} {anim} {frame_q12}");
                    assert!(before.rot[..n].iter().zip(&after.rot[..n]).all(|(a, b)| a.m == b.m), "{name} {anim} {frame_q12}");
                }
            }
        }
    }
}

/// The cooked girl carries her two other eye textures (texture 10, segment 0x0A).
#[test]
fn the_girl_has_her_blink_textures() {
    let words = aligned(&format!("{}/actors/kokiri_girl.skm", data()));
    let skm = Skm::new(bytes(&words)).unwrap();
    assert_eq!(skm.swap_target(), Some((10, 2)));
    assert!(skm.swap_alt(0).is_some() && skm.swap_alt(1).is_some());
    let words = aligned(&format!("{}/actors/kokiri_boy.skm", data()));
    assert_eq!(Skm::new(bytes(&words)).unwrap().swap_target(), None);
}

/// Kokiri Forest's eight En_Ko and where Link can stand: with each villager shown only inside its appearDist,
/// at most `NEAR` (= `MAX_NPC_DRAWS`) show at once, also while one fades out behind a running Link.
#[test]
fn at_most_two_villagers_show_at_once_in_kokiri_forest() {
    let words = aligned(&format!("{}/scenes/spot04_room_0.oact", data()));
    let oact = Oact::new(bytes(&words)).unwrap();
    let villagers: Vec<(u8, [i32; 3])> = oact.entries().iter().filter(|e| e.id == 0x0163)
        .map(|e| ((e.params & 0xFF) as u8, e.pos())).collect();
    assert_eq!(villagers.len(), 8);
    let shows = |ty: u8, at: [i32; 3], link: [i32; 3]| {
        let (dx, dz) = (link[0] - at[0], link[2] - at[2]);
        dx * dx + dz * dz <= villager::appear_dist(ty).pow(2)
    };
    // Standing anywhere.
    let mut most = 0;
    for x in (-2000..=2000).step_by(8) {
        for z in (-1200..=1600).step_by(8) {
            most = most.max(villagers.iter().filter(|(ty, at)| shows(*ty, *at, [x, 0, z])).count());
        }
    }
    assert_eq!(most, 2);
    // Running (child Link's 5.5 a frame at R_UPDATE_RATE 3 is 8.25 units a tick) between every pair of villagers and
    // back: count the ones at a drawn alpha.
    let mut drawn_most = 0;
    for &(_, from) in &villagers {
        for &(_, to) in &villagers {
            let mut alpha = [0u8; 8];
            let length = (((to[0] - from[0]).pow(2) + (to[2] - from[2]).pow(2)) as f64).sqrt();
            let ticks = (length / 8.25) as i32 + 1;
            for tick in 0..=ticks {
                let link = [from[0] + (to[0] - from[0]) * tick / ticks, 0, from[2] + (to[2] - from[2]) * tick / ticks];
                for (index, (ty, at)) in villagers.iter().enumerate() { alpha[index] = villager::fade(alpha[index], shows(*ty, *at, link)); }
                drawn_most = drawn_most.max(alpha.iter().filter(|a| **a >= villager::DRAW_ALPHA).count());
            }
        }
    }
    assert!(drawn_most <= villager::NEAR, "{drawn_most}");
}

/// The speed window stands Link at the New Game spawn (spot04 spawn 0, near Saria's bridge): no En_Ko shows there.
#[test]
fn no_villager_shows_at_the_new_game_spawn() {
    let words = aligned(&format!("{}/scenes/spot04_room_0.oact", data()));
    let oact = Oact::new(bytes(&words)).unwrap();
    let spawn = std::fs::read(format!("{}/scenes/spot04_scene.spawn", data())).unwrap();
    let at = |offset: usize| i16::from_le_bytes([spawn[offset], spawn[offset + 1]]) as i32;
    let link = [at(0), at(2), at(4)];
    assert_eq!(link, [-68, -80, 941]);
    for entry in oact.entries().iter().filter(|e| e.id == 0x0163) {
        let (dx, dz) = (link[0] - entry.pos_x as i32, link[2] - entry.pos_z as i32);
        assert!(dx * dx + dz * dz > 240 * 240, "{:?}", entry.pos());
    }
}

/// Saria (EnSa_Update, Actor_UpdateAlphaByDistance(400)): Math_SmoothStepToS(&alpha, 0|255, 6, 20, 1) from her spawn alpha 255.
#[test]
fn saria_fades_by_smooth_step_to_s() {
    assert_eq!(villager::initial_alpha(0x0146), 255);
    assert_eq!(villager::initial_alpha(0x0163), 0);
    // Reference: the s16 Math_SmoothStepToS of z_lib.c.
    fn reference(value: i16, target: i16) -> i16 {
        let diff = target - value;
        if value == target { return value; }
        let step = diff / 6;
        if step > 1 || step < -1 { return value + step.clamp(-20, 20); }
        if diff >= 0 { let v = value + 1; if target - v <= 0 { target } else { v } } else { let v = value - 1; if target - v >= 0 { target } else { v } }
    }
    for show in [false, true] {
        let mut a = if show { 0u8 } else { 255u8 };
        let mut r = i16::from(a);
        for _ in 0..80 {
            a = villager::fade_by_distance(a, show);
            r = reference(r, if show { 255 } else { 0 });
            assert_eq!(i16::from(a), r);
        }
        assert_eq!(a, if show { 255 } else { 0 });
    }
}

/// `OOT_KOKIRI_BOY_SKM` names a fresh cook of the boy when `data/` predates it; otherwise `data/actors/kokiri_boy.skm`.
fn boy_path() -> String {
    std::env::var("OOT_KOKIRI_BOY_SKM").unwrap_or_else(|_| format!("{}/actors/kokiri_boy.skm", data()))
}

/// Types 0, 2 and 4 change clip while talking (func_80A97D68, func_80A98034, func_80A97F70); no other fresh-save type does.
#[test]
fn talk_clips_follow_enko_child_start() {
    use villager::*;
    assert_eq!(talk_clips(0, false), Some([(KO_ANIM_LIFTING_ROCK, true), (KO_ANIM_WIPING_FOREHEAD, true)]));
    assert_eq!(talk_clips(2, false), Some([(KO_ANIM_PUNCHING, true), (KO_ANIM_BLOCKING, false)]));
    assert_eq!(talk_clips(4, false), Some([(KO_ANIM_CUTTING_GRASS, true), (KO_ANIM_BLOCKING, false)]));
    for ty in [1u8, 3, 5, 6, 7, 8, 9, 10, 11, TYPE_FADO] { assert_eq!(talk_clips(ty, false), None, "type {ty}"); }
    assert_eq!(MORPH_STEP as usize * 8, 4096, "morph -8: eight ticks");
}

/// The boy carries the forehead wipe as clip 9 (gKokiriWipingForeheadAnim), and the morph weights blend from the frozen
/// pose (weight 4096) to the new clip (weight 0).
#[test]
fn the_boy_wipes_his_forehead_and_blends_into_it() {
    let words = aligned(&boy_path());
    let skm = Skm::new(bytes(&words)).unwrap();
    assert_eq!(skm.anims().len(), 13);
    let wipe = usize::from(villager::KO_ANIM_WIPING_FOREHEAD);
    assert!(skm.anims()[wipe].frame_count > 1);
    let (mut new, mut old) = ([0i16; 3 + skeleton::MAX_LIMBS * 3], [0i16; 3 + skeleton::MAX_LIMBS * 3]);
    let n = villager::sample(&skm, wipe, 0, &mut new);
    assert_eq!(n, villager::sample(&skm, usize::from(villager::KO_ANIM_LIFTING_ROCK), 7 << 12, &mut old));
    assert_ne!(new[..n], old[..n]);
    let mut full = old;
    skeleton::interp_joints(&new[..n], &mut full[..n], 4096);
    assert_eq!(full[..n], old[..n]);
    let mut none = old;
    skeleton::interp_joints(&new[..n], &mut none[..n], 0);
    assert_eq!(none[..n], new[..n]);
}

/// A Kokiri's fairy (func_80A0353C) rises from its villager and then circles 52 units above it, about 20 out, once every 128
/// ticks (0x200 a tick), lagging the turn; its halo is one of the twelve sColorFlags mixes.
#[test]
fn a_kokiri_fairy_circles_above_its_villager() {
    let (parent, mut random) = ([100, 0, -50], 5u32);
    let mut fairy = villager::spawn_fairy(3, parent, &mut random);
    assert_eq!((fairy.slot, fairy.pos), (3, [100 << 4, 0, -50 << 4]));
    let mut angles = Vec::new();
    for tick in 0..600 {
        villager::fairy_tick(&mut fairy, parent);
        let d: Vec<i32> = (0..3).map(|k| (i32::from(fairy.pos[k]) >> 4) - parent[k]).collect();
        if tick >= 200 {
            assert!((40..=64).contains(&d[1]), "tick {tick}: {d:?}");
            let r = fixed::hypot(d[0], d[2]);
            assert!((8..=32).contains(&r), "tick {tick}: radius {r}");
            angles.push(fixed::yaw_of(i32::from(fairy.pos[0]) - (parent[0] << 4), i32::from(fairy.pos[2]) - (parent[2] << 4)));
        }
    }
    // It goes round: the yaw sweeps every quadrant, and steadily one way.
    let quadrants = angles.iter().map(|a| (*a as u16) >> 14).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(quadrants.len(), 4);
    let forward = angles.windows(2).filter(|w| w[1].wrapping_sub(w[0]) > 0).count();
    assert_eq!(forward, angles.len() - 1);
    for seed in 0..200u32 {
        let mut r = seed;
        let f = villager::spawn_fairy(0, [0; 3], &mut r);
        let lit = f.outer.iter().filter(|c| **c >= 200).count();
        assert!(lit >= 1, "{:?}", f.outer);
    }
    let (_, pulse, inner, _) = villager::fairy_glow(&fairy);
    assert_eq!(inner, (255, 255, 255));
    assert!((3686..=4506).contains(&pulse));
}

/// Actor_UpdateFidgetTables runs in every EnKo_ChildStart function but type 0's, and in types 2 and 4 only while they talk; the
/// override sways joint table entries 8, 9 and 12 by 200 at most (EnKo_OverrideLimbDraw), so a table never updated still turns
/// each about z by cos(0) * 200.
#[test]
fn villagers_fidget_as_enko_child_start_updates_the_tables() {
    use villager::fidgets;
    assert!(!fidgets(0, false, false) && !fidgets(0, true, false));
    for ty in [2u8, 4] { assert!(!fidgets(ty, false, false) && fidgets(ty, true, false)); }
    for ty in [1u8, 3, 5, 6, 7, 8, 9, 10, 11, villager::TYPE_FADO] { assert!(fidgets(ty, false, false) && fidgets(ty, true, false)); }
    let mut still = [0i16; 3 + skeleton::MAX_LIMBS * 3];
    npc_track::add_fidget(&mut still, 0, villager::FIDGET_LIMBS);
    for (k, v) in still.iter().enumerate() {
        let expected = if [8 * 3 + 2, 9 * 3 + 2, 12 * 3 + 2].contains(&k) { 200 } else { 0 };
        assert_eq!(*v, expected, "entry {k}");
    }
    let mut most = 0;
    for frame in 0..400u32 {
        let mut sway = [0i16; 3 + skeleton::MAX_LIMBS * 3];
        npc_track::add_fidget(&mut sway, frame, villager::FIDGET_LIMBS);
        most = most.max(sway.iter().map(|v| v.unsigned_abs()).max().unwrap());
        assert_eq!(sway[12 * 3 + 1], (200 * fixed::sin(frame.wrapping_mul(0x814 + 0x32 * 12) as i16) / 4096) as i16);
    }
    assert_eq!(most, 200);
}

/// The exit blocker (func_80A995CC) stands 80 units from his spawn toward Link, faces where Link was from where he stood, and plays
/// his clip from 1 to 3 times as fast as that look turns away from the line through his spawn.
#[test]
fn the_exit_blocker_keeps_between_link_and_the_exit() {
    let home = [-1472i16, -294];
    let mut blocker = villager::Blocker { slot: 0, home, ..villager::NO_BLOCKER };
    let mut at = home;
    // Link straight east: the kid steps 80 east and looks east.
    let yaw = villager::block_tick(&mut blocker, &mut at, [-1322, -294]);
    assert_eq!(at, [-1392, -294]);
    assert_eq!(yaw, fixed::yaw_of(150, 0));
    let yaw = villager::block_tick(&mut blocker, &mut at, [-1322, -294]);
    assert_eq!((yaw, blocker.speed), (fixed::yaw_of(150, 0), fixed::ONE));
    // Link sidesteps north: the kid slides round his ring after him, a tick late on the look, faster for the gap.
    let mut fastest = 0;
    for step in 1..=40 {
        let link = [-1322, -294 + step * 6];
        villager::block_tick(&mut blocker, &mut at, link);
        let (dx, dz) = (i32::from(at[0]) + 1472, i32::from(at[1]) + 294);
        assert!((78..=82).contains(&fixed::hypot(dx, dz)), "{at:?}");
        fastest = fastest.max(blocker.speed);
    }
    assert!(at[1] > -294 + 30, "{at:?}");
    assert!(fastest > fixed::ONE && fastest <= 3 * fixed::ONE, "{fastest}");
}

#[test]
fn the_kokiri_houses_keep_the_placements_enko_can_spawn_keeps_for_the_child() {
    // The houses' room 0 lists (id, params) as the ROM places them, and what the child Link before the Medallion sees:
    // EnKo_CanSpawn keeps types 7, 8, 11 in the Know-It-All Brothers' house (func_80A99048 then kills the two type 7 rows whose rot.z
    // is 1 and 2, as retail RAM shows) and type 9 in the twins'; Mido's and Saria's En_Ko are
    // adult rows; EnSa_GetType kills Saria without the Fairy Ocarina; the hearts, pots, chests, Mido and the river sound are left to
    // their own runtime.
    let houses: [(u8, &[(u16, u16, i16, bool)]); 5] = [
        (villager::SCENE_LINKS_HOUSE, &[(0x0185, 0x8ABF, 0, true), (0x01C6, 0x0000, 0, false), (0x0111, 0x4103, 0, true)]),
        (villager::SCENE_KNOW_IT_ALL_BROS_HOUSE, &[(0x003B, 0x0014, 0, true), (0x0163, 0xFF07, 0, true), (0x0163, 0xFF08, 0, true),
            (0x0163, 0xFF0B, 0, true), (0x0163, 0xFF07, 1, false), (0x0163, 0xFF07, 2, false), (0x0111, 0x4100, 0, true), (0x0111, 0x4300, 0, true)]),
        (villager::SCENE_TWINS_HOUSE, &[(0x0163, 0xFF01, 0, false), (0x0163, 0xFF09, 0, true), (0x0111, 0x4300, 0, true), (0x0111, 0x4501, 0, true)]),
        (villager::SCENE_MIDOS_HOUSE, &[(0x0163, 0xFF04, 0, false), (0x016D, 0xFF00, 0, true), (0x0163, 0xFF00, 0, false), (0x000A, 0x59A0, 0, true),
            (0x000A, 0x59A1, 0, true), (0x000A, 0x5982, 0, true), (0x000A, 0x5903, 0, true)]),
        (villager::SCENE_SARIAS_HOUSE, &[(0x0163, 0xFF06, 0, false), (0x0146, 0x0000, 0, false), (0x0015, 0x3803, 0, true), (0x0015, 0x3903, 0, true),
            (0x0015, 0x3B03, 0, true), (0x0015, 0x3A03, 0, true)]),
    ];
    for (scene, list) in houses {
        for &(id, params, rot_z, kept) in list {
            assert_eq!(villager::house_spawns(scene, id, params, rot_z, false, false), kept, "scene {scene:#x} {id:#06x} {params:#06x}");
        }
    }
    // Saria stands in her house with the Fairy Ocarina, until EVENTCHKINF_40.
    assert!(villager::house_spawns(villager::SCENE_SARIAS_HOUSE, 0x0146, 0, 0, true, false));
    assert!(!villager::house_spawns(villager::SCENE_SARIAS_HOUSE, 0x0146, 0, 0, true, true));
}

#[test]
fn the_know_it_all_brothers_choices_continue_as_enko_update_talk_state_does() {
    assert_eq!([0, 1].map(|c| villager::house_choice_next(0x1035, c)), [Some(0x1036), Some(0x1037)]);
    assert_eq!([0, 1, 2].map(|c| villager::house_choice_next(0x1038, c)), [Some(0x1039), Some(0x103A), Some(0x103B)]);
    assert_eq!([0, 1].map(|c| villager::house_choice_next(0x103E, c)), [Some(0x103F), Some(0x1040)]);
    // The twin's line and the answers are plain texts.
    for id in [0x103C, 0x1036, 0x1039, 0x1040] { assert_eq!(villager::house_choice_next(id, 0), None); }
}

/// EnSa_Idle / EnSa_Animate: idle with the fairy noticed, Saria puts her hands behind her back (side-to-back, then the wait); 0x1031
/// brings them out (side-to-back reversed, then the idle) on its first box, to her hips on its third and off them on its fifth.
#[test]
fn saria_gestures_follow_en_sa_idle() {
    use crate::ko_text::SARIA_ANIM;
    use villager::{saria_frame, saria_idle, Gesture};
    let frames = |_: u8| 10;
    let (mut g, mut clip, mut cursor) = (Gesture::NEW, SARIA_ANIM, 0i32);
    saria_idle(&mut g, &mut clip, &mut cursor, false, (0, 0), false, true, &frames);
    assert_eq!((clip, g.reverse, g.morph), (SARIA_ANIM | 5, false, 4096));
    cursor = 9 << 12;
    saria_idle(&mut g, &mut clip, &mut cursor, false, (0, 0), false, true, &frames);
    assert_eq!(clip, SARIA_ANIM | 11);
    // Held there while idle.
    cursor = 3 << 12;
    saria_idle(&mut g, &mut clip, &mut cursor, false, (0, 0), false, true, &frames);
    assert_eq!(clip, SARIA_ANIM | 11);
    // The talk: box 0 of 0x1031.
    assert_eq!(g.mouth, villager::SA_MOUTH_CLOSED2);
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1031, 0), false, true, &frames);
    assert_eq!((clip, g.reverse, g.mouth), (SARIA_ANIM | 5, true, villager::SA_MOUTH_SURPRISED));
    assert_eq!(saria_frame(&g, 0, 10), 9 << 12);
    cursor = 9 << 12;
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1031, 0), false, true, &frames);
    assert_eq!((clip, g.reverse), (SARIA_ANIM, false));
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1031, 1), false, true, &frames);
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1031, 2), false, true, &frames);
    assert_eq!((clip, g.mouth), (SARIA_ANIM | 10, villager::SA_MOUTH_FROWNING));
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1031, 3), false, true, &frames);
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1031, 4), false, true, &frames);
    assert_eq!(g.mouth, villager::SA_MOUTH_CLOSED2);
    // 0x1002 smiles from its first box and closes on its sixth; the greeting's wave smiles.
    let (mut g, mut clip, mut cursor) = (Gesture::NEW, SARIA_ANIM, 0i32);
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1002, 0), true, false, &frames);
    assert_eq!(g.mouth, villager::SA_MOUTH_SMILING_OPEN);
    for page in 1..=5 { saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1002, page), true, false, &frames); }
    assert_eq!(g.mouth, villager::SA_MOUTH_CLOSED2);
    assert_eq!(g.mouth_for(crate::ko_text::SARIA_ANIM_WAVE), villager::SA_MOUTH_SMILING_OPEN);
    // The Emerald: no hands-behind-back wait; the clip she has stays.
    let (mut g, mut clip, mut cursor) = (Gesture::NEW, SARIA_ANIM, 0i32);
    saria_idle(&mut g, &mut clip, &mut cursor, false, (0, 0), true, true, &frames);
    assert_eq!(clip, SARIA_ANIM);
    // 0x1047: her hand to her chest on its second box.
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1047, 0), true, false, &frames);
    assert_eq!(clip, SARIA_ANIM);
    saria_idle(&mut g, &mut clip, &mut cursor, true, (0x1047, 1), true, false, &frames);
    assert_eq!(clip, SARIA_ANIM | 9);
}

#[test]
fn child_talk_callback_is_directional_only_for_the_original_types() {
    use villager::allows_talk_angle as permits;
    for stone in [false, true] {
        let gated: &[u8] = if stone { &[2,3,4,5,7,8,9,11] } else { &[0,2,4,5,7,8,9,11] };
        for ty in 0..=crate::ko_text::SARIA {
            for delta in [-0x3ffbi16, 0, 0x3ffb, i16::MIN] {
                assert!(permits(ty, stone, delta, 0));
            }
            for delta in [-0x4000i16, -0x3ffc, 0x3ffc, 0x7fff] {
                assert_eq!(permits(ty, stone, delta, 0), !gated.contains(&ty), "type {ty} stone {stone}");
            }
        }
    }
}

#[test]
fn grass_cutter_can_be_approached_from_both_sides_but_only_offers_in_front() {
    let words = aligned(&format!("{}/scenes/spot04_room_0.oact", data()));
    let room = Oact::new(bytes(&words)).unwrap();
    let cutter = room.entries().iter().find(|a| a.id == 0x163 && a.params & 255 == 4).unwrap();
    assert_eq!(cutter.pos(), [669, 0, 521]);
    let mesh = aligned(&format!("{}/scenes/spot04_scene.col", data()));
    let scene = crate::collision::Col::new(bytes(&mesh)).unwrap();
    for (z, permits) in [(481, true), (561, false)] {
        let (floor, _) = scene.entity_floor(669, 50, z).expect("floor near the grass cutter");
        assert!(floor.abs() <= 50);
        let yaw = fixed::yaw_of(0, z - 521);
        assert_eq!(villager::allows_talk_angle(4, false, yaw, cutter.rot_y), permits);
        assert_eq!(villager::allows_talk_angle(4, true, yaw, cutter.rot_y), permits);
    }
}

#[test]
fn a_locked_shop_awning_villager_can_speak_across_the_height_gap() {
    use crate::{attention as att, dyna_owners::ActorOwner, nf, player::{Input, Player, TalkOffer}, save::SaveContext};
    let words = aligned(&format!("{}/scenes/spot04_room_0.oact", data()));
    let room = Oact::new(bytes(&words)).unwrap();
    let (slot, girl) = room.entries().iter().enumerate().find(|(_, a)| a.id == 0x163 && a.params & 255 == 5).unwrap();
    let pos = girl.pos();
    assert_eq!(pos, [853, 100, -311]);
    let owner = ActorOwner { profile: girl.id, slot: slot as u8, generation: 14 };
    let model = aligned(&format!("{}/actors/kokiri_girl.skm", data()));
    let mut pose = Pose::new();
    assert!(pose.compute_q12(&Skm::new(bytes(&model)).unwrap(), villager::KO_ANIM_STAND_UP as usize, 4096,
        &skeleton::rot_y16(girl.rot_y)));
    let head = core::array::from_fn(|i| nf::W::centi(pos[i], pose.pos[villager::HEAD_LIMB][i]).0);
    let mesh = aligned(&format!("{}/scenes/spot04_scene.col", data()));
    let scene = crate::collision::Col::new(bytes(&mesh)).unwrap();
    let at = [846, 0, -193];
    assert_eq!(scene.entity_floor(at[0], 50, at[2]).unwrap().0, at[1]);
    let delta = core::array::from_fn(|i| at[i] - pos[i]);
    let yaw = fixed::yaw_of(-delta[0], -delta[2]);
    let (rotation, translation) = crate::titlecam::look_at([846, 52, -100].map(|v| v << 4), head.map(|v| v >> 4));
    let plane = 180;
    let screen = nf::actor_screen_q8(head, &rotation.m, &translation, plane);
    let player = at.map(|v| v << 8);
    let world = pos.map(|v| v << 8);
    let cache = att::ActorCache::native(world,player);
    let candidate = att::Candidate { owner, category: 4, active: true, enabled: true, hostile: false,
        lock_disabled: false, range: 1, priority: 0, world, focus: head,
        xyz_distance_sq: cache.xyz_distance_sq, yaw_towards_player: cache.yaw_towards_player, screen };
    let selection = att::select(&[candidate], player, yaw, None, false, false, |k| k == owner, |c| {
        scene.attention_line_test([846, 40, -193], c.focus.map(|v| v / 256)).map_or(true, |h|
            scene.polys()[h.poly as usize].ignores(crate::collision::IGNORE_PROJECTILES))
    });
    assert_eq!(selection.navi, Some(owner));
    let mut state = att::State::default();
    state.update(att::Setting::Switch, att::Conditions { held: true, pressed: true, prohibited: false,
        talking: false, closing_speaker: None, charging: false, boomerang: false, fishing_blocked: false, carrying: false,
        auto_focus: None, clear_airborne_flags: true }, selection, player, yaw, |k| (k == owner).then_some(candidate));
    assert_eq!(state.focus, Some(owner));
    let save = SaveContext::new_game();
    let view = villager::TalkView { lock: &state.focus, rotation: &rotation.m, translation: &translation, plane };
    for lock in [None, Some(ActorOwner { generation: 13, ..owner }), Some(ActorOwner { slot: 4, ..owner }),
        Some(ActorOwner { profile: 0x146, ..owner })] {
        let mut link = Player::new(at, yaw);
        villager::TalkView { lock: &lock, ..view }.offer_q8(&mut link, &save, owner, 5, girl.rot_y, delta.map(|v| v << 8), head);
        assert_eq!(link.talk_offer_is_npc(), None);
    }
    let mut link = Player::new(at, yaw);
    link.on_ground = true;
    link.offer_talk(TalkOffer { actor: 1, text_id: 1, xz_dist: 25, npc: false, auto: false });
    view.offer_q8(&mut link, &save, owner, 5, girl.rot_y, delta.map(|v| v << 8), head);
    assert_eq!(link.talk_offer_is_npc(), Some(true));
    let link_model = aligned(&format!("{}/link.skm", data()));
    let input = Input { stick_x: 0, stick_y: 0, a_press: true, a_held: true, c_up_press: false, b_press: false, jump_press: false };
    let ev = link.update(&input, yaw, Some(&scene), &Skm::new(bytes(&link_model)).unwrap());
    assert_eq!(ev.talk, Some((slot as u16, 0x100C)));
}

#[test]
fn shared_focus_projection_preserves_different_target_and_talk_bounds() {
    use crate::{attention as att, dyna_owners::ActorOwner, nf};
    let owner = ActorOwner { profile: 0x163, slot: 1, generation: 2 };
    let player = [0, 0, 120 << 8];
    let world = [0, 0, 160 << 8];
    let cache = att::ActorCache::native(world, player);
    for (x, y, target, talk) in [
        (0, 0, true, true), (320, 240, true, true), (321, 120, true, false),
        (-19, 120, true, false), (-20, 120, false, false), (340, 120, false, false),
        (160, -159, true, false), (160, -160, false, false),
        (160, 399, true, false), (160, 400, false, false),
    ] {
        let translation = [x - 160, y - 120, 0];
        let view = villager::TalkView { lock: &Some(owner), rotation: &Mat3I16::IDENTITY.m, translation: &translation, plane: 160 };
        let screen = nf::actor_screen_q8(world, view.rotation, view.translation, view.plane);
        assert_eq!(screen, [x as i16, y as i16]);
        let candidate = att::Candidate { owner, category: 4, active: true, enabled: true, hostile: false,
            lock_disabled: false, range: 1, priority: 0, world, focus: world,
            xyz_distance_sq: cache.xyz_distance_sq, yaw_towards_player: cache.yaw_towards_player, screen };
        let selection = att::select(&[candidate], player, 0, None, false, false, |k| k == owner, |_| true);
        assert_eq!(selection.arrow, target.then_some(owner), "target {screen:?}");
        assert_eq!(view.on_screen(world), talk, "talk {screen:?}");
    }
}

#[test]
fn npc_talk_checks_the_projected_head_even_for_a_lock() {
    use crate::{dyna_owners::ActorOwner, player::Player, save::SaveContext};
    let owner = ActorOwner { profile: 0x163, slot: 1, generation: 2 };
    let save = SaveContext::new_game();
    for lock in [Some(owner), None] {
        let view = villager::TalkView { lock: &lock, rotation: &Mat3I16::IDENTITY.m, translation: &[0; 3], plane: 160 };
        for (x,y,visible) in [(-160,-120,true),(160,120,true),(0,121,false),(161,0,false),(-161,0,false),(0,-121,false)] {
            let mut link = Player::new([0,0,200], i16::MIN);
            view.offer_q8(&mut link, &save, owner, 1, 0, [0,0,40 << 8], [x,y,160].map(|v| v << 8));
            assert_eq!(link.talk_offer_is_npc(), visible.then_some(true), "{x},{y} {lock:?}");
        }
        let mut link = Player::new([0,0,120], 0);
        view.offer_q8(&mut link, &save, owner, 4, 0, [5 << 8,0,-40 << 8], [0,0,160 << 8]);
        assert_eq!(link.talk_offer_is_npc(), None, "lock cannot bypass the NPC's angle callback");
    }
}

#[test]
fn saria_at_home_looks_then_turns_and_talking_interrupts_the_wait() {
    let mut g = villager::Gesture::NEW;
    let mut yaw = 0;
    let mut random = 214;
    let tick = |g: &mut villager::Gesture, yaw: &mut i16, p, talking, random: &mut u32| {
        villager::saria_track(g, [0; 3], yaw, p, false, Some(talking), random);
    };
    let behind = [90, 4, -90];
    let mut first_glance = None;
    let mut first_turn = None;
    for frame in 0..145 {
        tick(&mut g, &mut yaw, behind, false, &mut random);
        if yaw != 0 { first_turn = Some(frame); break; }
        assert_eq!(g.track.torso[1], 0);
        if g.track.head[1] != 0 { first_glance.get_or_insert(frame); }
    }
    assert!((30..60).contains(&first_glance.unwrap()));
    assert!((70..138).contains(&first_turn.unwrap()));

    let mut g = villager::Gesture::NEW;
    yaw = 0;
    tick(&mut g, &mut yaw, [102, 103, 102], false, &mut random);
    assert!(g.track.is_zero(), "out of range in 3D");
    tick(&mut g, &mut yaw, [102, 0, 136], false, &mut random);
    assert_ne!(g.track.head[1], 0, "exactly 170 units");
    assert_eq!(yaw, 0);
    tick(&mut g, &mut yaw, behind, false, &mut random);
    assert_eq!(yaw, 0);
    tick(&mut g, &mut yaw, behind, true, &mut random);
    assert_ne!(yaw, 0);
}

#[test]
fn forest_talk_cylinders_include_the_rim_but_not_a_fraction_beyond() {
    use crate::villager::{sign_range_q8, talk_range_q8};
    for sign in [-1, 1] {
        let edge = sign * 256;
        assert!(sign_range_q8([0, 0, 60*edge], true));
        assert!(!sign_range_q8([0, 0, 60*edge + sign], true));
        assert!(sign_range_q8([0, -15*256 + 68*edge, 68*edge], false));
        assert!(!sign_range_q8([0, -15*256 + 68*edge + sign, 68*edge], false));
        for r in [40, 50, 60, 68] {
            assert!(talk_range_q8([r*edge, r*edge, 0], r));
            assert!(!talk_range_q8([r*edge, r*edge, 1], r));
            assert!(!talk_range_q8([0, r*edge + sign, 0], r));
            assert!(!talk_range_q8([10000*edge, 0, 0], r));
        }
    }
    assert!(talk_range_q8([30 << 8, 0, 40 << 8], 50));
    assert!(!talk_range_q8([(30 << 8)+1, 0, 40 << 8], 50));
}
