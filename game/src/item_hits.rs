//! What Link's items do to other actors: the hit table of the seeds and the nut burst, and the fire contract.
//!
//! Plain data, no code or data pointers: an owner never depends on how the items are implemented.
//! The shape is the original's collision pass: every update an actor registers its AC (hurtable) shapes,
//! the items stage their AT (attack) shapes, and one pass at the end of the tick pairs them. The hit is
//! kept for the owner's NEXT update (`AC_HIT` is read a tick late in the original), and is consumed once.
//! The owner reads the attack's damage flags (`AcHit::dmg`, the original `DMG_*` bits) through its own
//! damage table, as `CollisionCheck_ApplyDamage` does. The blades are not in this table: a quad keeps only
//! its nearest AC (`Collider_QuadSetNearestAC`), which the owners' `nearest_sword` passes decide.
//!
//! Order of a tick: actors update (`take` last tick's hit, `register` a shape), the items update
//! (`stage_at`, `set_stick`), then [`ItemHits::end_tick`] resolves and clears the shapes.
//!
//! Fire: `Obj_Syokudai` and `Bg_Ydan_Sp` against Link's Deku Stick. [`ItemHits::flame_exchange`] is the
//! torch's side of that contract, [`ItemHits::burning_stick_tip`] the web's.

use crate::actor_owner::ActorOwner;
use crate::nf::W;

pub mod sign_geometry {
    /// Child sign placement, shared by the mesh, target point and cylinders.
    pub const CHILD_Y: i32 = -15;
    pub const COLLIDER_Y: i32 = CHILD_Y + 5;
    pub const FOCUS_Y: i32 = CHILD_Y + 44;
}

/// The original damage-flag bits (`collision_check.h`) of the attacks this table carries.
pub const DMG_DEKU_NUT: u32 = 1 << 0;
pub const DMG_SLINGSHOT: u32 = 1 << 2;
/// The bumper mask most enemy elements take (`0xFFCFFFFF`: everything but the shield and the mirror ray).
pub const DMG_DEFAULT: u32 = 0xFFCF_FFFF;

/// The original burn timer of a freshly lit stick (`Player.unk_860`), and the level a touch of a lit
/// torch refreshes it to.
pub const STICK_LIT: i16 = 210;
pub const STICK_REFRESH: i16 = 200;
/// How far (units) the stick tip reaches a flame, and the flame's height above the torch origin.
pub const FLAME_REACH: i32 = 20;
pub const FLAME_HEIGHT: i32 = 67;

const MAX_SHAPES: usize = 16;
const MAX_ATTACKS: usize = 4;
const MAX_HITS: usize = 6;
/// The longest step (units, per axis) one attack may travel in a tick; a longer one is not tested.
const MAX_STEP: i32 = 512;

/// An actor's hurtable shape, in world units: a cylinder (`Collider_UpdateCylinder`: `centre` is the bottom
/// centre) or, with `height` 0, a sphere about `centre` (a `JntSph` element). `accepts` is the element's `ac`
/// damage mask in the original bits; `element` is the owner's own index of it, handed back with the hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcShape {
    pub owner: ActorOwner,
    pub element: u8,
    pub centre: [i16; 3],
    pub radius: i16,
    pub height: i16,
    pub accepts: u32,
}

/// What an attack did to an actor, as its next update reads it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcHit {
    pub dmg: u32,
    pub damage: u8,
    pub element: u8,
    pub point: [i16; 3],
    /// The attack's flight (x, z) from where it was to where it is (its yaw is the seed's `world.rot.y`), zero for a standing cylinder.
    pub dir: [i16; 2],
}

/// A moving ball (a seed: `height` 0) from where it was to where it is, which ends on the first shape along
/// its path; or a standing cylinder at `to` (its bottom centre; the burst of a Deku Nut, `EnMFire1`), which
/// strikes every shape it touches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attack {
    pub from: [i16; 3],
    pub to: [i16; 3],
    pub radius: i16,
    pub height: i16,
    pub dmg: u32,
    pub damage: u8,
    /// The caller's own tag; [`ItemHits::attack_result`] answers for it.
    pub tag: u8,
}

/// The torch's reading of one touch between its flame and Link's stick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FireTouch {
    /// No ignition (no contact, or only a timer refresh).
    None,
    /// The stick caught fire from a lit torch (play the ignition sound once).
    StickLit,
    /// The burning stick lights this torch: it sets its own switch and timer.
    LightTorch,
}

pub struct ItemHits {
    shapes: [Option<AcShape>; MAX_SHAPES],
    attacks: [Option<Attack>; MAX_ATTACKS],
    hits: [Option<(ActorOwner, AcHit)>; MAX_HITS],
    /// Per attack tag (0..MAX_ATTACKS) the owner the last pass hit.
    results: [Option<ActorOwner>; MAX_ATTACKS],
    tip: Option<[i32; 3]>,
    burn: i16,
}

impl ItemHits {
    pub const fn new() -> Self {
        Self {
            shapes: [None; MAX_SHAPES],
            attacks: [None; MAX_ATTACKS],
            hits: [None; MAX_HITS],
            results: [None; MAX_ATTACKS],
            tip: None,
            burn: 0,
        }
    }

    /// `CollisionCheck_SetAC`: an actor offers its shape for this tick. False when the table is full.
    #[optimize(size)]
    pub fn register(&mut self, shape: AcShape) -> bool {
        match self.shapes.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(shape);
                true
            }
            None => false,
        }
    }

    /// EnGs_Update and EnKanban_Update consume the last pass before offering
    /// their cylinder again. Link is a child, so a sign is 15 lower than its
    /// placement and its collider has a +5 shift. A seed hits either target.
    /// A nut's burst cuts the sign but does nothing to a stone.
    #[inline(always)]
    pub fn forest_prop(&mut self, owner: ActorOwner, mut centre: [i16; 3], sign: bool) -> bool {
        let hit = self.take(owner).is_some();
        let (radius, height, accepts) = if sign {
            centre[1] = centre[1].wrapping_add(sign_geometry::COLLIDER_Y as i16);
            (20, 50, DMG_SLINGSHOT | DMG_DEKU_NUT)
        } else {
            (21, 48, DMG_SLINGSHOT)
        };
        self.register(AcShape { owner, element: 0, centre, radius, height, accepts });
        hit
    }

    /// The hit this actor took in the previous pass, once.
    #[optimize(size)]
    pub fn take(&mut self, owner: ActorOwner) -> Option<AcHit> {
        let slot = self.hits.iter_mut().find(|slot| matches!(slot, Some((o, _)) if *o == owner))?;
        slot.take().map(|(_, hit)| hit)
    }

    /// An item offers an attack for this tick's pass. False when too many are staged.
    #[optimize(size)]
    pub fn stage_at(&mut self, attack: Attack) -> bool {
        match self.attacks.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(attack);
                true
            }
            None => false,
        }
    }

    /// Test builds: the middle of the registered shape nearest to `from` (world units), for the aim hook.
    #[cfg(feature = "itemtest")]
    pub fn nearest_centre(&self, from: [i32; 3]) -> Option<[i32; 3]> {
        let middle = |s: &AcShape| [i32::from(s.centre[0]), i32::from(s.centre[1]) + i32::from(s.height) / 2, i32::from(s.centre[2])];
        let far = |c: [i32; 3]| (0..3).map(|k| (c[k] - from[k]) * (c[k] - from[k])).sum::<i32>();
        self.shapes.iter().flatten().map(middle).min_by_key(|&c| far(c))
    }

    /// The owner the staged attack with this tag hit in the last pass (a seed ends on it).
    #[optimize(size)]
    pub fn attack_result(&self, tag: u8) -> Option<ActorOwner> {
        self.results.get(usize::from(tag)).copied().flatten()
    }

    /// The pass: pair the staged attacks with the registered shapes, keep the hits for the next
    /// updates, and clear both lists. A ball hits the first shape along its path that accepts its
    /// damage type and overlaps it, a standing cylinder every one it overlaps; one shape takes at most
    /// one hit per pass.
    #[optimize(size)]
    pub fn end_tick(&mut self) {
        self.hits = [None; MAX_HITS];
        self.results = [None; MAX_ATTACKS];
        for index in 0..MAX_ATTACKS {
            let Some(attack) = self.attacks[index].take() else { continue };
            while let Some((slot, point)) = self.first_contact(&attack) {
                let Some(shape) = self.shapes[slot].take() else { break };
                self.results[usize::from(attack.tag) % MAX_ATTACKS] = Some(shape.owner);
                if let Some(free) = self.hits.iter_mut().find(|h| h.is_none()) {
                    *free = Some((shape.owner, AcHit { dmg: attack.dmg, damage: attack.damage, element: shape.element, point, dir: [attack.to[0].wrapping_sub(attack.from[0]), attack.to[2].wrapping_sub(attack.from[2])] }));
                }
                if attack.height == 0 {
                    break;
                }
            }
        }
        self.shapes = [None; MAX_SHAPES];
    }

    #[optimize(size)]
    fn first_contact(&self, attack: &Attack) -> Option<(usize, [i16; 3])> {
        let delta: [i32; 3] = core::array::from_fn(|k| i32::from(attack.to[k]) - i32::from(attack.from[k]));
        if delta.iter().any(|d| d.abs() > MAX_STEP) {
            return None;
        }
        let longest = delta.iter().map(|d| d.abs()).max().unwrap_or(0);
        // A step of at most 16 units: no shape in the Deku Tree is thinner than that. A cylinder does not move.
        let steps = if attack.height != 0 { 0 } else { (1 + longest / 16).min(32) };
        let r = i32::from(attack.radius);
        for step in 0..=steps {
            let at: [i32; 3] = if steps == 0 {
                attack.to.map(i32::from)
            } else {
                core::array::from_fn(|k| i32::from(attack.from[k]) + delta[k] * step / steps)
            };
            // The attack's vertical span: the ball's, or the cylinder's from its bottom up.
            let (low, high) = if attack.height != 0 { (at[1], at[1] + i32::from(attack.height)) } else { (at[1] - r, at[1] + r) };
            for (slot, shape) in self.shapes.iter().enumerate() {
                let Some(shape) = shape else { continue };
                if shape.accepts & attack.dmg == 0 {
                    continue;
                }
                let reach = i32::from(shape.radius) + r;
                let dx = at[0] - i32::from(shape.centre[0]);
                let dz = at[2] - i32::from(shape.centre[2]);
                if dx.abs() > reach || dz.abs() > reach {
                    continue;
                }
                let y = i32::from(shape.centre[1]);
                let inside = if shape.height == 0 && attack.height == 0 {
                    // Ball against sphere.
                    let dy = at[1] - y;
                    dx * dx + dy * dy + dz * dz <= reach * reach
                } else {
                    // Against a cylinder (or a sphere seen by a cylinder): across, then the vertical spans overlap.
                    let (bottom, top) = if shape.height == 0 { (y - i32::from(shape.radius), y + i32::from(shape.radius)) } else { (y, y + i32::from(shape.height)) };
                    dx * dx + dz * dz <= reach * reach && high >= bottom && low <= top
                };
                if inside {
                    return Some((slot, at.map(|v| v as i16)));
                }
            }
        }
        None
    }

    // ---- fire ----

    /// The items publish the stick every tick: its tip in world units (`None` when no stick is held)
    /// and its burn timer (0 not burning).
    #[optimize(size)]
    pub fn set_stick(&mut self, tip: Option<[i32; 3]>, burn: i16) {
        self.tip = tip;
        self.burn = burn;
    }

    /// The burn timer, as the torches may have refreshed it.
    #[optimize(size)]
    pub fn stick_burn(&self) -> i16 {
        self.burn
    }

    /// The web's reading: the tip of a burning stick (`Bg_Ydan_Sp` takes its burn position from it).
    #[optimize(size)]
    pub fn burning_stick_tip(&self) -> Option<[W; 3]> {
        match self.tip {
            Some(tip) if self.burn != 0 => Some(tip.map(W::units)),
            _ => None,
        }
    }

    /// BgYdanSp_FloorWebIdle tests a cylinder ending at the moving web surface.
    /// Keep Q8 through the inclusive bounds so a wobble cannot round into a hit.
    #[optimize(size)]
    pub fn burning_stick_at_floor_web(&self, web: [W; 3]) -> Option<[W; 3]> {
        let tip = self.burning_stick_tip()?;
        let below = web[1].0 - tip[1].0;
        if !(0..=W::units(50).0).contains(&below) {
            return None;
        }
        let dx = tip[0].0 - web[0].0;
        let dz = tip[2].0 - web[2].0;
        let radius = W::units(70).0;
        // Bound both factors before squaring. Two squared Q8 radii fit i32.
        if dx.abs() > radius || dz.abs() > radius || dx * dx + dz * dz > radius * radius {
            return None;
        }
        Some(tip)
    }

    /// One torch, once a tick, after the items published the stick. `torch_pos` is the torch actor's
    /// position (the flame is `FLAME_HEIGHT` above it). A zero refresh means a golden
    /// stand, which a stick can neither light nor refresh. Negative timers are permanent.
    #[optimize(size)]
    pub fn flame_exchange(&mut self, torch_pos: [i32; 3], timer: &mut i16, refresh: i16) -> FireTouch {
        let Some(tip) = self.tip else { return FireTouch::None };
        let d = [tip[0] - torch_pos[0], tip[1] - torch_pos[1] - FLAME_HEIGHT, tip[2] - torch_pos[2]];
        if d.iter().any(|v| v.abs() >= FLAME_REACH) || d[0] * d[0] + d[1] * d[1] + d[2] * d[2] >= FLAME_REACH * FLAME_REACH {
            return FireTouch::None;
        }
        if *timer != 0 {
            // ObjSyokudai_Update refreshes the stand even when the stick already burns.
            // The actor decrements its timer once after processing the exchange.
            if *timer > 0 && *timer < refresh {
                *timer = refresh;
            }
            if self.burn == 0 {
                self.burn = STICK_LIT;
                return FireTouch::StickLit;
            }
        } else if refresh == 0 || self.burn == 0 {
            return FireTouch::None;
        }
        self.burn = self.burn.max(STICK_REFRESH);
        if *timer == 0 { FireTouch::LightTorch } else { FireTouch::None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(slot: u8) -> ActorOwner {
        ActorOwner { profile: 0x1a2, slot, generation: 1 }
    }

    fn eye(slot: u8, accepts: u32) -> AcShape {
        AcShape { owner: owner(slot), element: 0, centre: [100, 0, 0], radius: 12, height: 20, accepts }
    }

    fn seed(from: [i16; 3], to: [i16; 3]) -> Attack {
        Attack { from, to, radius: 4, height: 0, dmg: DMG_SLINGSHOT, damage: 1, tag: 0 }
    }

    #[test]
    fn a_seed_hits_the_shape_that_accepts_it_and_the_owner_reads_it_once() {
        let mut t = ItemHits::new();
        assert!(t.register(eye(1, 0x0001_F824)));
        assert!(t.stage_at(seed([0, 10, 0], [120, 10, 0])));
        t.end_tick();
        assert_eq!(t.attack_result(0), Some(owner(1)));
        let hit = t.take(owner(1)).expect("hit");
        assert_eq!((hit.dmg, hit.damage), (DMG_SLINGSHOT, 1));
        assert!(hit.point[0] >= 84 && hit.point[0] <= 120);
        assert_eq!(t.take(owner(1)), None);
    }

    #[test]
    fn a_shape_that_does_not_accept_the_damage_type_is_passed_through() {
        let mut t = ItemHits::new();
        // The torch flame mask 0x00020820 has no slingshot bit.
        t.register(eye(2, 0x0002_0820));
        t.stage_at(seed([0, 10, 0], [120, 10, 0]));
        t.end_tick();
        assert_eq!(t.attack_result(0), None);
        assert_eq!(t.take(owner(2)), None);
    }

    #[test]
    fn the_first_shape_along_the_path_wins_and_shapes_do_not_persist() {
        let mut t = ItemHits::new();
        let mut far = eye(4, DMG_SLINGSHOT);
        far.centre = [110, 0, 0];
        t.register(far);
        t.register(eye(3, DMG_SLINGSHOT));
        t.stage_at(Attack { from: [0, 10, 0], to: [90, 10, 0], ..seed([0; 3], [0; 3]) });
        t.end_tick();
        // The path ends at x 90: inside the near shape (100 +- 16), short of the far one (110 +- 16 starts at 94).
        assert_eq!(t.attack_result(0), Some(owner(3)));
        // Next tick the shapes are gone: nothing to hit unless they register again.
        t.stage_at(seed([0, 10, 0], [120, 10, 0]));
        t.end_tick();
        assert_eq!(t.attack_result(0), None);
    }

    #[test]
    fn height_and_a_fast_step_are_respected() {
        let mut t = ItemHits::new();
        t.register(eye(1, DMG_SLINGSHOT));
        t.stage_at(seed([0, 60, 0], [120, 60, 0]));
        t.end_tick();
        assert_eq!(t.attack_result(0), None);
        t.register(eye(1, DMG_SLINGSHOT));
        // A step above the limit is not tested rather than overflowing.
        t.stage_at(seed([-10000, 10, 0], [10000, 10, 0]));
        t.end_tick();
        assert_eq!(t.attack_result(0), None);
        // Fast but inside the limit: the whole path is walked, not just its end.
        t.register(eye(1, DMG_SLINGSHOT));
        t.stage_at(seed([0, 10, 0], [200, 10, 0]));
        t.end_tick();
        assert_eq!(t.attack_result(0), Some(owner(1)));
    }

    #[test]
    fn a_seed_meets_a_sphere_only_inside_it_and_names_the_element() {
        let mut t = ItemHits::new();
        // A Deku Baba's head: a sphere of radius 15 about (100, 40, 0), element 0 of its JntSph.
        let head = AcShape { owner: owner(5), element: 0, centre: [100, 40, 0], radius: 15, height: 0, accepts: DMG_DEFAULT };
        t.register(head);
        // Past the corner of the bounding box (within 19 on each axis, 19.8 away): no contact.
        t.stage_at(seed([86, 54, -200], [86, 54, 200]));
        t.end_tick();
        assert_eq!(t.attack_result(0), None);
        t.register(AcShape { element: 3, ..head });
        t.stage_at(seed([90, 40, -200], [90, 40, 200]));
        t.end_tick();
        let hit = t.take(owner(5)).expect("hit");
        assert_eq!((hit.element, hit.dmg), (3, DMG_SLINGSHOT));
    }

    #[test]
    fn a_nut_burst_strikes_every_shape_it_touches_that_takes_a_nut() {
        let mut t = ItemHits::new();
        // Gohma's eye (a sphere), two larvae (cylinders), a Skullwalltula that takes no nut, a larva out of reach.
        t.register(AcShape { owner: owner(1), element: 0, centre: [0, 210, 0], radius: 20, height: 0, accepts: DMG_DEFAULT });
        t.register(AcShape { owner: owner(2), element: 0, centre: [150, 0, 0], radius: 15, height: 30, accepts: DMG_DEFAULT });
        t.register(AcShape { owner: owner(3), element: 0, centre: [-150, 10, 60], radius: 15, height: 30, accepts: DMG_DEFAULT });
        t.register(AcShape { owner: owner(4), element: 0, centre: [0, 0, 100], radius: 16, height: 0, accepts: 0xFFC3_FFFE });
        t.register(AcShape { owner: owner(6), element: 0, centre: [400, 0, 0], radius: 15, height: 30, accepts: DMG_DEFAULT });
        let burst = Attack { from: [0, 0, 0], to: [0, 0, 0], radius: 200, height: 200, dmg: DMG_DEKU_NUT, damage: 0, tag: 1 };
        t.stage_at(burst);
        t.end_tick();
        for struck in [1, 2, 3] {
            assert_eq!(t.take(owner(struck)).map(|h| h.dmg), Some(DMG_DEKU_NUT));
        }
        assert_eq!(t.take(owner(4)), None);
        assert_eq!(t.take(owner(6)), None);
        // Risen 15 units, the eye is above the burst (225 - 20 > 200).
        t.register(AcShape { owner: owner(1), element: 0, centre: [0, 225, 0], radius: 20, height: 0, accepts: DMG_DEFAULT });
        t.stage_at(burst);
        t.end_tick();
        assert_eq!(t.take(owner(1)), None);
    }

    #[test]
    fn a_lit_torch_lights_the_stick_and_a_burning_stick_lights_a_torch() {
        let mut t = ItemHits::new();
        let torch = [500, 0, 300];
        t.set_stick(Some([505, FLAME_HEIGHT, 305]), 0);
        assert_eq!(t.burning_stick_tip(), None);
        // Out of reach, then in reach of an unlit torch with an unlit stick: nothing.
        assert_eq!(t.flame_exchange([900, 0, 300], &mut -1, 100), FireTouch::None);
        assert_eq!(t.flame_exchange(torch, &mut 0, 100), FireTouch::None);
        assert_eq!(t.flame_exchange(torch, &mut -1, 100), FireTouch::StickLit);
        assert_eq!(t.stick_burn(), STICK_LIT);
        assert!(t.burning_stick_tip().is_some());
        // The stick burnt down below 200 and touches the torch again: refreshed, no second ignition.
        t.set_stick(Some([505, FLAME_HEIGHT, 305]), 120);
        assert_eq!(t.flame_exchange(torch, &mut -1, 100), FireTouch::None);
        assert_eq!(t.stick_burn(), STICK_REFRESH);
        // A burning stick against an unlit torch lights it (when it can be lit), and not otherwise.
        t.set_stick(Some([505, FLAME_HEIGHT, 305]), 90);
        assert_eq!(t.flame_exchange(torch, &mut 0, 0), FireTouch::None);
        assert_eq!(t.flame_exchange(torch, &mut 0, 100), FireTouch::LightTorch);
        assert_eq!(t.stick_burn(), STICK_REFRESH);
    }

    #[test]
    fn room_six_contact_tops_up_the_timed_stand_without_another_ignition() {
        let mut hits = ItemHits::new();
        let torch = [-1966, -760, 964];
        let tip = Some([-1966, -760 + FLAME_HEIGHT, 964]);
        // Obj_Syokudai 0x1083 has time scale 2. A fresh flame starts at 210,
        // but another touch restores only 200 before the actor decrements it.
        let mut timer = 1;
        hits.set_stick(tip, 120);
        assert_eq!(hits.flame_exchange(torch, &mut timer, 200), FireTouch::None);
        assert_eq!((timer, hits.stick_burn()), (200, 200));
        timer = 20;
        hits.set_stick(tip, 0);
        assert_eq!(hits.flame_exchange(torch, &mut timer, 200), FireTouch::StickLit);
        assert_eq!((timer, hits.stick_burn()), (200, STICK_LIT));
        for (before, refresh) in [(210, 200), (-1, 200), (1, 0)] {
            timer = before;
            assert_eq!(hits.flame_exchange(torch, &mut timer, refresh), FireTouch::None);
            assert_eq!(timer, before);
        }
        timer = 1;
        hits.set_stick(Some([-1946, -760 + FLAME_HEIGHT, 964]), 120);
        assert_eq!(hits.flame_exchange(torch, &mut timer, 200), FireTouch::None);
        assert_eq!((timer, hits.stick_burn()), (1, 120));
    }

    #[test]
    fn kneeling_tip_above_a_sagging_web_cannot_light_it() {
        let mut t = ItemHits::new();
        let y = W::ratio(-1641, 2);
        t.set_stick(Some([-635, -820, 0]), 40);
        assert!(t.burning_stick_at_floor_web([W::units(-635), y, W::ZERO]).is_none());
    }

    #[test]
    fn floor_web_matches_the_original_cylinder_at_both_edges() {
        let mut t = ItemHits::new();
        for (x, z) in [(0, 0), (42, 56), (42, 57), (-70, 0), (0, 71), (9000, -9000)] {
            for y in [-51, -50, -49, -1, 0, 1] {
                t.set_stick(Some([x, y, z]), 1);
                for wobble in [-255, -128, -1, 0, 1, 128, 255] {
                    let web = [W::ZERO, W(wobble), W::ZERO];
                    let dy = y as f32 - (wobble as f32 / 256.0 - 50.0);
                    let inside = x * x + z * z <= 70 * 70 && (0.0..=50.0).contains(&dy);
                    assert_eq!(t.burning_stick_at_floor_web(web), inside.then(|| [x, y, z].map(W::units)));
                }
            }
        }
    }

    #[test]
    fn a_burning_stick_is_in_range_of_a_web_below_its_tip() {
        let mut t = ItemHits::new();
        let web = [W::ZERO; 3];
        t.set_stick(Some([30, -20, 40]), 100);
        assert!(t.burning_stick_at_floor_web(web).is_some());
        // Above the range, below the web, too far across, or not burning.
        t.set_stick(Some([30, 10, 40]), 100);
        assert!(t.burning_stick_at_floor_web(web).is_none());
        t.set_stick(Some([30, -60, 40]), 100);
        assert!(t.burning_stick_at_floor_web(web).is_none());
        t.set_stick(Some([60, -20, 60]), 100);
        assert!(t.burning_stick_at_floor_web(web).is_none());
        t.set_stick(Some([30, -20, 40]), 0);
        assert!(t.burning_stick_at_floor_web(web).is_none());
    }

    #[test]
    fn the_flame_reach_is_a_sphere_of_twenty_units() {
        let mut t = ItemHits::new();
        t.set_stick(Some([14, FLAME_HEIGHT + 14, 14]), 50);
        // sqrt(3) * 14 = 24.2: outside although every axis is inside.
        assert_eq!(t.flame_exchange([0, 0, 0], &mut 0, 100), FireTouch::None);
        t.set_stick(Some([11, FLAME_HEIGHT + 11, 11]), 50);
        assert_eq!(t.flame_exchange([0, 0, 0], &mut 0, 100), FireTouch::LightTorch);
    }
}
