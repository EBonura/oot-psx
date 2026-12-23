//! The New Game opening's ladder: Link walks off the balcony's top edge, climbs down the Kokiri Forest ladder (spot04 x -29,
//! z 1004) and keeps the stick held toward the camera on the channel floor, as journey-prologue-first-control does. Prints the
//! camera each tick from the climb on: eye, at, the eye's distance to Link's head and whether he climbs.
//! OOT_ROUTE_DATA=data [OOT_TICKS=N]
use oot_player_check::{collision::Col, followcam::FollowCam, player::{Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn input_of(raw: (u8, u8)) -> Input {
    let (lx, ly) = (i32::from(raw.0) - 128, i32::from(raw.1) - 128);
    Input { stick_x: lx * 70 / 127, stick_y: -ly * 70 / 127, a_press: false, a_held: false, c_up_press: false, b_press: false, jump_press: false }
}
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let ticks: u32 = std::env::var("OOT_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(900);
    let c = aligned(&format!("{root}/scenes/spot04_scene.col"));
    let s = aligned(&format!("{root}/link.skm"));
    let l = aligned(&format!("{root}/actors/clips.skm"));
    let col = Col::new(bytes(&c)).unwrap();
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&l)).unwrap();
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    // On the balcony behind the ladder's top, facing it (the greeting leaves Link about here).
    let mut p = Player::new([-29, 100, 1040], i16::MIN);
    let mut cam = FollowCam::new(p.pos_units(), i16::MIN);
    let mut climbed = false;
    // OOT_RELEASE=1: the stick goes neutral once Link is down to y -78 (the journey's ladder-descent hold), instead of running on at the camera.
    let release = std::env::var("OOT_RELEASE").is_ok();
    for t in 0..ticks {
        // Forward onto the ladder (world yaw -z) until the climb starts, then the journey's stick: down, toward the camera.
        let (raw, yaw) = if climbed && release && p.pos_units()[1] <= -78 { ((128u8, 128u8), cam.input_dir_yaw) } else if climbed { ((128u8, 255u8), cam.input_dir_yaw) } else { ((128u8, 0u8), i16::MIN) };
        let _ = p.update_with_ledge(&input_of(raw), yaw, Some(&col), &skm, Some(tick));
        let climbing = p.is_climb_action();
        climbed |= climbing;
        cam.update(p.pos_units(), p.shape_yaw, p.floor(), false, Some(&col), p.camera_setting_request() | if climbing { 0x8000 } else { 0 });
        if climbed {
            let pos = p.pos_units();
            let head = [pos[0], pos[1] + 44, pos[2]];
            let e = cam.eye.map(|v| v >> 8);
            let d = (((e[0] - head[0]).pow(2) + (e[1] - head[1]).pow(2) + (e[2] - head[2]).pow(2)) as f64).sqrt() as i32;
            println!("t={t} {:?} climb={} pos={:?} yaw={} eye={:?} at={:?} eye_to_head={} dist={} eye_next={:?}", p.action, climbing, pos, p.shape_yaw, e, cam.at.map(|v| v >> 8), d, cam.dist >> 12, cam.eye_next.map(|v| v >> 8));
            let (a, n) = (cam.at.map(|v| v >> 8), cam.eye_next.map(|v| v >> 8));
            if let Some(h) = col.camera_line_test(a, n) { println!("    eye_next={n:?} hit={:?} poly={} norm={:?}", h.pos, h.poly, col.normal(h.poly)); }
        }
    }
}
