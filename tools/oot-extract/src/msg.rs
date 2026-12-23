//! OMSG: extract OoT NES (English) text messages from the ROM.
//!
//! The message ENTRY TABLE `sNesMessageEntryTable` lives in the `code` segment:
//! an array of `MessageTableEntry { u16 textId; u8 typePos; const char* segment }`
//! (8 bytes each on N64, terminated by `textId == 0xFFFF`; see
//! `third_party/oot/src/code/z_message.c`). The decomp's own metadata gives both
//! addresses for ntsc-1.2: `config.yml` puts `sNesMessageEntryTable` at VRAM
//! `0x8010F13C`, and `segments.csv` loads `code` at VRAM `0x800116E0`, so the
//! table starts at `code` file offset `0xFDA5C`.
//!
//! Each entry's `segment` is the message's (segment) address; following
//! `Message_FindMessageNES`, the byte offset of a message inside
//! `nes_message_data_static` is `segment_i - segment_0` (only the deltas matter,
//! so the absolute base is irrelevant). The raw bytes are the NES charset:
//! `0x20..0x7E` render as ASCII, `0x01..0x1F` are control codes (each consuming a
//! known number of argument bytes), `0x02` ends the message and `0x04` breaks to
//! the next box. See `third_party/oot/include/message_data_fmt.h`.

use crate::n64::{be_u16, be_u32};
use crate::rom::Rom;

/// `code` VRAM load base (`baseroms/ntsc-1.2/segments.csv`: `code,800116E0`).
const CODE_VRAM_BASE: u32 = 0x8001_16E0;
/// `sNesMessageEntryTable` VRAM address (decomp `baseroms/ntsc-1.2/config.yml`).
const NES_TABLE_VADDR: u32 = 0x8010_F13C;
const ENTRY_SIZE: usize = 8;

struct Entry {
    text_id: u16,
    type_pos: u8,
    seg: u32,
}

/// Read `sNesMessageEntryTable` from the (decompressed) `code` file. Returns
/// `None` if the derived offset doesn't land on a plausible table (too few
/// entries, or it runs away without a terminator), guarding a wrong address.
fn read_table(code: &[u8]) -> Option<Vec<Entry>> {
    let base = (NES_TABLE_VADDR - CODE_VRAM_BASE) as usize;
    let mut entries = Vec::new();
    let mut o = base;
    while o + ENTRY_SIZE <= code.len() {
        let text_id = be_u16(code, o);
        if text_id == 0xFFFF {
            break; // table terminator `{ 0xFFFF, 0, NULL }`
        }
        entries.push(Entry {
            text_id,
            type_pos: code[o + 2],
            seg: be_u32(code, o + 4),
        });
        o += ENTRY_SIZE;
        if entries.len() > 4096 {
            return None; // runaway: the offset is wrong
        }
    }
    // The real NES table has ~1500 entries; far fewer means a bad offset.
    if entries.len() < 256 {
        return None;
    }
    Some(entries)
}

/// Argument bytes consumed by a message control code (`0x01..0x1F`), per
/// `message_data_fmt.h`. Codes not listed take no argument bytes.
fn ctrl_args(b: u8) -> usize {
    match b {
        0x05 | 0x06 | 0x0C | 0x0E | 0x13 | 0x14 | 0x1E => 1, // COLOR/SHIFT/.../ICON/SPEED/HIGHSCORE
        0x07 | 0x11 | 0x12 => 2,                             // TEXTID / FADE2 / SFX
        0x15 => 3,                                           // BACKGROUND
        _ => 0,
    }
}

/// Line bytes the runtime reads as more than a glyph (`game/src/message_data.rs` names the same values). The NES button
/// and stick glyphs 0xA0..0xAA become 0x01..0x0B (`nes_font_static` has no 0xAB); `MESSAGE_SHIFT` is 0x0D and its
/// pixel count (below 0x80); the item icon's place is 0x0E; `MESSAGE_NAME` is eight slots 0x18..0x1F, one per character of the save's name.
const GLYPH_FIRST: u8 = 0xA0;
const GLYPH_LAST: u8 = 0xAA;
const TOKEN_GLYPH_BASE: u8 = 0x01;
const TOKEN_SHIFT: u8 = 0x0D;
const TOKEN_ITEM_ICON: u8 = 0x0E;
const TOKEN_NAME: u8 = 0x18;
/// `MESSAGE_TIME` (0x1F): five pairs, this byte then the place 0..5, the runtime prints "hh:mm" from the day time there.
const TOKEN_TIME: u8 = 0x0C;
const TOKEN_SKULL: u8 = 0x0F;
const TIME_PLACES: u8 = 5;
const NAME_SLOTS: u8 = 8;

/// The slice has no fishing or racing minigames. Their scores still have the
/// new-save values, unlike the token count which comes from the inventory.
fn new_save_value_text(score: u32) -> &'static str {
    match score {
        0x00..=0x02 => "0",
        0x03 | 0x04 | 0x06 => "00\"00\"",
        _ => "", // HS_UNK_05 and unknown ids print nothing
    }
}

/// A native page boundary, retained for the runtime continuation state.
#[derive(Debug)]
struct Page {
    text_id: u16,
    type_pos: u8,
    terminal: u8,
    argument: u16,
    unskippable: bool,
    /// The message's sound (`MESSAGE_SFX`) and the line character it sits before: `Message_DrawText` plays the first
    /// one of a text id (`sMessageHasSetSfx`) as the text reaches it.
    sfx: Option<(u16, u16)>,
    /// `MESSAGE_ITEM_ICON`'s item id (`Message_LoadItemIcon`) and its icon as a 32x32 OSPR.
    icon: Option<(u8, Vec<u8>)>,
    lines: Vec<String>,
    timing: Vec<u16>,
}

/// The type-in clock of one box, as `Message_DrawText` keeps it: each decoded element (a character, or a control code with its
/// argument bytes) is one step of `textDelay + 1` frames, NEWLINE and the codes that draw nothing included (after the draw loop
/// `textDrawPos = i + 1`). `MESSAGE_TEXT_SPEED` sets `textDelay` while it is drawn, but the timer reloaded when it was reached
/// still holds the old delay, so the new speed paces the steps from the second element after it. `MESSAGE_QUICKTEXT_ENABLE`
/// jumps the draw position to the end of the quick run one frame after it is reached; the run shows the frame after that.
struct Reveal {
    ticks: u16,
    speed: u16,
    pending: Option<u16>,
    /// The frame a quick run's characters show at, while one is open.
    quick: Option<u16>,
}

impl Reveal {
    const NEW: Reveal = Reveal { ticks: 0, speed: 1, pending: None, quick: None };

    /// The frame the next element shows at.
    fn step(&mut self) -> Option<u16> {
        if let Some(at) = self.quick {
            return Some(at);
        }
        self.ticks = self.ticks.checked_add(self.speed)?;
        if let Some(speed) = self.pending.take() {
            self.speed = speed;
        }
        Some(self.ticks)
    }
}

/// The icon cook `decode_pages` asks for an item's picture.
type IconSource<'a> = &'a dyn Fn(u8) -> Option<Vec<u8>>;

/// Decode native boxes without treating control arguments as message bytes.
/// Layout uses the ROM's own newlines and the proportional NES font; wrapping
/// by a fixed character count can turn a four-line native box into hidden text.
fn decode_pages(bytes: &[u8], text_id: u16, type_pos: u8, icons: IconSource) -> Option<Vec<Page>> {
    let mut pages = Vec::new();
    let mut lines = vec![String::new()];
    let mut unskippable = false;
    let mut sfx = None;
    let mut sfx_set = false;
    let mut icon = None;
    let mut reveal = Reveal::NEW;
    let mut timing = Vec::new();
    let mut choice_first_line = None;
    let mut choice_count = 2usize;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        let count = ctrl_args(b);
        let args = bytes.get(i..i + count)?;
        i += count;
        match b {
            0x00 => {}
            0x01 => {
                lines.push(String::new());
                reveal.step()?;
            }
            0x08 => {
                reveal.step()?;
                reveal.quick = Some(reveal.ticks.checked_add(1)?);
            }
            0x09 => {
                reveal.quick = None;
                reveal.step()?;
            }
            0x14 => {
                reveal.step()?;
                reveal.pending = Some(args[0] as u16 + 1);
            }
            0x1A => {
                unskippable = true;
                reveal.step()?;
            }
            0x0F => {
                // `Message_Decode` writes the save's name here, one character per decoded byte: eight slots the
                // runtime fills from the save (and skips past the name's end without spending their ticks).
                for slot in 0..NAME_SLOTS {
                    lines.last_mut()?.push((TOKEN_NAME + slot) as char);
                    timing.push(reveal.step()?);
                }
            }
            0x19 | 0x1F => {
                // MESSAGE_TOKENS and MESSAGE_TIME. One paired token per printed character.
                // Unused number places cost no ticks, like unused name slots.
                let (token, count) = if b == 0x19 { (TOKEN_SKULL, 3) } else { (TOKEN_TIME, TIME_PLACES) };
                for place in 0..count {
                    let line = lines.last_mut()?;
                    line.push(token as char);
                    line.push(place as char);
                    let at = reveal.step()?;
                    timing.push(at);
                    timing.push(at);
                }
            }
            0x1E => {
                for c in new_save_value_text(args[0].into()).chars() {
                    lines.last_mut()?.push(c);
                    timing.push(reveal.step()?);
                }
            }
            0x12 => {
                reveal.step()?;
                if !sfx_set {
                    sfx_set = true;
                    let at = lines.iter().map(|l| l.len()).sum::<usize>();
                    sfx = Some((u16::from_be_bytes([args[0], args[1]]), u16::try_from(at).ok()?));
                }
            }
            0x06 => {
                // `Message_DrawText` moves the pen `textPosX += shift` in the same step.
                if args[0] >= 0x80 {
                    eprintln!("msg {text_id:04x}: shift {} past the line encoding", args[0]);
                    return None;
                }
                let line = lines.last_mut()?;
                line.push(TOKEN_SHIFT as char);
                line.push(args[0] as char);
                let at = reveal.step()?;
                timing.push(at);
                timing.push(at);
            }
            0x13 => {
                let picture = icons(args[0]).or_else(|| {
                    eprintln!("msg {text_id:04x}: no icon for item {:#04x}", args[0]);
                    None
                })?;
                icon = Some((args[0], picture));
                lines.last_mut()?.push(TOKEN_ITEM_ICON as char);
                timing.push(reveal.step()?);
            }
            GLYPH_FIRST..=GLYPH_LAST => {
                lines.last_mut()?.push((b - GLYPH_FIRST + TOKEN_GLYPH_BASE) as char);
                timing.push(reveal.step()?);
            }
            0x1B | 0x1C => {
                // `MESSAGE_TWO_CHOICE` / `MESSAGE_THREE_CHOICE`: the option lines follow, one each.
                if choice_first_line.is_some() || !lines.last()?.is_empty() {
                    eprintln!("msg {text_id:04x}: choice control is not a fresh option line");
                    return None;
                }
                choice_first_line = Some(lines.len() - 1);
                choice_count = if b == 0x1C { 3 } else { 2 };
                reveal.step()?;
            }
            0x0D | 0x10 | 0x11 => {
                eprintln!(
                    "msg {text_id:04x}: unsupported flow control {b:02x} at {}",
                    i - count - 1
                );
                return None;
            }
            0x02 | 0x04 | 0x07 | 0x0A | 0x0B | 0x0C | 0x0E => {
                while lines.len() > 1 && lines.last()?.trim().is_empty() {
                    lines.pop();
                }
                if lines.len() > 4 || lines.iter().any(|l| l.len() > 255) {
                    return None;
                }
                let mut argument = match b {
                    0x07 => u16::from_be_bytes([args[0], args[1]]),
                    0x0C | 0x0E => args[0] as u16,
                    _ => 0,
                };
                let terminal = if let Some(first) = choice_first_line {
                    if b != 0x02 || first + choice_count != lines.len()
                        || lines[first..].iter().any(|line| line.is_empty()) {
                        eprintln!("msg {text_id:04x}: unsupported choice page boundary");
                        return None;
                    }
                    argument = ((first as u16) << 8) | choice_count as u16;
                    0x1b
                } else if b == 0x0E { 0x0C } else { b };
                // These English labels describe the old hardware. Keep the
                // byte count so each existing reveal and cue index survives.
                // Free play uses A, C-up and all three assignable keys.
                for line in &mut lines {
                    let label = match (text_id, line.as_str()) {
                        (0x4A, "with \x13\x7f\x10 and the four \x16\x02 Buttons\x10. ") =>
                            "using the buttons \x13\x7f\x10, \x16\x06\x10 and \x16\x02\x10.",
                        (0x1036, "The three yellow icons in the ") => "The three item slots near the ",
                        _ => continue,
                    };
                    assert_eq!(line.len(), label.len());
                    *line = label.into();
                }
                pages.push(Page {
                    text_id,
                    type_pos,
                    terminal,
                    argument,
                    unskippable,
                    sfx: sfx.take(),
                    icon: icon.take(),
                    lines: core::mem::replace(&mut lines, vec![String::new()]),
                    timing: core::mem::take(&mut timing),
                });
                unskippable = false;
                reveal = Reveal::NEW;
                if b != 0x04 && b != 0x0C && b != 0x0E {
                    return Some(pages);
                }
            }
            0x05 if (0x40..=0x47).contains(&args[0]) => {
                // `TEXT_COLOR_*`: one reserved byte 0x10..0x17 in the line (default, red, adjustable green, blue, light blue, pink,
                // yellow, black); the runtime changes colour there and advances nothing. It owns a timing slot so the typed-in
                // character index of `timing` keeps matching the line's bytes.
                lines.last_mut()?.push((0x10 + (args[0] - 0x40)) as char);
                timing.push(reveal.step()?);
            }
            0x20..=0x7E | 0x9F => {
                // OMSG3 encodes the original A glyph as one reserved byte.
                lines.last_mut()?.push(if b == 0x9f { '\x7f' } else { b as char });
                timing.push(reveal.step()?);
            }
            _ => {} // Existing ASCII slice: styling and special glyphs are separate work.
        }
    }
    None // A truncated stream must not manufacture an END boundary.
}

fn extract_pages(table: &[Entry], data: &[u8], text_id: u16, icons: IconSource) -> Result<Vec<Page>, String> {
    let base = table.first().ok_or("empty message table")?.seg;
    let mut id = text_id;
    let mut visited = Vec::new();
    let mut pages = Vec::new();
    loop {
        if visited.contains(&id) || visited.len() >= 64 {
            visited.push(id);
            return Err(format!(
                "cyclic or overlong TEXTID chain: {}",
                chain(&visited)
            ));
        }
        visited.push(id);
        let idx = table
            .iter()
            .position(|e| e.text_id == id)
            .ok_or_else(|| format!("missing TEXTID target in chain {}", chain(&visited)))?;
        let start = table[idx]
            .seg
            .checked_sub(base)
            .ok_or("invalid message start")? as usize;
        let end = table
            .get(idx + 1)
            .map(|e| e.seg.checked_sub(base).map(|o| o as usize))
            .unwrap_or(Some(data.len()))
            .ok_or("invalid message end")?;
        let bytes = data.get(start..end).ok_or("message outside data segment")?;
        let decoded = decode_pages(bytes, id, table[idx].type_pos, icons).ok_or_else(|| {
            format!(
                "invalid or unsupported message in chain {}",
                chain(&visited)
            )
        })?;
        let last = decoded.last().ok_or("empty dialogue")?;
        let next = (last.terminal == 0x07).then_some(last.argument);
        pages.extend(decoded);
        match next {
            Some(next_id) => id = next_id,
            None => return Ok(pages),
        }
    }
}

/// Extract a complete dialogue, including native boxes and TEXTID continuations.
pub fn extract_dialogue(rom: &Rom, text_id: u16) -> Option<Vec<u8>> {
    extract_dialogue_as(rom, text_id, true)
}

/// [`extract_dialogue`], with `line_steps` false writing every non-uniform page's ticks per character (format 1): the host
/// check compares the two formats' reveal.
#[allow(dead_code)]
pub fn extract_dialogue_as(rom: &Rom, text_id: u16, line_steps: bool) -> Option<Vec<u8>> {
    let code = rom.file_by_name("code").ok()?;
    let data = rom.file_by_name("nes_message_data_static").ok()?;
    let table = read_table(&code)?;
    match extract_pages(&table, &data, text_id, &|item| crate::hud::message_item_icon(rom, item)) {
        Ok(pages) => write_pages_as(text_id, &pages, line_steps),
        Err(error) => {
            eprintln!("msg: {error}");
            None
        }
    }
}

/// A page's ticks as format 2, when they fit it: each line byte one tick after the one before (the byte after a shift or
/// clock token shares its token's tick), except a line's first, which may come later by the line's byte (its newline and
/// the codes that draw nothing). `None` when a quick run, a speed change or a wider gap needs the per-character array.
fn line_gaps(page: &Page) -> Option<Vec<u8>> {
    let mut ticks = page.timing.iter();
    let (mut previous, mut gaps) = (0u16, Vec::with_capacity(page.lines.len()));
    for line in &page.lines {
        let (mut gap, mut argument) = (0u8, false);
        for (k, b) in line.bytes().enumerate() {
            let tick = *ticks.next()?;
            if argument {
                if tick != previous {
                    return None;
                }
                argument = false;
                continue;
            }
            let expected = previous.checked_add(1)?;
            if k == 0 {
                gap = u8::try_from(tick.checked_sub(expected)?).ok()?;
            } else if tick != expected {
                return None;
            }
            previous = tick;
            argument = b == TOKEN_SHIFT || b == TOKEN_TIME || b == TOKEN_SKULL;
        }
        gaps.push(gap);
    }
    ticks.next().is_none().then_some(gaps)
}

/// OMSG2/3 have a 12-byte root header followed by length-prefixed page records.
/// Each record has length u16, textId u16, type/pos/terminal/flags u8,
/// argument u16, line_count u8, timing-format u8, then length-prefixed ASCII
/// lines and their reveal ticks: none (format 0, one tick a character), one u16 per visible character (format 1) or one
/// u8 per line (format 2, [`line_gaps`]). OMSG3 reserves byte
/// 0x7F for the original native A-button glyph (NES byte 0x9F) and, from OMSG3 on, the
/// line tokens above (glyphs, shift, item icon, name slots). Flags bit 0 is the no-skip
/// flag; bit 2 says the lines and ticks are followed by the item icon (item id u8, then
/// a 560-byte 32x32 OSPR); bit 3 says the page shows the icon an earlier page carried; bit 1 says the record ends with the sound: the character
/// index it plays at (u16), then its id (u16).
fn write_pages(text_id: u16, pages: &[Page]) -> Option<Vec<u8>> {
    write_pages_as(text_id, pages, true)
}

fn write_pages_as(text_id: u16, pages: &[Page], line_steps: bool) -> Option<Vec<u8>> {
    let first = pages.first()?;
    let count = u16::try_from(pages.len()).ok()?;
    let mut out = Vec::new();
    out.extend_from_slice(b"OMSG");
    let version: u16 = if pages.iter().any(|page| page.terminal == 0x0a) {
        5
    } else if pages.iter().any(|page| page.terminal == 0x1b) {
        4
    } else if pages.iter().any(|page| {
        page.lines
            .iter()
            .any(|line| line.bytes().any(|b| b == 0x7f || (TOKEN_GLYPH_BASE..=TOKEN_ITEM_ICON).contains(&b) || (TOKEN_NAME..TOKEN_NAME + NAME_SLOTS).contains(&b)))
    }) {
        3
    } else {
        2
    };
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&text_id.to_le_bytes());
    out.push(first.type_pos >> 4);
    out.push(first.type_pos & 15);
    out.extend_from_slice(&count.to_le_bytes());
    let mut last_icon: Option<&(u8, Vec<u8>)> = None;
    for page in pages {
        let start = out.len();
        // A page that shows the previous icon again (each box of an item text) says so (bit 3) instead of repeating it.
        let repeat = page.icon.is_some() && page.icon.as_ref() == last_icon;
        if page.icon.is_some() {
            last_icon = page.icon.as_ref();
        }
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&page.text_id.to_le_bytes());
        out.extend_from_slice(&[
            page.type_pos >> 4,
            page.type_pos & 15,
            page.terminal,
            page.unskippable as u8 | u8::from(page.sfx.is_some()) << 1 | u8::from(page.icon.is_some() && !repeat) << 2
                | u8::from(repeat) << 3,
        ]);
        out.extend_from_slice(&page.argument.to_le_bytes());
        // One character per tick is the reader's format 0: no per-character array. Format 2 is one step per character with
        // a line's extra steps (its newline, silent codes) in one byte per line; format 1 keeps every character's tick.
        let uniform = page.timing.iter().enumerate().all(|(i, t)| *t as usize == i + 1);
        let gaps = if uniform || !line_steps { None } else { line_gaps(page) };
        out.extend_from_slice(&[page.lines.len() as u8, if uniform { 0 } else if gaps.is_some() { 2 } else { 1 }]);
        for line in &page.lines {
            out.push(u8::try_from(line.len()).ok()?);
            out.extend_from_slice(line.as_bytes());
        }
        if let Some(gaps) = gaps {
            out.extend_from_slice(&gaps);
        } else if !uniform {
            for tick in &page.timing {
                out.extend_from_slice(&tick.to_le_bytes());
            }
        }
        if let Some((item, picture)) = page.icon.as_ref().filter(|_| !repeat) {
            out.push(*item);
            out.extend_from_slice(picture);
        }
        if let Some((sfx, at)) = page.sfx {
            out.extend_from_slice(&at.to_le_bytes());
            out.extend_from_slice(&sfx.to_le_bytes());
        }
        let length = u16::try_from(out.len() - start).ok()?;
        out[start..start + 2].copy_from_slice(&length.to_le_bytes());
    }
    Some(out)
}

/// Print the textId + decoded text of the first `n` table entries (debug aid for
/// choosing a message to embed). Writes to stderr.
pub fn dump_messages(rom: &Rom, n: usize) {
    let Ok(code) = rom.file_by_name("code") else {
        eprintln!("msg: no `code` file");
        return;
    };
    let Ok(data) = rom.file_by_name("nes_message_data_static") else {
        eprintln!("msg: no `nes_message_data_static` file");
        return;
    };
    let Some(table) = read_table(&code) else {
        eprintln!("msg: entry table not found at the derived offset");
        return;
    };
    let base = table[0].seg;
    eprintln!("msg: {} NES message entries", table.len());
    for w in table.windows(2).take(n) {
        let s = w[0].seg.wrapping_sub(base) as usize;
        let e = (w[1].seg.wrapping_sub(base) as usize).min(data.len());
        if s >= e || e > data.len() {
            continue;
        }
        // The first box, as the cook reads it (an item icon's text prints without its picture).
        let lines = decode_pages(&data[s..e], w[0].text_id, w[0].type_pos, &|_| Some(Vec::new()))
            .and_then(|pages| pages.into_iter().next())
            .map_or_else(|| "(not decoded)".to_string(), |page| page.lines.join(" / "));
        eprintln!(
            "  0x{:04X} type{} pos{}: {:?}",
            w[0].text_id,
            w[0].type_pos >> 4,
            w[0].type_pos & 0x0F,
            lines
        );
    }
}

fn chain(ids: &[u16]) -> String {
    ids.iter()
        .map(|id| format!("{id:04x}"))
        .collect::<Vec<_>>()
        .join(" -> ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_a_glyph_preserves_native_delay_and_single_character() {
        let pages = decode_pages(b"\x14\x02A\x9fB\x04\x9f\x02", 0x1007, 0, &no_icon).unwrap();
        assert_eq!(pages[0].lines, ["A\x7fB"]);
        // The speed code is the first step (frame 1); A still comes at the old pace, the new one paces from the glyph on.
        assert_eq!(pages[0].timing, [2, 5, 8]);
        assert_eq!(pages[1].lines, ["\x7f"]);
        assert_eq!(pages[1].timing, [1]);
        assert_eq!(&write_pages(0x1007, &pages).unwrap()[4..6], &3u16.to_le_bytes());
        let ordinary = decode_pages(b"Ordinary\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(&write_pages(1, &ordinary).unwrap()[4..6], &2u16.to_le_bytes());
    }

    /// `MESSAGE_TIME` (0x1F) becomes five (token, place) pairs of the line, each pair with the timing of one typed character.
    #[test]
    fn the_time_code_becomes_five_clock_places() {
        let pages = decode_pages(b"At \x1f!\x02", 0x71B1, 0, &no_icon).unwrap();
        assert_eq!(pages[0].lines, ["At \x0c\x00\x0c\x01\x0c\x02\x0c\x03\x0c\x04!"]);
        assert_eq!(pages[0].timing, [1, 2, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9]);
        assert_eq!(pages[0].timing.len(), pages[0].lines[0].len());
    }

    fn no_icon(_: u8) -> Option<Vec<u8>> {
        None
    }

    fn fake_icon(item: u8) -> Option<Vec<u8>> {
        Some(vec![item; 560])
    }

    #[test]
    fn only_the_first_sound_of_a_text_id_is_kept_with_its_character() {
        // 0x1095's opening: no-skip, Navi's "Listen!" (0x6844), then the text; `sMessageHasSetSfx` drops the rest.
        let pages = decode_pages(b"\x1a\x12\x68\x44Hi\x12\x68\x5f\x04T\x12\x68\x5fwo\x02", 0x1095, 0, &no_icon).unwrap();
        assert_eq!(pages[0].sfx, Some((0x6844, 0)));
        assert_eq!(pages[0].lines, ["Hi"]);
        assert_eq!(pages[1].sfx, None);
        let later = decode_pages(b"Hey!\x01No\x12\x38\x82w\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(later[0].sfx, Some((0x3882, 6)));
        let blob = write_pages(0x1095, &pages).unwrap();
        // First record: flags byte 7 has bit 1, and the record ends with the character index and the id.
        let len = u16::from_le_bytes([blob[12], blob[13]]) as usize;
        assert_eq!(blob[12 + 7], 0b11);
        assert_eq!(&blob[12 + len - 4..12 + len], &[0, 0, 0x44, 0x68]);
        assert_eq!(blob[12 + len + 7], 0);
    }

    #[test]
    fn shift_glyphs_icon_and_name_become_line_tokens() {
        // 0x0030's shape: icon, quick text, a glyph; then a shifted line and a name.
        let pages = decode_pages(b"\x13\x06\x08A\xa7\x09\x01\x06\x23B\x0f!\x02", 0x0030, 0x23, &fake_icon).unwrap();
        let page = &pages[0];
        assert_eq!(page.lines[0].as_bytes(), b"\x0eA\x08");
        assert_eq!(page.lines[1].as_bytes(), b"\x0d\x23B\x18\x19\x1a\x1b\x1c\x1d\x1e\x1f!");
        assert_eq!(page.icon.as_ref().map(|(item, p)| (*item, p.len())), Some((6, 560)));
        // The icon takes a step and so does the quick text code; its run shows the frame after; the run's end and the
        // newline are a step each; the shift's two bytes share one step; each name slot one.
        assert_eq!(page.timing, [1, 3, 3, 5, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        let blob = write_pages(0x0030, &pages).unwrap();
        assert_eq!(&blob[4..6], &3u16.to_le_bytes());
        assert_eq!(blob[12 + 7], 0b100);
        let len = u16::from_le_bytes([blob[12], blob[13]]) as usize;
        assert_eq!(blob[12 + len - 561], 6);
        let two = decode_pages(b"\x13\x06A\x04\x13\x06B\x04C\x02", 1, 0, &fake_icon).unwrap();
        let blob = write_pages(1, &two).unwrap();
        let first = u16::from_le_bytes([blob[12], blob[13]]) as usize;
        let second = u16::from_le_bytes([blob[12 + first], blob[13 + first]]) as usize;
        assert_eq!((blob[12 + 7], first), (0b100, 12 + 1 + 2 + 561));
        assert_eq!((blob[12 + first + 7], second), (0b1000, 12 + 1 + 2));
        assert_eq!(blob[12 + first + second + 7], 0);
        assert!(decode_pages(b"\x13\x06Hi\x02", 1, 0, &no_icon).is_none());
        assert!(decode_pages(b"\x06\x90Hi\x02", 1, 0, &no_icon).is_none());
    }

    #[test]
    fn records_board_values_read_a_new_save() {
        // 0x022A: tokens, fishing, marathon, horse race, archery, each a decoded byte per digit.
        let pages = decode_pages(b"S: \x19\x01F: \x1e\x02 lb\x04M: \x1e\x04\x01H: \x1e\x03\x01A: \x1e\x00 p\x02", 0x22a, 0, &no_icon).unwrap();
        assert_eq!(pages[0].lines, ["S: \x0f\x00\x0f\x01\x0f\x02", "F: 0 lb"]);
        assert_eq!(pages[1].lines, ["M: 00\"00\"", "H: 00\"00\"", "A: 0 p"]);
        assert_eq!(pages[0].timing.len(), 16);
        assert_eq!(decode_pages(b"\x1e\x05x\x02", 1, 0, &no_icon).unwrap()[0].lines, ["x"]);
    }

    #[test]
    fn control_argument_bytes_do_not_create_page_boundaries() {
        let pages = decode_pages(b"One\x05\x04Two\x04Three\x0c\x04Four\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].lines, ["OneTwo"]);
        assert_eq!(pages[1].terminal, 0x0C);
        assert_eq!(pages[1].argument, 4);
        assert_eq!(pages[2].lines, ["Four"]);
        assert!(decode_pages(b"Text\x07\x10", 1, 0, &no_icon).is_none());
    }

    #[test]
    fn quicktext_and_text_speed_retain_character_reveal_ticks() {
        let pages = decode_pages(b"A\x08BC\x09D\x14\x02E\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(pages[0].lines, ["ABCDE"]);
        assert_eq!(pages[0].timing, [1, 3, 3, 4, 6]);
        assert!(write_pages(1, &pages).is_some());
    }

    /// `Message_DrawText` spends a step on every decoded element: a newline, the no-skip code, a sound and a choice code
    /// each delay what follows by one frame at the default speed.
    #[test]
    fn newlines_and_silent_codes_take_a_step_each() {
        let pages = decode_pages(b"Hi\x01Yo\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(pages[0].timing, [1, 2, 4, 5]);
        let pages = decode_pages(b"\x1a\x12\x68\x44Hi\x01\x1bYes\x01No\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(pages[0].timing, [3, 4, 7, 8, 9, 11, 12]);
    }

    /// A page whose only pauses are at line starts keeps one step byte per line, not a tick per character.
    #[test]
    fn line_starts_are_one_byte_each() {
        let pages = decode_pages(b"\x1aHi\x01Yo\x01\x01Z\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(pages[0].timing, [2, 3, 5, 6, 9]);
        assert_eq!(line_gaps(&pages[0]).unwrap(), [1, 1, 0, 2]);
        let blob = write_pages(1, &pages).unwrap();
        assert_eq!(blob[12 + 11], 2);
        assert_eq!(&blob[blob.len() - 4..], &[1, 1, 0, 2]);
        // A quick run or a speed change keeps the per-character ticks.
        let quick = decode_pages(b"A\x08BC\x09D\x02", 1, 0, &no_icon).unwrap();
        assert!(line_gaps(&quick[0]).is_none());
        assert_eq!(write_pages(1, &quick).unwrap()[12 + 11], 1);
    }

    #[test]
    fn native_boundary_resets_quicktext_and_text_speed() {
        let pages = decode_pages(b"\x14\x03A\x08B\x04C\x14\x02D\x0c\x04E\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(pages[0].timing, [2, 7]);
        assert_eq!(pages[1].timing, [1, 3]);
        assert_eq!(pages[2].timing, [1]);
    }

    #[test]
    fn three_choice_page_records_its_first_line_and_count() {
        let pages = decode_pages(b"Ask?\x01\x1c\x05\x42One\x01Two\x01No\x05\x40\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(pages[0].terminal, 0x1b);
        assert_eq!(pages[0].argument, (1 << 8) | 3);
        assert_eq!(pages[0].lines.len(), 4);
        assert!(write_pages(1, &pages).is_some());
        let two = decode_pages(b"Ask?\x01\x1bYes\x01No\x02", 1, 0, &no_icon).unwrap();
        assert_eq!(two[0].argument, (1 << 8) | 2);
        // Two options under a three-choice control, and a three-choice not ending the box, are refused.
        assert!(decode_pages(b"Ask?\x01\x1cOne\x01Two\x02", 1, 0, &no_icon).is_none());
        assert!(decode_pages(b"Ask?\x01\x1cOne\x01Two\x01Three\x04", 1, 0, &no_icon).is_none());
    }

    #[test]
    fn unsupported_flow_controls_are_not_an_end() {
        for control in [0x0D, 0x10, 0x11] {
            let mut bytes = b"Text".to_vec();
            bytes.push(control);
            bytes.extend(core::iter::repeat(0).take(ctrl_args(control)));
            bytes.push(2);
            assert!(decode_pages(&bytes, 1, 0, &no_icon).is_none());
        }
    }

    #[test]
    fn cycle_and_missing_target_report_original_chain() {
        let table = [
            Entry {
                text_id: 1,
                type_pos: 0,
                seg: 0,
            },
            Entry {
                text_id: 2,
                type_pos: 0,
                seg: 4,
            },
        ];
        let cycle = extract_pages(&table, &[7, 0, 2, 2, 7, 0, 1, 2], 1, &no_icon).unwrap_err();
        assert!(cycle.contains("0001 -> 0002 -> 0001"));
        let missing = extract_pages(&table, &[7, 0, 3, 2, 2], 1, &no_icon).unwrap_err();
        assert!(missing.contains("0001 -> 0003"));
    }
}
