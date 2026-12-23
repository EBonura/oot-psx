//! Room chunks whose textures go from the disc straight into VRAM: only the mesh, the texture table and the trailers stay in RAM.
//!
//! A PRM room chunk is the header, the chunk table, the mesh, the texture table (everything up to `base`), the texture blobs (up
//! to `blob_end`) and the trailers (`TANM`, `INST`; see `prm.rs`). The sectors before `base` are read straight into the room
//! slot; the rest go through a ring in the arena above everything loaded, just big enough for the room's largest blob and one
//! sector. Each blob is uploaded (`vram::RoomTextures`) as soon as its last byte is in, in table order, so VRAM ends up holding
//! exactly what `vram::upload` makes of the whole chunk; the trailers are copied to the slot right after `base` and their
//! offsets moved down by the texture data's length. The view left in the slot is a valid PRM whose header says its textures
//! were streamed (`Prm::textures_streamed`).
//!
//! The read is one `loader::read_into` of the chunk: the same sectors in the same order as `loader::load_into`, so a read plan
//! takes it as it took the whole-chunk read.
//!
//!
//! None of this is resident. A Deku Tree room change streams in the Door image (`tree_door::Op::Room`), whose copy hands the
//! loader its own two functions through `loader::FnSink` (its vtable points at resident code) and links the mip levels last
//! ([`finish`]). A scene's start room comes whole through the arena instead ([`whole`], in the Mode image): the Mode image is
//! read at every scene change, so it carries only the copy into the slot.

use crate::loader::{self, FnSink, LoadError};
use crate::prm::{Prm, TEXTURES_STREAMED, TEXTURE_COUNT_AT};
use crate::vram::RoomTextures;

/// The two parts of a copy that run from more than one place, out of line in the copy's image.
trait Copy {
    fn drain(s: &mut Stream) -> bool;
    fn open_ring(s: &mut Stream) -> bool;
}

const SECTOR: usize = 2048;

struct Stream {
    slot: *mut u8,
    slot_len: usize,
    /// The chunk's size in bytes.
    size: usize,
    /// Texture table: where it starts, its entry stride, its entry count; `base` is where it ends.
    table: usize,
    stride: usize,
    count: usize,
    base: usize,
    /// End of the last texture blob: the trailers follow.
    blob_end: usize,
    ring: *mut u8,
    ring_len: usize,
    /// Chunk offset of `ring[0]` and the bytes the ring holds from there.
    at: usize,
    fill: usize,
    /// The next texture to upload.
    next: usize,
    textures: Option<RoomTextures>,
}

#[inline(always)]
fn read_u32(p: *const u8) -> usize {
    // SAFETY: callers pass a pointer to four readable bytes.
    u32::from_le_bytes(unsafe { [*p, *p.add(1), *p.add(2), *p.add(3)] }) as usize
}

impl Stream {
    /// Texture `i`'s blob as (offset from `base`, length).
    #[inline(always)]
    fn entry(&self, i: usize) -> (usize, usize) {
        // SAFETY: the table lies in the slot below `base` (`head` checked it) and has arrived (`open_ring` runs after it).
        let e = unsafe { self.slot.add(self.table + i * self.stride) };
        (read_u32(e), read_u32(unsafe { e.add(4) }))
    }

    /// Sector 0 is in the slot: read the header.
    #[inline(always)]
    fn head(&mut self) -> bool {
        // SAFETY: sector 0 (2048 bytes) was read into the slot.
        let h = unsafe { core::slice::from_raw_parts(self.slot, 20) };
        self.stride = match &h[..4] {
            b"PRM\x03" => 8,
            b"PRM\x04" | b"PRM\x05" => 12,
            _ => return false,
        };
        self.count = usize::from(u16::from_le_bytes([h[TEXTURE_COUNT_AT], h[TEXTURE_COUNT_AT + 1]]));
        self.table = read_u32(h[16..].as_ptr());
        self.base = self.table + self.count * self.stride;
        self.count & usize::from(TEXTURES_STREAMED) == 0 && self.base & 3 == 0 && self.base <= self.size
            && self.base.div_ceil(SECTOR) * SECTOR <= self.slot_len
    }

    /// Every byte before `base` has arrived: size the ring for the largest blob and take it from the arena.
    #[inline(always)]
    fn open_ring_body(&mut self) -> bool {
        let (mut end, mut largest) = (0, 0);
        for i in 0..self.count {
            let (offset, len) = self.entry(i);
            // The blobs must come in table order: each is uploaded when its last byte is in.
            if offset < end {
                return false;
            }
            end = offset + len;
            largest = largest.max(len);
        }
        self.blob_end = self.base + end;
        let Ok(ring) = loader::transient_words((largest.div_ceil(4) * 4 + SECTOR) / 4) else { return false };
        self.ring_len = ring.len() * 4;
        self.ring = ring.as_mut_ptr().cast();
        self.at = self.base;
        self.blob_end <= self.size
    }

    /// Upload every blob the ring now holds whole, then drop what is done; past the last blob, move the trailers into the slot.
    #[inline(always)]
    fn drain_body(&mut self) -> bool {
        if self.textures.is_none() {
            self.textures = Some(RoomTextures::begin());
        }
        while self.next < self.count {
            let (offset, len) = self.entry(self.next);
            let start = self.base + offset;
            if start < self.at {
                return false;
            }
            if start + len > self.at + self.fill {
                // Keep from the next blob's first byte (or all that came, when it has not started yet).
                let keep = start.min(self.at + self.fill) - self.at;
                // SAFETY: both ranges lie in the ring; `copy` allows the overlap.
                unsafe { core::ptr::copy(self.ring.add(keep), self.ring, self.fill - keep) };
                self.fill -= keep;
                self.at += keep;
                return true;
            }
            // SAFETY: the blob lies in the ring's filled part.
            let blob = unsafe { core::slice::from_raw_parts(self.ring.add(start - self.at), len) };
            if let Some(textures) = self.textures.as_mut() {
                textures.texture(self.next, blob);
            }
            self.next += 1;
        }
        let (from, to) = (self.at.max(self.blob_end), self.at + self.fill);
        if to > from {
            let dst = self.base + (from - self.blob_end);
            if dst + (to - from) > self.slot_len {
                return false;
            }
            // SAFETY: source in the ring's filled part, destination in the slot (checked above); they do not overlap.
            unsafe { core::ptr::copy_nonoverlapping(self.ring.add(from - self.at), self.slot.add(dst), to - from) };
        }
        self.at = to;
        self.fill = 0;
        true
    }

    #[inline(always)]
    fn place<C: Copy>(&mut self, index: u32) -> Option<*mut u32> {
        let at = index as usize * SECTOR;
        if index == 0 || at < self.base {
            // SAFETY: in the slot (checked).
            return (at + SECTOR <= self.slot_len).then(|| unsafe { self.slot.add(at) }.cast());
        }
        if self.ring.is_null() && !C::open_ring(self) {
            return None;
        }
        // SAFETY: in the ring (checked).
        (self.fill + SECTOR <= self.ring_len).then(|| unsafe { self.ring.add(self.fill) }.cast())
    }

    #[inline(always)]
    fn take<C: Copy>(&mut self, index: u32, bytes: usize) -> bool {
        let at = index as usize * SECTOR;
        let valid = (bytes - at).min(SECTOR);
        if index == 0 {
            self.size = bytes;
            if !self.head() {
                return false;
            }
        }
        if at < self.base {
            // The sector went to the slot; the part of it past `base` is texture data (or a trailer) for the ring.
            if at + SECTOR > self.slot_len {
                return false;
            }
            if at + valid <= self.base {
                return true;
            }
            if self.ring.is_null() && !C::open_ring(self) {
                return false;
            }
            let n = at + valid - self.base;
            if self.fill + n > self.ring_len {
                return false;
            }
            // SAFETY: from the slot's arrived sector to the ring's free part (checked); slot and ring do not overlap.
            unsafe { core::ptr::copy_nonoverlapping(self.slot.add(self.base), self.ring.add(self.fill), n) };
            self.fill += n;
        } else {
            // `place` put it in the ring unless the ring was full (then it went to the scratch sector).
            if self.ring.is_null() || self.fill + SECTOR > self.ring_len {
                return false;
            }
            self.fill += valid;
        }
        C::drain(self)
    }
}

/// Read room chunk `id` into `slot`, its textures into VRAM: the room's view (as `loader::load_into` returns the whole chunk).
/// `place` and `take` are the image copy's own `Stream::place` and `Stream::take`.
#[inline(always)]
fn run<C: Copy>(id: u32, slot: &mut [u32], place: unsafe fn(*mut (), usize, u32) -> Option<*mut u32>,
    take: unsafe fn(*mut (), usize, u32, &[u32], usize) -> bool) -> Result<&'static [u8], LoadError> {
    let mut s = Stream {
        slot: slot.as_mut_ptr().cast(),
        slot_len: slot.len() * 4,
        size: 0,
        table: 0,
        stride: 0,
        count: 0,
        base: 0,
        blob_end: 0,
        ring: core::ptr::null_mut(),
        ring_len: 0,
        at: 0,
        fill: 0,
        next: 0,
        textures: None,
    };
    loader::read_into(id, 1, &mut FnSink { ctx: core::ptr::addr_of_mut!(s).cast(), place, take })?;
    // A chunk that ends inside its head never opened the ring: its texture data is empty.
    if s.ring.is_null() && !C::open_ring(&mut s) {
        return Err(LoadError::Format);
    }
    if s.textures.is_none() && !C::drain(&mut s) {
        return Err(LoadError::Format);
    }
    if s.next != s.count || s.at != s.size {
        return Err(LoadError::Format);
    }
    view_of(s.slot, s.size, s.base, s.blob_end)
}

/// The view a room's head and trailers make once they lie in `slot`'s first bytes (the head up to `base`, then the trailers that
/// followed the texture blobs at `blob_end`): the trailers' offsets moved down by the texture data left out, the header's streamed
/// flag set. Resident, out of line: the Mode and Door images and [`trim`] share it.
#[inline(never)]
#[optimize(size)]
pub(crate) fn view_of(slot: *mut u8, size: usize, base: usize, blob_end: usize) -> Result<&'static [u8], LoadError> {
    let gap = blob_end - base;
    let len = size - gap;
    // SAFETY: the head and the trailers were written into the slot's first `len` bytes; the slot lives as long as the arena.
    let view: &'static mut [u8] = unsafe { core::slice::from_raw_parts_mut(slot, len) };
    // The trailers' offsets, from the last footer back (`Prm::instances`): each moves down by the texture data left out.
    let mut end = len;
    while end >= base + 12 {
        let tanm = match &view[end - 4..end] {
            b"TANM" => true,
            b"INST" => false,
            _ => break,
        };
        let offset = read_u32(view[end - 12..].as_ptr());
        if offset < blob_end || offset - gap > end - 12 {
            return Err(LoadError::Format);
        }
        let moved = offset - gap;
        for (k, b) in (moved as u32).to_le_bytes().into_iter().enumerate() {
            view[end - 12 + k] = b;
        }
        if !tanm {
            break;
        }
        end = moved;
    }
    Prm::new(view).ok_or(LoadError::Format)?;
    view[TEXTURE_COUNT_AT + 1] |= (TEXTURES_STREAMED >> 8) as u8;
    Ok(view)
}

/// A scene's start room (the Mode image, `scene_bundle::load`): the whole chunk read above everything loaded, as `loader::load_into`
/// reads it, its textures uploaded from there by the resident `vram::upload`, then its head and trailers copied into `slot` (the same
/// view [`door::stream`] leaves) and the chunk given back. The scene start has the arena room for the whole chunk for that moment, and
/// the Mode image, read at every scene change, needs no copy of the streaming code.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
pub fn whole(id: u32, slot: &mut [u32]) -> Result<&'static [u8], LoadError> {
    let mark = loader::mark();
    let result = (|| {
        let chunk = loader::load_result(id)?;
        crate::vram::upload(&Prm::new(chunk).ok_or(LoadError::Format)?);
        // SAFETY: the chunk lies above the slot in the arena (loaded after it); `trim` checks the slot's length.
        unsafe { trim(chunk, slot.as_mut_ptr().cast(), slot.len() * 4) }
    })();
    loader::release(mark);
    result
}

/// A whole room chunk's head (up to the end of its texture table) and trailers copied to `to`, at most `room` bytes, leaving its
/// texture data out: the view [`view_of`] makes of them. Resident, out of line: [`whole`] (the Mode image) and
/// `vram::room_set_settle` share it.
///
/// # Safety
/// `to` is writable for `room` bytes, at or below the chunk's start or past its end (the copies go in address order).
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn trim(chunk: &[u8], to: *mut u8, room: usize) -> Result<&'static [u8], LoadError> {
    // The header (`Stream::head`): the texture table's stride, count and offset; `base` is where the table ends.
    let stride = if chunk[3] == 3 { 8 } else { 12 };
    let count = usize::from(u16::from_le_bytes([chunk[TEXTURE_COUNT_AT], chunk[TEXTURE_COUNT_AT + 1]]));
    let table = read_u32(chunk[16..].as_ptr());
    let base = table + count * stride;
    let mut end = 0;
    for i in 0..count {
        let e = chunk[table + i * stride..].as_ptr();
        // SAFETY: the entry lies in the chunk (the slice above checked its first byte; Prm::new checked the table).
        end = end.max(read_u32(e) + read_u32(unsafe { e.add(4) }));
    }
    let blob_end = base + end;
    if count & usize::from(TEXTURES_STREAMED) != 0 || blob_end > chunk.len() || chunk.len() - end > room {
        return Err(LoadError::Format);
    }
    core::ptr::copy(chunk.as_ptr(), to, base);
    core::ptr::copy(chunk.as_ptr().add(blob_end), to.add(base), chunk.len() - blob_end);
    view_of(to, chunk.len(), base, blob_end)
}

/// One copy of the streaming code in the image `$section`: `$copy::stream`.
macro_rules! image_copy {
    ($copy:ident, $section:literal) => {
        pub mod $copy {
            use super::{run, LoadError, Stream};
            pub struct Here;
            impl super::Copy for Here {
                #[inline(never)]
                #[optimize(size)]
                #[cfg_attr(target_arch = "mips", link_section = $section)]
                fn drain(s: &mut Stream) -> bool {
                    s.drain_body()
                }
                #[inline(never)]
                #[optimize(size)]
                #[cfg_attr(target_arch = "mips", link_section = $section)]
                fn open_ring(s: &mut Stream) -> bool {
                    s.open_ring_body()
                }
            }
            #[inline(never)]
            #[optimize(size)]
            #[cfg_attr(target_arch = "mips", link_section = $section)]
            unsafe fn place(s: *mut (), _part: usize, index: u32) -> Option<*mut u32> {
                // SAFETY: `run` passes its own `Stream` as the context.
                unsafe { (*s.cast::<Stream>()).place::<Here>(index) }
            }
            #[inline(never)]
            #[optimize(size)]
            #[cfg_attr(target_arch = "mips", link_section = $section)]
            unsafe fn take(s: *mut (), _part: usize, index: u32, _scratch: &[u32], bytes: usize) -> bool {
                // SAFETY: as in `place`.
                unsafe { (*s.cast::<Stream>()).take::<Here>(index, bytes) }
            }
            /// Read room chunk `id` into `slot` and its textures into VRAM: the room's view.
            #[inline(never)]
            #[optimize(size)]
            #[cfg_attr(target_arch = "mips", link_section = $section)]
            pub fn stream(id: u32, slot: &mut [u32]) -> Result<&'static [u8], LoadError> {
                run::<Here>(id, slot, place, take)
            }
        }
    };
}
image_copy!(door, ".overlay.oot_door.text");

/// A streamed room's last step, once its view is in the slot: its mip levels linked from the view's table (the Door image's room
/// change, after [`door::stream`]).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
pub fn finish(view: &[u8]) {
    if let Some(mut prm) = Prm::new(view) {
        // The view's count carries the streamed flag; the mip links walk the table's real entries.
        prm.num_textures &= !TEXTURES_STREAMED;
        crate::vram::finish_room(&prm);
    }
}
