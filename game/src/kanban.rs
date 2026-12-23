//! En_Kanban (`z_en_kanban.c`): the cut of the sign, the pieces it throws and their flight, as plain integer steps.
//! `actors/world.rs` owns the slots and the draw; nothing here touches the actor pool.
//!
//! The board is eleven parts (`PART_*`): eight pieces of the board, the post's upper and lower halves and its stand. A
//! sword hit takes the parts its cut type names (`sCutFlags`) away from the sign and throws them as one piece.
//! Lengths are Q8 world units, angles are binangs, `fixed::sin`/`cos` are Q12.

// Items the host tests (tools/player-check) use and the default build does not: see the note in actors.rs.
#![allow(dead_code)]

use crate::{fixed, skeleton::{rot_x16, rot_y16}};
use psx_gte::math::{Mat3I16, Vec3I16};

pub const PART_UPPER_LEFT: u16 = 1 << 0;
pub const PART_LEFT_UPPER: u16 = 1 << 1;
pub const PART_LEFT_LOWER: u16 = 1 << 2;
pub const PART_RIGHT_UPPER: u16 = 1 << 3;
pub const PART_RIGHT_LOWER: u16 = 1 << 4;
pub const PART_LOWER_LEFT: u16 = 1 << 5;
pub const PART_UPPER_RIGHT: u16 = 1 << 6;
pub const PART_LOWER_RIGHT: u16 = 1 << 7;
pub const PART_POST_UPPER: u16 = 1 << 8;
pub const PART_POST_LOWER: u16 = 1 << 9;
pub const PART_POST_STAND: u16 = 1 << 10;
/// The parts of the sign (the cooked model keeps them as chunks 1 to 11, after the whole sign at chunk 0).
pub const PARTS: u16 = 0x7FF;

// A sign's animation word stores the 11 cut flags, three hit-invincibility
// bits, then its own EnKanban_Message timer.
pub const HIT_SHIFT: u32 = 11;
const MESSAGE_SHIFT: u32 = HIT_SHIFT + 3;
const MESSAGE_MASK: i32 = 31 << MESSAGE_SHIFT;
const TARGET_SHIFT: u32 = MESSAGE_SHIFT + 6;
pub use crate::item_hits::sign_geometry::{CHILD_Y, COLLIDER_Y, FOCUS_Y};

/// EnKanban_Update starts zTargetTimer at 10 when the last part falls.
/// It clears attention when the decremented value reaches 1, nine ticks later.
/// Store only those nine remaining enabled ticks. A restored board resets it.
#[inline(always)]
pub fn next_target_bits(state: i32, cut: i32) -> i32 {
    if cut != i32::from(ALL_PARTS) { return 0; }
    let remaining = if state & i32::from(PARTS) != i32::from(ALL_PARTS) {
        9
    } else {
        ((state as u32) >> TARGET_SHIFT).saturating_sub(1)
    };
    (remaining << TARGET_SHIFT) as i32
}

#[inline(always)]
pub fn targetable(state: i32) -> bool {
    state & i32::from(PARTS) != i32::from(ALL_PARTS) || (state >> TARGET_SHIFT) != 0
}

/// Only DMG_SLASH consults the swing table. A stick or jumping blow,
/// like a projectile, breaks off the whole remaining board and post.
#[inline(always)]
pub fn post_hit(projectile: bool, melee: bool, blade: u32) -> bool {
    projectile || (melee && blade & crate::sword::DMG_SLASH_KOKIRI == 0)
}

/// Transient between Forest and World. Above the five bits of talk cooldown.
pub const ITEM_HIT: i32 = 1 << (MESSAGE_SHIFT + 5);

#[inline(always)]
pub fn take_item_hit(state: &mut i32) -> bool {
    let hit = *state & ITEM_HIT != 0;
    *state &= !ITEM_HIT;
    hit
}

#[inline(always)]
pub fn readable(state: i32) -> bool {
    state & !(7 << HIT_SHIFT) == 0
}

#[inline(always)]
pub fn message_closed(state: i32) -> i32 {
    (state & ((1 << MESSAGE_SHIFT) - 1)) | (20 << MESSAGE_SHIFT)
}

/// Timer bits for the next sign update. EnKanban_Update only runs the
/// message callback while the board is whole, before processing sword hits.
#[inline(always)]
pub fn next_message_bits(state: i32) -> i32 {
    let timer = ((state & MESSAGE_MASK) as u32) >> MESSAGE_SHIFT;
    let whole = state & i32::from(PARTS) == 0;
    (timer.saturating_sub(u32::from(whole)) << MESSAGE_SHIFT) as i32
}
pub const LEFT_HALF: u16 = PART_UPPER_LEFT | PART_LEFT_UPPER | PART_LEFT_LOWER | PART_LOWER_LEFT;
pub const RIGHT_HALF: u16 = PART_UPPER_RIGHT | PART_RIGHT_UPPER | PART_RIGHT_LOWER | PART_LOWER_RIGHT;
pub const UPPER_HALF: u16 = PART_POST_UPPER | PART_UPPER_RIGHT | PART_RIGHT_UPPER | PART_UPPER_LEFT | PART_LEFT_UPPER;
pub const UPPERLEFT_HALF: u16 = PART_POST_UPPER | PART_UPPER_RIGHT | PART_LEFT_LOWER | PART_UPPER_LEFT | PART_LEFT_UPPER;
pub const UPPERRIGHT_HALF: u16 = PART_POST_UPPER | PART_UPPER_RIGHT | PART_RIGHT_UPPER | PART_UPPER_LEFT | PART_RIGHT_LOWER;
/// Everything a cut can take: the board and the post without its stand. When these are all gone the sign stops being a target.
pub const ALL_PARTS: u16 = LEFT_HALF | RIGHT_HALF | PART_POST_UPPER | PART_POST_LOWER;

pub const CUT_POST: u8 = 0;
pub const CUT_VERT_L: u8 = 1;
pub const CUT_HORIZ: u8 = 2;
pub const CUT_DIAG_L: u8 = 3;
pub const CUT_DIAG_R: u8 = 4;
pub const CUT_VERT_R: u8 = 5;
/// `sCutFlags`.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
pub static CUT_FLAGS: [u16; 6] = [ALL_PARTS, LEFT_HALF, UPPER_HALF, UPPERLEFT_HALF, UPPERRIGHT_HALF, RIGHT_HALF];
/// `sCutTypes`, indexed by `meleeWeaponAnimation` (`PLAYER_MWA_*`, the numbering `sword.rs` keeps): forward slashes and the
/// jump and flip slashes cut a vertical half, the forward combo a diagonal, side swings across, stabs, hammers and spins the post.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
static ATTACK_CUT: [u8; 28] = [
    CUT_VERT_L, CUT_VERT_L, CUT_DIAG_R, CUT_DIAG_R, CUT_HORIZ, CUT_HORIZ, CUT_HORIZ, CUT_HORIZ, CUT_HORIZ, CUT_HORIZ, CUT_HORIZ, CUT_HORIZ,
    CUT_POST, CUT_POST, CUT_POST, CUT_POST, CUT_VERT_L, CUT_VERT_L, CUT_VERT_L, CUT_VERT_L, CUT_HORIZ, CUT_HORIZ, CUT_POST, CUT_POST,
    CUT_POST, CUT_POST, CUT_POST, CUT_POST,
];

/// The cut a swing makes. `yaw_diff` is `yawTowardsPlayer - shape.rot.y`: from behind the sign the left and right halves swap.
#[inline(always)]
pub fn cut_for(mwa: u8, yaw_diff: i16) -> u8 {
    let cut = ATTACK_CUT.get(usize::from(mwa)).copied().unwrap_or(CUT_POST);
    if yaw_diff.unsigned_abs() > 0x4000 {
        if cut == CUT_DIAG_R { return CUT_DIAG_L; }
        if cut == CUT_VERT_L { return CUT_VERT_R; }
    }
    cut
}

/// `PIECE_*` of a thrown part set: the first rule whose parts are all present, as the if chain of `EnKanban_Update` reads.
/// The unmatched `PIECE_OTHER` draws as the whole sign.
#[inline(always)]
pub fn piece_type(parts: u16) -> u8 {
    for (n, pair) in PAIRS.iter().enumerate() {
        if parts & pair == *pair { return n as u8; }
    }
    for (n, single) in SINGLES.iter().enumerate() {
        if parts & single != 0 { return 9 + n as u8; }
    }
    0
}
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
static PAIRS: [u16; 9] = [
        PART_UPPER_LEFT | PART_LOWER_RIGHT,
        PART_LEFT_UPPER | PART_RIGHT_UPPER,
        PART_LEFT_LOWER | PART_RIGHT_LOWER,
        PART_UPPER_RIGHT | PART_LOWER_RIGHT,
        PART_UPPER_LEFT | PART_LOWER_LEFT,
        PART_UPPER_LEFT | PART_LEFT_UPPER,
        PART_UPPER_RIGHT | PART_RIGHT_UPPER,
        PART_LEFT_LOWER | PART_LOWER_LEFT,
        PART_RIGHT_LOWER | PART_LOWER_RIGHT,
    ];
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
static SINGLES: [u16; 10] = [
        PART_UPPER_LEFT, PART_LEFT_UPPER, PART_LEFT_LOWER, PART_LOWER_LEFT, PART_UPPER_RIGHT,
        PART_RIGHT_UPPER, PART_RIGHT_LOWER, PART_LOWER_RIGHT, PART_POST_UPPER, PART_POST_LOWER,
    ];

/// How many parts a piece holds.
#[inline(always)]
pub fn part_count(parts: u16) -> u8 {
    (parts & PARTS).count_ones() as u8
}

/// `sPieceOffsets`: where a piece of each type sits in the sign (x, y in tenths of a unit; z is 0 for all of them).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
static OFFSET: [[i16; 2]; 19] = [
    [0, 440], [0, 500], [0, 380], [100, 440], [-100, 440], [-100, 500], [100, 500], [-100, 380], [100, 380],
    [-75, 510], [-125, 480], [-125, 400], [-75, 370], [75, 510], [125, 480], [125, 400], [75, 370], [0, 500], [0, 380],
];
/// `sPieceSizes`: width and height of a piece, in model units (the sign's scale is 0.01).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
static SIZE: [[i16; 2]; 19] = [
    [1500, 1000], [1500, 500], [1500, 500], [700, 1000], [700, 1000], [700, 500], [700, 500], [700, 500], [700, 500],
    [700, 500], [700, 500], [700, 500], [700, 500], [700, 500], [700, 500], [700, 500], [700, 500], [200, 500], [200, 500],
];
/// Offset of piece type `kind` in Q8 units (x, y).
#[inline(always)]
pub fn offset_q8(kind: u8) -> [i32; 2] {
    let [x, y] = OFFSET[usize::from(kind).min(18)];
    [i32::from(x) * 256 / 10, i32::from(y) * 256 / 10]
}

pub const STATE_AIR: u8 = 1;
pub const STATE_GROUND: u8 = 3;
/// The pieces in flight at once. A sign gives at most three or four to one visit; two signs are rarely cut together.
pub const MAX_PIECES: usize = 6;

/// One thrown piece (an `EnKanban` child in `ENKANBAN_AIR` or `ENKANBAN_GROUND`).
#[derive(Clone, Copy)]
pub struct Piece {
    /// Parts it holds; zero marks a free slot.
    pub parts: u16,
    pub kind: u8,
    /// Slot of the sign it came from (the piece goes when the sign is whole again).
    pub parent: u8,
    pub state: u8,
    pub count: u8,
    pub pos: [i32; 3],
    pub vel_y: i32,
    pub speed: i32,
    /// `world.rot.y`, the flight heading.
    pub heading: i16,
    /// `shape.rot.x` and `.y`.
    pub rot_x: i16,
    pub rot_y: i16,
    pub spin_x: i16,
    pub spin_z: i16,
    pub vel_sx: i16,
    pub vel_sy: i16,
    pub vel_sz: i16,
    pub air: i16,
    pub direction: i8,
    pub bounce_x: i8,
    pub bounce_z: i8,
    pub bounce_count: u8,
    pub spin_x_up: bool,
    pub spin_z_up: bool,
}
impl Piece {
    pub const NONE: Piece = Piece {
        parts: 0, kind: 0, parent: 0, state: 0, count: 0, pos: [0; 3], vel_y: 0, speed: 0, heading: 0, rot_x: 0, rot_y: 0,
        spin_x: 0, spin_z: 0, vel_sx: 0, vel_sy: 0, vel_sz: 0, air: 0, direction: 1, bounce_x: 0, bounce_z: 0, bounce_count: 0,
        spin_x_up: false, spin_z_up: false,
    };
}

/// `Rand_ZeroFloat(scale)` truncated, for a 23-bit fraction `r` (`collectible::Random::zero_one`).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
fn zero(r: u32, scale: i32) -> i32 {
    crate::wdiv::mul_div(r as i32, scale, 1 << 23)
}
/// `Rand_CenteredFloat(scale)` truncated.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
fn centered(r: u32, scale: i32) -> i32 {
    crate::wdiv::mul_div(r as i32 - (1 << 22), scale, 1 << 23)
}

/// The piece `EnKanban_Update` throws on a hit: the parts in `parts` (the cut's parts the sign still had), at the offset of its
/// type in the sign's frame. `sign` is the sign's world position (units, with the child's 15 unit drop already taken),
/// `sign_yaw` its `shape.rot.y`, `yaw_to_player` the yaw from the sign to Link. `rnd` gives 23-bit fractions in the original's
/// order (heading, climb, speed, two bounces, spin, direction).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn throw(parent: u8, sign: [i32; 3], sign_yaw: i16, yaw_to_player: i16, parts: u16, mut rnd: impl FnMut() -> u32) -> Piece {
    let kind = piece_type(parts);
    let count = part_count(parts);
    let [ox, oy] = offset_q8(kind);
    // Matrix_RotateY(sign yaw) applied to (ox, oy, 0).
    let (s, c) = (fixed::sin(sign_yaw), fixed::cos(sign_yaw));
    let pos = [sign[0] * 256 + fixed::mul(ox, c), sign[1] * 256 + oy, sign[2] * 256 - fixed::mul(ox, s)];
    let heading = (centered(rnd(), 0x3000) as i16).wrapping_add(yaw_to_player).wrapping_add(0x8000u16 as i16);
    let vel_y = zero(rnd(), 2 * 256) + 3 * 256;
    let speed = zero(rnd(), 2 * 256) + 3 * 256;
    let (bx, bz) = if count >= 4 {
        (zero(rnd(), 10) + 6, zero(rnd(), 10) + 6)
    } else {
        (zero(rnd(), 7) + 3, zero(rnd(), 7) + 3)
    };
    let vel_sy = centered(rnd(), 0x1800) as i16;
    let direction = if rnd() < 1 << 22 { 1 } else { -1 };
    Piece {
        parts, kind, parent, state: STATE_AIR, count, pos, vel_y, speed, heading, rot_x: 0, rot_y: sign_yaw, spin_x: 0, spin_z: 0,
        vel_sx: 0, vel_sy, vel_sz: 0, air: 100, direction, bounce_x: bx as i8, bounce_z: bz as i8, bounce_count: 0,
        spin_x_up: false, spin_z_up: false,
    }
}

/// `Math_ApproachS` with scale 1: step `value` toward `target` by at most `max`.
#[inline(always)]
fn approach_s(value: &mut i16, target: i16, max: i16) {
    let diff = target.wrapping_sub(*value);
    *value = value.wrapping_add(diff.clamp(-max, max));
}

/// One spin axis of the air update: `spinRot` follows `spinVel`, which falls by 0x800 a tick (not below -0xC00) and is
/// cleared when the piece lies on the ground with the spin back at zero.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
fn spin_axis(rot: &mut i16, vel: &mut i16, up: bool, on_ground: bool) {
    if up {
        *rot = rot.wrapping_add(*vel);
        *vel = vel.wrapping_sub(0x800);
        if *rot <= 0 && on_ground { *rot = 0; *vel = 0; }
    } else {
        *rot = rot.wrapping_sub(*vel);
        *vel = vel.wrapping_sub(0x800);
        if *rot >= 0 && on_ground { *rot = 0; *vel = 0; }
    }
    if *vel < -0xC00 { *vel = -0xC00; }
}

impl Piece {
    /// One `ENKANBAN_AIR` update (`Actor_MoveXZGravity`, the spin, the bounce on the floor). `background` moves a point from
    /// the old to the new position against the room (walls, floor) and says whether it stands on the floor. Returns whether
    /// the piece bounced this tick (a dust puff and a sound in the original). `ENKANBAN_GROUND` pieces do nothing.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn step(&mut self, mut rnd: impl FnMut() -> u32, background: impl FnOnce([i32; 3], [i32; 3]) -> ([i32; 3], bool)) -> bool {
        if self.state != STATE_AIR { return false; }
        let before = self.pos;
        // Actor_MoveXZGravity: gravity -1, no faster than -20 down.
        self.vel_y = (self.vel_y - 256).max(-20 * 256);
        self.pos[0] += fixed::mul(self.speed, fixed::sin(self.heading));
        self.pos[2] += fixed::mul(self.speed, fixed::cos(self.heading));
        self.pos[1] += self.vel_y;
        let (pos, on_ground) = background(before, self.pos);
        self.pos = pos;
        let mut bounced = false;
        spin_axis(&mut self.spin_x, &mut self.vel_sx, self.spin_x_up, on_ground);
        spin_axis(&mut self.spin_z, &mut self.vel_sz, self.spin_z_up, on_ground);
        if on_ground {
            if self.bounce_count == 0 {
                self.bounce_count += 1;
                self.vel_y = self.vel_y * -3 / 10;
                self.heading = self.heading.wrapping_add(centered(rnd(), 16384) as i16);
            } else {
                self.vel_y = 0;
            }
            self.speed = self.speed * 7 / 10;
            if self.spin_x == 0 && self.bounce_x != 0 {
                self.vel_sx = i16::from(self.bounce_x) * 0x200;
                self.bounce_x = (self.bounce_x - 5).max(0);
                self.spin_x_up = rnd() < 1 << 22;
                bounced = true;
            }
            if self.spin_z == 0 && self.bounce_z != 0 {
                self.vel_sz = i16::from(self.bounce_z) * 0x200;
                self.bounce_z = (self.bounce_z - 5).max(0);
                self.spin_z_up = rnd() < 1 << 22;
                bounced = true;
            }
            approach_s(&mut self.rot_x, (i32::from(self.direction) * 0x4000) as i16, 0x2000);
        } else {
            self.rot_y = self.rot_y.wrapping_add(self.vel_sy);
            self.rot_x = self.rot_x.wrapping_add((i32::from(self.direction) * 0x7D0) as i16);
        }
        if self.air > 0 {
            self.air -= 1;
            if self.air == 0 { self.state = STATE_GROUND; }
        }
        bounced
    }

    /// The draw transform: `Draw`'s `RotY(rot.y) * RotX(rot.x) * T(0, 0, zShift) * RotX(spin.x) * RotY(spin.z) * T(offset)` as a
    /// Q12 rotation and the translation the nesting folds into the position, in model units (the offset and z shift as the
    /// original writes them, before the sign's 0.01 scale: the caller scales both).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn pose(&self) -> (Mat3I16, [i32; 3]) {
        let [ox, oy] = offset_q8(self.kind);
        // The inner offset in model units: -offset / scale (scale 0.01) and the model's 100 unit z shift.
        let [w, h] = SIZE[usize::from(self.kind).min(18)];
        let z_shift = {
            let a = (fixed::sin(self.spin_x).abs() * i32::from(h)) >> 12;
            let b = (fixed::sin(self.spin_z).abs() * i32::from(w)) >> 12;
            -(a.max(b)) * i32::from(self.direction)
        };
        let spin = rot_x16(self.spin_x).mul(&rot_y16(self.spin_z));
        let lean = rot_y16(self.rot_y).mul(&rot_x16(self.rot_x));
        let inner = spin.transform(Vec3I16::new((-ox * 100 / 256) as i16, (-oy * 100 / 256) as i16, -100));
        let local = lean.transform(Vec3I16::new(inner[0] as i16, inner[1] as i16, (inner[2] + z_shift) as i16));
        (lean.mul(&spin), [local[0], local[1], local[2]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(prev: [i32; 3], next: [i32; 3]) -> ([i32; 3], bool) {
        if next[1] <= 0 { ([next[0], 0, next[2]], next[1] <= prev[1]) } else { (next, false) }
    }

    #[test]
    fn sign_loses_lock_nine_updates_after_final_cut_only() {
        let left = i32::from(LEFT_HALF);
        let all = i32::from(ALL_PARTS);
        let cooldown = message_closed(0);
        assert!(targetable(left));
        let mut state = all | cooldown | next_target_bits(left, all);
        for _ in 0..9 {
            assert!(targetable(state));
            assert!(!readable(state));
            assert_eq!(next_message_bits(state), cooldown);
            state = all | next_message_bits(state) | next_target_bits(state, all);
        }
        assert!(!targetable(state));
        assert!(!targetable(state | ITEM_HIT | (6 << HIT_SHIFT)));
        assert!(targetable(next_target_bits(state, 0) | next_message_bits(state)));
        assert_eq!(next_target_bits(all | (8 << TARGET_SHIFT), 0), 0);
    }

    #[test]
    fn stick_and_jump_break_the_post_even_with_a_vertical_swing() {
        use crate::sword::*;
        assert!(!post_hit(false, true, DMG_SLASH_KOKIRI));
        for blade in [DMG_DEKU_STICK, DMG_JUMP_MASTER, DMG_JUMP_KOKIRI] {
            assert!(post_hit(false, true, blade));
            assert!(!post_hit(false, false, blade));
        }
        assert!(post_hit(true, false, DMG_SLASH_KOKIRI));
    }

    #[test]
    fn the_child_board_accepts_seeds_and_nut_bursts_and_preserves_message_cooldown() {
        use crate::item_hits::{Attack, ItemHits, DMG_SLINGSHOT, DMG_DEKU_NUT};
        let owner = crate::actor_owner::ActorOwner { profile: 0x141, slot: 1, generation: 4 };
        for (y, dmg, connects) in [(-8, DMG_SLINGSHOT, true), (46, DMG_SLINGSHOT, false), (0, DMG_DEKU_NUT, true)] {
            let mut hits = ItemHits::new();
            assert!(!hits.forest_prop(owner, [0; 3], true));
            let blast = dmg == DMG_DEKU_NUT;
            assert!(hits.stage_at(Attack { from: [0, y, -60], to: [0, y, 60],
                radius: if blast { 200 } else { 4 }, height: if blast { 200 } else { 0 }, dmg, damage: 1, tag: 0 }));
            hits.end_tick();
            assert_eq!(hits.forest_prop(owner, [0; 3], true), connects);
        }
        let mut state = message_closed(0) | ITEM_HIT;
        assert!(take_item_hit(&mut state));
        assert!(!take_item_hit(&mut state));
        assert_eq!(state, message_closed(0));
        assert_eq!(CUT_FLAGS[CUT_POST as usize], ALL_PARTS);
    }

    #[test]
    fn closing_a_sign_blocks_twenty_whole_board_updates() {
        let hit = 6 << HIT_SHIFT;
        assert!(readable(hit));
        let mut sign = message_closed(hit);
        assert_eq!(sign & (7 << HIT_SHIFT), hit);
        for _ in 0..20 {
            assert!(!readable(sign));
            sign = next_message_bits(sign);
        }
        assert!(readable(sign));
        let cut = i32::from(PART_UPPER_LEFT);
        assert!(!readable(cut));
        assert_eq!(next_message_bits(message_closed(cut)), message_closed(0));
        assert_eq!(next_message_bits(0), 0);
    }

    #[test]
    fn swings_cut_what_the_decomp_table_says() {
        // Forward slash: the left half; the side slashes: the top; the stab: the whole board and post.
        assert_eq!(cut_for(0, 0), CUT_VERT_L);
        assert_eq!(cut_for(4, 0), CUT_HORIZ);
        assert_eq!(cut_for(8, 0x1000), CUT_HORIZ);
        assert_eq!(cut_for(12, 0), CUT_POST);
        assert_eq!(cut_for(2, 0), CUT_DIAG_R);
        assert_eq!(cut_for(2, 0x4001), CUT_DIAG_L);
        assert_eq!(cut_for(24, 0), CUT_POST);
        // From behind the left half is on the other side.
        assert_eq!(cut_for(0, 0x4001), CUT_VERT_R);
        assert_eq!(cut_for(0, i16::MIN), CUT_VERT_R);
        assert_eq!(cut_for(0, 0x4000), CUT_VERT_L);
        assert_eq!(CUT_FLAGS[usize::from(CUT_VERT_L)], LEFT_HALF);
        assert_eq!(CUT_FLAGS[usize::from(CUT_POST)] & PART_POST_STAND, 0);
    }

    #[test]
    fn piece_types_follow_the_if_chain() {
        assert_eq!(piece_type(LEFT_HALF), 4);
        assert_eq!(piece_type(RIGHT_HALF), 3);
        assert_eq!(piece_type(UPPER_HALF), 1);
        assert_eq!(piece_type(ALL_PARTS), 0);
        assert_eq!(piece_type(PART_POST_UPPER), 17);
        assert_eq!(piece_type(PART_POST_LOWER | PART_POST_STAND), 18);
        assert_eq!(piece_type(PART_LOWER_LEFT), 12);
        assert_eq!(piece_type(PART_POST_STAND), 0);
        assert_eq!(part_count(ALL_PARTS), 10);
        assert_eq!(part_count(LEFT_HALF), 4);
    }

    #[test]
    fn successive_cuts_leave_the_rest() {
        // Left half, then the right half from the other side, then the post: three pieces, only the stand stays.
        let mut whole = PARTS;
        let mut pieces = 0;
        for cut in [CUT_VERT_L, CUT_VERT_R, CUT_POST] {
            let piece = CUT_FLAGS[usize::from(cut)] & whole;
            assert_ne!(piece, 0);
            whole &= !CUT_FLAGS[usize::from(cut)];
            pieces += 1;
        }
        assert_eq!((pieces, whole), (3, PART_POST_STAND));
        // Nothing left to cut: the piece would be empty and the original kills it.
        assert_eq!(CUT_FLAGS[usize::from(CUT_HORIZ)] & whole, 0);
    }

    #[test]
    fn a_thrown_piece_falls_bounces_and_settles() {
        let mut state = 12345u32;
        let mut rnd = move || { state = state.wrapping_mul(1664525).wrapping_add(1013904223); (state >> 9) & 0x7f_ffff };
        let mut piece = throw(3, [100, 50, 100], 0x4000, 0x2000, LEFT_HALF, &mut rnd);
        assert_eq!((piece.kind, piece.count, piece.state), (4, 4, STATE_AIR));
        assert!(piece.vel_y >= 3 * 256 && piece.vel_y < 5 * 256);
        assert!(piece.speed >= 3 * 256 && piece.speed < 5 * 256);
        // Born 10 units left of the sign's middle, along its facing's x axis (yaw 0x4000 turns x to -z).
        assert_eq!(piece.pos[1], 50 * 256 + 440 * 256 / 10);
        assert_eq!(piece.pos[0], 100 * 256);
        assert_eq!(piece.pos[2], 100 * 256 + 10 * 256);
        let mut bounces = 0;
        for tick in 0..120 {
            if piece.step(&mut rnd, flat) { bounces += 1; }
            if piece.state == STATE_GROUND { assert_eq!(tick, 99); break; }
            assert!(piece.pos[1] >= 0);
        }
        assert!(bounces >= 1, "a four part piece bounces at least once");
        assert_eq!(piece.state, STATE_GROUND);
        assert_eq!(piece.pos[1], 0);
        // On the ground it no longer moves.
        let at = piece.pos;
        assert!(!piece.step(&mut rnd, flat));
        assert_eq!(piece.pos, at);
        // It lies flat on its face: shape rotation x approaches +-0x4000.
        assert_eq!(piece.rot_x.unsigned_abs(), 0x4000);
    }

    #[test]
    fn pose_is_a_rotation_about_the_sign_when_nothing_moved() {
        let piece = throw(0, [0; 3], 0, 0, ALL_PARTS, || 1 << 22);
        let (m, t) = piece.pose();
        // Fresh piece: no lean, no spin: identity, the inner offset (0, -44, -1 world units) in model units.
        assert_eq!(m.m, [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]]);
        assert_eq!(t, [0, -4400, -100]);
    }
}
