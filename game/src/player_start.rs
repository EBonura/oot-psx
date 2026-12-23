//! Test-only (feature `walktest`): where `forestwalk` stands Link in Kokiri Forest.
//!
//! The default is the end of Mido's passage. A build-time `OOT_PLAYER_START="X Y Z YAW"` (world units, `s16` yaw) puts him
//! anywhere else, so a journey for one Player action (a ladder, a crawl hole, a bush) starts beside it instead of
//! walking from the passage. An optional fifth field names the room the start lies in ("X Y Z YAW ROOM", default 0): the hook
//! requests it the way an En_Holl crossing would, so a start in the sword room (2) builds that room's actors. The shipping
//! build never reads this.
const fn parse(text: &str, index: usize) -> i32 {
    let bytes = text.as_bytes();
    let (mut at, mut field) = (0, 0);
    while field < index {
        while at < bytes.len() && bytes[at] != b' ' { at += 1; }
        while at < bytes.len() && bytes[at] == b' ' { at += 1; }
        field += 1;
    }
    let negative = at < bytes.len() && bytes[at] == b'-';
    if negative { at += 1; }
    let mut value = 0i32;
    while at < bytes.len() && bytes[at] >= b'0' && bytes[at] <= b'9' { value = value * 10 + (bytes[at] - b'0') as i32; at += 1; }
    if negative { -value } else { value }
}
const DEFAULT: &str = "1722 0 110 16336";
const fn or_default(text: Option<&'static str>) -> &'static str {
    match text { Some(text) => text, None => match option_env!("OOT_PLAYER_START") { Some(text) => text, None => DEFAULT } }
}
/// The sixteen presets a journey picks by the shoulder buttons it holds when the hook runs (R2 = 1, L2 = 2, R1 = 4, L1 = 8): the default one
/// (`OOT_PLAYER_START`), then `OOT_PLAYER_START_R2`, `_L2`, `_R2L2`, `_R1`, `_R1R2`, `_R1L2`, `_R1R2L2`, and the same eight with L1
/// (`_L1`, `_L1R2`, ... `_L1R1R2L2`), each falling back to the default.
const TEXTS: [&str; 16] = [
    or_default(None),
    or_default(option_env!("OOT_PLAYER_START_R2")),
    or_default(option_env!("OOT_PLAYER_START_L2")),
    or_default(option_env!("OOT_PLAYER_START_R2L2")),
    or_default(option_env!("OOT_PLAYER_START_R1")),
    or_default(option_env!("OOT_PLAYER_START_R1R2")),
    or_default(option_env!("OOT_PLAYER_START_R1L2")),
    or_default(option_env!("OOT_PLAYER_START_R1R2L2")),
    or_default(option_env!("OOT_PLAYER_START_L1")),
    or_default(option_env!("OOT_PLAYER_START_L1R2")),
    or_default(option_env!("OOT_PLAYER_START_L1L2")),
    or_default(option_env!("OOT_PLAYER_START_L1R2L2")),
    or_default(option_env!("OOT_PLAYER_START_L1R1")),
    or_default(option_env!("OOT_PLAYER_START_L1R1R2")),
    or_default(option_env!("OOT_PLAYER_START_L1R1L2")),
    or_default(option_env!("OOT_PLAYER_START_L1R1R2L2")),
];
/// Link's world position and heading for preset `pick` (bit 0 R2, bit 1 L2, bit 2 R1, bit 3 L1).
pub fn preset(pick: usize) -> ([i32; 3], i16) {
    let text = TEXTS[pick & 15];
    ([parse(text, 0), parse(text, 1), parse(text, 2)], parse(text, 3) as i16)
}
/// The room preset `pick` starts in (its fifth field, 0 when it has none).
pub fn room(pick: usize) -> i8 {
    parse(TEXTS[pick & 15], 4) as i8
}
