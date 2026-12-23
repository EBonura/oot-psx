//! What music the original assigns to a scene: the `SOUND_SETTINGS` command (0x15) of its header
//! (`Scene_CommandSoundSettings` in `z_scene.c`: byte 1 the audio spec, byte 6 the nature ambience
//! (night) id, byte 7 the sequence id), for the base header and every alternate header. Each line also gives the header's Navi quest
//! hint file (`SPECIAL_FILES`, 0x07, byte 1: `naviQuestHintFileId`, 0 none, 1 overworld, 2 dungeon), the manifest's `navi_hints`, and
//! its world map area (`MISC_SETTINGS`, 0x19, the low byte of the word at 4: `gSaveContext.worldMapArea`), the manifest's `map_area`.

use crate::rom::Rom;

const CMD_SIZE: usize = 8;
const CMD_END: u8 = 0x14;
const CMD_SPECIAL_FILES: u8 = 0x07;
const CMD_SOUND_SETTINGS: u8 = 0x15;
const CMD_ALTERNATE_HEADERS: u8 = 0x18;
const CMD_MISC_SETTINGS: u8 = 0x19;

/// One header's sound settings: `(audio spec, nature ambience id, sequence id)`.
fn sound_settings(scene: &[u8], header: usize) -> Option<(u8, u8, u8)> {
    let mut o = header;
    while o + CMD_SIZE <= scene.len() {
        match scene[o] {
            CMD_END => return None,
            CMD_SOUND_SETTINGS => return Some((scene[o + 1], scene[o + 6], scene[o + 7])),
            _ => o += CMD_SIZE,
        }
    }
    None
}

/// One header's `naviQuestHintFileId`.
fn navi_hints(scene: &[u8], header: usize) -> Option<u8> {
    let mut o = header;
    while o + CMD_SIZE <= scene.len() && scene[o] != CMD_END {
        if scene[o] == CMD_SPECIAL_FILES {
            return Some(scene[o + 1]);
        }
        o += CMD_SIZE;
    }
    None
}

/// One header's `worldMapArea` (`Scene_CommandMiscSettings`).
fn map_area(scene: &[u8], header: usize) -> Option<u8> {
    let mut o = header;
    while o + CMD_SIZE <= scene.len() && scene[o] != CMD_END {
        if scene[o] == CMD_MISC_SETTINGS {
            return Some(scene[o + 7]);
        }
        o += CMD_SIZE;
    }
    None
}

/// A report line per header of each named scene file.
pub fn report(rom: &Rom, scenes: &[&str]) -> String {
    let mut out = String::new();
    for name in scenes {
        let Ok(scene) = rom.file_by_name(&format!("{name}_scene")) else {
            out.push_str(&format!("{name}: no scene file\n"));
            continue;
        };
        let mut headers = vec![0usize];
        let mut layers = vec![0usize];
        let mut o = 0;
        while o + CMD_SIZE <= scene.len() && scene[o] != CMD_END {
            if scene[o] == CMD_ALTERNATE_HEADERS {
                let list = (u32::from_be_bytes([scene[o + 4], scene[o + 5], scene[o + 6], scene[o + 7]]) & 0x00FF_FFFF) as usize;
                for k in 0..8 {
                    let at = list + 4 * k;
                    if at + 4 > scene.len() {
                        break;
                    }
                    let ptr = (u32::from_be_bytes([scene[at], scene[at + 1], scene[at + 2], scene[at + 3]]) & 0x00FF_FFFF) as usize;
                    if ptr != 0 && ptr < scene.len() {
                        headers.push(ptr);
                        layers.push(k + 1);
                    }
                }
            }
            o += CMD_SIZE;
        }
        for (i, h) in headers.iter().enumerate() {
            if let Some(hints) = navi_hints(&scene, *h) {
                out.push_str(&format!("{name} layer {} (header {i}): navi hints {hints}\n", layers[i]));
            }
            if let Some(area) = map_area(&scene, *h) {
                out.push_str(&format!("{name} layer {} (header {i}): map area {area}\n", layers[i]));
            }
            match sound_settings(&scene, *h) {
                Some((spec, nature, seq)) => out.push_str(&format!("{name} layer {} (header {i}): spec {spec:#04x} nature {nature:#04x} seq {seq:#04x} ({seq})\n", layers[i])),
                None => out.push_str(&format!("{name} layer {} (header {i}): no sound settings\n", layers[i])),
            }
        }
    }
    out
}
