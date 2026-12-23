//! The En_Wonder_Item and En_Wonder_Talk2 decode (`game/src/wonder.rs`) against the cooked Kokiri actor lists (`make extract`).
//! Skips (and says so) when `data/` has not been cooked.
use oot_fixed_check::{actors::Oact, wonder};

fn cooked(name: &str) -> Option<Vec<u32>> {
    let path = format!("{}/../../data/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(path).ok()?;
    let mut words = vec![0u32; bytes.len().div_ceil(4)];
    for (i, chunk) in bytes.chunks(4).enumerate() {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        words[i] = u32::from_le_bytes(word);
    }
    Some(words)
}

fn view(words: &[u32]) -> Oact<'_> {
    let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4) };
    Oact::new(bytes).expect("OACT")
}

#[test]
fn room_0_holds_the_ten_wonder_items_and_four_talk_spots_the_port_decodes() {
    let Some(words) = cooked("scenes/spot04_room_0.oact") else {
        eprintln!("data/ not cooked: skipped");
        return;
    };
    let room = view(&words);
    let items: Vec<_> = room.entries().iter().filter(|e| e.id == 0x112).collect();
    let talks: Vec<_> = room.entries().iter().filter(|e| e.id == 0x185).collect();
    assert_eq!((items.len(), talks.len()), (10, 4));
    let count = |mode: u8| items.iter().filter(|e| wonder::mode(e.params) == mode).count();
    // One slash switch, one ordered chain of two tags, one free chain of two tags, three single spots.
    assert_eq!(count(wonder::INTERACT_SWITCH), 1);
    assert_eq!((count(wonder::MULTITAG_ORDERED), count(wonder::TAG_POINT_ORDERED)), (1, 2));
    assert_eq!((count(wonder::MULTITAG_FREE), count(wonder::TAG_POINT_FREE)), (1, 2));
    assert_eq!(count(wonder::PROXIMITY_DROP), 3);
    // Every chain's points are all present, once each, and every drop is one the port gives.
    for (chain, tag) in [(wonder::MULTITAG_ORDERED, wonder::TAG_POINT_ORDERED), (wonder::MULTITAG_FREE, wonder::TAG_POINT_FREE)] {
        let head = items.iter().find(|e| wonder::mode(e.params) == chain).unwrap();
        let (points, _) = wonder::multitag_shape(head.rot_z).unwrap();
        let mut found: Vec<i16> = items.iter().filter(|e| wonder::mode(e.params) == tag).map(|e| e.rot_z & 0xFF).collect();
        found.sort();
        assert_eq!(found, (0..i16::from(points)).collect::<Vec<_>>());
    }
    for item in items.iter().filter(|e| wonder::mode(e.params) != wonder::TAG_POINT_FREE && wonder::mode(e.params) != wonder::TAG_POINT_ORDERED) {
        assert!(wonder::port_kind(wonder::drop_id(item.params)).is_some());
    }
    // One forced Navi text (0x218, switch 31), three lock-only target spots.
    let forced: Vec<_> = talks.iter().filter(|e| wonder::talk_mode(e.params) == wonder::TALK_FORCED).collect();
    assert_eq!(forced.len(), 1);
    assert_eq!((wonder::talk_text(forced[0].params), wonder::switch_flag(forced[0].params)), (0x218, Some(31)));
    assert_eq!(talks.iter().filter(|e| wonder::talk_mode(e.params) == wonder::TALK_LOCK_ONLY).count(), 3);
}

#[test]
fn room_2_holds_two_switchless_drops_and_the_boulder() {
    let Some(words) = cooked("scenes/spot04_room_2.oact") else {
        eprintln!("data/ not cooked: skipped");
        return;
    };
    let room = view(&words);
    let items: Vec<_> = room.entries().iter().filter(|e| e.id == 0x112).collect();
    assert_eq!(items.len(), 2);
    for item in items {
        assert_eq!((wonder::mode(item.params), wonder::switch_flag(item.params)), (wonder::PROXIMITY_DROP, None));
    }
    let boulder: Vec<_> = room.entries().iter().filter(|e| e.id == 0x130).collect();
    assert_eq!(boulder.len(), 1);
    assert_eq!((boulder[0].params, boulder[0].rot_z), (0xC02, 1));
}
