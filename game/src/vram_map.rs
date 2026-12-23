//! Who owns which part of VRAM.
//!
//! [`LAYOUT`] is the table of every region the game writes pixels into, one rectangle per owner. It is a `const`: the regions
//! that must coexist are proven disjoint when the game is built, and so is which owners a cutscene's loan takes pixels from.
//! Every upload goes through [`put`] (or one of its band helpers) naming its owner. A build with the `vramcheck` feature (the
//! journeys' gate builds) also keeps a twelve-byte run-time ledger, [`OOT_VRAM_LEDGER`]: it counts the uploads that went to a
//! region the writer does not own (the count is the `u16` at offset 8, read by the journeys), and it must agree with the const
//! table about what a loan displaces. The counter never changes what is drawn: a refused upload goes ahead.
//!
//! The layout (1024 x 512 halfwords, framebuffers at the left):
//!
//! ```text
//!   X   0..319  Y   0..479  framebuffers              FB
//!   X 320..639  Y   0..255  room 4-bit texture band   ROOM4
//!   X 320..639  Y 256..479  actor 4-bit texture band  ACT4
//!   X 640..767  Y   0..255  15bpp composites          COMP
//!   X 640..767  Y 256..495  pause and game-over UI    MODAL
//!   X 768..895  Y   0..255  room 8-bit texture band   ROOM8
//!   X 768..895  Y 256..479  actor 8-bit band, sky     ACT8
//!   X 960..1023 Y   0..255  HUD page                  HUD
//!   X 960..1023 Y 256..479  font and UI page          UIFONT
//!   X 896..959  Y   0..239  pause names and labels    PAUSE_HI
//!   X 896..959  Y 256..415  pause item page tiles     PAUSE_LO
//!   X 928..943  Y 240..247  draw-done scratch block   DRAW_DONE
//!   X 896..943  Y 416..463  hit mark pictures         HIT_MARK
//!   X 944..959  Y 416..479  death flames 0..7         FX_A
//!   X 896..927  Y 464..479  hit mark CLUTs, dust puffs FX_B
//!   X 928..943  Y 464..479  seed and nut bursts       FX_BURST
//!   X 896..927  Y 240..255  fragment leaf, flames 8, 9 FX_ROW
//!   X 944..959  Y 240..255  water bubbles, their CLUT FX_WATER
//!   Y 480..495              actor CLUT rows           ACT_CLUTS
//!   Y 496..511              room CLUT rows            ROOM_CLUTS
//! ```
//!
//! Scenes that draw their own pictures over those bands (the house panorama of the opening beats, the nightmare field and its
//! riders, an interior's background, a pause screen) BORROW the rectangle: the ledger marks the owners underneath displaced and
//! refuses writes to them, and the end of the loan says which of them lost their pixels. [`take_pending`] hands that set to the one
//! place that uploads again (`main.rs`), so nobody keeps a list of what to restore after which scene.

use psx_vram::layout::{Layout, Ledger};
use psx_vram::map::Owner;
use psx_vram::VramRect;

pub const FB: Owner = Owner::new(0);
pub const ROOM4: Owner = Owner::new(1);
pub const ROOM8: Owner = Owner::new(2);
pub const ACT4: Owner = Owner::new(3);
pub const ACT8: Owner = Owner::new(4);
pub const ACT_CLUTS: Owner = Owner::new(5);
pub const ROOM_CLUTS: Owner = Owner::new(6);
/// The CLUT slots to the right of both CLUT row bands; either allocator may reach them.
pub const CLUT_TAIL: Owner = Owner::new(7);
pub const HUD: Owner = Owner::new(8);
pub const UIFONT: Owner = Owner::new(9);
/// The fixed palette cells at the bottom right (header, buttons, text box, font).
pub const HUD_CLUTS: Owner = Owner::new(10);
// Scenes that draw their own pictures over the bands above borrow these for as long as they last.
/// The opening beats' loan: both texture bands and their CLUT rows.
pub const CUTSCENE: Owner = Owner::new(11);
pub const CUTSCENE_CLUTS: Owner = Owner::new(12);
/// The depth proxy of an interior's background (a copy of the picture over the room band).
pub const PROXY: Owner = Owner::new(13);
/// The faces and palettes of an interior's panorama (`panorama.rs`): the Kokiri shop's two, a house's three or four.
pub const PANORAMA: Owner = Owner::new(14);
pub const PANORAMA_CLUTS: Owner = Owner::new(15);
/// The pause and game-over UI: the unused lower 640..767 band and the palettes it parks in the CLUT rows.
pub const MODAL: Owner = Owner::new(16);
pub const MODAL_CLUTS: Owner = Owner::new(17);
/// The cached frame behind the pause and game-over UI, over the room band.
pub const BACKDROP: Owner = Owner::new(18);
/// The 15bpp composites of an animated room.
pub const COMP: Owner = Owner::new(19);
/// The title shield's page under the intro: the part of the modal UI's band the shield uses.
pub const TITLE_SHIELD: Owner = Owner::new(20);
/// The 16 x 8 block the SDK's draw-done sequence fills with black after every frame (an FPGA core's end-of-draw signal). The SDK's default
/// block, the bottom right corner, holds this game's palette cells, so [`DRAW_DONE_AT`] moves it to a column nothing else uses.
pub const DRAW_DONE: Owner = Owner::new(21);
/// Where the draw-done block sits ([`DRAW_DONE`]); `main` hands it to `psx_io::gpu::set_draw_done_scratch` before the first frame.
pub const DRAW_DONE_AT: (u16, u16) = (928, 240);
/// The pause menu's own part of the one 4-bit page column nobody else draws in (X 896..959): its twelve equipment names and two page
/// labels above the draw-done block, the item page's fifteen tiles below it. Uploaded at an area load with
/// the rest of the pause art (`pause_ui::upload_art`), never during play.
pub const PAUSE_HI: Owner = Owner::new(22);
pub const PAUSE_LO: Owner = Owner::new(23);
/// The hit marks' pictures (`room::fx::init_hit_marks`): the white and the dust strip of eight 24 x 24 4-bit pictures under the pause's
/// item tiles, in the same page column. Their two fixed palettes are the first row of [`FX_B`]. Uploaded once at boot.
pub const HIT_MARK: Owner = Owner::new(24);
/// The death effects' pictures (`room::fx::init_hit_marks`, from the hit marks' blob): the flame strip's first eight frames beside the hit marks
/// (`FX_A`), the dust puffs below them (`FX_B`), and the fragment leaf with the last two flames under the pause names (`FX_ROW`),
/// the free cells of that page column. Uploaded once at boot.
pub const FX_A: Owner = Owner::new(25);
pub const FX_B: Owner = Owner::new(26);
pub const FX_ROW: Owner = Owner::new(27);
/// The water's two bubble pictures and their palette (`room::fx::init_water`), beside the draw-done block. Its splashes and its ripple
/// are in the HUD page where the file select's buttons were. Uploaded once at boot.
pub const FX_WATER: Owner = Owner::new(28);
/// The four pictures of a seed's or a nut's burst (`room::fx::init_burst`), 16 x 16 each at 4 bits. Uploaded once at boot.
pub const FX_BURST: Owner = Owner::new(29);
const fn r(x: u16, y: u16, w: u16, h: u16) -> VramRect {
    VramRect::new(x, y, w, h)
}

/// One rectangle per owner, in owner order.
pub const LAYOUT: Layout<30> = Layout::new([
    r(0, 0, 320, 480),     // FB
    r(320, 0, 320, 256),   // ROOM4
    r(768, 0, 128, 256),   // ROOM8
    r(320, 256, 320, 224), // ACT4
    r(768, 256, 128, 224), // ACT8
    r(0, 480, 960, 16),    // ACT_CLUTS
    r(0, 496, 960, 16),    // ROOM_CLUTS
    r(960, 480, 64, 27),   // CLUT_TAIL
    r(960, 0, 64, 256),    // HUD
    r(960, 256, 64, 224),  // UIFONT
    r(960, 507, 64, 5),    // HUD_CLUTS
    r(320, 0, 576, 480),   // CUTSCENE: both texture bands
    r(0, 480, 1024, 32),   // CUTSCENE_CLUTS: both CLUT row bands
    r(320, 0, 320, 240),   // PROXY
    r(640, 0, 256, 256),   // PANORAMA
    r(640, 500, 256, 4),   // PANORAMA_CLUTS
    r(640, 256, 128, 240), // MODAL
    r(640, 497, 128, 3),   // MODAL_CLUTS
    r(320, 0, 320, 240),   // BACKDROP
    r(640, 0, 128, 256),   // COMP
    r(640, 256, 80, 208),  // TITLE_SHIELD
    r(DRAW_DONE_AT.0, DRAW_DONE_AT.1, 16, 8), // DRAW_DONE
    r(896, 0, 64, 240),    // PAUSE_HI
    r(896, 256, 64, 160),  // PAUSE_LO
    r(896, 416, 48, 48),   // HIT_MARK
    r(944, 416, 16, 64),   // FX_A
    r(896, 464, 32, 16),   // FX_B
    r(896, 240, 32, 16),   // FX_ROW
    r(944, 240, 16, 16),   // FX_WATER
    r(928, 464, 16, 16),   // FX_BURST
]);

const fn bit(owner: Owner) -> u32 {
    1 << owner.index()
}

/// The regions that exist for the whole run.
const FIXED: u32 = bit(FB)
    | bit(ROOM4)
    | bit(ROOM8)
    | bit(ACT4)
    | bit(ACT8)
    | bit(ACT_CLUTS)
    | bit(ROOM_CLUTS)
    | bit(CLUT_TAIL)
    | bit(HUD)
    | bit(UIFONT)
    | bit(HUD_CLUTS)
    | bit(DRAW_DONE)
    | bit(PAUSE_HI)
    | bit(PAUSE_LO)
    | bit(HIT_MARK)
    | bit(FX_A)
    | bit(FX_B)
    | bit(FX_ROW)
    | bit(FX_WATER)
    | bit(FX_BURST);

/// Owners whose pixels the room load puts back: the room bands and their CLUT rows.
pub const ROOM_BITS: u32 = bit(ROOM4) | bit(ROOM8) | bit(ROOM_CLUTS);
/// Owners whose pixels an actor-atlas upload puts back.
pub const ACT_BITS: u32 = bit(ACT4) | bit(ACT8) | bit(ACT_CLUTS);

// The regions that exist for the whole run are disjoint, and so are the animated room's composites beside them.
const _: () = assert!(LAYOUT.disjoint(FIXED | bit(COMP)));

/// The regions a cutscene loan takes from their owners: what [`take_pending`] reports once it ends.
const LOAN_OWES: u32 = ROOM_BITS | ACT_BITS;

// The loan covers every owner it must put back: proven when the game is built.
const _: () = assert!(
    (LAYOUT.overlapping(CUTSCENE) | LAYOUT.overlapping(CUTSCENE_CLUTS)) & LOAN_OWES == LOAN_OWES
);

/// The ledger. Exported by name so a journey can read the violation count (a `u16` at offset 8); only a
/// build with the `vramcheck` feature (the journeys' gate builds) writes it.
#[no_mangle]
pub static mut OOT_VRAM_LEDGER: Ledger = Ledger::with_live(FIXED);
/// Owners whose pixels a loan took and nobody has put back yet.
static mut PENDING: u32 = 0;
/// The pause art (MODAL and PAUSE_*) is in VRAM: set by its upload at an area load, cleared by anything that draws over MODAL
/// (game over, the title's shield, a cutscene loan), so the next area load uploads it again (`pause_ui::upload_art`).
static mut PAUSE_ART: bool = false;
/// Whether the pause art is in VRAM.
#[inline(always)]
pub fn pause_art_live() -> bool {
    // SAFETY: single-threaded.
    unsafe { PAUSE_ART }
}
/// The pause art was just uploaded: the equipment page is in the side page slot again (`side_page`).
#[inline(always)]
pub fn pause_art_uploaded() {
    // SAFETY: single-threaded.
    unsafe {
        PAUSE_ART = true;
    };
    set_side_page([0, u8::MAX]);
}
/// What the pause's side page slot holds (`pause_asset::PANEL` and `EXTRA`): the page's chunk minus `pause_asset::SIDE_EQUIPMENT_ID`
/// (0, the equipment page, after every art upload) and the floor map in it (`u8::MAX`: none). The pause reads the page it shows into
/// the slot when this says otherwise (`pause_ui`).
static mut SIDE_PAGE: [u8; 2] = [0, u8::MAX];
/// The side page slot's contents. Out of line: a Pause-image access to the static came out as a HI16 in a branch delay slot whose
/// LO16 sits at the branch target, which the composer pairs wrongly.
#[inline(never)]
#[optimize(size)]
pub fn side_page() -> [u8; 2] {
    // SAFETY: single-threaded.
    unsafe { SIDE_PAGE }
}
/// The side page slot now holds `contents` (out of line, as `side_page`).
#[inline(never)]
#[optimize(size)]
pub fn set_side_page(contents: [u8; 2]) {
    // SAFETY: single-threaded.
    unsafe { SIDE_PAGE = contents };
}
/// A cutscene loan is on.
static mut LOANED: bool = false;

/// These owners' pixels were just uploaded again.
#[inline(always)]
pub fn mark_restored(bits: u32) {
    // SAFETY: single-threaded.
    unsafe { PENDING &= !bits };
    #[cfg(feature = "vramhash")]
    if bits & ACT_BITS != 0 {
        act_written();
    }
}

/// `vramhash` (test-only): how many times something began writing the actor band (an atlas upload, a cutscene loan, the title's
/// intro tiles); `vram::upload_gameplay_actors` checks that nothing did since it last placed the cast.
#[cfg(feature = "vramhash")]
static mut ACT_EPOCH: u32 = 0;
#[cfg(feature = "vramhash")]
fn act_written() {
    // SAFETY: single-threaded telemetry.
    unsafe { ACT_EPOCH = ACT_EPOCH.wrapping_add(1) };
}
/// `vramhash`: [`ACT_EPOCH`].
#[cfg(feature = "vramhash")]
pub fn act_epoch() -> u32 {
    // SAFETY: single-threaded telemetry.
    unsafe { ACT_EPOCH }
}

/// The owners whose pixels a loan took since the last call, as a bit set (bit n = owner n), cleared.
#[inline(never)]
#[optimize(size)]
pub fn take_pending() -> u32 {
    // SAFETY: single-threaded.
    unsafe { core::mem::take(&mut PENDING) }
}

/// A new room is about to load: forget which room pixels are owed (the load puts the room bands back itself) and,
/// in a checking build, end the scene-scoped borrows and claims of the scene it replaces.
#[inline(always)]
pub fn new_scene() {
    #[cfg(feature = "vramcheck")]
    check::new_scene();
    mark_restored(ROOM_BITS);
}

/// The nightmare / house-panorama beats draw their pictures over both texture bands and their CLUT rows: borrow the
/// rectangles from the owners underneath until [`end_loan`].
#[inline(never)]
#[optimize(size)]
pub fn begin_loan() {
    #[cfg(feature = "vramcheck")]
    check::begin_loan();
    // SAFETY: single-threaded.
    unsafe { LOANED = true; PAUSE_ART = false };
    crate::vram::room_bands_lost();
    #[cfg(feature = "vramhash")]
    act_written();
}

/// End the loan begun by [`begin_loan`]. [`take_pending`] says which owners lost their pixels.
#[inline(never)]
#[optimize(size)]
pub fn end_loan() {
    // SAFETY: single-threaded.
    if unsafe { core::mem::take(&mut LOANED) } {
        #[cfg(feature = "vramcheck")]
        check::end_loan();
        // SAFETY: single-threaded.
        unsafe { PENDING |= LOAN_OWES };
    }
}

/// The owner of a title tile: the title (`base_y` 0) draws in the room band and the composites' corner, the intro (`base_y` 256) one
/// page row down in the actor band and its own corner of the modal UI's band, in the free parts of each.
#[inline(always)]
pub const fn title_tile(base_y: u16, shield: bool) -> Owner {
    match (base_y == 0, shield) {
        (true, false) => ROOM4,
        (true, true) => COMP,
        (false, false) => ACT4,
        (false, true) => TITLE_SHIELD,
    }
}

/// The owner of a title palette.
#[inline(always)]
pub const fn title_clut(base_y: u16) -> Owner {
    if base_y == 0 {
        ROOM_CLUTS
    } else {
        ACT_CLUTS
    }
}

// What a shipping build keeps of the ledger is the loan above: which owners a cutscene took pixels from, a constant the layout
// proves. A build with the `vramcheck` feature (the journeys' gate builds) also keeps the run-time ledger of `check`: every
// upload asks whether the writer owns the rectangle, scenes that draw over other owners' regions borrow them, and the journeys
// read the violation count. Both builds put back the same owners after a loan.

/// The gate every upload passes: `owner` writes `rect`. Counted when it is outside the owner's live region.
#[inline(always)]
pub fn permit(owner: Owner, rect: VramRect) {
    #[cfg(feature = "vramcheck")]
    check::permit(owner, rect);
    #[cfg(not(feature = "vramcheck"))]
    let _ = (owner, rect);
}

/// Upload `bytes` into `rect` on behalf of `owner`.
#[cfg(not(feature = "vramcheck"))]
#[inline(always)]
pub fn put(_owner: Owner, rect: VramRect, bytes: &[u8]) {
    psx_vram::upload_bytes(rect, bytes);
}

/// [`put`] for the 4-byte aligned framebuffer-sized pictures.
#[cfg(not(feature = "vramcheck"))]
#[inline(always)]
pub fn put_aligned(_owner: Owner, rect: VramRect, bytes: &[u8]) {
    psx_vram::upload_bytes_aligned(rect, bytes);
}

/// Upload texture pixels into the band `rect` falls in (`base_y` 0 is the room band, 256 the actor band, the 8-bit pages start
/// at X 768), or into the loan while one lasts.
#[cfg(not(feature = "vramcheck"))]
#[inline(always)]
pub fn put_band(_base_y: u16, rect: VramRect, bytes: &[u8]) {
    // Texture pixels are word aligned in their blobs: word loads, the same FIFO words.
    psx_vram::upload_bytes_aligned(rect, bytes);
}

/// Upload a palette into the CLUT rows: the loan while one lasts, else the row band (or the tail to their right) it falls in.
#[cfg(not(feature = "vramcheck"))]
#[inline(always)]
pub fn put_clut(rect: VramRect, bytes: &[u8]) {
    psx_vram::upload_bytes(rect, bytes);
}

#[cfg(feature = "vramcheck")]
pub use check::{put, put_aligned, put_band, put_clut};

/// A scene draws its own picture over other owners' regions until the next room loads (an interior's depth proxy and
/// panorama, a modal UI, the cached frame behind one). [`new_scene`] ends it.
#[inline(always)]
pub fn lend(owner: Owner) {
    // The depth proxy and the cached frame draw over the room band.
    if owner.index() == PROXY.index() || owner.index() == BACKDROP.index() {
        crate::vram::room_bands_lost();
    }
    #[cfg(feature = "vramcheck")]
    check::lend(owner);
    #[cfg(not(feature = "vramcheck"))]
    let _ = owner;
}

/// End a [`lend`] early (a modal UI closed; the scene it covered carries on).
#[inline(always)]
pub fn unlend(owner: Owner) {
    #[cfg(feature = "vramcheck")]
    check::unlend(owner);
    #[cfg(not(feature = "vramcheck"))]
    let _ = owner;
}

/// Claim `owner`'s region until the next room loads (a [`lend`] over regions nothing else is using).
#[inline(always)]
pub fn claim_for_scene(owner: Owner) {
    lend(owner);
}

/// A pause or game-over UI starts: it borrows the lower 640..767 band and the palette rows it parks in.
#[inline(always)]
pub fn modal_begin() {
    lend(MODAL);
    lend(MODAL_CLUTS);
    // SAFETY: single-threaded.
    unsafe { PAUSE_ART = false };
}

/// The title's pictures start: `base_y` is the tpage row its tiles upload to (0 on the title screen, 256 under the intro). They
/// sit in the free parts of the bands, so only the shield's band needs its owner live.
#[inline(always)]
pub fn title_begin(base_y: u16) {
    lend(title_tile(base_y, true));
    // SAFETY: single-threaded.
    unsafe { PAUSE_ART = false };
    #[cfg(feature = "vramhash")]
    if base_y != 0 {
        act_written();
    }
}

/// The run-time ledger of a checking build.
#[cfg(feature = "vramcheck")]
mod check {
    use super::*;

    /// Borrows and claims that last until the next room loads.
    static mut SCENE: u32 = 0;

    /// The ledger. The game is single threaded and never holds two of these at once.
    #[inline(always)]
    fn ledger() -> &'static mut Ledger {
        // SAFETY: single-threaded; no reference outlives the call that asked for it.
        unsafe { &mut *core::ptr::addr_of_mut!(OOT_VRAM_LEDGER) }
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn permit(owner: Owner, rect: VramRect) {
        ledger().permit(&LAYOUT, owner, rect);
    }

    /// Upload `bytes` into `rect` on behalf of `owner`.
    #[inline(never)]
    #[optimize(size)]
    pub fn put(owner: Owner, rect: VramRect, bytes: &[u8]) {
        ledger().permit(&LAYOUT, owner, rect);
        psx_vram::upload_bytes(rect, bytes);
    }

    /// [`put`] for the 4-byte aligned framebuffer-sized pictures.
    #[inline(never)]
    #[optimize(size)]
    pub fn put_aligned(owner: Owner, rect: VramRect, bytes: &[u8]) {
        ledger().permit(&LAYOUT, owner, rect);
        psx_vram::upload_bytes_aligned(rect, bytes);
    }

    /// Upload texture pixels into the band `rect` falls in, or into the loan while one lasts.
    #[inline(never)]
    #[optimize(size)]
    pub fn put_band(base_y: u16, rect: VramRect, bytes: &[u8]) {
        // SAFETY: single-threaded.
        let owner = if unsafe { LOANED } {
            CUTSCENE
        } else {
            match (base_y >= 256, rect.x >= 768) {
                (false, false) => ROOM4,
                (false, true) => ROOM8,
                (true, false) => ACT4,
                (true, true) => ACT8,
            }
        };
        put(owner, rect, bytes);
    }

    /// Upload a palette into the CLUT rows: the loan while one lasts, else the band (or the tail to their right) it starts in.
    /// A palette may run on into the tail from either band: only its part inside the band is checked.
    #[inline(never)]
    #[optimize(size)]
    pub fn put_clut(rect: VramRect, bytes: &[u8]) {
        // SAFETY: single-threaded.
        let (owner, rect_in_owner) = if unsafe { LOANED } {
            (CUTSCENE_CLUTS, rect)
        } else if rect.x >= 960 {
            (CLUT_TAIL, rect)
        } else {
            let band = if rect.y < 496 { ACT_CLUTS } else { ROOM_CLUTS };
            (band, VramRect { w: rect.w.min(960 - rect.x), ..rect })
        };
        ledger().permit(&LAYOUT, owner, rect_in_owner);
        psx_vram::upload_bytes(rect, bytes);
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn begin_loan() {
        let l = ledger();
        l.borrow(&LAYOUT, CUTSCENE);
        l.borrow(&LAYOUT, CUTSCENE_CLUTS);
    }

    /// Ends the loan. Counts a violation when the ledger does not agree that the loan took the room and actor pixels.
    #[inline(never)]
    #[optimize(size)]
    pub fn end_loan() {
        let owed = ledger().end(&LAYOUT, bit(CUTSCENE) | bit(CUTSCENE_CLUTS));
        if owed & LOAN_OWES != LOAN_OWES {
            // The loan's owner is not live any more: a write to it is a counted violation.
            ledger().permit(&LAYOUT, CUTSCENE, VramRect::new(0, 0, 1, 1));
        }
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn lend(owner: Owner) {
        ledger().borrow(&LAYOUT, owner);
        // SAFETY: single-threaded.
        unsafe { SCENE |= bit(owner) };
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn unlend(owner: Owner) {
        // SAFETY: single-threaded.
        unsafe { SCENE &= !bit(owner) };
        ledger().end(&LAYOUT, bit(owner));
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn new_scene() {
        // SAFETY: single-threaded.
        let ending = unsafe { core::mem::take(&mut SCENE) };
        ledger().end(&LAYOUT, ending);
    }
}
