//! Packed animation clips: the decoder for SKM animations with `AnimDesc.flags` bit 1 set.
//!
//! The cook (`tools/oot-extract/src/clippack.rs`) stores a clip channel by channel: every one of its `channels` s16 values (root
//! translation plus three rotations per limb) is kept as `base + raw`, `raw` taking `width` bits in every frame, the width being the
//! smallest that holds the channel's span over the clip (0 for a channel that never changes). The packing is lossless: a decoded
//! frame equals the raw frame it came from, value for value (`oot-extract --clip-check` proves it on every shipped bank).
//!
//! ```text
//! block (4-byte aligned, `total` bytes)
//!   u24 total, u8 layout          0 = dense, 128 = 52 of 66 channels (see ZERO_RUNS)
//!   i16 base[stored channels]
//!   u8  width[stored channels]    padded to a multiple of 4
//!   bit streams, one per channel in order, each ceil(frames * width / 8) bytes, frame f at bit f * width
//!   [shared list]                  only with SHARED_LIST, see below
//!   4 zero bytes                   (the decoder reads up to 4 bytes at a time)
//! ```
//!
//! Width codes above 16 describe independently decodable groups of four frames.
//! The high nibble plus one is the first sample's unsigned width, and the low
//! nibble is the signed width of each following delta. No trailing group pad.
//! At most three additions reconstruct a channel. Only non-shared streams
//! use these codes. For a low nibble larger than the high nibble, reverse
//! their roles. Store every fourth anchor and the final frame first, then
//! signed corrections to the line between anchors. A partial final group
//! still uses quarters. This is exact at every frame, including wraparound.
//! The list's five-bit widths remain 1..=16.
//!
//! A clip whose `AnimDesc.flags` has [`SHARED_LIST`] keeps some channels' streams elsewhere: such a channel has width 0 in the table
//! (so the main loop writes its base) and an entry in the list after the streams, `u8 count` then `count` little-endian u32 entries
//! `channel | width << 7 | back << 12`, `back` being the distance from the entry's first byte back to an identical stream (same
//! width, same bytes) earlier in the same animation section: one of this block's own streams or an earlier block's. The cook
//! (`--share-streams`) writes these only between clips of one SKM, so the distance holds wherever the section is copied whole, and
//! the main loop costs what it did before.
//!
//! A clip may also be cooked at half the keyframe rate ([`HALF_RATE`], [`decode_half`]): that one is lossy by design.
//!
//! This file has no dependencies so the cook's host test can include it as the real decoder.

/// Most values in one frame (`skeleton::MAX_LIMBS` limbs and the root, three each).
pub const MAX_CHANNELS: usize = 3 * 33;

/// `AnimDesc.flags` bit 3 (always with bit 1): the block ends its streams with a list of shared channels.
pub const SHARED_LIST: u8 = 8;

/// Link's 66-channel clips can often omit the same fourteen inert components.
/// The cook checks each run before dropping it. Shared references are numbered
/// in packed order. Restore runs from the end so no unread value is overwritten.
pub const LINK_LAYOUT: u8 = 128;
pub const ZERO_RUNS: [(usize,usize); 7] = [(64,66),(54,56),(45,47),(39,42),(24,26),(15,17),(9,10)];

#[inline(always)]
pub fn stored_channels(n: usize, layout: u8) -> Option<usize> {
    match layout {
        0 => Some(n),
        LINK_LAYOUT if n == 66 => Some(52),
        _ => None,
    }
}

pub const SIZE_MASK: usize = 0x00ff_ffff;

/// Bytes in front of the bit streams, before omitting bases.
pub const fn header_bytes(channels: usize) -> usize {
    4 + 2 * channels + ((channels + 3) & !3)
}

#[inline]
fn u32_at(block: &[u8], at: usize) -> usize {
    u32::from_le_bytes(block[at..at + 4].try_into().unwrap()) as usize
}

/// The first sample of each four-frame group is absolute.
#[inline(always)]
pub fn stream_bytes(frames: usize, code: usize) -> usize {
    if code <= 16 { return (frames * code).div_ceil(8); }
    let (hi, lo) = (code >> 4, code & 15);
    if lo > hi {
        let anchors = (frames + 2) / 4 + 1;
        return ((lo + 1) * anchors + hi * (frames - anchors)).div_ceil(8);
    }
    let anchors = frames.div_ceil(4);
    ((1 + (code >> 4)) * anchors + (code & 15) * (frames - anchors) + 7) >> 3
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
/// Whether the block at `bytes[at..]` is a well-formed packed clip of `frames` frames of `channels` values, with a shared list when
/// `shared`. Everything [`decode`] indexes is inside `bytes`: the block itself, and every shared stream before the entry naming it.
pub fn valid(bytes: &[u8], at: usize, channels: usize, frames: usize, shared: bool) -> bool {
    let Some(rest) = bytes.get(at..) else { return false };
    if rest.len() < 4 { return false; }
    let total = u32_at(rest, 0) & SIZE_MASK;
    let Some(channels) = stored_channels(channels, rest[3]) else { return false };
    if total > rest.len() { return false; }
    let block = &rest[..total];
    let header = header_bytes(channels);
    if channels == 0 || channels > MAX_CHANNELS || frames == 0 || block.len() < header + 4 || block.len() % 4 != 0 {
        return false;
    }
    let widths = 4 + 2 * channels;
    let mut streams = 0usize;
    for c in 0..channels {
        let w = block[widths + c] as usize;
        if w > 16 && (w & 15 == 0 || (w & 15) == w >> 4) {
            return false;
        }
        streams += stream_bytes(frames, w);
    }
    if shared {
        let list = header + streams;
        let Some(&count) = block.get(list) else { return false };
        if count == 0 || list + 1 + 4 * count as usize + 4 > block.len() {
            return false;
        }
        for k in 0..count as usize {
            let e = list + 1 + 4 * k;
            let entry = u32_at(block, e);
            let (c, w, back) = ((entry & 0x7F) as usize, ((entry >> 7) & 0x1F) as usize, (entry >> 12) as usize);
            // The source ends at or before the entry, inside `bytes`, with the 3 bytes the decoder may read past it.
            if c >= channels || block[widths + c] != 0 || w == 0 || w > 16 || back > at + e || back < (frames * w).div_ceil(8) {
                return false;
            }
        }
        streams += 1 + 4 * count as usize;
    }
    // The streams (and the list), the 4 guard bytes, then the pad to a multiple of 4.
    (header + streams + 4 + 3) & !3 == block.len()
}

/// A clip cooked at half the keyframe rate (`AnimDesc.flags` bit 2, always with bit 1): its block keeps the even frames, the last
/// one and the odd frames its `keep` words name (bit k of word w: frame 64w + 2k + 1, the ones the cook found too far from the halfway
/// point of their neighbours); any other odd frame is that halfway point (angles along the shorter way round, as `wrapping_sub`
/// gives). The clip keeps its frame count, so it plays for exactly as many ticks as the original. Layout: `u32 keep[]`, one word for
/// every 64 frames ([`keep_bytes`]), then a block of the stored frames.
pub const HALF_RATE: u8 = 4;

/// Bytes of the `keep` words in front of a half-rate block of a `frames`-frame clip.
#[inline(always)]
pub const fn keep_bytes(frames: usize) -> usize {
    4 * frames.div_ceil(64)
}

/// Whether odd frame `2k + 1` is stored (`keep`: the clip's keep words).
#[inline(always)]
fn kept(keep: &[u8], k: usize) -> bool {
    keep[k / 8] >> (k & 7) & 1 != 0
}

/// Index among the stored frames of frame `frame` (or of the first stored frame after it): the even frames below it and the kept
/// odd ones.
#[inline(always)]
pub fn half_index(keep: &[u8], frame: usize) -> usize {
    let (bits, mut odd) = (frame / 2, 0usize);
    let mut w = 0;
    while w * 32 < bits {
        let word = u32_at(keep, 4 * w) as u32;
        let below = bits - w * 32;
        odd += (if below >= 32 { word } else { word & ((1u32 << below) - 1) }).count_ones() as usize;
        w += 1;
    }
    (frame + 1) / 2 + odd
}

/// Frames a half-rate block of a `frames`-frame clip stores.
#[inline(always)]
pub fn half_stored(keep: &[u8], frames: usize) -> usize {
    half_index(keep, frames - 1) + 1
}

/// One channel's value at stored frame `frame`; `at` is the channel's bit stream, `w` its width.
#[inline(always)]
fn channel(block: &[u8], at: usize, w: usize, base: i16, frame: usize) -> i16 {
    if w == 0 {
        return base;
    }
    let bit = frame * w;
    let byte = at + (bit >> 3);
    // A validated stream has four trailing guard bytes. The mask below
    // discards the spare high byte even at width 16 and bit offset 7.
    let word = u32_at(block, byte) as u32;
    base.wrapping_add(((word >> (bit & 7)) & ((1u32 << w) - 1)) as i16)
}

#[inline(always)]
fn delta_channel(block: &[u8], at: usize, code: usize, base: i16, frame: usize, frames: usize) -> i16 {
    let (absolute, delta) = (1 + (code >> 4), code & 15);
    if delta >= absolute {
        let (aw, rw) = (delta + 1, absolute - 1);
        if frame & 3 == 0 || frame + 1 == frames {
            return channel(block, at, aw, base, (frame + 3) >> 2);
        }
        let group = frame >> 2;
        let a = channel(block, at, aw, base, group);
        let b = channel(block, at, aw, base, group + 1);
        let step = b.wrapping_sub(a) as i32 * (frame as i32 & 3) >> 2;
        let bit = ((frames + 2) / 4 + 1) * aw + (frame - group - 1) * rw;
        let word = u32_at(block, at + (bit >> 3)) as u32;
        let correction = ((word >> (bit & 7)) << (32 - rw)) as i32 >> (32 - rw);
        return a.wrapping_add((step + correction) as i16);
    }
    let mut bit = (frame >> 2) * (absolute + 3 * delta);
    let data = &block[at..];
    let read = |b: usize| (u32_at(data, b >> 3) as u32) >> (b & 7);
    let mut value = base.wrapping_add((read(bit) & ((1 << absolute) - 1)) as i16);
    bit += absolute;
    let shift = 32 - delta;
    for _ in 0..(frame & 3) {
        let step = (read(bit) << shift) as i32 >> shift;
        value = value.wrapping_add(step as i16);
        bit += delta;
    }
    value
}

#[inline(always)] // a call to the one copy of the loop
/// Decode frame `frame` (below the clip's frame count) of the [`valid`] block at `bytes[at..]` (a shared list when `shared`) into
/// `out[..channels]`.
pub fn decode(bytes: &[u8], at: usize, channels: usize, frames: usize, frame: usize, shared: bool, out: &mut [i16]) {
    decode_between(bytes, at, channels, frames, frame, false, shared, out);
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
/// Decode frame `frame` of a half-rate clip of `frames` frames ([`HALF_RATE`]): `at` is its `keep` words, the block follows them.
pub fn decode_half(bytes: &[u8], at: usize, channels: usize, frames: usize, frame: usize, shared: bool, out: &mut [i16]) {
    let keep = &bytes[at..at + keep_bytes(frames)];
    let between = frame & 1 == 1 && frame + 1 < frames && !kept(keep, frame / 2);
    decode_between(bytes, at + keep_bytes(frames), channels, half_stored(keep, frames), half_index(keep, frame) - between as usize, between, shared, out);
}

/// Stored frame `frame`, or with `between` the halfway point of it and the next stored frame, of the block at `bytes[at..]`. One copy
/// for [`decode`] and [`decode_half`]: the shared list made two inlined copies cost resident text.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
#[allow(clippy::too_many_arguments)]
fn decode_between(bytes: &[u8], block_at: usize, channels: usize, stored: usize, frame: usize, between: bool, shared: bool, out: &mut [i16]) {
    let block = &bytes[block_at..];
    let compact = block[3] == LINK_LAYOUT;
    let channels = if compact { 52 } else { channels };
    let widths = 4 + 2 * channels;
    let mut at = header_bytes(channels);
    let data = &block[4..widths];
    #[cfg(target_arch = "mips")]
    let bases = {
        // Skm::new checks 4-byte alignment of the blob and each packed
        // offset. Keep words also occupy whole words. Guard independently
        // for other callers of this standalone decoder.
        assert_eq!(data.as_ptr() as usize & 1, 0);
        // SAFETY: the range above is exactly 2*channels readable bytes,
        // aligned, immutably borrowed, and every i16 bit pattern is valid.
        unsafe { core::slice::from_raw_parts(data.as_ptr().cast::<i16>(), channels) }.iter().copied()
    };
    #[cfg(not(target_arch = "mips"))]
    let bases = data.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]]));
    let bits = &block[widths..widths + channels];
    for ((dst, base), &width) in out[..channels].iter_mut().zip(bases).zip(bits) {
        if width == 0 {
            *dst = base;
            continue;
        }
        let w = width as usize;
        if w > 16 {
            let mut v = [0i16; 2];
            for k in 0..1 + between as usize {
                v[k] = delta_channel(block, at, w, base, frame + k, stored);
            }
            *dst = if between { v[0].wrapping_add(v[1].wrapping_sub(v[0]) / 2) } else { v[0] };
            at += stream_bytes(stored, w);
            continue;
        }
        let a = channel(block, at, w, base, frame);
        *dst = if between { a.wrapping_add(channel(block, at, w, base, frame + 1).wrapping_sub(a) / 2) } else { a };
        at += (stored * w + 7) >> 3;
    }
    if shared {
        // The list: each entry's channel, width and the distance back to its stream (the main loop wrote the channel's base).
        let mut e = at + 1;
        for _ in 0..block[at] {
            let entry = u32_at(block, e) as u32;
            let (c, w) = ((entry & 0x7F) as usize, ((entry >> 7) & 0x1F) as usize);
            let src = (block_at + e).wrapping_sub((entry >> 12) as usize);
            // One inlined `channel` for both frames (resident text: the list is rare, the main loop is not).
            let base = out[c];
            let mut v = [0i16; 2];
            for k in 0..1 + between as usize {
                v[k] = channel(bytes, src, w, base, frame + k);
            }
            out[c] = if between { v[0].wrapping_add(v[1].wrapping_sub(v[0]) / 2) } else { v[0] };
            e += 4;
        }
    }
    if compact {
        expand_link(out);
    }
}

#[inline(never)]
fn expand_link(out: &mut [i16]) {
    let out = &mut out[..66];
    let mut end = 66;
    let mut used = 52;
    for (lo,hi) in ZERO_RUNS {
        let start = used - (end - hi);
        out.copy_within(start..used, hi);
        out[lo..hi].fill(0);
        end = lo;
        used = start;
    }
}
