//! A wall of type 7 (WALL_FLAG_6, a block face) on a synthetic floor: walk into it with A held, push, pull, let go.
//! OOT_ROUTE_DATA=data OOT_LEDGE_BANK=data/actors/clips.skm
use oot_player_check::{collision::Col, player::{Action, Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(raw: &[u8]) -> Vec<u32> {
    assert_eq!(raw.len() % 4, 0);
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
/// COL v2: a floor and one wall at x = 100 facing -x, wall type 7.
fn col_blob([u,v]: [i16;2]) -> Vec<u8> {
    let verts: [[i16; 3]; 8] = [
        [-500, 0, -500], [500, 0, -500], [500, 0, 500], [-500, 0, 500],
        [100, 0, -200], [100, 0, 200], [100, 120, 200], [100, 120, -200],
    ];
    // v0, v1, v2, type, nx, ny, nz, dist
    let polys: [[i16; 8]; 4] = [
        [0, 1, 2, 0, 0, 32767, 0, 0], [0, 2, 3, 0, 0, 32767, 0, 0],
        [4, 5, 6, 1, -32767, 0, 0, 100], [4, 6, 7, 1, -32767, 0, 0, 100],
    ];
    let mut b = b"COL\x02".to_vec();
    for v in [8u16, 4, 0] { b.extend(v.to_le_bytes()); }
    b.extend(0i16.to_le_bytes()); b.extend(120i16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    for [x,y,z] in verts { for c in [u*x-v*z,y,v*x+u*z] { b.extend(c.to_le_bytes()); } }
    while b.len() % 4 != 0 { b.push(0); }
    for mut p in polys {
        p[6] = v * p[4];
        p[4] *= u;
        for c in p { b.extend(c.to_le_bytes()); }
    }
    // surface types: 0 plain, 1 wall type 7 (data0 bits 21..25)
    for d0 in [0u32, 7 << 21] { b.extend(d0.to_le_bytes()); b.extend(0u32.to_le_bytes()); }
    b.extend(0u16.to_le_bytes()); b.extend(0u16.to_le_bytes());
    b
}
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let c = aligned(&col_blob([1,0]));
    let s = aligned(&std::fs::read(format!("{root}/link.skm")).unwrap());
    let l = aligned(&std::fs::read(std::env::var("OOT_LEDGE_BANK").unwrap()).unwrap());
    let col = Col::new(bytes(&c)).expect("synthetic collision");
    for axis in [[1,0],[-1,0],[0,1],[0,-1]] {
        let blob = aligned(&col_blob(axis));
        let world = Col::new(bytes(&blob)).unwrap();
        let ray = |x| [i32::from(axis[0])*x,26,i32::from(axis[1])*x];
        for x in [80,81,86] {
            assert_eq!(world.hold_wall_line_test(ray(x),ray(x+30)).unwrap().pos, ray(100));
        }
        assert!(world.hold_wall_line_test(ray(110),ray(80)).is_none());
    }
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&l)).unwrap();
    use oot_player_check::player::ledge::{bank_valid, BANK_SLOPE, BANK_CARRY};
    // Apply the same checks as CHUNK_CLIPS and CHUNK_CLIPS_TREE.
    assert!(bank_valid(&bank, 0) || bank_valid(&bank, BANK_SLOPE | BANK_CARRY));
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    let mut p = Player::new([0, 0, 0], 16384);
    let cam = 16384;
    let mut last = p.action;
    let (mut pushed, mut pulled, mut held_ticks) = (0, 0, 0);
    let mut phase = 0;
    for t in 0..1200 {
        // phase 0: walk in holding A; 1: pushing for 60 ticks; 2: pull for 60 ticks; 3: release A.
        let (stick_y, a_held) = match phase { 0 | 1 => (60, true), 2 => (-60, true), _ => (0, false) };
        let _ev = p.update_with_ledge(&Input { stick_y, a_held, ..Input::default() }, cam, Some(&col), &skm, Some(tick));
        if let Some(req) = p.push_request() {
            // The hold uses 19 units, exactly, even when the split ratio truncates.
            assert_eq!((100 << 8) - p.pos[0], 19 << 8);
            if req.speed > 0 { pushed += 1 } else { pulled += 1 }
        }
        if p.action != last {
            println!("t={t} {:?} -> {:?} pos={:?} q8={:?}", last, p.action, p.pos_units(), p.pos);
            last = p.action;
        }
        if p.is_push_action() { held_ticks += 1; }
        if phase == 0 && p.action == Action::Push { phase = 1; held_ticks = 0; }
        if phase == 1 && held_ticks > 60 { phase = 2; held_ticks = 0; }
        if phase == 2 && p.action == Action::Pull { held_ticks = 0; }
        if phase == 2 && pulled > 20 { phase = 3; }
        if phase == 3 && !p.is_push_action() && p.action == Action::Idle { println!("released to Idle at t={t}"); break; }
    }
    println!("push requests {pushed}, pull requests {pulled}");
    assert!(pushed > 20 && pulled > 20, "the block was not pushed and pulled");
    assert_eq!(p.action, Action::Idle);
}
