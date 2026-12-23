//! The nightmare's sound effects (Hyrule Field, cutscene layer 4): what the original plays over the
//! `OPENING_GANON` fanfare, cooked for the nightmare's music bank.
//!
//! Two sources play them on the cartridge:
//!
//! * the effects sequence (`GENERAL_SFX`, sequence 0), by sound id: the cut sting `NA_SE_SY_DEMO_CUT` and
//!   the horses (`z_en_viewer.c`). The SDK's effects probe (`psx_seq_cook::sfx`) runs those scripts.
//! * the nature ambience (`NA_BGM_NATURE_AMBIENCE`, sequence 1) on the main music player: layer 4's
//!   `SOUND_SETTINGS` names nature ambience 2 (`NATURE_ID_KAKARIKO_REGION`) and sequence 0x7F (play the
//!   ambience), and the cutscene's `MISC` commands switch its rain channel on (`CS_MISC_RAIN`) and strike its
//!   lightning channel (`CS_MISC_LIGHTNING`, `z_demo.c` and `Environment_UpdateLightning` in `z_kankyo.c`).
//!   The fanfare plays on the fanfare player (`SEQ_FLAG_FANFARE_GANON`), so the ambience keeps running under
//!   it. No sound id names these channels, so [`NatureProbe`] runs sequence 1 on the host the way
//!   `Audio_PlayNatureAmbienceSequence` and `Audio_SetNatureAmbienceChannelIO` (`general.c`) drive it and
//!   records what its channels play.
//!
//! Everything is cooked by the SDK's cook (`cook_songs` and `cook_effects`), at the cartridge's own rate;
//! this file only chooses the sounds and runs the sequences to see what they play.

use psx_seq::format::Bank;
use psx_seq::Sequencer;
use psx_seq_cook::cook::{cook_songs, Options};
use psx_seq_cook::n64::AudioData;
use psx_sfx::hw::Hw;
use psx_sfx::Sample;
use std::collections::BTreeMap;

/// `NA_BGM_NATURE_AMBIENCE`.
const NATURE_SEQ: usize = 1;
/// Updates the probes run before the first request, for the sequence to set its channels up.
const WARM_UP: u32 = 40;
/// Where the probe's bank is said to sit in SPU RAM (only identifies samples).
const PROBE_BASE: u32 = 0x1010;

/// One voice the sequencer keyed on, as a probe saw it.
#[derive(Clone, Debug)]
pub struct Rec {
    pub voice: u8,
    /// Offset of the sample in the probe bank's ADPCM.
    pub adpcm_off: u32,
    /// Update the voice was keyed on (from the request).
    pub start: u32,
    /// Pitch multiplier at key-on (q12 of the cooked rate).
    pub pitch: u16,
    /// Update the sequencer let it go, if it did within the time followed.
    pub released: Option<u32>,
    /// Highest level written on each side while it sounded.
    pub left: i16,
    pub right: i16,
    /// Every level written while it sounded: `(update, left, right)` (the envelope as the sequencer ran it).
    pub levels: Vec<(u32, i16, i16)>,
    /// Every pitch written while it sounded (a portamento, a vibrato): `(update, pitch)`.
    pub pitches: Vec<(u32, u16)>,
}

/// An [`Hw`] that follows each voice from key-on to key-off.
#[derive(Default)]
struct Log {
    now: u32,
    configured: BTreeMap<u8, (u32, u16)>,
    levels: BTreeMap<u8, (i16, i16)>,
    recs: Vec<Rec>,
}

impl Log {
    fn live(&mut self, voice: u8) -> Option<&mut Rec> {
        self.recs.iter_mut().rev().find(|r| r.voice == voice && r.released.is_none())
    }
}

impl Hw for Log {
    fn configure(&mut self, voice: u8, sample: &Sample, _looped: bool, pitch_q12: u16) {
        self.configured.insert(voice, (sample.addr().byte_offset() - PROBE_BASE, pitch_q12));
    }

    fn set_volume(&mut self, voice: u8, left: i16, right: i16) {
        self.levels.insert(voice, (left, right));
        let now = self.now;
        if let Some(r) = self.live(voice) {
            r.left = r.left.max(left);
            r.right = r.right.max(right);
            r.levels.push((now, left, right));
        }
    }

    fn set_pitch(&mut self, voice: u8, pitch_q12: u16) {
        let now = self.now;
        if let Some(r) = self.live(voice) {
            r.pitches.push((now, pitch_q12));
        }
    }

    fn key_on(&mut self, mask: u32) {
        let now = self.now;
        for voice in 0..24u8 {
            if mask & (1 << voice) == 0 {
                continue;
            }
            let Some(&(adpcm_off, pitch)) = self.configured.get(&voice) else { continue };
            if let Some(old) = self.live(voice) {
                old.released = Some(now);
            }
            let (left, right) = self.levels.get(&voice).copied().unwrap_or((0, 0));
            self.recs.push(Rec { voice, adpcm_off, start: now, pitch, released: None, left, right, levels: vec![(now, left, right)], pitches: vec![(now, pitch)] });
        }
    }

    fn key_off(&mut self, mask: u32) {
        let now = self.now;
        for voice in 0..24u8 {
            if mask & (1 << voice) != 0 {
                if let Some(r) = self.live(voice) {
                    r.released = Some(now);
                }
            }
        }
    }
}

/// A channel IO write: `(channel, port, value)`.
pub type ChannelIo = (usize, usize, u8);

/// `sNatureAmbienceDataIO[NATURE_ID_KAKARIKO_REGION]` (`general.c`): player IO 0xC001, channel mask 0x4000, and
/// its channel IO list (stream 0 rushing water; critter 1 bird screech, which player IO leaves off).
const KAKARIKO_PLAYER_IO: u16 = 0xC001;
const KAKARIKO_CHANNEL_MASK: u16 = 0x4000;
const KAKARIKO_CHANNEL_IO: &[ChannelIo] = &[(0, 2, 0x00), (0, 3, 0), (2, 2, 0x0B), (2, 3, 48), (2, 4, 1), (2, 5, 32)];
/// `NATURE_CHANNEL_UNK` port 7 gets `sSoundOutputMode` (stereo, 0).
const OUTPUT_MODE_IO: ChannelIo = (13, 7, 0);
/// `NATURE_CHANNEL_RAIN`, `NATURE_CHANNEL_LIGHTNING`.
pub const RAIN_CHANNEL: usize = 14;
pub const LIGHTNING_CHANNEL: usize = 15;
/// `CS_MISC_RAIN` (`z_demo.c`): rain channel port 4 = 0x3F, then port 1 = 1.
pub const RAIN_ON: &[ChannelIo] = &[(RAIN_CHANNEL, 4, 0x3F), (RAIN_CHANNEL, 1, 1)];
/// `CS_MISC_LIGHTNING` and the strike's second write (`Environment_UpdateLightning`): lightning port 0 = 0.
pub const THUNDER: &[ChannelIo] = &[(LIGHTNING_CHANNEL, 0, 0)];

/// The nature ambience sequence cooked against a bank of its own, and a host sequencer to run it.
pub struct NatureProbe {
    pub bank: Vec<u8>,
    song: Vec<u8>,
    nature: bool,
}

impl NatureProbe {
    pub fn new(data: &AudioData) -> Result<Self, String> {
        let set = cook_songs(data, &[NATURE_SEQ], &Options::default()).map_err(|e| e.to_string())?;
        let song = set.songs.into_iter().next().ok_or("no nature ambience song")?;
        Ok(Self { bank: set.bank, song, nature: true })
    }

    /// The effects sequence over a bank that describes every sample and converts none (as the SDK's effects
    /// probe builds it): for following an effect longer than that probe does.
    pub fn general(data: &AudioData) -> Result<Self, String> {
        let options = Options { all_instruments: true, analysis_only: true, ..Options::default() };
        let set = cook_songs(data, &[0], &options).map_err(|e| e.to_string())?;
        let song = set.songs.into_iter().next().ok_or("no effects sequence")?;
        Ok(Self { bank: set.bank, song, nature: false })
    }

    /// Start the ambience as `Audio_PlayNatureAmbienceSequence(NATURE_ID_KAKARIKO_REGION)` does, run
    /// [`WARM_UP`] updates, then apply each `(update, writes)` at its update and follow for `follow` updates.
    /// Returns the voices keyed on after the warm-up, with times from the end of it.
    pub fn run(&self, requests: &[(u32, &[ChannelIo])], follow: u32) -> Result<Vec<Rec>, String> {
        let bank = Bank::parse(&self.bank).map_err(|e| format!("nature bank: {e:?}"))?;
        let mut song = self.song.clone();
        let mut seq: Sequencer<'_, 1, 24> = Sequencer::new((1 << 24) - 1);
        seq.set_bank(bank, PROBE_BASE);
        seq.start(0, &mut song).map_err(|e| format!("nature song: {e:?}"))?;
        if self.nature {
            // Audio_StartNatureAmbienceSequence: player IO 0 = 1, 4 and 5 the channel enable bits.
            seq.set_player_io(0, 0, 1);
            seq.set_player_io(0, 4, (KAKARIKO_PLAYER_IO >> 8) as u8);
            seq.set_player_io(0, 5, KAKARIKO_PLAYER_IO as u8);
            for c in 0..16 {
                if KAKARIKO_CHANNEL_MASK & (1 << c) == 0 && KAKARIKO_PLAYER_IO & (1 << c) != 0 {
                    seq.set_channel_io(0, c, 1, 1);
                }
            }
            for &(c, p, v) in KAKARIKO_CHANNEL_IO.iter().chain([&OUTPUT_MODE_IO]) {
                seq.set_channel_io(0, c, p, v);
            }
        }
        let mut log = Log::default();
        for _ in 0..WARM_UP {
            seq.update(&mut log);
        }
        log.recs.clear();
        for update in 0..follow {
            log.now = update;
            for (at, writes) in requests {
                if *at == update {
                    for &(c, p, v) in writes.iter() {
                        seq.set_channel_io(0, c, p, v);
                    }
                }
            }
            seq.update(&mut log);
        }
        Ok(log.recs)
    }

    /// The cooked ADPCM of the probe bank's sample at `adpcm_off`: `(rate, loop_block, blocks with the parking
    /// tail of a one-shot)`.
    pub fn sample(&self, adpcm_off: u32) -> Result<(u16, u16, Vec<u8>), String> {
        let bank = Bank::parse(&self.bank).map_err(|e| format!("nature bank: {e:?}"))?;
        let word = |at: usize| u32::from_le_bytes([self.bank[at], self.bank[at + 1], self.bank[at + 2], self.bank[at + 3]]) as usize;
        let region = word(32);
        let info = (0..bank.sample_count())
            .filter_map(|i| bank.sample(i))
            .find(|s| s.adpcm_off == adpcm_off)
            .ok_or_else(|| format!("no sample at {adpcm_off:#x}"))?;
        let mut len = usize::from(info.blocks) * 16;
        if info.loop_block == 0xFFFF {
            // A one-shot carries its parking block after its last block.
            len += 16;
        }
        let from = region + adpcm_off as usize;
        Ok((info.rate_hz, info.loop_block, self.bank[from..from + len].to_vec()))
    }
}


// ---------------------------------------------------------------------------------------------------------------
// The cook.

/// Cutscene frames the nightmare runs (its `CS_CMD_DESTINATION` fires at 540, `game/src/intro.rs` NIGHTMARE_END).
const NIGHTMARE_FRAMES: u32 = 540;
/// Sequence updates in one 20 Hz cutscene frame (180 Hz updates).
const UPDATES_PER_FRAME: u32 = 9;
/// How long an effect of the effects sequence is followed (the longest, the neighs, end within 350 updates).
const EFFECT_FOLLOW: u32 = 1500;
/// Strikes of `CS_MISC_LIGHTNING` closer than this many frames are one sound (the second restarts the first's
/// channel script while it still plays).
const THUNDER_GROUP_FRAMES: u16 = 8;

/// The ids the port gives the nature ambience's channels (bank 0xF is not a sound bank of the original).
pub const RAIN_ID: u16 = 0xF0E0;
pub const THUNDER_ID: u16 = 0xF100;
/// The drawbridge's creak once its pitch has stopped rising, struck again at its period while the bridge moves (a cue row
/// holds it): the rest of `NA_SE_EV_BRIDGE_OPEN`, which strikes the same voice again and again for as long as it is asked for.
pub const BRIDGE_CREAK_ID: u16 = 0xF200;

/// The sounds of the effects sequence the nightmare plays (`z_en_viewer.c`).
const NA_SE_SY_DEMO_CUT: u16 = 0x481D;
const NA_SE_EV_HORSE_NEIGH: u16 = 0x2805;
const NA_SE_EV_GANON_HORSE_NEIGH: u16 = 0x283D;
const NA_SE_EV_HORSE_RUN_LEVEL: u16 = 0x2878;
const NA_SE_EV_HORSE_LAND2: u16 = 0x282B;
const NA_SE_EV_HORSE_SANDDUST: u16 = 0x282C;
/// `BgSpot00Hanebasi_DrawbridgeRiseAndFall` lowering the drawbridge: the move (asked for every frame) and the stop.
const NA_SE_EV_BRIDGE_OPEN: u16 = 0x280C;
const NA_SE_EV_BRIDGE_OPEN_STOP: u16 = 0x280E;
/// En_River_Sound by the castle (params 1, `RS_SMALL_WATERFALL`): `EnRiverSound_Draw` asks for it on every frame from frame 2 (the
/// retail trace of the nightmare); the game holds it from the cutscene camera (`game/src/intro.rs`), so it has no cue row.
pub const NA_SE_EV_WATER_WALL: u16 = 0x2828;
/// Asked for once on frame 2 (the retail trace; the horses' gallop starts).
const NA_SE_EV_HORSE_RUN: u16 = 0x2804;
/// Link's step on the grass and his sword's rattle (`NA_SE_PL_WALK_GRASS`, `NA_SE_PL_METALEFFECT_KID`): the retail trace asks for
/// them on frames 353 and 357 as he turns toward the drawbridge, the camera close by.
const NA_SE_PL_WALK_GRASS: u16 = 0x0808;
const NA_SE_PL_METALEFFECT_KID: u16 = 0x0866;
const GENERAL_IDS: [u16; 12] = [
    NA_SE_SY_DEMO_CUT,
    NA_SE_EV_HORSE_NEIGH,
    NA_SE_EV_GANON_HORSE_NEIGH,
    NA_SE_EV_HORSE_RUN_LEVEL,
    NA_SE_EV_HORSE_LAND2,
    NA_SE_EV_HORSE_SANDDUST,
    NA_SE_EV_BRIDGE_OPEN,
    NA_SE_EV_BRIDGE_OPEN_STOP,
    NA_SE_EV_WATER_WALL,
    NA_SE_EV_HORSE_RUN,
    NA_SE_PL_WALK_GRASS,
    NA_SE_PL_METALEFFECT_KID,
];
/// The one-off requests of the retail trace that no ported actor makes: `(frame, id)`.
const TRACE_ROWS: [(u16, u16); 4] =
    [(2, NA_SE_EV_HORSE_RUN), (353, NA_SE_PL_WALK_GRASS), (357, NA_SE_PL_WALK_GRASS), (357, NA_SE_PL_METALEFFECT_KID)];

/// `CS_MISC_SET_CSFLAG_0` (`CutsceneMiscType` 3): the flag that lowers the drawbridge.
const MISC_SET_CSFLAG_0: u16 = 3;
/// The drawbridge's raised angle and its step a frame (`Math_ScaledStepToS(.., 0, 80)`: 80 x 1.5 at `R_UPDATE_RATE` 3).
const BRIDGE_RAISED: u32 = 0x4000;
const BRIDGE_STEP: u32 = 120;

/// The cutscene frames the drawbridge moves on: `(first, last)`. `BgSpot00Hanebasi_DrawbridgeWait` sees the flag the frame after
/// the script sets it (actors update before the script) and `DrawbridgeRiseAndFall` steps from the next one, asking for
/// `NA_SE_EV_BRIDGE_OPEN` each frame it moves and `NA_SE_EV_BRIDGE_OPEN_STOP` on the step that lands (`game/src/intro.rs`
/// draw_drawbridge moves it on the same frames).
fn bridge_frames(misc: &[(u16, u16)]) -> Option<(u16, u16)> {
    let flag = misc.iter().find(|m| m.0 == MISC_SET_CSFLAG_0)?.1;
    let first = flag + 2;
    Some((first, first + BRIDGE_RAISED.div_ceil(BRIDGE_STEP) as u16 - 1))
}

/// `EnViewer_UpdateImpl`, `ENVIEWER_TYPE_3_GANONDORF` on scene layer 4: the cut sting on these cutscene frames.
const STING_FRAMES: [u16; 11] = [20, 59, 71, 129, 140, 219, 280, 320, 380, 409, 438];
/// `object_horse_ganon` (`assets/xml/objects/object_horse_ganon.xml`): `gHorseGanonIdleAnim`, `gHorseGanonRearingAnim`.
const HORSE_GANON_IDLE_ANIM: usize = 0x4AA4;
const HORSE_GANON_REARING_ANIM: usize = 0x3858;
/// The cutscene frame of Ganondorf's horse's first `EnViewer_UpdateImpl` (its rearing clip from `sInitData` starts
/// then): the frame its objects finished loading, read off the retail trace (`NA_SE_EV_GANON_HORSE_NEIGH` at the
/// clip's frame 8 is requested on cutscene frame 10). No table holds it.
const HORSE_GANON_FIRST_UPDATE: u32 = 2;
/// `sTimer` (`z_en_viewer.c`) is shared by the scene's En_Viewer actors and each one counts it down once a frame: layer
/// 4 has five (types 0 to 4), updated newest first (Ganondorf's horse, Ganondorf, Zelda, Impa, Zelda's horse).
const VIEWER_UPDATE_ORDER: [u8; 5] = [4, 3, 2, 1, 0];

/// One voice as cooked.
struct VoiceOut {
    sample: usize,
    looped: bool,
    pitch: u16,
    left: u8,
    right: u8,
    released: u16,
    starts: u16,
    env: Vec<(u16, u8, u8)>,
}

struct EffectOut {
    id: u16,
    voices: Vec<VoiceOut>,
    repeat_q4: u16,
}

/// A row of the cue sheet: `(frame, id, until)`.
type Row = (u16, u16, u16);

/// An SPU level as the byte the tables store (the level divided by 64, never zero for a sound).
fn level_byte(level: i16) -> u8 {
    u8::try_from((i32::from(level).max(0) + 32) >> 6).unwrap_or(u8::MAX).max(1)
}

/// An envelope point's level byte (zero allowed: a fade).
fn env_byte(level: i16) -> u8 {
    u8::try_from((i32::from(level).max(0) + 32) >> 6).unwrap_or(u8::MAX)
}

/// The fewest straight lines through `points` (time, left, right) within `tol` levels of every written level.
fn simplify(points: &[(u32, i16, i16)], tol: i32) -> Vec<(u32, i16, i16)> {
    fn rec(p: &[(u32, i16, i16)], tol: i32, out: &mut Vec<(u32, i16, i16)>) {
        let (a, b) = (p[0], p[p.len() - 1]);
        let mut worst = (0usize, 0i32);
        for (i, q) in p.iter().enumerate().skip(1).take(p.len().saturating_sub(2)) {
            let span = (b.0 - a.0).max(1) as i64;
            let f = i64::from(q.0 - a.0);
            let lerp = |x: i16, y: i16| (i64::from(x) + (i64::from(y) - i64::from(x)) * f / span) as i32;
            let e = (i32::from(q.1) - lerp(a.1, b.1)).abs().max((i32::from(q.2) - lerp(a.2, b.2)).abs());
            if e > worst.1 {
                worst = (i, e);
            }
        }
        if worst.1 > tol {
            rec(&p[..=worst.0], tol, out);
            out.pop();
            rec(&p[worst.0..], tol, out);
        } else {
            out.push(a);
            out.push(b);
        }
    }
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut out = Vec::new();
    rec(points, tol, &mut out);
    out.dedup();
    out
}

/// The bit of a point's time that makes it a pitch point (`game/src/sfx.rs` X_PITCH).
const PITCH_POINT: u16 = 0x8000;

/// A voice's level points, then its pitch points, as the OSFX tables hold them, up to its release, at most `most` of each. None where the level or the pitch never moves.
pub fn curve_points(r: &Rec, released: Option<u32>, most: usize) -> Vec<[u8; 4]> {
    let end = r.start + released.unwrap_or(u32::MAX - r.start);
    let time = |t: u32| (t - r.start).min(0x7FFF) as u16;
    // Straight lines within `1/part` of the peak, or as close as `most` points get.
    let fit = |points: &[(u32, i16, i16)], peak: i32, part: i32| {
        let mut tol = peak / part;
        loop {
            let lines = simplify(points, tol);
            if lines.len() <= most {
                return lines;
            }
            tol += peak / (2 * part) + 1;
        }
    };
    let mut out = Vec::new();
    let levels: Vec<_> = r.levels.iter().copied().filter(|p| p.0 <= end).collect();
    let peak = i32::from(r.left.max(r.right)).max(1);
    if levels.iter().any(|p| (i32::from(p.1) - i32::from(r.left)).abs() > peak / 16) {
        for (t, left, right) in fit(&levels, peak, 24) {
            let [a, b] = time(t).to_le_bytes();
            out.push([a, b, env_byte(left), env_byte(right)]);
        }
    }
    let pitches: Vec<_> = r.pitches.iter().filter(|p| p.0 <= end).map(|&(t, p)| (t, i16::try_from(p).unwrap_or(i16::MAX), 0)).collect();
    let pitch = i32::from(r.pitch).max(1);
    // Within a tenth of a semitone.
    if pitches.iter().any(|p| (i32::from(p.1) - pitch).abs() > pitch / 170) {
        for (t, p, _) in fit(&pitches, pitch, 170) {
            let ([a, b], [c, d]) = ((time(t) | PITCH_POINT).to_le_bytes(), p.to_le_bytes());
            out.push([a, b, c, d]);
        }
    }
    out
}

/// A voice of a probe run as cooked: times from the request at update 0.
fn voice_of(r: &Rec, sample: usize, looped: bool, from: u32) -> VoiceOut {
    let start = r.start - from;
    // Each level the sequencer wrote, from the key-on; a level that never moves needs no envelope.
    let pts: Vec<(u32, i16, i16)> = r.levels.iter().map(|&(t, l, rr)| (t - r.start, l, rr)).collect();
    let peak = i32::from(r.left.max(r.right)).max(1);
    let moves = pts.iter().any(|p| (i32::from(p.1) - i32::from(r.left)).abs() > peak / 32 || (i32::from(p.2) - i32::from(r.right)).abs() > peak / 32);
    let mut env = Vec::new();
    if moves {
        // Within 1/32 of the peak, at most 12 points.
        let mut tol = peak / 32;
        loop {
            let s = simplify(&pts, tol);
            if s.len() <= 12 {
                env = s.iter().map(|&(t, l, rr)| (u16::try_from(t).unwrap_or(u16::MAX), env_byte(l), env_byte(rr))).collect();
                break;
            }
            tol += peak / 64 + 1;
        }
    }
    VoiceOut {
        sample,
        looped,
        pitch: r.pitch,
        left: level_byte(r.left),
        right: level_byte(r.right),
        released: r.released.map_or(0xFFFF, |e| u16::try_from(e - r.start).unwrap_or(0xFFFE)),
        // The request is handled in the update it arrives: a voice keyed at update 1 starts at once.
        starts: u16::try_from(start.saturating_sub(1)).unwrap_or(u16::MAX),
        env,
    }
}

/// Ganondorf's horse (`ENVIEWER_TYPE_4_HORSE_GANONDORF`) over the nightmare: its clip is picked by cue channel 1
/// (`EnViewer_UpdateImpl`), and its sounds are keyed to clip frames (rearing 8 neigh, 30 landing; idle 25 dust).
/// Every clip advances one frame a cutscene frame (`R_UPDATE_RATE` 3: `SkelAnime_LoopFull` adds `playSpeed`).
fn horse_ganon_rows(cues: &[(u16, u16, i16, i16)], idle_len: u32, rear_len: u32) -> Vec<Row> {
    #[derive(Clone, Copy, PartialEq)]
    enum Clip {
        RearOnce,
        Idle,
        RearLoop,
    }
    let mut rows = Vec::new();
    let (mut clip, mut cur) = (Clip::RearOnce, 0u32);
    let mut timer = 0u32;
    for c in 0..NIGHTMARE_FRAMES {
        // `actorCues[1]`: the last cue of channel 1 whose (start, end] holds the frame.
        let cue = cues.iter().filter(|q| q.0 == 1 && i32::from(q.2) < c as i32 && c as i32 <= i32::from(q.3)).last().map(|q| q.1);
        for &viewer in &VIEWER_UPDATE_ORDER {
            let horse = viewer == 4 && c >= HORSE_GANON_FIRST_UPDATE;
            if horse {
                match clip {
                    Clip::RearOnce | Clip::RearLoop if cur == 8 => rows.push((c as u16, NA_SE_EV_GANON_HORSE_NEIGH, 0)),
                    Clip::RearOnce | Clip::RearLoop if cur == 30 => rows.push((c as u16, NA_SE_EV_HORSE_LAND2, 0)),
                    Clip::Idle if cur == 25 => rows.push((c as u16, NA_SE_EV_HORSE_SANDDUST, 0)),
                    _ => {}
                }
            }
            timer = timer.saturating_sub(1);
            if horse {
                // SkelAnime_Once stops on the last frame; the loops wrap at the clip's length.
                match clip {
                    Clip::RearOnce => cur = (cur + 1).min(rear_len - 1),
                    Clip::Idle => cur = (cur + 1) % idle_len,
                    Clip::RearLoop => cur = (cur + 1) % rear_len,
                }
            }
            if viewer == 3 || horse {
                match cue {
                    Some(2) if timer == 0 && horse && clip != Clip::Idle => (clip, cur) = (Clip::Idle, 0),
                    Some(1) => {
                        timer = 100;
                        // The clip is compared by animation: the rearing clip it spawned with counts.
                        if horse && clip == Clip::Idle {
                            (clip, cur) = (Clip::RearLoop, 0);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    rows
}

/// Zelda's horse (`ENVIEWER_TYPE_0_HORSE_ZELDA`, `EnViewer_UpdatePosition`): it gallops (`NA_SE_EV_HORSE_RUN_LEVEL`,
/// asked for again every frame) on each frame cue channel 0 has a cue that has not reached its end frame, and neighs
/// once (`sHorseSfxPlayed`) on the first. A request missing for one frame (two cues meeting) does not stop the gallop.
fn horse_zelda_rows(cues: &[(u16, u16, i16, i16)]) -> Vec<Row> {
    let mut frames = Vec::new();
    for c in 0..NIGHTMARE_FRAMES as i32 {
        let cue = cues.iter().filter(|q| q.0 == 0 && i32::from(q.2) < c && c <= i32::from(q.3)).last();
        if cue.is_some_and(|q| c < i32::from(q.3)) {
            frames.push(c as u16);
        }
    }
    let mut rows = Vec::new();
    let mut i = 0;
    while i < frames.len() {
        let mut j = i;
        while j + 1 < frames.len() && frames[j + 1] - frames[j] <= 2 {
            j += 1;
        }
        if rows.is_empty() {
            rows.push((frames[i], NA_SE_EV_HORSE_NEIGH, 0));
        }
        rows.push((frames[i], NA_SE_EV_HORSE_RUN_LEVEL, frames[j] + 1));
        i = j + 1;
    }
    rows
}

/// The SDK voice of `voices` that plays the sample the long probe's `r` plays: one the SDK keyed while it followed (`recs`
/// in the same order), with the same sample.
fn probe_source(voices: &[psx_seq_cook::sfx::EffectVoice], recs: &[Rec], r: &Rec) -> Result<usize, String> {
    (0..voices.len().min(recs.len()))
        .find(|&k| recs[k].adpcm_off == r.adpcm_off)
        .ok_or_else(|| format!("no SDK voice plays the sample at {:#x}", r.adpcm_off))
}

/// The cooked nightmare sounds: the OSFX sector (padded to a sector) then the SPU-ADPCM, and a report.
pub fn cook(data: &AudioData, rom: &crate::rom::Rom, resident_spu_end: u32, music_adpcm: usize) -> Result<(Vec<u8>, String), String> {
    let mut report = String::new();
    let mut samples: Vec<(Vec<u8>, u16, u16)> = Vec::new();
    let mut sample_key: BTreeMap<(u8, u32), usize> = BTreeMap::new();
    let mut effects: Vec<EffectOut> = Vec::new();

    let (misc, cues) = crate::cutscene::hyrule_field_intro_nightmare_cues(rom).ok_or("no nightmare cutscene")?;
    let (bridge_first, bridge_last) = bridge_frames(&misc).ok_or("no CS_MISC_SET_CSFLAG_0 in the nightmare")?;
    let mut rows: Vec<Row> = Vec::new();
    // The effects sequence: the SDK cooks the samples (`cook_effects`); the long probe adds what it does after the SDK
    // probe stops following (releases, envelopes, the gallop's period, the drawbridge's creak).
    let sdk = psx_seq_cook::sfx::cook_effects(data, &GENERAL_IDS).map_err(|e| e.to_string())?;
    let general = NatureProbe::general(data)?;
    for (id, sdk_voices) in &sdk.effects {
        let req = sfx_request(*id);
        let recs = general.run(&[(0, &req)], EFFECT_FOLLOW)?;
        let mut voices = Vec::new();
        let mut repeat_q4 = 0u16;
        // The drawbridge's move: its rumble (looped, never let go) and its creak, struck again and again at a rising pitch;
        // the strikes once the pitch stops rising are an effect of their own, held by a cue row (`BRIDGE_CREAK_ID`).
        let steady = (*id == NA_SE_EV_BRIDGE_OPEN)
            .then(|| recs.iter().filter(|r| r.released.is_some()).last().map(|last| last.pitch))
            .flatten()
            .and_then(|pitch| recs.iter().position(|r| r.released.is_some() && r.pitch == pitch));
        let keep = if let Some(first) = steady {
            let strikes: Vec<&Rec> = recs[first..].iter().filter(|r| r.pitch == recs[first].pitch).collect();
            if strikes.len() < 2 {
                return Err(format!("effect {id:#06x}: the creak is struck {} time(s)", strikes.len()));
            }
            let span = strikes[strikes.len() - 1].start - strikes[0].start;
            let period = u16::try_from((span * 16 + (strikes.len() as u32 - 1) / 2) / (strikes.len() as u32 - 1)).unwrap_or(0);
            let r = strikes[0];
            let at = probe_source(&sdk_voices, &recs, r)?;
            let sv = &sdk_voices[at];
            let at = *sample_key.entry((0, sv.source as u32)).or_insert_with(|| {
                let psau = &sdk.samples[sv.source];
                samples.push((psau[32..].to_vec(), ((psau.len() - 32) / 16) as u16, 32_000));
                samples.len() - 1
            });
            effects.push(EffectOut { id: BRIDGE_CREAK_ID, voices: vec![voice_of(r, at, sv.looped, r.start - 1)], repeat_q4: period });
            let creak_at = bridge_first + ((r.start - recs[0].start + 4) / UPDATES_PER_FRAME) as u16;
            rows.push((creak_at, BRIDGE_CREAK_ID, bridge_last));
            first
        } else if *id == NA_SE_EV_HORSE_RUN_LEVEL {
            // The gallop's script strikes the same voice again and again while the sound is held: one strike is
            // cooked, and its period (the mean over the strikes followed) is the effect's repeat.
            let starts: Vec<u32> = recs.iter().map(|r| r.start).collect();
            if starts.len() > 1 {
                let span = starts[starts.len() - 1] - starts[0];
                repeat_q4 = u16::try_from((span * 16 + (starts.len() as u32 - 1) / 2) / (starts.len() as u32 - 1)).unwrap_or(0);
            }
            1
        } else {
            recs.len()
        };
        if recs.len() < sdk_voices.len().min(keep) {
            return Err(format!("effect {id:#06x}: the long probe saw {} voices, the SDK {}", recs.len(), sdk_voices.len()));
        }
        for (k, r) in recs.iter().take(keep).enumerate() {
            // The SDK keys the same voices for as long as it follows; a later strike plays a sample one of those did.
            let sv = if k < sdk_voices.len() {
                &sdk_voices[k]
            } else {
                &sdk_voices[probe_source(&sdk_voices, &recs, r)?]
            };
            if k < sdk_voices.len() && sv.pitch_q12 != r.pitch {
                return Err(format!("effect {id:#06x} voice {k}: pitch {} against the SDK's {}", r.pitch, sv.pitch_q12));
            }
            let at = *sample_key.entry((0, sv.source as u32)).or_insert_with(|| {
                let psau = &sdk.samples[sv.source];
                // 12-byte container and 20-byte audio header, then the blocks at the cartridge's 32 kHz.
                samples.push((psau[32..].to_vec(), ((psau.len() - 32) / 16) as u16, 32_000));
                samples.len() - 1
            });
            let mut v = voice_of(r, at, sv.looped, 0);
            if steady.is_some() && r.released.is_none() {
                // The rumble: asked for until the bridge lands.
                v.released = u16::try_from(u32::from(bridge_last - bridge_first) * UPDATES_PER_FRAME).unwrap_or(0xFFFE);
            }
            voices.push(v);
        }
        effects.push(EffectOut { id: *id, voices, repeat_q4 });
    }
    rows.push((bridge_first, NA_SE_EV_BRIDGE_OPEN, 0));
    rows.push((bridge_last, NA_SE_EV_BRIDGE_OPEN_STOP, 0));

    // The nature ambience. Its stream (`NATURE_STREAM_RUSHING_WATER`, channel 0) sounds whatever else is asked; the
    // samples it plays alone are left out of the other runs.
    let nature = NatureProbe::new(data)?;
    let stream: Vec<u32> = nature.run(&[], 3000)?.iter().map(|r| r.adpcm_off).collect();
    let mut nature_sample = |off: u32, samples: &mut Vec<(Vec<u8>, u16, u16)>| -> Result<(usize, bool), String> {
        let (rate, loop_block, mut adpcm) = nature.sample(off)?;
        let blocks = if loop_block == 0xFFFF { adpcm.len() / 16 - 1 } else { adpcm.len() / 16 };
        adpcm.truncate(blocks * 16);
        let at = *sample_key.entry((1, off)).or_insert_with(|| {
            samples.push((adpcm, blocks as u16, rate));
            samples.len() - 1
        });
        Ok((at, loop_block != 0xFFFF))
    };
    // CS_MISC_RAIN (type 1): the rain channel, followed to the end of the beat.
    for &(_, start) in misc.iter().filter(|m| m.0 == 1) {
        let follow = (NIGHTMARE_FRAMES - u32::from(start)) * UPDATES_PER_FRAME;
        if !effects.iter().any(|e| e.id == RAIN_ID) {
            let mut voices = Vec::new();
            for r in nature.run(&[(0, RAIN_ON)], follow)?.iter().filter(|r| !stream.contains(&r.adpcm_off)) {
                let (at, looped) = nature_sample(r.adpcm_off, &mut samples)?;
                voices.push(voice_of(r, at, looped, 0));
            }
            effects.push(EffectOut { id: RAIN_ID, voices, repeat_q4: 0 });
        }
        rows.push((start, RAIN_ID, 0));
    }
    // CS_MISC_LIGHTNING (type 2): strikes a few frames apart are one sound, cooked once per spacing.
    let mut strikes: Vec<u16> = misc.iter().filter(|m| m.0 == 2).map(|m| m.1).collect();
    strikes.sort_unstable();
    let mut i = 0;
    let mut patterns: Vec<Vec<u16>> = Vec::new();
    while i < strikes.len() {
        let mut group = vec![0u16];
        let mut j = i;
        while j + 1 < strikes.len() && strikes[j + 1] - strikes[j] < THUNDER_GROUP_FRAMES {
            j += 1;
            group.push(strikes[j] - strikes[i]);
        }
        let index = match patterns.iter().position(|p| *p == group) {
            Some(k) => k,
            None => {
                let requests: Vec<(u32, &[ChannelIo])> = group.iter().map(|&g| (u32::from(g) * UPDATES_PER_FRAME, THUNDER)).collect();
                let mut voices = Vec::new();
                for r in nature.run(&requests, 2000)?.iter().filter(|r| !stream.contains(&r.adpcm_off)) {
                    let (at, looped) = nature_sample(r.adpcm_off, &mut samples)?;
                    voices.push(voice_of(r, at, looped, 0));
                }
                effects.push(EffectOut { id: THUNDER_ID + patterns.len() as u16, voices, repeat_q4: 0 });
                patterns.push(group.clone());
                patterns.len() - 1
            }
        };
        rows.push((strikes[i], THUNDER_ID + index as u16, 0));
        i = j + 1;
    }
    for f in STING_FRAMES {
        rows.push((f, NA_SE_SY_DEMO_CUT, 0));
    }
    rows.extend(TRACE_ROWS.iter().map(|&(f, id)| (f, id, 0)));
    rows.extend(horse_zelda_rows(&cues));
    let horse = rom.file_by_name("object_horse_ganon")?;
    let frames = |at: usize| u32::from(u16::from_be_bytes([horse[at], horse[at + 1]]));
    rows.extend(horse_ganon_rows(&cues, frames(HORSE_GANON_IDLE_ANIM), frames(HORSE_GANON_REARING_ANIM)));
    rows.sort_by_key(|r| (r.0, r.1));

    // The tables.
    let mut adpcm = Vec::new();
    let mut offsets = Vec::new();
    for (blocks, _, _) in &samples {
        offsets.push(adpcm.len() as u32);
        adpcm.extend_from_slice(blocks);
        // The parking block every sample ends on (`psx_sfx::Bank` writes the same after each upload).
        adpcm.extend_from_slice(&psx_sfx::PARKING_TAIL);
    }
    let voice_count: usize = effects.iter().map(|e| e.voices.len()).sum();
    let env_count: usize = effects.iter().flat_map(|e| &e.voices).map(|v| v.env.len()).sum();
    let mut t = Vec::new();
    if voice_count > crate::sfx_limits::AREA_VOICES { return Err(format!("nightmare has {voice_count} voices, maximum {}", crate::sfx_limits::AREA_VOICES)); }
    t.extend_from_slice(b"OSFX");
    t.extend_from_slice(&1u16.to_le_bytes());
    for n in [samples.len(), effects.len(), voice_count, env_count, rows.len()] {
        t.push(u8::try_from(n).map_err(|_| format!("too many entries ({n})"))?);
    }
    t.push(0);
    t.extend_from_slice(&(adpcm.len() as u32).to_le_bytes());
    for ((_, blocks, rate), off) in samples.iter().zip(&offsets) {
        t.extend_from_slice(&off.to_le_bytes());
        t.extend_from_slice(&blocks.to_le_bytes());
        t.extend_from_slice(&rate.to_le_bytes());
    }
    let mut first = 0usize;
    for e in &effects {
        t.extend_from_slice(&e.id.to_le_bytes());
        t.push(first as u8);
        t.push(e.voices.len() as u8);
        t.extend_from_slice(&e.repeat_q4.to_le_bytes());
        first += e.voices.len();
    }
    let mut env_first = 0usize;
    for v in effects.iter().flat_map(|e| &e.voices) {
        // The game reads the sample in 7 bits (game/src/sfx_row.rs: the looped flag is bit 7).
        if v.sample > 0x7F { return Err(format!("nightmare sample {} does not fit the game's voice row", v.sample)); }
        t.push(v.sample as u8);
        t.push(u8::from(v.looped));
        t.extend_from_slice(&v.pitch.to_le_bytes());
        t.push(v.left);
        t.push(v.right);
        t.extend_from_slice(&v.released.to_le_bytes());
        t.extend_from_slice(&v.starts.to_le_bytes());
        t.push(u8::try_from(env_first).map_err(|_| "too many envelope points")?);
        t.push(v.env.len() as u8);
        env_first += v.env.len();
    }
    for v in effects.iter().flat_map(|e| &e.voices) {
        for &(at, l, r) in &v.env {
            t.extend_from_slice(&at.to_le_bytes());
            t.push(l);
            t.push(r);
        }
    }
    for &(f, id, until) in &rows {
        t.extend_from_slice(&f.to_le_bytes());
        t.extend_from_slice(&id.to_le_bytes());
        t.extend_from_slice(&until.to_le_bytes());
    }
    if t.len() > 2048 {
        return Err(format!("the OSFX tables need {} bytes, a sector holds 2048", t.len()));
    }

    // Where it lands: the music's bank starts after the resident effects, these after the music.
    let music_base = (resident_spu_end + 7) & !7;
    let ext_base = music_base + music_adpcm as u32;
    let spu_end = 0x7_FFF0u32;
    report.push_str(&format!(
        "== nightmare sounds (OSFX, appended to the intro bank)\nresident effects end {resident_spu_end:#x}, music bank {music_base:#x}..{ext_base:#x} ({music_adpcm} B), free after it {} B\n",
        spu_end - ext_base
    ));
    report.push_str(&format!(
        "{} samples, {} B of SPU-ADPCM (with parking blocks), tables {} B; ends at {:#x} ({} B to spare)\n",
        samples.len(),
        adpcm.len(),
        t.len(),
        ext_base + adpcm.len() as u32,
        i64::from(spu_end) - i64::from(ext_base) - adpcm.len() as i64
    ));
    for (k, ((blocks, n, rate), off)) in samples.iter().zip(&offsets).enumerate() {
        report.push_str(&format!("  sample {k}: {} B ({n} blocks) at +{off:#x}, {rate} Hz\n", blocks.len()));
    }
    for e in &effects {
        report.push_str(&format!("  effect {:#06x}: {} voice(s), repeat {} updates/16\n", e.id, e.voices.len(), e.repeat_q4));
        for v in &e.voices {
            report.push_str(&format!(
                "    sample {} looped {} pitch {} level {}/{} released {} starts {} env {:?}\n",
                v.sample, v.looped, v.pitch, v.left, v.right, v.released, v.starts, v.env
            ));
        }
    }
    report.push_str("  cue rows (frame, id, until):\n");
    for r in &rows {
        report.push_str(&format!("    {:3} {:#06x} {}\n", r.0, r.1, r.2));
    }
    if ext_base + adpcm.len() as u32 > spu_end {
        return Err(format!("{report}the nightmare's sounds do not fit beside its music bank"));
    }
    let mut blob = t;
    blob.resize(2048, 0);
    blob.extend_from_slice(&adpcm);
    Ok((blob, report))
}

/// `--nightmare-sfx-probe`: print what the nightmare's sound sources play.
pub fn report(data: &AudioData) -> Result<String, String> {
    let mut out = String::new();
    let probe = NatureProbe::new(data)?;
    for (name, req, follow) in [
        ("ambience alone", &[][..], 3000u32),
        ("rain on at 0", &[(0u32, RAIN_ON)][..], 4860),
        ("thunder at 0", &[(0u32, THUNDER)][..], 2000),
    ] {
        out.push_str(&format!("== nature: {name}\n"));
        for r in probe.run(req, follow)? {
            let (rate, lb, adpcm) = probe.sample(r.adpcm_off)?;
            out.push_str(&format!(
                "  voice {} sample@{:#x} rate {rate} loop_block {lb} bytes {} start {} released {:?} pitch {} level {}/{} level writes {}\n",
                r.voice, r.adpcm_off, adpcm.len(), r.start, r.released, r.pitch, r.left, r.right, r.levels.len()
            ));
        }
    }
    // The drawbridge's sounds through the effects sequence, as the long probe and the SDK's see them.
    let general = NatureProbe::general(data)?;
    let sdk = psx_seq_cook::sfx::cook_effects(data, &[NA_SE_EV_BRIDGE_OPEN, NA_SE_EV_BRIDGE_OPEN_STOP]).map_err(|e| e.to_string())?;
    for (id, sdk_voices) in &sdk.effects {
        out.push_str(&format!("== effect {id:#06x}: SDK voices {:?}\n", sdk_voices.iter().map(|v| (v.source, v.pitch_q12, v.looped)).collect::<Vec<_>>()));
        for r in general.run(&[(0, &sfx_request(*id))], EFFECT_FOLLOW)? {
            out.push_str(&format!(
                "  voice {} sample@{:#x} start {} released {:?} pitch {} level {}/{}\n",
                r.voice, r.adpcm_off, r.start, r.released, r.pitch, r.left, r.right
            ));
        }
    }
    Ok(out)
}

/// Channel groups of the effects sequence, by sound bank (the SDK's effects probe: the first channel of each).
pub const BANK_CHANNEL: [usize; 7] = [0, 3, 5, 8, 11, 13, 14];

/// How the game's audio code asks the effects sequence for sound `id`: on its bank's channel, port 0 raises the
/// request, port 4 carries the low byte of the index and port 5 its ninth bit.
pub fn sfx_request(id: u16) -> [ChannelIo; 3] {
    let channel = BANK_CHANNEL[usize::from((id >> 12) & 0xF)];
    let index = id & 0x1FF;
    [(channel, 0, 1), (channel, 4, index as u8), (channel, 5, (index >> 8) as u8)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The retail trace of the nightmare (VI 7700..9400) asks for NA_SE_EV_BRIDGE_OPEN on cutscene frames 12 to 147 and for
    /// NA_SE_EV_BRIDGE_OPEN_STOP on 148; the script sets CS_MISC_SET_CSFLAG_0 on frame 10.
    #[test]
    fn a_drawbridge_moves_on_the_frames_retail_asks_for_its_sounds() {
        assert_eq!(bridge_frames(&[(1, 0), (MISC_SET_CSFLAG_0, 10)]), Some((12, 148)));
        assert_eq!(bridge_frames(&[(1, 0)]), None);
    }
}

/// The creation story starts NA_BGM_CUTSCENE_EFFECTS on BGM_SUB and sets
/// channel 0 port 0 *before* the first sequence update. The normal effects
/// probe warms up first, by which time this song has already read its key.
/// Keep the score playing on the console and schedule its sub-sequence's
/// voices on the effects mixer, with the same starts, releases and curves.
pub fn creation_magic(
    data: &AudioData,
    keys: &[u8],
    set: &mut psx_seq_cook::sfx::CookedEffectSet,
    curves: &mut BTreeMap<(usize, usize), Rec>,
) -> Result<(), String> {
    use psx_seq_cook::sfx::{cook_effects, EffectProbe};

    let id = psx_seq_cook::n64::resolve_seq("CUTSCENE_EFFECTS").ok_or("no effects song")?;
    let opts = Options { all_instruments: true, analysis_only: true, ..Options::default() };
    let score = cook_songs(data, &[id], &opts).map_err(|e| e.to_string())?;
    let bank = Bank::parse(&score.bank).map_err(|e| format!("effects bank: {e:?}"))?;

    // The effects cooker already knows how to encode these four samples.
    // Look up the exact cartridge sources through effects that use them.
    // No note settings or timing come from those effects.
    let (patched, _) = crate::sfx_list::as_drums(data)?;
    let ids: &[u16] = if keys == [5] { &[0x0848, 0x288B] } else { &[0x08C9, 0x2895] };
    let probe = EffectProbe::new(&patched).map_err(|e| e.to_string())?;
    let waves = cook_effects(&patched, ids).map_err(|e| e.to_string())?;
    let mut sources = BTreeMap::new();
    for (effect, voices) in &waves.effects {
        let raw = probe.play(*effect).map_err(|e| e.to_string())?;
        for (voice, cooked) in raw.iter().zip(voices) {
            sources.insert(probe.sources()[voice.source].table_off, cooked);
        }
    }

    for &key in keys {
        let mut song = score.songs[0].clone();
        let mut seq: Sequencer<'_, 1, 24> = Sequencer::new((1 << 24) - 1);
        seq.set_bank(bank, PROBE_BASE);
        seq.start(0, &mut song).map_err(|e| format!("effects song: {e:?}"))?;
        seq.set_channel_io(0, 0, 0, key);
        let mut log = Log::default();
        for update in 0..2600 {
            log.now = update;
            seq.update(&mut log);
        }
        let expected = match key {
            3 | 4 => 4,
            5 => 3,
            _ => return Err("unexpected creation cue".into()),
        };
        if log.recs.len() != expected {
            return Err(format!("creation cue {key} played {} voices", log.recs.len()));
        }
        let mut voices = Vec::new();
        for r in log.recs {
            let index = (0..bank.sample_count())
                .find(|&i| bank.sample(i).is_some_and(|s| s.adpcm_off == r.adpcm_off))
                .ok_or("unknown creation sample")?;
            let src = score.sources[usize::from(index)];
            let mut v = (*sources.get(&src.table_off).ok_or("missing creation sample")?).clone();
            let sample = &waves.samples[v.source];
            v.source = set.samples.iter().position(|s| s == sample).unwrap_or_else(|| {
                set.samples.push(sample.clone());
                set.samples.len() - 1
            });
            v.starts_after = r.start;
            v.released_after = Some(r.released.ok_or("creation voice did not end")? - r.start);
            v.looped = src.looped;
            v.pitch_q12 = r.pitch;
            v.left = r.left;
            v.right = r.right;
            curves.insert((set.effects.len(), voices.len()), r);
            voices.push(v);
        }
        // Private IDs in the voice lane. Farore already needs five of the six
        // world voices for the flight and dash when the two magic notes start.
        set.effects.push((0x6400 | u16::from(key), voices));
    }
    Ok(())
}
