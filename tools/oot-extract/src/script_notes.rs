//! The notes an effect's script plays on the cartridge, read statically from GENERAL_SFX, so the cook can refuse an effect that
//! comes out with fewer voices than its script has notes.
//!
//! The SDK's effects probe (`psx_seq_cook::sfx`) plays an effect through `psx_seq`, which keys no voice for a note on a
//! synthetic wave (`instr` 0x80 and up: the original's `gWaveSamples`) or on the sound list (`instr` 0x7E) of data that
//! [`crate::sfx_list`] did not patch. It reports nothing: NA_SE_SY_GET_RUPY shipped with one of its four notes. This walk counts
//! the notes by the instrument they play with, following the bank's `dyntbl` to the effect's channel, the channel's `ldlayer`s,
//! and each layer's calls, jumps and loops. Opcode lengths are the SDK's (`psx_seq_cook::n64::aseq`). A script that loops for
//! ever or branches on IO has no fixed count and is not checked ([`Notes::endless`]). A `legato` run keys one voice. The probe
//! also stops after [`PROBE_TICKS`]: a note that starts later is lost the same silent way, and is counted apart.

/// What a script's notes play with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    /// Notes on a sampled instrument or the drum list.
    pub sampled: u32,
    /// Notes on the sound list (`instr 0x7E`).
    pub sound_list: u32,
    /// Notes on a synthetic wave (`instr` 0x80 and up).
    pub synthetic: u32,
    /// The count is not fixed by the script: a layer or the channel jumps back to where it was (it plays until the game stops it)
    /// or branches on a value the game writes. The counts are then those of the path walked up to there.
    pub endless: bool,
    /// Notes that start after the SDK probe stops following the effect ([`PROBE_TICKS`]).
    pub late: u32,
}

/// The SDK effects probe follows a sound for 126 audio updates (`psx_seq_cook::sfx` FOLLOW, about 0.7 s); GENERAL_SFX's tempo 120
/// is 96 sequence ticks a second against 180 updates: 126 updates are 67 ticks.
pub const PROBE_TICKS: u32 = 67;

/// A compressed (one or two byte) value at `at`.
fn value(seq: &[u8], at: usize) -> Result<u32, String> {
    let b = u32::from(*seq.get(at).ok_or("short sequence")?);
    if b & 0x80 == 0 { Ok(b) } else { Ok(((b & 0x7f) << 8) | u32::from(*seq.get(at + 1).ok_or("short sequence")?)) }
}

impl Notes {
    pub fn total(&self) -> u32 {
        self.sampled + self.sound_list + self.synthetic
    }
}

fn s16(seq: &[u8], at: usize) -> Result<usize, String> {
    Ok(usize::from(u16::from_be_bytes([*seq.get(at).ok_or("short sequence")?, *seq.get(at + 1).ok_or("short sequence")?])))
}

/// Length of a compressed (one or two byte) argument at `at`.
fn compressed(seq: &[u8], at: usize) -> usize {
    if seq.get(at).is_some_and(|b| b & 0x80 != 0) { 2 } else { 1 }
}

/// The channel script of effect `id` (bank `id >> 12`, index `id & 0x3FF`): GENERAL_SFX's `ldchan` of the bank's first channel,
/// that handler's `dyntbl`, and the table's entry.
pub fn channel(seq: &[u8], channel: usize, id: u16) -> Result<usize, String> {
    // SEQ_0000: `ldchan n` for n in 0..16 from 0x000B, three bytes each.
    let at = 0x0b + 3 * channel;
    if seq.get(at) != Some(&(0x90 | channel as u8)) {
        return Err(format!("GENERAL_SFX has no ldchan {channel} at {at:#x}"));
    }
    let handler = s16(seq, at + 1)?;
    // The bank's table: the lowest `dyntbl` the handler reaches (the player bank picks its upper half with a second one).
    let mut table: Option<usize> = None;
    let mut work = vec![handler];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(mut pc) = work.pop() {
        while seen.insert(pc) {
            let op = *seq.get(pc).ok_or("bank handler runs off the sequence")?;
            pc += 1;
            match op {
                0xff => break,
                0xc2 => {
                    let t = s16(seq, pc)?;
                    table = Some(table.map_or(t, |m: usize| m.min(t)));
                    pc += 2;
                }
                0xfb => pc = s16(seq, pc)?,
                0xf4 => pc = (pc as isize + 1 + *seq.get(pc).ok_or("short rjump")? as i8 as isize) as usize,
                0xf5 | 0xf9 | 0xfa => {
                    work.push(s16(seq, pc)?);
                    pc += 2;
                }
                0xf2 | 0xf3 => {
                    work.push((pc as isize + 1 + *seq.get(pc).ok_or("short branch")? as i8 as isize) as usize);
                    pc += 1;
                }
                0xfc => pc += 2,
                0xfd => pc += compressed(seq, pc),
                0xf6..=0xf8 | 0xfe => pc += usize::from(op == 0xf8),
                0xb0..=0xef => pc += chan_args(op).ok_or_else(|| format!("bank handler opcode {op:#04x} at {:#x}", pc - 1))?,
                0x20..=0x2f | 0x78..=0x7f | 0x88..=0x8f => pc += 2,
                0x30..=0x4f => pc += 1,
                _ => {}
            }
        }
    }
    let table = table.ok_or_else(|| format!("bank handler at {handler:#x} reaches no dyntbl"))?;
    s16(seq, table + 2 * usize::from(id & 0x3ff))
}

/// The notes the channel script at `chan` plays, by instrument class.
pub fn notes(seq: &[u8], chan: usize) -> Result<Notes, String> {
    let mut out = Notes::default();
    let mut inst: Option<u8> = None;
    let mut pc = chan;
    let mut ret: Vec<usize> = Vec::new();
    let mut loops: Vec<(usize, u8)> = Vec::new();
    let mut jumped = std::collections::BTreeSet::new();
    let mut now = 0u32;
    for _ in 0..4096 {
        let op = *seq.get(pc).ok_or("channel runs off the sequence")?;
        pc += 1;
        match op {
            0xff => match ret.pop() {
                Some(back) => pc = back,
                None => return Ok(out),
            },
            // A channel's calls go to the sequence's shared routines (CHAN_0040, CHAN_0048: IO-driven filter and volume ramps), never
            // to layers: not followed.
            0xfc => pc += 2,
            0xfb | 0xf4 => {
                pc = if op == 0xfb { s16(seq, pc)? } else { (pc as isize + 1 + *seq.get(pc).ok_or("short rjump")? as i8 as isize) as usize };
                if !jumped.insert((pc, loops.clone())) {
                    out.endless = true;
                    return Ok(out);
                }
            }
            0xf8 => {
                let n = *seq.get(pc).ok_or("short loop")?;
                pc += 1;
                // `loop 0` repeats for ever.
                if n == 0 {
                    out.endless = true;
                }
                loops.push((pc, if n == 0 { 2 } else { n }));
            }
            0xf7 => {
                let (body, left) = loops.last_mut().ok_or("loopend without loop")?;
                *left -= 1;
                if *left > 0 {
                    pc = *body;
                } else {
                    loops.pop();
                }
            }
            // A branch on the channel's value (IO the game writes): how many notes play is not in the script alone.
            0xf2 | 0xf3 | 0xf5 | 0xf9 | 0xfa => {
                out.endless = true;
                return Ok(out);
            }
            0xfd => {
                now += value(seq, pc)?;
                pc += compressed(seq, pc);
            }
            0xfe => now += 1,
            0xf6 => {}
            0x88..=0x8b => {
                let layer = s16(seq, pc)?;
                pc += 2;
                let n = layer_notes(seq, layer, inst, now)?;
                out.sampled += n.sampled;
                out.sound_list += n.sound_list;
                out.synthetic += n.synthetic;
                out.endless |= n.endless;
                out.late += n.late;
            }
            0x78..=0x7b => return Err(format!("relative ldlayer at {:#x}", pc - 1)),
            0xc1 => {
                inst = Some(*seq.get(pc).ok_or("short instr")?);
                pc += 1;
            }
            0xeb => {
                inst = Some(*seq.get(pc + 1).ok_or("short fontinstr")?);
                pc += 2;
            }
            0xb0..=0xef => pc += chan_args(op).ok_or_else(|| format!("channel opcode {op:#04x} at {:#x}", pc - 1))?,
            0x20..=0x2f => pc += 2,
            0x30..=0x4f => pc += 1,
            _ => {}
        }
    }
    Err("channel script does not end".into())
}

/// Argument bytes of channel opcodes 0xB0..=0xEF (the SDK's `chan_table_args`, plus `0xE8`'s extra five).
fn chan_args(op: u8) -> Option<usize> {
    Some(match op {
        0xb0 | 0xb2 | 0xc2 | 0xcb | 0xce | 0xcf | 0xda | 0xde | 0xe7 => 2,
        0xb3 | 0xb7 | 0xb8 | 0xb9 | 0xba => 1,
        0xbb => 3,
        0xbc => 2,
        0xbd => 4,
        0xc1 | 0xc6 | 0xc8 | 0xc9 | 0xca | 0xcc | 0xcd => 1,
        0xc7 => 3,
        0xd0..=0xd9 | 0xdb | 0xdc | 0xdd | 0xdf | 0xe0 | 0xe3 | 0xe5 | 0xe6 | 0xe9 | 0xed | 0xee => 1,
        0xe1 | 0xe2 => 3,
        0xe8 => 8,
        0xeb => 2,
        0xef => 3,
        0xb1 | 0xb4..=0xb6 | 0xbe | 0xbf | 0xc0 | 0xc3 | 0xc4 | 0xc5 | 0xe4 | 0xea | 0xec => 0,
        _ => return None,
    })
}

fn layer_notes(seq: &[u8], start: usize, chan_inst: Option<u8>, from: u32) -> Result<Notes, String> {
    let mut out = Notes::default();
    let mut inst = chan_inst;
    let mut pc = start;
    let mut ret: Vec<usize> = Vec::new();
    // (loop body start, passes left)
    let mut loops: Vec<(usize, u8)> = Vec::new();
    let mut jumped = std::collections::BTreeSet::new();
    let (mut legato, mut held) = (false, false);
    // Sequence ticks from the effect's start, and the layer's last note length (the effects use the large note encoding).
    let (mut now, mut length) = (from, 0u32);
    for _ in 0..4096 {
        let op = *seq.get(pc).ok_or("layer runs off the sequence")?;
        let here = pc + 1;
        pc = here;
        if op < 0xc0 {
            if op < 0x80 {
                length = value(seq, here)?;
            }
            pc += match op & 0xc0 {
                0x00 => compressed(seq, here) + 2,
                0x40 => compressed(seq, here) + 1,
                _ => 2,
            };
            let start = now;
            now += length;
            // `legato`: a note after the first continues the voice the first keyed (a pitch change, no new key-on).
            if legato && held {
                continue;
            }
            held = true;
            if start >= PROBE_TICKS {
                out.late += 1;
            }
            match inst {
                Some(i) if i >= 0x80 => out.synthetic += 1,
                Some(0x7e) => out.sound_list += 1,
                _ => out.sampled += 1,
            }
            continue;
        }
        if op >= 0xf2 {
            match op {
                0xff => match ret.pop() {
                    Some(back) => pc = back,
                    None => return Ok(out),
                },
                0xfc => {
                    ret.push(here + 2);
                    pc = s16(seq, here)?;
                }
                0xfb | 0xf4 => {
                    pc = if op == 0xfb { s16(seq, here)? } else { (here as isize + 1 + *seq.get(here).ok_or("short rjump")? as i8 as isize) as usize };
                    if !jumped.insert((pc, ret.len(), loops.clone())) {
                        out.endless = true;
                        return Ok(out);
                    }
                }
                0xf8 => {
                    let n = *seq.get(here).ok_or("short loop")?;
                    pc = here + 1;
                    if n == 0 {
                        out.endless = true;
                    }
                    loops.push((pc, if n == 0 { 2 } else { n }));
                }
                0xf7 => {
                    let (body, left) = loops.last_mut().ok_or("loopend without loop")?;
                    *left -= 1;
                    if *left > 0 {
                        pc = *body;
                    } else {
                        loops.pop();
                    }
                }
                0xfd => pc += compressed(seq, here),
                0xfe => {}
                _ => {
                    out.endless = true;
                    return Ok(out);
                }
            }
            continue;
        }
        match op {
            0xc4 => legato = true,
            0xc5 => {
                legato = false;
                held = false;
            }
            0xc6 => {
                inst = Some(*seq.get(here).ok_or("short instr")?);
                pc += 1;
            }
            0xc0 => {
                now += value(seq, here)?;
                pc += compressed(seq, here);
            }
            0xc3 => pc += compressed(seq, here),
            0xc1 | 0xc2 | 0xc9 | 0xca | 0xcd | 0xce | 0xcf => pc += 1,
            0xc7 => {
                let first = *seq.get(here).ok_or("short portamento")?;
                pc += 2 + if first & 0x80 != 0 { 1 } else { compressed(seq, here + 2) };
            }
            0xcb => pc += 3,
            _ => {}
        }
    }
    Err("layer script does not end".into())
}

/// Effects the port cooks with fewer voices than their script has notes, on purpose: `(id, notes left out, why)`.
const KNOWN_SHORT: &[(u16, u32, &str)] = &[
    // Left out on purpose.
    (0x086A, 1, "NA_SE_PL_PULL_UP_ROCK: third voice left out of the forest's set for SPU room (audio_cook.rs fit_rock_sounds)"),
    // Started after the SDK probe stops following the sound (PROBE_TICKS): the SDK batch should follow an effect to its end.
    (0x4843, 4, "NA_SE_SY_KINSTA_MARK_APPEAR: the last echo of each layer (F5 at velocity 25) starts after the probe's window"),
    (0x682B, 2, "NA_SE_VO_LI_DOWN_KID: the second and third parts of the cry start after the probe's window"),
    (0x3812, 5, "NA_SE_EN_GOMA_DEAD: the notes after the probe's window"),
    // The SDK probe keys fewer voices and the cause is not known yet.
    (0x380D, 1, "NA_SE_EN_GOMA_DOWN: layers 0 and 1 run the same notes (layer 0 a transpose lower); the probe keys one of the two C1s"),
    (0x395E, 3, "NA_SE_EN_GOMA_JR_DAM1: one voice left out of the tree's set for SPU room (fit_rock_sounds), two more not keyed by the probe"),
];

/// Refuse a set in which an effect has fewer voices than its script plays notes (beyond [`KNOWN_SHORT`]): the SDK's probe keys
/// no voice for some notes and says nothing (see the module notes). `skip` are ids that are not the cartridge's (split effects).
pub fn check(data: &psx_seq_cook::n64::AudioData, set: &psx_seq_cook::sfx::CookedEffectSet, what: &str, skip: &[u16]) -> Result<(), String> {
    let seq = data.sequence(0).map_err(|e| e.to_string())?;
    let mut short = Vec::new();
    for (id, voices) in &set.effects {
        if skip.contains(id) {
            continue;
        }
        let bank = usize::from(id >> 12);
        let chan = *crate::nightmare_sfx::BANK_CHANNEL.get(bank).ok_or_else(|| format!("{what}: {id:#06x} is in no bank"))?;
        let n = notes(seq, channel(seq, chan, *id)?).map_err(|e| format!("{what}: {id:#06x}: {e}"))?;
        if n.endless {
            continue;
        }
        let allowed = KNOWN_SHORT.iter().find(|k| k.0 == *id).map_or(0, |k| k.1);
        if (voices.len() as u32) + allowed < n.total() {
            short.push(format!(
                "{id:#06x} {} voice(s) for {} note(s) ({} sampled, {} sound list, {} synthetic, {} after the probe's {PROBE_TICKS} ticks)",
                voices.len(), n.total(), n.sampled, n.sound_list, n.synthetic, n.late
            ));
        }
    }
    if short.is_empty() {
        return Ok(());
    }
    let msg = format!("{what}: effects cooked with notes missing: {}", short.join("; "));
    // OOT_SCRIPT_NOTES_LIST=1 lists every short effect of the cook and goes on (to survey, never for a build).
    if std::env::var_os("OOT_SCRIPT_NOTES_LIST").is_some() {
        eprintln!("SCRIPT NOTES {msg}");
        return Ok(());
    }
    Err(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(layers: &[&[u8]]) -> Vec<u8> {
        // chan @0: ldlayer n -> 0x20 * (n + 1) for each layer, end
        let mut s = vec![0u8; 0x20 * (layers.len() + 1)];
        for (n, l) in layers.iter().enumerate() {
            let at = 0x20 * (n + 1);
            s[3 * n..3 * n + 3].copy_from_slice(&[0x88 + n as u8, 0, at as u8]);
            s[at..at + l.len()].copy_from_slice(l);
        }
        s[3 * layers.len()] = 0xff;
        s
    }

    #[test]
    fn the_rupee_melody_and_shimmer_count_by_instrument() {
        // CHAN_5861's shape: a sawtooth layer of three notes and a sampled layer of one.
        let s = seq(&[&[0xc6, 0x80, 0xc2, 0x18, 0x71, 6, 80, 0x6c, 6, 80, 0x71, 24, 80, 0xff], &[0xc6, 0x5b, 0x73, 36, 72, 0xff]]);
        let n = notes(&s, 0).unwrap();
        assert_eq!((n.sampled, n.sound_list, n.synthetic, n.late, n.endless), (1, 0, 3, 0, false));
    }

    #[test]
    fn a_legato_run_keys_one_voice_and_late_notes_are_counted_apart() {
        let s = seq(&[&[0xc6, 3, 0xc4, 0x51, 8, 100, 0x45, 20, 100, 0xff], &[0xc6, 3, 0xc0, 70, 0x51, 8, 100, 0xff]]);
        let n = notes(&s, 0).unwrap();
        assert_eq!((n.total(), n.late), (2, 1));
    }

    #[test]
    fn a_layer_that_jumps_back_has_no_fixed_count() {
        let s = seq(&[&[0xc6, 3, 0x51, 8, 100, 0xfb, 0, 0x22]]);
        assert!(notes(&s, 0).unwrap().endless);
    }
}
