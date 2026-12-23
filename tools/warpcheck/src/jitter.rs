//! Presentation-time jitter from a guest `JIT` log and the route log's display flips.
//!
//! The guest prints `JIT <kind> <tau>` once per frame it builds (`telemetry::jit`): `tau` is the
//! game time, in 1/16 vblank, that picture shows. The emulator stamps every guest log line with
//! the bus cycle count and writes a route row per vblank with a `display_start_changed` flag, so
//! each logged frame pairs with the first flip after it. In a perfectly paced loop `tau` equals
//! the flip time plus a constant (the picture of each flip is the game as it is at that flip).
//! Per run of one kind this fits `lag = flip - tau` against the flip time: the slope is the speed
//! error (a beat playing at 50% speed drifts by 0.5 vblank per vblank) and the residual is the
//! jitter, in milliseconds: how far each picture is from where a constant-speed game would be at
//! the moment it is shown. Camera pixels follow from the camera's speed: a camera panning at
//! v px/s moves its picture by v * jitter pixels off its ideal spot.

use std::collections::HashMap;

const VBLANK_MS: f64 = 1000.0 / 59.94;

struct Flip {
    tick: i64,
    cycles: i64,
}

pub struct Run {
    pub kind: String,
    pub frames: usize,
    pub seconds: f64,
    pub speed: f64,
    pub std_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub interval_mean: f64,
    pub interval_std: f64,
}

fn csv_rows(path: &str) -> (HashMap<String, usize>, Vec<Vec<i64>>) {
    let t = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut lines = t.lines();
    let head: HashMap<String, usize> =
        lines.next().unwrap().split(',').enumerate().map(|(i, c)| (c.to_string(), i)).collect();
    let rows = lines
        .filter_map(|l| {
            let fields: Vec<_> = l.split(',').collect();
            (fields.len() == head.len())
                .then(|| fields.into_iter().map(|v| v.parse().unwrap_or(0)).collect())
        })
        .collect();
    (head, rows)
}

fn flips(route: &str) -> Vec<Flip> {
    let (h, rows) = csv_rows(route);
    let (tk, bc, fl) = (h["route_tick"], h["bus_cycles"], h["display_start_changed"]);
    rows.iter().filter(|r| r[fl] > 0).map(|r| Flip { tick: r[tk], cycles: r[bc] }).collect()
}

/// `(kind, cycles, tau_q4)` of every `JIT` line.
fn jit_lines(log: &str) -> Vec<(String, i64, i64)> {
    let t = std::fs::read_to_string(log).unwrap_or_else(|e| panic!("{log}: {e}"));
    let mut v = Vec::new();
    for l in t.lines() {
        let Some(p) = l.find("] JIT ") else { continue };
        let Some(c) = l.find(" c").and_then(|i| l[i + 2..].split(']').next()?.parse::<i64>().ok()) else {
            continue;
        };
        let mut w = l[p + 6..].split_whitespace();
        let (Some(k), Some(tau)) = (w.next(), w.next().and_then(|s| s.parse::<i64>().ok())) else { continue };
        v.push((k.to_string(), c, tau));
    }
    v
}

pub fn analyse(log: &str, route: &str) -> Vec<Run> {
    let fl = flips(route);
    let jl = jit_lines(log);
    // Pair each logged frame with the first flip after its stamp.
    let mut pairs: Vec<(String, f64, f64)> = Vec::new(); // kind, flip tick, tau in vblanks
    let mut fi = 0usize;
    for (k, c, tau) in &jl {
        while fi < fl.len() && fl[fi].cycles <= *c {
            fi += 1;
        }
        if fi >= fl.len() {
            break;
        }
        pairs.push((k.clone(), fl[fi].tick as f64, *tau as f64 / 16.0));
        fi += 1; // one flip per logged frame
    }
    if std::env::var("JIT_DUMP").is_ok() {
        for p in &pairs {
            println!("{} flip {} tau {:.2} lag {:.2}", p.0, p.1, p.2, p.1 - p.2);
        }
    }
    if pairs.is_empty() {
        return Vec::new();
    }
    // Runs: same kind, flips no more than 60 vblanks apart. A backward timestamp
    // inside a beat stays in its run so it cannot disappear into two good fits.
    let mut runs = Vec::new();
    let mut start = 0usize;
    for i in 1..=pairs.len() {
        let split = i == pairs.len()
            || pairs[i].0 != pairs[i - 1].0
            || pairs[i].1 - pairs[i - 1].1 > 60.0;
        if split {
            if i - start >= 8 {
                runs.push(fit(&pairs[start..i]));
            }
            start = i;
        }
    }
    runs
}

fn fit(p: &[(String, f64, f64)]) -> Run {
    let n = p.len() as f64;
    let lag: Vec<(f64, f64)> = p.iter().map(|q| (q.1, q.1 - q.2)).collect();
    let (mx, my) = (lag.iter().map(|l| l.0).sum::<f64>() / n, lag.iter().map(|l| l.1).sum::<f64>() / n);
    let sxx: f64 = lag.iter().map(|l| (l.0 - mx).powi(2)).sum();
    let sxy: f64 = lag.iter().map(|l| (l.0 - mx) * (l.1 - my)).sum();
    let b = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    let mut res: Vec<f64> = lag.iter().map(|l| (l.1 - my - b * (l.0 - mx)).abs() * VBLANK_MS).collect();
    let std_ms = (res.iter().map(|r| r * r).sum::<f64>() / n).sqrt();
    res.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let iv: Vec<f64> = p.windows(2).map(|w| w[1].1 - w[0].1).collect();
    let im = iv.iter().sum::<f64>() / iv.len() as f64;
    Run {
        kind: p[0].0.clone(),
        frames: p.len(),
        seconds: (p[p.len() - 1].1 - p[0].1) / 59.94,
        speed: 1.0 - b,
        std_ms,
        p95_ms: res[((res.len() as f64 * 0.95) as usize).min(res.len() - 1)],
        max_ms: *res.last().unwrap(),
        interval_mean: im,
        interval_std: (iv.iter().map(|v| (v - im).powi(2)).sum::<f64>() / iv.len() as f64).sqrt(),
    }
}

/// `jitter LOG ROUTE.csv [MAX_STD_MS]`: print the table. A limit also checks that every New Game
/// beat was observed at normal speed, so a stalled or skipped scene cannot pass on low jitter.
pub fn run(args: &[String]) {
    let runs = analyse(&args[0], &args[1]);
    let jit = jit_lines(&args[0]);
    let rewinds = jit.windows(2).filter(|w| w[0].0 == w[1].0 && w[1].2 < w[0].2).count();
    let limit: Option<f64> = args.get(2).and_then(|s| s.parse().ok());
    println!("kind        frames  seconds  speed  interval(mean/std vbl)  jitter ms (std / p95 / max)");
    let mut worst = 0.0f64;
    let mut bad_speed = false;
    let mut bad_outlier = false;
    let mut seen = [false; 6];
    const BEATS: [&str; 6] = ["title", "sleep", "nightmare", "navi", "wake", "play"];
    for r in &runs {
        println!(
            "{:<10} {:>7} {:>8.1} {:>6.2}  {:>9.2} / {:<5.2}         {:>7.1} / {:>6.1} / {:>6.1}",
            r.kind, r.frames, r.seconds, r.speed, r.interval_mean, r.interval_std, r.std_ms, r.p95_ms, r.max_ms
        );
        if r.frames >= 30 {
            if let Some(i) = BEATS.iter().position(|&b| b == r.kind) {
                seen[i] = true;
                worst = worst.max(r.std_ms);
                bad_speed |= !(0.90..=1.10).contains(&r.speed);
                bad_outlier |= r.max_ms > 100.0;
            }
        }
    }
    println!("worst run jitter (std): {worst:.1} ms");
    if let Some(l) = limit {
        let missing: Vec<&str> = BEATS.iter().zip(seen).filter_map(|(&b, s)| (!s).then_some(b)).collect();
        if worst > l || bad_speed || bad_outlier || !missing.is_empty() || rewinds != 0 {
            println!("jitter: FAIL, worst {worst:.1} ms (limit {l:.1}), bad speed {bad_speed}, outlier >100 ms {bad_outlier}, rewinds {rewinds}, missing {missing:?}");
            std::process::exit(1);
        }
        println!("jitter: PASS (std <= {l:.1} ms, max <= 100 ms, speed 0.90..1.10, no same-beat rewinds, all six beats)");
    }
}

/// `predict LOG ROUTE.csv KIND`: how well simple predictors of the next flip interval would have
/// done on the logged frames of `KIND` (the standard deviation of their error, in vblanks).
pub fn predict(args: &[String]) {
    let fl = flips(&args[1]);
    let jl = jit_lines(&args[0]);
    let mut flip_t: Vec<f64> = Vec::new();
    let mut fi = 0usize;
    for (k, c, _) in &jl {
        while fi < fl.len() && fl[fi].cycles <= *c {
            fi += 1;
        }
        if fi >= fl.len() {
            break;
        }
        if *k == args[2] {
            flip_t.push(fl[fi].tick as f64);
        }
        fi += 1;
    }
    let iv: Vec<f64> = flip_t.windows(2).map(|w| w[1] - w[0]).collect();
    let score = |name: &str, f: &dyn Fn(&[f64]) -> f64| {
        let mut e = Vec::new();
        for i in 8..iv.len() {
            e.push(f(&iv[..i]) - iv[i]);
        }
        let n = e.len() as f64;
        let m = e.iter().sum::<f64>() / n;
        let sd = (e.iter().map(|x| (x - m).powi(2)).sum::<f64>() / n).sqrt();
        println!("{name:<12} bias {m:+.2}  std {sd:.2} vblanks");
    };
    score("last", &|h| *h.last().unwrap());
    score("avg2", &|h| h[h.len() - 2..].iter().sum::<f64>() / 2.0);
    score("avg4", &|h| h[h.len() - 4..].iter().sum::<f64>() / 4.0);
    score("avg8", &|h| h[h.len() - 8..].iter().sum::<f64>() / 8.0);
    score("median3", &|h| {
        let mut v = [h[h.len() - 1], h[h.len() - 2], h[h.len() - 3]];
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[1]
    });
    score("ewma.5", &|h| {
        let mut e = h[0];
        for x in h {
            e = 0.5 * e + 0.5 * x;
        }
        e
    });
    score("trend", &|h| {
        let n = h.len();
        (2.0 * h[n - 1] - h[n - 2]).max(1.0)
    });
    println!("intervals: n {}  mean {:.2}", iv.len(), iv.iter().sum::<f64>() / iv.len() as f64);
}
