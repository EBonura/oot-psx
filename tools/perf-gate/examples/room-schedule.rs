//! Inspect the room projection loop in a linked, uncompressed PS-X EXE.
//! Run with runtime.exe and the matching linker map. Every RTPT must follow its
//! six operand writes with two instructions between that leave the GTE alone.
use std::{env, fs};

fn main() {
    let args: Vec<_> = env::args().collect();
    let exe = fs::read(&args[1]).unwrap();
    let map = fs::read_to_string(&args[2]).unwrap();
    assert_eq!(&exe[..8], b"PS-X EXE");
    let load = u32::from_le_bytes(exe[24..28].try_into().unwrap()) as usize;
    let hex = |s: &str| usize::from_str_radix(s, 16).unwrap();
    let mut matches = map
        .lines()
        .filter(|s| s.trim_end().ends_with(" oot_psx::room::project_hot"));
    let row: Vec<_> = matches
        .next()
        .expect("no shared projection routine")
        .split_whitespace()
        .collect();
    assert!(matches.next().is_none());
    let addr = hex(row[0]);
    let start = 2048 + addr.checked_sub(load).unwrap();
    let code: Vec<_> = exe[start..start + hex(row[2])]
        .chunks_exact(4)
        .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
        .collect();
    let mut count = 0;
    for (pc, &word) in code.iter().enumerate() {
        if word != 0x4a080030 {
            continue;
        }
        assert_eq!(
            &code[pc - 8..pc - 2],
            &[0x48880000, 0x48890800, 0x488a1000, 0x488b1800, 0x488c2000, 0x488d2800]
        );
        assert!(code[pc - 2..pc].iter().all(|w| w >> 26 != 18));
        println!("RTPT at {:08x}", addr + 4 * pc);
        count += 1;
    }
    assert!(count > 0);
}
