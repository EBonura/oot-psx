//! Gohma's limbs on screen. The skeleton is posed as `SkelAnime_DrawLimbOpa` poses it (checked against a float copy of the
//! decomp's matrix stack for every frame of every clip), and the cells of the limb matrices the renderer loads stay what the
//! scale says at every view fold: with the scale passed in millionths the folded cells overflowed and wrapped, which drew her
//! limbs apart from the body in close-ups.
use oot_gohma_check::gohma_bank::{Bank, LIMBS};
use oot_gohma_check::skeleton::euler_zyx;
use oot_gohma_check::skel_ratio::{lowest, FOLD_MAX, VSHIFT};
use psx_gte::math::{Mat3I16, Vec3I16};

#[repr(C, align(4))]
struct Aligned<const N: usize>([u8; N]);
static BANK: Aligned<{ include_bytes!("../../../data/actors/gohma.gmb").len() }> =
    Aligned(*include_bytes!("../../../data/actors/gohma.gmb"));
/// The bank part of the chunk: Gohma's name card follows it (the bank's length is its header's word at 20), as gohma_world reads it.
fn bank_bytes() -> &'static [u8] {
    let declared = u32::from_le_bytes([BANK.0[20], BANK.0[21], BANK.0[22], BANK.0[23]]) as usize;
    &BANK.0[..declared.min(BANK.0.len())]
}

fn bank() -> &'static Bank<'static> {
    static mut SLOT: core::mem::MaybeUninit<Bank<'static>> = core::mem::MaybeUninit::uninit();
    // SAFETY: tests only read the bank after `new_at` wrote every field.
    unsafe {
        let slot = &mut *core::ptr::addr_of_mut!(SLOT);
        assert!(Bank::new_at(slot.as_mut_ptr(), bank_bytes()));
        slot.assume_init_ref()
    }
}

type M = [[f64; 4]; 4];
fn mul(a: &M, b: &M) -> M {
    let mut o = [[0.0; 4]; 4];
    for i in 0..4 { for j in 0..4 { for k in 0..4 { o[i][j] += a[i][k] * b[k][j]; } } }
    o
}
fn ident() -> M { core::array::from_fn(|i| core::array::from_fn(|j| if i == j { 1.0 } else { 0.0 })) }
fn sin_cos(a: i16) -> (f64, f64) { (a as f64 * std::f64::consts::PI / 32768.0).sin_cos() }

/// `Matrix_TranslateRotateZYX` (sys_matrix.c) applied to `m`.
fn translate_rotate_zyx(m: &M, t: [f64; 3], (x, y, z): (i16, i16, i16)) -> M {
    let mut tr = ident();
    (tr[0][3], tr[1][3], tr[2][3]) = (t[0], t[1], t[2]);
    let (s, c) = sin_cos(z);
    let mut rz = ident();
    (rz[0][0], rz[0][1], rz[1][0], rz[1][1]) = (c, -s, s, c);
    let (s, c) = sin_cos(y);
    let mut ry = ident();
    (ry[0][0], ry[0][2], ry[2][0], ry[2][2]) = (c, s, -s, c);
    let (s, c) = sin_cos(x);
    let mut rx = ident();
    (rx[1][1], rx[1][2], rx[2][1], rx[2][2]) = (c, -s, s, c);
    mul(m, &mul(&tr, &mul(&rz, &mul(&ry, &rx))))
}

fn angles(j: &[i16; 258], l: usize) -> (i16, i16, i16) { (j[3 + l * 3], j[4 + l * 3], j[5 + l * 3]) }

/// `SkelAnime_DrawOpa` / `SkelAnime_DrawLimbOpa` after `BossGoma_Draw`'s `Matrix_Translate(0, -4000, 0)`, in floats.
fn decomp_pose(bank: &Bank, j: &[i16; 258]) -> Vec<M> {
    fn limb(bank: &Bank, j: &[i16; 258], l: usize, parent: &M, out: &mut Vec<M>) {
        let row = bank.limb(l);
        let pos = if l == 0 { [j[0], j[1], j[2]] } else { row.joint };
        out[l] = translate_rotate_zyx(parent, pos.map(f64::from), angles(j, l));
        let m = out[l];
        if (row.child as usize) < LIMBS { limb(bank, j, row.child as usize, &m, out); }
        if (row.sibling as usize) < LIMBS { limb(bank, j, row.sibling as usize, parent, out); }
    }
    let mut out = vec![ident(); LIMBS];
    let mut base = ident();
    base[1][3] = -4000.0;
    limb(bank, j, 0, &base, &mut out);
    out
}

/// `gohma_world::compute_pose` (the actor turned by nothing): every limb's rotation and position in model units.
fn port_pose(bank: &Bank, j: &[i16; 258]) -> (Vec<Mat3I16>, Vec<[i32; 3]>) {
    let mut rot = vec![euler_zyx(angles(j, 0)); LIMBS];
    let mut pos = vec![[j[0] as i32, j[1].wrapping_sub(4000) as i32, j[2] as i32]; LIMBS];
    let mut parent = [0xFFu8; LIMBS];
    for l in 0..LIMBS {
        let mut c = bank.limb(l).child;
        while (c as usize) < LIMBS { parent[c as usize] = l as u8; c = bank.limb(c as usize).sibling; }
    }
    for l in 1..LIMBS {
        let p = parent[l] as usize;
        let row = bank.limb(l);
        rot[l] = rot[p].mul(&euler_zyx(angles(j, l)));
        let off = rot[p].transform(Vec3I16::new(row.joint[0], row.joint[1], row.joint[2]));
        pos[l] = [pos[p][0] + off[0], pos[p][1] + off[1], pos[p][2] + off[2]];
    }
    (rot, pos)
}

#[test]
fn every_limb_sits_where_skelanime_draw_limb_puts_it() {
    let bank = bank();
    // Each mesh limb's vertices, posed both ways; a 30 unit box around the limb origin stands in for its mesh.
    let probe = [[0, 0, 0], [3000, 0, 0], [0, 3000, 0], [0, 0, 3000]];
    let mut worst = 0.0f64;
    for clip in 0..bank.anims {
        for frame in 0..bank.frames(clip).unwrap() as usize {
            let j = bank.joints(clip, frame).unwrap();
            let reference = decomp_pose(bank, &j);
            let (rot, pos) = port_pose(bank, &j);
            for l in 0..LIMBS {
                for p in probe {
                    let o = rot[l].transform(Vec3I16::new(p[0], p[1], p[2]));
                    let r = &reference[l];
                    for k in 0..3 {
                        let want = r[k][0] * p[0] as f64 + r[k][1] * p[1] as f64 + r[k][2] * p[2] as f64 + r[k][3];
                        worst = worst.max((want - (pos[l][k] + o[k]) as f64).abs());
                    }
                }
            }
        }
    }
    // Model units at the actor scale 0.01: 40 is 0.4 of a world unit, under one pixel at the closest fold.
    assert!(worst < 40.0, "a limb drifts {worst:.1} model units from the decomp's matrix stack");
}

/// `room::limb_xf_ratio`'s cell: `(cell << SKEL_VSHIFT) * numerator / (scale * denominator)` in `i32`, `None` where the product
/// leaves the `i32` the guest computes it in.
fn cell(c: i16, numerator: i32, denominator: i32) -> Option<i32> {
    (i32::from(c) << VSHIFT).checked_mul(numerator).map(|v| v / (100 * denominator))
}

/// `room::skel_fold_shift`'s clamp on the fold for a ratio.
fn fold_allowed(shift: u32, (numerator, denominator): (i32, i32)) -> bool {
    shift == 0 || numerator << shift <= 2 * 100 * denominator
}

#[test]
fn folded_limb_cells_keep_the_scale() {
    let bank = bank();
    // Gohma's draw passes its scale in millionths: 10000 alive, 750 less a tick while the dead body shrinks (BossGoma_Defeated).
    let scales: Vec<i32> = (0..12).map(|k| 10000 - 750 * k).collect();
    let j = bank.joints(0, 0).unwrap();
    let (rot, _) = port_pose(bank, &j);
    let camera = euler_zyx((0x0C00, 0x2400, 0));
    for scale in scales {
        let old = (scale, 10_000);
        let new = lowest(scale, 10_000);
        for shift in 2..=FOLD_MAX {
            for m in &rot {
                let r = camera.mul(m);
                for c in r.m.iter().flatten().copied() {
                    let exact = (i64::from(c) << VSHIFT) * (i64::from(scale) << shift) / (100 * 10_000);
                    if fold_allowed(shift, new) {
                        assert_eq!(cell(c, new.0 << shift, new.1).map(i64::from), Some(exact), "scale {scale} shift {shift}");
                    }
                    // The old ratio took every fold the old clamp let it; 10000 << 4 times a cell above 3355 wrapped.
                    if scale == 10_000 && shift >= 4 && c.unsigned_abs() > 3355 {
                        assert_eq!(cell(c, old.0 << shift, old.1), None);
                    }
                }
            }
        }
    }
    assert_eq!(lowest(10_000, 10_000), (1, 1));
    assert_eq!(lowest(9250, 10_000), (37, 40));
    assert_eq!(lowest(20_000, 10_000), (2, 1));
    // A term the gcd leaves above 511 is halved: the scale moves by under 0.4%.
    let (n, d) = lowest(7_313, 10_000);
    assert!(((n * 10_000) as f64 / d as f64 / 7_313.0 - 1.0).abs() < 0.004, "{n}/{d}");
}

#[test]
fn every_ratio_stays_inside_the_cell_product() {
    // Gohma's (millionths, the dying shrink), her larvae's (Q12), the Deku Babas' and Skulltulas' millionths (a Grow step, a
    // smooth-step value), the wall Skulltula's double size, and terms the reduction cannot shrink much.
    for (n, d) in [(10_000, 10_000), (1_750, 10_000), (4096, 4096), (3277, 4096), (9_750, 10_000), (7_313, 10_000), (20_000, 10_000),
        (9_999, 10_000), (99_991, 65_537)] {
        let (n, d) = lowest(n, d);
        for shift in 0..=FOLD_MAX {
            if fold_allowed(shift, (n, d)) {
                assert!(cell(i16::MIN, n << shift, d).is_some() && cell(i16::MAX, n << shift, d).is_some(), "{n}/{d} << {shift}");
            }
        }
    }
}
