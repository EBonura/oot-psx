//! Room texture upload into VRAM, and the per-texture material table the
//! renderer indexes by `Tri::tex_id`.
//!
//! Each room texture is a PSoXide **`.psxt`** blob (embedded in the PRM, the
//! same cooked-texture format the editor/engine use) parsed zero-copy by
//! [`psx_asset::Texture`]. Textures upload at their **native depth** into two
//! bands: 4-bit ones pack into five 64-px pages (X 320..639), 8-bit ones into
//! one 128-px page (X 768..895). Each band has its own [`TextureWindowAtlas`];
//! a 4-bit texture that no longer fits its band is promoted to 8-bit and
//! placed in the 8-bit band instead. The extractor keeps a PRM's 8-bit texels
//! under the 8-bit page (`ROOM_8BIT_BUDGET`), so nothing is silently dropped.
//!
//! Each texture gets a GP0(E2) texture window (via [`TextureWindow`]) so OoT's
//! tiling UVs wrap inside the texture's own sub-rectangle of the shared page,
//! exactly as the N64 RDP G_TX_WRAP did. Transparency stays a *per-triangle*
//! decision (XLU mode), so the stored packet words are opaque; the renderer
//! derives the blended variant per triangle.
//!
//! PRM v4 textures carry mip levels (appended to the table as ordinary
//! textures); [`TexSlot::mip`] links a base slot to its levels so the renderer
//! can pick one per triangle.
//!
//! VRAM map (16bpp, 1024x512): framebuffers X 0..319 Y 0..479; room 4-bit
//! band X 320..639, 8-bit band X 768..895 (Y 0..255; actors use the same X at
//! Y 256..511; the title logo owns X 640..719 Y 0); CLUTs Y 480..511.

use psx_asset::Texture;
use psx_gpu::material::{BlendMode, TextureMaterial, TextureWindow, TexturedGouraudPacketMaterial};
use psx_vram::{
    Clut, ClutRowAllocator, TextureDepth, TextureWindowAtlas, TextureWindowPlacement, TexturePage,
    VramRect,
};
use psxed_format::texture::Depth;

use crate::prm::Prm;
use crate::skeleton::Skm;
use crate::vram_map;

/// First VRAM column of the 4-bit band (just past the framebuffers): five
/// 64-px pages, X 320..639.
const TEX_BASE_X_4: u16 = 320;
const NUM_PAGES_4: usize = 5;
/// The 8-bit band: one 128-px page at X 768..895 (X 640..767 is the title
/// logo's 8-bit page while the title is up; X 896..1023 the HUD/font corner).
const TEX_BASE_X_8: u16 = 768;
const NUM_PAGES_8: usize = 1;
/// First VRAM row of the CLUT band (below both framebuffers).
const CLUT_BASE_Y: u16 = 496;
/// CLUT band height in rows.
const CLUT_ROWS: usize = 16;
// Texture-table capacities. Each table holds exactly the textures of the largest model that is ever
// uploaded into it; tools/arena-pack-check.rs reads these `const NAME: usize = N;` lines and fails the
// pack when a cooked chunk has more textures (the upload would otherwise silently drop the extras).
/// Max textures per room (base + mip levels; ids are u8, 0xFF = none). The largest is the gameplay Hyrule Field (126 after identical mip levels share a slot).
pub const MAX_TEX: usize = 144;
/// Max textures in the Link SKM blob (adult Link, the title's, has 34; child Link 14).
pub const MAX_SKM_TEX: usize = 34;
const KOKIRI_BOY_TEX: usize = 10;
// The Field owl reuses the girl page while perched and Mido's in flight.
const KOKIRI_GIRL_TEX: usize = 16;
const MIDO_TEX: usize = 21;
const ZELDA_RIDER_TEX: usize = 28;
const IMPA_RIDER_TEX: usize = 23;
/// 25 and the open left hand's 3 (`--limb-alt 5:0xE1A8`).
const GANON_RIDER_TEX: usize = 28;
pub const STORY_LIGHT_TEX: usize = GANON_RIDER_TEX / 2;
const EPONA_TEX: usize = 16;
/// The nightmare horses' textures with their mip levels (their cook gives tiling ones mips, as rooms have): Zelda's 16 + 3,
/// Ganondorf's 14 + 8.
const ZELDA_HORSE_TEX: usize = 19;
const GANON_HORSE_TEX: usize = 22;
/// "No mip level" marker in [`TexSlot::mip`].
pub const NO_MIP: u8 = 0xFF;

/// Resolved placement of one room texture: opaque native packet words
/// (CLUT + tpage + texture window) plus the in-page texel origin added to UVs.
#[derive(Clone, Copy)]
pub struct TexSlot {
    /// Native GPU words. Slots use neutral tint; per-vertex colour owns shading.
    pub packet: TexturedGouraudPacketMaterial,
    pub u_off: u8,
    pub v_off: u8,
    pub valid: bool,
    /// Slot ids of this texture's mip levels 1..=3 ([`NO_MIP`] = none).
    pub mip: [u8; 3],
    /// `128 * 256 / mean CLUT colour` per channel (Q8): the vertex colour that
    /// makes this texture's AVERAGE texel come out as `colour`. N64 fog REPLACES
    /// the pixel with the fog colour; the PS1 can only modulate the texel, so a
    /// fully fogged tri gets `fog * fog_inv` and washes to the fog colour on
    /// average (the texture pattern survives faintly, as a real haze).
    /// Bit 15 of `fog_inv[0]` ([`HAZE_CLUTS`]): this slot's 16-entry CLUT is followed by its four
    /// haze levels (CLUT word + 1 ..= + 4), see `haze_cluts`.
    pub fog_inv: [u16; 3],
}

/// [`TexSlot::fog_inv`]`[0]` flag: the slot's CLUT is followed by its four haze levels.
pub const HAZE_CLUTS: u16 = 0x8000;

const EMPTY_SLOT: TexSlot = TexSlot {
    packet: TexturedGouraudPacketMaterial::from_texture(TextureMaterial::new(0, 0)),
    u_off: 0,
    v_off: 0,
    valid: false,
    mip: [NO_MIP; 3],
    fog_inv: [256; 3],
};

/// The haze target's floor per channel (5-bit, of 31): the texel the GPU's modulation (`texel * colour / 128`) passes the vertex
/// colour through unchanged. A haze level moves the CLUT toward the mean raised to it, so a texture darker than half the fog (the
/// Kokiri canopy leaves, mean (5,11,2)) can still wash to the fog colour: from its own mean the wash needs a vertex colour over 255,
/// clamps, and the flat level 4 drew bright flat green where the N64 shows the fog.
const HAZE_FLOOR: i32 = 16;

/// [`TexSlot::fog_inv`] from a raw ABGR1555 CLUT (transparent 0x0000 entries
/// skipped; an all-transparent CLUT gets the neutral 256 = fog as-is). `floor`: the lowest mean per
/// channel (8-bit) it targets, [`HAZE_FLOOR`] for a slot with haze levels (the colour they move to).
fn clut_fog_inv(clut: &[u8], floor: u32) -> [u16; 3] {
    let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
    for e in clut.chunks_exact(2) {
        let c = psx_math::le::read_u16(e, 0);
        if c & 0x7FFF == 0 {
            continue;
        }
        r += ((c & 0x1F) as u32) * 255 / 31;
        g += (((c >> 5) & 0x1F) as u32) * 255 / 31;
        b += (((c >> 10) & 0x1F) as u32) * 255 / 31;
        n += 1;
    }
    if n == 0 {
        return [256; 3];
    }
    let inv = |sum: u32| ((128 * 256) / (sum / n).max(floor)).min(4095) as u16;
    [inv(r), inv(g), inv(b)]
}

/// 80-entry haze blocks per 1024-entry CLUT row.
const HAZE_PER_ROW: u16 = 12;

/// The two texture bands + the CLUT rows one upload allocates from.
#[derive(Clone, Copy)]
struct Bands {
    /// One atlas a page, filled in page order (the first fit of one five-page atlas), so a page that is too full is passed over
    /// without its scan (`a4_full`).
    a4: [TextureWindowAtlas<1>; NUM_PAGES_4],
    a8: TextureWindowAtlas<NUM_PAGES_8>,
    /// Per 4-bit page and window width (8 << k texels), the least window height (in 8-texel units) that found no place there, 0 for
    /// none. Pages only fill up and a free aligned window holds free aligned windows of every smaller power-of-two size, so a texture
    /// at least as wide and as tall finds none there either: [`Bands::place`] passes the page over, and the placements are those
    /// of the full scan.
    a4_full: [[u8; 5]; NUM_PAGES_4],
    cluts: ClutRowAllocator<CLUT_ROWS>,
    actor_pixels: bool,
    /// The CLUT row the room textures' haze blocks are cut from, and the next block in it (see
    /// [`Bands::haze_block`]).
    haze_y: u16,
    haze_next: u16,
}

impl Bands {
    fn new(clut_base_y: u16) -> Self {
        Self {
            a4: [const { TextureWindowAtlas::new() }; NUM_PAGES_4],
            a8: TextureWindowAtlas::new(),
            a4_full: [[0; 5]; NUM_PAGES_4],
            cluts: ClutRowAllocator::new(clut_base_y),
            actor_pixels: clut_base_y < CLUT_BASE_Y,
            haze_y: 0,
            haze_next: HAZE_PER_ROW,
        }
    }

    /// An 80-entry block for a 16-entry CLUT and its four haze levels. Blocks are cut from whole rows
    /// taken from the allocator one at a time: asking it for 80 entries per texture scanned every
    /// used row's slots, and the scene loads grew by a few vblanks.
    fn haze_block(&mut self) -> Option<Clut> {
        if self.haze_next >= HAZE_PER_ROW {
            self.haze_y = self.cluts.alloc(1024)?.y();
            self.haze_next = 0;
        }
        let c = Clut::new(self.haze_next * 80, self.haze_y);
        self.haze_next += 1;
        Some(c)
    }

    /// Place a `w x h` texel texture at `depth`; a full 4-bit band falls back to
    /// the 8-bit one (the caller then promotes the pixels). Returns the
    /// placement, the tpage X and the depth actually used.
    #[optimize(size)]
    fn place(&mut self, w: u16, h: u16, depth: TextureDepth) -> Option<(TextureWindowPlacement, u16, TextureDepth)> {
        let rows = if self.actor_pixels { 224 } else { 256 };
        if matches!(depth, TextureDepth::Bit4) {
            // Window sizes are powers of two in 8..=128 (`window_ok`, `tiled_size`): width 8 << k, height `hu` units.
            let k = (w.trailing_zeros() as usize).saturating_sub(3).min(4);
            let hu = (h >> 3) as u8;
            let mut page = 0u16;
            for (atlas, full) in self.a4.iter_mut().zip(self.a4_full.iter_mut()) {
                if !full[..=k].iter().any(|&f| f != 0 && f <= hu) {
                    if let Some(p) = atlas.allocate_with_usable_rows(w, h, rows) {
                        return Some((p, TEX_BASE_X_4 + page * 64, TextureDepth::Bit4));
                    }
                    if full[k] == 0 || hu < full[k] {
                        full[k] = hu;
                    }
                }
                page += 1;
            }
        }
        let p = self.a8.allocate_with_usable_rows(w, h, rows)?;
        Some((p, TEX_BASE_X_8 + p.page_index() * 128, TextureDepth::Bit8))
    }
}

// Resolved slot table + a staging buffer for the 4-bit -> 8-bit promotion.
static mut TEX_SLOTS: [TexSlot; MAX_TEX] = [EMPTY_SLOT; MAX_TEX];
static mut SKM_TEX_SLOTS: [TexSlot; MAX_SKM_TEX] = [EMPTY_SLOT; MAX_SKM_TEX];
static mut SWORD_HELD_SLOTS: [TexSlot; 4] = [EMPTY_SLOT; 4];
static mut SWORD_SHEATH_SLOTS: [TexSlot; 2] = [EMPTY_SLOT; 2];
static mut SWORD_BANK: &'static [u8] = &[];
static mut GRASS_BANK: &'static [u8] = &[];
static mut GRASS_BUSH_SLOTS: [TexSlot; 1] = [EMPTY_SLOT; 1];

pub fn bind_grass_bank(bytes: &'static [u8]) { unsafe { GRASS_BANK = bytes; } }
pub fn grass_bush_slots() -> &'static [TexSlot] { unsafe { &GRASS_BUSH_SLOTS } }
/// The placed recovery heart's textures (`gameplay_objects::HEART_GET`, object_gi_heart's gGiRecoveryHeartDL), after every other
/// actor texture of the kit.
static mut HEART_GET_SLOTS: [TexSlot; 3] = [EMPTY_SLOT; 3];
pub fn heart_get_slots() -> &'static [TexSlot] { unsafe { &*core::ptr::addr_of!(HEART_GET_SLOTS) } }
static mut SHIELD_BANK: &'static [u8] = &[];
static mut SHIELD_HAND_SLOTS: [TexSlot; 3] = [EMPTY_SLOT; 3];
static mut SHIELD_SWORD_BACK_SLOTS: [TexSlot; 4] = [EMPTY_SLOT; 4];
static mut SHIELD_BACK_SLOTS: [TexSlot; 2] = [EMPTY_SLOT; 2];
/// The first person Slingshot (`sling_models`): the arm's textures, the string's.
static mut SLING_BANK: &'static [u8] = &[];
static mut SLING_ARM_SLOTS: [TexSlot; 4] = [EMPTY_SLOT; 4];
static mut SLING_STRING_SLOTS: [TexSlot; 2] = [EMPTY_SLOT; 2];
pub fn bind_sling_bank(bytes: &'static [u8]) { unsafe { SLING_BANK = bytes; } }
#[inline(never)]
pub fn sling_bank() -> Option<crate::sling_models::Bank<'static>> { crate::sling_models::Bank::parse(unsafe { SLING_BANK }) }
pub fn sling_slots(string: bool) -> &'static [TexSlot] {
    unsafe { if string { &*core::ptr::addr_of!(SLING_STRING_SLOTS) } else { &*core::ptr::addr_of!(SLING_ARM_SLOTS) } }
}
static mut BABA_BANK: &'static [u8] = &[];
// All zero (no slot is valid until an upload fills it, and every reader tests `valid`), so it is zero-initialised storage. It left the padding
// in front of the overlay arena (`.bss.oot_pad`, see `build_layout.rs`) for the plain .bss to give the held items' resident code its room there.
static mut BABA_SLOTS: [[TexSlot;5];6] = unsafe { core::mem::zeroed() };
/// Gohma's bank (the lair's boss kit has no Deku Baba bank): its parts take the Baba parts' slot tables.
static mut GOHMA_BANK: &'static [u8] = &[];
pub fn bind_gohma_bank(bytes: &'static [u8]) { unsafe { GOHMA_BANK = bytes; } }
pub fn gohma_slots(index: usize) -> &'static [TexSlot] { unsafe { &BABA_SLOTS[index] } }
pub fn bind_baba_bank(bytes:&'static[u8]) {unsafe {BABA_BANK=bytes;}}
/// The Deku scrub's skeleton (the Deku Tree kit): its textures follow the Skulltula's in the Mido skeleton table.
static mut SCRUB_BANK: &'static [u8] = &[];
/// Entries of the Mido skeleton table the kit's own skeleton takes (the Deku Tree: the Skulltula's 9); the scrub's follow.
static mut SCRUB_FIRST: usize = 0;
/// Obj_Switch's eye (`gEyeSwitch2DL`, oot-puzzles), Dungeon kit only: the three cooks (open, half-shut, shut eye; `ObjSwitch_DrawEye` binds the
/// texture through segment 8). Slot 0 is the open cook's texture, 1 and 2 the others'; the draw uses the open cook's mesh with one of them. A set
/// of its own, outside the `ACTOR_MODEL_*` table, so the scene load's model arrays keep their size.
static mut EYE_COOKS: [&'static [u8]; 3] = [&[], &[], &[]];
static mut EYE_SLOTS: [TexSlot; 3] = [EMPTY_SLOT; 3];
pub fn bind_eye(cooks: [&'static [u8]; 3]) { unsafe { EYE_COOKS = cooks; } }
pub fn eye_slots() -> &'static [TexSlot] { unsafe { &*core::ptr::addr_of!(EYE_SLOTS) } }
/// The eye's mesh (the open cook), parsed where it is drawn: kept out of `gameplay_objects::Models`, which the scene load passes by value.
pub fn eye_model() -> Option<Prm<'static>> { Prm::new(unsafe { EYE_COOKS[0] }) }
pub fn bind_scrub_bank(bytes:&'static[u8],first:usize) {unsafe {SCRUB_BANK=bytes;SCRUB_FIRST=first.min(MIDO_TEX_SLOTS.len());}}
pub fn scrub_slots() -> &'static [TexSlot] { unsafe { &MIDO_TEX_SLOTS[SCRUB_FIRST..] } }
pub fn baba_slots(index:usize)->&'static[TexSlot] {unsafe {&BABA_SLOTS[index]}}
pub fn bind_shield_bank(bytes: &'static [u8]) { unsafe { SHIELD_BANK = bytes; } }
pub fn shield_slots(index: usize) -> &'static [TexSlot] {
    unsafe { match index { 0 => &SHIELD_HAND_SLOTS, 1 => &SHIELD_SWORD_BACK_SLOTS, _ => &SHIELD_BACK_SLOTS } }
}

/// Persistent post-nightmare resource; every actor atlas rebuild includes it.
pub fn bind_sword_bank(bytes: &'static [u8]) { unsafe { SWORD_BANK = bytes; } }
pub fn sword_slots(held: bool) -> &'static [TexSlot] {
    unsafe { if held { &SWORD_HELD_SLOTS } else { &SWORD_SHEATH_SLOTS } }
}
/// Epona's title textures (16 in epona.prm); small fixed table in the actor band.
static mut EPONA_TEX_SLOTS: [TexSlot; EPONA_TEX] = [EMPTY_SLOT; EPONA_TEX];
/// Nightmare En_Viewer horse texture tables. They share the actor VRAM band with
/// the temporary rider Link, but keep separate slot indices because each PRM has
/// its own texture table.
static mut GANON_HORSE_TEX_SLOTS: [TexSlot; GANON_HORSE_TEX] = [EMPTY_SLOT; GANON_HORSE_TEX];
/// The nightmare's drawbridge chain and bridge model, loaded only for this beat.
static mut DRAWBRIDGE_PRM: Option<&'static Prm<'static>> = None;
static mut GANON_RIDER_TEX_SLOTS: [TexSlot; GANON_RIDER_TEX] = [EMPTY_SLOT; GANON_RIDER_TEX];
/// Kokiri NPC (En_Ko) skeleton textures: object_km1 (boys) / object_kw1 (girls).
static mut KOKIRI_BOY_TEX_SLOTS: [TexSlot; KOKIRI_BOY_TEX] = [EMPTY_SLOT; KOKIRI_BOY_TEX];
static mut KOKIRI_GIRL_TEX_SLOTS: [TexSlot; KOKIRI_GIRL_TEX] = [EMPTY_SLOT; KOKIRI_GIRL_TEX];
/// The girl's three eye textures (open, half, closed: `sKw1Eyes`), each in its own VRAM rect, and the texture they stand for; the
/// texture is 0 when they did not fit (her eyes then swap in place, [`GIRL_SWAP`]).
static mut GIRL_EYES: [TexSlot; 3] = [EMPTY_SLOT; 3];
static mut GIRL_EYE_TEX: usize = 0;
/// Fado's head textures (`gameplay_objects::FADO`, object_fa: eight) and her eye swap (`sFaEyes`, rewritten in place: there is one Fado).
static mut FADO_TEX_SLOTS: [TexSlot; 8] = [EMPTY_SLOT; 8];
static mut FADO_SWAP: SwapSlot = EMPTY_SWAP;
static mut FADO_UPLOADED_EYE: Option<usize> = None;
static mut MIDO_TEX_SLOTS: [TexSlot; MIDO_TEX] = [EMPTY_SLOT; MIDO_TEX];
// object_box ordinary chest cooks exactly its two native textures.
// Reject unsupported larger recipes at acceptance rather than reserve128 slots.
static mut CHEST_TEX_SLOTS: [TexSlot; 2] = [EMPTY_SLOT; 2];
/// The bands as the last actor-atlas upload left them: a room kit's chest and reward textures are placed after everything else.
static mut TAIL_BANDS: Option<Bands> = None;
/// Static actor models (small object PRMs: gossip stone, grass, signpost, the
/// three rupees), indexed by the `ACTOR_MODEL_*` constants. They share the actor
/// band with the skeletons so they render textured instead of flat.
pub const ACTOR_MODEL_GOSSIP: usize = 0;
pub const ACTOR_MODEL_GRASS: usize = 1;
pub const ACTOR_MODEL_SIGN: usize = 2;
pub const ACTOR_MODEL_RUPEE_GREEN: usize = 3;
pub const ACTOR_MODEL_RUPEE_BLUE: usize = 4;
pub const ACTOR_MODEL_RUPEE_RED: usize = 5;
pub const ACTOR_MODEL_KOKIRI_SWORD_GET: usize = 6;
pub const ACTOR_MODEL_DEKU_STICK_GET: usize = 7;
pub const ACTOR_MODEL_TREE_MOUTH:usize=8;
/// The recovery heart's drop quad (both kits: the grass of either drops one).
pub const ACTOR_MODEL_HEART_DROP: usize = 9;
/// The Deku Tree kit has no Gossip Stone or sign: the floor web's two meshes take those slots.
pub const ACTOR_MODEL_WEB_FLOOR: usize = ACTOR_MODEL_GOSSIP;
pub const ACTOR_MODEL_WEB_FRAGMENT: usize = ACTOR_MODEL_SIGN;
/// The Nut get and warp use the first textures. A green rupee occupies the last.
pub const ACTOR_MODEL_NUT_GET: usize = ACTOR_MODEL_RUPEE_GREEN;
pub const ACTOR_MODEL_NUT_DROP: usize = ACTOR_MODEL_RUPEE_BLUE;
/// Gohma's lair: the doorway's falling block (`gGohmaDoorDL`).
pub const ACTOR_MODEL_GOHMA_DOOR: usize = 10;
/// Obj_Syokudai (Deku Tree): the torch shares the lair-only door block slot, the flame billboard has its own.
pub const ACTOR_MODEL_TORCH: usize = ACTOR_MODEL_GOHMA_DOOR;
pub const ACTOR_MODEL_FLAME: usize = 11;
/// Obj_Switch (oot-puzzles): the floor plate, Dungeon kit only.
pub const ACTOR_MODEL_SWITCH: usize = 12;
/// Bg_Ydan_Sp's wall web (oot-puzzles, Puzzles owner), Dungeon kit only.
pub const ACTOR_MODEL_WEB_WALL: usize = 13;
/// Obj_Oshihiki (oot-puzzles, Puzzles owner): the push block, Dungeon kit only.
pub const ACTOR_MODEL_PUSHBLOCK: usize = 14;
/// The room kit's get-item reward model (`gameplay_objects::Models::room_kit_load`): the Deku Tree's slots are all taken, so the reward rides in a set of its own.
pub const ACTOR_MODEL_REWARD: usize = 15;
pub const NUM_ACTOR_MODELS: usize = 16;
const MAX_ACTOR_MODEL_TEX: usize = 6;
static mut ACTOR_MODEL_SLOTS: [[TexSlot; MAX_ACTOR_MODEL_TEX]; NUM_ACTOR_MODELS - 1] =
    [[EMPTY_SLOT; MAX_ACTOR_MODEL_TEX]; NUM_ACTOR_MODELS - 1];
/// The nightmare borrows the gameplay actors' texture descriptors. Zelda,
/// her horse, Impa and the drawbridge use 78 slots together. Ganondorf's slots stay
/// separate because the creation story also needs those during play.
///
/// Only the nightmare uploader and its renderer use this view. Every field
/// is a complete TexSlot array, with no new validity or alignment needs.
/// The uploader clears each set before filling it. The caller ends the
/// VRAM loan and uploads the gameplay actors again after the last draw.
#[repr(C)]
struct NightmareSlots {
    horse: [TexSlot; ZELDA_HORSE_TEX],
    zelda: [TexSlot; ZELDA_RIDER_TEX],
    impa: [TexSlot; IMPA_RIDER_TEX],
    drawbridge: [TexSlot; 8],
}

#[inline(always)]
fn nightmare_slots() -> *mut NightmareSlots {
    const {
        type GameplaySlots = [[TexSlot; MAX_ACTOR_MODEL_TEX]; NUM_ACTOR_MODELS - 1];
        assert!(core::mem::size_of::<NightmareSlots>() <= core::mem::size_of::<GameplaySlots>());
        assert!(core::mem::align_of::<NightmareSlots>() == core::mem::align_of::<GameplaySlots>());
    }
    core::ptr::addr_of_mut!(ACTOR_MODEL_SLOTS).cast()
}

/// The room kit's reward set (`ACTOR_MODEL_REWARD`): its own table, because the Slingshot has 7 textures and no other model has more than 6.
static mut REWARD_SLOTS: [TexSlot; REWARD_TEX] = [EMPTY_SLOT; REWARD_TEX];
const REWARD_TEX: usize = 8;
#[path = "vram_upload.rs"]
mod upload_strip;
static mut PIX_STAGE: [u8; upload_strip::STAGE_BYTES] = [0; upload_strip::STAGE_BYTES];
// CLUT staging: raw SKM CLUTs can have odd entry counts, so we pad to the
// depth's full 16/256 (an even, multiple-of-4 byte count) before uploading.
static mut CLUT_STAGE: [u8; 512] = [0; 512];

/// Replace room texture slot `i` (`texanim` points an animated composite at its
/// own VRAM rect). Call after [`upload`], which rebuilds every slot.
pub fn set_slot(i: usize, slot: TexSlot) {
    unsafe {
        if i < MAX_TEX {
            TEX_SLOTS[i] = slot;
        }
    }
}

impl TexSlot {
    /// Reconstruct the SDK material for immediate-mode title/composite draws.
    /// Room and actor packets consume the prepacked words directly.
    pub fn material(&self) -> TextureMaterial {
        let p = self.packet;
        let w = p.tex_window_word;
        let blend = if p.color0_command_word & (1 << 25) == 0 {
            BlendMode::Opaque
        } else {
            BlendMode::from_texture_page_bits((p.tpage_high_word >> 21) as u8)
        };
        TextureMaterial::new((p.clut_high_word >> 16) as u16, (p.tpage_high_word >> 16) as u16)
            .with_texture_window(TextureWindow::new((w & 31) as u8, ((w >> 5) & 31) as u8,
                ((w >> 10) & 31) as u8, ((w >> 15) & 31) as u8))
            .with_blend_mode(blend)
            .with_raw_texture(p.color0_command_word & (1 << 24) != 0)
            .with_dither(p.tpage_high_word & (1 << 25) != 0)
    }

    #[inline]
    pub fn packet_words(&self, blend: BlendMode) -> [u32; 4] {
        let p = self.packet;
        let (command, page) = if blend == BlendMode::Opaque {
            (p.color0_command_word, p.tpage_high_word)
        } else {
            (p.color0_command_word | (1 << 25),
             (p.tpage_high_word & !(0x0060 << 16)) | ((blend.texture_page_bits() as u32) << 21))
        };
        [p.tex_window_word, command, p.clut_high_word, page]
    }
}

/// The resolved per-texture table (valid after [`upload`]).
pub fn slots() -> &'static [TexSlot] {
    unsafe { &TEX_SLOTS }
}

/// The resolved per-texture table for SKM actor textures (valid after [`upload_skm`]).
pub fn skm_slots() -> &'static [TexSlot] {
    unsafe { &SKM_TEX_SLOTS }
}

pub fn kokiri_boy_slots() -> &'static [TexSlot] {
    unsafe { &KOKIRI_BOY_TEX_SLOTS }
}

pub fn kokiri_girl_slots() -> &'static [TexSlot] {
    unsafe { &KOKIRI_GIRL_TEX_SLOTS }
}

pub fn chest_slots() -> &'static [TexSlot] {
    unsafe { &CHEST_TEX_SLOTS }
}

/// Upload Link's textures together with the two Kokiri NPC skeletons into ONE
/// actor atlas (same VRAM band + CLUT rows as [`upload_skm`]), so all three
/// coexist for gameplay. A fresh atlas per skeleton would re-pack from the
/// band's first page and overwrite the others.
#[optimize(size)]
pub fn upload_gameplay_actors(
    link: &Skm,
    boy: Option<&Skm>,
    girl: Option<&Skm>,
    mido: Option<&Skm>,
    chest: Option<&Skm>,
    models: &[Option<&Prm>; NUM_ACTOR_MODELS],
    green: Option<&Prm>,
) {
    // SAFETY: single-threaded telemetry.
    #[cfg(feature = "vramhash")]
    unsafe { CAST_EPOCH.1 = CAST_EPOCH.0 == vram_map::act_epoch() };
    vram_map::mark_restored(vram_map::ACT_BITS);
    const SKM_TEX_BASE_Y: u16 = 256;
    const SKM_CLUT_BASE_Y: u16 = 480;
    let mut bands = Bands::new(SKM_CLUT_BASE_Y);
    unsafe {
        upload_skm_into_slots("link", link, &mut SKM_TEX_SLOTS, SKM_TEX_BASE_Y, &mut bands);
        let link_swap = SWAP;
        if let Some(b) = boy {
            upload_skm_into_slots("kokiri-boy", b, &mut KOKIRI_BOY_TEX_SLOTS, SKM_TEX_BASE_Y, &mut bands);
        }
        GIRL_SWAP = EMPTY_SWAP;
        GIRL_UPLOADED_EYE = None;
        GIRL_EYE_TEX = 0;
        if let Some(g) = girl {
            upload_skm_into_slots("kokiri-girl", g, &mut KOKIRI_GIRL_TEX_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            // Her eyes (EnKo_OverrideLimbDraw: segment 0x0A from sKw1Eyes) when the cook carries the alternates.
            if g.swap_target().is_some() { GIRL_SWAP = SWAP; }
        }
        clear_slots(&mut MIDO_TEX_SLOTS);
        MIDO_SWAP = EMPTY_SWAP;
        MIDO_UPLOADED_EYE = None;
        if let Some(mido) = mido {
            upload_skm_into_slots("mido", mido, &mut MIDO_TEX_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            MIDO_SWAP = SWAP;
        }
        if let Some(c) = chest {
            upload_skm_into_slots("chest", c, &mut CHEST_TEX_SLOTS, SKM_TEX_BASE_Y, &mut bands);
        }
        SWAP = link_swap;
        for (i, m) in models.iter().enumerate() {
            match m {
                Some(prm) => upload_prm_into_slots("actor-model", prm, model_slots_mut(i), SKM_TEX_BASE_Y, &mut bands),
                None => clear_slots(model_slots_mut(i)),
            }
        }
        // Nut get and the blue warp have two and five textures respectively.
        // The sixth record is free in each kit for the dropped green rupee.
        if let Some(prm) = green {
            upload_prm_into_slots("actor-model", prm, &mut model_slots_mut(ACTOR_MODEL_RUPEE_GREEN)[5..], SKM_TEX_BASE_Y, &mut bands);
        }
        if let Some(seed) = crate::gameplay_objects::seeds() {
            // Heart and Nut each have three drop textures. In the forest
            // the Nut's slot contains only the blue rupee's single texture.
            upload_prm_into_slots("actor-model", &seed.drop, &mut model_slots_mut(ACTOR_MODEL_HEART_DROP)[3..], SKM_TEX_BASE_Y, &mut bands);
            upload_prm_into_slots("actor-model", &seed.held, &mut model_slots_mut(ACTOR_MODEL_NUT_DROP)[3..], SKM_TEX_BASE_Y, &mut bands);
        }
        upload_eye(SKM_TEX_BASE_Y, &mut bands);
        if let Some(bank) = crate::grass_models::Bank::parse(GRASS_BANK) {
            upload_prm_into_slots("grass-bush", &bank.bush, &mut GRASS_BUSH_SLOTS, SKM_TEX_BASE_Y, &mut bands);
        } else { clear_slots(&mut GRASS_BUSH_SLOTS); }
        if let Some(bank) = crate::sword::Bank::parse(SWORD_BANK) {
            upload_skm_into_slots("sword-held", &bank.held, &mut SWORD_HELD_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            upload_skm_into_slots("sword-sheath", &bank.sheathed, &mut SWORD_SHEATH_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            SWAP = link_swap;
        }
        if let Some(bank) = crate::shield_models::Bank::parse(SHIELD_BANK) {
            upload_skm_into_slots("shield-hand", &bank.hand, &mut SHIELD_HAND_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            upload_skm_into_slots("shield-sword-back", &bank.sword_back, &mut SHIELD_SWORD_BACK_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            upload_skm_into_slots("shield-back", &bank.shield_back, &mut SHIELD_BACK_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            SWAP = link_swap;
        }
        if let Some(bank) = crate::sling_models::Bank::parse(SLING_BANK) {
            upload_skm_into_slots("sling-arm", &bank.arm, &mut SLING_ARM_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            upload_skm_into_slots("sling-string", &bank.string, &mut SLING_STRING_SLOTS, SKM_TEX_BASE_Y, &mut bands);
            SWAP = link_swap;
        }
        for part in 0..6 {
            if let Some(model)=crate::gohma_bank::part_skm(GOHMA_BANK,part) {
                upload_skm_into_slots("gohma",&model,&mut BABA_SLOTS[part],SKM_TEX_BASE_Y,&mut bands);
            }
            SWAP=link_swap;
        }
        if let Some(bank)=crate::dekubaba_bank::Bank::new(BABA_BANK) {
            for part in 0..6 {
                if let Some(model)=bank.part(part) {
                    upload_skm_into_slots("native-baba",&model,&mut BABA_SLOTS[part],SKM_TEX_BASE_Y,&mut bands);
                }
            }
            SWAP=link_swap;
        }
        if let Some(model)=Skm::new(SCRUB_BANK) {
            upload_skm_into_slots("scrub",&model,&mut MIDO_TEX_SLOTS[SCRUB_FIRST..],SKM_TEX_BASE_Y,&mut bands);
            SWAP=link_swap;
        }
        // Saria's skeleton whenever the kit has one: En_Sa's with the Kokiri Forest cast, or her bridge skeleton in the Lost Woods load
        // that carries the farewell (which has no Kokiri cast, gameplay_objects::KIT_CAST). Without one her face records are cleared.
        match &*core::ptr::addr_of!(crate::gameplay_objects::SARIA) {
            Some(saria) => { SARIA_FACE = upload_face_actor_at("saria", saria, saria_slots_mut(), SKM_TEX_BASE_Y, &mut bands); SWAP = link_swap; }
            None => SARIA_FACE = NO_FACE,
        }
        (FADO_SWAP, FADO_UPLOADED_EYE) = (EMPTY_SWAP, None);
        match (boy, &*core::ptr::addr_of!(crate::gameplay_objects::FADO)) {
            (Some(_), Some(fado)) => {
                upload_skm_into_slots("fado", fado, &mut *core::ptr::addr_of_mut!(FADO_TEX_SLOTS), SKM_TEX_BASE_Y, &mut bands);
                if fado.swap_target().is_some() { FADO_SWAP = SWAP; }
                SWAP = link_swap;
            }
            _ => clear_slots(&mut *core::ptr::addr_of_mut!(FADO_TEX_SLOTS)),
        }
        // Each girl blinks on her own timer and two can be drawn in one frame: the half and closed eyes get rects of their own, after
        // everything else so no other texture moves, and each girl's draw points her eye texture at hers (`girl_eye`).
        if let Some((g, (tex, 2..))) = girl.and_then(|g| Some((g, g.swap_target()?))) {
            let alt = |k: usize, bands: &mut Bands| upload_skm_texture(g, tex, Some(g.swap_alt(k)?), SKM_TEX_BASE_Y, bands);
            if let (Some(half), Some(closed)) = (alt(0, &mut bands), alt(1, &mut bands)) {
                GIRL_EYES = [KOKIRI_GIRL_TEX_SLOTS[tex], half, closed];
                GIRL_EYE_TEX = tex;
            }
        }
        // The placed heart's model last, so that no other texture moves for it.
        match &*core::ptr::addr_of!(crate::gameplay_objects::HEART_GET) {
            Some(prm) => upload_prm_into_slots("heart-get", prm, &mut *core::ptr::addr_of_mut!(HEART_GET_SLOTS), SKM_TEX_BASE_Y, &mut bands),
            None => clear_slots(&mut *core::ptr::addr_of_mut!(HEART_GET_SLOTS)),
        }
        TAIL_BANDS = Some(bands);
        // The cast's texel tail is in VRAM now: give it back while nothing was loaded above it.
        if boy.is_some() && TEXEL_TAIL_END != 0 && crate::loader::mark() == TEXEL_TAIL_END {
            #[cfg(feature = "vramhash")]
            { OOT_CAST_VRAM[0] += 1; OOT_CAST_VRAM[1] += (TEXEL_TAIL_END - TEXEL_TAIL_START) as u32 * 4; }
            crate::loader::release(TEXEL_TAIL_START);
            let given_back = [TEXEL_TAIL_END, TEXEL_TAIL_START];
            bind_texel_tail(&[], 0, 0);
            TEXEL_TAIL_GIVEN_BACK = given_back;
        }
        #[cfg(feature = "vramhash")]
        { CAST_EPOCH.0 = if boy.is_some() { vram_map::act_epoch() } else { u32::MAX }; cast_hash(); }
    }
}

/// `vramhash` (test-only): 0 and 1 the texel tails given back and their bytes, 2 textures an atlas upload placed from VRAM alone,
/// 3 [`cast_hash`]'s calls, 4 the cast's texels and CLUTs as VRAM holds them (FNV-1a), 5 their slots, 6 textures placed from VRAM
/// alone after something else wrote the actor band (a defect: must stay 0).
#[cfg(feature = "vramhash")]
#[no_mangle]
pub static mut OOT_CAST_VRAM: [u32; 7] = [0; 7];
/// `vramhash`: the actor band epoch ([`vram_map::act_epoch`]) right after the last atlas upload that placed the cast, and whether
/// nothing wrote the band between it and the upload under way.
#[cfg(feature = "vramhash")]
static mut CAST_EPOCH: (u32, bool) = (u32::MAX, false);

/// `vramhash` (test-only): hash the Forest cast's textures as VRAM holds them (the Kokiri boy and girl, Saria, Fado, Mido and the
/// chest: each valid slot's texels through its CLUT) into [`OOT_CAST_VRAM`]. Called after every actor atlas upload and room upload.
#[cfg(feature = "vramhash")]
pub fn cast_hash() {
    static mut ROW: [u16; 256] = [0; 256];
    static mut CLUT: [u16; 256] = [0; 256];
    let fnv = |mut h: u32, w: u32| {
        for k in 0..4 {
            h = (h ^ ((w >> (8 * k)) & 0xFF)).wrapping_mul(0x0100_0193);
        }
        h
    };
    crate::gpu_draw_sync();
    // SAFETY: single-threaded; the scratch rows are this function's own, the tables are read only here.
    let (row, clut) = unsafe { (&mut *core::ptr::addr_of_mut!(ROW), &mut *core::ptr::addr_of_mut!(CLUT)) };
    let (mut content, mut meta) = (0x811C_9DC5u32, 0x811C_9DC5u32);
    let sets: [&[TexSlot]; 6] = [kokiri_boy_slots(), kokiri_girl_slots(), saria_slots(), fado_slots(), mido_slots(), chest_slots()];
    for slots in sets {
        for (i, s) in slots.iter().enumerate() {
            meta = fnv(meta, i as u32 | (u32::from(s.valid) << 16));
            if !s.valid {
                continue;
            }
            let p = s.packet;
            let tpage = p.tpage_high_word >> 16;
            let cw = p.clut_high_word >> 16;
            let win = p.tex_window_word;
            let size = |mask: u32| if mask == 0 { 256 } else { 256 - mask * 8 };
            let (w, h) = (size(win & 0x1F), size((win >> 5) & 0x1F));
            let depth = (tpage >> 7) & 3;
            let tpp = match depth { 0 => 4, 1 => 2, _ => 1 };
            let (page_x, page_y) = ((tpage & 0xF) * 64, ((tpage >> 4) & 1) * 256);
            let (cx, cy) = ((cw & 0x3F) * 16, (cw >> 6) & 0x1FF);
            meta = fnv(meta, w | (h << 16) | tpage << 8);
            meta = fnv(meta, cw | u32::from(s.u_off) << 16 | u32::from(s.v_off) << 24);
            if depth > 1 || w > 256 {
                continue;
            }
            let clut_len: u32 = if depth == 0 { 16 } else { 256 };
            read_rect(cx, cy, clut_len, 1, &mut clut[..]);
            let x0 = page_x + u32::from(s.u_off) / tpp;
            for y in 0..h {
                read_rect(x0, page_y + u32::from(s.v_off) + y, w / tpp, 1, &mut row[..]);
                for t in 0..w {
                    let half = row[(t / tpp) as usize];
                    let idx = if tpp == 4 { (half >> (4 * (t % 4))) & 0xF } else { (half >> (8 * (t % 2))) & 0xFF };
                    content = fnv(content, u32::from(clut[usize::from(idx).min(clut.len() - 1)]));
                }
            }
        }
    }
    // SAFETY: single-threaded telemetry.
    unsafe {
        OOT_CAST_VRAM[3] += 1;
        OOT_CAST_VRAM[4] = content;
        OOT_CAST_VRAM[5] = meta;
    }
}

/// A room kit's chest, reward and models placed again into `bands` (free play's hand, below). OPEN (merge): oot-gold's kit load gives
/// the chest skeleton's texel tail back after its upload, so this replay is only exact where no kit is live.
#[inline(always)]
unsafe fn room_chest_into(chest: &Skm, reward: Option<&Prm>, models: &[Option<&[u8]>], bands: &mut Bands) {
    let swap = SWAP;
    upload_skm_into_slots("chest", chest, &mut CHEST_TEX_SLOTS, 256, bands);
    SWAP = swap;
    if let Some(prm) = reward {
        upload_prm_into_slots("reward", prm, model_slots_mut(ACTOR_MODEL_REWARD), 256, bands);
    }
    // The room's models the kit carries after the reward (room 2's), after the chest's textures.
    upload_models(models, false, bands);
}

/// Free play's hand holding the ocarina (`scene_actors::ocarina`, drawn by the farewell's hand draw): its two textures in the reward's
/// slots (drawn only while an item is got), after everything the room uploaded, in place until the next upload (nothing else is uploaded
/// while the ocarina plays). [`ocarina_restore`] puts a room kit's reward back. In the Ocarina image.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn upload_ocarina_hand(objects: &crate::gameplay_objects::Models, hand: &Prm) {
    unsafe {
        let Some(mut bands) = TAIL_BANDS else { return };
        // The room kit's chest, reward and models are placed again (the same textures to the same places), so the hand lands after them
        // with no second copy of the bands kept resident.
        if let Some(chest) = objects.chest_skm.as_ref() {
            room_chest_into(chest, objects.reward.as_ref(), objects.room_models_after_reward(), &mut bands);
        }
        let swap = SWAP;
        upload_prm_into_slots("ocarina", hand, model_slots_mut(ACTOR_MODEL_REWARD), 256, &mut bands);
        SWAP = swap;
    }
}

/// The room kit's reward slots back after free play ([`upload_ocarina_hand`] took them). In the Ocarina image.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_ocarina.text")]
pub fn ocarina_restore(objects: &crate::gameplay_objects::Models) {
    unsafe {
        if let (Some(mut bands), Some(chest)) = (TAIL_BANDS, objects.chest_skm.as_ref()) {
            room_chest_into(chest, objects.reward.as_ref(), objects.room_models_after_reward(), &mut bands);
        }
    }
}
/// A room kit's uploads (`gameplay_objects::Models::room_kit_load`): after the atlas the scene already uploaded (so nothing else moves),
/// in the order the kit's reads bring the textures, each one placed where the one before left off: the chest skeleton and the reward,
/// the room's models, then the gold. Lives on the kit load's stack for the load. Nothing without the scene's atlas.
pub struct KitBands(Option<Bands>);
impl KitBands {
    #[inline(always)]
    pub fn new() -> Self {
        // SAFETY: single-threaded.
        Self(unsafe { TAIL_BANDS })
    }
    #[inline(always)]
    fn run(&mut self, upload: impl FnOnce(&mut Bands)) {
        if let Some(bands) = self.0.as_mut() {
            // SAFETY: single-threaded; the uploads leave the cast's blink capture as it was.
            unsafe {
                let swap = SWAP;
                upload(bands);
                SWAP = swap;
            }
        }
    }
    /// A room bundle's models (`upload_models`). Inlined: its caller is in the Prologue image.
    #[inline(always)]
    pub fn models(&mut self, models: &[Option<&[u8]>]) {
        self.run(|bands| upload_models(models, false, bands));
    }
    /// One read's textures, in the Door image once for every kit read (`gameplay_objects::Models::room_kit_reads`): the skeleton `skm`
    /// (if it is one), its pixels in the texel tail `texels` (`skeleton::TexDesc::tail_offset`, bound for this upload only), then the
    /// model `prm` (if it is one), each into its slot sets of `slots`, then, given `models`, the room's models (`upload_models`).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn read(&mut self, skm: &[u8], texels: &'static [u8], prm: &[u8], slots: Slots, models: Option<&[Option<&[u8]>]>) {
        self.run(|bands| {
            let (skm_slots, prm_slots) = slots.get();
            if let Some(skm) = Skm::new(skm) {
                bind_texel_tail(texels, 0, 0);
                upload_skm_into_slots("kit", &skm, skm_slots, 256, bands);
                bind_texel_tail(&[], 0, 0);
            }
            if let Some(prm) = Prm::new(prm) {
                upload_prm_into_slots("kit", &prm, prm_slots, 256, bands);
            }
            if let Some(models) = models {
                upload_models(models, true, bands);
            }
        });
    }
}
/// The slot sets a kit read fills ([`KitBands::read`]): its skeleton's, then its model's. Named rather than borrowed so the callers
/// need no `unsafe`.
#[derive(Clone, Copy)]
pub enum Slots {
    /// The chest skeleton's, then the kit reward's (`ACTOR_MODEL_REWARD`).
    Chest,
    /// Room model slot set `k` (a model only).
    Room(usize),
    /// The gold set's (`chest_site::GOLD_SLOTS`): its limbs' six textures, then its token's three.
    Gold,
}
impl Slots {
    #[inline(always)]
    fn get(self) -> (&'static mut [TexSlot], &'static mut [TexSlot]) {
        // SAFETY: single-threaded; one borrow at a time, by the upload that fills it; the draws read the statics after it.
        unsafe {
            match self {
                Slots::Chest => (&mut *core::ptr::addr_of_mut!(CHEST_TEX_SLOTS), model_slots_mut(ACTOR_MODEL_REWARD)),
                Slots::Room(k) => (&mut [], &mut (*core::ptr::addr_of_mut!(ROOM_MODEL_SLOTS))[k]),
                Slots::Gold => gold_set().split_at_mut(6),
            }
        }
    }
}
/// The gold set's slot set (`chest_site::GOLD_SLOTS`).
#[inline(always)]
fn gold_set() -> &'static mut [TexSlot; ROOM_MODEL_TEX] {
    // SAFETY: single-threaded; one borrow at a time, by the upload that fills it.
    unsafe { &mut (*core::ptr::addr_of_mut!(ROOM_MODEL_SLOTS))[crate::chest_site::GOLD_SLOTS] }
}

/// Texture 0 of each eye cook into slot k of the eye's set (out of line: the scene load is the deepest stack path). Nothing without the cooks.
#[inline(never)]
#[optimize(size)]
fn upload_eye(base_y: u16, bands: &mut Bands) {
    for k in 0..3 {
        // SAFETY: single-threaded; the cooks are kit chunks bound for the kit's lifetime.
        let slots = unsafe { &mut *core::ptr::addr_of_mut!(EYE_SLOTS) };
        match Prm::new(unsafe { EYE_COOKS[k] }) {
            Some(prm) => upload_prm_into_slots("eye", &prm, &mut slots[k..k + 1], base_y, bands),
            None => clear_slots(&mut slots[k..k + 1]),
        }
    }
}

/// A room bundle's models (`chest_site::room_models`): four slot sets at most (room 7: its wall and its eggs' three), nine textures each,
/// uploaded after the atlas like the chest's.
pub const ROOM_MODELS: usize = 4;
const ROOM_MODEL_TEX: usize = 9;
static mut ROOM_MODEL_SLOTS: [[TexSlot; ROOM_MODEL_TEX]; ROOM_MODELS] = [[EMPTY_SLOT; ROOM_MODEL_TEX]; ROOM_MODELS];
#[inline(always)] // its caller is in the Prologue image
pub fn upload_room_models(models: &[Option<&[u8]>]) {
    KitBands::new().models(models);
}
/// The models in slot sets `0..`, every other set cleared. With `skeletons`, a skeleton among them fills its set too (room 7's larva,
/// between the room's own models and the egg's and the fragment's: `chest_site::eggs_slots`).
#[inline(always)]
fn upload_models(models: &[Option<&[u8]>], skeletons: bool, bands: &mut Bands) {
    // SAFETY: single-threaded; the slots are statics the draws read after the upload.
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(ROOM_MODEL_SLOTS) };
    for (k, set) in slots.iter_mut().enumerate() {
        let model = models.get(k).copied().flatten();
        if let Some(prm) = model.and_then(Prm::new) {
            upload_prm_into_slots("room-model", &prm, set, 256, bands);
        } else if let Some(skm) = model.filter(|_| skeletons).and_then(Skm::new) {
            upload_skm_into_slots("room-model", &skm, set, 256, bands);
        } else {
            clear_slots(set);
        }
    }
}
/// The creation story's models (`story.rs`). In the cutscene map (`own_band`) the vision's (layer 5): the cutscene map's room has no textures, so the room band
/// takes Ganondorf's horse (the nightmare's table: the nightmare is long over) and the vision's models (the room model sets, `models`);
/// Ganondorf goes after the actor atlas, as a room kit's chest (every skeleton's textures go to the actor band). Uploaded as the part
/// starts; inlined into the Story image, its one caller. The other parts' models take the horse's set (a model of the part's) and the
/// room model sets, without a rider. In Gerudo Valley and Death Mountain Trail the room band holds the room's textures: the same sets
/// go after the actor atlas (as the rider; those scenes have no room kit).
#[inline(always)]
pub fn upload_story(horse: &Prm, rider: Option<&Skm>, models: &[Option<&[u8]>], own_band: bool, lights: [Option<&[u8]>; 2]) {
    // SAFETY: single-threaded; the slots are statics the draws read after the upload.
    unsafe {
        let Some(mut tail) = TAIL_BANDS else { return };
        if let Some(rider) = rider {
            upload_skm_into_slots("ganondorf", rider, &mut *core::ptr::addr_of_mut!(GANON_RIDER_TEX_SLOTS), 256, &mut tail);
        }
        let mut fresh = Bands::new(CLUT_BASE_Y);
        let (bands, base) = if own_band { (&mut fresh, 0) } else { (&mut tail, 256) };
        upload_prm_into_slots("story", horse, &mut *core::ptr::addr_of_mut!(GANON_HORSE_TEX_SLOTS), base, bands);
        // The horseback vision never shares this layer. Reuse its
        // rider slots for the light ring and the three crystal rays.
        if rider.is_none() {
            let slots = &mut *core::ptr::addr_of_mut!(GANON_RIDER_TEX_SLOTS);
            for (model, set) in lights.into_iter().zip(slots.chunks_exact_mut(STORY_LIGHT_TEX)) {
                if let Some(prm) = model.and_then(Prm::new) {
                    upload_prm_into_slots("story", &prm, set, base, bands);
                }
            }
        }
        for (k, set) in (*core::ptr::addr_of_mut!(ROOM_MODEL_SLOTS)).iter_mut().enumerate() {
            match models.get(k).copied().flatten().and_then(Prm::new) {
                Some(prm) => upload_prm_into_slots("story", &prm, set, base, bands),
                None => clear_slots(set),
            }
        }
    }
}
pub fn room_model_slots(k: usize) -> &'static [TexSlot] { unsafe { (*core::ptr::addr_of!(ROOM_MODEL_SLOTS)).get(k).map_or(&[], |s| &s[..]) } }
#[inline(always)] // as upload_room_models
pub fn clear_room_models() { unsafe { for set in (*core::ptr::addr_of_mut!(ROOM_MODEL_SLOTS)).iter_mut() { clear_slots(set); } } }

/// The room kit's textures are gone with it.
pub fn clear_room_chest() {
    unsafe { clear_slots(&mut CHEST_TEX_SLOTS); clear_slots(model_slots_mut(ACTOR_MODEL_REWARD)); }
}

pub fn mido_slots() -> &'static [TexSlot] { unsafe { &MIDO_TEX_SLOTS } }


/// Shop shelf3textures and Shield5textures use separate existing static
/// slots. Both are absent from the forest atlas and reconstructed on entry.
/// The shop's actors: Link, the keeper (in Mido's sets), the girl at the door (En_Ko type 10, the Kokiri girl's sets) and the blue rupee
/// of the hidden En_Wonder_Item (its own set), the shield and shelves, and the goods in sets the shop has no other use for.
pub fn upload_shop_selection_actors(
    link: &Skm,
    keeper: &Skm,
    girl: Option<&Skm>,
    rupee_blue: Option<&Prm>,
    item: Option<&Prm>,
    shelves: Option<&Prm>,
) {
    let mut models = [None; NUM_ACTOR_MODELS]; // The shelf's other goods (shop_assets.rs) take sets the shop has no other use for.
    models[ACTOR_MODEL_KOKIRI_SWORD_GET] = item; let goods = unsafe { &*core::ptr::addr_of!(crate::shop_assets::GOODS) };
    models[ACTOR_MODEL_RUPEE_RED] = shelves; for (set, model) in crate::shop_assets::SETS.iter().zip(goods) { models[*set] = model.as_ref(); }
    models[ACTOR_MODEL_RUPEE_BLUE] = rupee_blue;
    upload_gameplay_actors(link, None, girl, Some(keeper), None, &models, None);
}
pub fn mido_swap_texture(skm: &Skm, state: usize) {
    unsafe { swap_eye(skm, state, MIDO_SWAP, &mut *core::ptr::addr_of_mut!(MIDO_UPLOADED_EYE)) }
}

/// Fado's head textures.
pub fn fado_slots() -> &'static [TexSlot] {
    unsafe { &*core::ptr::addr_of!(FADO_TEX_SLOTS) }
}

/// Fado's eyes (`sFaEyes`: open, half, closed), `state` as [`girl_eye`].
pub fn fado_eye(skm: &Skm, state: usize) {
    unsafe { swap_eye(skm, state, FADO_SWAP, &mut *core::ptr::addr_of_mut!(FADO_UPLOADED_EYE)) }
}

/// The Kokiri girl's eyes (open, half, closed): one texture for every girl drawn in a frame.
pub fn girl_swap_texture(skm: &Skm, state: usize) {
    unsafe { swap_eye(skm, state, GIRL_SWAP, &mut *core::ptr::addr_of_mut!(GIRL_UPLOADED_EYE)) }
}

/// A Kokiri girl's eyes for the draw that follows: `state` 0 open, 1 half, 2 closed (`EnKo_Blink`). Points her eye texture at that
/// state's own rect, so the next girl drawn in the frame can show another; rewrites the shared rect when they have none.
pub fn girl_eye(skm: &Skm, state: usize) {
    unsafe {
        if GIRL_EYE_TEX != 0 && state < 3 {
            KOKIRI_GIRL_TEX_SLOTS[GIRL_EYE_TEX] = GIRL_EYES[state];
        } else {
            girl_swap_texture(skm, state);
        }
    }
}

/// Upload eye texture `state` of `skm` into `slot` unless it is the one already there.
fn swap_eye(skm: &Skm, state: usize, slot: SwapSlot, uploaded: &mut Option<usize>) {
    if *uploaded == Some(state) || !slot.valid {
        return;
    }
    if state != 0 && skm.swap_alt(state - 1).is_none() {
        return;
    }
    skm_swap_texture_at(skm, state, slot);
    *uploaded = Some(state);
}


/// The texture slots of actor-model set `i` (`ACTOR_MODEL_REWARD` has its own, longer table).
///
/// # Safety
/// Single-threaded; the caller owns the slots for as long as it holds the slice.
unsafe fn model_slots_mut(i: usize) -> &'static mut [TexSlot] {
    if i >= ACTOR_MODEL_REWARD { &mut *core::ptr::addr_of_mut!(REWARD_SLOTS) } else { &mut (*core::ptr::addr_of_mut!(ACTOR_MODEL_SLOTS))[i] }
}

/// A get-item model that rides in a room model slot set (`ACTOR_MODEL_ROOM + k` is `room_model_slots(k)`): a kit's second reward, the small
/// chest's heart (`gameplay_objects::Models::kit_heart`).
pub const ACTOR_MODEL_ROOM: usize = NUM_ACTOR_MODELS;
/// A get-item model drawn with the placed recovery heart's textures ([`heart_get_slots`]): a Kokiri house chest's heart
/// (`gameplay_objects::Models::reward_model`), whose model is the house kit's placed heart.
pub const ACTOR_MODEL_HEART_GET: usize = ACTOR_MODEL_ROOM + ROOM_MODELS;
pub const ACTOR_MODEL_SEED_GET: usize = ACTOR_MODEL_HEART_GET + 1;
/// Resolved texture table of one static actor model (see `ACTOR_MODEL_*`).
pub fn actor_model_slots(i: usize) -> &'static [TexSlot] {
    if i == ACTOR_MODEL_SEED_GET { return unsafe { &model_slots_mut(ACTOR_MODEL_NUT_DROP)[3..] }; }
    if i == ACTOR_MODEL_HEART_GET { return heart_get_slots(); }
    if i >= ACTOR_MODEL_ROOM { return room_model_slots(i - ACTOR_MODEL_ROOM); }
    unsafe { model_slots_mut(i) }
}

/// Parse + upload every `.psxt` texture in `prm` to VRAM and fill the table
/// (base textures and their mip levels; the mip links come from the PRM).
#[inline(never)]
pub fn upload(prm: &Prm) {
    // A member of the bound room set: its table back (its textures uploaded first when they are not in VRAM).
    if room_set_upload(prm) {
        return;
    }
    vram_map::new_scene();
    // A streamed room's textures went to VRAM as its chunk was read (`RoomTextures`); its view holds no texture data.
    if prm.textures_streamed() {
        return;
    }
    let mut bands = Bands::new(CLUT_BASE_Y);
    unsafe {
        upload_prm_into_slots("room", prm, &mut TEX_SLOTS, 0, &mut bands);
    }
    #[cfg(feature = "vramhash")]
    room_hash();
    // Telemetry: how many of the room's textures found a place in the band
    // (the baked static actors add theirs to the room's).
    #[cfg(feature = "emulator-telemetry")]
    {
        let n = (prm.num_textures as usize).min(MAX_TEX);
        let valid = unsafe { (&*core::ptr::addr_of!(TEX_SLOTS)).iter().take(n).filter(|s| s.valid).count() };
        crate::telemetry::dprint("ROOMTEX valid=");
        crate::telemetry::dprint(crate::font::dec_i32(valid as i32).as_str());
        crate::telemetry::dprint(" of=");
        crate::telemetry::dprint(crate::font::dec_i32(n as i32).as_str());
        crate::telemetry::dprint("\n");
    }
}

/// `vramhash` (test-only): what the room upload left, as five words. 0: the room's textures as drawn, wherever they sit in VRAM
/// (each valid slot's texels read back through its own CLUT, then its haze levels); 1: each slot's metadata (valid, window size, mip
/// links, fog factors); 2: the room 4-bit band as raw VRAM; 3: the slot table as raw bytes (2 and 3 move with placement); 4: the
/// number of room uploads so far.
#[cfg(feature = "vramhash")]
#[no_mangle]
pub static mut OOT_ROOM_VRAM_HASH: [u32; 5] = [0; 5];

/// `vramhash`: read the VRAM rectangle `(x, y, w, h)` back (`w * h` halfwords) into `out`.
#[cfg(feature = "vramhash")]
fn read_rect(x: u32, y: u32, w: u32, h: u32, out: &mut [u16]) {
    use psx_io::gpu::{read_data, status, write_command};
    write_command(0x0100_0000);
    write_command(0xC000_0000);
    write_command(x | (y << 16));
    write_command(w | (h << 16));
    let mut spins = 0u32;
    while status().bits() & (1 << 27) == 0 && spins < 1_000_000 {
        spins += 1;
    }
    let n = (w * h) as usize;
    let mut i = 0;
    while i < n.div_ceil(2) * 2 {
        let word = read_data();
        for half in [word as u16, (word >> 16) as u16] {
            if i < n && i < out.len() {
                out[i] = half;
            }
            i += 1;
        }
    }
}

/// `vramhash`: fill [`OOT_ROOM_VRAM_HASH`] from what the room upload just left in VRAM.
#[cfg(feature = "vramhash")]
#[inline(never)]
pub fn room_hash() {
    static mut ROW: [u16; 1024] = [0; 1024];
    static mut CLUT: [u16; 320] = [0; 320];
    let fnv = |mut h: u32, w: u32| {
        for k in 0..4 {
            h = (h ^ ((w >> (8 * k)) & 0xFF)).wrapping_mul(0x0100_0193);
        }
        h
    };
    crate::gpu_draw_sync();
    // SAFETY: single-threaded; the scratch rows are this function's own, the table is read only here.
    let (row, clut, slots) = unsafe {
        (&mut *core::ptr::addr_of_mut!(ROW), &mut *core::ptr::addr_of_mut!(CLUT), &*core::ptr::addr_of!(TEX_SLOTS))
    };
    let (mut content, mut meta) = (0x811C_9DC5u32, 0x811C_9DC5u32);
    for (i, s) in slots.iter().enumerate() {
        meta = fnv(meta, i as u32 | (u32::from(s.valid) << 16));
        if !s.valid {
            continue;
        }
        let p = s.packet;
        let tpage = p.tpage_high_word >> 16;
        let cw = p.clut_high_word >> 16;
        let win = p.tex_window_word;
        let size = |mask: u32| if mask == 0 { 256 } else { 256 - mask * 8 };
        let (w, h) = (size(win & 0x1F), size((win >> 5) & 0x1F));
        let depth = (tpage >> 7) & 3;
        let tpp = match depth { 0 => 4, 1 => 2, _ => 1 };
        let (page_x, page_y) = ((tpage & 0xF) * 64, ((tpage >> 4) & 1) * 256);
        let (cx, cy) = ((cw & 0x3F) * 16, (cw >> 6) & 0x1FF);
        let haze = s.fog_inv[0] & HAZE_CLUTS != 0;
        meta = fnv(meta, w | (h << 16));
        meta = fnv(meta, u32::from(s.mip[0]) | u32::from(s.mip[1]) << 8 | u32::from(s.mip[2]) << 16);
        meta = fnv(meta, u32::from(s.fog_inv[0]) | u32::from(s.fog_inv[1]) << 16);
        meta = fnv(meta, u32::from(s.fog_inv[2]));
        if depth > 1 {
            continue;
        }
        let clut_len: u32 = if haze { 80 } else if depth == 0 { 16 } else { 256 };
        read_rect(cx, cy, clut_len, 1, &mut clut[..]);
        let x0 = page_x + u32::from(s.u_off) / tpp;
        for y in 0..h {
            read_rect(x0, page_y + u32::from(s.v_off) + y, w / tpp, 1, &mut row[..]);
            for t in 0..w {
                let half = row[(t / tpp) as usize];
                let idx = if tpp == 4 { (half >> (4 * (t % 4))) & 0xF } else { (half >> (8 * (t % 2))) & 0xFF };
                content = fnv(content, u32::from(clut[usize::from(idx).min(clut.len() - 1)]));
            }
        }
        if haze {
            for &e in &clut[16..80] {
                content = fnv(content, u32::from(e));
            }
        }
    }
    let mut band = 0x811C_9DC5u32;
    for y in 0..256 {
        read_rect(320, y, 320, 1, &mut row[..]);
        for &v in &row[..320] {
            band = fnv(band, u32::from(v));
        }
    }
    let mut table = 0x811C_9DC5u32;
    // SAFETY: the table is plain data (no padding in `TexSlot`).
    let bytes = unsafe { core::slice::from_raw_parts(slots.as_ptr().cast::<u8>(), core::mem::size_of::<[TexSlot; MAX_TEX]>()) };
    for &b in bytes {
        table = (table ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    // SAFETY: single-threaded.
    unsafe {
        OOT_ROOM_VRAM_HASH[0] = content;
        OOT_ROOM_VRAM_HASH[1] = meta;
        OOT_ROOM_VRAM_HASH[2] = band;
        OOT_ROOM_VRAM_HASH[3] = table;
        OOT_ROOM_VRAM_HASH[4] += 1;
    }
}

/// Upload BOTH title actors -- Epona (PRM hide/mane/saddle) and her rider Link
/// (SKM) -- into the actor VRAM band (Y=256+, X pages shared with the field at
/// Y=0..255), through ONE atlas so they can't collide. Fills `EPONA_TEX_SLOTS`
/// and `SKM_TEX_SLOTS` (the title's adult Link reuses the gameplay SKM table; the
/// two phases never overlap). After the extractor's colour-crush every actor
/// texture is 4-bit, so they upload at native 4-bit (half the VRAM, and their
/// 16-entry CLUTs are 1 row-slot each -- which is what frees room for the rider).
pub fn upload_title_actors(epona: &Prm, link: &Skm) {
    vram_map::mark_restored(vram_map::ACT_BITS);
    const ACTOR_BASE_Y: u16 = 256;
    let mut bands = Bands::new(488);
    // The title logo (title.rs) lives in the actor band at X320..447 -- the first
    // TWO 4-bit pages -- so reserve them; the actors pack into the pages past it.
    let _ = bands.a4[0].reserve_empty_page();
    let _ = bands.a4[1].reserve_empty_page();
    // Actor CLUTs sit past the logo's (it uses one row per tile from 480); the
    // room band starts at 496.
    unsafe {
        upload_prm_into_slots("epona", epona, &mut EPONA_TEX_SLOTS, ACTOR_BASE_Y, &mut bands);
        upload_skm_into_slots("title-link", link, &mut SKM_TEX_SLOTS, ACTOR_BASE_Y, &mut bands);
    }
}

/// Epona's resolved texture table (valid after [`upload_title_actors`]).
pub fn epona_slots() -> &'static [TexSlot] {
    unsafe { &EPONA_TEX_SLOTS }
}

/// Upload the Hyrule Field nightmare actor bundle: Zelda's horse, Ganondorf's
/// horse, Zelda, Impa and Ganondorf. The field room keeps the normal room
/// texture band (Y=0), while these actors live in the separate actor band
/// (Y=256) and therefore render textured over the field.
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_nightmare.text")] // the Nightmare image's root is its one caller
pub fn upload_nightmare_actors(
    zelda_horse: &Prm,
    ganon_horse: &Prm,
    zelda: &Skm,
    impa: &Skm,
    ganon: &Skm,
    drawbridge: Option<&Prm>,
    link: Option<&Skm>,
) {
    vram_map::mark_restored(vram_map::ACT_BITS);
    const ACTOR_BASE_Y: u16 = 256;
    const ACTOR_CLUT_BASE_Y: u16 = 480;
    let mut bands = Bands::new(ACTOR_CLUT_BASE_Y);
    unsafe {
        upload_prm_into_slots("zelda-horse", zelda_horse, &mut (*nightmare_slots()).horse, ACTOR_BASE_Y, &mut bands);
        upload_prm_into_slots("ganon-horse", ganon_horse, &mut GANON_HORSE_TEX_SLOTS, ACTOR_BASE_Y, &mut bands);
        ZELDA_FACE = upload_face_actor_at("zelda", zelda, &mut (*nightmare_slots()).zelda, ACTOR_BASE_Y, &mut bands);
        upload_skm_into_slots("impa", impa, &mut (*nightmare_slots()).impa, ACTOR_BASE_Y, &mut bands);
        upload_skm_into_slots("ganondorf", ganon, &mut GANON_RIDER_TEX_SLOTS, ACTOR_BASE_Y, &mut bands);
        DRAWBRIDGE_PRM = drawbridge.map(|c| core::mem::transmute::<&Prm, &'static Prm<'static>>(c));
        if let Some(c) = drawbridge { upload_prm_into_slots("drawbridge", c, &mut (*nightmare_slots()).drawbridge, ACTOR_BASE_Y, &mut bands); }
        // Child Link stands in the nightmare too (player cue stream); his textures share the band.
        match link {
            Some(link) => upload_skm_into_slots("link", link, &mut SKM_TEX_SLOTS, ACTOR_BASE_Y, &mut bands),
            None => clear_slots(&mut SKM_TEX_SLOTS),
        }
    }
}

pub fn zelda_horse_slots() -> &'static [TexSlot] {
    unsafe { &(*nightmare_slots()).horse }
}

/// The drawbridge model (its chain, then the bridge) and its textures, while the nightmare has them loaded.
pub fn drawbridge() -> Option<(&'static Prm<'static>, &'static [TexSlot])> {
    unsafe { DRAWBRIDGE_PRM.map(|p| (p, &(*nightmare_slots()).drawbridge as &[TexSlot])) }
}

/// The nightmare's lightning bolt: the texture after the drawbridge file's own three, before their mip levels (`--append-lightning`).
#[inline(always)]
pub fn lightning() -> Option<&'static TexSlot> {
    drawbridge().map(|(_, slots)| &slots[3]).filter(|slot| slot.valid)
}

pub fn ganon_horse_slots() -> &'static [TexSlot] {
    unsafe { &GANON_HORSE_TEX_SLOTS }
}

pub fn zelda_rider_slots() -> &'static [TexSlot] {
    unsafe { &(*nightmare_slots()).zelda }
}

pub fn impa_rider_slots() -> &'static [TexSlot] {
    unsafe { &(*nightmare_slots()).impa }
}

pub fn ganon_rider_slots() -> &'static [TexSlot] {
    unsafe { &GANON_RIDER_TEX_SLOTS }
}

/// Capture builds (`jitlog`, `emulator-telemetry`): one `TEXV` line per uploaded texture table,
/// `valid` of `of` textures found a VRAM place. A texture that does not (a window the GPU cannot
/// tile, a full band or CLUT row) draws as a flat colour, so the New Game gate fails on any
/// `valid < of`.
#[cfg(any(feature = "jitlog", feature = "emulator-telemetry"))]
fn report(label: &str, slots: &[TexSlot], total: usize) {
    let valid = slots.iter().filter(|s| s.valid).count();
    crate::telemetry::dprint("TEXV ");
    crate::telemetry::dprint(label);
    crate::telemetry::dprint(" valid=");
    crate::telemetry::dprint(crate::font::dec_i32(valid as i32).as_str());
    crate::telemetry::dprint(" of=");
    crate::telemetry::dprint(crate::font::dec_i32(total as i32).as_str());
    crate::telemetry::dprint("\n");
}
#[cfg(not(any(feature = "jitlog", feature = "emulator-telemetry")))]
#[inline(always)]
fn report(_label: &str, _slots: &[TexSlot], _total: usize) {}

/// The texture `i` of table `label` that found no place: its size and depth say why.
#[cfg(any(feature = "jitlog", feature = "emulator-telemetry"))]
fn report_fail(label: &str, i: usize, w: u16, h: u16, four_bit: bool) {
    let d = |v: i32| crate::font::dec_i32(v);
    crate::telemetry::dprint("TEXF ");
    crate::telemetry::dprint(label);
    crate::telemetry::dprint(" tex=");
    crate::telemetry::dprint(d(i as i32).as_str());
    crate::telemetry::dprint(" ");
    crate::telemetry::dprint(d(w as i32).as_str());
    crate::telemetry::dprint("x");
    crate::telemetry::dprint(d(h as i32).as_str());
    crate::telemetry::dprint(if four_bit { " 4bit\n" } else { " 8bit\n" });
}
#[cfg(not(any(feature = "jitlog", feature = "emulator-telemetry")))]
#[inline(always)]
fn report_fail(_label: &str, _i: usize, _w: u16, _h: u16, _four_bit: bool) {}

fn clear_slots(slots: &mut [TexSlot]) {
    crate::texanim::forget(slots.as_ptr());
    for slot in slots {
        *slot = EMPTY_SLOT;
    }
}

#[inline(never)]
#[optimize(size)]
fn upload_prm_into_slots(label: &str, prm: &Prm, slots: &mut [TexSlot], base_y: u16, bands: &mut Bands) {
    clear_slots(slots);
    let n = (prm.num_textures as usize).min(slots.len());
    for i in 0..n {
        if let Some(blob) = prm.texture_blob(i) {
            upload_blob(label, blob, i, slots, base_y, bands);
        }
    }
    link_mips(label, prm, slots);
}

/// Texture `i` of a PRM's table (its `.psxt` blob) into `slots[i]`, in the bands' next free place. Inlined: one copy in
/// [`upload_prm_into_slots`] and one in each image that streams a room (`room_stream`), none of them a resident call.
#[inline(always)]
fn upload_blob(label: &str, blob: &[u8], i: usize, slots: &mut [TexSlot], base_y: u16, bands: &mut Bands) {
    let blob = if blob.first() == Some(&b'D') { crate::minimap::room_texture(blob) } else { blob };
    let Ok(tex) = Texture::from_bytes(blob) else {
        return;
    };
    if let Some(slot) = upload_one(&tex, base_y, bands) {
        slots[i] = slot;
    } else {
        report_fail(label, i, tex.width(), tex.height(), matches!(tex.depth(), Depth::Bit4));
    }
}

/// Link each base slot to its uploaded mip levels (PRM v4), once every texture of `prm`'s table is in `slots` (inlined as
/// [`upload_blob`] is).
#[inline(always)]
fn link_mips(label: &str, prm: &Prm, slots: &mut [TexSlot]) {
    let n = (prm.num_textures as usize).min(slots.len());
    for i in 0..n {
        let m = prm.texture_mips(i);
        for l in 0..3 {
            let id = m[l] as usize;
            if id < n && slots[id].valid {
                slots[i].mip[l] = m[l];
            }
        }
    }
    report(label, slots, prm.num_textures as usize);
    // An actor model's animated composite (the room's own are `texanim::setup`'s).
    if !core::ptr::eq(slots.as_ptr(), unsafe { core::ptr::addr_of!(TEX_SLOTS) }.cast()) {
        crate::texanim::bind_actor(prm, slots);
    }
}

/// A room's textures arriving one at a time, in table order, as its chunk streams from the disc (`room_stream`): the same
/// placements, CLUTs and slots [`upload`] makes from a whole PRM in RAM.
pub struct RoomTextures {
    bands: Bands,
}

impl RoomTextures {
    /// A new room's textures replace the old room's (what [`upload`] does first).
    #[inline(always)]
    pub fn begin() -> Self {
        vram_map::new_scene();
        // SAFETY: single-threaded; no reference to the table outlives this call.
        unsafe { clear_slots(&mut *core::ptr::addr_of_mut!(TEX_SLOTS)) };
        Self { bands: Bands::new(CLUT_BASE_Y) }
    }

    /// Texture `i` of the room's table, whole.
    #[inline(always)]
    pub fn texture(&mut self, i: usize, blob: &[u8]) {
        if i < MAX_TEX {
            // SAFETY: as in `begin`.
            unsafe { upload_blob("room", blob, i, &mut *core::ptr::addr_of_mut!(TEX_SLOTS), 0, &mut self.bands) };
        }
    }

}

/// A scene whose rooms' textures all stay in VRAM at once (`scenes.toml` `vram_rooms`, Kokiri Forest). [`room_set_settle`] uploads
/// every room into the bands where the room before it ended, keeps each room's slot table in the arena, and has the rooms give
/// their texture data back (each keeps its mesh, table and trailers: a view as `room_stream` leaves one). A room change then only
/// puts that room's table back ([`upload`] of a member). The block holding this header and the tables lives in the arena with the
/// scene's bundle and goes when it is released ([`arena_released`]).
#[derive(Clone, Copy)]
struct RoomSet {
    /// The address of each member's bytes (its identity in [`upload`]), 0 past the last member.
    rooms: [usize; 3],
    /// Each member's slot count (its table's length).
    counts: [u16; 3],
    /// Every member's textures are in VRAM. Cleared by any other upload into the room bands or a loan of them (`vram_map`): the
    /// members can then only come back by reading their chunks again (`room_set_intact`).
    live: bool,
}

// The set's block, as tools/arena-pack-check.rs sizes it from these two lines: the header in a fixed `ROOM_SET_HEADER_BYTES`, then
// `TEX_SLOT_BYTES` for each slot of each member.
pub const ROOM_SET_HEADER_BYTES: usize = 20;
pub const TEX_SLOT_BYTES: usize = 28;
/// Words of the set's header (its tables follow).
const SET_HEADER_WORDS: usize = ROOM_SET_HEADER_BYTES / 4;
const _: () = assert!(core::mem::size_of::<RoomSet>() == ROOM_SET_HEADER_BYTES);
const _: () = assert!(core::mem::size_of::<TexSlot>() == TEX_SLOT_BYTES);
const _: () = assert!(core::mem::align_of::<RoomSet>() <= 4);
const _: () = assert!(core::mem::align_of::<TexSlot>() <= 4);

/// The bound set (null: none).
static mut ROOM_SET: *mut RoomSet = core::ptr::null_mut();

/// A room's slot count, from its header (the streamed flag masked off).
#[inline(always)]
fn room_count(room: &[u8]) -> usize {
    room.get(crate::prm::TEXTURE_COUNT_AT..crate::prm::TEXTURE_COUNT_AT + 2)
        .map_or(0, |c| usize::from(u16::from_le_bytes([c[0], c[1]]) & !crate::prm::TEXTURES_STREAMED).min(MAX_TEX))
}

/// Member `k`'s table.
///
/// # Safety
/// `set` is the bound set and `k` one of its members.
#[inline(always)]
unsafe fn member_table(set: *mut RoomSet, k: usize) -> *mut TexSlot {
    let before: usize = (0..k).map(|i| usize::from((*set).counts[i])).sum();
    set.cast::<u32>().add(SET_HEADER_WORDS).cast::<TexSlot>().add(before)
}

/// The lifted instance still references Kokiri room 0's materials. Only the
/// current scene's live first member is eligible for this synchronous draw.
///
/// # Safety
/// The borrower must finish before a room rebind, upload or arena release.
#[inline(always)]
pub(crate) unsafe fn lift_source_slots<'a>(source: &'a Prm<'_>) -> Option<&'a [TexSlot]> {
    // SAFETY: the Lift draw cannot release the arena or rebind the room set.
    // arena_released clears ROOM_SET and room_bands_lost invalidates live.
    unsafe {
        let set = ROOM_SET;
        if set.is_null() || !(*set).live || (*set).rooms[0] != source.bytes().as_ptr() as usize {
            return None;
        }
        let n = usize::from((*set).counts[0]);
        if n != usize::from(source.num_textures & !crate::prm::TEXTURES_STREAMED) { return None; }
        Some(core::slice::from_raw_parts(member_table(set, 0), n))
    }
}

/// The words of the set's block (header and tables).
#[inline(always)]
fn set_words(counts: &[u16; 3]) -> usize {
    SET_HEADER_WORDS + (counts.iter().map(|&c| usize::from(c)).sum::<usize>() * core::mem::size_of::<TexSlot>()).div_ceil(4)
}

/// The arena word index of the bound set's block.
static mut SET_MARK: usize = 0;

/// The arena gave back everything from word `cursor` up (`loader::release`, `reset`): a set whose block was there is gone.
#[inline(always)]
pub fn arena_released(cursor: usize) {
    // SAFETY: single-threaded.
    unsafe {
        if cursor <= SET_MARK {
            ROOM_SET = core::ptr::null_mut();
        }
    }
}

/// The Forest kit's texel tail (`gameplay_objects::Models::load`, `chunk-cp --texel-bundle`): the pixels of the cast's textures that
/// no blink rewrites, cooked out of their skeletons (`skeleton::TexDesc::tail_offset`), and the arena words where it starts and ends.
/// The actor atlas upload reads them, then gives the tail back to the arena when it is still the top ([`upload_gameplay_actors`]);
/// from then on those pixels live in VRAM only, at the rects every later atlas upload of the same kit places them in again.
static mut TEXEL_TAIL: &[u8] = &[];
static mut TEXEL_TAIL_START: usize = 0;
static mut TEXEL_TAIL_END: usize = 0;
/// The arena words `[end, start]` of the texel tail the last actor upload gave back (`[0, 0]`: none since the kit's load).
static mut TEXEL_TAIL_GIVEN_BACK: [usize; 2] = [0; 2];

/// [`TEXEL_TAIL_GIVEN_BACK`]: the kit's clips, which it meant to load at the tail's end, load where the tail started
/// (`gameplay_objects::Models::admit_action_clips`).
pub fn texel_tail_given_back() -> [usize; 2] {
    // SAFETY: single-threaded.
    unsafe { TEXEL_TAIL_GIVEN_BACK }
}

/// Bind the kit's texel tail, which occupies arena words `start..end` (the top of the arena when the kit's load ends); every kit load
/// first binds none (`gameplay_objects::Models::load`), so a binding is always the current kit's.
pub fn bind_texel_tail(tail: &'static [u8], start: usize, end: usize) {
    // SAFETY: single-threaded; the tail lives in the arena until the actor upload gives it back or the kit leaves.
    unsafe { (TEXEL_TAIL, TEXEL_TAIL_START, TEXEL_TAIL_END, TEXEL_TAIL_GIVEN_BACK) = (tail, start, end, [0; 2]) };
}

/// Put member `k`'s table back as the room's (what [`upload`] leaves after a fresh upload: the rest of the table empty).
///
/// # Safety
/// `set` is the bound set and `k` one of its members.
#[inline(always)]
unsafe fn room_set_restore(set: *mut RoomSet, k: usize) {
    let slots = &mut *core::ptr::addr_of_mut!(TEX_SLOTS);
    clear_slots(slots);
    core::ptr::copy_nonoverlapping(member_table(set, k), slots.as_mut_ptr(), usize::from((*set).counts[k]));
}

/// Something drew over the room bands (`vram_map`: a loan, an interior's depth proxy, the cached frame of a scene change or game
/// over): the bound set has none of its rooms in VRAM any more.
#[inline(always)]
pub fn room_bands_lost() {
    // SAFETY: single-threaded; a bound set's block is live (`arena_released`).
    unsafe {
        if !ROOM_SET.is_null() {
            (*ROOM_SET).live = false;
        }
    }
}

/// [`upload`] of a room: true when `prm` is a member of a live set (its table is now the room's). Any other room's upload writes
/// over the members' textures.
#[inline(never)]
#[optimize(size)]
fn room_set_upload(prm: &Prm) -> bool {
    // SAFETY: single-threaded; a bound set's block is live (`arena_released`).
    unsafe {
        let set = ROOM_SET;
        if set.is_null() {
            return false;
        }
        let at = prm.bytes().as_ptr() as usize;
        let member = (*set).rooms.iter().position(|&r| r == at);
        let Some(k) = member.filter(|_| (*set).live) else {
            (*set).live = false;
            return false;
        };
        vram_map::new_scene();
        room_set_restore(set, k);
    }
    #[cfg(feature = "vramhash")]
    room_hash();
    true
}

/// Whether every member of the bound set can still be drawn without a read (true with no set bound). A scene change that keeps
/// the bundle needs this (`scene_change`).
#[inline(always)]
pub fn room_set_intact() -> bool {
    // SAFETY: as in `room_set_upload`.
    unsafe { ROOM_SET.is_null() || (*ROOM_SET).live }
}

/// Bind `rooms` (the scene's rooms, whole, one after another in the arena) as the scene's set: every room's textures go into VRAM
/// one after another, each room's table kept in a block reserved above everything loaded, and each room gives its texture data back
/// (its head and trailers packed down from the first room's address, `room_stream::trim`). The `between` bytes that lay after the
/// rooms (the scene's collision in `run_game`) and the set's block follow them down, and the arena is released past the block.
/// `rooms` become the views. Member `current`'s table is the room's at the end (no hash: the caller uploads or sets up the room as
/// before). Returns how far the `between` bytes moved down. Resident: `run_game` and the Mode image (`scene_bundle`) call it.
#[inline(never)]
#[optimize(size)]
pub fn room_set_settle(rooms: &mut [&'static [u8]], between: usize, current: usize) -> Result<usize, crate::loader::LoadError> {
    use crate::loader::LoadError;
    let mut counts = [0u16; 3];
    let mut addresses = [0usize; 3];
    let mut end = rooms.first().map_or(0, |r| r.as_ptr() as usize);
    for (k, room) in rooms.iter().enumerate() {
        // The rooms lie one after another (each chunk takes its length in words).
        if k > 2 || room.as_ptr() as usize != end {
            return Err(LoadError::Format);
        }
        counts[k] = room_count(room) as u16;
        addresses[k] = end;
        end += room.len().div_ceil(4) * 4;
    }
    let words = set_words(&counts);
    let block = crate::loader::reserve_scene_words(words)?;
    let set = block.as_mut_ptr().cast::<RoomSet>();
    // Nothing but the `between` bytes may lie between the rooms and the set's block: they move down with it.
    if end + between != set as usize {
        return Err(LoadError::Arena);
    }
    // SAFETY: single-threaded; the set's block (fresh, word aligned, `set_words` long) and the rooms are live arena bytes, and every
    // move goes down (each room's new place starts at or below its old one, `trim`).
    unsafe {
        set.write(RoomSet { rooms: addresses, counts, live: true });
        ROOM_SET = set;
        SET_MARK = crate::loader::mark() - words;
        vram_map::new_scene();
        let mut bands = Bands::new(CLUT_BASE_Y);
        let slots = &mut *core::ptr::addr_of_mut!(TEX_SLOTS);
        let mut to = crate::loader::arena_ptr_mut(rooms[0].as_ptr());
        for (k, room) in rooms.iter_mut().enumerate() {
            let prm = Prm::new(room).filter(|p| !p.textures_streamed()).ok_or(LoadError::Format)?;
            upload_prm_into_slots("room", &prm, slots, 0, &mut bands);
            core::ptr::copy_nonoverlapping(slots.as_ptr(), member_table(set, k), usize::from(counts[k]));
            let view = crate::room_stream::trim(room, to, usize::MAX)?;
            *room = view;
            (*set).rooms[k] = view.as_ptr() as usize;
            to = to.add(view.len().div_ceil(4) * 4);
        }
        let moved = end - to as usize;
        core::ptr::copy(to.add(moved), to, between + words * 4);
        ROOM_SET = set.cast::<u8>().sub(moved).cast();
        SET_MARK -= moved / 4;
        room_set_restore(ROOM_SET, current.min(rooms.len() - 1));
        crate::loader::release(crate::loader::mark() - moved / 4);
        Ok(moved)
    }
}

/// A streamed room's textures are all in: link their mip levels from `prm`'s table (the room's view, whose texture data stayed on
/// the disc; `room_stream::finish`).
#[inline(always)]
pub fn finish_room(prm: &Prm) {
    // SAFETY: single-threaded; no reference to the table outlives this call.
    unsafe { link_mips("room", prm, &mut *core::ptr::addr_of_mut!(TEX_SLOTS)) };
    #[cfg(feature = "vramhash")]
    { room_hash(); cast_hash(); }
}

#[optimize(size)]
// Out of line as it always was (the house intros in the Forest image call it).
#[inline(never)]
fn upload_skm_into_slots(label: &str, skm: &Skm, slots: &mut [TexSlot], base_y: u16, bands: &mut Bands) {
    clear_slots(slots);
    let n = (skm.num_textures as usize).min(slots.len());
    for i in 0..n {
        if let Some(slot) = upload_skm_one(skm, i, base_y, bands) {
            slots[i] = slot;
        } else if let Some(td) = skm.textures().get(i) {
            report_fail(label, i, td.width, td.height, td.format == 0);
        }
    }
    report(label, slots, skm.num_textures as usize);
}

/// Parse + upload every raw indexed texture in an SKM blob and fill the actor
/// texture table. SKM textures are not `.psxt` blobs, but they carry the same
/// essentials: dimensions, bit depth, pixel bytes, and an ABGR1555 CLUT.
///
/// We promote 4-bit textures to 8-bit exactly like room textures so the same
/// [`TexSlot`] / [`TextureMaterial`] path can render both PRM chunks and Link.
pub fn upload_skm(skm: &Skm) {
    vram_map::mark_restored(vram_map::ACT_BITS);
    // Keep actor textures in a separate VRAM band from room textures: room
    // textures use Y=0..255, so actors start at Y=256. Actor CLUTs use rows
    // 480..495, leaving the room CLUT band at 496..511 untouched.
    const SKM_TEX_BASE_Y: u16 = 256;
    const SKM_CLUT_BASE_Y: u16 = 480;
    let mut bands = Bands::new(SKM_CLUT_BASE_Y);
    unsafe {
        upload_skm_into_slots("skm", skm, &mut SKM_TEX_SLOTS, SKM_TEX_BASE_Y, &mut bands);
    }
}

/// Upload Link (SKM) and a prop model of Link's House (its pot, `Obj_Tsubo`) through ONE atlas in the actor
/// band, as [`upload_skm`] places Link alone. The prop takes Epona's table (the title never runs during the
/// prologue, and the title uploads its own actors again); read it back with [`house_prop_slots`].
pub fn upload_house_actors(link: &Skm, prop: Option<&Prm>) {
    vram_map::mark_restored(vram_map::ACT_BITS);
    const ACTOR_BASE_Y: u16 = 256;
    const ACTOR_CLUT_BASE_Y: u16 = 480;
    let mut bands = Bands::new(ACTOR_CLUT_BASE_Y);
    unsafe {
        upload_skm_into_slots("skm", link, &mut SKM_TEX_SLOTS, ACTOR_BASE_Y, &mut bands);
        if let Some(prop) = prop {
            upload_prm_into_slots("house-prop", prop, &mut EPONA_TEX_SLOTS, ACTOR_BASE_Y, &mut bands);
        }
    }
}

/// The house prop's texture table (valid after [`upload_house_actors`]).
pub fn house_prop_slots() -> &'static [TexSlot] {
    epona_slots()
}

#[inline(always)]
fn upload_skm_one(skm: &Skm, i: usize, base_y: u16, bands: &mut Bands) -> Option<TexSlot> {
    upload_skm_texture(skm, i, None, base_y, bands)
}

/// [`upload_skm_one`] of texture `i`, or of the texels and CLUT `alt` in its place (a swap alternate in a rect of its own; no swap
/// capture is made for it).
#[inline(never)]
#[optimize(size)]
fn upload_skm_texture(skm: &Skm, i: usize, alt: Option<(&[u8], &[u8])>, base_y: u16, bands: &mut Bands) -> Option<TexSlot> {
    let td = skm.textures().get(i)?;
    let (w, h) = (td.width, td.height);
    let tiled = tiled_size(w, h);
    if tiled.is_none() && (!window_ok(w) || !window_ok(h)) {
        return None;
    }
    // A texture the window cannot be small enough for is stored tiled, as 8-bit.
    let (pw, ph) = tiled.unwrap_or((w, h));
    let native = if td.format == 0 && tiled.is_none() { TextureDepth::Bit4 } else { TextureDepth::Bit8 };
    let (placement, tpage_x, depth) = bands.place(pw, ph, native)?;
    let tpp = depth.texels_per_halfword();
    let tpage = TexturePage::new(tpage_x, base_y, depth);
    let u_off = placement.origin_u();
    let v_off = placement.origin_v();

    let tail = td.tail_offset();
    let pixels = match (alt, tail) {
        (Some((pixels, _)), _) => pixels,
        (None, None) => skm.texture_pixels(i)?,
        // Cooked out to the kit's texel tail: from there while it is loaded, else VRAM already holds them in this very rect (the
        // atlas of the same kit places every texture where it placed it the first time, and nothing else writes the actor band then).
        // SAFETY: single-threaded; the tail is bound while it is in the arena.
        (None, Some(at)) => unsafe { TEXEL_TAIL }.get(at..at + td.pixel_bytes()).unwrap_or(&[]),
    };
    let clut_bytes = match alt { Some((_, clut)) => clut, None => skm.clut_of(i, tail.is_none())? };
    #[cfg(feature = "vramhash")]
    if pixels.is_empty() {
        // SAFETY: single-threaded telemetry.
        unsafe { OOT_CAST_VRAM[2] += 1; OOT_CAST_VRAM[6] += u32::from(!CAST_EPOCH.1) };
    }
    let vram_x = tpage_x + (u_off as u16) / tpp;
    let rect = VramRect::new(vram_x, base_y + v_off as u16, pw / tpp, ph);
    if !pixels.is_empty() {
        if tiled.is_some() {
            upload_indexed_strips(rect, pixels, td.format == 0, w, h);
        } else if matches!(depth, TextureDepth::Bit8) && td.format == 0 {
            upload_indexed_strips(rect, pixels, true, w, h);
        } else {
            vram_map::put_band(base_y, rect, pixels);
        }
    }

    // CLUT: pad to the depth's full count (16 / 256) so the upload byte count is
    // a valid multiple of 4 -- raw SKM CLUTs can carry odd counts (e.g. 55).
    let entries = if td.format == 0 { 16usize } else { 256usize };
    let clut = bands.cluts.alloc(entries as u16)?;
    let copy = clut_bytes.len().min(entries * 2);
    unsafe {
        CLUT_STAGE[..copy].copy_from_slice(&clut_bytes[..copy]);
        for b in &mut CLUT_STAGE[copy..entries * 2] {
            *b = 0;
        }
        vram_map::put_clut(VramRect::new(clut.x(), clut.y(), entries as u16, 1), &CLUT_STAGE[..entries * 2]);
    }

    // A face texture the extractor cooked alternates for (Link's eyes): remember where
    // its texels and CLUT sit so `skm_swap_texture` can overwrite them in place.
    if alt.is_none() && skm.swap_target().map_or(false, |(t, _)| t == i) {
        unsafe {
            SWAP = SwapSlot {
                valid: true,
                tex: i as u16,
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                depth8: matches!(depth, TextureDepth::Bit8),
                fmt0: td.format == 0,
                clut_x: clut.x(),
                clut_y: clut.y(),
                entries: entries as u16,
            };
        }
    }
    // Every record's slot, for an actor whose face swaps by state ([`Face`], [`upload_face_actor_at`]).
    if alt.is_none() {
        for r in 0..FACE_RECORDS {
            if skm.swap_target_n(r).map_or(false, |(t, _)| t == i) {
                unsafe {
                    FACE_SWAPS[r] = SwapSlot { valid: true, tex: i as u16, x: rect.x, y: rect.y, w: rect.w, h: rect.h,
                        depth8: matches!(depth, TextureDepth::Bit8), fmt0: td.format == 0, clut_x: clut.x(), clut_y: clut.y(),
                        entries: entries as u16 };
                }
            }
        }
    }
    // Link's mouth (swap record 1): the same capture, driven by the face byte of the clip.
    if alt.is_none() && skm.swap_target_n(1).map_or(false, |(t, _)| t == i) {
        unsafe {
            MOUTH_SWAP = SwapSlot {
                valid: true,
                tex: i as u16,
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                depth8: matches!(depth, TextureDepth::Bit8),
                fmt0: td.format == 0,
                clut_x: clut.x(),
                clut_y: clut.y(),
                entries: entries as u16,
            };
            MOUTH_SHOWN = 0;
        }
    }

    let window = TextureWindow::power_of_two_tile(u_off, v_off, pw as u8, ph as u8);
    let material = TextureMaterial::new(clut.uv_word(), tpage.uv_word(0))
        .with_texture_window(window);

    Some(TexSlot {
        packet: TexturedGouraudPacketMaterial::from_texture(material),
        u_off,
        v_off,
        valid: true,
        mip: [NO_MIP; 3],
        fog_inv: clut_fog_inv(clut_bytes, 8),
    })
}

/// Where the swappable face texture of the last uploaded SKM lives in VRAM.
#[derive(Clone, Copy)]
pub struct SwapSlot {
    valid: bool,
    tex: u16,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    depth8: bool,
    fmt0: bool,
    clut_x: u16,
    clut_y: u16,
    entries: u16,
}

const EMPTY_SWAP: SwapSlot = SwapSlot {
    valid: false,
    tex: 0,
    x: 0,
    y: 0,
    w: 0,
    h: 0,
    depth8: false,
    fmt0: false,
    clut_x: 0,
    clut_y: 0,
    entries: 0,
};
static mut SWAP: SwapSlot = EMPTY_SWAP;
static mut MIDO_SWAP: SwapSlot = EMPTY_SWAP;
static mut GIRL_SWAP: SwapSlot = EMPTY_SWAP;
static mut GIRL_UPLOADED_EYE: Option<usize> = None;
static mut MOUTH_SWAP: SwapSlot = EMPTY_SWAP;
// The mouth state on screen (Link's mouth is rewritten only when the face byte changes it); invalidated with the eyes.
static mut MOUTH_SHOWN: usize = 0;

/// Swap records an actor face can carry (`--face-swaps`: Saria's two eyes, child Zelda's two eyes and mouth).
const FACE_RECORDS: usize = 3;
/// Where the last skeleton upload put each swap record's texture ([`upload_face_actor_at`] reads it).
static mut FACE_SWAPS: [SwapSlot; FACE_RECORDS] = [EMPTY_SWAP; FACE_RECORDS];

/// An actor's face textures that its Draw points segments at by state (DemoSa_DrawOpa's eyes, EnViewer_DrawZelda's eyes and mouth):
/// where each swap record's texture sits in VRAM and the state it shows now. State 0 is the texture the cook bound, k the alternate k - 1.
#[derive(Clone, Copy)]
pub struct Face {
    slots: [SwapSlot; FACE_RECORDS],
    shown: [u8; FACE_RECORDS],
}

pub const NO_FACE: Face = Face { slots: [EMPTY_SWAP; FACE_RECORDS], shown: [0; FACE_RECORDS] };

impl Face {
    /// Show `states` (one per swap record): rewrites only the textures whose state changed, in place.
    #[optimize(size)]
    pub fn show(&mut self, skm: &Skm, states: [u8; FACE_RECORDS]) {
        for r in 0..FACE_RECORDS {
            let (state, slot) = (states[r], self.slots[r]);
            if state == self.shown[r] || !slot.valid || (state != 0 && skm.swap_alt_n(r, usize::from(state) - 1).is_none()) {
                continue;
            }
            swap_texture_rec(skm, r, usize::from(state), slot);
            self.shown[r] = state;
        }
    }
}

/// Saria's face (the farewell's `saria_bridge.skm`: her closed eyes in the clutch and the hand-over).
pub static mut SARIA_FACE: Face = NO_FACE;
/// Child Zelda's face in the nightmare (`zelda_horse.skm`: eyes and mouth by cutscene frame, `intro::zelda_face`).
pub static mut ZELDA_FACE: Face = NO_FACE;

/// Upload an actor skeleton whose face swaps by state and return where its records sit. Link's eye and mouth captures (`SWAP`,
/// `MOUTH_SWAP`) are kept: the caller restores `SWAP` as for every other actor, the mouth is restored here.
unsafe fn upload_face_actor_at(label: &str, skm: &Skm, slots: &mut [TexSlot], base_y: u16, bands: &mut Bands) -> Face {
    let (mouth, mouth_shown) = (MOUTH_SWAP, MOUTH_SHOWN);
    FACE_SWAPS = [EMPTY_SWAP; FACE_RECORDS];
    upload_skm_into_slots(label, skm, slots, base_y, bands);
    (MOUTH_SWAP, MOUTH_SHOWN) = (mouth, mouth_shown);
    Face { slots: FACE_SWAPS, shown: [0; FACE_RECORDS] }
}
// Actor atlas uploads invalidate this state, including scene reentry.
static mut MIDO_UPLOADED_EYE: Option<usize> = None;

/// Show state `state` of `skm`'s swappable face texture (0 = the texture it shipped
/// with, k the k-th alternate): the texels and CLUT are rewritten in the texture's
/// own VRAM rect, so every limb tri that samples it follows. Call between frames.
#[inline(always)] pub fn skm_swap_texture(skm: &Skm, state: usize) {
    // SAFETY: single-threaded; SWAP and MOUTH_SWAP are only written by `upload_skm_one`.
    let s = unsafe { SWAP };
    // The low nibble is the eye state, the high nibble Link's mouth state (`skeleton::face_state`).
    skm_swap_texture_at(skm, state & 15, s);
    let mouth = state >> 4;
    let m = unsafe { MOUTH_SWAP };
    if m.valid && unsafe { MOUTH_SHOWN } != mouth {
        swap_texture_rec(skm, 1, mouth, m);
        unsafe { MOUTH_SHOWN = mouth };
    }
}

/// Rewrite only the captured actor allocation, preserving Link's eye ownership.
pub fn skm_swap_texture_at(skm: &Skm, state: usize, s: SwapSlot) {
    swap_texture_rec(skm, 0, state, s);
}

/// [`skm_swap_texture_at`] for swap record `rec` of `skm` (0 the eyes, 1 Link's mouth).
fn swap_texture_rec(skm: &Skm, rec: usize, state: usize, s: SwapSlot) {
    if !s.valid {
        return;
    }
    let (pixels, clut) = if state == 0 {
        match (skm.texture_pixels(s.tex as usize), skm.texture_clut(s.tex as usize)) {
            (Some(p), Some(c)) => (p, c),
            _ => return,
        }
    } else {
        match skm.swap_alt_n(rec, state - 1) {
            Some(a) => a,
            None => return,
        }
    };
    let rect = VramRect::new(s.x, s.y, s.w, s.h);
    unsafe {
        if s.depth8 && s.fmt0 {
            upload_indexed_strips(rect, pixels, true, s.w * 2, s.h);
        } else {
            vram_map::put_band(rect.y, rect, pixels);
        }
        let entries = s.entries as usize;
        let copy = clut.len().min(entries * 2);
        CLUT_STAGE[..copy].copy_from_slice(&clut[..copy]);
        for b in &mut CLUT_STAGE[copy..entries * 2] {
            *b = 0;
        }
        vram_map::put_clut(VramRect::new(s.clut_x, s.clut_y, s.entries, 1), &CLUT_STAGE[..entries * 2]);
    }
}

#[inline(never)]
#[optimize(size)]
fn upload_one(tex: &Texture, base_y: u16, bands: &mut Bands) -> Option<TexSlot> {
    let w = tex.width();
    let h = tex.height();
    // The texture window needs power-of-two, 8..128, 8-aligned dimensions; a smaller texture is
    // stored tiled up to 8, as 8-bit (see `tiled_size`).
    let tiled = tiled_size(w, h);
    if tiled.is_none() && (!window_ok(w) || !window_ok(h)) {
        return None;
    }
    let (pw, ph) = tiled.unwrap_or((w, h));
    let native = if matches!(tex.depth(), Depth::Bit4) && tiled.is_none() { TextureDepth::Bit4 } else { TextureDepth::Bit8 };
    let (placement, tpage_x, depth) = bands.place(pw, ph, native)?;
    // `tpp` = texels per VRAM halfword at the depth the band uses.
    let tpp = depth.texels_per_halfword();
    // `base_y` selects the VRAM band: 0 for room textures, 256 for actors (so a
    // textured actor coexists with the room in the same X pages). The TPage Y bit
    // and the rect Y both shift by it; the window offset stays in-page.
    let tpage = TexturePage::new(tpage_x, base_y, depth);
    let u_off = placement.origin_u();
    let v_off = placement.origin_v();

    // --- pixels: native depth is a raw copy; a 4-bit texture that overflowed
    // into the 8-bit band is promoted (nibbles expanded to bytes, CLUT kept). ---
    let vram_x = tpage_x + (u_off as u16) / tpp;
    let rect = VramRect::new(vram_x, base_y + v_off as u16, pw / tpp, ph);
    if tiled.is_some() {
        upload_indexed_strips(rect, tex.pixel_bytes(), matches!(tex.depth(), Depth::Bit4), w, h);
    } else if matches!(depth, TextureDepth::Bit8) && matches!(tex.depth(), Depth::Bit4) {
        upload_indexed_strips(rect, tex.pixel_bytes(), true, w, h);
    } else {
        vram_map::put_band(base_y, rect, tex.pixel_bytes());
    }

    // --- CLUT (already padded to the depth's full entry count in the blob) ---
    // A room texture's 16-entry CLUT is followed by its four haze levels when the band has room (see
    // `haze_cluts`); the actor bands, which several uploads share, keep theirs as they were.
    let entries = tex.clut_entries();
    let (clut, flat) = match if entries == 16 && base_y == 0 { bands.haze_block() } else { None } {
        Some(c) => (c, true),
        None => (bands.cluts.alloc(entries)?, false),
    };
    let mut fog_inv = clut_fog_inv(tex.clut_bytes(), if flat { HAZE_FLOOR as u32 * 255 / 31 } else { 8 });
    if flat {
        // One upload: the CLUT and its haze levels side by side.
        vram_map::put_clut(VramRect::new(clut.x(), clut.y(), 80, 1), haze_bytes(&haze_cluts(tex.clut_bytes())));
        fog_inv[0] |= HAZE_CLUTS;
    } else {
        vram_map::put_clut(VramRect::new(clut.x(), clut.y(), entries, 1), tex.clut_bytes());
    }

    // --- opaque material with the per-texture wrap window ---
    let window = TextureWindow::power_of_two_tile(u_off, v_off, pw as u8, ph as u8);
    let material = TextureMaterial::new(clut.uv_word(), tpage.uv_word(0))
        .with_texture_window(window);

    Some(TexSlot {
        packet: TexturedGouraudPacketMaterial::from_texture(material),
        u_off,
        v_off,
        valid: true,
        mip: [NO_MIP; 3],
        fog_inv,
    })
}

/// A 16-entry ABGR1555 CLUT followed by its four haze levels: level `k` (1..=4) moves every opaque
/// entry (not 0x0000) `k` quarters of the way to the mean of the opaque entries, each channel raised
/// to [`HAZE_FLOOR`] (the colour [`clut_fog_inv`] targets), keeping its semi-transparency bit; level 4
/// is flat. For a texture no darker than the floor the mean, and so the fogged colour, is the same at
/// every level; only the texture's contrast shrinks, as the N64's fog shrinks it. A darker one
/// brightens toward the floor as the wash's vertex colour falls to `fog * 128 / floor`, so a fully
/// fogged tri still reaches the fog colour. Every room texture of a scene load goes through here:
/// adds and shifts only.
#[inline(never)]
fn haze_cluts(clut: &[u8]) -> [u16; 80] {
    let mut out = [0u16; 80];
    let (mut sum, mut n) = ([0i32; 3], 0i32);
    for i in 0..16 {
        let c = psx_math::le::read_u16(clut, 2 * i);
        out[i] = c;
        if c & 0x7FFF != 0 {
            sum[0] += (c & 0x1F) as i32;
            sum[1] += ((c >> 5) & 0x1F) as i32;
            sum[2] += ((c >> 10) & 0x1F) as i32;
            n += 1;
        }
    }
    let n = n.max(1);
    let mean = sum.map(|s| ((s + n / 2) / n).max(HAZE_FLOOR));
    // The three channels in quarters, each in its own 10-bit lane of one word; a level is one add
    // of the per-lane step (the lanes stay in 0..1024, so no carry crosses a lane).
    let lanes = |r: i32, g: i32, b: i32| (r as u32).wrapping_add((g as u32) << 10).wrapping_add((b as u32) << 20);
    for i in 0..16 {
        let c = out[i];
        if c == 0 {
            continue;
        }
        let (r, g, b) = ((c & 0x1F) as i32, ((c >> 5) & 0x1F) as i32, ((c >> 10) & 0x1F) as i32);
        let mut q = lanes(4 * r + 2, 4 * g + 2, 4 * b + 2);
        let d = lanes(mean[0] - r, mean[1] - g, mean[2] - b);
        let stp = c & 0x8000;
        let mut o = 16 + i;
        while o < 80 {
            q = q.wrapping_add(d);
            let h = stp | ((q >> 2) & 0x1F) as u16 | ((q >> 7) & 0x3E0) as u16 | ((q >> 12) & 0x7C00) as u16;
            out[o] = if h == 0 { 1 } else { h };
            o += 16;
        }
    }
    out
}

/// The CLUT words as the little-endian bytes the upload takes.
fn haze_bytes(h: &[u16; 80]) -> &[u8] {
    // SAFETY: 80 u16 are 160 initialised bytes, and the PS1 is little-endian like the CLUT.
    unsafe { core::slice::from_raw_parts(h.as_ptr() as *const u8, 160) }
}

/// Power-of-two, in 8..=128, 8-aligned -- the GP0(E2) texture-window range.
#[inline]
fn window_ok(d: u16) -> bool {
    d >= 8 && d <= 128 && d.is_power_of_two()
}

/// A power-of-two texture under 8 texels in a dimension (OoT has 4x4 colour swatches and 4x8,
/// 4x16 strips on the horses and Ganondorf): the texture window cannot be that small, so such a
/// texture is tiled up to 8 in that dimension. UVs are masked by the window, so the repeats are
/// never told apart from the original. Returns the padded size, or `None` when the size is not
/// such a case.
fn tiled_size(w: u16, h: u16) -> Option<(u16, u16)> {
    let ok = |d: u16| d.is_power_of_two() && d <= 128;
    if !ok(w) || !ok(h) || (window_ok(w) && window_ok(h)) {
        return None;
    }
    Some((w.max(8), h.max(8)))
}

/// Expand/tile exactly the same indices directly into consecutive VRAM rows.
/// The SDK upload consumes each strip through the GPU FIFO before it returns;
/// no DMA or renderer retains the small staging buffer between calls.
#[inline(never)]
#[optimize(size)]
fn upload_indexed_strips(rect: VramRect, src: &[u8], four_bit: bool, w: u16, h: u16) {
    unsafe {
        upload_strip::indexed(src, four_bit, w, h, rect.w * 2, rect.h, &mut PIX_STAGE,
            |row, rows, bytes| vram_map::put_band(rect.y, VramRect::new(rect.x, rect.y + row, rect.w, rows), bytes));
    }
}

/// Cached modal backdrop owns the former room texture band. Call only after
/// all gameplay consumers/GPU/CD have drained and before object mark release.
/// The four raw rebinding slices are actual borrowers, not copied descriptors.
pub unsafe fn retire_gameplay_object_bindings() {
    SWORD_BANK=&[];SHIELD_BANK=&[];SLING_BANK=&[];GRASS_BANK=&[];BABA_BANK=&[];
    TAIL_BANDS=None;
    SWAP=EMPTY_SWAP;MIDO_SWAP=EMPTY_SWAP;GIRL_SWAP=EMPTY_SWAP;MOUTH_SWAP=EMPTY_SWAP;GIRL_EYE_TEX=0;FADO_SWAP=EMPTY_SWAP;
    clear_slots(&mut *core::ptr::addr_of_mut!(FADO_TEX_SLOTS));
    clear_slots(&mut SKM_TEX_SLOTS);
    clear_slots(&mut KOKIRI_BOY_TEX_SLOTS);clear_slots(&mut KOKIRI_GIRL_TEX_SLOTS);
    clear_slots(&mut MIDO_TEX_SLOTS);clear_slots(&mut CHEST_TEX_SLOTS);
    clear_slots(&mut SWORD_HELD_SLOTS);clear_slots(&mut SWORD_SHEATH_SLOTS);
    clear_slots(&mut GRASS_BUSH_SLOTS);
    clear_slots(&mut SHIELD_HAND_SLOTS);clear_slots(&mut SHIELD_SWORD_BACK_SLOTS);clear_slots(&mut SHIELD_BACK_SLOTS);
    clear_slots(&mut SLING_ARM_SLOTS);clear_slots(&mut SLING_STRING_SLOTS);
    for slots in &mut BABA_SLOTS {clear_slots(slots);}
    for slots in &mut ACTOR_MODEL_SLOTS {clear_slots(slots);}
    clear_slots(&mut REWARD_SLOTS);
}

/// The Forest kit's two owners of the lair-only actor-model sets (`ACTOR_MODEL_GOHMA_DOOR` to `ACTOR_MODEL_PUSHBLOCK`, which only the
/// Deku Tree and lair kits fill otherwise), both live in every Forest kit scene: Saria's face (En_Sa's 15 textures, her bridge
/// skeleton's 16) in the first three sets, the ending's Demo_Effect models in the last two, filled by the generic actor upload
/// (`Models::prms`): Farore's aura with the light's and the shower's textures it carries (the cook's `--append-textures`; the light
/// and the shower draw its 2 and 3) in [`ENDING_SET`], the goddess in [`ENDING_BODY_SET`]. Neither shares a slot record with the other.
const SARIA_SETS: core::ops::Range<usize> = ACTOR_MODEL_GOHMA_DOOR..ACTOR_MODEL_WEB_WALL;
pub const ENDING_SET: usize = ACTOR_MODEL_WEB_WALL;
pub const ENDING_BODY_SET: usize = ACTOR_MODEL_PUSHBLOCK;
/// The textures each ending set takes from its cook: the aura's 2, the light's 1 and the shower's 1; the goddess's 4.
const ENDING_TEXTURES: [(usize, usize); 2] = [(ENDING_SET, 4), (ENDING_BODY_SET, 4)];
const _: () = {
    // Saria's face fits her sets, and no ending set is one of hers, overflows, or is the other's.
    assert!((SARIA_SETS.end - SARIA_SETS.start) * MAX_ACTOR_MODEL_TEX >= 16);
    assert!(ENDING_TEXTURES[0].0 != ENDING_TEXTURES[1].0);
    let mut i = 0;
    while i < ENDING_TEXTURES.len() {
        let (set, n) = ENDING_TEXTURES[i];
        assert!(set >= SARIA_SETS.end && set <= ACTOR_MODEL_PUSHBLOCK && n <= MAX_ACTOR_MODEL_TEX);
        i += 1;
    }
};

/// Saria's (En_Sa) textures, Forest kit only (the uploads with the Kokiri pass `boy`): the storage of [`SARIA_SETS`].
unsafe fn saria_slots_mut() -> &'static mut [TexSlot] {
    let all = &mut *core::ptr::addr_of_mut!(ACTOR_MODEL_SLOTS);
    let sets = &mut all[SARIA_SETS];
    core::slice::from_raw_parts_mut(sets.as_mut_ptr().cast::<TexSlot>(), sets.len() * MAX_ACTOR_MODEL_TEX)
}
pub fn saria_slots() -> &'static [TexSlot] { unsafe { saria_slots_mut() } }
