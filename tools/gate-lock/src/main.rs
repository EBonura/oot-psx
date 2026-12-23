//! Journey tooling for the `gatelock` build (see `game/src/frametime.rs`, module `lock`).
//!
//! A gatelock frame is one simulation tick and lasts `PERIOD` VBlanks, so a route is written in
//! simulation ticks and the gate (which counts VBlanks) is fed the expansion:
//!
//! ```text
//! gate-lock expand-polls <route.toml> <out.toml> <period>   drive tick inputs by pad polls and scale wall-clock deadlines
//! gate-lock expand   <route.toml> <out.toml> <period>      tick routes -> gate VBlanks
//! gate-lock bind     <build-out-dir> <out-dir> <route.toml>...   expand each route for the gatelock build in <build-out-dir>
//!                                                          (its `gate-period`), point `disc` and `symbols` at that build's
//!                                                          disc and map, append the VRAM ledger asserts when the build has
//!                                                          the `vramcheck` marker; one file per route in <out-dir>, with
//!                                                          the route's committed goldens (golden/<name>/) beside it
//! gate-lock migrate  <old.toml>   <out.toml> <first-line>  VBlank route -> tick route from a line on
//! gate-lock stat     [--period N] <gate.log>...            frames, slowest frame, busy histogram, final chain;
//!                                                          with a period, frames that outran it (a scene change or load is 25+ VBlanks)
//! gate-lock diff     <a.log> <b.log>                       first tick whose state chain differs
//! gate-lock perf    [--frames FROM TO] <gate.log>...      gameplay cost per frame (sim + render, loads excluded), lock fps and shipping fps
//! gate-lock splits   <gate.log>...                         (a splitlog build) which room triangles the runtime subdivision works on
//! gate-lock perfcmp <a.log> <b.log>                       paired per-frame cost difference of two runs of one route
//! ```
//!
//! A line `# gate-lock: include <path>` (the path relative to the route file) is replaced by that file's text before anything
//! else, so routes that share an opening keep it in one file (the included text may carry its own directives).
//!
//! In a route file, `# gate-lock: ticks` switches the timing keys (`hold`, `wait`, `timeout`, and the
//! `window` of a presenting-style assert) of the steps after it to simulation ticks, and
//! `# gate-lock: vblanks` switches back (boot, menus and cutscenes run on wall time, not on ticks). `# gate-lock: ticks nested`
//! is `ticks` for the steps of loop bodies and named blocks as well (older routes write those in VBlanks).
//! Put `# gate-lock: polls-only` or `# gate-lock: fixed-only` immediately below a tick step
//! header for steering that depends on the clock. Only plain pad inputs may be selected.
//! In tick mode a step that presses or tilts without a `hold` or `hold_until` holds one tick.
//!
//! `# gate-lock: include FILE` on its own line is replaced by FILE's text (a path relative to the route's directory, else to
//! the working directory) before anything else: steps that many routes share live in one file (the New Game prelude,
//! tests/prelude-new-game-file1.toml). An included file may not include another.
//! `seek_body = "X Z run|walk [BUTTON ...]"` in a nested tick loop expands to the same
//! conditional controller inputs that oot-walk emits, before converting either clock.

#[path = "../../seek.rs"]
mod seek;

use std::fmt::Write as _;
use std::process::ExitCode;

const KEYS: [&str; 4] = ["hold", "wait", "timeout", "window"];

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Vblanks,
    Ticks,
}

/// The route's text with every `# gate-lock: include FILE` line replaced by FILE's text.
fn includes(text: &str, route: &std::path::Path) -> Result<String, String> {
    let mut out = String::new();
    for line in text.lines() {
        match line.trim().strip_prefix("# gate-lock:").map(str::trim).and_then(|d| d.strip_prefix("include ")) {
            Some(file) => {
                let file = file.trim();
                let beside = route.parent().map(|dir| dir.join(file));
                let path = match beside {
                    Some(p) if p.exists() => p,
                    _ => std::path::PathBuf::from(file),
                };
                let body = std::fs::read_to_string(&path).map_err(|e| format!("include {}: {e}", path.display()))?;
                if body.lines().any(|l| l.trim().starts_with("# gate-lock: include")) {
                    return Err(format!("include {}: an included file may not include another", path.display()));
                }
                writeln!(out, "# gate-lock: included {file}").unwrap();
                out.push_str(&body);
                if !body.ends_with('\n') {
                    out.push('\n');
                }
            }
            None => writeln!(out, "{line}").unwrap(),
        }
    }
    Ok(out)
}

fn directive(line: &str) -> Option<Mode> {
    match line.trim().strip_prefix("# gate-lock:")?.trim() {
        "ticks" | "ticks nested" => Some(Mode::Ticks),
        "vblanks" => Some(Mode::Vblanks),
        _ => None,
    }
}

/// Timing keys have numeric values. Preserve any trailing TOML comment when converting units.
fn timing(line: &str) -> Option<(&'static str, u64, &str)> {
    let (k, v) = line.split_once('=')?;
    let key = KEYS.iter().find(|key| **key == k.trim())?;
    let number = v.split('#').next()?.trim_end();
    Some((key, number.trim_start().parse().ok()?, &v[number.len()..]))
}

fn is_top_key(line: &str, key: &str) -> bool {
    line.split_once('=').is_some_and(|(k, _)| k.trim() == key)
}

/// The gate reads a journey's golden frames from `golden/<journey name>/` beside the journey file, so a bound
/// journey carries the committed goldens of its route (`<route dir>/golden/<name>/*.png`) into `<out>/golden/<name>/`.
/// The journey name is the preamble's `name` key (the first one, before any table).
fn copy_goldens(route: &std::path::Path, text: &str, out: &std::path::Path) -> Result<(), String> {
    let Some(name) = text
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .find(|line| is_top_key(line, "name"))
        .and_then(|line| line.split_once('='))
        .map(|(_, value)| value.trim().trim_matches('"').to_string())
    else {
        return Ok(());
    };
    let from = route.parent().unwrap_or(std::path::Path::new(".")).join("golden").join(&name);
    let Ok(entries) = std::fs::read_dir(&from) else {
        return Ok(());
    };
    let to = out.join("golden").join(&name);
    std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|ext| ext == "png") {
            let file = path.file_name().ok_or("bad golden path")?;
            std::fs::copy(&path, to.join(file)).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// A step header: `[[step]]`, a loop's inline step (`[[step.body]]`, `[[step.body.body]]`) or a named block's step
/// (`[[block.step]]` and its bodies). Each is a step of its own for the timing keys.
fn is_step_header(line: &str) -> bool {
    let t = line.trim();
    t.strip_prefix("[[").and_then(|t| t.strip_suffix("]]")).is_some_and(|path| {
        let mut parts = path.split('.');
        matches!(parts.next(), Some("step")) && parts.all(|p| p == "body")
            || path.strip_prefix("block.step").is_some_and(|rest| rest.split('.').skip(1).all(|p| p == "body"))
    })
}

/// Split the file into step blocks: the preamble, then one block per `[[step]]` (nested tables stay in it). With `nested` (a route
/// that says `# gate-lock: ticks nested`) every step header (`is_step_header`) starts a block, so loop bodies and named blocks are
/// in ticks too; older routes wrote those in VBlanks.
fn blocks(text: &str, nested: bool) -> Vec<Vec<&str>> {
    let mut out: Vec<Vec<&str>> = vec![Vec::new()];
    for line in text.lines() {
        if if nested { is_step_header(line) } else { line.trim() == "[[step]]" } {
            out.push(Vec::new());
        }
        out.last_mut().unwrap().push(line);
    }
    out
}

/// A step block's own keys (before its first nested table).
fn own_len(block: &[&str]) -> usize {
    block
        .iter()
        .skip(1)
        .position(|l| l.trim_start().starts_with('['))
        .map_or(block.len(), |p| p + 1)
}

fn has_input(own: &[&str]) -> bool {
    own.iter().any(|l| {
        let t = l.trim();
        (t.starts_with("press") && is_top_key(t, "press") && !t.replace(' ', "").ends_with("=[]"))
            || is_top_key(t, "lstick")
            || is_top_key(t, "rstick")
    })
}

// Poll sync is valid only for pad input, waits and RAM-based conditions.
// Leave explicit sync, presentation waits and structural steps alone.
fn poll_candidate(own: &[&str]) -> bool {
    let mut candidate = has_input(own);
    for line in own {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key.trim() {
            "sync" | "checkpoint" | "block" | "until" | "card" | "room" | "tape" => return false,
            "hold" | "wait" => candidate = true,
            "hold_until" | "wait_until" => {
                let Some(fields) = value.trim_start().strip_prefix('{') else { return false };
                let Some((kind, rest)) = fields.split_once('=') else { return false };
                if kind.trim() != "kind" || !matches!(rest.split([',', '}']).next().unwrap().trim(), "\"ram\"" | "\"expr\"" | "'ram'" | "'expr'") {
                    return false;
                }
                candidate = true;
            }
            _ => {}
        }
    }
    candidate
}

fn expand(text: &str, period: u64) -> Result<String, String> {
    expand_with_sync(text, period, false)
}

fn expand_seeks(text: &str) -> Result<String, String> {
    let mut output = String::new();
    for (index, line) in text.lines().enumerate() {
        let Some(("seek_body", value)) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim())) else {
            writeln!(output, "{line}").unwrap();
            continue;
        };
        let invalid = || format!("line {}: expected seek_body = \"X Z run|walk [BUTTON ...]\"", index + 1);
        let fields = value.strip_prefix('"').and_then(|s| s.strip_suffix('"')).ok_or_else(invalid)?;
        let mut words = fields.split_whitespace();
        let x = words.next().and_then(|s| s.parse().ok()).ok_or_else(invalid)?;
        let z = words.next().and_then(|s| s.parse().ok()).ok_or_else(invalid)?;
        let walk = match words.next() {
            Some("run") => false,
            Some("walk") => true,
            _ => return Err(invalid()),
        };
        let buttons: Vec<String> = words.map(String::from).collect();
        if buttons.iter().any(|b| !b.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')) {
            return Err(invalid());
        }
        seek::body(&mut output, x, z, walk, &buttons);
    }
    Ok(output)
}

fn expand_with_sync(text: &str, period: u64, polls: bool) -> Result<String, String> {
    let expanded;
    let text = if text.contains("seek_body") {
        expanded = expand_seeks(text)?;
        expanded.as_str()
    } else {
        text
    };
    let mut out = String::new();
    let mut mode = Mode::Vblanks;
    let nested = text.lines().any(|l| l.trim() == "# gate-lock: ticks nested");
    for (i, block) in blocks(text, nested).into_iter().enumerate() {
        // The mode in force at a step's `[[step]]` line; a directive in this block (its own comments or the
        // comments above the next step) takes effect from the next block on.
        let tick_mode = mode == Mode::Ticks && i > 0;
        let own = own_len(&block);
        // Select only plain input steps. Never skip a checkpoint, assertion, loop or timing directive.
        let clock = match block.get(1).map(|line| line.trim()) {
            Some("# gate-lock: polls-only") => Some(true),
            Some("# gate-lock: fixed-only") => Some(false),
            _ => None,
        };
        if let Some(use_polls) = clock {
            let plain = block[2..].iter().all(|line| {
                let line = line.trim();
                line.is_empty() || (line.starts_with('#') && !line.starts_with("# gate-lock:"))
                    || ["press", "lstick", "rstick", "hold", "hold_until", "timeout"].iter().any(|key| is_top_key(line, key))
            });
            if !tick_mode || !plain || !has_input(&block) {
                return Err(format!("clock selection requires a plain tick input at step {i}"));
            }
            if polls != use_polls {
                continue;
            }
        }
        let poll = polls && tick_mode && poll_candidate(&block[..own]);
        // A free-running disc has no fixed frame period. Keep checkpoint
        // holds and display windows in VBlanks, scale only deadlines.
        let duration = if polls { 1 } else { period };
        let held = block[..own].iter().any(|l| is_top_key(l, "hold") || is_top_key(l, "hold_until"));
        let implicit_hold = tick_mode && !held && has_input(&block[..own]);
        for (n, line) in block.iter().enumerate() {
            if implicit_hold && n == own {
                writeln!(out, "hold = {duration}").unwrap();
            }
            if tick_mode {
                if let Some((key, value, comment)) = timing(line) {
                    if key == "window" || n < own {
                        let factor = if key == "timeout" { period } else { duration };
                        let indent = &line[..line.len() - line.trim_start().len()];
                        writeln!(out, "{indent}{key} = {}{comment}", value * factor).unwrap();
                        continue;
                    }
                }
            }
            writeln!(out, "{line}").unwrap();
            if poll && n == 0 {
                writeln!(out, "sync = \"poll\"").unwrap();
            }
        }
        if implicit_hold && own == block.len() {
            writeln!(out, "hold = {duration}").unwrap();
        }
        for line in &block {
            if let Some(m) = directive(line) {
                mode = m;
            }
        }
    }
    Ok(out)
}

fn ticks_from_vblanks(key: &str, v: u64) -> u64 {
    match key {
        "hold" => ((v + 1) / 3).max(1),
        "wait" => (v + 1) / 3,
        _ => v.div_ceil(3).max(1),
    }
}

/// Convert an old VBlank route into a tick route from `first_line` (1-based) on.
fn migrate(text: &str, first_line: usize) -> String {
    let mut out = String::new();
    for (n, line) in text.lines().enumerate() {
        if n + 1 == first_line {
            writeln!(out, "# gate-lock: ticks").unwrap();
        }
        if n + 1 >= first_line {
            if let Some((key, value, comment)) = timing(line) {
                let indent = &line[..line.len() - line.trim_start().len()];
                writeln!(out, "{indent}{key} = {}{comment}", ticks_from_vblanks(key, value)).unwrap();
                continue;
            }
        }
        writeln!(out, "{line}").unwrap();
    }
    out
}

struct Trace {
    frames: Vec<(u32, u32, u32)>,
}

fn parse_trace(text: &str) -> Trace {
    let mut frames = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("GL ") else { continue };
        let mut it = rest.split_whitespace().map(|w| u32::from_str_radix(w, 16));
        if let (Some(Ok(f)), Some(Ok(c)), Some(Ok(b))) = (it.next(), it.next(), it.next()) {
            frames.push((f, c, b));
        }
    }
    Trace { frames }
}

/// A frame busy longer than this is a scene change or load (a fade into a load takes 25), not a render that outran the period.
const LOAD_VBLANKS: u32 = 24;

fn stat(path: &str, period: Option<u32>) -> Result<bool, String> {
    let t = parse_trace(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?);
    let max = t.frames.iter().filter(|f| f.2 < LOAD_VBLANKS).map(|f| f.2).max().unwrap_or(0);
    let mut hist = [0u32; 64];
    for f in &t.frames {
        hist[(f.2 as usize).min(63)] += 1;
    }
    let last = t.frames.last().map_or(0, |f| f.1);
    let loads = t.frames.iter().filter(|f| f.2 >= LOAD_VBLANKS).count();
    print!(
        "{path}: {} frames, slowest ordinary frame {max} VBlanks, {loads} load frames, final chain {last:08X}, busy histogram",
        t.frames.len()
    );
    for (b, n) in hist.iter().enumerate().filter(|(_, n)| **n > 0) {
        print!(" {b}:{n}");
    }
    println!();
    let mut ok = true;
    if let Some(p) = period {
        let slow = t.frames.iter().filter(|f| f.2 > p && f.2 < LOAD_VBLANKS).count();
        if slow > 0 {
            println!("  SLOW: {slow} frames outran the {p} VBlank period (raise OOT_GATE_PERIOD)");
            ok = false;
        }
    }
    Ok(ok)
}

/// CPU cycles per HBlank stamp (571,238 per VBlank, 263 lines).
const HBLANK_CYCLES: u64 = 2172;
/// CPU cycles per second at the NTSC field rate the harness measures with.
const CYCLES_PER_SECOND: u64 = 34_274_280;
/// A 20 fps frame: three VBlanks.
const FRAME_BUDGET: u64 = 3 * 571_238;
/// The simulation half of a `GT` line (see `frametime::phase`): bucket 0, the simulation lease glue (6) and the
/// simulation lease bodies (8..21); everything else is the render half.
fn is_sim_bucket(i: usize) -> bool {
    i == 0 || i == 6 || (8..21).contains(&i) || (34..38).contains(&i)
}
const OWNERS: [&str; 17] = [
    "Forest", "Shop", "Dungeon", "Mode", "Player", "Treemouth", "Box", "Karebaba", "TreasureLight", "Camera",
    "CollisionEngine", "PlayerAction", "Hud", "Skulltula", "Skullwall", "Door", "Gohma",
];
fn bucket_name(i: usize) -> String {
    match i {
        0 => "sim, outside leases".into(),
        1 => "render: present step".into(),
        2 => "render: sky, camera".into(),
        3 => "render: room".into(),
        4 => "render: actors, Link".into(),
        5 => "render: flush, overlay".into(),
        6 => "sim: lease glue".into(),
        7 => "render: lease glue".into(),
        8..=20 => format!("sim: {} lease body", OWNERS[i - 8]),
        21..=33 => format!("render: {} lease body", OWNERS[i - 21]),
        34..=37 => format!("sim: {} lease body", OWNERS[i - 34 + 13]),
        _ => format!("render: {} lease body", OWNERS[(i - 38).min(3) + 13]),
    }
}

/// `GT <frame> <bucket 0..33>` (HBlanks, hex) of every ordinary frame (busy under the load threshold), in cycles.
fn parse_phases(text: &str) -> Vec<(u32, Vec<u64>)> {
    let mut busy = std::collections::HashMap::new();
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("GL ") {
            let mut it = rest.split_whitespace().map(|w| u32::from_str_radix(w, 16));
            if let (Some(Ok(f)), Some(Ok(_)), Some(Ok(b))) = (it.next(), it.next(), it.next()) {
                busy.insert(f, b);
            }
        }
    }
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("GT ") else { continue };
        let v: Vec<u32> = rest.split_whitespace().filter_map(|w| u32::from_str_radix(w, 16).ok()).collect();
        if v.len() >= 2 && busy.get(&v[0]).is_some_and(|b| *b < LOAD_VBLANKS) {
            // BUCKETS buckets (HBlanks), then the frame's primitive counts when the trace has them.
            let (b, prims) = v[1..].split_at(v.len().min(BUCKETS + 1) - 1);
            let mut row: Vec<u64> = b.iter().map(|b| u64::from(*b) * HBLANK_CYCLES).collect();
            // A frame the buckets time at a load's length (a mode change inside the frame) is a load, whatever its VBlank count.
            if cycles(&row).iter().sum::<u64>() > u64::from(LOAD_VBLANKS) * 571_238 {
                continue;
            }
            row.extend(prims.iter().map(|p| u64::from(*p)));
            out.push((v[0], row));
        }
    }
    out
}

/// Buckets in a `GT` line (the primitive counts follow them in a parsed row).
const BUCKETS: usize = 42;

fn cycles(f: &[u64]) -> &[u64] {
    &f[..f.len().min(BUCKETS)]
}

fn split(f: &[u64]) -> (u64, u64) {
    let f = cycles(f);
    let sim: u64 = f.iter().enumerate().filter(|(i, _)| is_sim_bucket(*i)).map(|(_, b)| *b).sum();
    (sim, f.iter().sum::<u64>() - sim)
}

fn percentile(sorted: &[u64], p: usize) -> u64 {
    sorted.get((sorted.len().saturating_sub(1)) * p / 100).copied().unwrap_or(0)
}

/// Per-route gameplay cost: loads (frames of 24 VBlanks or more) are excluded.
///
/// `lock fps` is one tick per frame, `1 / (sim + render)`. `ship fps` is the shipping loop's steady state at the
/// real 20 Hz simulation: every second pays 20 simulation ticks and `fps` renders, so
/// `fps = (cycles per second - 20 * sim) / render`, at most 20 (the frame cannot be shorter than a tick). Here
/// `sim` is the simulation half of the frame (including the actor leases it makes) and `render` the rest; the
/// leases are charged to the half they ran in only in the per-bucket table (`-b`), which splits them by owner.
fn perf(path: &str, from: u32, to: u32, cost: (u64, u64), buckets: bool) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let frames: Vec<_> = parse_phases(&text)
        .into_iter()
        .filter(|f| f.0 >= from && f.0 < to && (cost.0..cost.1).contains(&cycles(&f.1).iter().sum::<u64>()))
        .collect();
    if frames.is_empty() {
        return Err(format!("{path}: no GT lines (not a gatetrace build of this tree?)"));
    }
    let n = frames.len() as u64;
    let mut mean = vec![0u64; cycles(&frames[0].1).len()];
    for f in &frames {
        for (m, b) in mean.iter_mut().zip(cycles(&f.1)) {
            *m += b;
        }
    }
    for m in &mut mean {
        *m /= n;
    }
    let mut total: Vec<u64> = frames.iter().map(|f| cycles(&f.1).iter().sum()).collect();
    total.sort_unstable();
    let all: u64 = mean.iter().sum();
    let over = total.iter().filter(|t| **t > FRAME_BUDGET).count();
    let (sim, ren) = split(&mean);
    let lock_fps = CYCLES_PER_SECOND as f64 / all as f64;
    let ship_fps = ((CYCLES_PER_SECOND.saturating_sub(20 * sim)) as f64 / ren as f64).min(20.0);
    println!(
        "{path}: {n} frames, sim {sim} + render {ren} = {all} cycles; p50 {} p95 {} max {}; {over} frames over 3 VBlanks ({:.1}%); lock {lock_fps:.2} fps, ship {ship_fps:.2} fps",
        percentile(&total, 50),
        percentile(&total, 95),
        total.last().copied().unwrap_or(0),
        100.0 * over as f64 / n as f64,
    );
    if frames[0].1.len() > BUCKETS {
        let mut peak = [0u64; 4];
        let mut leases = [0u64; 2];
        for f in &frames {
            for (k, p) in peak.iter_mut().enumerate() {
                *p = (*p).max(f.1.get(BUCKETS + k).copied().unwrap_or(0));
            }
            for (k, l) in leases.iter_mut().enumerate() {
                *l += f.1.get(BUCKETS + 4 + k).copied().unwrap_or(0);
            }
        }
        println!(
            "  peak prims in a frame: room textured {} flat {}, skeleton textured {} flat {}; mean leases per frame: simulation half {:.1}, render half {:.1}",
            peak[0], peak[1], peak[2], peak[3], leases[0] as f64 / n as f64, leases[1] as f64 / n as f64
        );
    }
    if buckets {
        for (i, m) in mean.iter().enumerate() {
            if *m > 0 {
                println!("  {:<34} {:>9} {:>5.1}%", bucket_name(i), m, 100.0 * *m as f64 / all as f64);
            }
        }
    }
    Ok(())
}

/// Paired comparison of two runs of the same route: the chains already prove the frames show the same game state, so
/// the per-frame cost difference is a clean A/B.
fn perfcmp(a: &str, b: &str) -> Result<(), String> {
    let ta = std::fs::read_to_string(a).map_err(|e| format!("{a}: {e}"))?;
    let tb = std::fs::read_to_string(b).map_err(|e| format!("{b}: {e}"))?;
    let fa: std::collections::BTreeMap<u32, Vec<u64>> = parse_phases(&ta).into_iter().collect();
    let (mut n, mut sa, mut ra, mut sb, mut rb, mut slower) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    for (f, bk) in parse_phases(&tb) {
        if let Some(b0) = fa.get(&f) {
            n += 1;
            let ((s0, r0), (s1, r1)) = (split(b0), split(&bk));
            sa += s0;
            ra += r0;
            sb += s1;
            rb += r1;
            slower += u64::from(s1 + r1 > s0 + r0 + 2 * HBLANK_CYCLES);
        }
    }
    if n == 0 {
        return Err("no common frames".into());
    }
    let pct = |x: u64, y: u64| 100.0 * (y as f64 - x as f64) / x as f64;
    println!(
        "{n} common frames: total {} -> {} ({:+.1}%), {slower} frames slower by over 2 HBlanks",
        (sa + ra) / n, (sb + rb) / n, pct(sa + ra, sb + rb)
    );
    Ok(())
}

/// `SP <frame> <chunk> <tri> <splits> <near clips> <screen clips> <prims>` (a `splitlog` build): which room triangles the
/// runtime subdivision works on, how often, and how much of the split work the busiest ones carry.
fn splits(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    #[derive(Default, Clone, Copy)]
    struct Acc {
        frames: u32,
        splits: u32,
        near: u32,
        screen: u32,
        prims: u32,
        max_prims: u32,
    }
    let mut by_tri: std::collections::BTreeMap<(u32, u32), Acc> = Default::default();
    let mut frames = std::collections::BTreeSet::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("SP ") else { continue };
        let v: Vec<u32> = rest.split_whitespace().filter_map(|w| u32::from_str_radix(w, 16).ok()).collect();
        if v.len() < 7 {
            continue;
        }
        frames.insert(v[0]);
        let a = by_tri.entry((v[1], v[2])).or_default();
        a.frames += 1;
        a.splits += v[3];
        a.near += v[4];
        a.screen += v[5];
        a.prims += v[6];
        a.max_prims = a.max_prims.max(v[6]);
    }
    let nframes = frames.len().max(1) as f64;
    let tot_splits: u32 = by_tri.values().map(|a| a.splits).sum();
    let tot_prims: u32 = by_tri.values().map(|a| a.prims).sum();
    let tot_near: u32 = by_tri.values().map(|a| a.near).sum();
    let tot_screen: u32 = by_tri.values().map(|a| a.screen).sum();
    println!(
        "{path}: {} frames with slow-path room tris, {} distinct tris; per frame {:.1} split vertices, {:.1} prims, {:.1} near cuts, {:.1} screen cuts",
        frames.len(),
        by_tri.len(),
        f64::from(tot_splits) / nframes,
        f64::from(tot_prims) / nframes,
        f64::from(tot_near) / nframes,
        f64::from(tot_screen) / nframes
    );
    let mut rows: Vec<_> = by_tri.iter().collect();
    rows.sort_by_key(|(_, a)| std::cmp::Reverse(a.splits + a.near + a.screen));
    let mut run = 0u32;
    for (n, ((c, t), a)) in rows.iter().enumerate() {
        run += a.splits;
        if n < 25 || n == 49 || n == 99 || n == 199 {
            println!(
                "  #{:<4} chunk {c:>3} tri {t:>4}: {:>5} frames, {:>6} splits ({:.1}/frame), {} prims max {}, near {} screen {}; running share of all splits {:.0}%",
                n + 1, a.frames, a.splits, f64::from(a.splits) / f64::from(a.frames.max(1)), a.prims, a.max_prims, a.near, a.screen,
                100.0 * f64::from(run) / f64::from(tot_splits.max(1))
            );
        }
    }
    Ok(())
}

fn diff(a: &str, b: &str) -> Result<bool, String> {
    let ta = parse_trace(&std::fs::read_to_string(a).map_err(|e| format!("{a}: {e}"))?);
    let tb = parse_trace(&std::fs::read_to_string(b).map_err(|e| format!("{b}: {e}"))?);
    let n = ta.frames.len().min(tb.frames.len());
    for i in 0..n {
        if (ta.frames[i].0, ta.frames[i].1) != (tb.frames[i].0, tb.frames[i].1) {
            println!(
                "DIFFER at frame {:X} (index {i}): {:08X} vs {:08X}",
                ta.frames[i].0, ta.frames[i].1, tb.frames[i].1
            );
            return Ok(false);
        }
    }
    if ta.frames.len() != tb.frames.len() {
        println!("DIFFER in length: {} vs {} frames (first {n} identical)", ta.frames.len(), tb.frames.len());
        return Ok(false);
    }
    println!("IDENTICAL {n} frames, final chain {:08X}", ta.frames.last().map_or(0, |f| f.1));
    Ok(true)
}

fn run() -> Result<bool, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str).ok_or_else(|| "missing argument (see the module docs)".to_string());
    match arg(0)? {
        "expand" | "expand-polls" => {
            let text = std::fs::read_to_string(arg(1)?).map_err(|e| e.to_string())?;
            let text = includes(&text, std::path::Path::new(arg(1)?))?;
            let period: u64 = arg(3)?.parse().map_err(|_| "bad period")?;
            std::fs::write(arg(2)?, expand_with_sync(&text, period, arg(0)? == "expand-polls")?).map_err(|e| e.to_string())?;
            Ok(true)
        }
        "bind" => {
            let build = std::path::Path::new(arg(1)?).canonicalize().map_err(|e| format!("{}: {e}", arg(1).unwrap_or("")))?;
            let out = std::path::Path::new(arg(2)?);
            std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
            let period: u64 = std::fs::read_to_string(build.join("gate-period"))
                .map_err(|e| format!("{}: not a gatelock build ({e})", build.display()))?
                .trim()
                .parse()
                .map_err(|_| "bad gate-period")?;
            let ledger = if build.join("vramcheck").exists() {
                Some(std::fs::read_to_string("tests/vram-ledger-asserts.toml").map_err(|e| format!("tests/vram-ledger-asserts.toml: {e}"))?)
            } else {
                None
            };
            for route in &args[3..] {
                let text = std::fs::read_to_string(route).map_err(|e| format!("{route}: {e}"))?;
                let text = includes(&text, std::path::Path::new(route))?;
                let mut bound = String::new();
                for line in expand(&text, period)?.lines() {
                    if is_top_key(line, "disc") {
                        writeln!(bound, "disc = [\"{}\"]", build.join("oot-psx.cue").display()).unwrap();
                    } else if is_top_key(line, "symbols") {
                        writeln!(bound, "symbols = [\"{}\"]", build.join("publication.map").display()).unwrap();
                    } else {
                        writeln!(bound, "{line}").unwrap();
                    }
                }
                if let Some(ledger) = &ledger {
                    bound.push_str(ledger);
                }
                let name = std::path::Path::new(route).file_name().ok_or("bad route path")?;
                std::fs::write(out.join(name), bound).map_err(|e| e.to_string())?;
                copy_goldens(std::path::Path::new(route), &text, out)?;
            }
            Ok(true)
        }
        "migrate" => {
            let text = std::fs::read_to_string(arg(1)?).map_err(|e| e.to_string())?;
            let line: usize = arg(3)?.parse().map_err(|_| "bad line")?;
            std::fs::write(arg(2)?, migrate(&text, line)).map_err(|e| e.to_string())?;
            Ok(true)
        }
        "stat" => {
            let (period, files) = match args.get(1).map(String::as_str) {
                Some("--period") => (Some(arg(2)?.parse().map_err(|_| "bad period")?), &args[3..]),
                _ => (None, &args[1..]),
            };
            let mut ok = true;
            for p in files {
                ok &= stat(p, period)?;
            }
            Ok(ok)
        }
        "diff" => diff(arg(1)?, arg(2)?),
        "perf" => {
            // perf [--frames FROM TO] [--cost MIN MAX] <gate.log>...   (cost = whole frame, cycles)
            let (mut from, mut to, mut cost, mut at) = (0u32, u32::MAX, (0u64, u64::MAX), 1);
            loop {
                match args.get(at).map(String::as_str) {
                    Some("--frames") => {
                        from = arg(at + 1)?.parse().map_err(|_| "bad frame")?;
                        to = arg(at + 2)?.parse().map_err(|_| "bad frame")?;
                        at += 3;
                    }
                    Some("--cost") => {
                        cost = (arg(at + 1)?.parse().map_err(|_| "bad cost")?, arg(at + 2)?.parse().map_err(|_| "bad cost")?);
                        at += 3;
                    }
                    _ => break,
                }
            }
            for p in &args[at..] {
                perf(p, from, to, cost, true)?;
            }
            Ok(true)
        }
        "splits" => {
            for p in &args[1..] {
                splits(p)?;
            }
            Ok(true)
        }
        "perfcmp" => {
            perfcmp(arg(1)?, arg(2)?)?;
            Ok(true)
        }
        other => Err(format!("unknown command {other}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("gate-lock: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_do_not_change_timing_units() {
        let route = "# gate-lock: ticks\n[[step]]\nhold = 150 # >=40 updates\nwait = 7# no space\n\
                     [[step]]\ntimeout = 3 # bound\n[[step.assert]]\nwindow = 2 # coverage\n\
                     # gate-lock: vblanks\n[[step]]\nhold = 150 # wall time\n";
        let out = expand(route, 20).unwrap();
        assert!(out.contains("hold = 3000 # >=40 updates\nwait = 140# no space"));
        assert!(out.contains("timeout = 60 # bound\n[[step.assert]]\nwindow = 40 # coverage"));
        assert!(out.ends_with("hold = 150 # wall time\n"));
        assert_eq!(migrate("  hold = 150 # >=40 updates\n", 1), "# gate-lock: ticks\n  hold = 50 # >=40 updates\n");
    }

    #[test]
    fn steering_can_follow_the_input_clock() {
        let route = "# gate-lock: ticks\n[[step]]\n# gate-lock: fixed-only\nlstick = [1,2]\nhold = 3\n[[step]]\n# gate-lock: polls-only\nlstick = [3,4]\nhold = 6\n[[step]]\ncheckpoint = 'both'\n";
        let fixed = expand(route, 20).unwrap();
        let polls = expand_with_sync(route, 20, true).unwrap();
        assert!(fixed.contains("[1,2]\nhold = 60") && !fixed.contains("[3,4]"));
        assert!(polls.contains("[3,4]\nhold = 6") && !polls.contains("[1,2]"));
        for text in [fixed, polls] {
            assert_eq!(text.matches("[[step]]").count(), 2);
            assert!(text.contains("checkpoint = 'both'"));
        }
    }

    #[test]
    fn clock_selection_cannot_remove_checks() {
        let error = expand("# gate-lock: ticks\n[[step]]\n# gate-lock: polls-only\nlstick = [3,4]\n[[step.assert]]\nkind = 'ram'\n", 20).unwrap_err();
        assert!(error.contains("plain tick input"));
    }

    #[test]
    fn polls_preserve_wall_time_and_scale_only_tick_deadlines() {
        let route = r#"[[step]]
wait = 120
# gate-lock: ticks nested
[[step]]
until = { kind = "ram", sym = "A", op = "zero" }
max_iter = 2
timeout = 30
[[step.body]]
press = ["cross"]
[[step.body]]
wait_until = { kind = "expr", expr = "u8(A) == 2" }
timeout = 15 # observe
[[step]]
sync = "frame"
wait = 9
[[step]]
press = ["l1"]
checkpoint = "snapshot"
[[step.assert]]
kind = "presenting"
window = 40
[[step]]
wait_until = { kind = "pixels" }
timeout = 2
# gate-lock: vblanks
[[step]]
wait = 90
"#;
        let out = expand_with_sync(route, 20, true).unwrap();
        assert_eq!(out.matches("sync = \"poll\"").count(), 2);
        for want in ["wait = 120", "timeout = 600", "hold = 1", "timeout = 300 # observe",
                     "wait = 9", "window = 40", "timeout = 40", "wait = 90"] {
            assert!(out.contains(want), "{want} missing in {out}");
        }
        assert!(out.contains("hold = 1\n[[step.assert]]"));
    }

    /// The timing keys of a loop's inline steps and of a named block's steps are ticks too, not only those of top-level steps.
    #[test]
    fn nested_steps_are_expanded() {
        let route = "# gate-lock: ticks nested\n[[step]]\nuntil = { kind = \"ram\", sym = \"A\", op = \"eq\", value = 0 }\nmax_iter = 3\ntimeout = 10\n\
                     [[step.body]]\nlstick = [1, 2]\nhold = 2\nwait = 1\n[[step.body]]\nwhen = { kind = \"ram\", sym = \"A\", op = \"ne\", value = 0 }\n\
                     [[step.body.body]]\npress = [\"cross\"]\n\n[[block]]\nname = \"b\"\n[[block.step]]\nwait = 4\n";
        let out = expand(route, 20).unwrap();
        for want in ["timeout = 200", "hold = 40", "wait = 20", "press = [\"cross\"]\n\nhold = 20", "wait = 80", "max_iter = 3"] {
            assert!(out.contains(want), "{want} missing in\n{out}");
        }
        assert!(is_step_header("  [[step.body]]") && is_step_header("[[block.step.body]]") && !is_step_header("[[step.assert]]") && !is_step_header("[[block]]"));
    }

    #[test]
    fn seek_loop_matches_both_input_clocks() {
        let head = "# gate-lock: ticks nested\n[[step]]\nmax_iter = 3\ntimeout = 20\n";
        for (mode, n) in [("run", 32), ("walk", 16)] {
            let short = format!("{head}seek_body = \"-12 72 {mode} cross\"\n");
            let mut full = head.to_string();
            seek::body(&mut full, -12, 72, mode == "walk", &["cross".into()]);
            assert_eq!(full.matches("lstick = ").count(), n);
            for polls in [false, true] {
                assert_eq!(expand_with_sync(&short, 20, polls).unwrap(), expand_with_sync(&full, 20, polls).unwrap());
            }
        }
        for bad in ["0 0", "x 0 run", "0 1 jump", "0 0 walk \""] {
            assert!(expand_seeks(&format!("seek_body = \"{bad}\"")).is_err());
        }
    }

    #[test]
    fn an_include_line_is_replaced_by_the_file() {
        let dir = std::env::temp_dir().join(format!("gate-lock-include-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("part.toml"), "[[step]]\nlabel = \"shared\"\nwait = 3\n").unwrap();
        let route = dir.join("route.toml");
        let text = "name = \"r\"\n# gate-lock: include part.toml\n[[step]]\nwait = 1\n";
        let out = includes(text, &route).unwrap();
        assert_eq!(out, "name = \"r\"\n# gate-lock: included part.toml\n[[step]]\nlabel = \"shared\"\nwait = 3\n[[step]]\nwait = 1\n");
        std::fs::write(dir.join("nested.toml"), "# gate-lock: include part.toml\n").unwrap();
        assert!(includes("# gate-lock: include nested.toml\n", &route).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
