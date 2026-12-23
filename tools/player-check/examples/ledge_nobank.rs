//! A climbable wall without the ledge bank loaded: does Link ask for it (`ledge_wanted`)? `ledge_nobank x y z yaw`
use oot_player_check::{collision::Col, player::{Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn main() {
    let a: Vec<i32> = std::env::args().skip(1).map(|v| v.parse().unwrap()).collect();
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let c = aligned(&format!("{root}/{}", std::env::var("OOT_SCENE_COL").unwrap()));
    let s = aligned(&format!("{root}/link.skm"));
    let (col, skm) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap());
    let yaw = a[3] as i16;
    let cam = a.get(4).copied().map_or(yaw, |v| v as i16);
    let mut p = Player::new([a[0], a[1], a[2]], yaw);
    let mut hot = false;
    for t in 0..200 {
        let tick = LedgeTick { bank: None, bank_free: true, in_hand: false, leased: hot };
        p.update_with_ledge(&Input { stick_y: 60, ..Input::default() }, cam, Some(&col), &skm, Some(tick));
        hot = p.touching_wall || p.ledge_wanted();
        if t % 10 == 0 || p.ledge_wanted() { println!("t={t} pos={:?} wall={} wanted={} action={:?} poly={:?} words={:?}", p.pos_units(), p.touching_wall, p.ledge_wanted(), p.action, p.wall_poly, p.ledge_telemetry(0)); }
        if p.ledge_wanted() { break; }
        if t == 199 { println!("end pos={:?} poly={:?} words={:?}", p.pos_units(), p.wall_poly, p.ledge_telemetry(0)); }
    }
}
