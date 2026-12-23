//! pad-tape: turn the `PD` lines of a `padlog` run into a poll-bound input tape (`PXITAPE2`).
//!
//! ```text
//! pad-tape <gate.log> <out.pxtape> [start-poll]   sample N = the N-th `PD` line (hex buttons, hex rx|ry<<8|lx<<16|ly<<24)
//!
//! `start-poll` is the front end's port-1 poll count at the recorded run's first logged poll: the run polls the pad
//! through `psx_pad` calls that are not logged (the analog-mode handshake), and the front end counts those too.
//! ```
//!
//! The front end's `--input-tape` feeds poll N the Nth sample, so the replay reads exactly the pad the recorded
//! run read, whatever the build's speed. Layout (emulator-core `input_tape`): `PXITAPE2`, u32 count, u32 start
//! poll (0), then 6 bytes a sample: u16 buttons (little endian), right x, right y, left x, left y.

use std::process::ExitCode;

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (log, out, start) = match args.as_slice() {
        [log, out] => (log, out, 0u32),
        [log, out, start] => (log, out, start.parse().map_err(|_| "bad start poll")?),
        _ => return Err("usage: pad-tape <gate.log> <out.pxtape> [start-poll]".into()),
    };
    let text = std::fs::read_to_string(log).map_err(|e| format!("{log}: {e}"))?;
    let mut samples: Vec<u8> = Vec::new();
    let mut count = 0u32;
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("PD ") else { continue };
        let mut it = rest.split_whitespace().map(|w| u32::from_str_radix(w, 16));
        let (Some(Ok(buttons)), Some(Ok(sticks))) = (it.next(), it.next()) else { continue };
        samples.extend_from_slice(&(buttons as u16).to_le_bytes());
        samples.extend_from_slice(&sticks.to_le_bytes());
        count += 1;
    }
    if count == 0 {
        return Err(format!("{log}: no PD lines (not a padlog build?)"));
    }
    let mut bytes = Vec::with_capacity(16 + samples.len());
    bytes.extend_from_slice(b"PXITAPE2");
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&start.to_le_bytes());
    bytes.extend_from_slice(&samples);
    std::fs::write(out, bytes).map_err(|e| format!("{out}: {e}"))?;
    println!("{count} polls from poll {start} -> {out}");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pad-tape: {e}");
            ExitCode::FAILURE
        }
    }
}
