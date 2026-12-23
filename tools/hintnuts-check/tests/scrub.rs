use oot_hintnuts_check::{actors::Entry, collision::Col, hintnuts::{Act, Context, Counter, Scrub, Strike, CAT_BG, CAT_ENEMY, CAT_PROP}, nf::W, skeleton::Skm};
#[repr(C, align(4))]
struct Aligned<const N: usize>([u8; N]);
static SKM: Aligned<{ include_bytes!("../../../data/actors/hintnuts.skm").len() }> =
    Aligned(*include_bytes!("../../../data/actors/hintnuts.skm"));

fn entry(params: u16) -> Entry {
    Entry { id: 0x192, pos_x: -695, pos_y: 400, pos_z: 692, rot_x: 0, rot_y: 0, rot_z: 0, params }
}

#[test]
fn scrub_models_are_needed_only_in_the_placed_deku_rooms() {
    use oot_hintnuts_check::{actors::Oact, hintnuts::{ACTOR_ID, MAX_SCRUBS}};
    let skm = Skm::new(&SKM.0).unwrap();
    for room in 0..=11 {
        let data = std::fs::read(format!(
            "{}/../../data/scenes/ydan_room_{room}.oact", env!("CARGO_MANIFEST_DIR")
        )).unwrap();
        let placements = Oact::new(&data).unwrap();
        for clear in [false, true] {
            let count = placements.entries().iter().filter(|p| p.id == ACTOR_ID)
                .filter_map(|p| Scrub::new(1, p, &skm, 0x1000, 0x109B, clear, 1))
                .count();
            let expected = match room {
                1 => 1,
                4 if !clear => 1,
                9 => MAX_SCRUBS,
                _ => 0,
            };
            assert_eq!(count, expected, "room {room} with puzzle clear {clear}");
        }
    }
}

#[test]
fn a_running_scrub_turns_home_in_water_even_at_a_wall() {
    let skm = Skm::new(&SKM.0).unwrap();
    let mut scrub = Scrub::new(1, &entry(0x9c03), &skm, 0x1000, 0x109B, false, 1).unwrap();
    scrub.act = Act::Run;
    scrub.pos[0] -= W::units(100); // Home is east, the wall normal points west.
    scrub.wall = Some(-0x4000);
    for (in_water, expected_turn) in [(false, -0x0e38), (true, 0x0e38)] {
        let mut s = scrub;
        let ctx = Context { in_water, ..Context::default() };
        let (mut counter, mut flower) = (0, CAT_ENEMY);
        // One update chooses a heading. The next steps toward it.
        for _ in 0..2 {
            s.update(&skm, &ctx, &mut counter, &mut flower, None).unwrap();
        }
        assert_eq!(s.rot_y, expected_turn, "in_water={in_water}");
    }
}

#[test]
fn the_cooked_skeleton_has_every_clip() {
    let skm = Skm::new(&SKM.0).expect("scrub skm");
    assert_eq!(skm.num_limbs, 11);
    assert_eq!(skm.anims().len(), 9);
}

/// The room 1 scrub: popped up and throwing; struck by its own nut it runs, Link walks up and talks, the text reaches its event, the
/// scrub leaves, closes the box and its flower leaves the enemy list.
#[test]
fn the_hint_scrub_goes_through_its_whole_life() {
    let skm = Skm::new(&SKM.0).expect("scrub skm");
    let col = Col(core::marker::PhantomData);
    let mut scrub = Scrub::new(1, &entry(0x1a00), &skm, 0x1000, 0x109B, false, 1).expect("scrub");
    assert_eq!(scrub.text, 0x101A);
    let owner = oot_hintnuts_check::dyna_owners::ActorOwner { profile: 0x192, slot: scrub.slot, generation: 1 };
    let hidden = scrub.snapshot(owner, scrub.pos.map(|w| w.0), [0; 3]);
    assert!(hidden.enabled && hidden.hostile);
    assert_eq!(hidden.focus, hidden.world);
    assert_eq!(hidden.range, 3);
    let mut counter: Counter = 0;
    let mut flower = CAT_ENEMY;
    let mut ctx = Context { player: [W::units(-585), W::units(400), W::units(467)], ..Context::default() };
    let mut last = None;
    let (mut struck, mut talked, mut offered) = (false, false, 0);
    let mut hearts = 0;
    for tick in 0..3000 {
        let previous = (scrub.act, scrub.pos.map(W::trunc));
        if scrub.act == Act::Stand && !struck && tick > 100 { scrub.pending = Strike::Nut; struck = true; }
        let ev = scrub.update(&skm, &ctx, &mut counter, &mut flower, Some(&col)).expect("update");
        ctx.talk_accepted = false;
        if last != Some(scrub.act) {
            eprintln!("tick {tick}: {:?} pos {:?} cat {} flower {}", scrub.act, scrub.pos.map(|v| v.trunc()), scrub.category, flower);
            last = Some(scrub.act);
        }
        if let Some(c) = ev.category { assert_eq!(c, CAT_BG); }
        if struck && scrub.act == Act::Run && !talked {
            // Link stands next to it and presses A as soon as it is offered.
            ctx.player = [scrub.pos[0] + W::units(30), scrub.pos[1], scrub.pos[2]];
            if ev.offer.is_some() { offered += 1; if offered == 2 { ctx.talk_accepted = true; talked = true; } }
        }
        if scrub.act == Act::Talk { ctx.message_event = tick % 50 == 0 || ctx.message_event; }
        if let Some(pos) = ev.heart {
            assert_eq!((previous.0, scrub.act), (Act::Talk, Act::Leave));
            assert_eq!(pos, previous.1);
            hearts += 1;
        }
        if ev.kill {
            assert_eq!(hearts, 1);
            eprintln!("tick {tick}: killed, flower {:?}, close_text {}", ev.flower_category, ev.close_text);
            assert!(talked && ev.close_text && flower == CAT_PROP);
            return;
        }
    }
    panic!("the scrub never left ({:?})", scrub.act);
}

fn room9(params: u16, x: i16) -> Entry {
    Entry { id: 0x192, pos_x: x, pos_y: 400, pos_z: -900, rot_x: 0, rot_y: 0, rot_z: 0, params }
}

/// Room 9: three scrubs share the puzzle counter. Struck in the order 1, 2, 3 (each once it is up) the third one turns friendly,
/// tells its hint, leaves and sets the counter to 3, and the first two (frozen) sink and go; struck in a wrong order the counter runs
/// 0, -1, -2, -3 and the third wrong strike resets it to -4 and the scrubs rise again.
#[test]
fn the_three_scrubs_follow_the_puzzle_order() {
    let skm = Skm::new(&SKM.0).expect("scrub skm");
    let col = Col(core::marker::PhantomData);
    let mut scrubs: Vec<Scrub> = [(1u16, -662i16), (2, -311), (3, -946)].iter()
        .map(|&(p, x)| Scrub::new(p as u8, &room9(if p == 3 { 0x9c03 } else { p }, x), &skm, 0x1000, 0x109B, false, 7 + p as u32).expect("scrub"))
        .collect();
    assert_eq!(scrubs[2].text, 0x109C);
    let mut counter: Counter = 0;
    let mut flowers = [CAT_ENEMY; 3];
    let ctx = Context { player: [W::units(-600), scrubs[0].pos[1], W::units(-600)], ..Context::default() };
    // One tick of every scrub; `strike` names the scrub that gets a reflected nut once it is up (AC on).
    let errors = std::cell::Cell::new(0usize);
    let run = |scrubs: &mut Vec<Scrub>, counter: &mut Counter, flowers: &mut [u8; 3], strike: Option<usize>| -> Vec<usize> {
        let mut killed = vec![];
        if let Some(i) = strike {
            if scrubs[i].ac_cylinder().is_some() { scrubs[i].pending = Strike::Nut; }
        }
        for i in 0..3 {
            if scrubs[i].gone { continue; }
            let ev = scrubs[i].update(&skm, &ctx, counter, &mut flowers[i], Some(&col)).expect("update");
            for &sound in &ev.sounds[..usize::from(ev.sound_count)] {
                if sound == 0x4806 {
                    assert_eq!(*counter, -4, "error before reset");
                    errors.set(errors.get() + 1);
                }
            }
            if ev.kill { killed.push(i); }
        }
        killed
    };
    // Wrong order: 2, 3, 1.
    for (want, who) in [(-1, 1usize), (-2, 2), (-4, 0)] {
        let mut tick = 0;
        while counter != want {
            run(&mut scrubs, &mut counter, &mut flowers, Some(who));
            tick += 1;
            assert!(tick < 3000, "strike on scrub {who} never counted (counter {counter})");
        }
    }
    assert_eq!(counter, -4);
    assert_eq!(errors.get(), 1);
    // They rise again.
    for _ in 0..600 { run(&mut scrubs, &mut counter, &mut flowers, None); }
    assert!(scrubs.iter().all(|s| s.act != Act::Freeze), "the scrubs are still frozen after the reset");
    // Right order.
    for (want, who) in [(1, 0usize), (2, 1)] {
        let mut tick = 0;
        while counter != want {
            run(&mut scrubs, &mut counter, &mut flowers, Some(who));
            tick += 1;
            assert!(tick < 3000, "strike on scrub {who} never counted (counter {counter}, acts {:?})", scrubs.iter().map(|s| (s.act, s.ac_on)).collect::<Vec<_>>());
        }
    }
    let mut tick = 0;
    while scrubs[2].category == CAT_ENEMY {
        run(&mut scrubs, &mut counter, &mut flowers, Some(2));
        tick += 1;
        assert!(tick < 3000);
    }
    assert_eq!(counter, 2, "the third strike turns it friendly and does not count");
    assert_eq!(scrubs[2].category, CAT_BG);
    // Frozen scrubs cannot compete with the fleeing hint scrub for targeting.
    let snapshot = |s: &Scrub| s.snapshot(
        oot_hintnuts_check::dyna_owners::ActorOwner { profile: 0x192, slot: s.slot, generation: 1 },
        s.pos.map(|w| w.0), ctx.player.map(|w| w.0));
    // BeginFreeze still allows targeting until the stun animation finishes.
    for _ in 0..60 {
        if scrubs[..2].iter().all(|s| s.act == Act::Freeze) { break; }
        run(&mut scrubs, &mut counter, &mut flowers, None);
    }
    assert!(scrubs[..2].iter().all(|s| s.act == Act::Freeze && !snapshot(s).enabled));
    let hint = snapshot(&scrubs[2]);
    assert!(hint.enabled && !hint.hostile);
    assert_eq!(hint.category, CAT_BG);
    assert_eq!(hint.focus[1] - hint.world[1], 20 << 8);
    assert_eq!(errors.get(), 1, "duplicate error during retry");
    // The hint is told (the box reaches its event) and the third scrub leaves.
    let (mut set_clear, mut offers, mut talk_now) = (false, 0, false);
    let mut run_frames = 0;
    for _ in 0..4000 {
        let mut ctx = ctx;
        ctx.message_event = true;
        ctx.talk_accepted = false;
        // Once running, check both range boundaries. Lock-on bypasses
        // the ordinary cylinder, but never the scrub's 130-unit outer limit.
        let running = scrubs[2].act == Act::Run;
        if running { run_frames += 1; }
        let (distance, locked) = match run_frames {
            0 => (150, false),
            1 => (55, false),
            2 => (100, false),
            3 => (130, true),
            _ => (100, true),
        };
        ctx.player = [scrubs[2].pos[0] + W::units(distance), scrubs[2].pos[1], scrubs[2].pos[2]];
        ctx.locked_on = locked;
        ctx.talk_accepted = talk_now;
        talk_now = false;
        for i in 0..3 {
            if scrubs[i].gone { continue; }
            let ev = scrubs[i].update(&skm, &ctx, &mut counter, &mut flowers[i], Some(&col)).expect("update");
            assert!(!ev.sounds[..usize::from(ev.sound_count)].contains(&0x4806));
            if i == 2 && ev.set_clear { set_clear = true; }
            if i == 2 && running && !ctx.talk_accepted {
                assert_eq!(ev.offer.is_some(), matches!(run_frames, 1 | 4));
            }
            if i == 2 && ev.offer.is_some() {
                assert_eq!(scrubs[i].auto_talk, ctx.locked_on);
                offers += 1;
                talk_now = scrubs[i].auto_talk;
            }
        }
        if scrubs.iter().all(|s| s.gone) { break; }
    }
    assert_eq!(offers, 2);
    assert!(set_clear, "the room clear flag was never set");
    assert_eq!(counter, 3);
    assert!(scrubs.iter().all(|s| s.gone), "the frozen scrubs did not sink");
    assert!(flowers.iter().all(|&f| f == CAT_PROP));
}

#[test]
fn only_the_cheek_changes_as_the_nut_leaves_the_scrub() {
    use oot_hintnuts_check::{hintnuts::draw_pose, skeleton::{Pose, euler_zyx}};
    let skm = Skm::new(&SKM.0).unwrap();
    let mut scrub = Scrub::new(1, &entry(0x1a00), &skm, 0x1000, 0x109B, false, 1).unwrap();
    let ctx = Context { player: [W::units(-585), W::units(400), W::units(467)], ..Context::default() };
    let col = Col(core::marker::PhantomData);
    let (mut counter, mut flower) = (0, CAT_ENEMY);
    let (mut plain, mut drawn) = (Pose::new(), Pose::new());
    let mut seen = 0;
    for _ in 0..500 {
        let ev = scrub.update(&skm, &ctx, &mut counter, &mut flower, Some(&col)).unwrap();
        if scrub.act != Act::ThrowNut { continue; }
        let frame = scrub.anim.frame.trunc();
        assert_eq!(ev.nut.is_some(), frame == 6);
        assert!(plain.compute_joint_table(&skm, &scrub.anim.joints, &euler_zyx((0, scrub.shape_y, 0))));
        assert!(draw_pose(&scrub, &skm, &mut drawn));
        for i in 0..usize::from(skm.num_limbs) {
            let changed = plain.rot[i].m != drawn.rot[i].m || plain.pos[i] != drawn.pos[i];
            assert_eq!(changed, i == 4 && (1..=9).contains(&frame), "frame {frame}, limb {i}");
        }
        seen |= 1 << frame;
        if frame == 11 { break; }
    }
    assert_eq!(seen, 0xfff);
}

/// Link accepts the `accept`th offer of a running scrub and the scrub hears of it `late` updates afterwards, the text opening then.
/// `None`: it ran home before that offer. Otherwise whether the scrub left and closed the text.
fn talk_closes(accept: u32, late: u32) -> Option<bool> {
    let skm = Skm::new(&SKM.0).expect("scrub skm");
    let col = Col(core::marker::PhantomData);
    let mut scrub = Scrub::new(1, &entry(0x1a00), &skm, 0x1000, 0x109B, false, 1).expect("scrub");
    let mut counter: Counter = 0;
    let mut flower = CAT_ENEMY;
    let mut ctx = Context { player: [W::units(-585), W::units(400), W::units(467)], ..Context::default() };
    let (mut struck, mut offered, mut heard) = (false, 0, None);
    for tick in 0..3000u32 {
        if scrub.act == Act::Stand && !struck && tick > 100 { scrub.pending = Strike::Nut; struck = true; }
        ctx.talk_accepted = heard == Some(tick);
        ctx.message_event = heard.is_some_and(|at| tick > at + 60);
        let ev = scrub.update(&skm, &ctx, &mut counter, &mut flower, Some(&col)).expect("update");
        if ev.close_text { return Some(true); }
        if struck && scrub.act == Act::Run && heard.is_none() {
            ctx.player = [scrub.pos[0] + W::units(30), scrub.pos[1], scrub.pos[2]];
            if ev.offer.is_some() { offered += 1; if offered == accept { heard = Some(tick + 1 + late); } }
        }
        if struck && scrub.act == Act::Burrow && heard.is_none() { return None; }
    }
    Some(false)
}

#[test]
fn a_scrub_told_when_the_talk_is_accepted_always_closes_its_text() {
    let offers = (1..1000).take_while(|&n| talk_closes(n, 0).is_some()).count() as u32;
    assert!(offers > 10, "{offers} offers");
    for n in 1..=offers { assert_eq!(talk_closes(n, 0), Some(true), "offer {n} of {offers}"); }
    // Told only once Link's hands are free (5 updates), the last offers found it burrowed: the text stayed open for good.
    let lost: Vec<u32> = (1..=offers).filter(|&n| talk_closes(n, 5) == Some(false)).collect();
    eprintln!("{offers} offers, text never closed when told 5 updates late: {lost:?}");
    assert!(!lost.is_empty());
}
