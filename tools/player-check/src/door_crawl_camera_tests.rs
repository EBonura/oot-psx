//! The crawlspace camera (`Camera_Subj4` on CAM_SET_CRAWLSPACE) on spot04's crawl line (bgcam 9, cooked as "CAMP" in the scene
//! collision: OOT_CRAWL_COL, `make extract`) and the door camera (`Camera_ChangeDoorCam` -> CAM_SET_DOORC, `Camera_Special9`).
use super::{
    collision::Col,
    followcam::{geo_between, DoorCam, FollowCam, CAM_SET_CRAWLSPACE, CAM_SET_DOORC, CAM_SET_DUNGEON0, CAM_SET_DUNGEON2},
    talk_camera::LETTERBOX_LARGE,
};

fn spot04() -> Vec<u8> {
    std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap()
}

#[test]
fn spot04_crawl_line_is_cooked() {
    let bytes = spot04();
    let col = Col::new(&bytes).unwrap();
    assert_eq!(col.bgcam_setting_at(9), Some(CAM_SET_CRAWLSPACE));
    // Six points, three at each end: points[1] is the entrance by the sword hole, points[4] the exit by the Kokiri Sword's chest.
    let line = col.crawl_line(9).expect("spot04 collision cooked without the crawl lines: make extract");
    assert_eq!(line, ([-784, 132, 1037], [-784, 132, 1401]));
    assert!(col.crawl_line(3).is_none());
}

/// Link enters at the hole end and crawls toward the exit: the camera zooms in over 10 updates, then rides the line beside him, bobbing,
/// looking 10 units along it, and puts him on the line.
#[test]
fn crawl_camera_zooms_then_rides_the_line() {
    let bytes = spot04();
    let col = Col::new(&bytes).unwrap();
    let mut pos = [-786, 120, 1070];
    let (fy, poly) = col.camera_floor(pos[0], pos[1] + 44, pos[2]).expect("crawl floor");
    assert_eq!(col.surface(poly).bgcam_index(), 9);
    pos[1] = fy;
    let mut cam = FollowCam::new(pos, 0);
    for _ in 0..4 {
        cam.update(pos, 0, Some((fy, poly)), false, Some(&col), 1);
    }
    let start = cam.eye;
    let r_start = geo_between(cam.at, cam.eye).r >> 8;
    cam.update(pos, 0, Some((fy, poly)), false, Some(&col), CAM_SET_CRAWLSPACE);
    assert!(cam.setting_is(CAM_SET_CRAWLSPACE));
    assert_ne!(cam.eye, start, "the zoom starts on the first update");
    for _ in 0..9 {
        cam.update(pos, 0, Some((fy, poly)), false, Some(&col), CAM_SET_CRAWLSPACE);
    }
    // Zoomed: the at point near 10 units ahead of Link's feet, 50 degrees up (y + 7.7, z + 6.4; the last step only halves the way,
    // F32_LERPIMPINV by zoomTimer + 1), and the eye at a 1/11 of the at->eye distance it started from.
    let at_units = cam.at.map(|v| v >> 8);
    assert!((at_units[1] - (fy + 8)).abs() <= 4 && (at_units[2] - (pos[2] + 6)).abs() <= 2, "at {at_units:?} floor {fy}");
    let r = geo_between(cam.at, cam.eye).r >> 8;
    assert!((r - r_start / 11).abs() <= 2, "eye {r} units from the at point, {r_start} before the zoom");
    // Standing still the camera holds.
    let held = (cam.eye, cam.at);
    cam.update(pos, 0, Some((fy, poly)), false, Some(&col), CAM_SET_CRAWLSPACE);
    assert_eq!((cam.eye, cam.at), held);
    assert!(cam.crawl_snap.take().is_none());
    // Crawling 1.8 units an update toward the exit (+z).
    let mut lowest = i32::MAX;
    let mut highest = i32::MIN;
    for _ in 0..20 {
        pos[2] += 2;
        cam.update(pos, 0, Some((fy, poly)), false, Some(&col), CAM_SET_CRAWLSPACE);
        let (snap, yaw) = cam.crawl_snap.take().expect("Link is put on the line");
        assert_eq!(snap, [-784 << 8, fy << 8, pos[2] << 8]);
        assert!(yaw.unsigned_abs() < 0x100, "faces along the line: {yaw:#x}");
        assert_eq!(cam.eye[0] >> 8, -784);
        lowest = lowest.min(cam.eye[1]);
        highest = highest.max(cam.eye[1]);
        // 10 units ahead along +z, swayed by at most 100 * xzSpeed (2.8) binang: under half a unit across.
        let look = [cam.at[0] - cam.eye[0], cam.at[1] - cam.eye[1], cam.at[2] - cam.eye[2]];
        assert!(look[0].abs() < 128 && look[1] == 0 && (look[2] - 2560).abs() < 8, "looks along the line: {look:?}");
        pos[0] = -784;
    }
    // The bob: from the line's height up to 5 * sin(50 degrees) above it.
    assert_eq!(lowest >> 8, 132);
    assert!((highest >> 8) >= 135, "eye bob top {}", highest >> 8);
    // Off the crawl floor the floor's setting takes over again.
    cam.update(pos, 0, Some((fy, poly)), false, Some(&col), CAM_SET_DUNGEON0);
    assert!(!cam.setting_is(CAM_SET_CRAWLSPACE));
}

/// A door opened from its front (Link facing -z through a door facing +z): the camera holds for timer1, jumps behind the door at
/// 200 x yNormal units with the large letterbox and no HUD, eases its at point to Link over timer2, swings round to 60 units behind him
/// over timer3, then hands back to the setting from before when he moves; the floor's settings wait meanwhile.
#[test]
fn door_camera_holds_jumps_swings_and_hands_back() {
    let mut pos = [0, 0, 20];
    let yaw = i16::MIN;
    let mut cam = FollowCam::new(pos, yaw);
    for _ in 0..4 {
        cam.update(pos, yaw, None, false, None, CAM_SET_DUNGEON0);
    }
    cam.door = Some(DoorCam { yaw: 0, bgcam: -1, timers: [12, 15, 10] });
    let before = (cam.eye, cam.at);
    for t in 0..11 {
        cam.update(pos, yaw, None, false, None, CAM_SET_DUNGEON0);
        assert!(cam.setting_is(CAM_SET_DOORC), "tick {t}");
        assert_eq!((cam.eye, cam.at), before, "holds for timer1 (tick {t})");
        assert!(cam.interface.hidden);
    }
    // Timer1 runs out: the eye jumps 20 degrees up, 15 to a side of the door's own facing (Link's yaw is more than 0x4000 off it).
    cam.update(pos, yaw, None, false, None, CAM_SET_DUNGEON0);
    let jump = geo_between(cam.at, cam.eye);
    // 200 * yNormal, yNormal = 0.9 + 0.1 * 68 / 44.
    assert!(((jump.r >> 8) - 210).abs() <= 2, "r {}", jump.r >> 8);
    assert!((i32::from(jump.pitch) - 0xE38).abs() < 0x20, "pitch {:#x}", jump.pitch);
    assert!((i32::from(jump.yaw.wrapping_sub(i16::MIN.wrapping_add(1))).abs() - 0xAAA).abs() < 0x20, "yaw {:#x}", jump.yaw);
    // Link walks on through the door: the rest of timer2 (14 updates) and timer3 but its last (8).
    for _ in 0..22 {
        pos[2] -= 3;
        cam.update(pos, yaw, None, false, None, CAM_SET_DUNGEON0);
        assert!(cam.setting_is(CAM_SET_DOORC));
    }
    assert_eq!(cam.interface.letterbox, LETTERBOX_LARGE);
    // Swung behind him: 60 units, about 15 degrees up, on the far side (yaw 0 from the at point).
    let end = geo_between(cam.at, cam.eye);
    assert!(((end.r >> 8) - 60).abs() <= 8, "r {}", end.r >> 8);
    assert!(end.yaw.unsigned_abs() < 0x800, "yaw {:#x}", end.yaw);
    // He stops as timer3 runs out: the shot stays, the HUD comes back.
    cam.update(pos, yaw, None, false, None, CAM_SET_DUNGEON0);
    assert!(cam.setting_is(CAM_SET_DOORC));
    assert!(!cam.interface.hidden);
    cam.update(pos, yaw, None, false, None, CAM_SET_DUNGEON0);
    assert!(cam.setting_is(CAM_SET_DOORC));
    // He moves: the setting from before (DUNGEON0) comes back.
    pos[2] -= 3;
    cam.update(pos, yaw, None, false, None, CAM_SET_DUNGEON0);
    assert!(cam.setting_is(CAM_SET_DUNGEON0));
}

/// A second door request while the door camera is up is ignored (`Camera_ChangeDoorCam` returns at once on CAM_SET_DOORC).
#[test]
fn door_camera_ignores_a_second_door() {
    let pos = [0, 0, 20];
    let mut cam = FollowCam::new(pos, 0);
    cam.update(pos, 0, None, false, None, CAM_SET_DUNGEON0);
    cam.door = Some(DoorCam { yaw: 0, bgcam: -1, timers: [12, 15, 10] });
    cam.update(pos, 0, None, false, None, 0);
    let held = cam.eye;
    cam.door = Some(DoorCam { yaw: 0x4000, bgcam: -1, timers: [1, 1, 1] });
    for _ in 0..10 {
        cam.update(pos, 0, None, false, None, 0);
        assert_eq!(cam.eye, held);
    }
}

/// Z with no target in a DUNGEON0 room (the Deku Tree): Camera_Parallel1 with sSetDungeon0ModeZParallelData pulls the eye in to 150 *
/// playerHeight * yNormal / 100 (about 70 units), NORMAL0's row to 250 (about 116).
#[test]
fn z_parallel_distance_follows_the_setting() {
    let pos = [0, 0, 0];
    let settle = |setting: u16| {
        let mut cam = FollowCam::new(pos, 0);
        cam.update(pos, 0, None, false, None, setting);
        for _ in 0..200 {
            cam.update(pos, 0, None, true, None, setting);
        }
        cam.dist >> 12
    };
    assert!((settle(CAM_SET_DUNGEON0) - 70).abs() <= 3, "DUNGEON0 {}", settle(CAM_SET_DUNGEON0));
    assert!((settle(CAM_SET_DUNGEON2) - 93).abs() <= 3, "DUNGEON2 {}", settle(CAM_SET_DUNGEON2));
    assert!((settle(1) - 116).abs() <= 3, "NORMAL0 {}", settle(1));
}
