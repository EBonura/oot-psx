//! Zero-copy reader for the **OACT** room actor-list format.
//!
//! OACT is the PS1-native dump of a room's `ActorEntry[]` (OoT scene cmd 0x01),
//! emitted by `tools/oot-extract/src/actor.rs`. Each entry is one actor spawn:
//! its id, world position, rotation, and params -- the real placements from the
//! ROM.
//!
//! The bottom half of this module is a small no-heap actor runtime: it turns the
//! ROM spawn table into fixed live slots, classifies known actors, updates
//! visibility/interaction ranges, and centralises drawing. Unknown actor ids are
//! kept as slots so later actor implementations can be enabled without changing
//! room-spawn plumbing.
//!
//! ```text
//!   Header (8 B)   magic "OACT", version (u16), count (u16)
//!   Entry  (16 B)  id (u16), pos x/y/z (s16), rot x/y/z (s16), params (u16)
//! ```
//!
//! All fields little-endian; read in place (the slice must be 4-byte aligned,
//! like the PRM/TRN blobs, for the entry-array reinterpret to be sound -- the
//! 8-byte header puts the array at a 4-aligned offset and `Entry` is align 2).

// The #![allow(dead_code)] in this file and in 20 others covers items the host tools (tools/*-check), the tests or the feature builds use; the default build cannot see those uses, so they are not dead. Settled 11-16: do not reopen as dead code.
#![allow(dead_code)]

#[path = "actors/chest.rs"]
pub mod chest;
#[path = "actors/chest_room.rs"]
pub mod chest_room;
#[path = "actors/chest_motion.rs"]
pub mod chest_motion;
#[path = "actors/data.rs"]
mod data;
use data::SlotUse;
pub use data::{Entry, Oact, ELF_MSG2};
#[path = "actors/forest.rs"]
mod forest; #[path = "actors/lift.rs"] pub(crate) mod lift;
#[path = "actors/world.rs"]
mod world;
pub use world::Props;

use psx_math::{Mask64, Wide};
use psx_gte::math::Mat3I16;

use crate::fixed::{self, UPDATE_SCALE};
use crate::player::{Player, TalkOffer};
use crate::prm::Prm;
use crate::room;
use crate::vram;

/// Maximum live room actors tracked in the fixed runtime. Kokiri room 0 has far
/// fewer than this; the cap is intentionally generous for the next few rooms.
pub const MAX_ACTORS: usize = 96;

/// Actor ids handled by the gameplay slice.
pub const EN_GS: u16 = 0x01B9;
pub const EN_KUSA: u16 = 0x0125;
/// `En_Kanban` (the cuttable signpost).
pub const EN_KANBAN: u16 = 0x0141;
/// `En_A_Obj` (`z_en_a_keep.c`); type `A_OBJ_SIGNPOST_ARROW` (params low byte 0x0A) is the directional signpost.
pub const EN_A_OBJ: u16 = 0x0039;
/// `A_OBJ_SIGNPOST_ARROW`, the low byte of En_A_Obj's params.
const A_OBJ_SIGNPOST_ARROW: u16 = 0x0A;
/// `En_Ko` (Kokiri villagers).
pub const EN_KO: u16 = 0x0163; pub const EN_SA: u16 = 0x0146; // Saria: an En_Ko-shaped villager of type ko_text::SARIA
/// `En_Item00` (collectibles: rupees, hearts, ...).
pub const EN_ITEM00: u16 = 0x0015;
/// `En_Wonder_Item` (hidden drops and their tag points), `En_Wonder_Talk2` (Navi's text spots), `En_Goroiwa` (the rolling boulder).
pub const EN_WONDER_ITEM: u16 = 0x0112;
pub const EN_WONDER_TALK2: u16 = 0x0185;
pub const EN_GOROIWA: u16 = 0x0130;
/// `Obj_Tsubo`, the breakable pot (`ICHAIN_VEC3F_DIV1000(scale, 150)`, cullingVolumeDistance 900).
pub const OBJ_TSUBO: u16 = 0x0111;
/// `Obj_Hana` (`z_obj_hana.c`): types 1 (`gFieldKakeraDL` rock, collider 10 x 18) and 2 (`gFieldBushDL`, 12 x 44) stand baked in the
/// room mesh and push Link as immovable OC cylinders (`ObjHana_Update`: `CollisionCheck_SetOC` within 400 units).
pub const OBJ_HANA: u16 = 0x014F;

/// Runtime actor kind after classifying an OACT entry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Unknown,
    Grass,
    // The kinds the attention search reads (GossipStone ..= Npc) stay contiguous: one range test in the Player image, whose
    // window slack is a few bytes.
    GossipStone,
    Sign,
    /// The directional signpost (`En_A_Obj` type `A_OBJ_SIGNPOST_ARROW`): readable and targetable; its post and arrows are
    /// baked into the room mesh by the cook (`tools/oot-extract/src/instances.rs` KIND_DIRSIGN), so the actor draws nothing.
    DirSign,
    Npc,
    Rupee,
    /// Native Bg_Treemouth/En_Box update and Destroy belong to admitted profiles.
    NativeBackground,
    NativeEnemy,
    /// Original Demo_Tre_Lgt child callbacks belong to its admitted profile.
    NativeChild,
    /// `En_Wonder_Item` in any of its modes (`wonder.rs`); draws nothing.
    Wonder,
    /// `En_Wonder_Talk2`; draws nothing.
    WonderTalk,
    /// `En_Goroiwa`: the slot only marks the room's boulder, whose state is [`Props`].
    Boulder,
    /// `Obj_Tsubo`: a pot standing where it was placed (drawn by the Forest image); the Lift owner lifts it and the pot leaves the pool.
    Pot,
    /// `Obj_Hana` types 1 and 2: draws nothing (baked into the room mesh), registers its OC cylinder ([`Actor::oc_cylinder`]).
    Hana,
}

/// The (radius, height, y shift) of the OC cylinder each [`Kind`] registers (index: the kind's discriminant; the kinds after
/// `Npc` register none): En_Kusa 12 x 44, En_Gs 21 x 48, En_Kanban 20 x 50 (child shift -10), En_A_Obj's signposts 25 x 60,
/// En_Ko 20 x 46. Resident because two leases read it: the forest's OC push on Link ([`ActorSystem::player_oc_displacement`])
/// and the talk camera's eye-line test ([`ActorSystem::line_meets_oc`]); both go through [`Actor::oc_cylinder`].
static OC_SHAPES:[(u8,u8,i8);6]=[(0,0,0),(12,44,0),(21,48,0),(20,50,crate::kanban::COLLIDER_Y as i8),(25,60,0),(20,46,0)];
const _:()=assert!(Kind::NativeChild as usize==9&&Kind::Npc as usize==5&&Kind::Grass as usize==1);

/// `ITEM00_RUPEE_*` (`z_en_item00.c`), the low byte of En_Item00's params.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RupeeColor {
    Green,
    Blue,
    Red,
}

impl RupeeColor {
    /// `Item_Give(ITEM_RUPEE_*)` value.
    pub fn value(self) -> u16 {
        match self {
            RupeeColor::Green => 1,
            RupeeColor::Blue => 5,
            RupeeColor::Red => 20,
        }
    }
}

#[derive(Clone, Copy)]
struct Meta {
    kind: Kind,
    scale_q12: i32,
    draw_radius: i32,
    interact_radius: i32,
}

/// Static actor ownership, following `ActorProfile` in the original runtime.
/// Object and category identifiers describe the actor, without loading banks.
#[derive(Clone, Copy)]
struct ActorProfile {
    id: u16,
    category: u8,
    object_id: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Alive,
    Killed,
    Destroyed,
}

static ITEM00_PROFILE: ActorProfile = ActorProfile {
    id: EN_ITEM00,
    category: 8,  // ACTORCAT_MISC
    object_id: 1, // OBJECT_GAMEPLAY_KEEP
};

// Persistent placements retain a resident identity, never a code/data address.
// Resolution is call-local; SDK admission must guard future overlay dispatch.
#[derive(Clone, Copy)]
enum ProfileKind {
    Item00,
    /// Packed Motion state, independent of whether the actor owns a room.
    RuntimeItem00,
    #[cfg(test)]
    Counted,
}
impl ProfileKind {
    // Profile dispatch runs inside the forest root lease; only numeric kinds
    // persist. The original no-op Item00 destructor remains resident for Drop.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn init(self, actor: &mut Actor) { forest::item00_init(actor); }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn update(self, actor: &mut Actor, player: [i32; 3]) -> u16 {
        forest::item00_update(actor, player)
    }
    fn destroy(self, actor: &mut Actor) {
        #[cfg(test)]
        if matches!(self, Self::Counted) { tests::counted_destroy(actor); return; }
        forest::item00_destroy(actor);
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn draw(self, actor: &Actor, models: &Models<'_, '_>, cr: &Mat3I16, ct: [i32; 3]) {
        forest::draw_actor(actor, models, cr, ct);
    }
    fn resolve(self) -> &'static ActorProfile {
        match self {
            Self::Item00 | Self::RuntimeItem00 => &ITEM00_PROFILE,
            #[cfg(test)]
            Self::Counted => &ITEM00_PROFILE,
        }
    }
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn actor_profile(id: u16, params: u16) -> Option<ProfileKind> {
    match id {
        EN_ITEM00 if params & 0xff <= crate::collectible::HEART as u16 => Some(ProfileKind::Item00),
        _ => None,
    }
}







impl Meta {
    const UNKNOWN: Meta = Meta {
        kind: Kind::Unknown,
        scale_q12: 0,
        draw_radius: 0,
        interact_radius: 0,
    };
}

// ── En_Ko (z_en_ko.c) ────────────────────────────────────────────────────────
pub use crate::villager::{KO_ANIM_IDLE, KO_ANIM_LIFTING_ROCK, KO_ANIM_STAND_UP, KO_ANIM_PUNCHING, KO_ANIM_BLOCKING,
    KO_ANIM_CUTTING_GRASS, KO_ANIM_STANDING, KO_ANIM_SITTING_ARMS_UP, KO_ANIM_SITTING};

/// `ENKO_TYPE_CHILD_FADO`.
const ENKO_TYPE_CHILD_FADO: u8 = 12;

/// `sAnimationInfo[sOsAnimeLookup[type][EnKo_GetForestQuestState2]]`: the pose each
/// Kokiri type holds on a fresh save, or once Link has the Kokiri Emerald (`Animation_ChangeByInfo`): the clip, its
/// start/end frames (`-1` end = the clip's last frame) and whether it loops
/// (ONCE entries with playSpeed 0 are static poses).
#[derive(Clone, Copy)]
pub struct KoAnim {
    pub anim: u8,
    pub start: i32,
    pub end: i32,
    pub looping: bool,
    pub play_speed: i32, // Q12
}

/// Saria's clip in `saria.skm` while a cutscene cue drives her (`EnSa_ChangeAnim(cue->id)`, see [`ActorSystem::place_npc`]); her idle otherwise.
pub(crate) static mut SARIA_CLIP: u8 = crate::ko_text::SARIA_ANIM_IDLE;
/// Saria's greeting cutscene drives her (`EnSa_HandleCutscene`): her look is `NPC_TRACKING_NONE` (set by `greeting_update`).
pub(crate) static mut SARIA_CUE: bool = false;

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub(crate) fn ko_anim_for_type(ty: u8) -> KoAnim { ko_anim(ty) }

/// [`ko_anim_for_type`] outlined in the Prologue image, for the flight's villagers (`draw_flight_kids`).
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub(crate) fn ko_anim_for_type_prologue(ty: u8) -> KoAnim { ko_anim(ty) }

#[inline(always)]
fn ko_anim(ty: u8) -> KoAnim {
    let stat = |anim: u8, frame: i32| KoAnim {
        anim,
        start: frame,
        end: frame,
        looping: false,
        play_speed: 0,
    };
    let lp = |anim: u8| KoAnim {
        anim,
        start: 0,
        end: -1,
        looping: true,
        play_speed: fixed::ONE,
    };
    // sOsAnimeLookup's ENKO_FQS_CHILD_STONE column, where it differs from the fresh save's: every one a looping clip from frame 0.
    if crate::villager::stone() {
        use crate::villager::*;
        if ty == 0 { return lp(KO_ANIM_RECLINING_STANDING); } // ENKO_ANIM_RECLINED_STANDING
        if ty == 1 { return lp(KO_ANIM_STANDING_HAND_ON_CHEST); } // ENKO_ANIM_STANDING_HAND_ON_CHEST
        if ty == 3 || ty == 7 { return lp(KO_ANIM_STANDING_APPREHENSIVE); } // ENKO_ANIM_STANDING_APPREHENSIVE
        if ty == 6 { return lp(KO_ANIM_STANDING_RIGHT_ARM_UP); } // ENKO_ANIM_STANDING_RIGHT_ARM_UP
        if ty == 8 { return lp(KO_ANIM_SITTING_CROSSED_ARMS_LEGS); } // ENKO_ANIM_SITTING_CROSSED_ARMS_LEGS
    }
    match ty {
        0 => lp(KO_ANIM_LIFTING_ROCK), // ENKO_ANIM_LIFTING_ROCK_NOMORPH
        1 => stat(KO_ANIM_STAND_UP, 0), // ENKO_ANIM_STANDUP_1
        2 => lp(KO_ANIM_PUNCHING),     // ENKO_ANIM_PUNCHING_NOMORPH
        3 => KoAnim {
            // ENKO_ANIM_BLOCKING_NOMORPH: loop frames 2..14
            anim: KO_ANIM_BLOCKING,
            start: 2,
            end: 14,
            looping: true,
            play_speed: fixed::ONE,
        },
        4 => lp(KO_ANIM_CUTTING_GRASS), // ENKO_ANIM_CUTTING_GRASS_NOMORPH
        5 => stat(KO_ANIM_STAND_UP, 1), // ENKO_ANIM_STANDUP_2
        6 => stat(KO_ANIM_STAND_UP, 2), // ENKO_ANIM_STANDUP_3
        7 => lp(KO_ANIM_STANDING),
        8 => lp(KO_ANIM_SITTING_ARMS_UP),
        9 => stat(KO_ANIM_STAND_UP, 1),
        10 => stat(KO_ANIM_STAND_UP, 0),
        11 => lp(KO_ANIM_SITTING),
        crate::ko_text::SARIA => KoAnim { looping: crate::villager::saria_loops(unsafe { SARIA_CLIP }), ..lp(unsafe { SARIA_CLIP }) }, _ => lp(KO_ANIM_IDLE), // ENKO_TYPE_CHILD_FADO: ENKO_ANIM_IDLE_NOMORPH
    }
}

/// `sModelInfo[type].bodyId == KO_GIRL` (types 1, 5, 6, 9, 10 and Fado's body).
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn ko_is_girl(ty: u8) -> bool {
    matches!(ty, 1 | 5 | 6 | 9 | 10 | ENKO_TYPE_CHILD_FADO)
}

/// One live actor slot. The initial gameplay slice only has static draws, but
/// visibility/interact state already lives here so update/action tables can grow
/// naturally around the same slots.
#[derive(Clone, Copy)]
pub struct Actor {
    entry: Entry,
    meta: Meta,
    profile: Option<ProfileKind>,
    lifecycle: Lifecycle,
    home_room: u8,
    active: bool,
    visible: bool,
    interactable: bool,
    dist_sq: Wide,
    /// Live `shape.rot.y` (rupees spin; everything else keeps the spawn yaw).
    rot_y: i16,
    /// NPC animation cursor, Q12 frames.
    anim_frame: i32,
    sword_ac_hit: bool,
    /// Native collider.ocFlags1 OC1_TYPE_PLAYER, independent of grass AC.
    grass_player_oc: bool,
    /// En_Ko `modelAlpha` (`func_80A98DB4`), see [`crate::villager`].
    npc_alpha: u8,
}

#[derive(Clone, Copy)]
/// A cut bush or tuft (`params` its placement params), or a thrown rock's break (`rock`: its drop table in `params` bits 8..11, no grass burst).
pub struct GrassCut { pub pos: [i32; 3], pub params: u16, pub rock: bool }

impl Actor {
    const EMPTY: Actor = Actor {
        entry: Entry::EMPTY,
        meta: Meta::UNKNOWN,
        profile: None,
        lifecycle: Lifecycle::Destroyed,
        home_room: 0,
        active: false,
        visible: false,
        interactable: false,
        dist_sq: Wide::ZERO,
        rot_y: 0,
        anim_frame: 0,
        sword_ac_hit: false,
        grass_player_oc: false,
        npc_alpha: 0,
    };

    fn dynamic_currency(&self) -> bool { matches!(self.profile, Some(ProfileKind::RuntimeItem00)) }

    // Dynamic En_Item00 uses fields unused by this kind, preserving fixed actor
    // storage. Static NPC animation/culling fields retain their original use.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn drop_motion(&self) -> crate::collectible::Motion {
        use crate::collectible::{Motion, MotionStage};
        let xy = self.dist_sq;
        Motion {
            pos: [crate::nf::W(xy.low()), crate::nf::W(xy.high()),
                crate::nf::W(self.meta.draw_radius)],
            velocity_y: crate::nf::S(self.anim_frame),
            scale: self.meta.scale_q12,
            stage: match self.meta.interact_radius {
                0 => MotionStage::Airborne, 1 => MotionStage::Landed,
                2 => MotionStage::Resting, _ => MotionStage::Collected,
            },
            timer: self.entry.rot_x, rotation_z: self.entry.rot_z, flutter: self.rot_y,
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn store_drop_motion(&mut self, motion: crate::collectible::Motion) {
        self.dist_sq = Wide::from_parts(motion.pos[1].0, motion.pos[0].0 as u32);
        self.meta.draw_radius = motion.pos[2].0;
        self.anim_frame = motion.velocity_y.0;
        self.meta.scale_q12 = motion.scale;
        self.meta.interact_radius = motion.stage as i32;
        self.entry.rot_x = motion.timer;
        self.entry.rot_z = motion.rotation_z;
        self.entry.pos_x = motion.pos[0].s16();
        self.entry.pos_y = motion.pos[1].s16();
        self.entry.pos_z = motion.pos[2].s16();
    }

    /// Actor_Kill disables updates, draws and attention immediately.
    fn kill(&mut self) {
        if self.lifecycle == Lifecycle::Alive {
            self.lifecycle = Lifecycle::Killed;
        }
        self.active = false;
        self.visible = false;
        self.interactable = false;
    }

    /// Actor_Destroy consumes the destructor once, including during teardown.
    fn destroy(&mut self) {
        if self.lifecycle != Lifecycle::Destroyed {
            self.kill();
            self.lifecycle = Lifecycle::Destroyed;
            if let Some(profile) = self.profile {
                profile.destroy(self);
            }
        }
    }

    /// The OC cylinder this actor registers each frame, `(radius, height, y shift)`, from [`OC_SHAPES`]; `None` for kinds that
    /// register none. EnKo_Init makes `ENKO_TYPE_CHILD_3` 200 units taller while Link lacks the Kokiri Emerald (the villagers' `stone`).
    /// Resident because both player collision and the talk camera need the same signed shifts.
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",optimize(size))]
    fn oc_cylinder(&self)->Option<(i16,i16,i16)> {
        if self.meta.kind==Kind::Hana {return Some(if self.entry.params&3==1 {(10,18,0)} else {(12,44,0)});}
        // Obj_Tsubo's `sCylinderInit` 9 x 26, set while Link is within 150 (always, where the two can touch).
        if self.meta.kind==Kind::Pot {return Some((9,26,0));}
        let (radius,height,y_shift)=*OC_SHAPES.get(self.meta.kind as usize)?;
        if radius==0 {return None;}
        let taller=if self.meta.kind==Kind::Npc&&self.entry.params&0xFF==3&&!crate::villager::life().stone {200} else {0};
        Some((i16::from(radius),i16::from(height)+taller,i16::from(y_shift)))
    }

    /// The AC cylinder the sword's blade is tested against, `(radius, height, y shift)`: En_Kusa's while it stands whole, En_Kanban's
    /// at all times (`sCylinderInit` 20 x 50, child shift -10), a Gossip Stone's (21 x 48) and a slash-switch Wonder Item's (20 x 30). Inlined into the one lease that
    /// reads it.
    #[inline(always)]
    fn sword_ac_cylinder(&self,blade:u32)->Option<(i32,i32,i32)> {
        let kind=self.meta.kind;
        if kind==Kind::Grass {
            return (crate::sword_collision::grass_accepts(blade) && self.entry.params & 3 <= 2 && crate::grass::stage(self.anim_frame)==crate::grass::Stage::Whole).then_some((12,44,0));
        }
        // One arm for both: a fourth kind test makes the chain a jump table in resident data, which overlay-compose refuses.
        // En_Gs's `sCylinderInit` (`AC_ON | AC_HARD | AC_TYPE_PLAYER`, `{ 21, 48, 0 }`) is a hard collider the blade bounces off.
        if kind==Kind::Sign || kind==Kind::GossipStone {
            // Arithmetic, not a second branch (that one is again a fourth block of the same switch): Sign (20,50,-10), stone (21,48,0).
            let stone=(kind==Kind::GossipStone) as i32;
            return Some((20+stone,50-2*stone,crate::kanban::COLLIDER_Y*(1-stone)));
        }
        if kind==Kind::Wonder && crate::sword_collision::slash_switch_accepts(blade)
            && crate::wonder::mode(self.entry.params)==crate::wonder::INTERACT_SWITCH
            && crate::wonder::slash_switch(self.entry.rot_z) {return Some((20,30,0));}
        None
    }

    /// En_Ko type (`PARAMS_GET_S(params, 0, 8)`).
    #[cfg_attr(not(target_arch="mips"),inline)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn ko_type(&self) -> u8 {
        if self.entry.id == EN_SA { crate::ko_text::SARIA } else { (self.entry.params & 0xFF) as u8 }
    }

    /// Is this En_Item00 a recovery heart (`ITEM00_RECOVERY_HEART`)?
    #[inline]
    pub fn is_heart(&self) -> bool {
        self.entry.params & 0xFF == crate::collectible::HEART as u16
    }

    /// The rupee colour of an En_Item00 (`params & 0xFF`, `ITEM00_RUPEE_*`).
    #[inline]
    pub fn rupee_color(&self) -> Option<RupeeColor> {
        match self.entry.params & 0xFF {
            0 => Some(RupeeColor::Green),
            1 => Some(RupeeColor::Blue),
            2 => Some(RupeeColor::Red),
            _ => None,
        }
    }

    #[inline]
    pub fn kind(&self) -> Kind {
        self.meta.kind
    }

    #[inline]
    pub fn entry(&self) -> Entry {
        self.entry
    }

    #[inline]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    #[inline]
    pub fn is_interactable(&self) -> bool {
        self.interactable
    }
}

/// Borrowed actor models available to the runtime draw table.
/// Gate builds only: placed recovery hearts drawn (`[draws since the kit loaded, textured primitives of the last draw]`), see
/// `forest::draw_heart`; zeroed by every kit load (`gameplay_objects::Models::load`), so a house's count is its own hearts'.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_PLACED_HEART: [u32; 2] = [0; 2];
/// One placed heart drawn with `textured` textured primitives. Resident and out of line: the Forest image's draw reaches the static
/// through it, never by a HI16/LO16 pair of its own.
#[cfg(feature = "gatelock")]
#[inline(never)]
pub(crate) fn note_placed_heart(textured: u16) {
    // SAFETY: single-threaded telemetry.
    unsafe { OOT_PLACED_HEART = [OOT_PLACED_HEART[0].wrapping_add(1), u32::from(textured)]; }
}
/// A kit load starts the count again (out of line, as [`note_placed_heart`]).
#[cfg(feature = "gatelock")]
#[inline(never)]
pub(crate) fn reset_placed_hearts() {
    // SAFETY: single-threaded telemetry.
    unsafe { OOT_PLACED_HEART = [0; 2]; }
}

pub struct Models<'a, 'b> {
    pub gossip: Option<&'a Prm<'b>>,
    pub grass: Option<&'a Prm<'b>>,
    pub bush: Option<&'a Prm<'b>>,
    pub grass_stump: Option<&'a Prm<'b>>,
    pub sign: Option<&'a Prm<'b>>,
    pub rupee_green: Option<&'a Prm<'b>>,
    pub rupee_blue: Option<&'a Prm<'b>>,
    pub rupee_red: Option<&'a Prm<'b>>,
    pub nut: Option<&'a Prm<'b>>,
    pub heart: Option<&'a Prm<'b>>,
    /// A placed recovery heart's model (object_gi_heart's gGiRecoveryHeartDL, `gameplay_objects::HEART_GET`).
    pub heart_get: Option<&'a Prm<'b>>,
    /// A Kokiri house's pot model (`Obj_Tsubo`, object_tsubo): the House kit loads it in the Gossip Stone's slot.
    pub pot: Option<&'a Prm<'b>>,
}

/// One visible Kokiri NPC to pose + draw this frame.
#[derive(Clone, Copy)]
pub struct NpcDraw {
    /// Index of this actor in the room's OACT list for frame-gate identity.
    pub actor_index: u8,
    pub pos: [i32; 3],
    pub rot_y: i16,
    pub girl: bool,
    /// Fado (`ENKO_TYPE_CHILD_FADO`): the girl's body with her own head (`gameplay_objects::FADO`).
    pub fado: bool,
    pub anim: u8,
    /// Q12 frame within the clip.
    pub frame_q12: u32,
}

/// Most villager skeletons posed per frame (the nearest in-view ones win). A villager shows only within its
/// appearDist of Link (180 units, [`crate::villager`]), which keeps at most two of Kokiri Forest's eight in
/// sight at once. All three Know-It-All Brothers can be in view together indoors.
pub const MAX_NPC_DRAWS: usize = crate::villager::NEAR;

/// Nearest actor currently inside its interaction radius.
#[derive(Clone, Copy)]
pub struct Interaction {
    pub index: usize,
    pub kind: Kind,
    pub pos: [i32; 3],
    pub dist_sq: Wide,
}

/// Numeric native background identity in the original96 actor slots.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct BackgroundHandle { pub slot:u8, pub generation:u32 }

/// Fixed room actor runtime.
#[repr(C)]
pub struct ActorSystem {
    actors: [Actor; MAX_ACTORS],
    len: usize,
    placed_len: usize,
    current_room: u8,
    grass_cuts: [Option<GrassCut>;2],
    pending_collectible_flags:Mask64,
    next_profile_generation:u32,
    generations:[u32;MAX_ACTORS],
    attention_priorities:[u8;MAX_ACTORS],
    focus_positions:[[i32;3];MAX_ACTORS],
    categories:crate::actor_categories::Links,
    /// The villagers' blink waits (`Rand_S16Offset`).
    npc_random:u32,
    pub healers: [Option<crate::collectible::healing::Fairy>; crate::collectible::healing::COUNT],
    pub healing_glows: [Option<crate::room::fx::Glow>;crate::collectible::healing::COUNT],
}

/// Caller-owned local pool storage. Initialization publishes only after every
/// field is valid; Drop follows the existing native Destroy-before-pool rule.
pub struct LocalActorSystem {
    value: core::mem::MaybeUninit<ActorSystem>,
    initialized: bool,
}
impl LocalActorSystem {
    pub const fn uninit() -> Self { Self { value: core::mem::MaybeUninit::uninit(), initialized: false } }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    pub fn initialize(&mut self, oact: Option<&Oact<'_>>, room:u8) {
        assert!(!self.initialized,"pool already initialized");
        // No ActorSystem value is assembled on the callee stack. Raw field
        // writes precede the first reference to the fully initialized object.
        unsafe {
            let out=self.value.as_mut_ptr();
            let actors=core::ptr::addr_of_mut!((*out).actors).cast::<Actor>();
            for index in 0..MAX_ACTORS { actors.add(index).write(Actor::EMPTY); }
            core::ptr::addr_of_mut!((*out).len).write(0);
            core::ptr::addr_of_mut!((*out).placed_len).write(0);
            core::ptr::addr_of_mut!((*out).current_room).write(room);
            core::ptr::addr_of_mut!((*out).grass_cuts).write([None;2]);
            core::ptr::addr_of_mut!((*out).healers).write([None;crate::collectible::healing::COUNT]);
            core::ptr::addr_of_mut!((*out).healing_glows).write([None;crate::collectible::healing::COUNT]);
            core::ptr::addr_of_mut!((*out).pending_collectible_flags).write(Mask64::EMPTY);
            core::ptr::addr_of_mut!((*out).next_profile_generation).write(0);
            core::ptr::write_bytes(core::ptr::addr_of_mut!((*out).generations),0,1);
            core::ptr::write_bytes(core::ptr::addr_of_mut!((*out).attention_priorities),0,1);
            core::ptr::write_bytes(core::ptr::addr_of_mut!((*out).focus_positions),0,1);
            core::ptr::addr_of_mut!((*out).categories).write(crate::actor_categories::Links::new());
            core::ptr::addr_of_mut!((*out).npc_random).write(1);
            *world::props()=Props::NEW;
            self.initialized=true;
        }
        if let Some(oact)=oact {
            assert!(oact.entries().len()<=MAX_ACTORS,"room actor capacity exceeded");
            self.append_entries(oact,room,true); self.placed_len=self.len;
        }
    }
}
impl core::ops::Deref for LocalActorSystem {
    type Target=ActorSystem;
    fn deref(&self)->&ActorSystem { assert!(self.initialized); unsafe { self.value.assume_init_ref() } }
}
impl core::ops::DerefMut for LocalActorSystem {
    fn deref_mut(&mut self)->&mut ActorSystem { assert!(self.initialized); unsafe { self.value.assume_init_mut() } }
}
impl Drop for LocalActorSystem {
    fn drop(&mut self) { if self.initialized { unsafe { self.value.assume_init_drop(); } } }
}

impl ActorSystem {
    fn next_generation(&mut self)->u32 {
        self.next_profile_generation=self.next_profile_generation.wrapping_add(1).max(1);
        self.next_profile_generation
    }
    /// SAME pool identities for original friendly/hostile candidates. Killed
    /// retains identity for Destroy but cannot remain an attention candidate.
    pub(crate) fn attention_owner(&self,slot:u8)->Option<crate::dyna_owners::ActorOwner>{
        let index=usize::from(slot);if index>=self.len{return None;}
        let a=&self.actors[index];let generation=self.generations[index];
        (a.lifecycle==Lifecycle::Alive&&a.active&&generation!=0).then_some(
            crate::dyna_owners::ActorOwner{profile:a.entry.id,slot,generation})
    }
    /// The actor the talk camera frames for a talk with `slot` (`Player_SetupTalk`'s focus): none for an En_Wonder_Talk2 in its
    /// forced mode, whose text opens with `Message_StartTextbox` and `PLAYER_CSACTION_8` instead of a talk (z_en_wonder_talk2.c
    /// func_80B3A4F8), so the main camera keeps its setting and shot under the box.
    #[inline(never)]
    pub(crate) fn talk_camera_owner(&self,slot:u8)->Option<crate::dyna_owners::ActorOwner>{
        let index=usize::from(slot);if index>=self.len{return None;}
        let entry=&self.actors[index].entry;
        if entry.id==EN_WONDER_TALK2&&crate::wonder::talk_mode(entry.params)==crate::wonder::TALK_FORCED{return None;}
        self.attention_owner(slot)
    }
    #[inline(always)] pub(crate) fn attention_owner_valid(&self,key:crate::dyna_owners::ActorOwner)->bool{
        self.attention_owner(key.slot)==Some(key)
    }
    /// Whether `Sources::snapshot` can produce a row for this live owner: the native profiles it reads from
    /// their own controllers, or a kind `static_attention_snapshot` accepts. Every other actor (grass, rupees,
    /// the bulk of the pool) has no attention row, so the search skips it before building one. A directional signpost has a row only while
    /// it is inside its visible radius (140, beyond any range its weighted distance can reach), so the eight of Kokiri Forest cost the
    /// search nothing from afar. `unfocused` is Link's position (Q8) while he has no focus: the weighted distance is then the plain one,
    /// and a villager, stone, sign or signpost 256 units off on any axis is beyond their widest range (170) and can not win it.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub(crate) fn attention_row_possible(&self,key:crate::dyna_owners::ActorOwner,unfocused:Option<[i32;3]>)->bool{
        // Every controller bound by bind_native_enemy has a Sources row.
        // Testing the kind avoids a profile jump table outside Player.
        let a=&self.actors[usize::from(key.slot)];
        if matches!(key.profile,0x003e|ELF_MSG2|crate::mido::ACTOR_ID){return true;}
        // A mask, not a match: a match of these kinds becomes a jump table in resident data, which may not point into this image.
        const ROWS:u32=1<<Kind::Npc as u32|1<<Kind::GossipStone as u32|1<<Kind::Sign as u32;
        let kind=1u32<<a.meta.kind as u32;
        if kind&(ROWS|1<<Kind::DirSign as u32)==0{return kind==1<<Kind::NativeEnemy as u32;}
        (kind&ROWS!=0||a.visible)&&unfocused.map_or(true,|link|{
            // Within 256 units on every axis, in one test.
            let off=|at:i16,link:i32|(i32::from(at)<<8).wrapping_sub(link).wrapping_add(1<<16) as u32;
            (off(a.entry.pos_x,link[0])|off(a.entry.pos_y,link[1])|off(a.entry.pos_z,link[2]))>>17==0
        })
    }
    pub(crate) fn attention_priority(&self,key:crate::dyna_owners::ActorOwner)->Option<u8>{
        self.attention_owner_valid(key).then(||self.attention_priorities[usize::from(key.slot)])
    }
    pub(crate) fn set_attention_priority(&mut self,key:crate::dyna_owners::ActorOwner,value:u8)->bool{
        if !self.attention_owner_valid(key){return false;}
        self.attention_priorities[usize::from(key.slot)]=value;true
    }
    /// Original clear occurs only before this live actor's actual callback,
    /// and only while Player has no focus; category moves preserve the field.
    pub(crate) fn clear_attention_category_priorities(&mut self,category:u8,focus:Option<crate::dyna_owners::ActorOwner>){
        if focus.is_some(){return;}
        let mut slots=self.categories.slots(category);
        while let Some(slot)=slots.next(){
            let actor=&self.actors[usize::from(slot)];
            if actor.active&&actor.lifecycle==Lifecycle::Alive{self.attention_priorities[usize::from(slot)]=0;}
        }
    }
    /// Copied same-pool static attention metadata. Dynamic native profiles
    /// publish their own numeric state through the caller's scoped Sources.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub(crate) fn static_attention_snapshot(&self,key:crate::dyna_owners::ActorOwner,player_q8:[i32;3])
        ->Option<crate::attention::Snapshot>{
        if !self.attention_owner_valid(key){return None;}
        let actor=&self.actors[usize::from(key.slot)];
        let range=match actor.meta.kind {
            Kind::Npc=>if actor.entry.params&0xff==5{1}else{6},
            Kind::Sign if !crate::kanban::targetable(actor.anim_frame)=>return None,
            Kind::GossipStone=>6,Kind::Sign|Kind::DirSign=>0,
            // ElfMsg2_Init: attentionRangeType rot.x - 1 for rot.x 1..=7, else Actor_Init's ATTENTION_RANGE_3.
            _ if actor.entry.id==ELF_MSG2=>{let x=actor.entry.rot_x;if (1..8).contains(&x){(x-1) as u8}else{3}}
            _=>return None,
        };
        let world=actor.entry.pos().map(|n|n<<8);
        // The props' static focus offsets (the stone, the signs) are stored at spawn (`initial_focus`), as their native updates
        // publish them. EnKo retains the actual prior gameplay Draw head cache instead.
        let focus=self.focus_positions[usize::from(key.slot)];
        Some(crate::attention::Snapshot{owner:key,world,focus,cached_world:world,cached_player_q8:player_q8,
            category:self.categories.category(key.slot)?,enabled:true,hostile:false,lock_disabled:false,
            range,priority:self.attention_priorities[usize::from(key.slot)],active:true})
    }
    /// Original Actor_Init initializes focus at world before profile Init.
    /// Draw publication may replace it only for the exact live generation.
    pub(crate) fn record_actor_focus(&mut self,key:crate::dyna_owners::ActorOwner,focus:[i32;3])->bool{
        if !self.attention_owner_valid(key){return false;}
        self.focus_positions[usize::from(key.slot)]=focus;true
    }
    pub(crate) fn actor_focus(&self,key:crate::dyna_owners::ActorOwner)->Option<[i32;3]>{
        self.attention_owner_valid(key).then(||self.focus_positions[usize::from(key.slot)])
    }
    pub(crate) fn unique_focus_owner(&self,profile:u16,room:u8)->Option<crate::dyna_owners::ActorOwner>{
        let mut found=None;
        for slot in 0..self.len {
            let a=&self.actors[slot];if a.entry.id!=profile||a.home_room!=room{continue;}
            if let Some(owner)=self.attention_owner(slot as u8){if found.is_some(){return None;}found=Some(owner);}
        }found
    }
    /// Attach only actual originalMouth/Box placements. No second actor pool or
    /// generation counter; unused Unknown metadata stores the copied generation.
    /// Whether a placement of actor `id` in `room` may be a native background (Dyna) actor today: the Mouth, the Slingshot chest of room 2 and the floor webs. The
    /// room kit of a chest room (`tree_chest_params`) asks the same question, so a chest room it admits is a room whose chest can be made.
    pub(crate) const fn background_admitted(id:u16,room:u8)->bool{matches!((id,room),(0x003e,1)|(0x000a,0|2|3|10)|(0x000f,_))}
    /// Actor Init validates the original bank/placement before requesting this.
    #[optimize(size)]
    pub(crate) fn bind_background(&mut self,entry:Entry,room:u8)->Option<BackgroundHandle> {
        if !Self::background_admitted(entry.id,room) {return None;}
        let original=self.actors[..self.placed_len].iter().position(|a|
            a.home_room==room&&a.entry.id==entry.id&&a.entry.params==entry.params
            &&a.entry.pos()==entry.pos()&&a.entry.rot_x==entry.rot_x
            &&a.entry.rot_y==entry.rot_y&&a.entry.rot_z==entry.rot_z);
        let slot=if let Some(slot)=original {
            if self.actors[slot].meta.kind!=Kind::Unknown || self.actors[slot].profile.is_some() {return None;}
            slot
        } else {
            // Original placement admission precedes runtime drop allocation.
            if self.len!=self.placed_len||self.len==MAX_ACTORS {return None;}
            let slot=self.len;self.len+=1;self.placed_len+=1;
            self.actors[slot]=Actor {entry,home_room:room,..Actor::EMPTY};
            assert!(self.categories.prepend(slot as u8,if entry.id==0x000a{11}else{1}));slot
        };
        let generation=self.next_generation();self.generations[slot]=generation;self.attention_priorities[slot]=0;
        self.focus_positions[slot]=entry.pos().map(|v|v<<8);
        let actor=&mut self.actors[slot];actor.lifecycle=Lifecycle::Alive;
        actor.active=room==self.current_room;
        actor.meta=Meta {kind:Kind::NativeBackground,scale_q12:generation as i32,
            draw_radius:0,interact_radius:0};
        assert!(self.categories.prepend(slot as u8,if entry.id==0x000a{11}else{1}));
        Some(BackgroundHandle {slot:slot as u8,generation})
    }
    pub(crate) fn background_entry(&self,key:BackgroundHandle)->Option<Entry> {
        let actor=self.actors.get(key.slot as usize).filter(|_|(key.slot as usize)<self.len)?;
        (actor.lifecycle!=Lifecycle::Destroyed&&actor.meta.kind==Kind::NativeBackground
            &&key.generation!=0&&self.generations[usize::from(key.slot)]==key.generation&&actor.meta.scale_q12 as u32==key.generation).then_some(actor.entry)
    }
    /// Actor_Kill of a placed background actor: Update and Draw stop at once; its slot and Dyna
    /// registration stay until the admitted Destroy (`release_background_after_destroy`).
    pub(crate) fn kill_background(&mut self,key:BackgroundHandle)->bool{
        if !self.background_alive(key){return false;}
        self.actors[usize::from(key.slot)].kill();true
    }
    pub(crate) fn background_alive(&self,key:BackgroundHandle)->bool{
        self.background_entry(key).is_some()&&self.actors[usize::from(key.slot)].lifecycle==Lifecycle::Alive
    }
    /// Caller has already completed the original profileDestroy/Dyna delete.
    #[optimize(size)]
    pub(crate) fn release_background_after_destroy(&mut self,key:BackgroundHandle)->bool {
        let Some(entry)=self.background_entry(key)else{return false;};
        if self.has_treasure_light_children(crate::dyna_owners::ActorOwner{profile:entry.id,slot:key.slot,generation:key.generation}){return false;}
        // The admitted native Destroy already ran; no generic cold profile call.
        self.categories.remove(key.slot);self.generations[usize::from(key.slot)]=0;self.attention_priorities[usize::from(key.slot)]=0;self.focus_positions[usize::from(key.slot)]=[0;3];
        let actor=&mut self.actors[key.slot as usize];
        actor.lifecycle=Lifecycle::Destroyed;actor.active=false;
        actor.visible=false;actor.interactable=false;actor.meta=Meta::UNKNOWN;true
    }
    pub(crate) fn has_background_owners(&self)->bool {
        self.actors[..self.len].iter().any(|a|a.meta.kind==Kind::NativeBackground
            &&a.lifecycle!=Lifecycle::Destroyed)
    }
    /// Actor_SpawnAsChild for original Demo_Tre_Lgt00AA. The same free-slot
    /// search/cursor as runtime drops is used; this is not an OACT placement.
    /// NativeChild's generic anim_frame/dist_sq fields are unused by generic
    /// callbacks and hold the copied original parent link (no Actor stride or
    /// side-array growth). Its real curve/distance state lives in its World.
    pub(crate) fn bind_treasure_light_child(&mut self,entry:Entry,room:u8,
        parent:crate::dyna_owners::ActorOwner)->Option<crate::dyna_owners::ActorOwner>{
        if entry.id!=0x00aa||entry.params!=0xffff||parent.profile!=0x000a||room!=self.current_room{return None;}
        let parent_handle=BackgroundHandle{slot:parent.slot,generation:parent.generation};
        if !self.background_alive(parent_handle)||self.background_entry(parent_handle)?.id!=parent.profile{return None;}
        let parent_actor=&self.actors[usize::from(parent.slot)];
        if !parent_actor.active||parent_actor.home_room!=room{return None;}
        let slot=self.actors[..self.len].iter().position(|a|a.lifecycle==Lifecycle::Destroyed)
            .or_else(||(self.len<MAX_ACTORS).then_some(self.len))?;
        let generation=self.next_generation();
        self.categories.remove(slot as u8);
        self.actors[slot]=Actor{entry,home_room:room,lifecycle:Lifecycle::Alive,active:true,
            meta:Meta{kind:Kind::NativeChild,scale_q12:generation as i32,draw_radius:0,interact_radius:0},
            anim_frame:parent.generation as i32,
            dist_sq:Wide::of_u((u32::from(parent.profile)<<8)|u32::from(parent.slot)),
            rot_y:entry.rot_y,..Actor::EMPTY};
        self.generations[slot]=generation;self.attention_priorities[slot]=0;
        self.focus_positions[slot]=entry.pos().map(|v|v<<8);
        assert!(self.categories.prepend(slot as u8,7));self.len=self.len.max(slot+1);
        Some(crate::dyna_owners::ActorOwner{profile:0x00aa,slot:slot as u8,generation})
    }
    /// Killed preserves lineage until admitted Destroy, exactly like BG owners.
    pub(crate) fn treasure_light_entry(&self,key:crate::dyna_owners::ActorOwner)->Option<Entry>{
        let slot=usize::from(key.slot);if slot>=self.len||key.profile!=0x00aa||key.generation==0{return None;}
        let actor=&self.actors[slot];
        (actor.lifecycle!=Lifecycle::Destroyed&&actor.meta.kind==Kind::NativeChild
            &&actor.entry.id==key.profile&&self.generations[slot]==key.generation
            &&actor.meta.scale_q12 as u32==key.generation).then_some(actor.entry)
    }
    pub(crate) fn treasure_light_parent(&self,key:crate::dyna_owners::ActorOwner)->Option<crate::dyna_owners::ActorOwner>{
        self.treasure_light_entry(key)?;let actor=&self.actors[usize::from(key.slot)];
        Some(crate::dyna_owners::ActorOwner{profile:(actor.dist_sq.low_u32()>>8)as u16,
            slot:actor.dist_sq.low() as u8,generation:actor.anim_frame as u32})
    }
    #[inline(never)] pub(crate) fn treasure_light_alive(&self,key:crate::dyna_owners::ActorOwner)->bool{
        self.treasure_light_entry(key).is_some()&&self.actors[usize::from(key.slot)].lifecycle==Lifecycle::Alive
    }
    /// A lost parent cannot trigger the initial frame10 gate. The child's
    /// admitted controller may continue independently once native playback starts.
    pub(crate) fn treasure_light_live_parent(&self,key:crate::dyna_owners::ActorOwner)->Option<crate::dyna_owners::ActorOwner>{
        let parent=self.treasure_light_parent(key)?;
        let handle=BackgroundHandle{slot:parent.slot,generation:parent.generation};
        (parent.profile==0x000a&&self.background_alive(handle)
            &&self.background_entry(handle)?.id==parent.profile
            &&self.actors[usize::from(parent.slot)].active).then_some(parent)
    }
    pub(crate) fn kill_treasure_light_child(&mut self,key:crate::dyna_owners::ActorOwner)->bool{
        if !self.treasure_light_alive(key){return false;}self.actors[usize::from(key.slot)].kill();true
    }
    /// The real profile already drained GPU/material views. Verify BOTH child
    /// and copied parent keys, retaining Killed lineage until this exact point.
    pub(crate) fn release_treasure_light_after_destroy(&mut self,key:crate::dyna_owners::ActorOwner,
        parent:crate::dyna_owners::ActorOwner)->bool{
        if self.treasure_light_parent(key)!=Some(parent){return false;}
        let slot=usize::from(key.slot);self.categories.remove(key.slot);
        self.generations[slot]=0;self.attention_priorities[slot]=0;self.focus_positions[slot]=[0;3];
        self.actors[slot]=Actor::EMPTY;true
    }
    pub(crate) fn has_treasure_light_children(&self,parent:crate::dyna_owners::ActorOwner)->bool{
        self.actors[..self.len].iter().enumerate().any(|(slot,actor)|{
            actor.meta.kind==Kind::NativeChild&&actor.lifecycle!=Lifecycle::Destroyed
                &&self.treasure_light_parent(crate::dyna_owners::ActorOwner{profile:0x00aa,
                    slot:slot as u8,generation:self.generations[slot]})==Some(parent)
        })
    }
    pub(crate) fn has_native_child_owners(&self)->bool{
        self.actors[..self.len].iter().any(|a|a.meta.kind==Kind::NativeChild&&a.lifecycle!=Lifecycle::Destroyed)
    }

    #[optimize(size)]
    pub(crate) fn bind_native_enemy(&mut self,entry:Entry,room:u8)->Option<crate::dyna_owners::ActorOwner>{
        if !matches!(entry.id,0x0055|0x0037|0x0095|0x0028|0x0192|0x00c7|0x002b){return None;}
        let slot=self.actors[..self.placed_len].iter().position(|a|a.home_room==room
            &&a.entry.id==entry.id&&a.entry.params==entry.params&&a.entry.pos()==entry.pos()
            &&a.entry.rot_x==entry.rot_x&&a.entry.rot_y==entry.rot_y&&a.entry.rot_z==entry.rot_z)?;
        if self.actors[slot].meta.kind!=Kind::Unknown||self.actors[slot].profile.is_some(){return None;}
        let generation=self.next_generation();self.generations[slot]=generation;self.attention_priorities[slot]=0;
        self.focus_positions[slot]=entry.pos().map(|v|v<<8);
        let actor=&mut self.actors[slot];actor.lifecycle=Lifecycle::Alive;actor.active=room==self.current_room;
        actor.meta=Meta{kind:Kind::NativeEnemy,scale_q12:generation as i32,draw_radius:0,interact_radius:5};
        assert!(self.categories.prepend(slot as u8,if entry.id==crate::gohma::ACTOR_ID{9}else{5}));
        Some(crate::dyna_owners::ActorOwner{profile:entry.id,slot:slot as u8,generation})
    }
    pub(crate) fn native_enemy_entry(&self,key:crate::dyna_owners::ActorOwner)->Option<Entry>{
        // Native En_Goma children occupy runtime slots past the placements.
        // Profile, kind, generation and lifetime still have to match below.
        let actor=self.actors.get(key.slot as usize).filter(|_|(key.slot as usize)<self.len)?;
        (matches!(key.profile,0x00c7|0x0055|0x0037|0x0095|0x0028|0x0192|0x002b)&&key.generation!=0&&self.generations[usize::from(key.slot)]==key.generation&&actor.entry.id==key.profile
            &&actor.meta.kind==Kind::NativeEnemy&&actor.meta.scale_q12 as u32==key.generation
            &&actor.lifecycle!=Lifecycle::Destroyed).then_some(actor.entry)
    }
    /// Boss_Goma's En_Goma children are spawned, not OACT placements. Their
    /// independent combat handles still belong to Brood. Give every live
    /// child an ordinary attention owner, fresh on every laying, and retire
    /// it when it dies or the room goes away. The Dive owner lives in the
    /// lair and runs this just after the children, before attention search.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_dive.text")]
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn publish_gohma_children(&mut self, brood:Option<&crate::goma::Brood>) {
        let mut slots=[None;3];
        for slot in self.categories.slots(5) {
            let a=&self.actors[usize::from(slot)];
            if a.entry.id==0x2b && a.entry.params<3 && a.meta.kind==Kind::NativeEnemy {
                slots[usize::from(a.entry.params)]=Some(slot);
            }
        }
        for (i,existing) in slots.into_iter().enumerate() {
            let Some(child)=brood.and_then(|b|b.larvae[i].as_ref()).filter(|l|
                !matches!(l.act,crate::goma::Act::Die|crate::goma::Act::Dead)) else {
                if let Some(slot)=existing {
                    self.categories.remove(slot);
                    let at=usize::from(slot);
                    self.actors[at]=Actor::EMPTY;
                    self.generations[at]=0;
                    self.attention_priorities[at]=0;
                    self.focus_positions[at]=[0;3];
                }
                continue;
            };
            let slot=if let Some(slot)=existing {usize::from(slot)} else {
                let slot=(self.placed_len..self.len).find(|&i|self.actors[i].lifecycle==Lifecycle::Destroyed).unwrap_or(self.len);
                if slot>=MAX_ACTORS {continue;}
                let generation=self.next_generation();
                self.actors[slot]=Actor{
                    entry:Entry{id:0x2b,params:i as u16,..Entry::EMPTY},
                    meta:Meta{kind:Kind::NativeEnemy,scale_q12:generation as i32,draw_radius:0,interact_radius:5},
                    lifecycle:Lifecycle::Alive,active:true,home_room:self.current_room,..Actor::EMPTY
                };
                self.generations[slot]=generation;
                self.attention_priorities[slot]=0;
                assert!(self.categories.prepend(slot as u8,5));
                self.len=self.len.max(slot+1);
                slot
            };
            let mut focus=crate::nf::raw3(child.pos);
            focus[1]+=20<<8;
            self.focus_positions[slot]=focus;
            // The actual animation lives in Brood. This byte holds naviEnemyId.
            self.actors[slot].npc_alpha=if child.egg {2}else{3};
        }
    }
    #[inline(always)]
    pub(crate) fn checked_child_index(&self,key:crate::dyna_owners::ActorOwner)->usize {
        usize::from(self.actors[usize::from(key.slot)].entry.params)
    }
    #[inline(always)]
    pub(crate) fn child_advice(&self,key:crate::dyna_owners::ActorOwner)->u8 {
        if key.profile==0x2b && usize::from(key.slot)>=self.placed_len && self.attention_owner_valid(key) {self.actors[usize::from(key.slot)].npc_alpha} else {0}
    }

    /// The entry Navi reads for her C-up text while Link targets `key`: a native enemy's (its `naviEnemyId`) or a live Elf_Msg2's
    /// (its `textId`, `ElfMsg2_GetMessageId`).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_dungeon.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub(crate) fn navi_lock_entry(&self,key:crate::dyna_owners::ActorOwner)->Option<Entry>{
        if key.profile==ELF_MSG2&&self.attention_owner_valid(key){return Some(self.actors[usize::from(key.slot)].entry);}
        self.native_enemy_entry(key)
    }
    /// `ElfMsg2_Update` of the live Elf_Msg2 spots, once a tick: `ElfMsg2_KillCheck` (dies with switch rot.y - 1, setting its own
    /// flag, or with its own flag), then `ElfMsg2_WaitForTextRead` / `_WaitForTextClose`: Navi's C-up talk that the targeted spot
    /// offered (`offered`: her text is its `textId`, Link targets `focus`) kills it as the text closes unless rot.z is 1, and sets its
    /// flag. The slot's `anim_frame` (unused by this kind) holds the talk: 1 offered, 2 open. Not modelled: a spot waiting for a
    /// switch (rot.y 0x41 up, `ElfMsg2_WaitUntilActivated`) and one dying with the room's clear flag (rot.y -1): no Deku Tree spot does.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_dungeon.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub(crate) fn elf_msg2_update(&mut self,flags:&mut crate::save::ActiveSceneFlags,focus:Option<crate::dyna_owners::ActorOwner>,
        talking:bool,offered:bool){
        for slot in 0..self.len {
            let a=&mut self.actors[slot];
            if a.entry.id!=ELF_MSG2||a.lifecycle!=Lifecycle::Alive||!a.active{continue;}
            let here=offered&&focus.is_some_and(|k|usize::from(k.slot)==slot);
            match data::elf_msg2_step(&a.entry,a.anim_frame,talking,here,|f|flags.switch(f).unwrap_or(false)){
                Some(talk)=>a.anim_frame=talk,
                None=>{let flag=((a.entry.params>>8)&0x3F) as u8;if flag!=0x3F{let _=flags.set_switch(flag,true);}a.kill();}
            }
        }
    }
    pub(crate) fn native_enemy_alive(&self,key:crate::dyna_owners::ActorOwner)->bool{
        self.native_enemy_entry(key).is_some()&&self.actors[key.slot as usize].lifecycle==Lifecycle::Alive
    }
    pub(crate) fn native_enemy_active(&self,key:crate::dyna_owners::ActorOwner)->bool{
        self.native_enemy_alive(key)&&self.actors[usize::from(key.slot)].active
    }
    #[optimize(size)]
    pub(crate) fn kill_native_enemy(&mut self,key:crate::dyna_owners::ActorOwner)->bool{
        if !self.native_enemy_alive(key){return false;}
        self.actors[key.slot as usize].kill();true
    }
    /// Original Destroy already drained collider/drop/parent services under lease.
    #[optimize(size)]
    pub(crate) fn release_native_enemy_after_destroy(&mut self,key:crate::dyna_owners::ActorOwner)->bool{
        if self.native_enemy_entry(key).is_none(){return false;}
        self.categories.remove(key.slot);self.generations[usize::from(key.slot)]=0;self.attention_priorities[usize::from(key.slot)]=0;self.focus_positions[usize::from(key.slot)]=[0;3];
        let actor=&mut self.actors[key.slot as usize];actor.lifecycle=Lifecycle::Destroyed;
        actor.active=false;actor.visible=false;actor.interactable=false;actor.meta=Meta::UNKNOWN;true
    }
    pub(crate) fn has_native_enemy_owners(&self)->bool{
        self.actors[..self.len].iter().any(|a|a.meta.kind==Kind::NativeEnemy&&a.lifecycle!=Lifecycle::Destroyed)
    }

    /// The attention category of a live actor (inlined into its caller's image).
    #[inline(always)]
    pub(crate) fn attention_category(&self,key:crate::dyna_owners::ActorOwner)->Option<u8>{
        if !self.attention_owner_valid(key){return None;}self.categories.category(key.slot)}
    /// [`Self::attention_category`] for a key the caller has just checked with [`Self::attention_owner_valid`] (the arrow's search).
    #[inline(always)] pub(crate) fn checked_attention_category(&self,key:crate::dyna_owners::ActorOwner)->Option<u8>{self.categories.category(key.slot)}
    /// [`Self::actor_focus`] for a key the caller has just checked with [`Self::attention_owner_valid`].
    #[inline(always)] pub(crate) fn checked_actor_focus(&self,key:crate::dyna_owners::ActorOwner)->[i32;3]{self.focus_positions[usize::from(key.slot)]}
    pub(crate) fn native_enemy_category(&self,key:crate::dyna_owners::ActorOwner)->Option<u8>{self.native_enemy_entry(key)?;self.categories.category(key.slot)}
    /// Original same-slot category move. Caller applies native TempClear when
    /// the last ENEMY in the current room leaves; no generation reset.
    #[optimize(size)]
    pub(crate) fn change_native_enemy_category(&mut self,key:crate::dyna_owners::ActorOwner,category:u8)->bool{
        if !self.native_enemy_alive(key)||!matches!(category,1|5|6|8){return false;}
        self.categories.prepend(key.slot,category)
    }
    pub(crate) fn category_empty(&self,category:u8)->bool{self.categories.slots(category).next().is_none()}
    pub(crate) fn category_slots(&self,category:u8)->crate::actor_categories::Slots<'_>{self.categories.slots(category)}
    pub(crate) fn attention_identity_valid(&self,key:crate::dyna_owners::ActorOwner)->bool{
        if matches!(key.profile,0x00c7|0x0055|0x0037|0x0095|0x0028|0x0192){return self.native_enemy_active(key);}
        if !matches!(key.profile,0x003e|0x000a){return false;}
        let bg=BackgroundHandle{slot:key.slot,generation:key.generation};
        self.background_entry(bg).map_or(false,|entry|entry.id==key.profile)
            &&self.actors[key.slot as usize].active&&self.actors[key.slot as usize].lifecycle==Lifecycle::Alive
    }
    /// Owned numeric publication; original saved/temp flag lifetime is in Play.
    pub fn take_collectible_flags(&mut self)->Mask64 {
        core::mem::replace(&mut self.pending_collectible_flags,Mask64::EMPTY)
    }
    /// Whether a live placement of actor `id` with `params` is in the pool (its Init ran in a loaded room). Inlined into its
    /// caller's image.
    #[inline(always)]
    pub fn alive_with(&self, id: u16, params: u16) -> bool {
        self.actors[..self.len].iter().any(|a| a.lifecycle == Lifecycle::Alive && a.entry.id == id && a.entry.params == params)
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[optimize(size)]
    pub fn retire_scene(&mut self) {
        assert!(!self.has_background_owners()&&!self.has_native_enemy_owners()&&!self.has_native_child_owners(), "native background Destroy must precede generic scene retirement");
        for actor in &mut self.actors[..self.len] {actor.destroy();}
        self.len=0;self.placed_len=0;self.grass_cuts=[None;2];
        *world::props()=Props::NEW;
        self.pending_collectible_flags=Mask64::EMPTY;self.categories.clear();self.generations.fill(0);self.attention_priorities.fill(0);self.focus_positions.fill([0;3]);
    }
    /// `Actor_Kill` from Init for every placement `spawns` refuses (`id`, `params`): the slot is destroyed as a collected rupee's is at
    /// reconstruction. Inlined into its caller's image (the Villager owner's house construction).
    #[inline(always)]
    pub fn unspawn_where(&mut self, spawns: impl Fn(u16, u16, i16) -> bool) {
        for slot in 0..self.placed_len {
            let actor = &mut self.actors[slot];
            if actor.active && !spawns(actor.entry.id, actor.entry.params, actor.entry.rot_z) {
                actor.destroy();self.categories.remove(slot as u8);self.generations[slot]=0;self.attention_priorities[slot]=0;self.focus_positions[slot]=[0;3];
            }
        }
    }
    /// Reconstruct in the same96 slots, after new kit/code admission.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    // Room entry only: built for size (the Forest image is near its 64 KB window).
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn reconstruct_forest(&mut self,room0:Option<&Oact>,room2:Option<&Oact>,room1:Option<&Oact>,
        flags:&crate::save::ActiveSceneFlags,col:Option<&crate::collision::Col>) {
        assert_eq!(self.len,0,"old actors not retired before reconstruction");
        self.current_room=0;
        if let Some(room)=room0 {self.append_entries(room,0,true);}
        self.placed_len=self.len;
        // Kokiri keeps room 2's placements as destroyed reservations; the Deku Tree has one room.
        if room2.is_some() {self.reserve_original_room(room2,2).expect("original room2 placement span");}
        let _=room1; // admitted only by original room request, never a third eager room
        for slot in 0..self.placed_len {
            let actor=&mut self.actors[slot];
            if world::switch_kills(actor,flags) {
                actor.destroy();self.categories.remove(slot as u8);self.generations[slot]=0;self.attention_priorities[slot]=0;self.focus_positions[slot]=[0;3];
            }
            if actor.meta.kind==Kind::Rupee {
                let flag=((actor.entry.params>>8)&0x3f) as u8;
                if flags.collectible(flag).unwrap_or(false) {
                    actor.destroy();self.categories.remove(slot as u8);self.generations[slot]=0;self.attention_priorities[slot]=0;self.focus_positions[slot]=[0;3];
                }
            }
        }
        self.snap_grass_floor(|position|col?.grass_floor(position));
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn from_oact(oact: Option<&Oact<'_>>, home_room: u8) -> ActorSystem {
        let mut out = ActorSystem {
            actors: [Actor::EMPTY; MAX_ACTORS],
            len: 0,
            placed_len: 0,
            current_room: home_room,
            grass_cuts: [None;2],
            healers: [None;crate::collectible::healing::COUNT],
            healing_glows: [None;crate::collectible::healing::COUNT],
            pending_collectible_flags:Mask64::EMPTY,
            next_profile_generation:0,
            generations:[0;MAX_ACTORS],
            attention_priorities:[0;MAX_ACTORS],
            focus_positions:[[0;3];MAX_ACTORS],
            categories:crate::actor_categories::Links::new(),
            npc_random:1,
        };
        let Some(oact) = oact else {
            return out;
        };
        assert!(oact.entries().len() <= MAX_ACTORS, "room actor capacity exceeded");
        out.append_entries(oact, home_room, true);
        out.placed_len = out.len;
        out
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    // Room entry only: built for size (the Forest image is near its 64 KB window).
    #[cfg_attr(target_arch="mips",optimize(size))]
    fn append_entries(&mut self, oact: &Oact<'_>, home_room: u8, active: bool) {
        for entry in oact.entries() {
            let meta = classify(entry.id, entry.params);
            let mut a = Actor {
                entry: *entry,
                meta,
                profile: actor_profile(entry.id, entry.params),
                lifecycle: Lifecycle::Alive,
                home_room,
                active,
                visible: false,
                interactable: false,
                dist_sq: Wide::ZERO,
                rot_y: entry.rot_y,
                anim_frame: 0,
                sword_ac_hit: false,
                grass_player_oc: meta.kind == Kind::Grass,
                npc_alpha: crate::villager::initial_alpha(entry.id),
            };
            if let Some(profile) = a.profile {
                profile.init(&mut a);
            }
            if meta.kind == Kind::Npc {
                a.anim_frame = ko_anim_for_type(a.ko_type()).start << 12;
            }
            let generation=self.next_generation();self.generations[self.len]=generation;self.attention_priorities[self.len]=0;
            self.focus_positions[self.len]=initial_focus(entry,meta.kind);
            self.actors[self.len] = a;
            if let Some(category)=original_category(entry.id,meta.kind){assert!(self.categories.prepend(self.len as u8,category));}
            self.len += 1;
        }
    }

    /// Room_RequestNewRoom has at most the current and destination room live.
    /// Preflight every slot before mutating; roomless runtime drops are excluded.
    /// Native typed owners must have run admitted Destroy before this call.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[inline(never)]
    // Room entry only: built for size (the Forest image is near its 64 KB window).
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn request_original_room(&mut self, oact:&Oact<'_>, room:u8,
        flags:&crate::save::ActiveSceneFlags)->Result<(),()> {
        if room==self.current_room{return Ok(());}
        let mut slots=[0u8;MAX_ACTORS];let mut native=false;
        let required=oact.entries().len();
        let count=data::room_slots(&mut slots,required,|slot| {
            let a=&self.actors[slot];
            if slot>=self.len||a.lifecycle==Lifecycle::Destroyed {return SlotUse::Free;}
            if a.home_room==u8::MAX {
                return if a.dynamic_currency() {SlotUse::Drop(a.entry.rot_x as u16)} else {SlotUse::Kept};
            }
            if a.home_room==self.current_room {return SlotUse::Kept;}
            native|=matches!(a.meta.kind,Kind::NativeBackground|Kind::NativeEnemy|Kind::NativeChild);
            SlotUse::Free
        });
        // Native roomless survivors cannot be discarded to make room.
        if native||required>count{return Err(());}
        // Previous-room retirement cannot touch current-room or roomless state.
        for &slot in &slots[..count] {
            self.categories.remove(slot);self.generations[usize::from(slot)]=0;self.actors[slot as usize].destroy();
        }
        for (entry,&slot) in oact.entries().iter().zip(&slots[..required]) {
            let meta=classify(entry.id,entry.params);
            let mut a=Actor{entry:*entry,meta,profile:actor_profile(entry.id,entry.params),
                lifecycle:Lifecycle::Alive,home_room:room,active:false,visible:false,
                interactable:false,dist_sq:Wide::ZERO,rot_y:entry.rot_y,anim_frame:0,
                sword_ac_hit:false,grass_player_oc:meta.kind==Kind::Grass,npc_alpha:crate::villager::initial_alpha(entry.id)};
            if let Some(profile)=a.profile{profile.init(&mut a);}
            if meta.kind==Kind::Npc{a.anim_frame=ko_anim_for_type(a.ko_type()).start<<12;}
            if meta.kind==Kind::Rupee && flags.collectible(((entry.params>>8)&63) as u8).unwrap_or(false){a.destroy();}
            if world::switch_kills(&a,flags){a.destroy();}
            let generation=self.next_generation();self.generations[usize::from(slot)]=if a.lifecycle==Lifecycle::Alive{generation}else{0};
            self.focus_positions[usize::from(slot)]=initial_focus(entry,meta.kind);
            self.actors[slot as usize]=a;
            self.len=self.len.max(usize::from(slot)+1);
            self.placed_len=self.placed_len.max(usize::from(slot)+1);
            if a.lifecycle==Lifecycle::Alive {
                if let Some(category)=original_category(entry.id,meta.kind){assert!(self.categories.prepend(slot,category));}
            }
        }
        Ok(())
    }
    /// The room the pool's placements belong to now (`enter_room`'s last room).
    #[inline(always)]
    pub fn in_room(&self) -> u8 { self.current_room }

    /// z_room Room_FinishRoomChange -> func_80031B14: Destroy old-room
    /// actors, retain roomless drops, then clear only native room flag subsets.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[inline(never)]
    pub fn finish_original_room(&mut self,room:u8,flags:&mut crate::save::ActiveSceneFlags)->Result<(),()> {
        if room==self.current_room{return Ok(());}
        for a in &self.actors[..self.placed_len] {
            if a.home_room!=room && a.home_room!=u8::MAX && a.lifecycle!=Lifecycle::Destroyed
                && matches!(a.meta.kind,Kind::NativeBackground|Kind::NativeEnemy|Kind::NativeChild){return Err(());}
        }
        for slot in 0..self.placed_len {
            let a=&self.actors[slot];
            if a.home_room!=room && a.home_room!=u8::MAX {
                self.categories.remove(slot as u8);self.generations[slot]=0;self.attention_priorities[slot]=0;self.actors[slot].destroy();
            }
        }
        self.enter_room(room);flags.finish_room_change();Ok(())
    }

    /// Keep the existing fixed placement span before roomless drops allocate,
    /// without running future-room Actor Init or linking live category nodes.
    /// Every original entry is retained as a destroyed reservation template.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[inline(never)]
    pub fn reserve_original_room(&mut self,oact:Option<&Oact<'_>>,room:u8)->Result<(),()> {
        let oact=oact.ok_or(())?;
        if self.len!=self.placed_len||self.len+oact.entries().len()>MAX_ACTORS{return Err(());}
        for entry in oact.entries(){
            self.actors[self.len]=Actor{entry:*entry,home_room:room,..Actor::EMPTY};
            self.generations[self.len]=0;self.attention_priorities[self.len]=0;self.focus_positions[self.len]=[0;3];self.len+=1;
        }
        self.placed_len=self.len;Ok(())
    }

    /// Reserve original placement identities before runtime drops can occupy slots.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn admit_room(&mut self, oact: Option<&Oact<'_>>, room: u8) -> Result<(), ()> {
        let Some(oact) = oact else { return Err(()); };
        if self.len != self.placed_len || self.len + oact.entries().len() > MAX_ACTORS {
            return Err(());
        }
        self.append_entries(oact, room, room == self.current_room);
        self.placed_len = self.len;
        Ok(())
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn enter_room(&mut self, room: u8) -> bool {
        if room == self.current_room { return false; }
        self.current_room = room;
        self.healers.fill(None);
        self.healing_glows.fill(None);
        self.grass_cuts = [None; 2];
        for actor in &mut self.actors[..self.placed_len] {
            actor.visible = false;
            actor.interactable = false;
            actor.sword_ac_hit = false;
            actor.npc_alpha = crate::villager::initial_alpha(actor.entry.id); // EnKo_Init: modelAlpha 0; EnSa_Init: alpha 255
            if actor.home_room == room && actor.meta.kind == Kind::Grass {
                actor.lifecycle = Lifecycle::Alive;
                actor.anim_frame = crate::grass::pack(crate::grass::Stage::Whole, 0);
                actor.grass_player_oc = true; // fresh room spawn restores Init flags
            }
            actor.active = (actor.home_room == room || actor.home_room==u8::MAX) && actor.lifecycle == Lifecycle::Alive;
        }
        true
    }

    /// Original Play runs OC before Actor_UpdateAll using prior registrations.
    /// These static cylinders publish the equivalent end-of-update snapshot:
    /// copy combined displacement now, consumed by next Player Actor_UpdatePos.
    /// Sword nearest AT remains independent. Both grass and Mido consume the
    /// same owned prior-draw Player body registration. The immovable cylinders are En_Kusa, En_Gs, En_A_Obj's signposts
    /// and En_Ko ([`OC_SHAPES`]).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn player_oc_displacement(&self,body:crate::player_body::Cylinder,room:u8)->[i32;2] {
        let mut result=[0;2];
        for actor in &self.actors[..self.placed_len] {
            if !actor.active || actor.home_room!=room || !body.may_touch(actor.entry.pos_x,actor.entry.pos_z) {continue;}
            // CollisionCheck_SetOCvsOC: only an immovable cylinder pushes Link (mass 50) away whole. En_Kanban keeps mass
            // 0, so Link pushes it, not the other way round; grass registers only while whole and re-armed.
            if actor.meta.kind==Kind::Sign {continue;}
            if actor.meta.kind==Kind::Grass
                && (!actor.grass_player_oc || crate::grass::stage(actor.anim_frame)!=crate::grass::Stage::Whole) {continue;}
            let Some((radius,height,y_shift))=actor.oc_cylinder() else {continue};
            let mut bottom=actor.entry.pos();
            bottom[1]+=i32::from(y_shift);
            let push=body.immovable_oc(bottom,radius,height);
            result[0]+=push[0];result[1]+=push[1];
        }
        result
    }

    /// `CollisionCheck_LineOCCheck` over the OC cylinders this pool's actors register in a frame (the talk camera's
    /// eye line, `Camera_KeepOn3`): En_Kusa within 400 units of Link while whole (12 x 44), En_Ko (20 x 46), En_Kanban
    /// (20 x 50, child shift -10), En_A_Obj's signposts (25 x 60) and En_Gs (21 x 48), each at its world position. `exclude`
    /// is the talk actor's slot (the original's exclusion list holds it and Link).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_camera.text")]
    pub(crate) fn line_meets_oc(&self,room:u8,player:[i32;3],exclude:Option<u8>,a:[crate::nf::W;3],b:[crate::nf::W;3])->bool {
        for (slot,actor) in self.actors[..self.len].iter().enumerate() {
            if !actor.active||actor.home_room!=room||Some(slot as u8)==exclude{continue;}
            let position=actor.entry.pos();
            // A table by kind, not a match: a match of this many arms is a jump table in resident rodata (see `offer_talks`).
            let Some((radius,height,y_shift))=actor.oc_cylinder() else {continue};
            if actor.meta.kind==Kind::Grass||actor.meta.kind==Kind::Hana||actor.meta.kind==Kind::Pot{
                let (dx,dz)=(position[0]-player[0],position[2]-player[2]);
                // Obj_Hana registers within 400 units of Link and has no stage; Obj_Tsubo within 150.
                let reach=if actor.meta.kind==Kind::Pot {150} else {400};
                if (actor.meta.kind==Kind::Grass&&crate::grass::stage(actor.anim_frame)!=crate::grass::Stage::Whole)||dx*dx+dz*dz>=reach*reach{continue;}
            }
            if crate::talk_camera::segment_meets_cylinder(a,b,crate::talk_camera::Cylinder{position,radius,height,y_shift}){return true;}
        }
        false
    }

    /// Update draw culling and interaction state for the current gameplay room,
    /// advance the per-actor animation, and collect rupees Link walked into.
    /// Returns the rupee value picked up this tick (`Item_Give`).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    pub fn update<F: Fn(bool, u8) -> i32>(
        &mut self,
        player_pos: [i32; 3],
        current_room: u8,
        npc_frames: &F,
    ) -> u16 {
        self.update_q8(player_pos.map(|v|v*256), current_room, npc_frames)
    }

    /// Actual Player world coordinates preserve native strict12-unit OC flag
    /// reactivation even while Link moves by a fractional unit.
    pub fn update_q8<F: Fn(bool,u8)->i32>(&mut self, player_q8:[i32;3], current_room:u8, npc_frames:&F)->u16 {
        self.update_items(player_q8, current_room, npc_frames, &mut crate::item_hits::ItemHits::new())
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn update_items<F: Fn(bool,u8)->i32>(&mut self, player_q8:[i32;3],
        current_room:u8, npc_frames:&F, hits:&mut crate::item_hits::ItemHits)->u16 {
        let player_pos=player_q8.map(|v|v/256);
        let blade=self.blade_flags();
        self.grass_cuts=[None;2];
        let mut picked = 0u16;
        let mut i = 0usize;
        while i < self.len {
            if matches!(self.actors[i].meta.kind,Kind::NativeBackground|Kind::NativeEnemy|Kind::NativeChild){i+=1;continue;}
            if self.actors[i].lifecycle==Lifecycle::Killed{self.categories.remove(i as u8);self.generations[i]=0;self.attention_priorities[i]=0;}
            let a = &mut self.actors[i];
            a.visible = false;
            // Native profile Destroy must drain its registration while admitted.
            // Generic Killed cleanup cannot invalidate its generation first.
            if a.meta.kind==Kind::NativeBackground {i+=1;continue;}
            // Original dead actors are removed on the next actor update.
            // Keep fixed slot indices stable for interaction references.
            if a.lifecycle == Lifecycle::Killed {
                a.destroy();
            }
            // Runtime En_Item00 owns its previous pickup sample until the
            // current Player handoff. Only placed props recompute it here.
            if a.dynamic_currency() { i += 1; continue; }
            a.interactable = false;
            if a.active && a.home_room == current_room && !matches!(a.meta.kind,Kind::Unknown|Kind::NativeBackground|Kind::NativeEnemy|Kind::NativeChild) {
                a.dist_sq = near_dist_sq(a.entry.pos(), player_pos);
                a.visible = near_within(a.dist_sq, a.meta.draw_radius);
                a.interactable = near_within(a.dist_sq, a.meta.interact_radius);
                if let Some(profile) = a.profile {
                    let value=profile.update(a,player_pos);
                    picked+=value;
                    // Native En_Item00 sets its authored collectibleFlag only
                    // on Item_Give, never from arbitrary killed actor state.
                    if value!=0 && a.meta.kind==Kind::Rupee && a.entry.params&0x8000==0 {
                        let flag=((a.entry.params>>8)&0x3f) as u8;
                        if flag!=0 {self.pending_collectible_flags.set(usize::from(flag));}
                    }
                } else {
                    match a.meta.kind {
                        Kind::Grass => {
                            if let Some(cut) = forest::tick_grass(a,player_q8) {
                                if let Some(out) = self.grass_cuts.iter_mut().find(|out| out.is_none()) {
                                    *out = Some(cut);
                                }
                            }
                        }
                        Kind::Npc => {
                            let ty = a.ko_type();
                            // The fade, look and blink ran in the Villager image this tick (`villager_tick`): a villager is targetable
                            // from alpha 10; Saria's attention follows her 400-unit radius (set above).
                            if ty != crate::ko_text::SARIA { a.visible = a.npc_alpha >= crate::villager::ATTENTION_ALPHA; }
                            let shows = ty == crate::ko_text::SARIA || a.npc_alpha != 0;
                            // EnKo_Update: SkelAnime_Update only while the villager shows.
                            if !shows { i += 1; continue; }
                            // SkelAnime_Update at playSpeed * R_UPDATE_RATE * 0.5.
                            let ka = ko_anim_for_type(ty);
                            let total = npc_frames(ko_is_girl(a.ko_type()), ka.anim).max(1);
                            let end = if ka.end < 0 {
                                total - 1
                            } else {
                                ka.end.min(total - 1)
                            };
                            let start = ka.start.min(end);
                            if ka.play_speed != 0 {
                                a.anim_frame += fixed::mul(ka.play_speed, UPDATE_SCALE);
                                let span = (end - start + 1) << 12;
                                if a.anim_frame >= (end + 1) << 12 {
                                    if ka.looping {
                                        a.anim_frame -= span;
                                    } else {
                                        a.anim_frame = end << 12;
                                    }
                                }
                            } else {
                                a.anim_frame = start << 12;
                            }
                        }
                        // The Wonder Items, Talk2 spots and signs update in the World owner (`world_tick`, after this pass).
                        _ => if matches!(a.meta.kind, Kind::GossipStone | Kind::Sign) {
                            let owner = crate::actor_owner::ActorOwner { profile: a.entry.id, slot: i as u8, generation: self.generations[i] };
                            forest::prop_tick(a, blade, owner, hits);
                        }
                    }
                }
            }
            i += 1;
        }
        picked
    }

    /// At TEXT_STATE_CLOSING a Kokiri records its first talk and a sign starts its reread delay.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn close_talk(&mut self, actor: u16, save: &mut crate::save::SaveContext) {
        if let Some(a) = self.actors[..self.len].get_mut(usize::from(actor)) {
            if a.meta.kind == Kind::Npc {
                crate::ko_text::close_talk(a.ko_type(), save);
            } else if a.meta.kind == Kind::Sign {
                a.anim_frame = crate::kanban::message_closed(a.anim_frame);
            }
        }
    }

    /// `Actor_OfferTalk` for the actors that talk: signs (`EnKanban_Message`:
    /// within 68 units and only when Link is in front of the board), Kokiri
    /// (`Npc_UpdateTalking` with `lookDist` 30 + the 20-unit collider radius),
    /// and the Gossip Stone. Text ids are the real ones (`textId`).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn offer_talks(&mut self, link: &mut Player, save: &crate::save::SaveContext, view: &crate::villager::TalkView<'_>) {
        for i in 0..self.len {
            let a = &self.actors[i];
            if !a.active || !a.visible || !matches!(a.meta.kind, Kind::Npc | Kind::Sign | Kind::DirSign | Kind::GossipStone) {
                continue; // Talk2 spots offer from the World owner.
            }
            let owner = self.attention_owner(i as u8);
            let delta = [
                link.pos[0] - (i32::from(a.entry.pos_x) << 8),
                link.pos[1] - (i32::from(a.entry.pos_y) << 8),
                link.pos[2] - (i32::from(a.entry.pos_z) << 8),
            ];
            if a.meta.kind == Kind::Npc {
                if let Some(owner) = owner {
                    view.offer_q8(link, save, owner, a.ko_type(), a.rot_y, delta, self.focus_positions[i]);
                }
                continue;
            }

            // Actor_OfferTalkExchange skips range and nearer offers for the
            // same live actor. It never overrides the actor's own conditions.
            let focused = owner.is_some() && owner == *view.lock;
            let [dx, _, dz] = delta;
            let mut auto = false;
            let text_id = if a.meta.kind == Kind::GossipStone {
                let phase = crate::gossip::phase(a.anim_frame);
                if phase == crate::gossip::TEXT_PENDING {
                    // func_80A4E910 opens its clock automatically after a wobble.
                    if !link.on_ground || !matches!(link.action, crate::player::Action::Idle | crate::player::Action::TurnInPlace | crate::player::Action::Run) {
                        continue;
                    }
                    auto = true;
                    0x71B1
                } else {
                    // func_80A4E648 checks the projected +23 focus even on lock.
                    if phase != 0 {
                        continue;
                    }
                    if !focused && !crate::villager::talk_range_q8(delta, 40) { continue; }
                    if !view.on_screen(self.focus_positions[i]) {
                        continue;
                    }
                    0
                }
            } else {
                // EnKanban_Message: whole board, reread delay, front only.
                // EnAObj_WaitTalk also accepts the back of an arrow sign.
                let arrow = a.meta.kind == Kind::DirSign;
                if !focused && !crate::villager::sign_range_q8(delta, arrow) { continue; }
                let rel = crate::villager::talk_yaw_q8(dx, dz, focused).wrapping_sub(a.entry.rot_y).unsigned_abs();
                if !(rel < 0x2800 || (arrow && rel > 0x5800))
                    || (!arrow && !crate::kanban::readable(a.anim_frame)) {
                    continue;
                }
                (if arrow { a.entry.params >> 8 } else { a.entry.params }) | 0x300
            };
            crate::villager::publish_talk(link, TalkOffer {
                actor: i as u16, text_id, xz_dist: fixed::hypot(dx >> 8, dz >> 8), npc: false, auto,
            }, focused && !auto);
            if auto {
                self.actors[i].anim_frame = crate::gossip::IDLE;
                crate::gossip::count(4);
            }
        }
    }

    /// Kind of actor `index` (for the talk animation choice: NPCs use the talk
    /// clip, signs the idle pose).
    pub fn kind_of(&self, index: u16) -> Kind {
        self.actors
            .get(index as usize)
            .map(|a| a.meta.kind)
            .unwrap_or(Kind::Unknown)
    }

    /// The nearest Kokiri NPCs to pose + draw this frame (up to [`MAX_NPC_DRAWS`]): the ones that show
    /// ([`crate::villager::DRAW_ALPHA`]) and for which `in_view` (a frustum test on the NPC's position) holds.
    /// Returns the count.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    /// The position and yaw of the first live NPC with actor id `id`.
    #[inline(always)]
    pub fn npc_pose(&self, id: u16) -> Option<([i32; 3], i16)> {
        self.actors[..self.len].iter().find(|a| a.active && a.entry.id == id).map(|a| (a.entry.pos(), a.rot_y))
    }

    /// A cutscene's actor cue places an NPC (`EnSa_HandleCutscene`: world.pos and shape.rot from the cue, alpha 255 whatever
    /// Link's distance): it is drawn there until the next update's distance test, so the caller places it after every update.
    /// `clip`: Saria's clip for this cue (its first frame when it changes), as `EnSa_ChangeAnim` starts the cue's animation.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
    pub fn place_npc(&mut self, id: u16, pos: [i32; 3], yaw: i16, clip: u8) {
        if let Some(a) = self.actors[..self.len].iter_mut().find(|a| a.active && a.entry.id == id) {
            if unsafe { SARIA_CLIP } != clip { unsafe { SARIA_CLIP = clip; } a.anim_frame = 0; }
            a.entry.pos_x = pos[0] as i16;
            a.entry.pos_y = pos[1] as i16;
            a.entry.pos_z = pos[2] as i16;
            a.entry.rot_y = yaw;
            a.rot_y = yaw;
            a.visible = true;
        }
    }

    pub fn npc_draws<F:Fn([i32;3])->bool>(&self, out: &mut [NpcDraw; MAX_NPC_DRAWS], in_view: &F) -> usize {
        let mut n = 0usize;
        let mut dists = [Wide::MAX; MAX_NPC_DRAWS];
        let mut i = 0usize;
        while i < self.len {
            let a = &self.actors[i];
            if a.active && a.npc_alpha >= crate::villager::DRAW_ALPHA && a.meta.kind == Kind::Npc && in_view(a.entry.pos()) {
                let ka = ko_anim_for_type(a.ko_type());
                let d = NpcDraw {
                    actor_index: i as u8,
                    pos: a.entry.pos(),
                    rot_y: a.rot_y,
                    girl: ko_is_girl(a.ko_type()),
                    fado: a.ko_type() == ENKO_TYPE_CHILD_FADO,
                    anim: ka.anim,
                    frame_q12: a.anim_frame.max(0) as u32,
                };
                // Insert by distance, keeping the nearest MAX_NPC_DRAWS.
                let mut k = n.min(MAX_NPC_DRAWS - 1);
                if n < MAX_NPC_DRAWS {
                    n += 1;
                } else if a.dist_sq >= dists[MAX_NPC_DRAWS - 1] {
                    i += 1;
                    continue;
                }
                while k > 0 && dists[k - 1] > a.dist_sq {
                    dists[k] = dists[k - 1];
                    out[k] = out[k - 1];
                    k -= 1;
                }
                dists[k] = a.dist_sq;
                out[k] = d;
            }
            i += 1;
        }
        n
    }

    /// The villagers' per-tick rules (`crate::villager`) for room `current_room`, Link at `player_pos` (whole units) talking to
    /// placement `talk`: the En_Ko fade by appearDist (`func_80A98DB4`), Saria's by distance (`EnSa_Update`), the look toward Link
    /// (`func_80A9877C`) and the blink. Runs in the Villager image before [`Self::update_q8`] in the same tick, which then
    /// advances the clips of the villagers that show.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    /// `saria`: the open box's text id and page (0 for none), and whether Saria has noticed Link's fairy or heard about Mido
    /// (`saria_idle`'s hands-behind-back rule).
    pub fn villager_tick(&mut self, player_pos: [i32; 3], current_room: u8, talk: Option<u16>, frame: u32, emerald: bool, kokiri: bool,
        saria_msg: (u16, u8), saria_hands_back: bool, mido: Option<&crate::mido::Mido>) {
        // A look held for a slot that is no longer a live villager of this room is dropped.
        let life = crate::villager::life();
        // EnKo_Init picks the pose of the save's column (EnKo_GetForestQuestState2): when the Emerald arrives with the villagers already
        // built (the scene loaded first), the types whose pose changes start their new clip at frame 0.
        if life.stone != emerald {
            life.stone = emerald;
            for a in self.actors[..self.len].iter_mut() {
                if a.meta.kind == Kind::Npc && a.entry.id != EN_SA && matches!(a.entry.params & 0xFF, 0 | 1 | 3 | 6 | 7 | 8) { a.anim_frame = 0; }
            }
        }
        let stone = life.stone;
        for entry in life.near.iter_mut() {
            let a=self.actors.get(usize::from(entry.slot));
            if a.map_or(true,|a|!a.active||a.home_room!=current_room||a.meta.kind!=Kind::Npc) {*entry=crate::villager::FREE;}
        }
        // A fairy whose villager is gone goes with it (func_80A0353C: Actor_Kill once the parent has no update).
        let villagers = &mut life.fairies[..crate::villager::VILLAGER_FAIRIES];
        for fairy in villagers.iter_mut() {
            let a=self.actors.get(usize::from(fairy.slot));
            if a.map_or(true,|a|!a.active||a.home_room!=current_room||a.meta.kind!=Kind::Npc) {*fairy=crate::villager::NO_FAIRY;}
        }
        let mut i = 0usize;
        while i < self.len {
            let a = &mut self.actors[i];
            if !a.active || a.home_room != current_room || a.meta.kind != Kind::Npc { i += 1; continue; }
            // `ko_type` and `dist_sq` live in the Forest image: their few lines are repeated here.
            let saria = a.entry.id == EN_SA;
            let ty = if saria { crate::ko_text::SARIA } else { (a.entry.params & 0xFF) as u8 };
            // func_80A995CC: before the Emerald the exit blocker keeps himself between his spawn and Link, 80 units out.
            if ty == 3 && !emerald {
                if life.blocker.slot != i as u8 { life.blocker = crate::villager::Blocker { slot: i as u8, home: [a.entry.pos_x, a.entry.pos_z], ..crate::villager::NO_BLOCKER }; }
                let mut at = [a.entry.pos_x, a.entry.pos_z];
                a.rot_y = crate::villager::block_tick(&mut life.blocker, &mut at, [player_pos[0], player_pos[2]]);
                (a.entry.pos_x, a.entry.pos_z) = (at[0], at[1]);
            } else if ty == 3 {
                // EnKo_Init with the Emerald: Path_CopyLastPoint puts him at the end of his path (ENKO_PATH, params bits 8..15: path 0).
                let p = &crate::villager::BLOCKER_PATH;
                let at = p.len() - 6;
                (a.entry.pos_x, a.entry.pos_y, a.entry.pos_z) =
                    (i16::from_le_bytes([p[at], p[at + 1]]), i16::from_le_bytes([p[at + 2], p[at + 3]]), i16::from_le_bytes([p[at + 4], p[at + 5]]));
            }
            let pos = a.entry.pos();
            // EnKo_Init / EnSa_Init spawn the fairy; it flies whether or not its villager shows.
            let fairy = match villagers.iter().position(|f| f.slot == i as u8) {
                Some(k) => Some(k),
                None => villagers.iter().position(|f| f.slot == u8::MAX).map(|k| {
                    villagers[k] = crate::villager::spawn_fairy(i as u8, pos, &mut self.npc_random);
                    k
                }),
            };
            if let Some(k) = fairy { crate::villager::fairy_tick(&mut villagers[k], pos); }
            if saria {
                // EnSa_Update: Actor_UpdateAlphaByDistance(400), Link's distance in 3D.
                let d = [0, 1, 2].map(|k| Wide::of(pos[k]) - Wide::of(player_pos[k]));
                let near = d[0].mul_w(d[0]) + d[1].mul_w(d[1]) + d[2].mul_w(d[2]) <= Wide::mul(400, 400);
                a.npc_alpha = crate::villager::fade_by_distance(a.npc_alpha, near);
                // EnSa_Blink every update. Her house allows an idle glance before she turns.
                life.saria.blink.tick(&mut self.npc_random);
                let house = if kokiri { None } else { Some(talk == Some(i as u16)) };
                crate::villager::saria_track(&mut life.saria, pos, &mut a.rot_y, player_pos,
                    unsafe { SARIA_CUE }, house, &mut self.npc_random);
                // EnSa_Idle (Kokiri Forest): her talk gestures and the hands-behind-back wait.
                if kokiri {
                    let model = unsafe { (*core::ptr::addr_of!(crate::gameplay_objects::SARIA)).as_ref() };
                    let frames = |clip: u8| model.and_then(|m| m.anims().get(usize::from(clip & !crate::ko_text::SARIA_ANIM)))
                        .map_or(1, |c| i32::from(c.frame_count).max(1));
                    let mut clip = unsafe { SARIA_CLIP };
                    crate::villager::saria_idle(&mut life.saria, &mut clip, &mut a.anim_frame, talk == Some(i as u16), saria_msg, emerald,
                        saria_hands_back, &frames);
                    unsafe { SARIA_CLIP = clip; }
                }
                i += 1; continue;
            }
            // func_80A98DB4: in Kokiri Forest a villager shows only within appearDist of Link (across the ground); in any other scene
            // (the Kokiri houses) modelAlpha is 255.
            let (dx, dz) = (player_pos[0] - pos[0], player_pos[2] - pos[2]);
            let reach = crate::villager::appear_dist(ty);
            a.npc_alpha = if kokiri { crate::villager::fade(a.npc_alpha, dx * dx + dz * dz <= reach * reach) } else { 255 };
            let shows = a.npc_alpha != 0;
            // func_80A995CC: the blocker's clip runs at his play speed; the Forest's update adds the first 1x after this. While he talks
            // (Player_SetupTalk makes him Link's focusActor, so isLockedOn) it is 1.
            if ty == 3 && shows && life.blocker.slot == i as u8 && talk != Some(i as u16) { a.anim_frame += fixed::mul(life.blocker.speed - fixed::ONE, UPDATE_SCALE); }
            // func_80A9877C: the look toward Link; EnKo_Blink while shown.
            let talking = talk == Some(i as u16);
            match crate::villager::near_entry(&mut life.near, i as u8, shows) {
                Some(entry) => {
                    // func_80A97D68, func_80A98034, func_80A97F70: types 0, 2 and 4 change clip when a talk starts and ends,
                    // from frame 0, blending in from the pose they leave. The talking clip keeps its own cursor here (the pose
                    // swaps it in); the Forest's update goes on running the idle clip's, which restarts at 0 when the talk ends.
                    if let Some(clips) = crate::villager::talk_clips(ty, stone) {
                        if entry.talk && shows && clips[1].1 { entry.talk_frame_q12 += UPDATE_SCALE as u32; }
                        if entry.talk != talking {
                            (entry.from_anim, entry.from_frame_q12) = if entry.talk { (clips[1].0, entry.talk_frame_q12) } else { (clips[0].0, a.anim_frame.max(0) as u32) };
                            (entry.morph, entry.talk, entry.talk_anim, entry.talk_frame_q12) = (4096, talking, clips[1].0, 0);
                            // Frame 0 is drawn this tick: the Forest's update adds a tick's advance after this.
                            if !talking { a.anim_frame = -UPDATE_SCALE; }
                        }
                    }
                    if shows { entry.morph = entry.morph.saturating_sub(crate::villager::MORPH_STEP); }
                    if crate::villager::fidgets(ty, talking, stone) { entry.fidget_frame = frame; }
                    crate::villager::track(ty, stone, pos, &mut a.rot_y, &mut entry.track, player_pos, fixed::hypot(dx, dz), talking);
                    if shows && crate::villager::blinks(ty) { entry.blink.tick(&mut self.npc_random); }
                    if !shows && entry.track.is_zero() { *entry = crate::villager::FREE; }
                }
                // Type 6 turns its whole body to Link wherever he is (func_80A97F20), types 0 and 1 too with the Emerald (func_80A98124).
                None if crate::villager::full_body_always(ty, stone) => {
                    let mut look = crate::npc_track::Tracking::ZERO;
                    crate::villager::track(ty, stone, pos, &mut a.rot_y, &mut look, player_pos, fixed::hypot(dx, dz), talking);
                }
                None => {}
            }
            i += 1;
        }
        life.follow_mido(mido, &mut self.npc_random);
        // EnElf_Draw: the fairies nearest Link go into the glow queue the Forest's draw shows (`room::fx::show_fairies`).
        crate::room::fx::clear_fairies();
        let mut picked = [(i32::MAX, u8::MAX); crate::room::fx::FAIRY_GLOWS];
        for (k, fairy) in life.fairies.iter().enumerate() {
            if fairy.slot == u8::MAX { continue; }
            let (dx, dz) = (i32::from(fairy.pos[0] >> 4) - player_pos[0], i32::from(fairy.pos[2] >> 4) - player_pos[2]);
            let d = dx.abs() + dz.abs();
            if let Some(far) = (0..picked.len()).max_by_key(|&j| picked[j].0).filter(|&j| d < picked[j].0) { picked[far] = (d, k as u8); }
        }
        for &(_, k) in picked.iter().filter(|p| p.1 != u8::MAX) {
            let fairy = &life.fairies[usize::from(k)];
            let (pos, pulse, inner, outer) = crate::villager::fairy_glow(fairy);
            crate::room::fx::queue_fairy(pos, pulse, inner, outer, u32::from(fairy.timer));
        }
    }

    /// Pose villager `actor` (a record of [`Self::npc_draws`]) into `pose`: its clip at `frame_q12`, facing `rot_y`,
    /// with its head and torso turned toward Link (`EnKo_OverrideLimbDraw`); a girl's eye texture is set to her
    /// blink (Fado's, `fado`, on her own head). Returns `false` when the clip has no such frame.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn pose_villager(&self, actor: u8, skm: &crate::skeleton::Skm, pose: &mut crate::skeleton::Pose,
        anim: u8, frame_q12: u32, rot_y: i16, girl: bool, fado: bool) -> bool {
        // Saria (En_Sa) plays her own clip, her head and torso turned by her own look (EnSa_OverrideLimbDraw, `villager::saria_overrides`),
        // her eyes on her blink. Her gestures (`villager::saria_idle`) may play a clip reversed and blend in from the pose of the last change.
        if anim & crate::ko_text::SARIA_ANIM != 0 {
            let g = crate::villager::life().saria;
            let clip = |a: u8| usize::from(a & !crate::ko_text::SARIA_ANIM);
            let frames = skm.anims().get(clip(anim)).map_or(1, |c| i32::from(c.frame_count).max(1));
            let frame_q12 = crate::villager::saria_frame(&g, frame_q12 as i32, frames);
            unsafe { (*core::ptr::addr_of_mut!(vram::SARIA_FACE)).show(skm, [g.mouth_for(anim), g.blink.eye, g.blink.eye]) };
            let mut joints = [0i16; 3 + crate::skeleton::MAX_LIMBS * 3];
            let mut count = crate::villager::sample(skm, clip(anim), frame_q12, &mut joints);
            // SkelAnime_AnimateFrame: the frozen pose of the last clip change, weighted by what is left of its morph.
            if g.morph != 0 {
                let mut from = [0i16; 3 + crate::skeleton::MAX_LIMBS * 3];
                count = count.min(crate::villager::sample(skm, clip(g.from_clip), g.from_frame_q12, &mut from));
                crate::skeleton::interp_joints(&joints[..count], &mut from[..count], i32::from(g.morph));
                joints = from;
            }
            return count != 0 && pose.compute_joint_table_overrides(skm, &joints[..count], &crate::skeleton::rot_y16(rot_y),
                &crate::villager::saria_overrides(&g.track));
        }
        let near = crate::villager::life().near.iter().find(|entry| entry.slot == actor);
        // The talking clip of types 0, 2 and 4 (`villager_tick`).
        let (anim, frame_q12) = match near.filter(|entry| entry.talk) { Some(entry) => (entry.talk_anim, entry.talk_frame_q12), None => (anim, frame_q12) };
        // Fado: `skm` is the girl, whose clips she plays (her own skeleton ships without them, `chunk-cp --borrow-clips`: hers are
        // the girl's with her split head limb never turned), posed on her own skeleton (`gameplay_objects::FADO`).
        let (clips, skm) = if fado {
            match unsafe { (*core::ptr::addr_of!(crate::gameplay_objects::FADO)).as_ref() } { Some(head) => (skm, head), None => return false }
        } else { (skm, skm) };
        if girl {
            let eye = near.map_or(0, |entry| usize::from(entry.blink.eye));
            // Fado's eyes are her own head's (`sFaEyes`); her pose is computed on that skeleton.
            if fado { vram::fado_eye(skm, eye); } else { vram::girl_eye(skm, eye); }
        }
        let look = near.map_or(crate::npc_track::Tracking::ZERO, |entry| entry.track);
        let mut joints = [0i16; 3 + crate::skeleton::MAX_LIMBS * 3];
        let mut count = crate::villager::sample(clips, usize::from(anim), frame_q12, &mut joints);
        // SkelAnime_AnimateFrame: the frozen pose of the last clip change, weighted by what is left of its morph.
        if let Some(entry) = near.filter(|entry| entry.morph != 0) {
            let mut from = [0i16; 3 + crate::skeleton::MAX_LIMBS * 3];
            count = count.min(crate::villager::sample(clips, usize::from(entry.from_anim), entry.from_frame_q12, &mut from));
            crate::skeleton::interp_joints(&joints[..count], &mut from[..count], i32::from(entry.morph));
            joints = from;
        }
        // The pose's joints: the clip's (Fado's split head limb past the girl's stays at the zeros it starts with).
        if count != 0 { count = 3 + 3 * usize::from(skm.num_limbs); }
        // EnKo_OverrideLimbDraw: the torso and upper arms sway by the fidget tables (a villager without a look holds frame 0's).
        if count >= 13 * 3 { crate::npc_track::add_fidget(&mut joints, near.map_or(0, |entry| entry.fidget_frame), crate::villager::FIDGET_LIMBS); }
        count != 0 && pose.compute_joint_table_overrides(skm, &joints[..count], &crate::skeleton::rot_y16(rot_y),
            &crate::villager::limb_overrides(&look))
    }

    /// Draw actors that passed the last [`update`] cull.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    pub fn draw_visible(&self, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
        let mut i = 0usize;
        while i < self.len {
            let a = &self.actors[i];
            if a.visible {
                draw_instance(a, models, cam_r, cam_t);
            }
            i += 1;
        }
    }

    /// Draw every known actor. Used by scripted intro flythroughs where Link is
    /// not the culling centre yet, but the same ROM-spawn/runtime classification
    /// should be used.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn draw_unculled(&self, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
        let mut i = 0usize;
        while i < self.len {
            let a = &self.actors[i];
            if a.active && !matches!(a.meta.kind,Kind::Unknown|Kind::NativeBackground|Kind::NativeEnemy|Kind::NativeChild) {
                draw_instance(a, models, cam_r, cam_t);
            }
            i += 1;
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn nearest_interaction(&self) -> Option<Interaction> {
        self.nearest_interaction_kind(None)
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn nearest_kind(&self, kind: Kind) -> Option<Interaction> {
        self.nearest_interaction_kind(Some(kind))
    }

    /// Hide the nearest interactable grass tuft and return its world position.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn cut_nearest_grass(&mut self) -> Option<[i32; 3]> {
        let hit = self.nearest_kind(Kind::Grass)?;
        let a = &mut self.actors[hit.index];
        a.kill();
        Some(hit.pos)
    }

    pub fn take_grass_cuts(&mut self) -> [Option<[i32;3]>;2] {
        self.take_grass_drops().map(|cut| cut.map(|event| event.pos))
    }

    pub fn take_grass_drops(&mut self) -> [Option<GrassCut>;2] {
        let cuts=self.grass_cuts;
        self.grass_cuts=[None;2];
        cuts
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn spawn_currency(&mut self, drop: crate::collectible::Drop, pos: [i32;3],
        random: &mut crate::collectible::Random) -> Result<u8, ()> {
        if drop.kind == crate::collectible::FLEXIBLE {
            let Some(slot) = self.healers.iter_mut().find(|slot| slot.is_none()) else {return Ok(0)};
            *slot=Some(crate::collectible::healing::Fairy::spawn(pos,random));
            return Ok(1);
        }
        if drop.kind > crate::collectible::HEART && !crate::collectible::offered(drop.kind) { return Err(()); }
        let mut spawned = 0;
        for _ in 0..drop.quantity {
            let Some(slot) = self.free_slot() else { break; };
            // EnItem00_Init chooses the heart phase before the throw
            // chooses its world yaw. A stationary Scrub heart handles
            // its own single sample in Origin::yaw.
            let flutter = if drop.kind == crate::collectible::HEART && drop.origin != crate::collectible::Origin::ScrubHeart {
                crate::wdiv::mul_div(random.zero_one() as i32 - (1 << 22), 65535, 1 << 23) as i16
            } else { 0 };
            let yaw = drop.origin.yaw(random);
            self.place_drop(slot, drop.kind, pos, yaw, drop.origin);
            self.actors[slot].rot_y = flutter;
            spawned += 1;
        }
        Ok(spawned)
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn clear_dropped_currency(&mut self) {
        self.healers.fill(None);
        self.healing_glows.fill(None);
        for slot in 0..self.len {
            if self.actors[slot].dynamic_currency(){
                self.categories.remove(slot as u8);self.generations[slot]=0;self.attention_priorities[slot]=0;self.actors[slot].destroy();
            }
        }
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn update_dropped_currency(&mut self, player_q8: [i32;3], frame: u32,
        random: &mut crate::collectible::Random,
        mut background: impl FnMut([crate::nf::W;3],[crate::nf::W;3])->([crate::nf::W;3],bool)) -> u16 {
        // The hidden rupees' drops land in this pass: it has the random numbers (the World owner stepped the pieces and the boulder just before).
        self.step_drops(random);
        let player=player_q8.map(|v|v>>8);
        unsafe { crate::dekubaba_world::OOT_DEKU_BABA_STATE[22] = -9999; crate::dekubaba_world::OOT_DEKU_BABA_STATE[23] = -9999; }
        let mut picked = 0;
        for actor in &mut self.actors[..self.len] {
            if !actor.active || !actor.dynamic_currency() { continue; }
            let mut motion = actor.drop_motion();
            let bounce_angle = motion.timer.wrapping_sub(1).wrapping_mul(15000);
            let (value, alive) = motion.step_q8(actor.entry.params as u8, player_q8,
                crate::nf::S(fixed::sin(actor.entry.rot_y)),
                crate::nf::S(fixed::cos(actor.entry.rot_y)),
                crate::nf::S(fixed::sin(bounce_angle)), frame, random, &mut background);
            actor.store_drop_motion(motion);
            if alive && actor.entry.params == crate::collectible::NUTS as u16 {
                unsafe {
                    let state = &mut *core::ptr::addr_of_mut!(crate::dekubaba_world::OOT_DEKU_BABA_STATE);
                    if state[22] == -9999 { state[22]=motion.pos[0].trunc(); state[23]=motion.pos[2].trunc(); }
                }
            }
            actor.interactable=value==crate::collectible::OFFER;
            if !actor.interactable { picked+=value; }
            if !alive { actor.kill(); continue; }
            actor.rot_y = if actor.is_heart() { motion.flutter } else { actor.rot_y.wrapping_add(960) };
            actor.visible = within(dist_sq(actor.entry.pos(), player), 1000) && motion.visible();
        }
        picked
    }

    /// Keep the generation as well as the slot across the get-item handoff.
    #[optimize(size)]
    pub fn pickup_offer(&self) -> Option<crate::dekubaba_world::Offer> {
        let slot = self.actors[..self.len].iter().rposition(|a| a.interactable && a.active &&
            a.dynamic_currency() && crate::collectible::offered(a.entry.params as u8))?;
        let id = self.generations[slot];
        let get_id = if self.actors[slot].entry.params == crate::collectible::NUTS as u16 { 2 } else { 0x3c };
        Some(crate::dekubaba_world::Offer { id, get_id,
            owner:crate::actor_owner::ActorOwner{profile:EN_ITEM00,slot:slot as u8,generation:id} })
    }

    #[optimize(size)]
    pub fn parent_pickup(&mut self, owner:crate::actor_owner::ActorOwner)->bool {
        let slot = usize::from(owner.slot);
        if owner.profile != EN_ITEM00 || slot >= self.len || self.generations[slot] != owner.generation { return false; }
        let a = &mut self.actors[slot];
        if !a.active || !a.dynamic_currency() || !crate::collectible::offered(a.entry.params as u8) { return false; }
        if a.entry.params == crate::collectible::NUTS as u16 {
            unsafe { crate::dekubaba_world::OOT_DEKU_BABA_STATE[15] += 1; }
        }
        a.kill();
        true
    }

    /// EnKusa_Init raycasts from placementY+30 and kills on a missing floor.
    /// The rendered placement and AC cylinder share the resulting position.
    pub fn snap_grass_floor(&mut self, floor:impl Fn([i32;3])->Option<i32>) {
        for actor in &mut self.actors[..self.len] {
            if actor.active && actor.meta.kind == Kind::Grass {
                let position=actor.entry.pos();
                match floor([position[0],position[1]+30,position[2]]) {
                    Some(y) if i16::try_from(y).is_ok() => actor.entry.pos_y=y as i16,
                    _ => actor.kill(),
                }
            }
        }
    }

    /// Native AT pass chooses the nearest AC cylinder separately for each
    /// registered blade quad. Called before this tick's actor updates, using
    /// quads from the previous draw. Cut and growing grass cannot register AC.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn consume_sword_hits(&mut self, quads: [Option<crate::sword_collision::Quad>;2], room: u8)
        -> [Option<[i32;3]>;2]
    {
        let mut selected=[None;2];
        for (index,quad) in quads.iter().enumerate() {
            let Some(quad)=quad else { continue; };
            // Synthetic blade sweeps in the isolated actor tests represent a regular child sword slash.
            selected[index]=self.nearest_sword_grass(quad,room,crate::nf::Sq::MAX,crate::sword::DMG_SLASH_KOKIRI).map(|(slot,_)|slot);
        }
        let mut registered=[None;2];
        for (index,slot) in selected.into_iter().enumerate() {
            if let Some(slot)=slot {
                let actor=&mut self.actors[slot];
                if actor.active && !actor.sword_ac_hit {
                    registered[index]=Some(actor.entry.pos()); actor.sword_ac_hit=true;
                }
            }
        }
        registered
    }

    /// Read-only candidate selection allows one shared nearest AT winner
    /// across grass and native enemy collider owners before any AC mutation.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn nearest_sword_grass(&self,quad:&crate::sword_collision::Quad,room:u8,
        mut distance:crate::nf::Sq,blade:u32)->Option<(usize,crate::nf::Sq)> {
        let mut selected=None;
        for (slot,actor) in self.actors[..self.len].iter().enumerate() {
            if !actor.active || actor.home_room!=room {continue;}
            let Some((radius,height,shift))=actor.sword_ac_cylinder(blade) else {continue;};
            let pos=actor.entry.pos();
            if let Some(hit)=crate::sword_collision::cylinder_hit_distance(quad,[pos[0],pos[1]+shift,pos[2]],
                crate::nf::W::units(radius),crate::nf::W::units(height),distance) {
                distance=hit;selected=Some((slot,hit));
            }
        }
        selected
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    /// Mark the blade's winner `slot`, struck by `quad`, as hit. Only grass requests the plant cut sound. Signs play their strike when a piece spawns. False for a hard collider (the Gossip Stone: `AC_HARD`), which bounces
    /// the blade ([`Self::take_bounce`]) instead of being cut: no cut bush's sound. The bounce keeps the contact point
    /// (`CollisionCheck_ATQuadVsACCyl`'s `hitPos`, where `CollisionCheck_HitSolid` draws its hit mark), or the cylinder's middle.
    pub fn register_sword_grass(&mut self,slot:usize,quad:Option<&crate::sword_collision::Quad>)->bool {
        let Some(actor)=self.actors[..self.len].get_mut(slot) else {return false;};
        actor.sword_ac_hit=true;
        if actor.meta.kind!=Kind::GossipStone {return actor.meta.kind == Kind::Grass;}
        let at=actor.entry.pos();
        // En_Gs's cylinder (`sword_ac_cylinder`: 21 x 48, no shift).
        let hit=quad.and_then(|quad|crate::sword_collision::cylinder_quad_hit(quad,at,crate::nf::W::units(21),crate::nf::W::units(48)));
        let point=hit.map_or([at[0],at[1]+24,at[2]],|p|p.map(crate::nf::W::trunc));
        world::props().bounce=Some(crate::sword_collision::HardHit::Stone(point));
        false
    }

    #[inline(always)]
    pub fn register_stand_hit(&mut self, quad: &crate::sword_collision::Quad, at: [i32; 3]) {
        use crate::{nf::W, sword_collision::{cylinder_quad_hit, HardHit}};
        if let Some(point) = cylinder_quad_hit(quad, at, W::units(12), W::units(45)) {
            world::props().bounce = Some(HardHit::Metal(point.map(W::trunc)));
        }
    }

    #[cfg(feature = "scenecheck")]
    pub fn active_grass_count(&self) -> u32 {
        self.actors[..self.len].iter()
            .filter(|a| a.active && a.meta.kind == Kind::Grass)
            .count() as u32
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn nearest_interaction_kind(&self, kind: Option<Kind>) -> Option<Interaction> {
        let mut best: Option<Interaction> = None;
        let mut i = 0usize;
        while i < self.len {
            let a = &self.actors[i];
            let kind_matches = match kind {
                Some(k) => a.meta.kind == k,
                None => true,
            };
            if a.interactable && kind_matches {
                let replace = match best {
                    Some(b) => a.dist_sq < b.dist_sq,
                    None => true,
                };
                if replace {
                    best = Some(Interaction {
                        index: i,
                        kind: a.meta.kind,
                        pos: a.entry.pos(),
                        dist_sq: a.dist_sq,
                    });
                }
            }
            i += 1;
        }
        best
    }
}

impl Drop for ActorSystem {
    fn drop(&mut self) {
        assert!(!self.has_background_owners()&&!self.has_native_enemy_owners()&&!self.has_native_child_owners(),"native Destroy must precede pool drop");
        for actor in &mut self.actors[..self.len] {
            actor.destroy();
        }
    }
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn draw_instance(actor: &Actor, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
    if actor.lifecycle != Lifecycle::Alive {
        return;
    }
    if let Some(profile) = actor.profile {
        profile.draw(actor, models, cam_r, cam_t);
    } else {
        forest::draw_actor(actor, models, cam_r, cam_t);
    }
}

/// A placed actor's focus at spawn (Q8): its position, raised by the static offset the props' native updates publish (the Gossip
/// Stone 23 (`Actor_SetFocus`), En_Kanban 29, the directional signpost 45 (`EnAObj_Init` focusYoffset)). The attention snapshot
/// reads it as stored, so the Player image carries no per-kind offset.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
fn initial_focus(entry: &Entry, kind: Kind) -> [i32; 3] {
    let mut focus = entry.pos().map(|v| v << 8);
    // A table in the overlay's own rodata, indexed from GossipStone: a `match` here becomes a jump or lookup table in resident
    // rodata, which overlay-compose refuses (docs/resident-headroom.md).
    if let Some(lift) = FOCUS_LIFT_Q8.get((kind as usize).wrapping_sub(Kind::GossipStone as usize)) {
        focus[1] += *lift;
    }
    focus
}
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.rodata")]
static FOCUS_LIFT_Q8: [i32; 3] = [23 << 8, crate::kanban::FOCUS_Y << 8, 45 << 8];
const _: () = assert!(Kind::Sign as usize == Kind::GossipStone as usize + 1 && Kind::DirSign as usize == Kind::GossipStone as usize + 2);

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
/// En_Wonder_Item: an invisible volume, nothing to cull or draw. En_Wonder_Talk2: offers its text while "visible" (the default
/// culling distance, 1000). En_Goroiwa: the boulder is drawn from `Props` (its model is chunk 1 of the Gossip Stone's), not from
/// its placement.
#[inline(always)]
fn world_meta(id: u16, params: u16) -> Meta {
    let kind = if id == EN_WONDER_ITEM { Kind::Wonder } else if id == EN_WONDER_TALK2 { Kind::WonderTalk } else if id == EN_GOROIWA { Kind::Boulder } else if id == OBJ_TSUBO { Kind::Pot } else if id == OBJ_HANA && params & 3 != 0 { Kind::Hana } else { return Meta::UNKNOWN };
    Meta { kind, scale_q12: if kind == Kind::Pot { 614 } else { 0 }, draw_radius: if kind == Kind::WonderTalk { 1000 } else if kind == Kind::Pot { 900 } else { 0 }, interact_radius: 0 }
}

#[cfg_attr(target_arch = "mips", inline(never))]
#[cfg_attr(target_arch = "mips", optimize(size))]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
fn classify(id: u16, params: u16) -> Meta {
    match id {
        // En_Kanban signpost, Actor_SetScale 0.01; talk range 68 (EnKanban_Message).
        // Draw radius = Actor_Init's default cullingVolumeDistance (1000) as a
        // stand-in for the real frustum-based Actor_CullingCheck.
        EN_KANBAN => Meta {
            kind: Kind::Sign,
            scale_q12: 41,
            draw_radius: 1000,
            interact_radius: 68,
        },
        // En_A_Obj directional signpost: talk and attention only (the board is baked into the room mesh, so the actor draws
        // nothing); Actor_SetScale 0.01, talk radius 60. Its "visible" radius is the farthest anything reads it: the lock-on
        // range of ATTENTION_RANGE_0 (140), so a sign out of reach costs no per-frame draw or attention work.
        EN_A_OBJ if params & 0xFF == A_OBJ_SIGNPOST_ARROW => Meta {
            kind: Kind::DirSign,
            scale_q12: 41,
            draw_radius: 140,
            interact_radius: 60,
        },
        // En_Ko Kokiri, Actor_SetScale 0.01; lookDist 30 + collider radius 20.
        EN_SA => Meta { kind: Kind::Npc, scale_q12: 41, draw_radius: 400, interact_radius: 50 }, /* EnSa: 0.01, cylinder 20; Actor_UpdateAlphaByDistance(400) hides her farther off */ EN_KO => Meta {
            kind: Kind::Npc,
            scale_q12: 41,
            draw_radius: 2000,
            interact_radius: 50,
        },
        // En_Item00 rupees (params low byte 0..2), Actor_SetScale 0.015.
        EN_ITEM00 if (params & 0xFF) <= crate::collectible::HEART as u16 => Meta {
            kind: Kind::Rupee,
            scale_q12: 61,
            draw_radius: 1000,
            interact_radius: 30,
        },
        // En_Gs (Gossip Stone), OoT scale 0.1.
        EN_GS => Meta {
            kind: Kind::GossipStone,
            scale_q12: 410,
            draw_radius: 2200,
            interact_radius: 72,
        },
        // En_Kusa (cuttable grass / shrub), OoT scale 0.4.
        EN_KUSA => Meta {
            kind: Kind::Grass,
            scale_q12: 1638,
            draw_radius: 1400,
            interact_radius: 150,
        },
        // The World owner's props (tested apart: three more arms make this match a jump table the Forest image has no room for).
        _ => world_meta(id, params),
    }
}

#[cfg_attr(not(target_arch="mips"),inline)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn within(dist_sq: Wide, radius: i32) -> bool {
    if radius <= 0 {
        return false;
    }
    dist_sq <= Wide::mul(radius, radius)
}

/// [`dist_sq`] for a pass over the whole pool: the same value, in one word while each axis is within `1 << 15` (the squares' sum
/// then fits `u32`), which is every actor of a room.
#[inline(always)]
fn near_dist_sq(a: [i32; 3], b: [i32; 3]) -> Wide {
    let d = [a[0].wrapping_sub(b[0]), a[1].wrapping_sub(b[1]), a[2].wrapping_sub(b[2])];
    let off = |v: i32| v.wrapping_add(1 << 15) as u32;
    if (off(d[0]) | off(d[1]) | off(d[2])) >> 16 == 0 {
        let sq = |v: i32| v.wrapping_mul(v) as u32;
        Wide::of_u(sq(d[0]).wrapping_add(sq(d[1])).wrapping_add(sq(d[2])))
    } else {
        dist_sq(a, b)
    }
}

/// [`within`] without a wide product: every radius of [`Meta`] is 0 to 2200.
#[inline(always)]
fn near_within(dist_sq: Wide, radius: i32) -> bool {
    debug_assert!((0..1 << 16).contains(&radius));
    dist_sq.high() == 0 && radius != 0 && dist_sq.low_u32() <= (radius as u32) * (radius as u32)
}

#[cfg_attr(not(target_arch="mips"),inline)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
fn dist_sq(a: [i32; 3], b: [i32; 3]) -> Wide {
    // The differences are formed in 64 bits in the original, so subtract wide before squaring.
    let dx = Wide::of(a[0]) - Wide::of(b[0]);
    let dy = Wide::of(a[1]) - Wide::of(b[1]);
    let dz = Wide::of(a[2]) - Wide::of(b[2]);
    dx.mul_w(dx) + dy.mul_w(dy) + dz.mul_w(dz)
}

// ── Attention (Navi's hover target) ─────────────────────────────────────────

/// An actor the attention system offers (`Attention_FindActorInCategory`): its
/// focus position (units) and whether it is a villager (`ACTORCAT_NPC`) or a prop.
#[derive(Clone, Copy)]
pub struct AttentionActor {
    pub pos: [i32; 3],
    pub npc: bool,
}

/// Exact aim test for the forest props. Keep the bounded square and facing
/// test together so they don't expand the forest overlay's workspace.
#[cfg_attr(target_arch="mips",inline(never))]
#[cfg_attr(target_arch="mips",optimize(size))]
fn focus_distance(link: &[i32; 3], link_yaw: i16, entry: &Entry, limit_squared: i32) -> Option<i32> {
    let dx = link[0] - i32::from(entry.pos_x);
    let dy = link[1] - i32::from(entry.pos_y);
    let dz = link[2] - i32::from(entry.pos_z);
    // Farthest range is 100. Inside this cube the square fits 3 * 99 * 99.
    if dx.unsigned_abs() >= 100 || dy.unsigned_abs() >= 100 || dz.unsigned_abs() >= 100 {
        return None;
    }
    let d2 = dx * dx + dy * dy + dz * dz;
    if d2 >= limit_squared { return None; }
    let off = fixed::yaw_of(dx, dz).wrapping_sub(i16::MIN).wrapping_sub(link_yaw);
    (off.unsigned_abs() <= 0x2AAA).then_some(d2)
}

impl ActorSystem {

    /// The nearest signs, Gossip Stone or villager Link could target: within the
    /// actor's attention range (`sAttentionRanges`: signs 70, the stone 100,
    /// villagers 100), and Link facing it within `0x2AAA` (the unlocked weighting
    /// in `Attention_WeightedDistToPlayerSq`). Not tested: on screen, line of
    /// sight, priorities. `npc_focus_y` is a villager's head height over its feet
    /// (`focus.pos` is the head limb); signs sit at +29 (`En_Kanban`), the stone at
    /// +23 (`Actor_SetFocus`).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub fn attention_target(&self, link: [i32; 3], link_yaw: i16, npc_focus_y: i32) -> Option<AttentionActor> {
        let mut best = None;
        let mut nearest = 100 * 100;
        let mut i = 0usize;
        while i < self.len {
            let a = &self.actors[i];
            i += 1;
            if !(a.active && a.visible) {
                continue;
            }
            if !crate::kanban::targetable(a.anim_frame) && a.meta.kind == Kind::Sign { continue; }
            let (range, focus_y, npc) = match a.meta.kind {
                // En_Kanban focus +29; the arrow signpost (ATTENTION_RANGE_0, focusYoffset 45 in `EnAObj_Init`) in the same arm: a
                // fourth arm turns the match into a table in resident rodata.
                Kind::Sign | Kind::DirSign => (70, crate::kanban::FOCUS_Y + 16 * i32::from(a.meta.kind == Kind::DirSign), false),
                Kind::GossipStone => (100, 23, false),
                Kind::Npc => (100, npc_focus_y, true),
                _ => continue,
            };
            let Some(d2) = focus_distance(&link, link_yaw, &a.entry, nearest.min(range * range)) else { continue; };
            nearest = d2;
            let p = a.entry.pos();
            best = Some(AttentionActor { pos: [p[0], p[1] + focus_y, p[2]], npc });
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    #[repr(align(4))]
    struct Blob([u8; 24]);

    fn world(id: u16, params: u16, yaw: i16) -> ActorSystem {
        let mut blob = Blob([0; 24]);
        blob.0[..4].copy_from_slice(b"OACT");
        blob.0[4..6].copy_from_slice(&1u16.to_le_bytes());
        blob.0[6..8].copy_from_slice(&1u16.to_le_bytes());
        blob.0[8..10].copy_from_slice(&id.to_le_bytes());
        blob.0[18..20].copy_from_slice(&yaw.to_le_bytes());
        blob.0[22..24].copy_from_slice(&params.to_le_bytes());
        let oact = Oact::new(&blob.0).unwrap();
        ActorSystem::from_oact(Some(&oact), 0)
    }
    #[test]
    fn sign_and_grass_register_hits_but_only_grass_requests_plant_audio() {
        for (id, params, sound) in [(EN_KANBAN, 0x031F, false), (EN_KUSA, 1, true)] {
            let mut system = world(id, params, 0);
            assert_eq!(system.register_sword_grass(0, None), sound);
            assert!(system.actors[0].sword_ac_hit);
            assert!(!system.register_sword_grass(system.len, None));
        }
    }


    #[test]
    fn sign_lock_only_skips_range_and_nearer_offers() {
        let mut pool = ActorSystem::from_oact(None, 0);
        pool.len = 1;
        pool.generations[0] = 7;
        let sign = &mut pool.actors[0];
        sign.entry.id = EN_KANBAN;
        sign.meta.kind = Kind::Sign;
        sign.lifecycle = Lifecycle::Alive;
        sign.active = true;
        sign.visible = true;
        let key = pool.attention_owner(0).unwrap();
        let save = crate::save::SaveContext::new_game();
        let mut check = |lock, pos, state, competing| {
            pool.actors[0].anim_frame = state;
            let view = crate::villager::TalkView { lock: &lock, rotation: &[[4096,0,0],[0,4096,0],[0,0,4096]],
                translation: &[0; 3], plane: 160 };
            let mut player = Player::new(pos, 0);
            if competing {
                player.offer_talk(TalkOffer { actor: 1, text_id: 1, xz_dist: 5, npc: true, auto: false });
            }
            pool.offer_talks(&mut player, &save, &view);
            player.talk_offer_is_npc()
        };
        let far = [0, 1, 92];
        assert_eq!(check(None, [0, 1, 68], 0, false), Some(false));
        assert_eq!(check(None, far, 0, false), None);
        let stale = crate::dyna_owners::ActorOwner { generation: 6, ..key };
        assert_eq!(check(Some(stale), far, 0, false), None);
        assert_eq!(check(Some(key), far, 0, true), Some(false));
        assert_eq!(check(Some(key), [0, 1, -92], 0, false), None);
        assert_eq!(check(Some(key), far, crate::kanban::message_closed(0), false), None);
        assert_eq!(check(Some(key), far, 1, false), None);
    }

    #[test]
    fn stone_uses_visible_focus_and_a_cylinder_except_for_the_automatic_clock() {
        let mut pool = ActorSystem::from_oact(None, 0);
        pool.len = 1;
        pool.generations[0] = 7;
        let stone = &mut pool.actors[0];
        stone.entry.id = EN_GS;
        stone.meta.kind = Kind::GossipStone;
        stone.lifecycle = Lifecycle::Alive;
        stone.active = true;
        stone.visible = true;
        pool.focus_positions[0] = [0, 23 << 8, 0];
        let key = pool.attention_owner(0).unwrap();
        let save = crate::save::SaveContext::new_game();
        let mut check = |pos: [i32; 3], lock, screen_y, state| {
            let mut player = Player::new([0; 3], 0);
            player.pos = pos;
            player.on_ground = true;
            let [x, y, z] = player.pos_units();
            pool.actors[0].interactable = x*x + y*y + z*z <= 72*72;
            pool.actors[0].anim_frame = state;
            let view = crate::villager::TalkView { lock: &lock, rotation: &[[4096,0,0],[0,4096,0],[0,0,4096]],
                translation: &[0, screen_y - 120 - 23, 160], plane: 160 };
            pool.offer_talks(&mut player, &save, &view);
            player.talk_offer_is_npc()
        };
        let r = 40 << 8;
        assert_eq!(check([r, r, 0], None, 240, 0), Some(false));
        assert_eq!(check([r + 1, 0, 0], None, 120, 0), None);
        assert_eq!(check([r, 0, 256], None, 120, 0), None);
        // Inside the stone's draw radius but too far to square in Q8 i32.
        assert_eq!(check([1000 << 8, 0, -1000 << 8], None, 120, 0), None);
        assert_eq!(check([0, -r - 1, 0], None, 120, 0), None);
        assert_eq!(check([r, 0, 0], None, 241, 0), None);
        let far = [90 << 8, 0, 0];
        assert_eq!(check(far, Some(key), 0, 0), Some(false));
        assert_eq!(check(far, Some(key), 241, 0), None);
        let stale = crate::dyna_owners::ActorOwner { generation: 6, ..key };
        assert_eq!(check(far, Some(stale), 120, 0), None);
        let mut state = crate::gossip::start();
        assert_eq!(check(far, Some(key), 120, state), None);
        for _ in 0..100 {
            if crate::gossip::phase(state) == crate::gossip::TEXT_PENDING { break; }
            state = crate::gossip::tick(state).0;
        }
        assert_eq!(check(far, None, 241, state), Some(false));
        assert_eq!(pool.actors[0].anim_frame, crate::gossip::IDLE);
    }

    fn body_at(pos:[i32;3])->crate::player_body::Cylinder {
        let mut body=crate::player_body::Body::new();
        let y=crate::nf::W(pos[1]);
        body.record_draw([y;2],y+crate::nf::W::units(50));
        body.publish(pos,pos,crate::player_body::State::default());
        body.cylinder()
    }

    #[test]
    fn native_grass_oc_regrowth_gate_and_player_left_snapshot() {
        // The native flag fits existing actor padding; no pool/stack growth.
        assert_eq!(core::mem::size_of::<Actor>(),56);
        let mut runtime=world(EN_KUSA,1,0);
        runtime.update_q8([0;3],0,&|_,_|1);
        assert_eq!(runtime.player_oc_displacement(body_at([0;3]),0),[-24*256,0]);
        // A preceding AT result is consumed by Main before OC registration.
        runtime.actors[0].sword_ac_hit=true;
        runtime.update_q8([0;3],0,&|_,_|1);
        assert_eq!(runtime.player_oc_displacement(body_at([0;3]),0),[0;2]);
        for _ in 0..146 {runtime.update_q8([0;3],0,&|_,_|1);}
        assert_eq!(crate::grass::stage(runtime.actors[0].anim_frame),crate::grass::Stage::Whole);
        assert!(!runtime.actors[0].grass_player_oc);
        runtime.update_q8([12*256,0,0],0,&|_,_|1);
        assert_eq!(runtime.player_oc_displacement(body_at([12*256,0,0]),0),[0;2]);
        assert!(!runtime.actors[0].grass_player_oc); // strict native >12
        runtime.update_q8([12*256+1,0,0],0,&|_,_|1);
        assert!(runtime.actors[0].grass_player_oc);
        assert_eq!(runtime.player_oc_displacement(body_at([12*256+1,0,0]),0),[12*256,0]);
        assert_eq!(runtime.player_oc_displacement(body_at([12*256+1,45*256,0]),0),[0;2]);
        assert_eq!(runtime.player_oc_displacement(body_at([0;3]),1),[0;2]);
    }

    #[test]
    fn immovable_signpost_kokiri_and_stone_push_link_kanban_does_not() {
        // Link's radius 12 plus the actor's: the signpost (25) holds him 37 units out, a Kokiri (20) and a stone (21) 32
        // and 33; a cuttable sign (En_Kanban, mass 0) pushes him nowhere.
        for (id,params,reach) in [(EN_A_OBJ,0x3D0A,37),(EN_KO,0xFF00,32),(EN_GS,0x381E,33),(EN_KANBAN,0x0320,0)] {
            let mut runtime=world(id,params,0);
            runtime.update_q8([30*256,0,0],0,&|_,_|1);
            let expect=if reach==0 {[0;2]} else {[(reach-30)*256,0]};
            assert_eq!(runtime.player_oc_displacement(body_at([30*256,0,0]),0),expect);
            assert_eq!(runtime.player_oc_displacement(body_at([(reach+1)*256,0,0]),0),[0;2]);
            assert_eq!(runtime.player_oc_displacement(body_at([30*256,0,0]),1),[0;2]);
        }
        // ENKO_TYPE_CHILD_3 stands 246 units tall before the Kokiri Emerald; the others 46.
        let mut runtime=world(EN_KO,0x0003,0);
        runtime.update_q8([0;3],0,&|_,_|1);
        assert_eq!(runtime.player_oc_displacement(body_at([30*256,100*256,0]),0),[2*256,0]);
        let mut runtime=world(EN_KO,0xFF00,0);
        runtime.update_q8([0;3],0,&|_,_|1);
        assert_eq!(runtime.player_oc_displacement(body_at([30*256,100*256,0]),0),[0;2]);
    }

    #[test]
    fn obj_hana_rock_and_bush_push_link_as_immovable_cylinders() {
        // ObjHana_Init: type 1 (gFieldKakeraDL) 10 x 18, type 2 (gFieldBushDL) 12 x 44, immovable (MASS_IMMOVABLE): Link's 12 plus the radius.
        for (params,reach,height) in [(0x0001u16,22,18),(0x0002,24,44)] {
            let mut runtime=world(OBJ_HANA,params,0);
            assert!(runtime.actors[0].meta.kind==Kind::Hana);
            runtime.update_q8([30*256,0,0],0,&|_,_|1);
            assert_eq!(runtime.player_oc_displacement(body_at([20*256,0,0]),0),[(reach-20)*256,0]);
            assert_eq!(runtime.player_oc_displacement(body_at([(reach+1)*256,0,0]),0),[0;2]);
            assert_eq!(runtime.player_oc_displacement(body_at([20*256,(height+1)*256,0]),0),[0;2]);
            assert_eq!(runtime.player_oc_displacement(body_at([20*256,0,0]),1),[0;2]);
        }
        // Type 0 (the grave flower, gHanaDL) has no collider; it stays an unclassified placement.
        assert!(world(OBJ_HANA,0x0000,0).actors[0].meta.kind==Kind::Unknown);
    }

    #[test]
    fn original_room_admission_preserves_pickups_and_roomless_drops() {
        let room0_bytes = include_bytes!("../../data/scenes/spot04_room_0.oact");
        let room2_bytes = include_bytes!("../../data/scenes/spot04_room_2.oact");
        let room0 = Oact::new(room0_bytes).unwrap();
        let room2 = Oact::new(room2_bytes).unwrap();
        let mut runtime = ActorSystem::from_oact(Some(&room0), 0);
        assert_eq!(runtime.len, 78);
        runtime.admit_room(Some(&room2), 2).unwrap();
        assert_eq!(runtime.placed_len, 90);
        let rupee = runtime.actors[..78].iter().position(|a| a.meta.kind == Kind::Rupee).unwrap();
        runtime.actors[rupee].kill();
        runtime.actors[rupee].destroy();
        let mut random = crate::collectible::Random(1);
        runtime.spawn_currency(crate::collectible::Drop { kind: 0, quantity: 1, origin: crate::collectible::Origin::Table }, [0;3], &mut random).unwrap();
        assert!(runtime.enter_room(2));
        assert!(runtime.actors[82].active);
        runtime.actors[82].sword_ac_hit = true;
        runtime.update([-295,160,2276], 2, &|_,_|1);
        assert_eq!(runtime.take_grass_cuts()[0], Some([-295,160,2297]));
        assert!(runtime.enter_room(0));
        assert!(runtime.actors[rupee].active && runtime.actors[rupee].dynamic_currency());
        assert!(runtime.enter_room(2));
        assert_eq!(crate::grass::stage(runtime.actors[82].anim_frame), crate::grass::Stage::Whole);
        assert!(runtime.admit_room(Some(&room2), 2).is_err());
        assert_eq!(runtime.len, 90);
    }

    #[test]
    fn original_room_request_finish_reuses_slots_and_retains_roomless_drop() {
        let room0=Oact::new(include_bytes!("../../data/scenes/spot04_room_0.oact")).unwrap();
        let room1=Oact::new(include_bytes!("../../data/scenes/spot04_room_1.oact")).unwrap();
        let room2=Oact::new(include_bytes!("../../data/scenes/spot04_room_2.oact")).unwrap();
        assert_eq!((room0.entries().len(),room1.entries().len(),room2.entries().len()),(78,9,12));
        let mut runtime=ActorSystem::from_oact(Some(&room0),0);
        runtime.reserve_original_room(Some(&room2),2).unwrap();
        let mut random=crate::collectible::Random(1);
        runtime.spawn_currency(crate::collectible::Drop{kind:0,quantity:1,origin: crate::collectible::Origin::Table},[0;3],&mut random).unwrap();
        let drop_slot=runtime.actors[..runtime.len].iter().position(Actor::dynamic_currency).unwrap();
        let drop=runtime.actors[drop_slot];
        let mut flags=crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        flags.set_collectible(36).unwrap();flags.set_temp_clear(1,true).unwrap();
        flags.set_switch(56,true).unwrap();flags.set_switch(55,true).unwrap();
        runtime.request_original_room(&room1,1,&flags).unwrap();
        assert_eq!(runtime.actors[..90].iter().filter(|a|a.home_room==1&&a.lifecycle==Lifecycle::Alive).count(),9);
        assert_eq!(runtime.actors[..90].iter().filter(|a|a.home_room==0&&a.lifecycle==Lifecycle::Alive).count(),78);
        runtime.finish_original_room(1,&mut flags).unwrap();
        let gs_slot=runtime.actors[..90].iter().position(|a|a.meta.kind==Kind::GossipStone&&a.home_room==1&&a.lifecycle==Lifecycle::Alive).unwrap();
        let old_gs=runtime.attention_owner(gs_slot as u8).unwrap();
        assert!(!flags.temp_clear(1).unwrap());assert!(!flags.switch(56).unwrap());assert!(flags.switch(55).unwrap());
        assert!(flags.collectible(36).unwrap());assert!(runtime.actors[drop_slot].dynamic_currency());
        // Native Actor_Spawn can reuse destroyed old-room slots, not just
        // the six slots above the old 90-placement reservation span.
        assert_eq!(runtime.spawn_currency(crate::collectible::Drop{kind:0,quantity:7,origin: crate::collectible::Origin::Table},[1000,0,0],&mut random),Ok(7));
        assert_eq!(runtime.actors[..runtime.len].iter().filter(|a|a.lifecycle==Lifecycle::Alive&&a.dynamic_currency()).count(),8);
        assert_eq!(runtime.actors[drop_slot].entry.pos(),drop.entry.pos());
        runtime.request_original_room(&room0,0,&flags).unwrap();
        runtime.finish_original_room(0,&mut flags).unwrap();
        assert_eq!((runtime.placed_len,runtime.len),(95,95));
        assert!(!runtime.attention_owner_valid(old_gs));
        assert!(runtime.actors[..90].iter().all(|a|a.home_room==0||a.home_room==u8::MAX||a.lifecycle==Lifecycle::Destroyed));
        runtime.request_original_room(&room1,1,&flags).unwrap();
        runtime.finish_original_room(1,&mut flags).unwrap();
        let restored_gs=runtime.actors[..90].iter().position(|a|a.entry.id==old_gs.profile&&a.home_room==1&&a.lifecycle==Lifecycle::Alive).unwrap();
        assert_ne!(runtime.attention_owner(restored_gs as u8).unwrap().generation,old_gs.generation);
        assert!(!runtime.attention_owner_valid(old_gs));
    }

    #[test]
    fn sword_ac_selects_nearest_once_and_preserves_other_room() {
        let mut runtime=world(EN_KUSA,0,0);
        runtime.actors[1]=runtime.actors[0];
        runtime.actors[0].entry.pos_x=30;
        runtime.len=2;
        let quad=[[-30.0,20.0,-5.0],[30.0,20.0,-5.0],[-30.0,20.0,5.0],[30.0,20.0,5.0]];
        assert_eq!(runtime.consume_sword_hits([Some(quad),Some(quad)],1),[None,None]);
        let result=runtime.consume_sword_hits([Some(quad),Some(quad)],0);
        assert_eq!(result,[Some([0,0,0]),None]);
        assert!(runtime.actors[0].active);
        assert!(runtime.actors[1].active,"AT only marks AC_HIT before actor update");
        runtime.update([0,0,0],0,&|_,_|1);
        assert!(!runtime.actors[1].active);
        assert!(runtime.actors[1].lifecycle==Lifecycle::Killed);
        assert_eq!(runtime.take_grass_cuts(),[Some([0,0,0]),None]);
        assert_eq!(runtime.take_grass_cuts(),[None,None]);
        runtime.update([0,0,0],0,&|_,_|1);
        assert!(runtime.actors[1].lifecycle==Lifecycle::Destroyed);
    }

    #[test]
    fn grass_ac_uses_native_floor_snap_and_missing_floor_kills() {
        let mut runtime=world(EN_KUSA,0,0);
        runtime.actors[0].entry.pos_y=20;
        runtime.snap_grass_floor(|ray| { assert_eq!(ray,[0,50,0]); Some(3) });
        assert_eq!(runtime.actors[0].entry.pos(),[0,3,0]);
        runtime.snap_grass_floor(|_|None);
        assert!(runtime.actors[0].lifecycle==Lifecycle::Killed);
    }

    #[test]
    fn native_type1_cut_waits_and_regrows_before_rearming_ac() {
        use crate::grass::Stage;
        let mut runtime = world(EN_KUSA, 0xff01, 0);
        let quad = [[-30.0,20.0,-5.0],[30.0,20.0,-5.0],[-30.0,20.0,5.0],[30.0,20.0,5.0]];
        assert_eq!(runtime.consume_sword_hits([Some(quad), None], 0)[0], Some([0;3]));
        runtime.update([0;3], 0, &|_,_|1);
        assert!(runtime.actors[0].active);
        assert_eq!(crate::grass::stage(runtime.actors[0].anim_frame), Stage::Cut);
        assert_eq!(runtime.take_grass_cuts(), [Some([0;3]), None]);
        assert_eq!(runtime.consume_sword_hits([Some(quad), None], 0), [None, None]);
        for _ in 0..119 { runtime.update([0;3], 0, &|_,_|1); }
        assert_eq!(crate::grass::stage(runtime.actors[0].anim_frame), Stage::Cut);
        runtime.update([0;3], 0, &|_,_|1);
        assert_eq!(crate::grass::stage(runtime.actors[0].anim_frame), Stage::Growing);
        assert_eq!(crate::grass::timer(runtime.actors[0].anim_frame), 0);
        for _ in 0..25 { runtime.update([0;3], 0, &|_,_|1); }
        assert_eq!(crate::grass::stage(runtime.actors[0].anim_frame), Stage::Growing);
        assert_eq!(runtime.consume_sword_hits([Some(quad), None], 0), [None, None]);
        runtime.update([0;3], 0, &|_,_|1);
        assert_eq!(crate::grass::stage(runtime.actors[0].anim_frame), Stage::Whole);
        assert_eq!(runtime.consume_sword_hits([Some(quad), None], 0)[0], Some([0;3]));
    }

    #[test]
    fn scrub_heart_owns_a_room_while_thrown_hearts_survive_the_transition() {
        use crate::collectible::{Drop, Origin, Random, HEART, HEART_PICKUP};
        let mut pool = ActorSystem::from_oact(None, 9);
        let mut random = Random(23);
        let pos = [-946, -1880, -767];
        let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        assert_eq!(pool.spawn_currency(Drop::SCRUB_HEART, pos, &mut random), Ok(1));
        for tick in 0..450 {
            assert_eq!(pool.update_dropped_currency([-915,-1880,-767].map(|v|v<<8), tick, &mut random, |_,_| unreachable!()), 0);
            let a = &pool.actors[0];
            assert!(a.active && a.visible && a.dynamic_currency() && a.entry.rot_x < 0);
            assert_eq!(a.entry.pos(), pos);
        }
        let generation = pool.generations[0];
        assert_ne!(generation, 0);
        let thrown = Drop {kind: HEART, quantity: 1, origin: Origin::Direct};
        assert_eq!(pool.spawn_currency(thrown, [600;3], &mut random), Ok(1));
        pool.finish_original_room(4, &mut flags).unwrap();
        assert!(pool.actors[0].lifecycle == Lifecycle::Destroyed);
        assert_eq!((pool.generations[0], pool.categories.category(0)), (0, None));
        assert!(pool.actors[1].active && pool.actors[1].home_room == u8::MAX);
        assert_eq!(pool.spawn_currency(Drop::SCRUB_HEART, pos, &mut random), Ok(1));
        assert_ne!(pool.generations[0], generation);
        assert_eq!(pool.actors[0].home_room, 4);
        for tick in 0..=15 {
            let award = pool.update_dropped_currency(pos.map(|v|v<<8), tick, &mut random, |_,p| (p,false));
            assert_eq!(award, if tick == 0 { HEART_PICKUP } else { 0 });
            assert_eq!(pool.actors[0].active, tick < 15);
        }
        assert!(pool.actors[1].active);
    }

    #[test]
    fn dropped_currency_uses_real_slots_motion_and_one_normal_pickup() {
        use crate::collectible::{Drop, Random, GREEN, MotionStage};
        let mut runtime = world(EN_KUSA, 0, 0);
        let mut random = Random(1);
        assert_eq!(runtime.spawn_currency(Drop { kind: GREEN, quantity: 3, origin: crate::collectible::Origin::Table },
            [100,0,100], &mut random), Ok(3));
        assert_eq!(runtime.len, 4);
        assert_eq!(runtime.actors[0].entry.id, EN_KUSA);
        assert!(runtime.actors[1..4].iter().all(|actor| actor.rot_y == 0));
        let packed = runtime.actors[1].dist_sq;
        assert_eq!(runtime.update([0;3],0,&|_,_|1),0);
        assert_eq!(runtime.actors[1].dist_sq,packed,"static culling cannot overwrite float motion");
        assert_eq!(runtime.update_dropped_currency([0;3],1,&mut random,|_,p|(p,false)),0);
        assert_ne!(runtime.actors[1].drop_motion().pos,[100.0,0.0,100.0]);
        assert_eq!(runtime.update_dropped_currency([100,0,100].map(|v|v<<8),2,&mut random,|_,p|(p,false)),3);
        assert!(runtime.actors[1..4].iter().all(|a| a.drop_motion().stage == MotionStage::Collected));
        for frame in 3..18 {
            assert_eq!(runtime.update_dropped_currency([100,0,100].map(|v|v<<8),frame,&mut random,|_,p|(p,false)),0);
        }
        assert!(runtime.actors[1..4].iter().all(|a| a.lifecycle == Lifecycle::Killed));
        runtime.update([0;3],0,&|_,_|1);
        assert!(runtime.actors[1..4].iter().all(|a| a.lifecycle == Lifecycle::Destroyed));
        assert_eq!(runtime.spawn_currency(Drop {kind:GREEN,quantity:1,origin: crate::collectible::Origin::Direct},[0;3],&mut random),Ok(1));
        assert_eq!(runtime.len,4,"destroyed dynamic slots are reused without enlarging actor storage");
        runtime.clear_dropped_currency();
        assert!(runtime.actors[0].active,"scene cleanup only removes dynamic currency");
        assert!(runtime.actors[1..4].iter().all(|a| !a.active));
    }

    #[test]
    fn grass_and_currency_field_reuse_keeps_npc_q12_animation_disjoint() {
        let mut runtime = world(EN_KO, 0, 0);
        let initial = runtime.actors[0].anim_frame;
        runtime.update([0;3],0,&|_,_|32);
        let after = runtime.actors[0].anim_frame;
        assert!(after > initial);
        let mut random = crate::collectible::Random(1);
        runtime.spawn_currency(crate::collectible::Drop {kind:0,quantity:1,origin: crate::collectible::Origin::Table},[100;3],&mut random).unwrap();
        runtime.update_dropped_currency([0;3],1,&mut random,|_,p|(p,false));
        runtime.clear_dropped_currency();
        assert_eq!(runtime.actors[0].anim_frame,after);
        assert_eq!(runtime.actors[0].entry.id,EN_KO);
        assert!(runtime.actors[0].active);
    }

    fn models<'a>(model: &'a Prm<'a>) -> Models<'a, 'a> {
        Models {
            gossip: Some(model),
            grass: Some(model),
            bush: Some(model),
            grass_stump: Some(model),
            sign: Some(model),
            rupee_green: Some(model),
            rupee_blue: Some(model),
            rupee_red: Some(model),
            nut: Some(model),
            heart: Some(model),
            heart_get: Some(model),
            pot: Some(model),
        }
    }

    #[test]
    fn profile_identity_and_supported_params() {
        let profile = actor_profile(EN_ITEM00, 0x3f02).unwrap().resolve();
        assert_eq!(
            (profile.id, profile.category, profile.object_id),
            (EN_ITEM00, 8, 1)
        );
        assert!(actor_profile(EN_ITEM00, 3).is_none());
        assert!(actor_profile(0xffff, 0).is_none());
        let mut unknown = world(0xffff, 0, 0);
        assert_eq!(unknown.update([0; 3], 0, &|_, _| 1), 0);
        assert!(unknown.actors[0].kind() == Kind::Unknown);
        assert!(!unknown.actors[0].visible);
    }

    #[test]
    fn rupee_initial_yaw_spin_wrap_and_room_filter() {
        let mut runtime = world(EN_ITEM00, 0, i16::MAX - 100);
        let yaw = runtime.actors[0].rot_y;
        assert_eq!(runtime.update([100, 0, 0], 1, &|_, _| 1), 0);
        assert_eq!(runtime.actors[0].rot_y, yaw);
        assert!(!runtime.actors[0].visible);
        assert_eq!(runtime.update([100, 0, 0], 0, &|_, _| 1), 0);
        assert_eq!(runtime.actors[0].rot_y, yaw.wrapping_add(960));
        assert!(runtime.actors[0].visible);
    }

    #[test]
    fn each_rupee_awards_once_and_disables_interaction_immediately() {
        for (params, value) in [(0, 1), (1, 5), (2, 20)] {
            let mut runtime = world(EN_ITEM00, params, 0);
            assert_eq!(runtime.update([0; 3], 0, &|_, _| 1), value);
            let actor = &runtime.actors[0];
            assert!(actor.lifecycle == Lifecycle::Killed);
            assert!(!actor.active && !actor.visible && !actor.interactable);
            assert!(runtime.nearest_interaction().is_none());
            assert_eq!(runtime.update([0; 3], 0, &|_, _| 1), 0);
            assert!(runtime.actors[0].lifecycle == Lifecycle::Destroyed);
            assert_eq!(runtime.update([0; 3], 0, &|_, _| 1), 0);
        }
    }

    #[test]
    fn pickup_thresholds_preserve_horizontal_and_vertical_boundaries() {
        for (pos, picked) in [
            ([30, 50, 0], 1),
            ([31, 0, 0], 0),
            ([0, 51, 0], 0),
            ([0, -50, 30], 1),
            ([0, -51, 0], 0),
            ([22, 0, 22], 0),
        ] {
            let mut runtime = world(EN_ITEM00, 0, 0);
            assert_eq!(runtime.update(pos, 0, &|_, _| 1), picked);
        }
    }

    #[test]
    fn rupee_draw_keeps_model_transform_and_stops_after_pickup() {
        let mut runtime = world(EN_ITEM00, 1, 500);
        let model = Prm(&[]);
        let models = models(&model);
        let _ = crate::room::take_draws();
        runtime.update([100, 0, 0], 0, &|_, _| 1);
        runtime.draw_visible(&models, &Mat3I16, [0; 3]);
        assert_eq!(
            crate::room::take_draws(),
            vec![crate::room::Draw {
                slot: crate::vram::ACTOR_MODEL_RUPEE_BLUE,
                pos: [0, 11, 0],
                yaw: 1460,
                scale: 61,
            }]
        );
        runtime.update([0; 3], 0, &|_, _| 1);
        runtime.draw_visible(&models, &Mat3I16, [0; 3]);
        runtime.draw_unculled(&models, &Mat3I16, [0; 3]);
        assert!(crate::room::take_draws().is_empty());
    }

    #[test]
    fn retained_grass_stays_dead_and_fresh_spawn_restores_it() {
        let mut runtime = world(EN_KUSA, 0, 0);
        runtime.update([0; 3], 0, &|_, _| 1);
        assert_eq!(runtime.cut_nearest_grass(), Some([0; 3]));
        runtime.update([0; 3], 1, &|_, _| 1);
        runtime.update([0; 3], 0, &|_, _| 1);
        assert!(runtime.nearest_kind(Kind::Grass).is_none());
        assert!(!runtime.actors[0].active);
        let mut fresh = world(EN_KUSA, 0, 0);
        fresh.update([0; 3], 0, &|_, _| 1);
        assert!(fresh.nearest_kind(Kind::Grass).is_some());
    }

    #[test]
    fn message_reveal_and_close_edges_do_not_cut_nearby_grass() {
        use crate::message::{gameplay_input_allowed, Dialogue, Message, Update};
        let mut runtime = world(EN_KUSA, 0, 0);
        runtime.update([0; 3], 0, &|_, _| 1);
        let bytes = b"OMSG\x01\x00\x01\x00\x00\x03\x01\x00\x04Text";
        let mut dialogue = Dialogue::new(Message::new(bytes).unwrap());
        assert_eq!(dialogue.update(true, true), Update::Active);
        assert!(!gameplay_input_allowed(true, true));
        assert!(runtime.nearest_kind(Kind::Grass).is_some());
        assert_eq!(dialogue.update(true, true), Update::Closed);
        if gameplay_input_allowed(true, false) {
            runtime.cut_nearest_grass();
        }
        assert!(runtime.nearest_kind(Kind::Grass).is_some());
        // A fresh gameplay press on the next tick still cuts through the actual
        // actor implementation, so the ownership gate does not disable grass.
        assert!(gameplay_input_allowed(false, false));
        assert_eq!(runtime.cut_nearest_grass(), Some([0; 3]));
    }

    static DESTROY_COUNT: AtomicUsize = AtomicUsize::new(0);
    pub(super) fn counted_destroy(_: &mut Actor) {
        DESTROY_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn destroy_runs_once_at_removal_or_teardown() {
        DESTROY_COUNT.store(0, Ordering::SeqCst);
        {
            let mut runtime = world(EN_ITEM00, 0, 0);
            runtime.actors[0].profile = Some(ProfileKind::Counted);
            runtime.update([0; 3], 0, &|_, _| 1);
            assert_eq!(DESTROY_COUNT.load(Ordering::SeqCst), 0);
            runtime.update([0; 3], 1, &|_, _| 1);
            assert_eq!(DESTROY_COUNT.load(Ordering::SeqCst), 1);
            runtime.actors[0].destroy();
            assert_eq!(DESTROY_COUNT.load(Ordering::SeqCst), 1);
        }
        assert_eq!(DESTROY_COUNT.load(Ordering::SeqCst), 1);
        {
            let mut runtime = world(EN_ITEM00, 0, 0);
            runtime.actors[0].profile = Some(ProfileKind::Counted);
        }
        assert_eq!(DESTROY_COUNT.load(Ordering::SeqCst), 2);
    }
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
fn original_category(id:u16,kind:Kind)->Option<u8>{
 match id{0x0028=>Some(9),0x00c7|0x0055|0x0037|0x0095=>Some(5),0x003e|ELF_MSG2=>Some(1),0x000a=>Some(11),0x016d=>Some(4),_=>match kind{
 Kind::Npc=>Some(4),Kind::GossipStone|Kind::Sign|Kind::DirSign|Kind::Grass=>Some(6),Kind::Rupee=>Some(7),_=>None}}
}
