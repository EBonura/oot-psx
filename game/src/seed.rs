//! The Slingshot's seed: `En_Arrow` with `ARROW_SEED` (z_en_arrow.c). Shot at speed 80 along the aim, it lives 15
//! updates, falls with gravity -0.4 for the last seven, ends on the first wall or floor its path crosses (or on
//! the actor it touched) and strikes for one point of damage (`DMG_SLINGSHOT`). The updates run at the game's
//! 20 Hz, and `Actor_UpdatePos` moves by 1.5 of the 30 Hz step, as the Deku Nut in the lair does.
//!
//! Positions are world units in Q8 (the Player's format). Nothing here reads the scene: the caller traces the path.
use crate::{item_hits, nf};

/// `Actor_SetProjectileSpeed(&this->actor, 80.0f)`.
pub const SPEED: i32 = 80;
/// `this->timer = 15`.
pub const LIFE: i8 = 15;
/// `this->actor.gravity = -0.4f` once the timer is under 7.2, in Q8 per update.
pub const GRAVITY_Q8: i32 = -102;
/// `minVelocityY` of the init chain (-150 units an update), Q8.
pub const MIN_VY_Q8: i32 = -150 * 256;
/// The seed\'s damage (`atDmgInfo.damage`).
pub const DAMAGE: u8 = 1;

/// What one update of the seed ended in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// Flying on; the segment is from the previous position to the new one.
    Flying { from: [i32; 3], to: [i32; 3] },
    /// The timer ran out (killed without a sound).
    Expired,
    /// The path crossed the scene at this point (`func_8002F9EC`, the `NA_SE_IT_SLING_REFLECT` stone burst).
    Wall { from: [i32; 3], to: [i32; 3] },
}

impl Step {
    /// A solid surface can also be an actor, as with the falling ladder.
    /// Register the segment up to the first surface, never the part behind it.
    #[inline]
    pub fn stage(self, hits: &mut item_hits::ItemHits, tag: u8) {
        let (from, to) = match self {
            Step::Flying { from, to } | Step::Wall { from, to } => (from, to),
            Step::Expired => return,
        };
        let units = |p: [i32; 3]| p.map(|v| v as i16);
        hits.stage_at(item_hits::Attack {
            from: units(from), to: units(to), radius: 4, height: 0,
            dmg: item_hits::DMG_SLINGSHOT, damage: DAMAGE, tag,
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Seed {
    pub pos: [i32; 3],
    pub yaw: i16,
    speed: i32,
    vy: i32,
    timer: i8,
}

impl Seed {
    /// A seed leaving `pos` (Q8 world units) along `yaw`, aimed `pitch` (Q16 angle, positive looking up).
    /// `Actor_SetProjectileSpeed`: `speed = 80 cos(rot.x)`, `velocity.y = -80 sin(rot.x)` with `rot.x = -pitch`.
    #[optimize(size)]
    pub fn new(pos: [i32; 3], yaw: i16, pitch: i16) -> Self {
        Self {
            pos,
            yaw,
            speed: (SPEED * 256 * nf::cos_q15(pitch)) >> 15,
            vy: (SPEED * 256 * nf::sin_q15(pitch)) >> 15,
            timer: LIFE,
        }
    }

    /// Halfway back along the last update's path, in units: where `EnArrow_Fly` puts a seed that touched an actor.
    #[optimize(size)]
    pub fn halfway(&self) -> [i32; 3] {
        let back = |v: i32| v * 3 / 4;
        [
            (self.pos[0] - back((self.speed * nf::sin_q15(self.yaw)) >> 15)) >> 8,
            (self.pos[1] - back(self.vy)) >> 8,
            (self.pos[2] - back((self.speed * nf::cos_q15(self.yaw)) >> 15)) >> 8,
        ]
    }

    /// One `EnArrow_Fly`. `trace(from, to)` answers the first crossing of the scene between two world points
    /// (units, not Q8), or none. The seed first loses a tick of life; at zero it is gone.
    #[optimize(size)]
    pub fn step(&mut self, mut trace: impl FnMut([i32; 3], [i32; 3]) -> Option<[i32; 3]>) -> Step {
        self.timer -= 1;
        if self.timer <= 0 {
            return Step::Expired;
        }
        let gravity = if self.timer <= 7 { GRAVITY_Q8 } else { 0 };
        self.vy = (self.vy + gravity).max(MIN_VY_Q8);
        let from = self.pos;
        self.pos[0] += ((self.speed * nf::sin_q15(self.yaw)) >> 15) * 3 / 2;
        self.pos[2] += ((self.speed * nf::cos_q15(self.yaw)) >> 15) * 3 / 2;
        self.pos[1] += self.vy * 3 / 2;
        let units = |p: [i32; 3]| p.map(|v| v >> 8);
        match trace(units(from), units(self.pos)) {
            Some(hit) => {
                self.pos = hit.map(|v| v << 8);
                Step::Wall { from: units(from), to: hit }
            }
            None => Step::Flying { from: units(from), to: units(self.pos) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_two_ladder_receives_the_last_segment_but_not_through_a_wall() {
        use crate::actor_owner::ActorOwner;
        let owner = ActorOwner { profile: 0x51, slot: 0, generation: 1 };
        // Last position and surface contact recorded in the 2 MiB cold route.
        for (surface, expected) in [([-1064, 604, 1062], true), ([-1090, 597, 1089], false)] {
            let mut hits = item_hits::ItemHits::new();
            assert!(hits.register(item_hits::AcShape {
                owner, element: 0, centre: [-1066, 560, 1066], radius: 16, height: 135,
                accepts: item_hits::DMG_SLINGSHOT,
            }));
            let mut moving = Seed::new([-284331, 151528, 284245], 24576, 2100);
            let step = moving.step(|from, _| {
                assert_eq!(from, [-1111, 591, 1110]);
                Some(surface)
            });
            step.stage(&mut hits, 0);
            hits.end_tick();
            assert_eq!(hits.take(owner).is_some(), expected);
            assert!(hits.take(owner).is_none());
        }
    }

    #[test]
    fn a_level_shot_travels_120_units_an_update_for_fourteen_updates() {
        let mut seed = Seed::new([0, 0, 0], 0, 0);
        let mut last = [0; 3];
        let mut flights = 0;
        loop {
            match seed.step(|_, _| None) {
                Step::Flying { to, .. } => {
                    flights += 1;
                    last = to;
                }
                Step::Expired => break,
                Step::Wall { .. } => panic!("no wall"),
            }
        }
        // 15 updates of life: 14 flights, then the expiry.
        assert_eq!(flights, 14);
        // 80 units at 20 Hz is 120 per update along +Z (yaw 0): 1680 minus the rounding of the Q15 table.
        assert!((1670..=1680).contains(&last[2]), "{last:?}");
        assert_eq!(last[0], 0);
        // Gravity bites only for the last seven updates: a little under a metre of drop.
        assert!(last[1] < 0 && last[1] > -80, "{last:?}");
    }

    #[test]
    fn the_pitch_lifts_or_lowers_the_shot_and_a_wall_ends_it_at_the_hit() {
        let mut up = Seed::new([0, 0, 0], 0, 4000);
        let Step::Flying { to, .. } = up.step(|_, _| None) else { panic!() };
        assert!(to[1] > 20 && to[2] > 100, "{to:?}");
        let mut down = Seed::new([0, 0, 0], 0, -4000);
        let Step::Flying { to, .. } = down.step(|_, _| None) else { panic!() };
        assert!(to[1] < -20, "{to:?}");
        let mut wall = Seed::new([0, 0, 0], 0x4000, 0);
        let Step::Wall { from: [0, 0, 0], to: at } = wall.step(|from, to| {
            assert_eq!(from, [0, 0, 0]);
            assert!(to[0] > 100);
            Some([60, 0, 0])
        }) else { panic!() };
        assert_eq!(at, [60, 0, 0]);
        assert_eq!(wall.pos, [60 << 8, 0, 0]);
    }
}
