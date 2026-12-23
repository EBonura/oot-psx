//! Deku Tree vine (wall type 2 at x -241, z 211): walk into it, climb to the top, step off, then climb down.
//! OOT_ROUTE_DATA=data OOT_LEDGE_BANK=data/actors/clips.skm (built by `make ledge-extract`)
use oot_player_check::{collision::Col, fixed, player::{Action, Input, LedgeTick, Player}, skeleton::Skm};
fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    assert_eq!(raw.len() % 4, 0);
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let c = aligned(&format!("{root}/scenes/ydan_scene.col"));
    let s = aligned(&format!("{root}/link.skm"));
    let l = aligned(&std::env::var("OOT_LEDGE_BANK").unwrap());
    let col = Col::new(bytes(&c)).unwrap();
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&l)).unwrap();
    assert!(oot_player_check::player::ledge::bank_valid(&bank, 0));
    if std::env::var("OOT_ROOTS").is_ok() {
        for clip in 6..13usize {
            let count = bank.anims()[clip].frame_count as usize;
            let roots: Vec<[i16; 3]> = (0..count).map(|f| { let a = bank.frame(clip, f).unwrap(); [a[0], a[1], a[2]] }).collect();
            println!("clip {clip}: first {:?} second {:?} last {:?}", roots[0], roots[1], roots[count - 1]);
        }
        return;
    }
    let n = col.normal(570);
    let mut yaw = fixed::atan2s(-n[2], -n[0]);
    let (cx, cz) = (-241, 211);
    let start = std::env::var("OOT_START_DIST").ok().map_or(50, |v| v.parse::<i32>().unwrap());
    let (mut x, mut z) = (cx + n[0] * start / 32767, cz + n[2] * start / 32767);
    let mut probe_y = 300;
    // OOT_FREE=poly,x,z,probe_y: stand in front of a free-climb wall poly instead of the vine.
    if let Ok(v) = std::env::var("OOT_FREE") {
        let v: Vec<i32> = v.split(',').map(|v| v.parse().unwrap()).collect();
        let n = col.normal(v[0] as u16);
        yaw = fixed::atan2s(-n[2], -n[0]);
        (x, z, probe_y) = (v[1], v[2], v[3]);
    }
    let (fy, _) = col.entity_floor(x, probe_y, z).expect("floor at the wall foot");
    println!("vine normal {n:?} yaw {yaw} start ({x},{fy},{z})");
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    let mut p = Player::new([x, fy, z], yaw);
    let mut last = p.action;
    let mut up = true;
    // OOT_MODE=down: climb to 80 units, then descend and step off at the foot. OOT_MODE=jump: let go with A at 80.
    let mode = std::env::var("OOT_MODE").unwrap_or_default();
    let mut reversed = false;
    let mut top_y = i32::MIN;
    for t in 0..2400 {
        let climbing = p.is_climb_action();
        if p.action == Action::Climb && p.pos_units()[1] >= fy + 80 { reversed = true; }
        let stick_y = if p.action == Action::Climb && reversed && mode == "down" { -60 } else if p.action == Action::Climb || p.action == Action::ClimbEnd { 60 } else if up { 60 } else { 0 };
        let a = p.action == Action::Climb && reversed && mode == "jump";
        let mut stick_x = 0;
        if mode == "side" && p.action == Action::Climb && reversed { stick_x = if (t / 60) % 2 == 0 { 60 } else { -60 }; }
        let stick_y = if mode == "side" && reversed { 0 } else { stick_y };
        p.update_with_ledge(&Input { stick_y, stick_x, a_press: a, a_held: a, ..Input::default() }, yaw, Some(&col), &skm, Some(tick));
        if mode == "side" && reversed && t % 10 == 0 { println!("SIDE t={t} {:?} anim={} f={} stick_x={stick_x}", p.pos_units(), p.anim.anim, p.anim.frame >> 12); }
        if mode == "side" && t > 600 { break; }
        if mode == "down" && reversed && p.action == Action::Idle { println!("DOWN done at {:?} t={t} on_ground={}", p.pos_units(), p.on_ground); break; }
        if mode == "jump" && reversed && p.action == Action::Fall && t % 3 == 0 { println!("JUMP t={t} {:?} speed={}", p.pos_units(), p.speed_xz); }
        if mode == "jump" && reversed && p.action == Action::Idle { println!("JUMP landed at {:?} t={t}", p.pos_units()); break; }
        top_y = top_y.max(p.pos_units()[1]);
        if p.action != last || t % 30 == 0 {
            println!("t={t} {:?} pos={:?} anim={} frame={} av2 climb={}", p.action, p.pos_units(), p.anim.anim, p.anim.frame >> 12, climbing);
            last = p.action;
        }
        if std::env::var("OOT_FREE").is_ok() && p.action == Action::Climb && t % 5 == 0 { println!("  FREE t={t} {:?} anim={} f={}", p.pos_units(), p.anim.anim, p.anim.frame >> 12); }
        if up && p.action == Action::Idle && p.pos_units()[1] > fy + 100 && !p.is_climb_action() {
            println!("TOP reached at {:?} (floor under: {:?}) after {t} ticks", p.pos_units(), p.floor());
            let q = p.pos_units();
            println!("floor probe at the top: {:?}", col.entity_floor(q[0], q[1] + 60, q[2]));
            for k in 0..60 {
                p.update_with_ledge(&Input::default(), yaw, Some(&col), &skm, Some(tick));
                if k % 10 == 0 || k == 59 { println!("  settle {k}: {:?} {:?} on_ground={}", p.action, p.pos_units(), p.on_ground); }
            }
            up = false;
            break;
        }
    }
    assert!(mode != "" || !up || top_y > fy + 100, "never got up the wall");
}
