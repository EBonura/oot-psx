//! Timed FAIRY_HEAL_TIMED from Item_DropCollectibleRandom. The free flight
//! and the healing spiral are distinct En_Elf actions. Positions are Q8.
use crate::{
    collectible::Random,
    fixed::{cos, sin, yaw_of},
};

#[derive(Clone, Copy)]
pub struct Fairy {
    pub pos: [i32; 3],
    // Home x/z and Q8 vertical velocity. Once caught all three hold Q8 velocity.
    flight: [i16; 3],
    heading: i16,
    aim: i16,
    phase: i16,
    rate: i16,
    bob: i16,
    speed: i16,
    target: i16,
    delay: u8,
    mode: u8,
    action: u8,
    pub age: u16,
    pub pulse: i32,
}

const HOME: u8 = 0;
const WANDER: u8 = 1;
const FLEE: u8 = 2;
const SEEK: u8 = 3;
const SPIRAL: u8 = 4;
pub const COUNT: usize = 4;
pub const HEAL: u16 = 128;

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
fn rand(r: &mut Random, range: i32) -> i16 {
    ((r.zero_one() as i32 >> 8) * range >> 15) as i16
}

// The farthest branch is the 100-unit home test. Beyond that the first
// Seek tick already takes the full 0.5 step and its callback replaces
// the target next tick. Bound before squaring, even if Link left the area.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
fn range_sq(x: i32, z: i32) -> u32 {
    // Two signed 16-bit deltas fit a u32 sum of squares, including
    // (-32768, -32768). One high-bit check rejects either wider axis.
    if ((x + 32768) | (z + 32768)) as u32 >= 65536 {
        101 * 101 << 16
    } else {
        (x * x) as u32 + (z * z) as u32
    }
}

// Shared bounded step for signed binang differences and Q8 speed.
// Consume the exact remainder when smaller than the minimum step.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
fn approach(delta: i32, scale: i32, min: i32, max: i32) -> i32 {
    let distance = delta.abs();
    let step = (distance / scale).min(max).max(min).min(distance);
    if delta < 0 { -step } else { step }
}

impl Fairy {
    #[inline(always)]
    pub fn spawn(at: [i32; 3], r: &mut Random) -> Self {
        let mut fairy = Self {
            pos: [at[0] * 256, (at[1] + 40) * 256, at[2] * 256],
            flight: [at[0] as i16, 0, at[2] as i16],
            bob: 2560 + rand(r, 2560),
            rate: 512 + rand(r, 1048),
            heading: rand(r, 32767) - 16383,
            aim: 0,
            phase: 0,
            speed: 0,
            target: 0,
            delay: 0,
            mode: HOME,
            action: HOME,
            age: 0,
            pulse: 4096,
        };
        // Actor_Spawn clears xzDistToPlayer. EnElf_Init runs the first
        // func_80A0232C before the actor pass measures Link's distance.
        fairy.choose(0, r);
        fairy.delay = 0;
        fairy
    }

    // func_80A0214C can change the steering mode at the very end without
    // changing the action callback that runs on the following tick.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    #[optimize(size)]
    fn choose(&mut self, d: u32, r: &mut Random) {
        if self.delay > 0 {
            self.delay -= 1;
        } else if d < 2500 << 16 {
            if rand(r, 100) < 20 {
                self.mode = FLEE;
                self.action = FLEE;
                self.target = 512;
                self.speed = 384;
                self.delay = 4 + rand(r, 8) as u8;
            } else {
                self.delay = 10;
            }
        } else {
            // func_80A0214C uses the same ramp for probability and speed.
            // It reaches certainty at 51 units, not immediately past 50.
            let distance = crate::fixed::isqrt_u32(d).min(101 * 256) as i32;
            let chance = (distance - 50 * 256) * 19 + 256; // denominator 20 * 256
            if r.zero_one() * 5 < (chance as u32) << 13 {
                self.mode = SEEK;
                self.action = SEEK;
                self.target = (256 + (chance + 5) / 10) as i16;
                self.delay = 16 + rand(r, 16) as u8;
            } else {
                self.delay = 10;
            }
        }
        if rand(r, 100) < 10 {
            self.mode = WANDER;
            self.target = 128 + rand(r, 128);
            self.aim = rand(r, 32767) - 16383;
        }
    }

    #[inline(always)]
    fn steer(&mut self, link: [i32; 3], r: &mut Random) {
        let [x, _, z] = self.pos;
        let (hx, hz) = (self.flight[0] as i32 * 256 - x, self.flight[2] as i32 * 256 - z);
        let (dx, dz) = (link[0] - x, link[2] - z);
        let d = range_sq(dx, dz);
        // func_80A0232C forces a return when more than 100 units from home.
        if range_sq(hx, hz) > 10000 << 16 {
            self.mode = HOME;
            self.action = HOME;
            self.target = 384;
        } else if self.action == FLEE || self.action == SEEK {
            if self.action == SEEK {
                self.target = if d <= 900 << 16 { 128 } else { 512 };
            }
            if self.action == SEEK || d > 2500 << 16 {
                if self.delay > 0 {
                    self.delay -= 1;
                } else {
                    self.mode = WANDER;
                    self.action = WANDER;
                    self.target = 128 + rand(r, 256);
                    self.aim = rand(r, 32767) - 16383;
                }
            }
        } else {
            self.choose(d, r);
        }
        // Keep fixed::atan2s within its input range on distant targets.
        let shift = 8 * i32::from(d > 10000 << 16);
        let (dx, dz) = (dx >> shift, dz >> shift);
        let (angle, limit) = match self.mode {
            HOME => (yaw_of(hx, hz), 512),
            FLEE => (yaw_of(-dx, -dz), 1024),
            SEEK => (yaw_of(dx, dz), 512),
            _ => (self.aim, 128),
        };
        let delta = angle.wrapping_sub(self.heading);
        self.heading = self.heading.wrapping_add(approach(delta as i32, 10, 32, limit) as i16);
    }

    /// Returns true exactly once, when entering the healing action.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    #[optimize(size)]
    pub fn tick_q8(
        &mut self,
        link: [i32; 3],
        yaw: i16,
        waist: i32,
        can_heal: bool,
        r: &mut Random,
    ) -> bool {
        // func_80A0329C only counts free gameplay ticks. A message or
        // item cutscene must not consume the fairy’s remaining lifetime.
        self.age += u16::from(can_heal);
        if self.mode == SPIRAL {
            // func_80A03610. The same fields now hold orbit radius, height
            // and rise speed. A sixteenth of a turn per tick.
            let old = self.speed as i32;
            let radius = (old - ((old - 30 * 256) / 10).max(256)).max(30 * 256);
            self.speed = radius as i16;
            // Work in tenths. In the original, repeated float steps leave
            // the tick-36 speed just above -1, so it steps once more to -1.2.
            self.bob += self.aim;
            self.phase += 1;
            if self.phase <= 20 {
                self.aim += 1;
            } else if self.phase > 21 && self.aim > -12 {
                self.aim -= 2;
            }
            let offsets = [
                cos(self.heading) * radius >> 12,
                self.bob as i32 * 256 / 10,
                -sin(self.heading) * radius >> 12,
            ];
            self.heading = self.heading.wrapping_sub(4096);
            for i in 0..3 {
                // func_80A02C98 accelerates in X/Z by at most 1.5, in Y by 32.
                let goal = ((link[i] + offsets[i] - self.pos[i]) / 5).clamp(-5120, 5120);
                let step = if i == 1 { 8192 } else { 384 };
                let old = self.flight[i] as i32;
                let v = old + (goal - old).clamp(-step, step);
                self.flight[i] = v as i16;
                self.pos[i] += v * 3 / 2;
            }
            if self.bob > 0 && self.bob < 200 {
                self.pulse = self.bob as i32 * 4096 / 200;
            }
            if self.bob < -100 {
                self.pulse = -1;
            } else {
                #[cfg(target_arch="mips")]
                {
                    // EnElf's healing spiral refreshes NA_SE_EV_FIATY_HEAL
                    // every update. Both voices slide independently. The
                    // mixer retires them once the spiral disappears.
                    crate::navi::fairy_glint(self.pos, 32);
                    crate::sfx::hold_at(0x28A8, 256, 64);
                }
            }
            return false;
        }
        if rand(r, 100) < 5 {
            self.bob = 2560 + rand(r, 2560);
            self.rate = 512 + rand(r, 1024);
        }
        self.steer(link, r);
        let goal = (waist * 256 + (sin(self.phase) * self.bob as i32 >> 12) - self.pos[1]) / 5;
        self.phase = self.phase.wrapping_add(self.rate);
        let old = self.flight[1] as i32;
        let vy = old + (goal.clamp(-5120, 5120) - old).clamp(-384, 384);
        self.flight[1] = vy as i16;
        let old = self.speed as i32;
        let delta = self.target as i32 - old;
        let speed = old + approach(delta, 5, 3, 128);
        self.speed = speed as i16;
        let vx = sin(self.heading) * speed;
        let vz = cos(self.heading) * speed;
        self.pos[0] += vx * 3 >> 13;
        self.pos[1] += vy * 3 / 2;
        self.pos[2] += vz * 3 >> 13;
        #[cfg(target_arch="mips")]
        if matches!(self.mode,FLEE | SEEK) { crate::navi::fairy_glint(self.pos, 16); }
        let dy = self.pos[1] - link[1];
        if can_heal && dy > 0 && dy < 60 * 256 &&
            range_sq(self.pos[0] - link[0], self.pos[2] - link[2]) <= 2560 * 2560
        {
            self.mode = SPIRAL;
            self.heading = yaw;
            self.speed = 50 * 256;
            self.bob = 300;
            self.aim = 0;
            self.flight[0] = (vx >> 12) as i16;
            self.flight[2] = (vz >> 12) as i16;
            self.phase = 0;
            return true;
        }
        if self.age > 240 {
            self.pulse = (250 - i32::from(self.age)) * 4096 / 10;
        }
        false
    }
    pub fn expired(&self) -> bool {
        self.pulse < 0 || (self.mode != SPIRAL && self.age >= 250)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_and_free_flight_preserve_the_original_wrapped_yaw_step() {
        for limit in [128, 512, 1024] {
            for delta in i16::MIN..=i16::MAX {
                let mut heading = i16::MAX;
                crate::fixed::smooth_step_to_s(&mut heading, i16::MAX.wrapping_add(delta), 10, limit, 32);
                assert_eq!(heading.wrapping_sub(i16::MAX), approach(delta as i32, 10, 32, limit as i32) as i16);
            }
        }
    }

    #[test]
    fn fractional_distance_controls_the_seek_roll_and_launch_speed() {
        assert_eq!(range_sq(-32768, -32768), 1 << 31);
        assert!(range_sq(0, 65536) > 10000 << 16);
        let mut base = Fairy::spawn([0; 3], &mut Random(16));
        base.mode = HOME;
        base.action = HOME;
        for side in [-1, 1] {
            // Seed 3 draws ~0.462. At 50.25 the threshold is 0.2875.
            // At 50.5 it rises to 0.525 and the first speed target is 2.05.
            let mut f = base;
            f.steer([side * (50 * 256 + 64), 0, 0], &mut Random(3));
            assert_eq!((f.mode, f.delay), (HOME, 10));
            let mut f = base;
            f.steer([side * (50 * 256 + 128), 0, 0], &mut Random(3));
            assert_eq!((f.mode, f.target), (SEEK, 525));
            f.steer([side * 30 * 256, 0, 0], &mut Random(3));
            assert_eq!(f.target, 128);
            f.steer([side * (30 * 256 + 1), 0, 0], &mut Random(3));
            assert_eq!(f.target, 512);
            f.pos[0] = side * (100 * 256 + 1);
            f.steer([side * (1000 * 256), 0, 0], &mut Random(3));
            assert_eq!((f.mode, f.target), (HOME, 384));
        }
    }

    #[test]
    fn a_cutscene_does_not_use_up_the_remaining_fairy_time() {
        let mut r = Random(16);
        let mut f = Fairy::spawn([0; 3], &mut r);
        f.age = 249;
        let far = [500 * 256, 0, 0];
        for _ in 0..30 {
            assert!(!f.tick_q8(far, 0, 25, false, &mut r));
            assert!(!f.expired());
            assert_eq!(f.age, 249);
        }
        assert!(!f.tick_q8(far, 0, 25, true, &mut r));
        assert!(f.expired());
    }

    #[test]
    fn spawn_selects_an_action_before_measuring_link_and_only_resets_delay() {
        let mut r = Random(16);
        let mut f = Fairy::spawn([0; 3], &mut r);
        assert_eq!((f.mode, f.action, f.speed, f.delay), (FLEE, FLEE, 384, 0));
        f.steer([0, 0, 5 * 256], &mut r);
        assert_eq!(f.mode, FLEE);
        f.steer([0, 0, 51 * 256], &mut r);
        assert_eq!((f.mode, f.action), (WANDER, WANDER));

        // The last ten-percent roll can override the heading without
        // replacing the flee callback. That callback consumes no new roll
        // while the player remains close.
        let mut r = Random(19);
        let mut f = Fairy::spawn([0; 3], &mut r);
        assert_eq!((f.mode, f.action, f.speed, f.delay), (WANDER, FLEE, 384, 0));
        let before = r.0;
        f.steer([0, 0, 20 * 256], &mut r);
        assert_eq!(r.0, before);
    }

    #[test]
    fn contact_includes_exactly_ten_but_excludes_a_fraction_beyond() {
        let mut r = Random(1);
        for sign in [-1, 1] {
            for distance in [2560, 2561] {
                let mut fairy = Fairy::spawn([0; 3], &mut r);
                fairy.delay = 5;
                fairy.mode = HOME;
                fairy.action = HOME;
                fairy.target = 0;
                fairy.speed = 0;
                // Home hovering, with no horizontal movement on this tick.
                assert_eq!(
                    fairy.tick_q8([distance * sign, 0, 0], 0, 25, true, &mut r),
                    distance == 2560
                );
            }
        }
    }

    #[test]
    fn contact_after_cutscene_heals_once_and_spirals_out() {
        let mut r = Random(2);
        let mut fairy = Fairy::spawn([15, 0, 20], &mut r);
        assert_eq!(fairy.pos, [15 * 256, 40 * 256, 20 * 256]);
        assert!(!fairy.tick_q8([15, 0, 20].map(|v| v << 8), 0, 25, false, &mut r));
        assert!(fairy.tick_q8([15, 0, 20].map(|v| v << 8), 0, 25, true, &mut r));
        assert_eq!(HEAL, 128);
        let vx = fairy.flight[0];
        for tick in 1..=95 {
            assert!(!fairy.tick_q8([15, 0, 20].map(|v| v << 8), 0, 25, true, &mut r));
            if tick == 1 {
                assert_eq!(fairy.flight[0] - vx, 384);
            }
            if tick == 37 {
                assert_eq!((fairy.bob, fairy.aim), (590, -12));
            }
            if fairy.expired() {
                assert_eq!(tick, 95);
                return;
            }
        }
        panic!("the healing spiral must retire");
    }

    #[test]
    fn uncollected_fairy_shrinks_after_240_ticks_and_expires_at_250() {
        let mut r = Random(802);
        let mut fairy = Fairy::spawn([95, 0, 0], &mut r);
        for age in 1..=250 {
            assert!(!fairy.tick_q8([-500, 0, 0].map(|v| v << 8), 0, 24, true, &mut r));
            assert_eq!(fairy.expired(), age == 250);
            assert_eq!(fairy.pulse == 4096, age <= 240);
        }
    }
}
