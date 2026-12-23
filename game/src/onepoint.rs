//! One-point cutscenes (`z_onepointdemo.c` `OnePointCutscene_Init` / `_SetInfo` / `_Attention`, the `CAM_SET_CS_C` sub camera of
//! `Camera_Unique9` and the `CAM_SET_CS_ATTENTION` one of `Camera_Demo5`): an actor asks for a short camera shot. The fixed shots are
//! the Deku Tree's ladder drop 3010, a wall web burning 3020 and the three rising platforms 3040; the attention shot 5010 looks at a
//! switch that was hit, a torch that lit, a door whose bars lift, or Link himself, its key frames picked by `Camera_Demo5` from where
//! the target, Link and the camera stand. The sub camera starts from the view, plays its key frames, and gives the view back to the
//! main camera when its timer runs out or its key frames end. The main camera is frozen meanwhile (`CAM_STAT_UNK3`).
//!
//! Shots wait in one queue in the order the original's camera chain plays them: an attention shot goes ahead of queued attention
//! shots of a higher actor category (Link before the door that unbars, a switch before the door it opens) and is dropped when one of
//! its own category is queued; any other shot goes last. Only the last shot of the queue hands its view back to the main camera
//! (action 18) and adds its hand-over key frames to its timer, as a sub camera whose parent is the main one does.
//!
//! Ported: the key frame actions 1 (geographic interpolation of the eye), 2 (linear interpolation of the eye), 3 (step-scaled
//! approach of eye, at and fov), 15 (a cut to the targets) and 18 (`Camera_Copy` into the main camera); the at/eye targets of view
//! flags 1 (world), 2 (the view's plus an offset), 3 (the camera's own plus an offset), 4 and 5 (an offset turned by the target-to-Link
//! direction, around the target's focus or the at target), 0x2X and 0x4X (Link's or the target's focus, world position or shape, with
//! the 0x80 bit's pitch/yaw/distance form); `Camera_LERPFloorF`/`_LERPCeilF` with each key frame's step scale; the background check
//! flag. Attention shots include the key-frame roll. Not ported: the action flag that holds Link's x/z (Link is halted anyway),
//! Link's own look-around clip during his shot, the original's habit of keeping the last shot's edits in
//! its static key tables.
//!
//! Code: the queue's ordering and the key frames' update run in the Camera image; the choice of key frames (`start`, `Camera_Demo5`)
//! runs in the Door image before the Camera phase updates the view.
//!
//! Fixed point: positions Q8 units, angles binary, fov Q12 degrees, step scales Q12.

use crate::fixed::{self, ONE};
use crate::followcam::{add_geo, geo_between, geo_of, Geo};

/// `ACTORCAT_*` of the targets the slice asks attention for.
pub const CAT_SWITCH: u8 = 0;
pub const CAT_PLAYER: u8 = 2;
pub const CAT_PROP: u8 = 6;
pub const CAT_DOOR: u8 = 10;
/// The attention shot's cutscene id (`CAM_SET_CS_ATTENTION`, `Camera_Demo5`).
pub const CS_ATTENTION: u16 = 5010;
/// Not a cutscene id of the original's: the Deku Tree's first-entry pan ([`PAN`]), a script's camera played through the same queue.
pub const CS_ENTRY_PAN: u16 = 1;
/// `EVENTCHKINF_A8`: Link has been inside the Deku Tree (`sEntranceCutsceneTable`, `ENTR_DEKU_TREE_0`).
pub const EVENT_TREE_ENTERED: u16 = 0xA8;
/// The Deku Tree is entered for the first time (`scene_change`): its first tick asks for the pan.
pub static mut ENTRY_PAN: bool = false;
/// The camera of `gDekuTreeIntroCs`: one shot, from the web of the high ceiling down to Link at the door.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.rodata")]
static PAN: Aligned<[u8; include_bytes!("../../data/scenes/ydan_scene.otcm").len()]> = Aligned(*include_bytes!("../../data/scenes/ydan_scene.otcm"));
/// The camera blob is read as words.
#[repr(C, align(4))]
struct Aligned<T>(T);
/// Link's focus (his head) above his feet, child Link standing.
pub const HEAD: i32 = 40;

/// An actor's request, taken by the camera (`OnePointCutscene_Init(play, cs, timer, actor, CAM_ID_MAIN)` or
/// `OnePointCutscene_Attention(play, actor)`).
#[derive(Clone, Copy)]
pub struct Request {
    pub cs: u16,
    pub timer: i16,
    /// The target's `ACTORCAT_*` (attention shots).
    pub cat: u8,
    /// ObjSwitch overrides the default chime on toggle and hold switches.
    pub alternate_chime: bool,
    /// The target actor's world position (whole units; its focus for the ported targets) and world rotation.
    pub pos: [i32; 3],
    pub rot: [i16; 3],
    /// A door with two rooms: the yaw it faces into the room it stands in (`func_800C0D34`).
    pub face: Option<i16>,
}

const QUEUE: usize = 4;
/// The shots waiting, in play order: the first `SORTED` are ordered, the rest arrived since the camera last looked.
static mut PENDING: [Option<Request>; QUEUE] = [None; QUEUE];
static mut SORTED: u8 = 0;
/// `D_8011D3AC`: the category of the last attention shot's target (`func_8005B198`); the door's bars and the switch wait for it.
static mut LAST_CATEGORY: u8 = 0xFF;
/// Camera_Demo5 checks the preceding shot, even if that shot was silent.
static mut PREV_SFX_FRAME: u32 = (-200i32) as u32;
/// Camera_Demo5 records every attention target, even a silent or non-player one.
/// The first reaction uses a different initial clock from the chime.
static mut PREV_ACTION_FRAME: u32 = (-16i32) as u32;

/// A shot that halts Link runs or waits (`Player_SetCsActionWithHaltedActors`): his first person view is put away.
static mut HALTING: bool = false;

/// The running shot for the journeys: cutscene id (0 once over), target category, whether shots wait, then the shot's eye and at
/// (units) as drawn.
#[cfg(feature = "dekutest")]
#[no_mangle]
pub static mut OOT_ONEPOINT: [i32; 9] = [0; 9];

/// Diagnostic writes live outside the camera overlay's 64 KiB signed-offset window.
#[cfg(feature = "dekutest")]
#[inline(never)]
pub(crate) fn record_pose(shot: &OnePoint, running: bool) {
    // SAFETY: single-threaded; the journeys read it.
    unsafe {
        OOT_ONEPOINT = [
            i32::from(shot.cs) * i32::from(running), i32::from(shot.cat), i32::from(queued()),
            shot.eye[0] >> 8, shot.eye[1] >> 8, shot.eye[2] >> 8, shot.at[0] >> 8, shot.at[1] >> 8, shot.at[2] >> 8,
        ];
    }
}

/// `OnePointCutscene_Init` from an actor's update: the shot plays once the camera has played the ones before it.
#[inline(always)]
pub fn request(r: Request) {
    // SAFETY: single-threaded; the camera update takes it.
    unsafe {
        let pending = &mut *core::ptr::addr_of_mut!(PENDING);
        if let Some(slot) = pending.iter_mut().find(|s| s.is_none()) {
            *slot = Some(r);
        }
    }
}

/// `OnePointCutscene_Attention`: the 5010 shot on a target of category `cat` (timer 30: switches, props, doors and Link).
#[inline(always)]
pub fn attention(cat: u8, pos: [i32; 3], yaw: i16, face: Option<i16>) {
    request(Request { cs: CS_ATTENTION, timer: 30, cat, alternate_chime: false, pos, rot: [0, yaw, 0], face });
}

#[inline(always)]
pub fn switch_attention(pos: [i32; 3], yaw: i16, subtype: u16) {
    request(Request { cs: CS_ATTENTION, timer: 30, cat: CAT_SWITCH, alternate_chime: !matches!(subtype, 0 | 4),
        pos, rot: [0, yaw, 0], face: None });
}

/// `func_8005B198`.
#[inline(always)]
pub fn last_category() -> u8 {
    // SAFETY: single-threaded.
    unsafe { LAST_CATEGORY }
}

/// A shot that halts Link runs or waits.
#[inline(always)]
pub fn halting() -> bool {
    // SAFETY: single-threaded.
    unsafe { HALTING }
}

#[inline(always)]
pub fn set_halting(on: bool) {
    // SAFETY: single-threaded; the camera writes it.
    unsafe { HALTING = on };
}

/// Shots wait (a chained one has not started yet).
#[inline(always)]
pub fn queued() -> bool {
    // SAFETY: single-threaded.
    unsafe { (*core::ptr::addr_of!(PENDING))[0].is_some() }
}

/// A new play state: the shots asked in the old one are gone.
#[inline(always)]
pub fn clear() {
    // SAFETY: single-threaded.
    unsafe {
        PENDING = [None; QUEUE];
        PREV_SFX_FRAME = (-200i32) as u32;
        PREV_ACTION_FRAME = (-16i32) as u32;
        SORTED = 0;
        HALTING = false;
        #[cfg(feature = "dekutest")]
        {
            OOT_ONEPOINT = [0; 9];
        }
    }
}

/// Orders the shots that arrived since the last call (`OnePointCutscene_Attention`'s walk of the camera chain, `_Init`'s insertion
/// in front of the main camera) and takes the first when no shot runs. `active` is the running shot's (cutscene id, category).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
#[inline(never)]
#[optimize(size)]
pub fn next(active: Option<(u16, u8)>) -> Option<Request> {
    // SAFETY: single-threaded; the camera owns the queue between actor updates.
    let (pending, sorted) = unsafe { (&mut *core::ptr::addr_of_mut!(PENDING), &mut *core::ptr::addr_of_mut!(SORTED)) };
    let lead = usize::from(active.is_some());
    while usize::from(*sorted) < QUEUE {
        let Some(new) = pending[usize::from(*sorted)].take() else { break };
        let len = usize::from(*sorted);
        let mut at = len;
        if new.cs == CS_ATTENTION {
            // From the main camera's end (the last to play) toward the running shot: pass attention shots whose target's category is
            // not below the new one's; the new shot plays just before the last one passed, after everything when none was.
            let mut higher: Option<u8> = None;
            let mut j = len + lead;
            while j > 0 {
                j -= 1;
                let (cs, cat) = if j < lead { active.unwrap_or((0, 0)) } else { pending[j - lead].map_or((0, 0), |r| (r.cs, r.cat)) };
                if cs != CS_ATTENTION {
                    if higher.is_some() {
                        break;
                    }
                    continue;
                }
                if new.cat > cat {
                    break;
                }
                higher = Some(cat);
                at = j;
            }
            if higher == Some(new.cat) {
                // The previous attention shot looks at an actor of the same category: this one is skipped.
                pending[len..].rotate_left(1);
                continue;
            }
            // The running shot is not interrupted (a sub camera inserted under it would be): the new one plays next.
            at = if higher.is_none() { len } else { at.max(lead) - lead };
        }
        pending[at..=len].rotate_right(1);
        pending[at] = Some(new);
        *sorted += 1;
    }
    if active.is_some() || *sorted == 0 {
        return None;
    }
    let first = pending[0].take();
    pending.rotate_left(1);
    *sorted -= 1;
    first
}

const ACTION_LERP_GEO: u8 = 1;
const ACTION_LERP: u8 = 2;
const ACTION_APPROACH: u8 = 3;
const ACTION_CUT: u8 = 15;
const ACTION_COPY_TO_MAIN: u8 = 18;
/// `ONEPOINT_CS_ACTION_FLAG_BGCHECK`.
const BG: u8 = 0x80;
const STEP_ONE: i16 = ONE as i16;

/// `OnePointCsFull` (the ported fields): action (with `BG`), fov (degrees), view flags, timer, step scale (Q12), at and eye inits
/// (whole units, or degrees and units under the 0x80 view bit).
#[derive(Clone, Copy)]
pub struct Key {
    action: u8,
    fov: u8,
    roll: i16,
    view: u16,
    timer: i16,
    step: i16,
    at: [i16; 3],
    eye: [i16; 3],
}

const NO_KEY: Key = Key { action: 0, fov: 60, roll: 0, view: 0, timer: 1, step: STEP_ONE, at: [0; 3], eye: [0; 3] };

#[inline(always)]
const fn key(action: u8, view: u16, timer: i16, fov: u8, at: [i16; 3], eye: [i16; 3]) -> Key {
    Key { action, fov, roll: 0, view, timer, step: STEP_ONE, at, eye }
}

const K_LADDER: usize = 0;
const K_WEB_CUT: usize = 1;
const K_WEB_PAN: usize = 2;
const K_PLATFORMS: usize = 3;
const K_HAND_OVER_FIXED: usize = 4;
const K_CUT_HERE: usize = 5;
const K_LINK_FAR: usize = 6;
const K_LINK_NEAR_CUT: usize = 7;
const K_LINK_NEAR: usize = 8;
const K_SWITCH_OFF_SCREEN: usize = 9;
const K_SWITCH_DOWN: usize = 10;
const K_SWITCH_UP: usize = 11;
const K_FIRST_PERSON: usize = 12;
const K_IN_VIEW: usize = 13;
const K_BEYOND: usize = 14;
const K_BEYOND_BACK: usize = 15;
const K_DOOR_FRONT: usize = 16;
const K_DOOR_SHOULDER: usize = 17;
const K_BEHIND: usize = 18;
const K_OVER: usize = 19;
const K_BEHIND_CUT: usize = 20;
const K_HAND_OVER: usize = 21;
const K_SPLINE: usize = 22;

/// The key frames `OnePoint::start` builds its shots from (`OnePointCutscene_SetInfo`'s tables and `Camera_Demo5`'s), each with the
/// fields that depend on the shot (the random sway, the door's side, distances) at 0 and written over by `start`. A timer of 0 or less
/// is the shot's timer plus that (`put`). Data in the image that runs `start`, so the shots cost table bytes instead of the code that
/// stored each field.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.rodata")]
static KEYS: [Key; 23] = [
    key(ACTION_CUT, 0x0101, 0, 65, [-1185, 655, 1185], [-1255, 735, 1255]),
    key(ACTION_CUT | BG, 0x4242, 1, 65, [0, 30, 0], [0, 20, 150]),
    key(ACTION_LERP_GEO | BG, 0x4242, -1, 65, [0, 60, 0], [0, 40, 150]),
    key(ACTION_CUT, 0x0101, -1, 60, [-700, 875, -100], [-550, 920, -150]),
    key(ACTION_COPY_TO_MAIN, 0, 1, 60, [-1; 3], [-1; 3]),
    key(ACTION_CUT | BG, 0x0002, 1, 60, [0; 3], [0; 3]),
    key(ACTION_LERP_GEO | BG, 0x0303, -1, 45, [0, 20, 0], [0, 20, 0]),
    key(ACTION_CUT | BG, 0x2424, 1, 60, [0; 3], [0, 10, -20]),
    key(ACTION_LERP_GEO | BG, 0x2121, -1, 50, [0, -10, 0], [0, 0, 60]),
    key(ACTION_LERP_GEO, 0x0002, 1, 60, [0, -30, 0], [10, 0, -50]),
    key(ACTION_LERP_GEO | BG, 0x0303, -1, 45, [0, -20, 0], [0, -10, 5]),
    key(ACTION_LERP_GEO | BG, 0x0303, 9, 60, [0, 10, 0], [0, 10, 0]),
    Key { step: 819, ..key(ACTION_APPROACH | BG, 0x2141, 0, 45, [0, 0, 10], [0, 0, 10]) },
    key(ACTION_LERP_GEO | BG, 0x0303, 0, 45, [0; 3], [0; 3]),
    key(ACTION_CUT | BG, 0x0404, 0, 50, [0, 5, 0], [0, 10, 0]),
    key(ACTION_LERP | BG, 0x2121, 0, 60, [0, 5, 0], [5, 5, -200]),
    key(ACTION_CUT, 0xC1C1, -5, 60, [0, 0, 50], [0, 0, 250]),
    Key { step: 410, ..key(ACTION_APPROACH | BG, 0x05B1, 5, 60, [0, 0, 50], [0, 10, 100]) },
    key(ACTION_LERP | BG, 0x2121, 0, 60, [0, 10, 0], [0, 20, -150]),
    key(ACTION_CUT | BG, 0x0504, 0, 60, [0, 5, 0], [0, 20, 0]),
    key(ACTION_CUT | BG, 0x2121, 4, 60, [0, 10, 0], [0, 20, -150]),
    key(ACTION_COPY_TO_MAIN, 0, 1, 60, [0; 3], [0; 3]),
    // Holds the view: `pan` writes it each update.
    Key { step: 0, ..key(ACTION_LERP, 0, 0, 60, [0; 3], [0; 3]) },
];

/// `keys[n]` = row `i` of [`KEYS`], a timer of 0 or less in it counted from the shot's `timer`.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[optimize(size)]
fn put(keys: &mut [Key; 4], n: usize, i: usize, timer: i16) {
    let k = &mut keys[n];
    *k = KEYS[i];
    if k.timer <= 0 {
        k.timer += timer;
    }
}

/// Where Link and the camera stand when a shot starts or updates.
#[derive(Clone, Copy)]
pub struct Frame {
    /// Link's world position (Q8) and shape yaw.
    pub player: [i32; 3],
    pub yaw: i16,
}

impl Frame {
    fn head(&self) -> [i32; 3] {
        [self.player[0], self.player[1] + (HEAD << 8), self.player[2]]
    }
}

/// The shutter queues the player's 30-tick shot before its door shot. The
/// camera already spent the first tick when the pose owner sees it. Swimming
/// freezes the player and carrying keeps the held actor (action 8).
impl OnePoint {
    pub fn reaction(&self, swimming: bool, carrying: bool, sword: bool) -> Option<(bool, usize, u32, i32)> {
        if self.cat != CAT_PLAYER || self.cs != CS_ATTENTION || swimming || carrying || self.last { return None; }
        let tick = 30 - i32::from(self.timer);
        if !(1..30).contains(&tick) { return None; }
        if self.recent {
            // PLAYER_CSACTION_69: func_80851094 then func_808511D4.
            // 2/3 speed, update rate 3/2. Blend from the old pose over eight units.
            Some((true, 2, (tick as u32) << 12, tick * 768))
        } else {
            // PLAYER_CSACTION_12: wait2waitR (six frames at 1.5), then waitR.
            // These are the free and one-handed pairs in the focus bank.
            let hand = sword as usize;
            if tick <= 4 {
                Some((false, 4 + hand, (tick as u32 * 6144).min(5 << 12), tick * 1024))
            } else {
                Some((false, 2 + hand, 0, 4096))
            }
        }
    }
}

/// The sub camera and its Camera_Unique9 state.
#[derive(Clone, Copy)]
pub struct OnePoint {
    keys: [Key; 4],
    count: u8,
    index: i8,
    key_timer: i16,
    /// `camera->timer`.
    timer: i16,
    pub cs: u16,
    pub cat: u8,
    target_pos: [i32; 3],
    target_rot: [i16; 3],
    /// The view when the shot started (`play->view`, the flags-2 targets).
    view_at: [i32; 3],
    view_eye: [i32; 3],
    view_fov: i32,
    pub eye: [i32; 3],
    pub eye_next: [i32; 3],
    pub at: [i32; 3],
    pub fov: i32,
    pub roll: i16,
    at_target: [i32; 3],
    eye_target: [i32; 3],
    /// `Player_SetCsActionWithHaltedActors`: Link's pad is held while the shot runs.
    pub halts: bool,
    recent: bool,
    /// The last key frame's action 18 ran: the main camera takes the sub camera's view.
    pub copy_to_main: bool,
    /// The main camera is the shot's parent (the last of the queue): its finish restarts the main camera's setting.
    pub last: bool,
}

/// `Camera_LERPFloorF` (Q8 or Q12 values, Q12 step).
#[inline(always)]
fn lerp_floor(target: i32, cur: i32, step: i32, min: i32) -> i32 {
    let diff = target - cur;
    if diff.abs() >= min { cur + fixed::mul(diff, step) } else { cur }
}

/// `Camera_LERPCeilF`.
#[inline(always)]
fn lerp_ceil(target: i32, cur: i32, step: i32, min: i32) -> i32 {
    let diff = target - cur;
    if diff.abs() >= min { cur + fixed::mul(diff, step) } else { target }
}

/// `Rand_ZeroOne` as Q12 from a frame counter.
pub fn rand_q12(frames: u32) -> i32 {
    let x = frames.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (x >> 20) as i32
}

/// `x * rand` for a Q12 draw, whole units.
#[inline(always)]
fn scaled(x: i32, rand: i32) -> i16 {
    ((x * rand) >> 12) as i16
}

/// Camera_Demo5 negates the two static shot tables in place. Each sign lives
/// across camera changes, independently of the other table and of the shot queue.
static mut BEYOND_DEG: i16 = 1;
static mut OVER_DEG: i16 = 2;

/// CAM_DEG_TO_BINANG for the signed degrees used by these shots (-3..3).
/// The original adds 0.5 before truncating toward zero even for a negative roll.
#[inline(always)]
fn roll_angle(deg: i16) -> i16 {
    deg * 182 + i16::from(deg < 0)
}

/// Degrees to binary angle.
#[inline(always)]
fn binang(deg: i16) -> i16 {
    ((i32::from(deg) << 16) / 360) as i16
}

/// `Actor_GetScreenPos` inside the margins `Camera_Demo5` tests ((20, 300) by (40, 200) of 320 by 240) for the view `eye`/`at`/`fov`.
#[inline(never)]
#[optimize(size)]
fn on_screen(eye: [i32; 3], at: [i32; 3], fov: i32, p: [i32; 3]) -> bool {
    let f = geo_between(eye, at);
    let d = [(p[0] - eye[0]) >> 8, (p[1] - eye[1]) >> 8, (p[2] - eye[2]) >> 8];
    let (sy, cy, sp, cp) = (fixed::sin(f.yaw), fixed::cos(f.yaw), fixed::sin(f.pitch), fixed::cos(f.pitch));
    let x = (d[2] * sy - d[0] * cy) >> 12;
    let h = (d[0] * sy + d[2] * cy) >> 12;
    let z = (h * cp + d[1] * sp) >> 12;
    let y = (d[1] * cp - h * sp) >> 12;
    // Half the fov as a binary angle: fov (Q12 degrees) * 65536 / 360 / 2 / 4096.
    let half = (fov / 45) as i16;
    let (s, c) = (fixed::sin(half) >> 4, fixed::cos(half) >> 4);
    z > 0 && (120 * x * c).abs() < 140 * z * s && (120 * y * c).abs() < 80 * z * s
}

impl OnePoint {
    /// The point `Camera_Demo5` tests the line of sight to from Link's head (`Camera_BGCheck`): a door's focus moved 50 units out of
    /// the room it faces, any other target's focus.
    #[inline(never)]
    #[optimize(size)]
    pub fn probe(r: &Request, f: &Frame) -> [i32; 3] {
        let pos = [r.pos[0] << 8, r.pos[1] << 8, r.pos[2] << 8];
        if r.cat != CAT_DOOR {
            return pos;
        }
        let side = Self::door_side(r, geo_between(pos, f.player).yaw).wrapping_sub(0x7FFF);
        [pos[0] + 50 * (fixed::sin(side) >> 4), pos[1], pos[2] + 50 * (fixed::cos(side) >> 4)]
    }

    /// `func_800C0D34`'s yaw, or for a door with one room the side of it Link is on.
    #[inline(never)]
    fn door_side(r: &Request, player_yaw_from_target: i16) -> i16 {
        r.face.unwrap_or_else(|| {
            if (i32::from(player_yaw_from_target.wrapping_sub(r.rot[1]))).abs() >= 0x4000 { r.rot[1] } else { r.rot[1].wrapping_sub(0x7FFF) }
        })
    }

    /// `OnePointCutscene_Init` with `_SetInfo` (the fixed shots) or `Camera_Demo5` (5010), the sub camera starting from the main camera's
    /// view (`eye`, `at`, `fov`). `last`: no shot waits behind this one. `blocked`: `Camera_BGCheck` from Link's head to [`Self::probe`].
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    #[allow(clippy::too_many_arguments)]
    pub fn start(r: &Request, f: &Frame, eye: [i32; 3], at: [i32; 3], fov: i32, frames: u32, last: bool, blocked: bool) -> Option<OnePoint> {
        let mut keys = [NO_KEY; 4];
        let rand = rand_q12(frames);
        let mut timer = r.timer;
        let mut halts = true;
        let mut recent = false;
        let player = r.cat == CAT_PLAYER && r.cs == CS_ATTENTION;
        let (target_pos, target_rot) = if player {
            (f.head(), [0, f.yaw, 0])
        } else {
            ([r.pos[0] << 8, r.pos[1] << 8, r.pos[2] << 8], r.rot)
        };
        // Each key frame is a row of `KEYS` (`put`) with the fields that depend on the shot written over it.
        let count = if r.cs == 3010 {
            // Bg_Ydan_Maruta's ladder: one fixed shot of the ladder from across room 2 (65 degrees).
            put(&mut keys, 0, K_LADDER, timer);
            halts = false;
            1
        } else if r.cs == 3020 {
            // A wall web burning (Bg_Ydan_Sp): a cut beside the web, then a slow pan across it, the side picked by the frame's parity and
            // the eye moved up to 15 to the side.
            let side = if frames & 1 != 0 { -1 } else { 1 };
            let spread = scaled(15, rand);
            put(&mut keys, 0, K_WEB_CUT, timer);
            keys[0].at[0] = 60 * side;
            keys[0].eye[0] = 50 * side + spread;
            put(&mut keys, 1, K_WEB_PAN, timer);
            keys[1].at[0] = -50 * side;
            keys[1].eye[0] = -60 * side + spread;
            2
        } else if r.cs == 3040 {
            // Bg_Ydan_Hasi's three platforms rising in room 10: a fixed shot, then the main camera takes it over.
            put(&mut keys, 0, K_PLATFORMS, timer);
            put(&mut keys, 1, K_HAND_OVER_FIXED, timer);
            2
        } else if r.cs == CS_ENTRY_PAN {
            put(&mut keys, 0, K_SPLINE, timer);
            1
        } else if r.cs == CS_ATTENTION {
            // Camera_Demo5: the key frames by where the target, Link and the camera are. `hand` is the hand-over's key frame count; a
            // shot that is not the last loses them and keeps its timer.
            let rand2 = rand_q12(frames.wrapping_add(1));
            let head = f.head();
            let player_from_target = geo_between(target_pos, f.player);
            let eye_dist = geo_between(target_pos, eye).r >> 8;
            let eye_from_player = geo_between(head, eye);
            let across = eye_from_player.yaw.wrapping_sub(player_from_target.yaw);
            let (count, hand) = if player {
                if eye_from_player.r > 30 << 8 {
                    put(&mut keys, 0, K_CUT_HERE, timer);
                    put(&mut keys, 1, K_LINK_FAR, timer);
                    keys[1].at[2] = scaled(10, rand);
                    keys[1].eye[0] = scaled(10, rand2);
                } else {
                    put(&mut keys, 0, K_LINK_NEAR_CUT, timer);
                    put(&mut keys, 1, K_LINK_NEAR, timer);
                    keys[1].eye[0] = scaled(10, rand);
                }
                (3, 1)
            } else if player_from_target.r < 30 << 8 {
                // Link stands on the target (a floor switch).
                put(&mut keys, 0, if on_screen(eye, at, fov, target_pos) { K_CUT_HERE } else { K_SWITCH_OFF_SCREEN }, timer);
                put(&mut keys, 1, K_SWITCH_DOWN, timer);
                put(&mut keys, 2, K_SWITCH_UP, timer);
                (4, 2)
            } else if eye_dist < 300 && eye_from_player.r < 30 << 8 {
                // The eye is at Link's head (first person) and the target near: turn from Link's face to the target.
                put(&mut keys, 0, K_FIRST_PERSON, timer);
                (2, 1)
            } else if eye_dist < 700 && i32::from(across).abs() < 0x36B0 {
                if on_screen(eye, at, fov, target_pos) && eye_from_player.r > 30 << 8 {
                    // The target is in view: hold the view and narrow it.
                    put(&mut keys, 0, K_IN_VIEW, timer);
                    (2, 1)
                } else {
                    // A cut beyond Link toward the target, then back behind Link.
                    let flip = if eye_from_player.yaw.wrapping_sub(player_from_target.yaw) > 0 { -1 } else { 1 };
                    put(&mut keys, 0, K_BEYOND, timer);
                    // SAFETY: the camera owns this state, like LAST_CATEGORY.
                    unsafe {
                        if flip < 0 { BEYOND_DEG = -BEYOND_DEG; }
                        keys[0].roll = roll_angle(BEYOND_DEG);
                    }
                    keys[0].at[2] = (eye_dist * 6 / 10) as i16;
                    keys[0].eye[0] = flip * scaled(10, rand);
                    keys[0].eye[2] = eye_dist as i16 + 50;
                    put(&mut keys, 1, K_BEYOND_BACK, (eye_dist / 200) as i16 + 8);
                    (3, 2)
                }
            } else if r.cat == CAT_DOOR {
                // A door seen from its room: the door from the front, then from over Link's shoulder, then behind Link.
                let face = Self::door_side(r, player_from_target.yaw);
                let yaw = if r.rot[1] == face { 180 } else { 0 };
                let side = if player_from_target.yaw.wrapping_sub(face) < 0 { 1 } else { -1 };
                let sway = scaled(20 * side, rand);
                // The original computes the roll before rounding the yaw sway to a degree.
                let angle = -side * ((rand * rand2) >> 22);
                let tilt = roll_angle(angle as i16);
                put(&mut keys, 0, K_DOOR_FRONT, timer);
                keys[0].at[1] = yaw;
                keys[0].eye[1] = yaw + sway;
                put(&mut keys, 1, K_DOOR_SHOULDER, timer);
                keys[1].at[1] = yaw;
                keys[0].roll = tilt;
                keys[1].roll = tilt;
                put(&mut keys, 2, K_BEHIND, (eye_dist / 250) as i16 + 6);
                keys[2].roll = roll_angle(2);
                if blocked {
                    keys[1].action = ACTION_LERP_GEO | BG;
                    keys[2].action = ACTION_CUT | BG;
                    keys[2].timer = 5;
                }
                (4, 2)
            } else {
                // Anything else: a cut beyond the target, looking back at it over Link, then behind Link.
                let dist = player_from_target.r >> 8;
                let (mut at_z, mut eye_z, mut eye_x) = (50, 300, 0);
                if dist < 200 {
                    eye_z = dist as i16;
                    at_z = (dist / 4) as i16;
                }
                if dist < 400 {
                    eye_x = scaled(25, rand);
                }
                put(&mut keys, 0, K_OVER, timer);
                keys[0].at[2] = at_z;
                keys[0].eye[0] = eye_x;
                keys[0].eye[2] = eye_z;
                put(&mut keys, 1, if blocked { K_BEHIND_CUT } else { K_BEHIND }, (eye_dist / 200) as i16 + 8);
                // SAFETY: the camera owns this state, like LAST_CATEGORY.
                unsafe {
                    if !last && frames & 1 != 0 { OVER_DEG = -OVER_DEG; }
                    keys[0].roll = roll_angle(OVER_DEG);
                    keys[1].roll = keys[0].roll;
                }
                (3, 2)
            };
            // Action 18 always closes the list; a shot that is not the last loses the hand-over key frames and keeps its timer.
            put(&mut keys, count - 1, K_HAND_OVER, timer);
            // SAFETY: single-threaded.
            unsafe {
                LAST_CATEGORY = r.cat;
                recent = (frames.wrapping_sub(PREV_ACTION_FRAME) as i32).unsigned_abs() <= 3000;
                PREV_ACTION_FRAME = frames;
                let elapsed = frames.wrapping_sub(PREV_SFX_FRAME);
                PREV_SFX_FRAME = frames;
                if (elapsed as i32).unsigned_abs() > 50 {
                    crate::sfx::play_id(if r.alternate_chime { 0x4807 } else { 0x4802 });
                }
            }
            if last {
                timer += keys[count - hand..count].iter().map(|k| k.timer).sum::<i16>();
                count
            } else {
                count - hand
            }
        } else {
            return None;
        };
        Some(OnePoint {
            keys, count: count as u8, index: -1, key_timer: 1, timer, cs: r.cs, cat: r.cat, target_pos, target_rot,
            view_at: at, view_eye: eye, view_fov: fov, eye, eye_next: eye, at, fov, roll: 0, at_target: at, eye_target: eye, halts,
            copy_to_main: false, last, recent,
        })
    }

    /// The entry pan's request. The script stops on frame 165 and the main camera is back ten updates later, as after the Field's pan
    /// (field.rs).
    pub const ENTRY: Request = Request { cs: CS_ENTRY_PAN, timer: 165 + 10 + 1, cat: 1, alternate_chime: false, pos: [0; 3], rot: [0; 3], face: None };

    /// One update of the entry pan (after [`Self::update`]): `Camera_Demo1` steps the script's splines once a frame. The pan looks at no
    /// target, so its spline clock (key point, fraction) is kept in `target_pos`, which `start` leaves at 0.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn pan(&mut self) {
        if let Some(cam) = crate::titlecam::TitleCam::new(&PAN.0) {
            let mut s = crate::titlecam::SplineState::at_point(self.target_pos[0], self.target_pos[1]);
            cam.step(&mut s, 0);
            (self.target_pos[0], self.target_pos[1]) = s.clock();
            self.eye = s.eye.map(|v| v << 4);
            self.eye_next = self.eye;
            self.at = s.at.map(|v| v << 4);
            self.fov = s.fov;
        }
    }

    /// The target of one byte of view flags (`flags`, the at byte or the eye byte) for a key frame's init `init`: see the module.
    /// `cur` is the current at or eyeNext, `prev` the target of the previous update, `view` the view's at or eye, `look` the point
    /// flags 5 turn around (the at target).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[inline(never)]
    #[optimize(size)]
    #[allow(clippy::too_many_arguments)]
    fn target(&self, flags: u16, init: [i16; 3], cur: [i32; 3], prev: [i32; 3], view: [i32; 3], new_key: bool, f: &Frame, look: [i32; 3]) -> [i32; 3] {
        let low = flags & 0x7F;
        let geo = if flags & 0x80 != 0 {
            Geo { r: i32::from(init[2]) << 8, pitch: binang(init[0]), yaw: binang(init[1]) }
        } else {
            geo_of(i32::from(init[0]), i32::from(init[1]), i32::from(init[2]))
        };
        // Range tests, not equalities: an equality chain on 1..5 becomes a jump table in resident data, which an image may not use.
        let (base, turn) = if low & 0x60 != 0 {
            if low & 4 != 0 && !new_key {
                return prev;
            }
            // Link (0x20) or the target (0x40): focus (1), world position (2) or world position and shape (4); the original's focus
            // and world rotations are the shape's for these actors.
            if low & 0x20 != 0 {
                (if low & 0xF == 1 { f.head() } else { f.player }, Some([0, f.yaw]))
            } else {
                (self.target_pos, Some([self.target_rot[0], self.target_rot[1]]))
            }
        } else if low == 0 || low > 5 {
            return cur;
        } else if low >= 4 {
            // Turned by the direction from the target's focus to Link (his head's height, his feet's x and z).
            let dir = geo_between(self.target_pos, f.head());
            return add_geo(if low < 5 { self.target_pos } else { look }, &Geo { r: geo.r, pitch: geo.pitch.wrapping_add(dir.pitch), yaw: geo.yaw.wrapping_add(dir.yaw) });
        } else if low >= 2 {
            if !new_key {
                return prev;
            }
            (if low < 3 { view } else { cur }, None)
        } else {
            ([0; 3], None)
        };
        match turn {
            Some(rot) => add_geo(base, &Geo { r: geo.r, pitch: geo.pitch.wrapping_sub(rot[0]), yaw: geo.yaw.wrapping_add(rot[1]) }),
            None => [base[0] + (i32::from(init[0]) << 8), base[1] + (i32::from(init[1]) << 8), base[2] + (i32::from(init[2]) << 8)],
        }
    }

    /// One `Camera_Unique9` update: whether the shot still runs (false once it is over: `Camera_Finish` gives the view back), and
    /// whether the key frame asks for `Camera_BGCheck(camera, at, eye)` on the new eye, which the caller applies.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn update(&mut self, f: &Frame) -> (bool, bool) {
        if self.key_timer > 0 {
            self.key_timer -= 1;
        }
        let new_key = self.key_timer == 0;
        if new_key {
            self.index += 1;
            if self.index as u8 >= self.count {
                // Every key frame has run.
                return (false, false);
            }
            self.key_timer = self.keys[self.index as usize].timer;
        }
        let key = self.keys[self.index as usize];
        self.at_target = self.target(key.view & 0xFF, key.at, self.at, self.at_target, self.view_at, new_key, f, self.at);
        self.eye_target = self.target(key.view >> 8, key.eye, self.eye_next, self.eye_target, self.view_eye, new_key, f, self.at_target);
        let fov_target = if key.view == 2 { self.view_fov } else if key.view == 0 { self.fov } else { i32::from(key.fov) * ONE };
        let action = key.action & 0x1F;
        let step = i32::from(key.step);
        let n = i32::from(self.key_timer.max(1));
        if action == ACTION_CUT {
            self.at = self.at_target;
            self.eye_next = self.eye_target;
            self.fov = fov_target;
            self.roll = key.roll;
        } else if action == ACTION_LERP_GEO || action == ACTION_LERP {
            let to = if action == ACTION_LERP_GEO {
                // at->eyeNext and at_target->eye_target as geographic offsets, 1 / keyFrameTimer of the way, from the current at.
                let cur = geo_between(self.at, self.eye_next);
                let to = geo_between(self.at_target, self.eye_target);
                let g = Geo {
                    r: cur.r + (to.r - cur.r) / n,
                    pitch: cur.pitch.wrapping_add((i32::from(to.pitch.wrapping_sub(cur.pitch)) / n) as i16),
                    yaw: cur.yaw.wrapping_add((i32::from(to.yaw.wrapping_sub(cur.yaw)) / n) as i16),
                };
                add_geo(self.at, &g)
            } else {
                core::array::from_fn(|i| self.eye_next[i] + (self.eye_target[i] - self.eye_next[i]) / n)
            };
            for i in 0..3 {
                self.eye_next[i] = lerp_floor(to[i], self.eye_next[i], step, 1 << 8);
                let a = self.at[i] + (self.at_target[i] - self.at[i]) / n;
                self.at[i] = lerp_floor(a, self.at[i], step, 1 << 8);
            }
            self.fov = lerp_floor(self.fov + (fov_target - self.fov) / n, self.fov, step, ONE / 100);
            // Camera_LERPFloorS(BINANG_LERPIMPINV(...), roll, step, 10).
            let delta = (i32::from(key.roll) - i32::from(self.roll)) / n;
            if delta.abs() >= 10 {
                self.roll += ((delta * step + ONE / 2) / ONE) as i16;
            }
        } else if action == ACTION_APPROACH {
            for i in 0..3 {
                self.eye_next[i] = lerp_ceil(self.eye_target[i], self.eye_next[i], step, 1 << 8);
                self.at[i] = lerp_ceil(self.at_target[i], self.at[i], step, 1 << 8);
            }
            self.fov = lerp_ceil(fov_target, self.fov, step, ONE);
            // Both approach rows keep the preceding cut's roll.
        } else {
            if action == ACTION_COPY_TO_MAIN {
                self.copy_to_main = true;
            }
            self.eye = self.eye_next;
            return (false, false);
        }
        self.eye = self.eye_next;
        if self.timer > 0 {
            self.timer -= 1;
        }
        (self.timer != 0, key.action & BG != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: Frame = Frame { player: [0; 3], yaw: 0 };

    /// The Deku Tree's entry pan goes where the script's own reader takes `gDekuTreeIntroCs`, frame for frame, and ends at the door.
    #[test]
    fn entry_pan_follows_the_script() {
        let mut shot = OnePoint::start(&OnePoint::ENTRY, &STILL, [0; 3], [0, 0, 256], 60 * ONE, 0, true, false).unwrap();
        assert!(shot.halts && shot.last);
        let cam = crate::titlecam::TitleCam::new(&PAN.0).expect("the camera parses");
        let mut spline = crate::titlecam::SplineState::new();
        for frame in 1..=175 {
            assert_eq!(shot.update(&STILL), (true, false));
            shot.pan();
            crate::cutscene::camera_step(&cam, &mut spline, frame + 1);
            assert_eq!((shot.eye, shot.at, shot.fov), (spline.eye.map(|v| v << 4), spline.at.map(|v| v << 4), spline.fov), "frame {frame}");
            if frame == 1 { assert!(shot.eye[1] >> 8 >= 465); }
        }
        assert!((shot.eye[1] >> 8) < 60);
        assert!(!shot.update(&STILL).0);
    }

    /// Every shot `start` builds over a grid of requests (the ladder, web and platform shots and the attention shot of each category,
    /// with and without a door face), Link and camera places (on the target, near, far, first person, behind), frames, `last` and
    /// `blocked`, folded into one digest of every key frame and field. Taken before the key frames became a table: the same camera keys.
    #[test]
    fn every_shot_start_builds_is_unchanged() {
        fn eat(h: &mut u64, v: i64) {
            for b in v.to_le_bytes() {
                *h = (*h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut built = 0;
        let targets = [[0, 0, 0], [0, 20, 200], [150, 40, -90], [-600, 0, 400], [10, 0, 10], [900, 60, 900]];
        let players = [[0, 0, 0], [20, 0, 5], [0, 0, 250], [-300, 0, 100], [500, 0, -650]];
        let eyes = [([0, 40, 0], [0, 40, 50]), ([0, 80, -150], [0, 40, 0]), ([400, 120, 0], [0, 40, 0]), ([-90, 60, 700], [0, 20, 200])];
        for cs in [3010u16, 3020, 3040, CS_ATTENTION, 4000] {
            for cat in [CAT_SWITCH, CAT_PLAYER, CAT_PROP, CAT_DOOR, 1] {
                for face in [None, Some(0x4000i16), Some(-0x8000i16)] {
                    for rot in [0i16, 0x7FFF, -0x2000] {
                        for (t, target) in targets.iter().enumerate() {
                            for player in players {
                                for (eye, at) in eyes {
                                    for frames in [0u32, 7, 1234] {
                                        for last in [true, false] {
                                            for blocked in [false, true] {
                                                let r = Request { alternate_chime: false, cs, timer: 25 + t as i16, cat, pos: *target, rot: [0, rot, 0], face };
                                                let f = Frame { player: player.map(|v| v << 8), yaw: rot.wrapping_add(0x1000) };
                                                let op = OnePoint::start(&r, &f, eye.map(|v| v << 8), at.map(|v| v << 8), (50 + t as i32) * ONE, frames, last, blocked);
                                                let Some(op) = op else { eat(&mut h, -1); continue };
                                                built += 1;
                                                for k in &op.keys[..] {
                                                    for v in [i32::from(k.action), i32::from(k.fov), i32::from(k.view), i32::from(k.timer), i32::from(k.step)] { eat(&mut h, v.into()); }
                                                    for v in k.at.iter().chain(&k.eye) { eat(&mut h, (*v).into()); }
                                                }
                                                for v in [i32::from(op.count), i32::from(op.index), i32::from(op.key_timer), i32::from(op.timer), i32::from(op.cs), i32::from(op.cat),
                                                    i32::from(op.halts), i32::from(op.last), i32::from(op.copy_to_main), op.fov, op.view_fov] { eat(&mut h, v.into()); }
                                                for v in op.target_pos.iter().chain(&op.view_at).chain(&op.view_eye).chain(&op.eye).chain(&op.eye_next).chain(&op.at).chain(&op.at_target).chain(&op.eye_target) { eat(&mut h, (*v).into()); }
                                                for v in op.target_rot { eat(&mut h, v.into()); }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        eprintln!("onepoint start digest {h:#018x} over {built} shots");
        assert_eq!((h, built), (0x3d86_8124_fcff_258e, 259_200));
    }

    fn shot(cs: u16, timer: i16, pos: [i32; 3]) -> OnePoint {
        let r = Request { alternate_chime: false, cs, timer, cat: 0, pos, rot: [0; 3], face: None };
        OnePoint::start(&r, &STILL, [0; 3], [0; 3], 60 * ONE, 0, true, false).unwrap()
    }

    #[test]
    fn the_ladder_shot_cuts_to_its_fixed_view_and_ends_with_its_timer() {
        let mut op = shot(3010, 50, [0; 3]);
        assert!(op.update(&STILL).0);
        assert_eq!(op.eye, [-1255 << 8, 735 << 8, 1255 << 8]);
        assert_eq!(op.at, [-1185 << 8, 655 << 8, 1185 << 8]);
        let mut n = 1;
        while op.update(&STILL).0 {
            n += 1;
        }
        assert_eq!(n, 49);
    }

    #[test]
    fn the_platform_shot_hands_its_view_to_the_main_camera() {
        let mut op = shot(3040, 30, [0; 3]);
        while op.update(&STILL).0 {}
        assert!(op.copy_to_main);
        assert_eq!(op.eye, [-550 << 8, 920 << 8, -150 << 8]);
    }

    #[test]
    fn the_web_shot_pans_from_one_side_of_the_web_to_the_other() {
        let mut op = shot(3020, 40, [100, 0, 100]);
        assert!(op.update(&STILL).0);
        let first = op.eye;
        assert!(((first[0] >> 8) - 150).abs() <= 16, "beside the web: {:?}", first.map(|v| v >> 8));
        while op.update(&STILL).0 {}
        assert!(op.eye[0] >> 8 < 100, "the eye crossed to the other side: {:?}", op.eye.map(|v| v >> 8));
    }

    fn attention_shot(cat: u8, pos: [i32; 3], f: &Frame, eye: [i32; 3], at: [i32; 3], last: bool) -> OnePoint {
        let r = Request { alternate_chime: false, cs: CS_ATTENTION, timer: 30, cat, pos, rot: [0; 3], face: None };
        OnePoint::start(&r, f, eye.map(|v| v << 8), at.map(|v| v << 8), 60 * ONE, 7, last, false).unwrap()
    }

    #[test]
    fn attention_roll_uses_signed_camera_angles_and_persistent_shot_signs() {
        for deg in -3..=3 {
            assert_eq!(roll_angle(deg), (f32::from(deg) * 182.04167 + 0.5) as i16);
        }
        let over = |last| attention_shot(CAT_PROP, [0, 0, 1000], &STILL, [0, 80, -150], [0, 40, 0], last);
        let mut a = over(true);
        assert!(a.update(&STILL).0);
        assert!(matches!(a.roll, 364 | -363));
        let mut b = over(false); // odd frame in the queued shot
        assert!(b.update(&STILL).0);
        assert_eq!(a.roll + b.roll, 1);
        assert_eq!(over(true).keys[0].roll, b.roll);
        assert_eq!(over(false).keys[0].roll, a.roll);
    }

    #[test]
    fn door_holds_the_first_tilt_then_levels_to_the_two_degree_cut() {
        let mut op = attention_shot(CAT_DOOR, [0, 0, 1000], &STILL, [0, 80, -150], [0, 40, 0], true);
        let first = op.keys[0].roll;
        assert_eq!(op.keys[1].roll, first);
        assert_eq!(op.keys[2].roll, 364);
        let mut reached = false;
        while op.update(&STILL).0 {
            if op.index < 2 { assert_eq!(op.roll, first); }
            if op.index == 2 && op.key_timer == 1 {
                assert!((op.roll - 364).abs() <= 1);
                reached = true;
            }
        }
        assert!(reached);
    }

    #[test]
    fn a_target_in_view_holds_the_view_and_narrows_it() {
        // Link at the origin facing +z, the camera 150 behind him, a torch 200 ahead of him in view.
        let f = Frame { player: [0; 3], yaw: 0 };
        let mut op = attention_shot(CAT_PROP, [0, 20, 200], &f, [0, 80, -150], [0, 40, 0], true);
        let mut frames = 0;
        while op.update(&f).0 {
            frames += 1;
            assert_eq!(op.eye, [0, 80 << 8, -150 << 8]);
        }
        assert!(op.copy_to_main);
        assert_eq!(op.fov, 45 * ONE);
        assert_eq!(frames, 30);
    }

    #[test]
    fn a_door_behind_the_camera_is_seen_from_its_front_then_from_behind_link() {
        // The door 150 behind the camera's back, facing Link: a cut 250 in front of it, then the hand-over behind Link.
        let f = Frame { player: [0; 3], yaw: 0 };
        let mut op = attention_shot(CAT_DOOR, [0, 0, -300], &f, [0, 80, -150], [0, 40, 0], true);
        assert!(op.update(&f).0);
        let cut = op.eye.map(|v| v >> 8);
        assert!((cut[2] + 50).abs() <= 25 && cut[0].abs() <= 100, "250 in front of the door: {cut:?}");
        assert_eq!(op.at.map(|v| v >> 8), [0, 0, -250]);
        while op.update(&f).0 {}
        assert!(op.copy_to_main);
        assert!(op.eye[2] >> 8 < 0, "back behind Link: {:?}", op.eye.map(|v| v >> 8));
    }

    #[test]
    fn shutter_reaction_uses_previous_attention_and_releases_with_the_camera() {
        clear();
        let f = Frame { player: [0; 3], yaw: 0 };
        let shot = |cat, frames| {
            let r = Request { alternate_chime: false, cs: CS_ATTENTION, timer: 30, cat, pos: [0, 0, 140], rot: [0; 3], face: None };
            OnePoint::start(&r, &f, [0, 80 << 8, -150 << 8], [0, 40 << 8, 0], 60 * ONE, frames, false, false).unwrap()
        };
        let mut op = shot(CAT_PLAYER, 2984);
        assert!(op.reaction(false, false, false).is_none());
        for i in 1..30 {
            assert!(op.update(&f).0);
            assert_eq!(op.reaction(false, false, false), Some((true, 2, i << 12, i as i32 * 768)));
            assert!(op.reaction(true, false, false).is_none());
            assert!(op.reaction(false, true, false).is_none());
        }
        assert!(!op.update(&f).0);
        assert!(op.reaction(false, false, false).is_none());
        let mut door = shot(CAT_DOOR, 3100);
        door.update(&f);
        assert!(door.reaction(false, false, false).is_none());
        let mut wait = shot(CAT_PLAYER, 6101);
        for i in 1..=5 {
            wait.update(&f);
            for hand in [false, true] {
                let pose = wait.reaction(false, false, hand).unwrap();
                assert_eq!(pose.1, if i == 5 { 2 } else { 4 } + hand as usize);
                assert_eq!(pose.2, [0, 6144, 12288, 18432, 20480, 0][i]);
            }
        }
        let mut wrap = shot(CAT_PLAYER, u32::MAX - 20);
        wrap.update(&f);
        assert!(!wrap.reaction(false, false, false).unwrap().0);
        let mut recent = shot(CAT_PLAYER, 7);
        recent.update(&f);
        assert!(recent.reaction(false, false, false).unwrap().0);
        clear();
    }

    #[test]
    fn links_shot_rises_and_keeps_its_eye_when_it_is_not_the_last() {
        let f = Frame { player: [0; 3], yaw: 0 };
        let mut op = attention_shot(CAT_PLAYER, [0; 3], &f, [0, 80, -150], [0, 40, 0], false);
        let mut frames = 0;
        while op.update(&f).0 {
            frames += 1;
        }
        assert!(!op.copy_to_main);
        assert_eq!(frames, 29);
        assert!(op.at[1] >> 8 >= 55, "at rose 20: {:?}", op.at.map(|v| v >> 8));
    }

    #[test]
    fn the_queue_plays_link_before_the_door_skips_a_second_door_and_waits_for_the_running_shot() {
        clear();
        attention(CAT_DOOR, [1, 0, 0], 0, None);
        attention(CAT_PLAYER, [0; 3], 0, None);
        attention(CAT_DOOR, [2, 0, 0], 0, None);
        assert_eq!(next(None).map(|r| r.cat), Some(CAT_PLAYER));
        assert_eq!(next(Some((CS_ATTENTION, CAT_PLAYER))).map(|r| r.cat), None);
        let door = next(None).unwrap();
        assert_eq!((door.cat, door.pos[0]), (CAT_DOOR, 1));
        assert!(next(None).is_none());
        // A door asked while the switch's shot runs plays after it (one test: the queue is one static).
        attention(CAT_SWITCH, [0; 3], 0, None);
        assert_eq!(next(None).map(|r| r.cat), Some(CAT_SWITCH));
        attention(CAT_DOOR, [0; 3], 0, None);
        assert!(next(Some((CS_ATTENTION, CAT_SWITCH))).is_none());
        assert_eq!(next(None).map(|r| r.cat), Some(CAT_DOOR));
    }
}
