//! The held item's stance: `Player_SetModelGroup` (z_player_lib.c) and `GET_PLAYER_ANIM` (z_player.c).
//!
//! A held item action (`PLAYER_IA_*`) selects a model group, the group selects an animation type
//! (`gPlayerModelTypes[group][PLAYER_MODELGROUPENTRY_ANIM]`), and the animation type picks the clip every locomotion group plays
//! (`D_80853914[group * PLAYER_ANIMTYPE_MAX + type]`). The tables are comparisons on the item action and the group, not constant
//! arrays: this runs in an overlay, which cannot read a table out of the resident image.
//!
//! Only the locomotion rows are ported so far (wait, walk, run; the other groups, and the model group's hands and back, grow here):
//! animation type 3 (the Deku Stick, the Biggoron Sword, the Hammer) stands, walks and runs with the `_long` fighter clips, and
//! type 1 (a drawn sword with a shield: `normal_walk`, `fighter_run`) is selected by the tables but has no clips in the body bank
//! yet. The type 3 clips are appended to the body bank, after `nwait` (extractor `skm.rs`, `want`).

/// `PLAYER_IA_*` of the items this port holds in a hand (decomp numbering).
pub const IA_NONE: u8 = 0;
pub const IA_SWORD_KOKIRI: u8 = 4;
pub const IA_DEKU_STICK: u8 = 6;
pub const IA_SLINGSHOT: u8 = 15;

/// Body-bank clips of the held-item stances (indices in `link.skm`).
pub const FIGHTER_WAIT_LONG: u8 = 26;
pub const FIGHTER_WALK_LONG: u8 = 27;
pub const FIGHTER_RUN_LONG: u8 = 28;

/// `sPlayerItemActionModelGroups` (the model-group enumerators of z64player.h as numbers: 2 sword and shield, 3 default, 5 BGS,
/// 6 bow and slingshot, 7 explosives, 8 boomerang, 9 hookshot, 10 stick and fishing pole, 11 hammer, 12 ocarina, 13 Ocarina of Time,
/// 14 bottles, 15 sword).
#[optimize(size)]
pub fn model_group(item_action: u8) -> u8 {
    match item_action {
        1 => 15,
        2 | 6 => 10,
        3 | 4 => 2,
        5 => 5,
        7 => 11,
        8..=15 | 23 => 6,
        16 | 17 => 9,
        18 | 19 => 7,
        20 => 8,
        28 => 12,
        29 => 13,
        30..=42 => 14,
        _ => 3,
    }
}

/// `Player_SetModelGroup`'s animation type: the group's entry of `gPlayerModelTypes`, 0 for the Hylian-shield sword group, and 0 for
/// the types below 3 without a shield.
#[optimize(size)]
pub fn anim_type(model_group: u8, shield: bool) -> u8 {
    let kind = match model_group {
        0 => 2,
        1 | 2 => 1,
        5 | 10 | 11 => 3,
        6 | 9 => 4,
        7 => 5,
        _ => 0,
    };
    if model_group == 1 || (kind < 3 && !shield) { 0 } else { kind }
}

/// The animation type of a held item action, with or without a shield equipped.
#[optimize(size)]
pub fn anim_type_of(item_action: u8, shield: bool) -> u8 {
    anim_type(model_group(item_action), shield)
}

/// The body-bank clip a locomotion group plays in `anim_type`. `base` is the free-hands clip (`ANIM_IDLE`, `ANIM_WALK` or
/// `ANIM_RUN`, indices 0 to 2); any other clip is not a locomotion group and stays as it is.
#[optimize(size)]
pub fn clip(anim_type: u8, base: u8) -> u8 {
    match (anim_type, base) {
        (3, 0) => FIGHTER_WAIT_LONG,
        (3, 1) => FIGHTER_WALK_LONG,
        (3, 2) => FIGHTER_RUN_LONG,
        _ => base,
    }
}

/// Whether `anim` is the idle clip of some stance (the idle of the animation type that is current may differ).
#[optimize(size)]
pub fn is_idle(anim: u8) -> bool {
    anim == 0 || anim == FIGHTER_WAIT_LONG
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stick_is_animation_type_3_whatever_the_shield() {
        assert_eq!(model_group(IA_DEKU_STICK), 10);
        assert_eq!(anim_type_of(IA_DEKU_STICK, false), 3);
        assert_eq!(anim_type_of(IA_DEKU_STICK, true), 3);
        assert_eq!(clip(3, 0), FIGHTER_WAIT_LONG);
        assert_eq!(clip(3, 1), FIGHTER_WALK_LONG);
        assert_eq!(clip(3, 2), FIGHTER_RUN_LONG);
    }

    #[test]
    fn a_drawn_sword_has_animation_type_1_only_with_a_shield() {
        assert_eq!(anim_type_of(IA_SWORD_KOKIRI, true), 1);
        assert_eq!(anim_type_of(IA_SWORD_KOKIRI, false), 0);
        // No clips of its own yet: the free ones.
        assert_eq!((clip(1, 0), clip(1, 1), clip(1, 2)), (0, 1, 2));
    }

    #[test]
    fn empty_hands_the_slingshot_and_bottles_keep_the_free_clips() {
        for ia in [IA_NONE, IA_SLINGSHOT, 27, 30, 40, 66] {
            let kind = anim_type_of(ia, true);
            assert_eq!((clip(kind, 0), clip(kind, 1), clip(kind, 2)), (0, 1, 2), "item action {ia}");
        }
        // The slingshot is its own animation type (4), which has no clips of its own yet.
        assert_eq!(anim_type_of(IA_SLINGSHOT, true), 4);
    }

    #[test]
    fn the_model_group_table_matches_the_decomp() {
        // (item action, group) spot checks against sPlayerItemActionModelGroups.
        for (ia, group) in [(0, 3), (1, 15), (2, 10), (3, 2), (5, 5), (7, 11), (8, 6), (14, 6), (16, 9), (18, 7), (20, 8), (21, 3), (23, 6),
            (27, 3), (28, 12), (29, 13), (30, 14), (42, 14), (43, 3), (66, 3)] {
            assert_eq!(model_group(ia), group, "item action {ia}");
        }
    }
}
