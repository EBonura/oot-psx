//! The Deku Tree's Door_Shutters (actor 0x2e of the scene's transition list, `z_door_shutter.c`): the door that
//! rises when Link presses A in front of it, the metal bars that drop behind him when the room he entered is not
//! yet clear (FRONT_CLEAR, type 1) or its switch is not set (FRONT_SWITCH, type 2), and the Link walk that carries him
//! through (`Player_Action_80845CA4`, the sliding door). Plain doors (SHUTTER, type 0) never bar.
//!
//! Position, facing, the two rooms, the type and the switch flag all come from the transition header, nothing from
//! route constants. Everything is i32; the door functions live in the Door owner.
use crate::{fixed, player::{self, Player}, prm::Prm, skeleton::Skm, transitions::Entry, vram};
use psx_gte::math::Mat3I16;

/// `(sin, cos)` of a binang, once for the whole image (every inlined table read costs bytes of the Door image).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[optimize(size)]
fn sincos(a: i16) -> (i32, i32) {
    (fixed::sin(a), fixed::cos(a))
}

/// Doors a room can have (every room of the tree has at most two).
pub const MAX: usize = 2;
const SHUTTER_ID: i16 = 0x2e;
pub const KIND_SHUTTER: u8 = 0;
pub const KIND_FRONT_CLEAR: u8 = 1;
pub const KIND_FRONT_SWITCH: u8 = 2;
/// `world.pos.y` rises this far when open.
const RISE: i32 = 200;
/// The door camera's first timer (`DoorShutter_InitOpeningDoorCam`'s 12): updates from the accept to the cut.
const DOOR_CAM_HOLD: u8 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Idle,
    /// Barred, waiting for the clear flag or the switch.
    Wait,
    Unbar,
    Opening,
    Closing,
    /// Link just saw the bars drop behind him (`PLAYER_CSACTION_2`, 32 updates).
    Surprise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    /// A door started to open: the room it opens into is requested (Room_RequestNewRoom on the A press).
    Cross { room: u8 },
    /// The door closed behind Link; `surprise` when it barred.
    Closed { surprise: bool },
    /// The surprise is over, Link is his own again.
    Restore,
    /// `Flags_SetClear` of this room (FRONT_CLEAR passed its wait).
    SetClear { room: u8 },
}

#[derive(Clone, Copy)]
pub struct Door {
    pub action: Action,
    pub kind: u8,
    pub flag: u8,
    /// `sides[0].room` and `sides[1].room`.
    pub rooms: [u8; 2],
    /// `actor.room`: the room Link is in (the destination while it opens).
    pub room: u8,
    pub home: [i32; 3],
    pub yaw: i16,
    pub height: i32,
    velocity: i32,
    /// Bar position in fifths: 5 closed, 0 open.
    pub bars: u8,
    timer: u8,
    crossed: bool,
    /// The sides' bgCamIndex (`sides[0]`, `sides[1]`), for the door camera.
    cams: [i8; 2],
}

#[derive(Clone, Copy)]
pub struct Set {
    pub doors: [Option<Door>; MAX],
    /// The last tick left `player->naviTextId` at -0x202: Link faces a barred door (`DoorShutter_WaitClear`,
    /// `DoorShutter_BarAndWaitSwitchFlag`), so Navi has her text about it on C-up.
    pub hint: bool,
}

impl Set {
    pub const EMPTY: Self = Self { doors: [None; MAX], hint: false };

    /// The doors of the scene's transition list that border `room`, in the state `Door_Init` leaves them for Link standing in it.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn for_room(trn: &crate::transitions::Trn<'_>, room: u8, flags: &crate::save::ActiveSceneFlags, old: &Set) -> Self {
        let mut set = Self::EMPTY;
        let mut count = 0;
        for entry in trn.entries() {
            if count < MAX {
                if let Some(mut door) = Door::from_entry(entry, room) {
                    // A door that was already running (the room change it caused) keeps its state.
                    if let Some(previous) = old.doors.iter().flatten().find(|d| d.home == door.home && d.rooms == door.rooms) {
                        door = *previous;
                    } else {
                        let open = door.unbarred(flags);
                        door.setup(open);
                    }
                    set.doors[count] = Some(door);
                    count += 1;
                }
            }
        }
        set
    }
}

impl Door {
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn from_entry(entry: &Entry, current_room: u8) -> Option<Self> {
        let kind = ((entry.params >> 6) & 0xf) as u8;
        if entry.id != SHUTTER_ID || kind > KIND_FRONT_SWITCH || (entry.front_room | entry.back_room) < 0 {
            return None;
        }
        let rooms = [entry.front_room as u8, entry.back_room as u8];
        if !rooms.contains(&current_room) {
            return None;
        }
        let home = [entry.pos_x as i32, entry.pos_y as i32, entry.pos_z as i32];
        Some(Self {
            action: Action::Idle, kind, flag: (entry.params & 0x3f) as u8, rooms, room: current_room, home, yaw: entry.rot_y,
            height: home[1], velocity: 0, bars: 0, timer: 0, crossed: false, cams: [entry.front_cam.wrapping_sub(1) as i8, entry.back_cam.wrapping_sub(1) as i8],
        })
    }

    #[inline(always)]
    fn barred(&self) -> bool {
        self.kind != KIND_SHUTTER && self.room != self.rooms[0]
    }

    /// FRONT_CLEAR waits for the room's clear flag (permanent or temporary), FRONT_SWITCH for its switch.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn unbarred(&self, flags: &crate::save::ActiveSceneFlags) -> bool {
        match self.kind {
            KIND_FRONT_CLEAR => flags.clear(self.room).unwrap_or(false) || flags.temp_clear(self.room).unwrap_or(false),
            KIND_FRONT_SWITCH => flags.switch(self.flag).unwrap_or(false),
            _ => true,
        }
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    fn setup(&mut self, open: bool) {
        if self.barred() && !open {
            self.action = Action::Wait;
            self.bars = 5;
        } else {
            self.action = Action::Idle;
            self.bars = 0;
        }
    }

    /// Link in the door's own frame (x across, y up, z along its facing), whole units.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn local(&self, p: [i32; 3]) -> [i32; 3] {
        let x = p[0] - self.home[0];
        let z = p[2] - self.home[2];
        let (sin, cos) = sincos(self.yaw);
        [(x * cos - z * sin) / fixed::ONE, p[1] - self.home[1], (x * sin + z * cos) / fixed::ONE]
    }

    /// The side of an idle door Link may open it from ([`Door::facing`]); 0 while it does anything else.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn side(&self, player: [i32; 3], yaw: i16) -> i8 {
        if self.action != Action::Idle {
            return 0;
        }
        self.facing(player, yaw)
    }

    /// `DoorShutter_GetPlayerSide`: +1 when Link is on the positive side (heading for `sides[0]`), -1 on the other, 0 when he is
    /// not within the door's range or not facing it.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn facing(&self, player: [i32; 3], yaw: i16) -> i8 {
        let p = self.local(player);
        if p[0].abs() > 20 || p[1].abs() > 15 || p[2].abs() >= 50 {
            return 0;
        }
        let mut diff = yaw.wrapping_sub(self.yaw);
        if p[2] > 0 {
            diff = (0x8000u16 as i16).wrapping_sub(diff);
        }
        if (diff as i32).abs() >= 0x3000 {
            0
        } else if p[2] >= 0 {
            1
        } else {
            -1
        }
    }

    /// Link accepted the door from `side`: the actor room becomes the destination and it starts to rise.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn activate(&mut self, side: i8) -> bool {
        if self.action != Action::Idle || (side != 1 && side != -1) {
            return false;
        }
        self.room = if side > 0 { self.rooms[0] } else { self.rooms[1] };
        self.action = Action::Opening;
        self.velocity = 0;
        self.timer = 0;
        self.crossed = false;
        true
    }

    /// One Actor_Update of the door category (after Link's own tick). `open` is the unbarring condition of this tick.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn update(&mut self, player: [i32; 3], open: bool) -> Event {
        match self.action {
            Action::Idle => {}
            Action::Wait => {
                if open {
                    self.action = Action::Unbar;
                    // DoorShutter_Unbar's actionTimer -100 (counted up on odd frames): the bars wait for the door's attention shot.
                    self.timer = 205;
                    let face = if self.rooms[0] == self.rooms[1] {
                        None
                    } else {
                        Some(if self.rooms[0] == self.room { self.yaw } else { self.yaw.wrapping_add(i16::MIN) })
                    };
                    // DoorShutter_Init sets focus 60 units above the hinge origin (except Jabu-Jabu).
                    // Camera_Demo5 and the 0xC1C1 cut use Actor_GetFocus for both eye and aim.
                    // Raising just the camera would still point at the floor. Keep collision at home.
                    let mut focus = self.home;
                    focus[1] += 60;
                    crate::onepoint::attention(crate::onepoint::CAT_DOOR, focus, self.yaw, face);
                    if self.kind == KIND_FRONT_CLEAR {
                        // DoorShutter_WaitClear also looks at Link (his shot plays first: his category is lower).
                        crate::onepoint::attention(crate::onepoint::CAT_PLAYER, [0; 3], 0, None);
                        return Event::SetClear { room: self.room };
                    }
                }
            }
            Action::Unbar => {
                if self.timer > 5 {
                    self.timer -= 1;
                    if crate::onepoint::last_category() == crate::onepoint::CAT_DOOR {
                        self.timer = 5;
                    }
                } else if self.timer > 0 {
                    self.timer -= 1;
                } else {
                    self.bars = self.bars.saturating_sub(1);
                    if self.bars == 0 {
                        self.setup(true);
                    }
                }
            }
            Action::Opening => {
                // Player_ActionHandler_1 requests the room on the A press and DoorShutter_Open rises only once it is loaded
                // (`roomCtx.status == 0`): the first opening update asks for it with the door still shut, and the read (a stall here)
                // holds that frame, Link at the shut door and the camera still behind him, before the door camera's cut.
                // The door camera holds its view for its first timer (12 updates from the accept, `Camera_Special9`), then cuts to the far
                // side. The old room cannot stay drawn once the new one is read, so the door waits shut for those updates and asks for the
                // room on the cut's update: the frame held during the read is the last one from behind Link, the door still shut.
                if !self.crossed {
                    self.timer += 1;
                    if self.timer < DOOR_CAM_HOLD {
                        return Event::None;
                    }
                    self.crossed = true;
                    return Event::Cross { room: self.room };
                }
                self.velocity = (self.velocity + 3).min(15);
                self.height = (self.height + self.velocity).min(self.home[1] + RISE);
                let (dx, dz) = (player[0] - self.home[0], player[2] - self.home[2]);
                if self.height == self.home[1] + RISE && dx * dx + dz * dz > 2500 {
                    if self.barred() && !open {
                        self.velocity = 30;
                        self.bars = 5;
                    }
                    self.action = Action::Closing;
                }
            }
            Action::Closing => {
                if self.velocity < 20 {
                    self.velocity = (self.velocity + 8).min(20);
                }
                self.height = (self.height - self.velocity).max(self.home[1]);
                if self.height == self.home[1] {
                    self.room = if self.local(player)[2] < 0 { self.rooms[0] } else { self.rooms[1] };
                    self.velocity = 0;
                    self.setup(open);
                    let surprise = self.action == Action::Wait;
                    if surprise {
                        self.action = Action::Surprise;
                        self.timer = 0;
                    }
                    return Event::Closed { surprise };
                }
            }
            Action::Surprise => {
                let previous = self.timer;
                self.timer += 1;
                if previous > 30 {
                    self.setup(open);
                    return Event::Restore;
                }
            }
        }
        Event::None
    }
}

/// `Player_Action_80845CA4`, the sliding-door walk: Link is carried 20 units ahead, then 120 beyond the accept position along the
/// door's normal, at 5 units a tick, and the control returns when he stands still at the end. Floor and animation only; the door
/// opening has already taken the wall checks off.
pub struct Walk {
    first: [i32; 3],
    second: [i32; 3],
    phase: u8,
    pub done: bool,
}

impl Walk {
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn begin(player: &mut Player, side: i8, door_yaw: i16) -> Self {
        let p = player.pos_units();
        let normal = sincos(door_yaw);
        let target = |distance: i32| [p[0] + side as i32 * distance * normal.0 / fixed::ONE, p[1], p[2] + side as i32 * distance * normal.1 / fixed::ONE];
        player.yaw = if side > 0 { door_yaw.wrapping_sub(0x8000u16 as i16) } else { door_yaw };
        player.shape_yaw = player.yaw;
        if player.speed_xz <= 0 {
            player.speed_xz = 410;
        }
        Self { first: target(20), second: target(-120), phase: 0, done: false }
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn tick(&mut self, player: &mut Player, model: &Skm<'_>) {
        player.action = player::Action::Sword;
        let p = player.pos_units();
        // The first waypoint is only tested for 30 units (`func_80845BA0`), so the tick that finds it close still moves toward it and
        // the walk to the second waypoint starts on the next one.
        let second = self.phase != 0;
        let target = if second { self.second } else { self.first };
        let (dx, dz) = (target[0] - p[0], target[2] - p[2]);
        let distance = fixed::isqrt(dx * dx + dz * dz);
        if !second && distance < 30 {
            self.phase = 1;
        }
        let requested = if second && distance < 20 { 0 } else { 5 * fixed::ONE };
        fixed::asym_step_to(&mut player.speed_xz, requested, 2 * fixed::ONE, 3 * fixed::ONE / 2);
        if requested != 0 {
            fixed::scaled_step_to_s(&mut player.yaw, fixed::yaw_of(dx, dz), 2000);
        }
        fixed::scaled_step_to_s(&mut player.shape_yaw, player.yaw, 2000);
        // Q12 speed along the yaw, into the Q8 position.
        let (sin, cos) = sincos(player.yaw);
        player.pos[0] += (player.speed_xz * sin) >> 16;
        player.pos[2] += (player.speed_xz * cos) >> 16;
        self.done = second && distance < 20 && player.speed_xz == 0;
        let anim = if player.speed_xz == 0 { player::ANIM_IDLE } else { player::ANIM_WALK };
        if player.anim.anim != anim {
            player.anim.play_loop(model, anim);
        }
        player.anim.update();
    }
}

/// One call of the doors from the main loop: the tick of the door category or the draw of the room's doors. One root and one
/// lease bridge serve both (each typed bridge costs about 450 bytes of resident code).
pub enum Op<'a, 'b> {
    Tick { set: &'a mut Set, walk: &'a mut Option<Walk>, link: &'a mut Player, cam: &'a mut crate::followcam::FollowCam, model: &'a Skm<'b>, flags: &'a crate::save::ActiveSceneFlags, accept: bool, surprised: bool },
    Draw { set: &'a Set, bank: &'a crate::tree_door_bank::Bank<'b>, camera: &'a Mat3I16, camera_t: [i32; 3], player: [i32; 3] },
    /// The room's puzzle actors (torches) ride the same root: a second root costs the owner's descriptor and veneer words, which the image has no room for.
    Puzzle(crate::puzzle_world::Op<'a, 'b>),
    /// The room's Deku scrubs (`hintnuts_world`): they ride this owner's root and lease, each separate bridge costs resident code.
    Scrub(crate::hintnuts_world::ScrubOp<'a, 'b>),
    /// A chest room kit (`Models::room_kit_load`, `None`: `room_kit_leave`): its bundle chunk and part count (`chest_site::kit_bundle`), the chest and reward
    /// views and the light's resources, workspace and materials. The Door image has the window room for them, the Box and TreasureLight images (installed
    /// last in the Deku group) and the resident image have not.
    Kit{scratch:Option<&'a mut [u32]>,models:&'a mut crate::gameplay_objects::Models,bundle:Option<(u32,usize)>, #[cfg(feature="slotkit")] tail:Option<&'static [u8]>},
    /// Does a Deku Tree room's actor list (`blob`, or the WORLD chunk `chunk` when there is none) have an admitted En_Box? Its params, if so (the room needs a kit).
    /// The list is also copied into `keep` when it is read from the pack and fits (its byte length goes to `kept`, else 0), so the room change does not read the chunk a second time.
    KitPeek{chunk:u32,blob:Option<&'a [u8]>,out:&'a mut Option<u16>,keep:&'a mut [u32],kept:&'a mut usize},
    /// `OnePoint::start` for the camera (`FollowCam::onepoint_update`), whose image has no room for it: every room with such shots has this owner.
    Shot { request: &'a crate::onepoint::Request, frame: &'a crate::onepoint::Frame, view: &'a [[i32; 3]; 2], fov: i32, frames: u32, last: bool, blocked: bool, out: &'a mut Option<crate::onepoint::OnePoint> },
    /// One update of the entry pan (`OnePoint::pan`), on the same terms.
    Pan(&'a mut crate::onepoint::OnePoint),
    /// A room change's mesh chunk `id` into `slot`, its textures straight into VRAM (`room_stream`): the room's view, or `None`.
    Room{id:u32,slot:&'a mut [u32],out:&'a mut Option<&'static [u8]>, #[cfg(feature="slotkit")] tail:&'a mut Option<&'static [u8]>},
}

/// What one tick of the doors tells the main loop.
#[derive(Clone, Copy)]
pub struct Out {
    /// Link stands in front of a door that would open: the Open label.
    pub offer: bool,
    /// The most important event of the tick (`Cross` over `Closed` over `Restore`).
    pub event: Event,
    /// The room of a `Flags_SetClear` this tick.
    pub clear: Option<u8>,
    /// What a scrub op asks of the main loop.
    pub scrub: crate::hintnuts_world::Out,
    /// The doors' sounds this tick (`NA_SE_*`; 0 none).
    pub sounds: [u16; 3],
    /// A door started to open: its `Camera_ChangeDoorCam` for the main camera.
    pub door_cam: Option<crate::followcam::DoorCam>,
}

impl Out {
    pub const NONE: Out = Out { offer: false, event: Event::None, clear: None, scrub: crate::hintnuts_world::Out::NONE, sounds: [0; 3], door_cam: None };

    // Only the door image calls it: linked there, not in the resident code.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    fn sound(&mut self, id: u16) {
        if let Some(slot) = self.sounds.iter_mut().find(|s| **s == 0) {
            *slot = id;
        }
    }
}

/// `NA_SE_EV_SLIDE_DOOR_OPEN` (DoorShutter_UpdateOpening, the first tick), `NA_SE_EV_SLIDE_DOOR_CLOSE` (as it starts down,
/// DoorShutter_WaitPlayerSurprised and _Open), `NA_SE_EV_STONE_BOUND` (DoorShutter_Close, as it lands), and the bars'
/// `NA_SE_EV_METALDOOR_OPEN` / `_CLOSE` (DoorShutter_UpdateBarsClosed).
pub mod sfx {
    pub const SLIDE_OPEN: u16 = 0x2814;
    pub const SLIDE_CLOSE: u16 = 0x281C;
    pub const STONE_BOUND: u16 = 0x281D;
    pub const BARS_OPEN: u16 = 0x2859;
    pub const BARS_CLOSE: u16 = 0x285A;
}

/// The door category's tick: offers, the accepted door and Link's walk, then every door's own update.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[optimize(size)]
pub fn tick(set: &mut Set, walk: &mut Option<Walk>, link: &mut Player, cam: &mut crate::followcam::FollowCam, model: &Skm<'_>,
    flags: &crate::save::ActiveSceneFlags, accept: bool, surprised: bool) -> Out {
    let mut out = Out::NONE;
    // SAFETY: single-threaded.
    if unsafe { core::mem::take(&mut crate::onepoint::ENTRY_PAN) } {
        crate::onepoint::request(crate::onepoint::OnePoint::ENTRY);
    }
    if let Some(w) = walk.as_mut() {
        // Link waits at the shut door until it asks for its room.
        if set.doors.iter().flatten().any(|d| d.action == Action::Opening && !d.crossed) {
            link.anim.update();
        } else {
            w.tick(link, model);
        }
    } else {
        let (p, yaw) = (link.pos_units(), link.shape_yaw);
        for slot in set.doors.iter_mut() {
            let Some(door) = slot else { continue };
            let side = door.side(p, yaw);
            if side != 0 {
                out.offer = true;
                // DoorShutter_InitOpeningDoorCam on the first opening update: timers 12, 15 (32 when DoorShutter_SetupDoor bars the
                // door from the room Link leaves), 10, with the bgCamIndex Player_ActionHandler_1 kept for the side he heads for.
                let timer2 = if door.barred() && !door.unbarred(flags) { 32 } else { 15 };
                if accept && door.activate(side) {
                    out.door_cam = Some(crate::followcam::DoorCam { yaw: door.yaw, bgcam: door.cams[usize::from(side < 0)], timers: [12, timer2, 10] });
                    *walk = Some(Walk::begin(link, side, door.yaw));
                    break;
                }
            }
        }
    }
    let p = link.pos_units();
    // DoorShutter_WaitClear and _BarAndWaitSwitchFlag (bars down): Link facing a barred door from its range (GetPlayerSide, which
    // answers 0 in a cutscene mode: the walk, the surprise, a talk) sets player->naviTextId to -0x202 (0x2XX: a C-up hint, not forced).
    let free = walk.is_none() && !surprised && !link.is_talking();
    let mut hint = false;
    for slot in set.doors.iter_mut() {
        let Some(door) = slot else { continue };
        let open = door.unbarred(flags);
        hint |= free && door.action == Action::Wait && !open && door.facing(p, link.shape_yaw) != 0;
        let (before, bars, velocity) = (door.action, door.bars, door.velocity);
        let event = door.update(p, open);
        // DoorShutter_UpdateOpening's first rise (after the room's read).
        if door.action == Action::Opening && velocity == 0 && door.velocity != 0 {
            out.sound(sfx::SLIDE_OPEN);
        }
        if before == Action::Opening && door.action == Action::Closing {
            out.sound(sfx::SLIDE_CLOSE);
        }
        if door.bars > bars {
            out.sound(sfx::BARS_CLOSE);
        } else if before == Action::Unbar && bars == 5 && door.bars < 5 {
            out.sound(sfx::BARS_OPEN);
        }
        if let Event::Closed { surprise } = event {
            out.sound(sfx::STONE_BOUND);
            // DoorShutter_Close as it lands: Quake_Request type 3 (speed -32536, y 2, 10 updates) every time, and the floor dust ring
            // (radius 45, 11 puffs, weight 8, scale 500, step 10) when it dropped at 30, barred behind Link.
            cam.request_quake(-32536, 2, 10);
            if surprise {
                crate::death_fx::floor_ring([door.home[0] << 8, door.home[2] << 8], door.home[1] << 8, 45, 10, 8, 500, 10, true);
            }
        }
        match event {
            Event::SetClear { room } => out.clear = Some(room),
            Event::None => {}
            Event::Restore if matches!(out.event, Event::Cross { .. } | Event::Closed { .. }) => {}
            Event::Closed { .. } if matches!(out.event, Event::Cross { .. }) => {}
            other => out.event = other,
        }
        if matches!(event, Event::Closed { surprise: true }) {
            // `PLAYER_CSACTION_2`: Link stops where he is.
            *walk = None;
            link.speed_xz = 0;
        }
    }
    if walk.as_ref().map_or(false, |w| w.done) && !surprised {
        *walk = None;
    }
    set.hint = hint;
    out
}

/// Draw every door of the room: the door model of the side Link is on (door 1 or 2) and the bars that have dropped. `slots` of
/// the three models are the actor-model slots the kit uploaded them to.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[optimize(size)]
pub fn draw(set: &Set, bank: &crate::tree_door_bank::Bank<'_>, cam: &Mat3I16, camera_t: [i32; 3], player: [i32; 3]) {
    for slot in set.doors.iter() {
        let Some(door) = slot else { continue };
        // The other side of the plane shows the door turned half a circle.
        let flip = door.local(player)[2] < 0;
        let yaw = if flip { door.yaw.wrapping_add(0x8000u16 as i16) } else { door.yaw };
        let pos = [door.home[0], door.height, door.home[2]];
        let style = usize::from(door.room != door.rooms[0]);
        draw_under_lintel(&bank.models[style], DOOR_SLOTS[style], cam, camera_t, pos, yaw, door.height - door.home[1]);
        if door.bars != 0 {
            // `barsOpenOffsetY` 130, `barsOffsetZ` 12 (the scene's sGfxInfo).
            let (sin, cos) = sincos(yaw);
            let bars = [pos[0] + sin * 12 / 4096, pos[1] + 130 * (5 - door.bars as i32) / 5, pos[2] + cos * 12 / 4096];
            draw_under_lintel(&bank.models[2], DOOR_SLOTS[2], cam, camera_t, bars, yaw, bars[1] - door.home[1]);
        }
    }
}

/// Every shutter doorway of the tree and the lair is this high; the wall over it stands in front of the door and its bars.
const LINTEL: i32 = 100;

/// A model of the bank `raised` units up. The original's depth buffer hides what has risen behind the wall over the doorway; here the
/// wall and the model are a few large triangles whose order is not that fine, so what the wall hides is not drawn.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[optimize(size)]
fn draw_under_lintel(model: &Prm<'_>, slot: usize, cam: &Mat3I16, camera_t: [i32; 3], pos: [i32; 3], yaw: i16, raised: i32) {
    let mut words = [0; crate::lintel::MESH_WORDS];
    let cut;
    let model = if raised == 0 {
        model
    } else {
        let Some(mesh) = crate::lintel::cut_at(model, LINTEL - raised, &mut words) else { return };
        cut = mesh;
        &cut
    };
    crate::room::render_actor_axes(model, vram::actor_model_slots(slot), cam, camera_t, pos, yaw, [4096; 3], 0);
}

/// The actor-model slots of the door models (the rupee, sword and mouth ones the Deku Tree kit does not use).
pub const DOOR_SLOTS: [usize; 3] = [vram::ACTOR_MODEL_RUPEE_RED, vram::ACTOR_MODEL_KOKIRI_SWORD_GET, vram::ACTOR_MODEL_TREE_MOUTH];

#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[optimize(size)]
pub fn run(op: Op<'_, '_>) -> Out {
    match op {
        Op::Tick { set, walk, link, cam, model, flags, accept, surprised } => tick(set, walk, link, cam, model, flags, accept, surprised),
        Op::Draw { set, bank, camera, camera_t, player } => {
            draw(set, bank, camera, camera_t, player);
            Out::NONE
        }
        Op::Puzzle(op) => {
            crate::puzzle_world::run(op);
            Out::NONE
        }
        Op::Shot { request, frame, view, fov, frames, last, blocked, out } => {
            *out = crate::onepoint::OnePoint::start(request, frame, view[0], view[1], fov, frames, last, blocked);
            Out::NONE
        }
        Op::Pan(shot) => {
            shot.pan();
            Out::NONE
        }
        Op::Scrub(op) => Out { scrub: crate::hintnuts_world::run(op), ..Out::NONE },
        Op::KitPeek { chunk, blob, out, keep, kept } => {
            let mark = crate::loader::mark();
            let list = match blob { Some(blob) => Some(blob), None => crate::loader::load_result(chunk).ok() };
            *kept = 0;
            if let (None, Some(list)) = (blob, list) {
                if list.len() <= keep.len() * 4 {
                    // SAFETY: `keep` is `keep.len() * 4` initialised bytes with no alignment need as bytes.
                    unsafe { core::slice::from_raw_parts_mut(keep.as_mut_ptr().cast::<u8>(), list.len()) }.copy_from_slice(list);
                    *kept = list.len();
                }
            }
            *out = list.and_then(crate::actors::Oact::new).and_then(|list| list.entries().iter().find(|e| e.id == crate::chest_site::BOX_ACTOR && crate::chest_site::admitted(e.params)).map(|e| e.params));
            crate::loader::release(mark);
            Out::NONE
        }
        Op::Room { id, slot, out, #[cfg(feature="slotkit")] tail } => {
            *out = crate::room_stream::door::stream(id, slot).ok();
            #[cfg(feature="slotkit")]
            if matches!(id, 162 | 170) {
                *out = (*out).and_then(|view| {
                    let (mesh, kit) = crate::chunk_bundle::slot_tail(view)?;
                    *tail = Some(kit);
                    Some(mesh)
                });
            }
            if let Some(view) = *out {
                crate::room_stream::finish(view);
            }
            Out::NONE
        }
        // The outcome is in the models (`room_kit_ready`).
        Op::Kit { scratch, models, bundle, #[cfg(feature="slotkit")] tail } => {
            match bundle { Some((id, parts)) => { let _ = models.room_kit_load(id, parts, scratch, #[cfg(feature="slotkit")] tail); } None => { let _ = models.room_kit_leave(); } }
            Out::NONE
        }
    }
}
