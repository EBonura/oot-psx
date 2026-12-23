//! Original Bg_Ydan_Sp floor action (z_bg_ydan_sp.c, the Room 0 floor web), numeric state only.
//!
//! The decomp's `f32` state is Q8 lengths ([`W`]) and Q12 ratios ([`S`]); the sine of the wobble is
//! a sample supplied by the caller (`fixed::sin`), not a libm call. Angles are binary angles: the
//! original's `timer * PI / 7` radians is `timer * 65536 / 14` and `timer * PI / 20` is
//! `timer * 65536 / 40`. A host differential test against the `f32` original lives in
//! `tools/fixed-check` (`oracle/web_floor_f32.rs`).
//!
//! The caller owns the actor identity, the Dyna registration and the switch flag; this module only
//! decides what the floor does this tick and what it asks the caller to do.
use crate::nf::{S, W};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Action { Idle, Breaking, Broken, Burning, Dead }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub home: [W; 3],
    pub position: [W; 3],
    pub collider_origin: [W; 3],
    pub amplitude: W,
    pub timer: i16,
    pub action: Action,
    pub destroyed_switch: u8,
    pub burn_switch: u8,
    pub room: i8,
    pub update_culling_disabled: bool,
}

/// What the world says about Link and the weapon this tick (the caller samples them before the actor runs).
#[derive(Clone, Copy)]
pub struct Context {
    /// `DYNA_INTERACT_PLAYER_ON_TOP`: Link stands on this floor.
    pub player_on_top: bool,
    /// `player->fallDistance`, whole units.
    pub fall_distance: i32,
    pub player_distance_xz: W,
    /// `player->speedXZ`, non-zero when Link is moving.
    pub player_moving: bool,
    /// `Player_IsBurningStickInRange(webY - 50, 70 XZ, 50 Y)`: the weapon tip, when it is.
    pub burning_stick_tip: Option<[W; 3]>,
    pub ac_hit: bool,
}

/// The wobble's sine argument as a binary angle; the caller answers with [`WaveSample`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaveRequest { pub angle: i16 }
#[derive(Clone, Copy)]
pub struct WaveSample { pub request: WaveRequest, pub sine: S }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub set_destroyed_switch: bool,
    pub disable_collision: bool,
    pub kill: bool,
    pub broken_sound: bool,
    pub correct_chime: bool,
    pub vibration_sound: bool,
    pub stop_vibration: bool,
    pub burn_particle_burst: bool,
    pub break_particle_burst: bool,
    pub register_ac: bool,
}

#[derive(Clone, Copy)]
pub struct Prepared { original: State, next: State, pub wave: Option<WaveRequest>, events: Events }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Type, Stale, Math }

/// Fall distance above which a landing breaks the web, whole units.
const BREAK_FALL: i32 = 750;
/// Horizontal distance from the web's centre within which that landing breaks it, whole units.
const BREAK_RADIUS: i32 = 80;
/// The rim drop (home Y minus Y) beyond which the broken floor loses its collision, whole units.
const DISABLE_DROP: i32 = 190;

#[inline(always)]
fn sqrt_units(units: i32) -> W {
    // sqrtf of a whole-unit count, as Q8 rounded to nearest: sqrt(n << 16).
    crate::nf::Sq(psx_math::Wide::mul(units.max(0), 65536)).sqrt()
}

impl State {
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn new(params: u16, position: [i32; 3], room: i8, destroyed: bool) -> Result<Self, Error> {
        if params >> 12 != 0 { return Err(Error::Type); }
        let position = position.map(W::units);
        Ok(Self {
            home: position, position, collider_origin: position, amplitude: W::ZERO, timer: 0,
            action: if destroyed { Action::Dead } else { Action::Idle },
            destroyed_switch: (params & 63) as u8, burn_switch: ((params >> 6) & 63) as u8,
            room, update_culling_disabled: false,
        })
    }

    /// One original BG action. Nothing is published until [`Self::finish`].
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn prepare(&self, c: Context) -> Prepared {
        let mut next = *self;
        let mut events = Events::default();
        let mut wave = None;
        match self.action {
            Action::Idle => {
                if c.burning_stick_tip.is_some() || c.ac_hit {
                    if let Some(tip) = c.burning_stick_tip {
                        // The floor burn moves only homeX/Z to the weapon tip.
                        next.home[0] = tip[0];
                        next.home[2] = tip[2];
                    }
                    next.timer = 30;
                    next.action = Action::Burning;
                    events.correct_chime = true;
                    events.set_destroyed_switch = true;
                } else if c.player_on_top && c.fall_distance > BREAK_FALL
                    && c.player_distance_xz < W::units(BREAK_RADIUS)
                {
                    next.amplitude = W::units(200);
                    next.room = -1;
                    next.update_culling_disabled = true;
                    next.timer = 40;
                    next.action = Action::Breaking;
                    events.broken_sound = true;
                } else {
                    if c.player_on_top {
                        let amplitude = sqrt_units(c.fall_distance) * 2;
                        if next.amplitude < amplitude && amplitude > W::units(2) {
                            next.amplitude = amplitude;
                            next.timer = 14;
                        }
                        if c.player_moving {
                            if next.amplitude < W::ratio(1, 10) { next.timer = 14; }
                            next.amplitude = next.amplitude.max(W::units(2));
                        }
                    }
                    if next.timer != 0 { next.timer -= 1; }
                    if next.timer == 0 { next.timer = 14; }
                    wave = Some(WaveRequest { angle: (i32::from(next.timer) * 65536 / 14) as i16 });
                    events.register_ac = true;
                }
            }
            Action::Breaking => {
                if next.timer != 0 { next.timer -= 1; }
                wave = Some(WaveRequest { angle: (i32::from(next.timer) * 65536 / 40) as i16 });
            }
            Action::Broken | Action::Burning => {
                if next.timer != 0 { next.timer -= 1; }
                if next.timer == 0 {
                    next.action = Action::Dead;
                    events.kill = true;
                } else if self.action == Action::Burning && next.timer % 3 == 0 {
                    events.burn_particle_burst = true;
                }
            }
            Action::Dead => {}
        }
        Prepared { original: *self, next, wave, events }
    }

    /// Apply the prepared tick with the sine of its wave request (none when it asked for none).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn finish(&mut self, prepared: Prepared, sample: Option<WaveSample>) -> Result<Events, Error> {
        if *self != prepared.original { return Err(Error::Stale); }
        let mut next = prepared.next;
        let mut events = prepared.events;
        match (prepared.wave, sample) {
            (Some(request), Some(sample)) if request == sample.request => {
                next.position[1] = sample.sine * next.amplitude + next.home[1];
                if prepared.original.action == Action::Breaking {
                    if next.home[1] - next.position[1] > W::units(DISABLE_DROP) {
                        events.disable_collision = true;
                        next.timer = 40;
                        events.correct_chime = true;
                        events.set_destroyed_switch = true;
                        events.break_particle_burst = true;
                        next.action = Action::Broken;
                    }
                } else {
                    next.amplitude = if next.amplitude > W::ratio(4, 5) {
                        next.amplitude - W::ratio(4, 5)
                    } else {
                        W::ZERO
                    };
                    if next.timer == 13 {
                        events.vibration_sound = next.amplitude > W::units(3);
                        events.stop_vibration = !events.vibration_sound;
                    }
                }
            }
            (None, None) => {}
            _ => return Err(Error::Math),
        }
        *self = next;
        Ok(events)
    }

    /// The eight rim vertices cancel the actor's world Y motion at the fixed outer edge: the Y
    /// added to each, in the actor's local units (`(homeY - Y) * 10`).
    #[inline(always)]
    pub fn rim_y(&self) -> i16 {
        ((self.home[1] - self.position[1]) * 10).trunc() as i16
    }
    /// Collision vertices whose Y follows [`Self::rim_y`].
    pub const RIM_VERTICES: [usize; 8] = [14, 12, 10, 9, 6, 5, 1, 0];
    /// The same vertices as a bit mask for the shared transform's `y_edit`.
    pub const RIM_MASK: u32 = 1 << 14 | 1 << 12 | 1 << 10 | 1 << 9 | 1 << 6 | 1 << 5 | 1 << 1 | 1;

    /// What `Draw` does to the floor mesh: `Scale(.1, .1 * ((homeY - Y) + 10) * .1 ... )`; the Y scale
    /// factor of the floor mesh as a ratio (1.0 at rest).
    #[inline(always)]
    pub fn floor_scale_y(&self) -> S {
        (self.home[1] - self.position[1] + W::units(10)) / W::units(10)
    }
    #[inline(always)]
    pub fn draw_floor(&self) -> bool {
        (self.action != Action::Broken || self.timer == 40) && self.action != Action::Dead
    }
    #[inline(always)]
    pub fn broken_fragments(&self) -> u8 { if self.action == Action::Broken { 8 } else { 0 } }
}

/// The Draw rotation of broken piece `index`: `Matrix_RotateZYX(-0x5A0, index * 0x2000, 0)` (a binary angle pair).
#[inline(always)]
pub fn fragment_angles(index: u8) -> [i16; 2] { [-0x5A0, (u16::from(index) * 0x2000) as i16] }
