//! Zero-copy reader for the **TRN v1** room-transition format.
//!
//! TRN v1 is the PS1-native transition-actor table emitted by the `tools/`
//! extractor (see `docs/formats.md`; authoritative C layout in
//! `reference/psn00b-src/trn.h`). Each entry is a doorway that links a *front*
//! and a *back* room at a world-space position. The runtime uses it to detect
//! when the player walks through a doorway so the adjacent room can be loaded.
//!
//! ```text
//!   Header (8 B)   magic "TRN\x01", num_transitions (u16), reserved (u16)
//!   Entry  (16 B)  front_room/back_room (s8), id (s16), pos x/y/z (s16),
//!                  rot_y (s16), params (s16), front_cam/back_cam (u8, the sides' bgCamIndex + 1)
//! ```
//!
//! All fields are little-endian. The blob is read in place, so the passed-in
//! slice must be 4-byte aligned (same `include_bytes_aligned!` discipline used
//! for the PRM blob in `main.rs`) for the entry-array reinterpret to be sound:
//! the header is 8 bytes, so the array base at offset 8 is 4-aligned, and
//! `Entry` is repr(C), 16 bytes, alignment 2.
//!
//! No heap, no float. [`Trn::next_room`] is the faithful runtime test: it ports
//! OoT's `En_Holl` invisible room-boundary actor (the tunnel connectors), an
//! oriented integer box whose near side selects the room to load. [`Trn::test`]
//! is a simpler AABB kept for reporting.

#![allow(dead_code)]

use psx_gte::math::Mat3I16;

/// Half-size (world units, N64/PS1 shared scale) of the axis-aligned trigger
/// box centred on each doorway position. TRN entries carry a single point, not
/// an explicit volume, so we inflate a fixed cube around the doorway. Tune to
/// the door collision footprint; ~100 units brackets a standard OoT doorway.
pub const TRIGGER_HALF_EXTENT: i32 = 100;

/// `ACTOR_EN_HOLL`, the invisible room boundary.
const ACTOR_EN_HOLL: i16 = 0x0023;
// ── En_Holl horizontal-invisible boundary box (OoT `z_en_holl.c`) ───────────
// The room-connector actor (id 0x23, `En_Holl`) is an *invisible* boundary that
// loads the room on the side the player stands on -- no door to open. These are
// the literal cuboid extents from `EnHoll_HorizontalInvisible`, in the actor's
// local frame: `ENHOLL_H_Y_MIN/MAX`, `ENHOLL_H_HALFWIDTH[_NARROW]`, and the
// `ENHOLL_H_INVISIBLE_LOAD_DEPTH_MIN/MAX` band straddling the boundary plane
// (note the dead zone within +-MIN where nothing fires, exactly as the decomp).
const HOLL_Y_MIN: i32 = -50;
const HOLL_Y_MAX: i32 = 200;
const HOLL_HALFWIDTH: i32 = 200;
const HOLL_HALFWIDTH_NARROW: i32 = 100;
const HOLL_LOAD_DEPTH_MIN: i32 = 50;
const HOLL_LOAD_DEPTH_MAX: i32 = 100;
/// `EnHollType` values handled here (`ENHOLL_GET_TYPE` = params bits 6..8). The
/// two horizontal-invisible variants are the only ones this box test models;
/// both Kokiri Forest boundaries are `ENHOLL_H_INVISIBLE`.
const ENHOLL_H_INVISIBLE: i16 = 4;
const ENHOLL_H_INVISIBLE_NARROW: i16 = 6;
/// `ENHOLL_V_INVISIBLE`: a cylinder of `ENHOLL_V_RADIUS` around the actor; the room of the side Link is on (above: front,
/// below: back) is requested while his height above or below the actor is in `(ENHOLL_V_INVISIBLE_LOAD_YDIST_MIN,
/// ENHOLL_V_INVISIBLE_LOAD_YDIST_MAX)` (`EnHoll_VerticalInvisible`). The Deku Tree's web hole (room 0 above, room 3 below).
const ENHOLL_V_INVISIBLE: i16 = 2;
const HOLL_V_RADIUS: i32 = 120;
const HOLL_V_YDIST_MIN: i32 = 50;
const HOLL_V_YDIST_MAX: i32 = 200;

/// One transition-actor record, laid out byte-for-byte as written by
/// `tools/oot-extract/src/trn.rs` (and `trn.h`). `repr(C)` + `packed`-free 16-B
/// stride means a direct slice reinterpret is valid on a 4-aligned base.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entry {
    /// Room index on the "front" side of the doorway (-1 == BG / no room).
    pub front_room: i8,
    /// Room index on the "back" side of the doorway (-1 == BG / no room).
    pub back_room: i8,
    /// N64 actor id of the door/transition actor (informational).
    pub id: i16,
    pub pos_x: i16,
    pub pos_y: i16,
    pub pos_z: i16,
    /// Facing of the doorway (s16 binary angle, 0 = +Z).
    pub rot_y: i16,
    /// Actor init params (spawn/exit selector carried from the scene).
    pub params: i16,
    /// `sides[0].bgCamIndex + 1` and `sides[1].bgCamIndex + 1`: the door camera of the side Link heads for (`Camera_ChangeDoorCam`;
    /// 0 is -1, the default CAM_SET_DOORC, which is also what blobs cooked before them read).
    pub front_cam: u8,
    pub back_cam: u8,
}

impl Entry {
    /// Integer AABB containment for a world-space point, using the fixed
    /// [`TRIGGER_HALF_EXTENT`] box centred on this doorway.
    #[inline]
    pub fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        let dx = x - self.pos_x as i32;
        let dy = y - self.pos_y as i32;
        let dz = z - self.pos_z as i32;
        dx.abs() <= TRIGGER_HALF_EXTENT
            && dy.abs() <= TRIGGER_HALF_EXTENT
            && dz.abs() <= TRIGGER_HALF_EXTENT
    }

    /// The `EnHollType` carried in this transition actor's params
    /// (`ENHOLL_GET_TYPE` = `PARAMS_GET_U(params, 6, 3)`).
    #[inline]
    fn holl_type(&self) -> i16 {
        (self.params >> 6) & 0x7
    }
}

/// A fired transition: which doorway, both rooms it joins, and the destination
/// the caller should load. `dest_room` is the side the player is heading *into*
/// (defaults to `front_room`; use [`Transition::dest_room_from`] to pick by the
/// player's current room). A negative room index means "no room" (background).
#[derive(Clone, Copy)]
pub struct Transition {
    /// Index of the matched entry within the TRN table.
    pub index: u16,
    pub front_room: i8,
    pub back_room: i8,
    /// Room to load on this hit (see struct docs).
    pub dest_room: i8,
    /// Spawn / exit selector to apply in the destination (the entry `params`).
    pub spawn: i16,
    /// Doorway facing (s16 binary angle), for orienting the load / camera.
    pub rot_y: i16,
}

impl Transition {
    /// Choose the destination room given the player's current room: if they are
    /// currently in `front_room`, they exit into `back_room`, and vice-versa.
    /// Falls back to `dest_room` when `current` matches neither side.
    #[inline]
    pub fn dest_room_from(&self, current: i8) -> i8 {
        if current == self.front_room {
            self.back_room
        } else if current == self.back_room {
            self.front_room
        } else {
            self.dest_room
        }
    }
}

const MAGIC: &[u8; 4] = b"TRN\x01";
const HEADER_SIZE: usize = 8;
const ENTRY_SIZE: usize = 16;

/// A parsed, borrowed view over a TRN v1 blob. Holds no copies; the entry
/// accessor reinterprets a sub-slice of the original bytes.
pub struct Trn<'a> {
    bytes: &'a [u8],
    pub num_transitions: u16,
}

impl<'a> Trn<'a> {
    /// Parse the header. Returns `None` if the magic is wrong, the blob is too
    /// short, misaligned for a zero-copy read, or shorter than its declared
    /// entry count requires.
    pub fn new(bytes: &'a [u8]) -> Option<Trn<'a>> {
        if bytes.len() < HEADER_SIZE {
            return None;
        }
        if bytes.as_ptr() as usize % 4 != 0 {
            // The entry array reinterpret below requires a 4-aligned base.
            return None;
        }
        if &bytes[0..4] != MAGIC {
            return None;
        }
        let num_transitions = u16_at(bytes, 4);
        let need = HEADER_SIZE + num_transitions as usize * ENTRY_SIZE;
        if bytes.len() < need {
            return None;
        }
        Some(Trn {
            bytes,
            num_transitions,
        })
    }

    /// The `Entry` array.
    #[inline]
    pub fn entries(&self) -> &'a [Entry] {
        // SAFETY: offset 8 is 4-aligned; base is 4-aligned (checked in `new`);
        // `Entry` is repr(C), 16 bytes, align 2. `new` verified the blob holds
        // `num_transitions` whole entries.
        unsafe {
            core::slice::from_raw_parts(
                self.bytes.as_ptr().add(HEADER_SIZE) as *const Entry,
                self.num_transitions as usize,
            )
        }
    }

    /// Point-in-volume query: return the first doorway whose trigger box
    /// contains `(x, y, z)`, or `None`. `dest_room` is seeded to `front_room`;
    /// the caller can refine it with [`Transition::dest_room_from`] once it
    /// knows the player's current room.
    #[inline]
    pub fn test(&self, x: i32, y: i32, z: i32) -> Option<Transition> {
        for (i, e) in self.entries().iter().enumerate() {
            if e.contains(x, y, z) {
                return Some(Transition {
                    index: i as u16,
                    front_room: e.front_room,
                    back_room: e.back_room,
                    dest_room: e.front_room,
                    spawn: e.params,
                    rot_y: e.rot_y,
                });
            }
        }
        None
    }

    /// Faithful port of OoT's `EnHoll_HorizontalInvisible` (`z_en_holl.c`), the
    /// invisible tunnel boundary actor (id 0x23) that joins two rooms. Returns
    /// the room number to switch to if the player at `(px, py, pz)` has crossed
    /// a boundary into a room different from `current`, else `None`.
    ///
    /// For each boundary the player position is taken into the actor's local
    /// frame (`R^T . delta`, `R = rotate_y(rotY)`), and the box is tested:
    /// local Y in `(-50, 200)`, `|local X| < halfwidth`, `|local Z| in (50,
    /// 100)`. The side the player stands on (`local_z < 0` => front, else back)
    /// selects `sides[side].room`, exactly as the decomp does -- so the room you
    /// load is the one you are physically entering, and the swap lands once you
    /// are ~50 units past the centreline (inside the tunnel, where the far room
    /// is not yet visible). The horizontal-invisible En_Holl types and the vertical invisible one are
    /// modelled; the other variants (visible, bg-cover, switch-flag) are skipped.
    #[optimize(size)]
    pub fn next_room(&self, px: i32, py: i32, pz: i32, current: i8) -> Option<i8> {
        for e in self.entries() {
            // Doors are transition actors too, and their params hold a door type in the same bits.
            if e.id != ACTOR_EN_HOLL {
                continue;
            }
            let halfwidth = match e.holl_type() {
                ENHOLL_H_INVISIBLE => HOLL_HALFWIDTH,
                ENHOLL_H_INVISIBLE_NARROW => HOLL_HALFWIDTH_NARROW,
                ENHOLL_V_INVISIBLE => {
                    let dx = px - e.pos_x as i32;
                    let dy = py - e.pos_y as i32;
                    let dz = pz - e.pos_z as i32;
                    let ady = dy.abs();
                    if dx * dx + dz * dz < HOLL_V_RADIUS * HOLL_V_RADIUS && ady > HOLL_V_YDIST_MIN && ady < HOLL_V_YDIST_MAX {
                        let room = if dy > 0 { e.front_room } else { e.back_room };
                        if room >= 0 && room != current {
                            return Some(room);
                        }
                    }
                    continue;
                }
                _ => continue, // visible, bg-cover and switch-flag boundaries are not modelled
            };

            // World delta -> actor-local frame. `R = rotate_y(rotY)` takes a
            // local vector to world, so world->local is `R^T`. rotY is the OoT
            // s16 angle (65536/rev); rotate_y wants 256/rev, hence `>> 8`. A
            // Y-rotation preserves Y, so local Y is just `dy`.
            let dx = px - e.pos_x as i32;
            let dy = py - e.pos_y as i32;
            let dz = pz - e.pos_z as i32;
            let r = Mat3I16::rotate_y((e.rot_y as u16) >> 8);
            let lx = (r.m[0][0] as i32 * dx + r.m[2][0] as i32 * dz) >> 12;
            let lz = (r.m[0][2] as i32 * dx + r.m[2][2] as i32 * dz) >> 12;

            if dy <= HOLL_Y_MIN || dy >= HOLL_Y_MAX {
                continue;
            }
            if lx.abs() >= halfwidth {
                continue;
            }
            let adz = lz.abs();
            if adz <= HOLL_LOAD_DEPTH_MIN || adz >= HOLL_LOAD_DEPTH_MAX {
                continue;
            }

            // side = (local z < 0) ? front(0) : back(1); load that side's room.
            let room = if lz < 0 { e.front_room } else { e.back_room };
            if room >= 0 && room != current {
                return Some(room);
            }
        }
        None
    }
}

use psx_asset::le::read_u16 as u16_at;

#[cfg(test)]
mod tests {
    use super::*;

    /// Every transition of the section. Four of the Tree's shutters hold the vertical boundary's 2 in the type bits; they load a room when
    /// Link opens them, never by position.
    #[test]
    fn only_a_room_boundary_loads_a_room_by_position() {
        let list = std::env::var("OOT_COL_SCENES").unwrap();
        let (mut boundaries, mut doors) = (0, std::vec::Vec::new());
        for col in list.split(',') {
            // A scene of one room (the Shop) has no table.
            let Ok(bytes) = std::fs::read(col.replace("_scene.col", "_scene.trn")) else { continue };
            let words: std::vec::Vec<u32> = bytes.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
            // SAFETY: the words hold every byte of the file (its length is a multiple of 4), 4-aligned.
            let trn = Trn::new(unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), bytes.len()) }).unwrap();
            for e in trn.entries() {
                // Where the boundary of each type answers: level with it 75 units to either side, or 100 above and below it.
                let r = Mat3I16::rotate_y((e.rot_y as u16) >> 8);
                let (x, y, z) = (i32::from(e.pos_x), i32::from(e.pos_y), i32::from(e.pos_z));
                let (dx, dz) = ((i32::from(r.m[0][2]) * 75) >> 12, (i32::from(r.m[2][2]) * 75) >> 12);
                let fired = [(x + dx, y, z + dz), (x - dx, y, z - dz), (x, y + 100, z), (x, y - 100, z)]
                    .iter().filter(|p| trn.next_room(p.0, p.1, p.2, -1).is_some()).count();
                let modelled = matches!(e.holl_type(), ENHOLL_H_INVISIBLE | ENHOLL_H_INVISIBLE_NARROW | ENHOLL_V_INVISIBLE);
                if e.id == ACTOR_EN_HOLL {
                    boundaries += 1;
                    assert_eq!(fired > 0, modelled, "{col} {x} {y} {z}");
                } else {
                    assert_eq!(fired, 0, "{col} {x} {y} {z}");
                    if modelled { doors.push((e.front_room, e.back_room, e.holl_type())); }
                }
            }
        }
        doors.sort();
        assert_eq!(boundaries, 14);
        assert_eq!(doors, [(0, 10, ENHOLL_V_INVISIBLE), (5, 4, ENHOLL_V_INVISIBLE), (5, 6, ENHOLL_V_INVISIBLE), (7, 6, ENHOLL_V_INVISIBLE)]);
    }
}
