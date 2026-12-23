//! Where does Link climb? Scan a region of a scene's collision: from every grid point with floor, run Link forward at 8 headings and print the
//! first ledge or climb action each reaches. `OOT_ROUTE_DATA=data OOT_SCENE_COL=scenes/ydan_scene.col OOT_LEDGE_BANK=data/actors/clips.skm
//! ledge_scan x0 x1 z0 z1 step`
use oot_player_check::{collision::Col, player::{Action, Input, LedgeTick, Player}, skeleton::Skm};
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
    let l = aligned(&std::env::var("OOT_LEDGE_BANK").unwrap());
    let (col, skm, bank) = (Col::new(bytes(&c)).unwrap(), Skm::new(bytes(&s)).unwrap(), Skm::new(bytes(&l)).unwrap());
    let tick = LedgeTick { bank: Some(&bank), bank_free: std::env::var("OOT_FREE").is_ok(), in_hand: std::env::var("OOT_FREE").is_err(), leased: true };
    let (x0, x1, z0, z1, step) = (a[0], a[1], a[2], a[3], a[4]);
    let y_min: i32 = std::env::var("OOT_Y_MIN").ok().map_or(-5000, |v| v.parse().unwrap());
    let y_max: i32 = std::env::var("OOT_Y_MAX").ok().map_or(5000, |v| v.parse().unwrap());
    let mut x = x0;
    while x <= x1 {
        let mut z = z0;
        while z <= z1 {
            if let Some(y) = col.floor_y(x, z, y_max).filter(|y| (y_min..=y_max).contains(y)) {
                for k in 0..8 {
                    let yaw = (k * 8192) as i16;
                    let mut p = Player::new([x, y, z], yaw);
                    let mut hit = None;
                    for t in 0..120 {
                        p.update_with_ledge(&Input { stick_y: 60, ..Input::default() }, yaw, Some(&col), &skm, Some(tick));
                        if matches!(p.action, Action::LedgeStep | Action::LedgeJump | Action::LedgeHang | Action::LedgeClimb | Action::Climb | Action::ClimbEnd) {
                            hit = Some((t, p.action, p.pos_units()));
                            break;
                        }
                    }
                    if let Some((t, action, pos)) = hit { println!("start ({x},{y},{z}) yaw {yaw} -> {action:?} at t={t} pos={pos:?}"); }
                }
            }
            z += step;
        }
        x += step;
    }
}
