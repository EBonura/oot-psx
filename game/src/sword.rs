//! Bounded child Kokiri Sword action from z_player.c and z_player_lib.c.
//! The bank is loaded after the prologue; no body meshes or earlier clips move.

use psx_math::Wide;
use crate::fixed::ONE;
use crate::player::{AnimPlayer, Player};
use crate::skeleton::{Pose, Skm};
use crate::sword_collision::{Point, Sweep};

pub struct Bank<'a> {
    pub held: Skm<'a>,
    pub sheathed: Skm<'a>,
}

/// Scoped input loan consumed at the native lower-action handler boundary.
pub struct Tick<'a,'b> {
    pub sword:&'a mut Sword,
    pub bank:&'a Bank<'b>,
    pub edges:u16,
    pub buttons:[u8; 4],
    pub stick:&'a crate::player_items::Stick,
    /// B is down this tick (`cur.button & BTN_B`): the combo timer, the spin charge.
    pub held:bool,
    pub equipped:bool,
    pub gameplay_owned:bool,
    pub targeting:bool,
    pub hostile:bool,
    /// The room is not an interior (`ROOM_TYPE_INDOORS` blocks the jump slash and the hops).
    pub outdoors:bool,
}

#[path = "blade_damage.rs"]
mod blade_damage;
pub use blade_damage::*;

/// One-tick events of the sword's frame for the caller (sounds, Link's intangibility): read and cleared by [`Sword::take_events`].
pub const EV_SPIN_RELEASE: u8 = 1;
pub const EV_JUMP_LAUNCH: u8 = 2;

/// First clip of the child sword moves in the universal clip bank (`oot-extract`'s `sword_move_specs`).
pub const MOVES: u8 = 48;
const FWD_COMBO: u8 = 48;
const RIGHT_COMBO: u8 = 50;
const LEFT_COMBO: u8 = 52;
const STAB_COMBO: u8 = 54;
const CHARGE_START: u8 = 56;
const CHARGE_WAIT: u8 = 57;
const CHARGE_END: u8 = 58;
const SPIN: u8 = 59;
const BIG_SPIN: u8 = 61;
const JUMP_SLASH: u8 = 63;
const JUMP_HIT: u8 = 64;
const JUMP_END: u8 = 65;
/// `gPlayerAnim_link_fighter_Lpower_jump_kiru_end`: the recovery `Player_Action_808502D0` keeps for animation type 3 (the Deku Stick).
const JUMP_END_LONG: u8 = 98;
/// `gPlayerAnim_link_fighter_fighter2long`, the change between the sword and the Deku Stick (`sItemChangeInfo` `PLAYER_ITEM_CHG_4`).
const STICK_CHANGE: u8 = 99;
/// `NA_SE_IT_SWORD_PICKOUT`.
const SFX_PICKOUT: u16 = 0x1803;
const CHARGE_START_RIGHT: u8 = 72;
/// The hostile lock-on recoveries (`D_80854190`'s third clip): the combo finishers', then the spins' (one for both).
const FWD_COMBO_R: u8 = 73;
const RIGHT_COMBO_R: u8 = 74;
const LEFT_COMBO_R: u8 = 75;
const STAB_COMBO_R: u8 = 76;
const SPIN_R: u8 = 77;
/// The walking charge's loops (`D_80854370`, `D_80854378`); 29 walk units make one loop of 21 frames (`unk_868 * 21 / 29`).
const CHARGE_WALK: u8 = 81;
const CHARGE_SIDE_WALK: u8 = 82;
/// `func_80842D20`'s `D_808545CC` (the one-handed pair): the rebound off a hard collider, and the hostile lock-on's.
const REBOUND: u8 = 92;
const REBOUND_R: u8 = 93;
/// Gate receipt of the last wall test (`scenecheck`): [0] tests run (u8) | blade active << 8 | `meleeWeaponAnimation` << 16 | swing frame
/// << 24; [1] the blade tip x | y << 16 (i16 units); [2] its z | the line's far end y << 16; [3] the far end x | z << 16; [4] hit |
/// floor type << 8 | material << 16; [5] the rebound's effects, read after every tick's `wall_rebound`: live spark effects (`shield_particles`)
/// | the greatest spark timer << 8 | the rumble motor's level << 16 | its frames of full strength left << 24; [6] the hard-collider rebound,
/// read at the same time: rebounds begun (u8) | the sword's phase << 8 | its clip << 16 | the clip's whole frame << 24; [7] the hit marks
/// (`hit_mark`): live marks | the newest one's texture index << 8 | its kind << 16 | marks spawned (u8) << 24.
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_WALL_PROBE: [u32; 8] = [0; 8];

/// Clips the universal bank holds with the sword moves: 48 older ones (the lift's six last), 25 moves, 8 hostile recoveries
/// (the hops' three are `player_hop.rs`'s) and the two walking charge loops (they end at 83), then the eight slope clips
/// (`player_slope.rs`), the short chest opening's kick (`actors/chest_motion.rs`), the two rebound clips ([`REBOUND`]), the walk-off hang's four and the stick's jump slash recovery ([`JUMP_END_LONG`]).
pub const CLIP_BANK_ANIMS: u8 = 101;
/// The end of the sword moves in the bank.
#[cfg(test)]
const MOVES_END: u8 = 83;

/// `PLAYER_MWA_*` of the child (one-handed) rows that `func_80837948` counts: the selector's values, and the finisher two above each.
const M_FORWARD: u8 = 0;
const M_STICK: u8 = 1;
const M_STICK_COMBO: u8 = 3;
const HELD_CLIPS: u8 = 19;
const M_RIGHT: u8 = 4;
const M_LEFT: u8 = 8;
const M_STAB: u8 = 12;
const M_JUMP_START: u8 = 17;
const M_JUMP_FINISH: u8 = 19;
const M_SPIN: u8 = 24;
/// `SurfaceType_GetMaterial` values the wall rebound tells apart (`SURFACE_MATERIAL_WOOD`, `SURFACE_MATERIAL_DIRT_SOFT`).
const SURFACE_MATERIAL_WOOD: u32 = 10;
const SURFACE_MATERIAL_DIRT_SOFT: u32 = 11;
const M_BIG_SPIN: u8 = 26;
/// `func_80844E3C` charges 0.02 a tick; a spin released at 0.85 or more is the big one, a charge under 0.1 can still be cancelled.
const CHARGE_STEP: i32 = ONE / 50;
const CHARGE_BIG: i32 = 85 * ONE / 100;
const CHARGE_SETTLED: i32 = ONE / 10;

/// One row of `D_80854190` for the child: swing clip, its two recoveries (plain, hostile lock-on), first and last blade frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row { clip: u8, end: u8, hostile_end: u8, first: u8, last: u8 }
#[inline(always)]
const fn row(mwa: u8) -> Row {
    match mwa {
        M_FORWARD => Row { clip: 3, end: 4, hostile_end: 5, first: 1, last: 4 },
        M_STICK => Row { clip: 13, end: 14, hostile_end: 15, first: 1, last: 4 },
        M_STICK_COMBO => Row { clip: 16, end: 17, hostile_end: 18, first: 1, last: 7 },
        2 => Row { clip: FWD_COMBO, end: FWD_COMBO + 1, hostile_end: FWD_COMBO_R, first: 0, last: 5 },
        M_RIGHT => Row { clip: 1, end: 2, hostile_end: 12, first: 1, last: 4 },
        6 => Row { clip: RIGHT_COMBO, end: RIGHT_COMBO + 1, hostile_end: RIGHT_COMBO_R, first: 2, last: 8 },
        M_LEFT => Row { clip: 6, end: 7, hostile_end: 8, first: 0, last: 4 },
        10 => Row { clip: LEFT_COMBO, end: LEFT_COMBO + 1, hostile_end: LEFT_COMBO_R, first: 0, last: 6 },
        M_STAB => Row { clip: 9, end: 10, hostile_end: 11, first: 0, last: 3 },
        14 => Row { clip: STAB_COMBO, end: STAB_COMBO + 1, hostile_end: STAB_COMBO_R, first: 1, last: 9 },
        M_JUMP_START => Row { clip: JUMP_SLASH, end: JUMP_HIT, hostile_end: JUMP_HIT, first: 1, last: 11 },
        M_JUMP_FINISH => Row { clip: JUMP_HIT, end: JUMP_END, hostile_end: JUMP_END, first: 1, last: 2 },
        M_SPIN => Row { clip: SPIN, end: SPIN + 1, hostile_end: SPIN_R, first: 0, last: 12 },
        _ => Row { clip: BIG_SPIN, end: BIG_SPIN + 1, hostile_end: SPIN_R, first: 0, last: 16 },
    }
}

/// D_80854190 first strikes (`func_80837818`); the combo finisher, spin and jump rows are chosen by the counter and the charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Attack { Right = M_RIGHT, Forward = M_FORWARD, Left = M_LEFT, Stab = M_STAB }

// Rows: neutral, forward, left, back, right. Columns: free, Z-targeting.
// The action that reads this table is resident only with the Player overlay.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.rodata")]
static FIRST_ATTACK: [[Attack; 2]; 5] = [
    [Attack::Right, Attack::Forward],
    [Attack::Forward, Attack::Stab],
    [Attack::Right, Attack::Right],
    [Attack::Right, Attack::Right],
    [Attack::Left, Attack::Left],
];

impl Attack {
    #[inline(always)]
    pub fn select(direction: i8, targeting: bool) -> Option<Self> {
        let row = usize::from((direction as u8).wrapping_add(1));
        Some(FIRST_ATTACK.get(row)?[usize::from(targeting)])
    }
    #[inline(always)]
    const fn mwa(self) -> u8 { self as u8 }
    #[inline(always)]
    fn clips(self, hostile: bool) -> (usize, usize, i32, i32) {
        let r = row(self.mwa());
        (r.clip as usize, if hostile { r.hostile_end } else { r.end } as usize, r.first as i32, r.last as i32)
    }
}

impl<'a> Bank<'a> {
    #[optimize(size)]
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.get(..4)? != b"SWB1" {
            return None;
        }
        let held_len = psx_math::le::get_u32(bytes, 4)? as usize;
        let sheath_len = psx_math::le::get_u32(bytes, 8)? as usize;
        let split = 12usize.checked_add(held_len)?;
        let end = split.checked_add(sheath_len)?;
        if end != bytes.len() {
            return None;
        }
        let held = Skm::new(bytes.get(12..split)?)?;
        let sheathed = Skm::new(bytes.get(split..end)?)?;
        if held.num_limbs != 21 || sheathed.num_limbs != 21 || !matches!(held.num_anims, 3 | 13 | HELD_CLIPS) {
            return None;
        }
        if held.num_textures != 4 || sheathed.num_textures != 2 {
            return None;
        }
        if !held.has_blade_coordinates() || sheathed.has_blade_coordinates() {
            return None;
        }
        // The three supported banks share the same prefix. Validate every
        // descriptor and both endpoints, including both stick recoveries.
        const FRAMES: [u8; HELD_CLIPS as usize] = [
            20,5,9, 5,8,9,5,12,18,4,9,9,8, 5,9,10,8,11,11,
        ];
        for (index, (desc, count)) in held.anims().iter().zip(FRAMES).enumerate() {
            if desc.frame_count != u16::from(count)
                || held.frame(index, 0).is_none()
                || held.frame(index, usize::from(count)-1).is_none()
            {
                return None;
            }
        }
        Some(Self { held, sheathed })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Sheathed,
    Drawing,
    Held,
    Slash,
    Recover,
    Putaway,
    /// `Player_Action_80844E68`: B held after a swing, the blade drawn back (start clip, then the wait loop).
    Charge,
    /// `func_80844D68`: B let go before the charge settled.
    ChargeEnd,
    /// `Player_Action_80844AF4`: the jump slash in the air, the blade live from frame 6.
    JumpAir,
    /// `Player_Action_808505DC` (`func_80842D20`): Link recoils from a blade that bounced off a hard collider; from the clip's frame 6
    /// it is the idle action the clip ends in (`func_80839FFC`). Last: the journeys read the phase number.
    Rebound,
}

pub struct Sword {
    pub phase: Phase,
    pub animation: AnimPlayer,
    pub in_hand: bool,
    pub collider_active: bool,
    pub sweeps: [Sweep; 2],
    /// meleeWeaponInfo[0], valid for exactly the same draw as the two AT sweeps.
    wall_line: [Point; 2],
    /// The universal clip bank's view (the moves from clip 48); `None` leaves the four first strikes only.
    pub moves: Option<Skm<'static>>,
    /// Inputs of this tick the Player block fills before the Action stage runs (`b_pressed`: B's edge, while gameplay owns the pad).
    pub b_held: bool,
    pub b_pressed: bool,
    pub equipped: bool,
    pub grounded: bool,
    stick_forward: bool,
    spin_hint: bool,
    previous_root: [i32; 2],
    finish_yaw: Option<i16>,
    /// `meleeWeaponAnimation` of the swing being played, and of the last one begun (`func_80837948` compares them).
    mwa: u8,
    last_mwa: u8,
    #[cfg(feature = "guard-stab")]
    quad_damage: u32,
    #[cfg(feature = "guard-stab")]
    pub guarded: bool,
    #[cfg(feature = "guard-stab")]
    pub guard_break: bool,
    /// `unk_845`: consecutive swings of one kind; the third is the finisher.
    combo: u8,
    /// `unk_844`: 8 on each swing, counting down while B is held (a charge starts at 1), negated and counting up when it is let go.
    timer: i8,
    /// `unk_858` (Q12) and `actionVar2` of the charge.
    charge: i32,
    charge_av: i8,
    /// PLAYER_STATE1_CHARGING_SPIN_ATTACK from the last Player action.
    /// Camera and item offers see it immediately. Z-targeting reads it
    /// before Player_UpdateCommon clears the bit for the next action.
    pub charging_spin: bool,
    /// `PLAYER_STATE2_30`: the forward lunge on the swing's first frame.
    impulse: bool,
    hostile: bool,
    motion_started: bool,
    lower_action_pending: bool,
    air_ticks: u8,
    /// The move is the Deku Stick's (no draw or put-away, no charge, the stick's damage and length), and the stick's `unk_85C`.
    pub stick: bool,
    pub stick_length: i32,
    events: u8,
    /// The walking charge (`Player_Action_80845000` forward and back, `Player_Action_80845308` to the side): 0 standing, 1, 2;
    /// `unk_868`, the walk phase (Q12, 29 a loop); this tick's stick target as the Player read it (speed Q12, yaw, `func_80840058`'s class).
    walking: u8,
    walk: i32,
    walk_target: (i32, i16, i8),
    pub(crate) charge_facing: Option<i16>,
    charge_turn: i16,
    /// Moves begun (`func_80837948` calls), for the journeys; and the last B press the Player saw (bit 0 free, 1 ordinary, 2 a chain, 3 taken).
    begun: u32,
    pub press_seen: u8,
    /// Rebounds begun ([`Self::rebound`]), for the journeys.
    rebounds: u8,
}

impl Sword {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Sheathed,
            animation: AnimPlayer::new(),
            in_hand: false,
            collider_active: false,
            sweeps: [Sweep::new(), Sweep::new()],
            wall_line: [[crate::nf::W::ZERO; 3]; 2],
            moves: None,
            b_held: false,
            b_pressed: false,
            equipped: false,
            grounded: true,
            stick_forward: false,
            spin_hint: false,
            previous_root: [-36, 0],
            finish_yaw: None,
            mwa: M_RIGHT,
            last_mwa: 0xFF,
            // D_80854650 initializes both quads even before a normal attack.
            #[cfg(feature = "guard-stab")]
            quad_damage: DMG_SLASH_KOKIRI,
            #[cfg(feature = "guard-stab")]
            guarded: false,
            #[cfg(feature = "guard-stab")]
            guard_break: false,
            combo: 0,
            timer: 0,
            charge: 0,
            charge_av: 0,
            charging_spin: false,
            impulse: false,
            hostile: false,
            motion_started: false,
            lower_action_pending: false,
            air_ticks: 0,
            stick: false,
            stick_length: ONE,
            events: 0,
            walking: 0,
            walk: 0,
            walk_target: (0, 0, 0),
            charge_facing: None,
            charge_turn: 0,
            begun: 0,
            press_seen: 0,
            rebounds: 0,
        }
    }

    /// The journeys' view (`OOT_SWORD_MOVE`): clip | mwa << 8 | combo << 16 | stick << 24, charge | walking << 16, moves begun.
    #[inline(always)]
    pub fn probe(&self) -> [u32; 3] {
        [u32::from(self.animation.anim) | u32::from(self.mwa) << 8 | u32::from(self.combo) << 16 | u32::from(self.stick) << 24,
            (self.charge as u32 & 0xFFFF) | u32::from(self.walking) << 16, self.begun & 0xFFFF | u32::from(self.press_seen) << 24]
    }

    /// This tick's events ([`EV_SPIN_RELEASE`], [`EV_JUMP_LAUNCH`]), cleared.
    #[inline(always)]
    pub fn take_events(&mut self) -> u8 { core::mem::take(&mut self.events) }

    /// The blade quads' damage flags for the move in progress (`func_80837948`: the jump slash rows take `D_80854488`'s second column).
    #[inline(always)]
    pub fn dmg_flags(&self) -> u32 {
        let jump = (16..=19).contains(&self.mwa);
        #[cfg(feature = "guard-stab")]
        if self.mwa == M_STAB && matches!(self.phase,Phase::Held | Phase::Sheathed) {
            return self.quad_damage;
        }
        match (self.stick, jump) { (true, false) => DMG_DEKU_STICK, (true, true) => DMG_JUMP_MASTER, (false, true) => DMG_JUMP_KOKIRI, _ => DMG_SLASH_KOKIRI }
    }

    /// `func_80833A20` as the blade turns on: the item sound and Link's voice (0: none). Spins: the voice only (`NA_SE_VO_LI_SWORD_L`);
    /// the third swing of a kind (`unk_845 >= 3`): `NA_SE_IT_SWORD_SWING_HARD` with it; the jump slash rows: no voice.
    #[inline(always)]
    pub fn blade_sounds(&self) -> (u16, u16) {
        let (item, voice) = if self.mwa >= M_SPIN { (0, crate::sfx_ids::NA_SE_VO_LI_SWORD_L_KID) }
            else if self.combo >= 3 { (crate::sfx_ids::NA_SE_IT_SWORD_SWING_HARD, crate::sfx_ids::NA_SE_VO_LI_SWORD_L_KID) }
            else { (crate::sfx_ids::NA_SE_IT_SWORD_SWING, crate::sfx_ids::NA_SE_VO_LI_SWORD_N_KID) };
        (item, if (16..=19).contains(&self.mwa) { 0 } else { voice })
    }

    /// The Player's stick for the walking charge: `Player_GetMovementSpeedAndYaw` (linear) and `func_80840058` (1 forward or back, -1 to the side, 0 none).
    #[inline(always)]
    pub fn set_walk_target(&mut self, speed: i32, yaw: i16, class: i8) { self.walk_target = (speed, yaw, class); }

    /// Link walks while he charges: the Player keeps his speed instead of stopping him.
    #[inline(always)]
    pub fn charge_walking(&self) -> bool { self.phase == Phase::Charge && self.walking != 0 }

    /// Player_UpdateZTargeting reads last tick's bit at z_player.c:11718,
    /// before Player_UpdateCommon clears it at 11963.
    #[inline]
    pub fn take_charge_for_targeting(&mut self) -> bool {
        core::mem::take(&mut self.charging_spin)
    }

    /// Legacy neutral untargeted caller; production uses press_selected.
    pub fn press(
        &mut self,
        bank: &Bank,
        equipped: bool,
        ordinary_idle: bool,
        neutral: bool,
        targeting: bool,
    ) -> bool {
        if !equipped || !ordinary_idle || !neutral || targeting {
            return false;
        }
        self.press_selected(bank,equipped,ordinary_idle,-1,false,false,false)
    }

    /// The skeleton that owns the clip being played: the sword bank's, or the clip bank's for a move.
    #[inline(always)]
    pub fn skm<'b>(&'b self, bank: &'b Bank<'_>) -> &'b Skm<'b> {
        match &self.moves { Some(moves) if self.animation.anim >= MOVES => moves, _ => &bank.held }
    }
    #[inline(always)]
    fn has_moves(&self) -> bool { self.moves.as_ref().map_or(false, |m| m.num_anims == CLIP_BANK_ANIMS) }
    #[inline(always)]
    fn clip_skm<'b>(&self, bank: &'b Bank<'_>, clip: u8) -> Skm<'b> {
        match &self.moves { Some(moves) if clip >= MOVES => *moves, _ => bank.held }
    }

    /// A recovering swing or a released charge takes B again in the idle action.
    /// Player_UpdateCommon clears sUseHeldItem before Player_Action_808502D0.
    /// Its final Handler_7 has no item update, and func_8083BB20 only checks
    /// the raw B edge for non-player actors. Link needs a fresh recovery press.
    #[inline(always)]
    pub fn can_chain(&self) -> bool {
        matches!(self.phase, Phase::Recover | Phase::ChargeEnd) || self.rebound_idle()
    }

    /// Uses Player's actual four-sample direction classification, not raw axes.
    /// A legacy three-clip bank cannot silently substitute the right slash. `spin`: `Player_CanSpinAttack`.
    /// The caller checked the assignment. B draws or uses the sword, C reuses the stick.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub fn press_selected(&mut self, bank:&Bank, b:bool, ordinary:bool,
        direction:i8, targeting:bool, hostile:bool, spin:bool)->bool {
        if !ordinary || (self.busy() && !self.can_chain()) {return false;}
        let Some(attack)=Attack::select(direction,targeting) else{return false;};
        if !b && bank.held.num_anims != HELD_CLIPS {return false;}
        if bank.held.num_anims == 3 && (attack != Attack::Right || hostile) {return false;}
        // Switch only after the action admitted B. A blocked input cannot
        // retire a lit weapon or interrupt a live stick swing.
        // The caller set `stick` to what the hands hold: B with the stick out changes back with the stick's clip.
        let from_stick = self.stick && b && self.has_moves();
        self.stick = !b;
        // func_80837818 forces forward then increments for a two-handed
        // weapon (Player_HoldsTwoHandedWeapon includes PLAYER_IA_DEKU_STICK).
        let mwa=if self.stick {M_STICK} else if spin&&self.has_moves() {M_SPIN} else {attack.mwa()};
        // func_80837818: a forward stick is the lunge (STATE2_30) whatever the target state.
        let lunge=direction==0&&mwa!=M_SPIN;
        self.hostile=hostile;
        if b && !self.in_hand {
            self.attack_after_draw(mwa,lunge);
            self.phase = Phase::Drawing;
            // sItemChangeTypes: from empty hands the sword's own draw (the bank's clip 0); from the stick -PLAYER_ITEM_CHG_4.
            let skm = self.clip_skm(bank, if from_stick { STICK_CHANGE } else { 0 });
            self.animation.play_once_speed(&skm, if from_stick { STICK_CHANGE } else { 0 }, -(12 * ONE / 5));
            self.animation.frame = self.animation.length - ONE;
            self.animation.end_frame = 0;
        } else {
            self.begin(bank,mwa,true,lunge);
        }
        true
    }

    /// The first swing waits for the draw to reach its hand-over frame; it is chosen now.
    #[inline(always)]
    fn attack_after_draw(&mut self, mwa:u8, lunge:bool) { self.mwa=mwa; self.impulse=lunge; }

    /// A in a Z-target with the blade out (`Player_ActionHandler_10`, `func_8083BA90`): the jump slash. The Player launches Link.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub fn press_jump(&mut self, bank:&Bank, equipped:bool, ordinary:bool)->bool {
        let ready=matches!(self.phase,Phase::Held)||(self.stick&&self.phase==Phase::Sheathed);
        if !equipped || !ordinary || !self.has_moves() || !ready {return false;}
        self.begin(bank,M_JUMP_START,true,false);
        self.phase=Phase::JumpAir;
        self.air_ticks=0;
        // func_8083BA90: Link's voice as he leaves the ground.
        self.events|=EV_JUMP_LAUNCH;
        true
    }

    /// [`Self::begin_here`] for a press in Link's tick (the Player image).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    fn begin(&mut self, bank:&Bank, mwa:u8, defer_lower_action:bool, lunge:bool) {
        self.begin_here(bank,mwa,defer_lower_action,lunge);
    }

    /// [`Self::begin_here`] for a move the frame starts (a draw, a charge, the jump slash's landing: the Sword image).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    fn begin_frame(&mut self, bank:&Bank, mwa:u8, defer_lower_action:bool, lunge:bool) {
        self.begin_here(bank,mwa,defer_lower_action,lunge);
    }

    /// `func_80837948`: counts the swing, picks the clip and starts it.
    #[inline(always)]
    fn begin_here(&mut self, bank:&Bank, mwa:u8, defer_lower_action:bool, lunge:bool) {
        self.timer=8;
        self.begun=self.begun.wrapping_add(1);
        if mwa!=self.last_mwa || self.combo>=3 {self.combo=0;}
        self.combo+=1;
        let mut mwa=mwa;
        if self.combo>=3 {
            if self.has_moves() {mwa+=2;} else {self.combo=0;}
        }
        self.last_mwa=mwa;
        self.mwa=mwa;
        self.impulse=lunge;
        self.phase = Phase::Slash;
        #[cfg(feature = "guard-stab")]
        {
            // func_80837948 updates these only on a real melee swing. Equipping
            // a stick, kneeling and func_808428D8 all leave them untouched.
            self.quad_damage = self.dmg_flags();
        }
        // Handler_7 calls func_80837530 for an instant stick-circle spin.
        if mwa >= M_SPIN { self.charging_spin = true; }
        // Nearest Q12 speed makes the native 2/3 * 1.5 exactly one frame/tick.
        let clip=row(mwa).clip;
        {let m=self.clip_skm(bank,clip);self.animation.play_once_speed(&m, clip, 2731);}
        self.collider_active = false;
        self.motion_started = false;
        self.lower_action_pending=defer_lower_action;
        self.walking=0;
        // RESET_BY_AGE stores base translation in native Vec3s after0.64.
        self.previous_root = [-57*64/100,0];
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    fn start_slash(&mut self, bank: &Bank, defer_lower_action:bool) {
        let (mwa,lunge)=(self.mwa,self.impulse);
        self.begin_frame(bank,mwa,defer_lower_action,lunge);
    }

    /// Native positive item-get waits for this transition to finish.
    pub fn interrupt_for_damage(&mut self) {
        self.charging_spin=false;
        self.phase=if self.in_hand {Phase::Held}else{Phase::Sheathed};
        self.collider_active=false;
        for sweep in &mut self.sweeps {sweep.reset();}
    }

    /// Player_SetupWaitForPutAway (z_player.c:3754) replaces defense
    /// before starting the item change. Only a parented textbox drop
    /// takes this path. Immediate awards leave the shield alone.
    #[inline]
    pub fn begin_drop_putaway(&mut self, bank:&Bank, guard:&mut crate::shield_guard::Guard) {
        guard.cancel_for_body_hit();
        self.begin_putaway(bank);
    }

    pub fn begin_putaway(&mut self, bank: &Bank) -> bool {
        if self.phase == Phase::Sheathed {
            return true;
        }
        if self.phase != Phase::Held {
            return false;
        }
        self.phase = Phase::Putaway;
        self.animation.play_once_speed(&bank.held, 0, 6 * ONE / 5);
        false
    }

    pub fn ready_for_item_get(&self) -> bool {
        self.phase == Phase::Sheathed
    }

    /// One attempt after the sword returns to its sheath. A rejected offer
    /// or an interrupted putaway must not leave the pad permanently masked.
    #[inline]
    pub fn take_pending_chest(&self, pending:&mut bool) -> bool {
        if self.phase == Phase::Putaway { return false; }
        core::mem::take(pending) && self.ready_for_item_get()
    }

    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Sheathed | Phase::Held)
    }

    /// The swing in progress as `meleeWeaponAnimation` (`PLAYER_MWA_*`): the sign's cut follows it (kanban.rs `sCutTypes`).
    #[inline(always)]
    pub fn attack_code(&self) -> u8 {
        self.mwa
    }

    /// Inputs of the Player block for this tick: the stick (forward lunge on a released charge, `Player_CanSpinAttack`).
    #[inline(always)]
    pub fn set_stick(&mut self, forward:bool, spin:bool) { self.stick_forward=forward; self.spin_hint=spin; }

    pub fn weapon_active(&self) -> bool {
        self.collider_active
    }

    #[cfg(feature = "guard-stab")]
    pub(crate) fn begin_guard_stab(&mut self) {
        // func_808428D8 skips func_80837948, retaining both previous damage flags.
        self.mwa = M_STAB;
    }

    pub fn pose_root(&self) -> Option<([i16; 2], bool)> {
        if matches!(self.phase, Phase::Slash | Phase::Recover | Phase::Charge | Phase::ChargeEnd | Phase::JumpAir) {
            Some(([-57,0],false))
        } else {
            None
        }
    }

    /// UPDATE_XZ+ENABLE_MOVEMENT retains ordinary gravity/background checks.
    /// Root deltas move after the Player action, without overriding collision
    /// corrections accumulated by previous frames.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    pub fn apply_motion(&mut self, bank: &Bank, player: &mut Player) {
        if let Some(yaw) = self.finish_yaw.take() {
            player.shape_yaw = player.shape_yaw.wrapping_add(yaw);
            player.yaw = player.shape_yaw;
        }
        if self.phase == Phase::Rebound {
            // Player_Action_808505DC's Player_DecelerateToZero (R_DECELERATE_RATE 8); its clip plays with no movement flags, so the
            // root's motion stays in the pose ([`Self::pose_root`]) and does not move Link.
            fixed_step_speed(player, 8 * ONE);
            return;
        }
        if !matches!(self.phase, Phase::Slash | Phase::Recover) {
            return;
        }
        if self.phase==Phase::Slash {
            // Native frame-zero stab sets15, then the same action steps5 to10.
            // Collision/movement already ran; the next Player tick moves it.
            if !self.motion_started && self.impulse {player.speed_xz=15*ONE;self.impulse=false;}
            self.motion_started=true;
        }
        // Player_Action_808502D0's Math_StepToF(speedXZ, 0, 5), every tick of the swing (the Player action leaves the speed to it:
        // `swing_steps_speed`).
        fixed_step_speed(player,5*ONE);
        let Some(frame) = self.skm(bank).frame(
            self.animation.anim as usize,
            (self.animation.frame.max(0) >> 12) as usize,
        ) else {
            return;
        };
        let current = [i32::from(frame[0]), i32::from(frame[2])];
        let dx = current[0] - self.previous_root[0];
        let dz = current[1] - self.previous_root[1];
        let sin = crate::fixed::sin(player.shape_yaw);
        let cos = crate::fixed::cos(player.shape_yaw);
        player.pos[0] += crate::wdiv::div_wrap(Wide::mul(dx, cos).mul_add(dz, sin).times(256), 409600);
        player.pos[2] += crate::wdiv::div_wrap(Wide::mul(dz, cos).mul_sub(dx, sin).times(256), 409600);
        self.previous_root = current;
    }

    /// The swing steps Link's speed itself (`apply_motion`, Player_Action_808502D0), so the Player action leaves it alone.
    #[inline(always)]
    pub fn swing_steps_speed(&self) -> bool {
        matches!(self.phase, Phase::Slash | Phase::Recover | Phase::Rebound)
    }

    /// The rebound from its clip's frame 6 on (`Player_Action_808505DC` -> `func_80839FFC`): Link is in an idle action again, which
    /// takes B (`Player_ActionHandler_7`) while the clip plays out.
    #[inline(always)]
    fn rebound_idle(&self) -> bool {
        self.phase == Phase::Rebound && self.animation.frame >= 6 * ONE
    }

    /// `func_80842D20` for a blade that bounced off a hard collider (`AT_BOUNCED`, the Gossip Stone) in a swing before the spin rows:
    /// `func_80832440` ends the swing (`func_80832318`: the blade off) and `Player_Action_808505DC` plays `gPlayerAnim_link_fighter_rebound`,
    /// or `_reboundR` under a hostile lock-on, once at one frame a tick (`Player_AnimPlayOnceAdjusted`). Child Link holds no two-handed
    /// weapon, so the `_long` pair never plays. The clip is the frame's first (the next [`Self::advance`] does not step it). Without the
    /// universal clip bank the swing runs on. False when the swing does not rebound (the spin rows, `func_80842DF4`).
    #[inline(always)]
    fn rebound(&mut self) -> bool {
        if self.mwa >= M_SPIN || !matches!(self.phase, Phase::Slash | Phase::JumpAir) {
            return false;
        }
        self.rebounds = self.rebounds.wrapping_add(1);
        let Some(moves) = self.moves.filter(|m| m.num_anims == CLIP_BANK_ANIMS) else { return true };
        self.collider_active = false;
        for sweep in &mut self.sweeps { sweep.reset(); }
        self.finish_yaw = None;
        self.walking = 0;
        self.phase = Phase::Rebound;
        self.lower_action_pending = true;
        let clip = if self.hostile { REBOUND_R } else { REBOUND };
        self.animation.play_once_speed(&moves, clip, 2731);
        true
    }

    /// Collision follows each simulation tick even when presentation catches up
    /// several ticks at once. Inactive ticks still retire stale AT, without
    /// entering the temporary pose's stack frame.
    #[inline(always)]
    pub fn register_tick(&mut self, bank: &Bank, player: &Player) {
        if !self.weapon_active() {
            for sweep in &mut self.sweeps { sweep.reset(); }
            return;
        }
        self.register_active_tick(bank, player);
    }

    /// `func_80842DF4`'s wall test: a swing before the spin rows (`meleeWeaponAnimation < PLAYER_MWA_SPIN_ATTACK_1H`) from its frame 2 on tests
    /// the line from `tip + (base - tip) * (d + 10) / d` (`Math_Vec3f_DistXYZAndStoreDiff` stores base - tip: the blade's own line, ending 10 units
    /// beyond the base) to the tip against the walls; a wall whose floor type is neither 6 nor 8 (`func_8002F9EC`) counts.
    /// Returns the struck wall's surface material (`SurfaceType_GetMaterial`) and the point the line meets it (units), or `None`.
    #[inline(never)]
    pub fn wall_struck(&self, col: &crate::collision::Col) -> Option<(u32, [i32; 3])> {
        #[cfg(feature = "scenecheck")]
        unsafe {
            OOT_WALL_PROBE[0] = OOT_WALL_PROBE[0].wrapping_add(1) & 0xFF | u32::from(self.weapon_active()) << 8
                | u32::from(self.mwa) << 16 | ((self.animation.frame >> 12) as u32 & 0xFF) << 24;
        }
        if !self.weapon_active() || self.mwa >= M_SPIN || self.animation.frame < 2 * ONE { return None; }
        self.wall_line_contact(col)
    }

    /// Use the last registered central blade axis. The two actions have
    /// different animation clocks and must admit this check independently.
    #[inline(never)]
    pub(crate) fn wall_line_contact(&self, col:&crate::collision::Col) -> Option<(u32,[i32;3])> {
        self.sweeps[0].last()?;
        let [tip, base] = self.wall_line;
        let along = [base[0] - tip[0], base[1] - tip[1], base[2] - tip[2]];
        let d = crate::nf::dot(along, along).sqrt();
        if d.0 == 0 { return None; }
        let far: [i32; 3] = core::array::from_fn(|axis| (tip[axis] + along[axis].scale(d.0 + 10 * 256, d.0)).trunc());
        let hit = col.entity_wall_line_test(far, tip.map(|axis| axis.trunc()));
        #[cfg(feature = "scenecheck")]
        unsafe {
            let tip = tip.map(|axis| axis.trunc());
            OOT_WALL_PROBE[1] = u32::from(tip[0] as u16) | u32::from(tip[1] as u16) << 16;
            OOT_WALL_PROBE[2] = u32::from(tip[2] as u16) | u32::from(far[1] as u16) << 16;
            OOT_WALL_PROBE[3] = u32::from(far[0] as u16) | u32::from(far[2] as u16) << 16;
            OOT_WALL_PROBE[4] = hit.as_ref().map_or(0, |hit| {
                let surface = col.surface(hit.poly);
                1 | surface.floor_type() << 8 | surface.material() << 16
            });
        }
        let hit = hit?;
        let surface = col.surface(hit.poly);
        let floor = surface.floor_type();
        (floor != 6 && floor != 8).then(|| (surface.material(), hit.pos))
    }

    #[inline(never)]
    pub(crate) fn wall_effect(material:u32, at:[i32;3]) {
        let kind = match material {
            SURFACE_MATERIAL_WOOD => crate::shield_particles::Kind::Wood,
            _ => crate::shield_particles::Kind::Metal,
        };
        match material {
            SURFACE_MATERIAL_WOOD => crate::sfx::play_id(crate::sfx_ids::NA_SE_IT_REFLECTION_WOOD),
            SURFACE_MATERIAL_DIRT_SOFT => crate::sfx::play_id(crate::sfx_ids::NA_SE_IT_WALL_HIT_SOFT),
            _ => crate::sfx::play_id(crate::sfx_ids::NA_SE_IT_WALL_HIT_HARD),
        }
        crate::shield_particles::spawn(at, kind);
    }

    /// `CollisionCheck_HitEffects` on an enemy's flesh (`COL_MATERIAL_HIT3` and `_HIT6`): the white mark at the pass's contact and
    /// `CollisionCheck_SwordHitAudio`, the Deku Stick's too.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn flesh_effect() {
        let Some(at) = crate::sword_collision::take_contact() else { return };
        crate::hit_mark::spawn(at, crate::hit_mark::Kind::White);
        crate::sfx::play_if_held(crate::sfx_ids::NA_SE_IT_SWORD_STRIKE);
    }

    /// The same on a `COL_MATERIAL_METAL` side that does not turn the blade back (no `AC_HARD`).
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn metal_effect(wood: bool) {
        if let Some(at) = crate::sword_collision::take_contact() { Self::hard_effect(crate::sword_collision::HardHit::Metal(at), wood); }
    }

    #[inline(never)]
    pub(crate) fn hard_effect(hit: crate::sword_collision::HardHit, wood: bool) {
        use crate::sword_collision::HardHit;
        let at = match hit {
            HardHit::Metal(at) if !wood => {
                crate::hit_mark::spawn(at, crate::hit_mark::Kind::Metal);
                crate::shield_particles::spawn(at, crate::shield_particles::Kind::Metal);
                crate::sfx::play_id(crate::sfx_ids::NA_SE_IT_SHIELD_REFLECT_SW);
                return;
            }
            HardHit::Stone(at) | HardHit::Metal(at) => at,
        };
        crate::sfx::play_id(if wood { crate::sfx_ids::NA_SE_IT_REFLECTION_WOOD } else { crate::sfx_ids::NA_SE_IT_SHIELD_BOUND });
        crate::hit_mark::spawn(at, if wood { crate::hit_mark::Kind::Dust } else { crate::hit_mark::Kind::White });
    }

    #[inline(never)]
    pub(crate) fn play_swing(&self) {
        let (item,voice) = self.blade_sounds();
        if item!=0 { crate::sfx::play_id(item); }
        if voice!=0 { crate::sfx::play_id(voice); }
    }

    /// `func_80842DF4`'s wall rebound, for the sword and the Deku Stick alike: a swing whose blade strikes a wall while Link is not
    /// already sliding back plays the wall's sound (`NA_SE_IT_WALL_HIT_SOFT` on soft dirt, `NA_SE_IT_REFLECTION_WOOD` on wood from
    /// `CollisionCheck_SpawnShieldParticlesWood`, `NA_SE_IT_WALL_HIT_HARD` on the rest) and throws Link back (`speedXZ = -14`). The
    /// original steps that speed by 5 in the same action call before Link moves, so he moves 9 then 4 units and stands again (13 in
    /// all); here the next Player tick moves by the speed left, so the first step is taken now and `apply_motion` takes the second.
    /// Returns whether it struck (`func_80842CF0`: the stick breaks there). The sparks (`CollisionCheck_SpawnShieldParticles`, or
    /// `_Wood` on wood: [`crate::shield_particles`], with the metal flash) start at the hit point and the pad rumbles
    /// (`Player_RequestRumble(this, 180, 20, 100, 0)`: [`crate::rumble`]). Called once per Player tick, it also advances both and the
    /// hit marks ([`crate::hit_mark`]).
    #[inline(never)]
    #[optimize(size)]
    pub fn wall_rebound(&mut self, col: Option<&crate::collision::Col>, player: &mut Player, bounce: Option<crate::sword_collision::HardHit>) -> bool {
        crate::rumble::step();
        crate::shield_particles::tick();
        crate::hit_mark::tick();
        crate::death_fx::tick(player.floor_y << 8);
        let sliding = player.speed_xz < 0;
        // A blade that struck a hard collider (`AT_BOUNCED`, the Gossip Stone) comes first, as in `func_80842DF4`.
        let bounced = if sliding { None } else { bounce };
        let struck = if sliding || bounced.is_some() { None } else { col.and_then(|col| self.wall_struck(col)) };
        let mut rebounded = false;
        if let Some(at) = bounced {
            // `CollisionCheck_HitSolid` (the blade's `ATELEM_SFX_NORMAL` against `COL_MATERIAL_HARD`: the white hit mark; the Deku
            // Stick's `ATELEM_SFX_WOOD`: the dust one) at the contact point, then `func_80842D20` in a swing before the spin rows: the
            // rebound action and its clip ([`Self::rebound`]), the rumble and `speedXZ = -18`, which `Player_Action_808505DC` takes
            // back to 0 by 8 a tick (`apply_motion`).
            Self::hard_effect(at,self.stick);
            if self.rebound() {
                rebounded = true;
                crate::rumble::request(crate::rumble::Rumble { strength: 180, duration: 20, decrease: 100 });
                player.speed_xz = -18 * ONE;
            }
        }
        if let Some((material, at)) = struck {
            Self::wall_effect(material, at);
            crate::rumble::request(crate::rumble::Rumble { strength: 180, duration: 20, decrease: 100 });
            player.speed_xz = -14 * ONE;
            fixed_step_speed(player, 5 * ONE);
        }
        #[cfg(feature = "scenecheck")]
        unsafe {
            OOT_WALL_PROBE[5] = u32::from(crate::shield_particles::count()) | u32::from(crate::shield_particles::newest_timer()) << 8
                | u32::from(crate::rumble::strength()) << 16 | u32::from(crate::rumble::duration()) << 24;
            OOT_WALL_PROBE[6] = u32::from(self.rebounds) | (self.phase as u32) << 8 | u32::from(self.animation.anim) << 16
                | ((self.animation.frame.max(0) >> 12) as u32 & 0xFF) << 24;
            OOT_WALL_PROBE[7] = crate::hit_mark::probe();
        }
        struck.is_some() || rebounded
    }

    /// Keep the active collision pose outside run_game's live frame.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn register_active_tick(&mut self, bank: &Bank, player: &Player) {
        let mut pose = Pose::new();
        pose.root_scale = 2621;
        if pose.compute_q12_with_root(self.skm(bank), self.animation.anim as usize,
            (self.animation.frame.max(0) as u32) & !4095,
            &crate::skeleton::rot_y16(player.shape_yaw), self.pose_root()) {
            self.register_draw(&pose, player.pos);
        }
    }

    /// Keep one transform for all six points from the same left-hand matrix.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    fn hand_point(pose: &Pose, origin: [i32; 3], offset: [i32; 3]) -> Point {
        let rotation = &pose.rot[15].m;
        core::array::from_fn(|axis| {
            let rotated = i32::from(rotation[axis][0]) * offset[0]
                + i32::from(rotation[axis][1]) * offset[1]
                + i32::from(rotation[axis][2]) * offset[2];
            crate::nf::from_limb(origin[axis], pose.pos[15][axis], rotated)
        })
    }

    /// Player_PostLimbDrawGameplay registers both swept quads from the native
    /// left-hand world matrix. Player scale is 0.01 and position retains Q8.
    /// The tip lies `sMeleeWeaponLengths` (the Kokiri Sword's 3000) or the stick's `unk_85C * 5000` out, plus 1200
    /// (`Player_CalcMeleeWeaponTipPositions`); a combo finisher's reach grows by `(9 - unk_845) / 10` while each draw counts `unk_845` up.
    #[cfg_attr(all(target_arch="mips",feature="guard-stab"),link_section=".overlay.oot_player.text")]
    #[cfg_attr(feature="guard-stab",inline(never))]
    pub fn register_draw(&mut self, pose: &Pose, origin: [i32; 3]) {
        if !self.weapon_active() || pose.num_limbs != 21 {
            for sweep in &mut self.sweeps {
                sweep.reset();
            }
            return;
        }
        let mut reach = if self.stick { self.stick_length * 5000 / ONE } else { 3000 };
        let length = reach;
        if self.combo >= 3 {
            self.combo = self.combo.saturating_add(1);
            reach = reach * (19 - i32::from(self.combo)).max(0) / 10;
        }
        let tip = reach + 1200;
        let transform = |offset| Self::hand_point(pose, origin, offset);
        // z_player_lib.c:1572. The wall ray uses the unextended blade axis.
        // The combo extension and extra 1200 model units belong only to the two AT quads.
        self.wall_line = [transform([length, 400, 0]), transform([0, 400, 0])];
        self.sweeps[0].register(transform([tip, -400, 1000]), transform([0, 1400, -1000]));
        self.sweeps[1].register(transform([tip, 1400, -1000]), transform([0, -400, 1000]));
    }

    /// z_player_lib.c:1529. The centerline owns the blur trail independently
    /// of whether either attack quad crossed a target.
    #[cfg(feature = "guard-stab")]
    #[cfg(test)]
    pub(crate) fn register_trail(&mut self, pose:&Pose, origin:[i32;3], shielding:bool) -> Option<[Point;2]> {
        let previous = self.sweeps[0].last().map(|_| self.wall_line);
        self.register_draw(pose,origin);
        (!shielding && self.sweeps[0].last().is_some() && previous != Some(self.wall_line))
            .then_some(self.wall_line)
    }

    /// One Player tick of the sword: the combo timer (`func_8083C50C`, `Player_UpdateCommon`), the charge handler
    /// (`Player_ActionHandler_8`), then the phase.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    pub fn advance(&mut self, bank: &Bank)->bool {
        if self.timer>0 && !self.b_held {self.timer=-self.timer;}
        // B held since the swing: Link in an idle action with the blade out draws the sword back.
        // (Player_ActionHandler_8: not with the Deku Stick.)
        if self.timer==1 && self.b_held && self.equipped && self.has_moves() && !self.stick
            && matches!(self.phase,Phase::Recover|Phase::Held) {
            self.start_charge(bank);
        }
        let ran=self.advance_phase(bank);
        if self.timer==0 {self.combo=0;} else if self.timer<0 {self.timer+=1;} else {self.timer-=1;}
        ran
    }

    /// `func_8083BBA0` in `Player_Action_8084411C`: B in the air of a side hop or a jump (not the backflip) with the blade out is the
    /// jump slash at speed 3, vertical 4.5 (`func_8083BA90`).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    pub fn air_jump(&mut self, bank:&Bank, player:&mut Player) {
        let ready=matches!(self.phase,Phase::Held)||(self.stick&&self.phase==Phase::Sheathed);
        if !core::mem::take(&mut self.b_pressed) || !ready || !self.equipped || !self.has_moves() || !player.can_air_slash() {return;}
        self.begin_frame(bank,M_JUMP_START,true,false);
        self.phase=Phase::JumpAir;
        self.air_ticks=0;
        self.events|=EV_JUMP_LAUNCH;
        player.launch_jump_slash(3*ONE,45*ONE/10);
    }

    /// `func_808377DC` / `func_80837704`: the start clip plays from its frame 8; the right-hand swings use the left-handed start.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    fn start_charge(&mut self, bank:&Bank) {
        self.charge_turn = 0;
        let clip=if (M_RIGHT..=M_RIGHT+2).contains(&self.last_mwa) {CHARGE_START_RIGHT} else {CHARGE_START};
        self.phase=Phase::Charge;
        self.collider_active=false;
        for sweep in &mut self.sweeps {sweep.reset();}
        {let m=self.clip_skm(bank,clip);self.animation.play_once_speed(&m, clip, ONE);}
        self.animation.frame=8*ONE;
        self.charge=0;
        self.charge_av=0;
        self.finish_yaw=None;
        self.walking=0;
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    fn advance_phase(&mut self, bank: &Bank)->bool {
        if matches!(self.phase,Phase::Slash) && self.lower_action_pending {
            // Handler7 replaced the current lower action. Native does not
            // execute Player_Action_808502D0 until the following Player tick.
            self.lower_action_pending=false;self.collider_active=false;return false;
        }
        if matches!(self.phase,Phase::JumpAir) && self.lower_action_pending {
            self.lower_action_pending=false;self.collider_active=false;return false;
        }
        let previous = self.animation.frame;
        let completed = previous == self.animation.end_frame;
        let r=row(self.mwa);
        let (start,end)=(r.first as i32,r.last as i32);
        let recovery=if self.stick && self.mwa==M_JUMP_FINISH {JUMP_END_LONG} else if self.hostile {r.hostile_end} else {r.end};
        self.collider_active = self.phase == Phase::Slash && previous >= start*ONE && previous <= end*ONE;
        match self.phase {
            Phase::Drawing => {
                self.animation.update();
                // Reverse change5 uses changeFrame10-1, reverse change4 (from the stick) 8-1. The native held-item
                // action becomes usable on the following upper-body update.
                let at = if self.animation.anim == STICK_CHANGE { 7 * ONE } else { 9 * ONE };
                if !self.in_hand && self.animation.frame <= at {
                    // Player_FinishItemChange: the sword taken out sounds (NA_SE_IT_SWORD_PICKOUT).
                    crate::sfx::play_id(SFX_PICKOUT);
                    self.in_hand = true;
                }
                if previous <= at {
                    self.in_hand = true;
                    // The Drawing action already produced the frame-zero
                    // handoff here, so the next tick owns its lower action.
                    self.start_slash(bank,false);
                }
            }
            Phase::Slash => {
                if completed {
                    // Native action sets melee state inclusively, then on
                    // animation completion func_80832318 clears it before
                    // Player_PostLimbDraw registers AT. End pose has no quad.
                    self.collider_active = false;
                    self.finish_yaw = self.skm(bank).frame(self.animation.anim as usize, (self.animation.end_frame>>12) as usize).map(|frame| frame[4]);
                    self.phase = Phase::Recover;
                    // Player_SetupAction finishes the previous motion before
                    // the caller restores its movement flags for recovery.
                    self.previous_root = [-57,0];
                    {let m=self.clip_skm(bank,recovery);self.animation.play_once_speed(&m, recovery, ONE);}
                } else {
                    self.animation.update();
                }
            }
            Phase::Recover => {
                if completed {
                    self.finish_yaw = self.skm(bank).frame(self.animation.anim as usize,(self.animation.end_frame>>12) as usize).map(|frame| frame[4]);
                    // The stick goes back to being held in the hand; the sword stays drawn.
                    self.phase = if self.in_hand { Phase::Held } else { Phase::Sheathed };
                } else {
                    self.animation.update();
                }
            }
            Phase::Putaway => {
                self.animation.update();
                if previous < 10 * ONE && self.animation.frame >= 10 * ONE {
                    // Player_FinishItemChange: the sword put away sounds (NA_SE_IT_SWORD_PUTAWAY).
                    crate::sfx::play_id(crate::held_items::SFX_SWORD_PUTAWAY);
                    self.in_hand = false;
                }
                // UpperAction_ChangeHeldItem hands off to UpperAction_None on
                // the update after the native item-change frame, not at the
                // final animation frame. WaitForPutAway then calls its owner.
                if (!self.in_hand && previous >= 10 * ONE) || completed {
                    self.phase = Phase::Sheathed;
                    self.in_hand = false;
                }
            }
            Phase::Charge => self.charge_tick(bank),
            Phase::ChargeEnd => {
                if completed {self.phase=Phase::Held;} else {self.animation.update();}
            }
            Phase::Rebound => {
                if core::mem::take(&mut self.lower_action_pending) {
                    // func_80842D20 set the clip up in the swing's own action: it steps from the next one.
                } else if completed {
                    // Player_Action_Idle's LinkAnimation_Update ends the clip: the sword stays drawn, the stick is held again.
                    self.phase = if self.in_hand { Phase::Held } else { Phase::Sheathed };
                } else {
                    self.animation.update();
                }
            }
            Phase::JumpAir => {
                self.animation.update();
                // func_8084285C(6, 7, 99): live from frame 6 until the landing.
                self.collider_active = self.animation.frame >= 6*ONE;
                if self.grounded && self.air_ticks>0 {
                    // Landing: meleeWeaponAnimation += 2, the finisher swing, and the counter held at 3.
                    self.collider_active=false;
                    self.begin_frame(bank,M_JUMP_FINISH,false,false);
                    self.combo=3;
                    self.lower_action_pending=true;
                } else {
                    self.air_ticks=self.air_ticks.saturating_add(1);
                }
            }
            _ => {}
        }
        true
    }

    /// `Player_Action_80844E68` (standing) and the walking charge's `Player_Action_80845000` / `Player_Action_80845308`.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    fn charge_tick(&mut self, bank:&Bank) {
        // z_player.c:9878,9930,9992 publish before a release or cancel
        // replaces the action, including the final tick of a moving charge.
        self.charging_spin=true;
        if self.walking!=0 {
            // Walking: the charge and the release run every tick (`func_80844E3C`, `func_80844BE4`).
            self.charge=(self.charge+CHARGE_STEP).min(ONE);
            self.release(bank);
            return;
        }
        if self.animation.update() {
            {let m=self.clip_skm(bank,CHARGE_WAIT);self.animation.play_loop(&m, CHARGE_WAIT);}
            self.charge_av=-1;
        }
        if self.charge_av==0 {return;}
        self.charge=(self.charge+CHARGE_STEP).min(ONE);
        if self.charge_av<0 {
            if self.charge>=CHARGE_SETTLED {
                self.combo=0;
                self.charge_av=1;
            } else if !self.b_held {
                self.phase=Phase::ChargeEnd;
                {let m=self.clip_skm(bank,CHARGE_END);self.animation.play_once_speed(&m, CHARGE_END, ONE);}
            }
        } else if !self.release(bank) && self.walk_target.2!=0 {
            // func_80840058 starts the walk: forward or back (80844CF8), or to the side (80844D30).
            self.walking=if self.walk_target.2>0 {1} else {2};
            self.walk=0;
        }
    }

    /// `func_80844BE4`: let go of B, the spin; the full charge (or a stick circle) makes it the big one. Link is intangible for
    /// eight ticks (`Player_SetInvulnerability(-8)`: the caller's [`EV_SPIN_RELEASE`]).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    fn release(&mut self, bank:&Bank)->bool {
        if self.b_held {return false;}
        let mwa=if self.charge>=CHARGE_BIG || self.spin_hint {M_BIG_SPIN} else {M_SPIN};
        let lunge=self.stick_forward;
        self.begin_frame(bank,mwa,false,lunge);
        self.lower_action_pending=true;
        self.events|=EV_SPIN_RELEASE;
        true
    }

    #[inline(always)]
    pub fn advance_lower(&mut self, bank: &Bank, player: &mut Player) {
        let lower_action = matches!(self.phase, Phase::Slash | Phase::Recover | Phase::Rebound);
        // 80844E68 only installs 80845000/80845308. The walk may step
        // on the next dispatch if the player has not released the spin.
        let walking = self.charge_walking();
        self.grounded = player.on_ground;
        let facing = self.charge_facing.take();
        let (speed, yaw, class) = player.charge_walk_target(self.charge_turn, facing);
        self.set_walk_target(speed, yaw, class);
        if self.advance(bank) && lower_action { self.apply_motion(bank, player); }
        if walking { self.charge_walk(bank, player); }
        // Player_UpdateShapeYaw runs after the action. Only the next
        // charge update sees the signed change (unk_87C), including wrap.
        let before = player.shape_yaw;
        if self.phase == Phase::Charge {
            if let Some(target) = facing {
                crate::fixed::scaled_step_to_s(&mut player.shape_yaw, target, 4000);
            }
        }
        self.charge_turn = player.shape_yaw.wrapping_sub(before);
    }

    /// One tick of the walking charge's motion (`Player_Action_80845000` / `Player_Action_80845308` after `func_80844BE4`): the speed
    /// steps toward a fifth of the stick's (`Math_AsymStepToF` 1.0 up, 0.5 down), the walk yaw turns a tenth of the way, a target more than
    /// a quarter turn away first stops him; standing still again goes back to the wait loop (`func_80844DC8`). The walk phase
    /// (`func_8084029C`: 1.5 times the speed, at least 1.5, negative when facing forward) picks the loop's frame.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_sword.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn charge_walk(&mut self, bank:&Bank, player:&mut Player) {
        if self.phase!=Phase::Charge || self.walking==0 {return;}
        let (target, yaw_target, class)=self.walk_target;
        let speed=player.speed_xz.abs();
        let forward_axis=self.walking==1;
        // 80845308: abs(unk_87C) * 0.0015 never reaches 400 for an s16, so a stationary side step has zero rate.
        let rate=if !forward_axis&&speed==0 {0} else {(speed*3/2).max(3*ONE/2)};
        let rate=if forward_axis&&player.yaw.wrapping_sub(player.shape_yaw).unsigned_abs()<0x4000 {-rate} else {rate};
        self.walk=(self.walk+(rate*3/2).clamp(-29*ONE/4,29*ONE/4)).rem_euclid(29*ONE);
        let clip=if forward_axis {CHARGE_WALK} else {CHARGE_SIDE_WALK};
        {let m=self.clip_skm(bank,clip);if self.animation.anim!=clip {self.animation.play_loop(&m,clip);}}
        self.animation.frame=(self.walk*21/29)&!4095;
        // Both actions return immediately after choosing the other walk. Its acceleration starts on the next tick.
        if class!=0 && (class>0)!=forward_axis {
            self.walking=if forward_axis {2} else {1};
            return;
        }
        let (target, yaw_target)=if class==0 {(0, player.yaw)} else {(target, yaw_target)};
        let diff=yaw_target.wrapping_sub(player.yaw);
        if diff.unsigned_abs()>0x4000 {
            if crate::fixed::step_to(&mut player.speed_xz,0,ONE) {player.yaw=yaw_target;}
            return;
        }
        crate::fixed::asym_step_to(&mut player.speed_xz,target/5,ONE,ONE/2);
        crate::fixed::scaled_step_to_s(&mut player.yaw,yaw_target,(i32::from(diff.unsigned_abs())/10) as i16);
        if target==0 && player.speed_xz==0 && (forward_axis || speed==0) {
            self.walk=0;
            self.walking=0;
            {let m=self.clip_skm(bank,CHARGE_WAIT);self.animation.play_loop(&m, CHARGE_WAIT);}
            self.charge_av=1;
        }
    }
}

#[inline(always)]
fn fixed_step_speed(player:&mut Player,step:i32) {
    crate::fixed::step_to(&mut player.speed_xz,0,step);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_first_strike_direction_enum_and_windows() {
        for direction in i8::MIN..=i8::MAX {
            for targeting in [false, true] {
                let expected = match direction {
                    -1 => Some(if targeting { M_FORWARD } else { M_RIGHT }),
                    0 => Some(if targeting { M_STAB } else { M_FORWARD }),
                    1 | 2 => Some(M_RIGHT),
                    3 => Some(M_LEFT),
                    _ => None,
                };
                assert_eq!(Attack::select(direction,targeting).map(Attack::mwa), expected);
            }
        }
        assert_eq!(Attack::select(-1,false),Some(Attack::Right));
        assert_eq!(Attack::select(-1,true),Some(Attack::Forward));
        assert_eq!(Attack::select(0,false),Some(Attack::Forward));
        assert_eq!(Attack::select(0,true),Some(Attack::Stab));
        // Native LEFT1/BACK2 choose right; RIGHT3 chooses left.
        assert_eq!(Attack::select(1,true),Some(Attack::Right));
        assert_eq!(Attack::select(2,true),Some(Attack::Right));
        assert_eq!(Attack::select(3,true),Some(Attack::Left));
        assert_eq!(Attack::select(4,true),None);
        assert_eq!(Attack::Forward.clips(false),(3,4,1,4));
        assert_eq!(Attack::Left.clips(true),(6,8,0,4));
        assert_eq!(Attack::Stab.clips(true),(9,11,0,3));
    }

    #[test]
    #[ignore = "requires explicitly extracted full weapon bank"]
    fn original_bank_all_first_strikes_and_hostile_recovery() {
        let bytes=std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank=Bank::parse(&bytes).unwrap();
        assert_eq!(bank.held.num_anims,HELD_CLIPS);
        for (direction,targeting,attack,active) in [(-1,false,Attack::Right,3),
            (-1,true,Attack::Forward,3),(0,true,Attack::Stab,3),(3,true,Attack::Left,4)] {
            for hostile in [false,true] {
                let mut sword=Sword::new();
                assert!(sword.press_selected(&bank,true,true,direction,targeting,hostile,false));
                let mut registered=0;
                let mut recovery_seen=false;
                for _ in 0..80 {
                    sword.advance(&bank);
                    if sword.phase==Phase::Slash {assert_eq!(sword.animation.anim as usize,attack.clips(hostile).0);}
                    if sword.phase==Phase::Recover {
                        recovery_seen=true;
                        assert_eq!(sword.animation.anim as usize,attack.clips(hostile).1);
                    }
                    registered+=usize::from(sword.weapon_active());
                }
                // Original Player_Action_808502D0: inclusive func_8084285C,
                // then animation completion calls func_80832318 before draw.
                // z_player_lib Player_UpdateMeleeWeapon (>0 gate) registers no
                // final recovery quad; this is not a shortened attack window.
                assert_eq!(registered,active);
                assert!(recovery_seen);
                assert_eq!(sword.phase,Phase::Held);
                assert!(!sword.weapon_active());
                assert!(sword.begin_putaway(&bank)==false);
                for _ in 0..30 {sword.advance(&bank);}
                assert!(sword.ready_for_item_get());
            }
        }
    }

    #[test]
    fn original_bank_equipped_draw_slash_and_item_putaway() {
        let path = std::env::var("OOT_SWORD_BANK").expect("OOT_SWORD_BANK native cooked input");
        let bytes = std::fs::read(path).unwrap();
        let bank = Bank::parse(&bytes).expect("original native sword bank");
        let mut sword = Sword::new();
        assert!(!sword.press(&bank, false, true, true, false));
        assert!(!sword.press(&bank, true, false, true, false));
        assert!(!sword.press(&bank, true, true, false, false));
        assert!(!sword.press(&bank, true, true, true, true));
        assert!(sword.ready_for_item_get());
        assert!(sword.press(&bank, true, true, true, false));
        assert!(!sword.ready_for_item_get());
        let mut active_ticks = 0;
        for _ in 0..40 {
            sword.advance(&bank);
            active_ticks += usize::from(sword.weapon_active());
        }
        assert_eq!(sword.phase, Phase::Held);
        assert!(sword.in_hand);
        assert_eq!(active_ticks, 3);
        assert!(!sword.begin_putaway(&bank));
        assert!(!sword.ready_for_item_get());
        for _ in 0..30 {
            sword.advance(&bank);
        }
        assert!(sword.ready_for_item_get());
        assert!(!sword.in_hand);
        assert!(!sword.weapon_active());
    }

    // ── Combos, charge, spin, jump slash: need OOT_TARGETED_SWORD_BANK (thirteen clips) and OOT_CLIP_BANK (the raw universal bank, 73 clips). ──
    fn banks() -> Option<(Vec<u8>, &'static [u8])> {
        let held = std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").ok()?).ok()?;
        let clips: &'static [u8] = Box::leak(std::fs::read(std::env::var("OOT_CLIP_BANK").ok()?).ok()?.into_boxed_slice());
        Some((held, clips))
    }
    /// The move clips are cooked at half the keyframe rate (`oot-extract --half-rate-from 48`). Against the full-rate cook
    /// (`OOT_CLIP_BANK_FULL`, the same bank without `--half-rate-from`): every clip keeps its frame count (so its timing, the decomp's
    /// `link_animetion.xml` frame count), the stored frames pose Link exactly, and the rebuilt odd frames move his joints by at most
    /// the printed distance (model units; his standing height for scale), the sword hand (limb 15) shown apart.
    #[test]
    fn half_rate_moves_keep_their_timing_and_stay_near_the_full_rate_frames() {
        let (Ok(half), Ok(full)) = (std::env::var("OOT_CLIP_BANK"), std::env::var("OOT_CLIP_BANK_FULL")) else {
            eprintln!("half-rate comparison skipped: OOT_CLIP_BANK_FULL unset"); return;
        };
        let (half, full) = (std::fs::read(half).unwrap(), std::fs::read(full).unwrap());
        let (half, full) = (Skm::new(&half).unwrap(), Skm::new(&full).unwrap());
        let root = psx_gte::math::Mat3I16::IDENTITY;
        let (mut a, mut b) = (crate::skeleton::Pose::new(), crate::skeleton::Pose::new());
        assert!(a.compute(&full, 0, 0, &root));
        let ys: Vec<i32> = a.pos[..usize::from(a.num_limbs)].iter().map(|p| p[1]).collect();
        let height = ys.iter().max().unwrap() - ys.iter().min().unwrap();
        let mut worst_all = 0;
        for clip in usize::from(MOVES)..usize::from(MOVES_END) {
            let frames = usize::from(full.anims()[clip].frame_count);
            assert_eq!(half.anims()[clip].frame_count, full.anims()[clip].frame_count, "clip {clip} keeps its length");
            let (mut worst, mut hand) = (0i32, 0i32);
            for f in 0..frames {
                assert!(a.compute(&full, clip, f, &root) && b.compute(&half, clip, f, &root));
                let d = |i: usize| (0..3).map(|k| (a.pos[i][k] - b.pos[i][k]).abs()).max().unwrap();
                let w = (0..usize::from(a.num_limbs)).map(d).max().unwrap();
                if f % 2 == 0 || f + 1 == frames { assert!(w <= 2, "clip {clip} stored frame {f} moved {w}"); }
                worst = worst.max(w);
                hand = hand.max(d(15));
            }
            eprintln!("clip {clip}: {frames} frames, largest joint move {worst} ({}% of his height), sword hand {hand}", worst * 100 / height);
            worst_all = worst_all.max(worst);
        }
        eprintln!("standing height {height} model units; largest joint move over the 25 clips {worst_all}");
    }

    /// A drawn sword in the hand with the move clips attached.
    fn drawn(bank: &Bank, clips: &'static [u8]) -> Sword {
        let mut sword = Sword::new();
        sword.moves = Skm::new(clips);
        sword.equipped = true;
        assert!(sword.has_moves());
        assert!(sword.press_selected(bank, true, true, -1, false, false, false));
        for _ in 0..60 { sword.advance(bank); if sword.phase == Phase::Held { break; } }
        assert_eq!(sword.phase, Phase::Held);
        // Let the combo window of the opening swing run out.
        for _ in 0..12 { sword.advance(bank); }
        sword
    }
    #[derive(Clone, Copy, Debug)]
    enum DefenseInput { Sword, Speak, Auto, Hint, ForcedHint, Roll, RollAndSword, RollAndSpeak }

    fn defense_press(bounce: bool, pre_ticks: usize, held_r: bool, request: DefenseInput, expected: crate::player::Action) {
        use crate::collision::Col;
        use crate::player::{Action, Input, TalkOffer};
        use crate::shield::Equipment;
        use crate::shield_collision::Hit;
        use crate::shield_guard::{Guard, Tick as Defense};
        let (held, clips) = banks().expect("cooked sword and action banks");
        let weapon = Bank::parse(&held).unwrap();
        let mut sword = drawn(&weapon, clips);
        let body_bytes = std::fs::read(std::env::var("OOT_CRAWL_SKM").unwrap()).unwrap();
        let room_bytes = std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap();
        let body = Skm::new(&body_bytes).unwrap();
        let room = Col::new(&room_bytes).unwrap();
        let defense = crate::shield_guard::test_bank();
        let mut link = Player::new([65, 0, -235], 0);
        let mut guard = Guard::new(link.pos);
        let step = |p: &mut Player, g: &mut Guard, s: &mut Sword, r: bool, edge: bool| {
            let b = edge && !matches!(request, DefenseInput::Roll | DefenseInput::RollAndSpeak);
            let forward = edge && matches!(request, DefenseInput::Roll | DefenseInput::RollAndSword | DefenseInput::RollAndSpeak);
            let a = forward || edge && matches!(request, DefenseInput::Speak);
            let pad = Input {
                stick_y: if forward { 60 } else { 0 },
                a_press: a,
                a_held: a,
                c_up_press: b && matches!(request, DefenseInput::Hint),
                ..Input::default()
            };
            if b && matches!(request, DefenseInput::Hint | DefenseInput::ForcedHint) {
                p.navi_text = 0x140;
                p.navi_forced = matches!(request, DefenseInput::ForcedHint);
            }
            if edge && matches!(request, DefenseInput::Speak | DefenseInput::Auto | DefenseInput::RollAndSpeak) {
                p.offer_talk(TalkOffer {
                    actor: 17,
                    text_id: 0x1033,
                    npc: true,
                    xz_dist: 30,
                    auto: matches!(request, DefenseInput::Auto),
                });
            }
            let guard_tick = Defense {
                equipment: Equipment {
                    deku: true,
                    kokiri_on_b: true,
                },
                bank: Some(&defense),
                r_held: r,
                gameplay_owned: true,
                parallel: false,
                focus: false,
                sword_in_hand: s.in_hand,
                stick_out: false,
            };
            let melee = Tick {
                sword: s,
                bank: &weapon,
                edges: if b { psx_pad::button::SQUARE } else { 0 },
                buttons: [0xff; 4],
                stick: &crate::player_items::Stick::new(),
                held: b,
                equipped: true,
                gameplay_owned: true,
                targeting: false,
                hostile: false,
                outdoors: true,
            };
            let events = p.update_with_melee(&pad, 0, Some(&room), &body, g, guard_tick, None, Some(melee));
            g.register_tick(Some(&defense), p, &Pose::new(), true);
            events
        };
        for _ in 0..4 {
            step(&mut link, &mut guard, &mut sword, false, false);
        }
        for _ in 0..3 {
            step(&mut link, &mut guard, &mut sword, true, false);
        }
        assert!(link.on_ground && sword.in_hand && guard.shielding());
        if bounce {
            let quad = guard.collision.shield.unwrap();
            let center = core::array::from_fn::<_, 3, _>(|i| quad.vertices.iter().map(|v| v[i].0).sum::<i32>() / 4);
            let ball = [center[0] / 256, (center[1] - 6 * 256) / 256, center[2] / 256];
            let hit = guard.collision.nutsball(ball, 0xffcfffff, true).unwrap();
            assert!(matches!(hit, Hit::Bounce { .. }));
            guard.record_hit(hit);
        }
        for _ in 0..pre_ticks {
            step(&mut link, &mut guard, &mut sword, false, false);
        }
        if bounce && pre_ticks > 0 {
            assert_eq!(guard.animation.frame, pre_ticks as i32 * 3 * ONE / 2);
        }
        let events = step(&mut link, &mut guard, &mut sword, held_r, true);
        assert_eq!(
            link.action, expected,
            "bounce={bounce} pre_ticks={pre_ticks} held_r={held_r} request={request:?}"
        );
        let offer = match request {
            DefenseInput::Sword | DefenseInput::Roll | DefenseInput::RollAndSword => None,
            DefenseInput::Speak | DefenseInput::Auto | DefenseInput::RollAndSpeak => Some((17, 0x1033)),
            DefenseInput::Hint | DefenseInput::ForcedHint => Some((crate::navi::TALK_HANDLE, 0x140)),
        };
        assert_eq!(events.talk, offer);
        if expected == Action::Roll {
            assert_eq!(link.anim.anim, crate::player::ANIM_ROLL);
            assert_eq!(link.anim.frame, 0);
            assert!(!guard.owns_player() && guard.collision.shield.is_none());
            step(&mut link, &mut guard, &mut sword, false, false);
            assert!(link.anim.frame > 0 && link.action == Action::Roll);
        }
        if expected == Action::Sword {
            assert_eq!(sword.phase, Phase::Slash);
            assert!(!guard.owns_player() && guard.collision.shield.is_none());
            sword.b_held = false;
            for _ in 0..7 {
                sword.advance(&weapon);
                if sword.weapon_active() {
                    return;
                }
            }
            panic!("accepted blade never registered");
        } else {
            assert_eq!(sword.phase, Phase::Held);
        }
    }

    #[test]
    fn roll_on_defense_release_obeys_lowering_and_recoil_windows() {
        use crate::player::Action;
        use DefenseInput::{Roll, RollAndSpeak, RollAndSword};
        defense_press(false, 0, false, Roll, Action::Guard);
        defense_press(true, 2, false, Roll, Action::Guard);
        for (bounce, ticks) in [(false, 1), (true, 3)] {
            defense_press(bounce, ticks, true, Roll, Action::Guard);
            defense_press(bounce, ticks, false, RollAndSpeak, Action::Talk);
            defense_press(bounce, ticks, false, RollAndSword, Action::Sword);
            defense_press(bounce, ticks, false, Roll, Action::Roll);
        }
    }

    #[test]
    fn ordinary_sword_press_on_first_lowering_tick() {
        use crate::player::Action;
        defense_press(false, 0, false, DefenseInput::Sword, Action::Guard);
        defense_press(false, 1, true, DefenseInput::Sword, Action::Guard);
        defense_press(false, 1, false, DefenseInput::Sword, Action::Sword);
        for request in [DefenseInput::Speak, DefenseInput::Auto, DefenseInput::Hint, DefenseInput::ForcedHint] {
            defense_press(false, 1, false, request, Action::Talk);
        }
    }

    #[test]
    fn shield_bounce_defers_the_sword_until_the_four_frame_window() {
        use crate::player::Action;
        defense_press(true, 2, false, DefenseInput::Sword, Action::Guard);
        defense_press(true, 3, true, DefenseInput::Sword, Action::Guard);
        defense_press(true, 3, false, DefenseInput::Sword, Action::Sword);
        for request in [DefenseInput::Speak, DefenseInput::Auto, DefenseInput::Hint, DefenseInput::ForcedHint] {
            defense_press(true, 3, false, request, Action::Talk);
        }
    }

    /// One Player tick for the sword: `press` is B's edge, `held` the level; a recovering swing takes the press.
    fn tick(sword: &mut Sword, bank: &Bank, press: bool, held: bool) {
        sword.b_held = held;
        if press && sword.can_chain() { sword.press_selected(bank, true, true, -1, false, false, false); }
        else if press && sword.phase == Phase::Held { sword.press_selected(bank, true, true, -1, false, false, false); }
        sword.advance(bank);
    }

    #[test]
    fn final_slash_edge_is_not_an_item_update_but_fresh_recovery_b_chains() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        for (direction, targeting, hostile) in [(-1, false, false), (0, true, false), (3, true, true)] {
            for early in [true, false] {
                let mut sword = drawn(&bank, clips);
                assert!(sword.press_selected(&bank, true, true, direction, targeting, hostile, false));
                for _ in 0..40 {
                    if sword.animation.frame == sword.animation.end_frame { break; }
                    sword.advance(&bank);
                }
                assert_eq!(sword.phase, Phase::Slash);
                assert_eq!(sword.animation.frame, sword.animation.end_frame);
                let begun = sword.begun;
                tick(&mut sword, &bank, early, early);
                assert_eq!((sword.phase, sword.begun), (Phase::Recover, begun));
                assert!(!sword.weapon_active());
                if early {
                    // Releasing after the early edge must not launch a queued slash.
                    tick(&mut sword, &bank, false, false);
                    assert_eq!(sword.begun, begun);
                } else {
                    tick(&mut sword, &bank, true, true);
                    assert_eq!((sword.phase, sword.begun), (Phase::Slash, begun + 1));
                }
            }
        }
    }

    #[test]
    fn b_chains_into_the_third_swing_finisher_and_then_starts_over() {
        let Some((held, clips)) = banks() else { eprintln!("skipped: no cooked banks"); return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        tick(&mut sword, &bank, true, false);
        assert_eq!((sword.phase, sword.animation.anim), (Phase::Slash, 1));
        let mut seen = vec![];
        for _ in 0..200 {
            // The press lands on the first recovering tick: inside the 8-tick window of the swing's start.
            let press = sword.phase == Phase::Recover;
            tick(&mut sword, &bank, press, false);
            if press && sword.phase == Phase::Slash { seen.push(sword.animation.anim); }
            if seen.len() == 3 { break; }
        }
        // Second swing: the same right slash; third: the combo finisher; fourth: back to the first strike.
        assert_eq!(seen, [1, RIGHT_COMBO, 1]);
        assert_eq!(sword.combo, 1);
    }

    #[test]
    fn combo_counter_expires_eight_ticks_after_a_swing_starts() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        tick(&mut sword, &bank, true, false);
        let mut ticks = 0;
        while sword.phase != Phase::Held && ticks < 100 { tick(&mut sword, &bank, false, false); ticks += 1; }
        assert_eq!(sword.combo, 0, "released B counts the window out; the combo is gone by the time the swing ends");
        tick(&mut sword, &bank, true, false);
        assert_eq!(sword.animation.anim, 1);
        assert_eq!(sword.combo, 1);
    }

    #[test]
    fn held_b_charges_and_a_release_spins() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        for (hold_after_charge, big) in [(6, false), (60, true)] {
            let mut sword = drawn(&bank, clips);
            tick(&mut sword, &bank, true, true);
            let mut ticks = 0;
            while sword.phase != Phase::Charge && ticks < 40 { tick(&mut sword, &bank, false, true); ticks += 1; }
            assert_eq!(sword.phase, Phase::Charge);
            // timer 8 at the press, charge at 1: seven ticks later, still inside the swing's recovery.
            assert!((6..=8).contains(&ticks), "{ticks}");
            // The opening swing was the right-hand one: the left-handed start clip.
            assert_eq!(sword.animation.anim, CHARGE_START_RIGHT);
            for _ in 0..hold_after_charge { tick(&mut sword, &bank, false, true); }
            assert_eq!(sword.phase, Phase::Charge);
            assert_eq!(sword.animation.anim, CHARGE_WAIT);
            tick(&mut sword, &bank, false, false);
            assert_eq!(sword.phase, Phase::Slash);
            assert_eq!(sword.animation.anim, if big { BIG_SPIN } else { SPIN }, "hold {hold_after_charge}");
            let mut live = 0;
            while sword.phase != Phase::Held { tick(&mut sword, &bank, false, false); live += usize::from(sword.weapon_active()); }
            assert_eq!(live, if big { 16 } else { 12 }, "the last frame retires the blade before it registers");
        }
    }

    #[test]
    fn charge_holds_focus_and_widens_battle_view_until_recovery() {
        use crate::{attention::{Candidate, Conditions, Selection, Setting, State},
            dyna_owners::ActorOwner, focus_camera::{Battle, BattleOutput, Camera, PlayerFrame},
            nf::{S, W}};
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        tick(&mut sword, &bank, true, true);
        for _ in 0..40 {
            if sword.phase == Phase::Charge { break; }
            tick(&mut sword, &bank, false, true);
        }
        assert_eq!(sword.phase, Phase::Charge);
        let owner = ActorOwner { profile: 0xc7, slot: 0, generation: 1 };
        let target = Candidate { owner, category:5, active:true, enabled:true, hostile:true,
            lock_disabled:false, range:5, priority:0, world:[0,0,100*256], focus:[0,40*256,100*256],
            xyz_distance_sq:100*100*256, yaw_towards_player:i16::MIN, screen:[160,120] };
        let mut focus = State { focus:Some(owner), timer:5, ..State::default() };
        let player = PlayerFrame { position:[W::ZERO;3], shape_yaw:0, height:W::units(44),
            ground_y:W::ZERO, gravity:S::int(-1), climbing_or_hanging:false, floor_normal:[S::ZERO,S::ONE,S::ZERO] };
        let eye = [0,60,-180].map(W::units);
        let mut camera = Camera { eye, eye_next:eye, at:[0,40,0].map(W::units),
            player_to_at:[0,40,0].map(W::units), xz_rate:S::ONE, y_rate:S::ONE, fov:S::int(50),
            at_lerp:S::ONE, distance:W::units(180), radius_rate_inverse:S::int(10),
            fov_rate:S::ratio(1,20), roll:0, input_pitch:0, input_yaw:0 };
        let mut battle = Battle::new();
        for frame in 1..=83 {
            // Battle1 uses the action bit this frame. Keep the camera mode
            // supplied after releasing B so its recovery can be measured.
            let BattleOutput::Frame { fov, .. } = battle.begin(&mut camera, player,
                Some((owner,target.focus.map(W))), W::ZERO, S::ZERO, sword.charging_spin, true, frame==1, true).unwrap()
                else { panic!("unexpected target change"); };
            assert_eq!(fov, S::int(if (61..=82).contains(&frame) {60} else {50}), "frame {frame}");
            // Release Z in Hold mode. After its normal timer expires, the
            // preceding charge action must still keep a valid target.
            let conditions = Conditions { held:false, pressed:false, prohibited:false, talking:false,
                closing_speaker:None, charging:sword.take_charge_for_targeting(), boomerang:false, fishing_blocked:false,
                carrying:false, auto_focus:None, clear_airborne_flags:true };
            focus.update(Setting::Hold,conditions,Selection::default(),[0;3],0,|_|Some(target));
            assert_eq!(focus.focus, (frame<=62).then_some(owner), "frame {frame}");
            tick(&mut sword, &bank, false, frame<61);
        }
    }

    #[test]
    fn charge_bit_is_scoped_to_player_actions() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        assert!(!sword.take_charge_for_targeting());
        assert!(sword.press_selected(&bank, true, true, -1, false, false, true));
        tick(&mut sword, &bank, false, false);
        assert!(sword.take_charge_for_targeting(), "instant spin");
        tick(&mut sword, &bank, false, false);
        assert!(!sword.take_charge_for_targeting(), "following slash");
        let mut sword = drawn(&bank, clips);
        tick(&mut sword, &bank, true, true);
        for _ in 0..40 {
            if sword.phase == Phase::Charge { break; }
            assert!(!sword.take_charge_for_targeting());
            tick(&mut sword, &bank, false, true);
        }
        assert_eq!(sword.phase, Phase::Charge);
        for _ in 0..8 {
            assert!(sword.take_charge_for_targeting());
            tick(&mut sword, &bank, false, false);
            if sword.phase == Phase::ChargeEnd { break; }
        }
        assert_eq!(sword.phase, Phase::ChargeEnd);
        assert!(sword.take_charge_for_targeting(), "cancel tick");
        tick(&mut sword, &bank, false, false);
        assert!(!sword.take_charge_for_targeting());
    }

    #[test]
    fn a_charge_let_go_at_once_is_cancelled() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        tick(&mut sword, &bank, true, true);
        while sword.phase != Phase::Charge { tick(&mut sword, &bank, false, true); }
        // Start clip from frame 8, then the loop; B let go while the charge is under 0.1 (five ticks of 0.02).
        for _ in 0..8 { tick(&mut sword, &bank, false, false); if sword.phase == Phase::ChargeEnd { break; } }
        assert_eq!(sword.phase, Phase::ChargeEnd);
        assert!(sword.charge < CHARGE_SETTLED);
        assert_eq!(sword.animation.anim, CHARGE_END);
        assert!(sword.can_chain());
        for _ in 0..40 { tick(&mut sword, &bank, false, false); }
        assert_eq!(sword.phase, Phase::Held);
    }

    #[test]
    fn a_stick_circle_starts_the_spin_and_a_forward_stick_lunges() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        assert!(sword.press_selected(&bank, true, true, 3, true, false, true));
        assert_eq!(sword.animation.anim, SPIN);
        let mut forward = drawn(&bank, clips);
        assert!(forward.press_selected(&bank, true, true, 0, false, false, false));
        assert!(forward.impulse && forward.animation.anim == 3);
        let mut side = drawn(&bank, clips);
        assert!(side.press_selected(&bank, true, true, 3, false, false, false));
        assert!(!side.impulse);
    }

    #[test]
    fn jump_slash_is_live_from_frame_six_and_lands_into_the_finisher() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        assert!(sword.press_jump(&bank, true, true));
        assert_eq!((sword.phase, sword.animation.anim), (Phase::JumpAir, JUMP_SLASH));
        sword.grounded = false;
        let mut first_live = None;
        for t in 0..14 {
            sword.advance(&bank);
            if first_live.is_none() && sword.weapon_active() { first_live = Some(t); }
        }
        assert_eq!(sword.phase, Phase::JumpAir);
        assert!(first_live.is_some());
        assert_eq!(sword.animation.frame, 9 * ONE, "the clip holds its last frame in the air");
        sword.grounded = true;
        sword.advance(&bank);
        assert_eq!((sword.phase, sword.animation.anim), (Phase::Slash, JUMP_HIT));
        assert_eq!(sword.combo, 3);
        let mut live = 0;
        while sword.phase != Phase::Held { sword.advance(&bank); live += usize::from(sword.weapon_active()); }
        assert_eq!(live, 2);
    }

    /// `Player_Action_808502D0`: the two-handed recovery `Lpower_jump_kiru_end` stays for animation type 3 (the Deku Stick), every
    /// other weapon lands into `power_jump_kiru_end`; `link_animetion.xml` has them at 19 and 20 frames.
    #[test]
    fn the_stick_recovers_its_jump_slash_with_the_two_handed_clip() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let land = |stick: bool| {
            let mut sword = drawn(&bank, clips);
            sword.stick = stick;
            assert!(sword.press_jump(&bank, true, true));
            sword.grounded = false;
            for _ in 0..14 { sword.advance(&bank); }
            sword.grounded = true;
            while sword.phase != Phase::Recover { sword.advance(&bank); }
            let clip = sword.animation.anim;
            (clip, sword.animation.end_frame)
        };
        assert_eq!(land(false), (JUMP_END, 19 * ONE));
        assert_eq!(land(true), (JUMP_END_LONG, 18 * ONE));
    }

    /// B with the Deku Stick in the hand: `sItemChangeTypes[3][1]` is `-PLAYER_ITEM_CHG_4`, so `fighter2long` plays backwards from its
    /// last frame, 19, at 2.4 (3.6 an update: 15.4, 11.8, 8.2, 4.6). The sword is in the hand as frame 7 is crossed
    /// (`Player_WaitToFinishItemChange`: the change frame less one in reverse), the fourth update, and the upper action ends on the
    /// fifth with `sUseHeldItem` set, which starts the swing. From empty hands the draw keeps the sword's own clip.
    #[test]
    fn b_with_the_stick_out_draws_the_sword_with_fighter2long_backwards() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = Sword::new();
        sword.moves = Skm::new(clips);
        sword.equipped = true;
        sword.stick = true;
        assert!(sword.press_selected(&bank, true, true, -1, false, false, false));
        assert_eq!((sword.phase, sword.animation.anim, sword.animation.frame), (Phase::Drawing, STICK_CHANGE, 19 * ONE));
        assert!(!sword.stick);
        for update in 1..=5 {
            sword.advance(&bank);
            assert_eq!(sword.in_hand, update >= 4, "update {update}");
            assert_eq!(sword.phase, if update == 5 { Phase::Slash } else { Phase::Drawing }, "update {update}");
            if update < 5 { assert_eq!(sword.animation.anim, STICK_CHANGE, "update {update}"); }
        }
        let mut free = Sword::new();
        free.moves = Skm::new(clips);
        free.equipped = true;
        assert!(free.press_selected(&bank, true, true, -1, false, false, false));
        assert_eq!((free.phase, free.animation.anim), (Phase::Drawing, 0));
    }

    /// `Player_FinishItemChange`: the sword sounds as it comes into the hand (NA_SE_IT_SWORD_PICKOUT, once, on the change frame) and
    /// as it leaves it (NA_SE_IT_SWORD_PUTAWAY), from empty hands and from the Deku Stick.
    #[test]
    fn the_sword_sounds_as_it_is_drawn_and_as_it_is_put_away() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        for stick in [false, true] {
            let mut sword = Sword::new();
            sword.moves = Skm::new(clips);
            sword.equipped = true;
            sword.stick = stick;
            let _ = crate::sfx::take_requests();
            assert!(sword.press_selected(&bank, true, true, -1, false, false, false));
            let mut heard = vec![];
            while sword.phase == Phase::Drawing {
                let before = sword.in_hand;
                sword.advance(&bank);
                let now: Vec<u16> = crate::sfx::take_requests().into_iter().filter(|&id| id == SFX_PICKOUT).collect();
                assert_eq!(now.len(), usize::from(sword.in_hand && !before), "stick {stick}");
                heard.extend(now);
            }
            assert_eq!(heard, vec![SFX_PICKOUT], "stick {stick}");
        }
        let mut sword = drawn(&bank, clips);
        let _ = crate::sfx::take_requests();
        assert!(!sword.begin_putaway(&bank));
        let mut heard = vec![];
        while sword.phase == Phase::Putaway {
            let before = sword.in_hand;
            sword.advance(&bank);
            let now = crate::sfx::take_requests();
            assert_eq!(now.len(), usize::from(before && !sword.in_hand));
            heard.extend(now);
        }
        assert_eq!(heard, vec![crate::held_items::SFX_SWORD_PUTAWAY]);
    }

    #[test]
    fn a_hostile_lock_on_recovers_a_finisher_and_a_spin_with_their_anchor_clips() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        // Three right slashes locked on an enemy: the third is the finisher, recovered with anchor_Lside_kiru_finsh_endR.
        let mut sword = drawn(&bank, clips);
        let mut ends = vec![];
        for _ in 0..3 {
            assert!(sword.press_selected(&bank, true, true, -1, false, true, false));
            while sword.phase != Phase::Recover { sword.advance(&bank); }
            ends.push(sword.animation.anim);
            while sword.phase == Phase::Recover && sword.timer != 0 { sword.advance(&bank); if sword.phase != Phase::Recover { break; } if sword.animation.frame >= ONE { break; } }
        }
        assert_eq!(ends, [12, 12, RIGHT_COMBO_R], "first strikes: the 13-clip bank's hostile end; the finisher: its anchor clip");
        let mut spin = drawn(&bank, clips);
        assert!(spin.press_selected(&bank, true, true, 3, true, true, true));
        while spin.phase != Phase::Recover { spin.advance(&bank); }
        assert_eq!(spin.animation.anim, SPIN_R);
    }

    #[test]
    fn a_released_spin_asks_for_intangibility_and_the_blade_sounds_follow_func_80833a20() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        tick(&mut sword, &bank, true, true);
        assert_eq!(sword.blade_sounds(), (crate::sfx_ids::NA_SE_IT_SWORD_SWING, crate::sfx_ids::NA_SE_VO_LI_SWORD_N_KID));
        while sword.phase != Phase::Charge { tick(&mut sword, &bank, false, true); }
        for _ in 0..20 { tick(&mut sword, &bank, false, true); }
        assert_eq!(sword.take_events(), 0);
        tick(&mut sword, &bank, false, false);
        assert_eq!(sword.take_events(), EV_SPIN_RELEASE);
        assert_eq!(sword.blade_sounds(), (0, crate::sfx_ids::NA_SE_VO_LI_SWORD_L_KID));
        assert_eq!(sword.dmg_flags(), DMG_SLASH_KOKIRI, "no magic: the spin is the blade's slash (EnMThunder_EmptySpinAttack)");
        let mut jump = drawn(&bank, clips);
        assert!(jump.press_jump(&bank, true, true));
        assert_eq!(jump.take_events(), EV_JUMP_LAUNCH);
        assert_eq!(jump.dmg_flags(), DMG_JUMP_KOKIRI);
        assert_eq!(jump.blade_sounds().1, 0, "the jump slash rows play no voice as the blade turns on");
        assert_eq!(sword_damage(DMG_JUMP_KOKIRI), 2);
        assert_eq!(sword_damage(DMG_SLASH_KOKIRI), 1);
    }

    #[test]
    fn charge_stride_uses_negative_phase_until_a_quarter_turn() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        let mut link = Player::new([0; 3], 0);
        sword.phase = Phase::Charge;
        sword.walking = 1;
        for (yaw, frame) in [(0, 19), (0x3fff, 19), (-0x3fff, 19), (0x4000, 1), (-0x4000, 1), (i16::MIN, 1)] {
            link.yaw = yaw;
            link.speed_xz = ONE;
            sword.walk = 0;
            sword.set_walk_target(5 * ONE, yaw, 1);
            sword.charge_walk(&bank, &mut link);
            // z_player.c:9936. A +/-2.25 step on [0,29) samples frame 19 or 1 of the 21-frame walk.
            assert_eq!(sword.animation.frame, frame * ONE, "yaw {yaw}");
        }
    }

    #[test]
    fn charge_stride_changes_axis_before_applying_the_new_speed_or_yaw() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        sword.phase = Phase::Charge;
        for (from, class, to) in [(1, -1, 2), (2, 1, 1)] {
            let mut link = Player::new([0; 3], 0);
            link.speed_xz = ONE / 2;
            sword.walking = from;
            sword.set_walk_target(6 * ONE, 0x3000, class);
            sword.charge_walk(&bank, &mut link);
            assert_eq!((sword.walking, link.speed_xz, link.yaw), (to, ONE / 2, 0));
            sword.charge_walk(&bank, &mut link);
            assert_eq!(link.speed_xz, 6 * ONE / 5);
            assert!(link.yaw > 0);
        }
    }

    #[test]
    fn charge_stride_only_the_side_walk_waits_for_a_full_stationary_tick() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        sword.phase = Phase::Charge;
        sword.set_walk_target(0, 0, 0);
        for from in [1, 2] {
            let mut link = Player::new([0; 3], 0);
            link.speed_xz = ONE / 2;
            sword.walking = from;
            sword.charge_walk(&bank, &mut link);
            assert_eq!(link.speed_xz, 0);
            assert_eq!(sword.charge_walking(), from == 2);
            if from == 2 { sword.charge_walk(&bank, &mut link); }
            assert_eq!((sword.walking, sword.animation.anim, sword.walk), (0, CHARGE_WAIT, 0));
        }
    }

    #[test]
    fn the_charge_walks_with_the_stick_at_a_fifth_of_its_speed() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = drawn(&bank, clips);
        let mut player = Player::new([0, 0, 0], 0);
        tick(&mut sword, &bank, true, true);
        while sword.phase != Phase::Charge { tick(&mut sword, &bank, false, true); }
        for _ in 0..10 { tick(&mut sword, &bank, false, true); }
        assert_eq!(sword.animation.anim, CHARGE_WAIT);
        // The stick forward at full linear speed (speed target 7.84, the yaw Link faces): the forward walk.
        sword.set_walk_target(784 * ONE / 100, player.shape_yaw, 1);
        tick(&mut sword, &bank, false, true);
        assert!(sword.charge_walking());
        let mut speeds = vec![];
        for _ in 0..6 { sword.charge_walk(&bank, &mut player); speeds.push(player.speed_xz); tick(&mut sword, &bank, false, true); }
        assert_eq!(sword.animation.anim, CHARGE_WALK);
        // Math_AsymStepToF(speed, 7.84 * 0.2 = 1.568, 1.0, 0.5): 1.0, then the target.
        assert_eq!(&speeds[..2], &[ONE, 784 * ONE / 100 / 5]);
        // Let go of the stick: he slows by 0.5 a tick and stands in the wait loop again.
        sword.set_walk_target(0, player.shape_yaw, 0);
        for _ in 0..8 { sword.charge_walk(&bank, &mut player); tick(&mut sword, &bank, false, true); }
        assert_eq!((player.speed_xz, sword.charge_walking(), sword.animation.anim), (0, false, CHARGE_WAIT));
        // To the side of the camera: the side walk loop.
        sword.set_walk_target(784 * ONE / 100, 0x4000, -1);
        tick(&mut sword, &bank, false, true);
        sword.charge_walk(&bank, &mut player);
        assert_eq!(sword.animation.anim, CHARGE_SIDE_WALK);
        // Releasing B while walking spins.
        assert!(sword.take_charge_for_targeting());
        tick(&mut sword, &bank, false, true);
        assert!(sword.take_charge_for_targeting(), "walking charge");
        tick(&mut sword, &bank, false, false);
        assert_eq!(sword.phase, Phase::Slash);
        assert!(sword.charging_spin, "walking release");
        sword.interrupt_for_damage();
        assert!(!sword.take_charge_for_targeting(), "interruption cannot retain the bit");
    }

    #[test]
    fn hand_points_keep_signed_q8_rounding_and_only_extend_attack_quads() {
        let mut pose=Pose::new();
        pose.num_limbs=21;
        let origin=[-1670*256+201,-760*256+7,1203*256+117];
        // A center base offset of [0,400,0] and Q12 coefficient ±2
        // produce exactly ±0.5 Q8 before adding the negative X origin.
        pose.pos[15]=[0;3];
        for sign in [-1i16,1] {
            pose.rot[15]=crate::skeleton::rot_z16(0);
            pose.rot[15].m[0][1]=2*sign;
            pose.rot[15].m[1][0]=-2*sign;
            let mut sword=Sword::new();
            sword.collider_active=true;
            sword.register_draw(&pose,origin);
            assert_eq!(sword.wall_line[1][0].0,origin[0]+i32::from(sign));
        }
        pose.pos[15]=[-1234,2345,-4321];
        for angle in [0,-1372,8192,-16384,i16::MAX] {
            for rot in [crate::skeleton::rot_x16(angle),crate::skeleton::rot_y16(angle),crate::skeleton::rot_z16(angle)] {
                pose.rot[15]=rot;
                // Independent wide arithmetic. Round the entire rotated limb
                // contribution once, half away from zero, then add the Q8 origin.
                let point=|x:i32,y:i32,z:i32| -> Point {
                    core::array::from_fn(|axis| {
                        let [a,b,c]=rot.m[axis].map(i64::from);
                        let p=i64::from(pose.pos[15][axis])*4096+a*i64::from(x)+b*i64::from(y)+c*i64::from(z);
                        let raw=p*256;
                        let delta=raw.signum()*((raw.abs()+204800)/409600);
                        crate::nf::W(origin[axis]+delta as i32)
                    })
                };
                for (stick,scale,length) in [(false,0,3000),(true,0,0),(true,2081,2540),(true,ONE,5000)] {
                    for (combo,next,mul) in [(1,1,10),(3,4,15),(8,9,10),(19,20,0),(255,255,0)] {
                        let mut sword=Sword::new();
                        sword.collider_active=true;
                        sword.stick=stick;
                        sword.stick_length=scale;
                        sword.combo=combo;
                        sword.register_draw(&pose,origin);
                        let tip=length*mul/10+1200;
                        assert_eq!(sword.combo,next);
                        assert_eq!(sword.wall_line,[point(length,400,0),point(0,400,0)]);
                        assert_eq!(sword.sweeps[0].last(),Some([point(tip,-400,1000),point(0,1400,-1000)]));
                        assert_eq!(sword.sweeps[1].last(),Some([point(tip,1400,-1000),point(0,-400,1000)]));
                    }
                }
            }
        }
    }

    #[test]
    fn room_six_wall_probe_excludes_the_extended_stick_sweep() {
        let (held,clips)=banks().expect("real weapon and movement clips");
        let bank=Bank::parse(&held).unwrap();
        let mesh=std::fs::read(std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap())
            .join("scenes/ydan_scene.col")).unwrap();
        let col=crate::collision::Col::new(&mesh).unwrap();
        for (x,z,contact) in [(-1650,1215,true),(-1670,1203,false)] {
            let mut sword=Sword::new();
            sword.moves=Skm::new(clips);
            sword.stick=true;
            sword.equipped=true;
            assert!(sword.press_selected(&bank,false,true,-1,false,false,false));
            let player=Player::new([x,-760,z],-1372);
            for _ in 0..4 {
                sword.advance(&bank);
                sword.register_tick(&bank,&player);
            }
            assert_eq!(sword.animation.frame,3*ONE);
            assert!(sword.sweeps.iter().all(|s|s.pending.is_some()));
            let [tip,base]=sword.sweeps[0].last().unwrap();
            assert!(col.entity_wall_line_test(base.map(|w|w.trunc()),tip.map(|w|w.trunc())).is_some());
            // The attack diagonal touches the wall in both cases. Only the
            // nearer placement also reaches it with meleeWeaponInfo[0].
            assert_eq!(sword.wall_struck(&col).is_some(),contact,"origin {x},{z}");
            sword.register_draw(&Pose::new(),player.pos);
            assert_eq!(sword.wall_struck(&col),None,"stale registration");
        }
    }

    #[test]
    fn stick_uses_the_two_handed_slash_and_combo_with_both_recoveries() {
        let (held, clips) = banks().expect("real weapon and movement clips");
        let bank=Bank::parse(&held).unwrap();
        for hostile in [false,true] {
            let mut sword=Sword::new();
            sword.moves=Skm::new(clips);
            sword.stick=true;
            sword.equipped=true;
            for (strike,mwa,clip,last) in [(1,1,13,4),(2,1,13,4),(3,3,16,7)] {
                assert!(sword.press_selected(&bank,false,true,3,true,hostile,true));
                assert_eq!(sword.probe()[0], 1<<24 | strike<<16 | mwa<<8 | clip);
                assert_eq!(sword.dmg_flags(), DMG_DEKU_STICK);
                let mut active=Vec::new();
                for _ in 0..12 {
                    let frame=sword.animation.frame/ONE;
                    sword.advance(&bank);
                    assert!(!sword.in_hand && !sword.charging_spin);
                    if sword.weapon_active() {active.push(frame);}
                    if sword.phase==Phase::Recover {break;}
                }
                // Player_SetupAction clears the final frame's AT before registration.
                assert_eq!(active, (1..last).collect::<Vec<_>>());
                assert_eq!(sword.phase,Phase::Recover);
                assert_eq!(sword.animation.anim,clip as u8+1+u8::from(hostile));
            }
        }
    }

    #[test]
    fn the_deku_stick_swings_forward_from_the_hand_and_never_charges() {
        let Some((held, clips)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = Sword::new();
        sword.moves = Skm::new(clips);
        sword.stick = true;
        sword.equipped = true;
        // A side stick still swings forward; no draw clip first.
        assert!(sword.press_selected(&bank, false, true, 3, true, false, true));
        assert_eq!((sword.phase, sword.animation.anim, sword.in_hand), (Phase::Slash, 13, false));
        assert_eq!(sword.dmg_flags(), DMG_DEKU_STICK);
        assert!(!sword.charging_spin);
        sword.b_held = true;
        let mut ticks = 0;
        while sword.phase != Phase::Sheathed && ticks < 80 { sword.advance(&bank); ticks += 1; assert_ne!(sword.phase, Phase::Charge); }
        assert_eq!(sword.phase, Phase::Sheathed, "the stick is held again, the sword never drawn");
        assert!(!sword.busy());
    }

    /// `func_80842D20` -> `Player_Action_808505DC` for a blade on a hard collider: the swing ends in the rebound clip (frame 0 the first
    /// tick), `speedXZ` -18 then 8 off a tick (Link moves 18, 10, 2), B is not taken before frame 6, the clip plays out to the held sword;
    /// a hostile lock-on plays `_reboundR`; the spin rows do not rebound (`func_80842DF4`) but still mark the hit.
    #[test]
    fn a_blade_on_a_hard_collider_rebounds_with_its_clip_and_slows_by_eight() {
        let Some((held, clips)) = banks() else { eprintln!("skipped: no cooked banks"); return; };
        let bank = Bank::parse(&held).unwrap();
        crate::hit_mark::reset();
        let mut sword = drawn(&bank, clips);
        let mut player = Player::new([0, 0, 0], 0);
        tick(&mut sword, &bank, true, false);
        while !sword.weapon_active() { tick(&mut sword, &bank, false, false); }
        assert!(sword.wall_rebound(None, &mut player, Some(crate::sword_collision::HardHit::Stone([10, 20, 30]))), "a rebound breaks a Deku Stick (func_80842CF0)");
        assert_eq!((sword.phase, sword.animation.anim, sword.animation.frame), (Phase::Rebound, REBOUND, 0));
        assert!(!sword.weapon_active() && sword.busy() && sword.swing_steps_speed() && sword.pose_root().is_none());
        assert_eq!(player.speed_xz, -18 * ONE);
        assert_eq!(crate::hit_mark::probe() & 0xFFFF, 1, "one white mark, at its first picture");
        // The Player moves by the speed the tick leaves; the Sword image's frame then runs the action of the next tick.
        let mut speeds = vec![];
        let mut frames = vec![];
        let mut taken_early = false;
        while sword.phase == Phase::Rebound {
            speeds.push(player.speed_xz / ONE);
            assert!(sword.advance(&bank));
            sword.apply_motion(&bank, &mut player);
            frames.push(sword.animation.frame >> 12);
            if sword.animation.frame < 6 * ONE && sword.phase == Phase::Rebound {
                taken_early |= sword.can_chain();
            }
        }
        assert!(!taken_early, "no B in Player_Action_808505DC");
        assert_eq!(&speeds[..4], &[-18, -10, -2, 0]);
        assert_eq!(frames, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10]);
        assert_eq!(sword.phase, Phase::Held);
        // From frame 6 B starts the next swing (Player_ActionHandler_7 in the idle action).
        let mut again = drawn(&bank, clips);
        tick(&mut again, &bank, true, false);
        while !again.weapon_active() { tick(&mut again, &bank, false, false); }
        again.wall_rebound(None, &mut player, Some(crate::sword_collision::HardHit::Stone([0; 3])));
        while again.animation.frame < 6 * ONE { again.advance(&bank); }
        assert!(again.can_chain());
        tick(&mut again, &bank, true, false);
        assert_eq!(again.phase, Phase::Slash);
        // A hostile lock-on: the R clip.
        player.speed_xz = 0;
        let mut hostile = drawn(&bank, clips);
        assert!(hostile.press_selected(&bank, true, true, 0, true, true, false));
        while !hostile.weapon_active() { hostile.advance(&bank); }
        hostile.wall_rebound(None, &mut player, Some(crate::sword_collision::HardHit::Stone([0; 3])));
        assert_eq!((hostile.phase, hostile.animation.anim), (Phase::Rebound, REBOUND_R));
        // A spin bounces (the hit mark) but does not rebound.
        let mut spin = drawn(&bank, clips);
        assert!(spin.press_selected(&bank, true, true, 3, true, false, true));
        while !spin.weapon_active() { spin.advance(&bank); }
        player.speed_xz = 0;
        crate::hit_mark::reset();
        assert!(!spin.wall_rebound(None, &mut player, Some(crate::sword_collision::HardHit::Stone([0; 3]))));
        assert_eq!((spin.phase, player.speed_xz), (Phase::Slash, 0));
        assert_eq!(crate::hit_mark::probe() & 0xFF, 1);
    }

    #[test]
    fn moves_need_the_clip_bank() {
        let Some((held, _)) = banks() else { return; };
        let bank = Bank::parse(&held).unwrap();
        let mut sword = Sword::new();
        sword.equipped = true;
        assert!(sword.press_selected(&bank, true, true, -1, false, false, false));
        for _ in 0..60 { sword.advance(&bank); }
        assert!(!sword.press_jump(&bank, true, true));
        // Without the moves a third consecutive swing stays a first strike.
        for _ in 0..3 { tick(&mut sword, &bank, true, false); for _ in 0..30 { tick(&mut sword, &bank, false, false); } assert_eq!(sword.animation.anim, 2); }
    }
}
