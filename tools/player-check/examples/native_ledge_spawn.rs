//! New Game spawn -> the 60-unit forest platform: jump, catch, hang, climb with
//! the native ledge owner on the original collision. No position writes.
//! OOT_ROUTE_DATA=data OOT_LEDGE_BANK=data/actors/clips.skm [OOT_LEDGE_FREE=1 with the _free bank]
use oot_player_check::{collision::Col, player::{Action, Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    assert_eq!(raw.len() % 4, 0);
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let free = std::env::var("OOT_LEDGE_FREE").is_ok();
    let c = aligned(&format!("{root}/scenes/spot04_scene.col"));
    let s = aligned(&format!("{root}/link.skm"));
    let l = aligned(&std::env::var("OOT_LEDGE_BANK").unwrap());
    let col = Col::new(bytes(&c)).unwrap();
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&l)).unwrap();
    assert!(oot_player_check::player::ledge::bank_valid(&bank, 0));
    let with_bank = std::env::var("OOT_NO_BANK").is_err();
    let tick = LedgeTick { bank: with_bank.then_some(&bank), bank_free: free, in_hand: !free, leased: true };
    let mut p = Player::new([-60, -80, 940], 25486);
    let mut last = p.action;
    let mut seen = [false; 3];
    let mut total = 0;
    'route: for target in [[-190, 480], [-390, 110], [-350, -70], [-350, -400], [-350, -700]] {
        for _ in 0..600 {
            total += 1;
            let pos = p.pos_units();
            let (dx, dz) = (target[0] - pos[0], target[1] - pos[2]);
            if dx * dx + dz * dz <= 4 { break; }
            let d = ((dx * dx + dz * dz) as f64).sqrt();
            let mag = if d < 30.0 { 50.0 } else { 60.0 };
            let input = Input { stick_x: (-dx as f64 * mag / d) as i32, stick_y: (dz as f64 * mag / d) as i32, ..Input::default() };
            p.update_with_ledge(&input, 0, Some(&col), &skm, Some(tick));
            if p.action != last {
                println!("  t={total} {:?} -> {:?} at {:?} state={:?}", last, p.action, p.pos_units(), p.ledge_state());
                last = p.action;
            }
            match p.action { Action::LedgeJump => seen[0] = true, Action::LedgeHang => seen[1] = true, Action::LedgeClimb => seen[2] = true, _ => {} }
            if seen[2] && !p.is_ledge_action() && p.on_ground { println!("climb complete at {:?} floor={:?} draw={:?}", p.pos_units(), p.floor(), p.draw_pos_units()); break 'route; }
        }
    }
    println!("phases jump/hang/climb = {seen:?} at {:?}", p.pos_units());
    // Without the bank the same route stalls at the wall: the owner is what climbs it.
    assert!(!with_bank || seen.iter().all(|&v| v), "native ledge phases missing: {seen:?}");
    assert!(with_bank || seen.iter().all(|&v| !v), "a ledge action ran without its bank");
    if with_bank {
        assert!(p.pos_units()[1] >= 55 && !p.uses_ledge_pose() && p.draw_pos_units() == p.pos_units());
    }
}
