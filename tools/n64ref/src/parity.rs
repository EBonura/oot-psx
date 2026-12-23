//! Title-intro parity capture against the N64 oracle:
//!
//!   1. build a diagnostic PS1 disc with title-sync + telemetry,
//!   2. run PSoXide headless until a requested title cutscene frame,
//!   3. capture the matching N64 emulator frame,
//!   4. produce compare panels and metrics.
//!
//! PSoXide's `--guest-visual-frames` counter is global render time, not the title
//! cutscene frame, so each requested frame is calibrated by parsing the guest
//! `CSDBG f=...` log, nudging the stop target, and retrying.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// N64 emulator frame = title cutscene frame + this.
const N64_FRAME_OFFSET: i64 = 235;

struct Args {
    frames: String,
    outdir: PathBuf,
    steps: i64,
    features: String,
    no_build: bool,
    no_n64: bool,
    initial_offset: i64,
    max_retries: i64,
    repo: PathBuf,
}

struct CaptureResult {
    requested_cs: i64,
    actual_cs: i64,
    visual_frames: i64,
    retries: i64,
    exact: bool,
    capped: bool,
    psx_image: PathBuf,
    psx_log: PathBuf,
    n64_frame: i64,
    n64_image: Option<PathBuf>,
    compare_image: Option<PathBuf>,
    ssim: Option<f64>,
    mse: Option<f64>,
}

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1)
}

fn usage() -> ! {
    eprintln!(
        "usage: n64ref title-parity FRAMES [--outdir DIR] [--steps N] [--features F] [--no-build] [--no-n64]\n\
         \x20                              [--initial-offset N] [--max-retries N] [--repo DIR]\n\
         FRAMES is comma-separated title cutscene frames, e.g. 150,162,265."
    );
    std::process::exit(2)
}

fn parse_int(flag: &str, v: &str) -> i64 {
    v.trim().parse().unwrap_or_else(|_| die(&format!("{flag}: not an integer: {v}")))
}

fn parse_args(argv: &[String]) -> Args {
    let mut frames = None;
    let mut a = Args {
        frames: String::new(),
        outdir: PathBuf::from("/tmp/oot-title-parity"),
        steps: 4_000_000_000,
        features: "titlesync emulator-telemetry".to_string(),
        no_build: false,
        no_n64: false,
        initial_offset: 0,
        max_retries: 5,
        repo: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    let mut i = 0;
    let val = |i: &mut usize| -> String {
        *i += 1;
        argv.get(*i).cloned().unwrap_or_else(|| usage())
    };
    while i < argv.len() {
        let s = argv[i].as_str();
        match s {
            "--outdir" => a.outdir = PathBuf::from(val(&mut i)),
            "--steps" => a.steps = parse_int("--steps", &val(&mut i)),
            "--features" => a.features = val(&mut i),
            "--no-build" => a.no_build = true,
            "--no-n64" => a.no_n64 = true,
            "--initial-offset" => a.initial_offset = parse_int("--initial-offset", &val(&mut i)),
            "--max-retries" => a.max_retries = parse_int("--max-retries", &val(&mut i)),
            "--repo" => a.repo = PathBuf::from(val(&mut i)),
            _ if s.starts_with("--") => usage(),
            _ if frames.is_none() => frames = Some(s.to_string()),
            _ => usage(),
        }
        i += 1;
    }
    a.frames = frames.unwrap_or_else(|| usage());
    a
}

fn parse_frame_list(raw: &str) -> Vec<i64> {
    let frames: Vec<i64> = raw
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().unwrap_or_else(|_| die(&format!("bad frame number: {p}"))))
        .collect();
    if frames.is_empty() {
        die("no frames requested");
    }
    frames
}

fn tail_text(path: &Path) -> String {
    let t = String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).into_owned();
    let n = t.chars().count();
    t.chars().skip(n.saturating_sub(4000)).collect()
}

/// Run a command to completion. stdout/stderr go to the given files, or are
/// captured (and returned) when no file is given. A non-zero exit dies with the
/// tails of the log files.
fn run_checked(cmd: &[String], cwd: &Path, stdout_path: Option<&Path>, stderr_path: Option<&Path>) -> Vec<u8> {
    let file = |p: &Path| fs::File::create(p).unwrap_or_else(|e| die(&format!("{}: {e}", p.display())));
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]).current_dir(cwd);
    c.stdout(stdout_path.map_or_else(Stdio::piped, |p| Stdio::from(file(p))));
    c.stderr(stderr_path.map_or_else(Stdio::piped, |p| Stdio::from(file(p))));
    let out = c.output().unwrap_or_else(|e| die(&format!("{}: {e}", cmd[0])));
    if !out.status.success() {
        let mut tail = String::new();
        for p in [stderr_path, stdout_path].into_iter().flatten() {
            if p.exists() {
                tail += &format!("\n--- tail {} ---\n{}", p.display(), tail_text(p));
            }
        }
        die(&format!("command failed ({}): {}{tail}", out.status.code().unwrap_or(-1), cmd.join(" ")));
    }
    out.stdout
}

fn build_disc(repo: &Path, features: &str) {
    let mut cmd = vec!["make".to_string(), "disc".to_string()];
    if !features.trim().is_empty() {
        cmd.push(format!("FEATURES={features}"));
    }
    run_checked(&cmd, repo, None, None);
}

/// Digits following the last occurrence of `key` (where `key` must start at a
/// word boundary if `boundary`), as a number.
fn find_numbers(text: &str, key: &str, boundary: bool) -> Vec<i64> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(p) = text[from..].find(key) {
        let at = from + p;
        from = at + 1;
        if boundary && at > 0 && (b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_') {
            continue;
        }
        let d = &text[at + key.len()..];
        let n = d.bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 {
            if let Ok(v) = d[..n].parse() {
                out.push(v);
            }
        }
    }
    out
}

fn parse_last_csdbg(log: &Path) -> Option<i64> {
    let text = String::from_utf8_lossy(&fs::read(log).unwrap_or_default()).into_owned();
    find_numbers(&text, "CSDBG f=", false).last().copied()
}

fn hit_visual_stop(stdout_path: &Path) -> bool {
    if !stdout_path.exists() {
        return false;
    }
    let text = String::from_utf8_lossy(&fs::read(stdout_path).unwrap_or_default()).into_owned();
    !find_numbers(&text, "stopped-at=", true).is_empty()
}

fn frontend() -> String {
    std::env::var("PSX_FRONTEND").unwrap_or_else(|_| {
        format!("{}/Desktop/repos/PSoXide-emulator/target/release/frontend", std::env::var("HOME").unwrap_or_default())
    })
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn psoxide_capture(
    repo: &Path,
    outdir: &Path,
    requested_cs: i64,
    initial_visual_frames: i64,
    max_retries: i64,
    steps: i64,
) -> (CaptureResult, i64) {
    let cue = repo.join("dist").join("oot-psx.cue");
    if !cue.exists() {
        die(&format!("missing disc image: {}", cue.display()));
    }
    // (error, actual_cs, visual_frames, capped, image, log)
    let mut best: Option<(i64, i64, i64, bool, PathBuf, PathBuf)> = None;
    let mut visual_frames = initial_visual_frames.max(1);
    for attempt in 1..=max_retries {
        let stem = format!("cs{requested_cs:04}-try{attempt}");
        let psx_image = outdir.join(format!("psx-{stem}.ppm"));
        let psx_log = outdir.join(format!("psx-{stem}.log"));
        let psx_stdout = outdir.join(format!("psx-{stem}.stdout"));
        // The emulator lives in its own repo (EBonura/PSoXide-emulator, build
        // `cargo build -p frontend --release` there); PSX_FRONTEND overrides.
        let cmd: Vec<String> = [
            frontend(),
            "launch".into(),
            "--path".into(),
            path_str(&cue),
            "--guest-visual-frames".into(),
            visual_frames.to_string(),
            "--steps".into(),
            steps.to_string(),
            "--dump-display".into(),
            path_str(&psx_image),
            "--guest-debug-log".into(),
        ]
        .to_vec();
        run_checked(&cmd, repo, Some(&psx_stdout), Some(&psx_log));
        let actual_cs = parse_last_csdbg(&psx_log).unwrap_or_else(|| die(&format!("no CSDBG lines found in {}", psx_log.display())));
        let capped = !hit_visual_stop(&psx_stdout);
        let error = (requested_cs - actual_cs).abs();
        if best.as_ref().is_none_or(|b| error < b.0) {
            best = Some((error, actual_cs, visual_frames, capped, psx_image.clone(), psx_log.clone()));
        }
        if actual_cs == requested_cs {
            return (
                CaptureResult {
                    requested_cs,
                    actual_cs,
                    visual_frames,
                    retries: attempt - 1,
                    exact: true,
                    capped,
                    psx_image,
                    psx_log,
                    n64_frame: actual_cs + N64_FRAME_OFFSET,
                    n64_image: None,
                    compare_image: None,
                    ssim: None,
                    mse: None,
                },
                visual_frames - requested_cs,
            );
        }
        // If PSoXide hit the CPU-step ceiling before the visual-frame stop, keep
        // the same stop target and let the user raise --steps. Retargeting from a
        // capped frame can "correct" toward the wrong thing.
        if !capped {
            visual_frames = (visual_frames + (requested_cs - actual_cs)).max(1);
        }
    }
    let (_, actual_cs, visual_frames, capped, psx_image, psx_log) = best.unwrap_or_else(|| die("--max-retries must be at least 1"));
    (
        CaptureResult {
            requested_cs,
            actual_cs,
            visual_frames,
            retries: max_retries,
            exact: false,
            capped,
            psx_image,
            psx_log,
            n64_frame: actual_cs + N64_FRAME_OFFSET,
            n64_image: None,
            compare_image: None,
            ssim: None,
            mse: None,
        },
        visual_frames - actual_cs,
    )
}

fn capture_n64(repo: &Path, outdir: &Path, n64_frame: i64) -> PathBuf {
    let dir = outdir.join("n64").join(n64_frame.to_string());
    fs::create_dir_all(&dir).unwrap_or_else(|e| die(&format!("{}: {e}", dir.display())));
    let cmd = vec![path_str(&repo.join("tools").join("n64ref").join("capture.sh")), n64_frame.to_string(), path_str(&dir)];
    run_checked(&cmd, repo, None, None);
    let image = dir.join(format!("n64-{n64_frame}.png"));
    if !image.exists() {
        let log = dir.join("capture.log");
        let detail = if log.exists() { format!("\n{}", tail_text(&log)) } else { String::new() };
        die(&format!("N64 capture did not produce {}{detail}", image.display()));
    }
    image
}

/// `<key>\s*=\s*<digits and dots>` after `label`.
fn parse_metric(text: &str, label: &str) -> Option<f64> {
    let rest = &text[text.find(label)? + label.len()..];
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let n = rest.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.').count();
    rest[..n].parse().ok()
}

fn warpcheck_bin(repo: &Path) -> PathBuf {
    std::env::var_os("WARPCHECK").map(PathBuf::from).unwrap_or_else(|| repo.join("tools/warpcheck/target/release/warpcheck"))
}

fn compare_images(repo: &Path, n64: &Path, psx: &Path, out: &Path) -> (f64, f64) {
    let cmd = vec![path_str(&warpcheck_bin(repo)), "compare".to_string(), path_str(n64), path_str(psx), path_str(out)];
    let o = Command::new(&cmd[0])
        .args(&cmd[1..])
        .current_dir(repo)
        .output()
        .unwrap_or_else(|e| die(&format!("{}: {e}", cmd[0])));
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    if !o.status.success() {
        die(&format!("compare failed ({}):\n{}\n{stdout}", o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr)));
    }
    match (parse_metric(&stdout, "SSIM(luma)"), parse_metric(&stdout, "MSE(rgb)")) {
        (Some(s), Some(m)) => (s, m),
        _ => die(&format!("could not parse compare metrics:\n{stdout}")),
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn write_csv(outdir: &Path, rows: &[CaptureResult]) {
    let mut out = String::new();
    let head = [
        "requested_cs",
        "actual_cs",
        "exact",
        "capped",
        "visual_frames",
        "retries",
        "n64_frame",
        "ssim_luma",
        "mse_rgb",
        "psx_image",
        "n64_image",
        "compare_image",
        "psx_log",
    ];
    out += &head.join(",");
    out += "\r\n";
    let opt_path = |p: &Option<PathBuf>| p.as_ref().map_or(String::new(), |p| path_str(p));
    for r in rows {
        let f = [
            r.requested_cs.to_string(),
            r.actual_cs.to_string(),
            (r.exact as i32).to_string(),
            (r.capped as i32).to_string(),
            r.visual_frames.to_string(),
            r.retries.to_string(),
            r.n64_frame.to_string(),
            r.ssim.map_or(String::new(), |v| format!("{v:.4}")),
            r.mse.map_or(String::new(), |v| format!("{v:.4}")),
            path_str(&r.psx_image),
            opt_path(&r.n64_image),
            opt_path(&r.compare_image),
            path_str(&r.psx_log),
        ];
        out += &f.iter().map(|s| csv_field(s)).collect::<Vec<_>>().join(",");
        out += "\r\n";
    }
    let p = outdir.join("summary.csv");
    fs::write(&p, out).unwrap_or_else(|e| die(&format!("{}: {e}", p.display())));
}

fn now_iso() -> String {
    Command::new("date")
        .arg("+%Y-%m-%dT%H:%M:%S")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn write_markdown(outdir: &Path, rows: &[CaptureResult], a: &Args) {
    let mut lines: Vec<String> = vec![
        "# Title Parity Capture".into(),
        String::new(),
        format!("- generated: {}", now_iso()),
        format!("- requested frames: `{}`", a.frames),
        format!("- features: `{}`", a.features),
        format!("- steps: `{}`", a.steps),
        String::new(),
        "| requested CS | actual CS | capped | N64 frame | SSIM | MSE | compare |".into(),
        "| ---: | ---: | ---: | ---: | ---: | ---: | --- |".into(),
    ];
    for r in rows {
        let exact = if r.exact { "" } else { " (nearest)" };
        let compare = r.compare_image.as_ref().map_or(String::new(), |p| path_str(p));
        let ssim = r.ssim.map_or(String::new(), |v| format!("{v:.4}"));
        let mse = r.mse.map_or(String::new(), |v| format!("{v:.4}"));
        lines.push(format!(
            "| {} | {}{exact} | {} | {} | {ssim} | {mse} | `{compare}` |",
            r.requested_cs, r.actual_cs, r.capped as i32, r.n64_frame
        ));
    }
    lines.push(String::new());
    let contact = outdir.join("contact.png");
    if contact.exists() {
        lines.push(format!("Contact sheet: `{}`", contact.display()));
        lines.push(String::new());
    }
    let p = outdir.join("summary.md");
    fs::write(&p, lines.join("\n")).unwrap_or_else(|e| die(&format!("{}: {e}", p.display())));
}

/// One labelled column of the compare panels, via `warpcheck sheet`. Skipped
/// when warpcheck is not built (the sheet is a convenience, like the old
/// optional image library).
fn write_contact_sheet(repo: &Path, outdir: &Path, rows: &[CaptureResult]) {
    let cells: Vec<String> = rows
        .iter()
        .filter_map(|r| r.compare_image.as_ref().map(|c| format!("CS {} / N64 {}={}", r.actual_cs, r.n64_frame, c.display())))
        .collect();
    let bin = warpcheck_bin(repo);
    if cells.is_empty() || !bin.exists() {
        return;
    }
    let mut cmd = Command::new(bin);
    cmd.args(["sheet", &path_str(&outdir.join("contact.png")), "1", "1"]).args(&cells);
    let _ = cmd.output();
}

pub fn main(argv: &[String]) -> i32 {
    let a = parse_args(argv);
    let repo = fs::canonicalize(&a.repo).unwrap_or_else(|_| a.repo.clone());
    fs::create_dir_all(&a.outdir).unwrap_or_else(|e| die(&format!("{}: {e}", a.outdir.display())));
    let outdir = fs::canonicalize(&a.outdir).unwrap_or_else(|e| die(&format!("{}: {e}", a.outdir.display())));
    let frames = parse_frame_list(&a.frames);

    if !a.no_build {
        println!("building diagnostic disc: FEATURES={}", a.features);
        build_disc(&repo, &a.features);
    }

    let mut rows: Vec<CaptureResult> = Vec::new();
    let mut offset = a.initial_offset;
    for requested_cs in frames {
        println!("capturing PS1 title CS {requested_cs} (initial visual offset {offset})");
        let (mut row, next) = psoxide_capture(&repo, &outdir, requested_cs, requested_cs + offset, a.max_retries, a.steps);
        offset = next;
        if row.exact {
            println!("  PS1 exact at visual frame {} after {} retries", row.visual_frames, row.retries);
        } else {
            let capped = if row.capped { " (step cap hit)" } else { "" };
            println!(
                "  PS1 nearest: requested CS {}, captured CS {} at visual frame {}{capped}",
                row.requested_cs, row.actual_cs, row.visual_frames
            );
        }
        if !a.no_n64 {
            println!("  capturing N64 frame {}", row.n64_frame);
            let img = capture_n64(&repo, &outdir, row.n64_frame);
            let cmp = outdir.join(format!("compare-cs{:04}.png", row.actual_cs));
            let (ssim, mse) = compare_images(&repo, &img, &row.psx_image, &cmp);
            row.n64_image = Some(img);
            row.compare_image = Some(cmp);
            row.ssim = Some(ssim);
            row.mse = Some(mse);
            println!("  compare: SSIM {ssim:.4}, MSE {mse:.4}");
        }
        rows.push(row);
    }

    write_csv(&outdir, &rows);
    write_contact_sheet(&repo, &outdir, &rows);
    write_markdown(&outdir, &rows, &a);
    println!("wrote {}", outdir.join("summary.csv").display());
    println!("wrote {}", outdir.join("summary.md").display());
    let contact = outdir.join("contact.png");
    if contact.exists() {
        println!("wrote {}", contact.display());
    }
    0
}
