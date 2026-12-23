//! The Great Deku Tree's mouth bank (`TMB1`, read by `game/src/treemouth_bank.rs`): the mouth's
//! collision, the camera path of each of the four cutscenes, the five messages the cutscenes
//! show, and the four cutscene scripts themselves, all cut from the cartridge.
use crate::{col, cutscene, msg, rom::{Rom, Segments}};

/// `gDekuTreeMeetingCs`, `gDekuTreeChoiceCs`, `gDekuTreeMouthOpeningCs`, `gDekuTreeAskAgainCs`
/// (the order of `treemouth::Script`) inside the `ovl_Bg_Treemouth` overlay file, NTSC 1.2.
const SCRIPT_OFFSETS: [usize; 4] = [0x8f0, 0xd70, 0xff0, 0x1260];
/// The messages the scripts raise, in the order `treemouth_bank::Bank::message` indexes them.
const MESSAGES: [u16; 5] = [0x107d, 0x1015, 0x1016, 0x1017, 0x1018];

/// Length in bytes of the cutscene script at `offset`: its commands up to and including the
/// eight byte end marker. The command sizes are the ones the runtime's scanner steps by.
fn script_len(overlay: &[u8], offset: usize) -> Option<usize> {
    let word = |at: usize| -> Option<usize> {
        Some(u32::from_be_bytes(overlay.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    let count = word(offset)?;
    let mut at = offset + 8;
    for _ in 0..=count {
        let command = word(at)?;
        if command == u32::MAX as usize {
            overlay.get(at..at + 8)?;
            return Some(at + 8 - offset);
        }
        at = if matches!(command, 1 | 2 | 5 | 6) {
            let mut end = at + 12;
            loop {
                let flag = *overlay.get(end)?;
                overlay.get(end..end + 16)?;
                end += 16;
                if flag == 255 {
                    break end;
                }
            }
        } else if command == 0x3e8 || command == 0x2d {
            at + 16
        } else if command == 7 || command == 8 {
            at + 28
        } else {
            let entries = word(at + 4)?;
            let size = if matches!(command, 9 | 0x8c | 0x13) { 12 } else { 48 };
            at.checked_add(8 + entries.checked_mul(size)?)?
        };
    }
    None
}

/// Build the `TMB1` bank: 14 parts (collision, 4 cameras, 5 messages, 4 scripts), each padded to
/// a word.
pub fn extract_bank(rom: &Rom) -> Option<Vec<u8>> {
    let mut segs = Segments::new();
    segs.set(6, rom.file_by_name("object_spot04_objects").ok()?);
    let overlay = rom.file_by_name("ovl_Bg_Treemouth").ok()?;
    let mut parts = vec![col::extract_mouth_col(&segs)?];
    for offset in SCRIPT_OFFSETS {
        parts.push(cutscene::extract_cutscene_with_relative_cameras(&overlay, offset)?);
    }
    for id in MESSAGES {
        parts.push(msg::extract_dialogue(rom, id)?);
    }
    for offset in SCRIPT_OFFSETS {
        let length = script_len(&overlay, offset)?;
        parts.push(overlay.get(offset..offset + length)?.to_vec());
    }
    let mut out = b"TMB1".to_vec();
    for part in &parts {
        out.extend_from_slice(&u32::try_from(part.len()).ok()?.to_le_bytes());
    }
    for part in &parts {
        out.extend_from_slice(part);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::script_len;

    fn words(list: &[u32]) -> Vec<u8> {
        list.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    #[test]
    fn a_script_runs_to_its_end_marker() {
        // Header (count 2, frames), a destination (4 words), a text list of one entry (3 words),
        // then the end marker and its word.
        let script = words(&[
            2, 100, 0x3e8, 1, 2, 3, 0x13, 1, 0x107d_0001, 0x0002_0003, 0x0004_0000, u32::MAX, 0,
        ]);
        assert_eq!(script_len(&script, 0), Some(script.len()));
    }

    #[test]
    fn a_script_without_an_end_marker_is_refused() {
        let script = words(&[1, 100, 0x3e8, 1, 2, 3]);
        assert_eq!(script_len(&script, 0), None);
    }
}
