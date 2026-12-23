//! SkelAnime in the Gohma image, frame by frame: Gohma's bank (258 joint values) and the larva's skeleton (72), every clip, looping
//! and once, forward, reverse and fractional speeds, morphs from another clip, end frames and the start or end range refusals. Each
//! clip's run is folded into one digest of every joint value, frame, `advance` result and `on_frame` answer; the digests were taken
//! from the per-skeleton copies before the two shared one core, so a change to any sampled value, morph step or end callback fails.
use oot_gohma_check::{gohma, gohma_bank::Bank, goma, goma_eggs, nf::S, skeleton::Skm};
#[repr(C, align(4))]
struct Aligned<const N: usize>([u8; N]);
static BANK: Aligned<{ include_bytes!("../../../data/actors/gohma.gmb").len() }> =
    Aligned(*include_bytes!("../../../data/actors/gohma.gmb"));
static SKM: Aligned<{ include_bytes!("../../../data/actors/goma_larva.skm").len() }> =
    Aligned(*include_bytes!("../../../data/actors/goma_larva.skm"));

struct Fnv(u64);
impl Fnv {
    fn eat(&mut self, v: i64) {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
}

/// The same run for any of the copies: `$anim` an `Anim::empty()`, `$c` its clips.
macro_rules! digest {
    ($anim:path, $clips:path, $c:expr, $clip:expr, $count:expr) => {{
        let c = $c;
        let clip: u8 = $clip;
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        let length = <_ as $clips>::frames(c, clip).unwrap();
        let other = ((u32::from(clip) + 1) % u32::from($count)) as u8;
        let other_len = <_ as $clips>::frames(c, other).unwrap();
        let speeds = [S::ONE, S(2048), S(6144), S(-4096), S(-2048), S(0)];
        for &speed in &speeds {
            for looping in [true, false] {
                for morph in [0, -1, -4, -8] {
                    for (start, end) in [(0, length - 1), (length / 2, length - 1), (length - 1, 0), (0, length / 2)] {
                        let mut a = <$anim>::empty();
                        // A pose from another clip for the morph to start from.
                        h.eat(a.change(c, other, S::ONE, S::ZERO, S::int(other_len - 1), true, 0).is_some() as i64);
                        for _ in 0..3 { h.eat(a.advance(c).map_or(-1, |b| b as i64)); }
                        let ok = a.change(c, clip, speed, S::int(start), S::int(end), looping, morph);
                        h.eat(ok.is_some() as i64);
                        for v in a.joints { h.eat(i64::from(v)); }
                        for _ in 0..(2 * length + 5) {
                            h.eat(a.advance(c).map_or(-1, |b| b as i64));
                            h.eat(i64::from(a.frame.0));
                            for v in a.joints { h.eat(i64::from(v)); }
                            for f in 0..length { if a.on_frame(f) { h.eat(i64::from(f) + 1000); } }
                        }
                    }
                }
            }
        }
        // The range refusals leave the animation untouched.
        let mut a = <$anim>::empty();
        h.eat(a.change(c, clip, S::ONE, S::int(length), S::ZERO, false, 0).is_some() as i64);
        h.eat(a.change(c, clip, S::ONE, S::ZERO, S::int(length), false, 0).is_some() as i64);
        h.eat(a.change(c, clip, S::ONE, S(-1), S::ZERO, false, 0).is_some() as i64);
        h.eat(i64::from(a.frame.0) + i64::from(a.clip));
        h.0
    }};
}

const GOHMA: [u64; 19] = [
    0x53bb6ade1ef84cd5, 0x912b5b2226f8281d, 0xbc95cfe05489cc07, 0x029d001577dd7082, 0x211808dd78ea35b7, 0x5cc838258b9ef411,
    0xc398a2d05fbd9729, 0x1e1379e645a1ef08, 0x09d17f6625d36bba, 0x072392cb3d70e49a, 0x77fca2f09df10e3b, 0xc67fc84e3c4a2d9f,
    0x14471b04616481f4, 0x47897af400e8d442, 0x5c8f299f3d4a8c08, 0xf1633083389f2c07, 0x501126003b1ec2d8, 0x5477d949de64838e,
    0x457866984d800665,
];
const LARVA: [u64; 8] = [
    0xc52fa6739b8906dd, 0xdcb6588dc86fe3c6, 0x2ad68cdab9e510de, 0xde62b52af992c1b5, 0xf0dcd9d19955dbea, 0x5f69aea863b16ffb,
    0x197847c5f219a385, 0xaf074c45a39c7da6,
];

#[test]
fn gohma_and_larva_animation_is_unchanged_frame_by_frame() {
    let declared = u32::from_le_bytes([BANK.0[20], BANK.0[21], BANK.0[22], BANK.0[23]]) as usize;
    let mut slot = core::mem::MaybeUninit::<Bank<'static>>::uninit();
    assert!(Bank::new_at(slot.as_mut_ptr(), &BANK.0[..declared.min(BANK.0.len())]));
    // SAFETY: `new_at` returned true: every field is written.
    let bank = unsafe { slot.assume_init_ref() };
    let skm = Skm::new(&SKM.0).expect("larva skm");
    let gohma_got: Vec<u64> = (0..19).map(|clip| digest!(gohma::Anim, gohma::Clips, bank, clip, 19u8)).collect();
    let larva_got: Vec<u64> = (0..8).map(|clip| digest!(goma::Anim, goma::Clips, &skm, clip, 8u8)).collect();
    let eggs_got: Vec<u64> = (0..8).map(|clip| digest!(goma_eggs::Anim, goma_eggs::Clips, &skm, clip, 8u8)).collect();
    eprintln!("GOHMA {gohma_got:#x?}\nLARVA {larva_got:#x?}");
    assert_eq!(larva_got, eggs_got, "the eggs' copy and the lair's copy agree");
    assert_eq!(gohma_got, GOHMA);
    assert_eq!(larva_got, LARVA);
}
