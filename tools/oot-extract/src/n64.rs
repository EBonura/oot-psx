//! Small big-endian / N64 helpers.

/// Big-endian u32 at `off`.
#[inline]
pub fn be_u32(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Big-endian u16 at `off`.
#[inline]
pub fn be_u16(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}

/// Big-endian signed 16 at `off`.
#[inline]
pub fn be_s16(b: &[u8], off: usize) -> i16 {
    be_u16(b, off) as i16
}

/// Signed 8 at `off`.
#[inline]
pub fn s8(b: &[u8], off: usize) -> i8 {
    b[off] as i8
}

/// Split an N64 segment address into `(segment, offset)`.
#[inline]
pub fn seg_split(addr: u32) -> (usize, usize) {
    (
        ((addr >> 24) & 0x0F) as usize,
        (addr & 0x00FF_FFFF) as usize,
    )
}
