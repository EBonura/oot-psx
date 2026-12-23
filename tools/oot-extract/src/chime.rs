//! NTSC 1.2 GENERAL_SFX uses square (CHAN_5833) and sawtooth (CHAN_588E, and the rupee's
//! melody in CHAN_5861) cues. The sequencer probe skips synthetic waves. Use an instrument only to
//! clock the original layers, then replace its sample and pitch with the
//! cartridge's own synthetic wave. OSFB retains peak levels per side,
//! so the original ENVELOPE_664C decay is still an approximation.
use crate::nightmare_sfx::{sfx_request, NatureProbe};
use psx_seq_cook::{
    n64::AudioData,
    sfx::{CookedEffectSet, EffectProbe},
};

pub const ID: u16 = 0x4802;
pub const LOCK_OFF: u16 = 0x480F;
pub const CURSOR: u16 = 0x4809;
pub const ERROR: u16 = 0x4806;
/// NA_SE_SY_GET_RUPY: its melody (LAYER_5868) is a sawtooth; the shimmer beside it (LAYER_587A, SF0_INST_91) is cooked as usual.
pub const RUPEE: u16 = 0x4803;
/// NA_SE_SY_RUPY_COUNT (CHAN_5C94): the same shimmer and sawtooth, one short note each.
pub const RUPEE_COUNT: u16 = 0x482F;
/// NA_SE_SY_GET_ITEM (CHAN_5B9C, a triangle): a recovery heart or another small item picked up (En_Item00).
pub const GET_ITEM: u16 = 0x4824;
/// NA_SE_SY_GET_BOXITEM (CHAN_5CB9, a triangle): a chest's rupee or recovery heart (z_player func_8084DFF4).
pub const GET_BOXITEM: u16 = 0x4831;
/// NA_SE_SY_PIECE_OF_HEART (CHAN_5B5B, a triangle): a button at the title (EnMag_Update), Yes to saving and to continuing
/// (KaleidoScope_Update).
pub const PIECE_OF_HEART: u16 = 0x4823;
/// NA_SE_SY_HP_RECOVER (CHAN_596D, a sine): health gained (Health_ChangeBy).
pub const HP_RECOVER: u16 = 0x480B;
/// NA_SE_SY_HITPOINT_ALARM. A synthetic layer, absent from sampled-instrument probes.
pub const HP_ALARM: u16 = 0x481B;
/// The synthetic waves' tables in the code segment (gWaveSamples: sawtooth, triangle, sine, square), four harmonics of 64 samples each.
const TRIANGLE: usize = 0xee500;
const SINE: usize = 0xee700;
/// The harmonic the item jingles keep: eight samples a period, seven periods in two SPU blocks (64 B of SPU RAM). The original picks a
/// lower harmonic for these notes (more samples a period); the wave is the same, sampled more coarsely, which the SPU's interpolation
/// smooths. The lower harmonics' 7 periods take 160 to 288 B each, more than the Deku Tree's fullest room set leaves (208 B).
const JINGLE_HARMONIC: usize = 3;

/// gSawtoothWaveSample's harmonic `h` (2^h periods in its 64 samples), cut to whole periods filling whole SPU blocks: seven periods
/// are 64 * 7 >> h samples, 16 >> h blocks (h 3: two blocks, 56 samples).
fn sawtooth_harmonic(code: &[u8], h: usize) -> Result<Vec<i16>, String> {
    let at = 0xee300 + h * 128;
    let raw = code.get(at..at + 128).ok_or("short sawtooth table")?;
    let period = 64 >> h;
    let mut wave = Vec::with_capacity(64);
    for (i, pair) in raw.chunks_exact(2).enumerate() {
        let v = i16::from_be_bytes([pair[0], pair[1]]);
        let j = (i % period) as i32 * (1 << h);
        let phase = if j < 32 { j } else { j - 64 };
        if i32::from(v) != phase * 32767 / 32 {
            return Err(format!("unexpected sawtooth harmonic {h} at {i}: {v}"));
        }
        wave.push(v);
    }
    let len = (64 * 7) >> h;
    Ok(wave.into_iter().cycle().take(len).collect())
}

/// Harmonic [`JINGLE_HARMONIC`] of the wave table at `at`, checked against `shape` (the wave at phase j of 64, within 1/32 of full
/// scale), as seven periods.
fn table_harmonic(code: &[u8], at: usize, shape: fn(i32) -> f64) -> Result<Vec<i16>, String> {
    wave_table(code, at, shape, JINGLE_HARMONIC)
}

fn wave_table(code: &[u8], at: usize, shape: fn(i32) -> f64, h: usize) -> Result<Vec<i16>, String> {
    let raw = code.get(at + h * 128..at + h * 128 + 128).ok_or("short wave table")?;
    let period = 64 >> h;
    let mut wave = Vec::with_capacity(period);
    for (i, pair) in raw.chunks_exact(2).enumerate() {
        let v = i16::from_be_bytes([pair[0], pair[1]]);
        let want = shape(((i % period) << h) as i32) * 32767.0;
        if (f64::from(v) - want).abs() > 1024.0 {
            return Err(format!("unexpected wave table {at:#x} harmonic {h} at {i}: {v}, {want:.0} expected"));
        }
        if i < period {
            wave.push(v);
        }
    }
    Ok(wave.repeat(7))
}

fn triangle_shape(j: i32) -> f64 {
    f64::from(if j < 16 { j } else if j < 48 { 32 - j } else { j - 64 }) / 16.0
}

fn sine_shape(j: i32) -> f64 {
    (f64::from(j) * std::f64::consts::TAU / 64.0).sin()
}

fn sawtooth(code: &[u8]) -> Result<Vec<i16>, String> {
    // gSawtoothWaveSample, fundamental. As with the square, seven
    // periods are exactly 16 SPU blocks.
    let raw = code.get(0xee300..0xee380).ok_or("short sawtooth table")?;
    let mut wave = Vec::with_capacity(64);
    for (i, pair) in raw.chunks_exact(2).enumerate() {
        let v = i16::from_be_bytes([pair[0], pair[1]]);
        let phase = if i < 32 { i as i32 } else { i as i32 - 64 };
        if i32::from(v) != phase * 32767 / 32 {
            return Err("unexpected sawtooth table".into());
        }
        wave.push(v);
    }
    Ok(wave.repeat(7))
}

fn waveform(code: &[u8], harmonic: usize) -> Result<Vec<i16>, String> {
    // gSquareWaveSample. Seven 64-sample cycles occupy exactly 16 SPU
    // blocks. There is no pad or change of pitch at the loop seam.
    let at = 0xee900 + harmonic * 128;
    let raw = code.get(at..at + 128).ok_or("short square wave table")?;
    let wave: Vec<i16> = raw
        .chunks_exact(2)
        .map(|b| i16::from_be_bytes([b[0], b[1]]))
        .collect();
    for (i, &v) in wave.iter().enumerate() {
        if v != [0, 32767, 0, -32767][(i >> (4 - harmonic)) & 3] {
            return Err("unexpected square wave table".into());
        }
    }
    Ok(wave.repeat(7))
}

fn note(code: &[u8], key: u8) -> Result<(usize, u16), String> {
    // gPitchFrequencies and Audio_BuildSyntheticWave: the harmonic the
    // frequency selects and the pitch it plays at.
    let at = 0xefb24 + 4 * usize::from(key);
    let raw = code.get(at..at + 4).ok_or("short frequency table")?;
    let f = f32::from_be_bytes(raw.try_into().unwrap());
    if (f - 2f32.powf((f32::from(key) - 39.0) / 12.0)).abs() > 0.00001 || !f.is_finite() {
        return Err("unexpected pitch table".into());
    }
    let (h, ratio) = if f < 0.99999 {
        (0, 1.0465)
    } else if f < 1.99999 {
        (1, 1.0465 / 2.0)
    } else if f < 3.99999 {
        (2, 1.0465 / 4.0 + 0.001005)
    } else {
        (3, 1.0465 / 8.0 - 2.5e-6)
    };
    Ok((h, (f * ratio * 4096.0).round() as u16))
}

// Check the exact NTSC 1.2 layer layout before using its offsets. Only
// fingerprints live in source. All sequencer bytes come from the input ROM.
fn checked_script<'a>(seq: &'a [u8], range: std::ops::Range<usize>, digest: &str) -> Result<&'a [u8], String> {
    use sha2::{Digest, Sha256};
    let at = range.start;
    let script = seq.get(range).ok_or_else(|| format!("missing cue at {at:#x}"))?;
    if format!("{:x}", Sha256::digest(script)) != digest {
        return Err(format!("unexpected cue at {at:#x}"));
    }
    Ok(script)
}

pub fn append(data: &mut AudioData, set: &mut CookedEffectSet) -> Result<(), String> {
    let seq = data.sequence(0).map_err(|e| e.to_string())?.to_vec();
    checked_script(&seq, 0x5833..0x5841,
        "bdc058c887421bc288c4e6265e1b855c25a56a5ea3650d945bc6db8ee0bed0c7")?;
    let keys = [
        0x5843, 0x5854, 0x5846, 0x5857, 0x5849, 0x585a, 0x584c, 0x585d,
    ];
    let keys = keys.map(|at| seq.get(at).copied().unwrap_or(0) & 63);
    if keys != [46, 45, 42, 36, 35, 43, 47, 51] {
        return Err("unexpected correct chime notes".into());
    }
    // EnHintnuts_SetupFreeze and KaleidoScope_DrawEquipment share
    // NA_SE_SY_ERROR. Its instrument is layer-local, not channel-wide.
    let error = checked_script(&seq, 0x588E..0x589F,
        "49293a7c0820e49d17ce282f8c5848fb84f53bfaa178bb6d9677548b186ab6b8")?;
    let error = [10, 13].map(|i| error[i] & 63);
    let base = data
        .seq_table
        .resolve(0)
        .ok_or("missing SFX sequence")?
        .rom_addr as usize;
    let square = set.samples.len();
    append_cue(data, set, ID, base + 0x5834, &keys, 3, waveform)?;
    // CHAN_5933: the common pause / shop cursor, distinct from file select.
    // Two D4 attacks use a square harmonic already present for the chime.
    let cursor = checked_script(&seq, 0x5933..0x5948,
        "a106af2f2856e40fe44436f847a014b56e0fa7eae0f8ffbc797559bfa0253bbd")?;
    let cursor = [14, 17].map(|i| cursor[i] & 63);
    // CHAN_59CB: the three descending/return notes when the reticle
    // unlocks. The layer transposes each key by nine semitones.
    let unlock = checked_script(&seq, 0x59CB..0x59E5,
        "a0da3178081f9d5412f67b296f3cd779f8b162b70555d4d287d7774f62c5924b")?;
    let release = [16, 19, 22].map(|i| (unlock[i] & 63) + unlock[7]);
    for (id, site, keys, harmonics) in [
        (CURSOR, 0x5938, &cursor[..], 2),
        (LOCK_OFF, 0x59D0, &release[..], 1),
    ] {
        append_cue(data, set, id, base + site, keys, harmonics, waveform)?;
        let added = set.samples.len() - harmonics;
        if set.samples[square..square + harmonics] != set.samples[added..] {
            return Err(format!("{id:#06x} no longer shares the chime wave"));
        }
        for voice in &mut set.effects.last_mut().unwrap().1 {
            voice.source = square + (voice.source - added);
        }
        set.samples.truncate(added);
    }
    append_cue(data, set, ERROR, base + 0x5893, &error, 1, |code, _| {
        sawtooth(code)
    })?;
    // NA_SE_SY_GET_RUPY: `instr FONTANY_INSTR_SAWTOOTH`, ENVELOPE_6660, `transpose 24`, Bb4 F4 Bb4 (6, 6, 24 ticks, velocity 80).
    let rupee = checked_script(&seq, 0x5868..0x587A,
        "13a5c78dcbdf661541afbc9072b1e317b9036a74e410f9c70549b1252fd71b15")?;
    let rupee = [8, 11, 14].map(|i| rupee[i] & 63);
    append_layer(data, set, RUPEE, base + 0x5869, &rupee.map(|key| key + 24), sawtooth_harmonic)?;
    // NA_SE_SY_RUPY_COUNT: `transpose 24`, `instr FONTANY_INSTR_SAWTOOTH`, ENVELOPE_6660, F4 (3 ticks, velocity 52).
    let count = checked_script(&seq, 0x5C9B..0x5CAD,
        "46239fdbab1419d95881238ec8b8da2b797c89d4eb39f02a5f1cd5fc89f4689b")?;
    append_layer(data, set, RUPEE_COUNT, base + 0x5CA4, &[(count[14] & 63) + 24], sawtooth_harmonic)?;
    // NA_SE_SY_GET_ITEM: `instr FONTANY_INSTR_TRIANGLE`, ENVELOPE_664C, one layer: LAYER_5BB4 (Ab4 F4 Db4) then Ab4 three times, softer.
    let item = checked_script(&seq, 0x5B9C..0x5BBE,
        "c770b46087e19f0b6f78cbe6f2abe8f5460c662a9f4526056f2fd4d1ae490381")?;
    let item = [24, 27, 30, 14, 17, 20].map(|i| item[i] & 63);
    // NA_SE_SY_GET_BOXITEM: the same, with Bb4 G4 Eb4 between LAYER_5BB4 and the jump to the three Ab4s.
    let boxed = checked_script(&seq, 0x5CB9..0x5CD3,
        "7a7cbf5efe962db282d92bbd95a787081743da0e8ae31efa574b4faf37243bfd")?;
    let boxed = [14, 17, 20].map(|i| boxed[i] & 63);
    // NA_SE_SY_HP_RECOVER: `instr FONTANY_INSTR_SINE` on the layer, ENVELOPE_6720, A3 A4 A5 each with a portamento up from a tone
    // below (kept at the note's own pitch: a cooked voice has one pitch).
    let heart = checked_script(&seq, 0x596D..0x598D,
        "bce1c6c39292b4adb352abf51ace8e2d5b11ca3bac8fe5d21d46e68313730def")?;
    let heart = [14, 21, 28].map(|i| heart[i] & 63);
    append_synthetic(data, set, GET_ITEM, base + 0x5B9D, &item, |c| table_harmonic(c, TRIANGLE, triangle_shape))?;
    append_synthetic(data, set, GET_BOXITEM, base + 0x5CBA, &[item[0], item[1], item[2], boxed[0], boxed[1], boxed[2], item[3], item[4], item[5]], |c| {
        table_harmonic(c, TRIANGLE, triangle_shape)
    })?;
    // NA_SE_SY_PIECE_OF_HEART: `instr FONTANY_INSTR_TRIANGLE`, two layers climbing half a step apart (LAYER_5B88 first, LAYER_5B69
    // 6 ticks behind), E5 at the top of both and twice more, softer. The notes in the order they start.
    let piece = checked_script(&seq, 0x5B5B..0x5B9C,
        "7e8951633fcf5a4d0abbe1492ba71ca9e2113c92a5a96613f94d31a924590c91")?;
    let piece = [47, 18, 50, 21, 53, 24, 56, 27, 61, 36, 41].map(|i| piece[i] & 63);
    append_synthetic(data, set, PIECE_OF_HEART, base + 0x5B5C, &piece, |c| table_harmonic(c, TRIANGLE, triangle_shape))?;
    // CHAN_5AA5, LAYER_5AA9. Two Db5 notes at velocity 60.
    // Use the rupee's existing sawtooth loop. No new SPU sample.
    let alarm = checked_script(&seq, 0x5AA5..0x5AB7,
        "42c7c1ccb61e87c96007993d3880b4a93d7394fb19d5272115128854845bc670")?;
    let alarm = [10, 14].map(|i| alarm[i] & 63);
    append_synthetic(data, set, HP_ALARM, base + 0x5AAA, &alarm, |c| sawtooth_harmonic(c, JINGLE_HARMONIC))?;
    append_synthetic(data, set, HP_RECOVER, base + 0x5972, &heart, |c| table_harmonic(c, SINE, sine_shape))
}

/// NA_SE_SY_FSEL_ERROR (CHAN_5DF3, `instr FONTANY_INSTR_SINE`, ENVELOPE_6718: Bb2 A2 Bb2 for 9 ticks each, then A2 for 24, velocity
/// 70): the file select's refusal, all of it a synthetic wave.
pub const FSEL_ERROR: u16 = 0x483D;

/// NTSC 1.2 file select. A sampled layer and a sine melody share each cue.
/// The melody layers call 5D8E (instr 82). Only the sampled layers transpose.
/// Check the complete set of channel and layer commands before patching a probe copy.
pub fn append_fsel_layers(data: &mut AudioData, set: &mut CookedEffectSet) -> Result<(), String> {
    let seq = data.sequence(0).map_err(|e| e.to_string())?;
    let notes = checked_script(seq, 0x5D76..0x5DF3,
        "3a1b86d210d797306c8004c2ec8d77af474c0623ad7157ff2a87ce42e4cc5932")?;
    let notes = [17, 20, 62, 65, 91, 94, 97, 115, 118, 121].map(|i| notes[i] & 63);
    let base = data.seq_table.resolve(0).ok_or("missing SFX sequence")?.rom_addr as usize;
    for (id, keys) in [
        (0x4839, &notes[..2]),
        (0x483A, &notes[2..4]),
        (0x483B, &notes[4..7]),
        (0x483C, &notes[7..]),
    ] {
        append_layer(data, set, id, base + 0x5D8F, keys, |code, h| wave_table(code, SINE, sine_shape, h))?;
    }
    Ok(())
}

/// Give an area set that asks for [`FSEL_ERROR`] its four notes (the probe cooked none: the effect has no sampled layer), in the
/// effect's own place in the set. A set without it is left alone.
pub fn append_fsel_error(data: &mut AudioData, set: &mut CookedEffectSet) -> Result<(), String> {
    let Some(at) = set.effects.iter().position(|(id, _)| *id == FSEL_ERROR) else { return Ok(()) };
    let seq = data.sequence(0).map_err(|e| e.to_string())?;
    let notes = checked_script(seq, 0x5DF3..0x5E0A,
        "ebcf8316eb6d734cbcc8b077e2ecd64ac228022d718188ac40a762baeca4ba0b")?;
    let notes = [10, 13, 16, 19].map(|i| notes[i] & 63);
    if !set.effects[at].1.is_empty() {
        return Err("the file select error has sampled voices".into());
    }
    let base = data.seq_table.resolve(0).ok_or("missing SFX sequence")?.rom_addr as usize;
    set.effects.remove(at);
    append_synthetic(data, set, FSEL_ERROR, base + 0x5DF8, &notes, |c| table_harmonic(c, SINE, sine_shape))?;
    let effect = set.effects.pop().ok_or("no synthetic effect")?;
    set.effects.insert(at, effect);
    Ok(())
}

/// A whole effect on one synthetic wave: clock its notes with a sampled instrument at `site` (the `instr` operand), then give them
/// harmonic [`JINGLE_HARMONIC`] of the wave (one sample per wave, shared by the effects that use it) at each note's pitch.
fn append_synthetic(
    data: &mut AudioData,
    set: &mut CookedEffectSet,
    id: u16,
    site: usize,
    keys: &[u8],
    wave: fn(&[u8]) -> Result<Vec<i16>, String>,
) -> Result<(), String> {
    let original = data.audioseq[site];
    data.audioseq[site] = 12; // long looping instrument, never included in the output
    let trace = (|| -> Result<_, String> {
        let short = EffectProbe::new(data).and_then(|p| p.play(id)).map_err(|e| e.to_string())?;
        let full = NatureProbe::general(data)?.run(&[(0, &sfx_request(id))], 300)?;
        Ok((short, full))
    })();
    data.audioseq[site] = original;
    let (short, full) = trace?;
    let mut v = *short.first().ok_or("synthetic effect without a probe voice")?;
    if full.len() != keys.len() {
        return Err(format!("synthetic effect {id:#06x}: {} notes clocked, {} expected", full.len(), keys.len()));
    }
    let pcm = wave(&data.code)?;
    let mut blocks = psx_audio_cook::adpcm::encode(&pcm, Some(0), &Default::default());
    psx_audio_cook::adpcm::set_flags(&mut blocks, Some(0));
    let psau = psx_audio_cook::psau(32_000, pcm.len(), &blocks);
    let source = match set.samples.iter().position(|s| *s == psau) {
        Some(at) => at,
        None => {
            set.samples.push(psau);
            set.samples.len() - 1
        }
    };
    let mut voices = Vec::new();
    for (key, rec) in keys.iter().copied().zip(full) {
        let (harmonic, pitch) = note(&data.code, key)?;
        // The original's harmonic `harmonic` has 2^(JINGLE_HARMONIC - harmonic) times this one's samples a period.
        let shift = JINGLE_HARMONIC.checked_sub(harmonic).ok_or("note above the jingle harmonic")?;
        v.source = source;
        v.pitch_q12 = if shift == 0 { pitch } else { (pitch + (1 << (shift - 1))) >> shift };
        v.looped = true;
        v.starts_after = rec.start;
        v.released_after = Some(rec.released.and_then(|end| end.checked_sub(rec.start)).ok_or("unreleased synthetic note")?);
        v.left = rec.left;
        v.right = rec.right;
        voices.push(v);
    }
    set.effects.push((id, voices));
    Ok(())
}

/// Add a synthetic-wave layer to the effect `id` the probe already cooked (its sampled layers): clock the layer's notes with a
/// sampled instrument at `site` (the layer's `instr` operand), then give them the wave's harmonic and pitch. The probe's records of
/// that instrument are the layer's notes (the sampled layers read other samples).
fn append_layer(
    data: &mut AudioData,
    set: &mut CookedEffectSet,
    id: u16,
    site: usize,
    keys: &[u8],
    sample: fn(&[u8], usize) -> Result<Vec<i16>, String>,
) -> Result<(), String> {
    // Run the effect as it is (the probe skips the synthetic layer) and with the layer's instrument a sampled one.
    let without = NatureProbe::general(data)?.run(&[(0, &sfx_request(id))], 300)?;
    let original = data.audioseq[site];
    data.audioseq[site] = 12; // long looping instrument, never included in the output
    let full = NatureProbe::general(data).and_then(|p| p.run(&[(0, &sfx_request(id))], 300));
    data.audioseq[site] = original;
    let full = full?;
    // The layer's notes: the records the sampled layers do not account for.
    let layer: Vec<_> = full
        .into_iter()
        .filter(|r| !without.iter().any(|w| w.adpcm_off == r.adpcm_off && w.start == r.start))
        .collect();
    if layer.len() != keys.len() {
        return Err(format!("synthetic layer of {id:#06x}: {} notes clocked, {} expected", layer.len(), keys.len()));
    }
    let at = set.effects.iter().position(|e| e.0 == id).ok_or("synthetic layer for an effect not cooked")?;
    let mut template = *set.effects[at].1.first().ok_or("effect without a voice")?;
    // The effect probe and this one count updates from different origins: align on the sampled layer's first note.
    let shift = without
        .iter()
        .map(|w| w.start)
        .min()
        .ok_or("synthetic layer beside no sampled note")?
        .checked_sub(template.starts_after)
        .ok_or("sampled note earlier than cooked")?;
    let mut sources: Vec<(usize, usize)> = Vec::new();
    for (key, rec) in keys.iter().copied().zip(layer) {
        let (harmonic, pitch) = note(&data.code, key)?;
        let source = match sources.iter().find(|s| s.0 == harmonic) {
            Some(s) => s.1,
            None => {
                let pcm = sample(&data.code, harmonic)?;
                let mut blocks = psx_audio_cook::adpcm::encode(&pcm, Some(0), &Default::default());
                psx_audio_cook::adpcm::set_flags(&mut blocks, Some(0));
                let sample = psx_audio_cook::psau(32_000, pcm.len(), &blocks);
                let index = set.samples.iter().position(|s| *s == sample).unwrap_or_else(|| {
                    set.samples.push(sample);
                    set.samples.len() - 1
                });
                sources.push((harmonic, index));
                index
            }
        };
        template.source = source;
        template.pitch_q12 = pitch;
        template.looped = true;
        template.starts_after = rec.start.checked_sub(shift).ok_or("synthetic note before the effect")?;
        template.released_after = Some(rec.released.and_then(|end| end.checked_sub(rec.start)).ok_or("unreleased synthetic note")?);
        template.left = rec.left;
        template.right = rec.right;
        set.effects[at].1.push(template);
    }
    Ok(())
}

/// NTSC 1.2 GENERAL_SFX CHAN_589F. The eye switch uses a square
/// wave and a quieter, panned repeat six sequence ticks behind it.
pub fn eye_switch(data: &mut AudioData, set: &mut CookedEffectSet) -> Result<(), String> {
    const EYE: u16 = 0x4807;
    let Some(at) = set.effects.iter().position(|e| e.0 == EYE) else { return Ok(()) };
    let seq = data.sequence(0).map_err(|e| e.to_string())?;
    let script = checked_script(seq, 0x589F..0x58E9,
        "2eef9f326b12756b4788ca0e53892855d1e436906debf86a5e657fa9395aec99")?;
    if !set.effects[at].1.is_empty() {
        return Err("unexpected eye switch script or sampled layer".into());
    }
    let base = data.seq_table.resolve(0).ok_or("missing SFX sequence")?.rom_addr as usize;
    let keys = [14, 40, 17, 45, 20, 50, 23, 55, 26, 60, 29, 65, 32, 70].map(|i| script[i] & 63);
    append_cue(data, set, EYE, base + 0x58A0, &keys, 3, waveform)?;
    set.effects[at] = set.effects.pop().ok_or("missing eye switch chime")?;
    Ok(())
}

fn append_cue(
    data: &mut AudioData,
    set: &mut CookedEffectSet,
    id: u16,
    site: usize,
    keys: &[u8],
    harmonics: usize,
    sample: fn(&[u8], usize) -> Result<Vec<i16>, String>,
) -> Result<(), String> {
    let original = data.audioseq[site];
    data.audioseq[site] = 12; // long looping instrument, never included in the output
    let trace = (|| -> Result<_, String> {
        let short = EffectProbe::new(data)
            .and_then(|p| p.play(id))
            .map_err(|e| e.to_string())?;
        let full = NatureProbe::general(data)?.run(&[(0, &sfx_request(id))], 300)?;
        Ok((short, full))
    })();
    data.audioseq[site] = original;
    let (short, full) = trace?;
    let mut v = *short.first().ok_or("missing chime probe")?;
    if full.len() != keys.len() {
        return Err("incomplete synthetic cue".into());
    }
    let first = set.samples.len();
    let mut voices = Vec::new();
    for (key, rec) in keys.iter().copied().zip(full) {
        let (harmonic, pitch) = note(&data.code, key)?;
        if harmonic >= harmonics {
            return Err("missing synthetic harmonic".into());
        }
        v.source = first + harmonic;
        v.pitch_q12 = pitch;
        v.looped = true;
        v.starts_after = rec.start;
        v.released_after = Some(
            rec.released
                .and_then(|end| end.checked_sub(rec.start))
                .ok_or("unreleased chime")?,
        );
        v.left = rec.left;
        v.right = rec.right;
        voices.push(v);
    }
    for harmonic in 0..harmonics {
        let pcm = sample(&data.code, harmonic)?;
        let mut blocks = psx_audio_cook::adpcm::encode(&pcm, Some(0), &Default::default());
        psx_audio_cook::adpcm::set_flags(&mut blocks, Some(0));
        set.samples
            .push(psx_audio_cook::psau(32_000, pcm.len(), &blocks));
    }
    set.effects.push((id, voices));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the NTSC 1.2 ROM and segments.csv under OOT_ROOT"]
    fn chime_uses_only_synthetic_samples_and_restores_the_sequence() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_ROOT").unwrap());
        let rom = psx_seq_cook::rom::Rom::load(
            &root.join("rom/baserom.z64"),
            &root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"),
        )
        .unwrap();
        let data = AudioData::load(&rom).unwrap();
        let (data, _) = crate::small_adpcm::as_vadpcm(&data).unwrap();
        let (mut data, _) = crate::sfx_list::as_drums(&data).unwrap();
        let original = data.sequence(0).unwrap().to_vec();
        let mut set = psx_seq_cook::sfx::cook_effects(&data, &[RUPEE, RUPEE_COUNT]).unwrap();
        let first = set.samples.len();
        append(&mut data, &mut set).unwrap();
        assert_eq!(data.sequence(0).unwrap(), original);
        let cursor = &set.effects.iter().find(|e| e.0 == CURSOR).unwrap().1;
        assert_eq!(cursor.len(), 2);
        for (v, (start, release)) in cursor.iter().zip([(1, 31), (19, 16)]) {
            assert_eq!((v.source, v.pitch_q12), (first + 1, 2406));
            assert!(v.looped && v.left > 0 && v.right > 0);
            assert_eq!((v.starts_after, v.released_after), (start, Some(release)));
        }
        let unlock = &set.effects.iter().find(|e| e.0 == LOCK_OFF).unwrap().1;
        assert_eq!(unlock.len(), 3);
        for (v, (pitch, start, release)) in unlock.iter().zip([(4046, 1, 7), (3031, 4, 26), (4046, 27, 15)]) {
            assert_eq!((v.source, v.pitch_q12), (first, pitch));
            assert!(v.looped && v.left > 0 && v.right > 0);
            assert_eq!((v.starts_after, v.released_after), (start, Some(release)));
        }
        let mut eye = psx_seq_cook::sfx::cook_effects(&data, &[0x4807]).unwrap();
        eye_switch(&mut data, &mut eye).unwrap();
        assert_eq!(data.sequence(0).unwrap(), original);
        assert_eq!(eye.effects.len(), 1);
        let voices = &eye.effects[0].1;
        assert_eq!(voices.len(), 14);
        assert!(voices.iter().all(|v| v.looped && v.released_after.is_some()));
        for (i, &key) in [48, 50, 53, 55, 60, 60, 60].iter().enumerate() {
            let (h, pitch) = note(&data.code, key).unwrap();
            let pair = &voices[2 * i..][..2];
            assert_eq!(pair[0].source, pair[1].source);
            assert!(pair.iter().all(|v| v.pitch_q12 == pitch));
            assert_eq!(pair[0].starts_after, [1, 23, 46, 68, 91, 124, 158][i]);
            assert_eq!(pair[1].starts_after, [12, 34, 57, 79, 102, 136, 169][i]);
            assert_eq!(eye.samples[pair[0].source], set.samples[first + h]);
        }
        assert_eq!(set.samples.len(), first + 7);
        // NA_SE_SY_GET_RUPY: the shimmer as cooked, then the sawtooth's Bb7 F7 Bb7 on its fourth harmonic.
        let (rupee, notes) = &set.effects[0];
        assert_eq!(*rupee, RUPEE);
        assert_eq!(notes.len(), 4);
        for (i, v) in notes[1..].iter().enumerate() {
            assert_eq!(v.source, first + 4);
            assert!(v.looped && v.left > 0 && v.right > 0);
            assert_eq!(v.starts_after - notes[1].starts_after, [0, 11, 22][i]);
        }
        // NA_SE_SY_RUPY_COUNT adds no sample: the shimmer and the second note of the melody, softer.
        let count = &set.effects[1];
        assert_eq!((count.0, count.1.len()), (RUPEE_COUNT, 2));
        assert_eq!(count.1[0].source, notes[0].source);
        assert_eq!((count.1[1].source, count.1[1].pitch_q12), (notes[2].source, notes[2].pitch_q12));
        assert!(count.1[1].left < notes[2].left);
        let by_id = |id: u16| set.effects.iter().find(|e| e.0 == id).unwrap();
        let (error, notes) = by_id(ERROR);
        assert_eq!(*error, ERROR);
        assert_eq!(notes.len(), 2);
        for (i, v) in notes.iter().enumerate() {
            assert_eq!(v.source, first + 3);
            assert_eq!(v.pitch_q12, 1350);
            assert_eq!(v.starts_after, [1, 18][i]);
            assert_eq!(v.released_after, Some([21, 69][i]));
            assert!(v.looped && v.left > 0 && v.right > 0);
        }
        let (id, voices) = by_id(ID);
        assert_eq!(*id, ID);
        assert_eq!(voices.len(), 8);
        for (i, v) in voices.iter().enumerate() {
            assert_eq!(v.starts_after, [1, 23, 46, 68, 91, 113, 136, 158][i]);
            assert_eq!(v.released_after, Some([50, 50, 50, 50, 50, 50, 92, 74][i]));
            assert_eq!(v.source, first + [1, 1, 1, 0, 0, 1, 1, 2][i]);
            assert!(v.looped && v.left > 0 && v.right > 0);
            assert_eq!(v.left > v.right, i % 2 == 0);
        }
        assert_eq!(set.samples[first + 4].len(), 32 + 32);
        // The item jingles: a triangle (first + 5) and a sine (first + 6), each seven periods of eight samples.
        for (jingle, count, source) in [(GET_ITEM, 6, first + 5), (GET_BOXITEM, 9, first + 5), (PIECE_OF_HEART, 11, first + 5), (HP_RECOVER, 3, first + 6)] {
            let (_, voices) = by_id(jingle);
            assert_eq!(voices.len(), count, "{jingle:#06x}");
            assert!(voices.iter().all(|v| v.source == source && v.looped && v.left > 0 && v.right > 0));
            assert!(voices.windows(2).all(|w| w[0].starts_after <= w[1].starts_after));
            assert_eq!(set.samples[source].len(), 32 + 32);
        }
        // HP_RECOVER climbs by octaves: each note doubles the last's pitch on the one sample.
        let (_, alarm) = by_id(HP_ALARM);
        assert_eq!(alarm.len(), 2);
        assert!(alarm.iter().all(|v| v.looped && v.source == first + 4 && v.left > 0 && v.right > 0));
        assert_eq!(alarm[0].pitch_q12, alarm[1].pitch_q12);
        assert_eq!(alarm[0].pitch_q12, 1140);
        assert_eq!(alarm.iter().map(|v| (v.starts_after, v.released_after)).collect::<Vec<_>>(), [(1, Some(19)), (25, Some(28))]);
        assert!(alarm.iter().all(|v| (v.left, v.right) == (2558, 2589)));
        let (_, heart) = by_id(HP_RECOVER);
        // (within 0.5 %: the original's harmonics play at slightly different ratios, `note`).
        assert!(heart.windows(2).all(|w| (i32::from(w[1].pitch_q12) - 2 * i32::from(w[0].pitch_q12)).abs() * 200 <= i32::from(w[1].pitch_q12)));
        for sample in &set.samples[first..first + 4] {
            assert_eq!(sample.len(), 32 + 256);
            assert_eq!(sample[33], 4);
            assert_eq!(sample[sample.len() - 15], 3);
        }
    }
}
