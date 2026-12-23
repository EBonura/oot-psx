//! Original placed EnKarebaba action state and dying movement.
use psx_math::Wide;
use crate::{actors::Entry, nf::{S, Sq, W}};
#[path = "karebaba_sin.rs"]
pub(crate) mod native;
pub const ACTOR_ID: u16 = 0x00C7;
/// CollisionCheck_NoSharedFlags tests the AT flags against this stage's AC mask
/// before either quad can take the nearest hit from another owner.
#[inline(always)]
pub fn accepts_blade(mask: u32, blade: u32) -> bool {
    mask & blade != 0
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage { Grow, Idle, Awaken, Upright, Spin, Retract, Dying, DeadItemDrop, Dead, Regrow }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event { None, AwakenFastChomp, AdvanceFastChomp, Upright, Spin, RetractFastChomp, Dying, Land, Stick, Dead, Regrow }
/// EnKarebaba_Upright and EnKarebaba_Spin check the chomp clip after
/// advancing, before handling a hit. Its 24 frames advance by four from
/// zero, so both Animation_OnFrame markers are reached exactly.
#[inline(always)]
pub fn chomp(stage: Stage, frame: S) -> bool {
    matches!(stage, Stage::Upright | Stage::Spin) && (frame == S::ZERO || frame == S::int(12))
}

#[inline(always)]
pub fn cue(event: Event) -> Option<u16> {
    match event {
        Event::AwakenFastChomp => Some(0x39E2),
        Event::Dying => Some(0x3862),
        Event::Land => Some(0x387B),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct NeedsNextRuntime;
#[repr(C)]
pub struct State {
    /// Home and world position, Q8. `scale` is the actor scale in millionths (0.005 is 5000).
    pub home: [W; 3], pub pos: [W; 3], pub scale: i32,
    pub damage_mask: u32,
    pub pitch: i16, pub yaw: i16, pub params: i16,
    pub body_radius: i16, pub body_height: i16,
    pub head_radius: i16, pub head_height: i16,
    pub stage: Stage, pub hard: bool,
    pub speed: S, pub velocity_y: S, pub movement_yaw: i16,
}
/// `EffectSsHahen_SpawnBurst(play, at, 3, 0, 12, 5, count, HAHEN_OBJECT_DEFAULT, 10, NULL)`.
fn leaves(at: [W; 3], count: u8) {
    crate::death_fx::burst(at.map(|w| w.0), 3 * 256, 12, 5, count, 10);
}

/// The stem rise while growing: `14 * (params * 0.05)` units, i.e. 0.7 per tick.
fn grow_rise(params: i16) -> W {
    W(crate::wdiv::div_nearest(Wide::mul(i32::from(params), 1792), 10))
}
impl State {
    /// EnKarebaba_Update publishes its body after running the action. The
    /// cylinder stays at the spawn point even while the head rises and spins.
    /// Only the short hard body accepts a seed or a nut. The former ends on
    /// contact in En_Arrow. Idle, Awaken and Retract never consume AC_HIT,
    /// so neither attack should be forwarded to the blade's death latch.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn register_items(&self, owner: crate::actor_owner::ActorOwner, hits: &mut crate::item_hits::ItemHits) {
        use crate::item_hits::{AcShape, DMG_DEKU_NUT, DMG_SLINGSHOT};
        let accepts = self.damage_mask & (DMG_SLINGSHOT | DMG_DEKU_NUT);
        if accepts != 0 && matches!(self.stage, Stage::Idle | Stage::Awaken | Stage::Retract) {
            // Home is always the integer placement, unlike the moving head.
            let centre = self.home.map(|p| (p.0 >> 8) as i16);
            hits.register(AcShape { owner, element: 0, centre,
                radius: self.body_radius, height: self.body_height, accepts });
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn from_entry(entry: &Entry) -> Option<Self> {
        if entry.id != ACTOR_ID { return None; }
        let home = entry.pos().map(W::units);
        Some(Self { home, pos: [home[0],home[1]+W::units(14),home[2]],
            scale: if entry.params == 0 { 0 } else { 5000 },
            damage_mask: 0xFFCFFFFF, pitch: -0x4000, yaw: entry.rot_y,
            params: entry.params as i16, body_radius: 7, body_height: 25,
            head_radius: 4, head_height: 25,
            stage: if entry.params == 0 { Stage::Grow } else { Stage::Idle }, hard: true,
            speed: S::ZERO, velocity_y: S::ZERO, movement_yaw: entry.rot_y })
    }
    /// Receive Actor's actual cached distances, without replacing its float
    /// distance calculation. Animation events bind original bank clip1:
    /// Awaken sets speed4/start0/end23/loop/morph-3 and plays NA_SE_EN_DUMMY482;
    /// Advance and Upright update that same native animation before this
    /// action's motion; Upright additionally applies the native collider setup.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn tick(&mut self, xz_distance: W, y_distance: W, adult: bool)
        -> Result<Event, NeedsNextRuntime> {
        self.tick_collision(xz_distance,y_distance,adult,false)
    }
    /// ac_hit is the actual preceding body AC_HIT, not a proximity substitute.
    /// Dying emits native setup: gravity-0.8, velocityY4, speed3,
    /// movement yaw=shape yaw+0x8000, finishing blow and death sound/flags.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn tick_collision(&mut self, xz_distance: W, y_distance: W, adult: bool, ac_hit: bool)
        -> Result<Event, NeedsNextRuntime> {
        self.tick_world(xz_distance,y_distance,adult,ac_hit,false,false,false)
    }
    /// z_actor.c:1098,1125,2487 and z_en_karebaba.c:249,280. Keep Link's
    /// fractional position and test the squared radius before rounding.
    /// Upright alone measures its retreat from home rather than world.
    #[inline(always)]
    pub fn tick_player(&mut self, player_q8: [i32; 3], ac_hit: bool, ground_touch: bool,
        wall: bool, parent: bool) -> Result<Event, NeedsNextRuntime> {
        let player = player_q8.map(W);
        let center = if self.stage == Stage::Upright { self.home } else { self.pos };
        let dx = center[0] - player[0];
        let dz = center[2] - player[2];
        self.tick_squared(dx*dx+dz*dz, player[1]-self.pos[1], false, ac_hit, ground_touch, wall, parent)
    }
    /// Ground touch and wall are the preceding native background pass; parent
    /// is the ordinary item-get ownership handshake, never a wallet shortcut.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn tick_world(&mut self, xz_distance: W, y_distance: W, adult: bool,
        ac_hit: bool, ground_touch: bool, wall: bool, parent: bool)
        -> Result<Event, NeedsNextRuntime> {
        self.tick_squared(xz_distance*xz_distance,y_distance,adult,ac_hit,ground_touch,wall,parent)
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn tick_squared(&mut self, xz_squared: Sq, y_distance: W, adult: bool,
        ac_hit: bool, ground_touch: bool, wall: bool, parent: bool)
        -> Result<Event, NeedsNextRuntime> {
        match self.stage {
            Stage::Grow => {
                self.params = self.params.wrapping_add(1);
                // scale = params * 0.05: the actor scale grows 0.00025 and the stem 0.7 units a tick.
                self.scale = i32::from(self.params) * 250;
                self.pos[1] = self.home[1] + grow_rise(self.params);
                if self.params == 20 {
                    self.scale = 5000;
                    self.pitch = -0x4000;
                    self.pos[1] = self.home[1] + W::units(14);
                    self.stage = Stage::Idle;
                }
                Ok(Event::None)
            }
            Stage::Idle => {
                if xz_squared < Sq::of_units(200) && y_distance.abs() < W::units(30) {
                    self.stage = Stage::Awaken;
                    Ok(Event::AwakenFastChomp)
                } else { Ok(Event::None) }
            }
            Stage::Awaken => {
                // Original Math_StepToF, including target clamp and float step.
                self.scale += 500;
                if self.scale >= 10000 { self.scale = 10000; }
                self.pos[1] += W::units(5);
                let reached = self.pos[1] >= self.home[1] + W::units(60);
                if reached { self.pos[1] = self.home[1] + W::units(60); }
                self.yaw = self.yaw.wrapping_add(0x1999);
                leaves(self.home, 1);
                if reached {
                    self.scale = 10000;
                    self.hard = false;
                    self.damage_mask = if adult { 0x0FC00710 } else { 0x07C00710 };
                    self.body_radius = 15;
                    self.body_height = 80;
                    self.head_height = 80;
                    self.params = 40;
                    self.stage = Stage::Upright;
                    Ok(Event::Upright)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Upright => {
                if self.params != 0 { self.params = self.params.wrapping_sub(1); }
                if ac_hit { return Ok(self.setup_dying()); }
                if xz_squared > Sq::of_units(240) {
                    self.body_radius = 7; self.body_height = 25; self.head_height = 25;
                    self.hard = true; self.damage_mask = 0xFFCFFFFF;
                    self.stage = Stage::Retract;
                    return Ok(Event::RetractFastChomp);
                }
                if self.params == 0 {
                    self.params = 40; self.stage = Stage::Spin;
                    Ok(Event::Spin)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Spin => {
                if self.params != 0 { self.params = self.params.wrapping_sub(1); }
                let value = (20 - (20 - i32::from(self.params)).abs()).min(10);
                self.head_radius = 4 + (value * 2) as i16;
                self.pitch = (0xC000 - value * 0x100) as i16;
                self.yaw = self.yaw.wrapping_add((value * 0x2C0) as i16);
                self.pos[1] = W::units(-60).mul_q15(crate::nf::sin_q15(self.pitch)) + self.home[1];
                let cos60 = W::units(60).mul_q15(crate::nf::cos_q15(self.pitch));
                self.pos[0] = cos60.mul_q15(crate::nf::sin_q15(self.yaw)) + self.home[0];
                self.pos[2] = cos60.mul_q15(crate::nf::cos_q15(self.yaw)) + self.home[2];
                if ac_hit { return Ok(self.setup_dying()); }
                if self.params == 0 {
                    self.params = 40; self.stage = Stage::Upright;
                    Ok(Event::Upright)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Retract => {
                self.scale = (self.scale - 500).max(5000);
                self.pos[1] = (self.pos[1] - W::units(5)).max(self.home[1]+W::units(14));
                if self.pos[1] == self.home[1]+W::units(14) {
                    self.scale = 5000; self.pitch = -0x4000; self.stage = Stage::Idle;
                }
                self.yaw = self.yaw.wrapping_add(0x1999);
                leaves(self.home, 1);
                Ok(Event::AdvanceFastChomp)
            }
            Stage::Dying => {
                self.speed = (self.speed - S::ratio(1, 10)).max(S::ZERO);
                if self.params == 0 {
                    crate::fixed::scaled_step_to_s(&mut self.pitch,0x4800,0x71c);
                    leaves(self.pos, 1);
                    if self.scale > 5000 && (ground_touch || wall) {
                        leaves(self.pos, 15);
                        self.scale = 0; self.speed = S::ZERO;
                    }
                    if ground_touch { self.params = 1; return Ok(Event::Land); }
                    Ok(Event::None)
                } else {
                    self.dying_dust();
                    self.scale = 30000;
                    self.pitch = self.pitch.wrapping_sub(0x4000);
                    self.velocity_y = S::ZERO; self.params = 200;
                    self.stage = Stage::DeadItemDrop;
                    Ok(Event::Stick)
                }
            }
            Stage::DeadItemDrop => {
                if self.params != 0 { self.params -= 1; }
                if parent || self.params == 0 {
                    self.reset_collider(); self.pitch = -0x4000;
                    self.params = 200; self.pos = self.home; self.stage = Stage::Dead;
                    Ok(Event::Dead)
                } else { Ok(Event::None) }
            }
            Stage::Dead => {
                if self.params != 0 { self.params -= 1; }
                if self.params == 0 {
                    self.head_radius = 4; self.scale = 0; self.stage = Stage::Regrow;
                    Ok(Event::Regrow)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Regrow => {
                self.params += 1;
                self.scale = i32::from(self.params) * 250;
                self.pos[1] = self.home[1] + grow_rise(self.params);
                if self.params == 20 {
                    self.scale = 5000; self.pitch = -0x4000;
                    self.pos[1] = self.home[1]+W::units(14); self.stage = Stage::Idle;
                }
                Ok(Event::None)
            }
        }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    /// The dust of `EnKarebaba_Dying` once it has landed: four puffs back along the stem from the head, one at the root (`func_800286CC`).
    fn dying_dust(&self) {
        let (sp, cp) = (crate::nf::sin_q15(self.pitch), crate::nf::cos_q15(self.pitch));
        let dy = (20 * 256 * sp) >> 15;
        let dx = -(((20 * 256 * cp) >> 15) * crate::nf::sin_q15(self.yaw)) >> 15;
        let dz = -(((20 * 256 * cp) >> 15) * crate::nf::cos_q15(self.yaw)) >> 15;
        for i in 0..4 { crate::death_fx::brown([self.pos[0].0 + i * dx, self.pos[1].0 + i * dy, self.pos[2].0 + i * dz], 500, 50); }
        crate::death_fx::brown(self.home.map(|w| w.0), 500, 100);
    }
    fn setup_dying(&mut self) -> Event {
        self.params = 0; self.stage = Stage::Dying;
        self.speed = S::int(3); self.velocity_y = S::int(4);
        self.movement_yaw = self.yaw.wrapping_add(i16::MIN);
        Event::Dying
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn reset_collider(&mut self) {
        self.body_radius = 7; self.body_height = 25;
        self.head_height = 25; self.hard = true; self.damage_mask = 0xFFCFFFFF;
    }
    /// Actor_MoveXZGravity after action, only while the resulting action is
    /// Dying. Original R_UPDATE_RATE3 displacement factor is1.5.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn move_dying(&mut self) {
        if self.stage != Stage::Dying { return; }
        self.velocity_y = (self.velocity_y - S::ratio(8, 10)).max(S::int(-20));
        // R_UPDATE_RATE3 scales the displacement by 1.5.
        let step = self.speed * S::ratio(3, 2);
        self.pos[0] += step.to_w().mul_q15(crate::nf::sin_q15(self.movement_yaw));
        self.pos[1] += (self.velocity_y * S::ratio(3, 2)).to_w();
        self.pos[2] += step.to_w().mul_q15(crate::nf::cos_q15(self.movement_yaw));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn withered_sounds_follow_actions_and_chomp_markers() {
        for stage in [Stage::Upright, Stage::Spin] {
            let frames = [4, 8, 12, 16, 20, 0].map(|n| chomp(stage, S::int(n)));
            assert_eq!(frames, [false, false, true, false, false, true]);
        }
        for stage in [Stage::Idle, Stage::Awaken, Stage::Retract, Stage::Dead, Stage::Dying] {
            assert!(!chomp(stage, S::ZERO) && !chomp(stage, S::int(12)));
        }
        assert_eq!(cue(Event::AwakenFastChomp), Some(0x39E2));
        assert_eq!(cue(Event::Dying), Some(0x3862));
        assert_eq!(cue(Event::Land), Some(0x387B));
        assert_eq!(cue(Event::Stick), None);
        assert_eq!(cue(Event::AdvanceFastChomp), None);
    }

    use super::*;
    use crate::actors::Oact;
    pub(crate) fn meadow() -> Oact<'static> { Oact::new(&ROOM.0).unwrap() }
    #[repr(C, align(4))]
    struct Aligned<const N: usize>([u8; N]);
    static ROOM: Aligned<{include_bytes!("../../data/scenes/spot04_room_1.oact").len()}> =
        Aligned(*include_bytes!("../../data/scenes/spot04_room_1.oact"));
    #[test]
    fn only_the_hard_body_intercepts_items_and_a_nut_does_not_cut_or_stun_it() {
        use crate::{actor_owner::ActorOwner, item_hits::{Attack, ItemHits, DMG_SLINGSHOT, DMG_DEKU_NUT}};
        let actors = meadow();
        let entry = actors.entries().iter().find(|e| e.id == ACTOR_ID).unwrap();
        let mut s = State::from_entry(entry).unwrap();
        let owner = ActorOwner { profile: ACTOR_ID, slot: 1, generation: 4 };
        let [x,y,z] = s.home.map(W::s16);
        let seed = Attack { from: [x-40,y+12,z], to: [x+40,y+12,z], radius: 1, height: 0, dmg: DMG_SLINGSHOT, damage: 1, tag: 0 };
        let nut = Attack { from: [x,y,z], to: [x,y,z], radius: 30, height: 30, dmg: DMG_DEKU_NUT, damage: 0, tag: 3 };
        let check = |state: &State, hit: bool| {
            for attack in [seed, nut] {
                let mut hits = ItemHits::new();
                state.register_items(owner, &mut hits);
                assert!(hits.stage_at(attack));
                hits.end_tick();
                assert_eq!(hits.attack_result(attack.tag), hit.then_some(owner), "{:?}", state.stage);
                assert_eq!(hits.take(owner).map(|h| h.dmg), hit.then_some(attack.dmg));
            }
        };
        assert_eq!(s.stage, Stage::Idle);
        check(&s, true);
        s.tick(W::units(1), W::ZERO, false).unwrap();
        assert_eq!(s.stage, Stage::Awaken);
        for _ in 0..10 {
            check(&s, true);
            s.tick(W::units(1), W::ZERO, false).unwrap();
        }
        assert_eq!(s.stage, Stage::Upright);
        check(&s, false);
        s.tick(W::units(241), W::ZERO, false).unwrap();
        assert_eq!(s.stage, Stage::Retract);
        check(&s, true);
        for stage in [Stage::Grow, Stage::Regrow, Stage::Dying, Stage::DeadItemDrop, Stage::Dead, Stage::Spin] {
            s.stage = stage;
            check(&s, false);
        }
    }

    #[test]
    fn partial_steps_across_the_wake_and_retreat_edges() {
        let actors = meadow();
        let entry = actors.entries().iter().find(|e| e.id == ACTOR_ID).unwrap();
        let mut s = State::from_entry(entry).unwrap();
        let [x,y,z] = s.pos.map(|w| w.0);
        let tick = |s: &mut State, dx, dy, dz|
            s.tick_player([x+dx, y+dy, z+dz], false, false, false, false).unwrap();
        // Strict radii, including an offset smaller than one Q8 distance step.
        assert_eq!(tick(&mut s, -200*256, 0, 0), Event::None);
        assert_eq!(tick(&mut s, 0, -30*256, 0), Event::None);
        assert_eq!(tick(&mut s, -200*256+1, -30*256+1, 0), Event::AwakenFastChomp);
        for _ in 0..10 { tick(&mut s, 0, 0, 0); }
        assert_eq!(tick(&mut s, 240*256, 0, 0), Event::AdvanceFastChomp);
        assert_eq!(tick(&mut s, 240*256, 0, 128), Event::RetractFastChomp);
        // R6 westward walk, measured X and two Z positions in one whole unit.
        let mut s = State::from_entry(entry).unwrap();
        assert_eq!(tick(&mut s, 82*256, -14*256, -183*256), Event::None);
        assert_eq!(tick(&mut s, 82*256, -14*256, -183*256+192), Event::AwakenFastChomp);
    }
    #[test]
    fn original_death_lands_offers_stick_then_waits_and_regrows() {
        let actors = meadow();
        let entry = actors.entries().iter().find(|entry| entry.id == ACTOR_ID).unwrap();
        let mut state = State::from_entry(entry).unwrap();
        state.tick(W::ZERO,W::ZERO,false).unwrap();
        for _ in 0..10 { state.tick(W::ZERO,W::ZERO,false).unwrap(); }
        assert_eq!(state.tick_collision(W::ZERO,W::ZERO,false,true),Ok(Event::Dying));
        state.move_dying();
        assert!(state.pos[1] > state.home[1]+W::units(60));
        assert_eq!(state.tick_world(W::ZERO,W::ZERO,false,false,true,false,false),Ok(Event::Land));
        assert_eq!(state.scale,0);
        assert_eq!(state.tick_world(W::ZERO,W::ZERO,false,false,false,false,false),Ok(Event::Stick));
        assert_eq!((state.stage,state.params,state.scale),(Stage::DeadItemDrop,200,30000));
        assert_eq!(state.tick_world(W::ZERO,W::ZERO,false,false,false,false,true),Ok(Event::Dead));
        assert_eq!(state.pos,state.home);
        for _ in 0..199 { assert_eq!(state.tick(W::ZERO,W::ZERO,false),Ok(Event::AdvanceFastChomp)); }
        assert_eq!(state.tick(W::ZERO,W::ZERO,false),Ok(Event::Regrow));
        for _ in 0..20 { state.tick(W::ZERO,W::ZERO,false).unwrap(); }
        assert_eq!(state.stage,Stage::Idle);
        assert_eq!((state.scale,state.hard),(5000,true));
        assert_eq!(state.pos[1],state.home[1]+W::units(14));
    }
    #[test]
    fn original_five_placements_activate_with_strict_native_distance_boundaries() {
        let actors = meadow();
        let entries = actors.entries().iter().filter(|entry| entry.id == ACTOR_ID).collect::<Vec<_>>();
        assert_eq!(entries.len(),5);
        for entry in entries {
            assert_eq!(entry.params,1);
            let mut state = State::from_entry(entry).unwrap();
            assert_eq!(state.pos, [W::units(i32::from(entry.pos_x)),W::units(i32::from(entry.pos_y)+14),W::units(i32::from(entry.pos_z))]);
            assert_eq!(state.tick(W::units(200),W::ZERO,false),Ok(Event::None));
            assert_eq!(state.tick(W::units(199),W::units(30),false),Ok(Event::None));
            assert_eq!(state.tick(W::units(199),W::units(-30),false),Ok(Event::None));
            assert_eq!(state.tick(W::units(199),W::units(29),false),Ok(Event::AwakenFastChomp));
            assert!(state.hard);
            for _ in 0..9 { assert_eq!(state.tick(W::ZERO,W::ZERO,false),Ok(Event::AdvanceFastChomp)); }
            assert_eq!(state.pos[1],state.home[1]+W::units(59));
            assert_eq!(state.tick(W::ZERO,W::ZERO,false),Ok(Event::Upright));
            assert_eq!(state.pos,[state.home[0],state.home[1]+W::units(60),state.home[2]]);
            assert_eq!(state.yaw,entry.rot_y.wrapping_add(0x1999i16.wrapping_mul(10)));
            assert_eq!((state.scale,state.body_radius,state.body_height,state.head_height),(10000,15,80,80));
            assert!(!state.hard);
            assert_eq!(state.damage_mask & 0x100,0x100);
            assert_eq!(state.damage_mask & (1<<27),0);
            assert_eq!(state.params,40);
            assert_eq!(state.tick(W::ZERO,W::ZERO,false),Ok(Event::AdvanceFastChomp));
            assert_eq!(state.params,39);
        }
        assert_eq!(core::mem::size_of::<State>(),60);
        assert_eq!(core::mem::align_of::<State>(),4);
    }

    #[test]
    fn original_upright_spin_timers_and_body_collision_precede_retraction() {
        let actors = meadow();
        let entry = actors.entries().iter().find(|entry| entry.id == ACTOR_ID).unwrap();
        let activated = || {
            let mut state = State::from_entry(entry).unwrap();
            state.tick(W::ZERO,W::ZERO,false).unwrap();
            for _ in 0..10 { state.tick(W::ZERO,W::ZERO,false).unwrap(); }
            state
        };
        let mut state = activated();
        for _ in 0..39 { assert_eq!(state.tick(W::units(240),W::ZERO,false),Ok(Event::AdvanceFastChomp)); }
        assert_eq!(state.tick(W::units(240),W::ZERO,false),Ok(Event::Spin));
        assert_eq!((state.stage,state.params),(Stage::Spin,40));
        for tick in 1..=40 {
            let event = state.tick(W::ZERO,W::ZERO,false).unwrap();
            assert!(state.head_radius >= 4 && state.head_radius <= 24);
            if tick == 10 { assert_eq!((state.head_radius,state.pitch),(24,-0x4A00)); }
            if tick == 40 { assert_eq!(event,Event::Upright); }
        }
        assert_eq!((state.stage,state.params,state.head_radius,state.pitch),(Stage::Upright,40,4,-0x4000));
        assert_eq!(state.pos,[state.home[0],state.home[1]+W::units(60),state.home[2]]);
        assert_eq!(state.tick(W::ratio(24001,100),W::ZERO,false),Ok(Event::RetractFastChomp));
        assert_eq!((state.body_radius,state.body_height,state.head_height,state.hard),(7,25,25,true));
        assert_eq!(state.damage_mask,0xFFCFFFFF);
        let mut hit = activated();
        assert_eq!(hit.tick_collision(W::units(241),W::ZERO,false,true),Ok(Event::Dying));
        assert_eq!((hit.stage,hit.params),(Stage::Dying,0),"actual AC_HIT has priority over retreat");
        assert_eq!(hit.tick(W::ZERO,W::ZERO,false),Ok(Event::None));
        let mut hard = State::from_entry(entry).unwrap();
        assert_eq!(hard.tick_collision(W::units(200),W::ZERO,false,true),Ok(Event::None));
        assert_eq!(hard.stage,Stage::Idle,"hard dormant actor must not fake sword death");
        assert_eq!(core::mem::size_of::<State>(),60);
        assert_eq!(native::sin_raw(0),0);
        assert_eq!(native::sin_raw(0x4000),32767);
        assert_eq!(native::sin_raw(-0x4000),-32767);
        assert_eq!(native::sin_raw(i16::MIN),0);
        assert_eq!(native::sin_raw(0x10),50);
    }

    #[test]
    fn original_zero_param_grows_for_twenty_ticks_before_idle() {
        let actors = meadow();
        let mut entry = *actors.entries().iter().find(|entry| entry.id == ACTOR_ID).unwrap();
        // Unit coverage of the original params0 branch, not a guest spawn.
        entry.params = 0;
        let mut state = State::from_entry(&entry).unwrap();
        assert_eq!(state.stage,Stage::Grow);
        assert_eq!(state.scale,0);
        for frame in 1..20 {
            assert_eq!(state.tick(W::ZERO,W::ZERO,false),Ok(Event::None));
            assert_eq!(state.stage,Stage::Grow);
            assert_eq!(state.params,frame);
        }
        state.tick(W::ZERO,W::ZERO,false).unwrap();
        assert_eq!(state.stage,Stage::Idle);
        assert_eq!((state.params,state.scale,state.pos[1]),(20,5000,state.home[1]+W::units(14)));
        entry.id = 0x0055;
        assert!(State::from_entry(&entry).is_none(),"different native Baba species needs its own owner");
    }
}
