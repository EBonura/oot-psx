use oot_gohma_check::{collision::Col, goma::{Context, Larva, Strike}, goma_eggs, nf::W, skeleton::Skm};
#[repr(C, align(4))]
struct Aligned<const N: usize>([u8; N]);
static SKM: Aligned<{ include_bytes!("../../../data/actors/goma_larva.skm").len() }> =
    Aligned(*include_bytes!("../../../data/actors/goma_larva.skm"));

#[test]
fn an_egg_hatches_chases_is_hurt_and_dies() {
    let skm = Skm::new(&SKM.0).expect("larva skm");
    assert_eq!(skm.num_limbs, 23);
    assert_eq!(skm.anims().len(), 8);
    let col = Col(core::marker::PhantomData);
    let mut larva = Larva::new(1, [W::units(0), W::units(-560), W::units(0)], 21845, 7);
    let mut ctx = Context { player: [W::units(300), W::units(-640), W::units(0)], ..Context::default() };
    let mut last = None;
    for tick in 0..2000 {
        if tick >= 700 && tick % 60 == 0 { ctx.strike = Strike::Sword(1); }
        let ev = larva.update(&skm, &ctx, Some(&col)).expect("update");
        ctx.strike = Strike::None;
        if last != Some(larva.act) {
            eprintln!("tick {tick}: {:?} egg {} health {} pos {:?} scale {}", larva.act, larva.egg, larva.health,
                larva.pos.map(|v| v.trunc()), larva.scale.0);
            last = Some(larva.act);
        }
        if ev.debris { eprintln!("tick {tick}: debris"); }
        if ev.kill { eprintln!("tick {tick}: killed, child_dead {}", ev.child_dead); return; }
    }
    panic!("the larva never died");
}

/// A ceiling egg of the Deku Tree (En_Goma params 8, room 7 at y -320; the stub floor is at -640): it waits while Link is away, drops ten
/// ticks after he stands within 100 on x and z (EnGoma_Egg), hatches as it lands (EnGoma_EggFallToGround, params > 5) and plays the small
/// larva's sounds.
#[test]
fn a_ceiling_egg_waits_drops_and_hatches_on_landing() {
    let skm = Skm::new(&SKM.0).expect("larva skm");
    let col = Col(core::marker::PhantomData);
    assert!(goma_eggs::Larva::placed(2, [W::units(0); 3], 0, 1).is_none() && goma_eggs::Larva::placed(10, [W::units(0); 3], 0, 1).is_none());
    let mut egg = goma_eggs::Larva::placed(8, [W::units(0), W::units(-320), W::units(0)], 0, 3).expect("ceiling egg");
    assert_eq!((egg.act, egg.egg, egg.egg_y.0 < 0), (goma_eggs::Act::Egg, true, true));
    let mut ctx = goma_eggs::Context { player: [W::units(400), W::units(-640), W::units(0)], ..goma_eggs::Context::default() };
    for _ in 0..100 { egg.update(&skm, &ctx, Some(&col)).expect("update"); }
    assert_eq!((egg.act, egg.pos[1].trunc()), (goma_eggs::Act::Egg, -320), "Link 400 away: the egg stays up");
    ctx.player[0] = W::units(60);
    let mut dropped = None;
    let mut hatched = None;
    let mut sounds = Vec::new();
    for tick in 0..400 {
        let ev = egg.update(&skm, &ctx, Some(&col)).expect("update");
        sounds.extend_from_slice(&ev.sounds[..usize::from(ev.sound_count)]);
        if dropped.is_none() && egg.act == goma_eggs::Act::EggFall { dropped = Some(tick); }
        if hatched.is_none() && !egg.egg { hatched = Some((tick, egg.pos[1].trunc())); }
        if ev.kill { panic!("the larva died untouched"); }
    }
    assert_eq!(dropped, Some(9), "the tenth tick within reach drops it");
    let (tick, y) = hatched.expect("hatched");
    assert!(tick > 9 && y == -640, "hatched on the floor ({tick}, {y})");
    assert!(sounds.contains(&0x3961) && sounds.contains(&0x3962), "NA_SE_EN_GOMA_EGG1 then EGG2: {sounds:x?}");
    assert!(!sounds.iter().any(|s| (0x3814..=0x381A).contains(s)), "no Boss_Goma child sounds: {sounds:x?}");
}

#[test]
fn larvae_take_the_same_melee_damage_as_the_boss() {
    use oot_gohma_check::sword::*;
    let skm = Skm::new(&SKM.0).unwrap();
    let col = Col(core::marker::PhantomData);
    for (flags, health) in [(DMG_SLASH_KOKIRI, 1), (DMG_JUMP_KOKIRI, 0), (DMG_DEKU_STICK, 0), (DMG_JUMP_MASTER, -2)] {
        let mut larva = Larva::new(1, [W::units(0), W::units(-560), W::units(0)], 21845, 7);
        let mut ctx = Context { player: [W::units(300), W::units(-640), W::units(0)], ..Context::default() };
        for _ in 0..720 { larva.update(&skm, &ctx, Some(&col)).unwrap(); }
        assert!(!larva.egg);
        ctx.strike = Strike::Sword(sword_damage(flags));
        assert!(larva.update(&skm, &ctx, Some(&col)).unwrap().burst);
        assert_eq!(larva.health, health);
        use oot_gohma_check::goma::Act;
        ctx.strike = Strike::None;
        for _ in 0..if health <= 0 { 5 } else { 10 } {
            assert_eq!(larva.act, Act::Hurt);
            larva.update(&skm, &ctx, Some(&col)).unwrap();
        }
        assert_eq!(larva.act, if health <= 0 { Act::Die } else { Act::Flee });
    }
}

#[test]
fn blocking_a_larva_shoves_it_along_links_facing_without_dealing_damage() {
    let skm = Skm::new(&SKM.0).unwrap();
    let col = Col(core::marker::PhantomData);
    for (yaw, axis, sign) in [(0, 2, 1), (0x4000, 0, 1), (-0x4000, 0, -1)] {
        let start = || Larva::new(1, [W::units(0), W::units(-560), W::units(0)], 21845, 7);
        let mut larva = start();
        let mut control = start();
        let mut ctx = Context { player: [W::units(300), W::units(-640), W::units(0)], player_yaw: yaw, ..Context::default() };
        for _ in 0..720 {
            for l in [&mut larva, &mut control] { l.update(&skm, &ctx, Some(&col)).unwrap(); }
        }
        ctx.at_hit = true;
        control.update(&skm, &ctx, Some(&col)).unwrap();
        ctx.strike = Strike::Shield;
        larva.update(&skm, &ctx, Some(&col)).unwrap();
        assert_eq!(larva.pos, control.pos);
        ctx.at_hit = false;
        ctx.strike = Strike::None;
        for tick in 1..=5 {
            assert!(!larva.ac_active && !larva.at_active);
            larva.update(&skm, &ctx, Some(&col)).unwrap();
            control.update(&skm, &ctx, Some(&col)).unwrap();
            if tick == 1 {
                assert!(((larva.pos[axis] - control.pos[axis]).0 * sign - W::units(20).0).abs() <= 1);
                assert_eq!(larva.pos[2-axis], control.pos[2-axis]);
            }
        }
        assert!(larva.ac_active && larva.at_active);
        assert_eq!(larva.health, 2);
    }
}
