//! OSFB and OSFX each use byte indices. Pending groups use a ninth bit to select the bank.
pub const MAX_SAMPLES: usize = 42;
pub const MAX_EFFECTS: usize = 64;
pub const MAX_VOICES: usize = 171;
/// Both spider laughs are the same cooked voice. The cooker checks this
/// before dropping the duplicate. Keep the requested ID for diagnostics.
pub const fn resident_id(id: u16) -> u16 {
    if id == 0x39F2 { 0x386A } else { id }
}
pub const AREA_VOICES: usize = u8::MAX as usize;
pub const EXT_VOICE: u16 = 256;
const _: () = assert!(MAX_VOICES <= EXT_VOICE as usize);
/// SPU RAM bytes of the Deku Tree's sounds that every room's set shares: a room change reads the ones after them (the cook checks it).
pub const TREE_SHARED: usize = 43_184;

/// This slot lies inside one instrument used exclusively by the Kokiri theme.
/// The cook checks its extent and every other song in the bank before reuse.
pub const MOUTH_AT: u32 = 0x1E560 + 166_864;
pub const MOUTH_SECTORS: usize = 6;

pub const RIVER_BYTES: usize = 46_688;
/// The two dry-only chest samples immediately after the fanfare loan.
pub const CHEST_BYTES: usize = 9_088;
/// The two Baba voices that the lair also keeps, lent only while
/// Kokiri room zero (no Babas) owns the Forest's active sounds.
pub const STONE_AT: usize = 0x123f0;
pub const STONE_BYTES: usize = 28_768;
pub const STONE_SECTORS: usize = STONE_BYTES.div_ceil(2048);
/// Free play borrows the Forest's melee and movement samples. Always
/// restore from the shared play set, away from the room-specific chest loan.
pub const OCARINA_AT: usize = 34 * 2048;
/// The Field movement samples follow its bank, fanfare and effects tables.
pub const FIELD_PLAY_SECTOR: usize = 124;
