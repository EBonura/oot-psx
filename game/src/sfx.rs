//! Sound effects: the original's own sounds, by the original's own sound ids.
//!
//! The cartridge plays a sound effect by number (`bank << 12 | 0x800 | index`, `NA_SE_*` in the
//! original) and decides what that sounds like with a small script per number. `tools/oot-extract`
//! runs those scripts on the host (the SDK's `psx-seq-cook` effects probe) and cooks, for every
//! sound this port can ask for, the samples it plays, the pitch and level of each voice, when each
//! starts and when the sequencer let it go. This module is the other half: [`init`] uploads the
//! samples to SPU RAM and keeps the small table of voices, [`play_id`] starts a sound by its original
//! number on the SDK's `psx-sfx` mixer.
//!
//! The 24 SPU voices are split once: voices 0 to 3 for Link and the interface (lane 0), voices 4 to 17
//! for the music (`music.rs`), voices 18 to 23 for the world (lane 1). The mixer is bookkeeping only;
//! [`SpuHw`] is the SPU registers behind it.
//!
//! ## OSFB v2
//!
//! ```text
//!   "OSFB"  u16 version = 2  u16 samples (S)  u16 effects (E)  u8 first enemy sample  u8 enemy samples Gohma's lair keeps
//!   S x { u32 offset, u32 length }                      .psau blobs, offsets from the start
//!   E x { u16 id, u8 voices (V), u8 reserved, V x Voice }
//!   Voice (10 B): u8 sample (below 128), u8 flags (bit 0 looped), u16 pitch_q12, u8 left, u8 right (SPU
//!                 levels >> 6), u16 released (180 Hz updates after the voice started until the
//!                 sequencer let it go, 0xFFFF never), u16 starts (180 Hz updates after the request, below 256)
//! ```
//!
//! ## OSFX v1: a second bank appended for a while ([`extend`])
//!
//! A scene's own sounds can travel with its music bank (`music.rs` streams them with it): tables at the start of
//! the sector the music module keeps in main RAM while that bank is loaded (the forest's fanfares follow them in it),
//! then the SPU-ADPCM, which goes straight to SPU RAM after the music's samples. A cutscene's extension (the
//! nightmare's, with cue rows) takes the player lane's voices while it is armed; an area's (the forest's) does not.
//! [`extend`] adds those sounds to the ones [`init`] armed; [`drop_extension`] forgets them before that SPU RAM is
//! overwritten.
//!
//! ```text
//!   "OSFX"  u16 version = 1  u8 samples (S)  u8 effects (E)  u8 voices (V)  u8 envelope points (P)
//!           u8 cue rows (T)  u8 reserved  u32 ADPCM bytes
//!   S x { u32 offset (from the first ADPCM byte; bit 31 set: a resident sample's SPU RAM address), u16 blocks, u16 rate }
//!   E x { u16 id, u8 first voice, u8 voices, u16 repeat (180 Hz updates x 16, 0 none) }
//!   V x { u8 sample, u8 flags (bit 0 looped), u16 pitch_q12, u8 left, u8 right, u16 released, u16 starts,
//!         u8 first envelope point, u8 envelope points }
//!   P x { u16 at (180 Hz updates after the voice started), u8 left, u8 right }   levels as the voice's
//!   P x { u16 0x8000 | at, u16 pitch_q12 }                                       its pitch (a portamento), after its levels
//!   T x { u16 cutscene frame, u16 id, u16 until frame (0: once; else the effect is held and struck again at
//!         its repeat period until then) }
//! ```
//!
//! Version 2 (the Deku Tree's room sets, up to two sectors) is version 1 with more points: the header's reserved byte is the high byte of
//! P, and a voice's flags bits 1 to 7 are bits 8 to 14 of its first point (both 0 in version 1).
//!
//! The cue rows are a cutscene's sound sheet: [`cue_begin`] at the cutscene's frame 0 and [`tick`] plays each
//! row when the 20 Hz cutscene clock (three VBlanks a frame) reaches it.
//!
//! `no_std`, no heap: the tables and the mixer are module-level `static mut`s, single-threaded.

#![allow(dead_code)]

use psx_io::periph::SpuDma;
use psx_sfx::hw::Hw;
use psx_sfx::mixer::{Handle, Lane, Mixer, Play, Policy, Sound, SoundId};
use psx_sfx::{Bank, Sample};
use psx_spu::{Adsr, Pitch, Spu, SpuAddr, Voice, Volume, SILENCE_BLOCK};

// Sounds the game asks for by the original's names (`tools/oot-extract/src/audio_cook.rs` cooks them).
// The sword's, the Deku Stick's and the hops' sounds (`sfx_ids.rs`: the host tests' sword and Player name them too).
pub use crate::sfx_ids::*;
/// Link's child hurt voice: the adult id + 0x20 (`ageProperties->unk_92`, `Player_PlayVoiceSfx`).
pub const NA_SE_VO_LI_DAMAGE_S_KID: u16 = 0x6825;
/// The camera takes a Z view or a talk ([`camera_mode`]).
pub const NA_SE_SY_ATTENTION_ON: u16 = 0x480C;
/// A bush cut (EnKusa_Main's AC hit). Travels with the forest's music bank.
pub const NA_SE_EV_PLANT_BROKEN: u16 = 0x284E;
/// Navi's "Hey!" as her C-up call starts (Interface_SetNaviCall 0x1D). Travels with the forest's music bank.
pub const NA_SE_VO_NA_HELLO_2: u16 = 0x685F;
/// The chest's lock and lid (EnBox_Open, lid clip frames 30 and 90). Travel with the forest's music bank.
pub const NA_SE_EV_TBOX_UNLOCK: u16 = 0x281F;
pub const NA_SE_EV_TBOX_OPEN: u16 = 0x2820;
const _: () = assert!(NA_SE_EV_TBOX_OPEN == NA_SE_EV_TBOX_UNLOCK + 1);

#[path = "sfx_limits.rs"]
mod limits;
use limits::{EXT_VOICE, MAX_EFFECTS, MAX_SAMPLES, MAX_VOICES};
pub use limits::{TREE_SHARED, CHEST_BYTES, FIELD_PLAY_SECTOR, OCARINA_AT, RIVER_BYTES, STONE_BYTES, STONE_AT, STONE_SECTORS, MOUTH_AT, MOUTH_SECTORS};
#[path = "sfx_pending.rs"]
mod pending;
use pending::{Pending, MAX_PENDING};
/// Voices of an extension following a level envelope at once.
const MAX_ENV: usize = 8;
/// Held cue rows (struck again at their effect's period) at once.
const MAX_HELD: usize = 2;
/// SPU RAM bytes (the reverb work area is parked in the top block).
const SPU_RAM_END: u32 = 0x7_FFF0;

/// First SPU RAM byte the bank may use: 0x1000 is the silence block, the first usable block is
/// after it.
const BANK_BASE: u32 = 0x1010;

/// Lane 0: Link and the interface. Voices 0 to 3.
pub const LANE_PLAYER: u8 = 0;
/// Lane 1: the world. Voices 18 to 23.
pub const LANE_WORLD: u8 = 1;
/// The two lanes as [`init`] splits them.
const LANES: [Lane; 2] = [Lane::new(0x00_000F, Policy::Smart), Lane::new(0xFC_0000, Policy::Smart)];
/// While a cutscene's extension is armed nothing plays for Link or the interface, so the world lane borrows
/// voices 1 to 3 of the player lane: nine voices.
const LANES_LENT: [Lane; 2] = [Lane::new(0x00_0001, Policy::Smart), Lane::new(0xFC_000E, Policy::Smart)];

/// Mixer ticks per second: one per VBlank.
const TICKS_HZ: u32 = 60;
/// Sequencer updates per second.
const UPDATE_HZ: u32 = 180;

/// OSFB v2 header size.
const HEADER: usize = 12;
/// Bytes of one voice record.
const VOICE_BYTES: usize = 10;
/// OSFX v1 header and record sizes.
const X_HEADER: usize = 16;
const X_SAMPLE: usize = 8;
const X_EFFECT: usize = 6;
const X_VOICE: usize = 12;
const X_ENV: usize = 4;
/// The bit of a point's time that makes it a pitch point.
const X_PITCH: u16 = 0x8000;
const X_ROW: usize = 6;

/// The SPU as the music engine's and the mixer's [`Hw`] seam.
pub(crate) struct SpuHw {
    rate: [u32; 24],
}

impl SpuHw {
    pub(crate) const fn new() -> Self {
        SpuHw { rate: [0; 24] }
    }

    fn pitch_for(&self, voice: u8, pitch_q12: u16) -> Pitch {
        let raw = (self.rate[voice as usize] * u32::from(pitch_q12)) / 44_100;
        Pitch::raw(raw.clamp(1, 0x3FFF) as u16)
    }
}

impl Hw for SpuHw {
    fn configure(&mut self, voice: u8, sample: &Sample, _looped: bool, pitch_q12: u16) {
        let v = Voice::new(voice);
        self.rate[voice as usize] = sample.sample_rate_hz();
        v.set_start_addr(sample.addr());
        // A one-shot parks on the silent block; a loop re-latches this from its own loop flag.
        v.set_loop_addr(SILENCE_BLOCK);
        v.set_adsr(Adsr::default_tone());
        v.set_pitch(self.pitch_for(voice, pitch_q12));
    }

    fn set_volume(&mut self, voice: u8, left: i16, right: i16) {
        // Sequenced notes have already used the mono gain before panning.
        // The two cooked levels on an effect can differ even at centre.
        // Preserve equal levels exactly, and widen before summing signed values.
        let (left, right) = if crate::brightness::sound_mode() == 1 {
            let both = ((i32::from(left) + i32::from(right)) >> 1) as i16;
            (both, both)
        } else {
            (left, right)
        };
        Voice::new(voice).set_volume(Volume(left), Volume(right));
    }

    fn set_pitch(&mut self, voice: u8, pitch_q12: u16) {
        Voice::new(voice).set_pitch(self.pitch_for(voice, pitch_q12));
    }

    fn key_on(&mut self, mask: u32) {
        Voice::start(mask);
    }

    fn key_off(&mut self, mask: u32) {
        Voice::release(mask);
    }
}

use crate::sfx_row::{VoiceRec, LOOPED};

/// An effect: its original id and its voices (a run of [`VoiceRec`]s).
#[derive(Clone, Copy)]
struct Effect {
    id: u16,
    first: u8,
    count: u8,
}

/// An extension's tables ([`extend`]): a view over the sector the music module keeps, with where each part starts.
#[derive(Clone, Copy)]
struct Ext {
    table: &'static [u8],
    /// SPU RAM address of the extension's first ADPCM byte.
    base: u32,
    effects: u16,
    voices: u16,
    env: u16,
    rows: u16,
    effect_count: u8,
    row_count: u8,
}

/// A voice following its envelope: the mixer's handle, when it started and its points.
#[derive(Clone, Copy)]
struct EnvSlot {
    handle: Handle,
    start: u32,
    first: u16,
    count: u8,
}

/// A held cue row: strike `effect` (index in the extension) again at `due` (180 Hz updates since the cue's
/// frame 0, x16) until `until` (updates).
#[derive(Clone, Copy)]
struct Held {
    effect: u8,
    due_q4: u32,
    period_q4: u16,
    until: u32,
}

/// The running cue sheet: the VBlank of the cutscene's frame 0 and the next row to play.
#[derive(Clone, Copy)]
struct Cue {
    v0: u32,
    next: u8,
    held: [Option<Held>; MAX_HELD],
}

struct State {
    /// The SPU driver `init` took over; the music uploads its banks through it.
    spu: Option<Spu>,
    /// First SPU RAM byte after the sound-effect bank.
    bank_end: u32,
    hw: SpuHw,
    mixer: Mixer<2>,
    samples: [Sample; MAX_SAMPLES],
    effects: [Effect; MAX_EFFECTS],
    effect_count: u8,
    voices: [VoiceRec; MAX_VOICES],
    pending: [Pending; MAX_PENDING],
    ready: bool,
    /// The extension, while its bank is loaded.
    ext: Option<Ext>,
    env: [Option<EnvSlot>; MAX_ENV],
    cursor_rise: Option<(Handle, u32)>,
    /// `NA_SE_SY_ATTENTION_ON`'s voice and when it started.
    attention: Option<(Handle, u32)>,
    /// The rupee counter's two layers, last started.
    rupee_count: [Option<Handle>; 2],
    cue: Option<Cue>,
    /// The first sample of the resident enemy sounds (the OSFB header's last word; the sample count when there are none), and
    /// the first one an area's bank has loaded over ([`MAX_SAMPLES`] when they are all there): it and the ones after it play
    /// nothing.
    enemy_first: u8,
    enemy_gone: u8,
    /// Where Gohma's lair's bank starts: after the enemy samples it plays too (the OSFB header's last byte, low nibble).
    lair_at: u32,
    /// Where Kokiri Forest's bank starts: after the lair's and its Deku Babas' (the high nibble), and the first sample after them.
    forest_at: u32,
    forest_first: u8,
}

/// Diagnostic builds only: the VBlank of the last sound tick, then how many waits between two ticks took more than 3
/// and more than 6 VBlanks (a one-shot whose release falls in such a wait is retired that late).
#[cfg(feature = "tickgap")]
#[no_mangle]
pub static mut OOT_SFX_TICK_GAP: [u32; 3] = [0; 3];
/// Receipt for the journey gate: how many voices the mixer accepted since boot.
#[no_mangle]
pub static mut OOT_SFX_PLAYS: u32 = 0;
/// Requests for a sound id the table does not hold (they play nothing).
#[no_mangle]
pub static mut OOT_SFX_UNKNOWN: u32 = 0;
/// The last sound id asked for.
#[no_mangle]
pub static mut OOT_SFX_LAST_ID: u32 = 0;
/// Route builds: shield cues the mixer took since boot, `[NA_SE_IT_SHIELD_POSTURE 0x181F, NA_SE_IT_SHIELD_REMOVE 0x1826]`. A footstep in
/// the same tick overwrites [`OOT_SFX_LAST_ID`]; these counts cannot be masked.
#[cfg(feature = "routecheck")]
#[no_mangle]
pub static mut OOT_SHIELD_CUES: [u32; 2] = [0; 2];
/// A cutscene's extension ([`extend`] with cue rows; an area's own sounds are not reported here): effects armed (0
/// when none), its first and last SPU RAM byte + 1, and voices the mixer could not give an extension (dropped).
#[no_mangle]
pub static mut OOT_SFX_EXT: [u32; 4] = [0; 4];
/// The cue sheet: rows played, the last row's index and cutscene frame, VBlanks from the cue's frame 0 to that
/// row's play, held-row strikes.
#[no_mangle]
pub static mut OOT_SFX_CUE: [u32; 5] = [0; 5];
/// Every cue row as it played (gate builds): `frame << 16 | VBlanks after the cue's frame 0`.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_SFX_CUE_LOG: [u32; 40] = [0; 40];
/// Every extension voice the mixer started (gate builds), up to 96: `voice << 24 | sample << 16 | SPU pitch register`,
/// `left | right << 16` (the SPU volume levels written at key-on), `id << 16 | VBlanks after the cue's frame 0`.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_SFX_VOICE_LOG: [[u32; 3]; 96] = [[0; 3]; 96];
/// Entries written to [`OOT_SFX_VOICE_LOG`].
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_SFX_VOICE_COUNT: u32 = 0;
/// The last effect struck (gate builds): `id << 16 | VBlank & 0xFFFF`, and how many were struck since boot.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_SFX_STRIKE: [u32; 2] = [0; 2];

#[cfg(feature = "gatelock")]
#[inline(always)]
fn note_strike(id: u16, at: u32) {
    // SAFETY: single-threaded.
    unsafe { OOT_SFX_STRIKE = [(u32::from(id) << 16) | (at & 0xFFFF), OOT_SFX_STRIKE[1].wrapping_add(1)] };
}

const NO_SAMPLE: Sample = Sample::resident(SpuAddr::new(BANK_BASE), 1, 1);
const NO_EFFECT: Effect = Effect { id: 0, first: 0, count: 0 };
const NO_VOICE: VoiceRec =
    VoiceRec { sample: 0, pitch_q12: 4096, left: 0, right: 0, released: 0xFFFF, starts: 0 };

/// The module's state. Zero-initialised until [`init`] writes it (`STATE_LIVE`), which is what lets it
/// live in the padding in front of the overlay arena (`.bss.oot_pad`, see `build_layout.rs`).
static mut STATE: core::mem::MaybeUninit<State> = core::mem::MaybeUninit::uninit();
/// [`init`] has written `STATE`.
static mut STATE_LIVE: bool = false;

/// `STATE` as it is at boot, before any sound exists.
const fn initial_state() -> State {
    State {
        spu: None,
        bank_end: BANK_BASE,
        hw: SpuHw::new(),
        mixer: Mixer::new(LANES, TICKS_HZ),
        samples: [NO_SAMPLE; MAX_SAMPLES],
        effects: [NO_EFFECT; MAX_EFFECTS],
        effect_count: 0,
        voices: [NO_VOICE; MAX_VOICES],
        pending: [Pending::EMPTY; MAX_PENDING],
        ready: false,
        ext: None,
        env: [None; MAX_ENV],
        cursor_rise: None,
        attention: None,
        rupee_count: [None; 2],
        cue: None,
        enemy_first: MAX_SAMPLES as u8,
        enemy_gone: MAX_SAMPLES as u8,
        lair_at: BANK_BASE,
        forest_at: BANK_BASE,
        forest_first: MAX_SAMPLES as u8,
    }
}

/// The state, once [`init`] has built it.
fn state() -> Option<&'static mut State> {
    // SAFETY: single-threaded; STATE is only touched from this module and `STATE_LIVE` says it was written.
    unsafe {
        if STATE_LIVE {
            Some((*core::ptr::addr_of_mut!(STATE)).assume_init_mut())
        } else {
            None
        }
    }
}

fn le_u16(b: &[u8], o: usize) -> Option<usize> {
    psx_math::le::get_u16(b, o).map(usize::from)
}

fn le_u32(b: &[u8], o: usize) -> Option<usize> {
    psx_math::le::get_u32(b, o).map(|v| v as usize)
}

/// Reset the SPU, upload every sample of the OSFB `blob`, keep its effect table and arm the mixer.
/// Call once at boot before [`play_id`]. Returns the number of effects armed (0 if the blob is
/// malformed).
#[optimize(size)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init(blob: &[u8]) -> usize {
    // SAFETY: the guest is single-threaded and this is the only owner of the SPU's DMA channel.
    let mut spu = Spu::new(unsafe { SpuDma::steal() });
    let (Some(b"OSFB"), Some(2), Some(sample_count), Some(effect_count)) =
        (blob.get(..4), le_u16(blob, 4), le_u16(blob, 6), le_u16(blob, 8))
    else {
        return 0;
    };
    if sample_count > MAX_SAMPLES || effect_count > MAX_EFFECTS {
        return 0;
    }
    // SAFETY: single-threaded; STATE is only touched from this module. It is written whole before it is
    // read, and a second `init` replaces the first.
    let state = unsafe {
        (*core::ptr::addr_of_mut!(STATE)).write(initial_state());
        STATE_LIVE = true;
        (*core::ptr::addr_of_mut!(STATE)).assume_init_mut()
    };
    let mut bank = Bank::new(SpuAddr::new(BANK_BASE));
    let mut landed = true;
    for i in 0..sample_count {
        let entry = HEADER + 8 * i;
        let psau = match (le_u32(blob, entry), le_u32(blob, entry + 4)) {
            (Some(off), Some(len)) => off.checked_add(len).and_then(|end| blob.get(off..end)),
            _ => None,
        };
        let Some(psau) = psau else { return 0 };
        // A sample whose upload failed is never played: the bank is left not ready.
        match bank.upload_on(&mut spu, psau) {
            Ok(sample) => state.samples[i] = sample,
            Err(_) => landed = false,
        }
    }
    let mut at = HEADER + 8 * sample_count;
    let mut voice_total = 0usize;
    for e in 0..effect_count {
        let (Some(id), Some(&count)) = (le_u16(blob, at), blob.get(at + 2)) else { return 0 };
        let count = usize::from(count);
        // The cooker checks the complete serialized row before sharing
        // a boundary voice. An ordinary effect (including older files)
        // has zero here. The shared row is present in both file records.
        let Some(&overlap) = blob.get(at + 3) else { return 0 };
        let overlap = usize::from(overlap);
        if overlap > count || overlap > voice_total { return 0; }
        voice_total -= overlap;
        if voice_total + count > MAX_VOICES {
            return 0;
        }
        state.effects[e] = Effect { id: id as u16, first: voice_total as u8, count: count as u8 };
        at += 4;
        for _ in 0..count {
            let Some(rec) = blob.get(at..at + VOICE_BYTES) else { return 0 };
            if usize::from(rec[0]) >= sample_count || rec[9] != 0 {
                return 0;
            }
            state.voices[voice_total] = crate::sfx_row::read(rec);
            voice_total += 1;
            at += VOICE_BYTES;
        }
    }
    state.effect_count = effect_count as u8;
    state.ready = effect_count > 0 && landed;
    state.bank_end = bank.next_addr().byte_offset();
    let word = le_u16(blob, 10).unwrap_or(0);
    let (first, kept, kokiri) = (word & 0xFF, (word >> 8) & 0xF, word >> 12);
    let first = if first == 0 || first > sample_count { sample_count } else { first };
    let at = |i: usize| if i < sample_count { state.samples[i].addr().byte_offset() } else { state.bank_end };
    state.enemy_first = first as u8;
    state.lair_at = at(first + kept);
    state.forest_at = at(first + kept + kokiri);
    state.forest_first = (first + kept + kokiri).min(sample_count) as u8;
    state.spu = Some(spu);
    effect_count
}

/// First SPU RAM byte after the sound-effect bank, 8-byte aligned: where the music's bank may start.
pub fn music_base() -> u32 {
    (state().map_or(BANK_BASE, |state| state.bank_end) + 7) & !7
}

/// Where Gohma's lair's bank may start (8-byte aligned): the resident enemy sounds' SPU RAM after the samples the lair's own
/// sounds play too, which it overwrites; the enemies play nothing until [`enemies_back`].
pub fn lair_base() -> u32 {
    let Some(state) = state() else { return BANK_BASE };
    state.enemy_gone = state.enemy_first;
    (state.lair_at + 7) & !7
}

/// Where Kokiri Forest's bank may start (8-byte aligned): after the enemy samples its Deku Babas play, which must be in SPU
/// RAM ([`forest_ready`]); the enemies' after them play nothing until [`enemies_back`].
pub fn forest_base() -> u32 {
    let Some(state) = state() else { return BANK_BASE };
    state.enemy_gone = state.enemy_gone.min(state.forest_first);
    (state.forest_at + 7) & !7
}

/// Whether the enemy samples Kokiri Forest keeps are in SPU RAM (not after Gohma's lair).
pub fn forest_ready() -> bool {
    state().map_or(true, |state| state.enemy_gone >= state.forest_first)
}

/// Whether the resident enemy sounds are all in SPU RAM, where the read-back starts (`music.rs` restore_enemies) and whether
/// only Kokiri Forest's bank went over them (`true`: the samples from the first one the forest overwrites on; `false`: from the
/// first one Gohma's lair overwrites on).
pub fn enemies() -> (bool, u32, bool) {
    state().map_or((true, BANK_BASE, false), |state| {
        let forest = state.enemy_gone >= state.forest_first;
        (state.enemy_gone == MAX_SAMPLES as u8, if forest { state.forest_at } else { state.lair_at }, forest)
    })
}

/// The enemy sounds are back in SPU RAM.
pub fn enemies_back() {
    if let Some(state) = state() {
        state.enemy_gone = MAX_SAMPLES as u8;
    }
}

/// Upload `bytes` (a whole number of words) of SPU-ADPCM to SPU RAM at `dest`, through the driver
/// [`init`] took over. Does nothing before `init`. `Err` when the transfer timed out.
#[optimize(size)]
#[inline(never)]
pub fn upload(dest: u32, bytes: &[u8]) -> Result<(), psx_spu::TransferTimeout> {
    let Some(state) = state() else { return Ok(()) };
    match state.spu.as_mut() {
        Some(spu) => spu.upload_adpcm(SpuAddr::new(dest), bytes),
        None => Ok(()),
    }
}

/// The source system bank allows two distinct cues to overlap. The file
/// error and the pause confirmation can each use all four player voices.
/// Put both cursor cues on world voices so the next response does not
/// steal the cursor's delayed notes (or vice versa).
const fn lane_of(id: u16) -> u8 {
    if matches!(id, 0x4839 | 0x4809 | NA_SE_SY_RUPY_COUNT) {
        return LANE_WORLD;
    }
    match (id >> 12) & 0xF {
        0 | 4 | 6 => LANE_PLAYER,
        _ => LANE_WORLD,
    }
}

/// Level of a cooked voice side (`u8`, the SPU level divided by 64).
const fn level(v: u8) -> i16 {
    ((v as i16) << 6) + 32
}

fn x_u16(t: &[u8], at: usize) -> u16 {
    psx_math::le::get_u16(t, at).unwrap_or(0)
}

/// Voice `rec` of the extension as a [`VoiceRec`], with its sample and envelope (first point, points).
#[cfg_attr(target_arch = "mips", optimize(size))]
fn ext_voice(ext: &Ext, rec: usize) -> Option<(VoiceRec, Sample, u16, u8)> {
    let t = ext.table;
    let at = usize::from(ext.voices) + rec * X_VOICE;
    let v = t.get(at..at + X_VOICE)?;
    let s = X_HEADER + usize::from(v[0]) * X_SAMPLE;
    let off = psx_math::le::get_u32(t, s)?;
    // Bit 31: one of the resident samples, where it is (Gohma's lair plays some of the enemies').
    #[cfg(not(feature = "nomusic"))]
    if off == 0x8003_ac80 && crate::music::lobby_instruments() { return None; }
    let addr = if off & 0x8000_0000 != 0 { off & 0x7FFF_FFFF } else { ext.base + off };
    let sample = Sample::resident(SpuAddr::new(addr), u32::from(x_u16(t, s + 6)), u32::from(x_u16(t, s + 4)));
    let rec = crate::sfx_row::read(v);
    Some((rec, sample, u16::from(v[10]) | u16::from(v[1] & 0xFE) << 7, v[11]))
}

/// Start voice `rec` of the effect `id` now: one of [`init`]'s voices, or at or above [`EXT_VOICE`] one of the
/// extension's, which may follow an envelope. `prio` is its priority in its lane (0 every sound's; [`AMBIENT_PRIO`] a held
/// place sound's, which any other sound may take the voice of).
#[optimize(size)]
#[inline(never)]
fn start_voice(state: &mut State, id: u16, rec: u16, prio: i16) -> Option<Handle> {
    let (v, sample, env) = if rec < EXT_VOICE {
        let v = state.voices[usize::from(rec)];
        if v.sample & !LOOPED >= state.enemy_gone {
            return None;
        }
        (v, state.samples[usize::from(v.sample & !LOOPED)], None)
    } else {
        let ext = state.ext?;
        let (v, sample, first, count) = ext_voice(&ext, usize::from(rec - EXT_VOICE))?;
        (v, sample, (count != 0).then_some((first, count)))
    };
    // A cutscene's extension: everything goes to the world lane, which has the player lane's voices on loan
    // (`LANES_LENT`).
    let lane = if state.ext.is_some_and(|ext| ext.row_count != 0) { LANE_WORLD } else { lane_of(id) };
    let sound = if v.sample & LOOPED != 0 {
        Sound::looped(SoundId(id), sample, lane)
    } else {
        Sound::one_shot(SoundId(id), sample, lane)
    }
    .with_prio(prio);
    let (mut left, mut right) = (level(v.left), level(v.right));
    if let (Some((first, _)), Some(ext)) = (env, state.ext) {
        let at = usize::from(ext.env) + usize::from(first) * X_ENV;
        if let Some(p) = ext.table.get(at..at + X_ENV).filter(|p| p[1] & 0x80 == 0) {
            (left, right) = (level(p[2]), level(p[3]));
        }
    }
    // Sequence 0, LAYER_5937. Only the first note slides from A3 to D4.
    // The special 0x81 command at tempo 120 with delay 10 and time 72
    // advances by 6213 per audio update. The first two fields average
    // bend indices [24,48,72] and [97,121,127] in frequency space.
    let rise = id == 0x4809 && v.starts == 0;
    let pitch = if rise { 1988 } else { v.pitch_q12 };
    let mut play = Play::new(left, right).with_pitch(pitch);
    let released = (v.released != 0xFFFF).then(|| (u32::from(v.released) * TICKS_HZ).div_ceil(UPDATE_HZ).max(1));
    if let Some(ticks) = released {
        // The sequencer let the voice go after `released` updates: end it then (a longer one-shot is cut as the
        // original cut it).
        play = play.with_ticks(ticks);
    }
    match state.mixer.play(&mut state.hw, &sound, play) {
        Some(handle) => {
            #[cfg(all(feature = "gatelock", feature = "forestwalk"))]
            if option_env!("OOT_ROCK_TEST").is_some() && id == NA_SE_PL_THROW {
                // SAFETY: the mixer runs on the foreground thread.
                unsafe { crate::lift::OOT_ROCK_EFFECTS[0] += 1; }
            }
            #[cfg(feature = "gatelock")]
            if rec >= EXT_VOICE {
                let pitch = state.hw.pitch_for(handle.voice(), v.pitch_q12).raw_value();
                let t = state.cue.map_or(0, |c| crate::vbl::count().wrapping_sub(c.v0));
                // SAFETY: single-threaded.
                unsafe {
                    let n = OOT_SFX_VOICE_COUNT as usize;
                    if let Some(e) = OOT_SFX_VOICE_LOG.get_mut(n) {
                        *e = [
                            (u32::from(handle.voice()) << 24) | (u32::from(v.sample & !LOOPED) << 16) | u32::from(pitch),
                            u32::from(left as u16) | (u32::from(right as u16) << 16),
                            (u32::from(id) << 16) | (t & 0xFFFF),
                        ];
                    }
                    OOT_SFX_VOICE_COUNT = OOT_SFX_VOICE_COUNT.wrapping_add(1);
                }
            }
            if let (true, Some(ticks)) = (v.sample & LOOPED != 0, released) {
                // The mixer gives a loop no deadline whatever `with_ticks` says: a looped sample would never end and
                // would keep its voice. End it when the sequencer let it go.
                state.mixer.end_in(handle, ticks);
            }
            // SAFETY: single-threaded.
            unsafe { OOT_SFX_PLAYS = OOT_SFX_PLAYS.wrapping_add(1) };
            // Asked for on every update while the counter runs: AudioSfx_ProcessRequest restarts the entry, so each layer cuts its last note.
            if id == NA_SE_SY_RUPY_COUNT {
                if let Some(last) = state.rupee_count[usize::from(rec & 1)].replace(handle) { state.mixer.end_in(last, 1); }
            }
            if rise { state.cursor_rise = Some((handle, crate::vbl::count())); }
            if id == NA_SE_SY_ATTENTION_ON {
                // Taken at its full level, which decides the voices it may have, then faded in from nothing.
                state.mixer.update(&mut state.hw, handle, 0, 0);
                state.attention = Some((handle, crate::vbl::count()));
            }
            if let Some((first, count)) = env {
                if let Some(slot) = state.env.iter_mut().find(|s| s.is_none()) {
                    *slot = Some(EnvSlot { handle, start: crate::vbl::count(), first, count });
                }
            }
            Some(handle)
        }
        None if rec >= EXT_VOICE => {
            // SAFETY: single-threaded.
            unsafe { OOT_SFX_EXT[3] = OOT_SFX_EXT[3].wrapping_add(1) };
            None
        }
        None => None,
    }
}

/// Start voices `first..first + count` of effect `id`, whose request time is the VBlank `at`: the voices with no
/// delay now, the others when their delay after `at` is over.
#[optimize(size)]
fn start_effect(state: &mut State, id: u16, first: u16, count: u8, at: u32) {
    #[cfg(feature = "gatelock")]
    note_strike(id, at);
    let mut last = MAX_PENDING;
    for k in 0..count {
        let rec = first + u16::from(k);
        let Some(starts) = voice_starts(state, rec) else { continue };
        if starts == 0 {
            let _ = start_voice(state, id, rec, 0);
            continue;
        }
        let due = at.wrapping_add((u32::from(starts) * TICKS_HZ).div_ceil(UPDATE_HZ));
        last = Pending::queue(&mut state.pending, last, due, id, rec);
    }
}

/// The extension's effect `index`: `(id, first voice, voices, repeat)`.
fn ext_effect(ext: &Ext, index: usize) -> Option<(u16, u16, u8, u16)> {
    let at = usize::from(ext.effects) + index * X_EFFECT;
    let e = ext.table.get(at..at + X_EFFECT)?;
    // A group must not wrap into the resident range.
    if u16::from(e[2]) + u16::from(e[3]) > u16::from(ext.table[8]) {
        return None;
    }
    Some((x_u16(e, 0), EXT_VOICE + u16::from(e[2]), e[3], x_u16(e, 4)))
}

/// Sounds the original asks for on every frame while they last (`Actor_PlaySfx(id - SFX_FLAG)`: Gohma's death rumble and
/// her stunned cry, the push block's slide, the floor web's vibration, Farore's flight and the Emerald's hum in the Deku Tree's ending, the blue warp's hole, the vision's fire and hooves in its creation story, the river and the big waterfall in Gerudo Valley's parts): the audio engine keeps one voice going instead of
/// starting another. Here a request within its window (VBlanks) of the sound's last strike does nothing, and the next one strikes
/// it again (the cook ends a looped voice of these after the same time, `audio_cook.rs` HELD_CAP and HELD_CAPS).
// Read through `black_box` (play): LLVM otherwise folds the lookup into a switch on the id with a 308 B jump table and 248 B more
// code in `play`, for a const, an immutable static and a never-written mutable one alike.
static HELD_SOUNDS: [(u16, u16); 13] = [(0x381C, 120), (0x381E, 120), (0x280A, 36), (0x2861, 120), (0x288B, 120), (0x286E, 120), (0x2825, 120),
    (0x28B3, 120), (0x2878, 120), (0x288C, 120), (0x288D, 120), (0x2806, 120),
    (0x2807, 120)];
/// The held sounds struck last: `(id, VBlank)`.
static mut HELD_AT: [(u16, u32); 2] = [(0, 0); 2];

/// Play the sound the original knows as `id` (its `NA_SE_*` number). A busy lane follows the mixer's
/// `Smart` policy: a free voice, else one that is finishing, else the least important sound, else the
/// new sound is dropped. An id the table does not hold plays nothing and is counted.
#[inline(never)]
pub fn play_id(id: u16) {
    // SAFETY: single-threaded.
    unsafe { OOT_SFX_LAST_ID = u32::from(id) };
    if !play(id) {
        // SAFETY: single-threaded.
        unsafe { OOT_SFX_UNKNOWN = OOT_SFX_UNKNOWN.wrapping_add(1) };
    }
}

/// [`play_id`] for a sound only some areas' banks carry (Link's movement sounds, the file select's): where none holds it,
/// nothing plays, nothing is counted and [`OOT_SFX_LAST_ID`] keeps the last sound that did.
#[inline(never)]
pub fn play_if_held(id: u16) {
    if play(id) {
        // SAFETY: single-threaded.
        unsafe { OOT_SFX_LAST_ID = u32::from(id) };
        #[cfg(feature = "routecheck")]
        if id == 0x181F || id == 0x1826 {
            // SAFETY: single-threaded.
            unsafe { OOT_SHIELD_CUES[usize::from(id == 0x1826)] += 1 };
        }
    }
}

/// A sound an actor asks for at a place on every frame (`Actor_PlaySfx` with a looped sample: En_River_Sound's waterfall):
/// the audio engine keeps its voices going and sets their volume and pan from where the place is (Audio_SetSfxProperties,
/// Audio_ComputeSfxVolume, Audio_ComputeSfxPanSigned). Every voice of the effect is held (the waterfall's two loops), each at
/// its cooked levels scaled. A sound no longer asked for ends after its grace ([`held_grace`]): the engine drops an entry
/// nobody refreshes. Two at once: the new game's flight holds Navi's loop and, over the village, the waterfall.
#[derive(Clone, Copy)]
struct HeldPlace {
    id: u16,
    /// The effect's voice records (`EXT_VOICE` and above for the extension's) and how many are held.
    first: u16,
    count: u8,
    /// Each voice once started: its handle, its cooked levels and pitch.
    voices: [Option<(Handle, i16, i16, u16)>; HELD_AT_VOICES],
    /// Voices started so far (a voice with a delay starts on the first request after it).
    started: u8,
    /// VBlank of the strike and of the last request.
    struck: u32,
    at: u32,
    /// The frequency scale last set (Q12).
    freq: u16,
}
const HELD_AT_SLOTS: usize = 2;
/// Voices of one held place sound followed (the waterfall has two).
const HELD_AT_VOICES: usize = 3;
static mut HELD_AT_POS: [Option<HeldPlace>; HELD_AT_SLOTS] = [None; HELD_AT_SLOTS];
/// The shortest grace, in VBlanks: a few frames at full speed.
const HELD_AT_GRACE: u32 = 8;
/// A gap between two requests longer than this (VBlanks) is a stall or a sound let go, not a frame: it is not measured.
const HELD_AT_GAP_MAX: u32 = 60;
/// The longest gap between two requests of a held place sound lately, in VBlanks: the frame time, measured on the requests
/// themselves (each held sound is asked for once a drawn frame). It falls by an eighth a request, so one long frame is
/// covered for a while after. Before any gap is known it is the flight's slowest frames.
static mut HELD_AT_GAP: u32 = 20;
/// VBlank of the last request of any held place sound ([`HELD_AT_GAP`]).
static mut HELD_AT_LAST: u32 = 0;
/// Receipt for the journeys: the held place sound's id, its gain (Q8) and its first voice's last left and right levels
/// (`left << 16 | right`).
#[no_mangle]
pub static mut OOT_SFX_HELD_AT: [u32; 3] = [0; 3];

/// VBlanks a held place sound lasts after its last request: half as long again as the frame time ([`HELD_AT_GAP`]), at
/// least [`HELD_AT_GRACE`]. A slow game draws a frame in more than a fixed grace, and the loop would end and start again
/// between two requests.
fn held_grace() -> u32 {
    // SAFETY: single-threaded.
    let gap = unsafe { HELD_AT_GAP };
    (gap + gap / 2 + 1).max(HELD_AT_GRACE)
}

/// Hold the looped sound `id` this frame at `gain_q8` (256 full) and `pan` (0 left, 64 centre, 127 right): started on the
/// first request, its levels set on every one. Silent where no table holds it (another area's bank).
/// The same held sound may come from several independent owner images.
/// Keep one implementation resident so the owners never need each other's code.
#[inline(always)]
pub fn hold_at(id: u16, gain_q8: i32, pan: i32) {
    hold_with(id, gain_q8, pan, 4096, AMBIENT_PRIO);
}

/// The lane priority of a place's ambience ([`hold_at`]: a river, a waterfall): any other sound may take its voices (the
/// nightmare's rain and thunder fill the lanes), and it starts again when a voice is free.
const AMBIENT_PRIO: i16 = 1;

/// How many 180 Hz updates after its request voice `rec` starts: one byte for [`init`]'s voices, the row's full 16 bits for
/// the extension's (a cutscene's voice may start after 255).
#[inline(always)]
fn voice_starts(state: &State, rec: u16) -> Option<u16> {
    if rec < EXT_VOICE {
        state.voices.get(usize::from(rec)).map(|v| u16::from(v.starts))
    } else {
        let ext = state.ext?;
        let at = usize::from(ext.voices) + usize::from(rec - EXT_VOICE) * X_VOICE;
        ext.table.get(at..at + X_VOICE).map(crate::sfx_row::starts)
    }
}

/// The voice record `rec` of [`init`]'s table, or at or above [`EXT_VOICE`] of the extension's.
#[inline(always)] // only `hold_with` calls it
fn voice_rec(state: &State, rec: u16) -> Option<VoiceRec> {
    if rec < EXT_VOICE {
        state.voices.get(usize::from(rec)).copied()
    } else {
        state.ext.and_then(|ext| ext_voice(&ext, usize::from(rec - EXT_VOICE))).map(|v| v.0)
    }
}

/// [`hold_at`] at a frequency scale `freq_q12` (4096 the cooked pitch) set on every request: `Audio_PlaySfxGeneral`'s `freqScale`,
/// as ObjectKankyo_Fairies holds Navi's flight (func_800F436C); at every sound's priority.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")] // the Prologue image (Navi's flight) is its one caller
pub fn hold_pitched(id: u16, gain_q8: i32, pan: i32, freq_q12: i32) {
    hold_with(id, gain_q8, pan, freq_q12, 0);
}

/// Free play's ocarina voice (`scene_actors::ocarina`), in the Ocarina image. `voice` is the cooked file
/// (`tools/oot-extract/src/audio_cook.rs` cook_ocarina_voice: `u32 table bytes`, a one-effect OSFX table), whose
/// ADPCM the Ocarina image read to `at`. With `note` (a frequency scale, 4096 the cooked pitch, `OCARINA_PITCH_C4`) the voice
/// sounds at that pitch: started when none is (`Audio_PlaySfxGeneral(NA_SE_OC_OCARINA)` on a new note), its pitch set on every
/// call. With `None` it is let go (`Audio_StopSfxById`). `held` keeps the mixer's handle between calls. Returns the SPU pitch of
/// the voice sounding (0: none).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn ocarina_voice(voice: &'static [u8], at: u32, held: &mut Option<u16>, note: Option<i32>) -> u16 {
    let Some(state) = state() else { return 0 };
    if !state.ready {
        return 0;
    }
    let live = held.map(Handle::from_raw).filter(|h| state.mixer.is_alive(*h));
    let Some(freq) = note else {
        if let Some(h) = live {
            state.mixer.end_in(h, 1);
        }
        *held = None;
        return 0;
    };
    let n = le_u32(voice, 0).unwrap_or(0);
    let Some(t) = voice.get(4..4 + n) else { return 0 };
    // The one sample (offset 0 of its ADPCM) and the effect's one voice, the table's last record.
    let Some(v) = t.get(n.saturating_sub(X_VOICE)..) else { return 0 };
    let pitch = ((u32::from(x_u16(v, 2)) * freq.clamp(1, 0x4000) as u32) >> 12).clamp(1, 0x3FFF) as u16;
    let h = match live {
        Some(h) => Some(h),
        None => {
            // Started as an extension's voice (the resident `start_voice`, so the mixer's start stays one copy): the voice's table
            // stands in for the area's sounds for that call only.
            const VOICES: usize = X_HEADER + X_SAMPLE + X_EFFECT;
            let ext = Ext { table: t, base: at, effects: (X_HEADER + X_SAMPLE) as u16, voices: VOICES as u16, env: (VOICES + X_VOICE) as u16, rows: (VOICES + X_VOICE) as u16, effect_count: 1, row_count: 0 };
            let area = state.ext.replace(ext);
            let h = start_voice(state, 0x5800, EXT_VOICE, 0);
            state.ext = area;
            *held = h.map(|h| h.raw());
            h
        }
    };
    // SAFETY: single-threaded.
    unsafe { OOT_SFX_HELD_AT = [0x5800, freq as u32, u32::from(pitch)] };
    match h {
        Some(h) => {
            state.mixer.set_pitch(&mut state.hw, h, pitch);
            pitch
        }
        None => 0,
    }
}

/// Free play over Kokiri Forest or Hyrule Field play sounds (`scene_actors::ocarina`): with `on`, mute every effect of the armed extension one of
/// whose voices reads its own ADPCM within the `bytes` starting at `OCARINA_AT` and return the extension's ADPCM start; without,
/// unmute them all. A muted effect's id has bit 15 set (no sound id does), so no request finds it while its samples are away; the
/// table is the pack slot's copy in main RAM (`music.rs` load_bank). In the Ocarina image.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn ocarina_mute_area(bytes: u32, on: bool) -> Option<u32> {
    let ext = state()?.ext?;
    let t = ext.table;
    for i in 0..usize::from(ext.effect_count) {
        let at = usize::from(ext.effects) + i * X_EFFECT;
        let Some(e) = t.get(at..at + X_EFFECT) else { break };
        let over = (0..e[3]).any(|k| {
            let v = usize::from(ext.voices) + usize::from(e[2].wrapping_add(k)) * X_VOICE;
            let s = t.get(v).map_or(usize::MAX, |&s| X_HEADER + usize::from(s) * X_SAMPLE);
            le_u32(t, s).is_some_and(|off| {
                off < OCARINA_AT + bytes as usize &&
                    off + (usize::from(x_u16(t, s + 4)) + 1) * 16 > OCARINA_AT
            })
        });
        let hi = if on { e[1] | (u8::from(over) << 7) } else { e[1] & 0x7F };
        // SAFETY: the table is the pack slot (a static buffer in main RAM) that only the bank and set loads write; single-threaded.
        unsafe { (t.as_ptr() as *mut u8).add(at + 1).write_volatile(hi) };
    }
    Some(ext.base)
}

/// SPU RAM free after everything the area brought, from `from` (the music bank's end, `music::ocarina_room`): after the area's
/// own sounds when they are armed. In the Ocarina image.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn free_after_area(from: u32) -> u32 {
    let Some(state) = state() else { return SPU_RAM_END };
    state.ext.map_or(from, |e| from.max(e.base + le_u32(e.table, 12).unwrap_or(0) as u32))
}

/// Shared by the nightmare, flight, river and room updates. Frequency and priority
/// vary for Navi's flight. The streams share the same held slots in every phase.
#[inline(never)]
#[optimize(size)]
fn hold_with(id: u16, gain_q8: i32, pan: i32, freq_q12: i32, prio: i16) {
    let Some(state) = state() else { return };
    if !state.ready {
        return;
    }
    let now = crate::vbl::count();
    // SAFETY: single-threaded.
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(HELD_AT_POS) };
    // The slot holding `id`, else a free one, else the first.
    let mut slot = usize::MAX;
    let mut i = 0;
    while i < slots.len() {
        if slots[i].is_some_and(|h| h.id == id) {
            slot = i;
            break;
        }
        i += 1;
    }
    if slot == usize::MAX {
        i = 0;
        while i < slots.len() {
            if slots[i].is_none() {
                slot = i;
                break;
            }
            i += 1;
        }
    }
    let slot = if slot == usize::MAX { 0 } else { slot };
    let held = &mut slots[slot];
    if let Some(old) = held.filter(|h| h.id != id) {
        for (handle, ..) in old.voices.iter().flatten() {
            state.mixer.end_in(*handle, 1);
        }
        *held = None;
    }
    // The frame time, from the time since the last request of any held sound (each is asked for once a drawn frame; a
    // second request in the same VBlank measures nothing). Measured whether or not this sound is still held: a sound that
    // ran out of grace on a long frame must still lengthen the grace, or it would end and start again on every frame.
    // SAFETY: single-threaded.
    unsafe {
        let gap = now.wrapping_sub(HELD_AT_LAST);
        if gap != 0 && gap <= HELD_AT_GAP_MAX {
            HELD_AT_GAP = gap.max(HELD_AT_GAP - HELD_AT_GAP / 8);
        }
        HELD_AT_LAST = now;
    }
    let live = held.filter(#[inline(always)] |h| {
        let mut alive = false;
        for v in h.voices.iter() {
            if let Some(v) = v {
                if state.mixer.is_alive(v.0) {
                    alive = true;
                    break;
                }
            }
        }
        alive
    });
    let mut h = match live {
        Some(h) => h,
        None => {
            // A new strike: the effect's voices.
            let effects = &state.effects[..usize::from(state.effect_count)];
            let mut found = None;
            let mut i = 0;
            while i < effects.len() {
                if effects[i].id == id {
                    found = Some((u16::from(effects[i].first), effects[i].count));
                    break;
                }
                i += 1;
            }
            if found.is_none() {
                if let Some(ext) = state.ext {
                    let mut i = 0;
                    while i < usize::from(ext.effect_count) {
                        if let Some(e) = ext_effect(&ext, i).filter(|e| e.0 == id) {
                            found = Some((e.1, e.2));
                            break;
                        }
                        i += 1;
                    }
                }
            }
            let Some((first, count)) = found else { return };
            #[cfg(feature = "gatelock")]
            note_strike(id, now);
            HeldPlace { id, first, count: count.min(HELD_AT_VOICES as u8), voices: [None; HELD_AT_VOICES], started: 0, struck: now, at: now, freq: 0 }
        }
    };
    // Start the voices whose delay after the strike is over.
    for k in 0..usize::from(h.count) {
        if h.started & (1 << k) != 0 {
            continue;
        }
        let rec = h.first + k as u16;
        let Some(v) = voice_rec(state, rec) else { continue };
        if now.wrapping_sub(h.struck) < (u32::from(voice_starts(state, rec).unwrap_or(0)) * TICKS_HZ).div_ceil(UPDATE_HZ) {
            continue;
        }
        h.started |= 1 << k;
        h.voices[k] = start_voice(state, id, rec, prio).map(|handle| (handle, level(v.left), level(v.right), v.pitch_q12));
        h.freq = 0;
    }
    let freq = freq_q12.clamp(1, 0x4000) as u16;
    let (wl, wr) = if crate::brightness::sound_mode() == 1 {
        (127, 127)
    } else {
        let pan = pan.clamp(0, 127);
        (2 * (127 - pan), 2 * pan)
    };
    let side = #[inline(always)] |base: i16, weight: i32| ((i32::from(base) * gain_q8.clamp(0, 256) >> 8) * weight.min(127) / 127) as i16;
    let mut receipt = None;
    for (handle, left, right, pitch) in h.voices.iter().flatten().copied() {
        if freq != h.freq {
            let scaled = ((u32::from(pitch) * u32::from(freq)) >> 12).clamp(1, 0x3FFF) as u16;
            state.mixer.set_pitch(&mut state.hw, handle, scaled);
        }
        let (l, r) = (side(left, wl), side(right, wr));
        state.mixer.update(&mut state.hw, handle, l, r);
        receipt.get_or_insert((l, r));
    }
    h.freq = freq;
    h.at = now;
    *held = Some(h);
    let (l, r) = receipt.unwrap_or((0, 0));
    // SAFETY: single-threaded.
    unsafe { OOT_SFX_HELD_AT = [u32::from(id), gain_q8 as u32, (u32::from(l as u16) << 16) | u32::from(r as u16)] };
}

/// End each held place sound once nothing has asked for it for its grace ([`hold_at`]).
#[inline(always)]
fn held_at_tick(state: &mut State, now: u32) {
    let grace = held_grace();
    for slot in 0..HELD_AT_SLOTS {
        // SAFETY: single-threaded.
        let held = unsafe { &mut (*core::ptr::addr_of_mut!(HELD_AT_POS))[slot] };
        if let Some(h) = *held {
            if now.wrapping_sub(h.at) > grace {
                for (handle, ..) in h.voices.iter().flatten() {
                    state.mixer.end_in(*handle, 1);
                }
                *held = None;
            }
        }
    }
}

/// [`play_id`] struck at the VBlank `at`, a little ahead (the Deku Tree's timer): every voice of the effect starts at least an update after
/// its strike, so none starts early.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")] // the Room image is its one caller
pub fn play_at(id: u16, at: u32) {
    let Some(state) = state() else { return };
    if let Some((first, count)) = area_effect(state, id) {
        start_effect(state, id, first, count, at);
    }
}

/// The area's effect `id`: its first voice and how many.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")]
fn area_effect(state: &State, id: u16) -> Option<(u16, u8)> {
    let ext = state.ext?;
    let mut index = 0;
    while index < usize::from(ext.effect_count) {
        if let Some((eid, first, count, _)) = ext_effect(&ext, index) {
            if eid == id {
                return Some((first, count));
            }
        }
        index += 1;
    }
    None
}

/// A looped sound of the area's an actor asks for on every update while it lasts, at its own level (`Actor_PlaySfx_FlaggedCentered2`: the
/// Deku Tree's water and rising platforms). It shares [`hold_at`]'s slots, so it ends after the same grace once nothing asks for it: the
/// actor has stopped, the game is paused or the room is gone.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")] // the Room image is its one caller
pub fn sustain(id: u16) {
    let Some(state) = state() else { return };
    let now = crate::vbl::count();
    // SAFETY: single-threaded.
    let slots = unsafe {
        let gap = now.wrapping_sub(HELD_AT_LAST);
        if gap != 0 && gap <= HELD_AT_GAP_MAX {
            HELD_AT_GAP = gap.max(HELD_AT_GAP - HELD_AT_GAP / 8);
        }
        HELD_AT_LAST = now;
        &mut *core::ptr::addr_of_mut!(HELD_AT_POS)
    };
    let mut free = None;
    for slot in slots.iter_mut() {
        match slot {
            Some(h) if h.id == id => {
                h.at = now;
                return;
            }
            None => free = Some(slot),
            _ => {}
        }
    }
    let (Some(slot), Some((first, count))) = (free, area_effect(state, id)) else { return };
    #[cfg(feature = "gatelock")]
    note_strike(id, now);
    let mut h = HeldPlace { id, first, count, voices: [None; HELD_AT_VOICES], started: 0, struck: now, at: now, freq: 0 };
    for (k, voice) in h.voices.iter_mut().enumerate().take(usize::from(count)) {
        *voice = start_voice(state, id, first + k as u16, 0).map(|handle| (handle, 0, 0, 0));
    }
    *slot = Some(h);
}

/// Play `id`; false when the bank is armed and no table holds it.
fn play(id: u16) -> bool {
    let Some(state) = state() else { return true };
    if !state.ready {
        return true;
    }
    let now = crate::vbl::count();
    let resident = limits::resident_id(id);
    let found = state.effects[..usize::from(state.effect_count)].iter().position(|e| e.id == resident);
    let held_sound = core::hint::black_box(&HELD_SOUNDS).iter().find(|&&(h, _)| h == id);
    // A held sound (every one is a cutscene's or an area's own) while no cutscene set is in (the area's bank changed and its set is
    // still to be read: the first frames of the ending's Part7) strikes nothing, is not held and is not counted: the next request
    // strikes it.
    if found.is_none() && state.ext.is_none() && held_sound.is_some() {
        return true;
    }
    if let Some(window) = held_sound.map(|&(_, w)| u32::from(w)) {
        // SAFETY: single-threaded.
        let held = unsafe { &mut *core::ptr::addr_of_mut!(HELD_AT) };
        if held.iter().any(|&(h, at)| h == id && now.wrapping_sub(at) < window) {
            return true;
        }
        let slot = held.iter().position(|&(h, _)| h == id).unwrap_or(usize::from(held[0].1 > held[1].1));
        held[slot] = (id, now);
    }
    if let Some(index) = found {
        let effect = state.effects[index];
        start_effect(state, id, u16::from(effect.first), effect.count, now);
        return true;
    }
    if let Some(ext) = state.ext {
        for index in 0..usize::from(ext.effect_count) {
            if let Some((eid, first, count, _)) = ext_effect(&ext, index) {
                if eid == id {
                    start_effect(state, id, first, count, now);
                    return true;
                }
            }
        }
    }
    false
}

/// Advance the mixer clock to the current VBlank, start the voices whose delay is over, play the cue rows that
/// are due and move the envelopes on. Cheap when nothing is playing; called from the frame-wait spin so a
/// one-shot is released on time whatever the frame rate.
#[inline(never)]
#[optimize(size)]
pub fn tick() {
    let Some(state) = state() else { return };
    if !state.ready {
        return;
    }
    let now = crate::vbl::count();
    #[cfg(feature = "tickgap")]
    // SAFETY: single-threaded.
    unsafe {
        let gap = now.wrapping_sub(OOT_SFX_TICK_GAP[0]);
        OOT_SFX_TICK_GAP[0] = now;
        OOT_SFX_TICK_GAP[1] += u32::from(gap > 3);
        OOT_SFX_TICK_GAP[2] += u32::from(gap > 6);
    }
    // Mixer deadlines are relative to the last tick. Set the clock before
    // starting delayed voices or they lose the elapsed field(s) at key-on.
    state.mixer.tick(&mut state.hw, now);
    if state.cue.is_some() {
        cue_tick(state, now);
    }
    for i in 0..MAX_PENDING {
        if let Some(p) = state.pending[i].take_due(now) {
            for offset in 0..p.count() {
                let _ = start_voice(state, p.id, p.rec() + u16::from(offset), 0);
            }
        }
    }
    if let Some((voice, start)) = state.cursor_rise {
        let age = now.wrapping_sub(start);
        if age != 0 {
            // set_pitch checks the handle generation if this channel was stolen.
            let pitch = if age == 1 { 2332 } else { 2406 };
            if !state.mixer.set_pitch(&mut state.hw, voice, pitch) || age >= 2 {
                state.cursor_rise = None;
            }
        }
    }
    if let Some((voice, start)) = state.attention {
        let (left, right, pitch) = attention_at(now.wrapping_sub(start));
        // The last step is written until the voice ends.
        if !state.mixer.update(&mut state.hw, voice, left, right) || !state.mixer.set_pitch(&mut state.hw, voice, pitch) {
            state.attention = None;
        }
    }
    held_at_tick(state, now);
    #[cfg(all(feature = "gatelock", feature = "forestwalk"))]
    if option_env!("OOT_ROCK_TEST").is_some() {
        // SAFETY: this foreground tick is the only writer of the channel mask.
        unsafe { crate::lift::OOT_ROCK_EFFECTS[2] = state.mixer.playing(); }
    }
    // Only banks with envelope points need a pitch or level update.
    if state.ext.is_some_and(|ext| ext.rows != ext.env) {
        env_tick(state, now);
    }
}

/// `NA_SE_SY_ATTENTION_ON` (CHAN_598D) `age` VBlanks in: left, right and pitch. ENVELOPE_6688 fades it in over 30 updates, and the
/// portamento bends A3 up to A5 along gPitchBendFrequencyScale in 79; this square curve stays within 1 % of the sequencer's steps.
fn attention_at(age: u32) -> (i16, i16, u16) {
    let n = age.min(27) as i32;
    let fade = n.min(10);
    ((fade * 860) as i16, (fade * 870) as i16, (1750 + ((n * (1046 + 21 * n)) >> 3)).min(7000) as u16)
}

/// `Camera_RequestModeImpl`'s sound, once a game frame. `mode`: 0 a view without one, 1 a Z view (Z_PARALLEL, a Z target, Z_LEDGE_HANG,
/// PUSH_PULL) or CHARGE, 2 TALK. A view is heard as it is taken, but not from a mode 1 view. `heard`: this mode asks for
/// NA_SE_SY_ATTENTION_ON, not NA_SE_SY_ATTENTION_URGENCY (a hostile target, a dungeon room: its sample has no sound RAM) or nothing.
#[optimize(size)]
#[inline(never)]
pub fn camera_mode(mode: u8, heard: bool) {
    static mut LAST: u8 = 0;
    // SAFETY: single-threaded.
    let last = unsafe { core::ptr::replace(core::ptr::addr_of_mut!(LAST), mode) };
    if heard && mode != 0 && last != 1 && last != mode {
        play_id(NA_SE_SY_ATTENTION_ON);
    }
}

/// Play the cue rows whose frame the cutscene clock has reached, and strike the held ones again.
#[optimize(size)]
#[inline(never)]
fn cue_tick(state: &mut State, now: u32) {
    let (Some(mut cue), Some(ext)) = (state.cue, state.ext) else { return };
    let elapsed = now.wrapping_sub(cue.v0);
    // 180 Hz updates since frame 0, x16.
    let now_q4 = elapsed * 3 * 16;
    while cue.next < ext.row_count {
        let at = usize::from(ext.rows) + usize::from(cue.next) * X_ROW;
        let Some(row) = ext.table.get(at..at + X_ROW) else { break };
        let (frame, id, until) = (x_u16(row, 0), x_u16(row, 2), x_u16(row, 4));
        if u32::from(frame) * 3 > elapsed {
            break;
        }
        let index = (0..usize::from(ext.effect_count)).find(|&i| ext_effect(&ext, i).is_some_and(|e| e.0 == id));
        if let Some((_, first, count, repeat)) = index.and_then(|i| ext_effect(&ext, i)) {
            start_effect(state, id, first, count, cue.v0.wrapping_add(u32::from(frame) * 3));
            if until != 0 && repeat != 0 {
                if let Some(slot) = cue.held.iter_mut().find(|h| h.is_none()) {
                    *slot = Some(Held {
                        effect: index.unwrap_or(0) as u8,
                        due_q4: u32::from(frame) * 9 * 16 + u32::from(repeat),
                        period_q4: repeat,
                        until: u32::from(until) * 9,
                    });
                }
            }
        }
        // SAFETY: single-threaded.
        unsafe {
            OOT_SFX_CUE[0] = OOT_SFX_CUE[0].wrapping_add(1);
            OOT_SFX_CUE[1] = u32::from(cue.next);
            OOT_SFX_CUE[2] = u32::from(frame);
            OOT_SFX_CUE[3] = elapsed;
            #[cfg(feature = "gatelock")]
            if let Some(log) = OOT_SFX_CUE_LOG.get_mut(usize::from(cue.next)) {
                *log = (u32::from(frame) << 16) | (elapsed & 0xFFFF);
            }
        }
        cue.next += 1;
    }
    for h in 0..MAX_HELD {
        let Some(mut held) = cue.held[h] else { continue };
        if held.due_q4 <= now_q4 {
            if held.due_q4 >= held.until * 16 {
                cue.held[h] = None;
                continue;
            }
            // A strike more than a period late (a long frame) is skipped, not played in a burst.
            while held.due_q4 + u32::from(held.period_q4) <= now_q4 {
                held.due_q4 += u32::from(held.period_q4);
            }
            if let Some((id, first, count, _)) = ext_effect(&ext, usize::from(held.effect)) {
                start_effect(state, id, first, count, cue.v0.wrapping_add(held.due_q4 / 48));
                // SAFETY: single-threaded.
                unsafe { OOT_SFX_CUE[4] = OOT_SFX_CUE[4].wrapping_add(1) };
            }
            held.due_q4 += u32::from(held.period_q4);
            cue.held[h] = Some(held);
        }
    }
    state.cue = Some(cue);
}

/// Move each enveloped voice to its level and its pitch now (straight lines between the cooked points; the last point holds).
#[optimize(size)]
#[inline(never)]
fn env_tick(state: &mut State, now: u32) {
    let Some(ext) = state.ext else { return };
    for i in 0..MAX_ENV {
        let Some(slot) = state.env[i] else { continue };
        if !state.mixer.is_alive(slot.handle) {
            state.env[i] = None;
            continue;
        }
        let t = now.wrapping_sub(slot.start) * 3;
        // The voice's level points, then its pitch points ([`X_PITCH`]).
        for kind in [0, X_PITCH] {
            let mut from: Option<(u32, i32, i32)> = None;
            let mut value = None;
            for k in 0..slot.count {
                let at = usize::from(ext.env) + usize::from(slot.first + u16::from(k)) * X_ENV;
                let Some(p) = ext.table.get(at..at + X_ENV) else { break };
                let when = x_u16(p, 0);
                if when & X_PITCH != kind {
                    continue;
                }
                let when = u32::from(when & !X_PITCH);
                let (a, b) = if kind == 0 { (i32::from(level(p[2])), i32::from(level(p[3]))) } else { (i32::from(x_u16(p, 2)), 0) };
                match from {
                    Some((t0, a0, b0)) if when > t => {
                        let f = (((t - t0) << 8) / (when - t0)) as i32;
                        value = Some((a0 + (((a - a0) * f) >> 8), b0 + (((b - b0) * f) >> 8)));
                        break;
                    }
                    _ => {
                        from = Some((when, a, b));
                        value = Some((a, b));
                    }
                }
            }
            let Some((a, b)) = value else { continue };
            if kind == 0 {
                state.mixer.update(&mut state.hw, slot.handle, a as i16, b as i16);
            } else {
                state.mixer.set_pitch(&mut state.hw, slot.handle, a as u16);
            }
        }
    }
}

/// Add the sounds of an OSFX `table` (see the module notes) whose ADPCM is at SPU RAM `base`. The table must stay
/// where it is until [`drop_extension`]. Replaces an earlier extension; returns the effects armed (0 when the
/// table is malformed or its samples would not fit in SPU RAM).
#[optimize(size)]
#[inline(never)]
pub fn extend(table: &'static [u8], base: u32) -> usize {
    drop_extension();
    let Some(state) = state() else { return 0 };
    if table.len() < X_HEADER { return 0; }
    let (Some(b"OSFX"), Some(version @ 1..=2)) = (table.get(..4), psx_math::le::get_u16(table, 4)) else { return 0 };
    // Version 2: byte 11 is the high byte of the points.
    let points = usize::from(table[9]) | if version == 2 { usize::from(table[11]) << 8 } else { 0 };
    let (samples, effects, voices, rows) = (usize::from(table[6]), usize::from(table[7]), usize::from(table[8]), usize::from(table[10]));
    let adpcm = psx_math::le::get_u32(table, 12).unwrap_or(u32::MAX);
    let effects_at = X_HEADER + samples * X_SAMPLE;
    let voices_at = effects_at + effects * X_EFFECT;
    let env_at = voices_at + voices * X_VOICE;
    let rows_at = env_at + points * X_ENV;
    if rows_at + rows * X_ROW > table.len() || voices > limits::AREA_VOICES || base.saturating_add(adpcm) > SPU_RAM_END {
        return 0;
    }
    // A cutscene's sounds (cue rows) take the player lane's voices; an area's own sounds (the forest's) play beside
    // Link's, on the lanes as `init` split them.
    let lent = rows != 0;
    set_lanes(state, if lent { LANES_LENT } else { LANES });
    // SAFETY: single-threaded.
    unsafe { OOT_SFX_EXT = [effects as u32 * u32::from(lent), base, base + adpcm, 0] };
    state.ext = Some(Ext {
        table,
        base,
        effects: effects_at as u16,
        voices: voices_at as u16,
        env: env_at as u16,
        rows: rows_at as u16,
        effect_count: effects as u8,
        row_count: rows as u8,
    });
    effects
}

/// Forget the extension (its SPU RAM is about to be reused): its voices stop and the lanes are split as [`init`]
/// split them.
#[optimize(size)]
pub fn drop_extension() {
    let Some(state) = state() else { return };
    if state.ext.take().is_none() {
        return;
    }
    state.cue = None;
    state.env = [None; MAX_ENV];
    state.pending = [Pending::EMPTY; MAX_PENDING];
    // The held place sound's sample goes with the bank (set_lanes silences its voice).
    // SAFETY: single-threaded.
    unsafe { HELD_AT_POS = [None; HELD_AT_SLOTS] };
    set_lanes(state, LANES);
    // SAFETY: single-threaded.
    unsafe { OOT_SFX_EXT[0] = 0 };
}

/// Silence everything and split the voices into `lanes` (the mixer is rebuilt: its lanes are fixed at construction).
#[optimize(size)]
#[inline(never)]
fn set_lanes(state: &mut State, lanes: [Lane; 2]) {
    state.mixer.stop_all(&mut state.hw);
    state.mixer = Mixer::new(lanes, TICKS_HZ);
}

/// The cutscene whose cue rows the extension holds is at its frame `frame` now (three VBlanks a frame).
pub fn cue_begin(frame: u32) {
    let Some(state) = state() else { return };
    if state.ext.is_some() {
        state.cue = Some(Cue { v0: crate::vbl::count().wrapping_sub(frame * 3), next: 0, held: [None; MAX_HELD] });
    }
}

/// The cutscene is over: its cue rows stop and the extension's sounds are silenced.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.text")] // run_nightmare (the Nightmare image) is its one caller
pub fn cue_end() {
    let Some(state) = state() else { return };
    if state.cue.take().is_some() {
        state.pending = [Pending::EMPTY; MAX_PENDING];
        state.env = [None; MAX_ENV];
        state.mixer.stop_all(&mut state.hw);
    }
}

/// Number of effects armed (0 before a successful [`init`]).
pub fn count() -> usize {
    state().map_or(0, |state| usize::from(state.effect_count))
}
