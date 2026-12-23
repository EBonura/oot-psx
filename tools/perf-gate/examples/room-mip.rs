// Interpret linked scalar arithmetic between the SXY writes and MAC0 read.
use std::{env, fs};
fn main() {
    let exe = fs::read(env::args().nth(1).unwrap()).unwrap();
    let code: Vec<u32> = exe[2048..]
        .chunks_exact(4)
        .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
        .collect();
    let mut found = 0;
    for (pc, q) in code.windows(16).enumerate() {
        if q[0..3] != [0x48886000, 0x48896800, 0x488a7000] || q[5] != 0x4a000006 || q[3] >> 26 != 12
        {
            continue;
        }
        assert_eq!(q[14..], [0x480ac000, 0]);
        let rs = |i: usize| ((q[i] >> 21) & 31) as usize;
        let rd = |i: usize| ((q[i] >> 11) & 31) as usize;
        let mut seed = 47u32;
        for j in 0..1048576u32 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let a = j & 65535;
            let b = seed >> 16;
            let c = seed & 65535;
            let mut r = [0xfeedu32; 32];
            r[0] = 0;
            r[rs(3)] = a;
            r[rs(6)] = b;
            r[rs(7)] = c;
            for &w in &q[3..14] {
                let s = r[((w >> 21) & 31) as usize];
                let t = ((w >> 16) & 31) as usize;
                let d = ((w >> 11) & 31) as usize;
                match w >> 26 {
                    12 => r[t] = s & (w & 65535),
                    0 => {
                        r[d] = match w & 63 {
                            2 => r[t] >> ((w >> 6) & 31),
                            35 => s.wrapping_sub(r[t]),
                            _ => panic!(),
                        }
                    }
                    18 => {}
                    _ => panic!(),
                }
            }
            let delta = |x: u32, y: u32| (x & 255).wrapping_sub(y & 255);
            assert_eq!(
                [r[rd(10)], r[rd(11)], r[rd(12)], r[rd(13)]],
                [
                    delta(b, a),
                    delta(c, a),
                    delta(b >> 8, a >> 8),
                    delta(c >> 8, a >> 8)
                ]
            );
        }
        println!(
            "verified {} UV triples at {:08x}",
            1048576,
            0x80010000usize + pc * 4
        );
        found += 1;
    }
    assert!(found > 0);
}
