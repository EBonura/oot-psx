//! A bundle chunk: several cooked parts in one pack chunk, read with one CD command instead of one seek and read per part.
//!
//! Layout (all words little-endian): `count: u32`, `len: u32` for each part, then the parts back to back, each padded with zeros to a multiple
//! of 4 bytes (so every part starts on a word of the arena). The cook (`tools/chunk-cp.rs --bundle`, which also tests this decoder) writes it; a part's bytes are exactly the
//! file it was cut from, so a part decodes like the chunk it replaces. A bundle repeats the parts of every other bundle that shares them (the
//! chest set sits in every chest reward's bundle): the disc has room, a CD seek costs more than a few KB of reading.

/// The most parts a bundle holds (the caller's view table; the Deku Tree's ending's bundle has 18, `ending::PARTS`).
pub const MAX_PARTS: usize = 20;
/// The most parts the cook writes: a creation scene's ending bundle holds its own actors' parts after [`MAX_PARTS`] (`ending::BUNDLE_PARTS`,
/// read with a table of that size).
#[allow(dead_code)]
pub const MAX_WRITE_PARTS: usize = 32;

/// The part table of a bundle: `out[i]` is the `i`th part. Returns the part count, or `None` when the bytes are not a bundle of at most `out.len()`
/// parts that exactly fills them.
pub fn parts<'a>(bytes: &'a [u8], out: &mut [Option<&'a [u8]>]) -> Option<usize> {
    let word = |at: usize| -> Option<usize> { Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize) };
    let count = word(0)?;
    if count == 0 || count > out.len() {
        return None;
    }
    let mut at = 4usize.checked_add(count.checked_mul(4)?)?;
    for (i, slot) in out.iter_mut().enumerate().take(count) {
        let len = word(4 + 4 * i)?;
        *slot = Some(bytes.get(at..at.checked_add(len)?)?);
        at = at.checked_add(len.checked_add(3)? & !3)?;
    }
    // The last part's padding may be missing from the chunk's byte size; nothing may follow it.
    let last = word(4 * count)?;
    (at.checked_sub(last.wrapping_neg() & 3)? == bytes.len()).then_some(count)
}

/// The bytes of a bundle part the game still reads once the part's textures are in VRAM: a room model (PRM) keeps its header, mesh and
/// texture table, and its texture blobs, which end the file, go. A PRM with a trailer (animated textures) and any other part stay whole.
#[inline(always)]
pub fn settled_len(part: &[u8]) -> usize {
    let len = part.len();
    let half = |at: usize| usize::from(part[at]) | usize::from(part[at + 1]) << 8;
    if len < 20 || &part[..3] != b"PRM" || matches!(&part[len - 4..], b"TANM" | b"INST") {
        return len;
    }
    let stride = if part[3] == 3 { 8 } else { 12 };
    (half(16) + (half(18) << 16) + half(10) * stride).min(len)
}

/// Required words once a temporary room-list bundle has uploaded its textures.
/// The input has already passed parts() and is bounded by the room slot.
#[inline(always)]
#[allow(dead_code)]
pub fn retained_words(parts: &[Option<&[u8]>]) -> usize {
    parts.iter().flatten().map(|p| settled_len(p).div_ceil(4)).sum()
}

/// Close the parts `views` up over the bytes the game no longer reads ([`settled_len`]): each part moves down onto the end of the
/// one before, the first onto `to`. Returns the word the kept bytes end at; the caller gives everything from there to the arena's
/// top back. The views are updated to the moved bytes. With a null destination
/// this measures the retained bytes without writing the arena or changing views.
///
/// # Safety
/// For a non-null destination each part occupies whole aligned arena words in order.
/// The destination is either at or below the first part, or in a disjoint allocation
/// sized by a preceding measurement. Only these views refer to the moved parts.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
#[allow(dead_code)]
pub unsafe fn settle(views: &mut [Option<&[u8]>], mut to: usize) -> usize {
    let measure_only = to == 0;
    for view in views.iter_mut().flatten() {
        let (from, len) = (view.as_ptr() as usize, settled_len(view));
        if !measure_only && from != to {
            for at in (0..len).step_by(4) {
                ((to + at) as *mut u32).write(((from + at) as *const u32).read());
            }
        }
        if !measure_only { *view = core::slice::from_raw_parts(to as *const u8, len); }
        to += (len + 3) & !3;
    }
    to
}

/// A set read as two chunks (`tools/chunk-cp.rs --split-set`), so that each read's sectors land on what the one before kept. The
/// first chunk is the set's bundle header, whose lengths are what each part keeps once its textures are in VRAM, then every part but
/// the last (an SKM among them with its pixels cooked out, `skeleton::TexDesc::tail_offset`), then the texel tail of those pixels.
/// The second chunk is the last part whole: once its textures are up the game keeps its first bytes (the header's last length),
/// which follow the first chunk's kept bytes in the arena, and the kept bytes are a bundle [`parts`] reads.
/// Returns the first part, the texel tail (which starts where the kept bytes end) and the header's last length.
#[inline(always)]
pub fn split_head(first: &[u8]) -> Option<(&[u8], &[u8], usize)> {
    let word = |at: usize| -> Option<usize> { Some(u32::from_le_bytes(first.get(at..at + 4)?.try_into().ok()?) as usize) };
    let count = word(0)?;
    if !(2..=MAX_PARTS).contains(&count) {
        return None;
    }
    let mut at = 4 + 4 * count;
    let part = first.get(at..at.checked_add(word(4)?)?)?;
    for i in 0..count - 1 {
        at = at.checked_add(word(4 + 4 * i)?.checked_add(3)? & !3)?;
    }
    Some((part, first.get(at..)?, word(4 * count)?))
}

// ── Skeleton pairs ──
/// Two skeletons in one chunk that share clip data (the Kokiri boy and girl: both bodies play object_os_anime, so nine of their
/// clips are the same bytes).
///
/// Layout, written by `tools/chunk-cp.rs --skm-pair`:
/// `[first: header .. anim descriptors][second, verbatim][first's own clips][first's textures][u32 second_at][u32 second_len]["SKP1"]`.
/// The first view is everything before the 12 byte tail; the second view is its own file, unchanged. The second file sits inside
/// the first's animation section, so a clip of the first that the second also holds points at the second's copy (a plain
/// `AnimDesc::data_offset`, which `Skm::new` checks like any other). No reader changes: each view is an ordinary SKM.
/// (This file is shared with the host packer through `#[path]`.)
///
/// The tail's magic.
pub const SKM_PAIR_MAGIC: &[u8; 4] = b"SKP1";
/// The tail: second_at, second_len, magic.
pub const SKM_PAIR_TAIL: usize = 12;

/// A little-endian word of a pair's tail. [`skm_pair`] is its one caller: in the Mode image with it.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
fn pair_word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// The first and the second skeleton's bytes, or `None` when the chunk is not a pair or its tail does not fit. Only kit loads read
/// pairs: in the Mode image.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
pub fn skm_pair(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let len = bytes.len();
    if len < SKM_PAIR_TAIL || &bytes[len - 4..] != SKM_PAIR_MAGIC {
        return None;
    }
    let (at, size) = (pair_word(bytes, len - SKM_PAIR_TAIL), pair_word(bytes, len - 8));
    let end = at.checked_add(size)?;
    if at % 4 != 0 || end > len - SKM_PAIR_TAIL {
        return None;
    }
    Some((&bytes[..len - SKM_PAIR_TAIL], &bytes[at..end]))
}

/// Format 3 exchanges the chest light geometry (3) and the small chest's
/// heart message (8; its model is the Dungeon kit's placed heart). Both rooms
/// then fit their original sector totals with maps.
/// The exchange is its own inverse: the guest swaps views, never bytes.
#[allow(dead_code)]
pub const SLOT_MAGIC: &[u8; 4] = b"RKI3";

#[inline(always)]
#[allow(dead_code)]
pub fn slot_order<T>(parts: &mut [T]) {
    parts.swap(3, 8);
}

/// Rooms 2 and 10 have no INST or TANM footer. Strip
/// this trailer before exposing the PRM view to ordinary room consumers.
#[inline(always)]
#[allow(dead_code)]
pub fn slot_tail(view: &[u8]) -> Option<(&[u8], &[u8])> {
    let (data, footer) = view.split_at_checked(view.len().checked_sub(8)?)?;
    if &footer[4..] != SLOT_MAGIC {
        return None;
    }
    let len = u32::from_le_bytes(footer[..4].try_into().ok()?) as usize;
    let (mesh, tail) = data.split_at_checked(data.len().checked_sub(len)?)?;
    (mesh.len() >= 20 && mesh.len() % 4 == 0 && len >= 20).then_some((mesh, tail))
}

/// The room slot and the kit coexist until room_kit_leave, which clears
/// all ten views before the next room's stream can overwrite the slot.
#[inline(always)]
#[allow(dead_code)]
pub fn slot_parts<'a>(
    kit: &'a [u8],
    tail: &'a [u8],
    out: &mut [Option<&'a [u8]>],
) -> bool {
    // The kit's own six parts, then the chest's texel tail (`chunk-cp --texel-tail`), which goes last: part 9, behind the tail's three.
    let count = parts(kit, &mut out[..7]);
    let texels = out[6].take();
    if out.len() < 10 || count != Some(7) || parts(tail, &mut out[6..9]) != Some(3) {
        return false;
    }
    slot_order(&mut out[..9]);
    out[9] = texels;
    true
}

#[cfg(test)]
mod stage_tests {
    use super::*;

    #[repr(align(4))]
    struct Words<const N: usize>([u8; N]);

    #[test]
    fn only_static_texture_payloads_can_be_replaced_by_the_next_room() {
        let mut model = [0x55u8; 44];
        model[..20].fill(0);
        model[..4].copy_from_slice(b"PRM\x03");
        model[10] = 1;
        model[16] = 20;
        let mut animated = model;
        animated[39..43].copy_from_slice(b"TANM");
        let mut instanced = model;
        instanced[39..43].copy_from_slice(b"INST");
        let (model, animated, instanced) = (Words(model), Words(animated), Words(instanced));
        let (actors, clips) = (Words(*b"OACT1   "), Words(*b"SKM "));
        let parts: [Option<&[u8]>; 6] = [
            Some(&actors.0[..5]), Some(&model.0[..43]), None, Some(&animated.0[..43]), Some(&instanced.0[..43]), Some(&clips.0[..3]),
        ];
        let expected = 2 + 7 + 11 + 11 + 1;
        assert_eq!(retained_words(&parts), expected);
        let mut storage = [0x12345678u32; 34];
        let mut views = parts;
        let base = storage.as_mut_ptr() as usize + 4;
        // SAFETY: all source parts start on words with initialized padding and
        // the measured space lies entirely inside a separate word buffer.
        unsafe {
            assert_eq!(settle(&mut views, 0), expected * 4);
            assert_eq!(views, parts);
            assert_eq!(settle(&mut views, base), base + expected * 4);
        }
        for (i, copied) in views.iter().enumerate() {
            let len = if i == 1 { 28 } else { parts[i].map_or(0, |part| part.len()) };
            assert_eq!(*copied, parts[i].map(|part| &part[..len]));
            if let Some(bytes) = copied {
                let ptr = bytes.as_ptr() as usize;
                assert!(ptr >= base && ptr + bytes.len() <= base + 4 * expected);
                assert_eq!(ptr % 4, 0);
            }
        }
        assert_eq!((storage[0], storage[33]), (0x12345678, 0x12345678));
    }
}
