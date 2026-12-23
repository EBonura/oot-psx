//! Effects that play from a soundfont's sound list, made visible to the SDK's effects probe.
//!
//! A sound script on the cartridge picks what a note plays with "set instrument": an instrument
//! number, `0x7F` (the font's drum list, indexed by the note's key) or `0x7E` (the font's sound
//! list, also indexed by the note's key). Navi's and Link's voices, among others, use `0x7E`. The
//! SDK's sequencer (`psx_seq`) mutes a `0x7E` note, so the SDK's effects probe sees no voice for
//! those sounds and `cook_effects` cooks them silent.
//!
//! A sound-list note and a drum note are the same thing to the original's note decoder except for
//! three details: a drum brings its own envelope, decay and pan, and a drum's key is transposed by
//! the channel and the layer. So, without touching the SDK, this module hands the probe a copy of
//! the cartridge's audio data where each effects soundfont's drum list *is* its sound list (one
//! drum per sound, same sample, same tuning, the default envelope, centre pan) and where the
//! effects sequence's "set instrument 0x7E" reads "set instrument 0x7F". [`check`] then asks for
//! every sound id the port already cooked and refuses the copy if any of them changed.
//!
//! What is not the same as the original: the voice's pan comes out centred (the game pans by the
//! actor's position anyway, `game/src/sfx.rs`), and the envelope is the default one instead of the
//! channel's (a sound script that set its own envelope before a `0x7E` note would differ; the
//! report lists the voices so a listener can check).

use psx_seq_cook::n64::{AudioData, AudioTable};

/// `GENERAL_SFX`, the effects sequence.
const GENERAL_SFX: usize = 0;
/// The original's default envelope (`gDefaultEnvelope`): rise in one step to 32000, hold.
const DEFAULT_ENVELOPE: [(i16, i16); 4] = [(1, 32000), (1000, 32000), (-1, 0), (0, 0)];
/// The channel's default decay index (`psx_seq`, as the original's channel init).
const DEFAULT_DECAY: u8 = 0xF0;
/// Centre pan.
const CENTRE: u8 = 64;
/// Drums a font can hold (its drum count is a byte; a drum key is a byte that wraps, `psx_seq`'s layer note): the sound
/// list's high half (sounds 128 and up, the voices of transposition 2) is reached through keys from 128 ([`voice_transposes`]).
const KEYS: usize = 255;

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// What [`as_drums`] changed, for the report.
#[derive(Debug, Default)]
pub struct Patched {
    /// `(font, sounds now drums)` per effects soundfont that has a sound list.
    pub fonts: Vec<(usize, usize)>,
    /// Offsets in the effects sequence where "set instrument 0x7E" now reads 0x7F.
    pub sites: Vec<usize>,
    /// `(font, key)` where a sound and one of the font's own drums share a key (the drum wins).
    pub collisions: Vec<(usize, usize)>,
    /// Offsets of the voice layers whose transposition `t` now reads `64 * t` ([`voice_transposes`]).
    pub voice_layers: Vec<usize>,
}

/// The voice bank's layers that pick their sound from the second half of the sound list.
///
/// A sound-list note does not add the layer's transposition to its key the way a drum note does: it picks sound
/// `(layer transposition << 6) + key` (`AudioSeq_SeqLayerProcessScriptStep4`, `sfxId`). The voice bank uses that to reach
/// the sounds from 64 up (Navi's calls, the Kokiri's voices): their layers start with "transpose 1" (or 2, for the sounds from
/// 128) and a key below 64. As drums those would play sound `key + 1`, someone else's voice. So in each voice sound's layers
/// that start with "transpose t" the t reads `64 * t` (as a byte: 2 is 128, which `psx_seq`'s wrapping key arithmetic adds as
/// 128), which makes the drum key the sound-list index. Only the voice bank's layers are touched:
/// they are reached from the voice bank's table (the handler's `dyntbl` before its `dyncall`), each entry's channel script
/// loads them with `ldlayer`, and they lie after the table, with the entries' own scripts (the sequence scan does not follow
/// the table's dynamic calls, so it cannot name them).
fn voice_transposes(seq: &mut [u8]) -> Result<Vec<usize>, String> {
    /// `ldchan 14, voicebank_handler_1`: the voice bank's channel (bank 6) in the sequence's head.
    const VOICE_LDCHAN: u8 = 0x9E;
    /// Voice sounds in the bank's table.
    const VOICE_ENTRIES: usize = 128;
    let be16 = |b: &[u8], at: usize| -> Option<usize> { Some(usize::from(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]))) };
    let ld = (0..64).find(|&i| seq[i] == VOICE_LDCHAN).ok_or("no voice bank channel")?;
    let handler = be16(seq, ld + 1).ok_or("short sequence")?;
    // The handler's table: the `dyntbl` (0xC2) directly before its `dyncall` (0xE4).
    let table = (handler..handler + 0x60)
        .find(|&i| seq.get(i) == Some(&0xC2) && seq.get(i + 3) == Some(&0xE4))
        .and_then(|i| be16(seq, i + 1))
        .ok_or("no voice bank table")?;
    let mut out = Vec::new();
    for e in 0..VOICE_ENTRIES {
        let script = be16(seq, table + 2 * e).ok_or("short voice table")?;
        // The entry's channel script up to its `end`: every `ldlayer` (0x88..=0x8B, address) into a layer start.
        let mut at = script;
        while at + 2 < seq.len() && seq[at] != 0xFF && at < script + 0x40 {
            if (0x88..=0x8B).contains(&seq[at]) {
                if let Some(l) = be16(seq, at + 1).filter(|&l| l > table) {
                    if seq.get(l) == Some(&0xC2) && matches!(seq.get(l + 1), Some(1..=3)) && !out.contains(&l) {
                        out.push(l);
                    }
                }
            }
            at += 1;
        }
    }
    for &l in &out {
        seq[l + 1] *= 64;
    }
    Ok(out)
}

/// The cartridge's audio data with every effects soundfont's sound list as its drum list and the
/// effects sequence's sound-list instrument switched to the drum list.
///
/// # Errors
/// If a table is short.
pub fn as_drums(data: &AudioData) -> Result<(AudioData, Patched), String> {
    let mut audiobank = data.audiobank.clone();
    let mut font_table = AudioTable { entries: data.font_table.entries.clone() };
    let mut patched = Patched::default();
    let fonts = data.fonts_of_sequence(GENERAL_SFX).map_err(|e| e.to_string())?;
    for &font in &fonts {
        let font = usize::from(font);
        let Some(e) = data.font_table.resolve(font).copied() else {
            return Err(format!("soundfont {font}: no table row"));
        };
        let start = e.rom_addr as usize;
        let mut raw = data.audiobank.get(start..start + e.size as usize).ok_or("soundfont out of range")?.to_vec();
        let n_drum = usize::from(e.s2 & 0xff);
        let n_sfx = usize::from(e.s3);
        let sfx_list = be32(&raw, 4).ok_or("short soundfont")? as usize;
        if sfx_list == 0 || n_sfx == 0 {
            continue;
        }
        // A font with drums of its own keeps them on their keys; its sounds take the keys above.
        // A sound on one of those keys could not be told from the drum, so that is refused.
        let drum_list = be32(&raw, 0).ok_or("short soundfont")? as usize;
        let n_own = if drum_list == 0 { 0 } else { n_drum };
        for i in 0..n_own.min(n_sfx) {
            if be32(&raw, sfx_list + 8 * i).ok_or("short sound list")? != 0 && be32(&raw, drum_list + 4 * i).ok_or("short drum list")? != 0 {
                patched.collisions.push((font, i));
            }
        }
        let n = n_sfx.max(n_own).min(KEYS);
        raw.resize(raw.len().div_ceil(16) * 16, 0);
        let env_at = raw.len();
        for (delay, arg) in DEFAULT_ENVELOPE {
            raw.extend_from_slice(&delay.to_be_bytes());
            raw.extend_from_slice(&arg.to_be_bytes());
        }
        let list_at = raw.len();
        let drums_at = list_at + 4 * n;
        for i in 0..n {
            let own = if i < n_own { be32(&raw, drum_list + 4 * i).ok_or("short drum list")? } else { 0 };
            let sample = if i < n_sfx { be32(&raw, sfx_list + 8 * i).ok_or("short sound list")? } else { 0 };
            let ptr = if own != 0 { own } else if sample != 0 { (drums_at + 16 * i) as u32 } else { 0 };
            raw.extend_from_slice(&ptr.to_be_bytes());
        }
        for i in 0..n {
            let tuned = sfx_list + 8 * i.min(n_sfx.saturating_sub(1));
            let pair: [u8; 8] = raw.get(tuned..tuned + 8).ok_or("short sound list")?.try_into().map_err(|_| "short")?;
            raw.extend_from_slice(&[DEFAULT_DECAY, CENTRE, 0, 0]);
            raw.extend_from_slice(&pair);
            raw.extend_from_slice(&(env_at as u32).to_be_bytes());
        }
        raw[0..4].copy_from_slice(&(list_at as u32).to_be_bytes());
        let row = font_table.entries.iter().position(|r| r.rom_addr == e.rom_addr && r.size == e.size).ok_or("soundfont row")?;
        let at = audiobank.len().div_ceil(16) * 16;
        audiobank.resize(at, 0);
        audiobank.extend_from_slice(&raw);
        let r = &mut font_table.entries[row];
        r.rom_addr = at as u32;
        r.size = raw.len() as u32;
        r.s2 = (r.s2 & 0xff00) | n as u16;
        patched.fonts.push((font, n));
    }

    let mut audioseq = data.audioseq.clone();
    let e = data.seq_table.resolve(GENERAL_SFX).ok_or("no effects sequence")?;
    let (s, len) = (e.rom_addr as usize, e.size as usize);
    let seq = audioseq.get_mut(s..s + len).ok_or("effects sequence out of range")?;
    // Channel "set instrument" is 0xC1, layer "set instrument" 0xC6; both take one byte.
    for at in 0..len.saturating_sub(1) {
        if matches!(seq[at], 0xC1 | 0xC6) && seq[at + 1] == 0x7E {
            seq[at + 1] = 0x7F;
            patched.sites.push(at);
        }
    }
    patched.voice_layers = voice_transposes(seq)?;
    Ok((
        AudioData {
            code: data.code.clone(),
            audioseq,
            audiobank,
            audiotable: data.audiotable.clone(),
            seq_table: AudioTable { entries: data.seq_table.entries.clone() },
            font_table,
            bank_table: AudioTable { entries: data.bank_table.entries.clone() },
        },
        patched,
    ))
}

/// Refuse the patched data if a sound in `ids` that plays at all from the cartridge's own data plays
/// differently from the patched data (a sound with a sound-list voice beside its other voices, or a byte
/// the patch took for "set instrument 0x7E" that was something else). A sound that is silent from the
/// cartridge's data (all of it on the sound list) is what the patch is for.
///
/// # Errors
/// Names the first sound that changed.
pub fn check(original: &AudioData, patched: &AudioData, ids: &[u16]) -> Result<(), String> {
    use psx_seq_cook::sfx::EffectProbe;
    let a = EffectProbe::new(original).map_err(|e| e.to_string())?;
    let b = EffectProbe::new(patched).map_err(|e| e.to_string())?;
    for &id in ids {
        let va = a.play(id).map_err(|e| e.to_string())?;
        if va.is_empty() {
            continue;
        }
        let vb = b.play(id).map_err(|e| e.to_string())?;
        let key = |p: &EffectProbe, v: &psx_seq_cook::sfx::EffectVoice| {
            let s = p.sources()[v.source];
            (s.font, s.table_off, v.pitch_q12, v.left, v.right, v.looped, v.released_after, v.starts_after)
        };
        let ka: Vec<_> = va.iter().map(|v| key(&a, v)).collect();
        let kb: Vec<_> = vb.iter().map(|v| key(&b, v)).collect();
        if ka != kb {
            return Err(format!("sound {id:#06x} changed under the sound-list patch: {ka:?} -> {kb:?}"));
        }
    }
    Ok(())
}

/// Like [`check`], for sounds cooked from the patched data whose plain cook is short: the plain probe stops a script at its
/// first sound-list note (muted), so the voices after it are missing and the one before it is let go early. Every voice the
/// plain probe gives (its sample and pitch) must still be there; the patch may add voices and move releases.
///
/// # Errors
/// If a sound lost a voice under the patch.
pub fn check_adds_only(original: &AudioData, patched: &AudioData, ids: &[u16]) -> Result<(), String> {
    use psx_seq_cook::sfx::EffectProbe;
    let a = EffectProbe::new(original).map_err(|e| e.to_string())?;
    let b = EffectProbe::new(patched).map_err(|e| e.to_string())?;
    for &id in ids {
        let va = a.play(id).map_err(|e| e.to_string())?;
        let vb = b.play(id).map_err(|e| e.to_string())?;
        let key = |p: &EffectProbe, v: &psx_seq_cook::sfx::EffectVoice| {
            let s = p.sources()[v.source];
            (s.font, s.table_off, v.pitch_q12)
        };
        let kb: Vec<_> = vb.iter().map(|v| key(&b, v)).collect();
        for v in &va {
            let k = key(&a, v);
            if !kb.contains(&k) {
                return Err(format!("sound {id:#06x} lost a voice under the sound-list patch: {k:?}"));
            }
        }
    }
    Ok(())
}

/// `oot-extract <rom> --sfx-probe <segments.csv> <id>...`: what each sound plays, from the cartridge's
/// data and from the patched data.
pub fn report(data: &AudioData, ids: &[u16]) -> Result<String, String> {
    use psx_seq_cook::sfx::EffectProbe;
    use std::fmt::Write;
    let (patched_data, patched) = as_drums(data)?;
    let mut out = String::new();
    let fonts = data.fonts_of_sequence(GENERAL_SFX).map_err(|e| e.to_string())?;
    writeln!(out, "effects sequence fonts {fonts:?}; sound lists as drums {:?}; 0x7E sites {}; key collisions {:?}; voice layers transposed to 64 {:x?}", patched.fonts, patched.sites.len(), patched.collisions, patched.voice_layers).ok();
    for &f in &fonts {
        let font = data.font(usize::from(f)).map_err(|e| e.to_string())?;
        writeln!(out, "  font {f}: {} instruments, {} drums, {} sounds, {} samples", font.instruments.len(), font.drums.len(), font.sfx.len(), font.samples.len()).ok();
    }
    let a = EffectProbe::new(data).map_err(|e| e.to_string())?;
    let b = EffectProbe::new(&patched_data).map_err(|e| e.to_string())?;
    for &id in ids {
        for (label, p) in [("cart", &a), ("list", &b)] {
            let voices = p.play(id).map_err(|e| e.to_string())?;
            write!(out, "{id:#06x} {label}: {} voice(s)", voices.len()).ok();
            for v in &voices {
                let s = p.sources()[v.source];
                write!(
                    out,
                    " [font {} @{:#x} pcm {} pitch {} L{} R{} start {} rel {:?}{}]",
                    s.font, s.table_off, s.pcm_len, v.pitch_q12, v.left, v.right, v.starts_after, v.released_after,
                    if v.looped { " loop" } else { "" }
                )
                .ok();
            }
            writeln!(out).ok();
        }
        // The same sound followed for 1500 updates (8.3 s), as the nightmare's long probe does.
        let long = crate::nightmare_sfx::NatureProbe::general(&patched_data)?;
        let recs = long.run(&[(0, &crate::nightmare_sfx::sfx_request(id))], 1500)?;
        write!(out, "{id:#06x} long:").ok();
        for r in &recs {
            write!(out, " [@{:#x} pitch {} start {} rel {:?}]", r.adpcm_off, r.pitch, r.start, r.released.map(|e| e - r.start)).ok();
            if r.pitches.iter().any(|p| p.1 != r.pitch) {
                write!(out, " pitches {:?}", r.pitches.iter().step_by(8).collect::<Vec<_>>()).ok();
            }
            if std::env::var_os("OOT_SFX_LEVELS").is_some() {
                write!(out, " levels {:?}", r.levels.iter().collect::<Vec<_>>()).ok();
            }
        }
        writeln!(out).ok();
    }
    Ok(out)
}
