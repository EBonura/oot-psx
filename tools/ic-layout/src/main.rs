//! ic-layout: order the hot functions of the resident text so that the 4 KiB direct-mapped I-cache holds them with the fewest conflicts.
//!
//! ```text
//! ic-layout <game.map> <lines.csv> <icstall.csv> [--top N] [--seed S] [--iters I] [--skip name,name]
//! ```
//!
//! `lines.csv` (instructions per 16-byte line) and `icstall.csv` (refill stall cycles per line) come from a front-end profile of a gate route
//! (`--pc-line-log`, `--icache-stall-line-log`). The map names every function and its input section. Each function is a rigid block of 16-byte lines
//! with an execution count per line; blocks are placed back to back, 16-byte aligned, from the fixed start of the resident text, so a line's set is
//! its position modulo 4 KiB. Lines of different functions that fall in one set evict each other: the model charges every set the executions of all
//! its lines but the busiest (the busiest keeps its place, the others miss), times a per-execution miss cost fitted so that the CURRENT layout predicts
//! the profile's measured stall. Simulated annealing over the order of the hot functions minimises that charge.
//!
//! Output: the current and the best predicted stall, and the linker-script lines (`*(.text.*<mangled>*);`) of the best order.

use std::collections::HashMap;
use std::process::ExitCode;

const SETS: usize = 256;

#[derive(Clone)]
struct Func {
    name: String,
    section: String,
    start: u32,
    size: u32,
    /// Executions per 16-byte line of the function, from its first line.
    lines: Vec<u64>,
    cycles: u64,
}

fn hex(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

fn parse_map(path: &str) -> Result<Vec<Func>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut sections: Vec<(u32, u32, String)> = Vec::new();
    let mut funcs = Vec::new();
    let mut pending: Option<(u32, u32, String)> = None;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(a), Some(_l), Some(sz), Some(al)) = (it.next(), it.next(), it.next(), it.next()) else { continue };
        let (Some(a), Some(sz)) = (hex(a), hex(sz)) else { continue };
        let rest: Vec<&str> = it.collect();
        if rest.is_empty() {
            continue;
        }
        let joined = rest.join(" ");
        if al == "4" {
            if let Some(p) = joined.find("(.text.") {
                let sec = joined[p + 1..joined.rfind(')').unwrap_or(joined.len())].to_string();
                pending = Some((a, sz, sec));
                sections.push((a, sz, joined.clone()));
            } else {
                pending = None;
            }
        } else if al == "1" {
            if let Some((pa, psz, sec)) = pending.take() {
                if pa == a && psz == sz && (0x8001_0000..0x8007_f000).contains(&a) {
                    funcs.push(Func { name: joined, section: sec, start: a, size: sz, lines: Vec::new(), cycles: 0 });
                }
            }
        }
    }
    Ok(funcs)
}

fn load_csv(path: &str) -> Result<HashMap<u32, u64>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut m = HashMap::new();
    for line in text.lines().skip(1) {
        let mut it = line.split(',');
        if let (Some(a), Some(v)) = (it.next(), it.next()) {
            if let (Some(a), Ok(v)) = (hex(a), v.parse::<u64>()) {
                m.insert(a, v);
            }
        }
    }
    Ok(m)
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Conflict charge of an order (block start offset `base` bytes into the cache, functions 16-byte aligned back to back).
fn charge(funcs: &[Func], order: &[usize], base: u32, scratch: &mut Vec<Vec<u64>>) -> u64 {
    for s in scratch.iter_mut() {
        s.clear();
    }
    let mut pos = base;
    for &i in order {
        let f = &funcs[i];
        let first = (pos >> 4) as usize;
        for (k, c) in f.lines.iter().enumerate() {
            if *c > 0 {
                scratch[(first + k) % SETS].push(*c);
            }
        }
        pos += (f.size + 15) & !15;
    }
    let mut total = 0u64;
    for s in scratch.iter() {
        if s.len() > 1 {
            let sum: u64 = s.iter().sum();
            let max = *s.iter().max().unwrap();
            total += sum - max;
        }
    }
    total
}

/// Linker input-section glob for a function section: the crate hashes (`Cs` + hash + `_`) become `*`.
fn pattern(section: &str) -> String {
    let b = section.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'C' && i + 1 < b.len() && b[i + 1] == b's' {
            let mut j = i + 2;
            while j < b.len() && b[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if j < b.len() && b[j] == b'_' && j - (i + 2) >= 8 {
                out.push('*');
                i = j + 1;
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        return Err("usage: ic-layout <game.map> <lines.csv> <icstall.csv> [--top N] [--seed S] [--iters I] [--skip a,b]".into());
    }
    let (mut top, mut seed, mut iters, mut base) = (48usize, 1u64, 400_000usize, 0u32);
    let mut skip: Vec<String> = vec!["pump_music".into(), "lock::frame".into()];
    let mut i = 3;
    while i < args.len() {
        match args[i].as_str() {
            "--top" => top = args[i + 1].parse().map_err(|_| "bad --top")?,
            "--seed" => seed = args[i + 1].parse().map_err(|_| "bad --seed")?,
            "--iters" => iters = args[i + 1].parse().map_err(|_| "bad --iters")?,
            "--base" => base = u32::from_str_radix(args[i + 1].trim_start_matches("0x"), 16).map_err(|_| "bad --base")? & 0xFFF,
            "--skip" => skip.extend(args[i + 1].split(',').map(String::from)),
            other => return Err(format!("unknown option {other}")),
        }
        i += 2;
    }
    let mut funcs = parse_map(&args[0])?;
    let instr = load_csv(&args[1])?;
    let stall = load_csv(&args[2])?;
    let mut measured = 0u64;
    for f in &mut funcs {
        let first = f.start & !15;
        let n = ((f.start + f.size + 15) & !15) - first;
        let mut lines = Vec::new();
        for k in 0..(n / 16) {
            let a = first + k * 16;
            let c = instr.get(&a).copied().unwrap_or(0) / 4;
            f.cycles += instr.get(&a).copied().unwrap_or(0) + stall.get(&a).copied().unwrap_or(0);
            measured += stall.get(&a).copied().unwrap_or(0);
            lines.push(c);
        }
        f.lines = lines;
    }
    funcs.retain(|f| !skip.iter().any(|s| f.name.contains(s)));
    funcs.sort_by_key(|f| std::cmp::Reverse(f.cycles));
    let total_cycles: u64 = funcs.iter().map(|f| f.cycles).sum();
    let hot: Vec<usize> = (0..funcs.len().min(top)).collect();
    let hot_cycles: u64 = hot.iter().map(|&i| funcs[i].cycles).sum();
    println!(
        "{} functions, the hottest {} cover {:.1}% of the profiled cycles; measured refill stall {} cycles ({:.1}% of them)",
        funcs.len(),
        hot.len(),
        100.0 * hot_cycles as f64 / total_cycles as f64,
        measured,
        100.0 * measured as f64 / (total_cycles as f64 + measured as f64)
    );
    // The current layout: the hot functions at their real addresses (modulo 4 KiB), everything else ignored.
    let mut scratch: Vec<Vec<u64>> = vec![Vec::new(); SETS];
    let cur = {
        for s in scratch.iter_mut() {
            s.clear();
        }
        for &i in &hot {
            let f = &funcs[i];
            let first = ((f.start & !15) >> 4) as usize;
            for (k, c) in f.lines.iter().enumerate() {
                if *c > 0 {
                    scratch[(first + k) % SETS].push(*c);
                }
            }
        }
        scratch.iter().filter(|s| s.len() > 1).map(|s| s.iter().sum::<u64>() - s.iter().max().unwrap()).sum::<u64>()
    };
    let size: u32 = hot.iter().map(|&i| (funcs[i].size + 15) & !15).sum();
    println!("hot block {} bytes; current charge {cur}", size);
    // Anneal the order (the block starts at the fixed text start: base 0 modulo the cache).
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut order = hot.clone();
    let mut best = order.clone();
    let mut c = charge(&funcs, &order, base, &mut scratch);
    let mut best_c = c;
    let t0 = (cur as f64 / SETS as f64).max(1.0);
    for it in 0..iters {
        let t = t0 * (1.0 - it as f64 / iters as f64);
        let (a, b) = (rng.below(order.len()), rng.below(order.len()));
        if a == b {
            continue;
        }
        if rng.next() % 3 == 0 {
            // move a to b
            let x = order.remove(a);
            order.insert(b, x);
        } else {
            order.swap(a, b);
        }
        let n = charge(&funcs, &order, base, &mut scratch);
        let accept = n <= c || (rng.next() % 10_000) as f64 / 10_000.0 < (-((n - c) as f64) / t.max(1e-9)).exp();
        if accept {
            c = n;
            if c < best_c {
                best_c = c;
                best = order.clone();
            }
        } else {
            // undo
            order = best.clone();
            c = best_c;
        }
    }
    println!("best charge {best_c} ({:.1}% of the current)", 100.0 * best_c as f64 / cur.max(1) as f64);
    // Upper bound: every hot function at a free 16-byte offset (the padding it would take is ignored).
    {
        let mut off: Vec<u32> = hot.iter().map(|&i| (funcs[i].start >> 4) & 255).collect();
        let eval = |off: &[u32], scratch: &mut Vec<Vec<u64>>| -> u64 {
            for s in scratch.iter_mut() {
                s.clear();
            }
            for (n, &i) in hot.iter().enumerate() {
                for (k, c) in funcs[i].lines.iter().enumerate() {
                    if *c > 0 {
                        scratch[(off[n] as usize + k) % SETS].push(*c);
                    }
                }
            }
            scratch.iter().filter(|s| s.len() > 1).map(|s| s.iter().sum::<u64>() - s.iter().max().unwrap()).sum()
        };
        let mut c = eval(&off, &mut scratch);
        let start = c;
        for it in 0..iters {
            let t = t0 * (1.0 - it as f64 / iters as f64);
            let n = rng.below(off.len());
            let old = off[n];
            off[n] = rng.below(SETS) as u32;
            let nc = eval(&off, &mut scratch);
            if nc <= c || (rng.next() % 10_000) as f64 / 10_000.0 < (-((nc - c) as f64) / t.max(1e-9)).exp() {
                c = nc;
            } else {
                off[n] = old;
            }
        }
        println!("free offsets: charge {c} ({:.1}% of the current {cur}; start {start})", 100.0 * c as f64 / cur.max(1) as f64);
    }
    println!("--- linker order ---");
    for &i in &best {
        let f = &funcs[i];
        println!("# {}\t{}\t{}", f.section, f.size, f.name.chars().take(90).collect::<String>());
        println!("{}", pattern(&f.section));
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ic-layout: {e}");
            ExitCode::FAILURE
        }
    }
}
