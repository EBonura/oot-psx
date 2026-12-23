//! The game's 8-byte voice row ([`sfx_row::read`], `game/src/sfx_row.rs`) against the cooked 10-byte row it replaced:
//! every voice of every resident (OSFB) and area or cutscene (OSFX) table in the cooked audio must read back the same.

#[cfg(test)]
#[path = "../../../game/src/sfx_row.rs"]
mod sfx_row;

#[cfg(test)]
mod tests {
    use super::sfx_row::{read, starts, LOOPED};
    use std::path::PathBuf;

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    /// The row as the game read it before the 8-byte form: sample, looped, pitch, left, right, released, starts.
    type Fields = (u8, bool, u16, u8, u8, u16, u16);

    fn old(v: &[u8]) -> Fields {
        (v[0], v[1] & 1 != 0, u16_at(v, 2), v[4], v[5], u16_at(v, 6), u16_at(v, 8))
    }

    /// The row as the game reads it now: [`read`], and for an OSFX row (`wide`) the full start ([`starts`]).
    fn new(v: &[u8], wide: bool) -> Fields {
        let r = read(v);
        let start = if wide { starts(v) } else { u16::from(r.starts) };
        (r.sample & !LOOPED, r.sample & LOOPED != 0, r.pitch_q12, r.left, r.right, r.released, start)
    }

    /// The voice rows of the OSFB at the start of `b`.
    fn osfb_rows(b: &[u8]) -> Vec<&[u8]> {
        assert_eq!((&b[..4], u16_at(b, 4)), (&b"OSFB"[..], 2));
        let (samples, effects) = (usize::from(u16_at(b, 6)), usize::from(u16_at(b, 8)));
        let mut at = 12 + 8 * samples;
        let mut rows = Vec::new();
        for _ in 0..effects {
            let count = usize::from(b[at + 2]);
            at += 4;
            for _ in 0..count {
                rows.push(&b[at..at + 10]);
                at += 10;
            }
        }
        rows
    }

    /// The voice rows of the OSFX table at the start of `t`.
    fn osfx_rows(t: &[u8]) -> Vec<&[u8]> {
        let version = u16_at(t, 4);
        assert!((1..=2).contains(&version));
        let (samples, effects, voices) = (usize::from(t[6]), usize::from(t[7]), usize::from(t[8]));
        let at = 16 + 8 * samples + 6 * effects;
        t[at..at + 12 * voices].chunks(12).collect()
    }

    #[test]
    #[ignore = "reads the cooked audio (OOT_AUDIO, default data/audio)"]
    fn every_cooked_voice_row_reads_the_same_in_8_bytes() {
        let dir = std::env::var_os("OOT_AUDIO").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/audio")));
        let mut names: Vec<_> = std::fs::read_dir(&dir).expect("cooked audio").map(|e| e.unwrap().path()).collect();
        names.sort();
        let (mut tables, mut rows) = (0, 0);
        for path in names {
            // Not cooked any more and not on the disc (the Makefile packs forest_play_live.osfx).
            if path.file_name().is_some_and(|n| n == "forest_play.osfx") {
                continue;
            }
            let b = std::fs::read(&path).unwrap();
            let mut found = Vec::new();
            if b.starts_with(b"OSFB") {
                found.extend(osfb_rows(&b).into_iter().map(|v| (v, false)));
                tables += 1;
            }
            // OSFX tables: their own files, the cutscene and area tables carried in a music bank, the ocarina's.
            for at in (0..b.len().saturating_sub(16)).filter(|&i| &b[i..i + 4] == b"OSFX" && matches!(u16_at(&b, i + 4), 1 | 2)) {
                found.extend(osfx_rows(&b[at..]).into_iter().map(|v| (v, true)));
                tables += 1;
            }
            for &(v, wide) in &found {
                assert_eq!(new(v, wide), old(v), "{}: row {v:02x?}", path.display());
            }
            rows += found.len();
        }
        eprintln!("{tables} tables, {rows} voice rows read the same");
        assert!(tables > 0 && rows > 0);
    }
}
