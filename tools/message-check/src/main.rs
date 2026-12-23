//! Host checks and message recooking using the actual extractor and runtime parser.
#![allow(dead_code)]
// game/src/message_data.rs marks two hot functions #[optimize(size)] for the guest.
#![feature(optimize_attribute)]
#[path = "../../oot-extract/src/msg.rs"]
mod msg;
#[path = "../../oot-extract/src/n64.rs"]
mod n64;
#[path = "../../oot-extract/src/rom.rs"]
mod rom;
#[path = "../../../game/src/message_data.rs"]
mod runtime;
#[path = "../../oot-extract/src/font.rs"]
mod font;
#[path = "../../../game/src/font_glyph.rs"]
mod font_glyph;
#[path = "../../oot-extract/src/hud.rs"]
mod hud;
#[path = "../../oot-extract/src/pad_icons.rs"]
mod pad_icons;
#[path = "../../../game/src/message_data.rs"]
mod message_data;
use message_data as message;
#[path = "../../../game/src/shopkeeper.rs"]
mod shopkeeper;

// Capture the shopkeeper's sound requests without an SPU. Each test owns its log.
mod sfx {
    use std::cell::Cell;
    thread_local! { static LAST: Cell<Option<u16>> = const { Cell::new(None) }; }
    pub fn play_id(id: u16) {
        LAST.with(|slot| slot.set(Some(id)));
    }
    pub fn take() -> Option<u16> {
        LAST.with(Cell::take)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert_eq!(
        args.len(),
        6,
        "usage: oot-message-check ROM segments.csv output-dir text-id name"
    );
    let rom = rom::Rom::load(
        std::path::Path::new(&args[1]),
        std::path::Path::new(&args[2]),
    )
    .expect("load original ROM");
    let id = u16::from_str_radix(args[4].trim_start_matches("0x"), 16).expect("hex text ID");
    let bytes = msg::extract_dialogue(&rom, id).expect("extract complete message");
    let mut page = runtime::Message::new(&bytes).expect("validate extracted message");
    assert!(
        page.gameplay_supported(),
        "actor-owned terminal requires a supported actor completion path"
    );
    let mut count = 1;
    loop {
        println!(
            "root={id:04x} page={count} text={:04x} terminal={:?} lines={}",
            page.text_id, page.terminal, page.num_lines
        );
        if let Some(next) = page.next_box() {
            page = next;
            count += 1;
        } else {
            break;
        }
    }
    std::fs::write(std::path::Path::new(&args[3]).join(&args[5]), bytes).expect("write OMSG");
}

#[cfg(test)]
mod tests {
    use super::runtime::{ChoiceInput, Dialogue, Message, Terminal, Update};

    #[test]
    fn legacy_boundary_duration_does_not_alias_actor_continuation() {
        let bytes = fixture(&[(0x009e, 12, 0x8003, false, "Hello"), (0x009e, 2, 0, false, "Next")]);
        let mut dialogue = Dialogue::new(Message::new(&bytes).unwrap());
        dialogue.update(true, true);
        dialogue.update(false, false);
        for _ in 0..0x8002 {
            assert_eq!(dialogue.update(true, true), Update::Active);
            assert_eq!(dialogue.message.page_index, 0);
        }
        dialogue.update(false, false);
        assert_eq!(dialogue.message.page_index, 1);
    }

    #[test]
    fn actor_continuation_retains_box_and_waits_three_native_updates() {
        let bytes = fixture(&[(0x009e, 4, 0, false, "Hello"), (0x009e, 2, 0, false, "Next")]);
        let mut dialogue = Dialogue::continued(Message::new(&bytes).unwrap());
        assert_eq!(dialogue.age, 8);
        for _ in 0..3 {
            assert_eq!(dialogue.update(true, true), Update::Active);
            assert_eq!(dialogue.revealed(), 0);
            assert_eq!(dialogue.message.page_index, 0);
        }
        dialogue.update(true, true);
        assert_eq!(dialogue.revealed(), 5);
        assert_eq!(dialogue.message.page_index, 0);
    }

    #[test]
    fn original_keeper_event_choice_cancel_and_reopen() {
        use super::{message_data as data, shopkeeper as keeper};
        let rom = super::rom::Rom::load(
            std::path::Path::new(&std::env::var("OOT_MESSAGE_ROM").unwrap()),
            std::path::Path::new(&std::env::var("OOT_MESSAGE_SEGMENTS").unwrap()),
        ).unwrap();
        let hello = super::msg::extract_dialogue(&rom, keeper::HELLO).unwrap();
        let menu = super::msg::extract_dialogue(&rom, keeper::MENU).unwrap();
        let talk = super::msg::extract_dialogue(&rom, keeper::TALK).unwrap();
        for (id, bytes) in [(keeper::HELLO, &hello), (keeper::MENU, &menu), (keeper::TALK, &talk)] {
            assert!(keeper::message_supported(id, data::Message::new(bytes).unwrap().terminal));
        }
        let mut actor = keeper::Conversation::new();
        let mut input = data::ChoiceInput::new();
        assert_eq!(actor.begin(), keeper::HELLO);
        let mut dialogue = data::Dialogue::new(data::Message::new(&hello).unwrap());
        assert_eq!(actor.update(&mut dialogue, true, true, 0, &mut input), keeper::Result::Active);
        assert!(dialogue.revealed() < dialogue.message.total_chars());
        assert_eq!(actor.update(&mut dialogue, true, false, 0, &mut input), keeper::Result::Active);
        assert_eq!(actor.state, keeper::State::Greeting);
        assert_eq!(actor.update(&mut dialogue, false, false, 0, &mut input), keeper::Result::Active);
        // EnOssan_State_StartConversation: A goes on to the menu; B (EnOssan_TestEndInteraction) ends the conversation.
        assert_eq!(actor.update(&mut dialogue, true, true, 0, &mut input), keeper::Result::Active);
        assert_eq!(actor.state, keeper::State::Closing);
        actor.begin();
        dialogue = data::Dialogue::new(data::Message::new(&hello).unwrap());
        actor.update(&mut dialogue, true, false, 0, &mut input);
        assert_eq!(actor.update(&mut dialogue, true, false, 0, &mut input), keeper::Result::Continue(keeper::MENU));
        dialogue = data::Dialogue::new(data::Message::new(&menu).unwrap());
        actor.update(&mut dialogue, true, false, 0, &mut input);
        assert_eq!(actor.update(&mut dialogue, true, false, 0, &mut input), keeper::Result::Continue(keeper::TALK));
        dialogue = data::Dialogue::new(data::Message::new(&talk).unwrap());
        actor.update(&mut dialogue, true, false, 0, &mut input);
        assert_eq!(actor.update(&mut dialogue, true, false, 0, &mut input), keeper::Result::Continue(keeper::MENU));
        dialogue = data::Dialogue::new(data::Message::new(&menu).unwrap());
        actor.update(&mut dialogue, true, false, 0, &mut input);
        actor.update(&mut dialogue, false, false, -30, &mut input);
        assert_eq!(dialogue.choice_index(), Some(1));
        assert_eq!(super::sfx::take(), None);
        assert_eq!(actor.update(&mut dialogue, true, false, -30, &mut input), keeper::Result::Active);
        assert_eq!(actor.state, keeper::State::Closing);
        assert_eq!(super::sfx::take(), Some(0x4808), "Quit plays the decision sound");
        for _ in 0..3 {
            assert_eq!(actor.update(&mut dialogue, true, true, -30, &mut input), keeper::Result::Active);
            assert!(actor.active());
        }
        assert_eq!(actor.update(&mut dialogue, true, true, -30, &mut input), keeper::Result::Closed);
        actor.begin();
        // Holding Down through Quit/reopen remains latched until neutral.
        dialogue = data::Dialogue::new(data::Message::new(&hello).unwrap());
        actor.update(&mut dialogue, true, false, -30, &mut input);
        actor.update(&mut dialogue, true, false, -30, &mut input);
        dialogue = data::Dialogue::new(data::Message::new(&menu).unwrap());
        actor.update(&mut dialogue, true, false, -30, &mut input);
        actor.update(&mut dialogue, false, false, -30, &mut input);
        assert_eq!(dialogue.choice_index(), Some(0));
        actor.update(&mut dialogue, false, true, -30, &mut input);
        assert_eq!(actor.state, keeper::State::Closing);
        assert_eq!(super::sfx::take(), None, "cancel does not confirm Quit");
    }

    #[test]
    fn continue_triangle_and_choice_arrow_hold_their_12px_screen_images() {
        let rom = super::rom::Rom::load(
            std::path::Path::new(&std::env::var("OOT_MESSAGE_ROM").unwrap()),
            std::path::Path::new(&std::env::var("OOT_MESSAGE_SEGMENTS").unwrap()),
        ).unwrap();
        let cooked = super::hud::extract_hud_buttons(&rom).unwrap();
        let message_static = rom.file_by_name("message_static").unwrap();
        let pixel = |bytes: &[u8], x: usize, y: usize| {
            let index = y * 128 + x;
            (bytes[16 + index / 2] >> ((index % 2) * 4)) & 15
        };
        // Message_DrawTextboxIcon's triangle (0x4000) at (96, 48) and TEXTBOX_ICON_ARROW (0x4100) at (112, 48).
        for (at, u) in [(0x4000usize, 96usize), (0x4100, 112)] {
            let screen = super::font::n64_screen_cell(&message_static[at..at + 0x80]);
            for y in 0..16 { for x in 0..16 {
                let index = y * 16 + x;
                let expected = (screen[index / 2] >> (if index % 2 == 0 { 4 } else { 0 })) & 15;
                assert_eq!(pixel(&cooked, u + x, 48 + y), expected, "icon {at:#x} texel {x},{y}");
                if x >= 12 || y >= 12 {
                    assert_eq!(expected, 0);
                }
            }}
        }
    }

    #[test]
    fn original_shield_description_is_persistent_and_owner_only() {
        let rom = super::rom::Rom::load(
            std::path::Path::new(&std::env::var("OOT_MESSAGE_ROM").unwrap()),
            std::path::Path::new(&std::env::var("OOT_MESSAGE_SEGMENTS").unwrap()),
        ).unwrap();
        let mut bytes = super::msg::extract_dialogue(&rom, 0x009f).unwrap();
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 5);
        let message = Message::new(&bytes).unwrap();
        assert_eq!(message.terminal, Terminal::Persistent);
        assert!(!message.gameplay_supported());
        let mut dialogue = Dialogue::new(message);
        for _ in 0..600 { dialogue.update(false, false); }
        assert_eq!(dialogue.revealed(), dialogue.message.total_chars());
        assert!(!dialogue.awaiting_input());
        for _ in 0..100 {
            assert_eq!(dialogue.update(true, true), Update::Persistent);
        }
        // Old formats cannot accidentally interpret this actor-owned control.
        bytes[4..6].copy_from_slice(&4u16.to_le_bytes());
        assert!(Message::new(&bytes).is_none());
        bytes[4..6].copy_from_slice(&3u16.to_le_bytes());
        assert!(Message::new(&bytes).is_none());
        bytes[4..6].copy_from_slice(&5u16.to_le_bytes());
        bytes[20..22].copy_from_slice(&1u16.to_le_bytes());
        assert!(Message::new(&bytes).is_none());
    }

    #[test]
    fn original_keeper_choice_is_versioned_and_owned() {
        let rom = super::rom::Rom::load(
            std::path::Path::new(&std::env::var("OOT_MESSAGE_ROM").unwrap()),
            std::path::Path::new(&std::env::var("OOT_MESSAGE_SEGMENTS").unwrap()),
        ).unwrap();
        let mut bytes = super::msg::extract_dialogue(&rom, 0x0083).unwrap();
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 4);
        let message = Message::new(&bytes).unwrap();
        assert_eq!(message.terminal, Terminal::Choice { first_line: 2 });
        assert_eq!(message.num_lines, 4);
        // The options carry their MESSAGE_COLOR (0x12, green) codes since the cook keeps colour changes.
        assert_eq!(message.line(2), "\u{12}Talk to the owner");
        assert_eq!(message.line(3), "Quit\u{10}");
        assert!(!message.gameplay_supported());
        let mut dialogue = Dialogue::new(message);
        let mut choice_input = ChoiceInput::new();
        // Revealing the page owns this input edge; no option is selected yet.
        assert_eq!(dialogue.update_owned(true, true, -30, &mut choice_input), Update::Active);
        assert_eq!(dialogue.choice_index(), Some(0));
        dialogue.update_owned(false, false, -30, &mut choice_input);
        assert_eq!(dialogue.choice_index(), Some(1));
        for _ in 0..4096 { dialogue.update_owned(false, false, -60, &mut choice_input); }
        assert_eq!(dialogue.choice_index(), Some(1));
        dialogue.update_owned(false, false, 30, &mut choice_input); // no neutral release
        assert_eq!(dialogue.choice_index(), Some(1));
        dialogue.update_owned(false, false, 29, &mut choice_input);
        dialogue.update_owned(false, false, 30, &mut choice_input);
        assert_eq!(dialogue.choice_index(), Some(0));
        assert_eq!(dialogue.update_owned(true, false, 0, &mut choice_input), Update::Choice(0));
        // Native function-static latch survives returning from Talk into a new menu.
        dialogue.update_owned(false, false, 0, &mut choice_input);
        dialogue.update_owned(false, false, -30, &mut choice_input);
        let mut reopened = Dialogue::new(message);
        reopened.update_owned(true, true, -30, &mut choice_input);
        reopened.update_owned(false, false, -30, &mut choice_input);
        assert_eq!(reopened.choice_index(), Some(0));
        reopened.update_owned(false, false, -29, &mut choice_input);
        reopened.update_owned(false, false, -30, &mut choice_input);
        assert_eq!(reopened.choice_index(), Some(1));
        for version in [1u16, 2, 3] {
            bytes[4..6].copy_from_slice(&version.to_le_bytes());
            assert!(Message::new(&bytes).is_none());
        }
        bytes[4..6].copy_from_slice(&4u16.to_le_bytes());
        bytes[20..22].copy_from_slice(&0x0203u16.to_le_bytes());
        assert!(Message::new(&bytes).is_none());
    }

    #[test]
    fn button_token_is_versioned_and_counts_one_revealed_character() {
        let mut bytes = fixture(&[(0x1007, 4, 0, false, "Use \x7f"), (0x1007, 2, 0, false, "Next")]);
        assert!(Message::new(&bytes).is_none());
        bytes[4..6].copy_from_slice(&3u16.to_le_bytes());
        let message = Message::new(&bytes).unwrap();
        assert_eq!(message.total_chars(), 5);
        assert_eq!(message.line(0).as_bytes(), b"Use \x7f");
        let mut dialogue = Dialogue::new(message);
        dialogue.update(true, true);
        assert_eq!(dialogue.revealed(), 5);
        dialogue.update(false, false);
        dialogue.update(true, false);
        assert_eq!(dialogue.message.page_index, 1);
        assert_eq!(dialogue.revealed(), 0);
        bytes[4..6].copy_from_slice(&4u16.to_le_bytes());
        assert!(Message::new(&bytes).is_none());
    }

    #[test]
    fn original_a_pixels_and_width_use_free_cell_without_changing_existing_glyphs() {
        let rom = super::rom::Rom::load(
            std::path::Path::new(&std::env::var("OOT_MESSAGE_ROM").unwrap()),
            std::path::Path::new(&std::env::var("OOT_MESSAGE_SEGMENTS").unwrap()),
        ).unwrap();
        let old = std::fs::read(std::env::var("OOT_MESSAGE_BASE_FONT").unwrap()).unwrap();
        let font = super::font::extract_font(&rom).unwrap();
        assert_eq!(font.len(), old.len());
        assert_eq!(&font[4..12], &old[4..12]);
        assert_eq!(&font[16..144], &old[16..144]);
        let (slot, advance) = super::font_glyph::button_a(&font).unwrap();
        assert_eq!((slot, advance), (122, 14));
        let nes = rom.file_by_name("nes_font_static").unwrap();
        // FNT6: the NES cells (0..95 and [A]) hold their 12 x 12 screen image, the title letters their 10 x 10 one.
        let kanji = rom.file_by_name("kanji").unwrap();
        for cell in 0..128usize {
            let screen = match cell {
                0..=95 => Some(super::font::n64_screen_cell(&nes[cell * 128..(cell + 1) * 128])),
                96..=121 => Some(super::font::n64_texrect_cell(&kanji[(cell - 96 + 0x9c) * 128..(cell - 96 + 0x9d) * 128], 1625, 10)),
                _ if cell == usize::from(slot) => Some(super::font::n64_screen_cell(&nes[127 * 128..128 * 128])),
                _ => None,
            };
            for row in 0..16usize {
                for column in 0..8usize {
                    let offset = 144 + (cell / 16 * 16 + row) * 128 + (cell % 16) * 8 + column;
                    match screen {
                        Some(screen) => assert_eq!(font[offset], screen[row * 8 + column].rotate_left(4)),
                        None => assert_eq!(font[offset], old[offset], "cell {cell}"),
                    }
                }
            }
        }
        let bytes = super::msg::extract_dialogue(&rom, 0x1007).unwrap();
        assert_eq!(&bytes[4..6], &3u16.to_le_bytes());
        let page = Message::new(&bytes).unwrap().next_box().unwrap();
        assert_eq!(page.text_id, 0x1007);
        assert_eq!(page.page_index, 1);
        assert_eq!((0..page.num_lines).flat_map(|i| page.line(i).bytes()).filter(|b| *b == 0x7f).count(), 1);
    }

    fn fixture(pages: &[(u16, u8, u16, bool, &str)]) -> Vec<u8> {
        let mut bytes = b"OMSG\x02\x00\x01\x10\x00\x03".to_vec();
        bytes[6..8].copy_from_slice(&pages[0].0.to_le_bytes());
        bytes.extend_from_slice(&(pages.len() as u16).to_le_bytes());
        for &(id, terminal, argument, unskippable, text) in pages {
            bytes.extend_from_slice(&((13 + text.len()) as u16).to_le_bytes());
            bytes.extend_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&[0, 3, terminal, unskippable as u8]);
            bytes.extend_from_slice(&argument.to_le_bytes());
            bytes.extend_from_slice(&[1, 0, text.len() as u8]);
            bytes.extend_from_slice(text.as_bytes());
        }
        bytes
    }

    #[test]
    fn input_used_for_reveal_cannot_advance_next_page() {
        let bytes = fixture(&[
            (0x1001, 4, 0, false, "First"),
            (0x1001, 2, 0, false, "Second"),
        ]);
        let mut dialogue = Dialogue::new(Message::new(&bytes).unwrap());
        assert_eq!(dialogue.update(true, true), Update::Active);
        assert_eq!(dialogue.revealed(), 5);
        assert_eq!(dialogue.message.line(0), "First");
        dialogue.update(false, false);
        dialogue.update(true, false);
        assert_eq!(dialogue.message.line(0), "Second");
        assert_eq!(dialogue.revealed(), 0);
        assert_eq!(dialogue.update(true, true), Update::Active);
        assert_eq!(dialogue.message.line(0), "Second");
        assert_eq!(dialogue.update(true, false), Update::Closed);
    }

    #[test]
    fn delayed_break_counts_update_ticks_and_ignores_input() {
        let bytes = fixture(&[(1, 12, 4, false, "First"), (1, 2, 0, false, "Second")]);
        let mut dialogue = Dialogue::new(Message::new(&bytes).unwrap());
        dialogue.update(false, true);
        dialogue.update(false, false); // Reach the terminal and start its timer.
        for _ in 0..3 {
            dialogue.update(true, true);
            assert_eq!(dialogue.message.line(0), "First");
            // Arbitrary renderer reads cannot consume an update tick.
            for _ in 0..20 {
                let _ = dialogue.revealed();
            }
        }
        dialogue.update(true, true);
        assert_eq!(dialogue.message.line(0), "Second");
        assert_eq!(dialogue.revealed(), 0);
    }

    #[test]
    fn linked_message_keeps_identity_and_three_tick_continuation() {
        let bytes = fixture(&[
            (0x1008, 7, 0x1009, false, "First"),
            (0x1009, 2, 0, false, "Second"),
        ]);
        let mut dialogue = Dialogue::new(Message::new(&bytes).unwrap());
        dialogue.update(false, true);
        dialogue.update(true, false);
        for _ in 0..2 {
            dialogue.update(true, true);
            assert_eq!(dialogue.message.text_id, 0x1008);
        }
        dialogue.update(true, true);
        assert_eq!(dialogue.message.text_id, 0x1009);
    }

    #[test]
    fn unskippable_page_and_event_boundary_are_not_silently_closed() {
        let bytes = fixture(&[(1, 11, 0, true, "Text")]);
        let mut dialogue = Dialogue::new(Message::new(&bytes).unwrap());
        // A press fills even a no-skip page (the port's convenience in Dialogue::update); the boundary still waits.
        assert_eq!(dialogue.update(true, true), Update::Active);
        assert_eq!(dialogue.revealed(), 4);
        for _ in 0..20 {
            dialogue.update(false, false);
        }
        assert_eq!(dialogue.update(true, true), Update::Event);
        assert_eq!(dialogue.message.terminal, Terminal::Event);
    }

    #[test]
    fn malformed_records_and_unsupported_boundaries_are_rejected() {
        let good = fixture(&[(1, 2, 0, false, "Text")]);
        for end in 0..good.len() {
            assert!(Message::new(&good[..end]).is_none());
        }
        let mut unknown = good.clone();
        unknown[18] = 0x0A;
        assert!(Message::new(&unknown).is_none());
        let linked = fixture(&[(1, 7, 3, false, "Text"), (2, 2, 0, false, "Next")]);
        assert!(Message::new(&linked).is_none());
        let no_next = fixture(&[(1, 4, 0, false, "Text")]);
        assert!(Message::new(&no_next).is_none());
    }

    #[test]
    fn all_used_gameplay_messages_have_supported_completion() {
        let rom_path = std::env::var("OOT_MESSAGE_ROM").unwrap();
        let segments = std::env::var("OOT_MESSAGE_SEGMENTS").unwrap();
        let rom = super::rom::Rom::load(
            std::path::Path::new(&rom_path),
            std::path::Path::new(&segments),
        )
        .unwrap();
        for root in [
            0x312, 0x341, 0x31F, 0x336, 0x338, 0x340, 0x337, 0x320, 0x218, 0x1004, 0x1005, 0x1007,
            0x1008, 0x100A, 0x100C, 0x100E, 0x10D7, 0x2053,
        ] {
            let bytes = super::msg::extract_dialogue(&rom, root).unwrap();
            assert!(
                Message::new(&bytes).unwrap().gameplay_supported(),
                "root {root:04x}"
            );
        }
    }

    #[test]
    fn original_quicktext_sign_and_unskippable_npc_timing() {
        let rom_path = std::env::var("OOT_MESSAGE_ROM").unwrap();
        let segments = std::env::var("OOT_MESSAGE_SEGMENTS").unwrap();
        let rom = super::rom::Rom::load(
            std::path::Path::new(&rom_path),
            std::path::Path::new(&segments),
        )
        .unwrap();
        let sign_bytes = super::msg::extract_dialogue(&rom, 0x341).unwrap();
        let sign = Message::new(&sign_bytes).unwrap();
        // The quick text code is the first step (Message_DrawText reaches it on the first frame and jumps to the run's end);
        // the whole run shows on the next.
        assert_eq!(sign.revealed_after(1), 0);
        assert_eq!(sign.revealed_after(2), sign.total_chars());
        let npc_bytes = super::msg::extract_dialogue(&rom, 0x1005).unwrap();
        let npc = Message::new(&npc_bytes).unwrap();
        assert!(npc.unskippable);
        // The no-skip code takes the first step, the first character the second.
        assert_eq!(npc.revealed_after(1), 0);
        assert_eq!(npc.revealed_after(2), 1);
    }

    /// Format 2 (one step byte per line) reveals every page of these texts on the same ticks as the per-character array,
    /// and is smaller.
    #[test]
    fn line_step_ticks_reveal_as_per_character_ticks() {
        let rom_path = std::env::var("OOT_MESSAGE_ROM").unwrap();
        let segments = std::env::var("OOT_MESSAGE_SEGMENTS").unwrap();
        let rom = super::rom::Rom::load(
            std::path::Path::new(&rom_path),
            std::path::Path::new(&segments),
        )
        .unwrap();
        let mut saved = 0;
        for root in [
            0x218, 0x312, 0x341, 0x31F, 0x336, 0x338, 0x340, 0x337, 0x320, 0x1004, 0x1005, 0x1007, 0x1008, 0x100A,
            0x100C, 0x100E, 0x10D7, 0x2053, 0x0030, 0x0034, 0x0037, 0x022A, 0x71B1, 0x9E, 0x83, 0x0140, 0x1000, 0x1096, 0x1098,
            0x1099, 0x109A,
        ] {
            let compact = super::msg::extract_dialogue_as(&rom, root, true).unwrap();
            let wide = super::msg::extract_dialogue_as(&rom, root, false).unwrap();
            assert!(compact.len() <= wide.len(), "root {root:04x}");
            saved += wide.len() - compact.len();
            let (mut a, mut b) = (Message::new(&compact).unwrap(), Message::new(&wide).unwrap());
            loop {
                for ticks in 0..600 {
                    assert_eq!(a.revealed_after(ticks), b.revealed_after(ticks), "root {root:04x} page {} tick {ticks}", a.page_index);
                }
                match (a.next_box(), b.next_box()) {
                    (Some(x), Some(y)) => (a, b) = (x, y),
                    (None, None) => break,
                    _ => panic!("root {root:04x}: page counts differ"),
                }
            }
        }
        assert!(saved > 0);
    }

    #[test]
    fn original_rom_linked_message_provenance() {
        let rom_path =
            std::env::var("OOT_MESSAGE_ROM").expect("set OOT_MESSAGE_ROM for source evidence");
        let segments = std::env::var("OOT_MESSAGE_SEGMENTS").expect("set OOT_MESSAGE_SEGMENTS");
        let rom = super::rom::Rom::load(
            std::path::Path::new(&rom_path),
            std::path::Path::new(&segments),
        )
        .unwrap();
        for (root, next_id) in [
            (0x1008, 0x1009),
            (0x100A, 0x100B),
            (0x100C, 0x100D),
            (0x100E, 0x1019),
            (0x10D7, 0x10D8),
        ] {
            let bytes = super::msg::extract_dialogue(&rom, root).unwrap();
            let mut page = Message::new(&bytes).unwrap();
            assert!(page.gameplay_supported());
            let mut found = false;
            while let Some(next) = page.next_box() {
                if page.terminal == Terminal::Linked {
                    assert_eq!(next.text_id, next_id);
                    found = true;
                }
                page = next;
            }
            assert!(
                found,
                "root {root:04x} must retain linked target {next_id:04x}"
            );
        }
    }
}

#[test]
fn skulltula_token_digits_match_the_save_without_leading_zeroes() {
    for n in 0i16..=100 {
        let chars: Vec<u8> = (0..3).map(|place| runtime::token_digit(n, place)).filter(|&c| c != 0).collect();
        assert_eq!(chars, n.to_string().as_bytes());
    }
    assert_eq!(runtime::token_digit(-1, 0), b'0');
    assert_eq!(runtime::token_digit(100, 3), 0);
}
