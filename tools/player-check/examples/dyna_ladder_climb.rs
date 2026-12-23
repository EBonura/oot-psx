//! A ladder that is a Dyna owner's wall: room 2's fallen ladder (Bg_Ydan_Maruta type 1, 0x0051 at -1066, 560, 1066, yaw -0x2000, down 280
//! lower) as the Room owner builds it, a pool box with the ladder's wall type. Link walks into its face from the floor at its foot (y 280),
//! grabs it, climbs and steps off over the top onto the ledge behind it (y 400). Panics on a failed check.
//! OOT_ROUTE_DATA=data OOT_LEDGE_BANK=data/actors/clips.skm cargo run --release --example dyna_ladder_climb
use oot_player_check::{
    actor_owner::ActorOwner,
    collision::{Col, SurfaceType},
    dyna_owners::{CollisionSet, Geometry, Owners, Slot as OwnerSlot, CAPACITY},
    dyna_pool::{self, BoxSpec},
    fixed,
    player::{Action, Input, LedgeTick, Player},
    skeleton::Skm,
};

fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    raw.chunks(4).map(|c| { let mut w = [0u8; 4]; w[..c.len()].copy_from_slice(c); u32::from_le_bytes(w) }).collect()
}
fn bytes(words: &[u32]) -> &[u8] {
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
}

fn main() {
    let (Ok(root), Ok(bank_path)) = (std::env::var("OOT_ROUTE_DATA"), std::env::var("OOT_LEDGE_BANK")) else {
        println!("dyna_ladder_climb: OOT_ROUTE_DATA / OOT_LEDGE_BANK not set, skipped");
        return;
    };
    let c = aligned(&format!("{root}/scenes/ydan_scene.col"));
    let s = aligned(&format!("{root}/link.skm"));
    let l = aligned(&bank_path);
    let col = Col::new(bytes(&c)).unwrap();
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&l)).unwrap();

    // room_actors.rs: the box is the face (LADDER_HALF 10 x 68 x 1) one unit behind the actor, standing on it, turned with it.
    let ladder_wall = SurfaceType { data0: 0x0040_0000, data1: 0x7ca };
    let yaw: i16 = -0x2000;
    let pos = [-1066, 280, 1066];
    let back = [pos[0] - (fixed::sin(yaw) >> 12), pos[1] + 68, pos[2] - (fixed::cos(yaw) >> 12)];
    dyna_pool::attach(Box::leak(vec![0u32; dyna_pool::IMAGE_WORDS].into_boxed_slice()));
    let mut slots = [OwnerSlot::EMPTY; CAPACITY];
    let mut owners = Owners::new(&mut slots, 0);
    let actor = ActorOwner { profile: 0x51, slot: 0, generation: 1 };
    let slot = dyna_pool::claim(&mut owners, actor, false).expect("a pool slot");
    assert!(dyna_pool::set_box(slot, BoxSpec { half: [10, 68, 1], inset: 0, flat: SurfaceType::NONE, side: ladder_wall, yaw }));
    assert!(dyna_pool::move_to(&mut owners, slot, back));
    let none: &[Geometry<'_, '_>] = &[];

    // 40 units out along the ladder's facing, on the floor at its foot, facing it.
    let face = yaw.wrapping_add(i16::MIN);
    let start = [pos[0] + 40 * fixed::sin(yaw) / 4096, 0, pos[2] + 40 * fixed::cos(yaw) / 4096];
    let (fy, _) = col.entity_floor(start[0], 300, start[2]).expect("floor at the ladder's foot");
    println!("start ({},{fy},{}) facing {face}", start[0], start[2]);
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    let mut p = Player::new([start[0], fy, start[2]], face);
    let (mut grabbed, mut top) = (false, i32::MIN);
    let mut last = p.action;
    {
        let set = CollisionSet::new(&owners, none).expect("the ladder's box is a complete loan");
        for t in 0..1500 {
            let input = Input { stick_y: 60, ..Input::default() };
            p.update_tick_focus_background(&input, face, Some(&col), &skm, None, None, None, Some(&set), None, Some(tick));
            grabbed |= p.action == Action::Climb;
            top = top.max(p.pos_units()[1]);
            if p.action != last {
                println!("t={t} {:?} pos={:?}", p.action, p.pos_units());
                last = p.action;
            }
            if grabbed && !p.is_climb_action() && p.on_ground {
                break;
            }
        }
    }
    assert!(grabbed, "Link never grabbed the ladder's box");
    let end = p.pos_units();
    assert!(end[1] >= 395, "Link did not get off over the top onto the ledge behind the ladder: {end:?} (highest {top})");
    dyna_pool::release_all(&mut owners);
    println!("dyna_ladder_climb: ok, off at {end:?}");
}
