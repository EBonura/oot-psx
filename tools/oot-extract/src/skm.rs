//! SKM (PS1 Skeletal Mesh) writer.
//!
//! Host-side extractor for Link's hierarchical skeleton + one animation,
//! emitting SKM v5 blobs the runtime `game/src/skeleton.rs` reads zero-copy.
//! Constant material color is cooked into textures; explicit flat SHADE factors
//! share a compact tagged table without enlarging triangles or vertex scratch.
//!
//! What it reads from the ROM (NTSC 1.2):
//!   * [`SKELETON_DMA_FILE`] (bound to N64 segment 6) -- Link's
//!     `FlexSkeletonHeader` (found by [`find_skel_header`], since a new game is
//!     CHILD Link), a table of 21 `LodLimb`s (joint offset, child/sibling
//!     indices, near/far display-list pointers). We walk each limb's *near*
//!     display list to lift its mesh. [`SKEL_HEADER_OFF`] is the adult fast-path.
//!   * `link_animetion` (DMA file, bound to N64 segment 7) -- the giant blob of
//!     per-frame joint angles. Each animation is a contiguous run of N64 frames
//!     at a fixed stride ([`N64_FRAME_STRIDE`] = 134 B: root pos + 21*Vec3s
//!     rotations + a trailing face-texture u16 we drop).
//!   * `gameplay_keep` (segment 4) -- shared textures (hair, tunic patterns)
//!     some limb DLs reference.
//!
//! SKM byte layout (all little-endian, 4-byte aligned) -- see [`write_skm`]:
//! ```text
//!   Header        28 B   magic "SKM\x05", counts, mesh/anim/tex starts, material count, vertex reach, material start
//!   LimbDesc[]    12 B   joint xyz (s16) + child/sibling (u8) + nverts/ntris (u16)
//!   Material[]     4 B   texture-slot word or tagged flat SHADE factor RGB
//!   Mesh data            per limb: Pos[nv*8] Color[nv*4] Uv[nv*2](pad4) Tri[nt*4] Mtx[nv](pad4) Nxy[nv*4]
//!   Anim section         AnimDesc[8 B] * num_anims, then frame data
//!                        (per frame: root xyz(6) + N limb rot xyz(N*6))
//!   Texture section      TexDesc[12 B] * num_tex, then per-tex pixels+CLUT (pad4)
//! ```
//!
//! Mesh extraction uses a self-contained F3DEX2 walker ([`LimbWalker`]) that
//! mirrors the room walker in [`crate::dl`] but is duplicated here because that
//! crate's per-DL walk is private and the project rules forbid editing existing
//! files. It binds the relevant segments, walks each limb's near DL once, and
//! produces one [`Chunk`] per limb (limb DLs never overflow 255 verts). Textures
//! are decoded through the shared [`crate::texture::convert`].
//!
//! Vertex shading + tunic tint (the two things that make Link look like Link):
//!   * **Lighting.** OoT draws the player flex skeleton with `G_LIGHTING` ON
//!     (set once in `Player_DrawImpl`; no limb DL clears it), so every limb
//!     vertex's trailing 4 bytes are an N64 *normal* (s8 x,y,z + alpha), not
//!     RGBA. [`LimbWalker`] seeds its geometry mode with `G_LIGHTING` and bakes a
//!     fixed directional light into a neutral-grey per-vertex shade (see the
//!     `LIGHT_DIR` / `SHADE_*` rig). Reading those bytes as RGBA -- the old
//!     behaviour -- turned Link into rainbow confetti.
//!   * **Env tint.** Intensity (I / IA) textures drawn by a combiner that
//!     references ENVIRONMENT take the current `G_SETENVCOLOR` folded in at
//!     decode time: Link's tunic/hat/sleeves (`Player_DrawImpl` seeds the env
//!     with `sTunicColors`, [`TINT_TUNIC`]) and the Kokiri tunic/boots/hat (the
//!     seg 8/9 `EnKo_SetEnvColor` stubs). CI/RGBA textures and I textures whose
//!     combiner ignores ENV (Link's white shorts) stay untinted. RDP state
//!     persists across limbs in the engine's DFS draw order.
//!   * **Equipment.** [`LinkEquip`] swaps the hand / sheath limb DLs the way
//!     `Player_OverrideLimbDrawGameplayDefault` does per save state.
//!   * **Reference render.** [`SkmBuild`] keeps normals + RDP-truth textures so
//!     `preview.rs` can draw the model on the host (`--skm-preview`).

use std::collections::HashMap;

use crate::model::{Chunk, Ps1Texture, Rgba, Tri, Uv, Vtx};
use crate::material::{Color as MaterialColor, DrawSetup, SamplerKey, State as MaterialState};
use crate::n64::{be_s16, be_u16, be_u32, s8};
use crate::rom::{Rom, Segments};
use crate::texture::{
    convert_tinted, decode_rgba, Rgba8, TexInfo, FMT_CI, FMT_I, FMT_RGBA,
};

// ── Configuration (NTSC 1.2), mirrored from extract_skeleton.py ──────────────

/// `FlexSkeletonHeader` file offset inside `object_link_boy` (segment 6).
const SKEL_HEADER_OFF: usize = 0x0003_77F4;
/// Adult Link's LOD skeleton limb count.
const NUM_LIMBS: usize = 21;

/// N64 per-frame stride in `link_animetion`: (root pos + 21 limb rots) * 3 s16
/// = 132 bytes, plus a trailing face-texture index u16 we discard.
const N64_FRAME_STRIDE: usize = 134;

/// `MODEL_SCALE` is 1: extraction keeps full int16 model-space precision. The
/// PS1 renderer applies the 1/100 actor scale at runtime via GTE translation,
/// avoiding catastrophic quantisation of small limb-local vertex coords.
const MODEL_SCALE: i32 = 1;

/// RDP tile shift acts on signed S10.5 coordinates before clamp and wrapping.
fn shift_coordinate(coordinate: i32, shift: u8) -> i32 {
    match shift {
        0 => coordinate,
        1..=10 => coordinate >> shift,
        11..=15 => coordinate << (16 - shift),
        _ => unreachable!("tile shifts have four bits"),
    }
}

#[test]
fn tile_shift_preserves_signed_coordinates_and_zero_identity() {
    for coordinate in [i16::MIN as i32, -1025, -32, -1, 0, 1, 32, 1025, i16::MAX as i32] {
        assert_eq!(shift_coordinate(coordinate, 0), coordinate);
        for shift in 1..=10 { assert_eq!(shift_coordinate(coordinate, shift), coordinate >> shift); }
        for shift in 11..=15 { assert_eq!(shift_coordinate(coordinate, shift), coordinate * (1 << (16 - shift))); }
    }
    assert_eq!(shift_coordinate(32 * 16, 2) >> 5, 4);
    assert_eq!(shift_coordinate(-33, 1) >> 5, -1);
}

/// One selectable animation: decomp name (informational), frame count, byte
/// offset of frame 0 inside `link_animetion`, loop flag. Offsets are NTSC 1.2.
#[derive(Clone, Copy)]
pub struct AnimSpec {
    pub name: &'static str,
    pub frame_count: u16,
    offset: usize,
    loop_: bool,
}

/// Link's equipment state, i.e. which limb display lists the gameplay draw
/// path substitutes for the skeleton table's defaults
/// (`Player_OverrideLimbDrawGameplayDefault`, z_player_lib.c). The skeleton's
/// own limb table always points the sheath limb at the "sword in sheath" DL and
/// the hands at the open hands; OoT replaces them per equipment every frame, so
/// the extractor must pick the variant the game state it renders would show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinkEquip {
    /// The skeleton table's own limb DLs, untouched (whatever the object ships).
    Table,
    /// Child Link on a fresh save: no sword on B, no shield. `sheathType` is
    /// `PLAYER_MODELTYPE_SHEATH_18`, so the sheath limb takes
    /// `D_80125D28[(PLAYER_SHIELD_MAX + PLAYER_SHIELD_NONE) * 4 + child]` = NULL,
    /// and both hands are the open `gLinkChild{Left,Right}HandNearDL`
    /// (`PLAYER_MODELTYPE_LH_OPEN` / `RH_OPEN` of `PLAYER_MODELGROUP_DEFAULT`).
    ChildNewGame,
    /// Child Link with the Kokiri Sword on B and no shield:
    /// `D_80125D28[PLAYER_SHIELD_NONE * 4 + child]` = `gLinkChildSwordAndSheathNearDL`.
    ChildKokiriSword,
    /// Child Link with the Kokiri Sword + Deku Shield:
    /// `gLinkChildDekuShieldSwordAndSheathNearDL`.
    ChildKokiriSwordDekuShield,
    /// Adult Link as the title-screen rider: Master Sword sheathed + Hylian
    /// Shield on the back (`D_80125D28[PLAYER_SHIELD_HYLIAN * 4 + adult]` =
    /// `gLinkAdultHylianShieldSwordAndSheathNearDL`), hands closed on the reins
    /// (`gLinkAdult{Left,Right}HandClosedNearDL`).
    AdultTitle,
}

impl LinkEquip {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "table" => Self::Table,
            "newgame" | "child-newgame" => Self::ChildNewGame,
            "kokiri" | "child-kokiri" => Self::ChildKokiriSword,
            "kokiri-deku" | "child-kokiri-deku" => Self::ChildKokiriSwordDekuShield,
            "title-adult" | "adult-title" => Self::AdultTitle,
            _ => return None,
        })
    }
}

/// 0-based skeleton-table indices of the limbs the gameplay override rewrites
/// (`PLAYER_LIMB_*` minus one, since `PLAYER_LIMB_NONE` = 0 is not in the table).
const LIMB_L_HAND: usize = 15; // PLAYER_LIMB_L_HAND (0x10)
const LIMB_R_HAND: usize = 18; // PLAYER_LIMB_R_HAND (0x13)
const LIMB_SHEATH: usize = 19; // PLAYER_LIMB_SHEATH (0x14)

/// Object-local display-list offsets (assets/xml/objects/object_link_child.xml
/// and object_link_boy.xml, NTSC 1.2). `None` = draw nothing for that limb.
struct EquipDls {
    l_hand: Option<u32>,
    r_hand: Option<u32>,
    sheath: Option<u32>,
}

fn equip_dls(equip: LinkEquip) -> Option<EquipDls> {
    Some(match equip {
        LinkEquip::Table => return None,
        LinkEquip::ChildNewGame => EquipDls {
            l_hand: Some(0x13CB0), // gLinkChildLeftHandNearDL
            r_hand: Some(0x141C0), // gLinkChildRightHandNearDL
            sheath: None,
        },
        LinkEquip::ChildKokiriSword => EquipDls {
            l_hand: Some(0x13CB0),
            r_hand: Some(0x141C0),
            sheath: Some(0x15248), // gLinkChildSwordAndSheathNearDL
        },
        LinkEquip::ChildKokiriSwordDekuShield => EquipDls {
            l_hand: Some(0x13CB0),
            r_hand: Some(0x141C0),
            sheath: Some(0x14D68), // gLinkChildDekuShieldSwordAndSheathNearDL
        },
        LinkEquip::AdultTitle => EquipDls {
            l_hand: Some(0x21CE8), // gLinkAdultLeftHandClosedNearDL
            r_hand: Some(0x226E0), // gLinkAdultRightHandClosedNearDL
            sheath: Some(0x20A78), // gLinkAdultHylianShieldSwordAndSheathNearDL
        },
    })
}

/// Rewrite the hand/sheath limb DLs for `equip`. A limb whose DL becomes NULL
/// keeps its flex matrix slot (`matrix` stays true), exactly as
/// `SkelAnime_DrawFlexLimbLod` still allocates a matrix for a limb whose
/// override returned NULL but whose table DL was non-NULL.
fn apply_equip(limbs: &mut [Limb], equip: LinkEquip) {
    let Some(dls) = equip_dls(equip) else {
        return;
    };
    let set = |limbs: &mut [Limb], idx: usize, dl: Option<u32>| {
        if let Some(l) = limbs.get_mut(idx) {
            l.dl_near = dl.map_or(0, |o| 0x0600_0000 | (o & 0x00FF_FFFF));
        }
    };
    set(limbs, LIMB_L_HAND, dls.l_hand);
    set(limbs, LIMB_R_HAND, dls.r_hand);
    set(limbs, LIMB_SHEATH, dls.sheath);
}

#[derive(Clone, Copy)]
enum TextureTintMode {
    LinkTunic,
    Untinted,
    /// Untinted, and the tiling textures take this many passes of the rooms' bilinear-equivalent prefilter
    /// ([`ActorSkmOptions::prefilter_tiling`]).
    UntintedPrefiltered(u8),
}

/// The animations we know how to locate in `link_animetion`. `extract_skm`
/// picks one of these by name (matching `extract_skeleton.py`'s table).
// Offsets are byte offsets of frame 0 inside `link_animetion`, taken verbatim
// from the decomp's `assets/xml/misc/link_animetion.xml`. Free-movement Link
// (no held item) uses the `*_free` locomotion variants: `z_player.c`'s
// `PLAYER_ANIMGROUP_walk[0]`/`[run][0]` are `gPlayerAnim_link_normal_walk_free`
// / `run_free`. The non-`_free` `walk`/`run` are the held-item variants and
// were the wrong picks before.
const ANIMATIONS: &[AnimSpec] = &[
    // gPlayerAnim_link_normal_wait_free (idle): `Player_GetIdleAnim`'s clip for animation types 0, 4 and 5 (z_player.c
    // `D_80853914[PLAYER_ANIMGROUP_wait]`), what child Link with free hands plays; link_animetion.xml offset 0x1DBC20.
    // (`normal_wait`, 0x1C3030, is the clip of types 1 and 2, a sword or a shield in hand.)
    AnimSpec {
        name: "idle",
        frame_count: 89,
        offset: 0x001D_BC20,
        loop_: true,
    },
    // gPlayerAnim_link_normal_walk_free; link_animetion.xml:516 offset 0x1F76C0.
    AnimSpec {
        name: "walk",
        frame_count: 29,
        offset: 0x001F_76C0,
        loop_: true,
    },
    // gPlayerAnim_link_normal_run_free; link_animetion.xml:474 offset 0x1B4080.
    AnimSpec {
        name: "run",
        frame_count: 20,
        offset: 0x001B_4080,
        loop_: true,
    },
    // gPlayerAnim_link_normal_horse_wait (idle on Epona); offset 0x216110.
    AnimSpec {
        name: "riding",
        frame_count: 24,
        offset: 0x0021_6110,
        loop_: true,
    },
    // gPlayerAnim_clink_op3_wait1 (new-game opening: child Link asleep in bed --
    // the cue-0x1C animation, z_player.c); link_animetion.xml 80 frames @ 0x4BAB0.
    AnimSpec {
        name: "sleep",
        frame_count: 80,
        offset: 0x0004_BAB0,
        loop_: true,
    },
    // gPlayerAnim_link_demo_bikkuri (PLAYER_CSACTION_5, the startled pose of the Hyrule Field
    // nightmare); link_animetion.xml 20 frames @ 0xAE270.
    AnimSpec {
        name: "bikkuri",
        frame_count: 20,
        offset: 0x000A_E270,
        loop_: false,
    },
    // gPlayerAnim_link_demo_furimuki (PLAYER_CSACTION_9, player cue 6: Link turns to look back
    // in the Hyrule Field nightmare); link_animetion.xml 80 frames @ 0xBBE70. Baked at every
    // fourth frame (21 keys, see `extract_animation`): the full clip does not fit the arena.
    AnimSpec {
        name: "furimuki",
        frame_count: 21,
        offset: 0x000B_BE70,
        loop_: false,
    },
    // gPlayerAnim_sude_nwait: the clip `PLAYER_ANIMGROUP_nwait` names for child Link, which the cutscene idle
    // (`func_808515A4`, player cues 5, 29 and others) loops at two thirds speed. link_animetion.xml 45
    // frames @ 0x2644A0. Baked at every fifth frame (9 keys, a whole loop): the full clip does not fit
    // the arena beside the rest of the opening.
    AnimSpec {
        name: "nwait",
        frame_count: 9,
        offset: 0x0026_44A0,
        loop_: true,
    },
    // Held-item stances (`GET_PLAYER_ANIM(wait/walk/run, modelAnimType)`, z_player.c): the Deku Stick, the Biggoron Sword and the
    // Hammer (animType 3) stand and move with the `_long` fighter clips. A drawn sword with a shield (animType 1) would add
    // `normal_walk` (29 fr @ 0x1F5050) and `fighter_run` (20 fr @ 0x10F790) when its stance is wired.
    // gPlayerAnim_link_fighter_wait_long (89 fr @ 0x11AB90).
    AnimSpec { name: "fighter_wait_long", frame_count: 89, offset: 0x0011_AB90, loop_: true },
    // gPlayerAnim_link_fighter_walk_long (29 fr @ 0x11E5D0).
    AnimSpec { name: "fighter_walk_long", frame_count: 29, offset: 0x0011_E5D0, loop_: true },
    // gPlayerAnim_link_fighter_run_long (20 fr @ 0x110210).
    AnimSpec { name: "fighter_run_long", frame_count: 20, offset: 0x0011_0210, loop_: true },
    // The idle fidgets `Player_ChooseNextIdleAnim` picks for the child with free hands (z_player.c `sFidgetAnimations[type][1]`, which
    // every animation type but 1 plays): the room's look-around (ROOM_ENV_DEFAULT) and stretch (the shop's and the houses' ROOM_ENV 4
    // and 5), the two common ones (tunic, foot tap) and the critical-health pair. link_animetion.xml frame counts and offsets.
    AnimSpec { name: "fidget_look", frame_count: 184, offset: 0x001C_6530, loop_: false },
    AnimSpec { name: "fidget_stretch", frame_count: 138, offset: 0x0024_3280, loop_: false },
    AnimSpec { name: "fidget_tunic", frame_count: 90, offset: 0x0023_CF00, loop_: false },
    AnimSpec { name: "fidget_tap", frame_count: 100, offset: 0x0023_FE20, loop_: false },
    AnimSpec { name: "fidget_heat1", frame_count: 36, offset: 0x0023_AF90, loop_: false },
    AnimSpec { name: "fidget_heat2", frame_count: 24, offset: 0x0023_C270, loop_: false },
    // gPlayerAnim_clink_op3_negaeri ("turn over"/wake, cue 0x1D); 55 fr @ 0x3A530.
    AnimSpec {
        name: "wake",
        frame_count: 55,
        offset: 0x0003_A530,
        loop_: false,
    },
    // ── On-foot gameplay set (z_player.c, PLAYER_ANIMTYPE_DEFAULT "free" variants;
    //    frame counts + offsets from assets/xml/misc/link_animetion.xml) ──
    // gPlayerAnim_link_normal_45_turn_free (Player_SetupTurnInPlace).
    AnimSpec {
        name: "turn",
        frame_count: 10,
        offset: 0x0014_A4F0,
        loop_: true,
    },
    // gPlayerAnim_link_normal_walk_endL_free / endR_free (func_8083BF50 brake).
    AnimSpec {
        name: "walk_end_l",
        frame_count: 11,
        offset: 0x001F_6550,
        loop_: false,
    },
    AnimSpec {
        name: "walk_end_r",
        frame_count: 11,
        offset: 0x001F_70F0,
        loop_: false,
    },
    // gPlayerAnim_link_normal_landing_wait (falling; func_8083AA10).
    AnimSpec {
        name: "landing_wait",
        frame_count: 20,
        offset: 0x001A_0B60,
        loop_: true,
    },
    // gPlayerAnim_link_normal_landing_free / short_landing_free (Player_Action_8084411C).
    AnimSpec {
        name: "landing",
        frame_count: 21,
        offset: 0x0019_DEE0,
        loop_: false,
    },
    AnimSpec {
        name: "short_landing",
        frame_count: 16,
        offset: 0x001B_7B40,
        loop_: false,
    },
    // gPlayerAnim_link_normal_landing_roll_free (Player_SetupRoll).
    AnimSpec {
        name: "roll",
        frame_count: 32,
        offset: 0x0019_FAA0,
        loop_: false,
    },
    // gPlayerAnim_link_normal_talk_free / talk_free_wait (Player_StartTalking / Action_Talk).
    AnimSpec {
        name: "talk",
        frame_count: 7,
        offset: 0x001B_C6B0,
        loop_: false,
    },
    AnimSpec {
        name: "talk_wait",
        frame_count: 34,
        offset: 0x001B_CA60,
        loop_: true,
    },
    // gPlayerAnim_link_normal_hip_down_free (roll bonk, Player_Action_Roll).
    AnimSpec {
        name: "hip_down",
        frame_count: 28,
        offset: 0x0019_0980,
        loop_: false,
    },
    // gPlayerAnim_link_normal_jump / run_jump / run_jump_end (func_8083A4A8: the
    // automatic jump when running off a ledge, and its landing).
    AnimSpec {
        name: "jump",
        frame_count: 9,
        offset: 0x0019_2F40,
        loop_: false,
    },
    AnimSpec {
        name: "run_jump",
        frame_count: 13,
        offset: 0x001B_4B00,
        loop_: false,
    },
    AnimSpec {
        name: "run_jump_end",
        frame_count: 19,
        offset: 0x001B_51D0,
        loop_: false,
    },
    // Child crawl entry and exit: original link_animetion.xml frame banks.
    AnimSpec { name: "tunnel_start", frame_count: 80, offset: 0x0009_F4A0, loop_: false },
    AnimSpec { name: "tunnel_end", frame_count: 71, offset: 0x0009_CF70, loop_: false },
    // Child ageProperties->unk_98, used for the ordinary long chest action.
    AnimSpec {
        name: "chest_open_child",
        frame_count: 133,
        offset: 0x0000_F1D0,
        loop_: false,
    },
    AnimSpec {
        name: "get_item_long",
        frame_count: 22,
        offset: 0x000C_0FA0,
        loop_: false,
    },
    AnimSpec {
        name: "get_item_short",
        frame_count: 22,
        offset: 0x000C_1B30,
        loop_: false,
    },
    AnimSpec {
        name: "chest_kick",
        frame_count: 50,
        offset: 0x0015_56C0,
        loop_: false,
    },
];

/// DMA file holding the skeleton + limb meshes (bound to segment 6). A new game
/// is CHILD Link (Kokiri Forest / Link's House), so the gameplay model is the
/// child skeleton `gLinkChildSkel`. (Adult Link `object_link_boy` is only the
/// title's Epona rider, which is not yet drawn.) The child header offset isn't
/// in our shallow decomp, so `parse_skeleton` SCANS for it.
pub const SKELETON_DMA_FILE: &str = "object_link_child";
/// DMA file holding the packed animation frames (bound to segment 7).
pub const ANIMATION_DMA_FILE: &str = "link_animetion";
/// DMA file holding shared textures some limb DLs reference (bound to segment 4).
pub const KEEP_DMA_FILE: &str = "gameplay_keep";

// ── Per-limb skeleton record ─────────────────────────────────────────────────

pub struct Limb {
    pub joint: [i16; 3],
    pub child: u8,
    pub sibling: u8,
    /// Near LOD display-list segment pointer (`dLists[0]`); 0 = no mesh.
    pub dl_near: u32,
    /// Whether this limb still allocates a flex matrix slot. OoT allocates a
    /// slot when the original limb had a DL even if an override replaces that DL
    /// with NULL, so hidden cutscene limbs must keep their slot for G_MTX tags.
    pub matrix: bool,
}

/// A texture as the N64 RDP samples it (the "truth" the cooked PS1 texture is
/// measured against), kept next to the cooked one for the reference renderer.
pub struct TruthTex {
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<Rgba8>,
    /// N64 wrap modes (0 WRAP, 1 MIRROR, 2 CLAMP) per axis.
    pub wrap_s: u8,
    pub wrap_t: u8,
    /// Source image segment address + format/size, for the report.
    pub timg_addr: u32,
    pub tlut_addr: u32,
    pub fmt: u8,
    pub siz: u8,
}

/// Everything one skeleton extraction produced, before serialisation: the
/// limb tree, one mesh chunk per limb (with the per-vertex N64 normal where the
/// DL had `G_LIGHTING` on), the animations, and the textures both cooked (PS1)
/// and as the RDP decodes them. `write_skm` serialises it; `preview` renders it.
pub struct SkmBuild {
    pub limbs: Vec<Limb>,
    pub meshes: Vec<Chunk>,
    /// Tagged v4 material words parallel to each limb's faces. Preview texture
    /// indices stay independent; serialization deduplicates these words.
    pub face_materials: Vec<Vec<u32>>,
    /// Per limb, per vertex: the N64 normal (s8 xyz) when the vertex was loaded
    /// with lighting on, `None` when its colour bytes are a real RGBA colour.
    pub normals: Vec<Vec<Option<[i8; 3]>>>,
    pub anims: Vec<AnimSpec>,
    pub frame_data: Vec<Vec<u8>>,
    pub textures: Vec<Ps1Texture>,
    pub tex_truth: Vec<TruthTex>,
    /// Face-texture swaps: `(texture index, alternates)`, each alternate the same size
    /// and depth as the texture it replaces (Link's eyes: half open, closed).
    pub swaps: Vec<(usize, Vec<Ps1Texture>)>,
    /// Per animation, the original's face byte of each output frame (low nibble: eyes index + 1, high nibble: mouth index + 1, 0 = the
    /// default); empty for a model whose clips carry none. Written as the SWAP trailer's face block (footer version 2).
    pub faces: Vec<Vec<u8>>,
}

impl SkmBuild {
    /// Serialise to the SKM v3 blob the runtime reads.
    pub fn to_bytes(&self) -> Vec<u8> {
        write_skm(
            &self.limbs,
            &self.meshes,
            &self.normals,
            &self.anims,
            &self.frame_data,
            &self.textures,
            &self.swaps,
            &self.face_materials,
            &self.faces,
        )
    }

    /// Bytes per animation frame: `(num_limbs + 1) * 6`.
    pub fn frame_size(&self) -> usize {
        (self.limbs.len() + 1) * 6
    }

    /// The little-endian s16 values of `(anim, frame)`: root xyz then per-limb
    /// (rx, ry, rz) in OoT s16 binary angles. `None` if out of range.
    pub fn frame(&self, anim: usize, frame: usize) -> Option<Vec<i16>> {
        let fb = self.frame_data.get(anim)?;
        let fs = self.frame_size();
        let base = frame.checked_mul(fs)?;
        let bytes = fb.get(base..base + fs)?;
        Some(
            bytes
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect(),
        )
    }

    /// Human-readable limb table + per-limb mesh stats (the `--skm-info` dump).
    pub fn describe(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!(
            "limbs {}  anims {}  textures {}\n",
            self.limbs.len(),
            self.anims.len(),
            self.textures.len()
        ));
        for (i, (l, m)) in self.limbs.iter().zip(self.meshes.iter()).enumerate() {
            let lit = self.normals[i].iter().filter(|n| n.is_some()).count();
            let mut tex: Vec<u8> = m
                .tris
                .iter()
                .filter(|t| t.flags & crate::model::TRI_FLAT_COLOR == 0)
                .map(|t| t.tex_id)
                .collect();
            tex.sort_unstable();
            tex.dedup();
            let mut mtx: Vec<u8> = m.mtx.clone();
            mtx.sort_unstable();
            mtx.dedup();
            s.push_str(&format!(
                "  limb {i:2}: joint ({:6},{:6},{:6}) child {:3} sib {:3} dl {:#010x}  verts {:3} tris {:3} lit {:3}  tex {:?}  mtx {:?}\n",
                l.joint[0],
                l.joint[1],
                l.joint[2],
                if l.child == 0xFF { -1 } else { l.child as i32 },
                if l.sibling == 0xFF { -1 } else { l.sibling as i32 },
                l.dl_near,
                m.verts.len(),
                m.tris.len(),
                lit,
                tex,
                mtx
            ));
        }
        for (i, a) in self.anims.iter().enumerate() {
            s.push_str(&format!(
                "  anim {i:2}: {:<14} {:3} frames{}\n",
                a.name,
                a.frame_count,
                if a.loop_ { " (loop)" } else { "" }
            ));
        }
        for (i, (t, tt)) in self.textures.iter().zip(self.tex_truth.iter()).enumerate() {
            s.push_str(&format!(
                "  tex {i:2}: {:3}x{:<3} {} fmt {} siz {} src {:#010x} wrap ({},{})  ps1 {} colours\n",
                t.width,
                t.height,
                if t.format == 0 { "4bpp" } else { "8bpp" },
                tt.fmt,
                tt.siz,
                tt.timg_addr,
                tt.wrap_s,
                tt.wrap_t,
                t.clut.len()
            ));
        }
        s
    }
}

#[derive(Default)]
pub struct ActorSkmOptions {
    /// External actor draw state, bound to an observed retail draw context.
    pub draw_setup: Option<DrawSetup>,
    /// Bind object-local texture segments: `(segment, object_file_offset)`.
    pub segment_offsets: Vec<(usize, usize)>,
    /// Object-local alternate eye textures sampled through segment 8.
    pub eye_alternates: Vec<usize>,
    /// 1-based En_Viewer/SkelAnime limb indices whose DL should be hidden.
    pub hide_limbs: Vec<usize>,
    /// 1-based limb index -> object-local display-list offset override.
    pub dl_overrides: Vec<(usize, usize)>,
    /// Bind a segment to a two-command `G_SETENVCOLOR(r, g, b, a); G_ENDDL`
    /// display list -- what actors such as En_Ko build at draw time
    /// (`EnKo_SetEnvColor`) and point segments 8 / 9 at for the tunic and
    /// boots colours their limb DLs branch into.
    pub env_segments: Vec<(usize, [u8; 4])>,
    /// Bind a segment to a display list holding only `G_ENDDL`, what an actor points a segment at when its limb DLs call
    /// into it for nothing (EnBox_Draw sets segment 8 to `EnBox_EmptyDList`). Unbound, segment 8 is the object itself
    /// and such a call walks the object from its first byte.
    pub empty_segments: Vec<usize>,
    /// Original secondary object resources bound for a limb draw override.
    pub resource_segments: Vec<(usize, String, usize)>,
    /// 1-based limb -> resource segment replacing segment6 during that limb only.
    pub limb_resources: Vec<(usize, usize)>,
    /// Native eye segment and alternate offsets in a secondary object.
    pub resource_eyes: Option<(String, usize, Vec<usize>)>,
    /// Allow a skeleton above the runtime Pose cap (the bank builder splits it into parts of at most 32 limbs).
    pub allow_large: bool,
    /// Object-local display lists appended as extra limbs: siblings of the root, at its origin, held at rest (the animations carry
    /// zero joints for them). The actor draws them one at a time with the hidden-limb mask (a flower the actor leaves behind).
    pub extra_limb_dls: Vec<usize>,
    /// `(limb, display list)`: an alternate display list for a 1-based limb, appended as an extra limb (a root sibling, like
    /// [`Self::extra_limb_dls`]) whose vertices follow that limb's matrix, so the actor shows it in the limb's place with the
    /// hidden-limb mask (DemoSa_OverrideLimbDraw: limb 15 draws `gSariaRightHandAndOcarinaDL` while she holds the ocarina).
    pub limb_alternates: Vec<(usize, usize)>,
    /// Face textures an actor's Draw points a segment at by state: `(segment, alternates)`, each one swap record after the eye
    /// alternates' (`gSPSegment(0x08..0x0A, eye or mouth texture)`: DemoSa_DrawOpa's closed eyes, EnViewer_DrawZelda's eyes and
    /// mouth by cutscene frame). The texture the cook bound to that segment is state 0, alternate k state k + 1.
    pub face_swaps: Vec<(usize, Vec<usize>)>,
    /// A limb whose display list loads more than the 255 distinct vertices a mesh can index (Saria's head) continues in a new mesh,
    /// stored as an appended limb (a root sibling at rest, like [`Self::extra_limb_dls`]); its vertices keep their flex matrix tags,
    /// so they still follow the limbs they were loaded under. Without it such a limb is an error.
    pub split_limbs: bool,
    /// Passes of the rooms' bilinear-equivalent prefilter (`texture::prefilter_161`) over the tiling textures, 0 for none: an
    /// actor mostly seen small whose high-contrast tiles (Ganondorf's rivets and chain mail) point sample into speckle. The
    /// skeleton draw has no mip levels, so the base level stands in for the mip the N64 would pick at a distance.
    pub prefilter_tiling: u8,
    /// Honour source alpha in actors with masked materials, e.g. the
    /// cut edges of the owl's brows, tail and individual wing feathers.
    pub cutout: bool,
}

// ── Public entry point ───────────────────────────────────────────────────────

/// Extract Link's flex skeleton + one animation into an SKM blob.
///
/// `skeleton_dma` is the object DMA-file name holding the skeleton + limb meshes
/// (e.g. [`SKELETON_DMA_FILE`] = child Link for gameplay, or `"object_link_boy"`
/// = adult Link, the faithful title Epona rider). Both are FlexSkeletons with the
/// same `NUM_LIMBS` structure, so the same animation frames (`link_animetion`)
/// apply. `_animation_name` is unused; the full [`ANIMATIONS`] want-set is baked.
///
/// Returns `None` if a required DMA file is missing, the skeleton header can't
/// be resolved, or the animation name is unknown.
pub fn extract_skm(rom: &Rom, skeleton_dma: &str, _animation_name: &str) -> Option<Vec<u8>> {
    build_skm(rom, skeleton_dma, LinkEquip::Table).map(|b| b.to_bytes())
}

/// [`extract_skm`] that keeps the intermediate [`SkmBuild`] (for the reference
/// renderer / `--skm-info`) and applies Link's `equip` state to the hand and
/// sheath limbs before walking them.
pub fn build_skm(rom: &Rom, skeleton_dma: &str, equip: LinkEquip) -> Option<SkmBuild> {
    build_equipment_skm(rom, skeleton_dma, equip, &[], None)
}

/// Original child Shield model groups, selected by current equipment and the
/// held-item model group. Each keeps the native flex matrix slot mapping.
pub fn build_shield_bank(rom: &Rom) -> Option<Vec<u8>> {
    let groups = [(LIMB_R_HAND, 0x14440), (LIMB_SHEATH, 0x14D68),
        (LIMB_SHEATH, 0x224F8)];
    let mut models = Vec::new();
    for group in groups {
        let mut model = build_equipment_skm(rom, SKELETON_DMA_FILE,
            LinkEquip::ChildNewGame, &[group], None)?;
        if group.1 == 0x224F8 {
            // gLinkChildDekuShieldWithMatrixDL multiplies this object-local
            // matrix before calling the Shield DL. Bake it into this group;
            // the ordinary flex walker only handles segment-D limb matrices.
            let object = rom.file_by_name(SKELETON_DMA_FILE).ok()?;
            let matrix = object.get(0x22648..0x22688)?;
            let mut m = [[0i32; 4]; 4];
            for row in 0..4 { for col in 0..4 {
                let i = (row * 4 + col) * 2;
                m[row][col] = ((be_s16(matrix, i) as i32) << 16)
                    | be_u16(matrix, i + 32) as i32;
            }}
            let transform = |v: [i32; 3], translate: bool| -> Option<[i16; 3]> {
                let mut result = [0; 3];
                for col in 0..3 {
                    let sum = (0..3).map(|row| v[row] as i64 * m[row][col] as i64)
                        .sum::<i64>() + if translate { m[3][col] as i64 } else { 0 };
                    result[col] = i16::try_from(sum >> 16).ok()?;
                }
                Some(result)
            };
            for vertex in &mut model.meshes[LIMB_SHEATH].verts {
                let p = transform([vertex.x as i32, vertex.y as i32, vertex.z as i32], true)?;
                *vertex = Vtx { x: p[0], y: p[1], z: p[2] };
            }
            for normal in &mut model.normals[LIMB_SHEATH] {
                if let Some(n) = normal {
                    let p = transform([n[0] as i32, n[1] as i32, n[2] as i32], false)?;
                    *n = [p[0].clamp(-128, 127) as i8, p[1].clamp(-128, 127) as i8,
                        p[2].clamp(-128, 127) as i8];
                }
            }
        }
        models.push(model.to_bytes());
    }
    let mut out = b"DSB1".to_vec();
    for model in &models { out.extend_from_slice(&(model.len() as u32).to_le_bytes()); }
    for model in models { out.extend_from_slice(&model); }
    Some(out)
}

/// PLAYER_LIMB_R_SHOULDER (0x11).
const LIMB_R_SHOULDER: usize = 16;

/// Child Link's first person Slingshot (`Player_OverrideLimbDrawGameplayFirstPerson` with `unk_6AD` 2): only the right shoulder
/// (gLinkChildRightShoulderNearDL) and the right hand holding the Slingshot out (gLinkChildRightArmStretchedSlingshotDL) are drawn,
/// posed by the upper body's `gPlayerAnim_link_bow_bow_wait`; and the string (gLinkChildSlingshotStringDL, `Player_PostLimbDrawGameplay`:
/// on the hand at (606, 236, 0), stretched by `unk_858` and turned by `unk_858 * -0.2` about z), baked here fully drawn (`unk_858` 1).
/// `SLB1`, the two models' lengths, the arm (21 limbs, the clip), the string (21 limbs, no clip).
pub fn build_sling_bank(rom: &Rom) -> Option<Vec<u8>> {
    let arm = build_sling_arm(rom)?;
    let mut string = build_equipment_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame, &[(LIMB_R_HAND, 0x221A8)], None)?;
    // Matrix_Translate(606, 236, 0), Matrix_Scale(1, unk_858 = 1, 1), Matrix_RotateZ(-0.2): p' = T(Rz p).
    let (sin, cos) = ((-0.2f64).sin(), (-0.2f64).cos());
    for v in &mut string.meshes[LIMB_R_HAND].verts {
        let (x, y) = (f64::from(v.x), f64::from(v.y));
        *v = Vtx { x: (x * cos - y * sin + 606.0).round() as i16, y: (x * sin + y * cos + 236.0).round() as i16, z: v.z };
    }
    for n in string.normals[LIMB_R_HAND].iter_mut().flatten() {
        let (x, y) = (f64::from(n[0]), f64::from(n[1]));
        *n = [(x * cos - y * sin).round().clamp(-128.0, 127.0) as i8, (x * sin + y * cos).round().clamp(-128.0, 127.0) as i8, n[2]];
    }
    let models = [arm.to_bytes(), string.to_bytes()];
    let mut out = b"SLB1".to_vec();
    for model in &models { out.extend_from_slice(&(model.len() as u32).to_le_bytes()); }
    for model in models { out.extend_from_slice(&model); }
    Some(out)
}

/// The arm of [`build_sling_bank`]: the shoulder and the hand with the Slingshot, and `bow_bow_wait`.
pub fn build_sling_arm(rom: &Rom) -> Option<SkmBuild> {
    let mut arm = build_equipment_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame,
        &[(LIMB_R_SHOULDER, 0x21AE8), (LIMB_R_HAND, 0x18048)], None)?;
    arm.anims = vec![AnimSpec { name: "bow_bow_wait", frame_count: 66, offset: 0x940E0, loop_: true }];
    let anim_file = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    arm.frame_data = arm.anims.iter().map(|a| extract_animation(&anim_file, a)).collect();
    arm.faces = arm.anims.iter().map(|a| extract_faces(&anim_file, a)).collect();
    Some(arm)
}

/// Native grounded child defense clips, selected by the original model type.
/// Original child hierarchy only: geometry remains in Link/Shield banks.
pub fn build_guard_bank(rom: &Rom) -> Option<Vec<u8>> {build_player_action_bank(rom, ActionBank::Guard)}

/// Isolated player-check fixture until the guest owns both simultaneous quads.
pub fn build_crouch_guard_bank(rom: &Rom) -> Option<Vec<u8>> {
    build_player_action_bank(rom, ActionBank::CrouchGuard)
}

/// Upper action only. Kept separate from the ordinary guard bank until
/// the player can compose the pose with locomotion and the shield collider.
pub fn build_target_guard_bank(rom: &Rom) -> Option<Vec<u8>> {
    build_player_action_bank(rom, ActionBank::TargetGuard)
}

/// Combat-only original recoil/down/wake/death clips; no per-hit streaming.
pub fn build_hurt_bank(rom: &Rom) -> Option<Vec<u8>> {build_player_action_bank(rom, ActionBank::Hurt)}

enum ActionBank { Guard, CrouchGuard, Hurt, TargetGuard }

fn build_player_action_bank(rom: &Rom, bank: ActionBank) -> Option<Vec<u8>> {
    let mut model = build_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame)?;
    model.anims = vec![
        AnimSpec { name: "guard_free", frame_count: 5, offset: 0x16CB70, loop_: false },
        AnimSpec { name: "guard_wait_free", frame_count: 20, offset: 0x16DFF0, loop_: true },
        AnimSpec { name: "guard_end_free", frame_count: 5, offset: 0x16C8D0, loop_: false },
        AnimSpec { name: "guard", frame_count: 2, offset: 0x16C520, loop_: false },
        AnimSpec { name: "guard_wait", frame_count: 20, offset: 0x16D570, loop_: true },
        AnimSpec { name: "guard_end", frame_count: 5, offset: 0x16C630, loop_: false },
        AnimSpec { name: "guard_hit", frame_count: 9, offset: 0x16CE10, loop_: false },
        AnimSpec { name: "body_front_hit", frame_count: 16, offset: 0x1828B0, loop_: false },
        AnimSpec { name: "body_back_hit", frame_count: 16, offset: 0x1527A0, loop_: false },
        AnimSpec { name: "air_front_down", frame_count: 5, offset: 0x180B50, loop_: false },
        AnimSpec { name: "air_back_down", frame_count: 6, offset: 0x150A30, loop_: false },
        AnimSpec { name: "ground_front_down", frame_count: 12, offset: 0x180DF0, loop_: false },
        AnimSpec { name: "ground_back_down", frame_count: 14, offset: 0x150D60, loop_: false },
        AnimSpec { name: "front_wake", frame_count: 39, offset: 0x181440, loop_: false },
        AnimSpec { name: "back_wake", frame_count: 36, offset: 0x1514C0, loop_: false },
        // Native non-fairy death ends at84; revival99+ is a separate owner.
        AnimSpec { name: "death", frame_count: 85, offset: 0xE13C0, loop_: false },
        // z_player.c D_808544B0, retaining existing knockdown and death indices.
        // Frame counts and offsets from NTSC 1.2 link_animetion.xml.
        spec("body_front_light", 8, 0x183110),
        spec("body_back_light", 8, 0x153860),
        spec("body_front_light_lock", 8, 0x183540),
        spec("body_back_light_lock", 8, 0x153C90),
        spec("body_front_heavy_lock", 16, 0x69510),
        spec("body_back_heavy_lock", 16, 0x66780),
    ];
    match bank {
        ActionBank::Hurt => model.anims = model.anims.split_off(7),
        ActionBank::Guard | ActionBank::CrouchGuard => {
            model.anims.truncate(7);
            if matches!(bank, ActionBank::CrouchGuard) {
                // assets/xml/misc/link_animetion.xml, gPlayerAnim_link_normal_defense_kiru_Data
                model.anims.push(AnimSpec { name: "defense_kiru", frame_count: 5, offset: 0x16D2D0, loop_: false });
            }
        }
        // z_player.c D_808543A4, AC, B4, BC (one-handed impact shared). A Deku Stick
        // selects the second entry of each pair (Player_HoldsTwoHandedWeapon).
        // Frame counts and offsets from assets/xml/misc/link_animetion.xml.
        ActionBank::TargetGuard => model.anims = vec![
            AnimSpec { name: "anchor_waitR2defense", frame_count: 3, offset: 0x733A0, loop_: false },
            AnimSpec { name: "anchor_waitR2defense_long", frame_count: 3, offset: 0x73540, loop_: false },
            AnimSpec { name: "anchor_waitL2defense", frame_count: 3, offset: 0x6FF90, loop_: false },
            AnimSpec { name: "anchor_waitL2defense_long", frame_count: 3, offset: 0x70130, loop_: false },
            AnimSpec { name: "anchor_defense_hit", frame_count: 8, offset: 0x68900, loop_: false },
            AnimSpec { name: "anchor_defense_long_hitL", frame_count: 8, offset: 0x68D30, loop_: false },
            AnimSpec { name: "anchor_defense_long_hitR", frame_count: 7, offset: 0x69160, loop_: false },
        ],
    }
    let data = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    model.frame_data = model.anims.iter().map(|spec| extract_animation(&data, spec)).collect();
    for mesh in &mut model.meshes { *mesh = Chunk::default(); }
    for normals in &mut model.normals { normals.clear(); }
    for materials in &mut model.face_materials { materials.clear(); }
    model.textures.clear(); model.tex_truth.clear(); model.swaps.clear(); model.faces.clear();
    Some(model.to_bytes())
}

/// Late gameplay-only native ledge clips for one weapon variant. The skeleton
/// hierarchy is the original child hierarchy; body geometry and textures stay
/// owned by the ordinary Link SKM. `free` selects the `*_free` hanging clips
/// (no weapon in hand); the other variant uses the weapon-hand clips. Clip
/// order is fixed by `game/src/player_ledge.rs` (LEDGE_STEP100 .. LEDGE_WAIT, then CLIMB_START .. CLIMB_END_BL).
/// `push`: with the climb clips, also the 8 block-pushing and pulling clips (19,468 B). Without them the bank is the lean one a room kit shares the arena with.
pub fn build_ledge_bank(rom: &Rom, free: bool, climb: bool, push: bool) -> Option<Vec<u8>> {
    clip_bank_from(rom, ledge_specs(free, climb, push))
}

fn spec(name: &'static str, frame_count: u16, offset: usize) -> AnimSpec {
    AnimSpec { name, frame_count, offset, loop_: false }
}

/// The clips of one weapon variant, in the order `game/src/player_ledge.rs` indexes them.
fn ledge_specs(free: bool, climb: bool, push: bool) -> Vec<AnimSpec> {
    let mut anims = vec![
        spec("ledge_100step", 28, 0x145A00),
        spec("ledge_150step", 45, 0x1468B0),
        spec("ledge_250jump", 10, 0x148040),
        if free { spec("ledge_hold_free", 18, 0x1943C0) } else { spec("ledge_hold", 18, 0x193A50) },
        if free { spec("ledge_up_free", 38, 0x196120) } else { spec("ledge_up", 38, 0x194D30) },
        if free {
            AnimSpec { name: "ledge_wait_free", frame_count: 72, offset: 0x199B50, loop_: true }
        } else {
            AnimSpec { name: "ledge_wait", frame_count: 73, offset: 0x197510, loop_: true }
        },
    ];
    if climb {
        // Child vine / ladder climb (`clink_normal_climb_*`) and free-climb walls (`link_normal_Fclimb_*`); the same in both variants.
        anims.extend([
            spec("climb_start", 30, 0x362A0),
            spec("climb_up_l", 21, 0x38C90),
            spec("climb_up_r", 21, 0x39790),
            spec("climb_end_al", 35, 0x31820),
            spec("climb_end_ar", 36, 0x32A80),
            spec("climb_end_br", 36, 0x34FC0),
            spec("climb_end_bl", 35, 0x33D60),
            // Free climbing walls (`link_normal_Fclimb_*`).
            spec("fclimb_start", 30, 0x14CFF0),
            spec("fclimb_hold_to_up", 30, 0x14AA30),
            spec("fclimb_up_l", 21, 0x14E790),
            spec("fclimb_up_r", 21, 0x14F290),
            spec("fclimb_side_l", 21, 0x14B9F0),
            spec("fclimb_side_r", 21, 0x14C4F0),
        ]);
        if push {
            // Pushing and pulling a block (`link_normal_push_*`, `pull_*`): the weapon variant takes the plain pull clips,
            // free hands the `_free` ones.
            anims.extend([
                spec("push_wait", 10, 0x1AF2C0),
                spec("push_wait_end", 11, 0x1AF800),
                spec("push_start", 16, 0x1AEA60),
                spec("pushing", 31, 0x1AFDD0),
                spec("push_end", 16, 0x1AD800),
                if free { spec("pull_start_free", 16, 0x1AAF20) } else { spec("pull_start", 16, 0x1AA6C0) },
                if free { spec("pulling_free", 31, 0x1AC7C0) } else { spec("pulling", 31, 0x1AB780) },
                if free { spec("pull_end_free", 16, 0x1A9E60) } else { spec("pull_end", 16, 0x1A9600) },
            ]);
        }
    }
    anims
}

/// The universal clip bank every combat scene loads once (`game/src/gameplay_objects.rs`, CHUNK_CLIPS): the weapon variant's 27 clips
/// (indices 0..=26, `player_ledge`'s numbering), then the six clips that differ with empty hands, parked at 27..=32 in this order:
/// ledge hold, ledge up, ledge wait, pull start, pulling, pull end. The game swaps those six descriptors with 3, 4, 5, 24, 25, 26 when
/// the weapon in hand changes (`Models::set_ledge_variant`), so both variants are resident and nothing is read from the disc in play.
pub fn build_clip_bank(rom: &Rom) -> Option<Vec<u8>> {
    clip_bank_from(rom, clip_bank_specs(&[]))
}

/// Clip groups a scene's bank leaves as empty slots (no frames, the descriptor kept, so every other index is the universal bank's):
/// what the scene's geometry and actors can never start (`game/src/player_ledge.rs` `bank_valid` names the same groups).
/// The block clips (`ledge_specs`' push group, then the parked `_free` pulls): a scene with no pushable block (`Obj_Oshihiki`).
pub const BLOCK_CLIPS: &[usize] = &[19, 20, 21, 22, 23, 24, 25, 26, 30, 31, 32];
/// The ledge climbs (0..=5, the parked `_free` holds 27..=29), the vine / ladder climb (6..=12, the ladder top's descent 41) and the
/// free climb (13..=18): a scene with no floor above a wall Link can reach, no wall of a climbable type and no climbable Dyna owner.
pub const LEDGE_CLIMB_CLIPS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 27, 28, 29, 41];
/// The swim clips (33..=40): a scene with no water box.
pub const SWIM_CLIPS: &[usize] = &[33, 34, 35, 36, 37, 38, 39, 40];
/// The steep-slope slide (83..=90): a scene with no floor of the slope effect.
pub const SLOPE_CLIPS: &[usize] = &[83, 84, 85, 86, 87, 88, 89, 90];
/// Lifting, carrying and throwing (42..=44): a scene with no rock or pot to take up (`En_Ishi`, `Obj_Tsubo`, `Obj_Mure2`). The tug at a
/// bush (45..=47) stays: `En_Kusa` offers itself.
pub const CARRY_CLIPS: &[usize] = &[42, 43, 44];
/// The short chest opening's kick (91): a scene whose chests all hold an item of the long opening that Link cannot have yet.
pub const KICK_CLIPS: &[usize] = &[91];

/// Every actor that offers itself to be lifted (`Actor_OfferCarry`, or `Actor_OfferGetItem` with `GI_NONE`, in the original's
/// actors), and the spawner of two of them: En_Bom 0x10, En_Niw 0x19, En_Bombf 0x4C, En_Lightbox 0x7C, Bg_Heavy_Block 0x92,
/// En_Ru1 0xA1, Obj_Kibako 0x110, Obj_Tsubo 0x111, En_Ishi 0x14E, Obj_Mure2 0x151 (rings of En_Ishi and En_Kusa), En_Dog 0x19B.
/// `En_Kusa` 0x125 offers itself too, but without a strength upgrade Link only tugs at it (`gPlayerAnim_link_normal_nocarry_free`,
/// clips 45..=47, kept): the opening holds no strength upgrade.
pub const CARRY_OFFERERS: &[u16] = &[0x0010, 0x0019, 0x004C, 0x007C, 0x0092, 0x00A1, 0x0110, 0x0111, 0x014E, 0x0151, 0x019B];

/// Why a scene with these actors (every room, every header) may not leave [`CARRY_CLIPS`] empty: the first actor Link could lift.
/// The cook of such a bank fails on it, so the saving holds for exactly as long as the scene data says nothing can be lifted.
pub fn carry_refusal(actors: &[(usize, crate::actor::Actor)]) -> Option<String> {
    actors.iter().find(|(_, a)| CARRY_OFFERERS.contains(&a.id)).map(|(room, a)| {
        format!("room {room} holds actor 0x{:04X} (params 0x{:04X}), which Link can lift: the carry clips 42..=44 must stay", a.id, a.params)
    })
}

/// `En_Box` 0x0A get-item ids (`params >> 5 & 0x7F`) of the long opening (`Player_ActionHandler_2`: an item with `gi >= 0` that
/// Link can still obtain) whose chest cannot be met again once the item is held: the Kokiri Sword, 0x27.
pub const LONG_OPENING_ONLY: &[u16] = &[0x27];

/// Why a scene with these actors may not leave [`KICK_CLIPS`] empty: the first chest that can open with the kick.
pub fn kick_refusal(actors: &[(usize, crate::actor::Actor)]) -> Option<String> {
    actors.iter().find(|(_, a)| a.id == 0x000A && !LONG_OPENING_ONLY.contains(&(a.params >> 5 & 0x7F))).map(|(room, a)| {
        format!("room {room} holds a chest (params 0x{:04X}) that can open with the kick: clip 91 must stay", a.params)
    })
}

/// The universal clip bank without the block clips and the chest kick (Kokiri Forest: no `Obj_Oshihiki`; its one `En_Box`, room 2's,
/// params 0x04E0, holds the Kokiri Sword, a long opening).
pub fn build_clip_bank_without_blocks(rom: &Rom) -> Option<Vec<u8>> {
    if let Some(why) = kick_refusal(&crate::actor::scene_actors_all(rom, "spot04")?) {
        eprintln!("clip bank without blocks: {why}");
        return None;
    }
    clip_bank_from(rom, clip_bank_specs(&[BLOCK_CLIPS, KICK_CLIPS]))
}

/// Gohma's lair (`ydan_boss`): one flat floor (y -640, a 20-unit rise) under walls of type 0 with no floor on top, no water box, no
/// slope floor, and no pushable block (its actors: Boss_Goma and eight En_Kusa). Its bank keeps the lift and tug (the bushes offer
/// themselves), the sword moves, the chest kick, the rebound and the walk-off hang.
pub fn build_clip_bank_lair(rom: &Rom) -> Option<Vec<u8>> {
    clip_bank_from(rom, clip_bank_specs(&[BLOCK_CLIPS, LEDGE_CLIMB_CLIPS, SWIM_CLIPS, SLOPE_CLIPS]))
}

/// Inside the Deku Tree (`ydan`): no floor of the slope effect in the scene collision (floor effects 0 and 2 only), and none on its
/// moving owners (the Dyna pool's boxes: plain, ladder, lift and breakable-wall surfaces; the web floor and the chest: effect 0). It keeps
/// the blocks, the ledges and climbs and the swim. Its twelve rooms' actor lists hold no `En_Ishi`, `Obj_Tsubo` or `Obj_Mure2` (26 `En_Kusa`:
/// the tug stays), so nothing can be lifted.
pub fn build_clip_bank_tree(rom: &Rom) -> Option<Vec<u8>> {
    if let Some(why) = carry_refusal(&crate::actor::scene_actors_all(rom, "ydan")?) {
        eprintln!("Deku Tree clip bank: {why}");
        return None;
    }
    clip_bank_from(rom, clip_bank_specs(&[SLOPE_CLIPS, CARRY_CLIPS]))
}

fn clip_bank_specs(dropped: &[&[usize]]) -> Vec<AnimSpec> {
    let mut anims = universal_clip_specs();
    for &i in dropped.iter().copied().flatten() {
        anims[i].frame_count = 0;
    }
    anims
}

fn universal_clip_specs() -> Vec<AnimSpec> {
    let free = ledge_specs(true, true, true);
    let mut anims = ledge_specs(false, true, true);
    anims.extend([3usize, 4, 5, 24, 25, 26].map(|i| free[i].clone()));
    // 33..=40 the swim clips (`game/src/player_swim.rs`), 41 the ladder top's descent (`player_climb.rs`).
    anims.extend(swim_anim_specs());
    anims.push(climb_start_b_spec());
    // 42..=47 lifting and throwing (`game/src/lift.rs`).
    anims.extend(lift_anim_specs());
    // 48..=82 the child sword moves (`game/src/sword.rs`): the combo finishers, the spin charge and spin, the jump slash, the backflip and side hops.
    anims.extend(sword_move_specs());
    // 83..=90 the steep-slope slide (`game/src/player_slope.rs`).
    anims.extend(slope_slip_specs());
    // 91 the short chest opening (`game/src/actors/chest_motion.rs`).
    anims.push(box_kick_spec());
    // 92, 93 the blade's rebound off a hard collider (`game/src/sword.rs`).
    anims.extend(rebound_specs());
    // 94..=97 slipping off a ledge into the hang (`game/src/player.rs` try_walk_off_hang, `player_ledge.rs`).
    anims.extend(walk_off_specs());
    // 98 the Deku Stick's jump slash recovery (`game/src/sword.rs`).
    anims.push(long_jump_end_spec());
    // 99, 100 the hand-over to and from the Deku Stick (`game/src/held_items.rs`).
    anims.extend(stick_change_specs());
    anims
}

/// The two-handed jump slash recovery (`D_80854190`'s `PLAYER_MWA_JUMPSLASH_FINISH` row; `Player_Action_808502D0` keeps it for
/// animation type 3, which the Deku Stick's model group has): `gPlayerAnim_link_fighter_Lpower_jump_kiru_end`, the universal clip
/// bank's clip 98. Frame count and offset are `link_animetion.xml`'s.
pub fn long_jump_end_spec() -> AnimSpec {
    AnimSpec { name: "jump_end_long", frame_count: 19, offset: 0xEE180, loop_: false }
}

/// Changing to and from the Deku Stick (`sItemChangeInfo`: `PLAYER_ITEM_CHG_4` between animation types 1 and 3, the sword and the
/// stick, `gPlayerAnim_link_fighter_fighter2long`; `PLAYER_ITEM_CHG_6` between 3 and 0, the stick and empty hands,
/// `gPlayerAnim_link_hammer_long2free`): the universal clip bank's clips 99 and 100. Frame counts and offsets are `link_animetion.xml`'s.
pub fn stick_change_specs() -> [AnimSpec; 2] {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    [once("fighter2long", 20, 0xFD960), once("long2free", 20, 0x126F60)]
}

/// Slipping off a ledge into the hang (z_player.c `func_8083A6AC`, `Player_Action_8084BBE4`): `link_normal_fall`, the hanging loop
/// `link_normal_fall_wait`, then the climb up, `PLAYER_ANIMGROUP_fall_up`: the weapon variant (`fall_up`, animation types 1 and 2) at
/// 96 and the empty-hand one (`fall_up_free`) parked at 97, swapped with the other variant clips. Frame counts and offsets are
/// `assets/xml/misc/link_animetion.xml`'s.
pub fn walk_off_specs() -> Vec<AnimSpec> {
    vec![
        spec("normal_fall", 37, 0x175680),
        AnimSpec { name: "fall_wait", frame_count: 61, offset: 0x17B6E0, loop_: true },
        spec("fall_up", 86, 0x1769E0),
        spec("fall_up_free", 61, 0x1796F0),
    ]
}

/// Child Link lifting, carrying and throwing a small rock, and failing to pull a bush up (no strength upgrade), the empty-hand clips
/// (`PLAYER_ANIMGROUP_carryB`, `_throw` for animType 0; `func_8083A0F4`, `Player_Action_80846050`, `80846408`, `80846578`): the
/// universal clip bank has them at indices 42 to 47, in the order `game/src/lift.rs` indexes them.
pub fn lift_anim_specs() -> Vec<AnimSpec> {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    let cycle = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: true };
    vec![
        once("carryB_free", 17, 0x1583D0),
        cycle("carryB_wait", 55, 0x158CC0),
        once("throw_free", 21, 0x1C01F0),
        once("nocarry_free", 9, 0x1A30B0),
        cycle("nocarry_free_wait", 5, 0x1A3920),
        once("nocarry_free_end", 7, 0x1A3570),
    ]
}

/// The child (one-handed) melee clips the first-strike bank (`build_sword_bank`) lacks, in the order `game/src/sword.rs` indexes them from bank clip 48.
/// Frame counts and offsets are `assets/xml/misc/link_animetion.xml`; `gPlayerAnim_link_fighter_*` of z_player.c's `D_80854190`, `D_80854350`..`D_80854368` and
/// `D_80853D4C`. From 73: the hostile lock-on recoveries (`D_80854190`'s third clip of the combo finishers and the spin, `D_80853D4C`'s third of the
/// backflip and the side hops) and the walking charge's two loops (`D_80854370`, `D_80854378`).
pub fn sword_move_specs() -> Vec<AnimSpec> {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    vec![
        once("fwd_combo", 6, 0x105190), once("fwd_combo_end", 19, 0x1054C0),
        once("right_combo", 9, 0xF4B00), once("right_combo_end", 15, 0xF4FC0),
        once("left_combo", 7, 0xF6CA0), once("left_combo_end", 18, 0xF7050),
        once("stab_combo", 10, 0x1065A0), once("stab_combo_end", 19, 0x106AE0),
        once("charge_start", 11, 0x109ED0),
        AnimSpec { name: "charge_wait", frame_count: 34, offset: 0x10AA70, loop_: true },
        once("charge_end", 15, 0x10BC40),
        once("spin", 13, 0x10E860), once("spin_end", 16, 0x10EF30),
        once("big_spin", 17, 0xF79C0), once("big_spin_end", 12, 0xF82B0),
        once("jump_slash", 10, 0xEDC40), once("jump_hit", 9, 0xEEB80), once("jump_end", 20, 0x1074E0),
        once("backflip", 15, 0xF8900), once("backflip_end", 7, 0xF90E0),
        once("hop_left", 7, 0xF3790), once("hop_left_end", 8, 0xF3B40),
        once("hop_right", 7, 0xF57A0), once("hop_right_end", 8, 0xF5B50),
        once("charge_start_right", 11, 0x10A4A0),
        once("fwd_combo_end_r", 19, 0x6AF40), once("right_combo_end_r", 15, 0x630F0),
        once("left_combo_end_r", 19, 0x64240), once("stab_combo_end_r", 32, 0x6BE00),
        once("spin_end_r", 14, 0x6D6A0),
        once("backflip_end_r", 12, 0xF9490), once("hop_left_end_l", 8, 0xF3F70), once("hop_right_end_r", 8, 0xF5F80),
        AnimSpec { name: "charge_walk", frame_count: 21, offset: 0x10C420, loop_: true },
        AnimSpec { name: "charge_side_walk", frame_count: 21, offset: 0x1093D0, loop_: true },
    ]
}

/// The steep-slope slide (`Player_HandleSlopes`' `sSlopeSlideAnims`, then `PLAYER_ANIMGROUP_down_slope_slip_end` and `_up_slope_slip_end`
/// of `Player_Action_SlideOnSlope`), in the order `game/src/player_slope.rs` indexes them from bank clip 83: the two slip loops, then each
/// end clip as animation types 0 (`_free`), 1 and 2 (plain) and 3 (`_long`) play it. Frame counts and offsets are `link_animetion.xml`'s.
pub fn slope_slip_specs() -> Vec<AnimSpec> {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    let cycle = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: true };
    vec![
        cycle("down_slope_slip", 10, 0x16EA70),
        cycle("up_slope_slip", 10, 0x1C0CF0),
        once("down_slope_slip_end_free", 19, 0x16F9B0),
        once("down_slope_slip_end", 19, 0x16EFB0),
        once("down_slope_slip_end_long", 19, 0x1703B0),
        once("up_slope_slip_end_free", 19, 0x1C1C30),
        once("up_slope_slip_end", 19, 0x1C1230),
        once("up_slope_slip_end_long", 19, 0x1C2630),
    ]
}

/// Link kicks a chest's lid open (`gPlayerAnim_link_normal_box_kick`, played once at speed 1 by z_player.c's chest branch of
/// `Player_ActionHandler_2` for a short opening): the universal clip bank's clip 91. Frame count and offset are `link_animetion.xml`'s.
pub fn box_kick_spec() -> AnimSpec {
    AnimSpec { name: "box_kick", frame_count: 50, offset: 0x1556C0, loop_: false }
}

/// Link recoils from a blade that bounced off a hard collider (z_player.c `func_80842D20`'s `D_808545CC`, played once by
/// `Player_AnimPlayOnceAdjusted`): `gPlayerAnim_link_fighter_rebound`, and `_reboundR` under a hostile lock-on. The `_long` pair is the
/// two-handed weapons' (`Player_HoldsTwoHandedWeapon`), which child Link never holds. The universal clip bank's clips 92 and 93; frame
/// counts and offsets are `link_animetion.xml`'s.
pub fn rebound_specs() -> [AnimSpec; 2] {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    [once("rebound", 11, 0x10CF20), once("reboundR", 11, 0x10D4F0)]
}

fn clip_bank_from(rom: &Rom, anims: Vec<AnimSpec>) -> Option<Vec<u8>> {
    let mut model = build_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame)?;
    model.anims = anims;
    let data = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    model.frame_data = model.anims.iter().map(|spec| extract_animation(&data, spec)).collect();
    for mesh in &mut model.meshes { *mesh = Chunk::default(); }
    for normals in &mut model.normals { normals.clear(); }
    for materials in &mut model.face_materials { materials.clear(); }
    model.textures.clear(); model.tex_truth.clear(); model.swaps.clear(); model.faces.clear();
    Some(model.to_bytes())
}

/// The eight surface-swimming clips (`link_swimer_*`), in the order `game/src/player_swim.rs` indexes them (swim_wait, swim, back_swim, rside_swim, lside_swim,
/// land2swim_wait, wait2swim_wait, swim_15step_up): 285 frames, 38 KB. the universal clip bank has them at indices 33 to 40.
pub fn swim_anim_specs() -> Vec<AnimSpec> {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    let cycle = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: true };
    vec![
        cycle("swim_wait", 46, 0x2143B0),
        cycle("swim", 29, 0x2073C0),
        cycle("back_swim", 39, 0x205120),
        cycle("rside_swim", 34, 0x203F50),
        cycle("lside_swim", 34, 0x202D80),
        once("land2swim_wait", 27, 0x206590),
        once("wait2swim_wait", 10, 0x215BD0),
        once("swim_15step_up", 66, 0x2082F0),
    ]
}

/// The dive's two clips (`gPlayerAnim_link_swimer_swim_deep_start` 50 frames, `_deep_end` 32; link_animetion 0x20C0C0 and 0x20B000), in the order
/// `game/src/player_dive.rs` indexes them. A bank of their own: the rooms where Link can dive carry it in their bundle, so the universal clip bank
/// every scene keeps does not grow.
pub fn build_dive_bank(rom: &Rom) -> Option<Vec<u8>> {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    clip_bank_from(rom, vec![once("swim_deep_start", 50, 0x20C0C0), once("swim_deep_end", 32, 0x20B000)])
}

/// `clink_normal_climb_startB` (50 frames, ROM offset 0x37260 of the animation file): the descent from the top of a ladder (wall type 3). No bank has it yet;
/// the universal clip bank has it at index 41.
pub fn climb_start_b_spec() -> AnimSpec {
    AnimSpec { name: "climb_start_b", frame_count: 50, offset: 0x37260, loop_: false }
}

/// The opening clips of Link's House the wake-up cutscene plays after the turn-over (`gPlayerAnim_clink_op3_okiagari`,
/// 365 frames, cue 30; `gPlayerAnim_clink_op3_tatiagari`, 110 frames, cue 31; the two waits between them). Skeleton and frame data only, as the door-surprise bank.
pub fn build_opening_bank(rom: &Rom) -> Option<Vec<u8>> {
    Some(opening_bank_model(rom)?.to_bytes())
}

/// The opening bank before serialisation (the host test reads its clip table).
fn opening_bank_model(rom: &Rom) -> Option<SkmBuild> {
    let mut model = build_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame)?;
    model.anims = vec![
        AnimSpec { name: "okiagari", frame_count: 365, offset: 0x3_C200, loop_: false },
        AnimSpec { name: "tatiagari", frame_count: 110, offset: 0x4_8110, loop_: false },
        // The two waiting loops the cutscene plays between the clips (`gPlayerAnim_clink_op3_wait2` and `_wait3`, 30 frames each).
        AnimSpec { name: "wait2", frame_count: 30, offset: 0x4_E490, loop_: true },
        AnimSpec { name: "wait3", frame_count: 30, offset: 0x4_F450, loop_: true },
    ];
    let data = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    model.frame_data = model.anims.iter().map(|a| extract_animation(&data, a)).collect();
    for mesh in &mut model.meshes { *mesh = Chunk::default(); }
    for normals in &mut model.normals { normals.clear(); }
    for materials in &mut model.face_materials { materials.clear(); }
    model.textures.clear(); model.tex_truth.clear(); model.swaps.clear(); model.faces.clear();
    Some(model)
}

/// Native PLAYER_CSACTION_2, played when the first dungeon shutter bars behind Link, and (clip 1) Link throwing a Deku Nut
/// (`gPlayerAnim_link_normal_light_bom`), which the Deku Tree plays where Link throws one himself (`held_items::Nut`).
/// Skeleton and frame data only; the resident child mesh and atlas are reused.
pub fn build_door_surprise_bank(rom: &Rom) -> Option<Vec<u8>> {
    pose_clip_bank(rom, vec![
        AnimSpec { name: "door_surprise", frame_count: 46, offset: 0xC26C0, loop_: false },
        AnimSpec { name: "nut_throw", frame_count: 12, offset: 0x1A15E0, loop_: false },
        // Camera_Demo5, PLAYER_CSACTION_69. The Tree shutter queues a 30-tick shot in front of its own.
        // One frame per tick (2/3 speed times 3/2). The other 42 frames never play in this shot.
        AnimSpec { name: "hatto", frame_count: 30, offset: 0x12AD50, loop_: false },
    ])
}

/// The lair's own clips of Link, in the order `gohma_warp::Op::Pose` indexes them (`World::cs` - 2): the turn to look at Gohma (the
/// Deku Tree's door surprise clip), the Deku Nut throw and the blue warp. Only the lair reads it, so the Deku Tree's rooms do not carry them.
pub fn build_lair_link_bank(rom: &Rom) -> Option<Vec<u8>> {
    pose_clip_bank(rom, vec![
        AnimSpec { name: "door_surprise", frame_count: 46, offset: 0xC26C0, loop_: false },
        // Clip 1: Link throwing a Deku Nut (`gPlayerAnim_link_normal_light_bom`, Player_Action_8084E604), played by the lair.
        AnimSpec { name: "nut_throw", frame_count: 12, offset: 0x1A15E0, loop_: false },
        // Clip 2: Link looking down at himself rising in the blue warp (`gPlayerAnim_link_demo_warp`, PLAYER_CSACTION_11), played by the lair.
        AnimSpec { name: "demo_warp", frame_count: 70, offset: 0xDDA10, loop_: false },
    ])
}

/// The Great Deku Tree's ending: child Link's poses under its player cues (`sCueToCsActionMap`, the `sCsActionEntries` rows, z_player.c),
/// in this order: cue 11 `PLAYER_CSACTION_17` gPlayerAnim_clink_demo_standup_wait (looped), cue 10 `_16` clink_demo_standup, cue 8
/// `_14` clink_demo_get2 (holding the Emerald up), cue 9 `_15` clink_demo_get3 (each played once and held), and last the blue warp's
/// arrival, which plays before them: gPlayerAnim_link_okarina_warp_goal (`Player_StartMode_BlueWarp`, `Player_Action_BlueWarpArrive`). link_animetion.xml offsets.
pub fn build_ending_link_bank(rom: &Rom) -> Option<Vec<u8>> {
    pose_clip_bank(rom, ending_link_specs())
}

/// The ending bank's clips, in the order `game/src/ending.rs` indexes them (`link_pose`, `CLIP_WARP_GOAL`).
fn ending_link_specs() -> Vec<AnimSpec> {
    vec![
        AnimSpec { name: "standup_wait", frame_count: 30, offset: 0x30860, loop_: true },
        AnimSpec { name: "standup", frame_count: 78, offset: 0x2DF80, loop_: false },
        AnimSpec { name: "get2", frame_count: 20, offset: 0x1F830, loop_: false },
        AnimSpec { name: "get3", frame_count: 20, offset: 0x202B0, loop_: false },
        AnimSpec { name: "okarina_warp_goal", frame_count: 45, offset: 0x1F85F0, loop_: false },
    ]
}

/// Saria's farewell: child Link's poses under its player cues (`sCueToCsActionMap`, `D_80854B18` and `D_80854E50`, z_player.c), in the
/// order `game/src/farewell.rs` indexes them (`link_pose`): cue 3 `PLAYER_CSACTION_5` link_demo_bikkuri; cue 17 `_26` okarina_start,
/// then okarina_swing (`func_80851D2C`, update type 17); cue 66 `_72` om_get_mae, then om_get (`func_808526EC`); cue 67 `_73`
/// nw_modoru (then the body bank's sude_nwait); cue 40 `_48` clink_demo_koutai, then koutai_wait (`func_80852450`). With each frame's
/// face byte (`Player_DrawImpl`'s eyes and mouth: om_get shuts his eyes). link_animetion.xml offsets.
pub fn build_farewell_link_bank(rom: &Rom) -> Option<Vec<u8>> {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    let cycle = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: true };
    let anims = vec![
        once("demo_bikkuri", 20, 0xAE270),
        once("okarina_start", 12, 0x1A6C10),
        cycle("okarina_swing", 68, 0x1A7260),
        once("om_get_mae", 50, 0x262A70),
        cycle("om_get", 30, 0x261AB0),
        once("nw_modoru", 20, 0x25EB80),
        once("demo_koutai", 35, 0x246D0),
        cycle("demo_koutai_wait", 20, 0x26650),
    ];
    let mut model = build_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame)?;
    let data = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    model.frame_data = anims.iter().map(|a| extract_animation(&data, a)).collect();
    model.faces = anims.iter().map(|a| extract_faces(&data, a)).collect();
    model.anims = anims;
    for mesh in &mut model.meshes { *mesh = Chunk::default(); }
    for normals in &mut model.normals { normals.clear(); }
    for materials in &mut model.face_materials { materials.clear(); }
    model.textures.clear(); model.tex_truth.clear(); model.swaps.clear();
    Some(model.to_bytes())
}

/// Free play on the Fairy Ocarina (`Player_Action_8084E3C4`): gPlayerAnim_link_normal_okarina_start as the ocarina comes up, the
/// okarina_swing loop while Link plays, and okarina_end as it goes away (`func_8083A098` after OCARINA_MODE_04), in that order
/// (`game/src/scene_actors/ocarina.rs` indexes them), with each frame's face byte. link_animetion.xml offsets.
pub fn build_ocarina_bank(rom: &Rom) -> Option<Vec<u8>> {
    let anims = vec![
        AnimSpec { name: "okarina_start", frame_count: 12, offset: 0x1A6C10, loop_: false },
        AnimSpec { name: "okarina_swing", frame_count: 68, offset: 0x1A7260, loop_: true },
        AnimSpec { name: "okarina_end", frame_count: 12, offset: 0x1A65C0, loop_: false },
    ];
    let mut model = build_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame)?;
    let data = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    model.frame_data = anims.iter().map(|a| extract_animation(&data, a)).collect();
    model.faces = anims.iter().map(|a| extract_faces(&data, a)).collect();
    model.anims = anims;
    for mesh in &mut model.meshes { *mesh = Chunk::default(); }
    for normals in &mut model.normals { normals.clear(); }
    for materials in &mut model.face_materials { materials.clear(); }
    model.textures.clear(); model.tex_truth.clear(); model.swaps.clear();
    Some(model.to_bytes())
}

/// A bank of child Link pose clips only (no meshes or textures: the body bank draws them), for a scripted pose.
fn pose_clip_bank(rom: &Rom, anims: Vec<AnimSpec>) -> Option<Vec<u8>> {
    let mut model = build_skm(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame)?;
    model.anims = anims;
    let data = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    model.frame_data = model.anims.iter().map(|a| extract_animation(&data, a)).collect();
    for mesh in &mut model.meshes { *mesh = Chunk::default(); }
    for normals in &mut model.normals { normals.clear(); }
    for materials in &mut model.face_materials { materials.clear(); }
    model.textures.clear(); model.tex_truth.clear(); model.swaps.clear(); model.faces.clear();
    Some(model.to_bytes())
}

/// Small post-prologue bank: native child sword hand/sheath and action clips.
/// The original body and nightmare animation allocation are left unchanged.
pub fn build_sword_bank(rom: &Rom) -> Option<Vec<u8>> {
    let raw = build_link_bank(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame, Some(true))?.to_bytes();
    // The sword and the stick use the same hand bank. Keep every keyframe,
    // including the two ends of the blade window, and verify every channel
    // through the game's decoder before the bank can be published.
    let held = crate::clippack::pack_blob(&raw);
    match crate::clippack::compare(&raw, &held) {
        Ok(frames) => println!("Held weapon clips: {} -> {} bytes, {frames} frames verified", raw.len(), held.len()),
        Err(why) => {
            eprintln!("Held weapon clip mismatch: {why}");
            return None;
        }
    }
    let sheathed = build_link_bank(rom, SKELETON_DMA_FILE, LinkEquip::ChildNewGame, Some(false))?.to_bytes();
    let mut bytes = b"SWB1".to_vec();
    bytes.extend_from_slice(&(held.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&(sheathed.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&held);
    bytes.extend_from_slice(&sheathed);
    Some(bytes)
}

// D_80854190's two-handed forward rows. The two end poses are distinct
// animations, chosen according to hostile focus at attack acceptance.
fn stick_strikes() -> [AnimSpec; 6] {
    let once = |name, frame_count, offset| AnimSpec { name, frame_count, offset, loop_: false };
    [
        once("fighter_Lnormal_kiru", 5, 0xEB870),
        once("fighter_Lnormal_kiru_end", 9, 0xEBB10),
        once("anchor_Lnormal_kiru_endR", 10, 0x60FD0),
        once("fighter_Lnormal_kiru_finsh", 8, 0xEBFD0),
        once("fighter_Lnormal_kiru_finsh_end", 11, 0xEC400),
        once("anchor_Lnormal_kiru_finsh_endR", 11, 0x61510),
    ]
}

fn build_link_bank(rom: &Rom, skeleton_dma: &str, equip: LinkEquip, sword: Option<bool>) -> Option<SkmBuild> {
    build_equipment_skm(rom, skeleton_dma, equip, &[], sword)
}

fn build_equipment_skm(rom: &Rom, skeleton_dma: &str, equip: LinkEquip,
    shield: &[(usize, u32)], sword: Option<bool>) -> Option<SkmBuild> {
    // The animations the runtime indexes, in this order:
    // 0 = idle, 1 = walk, 2 = run (switched by player movement), 3 = sleep,
    // 4 = wake (the new-game opening cutscene: child Link asleep / turning over),
    // 5 = riding (the title: Link's galloping pose on Epona, gPlayerAnim_link_uma
    //     fastrun). The riding joint angles apply to any Player skeleton.
    // 6.. = the on-foot gameplay set in the order `game/src/player.rs` indexes
    //       (turn, walk_end_l/r, landing_wait, landing, short_landing, roll, talk,
    //       talk_wait, hip_down, jump, run_jump, run_jump_end).
    let want = [
        "idle",
        "walk",
        "run",
        "sleep",
        "wake",
        "riding",
        "turn",
        "walk_end_l",
        "walk_end_r",
        "landing_wait",
        "landing",
        "short_landing",
        "roll",
        "talk",
        "talk_wait",
        "hip_down",
        "jump",
        "run_jump",
        "run_jump_end",
        "tunnel_start",
        "tunnel_end",
        "chest_open_child",
        "get_item_long",
        "get_item_short",
        "furimuki",
        "nwait",
        "fighter_wait_long",
        "fighter_walk_long",
        "fighter_run_long",
        "fidget_look",
        "fidget_stretch",
        "fidget_tunic",
        "fidget_tap",
        "fidget_heat1",
        "fidget_heat2",
    ];
    let mut anims: Vec<AnimSpec> = want
        .iter()
        .take(if skeleton_dma == "object_link_child" { want.len() } else { 19 })
        .filter_map(|n| ANIMATIONS.iter().find(|a| a.name == *n).copied())
        .collect();
    // Child Link never rides (the title's rider is adult Link, `CHUNK_ADULT_LINK`): his riding slot stays an empty clip so the
    // indices after it keep their numbers.
    if skeleton_dma == "object_link_child" {
        if let Some(riding) = anims.iter_mut().find(|a| a.name == "riding") {
            riding.frame_count = 0;
        }
    }
    // Equipment geometry follows the live Link pose; no duplicate animation
    // frames or body textures are needed for the buy/equip slice.
    if !shield.is_empty() { anims.clear(); }
    if let Some(held) = sword {
        anims = if held {
            vec![
                AnimSpec { name: "sword_draw_putaway", frame_count: 20, offset: 0x17_EBD0, loop_: false },
                AnimSpec { name: "sword_right", frame_count: 5, offset: 0x0F_43A0, loop_: false },
                AnimSpec { name: "sword_right_end", frame_count: 9, offset: 0x0F_4640, loop_: false },
                AnimSpec { name: "sword_forward", frame_count: 5, offset: 0x104600, loop_: false },
                AnimSpec { name: "sword_forward_end", frame_count: 8, offset: 0x1048A0, loop_: false },
                AnimSpec { name: "sword_forward_hostile_end", frame_count: 9, offset: 0x104CD0, loop_: false },
                AnimSpec { name: "sword_left", frame_count: 5, offset: 0xF63B0, loop_: false },
                AnimSpec { name: "sword_left_end", frame_count: 12, offset: 0xF6650, loop_: false },
                AnimSpec { name: "sword_left_hostile_end", frame_count: 18, offset: 0x638D0, loop_: false },
                AnimSpec { name: "sword_stab", frame_count: 4, offset: 0x105EC0, loop_: false },
                AnimSpec { name: "sword_stab_end", frame_count: 9, offset: 0x1060E0, loop_: false },
                AnimSpec { name: "sword_stab_hostile_end", frame_count: 9, offset: 0x6B940, loop_: false },
                AnimSpec { name: "sword_right_hostile_end", frame_count: 8, offset: 0x62CC0, loop_: false },
            ]
        } else { Vec::new() };
        if held { anims.extend(stick_strikes()); }
    }

    // ── Load the DMA files and bind N64 segments ──
    let obj = rom.file_by_name(skeleton_dma).ok()?;
    let anim_file = rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
    let keep = rom.file_by_name(KEEP_DMA_FILE).ok();

    // Parse the skeleton from the raw object bytes (pointers are seg-6 relative).
    let mut limbs = parse_skeleton(&obj)?;
    apply_equip(&mut limbs, equip);
    if !shield.is_empty() {
        for (i, limb) in limbs.iter_mut().enumerate() {
            limb.dl_near = shield.iter().find(|p| p.0 == i).map_or(0, |p| 0x0600_0000 | p.1);
        }
    }
    if let Some(held) = sword {
        for (index, limb) in limbs.iter_mut().enumerate() {
            limb.dl_near = match (held, index) {
                (true, LIMB_L_HAND) => 0x0601_3F38,
                (true, LIMB_R_HAND) => 0x0601_4320,
                (true, LIMB_SHEATH) => 0x0601_5408,
                (false, LIMB_SHEATH) => 0x0601_5248,
                _ => 0,
            };
        }
    }

    // ── Extract each limb's mesh by walking its near display list ──
    //
    // The DL walker resolves through `Segments`. Mirror extract_skeleton.py's
    // segment map: 6 = object, 8 = eyes (object base), 9 = mouth (object+0x4000),
    // 4 = gameplay_keep, 12 = a no-op cull DL so weapon-show branches return.
    let mut segs = Segments::new();
    segs.set(6, obj.clone());
    segs.set(8, obj.clone());
    if obj.len() > 0x4000 {
        segs.set(9, obj[0x4000..].to_vec());
    }
    if let Some(k) = keep {
        segs.set(4, k);
    }
    // G_ENDDL only: a branch into segment 12 returns immediately.
    segs.set(12, vec![0xDF, 0, 0, 0, 0, 0, 0, 0]);

    let setup = match skeleton_dma {
        "object_link_child" => DrawSetup { high:0x182C10,low:0xC8112078,
            prim:0xFFFFFFFF,env:0x1E691B00,combine:[0xFC127E03,0xFF0FF3FF] },
        "object_link_boy" => DrawSetup { high:0x182C10,low:0xC8112078,
            prim:0x000000FF,env:0x1E691B00,combine:[0xFC127E03,0xFF0FF3FF] },
        _ => { eprintln!("skm: no bound draw setup for {skeleton_dma}"); return None; }
    };
    let (limb_meshes, normals, textures, tex_truth, face_materials) =
        extract_meshes(&segs, &limbs, TextureTintMode::LinkTunic, setup);
    let swaps = link_face_swaps(&obj, &tex_truth, &textures);

    // ── Decode each animation's frame run ──
    let frame_data: Vec<Vec<u8>> = anims
        .iter()
        .map(|a| extract_animation(&anim_file, a))
        .collect();
    // Each frame's face byte (the two bytes after the limb rotations): eyes and mouth textures `Player_DrawImpl` selects.
    let faces: Vec<Vec<u8>> = anims.iter().map(|a| extract_faces(&anim_file, a)).collect();

    Some(SkmBuild {
        limbs,
        meshes: limb_meshes,
        face_materials,
        normals,
        anims,
        frame_data,
        textures,
        tex_truth,
        swaps,
        faces,
    })
}

/// Extract a standard OoT flex actor skeleton + one OoT AnimationHeader into an
/// SKM blob. Unlike [`extract_skm`], which is Link-specific and reads the packed
/// `link_animetion` frame blob, this path follows a decomp skeleton offset and a
/// regular object-local animation header. It is used by cutscene actors such as
/// En_Viewer's young Ganondorf horseback model.
pub fn extract_actor_skm(
    rom: &Rom,
    skeleton_dma: &str,
    skel_header_off: usize,
    anim_dma: &str,
    anim_offsets: &[usize],
    options: &ActorSkmOptions,
) -> Option<Vec<u8>> {
    build_actor_skm(rom, skeleton_dma, skel_header_off, anim_dma, anim_offsets, options)
        .map(|b| b.to_bytes())
}

/// [`extract_actor_skm`] that keeps the intermediate [`SkmBuild`].
pub fn build_actor_skm(
    rom: &Rom,
    skeleton_dma: &str,
    skel_header_off: usize,
    anim_dma: &str,
    anim_offsets: &[usize],
    options: &ActorSkmOptions,
) -> Option<SkmBuild> {
    let obj = rom.file_by_name(skeleton_dma).ok()?;
    let anim_obj = rom.file_by_name(anim_dma).ok()?;
    let mut limbs = parse_skeleton_at(&obj, skel_header_off)?;
    if limbs.len() > 32 && !options.allow_large {
        eprintln!(
            "skm: actor skeleton has {} limbs; runtime Pose cap is 32",
            limbs.len()
        );
        return None;
    }
    let rom_limbs = limbs.len();
    apply_actor_overrides(&mut limbs, options);
    let mut tail = 0usize;
    while limbs.get(tail).map_or(false, |l| l.sibling != 0xFF) { tail = limbs[tail].sibling as usize; }
    for &dl in &options.extra_limb_dls {
        let index = limbs.len();
        if index >= 32 || limbs.is_empty() { eprintln!("skm: too many limbs"); return None; }
        limbs[tail].sibling = index as u8;
        limbs.push(Limb { joint: [0; 3], child: 0xFF, sibling: 0xFF, dl_near: 0x0600_0000 | dl as u32, matrix: true });
        tail = index;
    }
    let mut alternates = Vec::new();
    for &(limb, dl) in &options.limb_alternates {
        let index = limbs.len();
        if index >= 32 || limb == 0 || limb > rom_limbs { eprintln!("skm: bad limb alternate {limb}"); return None; }
        limbs[tail].sibling = index as u8;
        limbs.push(Limb { joint: [0; 3], child: 0xFF, sibling: 0xFF, dl_near: 0x0600_0000 | dl as u32, matrix: false });
        tail = index;
        alternates.push((index, limb - 1));
    }

    let mut segs = Segments::new();
    segs.set(6, obj.clone());
    let mut bound = [false; 16];
    bound[6] = true;
    for &(seg, off) in &options.segment_offsets {
        if let Some(slice) = obj.get(off..) {
            segs.set(seg, slice.to_vec());
            bound[seg & 0x0F] = true;
        }
    }
    for &(seg, rgba) in &options.env_segments {
        segs.set(
            seg,
            vec![0xFB, 0, 0, 0, rgba[0], rgba[1], rgba[2], rgba[3], 0xDF, 0, 0, 0, 0, 0, 0, 0],
        );
        bound[seg & 0x0F] = true;
    }
    for &seg in &options.empty_segments {
        segs.set(seg, vec![0xDF, 0, 0, 0, 0, 0, 0, 0]);
        bound[seg & 0x0F] = true;
    }
    if !bound[8] {
        segs.set(8, obj.clone());
    }
    if !bound[9] {
        segs.set(9, obj.clone());
    }
    segs.set(12, vec![0xDF, 0, 0, 0, 0, 0, 0, 0]);

    for (segment, file, offset) in &options.resource_segments {
        if *segment == 0 || *segment >= 16 || bound[*segment] { return None; }
        let bytes = rom.file_by_name(file).ok()?;
        segs.set(*segment, bytes.get(*offset..)?.to_vec());
        bound[*segment] = true;
    }
    let mut limb_resources = vec![0usize; limbs.len()];
    for &(limb, resource) in &options.limb_resources {
        let index = limb.checked_sub(1)?;
        if resource == 0 || resource >= 16 || !bound[resource]
            || *limb_resources.get(index)? != 0 { return None; }
        let entry = limbs.get_mut(index)?;
        entry.dl_near = (resource as u32) << 24 | (entry.dl_near & 0x00ff_ffff);
        segs.slice(entry.dl_near, 8)?;
        limb_resources[index] = resource;
    }
    let setup = options.draw_setup.or_else(|| {
        eprintln!("skm: actor recipe requires a bound external draw setup"); None
    })?;
    let mut overflow = options.split_limbs.then(Vec::new);
    let (mut limb_meshes, mut normals, mut textures, tex_truth, mut face_materials) =
        extract_meshes_with_resources(&segs, &limbs,
            if options.prefilter_tiling > 0 { TextureTintMode::UntintedPrefiltered(options.prefilter_tiling) } else { TextureTintMode::Untinted },
            setup, &limb_resources, &mut overflow, options.cutout);
    // An alternate's vertices were loaded under its own (rest) matrix: they follow the limb it stands in for. In-DL matrix loads
    // (stretched meshes) kept the tags of the limbs they named.
    for &(index, limb) in &alternates {
        for tag in limb_meshes[index].mtx.iter_mut().filter(|tag| usize::from(**tag) == index) {
            *tag = limb as u8;
        }
    }
    // Each overflow part becomes an appended root-sibling limb with no display list of its own (see `split_limbs`).
    for (limb, mesh, part_normals, materials) in overflow.unwrap_or_default() {
        let index = limbs.len();
        if index >= 32 { eprintln!("skm: too many limbs"); return None; }
        limbs[tail].sibling = index as u8;
        limbs.push(Limb { joint: [0; 3], child: 0xFF, sibling: 0xFF, dl_near: 0, matrix: false });
        tail = index;
        eprintln!("skm: limb {limb} continues in appended limb {index} ({} vertices, {} triangles)", mesh.verts.len(), mesh.tris.len());
        limb_meshes.push(mesh);
        normals.push(part_normals);
        face_materials.push(materials);
    }
    let mut anims = Vec::with_capacity(anim_offsets.len());
    let mut frame_data = Vec::with_capacity(anim_offsets.len());
    for &anim_off in anim_offsets {
        let (anim, mut frames) = extract_oot_animation(&anim_obj, anim_off, rom_limbs + 1)?;
        if limbs.len() > rom_limbs {
            // Zero joints (no translation, no rotation) for the appended limbs of every frame.
            let (from, to) = ((rom_limbs + 1) * 6, (limbs.len() + 1) * 6);
            let mut padded = Vec::with_capacity(frames.len() / from * to);
            for frame in frames.chunks(from) { padded.extend_from_slice(frame); padded.resize(padded.len() + to - from, 0); }
            frames = padded;
        }
        anims.push(anim);
        frame_data.push(frames);
    }

    let mut swaps = if let Some((file, segment, offsets)) = &options.resource_eyes {
        if *segment == 0 || *segment >= 16 || !bound[*segment] { return None; }
        let eye_object = rom.file_by_name(file).ok()?;
        eye_swaps_for_segment(&eye_object, &tex_truth, &textures, offsets, *segment)
    } else {
        eye_swaps_at(&obj, &tex_truth, &textures, &options.eye_alternates)
    };
    if (!options.eye_alternates.is_empty() || options.resource_eyes.is_some()) && swaps.is_empty() {
        eprintln!("skm: requested actor eye alternates could not be cooked");
        return None;
    }
    for (segment, offsets) in &options.face_swaps {
        let record = eye_swaps_for_segment(&obj, &tex_truth, &textures, offsets, *segment);
        if record.is_empty() {
            eprintln!("skm: face swap for segment {segment} could not be cooked");
            return None;
        }
        swaps.extend(record);
    }
    if options.resource_eyes.is_some() {
        // RGBA eyes can have different native unique-color counts. Fixed swap
        // slots need equal CLUT extents; pad unused entries, preserving indices,
        // every original color and the texture dimensions/depth.
        for (index, alternates) in &mut swaps {
            let colors = if textures[*index].format == 0 { 16 } else { 256 };
            textures[*index].clut.resize(colors, 0);
            for alternate in alternates {
                if alternate.clut.len() > colors { return None; }
                alternate.clut.resize(colors, 0);
            }
        }
    }
    Some(SkmBuild {
        limbs,
        meshes: limb_meshes,
        face_materials,
        normals,
        anims,
        frame_data,
        textures,
        tex_truth,
        swaps,
        faces: Vec::new(),
    })
}

/// Original animated head plus independently transformed leaves, three stem
/// sections and stick drop. Static pieces use a one-node SKM mesh container so
/// the same native vertex/material walker preserves normals and face states.
/// Their node is an identity storage frame, not a replacement actor skeleton.
pub fn build_dekubaba_bank(rom: &Rom) -> Option<Vec<u8>> {
    let setup = DrawSetup { high: 0x00182C10, low: 0xC8112078,
        prim: 0xFFFFFFFF, env: 0x000000FF, combine: [0xFC127E03, 0xFF0FF3FF] };
    let mut options = ActorSkmOptions::default();
    options.draw_setup = Some(setup);
    let body = build_actor_skm(rom, "object_dekubaba", 0x2A40,
        "object_dekubaba", &[0x208, 0x2B8], &options)?;
    println!("Deku Baba body: {}", body.describe());
    let mut parts = vec![body.to_bytes()];
    let mut segments = Segments::new();
    segments.set(6, rom.file_by_name("object_dekubaba").ok()?);
    for (name, offset) in [("leaves", 0x10F0), ("stem-top", 0x1330),
        ("stem-middle", 0x1628), ("stem-base", 0x1828), ("stick", 0x3070)] {
        let limbs = vec![Limb { joint: [0; 3], child: 0xFF, sibling: 0xFF,
            dl_near: 0x06000000 | offset, matrix: true }];
        let (meshes, normals, textures, tex_truth, face_materials) =
            extract_meshes(&segments, &limbs, TextureTintMode::Untinted, setup);
        if meshes[0].tris.is_empty() { return None; }
        let part = SkmBuild { limbs, meshes, normals, textures, tex_truth,
            face_materials, anims: Vec::new(), frame_data: Vec::new(), swaps: Vec::new(), faces: Vec::new() };
        println!("Deku Baba {name} DL0x{offset:X}: {}", part.describe());
        parts.push(part.to_bytes());
    }
    let mut bytes = Vec::from(&b"DBB1"[..]);
    for part in &parts {
        if part.len() % 4 != 0 { return None; }
        bytes.extend_from_slice(&u32::try_from(part.len()).ok()?.to_le_bytes());
    }
    for part in &parts { bytes.extend_from_slice(part); }
    // Explicit asset-bank bound, never truncate geometry to meet it.
    if bytes.len() > 65536 { return None; }
    Some(bytes)
}

/// Child Link's eye textures live in the object at 0x0000 (open, the one the head DL
/// samples through segment 8), 0x0800 (half) and 0x1000 (closed); `Player_DrawImpl`
/// points segment 8 at one of them per frame. Cook the two other states as same-size,
/// same-depth alternates of the open eye's texture so the runtime can swap the texels.
fn eye_swaps(obj: &[u8], truth: &[TruthTex], textures: &[Ps1Texture]) -> Vec<(usize, Vec<Ps1Texture>)> {
    eye_swaps_at(obj, truth, textures, &[0x0800, 0x1000])
}

fn eye_swaps_at(obj: &[u8], truth: &[TruthTex], textures: &[Ps1Texture], offsets: &[usize]) -> Vec<(usize, Vec<Ps1Texture>)> {
    eye_swaps_for_segment(obj, truth, textures, offsets, 8)
}

fn eye_swaps_for_segment(obj: &[u8], truth: &[TruthTex], textures: &[Ps1Texture], offsets: &[usize], segment: usize) -> Vec<(usize, Vec<Ps1Texture>)> {
    if offsets.is_empty() {
        return Vec::new();
    }
    let eye_addr = (segment as u32) << 24;
    let Some(ei) = truth.iter().position(|t| t.timg_addr == eye_addr && (t.fmt == FMT_CI || t.fmt == FMT_RGBA)) else {
        return Vec::new();
    };
    let (t, base) = (&truth[ei], &textures[ei]);
    let mut alts = Vec::new();
    for &off in offsets {
        let Some(tail) = obj.get(off..) else { return Vec::new() };
        let mut segs = Segments::new();
        segs.set(6, obj.to_vec());
        segs.set(segment, tail.to_vec());
        let info = TexInfo {
            timg_addr: t.timg_addr,
            fmt: t.fmt,
            siz: t.siz,
            width: t.width,
            height: t.height,
            tlut_addr: t.tlut_addr,
            wrap_s: t.wrap_s,
            wrap_t: t.wrap_t,
            needs_alpha: false,
            no_prefilter: false,
            baked: None,
        };
        let alt = convert_tinted(&info, &segs, None);
        if alt.width != base.width || alt.height != base.height || alt.format != base.format {
            return Vec::new();
        }
        alts.push(alt);
    }
    println!("  eye swaps: texture {ei} ({}x{} {}) + {} alternates", base.width, base.height, if base.format == 0 { "4bpp" } else { "8bpp" }, alts.len());
    vec![(ei, alts)]
}

fn apply_actor_overrides(limbs: &mut [Limb], options: &ActorSkmOptions) {
    for &limb_1based in &options.hide_limbs {
        let Some(idx) = limb_1based.checked_sub(1) else {
            continue;
        };
        if let Some(limb) = limbs.get_mut(idx) {
            limb.dl_near = 0;
        }
    }
    for &(limb_1based, dl_off) in &options.dl_overrides {
        let Some(idx) = limb_1based.checked_sub(1) else {
            continue;
        };
        if let Some(limb) = limbs.get_mut(idx) {
            limb.dl_near = 0x0600_0000 | (dl_off as u32 & 0x00FF_FFFF);
            limb.matrix = true;
        }
    }
}

// ── Skeleton parse ───────────────────────────────────────────────────────────

/// Locate a `FlexSkeletonHeader` in the object by scanning: a seg-6 limb-table
/// pointer at +0x00, `NUM_LIMBS` at +0x04, and EVERY limb entry the table points
/// at also resolving to seg-6. Strong enough to uniquely find `gLinkChildSkel`
/// (whose file offset isn't in our shallow decomp). The known adult offset
/// [`SKEL_HEADER_OFF`] is tried first as a fast path.
fn find_skel_header(obj: &[u8]) -> Option<usize> {
    let seg6_ok = |ptr: u32| (ptr >> 24) == 6 && ((ptr & 0x00FF_FFFF) as usize) + 4 <= obj.len();
    let valid = |o: usize| -> bool {
        if o + 12 > obj.len() || obj[o + 4] as usize != NUM_LIMBS {
            return false;
        }
        let tbl = be_u32(obj, o);
        if !seg6_ok(tbl) {
            return false;
        }
        let base = (tbl & 0x00FF_FFFF) as usize;
        if base + NUM_LIMBS * 4 > obj.len() {
            return false;
        }
        (0..NUM_LIMBS).all(|i| seg6_ok(be_u32(obj, base + i * 4)))
    };
    if valid(SKEL_HEADER_OFF) {
        return Some(SKEL_HEADER_OFF);
    }
    (0..obj.len().saturating_sub(12))
        .step_by(4)
        .find(|&o| valid(o))
}

/// Read the `FlexSkeletonHeader` and the limb table it points at. Pointers are
/// segment-6 addresses resolved straight against the object bytes.
fn parse_skeleton(obj: &[u8]) -> Option<Vec<Limb>> {
    let hdr = find_skel_header(obj).or_else(|| {
        eprintln!(
            "skm: no FlexSkeletonHeader ({} limbs) found in object",
            NUM_LIMBS
        );
        None
    })?;
    parse_skeleton_at(obj, hdr)
}

fn parse_skeleton_at(obj: &[u8], hdr: usize) -> Option<Vec<Limb>> {
    if hdr + 8 > obj.len() {
        eprintln!("skm: skeleton header offset {hdr:#x} is out of range");
        return None;
    }
    // FlexSkeletonHeader { void** segment; u8 limbCount; <pad>; u8 dListCount; }
    let limb_table_ptr = be_u32(obj, hdr);
    let limb_count = obj[hdr + 4] as usize;

    let limb_table_off = resolve_seg6(obj, limb_table_ptr).or_else(|| {
        eprintln!(
            "skm: cannot resolve limb table ptr {:#010x}",
            limb_table_ptr
        );
        None
    })?;

    let mut limbs = Vec::with_capacity(limb_count);
    for i in 0..limb_count {
        let entry = limb_table_off + i * 4;
        if entry + 4 > obj.len() {
            limbs.push(Limb {
                joint: [0; 3],
                child: 0xFF,
                sibling: 0xFF,
                dl_near: 0,
                matrix: false,
            });
            continue;
        }
        let ptr = be_u32(obj, entry);
        match resolve_seg6(obj, ptr) {
            None => limbs.push(Limb {
                joint: [0; 3],
                child: 0xFF,
                sibling: 0xFF,
                dl_near: 0,
                matrix: false,
            }),
            Some(lo) if lo + 12 <= obj.len() => {
                // LodLimb { Vec3s jointPos; u8 child; u8 sibling; Gfx* dLists[2]; }
                // StandardLimb has the same first 12 bytes, with a single DL at
                // +8, so this also covers generic cutscene flex actors.
                let jx = (be_s16(obj, lo) as i32 / MODEL_SCALE) as i16;
                let jy = (be_s16(obj, lo + 2) as i32 / MODEL_SCALE) as i16;
                let jz = (be_s16(obj, lo + 4) as i32 / MODEL_SCALE) as i16;
                let child = obj[lo + 6];
                let sibling = obj[lo + 7];
                // dLists[0] = near (used close up on PS1); dLists[1] = far.
                let dl_near = be_u32(obj, lo + 8);
                limbs.push(Limb {
                    joint: [jx, jy, jz],
                    child,
                    sibling,
                    dl_near,
                    matrix: dl_near != 0,
                });
            }
            Some(_) => limbs.push(Limb {
                joint: [0; 3],
                child: 0xFF,
                sibling: 0xFF,
                dl_near: 0,
                matrix: false,
            }),
        }
    }
    Some(limbs)
}

/// Resolve a segment-6 pointer to a file offset, if it is seg 6 and in range.
fn resolve_seg6(obj: &[u8], addr: u32) -> Option<usize> {
    let seg = (addr >> 24) & 0x0F;
    let off = (addr & 0x00FF_FFFF) as usize;
    if seg == 6 && off < obj.len() {
        Some(off)
    } else {
        None
    }
}

// ── Mesh extraction (per limb, via the F3DEX2 walker) ────────────────────────

/// Build the flex matrix-array `slot -> limb` map. OoT's `SkelAnime_DrawFlexOpa`
/// allocates one matrix slot per limb that has a display list, filled in
/// pre-order DFS (a limb, then its child subtree, then its sibling subtree --
/// the same order our `Pose` recurses). A limb's DL then references these slots
/// via G_MTX (seg 0xD) to borrow other limbs' transforms. Returns `map` where
/// `map[slot]` is the limb index.
fn build_slot_map(limbs: &[Limb]) -> Vec<u8> {
    fn dfs(limbs: &[Limb], i: usize, map: &mut Vec<u8>, depth: u8) {
        if depth > 32 || i >= limbs.len() {
            return;
        }
        if limbs[i].matrix {
            map.push(i as u8);
        }
        let (child, sibling) = (limbs[i].child, limbs[i].sibling);
        if child != 0xFF {
            dfs(limbs, child as usize, map, depth + 1);
        }
        if sibling != 0xFF {
            dfs(limbs, sibling as usize, map, depth + 1);
        }
    }
    let mut map = Vec::new();
    dfs(limbs, 0, &mut map, 0);
    map
}

/// Limb indices in the engine's draw order (pre-order DFS from limb 0, child
/// subtree before sibling), every limb once. Unreachable limbs are appended.
fn draw_order(limbs: &[Limb]) -> Vec<usize> {
    fn dfs(limbs: &[Limb], i: usize, out: &mut Vec<usize>, depth: u8) {
        if depth > 64 || i >= limbs.len() || out.contains(&i) {
            return;
        }
        out.push(i);
        if limbs[i].child != 0xFF {
            dfs(limbs, limbs[i].child as usize, out, depth + 1);
        }
        if limbs[i].sibling != 0xFF {
            dfs(limbs, limbs[i].sibling as usize, out, depth + 1);
        }
    }
    let mut out = Vec::with_capacity(limbs.len());
    if !limbs.is_empty() {
        dfs(limbs, 0, &mut out, 0);
    }
    for i in 0..limbs.len() {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

/// Walk every limb's near display list and return one mesh chunk per limb plus
/// the deduplicated texture set shared across all limbs.
///
/// This is a self-contained F3DEX2 walker. It cannot reuse the room
/// `Extractor` directly (that crate's per-DL walk is private and the rules
/// forbid editing `dl.rs`), so it re-implements the same state machine the
/// Python `extract_skeleton.py` uses -- the simpler limb-mesh path the task
/// allows. It produces the same `model::{Chunk, Tri, ...}` and decodes textures
/// through the shared `texture::convert`, so the on-disk bytes match the
/// existing Python output. The texture table is shared across all limbs so SKM
/// `tex_id`s index one global list.
fn extract_meshes(
    segs: &Segments,
    limbs: &[Limb],
    tint_mode: TextureTintMode,
    setup: DrawSetup,
) -> (Vec<Chunk>, Vec<Vec<Option<[i8; 3]>>>, Vec<Ps1Texture>, Vec<TruthTex>, Vec<Vec<u32>>) {
    extract_meshes_with_resources(segs, limbs, tint_mode, setup, &[], &mut None, false)
}

fn extract_meshes_with_resources(
    segs: &Segments,
    limbs: &[Limb],
    tint_mode: TextureTintMode,
    setup: DrawSetup,
    limb_resources: &[usize],
    overflow: &mut Option<Vec<(u8, Chunk, Vec<Option<[i8; 3]>>, Vec<u32>)>>,
    cutout: bool,
) -> (Vec<Chunk>, Vec<Vec<Option<[i8; 3]>>>, Vec<Ps1Texture>, Vec<TruthTex>, Vec<Vec<u32>>) {
    let mut lw = LimbWalker::new(segs);
    lw.split = overflow.is_some();
    lw.material = Some(MaterialState::new(setup));
    lw.slot_map = build_slot_map(limbs);
    // The env colour in force when the skeleton draw starts: `Player_DrawImpl`
    // issues `gDPSetEnvColor(sTunicColors[tunic])` right before
    // `SkelAnime_DrawFlexLod`; generic actors set theirs inside the limb DLs
    // (En_Ko branches into the seg 8/9 SETENVCOLOR stubs).
    lw.env_seed = match tint_mode {
        TextureTintMode::LinkTunic => [TINT_TUNIC.0, TINT_TUNIC.1, TINT_TUNIC.2, 0],
        TextureTintMode::Untinted | TextureTintMode::UntintedPrefiltered(_) => [255, 255, 255, 255],
    };
    lw.env = lw.env_seed;
    let mut meshes: Vec<Chunk> = (0..limbs.len()).map(|_| Chunk::default()).collect();
    let mut normals: Vec<Vec<Option<[i8; 3]>>> = vec![Vec::new(); limbs.len()];
    let mut face_materials: Vec<Vec<u32>> = vec![Vec::new(); limbs.len()];
    // Walk the limbs in the order the engine draws them (pre-order DFS, child
    // before sibling -- `SkelAnime_DrawFlexLimbLod`) so RDP state carried from
    // one limb DL to the next (env colour, combiner) lands where it does on N64.
    for i in draw_order(limbs) {
        lw.cur_limb = i as u8;
        lw.resource_seg6 = limb_resources.get(i).copied().unwrap_or(0);
        meshes[i] = lw.extract_limb(limbs[i].dl_near);
        normals[i] = std::mem::take(&mut lw.mesh_normals);
        face_materials[i] = std::mem::take(&mut lw.mesh_materials);
    }
    if let Some(parts) = overflow.as_mut() {
        parts.append(&mut lw.overflow);
    }
    // Decode textures, folding the Kokiri-green env tint into Link's intensity
    // (I-format) tunic/hat/sleeve textures -- those, and only those, live in
    // gameplay_keep (segment 4). OoT tints exactly these via G_SETENVCOLOR; the
    // CI/RGBA face/eyes/metal textures carry their own colour and stay untinted.
    if cutout {
        for texture in &mut lw.textures { texture.needs_alpha = true; }
    }
    let tints = lw.tex_tints.clone();
    let tint_for = |i: usize| tints.get(i).copied().flatten();
    let textures: Vec<Ps1Texture> = lw
        .textures
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let opts = crate::texture::CookOpts {
                tint: tint_for(i), mips: false, prefilter: false, dither: if matches!(tint_mode, TextureTintMode::LinkTunic) { 0.5 } else { 0.0 } };
            match tint_mode {
                TextureTintMode::UntintedPrefiltered(passes) if crate::texture::tiles(t) && !t.no_prefilter => {
                    // The softened texels go in as the texture's baked RGBA, so the cook indexes them like any other.
                    let Some(mut rgba) = decode_rgba(t, segs, opts.tint) else { return crate::texture::cook(t, segs, &opts) };
                    let (w, h) = (t.width as usize, t.height as usize);
                    for _ in 0..passes {
                        rgba = crate::texture::prefilter_161(&rgba, w, h, matches!(t.wrap_s, 0 | 1), matches!(t.wrap_t, 0 | 1));
                    }
                    crate::texture::cook(&TexInfo { baked: Some(rgba), ..t.clone() }, segs, &opts)
                }
                _ => crate::texture::cook(t, segs, &opts),
            }
        })
        .collect();
    // The RDP-decoded truth of each texture (same tint), for the reference
    // renderer's "what should it look like" row.
    let tex_truth: Vec<TruthTex> = lw
        .textures
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let n = t.width as usize * t.height as usize;
            let rgba = decode_rgba(t, segs, tint_for(i)).unwrap_or_else(|| vec![[255, 0, 255, 255]; n]);
            TruthTex {
                width: t.width,
                height: t.height,
                rgba,
                wrap_s: t.wrap_s,
                wrap_t: t.wrap_t,
                timg_addr: t.timg_addr,
                tlut_addr: t.tlut_addr,
                fmt: t.fmt,
                siz: t.siz,
            }
        })
        .collect();
    (meshes, normals, textures, tex_truth, face_materials)
}

/// Per-skeleton F3DEX2 walker. One instance walks all limbs so the texture
/// table (and its dedup) is shared. RDP/RSP draw state is reset per limb.
struct LimbWalker<'a> {
    segs: &'a Segments,
    resource_seg6: usize,
    textures: Vec<TexInfo>,
    /// Parallel to `textures`: the env colour folded into the texture (an
    /// intensity texture drawn by a combiner that references ENVIRONMENT).
    tex_tints: Vec<Option<(u8, u8, u8)>>,
    tex_dedup: HashMap<(u32, u16, u16, u32, Option<(u8, u8, u8)>), u8>,
    material: Option<MaterialState>,
    material_tex_dedup: HashMap<SamplerKey, u8>,
    // Complete source keys stay distinct above. Only identical baked content
    // with the same source/swap identity and decoded sampler can share a slot.
    baked_tex_dedup: HashMap<(u32,u16,u16,u32,u8,u8,u8,u8,Vec<Rgba8>), u8>,
    mesh_materials: Vec<u32>,
    /// Texture bound by the last G_SETTILESIZE, resolved to an id lazily at
    /// triangle time (so an env colour / combiner set AFTER the texture load
    /// still applies): (timg, width, height, tlut, fmt, siz, cms, cmt).
    pending_tex: Option<PendingTex>,
    /// Current `G_SETENVCOLOR` RGBA and the value it resets to per limb.
    env: [u8; 4],
    env_seed: [u8; 4],
    /// Whether the active `G_SETCOMBINE` references ENVIRONMENT in a colour slot.
    combine_env: bool,

    // current limb's accumulating mesh + the G_VTX cache (slot -> local index).
    mesh: Chunk,
    /// Parallel to `mesh.verts`: the N64 normal when the vertex was read with
    /// `G_LIGHTING` on (its colour is then the baked shade), else `None`.
    mesh_normals: Vec<Option<[i8; 3]>>,
    /// Parallel to `mesh.verts`: the vertex's texel coordinate before any clamp
    /// (what the RSP computes at load; the texture it samples is only known at
    /// triangle time).
    mesh_texel: Vec<[i32; 2]>,
    /// Parallel to `mesh.verts`: a triangle has already fixed this vertex's coordinate
    /// to the one its texture needs; another coordinate needs a copy.
    mesh_fixed: Vec<bool>,
    /// Vertices re-issued with the clamped texel coordinate a triangle's own texture
    /// needs: `(source vertex, clamped u, clamped v)` to the copy's index.
    clamp_copies: HashMap<(u8, u8, u8), u8>,
    /// The limb's clamp-edge cut points (position, matrix limb) and the corners of the triangle each was cut from:
    /// a neighbour sharing that triangle's edge is split at the same point ([`close_cut_seams`]).
    cut_points: Vec<CutPoint>,
    cache: [Option<u8>; 64],
    /// Once a limb reaches the index limit, exact duplicates are reclaimed.
    compacted: bool,
    /// `ActorSkmOptions::split_limbs`, and the finished parts of the limbs that overflowed: `(limb, mesh, normals, face materials)`.
    split: bool,
    overflow: Vec<(u8, Chunk, Vec<Option<[i8; 3]>>, Vec<u32>)>,

    // RDP/RSP draw state (subset the limb DLs exercise).
    timg_addr: u32,
    tlut_addr: u32,
    t0_fmt: u8,
    t0_siz: u8,
    t0_cms: u8,
    t0_cmt: u8,
    t0_shift_s: u8,
    t0_shift_t: u8,
    cur_tex: u8,
    scale_s: u16,
    scale_t: u16,
    render_mode: u8,
    geom_mode: u32,
    prim: [u8; 4],

    /// Render tile (tile 0) `line`: 64-bit TMEM words per texture row. With the
    /// render tile's `siz` this recovers the loaded texture *width* (`line` is
    /// `ceil(width * bytes_per_texel / 8)`), independent of the larger render
    /// rectangle that G_SETTILESIZE may specify.
    t0_line: u16,
    /// Flex skeleton matrix tracking. `slot_map[k]` = the limb index whose matrix
    /// occupies matrix-array slot `k` (slots assigned in DrawFlex pre-order DFS to
    /// limbs with a near DL). `cur_limb` is the limb being walked (its matrix is
    /// the default); `cur_mtx` is the limb whose matrix is currently active (the
    /// engine loads `cur_limb`'s, then in-DL G_MTX (0xDA, seg 0xD) loads others to
    /// stretch meshes across joints -- z_skelanime.c:402).
    slot_map: Vec<u8>,
    cur_limb: u8,
    cur_mtx: u8,
    /// How a timg was loaded into TMEM, keyed by image address. Either an
    /// explicit rect (G_LOADTILE -> `Rect`) or a raw block count (G_LOADBLOCK ->
    /// `Block(loaded_16b_units)`; the texel/row split needs the render tile's
    /// `siz`/`line`, known only at G_SETTILESIZE). Consumed there to size a
    /// texture by what was *loaded*, not the (possibly larger) rendered rect.
    loaded: HashMap<u32, Loaded>,
}

/// A texture selected by G_SETTILESIZE, before its id is resolved.
/// Vertices a triangle cut along clamp edges may add: at most two cut points per triangle
/// edge and clamp line (12), the corners where two lines cross inside it (4), and clamped
/// copies of the pieces' corners.
const CLAMP_CUT_ROOM: usize = 40;

/// Segments an actor's Draw points at its face textures (EnSa_Draw: eyes 8 and 9, mouth
/// 0xA; Player_DrawImpl: eyes 8, mouth 9; EnMd_Draw: eyes 8; EnKo's head: eyes 0xA). Only
/// triangles of these textures are cut along clamp edges. Cutting every clamped texture
/// would match the RDP everywhere, but it pushes Mido's, adult Link's and the horse riders'
/// limbs past 255 vertices and grows most models by 10-30%; the other clamped textures are
/// small skin and cloth tiles where the pinned corners show far less.
const FACE_SEGMENTS: std::ops::RangeInclusive<u32> = 0x8..=0xD;

/// A triangle crossing a clamp edge is cut only when pinning its corners would move what
/// it draws by at least this much ([`LimbWalker::clamp_squeeze_error`]: mean RGB
/// difference summed over the three channels; one 15-bit colour step is 8). Below it
/// the texture is near-uniform where the triangle reaches past it (skin, cloth), and the
/// cut would only add vertices and triangles.
const CLAMP_CUT_MIN_ERROR: u32 = 16;

/// A clamp-edge cut point as made (rounded position, matrix limb) and the corners of the triangle it was cut from.
#[derive(Clone, Copy)]
struct CutPoint {
    pos: Vtx,
    mtx: u8,
    corners: [Vtx; 3],
}

/// Where `p` lies on the segment `a`..`b`: the fraction along it when `p` is within rounding of the open segment
/// (a cut point is the exact point rounded to whole units, so up to sqrt(3)/2 off the line), else `None`.
fn on_segment(p: Vtx, a: Vtx, b: Vtx) -> Option<f64> {
    let f3 = |v: Vtx| [f64::from(v.x), f64::from(v.y), f64::from(v.z)];
    let (p, a, b) = (f3(p), f3(a), f3(b));
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    if len2 < 1.0 {
        return None;
    }
    let f = ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1] + (p[2] - a[2]) * d[2]) / len2;
    let off = (0..3).map(|i| (a[i] + d[i] * f - p[i]).powi(2)).sum::<f64>();
    let margin = 0.5 / len2.sqrt();
    (f > margin && f < 1.0 - margin && off <= 0.75).then_some(f)
}

fn same_vtx(a: Vtx, b: Vtx) -> bool {
    (a.x, a.y, a.z) == (b.x, b.y, b.z)
}

/// Close the cracks clamp cuts open. A cut point lies on an edge of the triangle it was cut from; the triangle on the
/// other side of that edge (the skin round an eye, or an eye triangle left whole) still runs straight from corner to
/// corner, so the two meet at a T and the PS1 rasteriser leaves pinholes along the seam (dark dots round Saria's eyes
/// after c75ac17c). Each such neighbour in `mesh` is split at the cut point, with its own texture coordinate, colour
/// and normal interpolated along the edge (exact: the PS1 interpolates them linearly along an edge too), so both sides
/// end on the same vertex. Returns the number of vertices added.
fn close_cut_seams(
    mesh: &mut Chunk,
    normals: &mut Vec<Option<[i8; 3]>>,
    materials: &mut Vec<u32>,
    points: &[CutPoint],
    limb: u8,
) -> usize {
    let before = mesh.verts.len();
    let mut i = 0;
    while i < mesh.tris.len() {
        let t = mesh.tris[i];
        let ids = [t.v0, t.v1, t.v2];
        let at = |k: u8| mesh.verts[k as usize];
        let mut found = None;
        'edge: for e in 0..3 {
            let (a, b) = (at(ids[e]), at(ids[(e + 1) % 3]));
            for p in points {
                if ids.iter().any(|&k| same_vtx(at(k), p.pos)) {
                    continue;
                }
                // Only along the edge of the triangle the point was cut from: both ends lie on that edge (its corners,
                // or earlier cut points on it).
                let along = (0..3).any(|c| {
                    let (c0, c1) = (p.corners[c], p.corners[(c + 1) % 3]);
                    let on = |v: Vtx| same_vtx(v, c0) || same_vtx(v, c1) || on_segment(v, c0, c1).is_some();
                    on_segment(p.pos, c0, c1).is_some() && on(a) && on(b)
                });
                if !along {
                    continue;
                }
                if let Some(f) = on_segment(p.pos, a, b) {
                    found = Some((e, *p, f));
                    break 'edge;
                }
            }
        }
        let Some((e, p, f)) = found else {
            i += 1;
            continue;
        };
        let (ka, kb, kc) = (ids[e], ids[(e + 1) % 3], ids[(e + 2) % 3]);
        let Some(k) = seam_vertex(mesh, normals, ka, kb, f, p) else {
            eprintln!("SKM limb {limb}: no vertex left to close a clamp-cut seam (crack kept)");
            i += 1;
            continue;
        };
        let aligned = materials.len() == mesh.tris.len();
        assert!(aligned || materials.is_empty(), "face materials not parallel to the limb's triangles");
        // (a, b, c) becomes (a, k, c) and (k, b, c): the same winding. The first half is checked again for further
        // points on a..k.
        mesh.tris[i] = Tri { v0: ka, v1: k, v2: kc, ..t };
        mesh.tris.insert(i + 1, Tri { v0: k, v1: kb, v2: kc, ..t });
        if aligned {
            let word = materials[i];
            materials.insert(i + 1, word);
        }
    }
    mesh.verts.len() - before
}

/// The vertex at cut point `p` for a triangle whose edge `ka`..`kb` it splits at fraction `f`: that triangle's own
/// attributes interpolated along the edge, sharing an existing vertex when one is identical. `None` when the part has
/// no index left.
fn seam_vertex(mesh: &mut Chunk, normals: &mut Vec<Option<[i8; 3]>>, ka: u8, kb: u8, f: f64, p: CutPoint) -> Option<u8> {
    let (a, b) = (ka as usize, kb as usize);
    let lerp = |x: f64, y: f64| x + (y - x) * f;
    let lerp8 = |x: u8, y: u8| lerp(f64::from(x), f64::from(y)).round().clamp(0.0, 255.0) as u8;
    let (ca, cb) = (mesh.colors[a], mesh.colors[b]);
    let color = Rgba { r: lerp8(ca.r, cb.r), g: lerp8(ca.g, cb.g), b: lerp8(ca.b, cb.b), a: lerp8(ca.a, cb.a) };
    let (ua, ub) = (mesh.uvs[a], mesh.uvs[b]);
    let uv = Uv { u: lerp8(ua.u, ub.u), v: lerp8(ua.v, ub.v) };
    let normal = match (normals[a], normals[b]) {
        (Some(na), Some(nb)) => {
            Some(std::array::from_fn(|i| lerp(f64::from(na[i]), f64::from(nb[i])).round().clamp(-128.0, 127.0) as i8))
        }
        (na, nb) => na.or(nb),
    };
    let key = vertex_key(p.pos, color, uv, normal, p.mtx);
    let existing = (0..mesh.verts.len())
        .find(|&k| vertex_key(mesh.verts[k], mesh.colors[k], mesh.uvs[k], normals[k], mesh.mtx[k]) == key);
    if let Some(k) = existing {
        return Some(k as u8);
    }
    if mesh.verts.len() >= 255 {
        return None;
    }
    mesh.verts.push(p.pos);
    mesh.colors.push(color);
    mesh.uvs.push(uv);
    mesh.mtx.push(p.mtx);
    normals.push(normal);
    Some((mesh.verts.len() - 1) as u8)
}

/// A corner of a triangle piece while it is cut along clamp edges.
#[derive(Clone, Copy)]
struct CutVertex {
    /// The mesh vertex this corner is, or `None` for a cut point.
    source: Option<u8>,
    pos: [f64; 3],
    color: [f64; 4],
    normal: Option<[f64; 3]>,
    /// Texel coordinate before the clamp.
    texel: [f64; 2],
    mtx: u8,
}

impl CutVertex {
    fn same_point(&self, other: &CutVertex) -> bool {
        self.pos == other.pos && self.texel == other.texel
    }

    /// The point on the segment `self`..`other` where texel coordinate `axis` reaches
    /// `edge`. Computed from the endpoints in a fixed order (lower coordinate first), so
    /// the two triangles that share an edge get the same point.
    fn cut_towards(&self, other: &CutVertex, axis: usize, edge: f64) -> CutVertex {
        let (a, b) = if self.texel[axis] <= other.texel[axis] { (self, other) } else { (other, self) };
        let f = (edge - a.texel[axis]) / (b.texel[axis] - a.texel[axis]);
        let lerp = |x: f64, y: f64| x + (y - x) * f;
        let mut texel = [lerp(a.texel[0], b.texel[0]), lerp(a.texel[1], b.texel[1])];
        texel[axis] = edge;
        CutVertex {
            source: None,
            pos: std::array::from_fn(|i| lerp(a.pos[i], b.pos[i])),
            color: std::array::from_fn(|i| lerp(a.color[i], b.color[i])),
            normal: match (a.normal, b.normal) {
                (Some(na), Some(nb)) => Some(std::array::from_fn(|i| lerp(na[i], nb[i]))),
                _ => a.normal.or(b.normal),
            },
            texel,
            // Both ends of a cut edge follow one limb on every model cut so far; otherwise the nearer end's.
            mtx: if f < 0.5 { a.mtx } else { b.mtx },
        }
    }
}

/// Sutherland-Hodgman clip of a convex polygon to one side of the line texel[axis] = edge:
/// the side at or above it when `above`, else the side at or below it.
fn clip_polygon(poly: &[CutVertex], axis: usize, edge: f64, above: bool) -> Vec<CutVertex> {
    let inside = |v: &CutVertex| if above { v.texel[axis] >= edge } else { v.texel[axis] <= edge };
    let mut out = Vec::with_capacity(poly.len() + 2);
    for i in 0..poly.len() {
        let (cur, next) = (&poly[i], &poly[(i + 1) % poly.len()]);
        if inside(cur) {
            out.push(*cur);
        }
        let crosses = (cur.texel[axis] - edge) * (next.texel[axis] - edge) < 0.0;
        if crosses {
            out.push(cur.cut_towards(next, axis, edge));
        }
    }
    out
}

#[derive(Clone, Copy)]
struct PendingTex {
    timg: u32,
    width: u16,
    height: u16,
    fmt: u8,
    siz: u8,
    cms: u8,
    cmt: u8,
}

/// Does the colour combiner reference ENVIRONMENT (mux 5) in any a/b/c/d slot
/// of either cycle? (`G_SETCOMBINE` packing per gbi.h: w0 = a0<<20 | c0<<15 |
/// Aa0<<12 | Ac0<<9 | a1<<5 | c1; w1 = b0<<28 | b1<<24 | Aa1<<21 | Ac1<<18 |
/// d0<<15 | Ab0<<12 | Ad0<<9 | d1<<6 | Ab1<<3 | Ad1.)
fn combine_uses_env(w0: u32, w1: u32) -> bool {
    let a0 = (w0 >> 20) & 0xF;
    let c0 = (w0 >> 15) & 0x1F;
    let a1 = (w0 >> 5) & 0xF;
    let c1 = w0 & 0x1F;
    let b0 = (w1 >> 28) & 0xF;
    let b1 = (w1 >> 24) & 0xF;
    let d0 = (w1 >> 15) & 0x7;
    let d1 = (w1 >> 6) & 0x7;
    [a0, b0, c0, d0, a1, b1, c1, d1].iter().any(|&v| v == 5)
}

/// What a G_LOADBLOCK / G_LOADTILE put into TMEM for a given image.
#[derive(Clone, Copy)]
enum Loaded {
    /// G_LOADTILE: the loaded rectangle is the texture size directly.
    Rect(u16, u16),
    /// G_LOADBLOCK: count of 16-bit load units (`lrs + 1`). The block is staged
    /// in 16b mode regardless of the texture's real format, so this is
    /// `total_bytes / 2`; the real texel split is finished at G_SETTILESIZE.
    Block(u32),
}

const NO_TEX: u8 = 0xFF;
type VertexKey = ([i16; 3], [u8; 4], [u8; 2], Option<[i8; 3]>, u8);
fn vertex_key(v: Vtx, c: Rgba, u: Uv, n: Option<[i8; 3]>, m: u8) -> VertexKey {
    ([v.x, v.y, v.z], [c.r, c.g, c.b, c.a], [u.u, u.v], n, m)
}
/// F3DEX2 `G_LIGHTING` geometry-mode bit. When set, a vertex's trailing 4 bytes
/// are a packed *normal* (s8 x,y,z) + alpha, not RGBA.
const G_LIGHTING: u32 = 0x0002_0000;
const G_CULL_FRONT: u32 = 0x0000_0200;
const G_CULL_BACK: u32 = 0x0000_0400;

// ── Baked vertex-lighting rig for Link ───────────────────────────────────────
//
// OoT draws the whole player flex skeleton with `G_LIGHTING` ON: the env colour
// + a light rig are set once by `Player_DrawImpl` (z_player_lib.c), and no limb
// display list ever clears lighting. So every limb vertex carries an N64 normal,
// and the RSP would compute `shade = ambient + sum(diffuse_i * max(0, n . L_i))`.
//
// We can't replay the runtime light rig (it changes per room), so we bake a
// single fixed directional light into a *neutral grey* shade and let the texture
// (incl. the green tunic tint) carry all the hue. The runtime then modulates
// `texel * (shade >> 1) / 128`, so grey shade == "darken by the lit amount".
//
// `LIGHT_DIR` is a unit-ish direction in s8 space (|.| ~= 127) pointing down /
// toward the camera, so Link's front/top read brighter than his underside.
const LIGHT_DIR: [i32; 3] = [40, 96, 70];
/// Ambient floor (0..255): the darkest a fully back-facing vertex gets. Keeps
/// shadowed limbs readable instead of crushing to black.
const SHADE_AMBIENT: i32 = 120;
/// Headroom added by the diffuse term at full `n . L` (so peak == ambient + this,
/// clamped to 255). Tuned so Link reads shaded but not flat and not blown out.
const SHADE_DIFFUSE: i32 = 135;

/// Kokiri-green tunic env colour (`sTunicColors[PLAYER_TUNIC_KOKIRI]`,
/// z_player_lib.c). `Player_DrawImpl` issues `gDPSetEnvColor` with it before
/// the skeleton draws; the limb DLs whose combiner multiplies by ENVIRONMENT
/// (the intensity tunic / hat / sleeve textures in `gameplay_keep`) pick it up.
pub const TINT_TUNIC: (u8, u8, u8) = (30, 105, 27);

impl<'a> LimbWalker<'a> {
    fn new(segs: &'a Segments) -> Self {
        Self {
            segs,
            resource_seg6: 0,
            textures: Vec::new(),
            tex_tints: Vec::new(),
            tex_dedup: HashMap::new(),
            material: None,
            material_tex_dedup: HashMap::new(),
            baked_tex_dedup: HashMap::new(),
            mesh_materials: Vec::new(),
            pending_tex: None,
            env: [255; 4],
            env_seed: [255; 4],
            combine_env: false,
            mesh: Chunk::default(),
            mesh_normals: Vec::new(),
            mesh_texel: Vec::new(),
            mesh_fixed: Vec::new(),
            clamp_copies: HashMap::new(),
            cut_points: Vec::new(),
            cache: [None; 64],
            compacted: false,
            split: false,
            overflow: Vec::new(),
            timg_addr: 0,
            tlut_addr: 0,
            t0_fmt: 0,
            t0_siz: 0,
            t0_cms: 0,
            t0_cmt: 0,
            t0_shift_s: 0,
            t0_shift_t: 0,
            cur_tex: NO_TEX,
            scale_s: 0xFFFF,
            scale_t: 0xFFFF,
            render_mode: 0,
            // Link's skeleton is drawn lighting-on (see `extract_limb`).
            geom_mode: G_LIGHTING | G_CULL_BACK,
            prim: [255; 4],
            t0_line: 0,
            slot_map: Vec::new(),
            cur_limb: 0,
            cur_mtx: 0,
            loaded: HashMap::new(),
        }
    }

    /// Walk one limb's near DL and return its finished mesh.
    fn extract_limb(&mut self, dl_near: u32) -> Chunk {
        // Full draw-state reset at each limb boundary (mirrors begin_chunk).
        self.mesh = Chunk::default();
        self.mesh_normals = Vec::new();
        self.mesh_texel = Vec::new();
        self.mesh_fixed = Vec::new();
        self.clamp_copies.clear();
        self.cut_points.clear();
        self.mesh_materials = Vec::new();
        self.cache = [None; 64];
        self.compacted = false;
        self.timg_addr = 0;
        self.tlut_addr = 0;
        self.t0_fmt = 0;
        self.t0_siz = 0;
        self.t0_cms = 0;
        self.t0_cmt = 0;
        self.t0_shift_s = 0;
        self.t0_shift_t = 0;
        self.t0_line = 0;
        self.cur_tex = NO_TEX;
        self.pending_tex = None;
        // `env` / `combine_env` deliberately persist across limbs: they are RDP
        // state, and a limb DL that never sets them (the Kokiri boy's head, whose
        // hat is a tunic-tinted I texture) inherits the previous limb's.
        self.scale_s = 0xFFFF;
        self.scale_t = 0xFFFF;
        self.render_mode = 0;
        // Seed lighting ON: OoT enables G_LIGHTING before drawing the whole
        // player skeleton and no limb DL clears it, so every limb's vertices
        // carry N64 normals. (A limb DL that *did* clear lighting would still be
        // honoured -- 0xD9 updates this -- falling back to the RGBA path.)
        self.geom_mode = G_LIGHTING | G_CULL_BACK;
        self.prim = [255; 4];
        // The engine loads THIS limb's matrix before its DL runs, so the default
        // active matrix is the limb itself (an in-DL G_MTX overrides it).
        self.cur_mtx = self.cur_limb;
        if dl_near != 0 {
            self.walk(dl_near, 0);
        }
        self.close_limb_seams();
        // The gold body repeats its vertices once per load; welding them leaves the shell's last (its generated coordinates are
        // written as one run).
        if self.gold_shell() {
            self.compact_vertices();
        }
        self.drop_unreferenced_vertices();
        std::mem::take(&mut self.mesh)
    }

    /// EnOssan_OverrideLimbDrawKokiriShopkeeper rebinds segment6 for limb15.
    /// Normalize only command addresses, preserving original object bytes and
    /// persistent RDP draw state. Recorded texture pointers remain resolvable
    /// after the limb's resource binding has ended.
    fn resource_address(&self, address: u32) -> u32 {
        if self.resource_seg6 != 0 && address >> 24 == 6 {
            (self.resource_seg6 as u32) << 24 | (address & 0x00ff_ffff)
        } else { address }
    }

    fn walk(&mut self, start: u32, depth: u32) {
        if depth > 16 {
            return;
        }
        let mut a = start;
        loop {
            let (w0, w1) = match self.segs.read_cmd(a) {
                Some(c) => c,
                None => return,
            };
            a = a.wrapping_add(8);
            let w1 = if matches!(w0 >> 24, 0x01 | 0xfd | 0xde | 0xda) {
                self.resource_address(w1)
            } else { w1 };
            if let Some(material) = &mut self.material {
                material.command(w0,w1).expect("unsupported SKM material command state");
            }
            match (w0 >> 24) as u8 {
                0x01 => self.op_vtx(w0, w1), // G_VTX
                0x05 => self.op_tri(w0),     // G_TRI1
                0x06 => {
                    // G_TRI2: two triangles, indices in w0 then w1.
                    self.op_tri(w0);
                    self.op_tri(w1);
                }
                0xFD => self.timg_addr = w1, // G_SETTIMG
                0xF0 => self.op_loadtlut(),  // G_LOADTLUT
                0xF5 => self.op_settile(w0, w1),
                0xF3 => self.op_loadblock(w1),    // G_LOADBLOCK
                0xF4 => self.op_loadtile(w0, w1), // G_LOADTILE
                0xF2 => self.op_settilesize(w0, w1),
                0xD7 => {
                    // G_TEXTURE: w1 = (scaleS << 16) | scaleT.
                    self.scale_s = (w1 >> 16) as u16;
                    self.scale_t = w1 as u16;
                }
                0xE2 | 0xEF => self.set_render_mode(w1), // SETOTHERMODE_L / RDPSETOTHERMODE
                0xD9 => {
                    // G_GEOMETRYMODE (F3DEX2). `gsSPGeometryMode(clear, set)` packs
                    // the *inverted* clear mask into w0, so `w0 & 0xFFFFFF` is the
                    // KEEP mask (bits to retain), and w1 is the set mask:
                    //   geom = (geom & keep) | set
                    // (The old `geom & !w0` read w0 as a direct clear mask and so
                    // wiped G_LIGHTING on the body limbs whose first geometry-mode
                    // op is `gsSPClearGeometryMode(G_CULL_*)` -> Link went rainbow.)
                    let keep = w0 & 0x00FF_FFFF;
                    let set = w1 & 0x00FF_FFFF;
                    self.geom_mode = (self.geom_mode & keep) | set;
                }
                0xFB => {
                    // G_SETENVCOLOR: the tint the combiner multiplies intensity
                    // textures by (tunic / boots colours). Rebind the current
                    // texture so a colour set after the load still applies.
                    self.env = [(w1 >> 24) as u8, (w1 >> 16) as u8, (w1 >> 8) as u8, w1 as u8];
                }
                0xFC => {
                    // G_SETCOMBINE
                    self.combine_env = combine_uses_env(w0, w1);
                }
                0xFA => {
                    // G_SETPRIMCOLOR
                    self.prim = [
                        (w1 >> 24) as u8,
                        (w1 >> 16) as u8,
                        (w1 >> 8) as u8,
                        w1 as u8,
                    ];
                }
                0xDE => {
                    // G_DL: push(0) = call, nopush(1) = branch (replace current DL).
                    if (w0 >> 16) & 0xFF == 0 {
                        self.walk(w1, depth + 1);
                    } else {
                        // Branch: resolve the target or stop this list.
                        match self.segs.resolve(w1) {
                            Some(_) => a = w1,
                            None => return,
                        }
                    }
                }
                0xDF => return, // G_ENDDL
                0xDA => {
                    // G_MTX. A flex limb DL loads matrix-array slots (seg 0xD) to
                    // borrow other limbs' transforms so its mesh stretches across
                    // joints. Map the slot back to a limb index; subsequent verts
                    // are tagged with it. (Non-seg-0xD loads -- billboards etc. --
                    // are ignored; keep the current matrix.)
                    if (w1 >> 24) & 0xFF == 0x0D {
                        let slot = ((w1 & 0x00FF_FFFF) / 64) as usize;
                        if let Some(&limb) = self.slot_map.get(slot) {
                            self.cur_mtx = limb;
                        }
                    }
                }
                _ => {} // sync / unhandled: ignore
            }
        }
    }

    fn op_tri(&mut self, w0: u32) {
        let a = (((w0 >> 16) & 0xFF) / 2) as usize;
        let b = (((w0 >> 8) & 0xFF) / 2) as usize;
        let c = ((w0 & 0xFF) / 2) as usize;
        self.emit_tri(a, b, c);
    }

    fn op_vtx(&mut self, w0: u32, w1: u32) {
        let n = ((w0 >> 12) & 0xFF) as usize;
        let end = ((w0 >> 1) & 0x7F) as usize;
        assert!(n <= end && end <= self.cache.len(), "SKM invalid VTX cache range");
        let v0 = end - n;
        for i in 0..n {
            let slot = v0 + i;
            let addr = w1.checked_add((i * 16) as u32).expect("SKM vertex address overflow");
            assert!(self.segs.slice(addr, 16).is_some(), "SKM unreadable vertex at {addr:#010x}");
            let (vtx, color, uv, normal) = self.read_vertex(addr);
            let texel = self.read_texel(addr);
            if self.mesh.verts.len() >= 255 {
                self.compact_vertices();
            }
            if self.compacted {
                let key = (vertex_key(vtx, color, uv, normal, self.cur_mtx), texel);
                if let Some(k) = (0..self.mesh.verts.len()).find(|&k| self.vertex_key_at(k) == key) {
                    self.cache[slot] = Some(k as u8);
                    continue;
                }
            }
            if self.split && self.mesh.verts.len() >= 255 {
                self.split_mesh();
            }
            assert!(self.mesh.verts.len() < 255,
                "SKM limb {} exceeds 255 distinct vertices at source {:#010x}", self.cur_limb, w1 + (i * 16) as u32);
            let local = self.mesh.verts.len() as u8;
            self.mesh.verts.push(vtx);
            self.mesh.colors.push(color);
            self.mesh.uvs.push(uv);
            self.mesh.mtx.push(self.cur_mtx); // flex matrix-limb tag (SKM v2)
            self.mesh_normals.push(normal);
            self.mesh_texel.push(texel);
            self.mesh_fixed.push(false);
            self.cache[slot] = Some(local);
        }
    }

    fn vertex_key_at(&self, k: usize) -> (VertexKey, [i32; 2]) {
        let key = vertex_key(self.mesh.verts[k], self.mesh.colors[k], self.mesh.uvs[k], self.mesh_normals[k], self.mesh.mtx[k]);
        (key, self.mesh_texel[k])
    }

    /// Finish the limb's mesh so far as an overflow part (only the vertices its triangles use) and continue in a new one that starts
    /// with copies of the vertices still in the G_VTX cache, which later triangles may name.
    fn split_mesh(&mut self) {
        let mut next = Chunk::default();
        next.center = self.mesh.center;
        next.radius = self.mesh.radius;
        let (mut normals, mut texels, mut fixed) = (Vec::new(), Vec::new(), Vec::new());
        let mut remap: HashMap<u8, u8> = HashMap::new();
        for slot in self.cache.iter_mut() {
            let Some(k) = *slot else { continue };
            let id = *remap.entry(k).or_insert_with(|| {
                let k = k as usize;
                next.verts.push(self.mesh.verts[k]);
                next.colors.push(self.mesh.colors[k]);
                next.uvs.push(self.mesh.uvs[k]);
                next.mtx.push(self.mesh.mtx[k]);
                normals.push(self.mesh_normals[k]);
                texels.push(self.mesh_texel[k]);
                fixed.push(self.mesh_fixed[k]);
                (next.verts.len() - 1) as u8
            });
            *slot = Some(id);
        }
        self.drop_unreferenced_vertices();
        let done = std::mem::replace(&mut self.mesh, next);
        let done_normals = std::mem::replace(&mut self.mesh_normals, normals);
        self.mesh_texel = texels;
        self.mesh_fixed = fixed;
        let done_materials = std::mem::take(&mut self.mesh_materials);
        self.clamp_copies.clear();
        self.compacted = false;
        self.overflow.push((self.cur_limb, done, done_normals, done_materials));
    }

    /// Reclaim only exact decoded duplicates, including the normal and flex
    /// matrix. Remap both existing faces and every live cache slot before the
    /// next load overwrites its slots. No logical load is discarded.
    fn compact_vertices(&mut self) {
        let mut seen = HashMap::new();
        let mut remap = Vec::with_capacity(self.mesh.verts.len());
        let mut next = Chunk::default();
        next.center = self.mesh.center;
        next.radius = self.mesh.radius;
        let mut normals = Vec::new();
        let mut texels = Vec::new();
        let mut fixed: Vec<bool> = Vec::new();
        for k in 0..self.mesh.verts.len() {
            let key = self.vertex_key_at(k);
            let id = *seen.entry(key).or_insert_with(|| {
                let id = next.verts.len() as u8;
                next.verts.push(self.mesh.verts[k]);
                next.colors.push(self.mesh.colors[k]);
                next.uvs.push(self.mesh.uvs[k]);
                next.mtx.push(self.mesh.mtx[k]);
                normals.push(self.mesh_normals[k]);
                texels.push(self.mesh_texel[k]);
                fixed.push(false);
                id
            });
            // Merged vertices stay fixed if any of them was.
            fixed[id as usize] |= self.mesh_fixed[k];
            remap.push(id);
        }
        for mut t in std::mem::take(&mut self.mesh.tris) {
            t.v0 = remap[t.v0 as usize];
            t.v1 = remap[t.v1 as usize];
            t.v2 = remap[t.v2 as usize];
            next.tris.push(t);
        }
        for slot in &mut self.cache {
            if let Some(k) = slot { *k = remap[*k as usize]; }
        }
        self.mesh = next;
        self.mesh_normals = normals;
        self.mesh_texel = texels;
        self.mesh_fixed = fixed;
        self.clamp_copies.clear();
        self.compacted = true;
    }

    /// The texel coordinate (S10.5 scaled by the current `G_TEXTURE` and tile shift, in
    /// whole texels, unclamped) of the vertex at `addr`.
    fn read_texel(&self, addr: u32) -> [i32; 2] {
        self.segs.slice(addr, 16).map_or([0, 0], |src| self.texel_at(src))
    }

    fn texel_at(&self, src: &[u8]) -> [i32; 2] {
        // A vertex of the gold shell has none of its own: its owner writes the generated one before each draw
        // ([`Self::gold_shell`]). Its bytes cook to (0, 0), which no bound vertex of the mesh has.
        if self.geom_mode & 0x000C_0000 != 0 && self.gold_shell() {
            return [-128, -128];
        }
        let mut s = be_s16(src, 8) as i32;
        let mut t = be_s16(src, 10) as i32;
        if self.scale_s != 0xFFFF {
            s = (s * self.scale_s as i32) >> 16;
        }
        if self.scale_t != 0xFFFF {
            t = (t * self.scale_t as i32) >> 16;
        }
        s = shift_coordinate(s, self.t0_shift_s);
        t = shift_coordinate(t, self.t0_shift_t);
        [s >> 5, t >> 5]
    }

    fn read_vertex(&self, addr: u32) -> (Vtx, Rgba, Uv, Option<[i8; 3]>) {
        let src = match self.segs.slice(addr, 16) {
            Some(s) => s,
            None => {
                return (
                    Vtx::default(),
                    Rgba {
                        r: 255,
                        g: 255,
                        b: 255,
                        a: 255,
                    },
                    Uv::default(),
                    None,
                );
            }
        };
        let x = (be_s16(src, 0) as i32 / MODEL_SCALE) as i16;
        let y = (be_s16(src, 2) as i32 / MODEL_SCALE) as i16;
        let z = (be_s16(src, 4) as i32 / MODEL_SCALE) as i16;

        // UV: S10.5 -> texture scale -> /32 -> +128 bias (monotonic affine). Any
        // `G_TX_CLAMP` is applied per triangle (`clamped_vertex`): the texture a
        // vertex samples is bound after the vertices are loaded, so it is not known here.
        let [su, tv] = self.texel_at(src);
        let uv = Uv {
            u: ((su + 128) & 0xFF) as u8,
            v: ((tv + 128) & 0xFF) as u8,
        };

        // Colour. With lighting ON (Link's normal case) the trailing bytes are an
        // N64 normal: bake a fixed directional light into a *neutral grey* shade
        // so the texture carries all the hue. With lighting OFF they are RGBA.
        let (color, normal) = if self.geom_mode & G_LIGHTING != 0 {
            let n = [s8(src, 12), s8(src, 13), s8(src, 14)];
            let g = shade_from_normal(n[0], n[1], n[2]);
            (
                Rgba {
                    r: g,
                    g,
                    b: g,
                    a: src[15],
                },
                Some(n),
            )
        } else {
            (
                Rgba {
                    r: src[12],
                    g: src[13],
                    b: src[14],
                    a: src[15],
                },
                None,
            )
        };
        (Vtx { x, y, z }, color, uv, normal)
    }

    /// Drop the vertices no triangle uses (a vertex whose every triangle took a clamped
    /// copy, or one loaded and never drawn), keeping the order of the rest.
    fn drop_unreferenced_vertices(&mut self) {
        let mut used = vec![false; self.mesh.verts.len()];
        for t in &self.mesh.tris {
            for v in [t.v0, t.v1, t.v2] {
                used[v as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut remap = vec![0u8; used.len()];
        let mut next = Chunk::default();
        next.center = self.mesh.center;
        next.radius = self.mesh.radius;
        let mut normals = Vec::new();
        let mut texels = Vec::new();
        for k in (0..used.len()).filter(|&k| used[k]) {
            remap[k] = next.verts.len() as u8;
            next.verts.push(self.mesh.verts[k]);
            next.colors.push(self.mesh.colors[k]);
            next.uvs.push(self.mesh.uvs[k]);
            next.mtx.push(self.mesh.mtx[k]);
            normals.push(self.mesh_normals[k]);
            texels.push(self.mesh_texel[k]);
        }
        for mut t in std::mem::take(&mut self.mesh.tris) {
            t.v0 = remap[t.v0 as usize];
            t.v1 = remap[t.v1 as usize];
            t.v2 = remap[t.v2 as usize];
            next.tris.push(t);
        }
        self.mesh = next;
        self.mesh_normals = normals;
        self.mesh_texel = texels;
    }

    /// The vertex `k` as a triangle sampling the bound texture needs it: on a `G_TX_CLAMP`
    /// axis the RDP pins the texel coordinate to the tile; the PS1 texture window can only
    /// WRAP, so an out-of-range coordinate would sample the far edge of the texture instead
    /// (eyes and brows on Link's neck, striped forearms). The coordinate is clamped here,
    /// on a copy of the vertex when the stored one is not already that, so the interpolated
    /// span stays inside the texture. Only triangles wholly beyond the edge (a constant
    /// edge texel on the RDP too) or wholly inside it are exact; a straddling one is cut
    /// first (`emit_tri`).
    fn clamped_vertex(&mut self, k: u8, tex: PendingTex) -> u8 {
        let [mut su, mut tv] = self.mesh_texel[k as usize];
        if tex.cms & 2 != 0 && tex.width > 0 {
            su = su.clamp(0, tex.width as i32 - 1);
        }
        if tex.cmt & 2 != 0 && tex.height > 0 {
            tv = tv.clamp(0, tex.height as i32 - 1);
        }
        let uv = Uv { u: ((su + 128) & 0xFF) as u8, v: ((tv + 128) & 0xFF) as u8 };
        let at = k as usize;
        if !self.mesh_fixed[at] {
            // First triangle to use this vertex: it takes the coordinate in place.
            self.mesh.uvs[at] = uv;
            self.mesh_fixed[at] = true;
            return k;
        }
        if self.mesh.uvs[at].u == uv.u && self.mesh.uvs[at].v == uv.v {
            return k;
        }
        if let Some(&copy) = self.clamp_copies.get(&(k, uv.u, uv.v)) {
            return copy;
        }
        assert!(self.mesh.verts.len() < 255,
            "SKM limb {} exceeds 255 distinct vertices with clamped copies", self.cur_limb);
        let copy = self.mesh.verts.len() as u8;
        self.mesh.verts.push(self.mesh.verts[k as usize]);
        self.mesh.colors.push(self.mesh.colors[k as usize]);
        self.mesh.uvs.push(uv);
        self.mesh.mtx.push(self.mesh.mtx[k as usize]);
        self.mesh_normals.push(self.mesh_normals[k as usize]);
        self.mesh_texel.push(self.mesh_texel[k as usize]);
        self.mesh_fixed.push(true);
        self.clamp_copies.insert((k, uv.u, uv.v), copy);
        copy
    }

    fn emit_tri(&mut self, a: usize, b: usize, c: usize) {
        // Room for the three clamped copies a triangle may need.
        if self.mesh.verts.len() > 252 {
            self.compact_vertices();
        }
        let (la, lb, lc) = match (
            self.cache.get(a).copied().flatten(),
            self.cache.get(b).copied().flatten(),
            self.cache.get(c).copied().flatten(),
        ) {
            (Some(a), Some(b), Some(c)) => (a, b, c),
            _ => return,
        };
        self.rebind();
        let tex = self.pending_tex.filter(|_| self.cur_tex != NO_TEX);
        let Some(tex) = tex else {
            self.push_tri(la, lb, lc);
            return;
        };
        if !self.straddles_clamp_edge([la, lb, lc], tex)
            || self.clamp_squeeze_error([la, lb, lc], tex) < CLAMP_CUT_MIN_ERROR
        {
            let (la, lb, lc) = (self.clamped_vertex(la, tex), self.clamped_vertex(lb, tex), self.clamped_vertex(lc, tex));
            self.push_tri(la, lb, lc);
            return;
        }
        // Room for the cut points and their clamped copies; compaction and a split renumber the cache.
        if self.mesh.verts.len() > 255 - CLAMP_CUT_ROOM {
            self.compact_vertices();
            if self.split && self.mesh.verts.len() > 255 - CLAMP_CUT_ROOM {
                self.split_mesh();
            }
        }
        let (Some(la), Some(lb), Some(lc)) =
            (self.cache[a], self.cache[b], self.cache[c]) else { return };
        for piece in self.clamp_pieces([la, lb, lc], tex) {
            let piece: Vec<u8> = piece.into_iter().map(|k| self.clamped_vertex(k, tex)).collect();
            for i in 1..piece.len() - 1 {
                self.push_tri(piece[0], piece[i], piece[i + 1]);
            }
        }
    }

    /// Does the triangle's texel span cross a `G_TX_CLAMP` edge of a face texture (the
    /// first or last texel row or column)? Pinning such a triangle's corners would squeeze
    /// the whole texture into the part that lies inside (Saria's and the Kokiri girls'
    /// eyes, whose eye triangles reach well past their 32x32 texture), so it is cut instead.
    /// Only the textures an actor's Draw swaps through a segment ([`FACE_SEGMENTS`]) are
    /// cut; see there.
    fn straddles_clamp_edge(&self, tri: [u8; 3], tex: PendingTex) -> bool {
        if !(FACE_SEGMENTS).contains(&(tex.timg >> 24)) {
            return false;
        }
        let texel = tri.map(|k| self.mesh_texel[k as usize]);
        (0..2).any(|axis| {
            let (mode, size) = if axis == 0 { (tex.cms, tex.width) } else { (tex.cmt, tex.height) };
            if mode & 2 == 0 || size == 0 {
                return false;
            }
            let lo = texel.iter().map(|t| t[axis]).min().unwrap_or(0);
            let hi = texel.iter().map(|t| t[axis]).max().unwrap_or(0);
            let last = i32::from(size) - 1;
            (lo < 0 && hi > 0) || (lo < last && hi > last)
        })
    }

    /// Cut the triangle along the texture's clamp edges into convex pieces that each lie
    /// wholly before, on or past every clamped edge, as the RDP samples them: inside, the
    /// coordinate runs as loaded; past an edge it is that edge's texel (`clamped_vertex`).
    /// The cut points are new vertices interpolated along the triangle's edges (position,
    /// colour, normal, texel coordinate). Returns each piece's vertices in winding order.
    fn clamp_pieces(&mut self, tri: [u8; 3], tex: PendingTex) -> Vec<Vec<u8>> {
        let mut pieces: Vec<Vec<CutVertex>> = vec![tri.iter().map(|&k| self.cut_vertex(k)).collect()];
        for axis in 0..2 {
            let (mode, size) = if axis == 0 { (tex.cms, tex.width) } else { (tex.cmt, tex.height) };
            if mode & 2 == 0 || size == 0 {
                continue;
            }
            for edge in [0.0, f64::from(size) - 1.0] {
                pieces = pieces
                    .into_iter()
                    .flat_map(|p| [clip_polygon(&p, axis, edge, false), clip_polygon(&p, axis, edge, true)])
                    .filter(|p| p.len() >= 3)
                    .collect();
            }
        }
        let mut made: Vec<(CutVertex, u8)> = Vec::new();
        let out = pieces
            .iter()
            .map(|p| p.iter().map(|v| self.materialise_cut(v, &mut made)).collect::<Vec<u8>>())
            .filter(|p| {
                // A piece whose corners collapsed onto each other draws nothing.
                let mut ids = p.clone();
                ids.sort_unstable();
                ids.dedup();
                ids.len() >= 3
            })
            .collect();
        let corners = tri.map(|k| self.mesh.verts[k as usize]);
        for &(_, k) in &made {
            self.cut_points.push(CutPoint { pos: self.mesh.verts[k as usize], mtx: self.mesh.mtx[k as usize], corners });
        }
        out
    }

    /// How far pinning the corners of a triangle that crosses a clamp edge moves what it
    /// draws: the mean RGB difference (0..255 per channel, summed) between the RDP's
    /// clamped sampling and the PS1's affine sampling between pinned corners, over a grid
    /// of points inside the triangle. Small textures of near-uniform skin or cloth barely
    /// move; a face decal whose triangles reach well past it (an eye) moves a lot.
    fn clamp_squeeze_error(&self, tri: [u8; 3], tex: PendingTex) -> u32 {
        let Some(info) = self.textures.get(self.cur_tex as usize) else { return 0 };
        let Some(pixels) = decode_rgba(info, self.segs, None) else { return 0 };
        let (w, h) = (i32::from(tex.width), i32::from(tex.height));
        let at = |s: i32, t: i32| pixels[(t.clamp(0, h - 1) * w + s.clamp(0, w - 1)) as usize];
        let pin = |c: [i32; 2]| [
            if tex.cms & 2 != 0 { c[0].clamp(0, w - 1) } else { c[0] },
            if tex.cmt & 2 != 0 { c[1].clamp(0, h - 1) } else { c[1] },
        ];
        let texel = tri.map(|k| self.mesh_texel[k as usize]);
        let pinned = texel.map(pin);
        const STEPS: i32 = 8;
        let (mut sum, mut count) = (0u32, 0u32);
        for i in 0..=STEPS {
            for j in 0..=STEPS - i {
                let k = STEPS - i - j;
                let mix = |c: [[i32; 2]; 3], axis: usize| (c[0][axis] * i + c[1][axis] * j + c[2][axis] * k) / STEPS;
                let truth = pin([mix(texel, 0), mix(texel, 1)]);
                let drawn = [mix(pinned, 0), mix(pinned, 1)];
                // Wrapping axes sample the same texel on both; only the clamped ones differ.
                let wrap = |c: [i32; 2]| [c[0].rem_euclid(w), c[1].rem_euclid(h)];
                let (a, b) = (wrap(truth), wrap(drawn));
                let (pa, pb) = (at(a[0], a[1]), at(b[0], b[1]));
                sum += (0..3).map(|c| u32::from(pa[c].abs_diff(pb[c]))).sum::<u32>();
                count += 1;
            }
        }
        sum / count.max(1)
    }

    fn cut_vertex(&self, k: u8) -> CutVertex {
        let k = k as usize;
        let (v, c) = (self.mesh.verts[k], self.mesh.colors[k]);
        CutVertex {
            source: Some(k as u8),
            pos: [f64::from(v.x), f64::from(v.y), f64::from(v.z)],
            color: [f64::from(c.r), f64::from(c.g), f64::from(c.b), f64::from(c.a)],
            normal: self.mesh_normals[k].map(|n| n.map(f64::from)),
            texel: self.mesh_texel[k].map(f64::from),
            mtx: self.mesh.mtx[k],
        }
    }

    /// The mesh vertex for a piece corner: the source vertex itself, or a new one for a
    /// cut point (shared between the pieces of this triangle).
    fn materialise_cut(&mut self, v: &CutVertex, made: &mut Vec<(CutVertex, u8)>) -> u8 {
        if let Some(k) = v.source {
            return k;
        }
        if let Some(&(_, k)) = made.iter().find(|(m, _)| m.same_point(v)) {
            return k;
        }
        assert!(self.mesh.verts.len() < 255,
            "SKM limb {} exceeds 255 distinct vertices with clamp cuts", self.cur_limb);
        let round16 = |x: f64| x.round() as i16;
        let round8 = |x: f64| x.round().clamp(0.0, 255.0) as u8;
        let texel = v.texel.map(|t| t.round() as i32);
        let k = self.mesh.verts.len() as u8;
        self.mesh.verts.push(Vtx { x: round16(v.pos[0]), y: round16(v.pos[1]), z: round16(v.pos[2]) });
        self.mesh.colors.push(Rgba { r: round8(v.color[0]), g: round8(v.color[1]), b: round8(v.color[2]), a: round8(v.color[3]) });
        self.mesh.uvs.push(Uv { u: ((texel[0] + 128) & 0xFF) as u8, v: ((texel[1] + 128) & 0xFF) as u8 });
        self.mesh.mtx.push(v.mtx);
        self.mesh_normals.push(v.normal.map(|n| n.map(|x| x.round().clamp(-128.0, 127.0) as i8)));
        self.mesh_texel.push(texel);
        self.mesh_fixed.push(false);
        made.push((*v, k));
        k
    }

    /// Close the cracks the limb's clamp cuts open, in every part of the limb (the mesh and the parts a split finished
    /// earlier: a cut point and its neighbour can sit in different parts). See [`close_cut_seams`].
    fn close_limb_seams(&mut self) {
        let points = std::mem::take(&mut self.cut_points);
        if points.is_empty() {
            return;
        }
        let limb = self.cur_limb;
        close_cut_seams(&mut self.mesh, &mut self.mesh_normals, &mut self.mesh_materials, &points, limb);
        // The walk's per-vertex bookkeeping stays parallel; the walk is over, so its values are not read again.
        self.mesh_texel.resize(self.mesh.verts.len(), [0, 0]);
        self.mesh_fixed.resize(self.mesh.verts.len(), true);
        for (part_limb, chunk, normals, materials) in self.overflow.iter_mut() {
            if *part_limb == limb {
                close_cut_seams(chunk, normals, materials, &points, limb);
            }
        }
    }

    /// The Gold Skulltula's generated coordinates: texture scale 2700 x 900 (object_st 0x4298, 0x4530).
    fn gold_shell(&self) -> bool {
        (self.scale_s, self.scale_t) == (2700, 900)
    }

    fn push_tri(&mut self, la: u8, lb: u8, lc: u8) {
        if self.material.as_ref().is_some_and(|s|
            s.reduce().is_ok_and(|(_, alpha)| alpha == crate::material::Alpha::Shade)) {
            for index in [la, lb, lc] {
                assert_eq!(self.mesh.colors[index as usize].a, 255,
                    "native shade alpha must remain opaque in this SKM material representation");
            }
        }
        if self.cur_tex != NO_TEX {
            let generated=self.geom_mode & 0x000C_0000;
            if generated!=0 {
                assert_eq!(generated,0x000C_0000,"unsupported generated coordinate mode");
                // Two recipes: the Kokiri blade (a tagged material, coordinates generated by the renderer) and the Gold
                // Skulltula's shell (a plain material whose owner writes the coordinates into the mesh before each draw).
                if self.gold_shell() {
                    assert!(self.cur_limb == 3 || self.cur_limb == 4,"only the two gold body limbs are supported");
                } else {
                    assert_eq!(self.cur_limb,15,"only the native child blade recipe is supported");
                    assert_eq!((self.scale_s,self.scale_t),(2000,2500),"unsupported blade texture scale");
                }
                assert_eq!((self.t0_shift_s,self.t0_shift_t),(0,15),"unsupported blade tile shift");
                let tex=self.pending_tex.expect("blade sampler without texture");
                assert_eq!((tex.width,tex.height,tex.cms,tex.cmt),(16,16,1,1),"unsupported blade wrap/size");
                for index in [la,lb,lc] {
                    assert!(self.mesh_normals[index as usize].is_some(),"blade coordinate without a normal");
                }
            }
        }
        let explicit_flat = self.material.as_ref().map(|s| s.reduce()
            .expect("unsupported effective SKM material").0);
        if let Some(color) = explicit_flat {
            let word = match color {
                MaterialColor::ShadedFlat(rgb) => crate::skm_material::shaded_flat(rgb),
                MaterialColor::Textured(_) | MaterialColor::Ramp { .. } => {
                    // The eight child collar faces disable texturing with an
                    // inherited TEXEL0 combiner. Preserve their legacy slot0
                    // fallback explicitly; their semantics are outside this fix.
                    let slot = if self.cur_tex == NO_TEX { 0 } else { self.cur_tex };
                    if self.geom_mode & 0x000C_0000 != 0 && !self.gold_shell() {
                        crate::skm_material::kokiri_blade_linear(slot)
                    } else { crate::skm_material::textured(slot) }
                }
            };
            self.mesh_materials.push(word);
        }
        let flat = self.cur_tex == NO_TEX;
        let mut flags = self.render_mode & 0x3;
        if !flat && self.material.as_ref().is_some_and(|s| !s.color_uses_shade()) {
            flags |= crate::model::TRI_NO_SHADE;
        }
        if flat {
            flags |= crate::model::TRI_FLAT_COLOR;
        }
        // Double-sided exactly where the N64 draws both faces: the limb DL cleared
        // both cull bits (Link's waist, thighs and collar do; everything else
        // keeps the CULL_BACK the player setup DL turns on).
        if self.geom_mode & (G_CULL_FRONT | G_CULL_BACK) == 0 {
            flags |= crate::model::TRI_DOUBLE_SIDED;
        }
        let tex_id = if self.cur_tex == NO_TEX {
            0
        } else {
            self.cur_tex
        };
        self.mesh.tris.push(Tri {
            v0: la,
            v1: lb,
            v2: lc,
            tex_id,
            flags,
            prim: [self.prim[0], self.prim[1], self.prim[2]],
        });
    }

    fn set_render_mode(&mut self, w1: u32) {
        let zmode = (w1 >> 10) & 0x3;
        let force_bl = (w1 >> 14) & 1;
        self.render_mode = if zmode == 3 {
            2 // DEC
        } else if zmode == 2 || force_bl == 1 {
            1 // XLU
        } else {
            0 // OPA
        };
    }

    fn op_settile(&mut self, w0: u32, w1: u32) {
        // Render tile (0) is the one whose format/size/line describe the texture
        // actually sampled; load tile (7) only stages the TMEM transfer (always
        // in 16b mode -- its siz is not the texture's siz, so we ignore it).
        if (w1 >> 24) & 0x7 != 0 {
            return;
        }
        self.t0_fmt = ((w0 >> 21) & 0x7) as u8;
        self.t0_siz = ((w0 >> 19) & 0x3) as u8;
        // line = 64-bit TMEM words per texture row (G_SETTILE bits 9..18).
        self.t0_line = ((w0 >> 9) & 0x1FF) as u16;
        self.t0_cmt = ((w1 >> 18) & 0x3) as u8;
        self.t0_cms = ((w1 >> 8) & 0x3) as u8;
        self.t0_shift_s = (w1 & 15) as u8;
        self.t0_shift_t = ((w1 >> 10) & 15) as u8;
    }

    /// G_LOADBLOCK (0xF3): stash how many 16-bit units were loaded for this timg.
    ///
    /// In OoT's `gsDPLoadTextureBlock` the order is SETTILE(load,16b) ->
    /// LOADBLOCK -> SETTILE(render) -> SETTILESIZE, so the render tile's
    /// `siz`/`line` are *not* known yet here. We only record `lrs + 1` (the
    /// loaded 16-bit count = total_bytes/2) and finish the texel/row split in
    /// `op_settilesize`, once the render tile is set.
    fn op_loadblock(&mut self, w1: u32) {
        let lrs = (w1 >> 12) & 0xFFF; // loaded 16-bit units, minus 1
        self.loaded.insert(self.timg_addr, Loaded::Block(lrs + 1));
    }

    /// G_LOADTILE (0xF4): the loaded rect *is* the texture; record its size.
    fn op_loadtile(&mut self, w0: u32, w1: u32) {
        let uls = (w0 >> 12) & 0xFFF;
        let ult = w0 & 0xFFF;
        let lrs = (w1 >> 12) & 0xFFF;
        let lrt = w1 & 0xFFF;
        let width = ((lrs >> 2).wrapping_sub(uls >> 2) + 1) as u16;
        let height = ((lrt >> 2).wrapping_sub(ult >> 2) + 1) as u16;
        if width == 0 || height == 0 {
            return;
        }
        self.loaded
            .insert(self.timg_addr, Loaded::Rect(width, height));
    }

    /// Resolve the texture size actually loaded into TMEM for the current timg,
    /// using the (now-known) render tile `siz`/`line`. For a LOADBLOCK:
    ///   width  = line * 8 / bytes_per_texel   (`line` = ceil(width*bpt/8))
    ///   height = total_texels / width = (loaded16 * 2) / bytes_per_texel / width
    /// Returns `None` when nothing was loaded, or the data is too sparse to size
    /// (caller then falls back to the render rect).
    fn loaded_size(&self) -> Option<(u16, u16)> {
        match self.loaded.get(&self.timg_addr)? {
            &Loaded::Rect(w, h) => Some((w, h)),
            &Loaded::Block(units) => {
                let bpt2 = bytes_per_texel_x2(self.t0_siz); // 2 * bytes-per-texel
                if self.t0_line == 0 || bpt2 == 0 {
                    return None;
                }
                let line = self.t0_line as u32;
                // width = line * 8 / bytes_per_texel = line * 16 / bpt2.
                let width = line * 16 / bpt2;
                // total_texels = total_bytes / bytes_per_texel
                //             = (units * 2) / (bpt2 / 2) = units * 4 / bpt2.
                let total_texels = units * 4 / bpt2;
                if width == 0 {
                    return None;
                }
                let height = total_texels / width;
                if height == 0 {
                    return None;
                }
                Some((width as u16, height as u16))
            }
        }
    }

    fn op_settilesize(&mut self, w0: u32, w1: u32) {
        if (w1 >> 24) & 0x7 != 0 {
            return;
        }
        let uls = (w0 >> 12) & 0xFFF;
        let ult = w0 & 0xFFF;
        let lrs = (w1 >> 12) & 0xFFF;
        let lrt = w1 & 0xFFF;
        let rect_w = ((lrs >> 2).wrapping_sub(uls >> 2) + 1) as u16;
        let rect_h = ((lrt >> 2).wrapping_sub(ult >> 2) + 1) as u16;
        if rect_w == 0 || rect_h == 0 {
            return;
        }
        // Size the texture by what was loaded into TMEM, not the render rect.
        // When the rect is larger it wraps within the tile; the runtime texture
        // window handles that. Reading the rect's full extent off the timg would
        // run past this texture into the next image's bytes (rainbow garbage).
        let (width, height) = self.loaded_size().unwrap_or((rect_w, rect_h));
        self.pending_tex = Some(PendingTex {
            timg: self.timg_addr,
            width,
            height,
            fmt: self.t0_fmt,
            siz: self.t0_siz,
            cms: self.t0_cms,
            cmt: self.t0_cmt,
        });
    }

    /// The env tint the pending texture would be cooked with: intensity
    /// formats (I / IA) drawn by a combiner that references ENVIRONMENT get the
    /// env RGB folded in at decode time (`texture::decode_rgba`'s `tint`).
    fn current_tint(&self, fmt: u8) -> Option<(u8, u8, u8)> {
        if self.combine_env && (fmt == FMT_I || fmt == crate::texture::FMT_IA) {
            Some((self.env[0], self.env[1], self.env[2]))
        } else {
            None
        }
    }

    /// Resolve the pending texture (+ the current env tint) to a texture id,
    /// deduplicating on image, size, TLUT and tint: the same I8 texture drawn
    /// with two env colours (Kokiri tunic vs boots) is two PS1 textures. Called
    /// per triangle so only textures a triangle actually samples get an entry.
    fn rebind(&mut self) {
        if let Some(material) = &self.material {
            let (color,alpha) = material.reduce().unwrap_or_else(|error| {
                panic!("unsupported effective SKM material at limb {}: {error}; {:?}", self.cur_limb, material.draw)
            });
            match color {
                MaterialColor::ShadedFlat(_) => { self.cur_tex = NO_TEX; return; }
                MaterialColor::Textured(_) | MaterialColor::Ramp { .. } => {
                    if material.texture_enabled() == Some(false) {
                        assert!(self.pending_tex.is_none(),"unexpected disabled textured SKM face");
                        self.cur_tex = NO_TEX;
                        return;
                    }
                    let key = material.shifted_sampler(color,alpha).expect("unsupported effective SKM sampler");
                    if let Some(&id) = self.material_tex_dedup.get(&key) {
                        self.cur_tex = id;
                        return;
                    }
                    let p = self.pending_tex.expect("active SKM sampler without decoded texture");
                    assert_eq!(p.timg,key.load[1],"SKM sampled source differs from decoded source");
                    assert_eq!(p.fmt,((key.tile[0]>>21)&7) as u8,"SKM sampled format differs from decoded format");
                    assert_eq!(p.siz,((key.tile[0]>>19)&3) as u8,"SKM sampled depth differs from decoded depth");
                    assert_eq!(p.cms,((key.tile[1]>>8)&3) as u8,"SKM sampled S wrap differs from decoded wrap");
                    assert_eq!(p.cmt,((key.tile[1]>>18)&3) as u8,"SKM sampled T wrap differs from decoded wrap");
                    let tlut = if p.fmt == FMT_CI { self.tlut_addr } else { 0 };
                    if let Some(palette) = key.palette { assert_eq!(tlut,palette[1]); }
                    let mut info = TexInfo { timg_addr:p.timg,fmt:p.fmt,siz:p.siz,
                        width:p.width,height:p.height,tlut_addr:tlut,wrap_s:p.cms,wrap_t:p.cmt,
                        needs_alpha:false,no_prefilter:false,baked:None };
                    let mut pixels = decode_rgba(&info,self.segs,None).expect("unreadable SKM texture");
                    color.bake(&mut pixels);
                    let content = (p.timg,p.width,p.height,tlut,p.fmt,p.siz,p.cms,p.cmt,pixels.clone());
                    if let Some(&id) = self.baked_tex_dedup.get(&content) {
                        self.material_tex_dedup.insert(key,id);
                        self.cur_tex = id;
                        return;
                    }
                    assert!(self.textures.len() < 128,"SKM texture slot overflow");
                    let id = self.textures.len() as u8;
                    info.baked = Some(pixels);
                    self.textures.push(info);
                    self.tex_tints.push(None);
                    self.material_tex_dedup.insert(key,id);
                    self.baked_tex_dedup.insert(content,id);
                    self.cur_tex = id;
                    return;
                }
            }
        }
        let Some(p) = self.pending_tex else {
            self.cur_tex = NO_TEX;
            return;
        };
        let tint = self.current_tint(p.fmt);
        // The TLUT only identifies a CI texture; other formats ignore it.
        let tlut = if p.fmt == FMT_CI { self.tlut_addr } else { 0 };
        let key = (p.timg, p.width, p.height, tlut, tint);
        let id = if let Some(&id) = self.tex_dedup.get(&key) {
            id
        } else {
            let id = self.textures.len() as u8;
            self.textures.push(TexInfo {
                timg_addr: p.timg,
                fmt: p.fmt,
                siz: p.siz,
                width: p.width,
                height: p.height,
                tlut_addr: tlut,
                wrap_s: p.cms,
                wrap_t: p.cmt,
                needs_alpha: false,
            no_prefilter: false,
                baked: None,
            });
            self.tex_tints.push(tint);
            self.tex_dedup.insert(key, id);
            id
        };
        self.cur_tex = id;
    }

    fn op_loadtlut(&mut self) {
        self.tlut_addr = self.timg_addr;
        // Retroactively bind CI textures created before their TLUT was loaded.
        for tex in &mut self.textures {
            if tex.fmt == FMT_CI && tex.tlut_addr == 0 {
                tex.tlut_addr = self.tlut_addr;
            }
        }
    }
}

// ── Animation extraction ─────────────────────────────────────────────────────

/// Number of s16 values per frame on disk: (root pos + per-limb rotation) * 3.
const FRAME_VALUES: usize = (NUM_LIMBS + 1) * 3;
/// Bytes per SKM frame = (num_limbs + 1) * 6.
const FRAME_SIZE: usize = (NUM_LIMBS + 1) * 6;

/// Decode one animation: read each big-endian N64 frame at `N64_FRAME_STRIDE`,
/// keep the first `FRAME_VALUES` s16s (root pos + limb rotations, dropping the
/// trailing face index), and emit them little-endian. Returns the raw LE frame
/// bytes, `FRAME_SIZE` per frame.
fn extract_animation(anim: &[u8], spec: &AnimSpec) -> Vec<u8> {
    let mut out = Vec::with_capacity(spec.frame_count as usize * FRAME_SIZE);
    for f in 0..spec.frame_count as usize {
        // `furimuki` keeps every fourth source frame of its 80 (the last one clamped), `nwait` every
        // fifth of its 45 (a whole loop).
        let src = match spec.name {
            "furimuki" => (f * 4).min(79),
            "nwait" => f * 5,
            _ => f,
        };
        let frame_off = spec.offset + src * N64_FRAME_STRIDE;
        if frame_off + N64_FRAME_STRIDE > anim.len() {
            eprintln!("skm: warning: anim '{}' frame {} truncated", spec.name, f);
            break;
        }
        for j in 0..FRAME_VALUES {
            let mut val = be_s16(anim, frame_off + j * 2) as i32;
            if j < 3 {
                val /= MODEL_SCALE; // root translation in model units
            }
            push_s16(&mut out, val as i16);
        }
    }
    if matches!(spec.name, "furimuki" | "nwait") {
        euler_continuous(&mut out);
    }
    out
}

/// Rewrite each limb rotation of a thinned clip so consecutive keys stay close in Euler space.
///
/// Limbs are drawn with `Matrix_TranslateRotateZYX` (z_skelanime.c), so `(x, y, z)` and
/// `(x + 0x8000, 0x8000 - y, z + 0x8000)` are the same rotation. The source clip switches between
/// the two forms where a limb turns through it; retail shows whole source frames
/// (`AnimTaskQueue_AddLoadPlayerFrame` takes the frame as an integer), but a clip baked at every
/// fourth or fifth frame is blended between keys, and an angle-by-angle blend across the switch
/// swings the limb through unrelated poses for a frame or two. Each key takes the form nearer the
/// key before it. The root limb keeps its form: `Player_ZeroRootLimbYaw` zeroes its y angle.
fn euler_continuous(frames: &mut [u8]) {
    let read = |b: &[u8], i: usize| i16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let distance = |a: [i16; 3], b: [i16; 3]| (0..3).map(|i| (b[i].wrapping_sub(a[i]) as i32).abs()).sum::<i32>();
    for f in 1..frames.len() / FRAME_SIZE {
        for limb in 1..NUM_LIMBS {
            let (prev, cur) = ((f - 1) * FRAME_VALUES + 3 * (limb + 1), f * FRAME_VALUES + 3 * (limb + 1));
            let before = [read(frames, prev), read(frames, prev + 1), read(frames, prev + 2)];
            let [x, y, z] = [read(frames, cur), read(frames, cur + 1), read(frames, cur + 2)];
            let other = [x.wrapping_add(i16::MIN), i16::MIN.wrapping_sub(y), z.wrapping_add(i16::MIN)];
            if distance(before, other) < distance(before, [x, y, z]) {
                for (i, v) in other.iter().enumerate() {
                    frames[2 * (cur + i)..2 * (cur + i) + 2].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
    }
}

struct OoTAnimHeader {
    frame_count: i32,
    frame_data: usize,
    joint_indices: usize,
    static_index_max: u16,
}

fn parse_oot_anim(obj: &[u8], off: usize) -> Option<OoTAnimHeader> {
    if off + 0x10 > obj.len() {
        eprintln!("skm: object too small for AnimationHeader @ {off:#x}");
        return None;
    }
    let frame_count = be_s16(obj, off) as i32;
    let frame_data_ptr = be_u32(obj, off + 4);
    let joint_indices_ptr = be_u32(obj, off + 8);
    let static_index_max = be_u16(obj, off + 0xC);
    let frame_data = resolve_seg6(obj, frame_data_ptr).or_else(|| {
        eprintln!("skm: cannot resolve anim frameData ptr {frame_data_ptr:#010x}");
        None
    })?;
    let joint_indices = resolve_seg6(obj, joint_indices_ptr).or_else(|| {
        eprintln!("skm: cannot resolve anim jointIndices ptr {joint_indices_ptr:#010x}");
        None
    })?;
    Some(OoTAnimHeader {
        frame_count,
        frame_data,
        joint_indices,
        static_index_max,
    })
}

fn extract_oot_animation(
    obj: &[u8],
    anim_off: usize,
    joint_count: usize,
) -> Option<(AnimSpec, Vec<u8>)> {
    let anim = parse_oot_anim(obj, anim_off)?;
    let frame_count = anim.frame_count.max(0);
    if frame_count <= 0 || frame_count > u16::MAX as i32 {
        eprintln!("skm: invalid actor animation frame_count {frame_count}");
        return None;
    }

    let mut out = Vec::with_capacity(frame_count as usize * joint_count * 6);
    for f in 0..frame_count {
        let joints = get_oot_frame_data(obj, &anim, f, joint_count);
        for (j, xyz) in joints.iter().enumerate() {
            for &axis in xyz {
                let mut val = axis as i32;
                if j == 0 {
                    val /= MODEL_SCALE;
                }
                push_s16(&mut out, val as i16);
            }
        }
    }

    Some((
        AnimSpec {
            name: "actor",
            frame_count: frame_count as u16,
            offset: 0,
            loop_: true,
        },
        out,
    ))
}

fn get_oot_frame_data(obj: &[u8], anim: &OoTAnimHeader, frame: i32, count: usize) -> Vec<[i16; 3]> {
    let smax = anim.static_index_max as usize;
    let mut out = Vec::with_capacity(count);
    for j in 0..count {
        let ji = anim.joint_indices + j * 6;
        if ji + 6 > obj.len() {
            out.push([0, 0, 0]);
            continue;
        }
        let mut xyz = [0i16; 3];
        for (c, dst) in xyz.iter_mut().enumerate() {
            let index = be_u16(obj, ji + c * 2) as usize;
            let elem = if index < smax {
                index
            } else {
                index + frame.max(0) as usize
            };
            let p = anim.frame_data + elem * 2;
            *dst = if p + 2 <= obj.len() {
                be_s16(obj, p)
            } else {
                0
            };
        }
        out.push(xyz);
    }
    out
}

// ── SKM binary writer ────────────────────────────────────────────────────────

/// The runtime's `SKEL_VSHIFT`: its limb matrices carry these bits instead.
const VSHIFT: u32 = 2;
/// `skeleton::UNLIT`.
const UNLIT: i16 = i16::MIN;

/// A Q12 component of an s8 normal byte (127 -> 4095).
fn normal_q12(n: i8) -> i16 {
    (i16::from(n) << 5) + i16::from(n >> 2)
}

const LIMB_DESC_SIZE: usize = 12;
const ANIM_DESC_SIZE: usize = 8;
const TEX_DESC_SIZE: usize = 12;

/// Serialise the whole SKM blob. Layout documented at the top of this file and
/// in `reference/psn00b-src/skm.h`; this writer is byte-compatible with
/// `extract_skeleton.py::export_skm` (single-animation case).
pub(crate) fn write_skm(
    limbs: &[Limb],
    meshes: &[Chunk],
    normals: &[Vec<Option<[i8; 3]>>],
    anims: &[AnimSpec],
    frame_data: &[Vec<u8>],
    textures: &[Ps1Texture],
    swaps: &[(usize, Vec<Ps1Texture>)],
    face_materials: &[Vec<u32>],
    faces: &[Vec<u8>],
) -> Vec<u8> {
    let num_limbs = limbs.len();
    let num_anims = anims.len();
    let num_tex = textures.len();
    assert_eq!(face_materials.len(),num_limbs);
    let mut materials = Vec::<u32>::new();
    let mut material_ids = HashMap::<u32,u8>::new();

    // ── mesh section: per-limb Pos|Color|Uv(pad4)|Tri|Mtx(pad4)|Nxy, contiguous ──
    // Mtx is the per-vertex flex matrix-limb tag.
    let mut reach = 0;
    let mut mesh_data: Vec<u8> = Vec::new();
    for (li, m) in meshes.iter().enumerate() {
        assert_eq!(face_materials[li].len(),m.tris.len());
        let nv = m.verts.len();
        assert!(nv <= 255, "SKM limb {li} vertex count exceeds index capacity");
        assert_eq!(nv, m.colors.len());
        assert_eq!(nv, m.uvs.len());
        assert_eq!(nv, m.mtx.len());
        assert_eq!(Some(nv), normals.get(li).map(Vec::len));
        assert!(m.tris.iter().all(|t| [t.v0,t.v1,t.v2].iter().all(|&k| (k as usize) < nv)), "SKM limb {li} face index outside vertex array");
        // What the runtime loads into the GTE (`skeleton::Pos`): the position shifted down, and the normal's Q12 z, UNLIT when the
        // vertex keeps its authored RGBA (its DL had G_LIGHTING off).
        for (k, v) in m.verts.iter().enumerate() {
            reach = [v.x, v.y, v.z].iter().map(|&c| i32::from(c).abs()).sum::<i32>().max(reach);
            push_s16(&mut mesh_data, v.x >> VSHIFT);
            push_s16(&mut mesh_data, v.y >> VSHIFT);
            push_s16(&mut mesh_data, v.z >> VSHIFT);
            push_s16(&mut mesh_data, normals[li][k].map_or(UNLIT, |n| normal_q12(n[2])));
        }
        for c in &m.colors {
            mesh_data.extend_from_slice(&[c.r, c.g, c.b, c.a]);
        }
        for uv in &m.uvs {
            mesh_data.extend_from_slice(&[uv.u, uv.v]);
        }
        while mesh_data.len() % 4 != 0 {
            mesh_data.push(0); // pad the UV block to 4 B
        }
        // SKM Tri is 4 bytes: v0,v1,v2,tex_id, with bit 7 of tex_id set for a
        // double-sided tri (texture ids stay under 128).
        debug_assert_eq!(nv, m.colors.len());
        debug_assert_eq!(nv, m.uvs.len());
        debug_assert_eq!(nv, m.mtx.len());
        for (t,&word) in m.tris.iter().zip(&face_materials[li]) {
            assert!(crate::skm_material::valid(word,num_tex),"invalid SKM material word");
            let id = *material_ids.entry(word).or_insert_with(|| {
                assert!(materials.len()<128,"SKM material table overflow");
                let id=materials.len() as u8; materials.push(word); id
            });
            let ds = if t.flags & crate::model::TRI_DOUBLE_SIDED != 0 { 0x80 } else { 0 };
            mesh_data.extend_from_slice(&[t.v0, t.v1, t.v2, id | ds]);
        }
        // Mtx[nv]: per-vertex flex matrix-limb tag (default = the limb itself).
        mesh_data.extend_from_slice(&m.mtx);
        while mesh_data.len() % 4 != 0 {
            mesh_data.push(0); // pad the Mtx block to 4 B
        }
        // Nxy[nv]: the rest of the N64 vertex normal, in the limb's model space. The runtime lights these vertices from the scene
        // rig; the baked grey in Color stays for builds that do not (the title).
        for n in &normals[li] {
            let [x, y, _] = n.unwrap_or_default();
            push_s16(&mut mesh_data, normal_q12(x));
            push_s16(&mut mesh_data, normal_q12(y));
        }
    }

    // ── animation section: AnimDesc[num_anims] then the concatenated frame runs ──
    // data_offset is measured from the animation-data base (just past AnimDesc[]).
    let mut anim_offsets: Vec<u32> = Vec::with_capacity(num_anims);
    let mut anim_data_size = 0usize;
    for fb in frame_data {
        anim_offsets.push(anim_data_size as u32);
        anim_data_size += fb.len();
    }

    // ── texture section: TexDesc[] then per-texture pixels+CLUT (pad4) ──
    let mut tex_data: Vec<u8> = Vec::new();
    let mut tex_offsets: Vec<u32> = Vec::with_capacity(num_tex);
    for t in textures {
        tex_offsets.push(tex_data.len() as u32);
        tex_data.extend_from_slice(&t.pixels);
        for &c in &t.clut {
            push_u16(&mut tex_data, c);
        }
        while tex_data.len() % 4 != 0 {
            tex_data.push(0);
        }
    }

    // ── section offsets ──
    let material_start = align4(28 + num_limbs * LIMB_DESC_SIZE);
    let mesh_start = align4(material_start + materials.len()*4);
    let anim_start = align4(mesh_start + mesh_data.len());
    let tex_start = align4(anim_start + num_anims * ANIM_DESC_SIZE + anim_data_size);
    let total = tex_start + num_tex * TEX_DESC_SIZE + tex_data.len();

    let mut buf: Vec<u8> = Vec::with_capacity(total);

    buf.extend_from_slice(b"SKM\x05");
    buf.push(num_limbs as u8);
    buf.push(num_anims as u8);
    push_u16(&mut buf, num_tex as u16);
    push_u32(&mut buf, mesh_start as u32);
    push_u32(&mut buf, anim_start as u32);
    push_u32(&mut buf, tex_start as u32);
    push_u16(&mut buf, materials.len() as u16);
    push_u16(&mut buf, u16::try_from(reach).expect("SKM vertex reach"));
    push_u32(&mut buf, material_start as u32);

    // LimbDesc[] (12 B each).
    for (limb, mesh) in limbs.iter().zip(meshes.iter()) {
        push_s16(&mut buf, limb.joint[0]);
        push_s16(&mut buf, limb.joint[1]);
        push_s16(&mut buf, limb.joint[2]);
        buf.push(limb.child);
        buf.push(limb.sibling);
        push_u16(&mut buf, mesh.verts.len() as u16);
        push_u16(&mut buf, mesh.tris.len() as u16);
    }

    pad_to(&mut buf, material_start);
    for word in &materials { push_u32(&mut buf,*word); }
    pad_to(&mut buf, mesh_start);
    buf.extend_from_slice(&mesh_data);

    pad_to(&mut buf, anim_start);
    // AnimDesc[] (8 B each): frame_count u16, flags u8 (bit0=loop), reserved u8,
    // data_offset u32 (from the frame-data base, just past this array).
    for (a, &off) in anims.iter().zip(anim_offsets.iter()) {
        push_u16(&mut buf, a.frame_count);
        buf.push(if a.loop_ { 1 } else { 0 });
        buf.push(0);
        push_u32(&mut buf, off);
    }
    for fb in frame_data {
        buf.extend_from_slice(fb);
    }

    pad_to(&mut buf, tex_start);
    // TexDesc[] (12 B each): width,height u16; format u8 (0=4bit,1=8bit);
    // num_clut_colors u8 (0 => 256); reserved u16; data_offset u32.
    for (t, &off) in textures.iter().zip(tex_offsets.iter()) {
        push_u16(&mut buf, t.width);
        push_u16(&mut buf, t.height);
        buf.push(t.format);
        buf.push((t.clut.len() & 0xFF) as u8);
        push_u16(&mut buf, 0);
        push_u32(&mut buf, off);
    }
    buf.extend_from_slice(&tex_data);

    // Swap trailer: per target `(texture u16, alternates u16, offset u32)`, then each
    // alternate as `(pixel bytes u32, CLUT entries u32, pixels, CLUT)` (pad4), then the
    // footer `(records offset u32, count u16, version u16 = 1, "SWAP")`. A pose bank (no textures) with face bytes has the trailer
    // with no records, for its face block.
    if !swaps.is_empty() || faces.iter().flatten().any(|&b| b != 0) {
        let aligned = align4(buf.len());
        pad_to(&mut buf, aligned);
        let recs_off = buf.len();
        let mut data: Vec<u8> = Vec::new();
        let data_base = recs_off + swaps.len() * 8;
        let mut heads: Vec<u8> = Vec::new();
        for (tex, alts) in swaps {
            push_u16(&mut heads, *tex as u16);
            push_u16(&mut heads, alts.len() as u16);
            push_u32(&mut heads, (data_base + data.len()) as u32);
            for a in alts {
                push_u32(&mut data, a.pixels.len() as u32);
                push_u32(&mut data, a.clut.len() as u32);
                data.extend_from_slice(&a.pixels);
                while data.len() % 4 != 0 {
                    data.push(0);
                }
                for &c in &a.clut {
                    push_u16(&mut data, c);
                }
                while data.len() % 4 != 0 {
                    data.push(0);
                }
            }
        }
        buf.extend_from_slice(&heads);
        buf.extend_from_slice(&data);
        // Footer version 2 adds the face block in front of the footer: one byte per frame of every clip in order (the runtime sums the
        // AnimDesc frame counts to find a clip), padded to 4, then the block's unpadded length as a u32. Relative to the end of the
        // blob, so `clippack::pack_blob` (which moves the absolute offsets after the animation section) leaves it alone.
        let face_bytes: Vec<u8> = faces.iter().flatten().copied().collect();
        let version = if face_bytes.iter().any(|&b| b != 0) {
            assert_eq!(face_bytes.len(), anims.iter().map(|a| a.frame_count as usize).sum::<usize>(), "face bytes per frame");
            buf.extend_from_slice(&face_bytes);
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            push_u32(&mut buf, face_bytes.len() as u32);
            2
        } else {
            1
        };
        push_u32(&mut buf, recs_off as u32);
        push_u16(&mut buf, swaps.len() as u16);
        push_u16(&mut buf, version);
        buf.extend_from_slice(b"SWAP");
    }

    buf
}

// ── vertex lighting ──────────────────────────────────────────────────────────

/// Bake the fixed directional light into a neutral grey shade (0..255) from an
/// N64 vertex normal (s8 components). Reproduces the N64 RSP diffuse term
/// `shade = ambient + diffuse * max(0, n . L)`, normalised so a normal facing
/// straight into the light hits the diffuse peak and a back-facing one floors at
/// `SHADE_AMBIENT`. Output is greyscale so the texture carries all hue (incl. the
/// green tunic tint); the runtime modulates `texel * (shade >> 1) / 128`.
#[inline]
fn shade_from_normal(nx: i8, ny: i8, nz: i8) -> u8 {
    // n . L in s8*s8 space, then normalise by 127*127 (both unit-ish, |.|~=127)
    // to a 0..=1 fraction expressed in 1/128ths -- integer-only, no f32 needed.
    let dot = nx as i32 * LIGHT_DIR[0] + ny as i32 * LIGHT_DIR[1] + nz as i32 * LIGHT_DIR[2];
    let lit = (dot.max(0) * 128 / (127 * 127)).min(128); // 0..=128
    (SHADE_AMBIENT + SHADE_DIFFUSE * lit / 128).clamp(0, 255) as u8
}

// ── byte helpers (mirror prm.rs) ─────────────────────────────────────────────

/// Twice the bytes-per-texel for an N64 image size class (so 4-bit -> 1 stays an
/// integer): 4b=1, 8b=2, 16b=4, 32b=8. Used to recover loaded texture dims from
/// G_LOADBLOCK + the render tile's `line`/`siz` without floating point.
#[inline]
fn bytes_per_texel_x2(siz: u8) -> u32 {
    match siz {
        0 => 1, // 4-bit  (0.5 B/texel)
        1 => 2, // 8-bit
        2 => 4, // 16-bit
        3 => 8, // 32-bit
        _ => 0,
    }
}

#[inline]
fn align4(n: usize) -> usize {
    (n + 3) & !3
}

#[inline]
fn pad_to(v: &mut Vec<u8>, target: usize) {
    while v.len() < target {
        v.push(0);
    }
}

#[inline]
fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_s16(v: &mut Vec<u8>, x: i16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The empty carry and kick slots are refused by the cook the moment the scene data could start them: a rock, a pot, a rock ring,
    /// a crate or a Cucco in any room or header for the carry; any chest but the Kokiri Sword's for the kick. The original's lists
    /// pass (needs the ROM, like the tests above), and the Deku Tree's own chests would be refused for the kick, which its bank keeps.
    #[test]
    fn empty_carry_and_kick_slots_are_refused_when_the_scene_can_start_them() {
        use crate::actor::Actor;
        let at = |id, params| (3usize, Actor { id, pos: [0; 3], rot: [0; 3], params });
        assert!(carry_refusal(&[at(0x0125, 0), at(0x000A, 0x5905), at(0x0015, 3)]).is_none());
        for &id in CARRY_OFFERERS {
            assert!(carry_refusal(&[at(0x0125, 0), at(id, 0)]).is_some(), "{id:#x}");
        }
        assert!(kick_refusal(&[at(0x000A, 0x04E0), at(0x014E, 0)]).is_none());
        assert!(kick_refusal(&[at(0x000A, 0x04E0), at(0x000A, 0x5905)]).is_some());
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let or = |var: &str, rel: &str| std::env::var_os(var).map(std::path::PathBuf::from).unwrap_or_else(|| root.join(rel));
        let (rom_path, seg) = (or("OOT_ROM", "rom/baserom.z64"), or("OOT_SEGMENTS", "third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        if !rom_path.exists() || !seg.exists() {
            eprintln!("scene half of the refusal test skipped: no ROM");
            return;
        }
        let rom = Rom::load(&rom_path, &seg).expect("rom");
        let tree = crate::actor::scene_actors_all(&rom, "ydan").expect("ydan");
        let forest = crate::actor::scene_actors_all(&rom, "spot04").expect("spot04");
        // Rooms 0..=10 hold actors; room 11 (the exit floor) has no actor list.
        assert_eq!(tree.iter().map(|(r, _)| *r).max(), Some(10));
        assert_eq!(forest.iter().map(|(r, _)| *r).max(), Some(2));
        assert_eq!(carry_refusal(&tree), None);
        assert!(tree.iter().any(|(_, a)| a.id == 0x0125));
        assert_eq!(kick_refusal(&forest), None);
        assert!(kick_refusal(&tree).is_some());
        assert!(carry_refusal(&forest).is_some());
    }

    /// The opening bank holds the two retail clips the wake-up beat plays (cue 30 `okiagari`, cue 31 `tatiagari`) with their
    /// frame counts from `link_animetion.xml`. Needs the ROM (`rom/baserom.z64`, gitignored); without it the test says so and passes.
    #[test]
    fn opening_bank_has_okiagari_and_tatiagari() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom_path, seg) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        if !rom_path.exists() || !seg.exists() {
            eprintln!("opening_bank test skipped: no ROM");
            return;
        }
        let rom = Rom::load(&rom_path, &seg).expect("rom");
        let model = opening_bank_model(&rom).expect("opening bank");
        let table: Vec<(&str, u16)> = model.anims.iter().map(|a| (a.name, a.frame_count)).collect();
        assert_eq!(table, [("okiagari", 365), ("tatiagari", 110), ("wait2", 30), ("wait3", 30)]);
        for (spec, data) in model.anims.iter().zip(&model.frame_data) {
            assert_eq!(data.len(), spec.frame_count as usize * FRAME_SIZE, "{}", spec.name);
        }
    }

    /// The ending bank: the four cue poses, then gPlayerAnim_link_okarina_warp_goal (45 frames) for the blue warp's arrival, each
    /// read whole from link_animetion. Needs the ROM, like the test above.
    #[test]
    fn ending_bank_ends_with_the_blue_warp_arrival() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom_path, seg) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        if !rom_path.exists() || !seg.exists() {
            eprintln!("ending bank test skipped: no ROM");
            return;
        }
        let rom = Rom::load(&rom_path, &seg).expect("rom");
        let specs = ending_link_specs();
        let table: Vec<(&str, u16)> = specs.iter().map(|a| (a.name, a.frame_count)).collect();
        assert_eq!(table, [("standup_wait", 30), ("standup", 78), ("get2", 20), ("get3", 20), ("okarina_warp_goal", 45)]);
        let data = rom.file_by_name(ANIMATION_DMA_FILE).expect("link_animetion");
        for spec in &specs {
            assert_eq!(extract_animation(&data, spec).len(), spec.frame_count as usize * FRAME_SIZE, "{}", spec.name);
        }
    }

    /// The nightmare's thinned `furimuki` turn has no limb that swings more than a quarter turn on any angle between two keys
    /// (the source switches Euler forms on limbs 1, 9 and 16, which blended keys turned into a one-frame twitch), and every key
    /// is still the source frame's rotation. Needs the ROM, like the test above.
    #[test]
    fn thinned_furimuki_keys_are_euler_continuous() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom_path, seg) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        if !rom_path.exists() || !seg.exists() {
            eprintln!("furimuki test skipped: no ROM");
            return;
        }
        let rom = Rom::load(&rom_path, &seg).expect("rom");
        let data = rom.file_by_name(ANIMATION_DMA_FILE).expect("animations");
        let spec = AnimSpec { name: "furimuki", frame_count: 21, offset: 0x000B_BE70, loop_: false };
        let out = extract_animation(&data, &spec);
        let value = |f: usize, i: usize| i16::from_le_bytes([out[2 * (f * FRAME_VALUES + i)], out[2 * (f * FRAME_VALUES + i) + 1]]);
        let same = |a: [i16; 3], b: [i16; 3]| {
            a == b || a == [b[0].wrapping_add(i16::MIN), i16::MIN.wrapping_sub(b[1]), b[2].wrapping_add(i16::MIN)]
        };
        for f in 0..21 {
            for limb in 0..NUM_LIMBS {
                let k = 3 * (limb + 1);
                let src = spec.offset + (f * 4).min(79) * N64_FRAME_STRIDE;
                let orig = [0, 1, 2].map(|i| be_s16(&data, src + 2 * (k + i)) as i16);
                let key = [0, 1, 2].map(|i| value(f, k + i));
                assert!(same(key, orig), "key {f} limb {limb}: {key:?} is not {orig:?}");
                if limb == 0 {
                    assert_eq!(key, orig, "the root limb keeps its form");
                }
                if f > 0 && limb > 0 {
                    for i in 0..3 {
                        let d = value(f, k + i).wrapping_sub(value(f - 1, k + i));
                        assert!(i32::from(d).abs() <= 0x4000, "key {f} limb {limb} angle {i} turns by {d}");
                    }
                }
            }
        }
    }

    /// Every sword-move clip names the decomp's `link_animetion.xml` entry (offset and frame count) it was cooked from.
    #[test]
    fn sword_move_specs_match_the_animation_table() {
        let xml_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/oot/assets/xml/misc/link_animetion.xml");
        let Ok(xml) = std::fs::read_to_string(&xml_path) else { eprintln!("sword_move_specs test skipped: no decomp checkout"); return; };
        for spec in stick_strikes() {
            let key = format!("Name=\"gPlayerAnim_link_{}_Data\" FrameCount=\"{}\" Offset=\"0x{:X}\"",
                spec.name, spec.frame_count, spec.offset);
            assert!(xml.contains(&key), "{key}");
            assert!(!spec.loop_);
        }
        let source = [
            "normal_kiru_finsh", "normal_kiru_finsh_end", "Lside_kiru_finsh", "Lside_kiru_finsh_end", "Rside_kiru_finsh", "Rside_kiru_finsh_end",
            "pierce_kiru_finsh", "pierce_kiru_finsh_end", "power_kiru_start", "power_kiru_wait", "power_kiru_wait_end", "rolling_kiru",
            "rolling_kiru_end", "Wrolling_kiru", "Wrolling_kiru_end", "Lpower_jump_kiru", "Lpower_jump_kiru_hit", "power_jump_kiru_end",
            "backturn_jump", "backturn_jump_end", "Lside_jump", "Lside_jump_end", "Rside_jump", "Rside_jump_end", "power_kiru_startL",
            "^anchor_normal_kiru_finsh_endR", "^anchor_Lside_kiru_finsh_endR", "^anchor_Rside_kiru_finsh_endR", "^anchor_pierce_kiru_finsh_endR",
            "^anchor_rolling_kiru_endR", "backturn_jump_endR", "Lside_jump_endL", "Rside_jump_endR", "power_kiru_walk", "power_kiru_side_walk",
        ];
        let specs = sword_move_specs();
        assert_eq!(specs.len(), source.len());
        for (spec, name) in specs.iter().zip(source) {
            // A leading `^` names a clip outside the fighter group (`gPlayerAnim_link_anchor_*`).
            let key = match name.strip_prefix('^') {
                Some(other) => format!("gPlayerAnim_link_{other}_Data\" FrameCount=\""),
                None => format!("gPlayerAnim_link_fighter_{name}_Data\" FrameCount=\""),
            };
            let line = xml.lines().find(|l| l.contains(&key)).unwrap_or_else(|| panic!("{name} missing"));
            let rest = &line[line.find("FrameCount=\"").unwrap() + 12..];
            let frames: u16 = rest[..rest.find('"').unwrap()].parse().unwrap();
            let off = rest[rest.find("Offset=\"0x").unwrap() + 10..].split('"').next().unwrap();
            assert_eq!((spec.frame_count, spec.offset), (frames, usize::from_str_radix(off, 16).unwrap()), "{name}");
        }
        assert_eq!(specs.iter().filter(|s| s.loop_).count(), 3);
    }

    /// The slope clips are `link_animetion.xml`'s `gPlayerAnim_link_normal_*_slope_slip*` entries.
    #[test]
    fn slope_slip_specs_match_the_animation_table() {
        let xml_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/oot/assets/xml/misc/link_animetion.xml");
        let Ok(xml) = std::fs::read_to_string(&xml_path) else { eprintln!("slope_slip_specs test skipped: no decomp checkout"); return; };
        for spec in slope_slip_specs() {
            let key = format!("gPlayerAnim_link_normal_{}_Data\" FrameCount=\"", spec.name);
            let line = xml.lines().find(|l| l.contains(&key)).unwrap_or_else(|| panic!("{} missing", spec.name));
            let rest = &line[line.find("FrameCount=\"").unwrap() + 12..];
            let frames: u16 = rest[..rest.find('"').unwrap()].parse().unwrap();
            let off = rest[rest.find("Offset=\"0x").unwrap() + 10..].split('"').next().unwrap();
            assert_eq!((spec.frame_count, spec.offset), (frames, usize::from_str_radix(off, 16).unwrap()), "{}", spec.name);
            assert_eq!(spec.loop_, !spec.name.ends_with("_end") && !spec.name.contains("_end_"), "{}", spec.name);
        }
    }

    /// The short chest opening's clip is `link_animetion.xml`'s `gPlayerAnim_link_normal_box_kick`, the bank's last clip.
    #[test]
    fn box_kick_spec_matches_the_animation_table() {
        let xml_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/oot/assets/xml/misc/link_animetion.xml");
        let Ok(xml) = std::fs::read_to_string(&xml_path) else { eprintln!("box_kick_spec test skipped: no decomp checkout"); return; };
        let spec = box_kick_spec();
        let line = xml.lines().find(|l| l.contains("gPlayerAnim_link_normal_box_kick_Data\" FrameCount=\"")).expect("box_kick missing");
        let rest = &line[line.find("FrameCount=\"").unwrap() + 12..];
        let frames: u16 = rest[..rest.find('"').unwrap()].parse().unwrap();
        let off = rest[rest.find("Offset=\"0x").unwrap() + 10..].split('"').next().unwrap();
        assert_eq!((spec.frame_count, spec.offset, spec.loop_), (frames, usize::from_str_radix(off, 16).unwrap(), false));
    }

    /// The rebound clips are `link_animetion.xml`'s `gPlayerAnim_link_fighter_rebound` and `_reboundR`, the bank's last two.
    #[test]
    fn rebound_specs_match_the_animation_table() {
        let xml_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/oot/assets/xml/misc/link_animetion.xml");
        let Ok(xml) = std::fs::read_to_string(&xml_path) else { eprintln!("rebound_specs test skipped: no decomp checkout"); return; };
        for spec in rebound_specs() {
            let key = format!("gPlayerAnim_link_fighter_{}_Data\" FrameCount=\"", spec.name);
            let line = xml.lines().find(|l| l.contains(&key)).unwrap_or_else(|| panic!("{} missing", spec.name));
            let rest = &line[line.find("FrameCount=\"").unwrap() + 12..];
            let frames: u16 = rest[..rest.find('"').unwrap()].parse().unwrap();
            let off = rest[rest.find("Offset=\"0x").unwrap() + 10..].split('"').next().unwrap();
            assert_eq!((spec.frame_count, spec.offset, spec.loop_), (frames, usize::from_str_radix(off, 16).unwrap(), false), "{}", spec.name);
        }
    }

/// The stick's jump slash recovery is `link_animetion.xml`'s `gPlayerAnim_link_fighter_Lpower_jump_kiru_end`, the bank's last clip.
    #[test]
    fn long_jump_end_spec_matches_the_animation_table() {
        let xml_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/oot/assets/xml/misc/link_animetion.xml");
        let Ok(xml) = std::fs::read_to_string(&xml_path) else { eprintln!("long_jump_end_spec test skipped: no decomp checkout"); return; };
        let spec = long_jump_end_spec();
        let key = format!("gPlayerAnim_link_fighter_Lpower_jump_kiru_end_Data\" FrameCount=\"{}\" Offset=\"0x{:X}\"", spec.frame_count, spec.offset);
        assert!(xml.contains(&key), "{key}");
        assert_eq!(universal_clip_specs()[98].name, spec.name);
        for (spec, name) in stick_change_specs().iter().zip(["fighter_fighter2long", "hammer_long2free"]) {
            let key = format!("gPlayerAnim_link_{name}_Data\" FrameCount=\"{}\" Offset=\"0x{:X}\"", spec.frame_count, spec.offset);
            assert!(xml.contains(&key), "{key}");
        }
        assert_eq!(universal_clip_specs().len(), 101);
    }

    fn vertex_data(xs: impl IntoIterator<Item = i16>) -> Vec<u8> {
        let mut data = Vec::new();
        for x in xs {
            let mut v = [0u8; 16];
            v[..2].copy_from_slice(&(x * MODEL_SCALE as i16).to_be_bytes());
            v[12..].copy_from_slice(&[80, 90, 100, 255]);
            data.extend_from_slice(&v);
        }
        data
    }

    #[test]
    fn full_vertex_load_reclaims_duplicates_and_overwrites_cache() {
        let mut segs = Segments::new();
        segs.set(6, vertex_data((0..255).map(|i| i % 200).chain(200..204)));
        let mut w = LimbWalker::new(&segs);
        w.geom_mode = 0;
        let mut expected = Vec::new();
        for p in (0..224).step_by(32) {
            w.op_vtx((32 << 12) | (32 << 1), 0x0600_0000 + p * 16);
            w.emit_tri(0, 1, 2);
            expected.push(std::array::from_fn::<_,3,_>(|j| {
                let (v,c,u,n) = w.read_vertex(0x0600_0000 + (p + j as u32) * 16);
                vertex_key(v,c,u,n,0)
            }));
        }
        w.op_vtx((31 << 12) | (31 << 1), 0x0600_0000 + 224 * 16);
        w.emit_tri(0, 1, 2);
        expected.push(std::array::from_fn::<_,3,_>(|j| {
            let (v,c,u,n) = w.read_vertex(0x0600_0000 + (224 + j as u32) * 16);
            vertex_key(v,c,u,n,0)
        }));
        w.op_vtx((4 << 12) | (4 << 1), 0x0600_0000 + 255 * 16);
        w.emit_tri(0, 1, 3);
        expected.push(std::array::from_fn::<_,3,_>(|j| {
            let (v,c,u,n) = w.read_vertex(0x0600_0000 + (255 + [0,1,3][j]) * 16);
            vertex_key(v,c,u,n,0)
        }));
        assert_eq!(w.mesh.verts.len(), 204);
        assert_eq!(w.mesh.tris.len(), expected.len());
        for (tri, source) in w.mesh.tris.iter().zip(expected) {
            assert_eq!([w.vertex_key_at(tri.v0 as usize).0,w.vertex_key_at(tri.v1 as usize).0,w.vertex_key_at(tri.v2 as usize).0], source);
        }
    }

    #[test]
    fn decoded_vertex_identity_keeps_normals_uvs_alpha_and_matrices() {
        let v = Vtx::default();
        let c = Rgba { a: 255, ..Rgba::default() };
        let u = Uv::default();
        let key = vertex_key(v,c,u,Some([1,2,3]),0);
        assert_ne!(key, vertex_key(v,c,u,Some([1,2,4]),0));
        assert_ne!(key, vertex_key(v,c,u,Some([1,2,3]),1));
        assert_ne!(key, vertex_key(v,c,Uv { u:1,v:0 },Some([1,2,3]),0));
        assert_ne!(key, vertex_key(v,Rgba { a:254,..c },u,Some([1,2,3]),0));
        assert_ne!(key, vertex_key(v,c,u,None,0));
    }

    #[test]
    #[should_panic(expected = "exceeds 255 distinct vertices")]
    fn unique_vertex_overflow_fails_closed() {
        let mut segs = Segments::new();
        segs.set(6, vertex_data(0..256));
        let mut w = LimbWalker::new(&segs);
        w.geom_mode = 0;
        for p in (0..256).step_by(32) {
            w.op_vtx((32 << 12) | (32 << 1), 0x0600_0000 + p * 16);
        }
    }

    fn limb(child: u8, sibling: u8) -> Limb {
        Limb { joint: [0; 3], child, sibling, dl_near: 0x0600_0000, matrix: true }
    }

    #[test]
    fn combiner_env_reference_detected_in_any_slot() {
        // gsDPSetCombineLERP(TEXEL0, 0, ENVIRONMENT, 0, ...): a0 = 1, c0 = 5.
        let w0 = (1u32 << 20) | (5 << 15);
        assert!(combine_uses_env(w0, 0));
        // Second-cycle d1 slot = ENVIRONMENT.
        assert!(combine_uses_env(0, 5 << 6));
        // TEXEL0 * SHADE: no ENV anywhere.
        let w0 = (1u32 << 20) | (4 << 15);
        assert!(!combine_uses_env(w0, 0));
    }

    #[test]
    fn newgame_equip_clears_sheath_and_opens_hands() {
        let mut limbs: Vec<Limb> = (0..21).map(|_| limb(0xFF, 0xFF)).collect();
        limbs[LIMB_SHEATH].dl_near = 0x0601_5248; // gLinkChildSwordAndSheathNearDL
        apply_equip(&mut limbs, LinkEquip::ChildNewGame);
        assert_eq!(limbs[LIMB_SHEATH].dl_near, 0);
        assert!(limbs[LIMB_SHEATH].matrix, "a NULLed limb keeps its flex matrix slot");
        assert_eq!(limbs[LIMB_L_HAND].dl_near, 0x0601_3CB0);
        assert_eq!(limbs[LIMB_R_HAND].dl_near, 0x0601_41C0);
        // Table leaves everything alone.
        let mut t: Vec<Limb> = (0..21).map(|_| limb(0xFF, 0xFF)).collect();
        t[LIMB_SHEATH].dl_near = 0x0601_5248;
        apply_equip(&mut t, LinkEquip::Table);
        assert_eq!(t[LIMB_SHEATH].dl_near, 0x0601_5248);
    }

    #[test]
    fn equip_parses_every_state() {
        assert_eq!(LinkEquip::parse("newgame"), Some(LinkEquip::ChildNewGame));
        assert_eq!(LinkEquip::parse("kokiri-deku"), Some(LinkEquip::ChildKokiriSwordDekuShield));
        assert_eq!(LinkEquip::parse("title-adult"), Some(LinkEquip::AdultTitle));
        assert_eq!(LinkEquip::parse("nope"), None);
    }

    #[test]
    fn draw_order_is_preorder_child_before_sibling() {
        // 0 -> child 1 (sibling 3); 1 -> child 2; 3 leaf; 4 unreachable.
        let limbs = vec![limb(1, 0xFF), limb(2, 3), limb(0xFF, 0xFF), limb(0xFF, 0xFF), limb(0xFF, 0xFF)];
        assert_eq!(draw_order(&limbs), vec![0, 1, 2, 3, 4]);
        let limbs = vec![limb(1, 0xFF), limb(0xFF, 2), limb(3, 0xFF), limb(0xFF, 0xFF)];
        assert_eq!(draw_order(&limbs), vec![0, 1, 2, 3]);
    }

    #[test]
    fn clamp_axis_pins_texel_coordinate_on_a_copy_of_the_vertex() {
        // A 16x16 texture clamped in S only: s = -3 and 20 texels pin to 0 / 15, t wraps.
        let mut v = [0u8; 32];
        v[8..10].copy_from_slice(&((-3i16) << 5).to_be_bytes());
        v[10..12].copy_from_slice(&((20i16) << 5).to_be_bytes());
        v[24..26].copy_from_slice(&((20i16) << 5).to_be_bytes());
        v[26..28].copy_from_slice(&((5i16) << 5).to_be_bytes());
        let mut segs = Segments::new();
        segs.set(6, v.to_vec());
        let mut lw = LimbWalker::new(&segs);
        lw.op_vtx(0x0100_0000 | (2 << 12) | (2 << 1), 0x0600_0000);
        let tex = PendingTex { timg: 0, width: 16, height: 16, fmt: FMT_I, siz: 1, cms: 2, cmt: 0 };
        assert_eq!(lw.mesh.uvs[0].u, 125, "a loaded vertex keeps the unclamped coordinate");
        // The first triangle fixes each vertex in place.
        let (a, b) = (lw.clamped_vertex(0, tex), lw.clamped_vertex(1, tex));
        assert_eq!((a, b), (0, 1));
        assert_eq!((lw.mesh.uvs[0].u, lw.mesh.uvs[0].v), (128, (20 + 128) as u8));
        assert_eq!((lw.mesh.uvs[1].u, lw.mesh.uvs[1].v), ((15 + 128) as u8, (5 + 128) as u8));
        assert_eq!(lw.clamped_vertex(0, tex), 0, "the same texture reuses the vertex");
        // A texture that needs another coordinate gets a copy, once.
        let free = PendingTex { cms: 0, ..tex };
        let copy = lw.clamped_vertex(0, free);
        assert_eq!(copy, 2);
        assert_eq!((lw.mesh.uvs[2].u, lw.mesh.uvs[2].v), (125, (20 + 128) as u8));
        assert_eq!(lw.clamped_vertex(0, free), copy);
        assert_eq!(lw.mesh.verts.len(), 3);
    }

    fn polygon_area(points: &[[i32; 2]]) -> i32 {
        let twice: i32 = (0..points.len())
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        twice.abs()
    }

    #[test]
    fn clamp_edge_cut_keeps_the_texture_scale_inside_and_pins_outside() {
        // Position x = texel s and y = texel t, so an exact cut keeps x == s on every corner.
        let corners = [(-8i16, 0i16), (24, 0), (8, 16)];
        let mut data = Vec::new();
        for (s, t) in corners {
            let mut v = [0u8; 16];
            v[0..2].copy_from_slice(&(s * MODEL_SCALE as i16).to_be_bytes());
            v[2..4].copy_from_slice(&(t * MODEL_SCALE as i16).to_be_bytes());
            v[8..10].copy_from_slice(&(s << 5).to_be_bytes());
            v[10..12].copy_from_slice(&(t << 5).to_be_bytes());
            v[12..].copy_from_slice(&[80, 90, 100, 255]);
            data.extend_from_slice(&v);
        }
        let mut segs = Segments::new();
        segs.set(6, data);
        let mut lw = LimbWalker::new(&segs);
        lw.geom_mode = 0;
        lw.op_vtx((3 << 12) | (3 << 1), 0x0600_0000);
        let tex = PendingTex { timg: 0x0800_0000, width: 16, height: 16, fmt: FMT_I, siz: 1, cms: 2, cmt: 0 };
        assert!(lw.straddles_clamp_edge([0, 1, 2], tex));
        assert!(!lw.straddles_clamp_edge([0, 1, 2], PendingTex { timg: 0x0600_0000, ..tex }), "only face textures are cut");
        let pieces = lw.clamp_pieces([0, 1, 2], tex);
        assert_eq!(pieces.len(), 3, "before, inside and past the texture");
        let mut covered = 0;
        for piece in &pieces {
            for &k in piece {
                let (v, texel) = (lw.mesh.verts[k as usize], lw.mesh_texel[k as usize]);
                assert_eq!(i32::from(v.x), texel[0], "a cut point keeps the triangle's texture mapping");
                assert_eq!(i32::from(v.y), texel[1]);
            }
            let at: Vec<[i32; 2]> = piece.iter().map(|&k| [i32::from(lw.mesh.verts[k as usize].x), i32::from(lw.mesh.verts[k as usize].y)]).collect();
            covered += polygon_area(&at);
            let pinned: Vec<u8> = piece.iter().map(|&k| lw.clamped_vertex(k, tex)).collect();
            assert!(pinned.iter().all(|&k| (128..=143).contains(&lw.mesh.uvs[k as usize].u)), "every piece samples inside the texture");
        }
        assert_eq!(covered, 32 * 16, "the pieces tile the triangle");
        // The middle piece keeps s = 0..15 at full scale; the outer ones collapse onto an edge column.
        let widths: Vec<i32> = pieces
            .iter()
            .map(|p| {
                let s: Vec<i32> = p.iter().map(|&k| i32::from(lw.mesh.uvs[k as usize].u)).collect();
                s.iter().max().unwrap() - s.iter().min().unwrap()
            })
            .collect();
        assert_eq!(widths, [0, 15, 0]);
    }

    /// Saria's eyes (EnSa_Draw: gSariaEyeOpenTex through segments 8 and 9, 32x32, G_TX_CLAMP both axes) are drawn on
    /// triangles whose texel coordinates reach from -39 to 45. The RDP clamps per pixel, so the eye keeps its scale and the
    /// part past the texture shows its edge texels. The cooked eye triangles must cover the same texel area inside the
    /// texture as gSariaHeadDL's eye triangles clipped to it (pinning their corners instead squeezed the eye to fit, and
    /// covered 790 texels of the right eye where the ROM covers 935). Needs the ROM, like the tests above.
    #[test]
    fn saria_eye_keeps_the_rom_texture_scale() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom_path, seg) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        if !rom_path.exists() || !seg.exists() {
            eprintln!("saria eye test skipped: no ROM");
            return;
        }
        let rom = Rom::load(&rom_path, &seg).expect("rom");
        let mut options = ActorSkmOptions {
            draw_setup: Some(crate::material::DrawSetup {
                high: 0x0018_2C10, low: 0xC811_2078, prim: 0, env: 0xFF, combine: [0xFC12_7E03, 0xFF0F_F3FF],
            }),
            split_limbs: true,
            ..Default::default()
        };
        options.segment_offsets = vec![(8, 0x2F48), (9, 0x2F48), (10, 0x3588)];
        let build = build_actor_skm(&rom, "object_sa", 0xB1A0, "object_sa", &[0x21D8], &options).expect("saria");

        // The ROM side: gSariaHeadDL's right-eye vertices (object_sa 0x6418, G_TEXTURE scale 0xFFFF, tile shift 0) and the
        // four triangles its two TRI2s draw, clipped to the 32x32 texture.
        let obj = rom.file_by_name("object_sa").expect("object_sa");
        let texel = |i: usize| -> CutVertex {
            let at = 0x6418 + i * 16;
            let st = [be_s16(&obj, at + 8) as i32 >> 5, be_s16(&obj, at + 10) as i32 >> 5];
            CutVertex { source: None, pos: [0.0; 3], color: [0.0; 4], normal: None, texel: st.map(f64::from), mtx: 0 }
        };
        let mut rom_area = 0.0;
        for tri in [[0, 1, 2], [2, 3, 0], [0, 4, 1], [5, 1, 4]] {
            let mut poly: Vec<CutVertex> = tri.iter().map(|&i| texel(i)).collect();
            for axis in 0..2 {
                poly = clip_polygon(&poly, axis, 0.0, true);
                poly = clip_polygon(&poly, axis, 31.0, false);
            }
            let points: Vec<[f64; 2]> = poly.iter().map(|v| v.texel).collect();
            rom_area += (0..points.len())
                .map(|i| {
                    let (a, b) = (points[i], points[(i + 1) % points.len()]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum::<f64>()
                .abs()
                / 2.0;
        }

        // The cooked side: every triangle sampling the right eye's texture, in its stored (clamped) coordinates.
        let eye = build.tex_truth.iter().position(|t| t.timg_addr == 0x0800_0000).expect("right eye texture");
        assert_eq!((build.tex_truth[eye].width, build.tex_truth[eye].height), (32, 32), "gSariaEyeOpenTex is 32x32");
        let mut cooked_area = 0;
        for mesh in &build.meshes {
            for tri in mesh.tris.iter().filter(|t| t.tex_id as usize == eye) {
                let uv: Vec<[i32; 2]> = [tri.v0, tri.v1, tri.v2]
                    .iter()
                    .map(|&k| [i32::from(mesh.uvs[k as usize].u) - 128, i32::from(mesh.uvs[k as usize].v) - 128])
                    .collect();
                assert!(uv.iter().flatten().all(|c| (0..32).contains(c)), "eye coordinates stay inside the texture");
                cooked_area += polygon_area(&uv);
            }
        }
        let cooked_area = f64::from(cooked_area) / 2.0;
        assert!((cooked_area - rom_area).abs() <= rom_area * 0.03,
            "cooked eye covers {cooked_area} texels, the ROM's {rom_area:.1}");

        // No crack: no vertex lies inside another triangle's edge (a T the PS1 leaves pinholes along), checked across
        // every part (the head limb is split in two). The four points left are the ROM's own T-junctions: none is a
        // clamp cut point, and all four are there with the seam pass switched off too (body and hair, away from the face).
        let all: Vec<Vtx> = build
            .meshes
            .iter()
            .flat_map(|m| m.tris.iter().flat_map(|t| [t.v0, t.v1, t.v2]).map(|k| m.verts[k as usize]))
            .collect();
        let mut points: Vec<(i16, i16, i16)> = Vec::new();
        for mesh in &build.meshes {
            for t in &mesh.tris {
                let ids = [t.v0, t.v1, t.v2];
                for e in 0..3 {
                    let (a, b) = (mesh.verts[ids[e] as usize], mesh.verts[ids[(e + 1) % 3] as usize]);
                    points.extend(
                        all.iter()
                            .filter(|&&p| !ids.iter().any(|&k| same_vtx(mesh.verts[k as usize], p)))
                            .filter(|&&p| on_segment(p, a, b).is_some())
                            .map(|p| (p.x, p.y, p.z)),
                    );
                }
            }
        }
        points.sort_unstable();
        points.dedup();
        assert_eq!(points, [(298, -123, -11), (298, -123, 11), (412, -100, -359), (413, -100, 358)],
            "clamp cuts leave no T-junction in Saria's meshes");
    }
}

/// Original free/one-handed focused locomotion clips. No duplicated mesh or
/// existing base free45-turn clip. Original z_player animation-group mapping.
pub fn build_focus_bank(rom:&Rom)->Option<Vec<u8>>{
 let mut model=build_skm(rom,SKELETON_DMA_FILE,LinkEquip::ChildNewGame)?;
 model.anims=vec![
  AnimSpec{name:"gPlayerAnim_link_normal_waitL_free",frame_count:29,offset:0x1D96F0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_anchor_waitL",frame_count:29,offset:0x6EEC0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_waitR_free",frame_count:29,offset:0x1DACF0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_anchor_waitR",frame_count:29,offset:0x722D0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_fighter_wait2waitR_long",frame_count:6,offset:0x1170D0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_wait2waitR",frame_count:6,offset:0x1C6200,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_normal2fighter_free",frame_count:20,offset:0x1A50C0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_fighter_normal2fighter",frame_count:20,offset:0x103100,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_side_walk_free",frame_count:29,offset:0x1BA390,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_side_walk",frame_count:29,offset:0x1B83A0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_side_walkL_free",frame_count:16,offset:0x1B92D0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_anchor_side_walkL",frame_count:16,offset:0x6DE00,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_side_walkR_free",frame_count:16,offset:0x1B9B30,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_anchor_side_walkR",frame_count:16,offset:0x6E660,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_45_turn",frame_count:10,offset:0x149FB0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_fighter_waitL2wait_long",frame_count:13,offset:0x117400,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_waitL2wait",frame_count:13,offset:0x1D9020,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_fighter_waitR2wait_long",frame_count:13,offset:0x118A00,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_waitR2wait",frame_count:13,offset:0x1DA620,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_back_walk",frame_count:29,offset:0x1540C0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_back_run",frame_count:16,offset:0x153000,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_back_brake",frame_count:12,offset:0x14FD90,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_normal_back_brake_end",frame_count:12,offset:0x1503E0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_anchor_back_walk",frame_count:16,offset:0x66FE0,loop_:false},
  AnimSpec{name:"gPlayerAnim_link_anchor_back_brake",frame_count:18,offset:0x65E10,loop_:false},
 ];
 let data=rom.file_by_name(ANIMATION_DMA_FILE).ok()?;
 model.frame_data=model.anims.iter().map(|spec|extract_animation(&data,spec)).collect();
 for mesh in &mut model.meshes{*mesh=Chunk::default();}
 for normals in &mut model.normals{normals.clear();}
 for materials in &mut model.face_materials{materials.clear();}
 model.textures.clear();model.tex_truth.clear();model.swaps.clear(); model.faces.clear();
 Some(model.to_bytes())
}

/// Child Link's eye textures (`object_link_child`, segment 8) in `sEyeTextures` order: open at 0x0000 is the model's own texture, then
/// half 0x0800, closed 0x1000, right 0x2000, left 0x1800, wide 0x2800, down 0x3000, wincing 0x3800 (alternate `k` is eyes index `k + 1`); the
/// four mouths (segment 9, closed at 0x4000 is the model's own) half 0x4400, open 0x4800, smile 0x4C00.
const LINK_EYE_ALTERNATES: [usize; 7] = [0x0800, 0x1000, 0x2000, 0x1800, 0x2800, 0x3000, 0x3800];
const LINK_MOUTH_ALTERNATES: [usize; 3] = [0x4400, 0x4800, 0x4C00];

/// The eyes swap (target 0, the one the runtime's blink drives) then the mouth swap (target 1).
fn link_face_swaps(obj: &[u8], truth: &[TruthTex], textures: &[Ps1Texture]) -> Vec<(usize, Vec<Ps1Texture>)> {
    let mut swaps = eye_swaps_at(obj, truth, textures, &LINK_EYE_ALTERNATES);
    if swaps.is_empty() {
        return swaps;
    }
    let mouth = eye_swaps_for_segment(obj, truth, textures, &LINK_MOUTH_ALTERNATES, 9);
    swaps.extend(mouth);
    swaps
}

/// One byte per output frame of `spec` (the same source frames `extract_animation` keeps): the face byte stored after the limb rotations.
fn extract_faces(anim: &[u8], spec: &AnimSpec) -> Vec<u8> {
    let mut out = Vec::with_capacity(spec.frame_count as usize);
    for f in 0..spec.frame_count as usize {
        let src = match spec.name {
            "furimuki" => (f * 4).min(79),
            "nwait" => f * 5,
            _ => f,
        };
        let frame_off = spec.offset + src * N64_FRAME_STRIDE;
        if frame_off + N64_FRAME_STRIDE > anim.len() {
            break;
        }
        out.push(be_u16(anim, frame_off + FRAME_VALUES * 2) as u8);
    }
    out.resize(spec.frame_count as usize, 0);
    out
}
