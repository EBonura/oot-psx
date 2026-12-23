//! The gameplay messages: kept out of the resident image, in a text pack per object kit that loads with the kit.
//!
//! A kit's text pack (layout in `text_index.rs`, cooked by `tools/chunk-cp.rs --text-pack` from the OMSG files `make pack-assets` lists
//! for it) is one WORLD chunk read into the arena by `gameplay_objects::Models::load` with the rest of the kit, during the scene entry's
//! load. Opening a message is a binary search in RAM: no CD read, so the box opens on the frame of the press as it did when the table was
//! resident. A message added to a kit costs disc space and that kit's arena (which `make arena-check` charges to every phase of the
//! kit), never resident RAM. The Forest and House kits have separate packs. Their
//! messages are LZSS streams (`chunk-cp --text-pack-lzss`), decoded on open into a buffer the kit reserves with the pack
//! ([`admit`]), once per box as it opens.

use crate::message::Message;

/// Lookups in a kit's text pack since boot, and the text id of the last one (found or not): receipts for the journeys.
#[no_mangle]
pub static mut OOT_TEXT_OPENS: u32 = 0;
#[no_mangle]
pub static mut OOT_TEXT_LAST_ID: u32 = 0;

/// Message `id` from the kit's text pack (`Message_StartTextbox`'s lookup): `None` when the kit has no pack or the pack does not hold it.
#[inline(never)]
#[optimize(size)]
pub fn message(pack: Option<&'static [u8]>, id: u16) -> Option<Message<'static>> {
    // SAFETY: single-threaded writes of two receipt words.
    unsafe {
        OOT_TEXT_LAST_ID = u32::from(id);
        OOT_TEXT_OPENS += 1;
    }
    let pack = pack?;
    let bytes = if pack.starts_with(b"HTX1") {
        htx(pack, id)?
    } else {
        // SAFETY: `admit` reserved the decode buffer this pack's header asks for in the arena, where it lives as long as the pack (a
        // verbatim pack asks for none and gets an empty one); the game loop is single-threaded and one pack message is live at a time
        // (see `DECODE_BUFFER`).
        let buffer: &'static mut [u8] = unsafe {
            if DECODE_BUFFER.is_null() {
                &mut []
            } else {
                core::slice::from_raw_parts_mut(DECODE_BUFFER, crate::text_index::buffer_bytes(pack)?)
            }
        };
        crate::text_index::read(pack, id, buffer)?
    };
    Message::new(bytes)
}

/// The decode buffer of the loaded kit's compressed text pack (`admit`): every message [`message`] opens from that pack is decoded
/// into it, so a message stays valid until the next one opens. That is how the game uses them: every pack message goes to the one
/// open box (the talk's, the get-item's, a cutscene's or a choice's next line), which it replaces, and nothing reads the old one
/// after the new one opens; the chest's text probe runs only with no box open.
static mut DECODE_BUFFER: *mut u8 = core::ptr::null_mut();

/// A kit's text pack as `Models::load` reads it: reserves the pack's decode buffer (none for verbatim messages) in the arena just
/// above it, so it comes and goes with the kit (`make arena-check` charges it after the pack's chunk).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
#[optimize(size)]
pub fn admit(pack: &'static [u8]) -> Result<&'static [u8], crate::loader::LoadError> {
    let words = crate::text_index::buffer_bytes(pack).ok_or(crate::loader::LoadError::Format)? / 4;
    if words != 0 {
        let buffer = crate::loader::reserve_scene_words(words)?;
        // SAFETY: single-threaded write of the pointer `message` decodes through.
        unsafe { DECODE_BUFFER = buffer.as_mut_ptr().cast() };
    }
    Ok(pack)
}

/// Entry `id` of an `HTX1` bank (`oot-extract --msg-bank`: the Deku Tree's texts, read with its kit): "HTX1", the count, per entry its id,
/// two zero bytes and its length, then the entries in order, each padded to four bytes.
pub fn htx(bank: &'static [u8], id: u16) -> Option<&'static [u8]> {
    let count = psx_math::le::get_u32(bank, 4)? as usize;
    let mut offset = 8 + count * 8;
    for index in 0..count {
        let at = 8 + index * 8;
        let len = psx_math::le::get_u32(bank, at + 4)? as usize;
        if psx_math::le::get_u16(bank, at)? == id {
            return bank.get(offset..offset + len);
        }
        offset += (len + 3) & !3;
    }
    None
}

/// The pseudo text id of the Deku Tree's Navi spots in its `HTX1` bank (`navi::elf_msg`).
pub const ELF_SPOTS: u16 = 0xFFFF;
