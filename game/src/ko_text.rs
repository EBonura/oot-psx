//! The Kokiri villagers' (En_Ko, child Link) text: `EnKo_GetTextIdChild` and the INFTABLE flag `EnKo_UpdateTalkState` sets when the
//! box closes (`TEXT_STATE_CLOSING`), both from ovl_En_Ko/z_en_ko.c. No mask reactions (the port has no masks) and no adult text.
//!
//! Each type checks, in this order: EVENTCHKINF_40 (Zelda's Letter), the Kokiri Emerald, its INFTABLE flag, else its first line.
//! A zero id or flag is a check the original does not make for that type. The flag is set only when the line that closed is the
//! type's first line (0x1005 sets INFTABLE_1E, ... 0x10D7 sets INFTABLE_B7); the flags never change during a talk, so the line the
//! talk opened with is this same function's answer at the close.
use crate::save::SaveContext;

/// One type: `[EVENTCHKINF_40 line, Emerald line, INFTABLE flag, repeat line, first line]`.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.rodata")]
static TEXT: [[u16; 5]; 13] = [
    [0x1025, 0x1042, 0, 0, 0x1004],          // ENKO_TYPE_CHILD_0
    [0x1023, 0x1043, 0x1E, 0x1006, 0x1005],  // 1
    [0x1022, 0, 0, 0, 0x1007],               // 2
    [0x1021, 0x1044, 0x22, 0x1009, 0x1008],  // 3
    [0x1097, 0x1042, 0x24, 0x100B, 0x100A],  // 4
    [0x10B0, 0x1043, 0x26, 0x100D, 0x100C],  // 5 (the shop awning)
    [0x10B5, 0x1043, 0x28, 0x1019, 0x100E],  // 6
    [0, 0, 0, 0, 0x1035],                    // 7 (interiors from here to 11; not placed in the forest)
    [0, 0, 0, 0, 0x1038],                    // 8
    [0, 0x104B, 0, 0, 0x103C],               // 9
    [0, 0x104C, 0, 0, 0x103D],               // 10
    [0, 0, 0, 0, 0x103E],                    // 11
    [0x10DA, 0x10D9, 0xB7, 0x10D8, 0x10D7],  // ENKO_TYPE_CHILD_FADO
];

/// Saria (En_Sa) rides the En_Ko villager paths as this type (`actors::Actor::ko_type`): her text below, her skeleton
/// (`gameplay_objects::SARIA`) for the draw and the frame counts.
pub const SARIA: u8 = 13;
/// Her clips are flagged with this bit beside the Kokiri ones (`actors::ko_anim_for_type`); the low bits index `saria.skm`'s clips
/// (`gSariaWaitArmsToSideAnim`, then the greeting's run, look-up and wave: `sAnimationInfo1` 3, 1 and 2).
pub const SARIA_ANIM: u8 = 0x80;
pub const SARIA_ANIM_IDLE: u8 = SARIA_ANIM;
pub const SARIA_ANIM_RUN: u8 = SARIA_ANIM | 1;
/// `gSariaLookUpArmExtendedAnim`, played once and held (`ANIMMODE_ONCE`).
pub const SARIA_ANIM_LOOK_UP: u8 = SARIA_ANIM | 2;
pub const SARIA_ANIM_WAVE: u8 = SARIA_ANIM | 3;
/// `EnSa_ChangeAnim(this, cue->id)` for the cue ids of her Kokiri Forest greeting: 1 looks up, 2 waves, 3 runs, 4 stands with
/// arms at her sides (`sAnimationInfo1`).
pub const fn saria_cue_clip(cue: u16) -> u8 {
    match cue {
        1 => SARIA_ANIM_LOOK_UP,
        2 => SARIA_ANIM_WAVE,
        3 => SARIA_ANIM_RUN,
        _ => SARIA_ANIM_IDLE,
    }
}

/// `EnSa_GetTextId` in Kokiri Forest (no masks and no Saria's Song in the port) and the INFTABLE flag `EnSa_UpdateTalkState` sets
/// when that line closes (`u16::MAX` for none). Each rung is (condition, INFTABLE flag of its repeat line, repeat, first line): the
/// Emerald (INFTABLE_SARIA_SPOKE_IN_HER_HOUSE), Mido's refusal (EVENTCHKINF_MIDO_DENIED_DEKU_TREE_ACCESS; INFTABLE_SARIA_WAS_TOLD_ABOUT_MIDO),
/// her greeting (INFTABLE_SARIA_GREETED_LINK; INFTABLE_SARIA_NOTICED_FAIRY), else 0x1001. 0x1001 is the line of the greeting cutscene
/// (gKokiriForestSariaGreetingCs, main.rs `greeting_tick`), which plays before any talk while the flag is clear; the rung stays for
/// the original's order (a close of it sets the flag, as EnSa_BecomeIdle does).
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn saria(save: &SaveContext) -> (u16, u16) {
    let info = |flag| save.info(flag).unwrap_or(false);
    let (flag, repeat, first) = if save.inventory.quest_items & (1 << 18) != 0 {
        (0x05, 0x1048, 0x1047)
    } else if save.event_check(0x02).unwrap_or(false) {
        (0x03, 0x1032, 0x1031)
    } else if info(0x00) {
        (0x01, 0x1003, 0x1002)
    } else {
        (0x00, 0x1001, 0x1001)
    };
    if info(flag) { (repeat, u16::MAX) } else { (first, flag) }
}

/// `EnKo_GetTextIdChild` for type `ty` (0 for a type the original has no case for); Saria's for [`SARIA`].
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn text_id(ty: u8, save: &SaveContext) -> u16 {
    if ty == SARIA { return saria(save).0; }
    let Some(&[later, emerald, flag, repeat, first]) = TEXT.get(usize::from(ty)) else { return 0 };
    if later != 0 && save.event_check(0x40).unwrap_or(false) {
        later
    } else if emerald != 0 && save.inventory.quest_items & (1 << 18) != 0 {
        emerald
    } else if flag != 0 && save.info(flag).unwrap_or(false) {
        repeat
    } else {
        first
    }
}

/// `EnKo_UpdateTalkState` at `TEXT_STATE_CLOSING`: the type's first line sets its INFTABLE flag.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn close_talk(ty: u8, save: &mut SaveContext) {
    if ty == SARIA {
        let (id, flag) = saria(save);
        if flag != u16::MAX { let _ = save.set_info(flag, true); }
        // 0x1031 also sets EVENTCHKINF_SARIA_WAS_TOLD_ABOUT_MIDO.
        if id == 0x1031 { let _ = save.set_event_check(0x03, true); }
        return;
    }
    if let Some(&[_, _, flag, _, first]) = TEXT.get(usize::from(ty)) {
        if flag != 0 && text_id(ty, save) == first {
            let _ = save.set_info(flag, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The section 3 table of the Kokiri parity review, typed out from `EnKo_GetTextIdChild`: fresh, after the first talk, with the
    /// Emerald, with EVENTCHKINF_40.
    const EXPECTED: [(u8, u16, u16, u16, u16); 8] = [
        (0, 0x1004, 0x1004, 0x1042, 0x1025),
        (1, 0x1005, 0x1006, 0x1043, 0x1023),
        (2, 0x1007, 0x1007, 0x1007, 0x1022),
        (3, 0x1008, 0x1009, 0x1044, 0x1021),
        (4, 0x100A, 0x100B, 0x1042, 0x1097),
        (5, 0x100C, 0x100D, 0x1043, 0x10B0),
        (6, 0x100E, 0x1019, 0x1043, 0x10B5),
        (12, 0x10D7, 0x10D8, 0x10D9, 0x10DA),
    ];

    #[test]
    fn forest_types_follow_the_original_ladder() {
        for (ty, fresh, repeat, emerald, later) in EXPECTED {
            let mut save = SaveContext::new_game();
            assert_eq!(text_id(ty, &save), fresh, "type {ty} fresh");
            close_talk(ty, &mut save);
            assert_eq!(text_id(ty, &save), repeat, "type {ty} after the first talk");
            // A second close (the repeat line) changes nothing.
            close_talk(ty, &mut save);
            assert_eq!(text_id(ty, &save), repeat, "type {ty} after the second talk");
            save.inventory.quest_items |= 1 << 18;
            assert_eq!(text_id(ty, &save), emerald, "type {ty} with the Emerald");
            save.set_event_check(0x40, true).unwrap();
            assert_eq!(text_id(ty, &save), later, "type {ty} with EVENTCHKINF_40");
        }
    }

    #[test]
    fn only_the_first_line_writes_a_flag_and_only_its_own() {
        // INFTABLE_1E, 22, 24, 26, 28, B7: the six flags EnKo_UpdateTalkState sets for child lines.
        let flags = [(1u8, 0x1Eu16), (3, 0x22), (4, 0x24), (5, 0x26), (6, 0x28), (12, 0xB7)];
        for (ty, flag) in flags {
            let mut save = SaveContext::new_game();
            close_talk(ty, &mut save);
            for (_, other) in flags {
                assert_eq!(save.info(other).unwrap(), other == flag, "type {ty} flag {other:#x}");
            }
        }
        for ty in [0u8, 2] {
            let mut save = SaveContext::new_game();
            close_talk(ty, &mut save);
            assert!(flags.iter().all(|&(_, flag)| !save.info(flag).unwrap()), "type {ty} sets no flag");
        }
        // With the Emerald the box that closes is the Emerald line: the first-talk flag stays clear.
        let mut save = SaveContext::new_game();
        save.inventory.quest_items |= 1 << 18;
        close_talk(1, &mut save);
        assert!(!save.info(0x1E).unwrap());
    }

    /// Every line a forest Kokiri can open in the port is cooked (`make extract`, the Makefile's KO_LATER_IDS), carries its own text
    /// id and plays through the gameplay box (no event, choice or persistent ending). The EVENTCHKINF_40 lines are not cooked.
    #[test]
    fn reachable_forest_lines_are_cooked_and_play() {
        let root = std::env::var("OOT_MIDO_DATA").expect("actual cooked native data required");
        let mut ids: Vec<u16> = EXPECTED.iter().flat_map(|&(_, fresh, repeat, emerald, _)| [fresh, repeat, emerald]).collect();
        for id in ids {
            let bytes = std::fs::read(format!("{root}/text/msg_{id:#X}.omsg").replace("0X", "0x")).unwrap();
            let message = crate::message::Message::new(&bytes).unwrap_or_else(|| panic!("{id:#x} parses"));
            assert_eq!(message.text_id, id);
            assert!(message.gameplay_supported(), "{id:#x} plays as a gameplay talk");
        }
    }

    #[test]
    fn interior_and_unknown_types() {
        let mut save = SaveContext::new_game();
        assert_eq!([7, 8, 9, 10, 11].map(|ty| text_id(ty, &save)), [0x1035, 0x1038, 0x103C, 0x103D, 0x103E]);
        save.inventory.quest_items |= 1 << 18;
        assert_eq!([9, 10].map(|ty| text_id(ty, &save)), [0x104B, 0x104C]);
        assert_eq!(text_id(14, &save), 0);
    }

    /// EnSa_GetTextId / EnSa_UpdateTalkState: fresh 0x1001 (the greeting), then 0x1002 once, then 0x1003; after Mido turns Link
    /// away 0x1031 once, then 0x1032; with the Emerald 0x1047 once, then 0x1048.
    #[test]
    fn saria_ladder() {
        let mut save = SaveContext::new_game();
        let mut talk = |save: &mut SaveContext| { let id = text_id(SARIA, save); close_talk(SARIA, save); id };
        assert_eq!([talk(&mut save), talk(&mut save), talk(&mut save), talk(&mut save)], [0x1001, 0x1002, 0x1003, 0x1003]);
        assert!(save.info(0x00).unwrap() && save.info(0x01).unwrap());
        save.set_event_check(0x02, true).unwrap();
        assert_eq!([talk(&mut save), talk(&mut save)], [0x1031, 0x1032]);
        assert!(save.event_check(0x03).unwrap() && save.info(0x03).unwrap());
        save.inventory.quest_items |= 1 << 18;
        assert_eq!([talk(&mut save), talk(&mut save)], [0x1047, 0x1048]);
        assert!(save.info(0x05).unwrap());
        let root = std::env::var("OOT_MIDO_DATA").expect("actual cooked native data required");
        for id in [0x1001u16, 0x1002, 0x1003, 0x1031, 0x1032, 0x1047, 0x1048] {
            let bytes = std::fs::read(format!("{root}/text/msg_{id:#X}.omsg").replace("0X", "0x")).unwrap();
            let message = crate::message::Message::new(&bytes).unwrap_or_else(|| panic!("{id:#x} parses"));
            assert_eq!(message.text_id, id);
            assert!(message.gameplay_supported(), "{id:#x} plays as a gameplay talk");
        }
    }
}
