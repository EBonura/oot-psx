//! Geometry probe: run Link forward from a start toward a heading and print ledge events.
//! OOT_ROUTE_DATA=data OOT_LEDGE_BANK=... ledge_probe x y z yaw_u16 [ticks]
use oot_player_check::{collision::Col, player::{Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn main() {
    let a: Vec<i32> = std::env::args().skip(1).map(|v| v.parse().unwrap()).collect();
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let c = aligned(&format!("{root}/scenes/spot04_scene.col"));
    let s = aligned(&format!("{root}/link.skm"));
    let l = aligned(&std::env::var("OOT_LEDGE_BANK").unwrap());
    let (col, skm, bank) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap(), Skm::new(bytes(&l)).unwrap());
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    let yaw = a[3] as u16 as i16;
    let mut p = Player::new([a[0], a[1], a[2]], yaw);
    let mut last = p.action;
    // Optional waypoints (x,z;x,z): steer toward each, then continue straight at the heading.
    if let Ok(w) = std::env::var("OOT_WAYPOINTS") {
        for target in w.split(';') {
            let t: Vec<i32> = target.split(',').map(|v| v.parse().unwrap()).collect();
            for _ in 0..600 {
                let pos = p.pos_units();
                let (dx, dz) = (t[0] - pos[0], t[1] - pos[2]);
                if dx * dx + dz * dz <= 36 { break; }
                let d = ((dx * dx + dz * dz) as f64).sqrt();
                let input = Input { stick_x: (-dx as f64 * 60.0 / d) as i32, stick_y: (dz as f64 * 60.0 / d) as i32, ..Input::default() };
                p.update_with_ledge(&input, 0, Some(&col), &skm, Some(tick));
                if p.action != last { println!("  {:?} -> {:?} at {:?}", last, p.action, p.pos_units()); last = p.action; }
            }
            println!("waypoint {t:?} -> {:?}", p.pos_units());
        }
    }
    // OOT_STICK_TICKS=n holds forward for n ticks, then neutral (default: forward throughout).
    let hold: i32 = std::env::var("OOT_STICK_TICKS").ok().map_or(i32::MAX, |v| v.parse().unwrap());
    let cam: i16 = std::env::var("OOT_CAM_YAW").ok().map_or(yaw, |v| v.parse::<i32>().unwrap() as i16);
    let with_bank = std::env::var("OOT_NO_BANK").is_err();
    let tick = LedgeTick { bank: with_bank.then_some(&bank), ..tick };
    for t in 0..a.get(4).copied().unwrap_or(300) {
        let stick_y = if t < hold { 60 } else { 0 };
        p.update_with_ledge(&Input { stick_y, ..Input::default() }, cam, Some(&col), &skm, Some(tick));
        if std::env::var("OOT_PRINT_WALL").is_ok() && t % 40 == 0 { println!("t={t} touching_wall={} wanted={}", p.touching_wall, p.ledge_wanted()); }
        if p.action != last || t % 20 == 0 {
            println!("t={t} {:?} pos={:?} ledge={:?}", p.action, p.pos_units(), p.ledge_state());
            last = p.action;
        }
    }
}
