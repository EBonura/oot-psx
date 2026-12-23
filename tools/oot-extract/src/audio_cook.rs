//! Audio cook: the original game's sequences and the instrument samples they play, written as the
//! SDK's `psx-seq` containers.
//!
//! The work is the SDK's clean-room `psx-seq-cook` (it reads the cartridge's audio tables from the
//! published data layout and holds no code from any decompilation); this file only chooses which
//! songs go together and where the results land.
//!
//! ## Areas
//!
//! The SPU has 512 KB and the Kokiri forest theme alone needs about 245 KB of samples, so the
//! samples a scene needs are an *area bank* that stays in SPU RAM while the player is in that area.
//! Songs of one area share one bank, so moving between them (Kokiri Forest to Link's House) is a
//! song change, not a reload. A bank is cooked with its ADPCM on a 2048 byte boundary, so the game
//! can stream it from the disc one sector at a time straight into SPU RAM.
//!
//! ## Output (`--audio <dir>`)
//!
//! ```text
//! area_<name>.psqb   the area's bank (PSQB): tables, then sector-aligned SPU-ADPCM
//! song_<name>.psq    one song (PSQ1) per sequence
//! sfx.osfb           the sound effects (OSFB v2: samples and, per sound id, the voices the original plays)
//! audio-report.txt   what was cooked
//! ```

use psx_seq_cook::cook::{cook_songs, Options};
use psx_seq_cook::sfx::{cook_effects, CookedEffectSet};
use psx_seq_cook::n64::{resolve_seq, AudioData};
use psx_seq_cook::rom::Rom;
use std::path::Path;

/// Bytes in a CD-ROM mode 1 sector: the bank's ADPCM starts on one.
const SECTOR: usize = 2048;

/// Songs that share one sample bank.
struct Area {
    name: &'static str,
    /// `(file name, sequence name)`; sequence names are the game's own numbering.
    songs: &'static [(&'static str, &'static str)],
    /// The area's own sounds, which travel with its bank (an OSFX extension, `game/src/sfx.rs` extend).
    sounds: &'static [u16],
    /// Where their tables go: `false` in front of the fanfares in the fanfare sector (the forest's: few sounds), `true` on
    /// a sector of their own after it, which the game keeps in the second sector of the bank-table buffer (the bank's
    /// own tables must then fit in one).
    sounds_apart: bool,
    /// The sound sets of the area's cutscenes (the forest's: the new game's flight, the Deku Tree's ending up to Farore, its last
    /// part), each taking the place of [`Area::sounds`] while its cutscene runs (`game/src/music.rs` load_cut): `(file, ids)`, each
    /// written as `<name>_<file>.osfx` (its ADPCM, then its OSFX table sector last, so the game can stream it through the pack slot
    /// while a song plays), and the play sounds again as `<name>_play.osfx` (the bank's fanfare sector and the play sounds' ADPCM).
    cut_sets: &'static [(&'static str, &'static [u16])],
}

/// The areas this port plays music in.
const AREAS: &[Area] = &[
    // Kokiri Forest and the Kokiri houses (Link's House): one font family, no reload between them.
    Area {
        name: "forest",
        songs: &[
            ("kokiri", "KOKIRI"),
            ("link_house", "LINK_HOUSE"),
            ("deku_tree_cs", "DEKU_TREE_CS"),
            ("navi_opening", "NAVI_OPENING"),
            // The Spiritual Stone's tune (Part9 of the Deku Tree's ending starts it: Audio_PlaySequenceInCutscene plays it as a
            // fanfare, over a main track its script has faded out, so the port plays it as a song of its own).
            ("spiritual_stone", "SPIRITUAL_STONE"),
            // The chest's two fanfares play over whichever area the chests are in, so each is cooked
            // against that area's bank.
            ("chest_open_forest", "OPEN_TRE_BOX"),
            ("item_get_forest", "ITEM_GET"),
            // The Fairy Ocarina's fanfare (Saria's farewell on the bridge starts it at frame 420: a fanfare over the faded main
            // track, Audio_PlaySequenceInCutscene, so the port plays it as a song of its own). Lost Woods plays on the forest bank.
            // Last: the samples only it plays travel apart, with the farewell's set ([`ocarina_tail`]).
            ("oca_fairy_get", "OCA_FAIRY_GET"),
        ],
        sounds: PLAY_IDS,
        sounds_apart: false,
        cut_sets: &[("cut", FOREST_CUT_IDS), ("flight", FLIGHT_IDS), ("part9", PART9_IDS), ("part9b", PART9B_IDS), ("farewell", FAREWELL_IDS), ("creation", CREATION_IDS),
            ("gods", GODS_IDS), ("triforce", TRIFORCE_IDS), ("aurora", AURORA_IDS), ("valley", VALLEY_IDS)],
    },
    Area {
        name: "shop",
        songs: &[("shop", "SHOP")],
        sounds: SHOP_IDS,
        sounds_apart: false,
        cut_sets: &[],
    },
    // Inside the Deku Tree: its theme, the chest's two fanfares (the tree's big chests: the Map, the Slingshot, the Compass), and
    // the tree's own sounds (its enemies, the scrubs, the doors and the room objects), which do not fit in SPU RAM beside the
    // forest's or the lair's. The opening fanfare's samples lengthen every entry into the tree; its tables and the item fanfare
    // do not fit the fanfare sector beside the tree's sound tables, so those go on a sector of their own (as the lair's).
    Area {
        name: "deku",
        songs: &[("deku_tree", "INSIDE_DEKU_TREE"), ("item_get_deku", "ITEM_GET"), ("small_item_deku", "SMALL_ITEM_GET"), ("chest_open_deku", "OPEN_TRE_BOX")],
        sounds: TREE_IDS,
        sounds_apart: true,
        cut_sets: &[],
    },
    // Gohma's lair: the boss theme (from her drop, `BossGoma_Encounter`), the boss-clear theme (`BossGoma_Defeated`), the heart
    // container's fanfare in the item-get slot (`func_8084DFF4`: NA_BGM_HEART_GET), and the lair's sounds (Gohma, her larvae, the
    // nut, the warp). The boss theme alone plays from 226 KB of samples, so the lair has a bank of its own; the tree's theme is not
    // in it (the lair is silent until the boss theme; on the cartridge the tree's theme carries on into the antechamber).
    Area {
        name: "lair",
        songs: &[("boss", "BOSS"), ("boss_clear", "BOSS_CLEAR"), ("heart_get", "HEART_GET")],
        sounds: LAIR_IDS,
        sounds_apart: true,
        cut_sets: &[("clear", LAIR_CLEAR_IDS)],
    },
    // The title screen and the file select, before any scene is live.
    Area {
        name: "title",
        songs: &[("title", "TITLE")],
        sounds: &[],
        sounds_apart: false,
        cut_sets: &[],
    },
    Area {
        name: "fileselect",
        songs: &[("file_select", "FILE_SELECT")],
        sounds: FILE_SELECT_IDS,
        sounds_apart: false,
        cut_sets: &[],
    },
    // Hyrule Field (scene sequence NA_BGM_FIELD_LOGIC, a logic script with no notes of its own that starts its parts on another
    // player with `ldseq`): its day loop, the first part (FIELD_INIT) then the eleven day parts in the logic's order (a random part
    // other than the last one: `game/src/music.rs` field_next). The parts after the first travel together in one pack that rides in
    // the Field's own bundle (`field_day.pak`), so a part change reads nothing from the disc. The forest's play sounds come with
    // the bank, as in the forest (the Field has the same bushes, rocks and Navi's call).
    Area {
        name: "field",
        songs: &[
            ("field_init", "FIELD_INIT"),
            ("field_day_1", "FIELD_DEFAULT_1"),
            ("field_day_2", "FIELD_DEFAULT_2"),
            ("field_day_3", "FIELD_DEFAULT_3"),
            ("field_day_4", "FIELD_DEFAULT_4"),
            ("field_day_5", "FIELD_DEFAULT_5"),
            ("field_day_6", "FIELD_DEFAULT_6"),
            ("field_day_7", "FIELD_DEFAULT_7"),
            ("field_day_8", "FIELD_DEFAULT_8"),
            ("field_day_9", "FIELD_DEFAULT_9"),
            ("field_day_a", "FIELD_DEFAULT_A"),
            ("field_day_b", "FIELD_DEFAULT_B"),
            // Last, outside the random day loop. All instruments already live in this bank.
            ("owl", "OWL"),
        ],
        sounds: FIELD_IDS,
        sounds_apart: true, // The table outgrew the 1,200 bytes after the music tables.
        cut_sets: &[],
    },
    // The nightmare's fanfare (the flythrough's songs, the Deku Tree's theme and `NAVI_OPENING`, sit in the forest bank).
    Area {
        name: "intro",
        songs: &[("opening_ganon", "OPENING_GANON")],
        sounds: &[],
        sounds_apart: false,
        cut_sets: &[],
    },
    // Link's death (`func_80836448`: Audio_StopBgmAndFanfare, then NA_BGM_GAME_OVER as a fanfare with nothing after it). It can
    // come in any scene, so it has a bank of its own, read when he dies; the scene he continues in reads its own back.
    Area {
        name: "gameover",
        songs: &[("game_over", "GAME_OVER")],
        // NA_SE_VO_LI_DOWN (child) and NA_SE_PL_BOUND, frame 60 of his fall (D_808545F0).
        sounds: &[0x682B, 0x0850],
        sounds_apart: false,
        cut_sets: &[],
    },
];

/// The sounds this port can ask for, by the original's sound ids (`bank << 12 | 0x800 | index`).
///
/// The footsteps are the original's walk sounds, one per floor material; 0x4803 is the rupee pickup. [`LINK_IDS`] follow.
/// The enemies' sounds are not resident: only the Deku Tree has those enemies, so they travel with its bank ([`TREE_IDS`]).
/// The wall impact (0x083E) lives in area banks. Neither it nor the unused lava
/// footstep (0x0807, 10.5 KB) needs a permanent slot. The floor materials in the cooked collision are
/// 0, 2, 6, 8, 9, 10 and 13. z_bgcheck's sSurfaceMaterialToSfxOffset turns 9 into bridge (11) and 13 into carpet (9).
/// Carpet only occurs in kokiri_home5, which always plays the Link House score. Its waveform and the
/// pot effects borrow the Kokiri-only instrument together. Iron boots (13) are not a surface sound. Recheck this set when adding scenes.
const EFFECT_IDS: &[u16] = &[
    // Link's footsteps by floor material (NA_SE_PL_WALK_GROUND + the floor's sound offset)
    0x0800, 0x0802, 0x0806, 0x0808, 0x080A, 0x080B,
    // rupee pickup
    0x4803,
];

/// Link's sounds that are not in [`EFFECT_IDS`] yet, after them in the same resident table. Link's voices play
/// from the effects soundfont's sound list, which the SDK probe cannot follow on its own (`sfx_list.rs`).
const LINK_IDS: &[u16] = &[
    // func_80833A20 as the blade turns on: NA_SE_IT_SWORD_SWING with Link's child swing voice (NA_SE_VO_LI_SWORD_N + 0x20),
    // NA_SE_IT_SWORD_SWING_HARD with NA_SE_VO_LI_SWORD_L + 0x20 for the third swing of a kind (the spin: the voice alone; the
    // jump slash: the swing alone): each its own sound, the game plays them together
    0x1801, 0x6820, 0x1818, 0x6821,
    // NA_SE_IT_ROLLING_CUT as a spin is let go (EnMThunder_EmptySpinAttack, with the hard swing), NA_SE_IT_WOODSTICK_BROKEN
    // (func_80842AC4), NA_SE_PL_ROLL and NA_SE_PL_SKIP of the backflip and the side hops (func_8083BCD0)
    0x1823, 0x181D, 0x083C, 0x083D, 0x083A,
    // NA_SE_IT_WALL_HIT_HARD and _SOFT, and NA_SE_IT_REFLECTION_WOOD: a swing that strikes a wall (func_80842DF4)
    0x181A, 0x181B, 0x1837,
    // Link's child hurt voice (NA_SE_VO_LI_DAMAGE_S + 0x20): func_80837C0C
    0x6825,
];

/// The interface's sounds, after [`LINK_IDS`] in the resident table: every area opens text boxes, the pause menu and
/// the Z-target lock, so they cannot travel with one area's bank. They share one sample (but the lock's). The interface
/// sounds whose scripts play the synthetic wave instruments find no voice in the SDK's probe and are not here:
/// NA_SE_SY_CANCEL is absent. chime.rs cooks _ERROR, _LOCK_OFF, _PIECE_OF_HEART and _FSEL_ERROR.
const SYSTEM_IDS: &[u16] = &[
    // NA_SE_SY_MESSAGE_PASS (Message_ShouldAdvance), NA_SE_SY_MESSAGE_END (the end of the last box's text, Message_DrawText),
    // NA_SE_SY_DECIDE (the box closed, Message_Update; a pause choice, KaleidoScope_Update)
    0x4818, 0x482E, 0x4808,
    // NA_SE_SY_WIN_OPEN and NA_SE_SY_WIN_CLOSE: the pause menu opened and closed (func_800F64E0); NA_SE_SY_WIN_SCROLL_LEFT
    // and _RIGHT: its page turned (KaleidoScope_SetupPageSwitch)
    0x4800, 0x4801, 0x4825, 0x4826,
    // NA_SE_SY_LOCK_ON (a hostile actor) and NA_SE_SY_LOCK_ON_HUMAN (any other), as the Z-target lock takes hold (Attention_Update)
    0x4830, 0x4810,
    // NA_SE_SY_ATTENTION_ON: the camera takes a Z view or a talk (Camera_RequestModeImpl). Its slide is `game/src/sfx.rs`'s.
    0x480C,
    // NA_SE_SY_CAMERA_ZOOM_UP and _DOWN: the minimap turned off and on (Minimap_Draw)
    0x4813, 0x4814,
    // NA_SE_SY_RUPY_COUNT: each rupee as the counter moves (Interface_Update). The pickup's shimmer, with chime.rs's note beside it.
    0x482F,
];

/// Both motion cues reuse the looping wave in Navi’s targeting call.
const NAVI_MOTION: &[u16] = &[0x281B, 0x285F];

/// Navi's no-target hint can start inside the Kokiri Shop while her timer continues to run. Link's shield, his hand change and
/// his sword ([`SWORD_IDS`]) as anywhere.
const SHOP_IDS: &[u16] = &[0x685F, 0x181F, 0x1826, 0x0835, 0x1802, 0x1803, 0x083E, 0x6824, 0x6843, NAVI_MOTION[0], NAVI_MOTION[1]];

/// The file select's own sounds, with its bank: NA_SE_SY_FSEL_CURSOR, _DECIDE_S, _DECIDE_L, _CLOSE, _ERROR (FileSelect_*), and the
/// copy's and the erase's: NA_SE_EV_DIAMOND_SWITCH (FileSelect_CopyAnim3, FileSelect_EraseConfirm) and NA_SE_OC_ABYSS
/// (FileSelect_EraseAnim1).
const FILE_SELECT_IDS: &[u16] = &[0x4839, 0x483A, 0x483B, 0x483C, 0x483D, 0x28BA, 0x5801];

/// Kokiri Forest's own sounds in play: they travel with the forest's music bank (an OSFX extension after its fanfare pack,
/// `game/src/music.rs` load_bank), because SPU RAM has no room for them beside the nightmare's bank. The forest's cutscene
/// sounds are [`FOREST_CUT_IDS`]: both sets beside the forest's music do not fit SPU RAM.
const FOREST_IDS: &[u16] = &[
    // NA_SE_EV_PLANT_BROKEN: a bush cut (EnKusa_Main)
    0x284E,
    // Navi's "Hey!" as her C-up call starts (NA_SE_VO_NA_HELLO_2, Interface_SetNaviCall 0x1D)
    0x685F,
    // NA_SE_EV_TBOX_UNLOCK and NA_SE_EV_TBOX_OPEN: the chest's lid at frames 30 and 90 (EnBox_Open)
    0x281F, 0x2820,
    // NA_SE_PL_PULL_UP_ROCK and NA_SE_EV_ROCK_BROKEN: a small rock lifted and broken (EnIshi_Wait, EnIshi_Fly; game/src/lift.rs)
    0x086A, 0x2852,
    // NA_SE_PL_PULL_UP_POT and NA_SE_EV_POT_BROKEN: a pot lifted (ObjTsubo_SetupLiftedUp) and broken (ObjTsubo_AirBreak,
    // ObjTsubo_WaterBreak; game/src/lift.rs)
    0x086F, 0x2887,
    // NA_SE_VO_RT_LAUGH_0: Saria's laugh, the sound control code of her text 0x100F (Message_DrawText)
    0x6863,
    // The sound control codes of the forest's texts (Message_DrawText): NA_SE_VO_Z0_SMILE_0 in Navi's forced text 0x218
    // (En_Wonder_Talk2). Her "Listen!" (NA_SE_VO_NA_HELLO_3) in her wake-up text 0x1095 in Link's house plays from the flight's set,
    // which stays through the wake-up ([`FLIGHT_IDS`]); the play sounds come back as play starts (`forest_play_live.osfx`).
    0x686D,
    // NA_SE_EV_WATER_WALL: the small waterfall by the river's mouth, En_River_Sound params 1 (RS_SMALL_WATERFALL,
    // EnRiverSound_Draw: Actor_PlaySfx every frame, held and placed by distance; game/src/river_sound.rs)
    0x2828,
    // The roll (0x083C) is already resident via LINK_IDS. Keep only the child auto-jump voice here.
    0x6834,
    // NA_SE_EV_WOODPLATE_BOUND as a thrown sign piece bounces on the floor (EnKanban_Update; game/src/actors/world.rs). Its
    0x28B4,
    // NA_SE_EV_WOODDOOR_OPEN is added separately by forest_sounds during the Deku Tree score.
    // NA_SE_PL_PULL_UP_PLANT is not needed: child Link cannot pull a bush up (game/src/lift.rs).
    // The Gossip Stone (game/src/gossip.rs): NA_SE_IT_SHIELD_BOUND as the blade bounces off it (CollisionCheck_HitSolid), here
    // since the dead footsteps left EFFECT_IDS. The wobble itself belongs to RIVER_IDS.
    0x1806,
    // NA_SE_IT_DEKU: a thrown Deku Nut bursting (EnArrow_Fly, ARROW_NUT; game/src/held_items.rs), anywhere in play. Its two samples
    // (784 + 3,040 B) fit since the resident enemy samples Kokiri Forest never plays stopped being kept below its bank
    // ([`share_with_lair`]): the bank starts that much lower.
    0x182B,
    // Player defense raises and lowers the shield. Keep existing effect indices stable.
    0x181F, 0x1826,
    // NA_SE_IT_SWORD_PUTAWAY (the sword sheathed, func_808328EC; the shield's sample whole, 368 B more) and NA_SE_PL_CALM_HIT (Link
    // pats his tunic in the fidget). Link changes items, jumps and lands on dirt, and draws his sword.
    // Keep Field's existing row order. Both areas carry these common sounds, including the voice
    // on a roll into a wall and the Slingshot's shot, draw, reflect and flick.
    0x1802, 0x0871, 0x6824, 0x0835, 0x0810, 0x0820, 0x1803, 0x1820, 0x1821, 0x1825, 0x1835,
    // EnKanban_Update plays the two attacks when it throws a cut piece.
    0x1811,
];

const RIVER_IDS: &[u16] = &[0x3831, 0x2889, 0x288A, 0x0864, 0x0863, 0x28C5, 0x6863, 0x683A, 0x0839];

const PLAY_IDS: &[u16] = &{
    let mut ids = [0; FOREST_IDS.len() + 4 + NAVI_MOTION.len()];
    ids.split_at_mut(FOREST_IDS.len()).0.copy_from_slice(FOREST_IDS);
    // Only Saria's post-greeting 0x1002 (its continuation 0x100F) has
    // the laugh. Inside her house she gives 0x1047 or 0x1048. Keep the
    // original laugh in room 0 and use the freed dry slot for contact damage.
    assert!(ids[8] == 0x6863);
    ids[8] = 0x083F;
    // The room 2 chest's two unique waves must directly follow the
    // fanfare instruments so the same room transfer restores both.
    ids[1] = 0x281F;
    ids[2] = 0x2820;
    ids[3] = 0x685F;
    ids[FOREST_IDS.len()] = 0x083E;

    ids[FOREST_IDS.len() + 1] = 0x0809;
    ids[FOREST_IDS.len() + 2] = 0x28A8;
    ids[FOREST_IDS.len() + 3] = 0x6843;
    ids.split_at_mut(FOREST_IDS.len() + 4).1.copy_from_slice(NAVI_MOTION);
    ids
};

/// The Field has a smaller music bank. Retain every forest row at its original index,
/// then add Link's wall impact, the owl's wing beats and Navi's call while targeting.
const FIELD_IDS: &[u16] = &{
    let mut ids = [0; FOREST_IDS.len() + 8 + NAVI_MOTION.len()];
    ids.split_at_mut(FOREST_IDS.len()).0.copy_from_slice(FOREST_IDS);
    ids[FOREST_IDS.len()] = 0x083E;
    ids[FOREST_IDS.len() + 1] = 0x3926;
    ids[FOREST_IDS.len() + 2] = 0x28A8;
    ids[FOREST_IDS.len() + 3] = 0x683A;
    ids[FOREST_IDS.len() + 4] = 0x0830;
    ids[FOREST_IDS.len() + 5] = 0x0831;
    ids[FOREST_IDS.len() + 6] = 0x6823;
    ids[FOREST_IDS.len() + 7] = 0x6843;
    ids.split_at_mut(FOREST_IDS.len() + 8).1.copy_from_slice(NAVI_MOTION);
    ids
};

/// The sword's own two sounds: NA_SE_IT_SWORD_PUTAWAY and NA_SE_IT_SWORD_PICKOUT (the blade sheathed and drawn, func_808328EC).
const SWORD_IDS: &[u16] = &[0x1802, 0x1803];


/// The sounds of the Deku Tree's ending from the blue warp's arrival to Farore (Parts 1, 6 and 7). The forest's cutscene sets take the
/// play sounds' place in SPU RAM while their cutscene runs (`game/src/music.rs` set_cut: from the blue warp's arrival to
/// ENTR_KOKIRI_FOREST_11, and the prologue's flight); the ending plays none of [`FOREST_IDS`]. The ending's sounds together do not fit
/// beside the forest's music, so its last part has a set of its own ([`PART9_IDS`]), read as that part starts (the cartridge loads
/// the creation story's scenes between the parts).
const FOREST_CUT_IDS: &[u16] = &[
    // NA_SE_EV_GOD_FLYING (held while Farore is drawn, DemoEffect_DrawGodLgt) and NA_SE_IT_DM_FLYING_GOD_DASH (her cue id 3,
    // DemoEffect_UpdateGodLgtFarore) in the ending's Part7. NA_SE_IT_DM_FLYING_GOD_PASS is not here: DemoEffect_UpdateGodLgtFarore
    // plays it only on ENTR_CUTSCENE_MAP_0 (the creation story's own scene).
    0x288B, 0x1841,
];

/// The creation story's sounds (the ending's parts outside Kokiri Forest, `game/src/story.rs`), read over the ending's set as the first
/// of them starts and back as Part7 starts (`game/src/main.rs` ending_update, `music::CUT_CREATION`).
const CREATION_IDS: &[u16] = &[
    // The vision (the cutscene map's layer 5, En_Viewer types 5 and 6, every update while actor cue 1 lasts): NA_SE_EV_BURNING
    // (SFX_PLAY_CENTERED) and NA_SE_EV_HORSE_RUN_LEVEL.
    0x28B3, 0x2878,
];

/// The goddesses' flight (Part3, Demo_Effect DEMO_EFFECT_GOD_LGT_*): NA_SE_EV_GOD_FLYING with each draw,
/// NA_SE_IT_DM_FLYING_GOD_PASS and _DASH at their frames (`music::CUT_GODS`). One set with all of Part8's is 41 KB over the room.
const GODS_IDS: &[u16] = &[0x288B, 0x1840, 0x1841, 0x1842];
/// Part8 up to its light column (`music::CUT_TRIFORCE`): the goddesses' flight and dash, the ring explosion (frame 143) and the
/// Triforce's hum.
const TRIFORCE_IDS: &[u16] = &[0x288B, 0x1841, 0x1842, 0x288C];
/// Part8 from frame 160, the goddesses gone (`music::CUT_AURORA`): the Triforce's hum and its light column's NA_SE_EV_AURORA.
const AURORA_IDS: &[u16] = &[0x288C, 0x288D];
/// Gerudo Valley's parts (Parts 4 and 5, `music::CUT_VALLEY`): En_River_Sound's river (NA_SE_EV_RIVER_STREAM) and big waterfall
/// (NA_SE_EV_WATER_WALL_BIG).
const VALLEY_IDS: &[u16] = &[0x2806, 0x2807];

/// The sounds of the ending's last part (Part9, scene layer 6: the Kokiri Emerald and the tree's death) up to the Emerald's hum: both
/// halves together do not fit beside the forest's music, so the death cry has a set of its own ([`PART9B_IDS`]), read over this one
/// once the hum has ended (`game/src/main.rs`, `music::CUT_PART9B`).
const PART9_IDS: &[u16] = &[
    // NA_SE_EV_WHITE_OUT: Demo_Effect's light at frame 197 of Kokiri Forest's layer 6 (DemoEffect_UpdateLightEffect), and
    // NA_SE_EV_SPIRIT_STONE: held by the Kokiri Emerald while its cue is not id 1 (DemoEffect_PlayJewelSfx; last asked for by
    // frame 697)
    0x2846, 0x286E,
];

/// Part9 from the Emerald's hum's end on: NA_SE_EV_DEKU_DEATH, the Great Deku Tree's death cry (CS_MISC_DEKU_TREE_DEATH, frame 783).
const PART9B_IDS: &[u16] = &[0x288E];

/// Saria's farewell on the bridge (Lost Woods from `ENTR_LOST_WOODS_9` while the farewell waits, `game/src/farewell.rs`): the set that
/// carries the Fairy Ocarina's fanfare's own samples ([`TAIL_SET`], [`ocarina_tail`]), and the waterfall of the play sounds (a set needs
/// one sound to arm). The farewell's other sounds on the cartridge (the message box's) are resident.
const FAREWELL_IDS: &[u16] = &[0x2828];

/// The forest cutscene set whose ADPCM starts with the bank's tail: the samples only `NA_BGM_OCA_FAIRY_GET` plays, left out of the
/// forest bank so every forest set starts that much lower in SPU RAM ([`ocarina_tail`]).
const TAIL_SET: &str = "farewell";

/// The new game's flight over Kokiri Forest (scene layer 7): ObjectKankyo_Fairies holds NA_SE_EV_NAVY_FLY on every frame and plays
/// NA_SE_VO_NA_HELLO_3 (frame 473), NA_SE_VO_NA_HELLO_2 (583), NA_SE_EV_NAVY_CRASH (763) and NA_SE_VO_RT_THROW (771); over the
/// village the room's En_River_Sound holds NA_SE_EV_WATER_WALL (`game/src/main.rs` flight_waterfall). Navi's "Hey!" and the
/// waterfall are in [`FOREST_IDS`] too, but the flight replaces those. The set stays through the wake-up in Link's House, whose
/// first text has Navi's "Listen!" (0x1095), and the play sounds are read over it while the house's theme plays on as play starts
/// (`game/src/music.rs` cut_now with CUT_OFF: `forest_play_live.osfx`, the play sounds with their table sector last).
const FLIGHT_IDS: &[u16] = &[0x2871, 0x6844, 0x685F, 0x2872, 0x6865, 0x2828];

/// Kokiri's meadow has five En_Karebaba (0x00C7), not En_Dekubaba (0x0055).
/// z_en_karebaba.c asks for mouth, death, landing and awakening. Keep every sample
/// those four use. Dungeon-only sounds are restored on entry to the tree, and
/// the lair carries its own copies of any samples it no longer shares.
const KOKIRI_ENEMY_IDS: &[u16] = &[0x3860, 0x3862, 0x387B, 0x39E2];

/// Resident footsteps Gohma's lair never plays: every floor of its collision has the dirt sound offset (SURFACE_SFX_OFFSET_DIRT,
/// `SurfaceType_GetSfxOffset`; the cooked ydan_boss collision has offset 0 on all 55 floor polygons), so Link walks and rolls there
/// on NA_SE_PL_WALK_GROUND alone. These are the walk sounds of every other floor the port's scenes have: the blue warp leaves the
/// lair for Kokiri Forest, and every scene on the forest bank, as the Deku Tree, reads them back after the lair. The samples only these play move after the enemy samples the lair keeps, so the lair's bank loads over them too
/// ([`lair_silent_last`]). The other walk sounds stay: the bytes moved are read back at every exit from the lair.
const LAIR_SILENT_IDS: &[u16] = &[0x0802, 0x0806, 0x0808, 0x080A, 0x080B];

/// Deku Baba (EnDekubaba), Skulltula (EnSt) and Skullwalltula (EnSw), as the dungeon owner's actors emit them: resident, at the
/// end of the bank, where Gohma's lair's bank may overwrite them.
const ENEMY_IDS: &[u16] = &[
    0x385C, 0x385D, 0x385E, 0x385F, 0x3860, 0x3861, 0x3862, 0x3863, 0x3868, 0x3869, 0x386A, 0x386B,
    0x387B, 0x3884, 0x3885, 0x388B, 0x388C, 0x388D, 0x389E, 0x39E0, 0x39E1, 0x39E2, 0x39F2,
];

/// The Deku Tree's own sounds, with its bank. The first [`TREE_SHARED_COUNT`] are every room's: their samples stay in SPU RAM while a room's
/// set ([`TREE_ROOM_SETS`]) takes the place of the others.
const TREE_IDS: &[u16] = &[
    // Door_Shutter: NA_SE_EV_SLIDE_DOOR_OPEN/CLOSE (DoorShutter_UpdateOpening, _Close), NA_SE_EV_STONE_BOUND as it lands
    0x2814, 0x281C, 0x281D,
    // NA_SE_EV_FOOT_SWITCH (ObjSwitch floor), Navi's "Hey!" (Interface_SetNaviCall), as in the forest
    0x2815, 0x685F,
    // Link's roll and auto-jump voice as in the forest, and the jump and landing sounds of the tree's floors (dirt and wood:
    // NA_SE_PL_JUMP and NA_SE_PL_LAND + the floor's sound offset, Player_PlayJumpingSfx, Player_PlayLandingSfx)
    0x083C, 0x6834, 0x0810, 0x081A, 0x0820, 0x082A,
    // The Slingshot as in [`LAIR_IDS`], the Deku Nut's burst, and a bush cut (EnKusa_Main's NA_SE_EV_PLANT_BROKEN): any room's
    0x0835, 0x1821, 0x1820, 0x1835, 0x1825, 0x182B, 0x284E,
    // NA_SE_EV_WEB_BROKEN and NA_SE_EV_WEB_VIBRATION (BgYdanSp), the chest's lock and lid (EnBox_Open)
    0x2862, 0x2861, 0x281F, 0x2820,
];
const TREE_SHARED_COUNT: usize = 18;
// The two shield cues reuse Tree samples. All two-sector room tables can carry their voices.
const TREE_GUARD: &[u16] = &[0x181F, 0x1826];
/// The least that the samples of the big chests' fanfare (`OPEN_TRE_BOX`) the other sets do without must free: what room 5's sounds need.
const CHEST_LEAD_MIN: usize = 38_608;
/// The room sets with a big chest's opening, beside the first: room 2's (the Slingshot), room 10's (the Compass).
const TREE_CHEST_SETS: &[&str] = &["rise", "lift"];

/// NA_SE_SY_TIMER, cooked as its four pairs of notes ([`timer_pairs`]).
const TIMER_ID: u16 = 0x2821;
/// The first pair's effect (`game/src/sfx_ids.rs` TIMER_PAIR).
const TIMER_PAIR: u16 = 0xF301;

/// The sounds of the Deku Tree's rooms that have their own, beside the shared ones: what the actors placed in the room ask for. The file
/// `deku_<name>.osfx` is read over the last room's as Link comes in (`game/src/music.rs` tree_room). The first is every other room's.
const TREE_ROOM_SETS: &[(&str, &[u16])] = &[
    // Each set includes the roll impact and Navi call either here or in the room cooker.
    // Room 0 (the webs, its chest): the bank's.
    ("rooms", TREE_IDS.split_at(TREE_SHARED_COUNT).1),
    // Room 5 (BgYdanHasi's timed water, the push block): NA_SE_EV_WATER_LEVEL_DOWN, the timer, NA_SE_EV_BLOCK_BOUND, NA_SE_EV_ROCK_SLIDE; Link in the
    // water: NA_SE_EV_DIVE_INTO_WATER, NA_SE_EV_JUMP_OUT_WATER, NA_SE_PL_DIVE_BUBBLE, NA_SE_PL_FACE_UP, NA_SE_PL_SWIM. The log's
    // NA_SE_EV_TOGE_STICK_ROLLING (BgYdanMaruta).
    ("water", &[0x6823, 0x6838, 0x28EC, 0x285E, TIMER_ID, 0x2835, 0x280A, 0x2889, 0x288A, 0x0864, 0x0863, 0x0839]),
    // Room 9 (the three scrubs by the pool): NA_SE_EN_NUTS_UP/DOWN/THROW/WALK/DAMAGE/FAINT, the reflected nut's NA_SE_EN_OCTAROCK_ROCK
    // (EnHintnuts), the bars, Link in the water.
    ("pool", &[0x6823, 0x0831, 0x683A, 0x387C, 0x387D, 0x387E, 0x387F, 0x3880, 0x3882, 0x38C0, 0x3878, 0x2859, 0x285A, 0x2889, 0x288A, 0x0864, 0x0863, 0x0839, 0x083E, 0x6824, 0x6843]),
    // Room 10 (BgYdanHasi's rising platforms, the torches, the chests, the Withered Baba, the Gold Skulltula): NA_SE_EV_ELEVATOR_MOVE, the timer.
    ("rise", &[0x6823, 0x2824, TIMER_ID, 0x2822, 0x281F, 0x2820, 0x2859, 0x285A, 0x3878, 0x39DA, 0x4843, 0x1808, 0x2831]),
    // Room 2 (the web, its chests): ObjLift_Shake and ObjLift_Fall, and BgYdanMaruta's shaking ladder, which shares the chest lid, then
    // NA_SE_EV_LADDER_DOUND.
    ("lift", &[0x2862, 0x2861, 0x281F, 0x2820, 0x2838, 0x2839, 0x2858, 0x2860]),
    // Rooms 3 and 6: the torches, the webs, the push block, the small chest, the Withered Babas, the bars, the Gold Skulltulas.
    ("crypt", &[0x6823, 0x6838, 0x683A, 0x2822, 0x2862, 0x2861, 0x2835, 0x280A, 0x281F, 0x2820, 0x3878, 0x2859, 0x285A, 0x39DA, 0x4843, 0x083E, 0x6824, 0x6843, 0x1808, 0x2831]),
    // Rooms 1 and 4 (a scrub each): as room 9's, without the water. Room 4 also has the eye switch chime (NA_SE_SY_TRE_BOX_APPEAR).
    ("scrub", &[0x6823, 0x0831, 0x0830, 0x683A, 0x387C, 0x387D, 0x387E, 0x387F, 0x3880, 0x3882, 0x38C0, 0x3878, 0x2859, 0x285A, 0x083E, 0x6824, 0x6843, 0x4807]),
    // Rooms 7 and 8: the eggs placed there and their larvae (En_Goma params > 5: the small larva's NA_SE_EN_GOMA_JR_* and NA_SE_EN_GOMA_EGG1/2,
    // game/src/goma.rs placed): EGG1 EGG2 WALK CRY DAM1 DAM2 DEAD LAND LAND2 (FREEZE, 0x389E, is resident); the torch, the webs, the Withered
    // Baba and the Gold Skulltula.
    ("nest", &[0x683A,
        0x3961, 0x3962, 0x395C, 0x395D, 0x395E, 0x395F, 0x3960, 0x39E5, 0x39E6, 0x3878, 0x2822, 0x2862, 0x2861, 0x39DA, 0x4843, 0x6824, 0x1808, 0x2831,
    ]),
];

/// Gohma's lair's own sounds, with its bank (`sounds_apart`), up to the blue warp: the warp's sample (35 KB) does not fit beside
/// them, so it comes with [`LAIR_CLEAR_IDS`], read over these as the warp appears (`game/src/gohma_world.rs`, `music::lair_clear`).
const LAIR_IDS: &[u16] = &[
    // NA_SE_EN_GOMA_* of Boss_Goma: WALK HIGH CLIM DOWN CRY1 CRY2 DAM1 DAM2 DEAD UNARI, DEMO_EYE LAST UNARI2 FAINT
    0x380A, 0x380B, 0x380C, 0x380D, 0x380E, 0x380F, 0x3810, 0x3811, 0x3812, 0x3813, 0x381B, 0x381C, 0x381D, 0x381E,
    // En_Goma (the larvae and their eggs): EGG1 EGG2 WALK CRY DAM1 DAM2 DEAD FREEZE, LAND LAND2, NA_SE_EN_EXTINCT
    0x3814, 0x3815, 0x3816, 0x3817, 0x3818, 0x3819, 0x381A, 0x381F, 0x39E3, 0x39E4, 0x3878,
    // The Deku Nut's burst (NA_SE_IT_DEKU; Link's throw voice is resident)
    0x182B,
    // The doorway block (Door_Shutter SHUTTER_GOHMA_BLOCK): NA_SE_EV_SLIDE_DOOR_CLOSE as it falls, NA_SE_EV_STONE_BOUND as it lands;
    // the antechamber's door as in the tree (open, close, landing, bars)
    0x281C, 0x281D, 0x2814, 0x2859, 0x285A,
    // The Slingshot (`game/src/held_items.rs`): NA_SE_PL_CHANGE_ARMS as it comes out, NA_SE_SY_CAMERA_ZOOM_UP into and out of the first
    // person view, NA_SE_IT_SLING_DRAW, _SHOT, _FLICK (an empty string) and _REFLECT (En_Arrow's seed striking)
    0x0835, 0x4813, 0x1821, 0x1820, 0x1835, 0x1825,
    // NA_SE_IT_SWORD_STRIKE: a blow on Gohma or a larva (CollisionCheck_SwordHitAudio). The set after the boss has no table room for it.
    0x1811,
    // Player defense raises and lowers the shield. Keep existing effect indices stable.
    0x181F, 0x1826,
    // [`SWORD_IDS`]
    0x1802, 0x1803,
    0x083F, 0x6843, NAVI_MOTION[0], NAVI_MOTION[1],
];

/// The lair's sounds once the blue warp appears (`BossGoma_Defeated` spawns it as Gohma's last sound, NA_SE_EN_GOMA_LAST, stops
/// being asked for): NA_SE_EV_LINK_WARP and the warp's NA_SE_EV_WARP_HOLE (Door_Warp1), and what can still be heard beside it: the
/// larvae (En_Goma, as in [`LAIR_IDS`]) and the Deku Nut's burst.
const LAIR_CLEAR_IDS: &[u16] = &[
    0x2826, 0x2825, 0x3814, 0x3815, 0x3816, 0x3817, 0x3818, 0x3819, 0x381A, 0x381F, 0x39E3, 0x39E4, 0x3878, 0x182B,
    // The Slingshot, as in [`LAIR_IDS`]
    0x0835, 0x4813, 0x1821, 0x1820, 0x1835, 0x1825,
    // Player defense raises and lowers the shield. Keep existing effect indices stable.
    0x181F, 0x1826,
    // [`SWORD_IDS`]
    0x1802, 0x1803,
    0x083F, 0x6843, NAVI_MOTION[0], NAVI_MOTION[1],
];

/// The play phases for the sound coverage check (`sound_coverage.rs`): each music area the scenes name, with every id it carries in
/// play: the resident ones (the enemy ids an area keeps: the forest only its Deku Babas', the lair none) and the area's own set
/// (the lair's with its set after the boss). The Deku Tree's are every room's together.
pub fn phases() -> Vec<(&'static str, std::collections::BTreeSet<u16>)> {
    let core = || EFFECT_IDS.iter().chain(LINK_IDS).chain(SYSTEM_IDS).copied().chain([crate::chime::CURSOR, crate::chime::LOCK_OFF, crate::chime::ID, crate::chime::ERROR, crate::chime::GET_ITEM, crate::chime::GET_BOXITEM, crate::chime::PIECE_OF_HEART, crate::chime::HP_RECOVER, crate::chime::HP_ALARM]);
    vec![
        ("field", core().chain(KOKIRI_ENEMY_IDS.iter().copied()).chain(FIELD_IDS.iter().copied()).collect()),
        ("forest", core().chain(KOKIRI_ENEMY_IDS.iter().copied()).chain(PLAY_IDS.iter().copied()).chain(RIVER_IDS.iter().copied()).chain([0x2866]).collect()),
        ("shop", core().chain(ENEMY_IDS.iter().copied()).chain(SHOP_IDS.iter().copied()).collect()),
        ("deku", core().chain(ENEMY_IDS.iter().copied()).chain(TREE_IDS.iter().copied()).chain([0x083F, 0x6827, 0x6828]).chain(TREE_ROOM_SETS.iter().flat_map(|s| s.1.iter().copied())).chain(SWORD_IDS.iter().copied()).chain(TREE_GUARD.iter().copied()).chain(NAVI_MOTION.iter().copied()).collect()),
        ("lair", core().chain(LAIR_IDS.iter().copied()).chain(LAIR_CLEAR_IDS.iter().copied()).collect()),
    ]
}

/// A looped voice the sequencer never let go within the long probe: the port stops it after this many 180 Hz updates (2 s),
/// unless the sound is held (`game/src/sfx.rs` play_held, the original's per-frame requests), which strikes it again.
const HELD_CAP: u32 = 360;
/// Held sounds whose original lasts a known time in the port: NA_SE_EV_ROCK_SLIDE for one push (12 ticks of ObjOshihiki_Push,
/// 108 updates; `sfx.rs` HELD strikes it again for the next push).
const HELD_CAPS: &[(u16, u32)] = &[(0x280A, 108)];
/// Looped sounds the game holds itself and ends when they are no longer asked for (`game/src/sfx.rs` hold_at): not capped.
/// NA_SE_EV_NAVY_FLY over the new game's flight, and the waterfall there.
/// NA_SE_EV_WATER_LEVEL_DOWN, NA_SE_EV_ELEVATOR_MOVE and NA_SE_EV_TOGE_STICK_ROLLING (`sfx.rs` sustain).
const HELD_AT_IDS: &[u16] = &[0x2831, 0x2871, 0x2828, 0x285E, 0x2824, 0x28EC, 0x28A8];

/// Time a voice keeps reading its sample after the sequencer let it go, before the port's release (`Adsr::default_tone`,
/// exponential, a few milliseconds) has silenced it: 100 ms, with a VBlank more for the mixer's rounding.
const TAIL_S: f64 = 0.1 + 1.0 / 60.0;

// Both Deku mixer lanes use Smart, which zeros volume at retirement.
// Even without the mute, default_tone's exponential release (0x27) from
// full scale takes 1389 samples at 44.1 kHz. Allow two NTSC fields for
// that decay and two for a late mixer tick, plus the guard block below.
// Keep the normal margin on loops and other banks.
const TREE_TAIL_S: f64 = 4.0 / 60.0;

/// Where the fanfares start in their sector (`game/src/music.rs`, the same constant): an area's own sound tables
/// (the forest's) go in front of them.
const FANFARE_AT: usize = 0x140;

/// SPU-ADPCM bytes of one block, and samples it holds.
const BLOCK: usize = 16;
const BLOCK_SAMPLES: usize = 28;

/// The cook of [`EFFECT_IDS`] from the cartridge's data, then [`LINK_IDS`] from the data with the sound lists made
/// visible ([`crate::sfx_list`]), in one table: a sample both use is stored once. [`EFFECT_IDS`] stay exactly what
/// they were (some of them have a sound-list voice too, the enemies' shared cry: not cooked here, see NOTES.md).
/// Returns the set, the unheard bytes cut, the first sample an area's bank may load over (the enemies' own, which Gohma's lair
/// keeps first), how many of them the lair keeps ([`share_with_lair`]), how many after those Kokiri Forest keeps (the core
/// samples the lair loads over, [`lair_silent_last`], then its Deku Babas', [`keep_first`]) and how many of those are core.
fn cook_effect_set(data: &AudioData) -> Result<(CookedEffectSet, usize, usize, usize, usize, usize), String> {
    let (mut patched, _) = crate::sfx_list::as_drums(data)?;
    let link_ids = [LINK_IDS, SYSTEM_IDS].concat();
    crate::sfx_list::check(data, &patched, &link_ids)?;
    let mut set = cook_effects(data, EFFECT_IDS).map_err(|e| e.to_string())?;
    let mut more = cook_effects(&patched, &link_ids).map_err(|e| e.to_string())?;
    long_releases(&patched, &mut more, true)?;
    // Compute each instrument's reach before sharing. In particular the bridge
    // footstep and second wood reflection both use source 0x63350. Keep the
    // longer of the two copies in core so the lair can still play the strike.
    // Both release guards and the full 3696-sample step survive the merge.
    let trimmed = trim_unheard(&mut more, 0) + trim_unheard(&mut set, 0);
    let at: Vec<usize> = more
        .samples
        .into_iter()
        .map(|psau| match set.samples.iter().position(|s| same_sample(s, &psau)) {
            Some(i) => {
                if psau.len() > set.samples[i].len() {
                    set.samples[i] = psau;
                }
                i
            }
            None => {
                set.samples.push(psau);
                set.samples.len() - 1
            }
        })
        .collect();
    for (id, mut voices) in more.effects {
        for v in &mut voices {
            v.source = at[v.source];
        }
        set.effects.push((id, voices));
    }
    crate::chime::append(&mut patched, &mut set)?;
    // The Deku Tree's enemies last (as the tree's own set cooked them: with the sound-list voices, trimmed): Gohma's lair
    // (which has none of them) loads its bank over them, and the next area that has them reads them back (sfx_enemies.adpcm, `game/src/sfx.rs` restore_enemies).
    let mut enemies = enemy_sounds(data)?;
    let kept = share_with_lair(&mut enemies, &lair_set(data)?.samples);
    let kokiri = keep_first(&mut enemies, kept, KOKIRI_ENEMY_IDS);
    let first = set.samples.len();
    let at: Vec<usize> = enemies
        .samples
        .into_iter()
        .map(|psau| match set.samples.iter().position(|s| *s == psau) {
            Some(i) if i < first => i,
            _ => {
                set.samples.push(psau);
                set.samples.len() - 1
            }
        })
        .collect();
    for (id, mut voices) in enemies.effects {
        for v in &mut voices {
            v.source = at[v.source];
        }
        set.effects.push((id, voices));
    }
    if at[..kept + kokiri].iter().enumerate().any(|(k, &i)| i != first + k) {
        return Err("an enemy sample Gohma's lair or Kokiri Forest keeps is also one of the core's: the kept samples would not follow the core".into());
    }
    let silent = lair_silent_last(&mut set, first, kept);
    // Save a voice index for the alarm without dropping either enemy cue.
    // Compare all fields after sample remapping, before quantization.
    use crate::sfx_limits::resident_id;
    for (id, voices) in &set.effects {
        let key = resident_id(*id);
        if key != *id && !set.effects.iter().any(|(k, v)| *k == key && v == voices) {
            return Err(format!("cannot share distinct effects {id:#06x} and {key:#06x}"));
        }
    }
    set.effects.retain(|(id, _)| resident_id(*id) == *id);
    Ok((set, trimmed, first - silent, kept, silent + kokiri, silent))
}

/// Move the core samples (before `first`) that only [`LAIR_SILENT_IDS`] play to just after the `kept` enemy samples Gohma's lair
/// keeps: the lair's bank starts where they start, Kokiri Forest's after them (they count among the samples it keeps, the
/// OSFB header's high nibble) and the read-back after the lair (`sfx_enemies.adpcm`) begins with them. Returns how many.
fn lair_silent_last(set: &mut CookedEffectSet, first: usize, kept: usize) -> usize {
    let silent = |n: usize| {
        let mut users = set.effects.iter().filter(|(_, v)| v.iter().any(|v| v.source == n)).peekable();
        users.peek().is_some() && users.all(|(id, _)| LAIR_SILENT_IDS.contains(id))
    };
    let moved: Vec<usize> = (0..first).filter(|&n| silent(n)).collect();
    let order: Vec<usize> = (0..first)
        .filter(|n| !moved.contains(n))
        .chain(first..first + kept)
        .chain(moved.iter().copied())
        .chain(first + kept..set.samples.len())
        .collect();
    let mut to = vec![0; order.len()];
    for (new, &old) in order.iter().enumerate() {
        to[old] = new;
    }
    for (_, voices) in &mut set.effects {
        for v in voices.iter_mut() {
            v.source = to[v.source];
        }
    }
    set.samples = order.iter().map(|&n| set.samples[n].clone()).collect();
    moved.len()
}

/// Move the samples from index `from` on that any of `ids` plays to the front of that part of `enemies` (in their order),
/// so an area that plays them keeps them and loads its bank over the rest. Returns how many.
fn keep_first(enemies: &mut CookedEffectSet, from: usize, ids: &[u16]) -> usize {
    let used = |n: usize| enemies.effects.iter().any(|(id, v)| ids.contains(id) && v.iter().any(|v| v.source == n));
    let mut order: Vec<usize> = (0..enemies.samples.len()).collect();
    order[from..].sort_by_key(|&n| !used(n));
    let count = order[from..].iter().filter(|&&n| used(n)).count();
    let mut to = vec![0; order.len()];
    for (new, &old) in order.iter().enumerate() {
        to[old] = new;
    }
    for (_, voices) in &mut enemies.effects {
        for v in voices.iter_mut() {
            v.source = to[v.source];
        }
    }
    enemies.samples = order.iter().map(|&n| enemies.samples[n].clone()).collect();
    count
}

/// Gohma's lair's own sounds ([`LAIR_IDS`]) as [`area_sounds`] cooks them, before they are written: the trimmed samples.
fn lair_set(data: &AudioData) -> Result<CookedEffectSet, String> {
    let (patched, _) = crate::sfx_list::as_drums(data)?;
    crate::sfx_list::check_adds_only(data, &patched, LAIR_IDS)?;
    let mut set = cook_effects(&patched, LAIR_IDS).map_err(|e| e.to_string())?;
    long_releases(&patched, &mut set, false)?;
    limit_rock_lifetime(&mut set);
    cap_held(&mut set);
    trim_unheard(&mut set, 0);
    Ok(set)
}

/// [`share_with_lair`]: the lair's cut of a shared sample is at least this many times the bytes the resident copy grows by.
const SHARE_GROWTH: usize = 4;

/// Whether two `.psau` samples are one sample of the cartridge cut at two lengths: the same container and audio header up to
/// the sample count, the same loop, and every byte of the shorter one's blocks equal to the longer one's, but the last block's
/// flags (a cut sample takes the original's end flags there, `truncate_psau`). At least four blocks.
fn same_sample(a: &[u8], b: &[u8]) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let n = short.len() - 32;
    n >= 4 * BLOCK
        && short[..8] == long[..8]
        && short[12..20] == long[12..20]
        && short[28..32] == long[28..32]
        && short[32..short.len() - BLOCK + 1] == long[32..short.len() - BLOCK + 1]
        && short[short.len() - BLOCK + 2..] == long[short.len() - BLOCK + 2..short.len()]
}

/// The enemy samples Gohma's lair plays too ([`same_sample`]) move to the front of `enemies`, each as long as the longer cut
/// of the two, so the lair's bank starts after them and its sounds play them where they are. Returns how many.
///
/// A sample the lair plays further than the enemies is shared only when the resident copy grows by at most a quarter of the
/// lair's cut ([`SHARE_GROWTH`]): the bytes it grows by are read at every boot and take SPU RAM from every area, the bytes
/// shared are read once per entry into the lair.
///
/// A sample no sound of Kokiri Forest plays ([`KOKIRI_ENEMY_IDS`]: the Skulltula's and the Skullwalltula's own) is not shared: a
/// kept sample sits below Kokiri Forest's bank, which would leave its bytes there unheard. It goes with the enemies the forest's
/// bank loads over (the Deku Tree reads them back with the rest), and the lair's own sounds carry a copy (their bank starts as much
/// lower, so the lair's SPU RAM to spare does not change).
fn share_with_lair(enemies: &mut CookedEffectSet, lair: &[Vec<u8>]) -> usize {
    let mut order: Vec<usize> = (0..enemies.samples.len()).collect();
    let shared = |s: &Vec<u8>| {
        lair.iter().find(|l| same_sample(s, l) && l.len().saturating_sub(s.len()) * SHARE_GROWTH <= l.len() - 32).cloned()
    };
    let kokiri = |i: usize| enemies.effects.iter().any(|(id, v)| KOKIRI_ENEMY_IDS.contains(id) && v.iter().any(|v| v.source == i));
    let share = |i: usize| if kokiri(i) { shared(&enemies.samples[i]) } else { None };
    order.sort_by_key(|&i| share(i).is_none());
    let kept = order.iter().filter(|&&i| share(i).is_some()).count();
    if std::env::var_os("OOT_AREA_SOUNDS_REPORT").is_some() {
        for (i, s) in enemies.samples.iter().enumerate() {
            if let Some(l) = shared(s) {
                eprintln!("  enemy sample {i}: {} B, lair cut {} B", s.len() - 32, l.len() - 32);
            }
        }
    }
    let samples: Vec<Vec<u8>> = order
        .iter()
        .map(|&i| {
            let s = &enemies.samples[i];
            match share(i) {
                Some(l) if l.len() > s.len() => l,
                _ => s.clone(),
            }
        })
        .collect();
    let mut to = vec![0; order.len()];
    for (new, &old) in order.iter().enumerate() {
        to[old] = new;
    }
    for (_, voices) in &mut enemies.effects {
        for v in voices.iter_mut() {
            v.source = to[v.source];
        }
    }
    enemies.samples = samples;
    kept
}

/// The Deku Tree's enemies ([`ENEMY_IDS`]) as an area's own sounds are cooked ([`area_sounds`]): from the data with the sound
/// lists made visible (the enemies' shared cry the plain cook misses), the long probe's releases, the held caps, and the bytes
/// no voice reaches cut.
fn enemy_sounds(data: &AudioData) -> Result<CookedEffectSet, String> {
    let (patched, _) = crate::sfx_list::as_drums(data)?;
    crate::sfx_list::check_adds_only(data, &patched, ENEMY_IDS)?;
    let mut set = cook_effects(&patched, ENEMY_IDS).map_err(|e| e.to_string())?;
    long_releases(&patched, &mut set, false)?;
    cap_held(&mut set);
    trim_unheard(&mut set, 0);
    Ok(set)
}

/// A looped voice the sequencer never let go ends after [`HELD_CAP`] (or its [`HELD_CAPS`] time).
fn cap_held(set: &mut CookedEffectSet) {
    for (id, voices) in &mut set.effects {
        if HELD_AT_IDS.contains(id) {
            continue;
        }
        let cap = HELD_CAPS.iter().find(|(h, _)| h == id).map_or(HELD_CAP, |&(_, cap)| cap);
        for v in voices.iter_mut() {
            if v.looped && v.released_after.is_none() {
                v.released_after = Some(cap);
            }
        }
    }
}

/// CHAN_231C repeats two layers for as long as the ladder shakes. The SDK
/// follows 126 updates, short of the 20 gameplay ticks at 20 Hz (180 updates).
/// Keep every onset in the shake and the original releases of the last pair.
fn ladder_slide(voices: &mut Vec<psx_seq_cook::sfx::EffectVoice>, recs: &[crate::nightmare_sfx::Rec]) -> Result<(), String> {
    const END: u32 = 1 + 20 * (180 / 20);
    let n = recs.iter().take_while(|r| r.start < END).count();
    if voices.is_empty() || voices.len() > n || n != 22 || recs.len() <= n
        || voices.iter().zip(recs).any(|(v, r)| v.source != voices[0].source
            || v.pitch_q12 != r.pitch || v.starts_after != r.start)
    {
        return Err("ladder slide probe disagrees with the original two layers".into());
    }
    let template = voices[0];
    voices.clear();
    for pair in recs[..n].chunks_exact(2) {
        if pair[0].start != pair[1].start {
            return Err("ladder slide layers out of sync".into());
        }
        for r in pair {
            if r.adpcm_off != recs[0].adpcm_off {
                return Err("ladder slide changed sample".into());
            }
            let mut v = template;
            v.starts_after = r.start;
            v.pitch_q12 = r.pitch;
            v.left = r.left;
            v.right = r.right;
            v.released_after = Some(r.released.and_then(|end| end.checked_sub(r.start))
                .ok_or("ladder slide missing release")?);
            voices.push(v);
        }
    }
    Ok(())
}

/// The SDK's probe follows a sound for 0.7 s; a voice still sounding then has no release and the port would play its
/// sample to the end. Follow each sound longer (the nightmare's long probe, 8 s) and take the release it sees, when
/// that probe keyed the same voices (same pitches, same starts) as the SDK's.
/// With `strict` false a sound the long probe keys differently keeps the SDK's voices as they are.
fn long_releases(data: &AudioData, set: &mut CookedEffectSet, strict: bool) -> Result<(), String> {
    let probe = crate::nightmare_sfx::NatureProbe::general(data)?;
    for (id, voices) in &mut set.effects {
        if *id != 0x2858 && voices.iter().all(|v| v.released_after.is_some()) {
            continue;
        }
        let recs = probe.run(&[(0, &crate::nightmare_sfx::sfx_request(*id))], 1500)?;
        if *id == 0x2858 {
            ladder_slide(voices, &recs)?;
            continue;
        }
        let same = recs.len() == voices.len()
            && recs.iter().zip(voices.iter()).all(|(r, v)| r.pitch == v.pitch_q12 && r.start == v.starts_after);
        if !same && strict {
            return Err(format!("sound {id:#06x}: the long probe keyed other voices than the SDK's"));
        }
        if same {
            for (r, v) in recs.iter().zip(voices.iter_mut()) {
                if v.released_after.is_none() {
                    v.released_after = r.released.map(|e| e - r.start);
                }
            }
            continue;
        }
        // The long probe follows the script further (more voices after the SDK's 0.7 s): each SDK voice takes the release of
        // the first unused long-probe voice with its pitch and start.
        let mut used = vec![false; recs.len()];
        for v in voices.iter_mut() {
            if let Some(k) = (0..recs.len()).find(|&k| !used[k] && recs[k].pitch == v.pitch_q12 && recs[k].start == v.starts_after) {
                used[k] = true;
                if v.released_after.is_none() {
                    v.released_after = recs[k].released.map(|e| e - recs[k].start);
                }
            }
        }
    }
    Ok(())
}

/// En_Ishi plays NA_SE_EV_ROCK_BROKEN at a fixed world position for
/// 20 game updates, then z_sfx_source stops both voices. At 20 Hz this
/// is 180 sequencer ticks. Subtract each voice's actual scheduled delay
/// (the mixer starts at VBlank boundaries). The rumble begins six fields
/// after impact and lasts the remaining 54. Keep the earlier crack's release.
fn limit_rock_lifetime(set: &mut CookedEffectSet) {
    for (id, voices) in &mut set.effects {
        if *id == 0x2852 {
            for v in voices.iter_mut() {
                let delay = v.starts_after.saturating_sub(1).div_ceil(3) * 3;
                let cap = 180u32.saturating_sub(delay);
                v.released_after = Some(v.released_after.unwrap_or(cap).min(cap));
            }
        }
    }
}

/// Cut the end of each sample that only the effects from index `legacy` on use and that no voice reaches: every voice of it was let go
/// by the sequencer (a one-shot, not a loop), and the port ends a voice then (`game/src/sfx.rs` start_voice), so
/// what is past the furthest point a voice plays to, plus [`TAIL_S`], is never heard. Returns the bytes cut.
fn trim_unheard(set: &mut CookedEffectSet, legacy: usize) -> usize {
    trim_with_margin(set, legacy, false, &Curves::new())
}

/// What the long probe saw of the voices of a set whose pitch and level the game follows: by effect and voice.
type Curves = std::collections::BTreeMap<(usize, usize), crate::nightmare_sfx::Rec>;

/// The long probe's record of each voice of `set` that has one (the first unused with its sample's pitch and start).
fn voice_curves(data: &AudioData, set: &CookedEffectSet) -> Result<Curves, String> {
    let probe = crate::nightmare_sfx::NatureProbe::general(data)?;
    let mut curves = Curves::new();
    for (e, (id, voices)) in set.effects.iter().enumerate() {
        if (TIMER_PAIR..TIMER_PAIR + 4).contains(id) {
            continue;
        }
        let mut recs = probe.run(&[(0, &crate::nightmare_sfx::sfx_request(*id))], 1500)?;
        for (k, v) in voices.iter().enumerate() {
            if let Some(at) = recs.iter().position(|r| r.pitch == v.pitch_q12 && r.start == v.starts_after) {
                curves.insert((e, k), recs.remove(at));
            }
        }
    }
    Ok(curves)
}

/// NA_SE_SY_TIMER as the four effects the game strikes in turn (`room_actors.rs` timer_sound): the script's pairs of notes, each from its own
/// first note.
fn timer_pairs(data: &AudioData, set: &mut CookedEffectSet) -> Result<(), String> {
    let Some(at) = set.effects.iter().position(|(id, _)| *id == TIMER_ID) else { return Ok(()) };
    let (_, voices) = set.effects.remove(at);
    let voice = *voices.first().ok_or("the timer keys no voice")?;
    let recs = crate::nightmare_sfx::NatureProbe::general(data)?.run(&[(0, &crate::nightmare_sfx::sfx_request(TIMER_ID))], 1500)?;
    if recs.len() < 8 || recs[..4].iter().zip(&voices).any(|(r, v)| r.pitch != v.pitch_q12 || v.source != voice.source) {
        return Err("the timer's script is not four pairs of one sample's notes".into());
    }
    for (k, pair) in recs[..8].chunks_exact(2).enumerate() {
        let notes = pair
            .iter()
            .map(|r| {
                let mut v = voice;
                v.pitch_q12 = r.pitch;
                v.released_after = r.released.map(|e| e - r.start);
                // Every voice a while after its strike, so the game can queue the pair (`sfx.rs` play_at).
                v.starts_after = r.start - pair[0].start + 2;
                v
            })
            .collect();
        set.effects.push((TIMER_PAIR + k as u16, notes));
    }
    Ok(())
}

/// How far into its sample (samples at the cartridge's rate) a voice let go after `release` updates reads when its pitch follows `rec`.
fn curve_reach(rec: &crate::nightmare_sfx::Rec, release: u32, tail: f64) -> f64 {
    let updates = release.div_ceil(3).max(1) * 3 + (tail * 180.0).ceil() as u32;
    let mut pitch = rec.pitch;
    let mut points = rec.pitches.iter().peekable();
    let mut sum = 0f64;
    for at in rec.start..rec.start + updates {
        while let Some(p) = points.next_if(|p| p.0 <= at) {
            pitch = p.1;
        }
        sum += f64::from(pitch);
    }
    sum / 4096.0 / 180.0 * f64::from(psx_seq_cook::cook::NATIVE_RATE)
}

fn voice_reach(release: u32, pitch: u16, tail: f64) -> f64 {
    // The port rounds the release up to whole VBlanks.
    let ticks = (f64::from(release) * 60.0 / 180.0).ceil().max(1.0);
    (ticks / 60.0 + tail) * f64::from(psx_seq_cook::cook::NATIVE_RATE) * f64::from(pitch) / 4096.0
}

fn trim_with_margin(set: &mut CookedEffectSet, legacy: usize, deku: bool, curves: &Curves) -> usize {
    let mut cut = 0;
    let is_set = |ids: &[u16]| set.effects.iter().map(|e| e.0).eq(ids.iter().copied());
    let forest = is_set(PLAY_IDS) || is_set(RIVER_IDS);
    let kokiri = forest || is_set(FIELD_IDS);
    let lair = is_set(LAIR_IDS);
    for s in 0..set.samples.len() {
        let looped = set.effects.iter().any(|(_, voices)| voices.iter().any(|v| v.source == s && v.looped));
        // Forest and Tree one-shots share the four-field Smart release
        // guard. Field keeps six fields, five on sign strikes. Each
        // has one extra ADPCM block below.
        // Streams with no end tick or a loop retain their full extent.
        let tail = if (deku || forest) && !looped {
            TREE_TAIL_S
        } else if lair && !looped {
            // The same Smart lanes and ADSR as the Tree. Retain an extra
            // field beyond its four-field margin for these one-shots.
            5.0 / 60.0
        } else if kokiri && !looped {
            6.0 / 60.0
        } else {
            TAIL_S
        };
        let mut reach = 0f64;
        let mut whole = false;
        let mut previous = 0;
        for (n, (id, voices)) in set.effects.iter().enumerate() {
            for (k, v) in voices.iter().enumerate().filter(|(_, v)| v.source == s) {
                // The pot lift and Gohma used longer resident copies before the bridge
                // and meadow bank changes. Keep the same blocks even for a late release.
                previous = previous.max(match *id {
                    0x1811 => 896 / BLOCK, // Sign cut with a one-field late pitch slide (see test).
                    0x1820 if !deku => 2528 / BLOCK, // The slingshot keeps the complete source.
                    0x39E2 => 4336 / BLOCK, // Shared with rock, uprooting and rolling in both outdoor banks.
                    0x0809 => 704 / BLOCK, // Preserve the full carpet footstep.
                    0x0806 => 6544 / BLOCK, // Also used by the 0x284E plant strike.
                    0x086F => 2464 / BLOCK,
                    0x380C => 1120 / BLOCK,
                    _ => 0,
                });
                match v.released_after {
                    // Two blocks for the straight lines the game follows the pitch on.
                    Some(r) if curves.contains_key(&(n, k)) => reach = reach.max(curve_reach(&curves[&(n, k)], r, tail) + 2.0 * BLOCK_SAMPLES as f64),
                    Some(r) if n >= legacy => {
                        let shorter = !forest && kokiri && *id == 0x1811;
                        let hold = if shorter && !looped { 5.0 / 60.0 } else { tail };
                        reach = reach.max(voice_reach(r, v.pitch_q12, hold));
                    }
                    _ => whole = true,
                }
            }
        }
        let keep = (reach.ceil() as usize).div_ceil(BLOCK_SAMPLES) + 1;
        let keep = keep.max(previous);
        if !deku && !looped && !whole && std::env::var_os("OOT_AREA_SOUNDS_REPORT").is_some() {
            // What the long tail (TAIL_S) keeps beyond the Deku Tree's short one, and how loud the sample is there.
            let per_field = |pitch: u16| f64::from(psx_seq_cook::cook::NATIVE_RATE) * f64::from(pitch) / 4096.0 / 60.0;
            let most = set.effects.iter().flat_map(|(_, v)| v.iter()).filter(|v| v.source == s).map(|v| v.pitch_q12).max().unwrap_or(4096);
            let long = keep;
            let keep = ((reach - (TAIL_S - TREE_TAIL_S) * 60.0 * per_field(most)).max(0.0).ceil() as usize).div_ceil(BLOCK_SAMPLES) + 1;
            let pcm = spu_pcm(&set.samples[s][32..]);
            let peak = |a: usize, b: usize| pcm.iter().skip(a * BLOCK_SAMPLES).take(b.saturating_sub(a) * BLOCK_SAMPLES).map(|x| x.unsigned_abs()).max().unwrap_or(0);
            let blocks = pcm.len() / BLOCK_SAMPLES;
            eprintln!("  tail of sample {s}: {blocks} blocks, short keep {keep}, long keep {long}, peak whole {} kept {} between {}", peak(0, blocks), peak(0, keep.min(blocks)), peak(keep.min(blocks), long.min(blocks)));
        }
        if !whole && (!looped || can_trim_loop(&set.samples[s], keep, deku)) {
            cut += truncate_psau(&mut set.samples[s], keep);
        }
    }
    cut
}

/// SPU-ADPCM blocks as 16-bit samples (the report's level check only).
fn spu_pcm(blocks: &[u8]) -> Vec<i16> {
    const K: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];
    let (mut a, mut b) = (0i32, 0i32);
    let mut out = Vec::with_capacity(blocks.len() / BLOCK * BLOCK_SAMPLES);
    for block in blocks.chunks_exact(BLOCK) {
        let shift = u32::from(block[0] & 0x0F).min(12);
        let (k0, k1) = K[usize::from(block[0] >> 4).min(4)];
        for n in 0..BLOCK_SAMPLES {
            let nibble = (block[2 + n / 2] >> (4 * (n & 1))) & 0x0F;
            let raw = (i32::from(nibble) << 28) >> 28;
            let x = (((raw << 12) >> shift) + (a * k0 + b * k1 + 32) / 64).clamp(-32768, 32767);
            b = a;
            a = x;
            out.push(x as i16);
        }
    }
    out
}

/// Called only when every user has a deadline. Before the loop marker,
/// the SPU repeat remains parked on silence. In the Tree bank, start_voice
/// sets end_in even for loops. We can keep the original loop start and
/// move the end past the last user's deadline plus seven fields and one
/// guard block. Never put the end flag on the start marker itself.
fn can_trim_loop(psau: &[u8], keep: usize, deku: bool) -> bool {
    let Some(start) = loop_start_block(psau) else { return false };
    keep < start || (deku && keep > start + 1 && psau[psau.len() - BLOCK + 1] == 3)
}

/// The first block of a `.psau` whose ADPCM flags mark the loop start (flag bit 2), if any.
fn loop_start_block(psau: &[u8]) -> Option<usize> {
    psau[32..].chunks_exact(BLOCK).position(|b| b[1] & 0x04 != 0)
}

/// Keep the first `keep` blocks of a `.psau` (12-byte container, 20-byte audio header, blocks); the last one
/// kept takes the end flags of the original last block. Returns the bytes cut (0 when it already has no more).
fn truncate_psau(psau: &mut Vec<u8>, keep: usize) -> usize {
    let blocks = (psau.len() - 32) / BLOCK;
    if keep == 0 || keep >= blocks {
        return 0;
    }
    let flags = psau[32 + (blocks - 1) * BLOCK + 1];
    psau.truncate(32 + keep * BLOCK);
    psau[32 + (keep - 1) * BLOCK + 1] = flags;
    // The container's payload length, the audio header's sample and block counts.
    let payload = (psau.len() - 12) as u32;
    psau[8..12].copy_from_slice(&payload.to_le_bytes());
    let old = u32::from_le_bytes([psau[20], psau[21], psau[22], psau[23]]);
    psau[20..24].copy_from_slice(&((keep * BLOCK_SAMPLES) as u32).min(old).to_le_bytes());
    psau[24..28].copy_from_slice(&(keep as u32).to_le_bytes());
    (blocks - keep) * BLOCK
}

#[cfg(test)]
mod trim_tests {
    use super::*;

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn stream_preserves_shared_cues_and_restores_both_loans() {
        use crate::sfx_limits::{RIVER_BYTES, STONE_AT, STONE_SECTORS};
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let read = |name| std::fs::read(root.join(name)).unwrap();
        let wet = read("forest_river.osfx");
        let dry = read("forest_dry.osfx");
        let bank = read("area_forest.psqb");
        let resident = read("sfx.osfb");
        let word = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
        let end = adpcm_off(&bank) + word(&bank[36..]);
        let split = STONE_SECTORS * SECTOR;
        let table = split + (RIVER_BYTES + crate::sfx_limits::CHEST_BYTES).div_ceil(SECTOR) * SECTOR;
        assert_eq!(dry.len(), table + SECTOR);
        assert_eq!(wet.len(), dry.len());
        assert_eq!(dry[split..split + RIVER_BYTES], bank[end - RIVER_BYTES..end]);
        let chest = split + RIVER_BYTES;
        assert_eq!(dry[chest..chest + crate::sfx_limits::CHEST_BYTES],
            read("forest_play_live.osfx")[..crate::sfx_limits::CHEST_BYTES]);
        let fanfare = end.div_ceil(SECTOR) * SECTOR;
        assert_eq!(dry[table..], bank[fanfare..fanfare + SECTOR]);
        let mut baba = Vec::new();
        let mut at = 0x1010;
        for row in resident[12..].chunks_exact(8).take(22) {
            let offset = word(row);
            let len = word(&row[4..]);
            if at >= STONE_AT {
                baba.extend_from_slice(&resident[offset + 32..offset + len]);
                baba.extend_from_slice(&psx_sfx::PARKING_TAIL);
            }
            at += len - 32 + psx_sfx::PARKING_TAIL.len();
        }
        assert_eq!(dry[..baba.len()], baba);

        // Compare by cue, independent of sample indices and curve packing.
        fn rows(t: &[u8]) -> std::collections::BTreeMap<u16, Vec<Vec<u8>>> {
            assert_eq!(&t[..4], b"OSFX");
            let effects = 16 + 8 * t[6] as usize;
            let voices = effects + 6 * t[7] as usize;
            let curves = voices + 12 * t[8] as usize;
            t[effects..voices].chunks_exact(6).map(|row| {
                let id = u16::from_le_bytes([row[0], row[1]]);
                let layers = (0..row[3]).map(|n| {
                    let start = voices + 12 * (row[2] + n) as usize;
                    let v = &t[start..start + 12];
                    let sample = 16 + 8 * v[0] as usize;
                    let curve = curves + 4 * v[10] as usize;
                    [&t[sample..sample + 8], &v[1..10], &t[curve..curve + 4 * v[11] as usize]].concat()
                }).collect();
                (id, layers)
            }).collect()
        }
        let mut active = rows(&wet[table..]);
        for (id, layers) in rows(&bank[bank_pad(&bank)..]) {
            if !matches!(id, 0x281F | 0x2820 | 0x086F | 0x2887 | 0x0809 | 0x2866 | 0x083F) {
                assert_eq!(active.remove(&id), Some(layers), "shared {id:#06x}");
            }
        }
        assert_eq!(active.len(), RIVER_IDS.len());
        for &id in RIVER_IDS {
            assert_eq!(active[&id].len(), if matches!(id, 0x3831 | 0x0863) { 2 } else { 1 });
        }
    }


    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn lair_clear_restores_the_complete_heart_instrument_before_the_warp_effects() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let bank = std::fs::read(root.join("area_lair.psqb")).unwrap();
        let full = std::fs::read(root.join("area_lair_full.psqb")).unwrap();
        let clear = std::fs::read(root.join("lair_clear.osfx")).unwrap();
        let word = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
        let start = adpcm_off(&bank);
        let end = start + word(&bank[36..]);
        let tail = full.len() - end;
        assert_eq!(tail, 4 * SECTOR);
        assert_eq!(bank[start..end], full[start..end]);
        assert_eq!(clear[..tail], full[end..]);
        let table = &clear[clear.len() - SECTOR..];
        assert_eq!(&table[..4], b"OSFX");
        for wave in table[16..16 + 8 * table[6] as usize].chunks_exact(8) {
            let at = word(wave);
            if at & 0x8000_0000 == 0 { assert!(at >= tail); }
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn lair_shortened_waves_keep_five_release_fields_and_a_guard_block() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let bank = std::fs::read(root.join("area_lair.psqb")).unwrap();
        let table = &bank[bank.windows(4).rposition(|p| p == b"OSFX").unwrap()..];
        let voices = 16 + 8 * table[6] as usize + 6 * table[7] as usize;
        let half = |p: &[u8]| u16::from_le_bytes([p[0], p[1]]);
        // Samples shortened relative to the previous seven-field bank.
        for source in [3, 10, 11, 16, 19, 23] {
            let wave = &table[16 + source as usize * 8..];
            let mut max_blocks = 0;
            for row in table[voices..voices + 12 * table[8] as usize].chunks_exact(12).filter(|r| r[0] == source) {
                assert_eq!((row[1] & 1, row[11]), (0, 0));
                let fields = u64::from(half(&row[6..])).div_ceil(3).max(1) + 5;
                let reach = fields * u64::from(half(&wave[6..])) * u64::from(half(&row[2..]));
                max_blocks = max_blocks.max(reach.div_ceil(60 * 4096 * 28) + 1);
            }
            assert_eq!(max_blocks, u64::from(half(&wave[4..])), "sample {source}");
        }
    }

    #[test]
    fn held_ends_preserve_overlapping_runs_and_both_curve_types() {
        let points = [[0, 0, 2, 2], [8, 0, 2, 2], [9, 0, 2, 2], [0, 128, 2, 2], [4, 128, 2, 2], [9, 128, 2, 2]];
        let mut compact = points.to_vec();
        let mut runs = [(0, 6), (1, 2), (0, 0), (5, 1)];
        omit_held_ends(&mut compact, &mut runs);
        assert_eq!(compact, [points[0], points[1], points[3], points[5]]);
        assert_eq!(runs, [(0, 4), (1, 1), (0, 0), (3, 1)]);
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn navi_motion_keeps_both_pitch_curves_and_shares_the_wave() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let names = ["area_forest.psqb", "area_shop.psqb", "area_field.psqb", "area_lair.psqb", "lair_clear.osfx"];
        for name in names.into_iter().map(str::to_owned).chain(TREE_ROOM_SETS.iter().map(|(room, _)| format!("deku_{room}.osfx"))) {
            let bank = std::fs::read(root.join(&name)).unwrap();
            let t = &bank[bank.windows(4).rposition(|p| p == b"OSFX").unwrap()..];
            check_osfx(t).unwrap();
            let start = 16 + 8 * t[6] as usize;
            let voices = start + 6 * t[7] as usize;
            let points = voices + 12 * t[8] as usize;
            let half = |p: &[u8]| u16::from_le_bytes([p[0], p[1]]);
            let voice = |id, layer: u8| {
                let e = t[start..voices].chunks_exact(6).find(|r| half(r) == id).unwrap();
                assert!(layer < e[3]);
                &t[voices + 12 * usize::from(e[2] + layer)..][..12]
            };
            let sample = voice(0x281B, 0)[0];
            assert_eq!(sample, voice(0x6843, 1)[0]);
            for (id, pitch, end) in [(0x281B, 4339, 137), (0x285F, 1197, 101)] {
                let row = voice(id, 0);
                assert_eq!((row[0], row[1] & 1, half(&row[2..]), half(&row[6..])), (sample, 1, pitch, end), "{name}");
                let first = usize::from(row[10]) | (usize::from(row[1] >> 1) << 8);
                let curve = &t[points + 4 * first..][..4 * usize::from(row[11])];
                let pitches = curve.chunks_exact(4).filter(|p| p[1] >= 128).map(|p| half(&p[2..])).collect::<Vec<_>>();
                assert_eq!(pitches.first(), Some(&pitch), "{name} {id:#06x}");
                assert!(pitches.len() >= 3 && pitches.iter().copied().max().unwrap() > 5000);
            }
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn creation_magic_retains_all_notes_and_their_individual_release_times() {
        // CUTSCENE_EFFECTS with channel 0 port 0 set at start. The last
        // two notes of Nayru and Farore begin together in their respective
        // scores but sustain for different lengths.
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let half = |p: &[u8]| u16::from_le_bytes([p[0], p[1]]);
        for (file, id, notes) in [
            ("gods", 0x6405, &[(1932, 0, 1111), (1625, 0, 979), (255, 657, 454)][..]),
            ("cut", 0x6404, &[(3649, 0, 317), (1777, 0, 906), (7298, 291, 260), (7732, 529, 271)][..]),
            ("cut", 0x6403, &[(3649, 0, 317), (1777, 0, 1199), (7298, 291, 260), (7732, 529, 467)][..]),
        ] {
            let bytes = std::fs::read(root.join(format!("forest_{file}.osfx"))).unwrap();
            let t = &bytes[bytes.len() - SECTOR..];
            check_osfx(t).unwrap();
            let at = 16 + 8 * usize::from(t[6]);
            let voices = at + 6 * usize::from(t[7]);
            let row = t[at..voices].chunks_exact(6).find(|r| half(r) == id).unwrap();
            assert_eq!(usize::from(row[3]), notes.len());
            for (index, &note) in notes.iter().enumerate() {
                let r = &t[voices + 12 * (usize::from(row[2]) + index)..];
                assert_eq!((half(&r[2..]), half(&r[8..]), half(&r[6..])), note);
                assert_ne!(r[1] & 1, 0);
                assert!(r[11] > 1);
            }
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn child_effort_and_hard_landing_keep_their_original_voices() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let half = |r: &[u8]| u16::from_le_bytes([r[0], r[1]]);
        for (id, files, levels, release, blocks) in [
            (0x6827, &["deku_rooms.osfx"][..], [106, 108], 95, 370),
            (0x6828, &["deku_rooms.osfx"][..], [106, 108], 296, 1170),
            (0x6823, &["area_field.psqb", "deku_rooms.osfx", "deku_water.osfx", "deku_pool.osfx", "deku_rise.osfx",
                "deku_crypt.osfx", "deku_scrub.osfx"][..], [106, 108], 66, 256),
            (0x6838, &["deku_water.osfx", "deku_crypt.osfx"][..], [86, 87], 63, 246),
            (0x683A, &["forest_river.osfx", "area_field.psqb", "deku_crypt.osfx", "deku_rooms.osfx",
                "deku_nest.osfx", "deku_pool.osfx", "deku_scrub.osfx"][..], [141, 142], 207, 814),
        ] {
            for file in files {
                let bytes = std::fs::read(root.join(file)).unwrap();
                let t = &bytes[bytes.windows(4).rposition(|p| p == b"OSFX").unwrap()..];
                let at = 16 + 8 * usize::from(t[6]);
                let voices = at + 6 * usize::from(t[7]);
                let row = t[at..voices].chunks_exact(6).find(|r| half(r) == id).unwrap();
                assert_eq!(row[3], 1, "{file}");
                let v = &t[voices + 12 * usize::from(row[2])..];
                assert_eq!(v[4..6], levels, "{file}");
                assert_eq!((half(&v[2..]), half(&v[6..]), half(&v[8..])), (2560, release, 0), "{file}");
                assert_eq!(half(&t[20 + 8 * usize::from(v[0])..]), blocks, "{file}");
            }
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn lobby_fall_samples_never_overlap_the_following_instrument() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let rooms = std::fs::read(root.join("deku_rooms.osfx")).unwrap();
        let t = &rooms[rooms.windows(4).rposition(|p| p == b"OSFX").unwrap()..];
        let air = std::fs::read(root.join("deku_air.adpcm")).unwrap();
        assert_eq!(air.len(), 2 * 5936);
        let effects = 16 + 8 * usize::from(t[6]);
        let voices = effects + 6 * usize::from(t[7]);
        let bank = std::fs::read(root.join("area_deku.psqb")).unwrap();
        assert_eq!(&air[5936..], &bank[18 * SECTOR..18 * SECTOR + 5936]);
        let original = &bank[74 * SECTOR..88 * SECTOR];
        for file in ["deku_rise.osfx", "deku_crypt.osfx", "deku_nest.osfx"] {
            assert!(std::fs::read(root.join(file)).unwrap().starts_with(original));
        }
        assert_eq!(rooms[..512], original[..512]);
        assert_eq!(rooms[512 + 26_688..14 * SECTOR], original[512 + 26_688..]);
        for (ids, start, data, used) in [
            (&[0x6827u16][..], 0x8003_ac80, &air[..], 5936),
            (&[0x0831][..], 0x80050e60, &bank[SECTOR + 125_408..], 6784),
            (&[0x6828, 0x6823, 0x0830][..], 0x8005_6e80, &rooms[512..512 + 26_928], 26_688),
        ] {
            let mut next = 0;
            for id in ids {
                let row = t[effects..voices].chunks_exact(6).find(|r| r[..2] == id.to_le_bytes()).unwrap();
                assert_eq!(row[3], 1);
                let sample = &t[16 + 8 * usize::from(t[voices + 12 * usize::from(row[2])])..];
                assert_eq!(u32::from_le_bytes(sample[..4].try_into().unwrap()), start + next as u32);
                next += usize::from(u16::from_le_bytes([sample[4], sample[5]])) * 16;
                assert!(data[next..].starts_with(&psx_sfx::PARKING_TAIL));
                next += psx_sfx::PARKING_TAIL.len();
            }
            assert_eq!(next, used);
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn torch_banks_leave_every_voice_addressable() {
        use crate::sfx_limits::MAX_VOICES;
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let b = std::fs::read(root.join("sfx.osfb")).unwrap();
        let half = |p: &[u8]| u16::from_le_bytes([p[0], p[1]]) as usize;
        let mut at = 12 + 8 * half(&b[6..]);
        let mut slots = Vec::new();
        for _ in 0..half(&b[8..]) {
            let count = b[at + 2] as usize;
            let shared = b[at + 3] as usize;
            let id = half(&b[at..]);
            at += 4;
            let rows = &b[at..at + 10 * count];
            assert_eq!(&slots[slots.len() - shared * 10..], &rows[..shared * 10]);
            slots.extend_from_slice(&rows[shared * 10..]);
            if id == 0x385E {
                assert_eq!([rows[8], rows[18], rows[28]], [0, 18, 0]);
            }
            at += rows.len();
        }
        assert!(slots.len() <= MAX_VOICES * 10);
        for &(room, _) in TREE_ROOM_SETS {
            let file = std::fs::read(root.join(format!("deku_{room}.osfx"))).unwrap();
            let file = if matches!(room, "rooms" | "rise" | "crypt" | "nest") { &file[14 * SECTOR..] } else { &file[..] };
            let t = &file[file.len() - 4096..];
            check_osfx(t).unwrap();
            assert!(usize::from(t[8]) <= crate::sfx_limits::AREA_VOICES, "{room}");
            // The Slingshot room used to lack the blade leaving its scabbard.
            let effects = 16 + 8 * usize::from(t[6]);
            let voices = effects + 6 * usize::from(t[7]);
            for &id in SWORD_IDS {
                let row = t[effects..voices].chunks_exact(6).find(|r| half(r) == usize::from(id)).unwrap();
                assert!(row[3] > 0, "{room} {id:04x}");
            }
            if room == "nest" {
                // NA_SE_EN_GOMA_JR_DAM1 has a body, two simultaneous hits and
                // a second pair six fields later. The large voice uses the
                // resident enemy waveform, not a second copy in this room.
                let ids = 16 + 8 * usize::from(t[6]);
                let start = ids + 6 * usize::from(t[7]);
                let row = t[ids..start].chunks_exact(6).find(|r| half(r) == 0x395E).unwrap();
                assert_eq!(row[3], 5);
                let voices = &t[start + 12 * usize::from(row[2])..];
                for (i, (pitch, release, delay, bytes)) in [
                    (2514, 105, 0, 6480), (5811, 21, 0, 3968), (5811, 22, 0, 22256),
                    (9453, 19, 18, 3968), (9453, 38, 18, 22256),
                ].into_iter().enumerate() {
                    let v = &voices[12 * i..];
                    assert_eq!((half(&v[2..]), half(&v[6..]), half(&v[8..])), (pitch, release, delay));
                    assert!(v[11] >= 2);
                    let sample = &t[16 + 8 * usize::from(v[0])..];
                    assert_eq!(half(&sample[4..]) * BLOCK, bytes);
                    assert_ne!(sample[3] & 0x80, 0);
                }
                assert!(MAX_VOICES + t[8] as usize > 256, "exercise both banks");
            }
            let start = 16 + 8 * t[6] as usize;
            let mut impact = 0;
            let mut loop_count = 0;
            let mut call = 0;
            let mut wall = [false; 2];
            for effect in t[start..start + 6 * t[7] as usize].chunks_exact(6) {
                assert!(effect[2] as usize + effect[3] as usize <= t[8] as usize);
                let id = half(effect);
                if matches!(id, 0x083E | 0x6824) {
                    let shout = id == 0x6824;
                    let chest = room == "rooms" || TREE_CHEST_SETS.contains(&room);
                    let voices = start + 6 * t[7] as usize;
                    let mut saw_loan = false;
                    for k in 0..effect[3] as usize {
                        let row = &t[voices + (effect[2] as usize + k) * 12..];
                        let wave = &t[16 + row[0] as usize * 8..];
                        let at = u32::from_le_bytes(wave[..4].try_into().unwrap());
                        if at == [0x8006_dfb0, 0x8006_e760][usize::from(shout)] {
                            saw_loan = true;
                            let offset = at as usize - 0x8006_0cf0 - crate::sfx_limits::TREE_SHARED;
                            let length = half(&wave[4..]) * BLOCK;
                            assert_eq!(length, [1952, 5584][usize::from(shout)]);
                            assert!(file[offset..offset + length].iter().any(|&b| b != 0));
                            assert!(file[offset + length..].starts_with(&psx_sfx::PARKING_TAIL));
                        }
                    }
                    assert_eq!(saw_loan, chest, "{room} {id:04x}");
                    wall[usize::from(shout)] = effect[3] > 0;
                } else if id == 0x1808 {
                    impact += effect[3];
                } else if half(effect) == 0x6843 {
                    call += effect[3];
                    let voices = start + 6 * t[7] as usize;
                    for k in 0..effect[3] as usize {
                        let row = &t[voices + (effect[2] as usize + k) * 12..];
                        let wave = &t[16 + row[0] as usize * 8..];
                        let at = u32::from_le_bytes(wave[..4].try_into().unwrap());
                        assert_eq!(at, [0x80055bc0, 0x80054cf0][k], "{room}");
                    }
                } else if half(effect) == 0x2831 {
                    loop_count += effect[3];
                    let voices = start + 6 * t[7] as usize;
                    let row = &t[voices + effect[2] as usize * 12..];
                    assert_eq!(row[1] & 1, 1);
                    assert_eq!(half(&row[6..]), 0xFFFF);
                    let wave = &t[16 + row[0] as usize * 8..];
                    assert_eq!(u32::from_le_bytes(wave[..4].try_into().unwrap()), 0x8005_6e80);
                    assert_eq!(half(&wave[4..]) * 16, 26_912);
                }
            }
            let torch = u8::from(matches!(room, "rise" | "crypt" | "nest"));
            assert_eq!(impact, 2 * torch, "{room}");
            assert_eq!(loop_count, torch, "{room}");
            assert_eq!(call, 2, "{room}");
            assert_eq!(wall, [true; 2], "{room}");
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn rock_duration_and_falling_weapon_pitches_survive_bank_sharing() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let half = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
        for area in ["forest", "field", "lair"] {
            let bank = std::fs::read(root.join(format!("area_{area}.psqb"))).unwrap();
            let t = &bank[bank.windows(4).rposition(|p| p == b"OSFX").unwrap()..];
            check_osfx(t).unwrap();
            let effects = 16 + 8 * usize::from(t[6]);
            let voices = effects + 6 * usize::from(t[7]);
            let points = voices + 12 * usize::from(t[8]);
            let voice = |id: u16, k: usize| {
                let row = t[effects..voices].chunks_exact(6).find(|r| half(r) == id).unwrap();
                assert!(k < usize::from(row[3]));
                &t[voices + 12 * (usize::from(row[2]) + k)..]
            };
            let wave = |v: &[u8]| usize::from(half(&t[20 + 8 * usize::from(v[0])..])) * BLOCK;
            let curve = |v: &[u8]| {
                let data = &t[points + 4 * usize::from(v[10])..][..4 * usize::from(v[11])];
                data.chunks_exact(4).filter(|p| p[1] >= 128)
                    .map(|p| (half(p) & 0x7fff, half(&p[2..]))).collect::<Vec<_>>()
            };
            let sling = voice(0x1820, 0);
            assert_eq!(wave(sling), 2528);
            let pitches = curve(sling);
            assert_eq!(pitches.first(), Some(&(0, 4673)));
            assert_eq!(pitches.last(), Some(&(33, 296)));
            assert!(pitches.windows(2).all(|p| p[0].1 > p[1].1));
            if area == "lair" { continue; }
            let sign = voice(0x1811, 1);
            assert_eq!(curve(sign), [(0, 2106), (3, 1639), (6, 1036), (8, 559)]);
            // Delay the slide one whole field. Include six release fields
            // after all six playback fields, then an extra ADPCM guard block.
            let pitch_sum = 2106 * 2 + 1639 + 1036 + 559 * 8usize;
            let read = (pitch_sum * 32000).div_ceil(60 * 4096);
            assert!(wave(sign) >= (read.div_ceil(BLOCK_SAMPLES) + 1) * BLOCK);
            for (k, (pitch, start, release)) in [(2435, 0, 19), (966, 17, 162)].into_iter().enumerate() {
                let v = voice(0x2852, k);
                assert_eq!((half(&v[2..]), half(&v[8..]), half(&v[6..])), (pitch, start, release));
                let fields = usize::from(release).div_ceil(3) + 6;
                let read = (fields * 32000 * usize::from(pitch)).div_ceil(60 * 4096);
                assert!(wave(v) >= (read.div_ceil(BLOCK_SAMPLES) + 1) * BLOCK);
            }
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn healing_voices_keep_source_pitches_and_slides() {
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        for area in ["forest", "field"] {
            let bank = std::fs::read(root.join(format!("area_{area}.psqb"))).unwrap();
            let t = &bank[bank.windows(4).position(|p| p == b"OSFX").unwrap()..];
            check_osfx(t).unwrap();
            let effects = 16 + 8 * usize::from(t[6]);
            let voices = effects + 6 * usize::from(t[7]);
            let points = voices + 12 * usize::from(t[8]);
            let half = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
            let row = t[effects..voices].chunks_exact(6).find(|r| half(r) == 0x28A8).unwrap();
            assert_eq!(row[3], 2);
            for (k, (pitch, last, bytes)) in [(1411, 5644, 1648), (4096, 7732, 3776)].into_iter().enumerate() {
                let v = &t[voices + 12 * (usize::from(row[2]) + k)..];
                assert_eq!((v[1] & 1, half(&v[2..]), half(&v[6..]), half(&v[8..])), (1, pitch, 0xFFFF, 0));
                assert_eq!(usize::from(half(&t[20 + 8 * usize::from(v[0])..])) * BLOCK, bytes);
                let c = &t[points + 4 * usize::from(v[10])..][..4 * usize::from(v[11])];
                let pitches = c.chunks_exact(4).filter(|p| p[1] >= 128).map(|p| half(&p[2..])).collect::<Vec<_>>();
                assert_eq!(pitches.first(), Some(&pitch));
                assert_eq!(pitches.last(), Some(&last));
                assert!(pitches.windows(2).all(|p| p[1] > p[0]));
            }
        }
    }

    #[test]
    #[ignore = "needs a cooked NTSC 1.2 audio directory in OOT_AUDIO_OUT"]
    fn forest_slot_restores_the_instrument_and_keeps_other_samples_independent() {
        use crate::sfx_limits::{MOUTH_AT, MOUTH_SECTORS};
        let root = std::path::PathBuf::from(std::env::var_os("OOT_AUDIO_OUT").unwrap());
        let read = |name: &str| std::fs::read(root.join(name)).unwrap();
        let bank = read("area_forest.psqb");
        let word = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
        let table = &bank[u16::from_le_bytes([bank[18], bank[19]]) as usize..];
        assert_eq!(&table[..4], b"OSFX");
        let samples = 16 + table[6] as usize * 8;
        let voices = samples + table[7] as usize * 6;
        let slot = MOUTH_AT as usize;
        let mut by_id = Vec::new();
        let mut pot_addresses = Vec::new();
        let mut pots = 0;
        let mut calls = 0;
        let mut impact = Vec::new();
        for effect in table[samples..voices].chunks_exact(6) {
            let id = u16::from_le_bytes([effect[0], effect[1]]);
            for n in 0..effect[3] {
                let source = table[voices + (effect[2] + n) as usize * 12] as usize;
                let row = &table[16 + source * 8..];
                let addr = word(row);
                let offset = addr & 0x7fff_ffff;
                let len = u16::from_le_bytes([row[4], row[5]]) as usize * BLOCK;
                if id == 0x086A && n == 2 {
                    let voice = &table[voices + (effect[2] + n) as usize * 12..];
                    assert_eq!((addr, len), (0x8001_9d10, 1344));
                    assert_eq!(u16::from_le_bytes([voice[2], voice[3]]), 1029);
                    assert_eq!(u16::from_le_bytes([voice[8], voice[9]]), 11);
                }
                if id == 0x083E {
                    assert_eq!(addr & 0x8000_0000, 0);
                    assert!(offset + len + psx_sfx::PARKING_TAIL.len() <= word(&table[12..]));
                    impact.push((offset, len));
                }
                if id == 0x6843 {
                    calls += 1;
                    assert_eq!(addr & 0x8000_0000, 0);
                    assert!(offset + len <= word(&table[12..]));
                }
                if id == 0x2866 {
                    assert_eq!(addr, slot | 0x8000_0000);
                    assert_eq!(effect[3], 1);
                } else if matches!(id, 0x0809 | 0x086F | 0x2887) {
                    pots |= match id { 0x086F => 1, 0x2887 => 2, _ => 4 };
                    assert_ne!(addr & 0x8000_0000, 0);
                    assert!(offset > slot && offset + len + psx_sfx::PARKING_TAIL.len() <= slot + MOUTH_SECTORS * SECTOR);
                    pot_addresses.push((offset - slot, len));
                } else if addr & 0x8000_0000 != 0 {
                    assert!(offset + len <= slot || offset >= slot + MOUTH_SECTORS * SECTOR);
                }
                by_id.push(id);
            }
        }
        assert_eq!(by_id.iter().filter(|&&id| id == 0x086A).count(), 3);
        assert_eq!((pots, calls), (7, 2));
        assert_eq!(impact.len(), 3);
        assert_ne!(impact[0], impact[1]);
        assert_eq!(impact[1], impact[2]);
        assert_eq!(by_id.iter().filter(|&&id| id == 0x6824).count(), 1);
        assert!(by_id.contains(&0x2866));
        pot_addresses.sort_unstable();
        pot_addresses.dedup();
        assert_eq!(pot_addresses.len(), 3);
        let house = read("song_link_house_live.psq");
        let mut cursor = BLOCK;
        for (at, len) in pot_addresses {
            assert_eq!(at, cursor);
            assert!(house[at..at + len].iter().any(|&byte| byte != 0));
            cursor += len;
            assert!(house[cursor..].starts_with(&psx_sfx::PARKING_TAIL));
            cursor += psx_sfx::PARKING_TAIL.len();
        }

        let start = word(&bank[32..]) + MOUTH_AT as usize - 0x1e560;
        let size = MOUTH_SECTORS * SECTOR;
        for name in ["kokiri", "link_house", "deku_tree_cs"] {
            let live = read(&format!("song_{name}_live.psq"));
            let song = read(&format!("song_{name}.psq"));
            if name == "kokiri" {
                assert_eq!(&live[..size], &bank[start..start + size]);
            } else {
                assert_ne!(&live[..size], &bank[start..start + size]);
            }
            // Model read_forest_song. All but the first PSQ sector
            // land in the second half of the existing two-sector buffer.
            let mut ram = [0u8; 2 * SECTOR];
            for (i, sector) in live.chunks(SECTOR).enumerate() {
                let at = if i == MOUTH_SECTORS { 0 } else { SECTOR };
                ram[at..at + sector.len()].copy_from_slice(sector);
            }
            assert_eq!(live.len(), size + song.len());
            assert_eq!(&ram[..song.len()], song);
        }
    }


    #[test]
    fn finite_tree_loops_keep_their_start_and_the_full_release_margin() {
        for (pitch, release, start, bytes, retained) in [
            (2580, 97, 123, 10864, 7696), (717, 108, 80, 4384, 2320),
        ] {
            let mut psau = vec![0; 32 + bytes];
            let keep = (voice_reach(release, pitch, TAIL_S).ceil() as usize).div_ceil(BLOCK_SAMPLES) + 1;
            assert_eq!(keep * BLOCK, retained);
            assert!(!can_trim_loop(&psau, keep, true));
            psau[32 + start * BLOCK + 1] = 4;
            assert!(!can_trim_loop(&psau, keep, true));
            psau[32 + bytes - BLOCK + 1] = 3;
            assert!(!can_trim_loop(&psau, keep, false));
            assert!(!can_trim_loop(&psau, start + 1, true));
            assert!(can_trim_loop(&psau, keep, true));
            assert_eq!(truncate_psau(&mut psau, keep), bytes - retained);
            assert_eq!(loop_start_block(&psau), Some(start));
            assert_eq!(psau[32 + retained - BLOCK + 1], 3);
        }
    }

    #[test]
    fn deku_impact_reaches_the_end_of_its_longest_voice() {
        // The second strike of source 0x8f6f0 starts at 29 and releases at
        // 182 in the long probe. Test the actual integer pitch written by SpuHw.
        let pitch = 2435u16;
        let reach = voice_reach(182 - 29, pitch, TREE_TAIL_S);
        let blocks = (reach.ceil() as usize).div_ceil(BLOCK_SAMPLES) + 1;
        let spu_pitch = 32000 * usize::from(pitch) / 44100;
        let samples = (51 + 2) * 737 + 1389 + 4;
        assert!(blocks * BLOCK_SAMPLES >= (samples * spu_pitch).div_ceil(4096));
        assert_eq!(blocks * BLOCK, 9984);
    }

    #[test]
    fn a_truncated_psau_ends_on_the_original_end_flags_and_says_its_new_length() {
        let mut adpcm: Vec<u8> = (0..10 * BLOCK).map(|i| if i % BLOCK == 1 { 0 } else { i as u8 }).collect();
        adpcm[9 * BLOCK + 1] = 0x01;
        // The container (magic, version, flags, payload) and the audio header (codec, channels, rate, samples, blocks, loop).
        let mut psau = Vec::new();
        psau.extend_from_slice(b"PSAU");
        psau.extend_from_slice(&[1, 0, 0, 0]);
        psau.extend_from_slice(&((20 + adpcm.len()) as u32).to_le_bytes());
        psau.extend_from_slice(&[1, 1, 0, 0]);
        psau.extend_from_slice(&32_000u32.to_le_bytes());
        psau.extend_from_slice(&((10 * BLOCK_SAMPLES - 5) as u32).to_le_bytes());
        psau.extend_from_slice(&10u32.to_le_bytes());
        psau.extend_from_slice(&u32::MAX.to_le_bytes());
        psau.extend_from_slice(&adpcm);
        assert_eq!(truncate_psau(&mut psau, 4), 6 * BLOCK);
        assert_eq!(psau.len(), 32 + 4 * BLOCK);
        assert_eq!(psau[32 + 3 * BLOCK + 1], 0x01);
        assert_eq!(&psau[32..32 + 3 * BLOCK], &adpcm[..3 * BLOCK]);
        let word = |at: usize| u32::from_le_bytes([psau[at], psau[at + 1], psau[at + 2], psau[at + 3]]);
        assert_eq!(word(8) as usize, psau.len() - 12);
        assert_eq!(word(20) as usize, 4 * BLOCK_SAMPLES);
        assert_eq!(word(24), 4);
        assert_eq!(truncate_psau(&mut psau, 4), 0);
        assert_eq!(truncate_psau(&mut psau, 9), 0);
    }
}

/// An area's own sounds (`ids`) as an OSFX v1 extension (`game/src/sfx.rs`): the tables, and the SPU-ADPCM (each sample
/// followed by its parking block). No envelopes and no cue rows. The sounds are cooked from the data with the sound lists made
/// visible ([`crate::sfx_list`]); the forest's must come out as the cartridge's data cooks them, the others may gain the
/// sound-list voices the cartridge plays and the plain cook misses (the enemies' shared cry), and nothing else. With `cap` a looped
/// voice the sequencer never let go ends after [`HELD_CAP`] ([`cap_held`]): every set but the forest's play sounds (its waterfall
/// is held by the game).
///
/// A sample equal to one of `shared` (resident samples, with their SPU RAM address; [`same_sample`], the resident one at least as
/// long) is not in the ADPCM: its table entry holds that address with bit 31 set.
fn area_sounds(data: &AudioData, ids: &[u16], forest: bool, cap: bool, shared: &[(&[u8], u32)]) -> Result<(Vec<u8>, Vec<u8>, usize), String> {
    let mut curves = Curves::new();
    let motion = ids.ends_with(NAVI_MOTION);
    let (mut set, trimmed) = area_set(data, ids, forest, cap, motion.then_some(&mut curves))?;
    if ids == GODS_IDS {
        crate::nightmare_sfx::creation_magic(data, &[5], &mut set, &mut curves)?;
    } else if ids == FOREST_CUT_IDS {
        crate::nightmare_sfx::creation_magic(data, &[3, 4], &mut set, &mut curves)?;
    } else if ids == FILE_SELECT_IDS {
        // The sampled layer is loudest at the onset. A constant peak for
        // the whole second masks the sine notes and ends in a hard cut.
        let (patched, _) = crate::sfx_list::as_drums(data)?;
        curves = voice_curves(&patched, &set)?;
        curves.retain(|&(effect, voice), _| effect < 4 && voice == 0);
        if curves.len() != 4 {
            return Err("missing sampled file select envelope".into());
        }
    }
    let (table, adpcm) = osfx(&set, shared, &curves, false)?;
    if ids == FIELD_IDS {
        let loan = crate::sfx_limits::OCARINA_AT;
        if loan + 7 * SECTOR > adpcm.len() {
            return Err("Field free-play restore exceeds extension".into());
        }
        for (id, voices) in &set.effects {
            for v in voices {
                let row = 16 + v.source * 8;
                let at = u32::from_le_bytes(table[row..row + 4].try_into().unwrap()) as usize;
                let len = set.samples[v.source].len() - 32 + psx_sfx::PARKING_TAIL.len();
                if at < loan + 7 * SECTOR && at + len > loan && !matches!(id,
                    0x0810 | 0x0820 | 0x0835 | 0x1802 | 0x181F | 0x1825 | 0x1826 | 0x182B | 0x6824) {
                    return Err(format!("Field free-play loan covers unrelated cue {id:#06x}"));
                }
            }
        }
    }
    Ok((table, adpcm, trimmed))
}

/// A single read per song. Borrow part of a Kokiri-only sample for the
/// mouth cue or the two house pot samples and restore the original ADPCM when the theme starts again.
/// No extra disc seek, no new SPU allocation, no change to the PSQ itself.
fn forest_sounds(
    pack: &[u8],
    data: &AudioData,
    ids: &[usize],
    options: &Options,
    songs: &psx_seq_cook::cook::CookedSet,
    bank: &[u8],
    base: u32,
    resident: &[(&[u8], u32)],
    out: &std::path::Path,
) -> Result<(Vec<u8>, Vec<u8>, usize), String> {
    use crate::sfx_limits::{MOUTH_AT, MOUTH_SECTORS};
    const SIZE: usize = MOUTH_SECTORS * SECTOR;
    let start = MOUTH_AT.checked_sub(base).ok_or("mouth patch before music")? as usize;
    let word = |i| u32::from_le_bytes(bank[i..i + 4].try_into().unwrap()) as usize;
    let table = word(24);
    let index = (0..songs.sources.len())
        .find(|i| word(table + 16 * i) == start)
        .ok_or("mouth patch does not start on an instrument")?;
    let at = table + 16 * index;
    if usize::from(u16::from_le_bytes([bank[at + 8], bank[at + 9]])) * BLOCK < SIZE || start + SIZE > word(36) {
        return Err("mouth patch exceeds its instrument".into());
    }
    if ids[0] != resolve_seq("KOKIRI").unwrap()
        || ids[1] != resolve_seq("LINK_HOUSE").unwrap()
        || ids[2] != resolve_seq("DEKU_TREE_CS").unwrap()
    {
        return Err("unexpected forest track order".into());
    }
    let others = cook_songs(data, &ids[1..], options).map_err(|e| e.to_string())?;
    if others.sources.iter().any(|s| s.table_off == songs.sources[index].table_off) {
        return Err("mouth patch overlaps another song".into());
    }

    let mut curves = Curves::new();
    let (mut play, trimmed) = area_set(data, PLAY_IDS, true, false, Some(&mut curves))?;
    let (mut cue, _) = area_set(data, &[0x2866], true, false, None)?;
    if cue.samples.len() != 1 || cue.effects.len() != 1 || cue.effects[0].1.len() != 1 {
        return Err("expected one voice for the Great Deku Tree mouth".into());
    }
    let sample = cue.samples.pop().unwrap();
    if sample.len() - 32 + psx_sfx::PARKING_TAIL.len() > SIZE {
        return Err("mouth sound is larger than its loan".into());
    }
    let mut door = sample[32..].to_vec();
    door.extend_from_slice(&psx_sfx::PARKING_TAIL);
    door.resize(SIZE, 0);
    cue.effects[0].1[0].source = play.samples.len();
    play.effects.append(&mut cue.effects);
    play.samples.push(sample);
    // Only the houses with Obj_Tsubo or carpet use these samples. They all
    // play LINK_HOUSE. Neither that score nor its fanfares touch this slot.
    // Leave the first block for the distinct mouth address.
    let mut pots = vec![0; BLOCK];
    let mut shared = resident.to_vec();
    for (i, wave) in play.samples.iter().enumerate() {
        let mut users = play.effects.iter().filter(|(_, vs)| vs.iter().any(|v| v.source == i));
        if users.any(|(id, _)| matches!(id, 0x0809 | 0x086F | 0x2887)) {
            if play
                .effects
                .iter()
                .any(|(id, vs)| !matches!(id, 0x0809 | 0x086F | 0x2887) && vs.iter().any(|v| v.source == i))
            {
                return Err("house-only sample also used outdoors".into());
            }
            shared.push((wave, MOUTH_AT + pots.len() as u32));
            pots.extend_from_slice(&wave[32..]);
            pots.extend_from_slice(&psx_sfx::PARKING_TAIL);
        }
    }
    if pots.len() == BLOCK || pots.len() > SIZE {
        return Err("invalid house patch size".into());
    }
    pots.resize(SIZE, 0);
    let original = &bank[word(32) + start..word(32) + start + SIZE];
    for (name, prefix, track) in [
        ("kokiri", original, 0),
        ("link_house", &pots[..], 1),
        ("deku_tree_cs", &door[..], 2),
    ] {
        let mut live = prefix.to_vec();
        live.extend_from_slice(&songs.songs[track]);
        std::fs::write(out.join(format!("song_{name}_live.psq")), live).map_err(|e| e.to_string())?;
    }
    // Never offer the door recording to the general matcher. The shorter chest
    // creak shares the beginning of the door recording, but the slot holds
    // a musical instrument when the player opens a chest.
    let table_index = table;
    let (mut table, mut adpcm) = osfx(&play, &shared, &curves, false)?;
    // Sharing is prefix-based. No other voice may pick up a short
    // match to the indoor-only slots, even after a future recook.
    for (id, voices) in &play.effects {
        for voice in voices {
            let row = 16 + voice.source * 8;
            let at = u32::from_le_bytes(table[row..row + 4].try_into().unwrap());
            let house = (MOUTH_AT + BLOCK as u32..MOUTH_AT + SIZE as u32).contains(&(at & 0x7fff_ffff)) && at >> 31 != 0;
            if house != matches!(id, 0x0809 | 0x086F | 0x2887) {
                return Err(format!("invalid indoor sample for {id:#06x}"));
            }
        }
    }
    let last = 16 + (play.samples.len() - 1) * 8;
    let offset = u32::from_le_bytes(table[last..last + 4].try_into().unwrap()) as usize;
    let used = play.samples.last().unwrap().len() - 32 + psx_sfx::PARKING_TAIL.len();
    if adpcm.get(offset..) != Some(&door[..used]) {
        return Err("mouth cue must end the Forest sample bank".into());
    }
    adpcm.truncate(offset);
    table[12..16].copy_from_slice(&(offset as u32).to_le_bytes());
    table[last..last + 4].copy_from_slice(&(MOUTH_AT | 0x8000_0000).to_le_bytes());
    // The Forest has a single chest, in the sword maze. While in the
    // stream room, its two fanfares lend their private samples to the
    // water cues. Never touch a sample that could play over the swap.
    const FANFARE: usize = crate::sfx_limits::RIVER_BYTES;
    const LOAN: usize = FANFARE + crate::sfx_limits::CHEST_BYTES;
    // Room zero contains no chest. Prove that the first bytes of the
    // Forest extension are exactly those two sounds and nothing else.
    let free_play = crate::sfx_limits::OCARINA_AT;
    if free_play < crate::sfx_limits::CHEST_BYTES || free_play + 7 * SECTOR > adpcm.len() {
        return Err("ocarina loan crosses Forest patches".into());
    }
    let mut chest = vec![false; crate::sfx_limits::CHEST_BYTES / BLOCK];
    for (id, voices) in &play.effects {
        for voice in voices {
            let row = 16 + voice.source * 8;
            let at = u32::from_le_bytes(table[row..row + 4].try_into().unwrap()) as usize;
            let len = play.samples[voice.source].len() - 32 + psx_sfx::PARKING_TAIL.len();
            if at < free_play + 7 * SECTOR && at + len > free_play && HELD_AT_IDS.contains(id) {
                return Err(format!("ocarina loan covers held {id:#06x}"));
            }
            if matches!(id, 0x281F | 0x2820) {
                if at % BLOCK != 0 || at + len > crate::sfx_limits::CHEST_BYTES {
                    return Err(format!("chest wave not in patch: {at:#x} + {len}"));
                }
                chest[at / BLOCK..(at + len) / BLOCK].fill(true);
            } else if at < crate::sfx_limits::CHEST_BYTES {
                return Err(format!("chest patch covers {id:#06x}"));
            }
        }
    }
    if !chest.iter().all(|x| *x) { return Err("incomplete chest patch".into()); }
    let until = word(36);
    let from = until.checked_sub(FANFARE).ok_or("short Forest bank")?;
    let live = cook_songs(data, &ids[..5], options).map_err(|e| e.to_string())?;
    let mut used = 0;
    for (i, source) in songs.sources.iter().enumerate() {
        let row = table_index + 16 * i;
        let addr = word(row);
        let len = usize::from(u16::from_le_bytes([bank[row + 8], bank[row + 9]])) * BLOCK;
        if addr >= until || addr + len <= from {
            continue;
        }
        if addr < from || addr + len > until || live.sources.iter().any(|s| s.table_off == source.table_off) {
            return Err("river overlay touches a live instrument".into());
        }
        used += len;
    }
    if used != FANFARE {
        return Err(format!("Forest fanfare loan spans {used} bytes"));
    }
    if pack.len() > SECTOR {
        return Err("Forest fanfares need another sector".into());
    }
    let mut dry = bank[adpcm_off(bank) + from..adpcm_off(bank) + until].to_vec();
    dry.extend_from_slice(&adpcm[..crate::sfx_limits::CHEST_BYTES]);
    dry.resize(LOAN.div_ceil(SECTOR) * SECTOR, 0);
    dry.extend_from_slice(pack);
    dry.resize((LOAN.div_ceil(SECTOR) + 1) * SECTOR, 0);
    use crate::sfx_limits::{STONE_AT, STONE_SECTORS};
    const SPAN: usize = STONE_SECTORS * SECTOR;
    let mut keep = Vec::new();
    let mut found = 0;
    for &(sample, at) in resident {
        if at as usize == STONE_AT + keep.len() && found < 2 {
            keep.extend_from_slice(&sample[32..]);
            keep.extend_from_slice(&psx_sfx::PARKING_TAIL);
            found += 1;
        }
    }
    if found != 2 || keep.len() != crate::sfx_limits::STONE_BYTES || STONE_AT + keep.len() != 0x19450 {
        return Err("Gossip Stone crosses the Baba slot".into());
    }
    keep.resize(SPAN,0);
    keep.extend_from_slice(&dry);
    std::fs::write(out.join("forest_dry.osfx"), keep).map_err(|e| e.to_string())?;

    let mut river_curves = Curves::new();
    // The stone's two voices fit in the Baba patch. Water and Saria's laugh
    // use the separate fanfare loan while Link is in the stream room.
    let (river, _) = area_set(data, RIVER_IDS, false, true, Some(&mut river_curves))?;
    river_curves.retain(|&(n,_),_| river.effects[n].0 != 0x6863);
    let mut wet = play.clone();
    wet.effects.clear();
    let mut wet_curves = Curves::new();
    let mut append = |wet: &mut CookedEffectSet, i, id, v: Vec<_>, c: &mut Curves| {
        for k in 0..v.len() {
            let Some(curve) = c.remove(&(i, k)) else { continue };
            wet_curves.insert((wet.effects.len(), k), curve);
        }
        wet.effects.push((id, v));
    };
    for (i, (id, v)) in play.effects.into_iter().enumerate() {
        if !matches!(id, 0x281F | 0x2820 | 0x086F | 0x2887 | 0x0809 | 0x2866 | 0x083F) {
            append(&mut wet, i, id, v, &mut curves);
        }
    }
    // Only repack the sample descriptors actually referenced in this room.
    // Leaving the indoor sample rows in would force lower precision curves.
    let mut retained = Vec::new();
    for (_, voices) in &mut wet.effects {
        for voice in voices {
            voice.source = retained.iter().position(|&src| src == voice.source).unwrap_or_else(|| {
                retained.push(voice.source);
                retained.len() - 1
            });
        }
    }
    wet.samples = retained.iter().map(|&src| play.samples[src].clone()).collect();
    let old = retained.len();
    wet.samples.extend(river.samples);
    for (i, (id, mut v)) in river.effects.into_iter().enumerate() {
        for voice in &mut v {
            voice.source += old;
        }
        append(&mut wet, i, id, v, &mut river_curves);
    }
    let held: Vec<_> = wet.samples[..old].iter().map(|p| (p.as_slice(), 0)).collect();
    let (mut desc, mut water) = osfx(&wet, &held, &wet_curves, false)?;
    if desc.len() > SECTOR {
        return Err("Forest river table overflow".into());
    }
    let row = 16 + (old + 2) * 8;
    let first = u32::from_le_bytes(desc[row..row + 4].try_into().unwrap()) as usize;
    if first > crate::sfx_limits::STONE_BYTES || first > water.len() {
        return Err(format!("Gossip Stone needs {first} bytes"));
    }
    let mut stone = water.drain(..first).collect::<Vec<_>>();
    stone.resize(SPAN, 0);
    // Keep the swim stroke in the unused tail of the permanent extension.
    // Its descriptor is active only while room zero owns the bank.
    let stroke = wet.effects.last().ok_or("missing stroke")?;
    if stroke.0 != 0x0839 || stroke.1.len() != 1 || stroke.1[0].source + 1 != wet.samples.len() {
        return Err("unexpected stroke sample order".into());
    }
    let stroke_row = 16 + stroke.1[0].source * 8;
    let stroke_at = u32::from_le_bytes(desc[stroke_row..stroke_row+4].try_into().unwrap()) as usize - first;
    let stroke_data = wet.samples.last().unwrap();
    if water.get(stroke_at..).is_none_or(|tail| tail.len() != stroke_data.len()-32 + psx_sfx::PARKING_TAIL.len()
        || !tail.starts_with(&stroke_data[32..])) { return Err("stroke must be last".into()); }
    let stroke_addr = adpcm.len();
    adpcm.extend_from_slice(&water.split_off(stroke_at));
    table[12..16].copy_from_slice(&(adpcm.len() as u32).to_le_bytes());
    if water.len() > LOAN {
        return Err(format!("river needs {} bytes", water.len()));
    }
    eprintln!("river bank {} bytes, {} table bytes", water.len(), desc.len());
    desc[12..16].copy_from_slice(&table[12..16]);
    for (i, src) in retained.into_iter().enumerate() {
        desc[16 + i * 8..24 + i * 8].copy_from_slice(&table[16 + src * 8..24 + src * 8]);
    }
    for row in desc[16 + old * 8..stroke_row].chunks_exact_mut(8) {
        let addr = u32::from_le_bytes(row[..4].try_into().unwrap());
        if (addr as usize) < first {
            row[..4].copy_from_slice(&(0x8000_0000 | (STONE_AT as u32 + addr)).to_le_bytes());
            continue;
        }
        let addr = addr.checked_sub(first as u32).ok_or("invalid stone slot")?;
        if addr as usize >= water.len() {
            return Err("unexpected shared river sample".into());
        }
        row[..4].copy_from_slice(&(0x8000_0000 | (base + from as u32 + addr)).to_le_bytes());
    }
    desc[stroke_row..stroke_row+4].copy_from_slice(&(stroke_addr as u32).to_le_bytes());
    water.resize(LOAN.div_ceil(SECTOR) * SECTOR, 0);
    check_osfx(&desc)?;
    water.extend_from_slice(&desc);
    water.resize((LOAN.div_ceil(SECTOR) + 1) * SECTOR, 0);
    stone.extend_from_slice(&water);
    std::fs::write(out.join("forest_river.osfx"), stone).map_err(|e| e.to_string())?;

    Ok((table, adpcm, trimmed))
}

/// One of the Deku Tree's room sets ([`TREE_ROOM_SETS`]): as [`area_sounds`], with the pitch and the level of each voice as the sequencer ran them.
fn room_sounds(data: &AudioData, ids: &[u16], shared: &[(&[u8], u32)], v2: bool) -> Result<(Vec<u8>, Vec<u8>, usize), String> {
    let ((set, trimmed), curves) = room_set(data, ids)?;
    let (table, adpcm) = osfx(&set, shared, &curves, v2)?;
    Ok((table, adpcm, trimmed))
}

/// The voices and the trimmed samples of [`room_sounds`], with their curves.
fn room_set(data: &AudioData, ids: &[u16]) -> Result<((CookedEffectSet, usize), Curves), String> {
    let mut curves = Curves::new();
    let set = area_set(data, ids, false, true, Some(&mut curves))?;
    Ok((set, curves))
}

/// The voices and the trimmed samples of [`area_sounds`].
fn area_set(data: &AudioData, ids: &[u16], forest: bool, cap: bool, room_curves: Option<&mut Curves>) -> Result<(CookedEffectSet, usize), String> {
    let (mut patched, _) = crate::sfx_list::as_drums(data)?;
    if ids == FIELD_IDS || ids == PLAY_IDS {
        // Only Navi's call has a second voice from the instrument sound list.
        // The plain probe stops there and releases the first voice early.
        // As in the shop, require both original sample and pitch to survive.
        let (call, rest) = ids.strip_suffix(NAVI_MOTION).unwrap().split_last().unwrap();
        crate::sfx_list::check(data, &patched, NAVI_MOTION)?;
        if *call != 0x6843 {
            return Err("expected Navi's call at the end of the Field set".into());
        }
        if ids == FIELD_IDS {
            crate::sfx_list::check_adds_only(data, &patched, &[0x683A, 0x6823])?;
            crate::sfx_list::check(data, &patched, rest.strip_suffix(&[0x683A, 0x0830, 0x0831, 0x6823]).unwrap())?;
            crate::sfx_list::check(data, &patched, &[0x0830, 0x0831])?;
        } else {
            crate::sfx_list::check(data, &patched, rest)?;
        }
        crate::sfx_list::check_adds_only(data, &patched, &[*call])?;
    } else if forest {
        crate::sfx_list::check(data, &patched, ids)?;
    } else {
        crate::sfx_list::check_adds_only(data, &patched, ids)?;
    }
    let mut set = cook_effects(&patched, ids).map_err(|e| e.to_string())?;
    long_releases(&patched, &mut set, forest)?;
    limit_rock_lifetime(&mut set);
    if cap {
        cap_held(&mut set);
    }
    timer_pairs(&patched, &mut set)?;
    // Keep existing timer pairs and their pitch curves ahead of the extra defense rows.
    let last = ids.iter().rev().take_while(|id| TREE_GUARD.contains(id) || SWORD_IDS.contains(id) || NAVI_MOTION.contains(id)).count();
    if last >= TREE_GUARD.len() && ids.contains(&TIMER_ID) {
        let start = set.effects.len() - 4 - last;
        set.effects[start..].rotate_right(4);
    }
    // The envelope probe uses pitch and start times. Trimming samples
    // never changes those fields, so probe this set once before cutting
    // tails instead of cooking each room twice.
    let empty = Curves::new();
    let curves = match room_curves {
        Some(out) => {
            *out = voice_curves(&patched, &set)?;
            if ids == PLAY_IDS || ids == FIELD_IDS || ids == SHOP_IDS || ids == LAIR_IDS || ids == LAIR_CLEAR_IDS {
                // Preserve the falling sign-cut and slingshot pitches as well as
                // the wall impact, fairy pickup, and Navi movement envelopes.
                out.retain(|&(n, _), _| matches!(set.effects[n].0, 0x0830 | 0x0831 | 0x083F | 0x28A8 | 0x1811 | 0x1820) || NAVI_MOTION.contains(&set.effects[n].0) || (ids == PLAY_IDS && set.effects[n].0 == 0x083E));
            }
            &*out
        }
        None => &empty,
    };
    // The climb and equipment change share one cartridge recording but release it at
    // different times. Preserve the shorter existing sample and its parking block.
    if ids.contains(&0x0835) && ids.contains(&0x0831) {
        let (_, voices) = set.effects.iter_mut().find(|e| e.0 == 0x0831).ok_or("no ledge voice")?;
        let [voice] = voices.as_mut_slice() else { return Err("changed climb layers".into()); };
        let copy = set.samples[voice.source].clone();
        voice.source = set.samples.len();
        set.samples.push(copy);
    }
    let trimmed = trim_with_margin(&mut set, 0, ids.starts_with(TREE_IDS.split_at(TREE_SHARED_COUNT).0), curves);
    if ids == FILE_SELECT_IDS {
        crate::chime::append_fsel_layers(&mut patched, &mut set)?;
    }
    crate::chime::eye_switch(&mut patched, &mut set)?;
    crate::chime::append_fsel_error(&mut patched, &mut set)?;
    crate::script_notes::check(data, &set, "area set", &[TIMER_PAIR, TIMER_PAIR + 1, TIMER_PAIR + 2, TIMER_PAIR + 3])?;
    if std::env::var_os("OOT_AREA_SOUNDS_REPORT").is_some() {
        for (n, psau) in set.samples.iter().enumerate() {
            let users: Vec<String> = set.effects.iter().filter(|(_, v)| v.iter().any(|v| v.source == n)).map(|(id, _)| format!("{id:#06x}")).collect();
            eprintln!("  sample {n}: {} B {}", psau.len() - 32, users.join(" "));
        }
    }
    Ok((set, trimmed))
}

/// Two points nobody hears apart: an update of time, and a step of level or two cents of pitch.
fn near(a: &[u8; 4], b: &[u8; 4]) -> bool {
    let half = |p: &[u8; 4], k: usize| u16::from_le_bytes([p[k], p[k + 1]]);
    let pitch = a[1] & 0x80 != 0;
    let value = if pitch { half(a, 2).abs_diff(half(b, 2)) <= half(a, 2) / 900 } else { (2..4).all(|k| a[k].abs_diff(b[k]) <= 1) };
    (b[1] & 0x80 != 0) == pitch && half(a, 0).abs_diff(half(b, 0)) <= 1 && value
}

/// The points of a voice's `run` whose levels, or whose pitches, move by more than `steady` hundredths of their highest (a pitch counts four
/// times: the ear hears a step of it sooner). The others stay at the voice's own level or pitch.
fn moving(run: Vec<[u8; 4]>, steady: u32) -> Vec<[u8; 4]> {
    let span = |values: Vec<u32>| match (values.iter().min(), values.iter().max()) {
        (Some(low), Some(&high)) if high != 0 => ((high - low) * 100).div_ceil(high),
        _ => 0,
    };
    let (pitch, level): (Vec<[u8; 4]>, Vec<[u8; 4]>) = run.iter().copied().partition(|p| p[1] & 0x80 != 0);
    let pitches = span(pitch.iter().map(|p| u32::from(u16::from_le_bytes([p[2], p[3]]))).collect()) * 4;
    let levels = [2, 3].map(|k| span(level.iter().map(|p| u32::from(p[k])).collect())).into_iter().max().unwrap_or(0);
    let mut out = if levels > steady { level } else { Vec::new() };
    out.extend(if pitches > steady { pitch } else { Vec::new() });
    out
}

/// The mixer holds the last value of each curve. A final point equal to its
/// predecessor adds no information. Preserve any point needed by another
/// overlapping run, and do this after sharing so the actual values stay exact.
fn omit_held_ends(points: &mut Vec<[u8; 4]>, runs: &mut [(usize, usize)]) {
    let mut needed = vec![false; points.len()];
    for &(at, count) in runs.iter() {
        let slice = &points[at..at + count];
        let pitch = slice.partition_point(|p| p[1] & 0x80 == 0);
        for (start, mut end) in [(0, pitch), (pitch, count)] {
            while end > start + 1 && slice[end - 1][2..] == slice[end - 2][2..] {
                end -= 1;
            }
            needed[at + start..at + end].fill(true);
        }
    }
    let mut offset = vec![0; points.len() + 1];
    for (i, keep) in needed.into_iter().enumerate() {
        if keep { points[offset[i]] = points[i]; }
        offset[i + 1] = offset[i] + usize::from(keep);
    }
    for (at, count) in runs {
        *count = offset[*at + *count] - offset[*at];
        *at = offset[*at];
    }
    points.truncate(*offset.last().unwrap());
}

/// The mixer samples a curve every VBlank, at updates 0, 3, 6...
/// Repack only if the table would otherwise lose points to the rate
/// limit. A point can go only if the exact Q8 interpolation gives the
/// same level and pitch at every playable clock, including the tail.
/// Match game/src/sfx.rs env_tick and level, including the held tail.
fn compact_fields(set: &CookedEffectSet, points: &mut Vec<[u8; 4]>, runs: &mut [(usize, usize)]) {
    type Knot = [u8; 4];
    fn clock(p: &Knot) -> u32 {
        u32::from(u16::from_le_bytes([p[0], p[1]]) & 0x7fff)
    }
    fn value(p: &Knot) -> [i32; 2] {
        if p[1] & 128 != 0 {
            [i32::from(u16::from_le_bytes([p[2], p[3]])), 0]
        } else {
            [p[2], p[3]].map(|x| i32::from(x) * 64 + 32)
        }
    }
    fn sample(p: &[Knot], time: u32) -> [i32; 2] {
        let stop = p.partition_point(|k| clock(k) <= time);
        if stop == 0 {
            return value(&p[0]);
        }
        let last = &p[stop - 1];
        let a = value(last);
        if stop == p.len() {
            return a;
        }
        let next = &p[stop];
        let b = value(next);
        let t = clock(last);
        let f = (((time - t) << 8) / (clock(next) - t)) as i32;
        std::array::from_fn(|i| a[i] + (((b[i] - a[i]) * f) >> 8))
    }
    let mut out = Vec::<Knot>::new();
    for ((at, count), voice) in runs.iter_mut().zip(set.effects.iter().flat_map(|(_, v)| v)) {
        // psx_sfx::Mixer retires a timed one-shot before env_tick at
        // ceil(release / 3). Looping and untimed samples keep the full tail.
        let last = match voice.released_after {
            Some(r) if !voice.looped => r.saturating_sub(1),
            _ => u32::MAX,
        };
        let original = &points[*at..*at + *count];
        let pitch = original.partition_point(|k| k[1] & 128 == 0);
        let mut packed = Vec::<Knot>::new();
        for row in [&original[..pitch], &original[pitch..]] {
            let Some(end) = row.last() else { continue };
            let mut current = row.to_vec();
            for i in (0..current.len()).rev() {
                if current.len() == 1 {
                    break;
                }
                let k = current.remove(i);
                if (0..=last.min(clock(end) + 3))
                    .step_by(3)
                    .any(|t| sample(row, t) != sample(&current, t))
                {
                    current.insert(i, k);
                }
            }
            packed.extend(current);
        }
        *at = (0..=out.len())
            .find(|&i| out[i..].iter().zip(&packed).all(|(a, b)| a == b))
            .unwrap();
        *count = packed.len();
        out.extend(packed.into_iter().skip(out.len() - *at));
    }
    *points = out;
}

/// The tables and the SPU-ADPCM of [`area_sounds`]: OSFX version 1 in a sector, or version 2 (`v2`, the Deku Tree's rooms: more points)
/// in two (`game/src/sfx.rs`).
fn osfx(set: &CookedEffectSet, shared: &[(&[u8], u32)], curves: &Curves, v2: bool) -> Result<(Vec<u8>, Vec<u8>), String> {
    // Forest uses the 1,968 bytes following its music tables. The final
    // placement check below also enforces the real pack's available size.
    let forest_pack = set.effects.iter().map(|e| e.0).eq(PLAY_IDS.iter().copied().chain([0x2866]));
    let (room, most_points) = if v2 { (2 * SECTOR, 0x7FFF) } else if forest_pack { (1968, 255) } else { (SECTOR, 255) };
    // Each voice's run of level and pitch points, as close as the sector and the point count's byte allow; equal runs are stored once.
    // Where two points of each are still too many, the voices that move least (`steady`, [`moving`]) keep their mean level or pitch.
    let plain = 16 + 8 * set.samples.len() + 6 * set.effects.len() + 12 * set.effects.iter().map(|(_, v)| v.len()).sum::<usize>();
    let mut points: Vec<[u8; 4]> = Vec::new();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (most, steady) in (2..=6).rev().map(|most| (most, 0)).chain((1..=100).map(|steady| (2, steady))) {
        points.clear();
        runs.clear();
        for (e, (_, voices)) in set.effects.iter().enumerate() {
            for (k, v) in voices.iter().enumerate() {
                let run = curves.get(&(e, k)).map_or(Vec::new(), |r| crate::nightmare_sfx::curve_points(r, v.released_after, most));
                let run = if steady == 0 { run } else { moving(run, steady) };
                // Where the points hold it whole, else where their end starts it (an empty end always does).
                let at = (0..=points.len()).find(|&at| points[at..].iter().zip(&run).all(|(a, b)| near(a, b))).unwrap_or(points.len());
                let held = points.len() - at;
                if held < run.len() {
                    points.extend_from_slice(&run[held..]);
                }
                runs.push((if run.is_empty() { 0 } else { at }, run.len()));
            }
        }
        let river_pack = set.effects.iter().any(|(id, _)| *id == 0x3831);
        if river_pack || (v2 || forest_pack) && (points.len() > most_points || plain + 4 * points.len() > room) {
            omit_held_ends(&mut points, &mut runs);
        }
        if v2 && plain + 4 * points.len() > room {
            compact_fields(set, &mut points, &mut runs);
        }
        if points.len() <= most_points && plain + 4 * points.len() <= room {
            if std::env::var_os("OOT_AREA_SOUNDS_REPORT").is_some() {
                eprintln!("  points: at most {most} a run, steady {steady}");
            }
            break;
        }
    }
    let mut adpcm = Vec::new();
    let mut t = Vec::new();
    let voices: usize = set.effects.iter().map(|(_, v)| v.len()).sum();
    if voices > crate::sfx_limits::AREA_VOICES { return Err(format!("area extension has {voices} voices, maximum {}", crate::sfx_limits::AREA_VOICES)); }
    t.extend_from_slice(b"OSFX");
    t.extend_from_slice(&if v2 { 2u16 } else { 1 }.to_le_bytes());
    for n in [set.samples.len(), set.effects.len(), voices, points.len() & if v2 { 0xFF } else { !0 }, 0, points.len() >> 8] {
        t.push(u8::try_from(n).map_err(|_| format!("too many entries ({n})"))?);
    }
    let total: usize = set.samples.iter().map(|p| p.len() - 32 + psx_sfx::PARKING_TAIL.len()).sum();
    t.extend_from_slice(&(total as u32).to_le_bytes());
    let mut total = total;
    for (source, psau) in set.samples.iter().enumerate() {
        // 12-byte container and 20-byte audio header, then the blocks at the cartridge's 32 kHz.
        match shared.iter().find(|(r, _)| r.len() >= psau.len() && same_sample(r, psau)) {
            Some(&(resident, addr)) => {
                // ext_voice suppresses this resident address while the reward
                // instruments own it. No other area may assign it.
                if addr == 0x3ac80 && set.effects.iter().any(|(id, voices)| {
                    *id != 0x6827 && voices.iter().any(|v| v.source == source)
                }) {
                    return Err("another effect aliases the lobby fall sample".into());
                }
                if std::env::var_os("OOT_AREA_SOUNDS_REPORT").is_some() {
                    eprintln!("  already there: {} B at {addr:#x}", psau.len() - 32);
                }
                t.extend_from_slice(&(addr | 0x8000_0000).to_le_bytes());
                t.extend_from_slice(&u16::try_from((resident.len() - 32) / BLOCK).map_err(|e| e.to_string())?.to_le_bytes());
                total -= psau.len() - 32 + psx_sfx::PARKING_TAIL.len();
            }
            None => {
                t.extend_from_slice(&(adpcm.len() as u32).to_le_bytes());
                t.extend_from_slice(&u16::try_from((psau.len() - 32) / BLOCK).map_err(|e| e.to_string())?.to_le_bytes());
                adpcm.extend_from_slice(&psau[32..]);
                adpcm.extend_from_slice(&psx_sfx::PARKING_TAIL);
            }
        }
        t.extend_from_slice(&(psx_seq_cook::cook::NATIVE_RATE as u16).to_le_bytes());
    }
    t[12..16].copy_from_slice(&(total as u32).to_le_bytes());
    let mut first = 0usize;
    for (id, v) in &set.effects {
        t.extend_from_slice(&id.to_le_bytes());
        t.push(u8::try_from(first).map_err(|e| e.to_string())?);
        t.push(u8::try_from(v.len()).map_err(|e| e.to_string())?);
        t.extend_from_slice(&[0; 2]);
        first += v.len();
    }
    for (v, &(first_point, count)) in set.effects.iter().flat_map(|(_, v)| v).zip(&runs) {
        // The game reads the sample in 7 bits (game/src/sfx_row.rs: the looped flag is bit 7); an OSFX start keeps 16.
        if v.source > 0x7F {
            return Err(format!("area set: sample {} does not fit the game's voice row", v.source));
        }
        t.push(u8::try_from(v.source).map_err(|e| e.to_string())?);
        // Version 2: bits 1 to 7 are the first point's bits 8 to 14.
        t.push(u8::from(v.looped) | ((first_point >> 8) << 1) as u8);
        t.extend_from_slice(&v.pitch_q12.to_le_bytes());
        t.push(level_byte(v.left));
        t.push(level_byte(v.right));
        let released = v.released_after.map_or(0xFFFF, |r| u16::try_from(r).unwrap_or(0xFFFE));
        t.extend_from_slice(&released.to_le_bytes());
        t.extend_from_slice(&u16::try_from(v.starts_after.saturating_sub(1)).unwrap_or(0).to_le_bytes());
        t.extend_from_slice(&[first_point as u8, count as u8]);
    }
    for point in &points {
        t.extend_from_slice(point);
    }
    if t.len() > room {
        return Err(format!("OSFX tables of {} B over their {room} B", t.len()));
    }
    Ok((t, adpcm))
}

/// `table` read as `game/src/sfx.rs` extend and ext_voice read it: its parts inside it, and every voice's points among the points.
fn check_osfx(table: &[u8]) -> Result<(), String> {
    let version = u16::from_le_bytes([table[4], table[5]]);
    let points = usize::from(table[9]) | if version == 2 { usize::from(table[11]) << 8 } else { 0 };
    let (samples, effects, voices, rows) = (usize::from(table[6]), usize::from(table[7]), usize::from(table[8]), usize::from(table[10]));
    let voices_at = 16 + 8 * samples + 6 * effects;
    let end = voices_at + 12 * voices + 4 * points + 6 * rows;
    if &table[..4] != b"OSFX" || !(1..=2).contains(&version) || end > table.len() {
        return Err(format!("OSFX v{version}: {end} B of parts in {} B", table.len()));
    }
    for v in table[voices_at..voices_at + 12 * voices].chunks(12) {
        let (first, count) = (usize::from(v[10]) | usize::from(v[1] & 0xFE) << 7, usize::from(v[11]));
        if count != 0 && first + count > points {
            return Err(format!("OSFX v{version}: a voice's points {first}+{count} past the {points}"));
        }
    }
    Ok(())
}

/// The resident samples (with their SPU RAM addresses) that end at or below `end`: the ones an area whose bank starts there keeps.
fn below<'a>(resident: &[(&'a [u8], u32)], end: u32) -> Vec<(&'a [u8], u32)> {
    resident.iter().copied().filter(|&(p, at)| at + (p.len() - 32 + 16) as u32 <= end).collect()
}

/// OSFB v2 (see `game/src/sfx.rs`): the sample blobs, then each effect's voices.
/// The header's last word is the first enemy sample (`ENEMY_IDS`, low byte), how many enemy samples from it Gohma's lair
/// keeps (the high byte's low nibble: from the next one on, the samples are the ones the lair overwrites: the footsteps it never
/// plays, [`LAIR_SILENT_IDS`], then the other enemy samples) and how many after those Kokiri Forest keeps (its high nibble:
/// those footsteps and its Deku Babas'; the forest overwrites the ones after them).
fn osfb(set: &CookedEffectSet, enemy_first: usize, kept: usize, kokiri: usize) -> Result<Vec<u8>, String> {
    // The game's tables (`game/src/sfx.rs` MAX_SAMPLES, MAX_EFFECTS, MAX_VOICES): a bigger set arms nothing.
    let voices: usize = set.effects.iter().map(|(_, v)| v.len()).sum();
    use crate::sfx_limits::{MAX_EFFECTS, MAX_SAMPLES, MAX_VOICES};
    if set.samples.len() > MAX_SAMPLES || set.effects.len() > MAX_EFFECTS {
        return Err(format!("resident set: {} samples, {} effects, {voices} voices (the game holds {MAX_SAMPLES}, {MAX_EFFECTS}, {MAX_VOICES})", set.samples.len(), set.effects.len()));
    }
    if kept > 15 || kokiri > 15 {
        return Err(format!("{kept} enemy samples kept by the lair, {kokiri} by the forest: the header holds 15 of each"));
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"OSFB");
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&u16::try_from(set.samples.len()).map_err(|e| e.to_string())?.to_le_bytes());
    out.extend_from_slice(&u16::try_from(set.effects.len()).map_err(|e| e.to_string())?.to_le_bytes());
    out.push(u8::try_from(enemy_first).map_err(|e| e.to_string())?);
    out.push((kept | kokiri << 4) as u8);
    let mut offset = 12 + 8 * set.samples.len();
    for (_, voices) in &set.effects {
        offset += 4 + 10 * voices.len();
    }
    let mut table = Vec::new();
    for blob in &set.samples {
        offset = (offset + 3) & !3;
        table.push((offset, blob.len()));
        offset += blob.len();
    }
    for &(at, len) in &table {
        out.extend_from_slice(&(at as u32).to_le_bytes());
        out.extend_from_slice(&(len as u32).to_le_bytes());
    }
    // The last voice of 1823 is also the first of 1818. Keep the file
    // self-contained, using the spare effect byte to mark the overlap.
    // Reorder effect rows independently of the sample upload order.
    let mut ordered: Vec<_> = set.effects.iter().collect();
    ordered.sort_by_key(|(id, _)| match *id { 0x1823 => 1, 0x1818 => 2, 0x385E => 3, 0x386B => 4, 0x4824 => 5, 0x4831 => 6, _ => 0 });
    let mut last = None;
    let mut stored = 0;
    for (id, voices) in ordered {
        let header = out.len();
        out.extend_from_slice(&id.to_le_bytes());
        out.push(u8::try_from(voices.len()).map_err(|e| e.to_string())?);
        out.push(0);
        for v in voices {
            // The game keeps a voice row in 8 bytes (game/src/sfx.rs `VoiceRec`): the sample in 7 bits, the start in one byte.
            let starts = v.starts_after.saturating_sub(1);
            if v.source > 0x7F || starts > 0xFF {
                return Err(format!("{id:#06x}: sample {} or start {starts} does not fit the game's voice row", v.source));
            }
            out.push(u8::try_from(v.source).map_err(|e| e.to_string())?);
            out.push(u8::from(v.looped));
            out.extend_from_slice(&v.pitch_q12.to_le_bytes());
            out.push(level_byte(v.left));
            out.push(level_byte(v.right));
            let released = v.released_after.map_or(0xFFFF, |r| u16::try_from(r).unwrap_or(0xFFFE));
            out.extend_from_slice(&released.to_le_bytes());
            out.extend_from_slice(&u16::try_from(v.starts_after.saturating_sub(1)).unwrap_or(0).to_le_bytes());
        }
        // Deku Baba damage has two immediate voices and a single delayed
        // voice. Place the delayed record between them. start_effect still
        // strikes the immediate pair in order and queues exactly one record
        // at its original time. The second immediate voice is also the first
        // Skulltula damage voice. Share only a byte-identical boundary row.
        if *id == 0x385E {
            let rows = &mut out[header + 4..];
            if rows.len() != 30 || rows[8] != 0 || rows[18] != 0 || rows[28] == 0 {
                return Err("unexpected Deku Baba damage sequence".into());
            }
            rows[10..].rotate_left(10);
        }
        // The first notes of both chimes match. Move the only immediate
        // voice to the end, retaining queue insertion order for all delays.
        if *id == 0x4824 {
            let rows = &mut out[header + 4..];
            if rows.len() != 60 || rows[8] != 0 || rows[10..].chunks_exact(10).any(|r| r[8] == 0) {
                return Err("unexpected chime sequence".into());
            }
            rows.rotate_left(10);
        }
        let overlap = matches!((last, *id), (Some(0x1823), 0x1818) | (Some(0x385E), 0x386B) | (Some(0x4824), 0x4831)) && !voices.is_empty()
            && out[header - 10..header] == out[header + 4..header + 14];
        out[header + 3] = u8::from(overlap);
        stored += voices.len() - usize::from(overlap);
        last = (!voices.is_empty()).then_some(*id);
    }
    if stored > MAX_VOICES {
        return Err(format!("resident set needs {stored} distinct voice slots, maximum {MAX_VOICES}"));
    }
    for (blob, &(at, _)) in set.samples.iter().zip(&table) {
        out.resize(at, 0);
        out.extend_from_slice(blob);
    }
    Ok(out)
}

/// An SPU level as the byte the bank stores (the level divided by 64, never zero for a sound).
fn level_byte(level: i16) -> u8 {
    u8::try_from((i32::from(level).max(0) + 32) >> 6).unwrap_or(u8::MAX).max(1)
}

/// The area's chest and item fanfares as one disc sector (after the bank in its chunk), which the game keeps in RAM while the area's bank is
/// loaded (`game/src/music.rs`): `[open length u16][item length u16]`, then the two songs back to back. An area with the
/// token's fanfare (`NA_BGM_SMALL_ITEM_GET`) has it after them, from a word boundary, its length in the two bytes before it.
/// `None` for an area without them.
fn fanfare_pack(area: &Area, songs: &[Vec<u8>]) -> Result<Option<Vec<u8>>, String> {
    let find = |prefix: &str| {
        area.songs.iter().position(|(file, _)| file.starts_with(prefix)).map(|i| &songs[i])
    };
    // Gohma's lair uses the item slot for the heart container. Field uses it for the owl.
    let Some(item) = find("item_get").or_else(|| find("heart_get")).or_else(|| find("owl")) else { return Ok(None) };
    // An area without a chest has no opening fanfare: length 0.
    let open: &[u8] = find("chest_open").map_or(&[], |song| song.as_slice());
    let len = |song: &[u8]| u16::try_from(song.len()).map_err(|e| e.to_string());
    let mut pack = Vec::with_capacity(4 + open.len() + item.len());
    pack.extend_from_slice(&len(open)?.to_le_bytes());
    pack.extend_from_slice(&len(item.as_slice())?.to_le_bytes());
    pack.extend_from_slice(open);
    pack.extend_from_slice(item.as_slice());
    if let Some(small) = find("small_item") {
        pack.resize((pack.len() + 2).div_ceil(4) * 4, 0);
        let at = pack.len() - 2;
        pack[at..].copy_from_slice(&len(small.as_slice())?.to_le_bytes());
        pack.extend_from_slice(small.as_slice());
    }
    if pack.len() > SECTOR {
        return Err(format!(
            "area {}: the fanfares need {} bytes (opening {}, item {}, small item {}), more than a sector",
            area.name, pack.len(), open.len(), item.len(), find("small_item").map_or(0, Vec::len)
        ));
    }
    Ok(Some(pack))
}

/// The forest bank's tail: the samples only its last song (`NA_BGM_OCA_FAIRY_GET`, Saria's farewell) plays, by the cartridge samples
/// a cook of the other songs leaves out. Their ADPCM is moved to the end of the bank's ADPCM (the sample table's offsets follow) and cut
/// off it: the header's ADPCM length leaves it out, so the bank loads without it and every forest sound set starts where it began.
/// The returned bytes go first in [`TAIL_SET`], which lands them where the sample table says (the game loads that set for the
/// farewell, `game/src/music.rs` CUT_FAREWELL). `full` keeps the whole bank, for the render gate. With `least` the tail is only as many of
/// them as make at least that many bytes, the fewest bytes that do.
fn ocarina_tail(data: &AudioData, ids: &[usize], options: &Options, set: &psx_seq_cook::cook::CookedSet, bank: &mut Vec<u8>, least: Option<usize>) -> Result<(Vec<u8>, Vec<u8>), String> {
    let rest = cook_songs(data, &ids[..ids.len() - 1], options).map_err(|e| e.to_string())?;
    let mut own: Vec<bool> = set.sources.iter().map(|s| !rest.sources.iter().any(|r| r.table_off == s.table_off)).collect();
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
    let count = usize::from(u16::from_le_bytes([bank[14], bank[15]]));
    let (table, from, len) = (word(bank, 24), adpcm_off(bank), word(bank, 36));
    if count != own.len() {
        return Err(format!("forest bank: {count} samples, the cook names {}", own.len()));
    }
    // (offset, bytes, index) of every sample in ADPCM order; they must tile the ADPCM for the move to be a permutation.
    let mut samples: Vec<(usize, usize, usize)> =
        (0..count).map(|i| (word(bank, table + 16 * i), usize::from(u16::from_le_bytes([bank[table + 16 * i + 8], bank[table + 16 * i + 9]])) * BLOCK, i)).collect();
    samples.sort();
    if samples.windows(2).any(|w| w[0].0 + w[0].1 != w[1].0) || samples.first().map_or(0, |s| s.0) != 0 || samples.last().map_or(0, |s| s.0 + s.1) != len {
        return Err("forest bank: its samples do not tile the ADPCM".into());
    }
    if std::env::var_os("OOT_AREA_SOUNDS_REPORT").is_some() {
        let alone: Vec<_> = ids.iter().map(|&id| cook_songs(data, &[id], options).map(|c| c.sources.iter().map(|r| r.table_off).collect::<Vec<_>>()).unwrap_or_default()).collect();
        for s in &samples {
            let users: Vec<usize> = alone.iter().enumerate().filter(|(_, a)| a.contains(&set.sources[s.2].table_off)).map(|(n, _)| n).collect();
            eprintln!("  bank sample {}: {} B songs {users:?}", s.2, s.1);
        }
        eprintln!("  the last song's own samples: {:?}", samples.iter().filter(|s| own[s.2]).map(|s| s.1).collect::<Vec<_>>());
    }
    if let Some(least) = least {
        let last: Vec<_> = samples.iter().filter(|s| own[s.2]).copied().collect();
        let bytes = |pick: u32| last.iter().enumerate().filter(|(n, _)| pick >> n & 1 != 0).map(|(_, s)| s.1).sum::<usize>();
        let pick = (1..1u32 << last.len()).filter(|&pick| bytes(pick) >= least).min_by_key(|&pick| bytes(pick)).ok_or("the last song's own samples are too short")?;
        own = vec![false; count];
        for (n, s) in last.iter().enumerate() {
            own[s.2] = pick >> n & 1 != 0;
        }
    }
    let old = bank[from..from + len].to_vec();
    let mut adpcm = Vec::with_capacity(len);
    for &last in &[false, true] {
        for &(off, bytes, i) in samples.iter().filter(|s| own[s.2] == last) {
            bank[table + 16 * i..table + 16 * i + 4].copy_from_slice(&(adpcm.len() as u32).to_le_bytes());
            adpcm.extend_from_slice(&old[off..off + bytes]);
        }
    }
    let tail_len: usize = samples.iter().filter(|s| own[s.2]).map(|s| s.1).sum();
    bank[from..from + len].copy_from_slice(&adpcm);
    let full = bank.clone();
    bank.truncate(from + len - tail_len);
    bank[36..40].copy_from_slice(&((len - tail_len) as u32).to_le_bytes());
    Ok((adpcm[len - tail_len..].to_vec(), full))
}

/// Put `lead` into a set's ADPCM at `at`: its own samples from there on (not the resident ones, bit 31) move up past it.
fn insert_lead(table: &mut [u8], adpcm: &mut Vec<u8>, at: usize, lead: &[u8]) {
    let word = |t: &[u8], at: usize| u32::from_le_bytes([t[at], t[at + 1], t[at + 2], t[at + 3]]);
    for k in 0..usize::from(table[6]) {
        let entry = 16 + 8 * k;
        let off = word(table, entry);
        if off & 0x8000_0000 == 0 && off as usize >= at {
            table[entry..entry + 4].copy_from_slice(&(off + lead.len() as u32).to_le_bytes());
        }
    }
    let total = word(table, 12) + lead.len() as u32;
    table[12..16].copy_from_slice(&total.to_le_bytes());
    adpcm.splice(at.min(adpcm.len())..at.min(adpcm.len()), lead.iter().copied());
}

/// Where a PSQB bank's tables end, rounded up to 16 bytes: after its envelope table (the header's envelope offset at 28 and its point
/// count at 16, 4 bytes a point). The bytes from there to the ADPCM ([`adpcm_off`]) are padding the game reads with the tables
/// (`music.rs` load_bank).
fn bank_pad(bank: &[u8]) -> usize {
    let env = u32::from_le_bytes([bank[28], bank[29], bank[30], bank[31]]) as usize;
    (env + 4 * usize::from(u16::from_le_bytes([bank[16], bank[17]]))).div_ceil(16) * 16
}

#[path="tree_reach.rs"]
mod tree_reach;

/// The four Tree sequences share a bank. Only OPEN_TRE_BOX selects sample
/// 6, and none selects 11. Place them together and borrow only their unused
/// suffix. Sample 4 in the room-specific chest payload also has unused space.
/// Compare the actual sequencer output against the unmodified cook
/// and bound each instrument through a complete late update batch.
fn place_tree_effects(bank: &mut [u8], songs: &[Vec<u8>], samples: &[Vec<u8>]) -> Result<[usize; 8], String> {
    use psx_seq::{format::Bank, Sequencer};
    use psx_seq_cook::render::{render, Renderer};
    let render_pcm = |data: &[u8], song: &[u8]| {
        let mut song = song.to_vec();
        let bank = Bank::parse(data).map_err(|e| format!("Tree bank: {e:?}"))?;
        let mut renderer = Renderer::new(&bank, 0x1010);
        let mut seq: Sequencer<'_, 1, GATE_VOICES> = Sequencer::new(((1 << GATE_VOICES) - 1) << GATE_FIRST_VOICE);
        seq.set_bank(bank, 0x1010);
        seq.start(0, &mut song).map_err(|e| format!("Tree song: {e:?}"))?;
        render(&mut seq, &mut renderer, GATE_SECONDS, |_, _, _| {});
        if seq.unsupported_ops() != 0 {
            return Err("unsupported sequence in torch proof".to_string());
        }
        Ok(renderer.out)
    };
    let before = bank.to_vec();
    let start = adpcm_off(bank);
    let table = u32::from_le_bytes(bank[24..28].try_into().unwrap()) as usize;
    let parsed = Bank::parse(bank).map_err(|e| format!("Tree bank: {e:?}"))?;
    let read = |i| parsed.sample(i).map(|s| (s.adpcm_off as usize, s.blocks as usize * BLOCK));
    let layout = [6, 7, 9, 10, 11, 4].map(read);
    if songs.len() != 4 || samples.iter().map(Vec::len).ne([26_912 + 32, 4784 + 32, 3776 + 32, 5584 + 32, 1952 + 32, 3408 + 32, 1712 + 32, 6768 + 32])
        || layout != [Some((76_256, 31_568)), Some((107_824, 21_728)), Some((129_552, 18_384)),
            Some((147_936, 15_824)), Some((163_760, 13_184)), Some((190_576, 18_336))]
    {
        return Err("recheck torch placement against new Tree bank".into());
    }

    let mut guard = before.clone();
    // Move 6 next to 11 by sliding 7, 9 and 10 down. The two
    // per-room chest samples after this range stay at their old offsets.
    guard[start + 76_256..start + 163_760].rotate_left(31_568);
    for i in [6, 7, 9, 10] {
        let pos = table + 16 * i;
        let off = if i == 6 { 163_760 - 31_568 } else { read(i as u16).unwrap().0 - 31_568 };
        guard[pos..pos + 4].copy_from_slice(&(off as u32).to_le_bytes());
    }
    bank.copy_from_slice(&guard);
    // 6 + silent 11 hold both call layers and the torch. 9 holds the
    // landing and contact samples, 10 the climb. The big chests retain
    // the wall cry and thud in 4. Each instrument loops on a silent
    // stop block before the first effect, even on a stalled CPU.
    let ends = [176_944, 150_016, 145_216, 208_912, 203_312, 116_368, 112_944, 132_192];
    let mut locations = [0; 8];
    for (i, (sample, end)) in samples.iter().zip(ends).enumerate() {
        let at = end - (sample.len() - 32) - psx_sfx::PARKING_TAIL.len();
        locations[i] = at;
        guard[start + at..start + end].fill(0);
        bank[start + at..start + end - psx_sfx::PARKING_TAIL.len()].copy_from_slice(&sample[32..]);
        bank[start + end - psx_sfx::PARKING_TAIL.len()..start + end].copy_from_slice(&psx_sfx::PARKING_TAIL);
    }
    let stops = [(4, locations[4]), (6, locations[2]), (9, locations[6]), (10, locations[7])];
    tree_reach::verify(bank, songs, stops)?;
    for (_, at) in stops {
        bank[start + at - BLOCK..start + at].copy_from_slice(&psx_sfx::PARKING_TAIL);
        guard[start + at - 2*BLOCK..start + at].fill(0);
    }
    for (i, song) in songs.iter().enumerate() {
        let original = render_pcm(&before, song)?;
        if render_pcm(&guard, song)? != original || render_pcm(bank, song)? != original {
            return Err(format!("room effects change Tree song {i}"));
        }
    }
    // Only the dungeon theme and opening chest can play during this
    // loan. Check all seven original sectors even though only 5,936 bytes are shared.
    let mut muted = bank.to_vec();
    muted[start + 17 * SECTOR - 4096..start + 24 * SECTOR].fill(0);
    for i in [0, 3] {
        if render_pcm(&muted, &songs[i])? != render_pcm(bank, &songs[i])? {
            return Err(format!("Tree air loan affects song {i}"));
        }
    }
    Ok(locations)
}

/// Where a PSQB bank's ADPCM starts: its tables take that many bytes (a whole number of sectors).
fn adpcm_off(bank: &[u8]) -> usize {
    u32::from_le_bytes([bank[32], bank[33], bank[34], bank[35]]) as usize
}

/// Cook every area into `out`.
/// The Fairy Ocarina's voice for free play (`game/src/scene_actors/ocarina.rs`): `NA_SE_OC_OCARINA` as the effects probe plays it
/// with the ocarina channel's IO ports at their defaults (port 5, the pitch: 0, `OCARINA_PITCH_C4`; port 7, the instrument: 0, the
/// Fairy Ocarina), cooked as an area's sounds are ([`area_sounds`]). `out` is that one-effect OSFX table (`u32 table bytes`, the
/// table), which the Ocarina owner's image carries; its SPU-ADPCM goes to `out` with the extension `adpcm`, a disc chunk of its own
/// that the image streams straight to SPU RAM while Link raises the ocarina (13 KB less image to place in the workspace).
pub fn cook_ocarina_voice(rom_path: &Path, segments: &Path, out: &Path) -> Result<String, String> {
    let rom = Rom::load(rom_path, segments).map_err(|e| e.to_string())?;
    let data = AudioData::load(&rom).map_err(|e| e.to_string())?;
    let (data, _) = crate::small_adpcm::as_vadpcm(&data)?;
    let (mut table, adpcm, _) = area_sounds(&data, &[OCARINA_VOICE], false, false, &[])?;
    // The game lets the note go itself (`Audio_StopSfxById` when the button is let go): no release time of the probe's.
    let at = table.len() - 12 * usize::from(table[8]);
    for v in table[at..].chunks_mut(12) {
        v[6..8].copy_from_slice(&0xFFFFu16.to_le_bytes());
    }
    let mut blob = (table.len() as u32).to_le_bytes().to_vec();
    blob.extend_from_slice(&table);
    std::fs::write(out, &blob).map_err(|e| format!("{}: {e}", out.display()))?;
    let raw = out.with_extension("adpcm");
    std::fs::write(&raw, &adpcm).map_err(|e| format!("{}: {e}", raw.display()))?;
    // The voices, for the log: sample, loop, pitch, levels, release and start (180 Hz updates).
    let voices = usize::from(table[8]);
    let vat = table.len() - voices * 12;
    let mut line = format!("ocarina voice: {} B of ADPCM, rate {}, {} voice(s):", adpcm.len(), u16::from_le_bytes([table[22], table[23]]), voices);
    for v in table[vat..].chunks(12) {
        line.push_str(&format!(" [sample {} loop {} pitch {} levels {} {} release {} start {}]", v[0], v[1], u16::from_le_bytes([v[2], v[3]]), v[4], v[5], u16::from_le_bytes([v[6], v[7]]), u16::from_le_bytes([v[8], v[9]])));
    }
    Ok(line)
}

/// `NA_SE_OC_OCARINA`.
const OCARINA_VOICE: u16 = 0x5800;

pub fn cook_audio(rom_path: &Path, segments: &Path, out: &Path) -> Result<(), String> {
    let rom = Rom::load(rom_path, segments).map_err(|e| e.to_string())?;
    let data = AudioData::load(&rom).map_err(|e| e.to_string())?;
    // The 2-bit ADPCM samples (most voices) as 4-bit VADPCM: the SDK's cook reads only the latter (`small_adpcm.rs`).
    let (data, small) = crate::small_adpcm::as_vadpcm(&data)?;
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let options = Options {
        adpcm_align: SECTOR,
        ..Options::default()
    };
    let mut report = format!("== {small} 2-bit ADPCM sample(s) rewritten as 4-bit VADPCM for the cook\n");
    // The resident effects are uploaded first, from SPU RAM 0x1010, each sample followed by its parking block
    // (`game/src/sfx.rs`); the music banks start after them.
    let (effects, trimmed, enemy_first, kept, kokiri, silent) = cook_effect_set(&data)?;
    if std::env::var_os("OOT_AREA_SOUNDS_REPORT").is_some() {
        for (n, psau) in effects.samples.iter().enumerate() {
            let users: Vec<String> = effects.effects.iter().filter(|(_, v)| v.iter().any(|v| v.source == n)).map(|(id, _)| format!("{id:#06x}")).collect();
            eprintln!("  resident sample {n}: {} B {}", psau.len() - 32, users.join(" "));
        }
    }
    let resident_end = 0x1010 + effects.samples.iter().map(|p| (p.len() - 32 + 16) as u32).sum::<u32>();
    // Below the enemies Gohma's lair does not keep: where its bank starts. The ones it keeps it plays where they are.
    // Every resident sample with its SPU RAM address: an area's sound equal to one its bank does not load over plays it there
    // ([`area_sounds`] `shared`).
    let mut resident = Vec::new();
    let mut at = 0x1010u32;
    for psau in &effects.samples {
        resident.push((psau.as_slice(), at));
        at += (psau.len() - 32 + 16) as u32;
    }
    let core_end = resident.get(enemy_first + kept).map_or(at, |r| r.1);
    let shared = &resident[enemy_first..enemy_first + kept];
    report.push_str(&format!(
        "== Gohma's lair keeps {kept} resident enemy sample(s), {} B of SPU-ADPCM with parking blocks; its bank starts at {core_end:#x}\n",
        shared.iter().map(|(p, _)| p.len() - 32 + 16).sum::<usize>()
    ));
    // Kokiri Forest keeps the footsteps the lair loads over and its Deku Babas' samples after those, and loads its bank over
    // the rest.
    let silent_end = core_end
        + effects.samples[enemy_first + kept..enemy_first + kept + silent].iter().map(|p| (p.len() - 32 + 16) as u32).sum::<u32>();
    let forest_end = core_end
        + effects.samples[enemy_first + kept..enemy_first + kept + kokiri].iter().map(|p| (p.len() - 32 + 16) as u32).sum::<u32>();
    report.push_str(&format!(
        "== Gohma's lair also loads over {silent} resident footstep sample(s) it never plays, {} B ({core_end:#x}..{silent_end:#x})\n\
         == Kokiri Forest keeps those and {} more resident enemy sample(s) (its Deku Babas'); its bank starts at {forest_end:#x}\n",
        silent_end - core_end,
        kokiri - silent
    ));
    // The resident ADPCM as SPU RAM holds it (each sample and its parking block) from the first sample Gohma's lair overwrites
    // (the footsteps it never plays, then the enemies'): read back where an area's bank went over them (`game/src/music.rs`
    // restore_enemies).
    let mut enemy_adpcm = Vec::new();
    for psau in &effects.samples[enemy_first + kept..] {
        enemy_adpcm.extend_from_slice(&psau[32..]);
        enemy_adpcm.extend_from_slice(&psx_sfx::PARKING_TAIL);
    }
    let path = out.join("sfx_enemies.adpcm");
    std::fs::write(&path, &enemy_adpcm).map_err(|e| format!("{}: {e}", path.display()))?;
    // Its tail from the first sample Kokiri Forest's bank overwrites: all the Deku Tree reads back after the forest (the lair's
    // read-back is the whole file).
    let forest_from = (forest_end - core_end) as usize;
    let path = out.join("sfx_enemies_forest.adpcm");
    std::fs::write(&path, &enemy_adpcm[forest_from..]).map_err(|e| format!("{}: {e}", path.display()))?;
    report.push_str(&format!(
        "== The read-back after the lair: {} B; after Kokiri Forest: {} B (from {forest_end:#x})\n",
        enemy_adpcm.len(),
        enemy_adpcm.len() - forest_from
    ));
    for area in AREAS {
        let ids = area
            .songs
            .iter()
            .map(|(_, seq)| resolve_seq(seq).ok_or_else(|| format!("no sequence named {seq}")))
            .collect::<Result<Vec<_>, _>>()?;
        let set = cook_songs(&data, &ids, &options).map_err(|e| e.to_string())?;
        let bank_path = out.join(format!("area_{}.psqb", area.name));
        // An area's fanfares follow its bank in the same disc chunk, on the sector after the ADPCM, so reading the bank
        // reads them (a chunk of their own costs a seek in a load whose timing the journeys pin).
        let mut bank = set.bank.clone();
        let mut tree_patches = Vec::new();
        let mut chest_patches = Vec::new();
        let tail_set = if area.name == "lair" { "clear" } else { TAIL_SET };
        let tail = if area.cut_sets.iter().any(|&(file, _)| file == tail_set) {
            let (mut tail, full) = ocarina_tail(&data, &ids, &options, &set, &mut bank, None)?;
            // BossGoma_Defeated holds the player through warp creation. The clear
            // set loads there (or on entering a cleared lair), before the first
            // heart offer. Defer only four sectors of HEART_GET-exclusive data
            // so neither boss song ever references a replaced sample. The split
            // can be inside a sample: playback sees its contiguous SPU image.
            if area.name == "lair" {
                let keep = tail.len().checked_sub(4 * SECTOR).ok_or("short heart-only tail")?;
                bank.extend(tail.drain(..keep));
                let len = bank.len() - adpcm_off(&bank);
                bank[36..40].copy_from_slice(&(len as u32).to_le_bytes());
            }
            let path = out.join(format!("area_{}_full.psqb", area.name));
            std::fs::write(&path, &full).map_err(|e| format!("{}: {e}", path.display()))?;
            report.push_str(&format!("== {} bank: {} B of samples only its last song plays, left out of it for the '{tail_set}' set\n", area.name, tail.len()));
            tail
        } else if area.name == "deku" {
            // Samples of the big chests' fanfare leave their place after the music to the room sets without a big chest: they come after the
            // shared sounds (their entries in the bank's table say so), with the sets of [`TREE_CHEST_SETS`].
            let (mut tail, mut full) = ocarina_tail(&data, &ids, &options, &set, &mut bank, Some(CHEST_LEAD_MIN))?;
            let ((mut patch, _), _) = room_set(&data, &[0x2831])?;
            let ((call, _), _) = room_set(&data, &[0x6843])?;
            patch.samples.extend(call.samples);
            let ((wall, _), _) = room_set(&data, &[0x083E, 0x6824])?;
            if wall.samples.len() != 3 {
                return Err("recheck wall impact layers".into());
            }
            // Its first recording is already the resident stone door impact.
            patch.samples.extend(wall.samples.into_iter().skip(1).rev());
            // Use the exact waves and release tails a room would carry.
            let ids = [TREE_IDS.split_at(TREE_SHARED_COUNT).0, &[0x083F, 0x0831]].concat();
            let ((room, _), _) = room_set(&data, &ids)?;
            for (id, len) in [(0x0820, 3408), (0x083F, 1712), (0x0831, 6768)] {
                let (_, layers) = room.effects.iter().find(|e| e.0 == id).ok_or("missing Tree cue")?;
                let wave = layers.iter().map(|v| &room.samples[v.source])
                    .find(|p| p.len() == 32 + len).ok_or_else(|| format!("Tree {id:#06x} lost {len}-byte layer"))?;
                patch.samples.push(wave.clone());
            }
            let offsets = place_tree_effects(&mut full, &set.songs, &patch.samples)?;
            let cut = bank.len() - adpcm_off(&bank);
            if full.len() != bank.len() + tail.len() {
                return Err("unexpected Tree fanfare layout".into());
            }
            tail.copy_from_slice(&full[bank.len()..]);
            for (sample, at) in patch.samples.into_iter().zip(offsets) {
                if at >= cut {
                    chest_patches.push((sample, at + crate::sfx_limits::TREE_SHARED));
                } else {
                    tree_patches.push((sample, at));
                }
            }
            if chest_patches.len() != 2 {
                return Err("expected two wall recordings inside the chest samples".into());
            }
            let n = bank.len();
            bank[40..].copy_from_slice(&full[40..n]);
            let path = out.join("area_deku_full.psqb");
            std::fs::write(&path, &full).map_err(|e| format!("{}: {e}", path.display()))?;
            let (table, end) = (u32::from_le_bytes([bank[24], bank[25], bank[26], bank[27]]) as usize, u32::from_le_bytes([bank[36], bank[37], bank[38], bank[39]]));
            let count = usize::from(u16::from_le_bytes([bank[14], bank[15]]));
            for entry in (0..count).map(|i| table + 16 * i) {
                let at = u32::from_le_bytes([bank[entry], bank[entry + 1], bank[entry + 2], bank[entry + 3]]);
                if at >= end {
                    bank[entry..entry + 4].copy_from_slice(&(at + crate::sfx_limits::TREE_SHARED as u32).to_le_bytes());
                }
            }
            report.push_str(&format!("== deku bank: {} B of the chest fanfare's samples go after the shared sounds\n", tail.len()));
            tail
        } else {
            Vec::new()
        };
        let adpcm_len = u32::from_le_bytes([bank[36], bank[37], bank[38], bank[39]]) as usize;
        let pack = fanfare_pack(area, &set.songs)?;
        // Gohma's lair and Kokiri Forest load over resident enemy sounds (`ENEMY_IDS`) they do not play, and so does the
        // nightmare, where the forest's bank does (whichever comes next reads back what it needs, as after the forest); every
        // other area after them.
        let resident_end = match area.name {
            "lair" => core_end,
            "forest" | "intro" | "field" => forest_end,
            _ => resident_end,
        };
        // Where the fanfares start in the fanfare sector: FANFARE_AT, or after longer sound tables (the table's byte 11 says it,
        // in 16-byte units; `music.rs` fanfare_song). A sector without tables (no sounds, or theirs apart) has them from its start.
        // The forest's and the Field's tables sit in the bank's own last table sector, after its envelope table ([`bank_pad`]): their
        // fanfare sector holds the fanfares alone, and so does the play sounds' cutscene set's last sector.
        let in_pad = area.name == "forest";
        let mut fan_at = if area.sounds.is_empty() || area.sounds_apart || in_pad { 0 } else { FANFARE_AT };
        if pack.is_some() || !area.sounds.is_empty() {
            bank.resize(bank.len().div_ceil(SECTOR) * SECTOR, 0);
            // The sector the game keeps while the bank is loaded: the area's own sound tables when they are few (OSFX,
            // `sfx::extend`; the forest's), then the fanfares at FANFARE_AT. An area with more sounds has their tables on the
            // next sector.
            let mut sector = Vec::new();
            let mut apart = Vec::new();
            let mut adpcm = Vec::new();
            // The Deku Tree's shared samples' ADPCM, and they and the resident ones with their SPU RAM addresses.
            let mut tree_shared: Vec<u8> = Vec::new();
            let mut tree_keep: Vec<(Vec<u8>, u32)> = Vec::new();
            if !area.sounds.is_empty() {
                // The Field carries the forest's play sounds: cooked as the forest's.
                let plays_forest = matches!(area.name, "forest" | "field");
                // Their ADPCM goes on the sectors after the tables, and to SPU RAM after the music's. A song that reached
                // into the fanfare sector would overwrite what is there (`music.rs` start_track).
                let keep = below(&resident, resident_end);
                let keep = keep.as_slice();
                let (mut table, mut ext_adpcm, trimmed) = if area.name == "deku" {
                    // The shared samples, then the first rooms' own with the fanfare's before them.
                    let shared_ids = [area.sounds.split_at(TREE_SHARED_COUNT).0, &[0x1802]].concat();
                    let ((shared, _), _) = room_set(&data, &shared_ids)?;
                    // Metal impacts use longer versions of two existing waveforms.
                    // Put their shorter versions in the per-room payload too so
                    // each room can carry exactly one copy at the needed length.
                    let ((metal, _), _) = room_set(&data, &[0x1808])?;
                    let base = ((resident_end + 7) & !7) as usize + adpcm_len;
                    tree_keep = below(&resident, resident_end).into_iter().map(|(p, at)| (p.to_vec(), at)).collect();
                    for (sample, at) in tree_patches.drain(..) {
                        tree_keep.push((sample, (((resident_end + 7) & !7) as usize + at) as u32));
                    }
                    for psau in &shared.samples {
                        if metal.samples.iter().any(|p| same_sample(p, psau)) { continue; }
                        if !keep.iter().any(|(r, _)| r.len() >= psau.len() && same_sample(r, psau)) {
                            tree_keep.push((psau.clone(), (base + tree_shared.len()) as u32));
                            tree_shared.extend_from_slice(&psau[32..]);
                            tree_shared.extend_from_slice(&psx_sfx::PARKING_TAIL);
                        }
                    }
                    // The climb scrape shares its prefix with the Slingshot.
                    // Keep the original 1,472-byte cut and parking block first.
                    tree_keep.sort_by_key(|(_, at)| *at == 0x50e60);
                    if tree_shared.len() != crate::sfx_limits::TREE_SHARED {
                        return Err(format!("the Deku Tree's shared samples take {} B, game/src/sfx_limits.rs TREE_SHARED says {}", tree_shared.len(), crate::sfx_limits::TREE_SHARED));
                    }
                    let keep: Vec<_> = tree_keep.iter().map(|(p, at)| (p.as_slice(), *at)).collect();
                    let (mut table, mut adpcm, trimmed) = room_sounds(&data, area.sounds, &keep, false)?;
                    insert_lead(&mut table, &mut adpcm, 0, &[tree_shared.as_slice(), &tail].concat());
                    (table, adpcm, trimmed)
                } else if area.name == "forest" {
                    forest_sounds(pack.as_deref().ok_or("missing chest fanfare")?, &data, &ids, &options, &set, &bank, (resident_end + 7) & !7, keep, out)?
                } else {
                    area_sounds(&data, area.sounds, plays_forest, !plays_forest, keep)?
                };
                if !area.sounds_apart && !in_pad && table.len() > FANFARE_AT {
                    fan_at = table.len().div_ceil(16) * 16;
                    table[11] = u8::try_from(fan_at / 16).map_err(|e| e.to_string())?;
                }
                let room = if area.sounds_apart { SECTOR } else if in_pad { adpcm_off(&bank) - bank_pad(&bank) } else { SECTOR - pack.as_ref().map_or(0, Vec::len) };
                if table.len() > room || set.songs.iter().any(|song| song.len() > 2 * SECTOR) {
                    return Err(format!("area {}: the sound tables ({} B, room {room} B) or a song do not fit their places", area.name, table.len()));
                }
                // The tables apart sit in the bank-table buffer's second sector (`music.rs` load_bank).
                if area.sounds_apart && adpcm_off(&bank) != SECTOR {
                    return Err(format!("area {}: the bank's own tables take more than a sector", area.name));
                }
                let ext_base = ((resident_end + 7) & !7) as usize + adpcm_len;
                let end = ext_base + ext_adpcm.len();
                report.push_str(&format!(
                    "== {} sounds (OSFX, {}): {} effects, {} B of SPU-ADPCM with parking blocks ({trimmed} unheard bytes cut), tables {} B; music SPU RAM {:#x}..{ext_base:#x}, sounds ..{end:#x}, {} B to spare\n",
                    area.name, if area.sounds_apart { "a sector of their own" } else if in_pad { "after the bank's tables" } else { "before the fanfares" }, table[7],
                    ext_adpcm.len(), table.len(), (resident_end + 7) & !7, 0x7_FFF0i64 - end as i64
                ));
                if end > 0x7_FFF0 {
                    return Err(format!("{report}area {}: its sounds do not fit beside its music bank", area.name));
                }
                if area.sounds_apart {
                    check_osfx(&table).map_err(|e| format!("area {}: {e}", area.name))?;
                    apart = table;
                    apart.resize(SECTOR, 0);
                } else if in_pad {
                    check_osfx(&table).map_err(|e| format!("area {}: {e}", area.name))?;
                    let at = bank_pad(&bank);
                    bank[at..at + table.len()].copy_from_slice(&table);
                    // The header's spare half-word at 18 says where (`music.rs` load_bank).
                    if bank[18..20] != [0, 0] {
                        return Err(format!("area {}: the bank header's half-word at 18 is in use", area.name));
                    }
                    bank[18..20].copy_from_slice(&u16::try_from(at).map_err(|e| e.to_string())?.to_le_bytes());
                } else {
                    sector.extend_from_slice(&table);
                }
                adpcm = ext_adpcm;
            }
            sector.resize(fan_at, 0);
            if let Some(pack) = &pack {
                sector.extend_from_slice(pack);
            }
            if sector.len() > SECTOR {
                return Err(format!("area {}: the sound tables and the fanfares take {} B of a sector", area.name, sector.len()));
            }
            sector.resize(SECTOR, 0);
            for &(file, ids) in area.cut_sets {
                // A cutscene's sounds (or a phase's: the lair's after its boss), over the play sounds' SPU RAM: their ADPCM (whole
                // sectors), then their table sector last, which the game streams through the pack slot (`music.rs` load_cut). A
                // forest cutscene plays no fanfare; an area whose fanfare sector held only fanfares (the lair's: its tables are apart)
                // gets them back after the set's tables, as the forest's play sector has them.
                let ext_base = ((resident_end + 7) & !7) as usize + adpcm_len;
                // The creation story's set has no cartridge cook to match: its sounds may gain the sound-list voices the plain cook misses.
                let (mut table, mut cut_adpcm, trimmed) = area_sounds(&data, ids, area.name == "forest" && !matches!(file, "creation" | "gods" | "triforce" | "aurora" | "valley"), true, &below(&resident, resident_end))?;
                // The bank's tail goes first in its set: the set's own samples (not the resident ones, bit 31) move up past it.
                let lead: &[u8] = if file == tail_set { &tail } else { &[] };
                if !lead.is_empty() {
                    insert_lead(&mut table, &mut cut_adpcm, 0, lead);
                }
                let end = ext_base + cut_adpcm.len();
                report.push_str(&format!(
                    "== {} cutscene sounds '{file}' (OSFX, a chunk of their own): {} effects, {} B of SPU-ADPCM with parking blocks ({trimmed} unheard bytes cut), tables {} B; sounds {ext_base:#x}..{end:#x}, {} B to spare\n",
                    area.name, table[7], cut_adpcm.len(), table.len(), 0x7_FFF0i64 - end as i64
                ));
                if table.len() > SECTOR || end > 0x7_FFF0 {
                    return Err(format!("{report}area {}: its cutscene sounds '{file}' do not fit their places", area.name));
                }
                let mut cut = cut_adpcm;
                cut.resize(cut.len().div_ceil(SECTOR) * SECTOR, 0);
                if let (true, Some(pack)) = (area.sounds_apart, &pack) {
                    let at = table.len().max(FANFARE_AT).div_ceil(16) * 16;
                    if at > FANFARE_AT {
                        table[11] = u8::try_from(at / 16).map_err(|e| e.to_string())?;
                    }
                    table.resize(at, 0);
                    table.extend_from_slice(pack);
                    if table.len() > SECTOR {
                        return Err(format!("area {}: the '{file}' tables ({at} B) and the fanfares do not fit a sector", area.name));
                    }
                }
                table.resize(SECTOR, 0);
                cut.extend_from_slice(&table);
                let path = out.join(format!("{}_{file}.osfx", area.name));
                std::fs::write(&path, &cut).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            if area.name == "deku" {
                // The rooms' sets: the samples after the shared ones, then the fanfares' sector tagged FANF in its last 4 bytes, then
                // the tables, one sector or two (version 2): the game reads a set through the song buffer's last sector, keeps the fanfares
                // in the bank-table buffer's second sector and the tables in the song buffer's last two (`music.rs` load_cut). A song
                // there has the first sector only.
                if let Some(song) = set.songs.iter().find(|song| song.len() > SECTOR) {
                    return Err(format!("a Deku Tree song of {} B: the room sets leave songs {SECTOR} B", song.len()));
                }
                if sector[..4] == *b"OSFX" || sector[SECTOR - 4..].iter().any(|&b| b != 0) {
                    return Err("the Deku Tree's fanfare sector holds tables, or has no room for its FANF tag".into());
                }
                let mut fanf = sector.clone();
                fanf[SECTOR - 4..].copy_from_slice(b"FANF");
                let base = ((resident_end + 7) & !7) as usize + adpcm_len;
                let shared_len = tree_shared.len();
                let music_base = (resident_end + 7) & !7;
                for (n, &(file, own)) in TREE_ROOM_SETS.iter().enumerate() {
                    // The first set is the bank's own sounds again with the shield cues, in two sectors as the others: the game reads it
                    // after the bank (`music.rs` load_bank), whose own one-sector tables have no room for them. Its room has a big chest.
                    // Only three room sets own the torch loop. Each brings it
                    // back in the same read as the room samples. In the lobby,
                    // replace it with the long cry, hang and slip instead.
                    let mut torch = if n == 0 || own.contains(&0x2831) {
                        let original = &bank[74 * SECTOR..88 * SECTOR];
                        let wave = tree_keep.iter().find(|(_, at)| *at == 0x56e80).ok_or("Tree torch moved")?;
                        if !original[512..].starts_with(&wave.0[32..]) {
                            return Err("Tree torch restore origin changed".into());
                        }
                        original.to_vec()
                    } else { Vec::new() };
                    let (mut table, set_adpcm) = {
                        // The lobby and water rooms also play the death puff on spider kills.
                        let puff = if matches!(file, "rooms" | "water") { &[0x3878][..] } else { &[] };
                        let chest = n == 0 || TREE_CHEST_SETS.contains(&file);
                        let mut keep: Vec<_> = tree_keep.iter().map(|(p, at)| (p.as_slice(), *at)).collect();
                        if chest {
                            keep.extend(chest_patches.iter().map(|(p, at)| (p.as_slice(), music_base + *at as u32)));
                        }
                        let call: &[u16] = match file {
                            "rooms" => &[0x6843, 0x083E, 0x6824, 0x683A, 0x6827, 0x6828, 0x6823, 0x0830, 0x0831],
                            "water" | "rise" | "lift" => &[0x6843, 0x083E, 0x6824],
                            "nest" => &[0x6843, 0x083E],
                            _ => &[],
                        };
                        // NA_SE_IT_SWORD_STRIKE (CollisionCheck_SwordHitAudio) where the set has the room for it.
                        let strike = if matches!(file, "water" | "pool" | "scrub" | "nest") { &[0x1811][..] } else { &[] };
                        let ids = [TREE_IDS.split_at(TREE_SHARED_COUNT).0, own, puff, call, strike, &[0x083F], TREE_GUARD, SWORD_IDS, NAVI_MOTION].concat();
                        let ((effects, _), curves) = room_set(&data, &ids)?;
                        if n == 0 {
                            let mut air = vec![0; 5936];
                            for (ids, dst, base) in [
                                (&[0x6827][..], &mut air[..], 17 * SECTOR),
                                (&[0x6828, 0x6823, 0x0830][..], &mut torch[512..512 + 26_928], 150_016),
                            ] {
                                let mut at = 0;
                                for id in ids {
                                    let (_, layers) = effects.effects.iter().find(|e| e.0 == *id).ok_or("missing Tree air cue")?;
                                    for v in layers {
                                        let wave = effects.samples[v.source].as_slice();
                                        keep.push((wave, music_base + (base + at) as u32));
                                        for bytes in [&wave[32..], &psx_sfx::PARKING_TAIL[..]] {
                                            let end = at + bytes.len();
                                            dst.get_mut(at..end).ok_or("Tree air loan full")?.copy_from_slice(bytes);
                                            at = end;
                                        }
                                        eprintln!("Tree air {id:#06x} at {base}, size {at} of {}", dst.len());
                                    }
                                }
                            }
                            if adpcm_off(&bank) != SECTOR || music_base != 0x32480 {
                                return Err("Tree sample origin changed".into());
                            }
                            // Keep both halves with the Map kit. No seeks during the chest.
                            air.extend_from_slice(&bank[18 * SECTOR..18 * SECTOR + 5936]);
                            std::fs::write(out.join("deku_air.adpcm"), &air).map_err(|e| e.to_string())?;
                        }
                        let (mut table, mut set_adpcm) = osfx(&effects, &keep, &curves, true)?;
                        if chest {
                            insert_lead(&mut table, &mut set_adpcm, 0, &tail);
                        }
                        insert_lead(&mut table, &mut Vec::new(), 0, &vec![0; shared_len]);
                        (table, set_adpcm)
                    };
                    let end = base + shared_len + set_adpcm.len();
                    let points = usize::from(table[9]) | if table[4] == 2 { usize::from(table[11]) << 8 } else { 0 };
                    report.push_str(&format!(
                        "== deku room sounds '{file}': {} effects, {} B of SPU-ADPCM after the shared {shared_len} B, OSFX v{} tables {} B with {points} pitch and level points, {} B to spare\n",
                        table[7], set_adpcm.len(), table[4], table.len(), 0x7_FFF0i64 - end as i64
                    ));
                    if table.len() > 2 * SECTOR || end > 0x7_FFF0 {
                        return Err(format!("{report}the Deku Tree's room sounds '{file}' do not fit their places"));
                    }
                    check_osfx(&table).map_err(|e| format!("the Deku Tree's room sounds '{file}': {e}"))?;
                    table.resize(table.len().div_ceil(SECTOR) * SECTOR, 0);
                    let mut set = set_adpcm;
                    set.resize(set.len().div_ceil(SECTOR) * SECTOR, 0);
                    set.extend_from_slice(&fanf);
                    set.extend_from_slice(&table);
                    set.splice(..0, torch);
                    let path = out.join(format!("deku_{file}.osfx"));
                    std::fs::write(&path, &set).map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
            if !area.cut_sets.is_empty() && !area.sounds_apart {
                // The play sounds again as a cutscene set (whole sectors of ADPCM, the table sector last), which the game reads over one
                // (`music.rs` load_cut with CUT_OFF).
                let mut live = adpcm.clone();
                live.resize(live.len().div_ceil(SECTOR) * SECTOR, 0);
                live.extend_from_slice(&sector);
                let path = out.join(format!("{}_play_live.osfx", area.name));
                std::fs::write(&path, &live).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            bank.extend_from_slice(&sector);
            bank.extend_from_slice(&apart);
            if area.name == "field" && bank.len() != crate::sfx_limits::FIELD_PLAY_SECTOR * SECTOR {
                return Err("Field free-play restore origin changed".into());
            }
            bank.extend_from_slice(&adpcm);
        } else {
            report.push_str(&format!(
                "== {} music SPU RAM {:#x}..{:#x}, {} B to spare\n",
                area.name, (resident_end + 7) & !7, ((resident_end + 7) & !7) as usize + adpcm_len,
                0x7_FFF0i64 - (((resident_end + 7) & !7) as usize + adpcm_len) as i64
            ));
        }
        if area.name == "intro" {
            // The nightmare's own sounds (rain, thunder, the cut stings, the horses) travel with its fanfare's bank:
            // their tables on the sector after the ADPCM, then their ADPCM (`game/src/music.rs` load_bank).
            let rom = crate::rom::Rom::load(rom_path, segments)?;
            let (blob, sfx_report) = crate::nightmare_sfx::cook(&data, &rom, resident_end, adpcm_len)?;
            bank.resize(bank.len().div_ceil(SECTOR) * SECTOR, 0);
            bank.extend_from_slice(&blob);
            report.push_str(&sfx_report);
        }
        std::fs::write(&bank_path, &bank).map_err(|e| format!("{}: {e}", bank_path.display()))?;
        for ((file, _), song) in area.songs.iter().zip(&set.songs) {
            let path = out.join(format!("song_{file}.psq"));
            std::fs::write(&path, song).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        if area.name == "field" {
            // The day parts as one pack: a u16 count, a u16 length per part, then the parts, each from a word boundary.
            let parts = &set.songs[1..1 + area.songs[1..].iter().take_while(|(name, _)| name.starts_with("field_day_")).count()];
            if parts.len() != 11 || area.songs.last() != Some(&("owl", "OWL")) {
                return Err("Field needs eleven day parts followed by the owl fanfare".into());
            }
            let mut pak = Vec::new();
            pak.extend_from_slice(&u16::try_from(parts.len()).map_err(|e| e.to_string())?.to_le_bytes());
            for part in parts {
                pak.extend_from_slice(&u16::try_from(part.len()).map_err(|e| e.to_string())?.to_le_bytes());
            }
            for part in parts {
                pak.resize(pak.len().div_ceil(4) * 4, 0);
                pak.extend_from_slice(part);
            }
            let path = out.join("field_day.pak");
            std::fs::write(&path, &pak).map_err(|e| format!("{}: {e}", path.display()))?;
            report.push_str(&format!("== field day parts: {} parts, {} B\n", parts.len(), pak.len()));
        }

        report.push_str(&format!("== area {}\n{}\n", area.name, set.report));
    }
    report.push_str(&format!(
        "== sound effects: {} effects over {} samples, {} bytes of SPU-ADPCM ({trimmed} unheard bytes cut); resident SPU RAM 0x1010..{resident_end:#x}\n",
        effects.effects.len(),
        effects.samples.len(),
        effects.samples.iter().map(Vec::len).sum::<usize>()
    ));
    for (id, voices) in &effects.effects {
        report.push_str(&format!("  {id:#06x}: {} voice(s)\n", voices.len()));
    }
    crate::script_notes::check(&data, &effects, "resident set", &[])?;
    let path = out.join("sfx.osfb");
    std::fs::write(&path, osfb(&effects, enemy_first, kept, kokiri)?).map_err(|e| format!("{}: {e}", path.display()))?;
    let path = out.join("audio-report.txt");
    std::fs::write(&path, report).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

/// Seconds of each song the gate renders.
const GATE_SECONDS: f64 = 60.0;
/// The voices the game gives the music (`game/src/music.rs`: SPU voices 4 to 17).
const GATE_VOICES: usize = 14;
const GATE_FIRST_VOICE: u32 = 4;
/// The songs the gate renders: `(song file, area file)`, as `--audio` wrote them.
const GATE_SONGS: &[(&str, &str)] =
    &[
        ("kokiri", "forest"),
        ("link_house", "forest"),
        ("deku_tree_cs", "forest"),
        ("navi_opening", "forest"),
        ("spiritual_stone", "forest"),
        ("oca_fairy_get", "forest"),
        ("shop", "shop"),
        ("deku_tree", "deku"),
        ("chest_open_forest", "forest"),
        ("item_get_forest", "forest"),
        ("item_get_deku", "deku"),
        ("boss", "lair"),
        ("boss_clear", "lair"),
        ("heart_get", "lair"),
        ("title", "title"),
        ("file_select", "fileselect"),
        ("opening_ganon", "intro"),
        ("game_over", "gameover"),
    ];

/// Render each cooked song through the host model of the sequencer and the SPU for
/// [`GATE_SECONDS`] and compare, with `hashes`, two FNV-1a hashes per song: the one over every call
/// the sequencer makes to the hardware (what would be written to the SPU, in order) and the one over
/// the PCM it mixes. A change to the cartridge reader, the cook, the engine or the voice assignment
/// shows up here; the audio itself is never committed. With `update` the file is rewritten.
pub fn render_gate(dir: &Path, hashes: &Path, update: bool) -> Result<(), String> {
    use psx_seq::format::Bank;
    use psx_seq::Sequencer;
    use psx_seq_cook::render::{fnv1a, render, Renderer, FNV_OFFSET};

    let mut now = String::new();
    for &(song_name, area) in GATE_SONGS {
        let read = |name: String| std::fs::read(dir.join(&name)).map_err(|e| format!("{name}: {e}"));
        // A bank whose tail travels apart (the forest's, [`ocarina_tail`]) renders whole.
        let bank_bytes = read(format!("area_{area}_full.psqb")).or_else(|_| read(format!("area_{area}.psqb")))?;
        let mut song = read(format!("song_{song_name}.psq"))?;
        let bank = Bank::parse(&bank_bytes).map_err(|e| format!("area_{area}.psqb: {e:?}"))?;
        let mut renderer = Renderer::new(&bank, 0x1010);
        let mask = ((1u32 << GATE_VOICES) - 1) << GATE_FIRST_VOICE;
        let mut seq: Sequencer<'_, 1, GATE_VOICES> = Sequencer::new(mask);
        seq.set_bank(bank, 0x1010);
        seq.start(0, &mut song).map_err(|e| format!("song_{song_name}.psq: {e:?}"))?;
        let trace = render(&mut seq, &mut renderer, GATE_SECONDS, |_, _, _| {});
        let pcm = renderer.out.iter().fold(FNV_OFFSET, |h, s| fnv1a(h, &s.to_le_bytes()));
        now.push_str(&format!(
            "{song_name} area={area} seconds={GATE_SECONDS} voices={GATE_VOICES} peak={} unsupported={} hw_calls_fnv_pcm_fnv={} {:016x} {pcm:016x}\n",
            renderer.peak_voices,
            seq.unsupported_ops(),
            trace.calls,
            trace.event_hash,
        ));
    }
    if update {
        if let Some(parent) = hashes.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(hashes, &now).map_err(|e| format!("{}: {e}", hashes.display()))?;
        print!("{now}");
        return Ok(());
    }
    let before = std::fs::read_to_string(hashes).map_err(|e| format!("{}: {e}", hashes.display()))?;
    if before == now {
        println!("audio-gate: PASS ({} songs, {GATE_SECONDS} s each)", GATE_SONGS.len());
        Ok(())
    } else {
        Err(format!("the render differs from {}:\n--- committed\n{before}--- now\n{now}", hashes.display()))
    }
}

/// FNV-1a over the samples of `wav` (the emulator's `--dump-audio`: 16-bit stereo PCM) in windows of
/// `window_s` seconds, one line each: `window <n> <from>s peak <peak> fnv1a <hash>`. The emulator is
/// deterministic, so a build that plays the same route prints the same lines.
pub fn wav_window_hashes(wav: &Path, window_s: u32, windows: u32) -> Result<String, String> {
    let bytes = std::fs::read(wav).map_err(|e| format!("{}: {e}", wav.display()))?;
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("not a RIFF/WAVE file".into());
    }
    let (mut at, mut rate, mut data) = (12usize, 0u32, None);
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]) as usize;
        let body = at + 8;
        if id == b"fmt " && bytes.len() >= body + 8 {
            rate = u32::from_le_bytes([bytes[body + 4], bytes[body + 5], bytes[body + 6], bytes[body + 7]]);
        } else if id == b"data" {
            data = Some(&bytes[body..(body + len).min(bytes.len())]);
        }
        at = body + len + (len & 1);
    }
    let data = data.ok_or("no data chunk")?;
    if rate == 0 {
        return Err("no fmt chunk".into());
    }
    // Stereo 16-bit: four bytes a frame.
    let window_bytes = rate as usize * window_s as usize * 4;
    let mut out = format!("rate {rate} window {window_s}s\n");
    for n in 0..windows as usize {
        let Some(chunk) = data.get(n * window_bytes..((n + 1) * window_bytes).min(data.len())) else { break };
        if chunk.is_empty() {
            break;
        }
        let hash = chunk.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3));
        let peak = chunk.chunks_exact(2).map(|s| i32::from(i16::from_le_bytes([s[0], s[1]])).abs()).max().unwrap_or(0);
        out.push_str(&format!("window {n} from {}s peak {peak} fnv1a {hash:016x}\n", n as u32 * window_s));
    }
    Ok(out)
}

#[test]
#[ignore = "requires the NTSC 1.2 ROM and segments.csv under OOT_ROOT"]
fn fsel_chimes() {
    let root = std::path::PathBuf::from(std::env::var_os("OOT_ROOT").unwrap());
    let rom = psx_seq_cook::rom::Rom::load(&root.join("rom/baserom.z64"), &root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv")).unwrap();
    let data = AudioData::load(&rom).unwrap();
    let (data, _) = crate::small_adpcm::as_vadpcm(&data).unwrap();
    let original = data.sequence(0).unwrap().to_vec();
    let (table, _, _) = area_sounds(&data, FILE_SELECT_IDS, false, true, &[]).unwrap();
    assert_eq!(data.sequence(0).unwrap(), original);
    assert_eq!(&table[..6], b"OSFX\x01\x00");
    assert!(table.len() <= SECTOR && table[9] > 0);
    let effects = 16 + usize::from(table[6]) * 8;
    let voices = effects + usize::from(table[7]) * 6;
    let points = voices + usize::from(table[8]) * 12;
    let word = |i| u16::from_le_bytes([table[i], table[i + 1]]);
    for (i, expected) in [
        &[3866, 2143, 2143][..],
        &[4870, 2406, 2700],
        &[6501, 2406, 3211, 3604],
        &[3250, 3604, 2700, 3604],
    ].iter().enumerate() {
        let e = effects + 6 * i;
        assert_eq!(word(e), 0x4839 + i as u16);
        assert_eq!(usize::from(table[e + 3]), expected.len());
        let first = voices + usize::from(table[e + 2]) * 12;
        for (k, pitch) in expected.iter().enumerate() {
            let row = first + 12 * k;
            assert_eq!(word(row + 2), *pitch);
            assert_eq!(word(row + 8), if i == 0 { [0, 0, 15][k] } else { [0, 0, 11, 22][k] });
            assert_eq!(table[row] == table[first], k == 0);
        }
        assert!(table[first + 11] > 0);
        if i == 2 {
            let at = points + usize::from(table[first + 10]) * 4;
            let end = at + usize::from(table[first + 11]) * 4;
            assert_eq!(&table[at..at + 4], &[0, 0, 139, 141]);
            assert_eq!(&table[end - 4..end], &[182, 0, 0, 0]);
        }
    }
}
