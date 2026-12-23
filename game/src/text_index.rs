//! A text pack's layout: the messages an object kit's talks open, loaded with the kit (`gameplay_objects::Models::texts`).
//!
//! Little-endian: `count: u16`, `buffer words: u16`, then `count` entries of `[text id: u16, byte length: u16, offset in halfwords: u16]`
//! ascending by text id, then the messages. With 0 buffer words each message is its cooked OMSG file, exactly its bytes, at a 4-byte
//! aligned offset from the start of the pack ([`find`]). Otherwise each one is an LZSS stream ([`inflate`]) that decodes to `byte
//! length` bytes, packed at even offsets, and the pack is read with a decode buffer of `buffer words` words, no shorter than its longest
//! message ([`read`]). The cook (`tools/chunk-cp.rs --text-pack` and `--text-pack-lzss`, which also test these decoders against
//! every input) writes it.

pub const HEADER_BYTES: usize = 4;
pub const ENTRY_BYTES: usize = 6;

/// An LZSS match token's low bits: the distance back, less one.
pub const DISTANCE_BITS: u32 = 10;
/// The shortest match a token copies (its high bits hold the length less this).
pub const MIN_MATCH: usize = 2;

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    let b = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Text `id`'s `(byte length, byte offset)` in `pack`, or `None` when the pack does not hold it.
#[inline(always)]
fn entry(pack: &[u8], id: u16) -> Option<(usize, usize)> {
    let count = usize::from(half(pack, 0)?);
    let (mut low, mut high) = (0usize, count);
    while low < high {
        let mid = (low + high) / 2;
        let at = HEADER_BYTES + mid * ENTRY_BYTES;
        // One bounds check for the whole entry: its fields below index a slice of known length.
        let e = pack.get(at..at + ENTRY_BYTES)?;
        let key = u16::from_le_bytes([e[0], e[1]]);
        if key == id {
            let len = usize::from(u16::from_le_bytes([e[2], e[3]]));
            let offset = usize::from(u16::from_le_bytes([e[4], e[5]])) * 2;
            return Some((len, offset));
        }
        if key < id {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    None
}

/// The decode buffer a pack needs, in bytes: 0 for a pack of verbatim messages.
#[inline(always)]
pub fn buffer_bytes(pack: &[u8]) -> Option<usize> {
    Some(usize::from(half(pack, 2)?) * 4)
}

/// The bytes of text `id` in a pack of verbatim messages, or `None` when the pack does not hold it (or is malformed or compressed: an
/// entry that leaves the pack is refused).
#[inline(always)] // One copy in each caller's image: the forest's lookup (resident) and the shop's (shop image).
pub fn find(pack: &[u8], id: u16) -> Option<&[u8]> {
    if half(pack, 2)? != 0 {
        return None;
    }
    let (len, offset) = entry(pack, id)?;
    pack.get(offset..offset.checked_add(len)?)
}

/// The bytes of text `id` in `pack`, verbatim or (for a compressed pack) decoded into the front of `buffer`: `None` when the pack does
/// not hold it, or an entry leaves the pack, or the stream is damaged or longer than `buffer`. A verbatim pack needs no buffer.
#[inline(always)] // Once, in the game's resident lookup (`text_pack::message`).
pub fn read<'a>(pack: &'a [u8], id: u16, buffer: &'a mut [u8]) -> Option<&'a [u8]> {
    let (len, offset) = entry(pack, id)?;
    if half(pack, 2)? == 0 {
        return pack.get(offset..offset.checked_add(len)?);
    }
    let out = buffer.get_mut(..len)?;
    inflate(pack.get(offset..)?, out)?;
    Some(out)
}

/// Fill `out` from the LZSS stream `source`: a flag byte, then eight items (lowest flag bit first), each a literal byte (flag 0) or a
/// little-endian `u16` token (flag 1) that copies `(token >> DISTANCE_BITS) + MIN_MATCH` bytes from `(token & 0x3ff) + 1` bytes
/// back in the output, one at a time (a copy may overlap what it writes). `None` for a token that reaches before the output's start
/// or past its end, or a stream that ends early.
#[inline(always)]
pub fn inflate(source: &[u8], out: &mut [u8]) -> Option<()> {
    let (mut read, mut written, mut flags) = (0usize, 0usize, 0u32);
    while written < out.len() {
        if flags < 2 {
            flags = u32::from(*source.get(read)?) | 0x100;
            read += 1;
        }
        if flags & 1 == 0 {
            *out.get_mut(written)? = *source.get(read)?;
            read += 1;
            written += 1;
        } else {
            let token = usize::from(half(source, read)?);
            read += 2;
            let distance = (token & ((1 << DISTANCE_BITS) - 1)) + 1;
            let end = written + (token >> DISTANCE_BITS) + MIN_MATCH;
            if distance > written || end > out.len() {
                return None;
            }
            while written < end {
                // SAFETY: `distance` is 1 to `written` and `end` is at most `out.len()`, so both indices are inside `out`.
                unsafe { *out.get_unchecked_mut(written) = *out.get_unchecked(written - distance) };
                written += 1;
            }
        }
        flags >>= 1;
    }
    Some(())
}
