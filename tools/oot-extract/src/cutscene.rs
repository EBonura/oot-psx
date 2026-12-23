//! OTCM v1 writer -- the OoT title-screen **cutscene camera** (eye/at splines)
//! plus the player (Epona) cues, parsed from `spot00_scene`.
//!
//! The title intro flies the camera across Hyrule Field while Epona rides along
//! a scripted path. Both live in the `gHyruleFieldTitleScreenCs` cutscene, which
//! sits at a **fixed offset 0xA920** inside the decompressed `spot00_scene`
//! file (segment 2). This module walks the cutscene command stream there and
//! emits a PS1-native little-endian blob the runtime reads zero-copy
//! (`game/src/titlecam.rs`).
//!
//! This is a faithful Rust port of `tools/extract_cutscene.py` (camera splines)
//! and `tools/dump_actor_cues.py` (player cues) -- those two Python scripts are
//! the authoritative extraction algorithm and generated
//! `reference/psn00b-src/title_camera.h` + `title_path.h`.
//!
//! ## N64 source layout (big-endian; decomp `include/cutscene.h`)
//!
//! Cutscene script: a 2-word header `[totalEntries][endFrame]`, then a stream of
//! variable-size commands terminated by `0xFFFFFFFF`. The camera commands are:
//!
//! ```text
//! CS_CMD_CAM_EYE_SPLINE (0x0001) / CS_CMD_CAM_AT_SPLINE (0x0002)
//!   3-word header:
//!     word0 = cmd id (0x0001 / 0x0002)
//!     word1 = [u16 0x0001 | u16 startFrame]   (startFrame is the low half)
//!     word2 = [u16 endFrame | u16 0x0000]     (endFrame is the high half)
//!   then CutsceneCameraPoint[] (0x10 each) until continueFlag == -1:
//!     word0 = [s8 continueFlag | s8 cameraRoll | u16 nextPointFrame]
//!     word1 = f32 viewAngle   (FOV, degrees, IEEE-754)
//!     word2 = [s16 x | s16 y]
//!     word3 = [s16 z | s16 pad]
//!
//! CS_CMD_PLAYER_CUE (0x000A)
//!   2-word header: word0 = 0x000A, word1 = count
//!   then CsCmdActorCue[count] (0x30 = 12 words each):
//!     word0 = [u16 id | u16 startFrame]
//!     word1 = [u16 endFrame | s16 rotX]
//!     word2 = [s16 rotY | s16 rotZ]
//!     word3..5 = s32 startPos x,y,z
//!     word6..8 = s32 endPos   x,y,z
//!     word9..11 = unused
//! ```
//!
//! All other commands are skipped by size (mirroring `extract_cutscene.py`'s
//! `skip_command`) so the walker stays word-aligned and finds every spline.
//!
//! ## OTCM v1 output (little-endian, 4-byte aligned)
//!
//! ```text
//!   Header (24 B)
//!     0x00  u8[4]  magic "OTCM"
//!     0x04  u16    version (1)
//!     0x06  u16    num_segments
//!     0x08  u16    num_eye_points     (total across all segments)
//!     0x0A  u16    num_at_points
//!     0x0C  u16    num_player_cues
//!     0x0E  u16    num_actor_cues    (channel-8/Navi cues; zero in older blobs)
//!     0x10  u32    total_frames       (cutscene endFrame from the CS header)
//!     0x14  u32    reserved2
//!   SegDesc[num_segments] (16 B each)   -- one per camera shot
//!     0x00  u16    eye_start   (index into the eye-point pool)
//!     0x02  u16    eye_count
//!     0x04  u16    at_start    (index into the at-point pool)
//!     0x06  u16    at_count
//!     0x08  s32    start_frame
//!     0x0C  s32    end_frame
//!   CamPoint eye pool[num_eye_points] (16 B each)
//!   CamPoint at  pool[num_at_points]  (16 B each)   -- eye pool first, then at
//!     0x00  s16    x
//!     0x02  s16    y
//!     0x04  s16    z
//!     0x06  s8     roll        (degrees)
//!     0x07  u8     is_last     (1 = final point, CS_CAM_STOP)
//!     0x08  u16    frames      (nextPointFrame, interpolation duration)
//!     0x0A  u16    pad         (keeps fov 4-aligned)
//!     0x0C  s32    fov         (viewAngle * 4096, 20.12 fixed)
//!   PlayerCue[num_player_cues] (32 B each)
//!     0x00  s16    start_frame
//!     0x02  s16    end_frame
//!     0x04  s16    rot_y
//!     0x06  u16    pad
//!     0x08  s32    start_x, start_y, start_z
//!     0x14  s32    end_x, end_y, end_z
//!   ActorCue[num_actor_cues] (36 B each)
//!     0x00  s16    start_frame
//!     0x02  s16    end_frame
//!     0x04  s16    rot_y
//!     0x06  u16    cue id
//!     0x08  u16    channel
//!     0x0A  u16    reserved
//!     0x0C  s32    start_x, start_y, start_z
//!     0x18  s32    end_x, end_y, end_z
//! ```

use crate::n64::be_u32;
use crate::rom::{Rom, Segments};

/// Fixed offset of `gHyruleFieldTitleScreenCs` inside decompressed
/// `spot00_scene` (NTSC 1.2). Same constant as `extract_cutscene.py`.
const CS_OFFSET: usize = 0xA920;

/// Cutscene command ids (see decomp `include/cutscene.h`).
const CS_CMD_CAM_EYE_SPLINE: u32 = 0x0001;
const CS_CMD_CAM_AT_SPLINE: u32 = 0x0002;
const CS_CMD_CAM_EYE_REL_TO_PLAYER: u32 = 0x0005;
const CS_CMD_CAM_AT_REL_TO_PLAYER: u32 = 0x0006;
const CS_CMD_PLAYER_CUE: u32 = 0x000A;
/// `CS_CMD_MISC` (0x0003): 2-word header + `count` 12-word `CsCmdMisc` entries,
/// `w0 = [u16 type | u16 startFrame]`, `w1 = [u16 endFrame | u16 unused]`
/// (`include/cutscene_commands.h`, `CS_MISC`).
const CS_CMD_MISC: u32 = 0x0003;
/// `CS_MISC_SET_CSFLAG_3` / `_4` (`include/cutscene.h`, `CutsceneMiscType`):
/// `CutsceneCmd_Misc` sets cutscene flag 3 / 4 while `curFrame` is inside the
/// entry's frame window. The title-screen actor (`ovl_En_Mag`) polls flag 3 to
/// start its logo fade-in and flag 4 to start the fade-out.
const CS_MISC_SET_CSFLAG_3: u16 = 0x1E;
const CS_MISC_SET_CSFLAG_4: u16 = 0x1F;
const CS_CMD_END_OF_SCRIPT: u32 = 0xFFFF_FFFF;

/// Serialized record sizes (OTCM v1).
const HEADER_SIZE: usize = 24;
const SEGDESC_SIZE: usize = 16;
const CAMPOINT_SIZE: usize = 16;
const PLAYERCUE_SIZE: usize = 32;
const ACTORCUE_SIZE: usize = 36;

/// One parsed camera spline point (matches `CamSplinePoint` in title_camera.h).
struct CamPoint {
    x: i16,
    y: i16,
    z: i16,
    roll: i8,
    /// nextPointFrame: per-point interpolation duration.
    frames: u16,
    /// viewAngle * 4096 (20.12 fixed point), rounded from the ROM f32.
    fov: i32,
    is_last: bool,
}

/// One eye+at spline pair = one camera "shot".
struct Spline {
    start_frame: u16,
    end_frame: u16,
    /// Commands 5 and 6: the points are relative to the player. Stored as the sign bit of the
    /// segment's end frame, which `TitleCam::player_relative` reads.
    player_relative: bool,
    points: Vec<CamPoint>,
}

/// One player (Epona) cue (matches `PlayerCue` in title_path.h).
struct PlayerCue {
    /// CS actor-cue id; selects the En_Horse cutscene action (36 = move, 64 =
    /// warp+move, 65 = warp+rear). Drives whether the runtime snaps or chases.
    id: u16,
    start_frame: i16,
    end_frame: i16,
    rot_y: i16,
    start_x: i32,
    start_y: i32,
    start_z: i32,
    end_x: i32,
    end_y: i32,
    end_z: i32,
}

/// One non-player actor cue. For now we preserve channel 8, which is Navi in
/// the new-game intro scripts (`En_Elf` reads `csCtx.actorCues[8]`).
struct ActorCue {
    channel: u16,
    id: u16,
    start_frame: i16,
    end_frame: i16,
    rot_y: i16,
    start_x: i32,
    start_y: i32,
    start_z: i32,
    end_x: i32,
    end_y: i32,
    end_z: i32,
}

/// Parse the title cutscene from `spot00_scene` and emit an OTCM v1 blob.
///
/// Loads the scene file (Yaz0-decompressed by [`Rom::file_by_name`]), reads the
/// cutscene at [`CS_OFFSET`], collects every eye/at spline pair plus the player
/// cues, and serializes them. Returns `None` if the scene is missing, the
/// cutscene offset is out of range, or no camera splines were found.
pub fn extract_title_cam(rom: &Rom) -> Option<Vec<u8>> {
    let scene = rom.file_by_name("spot00_scene").ok()?;
    extract_cutscene_from(&scene, CS_OFFSET)
}

/// Fixed offset of `gDekuTreeIntroCs` inside decompressed `ydan_scene` (NTSC
/// 1.2), from `assets/xml/scenes/dungeons/ydan.xml`. The cutscene lives as data
/// in the scene file (the entrance-cutscene table references it by symbol), so
/// like the title cam it's a hard offset rather than a header command.
const DEKU_INTRO_CS_OFFSET: usize = 0xB640;

/// Fixed offset of `gKokiriForestIntroNaviFlyingCs` inside decompressed
/// `spot04_scene` (NTSC 1.2), from `assets/xml/scenes/overworld/spot04.xml`.
/// This is the new-game forest flythrough where Navi leaves the Deku Tree and
/// heads toward Link's house.
const KOKIRI_NAVI_CS_OFFSET: usize = 0xA6D0;
/// `gKokiriForestSariaGreetingCs` in `spot04_scene` (NTSC 1.2, `assets/xml/scenes/overworld/spot04.xml`): En_Sa's greeting on
/// Link's first arrival outside his house (`EnSa_Init`, `SARIA_TYPE_GREETING`).
const KOKIRI_SARIA_GREETING_CS_OFFSET: usize = 0x10E20;

/// Fixed offset of `gHyruleFieldIntroNightmareCs` inside decompressed
/// `spot00_scene` (NTSC 1.2), from `assets/xml/scenes/overworld/spot00.xml`.
/// Link's House sleep intro destinations here via
/// `CS_DEST_HYRULE_FIELD_INTRO_DREAM` / `CS_INDEX_0`.
const HYRULE_FIELD_INTRO_NIGHTMARE_CS_OFFSET: usize = 0x12400;

/// Extract the Deku Tree intro cutscene (`gDekuTreeIntroCs`) from `ydan_scene`
/// (bound at segment 2) into an OTCM v1 blob, using the same walker as the title
/// cam.
pub fn extract_scene_cutscene(segs: &Segments) -> Option<Vec<u8>> {
    let (scene, scene_off) = segs.resolve(0x0200_0000)?;
    if scene_off != 0 {
        return None;
    }
    extract_cutscene_from(scene, DEKU_INTRO_CS_OFFSET)
}

/// Extract Kokiri Forest's new-game Navi flythrough
/// (`gKokiriForestIntroNaviFlyingCs`) from `spot04_scene` into an OTCM v1 blob.
pub fn extract_kokiri_navi_flying(rom: &Rom) -> Option<Vec<u8>> {
    let scene = rom.file_by_name("spot04_scene").ok()?;
    extract_cutscene_from(&scene, KOKIRI_NAVI_CS_OFFSET)
}

/// Extract Saria's greeting (`gKokiriForestSariaGreetingCs`) from `spot04_scene`: the OTCM blob (camera, player and actor cues)
/// and the script's own bytes, from its header to its `CS_END_OF_SCRIPT` word, for the commands the OTCM leaves out (text, MISC).
pub fn extract_kokiri_saria_greeting(rom: &Rom) -> Option<(Vec<u8>, Vec<u8>)> {
    let scene = rom.file_by_name("spot04_scene").ok()?;
    let otcm = extract_cutscene_from(&scene, KOKIRI_SARIA_GREETING_CS_OFFSET)?;
    Some((otcm, script_bytes(&scene, KOKIRI_SARIA_GREETING_CS_OFFSET)?))
}

/// The script of scene layer `layer` of `scene_name` (`SCENE_CMD_CUTSCENE_DATA` of the layer's alternate header; the layer is
/// `gSaveContext.sceneLayer`, 4 + the entrance's `CS_INDEX_n`): its OTCM blob with the player-relative camera commands (5, 6)
/// kept, its script bytes ([`script_bytes`]) and the script's offset in the scene file.
pub fn extract_scene_layer_cs(rom: &Rom, scene_name: &str, layer: usize) -> Option<(Vec<u8>, Vec<u8>, usize)> {
    let scene = rom.file_by_name(scene_name).ok()?;
    let off = scene_cutscene_offset_for_layer(&scene, layer)?;
    Some((extract_cutscene_with_relative_cameras(&scene, off)?, script_bytes(&scene, off)?, off))
}

/// The script at `off` in scene file `scene_name` (an entrance cutscene, `sEntranceCutsceneTable` in z_demo.c), as
/// [`extract_scene_layer_cs`] gives a layer's.
pub fn extract_scene_offset_cs(rom: &Rom, scene_name: &str, off: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    let scene = rom.file_by_name(scene_name).ok()?;
    Some((extract_cutscene_with_relative_cameras(&scene, off)?, script_bytes(&scene, off)?))
}

/// The commands the game's script reader (`game/src/cutscene.rs` `Commands`) acts on and the OTCM blob leaves out
/// (`include/cutscene.h`, `CutsceneCmd_*` in z_demo.c): kept as the ROM holds them by [`script_bytes`].
/// `CS_CMD_TEXT`: text boxes that hold the clock (`CutsceneCmd_Text`).
const CS_CMD_TEXT: u32 = 0x0013;
/// `CS_CMD_TRANSITION`: screen fills (`CutsceneCmd_Transition`).
const CS_CMD_TRANSITION: u32 = 0x002D;
/// `CS_CMD_DESTINATION`: where the script sends play and when (`CutsceneCmd_Destination`).
const CS_CMD_DESTINATION: u32 = 0x03E8;
/// `CS_CMD_RUMBLE_CONTROLLER`: controller rumble (`CutsceneCmd_RumbleController`).
const CS_CMD_RUMBLE_CONTROLLER: u32 = 0x0009;
/// `CS_CMD_LIGHT_SETTING`: the environment light setting override (`CutsceneCmd_SetLightSetting`).
const CS_CMD_LIGHT_SETTING: u32 = 0x0004;
/// `CS_CMD_START_SEQ`, `CS_CMD_STOP_SEQ`, `CS_CMD_FADE_OUT_SEQ`: the script's music (`CutsceneCmd_StartSequence`,
/// `_StopSequence`, `_FadeOutSequence`).
const CS_CMD_START_SEQ: u32 = 0x0056;
const CS_CMD_STOP_SEQ: u32 = 0x0057;
const CS_CMD_FADE_OUT_SEQ: u32 = 0x007C;
/// Everything [`script_bytes`] keeps.
const KEPT_COMMANDS: [u32; 9] = [
    CS_CMD_MISC,
    CS_CMD_TEXT,
    CS_CMD_TRANSITION,
    CS_CMD_DESTINATION,
    CS_CMD_RUMBLE_CONTROLLER,
    CS_CMD_LIGHT_SETTING,
    CS_CMD_START_SEQ,
    CS_CMD_STOP_SEQ,
    CS_CMD_FADE_OUT_SEQ,
];

/// Where a script sits in its scene file: a fixed offset, or the `CUTSCENE_DATA` of a scene layer's alternate header.
enum At {
    Offset(usize),
    Layer(usize),
}

/// The scripts of the slice the game plays over its own beats, by the name `--cs-script-of` takes: the scene file and where the
/// script sits in it.
fn named_script_location(name: &str) -> Option<(&'static str, At)> {
    Some(match name {
        "title" => ("spot00_scene", At::Offset(CS_OFFSET)),
        "nightmare" => ("spot00_scene", At::Offset(HYRULE_FIELD_INTRO_NIGHTMARE_CS_OFFSET)),
        "house-sleep" => ("link_home_scene", At::Layer(5)),
        "house-wakeup" => ("link_home_scene", At::Layer(4)),
        "navi-flight" => ("spot04_scene", At::Offset(KOKIRI_NAVI_CS_OFFSET)),
        "saria-greeting" => ("spot04_scene", At::Offset(KOKIRI_SARIA_GREETING_CS_OFFSET)),
        "deku-intro" => ("ydan_scene", At::Offset(DEKU_INTRO_CS_OFFSET)),
        _ => return None,
    })
}

/// The script bytes ([`script_bytes`]) of the slice script `name` (`title`, `nightmare`, `house-sleep`, `house-wakeup`,
/// `navi-flight`, `saria-greeting`, `deku-intro`).
pub fn named_script(rom: &Rom, name: &str) -> Option<Vec<u8>> {
    let (file, at) = named_script_location(name)?;
    let scene = rom.file_by_name(file).ok()?;
    let off = match at {
        At::Offset(off) => off,
        At::Layer(layer) => scene_cutscene_offset_for_layer(&scene, layer)?,
    };
    script_bytes(&scene, off)
}

/// A cutscene script's commands the OTCM blob leaves out ([`KEPT_COMMANDS`]) as the ROM holds them (big-endian words): the
/// 2-word header (its count of the commands kept, its end frame), those commands in script order and the `0xFFFFFFFF` end
/// word. Walks the same command sizes the OTCM scan does.
pub fn script_bytes(scene: &[u8], cs_offset: usize) -> Option<Vec<u8>> {
    let word = |o: usize| (o + 4 <= scene.len()).then(|| be_u32(scene, o));
    let count = word(cs_offset)? as usize;
    let mut off = cs_offset + 8;
    let mut kept: Vec<u8> = Vec::new();
    let mut n = 0u32;
    for _ in 0..=count {
        let cmd = word(off)?;
        if cmd == CS_CMD_END_OF_SCRIPT {
            let mut out = n.to_be_bytes().to_vec();
            out.extend_from_slice(&scene[cs_offset + 4..cs_offset + 8]);
            out.extend_from_slice(&kept);
            out.extend_from_slice(&CS_CMD_END_OF_SCRIPT.to_be_bytes());
            return Some(out);
        }
        let start = off;
        off = if matches!(cmd, 1 | 2 | 5 | 6) {
            let mut end = off + 12;
            loop {
                let flag = *scene.get(end)?;
                end += 16;
                if flag == 0xFF {
                    break;
                }
            }
            end
        } else if cmd == CS_CMD_DESTINATION || cmd == CS_CMD_TRANSITION {
            off + 16
        } else if cmd == 7 || cmd == 8 {
            off + 28
        } else {
            let n = word(off + 4)? as usize;
            off + 8 + n * if matches!(cmd, CS_CMD_RUMBLE_CONTROLLER | 0x8C | CS_CMD_TEXT) { 12 } else { 48 }
        };
        if KEPT_COMMANDS.contains(&cmd) {
            kept.extend_from_slice(scene.get(start..off)?);
            n += 1;
        }
    }
    None
}

/// Extract Hyrule Field's new-game nightmare (`gHyruleFieldIntroNightmareCs`).
pub fn extract_hyrule_field_intro_nightmare(rom: &Rom) -> Option<Vec<u8>> {
    let scene = rom.file_by_name("spot00_scene").ok()?;
    extract_cutscene_from(&scene, HYRULE_FIELD_INTRO_NIGHTMARE_CS_OFFSET)
}

/// Extract the first Link's House intro beat (`gLinkHouseIntroSleepCs`):
/// `cutsceneIndex == CS_INDEX_1`, scene layer 5.
pub fn extract_links_house_sleep(rom: &Rom) -> Option<Vec<u8>> {
    extract_links_house_layer(rom, 5, "sleep")
}

/// Extract the post-Kokiri wake-up beat (`gLinkHouseIntroWakeUpCs`):
/// `CS_DEST_LINKS_HOUSE_INTRO` sets `cutsceneIndex == CS_INDEX_0`, scene layer 4.
pub fn extract_links_house_wakeup(rom: &Rom) -> Option<Vec<u8>> {
    extract_links_house_layer(rom, 4, "wake-up")
}

/// Scene-header command stride: every `SceneCmd` is 8 bytes (`include/scene.h`).
const SCENE_CMD_SIZE: usize = 8;
const SCENE_CMD_ID_END: u8 = 0x14;
const SCENE_CMD_ID_CUTSCENE_DATA: u8 = 0x17;
const SCENE_CMD_ID_ALTERNATE_HEADER_LIST: u8 = 0x18;

/// Walk a scene header (8-byte commands ending at `END` = 0x14) from `header_off`
/// and return the segment-2 offset stored in the first command whose id is
/// `want`. Pointer commands keep their segment address in bytes `[4..8]`;
/// `SEGMENTED_TO_VIRTUAL` is `& 0x00FFFFFF` within segment 2.
fn scene_cmd_ptr(scene: &[u8], header_off: usize, want: u8) -> Option<usize> {
    let mut o = header_off;
    while o + SCENE_CMD_SIZE <= scene.len() {
        let id = scene[o];
        if id == SCENE_CMD_ID_END {
            return None;
        }
        if id == want {
            return Some((be_u32(scene, o + 4) & 0x00FF_FFFF) as usize);
        }
        o += SCENE_CMD_SIZE;
    }
    None
}

/// Resolve the cutscene-script offset for a cutscene scene-`layer` by following
/// the scene's alternate-header list. Base header is layer 0; layer `L >= 1` uses
/// `altHeaders[L - 1]` (`z_scene.c` `Scene_CommandAlternateHeaderList`), whose
/// `CUTSCENE_DATA` (0x17) command points at the script.
fn scene_cutscene_offset_for_layer(scene: &[u8], layer: usize) -> Option<usize> {
    let alt_list = scene_cmd_ptr(scene, 0, SCENE_CMD_ID_ALTERNATE_HEADER_LIST)?;
    let entry = alt_list + (layer - 1) * 4;
    if entry + 4 > scene.len() {
        return None;
    }
    let hdr_ptr = be_u32(scene, entry);
    if hdr_ptr == 0 {
        return None;
    }
    scene_cmd_ptr(
        scene,
        (hdr_ptr & 0x00FF_FFFF) as usize,
        SCENE_CMD_ID_CUTSCENE_DATA,
    )
}

/// Back-compat alias for the original `--linkhome-cs` flag: the first
/// Link's House sleep/narration beat.
pub fn extract_links_house_opening(rom: &Rom) -> Option<Vec<u8>> {
    extract_links_house_sleep(rom)
}

fn extract_links_house_layer(rom: &Rom, layer: usize, label: &str) -> Option<Vec<u8>> {
    let scene = rom.file_by_name("link_home_scene").ok()?;
    let off = scene_cutscene_offset_for_layer(&scene, layer)?;
    eprintln!(
        "  link-home {label}: layer {layer}, cutscene at scene offset {:#x}",
        off
    );
    extract_cutscene_from(&scene, off)
}

/// Parse a cutscene script at `cs_offset` in `scene` (big-endian u32 words: a
/// `CS_HEADER` then variable-size commands terminated by `0xFFFFFFFF`) into an
/// OTCM v1 blob -- the eye/at camera splines plus the player cues. Shared by the
/// title cam and per-scene cutscenes.
fn extract_cutscene_from(scene: &[u8], cs_offset: usize) -> Option<Vec<u8>> {
    extract_cutscene_with(scene, cs_offset, false)
}

/// The Deku Tree mouth scripts: as [`extract_cutscene_from`], and the camera commands relative to
/// the player (`CS_CMD_CAM_EYE_REL_TO_PLAYER` 5, `CS_CMD_CAM_AT_REL_TO_PLAYER` 6) join the eye and
/// at splines, in script order, like the commands 1 and 2 they mirror.
pub fn extract_cutscene_with_relative_cameras(scene: &[u8], cs_offset: usize) -> Option<Vec<u8>> {
    extract_cutscene_with(scene, cs_offset, true)
}

fn extract_cutscene_with(scene: &[u8], cs_offset: usize, relative_cameras: bool) -> Option<Vec<u8>> {
    scan_cutscene_into(scene, cs_offset, relative_cameras, &mut Vec::new(), &mut Vec::new())
}

/// The nightmare's `CS_CMD_MISC` entries (`(type, start frame)`, script order) and its actor cues
/// (`(channel, id, start frame, end frame)`): what plays its sounds (`nightmare_sfx.rs`).
pub fn hyrule_field_intro_nightmare_cues(rom: &Rom) -> Option<(Vec<(u16, u16)>, Vec<(u16, u16, i16, i16)>)> {
    let scene = rom.file_by_name("spot00_scene").ok()?;
    let mut misc = Vec::new();
    let mut cues = Vec::new();
    scan_cutscene_into(&scene, HYRULE_FIELD_INTRO_NIGHTMARE_CS_OFFSET, false, &mut misc, &mut cues)?;
    Some((misc, cues))
}

fn scan_cutscene_into(
    scene: &[u8],
    cs_offset: usize,
    relative_cameras: bool,
    misc: &mut Vec<(u16, u16)>,
    cue_list: &mut Vec<(u16, u16, i16, i16)>,
) -> Option<Vec<u8>> {
    if cs_offset + 8 > scene.len() {
        return None;
    }
    // The cutscene body is a stream of big-endian u32 words from `cs_offset`.
    let words: Vec<u32> = (0..(scene.len() - cs_offset) / 4)
        .map(|j| be_u32(scene, cs_offset + j * 4))
        .collect();

    let total_entries = words[0];
    let total_frames = words[1];

    let mut eye_splines: Vec<Spline> = Vec::new();
    let mut at_splines: Vec<Spline> = Vec::new();
    let mut player_cues: Vec<PlayerCue> = Vec::new();
    let mut actor_cues: Vec<ActorCue> = Vec::new();
    let mut flag_frames = CsFlagFrames::default();

    // Walk the command stream. The header counts `total_entries`; OoT scripts
    // append a terminator, so iterate one extra and bail on END / underrun.
    let mut i = 2usize;
    for _ in 0..(total_entries as usize + 1) {
        if i >= words.len() {
            break;
        }
        let cmd = words[i];
        if cmd == CS_CMD_END_OF_SCRIPT {
            break;
        }
        let dbg = std::env::var_os("OOT_CS_DEBUG").is_some();

        match cmd {
            CS_CMD_CAM_EYE_SPLINE | CS_CMD_CAM_AT_SPLINE | CS_CMD_CAM_EYE_REL_TO_PLAYER | CS_CMD_CAM_AT_REL_TO_PLAYER
                if relative_cameras || cmd <= CS_CMD_CAM_AT_SPLINE =>
            {
                // 3-word header: startFrame = low half of word[i+1],
                // endFrame = high half of word[i+2].
                let start_frame = (words[i + 1] & 0xFFFF) as u16;
                let end_frame = (words[i + 2] >> 16) as u16;
                let (points, next_i) = parse_cam_points(&words, i + 3);
                if dbg {
                    let p0 = points.first();
                    eprintln!(
                        "    w[{:3}] {} spline frames[{}..{}] {} pts, first=({:?})",
                        i,
                        if cmd == CS_CMD_CAM_EYE_SPLINE || cmd == CS_CMD_CAM_EYE_REL_TO_PLAYER {
                            "EYE"
                        } else {
                            "AT "
                        },
                        start_frame,
                        end_frame,
                        points.len(),
                        p0.map(|p| (p.x, p.y, p.z)),
                    );
                }
                let spline = Spline {
                    start_frame,
                    end_frame,
                    player_relative: cmd >= CS_CMD_CAM_EYE_REL_TO_PLAYER,
                    points,
                };
                if cmd == CS_CMD_CAM_EYE_SPLINE || cmd == CS_CMD_CAM_EYE_REL_TO_PLAYER {
                    eye_splines.push(spline);
                } else {
                    at_splines.push(spline);
                }
                i = next_i;
            }
            CS_CMD_PLAYER_CUE => {
                let count = words[i + 1] as usize;
                let base = i + 2;
                for c in 0..count {
                    let off = base + c * 12;
                    if off + 12 > words.len() {
                        break;
                    }
                    player_cues.push(parse_player_cue(&words, off));
                    if dbg {
                        let a = player_cues.last().unwrap();
                        eprintln!("    PLAYER id={} frames[{}..{}] rotY={} ({},{},{})->({},{},{})", a.id, a.start_frame, a.end_frame, a.rot_y, a.start_x, a.start_y, a.start_z, a.end_x, a.end_y, a.end_z);
                    }
                }
                i = base + count * 12;
            }
            CS_CMD_MISC => {
                let count = words[i + 1] as usize;
                let base = i + 2;
                for c in 0..count {
                    let off = base + c * 12;
                    if off + 12 > words.len() {
                        break;
                    }
                    let ty = (words[off] >> 16) as u16;
                    let start = (words[off] & 0xFFFF) as u16;
                    let end = (words[off + 1] >> 16) as u16;
                    misc.push((ty, start));
                    if dbg {
                        eprintln!("    w[{:3}] MISC type={:#04x} frames[{}..{}]", off, ty, start, end);
                    }
                    // First occurrence wins (the flag is sticky once set).
                    if ty == CS_MISC_SET_CSFLAG_3 && flag_frames.flag3 == 0 {
                        flag_frames.flag3 = start;
                    } else if ty == CS_MISC_SET_CSFLAG_4 && flag_frames.flag4 == 0 {
                        flag_frames.flag4 = start;
                    }
                }
                i = base + count * 12;
            }
            _ if actor_cue_channel(cmd).is_some() => {
                let channel = actor_cue_channel(cmd).unwrap();
                let count = words[i + 1] as usize;
                let base = i + 2;
                for c in 0..count {
                    let off = base + c * 12;
                    if off + 12 > words.len() {
                        break;
                    }
                    actor_cues.push(parse_actor_cue(&words, off, channel));
                    if let Some(a) = actor_cues.last() {
                        cue_list.push((a.channel, a.id, a.start_frame, a.end_frame));
                    }
                    if dbg {
                        let a = actor_cues.last().unwrap();
                        eprintln!("    ACTOR ch{} cmd={:#06x} id={} frames[{}..{}] rotY={} ({},{},{})->({},{},{})", channel, cmd, a.id, a.start_frame, a.end_frame, a.rot_y, a.start_x, a.start_y, a.start_z, a.end_x, a.end_y, a.end_z);
                    }
                }
                i = base + count * 12;
            }
            _ => {
                let next = skip_command(&words, i, cmd);
                if dbg {
                    eprintln!("    w[{:3}] cmd={:#06x} -> w[{}]", i, cmd, next);
                    dump_skipped(&words, i, cmd);
                }
                i = next;
            }
        }
    }

    if eye_splines.is_empty() || at_splines.is_empty() {
        return None;
    }

    Some(write_otcm(
        &eye_splines,
        &at_splines,
        &player_cues,
        &actor_cues,
        total_frames,
        flag_frames,
    ))
}

/// Start frames of the script's `CS_MISC_SET_CSFLAG_3` / `_4` entries (0 when
/// the script has none). Packed into the OTCM header's reserved word so the
/// runtime title actor port can key its fade-in / fade-out off the real cues.
#[derive(Clone, Copy, Default)]
struct CsFlagFrames {
    flag3: u16,
    flag4: u16,
}

/// Map OoT's many `CS_CMD_ACTOR_CUE_<channel>_<variant>` command ids to the
/// `csCtx.actorCues[channel]` slot they drive. This preserves Navi's channel 8
/// and the Hyrule Field intro's En_Viewer channels 0/1, while keeping the blob
/// future-proof for later story cutscenes.
fn actor_cue_channel(cmd: u32) -> Option<u16> {
    match cmd {
        0x000F | 0x0011 | 0x0012 | 0x0017 | 0x0022 | 0x0027 | 0x002E | 0x004C | 0x0055 | 0x005D
        | 0x0069 | 0x006B | 0x006E | 0x0077 | 0x007B | 0x008A | 0x008B | 0x0090 => Some(0),
        0x000E | 0x0010 | 0x0018 | 0x0023 | 0x0028 | 0x0030 | 0x0040 | 0x0044 | 0x0046 | 0x004E
        | 0x0050 | 0x005E | 0x0074 | 0x0076 | 0x0078 | 0x007D | 0x0083 | 0x008D => Some(1),
        0x0019 | 0x0024 | 0x0029 | 0x0032 | 0x0043 | 0x0045 | 0x0048 | 0x004A | 0x0051 | 0x006A
        | 0x0075 | 0x0079 | 0x007E | 0x0084 => Some(2),
        0x001D | 0x0025 | 0x002A | 0x0033 | 0x0035 | 0x003F | 0x0041 | 0x0042 | 0x004B | 0x0052
        | 0x006C | 0x007F | 0x0085 => Some(3),
        0x001E | 0x0026 | 0x002B | 0x002F | 0x0036 | 0x004F | 0x0053 | 0x0080 | 0x0087 => Some(4),
        0x002C | 0x0037 | 0x004D | 0x0054 | 0x005A | 0x0081 | 0x0088 => Some(5),
        0x001F | 0x0034 | 0x0039 | 0x003A | 0x0058 | 0x0073 | 0x0082 | 0x0089 => Some(6),
        0x0031 | 0x003C | 0x0059 | 0x006F | 0x0072 | 0x0086 | 0x008E => Some(7),
        0x003E => Some(8),
        0x008F => Some(9),
        _ => None,
    }
}

/// Parse `CutsceneCameraPoint`s starting at word index `start` (just past the
/// 3-word spline header). Stops after the point whose `continueFlag == -1`.
/// Returns the points and the word index just past them.
fn parse_cam_points(words: &[u32], start: usize) -> (Vec<CamPoint>, usize) {
    let mut points = Vec::new();
    let mut i = start;
    while i + 4 <= words.len() {
        let w0 = words[i];
        let w1 = words[i + 1];
        let w2 = words[i + 2];
        let w3 = words[i + 3];

        // w0 = [s8 continueFlag | s8 cameraRoll | u16 nextPointFrame] (big-endian)
        let continue_flag = (w0 >> 24) as u8 as i8;
        let roll = ((w0 >> 16) & 0xFF) as u8 as i8;
        let frames = (w0 & 0xFFFF) as u16;

        // w1 = f32 viewAngle (degrees). fov = round(viewAngle * 4096) -> 20.12.
        let view_angle = f32::from_bits(w1);
        let fov = (view_angle as f64 * 4096.0).round() as i32;

        // w2 = [s16 x | s16 y]; w3 = [s16 z | s16 pad] (big-endian halves).
        let x = (w2 >> 16) as u16 as i16;
        let y = (w2 & 0xFFFF) as u16 as i16;
        let z = (w3 >> 16) as u16 as i16;

        let is_last = continue_flag == -1;
        points.push(CamPoint {
            x,
            y,
            z,
            roll,
            frames,
            fov,
            is_last,
        });

        i += 4;
        if is_last {
            break;
        }
    }
    (points, i)
}

/// Parse one `CsCmdActorCue` (player cue) at word index `base` (12 words).
/// Mirrors `dump_actor_cues.py::parse_actor_cue`.
fn parse_player_cue(words: &[u32], base: usize) -> PlayerCue {
    let w0 = words[base];
    let w1 = words[base + 1];
    let w2 = words[base + 2];

    // w0 = [u16 id | u16 startFrame]; w1 = [u16 endFrame | s16 rotX].
    let id = (w0 >> 16) as u16;
    let start_frame = (w0 & 0xFFFF) as u16 as i16;
    let end_frame = (w1 >> 16) as u16 as i16;
    // w2 = [s16 rotY | s16 rotZ].
    let rot_y = (w2 >> 16) as u16 as i16;

    // startPos x,y,z = words[3..6]; endPos x,y,z = words[6..9] (s32 big-endian).
    let start_x = words[base + 3] as i32;
    let start_y = words[base + 4] as i32;
    let start_z = words[base + 5] as i32;
    let end_x = words[base + 6] as i32;
    let end_y = words[base + 7] as i32;
    let end_z = words[base + 8] as i32;

    PlayerCue {
        id,
        start_frame,
        end_frame,
        rot_y,
        start_x,
        start_y,
        start_z,
        end_x,
        end_y,
        end_z,
    }
}

fn parse_actor_cue(words: &[u32], base: usize, channel: u16) -> ActorCue {
    let w0 = words[base];
    let w1 = words[base + 1];
    let w2 = words[base + 2];

    ActorCue {
        channel,
        id: (w0 >> 16) as u16,
        start_frame: (w0 & 0xFFFF) as u16 as i16,
        end_frame: (w1 >> 16) as u16 as i16,
        rot_y: (w2 >> 16) as u16 as i16,
        start_x: words[base + 3] as i32,
        start_y: words[base + 4] as i32,
        start_z: words[base + 5] as i32,
        end_x: words[base + 6] as i32,
        end_y: words[base + 7] as i32,
        end_z: words[base + 8] as i32,
    }
}

/// Advance past a cutscene command we don't decode, keeping `i` word-aligned.
/// Faithful port of `extract_cutscene.py::skip_command`.
/// Debug listing of a skipped command's entries (`OOT_CS_DEBUG`): the raw words of each
/// entry, so text, transition, lighting, time and destination timing can be read off a script.
fn dump_skipped(words: &[u32], i: usize, cmd: u32) {
    if cmd == 0x03E8 || cmd == 0x002D {
        eprintln!("      words {:08x} {:08x} {:08x}", words[i + 1], words[i + 2], words[i + 3]);
        return;
    }
    if matches!(cmd, 0x0056 | 0x0057 | 0x007C) {
        let count = words[i + 1] as usize;
        for k in 0..count {
            let b = i + 2 + k * 3;
            eprintln!("      SEQ cmd {cmd:#06x} entry {k}: {:08x} {:08x} {:08x}", words[b], words[b + 1], words[b + 2]);
        }
        return;
    }
    if matches!(cmd, 0x0005 | 0x0006 | 0x0007 | 0x0008) {
        return;
    }
    let count = words[i + 1] as usize;
    let size = if matches!(cmd, 0x0009 | 0x008C | 0x0013) { 3 } else { 12 };
    for c in 0..count.min(64) {
        let o = i + 2 + c * size;
        if o + size > words.len() {
            break;
        }
        let ws: Vec<String> = words[o..o + size].iter().map(|w| format!("{:08x}", w)).collect();
        eprintln!("      [{}] {}", c, ws.join(" "));
    }
}

fn skip_command(words: &[u32], i: usize, cmd: u32) -> usize {
    // Fixed-size commands (no list items): DESTINATION (0x3E8), TRANSITION (0x2D).
    if cmd == 0x03E8 || cmd == 0x002D {
        return i + 4;
    }

    // Camera spline commands with continue/stop (3-word header + 4-word points):
    // CAM_EYE/AT_SPLINE_REL_TO_PLAYER (0x0005 / 0x0006).
    if cmd == 0x0005 || cmd == 0x0006 {
        let mut j = i + 3;
        while j + 4 <= words.len() {
            let cf = (words[j] >> 24) as u8 as i8;
            j += 4;
            if cf == -1 {
                break;
            }
        }
        return j;
    }

    // Camera list commands (3-word header + exactly 1 point): CAM_EYE/AT (0x07/0x08).
    if cmd == 0x0007 || cmd == 0x0008 {
        return i + 3 + 4;
    }

    // Count-based list commands: 2-word header + count * item_size.
    if i + 2 > words.len() {
        return words.len();
    }
    let count = words[i + 1] as usize;

    // 3-word items: RUMBLE (0x09), TIME (0x8C), TEXT (0x13).
    if cmd == 0x0009 || cmd == 0x008C || cmd == 0x0013 {
        return i + 2 + count * 3;
    }

    // Everything else: 2-word header + count * 12 (MISC, LIGHT_SETTING, the
    // ACTOR_CUE family, START/STOP/FADE_OUT_SEQ, unimplemented, and any unknown).
    i + 2 + count * 12
}

/// Serialize parsed splines + player cues into an OTCM v1 blob.
///
/// Each eye/at spline pair becomes one segment; points are flattened into two
/// pools (eye, at) so the runtime can borrow `&[CamPoint]` slices directly. The
/// segment count is `min(eye, at)` (they pair up 1:1 in the title cutscene).
fn write_otcm(
    eye_splines: &[Spline],
    at_splines: &[Spline],
    player_cues: &[PlayerCue],
    actor_cues: &[ActorCue],
    total_frames: u32,
    flag_frames: CsFlagFrames,
) -> Vec<u8> {
    let num_segments = eye_splines.len().min(at_splines.len());

    // Flatten point pools, recording each spline's start index in its pool.
    let mut eye_pool: Vec<&CamPoint> = Vec::new();
    let mut eye_starts: Vec<u16> = Vec::with_capacity(num_segments);
    for s in &eye_splines[..num_segments] {
        eye_starts.push(eye_pool.len() as u16);
        for p in &s.points {
            eye_pool.push(p);
        }
    }
    let mut at_pool: Vec<&CamPoint> = Vec::new();
    let mut at_starts: Vec<u16> = Vec::with_capacity(num_segments);
    for s in &at_splines[..num_segments] {
        at_starts.push(at_pool.len() as u16);
        for p in &s.points {
            at_pool.push(p);
        }
    }

    let total = HEADER_SIZE
        + num_segments * SEGDESC_SIZE
        + eye_pool.len() * CAMPOINT_SIZE
        + at_pool.len() * CAMPOINT_SIZE
        + player_cues.len() * PLAYERCUE_SIZE
        + actor_cues.len() * ACTORCUE_SIZE;

    let mut out: Vec<u8> = Vec::with_capacity(total);

    // ── Header (24 B) ──
    out.extend_from_slice(b"OTCM");
    push_u16(&mut out, 1); // version
    push_u16(&mut out, num_segments as u16);
    push_u16(&mut out, eye_pool.len() as u16);
    push_u16(&mut out, at_pool.len() as u16);
    push_u16(&mut out, player_cues.len() as u16);
    push_u16(&mut out, actor_cues.len() as u16);
    push_u32(&mut out, total_frames);
    // Cutscene-flag cue frames: low half = CSFLAG_3 start, high half = CSFLAG_4
    // start (0 = none). Was the reserved word; readers that ignore it still work.
    push_u16(&mut out, flag_frames.flag3);
    push_u16(&mut out, flag_frames.flag4);

    // ── SegDesc[] (16 B each) ──
    for si in 0..num_segments {
        push_u16(&mut out, eye_starts[si]);
        push_u16(&mut out, eye_splines[si].points.len() as u16);
        push_u16(&mut out, at_starts[si]);
        push_u16(&mut out, at_splines[si].points.len() as u16);
        // Segment frame window comes from the eye spline header (matches
        // title_camera.h, which uses the eye spline's start/end frames).
        push_i32(&mut out, eye_splines[si].start_frame as i32);
        push_i32(
            &mut out,
            (eye_splines[si].end_frame as u32 | if eye_splines[si].player_relative { 1 << 31 } else { 0 }) as i32,
        );
    }

    // ── CamPoint pools (16 B each): eye then at ──
    for p in eye_pool.iter().chain(at_pool.iter()) {
        push_i16(&mut out, p.x);
        push_i16(&mut out, p.y);
        push_i16(&mut out, p.z);
        out.push(p.roll as u8);
        out.push(if p.is_last { 1 } else { 0 });
        push_u16(&mut out, p.frames);
        push_u16(&mut out, 0); // pad to keep fov 4-aligned
        push_i32(&mut out, p.fov);
    }

    // ── PlayerCue[] (32 B each) ──
    for c in player_cues {
        push_i16(&mut out, c.start_frame);
        push_i16(&mut out, c.end_frame);
        push_i16(&mut out, c.rot_y);
        push_u16(&mut out, c.id); // cue id (was pad)
        push_i32(&mut out, c.start_x);
        push_i32(&mut out, c.start_y);
        push_i32(&mut out, c.start_z);
        push_i32(&mut out, c.end_x);
        push_i32(&mut out, c.end_y);
        push_i32(&mut out, c.end_z);
    }

    // ── ActorCue[] (36 B each): currently channel 8 / Navi ──
    for c in actor_cues {
        push_i16(&mut out, c.start_frame);
        push_i16(&mut out, c.end_frame);
        push_i16(&mut out, c.rot_y);
        push_u16(&mut out, c.id);
        push_u16(&mut out, c.channel);
        push_u16(&mut out, 0);
        push_i32(&mut out, c.start_x);
        push_i32(&mut out, c.start_y);
        push_i32(&mut out, c.start_z);
        push_i32(&mut out, c.end_x);
        push_i32(&mut out, c.end_y);
        push_i32(&mut out, c.end_z);
    }

    debug_assert_eq!(out.len(), total);
    out
}

#[cfg(test)]
mod tests {
    use super::script_bytes;

    fn words(list: &[u32]) -> Vec<u8> {
        list.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    /// The camera commands and cues go to the OTCM blob; text, fades, music, light, rumble, MISC and the destination are kept
    /// in script order behind a header that counts them.
    #[test]
    fn script_bytes_keeps_the_reader_commands() {
        let eye = [1, 0x0001_0000, 0x000A_0000, 0xFF00_0001, 0, 0, 0];
        let text = [0x13, 1, 0x1001_0005, 0x000A_0000, 0xFFFF_FFFF];
        let fade = [0x2D, 1, 0x000B_0000, 0x0005_0005];
        let seq = [0x56, 1, 0x004B_0003, 0x0004_0000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let light = [0x04, 1, 0x0002_0007, 0x0008_0000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let rumble = [0x09, 1, 0x0000_0006, 0x0007_FF0A, 0x1400_0000];
        let dest = [0x3E8, 1, 0x000A_0009, 0x0009_0009];
        let mut script = vec![7u32, 100];
        for c in [&eye[..], &text, &fade, &seq, &light, &rumble, &dest] {
            script.extend_from_slice(c);
        }
        script.push(u32::MAX);
        let mut want = vec![6u32, 100];
        for c in [&text[..], &fade, &seq, &light, &rumble, &dest] {
            want.extend_from_slice(c);
        }
        want.push(u32::MAX);
        assert_eq!(script_bytes(&words(&script), 0), Some(words(&want)));
    }
}

#[inline]
fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_i16(v: &mut Vec<u8>, x: i16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_i32(v: &mut Vec<u8>, x: i32) {
    v.extend_from_slice(&x.to_le_bytes());
}
