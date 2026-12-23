//! The original pause textures and equipment names. They stay in VRAM for the whole play session: uploaded at an area load from
//! one pack chunk (`ART_ID`: the 47 tiles of chunks 64..110 in order, then chunk 111's bank, as cooked), never read during play.

// The ROM extractor needs the format before it can write the bank below.
include!("pause_codec.rs");

/// Chunk 111's bank as cooked: its two joint tables are compiled into the Pause image (`JOINTS`), the names go to VRAM.
const BANK: &[u8] = include_bytes!("../../data/pause/chunk_111.opjp");
const _: () = assert!(BANK.len() == BANK_BYTES && BANK[0] == b'O' && BANK[1] == b'P' && BANK[2] == b'J' && BANK[3] == b'P'
    && BANK[4] == 2 && BANK[5] == 0 && BANK[6] == 24 && BANK[7] == 0);
const fn joints() -> [u8; JOINT_TABLE_BYTES - 8] {
    let mut out = [0u8; JOINT_TABLE_BYTES - 8];
    let mut i = 0;
    while i < out.len() {
        out[i] = BANK[8 + i];
        i += 1;
    }
    out
}
/// Link's two equipment-page poses (without and with the shield), 24 Vec3s each: read-only data of the Pause image.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.rodata")]
pub static JOINTS: [u8; JOINT_TABLE_BYTES - 8] = joints();
