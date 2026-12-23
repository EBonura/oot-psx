//! Verify the full path from an NTSC Options confirm to a cold card read.
use oot_pause_check::brightness_card::{self, read_options, write_options, FILE, TITLE};
use psx_display::Brightness;
use psx_mc::{Block, Card, Error, RamCard, FRAME_SIZE};
use std::cell::Cell;
#[path = "../../../tests/ntsc-options/options.rs"]
mod options;
use options::{Effect, Options};

struct Probe<'a> {
    media: &'a mut RamCard,
    reads: &'a Cell<usize>,
    fail: usize,
}

impl Block for Probe<'_> {
    fn read_frame(&mut self, frame: u16, out: &mut [u8; FRAME_SIZE]) -> psx_mc::Result<()> {
        self.reads.set(self.reads.get() + 1);
        if self.reads.get() == self.fail {
            return Err(Error::NoCard);
        }
        self.media.read_frame(frame, out)
    }
    fn write_frame(&mut self, frame: u16, data: &[u8; FRAME_SIZE]) -> psx_mc::Result<()> {
        assert_eq!(self.fail, 0, "attempted a write after a failed read");
        self.media.write_frame(frame, data)
    }
}

#[test]
fn card_removal_during_the_initial_read_cannot_reset_options() {
    let mut media = RamCard::new();
    let reads = Cell::new(0);
    let count = {
        let mut card = Card::new(Probe {
            media: &mut media,
            reads: &reads,
            fail: 0,
        });
        card.format().unwrap();
        let mut ui = Options::default();
        assert_eq!(ui.tick(-1, 0, false, false), Effect::Cursor);
        assert_eq!(ui.tick(0, 1, false, false), Effect::Cursor);
        assert_eq!(ui.tick(1, 0, false, false), Effect::Cursor);
        let Effect::Confirm(pair) = ui.tick(1, -1, true, true) else {
            panic!("B must confirm")
        };
        assert_eq!(pair, [3, 1]);
        assert!(write_options(&mut card, pair));
        assert!(brightness_card::write(&mut card, Brightness::new(2)));
        reads.set(0);
        assert_eq!(read_options(&mut card), Some(pair));
        reads.get()
    };
    assert!(count > 0);
    for fail in 1..=count {
        let mut card = Card::new(Probe {
            media: &mut media,
            reads: &reads,
            fail,
        });
        reads.set(0);
        assert!(!write_options(&mut card, [0, 0]));
        reads.set(0);
        assert!(!brightness_card::write(&mut card, Brightness::new(-1)));
    }
    let mut cold = Card::new(media);
    assert_eq!(read_options(&mut cold), Some([3, 1]));
    assert_eq!(brightness_card::read(&mut cold), Some(Brightness::new(2)));
}

#[test]
fn well_formed_sdk_record_with_out_of_range_game_bytes_is_rejected() {
    let mut card = Card::new(RamCard::new());
    card.format().unwrap();
    let mut p = psx_settings::Profile::<0, 0>::new(psx_pad::ActionMap::new([]));
    for bad in [[4, 0], [0, 2], [255, 255]] {
        p.game_bytes[..2].copy_from_slice(&bad);
        psx_settings::save(&mut card, FILE, TITLE, &p).unwrap();
        assert_eq!(read_options(&mut card), None);
    }
}
