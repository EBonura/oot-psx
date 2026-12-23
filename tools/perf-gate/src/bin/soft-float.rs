//! Soft-float and 64-bit-helper audit of a linked game ELF.
//!
//! The PS1 has no FPU: every f32 operation becomes a call into compiler-builtins (__addsf3,
//! __mulsf3, __floatsisf, ...), about 10% of the Kokiri spawn frame today. This counts the direct
//! calls to those builtins (J/JAL words in every executable section, overlays included) and fails
//! when the count rises above the committed ratchet, so no new soft float lands while the existing
//! faithful f32 ports are replaced with fixed point. The 64-bit integer helpers (`__divdi3`,
//! `__udivdi3`, `u64_div_rem`, ...) are counted the same way against their own ratchet line.
//! Lower the baseline as sites disappear.
//!
//! The ratchet file holds `soft-float <n>` and `int64 <n>` lines (a bare number is the soft-float line).
//!
//!   soft-float <game.elf> <ratchet.txt>            fail when either count exceeds its ratchet
//!   soft-float <game.elf> <ratchet.txt> --update   rewrite the ratchet
//!   soft-float <game.elf> --list                   per-function call counts, both kinds

use std::collections::HashMap;
use std::process::exit;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Kind {
    SoftFloat,
    Int64,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::SoftFloat => "soft-float",
            Kind::Int64 => "int64",
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: soft-float <game.elf> <ratchet.txt|--list> [--update]");
        exit(2);
    }
    let elf = std::fs::read(&args[1]).unwrap_or_else(|e| die(&format!("{}: {e}", args[1])));
    let sites = audit(&elf);
    let total = |kind: Kind| -> u32 { sites.iter().filter(|((k, _), _)| *k == kind).map(|(_, n)| *n).sum() };
    let functions = |kind: Kind| sites.keys().filter(|(k, _)| *k == kind).count();
    if args[2] == "--list" {
        let mut rows: Vec<_> = sites.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for ((kind, name), count) in rows {
            println!("{count:5} {} {name}", kind.label());
        }
    }
    for kind in [Kind::SoftFloat, Kind::Int64] {
        println!("{} {} call sites in {} functions", total(kind), kind.label(), functions(kind));
    }
    if args[2] == "--list" {
        return;
    }
    if args.iter().any(|a| a == "--update") {
        let text = format!("soft-float {}\nint64 {}\n", total(Kind::SoftFloat), total(Kind::Int64));
        std::fs::write(&args[2], text).unwrap_or_else(|e| die(&format!("{}: {e}", args[2])));
        println!("ratchet written to {}", args[2]);
        return;
    }
    let text = std::fs::read_to_string(&args[2]).unwrap_or_else(|e| die(&format!("{}: {e}", args[2])));
    let ratchet = |kind: Kind| -> u32 {
        text.lines()
            .find_map(|l| {
                let l = l.trim();
                match l.strip_prefix(kind.label()) {
                    Some(rest) => rest.trim().parse().ok(),
                    // A bare number is the soft-float line (the original file format).
                    None if kind == Kind::SoftFloat => l.parse().ok(),
                    None => None,
                }
            })
            .unwrap_or_else(|| if kind == Kind::Int64 { u32::MAX } else { die("ratchet file holds no soft-float number") })
    };
    let mut failed = false;
    for kind in [Kind::SoftFloat, Kind::Int64] {
        let (now, limit) = (total(kind), ratchet(kind));
        if now > limit {
            eprintln!("FAIL: {now} {} call sites, ratchet is {limit}; new code needs fixed point and 32-bit forms", kind.label());
            failed = true;
        }
    }
    if failed {
        exit(1);
    }
    println!("PASS");
}

fn die(message: &str) -> ! {
    eprintln!("soft-float: {message}");
    exit(2);
}

fn u16le(b: &[u8], o: usize) -> usize {
    u16::from_le_bytes([b[o], b[o + 1]]) as usize
}
fn u32le(b: &[u8], o: usize) -> usize {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize
}

struct Section {
    kind: usize,
    flags: usize,
    addr: usize,
    offset: usize,
    size: usize,
    link: usize,
}

/// Compiler-builtins that implement f32/f64 arithmetic, conversions and comparisons in software.
fn is_soft_float(name: &str) -> bool {
    let Some(n) = name.strip_prefix("__") else { return false };
    for width in ["sf", "df"] {
        for op in ["add", "sub", "mul", "div", "neg"] {
            if n == format!("{op}{width}3") || n == format!("{op}{width}2") {
                return true;
            }
        }
        for cmp in ["eq", "ne", "lt", "le", "gt", "ge", "unord", "cmp"] {
            if n == format!("{cmp}{width}2") {
                return true;
            }
        }
        for int in ["si", "di", "unsi", "undi"] {
            if n == format!("float{int}{width}") || n == format!("fix{width}{}", int.trim_start_matches("un")) {
                return true;
            }
            if n == format!("fixuns{width}{}", int.trim_start_matches("un")) && int.starts_with("un") {
                return true;
            }
        }
    }
    n == "extendsfdf2" || n == "truncdfsf2"
}

/// 64-bit integer divide, remainder, multiply and shift helpers, and the generic divider they share.
fn is_int64(name: &str) -> bool {
    if name.contains("u64_div_rem") || name.contains("i64_div_rem") || name.contains("u128_div_rem") || name.contains("i128_div_rem") {
        return true;
    }
    let Some(n) = name.strip_prefix("__") else { return false };
    ["divdi3", "udivdi3", "moddi3", "umoddi3", "divti3", "udivti3", "modti3", "umodti3", "muldi3", "multi3", "mulodi4", "muloti4", "ashldi3", "ashrdi3", "lshrdi3"]
        .contains(&n)
}

fn kind_of(name: &str) -> Option<Kind> {
    if is_soft_float(name) {
        Some(Kind::SoftFloat)
    } else if is_int64(name) {
        Some(Kind::Int64)
    } else {
        None
    }
}

/// Direct-call count per (kind, calling function). Calls made from inside a helper (the divide
/// shims calling `u64_div_rem`, `sqrt` building blocks) are not game call sites and are skipped.
fn audit(elf: &[u8]) -> HashMap<(Kind, String), u32> {
    if elf.len() < 52 || &elf[..4] != b"\x7fELF" || elf[4] != 1 || elf[5] != 1 {
        die("not a little-endian ELF32");
    }
    let shoff = u32le(elf, 32);
    let shentsize = u16le(elf, 46);
    let shnum = u16le(elf, 48);
    let sections: Vec<Section> = (0..shnum)
        .map(|i| {
            let o = shoff + i * shentsize;
            Section {
                kind: u32le(elf, o + 4),
                flags: u32le(elf, o + 8),
                addr: u32le(elf, o + 12),
                offset: u32le(elf, o + 16),
                size: u32le(elf, o + 20),
                link: u32le(elf, o + 24),
            }
        })
        .collect();
    let symtab = sections.iter().find(|s| s.kind == 2).unwrap_or_else(|| die("no symbol table"));
    let strtab = &sections[symtab.link];
    // (address, size, name) of every function, and the soft-float entry addresses.
    let mut funcs: Vec<(usize, usize, String)> = Vec::new();
    let mut builtins: HashMap<usize, Kind> = HashMap::new();
    for i in 0..symtab.size / 16 {
        let o = symtab.offset + i * 16;
        let (name_off, value, size, info) = (u32le(elf, o), u32le(elf, o + 4), u32le(elf, o + 8), elf[o + 12]);
        if info & 15 != 2 || value == 0 {
            continue;
        }
        let start = strtab.offset + name_off;
        let end = elf[start..].iter().position(|&b| b == 0).map_or(start, |n| start + n);
        let name = String::from_utf8_lossy(&elf[start..end]).to_string();
        if let Some(kind) = kind_of(&name) {
            builtins.insert(value, kind);
        }
        funcs.push((value, size, name));
    }
    funcs.sort();
    let mut calls: HashMap<(Kind, String), u32> = HashMap::new();
    for section in sections.iter().filter(|s| s.kind == 1 && s.flags & 4 != 0 && s.size > 0) {
        for w in 0..section.size / 4 {
            let word = u32le(elf, section.offset + w * 4) as u32;
            if word >> 26 != 3 && word >> 26 != 2 {
                continue;
            }
            let pc = section.addr + w * 4;
            let target = ((pc + 4) & 0xF000_0000) | (((word & 0x03FF_FFFF) as usize) << 2);
            let Some(&kind) = builtins.get(&target) else { continue };
            let at = funcs.partition_point(|f| f.0 <= pc);
            let name = if at > 0 { funcs[at - 1].2.clone() } else { format!("?{pc:x}") };
            if kind_of(&name).is_some() {
                continue;
            }
            *calls.entry((kind, name)).or_default() += 1;
        }
    }
    calls
}
