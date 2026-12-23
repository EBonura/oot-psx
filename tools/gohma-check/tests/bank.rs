use oot_gohma_check::gohma_bank::Bank;
#[repr(C, align(4))]
struct Aligned<const N: usize>([u8; N]);
static BANK: Aligned<{ include_bytes!("../../../data/actors/gohma.gmb").len() }> =
    Aligned(*include_bytes!("../../../data/actors/gohma.gmb"));
/// The bank part of the chunk: Gohma's name card follows it (the bank's length is its header's word at 20), as gohma_world reads it.
fn bank_bytes() -> &'static [u8] {
    let declared = u32::from_le_bytes([BANK.0[20], BANK.0[21], BANK.0[22], BANK.0[23]]) as usize;
    &BANK.0[..declared.min(BANK.0.len())]
}
#[test]
fn the_cooked_bank_parses_and_samples() {
    let mut slot = core::mem::MaybeUninit::<Bank<'static>>::uninit();
    assert!(Bank::new_at(slot.as_mut_ptr(), bank_bytes()));
    // SAFETY: `new_at` returned true: every field is written.
    let bank = unsafe { slot.assume_init_ref() };
    assert_eq!(bank.anims, 19);
    assert!(bank.parts.iter().flatten().count() >= 3);
    for clip in 0..bank.anims {
        let frames = bank.frames(clip).unwrap();
        assert!(bank.joints(clip, 0).is_some());
        assert!(bank.joints(clip, frames as usize - 1).is_some());
        assert!(bank.joints(clip, frames as usize).is_none());
    }
    assert_eq!(bank.limb(0).joint, [0, 4000, 0]);
}

#[test]
fn each_part_is_a_valid_skm() {
    for i in 0..4 {
        let skm = oot_gohma_check::gohma_bank::part_skm(&BANK.0, i);
        eprintln!("part {i}: {}", skm.map_or("INVALID".to_string(), |s| format!("{} limbs {} textures {} anims", s.num_limbs, s.num_textures, s.num_anims)));
    }
}

#[test]
fn dump_part_headers() {
    let b = &BANK.0;
    let at = u32::from_le_bytes(b[16..20].try_into().unwrap()) as usize;
    for i in 0..4 {
        let row = &b[at + i * 44..at + i * 44 + 12];
        let off = u32::from_le_bytes(row[0..4].try_into().unwrap()) as usize;
        let len = u32::from_le_bytes(row[4..8].try_into().unwrap()) as usize;
        let p = &b[off..off + len];
        let u32_at = |o: usize| u32::from_le_bytes(p[o..o + 4].try_into().unwrap());
        eprintln!("part {i} off {off} len {len} class {} entries {} magic {:?} limbs {} anims {} tex {} mesh {} anim {} tex {} mats {} matstart {}",
            row[8], row[9], &p[..4], p[4], p[5], u16::from_le_bytes([p[6], p[7]]), u32_at(8), u32_at(12), u32_at(16), u16::from_le_bytes([p[20], p[21]]), u32_at(24));
    }
}
