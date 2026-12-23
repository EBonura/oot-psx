//! Child Deku Shield model selection and the non-target grounded defense pose.
//! Damage, projectile reflection and shield burning are outside this slice.
//! Original z_player_lib.c Player_SetModelsForHoldingShield and limb override;
//! z_player.c Player_ActionHandler_11 and Player_Action_80843188.

use crate::save::SaveContext;

const DEKU_OWNED: u16 = 1 << 4;
const KOKIRI_SWORD: u8 = 0x3b;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Equipment {
    pub deku: bool,
    pub kokiri_on_b: bool,
}

impl Equipment {
    /// Reachable native child equipment: ownership permits the pause choice;
    /// the current shield nibble selects the model. Ownership alone does not.
    pub fn read(save: &SaveContext, child: bool) -> Self {
        Self {
            deku: child
                && save.inventory.owned_equipment & DEKU_OWNED != 0
                && (save.equipment.current >> 4) & 15 == 1,
            kokiri_on_b: save.equipment.button_items[0] == KOKIRI_SWORD,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    None,
    ShieldOnly,
    ShieldSwordAndSheath,
    SwordAndSheath,
    EmptySheath,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Models {
    pub right_hand_shield: bool,
    pub back: Back,
}

/// z_player_lib.c model groups and D_80125D28/E78/E88. A drawn sword uses
/// RH_SHIELD even without R; raising the shield moves it off the back too.
pub fn models(equipment: Equipment, sword_in_hand: bool, shielding: bool) -> Option<Models> {
    if !equipment.deku {
        return None;
    }
    let right_hand_shield = sword_in_hand || shielding;
    let back = if right_hand_shield {
        if sword_in_hand {
            Back::EmptySheath
        } else if equipment.kokiri_on_b {
            Back::SwordAndSheath
        } else {
            Back::None
        }
    } else if equipment.kokiri_on_b {
        Back::ShieldSwordAndSheath
    } else {
        Back::ShieldOnly
    };
    Some(Models {
        right_hand_shield,
        back,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Back,
    Enter,
    Hold,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// ActionHandler_11 starts normal_defense at its final frame (1 of 2).
    EnterAtLast,
    HoldLoop,
    Release {
        sword_in_hand: bool,
    },
    Restore,
}

#[derive(Clone, Copy, Default)]
pub struct Context {
    pub grounded: bool,
    pub action_allowed: bool,
    pub friendly_or_parallel: bool,
    pub focus_actor: bool,
    pub gameplay_owned: bool,
    pub resources_ready: bool,
}

impl Context {
    fn can_enter(self) -> bool {
        self.grounded
            && self.action_allowed
            && !self.friendly_or_parallel
            && !self.focus_actor
            && self.gameplay_owned
            && self.resources_ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn equipped() -> SaveContext {
        let mut save = SaveContext::new_game();
        save.inventory.owned_equipment |= DEKU_OWNED;
        save.equipment.current |= 1 << 4;
        save
    }

    fn context() -> Context {
        Context {
            grounded: true,
            action_allowed: true,
            gameplay_owned: true,
            resources_ready: true,
            ..Context::default()
        }
    }

    #[test]
    fn native_geometry_requires_current_child_equipment_not_ownership_alone() {
        let mut save = SaveContext::new_game();
        save.inventory.owned_equipment |= DEKU_OWNED;
        assert!(!Equipment::read(&save, true).deku);
        save.equipment.current |= 1 << 4;
        assert!(Equipment::read(&save, true).deku);
        assert!(!Equipment::read(&save, false).deku);
        save.inventory.owned_equipment &= !DEKU_OWNED;
        assert!(!Equipment::read(&save, true).deku);
    }

    #[test]
    fn native_hand_and_back_groups_follow_sword_and_shield_state() {
        let mut save = equipped();
        assert_eq!(
            models(Equipment::read(&save, true), false, false),
            Some(Models {
                right_hand_shield: false,
                back: Back::ShieldOnly
            })
        );
        assert_eq!(
            models(Equipment::read(&save, true), false, true),
            Some(Models {
                right_hand_shield: true,
                back: Back::None
            })
        );
        save.equipment.button_items[0] = KOKIRI_SWORD;
        assert_eq!(
            models(Equipment::read(&save, true), false, false),
            Some(Models {
                right_hand_shield: false,
                back: Back::ShieldSwordAndSheath
            })
        );
        assert_eq!(
            models(Equipment::read(&save, true), true, false),
            Some(Models {
                right_hand_shield: true,
                back: Back::EmptySheath
            })
        );
        assert_eq!(
            models(Equipment::read(&save, true), false, true),
            Some(Models {
                right_hand_shield: true,
                back: Back::SwordAndSheath
            })
        );
    }

    #[test]
    fn original_defense_last_frame_then_wait_and_release_order() {
        let equipment = Equipment::read(&equipped(), true);
        let mut shield = Shield::new();
        assert_eq!(
            shield.update(equipment, context(), true, false, false),
            Some(Motion::EnterAtLast)
        );
        assert!(shield.shielding());
        assert_eq!(
            shield.update(equipment, context(), true, false, false),
            None
        );
        assert_eq!(shield.phase, Phase::Enter);
        assert_eq!(
            shield.update(equipment, context(), true, true, false),
            Some(Motion::HoldLoop)
        );
        assert_eq!(
            shield.update(equipment, context(), false, false, false),
            Some(Motion::Release {
                sword_in_hand: false
            })
        );
        assert!(!shield.shielding());
        assert_eq!(
            shield.update(equipment, context(), false, false, false),
            None
        );
        assert_eq!(
            shield.update(equipment, context(), false, true, false),
            Some(Motion::Restore)
        );
        assert_eq!(shield.phase, Phase::Back);
    }

    #[test]
    fn release_on_enter_completion_does_not_start_an_extra_hold_loop() {
        let equipment = Equipment::read(&equipped(), true);
        let mut shield = Shield::new();
        shield.update(equipment, context(), true, false, true);
        assert_eq!(
            shield.update(equipment, context(), false, true, true),
            Some(Motion::Release {
                sword_in_hand: true
            })
        );
        assert_eq!(shield.phase, Phase::Release);
    }

    #[test]
    fn ordinary_guard_eligibility_matches_all_context_combinations() {
        let equipment = Equipment::read(&equipped(), true);
        for flags in 0u16..512 {
            let context = Context {
                grounded: flags & 1 != 0,
                action_allowed: flags & 2 != 0,
                friendly_or_parallel: flags & 4 != 0,
                focus_actor: flags & 8 != 0,
                gameplay_owned: flags & 16 != 0,
                resources_ready: flags & 32 != 0,
            };
            let r = flags & 64 != 0;
            let finished = flags & 128 != 0;
            let hand = flags & 256 != 0;
            for initial in [Phase::Back, Phase::Enter, Phase::Hold, Phase::Release] {
                let mut shield = Shield { phase: initial };
                let expected = if !context.gameplay_owned || !context.resources_ready {
                    (Phase::Back, (initial != Phase::Back).then_some(Motion::Restore))
                } else {
                    match initial {
                        Phase::Back | Phase::Release if r && context.can_enter() =>
                            (Phase::Enter, Some(Motion::EnterAtLast)),
                        Phase::Enter if finished && r && context.can_enter() =>
                            (Phase::Hold, Some(Motion::HoldLoop)),
                        Phase::Enter if finished => (Phase::Release, Some(Motion::Release { sword_in_hand:hand })),
                        Phase::Hold if !r || !context.can_enter() =>
                            (Phase::Release, Some(Motion::Release { sword_in_hand:hand })),
                        Phase::Release if finished => (Phase::Back, Some(Motion::Restore)),
                        _ => (initial, None),
                    }
                };
                let motion = shield.update(equipment, context, r, finished, hand);
                assert_eq!((shield.phase, motion), expected, "{initial:?}, flags {flags}");
            }
        }
    }

    #[test]
    fn lowering_does_not_bypass_the_normal_entry_checks() {
        let equipment = Equipment::read(&equipped(), true);
        for blocked in [
            Context { grounded: false, ..context() },
            Context { action_allowed: false, ..context() },
            Context { friendly_or_parallel: true, ..context() },
            Context { focus_actor: true, ..context() },
        ] {
            let mut shield = Shield { phase: Phase::Release };
            assert_eq!(shield.update(equipment, blocked, true, false, false), None);
            assert_eq!(shield.phase, Phase::Release);
            assert!(!shield.shielding());
        }
        for unavailable in [
            Context { gameplay_owned: false, ..context() },
            Context { resources_ready: false, ..context() },
        ] {
            let mut shield = Shield { phase: Phase::Release };
            assert_eq!(shield.update(equipment, unavailable, true, false, false), Some(Motion::Restore));
            assert_eq!(shield.phase, Phase::Back);
        }
    }

    #[test]
    fn unsupported_action_or_targeting_cannot_enter_grounded_pose() {
        let equipment = Equipment::read(&equipped(), true);
        let mut shield = Shield::new();
        let mut blocked = context();
        blocked.action_allowed = false;
        assert_eq!(shield.update(equipment, blocked, true, false, false), None);
        blocked = context();
        blocked.friendly_or_parallel = true;
        assert_eq!(shield.update(equipment, blocked, true, false, false), None);
        blocked = context();
        blocked.focus_actor = true;
        assert_eq!(shield.update(equipment, blocked, true, false, false), None);
    }

    #[test]
    fn unequip_or_reloaded_empty_equipment_cannot_retain_shield_geometry() {
        let equipment = Equipment::read(&equipped(), true);
        let mut shield = Shield::new();
        shield.update(equipment, context(), true, false, false);
        let reloaded = Equipment::read(&SaveContext::new_game(), true);
        assert_eq!(
            shield.update(reloaded, context(), true, false, false),
            Some(Motion::Restore)
        );
        assert_eq!(models(reloaded, true, true), None);
        assert_eq!(shield.phase, Phase::Back);
        assert_eq!(
            models(equipment, false, false).unwrap().back,
            Back::ShieldOnly
        );
    }
}

pub struct Shield {
    pub phase: Phase,
}

impl Shield {
    pub const fn new() -> Self {
        Self { phase: Phase::Back }
    }

    pub fn shielding(&self) -> bool {
        matches!(self.phase, Phase::Enter | Phase::Hold)
    }

    /// Call in the gameplay update domain with completion from the real clip.
    /// Equipment is re-read each update, including pause close/save reload.
    pub fn update(
        &mut self,
        equipment: Equipment,
        context: Context,
        r_held: bool,
        animation_finished: bool,
        sword_in_hand: bool,
    ) -> Option<Motion> {
        if !equipment.deku || !context.gameplay_owned || !context.resources_ready {
            let restore = self.phase != Phase::Back;
            self.phase = Phase::Back;
            return restore.then_some(Motion::Restore);
        }
        let can_hold = r_held && context.can_enter();
        match self.phase {
            // func_8083A098 plays defense_end on Idle. Handler 11 can
            // therefore raise the shield again on the next update.
            Phase::Back | Phase::Release if can_hold => {
                self.phase = Phase::Enter;
                Some(Motion::EnterAtLast)
            }
            Phase::Enter if animation_finished => {
                // Native action sets actionVar2 on completion before checking
                // the held button again; release can therefore win this tick.
                if can_hold {
                    self.phase = Phase::Hold;
                    Some(Motion::HoldLoop)
                } else {
                    self.phase = Phase::Release;
                    Some(Motion::Release { sword_in_hand })
                }
            }
            Phase::Hold if !can_hold => {
                self.phase = Phase::Release;
                Some(Motion::Release { sword_in_hand })
            }
            Phase::Release if animation_finished => {
                self.phase = Phase::Back;
                Some(Motion::Restore)
            }
            _ => None,
        }
    }
}
