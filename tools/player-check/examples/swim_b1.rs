//! Deku Tree B1 pool (water box 0, surface -895, room 3): fall in, tread water, swim to the north shore and climb out.
//! OOT_ROUTE_DATA=data
use oot_player_check::{collision::Col, fixed, player::{Action, Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let c = aligned(&format!("{root}/scenes/ydan_scene.col"));
    let s = aligned(&format!("{root}/link.skm"));
    let w = aligned(&format!("{root}/actors/clips.skm"));
    let col = Col::new(bytes(&c)).unwrap();
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&w)).unwrap();
    assert!(oot_player_check::player::ledge::bank_valid(&bank, 0));
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    let mut p = Player::new([0, -500, 0], 0);
    p.water_room = 3;
    let target = (68, 100);
    let mut last = p.action;
    for t in 0..900 {
        let pos = p.pos_units();
        let go = t > 60;
        let yaw = fixed::yaw_of(target.0 - pos[0], target.1 - pos[2]);
        let stick_y = if go { 60 } else { 0 };
        p.update_with_ledge(&Input { stick_y, ..Input::default() }, yaw, Some(&col), &skm, Some(tick));
        if p.action != last || t % 15 == 0 {
            println!("t={t} {:?} pos={:?} yaw={} speed={} anim={} f={} ground={}", p.action, p.pos_units(), p.shape_yaw, p.speed_xz, p.anim.anim, p.anim.frame >> 12, p.on_ground);
            last = p.action;
        }
        if t > 120 && p.action == Action::Idle && p.on_ground && p.pos_units()[1] > -890 { println!("OUT at {:?} t={t}", p.pos_units()); break; }
    }
}
