//! Lifting, carrying and throwing in Kokiri Forest, child Link with no strength upgrade, as the N64 runs it:
//!
//! * A small rock (`En_Ishi` with `params & 1 == 0`, and the eight of the `Obj_Mure2` ring) offers itself to be carried
//!   (`EnIshi_Wait`: `Actor_OfferGetItem(GI_NONE, 50, 10)`), the A button reads "Grab"; A lifts it (`func_8083A0F4` ->
//!   `Player_Action_80846050`, `gPlayerAnim_link_normal_carryB_free`, the rock taken on frame 4 with `NA_SE_PL_PULL_UP_ROCK`), Link
//!   carries it (the upper body on `carryB_wait`, `Player_UpperAction_CarryActor`) and A, B or a C item button throws it (`Player_ActionHandler_9` ->
//!   `Player_Action_80846578`, `throw_free`, released on frame 3 at `speedXZ + 8` and 12 up); it flies (`EnIshi_Fly`: gravity -1.2,
//!   spinning) and breaks on the ground or a wall (`NA_SE_EV_ROCK_BROKEN`, `EnIshi_DropCollectible`).
//! * A bush or grass tuft (`En_Kusa`) offers itself too ("Grab"), but child Link without the Goron's Bracelet cannot pull it up
//!   (`func_8083A0F4`: `ACTOR_EN_KUSA` with `Player_GetStrength() <= PLAYER_STR_NONE` -> `Player_Action_80846408`): he steps up to
//!   it, tugs (`nocarry_free`, its wait loop for 15 frames, `nocarry_free_end`) and strains (`NA_SE_VO_LI_DAMAGE_S`); the bush stays.
//!   Retail proof: the lane's `lift/n64/bush-a.png` and `rock-a.png`, `rock-b.png`.
//! * `Obj_Hana`'s rocks (type 1) are scenery on the N64 too (no `Actor_OfferCarry`, `FLAGS 0`).
//!
//! The rocks stay baked into the room mesh (`tools/oot-extract/src/instances.rs`); the one lifted is switched off there and its
//! chunks are drawn again where the actor is (`room::render_instance_at`). The clips are the universal clip bank's 42..=47, played
//! through Link's own animation cursor with the bank pose, as the ledge clips are. One rock is held or in the air at a time.
//! Everything here runs in the Lift owner image (`scene_actors/lift.rs`), [`carry_pose`] included (the Lift image's pose root).
#![allow(dead_code)]

use crate::actors::ActorSystem;
use crate::lift_math::{self, CarryOffer, OFFER_DIRECTION};
use crate::collision::Col;
use crate::fixed::{self, ONE, UPDATE_SCALE};
use crate::player::{Action, Player};
use crate::prm::Prm;
use crate::skeleton::{Pose, Skm};
use psx_gte::math::Mat3I16;

/// The clips in the universal clip bank (`oot-extract` `lift_anim_specs`).
pub const CLIP_LIFT: u8 = 42;
pub const CLIP_CARRY_WAIT: u8 = 43;
pub const CLIP_TUG: u8 = 45;
pub const CLIP_TUG_WAIT: u8 = 46;
pub const CLIP_TUG_END: u8 = 47;

const EN_ISHI: u16 = 0x014E;
const OBJ_MURE2: u16 = 0x0151;
/// `instances.rs` KIND_ROCK.
const KIND_ROCK: u8 = 0;
/// En_Ishi's `shape.yOffset` 58 at scale 0.1, Q8 units.
const ROCK_Y_OFFSET_Q8: i32 = 58 * 256 / 10;
/// `NA_SE_PL_PULL_UP_ROCK`, `NA_SE_EV_ROCK_BROKEN` (travel with the forest's music bank).
pub const NA_SE_PL_PULL_UP_ROCK: u16 = 0x086A;
pub const NA_SE_EV_ROCK_BROKEN: u16 = 0x2852;
/// `NA_SE_PL_PULL_UP_POT`: a pot taken up (`ObjTsubo_SetupLiftedUp`, the frame it sees its parent).
const NA_SE_PL_PULL_UP_POT: u16 = 0x086F;

/// Joint values of a Link frame: the root translation and 21 limbs' rotations.
const LINK_VALUES: usize = 3 + 21 * 3;

/// `State::rock` while a pot (`State::pot`) is what Link holds.
pub const POT: u8 = 0xFE;
/// The thrown pot's wall probe `Actor_UpdateBgCheckInfo(5, 15)`.
const POT_WALL: (i32, i32) = (15, 5);
/// `NA_SE_EV_POT_BROKEN`: the thrown pot breaks (`ObjTsubo_AirBreak`; travels with the forest's music bank).
const NA_SE_EV_POT_BROKEN: u16 = 0x2887;

pub use crate::lift_math::phase::*;

/// The A button's label this tick (`DO_ACTION_GRAB`, `DO_ACTION_THROW`).
pub const LABEL_NONE: u8 = 0;
pub const LABEL_GRAB: u8 = 1;
pub const LABEL_THROW: u8 = 2;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct State {
    pub phase: u8,
    /// The rock held or in the air: its `INST` index in room 0's mesh (0xFF: none, [`POT`]: a pot, the pool's slot in `pot`).
    pub rock: u8,
    /// The rock is in Link's hands (from the lift's frame 4 to the throw's frame 3).
    pub attached: bool,
    pub flying: bool,
    /// The flying rock touched the ground or a wall on its last update (`bgCheckFlags`, read before the next move).
    contact: u8, // 1 wall, 2 ground
    timer: u8,
    /// Rocks broken since the scene began (journeys).
    pub broken: u8,
    /// Bushes Link tugged at (journeys).
    pub tugs: u8,
    /// The pot held or in the air (`Obj_Tsubo`): its slot in the pool (0xFF: none; `rock` is [`POT`] then). The pot's placement is `home`. After
    /// the journeys' bytes so their offsets stay.
    pub pot: u8,
    /// EnIshi_LiftedUp assigns this on release. Fits the padding before pos.
    pub released_in: u8,
    /// Route check, still before pos at +12. Current room and focus/draw bits.
    #[cfg(feature = "routecheck")]
    pub probe: [u8; 2],
    /// The rock's `world.pos`, Q8 (at Link's hands while held: [`hold`], after every tick).
    pub pos: [i32; 3],
    /// Its placement (world units): the pivot its baked chunks were placed around.
    home: [i32; 3],
    params: u16,
    /// Pending draw flags in the two-byte alignment gap. Publish only after
    /// the draw owner returns, including the no-draw and rejected paths.
    #[cfg(feature = "routecheck")]
    pub draw_flags: u8,
    /// `speed` and `velocity.y`, Q12 units per update; `world.rot.y`.
    speed: i32,
    vel_y: i32,
    dir: i16,
    rot_x: i16,
    rot_y: i16,
    spin_x: i16,
    spin_y: i16,
    /// The pot's spin targets (`D_80BA1B50`, `D_80BA1B58`), which `spin_x` and `spin_y` step toward by 0x64 an update.
    spin_to_x: i16,
    spin_to_y: i16,
    /// `unk_3BC.y`: the rock's yaw against Link's while he holds it.
    yaw_delta: i16,
    /// `shape.yOffset * scale`, Q8 units.
    y_off: i32,
    /// Link's remaining speed during the throw clip. The throw adds 8 to what is left on frame 3.
    throw_speed: i32,
    seed: u32,
    /// Room 0's liftable rocks (`rock_of`), found once per room mesh (`rocks_for`: its chunk table's address) so the offer search
    /// reads a handful of instances a tick instead of the whole mesh's.
    rocks: [u8; 16],
    rock_n: u8,
    rocks_for: usize,
    /// The offers' rest (CPU only, nothing the N64 has): the last offer pass found every rock and bush at least `quiet` Q8 steps out of
    /// reach on some axis with Link at `quiet_at`, over the candidates `quiet_for` names. Until he has moved that far, or the room or
    /// the pool changes, or a tick passes with him not free, no candidate can offer and the pass is skipped.
    quiet: i32,
    quiet_at: [i32; 3],
    quiet_for: [usize; 2],
    waiting_for: lift_math::Grab,
    water: lift_math::RockWater,
    burst: lift_math::fragments::Burst,
}

impl State {
    pub const NEW: State = State {
        phase: IDLE, rock: 0xFF, pot: 0xFF, attached: false, flying: false, contact: 0, timer: 0, broken: 0, tugs: 0,
        released_in: 0,
        #[cfg(feature = "routecheck")]
        probe: [0; 2],
        #[cfg(feature = "routecheck")]
        draw_flags: 0,
        pos: [0; 3], home: [0; 3], params: 0, speed: 0, vel_y: 0, dir: 0, rot_x: 0, rot_y: 0, spin_x: 0, spin_y: 0, spin_to_x: 0, spin_to_y: 0, yaw_delta: 0,
        y_off: 0, throw_speed: 0, seed: 0x1234_5678, rocks: [0; 16], rock_n: 0, rocks_for: 0,
        quiet: 0, quiet_at: [0; 3], quiet_for: [0; 2],
        water: lift_math::RockWater::DRY,
        burst: lift_math::fragments::Burst::EMPTY,
        waiting_for: lift_math::Grab { pos: [0; 3], rock: None, pot: None },
    };
}

#[no_mangle]
pub static mut OOT_LIFT: State = State::NEW;

#[cfg(all(feature = "gatelock", feature = "forestwalk"))]
#[no_mangle]
// Throw cue count, shard submissions and active mixer voices by hardware channel.
pub static mut OOT_ROCK_EFFECTS: [u32; 3] = [0; 3];

/// The Dive owner consumes a copy after the Lift update, even when Link
/// himself stays on shore. The two images never call into one another.
#[inline(always)]
pub fn take_rock_splash() -> Option<[i16; 3]> {
    // SAFETY: single-threaded. No Lift loan spans the effects phase.
    unsafe { (*core::ptr::addr_of_mut!(OOT_LIFT)).water.splash.take() }
}

/// The carry pose's request to the Lift image's pose root ([`carry_pose`], `CARRY_POSE`): the carry wait clip's frame (Q12), the bank, and whether
/// the whole body takes it (Link stands in his idle) or the upper body only. `fresh` is set by every lift tick and spent by every
/// pose, so the request lapses on its own once Kokiri's ticks stop.
#[derive(Clone, Copy)]
pub struct Carry {
    pub bank: *const Skm<'static>,
    pub frame: u32,
    pub whole: bool,
    pub fresh: u8,
}
pub static mut CARRY_POSE: Carry = Carry { bank: core::ptr::null(), frame: 0, whole: false, fresh: 0 };

/// Only a new Player/scene ends the attachment. Tunnel crossings reuse both.
pub fn new_scene() {
    // SAFETY: the scene owner has replaced Link, outside the Lift call lease.
    unsafe {
        OOT_LIFT = State::NEW;
        CARRY_POSE.fresh = 0;
        CARRY_POSE.bank = core::ptr::null();
    }
}

/// A carry pose request is waiting ([`carry_pose`] would take it): resident, so the pose path leases the Lift image only then.
#[inline(always)]
pub fn carry_pending() -> bool {
    // SAFETY: single-threaded read of a plain static.
    let c = unsafe { &*core::ptr::addr_of!(CARRY_POSE) };
    c.fresh != 0 && !c.bank.is_null()
}

/// What the tick reads and moves.
pub struct Tick<'a, 'b> {
    pub link: &'a mut Player,
    pub actors: &'a mut ActorSystem,
    /// Room 0's mesh while it is the current room (the rocks are its instances), else `None`.
    pub room0: Option<&'a Prm<'b>>,
    pub room: u8,
    pub col: Option<&'a Col<'b>>,
    /// The universal clip bank (absent while the hurt clips hold its slot: nothing is offered then).
    pub bank: Option<&'a Skm<'static>>,
    /// Link's own clips.
    pub body: &'a Skm<'b>,
    pub a_press: bool,
    pub throw_press: bool,
    pub full_health: bool,
    pub stick: bool,
    /// Play hands Link no input this tick (a message box, an item get, a scene exit).
    pub frozen: bool,
}

pub enum Update<'a, 'b> {
    Step(Tick<'a, 'b>),
    /// Called after Player accepts defense or starts sliding. This must not advance an offer,
    /// input, or animation for a second time.
    Drop { yaw: i16, col: Option<&'a Col<'b>>, room: u8 },
}

/// The rocks of room 0 that lift: instance `n`'s placement and `params` (an `Obj_Mure2` ring member takes its spawner's drop table).
#[inline(always)]
fn rock_of(prm: &Prm, actors: &ActorSystem, n: usize) -> Option<([i32; 3], u16)> {
    let inst = prm.instances().get(n)?;
    if inst.kind_id() != KIND_ROCK {
        return None;
    }
    let e = actors.placement(usize::from(inst.entry))?;
    if e.id == EN_ISHI && e.params & 1 == 0 {
        return Some((e.pos(), e.params));
    }
    if e.id == OBJ_MURE2 && e.params & 3 == 2 && inst.sub < 8 {
        return Some((lift_math::ring_member(e.pos(), usize::from(inst.sub)), e.params & 0x0F00));
    }
    None
}

#[inline(always)]
fn rand(state: &mut State) -> i32 {
    // Rand_ZeroOne's role only: a spin for the flight.
    state.seed = state.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (state.seed >> 16) as i32 & 0xFFFF
}

/// What the offers' rest was measured over: room 0's mesh (while no rock is out) and the pool's length.
#[inline(always)]
fn candidates(room0: Option<&Prm>, pool_len: usize) -> [usize; 2] {
    [room0.map_or(0, |prm| prm.chunks().as_ptr() as usize), pool_len]
}

/// The offers are at rest (`State::quiet`) and no lift, carry, throw or tug is under way: a tick would change nothing, so Play leaves
/// the Lift out of the talk-offer lease. Resident.
#[inline(never)]
pub fn resting(player: [i32; 3], room0: Option<&Prm>, pool_len: usize) -> bool {
    // SAFETY: single-threaded read of a plain static.
    let s = unsafe { &*core::ptr::addr_of!(OOT_LIFT) };
    s.phase == IDLE && s.rock == 0xFF && s.burst.life == 0 && !s.flying && s.quiet > 0 && candidates(room0, pool_len) == s.quiet_for
        && lift_math::moved(player, s.quiet_at) < s.quiet
}

/// One lift update, before Link's own tick: flight, lift/throw/tug, offers and throw buttons. Returns the A label.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
#[optimize(size)]
pub fn tick(update: Update<'_, '_>) -> u8 {
    // SAFETY: single-threaded; only the Lift image and the pose root touch these.
    let s = unsafe { &mut *core::ptr::addr_of_mut!(OOT_LIFT) };
    let carry = unsafe { &mut *core::ptr::addr_of_mut!(CARRY_POSE) };
    let t = match update {
        Update::Step(t) => t,
        Update::Drop { yaw, col, room } => {
            if s.phase == CARRY && s.attached {
                release(s, yaw, 0, 0, col, room);
                s.phase = IDLE;
                carry.fresh = 0;
            }
            return LABEL_NONE;
        }
    };
    let link = t.link;
    // A rock whose instance was switched back on (the room's switches rebuilt: a new scene or room) is gone with it.
    if s.rock != 0xFF {
        let lost = if s.pot != 0xFF {
            // The pot's slot holds a living pot again: the scene was built anew.
            (s.attached || s.flying) && !t.actors.pot_is_held(usize::from(s.pot), s.home)
        } else {
            let hidden = t.room0.and_then(|prm| crate::room::instance_hidden(prm, usize::from(s.rock)));
            !lift_math::rock_present(t.room, s.attached, s.flying, s.released_in, hidden)
        };
        if lost {
            s.rock = 0xFF;
            s.water = lift_math::RockWater::DRY;
            s.pot = 0xFF;
            s.attached = false;
            s.flying = false;
            if s.phase == CARRY || s.phase == LIFT {
                // The placement was lost before attachment or the scene was rebuilt.
                if s.phase == LIFT { end_clip(link, t.body); }
                s.phase = IDLE;
            }
        }
    }
    if s.burst.life != 0 {
        s.burst.tick(t.room, |p| t.col.is_some_and(|col| {
            col.entity_floor(p[0],p[1]+10,p[2]).is_some_and(|(h,_)| h>=p[1]-10)
                || col.sph_vs_wall(p,p,10,0).is_some()
        }));
    }
    if s.flying {
        if let Some(col) = t.col {
            fly(s, t.actors, col, t.full_health);
        }
    }
    let Some(bank) = t.bank else {
        // A hurt clip can take the bank while waiting. Never replace the interruption with Idle.
        if s.phase != IDLE && s.phase != CARRY && (s.phase != PUTAWAY || link.action == Action::Cutscene) {
            end_clip(link, t.body);
        }
        s.phase = if s.phase == CARRY { CARRY } else { IDLE };
        link.carrying = s.phase == CARRY;
        return LABEL_NONE;
    };
    let mut label = LABEL_NONE;
    let phase = s.phase;
    if phase == LIFT {
        let before = link.anim.frame;
        let done = link.anim.update();
        if !s.attached && before < 4 * ONE && link.anim.frame >= 4 * ONE {
            // Player_Action_80846050 on frame 4: the rock is Link's; EnIshi_Wait sees its parent and plays the pull-up.
            if s.pot != 0xFF {
                t.actors.pot_lifted(usize::from(s.pot));
            } else if let Some(prm) = t.room0 {
                crate::room::set_instance_hidden(prm, usize::from(s.rock), true);
            }
            s.attached = true;
            s.yaw_delta = 0i16.wrapping_sub(link.shape_yaw);
            crate::sfx::play_id(if s.pot != 0xFF { NA_SE_PL_PULL_UP_POT } else { NA_SE_PL_PULL_UP_ROCK });
        }
        if done {
            end_clip(link, t.body);
            s.phase = CARRY;
            carry.frame = 0;
        }
    } else if phase == THROW {
        let (done, launch) = lift_math::advance_throw(&mut link.anim, &mut s.throw_speed);
        if let Some(speed) = launch.filter(|_| s.attached) {
            release(s, link.shape_yaw, speed, 12 * ONE, t.col, t.room);
            crate::sfx::play_id(crate::sfx::NA_SE_PL_THROW);
            crate::sfx::play_id(crate::sfx::NA_SE_VO_LI_SWORD_N_KID);
        }
        if done || (link.anim.frame >= 8 * ONE && t.stick) {
            end_clip(link, t.body);
            s.phase = IDLE;
        }
    } else if phase == TUG {
        if link.anim.update() {
            link.anim.play_loop(bank, CLIP_TUG_WAIT);
            s.phase = TUG_WAIT;
            s.timer = 15;
        }
    } else if phase == TUG_WAIT {
        link.anim.update();
        s.timer = s.timer.saturating_sub(1);
        if s.timer == 0 {
            link.anim.play_once(bank, CLIP_TUG_END);
            s.phase = TUG_END;
            crate::sfx::play_id(crate::sfx::NA_SE_VO_LI_DAMAGE_S_KID);
        }
    } else if phase == TUG_END {
        if link.anim.update() {
            end_clip(link, t.body);
            s.phase = IDLE;
        }
    }
    if s.phase == CARRY {
        let busy = !matches!(link.action, Action::Idle | Action::Run | Action::TurnInPlace | Action::Fall | Action::Talk);
        if busy {
            // Hurt, in the water, on a ledge or a vine: Player_DetachHeldActor, the rock falls from his hands.
            if s.attached { release(s, link.shape_yaw, 0, 0, t.col, t.room); }
            s.phase = IDLE;
        } else {
            let talk = link.retain_carry_talk();
            let ground = link.on_ground && link.action != Action::Fall && link.action != Action::Talk;
            // Replace a rejected Speak/Check label even on the first tick of the throw.
            if ground && !talk { label = LABEL_THROW; }
            if ground && !talk && !t.frozen && t.throw_press {
                // Player_ActionHandler_9: En_Ishi is ACTOR_FLAG_THROW_ONLY, so it is always thrown.
                s.throw_speed = link.speed_xz;
                link.action = Action::Cutscene;
                link.speed_xz = 0;
                link.anim.play_once(bank, lift_math::CLIP_THROW);
                link.set_bank_pose(true);
                s.phase = THROW;
            } else {
                carry.frame = (carry.frame + UPDATE_SCALE as u32) % (55 << 12);
            }
        }
    }
    // The carry pose for this frame's draw.
    if s.phase == CARRY {
        carry.bank = bank;
        carry.whole = link.action == Action::Idle && link.speed_xz == 0 && link.anim.anim == crate::player::ANIM_IDLE;
        carry.fresh = 3;
    } else {
        carry.fresh = 0;
    }
    // Offers: EnIshi_Wait / EnKusa_Main call Actor_OfferCarry; Player_ActionHandler_2 takes A before the talk handler.
    let retry = s.phase == PUTAWAY;
    if retry {
        let status = lift_math::handoff(link, t.frozen);
        if status == lift_math::Handoff::Pending {
            link.carrying = true;
            return LABEL_NONE;
        }
        s.phase = IDLE;
        s.quiet = 0;
        if link.action == Action::Cutscene { end_clip(link, t.body); }
        if status == lift_math::Handoff::Cancel { return LABEL_NONE; }
    }
    let free = !t.frozen && link.on_ground && matches!(link.action, Action::Idle | Action::Run | Action::TurnInPlace);
    let tugging = s.phase == TUG || s.phase == TUG_WAIT || s.phase == TUG_END;
    let player = link.pos;
    let candidates = candidates(t.room0.filter(|_| s.rock == 0xFF), t.actors.pool_len());
    let resting = s.phase == IDLE && free && candidates == s.quiet_for && lift_math::moved(player, s.quiet_at) < s.quiet;
    if !(s.phase == IDLE && free) || tugging {
        s.quiet = 0;
    }
    if ((s.phase == IDLE && free) || tugging) && !resting {
        let mut best: Option<CarryOffer> = None;
        let mut rock = None;
        let mut pot = None;
        // How far every candidate is out of reach (any state: a hidden rock or a cut tuft counts too), for the rest above.
        let mut quiet = i32::MAX;
        if let Some(prm) = t.room0.filter(|_| s.rock == 0xFF) {
            let mesh = prm.chunks().as_ptr() as usize;
            if s.rocks_for != mesh {
                s.rock_n = 0;
                for n in 0..prm.instances().len().min(256) {
                    if usize::from(s.rock_n) < s.rocks.len() && rock_of(prm, t.actors, n).is_some() {
                        s.rocks[usize::from(s.rock_n)] = n as u8;
                        s.rock_n += 1;
                    }
                }
                s.rocks_for = mesh;
            }
            for k in 0..usize::from(s.rock_n) {
                let n = usize::from(s.rocks[k]);
                let Some((pos, params)) = rock_of(prm, t.actors, n) else { continue };
                quiet = quiet.min(lift_math::out_of_reach_q8(pos, player));
                if crate::room::instance_hidden(prm, n) != Some(false) {
                    continue;
                }
                if let Some(o) = lift_math::carry_offer_q8(pos, player, link.shape_yaw, best.map_or(OFFER_DIRECTION, |b| b.direction)) {
                    best = Some(o);
                    rock = Some((n as u8, params));
                }
            }
        }
        if let Some(o) = t.actors.bush_carry_offer(player, link.shape_yaw, best.map_or(OFFER_DIRECTION, |b| b.direction), &mut quiet) {
            best = Some(o);
            rock = None;
        }
        if let Some((o, slot, params)) = t.actors.pot_carry_offer(player, link.shape_yaw, best.map_or(OFFER_DIRECTION, |b| b.direction), &mut quiet) {
            best = Some(o);
            rock = None;
            pot = Some((slot, params));
        }
        s.quiet = if tugging { 0 } else { quiet };
        s.quiet_at = player;
        s.quiet_for = candidates;
        if let Some(o) = best {
            label = LABEL_GRAB;
            if !tugging && (t.a_press || retry) {
                let grab = lift_math::Grab { pos: o.pos, rock: rock.map(|r| r.0), pot: pot.map(|p| p.0) };
                if retry && s.waiting_for != grab { return label; }
                if !lift_math::begin_grab(link) {
                    s.waiting_for = grab;
                    s.phase = PUTAWAY;
                    link.carrying = true;
                    return label;
                }
                link.set_bank_pose(true);
                if let Some((slot, params)) = pot {
                    // `ObjTsubo_Idle` offered it; Player lifts it as any rock (the same clip), and the pot is Link's from frame 4.
                    s.rock = POT;
                    s.pot = slot;
                    s.home = o.pos;
                    s.params = params;
                    s.attached = false;
                    s.flying = false;
                    s.rot_x = 0;
                    s.y_off = 0;
                    link.anim.play_once(bank, CLIP_LIFT);
                    s.phase = LIFT;
                } else if let Some((n, params)) = rock {
                    s.rock = n;
                    s.pot = 0xFF;
                    s.home = o.pos;
                    s.params = params;
                    s.attached = false;
                    s.flying = false;
                    s.rot_x = 0;
                    s.y_off = ROCK_Y_OFFSET_Q8;
                    link.anim.play_once(bank, CLIP_LIFT);
                    s.phase = LIFT;
                } else {
                    // func_8083A0F4's EN_KUSA branch: Link 20 units from the bush on its line to him, facing it.
                    let (sin, cos) = (fixed::sin(o.yaw_to_player), fixed::cos(o.yaw_to_player));
                    link.pos[0] = (o.pos[0] << 8) + fixed::mul(sin, 20 << 8);
                    link.pos[2] = (o.pos[2] << 8) + fixed::mul(cos, 20 << 8);
                    link.yaw = o.yaw_to_player.wrapping_add(i16::MIN);
                    link.shape_yaw = link.yaw;
                    link.anim.play_once(bank, CLIP_TUG);
                    s.phase = TUG;
                    s.tugs = s.tugs.wrapping_add(1);
                }
            }
        }
    }
    // The carry flag outlives the initial button press, even before the rock is in hand.
    link.carrying = lift_math::carrying(s.phase, s.attached);
    label
}

/// A lift, throw or tug clip is over: Link stands in his own idle again.
#[inline(always)]
fn end_clip(link: &mut Player, body: &Skm) {
    link.set_bank_pose(false);
    link.action = Action::Idle;
    link.yaw = link.shape_yaw;
    link.anim.play_once(body, crate::player::ANIM_IDLE);
}

/// `func_8084409C` / `Player_DetachHeldActor` and the rock's `EnIshi_LiftedUp` the same frame: it leaves Link's hands at `speed` and
/// `vel_y` along `yaw`, spinning (`EnIshi_SetupFly`), and takes its first update.
#[inline(always)]
fn release(s: &mut State, yaw: i16, speed: i32, vel_y: i32, col: Option<&Col>, room: u8) {
    s.water = lift_math::RockWater::DRY;
    s.released_in = room;
    s.attached = false;
    s.flying = true;
    s.contact = 0;
    s.speed = speed;
    s.vel_y = vel_y;
    s.dir = yaw;
    s.rot_y = yaw.wrapping_add(s.yaw_delta);
    // PROP follows PLAYER. EnIshi_LiftedUp and ObjTsubo_LiftedUp move on the
    // release update itself. Spin, offset and the contact response start next update.
    if let Some(col) = col { move_flight(s, col); }
    if s.pot != 0xFF {
        // ObjTsubo_SetupThrown: D_80BA1B50 = (Rand_ZeroOne() - 0.7) * 2800 and D_80BA1B58 = (Rand_ZeroOne() - 0.5) * 2000 are the spin
        // the thrown pot's rotation speeds step toward from 0 (0x64 an update).
        s.spin_to_x = ((rand(s) * 2800) >> 16) as i16 - 1960;
        s.spin_to_y = (((rand(s) - 0x8000) * 2000) >> 16) as i16;
        s.spin_x = 0;
        s.spin_y = 0;
        return;
    }
    // sRotSpeedX = (Rand_ZeroOne() - 0.5) * 16000, sRotSpeedY = (Rand_ZeroOne() - 0.5) * 2400 (a small rock).
    s.spin_x = (((rand(s) - 0x8000) * 16000) >> 16) as i16;
    s.spin_y = (((rand(s) - 0x8000) * 2400) >> 16) as i16;
}

/// One `EnIshi_Fly`: break if the last update touched the ground or a wall, else fall (gravity -1.2, at least -20), move at the update
/// rate, spin, bring `shape.yOffset` down by 2, and check the background (`Actor_UpdateBgCheckInfo(7.5, 35)`).
#[inline(always)]
fn fly(s: &mut State, actors: &mut ActorSystem, col: &Col, full_health: bool) {
    let units = s.pos.map(|v| v >> 8);
    let pot = s.pot != 0xFF;
    let breaking = s.contact != 0 || units[1] < -4000;
    let wet = !pot && s.water.contact(s.pos, col.water_surface(units[0], units[2], s.released_in).map(|w| w.0),
        breaking, &mut s.spin_x, &mut s.spin_y);
    if breaking {
        if !pot && s.contact != 0 {
            s.burst.rock = s.rock;
            s.burst.room = s.released_in;
            s.burst.pivot = [s.home[0], s.home[1] + 6, s.home[2]];
            let v = [fixed::mul(s.speed,fixed::sin(s.dir))>>4, s.vel_y>>4, fixed::mul(s.speed,fixed::cos(s.dir))>>4];
            s.burst.start(s.pos,v,s.contact==2,wet);
        }
        s.flying = false;
        s.rock = 0xFF;
        s.broken = s.broken.wrapping_add(1);
        if pot {
            // ObjTsubo_Thrown: ObjTsubo_AirBreak, ObjTsubo_SpawnCollectible, NA_SE_EV_POT_BROKEN, Actor_Kill.
            s.pot = 0xFF;
            crate::death_fx::break_pot(s.pos);
            actors.push_pot_drop(units, s.params, full_health);
            crate::sfx::play_id(NA_SE_EV_POT_BROKEN);
        } else {
            actors.push_rock_drop(units, s.params);
            if !wet { crate::sfx::play_id(NA_SE_EV_ROCK_BROKEN); }
        }
        return;
    }
    move_flight(s, col);
    if pot {
        // Math_StepToS(&D_80BA1B54, D_80BA1B50, 0x64) and the same for D_80BA1B5C: shape.rot.x and .y turn by the stepped speeds.
        s.spin_x = step_to(s.spin_x, s.spin_to_x);
        s.spin_y = step_to(s.spin_y, s.spin_to_y);
    }
    s.rot_x = s.rot_x.wrapping_add(s.spin_x);
    s.rot_y = s.rot_y.wrapping_add(s.spin_y);
    s.y_off = (s.y_off - 2 * 256 / 10).max(0);
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
fn move_flight(s: &mut State, col: &Col) {
    let units = s.pos.map(|v| v >> 8);
    let pot = s.pot != 0xFF;
    lift_math::fall(&mut s.pos, &mut s.vel_y, s.speed, s.dir, s.water.slowed);
    let next = s.pos.map(|v| v >> 8);
    let (wall_radius, wall_height) = if pot { POT_WALL } else { (35, 7) };
    if let Some((moved, _)) = col.sph_vs_wall(next, units, wall_radius, wall_height) {
        s.pos[0] = moved[0] << 8;
        s.pos[2] = moved[2] << 8;
        s.contact = 1;
    }
    if let Some((floor, _)) = col.entity_floor(next[0], next[1] + 50, next[2]) {
        if next[1] <= floor {
            s.pos[1] = floor << 8;
            s.contact = 2;
        }
    }
}

/// `Math_StepToS(value, target, 0x64)`.
#[inline(always)]
fn step_to(value: i16, target: i16) -> i16 {
    if value < target { value.saturating_add(0x64).min(target) } else { value.saturating_sub(0x64).max(target) }
}

/// Is the thing held or in the air a pot (the draw's model is the house kit's, not room 0's mesh)?
#[inline(always)]
pub fn pot_out() -> bool {
    // SAFETY: single-threaded.
    unsafe { OOT_LIFT.pot != 0xFF }
}

/// Is a rock in Link's hands or in the air (the draw has something to do)?
#[inline(always)]
pub fn drawing(room: u8) -> bool {
    // SAFETY: single-threaded.
    unsafe { (OOT_LIFT.burst.life != 0 && OOT_LIFT.burst.room == room) || OOT_LIFT.rock != 0xFF && (OOT_LIFT.attached || (OOT_LIFT.flying && OOT_LIFT.released_in == room)) }
}

/// `Player_PostLimbDraw`: what Link holds is at his hands (the middle of the two hand limbs, `sGetItemRefPos`), which is also where it
/// leaves them. After every tick, drawn or not.
#[inline(never)]
#[optimize(size)]
pub fn hold(link: &Player, pose: &Pose) {
    // SAFETY: single-threaded.
    let s = unsafe { &mut *core::ptr::addr_of_mut!(OOT_LIFT) };
    if !s.attached { return; }
    // PLAYER_LIMB_L_HAND and R_HAND are limbs 15 and 18 of the cooked tree (the native enum less ROOT).
    for k in 0..3 {
        s.pos[k] = link.pos[k] + ((pose.pos[15][k] + pose.pos[18][k]) << 7) / 100;
    }
    s.rot_y = link.shape_yaw.wrapping_add(s.yaw_delta);
}

/// The held or flying rock: at Link's hands while he holds it ([`hold`]), then where it flies.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
#[optimize(size)]
pub fn draw(prm: &Prm, pot: Option<&Prm>, home: Option<&[u8]>, link: &Player, pose: &Pose, cam_r: &Mat3I16, cam_t: [i32; 3]) {
    // SAFETY: single-threaded.
    let s = unsafe { &mut *core::ptr::addr_of_mut!(OOT_LIFT) };
    hold(link, pose);
    if !s.attached && !s.flying && s.burst.life == 0 {
        return;
    }
    if s.pot != 0xFF {
        if let Some(model) = pot {
            crate::room::set_chunk_mask(1);
            let (at, scaled) = lift_math::pot_transform(s.pos, s.rot_y, s.rot_x);
            crate::room::render_actor_rotated(model, crate::vram::actor_model_slots(crate::vram::ACTOR_MODEL_GOSSIP), cam_r, cam_t, at, &scaled);
            crate::room::set_chunk_mask(u32::MAX);
        }
        return;
    }
    let pivot = [s.home[0], s.home[1] + ((ROCK_Y_OFFSET_Q8 - s.y_off) >> 8), s.home[2]];
    // The baked rock is at its placement's yaw 0: the actor's turn is the whole of it.
    // Reborrow both original room-0 resources for this draw only. No arena
    // pointer in State and no global texture-table switch under the meadow.
    let source;
    let (prm, slots) = if let Some(bytes) = home {
        let Some(view) = Prm::new(bytes) else { return };
        source = view;
        // SAFETY: no rebind, arena change or room upload until this draw returns.
        let Some(slots) = (unsafe { crate::vram::lift_source_slots(&source) }) else { return };
        (&source, slots)
    } else {
        (prm, crate::vram::slots())
    };
    if s.burst.life != 0 {
        for (piece, scale) in s.burst.shards.iter().zip(lift_math::fragments::SCALES) {
            let mut rot = lift_math::turn(crate::death_fx::binang(piece.yaw), crate::death_fx::binang(piece.pitch));
            // En_Ishi uses gFieldKakeraDL at 0.1. Debris uses scale / 256.
            for row in &mut rot.m {
                for c in row { *c = (i32::from(*c) * scale * 10 >> 8) as i16; }
            }
            crate::room::render_instance_at(prm, slots, usize::from(s.burst.rock),cam_r,cam_t,
                &rot,s.burst.pivot,piece.pos.map(|v| v >> 8));
            #[cfg(all(feature = "gatelock", feature = "forestwalk"))]
            if option_env!("OOT_ROCK_TEST").is_some() {
                // SAFETY: the foreground thread alone draws and counts submissions.
                unsafe { OOT_ROCK_EFFECTS[1] += 1; }
            }
        }
        if !s.attached && !s.flying { return; }
    }
    #[cfg(feature = "routecheck")]
    {
        let hidden = crate::room::instance_hidden(prm, usize::from(s.rock)) == Some(true);
        s.draw_flags = (u8::from(hidden) << 1) | (u8::from(home.is_some()) << 2);
    }
    crate::room::render_instance_at(prm, slots, usize::from(s.rock), cam_r, cam_t, &lift_math::turn(s.rot_y, s.rot_x), pivot,
        s.pos.map(|v| v >> 8));
}

/// `Player_UpdateUpperBody` with `Player_UpperAction_CarryActor`: the carry wait clip on the limbs from `PLAYER_LIMB_UPPER` up
/// (`sUpperBodyLimbCopyMap`), or on the whole body while Link stands in his idle. The Lift image's pose root, ahead of the PlayerAction
/// image's focus pose; the caller leases it only while [`carry_pending`].
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
#[optimize(size)]
pub fn carry_pose(model: &Skm, clip: u8, frame_q12: u32, root: &Mat3I16, pose: &mut Pose) -> bool {
    // SAFETY: single-threaded; the bank outlives the request (`fresh` lapses when the lift ticks stop).
    let c = unsafe { &mut *core::ptr::addr_of_mut!(CARRY_POSE) };
    if c.fresh == 0 || c.bank.is_null() {
        return false;
    }
    c.fresh -= 1;
    let bank = unsafe { &*c.bank };
    let mut joints = [0i16; LINK_VALUES];
    let n = sample(bank, usize::from(CLIP_CARRY_WAIT), c.frame, &mut joints);
    if n == 0 {
        return false;
    }
    if !c.whole {
        // The root and the limbs below PLAYER_LIMB_UPPER (cooked 0..=8) keep the body clip's.
        let mut body = [0i16; LINK_VALUES];
        if sample(model, usize::from(clip), frame_q12, &mut body) < 30 {
            return false;
        }
        joints[..30].copy_from_slice(&body[..30]);
    }
    pose.compute_joint_table(model, &joints[..n], root)
}

/// Clip `anim`'s joint table at a Q12 frame (rotations along the shortest arc), as `Pose::compute_q12` reads it. Returns the values written.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
#[optimize(size)]
fn sample(skm: &Skm, anim: usize, frame_q12: u32, out: &mut [i16; LINK_VALUES]) -> usize {
    crate::skeleton::interp_frame_table(skm, anim, frame_q12, out)
}
