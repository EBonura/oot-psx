//! Background music: the original game's own sequences, played live by the SDK's `psx-seq`.
//!
//! The cartridge's music is bytecode: a sequence script starts channel scripts, which start layer
//! scripts, which hold the notes. `tools/oot-extract` cooks the sequences a scene can name and the
//! instrument samples they play (through the SDK's clean-room `psx-seq-cook`); this module runs the
//! bytecode at 180 updates a second over a fixed set of SPU voices.
//!
//! ## What the game sees
//!
//! [`enter_scene`] says which scene is now live and the module does the rest (change of song,
//! change of sample bank), [`set_io`] writes a sequence IO port as the original game does to steer a
//! song, and [`pump`] advances the clock. Nothing outside this file knows about the engine, so a
//! different player could stand behind the same calls.
//!
//! ## Areas
//!
//! The SPU has 512 KB and the Kokiri theme alone needs 245 KB of samples, so the samples are cooked
//! per *area* ([`Area`]): the songs of one area share one bank, kept in SPU RAM while the player is in
//! that area. Kokiri Forest and Link's House share one, so walking into the house is a change of
//! song and nothing is read from the disc but a few sectors of bytecode. Entering the shop or the
//! Deku Tree changes the bank: the old song stops, the new bank is streamed from the disc into SPU
//! RAM sector by sector (it never touches the scene arena), and the new song starts.
//!
//! ## Memory
//!
//! State is module-level `static mut`s (the VBlank pump touches them only when the foreground is outside the music: see `LOCK` and `State::busy`), tagged
//! `.bss.oot_pad` so they live in the padding the arena alignment leaves in front of the boot
//! region instead of costing image bytes (see `build_layout.rs`). Main RAM holds only the bank's
//! tables and the running song's bytecode (some songs patch themselves, so it is a RAM copy).

#![allow(dead_code)]

use core::mem::MaybeUninit;
use psx_seq::format::Bank;
use psx_seq::Sequencer;

use crate::loader;
use crate::scene_runtime::{MusicArea, SceneId};
use crate::sfx::SpuHw;
use psx_sfx::hw::Hw;
use psx_sfx::Sample;

/// SPU voices the music may use: 4 to 17. Link and the interface keep 0 to 3, the world's sounds
/// 18 to 23.
const VOICE_MASK: u32 = 0x0003_FFF0;
/// Number of bits in [`VOICE_MASK`].
const VOICES: usize = 14;
/// Largest bank table block held in main RAM: two sectors (the forest bank, with the Deku Tree theme, the Navi
/// opening and the chest fanfares in it, needs 2,104 bytes, so its ADPCM starts at the third sector).
const TABLES_CAP: usize = 2 * SECTOR;
/// Words of the song buffer: three disc sectors, because a read writes whole sectors and the largest song
/// (the title theme, 4,372 bytes) spans three. The buffer also stages the bank sectors on their way to
/// SPU RAM.
const SONG_WORDS: usize = 1536;
/// Bytes in a disc sector.
const SECTOR: usize = 2048;
/// Updates of fade when a song is replaced (about a quarter of a second).
const FADE_UPDATES: u16 = 45;
/// The music's return after a fanfare: Audio_UpdateFanfare's `SEQCMD_SETUP_RESTORE_SEQPLAYER_VOLUME_WITH_SCALE_INDEX(.., 10)`
/// brings the main BGM back from volume 0, and `SEQCMD_OP_SET_SEQPLAYER_VOLUME` doubles the duration (sequence.c: `>> 15`) into
/// 20 calls of Audio_UpdateActiveSequences, one per game frame (Graph_Update's Audio_Update), 20 a second in play: 1 s, 180
/// updates. A fanfare that follows at once (the item's after a big chest's opening, a few frames later) silences it while it is
/// still near nothing, as the original's channel disable does.
const FANFARE_RETURN_UPDATES: u16 = 180;
/// The return's gain step per update: full (4096) in [`FANFARE_RETURN_UPDATES`] (178 of them, rounded up).
const RETURN_STEP: u16 = 4096_u16.div_ceil(FANFARE_RETURN_UPDATES);

/// A set of songs that share one sample bank.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    /// Kokiri Forest and the Kokiri houses in play.
    Forest,
    /// The forest's cutscene phase (the new game's flight over the forest, the Deku Tree's ending): the same music bank, with
    /// the cutscenes' own sounds in the play sounds' place ([`set_cut`]).
    ForestCs,
    /// The Kokiri shop.
    Shop,
    /// Inside the Deku Tree.
    Deku,
    /// Gohma's lair: the boss themes and the lair's own sounds.
    Lair,
    /// The title screen.
    Title,
    /// The file select.
    FileSelect,
    /// The Hyrule Field nightmare's fanfare.
    Ganon,
    /// Hyrule Field: the day loop's samples and the forest's play sounds.
    Field,
    /// Link's death, in any scene.
    GameOver,
}

/// WORLD.PAK chunk of an area's bank (`PSQB`, samples sector-aligned).
const fn bank_chunk(area: Area) -> u32 {
    match area {
        Area::Forest | Area::ForestCs => 192,
        Area::Shop => 193,
        Area::Deku => 194,
        Area::Lair => 245,
        Area::Title => 199,
        Area::FileSelect => 200,
        Area::Ganon => 201,
        Area::Field => 329,
        Area::GameOver => 278,
    }
}

/// What plays: its area, the chunk holding its song (`PSQ1`) and the original's sequence id (`NA_BGM_*`,
/// published as [`OOT_MUSIC_SEQ`] so a journey can say which music a scene has).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Track {
    area: Area,
    song_chunk: u32,
    seq: u8,
}

const TITLE: Track = Track { area: Area::Title, song_chunk: 202, seq: 30 };
const FILE_SELECT: Track = Track { area: Area::FileSelect, song_chunk: 203, seq: 87 };
const NAVI_OPENING: Track = Track { area: Area::Forest, song_chunk: 204, seq: 74 };
const DEKU_TREE_CS: Track = Track { area: Area::Forest, song_chunk: 205, seq: 75 };
const OPENING_GANON: Track = Track { area: Area::Ganon, song_chunk: 206, seq: 35 };
/// `NA_BGM_SPIRITUAL_STONE`: its instruments are all in the forest bank.
const SPIRITUAL_STONE: Track = Track { area: Area::Forest, song_chunk: 249, seq: 50 };
/// `NA_BGM_OCA_FAIRY_GET`: the forest bank holds its instruments but for its one sample of its own, which the farewell's sound set
/// brings ([`CUT_FAREWELL`]).
const OCA_FAIRY_GET: Track = Track { area: Area::Forest, song_chunk: 261, seq: 61 };
/// `NA_BGM_BOSS` (from Gohma's drop, `BossGoma_Encounter`) and `NA_BGM_BOSS_CLEAR` (`BossGoma_Defeated`).
const BOSS: Track = Track { area: Area::Lair, song_chunk: 246, seq: 27 };
const BOSS_CLEAR: Track = Track { area: Area::Lair, song_chunk: 247, seq: 33 };
/// `NA_BGM_GAME_OVER` ([`game_over`]).
const GAME_OVER: Track = Track { area: Area::GameOver, song_chunk: 339, seq: 32 };

/// A jingle that takes the music over for its length (the original's `Audio_PlayFanfare`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fanfare {
    /// `NA_BGM_OPEN_TRE_BOX`: a chest starts to open.
    ChestOpen = 0,
    /// `NA_BGM_ITEM_GET`: the item's textbox opens.
    ItemGet = 1,
    /// `NA_BGM_SMALL_ITEM_GET`: a Gold Skulltula's token (the Deku Tree's bank only).
    SmallItem = 2,
    Owl,
}

/// A fanfare is cooked against the bank of the area it plays in (its instruments are in that bank), so
/// it exists only for the areas that have them. Both fanfares of an area are one sector (a pack, see
/// [`FANFARE_PACK`]) after the bank in the bank's own chunk; `song_chunk` names that chunk.
const fn fanfare_track(fanfare: Fanfare, area: Area) -> Option<Track> {
    let seq = match (fanfare, area) {
        (Fanfare::Owl, Area::Field) => return Some(Track { area, song_chunk: bank_chunk(area), seq: 90 }),
        (Fanfare::Owl, _) => return None,
        (Fanfare::ChestOpen, _) => 43,
        // The lair's item is the heart container: `NA_BGM_HEART_GET` (func_8084DFF4).
        (Fanfare::ItemGet, Area::Lair) => 36,
        (Fanfare::ItemGet, _) => 34,
        (Fanfare::SmallItem, Area::Deku) => 57,
        (Fanfare::SmallItem, _) => return None,
    };
    match area {
        Area::Forest | Area::Deku | Area::Lair => Some(Track { area, song_chunk: bank_chunk(area), seq }),
        _ => None,
    }
}

/// What the game can ask for besides a scene's own music: the original starts each of these from the
/// title screen, the file select or a cutscene's `START_SEQ` command.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// `NA_BGM_TITLE`.
    Title,
    /// `NA_BGM_FILE_SELECT`.
    FileSelect,
    /// `NA_BGM_LINK_HOUSE` (the wake-up beat: the House's cutscene layer 4 names it).
    LinkHouse,
    /// `NA_BGM_NAVI_OPENING` (the new-game flythrough, from its frame 200).
    NaviOpening,
    /// `NA_BGM_DEKU_TREE_CS` (the flythrough's first 192 frames).
    DekuTreeCs,
    /// `NA_BGM_OPENING_GANON` (the nightmare's fanfare, from its frame 330).
    OpeningGanon,
    /// `NA_BGM_SPIRITUAL_STONE` (the Kokiri Emerald held up in the Deku Tree's ending, Part9 frame 303). The original plays it
    /// as a fanfare (`Audio_PlaySequenceInCutscene`, `SEQ_FLAG_FANFARE`) over a main track the script faded out at frame 190, and
    /// the script's next START_SEQ (the tree's theme, frame 580) is a main track, which stops the fanfare: one song does both.
    SpiritualStone,
    /// `NA_BGM_OCA_FAIRY_GET` (Saria's farewell on the bridge, frame 420: the Fairy Ocarina is Link's). A fanfare
    /// (`SEQ_FLAG_FANFARE`) over the main track the script faded out, so one song of its own.
    OcaFairyGet,
}

/// The music the original assigns to each scene this port has: the `SOUND_SETTINGS` command of the scene
/// header's base layer (`oot-extract --scene-music`: Kokiri Forest 60, Link's House 31, the shop 85, the
/// Deku Tree 28).
const fn track_of(scene: SceneId) -> Track {
    let music = scene.music();
    let area = match music.area {
        MusicArea::Forest => Area::Forest,
        MusicArea::Shop => Area::Shop,
        MusicArea::Deku => Area::Deku,
        MusicArea::Lair => Area::Lair,
        MusicArea::Field => Area::Field,
    };
    Track { area, song_chunk: music.song_chunk, seq: music.seq }
}

const fn track_of_cue(cue: Cue) -> Track {
    match cue {
        Cue::Title => TITLE,
        Cue::FileSelect => FILE_SELECT,
        Cue::LinkHouse => track_of(SceneId::LinkHome),
        Cue::NaviOpening => NAVI_OPENING,
        Cue::DekuTreeCs => DEKU_TREE_CS,
        Cue::OpeningGanon => OPENING_GANON,
        Cue::SpiritualStone => SPIRITUAL_STONE,
        Cue::OcaFairyGet => OCA_FAIRY_GET,
    }
}

/// Words of [`SONG`] before the fanfare pack: the songs of the areas that have fanfares fit in two sectors,
/// so the third sector of the song buffer holds the area's fanfare pack for as long as its bank is loaded
/// (a chest must not wait for a seek across the disc, and a static of its own costs the image a whole
/// padding period).
const FANFARE_PACK: usize = 2 * loader::SECTOR_WORDS;
/// Where the fanfares start in the pack slot (bytes) behind an area's own sounds' tables (`sfx::extend`, the forest's), unless
/// the tables' byte 11 says further (`tools/oot-extract/src/audio_cook.rs`, the same constant). A slot without tables has them
/// from its start.
const FANFARE_AT: usize = 0x140;
/// Bytes of a song the buffer keeps clear of the pack.
const SONG_MAX_WITH_FANFARES: usize = 2 * SECTOR;

#[link_section = ".bss.oot_pad"]
static mut SEQ: MaybeUninit<Sequencer<'static, 1, VOICES>> = MaybeUninit::uninit();
#[link_section = ".bss.oot_pad"]
static mut HW: KeyBatch = KeyBatch { hw: SpuHw::new(), on: 0, off: 0 };
// Out of the padding, which the tables outgrew (the shipping image has 2 KB of it to spare and 11 KB of room after the
// statics); the test builds that start past the front end (`skipfront`: the Baba, Skulltula, Skullwalltula and save-fault
// journeys) have the padding to spare and no room after the statics, so there the tables stay in it.
#[cfg_attr(feature = "skipfront", link_section = ".bss.oot_pad")]
static mut TABLES: [u8; TABLES_CAP] = [0; TABLES_CAP];
static mut SONG: [u32; SONG_WORDS] = [0; SONG_WORDS];

/// Where the module stands.
struct State {
    /// The sequencer is built over the bank in SPU RAM.
    ready: bool,
    /// The area whose bank is in SPU RAM.
    area: Option<Area>,
    /// The song now running (or fading out).
    playing: Option<Track>,
    /// Count of 180 Hz updates since boot: the clock handed to the sequencer.
    clock: u32,
    /// The music of the scene that is live (what plays when no cutscene overrides it).
    scene: Option<Track>,
    /// The Great Deku Tree's theme is the one playing (or loading), in place of the scene's.
    dialogue: bool,
    /// What the game last asked for: the Great Deku Tree is talking.
    dialogue_wanted: bool,
    /// The new-game prologue is running: scenes are noted but nothing starts until [`release_scene`].
    hold: bool,
    /// A song or bank is being read from the disc (the CD reader pumps the music between sectors).
    busy: bool,
    /// A fanfare is playing in place of the scene's music; the music returns when it ends.
    fanfare: bool,
    /// Bytes of the song a silent track left in the song buffer (0 none): a scene whose music starts later (Gohma's lair,
    /// sequence 0) reads it with the scene, and [`boss`] starts it without the disc.
    /// Also holds the immutable Tree theme length until the bank changes.
    armed: usize,
    /// The forest's cutscene phase is on (one of the `CUT_*` sound sets, 0 off): its music plays over [`Area::ForestCs`] ([`set_cut`]).
    cut: u8,
    /// The cutscene sound set the loaded [`Area::ForestCs`] holds (0 none).
    cut_loaded: u8,
    /// Where the loaded bank's own sounds go in SPU RAM (after its music's ADPCM).
    ext_at: u32,
    /// A Deku Tree room set is armed: its tables are in the song buffer's last two sectors, the fanfares in the bank-table buffer's second
    /// sector, and a song has the first sector only ([`load_cut`]). A bank load ends it.
    tree_set: bool,
    /// Both halves belong to the Map kit. The reference is cleared
    /// before that kit gives its words back to the scene arena.
    lobby: Option<&'static [[u8; 5936]; 2]>,
    /// 0 reward instruments, 1 fall cry, 2 incomplete SPU transfer.
    lobby_air: u8,
    /// What the music's output gain (4096 = full) still lacks while it returns after a fanfare, 0 when it is full ([`run`]).
    return_deficit: u16,
}

static mut STATE: State = State { ready: false, area: None, playing: None, clock: 0, scene: None, dialogue: false, dialogue_wanted: false, hold: false, busy: false, fanfare: false, armed: 0, cut: 0, cut_loaded: 0, ext_at: 0, tree_set: false, lobby: None, lobby_air: 0, return_deficit: 0 };

/// Songs started since boot (a receipt for the journey gate).
#[no_mangle]
pub static mut OOT_MUSIC_STARTS: u32 = 0;
/// Opcodes the running songs used that the engine does not implement (must stay 0).
#[no_mangle]
pub static mut OOT_MUSIC_UNSUPPORTED: u32 = 0;
/// The chunk of the song most recently started (0 before the first).
#[no_mangle]
pub static mut OOT_MUSIC_SONG: u32 = 0;
/// The original's sequence id (`NA_BGM_*`) of the music now running (0 when none): 30 title, 87 file select,
/// 60 Kokiri Forest, 31 Link's House, 85 the shop, 28 the Deku Tree, 74/75/35 the prologue's own music.
#[no_mangle]
pub static mut OOT_MUSIC_SEQ: u32 = 0;
/// The sequence ids of the last four songs started, the newest in the low byte: a journey reads the order
/// of a whole prologue off one word.
#[no_mangle]
pub static mut OOT_MUSIC_HISTORY: u32 = 0;
/// Sample banks loaded since boot.
#[no_mangle]
pub static mut OOT_MUSIC_BANKS: u32 = 0;
/// A bank or song that could not be loaded: the loader's error code, 0 if none.
#[no_mangle]
pub static mut OOT_MUSIC_LOAD_ERROR: u32 = 0;
/// Pumps that found more updates due than the engine runs at once (the music fell behind).
#[no_mangle]
pub static mut OOT_MUSIC_LATE: u32 = 0;
/// Updates (180 Hz) the music lost because more than the engine runs at once were due: the sum over
/// every late pump. Zero means the tempo was exact.
#[no_mangle]
pub static mut OOT_MUSIC_DROPPED: u32 = 0;
/// How many updates each sequencer pump carried: [1..=3, 4..=6, 7..=12, more than 12] (a field is 3).
/// A frame-driven pump lands in the upper buckets; a VBlank pump stays in the first.
#[no_mangle]
pub static mut OOT_MUSIC_BATCH: [u32; 4] = [0; 4];
/// Most voices the running song has held at once.
#[no_mangle]
pub static mut OOT_MUSIC_PEAK_VOICES: u32 = 0;

fn state() -> &'static mut State {
    // SAFETY: single-threaded; STATE is only touched from this module.
    unsafe { &mut *core::ptr::addr_of_mut!(STATE) }
}

fn seq() -> Option<&'static mut Sequencer<'static, 1, VOICES>> {
    if !state().ready {
        return None;
    }
    // SAFETY: `ready` says SEQ was written by `load_bank`; single-threaded.
    Some(unsafe { (*core::ptr::addr_of_mut!(SEQ)).assume_init_mut() })
}

/// Submit simultaneous starts together so successive SPU key writes cannot
/// replace one another before the next sample. Title update 3269 starts both
/// the high melody (voice 12) and accompaniment (13). A later stop cancels
/// a pending start, while a retrigger releases the old voice before starting.
struct KeyBatch {
    hw: SpuHw,
    on: u32,
    off: u32,
}

impl KeyBatch {
    fn flush(&mut self) {
        if self.off != 0 {
            psx_spu::Voice::release(self.off);
        }
        if self.on != 0 {
            psx_spu::Voice::start(self.on);
        }
        self.on = 0;
        self.off = 0;
    }
}

impl Hw for KeyBatch {
    fn mono_output(&self) -> bool {
        crate::brightness::sound_mode() == 1
    }
    fn configure(&mut self, voice: u8, sample: &Sample, looped: bool, pitch_q12: u16) {
        self.hw.configure(voice, sample, looped, pitch_q12);
    }
    fn set_volume(&mut self, voice: u8, left: i16, right: i16) {
        self.hw.set_volume(voice, left, right);
    }
    fn set_pitch(&mut self, voice: u8, pitch_q12: u16) {
        self.hw.set_pitch(voice, pitch_q12);
    }
    fn key_on(&mut self, mask: u32) {
        self.on |= mask;
    }
    fn key_off(&mut self, mask: u32) {
        self.off |= mask;
        self.on &= !mask;
    }
}

fn hw() -> &'static mut SpuHw {
    &mut batch().hw
}

fn batch() -> &'static mut KeyBatch {
    // SAFETY: single-threaded; HW is only touched from this module.
    unsafe { &mut *core::ptr::addr_of_mut!(HW) }
}

/// Stream area `area`'s bank from the disc: the first sector or two hold the tables (kept in main RAM, the
/// sequencer reads instruments from them), the rest is SPU-ADPCM that goes to SPU RAM as it arrives.
#[optimize(size)]
#[inline(never)]
fn load_bank(area: Area) -> bool {
    // Gohma's lair loads over the resident enemy sounds, Kokiri Forest over the ones its Deku Babas do not play; the Deku Tree
    // reads them back first, and so does the forest after the lair (which went over the Deku Babas' too).
    // The Field's bank goes where the forest's does, over the same enemy sounds.
    let forest = matches!(area, Area::Forest | Area::ForestCs | Area::Field);
    if (area == Area::Deku || forest && !crate::sfx::forest_ready()) && !restore_enemies() {
        return false;
    }
    let base = match area {
        Area::Lair => crate::sfx::lair_base(),
        // The nightmare plays none of the enemies' sounds either: it loads where the forest's bank does.
        Area::Forest | Area::ForestCs | Area::Ganon | Area::Field => crate::sfx::forest_base(),
        _ => crate::sfx::music_base(),
    };
    let mut tables_len = 0usize;
    let mut adpcm = (0usize, 0usize);
    // ADPCM bytes of the area's own sounds after the music's (0 when the chunk has none), the sectors after the ADPCM's that
    // come before theirs (the fanfare sector, and the sounds' tables when they have a sector of their own), and where the
    // tables are kept.
    let mut ext_len = 0usize;
    let mut ext_from = 1usize;
    let mut ext_in_tables = false;
    let mut ext_pad = 0usize;
    let mut bad = false;
    // SAFETY: single-threaded; no song is running (the caller dropped the bank), so the song buffer
    // is free to stage sectors in.
    let stage = unsafe { &mut *core::ptr::addr_of_mut!(SONG).cast::<[u32; loader::SECTOR_WORDS]>() };
    // The area's fanfare pack follows the ADPCM in the chunk; an area without one leaves its lengths 0.
    // SAFETY: single-threaded; no song plays while a bank loads.
    unsafe { core::ptr::addr_of_mut!(SONG).cast::<u32>().add(FANFARE_PACK).write(0) };
    state().tree_set = false;
    let result = loader::stream_chunk(bank_chunk(area), stage, &mut |index, sector, valid| {
        if bad {
            return;
        }
        if index == 0 {
            // The header says where the ADPCM starts (a whole number of sectors) and how long it is.
            let word = |at: usize| psx_math::le::read_u32(sector, at) as usize;
            if &sector[..4] != b"PSQB" || word(32) % SECTOR != 0 || word(32) == 0 || word(32) > TABLES_CAP {
                bad = true;
                return;
            }
            adpcm = (word(32), word(36));
        }
        if index * SECTOR < adpcm.0 {
            // A sector of tables (kept in main RAM, the sequencer reads instruments from them).
            // SAFETY: single-threaded; the sequencer over the old tables is gone.
            let ram = unsafe { &mut *core::ptr::addr_of_mut!(TABLES) };
            ram[index * SECTOR..(index + 1) * SECTOR].copy_from_slice(&sector[..SECTOR]);
            tables_len = (index + 1) * SECTOR;
            return;
        }
        let at = index * SECTOR - adpcm.0;
        let trailer = adpcm.1.div_ceil(SECTOR) * SECTOR;
        if at < adpcm.1 {
            let len = (adpcm.1 - at).min(valid).min(SECTOR);
            if crate::sfx::upload(base + at as u32, &sector[..len]).is_err() {
                bad = true;
            }
        } else if at == trailer + SECTOR && ext_len == 0 && &sector[..4] == b"OSFX" {
            // The tables of an area with many sounds, on a sector of their own: kept in the bank-table buffer after the bank's
            // own tables (the cook keeps those to one sector for such an area).
            if tables_len + SECTOR > TABLES_CAP {
                bad = true;
                return;
            }
            // SAFETY: single-threaded; the sequencer over the old tables is gone, and this part of the buffer is not the bank's.
            let ram = unsafe { &mut *core::ptr::addr_of_mut!(TABLES) };
            ram[tables_len..tables_len + SECTOR].copy_from_slice(&sector[..SECTOR]);
            ext_len = psx_math::le::read_u32(sector, 12) as usize;
            ext_from = 2;
            ext_in_tables = true;
        } else if at >= trailer + ext_from * SECTOR && ext_len != 0 {
            // The area's own sounds (`sfx::extend`): their ADPCM goes to SPU RAM right after the music's.
            let off = at - trailer - ext_from * SECTOR;
            if off < ext_len {
                let len = (ext_len - off).min(valid).min(SECTOR);
                if crate::sfx::upload((base as usize + adpcm.1 + off) as u32, &sector[..len]).is_err() {
                    bad = true;
                }
            }
        } else if at >= trailer {
            // The sector after the ADPCM: the area's fanfare pack, or the tables of its own sounds (`OSFX`). Either
            // stays in the pack slot for as long as the bank is loaded.
            // SAFETY: single-threaded; the pack slot is the third sector of the song buffer, which a sector read fills.
            let pack = unsafe {
                core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(SONG).cast::<u8>().add(FANFARE_PACK * 4), SECTOR)
            };
            pack.copy_from_slice(&sector[..SECTOR]);
            // The forest's own sounds' tables are not here: they follow the bank's in the padding before its ADPCM,
            // where the header's spare half-word at 18 says (`audio_cook.rs` bank_pad; 0 none).
            // SAFETY: single-threaded; the bank's tables are in.
            let ram = unsafe { &*core::ptr::addr_of!(TABLES) };
            ext_pad = usize::from(psx_math::le::read_u16(ram, 18));
            let table = if ext_pad != 0 { &ram[ext_pad..] } else { &sector[..SECTOR] };
            if &table[..4] == b"OSFX" {
                ext_len = psx_math::le::read_u32(table, 12) as usize;
            }
        }
    });
    if result.is_err() || bad || tables_len == 0 {
        // SAFETY: single-threaded.
        unsafe { OOT_MUSIC_LOAD_ERROR = result.err().map_or(loader::LoadError::Format.code(), loader::LoadError::code) };
        return false;
    }
    // SAFETY: single-threaded; TABLES holds the copied tables and outlives the sequencer.
    let tables: &'static [u8] =
        unsafe { core::slice::from_raw_parts(core::ptr::addr_of!(TABLES).cast::<u8>(), tables_len) };
    let Ok(bank) = Bank::parse_tables(tables) else { return false };
    // SAFETY: single-threaded; SEQ is only touched here and through `seq()`, and the old sequencer
    // (if any) holds no resources. It is built in place: a copy of it on the stack (9 KB, twice) went
    // deeper than the stack's reserve into the statics below.
    let sequencer = unsafe {
        Sequencer::init_at((*core::ptr::addr_of_mut!(SEQ)).as_mut_ptr(), VOICE_MASK);
        (*core::ptr::addr_of_mut!(SEQ)).assume_init_mut()
    };
    sequencer.set_bank(bank, base);
    if ext_len != 0 {
        // SAFETY: the pack slot (or the bank-table buffer after the bank's tables) holds the OSFX tables until the next bank
        // load, which drops the extension first (`drop_bank`); nothing else writes them while this area's bank is loaded (the
        // fanfares follow them at FANFARE_AT, and the cook keeps its songs short enough never to reach the slot).
        let table: &'static [u8] = unsafe {
            if ext_pad != 0 {
                // After the bank's tables: in their padding (the forest) or on a sector of their own (Field and areas with
                // many sounds).
                core::slice::from_raw_parts(core::ptr::addr_of!(TABLES).cast::<u8>().add(ext_pad), TABLES_CAP - ext_pad)
            } else if ext_in_tables {
                core::slice::from_raw_parts(core::ptr::addr_of!(TABLES).cast::<u8>().add(tables_len), SECTOR)
            } else {
                core::slice::from_raw_parts(core::ptr::addr_of!(SONG).cast::<u8>().add(FANFARE_PACK * 4), SECTOR)
            }
        };
        crate::sfx::extend(table, (base as usize + adpcm.1) as u32);
    }
    let st = state();
    st.ready = true;
    st.area = Some(area);
    st.ext_at = (base as usize + adpcm.1) as u32;
    // SAFETY: single-threaded.
    unsafe { OOT_MUSIC_BANKS = OOT_MUSIC_BANKS.wrapping_add(1) };
    // The cutscene phase's sounds in the place of the play sounds the bank brought. The Deku Tree's first rooms take their two-sector
    // set in the place of the bank's own tables, which have no room for the shield cues; a failed read is tried again at the next room.
    match area {
        Area::ForestCs => load_cut(state().cut),
        Area::Deku => {
            let _ = load_cut(TREE_SETS);
            true
        }
        _ => true,
    }
}

/// The forest's cutscene sound sets (`tools/oot-extract/src/audio_cook.rs` cut_sets): none (play), the Deku Tree's ending from the
/// blue warp's arrival to Farore (Part1, Part7), the new game's flight over the forest, the ending's last part (Part9) up to the
/// Emerald's hum and from there on (the tree's death cry); and Gohma's lair's sounds once its blue warp appears ([`lair_clear`]).
pub const CUT_OFF: u8 = 0;
const CUT_NONE: u8 = u8::MAX;
pub const CUT_ENDING: u8 = 1;
pub const CUT_FLIGHT: u8 = 2;
pub const CUT_PART9: u8 = 3;
pub const CUT_PART9B: u8 = 4;
pub const CUT_LAIR_CLEAR: u8 = 5;
/// Saria's farewell (Lost Woods while it waits, to its exit): the set that brings the Fairy Ocarina's fanfare's own samples, which
/// the forest bank leaves out (`audio_cook.rs` ocarina_tail), so every forest set has their room the rest of the time.
pub const CUT_FAREWELL: u8 = 6;
/// The creation story's parts outside Kokiri Forest (Part2 to Part6, Part8: `story.rs`'s sounds), from the first to Part7.
pub const CUT_CREATION: u8 = 7;
/// Din's part (Part3), Part8 to frame 160, Part8 from there, Gerudo Valley's parts (`story.rs`).
pub const CUT_GODS: u8 = 8;
pub const CUT_TRIFORCE: u8 = 9;
pub const CUT_AURORA: u8 = 10;
pub const CUT_VALLEY: u8 = 11;

const RIVER: u8 = 12;
const DRY: u8 = 13;

/// Only Kokiri's stream room needs splash sounds. The sword chest
/// cannot be opened there. Borrow its fanfare instruments and the meadow's
/// Baba samples. The latter carry both Gossip Stone voices. Restore
/// both loans when leaving the room, including a change of music on death.
#[inline(never)]
#[optimize(size)]
pub fn river_room(stream: bool) {
    let st = state();
    if st.ready && st.area == Some(Area::Forest) && !st.fanfare && st.cut_loaded != if stream { RIVER } else { CUT_OFF } {
        let _ = load_cut(if stream { RIVER } else { DRY });
    }
}

/// The forest's cutscene phase begins with sound set `set` (`CUT_FLIGHT`: the new game's flight over the forest; `CUT_ENDING`: the
/// blue warp's arrival for the Deku Tree's ending) or ends (`CUT_OFF`: the prologue's wake-up in Link's House, ENTR_KOKIRI_FOREST_11
/// after the ending). Only noted: the next forest music asked for (the phase's first song, or the scene load's) brings the phase's
/// sounds with it, at that scene change or beat boundary, never in play. Out of line: owner images call it.
#[inline(never)]
pub fn set_cut(set: u8) {
    state().cut = set;
}

/// Within the cutscene phase, change its sound set now (`CUT_PART9` as the ending's last part starts: the cartridge loads the
/// creation story's scenes between the parts): read over the old set while the song plays on ([`load_cut`]). `CUT_OFF` ends the
/// phase the same way (the wake-up's end: the play sounds over the flight's under the house's theme). Out of line: the Sword and
/// prologue images call it.
#[inline(never)]
#[optimize(size)]
pub fn cut_now(set: u8) {
    let st = state();
    st.cut = set;
    if st.ready && st.area == Some(Area::ForestCs) && st.cut_loaded != set && load_cut(set) && set == CUT_OFF {
        // The play sounds are back (their copy as a cutscene set, FOREST_PLAY_LIVE_CHUNK): the phase is over, the song plays on.
        let st = state();
        st.area = Some(Area::Forest);
        st.playing = st.playing.map(|t| Track { area: Area::Forest, ..t });
    }
}

/// Gohma's lair once its blue warp appears: the warp's sounds (and the larvae's, the nut's) read over the fight's while the boss-clear
/// theme plays on (`audio_cook.rs` LAIR_CLEAR_IDS; the set's table sector carries the lair's fanfares back to the pack slot). Out of
/// line: the Gohma image calls it.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")] // the Gohma image is its one caller
pub fn lair_clear() {
    let st = state();
    if st.ready && st.area == Some(Area::Lair) && st.cut_loaded != CUT_LAIR_CLEAR {
        let _ = load_cut(CUT_LAIR_CLEAR);
    }
}

/// The Deku Tree's sounds by room, in the order of `audio_cook.rs` TREE_ROOM_SETS (rooms, water, pool, rise, lift, crypt, scrub, nest): the
/// ones every room shares stay, a room's own are read after them.
const TREE_SETS: u8 = 0x10;
/// Diagnostic only. Append 1 on a successful fall upload and 0 on a restore.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_MAP_TRANSFERS: u32 = 0;
/// The Map kit brings both versions of the same 5,936 SPU bytes.
/// The bank can arrive before or after the kit. No drive access when
/// the chest opens, the reward plays, or control returns to Link.
#[inline(always)]
pub fn map_kit(bytes: Option<&'static [[u8; 5936]; 2]>) {
    if bytes.is_none() { let _ = lobby_waves(false); }
    state().lobby = bytes;
    if state().cut_loaded == TREE_SETS && bytes.is_some() { let _ = lobby_waves(true); }
}

#[optimize(size)]
#[inline(never)]
fn lobby_waves(air: bool) -> bool {
    let st = state();
    let Some(pair) = st.lobby else { return true };
    if st.lobby_air == u8::from(air) { return true; }
    let ok = crate::sfx::upload(0x3ac80, &pair[usize::from(!air)]).is_ok();
    #[cfg(feature = "gatelock")]
    if ok {
        // SAFETY: only foreground transfers publish this receipt.
        unsafe { OOT_MAP_TRANSFERS = (OOT_MAP_TRANSFERS << 1) | u32::from(air); }
    }
    st.lobby_air = if ok { u8::from(air) } else {
        // SAFETY: single foreground transfer.
        unsafe { OOT_MUSIC_LOAD_ERROR = loader::LoadError::Timeout.code() };
        2
    };
    ok
}

/// A hurried dismissal can hand input back before the item fanfare
/// ends. Never key falling voices against the reward instruments.
#[inline]
pub fn lobby_instruments() -> bool {
    // osfx reserves this absolute address solely for the short fall cry.
    state().lobby_air != 1
}

/// The set of each room.
const TREE_SET_OF: [u8; 12] = [0, 6, 4, 5, 6, 1, 5, 7, 7, 2, 3, 0];

/// Link is in Deku Tree room `room`: its sounds are read over the last room's under the tree's theme, when they are not the same. The bank
/// comes with room 0's tables and reads that set after itself (`load_bank`).
#[inline(never)]
#[optimize(size)]
pub fn tree_room(room: u8) {
    let set = TREE_SETS + TREE_SET_OF[usize::from(room) % TREE_SET_OF.len()];
    let st = state();
    if st.ready && st.area == Some(Area::Deku) && st.cut_loaded.max(TREE_SETS) != set {
        let _ = load_cut(set);
    }
}

/// Stream cutscene sound set `set` over the loaded forest bank's own sounds: its ADPCM to SPU RAM after the music's, then its
/// OSFX table sector, which is last in its chunk (`audio_cook.rs` cut_sets). Every sector is staged in the pack slot, which keeps
/// the last one (the tables): the song buffer's song is not touched, so a song may play on while the set loads (the reader pumps it
/// between sectors). The table sector also lands in SPU RAM after the set, where nothing lives.
#[optimize(size)]
#[inline(never)]
fn load_cut(set: u8) -> bool {
    crate::sfx::drop_extension();
    // No set until this one is in: a failed read is tried again at the next change.
    state().cut_loaded = CUT_NONE;
    let chunk = match set {
        CUT_FLIGHT => FLIGHT_CUT_CHUNK,
        CUT_PART9 => PART9_CUT_CHUNK,
        CUT_PART9B => PART9B_CUT_CHUNK,
        CUT_LAIR_CLEAR => LAIR_CLEAR_CHUNK,
        CUT_FAREWELL => FAREWELL_CUT_CHUNK,
        CUT_CREATION..=CUT_VALLEY => CREATION_CUT_CHUNK + u32::from(set - CUT_CREATION),
        CUT_OFF => FOREST_PLAY_LIVE_CHUNK,
        RIVER..=DRY => 383 + u32::from(set - RIVER),
        TREE_SETS.. => TREE_ROOM_CHUNK + (set - TREE_SETS) as u32,
        _ => FOREST_CUT_CHUNK,
    };
    let at = state().ext_at as usize;
    // A room's set of the Deku Tree: only the samples after the shared ones; then its fanfare sector (FANF), kept in the bank-table buffer's
    // second sector (the bank's own tables there are dropped), and its tables, one sector or two, kept in the song buffer's last two. A
    // song keeps the first sector (the cook holds the tree's to it, `audio_cook.rs`, and `start_track` reads no more while this set
    // is armed), so the song playing goes on while the set loads. The sectors after the set land in SPU RAM too, where nothing lives.
    let tree = set >= TREE_SETS;
    // Room zero borrows the fanfare tail and two dry-only chest waves.
    // Stop before the first common sample, even in a partial sector.
    let patch = matches!(set, RIVER | DRY);
    use crate::sfx::{RIVER_BYTES, STONE_BYTES, STONE_AT, STONE_SECTORS};
    // The lobby carries the long cry, slip and catch where the torch
    // loop belongs. Rise, crypt and nest bring the loop back on entry.
    // Both patches ride on the single room read, before the normal set.
    let (prefix, patch_start, patch_end) = if tree {
        (if matches!(set, TREE_SETS | 0x13 | 0x15 | 0x17) { 14 } else { 0 }, 0x56c80, SPU_EXT_END)
    } else {
        (if patch { STONE_SECTORS } else { 0 }, STONE_AT, STONE_AT + STONE_BYTES)
    };
    let from = if patch { at - RIVER_BYTES } else if tree { at + crate::sfx::TREE_SHARED } else { at } - prefix * SECTOR;
    let end = if patch { at + crate::sfx::CHEST_BYTES } else { SPU_EXT_END };
    let mut bad = false;
    if tree {
        if !lobby_waves(set == TREE_SETS) { return false; }
        state().tree_set = true;
        // No fanfares until the set's are in (a failed read leaves none, not the bank's tables read as a pack).
        // SAFETY: single-threaded; no fanfare plays while Link changes rooms.
        unsafe { (&mut *core::ptr::addr_of_mut!(TABLES))[SECTOR..SECTOR + 8].fill(0) };
    }
    // SAFETY: single-threaded; the pack slot is the third sector of the song buffer, which the extension was dropped from; the song
    // in the first two is not touched.
    let stage = unsafe { &mut *core::ptr::addr_of_mut!(SONG).cast::<u32>().add(FANFARE_PACK).cast::<[u32; loader::SECTOR_WORDS]>() };
    // Out of line: the closure's unused by-value entry would hold a second copy of its body.
    let result = loader::stream_chunk(chunk, stage, &mut #[inline(never)] |index, sector, valid| {
        // Only 96 bytes of the final Baba sector belong to the patch.
        // Keep the following footsteps intact.
        let (start, end) = if index < prefix { (patch_start, patch_end) } else { (from, end) };
        let dest = start + index * SECTOR;
        if tree {
            // SAFETY: single-threaded; the extension that read these is dropped, no fanfare plays while Link changes rooms, and the song
            // is in the song buffer's first sector.
            // The fanfares' sector has its tag last (the pack starts it, as in the bank's), the tables theirs first.
            let fanf = &sector[SECTOR - 4..SECTOR] == b"FANF";
            if fanf || &sector[..4] == b"OSFX" {
                // SAFETY: as above.
                let kept = unsafe { if fanf { core::ptr::addr_of_mut!(TABLES).cast::<u8>() } else { core::ptr::addr_of_mut!(SONG).cast::<u8>() }.add(SECTOR) };
                unsafe { core::slice::from_raw_parts_mut(kept, SECTOR) }.copy_from_slice(&sector[..SECTOR]);
                return;
            }
        }
        let len = valid.min(SECTOR).min(end.saturating_sub(dest)) & !15;
        if !bad && len != 0 && crate::sfx::upload(dest as u32, &sector[..len]).is_err() {
            bad = true;
        }
    });
    // SAFETY: the song buffer's last two sectors (or the pack slot) hold the tables until the next bank or set load, which drops the
    // extension first.
    // The forest's play set read again (CUT_OFF) brings its ADPCM and the fanfares back to the pack slot; its tables never left the
    // bank-table buffer, where the bank header's half-word at 18 says (`load_bank`).
    // SAFETY: single-threaded; the bank's tables stay in the buffer while it is loaded.
    let pad = usize::from(psx_math::le::read_u16(unsafe { &*core::ptr::addr_of!(TABLES) }, 18));
    let table: &'static [u8] = unsafe {
        if matches!(set, CUT_OFF | DRY) && pad != 0 {
            core::slice::from_raw_parts(core::ptr::addr_of!(TABLES).cast::<u8>().add(pad), TABLES_CAP - pad)
        } else {
            let kept = core::ptr::addr_of!(SONG).cast::<u8>().add(if tree { SECTOR } else { FANFARE_PACK * 4 });
            core::slice::from_raw_parts(kept, if tree { 2 * SECTOR } else { SECTOR })
        }
    };
    if result.is_err() || bad || &table[..4] != b"OSFX" {
        // SAFETY: single-threaded.
        unsafe { OOT_MUSIC_LOAD_ERROR = result.err().map_or(loader::LoadError::Format.code(), loader::LoadError::code) };
        return false;
    }
    let armed = crate::sfx::extend(table, at as u32) != 0;
    if armed {
        state().cut_loaded = if set == DRY { CUT_OFF } else { set };
    }
    armed
}

/// The resident enemy sounds after Gohma's lair or Kokiri Forest overwrote them: streamed back from their chunk to where they
/// were (after the forest only the samples it overwrote, a chunk of their own).
#[inline(always)]
fn restore_enemies() -> bool {
    let (live, base, forest) = crate::sfx::enemies();
    if live {
        return true;
    }
    let chunk = if forest { ENEMY_FOREST_CHUNK } else { ENEMY_CHUNK };
    let back = spu_sectors(chunk, base, 0, u32::MAX).is_ok();
    if back {
        crate::sfx::enemies_back();
    }
    back
}

/// WORLD.PAK chunk of the resident enemy sounds' ADPCM, as SPU RAM holds it from the first sample Gohma's lair overwrites.
const ENEMY_CHUNK: u32 = 248;
/// Its tail from the first sample Kokiri Forest's bank overwrites: what the Deku Tree reads back after the forest.
const ENEMY_FOREST_CHUNK: u32 = 264;
/// WORLD.PAK chunk of the forest's first cutscene sounds (`tools/oot-extract/src/audio_cook.rs` cut_sets): their ADPCM, then the OSFX table sector.
const FOREST_CUT_CHUNK: u32 = 115;
/// The flight's sound set and the ending's Part9 set (cutscene sets as [`FOREST_CUT_CHUNK`], tables last: [`load_cut`]).
const FLIGHT_CUT_CHUNK: u32 = 290;
const PART9_CUT_CHUNK: u32 = 291;
/// Part9's set from the Emerald's hum's end on, and Gohma's lair's after its boss ([`load_cut`]).
const PART9B_CUT_CHUNK: u32 = 292;
const LAIR_CLEAR_CHUNK: u32 = 293;
/// The farewell's set ([`CUT_FAREWELL`]): the forest bank's tail, then its sounds, tables last.
const FAREWELL_CUT_CHUNK: u32 = 294;
/// The creation story's sets ([`CUT_CREATION`] to [`CUT_VALLEY`]), one chunk each from here.
const CREATION_CUT_CHUNK: u32 = 272;
/// The play sounds as a cutscene set (tables last), read over one while a song plays ([`cut_now`] with [`CUT_OFF`]).
const FOREST_PLAY_LIVE_CHUNK: u32 = 295;
/// The Deku Tree's room sets, in the order of [`TREE_SETS`].
const TREE_ROOM_CHUNK: u32 = 331;
/// The end of SPU RAM a cutscene set's sectors may be written to (the reverb work area is parked in the top block, `sfx.rs`).
const SPU_EXT_END: usize = 0x7_FFF0;

/// The song `fanfare` of the loaded pack, or `None` when the area has none.
fn fanfare_song(fanfare: Fanfare) -> Option<&'static mut [u8]> {
    // An area's long sound tables push the fanfares further (byte 11 of the tables, in 16-byte units).
    // SAFETY: single-threaded; the pack slot is a whole sector of the song buffer.
    // A Deku Tree room set keeps them in the bank-table buffer's second sector (from its start: no tables before them).
    // SAFETY: single-threaded; either is a whole sector.
    let base = unsafe { if state().tree_set { core::ptr::addr_of_mut!(TABLES).cast::<u8>() } else { core::ptr::addr_of_mut!(SONG).cast::<u8>().add(SECTOR) }.add(SECTOR) };
    let at = unsafe {
        let slot = core::slice::from_raw_parts(base, SECTOR);
        match (&slot[..4] == b"OSFX", slot[11]) {
            (true, 0) => FANFARE_AT,
            (true, units) => usize::from(units) * 16,
            (false, _) => 0,
        }
    };
    // SAFETY: single-threaded; the pack is only read here and by the sequencer.
    let pack = unsafe { core::slice::from_raw_parts_mut(base.add(at), SECTOR - at) };
    let open = usize::from(psx_math::le::read_u16(pack, 0));
    let item = usize::from(psx_math::le::read_u16(pack, 2));
    let (from, len) = match fanfare {
        Fanfare::ChestOpen => (4, open),
        Fanfare::ItemGet | Fanfare::Owl => (4 + open, item),
        // Behind the two, its own length first.
        Fanfare::SmallItem => {
            let from = (6 + open + item + 3) & !3;
            (from, usize::from(psx_math::le::read_u16(pack, from - 2)))
        }
    };
    if len == 0 || from + len > pack.len() {
        return None;
    }
    Some(&mut pack[from..from + len])
}

/// Six sectors refresh a Kokiri-only instrument or lend its first blocks
/// to the door cue or house pots. The first PSQ sector goes straight to the start of
/// SONG. Its second sector, if present, lands in the scratch sector itself.
#[optimize(size)]
fn read_forest_song(chunk: u32, slot: &mut [u32]) -> Result<usize, loader::LoadError> {
    use crate::sfx::{MOUTH_AT, MOUTH_SECTORS};
    struct Song<'a> {
        first: &'a mut [u32],
        len: usize,
    }
    impl loader::SectorSink for Song<'_> {
        fn place(&mut self, _: usize, i: u32) -> Option<*mut u32> {
            (i == MOUTH_SECTORS as u32).then_some(self.first.as_mut_ptr())
        }
        #[optimize(size)]
        fn take(&mut self, _: usize, i: u32, scratch: &[u32], bytes: usize) -> bool {
            let len = bytes.wrapping_sub(MOUTH_SECTORS * SECTOR);
            if len == 0 || len > 2 * SECTOR {
                return false;
            }
            self.len = len;
            if i >= MOUTH_SECTORS as u32 {
                return true;
            }
            // SAFETY: the loader supplies one full sector of aligned words.
            let raw = unsafe { core::slice::from_raw_parts(scratch.as_ptr().cast::<u8>(), SECTOR) };
            crate::sfx::upload(MOUTH_AT + i * SECTOR as u32, raw).is_ok()
        }
    }
    let (first, rest) = slot.split_at_mut(loader::SECTOR_WORDS);
    let scratch = rest.try_into().map_err(|_| loader::LoadError::Format)?;
    let mut sink = Song { first, len: 0 };
    loader::read_with_scratch(chunk, 1, &mut sink, Some(scratch), (0, u32::MAX))?;
    Ok(sink.len)
}

/// Read the song of `track` into main RAM and start it.
#[optimize(size)]
#[inline(never)]
fn start_track(track: Track) -> bool {
    let Some(s) = seq() else { return false };
    s.silence(hw());
    // A failed read may already have replaced part of the prior song or instrument.
    state().playing = None;
    // Reserve the live tables or fanfares before loading. Only the title
    // owns all three sectors. Its sequence continues through byte 4371,
    // so clearing the fanfare header at byte 4096 corrupts live music.
    let words = if state().tree_set {
        loader::SECTOR_WORDS
    } else if track.area == Area::Title {
        SONG_WORDS
    } else {
        FANFARE_PACK
    };
    // SAFETY: single-threaded, with the prior sequencer silenced above.
    let slot = unsafe { &mut (&mut *core::ptr::addr_of_mut!(SONG))[..words] };
    // The Tree theme occupies sector zero. Its room effects use sectors
    // one and two, its fanfares the separate TABLES pack. The cooker
    // rejects a self-modifying theme. A bank change clears the saved length.
    let retained = core::mem::take(&mut state().armed);
    let read = if track.song_chunk == 198 && retained != 0 {
        Ok(retained)
    } else if matches!(track.song_chunk, 195 | 196 | 205) {
        read_forest_song(track.song_chunk, slot)
    } else {
        loader::load_into(track.song_chunk, slot).map(|s| s.len())
    };
    let len = match read {
        Ok(n) => n,
        Err(error) => {
            // SAFETY: single-threaded.
            unsafe { OOT_MUSIC_LOAD_ERROR = error.code() };
            return false;
        }
    };
    if track.song_chunk == 198 { state().armed = len; }
    if track.seq == 0 {
        // A silent scene (sequence 0) whose music starts later: the song waits in the buffer for [`boss`].
        state().armed = len;
        state().playing = Some(track);
        return true;
    }
    // SAFETY: SONG outlives the sequencer; the sequencer is the only reader of it from here on.
    let song: &'static mut [u8] =
        unsafe { core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(SONG).cast::<u8>(), len) };
    begin(s, track, song)
}

/// Start `song` (already in main RAM) as `track` on the silenced sequencer and post the receipts.
#[optimize(size)]
fn begin(s: &mut Sequencer<'static, 1, VOICES>, track: Track, song: &'static mut [u8]) -> bool {
    // Any song starts at full gain (1 short of it ends a return's ramp at the next pump, [`run`]); a fanfare's end ramps the
    // returning one up after this ([`service`]).
    let st = state();
    st.return_deficit = st.return_deficit.min(1);
    if s.start(0, song).is_err() {
        return false;
    }
    state().playing = Some(track);
    // SAFETY: single-threaded.
    unsafe {
        DAY_ON = track.area == Area::Field;
        OOT_MUSIC_STARTS = OOT_MUSIC_STARTS.wrapping_add(1);
        OOT_MUSIC_SONG = track.song_chunk;
        OOT_MUSIC_SEQ = u32::from(track.seq);
        OOT_MUSIC_HISTORY = (OOT_MUSIC_HISTORY << 8) | u32::from(track.seq);
        OOT_MUSIC_PEAK_VOICES = 0;
    }
    true
}

/// Forget the sample bank and silence every voice: before the SPU RAM under a running song is
/// overwritten.
#[optimize(size)]
fn drop_bank() {
    // The sounds that came with the bank go first: their SPU RAM is about to be reused.
    crate::sfx::drop_extension();
    if let Some(s) = seq() {
        s.silence(hw());
    }
    let st = state();
    st.ready = false;
    st.lobby_air = 0;
    st.area = None;
    st.cut_loaded = 0;
    st.playing = None;
    st.armed = 0;
    // SAFETY: single-threaded.
    unsafe {
        OOT_MUSIC_SEQ = 0;
        DAY_ON = false;
    }
}

/// Reset the module at boot. Nothing plays until [`enter_scene`].
pub fn init() {
    // The prologue's hold outlives this: the front end sets it before the game proper starts.
    let hold = state().hold;
    *state() = State { ready: false, area: None, playing: None, clock: 0, scene: None, dialogue: false, dialogue_wanted: false, hold, busy: false, fanfare: false, armed: 0, cut: 0, cut_loaded: 0, ext_at: 0, tree_set: false, lobby: None, lobby_air: 0, return_deficit: 0 };
}

/// A scene is now live: play its music. A song that is already playing is left alone; a different
/// song of the same area fades the old one out (the clock keeps running, so it takes the quarter of
/// a second it says) and starts the new one; a different area also swaps the sample bank.
///
/// Reads the disc, so it must be called from the scene-load path and never from [`pump`], which the
/// CD reader itself calls between sectors.
#[optimize(size)]
#[inline(never)]
pub fn enter_scene(scene: SceneId) {
    let track = track_of(scene);
    let st = state();
    st.scene = Some(track);
    // A new scene ends any talk with the Great Deku Tree (his actor went with the old scene).
    st.dialogue = false;
    st.dialogue_wanted = false;
    if !st.hold {
        play_track(track);
    }
}

/// The new game's prologue begins: scenes are noted, not played, until [`release_scene`] (the original's
/// prologue has its own music or none).
pub fn hold_scene() {
    state().hold = true;
}

/// The prologue is over: the live scene's music starts.
// Only the prologue image calls it: linked there, not in the resident code.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
#[inline(never)]
pub fn release_scene() {
    let st = state();
    st.hold = false;
    if let (Some(track), false) = (st.scene, st.dialogue) {
        play_track(track);
    }
}

/// Say whether the Great Deku Tree is speaking (the forest's cutscene layer plays `NA_BGM_DEKU_TREE_CS`):
/// his theme takes over for the length of the talk and the scene's music returns after it. Only a flag
/// here; [`service`] acts on it at the next pump, outside any overlay.
pub fn set_dialogue(speaking: bool) {
    let st = state();
    st.dialogue_wanted = speaking;
    // SAFETY: single-threaded. Only ever raised here: a boss command may be waiting for the same pump (the mouth's sequence
    // says "not speaking" on every tick).
    if st.dialogue != speaking {
        unsafe { SERVICE_DUE = true };
    }
}

/// [`set_dialogue`] changed something: [`pump`] calls [`service`] (one flag to test on the hot path).
static mut SERVICE_DUE: bool = false;

/// Act on a change of [`set_dialogue`]; the music pump calls it. Reads the disc, so it does nothing while
/// a song is already being read.
#[optimize(size)]
#[inline(never)]
pub fn service() {
    let st = state();
    // SAFETY: single-threaded.
    let command = unsafe { BOSS_DUE };
    if command != 0 && !st.busy {
        // SAFETY: single-threaded.
        unsafe { BOSS_DUE = 0 };
        boss_now(command);
    }
    if st.fanfare && !st.busy && !seq().is_some_and(|s| s.is_playing(0)) {
        let _ = lobby_waves(true);
        let st = state();
        // The fanfare has run out: the scene's music (or the Great Deku Tree's) starts again, from silence.
        st.fanfare = false;
        if let Some(track) = if st.dialogue { Some(DEKU_TREE_CS) } else { st.scene } {
            if track.area == Area::Field {
                // Field's day parts are already in the bundle. Resume the
                // random day loop below without a seek or an intro replay.
                st.playing = Some(track);
                // SAFETY: the foreground owns the scene and its diagnostics.
                unsafe { OOT_MUSIC_SEQ = u32::from(track.seq) };
            } else {
                play_track(track);
            }
            // The ramp is the sequencer's output gain ([`run`]), not the player's fade: the song's own volume command (0xDB) on
            // its first update sets the player's fade outright and would undo one set here.
            // The song's first update is in the next pump, which applies the ramp first.
            state().return_deficit = 4096;
        }
    }
    // SAFETY: single-threaded.
    if unsafe { DAY_ON } && !st.fanfare && !st.busy && !seq().is_some_and(|s| s.is_playing(0)) {
        field_next();
    }
    if st.busy || st.hold || st.dialogue == st.dialogue_wanted {
        // SAFETY: single-threaded. A boss command that met a load waits for the next pump.
        unsafe { SERVICE_DUE = BOSS_DUE != 0 };
        return;
    }
    // SAFETY: single-threaded.
    unsafe { SERVICE_DUE = false };
    st.dialogue = st.dialogue_wanted;
    if st.dialogue {
        play_track(DEKU_TREE_CS);
    } else if let Some(track) = st.scene {
        play_track(track);
    }
}

/// Start the music of `cue` (title, file select, a prologue cutscene's own music); the same rules as
/// [`enter_scene`]. Reads the disc when the cue lives in another area.
#[optimize(size)]
#[inline(never)]
pub fn play(cue: Cue) {
    play_track(track_of_cue(cue));
}

/// Play `fanfare` over the area the player is in: the music stops (the original keeps it running
/// muted and brings it back; this port starts the scene's song again from its beginning, as it does
/// after the Great Deku Tree's talk) and returns when the fanfare ends. A fanfare already playing is
/// replaced. Song data stays in memory. In the Tree lobby, starting the chest
/// opener also restores the instruments for the later reward. This function
/// does nothing in an area without chests.
#[optimize(size)]
#[inline(never)]
pub fn play_fanfare(fanfare: Fanfare) {
    let st = state();
    if fanfare == Fanfare::Owl && st.fanfare {
        return;
    }
    if st.busy || st.hold {
        return;
    }
    let Some(track) = st.area.and_then(|area| fanfare_track(fanfare, area)) else { return };
    if !lobby_waves(false) { return; }
    let st = state();
    let Some(s) = seq() else { return };
    let Some(song) = fanfare_song(fanfare) else { return };
    st.busy = true;
    // Whatever plays is silenced, not faded: the fanfare takes over at once.
    s.silence(hw());
    if begin(s, track, song) {
        state().fanfare = true;
    }
    state().busy = false;
}

/// The owl ends its fanfare on the last answer. Keep the Field bank
/// loaded and let the ordinary foreground service restart the day loop.
pub fn stop_owl() {
    if state().fanfare && state().area == Some(Area::Field) {
        if let Some(s) = seq() {
            locked(|| s.silence(hw()));
            // SAFETY: same foreground handoff as the regular fanfare end.
            unsafe { SERVICE_DUE = true };
        }
    }
}

/// A cutscene script's `CS_CMD_START_SEQ` (`Audio_PlaySequenceInCutscene`, z_demo.c `CutsceneCmd_StartSequence`): sequence `seq`
/// of `include/tables/sequence_table.h` where this port has its music (the title, Link's House, the nightmare's fanfare, Navi's
/// theme, the Deku Tree's theme, the Spiritual Stone's tune, the Fairy Ocarina's fanfare); others are left out. Out of line and resident: the owner images that play scripts call it.
#[optimize(size)]
#[inline(never)]
pub fn play_sequence(seq: u16) {
    let cue = if seq == 30 {
        Cue::Title
    } else if seq == 31 {
        Cue::LinkHouse
    } else if seq == 35 {
        Cue::OpeningGanon
    } else if seq == 74 {
        Cue::NaviOpening
    } else if seq == 75 {
        Cue::DekuTreeCs
    } else if seq == 50 {
        Cue::SpiritualStone
    } else if seq == 61 {
        Cue::OcaFairyGet
    } else {
        return;
    };
    play(cue);
}

/// Have the sample bank of `cue` in SPU RAM without starting anything, so the cue itself can start in the
/// middle of a timed beat without a disc read.
// Only the nightmare image calls it: linked there, not in the resident code.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.text")]
#[optimize(size)]
#[inline(never)]
pub fn preload(cue: Cue) {
    let want = track_of_cue(cue);
    if state().area != Some(want.area) {
        state().busy = true;
        drop_bank();
        load_bank(want.area);
        state().busy = false;
    }
}

/// Silence the music at once (a cutscene's `STOP_SEQ`, the end of a menu): every voice keyed off, the bank
/// kept.
#[optimize(size)]
#[inline(never)]
pub fn stop_now() {
    if let Some(s) = seq() {
        locked(|| s.silence(hw()));
    }
    state().playing = None;
    state().fanfare = false;
    // SAFETY: single-threaded.
    unsafe { OOT_MUSIC_SEQ = 0 };
}

/// Boss_Goma's sequence commands (`gohma.rs` Events::boss_music): 1 `SEQCMD_STOP_SEQUENCE` (her encounter cutscene and her
/// death), 2 `NA_BGM_BOSS` (as she drops, with the title card), 3 `NA_BGM_BOSS_CLEAR` (the defeat cutscene). The boss theme
/// starts from the copy the lair read with the scene (no disc read in the cutscene); the clear theme is read then. After a stop
/// or the clear theme, nothing comes back when a fanfare (the heart container's) ends. Only noted here (the boss's owner image
/// is running); the next foreground pump ([`service`]) acts on it.
pub fn boss(command: u8) {
    // SAFETY: single-threaded.
    unsafe {
        BOSS_DUE = command;
        SERVICE_DUE = true;
    }
}

/// Link dies (`func_80836448`): `Audio_StopBgmAndFanfare`, then `NA_BGM_GAME_OVER`, after which nothing plays until the next scene
/// starts its own music. Noted as [`boss`]'s commands are; the next pump reads the song's bank.
pub fn game_over() {
    boss(4);
}

/// A [`boss`] or [`game_over`] command waiting for [`service`] (0 none).
static mut BOSS_DUE: u8 = 0;

#[optimize(size)]
#[inline(never)]
fn boss_now(command: u8) {
    let st = state();
    match command {
        1 => {
            st.scene = None;
            stop_now();
        }
        2 => {
            st.scene = Some(BOSS);
            let len = core::mem::take(&mut st.armed);
            match seq() {
                Some(s) if len != 0 && st.area == Some(Area::Lair) && !st.busy => {
                    st.busy = true;
                    s.silence(hw());
                    // SAFETY: single-threaded; the armed song is in the buffer and the silenced sequencer reads nothing else.
                    let song: &'static mut [u8] =
                        unsafe { core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(SONG).cast::<u8>(), len) };
                    begin(s, BOSS, song);
                    state().fanfare = false;
                    state().busy = false;
                }
                _ => play_track(BOSS),
            }
        }
        3 => {
            st.scene = None;
            play_track(BOSS_CLEAR);
        }
        _ => {
            st.scene = None;
            play_track(GAME_OVER);
            // NA_SE_VO_LI_DOWN (child) came with the theme's bank; no other has it.
            crate::sfx::play_id(0x682B);
        }
    }
}

/// Hyrule Field's day parts (`field_day.pak`: a u16 count, a u16 length per part, the parts from word boundaries), in the
/// Field's bundle while it is live (`gameplay_objects::field_views`); `None` outside the Field.
static mut DAY: Option<&'static [u8]> = None;
/// A Field song is running and the next day part follows it when it ends (the logic sequence's loop, NA_BGM_FIELD_LOGIC).
static mut DAY_ON: bool = false;
/// The day loop's random state.
static mut DAY_SEED: u32 = 0;
/// Day parts started since boot (a receipt for the journey gate).
#[no_mangle]
pub static mut OOT_MUSIC_DAY_PARTS: u32 = 0;

/// The Field's day parts are in memory (`Some`) or about to go (`None`): the kit's load and retirement.
pub fn field_day(pak: Option<&'static [u8]>) {
    // SAFETY: single-threaded.
    unsafe {
        DAY = pak;
        if pak.is_none() {
            DAY_ON = false;
        }
    }
}

/// The Field's song has ended: start a day part, as NA_BGM_FIELD_LOGIC does in its day state (`rand 11` picks the part, then
/// `ldseq` loads FIELD_DEFAULT_1 + n onto the other player). The part is copied from the Field's bundle into the song buffer
/// (songs patch themselves): no disc read.
#[optimize(size)]
#[inline(never)]
fn field_next() {
    // SAFETY: single-threaded; DAY is cleared before the bundle goes.
    let Some(pak) = (unsafe { DAY }) else { return };
    let Some(s) = seq() else { return };
    let count = usize::from(psx_math::le::read_u16(pak, 0));
    if count == 0 {
        return;
    }
    // SAFETY: single-threaded.
    let pick = unsafe {
        DAY_SEED = DAY_SEED.wrapping_mul(1_103_515_245).wrapping_add(12_345 ^ state().clock);
        (DAY_SEED >> 16) as usize % count
    };
    let mut at = 2 + 2 * count;
    for n in 0..pick {
        at = at.next_multiple_of(4) + usize::from(psx_math::le::read_u16(pak, 2 + 2 * n));
    }
    at = at.next_multiple_of(4);
    let len = usize::from(psx_math::le::read_u16(pak, 2 + 2 * pick));
    if len > SONG_MAX_WITH_FANFARES || at + len > pak.len() {
        return;
    }
    // SAFETY: single-threaded; the ended song no longer reads the song buffer.
    let song: &'static mut [u8] = unsafe { core::slice::from_raw_parts_mut(core::ptr::addr_of_mut!(SONG).cast::<u8>(), len) };
    song.copy_from_slice(&pak[at..at + len]);
    if locked(|| s.start(0, song)).is_ok() {
        // SAFETY: single-threaded.
        unsafe { OOT_MUSIC_DAY_PARTS = OOT_MUSIC_DAY_PARTS.wrapping_add(1) };
    }
}

#[optimize(size)]
#[inline(never)]
fn play_track(want: Track) {
    let st = state();
    st.fanfare = false;
    st.busy = true;
    play_track_inner(want);
    state().busy = false;
}

#[optimize(size)]
#[inline(never)]
fn play_track_inner(want: Track) {
    let st = state();
    // The forest's songs play over either of its phases' banks (one music bank): the phase picks the sounds beside them.
    let want = if want.area == Area::Forest && st.cut != CUT_OFF { Track { area: Area::ForestCs, ..want } } else { want };
    if st.playing == Some(want) {
        return;
    }
    river_room(false);
    let st = state();
    if st.ready && matches!((st.area, want.area), (Some(Area::Forest), Area::ForestCs) | (Some(Area::ForestCs), Area::Forest)) {
        // A change of phase: the music's samples stay, the other sound set is read over the old one's.
        if let Some(s) = seq() {
            s.silence(hw());
        }
        st.playing = None;
        let swapped = load_cut(if want.area == Area::Forest { CUT_OFF } else { st.cut });
        if swapped {
            state().area = Some(want.area);
            start_track(want);
            return;
        }
    }
    if st.area != Some(want.area) {
        // The bank under the running song is about to be replaced: nothing can fade.
        drop_bank();
        if load_bank(want.area) {
            start_track(want);
        }
        return;
    }
    if let Some(s) = seq() {
        if s.is_playing(0) {
            s.stop(0, FADE_UPDATES);
            let until = st.clock.wrapping_add(u32::from(FADE_UPDATES) + 30);
            while s.is_playing(0) && until.wrapping_sub(st.clock) as i32 > 0 {
                crate::frametime::pump_music();
            }
        }
    }
    start_track(want);
}

/// A scene change's fade: `func_800F6964(0x14)` (z_play.c Play_Update TRANS_MODE_SETUP) stops the song over 30 frames, which
/// `Audio_StopSequence` turns into `30 * ticksPerUpdate / 4` = 22 of the 180 Hz updates (`ticksPerUpdate` is 3 at 32 kHz, 60 Hz:
/// heap.c AudioHeap_Init). Every entrance this port can take leaves `ENTRANCE_INFO_CONTINUE_BGM_FLAG` clear.
const SCENE_EXIT_FADE: u16 = 22;

/// The scene change has begun: the song fades while the screen does, and the next scene starts its own when it loads.
pub fn scene_exit() {
    stop(SCENE_EXIT_FADE);
    state().playing = None;
}

/// Fade the song out over `fade_updates` 180 Hz updates (0 stops it now).
pub fn stop(fade_updates: u16) {
    let st = state();
    // SAFETY: single-threaded. A stopped Field song is not followed by the next part.
    unsafe { DAY_ON = false };
    locked(|| {
        if let Some(s) = seq() {
            s.stop(0, fade_updates);
        }
    });
    if fade_updates == 0 {
        st.playing = None;
    }
}

/// Where free play's ocarina voice (`bytes` of SPU-ADPCM) goes in SPU RAM: after the music bank and the area's own sounds, if it
/// fits below the top. None when it does not (Kokiri Forest, the Deku Tree: their sounds fill SPU RAM). In the Ocarina image.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn ocarina_room(bytes: u32) -> Option<u32> {
    let st = state();
    if !st.ready || st.ext_at == 0 {
        return None;
    }
    let at = (crate::sfx::free_after_area(st.ext_at) + 15) & !15;
    (at + bytes <= SPU_EXT_END as u32).then_some(at)
}

/// Borrow a sector-aligned section of the current movement sounds. The cooker verifies the
/// range contains no held cues, and free play disables the corresponding actions until restore.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn ocarina_over_movement(bytes: u32) -> Option<u32> {
    let st = state();
    if !st.ready || !matches!((st.area, st.cut_loaded), (Some(Area::Forest), CUT_OFF | RIVER) | (Some(Area::Field), CUT_OFF)) || st.ext_at == 0 {
        return None;
    }
    crate::sfx::ocarina_mute_area(bytes, true).filter(|&at| at == st.ext_at)
        .map(|at| at + crate::sfx::OCARINA_AT as u32)
}

/// The ocarina voice's SPU-ADPCM (`oot-extract --ocarina-voice`, its table is in the Ocarina image).
const OCARINA_VOICE_CHUNK: u32 = 172;

/// Read sectors `from..from + count` of the borrowed movement samples back to SPU
/// RAM at `at` + 2048 each, over free play's voice (see [`ocarina_over_movement`]). A few sectors a frame, while Link lowers the
/// ocarina. In the Ocarina image.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn ocarina_restore_movement(at: u32, from: u32, count: u32) -> Result<(), loader::LoadError> {
    // The loader uses absolute source-sector indices for both addresses.
    // Forest keeps a stand-alone copy of the common play sounds. Field stores them in the
    // bank after the instruments and tables. The cooker checks the exact sector boundary.
    let (chunk, origin) = if state().area == Some(Area::Field) { (bank_chunk(Area::Field), crate::sfx::FIELD_PLAY_SECTOR) } else { (FOREST_PLAY_LIVE_CHUNK, 0) };
    let offset = origin * SECTOR + crate::sfx::OCARINA_AT;
    spu_sectors(chunk, at - offset as u32, from + (offset / SECTOR) as u32, count)
}

/// Read sectors `from..from + count` of the ocarina voice's ADPCM to SPU RAM at `at` + 2048 each: a few a frame while Link raises
/// the ocarina. In the Ocarina image.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn ocarina_voice_read(at: u32, from: u32, count: u32) -> Result<(), loader::LoadError> {
    spu_sectors(OCARINA_VOICE_CHUNK, at, from, count)
}

/// Sectors `from..from + count` of chunk `id` straight to SPU RAM at `at` + 2048 each (the chunk's last sector only as far as the
/// chunk goes). Shared with the enemy and lobby reloads.
#[inline(never)]
#[optimize(size)]
fn spu_sectors(id: u32, at: u32, from: u32, count: u32) -> Result<(), loader::LoadError> {
    unsafe fn place(_: *mut (), _: usize, _: u32) -> Option<*mut u32> { None }
    unsafe fn take(ctx: *mut (), _: usize, index: u32, scratch: &[u32], size: usize) -> bool {
        // SAFETY: `ctx` is the base address below, for the length of the read.
        let at = unsafe { *ctx.cast::<u32>() } + index * SECTOR as u32;
        let len = size.saturating_sub(index as usize * SECTOR).min(SECTOR);
        // SAFETY: the scratch sector is whole and word-aligned.
        let bytes = unsafe { core::slice::from_raw_parts(scratch.as_ptr().cast::<u8>(), len) };
        crate::sfx::upload(at, bytes).is_ok()
    }
    let mut base = at;
    // Only enemy restoration runs with no song in memory. Give that
    // transfer its original stage instead of needing another arena sector.
    let stage = if count == u32::MAX {
        // SAFETY: the previous song is gone before the enemy reload.
        Some(unsafe { &mut *core::ptr::addr_of_mut!(SONG).cast::<[u32; loader::SECTOR_WORDS]>() })
    } else { None };
    loader::read_with_scratch(id, 1, &mut loader::FnSink { ctx: core::ptr::addr_of_mut!(base).cast(), place, take }, stage, (from, from + count))
}

/// Free play on the ocarina (`scene_actors::ocarina`): the song drops to 0x40 of 0x7F over 15 audio frames while Link plays and comes
/// back the same way after (`Audio_QueueSeqCmdMute`, `Audio_ClearBGMMute`: SEQCMD_SET_SEQPLAYER_VOLUME on the BGM player). An audio
/// frame is three of the sequencer's 180 Hz updates. In the Ocarina image.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn duck_ocarina(on: bool) {
    if let Some(s) = seq() {
        locked(|| s.fade_to(0, if on { (0x40 << 15) / 0x7F } else { 1 << 15 }, 15 * 3));
    }
}

/// The pause menu: `func_800F64E0(1)` sends AUDIOCMD_GLOBAL_MUTE as the menu opens and `func_800F64E0(0)` AUDIOCMD_GLOBAL_UNMUTE as it
/// starts to close (thread.c: every sequence player `muted`, `recalculateVolume`). What that does is the song's own: every song of this
/// game starts with `mutebhv 0x20` (soften only) and `mutescale 50`, so it plays on at 50/127 of its channel volumes.
pub fn pause_mute(on: bool) {
    if let Some(s) = seq() {
        locked(|| s.set_player_muted(0, on));
    }
}

/// Write a sequence-level IO port, as the original game does to steer a song.
pub fn set_io(port: usize, value: u8) {
    if let Some(s) = seq() {
        locked(|| s.set_player_io(0, port, value));
    }
}

/// True while the foreground is inside a music call that the VBlank pump must not interrupt.
#[link_section = ".bss.oot_pad"]
static mut LOCK: bool = false;
/// VBlank pumps that ran the sequencer (a receipt: one per field while a song plays).
#[no_mangle]
pub static mut OOT_MUSIC_IRQ_RUNS: u32 = 0;
/// VBlank pumps that found the foreground inside the music (they leave the time due for the next one).
#[no_mangle]
pub static mut OOT_MUSIC_IRQ_SKIPS: u32 = 0;

/// Run `f` with the VBlank pump held off. Single core, and the pump only ever interrupts the
/// foreground, so a flag is enough.
#[inline(always)]
fn locked<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: single-threaded; the pump only reads the flag.
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(LOCK), true) };
    psx_io::dma::compiler_barrier();
    let r = f();
    psx_io::dma::compiler_barrier();
    // SAFETY: as above.
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(LOCK), false) };
    r
}

/// Run `updates` more 180 Hz ticks of wall-clock time through the sequencer. Caller holds the lock
/// or is the VBlank pump.
fn run(updates: u32) {
    let st = state();
    let Some(s) = seq() else { return };
    st.clock = st.clock.wrapping_add(updates);
    if updates != 0 {
        let bucket = match updates {
            0..=3 => 0,
            4..=6 => 1,
            7..=12 => 2,
            _ => 3,
        };
        // SAFETY: single-threaded (lock held or in the pump).
        unsafe { OOT_MUSIC_BATCH[bucket] = OOT_MUSIC_BATCH[bucket].wrapping_add(1) };
    }
    if updates > psx_seq::MAX_CATCH_UP {
        // SAFETY: single-threaded (lock held or in the pump).
        unsafe {
            OOT_MUSIC_LATE = OOT_MUSIC_LATE.wrapping_add(1);
            OOT_MUSIC_DROPPED = OOT_MUSIC_DROPPED.wrapping_add(updates - psx_seq::MAX_CATCH_UP);
        }
    }
    if st.return_deficit != 0 {
        st.return_deficit = st.return_deficit.saturating_sub(RETURN_STEP.saturating_mul(updates as u16));
        s.set_master(4096 - st.return_deficit);
    }
    s.pump(batch(), st.clock);
    batch().flush();
    // SAFETY: as above.
    unsafe {
        if (st.fanfare || DAY_ON) && !s.is_playing(0) {
            SERVICE_DUE = true;
        }
        OOT_MUSIC_UNSUPPORTED = s.unsupported_ops();
        OOT_MUSIC_PEAK_VOICES = OOT_MUSIC_PEAK_VOICES.max(s.voices_in_use());
    }
}

/// The foreground pump: whatever time the VBlank pump has not consumed, then the dialogue switch
/// ([`service`] reads the disc, so only the foreground may run it). Loads and fades that wait on the
/// music call this while the VBlank pump is held off by `busy`.
pub fn pump_fg() {
    pump_sequencer();
    // SAFETY: single-threaded.
    if unsafe { SERVICE_DUE } {
        service();
    }
}

/// The sequencer's share of the foreground pump, one copy for [`pump_fg`] and [`pump_in_read`].
#[inline(never)]
fn pump_sequencer() {
    locked(|| run(crate::frametime::music_updates()));
}

/// The pump a core read's per-sector hook runs (`loader::sector_arrived`): the sequencer's time and the sound effects, not
/// [`service`]. `service` can start a track from another area, which loads a bank through a core stream session, and a hook may
/// not call the core (CORE-ABI.md 3.1). A pending dialogue switch or fanfare end waits for the next foreground pump.
pub fn pump_in_read() {
    pump_sequencer();
    tick_sfx();
}

/// One copy of the sound-effect tick for [`pump_in_read`] and `frametime::pump_music`.
#[inline(never)]
pub fn tick_sfx() {
    crate::sfx::tick();
}

/// The VBlank pump: one sequencer pump per field, whatever the frame takes. The title and the world render in 4 to 9
/// fields per frame, and a sequencer pumped once per frame from the main loop runs at most `psx_seq::MAX_CATCH_UP`
/// updates (12, four fields) per pump and drops the rest, so a slow frame slowed the tune and fired its notes in
/// bursts. Registered once as a VBlank hook on psx-rt's dispatcher (`vbl::install`): it runs after psx-rt's own
/// VBlank work, on the dispatcher's stack (400 bytes for a handler), with CPU interrupts off, and may not use the GTE.
/// The foreground pump ([`pump_fg`]) stays for loads and fades that wait on the music; the two never overlap (a lock
/// flag and the loading flag make the interrupt skip).
pub fn pump_irq() {
    let st = state();
    // SAFETY: the foreground only writes LOCK and reads these counters.
    unsafe {
        if core::ptr::read_volatile(core::ptr::addr_of!(LOCK)) || st.busy {
            OOT_MUSIC_IRQ_SKIPS = OOT_MUSIC_IRQ_SKIPS.wrapping_add(1);
            return;
        }
        OOT_MUSIC_IRQ_RUNS = OOT_MUSIC_IRQ_RUNS.wrapping_add(1);
    }
    run(crate::frametime::music_updates());
}

/// The wood door sample is resident only after a successful dialogue song load.
pub fn play_mouth() {
    if state().playing == Some(DEKU_TREE_CS) {
        crate::sfx::play_id(0x2866);
    }
}
