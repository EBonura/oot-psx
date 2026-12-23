//! The spawns' start cameras (`Play_Init`: `Camera_RequestBgCam(startBgCamIndex)`, `Camera_Unique0` for CAM_SET_START1) on spot04's
//! collision, cooked with the cameras' bgCamFuncData (OOT_CRAWL_COL; a blob cooked before them has none: `make extract`).
use super::{
    collision::Col,
    followcam::{geo_between, FollowCam, CAM_SET_START1, REQUEST_ARRIVAL_WALK, REQUEST_BGCAM_SHIFT},
};

fn spot04() -> Vec<u8> {
    std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap()
}

#[test]
fn shop_return_integrates_before_the_action_and_releases_steering() {
    use crate::{
        fixed::ONE,
        player::{Action, Input, Player},
        skeleton::Skm,
    };
    let bytes = spot04();
    let col = Col::new(&bytes).unwrap();
    let clips = std::fs::read(std::env::var("OOT_CRAWL_SKM").unwrap()).unwrap();
    let skm = Skm::new(&clips).unwrap();
    let spawns = std::fs::read(
        std::path::PathBuf::from(std::env::var("OOT_CRAWL_COL").unwrap())
            .with_file_name("spot04_scene.spawns"),
    )
    .unwrap();
    let spawn = &spawns[4 * 14..5 * 14];
    let word = |offset| i16::from_le_bytes([spawn[offset], spawn[offset + 1]]);
    let pos = [word(0), word(2), word(4)].map(i32::from);
    assert_eq!((pos, word(8), word(12)), ([854, 0, -272], 0, 0x0e03));
    let mode = (word(12) >> 8) as u8 & 15;
    for other in 0..16 {
        if other == mode {
            continue;
        }
        let mut p = Player::new(pos, 0);
        p.start_idle(&skm);
        p.arrival_step(other, 15);
        assert_eq!((p.action, p.speed_xz), (Action::Idle, 0));
    }
    for steer in [false, true] {
        let mut p = Player::new(pos, 0);
        p.start_idle(&skm);
        let walk = Input {
            stick_y: 44,
            ..Input::default()
        };
        for tick in 1..=15 {
            p.arrival_step(mode, (16 - tick) as u8);
            p.update(&walk, 0, Some(&col), &skm);
            assert_eq!(
                p.pos,
                [854 * 256, 0, (-272 + 3 * tick) * 256],
                "arrival {tick}"
            );
            assert_eq!((p.action, p.speed_xz), (Action::Run, 2 * ONE));
        }
        let input = Input {
            stick_x: if steer { 60 } else { 0 },
            ..Input::default()
        };
        p.arrival_step(mode, 0);
        p.update(&input, 0, Some(&col), &skm);
        assert_eq!(p.pos, [854 * 256, 0, -224 * 256]);
        if steer {
            assert_ne!(p.yaw, 0);
            assert!(p.speed_xz > 2 * ONE);
        } else {
            assert_eq!(p.speed_xz, ONE / 2);
        }
        p.arrival_step(mode, 0);
        p.update(&input, 0, Some(&col), &skm);
        if steer {
            assert_ne!(p.pos[0], 854 * 256);
        } else {
            assert_eq!(p.pos, [854 * 256, 0, -224 * 256 + 192]);
            assert_eq!((p.action, p.speed_xz), (Action::Idle, 0));
        }
    }
}

#[test]
fn spot04_bgcam_data_is_cooked() {
    let bytes = spot04();
    let col = Col::new(&bytes).unwrap();
    // bgcam 3 (START1, spawn 4 out of the shop): pos (653,120,-230), rot (3277,17658,0), fov 60, timer 10.
    let d = col.bgcam_data(3).expect("spot04 collision cooked without bgCamFuncData: make extract");
    assert_eq!(d[..8], [653, 120, -230, 3277, 17658, 0, 60, 10]);
    // bgcam 4 is the balcony's PIVOT_IN_FRONT camera (the Camera image's spot04_balcony.bgcam): same position.
    assert_eq!(col.bgcam_data(4).unwrap()[..3], [-97, 170, 906]);
    assert_eq!(col.bgcam_setting_at(3), Some(CAM_SET_START1));
    assert!(col.bgcam_data(usize::from(u16::MAX)).is_none());
}

/// Leaving the shop (spawn 4 at (854,0,-272), params 0x0E03: slow walk-in, start camera bgcam 3): the eye sits at the bgcam through the
/// walk-in and the bgcam's 10-tick timer while Link stands, and the follow camera takes over once he has walked 10 units, from the shot.
#[test]
fn shop_exit_start_camera_holds_then_hands_back() {
    let bytes = spot04();
    let col = Col::new(&bytes).unwrap();
    let mut pos = [854, 0, -272];
    let mut cam = FollowCam::new(pos, 0);
    let eye0 = [653 << 8, 120 << 8, -230 << 8];
    let request = CAM_SET_START1 | 3 << REQUEST_BGCAM_SHIFT;
    cam.update(pos, 0, None, false, Some(&col), request | REQUEST_ARRIVAL_WALK);
    assert!(cam.start_shot());
    assert_eq!(cam.eye, eye0);
    assert_eq!(cam.fov, 60 << 12);
    // The at point lies on the bgcam's view line (yaw 17658), level with the closest approach to Link's feet.
    let view = geo_between(cam.eye, cam.at);
    assert!((i32::from(view.yaw) - 17658).abs() < 200, "view yaw {}", view.yaw);
    let at0 = cam.at;
    // Walk-in: 15 ticks at speed 2, scaled by 1.5 along +z (PLAYER_STATE1_29); the shot holds still.
    for _ in 0..15 {
        pos[2] += 3;
        cam.update(pos, 0, None, false, Some(&col), REQUEST_ARRIVAL_WALK);
        assert!(cam.start_shot());
        assert_eq!((cam.eye, cam.at), (eye0, at0));
    }
    // Standing: the floor's NORMAL0 request is ignored (CAM_STATE_CHECK_BG clear) and the shot holds past the 10-tick timer.
    for _ in 0..40 {
        cam.update(pos, 0, None, false, Some(&col), 1);
        assert!(cam.start_shot());
        assert_eq!(cam.eye, eye0);
    }
    // He walks off: 9 units keep the shot, the 10th ends it.
    let mut handed = None;
    for t in 0..10 {
        pos[0] -= 1;
        cam.update(pos, 0, None, false, Some(&col), 1);
        if !cam.start_shot() && handed.is_none() {
            handed = Some(t);
        }
    }
    assert_eq!(handed, Some(9));
    // Normal1 starts from the shot: the eye moves on from where the shot left it, no cut.
    let before = cam.eye;
    cam.update(pos, 0, None, false, Some(&col), 1);
    let step = geo_between(before, cam.eye).r >> 8;
    assert!(step < 40, "eye jumped {step} units at the hand-back");
}

/// Z ends the shot at once (CAMERA_CHECK_BTN(BTN_Z) in Camera_Unique0), timer or not.
#[test]
fn start_camera_ends_on_z() {
    let bytes = spot04();
    let col = Col::new(&bytes).unwrap();
    let pos = [854, 0, -272];
    let mut cam = FollowCam::new(pos, 0);
    cam.update(pos, 0, None, false, Some(&col), CAM_SET_START1 | 3 << REQUEST_BGCAM_SHIFT);
    assert!(cam.start_shot());
    cam.update(pos, 0, None, true, Some(&col), 0);
    assert!(!cam.start_shot());
}

/// The arrival sets the start request on the fresh camera (`Play_Init`'s `Camera_RequestBgCam`): it is taken by the first update even
/// though every Player update in between asked for the floor's setting (NORMAL0), and only once.
#[test]
fn arrival_start_request_outlives_the_floor_requests() {
    let bytes = spot04();
    let col = Col::new(&bytes).unwrap();
    let pos = [854, 0, -272];
    let mut cam = FollowCam::new(pos, 0);
    cam.start_request = CAM_SET_START1 | 3 << REQUEST_BGCAM_SHIFT;
    cam.update(pos, 0, None, false, Some(&col), 1 | REQUEST_ARRIVAL_WALK);
    assert!(cam.start_shot());
    assert_eq!(cam.eye, [653 << 8, 120 << 8, -230 << 8]);
    assert_eq!(cam.start_request, 0);
}
