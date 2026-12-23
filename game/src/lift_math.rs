//! The arithmetic of lifting and throwing (`lift.rs`), apart from the runtime so the host tests (`tools/player-check`) run it.
#![allow(dead_code)]
use crate::fixed::{self, ONE};
use crate::player::{Action, AIdle, Player};
use psx_gte::math::Mat3I16;

#[path = "rock_fragments.rs"]
pub mod fragments;

pub const CLIP_THROW: u8 = 44;

/// Throw is an ordinary animation, despite sharing Action::Cutscene for
/// lower-body control. Player_UpdateZTargeting (z_player.c:11718) samples
/// the carry flag before the throw action (:11985) detaches on frame 3.
#[inline(always)]
pub fn attention_input(link: &Player, phase: u8, before_lift: bool) -> (bool, bool) {
    let cutscene = link.action == Action::Cutscene;
    if cutscene && phase == phase::THROW && link.uses_ledge_pose() && link.anim.anim == CLIP_THROW {
        (false, before_lift)
    } else {
        (cutscene, link.carrying)
    }
}

/// EnIshi_SetupLiftedUp makes a lifted rock room-independent. On release
/// EnIshi_LiftedUp assigns the current room, so a flying rock stays behind.
/// The room-0 instance remains switched off until a new scene rebuilds it.
#[inline(always)]
pub fn rock_present(room: u8, attached: bool, flying: bool, released_in: u8, hidden: Option<bool>) -> bool {
    if room > 2 || (flying && room != released_in) { return false; }
    if room != 0 { return attached || flying; }
    !(attached || flying) || hidden != Some(false)
}

/// What Link is doing with a liftable actor (`OOT_LIFT.phase`, read by the journeys).
pub mod phase {
    pub const IDLE: u8 = 0;
    pub const LIFT: u8 = 1;
    pub const CARRY: u8 = 2;
    pub const THROW: u8 = 3;
    pub const TUG: u8 = 4;
    pub const TUG_WAIT: u8 = 5;
    pub const TUG_END: u8 = 6;
    pub const PUTAWAY: u8 = 7;
}

/// Player_ActionHandler_2 sets the carry flag before the frame-4 attachment.
/// Player_Action_80846408 keeps it during the unsuccessful tug until the end clip.
#[inline(always)]
pub fn carrying(phase: u8, attached: bool) -> bool {
    match phase {
        phase::LIFT | phase::CARRY | phase::TUG | phase::TUG_WAIT | phase::PUTAWAY => true,
        phase::THROW => attached,
        _ => false,
    }
}

/// Player_ActionHandler_2 calls Player_SetupWaitForPutAway for a plant as well as a lift.
/// A sword is stowed by the existing player action, a stick by the post-burn item owner.
#[inline(always)]
pub fn begin_grab(link: &mut Player) -> bool {
    link.action = Action::Cutscene;
    link.speed_xz = 0;
    if link.holds_item { link.a_idle = AIdle::PutAway; }
    !link.holds_item
}

/// Bound the callback to the original instance. A different offer cannot inherit the press.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Grab {
    pub pos: [i32; 3],
    pub rock: Option<u8>,
    pub pot: Option<u8>,
}

#[derive(PartialEq, Eq, Debug)]
pub enum Handoff { Pending, Retry, Cancel }

#[inline(always)]
pub fn handoff(link: &Player, frozen: bool) -> Handoff {
    if !link.on_ground || frozen { return Handoff::Cancel; }
    match link.action {
        // The sword owner clears in_hand one update before finishing the change.
        Action::Sword => Handoff::Pending,
        Action::Cutscene if link.holds_item => Handoff::Pending,
        Action::Cutscene | Action::Idle if !link.holds_item => Handoff::Retry,
        _ => Handoff::Cancel,
    }
}

/// Player_Action_80846578 decelerates before the animation step. Only speed left
/// on the update crossing frame 3 contributes to func_8084409C's throw.
#[inline(always)]
pub fn advance_throw(anim: &mut crate::player::AnimPlayer, speed: &mut i32) -> (bool, Option<i32>) {
    fixed::step_to(speed, 0, crate::player::DECELERATE_RATE);
    let before = anim.frame;
    let done = anim.update();
    (done, (!done && before < 3 * ONE && anim.frame >= 3 * ONE).then_some(*speed + 8 * ONE))
}

/// Player_ActionHandler_9 checks each fresh A/B/item-button edge. C-up is not a throw.
#[inline(always)]
pub fn throw_press(now: psx_pad::ButtonState, before: psx_pad::ButtonState) -> bool {
    use psx_pad::button;
    crate::held_items::button_edges(now, before)
        & (button::CROSS | button::SQUARE | crate::held_items::C_BUTTONS) != 0
}

/// One carry offer: `Actor_OfferGetItem(actor, GI_NONE, 50, 10)`, the actor Link faces most squarely winning (`getItemDirection`
/// starts at 0x6000 each frame and an offer needs a larger `ABS(yawTowardsPlayer - player.shape.rot.y)`).
#[derive(Clone, Copy)]
pub struct CarryOffer {
    /// `absYawDiff`, the key of the choice.
    pub direction: u16,
    pub pos: [i32; 3],
    /// `yawTowardsPlayer`.
    pub yaw_to_player: i16,
}

/// The `getItemDirection` an offer has to beat when nothing has offered yet.
pub const OFFER_DIRECTION: u16 = 0x6000;

/// Actor placements are whole units. Link and the offer cache stay in Q8
/// to keep the strict reach symmetric around a rock, bush or pot.
#[inline(always)]
fn delta_q8(pos: [i32; 3], player: [i32; 3]) -> [i32; 3] {
    [player[0] - (pos[0] << 8), player[1] - (pos[1] << 8), player[2] - (pos[2] << 8)]
}

/// `Actor_OfferGetItem(actor, GI_NONE, xz, y)` for an actor with its own reach: `Obj_Tsubo` offers with (30, 30), `En_Ishi` with (50, 10).
#[inline(always)]
pub fn carry_offer_in_q8(pos: [i32; 3], player: [i32; 3], shape_yaw: i16, best: u16, xz: i32, y: i32) -> Option<CarryOffer> {
    let [dx, dy, dz] = delta_q8(pos, player);
    let (xz, y) = (xz << 8, y << 8);
    // Bound both axes before multiplying. 2 * (50 * 256)^2 fits i32.
    if dx.abs() >= xz || dz.abs() >= xz || dy.abs() >= y || dx * dx + dz * dz >= xz * xz {
        return None;
    }
    let yaw_to_player = fixed::yaw_of(dx, dz);
    let direction = yaw_to_player.wrapping_sub(shape_yaw).unsigned_abs();
    (direction > best).then_some(CarryOffer { direction, pos, yaw_to_player })
}

/// `Actor_OfferGetItem`'s range and facing test for an actor at `pos` (world units), against `best` so far.
#[inline(always)]
pub fn carry_offer_q8(pos: [i32; 3], player: [i32; 3], shape_yaw: i16, best: u16) -> Option<CarryOffer> {
    // xzDistToPlayer < 50 and |yDistToPlayer| < 10; the square test first, the products only near.
    carry_offer_in_q8(pos, player, shape_yaw, best, 50, 10)
}

/// How many Q8 steps Link at `player` can move along any axis before an offer of reach (`xz`, `y`) could accept the candidate at `pos`
/// (0 or less: it may now).
#[inline(always)]
pub fn out_of_reach_in_q8(pos: [i32; 3], player: [i32; 3], xz: i32, y: i32) -> i32 {
    let [dx, dy, dz] = delta_q8(pos, player);
    (dx.abs().max(dz.abs()) - (xz << 8)).max(dy.abs() - (y << 8))
}

/// [`out_of_reach_in`] for the rocks' reach (50, 10): the square test's sides bound the circle it goes on to.
#[inline(always)]
pub fn out_of_reach_q8(pos: [i32; 3], player: [i32; 3]) -> i32 {
    out_of_reach_in_q8(pos, player, 50, 10)
}

/// The largest single-axis move from `from` to `to`, in Q8 steps.
#[inline(always)]
pub fn moved(to: [i32; 3], from: [i32; 3]) -> i32 {
    (to[0] - from[0]).abs().max((to[1] - from[1]).abs()).max((to[2] - from[2]).abs())
}

/// `ObjMure2_SetPosRockCircle`: member `k` of a rock ring is 80 * (sin, cos)(k * 0x2000) from the spawner, rounded as the cook placed it.
#[inline(always)]
pub fn ring_member(spawner: [i32; 3], k: usize) -> [i32; 3] {
    const RING: [i32; 8] = [0, 57, 80, 57, 0, -57, -80, -57];
    [spawner[0] + RING[k & 7], spawner[1], spawner[2] + RING[(k + 2) & 7]]
}

/// `Ry(yaw) * Rx(pitch)`, Q12 (`Matrix_SetTranslateRotateYXZ` without roll).
#[inline(always)]
pub fn turn(yaw: i16, pitch: i16) -> Mat3I16 {
    let (sy, cy, sx, cx) = (fixed::sin(yaw), fixed::cos(yaw), fixed::sin(pitch), fixed::cos(pitch));
    let q = |v: i32| v as i16;
    Mat3I16 { m: [
        [q(cy), q((sy * sx) >> 12), q((sy * cx) >> 12)],
        [0, q(cx), q(-sx)],
        [q(-sy), q((cy * sx) >> 12), q((cy * cx) >> 12)],
    ] }
}

/// ObjTsubo_Draw uses the actor transform directly. Its shape.yOffset stays zero,
/// so world.pos is the base of the pot at the hands' midpoint and throughout flight.
#[inline(always)]
pub fn pot_transform(pos: [i32; 3], yaw: i16, pitch: i16) -> ([i32; 3], Mat3I16) {
    const POT_SCALE_Q12: i32 = 150 * 4096 / 1000;
    let turn = turn(yaw, pitch);
    let scaled = Mat3I16 { m: turn.m.map(|row| row.map(|v| ((i32::from(v) * POT_SCALE_Q12) >> 12) as i16)) };
    (pos.map(|v| v >> 8), scaled)
}

/// EnIshi_Fly reads the previous move's water contact. The speed limit
/// persists after leaving the pool, but only a wet impact mutes the break.
#[derive(Clone, Copy, Default)]
pub struct RockWater {
    wet: bool,
    pub slowed: bool,
    pub splash: Option<[i16; 3]>,
}

impl RockWater {
    pub const DRY: Self = Self { wet: false, slowed: false, splash: None };

    #[inline(always)]
    pub fn contact(&mut self, pos: [i32; 3], surface: Option<i32>, breaking: bool,
                   spin_x: &mut i16, spin_y: &mut i16) -> bool {
        let Some(y) = surface.filter(|&y| pos[1] <= y << 8) else {
            self.wet = false;
            return false;
        };
        if !breaking && !self.wet {
            self.slowed = true;
            *spin_x >>= 2;
            *spin_y >>= 2;
            self.splash = Some([(pos[0] >> 8) as i16, y as i16, (pos[2] >> 8) as i16]);
        }
        self.wet = true;
        true
    }
}

/// `EnIshi_Fall` then `Actor_UpdatePos` for a small rock: gravity -1.2 down to -20 (-6 after a splash), and the move at the update rate (Q12 per update
/// times 1.5, into a Q8 position, as the Player's integration). `pos` Q8; `speed`, `vel_y` Q12.
#[inline(always)]
pub fn fall(pos: &mut [i32; 3], vel_y: &mut i32, speed: i32, dir: i16, slowed: bool) {
    *vel_y = (*vel_y - 4915).max(if slowed { -6 * ONE } else { -20 * ONE });
    let (vx, vz) = (fixed::mul(speed, fixed::sin(dir)), fixed::mul(speed, fixed::cos(dir)));
    pos[0] += (vx * 3) >> 5;
    pos[1] += (*vel_y * 3) >> 5;
    pos[2] += (vz * 3) >> 5;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rock_slows_once_on_entry_and_breaks_quietly_under_water() {
        let mut water = RockWater::DRY;
        let (mut x, mut y) = (-403, 800);
        let mut pos = [8 << 8, -30 << 8, -10 << 8];
        assert!(!water.contact(pos, Some(-31), false, &mut x, &mut y));
        assert!(water.contact(pos, Some(-30), false, &mut x, &mut y));
        assert_eq!(water.splash.take(), Some([8, -30, -10]));
        assert_eq!((x, y), (-101, 200));
        let mut vy = -12 * ONE;
        fall(&mut pos, &mut vy, 0, 0, water.slowed);
        assert_eq!((vy, pos[1]), (-6 * ONE, -39 << 8));
        assert!(water.contact(pos, Some(-30), false, &mut x, &mut y));
        assert!(water.splash.is_none());
        assert_eq!((x, y), (-101, 200));
        assert!(water.contact(pos, Some(-30), true, &mut x, &mut y));
        assert!(!water.contact(pos, None, true, &mut x, &mut y));
        assert!(water.slowed);
        let mut shallow = RockWater::DRY;
        assert!(shallow.contact(pos, Some(-30), true, &mut x, &mut y));
        assert!(shallow.splash.is_none());
    }

    #[test]
    fn real_cutscenes_never_inherit_the_throw_exception() {
        let mut link = Player::new([0; 3], 0);
        link.action = Action::Cutscene;
        link.anim.anim = CLIP_THROW;
        assert_eq!(attention_input(&link, phase::THROW, true), (true, false));
        link.set_bank_pose(true);
        assert_eq!(attention_input(&link, phase::IDLE, true), (true, false));
        link.anim.anim -= 1;
        assert_eq!(attention_input(&link, phase::THROW, true), (true, false));
    }

    #[test]
    fn rock_follows_link_until_release_then_belongs_to_that_room() {
        for other in [1, 2] {
            assert!(rock_present(0, false, false, 0, Some(false))); // lift before frame 4
            assert!(!rock_present(other, false, false, 0, None));
            for room in [0, other, 0, other] {
                let hidden = (room == 0).then_some(true);
                assert!(rock_present(room, true, false, 0, hidden));
                assert!(rock_present(room, false, true, room, hidden));
                assert!(!rock_present(room, false, true, other - room, hidden));
            }
            // Restoring the home instance or losing the scene must never duplicate it.
            assert!(!rock_present(0, true, false, other, Some(false)));
            assert!(!rock_present(0, false, true, 0, Some(false)));
            assert!(!rock_present(0xff, true, false, other, None));
        }
    }

    #[test]
    fn grab_putaway_does_not_transfer_or_resume_after_interruption() {
        let rock = Grab { pos: [248, 0, 601], rock: Some(14), pot: None };
        assert!(rock != Grab { rock: Some(15), ..rock });
        assert!(rock != Grab { pos: [249, 0, 601], ..rock });
        assert!(rock != Grab { rock: None, pot: Some(14), ..rock });
        let mut link = Player::new([248, 0, 566], 0);
        link.on_ground = true;
        link.holds_item = true;
        assert!(!begin_grab(&mut link));
        assert_eq!(handoff(&link, false), Handoff::Pending);
        link.holds_item = false;
        assert_eq!(handoff(&link, false), Handoff::Retry);
        link.action = Action::Sword;
        assert_eq!(handoff(&link, false), Handoff::Pending);
        link.action = Action::Idle;
        assert_eq!(handoff(&link, false), Handoff::Retry);
        link.holds_item = true;
        assert_eq!(handoff(&link, false), Handoff::Cancel);
        link.holds_item = false;
        assert_eq!(handoff(&link, true), Handoff::Cancel);
        link.action = Action::Hurt;
        assert_eq!(handoff(&link, false), Handoff::Cancel);
        link.action = Action::Idle;
        link.on_ground = false;
        assert_eq!(handoff(&link, false), Handoff::Cancel);
    }

    #[test]
    fn carry_item_buttons_throw_on_each_fresh_edge_and_not_c_up() {
        use psx_pad::{button, ButtonState};
        let bits = ButtonState::from_bits;
        for mask in [button::TRIANGLE, button::CIRCLE, button::L2, button::CROSS, button::SQUARE] {
            assert!(throw_press(bits(mask), bits(0)));
            assert!(!throw_press(bits(mask), bits(mask)));
            assert!(!throw_press(bits(0), bits(mask)));
            assert!(!throw_press(bits(mask | button::R2), bits(mask)));
        }
        assert!(throw_press(bits(button::L2 | button::SQUARE), bits(button::SQUARE)));
        assert!(!throw_press(bits(button::L1 | button::R1 | button::R2), bits(0)));
    }

    #[test]
    fn grab_uses_fractional_reach_for_both_sides_and_the_offer_cache() {
        let pos = [157, -8, -191];
        for (xz, y) in [(50, 10), (30, 30)] {
            for sign in [-1, 1] {
                let yaw = if sign < 0 { 0 } else { i16::MIN };
                let player = |extra| [157 * 256, -8 * 256 + sign * (y * 256 + extra),
                                     -191 * 256 + sign * (xz * 256 + extra)];
                for extra in [-1, 0, 1] {
                    assert_eq!(carry_offer_in_q8(pos, player(extra), yaw, OFFER_DIRECTION, xz, y).is_some(), extra < 0);
                    assert_eq!(out_of_reach_in_q8(pos, player(extra), xz, y), extra);
                }
            }
        }
    }

    #[test]
    fn offer_needs_range_height_and_facing() {
        // Link 30 south of a rock, facing it (+z): absYawDiff 0x8000.
        let o = carry_offer_q8([0, 0, 30], [0, 0, 0], 0, OFFER_DIRECTION).unwrap();
        assert_eq!(o.direction, 0x8000);
        // Facing away, out of range, too high: no offer.
        assert!(carry_offer_q8([0, 0, 30], [0, 0, 0], i16::MIN, OFFER_DIRECTION).is_none());
        assert!(carry_offer_q8([0, 0, 50], [0, 0, 0], 0, OFFER_DIRECTION).is_none());
        assert!(carry_offer_q8([0, 10, 30], [0, 0, 0], 0, OFFER_DIRECTION).is_none());
        // 44 degrees off still offers (> 0x6000), 46 does not; a squarer one beats a looser one.
        let yaw = |deg: i32| (deg * 0x10000 / 360) as i16;
        let loose = carry_offer_q8([0, 0, 30], [0, 0, 0], yaw(44), OFFER_DIRECTION).unwrap();
        assert!(carry_offer_q8([0, 0, 30], [0, 0, 0], yaw(46), OFFER_DIRECTION).is_none());
        assert!(carry_offer_q8([0, 0, 30], [0, 0, 0], yaw(10), loose.direction).is_some());
        assert!(carry_offer_q8([0, 0, 30], [0, 0, 0], yaw(44), o.direction).is_none());
    }


    #[test]
    fn a_pot_offers_within_30_across_and_30_up() {
        // Obj_Tsubo: Actor_OfferGetItem(GI_NONE, 30, 30). Link 25 south of the pot, facing it, and 20 above its base: offered.
        assert!(carry_offer_in_q8([0, 0, 25], [0, 20 << 8, 0], 0, OFFER_DIRECTION, 30, 30).is_some());
        // 30 away, or 30 up: not (the tests are strict), where a rock's 50 across still offers and its 10 up does not.
        assert!(carry_offer_in_q8([0, 0, 30], [0, 0, 0], 0, OFFER_DIRECTION, 30, 30).is_none());
        assert!(carry_offer_in_q8([0, 0, 25], [0, 30 << 8, 0], 0, OFFER_DIRECTION, 30, 30).is_none());
        assert!(carry_offer_q8([0, 0, 40], [0, 0, 0], 0, OFFER_DIRECTION).is_some());
        assert!(carry_offer_q8([0, 0, 25], [0, 20 << 8, 0], 0, OFFER_DIRECTION).is_none());
        // The reach out of which no move offers: 30 across, 30 up.
        assert_eq!(out_of_reach_in_q8([0, 0, 0], [70 << 8, 0, 0], 30, 30), 40 << 8);
        assert_eq!(out_of_reach_in_q8([0, 0, 0], [0, 100 << 8, 0], 30, 30), 70 << 8);
    }
    #[test]
    fn no_offer_while_link_moves_less_than_out_of_reach() {
        // Every sampled Link position around a candidate, every facing: where out_of_reach is m > 0, no move of fewer than m Q8 steps on
        // each axis brings an offer (the rest in `lift.rs` skips the pass then).
        let pos = [500, 40, -300];
        for dx in (-90..=90).step_by(7) {
            for dy in (-25..=25).step_by(3) {
                for dz in (-90..=90).step_by(7) {
                    let from = [pos[0] + dx, pos[1] + dy, pos[2] + dz].map(|v| v << 8);
                    let m = out_of_reach_q8(pos, from);
                    if m <= 0 {
                        continue;
                    }
                    for (ex, ey, ez) in [(m - 1, 0, 0), (0, m - 1, 0), (0, 0, m - 1), (1 - m, 1 - m, 1 - m), (m - 1, 1 - m, m - 1)] {
                        let to = [from[0] + ex, from[1] + ey, from[2] + ez];
                        assert!(moved(to, from) < m);
                        for yaw in (0..16).map(|k| (k * 0x1000) as i16) {
                            assert!(carry_offer_q8(pos, to, yaw, 0).is_none(), "{from:?} -> {to:?} m {m}");
                        }
                    }
                }
            }
        }
        // And the bound is tight on the axis that sets it: 50 across is out, 49 is in.
        assert_eq!(out_of_reach_q8(pos, [pos[0] + 50, pos[1], pos[2]].map(|v| v << 8)), 0);
        assert!(carry_offer_q8(pos, [pos[0] - 49, pos[1], pos[2]].map(|v| v << 8), 0x4000, 0).is_some());
    }

    #[test]
    fn ring_members_match_the_cook() {
        // instances.rs: (80 sin, 80 cos)(k * 45 degrees), rounded.
        for k in 0..8 {
            let a = k as f64 * std::f64::consts::FRAC_PI_4;
            let p = ring_member([100, 7, -200], k);
            assert_eq!(p, [100 + (80.0 * a.sin()).round() as i32, 7, -200 + (80.0 * a.cos()).round() as i32]);
        }
    }

    #[test]
    fn turn_is_yaw_then_pitch() {
        let m = turn(0x4000, 0);
        // Yaw 0x4000 takes +z to +x.
        assert_eq!([m.m[0][2], m.m[1][2], m.m[2][2]], [4096, 0, 0]);
        let m = turn(0, 0x4000);
        // Pitch 0x4000 takes +z to -y.
        assert_eq!([m.m[0][2], m.m[1][2], m.m[2][2]], [0, -4096, 0]);
    }

    #[test]
    fn house_pot_base_follows_the_carried_actor_origin_and_flight() {
        use crate::skeleton::{Pose, Skm};
        let data = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
        let model = std::fs::read(data.join("actors/house_pot.prm")).unwrap();
        let pot = crate::prm::Prm::new(&model).unwrap();
        let shape = pot.positions(&pot.chunks()[0]);
        assert_eq!(shape.iter().map(|p| p.y).min(), Some(-11));
        assert_eq!(shape.iter().map(|p| p.y).max(), Some(160));
        let body = std::fs::read(data.join("link.skm")).unwrap();
        let bank = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let carry = Skm::new(&bank).unwrap().frame(43, 0).unwrap();
        let mut pose = Pose::new();
        assert!(pose.compute_joint_table(&Skm::new(&body).unwrap(), carry, &turn(0, 0)));
        let mut pos = [-118 << 8, 0, 51 << 8];
        for k in 0..3 { pos[k] += ((pose.pos[15][k] + pose.pos[18][k]) << 7) / 100; }
        let (origin, basis) = pot_transform(pos, 0, 0);
        assert_eq!(origin, pos.map(|v| v >> 8));
        assert_eq!(basis.m[1][1], 614);
        let mut rise = 12 * ONE;
        for spin in [0, 0x2000, -0x4000] {
            fall(&mut pos, &mut rise, 8 * ONE, 0, false);
            let (origin, _) = pot_transform(pos, spin, spin);
            assert_eq!(origin, pos.map(|v| v >> 8));
        }
    }

    #[test]
    fn running_throw_decelerates_before_frame_three_and_moves_on_release() {
        let bytes = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let bank = crate::skeleton::Skm::new(&bytes).unwrap();
        for start in [0, 5 * ONE, 11 * ONE / 2, -5 * ONE, 18 * ONE] {
            let mut anim = crate::player::AnimPlayer::new();
            anim.play_once(&bank, CLIP_THROW);
            assert!(anim.end_frame > 8 * ONE);
            let mut speed = start;
            assert_eq!(advance_throw(&mut anim, &mut speed), (false, None));
            assert_eq!(anim.frame, 3 * ONE / 2);
            let launch = if start == 18 * ONE { 10 * ONE } else { 8 * ONE };
            assert_eq!(advance_throw(&mut anim, &mut speed), (false, Some(launch)));
            assert_eq!(anim.frame, 3 * ONE);
            let (mut pos, mut vel_y) = ([0; 3], 12 * ONE);
            fall(&mut pos, &mut vel_y, launch, 0, false);
            assert_eq!(pos, [0, 4147, (launch * 3) >> 5]);
            assert_eq!(advance_throw(&mut anim, &mut speed), (false, None));
        }
    }

    #[test]
    fn thrown_rock_falls_and_lands() {
        // Released standing (speed 0 + 8) and 12 up from 30 units above flat ground, as EnIshi flies: it rises about 80 units and
        // lands about 300 units ahead in a little over a second of updates.
        let (mut pos, mut vel_y) = ([0, 30 << 8, 0], 12 * ONE);
        let (mut peak, mut ticks) = (0, 0);
        while pos[1] > 0 {
            fall(&mut pos, &mut vel_y, 8 * ONE, 0, false);
            peak = peak.max(pos[1] >> 8);
            ticks += 1;
        }
        assert!((100..120).contains(&peak), "peak {peak}");
        assert!((20..30).contains(&ticks), "ticks {ticks}");
        assert!((250..350).contains(&(pos[2] >> 8)), "distance {}", pos[2] >> 8);
    }
}
