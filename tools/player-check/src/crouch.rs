//! Compare the opt-in eight-clip defense bank against all original seven clips.
use crate::{
    collision::Col,
    player::{Action, Input, Player, TalkOffer},
    player_items::Stick,
    shield::{Equipment, Phase as ShieldPhase},
    shield_guard::{Guard, Tick as Defense},
    skeleton::{Pose, Skm},
    sword::{self, Bank, Phase, Sword, Tick as Melee},
};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(std::env::var_os(name).expect(name)).expect(name)
}

#[test]
fn crouch_stab_uses_guard_pose_and_preserves_both_quad_masks() {
    let raw = fixture("OOT_CROUCH_BANK");
    let defense = Skm::new(&raw).unwrap();
    let previous = std::fs::read(
        std::path::PathBuf::from(std::env::var_os("OOT_MIDO_DATA").unwrap()).join("guard.skm"),
    )
    .unwrap();
    let old = Skm::new(&previous).unwrap();
    assert!(Guard::bank_valid(&defense));
    assert!(!Guard::bank_valid(&old));
    assert!(crate::player_hit::clip_bank_matches(
        &defense,
        &[5, 20, 5, 2, 20, 5, 9, 5]
    ));
    for yaw in [0, 0x7400, -0x6800] {
        let player = Player::new([65, 0, -235], yaw);
        let mut guard = Guard::new(player.pos);
        guard.yaw = 1200;
        guard.pitch = -2400;
        for (clip, desc) in defense.anims().iter().enumerate() {
            guard.animation.play_once(&defense, clip as u8);
            for f in 0..desc.frame_count {
                guard.animation.set_frame(i32::from(f) << 12);
                let mut a = Pose::new();
                let mut b = Pose::collision_scratch();
                assert!(guard.compute_pose(&defense, &player, &mut a));
                assert!(guard.compute_pose(&defense, &player, &mut b));
                assert_eq!(
                    (a.num_limbs, a.root, a.root_scale),
                    (b.num_limbs, b.root, b.root_scale)
                );
                let n = a.num_limbs as usize;
                assert_eq!(a.pos[..n], b.pos[..n]);
                assert_eq!(a.rot[..n], b.rot[..n]);
            }
        }
    }
    for (clip, desc) in old.anims().iter().enumerate() {
        for frame in 0..desc.frame_count as usize {
            // The decoder reuses scratch memory. Copy before decoding the next pose.
            let expected = old.frame(clip, frame).unwrap().to_vec();
            assert_eq!(defense.frame(clip, frame).unwrap(), expected);
        }
    }
    let body_bytes = fixture("OOT_CRAWL_SKM");
    let room_bytes = fixture("OOT_CRAWL_COL");
    let sword_bytes = fixture("OOT_SWORD_BANK");
    let weapon = Bank::parse(&sword_bytes).unwrap();
    let clips = Box::leak(fixture("OOT_CLIP_BANK").into_boxed_slice());
    let body = Skm::new(&body_bytes).unwrap();
    let room = Col::new(&room_bytes).unwrap();
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Case {
        Hold,
        Release,
        TalkFirst,
        TalkDuring,
        Bounce,
        Sheathed,
        FreshStick,
        SwordThenStick,
        SwingThenStick,
        WrongButton,
    }
    use Case::*;
    let mut cases = vec![
        (false, Hold),
        (true, Hold),
        (false, Release),
        (true, Release),
        (false, TalkFirst),
        (false, TalkDuring),
        (true, Bounce),
        (false, Sheathed),
        (false, FreshStick),
        (false, SwordThenStick),
        (true, SwordThenStick),
        (false, SwingThenStick),
        (true, SwingThenStick),
        (false, WrongButton),
    ]
    .into_iter()
    .map(|(jump, case)| (jump, case, None))
    .collect::<Vec<_>>();
    for case in [FreshStick, SwingThenStick] {
        for contact in [
            Contact::Wall,
            Contact::Miss,
            Contact::Sliding,
            Contact::Hard,
        ] {
            cases.push((false, case, Some(contact)));
        }
    }
    cases.push((true, Hold, Some(Contact::Hard)));
    cases.push((true, SwingThenStick, Some(Contact::Hard)));
    cases.push((false, FreshStick, Some(Contact::Half)));
    cases.push((false, FreshStick, Some(Contact::Empty)));
    assert_eq!(cases.len(), 26);
    for (jump, case, contact) in cases {
        let mut blade = Sword::new();
        blade.moves = Some(Skm::new(clips).unwrap());
        blade.equipped = true;
        let mut stick = Stick::new();
        if !matches!(case, FreshStick | WrongButton) {
            let sword = case != SwingThenStick;
            assert!(blade.press_selected(&weapon, sword, true, -1, false, false, false));
            for _ in 0..60 {
                blade.advance(&weapon);
            }
            assert_eq!(blade.in_hand, sword);
        }
        if jump {
            assert!(blade.press_jump(&weapon, true, true));
            blade.grounded = false;
            for _ in 0..14 {
                blade.advance(&weapon);
            }
            blade.grounded = true;
            for _ in 0..60 {
                blade.advance(&weapon);
            }
        }
        let mask = if case == SwingThenStick {
            if jump {
                sword::DMG_JUMP_MASTER
            } else {
                sword::DMG_DEKU_STICK
            }
        } else if jump {
            sword::DMG_JUMP_KOKIRI
        } else {
            sword::DMG_SLASH_KOKIRI
        };
        assert_eq!(blade.dmg_flags(), mask);
        if matches!(case, Sheathed | SwordThenStick) {
            assert!(!blade.begin_putaway(&weapon));
            assert_eq!(blade.phase, Phase::Putaway);
            for _ in 0..30 {
                blade.advance(&weapon);
            }
            assert!(!blade.in_hand);
        }
        if matches!(
            case,
            FreshStick | SwordThenStick | SwingThenStick | WrongButton
        ) {
            assert!(stick.equip(1));
        }
        let mut link = Player::new([65, 0, -235], 0x7400);
        let mut guard = Guard::new(link.pos);
        for i in -10..=5 {
            let r = i >= -6 && (case != Release || i <= 0);
            let talk = case == TalkFirst && i == 0 || case == TalkDuring && i == 2;
            if talk {
                link.offer_talk(TalkOffer {
                    actor: 17,
                    text_id: 0x1033,
                    npc: true,
                    xz_dist: 30,
                    auto: false,
                });
            }
            if case == Bounce && i == 2 {
                let shield = guard.collision.shield.unwrap();
                let c = core::array::from_fn::<_, 3, _>(|j| {
                    shield.vertices.iter().map(|p| p[j].0).sum::<i32>() / 4
                });
                let nut = [c[0] / 256, c[1] / 256 - 6, c[2] / 256];
                let result = guard.collision.nutsball(nut, 0xffcfffff, true).unwrap();
                assert!(matches!(
                    result,
                    crate::shield_collision::Hit::Bounce { .. }
                ));
                guard.record_hit(result);
            }
            let defense_tick = Defense {
                equipment: Equipment {
                    deku: true,
                    kokiri_on_b: true,
                },
                bank: Some(&defense),
                r_held: r,
                gameplay_owned: true,
                parallel: false,
                focus: false,
                sword_in_hand: blade.in_hand,
                stick_out: stick.out,
            };
            let melee = Melee {
                sword: &mut blade,
                bank: &weapon,
                edges: if i != 0 {
                    0
                } else if case == WrongButton {
                    psx_pad::button::TRIANGLE
                } else if stick.out {
                    psx_pad::button::CIRCLE
                } else {
                    psx_pad::button::SQUARE
                },
                buttons: [0xff, 0xff, crate::c_items::STICK, 0xff],
                stick: &stick,
                held: i >= 0,
                equipped: true,
                gameplay_owned: true,
                targeting: false,
                hostile: false,
                outdoors: true,
            };
            let input = Input {
                a_press: talk,
                a_held: talk,
                stick_x: if (-4..=0).contains(&i) { -60 } else { 0 },
                ..Input::default()
            };
            link.update_with_melee(
                &input,
                link.shape_yaw,
                Some(&room),
                &body,
                &mut guard,
                defense_tick,
                None,
                Some(melee),
            );
            crate::sfx::take_requests();
            assert!(guard.register_stab(&defense, &link, &mut blade).is_none());
            let requests = crate::sfx::take_requests();
            if i == 1 {
                assert_eq!(
                    requests,
                    [
                        crate::sfx_ids::NA_SE_IT_SWORD_SWING,
                        crate::sfx_ids::NA_SE_VO_LI_SWORD_N_KID
                    ]
                );
            } else {
                assert!(requests.is_empty());
            }
            if i == 1 {
                if let Some(contact) = contact {
                    test_contact(
                        contact, &mut link, &mut blade, &mut guard, &defense, &mut stick,
                    );
                    break;
                }
            }
            if i < 0 {
                continue;
            }
            if case == WrongButton
                || case == TalkFirst
                || case == Sheathed
                || case == Bounce && i == 2
            {
                if case == WrongButton {
                    assert_eq!(guard.animation.anim, 1);
                }
                if case == TalkFirst {
                    assert_eq!(link.action, Action::Talk);
                }
                if case == Sheathed {
                    assert_eq!(guard.animation.anim, 4);
                }
                if case == Bounce {
                    assert_eq!(guard.animation.anim, 6);
                }
                assert!(!blade.weapon_active());
                assert!(blade.sweeps.iter().all(|s| s.last().is_none()));
                break;
            }
            if i < 4 {
                assert_eq!(link.action, Action::Guard);
                assert_eq!(guard.state.phase, ShieldPhase::Hold);
                assert_eq!(guard.collision.shield.is_some(), !stick.out);
                assert_eq!(
                    guard.animation.anim, 7,
                    "jump={jump} case={case:?} tick={i}"
                );
                assert_eq!(guard.animation.frame, [0, 6144, 12288, 16384][i as usize]);
                if i == 0 {
                    assert_ne!(guard.yaw, 0);
                    assert_eq!(link.yaw, link.shape_yaw.wrapping_add(guard.yaw));
                }
                assert_eq!(blade.attack_code(), 12);
                if i > 0 {
                    let mut pose = Pose::new();
                    assert!(guard.compute_pose(&defense, &link, &mut pose));
                    if i == 1 {
                        let mut unguarded = Sword::new();
                        unguarded.collider_active = true;
                        assert!(unguarded.register_trail(&pose, link.pos, false).is_some());
                        assert!(unguarded.register_trail(&pose, link.pos, false).is_none());
                    }
                    if !stick.out {
                        let right =
                            crate::shield_collision::right_hand(&pose, link.pos, true).unwrap();
                        assert_eq!(guard.collision.shield.unwrap().vertices, right.vertices);
                    }
                    let reach = if stick.out { 6200 } else { 4200 };
                    for (side, (y, z)) in [(-400, 1000), (1400, -1000)].into_iter().enumerate() {
                        let tip = core::array::from_fn(|j| {
                            let [a, b, c] = pose.rot[15].m[j];
                            crate::nf::from_limb(
                                link.pos[j],
                                pose.pos[15][j],
                                i32::from(a) * reach + i32::from(b) * y + i32::from(c) * z,
                            )
                        });
                        assert_eq!(blade.sweeps[side].last().unwrap()[0], tip);
                    }
                }
            } else if case == Release {
                assert_eq!(guard.state.phase, ShieldPhase::Release);
                assert!(guard.collision.shield.is_none());
            } else {
                assert_eq!(
                    guard.animation.anim,
                    if stick.out { 1 } else { 4 },
                    "held input must not retrigger"
                );
            }
            assert_eq!(blade.weapon_active(), (1..=3).contains(&i));
            for side in 0..2 {
                assert_eq!(blade.dmg_flags(), mask);
                assert_eq!(blade.sweeps[side].last().is_some(), (1..=3).contains(&i));
                assert_eq!(blade.sweeps[side].take().is_some(), (2..=3).contains(&i));
            }
        }
    }
}

#[derive(Copy, Clone, PartialEq, Debug)]
enum Contact {
    Wall,
    Miss,
    Sliding,
    Hard,
    Half,
    Empty,
}

/// Spatial fixture only. Register the actual first live pose on both sides
/// of a Room 6 wall boundary. The hard AT flag is a separate input control.
fn test_contact(
    case: Contact,
    link: &mut Player,
    blade: &mut Sword,
    guard: &mut Guard,
    defense: &Skm,
    stick: &mut Stick,
) {
    use crate::{fixed::ONE, rumble, sfx, sfx_ids::*};
    use Contact::*;
    let mesh = std::fs::read(
        std::path::PathBuf::from(std::env::var_os("OOT_MIDO_DATA").unwrap())
            .join("scenes/ydan_scene.col"),
    )
    .unwrap();
    let col = Col::new(&mesh).unwrap();
    let z = if case == Miss { 952 } else { 951 };
    link.pos = Player::new([-1650, -760, z], 0).pos;
    let mut ammo = 2;
    let phase = blade.phase;
    let mut pose = Pose::new();
    assert!(guard.compute_pose(defense, link, &mut pose));
    for sweep in &mut blade.sweeps {
        sweep.reset();
    }
    blade.register_draw(&pose, link.pos);
    let wall = blade.wall_line_contact(&col);
    if stick.out {
        assert_eq!(wall.map(|h| h.0), (case != Miss).then_some(10));
    }
    sfx::take_requests();
    rumble::reset();
    assert_eq!(guard.animation.frame, 6144);
    // The previous pose intersects, but frame 1.5 is too early to test walls.
    assert!(!guard.stab_contact(link, blade, Some(&col), None, stick, &mut ammo));
    assert_eq!((ammo, link.speed_xz, rumble::strength()), (2, 0, 0));
    let (in_hand, out) = (blade.in_hand, stick.out);
    let advance = |guard: &mut Guard, link: &mut Player, r: bool| {
        guard.tick(
            link,
            &Input::default(),
            link.shape_yaw,
            Equipment {
                deku: true,
                kokiri_on_b: true,
            },
            Some(defense),
            r,
            true,
            false,
            false,
            in_hand,
            out,
        );
    };
    advance(guard, link, true);
    assert_eq!(guard.animation.frame, 3 * ONE);
    if case == Sliding {
        link.speed_xz = -ONE;
    }
    let hard = matches!(case, Hard | Half | Empty);
    if case == Half {
        stick.length = ONE / 2;
        blade.stick_length = ONE / 2;
    }
    if case == Empty {
        ammo = 0;
    }
    let at = hard.then_some(crate::sword_collision::HardHit::Stone([-1651, -751, 874]));
    let freeze = guard.stab_contact(link, blade, Some(&col), at, stick, &mut ammo);
    assert_eq!(freeze, hard);
    assert_eq!(blade.phase, phase);
    assert_eq!(guard.animation.anim, 7);
    assert!(guard.shielding());
    if case == Sliding || case == Miss {
        assert_eq!((ammo, rumble::strength()), (2, 0));
        assert_eq!(link.speed_xz, if case == Sliding { -ONE } else { 0 });
        assert!(sfx::take_requests().is_empty());
        return;
    }
    assert_eq!((rumble::strength(), rumble::duration()), (180, 20));
    rumble::reset();
    assert_eq!(link.speed_xz, if hard { -18 * ONE } else { -14 * ONE });
    let mut expected = vec![
        if case == Wall || blade.dmg_flags() == sword::DMG_DEKU_STICK {
            NA_SE_IT_REFLECTION_WOOD
        } else {
            NA_SE_IT_SHIELD_BOUND
        },
    ];
    if matches!(case, Half | Empty) {
        assert_eq!(ammo, if case == Half { 2 } else { 0 });
        assert!(!stick.changing());
    } else if stick.out {
        expected.push(NA_SE_IT_WOODSTICK_BROKEN);
        assert_eq!(
            (ammo, stick.length, blade.stick_length),
            (1, ONE / 2, ONE / 2)
        );
        assert!(stick.changing());
    } else {
        assert_eq!(ammo, 2);
    }
    assert_eq!(sfx::take_requests(), expected);
    assert!(guard.register_stab(defense, link, blade).is_none());
    assert!(blade.weapon_active());
    advance(guard, link, false);
    // A normal wall leaves the stab running. A hard bounce permits
    // immediate lowering on this next update without a sword rebound clip.
    assert_eq!(
        guard.state.phase,
        if hard {
            ShieldPhase::Release
        } else {
            ShieldPhase::Hold
        }
    );
    assert!(guard.register_stab(defense, link, blade).is_none());
    assert_eq!(blade.weapon_active(), !hard);
    if stick.changing() {
        for _ in 0..3 {
            stick.tick();
            assert!(stick.out);
        }
        stick.tick();
        assert!(!stick.out);
    }
}
