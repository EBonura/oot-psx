//! Per-scene asset streaming from the disc's `WORLD.PAK` into a shared RAM arena.
//!
//! The PS1 has 2 MB RAM; `include_bytes!`-ing every asset made the whole game
//! (~0.86 MB of assets) permanently resident. Instead the big per-scene assets
//! live as chunks in `WORLD.PAK` (built by mkisopsx at the fixed LBA 1024) and are
//! streamed into ONE arena on scene entry. Loading the next scene
//! [`reset`]s the cursor and overwrites the arena -- the shared arena *is* the
//! unload (no heap, no free).
//!
//! The zero-copy parsers ([`crate::prm::Prm`], [`crate::skeleton::Skm`], …) borrow
//! a `&[u8]`; a streamed arena slice (the arena is `[u32]`-backed, so 4-aligned)
//! works unchanged. Slices are `'static` because the arena is a static buffer --
//! the caller must not hold a scene's slices past the next [`reset`].
//!
//! The CD read path is the resident scene core (`psx-core`: PIO, seek-first, every read ends on a Pause
//! whose stop the core proves before its next command).

pub const SECTOR_WORDS: usize = 512; // 2048 bytes / 4
const SECTOR_BYTES: usize = 2048;

/// WORLD.PAK is placed here by mkisopsx (psx_iso WORLD_PACK_DEFAULT_START_LBA).
const WORLD_PACK_LBA: u32 = 1024;

// ── Scene arena (the streamed-asset RAM budget) ──────────────────────────────

/// One shared arena holds each live streamed bundle. Forest villagers load only
/// after the nightmare is released. The current sector-rounded nightmare is
/// 1,101,824 bytes; the cold measured peak is 1,094,884 bytes. This capacity
/// preserves 11,036 measured spare bytes, while `make arena-check` also includes
/// forest, both interiors, streamed keeper and pause joints/transient uploads.
/// The fixed linker stack reserve and runtime transfer bounds remain enforced.
/// Since owner images are placed anywhere (no 64 KB window residue to keep), the arena takes the resident image's last bytes
/// word by word: `+ W` is the words the resident statics leave under the 2 MB bound (build-disc.sh's "resident statics over"
/// line; it must stay 0 or negative). Keep W a multiple of 4: the data after the arena starts 16-byte aligned, so a word more
/// can cost 16 B. A resident cut raises W by the same bytes, a resident growth must lower it (12-06 round 21).
#[cfg(not(any(feature = "emulator-telemetry", feature = "devram")))]
const ARENA_WORDS: usize = 272 * 1024 + 244;
/// Telemetry builds add ~20 KB of .bss and would not fit RAM with the full
/// arena; the title bundle they capture uses ~430 KB, so spare 24 KB.
#[cfg(feature = "emulator-telemetry")]
const ARENA_WORDS: usize = 250 * 1024;
#[cfg(not(feature = "devram"))] extern "C" {
    // The title code shares only this prefix; it is never part of startup BSS.
    #[link_name = "__oot_arena_start"]
    static mut ARENA: [u32; ARENA_WORDS];
}
const BOOT_BANK_WORDS: usize = 90112 / 4; // = the bank bound in build_layout.rs (title and gameplay-init code, 88 KB)
const BOOT_BANK_INITIAL: bool = true;
static mut BOOT_BANK_ACTIVE: bool = BOOT_BANK_INITIAL;
static mut CURSOR: usize = if BOOT_BANK_INITIAL { BOOT_BANK_WORDS } else { 0 };
// A code lease borrows an exact caller-selected tail of this SAME arena.
// Ordinary asset/DMA allocations can never reach it while it is pinned.
static mut ASSET_CEILING:usize=ARENA_WORDS;

pub struct ActorWorkspace{start:usize,words:usize}
/// Words of the scene table: backing for tables that belong to the scene class (the collision bounding boxes), reserved right below the
/// actor workspace and given back with it. The table is `[ASSET_CEILING, ASSET_CEILING + TABLE_WORDS)`; the workspace follows it.
static mut TABLE_WORDS:usize=0;
/// The scene table of the current class (empty when none is reserved). Its contents are the caller's; the loader never clears it.
pub fn scene_table()->&'static mut[u32]{unsafe{core::slice::from_raw_parts_mut(ARENA.as_mut_ptr().add(ASSET_CEILING),TABLE_WORDS)}}
/// `table_bytes` of scene table go right below the workspace, so the code images keep their place at the arena end.
pub fn reserve_actor_workspace(capacity_bytes:usize,table_bytes:usize)->Result<ActorWorkspace,LoadError>{
    if capacity_bytes==0||capacity_bytes&3!=0||table_bytes&3!=0{return Err(LoadError::Arena);}
    unsafe {
        if boot_bank_live()||ASSET_CEILING!=ARENA_WORDS{return Err(LoadError::Arena);}
        let words=capacity_bytes/4;let start=ARENA_WORDS.checked_sub(words).ok_or(LoadError::Arena)?;
        let ceiling=start.checked_sub(table_bytes/4).ok_or(LoadError::Arena)?;
        if ceiling<CURSOR{return Err(LoadError::Arena);}
        ASSET_CEILING=ceiling;TABLE_WORDS=table_bytes/4;#[cfg(feature = "devram")] dev::note(CURSOR);Ok(ActorWorkspace{start,words})
    }
}
/// Move the pinned workspace to a new size (the scene about to run has another group span). Nothing may be installed in it, and the
/// arena above the loaded assets must hold the new size; the workspace stays the arena tail.
pub fn resize_actor_workspace(workspace:&mut ActorWorkspace,capacity_bytes:usize,table_bytes:usize)->Result<(),LoadError>{
    if capacity_bytes==0||capacity_bytes&3!=0||table_bytes&3!=0{return Err(LoadError::Arena);}
    unsafe{
        if boot_bank_live()||workspace.start!=ASSET_CEILING+TABLE_WORDS{return Err(LoadError::Arena);}
        let words=capacity_bytes/4;let start=ARENA_WORDS.checked_sub(words).ok_or(LoadError::Arena)?;
        let ceiling=start.checked_sub(table_bytes/4).ok_or(LoadError::Arena)?;
        if ceiling<CURSOR{return Err(LoadError::Arena);}
        ASSET_CEILING=ceiling;TABLE_WORDS=table_bytes/4;workspace.start=start;workspace.words=words;#[cfg(feature = "devram")] dev::note(CURSOR);Ok(())
    }
}
/// The higher-ranked closure cannot return a borrowed module/arena view.
/// Low streamed assets and this exclusive tail are disjoint by construction.
pub fn with_actor_workspace<R>(workspace:&mut ActorWorkspace,call:impl for<'a>FnOnce(&'a mut[u32],u32)->R)->Result<R,LoadError>{
    unsafe{
        // Failed staging DMA is bounded BELOW this retained code region.
        // Preserve the actual token/ceiling/range identity; new reads and
        // reserve/release still use the stricter poisoned-transfer guards.
        if !(workspace.start==ASSET_CEILING+TABLE_WORDS&&workspace.words!=0&&CURSOR<=ASSET_CEILING&&workspace.start.checked_add(workspace.words)==Some(ARENA_WORDS)){return Err(LoadError::Arena);}
        let address=ARENA.as_mut_ptr().add(workspace.start);
        let words=core::slice::from_raw_parts_mut(address,workspace.words);
        Ok(call(words,address as usize as u32))
    }
}
/// # Safety
/// All actor callbacks/data views and GPU/CD users must have finished, and
/// the persistent SDK registry must already have invalidated every generation.
pub unsafe fn release_actor_workspace(workspace:ActorWorkspace)->Result<(),LoadError>{
    if workspace.start!=ASSET_CEILING+TABLE_WORDS{return Err(LoadError::Arena);}
    ASSET_CEILING=ARENA_WORDS;TABLE_WORDS=0;Ok(())
}

pub fn boot_bank_live() -> bool {
    unsafe { BOOT_BANK_ACTIVE }
}

pub fn retire_boot_bank() -> bool {
    unsafe {
        BOOT_BANK_ACTIVE = false;
        true
    }
}

fn arena_floor() -> usize {
    if boot_bank_live() { BOOT_BANK_WORDS } else { 0 }
}
/// Largest sector-rounded DMA extent since boot, visible to the journey gate.
#[no_mangle]
pub static mut OOT_ARENA_HIGH_WATER_WORDS: usize = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadError {
    Header,
    Missing,
    Directory,
    Arena,
    Command,
    Timeout,
    Drive,
    Format,
    Stop,
}

impl LoadError {
    pub const fn code(self) -> u32 {
        match self {
            Self::Header => 1,
            Self::Missing => 2,
            Self::Directory => 3,
            Self::Arena => 4,
            Self::Command => 5,
            Self::Timeout => 6,
            Self::Drive => 7,
            Self::Format => 9,
            Self::Stop => 10,
        }
    }
}

#[no_mangle]
pub static mut OOT_LOAD_ERROR: u32 = 0;

/// Cached `WORLD.PAK` header sector (magic + chunk table), read once by [`init`].
static mut HDR: [u32; SECTOR_WORDS] = [0; SECTOR_WORDS];
static mut HDR_OK: bool = false;
static mut DIRECTORY: Option<crate::world_directory::Directory> = None;
static mut HDR_PAGE:u32=0;
/// Who borrowed the directory sector window as a scratch sector (`directory_window`); 0: nobody. `init_result` clears it.
static mut WINDOW_HOLDER: u8 = 0;
#[cfg(feature = "cdfault")]
static mut TEST_FAULT_LBA: u32 = 0;
#[cfg(feature = "cdfault")]
static mut TEST_FAULT_ARMED: bool = false;
#[cfg(feature = "cdfault")]
pub fn arm_test_fault() {
    unsafe { TEST_FAULT_ARMED = true; }
}
/// Test-only receipt: one interrupted House read reached the actual Pause path.
#[cfg(feature = "cdfault")]
#[no_mangle]
pub static mut OOT_TEST_CD_FAULT_FIRED: u32 = 0;
#[cfg(feature = "cdfault")]
#[no_mangle]
pub static mut OOT_TEST_CD_PAUSE_PROVED: u32 = 0;

/// Test-only (cfg `oot_chunkfault`, set by game/build.rs when OOT_CHUNK_FAULT is in the build environment): the scene being loaded (`plan_begin`), reads of each rule's chunk into it so far, and the failures
/// injected (the receipt). OOT_CHUNK_FAULT is "chunk@scene:count,..." (at most eight rules): the first `count` reads of `chunk`
/// while a load into original scene id `scene` is under way fail as a drive error would. With 128 added to `count` they fail as the
/// second package of the read starts, with the first one already installed; every 256 added lets one more of the scene's reads of the
/// chunk through first (the arrival before a Continue).
#[cfg(oot_chunkfault)]
static mut CHUNK_FAULT_SCENE: u32 = u32::MAX;
#[cfg(oot_chunkfault)]
static mut CHUNK_FAULT_SEEN: [u32; 8] = [0; 8];
#[cfg(oot_chunkfault)]
#[no_mangle]
pub static mut OOT_TEST_CHUNK_FAULTS: u32 = 0;
/// Test-only (cfg `oot_chunkfault`): each scene-change step's entry state: the calls, the pending load failure's code (0 none), the
/// transition's tick and whether its scene is built.
#[cfg(oot_chunkfault)]
#[no_mangle]
pub static mut OOT_TEST_LOAD_STEP: [u32; 4] = [0; 4];
/// Test-only (cfg `oot_chunkfault`): the last place a load failure turned into `Stop` (diagnostic site numbers 2, 3 and 7 to 9, 0 none).
#[cfg(oot_chunkfault)]
#[no_mangle]
pub static mut OOT_TEST_STOP_SITE: u32 = 0;
/// Test-only (cfg `oot_chunkfault`): at Stop site 3, the arena cursor, the models' action mark and their mark.
#[cfg(oot_chunkfault)]
#[no_mangle]
pub static mut OOT_TEST_STOP_MARKS: [u32; 3] = [0; 3];
/// OOT_CHUNK_FAULT parsed at compile time (no parsing code in the resident image): (chunk, scene, count) rows, count 0 unused.
#[cfg(oot_chunkfault)]
const CHUNK_FAULT_RULES: [(u32, u32, u32); 8] = {
    let text = match option_env!("OOT_CHUNK_FAULT") { Some(t) => t.as_bytes(), None => b"" };
    let mut rules = [(0u32, 0u32, 0u32); 8];
    let (mut row, mut field, mut value, mut i) = (0usize, 0usize, 0u32, 0usize);
    let mut cur = [0u32, 0, 1];
    while i <= text.len() {
        let c = if i < text.len() { text[i] } else { b',' };
        if c >= b'0' && c <= b'9' {
            value = value * 10 + (c - b'0') as u32;
        } else {
            if field < 3 { cur[field] = value; }
            value = 0;
            if c == b'@' { field = 1; } else if c == b':' { field = 2; } else if c == b',' {
                if field == 1 { cur[2] = 1; }
                if row < 8 && i > 0 { rules[row] = (cur[0], cur[1], cur[2]); row += 1; }
                cur = [0, 0, 1];
                field = 0;
            }
        }
        i += 1;
    }
    rules
};
#[cfg(oot_chunkfault)]
unsafe fn chunk_fault(id: u32) -> Option<bool> {
    let mut row = 0;
    while row < 8 {
        let (chunk, scene, count) = CHUNK_FAULT_RULES[row];
        if count != 0 && chunk == id && scene == CHUNK_FAULT_SCENE && CHUNK_FAULT_SEEN[row] < (count >> 8) + (count & 127) {
            CHUNK_FAULT_SEEN[row] += 1;
            if CHUNK_FAULT_SEEN[row] <= count >> 8 { return None; }
            OOT_TEST_CHUNK_FAULTS += 1;
            OOT_LOAD_ERROR = LoadError::Drive.code();
            return Some(count & 128 != 0);
        }
        row += 1;
    }
    None
}

/// Test-only: the first `CLIP_FAULT_COUNT` reads of the focus clips (the first resource of the initial scene admission)
/// are cut short after one sector, as a drive error would; the count of those injected errors is the receipt.
#[cfg(feature = "clipfault")]
const CLIP_FAULT_COUNT: u32 = 5;
#[cfg(feature = "clipfault")]
static mut CLIP_FAULT_NEXT: bool = false;
#[cfg(feature = "clipfault")]
#[no_mangle]
pub static mut OOT_TEST_CLIP_FAULTS: u32 = 0;

/// Read + cache the pack header. Returns false if the disc has no `WORLD.PAK`
/// (then [`load`] always fails and the caller can fall back to `include_bytes`).
/// Boot-bank code: run once at boot, through `boot_bank::init_loader`, while the bank is live.
#[inline(never)] // a copy inlined into the resident dispatch caller would stay resident
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init() -> bool {
    init_result().is_ok()
}

#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub fn init_result() -> Result<(), LoadError> {
    unsafe {
        if let Err(e) = read_sectors_checked(WORLD_PACK_LBA, 1, HDR.as_mut_ptr()) {
            HDR_OK = false;
            OOT_LOAD_ERROR = e.code();
            return Err(e);
        }
        let hb = core::slice::from_raw_parts(HDR.as_ptr() as *const u8, SECTOR_BYTES);
        DIRECTORY=crate::world_directory::Directory::parse(hb);
        HDR_PAGE=0;HDR_OK=DIRECTORY.is_some();WINDOW_HOLDER=0;
        if !HDR_OK {
            OOT_LOAD_ERROR = LoadError::Header.code();
            return Err(LoadError::Header);
        }
        // A failed table build only costs the speed-up: the window answers lookups then.
        if build_table(DIRECTORY.ok_or(LoadError::Header)?).is_err() { TABLE_N = 0; }
        OOT_LOAD_ERROR = 0;
        Ok(())
    }
}

/// The directory sector window (`HDR`) as a one-sector scratch buffer for `holder` (non-zero), or `None` when the resident directory table was
/// not built (the window then answers chunk lookups, so it is not free). With the table built nothing reads the window after `init_result`
/// and `build_table`, so the 2 KB cost no extra memory. The contents survive until another holder takes the window or `init_result` runs
/// again (`window_holder` says who has it).
pub fn directory_window(holder: u8) -> Option<&'static mut [u32]> {
    // SAFETY: single-threaded; the window is read by `directory_entry` and `find_chunk` only without the table (refused above).
    unsafe {
        if TABLE_N == 0 {
            return None;
        }
        HDR_PAGE = u32::MAX;
        WINDOW_HOLDER = holder;
        Some(&mut *core::ptr::addr_of_mut!(HDR))
    }
}

/// The holder of the directory sector window (0: nobody).
pub fn window_holder() -> u8 {
    unsafe { WINDOW_HOLDER }
}

/// Begin a new scene: discard the previous scene's streamed assets (the arena is
/// reused). Any slices returned by [`load`] before this become invalid.
#[inline(always)]
pub fn reset() {
    unsafe {
        CURSOR = arena_floor();
        crate::vram::arena_released(CURSOR);
    }
    crate::room::forget_room_caches();
}

/// The arena cursor, to hand back to [`release`]: lets a beat that needs big
/// chunks only for its own duration (the Hyrule Field nightmare) stream them on
/// top of the scene's bundle and give the space back afterwards.
pub fn mark() -> usize {
    unsafe { CURSOR }
}

/// Reserve plain scene-owned backing in the existing asset arena. Callers
/// destroy every typed borrower before releasing the enclosing exact mark.
#[optimize(size)]
pub fn reserve_scene_words(words:usize)->Result<&'static mut[u32],LoadError>{
    unsafe {
        if words==0||boot_bank_live(){return Err(LoadError::Arena);}
        let end=CURSOR.checked_add(words).filter(|&end|end<=ASSET_CEILING).ok_or(LoadError::Arena)?;
        #[cfg(feature = "devram")] dev::note(end); let data=core::slice::from_raw_parts_mut(ARENA.as_mut_ptr().add(CURSOR),words);
        data.fill(0);CURSOR=end;Ok(data)
    }
}

/// Reserve plain backing for the front end (the title's Epona workspace) above its assets while the boot bank is live, where
/// [`reserve_scene_words`] refuses. It goes with the front end's other chunks when the arena is reset.
#[link_section = ".text.oot_boot"]
pub fn reserve_frontend_words(words:usize)->Result<&'static mut[u32],LoadError>{
    unsafe {
        if words==0||!boot_bank_live(){return Err(LoadError::Arena);}
        let end=CURSOR.checked_add(words).filter(|&end|end<=ASSET_CEILING).ok_or(LoadError::Arena)?;
        #[cfg(feature = "devram")] dev::note(end); let data=core::slice::from_raw_parts_mut(ARENA.as_mut_ptr().add(CURSOR),words);
        data.fill(0);CURSOR=end;Ok(data)
    }
}

/// A writable pointer to bytes a loaded chunk occupies in the arena (`p` from a view `load_result` returned). For the few places that
/// patch a resident chunk in place (`Models::swap_ledge_variant`).
///
/// # Safety
/// `p` must point into the arena, and the caller must own those bytes (no other reference may be read while it writes).
/// `words` of the arena right above everything loaded, for the length of one read that keeps nothing there (a streamed room's
/// texture ring, `room_stream`). The cursor does not move: the next load writes over it. Inlined into its callers (code images).
#[inline(always)]
pub fn transient_words(words: usize) -> Result<&'static mut [u32], LoadError> {
    unsafe {
        let end = CURSOR.checked_add(words).filter(|&end| end <= ASSET_CEILING).ok_or(LoadError::Arena)?;
        OOT_ARENA_HIGH_WATER_WORDS = OOT_ARENA_HIGH_WATER_WORDS.max(end);
        #[cfg(feature = "devram")]
        dev::note(end);
        Ok(core::slice::from_raw_parts_mut(ARENA.as_mut_ptr().add(CURSOR), words))
    }
}

pub unsafe fn arena_ptr_mut(p: *const u8) -> *mut u8 {
    #[cfg(not(feature = "devram"))] let base = core::ptr::addr_of_mut!(ARENA).cast::<u8>(); #[cfg(feature = "devram")] let base = ARENA.as_mut_ptr().cast::<u8>();
    let offset = (p as usize).wrapping_sub(base as usize);
    debug_assert!(offset < ARENA_WORDS * 4);
    base.add(offset)
}

/// Free everything streamed since `mark` (chunks must be released in reverse
/// order of loading, which a single mark/release pair guarantees). Slices
/// returned by [`load`] since the mark become invalid.
#[cfg_attr(target_arch="mips",optimize(size))]
pub fn release(mark: usize) {
    unsafe {
        if mark < arena_floor() {
            OOT_LOAD_ERROR = LoadError::Arena.code();
            return;
        }
        CURSOR = mark.min(CURSOR);
        crate::vram::arena_released(CURSOR);
        crate::room::forget_room_caches();
    }
}

/// Stream chunk `id` into the arena and return a `'static` view of its bytes, or
/// `None` if the pack/chunk is missing or the arena is full. Multiple `load`s
/// after a [`reset`] pack consecutively (the title loads field+Epona+Link, etc.).
pub fn load(id: u32) -> Option<&'static [u8]> {
    load_result(id).ok()
}

pub fn load_result(id: u32) -> Result<&'static [u8], LoadError> {
    unsafe { load_core(id, None, false) }
}

/// Stream chunk `id` into a slot reserved earlier (`reserve_scene_words`) and return a view of its bytes. The Deku Tree's
/// room slot: a room is replaced in place when Link crosses into another room (the arena is a stack, and the actor banks
/// above the bundle cannot move). Same lookup, checks, read and Pause proof as [`load_result`]; the cursor never moves and
/// nothing outside `slot` is written.
pub fn load_into(id: u32, slot: &mut [u32]) -> Result<&'static [u8], LoadError> {
    unsafe { load_core(id, Some(slot), false) }
}

/// Chunks `id` and `id + 1` (adjacent in the id-ordered pack) streamed by ONE read (one seek, their sectors back to back) onto
/// the stack top: one view, chunk `id` from its start and chunk `id + 1` ending it (from the first one's last sector on). For an
/// owner image loaded with another one every time (the Arrow owner with the Camera's): a second request would pay a second seek
/// and Pause, about 20 vblanks. Fails with `Directory` if the two are not adjacent.
pub fn load_pair(id: u32) -> Result<&'static [u8], LoadError> {
    unsafe { load_core(id, None, true) }
}

/// One implementation of a chunk read for both destinations: the stack top (`slot` is `None`: the cursor advances past the
/// bytes) and a reserved slot; with `pair`, chunk `id + 1` too, in the same read (see [`load_pair`]).
#[inline(never)]
#[optimize(size)]
unsafe fn load_core(id: u32, slot: Option<&mut [u32]>, pair: bool) -> Result<&'static [u8], LoadError> {
    {
        let (mut sector_offset, mut sector_count, mut byte_size) = chunk_extent(id)?;
        if pair {
            let (second_offset, second_count, second_size) = chunk_extent(id + 1)?;
            if sector_offset + sector_count != second_offset {
                OOT_LOAD_ERROR = LoadError::Directory.code();
                return Err(LoadError::Directory);
            }
            byte_size = sector_count as usize * SECTOR_BYTES + second_size;
            sector_count += second_count;
        }
        if let Some(copy) = planned(id, 1 + usize::from(pair)) { sector_offset = copy; }
        let sector_words = (sector_count as usize)
            .checked_mul(SECTOR_WORDS)
            .ok_or(LoadError::Directory)?;
        let words = byte_size.div_ceil(4);
        // Streaming writes WHOLE sectors, so we need room for the sector-rounded
        // size; the returned slice is the exact byte length.
        let fits = match slot.as_ref() {
            Some(slot) => sector_words <= slot.len(),
            None => CURSOR.checked_add(sector_words).map_or(false, |end| end <= ASSET_CEILING),
        };
        if !fits {
            OOT_LOAD_ERROR = LoadError::Arena.code();
            return Err(LoadError::Arena);
        }
        let in_slot = slot.is_some();
        let dst = match slot {
            Some(slot) => slot.as_mut_ptr(),
            None => {
                let dma_peak = CURSOR + sector_words;
                OOT_ARENA_HIGH_WATER_WORDS = OOT_ARENA_HIGH_WATER_WORDS.max(dma_peak); #[cfg(feature = "devram")] dev::note(dma_peak);
                ARENA.as_mut_ptr().add(CURSOR)
            }
        };
        #[cfg(feature = "clipfault")]
        if id == crate::CHUNK_FOCUS_ANIMS && OOT_TEST_CLIP_FAULTS < CLIP_FAULT_COUNT {
            CLIP_FAULT_NEXT = true;
        }
        #[cfg(feature = "cdfault")]
        if id == 17 && TEST_FAULT_ARMED && OOT_TEST_CD_FAULT_FIRED == 0 {
            TEST_FAULT_LBA = WORLD_PACK_LBA + sector_offset;
        }
        if let Err(e) = read_sectors_checked(WORLD_PACK_LBA + sector_offset, sector_count, dst) {
            OOT_LOAD_ERROR = e.code();
            return Err(e);
        }
        let slice = core::slice::from_raw_parts(dst as *const u8, byte_size);
        // Advance past the valid bytes (4-aligned); the next chunk overwrites the
        // partial tail sector, which held no real data. A slot read leaves the cursor.
        if !in_slot {
            CURSOR += words;
        }
        OOT_LOAD_ERROR = 0;
        Ok(slice)
    }
}

/// One directory entry through the single reusable sector window (`HDR`): the entry that straddles two sectors takes both pieces.
unsafe fn directory_entry(directory:crate::world_directory::Directory,index:u32)->Result<crate::world_directory::Chunk,LoadError>{
    directory.read_entry(index,|page,offset,out|{
        if page>=directory.header_sectors{return Err(LoadError::Directory);}
        if page!=HDR_PAGE {
            // A failed read may have partially overwritten the window.
            HDR_PAGE=u32::MAX;
            let lba=WORLD_PACK_LBA.checked_add(page).ok_or(LoadError::Directory)?;
            read_sectors_checked(lba,1,HDR.as_mut_ptr())?;HDR_PAGE=page;
        }
        let bytes=core::slice::from_raw_parts(HDR.as_ptr() as *const u8,SECTOR_BYTES);
        out.copy_from_slice(bytes.get(offset..offset+out.len()).ok_or(LoadError::Directory)?);Ok(())
    }).map_err(|error|match error{crate::world_directory::Error::Format=>LoadError::Directory,crate::world_directory::Error::Transport(error)=>error})
}

/// The whole directory, resident (plain `.bss`, not the padding: the padding below the boot bank is resident text's room to grow, and the
/// statics after the arena have room to spare): 8 bytes a chunk (`world_directory::pack_entry`), searched by id. Without it a lookup whose entry is
/// not on the one cached directory sector reads that sector from the disc: a seek to the start of the pack and another back to the chunk, about 21
/// vblanks each on the emulator (and a long seek on the drive), five of them in one Deku Tree room change. The pack has to fit (`TABLE_MAX`;
/// `arena-check` fails the pack when the chunk count passes it: 1,000 chunks are 8 KB), else lookups use the sector window as before.
const TABLE_MAX: usize = 384;
static mut TABLE: [[u32; 2]; TABLE_MAX] = [[0; 2]; TABLE_MAX];
/// Entries in the table; 0 when it was not built (the directory repeats an id, has too many entries, or an entry does not pack).
static mut TABLE_N: usize = 0;

/// Build the table with one sequential pass over the directory (each directory sector is read once). It stops at the first read-plan
/// copy (`load_plans::FIRST_COPY`, the copies sort last): their entries are not read at boot (two more directory sectors, five
/// vblanks), only where the copies start, [`COPY_SECTOR`]; a copy's place follows from its chunk's size (see [`plan_begin`]).
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
unsafe fn build_table(directory: crate::world_directory::Directory) -> Result<(), LoadError> {
    TABLE_N = 0;
    COPY_SECTOR = 0;
    let mut n = 0;
    for index in 0..directory.count {
        let entry = directory_entry(directory, index)?;
        if entry.id >= crate::load_plans::FIRST_COPY {
            COPY_SECTOR = entry.sector;
            break;
        }
        if index as usize >= TABLE_MAX { return Ok(()); }
        let Some(packed) = crate::world_directory::pack_entry(&entry) else { return Ok(()); };
        TABLE[index as usize] = packed;
        n = index as usize + 1;
    }
    // The pack places chunks in the order of its order file (rooms' reads back to back), so the directory need not ascend: sort the
    // table by id here, at boot (insertion sort, the entries nearly in order), and refuse it on a repeated id.
    let all: &mut [[u32; 2]; TABLE_MAX] = &mut *core::ptr::addr_of_mut!(TABLE);
    let table = &mut all[..n];
    for i in 1..n {
        let mut j = i;
        while j > 0 && crate::world_directory::packed_id(&table[j - 1]) > crate::world_directory::packed_id(&table[j]) {
            table.swap(j - 1, j);
            j -= 1;
        }
    }
    if table.windows(2).any(|w| crate::world_directory::packed_id(&w[0]) == crate::world_directory::packed_id(&w[1])) { return Ok(()); }
    TABLE_N = n;
    Ok(())
}

/// Find a chunk without allocating a larger directory. The resident table answers when it was built; otherwise the single cached
/// sector may change, and copied header metadata and entry pieces remain valid.
#[cfg_attr(target_arch="mips",optimize(size))]
unsafe fn find_chunk(id:u32)->Result<Option<(u32,u32,usize)>,LoadError>{
    let directory=DIRECTORY.ok_or(LoadError::Header)?;
    if TABLE_N != 0 {
        let table = &*core::ptr::addr_of!(TABLE);
        return Ok(table[..TABLE_N]
            .binary_search_by(|e| crate::world_directory::packed_id(e).cmp(&id))
            .ok()
            .map(|i| crate::world_directory::unpack_entry(&table[i])));
    }
    // Start at the first entry the cached sector holds, so ascending loads that share a page
    // never seek back to the directory; ids not on this page are still found by wrapping around.
    let page=if HDR_PAGE<directory.header_sectors{HDR_PAGE as usize}else{0};
    let first=(page*crate::world_directory::SECTOR_BYTES).saturating_sub(28).div_ceil(24) as u32;
    let first=if first<directory.count{first}else{0};
    let entry=|index:u32|directory_entry(directory,index);
    // The table ascends by id. A chunk below the cached page's first entry is found by walking down from there: the wrap-around walk
    // below would first cross the sector of every later page (a third page made every low-id lookup pay for it). The entry
    // that straddles two sectors (first - 1) comes last, so the walk does not seek back and forth across the page boundary.
    // Every entry is still visited if the table were not sorted.
    let down=first>1&&entry(first)?.id>id;
    if down{
        for index in (0..first-1).rev(){let e=entry(index)?;if e.id==id{return Ok(Some((e.sector,e.sectors,e.bytes)));}}
        let e=entry(first-1)?;if e.id==id{return Ok(Some((e.sector,e.sectors,e.bytes)));}
        for index in first..directory.count{let e=entry(index)?;if e.id==id{return Ok(Some((e.sector,e.sectors,e.bytes)));}}
        return Ok(None);
    }
    for step in 0..directory.count {
        let index=(first+step)%directory.count;
        let e=entry(index)?;
        if e.id==id{return Ok(Some((e.sector,e.sectors,e.bytes)));}
    }
    Ok(None)
}


// ── CD read: the scene core's reader ─────────────────────────────────────────
//
// The resident scene core (psx-core, scene-system CORE-ABI.md 3) owns the drive: its polled reader pops
// each sector out of the data FIFO by CPU reads (PIO, no DMA channel 3), seeks first, retries a chunk three
// times from a proven Pause, and ends every read with an acknowledged Pause whose stop it proves before its
// next command. OoT keeps only what knows about WORLD.PAK and the arena. LBAs are member-relative, as the
// core's are.

/// Per-sector work the core runs after sector `i` is in RAM (`psx_core_read`'s hook): the music is pumped,
/// so a scene load does not stall the sequencer for the length of the read.
extern "C" fn sector_arrived(_i: u32) {
    #[cfg(feature = "consolediag")]
    crate::diag::mark(crate::diag::site::LOAD_SECTORS);
    crate::music::pump_in_read();
}

/// The core's stage code as OoT's load error (the load-failure screens and the receipts read these).
fn core_error(stage: u32) -> LoadError {
    match stage {
        // The core proves the drive again before its next command, so a stop it could not prove may be asked for again. `Stop` is
        // for lost memory or VRAM ownership only: the error screens offer no retry for it.
        psx_core::abi::code::PAUSE => LoadError::Timeout,
        psx_core::abi::code::NO_ANSWER => LoadError::Command,
        psx_core::abi::code::READ => LoadError::Drive,
        _ => LoadError::Command,
    }
}

/// An injected test fault for this read (features `clipfault`, `cdfault`): the read is cut short after one
/// sector, as a drive error would.
#[allow(unused_variables)]
unsafe fn test_fault(lba: u32) -> bool {
    #[cfg(feature = "clipfault")]
    if CLIP_FAULT_NEXT {
        CLIP_FAULT_NEXT = false;
        OOT_TEST_CLIP_FAULTS += 1;
        return true;
    }
    #[cfg(feature = "cdfault")]
    if lba == TEST_FAULT_LBA && OOT_TEST_CD_FAULT_FIRED == 0 {
        OOT_TEST_CD_FAULT_FIRED = 1;
        TEST_FAULT_ARMED = false;
        return true;
    }
    false
}

/// Test-only (feature `readlog`): the CD reads so far, the last one's first sector and its sector count (a tick log's read timeline).
#[cfg(feature = "readlog")]
#[no_mangle]
pub static mut OOT_READ_LOG: [u32; 3] = [0; 3];
#[cfg(feature = "readlog")]
#[inline(always)]
unsafe fn log_read(lba: u32, count: u32) {
    let log = &mut *core::ptr::addr_of_mut!(OOT_READ_LOG);
    *log = [log[0] + 1, lba, count];
}

// Single-threaded loader. Only skip SeekL for an exact continuation inside a plan.
// The core still prepares the drive, sends SetLoc with the full address and
// proves Pause. Consume the hint before I/O so failures never extend it.
static mut NEXT_LBA: u32 = 0;

unsafe fn contiguous(lba: u32) -> bool {
    let next = NEXT_LBA;
    NEXT_LBA = 0;
    next != 0 && next == lba
}

unsafe fn open_chunk(lba: u32) -> u32 {
    let flags = if contiguous(lba) { psx_core::abi::STREAM_IMPLICIT_SEEK } else { 0 };
    let mut tries = 0;
    loop {
        let stage = psx_core::link::stream_open(lba, flags);
        if !ask_again(stage, &mut tries) { return stage; }
    }
}

/// Set around the reads play cannot go on without (see [`require`]).
static mut REQUIRED: bool = false;

/// While `on`, a read the drive refuses is not a failed load: [`read_again`] asks for it until it comes. Reads that have a fallback (the
/// music, the optional models) or their own error screen (`scene_change`, the game over) are asked for with it off.
#[inline(always)]
pub fn require(on: bool) {
    // SAFETY: single-threaded; no interrupt handler reads it.
    unsafe { REQUIRED = on };
}

/// After a read failed: whether to ask for it again, which only a required one does. Half a second later, twice; then the load error
/// shows until Cross is pressed, on the buffer the screen shows, so the picture being drawn and the caller's buffers stay as they are.
/// Before the font is up it keeps asking on its own.
#[inline(never)]
#[optimize(size)]
fn read_again(error: LoadError, tries: &mut u32) -> bool {
    use psx_gpu::framebuf::FrameBuffer;
    // SAFETY: single-threaded.
    if unsafe { !REQUIRED } { return false; }
    #[cfg(feature = "consolediag")]
    crate::diag::note_retry();
    *tries += 1;
    if *tries < 3 || !crate::font::ready() {
        for _ in 0..30 { crate::vbl::wait(); }
        return true;
    }
    crate::room::flush_wait();
    crate::gpu_draw_sync();
    let mut fb = FrameBuffer::new(320, 240);
    fb.drawing = u8::from(crate::hud::draw_target() == 0);
    fb.apply_draw_target();
    fb.clear(0, 0, 0);
    crate::font::draw_text(56, 100, "SCENE LOAD FAILED", (255, 96, 96));
    crate::font::draw_text(72, 120, "ERROR", (255, 255, 255));
    crate::font::draw_text(134, 120, crate::font::dec_i32(error.code() as i32).as_str(), (255, 255, 255));
    crate::font::draw_text(72, 140, "X: RETRY", (255, 255, 255));
    // A new press: Cross let go, then down.
    for down in [false, true] {
        while crate::padtap::read_pad().buttons.is_held(psx_pad::button::CROSS) != down { crate::vbl::wait(); }
    }
    fb.clear(0, 0, 0);
    fb.drawing ^= 1;
    fb.apply_draw_target();
    crate::gpu_draw_sync();
    true
}

/// Whether to ask for the same command again: a Pause, or a start refused because the last Pause was not proven, is asked for up to three
/// times, as the core asks for a failed sector (it retries sectors, not these). Every call proves the drive's state before it
/// commands it, and the first good answer ends it, so a drive that answers sees no command more.
#[inline(never)]
#[optimize(size)]
fn ask_again(stage: u32, tries: &mut u32) -> bool {
    use psx_core::abi::code;
    *tries += 1;
    *tries < 3 && (stage == code::PAUSE || stage == code::NO_ANSWER)
}

/// End a stream session's read: a Pause the drive took (0), or the stage of the last one it did not.
#[inline(never)]
#[optimize(size)]
fn pause_drive() -> u32 {
    let mut tries = 0;
    loop {
        // SAFETY: the caller's stream session owns the drive.
        let stage = unsafe { psx_core::link::pause() };
        if !ask_again(stage, &mut tries) { return stage; }
    }
}

// Only the music pump observes intermediate progress. On failure the caller
// re-reads the whole buffer via the regular blocking path with explicit seeks.
#[inline(never)]
unsafe fn continue_read(lba: u32, count: u32, dst: *mut u32) -> bool {
    use psx_core::link as cd;
    if cd::client_attach() != 0 { return false; }
    let mut code = cd::stream_open(lba, psx_core::abi::STREAM_IMPLICIT_SEEK);
    let mut i = 0;
    while code == 0 && i < count {
        code = cd::stream_sector(dst.add(i as usize * SECTOR_WORDS));
        if code == 0 { sector_arrived(i); }
        i += 1;
    }
    let paused = pause_drive();
    cd::client_detach();
    code == 0 && paused == 0
}

/// Read `count` consecutive 2048-byte sectors from `lba` into `dst` (holds
/// `count * SECTOR_WORDS` words). Fails with the core's stage code mapped to a [`LoadError`]. Blocking --
/// fine for a scene-transition load.
pub unsafe fn read_sectors_checked(lba: u32, count: u32, dst: *mut u32) -> Result<(), LoadError> {
    #[cfg(feature = "consolediag")]
    crate::diag::mark(crate::diag::site::LOAD_IN);
    let fault = test_fault(lba);
    #[cfg(feature = "readlog")]
    log_read(lba, count);
    let mut asked = 0;
    loop {
    // SAFETY: the caller sizes `dst` for `count` whole sectors; the arena is word aligned.
    let stage = if contiguous(lba) && !fault && count != 0 && continue_read(lba, count, dst) {
        0
    } else {
        let mut tries = 0;
        loop {
            let stage = psx_core::link::read(lba, if fault { 1 } else { count }, dst, Some(sector_arrived));
            if !ask_again(stage, &mut tries) { break stage; }
        }
    };
    if stage == 0 && !fault && count != 0 && (*core::ptr::addr_of!(PLAN)).is_some() { NEXT_LBA = lba + count; }
    let result = match stage {
        0 if fault => Err(LoadError::Drive),
        0 => Ok(()),
        stage => Err(core_error(stage)),
    };
    #[cfg(feature = "cdfault")]
    if result.is_err() && OOT_TEST_CD_FAULT_FIRED != 0 && stage == 0 {
        // The core ended the cut read on its Pause, as every read does.
        OOT_TEST_CD_PAUSE_PROVED = 1;
    }
    #[cfg(feature = "consolediag")]
    if let Err(e) = result {
        crate::diag::note_load_error(e.code(), lba, stage);
    }
    match result {
        Err(e) if !fault && read_again(e, &mut asked) => {}
        _ => return result,
    }
    }
}

/// Continue playing? No: the original's TitleSetup, the boot's own way to the title. The title's code is not resident in play, so
/// the scene core loads the program again (scene 0 of the disc's table, whose sector the core copies its rows from). Returns only
/// when that read failed; the caller asks again.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
pub fn return_to_title() {
    extern "C" {
        fn psx_core_switch(scene: u32, args: *const [u32; 4], table: *const u32) -> u32;
    }
    let mut table = core::mem::MaybeUninit::<[u32; 512]>::uninit();
    let at = table.as_mut_ptr().cast::<u32>();
    // SAFETY: one sector into one sector of stack; the core checks the table and its own hash before anything changes.
    unsafe {
        if psx_core::link::read(psx_core::abi::table::LBA, 1, at, None) == 0 {
            psx_core_switch(0, core::ptr::null(), at);
        }
    }
}

/// Read chunk `id` straight through `sink` without touching the arena: `sink(index, sector, valid)`
/// gets each 2048-byte sector in order, all of them staged through `stage`, with the number of bytes
/// of it that belong to the chunk (all of them but the last). For
/// data that goes to the SPU and so never needs a place in the scene arena. A core stream session:
/// attach, open, one sector at a time, Pause, detach (CORE-ABI.md 3.1).
#[cfg_attr(target_arch="mips",optimize(size))]
pub fn stream_chunk(
    id: u32,
    stage: &mut [u32; SECTOR_WORDS],
    sink: &mut dyn FnMut(usize, &[u8], usize),
) -> Result<(), LoadError> {
    // Music loads already own one sector. Use the same core session as
    // the Ocarina and lobby reads, including retries and one audio pump
    // per sector (sector_arrived). Do not run the foreground scheduler
    // from inside the read: it may issue another disc request.
    struct Stream<'a>(&'a mut dyn FnMut(usize, &[u8], usize));
    impl SectorSink for Stream<'_> {
        fn place(&mut self, _: usize, _: u32) -> Option<*mut u32> { None }
        #[cfg_attr(target_arch = "mips", optimize(size))]
        fn take(&mut self, _: usize, index: u32, scratch: &[u32], bytes: usize) -> bool {
            // SAFETY: read_with_scratch supplied this entire staged sector.
            let data = unsafe { core::slice::from_raw_parts(scratch.as_ptr().cast::<u8>(), SECTOR_BYTES) };
            (self.0)(index as usize, data, (bytes - index as usize * SECTOR_BYTES).min(SECTOR_BYTES));
            true
        }
    }
    read_with_scratch(id, 1, &mut Stream(sink), Some(stage), (0, u32::MAX))
}

/// A scene change's read plan: the chunks it reads, in the order it reads them, also packed as copies at `base`, `base + 1`, ...
/// (scenes/load-plans.txt; the Makefile copies them, build.rs turns the file into `load_plans::PLANS`). While a plan is open a
/// chunk it lists within a few entries of the cursor is read from its copy, so a scene change reads its chunks front to back with no seek
/// between them: the emulator's drive pays about 20 vblanks for every read that does not start where the last one ended and
/// about 2 for one that does. A chunk the plan does not list there is read from its own place, so a
/// plan that no longer matches the code costs seeks, never a wrong byte (a copy is the same bytes).
struct Plan {
    ids: &'static [u16],
    /// The pack sector of the plan's first copy.
    sector: u32,
    next: usize,
}
static mut PLAN: Option<Plan> = None;
/// The pack sector of the first read-plan copy (0: none, or no resident table). The copies follow it back to back in copy-id order,
/// each as many sectors as its chunk (mkisopsx packs the chunks back to back, sector-aligned, in id order).
static mut COPY_SECTOR: u32 = 0;
/// How far past the cursor a read may match the plan (skipping the entries between, which a change of order or a chunk this load
/// does not need leaves behind). A match farther on is taken as another order: the chunk is read from its own place and the
/// cursor stays, so one stray read cannot skip the rest of the plan.
const PLAN_AHEAD: usize = 4;

/// Open the read plan of the change into scene `destination` from scene `source` (original scene ids): the plan for that pair, else
/// the destination's plan for any source. It stays open until the next change (the first reads after the swap, before the fade, are
/// often in it too); a change into a scene with no plan closes it.
#[optimize(size)]
pub fn plan_begin(destination: u8, source: u8) {
    unsafe {
        #[cfg(oot_chunkfault)]
        { CHUNK_FAULT_SCENE = u32::from(destination); }
        PLAN = None; NEXT_LBA = 0;
        if COPY_SECTOR == 0 { return; }
        // Opaque to the optimiser: it unrolled the search over the constant table into a jump table (276 bytes of it resident).
        let plans = core::hint::black_box(crate::load_plans::PLANS);
        let Some(at) = plans.iter().position(|p| p.0 == destination && p.1 == source)
            .or_else(|| plans.iter().position(|p| p.0 == destination && p.1 == 0xFF)) else { return };
        // Every copy before this plan's, in pack order.
        let mut sector = COPY_SECTOR;
        for plan in &plans[..at] {
            for &id in plan.3 {
                let Ok(Some((_, sectors, _))) = find_chunk(u32::from(id)) else { return };
                sector += sectors;
            }
        }
        PLAN = Some(Plan { ids: plans[at].3, sector, next: 0 });
    }
}

/// The pack sector to read chunk `id` (and the `parts - 1` chunks after it, right after it) from under the open plan, or `None` for
/// its own place.
unsafe fn planned(id: u32, parts: usize) -> Option<u32> {
    let plan = (*core::ptr::addr_of_mut!(PLAN)).as_mut()?;
    let ahead = &plan.ids[plan.next..plan.ids.len().min(plan.next + PLAN_AHEAD)];
    // A read of the plan's first chunk outside the window starts the plan again: the new file's plan opens before the prologue,
    // whose load reads part of it, and the Kokiri load that follows begins with the plan's first chunk.
    let k = match ahead.iter().position(|&c| u32::from(c) == id) {
        Some(k) => k + plan.next,
        None if plan.ids.first().map(|&c| u32::from(c)) == Some(id) => 0,
        None => return None,
    };
    for p in 1..parts {
        if plan.ids.get(k + p).map(|&c| u32::from(c)) != Some(id + p as u32) {
            return None;
        }
    }
    let mut sector = plan.sector;
    for &c in &plan.ids[..k] {
        sector += find_chunk(u32::from(c)).ok()??.1;
    }
    plan.next = k + parts;
    Some(sector)
}

/// The directory entry of chunk `id`, checked: `(first sector, sector count, bytes)`.
#[inline(never)]
unsafe fn chunk_extent(id: u32) -> Result<(u32, u32, usize), LoadError> {
    if !HDR_OK {
        OOT_LOAD_ERROR = LoadError::Header.code();
        return Err(LoadError::Header);
    }
    let Some((sector_offset, sector_count, byte_size)) = find_chunk(id).map_err(|error| {
        OOT_LOAD_ERROR = error.code();
        error
    })?
    else {
        OOT_LOAD_ERROR = LoadError::Missing.code();
        return Err(LoadError::Missing);
    };
    let total_sectors = DIRECTORY.ok_or(LoadError::Header)?.total_sectors;
    if sector_count == 0
        || sector_offset == 0
        || byte_size == 0
        || byte_size > sector_count as usize * SECTOR_BYTES
        || sector_offset.checked_add(sector_count).map_or(true, |end| end > total_sectors)
    {
        OOT_LOAD_ERROR = LoadError::Directory.code();
        return Err(LoadError::Directory);
    }
    Ok((sector_offset, sector_count, byte_size))
}

/// Initial scene admissions that failed and were tried again (a receipt for the journey; a test build only, because a
/// shipping word here moves every later data address).
#[cfg(feature = "clipfault")]
#[no_mangle]
pub static mut OOT_ADMISSION_RETRIES: u32 = 0;


/// Where the sectors of a [`read_into`] go and what is done with each, for a reader that puts a chunk straight into its final place.
pub trait SectorSink {
    /// The destination of sector `index` of chunk `part` (0, or 1 and 2 for the chunks after it): a whole 2048-byte sector of
    /// word-aligned memory the sink owns, or `None` for the one-sector scratch at the arena top.
    fn place(&mut self, part: usize, index: u32) -> Option<*mut u32>;
    /// Sector `index` of chunk `part` is in (at `place`'s destination, or in `scratch`); the chunk is `bytes` long, so the first
    /// `min(bytes - index * 2048, 2048)` bytes of the sector are its own. `false` stops the read (the sink keeps its own error).
    fn take(&mut self, part: usize, index: u32, scratch: &[u32], bytes: usize) -> bool;
}

/// A sink whose two calls are plain function pointers over `ctx`: a sink in a code image passes its own functions here, so the
/// trait object [`read_into`] takes (its vtable in the resident image) points at resident code only.
pub struct FnSink {
    pub ctx: *mut (),
    pub place: unsafe fn(*mut (), usize, u32) -> Option<*mut u32>,
    pub take: unsafe fn(*mut (), usize, u32, &[u32], usize) -> bool,
}

impl SectorSink for FnSink {
    #[optimize(size)]
    fn place(&mut self, part: usize, index: u32) -> Option<*mut u32> {
        // SAFETY: the sink's owner pairs `ctx` with functions that take it, for the length of the read.
        unsafe { (self.place)(self.ctx, part, index) }
    }
    #[optimize(size)]
    fn take(&mut self, part: usize, index: u32, scratch: &[u32], bytes: usize) -> bool {
        // SAFETY: as in `place`.
        unsafe { (self.take)(self.ctx, part, index, scratch, bytes) }
    }
}

/// Chunks `id` to `id + parts - 1` (one to four, adjacent in the pack) streamed sector by sector into `sink`'s destinations, by
/// ONE read: one seek-first start, the same sectors as [`load_result`] / [`load_pair`], a failed sector retried from a proven Pause at
/// that sector (three starts in all, as the core's own read), the music pumped after every sector as in [`read_sectors_checked`]. Nothing
/// is staged in the arena: the only arena use is one scratch sector above the cursor, for the sectors `place` does not take, and the
/// cursor never moves. A core stream session (CORE-ABI.md 3.1): attach, open, one sector at a time, Pause, detach.
#[inline(always)]
pub fn read_into(id: u32, parts: usize, sink: &mut dyn SectorSink) -> Result<(), LoadError> {
    read_with_scratch(id, parts, sink, None, (0, u32::MAX))
}

/// A caller that owns a whole idle sector can lend it for the duration of the stream. `window` = (first, end): only the sectors
/// `first..end` of the read (counted from its first chunk's first sector) are read, so a reader may take a chunk a few
/// sectors a frame (the Ocarina owner while Link raises the ocarina), each call a short stream session of its own.
#[inline(never)]
#[optimize(size)]
pub fn read_with_scratch(id: u32, parts: usize, sink: &mut dyn SectorSink, sector: Option<&mut [u32; SECTOR_WORDS]>, window: (u32, u32)) -> Result<(), LoadError> {
    use psx_core::link as core_;
    // SAFETY: single-threaded; the core is the only user of the CD controller; the scratch sector lies below ASSET_CEILING, so
    // below every pinned workspace, and above everything loaded, or is borrowed exclusively from the caller.
    unsafe {
        #[cfg(oot_chunkfault)]
        let cut = match chunk_fault(id) { Some(false) => return Err(LoadError::Drive), Some(true) => true, None => false };
        let (mut first, _, _) = chunk_extent(id)?;
        // Each part's first sector (from `first`) and byte size; a part must start where the one before it ends.
        let mut starts_at = [0u32; 5];
        let mut sizes = [0usize; 4];
        for part in 0..parts.min(4) {
            let (offset, count, size) = chunk_extent(id + part as u32)?;
            if first + starts_at[part] != offset {
                OOT_LOAD_ERROR = LoadError::Directory.code();
                return Err(LoadError::Directory);
            }
            starts_at[part + 1] = starts_at[part] + count;
            sizes[part] = size;
        }
        if let Some(copy) = planned(id, parts) { first = copy; }
        let scratch = if let Some(words) = sector {
            words.as_mut_ptr()
        } else {
            let end = CURSOR + SECTOR_WORDS;
            if end > ASSET_CEILING {
                OOT_LOAD_ERROR = LoadError::Arena.code();
                return Err(LoadError::Arena);
            }
            OOT_ARENA_HIGH_WATER_WORDS = OOT_ARENA_HIGH_WATER_WORDS.max(end); #[cfg(feature = "devram")] dev::note(end);
            ARENA.as_mut_ptr().add(CURSOR)
        };
        let lba = WORLD_PACK_LBA + first;
        // A test build's injected fault cuts the read after its first sector, as `read_sectors_checked` does.
        let fault = test_fault(lba);
        let total = if fault { 1 } else { starts_at[parts.min(4)].min(window.1) };
        #[cfg(feature = "consolediag")]
        crate::diag::mark(crate::diag::site::LOAD_IN);
        #[cfg(feature = "readlog")]
        log_read(lba, total);
        let mut i = window.0;
        let mut asked = 0;
        loop {
        let mut code = core_::client_attach();
        let mut starts = 1;
        // Asked for again, a read goes on at the sector that failed; after the last one only the Pause is asked for.
        if code == 0 && (i < total || asked == 0) {
            code = open_chunk(lba + i);
        }
        let mut refused = false;
        while code == 0 && i < total {
            let part = if i >= starts_at[3] && parts > 3 { 3 } else if i >= starts_at[2] && parts > 2 { 2 } else if i >= starts_at[1] { 1 } else { 0 };
            #[cfg(oot_chunkfault)]
            if cut && part == 1 { break; }
            let (index, size) = (i - starts_at[part], sizes[part]);
            let dst = sink.place(part, index).unwrap_or(scratch);
            code = core_::stream_sector(dst);
            if code == 0 {
                sector_arrived(i);
                if !sink.take(part, index, core::slice::from_raw_parts(scratch, SECTOR_WORDS), size) {
                    refused = true;
                    break;
                }
                i += 1;
            } else if starts < 3 {
                // A fresh start at the sector that failed, from a proven Pause (the core's read retries the same way).
                starts += 1;
                let _ = core_::pause();
                code = core_::stream_open(lba + i, 0);
            }
        }
        let paused = pause_drive();
        core_::client_detach();
        #[cfg(feature = "cdfault")]
        if fault && code == 0 && paused == 0 {
            // The cut read ended on the core's Pause, as every read does.
            OOT_TEST_CD_PAUSE_PROVED = 1;
        }
        let result = if refused {
            Err(LoadError::Format)
        } else if (fault || cfg!(oot_chunkfault) && i < total) && code == 0 {
            Err(LoadError::Drive)
        } else if code != 0 {
            Err(core_error(code))
        } else if paused != 0 {
            Err(core_error(paused))
        } else {
            Ok(())
        };
        if result.is_ok() && i > window.0 && (*core::ptr::addr_of!(PLAN)).is_some() { NEXT_LBA = lba + i; }
        OOT_LOAD_ERROR = result.err().map_or(0, LoadError::code);
        #[cfg(feature = "consolediag")]
        if let Err(e) = result {
            crate::diag::note_load_error(e.code(), lba + i, code);
        }
        match result {
            Err(e) if !refused && !fault && !cfg!(oot_chunkfault) && read_again(e, &mut asked) => {}
            _ => return result,
        }
        }
    }
}

// ── Development RAM (feature `devram`) ───────────────────────────────────────
//
// A development board's 8 MB (the emulator's `devkit-ram` build): the arena moves above the retail
// 2 MB, so a feature can run before it fits. Never a shipping configuration, and a retail console or
// a 2 MB emulator stops at the first arena use (the probe below). Everything above this block is
// line-for-line what the 2 MB build compiles, so its image does not change.

#[cfg(all(feature = "devram", feature = "emulator-telemetry"))]
compile_error!("devram and emulator-telemetry are separate configurations");

/// The development arena: 494 K words (2,023,424 B) from DEV_ARENA_START, 0x80200000 plus the offset that puts its end where
/// this link's 2 MB arena ends modulo 4 KB (game/build.rs `dev_arena_start`, set by tools/qualified/build-disc.sh), so owner
/// images, which hang from the arena end, alias resident code in the I-cache as they do in the 2 MB build.
#[cfg(feature = "devram")]
const ARENA_WORDS: usize = DEV_ARENA_WORDS;
#[cfg(feature = "devram")]
pub const DEV_ARENA_START: usize = include!(concat!(env!("OUT_DIR"), "/dev_arena_start.rs"));
/// The arena's base as a plain address, not a link symbol: owner images inline arena accesses, and the image packer
/// accepts a cold image's relocation only to its own or a resident section, which an address above 2 MB is not.
#[cfg(feature = "devram")]
struct DevArena;
#[cfg(feature = "devram")]
impl DevArena {
    #[inline(always)]
    fn as_mut_ptr(&self) -> *mut u32 {
        DEV_ARENA_START as *mut u32
    }
}
#[cfg(feature = "devram")]
const ARENA: DevArena = DevArena;
#[cfg(feature = "devram")]
pub const DEV_ARENA_WORDS: usize = 494 * 1024;
/// The 2 MB build's arena (the ordinary `ARENA_WORDS` above).
#[cfg(feature = "devram")]
pub const SHIP_ARENA_WORDS: usize = 272 * 1024 + 244;

#[cfg(feature = "devram")]
mod dev {
    use super::{ARENA_WORDS, ASSET_CEILING, SHIP_ARENA_WORDS};

    /// Most bytes the 2 MB build would have been short by at one arena use since boot (assets and the code
    /// workspace with its scene table together): 0 while everything still fits the shipping arena.
    #[no_mangle]
    pub static mut OOT_DEV_ARENA_OVER_BYTES: u32 = 0;
    /// `OOT_SCENE_ID` when [`OOT_DEV_ARENA_OVER_BYTES`] last grew.
    #[no_mangle]
    pub static mut OOT_DEV_ARENA_OVER_SCENE: u32 = 0;
    static mut PROBED: bool = false;
    static mut PROBE: u32 = 0;

    /// `top`: the first arena word past an allocation about to be made, under the current ceiling. The 2 MB build has
    /// the same workspace and scene table at the end of an arena `ARENA_WORDS - SHIP_ARENA_WORDS` smaller.
    pub fn note(top: usize) {
        unsafe {
            if !PROBED {
                require_8mb();
                PROBED = true;
            }
            let ship_ceiling = ASSET_CEILING.saturating_sub(ARENA_WORDS - SHIP_ARENA_WORDS);
            let over = (top.saturating_sub(ship_ceiling) * 4) as u32;
            if over > OOT_DEV_ARENA_OVER_BYTES {
                OOT_DEV_ARENA_OVER_BYTES = over;
                OOT_DEV_ARENA_OVER_SCENE = crate::OOT_SCENE_ID;
            }
        }
    }

    /// Stop unless RAM is 8 MB: on 2 MB the word 2 MB above a resident static is that static (the mirror), and the
    /// arena would overwrite the kernel and the program.
    #[inline(never)]
    fn require_8mb() {
        unsafe {
            let low = core::ptr::addr_of_mut!(PROBE);
            let high = (low as usize + 0x20_0000) as *mut u32;
            core::ptr::write_volatile(low, 0x5A5A_A5A5);
            core::ptr::write_volatile(high, 0xA5A5_5A5A);
            let mirrored = core::ptr::read_volatile(low) != 0x5A5A_A5A5;
            core::ptr::write_volatile(low, 0);
            if mirrored {
                crate::tty::println("FATAL: devram build on 2 MB RAM (needs the emulator's devkit-ram build)");
                loop {}
            }
        }
    }
}
