//! The `nomusic` build: the same interface as `music.rs` with nothing behind it.
//!
//! Test-hook gate builds (`dekutest`, `webtest`, ...) add enough resident code that the sequencer no
//! longer fits the padding in front of the overlay arena (see `.bss.oot_pad`); they exercise the
//! dungeon, not the sound, so they leave the sequencer out. The receipts keep their names so a
//! journey that reads them still resolves (they stay 0). Never a shipping configuration.


use crate::scene_runtime::SceneId;

/// Songs started since boot (always 0 here).
#[no_mangle]
pub static mut OOT_MUSIC_STARTS: u32 = 0;
/// Opcodes the running songs used that the engine does not implement (always 0 here).
#[no_mangle]
pub static mut OOT_MUSIC_UNSUPPORTED: u32 = 0;
/// The chunk of the song most recently started (always 0 here).
#[no_mangle]
pub static mut OOT_MUSIC_SONG: u32 = 0;
/// The running music's sequence id (always 0 here).
#[no_mangle]
pub static mut OOT_MUSIC_SEQ: u32 = 0;
/// The last four sequence ids started (always 0 here).
#[no_mangle]
pub static mut OOT_MUSIC_HISTORY: u32 = 0;
/// Sample banks loaded since boot (always 0 here).
#[no_mangle]
pub static mut OOT_MUSIC_BANKS: u32 = 0;
/// A bank or song that could not be loaded (always 0 here).
#[no_mangle]
pub static mut OOT_MUSIC_LOAD_ERROR: u32 = 0;

/// No music to prepare.
pub fn init() {}

/// The cues of [`music`](super)'s real module.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Title,
    FileSelect,
    LinkHouse,
    NaviOpening,
    DekuTreeCs,
    OpeningGanon,
    SpiritualStone,
    OcaFairyGet,
}

/// The fanfares of the real module.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fanfare {
    ChestOpen,
    ItemGet,
    SmallItem,
    Owl,
}

pub fn play(_cue: Cue) {}

pub fn play_fanfare(_fanfare: Fanfare) {}

pub fn preload(_cue: Cue) {}

/// A scene change has begun (nothing to fade here).
pub fn scene_exit() {}

pub fn stop_now() {}

pub fn stop_owl() {}

pub fn hold_scene() {}

pub fn release_scene() {}

pub fn set_dialogue(_speaking: bool) {}

pub const CUT_OFF: u8 = 0;
pub const CUT_ENDING: u8 = 1;
pub const CUT_FLIGHT: u8 = 2;
pub const CUT_PART9: u8 = 3;
pub const CUT_PART9B: u8 = 4;
pub const CUT_FAREWELL: u8 = 6;
pub const CUT_CREATION: u8 = 7;
pub const CUT_GODS: u8 = 8;
pub const CUT_TRIFORCE: u8 = 9;
pub const CUT_AURORA: u8 = 10;
pub const CUT_VALLEY: u8 = 11;

/// No sound sets to change.
pub fn set_cut(_set: u8) {}

/// No sound sets to change.
pub fn cut_now(_set: u8) {}

/// No sound sets to change.
pub fn lair_clear() {}

/// No room sounds to read.
pub fn tree_room(_room: u8) {}
pub fn river_room(_stream: bool) {}

/// Boss_Goma's sequence commands: no music to start or stop.
pub fn boss(_command: u8) {}

pub fn service() {}

/// No music to start.
pub fn enter_scene(_scene: SceneId) {}

/// No music to stop.
pub fn stop(_fade_updates: u16) {}

/// No script music.
pub fn play_sequence(_seq: u16) {}

/// No song to steer.
pub fn set_io(_port: usize, _value: u8) {}

/// No song to advance.
pub fn pump_fg() {}

/// No song to advance; the read hook still ticks the sound effects.
pub fn pump_in_read() {
    crate::sfx::tick();
}

pub fn tick_sfx() {
    crate::sfx::tick();
}

pub fn play_mouth() {}
pub fn field_day(_pak: Option<&'static [u8]>) {}
pub fn game_over() {}
pub fn pause_mute(_on: bool) {}
pub fn duck_ocarina(_on: bool) {}
pub fn ocarina_room(_bytes: u32) -> Option<u32> { None }
pub fn ocarina_over_movement(_bytes: u32) -> Option<u32> { None }
pub fn ocarina_restore_movement(_at: u32, _from: u32, _count: u32) -> Result<(), crate::loader::LoadError> { Ok(()) }
pub fn ocarina_voice_read(_at: u32, _from: u32, _count: u32) -> Result<(), crate::loader::LoadError> { Ok(()) }
