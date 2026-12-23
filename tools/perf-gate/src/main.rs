//! Spawn-window frame rate gate.
//!
//! Reads the emulator's `--route-log` CSV (one row per route tick, `display_start_changed` = a
//! framebuffer flip) of a fixed cold New Game route, finds where gameplay starts (the first route
//! tick at which the watched gameplay tick counter has started; without one, the end of the last
//! stretch of at least `GAP` ticks without a flip, the wake-up load) and measures the flip rate over
//! the next `WINDOW` ticks, after `SETTLE` ticks. The result is compared with the
//! committed baseline, and the run fails when it is more than 5% slower.
//!
//! The route log also carries a watched RAM word (`--route-watch-u32`, the gameplay tick counter
//! `OOT_GATE_STATE+8`), so the gate reports and checks the real-time game speed too: simulation
//! ticks per second, which catch-up keeps at 20 while the picture slows down.
//!
//!   perf-gate <route.csv> <baseline.txt>            compare, exit 1 on a >5% drop in either number
//!   perf-gate <route.csv> <baseline.txt> --update   rewrite the baseline from this run

use std::process::exit;

/// A flip-free stretch this long is a load, not a slow frame.
const GAP: u32 = 300;
/// Ticks after gameplay starts before the window opens (camera and Navi settle).
const SETTLE: u32 = 300;
/// Window length in 60 Hz ticks.
const WINDOW: u32 = 3000;
/// Allowed slowdown against the baseline.
const TOLERANCE: f64 = 0.05;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: perf-gate <route.csv> <baseline.txt> [--update]");
        exit(2);
    }
    let text = std::fs::read_to_string(&args[1]).unwrap_or_else(|e| die(&format!("{}: {e}", args[1])));
    let flips = flip_ticks(&text);
    let (start, fps) = measure(&flips, gameplay_start(&text)).unwrap_or_else(|| die("no spawn window found in the route log"));
    let ticks = sim_ticks_per_second(&text, start);
    println!(
        "spawn window starts at route tick {start}; {fps:.3} presented frames per second ({:.2} vblanks per frame)",
        60.0 / fps
    );
    // Integers for psoxide-test's host metric (it reads the first integer after `key=`).
    println!("fps_x1000={}", (fps * 1000.0).round() as u64);
    if let Some(t) = ticks {
        println!("ticks_x100={}", (t * 100.0).round() as u64);
    }
    match ticks {
        Some(t) => println!("{t:.2} simulation ticks per second ({:.2} per presented frame)", t / fps),
        None => println!("no watched tick counter in the log; game speed not checked"),
    }
    if args.iter().any(|a| a == "--update") {
        let body = match ticks {
            Some(t) => format!("fps {fps:.3}\nticks {t:.2}\n"),
            None => format!("fps {fps:.3}\n"),
        };
        std::fs::write(&args[2], body).unwrap_or_else(|e| die(&format!("{}: {e}", args[2])));
        println!("baseline written to {}", args[2]);
        return;
    }
    let baseline = std::fs::read_to_string(&args[2]).unwrap_or_else(|e| die(&format!("{}: {e}", args[2])));
    let value = |key: &str| -> Option<f64> {
        baseline.lines().find_map(|l| l.trim().strip_prefix(key).and_then(|v| v.trim().parse().ok()))
    };
    let base_fps = value("fps").unwrap_or_else(|| die("baseline has no fps line"));
    let mut failed = false;
    let change = (fps - base_fps) / base_fps;
    println!("baseline {base_fps:.3} fps; change {:+.1}%", change * 100.0);
    if change < -TOLERANCE {
        eprintln!("FAIL: spawn frame rate dropped {:.1}% (limit {:.0}%)", -change * 100.0, TOLERANCE * 100.0);
        failed = true;
    }
    if let (Some(now), Some(base)) = (ticks, value("ticks")) {
        let change = (now - base) / base;
        println!("baseline {base:.2} ticks/s; change {:+.1}%", change * 100.0);
        if change < -TOLERANCE {
            eprintln!("FAIL: game speed dropped {:.1}% (limit {:.0}%)", -change * 100.0, TOLERANCE * 100.0);
            failed = true;
        }
    }
    if failed {
        exit(1);
    }
    println!("PASS");
}

/// Simulation ticks per second over the window, from the first watched RAM column of the log
/// (a free-running u32 that rises once per gameplay tick).
fn sim_ticks_per_second(csv: &str, start: u32) -> Option<f64> {
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next()?.split(',').collect();
    let tick = header.iter().position(|h| *h == "route_tick")?;
    let watch = header.iter().position(|h| h.starts_with("ram_"))?;
    let (mut first, mut last) = (None, None);
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        let (Some(t), Some(w)) = (cells.get(tick).and_then(|v| v.parse::<u32>().ok()), cells.get(watch)) else { continue };
        let w = w.parse().ok().or_else(|| u32::from_str_radix(w.trim_start_matches("0x"), 16).ok())?;
        if t >= start && first.is_none() {
            first = Some((t, w));
        }
        if t < start + WINDOW {
            last = Some((t, w));
        }
    }
    let ((t0, w0), (t1, w1)) = (first?, last?);
    (t1 > t0).then(|| w1.wrapping_sub(w0) as f64 * 60.0 / (t1 - t0) as f64)
}

fn die(message: &str) -> ! {
    eprintln!("perf-gate: {message}");
    exit(2);
}

/// Route ticks at which the display start changed.
fn flip_ticks(csv: &str) -> Vec<u32> {
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().unwrap_or("").split(',').collect();
    let tick = header.iter().position(|h| *h == "route_tick").unwrap_or_else(|| die("no route_tick column"));
    let flip = header
        .iter()
        .position(|h| *h == "display_start_changed")
        .unwrap_or_else(|| die("no display_start_changed column"));
    lines
        .filter_map(|line| {
            let cells: Vec<&str> = line.split(',').collect();
            (cells.get(flip) == Some(&"1")).then(|| cells[tick].parse().ok()).flatten()
        })
        .collect()
}

/// The first route tick at which the watched gameplay tick counter is running (non-zero and below a value no early RAM word
/// takes), or `None` without a watched column.
fn gameplay_start(csv: &str) -> Option<u32> {
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next()?.split(',').collect();
    let tick = header.iter().position(|h| *h == "route_tick")?;
    let watch = header.iter().position(|h| h.starts_with("ram_"))?;
    lines.find_map(|line| {
        let cells: Vec<&str> = line.split(',').collect();
        let t: u32 = cells.get(tick)?.parse().ok()?;
        let w: u32 = cells.get(watch)?.parse().ok()?;
        (w != 0 && w < 0x0100_0000).then_some(t)
    })
}

/// `(window start tick, frames per second)` of the window after gameplay starts (`gameplay`, else the last load gap). Loads
/// shorter than `GAP` no longer mark it, so the counter's start does when the log has it.
fn measure(flips: &[u32], gameplay: Option<u32>) -> Option<(u32, f64)> {
    let gameplay = match gameplay {
        Some(t) => t,
        None => flips.windows(2).rev().find(|w| w[1] - w[0] >= GAP).map(|w| w[1])?,
    };
    let start = gameplay + SETTLE;
    let count = flips.iter().filter(|&&t| t >= start && t < start + WINDOW).count();
    if flips.last().copied()? < start + WINDOW {
        return None; // the run ended inside the window
    }
    Some((start, count as f64 * 60.0 / WINDOW as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_follows_the_last_load_gap() {
        let mut flips: Vec<u32> = (0..100).map(|i| i * 3).collect();
        flips.extend((0..2000).map(|i| 1000 + i * 12)); // gameplay at 5 fps
        let (start, fps) = measure(&flips, None).unwrap();
        assert_eq!(start, 1300);
        assert!((fps - 5.0).abs() < 0.1, "{fps}");
    }

    #[test]
    fn the_tick_counter_marks_gameplay() {
        let flips: Vec<u32> = (0..2000).map(|i| 500 + i * 3).collect();
        let (start, _) = measure(&flips, Some(700)).unwrap();
        assert_eq!(start, 1000);
    }

    #[test]
    fn a_run_that_ends_early_is_rejected() {
        let flips: Vec<u32> = (0..50).map(|i| 1000 + i * 12).chain([100]).collect();
        let mut sorted = flips;
        sorted.sort();
        assert!(measure(&sorted, None).is_none());
    }
}
