//! OMSG page reader and the existing OoT textbox renderer.
//!
//! V2 carries native page boundaries and linked text IDs; v1 remains supported
//! for the separately scripted prologue. Gameplay updates the zero-copy page
//! cursor in simulation ticks. Drawing reads an owned snapshot and uses the
//! existing ROM background, proportional NES font, grow animation and triangle.
//! Styling and non-ASCII glyphs retain the existing ASCII-slice limitations.

#![allow(dead_code)]

use crate::font;
use crate::hud;

#[path = "message_data.rs"]
mod data;
pub use data::{gameplay_input_allowed, player_name, ChoiceInput, Dialogue, Message, Terminal, Update};
pub use data::{TOKEN_GLYPH_FIRST, TOKEN_GLYPH_LAST, TOKEN_ITEM_ICON, TOKEN_NAME, TOKEN_NAME_LAST, TOKEN_SHIFT, TOKEN_TIME, TOKEN_SKULL, skull_digit};

/// The save's name in the file select's codes, for `MESSAGE_NAME` (`gSaveContext.save.info.playerData.playerName`). Out of
/// line and resident: the text box overlay reaches the save through it.
#[inline(never)]
pub fn player_name_codes() -> [u8; 8] {
    // SAFETY: the save lives for the whole game; the game loop is single-threaded.
    unsafe { crate::SAVE_CONTEXT.player_name }
}

/// `R_TEXTBOX_ICON_XPOS` (`R_TEXT_INIT_XPOS` less `sIconItem32XOffsets` / `sIconItem24XOffsets`, English) as an offset from
/// the pen where the icon code sits, and the icon's `R_TEXTBOX_ICON_YPOS` below the box top (`R_TEXTBOX_Y + 10`, centred in
/// 44 rows): `Message_LoadItemIcon`.
const ICON_X_32: i16 = -9;
const ICON_X_24: i16 = -7;
const ICON_Y_32: i16 = 10 + (44 - 32) / 2;
const ICON_Y_24: i16 = 10 + (44 - 24) / 2;
/// `Message_LoadItemIcon` sets `choiceNum = 1`: every new line of an icon's box starts 32 px right of the text start.
const ICON_INDENT: i16 = 32;

// ── Textbox geometry (z_message.c, NTSC English) ────────────────────────────
// The box is 256x64 at x = 34 (`sTextboxXPositions`), y = 142 for the bottom
// position, 90 middle, 38 top (`sTextboxLowerYPositions` and friends; a
// "variable" box depends on where the actors are on screen and is placed at the
// bottom). The text starts at x = 65 (`R_TEXT_INIT_XPOS`), y = box y + 26 / 20 /
// 16 / 8 for a one / two / three / four line message; glyphs are OoT's 16x16 I4 cells
// at `R_TEXT_CHAR_SCALE` 75% (12 px) with the real `sFontWidths` advances
// (`font::draw_message_text`) and lines step `R_TEXT_LINE_SPACING` = 12.
const BOX_X: i16 = 34;
const TEXT_X: i16 = 65;
const LINE_H: i16 = 12;

/// Box `y` for a `TextBoxType` and `TextBoxPosition` (`Message_Update`); the
/// no-background type 4 sits lower (174) at the bottom.
fn box_y(kind: u8, pos: u8) -> i16 {
    match pos {
        1 => 38,
        2 => 90,
        _ if kind == 4 => 174,
        _ => 142,
    }
}

/// The box [`draw_owned`] draws for `msg`: `(TextBoxType, x, y)`, or `None` for the text-only types.
pub fn box_at(msg: &Message) -> Option<(u8, i16, i16)> {
    (msg.box_type < 4).then(|| (msg.box_type, BOX_X, box_y(msg.box_type, msg.box_pos)))
}

/// The A button's label while a message box is open (z_message.c): `Interface_SetDoAction(DO_ACTION_NEXT)` as the text starts, and
/// `DO_ACTION_RETURN` once an ending message (`MESSAGE_END`, `MESSAGE_FADE`) has all its text out. Pages, choices, events and
/// persistent boxes keep "Next".
pub fn action_label(msg: &Message, revealed: usize) -> hud::ActionLabel {
    let last = matches!(msg.terminal, Terminal::End | Terminal::Delayed(_)) && revealed >= msg.total_chars();
    if last { hud::ActionLabel::Return } else { hud::ActionLabel::Next }
}

/// Draw the message's textbox over the current frame, revealing only the first
/// `revealed` characters (the type-in effect; pass `usize::MAX` for the whole
/// message). Faithful to OoT's `textDrawPos` typewriter: characters appear in
/// reading order across the lines. The box itself is drawn in full immediately.
pub fn draw(msg: &Message, revealed: usize) {
    draw_aged(msg, revealed, hud::BOX_OPEN_TICKS, false);
}

/// [`draw`] for a message `age` ticks after it opened (the box grows over
/// `hud::BOX_OPEN_TICKS`), with the continue triangle once everything is shown
/// when `await_input` (the game waits for A).
pub fn draw_aged(msg: &Message, revealed: usize, age: u32, await_input: bool) {
    #[cfg(target_arch="mips")]
    crate::scene_actors::calls::oot_hud_call_message(msg, revealed, age, await_input, None);
    #[cfg(not(target_arch="mips"))]
    draw_owned(msg, revealed, age, await_input, None);
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn draw_owned(msg: &Message, revealed: usize, age: u32, await_input: bool, choice: Option<u8>) {
    let by = box_y(msg.box_type, msg.box_pos);
    // Types 4 and 5 (`TEXTBOX_TYPE_NONE_*`) draw text only.
    if msg.box_type < 4 {
        hud::draw_textbox(msg.box_type, BOX_X, by, age);
        if age < hud::BOX_OPEN_TICKS {
            return; // the text starts once the box is open
        }
    }
    let mut shown = 0usize;
    let n = msg.num_lines.min(4);
    // `Message_Decode`'s English path: y + 8, moved down for one, two and three line messages except in the bottom
    // no-background type (the + 6 / 22 / 14 rows are its Japanese path).
    let text_y0 = by
        + if msg.box_type == 4 {
            8
        } else {
            match n {
                0 | 1 => 26,
                2 => 20,
                3 => 16,
                _ => 8,
            }
        };
    let icon = msg.icon();
    for i in 0..n {
        let line = msg.line(i);
        let avail = revealed.saturating_sub(shown);
        if avail == 0 {
            break;
        }
        let take = avail.min(line.len());
        // `Message_DrawTextChar`: black drop shadow at (+1,+1), then the text in
        // the message colour (white for the black box, `textColorR/G/B` 255).
        // Every box starts its lines at `R_TEXT_INIT_XPOS`; the no-background narration and the Deku Tree's voice place
        // theirs with `MESSAGE_SHIFT` like the rest. A choice's option lines and an icon box's lines start 32 px right.
        // Slingshot and Fairy Ocarina instructions have both an item picture
        // and runs of input glyphs. Keep the longest lines inside the box.
        let x = TEXT_X - if matches!(msg.text_id, 0x30 | 0x4a) { 20 } else { 0 }
            + match msg.terminal {
                Terminal::Choice { first_line } if i >= first_line as usize => 32,
                _ if icon.is_some() && i > 0 => ICON_INDENT,
                _ => 0,
            };
        // `Message_DrawItemIcon` once the text reaches the icon's code: drawn at the pen there, then the pen moves 32.
        if let (Some((item, ospr)), Some(at)) = (icon, line.as_bytes()[..take].iter().position(|&b| b == TOKEN_ITEM_ICON)) {
            let big = item < 0x66;
            let pen = x + font::message_width(&line[..at]);
            hud::draw_message_icon(
                item,
                ospr,
                pen + if big { ICON_X_32 } else { ICON_X_24 },
                by + if big { ICON_Y_32 } else { ICON_Y_24 },
                if big { 32 } else { 24 },
            );
        }
        // `TEXTBOX_TYPE_NONE_NO_SHADOW` (5) draws black text (`TEXT_COLOR_DEFAULT`, `Message_SetTextColor`) without its
        // shadow (`Message_DrawTextChar`). Colour codes stay black, as on the shadow pass; the slice's one type 5 message
        // (0x1099, the Deku Tree's call) has none.
        let ty = text_y0 + i as i16 * LINE_H;
        if msg.box_type == 5 {
            font::draw_nes_text(x, ty, &line[..take], font::TEXT_SCALE_PCT, (0, 0, 0), 255);
        } else {
            font::draw_message_text(x, ty, &line[..take], (255, 255, 255), 255);
        }
        shown += take;
        if take < line.len() {
            break; // ran out of revealed characters mid-line
        }
    }
    // `Message_DrawTextboxIcon` at (`R_TEXTBOX_END_XPOS` 158, y + `sTextboxEndIconYOffset` 59).
    if await_input && msg.box_type < 4 && revealed >= msg.total_chars() {
        if let Some(index) = choice {
            // Message_HandleChoiceSelection(1 or 2): textPosY = R_TEXT_CHOICE_YPOS(index + 1) for two options, (index) for three.
            hud::draw_choice_arrow(48, by + 20 + i16::from(index.min(msg.choices() - 1) + 3 - msg.choices()) * 12, age);
        } else {
            hud::draw_continue_triangle(158, by + 59, age);
        }
    }
}
