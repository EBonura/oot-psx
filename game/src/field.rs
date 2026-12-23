//! Hyrule Field's first arrival: the establishing pan the original plays the first time Link enters by ENTR_HYRULE_FIELD_3 (the
//! Lost Woods exit, where Saria's farewell sends him).
//!
//! `Cutscene_HandleEntranceTriggers` (z_demo.c, `sEntranceCutsceneTable`): entering by `ENTR_HYRULE_FIELD_3` with EVENTCHKINF_A0
//! clear sets the flag, plays `gHyruleFieldIntroCs` and clears `showTitleCard`, so `Player_Init` shows no place-name card; the
//! script's `CS_MISC_SHOW_TITLE_CARD` (frame 40) shows it under the pan instead, and its `CS_MISC_STOP_CUTSCENE` (frame 330) starts
//! the ten-update handoff. The script has two camera shots and no cues: Link stands at his spawn while the camera pans from the castle across
//! the field to the forest exit. It plays through the shared reader ([`crate::cutscene`]) in the greeting's slot
//! (`greeting_update`), whose player, camera and letterbox handling it shares.
//!
//! The Field's own bundle (chunk [`crate::CHUNK_FIELD_ARRIVAL`], read with the Forest kit for the Field: `gameplay_objects::field_views`):
//! the script (OTCM blob, script bytes), the Field's minimap (`minimap.rs`, area 0) and the music's day parts (`music.rs`
//! field_day). The bundle stays while the Field is live.

pub const PARTS: usize = 9;
/// En_Owl, OWL_OUTSIDE_KOKIRI. The supplied spot00 placement and the
/// absence of push surfaces are verified in the player-check harness.
pub const OWL_POS: [i32; 3] = [4284, 182, 7877];
pub const OWL_SWITCH: u8 = 12;
pub const OWL_EVENT: u16 = 0x6F;
pub const PART_SCRIPT: usize = 0;
pub const PART_MINIMAP: usize = 2;
/// The music's day parts (`field_day.pak`, `music::field_day`).
pub const PART_DAY: usize = 3;

/// `ENTR_HYRULE_FIELD_3`: the Lost Woods exit (spawn 3), `CS_DEST_HYRULE_FIELD_FROM_FAIRY_OCARINA`'s entrance.
pub const ENTRANCE: u16 = 0x0185;
/// `EVENTCHKINF_A0`: Link has been to Hyrule Field.
pub const EVENT_ARRIVED: u16 = 0xA0;
/// `CS_MISC_SHOW_TITLE_CARD`.
pub const MISC_SHOW_TITLE_CARD: u16 = 0x0F;

/// The pan waits for the Field's load (set by the scene change's trigger, read by the kit load and taken when the script starts).
pub static mut PENDING: bool = false;
/// The entrance trigger runs CutsceneHandler_StartScript, filling the timer
/// to 1. CutsceneHandler_StopScript steps it back to 0 by 0.1 per update.
/// Count the stop command itself separately from those ten updates.
#[derive(Clone, Copy)]
pub struct Pan(u8);
impl Pan {
    pub const fn new(active: bool) -> Self { Self(if active { 1 + 10 } else { 0 }) }
    pub fn active(self) -> bool { self.0 != 0 }

    /// The clock and sub-camera hold at the stop frame until this returns true.
    /// The ordinary Saria greeting releases immediately as before.
    #[inline(always)]
    pub fn finished(&mut self, stopped: bool) -> bool {
        if !stopped { return false; }
        self.0 = self.0.saturating_sub(1);
        !self.active()
    }
}
pub static mut PAN: Pan = Pan::new(false);

/// Gate builds: [the pan's clock, 1 playing | 2 ended, the clock frame the place-name card started on, minimap scene loaded].
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_FIELD: [u32; 4] = [0; 4];

/// `Cutscene_HandleEntranceTriggers` for the Field's row: whether entering by `entrance` starts the pan (the caller then sets
/// EVENTCHKINF_A0 and drops the entrance's place-name card).
pub fn trigger(entrance: u16, arrived: bool) -> bool {
    entrance == ENTRANCE && !arrived
}

/// The pan starts once the Field's gameplay is live (its load done, `scene` the Field) while it waits ([`PENDING`]).
#[inline(never)]
pub fn due(scene: crate::scene_runtime::SceneId, loaded: bool) -> bool {
    // SAFETY: single-threaded.
    loaded && scene == crate::scene_runtime::SceneId::HyruleField && unsafe { PENDING }
}

/// Whether `CutsceneCmd_Misc` shows the place-name card on clock frame `frame` (its first frame, `isFirstFrame`).
#[inline(always)]
pub fn title_card_at(commands: &crate::cutscene::Commands, frame: u32) -> bool {
    commands.misc_window(MISC_SHOW_TITLE_CARD).is_some_and(|(start, _)| u32::from(start) == frame)
}

#[cfg(test)]
#[path = "text_index.rs"]
mod sign_index;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cutscene::Commands;

    #[test]
    fn each_placed_field_arrow_opens_its_own_gameplay_message() {
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let list = std::fs::read(format!("{root}/scenes/spot00_play_room_0.oact")).unwrap();
        let pack = std::env::var("OOT_TEST_PAK").ok().map(|dir|
            std::fs::read(format!("{dir}/room_29.psxc")).expect("Forest text pack"));
        let mut buffer = vec![0; pack.as_ref().map_or(0, |p| sign_index::buffer_bytes(p).unwrap())];
        let mut count = 0;
        for entry in list[8..].chunks_exact(16) {
            if u16::from_le_bytes([entry[0],entry[1]]) != 0x39 || entry[14] != 0x0a { continue; }
            let id = 0x300 | u16::from(entry[15]);
            let raw;
            let bytes = if let Some(p) = &pack {
                sign_index::read(p, id, &mut buffer).unwrap_or_else(|| panic!("missing {id:#x}"))
            } else {
                raw = std::fs::read(format!("{root}/text/msg_0x{id:X}.omsg")).unwrap();
                &raw
            };
            let msg = crate::message::Message::new(bytes).unwrap();
            assert_eq!(msg.text_id, id);
            assert!(msg.gameplay_supported(), "{id:#x}");
            count += 1;
        }
        assert_eq!(count, 7);
    }

    #[test]
    fn field_trigger_and_script() {
        assert!(trigger(ENTRANCE, false));
        assert!(!trigger(ENTRANCE, true));
        assert!(!trigger(0x0181, false));
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let bytes = std::fs::read(format!("{root}/scenes/spot00_intro.ocs")).unwrap();
        let c = Commands::new(&bytes).expect("the pan's script parses");
        assert_eq!(c.stop_frame(), Some(330));
        assert!(title_card_at(&c, 40) && !title_card_at(&c, 39) && !title_card_at(&c, 41));
        assert_eq!(c.destination(), None);
        let otcm = std::fs::read(format!("{root}/scenes/spot00_intro.otcm")).unwrap();
        let cam = crate::titlecam::TitleCam::new(&otcm).expect("the pan's camera parses");
        assert!(cam.player_command(100).is_none());

        let mut play = crate::cutscene::Play::start(crate::cutscene::Script::new(&otcm, &bytes).unwrap());
        let mut pan = Pan::new(true);
        let mut cards = 0;
        for _ in 0..330 {
            cards += u32::from(title_card_at(&play.script.commands, play.frame));
            assert_eq!(play.tick(false), None);
            assert!(!pan.finished(play.stopped));
        }
        assert_eq!(cards, 1);
        assert!(play.stopped && pan.active());
        let view = play.view;
        for elapsed in 1..=10 {
            assert_eq!(play.tick(false), None);
            assert_eq!(play.frame, 330);
            assert_eq!(play.view, view);
            assert_eq!(pan.finished(play.stopped), elapsed == 10);
        }
        assert!(!pan.active());
        assert!(Pan::new(false).finished(true));
    }
}

/// A scene-local talk handle outside the owner table. Navi and the shopkeeper
/// occupy the two highest handles.
pub const OWL_HANDLE: u16 = 0xfffd;

#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_OWL: [u32; 3] = [0; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Stage { Perch, Talking, Unfold, Takeoff, Flap, Glide, Gone }

/// En_Owl's Lost Woods exit instance. XZ use Q8, Y uses tenths to keep
/// the original fractional acceleration exact. The update rate is 20 Hz.
pub struct Owl {
    pub stage: Stage,
    pos_x: i32,
    pos_z: i32,
    height: i16,
    rise: i16,
    half_speed: i16,
    pub yaw: i16,
    target: i16,
    turn: i16,
    pub frame: u8,
    remaining: u8,
    pub blink: u8,
    pub random: crate::collectible::Random,
    parent: [[i32; 3]; 2],
    view_tick: u16,
    held: bool,
}

impl Owl {
    #[inline(always)]
    pub fn new() -> Self {
        Self {
            stage: Stage::Perch, pos_x: OWL_POS[0] << 8, pos_z: OWL_POS[2] << 8,
            height: 0, rise: 0, half_speed: 0, yaw: 0, target: 0, turn: 0,
            frame: 0, remaining: 0,
            blink: 0, random: crate::collectible::Random(1),
            parent: [[0;3];2], view_tick: 0, held: false,
        }
    }

    #[inline(always)]
    pub fn at(&self) -> [i32; 3] {
        [self.pos_x >> 8, OWL_POS[1] + i32::from(self.height) / 10, self.pos_z >> 8]
    }

    #[inline(always)]
    pub fn offer(&self, p: [i32; 3]) -> Option<i32> {
        let dx = p[0] - OWL_POS[0];
        let dz = p[2] - OWL_POS[2];
        if self.stage != Stage::Perch || dx.abs() >= 360 || dz.abs() >= 360 ||
           (p[1] - OWL_POS[1]).abs() >= 1000 { return None; }
        let d2 = dx * dx + dz * dz;
        (d2 < 360 * 360).then(|| crate::fixed::isqrt(d2))
    }

    #[inline(always)]
    pub fn greet(&mut self, right: bool) {
        self.turn = if right { 0x2000 } else { -0x2000 };
        self.stage = Stage::Talking;
    }

    #[inline(always)]
    pub fn leave(&mut self) {
        self.blink = 0;
        self.stage = Stage::Unfold;
        self.frame = 0;
    }

    #[inline(always)]
    pub fn clip(&self) -> usize {
        match self.stage { Stage::Takeoff => 1, Stage::Flap => 2, Stage::Glide => 3, _ => 0 }
    }

    /// Returns true on each NA_SE_EN_OWL_FLUTTER edge. The switch
    /// suppresses a new spawn, never the departing actor that just set it.
    // The controller lock profile occupies more actor workspace while
    // freeing resident text. Keep the same update body in both profiles.
    #[cfg_attr(feature = "gatelock", inline(never))]
    #[cfg_attr(not(feature = "gatelock"), inline(always))]
    pub fn step(&mut self, p: [i32;3], spent: bool, duration: u8) -> bool {
        use crate::fixed::{cos, sin, yaw_of, smooth_step_to_s};
        use Stage::*;
        self.blink = self.blink.saturating_sub(1);
        if self.blink == 0 { self.blink = 60 + ((self.random.zero_one()*60)>>23) as u8; }
        self.frame = self.frame.wrapping_add(1);
        let end = self.frame >= duration;
        if end { self.frame = 0; }
        match self.stage {
            Gone => return false,
            Perch | Talking => {
                if spent { self.stage = Gone; }
                if self.stage == Perch { self.yaw = yaw_of(p[0]-OWL_POS[0], p[2]-OWL_POS[2]); }
                return false;
            }
            Unfold => if end {
                self.stage = Takeoff;
                self.target = self.yaw.wrapping_add(2*self.turn);
                self.rise = 20;
            },
            Takeoff => {
                if self.frame > 10 { smooth_step_to_s(&mut self.yaw, self.target, 2, 0x400, 0x40); }
                if self.frame > 45 { self.rise = 20; self.half_speed = 16; }
                else if self.frame > 17 { self.rise = 60; self.half_speed = 8; }
                if end {
                    self.target = self.target.wrapping_add(self.turn);
                    self.stage = Flap;
                    self.remaining = 6;
                }
            }
            Flap | Glide => {
                let dx = p[0] - (self.pos_x >> 8);
                let dz = p[2] - (self.pos_z >> 8);
                if dx.abs() > 6000 || dz.abs() > 6000 || dx*dx + dz*dz > 6000*6000 {
                    self.stage = Gone;
                    return false;
                }
                if end || self.stage == Glide {
                    if self.remaining > 0 { self.remaining -= 1; }
                    else if self.stage == Flap { self.stage = Glide; self.remaining = 160; }
                    else { self.stage = Flap; self.frame = 0; self.remaining = 6; }
                }
                smooth_step_to_s(&mut self.yaw, self.target, 2, 0x80, 0x40);
                if self.half_speed < 32 { self.half_speed += 1; }
                if self.height > 10000 {
                    if self.rise > 0 { self.rise -= 4; }
                } else if self.rise < 40 { self.rise += 2; }
            }
        }
        // Actor_MoveXZGravity advances by speed * (R_UPDATE_RATE * 0.5).
        let speed = i32::from(self.half_speed) * 192;
        self.pos_x += (sin(self.yaw) * speed) >> 12;
        self.pos_z += (cos(self.yaw) * speed) >> 12;
        self.height += self.rise * 3 / 2;
        matches!((self.stage, self.frame), (Takeoff, 2 | 9 | 23 | 40 | 58) | (Flap, 4))
    }
}

/// The Field's mirrored OnePointCutscene 8700. The normal camera is
/// suspended for the shot. It keeps its yaw, collision history and eye.
impl Owl {
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn camera(&mut self, cam: &mut crate::followcam::FollowCam, p: [i32; 3], player_yaw: i16) {
        use crate::fixed::{cos, sin};
        use crate::followcam::lerp_ceil;
        if self.stage != Stage::Talking && self.view_tick == 0 { return; }
        let mirror = if self.turn > 0 { -1 } else { 1 }; // timer -99 or -98
        let mut t = self.view_tick;
        if t == 0 {
            self.parent = [cam.eye, cam.at];
            cam.owl = true;
        }
        // Action 16 waits for the message to close. Even a fast reader
        // gets the initial close-up before the owl begins its climb.
        if t < 60 || self.stage != Stage::Talking { t += 1; }
        self.view_tick = t;
        if t > 270 {
            [cam.eye,cam.at] = self.parent;
            cam.roll = 0;
            cam.fov = 60 << 12;
            cam.owl = false;
            cam.interface.hidden = false;
            self.view_tick = 0;
            return;
        }
        cam.interface.step_local(crate::talk_camera::LETTERBOX_LARGE, false);
        cam.interface.hidden = true;
        if t > 10 && t <= 30 { return; } // 15 retains eye, at, FOV and roll.
        if t > 210 {
            // Action 2 blends to the parent target. The final return cuts
            // back to the suspended main camera, without copying subcam state.
            let n = i32::from(271 - t);
            for i in 0..3 {
                cam.at[i] += (self.parent[1][i] - cam.at[i]) / n;
                cam.eye[i] += (self.parent[0][i] - cam.eye[i]) / n;
            }
            cam.roll -= cam.roll / n as i16;
            cam.fov += ((60 << 12) - cam.fov) / n;
            return;
        }
        if t == 60 && self.stage == Stage::Talking && self.held { return; }
        if t == 60 { self.held = true; }
        // 2222 is relative to Link's world rotation. 4343 follows
        // the owl's shape rotation. The two views are mirror images.
        let (origin,yaw,at,eye,fov,roll,scale) = if t <= 10 {
            let height = 90 + (OWL_POS[1] + 80 - p[1] - 44) / 10;
            (p, player_yaw, [50*mirror,height,140], [-30*mirror,10,-20], 90, 5, 819)
        } else if t <= 60 {
            (OWL_POS, self.yaw, [-10*mirror,80,10], [20*mirror,20,120], 50, -5, 819)
        } else {
            // Action 11 tracks the departing owl without moving the eye.
            (self.at(), self.yaw, [-50*mirror,60,0], [0;3], 80, 10, 20)
        };
        let (s,c) = (sin(yaw), cos(yaw));
        let place = |xyz:[i32;3]| [
            (origin[0]<<8) + ((xyz[0]*c+xyz[2]*s)>>4),
            (origin[1]+xyz[1])<<8,
            (origin[2]<<8) + ((xyz[2]*c-xyz[0]*s)>>4),
        ];
        let target = place(at);
        let from = place(eye);
        for i in 0..3 {
            cam.at[i] = lerp_ceil(target[i], cam.at[i], scale, 256);
            if t <= 60 { cam.eye[i] = lerp_ceil(from[i], cam.eye[i], scale, 256); }
        }
        cam.roll = lerp_ceil(roll*mirror*182, i32::from(cam.roll), scale, 1) as i16;
        cam.fov = lerp_ceil(fov<<12, cam.fov, scale, 4096);
    }
}
