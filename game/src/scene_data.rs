//! The blobs of the scene being played: its spawn list, light settings, fixed camera, place-name card and room behaviours.
//!
//! Every manifest scene has one scene chunk (`scenes.toml` `scn`, cooked by `oot-extract --scene-scn`: five u16 byte counts and a 0, then
//! the five blobs, each padded to four bytes, one sector at most). The chunk of the scene that was asked for last sits in the loader's directory sector
//! window (`loader::directory_window`: 2 KB that are idle once the resident directory table is built), so the resident cost is a few bytes
//! for one scene or for all of them. A scene's chunk is read the first time any of its blobs is asked for, which is at scene entry
//! (`scene_spawn`, `apply_scene_env`), and again only when another scene's blobs are asked for.
//!
//! The slices point into the window: they stay valid until the blobs of another scene are asked for, so a caller uses them at once and does
//! not keep them (nothing may ask for another scene's blobs between a scene's entry and its exit).

use crate::{loader, scene_runtime::SceneId};

const HEADER: usize = 12;
/// `loader::directory_window` holder id of this module.
const HOLDER: u8 = 1;

/// The manifest index plus one of the scene whose chunk is held; 0: none.
static mut HELD: u8 = 0;
/// The held chunk (a view of the loader's window).
static mut CHUNK: &[u8] = &[];
/// Byte counts of the held chunk's spawns, light settings, fixed camera, place-name card and room behaviours.
static mut LENS: [u16; 5] = [0; 5];

/// The four blobs of one scene (empty ones when the chunk could not be read: the load error is set by the loader).
#[derive(Clone, Copy)]
pub struct Blobs {
    pub spawns: &'static [u8],
    pub env: &'static [u8],
    pub bgcam: &'static [u8],
    /// The place-name card (`place_name::load`; empty: the scene has none).
    pub card: &'static [u8],
    /// Four bytes a room, in room order: the room header's `SCENE_CMD_ROOM_BEHAVIOR` (`curRoom.type`, `curRoom.environmentType`,
    /// `lensMode | disableWarpSongs << 1`) and its `SCENE_CMD_ECHO_SETTINGS` value, which no sound reads yet ([`room_behaviour`]
    /// reads the first two).
    pub rooms: &'static [u8],
}

/// `ROOM_TYPE_INDOORS` (`curRoom.type`): slower run, no hops or jump slash (Link's House, the Kokiri houses, the shop).
pub const ROOM_TYPE_INDOORS: u8 = 2;

/// `Scene_CommandRoomBehavior` for a room of a scene: (`curRoom.type`, `curRoom.environmentType`); (0, 0) for a room the chunk has no
/// row for (`ROOM_TYPE_NORMAL`, `ROOM_ENV_DEFAULT`, as a room with no command keeps).
pub fn room_behaviour(scene: SceneId, room: u8) -> (u8, u8) {
    let at = usize::from(room) * 4;
    get(scene).rooms.get(at..at + 2).map_or((0, 0), |b| (b[0], b[1]))
}

/// Scene chunks read since boot, and the vblanks those reads took (a receipt for the journeys and the cost of a scene entry).
#[no_mangle]
pub static mut OOT_SCN_READS: u32 = 0;
#[no_mangle]
pub static mut OOT_SCN_VBLANKS: u32 = 0;

const NONE: Blobs = Blobs { spawns: &[], env: &[], bgcam: &[], card: &[], rooms: &[] };

/// The scene's blobs, reading its chunk when the window holds another scene's.
#[inline(never)]
#[optimize(size)]
pub fn get(scene: SceneId) -> Blobs {
    // SAFETY: single-threaded; the window is written only by `read` (and by the loader when `init_result` runs again, which `window_holder` reports).
    unsafe {
        if (HELD != scene.index() + 1 || loader::window_holder() != HOLDER) && !read(scene) {
            return NONE;
        }
        let [spawns, env, bgcam, card, rooms] = LENS.map(usize::from);
        let (env_at, cam_at) = (HEADER + spawns.next_multiple_of(4), HEADER + spawns.next_multiple_of(4) + env.next_multiple_of(4));
        let card_at = cam_at + bgcam.next_multiple_of(4);
        let rooms_at = card_at + card.next_multiple_of(4);
        Blobs { spawns: &CHUNK[HEADER..HEADER + spawns], env: &CHUNK[env_at..env_at + env], bgcam: &CHUNK[cam_at..cam_at + bgcam], card: &CHUNK[card_at..card_at + card],
            rooms: &CHUNK[rooms_at..rooms_at + rooms] }
    }
}

/// Read the scene's chunk into the directory window and check that its counts fit it.
unsafe fn read(scene: SceneId) -> bool {
    HELD = 0;
    let Some(window) = loader::directory_window(HOLDER) else {
        loader::OOT_LOAD_ERROR = loader::LoadError::Directory.code();
        return false;
    };
    let started = crate::vbl::count();
    let read = loader::load_into(scene.scn_chunk(), window);
    OOT_SCN_READS += 1;
    OOT_SCN_VBLANKS += crate::vbl::count().wrapping_sub(started);
    let Ok(chunk) = read else { return false };
    let count = |at: usize| chunk.get(at..at + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let [spawns, env, bgcam, card, rooms] = [count(0), count(2), count(4), count(6), count(8)];
    if chunk.len() < HEADER
        || HEADER + spawns.next_multiple_of(4) + env.next_multiple_of(4) + bgcam.next_multiple_of(4) + card.next_multiple_of(4) + rooms > chunk.len()
    {
        loader::OOT_LOAD_ERROR = loader::LoadError::Format.code();
        return false;
    }
    CHUNK = chunk;
    LENS = [spawns as u16, env as u16, bgcam as u16, card as u16, rooms as u16];
    HELD = scene.index() + 1;
    true
}
