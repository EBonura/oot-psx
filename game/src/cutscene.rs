//! A ROM cutscene script played over live gameplay (`Cutscene_UpdateScripted`, z_demo.c): the scene, its actors and Link stay as
//! they are while the script's clock runs, its camera splines own the view (`Camera_Demo1`), its player cues move Link
//! (`Player_UpdateCutscene`), its actor cues are read by the actor they drive, its text commands open boxes that hold the clock
//! (`CutsceneCmd_Text`) and its `CS_MISC_STOP_CUTSCENE` entry ends it.
//!
//! The cook keeps two views of one script (`oot-extract`): the OTCM blob (camera points, player and actor cues, the reader in
//! `titlecam.rs`) and the script's own big-endian bytes, scanned here for the commands the OTCM leaves out. Text uses the
//! caller's message box (the opened id is handed back), so the box looks and advances like any other.
//!
//! Used by Saria's greeting outside Link's House (`gKokiriForestSariaGreetingCs`, z_en_sa.c); written for any script of the same
//! shape (the Great Deku Tree's ending speech runs on it next).
#[allow(unused_imports)]
use crate::{collision::Col, fixed, player::{Action, Input, Player}, skeleton::Skm, titlecam::{self, SplineState, TitleCam}};
use psx_gte::math::Mat3I16;
use psx_math::Wide;

/// Steps a cutscene camera `spline` for clock frame `clock`, as the N64 times it: `CutsceneCmd_UpdateCamEyeSpline` (z_demo.c)
/// applies a shot only once `curFrame > startFrame`, and `Camera_Demo1` then steps it once a game frame, so the camera at clock
/// F is the spline stepped through F - 1. Clock 0 starts the first shot (its first point) and clock 1 holds it, so a shot from
/// frame 0 has F steps at clock F as on the N64. Measured against retail RAM over the nightmare, the flight and Link's House.
pub fn camera_step(camera: &TitleCam, spline: &mut SplineState, clock: u32) {
    if clock != 1 {
        camera.step(spline, clock.saturating_sub(1));
    }
}

/// `CS_CMD_TEXT` (0x13), `CS_CMD_MISC` (3) and `CS_MISC_STOP_CUTSCENE` (0x0C), `include/cutscene.h`.
const CMD_TEXT: u32 = 0x13;
const CMD_MISC: u32 = 3;
const MISC_STOP: u16 = 0x0C;
/// `CS_CMD_DESTINATION` (0x3E8) and `CS_TEXT_CHOICE` (1), `include/cutscene.h`.
const CMD_DESTINATION: u32 = 0x3E8;
const TEXT_CHOICE: u16 = 1;
/// `CS_CMD_TRANSITION` (0x2D), `CS_CMD_RUMBLE_CONTROLLER` (9), `CS_CMD_LIGHT_SETTING` (4) and the music commands `CS_CMD_START_SEQ`
/// (0x56), `CS_CMD_STOP_SEQ` (0x57), `CS_CMD_FADE_OUT_SEQ` (0x7C), `include/cutscene.h`.
const CMD_TRANSITION: u32 = 0x2D;
const CMD_RUMBLE: u32 = 9;
const CMD_LIGHT_SETTING: u32 = 4;
const CMD_START_SEQ: u32 = 0x56;
const CMD_STOP_SEQ: u32 = 0x57;
const CMD_FADE_OUT_SEQ: u32 = 0x7C;
/// `CS_TRANS_TRIGGER_INSTANCE` (9): starts the scene's own transition, no fill (`CutsceneCmd_Transition`).
pub const TRANS_TRIGGER_INSTANCE: u16 = 9;
/// `CS_FADE_OUT_FANFARE` (3): a `CS_CMD_FADE_OUT_SEQ` on the fanfare player.
const FADE_OUT_FANFARE: u16 = 3;
/// The sequence ids of `include/tables/sequence_table.h` the slice's scripts start or stop.
pub const NA_BGM_TITLE: u16 = 30;
pub const NA_BGM_LINK_HOUSE: u16 = 31;
pub const NA_BGM_OPENING_GANON: u16 = 35;
pub const NA_BGM_SPIRITUAL_STONE: u16 = 50;
pub const NA_BGM_KOKIRI: u16 = 60;
pub const NA_BGM_NAVI_OPENING: u16 = 74;
pub const NA_BGM_DEKU_TREE_CS: u16 = 75;

/// A script's music command that acts on a frame (`CutsceneCmd_StartSequence`, `_StopSequence`, `_FadeOutSequence`, z_demo.c: each when
/// `curFrame == startFrame`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sequence {
    /// `Audio_PlaySequenceInCutscene(seqIdPlusOne - 1)`: the sequence id.
    Start(u16),
    /// `Audio_StopSequenceInCutscene(seqIdPlusOne - 1)`: the sequence id.
    Stop(u16),
    /// `CS_CMD_FADE_OUT_SEQ`: the main music fades out over `endFrame - startFrame` frames (the fanfare player's is left out).
    FadeOut(u16),
}

/// The colour of a script's screen fill (`envCtx.screenFillColor`, `CutsceneCmd_Transition`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillColor {
    Black,
    /// 160, 160, 160.
    Gray,
    Blue,
    Red,
    Green,
}

/// A script's controller rumble (`CutsceneCmd_RumbleController` -> `Rumble_Request(0, sourceStrength, duration, decreaseRate)`).
pub use crate::rumble::Rumble;

/// One script: its OTCM view and its command bytes.
pub struct Script<'a> {
    pub camera: TitleCam<'a>,
    pub commands: Commands<'a>,
}

/// A script's own big-endian command stream (the `CutsceneData` words), read for the commands the OTCM view leaves out. Shared by
/// every script player: the cutscenes over live play here and the Deku Tree's speech (`treemouth_bank.rs`). One source, inlined
/// into each owner image that plays a script (the Camera's and Bg_Treemouth's), so the resident image carries none of it.
#[derive(Clone, Copy)]
pub struct Commands<'a> {
    bytes: &'a [u8],
}

/// A text command's entry: the text id and its frame window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub id: u16,
    pub start: u16,
    pub end: u16,
}

impl<'a> Script<'a> {
    /// Both blobs parse and the command stream ends where it should.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
    pub fn new(otcm: &'a [u8], bytes: &'a [u8]) -> Option<Self> {
        Some(Self { camera: TitleCam::new(otcm)?, commands: Commands::new(bytes)? })
    }

    /// The text entry live at `frame`.
    #[inline(always)]
    pub fn text(&self, frame: u32) -> Option<Text> {
        self.commands.text(frame)
    }

    /// The frame of the script's `CS_MISC_STOP_CUTSCENE` entry.
    #[inline(always)]
    pub fn stop_frame(&self) -> Option<u16> {
        self.commands.stop_frame()
    }
}

impl<'a> Commands<'a> {
    /// The stream parses command by command up to its end word.
    #[inline(always)]
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        let s = Self { bytes };
        let mut off = 8usize;
        while let Some((_, next)) = s.command(off) {
            off = next;
        }
        (bytes.get(off..off + 4)? == [0xFF; 4]).then_some(s)
    }

    /// A stream already checked by `new` (a bank that validated its parts when it was built).
    pub const fn checked(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// The command at byte `off`: its id and the offset just past it (sizes as `CutsceneCmd_*` reads them); `None` at the end word
    /// or on a malformed stream.
    #[inline(always)]
    fn command(&self, off: usize) -> Option<(u32, usize)> {
        let b = self.bytes;
        let cmd = be_word(b, off)?;
        if cmd == u32::MAX {
            return None;
        }
        // Bit n of each mask is command n + 1 (1, 2, 5, 6: the camera splines; 7, 8: two fixed 28-byte commands). Masks and not a
        // match: inlined into an owner image, a match on the id compiled to a jump table in resident .data (its address split across
        // a hoisted HI16 and two LO16s, which the image's relocation pass refuses).
        let small = cmd.wrapping_sub(1);
        let next = if small < 8 && (0b0011_0011u32 >> small) & 1 != 0 {
            let mut end = off + 12;
            loop {
                let flag = *b.get(end)?;
                b.get(end..end + 16)?;
                end += 16;
                if flag == 0xFF {
                    break;
                }
            }
            end
        } else if cmd == 0x3E8 || cmd == 0x2D {
            off + 16
        } else if small < 8 && (0b1100_0000u32 >> small) & 1 != 0 {
            off + 28
        } else {
            let n = be_word(b, off + 4)? as usize;
            off.checked_add(8 + n.checked_mul(if matches!(cmd, 9 | 0x8C | CMD_TEXT) { 12 } else { 48 })?)?
        };
        b.get(off..next)?;
        Some((cmd, next))
    }

    /// The next row (`size` bytes) of a command `want` from the cursor `(command offset, row offset)`, in script order.
    #[inline(always)]
    fn next_row(&self, want: u32, size: usize, at: &mut (usize, usize)) -> Option<&'a [u8]> {
        loop {
            let (cmd, next) = self.command(at.0)?;
            if cmd == want {
                let row = at.0 + 8 + at.1;
                if row + size <= next {
                    at.1 += size;
                    return self.bytes.get(row..row + size);
                }
            }
            *at = (next, 0);
        }
    }

    /// The text entry live at `frame` (`curFrame > startFrame && curFrame <= endFrame`, the later entry winning).
    #[inline(always)]
    pub fn text(&self, frame: u32) -> Option<Text> {
        let mut result = None;
        let mut at = (8, 0);
        while let Some(row) = self.next_row(CMD_TEXT, 12, &mut at) {
            let (id, start, end) = (be_half(row, 0), be_half(row, 2), be_half(row, 4));
            if id != 0xFFFF && frame > start as u32 && frame <= end as u32 {
                result = Some(Text { id, start, end });
            }
        }
        result
    }

    /// The frame of the script's `CS_MISC_STOP_CUTSCENE` entry.
    #[inline(always)]
    pub fn stop_frame(&self) -> Option<u16> {
        self.misc_window(MISC_STOP).map(|w| w.0)
    }

    /// The first `CS_CMD_MISC` entry of `kind` (`CutsceneMiscType`): its start and end frames (`CutsceneCmd_Misc` acts from
    /// `startFrame` while `curFrame < endFrame`, once on the first frame for the one-shot kinds).
    #[inline(always)]
    pub fn misc_window(&self, kind: u16) -> Option<(u16, u16)> {
        let mut at = (8, 0);
        while let Some(row) = self.next_row(CMD_MISC, 48, &mut at) {
            if be_half(row, 0) == kind {
                return Some((be_half(row, 2), be_half(row, 4)));
            }
        }
        None
    }

    /// The first `CS_CMD_MISC` entry of `kind` that starts on a frame from `from` up to `to`.
    #[inline(always)]
    pub fn misc_started(&self, kind: u16, from: u32, to: u32) -> Option<u32> {
        let mut at = (8, 0);
        while let Some(row) = self.next_row(CMD_MISC, 48, &mut at) {
            let start = u32::from(be_half(row, 2));
            if be_half(row, 0) == kind && start >= from && start <= to {
                return Some(start);
            }
        }
        None
    }

    /// The `n`th text entry that opens a box (`textId != CS_TEXT_ID_NONE`), in script order.
    #[inline(always)]
    pub fn text_entry(&self, n: usize) -> Option<Text> {
        let mut at = (8, 0);
        let mut seen = 0;
        while let Some(row) = self.next_row(CMD_TEXT, 12, &mut at) {
            let (id, start, end) = (be_half(row, 0), be_half(row, 2), be_half(row, 4));
            if id != 0xFFFF {
                if seen == n {
                    return Some(Text { id, start, end });
                }
                seen += 1;
            }
        }
        None
    }

    /// The text a choice line `id` continues with for answer `choice` (`CutsceneCmd_Text`, `TEXT_STATE_CHOICE`: the first answer opens
    /// `altTextId1`, the second `altTextId2`; `CS_TEXT_ID_NONE` lets the clock go on).
    #[inline(always)]
    pub fn answer(&self, id: u16, choice: u8) -> Option<u16> {
        let mut at = (8, 0);
        while let Some(row) = self.next_row(CMD_TEXT, 12, &mut at) {
            if be_half(row, 0) == id && be_half(row, 6) == TEXT_CHOICE {
                return Some(be_half(row, if choice == 0 { 8 } else { 10 })).filter(|alt| *alt != 0xFFFF);
            }
        }
        None
    }

    /// The script's `CS_CMD_DESTINATION`: where it sends play (`CsDestination`) and the frame it does (`CutsceneCmd_Destination` acts
    /// when `curFrame == startFrame`).
    #[inline(always)]
    pub fn destination(&self) -> Option<(u16, u16)> {
        let mut off = 8usize;
        while let Some((cmd, next)) = self.command(off) {
            if cmd == CMD_DESTINATION {
                return Some((be_half(self.bytes, off + 8), be_half(self.bytes, off + 10)));
            }
            off = next;
        }
        None
    }

    /// The music command acting on `frame` (the last in script order wins).
    #[inline(always)]
    pub fn sequence(&self, frame: u32) -> Option<Sequence> {
        let mut result = None;
        let mut off = 8usize;
        while let Some((cmd, next)) = self.command(off) {
            if cmd == CMD_START_SEQ || cmd == CMD_STOP_SEQ || cmd == CMD_FADE_OUT_SEQ {
                let mut row = off + 8;
                while row + 48 <= next {
                    let (id, start, end) = (be_half(self.bytes, row), be_half(self.bytes, row + 2), be_half(self.bytes, row + 4));
                    if u32::from(start) == frame {
                        if cmd == CMD_START_SEQ {
                            result = Some(Sequence::Start(id.wrapping_sub(1)));
                        } else if cmd == CMD_STOP_SEQ {
                            result = Some(Sequence::Stop(id.wrapping_sub(1)));
                        } else if id != FADE_OUT_FANFARE && start < end {
                            result = Some(Sequence::FadeOut(end - start));
                        }
                    }
                    row += 48;
                }
            }
            off = next;
        }
        result
    }

    /// The light setting a `CS_CMD_LIGHT_SETTING` entry starting at `frame` switches the scene to (`CutsceneCmd_SetLightSetting`:
    /// `lightSettingOverride = settingPlusOne - 1`, blend 1).
    #[inline(always)]
    pub fn light_setting(&self, frame: u32) -> Option<u8> {
        let mut result = None;
        let mut at = (8, 0);
        while let Some(row) = self.next_row(CMD_LIGHT_SETTING, 48, &mut at) {
            if u32::from(be_half(row, 2)) == frame {
                result = Some(row[1].wrapping_sub(1));
            }
        }
        result
    }

    /// The `n`th `CS_CMD_LIGHT_SETTING` entry in script order: its start frame and the setting it switches to.
    #[inline(always)]
    pub fn light_entry(&self, n: usize) -> Option<(u16, u8)> {
        let mut at = (8, 0);
        let mut seen = 0;
        while let Some(row) = self.next_row(CMD_LIGHT_SETTING, 48, &mut at) {
            if seen == n {
                return Some((be_half(row, 2), row[1].wrapping_sub(1)));
            }
            seen += 1;
        }
        None
    }

    /// The rumble a `CS_CMD_RUMBLE_CONTROLLER` entry starting at `frame` asks for (`CutsceneCmd_RumbleController`).
    #[inline(always)]
    pub fn rumble(&self, frame: u32) -> Option<Rumble> {
        let mut result = None;
        let mut at = (8, 0);
        while let Some(row) = self.next_row(CMD_RUMBLE, 12, &mut at) {
            if u32::from(be_half(row, 2)) == frame {
                result = Some(Rumble { strength: row[6], duration: row[7], decrease: row[8] });
            }
        }
        result
    }

    /// The first frame a transition fills the screen (the earliest start of a command other than `CS_TRANS_TRIGGER_INSTANCE`).
    #[inline(always)]
    pub fn fill_start(&self) -> Option<u16> {
        let mut result: Option<u16> = None;
        let mut off = 8usize;
        while let Some((cmd, next)) = self.command(off) {
            let start = be_half(self.bytes, off + 10);
            if cmd == CMD_TRANSITION && be_half(self.bytes, off + 8) != TRANS_TRIGGER_INSTANCE && result.map_or(true, |r| start < r) {
                result = Some(start);
            }
            off = next;
        }
        result
    }

    /// The start frame of the script's first `CS_TRANS_TRIGGER_INSTANCE` (the scene's own transition starts).
    #[inline(always)]
    pub fn trigger_frame(&self) -> Option<u16> {
        let mut off = 8usize;
        while let Some((cmd, next)) = self.command(off) {
            if cmd == CMD_TRANSITION && be_half(self.bytes, off + 8) == TRANS_TRIGGER_INSTANCE {
                return Some(be_half(self.bytes, off + 10));
            }
            off = next;
        }
        None
    }

    /// The screen fill the transitions leave at clock time `t` (cutscene frame `<< 12`, plus a Q12 fraction between frames), or `None`
    /// before the first one starts. `CutsceneCmd_Transition` writes the fill on every frame inside a command's window
    /// (`Environment_LerpWeight(endFrame, startFrame, curFrame)`) and the fill stays as last written, so the command whose window
    /// was last reached wins (later in script order on a tie). `CS_TRANS_BLACK_FILL_OUT_TO_HALF` (the transition's black,
    /// `cutsceneTransitionControl = 255 - 155 * lerp`) counts as a black fill; `CS_TRANS_TRIGGER_INSTANCE` fills nothing.
    #[inline(always)]
    pub fn fill(&self, t: u32) -> Option<(FillColor, u8)> {
        let mut best: Option<(u32, FillColor, u8)> = None;
        let mut off = 8usize;
        while let Some((cmd, next)) = self.command(off) {
            if cmd == CMD_TRANSITION {
                let (kind, start, end) = (be_half(self.bytes, off + 8), u32::from(be_half(self.bytes, off + 10)), u32::from(be_half(self.bytes, off + 12)));
                let at = t.min(end << 12);
                if kind != TRANS_TRIGGER_INSTANCE && t >= start << 12 && best.map_or(true, |b| at >= b.0) {
                    // 255 * lerp, lerp = (at - start) / (end - start), 1 for an empty window.
                    let span = end.saturating_sub(start) << 12;
                    let rise = if span == 0 { 255 } else { (at - (start << 12)) * 255 / span };
                    // Bit n of each mask is type n (`CutsceneTransitionType`). Masks and not a match: inlined into an owner image, a match
                    // on the type compiles to a table in resident .data (see `command`).
                    let bit = 1u32 << (kind & 31);
                    let color = if bit & 0b10_0010 != 0 {
                        FillColor::Gray
                    } else if bit & 0b100_0100 != 0 {
                        FillColor::Blue
                    } else if bit & 0b1000_1000 != 0 {
                        FillColor::Red
                    } else if bit & 0b1_0001_0000 != 0 {
                        FillColor::Green
                    } else {
                        FillColor::Black
                    };
                    // Fills in (1, 2, 7, 8, 11) rise with the lerp, fills out fall; 12 falls to 100, 13 rises from 100.
                    let alpha = if bit & 0b1001_1000_0110 != 0 {
                        rise
                    } else if kind == 12 {
                        255 - rise * 155 / 255
                    } else if kind == 13 {
                        100 + rise * 155 / 255
                    } else {
                        255 - rise
                    };
                    best = Some((at, color, alpha as u8));
                }
            }
            off = next;
        }
        best.map(|b| (b.1, b.2))
    }
}

/// Gate builds only: what the scripts' own commands did, for the journeys. Word 0: the last screen fill drawn (`beat << 16 | gray << 8
/// | alpha`); word 1: the last music command (`beat << 24 | kind << 16 | sequence id`, kind 1 start, 2 stop, 3 fade out with the
/// fade's frames for the id); word 2: the destination a beat ran to (`beat << 24 | CsDestination << 16 | frame`); word 3: the
/// rumble requests acted on. Beats are numbered as `OOT_CS_FRAME`'s (1 nightmare, 2 flight, 3 house sleep, 4 wake-up).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_CS_EVENT: [u32; 4] = [0; 4];

/// Act on the music and rumble commands of `script` on every frame from `*acted` up to `frame` (`CutsceneCmd_StartSequence`,
/// `_StopSequence`, `_FadeOutSequence`, `CutsceneCmd_RumbleController`: each acts when `curFrame == startFrame`, so a frame the
/// clock crossed between two pictures still acts). `beat` names the beat in `OOT_CS_EVENT`. Inlined into each owner image that
/// plays a script.
/// Gate builds collect sequence and rumble receipts, so share one resident copy across owners.
#[cfg_attr(not(feature="gatelock"),inline(always))]
#[cfg_attr(feature="gatelock",inline(never))]
pub fn events(script: &Commands, acted: &mut u32, frame: u32, beat: u32) {
    while *acted <= frame {
        let f = *acted;
        *acted += 1;
        if let Some(s) = script.sequence(f) {
            mark_sequence(beat, s);
            #[cfg(not(test))]
            match s {
                Sequence::Start(id) => crate::music::play_sequence(id),
                Sequence::Stop(_) => crate::music::stop_now(),
                // The port's music fades in 180 Hz updates, nine to a cutscene frame.
                Sequence::FadeOut(frames) => crate::music::stop(frames.saturating_mul(9)),
            }
        }
        if let Some(new) = script.rumble(f) {
            mark_rumble();
            crate::rumble::request(new);
        } else {
            crate::rumble::step();
        }
    }
}

/// The motor off when a beat ends or is skipped (`Rumble_Reset` on a scene change).
#[inline(never)]
pub fn rumble_off() {
    crate::rumble::reset();
}

/// Gate builds: the fill a beat drew (`OOT_CS_EVENT` word 0).
#[inline(never)]
pub fn mark_fill(_beat: u32, _gray: bool, _alpha: u8) {
    #[cfg(feature = "gatelock")]
    unsafe { OOT_CS_EVENT[0] = _beat << 16 | u32::from(_gray) << 8 | u32::from(_alpha) };
}

/// Gate builds: a music command a beat acted on (`OOT_CS_EVENT` word 1).
#[inline(never)]
pub fn mark_sequence(_beat: u32, _s: Sequence) {
    #[cfg(feature = "gatelock")]
    unsafe {
        OOT_CS_EVENT[1] = _beat << 24 | match _s {
            Sequence::Start(id) => 1 << 16 | u32::from(id),
            Sequence::Stop(id) => 2 << 16 | u32::from(id),
            Sequence::FadeOut(frames) => 3 << 16 | u32::from(frames),
        };
    }
}

/// Gate builds: the destination a beat ran to and its frame (`OOT_CS_EVENT` word 2).
#[inline(never)]
pub fn mark_destination(_beat: u32, _dest: u16, _frame: u32) {
    #[cfg(feature = "gatelock")]
    unsafe { OOT_CS_EVENT[2] = _beat << 24 | u32::from(_dest & 0xFF) << 16 | (_frame & 0xFFFF) };
}

/// Gate builds: one more rumble request acted on (`OOT_CS_EVENT` word 3).
#[inline(never)]
fn mark_rumble() {
    #[cfg(feature = "gatelock")]
    unsafe { OOT_CS_EVENT[3] += 1 };
}

#[inline(always)]
fn be_word(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

#[inline(always)]
fn be_half(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}

/// A script playing: its clock, the camera spline state and what the player cue and text last were.
pub struct Play<'a> {
    pub script: Script<'a>,
    /// `csCtx.curFrame`.
    pub frame: u32,
    spline: SplineState,
    /// The player cue id Link last took (0: none yet).
    cue: u16,
    seen_text: u16,
    stop: u32,
    /// The stop entry was reached (`CS_STATE_STOP`): the caller hands play back.
    pub stopped: bool,
    /// The letterbox lines (`CutsceneHandler_StartScript`: `Letterbox_SetSizeTarget(32)`; `Letterbox_Update` moves 10 lines a tick).
    pub letterbox: u8,
    /// The cutscene camera's view after the last tick: rotation, translation and projection plane (`Camera_Demo1`,
    /// [`titlecam::cutscene_view`]). A shot of the player-relative commands (5 and 6) is turned by Link's yaw and moved to his
    /// position.
    pub view: (Mat3I16, [i32; 3], u16),
    /// Link's position (units) and yaw for the player-relative shots; the caller sets it before each tick.
    pub player: ([i32; 3], i16),
    /// The actor that walks its own cue ([`Play::actor_walk`]): position and velocity (units, Q12) and the cue it last read.
    walker: Option<[i32; 3]>,
    walker_velocity: [i32; 3],
    walker_cue: Option<titlecam::PlayerCommand>,
    /// Link runs an action of his own and the script's player cue neither places nor walks him yet (the blue warp's arrival,
    /// `Player_Action_BlueWarpArrive`, until he has landed): the player code moves him as with no cue.
    pub player_own_action: bool,
}

// The player runs in the Villager owner (`scene_actors::villager`, the greeting root): the script's camera is a camera of its own
// (`Camera_Demo1`), and the owner is live in every scene these scripts play in (the overworld scenes with the Forest kit).
impl<'a> Play<'a> {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
    pub fn start(script: Script<'a>) -> Self {
        let stop = script.stop_frame().map_or(script.camera.total_frames(), u32::from);
        let mut play = Self { script, frame: 0, spline: SplineState::new(), cue: 0, seen_text: 0, stop, stopped: false, letterbox: 0, view: (Mat3I16::IDENTITY, [0; 3], 0),
            player: ([0; 3], 0), walker: None, walker_velocity: [0; 3], walker_cue: None, player_own_action: false };
        play.look();
        play
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
    fn look(&mut self) {
        // The shot the spline is in is the one applied at the frame before the clock's (`camera_step`).
        self.view = titlecam::cutscene_view(&self.script.camera, self.frame.saturating_sub(1), &self.spline, self.player.0, self.player.1);
    }

    /// One 20 Hz tick of the clock. `box_open`: the text box a text command opened is still up. Returns the id of a text command
    /// that starts this tick (the caller opens its box). As `CutsceneCmd_Text`, the clock holds at a text entry's end frame while
    /// its box is up, and the camera holds with it.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_villager.text")]
    pub fn tick(&mut self, box_open: bool) -> Option<u16> {
        if self.stopped {
            return None;
        }
        self.letterbox = (self.letterbox + 10).min(crate::talk_math::LETTERBOX_LARGE);
        let text = self.script.text(self.frame);
        let mut open = None;
        if let Some(t) = text {
            if t.id != self.seen_text {
                self.seen_text = t.id;
                open = Some(t.id);
            }
        }
        let hold = text.map_or(false, |t| self.frame >= t.end as u32 && (box_open || open.is_some()));
        // A text the player has not closed holds the script's clock (CutsceneCmd_Text: csCtx->curFrame--), but not its camera:
        // Camera_Demo1 keeps its own keyframe and curFrame and runs func_800BB2B4 on every camera update, so the spline plays on
        // (and then holds its end) while the box is up.
        camera_step(&self.script.camera, &mut self.spline, self.frame);
        self.look();
        if !hold {
            self.frame += 1;
        }
        if self.frame >= self.stop {
            self.stopped = true;
        }
        open
    }

    /// Actor cue `channel` at the clock (`csCtx.actorCues[channel]`): position (units), yaw, cue id, its start and end frames.
    pub fn actor_cue(&self, channel: u16) -> Option<([i32; 3], i16, u16, u32, u32)> {
        self.script.camera.actor_cue_window(channel, self.frame)
    }

    /// Navi's cue at the clock (channel 8), for `Navi::cue`.
    #[inline(always)]
    pub fn navi_cue(&self) -> Option<([i32; 3], u16)> {
        self.actor_cue(8).map(|(pos, _, id, _, _)| (pos, id))
    }

    /// One tick of an actor that walks actor cue `channel` by velocity, as Saria does (`EnSa_Update` then `EnSa_HandleCutscene`,
    /// z_en_sa.c): the velocity the last tick set moves her first; she is put at the start of the first cue she reads; each tick
    /// her cue's `(endPos - startPos) / (endFrame - startFrame)` becomes her velocity while `curFrame < endFrame`, zero after. So
    /// a cue moves her for one frame fewer than it lasts (its first frame belongs to the cue before) and she stops short of its end
    /// point, where the script's camera frames her; a held clock keeps her moving. Returns her position (units), yaw and cue id.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
    pub fn actor_walk(&mut self, channel: u16) -> Option<([i32; 3], i16, u16)> {
        let v = self.walker_velocity;
        if let Some(p) = self.walker.as_mut() {
            *p = [p[0] + v[0], p[1] + v[1], p[2] + v[2]];
        }
        if let Some(c) = self.script.camera.actor_command(channel, self.frame) {
            self.walker_cue = Some(c);
        }
        let c = self.walker_cue?;
        let p = *self.walker.get_or_insert([c.from[0] << 12, c.from[1] << 12, c.from[2] << 12]);
        let duration = i32::from(c.end.wrapping_sub(c.start).max(1));
        self.walker_velocity = if self.frame < u32::from(c.end) {
            [0, 1, 2].map(|i| ((c.to[i] - c.from[i]) << 12) / duration)
        } else {
            [0; 3]
        };
        Some(([p[0] >> 12, p[1] >> 12, p[2] >> 12], c.yaw, c.id))
    }

    /// Link under the script's player cues ([`player_cue_tick`]).
    #[inline(always)]
    pub fn player_tick(&mut self, player: &mut Player, col: Option<&Col>, model: &Skm, dynamic: Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>,
        scene: crate::scene_runtime::SceneId) {
        let command = if self.player_own_action { None } else { self.script.camera.player_command(self.frame) };
        player_cue_tick(&mut self.cue, command, self.frame, player, col, model, dynamic, scene);
    }
}

/// `Player_UpdateCutscene` for the walking cues, shared by every script player (the cutscenes over live play here, the Deku Tree's
/// speech in `tree_sequence.rs`). A new cue (`func_80852C50`) whose action walks (cues 1, 2 and 4, `PLAYER_CSACTION_3` and `_4` in
/// `sCueToCsActionMap`) puts Link at its start only when he stands still and is more than 50 units or a quarter turn off it
/// (`func_80852A54`); any other cue with an action puts him there outright and stops him (`func_808529D0`, then the action's init,
/// which zeroes the speed). The walking cues then take him to the end point at the speed that arrives on its end frame
/// (`func_80845964`; cue 4 slows to a stop), others hold him. The player code runs with no input (`Action::Cutscene`). `cue` is the
/// cue id Link last took (0: none yet).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(test, allow(unused_variables))]
pub fn player_cue_tick(cue: &mut u16, command: Option<titlecam::PlayerCommand>, frame: u32, player: &mut Player, col: Option<&Col>, model: &Skm,
    dynamic: Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>, scene: crate::scene_runtime::SceneId) {
    if let Some(c) = command {
        let walks = matches!(c.id, 1 | 2 | 4);
        if *cue != c.id {
            let p = player.pos_units();
            let d = [c.from[0] - p[0], c.from[1] - p[1], c.from[2] - p[2]];
            let place = if walks {
                player.speed_xz == 0 && (Wide::mul(d[0], d[0]).mul_add(d[1], d[1]).mul_add(d[2], d[2]) > Wide::of(2500)
                    || c.yaw.wrapping_sub(player.shape_yaw).unsigned_abs() > 0x4000)
            } else {
                // The cues whose action is negative in `sCueToCsActionMap` neither place nor stop him.
                !matches!(c.id, 13 | 25 | 29 | 30 | 31 | 42 | 44 | 45 | 57 | 58)
            };
            if !walks && place {
                player.speed_xz = 0;
            }
            if place {
                // func_808529D0: child Link in Kokiri Forest is set one unit lower.
                let lower = i32::from(scene == crate::scene_runtime::SceneId::Kokiri);
                player.set_pos_units([c.from[0], c.from[1] - lower, c.from[2]]);
                player.yaw = c.yaw;
                player.shape_yaw = c.yaw;
            }
            *cue = c.id;
        }
        let speed = player.speed_xz;
        player.action = Action::Cutscene;
        #[cfg(not(test))]
        crate::scene_actors::calls::oot_player_call_tick(player, &Input::default(), 0, col, model, None, None, None, dynamic, None, None);
        player.speed_xz = speed;
        player.action = Action::Cutscene;
        if walks && (c.id != 4 || speed != 0) {
            let p = player.pos_units();
            let dx = c.to[0] - p[0];
            let dz = c.to[2] - p[2];
            let distance = fixed::isqrt(dx * dx + dz * dz);
            let remaining = c.end as i32 - frame as i32 + 1;
            let from_dx = c.to[0] - c.from[0];
            let from_dz = c.to[2] - c.from[2];
            let stop = if c.id == 4 { (fixed::isqrt(from_dx * from_dx + from_dz * from_dz) * 16) / (9 * (c.end - c.start).max(1) as i32) } else { 0 };
            let target = if stop >= remaining { 0 } else { distance * fixed::ONE * 2 / (3 * (remaining - stop + i32::from(c.id == 4))) };
            fixed::asym_step_to(&mut player.speed_xz, target, 2 * fixed::ONE, 3 * fixed::ONE / 2);
            if target != 0 {
                fixed::scaled_step_to_s(&mut player.yaw, fixed::yaw_of(dx, dz), 2000);
            }
        } else {
            fixed::asym_step_to(&mut player.speed_xz, 0, 2 * fixed::ONE, 3 * fixed::ONE / 2);
        }
        // Cue 40, PLAYER_CSACTION_48: func_80852450 processes D_808551F0 only
        // during clink_demo_koutai, never during the following wait loop.
        // The init and the first animation update run on start + 1.
        if c.id == 40 && matches!(frame - u32::from(c.start), 15 | 33) {
            player.cue_footfall();
        }
        let want = if player.speed_xz != 0 { crate::player::ANIM_WALK } else { crate::player::ANIM_IDLE };
        if player.anim.anim != want {
            player.anim.play_loop(model, want);
        }
        player.anim.update();
    } else {
        player.speed_xz = 0;
        player.action = Action::Cutscene;
        #[cfg(not(test))]
        crate::scene_actors::calls::oot_player_call_tick(player, &Input::default(), 0, col, model, None, None, None, dynamic, None, None);
        player.anim.update();
    }
}

/// The Deku Tree's talk (`tree_sequence.rs`): its letterbox lines, as [`Play::letterbox`] (they go again once it stops), and whether it
/// hides the HUD.
pub static mut TREE_BARS: (u8, bool) = (0, false);

/// The frame's interface while a script plays, the Deku Tree's talk among them: the camera's, with the cutscene's letterbox and no HUD (`CutsceneHandler_StartScript`:
/// `Interface_ChangeHudVisibilityMode(HUD_VISIBILITY_NOTHING)`, `Letterbox_SetSizeTarget(32)`).
#[inline(never)]
#[optimize(size)]
pub fn letterbox(play: Option<&Play>, camera: crate::talk_math::Interface) -> crate::talk_math::Interface {
    let mut i = camera;
    // SAFETY: single-threaded.
    let (lines, hidden) = unsafe { TREE_BARS };
    i.letterbox = i.letterbox.max(lines);
    i.hidden |= hidden;
    if let Some(p) = play {
        i.letterbox = i.letterbox.max(p.letterbox);
        i.hidden = !p.stopped;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aligned(path: &str) -> &'static [u8] {
        let data = std::fs::read(path).unwrap();
        let words: Vec<u32> = data.chunks(4).map(|b| { let mut w = [0u8; 4]; w[..b.len()].copy_from_slice(b); u32::from_le_bytes(w) }).collect();
        let words = Box::leak(words.into_boxed_slice());
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), data.len()) }
    }

    fn commands(name: &str) -> Commands<'static> {
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        Commands::new(aligned(&format!("{root}/{name}"))).expect("script parses")
    }

    /// The nightmare's 23 fills (black cuts between the shots, the gray at its end) read from the script give the screen the
    /// port's former table of the same commands did, to one step of alpha; its music, rumble, drawbridge flag and destination.
    #[test]
    fn nightmare_script_commands() {
        let c = commands("scenes/spot00_intro_nightmare.ocs");
        const OLD: [(u16, u16); 23] = [
            (20 | 1 << 12, 27), (0, 1), (490 | 2 << 12, 500), (55, 60), (60 | 1 << 12, 65), (67, 70),
            (70 | 1 << 12, 76), (125, 130), (130 | 1 << 12, 134), (137, 140), (140 | 1 << 12, 146),
            (276, 280), (280 | 1 << 12, 286), (316, 322), (318 | 1 << 12, 323), (378, 382),
            (378 | 1 << 12, 383), (408, 412), (408 | 1 << 12, 413), (215, 220), (220 | 1 << 12, 225),
            (435, 440), (440 | 1 << 12, 445),
        ];
        for now in (0..540u32 << 12).step_by(1024) {
            let mut best = (0u32, false, 0u32);
            for &(a, end) in OLD.iter() {
                let (start, kind) = ((a & 0xfff) as u32, a >> 12);
                let at = now.min(end as u32 * 4096);
                if now < start * 4096 || at < best.0 {
                    continue;
                }
                let span = (end as u32 - start).max(1) * 4096;
                let lerp = ((at - start * 4096) * 256 / span).min(256);
                best = (at, kind == 2, if kind == 1 { 256 - lerp } else { lerp });
            }
            let (color, alpha) = c.fill(now).expect("a fill from frame 0");
            assert_eq!(color == FillColor::Gray, best.1, "colour at {now:#x}");
            assert!((alpha as i32 - (best.2 * 255 / 256) as i32).abs() <= 1, "alpha at {now:#x}: {alpha} vs {}", best.2 * 255 / 256);
        }
        assert_eq!(c.sequence(330), Some(Sequence::Start(NA_BGM_OPENING_GANON)));
        assert_eq!(c.sequence(329), None);
        assert_eq!(c.destination(), Some((0x0B, 540)));
        assert_eq!(c.misc_window(3), Some((10, 11)));
        // The lightning's six entries, two a strike.
        let strikes: Vec<u32> = (0..540).filter_map(|f| c.misc_started(2, f, f)).collect();
        assert_eq!(strikes, [20, 24, 163, 166, 370, 374]);
        assert_eq!(c.rumble(20), Some(Rumble { strength: 255, duration: 5, decrease: 100 }));
        assert!(c.rumble(440).is_some() && c.rumble(21).is_none());
        // Full for the request's five frames, then 155, 55, 0 (sys_rumble.c RumbleMgr_Update).
        let mut acted = 0;
        let mut levels = Vec::new();
        for frame in 19..30 {
            events(&c, &mut acted, frame, 1);
            levels.push(crate::rumble::strength());
        }
        assert_eq!(levels, [0, 255, 255, 255, 255, 255, 255, 155, 55, 0, 0]);
    }

    /// The Navi flight: the Deku Tree's two lines, its music stopping at 192 and Navi's theme from 200, the gray flash over
    /// 195..216 (CS_TRANS_GRAY_FILL_IN then _OUT), the scene transition at 70 and CS_DEST_LINKS_HOUSE_INTRO at 940.
    #[test]
    fn navi_flight_script_commands() {
        let c = commands("scenes/spot04_navi_opening.ocs");
        assert_eq!(c.text_entry(0), Some(Text { id: 0x1099, start: 50, end: 60 }));
        assert_eq!(c.text_entry(1), Some(Text { id: 0x109A, start: 120, end: 150 }));
        assert_eq!(c.text_entry(2), None);
        assert_eq!(c.sequence(192), Some(Sequence::Stop(NA_BGM_DEKU_TREE_CS)));
        assert_eq!(c.sequence(200), Some(Sequence::Start(NA_BGM_NAVI_OPENING)));
        assert_eq!((c.trigger_frame(), c.fill_start()), (Some(70), Some(195)));
        assert_eq!(c.fill(194 << 12), None);
        assert_eq!(c.fill(195 << 12), Some((FillColor::Gray, 0)));
        assert_eq!(c.fill(199 << 12), Some((FillColor::Gray, 255)));
        assert_eq!(c.fill(208 << 12), Some((FillColor::Gray, 128)));
        assert_eq!(c.fill(300 << 12), Some((FillColor::Gray, 0)));
        assert_eq!(c.destination(), Some((0x0A, 940)));
    }

    /// Link's House: the sleep's three narration lines, its black falling to half over 55..81 and back over 230..301, and
    /// CS_DEST_HYRULE_FIELD_INTRO_DREAM at 280; the wake-up's four lines and its stop at 647.
    #[test]
    fn house_script_commands() {
        let c = commands("scenes/link_home_sleep.ocs");
        let ids: Vec<_> = (0..4).filter_map(|n| c.text_entry(n)).map(|t| (t.id, t.start, t.end)).collect();
        assert_eq!(ids, [(0x109D, 40, 50), (0x109E, 100, 120), (0x109F, 160, 165)]);
        assert_eq!(c.fill(54 << 12), None);
        assert_eq!(c.fill(55 << 12), Some((FillColor::Black, 255)));
        assert_eq!(c.fill(120 << 12), Some((FillColor::Black, 100)));
        assert_eq!(c.fill(301 << 12), Some((FillColor::Black, 255)));
        assert_eq!(c.destination(), Some((0x23, 280)));
        let c = commands("scenes/link_home_wakeup.ocs");
        let ids: Vec<_> = (0..5).filter_map(|n| c.text_entry(n)).map(|t| (t.id, t.start, t.end)).collect();
        assert_eq!(ids, [(0x1095, 160, 200), (0x1096, 250, 300), (0x1000, 550, 560), (0x1098, 570, 580)]);
        assert_eq!(c.stop_frame(), Some(647));
        assert_eq!(c.destination(), None);
    }

    /// The title: its light settings (1, 2 then 4 at 1505), the logo flags (CS_MISC_SET_CSFLAG_3 at 230, _4 at 1270), the music's
    /// fade over 1540..1640 and CS_DEST_TITLE_SCREEN_DEMO at 1600.
    #[test]
    fn title_script_commands() {
        let c = commands("title.ocs");
        assert_eq!((c.light_setting(0), c.light_setting(201), c.light_setting(1505), c.light_setting(1)), (Some(0), Some(1), Some(3), None));
        assert_eq!([0, 1, 2, 3].map(|n| c.light_entry(n)), [Some((0, 0)), Some((201, 1)), Some((1505, 3)), None]);
        assert_eq!((c.misc_window(0x1E), c.misc_window(0x1F)), (Some((230, 231)), Some((1270, 1271))));
        assert_eq!(c.sequence(1540), Some(Sequence::FadeOut(100)));
        assert_eq!(c.destination(), Some((0x68, 1600)));
    }

    #[test]
    fn bridge_keeps_cue_height_and_plays_both_retreat_steps() {
        use crate::scene_runtime::SceneId;
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let model = Skm::new(aligned(&format!("{root}/link.skm"))).unwrap();
        let camera = aligned(&format!("{root}/scenes/spot10_cs4.otcm"));
        let commands = aligned(&format!("{root}/scenes/spot10_cs4.ocs"));
        let mut play = Play::start(Script::new(camera, commands).unwrap());
        let mut link = Player::new([0; 3], 0);
        let mut steps = Vec::new();
        for frame in 1..=930 {
            play.frame = frame;
            play.player_tick(&mut link, None, &model, None, SceneId::LostWoods);
            if link.take_step() {
                steps.push(frame);
                assert!(!link.take_step());
                // No message can hold the clock on either sound frame.
                assert!(play.script.text(frame).is_none());
            }
            match frame {
                1 => assert_eq!(link.pos_units(), [-875, -219, 1621]),
                801 => assert_eq!(link.pos_units(), [-1195, -220, 1667]),
                921 => assert_eq!(link.pos_units(), [-1527, -200, 1610]),
                _ => {}
            }
        }
        assert_eq!(steps, [815, 833]);

        // The greeting still gets child Link's one-unit Kokiri Forest adjustment.
        let camera = aligned(&format!("{root}/scenes/spot04_saria_greeting.otcm"));
        let commands = aligned(&format!("{root}/scenes/spot04_saria_greeting.ocs"));
        let mut greeting = Play::start(Script::new(camera, commands).unwrap());
        greeting.frame = 1;
        greeting.player_tick(&mut link, None, &model, None, SceneId::Kokiri);
        assert_eq!(link.pos_units(), [-30, 99, 1120]);
    }

    /// The cooked greeting: text 0x1001 from 250 to 260, the stop at 270, Saria on actor cue channel 1 from the village to the
    /// foot of Link's ladder, Link's first cue walking him out of the door.
    #[test]
    fn saria_greeting_script() {
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let otcm = aligned(&format!("{root}/scenes/spot04_saria_greeting.otcm"));
        let ocs = aligned(&format!("{root}/scenes/spot04_saria_greeting.ocs"));
        let script = Script::new(otcm, ocs).expect("greeting parses");
        assert_eq!(script.stop_frame(), Some(270));
        assert_eq!(script.text(251), Some(Text { id: 0x1001, start: 250, end: 260 }));
        assert_eq!(script.text(250), None);
        let first = script.camera.player_command(1).unwrap();
        assert_eq!((first.id, first.from, first.to), (1, [-30, 100, 1120], [-30, 100, 1025]));
        let mut play = Play::start(script);
        let mut opened = None;
        let mut box_open = false;
        let mut saria = None;
        let mut at_text = None;
        for _ in 0..400 {
            if let Some(id) = play.tick(box_open) { opened = Some(id); box_open = true; }
            saria = play.actor_walk(1);
            if opened.is_some() && at_text.is_none() { at_text = Some((play.spline.eye, play.spline.at, saria)); }
            if play.frame == 260 && box_open { box_open = false; } // the box closes at its end frame
            if play.stopped { break; }
        }
        assert_eq!(opened, Some(0x1001));
        assert!(play.stopped && play.frame == 270);
        // Saria's two running cues (70..80 to (-7,0,409), 80..241 to (-20,-74,822)) move her for 9 and 160 frames of their 10 and
        // 161, so she stops about 28 units short of the second cue's end point, cue 2 (talking) holding her there.
        let (pos, _, id) = saria.unwrap();
        assert_eq!((pos, id), ([-20, -73, 794], 2));
        // At the text the camera's spline has settled on its last points, eye (-21,-8,833) and at (-21,-69,771) at 41 degrees,
        // looking down at her 38 units ahead of the eye: she is in the shot (at her cue's end point she stood 11 units ahead, under
        // the eye, and only her upturned face showed).
        let (eye, at, walked) = at_text.unwrap();
        assert_eq!((eye.map(|v| v >> 4), at.map(|v| v >> 4)), ([-22, -9, 833], [-22, -69, 771]));
        let walked = walked.unwrap().0;
        assert!((eye[2] >> 4) - walked[2] > 30 && walked[2] > at[2] >> 4);
    }
}
