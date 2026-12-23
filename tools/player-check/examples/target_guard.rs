//! Validate the optional targeting guard bank against the raw cook and
//! the existing pose and collision code. This tests composition in isolation.
//! Run with raw.skm, packed.skm and focus.skm as positional arguments.
//! Generate the first two with --target-guard-bank, adding --pack-clips
//! --share-streams for the second. See z_player.c sUpperBodyLimbCopyMap.
use oot_player_check::{player_hit::clip_bank_matches, skeleton::Skm};
use oot_player_check::{
    shield_collision::{right_hand, Frame, Hit},
    skeleton::{euler_zyx, Pose},
};
fn verify_pose(guard: &Skm<'_>) {
    let data = std::fs::read(std::env::args_os().nth(3).expect("focus bank")).unwrap();
    let focus = Skm::new(&data).unwrap();
    let mut checked = 0;
    // Player_UpdateUpperBody, moving path. The translation occupies
    // joint 0. PLAYER_LIMB_UPPER is joint 10 and skeleton index 9.
    for (i, desc) in focus.anims().iter().enumerate() {
        for f in 0..usize::from(desc.frame_count) {
            let base = focus.frame(i, f).unwrap().to_vec();
            for arm in [0, 2] {
                let upper = guard.frame(arm, 2).unwrap();
                let mixed = oot_player_check::target_guard::combine(
                    base.as_slice().try_into().unwrap(),
                    upper,
                    false,
                )
                .unwrap();
                for yaw in [0, 16384, -32768, -16384] {
                    let mut before = Pose::new();
                    before.root_scale = 2621;
                    let mut pose = before;
                    let root = euler_zyx((0, yaw, 0));
                    assert!(before.compute_joint_table(&focus, &base, &root));
                    assert!(pose.compute_joint_table(&focus, &mixed, &root));
                    assert_eq!(&before.pos[..9], &pose.pos[..9]);
                    for limb in 0..9 {
                        assert_eq!(before.rot[limb].m, pose.rot[limb].m);
                    }
                    let shield = right_hand(&pose, [0; 3], true).unwrap();
                    let mut center = std::array::from_fn(|k| {
                        shield.vertices.iter().map(|v| v[k].trunc()).sum::<i32>() / 4
                    });
                    center[1] -= 6;
                    let frame = Frame {
                        shield: Some(shield),
                        ..Frame::EMPTY
                    };
                    assert!(matches!(
                        frame.nutsball(center, 1, true),
                        Some(Hit::Bounce { .. })
                    ));
                    assert!(frame.nutsball(center, 1, false).is_none());
                    center[1] += 150;
                    assert!(frame.nutsball(center, 1, true).is_none());
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0);
    println!("{checked} moving joint combinations preserved the lower body and bounced a centered test projectile, with two negative controls per pose");
}
fn main() {
    let raw = std::fs::read(std::env::args_os().nth(1).expect("raw guard bank")).unwrap();
    let packed = std::fs::read(std::env::args_os().nth(2).expect("packed guard bank")).unwrap();
    let a = Skm::new(&raw).unwrap();
    let b = Skm::new(&packed).unwrap();
    let counts = [3, 3, 3, 3, 8, 8, 7];
    for bank in [&a, &b] {
        assert!(clip_bank_matches(bank, &counts));
    }
    for (clip, n) in counts.into_iter().enumerate() {
        for frame in 0..usize::from(n) {
            let source = a.frame(clip, frame).unwrap();
            let decoded = b.frame(clip, frame).unwrap();
            assert_eq!(source, decoded, "clip {clip}, frame {frame}");
        }
        assert!(b.frame(clip, n.into()).is_none());
    }
    verify_pose(&b);
    verify_actions(&b);
    println!(
        "7 clips, 35 frames identical after guest decode. {} raw, {} packed bytes",
        raw.len(),
        packed.len()
    );
}

use oot_player_check::{
    dyna_owners::ActorOwner,
    nf::W,
    player::{
        focus::{FocusInput, FocusTarget, FocusTick},
        Input, Player,
    },
    player_body::{State as BodyState, SHIELDING},
    player_focus_bank::{self, Model},
    shield::Equipment,
    shield_guard::{Guard, Tick},
    target_guard::{self, Bank, Cue, Recoil, State},
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Ordinary,
    Parallel,
    Friendly,
    Hostile,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Trial {
    Hold,
    Hit,
    AgainstWall,
    Repeated,
    Talk,
    ExpiredOffer,
    Unequip,
}

fn verify_actions(upper: &Skm<'_>) {
    let path = std::path::PathBuf::from(std::env::args_os().nth(3).unwrap());
    let bytes = std::fs::read(&path).unwrap();
    let focus = Skm::new(&bytes).unwrap();
    assert!(player_focus_bank::valid(&focus));
    let link = std::fs::read(path.with_file_name("link.skm")).unwrap();
    let body = Skm::new(&link).unwrap();
    let data = std::fs::read(path.with_file_name("guard.skm")).unwrap();
    let guard = Skm::new(&data).unwrap();
    assert!(Guard::bank_valid(&guard));
    assert!(Bank::new(&guard).is_none());
    let scene = std::fs::read(path.with_file_name("scenes").join("spot04_scene.col")).unwrap();
    let banks = Banks {
        col: oot_player_check::collision::Col::new(&scene).unwrap(),
        focus,
        body,
        guard,
        upper: Bank::new(upper).unwrap(),
    };
    banks.run(Mode::Ordinary, true, false, 0, false, Trial::Hold);
    banks.run(Mode::Parallel, false, true, 50, false, Trial::Hold);
    banks.run(Mode::Parallel, true, false, 0, false, Trial::AgainstWall);
    for trial in [
        Trial::Repeated,
        Trial::Talk,
        Trial::ExpiredOffer,
        Trial::Unequip,
    ] {
        banks.run(Mode::Friendly, true, false, 50, false, trial);
    }
    for mode in [Mode::Parallel, Mode::Friendly, Mode::Hostile] {
        for side in [-50, 0, 50] {
            for drawn in [false, true] {
                banks.run(mode, true, drawn, side, false, Trial::Hold);
                banks.run(mode, true, drawn, side, false, Trial::Hit);
            }
            banks.run(mode, true, false, side, true, Trial::Hold);
        }
    }
    println!("52 player scenarios passed: two controls, 18 holds, 18 impact recoveries, nine stick holds, wall, repeated hit, talk, expired offer and unequip");
}

struct Banks<'a> {
    col: oot_player_check::collision::Col<'a>,
    focus: Skm<'a>,
    body: Skm<'a>,
    guard: Skm<'a>,
    upper: Bank<'a>,
}
impl Banks<'_> {
    fn run(&self, mode: Mode, equipped: bool, drawn: bool, side: i32, stick: bool, trial: Trial) {
        let impact = trial != Trial::Hold;
        let z = if trial == Trial::AgainstWall {
            -580
        } else {
            -540
        };
        let mut player = Player::new([-461, 0, z], 0);
        player.on_ground = true;
        let mut guard = Guard::new(player.pos);
        let mut upper = State::default();
        let target = matches!(mode, Mode::Friendly | Mode::Hostile).then_some(FocusTarget {
            owner: ActorOwner {
                profile: 0x11,
                slot: 1,
                generation: 1,
            },
            focus: [W::units(-461), W::units(36), W::units(z + 100)],
        });
        let parallel = mode == Mode::Parallel;
        let mut before = 0;
        let mut bounced = false;
        for i in 0..27 {
            let deku = equipped && !(trial == Trial::Unequip && i >= 20);
            if (trial == Trial::ExpiredOffer && i == 19) || (trial == Trial::Talk && i == 20) {
                player.offer_talk(oot_player_check::player::TalkOffer {
                    actor: 1,
                    text_id: 0x1000,
                    xz_dist: 40,
                    npc: true,
                    auto: true,
                });
            }
            let r = (16..21).contains(&i);
            let services = Tick {
                equipment: Equipment {
                    deku,
                    kokiri_on_b: true,
                },
                bank: Some(&self.guard),
                r_held: r,
                gameplay_owned: true,
                parallel,
                focus: target.is_some(),
                sword_in_hand: drawn,
                stick_out: stick,
            };
            let focused = FocusTick {
                bank: &self.focus,
                input: FocusInput {
                    target,
                    parallel,
                    friendly: matches!(mode, Mode::Friendly | Mode::Parallel),
                    parallel_yaw: 0,
                    reticle_spin: 0,
                    rotation_blocked: guard.owns_player(),
                    model: if drawn { Model::OneHanded } else { Model::Free },
                },
            };
            let input = Input {
                stick_x: if i >= 8 { side } else { 0 },
                ..Input::default()
            };
            let mut request = target_guard::Input {
                admitted: deku && !guard.owns_player(),
                may_enter: parallel || target.is_some(),
                r_held: r,
                stick_out: stick,
                bounced,
            };
            let old_pos = player.pos;
            let old_yaw = player.shape_yaw;
            let reaction = upper.recoil_tick(request, &mut player, &input, &self.col, &self.body);
            if impact && i == 19 {
                assert_eq!(reaction, Some(Recoil::Locked));
                assert_eq!(player.speed_xz, -10 * 4096);
                assert_eq!(player.yaw, old_yaw);
                if side == 0 {
                    assert_eq!(old_pos, player.pos);
                }
            }
            if impact && i == 20 {
                match trial {
                    Trial::Talk => {
                        assert_eq!(reaction, Some(Recoil::Talk(1, 0x1000)));
                        assert!(player.is_talking() && !upper.shielding());
                        return;
                    }
                    Trial::Repeated => {
                        assert_eq!(reaction, Some(Recoil::Locked));
                        assert_eq!(player.speed_xz, -10 * 4096);
                        assert!(upper.shielding());
                        return;
                    }
                    Trial::AgainstWall => {
                        assert_eq!(reaction, Some(Recoil::Locked));
                        assert_eq!(player.wall_poly, Some(195));
                        assert_eq!(player.pos[2] - old_pos[2], -9 * 256);
                        return;
                    }
                    Trial::Unequip => {
                        assert!(reaction.is_none());
                        upper.tick(request, &player);
                        assert!(!upper.shielding());
                        assert!(upper
                            .compose(&self.upper, &self.body, &player, &mut Pose::new())
                            .is_none());
                        return;
                    }
                    _ => {}
                }
                assert_eq!(
                    reaction,
                    Some(if side == 0 {
                        Recoil::Locked
                    } else {
                        Recoil::Movement
                    })
                );
                assert_eq!(player.speed_xz, -2 * 4096);
                if side == 0 {
                    assert_eq!(
                        player.pos[2] - old_pos[2],
                        -15 * 256,
                        "{mode:?} yaw={old_yaw} old={old_pos:?} pos={:?} wall={:?}",
                        player.pos,
                        player.wall_poly
                    );
                }
            }
            if impact && i == 21 && side == 0 {
                assert_eq!(player.pos[2] - old_pos[2], -3 * 256);
                assert_eq!(player.speed_xz, 0);
                assert_eq!(reaction, Some(Recoil::Locked));
            }
            if impact && i == 22 && side == 0 {
                assert_eq!(reaction, Some(Recoil::Hold));
            }
            let cue = if reaction.is_none() {
                player.update_tick_focus_background(
                    &input,
                    0,
                    Some(&self.col),
                    &self.body,
                    Some((&mut guard, services)),
                    None,
                    None,
                    None,
                    Some(focused),
                    None,
                );
                request.admitted = deku && !guard.owns_player();
                upper.tick(request, &player)
            } else {
                None
            };
            assert!(player.on_ground);
            let ordinary = mode == Mode::Ordinary;
            if !ordinary {
                assert!(!guard.owns_player());
            }
            let original_pos = player.pos;
            bounced = false;
            let mut pose = Pose::new();
            pose.root_scale = 2621;
            let mut base = pose;
            let posed =
                player.focus_pose(&self.body, &euler_zyx((0, player.shape_yaw, 0)), &mut base);
            let mixed = upper.compose(&self.upper, &self.body, &player, &mut pose);
            if !ordinary && i >= 16 {
                assert!(posed);
                if side != 0 && mixed.is_some() {
                    assert_eq!(base.pos[..9], pose.pos[..9]);
                    for k in 0..9 {
                        assert_eq!(base.rot[k].m, pose.rot[k].m);
                    }
                }
            }
            if mixed.is_none() {
                pose = base;
                if guard.owns_player() {
                    assert!(guard.compute_pose(&self.guard, &player, &mut pose));
                }
            }
            assert_eq!(player.pos, original_pos);
            player.record_body_draw(&pose, player.pos_units());
            let active = guard.shielding() || upper.shielding();
            player.publish_body(BodyState {
                flags1: if active { SHIELDING } else { 0 },
                ..Default::default()
            });
            let frame = if let Some(sample) = mixed {
                sample.collision(&player)
            } else {
                guard.register_tick(Some(&self.guard), &player, &pose, true);
                guard.collision
            };
            if i < 16 {
                before = player.pos[0];
                continue;
            }
            // First contact on 18, consumed on 19. The interrupt window
            // double-steps the upper clip while recoil owns the lower action.
            let release = if !impact {
                21
            } else if side == 0 {
                23
            } else {
                24
            };
            let expected = deku && (ordinary || i > 16) && i < release;
            assert_eq!(active, expected, "{mode:?} tick {i}");
            assert_eq!(frame.shield.is_some(), expected && !stick);
            if !ordinary && deku {
                assert_eq!(
                    cue,
                    if i == 16 {
                        Some(Cue::Posture)
                    } else if i == release {
                        Some(Cue::Remove)
                    } else {
                        None
                    }
                );
            }
            if i == 20 && side != 0 {
                assert_ne!(player.pos[0], before);
            }
            if let Some(quad) = frame.shield {
                let drawn_hand = right_hand(&pose, player.pos, true).unwrap();
                assert_eq!(drawn_hand.vertices, quad.vertices);
                assert_eq!(drawn_hand.matrix_yaw, quad.matrix_yaw);
                let mut center = std::array::from_fn(|k| {
                    quad.vertices.iter().map(|v| v[k].trunc()).sum::<i32>() / 4
                });
                center[1] -= 6;
                let contact = frame.nutsball(center, 0xFFCFFFFF, true);
                assert!(
                    matches!(contact,Some(Hit::Bounce{shield_matrix_yaw,..}) if shield_matrix_yaw==quad.matrix_yaw)
                );
                assert!(!matches!(
                    frame.nutsball(center, 0xFFCFFFFF, false),
                    Some(Hit::Bounce { .. })
                ));
                center[1] += 150;
                assert!(frame.nutsball(center, 0xFFCFFFFF, true).is_none());
                bounced = impact
                    && (i == 18 || (trial == Trial::Repeated && i == 19))
                    && matches!(contact, Some(Hit::Bounce { .. }));
            }
        }
    }
}
