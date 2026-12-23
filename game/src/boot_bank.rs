//! Title/file-select code occupies a protected arena prefix only before Play.

use crate::{boot_assets, env, intro, loader, menu, prm, room, skeleton, titlecam, tty, vbl};
use psx_gpu::{self as gpu, framebuf::FrameBuffer};

#[inline(always)]
fn require_live() {
    if !loader::boot_bank_live() {
        tty::println("FATAL: retired title code requested");
        loop {}
    }
}

#[cfg(feature = "menuonly")]
#[inline(never)]
#[link_section = ".text.oot_dispatch"]
pub fn init_menu() {
    require_live();
    boot_assets::init_menu();
}

#[cfg(not(feature = "skipfront"))]
#[inline(never)]
#[link_section = ".text.oot_dispatch"]
#[optimize(size)]
pub fn start_frontend(fb: &mut FrameBuffer) -> crate::save_startup::Startup {
    require_live();
    // The bank stays live for gameplay_init, which retires it.
    boot_assets::run_frontend(fb)
}

/// The gameplay start's one-shot uploads (HUD, shadows, Navi, hit marks, sound effects, font under skipfront, textbox), boot-bank
/// code, then the bank retires: run_game calls this once, after the front end and before the gameplay arena reset, so no
/// persistent asset is ever placed above the bank floor.
#[inline(never)]
#[link_section = ".text.oot_dispatch"]
pub fn gameplay_init() -> &'static Publications {
    require_live();
    // SAFETY: single-threaded; written once here, read-only afterwards.
    let publications = unsafe { boot_assets::gameplay_init(&mut *core::ptr::addr_of_mut!(PUBLICATIONS)) };
    // No return address or borrowed boot object remains in the retired bank.
    finish();
    publications
}

/// The consumers' publication table (`scene_actors::calls::publications`), built once by the boot bank's gameplay init and
/// borrowed by every `Consumer` (each held a 928 B copy). Zero bytes until then, so it lives in the dispatch padding.
pub type Publications = [Option<crate::scene_actors::consumer::Publication>; 31];
/// The table [`gameplay_init`] built (it runs before any consumer).
pub fn publications() -> &'static Publications {
    // SAFETY: written by `gameplay_init` before the first gameplay consumer; read-only afterwards.
    unsafe { (*core::ptr::addr_of!(PUBLICATIONS)).assume_init_ref() }
}
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
static mut PUBLICATIONS: core::mem::MaybeUninit<Publications> = core::mem::MaybeUninit::zeroed();

/// Read the WORLD.PAK directory (`loader::init`, boot-bank code): run_game calls this once, first, while the bank is live.
#[inline(never)]
#[link_section = ".text.oot_dispatch"]
pub fn init_loader() -> bool {
    require_live();
    loader::require(true);
    let read = loader::init();
    loader::require(false);
    read
}

#[inline(never)]
#[link_section = ".text.oot_dispatch"]
#[optimize(size)]
pub fn show_title(
    fb: &mut FrameBuffer,
    field: &prm::Prm,
    camera: Option<&titlecam::TitleCam>,
    horse: Option<&mut intro::TitleHorse>,
    link: Option<&skeleton::Skm>,
    environment: Option<&env::Env>,
    sky: Option<&env::Sky>,
) -> intro::IntroExit {
    require_live();
    let exit = intro::run(fb, field, camera, horse, link, environment, sky);
    gpu::draw_sync();
    exit
}

#[inline(never)]
#[link_section = ".text.oot_dispatch"]
pub fn show_menu(fb: &mut FrameBuffer) -> menu::MenuExit {
    require_live();
    let exit = menu::run(fb);
    gpu::draw_sync();
    exit
}

#[inline(never)]
#[link_section = ".text.oot_dispatch"]
#[optimize(size)]
pub fn show_files_menu(fb:&mut FrameBuffer,card:&mut crate::manual_save::GameCard,save:&mut crate::save::SaveContext)->menu::MenuExit {
    require_live();let exit=menu::run_files(fb,card,save);gpu::draw_sync();exit
}

/// Executed only after both bank entries have returned and VBlank is restored.
/// Drain old frames and DMA before the next arena reset can overwrite code.
pub fn finish() {
    room::flush_wait();
    gpu::draw_sync();
    if !loader::retire_boot_bank() {
        tty::println("FATAL: title bank has outstanding transfer");
        loop {}
    }
}
