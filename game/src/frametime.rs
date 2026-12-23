//! Gameplay frame pacing at OoT's real update rate.
//!
//! The release game runs its main loop every `R_UPDATE_RATE = 3` VBlanks, i.e. 20 Hz (`game.c`; the
//! same constant the title cutscene port already honours). Every speed, gravity, lerp step and
//! animation rate in `z_player.c` / `z_camera.c` is defined per one of those ticks, so the port ticks
//! the world at that rate rather than once per rendered frame.
//!
//! The clock is the SDK's `psx_tick::FixedClock` on the VBlank IRQ count ([`crate::vbl::count`]). A
//! frame that overruns its budget makes the next frame run the missed ticks before it draws (up to
//! [`MAX_CATCH_UP`]), so game time stays at 20 Hz while the picture updates slower; the N64 instead
//! slows the whole game down when it cannot keep up. Past the cap the clock drops the rest of the debt
//! instead of paying it back, so a long stall (a room load) cannot snowball into ever longer frames.
//!
//! Timer 1 is still used, in HBlank mode, as a second clock for the music sequencer and the cutscene
//! pacer ([`clock`], [`music_updates`]); it is independent of the game clock.

use psx_io::timers::{self, Timer};
use psx_tick::{FixedClock, TickConfig, TickRate};

use crate::vbl;

/// HBlanks per NTSC field (scanlines, `psx_hw` display timing).
const HBLANKS_PER_VBLANK: u32 = 263;
/// `R_UPDATE_RATE`: VBlanks per game tick.
const VBLANKS_PER_TICK: u16 = 3;
/// The pause menu runs at `R_UPDATE_RATE = 2`, independently of the frozen world.
const VBLANKS_PER_PAUSE_TICK: u16 = 2;

/// Timer 1 mode: clock source = HBlank (bit 8), free-running (no sync, no
/// reset on target, no IRQ).
const TIMER1_MODE_HBLANK_FREE: u16 = 0x0100;

/// Timer 1 is running as the HBlank clock (set up once, see [`start_clock`]).
static mut CLOCK_ON: bool = false;
/// Timer 1 reading at the previous [`music_updates`] call, and the HBlanks that
/// call did not yet turn into a whole step.
static mut MUSIC_LAST: u16 = 0;
static mut MUSIC_REM: u32 = 0;

/// Most simulation ticks one rendered frame may run. A frame that overran by more than this resyncs
/// the clock instead of paying the rest back.
pub const MAX_CATCH_UP: u32 = 8;

/// Run extra simulation ticks after a slow frame, so game time keeps its real-time 20 Hz while the
/// picture updates slower. Retail does not do this: `Graph_Update` runs the game once per frame at
/// `R_UPDATE_RATE` 3 (`game.c:494`) and the scheduler holds each framebuffer for `updateRate`
/// retraces (`sched.c:89`, `graph.c:337`), so a late frame slows the original down. The port keeps
/// game speed real-time on purpose (a deliberate difference from retail, by the project owner):
/// walking, Navi and the music must not drag when the renderer is slow. The catch-up count
/// multiplies the per-tick simulation cost, which is why that cost is what to cut.
///
/// The `lockstep` feature runs exactly one tick per frame like retail. It exists only so the gate can
/// capture the accepted `kokiri-start-settled-semantic` golden at gameplay frame 80 exactly: under
/// catch-up the published frame counter advances in bursts and skips frames, so which frame a
/// capture lands on depends on the render speed. It is never a shipping configuration.
pub const CATCH_UP: bool = !cfg!(feature = "lockstep");

const GAME_CONFIG: TickConfig = TickConfig::new(TickRate::HZ20).with_cap(MAX_CATCH_UP as u16);
const PAUSE_CONFIG: TickConfig =
    TickConfig::new(TickRate::every_vblanks(VBLANKS_PER_PAUSE_TICK)).with_cap(MAX_CATCH_UP as u16);

static mut GAME: FixedClock = FixedClock::new(GAME_CONFIG, 0);
static mut PAUSE: FixedClock = FixedClock::new(PAUSE_CONFIG, 0);

/// Take over Timer 1 as a free-running HBlank counter. Idempotent: the music
/// clock starts it before the gameplay pacer does, and rewriting the mode would
/// zero the counter under the music's feet.
pub fn start_clock() {
    unsafe {
        if CLOCK_ON {
            return;
        }
        timers::set_mode(Timer::Timer1, TIMER1_MODE_HBLANK_FREE);
        timers::set_counter(Timer::Timer1, 0);
        MUSIC_LAST = timers::counter(Timer::Timer1);
        MUSIC_REM = 0;
        CLOCK_ON = true;
    }
}

/// Mark the current moment as the start of the first tick of both game clocks, forgetting any owed
/// time (after a load, a pause, anything that must not be caught up).
pub fn init() {
    start_clock();
    let now = vbl::count();
    unsafe {
        (*core::ptr::addr_of_mut!(GAME)).realign(now.wrapping_add(u32::from(VBLANKS_PER_TICK)));
        (*core::ptr::addr_of_mut!(PAUSE)).realign(now.wrapping_add(u32::from(VBLANKS_PER_PAUSE_TICK)));
    }
    #[cfg(feature = "gatelock")]
    lock::restart();
}

/// Whole 180 Hz sequencer updates (one third of a field, 263 HBlanks per field) of wall-clock time
/// since the last call, carrying the fraction to the next one. The music sequencer counts in these, so
/// its tempo follows the clock rather than how often anything is drawn or simulated: any number of
/// calls per frame, from none to many, sums to the same elapsed time. Timer 1 is 16 bits, so calls
/// must come within 65,535 HBlanks (about 4 seconds) of each other or the whole wraps are lost.
pub fn music_updates() -> u32 {
    unsafe {
        if !CLOCK_ON {
            return 0;
        }
        let now = timers::counter(Timer::Timer1);
        // 180 updates a second is 3 per field of 263 HBlanks: scale by 3 and divide by 263.
        let t = u32::from(now.wrapping_sub(MUSIC_LAST)) * 3 + MUSIC_REM;
        MUSIC_LAST = now;
        MUSIC_REM = t % HBLANKS_PER_VBLANK;
        t / HBLANKS_PER_VBLANK
    }
}

/// Advance the music by the time that has passed. Cheap when none has.
#[inline(never)]
pub fn pump_music() {
    #[cfg(feature = "consolediag")]
    crate::diag::mark(crate::diag::site::MUSIC_IN);
    crate::music::pump_fg();
    crate::music::tick_sfx();
    #[cfg(feature = "consolediag")]
    crate::diag::mark(crate::diag::site::MUSIC_OUT);
}

/// Block until the next game tick is due, then return how many ticks the frame should run: the whole
/// ticks that elapsed (at least 1) with [`CATCH_UP`], capped at [`MAX_CATCH_UP`], else always 1.
pub fn wait_tick() -> u32 {
    wait_ticks(unsafe { &mut *core::ptr::addr_of_mut!(GAME) }, VBLANKS_PER_TICK)
}

/// Original pause menu uses R_UPDATE_RATE=2, independently of the frozen world.
#[optimize(size)]
#[inline(never)] // a wait; three inlined copies in run_game
pub fn wait_pause_tick() -> u32 {
    wait_ticks(unsafe { &mut *core::ptr::addr_of_mut!(PAUSE) }, VBLANKS_PER_PAUSE_TICK)
}

#[cfg(not(feature = "gatelock"))]
#[inline(always)]
fn wait_ticks(clock: &mut FixedClock, vblanks_per_tick: u16) -> u32 {
    clock.end_frame();
    loop {
        // The idle spin keeps the music's note times within a field.
        pump_music();
        if clock.is_due(vbl::count()) {
            break;
        }
    }
    if !CATCH_UP {
        // One tick per frame like retail: take the due tick, forget the rest.
        let _ = clock.due(vbl::count());
        clock.realign(vbl::count().wrapping_add(u32::from(vblanks_per_tick)));
        return 1;
    }
    let mut run = 0;
    while clock.due(vbl::count()) {
        run += 1;
    }
    run
}

#[cfg(feature = "gatelock")]
#[inline(always)]
fn wait_ticks(clock: &mut FixedClock, vblanks_per_tick: u16) -> u32 {
    clock.end_frame();
    lock::frame(clock, vblanks_per_tick)
}

/// `gatetrace`: where the frame's time goes, in HBlanks (Timer 1, 2,172 cycles each). The frame is partitioned into
/// buckets by a "current bucket" that the main loop switches at section boundaries ([`phase::set`]) and that a scene
/// actor lease switches to its own buckets ([`phase::enter`] / [`phase::leave`]), so the buckets add up to the frame
/// and none counts twice. Printed after the frame's `GL` line as `GT <frame> <bucket 0> .. <bucket 33> <room tex prims> <room flat> <skeleton tex> <skeleton flat> <leases in the simulation half> <leases in the render half>` (hex).
///
/// Buckets: 0 simulation outside leases, 1 present step (GPU wait, HUD draw, flip), 2 sky and camera setup, 3 room
/// (begin + render), 4 actors and Link (main loop part), 5 flush and overlay setup, 6 / 7 lease glue (admission,
/// import patching, I-cache flushes) in the simulation / render half, 8 + n and 21 + n the body of a lease whose first
/// request is scene n (Forest, Shop, Dungeon, Mode, Player, Treemouth, Box, Karebaba, TreasureLight, Camera,
/// CollisionEngine, PlayerAction, Hud) in the simulation / render half. The halves split at the present step.
#[cfg(feature = "gatetrace")]
pub mod phase {
    use super::{timers, Timer};
    pub const BUCKETS: usize = 42;
    pub const SIM: usize = 0;
    pub const PRESENT: usize = 1;
    pub const SKY: usize = 2;
    pub const ROOM: usize = 3;
    pub const ACTORS: usize = 4;
    pub const FLUSH: usize = 5;
    const GLUE: usize = 6;
    const BODY: usize = 8;
    /// First of the extra owner buckets (scenes 13..=16: Skulltula, Skullwall, Door, Gohma), simulation half then render half.
    const EXTRA: usize = 34;
    static mut ACC: [u32; BUCKETS] = [0; BUCKETS];
    /// Leases made this frame, simulation half and render half.
    static mut LEASES: [u32; 2] = [0; 2];
    static mut CUR: usize = SIM;
    static mut LAST: u16 = 0;
    /// Past the present step: leases now count toward the render half.
    static mut RENDER_HALF: bool = false;
    #[inline(always)]
    fn now() -> u16 {
        timers::counter(Timer::Timer1)
    }
    /// Charge the time since the last switch to the current bucket, then make `k` current.
    #[inline(always)]
    pub fn set(k: usize) {
        let t = now();
        // SAFETY: single-threaded.
        unsafe {
            ACC[CUR] += u32::from(t.wrapping_sub(LAST));
            LAST = t;
            CUR = k;
            if k == PRESENT {
                RENDER_HALF = true;
            }
        }
    }
    /// A lease starts (its glue is charged first); returns the bucket to give back to [`leave`].
    #[inline(always)]
    pub fn enter_lease() -> usize {
        // SAFETY: single-threaded.
        let prev = unsafe { CUR };
        unsafe { LEASES[RENDER_HALF as usize] += 1 };
        set(GLUE + unsafe { RENDER_HALF } as usize);
        prev
    }
    /// The lease's callback starts: its body is charged to scene `scene`. The buckets name the 13 owners up to Hud; the Deku Tree's
    /// Skulltula, Skullwalltula and Door owners (scenes 13 and up) share the Hud bucket, which is idle inside the tree's own leases.
    #[inline(always)]
    pub fn enter_body(scene: usize) -> usize {
        // SAFETY: single-threaded.
        let prev = unsafe { CUR };
        let half = unsafe { RENDER_HALF } as usize;
        set(if scene >= 13 { EXTRA + (scene - 13).min(3) + 4 * half } else { BODY + scene + 13 * half });
        prev
    }
    #[inline(always)]
    pub fn leave(prev: usize) {
        set(prev);
    }
    /// A new frame begins: zero the buckets, charge the simulation bucket.
    pub(super) fn start() {
        // SAFETY: single-threaded.
        unsafe {
            ACC = [0; BUCKETS];
            LEASES = [0; 2];
            CUR = SIM;
            RENDER_HALF = false;
            LAST = now();
        }
    }
    /// The frame ends: the buckets, with the open interval charged.
    pub(super) fn finish() -> [u32; BUCKETS] {
        set(FLUSH);
        // SAFETY: single-threaded.
        unsafe { ACC }
    }
    pub(super) fn leases() -> [u32; 2] {
        // SAFETY: single-threaded.
        unsafe { LEASES }
    }
}

/// `gatelock`: deterministic frames for the journey gate. Test-only; the shipping build never has it.
///
/// The game normally ticks by elapsed time ([`wait_ticks`]): a frame that took longer owes more ticks, and
/// a journey's pad input (which the gate changes on VBlank boundaries) lands on whichever tick the render
/// speed happens to put at the next pad read. Every perf change therefore moved a route's trajectory.
/// Here the simulation owes exactly one tick per frame, whatever the frame cost, and the pad is read on a
/// fixed grid of the absolute VBlank count, so which tick sees an input is a function of the route alone:
///
///  * The clock is fed its own deadline ([`FixedClock::next_due`]), the seam's way of saying "exactly one
///    tick is owed now". No catch-up, no dropped time.
///  * A frame ends on the next multiple of `PERIOD` VBlanks. A pad hold of `k * PERIOD` VBlanks is
///    therefore read by exactly `k` frames at any phase, and a hold released by a RAM condition (the gate
///    checks every VBlank, the frame's state is published at the end of its tick) is released before the
///    next read. A frame that outruns `PERIOD` is counted in `OOT_GATE_LOCK` and ends on the next grid
///    point: a route that must stay deterministic checks the counter at its checkpoints.
///  * Every frame folds the published state of the tick just run into a hash chain (`OOT_GATE_LOCK`).
///    Two builds that play the same route have the same chain after every tick; with `gatetrace` each tick
///    is also printed (`GL <frame> <chain> <busy VBlanks>`) so the first divergent tick can be found.
#[cfg(feature = "gatelock")]
mod lock {
    use super::{pump_music, vbl, FixedClock};

    /// Parse a decimal build-time override (`OOT_GATE_PERIOD`), else `default`.
    const fn env_u32(text: Option<&str>, default: u32) -> u32 {
        let Some(text) = text else { return default };
        let bytes = text.as_bytes();
        let mut value = 0u32;
        let mut i = 0;
        while i < bytes.len() {
            value = value * 10 + (bytes[i] - b'0') as u32;
            i += 1;
        }
        value
    }

    /// VBlanks per frame. Must exceed the slowest frame of any journey (see `OOT_GATE_LOCK[5]`).
    pub const PERIOD: u32 = env_u32(option_env!("OOT_GATE_PERIOD"), 20);
    /// Simulation ticks per frame (`OOT_GATE_TICKS`). A route played at 1 and at 2 shows whatever depends on the length of a frame.
    const TICKS_PER_FRAME: u32 = env_u32(option_env!("OOT_GATE_TICKS"), 1);
    const _: () = assert!(PERIOD >= 2 && TICKS_PER_FRAME >= 1);

    fn ticks_per_frame() -> u32 {
        #[cfg(feature = "ticktest")]
        { crate::tick_lab::ticks() }
        #[cfg(not(feature = "ticktest"))]
        TICKS_PER_FRAME
    }

    const SEED: u32 = 0x811C_9DC5;

    /// Gate-visible receipt, words: version, period, frames, hash chain, late frames (outran `PERIOD`),
    /// slowest frame in VBlanks, last frame in VBlanks, ticks.
    #[no_mangle]
    pub static mut OOT_GATE_LOCK: [u32; 8] = [1, PERIOD, 0, SEED, 0, 0, 0, 0];
    /// The grid point at which the running frame began.
    static mut FRAME_AT: u32 = 0;

    /// Fold `len` words from `at` into the chain. One out-of-line loop keeps the resident code small.
    #[inline(never)]
    unsafe fn words(chain: u32, at: *const u32, len: usize) -> u32 {
        let mut hash = psx_pack::WordFnv32::from_state(chain);
        hash.update_raw(at, len);
        hash.finish()
    }

    #[inline(never)]
    unsafe fn halves(mut chain: u32, at: *const i16, len: usize) -> u32 {
        let mut i = 0;
        while i < len {
            chain = (chain ^ core::ptr::read_volatile(at.add(i)) as u32).wrapping_mul(0x0100_0193);
            i += 1;
        }
        chain
    }

    /// The simulation state the journeys observe, as published at the end of the last tick.
    fn state_hash(mut chain: u32) -> u32 {
        macro_rules! fold {
            ($($s:expr),*) => {$(
                let at = core::ptr::addr_of!($s);
                chain = words(chain, at.cast::<u32>(), core::mem::size_of_val(&*at) / 4);
            )*};
        }
        // SAFETY: single-threaded reads of plain statics the game loop wrote at the end of its tick.
        unsafe {
            fold!(
                crate::OOT_PLAYER_POS, crate::OOT_SCENE_ID, crate::OOT_CAMERA_YAW, crate::OOT_GRASS_CUTS,
                crate::OOT_LAST_ENTRANCE, crate::OOT_EXIT_CONTACTS, crate::OOT_SCENE_HANDOFFS,
                crate::OOT_SWORD_STATE, crate::OOT_CHEST_STATE, crate::OOT_SHOP_STATE,
                crate::OOT_CRAWL_STATE, crate::OOT_PAUSE_STATE, crate::OOT_MESSAGE_STATE,
                crate::OOT_MIDO_FLAGS, crate::OOT_TREASURE_LIGHT_STATE, crate::OOT_MIDO_STATE,
                crate::OOT_BABA_STATE, crate::OOT_KEEPER_STATE
            );
            // The Deku Tree's enemies fold in only while some exist, so a route that never reaches them keeps
            // its chain.
            if core::ptr::read_volatile(core::ptr::addr_of!(crate::dekubaba_world::OOT_DEKU_BABA_STATE[0])) != 0 {
                fold!(crate::dekubaba_world::OOT_DEKU_BABA_STATE, crate::OOT_PLAYER_HEALTH);
            }
            if core::ptr::read_volatile(core::ptr::addr_of!(crate::skulltula_world::OOT_SKULLTULA_STATE[0])) != 0 {
                fold!(crate::skulltula_world::OOT_SKULLTULA_STATE);
            }
            if core::ptr::read_volatile(core::ptr::addr_of!(crate::skullwall_world::OOT_SKULLWALL_STATE[0])) != 0 {
                fold!(crate::skullwall_world::OOT_SKULLWALL_STATE);
            }
            // Link and the camera as published with the frame. The NPC draw count and the draw arrays
            // stay out: they are what happened to be drawn (streaming progress, culling), not simulation.
            let view = core::ptr::addr_of!(crate::OOT_GATE_STATE);
            chain = words(chain, core::ptr::addr_of!((*view).link).cast::<u32>(), 3);
            chain = halves(chain, core::ptr::addr_of!((*view).cam_r).cast::<i16>(), 9);
            chain = words(chain, core::ptr::addr_of!((*view).cam_t).cast::<u32>(), 3);
        }
        chain
    }

    extern "C" {
        /// First byte after the statics (linker symbol): everything above it down to the stack is free.
        static __bss_end: u8;
        /// The initial stack pointer the link wrote into the header (psoxide.ld's absolute symbol
        /// `STACK_INIT = RAM_BASE + RAM_SIZE - 0x100`): 0x801FFF00 for a stock link, 0x801FDF00 for a
        /// program hosted under the scene core (RAM_SIZE_OVERRIDE = 0x1FE000). Only its address is used.
        static STACK_INIT: u8;
    }
    /// What `paint` writes into the free RAM above the statics.
    const FILL: u32 = 0xA5C3_5A3C;
    /// Top of the RAM this program links for (`RAM_BASE + RAM_SIZE`, 0x100 above `STACK_INIT`): stack
    /// depth is counted down from here, so a hosted link reports its true depth, not one inflated by
    /// the core's window.
    fn ram_end() -> usize {
        // SAFETY: only the address of a linker symbol is taken.
        unsafe { core::ptr::addr_of!(STACK_INIT) as usize + 0x100 }
    }
    /// Stack depth receipt: bytes from the top of RAM to the deepest stack word written since [`paint`]
    /// (0 before it). The journeys assert it stays under the stack reserve the link guarantees
    /// (`STACK_RESERVE` in `build_layout.rs`): a stack that reaches the statics overwrites the runtime's
    /// own words (IRQ vectors, the VBlank count) and the game hangs.
    #[no_mangle]
    pub static mut OOT_STACK_DEPTH: u32 = 0;
    /// Frames since the last depth scan.
    static mut SCAN_AGE: u8 = 0;

    /// The free RAM between the statics and a KB below the stack pointer, as `(first, end)` byte addresses.
    fn free_ram() -> (usize, usize) {
        let here = 0u8;
        // SAFETY: only the address of a linker symbol and of a local is taken.
        let lo = unsafe { (core::ptr::addr_of!(__bss_end) as usize + 3) & !3 };
        (lo, (core::ptr::addr_of!(here) as usize - 1024) & !3)
    }

    /// Fill the free RAM with [`FILL`], once at the start of the game, before anything has run deep.
    #[inline(never)]
    pub fn paint() {
        let (lo, hi) = free_ram();
        let mut at = lo;
        while at < hi {
            // SAFETY: the words are free RAM below the stack pointer (checked by `free_ram`).
            unsafe { core::ptr::write_volatile(at as *mut u32, FILL) };
            at += 4;
        }
        // SAFETY: single-threaded.
        unsafe { OOT_STACK_DEPTH = (ram_end() - hi) as u32 };
    }

    /// Look for the deepest stack word written (a scan every 16 frames).
    #[inline(never)]
    fn scan() {
        // SAFETY: single-threaded.
        unsafe {
            SCAN_AGE = SCAN_AGE.wrapping_add(1);
            if SCAN_AGE & 15 != 0 || OOT_STACK_DEPTH == 0 {
                return;
            }
            let (lo, hi) = free_ram();
            let mut at = lo;
            while at < hi && core::ptr::read_volatile(at as *const u32) == FILL {
                at += 4;
            }
            OOT_STACK_DEPTH = OOT_STACK_DEPTH.max((ram_end() - at) as u32);
        }
    }

    /// Forget the running frame (after a load or any wait that is not a gameplay frame) and start the
    /// next frame on the grid point at or before now, so the load's own length is never a late frame.
    pub fn restart() {
        // SAFETY: single-threaded.
        unsafe { FRAME_AT = vbl::count() / PERIOD * PERIOD };
    }

    /// End the running frame on the grid and return the ticks it owes (always [`TICKS_PER_FRAME`]).
    #[optimize(size)]
    pub fn frame(clock: &mut FixedClock, vblanks_per_tick: u16) -> u32 {
        // SAFETY: single-threaded.
        unsafe {
            let receipt = &mut *core::ptr::addr_of_mut!(OOT_GATE_LOCK);
            let entered = vbl::count();
            #[cfg(feature = "gatetrace")]
            let buckets = super::phase::finish();
            let busy = entered.wrapping_sub(FRAME_AT);
            receipt[6] = busy;
            receipt[5] = receipt[5].max(busy);
            receipt[2] = receipt[2].wrapping_add(1);
            receipt[3] = state_hash(words(receipt[3], &receipt[2], 1));
            receipt[7] = clock.tick();
            scan();
            #[cfg(feature = "gatetrace")]
            {
                psx_rt::tty::print("GL ");
                psx_rt::tty::print_hex_u32(receipt[2]);
                psx_rt::tty::print(" ");
                psx_rt::tty::print_hex_u32(receipt[3]);
                psx_rt::tty::print(" ");
                psx_rt::tty::print_hex_u32(busy);
                psx_rt::tty::print("\n");
                psx_rt::tty::print("GT ");
                psx_rt::tty::print_hex_u32(receipt[2]);
                for b in buckets {
                    psx_rt::tty::print(" ");
                    psx_rt::tty::print_hex_u32(b);
                }
                for p in crate::room::prim_counts().into_iter().chain(super::phase::leases()) {
                    psx_rt::tty::print(" ");
                    psx_rt::tty::print_hex_u32(p);
                }
                psx_rt::tty::print("\n");
            }
            let mut due = FRAME_AT.wrapping_add(PERIOD);
            if (entered.wrapping_sub(due) as i32) > 0 {
                receipt[4] = receipt[4].wrapping_add(1);
                let rem = entered % PERIOD;
                due = if rem == 0 { entered } else { entered + (PERIOD - rem) };
            }
            while (vbl::count().wrapping_sub(due) as i32) < 0 {
                // The idle spin keeps the music's note times within a field.
                pump_music();
            }
            FRAME_AT = due;
            #[cfg(feature = "gatetrace")]
            super::phase::start();
        }
        // Feed the clock its own deadline: exactly TICKS_PER_FRAME ticks are owed, however long the frame was.
        let now = clock.next_due().wrapping_add((ticks_per_frame() - 1) * u32::from(vblanks_per_tick));
        let mut run = 0;
        while clock.due(now) {
            run += 1;
        }
        run
    }
}

/// Paint the free RAM for the stack-depth receipt (gate builds only).
#[cfg(feature = "gatelock")]
pub fn paint_stack() {
    lock::paint();
}

/// Timer 1 as a monotonic 32-bit HBlank count (263 a vblank), for pacing against the display.
/// Timer 1 is 16 bits, so it must be read at least once every 4 seconds; each cutscene beat reads
/// it every frame, and a first read after a long stall only loses the whole wraps before it.
pub fn clock() -> u32 {
    static mut LAST: u16 = 0;
    static mut ACC: u32 = 0;
    // SAFETY: single-threaded.
    unsafe {
        let now = timers::counter(Timer::Timer1);
        ACC = ACC.wrapping_add(now.wrapping_sub(LAST) as u32);
        LAST = now;
        ACC
    }
}
