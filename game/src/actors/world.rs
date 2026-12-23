//! Forest props that need state beyond their placement: the hidden rupees (En_Wonder_Item) and Navi's text spots
//! (En_Wonder_Talk2) of `wonder.rs`, the cuttable sign (En_Kanban) and the pieces it throws (`kanban.rs`), and the rolling
//! boulder (En_Goroiwa, `goroiwa.rs`). Placement, lifecycle and the pool stay in `actors.rs`; the decode and the per-tick
//! steps are in the three pure modules; this file only connects them to the pool's slots, drops and draws.
//!
//! The props' code is the World owner image's (`scene_actors/world.rs`, installed in Kokiri Forest's rooms 0 and 2, the rooms
//! that have these actors): its four roots are the tick after the Forest's prop update ([`ActorSystem::world_tick`]), the
//! talk offer ([`ActorSystem::world_offer`]), the step of the pieces and the boulder before the dropped currency's pass
//! ([`ActorSystem::world_step`]) and the draw of what a cut left ([`ActorSystem::world_draw`]). The Forest image keeps the
//! placement (`switch_kills`), the whole sign's draw, the waiting drops ([`ActorSystem::step_drops`]) and the drop placer. The
//! sign's cut parts, a Wonder Item's chain and a Talk2's state live in the placement's spare animation word, the way the grass
//! keeps its stage there.

use super::*;
use crate::{goroiwa, kanban, wonder};
use crate::collectible::{Drop as Dropped, Origin, PICKUP_VALUE};
use crate::nf::W;

/// Receipts for the journeys: Wonder Item drops given, forced Talk2 texts started, sign cuts made, boulder strikes on Link.
#[no_mangle]
pub static mut OOT_WORLD: [u32; 4] = [0; 4];
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")] // only the World image calls it
fn note(index: usize) {
    // SAFETY: single-threaded receipt.
    unsafe { (*core::ptr::addr_of_mut!(OOT_WORLD)).get_mut(index).map(|n| *n += 1) };
}

/// The cut parts of an En_Kanban placement: bit n set means part n is gone (`kanban::PART_*`).
pub(super) const SIGN_CUT: i32 = kanban::PARTS as i32;
const SIGN_INVINCIBLE: u32 = kanban::HIT_SHIFT;

/// `EnWonderItem_DropCollectible` waiting for the next currency pass.
#[derive(Clone, Copy)]
struct PendingDrop {
    pos: [i32; 3],
    kind: u8,
    count: u8,
    /// Auto-collected (`0x8000`): it is given at once and only its pick-up flight is drawn.
    auto: bool,
}

/// A sign hit waiting for the next currency pass, which has the random numbers the piece's flight takes.
#[derive(Clone, Copy)]
struct PendingCut {
    sign: u8,
    parts: u16,
    to_player: i16,
}

pub struct Props {
    pieces: [kanban::Piece; kanban::MAX_PIECES],
    boulder: goroiwa::Boulder,
    cuts: [Option<PendingCut>; 2],
    drops: [Option<PendingDrop>; 2],
    /// `Flags_SetSwitch` requests, taken by the scene each tick.
    switches: Mask64,
    /// The sword's current swing (`meleeWeaponAnimation`, `sword.rs`'s `mwa`), which picks the cut.
    pub attack: u8,
    /// The blade quads' damage flags this tick (`sword::Sword::dmg_flags`): each enemy's damage table reads them.
    pub blade: u32,
    /// Where the blade struck a hard collider this tick (a Gossip Stone: `AC_HARD`), taken by Link's sword to bounce (`take_bounce`).
    pub bounce: Option<crate::sword_collision::HardHit>,
    /// Link is talking (or otherwise halts the props): the boulder holds.
    pub halted: bool,
    /// A cut sign, a piece or the boulder is there to draw (`ActorSystem::world_drawing`).
    drawn: bool,
}

/// The props' state: a static rather than a field of the pool, which lives on `run_game`'s frame (that frame is the deepest stack
/// the game has; the props' pieces and boulder would deepen it by their size).
static mut PROPS: Props = Props::NEW;
/// The props' state (single-threaded: the pool's own methods are its only users).
#[inline(always)]
pub(super) fn props() -> &'static mut Props {
    // SAFETY: single-threaded; no two borrows of it overlap (each use is one statement or one call that does not reach this again).
    unsafe { &mut *core::ptr::addr_of_mut!(PROPS) }
}

impl Props {
    pub const NEW: Props = Props {
        pieces: [kanban::Piece::NONE; kanban::MAX_PIECES],
        boulder: goroiwa::Boulder::NONE,
        cuts: [None; 2],
        drops: [None; 2],
        switches: Mask64::EMPTY,
        attack: 0,
        blade: 0,
        bounce: None,
        halted: false,
        drawn: false,
    };
}

/// Kokiri Forest's rolling boulder path (`oot-extract --path`, scene path 2).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
static BOULDER_PATH: [u8; 38] = *include_bytes!("../../../data/scenes/spot04_path_2.opth");

// ── En_Wonder_Item ──────────────────────────────────────────────────────────

/// One update of an En_Wonder_Item (`EnWonderItem_Update`). `tag_hit` is the first tag point Link stands on, for the two
/// multitag modes. Returns the rupee value given at once (auto-collected drops); a drop that waits for Link is queued.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub(super) fn wonder_update(a: &mut Actor, props: &mut Props, player: [i32; 3], tag_hit: Option<u8>) -> u16 {
    let params = a.entry.params;
    let mode = wonder::mode(params);
    let mut count = 0u8;
    let mut auto = true;
    if mode == wonder::PROXIMITY_DROP {
        if wonder::inside(a.entry.pos(), player, 50, 30) {
            count = (a.entry.rot_z & 0xFF).max(1) as u8;
        }
    } else if mode == wonder::INTERACT_SWITCH {
        if core::mem::take(&mut a.sword_ac_hit) {
            count = 1;
            auto = false;
        }
    } else if mode == wonder::MULTITAG_FREE || mode == wonder::MULTITAG_ORDERED {
        if let Some((num, time)) = wonder::multitag_shape(a.entry.rot_z) {
            let mut chain = wonder::Multi::unpack(a.anim_frame);
            let step = wonder::multitag_step(&mut chain, mode == wonder::MULTITAG_ORDERED, num, time, tag_hit);
            a.anim_frame = chain.pack();
            if step == wonder::Step::Kill {
                a.kill();
            }
            if step == wonder::Step::Drop {
                count = 1;
            }
        }
    }
    if count == 0 {
        return 0;
    }
    note(0);
    if let Some(flag) = wonder::switch_flag(params) {
        props.switches.set(usize::from(flag));
    }
    a.kill();
    let Some(kind) = wonder::port_kind(wonder::drop_id(params)) else { return 0 };
    if let Some(slot) = props.drops.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(PendingDrop { pos: a.entry.pos(), kind, count, auto });
    }
    if auto { PICKUP_VALUE[usize::from(kind)].saturating_mul(u16::from(count)) } else { 0 }
}

impl ActorSystem {
    /// `Flags_SetSwitch` requests of the props this tick; the scene applies them to its flags.
    #[inline(always)]
    pub fn take_switch_flags(&mut self) -> Mask64 {
        core::mem::replace(&mut props().switches, Mask64::EMPTY)
    }
    /// The blade's contact was a closed Deku Baba's or Withered Deku Baba's (`COL_MATERIAL_HARD`, `AC_HARD`): it bounces off.
    #[inline(never)]
    #[optimize(size)]
    pub fn bounce_contact() {
        props().bounce = crate::sword_collision::take_contact().map(crate::sword_collision::HardHit::Stone);
    }

    /// Where the blade struck a hard collider this tick, once (the sword's rebound reads it: `Sword::wall_rebound`).
    #[inline(always)]
    pub fn take_bounce(&mut self) -> Option<crate::sword_collision::HardHit> {
        props().bounce.take()
    }
    /// The World owner has something to draw: a cut sign, a piece in flight or the boulder (set by its step each tick).
    #[inline(always)]
    pub fn world_drawing(&self) -> bool {
        props().drawn
    }
    /// The sword's current swing for the sign's cut (`meleeWeaponAnimation`).
    #[inline(always)]
    pub fn set_cut_attack(&mut self, attack: u8, flags: u32) {
        props().attack = attack;
        props().blade = flags;
    }
    /// The damage flags of this tick's blade quads (`func_80837918`).
    #[inline(always)]
    pub fn blade_flags(&self) -> u32 { Self::active_blade_flags() }
    /// The placed egg overlay has the quads but no actor pool reference.
    #[inline(always)]
    pub fn active_blade_flags() -> u32 {
        props().blade
    }

    /// The first tag point of a multitag Wonder Item's chain Link stands within 50 of (`sTagPoints*`: the tag-point placements
    /// of the same room and kind, by `rot.z & 0xFF`).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn wonder_tag_hit(&self, slot: usize, player: [i32; 3]) -> Option<u8> {
        let a = &self.actors[slot];
        let mode = wonder::mode(a.entry.params);
        if mode != wonder::MULTITAG_FREE && mode != wonder::MULTITAG_ORDERED {
            return None;
        }
        let (num, _) = wonder::multitag_shape(a.entry.rot_z)?;
        let want = if mode == wonder::MULTITAG_FREE { wonder::TAG_POINT_FREE } else { wonder::TAG_POINT_ORDERED };
        let chain = wonder::Multi::unpack(a.anim_frame);
        // One walk of the pool for all the chain's points: bit `i` is a point `i` within reach.
        let mut near = 0u32;
        for tag in &self.actors[..self.placed_len] {
            if tag.meta.kind == Kind::Wonder && tag.lifecycle == Lifecycle::Alive && tag.home_room == a.home_room && wonder::mode(tag.entry.params) == want {
                let at = tag.entry.pos();
                let d = [player[0] - at[0], player[1] - at[1], player[2] - at[2]];
                if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 50 * 50 {
                    near |= 1u32.checked_shl(tag.entry.rot_z as u32 & 0xFF).unwrap_or(0);
                }
            }
        }
        wonder::first_hit(chain.flags, num, |index| near >> index & 1 != 0)
    }

    /// The World owner's tick, after the Forest's prop update in the same lease: Link's talk with a Talk2 ([`Self::track_talk`]),
    /// then the Wonder Items, Talk2 spots and signs of `room` (`player`: Link in whole units). Returns the rupee value given at once.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn world_tick(&mut self, player: [i32; 3], room: u8, talk: Option<u16>, halted: bool) -> u16 {
        self.track_talk(talk, halted);
        let mut picked = 0u16;
        for i in 0..self.len {
            let a = &self.actors[i];
            if !a.active || a.lifecycle != Lifecycle::Alive || a.home_room != room {
                continue;
            }
            // En_River_Sound: its place's sound, every frame (EnRiverSound_Draw).
            if a.entry.id == crate::river_sound::EN_RIVER_SOUND {
                crate::river_sound::update(a.entry.params, a.entry.pos(), player);
                continue;
            }
            if !matches!(a.meta.kind, Kind::Wonder | Kind::WonderTalk | Kind::Sign) {
                continue;
            }
            // A multitag Wonder Item reads the tag points of its room: found before the slot is borrowed.
            let tag_hit = if a.meta.kind == Kind::Wonder { self.wonder_tag_hit(i, player) } else { None };
            let a = &mut self.actors[i];
            if a.meta.kind == Kind::Wonder {
                picked += wonder_update(a, props(), player, tag_hit);
            } else if a.meta.kind == Kind::WonderTalk {
                talk2_update(a, player);
            } else {
                sign_update(a, i, player, props());
            }
        }
        picked
    }

    /// The World owner's talk offers: the Talk2 spots in view (`offer_talks` makes the others').
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn world_offer(&self, link: &mut Player) {
        let lp = link.pos_units();
        for (i, a) in self.actors[..self.len].iter().enumerate() {
            if a.active && a.visible && a.meta.kind == Kind::WonderTalk {
                talk2_offer(a, i, lp, link);
            }
        }
    }

    /// Link's talk with a Talk2 ended, or began (`Player::talk_actor`), the state and switch the close leaves behind; and whether
    /// Link halts the props (`halted`).
    #[inline(always)]
    fn track_talk(&mut self, talk: Option<u16>, halted: bool) {
        props().halted = halted;
        for (slot, a) in self.actors[..self.len].iter_mut().enumerate() {
            if a.meta.kind != Kind::WonderTalk {
                continue;
            }
            if talk == Some(slot as u16) {
                if a.anim_frame & wonder::TALKING == 0 {
                    note(1);
                }
                a.anim_frame |= wonder::TALKING | if wonder::talk_mode(a.entry.params) == wonder::TALK_FORCED { wonder::LOCKED } else { 0 };
            } else if a.anim_frame & wonder::TALKING != 0 {
                let (flag, state) = wonder::talk_closed(a.entry.params, a.anim_frame);
                a.anim_frame = state;
                if let Some(flag) = flag {
                    props().switches.set(usize::from(flag));
                }
            }
        }
    }

}

/// Whether a Wonder Item or Talk2 spot dies at `Init`: its switch is already set (the Forest image's placement code).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub(super) fn switch_kills(a: &Actor, flags: &crate::save::ActiveSceneFlags) -> bool {
    (a.meta.kind == Kind::Wonder || a.meta.kind == Kind::WonderTalk)
        && wonder::switch_flag(a.entry.params).map_or(false, |flag| flags.switch(flag).unwrap_or(false))
}

// ── En_Wonder_Talk2 ─────────────────────────────────────────────────────────

/// The release of `unk_156`: Link left the volume the forced text played in.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub(super) fn talk2_update(a: &mut Actor, player: [i32; 3]) {
    let state = a.anim_frame;
    if state & wonder::LOCKED != 0 && state & (wonder::TALKING | wonder::DONE) == 0
        && !wonder::inside(a.entry.pos(), player, 40 + wonder::talk_range(a.entry.rot_z), 100)
    {
        a.anim_frame = state & !wonder::LOCKED;
    }
}

/// The offer a Talk2 makes to Link this tick: a forced one is accepted at once, the others on A.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub(super) fn talk2_offer(a: &Actor, slot: usize, player: [i32; 3], link: &mut Player) {
    let params = a.entry.params;
    let mode = wonder::talk_mode(params);
    if a.anim_frame & (wonder::DONE | wonder::LOCKED | wonder::TALKING) != 0 || mode == wonder::TALK_LOCK_ONLY {
        return;
    }
    let (dx, dz) = (player[0] - i32::from(a.entry.pos_x), player[2] - i32::from(a.entry.pos_z));
    let dy = player[1] - i32::from(a.entry.pos_y);
    let xz = fixed::hypot(dx, dz);
    let facing = fixed::yaw_of(dx, dz).wrapping_sub(a.entry.rot_y);
    if wonder::talk_offered(params, a.entry.rot_z, xz, dy, facing) {
        link.offer_talk(TalkOffer {
            actor: slot as u16,
            text_id: wonder::talk_text(params),
            xz_dist: xz,
            npc: false,
            auto: mode == wonder::TALK_FORCED,
        });
    }
}

// ── En_Kanban ───────────────────────────────────────────────────────────────

/// One update of a sign (`ENKANBAN_SIGN`): a sword hit takes the parts its cut names off the sign and queues the piece; the
/// sign is whole again once Link is more than 500 away.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub(super) fn sign_update(a: &mut Actor, slot: usize, player: [i32; 3], props: &mut Props) {
    let mut cut = a.anim_frame & SIGN_CUT;
    let mut quiet = (a.anim_frame as u32 >> SIGN_INVINCIBLE) & 7;
    quiet = quiet.saturating_sub(1);
    let item_hit = kanban::take_item_hit(&mut a.anim_frame);
    let hit = core::mem::take(&mut a.sword_ac_hit);
    let (dx, dz) = (player[0] - i32::from(a.entry.pos_x), player[2] - i32::from(a.entry.pos_z));
    if quiet == 0 && (hit || item_hit) {
        quiet = 6;
        let to_player = fixed::yaw_of(dx, dz);
        let kind = if item_hit {
            kanban::CUT_POST
        } else {
            kanban::cut_for(props.attack, to_player.wrapping_sub(a.entry.rot_y))
        };
        let taken = kanban::CUT_FLAGS[usize::from(kind)] & kanban::PARTS;
        let parts = taken & !(cut as u16);
        if parts != 0 {
            cut |= i32::from(taken);
            note(2);
            if let Some(pending) = props.cuts.iter_mut().find(|pending| pending.is_none()) {
                *pending = Some(PendingCut { sign: slot as u8, parts, to_player });
            }
        }
    }
    // `xzDistToPlayer > 500`: the sign is whole again.
    if dx * dx + dz * dz > 500 * 500 {
        cut = 0;
    }
    a.anim_frame = cut | ((quiet as i32) << SIGN_INVINCIBLE) | kanban::next_message_bits(a.anim_frame)
        | kanban::next_target_bits(a.anim_frame, cut);
}

/// Draw a sign: whole (chunk 0; the Forest image draws an uncut one), or the parts that are left (chunks 1 to 11).
#[inline(always)]
pub(super) fn draw_sign(actor: &Actor, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
    let Some(model) = models.sign else { return };
    let cut = actor.anim_frame & SIGN_CUT;
    // EnKanban_Init: `if (LINK_IS_CHILD) world.pos.y -= 15`.
    let mut pos = actor.entry.pos();
    pos[1] += kanban::CHILD_Y;
    room::set_chunk_mask(if cut == 0 { 1 } else { u32::from(kanban::PARTS & !(cut as u16)) << 1 });
    room::render_actor(model, vram::actor_model_slots(vram::ACTOR_MODEL_SIGN), cam_r, cam_t, pos, actor.entry.rot_y, actor.meta.scale_q12);
    room::set_chunk_mask(u32::MAX);
}

impl ActorSystem {
    /// The World owner's draw (after the Forest's): the signs a sword cut, the pieces in flight and the boulder.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn world_draw(&self, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
        for a in self.actors[..self.len].iter().filter(|a| a.visible && a.meta.kind == Kind::Sign && a.anim_frame & SIGN_CUT != 0) {
            draw_sign(a, models, cam_r, cam_t);
        }
        if let Some(model) = models.sign {
            for piece in props().pieces.iter().filter(|piece| piece.parts != 0) {
                let (rot, inner) = piece.pose();
                // The sign's scale 0.01 (41 / 4096) on the rotation, the same on the model-unit translation.
                let m = Mat3I16 { m: rot.m.map(|row| row.map(|v| ((i32::from(v) * 41) >> 12) as i16)) };
                let at = [
                    (piece.pos[0] >> 8) + inner[0] / 100,
                    (piece.pos[1] >> 8) + inner[1] / 100,
                    (piece.pos[2] >> 8) + inner[2] / 100,
                ];
                room::set_chunk_mask(u32::from(piece.parts) << 1);
                room::render_actor_rotated(model, vram::actor_model_slots(vram::ACTOR_MODEL_SIGN), cam_r, cam_t, at, &m);
            }
            room::set_chunk_mask(u32::MAX);
        }
        let boulder = &props().boulder;
        if let (true, Some(model)) = (boulder.live, models.gossip) {
            // Scale 0.1 on the orientation, lifted by `yOffset 595`; chunk 1 of the Gossip Stone's model.
            let m = Mat3I16 { m: boulder.orientation().m.map(|row| row.map(|v| ((i32::from(v) * 410) >> 12) as i16)) };
            room::set_chunk_mask(2);
            room::render_actor_rotated(
                model, vram::actor_model_slots(vram::ACTOR_MODEL_GOSSIP), cam_r, cam_t,
                [boulder.pos[0] >> 8, (boulder.pos[1] >> 8) + 60, boulder.pos[2] >> 8], &m,
            );
            room::set_chunk_mask(u32::MAX);
        }
    }

    /// A drop given at once (`autoCollect`): its pick-up flight only, the award went with [`wonder_update`].
    #[inline(always)]
    fn place_collected(&mut self, kind: u8, pos: [i32; 3]) {
        if let Some(slot) = self.free_slot() {
            self.place_drop(slot, kind, pos, 0, Origin::Collected);
        }
    }

    /// The Wonder Items' waiting drops, in the dropped currency's pass (the Forest image: the drops are its currency actors).
    #[inline(always)]
    pub(super) fn step_drops(&mut self, random: &mut crate::collectible::Random) {
        for index in 0..2 {
            if let Some(drop) = props().drops[index].take() {
                if drop.auto {
                    for _ in 0..drop.count {
                        self.place_collected(drop.kind, drop.pos);
                    }
                } else {
                    let _ = self.spawn_currency(Dropped { kind: drop.kind, quantity: drop.count, origin: Origin::Direct }, drop.pos, random);
                }
            }
        }
    }

    /// The World owner's step, once a tick just before the dropped currency's pass: the waiting cuts, the pieces in flight and the boulder.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn world_step(&mut self, player: [i32; 3], frame: &crate::shield_collision::Frame, random: &mut crate::collectible::Random, hurt: &mut crate::player_hit::Hurt,
        background: &mut impl FnMut([W; 3], [W; 3]) -> ([W; 3], bool)) {
        for index in 0..2 {
            if let Some(cut) = props().cuts[index].take() {
                let sign = &self.actors[usize::from(cut.sign)];
                let mut at = sign.entry.pos();
                at[1] += kanban::CHILD_Y;
                let yaw = sign.entry.rot_y;
                if let Some(free) = props().pieces.iter_mut().find(|piece| piece.parts == 0) {
                    *free = kanban::throw(cut.sign, at, yaw, cut.to_player, cut.parts, || random.zero_one());
                    crate::sfx::play_id(crate::sfx_ids::NA_SE_IT_SWORD_STRIKE);
                }
            }
        }
        for index in 0..kanban::MAX_PIECES {
            let piece = &mut props().pieces[index];
            if piece.parts == 0 {
                continue;
            }
            let parent = &self.actors[usize::from(piece.parent)];
            // The sign is whole again, or gone with its room: the piece goes too (`signpost->partFlags == 0xFFFF`).
            if !parent.active || parent.lifecycle != Lifecycle::Alive
                || (piece.state == kanban::STATE_GROUND && parent.anim_frame & SIGN_CUT == 0)
            {
                piece.parts = 0;
                continue;
            }
            let bounced = piece.step(|| random.zero_one(), |previous, next| {
                let (at, grounded) = background(previous.map(W), next.map(W));
                (at.map(|w| w.0), grounded)
            });
            if bounced {
                // NA_SE_EV_WOODPLATE_BOUND, and `partCount / 2 + 3` brown puffs (func_800286CC: scale 100, step 5) 3 units over the floor,
                // within `partCount / 2 + 20` units across, rising at 0.1.
                crate::sfx::play_id(0x28B4);
                let half = i32::from(kanban::part_count(piece.parts)) / 2;
                for _ in 0..half + 3 {
                    let pos = [piece.pos[0] + crate::death_fx::spread(half + 20), piece.pos[1] + 3 * 256, piece.pos[2] + crate::death_fx::spread(half + 20)];
                    crate::death_fx::dust(pos, [0; 3], [0, 26, 0], [170, 130, 90], [100, 60, 20], 5, 100, 5, 10);
                }
            }
        }
        self.step_boulder(player, frame, hurt, background);
        props().drawn = props().boulder.live || props().pieces.iter().any(|piece| piece.parts != 0)
            || self.actors[..self.len].iter().any(|a| a.meta.kind == Kind::Sign && a.anim_frame & SIGN_CUT != 0);
    }

    /// The live boulder of the current room: follow the path, hurt Link.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn step_boulder(&mut self, player: [i32; 3], frame: &crate::shield_collision::Frame, hurt: &mut crate::player_hit::Hurt, background: &mut impl FnMut([W; 3], [W; 3]) -> ([W; 3], bool)) {
        let found = self.actors[..self.len].iter().any(|a| a.meta.kind == Kind::Boulder && a.active
            && a.lifecycle == Lifecycle::Alive && a.entry.params == goroiwa::KOKIRI_PARAMS && a.entry.rot_z & 1 != 0);
        let Some(path) = goroiwa::Path::new(&BOULDER_PATH).filter(|_| found) else {
            props().boulder.live = false;
            return;
        };
        if !props().boulder.live {
            props().boulder = goroiwa::Boulder::spawn(&path);
        }
        if props().halted {
            return;
        }
        // The floor under it: a probe from 20 units below the boulder (which `background` snaps up onto the floor).
        let at = props().boulder.pos;
        let probe = [W(at[0]), W(at[1] - 20 * 256), W(at[2])];
        let (found, _) = background(probe, probe);
        let floor = if found[1].0 != probe[1].0 { found[1].0 >> 8 } else { path.point(props().boulder.current)[1] };
        let out = props().boulder.step(&path, goroiwa::KOKIRI_PARAMS, true, player, floor, frame.body.as_ref().filter(|_| frame.body_ac_enabled));
        // AC damage is available on the next Player tick. EnGoroiwa_Roll
        // consumes AT_HIT in the following PROP pass and requests a separate
        // large knockdown at speed 2, rise 0 and no additional damage.
        if let Some(origin) = out.struck {
            note(3);
            hurt.record_hit(origin, 4);
        }
        if let Some(yaw) = out.shove {
            hurt.record_knockback(yaw, 2, 0);
        }
    }

    /// A pool slot for a dropped currency actor: the first destroyed one, else a new one at the end.
    #[inline(always)]
    pub(super) fn free_slot(&self) -> Option<usize> {
        self.actors[..self.len].iter().position(|a| a.lifecycle == Lifecycle::Destroyed)
            .or_else(|| (self.len < MAX_ACTORS).then_some(self.len))
    }

    /// Put a dropped currency actor in `slot`. Collected ones start in their pick-up flight.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub(super) fn place_drop(&mut self, slot: usize, kind: u8, pos: [i32; 3], yaw: i16, origin: Origin) {
        let mut actor = Actor::EMPTY;
        actor.entry.id = EN_ITEM00;
        actor.entry.params = u16::from(kind);
        forest::item00_init(&mut actor);
        // Actor_Spawn initializes shape yaw at 0; the native random yaw belongs only to movement, not the spinning mesh.
        actor.entry.rot_y = yaw;
        actor.meta.kind = Kind::Rupee;
        actor.profile = Some(ProfileKind::RuntimeItem00);
        actor.lifecycle = Lifecycle::Alive;
        actor.active = true;
        let (owner, motion) = origin.place(kind, pos, self.current_room, slot, &mut self.placed_len);
        actor.home_room = owner;
        actor.store_drop_motion(motion);
        crate::collectible::count_spawn(kind);
        let generation = self.next_generation();
        self.generations[slot] = generation;
        self.attention_priorities[slot] = 0;
        self.focus_positions[slot] = pos.map(|v| v << 8);
        self.categories.remove(slot as u8);
        self.actors[slot] = actor;
        assert!(self.categories.prepend(slot as u8, 7));
        self.len = self.len.max(slot + 1);
    }
}

impl ActorSystem {
    /// A drop of `kind` (a rupee or the heart, `collectible`) waiting for the next currency pass, as the Wonder Items queue theirs.
    #[inline(always)]
    pub(super) fn queue_drop(&mut self, kind: u8, pos: [i32; 3]) {
        if let Some(slot) = props().drops.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(PendingDrop { pos, kind, count: 1, auto: false });
        }
    }
}
