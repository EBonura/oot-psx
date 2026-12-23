//! Differential tests of the attention / focus camera cluster: the fixed-point modules against the
//! f32 modules they replaced, over randomized inputs.
use crate::{nf::*, oracle};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 20
    }
    /// A float in `[lo, hi)`.
    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (self.next() % 1_000_003) as f32 / 1_000_003.0 * (hi - lo)
    }
    fn i(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (hi - lo + 1) as u64) as i32
    }
}

fn w(v: f32) -> W {
    W((v * 256.0).round() as i32)
}
fn s(v: f32) -> S {
    S((v * 4096.0).round() as i32)
}
fn wf(v: W) -> f32 {
    v.0 as f32 / 256.0
}
fn sf(v: S) -> f32 {
    v.0 as f32 / 4096.0
}
fn w3f(v: [f32; 3]) -> [W; 3] {
    v.map(w)
}
fn angle_diff(a: i16, b: i16) -> i32 {
    i32::from(a.wrapping_sub(b)).abs()
}

#[test]
fn atan2_s_matches_the_table_walk() {
    let mut rng = Rng(11);
    let mut off_by = [0u32; 4];
    let trials = 400_000;
    for _ in 0..trials {
        let scale = [1, 8, 64, 256][rng.i(0, 3) as usize];
        let x = rng.i(-4000, 4000) * scale / 16;
        let y = rng.i(-4000, 4000) * scale / 16;
        let new = crate::attention_math::atan2_s(x, y);
        let old = oracle::attention_math::atan2_s(x as f32 / 256.0, y as f32 / 256.0);
        let d = angle_diff(new, old);
        off_by[if d == 0 { 0 } else if d <= 12 { 1 } else if d <= 64 { 2 } else { 3 }] += 1;
    }
    // The integer ratio is exact where the float one rounds: a different table index only when the
    // ratio sits within a float ulp of a half step.
    assert!(off_by[3] == 0 && off_by[2] == 0, "{off_by:?}");
    assert!(off_by[0] as f32 > trials as f32 * 0.99, "{off_by:?}");
}

#[test]
fn between_and_add_geo_follow_the_float_geometry() {
    let mut rng = Rng(12);
    let mut worst_r = 0.0f32;
    let mut worst_angle = 0;
    let mut worst_pos = 0.0f32;
    for _ in 0..200_000 {
        let a = [rng.f(-3000.0, 3000.0), rng.f(-500.0, 500.0), rng.f(-3000.0, 3000.0)];
        let b = [a[0] + rng.f(-400.0, 400.0), a[1] + rng.f(-300.0, 300.0), a[2] + rng.f(-400.0, 400.0)];
        let (a, b) = (a.map(|v| wf(w(v))), b.map(|v| wf(w(v))));
        let old = oracle::focus_math::between(a, b).unwrap();
        let new = crate::focus_math::between(w3f(a), w3f(b));
        worst_r = worst_r.max((wf(new.r) - old.r).abs());
        worst_angle = worst_angle.max(angle_diff(new.pitch, old.pitch)).max(angle_diff(new.yaw, old.yaw));
        let geo_old = oracle::focus_math::Geo { r: old.r, pitch: old.pitch, yaw: old.yaw };
        let origin = [rng.f(-3000.0, 3000.0), rng.f(-500.0, 500.0), rng.f(-3000.0, 3000.0)];
        let origin = origin.map(|v| wf(w(v)));
        let p_old = oracle::focus_math::add_geo(origin, geo_old);
        let p_new = crate::focus_math::add_geo(w3f(origin), crate::focus_math::Geo { r: w(old.r), pitch: old.pitch, yaw: old.yaw });
        for i in 0..3 {
            worst_pos = worst_pos.max((wf(p_new[i]) - p_old[i]).abs());
        }
    }
    assert!(worst_r < 0.02, "radius error {worst_r}");
    assert!(worst_angle <= 3, "angle error {worst_angle} binang");
    assert!(worst_pos < 0.05, "position error {worst_pos}");
}

#[test]
fn actor_cache_and_selection_follow_the_float_search() {
    use crate::attention as new;
    use crate::dyna_owners::ActorOwner;
    use oracle::attention as old;
    let mut rng = Rng(13);
    let key = |slot: u8| ActorOwner { profile: 0x3e, slot, generation: 1 };
    let mut agree = 0;
    let trials = 60_000;
    for _ in 0..trials {
        let player = [rng.i(-2000, 2000), rng.i(-100, 100), rng.i(-2000, 2000)];
        let yaw = rng.i(-32768, 32767) as i16;
        let mut cn = Vec::new();
        let mut co = Vec::new();
        for slot in 0..rng.i(1, 7) as u8 {
            let world = [player[0] + rng.i(-1200, 1200), player[1] + rng.i(-80, 80), player[2] + rng.i(-1200, 1200)];
            let q8 = world.map(|n| n << 8);
            let category = [1u8, 4, 5, 6, 8, 9][rng.i(0, 5) as usize];
            let range = rng.i(0, 9) as u8;
            let cache_n = new::ActorCache::native(q8, player.map(|n| n << 8));
            let cache_o = old::ActorCache::native(world.map(|n| n as f32), player.map(|n| n << 8));
            // distance^2 in units^2 and the yaw to the player
            let d_new = cache_n.xyz_distance_sq as f32 / 256.0;
            assert!((d_new - cache_o.xyz_distance_sq).abs() <= cache_o.xyz_distance_sq * 2e-4 + 0.01, "{d_new} vs {}", cache_o.xyz_distance_sq);
            assert!(angle_diff(cache_n.yaw_towards_player, cache_o.yaw_towards_player) <= 12);
            let screen = [rng.i(-40, 360) as i16, rng.i(-180, 420) as i16];
            let priority = if rng.i(0, 9) == 0 { rng.i(1, 5) } else { 0 };
            let hostile = category == 5 && rng.i(0, 1) == 1;
            cn.push(new::Candidate { owner: key(slot), category, active: true, enabled: true, hostile, lock_disabled: rng.i(0, 9) == 0,
                range, priority, world: q8, focus: q8, xyz_distance_sq: cache_n.xyz_distance_sq, yaw_towards_player: cache_n.yaw_towards_player, screen });
            co.push(old::Candidate { owner: key(slot), category, active: true, enabled: true, hostile, lock_disabled: cn[cn.len() - 1].lock_disabled,
                range, priority, world: world.map(|n| n as f32), focus: world.map(|n| n as f32), xyz_distance_sq: cache_o.xyz_distance_sq, yaw_towards_player: cache_o.yaw_towards_player, screen });
        }
        let focus = if rng.i(0, 3) == 0 { Some(key(rng.i(0, 3) as u8)) } else { None };
        let sel_n = new::select(&cn, player.map(|n| n << 8), yaw, focus, false, false, |_| true, |_| true);
        let sel_o = old::select(&co, player.map(|n| n as f32), yaw, focus, false, false, |_| true, |_| true);
        if sel_n.arrow == sel_o.arrow && sel_n.navi == sel_o.navi && sel_n.enemy_music == sel_o.enemy_music {
            agree += 1;
        }
    }
    // Different only when two candidates tie within float rounding.
    assert!(agree as f32 > trials as f32 * 0.999, "{agree} of {trials} selections agree");
}

fn old_camera(rng: &mut Rng) -> oracle::focus_camera::Camera {
    let eye = [rng.f(-500.0, 500.0), rng.f(0.0, 200.0), rng.f(-500.0, 500.0)];
    let dir = [rng.f(-1.0, 1.0), rng.f(-0.3, 0.6), rng.f(-1.0, 1.0)];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(0.2);
    let dist = rng.f(110.0, 260.0);
    let at = [eye[0] - dir[0] / len * dist, eye[1] - dir[1] / len * dist, eye[2] - dir[2] / len * dist];
    let eye_next = [eye[0] + rng.f(-3.0, 3.0), eye[1] + rng.f(-3.0, 3.0), eye[2] + rng.f(-3.0, 3.0)];
    oracle::focus_camera::Camera {
        eye, eye_next, at, player_to_at: [rng.f(-10.0, 10.0), rng.f(30.0, 60.0), rng.f(-10.0, 10.0)],
        xz_rate: rng.f(0.0, 1.0), y_rate: rng.f(0.0, 1.0), fov: rng.f(45.0, 60.0), at_lerp: rng.f(0.0, 1.0),
        distance: rng.f(110.0, 260.0), radius_rate_inverse: rng.f(1.0, 20.0), fov_rate: rng.f(0.0, 0.2),
        roll: rng.i(-200, 200) as i16, input_pitch: rng.i(-2000, 2000) as i16, input_yaw: rng.i(-32768, 32767) as i16,
    }
}
fn new_camera(c: &oracle::focus_camera::Camera) -> crate::focus_camera::Camera {
    crate::focus_camera::Camera {
        eye: w3f(c.eye), eye_next: w3f(c.eye_next), at: w3f(c.at), player_to_at: w3f(c.player_to_at),
        xz_rate: s(c.xz_rate), y_rate: s(c.y_rate), fov: s(c.fov), at_lerp: s(c.at_lerp),
        distance: w(c.distance), radius_rate_inverse: s(c.radius_rate_inverse), fov_rate: s(c.fov_rate),
        roll: c.roll, input_pitch: c.input_pitch, input_yaw: c.input_yaw,
    }
}
fn cam_error(n: &crate::focus_camera::Camera, o: &oracle::focus_camera::Camera) -> (f32, f32, i32) {
    let mut pos = 0.0f32;
    for i in 0..3 {
        pos = pos.max((wf(n.eye[i]) - o.eye[i]).abs()).max((wf(n.eye_next[i]) - o.eye_next[i]).abs())
            .max((wf(n.at[i]) - o.at[i]).abs()).max((wf(n.player_to_at[i]) - o.player_to_at[i]).abs());
    }
    let scalar = (sf(n.xz_rate) - o.xz_rate).abs().max((sf(n.y_rate) - o.y_rate).abs())
        .max((sf(n.at_lerp) - o.at_lerp).abs()).max((sf(n.fov) - o.fov).abs() / 60.0)
        .max((sf(n.fov_rate) - o.fov_rate).abs()).max((wf(n.distance) - o.distance).abs() / 100.0)
        .max((sf(n.radius_rate_inverse) - o.radius_rate_inverse).abs() / 20.0);
    let ang = angle_diff(n.roll, o.roll).max(angle_diff(n.input_pitch, o.input_pitch)).max(angle_diff(n.input_yaw, o.input_yaw));
    (pos, scalar, ang as i32)
}

#[test]
fn friendly_and_battle_camera_follow_the_float_camera() {
    use crate::dyna_owners::ActorOwner;
    let key = ActorOwner { profile: 0x3e, slot: 3, generation: 1 };
    let mut rng = Rng(14);
    let trials = 20_000;
    let (mut ok_friendly, mut ok_battle, mut total_f, mut total_b) = (0, 0, 0, 0);
    let mut worst = (0.0f32, 0.0f32, 0);
    for t in 0..trials {
        let co = old_camera(&mut rng);
        let ground = rng.f(-50.0, 50.0);
        let on_ground = rng.i(0, 3) != 0;
        let pos = [rng.f(-200.0, 200.0), if on_ground { ground } else { ground + rng.f(5.0, 80.0) }, rng.f(-200.0, 200.0)];
        let target = [pos[0] + rng.f(-300.0, 300.0), pos[1] + rng.f(0.0, 120.0), pos[2] + rng.f(-300.0, 300.0)];
        let (pos, ground, target) = (pos.map(|v| wf(w(v))), wf(w(ground)), target.map(|v| wf(w(v))));
        let on_ground = on_ground && pos[1] == ground || on_ground;
        let ground = if on_ground { pos[1] } else { ground };
        let gravity = if on_ground { 0.0 } else { rng.f(-6.0, -0.2) };
        let normal = [rng.f(-0.4, 0.4), 1.0, rng.f(-0.4, 0.4)];
        let nl = (normal[0] * normal[0] + 1.0 + normal[2] * normal[2]).sqrt();
        let normal = normal.map(|v| v / nl);
        let shape_yaw = rng.i(-32768, 32767) as i16;
        let po = oracle::focus_camera::PlayerFrame { position: pos, shape_yaw, height: 44.0, ground_y: ground, gravity: (gravity * 4096.0f32).round() / 4096.0, climbing_or_hanging: false, floor_normal: normal };
        let pn = crate::focus_camera::PlayerFrame { position: w3f(pos), shape_yaw, height: W::units(44), ground_y: w(ground), gravity: s(gravity), climbing_or_hanging: false, floor_normal: normal.map(s) };
        let speed = rng.f(0.0, 1.0);
        let prev_y = pos[1] + rng.f(-20.0, 20.0);
        let reload = rng.i(0, 5) == 0;
        let active = rng.i(0, 9) != 0;
        let mut cn = new_camera(&co);
        let mut co = co;
        if t % 2 == 0 {
            let mut fo = oracle::focus_camera::Friendly::new();
            let mut fnw = crate::focus_camera::Friendly::new();
            if rng.i(0, 3) != 0 {
                fo.target = Some(key);
                fnw.target = Some(key);
                fo.anim_timer = rng.i(0, 5) as i16;
                fnw.anim_timer = fo.anim_timer;
                fo.initial_radius = rng.f(100.0, 250.0);
                fnw.initial_radius = w(fo.initial_radius);
                fo.initial_yaw = rng.i(-32768, 32767) as i16;
                fnw.initial_yaw = fo.initial_yaw;
                fo.initial_pitch = rng.i(-3000, 3000) as i16;
                fnw.initial_pitch = fo.initial_pitch;
                fo.y_position_offset = pos[1] + rng.f(-10.0, 10.0);
                fnw.y_position_offset = w(fo.y_position_offset);
            }
            let ro = fo.begin(&mut co, po, Some((key, target)), prev_y, speed, active, reload);
            let rn = fnw.begin(&mut cn, pn, Some((key, w3f(target))), w(prev_y), s(speed), active, reload);
            total_f += 1;
            match (ro, rn) {
                (Ok(Some(eo)), Ok(Some(en))) => {
                    let _ = fo.finish(&mut co, Some(eo), Some(eo.extended), !on_ground);
                    let _ = fnw.finish(&mut cn, Some(en), Some(en.extended), !on_ground);
                    let (p, sc, an) = cam_error(&cn, &co);
                    worst = (worst.0.max(p), worst.1.max(sc), worst.2.max(an));
                    if p < 1.5 && sc < 0.02 && an <= 40 {
                        ok_friendly += 1;
                    }
                }
                (Ok(None), Ok(None)) => ok_friendly += 1,
                _ => {}
            }
        } else {
            let mut bo = oracle::focus_camera::Battle::new();
            let mut bn = crate::focus_camera::Battle::new();
            if rng.i(0, 3) != 0 {
                bo.target = Some(key);
                bn.target = Some(key);
                bo.anim_timer = rng.i(0, 5) as i16;
                bn.anim_timer = bo.anim_timer;
                bo.initial_radius = rng.f(100.0, 250.0);
                bn.initial_radius = w(bo.initial_radius);
                bo.initial_yaw = rng.i(-32768, 32767) as i16;
                bn.initial_yaw = bo.initial_yaw;
                bo.initial_pitch = rng.i(-3000, 3000) as i16;
                bn.initial_pitch = bo.initial_pitch;
                bo.y_position_offset = pos[1] + rng.f(-10.0, 10.0);
                bn.y_position_offset = w(bo.y_position_offset);
            }
            let ro = bo.begin(&mut co, po, Some((key, target)), prev_y, speed, false, active, reload, false);
            let rn = bn.begin(&mut cn, pn, Some((key, w3f(target))), w(prev_y), s(speed), false, active, reload, false);
            total_b += 1;
            match (ro, rn) {
                (Ok(oo), Ok(on)) => {
                    let (eo, en) = (matches!(oo, oracle::focus_camera::BattleOutput::Frame { eye: Some(_), .. }), matches!(on, crate::focus_camera::BattleOutput::Frame { eye: Some(_), .. }));
                    let reload_o = matches!(oo, oracle::focus_camera::BattleOutput::Reload);
                    let reload_n = matches!(on, crate::focus_camera::BattleOutput::Reload);
                    if reload_o != reload_n || eo != en {
                        continue;
                    }
                    if let (oracle::focus_camera::BattleOutput::Frame { eye: Some(e0), .. }, crate::focus_camera::BattleOutput::Frame { eye: Some(e1), .. }) = (oo, on) {
                        let _ = bo.finish(&mut co, oo, Some(e0.extended), false, 0x30);
                        let _ = bn.finish(&mut cn, on, Some(e1.extended), false, 0x30);
                    }
                    let (p, sc, an) = cam_error(&cn, &co);
                    worst = (worst.0.max(p), worst.1.max(sc), worst.2.max(an));
                    if p < 1.5 && sc < 0.02 && an <= 40 {
                        ok_battle += 1;
                    }
                }
                _ => {}
            }
        }
    }
    eprintln!("friendly {ok_friendly}/{total_f}, battle {ok_battle}/{total_b}, worst (pos, scalar, angle) {worst:?}");
    assert!(ok_friendly as f32 > total_f as f32 * 0.97, "friendly camera: {ok_friendly}/{total_f}");
    assert!(ok_battle as f32 > total_b as f32 * 0.97, "battle camera: {ok_battle}/{total_b}");
}

#[test]
fn sword_collision_follows_the_float_collision() {
    use crate::sword_collision as new;
    use oracle::sword_collision as old;
    let mut rng = Rng(21);
    let trials = 200_000;
    let (mut agree_hit, mut hits, mut near, mut total_dist) = (0, 0, 0u32, 0u32);
    let mut worst = 0.0f32;
    for _ in 0..trials {
        // A blade-sized quad near a cylinder at the origin.
        let c = [rng.f(-40.0, 40.0), rng.f(-20.0, 60.0), rng.f(-40.0, 40.0)];
        let extent = [rng.f(5.0, 45.0), rng.f(5.0, 45.0), rng.f(5.0, 45.0)];
        let q = [
            [c[0] - extent[0], c[1] - extent[1], c[2] - extent[2]],
            [c[0] + extent[0], c[1] + rng.f(-20.0, 20.0), c[2] - extent[2]],
            [c[0] - extent[0], c[1] - extent[1], c[2] + extent[2]],
            [c[0] + extent[0], c[1] + extent[1], c[2] + extent[2]],
        ];
        let q = q.map(|p| p.map(|v| wf(w(v))));
        let qn: new::Quad = q.map(w3f);
        let radius = [12.0f32, 15.0, 7.0][rng.i(0, 2) as usize];
        let height = [44.0f32, 80.0, 25.0][rng.i(0, 2) as usize];
        let cyl = [0, 0, 0];
        let hit_old = old::cylinder_hit_distance(&q, cyl, radius, height, f32::MAX);
        let hit_new = new::cylinder_hit_distance(&qn, cyl, W::units(radius as i32), W::units(height as i32), Sq::MAX);
        if hit_old.is_some() == hit_new.is_some() {
            agree_hit += 1;
        }
        if let (Some(a), Some(b)) = (hit_old, hit_new) {
            hits += 1;
            total_dist += 1;
            let bf = (f64::from(b.0.high()) * 4294967296.0 + f64::from(b.0.low_u32())) as f32 / 65536.0;
            let err = (bf - a).abs() / a.max(1.0);
            worst = worst.max(err);
            if err < 0.02 {
                near += 1;
            }
        }
        let _ = total_dist;
    }
    eprintln!("sword: hit/miss agree {agree_hit}/{trials}, {hits} hits, distance within 2% on {near}, worst relative {worst}");
    assert!(agree_hit as f32 > trials as f32 * 0.995, "{agree_hit}/{trials}");
    assert!(near as f32 > hits as f32 * 0.97, "{near}/{hits}");
}

#[test]
fn shield_quad_hit_follows_the_float_collision() {
    use crate::sword_collision as new;
    use oracle::sword_collision as old;
    let mut rng = Rng(22);
    let trials = 200_000;
    let (mut agree, mut hits, mut close) = (0, 0, 0);
    for _ in 0..trials {
        let c = [rng.f(-60.0, 60.0), rng.f(-30.0, 60.0), rng.f(-60.0, 60.0)];
        let yaw = rng.f(0.0, 6.2831);
        let (s, co) = (yaw.sin(), yaw.cos());
        // The shield: 60 by 60 units, vertical, rotated about Y.
        let corner = |a: f32, b: f32| [c[0] + a * co, c[1] + b, c[2] - a * s];
        let q = [corner(-30.0, -30.0), corner(30.0, -30.0), corner(-30.0, 30.0), corner(30.0, 30.0)].map(|p| p.map(|v| wf(w(v))));
        let qn: new::Quad = q.map(w3f);
        let pos = [rng.i(-50, 50), rng.i(-20, 40), rng.i(-50, 50)];
        let a = old::cylinder_quad_hit(&q, pos, 13.0, 13.0);
        let b = new::cylinder_quad_hit(&qn, pos, W::units(13), W::units(13));
        if a.is_some() == b.is_some() {
            agree += 1;
        }
        if let (Some(a), Some(b)) = (a, b) {
            hits += 1;
            if (0..3).all(|i| (wf(b[i]) - a[i]).abs() < 0.6) {
                close += 1;
            }
        }
    }
    eprintln!("shield: hit/miss agree {agree}/{trials}, {hits} hits, point within 0.6 on {close}");
    assert!(agree as f32 > trials as f32 * 0.995, "{agree}/{trials}");
    assert!(close as f32 > hits as f32 * 0.99, "{close}/{hits}");
}

/// The cooked Demo_Tre_Lgt curve (disc chunk 138) is ROM-derived and not in the repo: point
/// `OOT_CHEST_CURVE` at it (a built disc's `pak/room_138.psxc`).
fn chest_curve_bytes() -> Option<Vec<u8>> {
    std::fs::read(std::env::var("OOT_CHEST_CURVE").ok()?).ok()
}

#[test]
fn chest_light_curve_and_alphas_follow_the_float_curve() {
    let Some(bytes) = chest_curve_bytes() else {
        eprintln!("OOT_CHEST_CURVE not set: skipping the chest light curve comparison");
        return;
    };
    let new = crate::chest_curve::Curve::new(&bytes).expect("curve");
    let old = oracle::chest_curve::Curve::new(&bytes).expect("curve");
    let mut worst = [0i32; 3];
    let mut samples = 0;
    for limb in 0..new.limbs() {
        for frame_q12 in (0..=356 * 4096).step_by(512) {
            let (a, b) = (new.joint(limb, frame_q12).unwrap(), old.joint(limb, frame_q12).unwrap());
            samples += 1;
            for c in 0..9 {
                let d = (i32::from(a[c]) - i32::from(b[c])).abs();
                let kind = c / 3;
                worst[kind] = worst[kind].max(d);
            }
        }
    }
    eprintln!("chest curve: {samples} samples, worst difference (scale, angle, translation) {worst:?}");
    // Scale is *1024, angle is binang, translation is *100: a few parts in a thousand of the range.
    assert!(worst[0] <= 40 && worst[1] <= 40 && worst[2] <= 3, "{worst:?}");
    // The alpha ramps are exact integer evaluations of the float expressions.
    for frame_q12 in (0..=360 * 4096).step_by(37) {
        let mut a = crate::chest_light::Light::empty();
        let mut b = oracle::chest_light::Light::empty();
        a.spawn();
        b.spawn();
        a.update(10 * 4096, 4096);
        b.update(10 * 4096, 4096);
        a.frame_q12 = frame_q12;
        b.frame_q12 = frame_q12;
        let (ea, eb) = (a.update(0, 0), b.update(0, 0));
        assert!((i32::from(a.alpha_main) - i32::from(b.alpha_main)).abs() <= 1, "{frame_q12}");
        assert!((i32::from(a.alpha_secondary) - i32::from(b.alpha_secondary)).abs() <= 1, "{frame_q12}");
        assert_eq!((ea.flash_sound, ea.finished), (eb.flash_sound, eb.finished), "{frame_q12}");
    }
}

#[test]
fn regrow_scale_matches_the_float_steps() {
    for ticks in -2..40 {
        assert_eq!(crate::grass::regrow_scale(ticks), oracle::grass::regrow_scale(ticks), "{ticks}");
    }
}

#[test]
fn baba_state_machine_follows_the_float_state_machine() {
    use crate::karebaba as new;
    use oracle::karebaba as old;
    let mut rng = Rng(31);
    let entry = |params: u16, rot: i16, p: [i16; 3]| crate::actors::Entry { id: 0x00C7, rot_x: 0, rot_y: rot, rot_z: 0, params, pos_x: p[0], pos_y: p[1], pos_z: p[2] };
    let mut diverged = 0;
    let runs = 2_000;
    let mut worst = 0.0f32;
    for run in 0..runs {
        let home = [rng.i(-2000, 2000) as i16, rng.i(-100, 300) as i16, rng.i(-2000, 2000) as i16];
        let e = entry(if run % 5 == 0 { 0 } else { 1 }, rng.i(-32768, 32767) as i16, home);
        let oe = e;
        let mut a = new::State::from_entry(&e).unwrap();
        let mut b = old::State::from_entry(&oe).unwrap();
        for tick in 0..900 {
            // A player wandering in and out of range, sometimes hitting the Baba, sometimes on the ground.
            let phase = (tick / 80) % 4;
            let xz = [260.0f32, 190.0, 120.0, 230.0][phase as usize] + rng.f(-3.0, 3.0);
            let xz = (xz * 256.0).round() / 256.0;
            let y = rng.f(-20.0, 20.0);
            let y = (y * 256.0).round() / 256.0;
            let ac_hit = rng.i(0, 60) == 0;
            let ground = rng.i(0, 5) == 0;
            let wall = rng.i(0, 40) == 0;
            let parent = rng.i(0, 30) == 0;
            let ea = a.tick_world(w(xz), w(y), false, ac_hit, ground, wall, parent);
            let eb = b.tick_world(xz, y, false, ac_hit, ground, wall, parent);
            let ok = match (ea, eb) {
                (Ok(x), Ok(y)) => format!("{x:?}") == format!("{y:?}"),
                _ => true,
            };
            a.move_dying();
            b.move_dying();
            if !ok || format!("{:?}", a.stage) != format!("{:?}", b.stage) || a.params != b.params || a.pitch != b.pitch || a.yaw != b.yaw
                || a.body_radius != b.body_radius || a.head_radius != b.head_radius {
                diverged += 1;
                break;
            }
            for i in 0..3 {
                worst = worst.max((wf(a.pos[i]) - b.pos[i]).abs());
            }
            worst = worst.max((a.scale as f32 / 1e6 - b.scale).abs() * 1000.0);
        }
    }
    eprintln!("baba: {diverged} of {runs} runs diverged in stage or timers; worst position error {worst}");
    assert!(diverged as f32 <= runs as f32 * 0.01, "{diverged}");
    assert!(worst < 2.0, "{worst}");
}

#[test]
fn rupee_drop_follows_the_float_physics() {
    use crate::collectible as new;
    use oracle::collectible as old;
    let mut rng = Rng(41);
    let mut mismatched = 0;
    let runs = 3_000;
    let mut worst = 0.0f32;
    for run in 0..runs {
        let start = [rng.i(-500, 500), rng.i(0, 100), rng.i(-500, 500)];
        let player = [start[0] + rng.i(-60, 60), start[1] + rng.i(-30, 30), start[2] + rng.i(-60, 60)];
        let yaw = rng.i(-32768, 32767) as i16;
        let (s, c) = (nf_sin(yaw), nf_sin(yaw.wrapping_add(0x4000)));
        let mut a = new::Motion::new(start);
        let mut b = old::Motion::new(start);
        let (mut ra, mut rb) = (new::Random(run as u32 + 1), old::Random(run as u32 + 1));
        let floor = rng.i(-10, 10) as f32;
        for tick in 0..260u32 {
            let bounce = nf_sin(((tick as i16).wrapping_mul(15000)) as i16);
            let (va, aa) = a.step_q8(new::GREEN, player.map(|p| p * 256), S((s * 4096.0).round() as i32), S((c * 4096.0).round() as i32), S((bounce * 4096.0).round() as i32), tick, &mut ra,
                |prev, mut next| { let grounded = next[1] <= W::units(floor as i32); if grounded { next[1] = W::units(floor as i32); } (next, grounded) });
            let (vb, ab) = b.step(old::GREEN, player, s, c, bounce, tick, &mut rb,
                |prev, mut next| { let grounded = next[1] <= floor; if grounded { next[1] = floor; } (next, grounded) });
            if (va, aa) != (vb, ab) || a.timer != b.timer || a.stage as u8 != b.stage as u8 || a.rotation_z != b.rotation_z {
                mismatched += 1;
                break;
            }
            for i in 0..3 {
                worst = worst.max((wf(a.pos[i]) - b.pos[i]).abs());
            }
            if !aa {
                break;
            }
        }
    }
    eprintln!("rupee: {mismatched} of {runs} drops diverged; worst position error {worst}");
    assert!(mismatched as f32 <= runs as f32 * 0.005, "{mismatched}");
    assert!(worst < 1.0, "{worst}");
}

fn nf_sin(a: i16) -> f32 {
    crate::karebaba::native::sin(a)
}

#[test]
fn reticle_update_and_draw_follow_the_float_reticle() {
    use crate::attention_reticle as new;
    use oracle::attention_reticle as old;
    let mut rng = Rng(51);
    let key = crate::actor_owner::ActorOwner { profile: 0x3e, slot: 2, generation: 1 };
    let oldkey = oracle::actor_owner::ActorOwner { profile: 0x3e, slot: 2, generation: 1 };
    let runs = 3_000;
    let (mut frames, mut matched, mut worst) = (0, 0, 0i32);
    for _ in 0..runs {
        let mut a = new::Reticle::new();
        let mut b = old::Reticle::new();
        let eye = [rng.f(-500.0, 500.0), rng.f(0.0, 200.0), rng.f(-500.0, 500.0)];
        a.initialize(w3f(eye));
        b.initialize(eye);
        let world = [eye[0] + rng.f(-300.0, 300.0), eye[1] + rng.f(-50.0, 50.0), eye[2] + rng.f(-300.0, 300.0)];
        let world = world.map(|v| wf(w(v)));
        let focus = [world[0], world[1] + 40.0, world[2]];
        let focus = focus.map(|v| wf(w(v)));
        let plane = 180u16;
        // A view-space point in front of the eye so the lock-on is on screen.
        let view = [rng.f(-60.0, 60.0), rng.f(-40.0, 40.0), rng.f(60.0, 400.0)];
        let view = view.map(|v| wf(w(v)));
        let category = rng.i(0, 12) as u8;
        let tn = new::Target { owner: key, category, hostile: category == 5, world: w3f(world), focus: w3f(focus),
            shape_y_offset_scaled: W::ZERO, projected_focus: new::Projected::from_psx(w3f(view), plane) };
        let to = old::Target { owner: oldkey, category, hostile: category == 5, world, focus,
            shape_y_offset_scaled: 0.0, projected_focus: old::Projected::from_psx(view, plane) };
        for tick in 0..40 {
            let cue_a = a.update(Some(tn), 5, w3f(eye));
            let cue_b = b.update(Some(to), 5, eye);
            if format!("{cue_a:?}") != format!("{cue_b:?}") {
                break;
            }
            let (mut ta, mut tb) = (Vec::new(), Vec::new());
            a.draw(false, Some(key), |_| new::Projected::from_psx(w3f(view), plane), |t| ta.push(t));
            b.draw(false, Some(oldkey), |_| old::Projected::from_psx(view, plane), |t| tb.push(t));
            frames += 1;
            if ta.len() == tb.len() {
                let mut ok = true;
                for (x, y) in ta.iter().zip(&tb) {
                    for v in 0..3 {
                        for c in 0..2 {
                            let d = (i32::from(x.xy[v][c]) - i32::from(y.xy[v][c])).abs();
                            worst = worst.max(d);
                            if d > 2 {
                                ok = false;
                            }
                        }
                    }
                    if x.color != y.color || x.alpha != y.alpha {
                        ok = false;
                    }
                }
                if ok {
                    matched += 1;
                } else if frames < 400000 && std::env::var("RETICLE_DEBUG").is_ok() {
                    eprintln!("tick {tick} spin {} radius {} vs {}: {:?} / {:?}", a.spin, wf(a.radius), b.radius, ta.iter().map(|t| t.xy[0]).collect::<Vec<_>>(), tb.iter().map(|t| t.xy[0]).collect::<Vec<_>>());
                }
            }
            let _ = tick;
        }
    }
    eprintln!("reticle: {matched} of {frames} frames match within 2 pixels (worst {worst})");
    assert!(matched as f32 > frames as f32 * 0.99, "{matched}/{frames}");
}

#[test]
fn reticle_debug() {
    use crate::attention_reticle as new;
    use oracle::attention_reticle as old;
    let key = crate::actor_owner::ActorOwner { profile: 0x3e, slot: 2, generation: 1 };
    let oldkey = oracle::actor_owner::ActorOwner { profile: 0x3e, slot: 2, generation: 1 };
    let eye = [0.0f32, 100.0, 0.0];
    let world = [50.0f32, 100.0, 200.0];
    let focus = [50.0f32, 140.0, 200.0];
    let view = [10.0f32, 5.0, 150.0];
    let tn = new::Target { owner: key, category: 1, hostile: false, world: w3f(world), focus: w3f(focus),
        shape_y_offset_scaled: W::ZERO, projected_focus: new::Projected::from_psx(w3f(view), 180) };
    let to = old::Target { owner: oldkey, category: 1, hostile: false, world, focus,
        shape_y_offset_scaled: 0.0, projected_focus: old::Projected::from_psx(view, 180) };
    let mut a = new::Reticle::new();
    let mut b = old::Reticle::new();
    a.initialize(w3f(eye));
    b.initialize(eye);
    for tick in 0..6 {
        a.update(Some(tn), 5, w3f(eye));
        b.update(Some(to), 5, eye);
        let (mut ta, mut tb) = (Vec::new(), Vec::new());
        a.draw(false, Some(key), |_| new::Projected::from_psx(w3f(view), 180), |t| ta.push(t));
        b.draw(false, Some(oldkey), |_| old::Projected::from_psx(view, 180), |t| tb.push(t));
        eprintln!("tick {tick}: radius {} vs {}; n {} vs {}", wf(a.radius), b.radius, ta.len(), tb.len());
        for (x, y) in ta.iter().zip(&tb).take(2) {
            eprintln!("   {:?} / {:?}", x.xy, y.xy);
        }
    }
}
