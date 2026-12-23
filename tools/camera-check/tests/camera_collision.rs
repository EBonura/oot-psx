//! Fixed-point `camera_collision::eye` against the f32 one, on the cooked Kokiri scene collision.
//! The scene is ROM-derived and not in the repo; the test skips when `data/scenes/spot04_scene.col` is absent.
use oot_camera_check::{camera_collision as new, dyna_owners::{CollisionSet, Owners, Slot, CAPACITY}, nf::{S, W}, oracle};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 20
    }
    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (self.next() % 1_000_003) as f32 / 1_000_003.0 * (hi - lo)
    }
}

#[test]
fn eye_follows_the_float_camera_collision_on_the_kokiri_scene() {
    let Ok(bytes) = std::fs::read("../../data/scenes/spot04_scene.col") else {
        eprintln!("data/scenes/spot04_scene.col not present: skipping");
        return;
    };
    let mut words = vec![0u32; bytes.len().div_ceil(4)];
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), words.as_mut_ptr().cast::<u8>(), bytes.len()) };
    let aligned = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), bytes.len()) };
    let col = oot_camera_check::collision::Col::new(aligned).expect("cooked scene collision");
    let mut slots = [Slot::EMPTY; CAPACITY];
    let owners = Owners::new(&mut slots, 1);
    let set = CollisionSet::new(&owners, &[]).expect("empty dynamic set");

    // Query around the scene's own triangles so rays hit floors, walls and open air.
    let vertices = col.vertices();
    let mut rng = Rng(77);
    let trials = 20_000;
    let (mut agree, mut some, mut close) = (0, 0, 0);
    let mut worst = 0.0f32;
    for _ in 0..trials {
        let v = vertices[(rng.next() as usize) % vertices.len()];
        let from = [f32::from(v.x) + rng.f(-60.0, 60.0), f32::from(v.y) + rng.f(20.0, 120.0), f32::from(v.z) + rng.f(-60.0, 60.0)];
        let from = from.map(|n| (n * 256.0).round() / 256.0);
        let dir = [rng.f(-1.0, 1.0), rng.f(-0.5, 0.5), rng.f(-1.0, 1.0)];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(0.3);
        let reach = rng.f(60.0, 260.0);
        let desired: [f32; 3] = core::array::from_fn(|i| ((from[i] + dir[i] / len * reach) * 256.0).round() / 256.0);
        let extended: [f32; 3] = core::array::from_fn(|i| ((desired[i] + dir[i] / len * 8.0) * 256.0).round() / 256.0);
        let reverse: [f32; 3] = core::array::from_fn(|i| -dir[i] / len);
        let alternate = rng.next() % 2 == 0;
        let floor = if rng.next() % 3 == 0 { None } else { Some((None, (rng.next() % col.polys().len() as u64) as u16)) };
        let old = oracle::camera_collision::eye(&col, &set, oracle::camera_collision::EyeQuery {
            from, desired, extended, reverse_normal: reverse, alternate, player_floor: floor });
        let w = |v: [f32; 3]| v.map(|n| W((n * 256.0).round() as i32));
        let new = new::eye(&col, &set, new::EyeQuery {
            from: w(from), desired: w(desired), extended: w(extended),
            reverse_normal: reverse.map(|n| S((n * 4096.0).round() as i32)), alternate, player_floor: floor });
        if old.is_some() == new.is_some() {
            agree += 1;
        }
        if let (Some(a), Some(b)) = (old, new) {
            some += 1;
            let err = (0..3).map(|i| (b[i].0 as f32 / 256.0 - a[i]).abs()).fold(0.0f32, f32::max);
            worst = worst.max(err);
            if err < 1.0 {
                close += 1;
            }
        }
    }
    eprintln!("camera collision: hit/miss agree {agree}/{trials}, {some} resolved eyes, within 1 unit on {close}, worst {worst}");
    assert!(agree as f32 > trials as f32 * 0.99, "{agree}/{trials}");
    assert!(close as f32 > some as f32 * 0.97, "{close}/{some}");
}

#[test]
fn transformed_background_planes_match_exact_normals() {
    let Ok(bytes) = std::fs::read("../../data/actors/chest.col") else {
        eprintln!("data/actors/chest.col not present: skipping");
        return;
    };
    let mut words = vec![0u32; bytes.len().div_ceil(4)];
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), words.as_mut_ptr().cast::<u8>(), bytes.len()) };
    let aligned = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), bytes.len()) };
    let source = oot_camera_check::collision::Col::new_dynamic(aligned).expect("chest collision");
    let mut out = vec![0u32; 1024];
    let mut checked = 0;
    for (yaw, divisor) in [(0i16, 100), (0x2000, 100), (0x4000, 100), (-0x1234, 200), (0x7000, 100)] {
        let Some(col) = oot_camera_check::transform(&source, &mut out, yaw, [256 * 40, 0, -256 * 25], divisor) else {
            continue;
        };
        let v = col.vertices();
        for p in col.polys() {
            let a = [f64::from(v[usize::from(p.v0 & 0x1fff)].x), f64::from(v[usize::from(p.v0 & 0x1fff)].y), f64::from(v[usize::from(p.v0 & 0x1fff)].z)];
            let b = [f64::from(v[usize::from(p.v1 & 0x1fff)].x), f64::from(v[usize::from(p.v1 & 0x1fff)].y), f64::from(v[usize::from(p.v1 & 0x1fff)].z)];
            let c = [f64::from(v[usize::from(p.v2)].x), f64::from(v[usize::from(p.v2)].y), f64::from(v[usize::from(p.v2)].z)];
            let u: [f64; 3] = core::array::from_fn(|i| b[i] - a[i]);
            let w: [f64; 3] = core::array::from_fn(|i| c[i] - a[i]);
            let cross = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
            let len = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
            if len == 0.0 {
                continue;
            }
            let n = cross.map(|x| x / len);
            for (got, want) in [(p.nx, n[0]), (p.ny, n[1]), (p.nz, n[2])] {
                assert!((f64::from(got) - (want * 32767.0).trunc()).abs() <= 1.0, "{got} vs {want}");
            }
            let dist = -(n[0] * a[0] + n[1] * a[1] + n[2] * a[2]);
            assert!((f64::from(p.dist) - dist.trunc()).abs() <= 1.0, "{} vs {dist}", p.dist);
            checked += 1;
        }
    }
    assert!(checked > 20, "{checked}");
}
