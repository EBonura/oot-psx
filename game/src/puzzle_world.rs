//! The Deku Tree's puzzle actors (oot-puzzles lane), one set per room, run by the Door owner through one typed root.
//!
//! `Obj_Syokudai` (`z_obj_syokudai.c`): the torches. The torch keeps one signed timer (`lit_timer`): 0 unlit, -1 lit for good,
//! above 0 the ticks a lit timed torch has left. A burning Deku Stick lights a torch that can be lit and a lit torch lights a stick;
//! both touches are `ItemHits::flame_exchange` (the items' side of the contract). The scene's switch flags and the count of lit
//! torches of the room are the torch's own state (`sLitTorchCount` in the original is one static shared by every torch).
//! The scene consumes the flame's point light. The stand queues its OC displacement against the same body registration as
//! other immovable actors. A lit stand refreshes a fire loop. None of these stands lie beneath a water surface
//! (room 3 has the only overlapping water, at least 50 units below the base).
#[path = "torch_scroll.rs"]
mod torch_scroll;
use crate::{actors::Oact, item_hits::{FireTouch, ItemHits}, prm::Prm, save::ActiveSceneFlags, vram::TexSlot};
use psx_gte::math::Mat3I16;

pub const SYOKUDAI_ID: u16 = 0x5e;
/// Torches a room can have (room 3 has five).
pub const MAX_TORCHES: usize = 5;

#[derive(Clone, Copy)]
pub struct Torch {
    pub pos: [i32; 3],
    pub yaw: i16,
    pub params: u16,
    /// 0 unlit, -1 lit for good, above 0 the ticks left.
    pub lit_timer: i16,
    /// The flame's light this tick (`Lights_PointSetColorAndRadius`: yellow, `Rand_ZeroOne() * 127 + 128`), see [`Torch::light`].
    pub glow: u8,
    scroll: u8,
}

impl Torch {
    /// `ObjSyokudai_Init`.
    fn new(pos: [i32; 3], yaw: i16, params: u16, flags: &ActiveSceneFlags) -> Self {
        let torch_type = (params >> 12) & 0xf;
        let always = params & 0x400 != 0;
        let by_switch = torch_type != 2 && flags.switch((params & 0x3f) as u8).unwrap_or(false);
        // The original chooses a random starting tick from 0..19. A stable
        // per-placement phase keeps repeat play deterministic.
        let scroll = ((pos[0] ^ pos[2]).unsigned_abs() % 20) as u8;
        Self { pos, yaw, params, scroll, lit_timer: if always || by_switch { -1 } else { 0 }, glow: 0 }
    }

    fn count(&self) -> i32 {
        i32::from((self.params >> 6) & 0xf)
    }

    fn torch_type(&self) -> u16 {
        (self.params >> 12) & 0xf
    }

    fn switch(&self) -> u8 {
        (self.params & 0x3f) as u8
    }

    /// The flame's point light (`ObjSyokudai_Init` inserts it 70 over the stand; `ObjSyokudai_Update` sets it): position, radius
    /// (200, shrinking over a timed torch's last 20 ticks; 0 unlit) and colour, as every skeleton draw binds it (room.rs).
    pub fn light(&self) -> ([i32; 3], i32, (u8, u8, u8)) {
        let t = i32::from(self.lit_timer);
        let radius = if t < 0 || t >= 20 { 200 } else { t * 10 };
        ([self.pos[0], self.pos[1] + 70, self.pos[2]], if t == 0 { 0 } else { radius }, (self.glow, self.glow, 0))
    }
}

#[derive(Clone, Copy)]
pub struct Set {
    pub torches: [Option<Torch>; MAX_TORCHES],
    /// `sLitTorchCount`: the timed torches of the room that burn now.
    pub lit_count: i32,
    /// Torches lit now (bit per torch) and the ignitions so far (a stick caught fire from a lit torch, or a torch from a stick:
    /// `NA_SE_EV_FLAME_IGNITION`), for the journeys.
    pub lit_mask: u8,
    pub ignitions: u16,
    /// The flames' flicker: one 16-bit LCG step per lit torch and tick stands in for `Rand_ZeroOne`.
    pub flicker: u16,
}

impl Set {
    pub const EMPTY: Self = Self { torches: [None; MAX_TORCHES], lit_count: 0, lit_mask: 0, ignitions: 0, flicker: 0 };
}

/// What the draw needs besides the set, passed by reference so the op stays small (it sits in the frame of every caller).
pub struct DrawArgs<'a, 'b> {
    pub torch: &'a Prm<'b>,
    pub torch_slots: &'a [TexSlot],
    pub flame: &'a Prm<'b>,
    pub flame_slots: &'a [TexSlot],
    /// The room bundle's golden and timed stands (`gGoldenTorchDL`, `gTimedTorchDL`), when the room has them.
    pub golden: Option<(&'a Prm<'b>, &'a [TexSlot])>,
    pub timed: Option<(&'a Prm<'b>, &'a [TexSlot])>,
    pub camera: &'a Mat3I16,
    pub camera_t: [i32; 3],
    pub camera_yaw: i16,
}

pub enum Op<'a, 'b> {
    /// Build the room's torches from its placements.
    Init { set: &'a mut Set, placements: &'a Oact<'b>, flags: &'a ActiveSceneFlags },
    /// `ObjSyokudai_Update` of every torch of the room.
    /// Queue the stand collision for Link's movement using his last published cylinder.
    Tick { set: &'a mut Set, hits: &'a mut ItemHits, flags: &'a mut ActiveSceneFlags, link: &'a mut crate::player::Player },
    /// `ObjSyokudai_Draw`.
    Draw { set: &'a Set, args: &'a DrawArgs<'a, 'b> },
}

#[inline(always)]
pub fn run(op: Op<'_, '_>) {
    match op {
        Op::Init { set, placements, flags } => init(set, placements, flags),
        Op::Tick { set, hits, flags, link } => { tick(set, hits, flags, link); push_out(set, link); }
        Op::Draw { set, args } => draw(set, args),
    }
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[optimize(size)]
fn init(set: &mut Set, placements: &Oact<'_>, flags: &ActiveSceneFlags) {
    *set = Set::EMPTY;
    let mut count = 0;
    for entry in placements.entries() {
        if entry.id == SYOKUDAI_ID && count < MAX_TORCHES {
            set.torches[count] = Some(Torch::new(entry.pos(), entry.rot_y, entry.params, flags));
            count += 1;
        }
    }
}

#[inline(never)]
// In the Door image, its only caller: the Door image has about 7 KB before the Deku Tree workspace jumps a 64 KB window
// (the build's window-slack line), and the resident image is the tighter budget now (pad spare, docs/resident-headroom).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[optimize(size)]
fn tick(set: &mut Set, hits: &mut ItemHits, flags: &mut ActiveSceneFlags, link: &crate::player::Player) {
    let mut lit_mask = 0u8;
    let mut ignited = false;
    let mut lit_count = set.lit_count;
    for (index, slot) in set.torches.iter_mut().enumerate() {
        let Some(torch) = slot else { continue };
        torch.scroll = torch.scroll.wrapping_add(1);
        let scale = torch.count();
        let count = if scale == 10 { 24 } else { scale };
        let kind = torch.torch_type();
        let switch = torch.switch();
        if torch.params & 0x400 != 0 {
            torch.lit_timer = -1;
        }
        if count != 0 {
            if flags.switch(switch).unwrap_or(false) {
                if torch.lit_timer == 0 {
                    torch.lit_timer = -1;
                    if kind == 0 {
                        // A golden torch the switch lit: OnePointCutscene_Attention.
                        crate::onepoint::attention(crate::onepoint::CAT_PROP, torch.pos, torch.yaw, None);
                    }
                } else if torch.lit_timer > 0 {
                    torch.lit_timer = -1;
                }
            } else if torch.lit_timer < 0 {
                torch.lit_timer = 20;
            }
        }
        let refresh = if kind == 0 { 0 } else { (scale * 50 + 100) as i16 };
        match hits.flame_exchange(torch.pos, &mut torch.lit_timer, refresh) {
            FireTouch::None => {}
            FireTouch::StickLit => ignited = true,
            FireTouch::LightTorch => {
                ignited = true;
                if count == 0 {
                    torch.lit_timer = -1;
                    if kind != 2 {
                        let _ = flags.set_switch(switch, true);
                        crate::onepoint::attention(crate::onepoint::CAT_PROP, torch.pos, torch.yaw, None);
                    }
                } else {
                    lit_count += 1;
                    if lit_count >= count {
                        // The last torch of the room's count: the switch, and the attention shot on this torch.
                        let _ = flags.set_switch(switch, true);
                        crate::onepoint::attention(crate::onepoint::CAT_PROP, torch.pos, torch.yaw, None);
                        torch.lit_timer = -1;
                    } else {
                        torch.lit_timer = refresh + 10;
                    }
                }
            }
        }
        if torch.lit_timer > 0 {
            torch.lit_timer -= 1;
            if torch.lit_timer == 0 && kind != 0 {
                lit_count -= 1;
            }
        }
        if torch.lit_timer != 0 {
            lit_mask |= 1 << index;
            set.flicker = set.flicker.wrapping_mul(25173).wrapping_add(13849);
            torch.glow = 128 + (set.flicker >> 9) as u8;
        }
    }
    if lit_mask != 0 {
        // ObjSyokudai_Update refreshes NA_SE_EV_TORCH after the timer decrements.
        // The held mixer has one slot per ID. Follow the closest burning stand
        // instead of letting the last entry in the room list override its pan.
        let listener = link.pos_units();
        let mut nearest = i32::MAX;
        let mut source = [0; 3];
        for t in set.torches.iter().flatten() {
            if t.lit_timer == 0 { continue; }
            let dx = t.pos[0] - listener[0];
            let dy = t.pos[1] - listener[1];
            let dz = t.pos[2] - listener[2];
            // The entire dungeon spans fewer than 6000 units per axis.
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 < nearest {
                nearest = d2;
                source = t.pos;
            }
        }
        let (gain, pan) = crate::river_sound::listen(source, listener, crate::river_sound::listener_yaw() as i16);
        crate::sfx::hold_at(0x2831, gain, pan);
    }
    set.lit_count = lit_count;
    set.lit_mask = lit_mask;
    set.ignitions = set.ignitions.wrapping_add(u16::from(ignited));
    if ignited {
        // `NA_SE_EV_FLAME_IGNITION` (ObjSyokudai_Update: a torch lit, or a stick lit at it).
        crate::sfx::play_id(0x2822);
    }
}

/// CollisionCheck_SetOCvsOC uses the registered cylinders before actor updates.
/// Contacts add to displacement without moving the center seen by later pairs.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[optimize(size)]
fn push_out(set: &Set, link: &mut crate::player::Player) {
    let body = link.body_cylinder();
    for torch in set.torches.iter().flatten() {
        link.queue_oc_displacement(body.torch_stand_oc(torch.pos));
    }
}

/// The flame's scale in Q12 (0.0027 is 11 in Q12; the original multiplies a factor of 1.0 down to 0.0 around it).
const FLAME_UNIT: i32 = 11;

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[optimize(size)]
fn draw(set: &Set, args: &DrawArgs<'_, '_>) {
    let DrawArgs { torch, torch_slots, flame, flame_slots, golden, timed, camera, camera_t, camera_yaw } = *args;
    for slot in set.torches.iter().flatten() {
        // `ObjSyokudai_Draw`: the stand of the torch's type (golden 0, timed 1, wooden 2), scale 1; the golden and timed stands come with the room's bundle.
        let stand = match slot.torch_type() { 2 => Some((torch, torch_slots)), 0 => golden, 1 => timed, _ => None };
        if let Some((model, slots)) = stand {
            crate::room::render_actor_axes(model, slots, camera, camera_t, slot.pos, slot.yaw, [4096; 3], 0);
        }
        if slot.lit_timer == 0 {
            continue;
        }
        // `timerMax`, then the flame's factor: it grows in over the first 10 ticks after a timer is topped up and
        // shrinks over the last 20.
        let timer_max = slot.count() * 50 + 100;
        let timer = i32::from(slot.lit_timer);
        let factor = if timer > timer_max {
            (timer_max - timer + 10) * 4096 / 10
        } else if timer > 0 && timer < 20 {
            timer * 4096 / 20
        } else {
            4096
        };
        let scale = (factor * FLAME_UNIT) >> 12;
        let at = [slot.pos[0], slot.pos[1] + 52, slot.pos[2]];
        let phase = torch_scroll::frame(slot.scroll);
        let frame = if phase < flame.num_textures as usize { phase } else { 0 };
        let slots = flame_slots.get(frame..).unwrap_or(flame_slots);
        crate::room::render_actor_axes(flame, slots, camera, camera_t, at, camera_yaw.wrapping_add(0x8000u16 as i16),
            [scale, scale, scale], 0);
    }
}
