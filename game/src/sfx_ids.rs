//! The original's sound ids that Link's sword moves, the Deku Stick and the hops start (`sword.rs`, `player.rs`), apart from
//! `sfx.rs` so the host tests' copies of those modules name them too.

/// The blade's sounds as it turns on (func_80833A20): the swing, the third swing of a kind's hard swing, and Link's child
/// voices with them (`NA_SE_VO_LI_SWORD_N` / `_L` + 0x20, `ageProperties->unk_92`); the spin's `NA_SE_IT_ROLLING_CUT`
/// (EnMThunder_EmptySpinAttack: no magic, no spin wave), the Deku Stick breaking (func_80842AC4).
pub const NA_SE_IT_SWORD_SWING: u16 = 0x1801;
pub const NA_SE_IT_SWORD_SWING_HARD: u16 = 0x1818;
pub const NA_SE_IT_ROLLING_CUT: u16 = 0x1823;
pub const NA_SE_IT_WOODSTICK_BROKEN: u16 = 0x181D;
/// A swing that strikes a wall (func_80842DF4): the hard wall and the soft dirt wall.
pub const NA_SE_IT_WALL_HIT_HARD: u16 = 0x181A;
pub const NA_SE_IT_WALL_HIT_SOFT: u16 = 0x181B;
/// A swing that strikes a wooden wall (CollisionCheck_SpawnShieldParticlesWood, from func_80842DF4).
pub const NA_SE_IT_REFLECTION_WOOD: u16 = 0x1837;
/// A blade that strikes a hard collider (`CollisionCheck_HitSolid`: `ATELEM_SFX_NORMAL` against `COL_MATERIAL_HARD`, the Gossip
/// Stone) plays the shield's bounce; the Deku Stick's `ATELEM_SFX_WOOD` plays `NA_SE_IT_REFLECTION_WOOD`.
pub const NA_SE_IT_SHIELD_BOUND: u16 = 0x1806;
pub const NA_SE_IT_SHIELD_REFLECT_SW: u16 = 0x1808;
pub const NA_SE_IT_SWORD_STRIKE: u16 = 0x1811;
/// The Gossip Stone's wobble as a hit starts it (`func_80A4E910`).
pub const NA_SE_EN_STALKID_ATTACK: u16 = 0x3831;
pub const NA_SE_VO_LI_SWORD_N_KID: u16 = 0x6820;
pub const NA_SE_VO_LI_SWORD_L_KID: u16 = 0x6821;
/// The backflip's roll and a side hop's skip (func_8083BCD0).
pub const NA_SE_PL_THROW: u16 = 0x083A;
pub const NA_SE_PL_ROLL: u16 = 0x083C;
pub const NA_SE_PL_SKIP: u16 = 0x083D;
/// The chime of a button at the title and of Yes to saving or continuing.
pub const NA_SE_SY_PIECE_OF_HEART: u16 = 0x4823;
/// Each rupee as the counter moves (`Interface_Update`).
pub const NA_SE_SY_RUPY_COUNT: u16 = 0x482F;
/// The four pairs of notes `NA_SE_SY_TIMER`'s script strikes in turn, an effect each (`audio_cook.rs` cooks them under these ids).
pub const TIMER_PAIR: u16 = 0xF301;
