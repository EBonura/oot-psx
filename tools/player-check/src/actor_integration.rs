//! These tests depend on full player, sword and collision implementations.
//! Narrow owner harnesses import the same game sources without those systems.
#[test]
fn held_actor_changes_focus_mode_without_reselecting_the_enemy() {
    use crate::attention::{tests::candidate, Conditions, Selection, Setting, State};
    use crate::lift_math::{carrying, phase::*};
    // Player_UpdateZTargeting chooses friendly movement and camera until the
    // throw detaches. The same living target becomes hostile again in place.
    for setting in [Setting::Switch, Setting::Hold] {
        for hostile in [true, false] {
            let actor = candidate(3, if hostile { 5 } else { 4 }, [0, 0, 60]);
            let mut state = State::default();
            let mut link = crate::player::Player::new([0; 3], 0);
            for (i, (phase, attached, expect_carry)) in [
                (CARRY, true, true),
                (THROW, true, true),
                (THROW, false, true),
                (THROW, false, false),
                (IDLE, false, false),
            ]
            .into_iter()
            .enumerate()
            {
                let before = link.carrying;
                link.carrying = carrying(phase, attached);
                // The Lift owner uses Action::Cutscene to play the universal bank
                // throw, including the frames after the rock leaves the hand.
                link.action = if phase == THROW {
                    crate::player::Action::Cutscene
                } else {
                    crate::player::Action::Idle
                };
                link.set_bank_pose(phase == THROW);
                link.anim.anim = if phase == THROW {
                    crate::lift_math::CLIP_THROW
                } else {
                    0
                };
                let select = if i == 0 {
                    Selection {
                        navi: Some(actor.owner),
                        ..Selection::default()
                    }
                } else {
                    Selection::default()
                };
                let (prohibited, carried) = crate::lift_math::attention_input(&link, phase, before);
                state.update(
                    setting,
                    Conditions {
                        held: true,
                        pressed: i == 0,
                        prohibited,
                        talking: false,
                        closing_speaker: None,
                        charging: false,
                        boomerang: false,
                        fishing_blocked: false,
                        carrying: carried,
                        auto_focus: None,
                        clear_airborne_flags: true,
                    },
                    select,
                    link.pos,
                    0,
                    |k| (k == actor.owner).then_some(actor),
                );
                assert_eq!(state.focus, Some(actor.owner));
                assert_eq!(state.friendly, expect_carry || !hostile);
                assert!(!state.parallel);
            }
        }
    }
}

#[cfg(not(feature = "focusedconsumer"))]
#[test]
fn upright_child_mask_filters_both_stick_moves_before_nearest_hit() {
    use crate::sword::{DMG_DEKU_STICK, DMG_JUMP_KOKIRI, DMG_JUMP_MASTER, DMG_SLASH_KOKIRI};
    use crate::sword_collision::{cylinder_hit_distance, grass_hit_distance};
    use crate::{
        karebaba::{accepts_blade, tests::meadow, Stage, State, ACTOR_ID},
        nf::{Sq, W},
    };
    let room = meadow();
    let entry = room.entries().iter().find(|e| e.id == ACTOR_ID).unwrap();
    let mut state = State::from_entry(entry).unwrap();
    let home = entry.pos();
    // Idle and retracting bodies have the hard mask, not the upright mask.
    assert!(accepts_blade(state.damage_mask, DMG_DEKU_STICK));
    assert!(accepts_blade(state.damage_mask, DMG_JUMP_MASTER));
    for _ in 0..11 {
        state.tick(W::ZERO, W::ZERO, false).unwrap();
    }
    assert_eq!(state.stage, Stage::Upright);
    // The sweep's previous edge lies at z=-30. A second cylinder behind
    // the plant should be reachable only when the blade passes through.
    let quad = [[-2, 20, 35], [2, 20, 35], [-2, 20, -30], [2, 20, -30]]
        .map(|p| core::array::from_fn(|i| W::units(home[i] + p[i])));
    let body = cylinder_hit_distance(
        &quad,
        home,
        W::units(i32::from(state.body_radius)),
        W::units(i32::from(state.body_height)),
        Sq::MAX,
    )
    .unwrap();
    let behind = [home[0], home[1], home[2] + 30];
    let grass = grass_hit_distance(&quad, behind, Sq::MAX).unwrap();
    assert!(body < grass);
    for (flags, cuts) in [
        (DMG_SLASH_KOKIRI, true),
        (DMG_JUMP_KOKIRI, true),
        (DMG_DEKU_STICK, false),
        (DMG_JUMP_MASTER, false),
        (0, false),
    ] {
        let eligible = accepts_blade(state.damage_mask, flags);
        assert_eq!(eligible, cuts, "attack mask {flags:#x}");
        let prop = grass_hit_distance(&quad, behind, if eligible { body } else { Sq::MAX });
        assert_eq!(prop, if cuts { None } else { Some(grass) });
    }
}
