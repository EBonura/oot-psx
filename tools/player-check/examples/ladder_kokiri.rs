//! Kokiri Forest ladder (spot04 wall type 2 at x -29, z 1004; type 3 top edge at z 1008).
//! OOT_ROUTE_DATA=data OOT_MODE=up|down
use oot_player_check::{collision::Col, fixed, player::{Action, Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let mode = std::env::var("OOT_MODE").unwrap_or("up".into());
    let c = aligned(&format!("{root}/scenes/spot04_scene.col"));
    let s = aligned(&format!("{root}/link.skm"));
    let l = aligned(&format!("{root}/actors/{}", std::env::var("OOT_BANK").unwrap_or("clips.skm".into())));
    let col = Col::new(bytes(&c)).unwrap();
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&l)).unwrap();
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    let (mut p, yaw) = if mode == "up" { (Player::new([-29, -80, 960], 0), 0i16) } else { (Player::new([-29, 100, 1040], i16::MIN), i16::MIN) };
    let mut last = p.action;
    for t in 0..1500 {
        // up: stick forward all the time; down: forward until the climb starts, then back.
        let stick_y = if mode == "up" { 60 } else if p.action == Action::Climb || p.action == Action::ClimbEnd { -60 } else { 60 };
        p.update_with_ledge(&Input { stick_y, ..Input::default() }, yaw, Some(&col), &skm, Some(tick));
        if t == 60 { println!("LEDGE {:?} climbing {}", p.ledge_state(), p.is_climb_action()); }
        if p.action != last || t % 20 == 0 {
            println!("t={t} {:?} pos={:?} yaw={} anim={} frame={} ground={}", p.action, p.pos_units(), p.shape_yaw, p.anim.anim, p.anim.frame >> 12, p.on_ground);
            last = p.action;
        }
        if t > 100 && p.action == Action::Idle && !p.is_climb_action() && mode == "down" && p.pos_units()[1] < -50 { println!("DOWN done at {:?} t={t}", p.pos_units()); break; }
    }
    let _ = fixed::ONE;
}
