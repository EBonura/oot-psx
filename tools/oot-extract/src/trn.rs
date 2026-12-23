//! TRN v1 writer. Emits the transition-actor trigger table from an OoT scene.
//!
//! The scene header (segment 2) contains a `TRANSITION_ACTOR_LIST` command
//! (`0x0E`): byte 1 is the entry count, and the u32 at +4 is a segment-2
//! pointer to an array of N64 `TransitionActorEntry` records (16 bytes each).
//! Each entry links a *front* and *back* room at a world-space position; the
//! runtime ([`game/src/transitions.rs`]) turns these into axis-aligned trigger
//! volumes for automatic adjacent-room loading.
//!
//! Byte-for-byte output layout (little-endian) matches
//! `reference/psn00b-src/trn.h`:
//!
//! ```text
//!   Header (8 B)
//!     0x00  u8[4]  magic   "TRN\x01"
//!     0x04  u16    num_transitions
//!     0x06  u16    reserved (0)
//!   Entry (16 B) * num_transitions
//!     0x00  s8     front_room
//!     0x01  s8     back_room
//!     0x02  s16    id        (N64 actor id)
//!     0x04  s16    pos_x
//!     0x06  s16    pos_y
//!     0x08  s16    pos_z
//!     0x0A  s16    rot_y
//!     0x0C  s16    params
//!     0x0E  u8     front_cam (sides[0].bgCamIndex + 1)
//!     0x0F  u8     back_cam  (sides[1].bgCamIndex + 1)
//! ```
//!
//! The N64 `TransitionActorEntry` packs a `bgCamIndex` (s8) after each room
//! index: the room bytes are at +0 and +2, their cam indices at +1 and +3
//! (the door camera `Camera_ChangeDoorCam` reads the side Link heads for;
//! -1 asks for the default CAM_SET_DOORC; kept + 1, so 0, what blobs cooked
//! before them read, is that default too), id at +4, pos x/y/z at +6/+8/+10,
//! rot_y at +12, params at +14.

use crate::n64::{be_s16, be_u32};
use crate::rom::Segments;

/// Scene-header command byte for the transition-actor list.
const CMD_TRANSITION_ACTORS: u8 = 0x0E;
/// Scene-header terminator command byte.
const CMD_END: u8 = 0x14;
/// Size of one N64 `TransitionActorEntry` (and of one TRN v1 `Entry`).
const ENTRY_SIZE: usize = 16;
/// Size of the TRN v1 header.
const HEADER_SIZE: usize = 8;

/// Parse the scene's transition actors (segment 2) into a TRN v1 blob.
///
/// Returns `Some(blob)` whenever a well-formed scene header is present, even if
/// it has zero transition actors (the runtime expects a valid header so it can
/// no-op cleanly). Returns `None` only when segment 2 is unbound / unreadable.
pub fn extract_trn(segs: &Segments) -> Option<Vec<u8>> {
    // The scene file is bound to segment 2 at offset 0.
    let (scene, _) = segs.resolve(0x0200_0000)?;

    let entries = parse_transition_actors(segs, scene);
    Some(write_trn(&entries))
}

/// One transition record, in already-PS1-native (little-endian-bound) fields.
struct TransitionActor {
    front_room: i8,
    back_room: i8,
    id: i16,
    x: i16,
    y: i16,
    z: i16,
    rot_y: i16,
    params: i16,
    front_cam: i8,
    back_cam: i8,
}

/// Walk the scene header for `CMD_TRANSITION_ACTORS` and read its array.
fn parse_transition_actors(segs: &Segments, scene: &[u8]) -> Vec<TransitionActor> {
    let mut off = 0usize;
    while off + 8 <= scene.len() {
        let cmd = scene[off];
        if cmd == CMD_END {
            break;
        }
        if cmd == CMD_TRANSITION_ACTORS {
            let count = scene[off + 1] as usize;
            let ptr = be_u32(scene, off + 4);
            // Resolve the segment-2 pointer through the segment table; the
            // array must lie wholly inside the resolved buffer.
            let (table, base) = match segs.resolve(ptr) {
                Some(x) => x,
                None => return Vec::new(),
            };
            if base + count * ENTRY_SIZE > table.len() {
                return Vec::new();
            }
            let mut actors = Vec::with_capacity(count);
            for i in 0..count {
                let eo = base + i * ENTRY_SIZE;
                actors.push(TransitionActor {
                    front_room: table[eo] as i8,
                    back_room: table[eo + 2] as i8,
                    id: be_s16(table, eo + 4),
                    x: be_s16(table, eo + 6),
                    y: be_s16(table, eo + 8),
                    z: be_s16(table, eo + 10),
                    rot_y: be_s16(table, eo + 12),
                    params: be_s16(table, eo + 14),
                    front_cam: table[eo + 1] as i8,
                    back_cam: table[eo + 3] as i8,
                });
            }
            return actors;
        }
        off += 8;
    }
    Vec::new()
}

/// Serialize the parsed actors as a TRN v1 blob (see module docs for layout).
fn write_trn(actors: &[TransitionActor]) -> Vec<u8> {
    let count = actors.len();
    let mut out = Vec::with_capacity(HEADER_SIZE + count * ENTRY_SIZE);

    // Header.
    out.extend_from_slice(b"TRN\x01");
    push_u16(&mut out, count as u16);
    push_u16(&mut out, 0); // reserved

    // Entries.
    for a in actors {
        out.push(a.front_room as u8);
        out.push(a.back_room as u8);
        push_s16(&mut out, a.id);
        push_s16(&mut out, a.x);
        push_s16(&mut out, a.y);
        push_s16(&mut out, a.z);
        push_s16(&mut out, a.rot_y);
        push_s16(&mut out, a.params);
        out.push((a.front_cam as u8).wrapping_add(1));
        out.push((a.back_cam as u8).wrapping_add(1));
    }

    out
}

#[inline]
fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_s16(v: &mut Vec<u8>, x: i16) {
    v.extend_from_slice(&x.to_le_bytes());
}
