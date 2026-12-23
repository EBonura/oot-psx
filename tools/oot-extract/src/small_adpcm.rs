//! The cartridge's 2-bit ADPCM samples, rewritten as the 4-bit VADPCM the SDK's cook decodes.
//!
//! A sample header's codec field says how its frames are packed: `CODEC_ADPCM` (a header byte and eight bytes of
//! sixteen 4-bit residuals, 9 bytes for 16 samples) or `CODEC_SMALL_ADPCM` (a header byte and four bytes of sixteen
//! 2-bit residuals, 5 bytes; `AudioSynth_ProcessNote` decodes them with `aADPCMdec` and the short flag). The SDK's cook
//! (`psx_seq_cook`) reads every sample as 9-byte frames, so a 2-bit sample came out as noise: 45 instruments and 39 sound-list
//! entries of the second effects soundfont and 6 instruments of the first, which most enemy sounds (the Deku Babas', the
//! Skulltulas', Gohma's and her larvae's) and a few event sounds (the Deku Tree's death cry, Farore's light, the tree's doors and
//! web) play. The voices (Navi's, Link's, the Kokiri's) are 4-bit: the first soundfont's sound list.
//!
//! Without touching the SDK, [`as_vadpcm`] hands the cook a copy of the audio data where each 2-bit sample is a 4-bit one
//! that decodes to the same values: the 2-bit decoder places a residual `v` (-2..=1) two bits higher than the 4-bit one
//! (`v << (shift + 2)` against `n << shift`), so the same predictor page with the residual `v` and the shift raised by
//! two (at most 14, where the 2-bit decoder stops growing) gives every sample unchanged. The new frames go after the
//! sample table data; the header's address and size point at them. Nothing else moves.
//!
//! Every sample is rewritten whole. [`FULL_LENGTH`] `false` keeps only the frames the cook read from it before (its byte size over
//! 9: the first 5/9 of the sound, and a loop past the end for a looped one), each set's SPU RAM as before the fix.

use psx_seq_cook::n64::AudioData;

/// `CODEC_ADPCM` and `CODEC_SMALL_ADPCM` (the header word's top four bits).
const CODEC_ADPCM: u32 = 0;
const CODEC_SMALL_ADPCM: u32 = 3;
/// Rewrite whole samples (`true`), or only the frames the cook used to read (`false`, the same SPU RAM as before).
const FULL_LENGTH: bool = true;

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// One 5-byte 2-bit frame as a 9-byte 4-bit frame that decodes to the same 16 samples.
pub fn frame_to_vadpcm(small: &[u8; 5]) -> [u8; 9] {
    let shift = (small[0] >> 4).saturating_add(2).min(14);
    let mut out = [0u8; 9];
    out[0] = (shift << 4) | (small[0] & 15);
    for i in 0..16 {
        let code = (small[1 + i / 4] >> (6 - 2 * (i % 4))) & 3;
        // Sign-extend the 2-bit residual into a 4-bit one.
        let n = if code >= 2 { code | 0b1100 } else { code };
        out[1 + i / 2] |= if i % 2 == 0 { n << 4 } else { n };
    }
    out
}

/// Sample headers (offsets in the soundfont) every instrument, drum and sound of `raw` names.
fn sample_headers(raw: &[u8], instruments: usize, drums: usize, sounds: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut push = |p: Option<u32>| {
        if let Some(p) = p.filter(|&p| p != 0) {
            out.push(p as usize);
        }
    };
    for i in 0..instruments {
        if let Some(inst) = be32(raw, 8 + 4 * i).filter(|&p| p != 0) {
            for k in 0..3 {
                push(be32(raw, inst as usize + 8 + 8 * k));
            }
        }
    }
    if let Some(list) = be32(raw, 0).filter(|&p| p != 0) {
        for i in 0..drums {
            if let Some(drum) = be32(raw, list as usize + 4 * i).filter(|&p| p != 0) {
                push(be32(raw, drum as usize + 4));
            }
        }
    }
    if let Some(list) = be32(raw, 4).filter(|&p| p != 0) {
        for i in 0..sounds {
            push(be32(raw, list as usize + 8 * i));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The audio data with every 2-bit ADPCM sample of every soundfont rewritten as 4-bit VADPCM, and how many were.
///
/// # Errors
/// If a table or a sample is out of range.
pub fn as_vadpcm(data: &AudioData) -> Result<(AudioData, usize), String> {
    let mut audiobank = data.audiobank.clone();
    let mut audiotable = data.audiotable.clone();
    let mut done: Vec<(usize, u32)> = Vec::new();
    let mut fonts: Vec<(u32, u32, u16, u16, u16)> =
        data.font_table.entries.iter().filter(|e| e.size != 0).map(|e| (e.rom_addr, e.size, e.s1, e.s2, e.s3)).collect();
    fonts.sort_unstable();
    fonts.dedup();
    for (start, size, s1, s2, s3) in fonts {
        let (start, end) = (start as usize, start as usize + size as usize);
        let raw = data.audiobank.get(start..end).ok_or("soundfont out of range")?;
        let banks = [(s1 >> 8) as usize, (s1 & 0xff) as usize];
        for at in sample_headers(raw, usize::from(s2 >> 8), usize::from(s2 & 0xff), usize::from(s3)) {
            let w0 = be32(raw, at).ok_or("short sample header")?;
            if w0 >> 28 != CODEC_SMALL_ADPCM {
                continue;
            }
            let medium = ((w0 >> 26) & 3) as usize;
            let bank_id = *banks.get(medium).ok_or_else(|| format!("sample medium {medium}"))?;
            let bank = data.bank_table.resolve(bank_id).ok_or_else(|| format!("sample bank {bank_id}"))?;
            let addr = be32(raw, at + 4).ok_or("short sample header")?;
            let src = (bank.rom_addr + addr) as usize;
            let len = (w0 & 0x00FF_FFFF) as usize;
            let new_addr = match done.iter().find(|(s, _)| *s == src) {
                Some(&(_, a)) => a,
                None => {
                    let bytes = data.audiotable.get(src..src + len).ok_or("sample out of range")?;
                    audiotable.resize(audiotable.len().div_ceil(16) * 16, 0);
                    let a = u32::try_from(audiotable.len()).map_err(|e| e.to_string())? - bank.rom_addr;
                    let keep = if FULL_LENGTH { len / 5 } else { len / 9 };
                    for f in bytes.chunks_exact(5).take(keep) {
                        audiotable.extend_from_slice(&frame_to_vadpcm(f.try_into().map_err(|_| "short frame")?));
                    }
                    done.push((src, a));
                    a
                }
            };
            let frames = u32::try_from(if FULL_LENGTH { len / 5 } else { len / 9 }).map_err(|e| e.to_string())?;
            let w = (CODEC_ADPCM << 28) | (w0 & 0x0F00_0000) | (frames * 9);
            audiobank[start + at..start + at + 4].copy_from_slice(&w.to_be_bytes());
            audiobank[start + at + 4..start + at + 8].copy_from_slice(&new_addr.to_be_bytes());
        }
    }
    let n = done.len();
    Ok((
        AudioData {
            code: data.code.clone(),
            audioseq: data.audioseq.clone(),
            audiobank,
            audiotable,
            seq_table: data.seq_table.clone(),
            font_table: data.font_table.clone(),
            bank_table: data.bank_table.clone(),
        },
        n,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 2-bit decoder's residuals (`aADPCMdec` with the short flag): `v << (shift + 2)`, at most `v << 14`.
    fn small_residuals(f: &[u8; 5]) -> [i32; 16] {
        let shift = u32::from(f[0] >> 4);
        core::array::from_fn(|i| {
            let code = i32::from((f[1 + i / 4] >> (6 - 2 * (i % 4))) & 3);
            let v = if code >= 2 { code - 4 } else { code };
            v << (shift + 2).min(14)
        })
    }

    /// The 4-bit residuals as the SDK's VADPCM decoder reads them: `n << shift`.
    fn vadpcm_residuals(f: &[u8; 9]) -> [i32; 16] {
        let shift = u32::from(f[0] >> 4);
        core::array::from_fn(|i| {
            let b = f[1 + i / 2];
            let n = i32::from(if i % 2 == 0 { b >> 4 } else { b & 15 });
            (if n >= 8 { n - 16 } else { n }) << shift
        })
    }

    #[test]
    fn a_2bit_frame_becomes_a_4bit_frame_with_the_same_residuals_and_page() {
        for head in [0x00u8, 0x13, 0x5A, 0xA2, 0xB7, 0xC0, 0xF4] {
            for body in [[0u8; 4], [0xFF; 4], [0x1B, 0xE4, 0x93, 0x6C], [0x80, 0x40, 0x20, 0x01]] {
                let f = [head, body[0], body[1], body[2], body[3]];
                let v = frame_to_vadpcm(&f);
                assert_eq!(v[0] & 15, head & 15, "predictor page kept");
                assert_eq!(vadpcm_residuals(&v), small_residuals(&f), "frame {f:02x?}");
            }
        }
    }
}
