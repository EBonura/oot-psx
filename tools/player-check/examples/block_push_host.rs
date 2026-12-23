//! A pool box with the push wall type on the real Deku Tree scene collision: Link walks east into it on room 3's west ring with A held and the stick
//! forward, as journey-deku-block-push does. Prints the action changes. `OOT_ROUTE_DATA=data OOT_LEDGE_BANK=data/actors/clips.skm OOT_COL=<ydan_scene.col>`
use oot_player_check::{
    actor_owner::ActorOwner,
    collision::{Col, SurfaceType},
    dyna_owners::{CollisionSet, Geometry, Owners, Slot as OwnerSlot, CAPACITY},
    dyna_pool::{self, BoxSpec, WALL_PUSH},
    player::{Action, Input, LedgeTick, Player},
    skeleton::Skm,
    transitions::Trn,
};
fn aligned(raw: &[u8]) -> Vec<u32> {
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let c = aligned(&std::fs::read(std::env::var("OOT_COL").unwrap()).unwrap());
    let s = aligned(&std::fs::read(format!("{root}/link.skm")).unwrap());
    let l = aligned(&std::fs::read(std::env::var("OOT_LEDGE_BANK").unwrap()).unwrap());
    let col = Col::new(bytes(&c)).unwrap();
    let skm = Skm::new(bytes(&s)).unwrap();
    let bank = Skm::new(bytes(&l)).unwrap();
    dyna_pool::attach(Box::leak(vec![0u32; dyna_pool::IMAGE_WORDS].into_boxed_slice()));
    let mut slots = [OwnerSlot::EMPTY; CAPACITY];
    let mut owners = Owners::new(&mut slots, 0);
    let slot = dyna_pool::claim(&mut owners, ActorOwner { profile: 0xff, slot: 0, generation: 1 }, false).unwrap();
    assert!(dyna_pool::set_box(slot, BoxSpec { half: [30, 30, 30], inset: 0, flat: SurfaceType::NONE, side: WALL_PUSH, yaw: 0 }));
    dyna_pool::move_to(&mut owners, slot, [-605, -820 + 30, -290]);
    let none: &[Geometry<'_, '_>] = &[];
    let tick = LedgeTick { bank: Some(&bank), bank_free: false, in_hand: true, leased: true };
    let mut p = Player::new([-665, -820, -290], 16384);
    let mut last = p.action;
    for t in 0..200 {
        let set = CollisionSet::new(&owners, none).unwrap();
        p.update_tick_focus_background(&Input { stick_y: 60, a_held: true, ..Input::default() }, 16384, Some(&col), &skm, None, None, None, Some(&set), None, Some(tick));
        if t < 24 {
            println!("t={t} {:?} pos={:?} wall={} y={}", p.action, p.pos_units(), p.background_wall.is_some(), p.pos_units()[1]);
        }
        if p.action != last || t % 20 == 0 {
            println!("t={t} {:?} pos={:?} push={:?}", p.action, p.pos_units(), p.push_request().is_some());
            last = p.action;
        }
    }
    assert_eq!(p.action, Action::Push);
    assert!(p.push_request().is_some());

    // The actor advances by 6, then leaves the 30-unit hand probe.
    // A successful grab must follow the first move and release on the second.
    for (cx, expected) in [(-599, Action::Push), (-560, Action::PushEnd)] {
        assert!(dyna_pool::move_to(&mut owners, slot, [cx, -790, -290]));
        let set = CollisionSet::new(&owners, none).unwrap();
        let input = Input { stick_y: 60, a_held: true, ..Input::default() };
        p.update_tick_focus_background(&input, 16384, Some(&col), &skm, None, None, None, Some(&set), None, Some(tick));
        assert_eq!(p.action, expected);
        if expected == Action::Push {
            assert!((cx - 30 - p.pos_units()[0] - 19).abs() <= 1);
            assert!(p.push_request().unwrap().wall.is_some());
        } else {
            assert!(p.push_request().is_none());
        }
    }

    // Room 3 after two pushes. The ten-unit step behind Link intersects a
    // floor-level ray, but does not reach the pull line at y + 26.
    assert!(dyna_pool::move_to(&mut owners, slot, [-565, -790, -290]));
    let mut back = Player::new([-625, -820, -290], 16384);
    let set = CollisionSet::new(&owners, none).unwrap();
    for t in 0..48 {
        let input = Input { stick_y: if t < 38 { 60 } else { -60 }, a_held: true, ..Input::default() };
        back.update_tick_focus_background(&input, 16384, Some(&col), &skm, None, None, None, Some(&set), None, Some(tick));
    }
    assert_eq!(back.action, Action::Pull);
    assert_eq!(back.pos_units()[0], -614);
    assert!(back.push_request().is_some_and(|req| req.speed < 0), "pull past the low ring step");

    // Room 5 after six pushes north. Running against the block alone must not climb it.
    assert!(dyna_pool::move_to(&mut owners, slot, [-1365, -850, 1080]));
    let mut p = Player::new([-1372, -880, 1125], i16::MIN);
    let set = CollisionSet::new(&owners, none).unwrap();
    for t in 0..100 {
        let input = Input { stick_y: 60, a_press: t == 16, a_held: t == 16, ..Input::default() };
        p.update_tick_focus_background(&input, i16::MIN, Some(&col), &skm, None, None, None, Some(&set), None, Some(tick));
        if t < 16 {
            assert_eq!(p.pos_units()[1], -880);
        }
        if p.action != last {
            println!("room 5 t={t} {:?} pos={:?}", p.action, p.pos_units());
            last = p.action;
        }
        if p.action == Action::Run && p.on_ground && p.pos_units()[1] == -820 && p.background_floor.is_some() {
            println!("stood on the block at t={t} {:?}", p.pos_units());
            break;
        }
    }
    assert_eq!(p.pos_units()[1], -820);
    assert!(p.action == Action::Run && p.on_ground && p.background_floor.is_some());

    // Keep the same player and block. With the camera still pointing north,
    // step across the top and turn west. The scene ledge requires no A press.
    let trn = aligned(&std::fs::read(format!("{root}/scenes/ydan_scene.trn")).unwrap());
    let transitions = Trn::new(bytes(&trn)).unwrap();
    let door = transitions.entries().iter()
        .find(|d| d.id == 0x2e && d.front_room == 5 && d.back_room == 6)
        .expect("west shutter from room 5 to room 6");
    assert_eq!((door.pos_y, door.rot_y), (-760, -0x4000));
    let mut climbed = false;
    let mut reached = false;
    for t in 0..100 {
        let input = if t < 4 {
            Input { stick_y: 60, ..Input::default() }
        } else {
            Input { stick_x: -60, ..Input::default() }
        };
        p.update_tick_focus_background(
            &input, i16::MIN, Some(&col), &skm, None, None, None, Some(&set), None, Some(tick),
        );
        climbed |= p.action == Action::LedgeClimb;
        let [x, y, z] = p.pos_units();
        // Door::facing on the room 5 side of this west-facing shutter.
        // Require the actual static floor and a running player, not a hanging pose.
        if (1..50).contains(&(x - i32::from(door.pos_x)))
            && (z - i32::from(door.pos_z)).abs() <= 20
            && y == i32::from(door.pos_y) && p.shape_yaw == door.rot_y
            && p.action == Action::Run && p.on_ground && p.background_floor.is_none()
        {
            assert_eq!(col.entity_floor(x, y + 1, z), Some((y, p.floor_poly.unwrap())));
            println!("stood on the west door ledge at t={t} {:?}", p.pos_units());
            reached = true;
            break;
        }
    }
    assert!(climbed && reached, "failed to reach the west door at {:?}", p.pos_units());

    // At the west corner of a 45-degree box the sphere resolves one face,
    // then the interaction ray crosses the adjacent face. Preserve the owner
    // and push-out position but use the ray's polygon for ledge classification.
    assert!(dyna_pool::set_box(slot, BoxSpec {
        half: [30; 3], inset: 0, flat: SurfaceType::NONE, side: WALL_PUSH, yaw: 0x2000,
    }));
    let set = CollisionSet::new(&owners, none).unwrap();
    let mut corner = Player::new([-1419, -880, 1080], 0x4c00);
    corner.update_tick_focus_background(
        &Input::default(), 0x4c00, Some(&col), &skm, None, None, None, Some(&set), None, Some(tick),
    );
    // The sphere is resolved after gravity, before the floor snaps Link back up.
    let at = [-1419, -882, 1080];
    let mut expected = set.walls(at.map(|v| v << 8), at, 14, 26).unwrap().1.unwrap();
    let geo = set.geometry_for(expected.handle, expected.actor).unwrap();
    let [x, y, z] = corner.pos_units();
    let [ox, oy, oz] = geo.origin;
    let start = [x - ox, y + 18 - oy, z - oz];
    // The 24-unit interaction ray at yaw 0x4c00 advances 22 X and -7 Z.
    let end = [start[0] + 22, start[1], start[2] - 7];
    let ray = geo.collision.entity_wall_line_test(start, end).unwrap();
    assert_ne!(geo.collision.normal(expected.poly), geo.collision.normal(ray.poly));
    expected.poly = ray.poly;
    dyna_pool::release_all(&mut owners);
    assert_eq!(corner.wall_poly, None);
    assert_eq!(corner.background_wall, Some(expected));
}
