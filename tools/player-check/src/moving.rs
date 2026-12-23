//! Real Player dispatch. No upper action, pose, or recoil step supplied by this test.
use crate::{
    collision::Col,
    dyna_owners::ActorOwner,
    nf::W,
    player::{
        focus::{FocusInput, FocusTarget, FocusTick},
        Input, Player, TalkOffer,
    },
    player_body::{State, SHIELDING},
    player_focus_bank::Model,
    shield::Equipment,
    shield_collision::{right_hand, Hit},
    shield_guard::{Guard, Tick},
    skeleton::{rot_y16, Pose, Skm},
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Case {
    Ordinary,
    Parallel,
    Friendly,
    Hostile,
    NoShield,
    NoFocusBank,
    Tap,
    Interrupt,
    Unequip,
    Talk,
    Loss,
    Recoil,
    Repeat,
    AgainstWall,
    RecoilTalk,
}

fn trial(case: Case, drawn: bool, stick: bool, side: i32) {
    trial_with_actor(case, drawn, stick, side, false)
}

fn trial_with_actor(case: Case, drawn: bool, stick: bool, side: i32, carrying: bool) {
    use Case::*;
    let path = std::path::PathBuf::from(std::env::var_os("OOT_MIDO_DATA").unwrap());
    let body_bytes = std::fs::read(path.join("link.skm")).unwrap();
    let focus_bytes = std::fs::read(path.join("focus.skm")).unwrap();
    let col_bytes = std::fs::read(path.join("scenes/spot04_scene.col")).unwrap();
    let body = Skm::new(&body_bytes).unwrap();
    let bank = Skm::new(&focus_bytes).unwrap();
    let room = Col::new(&col_bytes).unwrap();
    let ordinary = crate::shield_guard::test_bank();
    let z = if case == AgainstWall { -580 } else { -540 };
    let mut link = Player::new([-461, 0, z], 0);
    link.on_ground = true;
    link.carrying = carrying;
    let mut guard = Guard::new(link.pos);
    let mut x = 0;
    for i in 0..27 {
        let before = link.pos;
        let parallel = !matches!(case, Ordinary | Friendly | Hostile) && !(case == Loss && i >= 19);
        let target = matches!(case, Friendly | Hostile).then_some(FocusTarget {
            owner: ActorOwner {
                profile: 0x11,
                slot: 1,
                generation: 1,
            },
            focus: [W::units(-461), W::units(36), W::units(z + 100)],
        });
        let r = (16..if case == Tap { 17 } else { 21 }).contains(&i);
        let deku = case != NoShield && !(case == Unequip && i >= 19);
        let svc = Tick {
            equipment: Equipment {
                deku,
                kokiri_on_b: true,
            },
            bank: Some(&ordinary),
            r_held: r,
            gameplay_owned: case != Interrupt || i < 19,
            parallel,
            focus: target.is_some(),
            sword_in_hand: drawn,
            stick_out: stick,
        };
        let focus = (case != NoFocusBank).then_some(FocusTick {
            bank: &bank,
            input: FocusInput {
                target,
                parallel,
                friendly: parallel || case == Friendly,
                parallel_yaw: 0,
                reticle_spin: 0,
                rotation_blocked: guard.owns_player(),
                model: if drawn { Model::OneHanded } else { Model::Free },
            },
        });
        let pad = Input {
            stick_x: if i >= 8 { side } else { 0 },
            ..Input::default()
        };
        if (case == Talk && i == 19) || (case == RecoilTalk && i == 20) {
            link.offer_talk(TalkOffer {
                actor: 1,
                text_id: 0x1000,
                xz_dist: 40,
                npc: true,
                auto: true,
            });
        }
        let ev = link.update_tick_focus_background(
            &pad,
            0,
            Some(&room),
            &body,
            Some((&mut guard, svc)),
            None,
            None,
            None,
            focus,
            None,
        );
        let active = guard.defending();
        if carrying {
            // The carry action tries targeted defense before continuing to
            // animate the object. Only successful posture can detach it.
            let detached = i >= 16 && !matches!(case, NoFocusBank | NoShield);
            assert_eq!(link.carrying, !detached, "{case:?} t={i} detached");
            assert_eq!(ev.detach_carried, detached && i == 16, "{case:?} t={i} drop");
        } else {
            assert!(!ev.detach_carried);
        }
        link.publish_body(State {
            flags1: if active { SHIELDING } else { 0 },
            ..Default::default()
        });
        let mut pose = Pose::collision_scratch();
        let mixed = guard.register_upper(&body, &link, &mut pose);
        if !mixed {
            guard.register_tick(Some(&ordinary), &link, &pose, true);
        }
        let shield = guard.collision.shield;
        if i < 16 {
            x = link.pos[0];
            continue;
        }
        if (case == Talk && i == 19) || (case == RecoilTalk && i == 20) {
            assert_eq!(ev.talk, Some((1, 0x1000)));
            assert!(!active && !mixed && shield.is_none());
            return;
        }
        if case == Loss && i >= 19 {
            assert!(!mixed);
            assert_eq!(guard.shielding(), i < 21);
            continue;
        }
        let hit = matches!(case, Recoil | Repeat | AgainstWall | RecoilTalk);
        let release = if !hit {
            21
        } else if side == 0 {
            23
        } else {
            24
        };
        let expected = deku
            && !matches!(case, Tap | NoFocusBank)
            && (case == Ordinary || i > 16)
            && i < release
            && !(case == Interrupt && i >= 19);
        assert_eq!(
            active, expected,
            "{case:?} t={i} side={side} drawn={drawn} stick={stick}"
        );
        assert_eq!(shield.is_some(), expected && !stick, "{case:?} t={i}");
        if case != Ordinary {
            assert!(!guard.owns_player());
        }
        if i == 20 && side != 0 {
            assert_ne!(x, link.pos[0]);
        }
        if mixed {
            let mut draw = Pose::new();
            guard.compose_upper(&body, &link, &mut draw).unwrap();
            assert_eq!(draw.pos[..21], pose.pos[..21]);
            assert_eq!(draw.rot[..21], pose.rot[..21]);
            let mut lower = Pose::new();
            lower.root_scale = 2621; // CHILD_LINK_ROOT_SCALE in the renderer
            assert!(link.focus_pose(&body, &rot_y16(link.shape_yaw), &mut lower));
            if side != 0 {
                assert_eq!(pose.pos[..9], lower.pos[..9]);
                assert_eq!(pose.rot[..9], lower.rot[..9]);
            }
        }
        if hit && i == 19 {
            assert_eq!(link.speed_xz, -10 * 4096);
        }
        if hit && i == 20 {
            if case == Repeat {
                assert_eq!(link.speed_xz, -10 * 4096);
                return;
            }
            if side == 0 {
                assert_eq!(
                    link.pos[2] - before[2],
                    if case == AgainstWall {
                        -9 * 256
                    } else {
                        -15 * 256
                    }
                );
            }
            assert_eq!(link.speed_xz, -2 * 4096);
        }
        if let Some(q) = shield.filter(|_| mixed) {
            assert_eq!(
                q.vertices,
                right_hand(&pose, link.pos, true).unwrap().vertices
            );
            let mut center =
                std::array::from_fn(|k| q.vertices.iter().map(|v| v[k].trunc()).sum::<i32>() / 4);
            center[1] -= 6;
            let contact = guard.collision.nutsball(center, 0xFFCFFFFF, true);
            assert!(matches!(contact, Some(Hit::Bounce { .. })));
            if hit && (i == 18 || (case == Repeat && i == 19)) {
                guard.record_hit(contact.unwrap());
            }
            center[1] += 150;
            assert!(guard.collision.nutsball(center, 1, true).is_none());
        }
    }
}

#[test]
fn guard_and_locomotion_share_actual_player_updates() {
    for mode in [Case::Parallel, Case::Hostile, Case::Friendly] {
        for x in [-50, 0, 50] {
            for (drawn, stick) in [(false, false), (true, false), (false, true)] {
                trial(mode, drawn, stick, x);
            }
        }
    }
}
#[test]
fn transfer_and_cancellation_remove_the_old_collider() {
    use Case::*;
    for mode in [
        Ordinary,
        NoShield,
        NoFocusBank,
        Tap,
        Interrupt,
        Unequip,
        Talk,
        Loss,
    ] {
        trial(mode, false, false, 0);
    }
}
#[test]
fn entering_defense_detaches_a_carried_actor_only_on_acceptance() {
    for mode in [Case::Parallel, Case::Friendly, Case::Ordinary, Case::NoShield, Case::NoFocusBank] {
        trial_with_actor(mode, false, false, 0, true);
    }
}
#[test]
fn actual_quad_recoils_after_motion_integration() {
    for x in [-50, 0, 50] {
        trial(Case::Recoil, true, false, x);
    }
    for mode in [Case::Repeat, Case::AgainstWall, Case::RecoilTalk] {
        trial(mode, false, false, 0);
    }
}
