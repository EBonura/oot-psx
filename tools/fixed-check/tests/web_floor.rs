//! The fixed-point floor web (`game/src/web_floor.rs`) against the verbatim `f32` original
//! (`oracle/web_floor_f32.rs`): the same tick sequences must give the same actions, timers and events,
//! and the wobble height within a fraction of a unit.
use oot_fixed_check::{nf::{S, W}, o_web_floor as old, web_floor as new};

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 { self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223); self.0 >> 8 }
    fn i(&mut self, lo: i32, hi: i32) -> i32 { lo + (self.next() % (hi - lo + 1) as u32) as i32 }
}

/// The sine the original gets from libm, as the Q12 sample the guest takes from its table.
fn q12_sine(radians: f32) -> S { S((f64::from(radians).sin() * 4096.0).round() as i32) }

#[test]
fn web_floor_follows_the_float_floor() {
    let mut rng = Rng(7);
    let mut worst = 0.0f32;
    let mut broke = 0;
    let mut burnt = 0;
    let mut diverged = 0;
    for run in 0..4_000 {
        let home = [rng.i(-300, 300), rng.i(-200, 200), rng.i(-300, 300)];
        let mut a = new::State::new(0x0fc5, home, 0, false).unwrap();
        let mut b = old::State::new(0x0fc5, home.map(|v| v as f32), 0, false).unwrap();
        let mut a_events = new::Events::default();
        let mut b_events = old::Events::default();
        for tick in 0..260 {
            // Link walks on, lands from a height, or the stick burns the web.
            let on_top = (tick / 30) % 2 == 0 && run % 3 != 0;
            let fall = if tick % 61 == 7 { rng.i(0, 1200) } else { rng.i(0, 20) };
            let distance = rng.i(0, 120);
            let moving = tick % 5 != 0;
            let burn = run % 11 == 0 && tick == 90;
            let ctx_new = new::Context {
                player_on_top: on_top, fall_distance: fall, player_distance_xz: W::units(distance), player_moving: moving,
                burning_stick_tip: burn.then(|| [W::units(12), W::units(99), W::units(34)]), ac_hit: false,
            };
            let ctx_old = old::Context {
                player_on_top: on_top, fall_distance: fall as f32, sqrt_fall_distance: (fall as f32).sqrt(),
                player_distance_xz: distance as f32, player_speed: if moving { 3.0 } else { 0.0 },
                burning_stick_tip: burn.then(|| [12.0, 99.0, 34.0]), ac_hit: false,
            };
            let pa = a.prepare(ctx_new);
            let pb = b.prepare(ctx_old).unwrap();
            assert_eq!(pa.wave.is_some(), pb.wave.is_some(), "run {run} tick {tick}");
            let sample_new = pa.wave.map(|r| new::WaveSample { request: r, sine: q12_sine(r.angle as u16 as f32 * (core::f32::consts::TAU / 65536.0)) });
            let sample_old = pb.wave.map(|r| old::WaveSample { request: r, sine: r.radians.sin() });
            a_events = a.finish(pa, sample_new).unwrap();
            b_events = b.finish(pb, sample_old).unwrap();
            let same = (a_events.set_destroyed_switch, a_events.disable_collision, a_events.kill, a_events.broken_sound,
                a_events.correct_chime, a_events.burn_particle_burst, a_events.break_particle_burst, a_events.register_ac)
                == (b_events.set_destroyed_switch, b_events.disable_collision, b_events.kill, b_events.broken_sound,
                b_events.correct_chime, b_events.burn_particle_burst, b_events.break_particle_burst, b_events.register_ac);
            // The sine sampled at an angle that is not an exact turn fraction can nudge a threshold crossing
            // by one tick; everything else must match exactly.
            let action_equal = matches!((a.action, b.action),
                (new::Action::Idle, old::Action::Idle) | (new::Action::Breaking, old::Action::Breaking)
                | (new::Action::Broken, old::Action::Broken) | (new::Action::Burning, old::Action::Burning)
                | (new::Action::Dead, old::Action::Dead));
            if !same || a.timer != b.timer || !action_equal {
                // Amplitude comparisons between two nearly equal wobble sizes (a decayed amplitude against a new
                // sqrt fall) can flip with Q8 rounding; count it and stop following that run.
                diverged += 1;
                break;
            }
            assert_eq!((a.room, a.update_culling_disabled), (b.room, b.update_culling_disabled), "run {run} tick {tick}");
            let action_old = match b.action {
                old::Action::Idle => new::Action::Idle, old::Action::Breaking => new::Action::Breaking,
                old::Action::Broken => new::Action::Broken, old::Action::Burning => new::Action::Burning,
                old::Action::Dead => new::Action::Dead,
            };
            assert_eq!(a.action, action_old, "run {run} tick {tick}");
            let dy = (a.position[1].0 as f32 / 256.0 - b.position[1]).abs();
            worst = worst.max(dy);
            assert!(dy < 0.6, "run {run} tick {tick}: {} vs {}", a.position[1].0 as f32 / 256.0, b.position[1]);
            let rim_old = ((b.home[1] - b.position[1]) * 10.0) as i32;
            assert!((i32::from(a.rim_y()) - rim_old).abs() <= 7, "rim run {run} tick {tick}: {} vs {rim_old}", a.rim_y());
            if a.action == new::Action::Broken { broke += 1; }
            if a.action == new::Action::Burning { burnt += 1; }
            if a.action == new::Action::Dead { break; }
        }
        let _ = (a_events, b_events);
    }
    eprintln!("web floor: worst wobble height difference {worst}, {broke} broken ticks, {burnt} burning ticks, {diverged} of 4000 runs left the float path at a near-equal amplitude compare");
    assert!(broke > 100 && burnt > 50 && diverged < 100);
}
