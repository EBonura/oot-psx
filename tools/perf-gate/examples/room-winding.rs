//! Verify the linked GTE schedule in sk_back_or_invalid, including all
//! register choices made by LLVM and the original words reused for GPU DMA.
use std::{env, fs};
fn main() {
    let bytes = fs::read(env::args().nth(1).expect("runtime.exe")).unwrap();
    let code: Vec<_> = bytes[2048..]
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let mut count = 0;
    for (pc, q) in code.windows(16).enumerate() {
        if q[..3] != [0x48886000, 0x48896800, 0x488a7000]
            || q[5] != 0x4a000006
            || q[14] != 0x480bc000
        {
            continue;
        }
        let mut seed = 0x1234abcdu32;
        let mut cases = [0u32; 8];
        for i in 0..1048576 {
            let mut regs = [0xfeedu32; 32];
            regs[0] = 0;
            for j in 0..3 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let lane = |u: u32| ((u % 2045) as i32 - 1022) as u16 as u32;
                regs[8 + j] = if i & (1 << j) != 0 {
                    0x80008000
                } else {
                    lane(seed) | (lane(seed >> 16) << 16)
                };
            }
            cases[i & 7] += 1;
            let xyz = [regs[8], regs[9], regs[10]];
            let mut bad = 0;
            for (k, &w) in q.iter().enumerate().skip(3) {
                if k == 5 || k == 14 {
                    continue;
                }
                let rs = regs[((w >> 21) & 31) as usize];
                let rt = ((w >> 16) & 31) as usize;
                let rd = ((w >> 11) & 31) as usize;
                let imm = w & 65535;
                let (d, v) = match (w >> 26, w & 63) {
                    (15, _) => (rt, imm << 16),
                    (13, _) => (rt, rs | imm),
                    (0, 0x21) => (rd, rs.wrapping_add(regs[rt])),
                    (0, 0x25) => (rd, rs | regs[rt]),
                    (0, 0x24) => (rd, rs & regs[rt]),
                    (0, 0x2b) if k == 15 => {
                        bad = rd;
                        (rd, u32::from(rs < regs[rt]))
                    }
                    _ => panic!("unrecognized slot {k} {w:x}"),
                };
                assert!(d != 0 && !(8..=11).contains(&d));
                regs[d] = v;
            }
            assert_ne!(bad, 0);
            assert_eq!(regs[bad], u32::from((i & 7) != 0));
            assert_eq!(xyz, regs[8..11]);
        }
        println!("NCLIP {:08x}, 2 input delays, 8 result delays, 1 MFC2 delay, valid and invalid counts {:?}",0x80010000+4*pc,cases);
        count += 1;
    }
    assert!(count > 0, "missing sk_back_or_invalid kernel");
}
