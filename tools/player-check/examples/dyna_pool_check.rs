//! Host check of `dyna_pool` (generated Dyna boxes): floors on a box's top, walls on its sides, several boxes at once, a disabled one,
//! the carry transform and the release. `cargo run --release --example dyna_pool_check` (panics on a failed check).
use oot_player_check::{
    actor_owner::ActorOwner,
    collision::SurfaceType,
    dyna_owners::{CollisionSet, Geometry, Owners, Slot as OwnerSlot, CAPACITY},
    dyna_pool::{self, BoxSpec, WALL_PUSH},
};

const ACTOR: ActorOwner = ActorOwner { profile: 0x12a, slot: 0, generation: 1 };

fn spec() -> BoxSpec {
    BoxSpec { half: [20, 9, 20], inset: 0, flat: SurfaceType::NONE, side: WALL_PUSH, yaw: 0 }
}

fn main() {
    dyna_pool::attach(Box::leak(vec![0u32; dyna_pool::IMAGE_WORDS].into_boxed_slice()));
    let none: &[Geometry<'_, '_>] = &[];
    // One box: a floor at its top, a wall with the push type on its side, moved by its origin.
    {
        let mut slots = [OwnerSlot::EMPTY; CAPACITY];
        let mut owners = Owners::new(&mut slots, 0);
        let slot = dyna_pool::claim(&mut owners, ACTOR, true).expect("a free slot");
        assert!(dyna_pool::set_box(slot, spec()));
        assert!(dyna_pool::move_to(&mut owners, slot, [100, -845, 50]));
        {
            let set = CollisionSet::new(&owners, none).expect("the pool's box is a complete loan");
            let hit = set.floor([100, -800, 50], None).unwrap().expect("a floor on the box");
            assert_eq!(hit.y, -845 + 9, "the top of the box");
            assert_eq!(hit.actor, ACTOR);
            assert!(set.floor([160, -800, 50], None).unwrap().is_none(), "no floor beside it");
            let (out, wall) = set.walls([85, -845, 50].map(|v| v << 8), [60, -845, 50], 15, 5).unwrap();
            let out = out.map(|v| v >> 8);
            let wall = wall.expect("a wall hit on the west side");
            assert!(out[0] <= 66, "pushed back out of the box: {out:?}");
            let geometry = set.geometry_for(wall.handle, wall.actor).unwrap();
            assert_eq!(geometry.collision.surface(wall.poly).wall_type(), 7, "the side is a push wall");
        }
        assert!(dyna_pool::move_to(&mut owners, slot, [100, -800, 50]));
        {
            let set = CollisionSet::new(&owners, none).unwrap();
            assert_eq!(set.floor([100, -700, 50], None).unwrap().unwrap().y, -800 + 9, "the floor moved with the origin");
        }
        dyna_pool::release_all(&mut owners);
        assert_eq!(dyna_pool::used(), 0);
        assert!(dyna_pool::views().is_empty());
        assert!(CollisionSet::new(&owners, none).is_ok());
    }
    // A box turned 45 degrees (Obj_Lift at yaw -0x2000): its top covers the turned square and its sides stop Link along the turned faces.
    {
        let mut slots = [OwnerSlot::EMPTY; CAPACITY];
        let mut owners = Owners::new(&mut slots, 0);
        let slot = dyna_pool::claim(&mut owners, ACTOR, true).unwrap();
        assert!(dyna_pool::set_box(slot, BoxSpec { half: [60, 18, 60], yaw: -0x2000, ..spec() }));
        dyna_pool::move_to(&mut owners, slot, [0, 0, 0]);
        let set = CollisionSet::new(&owners, none).unwrap();
        // A corner of the turned square lies on an axis, 60 * sqrt(2) = 84 out; the unturned corner (55, 55) is outside it.
        assert_eq!(set.floor([80, 50, 0], None).unwrap().expect("the turned corner on +x").y, 18);
        assert_eq!(set.floor([0, 50, -80], None).unwrap().expect("the turned corner on -z").y, 18);
        assert!(set.floor([55, 50, 55], None).unwrap().is_none(), "the unturned corner is off the box");
        // Walking at the face whose normal is (sin, cos) of -0x2000 turned: (-0.707, 0.707) from the centre outwards.
        let (out, wall) = set.walls([-40, 0, 40].map(|v| v << 8), [-46, 0, 46], 15, 5).unwrap();
            let out = out.map(|v| v >> 8);
        assert!(wall.is_some(), "the turned face stops Link");
        assert!(out[0] <= -51 && out[2] >= 51, "pushed out along the turned normal: {out:?}");
        drop(set);
        dyna_pool::release_all(&mut owners);
    }
    // A frustum (the switch plate: 24 at the foot, 10 at the top, 18 high): its sloping sides are floors Link can walk up.
    {
        let mut slots = [OwnerSlot::EMPTY; CAPACITY];
        let mut owners = Owners::new(&mut slots, 0);
        let slot = dyna_pool::claim(&mut owners, ACTOR, false).unwrap();
        let plate = BoxSpec { half: [24, 9, 24], inset: 14, flat: SurfaceType::NONE, side: SurfaceType::NONE, yaw: 0 };
        assert!(dyna_pool::set_box(slot, plate));
        dyna_pool::move_to(&mut owners, slot, [0, -845, 0]);
        {
            let set = CollisionSet::new(&owners, none).unwrap();
            assert_eq!(set.floor([0, -800, 0], None).unwrap().unwrap().y, -845 + 9, "the flat top");
            let slope = set.floor([17, -800, 0], None).unwrap().expect("the slope is a floor").y;
            assert!(slope > -845 - 9 + 1 && slope < -845 + 9, "the slope height {slope} is between the foot and the top");
            assert!(set.floor([30, -800, 0], None).unwrap().is_none(), "nothing beyond the foot");
        }
        dyna_pool::release_all(&mut owners);
    }
    // Several boxes: the higher top wins; a disabled box is ignored.
    {
        let mut slots = [OwnerSlot::EMPTY; CAPACITY];
        let mut owners = Owners::new(&mut slots, 0);
        let a = dyna_pool::claim(&mut owners, ACTOR, false).unwrap();
        let b = dyna_pool::claim(&mut owners, ActorOwner { slot: 1, ..ACTOR }, true).unwrap();
        assert!(dyna_pool::set_box(a, spec()) && dyna_pool::set_box(b, spec()));
        dyna_pool::move_to(&mut owners, a, [0, -880, 0]);
        dyna_pool::move_to(&mut owners, b, [0, -860, 0]);
        {
            let set = CollisionSet::new(&owners, none).unwrap();
            assert_eq!(set.floor([0, -800, 0], None).unwrap().unwrap().y, -860 + 9);
        }
        dyna_pool::set_enabled(&mut owners, b, false);
        {
            let set = CollisionSet::new(&owners, none).unwrap();
            assert_eq!(set.floor([0, -800, 0], None).unwrap().unwrap().y, -880 + 9, "a disabled box does not collide");
        }
        dyna_pool::release_all(&mut owners);
    }
    // A full pool refuses; a zero half extent is rejected.
    {
        let mut slots = [OwnerSlot::EMPTY; CAPACITY];
        let mut owners = Owners::new(&mut slots, 0);
        let mut claimed = 0;
        for k in 0..=dyna_pool::SLOTS as u8 {
            if dyna_pool::claim(&mut owners, ActorOwner { slot: k, ..ACTOR }, false).is_some() {
                claimed += 1;
            }
        }
        assert_eq!(claimed, dyna_pool::SLOTS);
        assert!(!dyna_pool::set_box(dyna_pool::Slot(0), BoxSpec { half: [0, 9, 20], ..spec() }));
        dyna_pool::release_all(&mut owners);
    }
    // A chest's solid from its own cooked COL (gTreasureChestCol, `OOT_BOX_COL`): the big chest at 0.01, turned like the lobby's Map chest.
    if let Ok(path) = std::env::var("OOT_BOX_COL") {
        let bytes = std::fs::read(path).expect("chest COL");
        let words: Vec<u32> = bytes.chunks(4).map(|c| { let mut w = [0u8; 4]; w[..c.len()].copy_from_slice(c); u32::from_le_bytes(w) }).collect();
        let col_bytes: &'static [u8] = unsafe { std::slice::from_raw_parts(Box::leak(words.into_boxed_slice()).as_ptr().cast::<u8>(), bytes.len()) };
        let col = oot_player_check::collision::Col::new_dynamic(col_bytes).expect("COL");
        let (box_spec, centre) = dyna_pool::box_of(&col, 100, 0).expect("an 8 vertex box");
        assert_eq!(box_spec.half, [25, 22, 20], "x 2525, y 2..4475, z -1942..1962 at 0.01");
        assert_eq!(centre, 22);
        assert_eq!(box_spec.side.wall_type(), 1, "the sides have no ledge grab (WALL_TYPE 1)");
        assert_eq!(box_spec.flat.wall_type(), 0);
        let (turned, _) = dyna_pool::box_of(&col, 100, 8374).unwrap();
        let mut slots = [OwnerSlot::EMPTY; CAPACITY];
        let mut owners = Owners::new(&mut slots, 0);
        let slot = dyna_pool::claim(&mut owners, ACTOR, false).unwrap();
        assert!(dyna_pool::set_box(slot, turned));
        assert!(dyna_pool::move_to(&mut owners, slot, [333, 360 + 22, 253]));
        {
            let set = CollisionSet::new(&owners, none).unwrap();
            assert_eq!(set.floor([333, 500, 253], None).unwrap().unwrap().y, 360 + 44, "the lid's top");
            // 38 units in front along the chest's facing, Link walking in is stopped by its front.
            let (s, c) = (oot_player_check::fixed::sin(8374), oot_player_check::fixed::cos(8374));
            let front = |d: i32| [333 + d * s / 4096, 370, 253 + d * c / 4096];
            let (out, wall) = set.walls(front(38).map(|v| v << 8), front(10), 15, 5).unwrap();
            let out = out.map(|v| v >> 8);
            assert!(wall.is_some(), "the chest's front is a wall");
            let d = ((out[0] - 333).pow(2) + (out[2] - 253).pow(2)) as f64;
            assert!(d.sqrt() >= 30.0, "kept out of the chest: {out:?}");
        }
        dyna_pool::release_all(&mut owners);
    }
    for seed in [0u32, 1, 2, 0x1234_5678, 0x7f_ffff, u32::MAX] {
        collapsing_lift(seed);
    }
    println!("dyna_pool: ok");
}

// Room 2, placement 8. Check a second box while the lift alternates between
// world-space and local geometry, then verify the room can reuse its slot.
fn collapsing_lift(mut seed: u32) {
    use oot_player_check::room_actors::Lift;
    let mut slots = [OwnerSlot::EMPTY; CAPACITY];
    let mut owners = Owners::new(&mut slots, 0);
    let mut lift = Lift {
        live: true, flag: 0x14, delay: 0, phase: 1, timer: 20, yaw: -8192,
        home: [-1188, 390, 1190], pos: [-1188 << 8, 390 << 8, 1190 << 8],
        vel: 0, shake: [0; 3], request: 1,
    };
    let initial: [i16; 3] = core::array::from_fn(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (((seed & 0x7f_ffff) as f32 / 8388608.0) * 65535.5) as i32 as i16
    });
    let shape = BoxSpec { half: [60, 18, 60], yaw: lift.yaw, ..spec() };
    dyna_pool::request(0, spec(), [0; 3], false);
    let mut standing = [-1138 * 256, 408 * 256, 1190 * 256];
    let mut moved = false;
    for tick in 0..=20 {
        lift.timer = 20 - tick;
        if tick == 20 {
            lift.phase = 2;
            lift.pos = lift.home.map(|v| v << 8);
        } else if tick > 0 {
            lift.shake = core::array::from_fn(|i| {
                initial[i].wrapping_add(tick.wrapping_mul(if i == 0 { 10000 } else { 18000 }))
            });
            lift.update_shake_position();
        }
        dyna_pool::request(1, shape, lift.pos.map(|v| v >> 8), true);
        dyna_pool::serve_requests(&mut owners, lift.collision_pose());
        let set = CollisionSet::new(&owners, &[]).unwrap();
        assert_eq!(set.floor([0, 100, 0], None).unwrap().unwrap().y, 9);
        let hit = set.floor([-1188, 500, 1190], None).unwrap().unwrap();
        assert_eq!(hit.actor.slot, 1);
        let view = set.geometry_for(hit.handle, hit.actor).unwrap();
        if tick == 0 || tick == 20 {
            assert_eq!(view.origin, lift.home);
            assert_eq!(hit.y, 408);
        } else {
            assert_eq!(view.origin, [0; 3]);
            let verts = view.collision.vertices();
            check_lift_vertices(verts, lift.shake);
            assert!(verts[2].y != verts[7].y || verts[3].y != verts[6].y);
            assert!((405..=410).contains(&hit.y));
        }
        if tick != 0 {
            standing = set.carry(hit, standing).unwrap();
            moved |= (standing[1] - lift.pos[1] - 18 * 256).abs() > 256;
            assert!((standing[0] + 1138 * 256).abs() < 6 * 256);
            assert!((standing[2] - 1190 * 256).abs() < 6 * 256);
        }
    }
    assert!(moved, "the tilt carries an off-centre rider vertically");
    dyna_pool::retire_request(1);
    dyna_pool::serve_requests(&mut owners, None);
    assert_eq!(dyna_pool::used(), 1);
    assert!(CollisionSet::new(&owners, &[]).unwrap().floor([-1188, 500, 1190], None).unwrap().is_none());
    dyna_pool::request(1, spec(), [100, 0, 0], false);
    dyna_pool::serve_requests(&mut owners, None);
    assert_eq!(CollisionSet::new(&owners, &[]).unwrap().floor([100, 50, 0], None).unwrap().unwrap().y, 9);
    dyna_pool::release_all(&mut owners);
}

#[path = "../../../game/src/karebaba_sin.rs"]
mod native;

// Independent float reference for SkinMatrix_SetTranslateRotateYXZScale
// followed by BgCheck_Vec3fToVec3s. The guest interpolates Q12 sines.
fn check_lift_vertices(verts: &[oot_player_check::collision::Vertex], phase: [i16; 3]) {
    let sin = |a| f32::from(native::sin_raw(a)) / 32767.0;
    let cos = |a: i16| sin(a.wrapping_add(0x4000));
    let pitch = (sin(phase[0]) * 300.0) as i16;
    let roll = (cos(phase[0]) * 300.0) as i16;
    let yaw = -8192;
    for (i, v) in verts.iter().enumerate() {
        let x = if i & 1 == 0 { -60.0 } else { 60.0 };
        let y = if i & 2 == 0 { -18.0 } else { 18.0 };
        let z = if i & 4 == 0 { -60.0 } else { 60.0 };
        let (x, y) = (x * cos(roll) - y * sin(roll), x * sin(roll) + y * cos(roll));
        let (y, z) = (y * cos(pitch) - z * sin(pitch), y * sin(pitch) + z * cos(pitch));
        let expected = [
            -1188.0 + 3.0 * sin(phase[2]) + x * cos(yaw) + z * sin(yaw),
            390.0 + sin(phase[1]) + y,
            1190.0 + 3.0 * cos(phase[2]) + z * cos(yaw) - x * sin(yaw),
        ];
        for (got, want) in [v.x, v.y, v.z].into_iter().zip(expected) {
            assert!((got - want as i16).abs() <= 1, "vertex {i} at {phase:?}: {got} vs {want}");
        }
    }
}
