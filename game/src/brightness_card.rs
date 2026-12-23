//! Brightness and File Select options share a `psx_settings` profile on any card device (the console card in the
//! game, a RAM card in the host tests). Every failure is a quiet `None` or `false`: the step stays for the session, the card
//! is never formatted, and the OOTPSX save files are neither read nor written here.
use psx_display::Brightness;
use psx_mc::{Block, Card};
use psx_settings::Profile;

pub const FILE: &str = "BASLUS-00000OOTSET01";
pub const TITLE: &str = "OOT PSX SETTINGS";
const SOUND: usize = 0;
const TARGET: usize = 1;

// Never mistake a transport error or corrupt record for an empty slot.
#[inline(always)]
fn editable<B: Block>(card: &mut Card<B>) -> Option<Profile<0, 0>> {
    // Keep the read and its error handling inside each short-lived owner.
    // Only the title bank and pause overlay can edit these settings.
    let mut record = [0; psx_settings::MAX_RECORD_LEN];
    match card.read(FILE, &mut record) {
        Ok(len) => Profile::decode(&record[..len]).ok(),
        Err(psx_mc::Error::NotFound) => {
            Some(Profile::new(psx_pad::ActionMap::new([])))
        }
        Err(_) => None,
    }
}

/// NTSC sound mode and targeting, in the order used by the SRAM header.
pub fn read_options<B: Block>(card: &mut Card<B>) -> Option<[u8; 2]> {
    read_setup(card)?.1
}

/// Read the settings block once at startup. A damaged mode byte must
/// not turn a valid brightness choice into a second memory card read.
pub fn read_setup<B: Block>(card: &mut Card<B>) -> Option<(Brightness, Option<[u8; 2]>)> {
    let p = psx_settings::load::<_, 0, 0>(card, FILE).ok()?;
    let pair = [p.game_bytes[SOUND], p.game_bytes[TARGET]];
    Some((p.brightness, (pair[0] <= 3 && pair[1] <= 1).then_some(pair)))
}

/// Commit the choices only when leaving Options with B.
pub fn write_options<B: Block>(card: &mut Card<B>, [sound, target]: [u8; 2]) -> bool {
    if sound > 3 || target > 1 { return false; }
    let Some(mut p) = editable(card) else { return false };
    p.game_bytes[SOUND] = sound;
    p.game_bytes[TARGET] = target;
    psx_settings::save(card, FILE, TITLE, &p).is_ok()
}

/// The saved step: `None` for no card, an unformatted card, no file or a damaged file.
pub fn read<B: Block>(card: &mut Card<B>) -> Option<Brightness> {
    read_setup(card).map(|(brightness, _)| brightness)
}

/// Write the step. `false` when it could not be kept: no card, an unformatted card (left unformatted), a full card.
pub fn write<B: Block>(card: &mut Card<B>, brightness: Brightness) -> bool {
    let Some(mut profile) = editable(card) else { return false };
    profile.brightness = brightness;
    psx_settings::save(card, FILE, TITLE, &profile).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use psx_mc::{Error, RamCard, FRAME_SIZE};

    /// A port with nothing in it.
    struct NoCard;
    impl Block for NoCard {
        fn read_frame(&mut self, _: u16, _: &mut [u8; FRAME_SIZE]) -> psx_mc::Result<()> {
            Err(Error::NoCard)
        }
        fn write_frame(&mut self, _: u16, _: &[u8; FRAME_SIZE]) -> psx_mc::Result<()> {
            Err(Error::NoCard)
        }
    }

    fn listed<B: Block>(card: &mut Card<B>) -> usize {
        let mut entries = [psx_mc::Entry { name: [0; psx_mc::MAX_NAME_LEN + 1], name_len: 0, blocks: 0 }; 16];
        card.list(&mut entries).unwrap()
    }

    #[test]
    fn every_step_survives_a_card_and_a_second_write_replaces_the_first() {
        let mut card = Card::new(RamCard::new());
        card.format().unwrap();
        assert_eq!(read(&mut card), None);
        for level in -5..=5 {
            assert!(write(&mut card, Brightness::new(level)));
            assert_eq!(read(&mut card), Some(Brightness::new(level)));
        }
        assert_eq!(listed(&mut card), 1);
    }

    #[test]
    fn no_card_an_unformatted_card_and_a_full_card_are_refused_without_harm() {
        assert!(!write(&mut Card::new(NoCard), Brightness::new(3)));
        assert_eq!(read(&mut Card::new(NoCard)), None);
        let mut blank = Card::new(RamCard::new());
        assert!(!write(&mut blank, Brightness::new(3)));
        assert_eq!(read(&mut blank), None);
        assert!(!blank.is_formatted().unwrap());
        // Fifteen foreign saves fill the card: the setting is dropped, the saves stay.
        let mut full = Card::new(RamCard::new());
        full.format().unwrap();
        for index in 0..15 {
            let mut name = [0u8; 20];
            name.copy_from_slice(b"BASLUS-00000FOREIGNA");
            name[19] = b'A' + index as u8;
            full.write(core::str::from_utf8(&name).unwrap(), "FOREIGN", b"payload").unwrap();
        }
        assert!(!write(&mut full, Brightness::new(-2)));
        assert_eq!(read(&mut full), None);
        assert_eq!(listed(&mut full), 15);
    }

    #[test]
    fn brightness_preserves_options_and_unrelated_settings() {
        let mut card = Card::new(RamCard::new());
        card.format().unwrap();
        let mut p = Profile::<0, 0>::new(psx_pad::ActionMap::new([]));
        p.game_bytes[..3].copy_from_slice(&[3, 1, 49]);
        p.music_volume = 64;
        p.flags = 0x81;
        psx_settings::save(&mut card, FILE, TITLE, &p).unwrap();
        assert!(write(&mut card, Brightness::new(-2)));
        let q = psx_settings::load::<_, 0, 0>(&mut card, FILE).unwrap();
        assert_eq!(q.game_bytes, p.game_bytes);
        assert_eq!(q.music_volume, p.music_volume);
        assert_eq!(q.flags, p.flags);
        assert_eq!(q.brightness, Brightness::new(-2));
    }

    #[test]
    fn options_and_brightness_survive_alternating_writes() {
        let mut card = Card::new(RamCard::new());
        assert!(!write_options(&mut card, [1, 1]));
        assert!(!card.is_formatted().unwrap());
        card.format().unwrap();
        assert!(write_options(&mut card, [3, 1]));
        assert_eq!(read(&mut card), Some(Brightness::new(0)));
        for sound in 0..4 {
            for target in 0..2 {
                let step = Brightness::new(sound as i8 - 2);
                assert!(write(&mut card, step));
                assert!(write_options(&mut card, [sound, target]));
                assert_eq!(read(&mut card), Some(step));
                assert!(!write_options(&mut card, [4, 0]));
                assert!(!write_options(&mut card, [0, 2]));
                assert_eq!(read_options(&mut card), Some([sound, target]));
            }
        }
        assert_eq!(listed(&mut card), 1);
    }

    #[test]
    fn a_damaged_file_reads_as_no_setting() {
        let mut card = Card::new(RamCard::new());
        card.format().unwrap();
        card.write(FILE, TITLE, b"not a settings record").unwrap();
        assert_eq!(read(&mut card), None);
        assert!(!write(&mut card, Brightness::new(1)));
        assert!(!write_options(&mut card, [0, 1]));
        let mut bytes = [0; 64];
        let n = card.read(FILE, &mut bytes).unwrap();
        assert_eq!(&bytes[..n], b"not a settings record");
    }
}
