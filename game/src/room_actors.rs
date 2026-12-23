//! A Deku Tree room's moving actors (the Room owner, module 26): `Bg_Ydan_Hasi` (`z_bg_ydan_hasi.c`: the floating platform and the water of room 5,
//! the three rising platforms of room 10), `Bg_Ydan_Maruta` (`z_bg_ydan_maruta.c`: room 5's spiked log, type 0, and room 2's falling ladder, type 1)
//! and `Obj_Lift` (`z_obj_lift.c`: room 2's collapsing platform). Their models come with the
//! room's bundle (`chest_site::room_models`), so this code and those models are only loaded where they are placed.
//!
//! Their solid boxes are the Puzzles owner's Dyna pool (`dyna_pool`), whose code lives in that image: an actor here writes what it wants of a box
//! into [`dyna_pool::REQUESTS`] and the Puzzles tick claims, shapes and moves the box (one tick later; every box here moves slowly).
//! The moving water, the rising platforms and the timer sound as the original asks for them (`audio_cook.rs` `TREE_ROOM_SETS` brings their samples
//! with the room). The water recombines two independently scrolling layers of the same tile. The lift emits dust and fragments in death_fx::break_lift.
//! The ladder's box has the ladder's wall type on all four
//! sides (its COL is the face alone, with a ladder-top strip behind it).

use crate::{actors::Oact, chest_site::RoomModel, collision::{Col, SurfaceType}, dyna_pool::{self, BoxSpec}, item_hits::{AcShape, ItemHits, DMG_SLINGSHOT}, prm::Prm, room_puzzles::Link, save::ActiveSceneFlags, vram::TexSlot};
use psx_gte::math::Mat3I16;

/// `ACTOR_BG_YDAN_HASI` and `ACTOR_BG_YDAN_MARUTA`.
pub const HASI_ID: u16 = 0x50;
pub const MARUTA_ID: u16 = 0x51;
/// `ACTOR_OBJ_LIFT`.
pub const LIFT_ID: u16 = 0x12c;
const MAX_HASI: usize = 2;
/// Asked for on every update the water and the platforms move.
const NA_SE_EV_WATER_LEVEL_DOWN: u16 = 0x285E;
const NA_SE_EV_ELEVATOR_MOVE: u16 = 0x2824;

/// `gDTFallingLadderCol` at scale 0.1: the face, 20 across and 135 high, in the actor's x-y plane (surface 0x00400000: wall type 2, a ladder).
const LADDER_HALF: [i16; 3] = [10, 68, 1];
const LADDER_WALL: SurfaceType = SurfaceType { data0: 0x0040_0000, data1: 0x7ca };
/// `gCollapsingPlatformCol` (1200 x 360 x 1200 about its origin) at `sScales[0]` (0.1), and its surface.
const LIFT_HALF: [i16; 3] = [60, 18, 60];
const LIFT_SURFACE: SurfaceType = SurfaceType { data0: 0, data1: 0x7ca };
/// ObjLift gravity (-0.6) and minVelocityY (-15) in fifths, and sMaxFallDistances[0] in units.
const LIFT_TIMERS: [i16; 7] = [0, 10, 20, 30, 40, 50, 60];
const LIFT_GRAVITY: i32 = -3;
const LIFT_MIN_VY: i32 = -75;
const LIFT_MAX_FALL: i32 = -18;

/// The scene water box the Hasi water moves (`play->colCtx.colHeader->waterBoxes[1]`).
const WATER_BOX: usize = 1;

/// BgYdanHasi_Draw uses a 32×32 tile with origin (-frame, frame) in quarter texels.
/// Tile one uses (frame, frame). Move both UVs in the opposite direction. Keeping the offset positive prevents a
/// wrap through 255 inside a triangle and retains identical mip window periods.
#[inline(always)]
fn water_scroll(frames: u32, layer: usize) -> (u8, u8) {
    let step = ((frames >> 2) & 31) as u8;
    let back = step.wrapping_neg() & 31;
    (if layer == 0 { step } else { back }, back)
}

/// `HASI_WATER_BLOCK` (0), `HASI_WATER` (1), `HASI_THREE_BLOCKS` (2).
pub const WATER_BLOCK: u8 = 0;
const WATER: u8 = 1;
const THREE_BLOCKS: u8 = 2;

/// `gDTSlidingPlatformCol` (a 1000 x 400 x 1000 box below its origin) at scale 0.15 across, 0.1 high.
const BLOCK_HALF: [i16; 3] = [75, 20, 75];
/// `gDTRisingPlatformsCol` at scale 0.1: the three platforms as boxes (centre relative to the actor, half extents). Their tops are 120, 80 and 100
/// above the actor; each is an octagon 160 across, kept as its square.
const PLATFORMS: [([i32; 3], [i16; 3]); 3] = [([-110, 60, -110], [80, 60, 80]), ([130, 40, -110], [80, 40, 80]), ([40, 50, 120], [80, 50, 80])];

#[derive(Clone, Copy)]
pub struct Hasi {
    pub kind: u8,
    pub flag: u8,
    pub home: [i32; 3],
    /// Height above or below home (Q8 for the water, units for the platforms), and the action: 0 waits for the flag, 1 moves, 2 holds, 3 returns.
    pub offset: i32,
    pub phase: u8,
    pub timer: i16,
    pub yaw: i16,
    /// The first [`dyna_pool::REQUESTS`] entry the actor uses (the water block one, the three blocks three).
    pub request: u8,
    /// The water block's current place (for the draw).
    pub at: [i32; 3],
}

impl Hasi {
    const ZERO: Self = Self { kind: 0, flag: 0, home: [0; 3], offset: 0, phase: 0, timer: 0, yaw: 0, request: 0, at: [0; 3] };
}

/// `Bg_Ydan_Maruta` type 1: the ladder that hangs 280 over its foot until a seed hits it.
#[derive(Clone, Copy)]
pub struct Ladder {
    pub live: bool,
    pub flag: u8,
    /// 0 waits for the hit (`func_808BF078`), 1 shakes (`func_808BF108`), 2 falls (`func_808BF1EC`), 3 down.
    pub phase: u8,
    pub timer: i16,
    pub yaw: i16,
    /// The placement (`home`, its y 280 above the foot) and where the ladder is now (units).
    pub home: [i32; 3],
    pub pos: [i32; 3],
    pub vel: i32,
    pub request: u8,
}

/// `Obj_Lift`: the platform that shakes and falls once Link stands on it.
#[derive(Clone, Copy)]
pub struct Lift {
    pub live: bool,
    pub flag: u8,
    /// `(params >> 8) & 7`: the fall timer's index (7 falls at once).
    pub delay: u8,
    /// 0 waits (`ObjLift_Wait`), 1 shakes (`ObjLift_Shake`), 2 falls (`ObjLift_Fall`).
    pub phase: u8,
    pub timer: i16,
    pub yaw: i16,
    pub home: [i32; 3],
    /// World position in Q8 for the Dyna transform and rider.
    pub pos: [i32; 3],
    /// Vertical velocity in fifths of a unit per update.
    pub vel: i32,
    /// Binang phases for tilt, vertical displacement and horizontal displacement.
    pub shake: [i16; 3],
    pub request: u8,
}

impl Lift {
    pub const SHAKE_TICKS: i16 = 20;

    /// ObjLift_Init uses three successive N64 Rand_ZeroOne samples.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")]
    #[optimize(size)]
    fn initial_shake(seed: u32) -> [i16; 3] {
        let mut random = psx_fx::NrLcg::new(seed);
        let mut angles = [0; 3];
        for angle in &mut angles {
            let n = random.next() & 0x7f_ffff;
            // (n / 2^23) * 65535.5 = whole + (remainder * 2^17 - n) / 2^24.
            // A small deficit rounds back up to the integer in single precision.
            // Half the spacing immediately below whole, in units of 2^-24:
            let whole = n >> 7;
            let half = whole.next_power_of_two() >> 1;
            *angle = (whole - u32::from(n > ((n & 127) << 17) + half)) as i16;
        }
        angles
    }

    #[inline(always)]
    pub fn starts_shake(&self) -> bool {
        self.phase == 1 && self.timer == Self::SHAKE_TICKS
    }

    /// Dyna transforms the original vertices at sub-unit world coordinates,
    /// then truncates. Keep the home yaw on both sides of the shake so that
    /// carrying Link never applies the placement rotation as a delta.
    #[inline(always)]
    pub fn collision_pose(&self) -> Option<(usize, crate::dynamic_floor::Transform)> {
        if !self.live {
            return None;
        }
        let rot = self.tilt().unwrap_or([0, self.yaw, 0]);
        Some((usize::from(self.request), crate::dynamic_floor::Transform { pos: self.pos, rot }))
    }

    #[inline(always)]
    pub fn update_shake_position(&mut self) {
        self.pos = [
            (self.home[0] << 8) + (crate::fixed::sin(self.shake[2]) * 3 >> 4),
            (self.home[1] << 8) + (crate::fixed::sin(self.shake[1]) >> 4),
            (self.home[2] << 8) + (crate::fixed::cos(self.shake[2]) * 3 >> 4),
        ];
    }

    /// ObjLift_Shake changes shape.rot only on the updates AFTER SetupShake.
    #[inline(always)]
    fn tilt(&self) -> Option<[i16; 3]> {
        if self.phase != 1 || self.starts_shake() {
            return None;
        }
        let angle = self.shake[0];
        let tilt = |q| (q * 300 / crate::fixed::ONE) as i16;
        Some([tilt(crate::fixed::sin(angle)), self.yaw, tilt(crate::fixed::cos(angle))])
    }
}

/// `Bg_Ydan_Maruta` type 0: the spiked log that spins in place.
#[derive(Clone, Copy)]
pub struct Spikes {
    pub pos: [i32; 3],
    pub yaw: i16,
    pub rot_x: i16,
    pub live: bool,
}

/// The clock `Actor_PlaySfx_FlaggedTimer` starts (`NA_SE_SY_TIMER`): a pair of notes struck again for as long as it is asked for, in VBlanks.
#[derive(Clone, Copy)]
pub struct Ticker {
    /// The next pair's VBlank, in eighths, and which of the script's four pairs it is.
    due: u32,
    pair: u16,
    /// VBlank it was last asked for.
    asked: u32,
    live: bool,
}

#[derive(Clone, Copy)]
pub struct Set {
    pub ticker: Ticker,
    pub hasi: [Hasi; MAX_HASI],
    pub hasi_count: u8,
    pub spikes: Spikes,
    pub ladder: Ladder,
    pub lift: Lift,
    /// The room's water surface (units) the water block floats on, and `gameplayFrames` for its slide.
    pub water_y: i32,
    pub frames: u32,
}

impl Set {
    pub const EMPTY: Self = Self {
        ticker: Ticker { due: 0, pair: 0, asked: 0, live: false },
        hasi: [Hasi::ZERO; MAX_HASI],
        hasi_count: 0,
        spikes: Spikes { pos: [0; 3], yaw: 0, rot_x: 0, live: false },
        ladder: Ladder { live: false, flag: 0, phase: 0, timer: 0, yaw: 0, home: [0; 3], pos: [0; 3], vel: 0, request: 0 },
        lift: Lift { live: false, flag: 0, delay: 0, phase: 0, timer: 0, yaw: 0, home: [0; 3], pos: [0; 3], vel: 0, shake: [0; 3], request: 0 },
        water_y: 0,
        frames: 0,
    };
    // The moving block reads play->gameplayFrames, unlike its actor-local bob timer.
    // Room swaps unload and recreate the actors without replacing PlayState.
    #[inline(always)]
    pub fn clear_room(&mut self) {
        *self = Self { frames: self.frames, ..Self::EMPTY };
    }
    #[inline(always)]
    pub fn play_update(&mut self) {
        self.frames = self.frames.wrapping_add(1);
    }
    // Keep the shared ceramic/platform pool scan a loop on the guest.
    #[optimize(size)]
    pub fn any(&self) -> bool {
        self.hasi_count != 0 || self.spikes.live || self.ladder.live || self.lift.live
            || (self.lift.phase == 2 && crate::death_fx::lift_fragments().next().is_some())
    }
}

/// What a tick asks of Link: `Actor_SetPlayerKnockbackLargeNoDamage` (speed, yaw, rise), units.
#[derive(Clone, Copy)]
pub struct Knock {
    pub yaw: i16,
    pub speed: i32,
    pub rise: i32,
}

pub struct DrawArgs<'a, 'b> {
    /// The room bundle's models (`chest_site::room_models` order), each with its kind and its texture slot set.
    pub models: &'a [Option<(RoomModel, Prm<'b>, &'a [TexSlot])>],
    pub camera: &'a Mat3I16,
    pub camera_t: [i32; 3],
}

pub enum Op<'a, 'b, 'c> {
    Init { set: &'a mut Set, placements: &'a Oact<'b>, flags: &'a ActiveSceneFlags, col: Option<&'a Col<'c>> },
    Tick { set: &'a mut Set, flags: &'a mut ActiveSceneFlags, link: Link, col: Option<&'a Col<'c>>, knock: &'a mut Option<Knock> },
    Draw { set: &'a Set, args: &'a DrawArgs<'a, 'b> },
}

#[inline(always)]
pub fn run(op: Op<'_, '_, '_>) {
    match op {
        Op::Init { set, placements, flags, col } => init(set, placements, flags, col),
        Op::Tick { set, flags, link, col, knock } => tick(set, flags, link, col, knock),
        Op::Draw { set, args } => draw(set, args),
    }
}

/// The surface of the scene's water box 1 (units), when the scene has one.
fn water_surface(col: Option<&Col<'_>>) -> Option<i32> {
    col.and_then(|c| c.water_boxes().get(WATER_BOX)).map(|w| i32::from(w.y_surface))
}

/// Move the scene's water box 1 (`waterBox->ySurface = ...`): the collision blob lives in the arena, which the scene owns.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")] // only the Room image calls it
fn set_water_surface(col: Option<&Col<'_>>, y: i32) {
    if let Some(w) = col.and_then(|c| c.water_boxes().get(WATER_BOX)) {
        // SAFETY: the water box is part of the scene's collision bytes in the arena; nothing else holds a reference into it while the tick runs.
        let at: *const u8 = (&w.y_surface as *const i16).cast();
        #[cfg(target_arch = "mips")]
        let at = unsafe { crate::loader::arena_ptr_mut(at) };
        #[cfg(not(target_arch = "mips"))]
        let at = at as *mut u8;
        unsafe { (at as *mut i16).write(y as i16) };
    }
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")]
#[optimize(size)]
fn init(set: &mut Set, placements: &Oact<'_>, flags: &ActiveSceneFlags, col: Option<&Col<'_>>) {
    set.clear_room();
    dyna_pool::clear_requests();
    let mut next_request = 0u8;
    for entry in placements.entries() {
        if entry.id == HASI_ID && usize::from(set.hasi_count) < MAX_HASI {
            let (kind, flag) = ((entry.params & 0xff) as u8, ((entry.params >> 8) & 0x3f) as u8);
            let mut h = Hasi { kind, flag, home: entry.pos(), yaw: entry.rot_y, ..Hasi::ZERO };
            match kind {
                // `BgYdanHasi_Init`: the water's home is 5 below the placement, and the scene's water box 1 starts there.
                WATER => {
                    h.home[1] -= 5;
                    set_water_surface(col, h.home[1]);
                }
                WATER_BLOCK => {
                    h.request = next_request;
                    next_request += 1;
                }
                THREE_BLOCKS => {
                    // Init always waits at home. SetupThreeBlocks observes
                    // even a pre-set switch on the first update.
                    h.request = next_request;
                    next_request += 3;
                }
                _ => continue,
            }
            set.hasi[usize::from(set.hasi_count)] = h;
            set.hasi_count += 1;
        }
        if entry.id == MARUTA_ID && entry.params >> 8 == 0 {
            set.spikes = Spikes { pos: entry.pos(), yaw: entry.rot_y, rot_x: 0, live: true };
        }
        // `BgYdanMaruta_Init` type 1: the foot is 280 under the placement; a set flag leaves the ladder down.
        if entry.id == MARUTA_ID && entry.params >> 8 == 1 {
            let flag = (entry.params & 0xff) as u8;
            let down = flags.switch(flag).unwrap_or(false);
            let home = entry.pos();
            let pos = [home[0], home[1] - if down { 280 } else { 0 }, home[2]];
            set.ladder = Ladder { live: true, flag, phase: if down { 3 } else { 0 }, timer: 0, yaw: entry.rot_y, home, pos, vel: 0, request: next_request };
            next_request += 1;
        }
        // `ObjLift_Init`: a set flag (the lift fell before) kills it; scale 0.1 (params bit 1 clear, the only lift of the Deku Tree).
        if entry.id == LIFT_ID {
            let flag = ((entry.params >> 2) & 0x3f) as u8;
            if !flags.switch(flag).unwrap_or(false) {
                let home = entry.pos();
                let delay = ((entry.params >> 8) & 7) as u8;
                #[cfg(target_arch = "mips")]
                let seed = crate::gameplay_seed();
                #[cfg(not(target_arch = "mips"))]
                let seed = 1;
                set.lift = Lift {
                    live: true, flag, delay, phase: 0, timer: lift_timer(delay), yaw: entry.rot_y, home,
                    pos: home.map(|v| v << 8), vel: 0, shake: Lift::initial_shake(seed), request: next_request,
                };
                next_request += 1;
            }
        }
    }
    set.water_y = water_surface(col).unwrap_or(0);
}

/// `sFallTimerDurations[(params >> 8) & 7]` (index 7 is past the table: it is never read, the lift falls at once).
fn lift_timer(delay: u8) -> i16 {
    LIFT_TIMERS.get(usize::from(delay)).copied().unwrap_or(0)
}

/// The ladder (`func_808BF078`, `func_808BF108`, `func_808BF1EC`) and the lift (`ObjLift_Update`), then their boxes. Its code is the Puzzles
/// image's (the Room image has no window left for it): the Puzzles tick runs it before it serves the pool's requests, in every room with Room actors.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn tick_falling(set: &mut Set, flags: &mut ActiveSceneFlags, link: Link, col: Option<&Col<'_>>, hits: &mut ItemHits) {
    let l = &mut set.ladder;
    if l.live {
        let owner = crate::actor_owner::ActorOwner { profile: MARUTA_ID, slot: 0, generation: 1 };
        match l.phase {
            0 => {
                if hits.take(owner).is_some() {
                    l.timer = 20;
                    crate::sfx::play_id(0x4802); // NA_SE_SY_CORRECT_CHIME
                    let _ = flags.set_switch(l.flag, true);
                    l.phase = 1;
                    crate::onepoint::request(crate::onepoint::Request { alternate_chime: false, cs: 3010, timer: 50, cat: 1, pos: l.pos, rot: [0, l.yaw, 0], face: None });
                } else {
                    // `CollisionCheck_SetAC`: the ladder's two triangles (32 across, 135 high, standing on the actor), here their cylinder.
                    let _ = hits.register(AcShape {
                        owner, element: 0, centre: [l.pos[0] as i16, l.pos[1] as i16, l.pos[2] as i16], radius: 16, height: 135, accepts: DMG_SLINGSHOT,
                    });
                }
            }
            1 => {
                // The bank carries all 20 updates of the flagged slide as one cue.
                if l.timer == 20 {
                    crate::sfx::play_id(0x2858); // NA_SE_EV_TRAP_OBJ_SLIDE
                }
                if l.timer != 0 {
                    l.timer -= 1;
                }
                if l.timer == 0 {
                    l.phase = 2;
                }
                let t = i32::from(l.timer % 4) - 2;
                let t = if t == -2 { 0 } else { t * 2 };
                l.pos[0] = l.home[0] + (crate::fixed::cos(l.yaw) * t >> 12);
                l.pos[2] = l.home[2] + (crate::fixed::sin(l.yaw) * t >> 12);
            }
            2 => {
                l.vel += 1;
                if step_to(&mut l.pos[1], l.home[1] - 280, l.vel) {
                    l.phase = 3;
                    crate::sfx::play_id(0x2860); // NA_SE_EV_LADDER_DOUND
                }
            }
            _ => {}
        }
        // The face is the plane through the actor: the box's back face 2 behind it, its foot on the actor.
        let back = [l.pos[0] - (crate::fixed::sin(l.yaw) >> 12), l.pos[1] + i32::from(LADDER_HALF[1]), l.pos[2] - (crate::fixed::cos(l.yaw) >> 12)];
        dyna_pool::request(usize::from(l.request), BoxSpec { half: LADDER_HALF, inset: 0, flat: SurfaceType::NONE, side: LADDER_WALL, yaw: l.yaw }, back, false);
    }
    let f = &mut set.lift;
    if f.live {
        if f.timer > 0 {
            f.timer -= 1;
        }
        match f.phase {
            0 => {
                // `DynaPolyActor_IsPlayerOnTop`: Link stands on the lift's box.
                let on_top = link.grounded && link.floor_actor.is_some_and(|a| a.profile == 0x50 && a.slot == f.request);
                if !on_top {
                    f.timer = lift_timer(f.delay);
                } else if f.timer <= 0 {
                    if f.delay == 7 {
                        f.phase = 2;
                    } else {
                        f.timer = Lift::SHAKE_TICKS;
                        f.phase = 1;
                    }
                }
            }
            1 => {
                if f.timer <= 0 {
                    // `ObjLift_SetupFall`: back to its home before it drops.
                    f.pos = f.home.map(|v| v << 8);
                    f.phase = 2;
                } else {
                    f.shake[0] = f.shake[0].wrapping_add(10000);
                    f.shake[1] = f.shake[1].wrapping_add(18000);
                    f.shake[2] = f.shake[2].wrapping_add(18000);
                    f.update_shake_position();
                    // ObjLift_Shake checks the decremented timer at 19, 15, 11, 7 and 3.
                    if f.timer & 3 == 3 {
                        crate::sfx::play_id(0x2838); // NA_SE_EV_BLOCK_SHAKE
                    }
                }
            }
            _ => {
                // `Actor_MoveXZGravity`, then `BgCheck_EntityRaycastDown4` from 18 under where it was: it breaks once the floor is within 18.
                // The ray only accepts floors strictly below its start. On the
                // last step 298.2 - 18 must still see the surface at 280.
                let was = (f.pos[1] + 255) >> 8;
                f.vel = (f.vel + LIFT_GRAVITY).max(LIFT_MIN_VY);
                // Round the velocity once per step. Accumulating -154 in Q8
                // instead crosses the 92-unit threshold a tick early.
                f.pos[1] += ((f.vel << 8) - 2) / 5;
                let floor = col.and_then(|c| c.entity_floor(f.pos[0] >> 8, was + LIFT_MAX_FALL, f.pos[2] >> 8)).map(|(y, _)| y);
                if floor.is_some_and(|y| (y << 8) - f.pos[1] >= LIFT_MAX_FALL << 8) {
                    // ObjLift_Fall strikes once, before setting the persistent switch.
                    crate::death_fx::break_lift(f.pos);
                    crate::sfx::play_id(0x2839); // NA_SE_EV_BOX_BREAK
                    let _ = flags.set_switch(f.flag, true);
                    f.live = false;
                }
            }
        }
        if f.live {
            let spec = BoxSpec { half: LIFT_HALF, inset: 0, flat: LIFT_SURFACE, side: LIFT_SURFACE, yaw: f.yaw };
            dyna_pool::request(usize::from(f.request), spec, f.pos.map(|v| v >> 8), true);
        } else {
            dyna_pool::retire_request(usize::from(f.request));
        }
    }
}

/// `Math_StepToF` on integers.
fn step_to(value: &mut i32, target: i32, step: i32) -> bool {
    if *value < target { *value = (*value + step).min(target) } else { *value = (*value - step).max(target) }
    *value == target
}

/// A pair is handed to the mixer this many VBlanks early, so a drawn frame of five does not delay it.
const TICKER_AHEAD: u32 = 6;
/// The clock stopped being asked for (a pause, the timer's end): the next request starts the script again.
const TICKER_GAP: u32 = 30;

/// `Actor_PlaySfx_FlaggedTimer(timer)` at the VBlank `now`. The script waits 14 updates, then strikes a pair of notes every 67.5, or every 33.75
/// once fewer than 100 ticks are left (`timer < 100`), or 16.875 (`timer < 40`): its delays 32, 14 and 5, picked by port 6.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")]
#[optimize(size)]
fn timer_sound(t: &mut Ticker, timer: i16, now: u32) {
    if !t.live || now.wrapping_sub(t.asked) > TICKER_GAP {
        *t = Ticker { due: (now + 14 / 3) << 3, pair: 0, asked: now, live: true };
    }
    t.asked = now;
    while ((now + TICKER_AHEAD) << 3).wrapping_sub(t.due) as i32 >= 0 {
        crate::sfx::play_at(crate::sfx_ids::TIMER_PAIR + t.pair, t.due >> 3);
        t.pair = (t.pair + 1) & 3;
        t.due = t.due.wrapping_add(if timer < 40 { 45 } else if timer < 100 { 90 } else { 180 });
    }
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")]
#[optimize(size)]
fn tick(set: &mut Set, flags: &mut ActiveSceneFlags, link: Link, col: Option<&Col<'_>>, knock: &mut Option<Knock>) {
    for index in 0..usize::from(set.hasi_count) {
        let h = &mut set.hasi[index];
        match h.kind {
            // `BgYdanHasi_InitWater` / `MoveWater` / `DecWaterTimer`: 47 down at 0.5 a tick, 600 ticks, back up at 1 a tick, then the flag clears.
            WATER => {
                match h.phase {
                    0 => {
                        if flags.switch(h.flag).unwrap_or(false) {
                            h.timer = 600;
                            h.phase = 1;
                        }
                    }
                    1 => {
                        crate::sfx::sustain(NA_SE_EV_WATER_LEVEL_DOWN);
                        if step_to(&mut h.offset, -47 << 8, 128) {
                            h.phase = 2;
                        }
                    }
                    2 => {
                        h.timer -= 1;
                        timer_sound(&mut set.ticker, h.timer, crate::vbl::count());
                        if h.timer <= 0 {
                            h.phase = 3;
                        }
                    }
                    _ => {
                        crate::sfx::sustain(NA_SE_EV_WATER_LEVEL_DOWN);
                        if step_to(&mut h.offset, 0, 256) {
                            let _ = flags.set_switch(h.flag, false);
                            h.phase = 0;
                        }
                    }
                }
                // MoveWater assigns world Y to the signed water box field.
                // At -905.5 the surface is -905, not the arithmetic shift's -906.
                set.water_y = ((h.home[1] << 8) + h.offset) / 256;
                set_water_surface(col, set.water_y);
            }
            // `BgYdanHasi_SetupThreeBlocks` / `UpdateThreeBlocks`: up 120 at 3 a tick, held 260 ticks, back down, then the flag clears.
            THREE_BLOCKS => match h.phase {
                0 => {
                    if flags.switch(h.flag).unwrap_or(false) {
                        h.timer = 260;
                        h.phase = 1;
                        crate::onepoint::request(crate::onepoint::Request { alternate_chime: false, cs: 3040, timer: 30, cat: 1, pos: h.home, rot: [0, h.yaw, 0], face: None });
                    }
                }
                _ => {
                    if h.timer > 0 {
                        h.timer -= 1;
                    }
                    if h.timer == 0 {
                        if step_to(&mut h.offset, 0, 3) {
                            let _ = flags.set_switch(h.flag, false);
                            h.phase = 0;
                        } else {
                            crate::sfx::sustain(NA_SE_EV_ELEVATOR_MOVE);
                        }
                    } else if !step_to(&mut h.offset, 120, 3) {
                        crate::sfx::sustain(NA_SE_EV_ELEVATOR_MOVE);
                    } else {
                        timer_sound(&mut set.ticker, h.timer, crate::vbl::count());
                    }
                }
            },
            _ => {}
        }
    }
    // The boxes, after the water has moved: `BgYdanHasi_UpdateFloatingBlock` slides 165 each way along its yaw on a 256-tick sine and bobs 2 on a
    // 50-tick one, its top 20 over the water.
    let water = set.water_y;
    let frames = set.frames;
    for h in set.hasi[..usize::from(set.hasi_count)].iter_mut() {
        match h.kind {
            WATER_BLOCK => {
                h.timer = if h.timer <= 1 { 50 } else { h.timer - 1 };
                let slide = crate::fixed::sin(((frames & 0xff) << 8) as u16 as i16) * 165 >> 12;
                let bob = 2 * crate::fixed::sin((i32::from(h.timer) * 65536 / 50) as u16 as i16) >> 12;
                let top = water + 20 + bob;
                h.at = [h.home[0] + (crate::fixed::sin(h.yaw) * slide >> 12), top, h.home[2] + (crate::fixed::cos(h.yaw) * slide >> 12)];
                let spec = BoxSpec { half: BLOCK_HALF, inset: 0, flat: crate::collision::SurfaceType::NONE, side: crate::collision::SurfaceType::NONE, yaw: 0 };
                dyna_pool::request(usize::from(h.request), spec, [h.at[0], top - i32::from(BLOCK_HALF[1]), h.at[2]], true);
            }
            THREE_BLOCKS => {
                for (k, (centre, half)) in PLATFORMS.iter().enumerate() {
                    let spec = BoxSpec { half: *half, inset: 0, flat: crate::collision::SurfaceType::NONE, side: crate::collision::SurfaceType::NONE, yaw: 0 };
                    let origin = [h.home[0] + centre[0], h.home[1] + centre[1] + h.offset, h.home[2] + centre[2]];
                    dyna_pool::request(usize::from(h.request) + k, spec, origin, true);
                }
            }
            _ => {}
        }
    }
    // `func_808BEFF4`: the log spins 0x360 a tick; its AT strip (220 each way along the log, 10 above and below its axis, in the plane through it)
    // knocks Link back along the log's yaw at 7, rising 6, without damage.
    let s = &mut set.spikes;
    if s.live {
        s.rot_x = s.rot_x.wrapping_add(0x360);
        // NA_SE_EV_TOGE_STICK_ROLLING, asked for on every update (`Actor_PlaySfx_Flagged`).
        let (gain, pan) = crate::river_sound::listen(s.pos, link.pos, crate::river_sound::listener_yaw() as i16);
        crate::sfx::hold_at(0x28EC, gain, pan);
        let (sin, cos) = (crate::fixed::sin(s.yaw), crate::fixed::cos(s.yaw));
        let (dx, dz) = (link.pos[0] - s.pos[0], link.pos[2] - s.pos[2]);
        let along = (dx * cos - dz * sin) / crate::fixed::ONE;
        let across = (dx * sin + dz * cos) / crate::fixed::ONE;
        let (feet, axis) = (link.pos[1], s.pos[1]);
        if along.abs() <= 220 + 12 && across.abs() <= 12 && feet <= axis + 10 && feet + 44 >= axis - 10 {
            *knock = Some(Knock { yaw: s.yaw, speed: 7, rise: 6 });
        }
    }
}

/// A model turned by yaw then pitch about x, at a uniform scale (Q12): the spiked log's spin.
fn yaw_pitch(yaw: i16, pitch: i16, scale: i32) -> Mat3I16 {
    let (sy, cy, sx, cx) = (crate::fixed::sin(yaw), crate::fixed::cos(yaw), crate::fixed::sin(pitch), crate::fixed::cos(pitch));
    let q = |v: i32| (v * scale >> 12) as i16;
    // Ry * Rx (Q12).
    Mat3I16 { m: [
        [q(cy), q(sy * sx >> 12), q(sy * cx >> 12)],
        [0, q(cx), q(-sx)],
        [q(-sy), q(cy * sx >> 12), q(cy * cx >> 12)],
    ] }
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_room.text")]
#[optimize(size)]
fn draw(set: &Set, args: &DrawArgs<'_, '_>) {
    let DrawArgs { models, camera, camera_t } = *args;
    let model = |kind: RoomModel| models.iter().flatten().find(|m| m.0 == kind).map(|m| (&m.1, m.2));
    let (sliding, rising, spikes, water) = (model(RoomModel::SlidingPlatform), model(RoomModel::RisingPlatforms), model(RoomModel::SpikeLog), model(RoomModel::WaterPlane));
    let (ladder, lift) = (model(RoomModel::FallingLadder), model(RoomModel::CollapsingPlatform));
    for h in set.hasi[..usize::from(set.hasi_count)].iter() {
        let model = match h.kind {
            WATER_BLOCK => sliding.map(|m| (m, h.at, [614, 410, 614])),
            // Drawn only while raised (`BgYdanHasi_SetupThreeBlocks` sets the draw with the flag).
            THREE_BLOCKS if h.phase != 0 => rising.map(|m| (m, [h.home[0], h.home[1] + h.offset, h.home[2]], [410; 3])),
            WATER => water.map(|m| (m, [h.home[0], set.water_y, h.home[2]], [410; 3])),
            _ => None,
        };
        if let Some(((prm, slots), at, scale)) = model {
            if h.kind == WATER {
                let transform = yaw_pitch(h.yaw, 0, scale[0]);
                // The two draws have identical positions and OT buckets. A
                // bucket draws in reverse order, so submit the additive
                // tile first and the half-transparent base last.
                for layer in (0..prm.chunks().len().min(2)).rev() {
                    crate::room::set_additive(layer == 1);
                    crate::room::render_actor_scrolled(prm, slots, camera, camera_t, at, &transform,
                        water_scroll(set.frames, layer), true, layer);
                }
            } else {
                crate::room::render_actor_axes(prm, slots, camera, camera_t, at, h.yaw, scale, 0);
            }
        }
    }
    if let (true, Some((prm, slots))) = (set.spikes.live, spikes) {
        crate::room::render_actor_rotated(prm, slots, camera, camera_t, set.spikes.pos, &yaw_pitch(set.spikes.yaw, set.spikes.rot_x, 410));
    }
    if let (true, Some((prm, slots))) = (set.ladder.live, ladder) {
        crate::room::render_actor_axes(prm, slots, camera, camera_t, set.ladder.pos, set.ladder.yaw, [410; 3], 0);
    }
    let f = &set.lift;
    if let Some((prm, slots)) = lift {
        let rotated = |at, rot, scale: i32| {
            let mut model = crate::dynamic_floor::Transform { pos: at, rot }.rotation();
            for cell in model.m.iter_mut().flatten() {
                *cell = (i32::from(*cell) * scale >> 12) as i16;
            }
            crate::room::render_actor_rotated(prm, slots, camera, camera_t, at, &model);
        };
        if f.live {
            let at = f.pos.map(|v| v >> 8);
            if let Some(rot) = f.tilt() {
                rotated(at, rot, 410);
            } else {
                crate::room::render_actor_axes(prm, slots, camera, camera_t, at, f.yaw, [410; 3], 0);
            }
        } else if f.phase == 2 {
            for piece in crate::death_fx::lift_fragments() {
                let rot = [crate::death_fx::binang(piece.pitch), crate::death_fx::binang(piece.yaw), 0];
                rotated(piece.pos.map(|v| v >> 8), rot, i32::from(piece.scale) << 4);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_wraps_at_128_gameplay_ticks_without_wrapping_any_polygon_corner() {
        let staged = std::env::var_os("OOT_WATER_MODEL");
        let raw = std::fs::read(staged.clone().unwrap_or_else(||
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/actors/hasi_water.prm").into())).unwrap();
        let words: Vec<u32> = raw.chunks_exact(4).map(|a| u32::from_le_bytes(a.try_into().unwrap())).collect();
        // PRM views borrow 4-byte aligned storage.
        let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4) };
        let model = crate::prm::Prm::new(bytes).unwrap();
        if staged.is_some() { assert_eq!(model.chunks().len(), 2); }
        assert!((1..=2).contains(&model.chunks().len()));
        for frame in 0..128 {
            for layer in 0..2 {
                let (x, y) = water_scroll(frame, layer);
                assert_eq!(water_scroll(frame + 128, layer), (x, y));
                let back = (32 - frame / 4) % 32;
                assert_eq!(u32::from(x), if layer == 0 { frame / 4 } else { back });
                assert_eq!(u32::from(y), back);
                let chunk = &model.chunks()[layer.min(model.chunks().len() - 1)];
                let uv = model.uvs(chunk);
                assert!(uv.len() <= 32);
                assert!(uv.iter().all(|p| p.u.checked_add(x).is_some() && p.v.checked_add(y).is_some()));
            }
        }
    }

    #[test]
    fn floating_block_keeps_the_scene_phase_across_room_loads() {
        let mut set = Set::EMPTY;
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let link = Link { pos: [0; 3], grounded: true, floor_actor: None, push: crate::room_puzzles::Push::NONE, scripted: false };
        // ydan_room_5.oact: the block lies directly below the log at centre.
        for x in [-670, -835, -1000, -835] {
            for _ in 0..63 { set.play_update(); }
            set.clear_room(); // retire old actors
            set.clear_room(); // initialise room 5
            set.hasi[0] = Hasi { kind: WATER_BLOCK, home: [-835, -880, 1050], yaw: 0x4000, ..Hasi::ZERO };
            set.hasi_count = 1;
            set.water_y = -905;
            set.play_update();
            tick(&mut set, &mut flags, link, None, &mut None);
            assert_eq!(set.hasi[0].at, [x, -885, 1050]);
            assert_eq!(set.hasi[0].timer, 50);
        }
        crate::dyna_pool::clear_requests();
    }

    #[test]
    fn the_rising_platforms_start_descending_when_the_260_tick_timer_expires() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.hasi[0] = Hasi { kind: THREE_BLOCKS, flag: 0x3d, home: [-1080, 580, 0], ..Hasi::ZERO };
        set.hasi_count = 1;
        let link = Link { pos: [0; 3], grounded: true, floor_actor: None, push: crate::room_puzzles::Push::NONE, scripted: false };
        let mut knock = None;
        tick(&mut set, &mut flags, link, None, &mut knock);
        assert_eq!(set.hasi[0].offset, 0);
        flags.set_switch(0x3d, true).unwrap();
        tick(&mut set, &mut flags, link, None, &mut knock);
        assert_eq!((set.hasi[0].offset, set.hasi[0].timer), (0, 260));
        let _ = crate::sfx::take_requests();
        for i in 1..=299 {
            crate::vbl::set(1000 + 3 * i as u32);
            tick(&mut set, &mut flags, link, None, &mut knock);
            let sounds = crate::sfx::take_requests();
            let moving = i < 40 || (260..299).contains(&i);
            assert_eq!(sounds.contains(&NA_SE_EV_ELEVATOR_MOVE), moving, "elevator update {i}");
            assert!(sounds.iter().all(|id| *id == NA_SE_EV_ELEVATOR_MOVE || (40..260).contains(&i)), "timer update {i}");
            let height = (3 * i).min(120).min(3 * (299 - i));
            assert_eq!(set.hasi[0].offset, height, "platform update {i}");
            assert_eq!(flags.switch(0x3d), Ok(i < 299));
        }
        assert_eq!((set.hasi[0].offset, set.hasi[0].phase), (0, 0));
        assert_eq!(flags.switch(0x3d), Ok(false));
    }

    #[test]
    fn the_water_drops_47_for_600_ticks_then_rises_and_clears_its_flag() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.hasi[0] = Hasi { kind: WATER, flag: 0x3e, home: [-835, -905, 1050], ..Hasi::ZERO };
        set.hasi_count = 1;
        let link = Link { pos: [0; 3], grounded: true, floor_actor: None, push: crate::room_puzzles::Push::NONE, scripted: false };
        let mut knock = None;
        flags.set_switch(0x3e, true).unwrap();
        tick(&mut set, &mut flags, link, None, &mut knock);
        assert_eq!(set.water_y, -905);
        let _ = crate::sfx::take_requests();
        for i in 1..=94 {
            tick(&mut set, &mut flags, link, None, &mut knock);
            assert_eq!(crate::sfx::take_requests(), [NA_SE_EV_WATER_LEVEL_DOWN]);
            assert_eq!(set.water_y, (-905.0 - i as f32 * 0.5) as i32, "water update {i}");
        }
        for i in 0..600 {
            crate::vbl::set(5000 + 3 * i);
            tick(&mut set, &mut flags, link, None, &mut knock);
            assert!(!crate::sfx::take_requests().contains(&NA_SE_EV_WATER_LEVEL_DOWN));
            assert_eq!(set.water_y, -952);
            assert_eq!(flags.switch(0x3e), Ok(true));
        }
        for i in 1..=47 {
            tick(&mut set, &mut flags, link, None, &mut knock);
            assert_eq!(crate::sfx::take_requests(), [NA_SE_EV_WATER_LEVEL_DOWN]);
            assert_eq!(set.water_y, -952 + i);
            assert_eq!(flags.switch(0x3e), Ok(i < 47));
        }
    }

    #[test]
    fn the_timer_strikes_its_four_pairs_faster_as_it_runs_out_and_starts_again_after_a_pause() {
        let mut t = Set::EMPTY.ticker;
        let _ = crate::sfx::take_times();
        // The water's 600 ticks at three VBlanks each.
        let mut now = 1000;
        for timer in (0..600).rev() {
            timer_sound(&mut t, timer, now);
            now += 3;
        }
        let strikes = crate::sfx::take_times();
        assert_eq!(strikes[0], (0xF301, 1004));
        assert!(strikes.iter().enumerate().all(|(i, s)| s.0 == 0xF301 + (i & 3) as u16));
        // The original's periods, 67.5, 33.75 and 16.875 updates of three a VBlank, within one VBlank.
        let gaps = |from: u32, to: u32| {
            let at: Vec<u32> = strikes.iter().map(|s| s.1).filter(|t| (from..to).contains(t)).collect();
            (at[at.len() - 1] - at[0]) as f32 / (at.len() - 1) as f32
        };
        assert!((gaps(1000, 2500) - 22.5).abs() < 0.1);
        assert!((gaps(2530, 2680) - 11.25).abs() < 0.2);
        assert!((gaps(2700, 2800) - 5.625).abs() < 0.2);
        // A pause: the script starts over, and nothing is struck for the time it lasted.
        let _ = crate::sfx::take_times();
        timer_sound(&mut t, 300, now + 500);
        assert_eq!(crate::sfx::take_times(), [(0xF301, now + 504)]);
    }

    #[test]
    fn a_seed_drops_the_ladder_280_after_its_shake_and_sets_its_flag() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.ladder = Ladder { live: true, flag: 0x23, phase: 0, timer: 0, yaw: -8192, home: [0, 560, 0], pos: [0, 560, 0], vel: 0, request: 0 };
        let link = Link { pos: [0, 280, 300], grounded: true, floor_actor: None, push: crate::room_puzzles::Push::NONE, scripted: false };
        let mut hits = ItemHits::new();
        tick_falling(&mut set, &mut flags, link, None, &mut hits);
        assert!(hits.stage_at(crate::item_hits::Attack { from: [0, 600, 200], to: [0, 600, 10], radius: 6, height: 0, dmg: DMG_SLINGSHOT, damage: 1, tag: 0 }));
        hits.end_tick();
        tick_falling(&mut set, &mut flags, link, None, &mut hits);
        assert_eq!((set.ladder.phase, flags.switch(0x23)), (1, Ok(true)), "the hit sets the flag and starts the shake");
        assert_eq!(crate::sfx::take_requests(), [0x4802]);
        for tick in 1..=20 {
            tick_falling(&mut set, &mut flags, link, None, &mut hits);
            let expected: &[u16] = if tick == 1 { &[0x2858] } else { &[] };
            assert_eq!(crate::sfx::take_requests(), expected, "ladder shake {tick}");
        }
        assert_eq!((set.ladder.phase, set.ladder.pos[1]), (2, 560));
        // velocity 1, 2, 3...: 280 is covered on the 24th tick (1 + ... + 23 = 276).
        for tick in 1..=26 {
            tick_falling(&mut set, &mut flags, link, None, &mut hits);
            let expected: &[u16] = if tick == 24 { &[0x2860] } else { &[] };
            assert_eq!(crate::sfx::take_requests(), expected, "ladder fall {tick}");
        }
        assert_eq!((set.ladder.phase, set.ladder.pos), (3, [0, 280, 0]));
    }

    #[test]
    fn lift_phases_use_the_three_native_samples_in_order() {
        for seed in [0u32, 1, 2, 0x1234_5678, 0x7f_ffff, u32::MAX] {
            let mut state = seed;
            let expected = core::array::from_fn(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let sample = (state & 0x7f_ffff) as f32 / 8388608.0;
                (sample * 65535.5) as i32 as i16
            });
            assert_eq!(Lift::initial_shake(seed), expected);
        }
    }

    #[test]
    fn the_lift_waits_for_link_on_top_then_shakes_20_ticks_and_falls() {
        let _ = crate::sfx::take_requests();
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        let initial = Lift::initial_shake(1);
        set.lift = Lift { live: true, flag: 0x14, delay: 0, phase: 0, timer: 0, yaw: -8192, home: [-1188, 390, 1190], pos: [-1188 << 8, 390 << 8, 1190 << 8], vel: 0, shake: initial, request: 1 };
        let mut hits = ItemHits::new();
        let off = Link { pos: [-1188, 280, 1300], grounded: true, floor_actor: None, push: crate::room_puzzles::Push::NONE, scripted: false };
        let on = Link { pos: [-1188, 408, 1190], floor_actor: Some(crate::actor_owner::ActorOwner { profile: 0x50, slot: 1, generation: 1 }), ..off };
        for _ in 0..30 { tick_falling(&mut set, &mut flags, off, None, &mut hits); }
        assert_eq!(set.lift.phase, 0, "nobody on it");
        tick_falling(&mut set, &mut flags, on, None, &mut hits);
        assert_eq!(set.lift.phase, 1, "Link on top: the shake");
        assert!(set.lift.starts_shake());
        assert_eq!(set.lift.tilt(), None);
        assert!(crate::sfx::take_requests().is_empty());
        for tick in 1..20 {
            tick_falling(&mut set, &mut flags, on, None, &mut hits);
            let expected_sounds: &[u16] = if matches!(tick, 1 | 5 | 9 | 13 | 17) { &[0x2838] } else { &[] };
            assert_eq!(crate::sfx::take_requests(), expected_sounds, "shake tick {tick}");
            assert!(!set.lift.starts_shake());
            let [x, yaw, z] = set.lift.tilt().unwrap();
            let expected = [10000i16, 18000, 18000].map(|step| step.wrapping_mul(tick));
            assert_eq!(set.lift.shake, core::array::from_fn(|i| initial[i].wrapping_add(expected[i])));
            let angle = f64::from(set.lift.shake[0]) * std::f64::consts::TAU / 65536.0;
            assert_eq!(yaw, -8192);
            assert!((x - (angle.sin() * 300.0) as i16).abs() <= 1);
            assert!((z - (angle.cos() * 300.0) as i16).abs() <= 1);
        }
        tick_falling(&mut set, &mut flags, on, None, &mut hits);
        assert_eq!(set.lift.tilt(), None);
        assert_eq!((set.lift.phase, set.lift.pos[1]), (2, 390 << 8), "back home, then the fall");
        for _ in 0..10 { tick_falling(&mut set, &mut flags, on, None, &mut hits); }
        assert!(set.lift.pos[1] < 380 << 8 && set.lift.live, "falling (no floor in the test)");
        assert!(crate::sfx::take_requests().is_empty());
        assert_eq!(flags.switch(0x14), Ok(false));
    }

    #[test]
    #[ignore = "requires OOT_COL=data/scenes/ydan_scene.col"]
    fn the_lift_breaks_once_over_the_room_two_floor() {
        let raw = std::fs::read(std::env::var("OOT_COL").unwrap()).unwrap();
        let words: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        // SAFETY: read-only aligned collision data; words lives throughout the test.
        let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) };
        let col = Col::new_dynamic(bytes).unwrap();
        assert_eq!(col.entity_floor(-1188, 372, 1190).unwrap().0, 280);
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.lift = Lift { live: true, flag: 0x14, phase: 2, pos: [-1188 << 8, 390 << 8, 1190 << 8], ..set.lift };
        let mut hits = ItemHits::new();
        let off = Link { pos: [-1188, 280, 1300], grounded: true, floor_actor: None, push: crate::room_puzzles::Push::NONE, scripted: false };
        let _ = crate::sfx::take_requests();
        crate::death_fx::reset();
        let (mut y, mut velocity) = (390.0f32, 0.0f32);
        for tick in 1..=24 {
            if y > 298.001 {
                velocity = (velocity - 0.6).max(-15.0);
                y += velocity;
            }
            tick_falling(&mut set, &mut flags, off, Some(&col), &mut hits);
            assert!((set.lift.pos[1] as f32 - y * 256.0).abs() <= 1.0, "fall tick {tick}");
            let sounds: &[u16] = if tick == 18 { &[0x2839] } else { &[] };
            assert_eq!(crate::sfx::take_requests(), sounds, "fall tick {tick}");
            assert_eq!(flags.switch(0x14), Ok(tick >= 18));
            assert_eq!(set.lift.live, tick < 18);
            assert_eq!(crate::death_fx::probe() >> 8 & 255, if tick < 18 { 0 } else { 13 });
            assert_eq!(crate::death_fx::lift_fragments().count(), if tick < 18 { 0 } else { 9 });
            if tick == 18 {
                for puff in crate::death_fx::puffs() {
                    for (pos, centre) in puff.pos.into_iter().zip(set.lift.pos) {
                        assert!((-60 * 256..60 * 256).contains(&(pos - centre)));
                    }
                    assert_eq!((puff.life, puff.flags), (10, 5));
                    assert!((120..144).contains(&puff.scale));
                }
            }
        }
    }

    #[test]
    fn the_spiked_log_knocks_link_back_only_inside_its_strip() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.spikes = Spikes { pos: [-835, -860, 1050], yaw: 16384, rot_x: 0, live: true };
        let at = |p: [i32; 3]| Link { pos: p, grounded: true, floor_actor: None, push: crate::room_puzzles::Push::NONE, scripted: false };
        let mut knock = None;
        tick(&mut set, &mut flags, at([-835, -880, 1100]), None, &mut knock);
        assert!(knock.is_some(), "on the platform under the log");
        let mut knock = None;
        tick(&mut set, &mut flags, at([-835, -927, 1100]), None, &mut knock);
        assert!(knock.is_none(), "the lowered platform passes under it");
        tick(&mut set, &mut flags, at([-700, -880, 1100]), None, &mut knock);
        assert!(knock.is_none(), "beside it");
    }
}
