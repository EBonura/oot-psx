//! Targeted child defense, shared with player-check. The non-target
//! crouch remains owned by shield_guard. Only the response to a confirmed
//! bounce owns lower movement, separately from the upper impact animation.
use crate::{
    fixed::{ONE, UPDATE_SCALE},
    player::{focus, Player},
    player_hit::clip_bank_matches,
    shield_collision::{right_hand, Body, Frame, ShieldQuad},
    skeleton::{rot_y16, Pose, Skm},
};

const FRAMES: [u16; 7] = [3, 3, 3, 3, 8, 8, 7];

/// This action can outlive a room and may be needed in every player kit.
/// Keep the original compact clips immutable and outside the room arena.
#[cfg(feature = "moving-guard")]
#[inline(never)]
pub(crate) fn embedded() -> Skm<'static> {
    #[repr(align(4))]
    struct Aligned<const N: usize>([u8; N]);
    static BYTES: Aligned<{ include_bytes!(env!("OOT_MOVING_GUARD_BANK")).len() }> =
        Aligned(*include_bytes!(env!("OOT_MOVING_GUARD_BANK")));
    let bank = Skm::new(&BYTES.0).expect("upper shield SKM");
    assert!(Bank::new(&bank).is_some(), "upper shield clips");
    bank
}

/// Check the complete bank once on admission. No bank borrow lives in State.
pub struct Bank<'a>(&'a Skm<'a>);
impl<'a> Bank<'a> {
    pub fn new(bank: &'a Skm<'a>) -> Option<Self> {
        clip_bank_matches(bank, &FRAMES).then_some(Self(bank))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
enum Phase {
    #[default]
    Off,
    Enter,
    Hold,
    Impact,
    Remove,
}

#[derive(Default)]
pub struct State {
    phase: Phase,
    clip: u8,
    frame: i32,
    recoiling: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Input {
    /// This owner has the upper action, resources and an equipped Deku shield.
    /// Revoked on interruption, unequip, or transfer to ordinary defense.
    pub admitted: bool,
    /// func_80834758: targeting, matching item action, gallery/state exclusions.
    /// These are entry conditions, not a second held-button test.
    pub may_enter: bool,
    pub r_held: bool,
    pub stick_out: bool,
    /// Shield hit accepted by the damage owner before the upper action update.
    pub bounced: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cue {
    Posture,
    Remove,
}

/// Result of Player_Action_808435C4. Movement may return before impact ends.
#[derive(Debug, PartialEq, Eq)]
pub enum Recoil {
    Locked,
    Movement,
    Hold,
    Talk(u16, u16),
}

impl State {
    pub fn shielding(&self) -> bool {
        matches!(self.phase, Phase::Hold | Phase::Impact)
    }

    fn stance(&mut self, left: bool, stick: bool) {
        // D_808543A4, D_808543AC. The side is latched, not polled during hold.
        self.clip = 2 * u8::from(left) + u8::from(stick);
        self.frame = 2 * ONE;
    }

    pub fn tick(&mut self, input: Input, player: &Player) -> Option<Cue> {
        self.advance(input, player.focus_state().guard_stance().0)
    }

    /// Host fixture for grounded, admitted contact. Call before the normal
    /// player update. Some consumes this tick, including motion and stick.
    /// The damage owner supplies an accepted hit, not an unfiltered overlap.
    #[cfg(not(target_arch = "mips"))]
    pub fn recoil_tick(
        &mut self,
        input: Input,
        player: &mut Player,
        pad: &crate::player::Input,
        col: &crate::collision::Col<'_>,
        body: &Skm<'_>,
    ) -> Option<Recoil> {
        if !input.admitted || !player.on_ground || player.is_ledge_action() || !self.shielding() {
            self.recoiling = false;
            return None;
        }
        if !self.recoiling && !input.bounced {
            return None;
        }
        let mut events = player.target_guard_motion(pad, body, col, input.bounced);
        Some(self.recoil_action(input, player, body, &mut events))
    }

    /// Shared *after* the normal Player displacement, damage and input pass.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[inline(always)]
    pub(crate) fn recoil_action(
        &mut self,
        input: Input,
        player: &mut Player,
        body: &Skm<'_>,
        events: &mut crate::player::Events,
    ) -> Recoil {
        self.tick(input, player);

        // Player_TryActionInterrupt tests AFTER the first upper update.
        // Its idle handler list runs Player_UpdateUpperBody a second time
        // before actions or movement. Never consume the bounce twice.
        let completed = self.phase == Phase::Hold;
        let end = (i32::from(FRAMES[usize::from(self.clip)]) - 1) * ONE;
        let window = !completed && self.frame >= end - 4 * ONE;
        if window {
            self.tick(
                Input {
                    bounced: false,
                    ..input
                },
                player,
            );
        }
        let movement = player.target_guard_interrupt(body, events, window);
        self.recoiling = false;
        if let Some((actor, text)) = events.talk {
            *self = Self::default();
            Recoil::Talk(actor, text)
        } else if movement {
            Recoil::Movement
        } else if completed {
            Recoil::Hold
        } else {
            self.recoiling = true;
            Recoil::Locked
        }
    }

    #[cfg_attr(feature = "moving-guard", inline(never))]
    #[optimize(size)]
    fn advance(&mut self, input: Input, left: bool) -> Option<Cue> {
        if !input.admitted {
            *self = Self::default();
            return None;
        }
        if input.bounced && self.shielding() {
            // z_player.c 4899: impact uses the current stance. Its one-handed
            // clip is shared by the left and right variants.
            self.phase = Phase::Impact;
            self.clip = if !input.stick_out {
                4
            } else if left {
                5
            } else {
                6
            };
            self.frame = 0;
        }
        match self.phase {
            Phase::Off | Phase::Remove => {
                // The hold starts and ends on frame 2. Animation_Reverse
                // swaps equal endpoints, so the next update is already done.
                self.phase = Phase::Off;
                if input.may_enter && input.r_held {
                    self.stance(left, input.stick_out);
                    self.phase = Phase::Enter;
                    return Some(Cue::Posture);
                }
            }
            Phase::Enter | Phase::Hold => {
                if input.r_held {
                    self.phase = Phase::Hold;
                } else {
                    self.phase = Phase::Remove;
                    return Some(Cue::Remove);
                }
            }
            Phase::Impact => {
                // LinkAnimation_Once reports completion on the update AFTER
                // arriving at the last frame. func_80834BD4 retains SHIELDING.
                let end = (i32::from(FRAMES[usize::from(self.clip)]) - 1) * ONE;
                if self.frame == end {
                    self.stance(left, input.stick_out);
                    self.phase = Phase::Hold;
                } else {
                    self.frame = (self.frame + UPDATE_SCALE).min(end);
                }
            }
        }
        None
    }

    /// The pose passed to rendering is also the only source of the hand
    /// transform for collision. No reference to the SKM unpack ring escapes.
    pub fn compose(
        &self,
        bank: &Bank<'_>,
        model: &Skm<'_>,
        player: &Player,
        pose: &mut Pose,
    ) -> Option<Composed> {
        let focus = player.focus_state();
        if !focus.active || self.phase == Phase::Off {
            return None;
        }
        let upper = bank
            .0
            .frame(usize::from(self.clip), (self.frame / ONE) as usize)?;
        let idle = focus.guard_stance().1 && player.speed_xz == 0;
        let joints = combine(&focus.joints, upper, idle)?;
        pose.root_scale = 2621;
        if !focus::consume_pose(
            model,
            &joints,
            &focus.head,
            &rot_y16(player.shape_yaw),
            pose,
        ) {
            return None;
        }
        // A two-handed stick uses the long clips but never puts a shield
        // in the right hand (Player_SetModelsForHoldingShield).
        let hand = self.shielding() && matches!(self.clip, 0 | 2 | 4);
        Some(Composed {
            shield: right_hand(pose, player.pos, hand),
        })
    }
}

#[cfg(feature = "moving-guard")]
impl crate::shield_guard::Guard {
    #[cfg(feature = "routecheck")]
    pub(crate) fn upper_probe(&self) -> [u32; 4] {
        [
            self.upper.phase as u32,
            u32::from(self.upper.clip),
            self.upper.frame as u32,
            u32::from(self.collision.shield.is_some()),
        ]
    }

    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn upper_input(
        &self,
        svc: &crate::shield_guard::Tick<'_, '_>,
        player: &Player,
        has_target: bool,
        item_ready: bool,
    ) -> Input {
        use crate::player::Action;
        let admitted = svc.equipment.deku
            && svc.gameplay_owned
            && svc.bank.is_some()
            && !self.owns_player()
            && player.on_ground
            && item_ready
            && matches!(
                player.action,
                Action::Idle | Action::Run | Action::TurnInPlace
            );
        Input {
            admitted,
            may_enter: has_target && (svc.parallel || svc.focus),
            r_held: svc.r_held,
            stick_out: svc.stick_out,
            bounced: self.has_bounce(),
        }
    }

    pub(crate) fn recoil_pending(&self, input: Input) -> bool {
        input.admitted && self.upper.shielding() && (input.bounced || self.upper.recoiling)
    }

    /// Use the same original clips and lower pose for contact and drawing.
    /// No borrowed frame is retained after this call.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn compose_upper(
        &self,
        model: &Skm<'_>,
        player: &Player,
        pose: &mut Pose,
    ) -> Option<Composed> {
        self.upper
            .compose(&Bank(&self.upper_bank), model, player, pose)
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn register_upper(&mut self, model: &Skm<'_>, player: &Player, pose: &mut Pose) -> bool {
        if let Some(mix) = self.compose_upper(model, player, pose) {
            self.collision = mix.collision(player);
            return true;
        }
        self.upper = State::default();
        false
    }
}

/// None from compose means no pose. A composed pose can also lack a shield
/// quad during posture, removal or a two-handed action.
pub struct Composed {
    shield: Option<ShieldQuad>,
}

/// Player_UpdateUpperBody uses the entire upper table for stationary default
/// idle, otherwise sUpperBodyLimbCopyMap begins at joint 10 after translation.
pub fn combine(lower: &[i16; 66], upper: &[i16], idle: bool) -> Option<[i16; 66]> {
    let mut joints = *lower;
    let upper: &[i16; 66] = upper.try_into().ok()?;
    let first = if idle { 0 } else { 10 * 3 };
    joints[first..].copy_from_slice(&upper[first..]);
    Some(joints)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held() -> Input {
        Input {
            admitted: true,
            may_enter: true,
            r_held: true,
            ..Input::default()
        }
    }

    #[test]
    fn targeting_is_entry_only_and_one_tap_has_no_ac() {
        let mut s = State::default();
        let mut i = held();
        i.may_enter = false;
        assert_eq!(s.advance(i, false), None);
        assert_eq!(s.phase, Phase::Off);
        assert_eq!(s.advance(held(), false), Some(Cue::Posture));
        assert!(!s.shielding());
        i.r_held = false;
        assert_eq!(s.advance(i, false), Some(Cue::Remove));
        assert!(!s.shielding());
        s.advance(i, false);
        assert_eq!(s.phase, Phase::Off);
        s.advance(held(), true);
        i.r_held = true;
        assert_eq!(s.advance(i, false), None);
        assert_eq!(s.clip, 2);
        assert!(s.shielding());
        s.advance(Input::default(), false);
        assert!(!s.shielding());
        assert_eq!(s.phase, Phase::Off);
    }

    #[test]
    fn hit_uses_current_side_and_rechecks_the_button_after_return() {
        for (left, stick, clip, last) in [
            (false, false, 4, 7),
            (true, false, 4, 7),
            (true, true, 5, 7),
            (false, true, 6, 6),
        ] {
            let mut s = State::default();
            let mut i = held();
            i.stick_out = stick;
            s.advance(i, !left);
            s.advance(i, !left);
            assert_eq!(s.clip, 2 * u8::from(!left) + u8::from(stick));
            i.r_held = false;
            let mut expected = 0;
            while expected < last * ONE {
                i.bounced = expected == 0;
                s.advance(i, left);
                expected = (expected + UPDATE_SCALE).min(last * ONE);
                assert!(s.shielding());
                assert_eq!((s.clip, s.frame), (clip, expected));
            }
            s.advance(i, left);
            assert!(s.shielding());
            assert_eq!(s.clip, 2 * u8::from(left) + u8::from(stick));
            assert_eq!(s.advance(i, left), Some(Cue::Remove));
            assert!(!s.shielding());
        }
    }

    #[test]
    fn only_recognized_stationary_idle_replaces_the_lower_limbs() {
        let lower = core::array::from_fn(|i| i as i16);
        let upper = core::array::from_fn::<_, 66, _>(|i| 100 + i as i16);
        assert_eq!(combine(&lower, &upper, true), Some(upper));
        let mixed = combine(&lower, &upper, false).unwrap();
        assert_eq!(mixed[..30], lower[..30]);
        assert_eq!(mixed[30..], upper[30..]);
        assert!(combine(&lower, &upper[..65], false).is_none());
    }
}

impl Composed {
    /// Call after publishing the body, using the same pose that supplied
    /// the hand. The non-shield case keeps all native body checks enabled.
    pub fn collision(self, player: &Player) -> Frame {
        let cylinder = player.body_cylinder();
        Frame {
            shield: self.shield,
            body: Some(Body::from_cylinder(cylinder)),
            body_ac_enabled: cylinder.ac,
        }
    }
}
