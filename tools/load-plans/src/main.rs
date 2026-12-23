//! The scene changes' read plans (`scenes/load-plans.txt`, read by `game/build.rs` and `game/src/loader.rs` `plan_begin`) from headless
//! runs of the disc: the emulator's CD command log (`--cd-command-log`) and route log (`--route-log` with the scene id word
//! watched, `--route-watch-u32 <OOT_SCENE_ID>`, the first watched word unless `--scene-col` names another).
//!
//!   load-plans DISC.bin PLANS.txt [--scene-col ram_XXXXXXXX] [--write] CD.csv ROUTE.csv [CD.csv ROUTE.csv ...]
//!
//! Every run must be of DISC.bin (its plan copies are the ones PLANS.txt lays out).
//! Every read (Setloc .. ReadN .. Pause) is placed on the disc: the `WORLD.PAK` chunk it starts at (a read of a plan copy counts as
//! its chunk, through the plans file), and the chunks after it that the read's length covers (a pair or triple read). Reads less
//! than 30 route ticks apart form one load burst; a burst goes from the scene it starts in to the scene a second after it ends. Reads
//! before the scene id first changes (boot, title, the New Game load) are left out.
//! Without `--write` the bursts are printed. With it, each plan line of PLANS.txt takes the read order of the largest burst into its
//! scene (from its source scene; a plan for any source merges the largest burst from each source not named by another plan of the
//! same destination into one order that holds each), the copy ids are laid out again
//! after the highest chunk id, and the comments are kept. A plan with no burst in the run stays as it was (and is reported).

use std::collections::BTreeMap;
use std::fs;
use std::process::exit;

const RAW_SECTOR: usize = 2352;
const SECTOR: usize = 2048;
/// mkisopsx places `WORLD.PAK` here (`psx_iso` WORLD_PACK_DEFAULT_START_LBA; `loader.rs` WORLD_PACK_LBA).
const PACK_LBA: u32 = 1024;
/// The CD clock (33.8688 MHz) over the double-speed sector rate (150 a second).
const CYCLES_PER_SECTOR: f64 = 33_868_800.0 / 150.0;
/// The fixed part of a read after ReadN, in sectors (the drive's first-sector latency and the Pause): measured as a single
/// chunk's read length less its sector count.
const READ_OVERHEAD: f64 = 2.0;
/// Reads closer than this many route ticks belong to one burst.
const BURST_GAP: usize = 30;
/// A burst's destination is the scene this many route ticks after its last read ends.
const SETTLE: usize = 60;

fn die(msg: String) -> ! {
    eprintln!("load-plans: {msg}");
    exit(2)
}

fn sector(disc: &[u8], lba: u32) -> &[u8] {
    let at = lba as usize * RAW_SECTOR;
    let raw = disc.get(at..at + RAW_SECTOR).unwrap_or_else(|| die(format!("disc ends before sector {lba}")));
    // Mode 2 (form 1) data follows the 8-byte subheader; mode 1 data starts at 16.
    if raw[15] == 2 { &raw[24..24 + SECTOR] } else { &raw[16..16 + SECTOR] }
}

fn le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// `(absolute first sector, sector count, chunk id)` of every chunk, in disc order.
fn pack_chunks(disc: &[u8]) -> Vec<(u32, u32, u32)> {
    let first = sector(disc, PACK_LBA);
    let count = le(first, 24) as usize / 24;
    let sectors = (28 + 24 * count).div_ceil(SECTOR);
    let header: Vec<u8> = (0..sectors as u32).flat_map(|k| sector(disc, PACK_LBA + k).to_vec()).collect();
    let mut chunks: Vec<_> = (0..count)
        .map(|i| {
            let at = 28 + 24 * i;
            (PACK_LBA + le(&header, at + 4), le(&header, at + 8), le(&header, at))
        })
        .collect();
    chunks.sort();
    chunks
}

struct Plan {
    /// Index of the plan's line in the file.
    line: usize,
    destination: u32,
    source: Option<u32>,
    base: u32,
    ids: Vec<u32>,
}

fn number(word: &str) -> u32 {
    let parsed = match word.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => word.parse(),
    };
    parsed.unwrap_or_else(|_| die(format!("bad number {word}")))
}

fn parse_plans(text: &str) -> Vec<Plan> {
    let mut plans = Vec::new();
    for (line, l) in text.lines().enumerate() {
        let Some(rest) = l.strip_prefix("plan ") else { continue };
        let (head, ids) = rest.split_once(':').unwrap_or_else(|| die(format!("bad plan line {l}")));
        let head: Vec<&str> = head.split_whitespace().collect();
        let [scenes, base] = head[..] else { die(format!("bad plan line {l}")) };
        let (destination, source) = match scenes.split_once('/') {
            Some((d, s)) => (number(d), Some(number(s))),
            None => (number(scenes), None),
        };
        let ids = ids.split_whitespace().map(number).collect();
        plans.push(Plan { line, destination, source, base: number(base), ids });
    }
    plans
}

struct Read {
    setloc: u64,
    pause: u64,
    /// The chunks it reads, as their own ids (copies resolved).
    chunks: Vec<u32>,
}

fn bcd(x: u32) -> u32 {
    (x >> 4) * 10 + (x & 15)
}

fn reads(cd: &str, chunks: &[(u32, u32, u32)], copies: &BTreeMap<u32, u32>) -> Vec<Read> {
    let mut out = Vec::new();
    let mut cur: Option<(u32, u64, Option<u64>)> = None;
    let finish = |cur: (u32, u64, Option<u64>), pause: u64, out: &mut Vec<Read>| {
        let (lba, setloc, Some(readn)) = cur else { return };
        let length = ((pause - readn) as f64 / CYCLES_PER_SECTOR - READ_OVERHEAD).max(1.0);
        let mut ids = Vec::new();
        if let Ok(at) = chunks.binary_search_by_key(&lba, |c| c.0) {
            // The chunks the read's length reaches at least half a sector into, from the one it starts at.
            for c in &chunks[at..] {
                if ids.is_empty() || f64::from(c.0 - lba) + 0.5 < length {
                    ids.push(*copies.get(&c.2).unwrap_or(&c.2));
                } else {
                    break;
                }
            }
        }
        out.push(Read { setloc, pause, chunks: ids });
    };
    for row in cd.lines().skip(1) {
        let f: Vec<&str> = row.split(',').collect();
        if f.len() < 4 {
            continue;
        }
        let cycle: u64 = f[0].parse().unwrap_or_else(|_| die(format!("bad cd row {row}")));
        match f[1] {
            "0x02" => {
                let p: Vec<u32> = f[3].split_whitespace().map(|x| u32::from_str_radix(x, 16).unwrap_or(0)).collect();
                if p.len() == 3 {
                    let lba = (bcd(p[0]) * 60 + bcd(p[1])) * 75 + bcd(p[2]) - 150;
                    cur = Some((lba, cycle, None));
                }
            }
            "0x06" | "0x1B" => {
                if let Some(c) = cur.as_mut() {
                    c.2.get_or_insert(cycle);
                }
            }
            "0x09" => {
                if let Some(c) = cur.take() {
                    finish(c, cycle, &mut out);
                }
            }
            _ => {}
        }
    }
    out
}

/// The route log's `(bus cycle, scene id)` per route tick.
fn route(text: &str, column: Option<&str>) -> Vec<(u64, u32)> {
    let mut lines = text.lines();
    let names: Vec<&str> = lines.next().unwrap_or_else(|| die("empty route log".into())).split(',').collect();
    let bus = names.iter().position(|n| *n == "bus_cycles").unwrap_or_else(|| die("route log has no bus_cycles".into()));
    let scene = match column {
        Some(c) => names.iter().position(|n| *n == c),
        None => names.iter().position(|n| n.starts_with("ram_")),
    }
    .unwrap_or_else(|| die("route log has no scene column".into()));
    lines
        .map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            (f[bus].parse().unwrap_or(0), f[scene].parse().unwrap_or(0))
        })
        .collect()
}

struct Burst {
    first: usize,
    last: usize,
    source: u32,
    destination: u32,
    chunks: Vec<u32>,
}

fn bursts(reads: &[Read], route: &[(u64, u32)]) -> Vec<Burst> {
    let tick = |cycle: u64| route.partition_point(|r| r.0 < cycle).min(route.len() - 1);
    let mut out: Vec<Burst> = Vec::new();
    // The scene id is 0 (the Deku Tree's) until the first load sets it: the bursts before it changes (boot, the title, the file
    // select's New Game load) belong to no scene change.
    // (The first ticks read RAM before the game has cleared it: the count starts at the first id that is a scene id.)
    let start = route.iter().position(|r| r.1 < 0x100).unwrap_or(route.len());
    let first = route.iter().skip(start).position(|r| route.get(start).is_some_and(|s| r.1 != s.1)).map_or(route.len(), |p| p + start);
    for r in reads.iter().filter(|r| tick(r.setloc) > first) {
        let (a, b) = (tick(r.setloc), tick(r.pause));
        match out.last_mut() {
            Some(burst) if a <= burst.last + BURST_GAP => {
                burst.last = b;
                burst.chunks.extend(&r.chunks);
            }
            _ => out.push(Burst { first: a, last: b, source: route[a].1, destination: 0, chunks: r.chunks.clone() }),
        }
    }
    for burst in &mut out {
        burst.destination = route[(burst.last + SETTLE).min(route.len() - 1)].1;
    }
    out
}

/// The shortest order that holds both `a` and `b` in their own orders (their longest common subsequence once, the rest interleaved).
fn merge(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (n, m) = (a.len(), b.len());
    let mut l = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if a[i] == b[j] { l[i + 1][j + 1] + 1 } else { l[i + 1][j].max(l[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if a[i] == b[j] {
            out.push(a[i]);
            i += 1;
            j += 1;
        } else if l[i + 1][j] >= l[i][j + 1] {
            out.push(a[i]);
            i += 1;
        } else {
            out.push(b[j]);
            j += 1;
        }
    }
    out.extend(&a[i..]);
    out.extend(&b[j..]);
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name);
    let column = flag("--scene-col").map(|i| args.get(i + 1).cloned().unwrap_or_else(|| die("--scene-col needs a column".into())));
    let write = flag("--write").is_some();
    let files: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && flag("--scene-col").map_or(true, |f| *i != f + 1))
        .map(|(_, a)| a)
        .collect();
    let (disc, plans_path, runs) = match &files[..] {
        [disc, plans, runs @ ..] if !runs.is_empty() && runs.len() % 2 == 0 => (disc, plans, runs),
        _ => die("usage: load-plans DISC.bin PLANS.txt [--scene-col ram_XXXXXXXX] [--write] CD.csv ROUTE.csv [CD.csv ROUTE.csv ...]".into()),
    };
    let read = |p: &str| fs::read(p).unwrap_or_else(|e| die(format!("{p}: {e}")));
    let disc = read(disc);
    let text = String::from_utf8(read(plans_path)).unwrap_or_else(|_| die("plans file is not text".into()));
    let mut plans = parse_plans(&text);
    let copies: BTreeMap<u32, u32> =
        plans.iter().flat_map(|p| p.ids.iter().enumerate().map(|(k, &id)| (p.base + k as u32, id))).collect();
    let chunks = pack_chunks(&disc);
    let mut bursts_all = Vec::new();
    for run in runs.chunks(2) {
        let reads = reads(&String::from_utf8_lossy(&read(run[0])), &chunks, &copies);
        let route = route(&String::from_utf8_lossy(&read(run[1])), column.as_deref());
        println!("run {}", run[0]);
        for b in bursts(&reads, &route) {
            let ids: Vec<String> = b.chunks.iter().map(u32::to_string).collect();
            println!(
                "ticks {}..{} ({} VBl) scene 0x{:02X} -> 0x{:02X} reads {}: {}",
                b.first, b.last, b.last - b.first, b.source, b.destination, b.chunks.len(), ids.join(" ")
            );
            bursts_all.push(b);
        }
    }
    let bursts = bursts_all;
    if !write {
        return;
    }
    let named: Vec<(u32, u32)> = plans.iter().filter_map(|p| Some((p.destination, p.source?))).collect();
    for plan in &mut plans {
        // The largest burst of each source the plan serves, merged into one order that holds each of them in its own order.
        let mut sources: Vec<(u32, &Burst)> = Vec::new();
        for b in bursts.iter().filter(|b| b.destination == plan.destination).filter(|b| match plan.source {
            Some(s) => b.source == s,
            // Not a change within the scene (a plan names those itself), not one a named plan of this destination serves.
            None => b.source != b.destination && !named.contains(&(b.destination, b.source)),
        }) {
            match sources.iter_mut().find(|(s, _)| *s == b.source) {
                Some(entry) if entry.1.chunks.len() < b.chunks.len() => entry.1 = b,
                Some(_) => {}
                None => sources.push((b.source, b)),
            }
        }
        sources.sort_by_key(|(_, b)| core::cmp::Reverse(b.chunks.len()));
        match sources.first() {
            Some(_) => plan.ids = sources.iter().fold(Vec::new(), |order, (_, b)| merge(&order, &b.chunks)),
            None => eprintln!("load-plans: no burst into 0x{:02X} in this run: plan on line {} kept", plan.destination, plan.line + 1),
        }
        let mut seen = Vec::new();
        for id in &plan.ids {
            if seen.contains(id) {
                eprintln!("load-plans: the plan into 0x{:02X} reads chunk {id} twice", plan.destination);
            }
            seen.push(*id);
        }
    }
    // The copies follow every chunk id, each plan's from the next multiple of ten after the last.
    let top = chunks.iter().map(|c| c.2).filter(|id| !copies.contains_key(id)).max().unwrap_or(0);
    let mut base = plans.first().map_or(0, |p| p.base).max((top / 10 + 1) * 10);
    for plan in &mut plans {
        plan.base = base;
        base = (base + plan.ids.len() as u32).div_ceil(10) * 10;
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for p in &plans {
        let scenes = match p.source {
            Some(s) => format!("0x{:02X}/0x{s:02X}", p.destination),
            None => format!("0x{:02X}", p.destination),
        };
        let ids: Vec<String> = p.ids.iter().map(u32::to_string).collect();
        lines[p.line] = format!("plan {scenes} {} : {}", p.base, ids.join(" "));
    }
    fs::write(plans_path, lines.join("\n") + "\n").unwrap_or_else(|e| die(format!("{plans_path}: {e}")));
}
