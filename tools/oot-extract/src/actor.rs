//! OACT: extract a room's ACTOR LIST from its header.
//!
//! A room file (segment 3) begins with 8-byte scene commands. The actor-list
//! command (`SCENE_CMD_ID_ACTOR_LIST` = 0x01) is `{ u8 code; u8 length; ActorEntry*
//! data }`: `length` actors at the segment-3 pointer in bytes[4..8]. Each
//! `ActorEntry` is 16 bytes (`include/scene.h`): `s16 id; Vec3s pos; Vec3s rot;
//! s16 params`, all big-endian. We re-emit them little-endian as an OACT blob the
//! runtime parses zero-copy (like `trn.rs`).

use crate::n64::{be_u16, be_u32};
use crate::rom::Rom;

const CMD_END: u8 = 0x14;
const CMD_ACTOR_LIST: u8 = 0x01;
const CMD_OBJECT_LIST: u8 = 0x0B;
const ENTRY_SIZE: usize = 16;

pub struct Actor {
    pub id: u16,
    pub pos: [i16; 3],
    pub rot: [i16; 3],
    pub params: u16,
}

/// Walk the room header for the actor-list command and read its `ActorEntry[]`.
fn read_actors(room: &[u8]) -> Option<Vec<Actor>> {
    read_actors_in(room, 0)
}

/// The actor list of the header at byte `start` of the room file.
fn read_actors_in(room: &[u8], start: usize) -> Option<Vec<Actor>> {
    let mut off = start;
    let mut ptr: Option<(u32, usize)> = None;
    while off + 8 <= room.len() {
        let code = room[off];
        if code == CMD_END {
            break;
        }
        if code == CMD_ACTOR_LIST {
            let count = room[off + 1] as usize;
            let p = be_u32(room, off + 4);
            ptr = Some((p, count));
            break;
        }
        off += 8;
    }
    let (p, count) = ptr?;
    let base = (p & 0x00FF_FFFF) as usize; // segment-3 relative
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = base + i * ENTRY_SIZE;
        if o + ENTRY_SIZE > room.len() {
            break;
        }
        let s16 = |k: usize| be_u16(room, o + k) as i16;
        out.push(Actor {
            id: be_u16(room, o) & 0x0FFF, // low 12 bits = actor id (top bits = flags)
            pos: [s16(2), s16(4), s16(6)],
            rot: [s16(8), s16(10), s16(12)],
            params: be_u16(room, o + 14),
        });
    }
    Some(out)
}

/// Print every actor in a room (id hex + position + params), for choosing which
/// to render. Also prints the object-list ids.
pub fn dump_actors(rom: &Rom, room_name: &str) {
    let Ok(room) = rom.file_by_name(room_name) else {
        eprintln!("actor: no room `{room_name}`");
        return;
    };
    match read_actors(&room) {
        Some(actors) => {
            eprintln!("actor: {} actors in {room_name}", actors.len());
            for (i, a) in actors.iter().enumerate() {
                eprintln!(
                    "  [{i:2}] id=0x{:04X} pos=({:6},{:6},{:6}) rotY={:6} params=0x{:04X}",
                    a.id, a.pos[0], a.pos[1], a.pos[2], a.rot[1], a.params
                );
            }
        }
        None => eprintln!("actor: no actor list in {room_name}"),
    }
    // Object list (the objects the room loads -> which models its actors need).
    let mut off = 0usize;
    while off + 8 <= room.len() {
        let code = room[off];
        if code == CMD_END {
            break;
        }
        if code == CMD_OBJECT_LIST {
            let count = room[off + 1] as usize;
            let base = (be_u32(&room, off + 4) & 0x00FF_FFFF) as usize;
            let ids: Vec<String> = (0..count)
                .filter_map(|i| room.get(base + i * 2..base + i * 2 + 2))
                .map(|b| format!("0x{:04X}", u16::from_be_bytes([b[0], b[1]])))
                .collect();
            eprintln!("actor: {} objects: {}", count, ids.join(" "));
            break;
        }
        off += 8;
    }
}

/// The actor list of scene layer `layer` (`SCENE_CMD_ALTERNATE_HEADER_LIST`, 0x18: one segment-3 pointer per
/// layer, 0 where a layer reuses the default). Layers 4 and up are the cutscene layers: the new game's Kokiri
/// Forest flight stands its fairies and villagers there.
pub fn room_actors_layer(rom: &Rom, room_name: &str, layer: usize) -> Option<Vec<Actor>> {
    let room = rom.file_by_name(room_name).ok()?;
    let mut off = 0usize;
    while off + 8 <= room.len() && room[off] != CMD_END {
        if room[off] == 0x18 {
            let table = (be_u32(&room, off + 4) & 0x00FF_FFFF) as usize;
            let ptr = be_u32(&room, table + layer * 4);
            if ptr == 0 {
                return None;
            }
            return read_actors_in(&room, (ptr & 0x00FF_FFFF) as usize);
        }
        off += 8;
    }
    None
}

/// Every actor of a scene's rooms (`<scene>_room_N` for N = 0.. while the file exists) over the default header and every alternate
/// header the room's `SCENE_CMD_ALTERNATE_HEADER_LIST` names, with the room number. The alternate table has no length: it is read while
/// an entry is 0 or a segment 3 address inside the file, so it can only over-read (a false alarm for a caller that refuses an actor,
/// never a missed header). None when the scene has no room 0.
pub fn scene_actors_all(rom: &Rom, scene: &str) -> Option<Vec<(usize, Actor)>> {
    let mut out = Vec::new();
    let mut n = 0usize;
    while let Ok(room) = rom.file_by_name(&format!("{scene}_room_{n}")) {
        let mut starts = vec![0usize];
        let mut off = 0usize;
        while off + 8 <= room.len() && room[off] != CMD_END {
            if room[off] == 0x18 {
                let table = (be_u32(&room, off + 4) & 0x00FF_FFFF) as usize;
                let mut t = table;
                while t + 4 <= room.len() {
                    let ptr = be_u32(&room, t);
                    t += 4;
                    if ptr == 0 { continue; }
                    let at = (ptr & 0x00FF_FFFF) as usize;
                    if ptr >> 24 != 3 || at + 8 > room.len() || at % 4 != 0 { break; }
                    starts.push(at);
                }
            }
            off += 8;
        }
        for s in starts {
            if let Some(list) = read_actors_in(&room, s) {
                out.extend(list.into_iter().map(|a| (n, a)));
            }
        }
        n += 1;
    }
    if n == 0 { None } else { Some(out) }
}

/// A room's actor list, in ROM order.
pub fn room_actors(rom: &Rom, room_name: &str) -> Option<Vec<Actor>> {
    let room = rom.file_by_name(room_name).ok()?;
    read_actors(&room)
}

const OBJ_MURE2: u16 = 0x0151;

/// The first `Obj_Mure2` rock ring (type 2, `ObjMure2_SetPosRockCircle`) of a list.
fn rock_ring(actors: &[Actor]) -> Option<[i16; 3]> {
    actors.iter().find(|a| a.id == OBJ_MURE2 && a.params & 3 == 2).map(|a| a.pos)
}

/// Move every actor standing on `layer`'s rock ring spawner (same x and z; the ring itself excepted) by the offset from that
/// ring to the default layer's. The room mesh bakes the default layer's rocks (`instances.rs`), so a cutscene layer's villager
/// who stands in the middle of its own ring (Kokiri Forest layer 7's rock lifter, En_Ko type 0, on the ring at (-340, 0, -414);
/// on the default layer both stand at (-292, 0, -430)) is placed in the middle of the ring the mesh draws.
fn rebase_on_default_ring(actors: &mut [Actor], default: &[Actor]) {
    let (Some(from), Some(to)) = (rock_ring(actors), rock_ring(default)) else { return };
    for a in actors.iter_mut().filter(|a| a.id != OBJ_MURE2 && a.pos[0] == from[0] && a.pos[2] == from[2]) {
        for k in 0..3 {
            a.pos[k] += to[k] - from[k];
        }
    }
}

/// Emit a room's actor list as an OACT blob (little-endian).
///
/// `layer` picks scene layer `layer`'s list (see [`room_actors_layer`]) instead of the default one; with `ring_rebase` its actors
/// on its rock ring's spawner move to the default layer's ring ([`rebase_on_default_ring`]).
pub fn extract_actors(rom: &Rom, room_name: &str, layer: Option<usize>, ring_rebase: bool) -> Option<Vec<u8>> {
    let actors = match layer {
        Some(layer) => {
            let mut list = room_actors_layer(rom, room_name, layer)?;
            if ring_rebase {
                rebase_on_default_ring(&mut list, &room_actors(rom, room_name)?);
            }
            list
        }
        None => read_actors(&rom.file_by_name(room_name).ok()?)?,
    };
    let mut out = Vec::new();
    out.extend_from_slice(b"OACT");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(actors.len() as u16).to_le_bytes());
    for a in &actors {
        out.extend_from_slice(&a.id.to_le_bytes());
        for c in a.pos {
            out.extend_from_slice(&c.to_le_bytes());
        }
        for c in a.rot {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&a.params.to_le_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(id: u16, pos: [i16; 3], params: u16) -> Actor {
        Actor { id, pos, rot: [0; 3], params }
    }

    #[test]
    fn a_villager_on_the_layer_ring_moves_to_the_default_ring() {
        let mut layer = [
            actor(0x0163, [-340, 0, -414], 0xFF00),
            actor(OBJ_MURE2, [-340, 0, -414], 0xFF02),
            actor(0x014F, [-340, 0, -403], 0x0001),
            actor(0x0163, [62, 0, -258], 0xFF01),
        ];
        let default = [actor(OBJ_MURE2, [-292, 0, -430], 0x0202)];
        rebase_on_default_ring(&mut layer, &default);
        assert_eq!(layer[0].pos, [-292, 0, -430]);
        assert_eq!(layer[1].pos, [-340, 0, -414], "the layer's ring itself stays");
        assert_eq!(layer[2].pos, [-340, 0, -403]);
        assert_eq!(layer[3].pos, [62, 0, -258]);
    }

    /// The Hyrule Field layers the game's cast tables copy (`intro::NIGHTMARE_CAST`, `title::TITLE_SCREEN_ACTORS`): the nightmare
    /// (scene layer 4, alternate header 3) stands the drawbridge and five En_Viewer; the title (layer 7, header 6) places En_Mag
    /// and, unseen by its camera, the drawbridge.
    #[test]
    fn the_field_nightmare_and_title_cast_match_the_game_tables_when_the_rom_is_present() {
        use crate::rom::Rom;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom, csv) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        let Ok(rom) = Rom::load(&rom, &csv) else { return };
        let pick = |layer: usize, id: u16| -> Vec<([i16; 3], u16)> {
            room_actors_layer(&rom, "spot00_room_0", layer).unwrap().iter().filter(|a| a.id == id).map(|a| (a.pos, a.params)).collect()
        };
        assert_eq!(pick(3, 0x004A), [([0, -10, 670], 0xFFFF)]);
        assert_eq!(
            pick(3, 0x002A),
            [([2313, -11, 2013], 0x0000), ([2398, -12, 2017], 0x0101), ([2313, -7, 2098], 0x0202), ([2395, -2, 2098], 0x0303), ([2361, -9, 2062], 0x0404)]
        );
        // En_River_Sound, the small waterfall the nightmare holds (game/src/intro.rs NIGHTMARE_WATERFALL).
        assert_eq!(pick(3, 0x003B), [([-2862, -315, -500], 0x0001)]);
        assert_eq!(pick(6, 0x0171), [([-48, 1, 2317], 0x0000)]);
        assert_eq!(pick(6, 0x004A), [([0, -10, 670], 0xFFFF)]);
    }
}
