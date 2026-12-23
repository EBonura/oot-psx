//! Gohma's limbs are posed with the GTE's shifted MVMVA on the console and with `rot_math` on the host. Every frame of every clip,
//! under several headings, gives the same rotations and positions on the SDK's GTE model as in the scalar maths.
use oot_gohma_check::{gohma_bank::{Bank, LIMBS}, skeleton};
use psx_gte::{host, math::{Mat3I16, Vec3I16}};

fn load(m: &Mat3I16) {
    let m = &m.m;
    let pack = |a: i16, b: i16| a as u16 as u32 | (b as u16 as u32) << 16;
    host::write_control(0, pack(m[0][0], m[0][1]));
    host::write_control(1, pack(m[0][2], m[1][0]));
    host::write_control(2, pack(m[1][1], m[1][2]));
    host::write_control(3, pack(m[2][0], m[2][1]));
    host::write_control(4, i32::from(m[2][2]) as u32);
}

/// `Turn::turn`: V0, the command, three reads from `from` (25: MAC, 9: IR).
fn turn(from: u8, v: [i16; 3]) -> [i32; 3] {
    host::write_data(0, v[0] as u16 as u32 | (v[1] as u16 as u32) << 16);
    host::write_data(1, i32::from(v[2]) as u32);
    host::execute(0x4A48_6012);
    core::array::from_fn(|k| host::read_data(from + k as u8) as i32)
}

#[test]
fn every_frame_of_every_clip_is_the_scalar_pose() {
    let raw = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/actors/gohma.gmb")).unwrap();
    let words: Vec<u32> = raw.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
    // Gohma's name card follows the bank, whose length is its header's word at 20.
    let bytes = unsafe { core::slice::from_raw_parts(Vec::leak(words).as_ptr().cast::<u8>(), u32::from_le_bytes(raw[20..24].try_into().unwrap()) as usize) };
    let mut store = Box::new(core::mem::MaybeUninit::<Bank<'static>>::uninit());
    assert!(Bank::new_at(store.as_mut_ptr(), bytes));
    let bank = unsafe { store.assume_init_ref() };
    let mut parent = [usize::MAX; LIMBS];
    for l in 0..LIMBS {
        let mut c = usize::from(bank.limb(l).child);
        while c < LIMBS {
            parent[c] = l;
            c = usize::from(bank.limb(c).sibling);
        }
    }
    let (mut poses, mut limbs) = (0, 0);
    for clip in 0..bank.anims {
        for frame in 0..bank.frames(clip).unwrap() as usize {
            let j = bank.joints(clip, frame).unwrap();
            let angles = |l: usize| (j[3 + l * 3], j[4 + l * 3], j[5 + l * 3]);
            for (pitch, yaw) in [(0i16, 0i16), (-0x8000, 0x1234), (0x2A3B, -0x5678)] {
                let actor = skeleton::euler_zyx((0, yaw, 0)).mul(&skeleton::euler_zyx((pitch, 0, 0)));
                let (mut rot, mut pos) = ([Mat3I16::IDENTITY; LIMBS], [[0i32; 3]; LIMBS]);
                rot[0] = actor.mul(&skeleton::euler_zyx(angles(0)));
                pos[0] = actor.transform(Vec3I16::new(j[0], j[1].wrapping_sub(4000), j[2]));
                for l in 1..LIMBS {
                    let p = parent[l];
                    if p == usize::MAX { continue; }
                    assert!(p < l, "limb {l} is posed before its parent {p}");
                    let joint = bank.limb(l).joint;
                    let local = skeleton::euler_zyx(angles(l));
                    let scalar = rot[p].mul(&local);
                    let offset = rot[p].transform(Vec3I16::new(joint[0], joint[1], joint[2]));
                    load(&rot[p]);
                    assert_eq!(turn(25, joint), offset, "clip {clip} frame {frame} limb {l}: joint");
                    let columns: [[i32; 3]; 3] = core::array::from_fn(|c| turn(9, [local.m[0][c], local.m[1][c], local.m[2][c]]));
                    for r in 0..3 {
                        for c in 0..3 {
                            assert_eq!(columns[c][r], i32::from(scalar.m[r][c]), "clip {clip} frame {frame} limb {l}: cell {r},{c}");
                        }
                    }
                    rot[l] = scalar;
                    pos[l] = core::array::from_fn(|k| pos[p][k] + offset[k]);
                    limbs += 1;
                }
                poses += 1;
            }
        }
    }
    println!("{} clips, {poses} poses, {limbs} limbs", bank.anims);
    assert!(limbs > 50_000);
}
