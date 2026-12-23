//! One voice row of an OSFB or OSFX table (see `sfx.rs`) as the game keeps it: 8 bytes, where the file has 10 (OSFB)
//! or 12 (OSFX). The cook keeps a sample index below 128, so the looped flag rides in the sample byte's top bit, and a
//! resident (OSFB) voice's start below 256, so it fits one byte. An OSFX voice's start keeps all 16 bits ([`starts`]):
//! the Deku Tree intro's cutscene has voices that start 403 and 412 updates in. Host code reads the cooked tables through [`read`] too
//! (`tools/oot-extract`'s row test), so the game and the check share one reader.

/// One voice of an effect, as cooked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VoiceRec {
    /// The sample, and in bit 7 whether it loops.
    pub sample: u8,
    pub pitch_q12: u16,
    pub left: u8,
    pub right: u8,
    pub released: u16,
    /// 180 Hz updates after the request (the low byte: an OSFX voice's full start is [`starts`]).
    pub starts: u8,
}

/// Bit 7 of [`VoiceRec::sample`]: the sample loops.
pub const LOOPED: u8 = 0x80;

/// The full 16-bit start of the voice row at the start of `v` (an OSFX row's: [`VoiceRec::starts`] keeps the low byte).
#[inline(always)]
pub fn starts(v: &[u8]) -> u16 {
    u16::from_le_bytes([v[8], v[9]])
}

/// The voice row at the start of `v` (at least 9 bytes: u8 sample, u8 flags (bit 0 looped), u16 pitch_q12, u8 left,
/// u8 right, u16 released, u16 starts of which the low byte is kept). The flags' other bits (an OSFX v2 voice's
/// envelope high bits) are not part of the row.
#[inline(always)]
pub fn read(v: &[u8]) -> VoiceRec {
    VoiceRec {
        sample: v[0] | v[1] << 7,
        pitch_q12: u16::from_le_bytes([v[2], v[3]]),
        left: v[4],
        right: v[5],
        released: u16::from_le_bytes([v[6], v[7]]),
        starts: v[8],
    }
}
