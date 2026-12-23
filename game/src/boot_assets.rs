//! One-shot frontend assets and flow. No call may survive bank retirement.

use crate::{
    boot_bank, env, font, hud, intro, loader, menu, prm, skeleton, skybox, stream, title, titlecam,
    tty, vram, CHUNK_ADULT_LINK, CHUNK_EPONA, CHUNK_FIELD, CHUNK_SFX, CHUNK_SKYBOX, CHUNK_TITLE,
    HUD_TEXTBOX_BLOB, SKY_BLOB,
};
use psx_gpu::framebuf::FrameBuffer;

#[repr(C, align(4))]
struct BootBytes<const N: usize>([u8; N]);

macro_rules! boot_bytes {
    ($name:ident, $path:expr) => {
        #[link_section = ".rodata.oot_boot_assets"]
        static $name: BootBytes<{ include_bytes!($path).len() }> =
            BootBytes(*include_bytes!($path));
    };
}

// font::init copies header/advances and retains no atlas pointer.
boot_bytes!(HEART, "../../data/textures/heart.ospr");
boot_bytes!(FONT_ATLAS, env!("OOT_BOOT_FONT"));

#[path = "../font_unpack.rs"]
mod font_unpack;

// Borrow the empty frontend arena before loading the field or after the
// skipfront uploads. No atlas bytes or decoder remain resident in gameplay.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
fn upload_font() {
    const LEN: usize = include_bytes!(env!("OOT_FONT_PATH")).len();
    const _: () = assert!(LEN % 8 == 0);
    let mark = loader::mark();
    let Ok(words) = loader::reserve_frontend_words(LEN / 4) else { loop {} };
    // SAFETY: the fresh, exclusive allocation covers LEN initialized bytes.
    let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), LEN) };
    if font_unpack::unpack(&FONT_ATLAS.0, bytes).is_none() || !font::init(bytes) {
        loop {}
    }
    loader::release(mark);
}

boot_bytes!(MOON, "../../data/textures/moon.ospr");
// The gameplay init's sprites: copied to VRAM by gameplay_init, never read again.
boot_bytes!(SHADOWS, "../../data/textures/shadows.ospr");
boot_bytes!(RUPEE_ICON, "../../data/textures/rupee_icon.ospr");
boot_bytes!(COUNTER_DIGITS, "../../data/textures/counter_digits.ospr");
// The heart quarters (708 B): a read of their own chunk (113) cost the first gameplay load two ticks.
boot_bytes!(HEALTH_PARTS, "../../data/textures/health.hrt");
// TitleCam and Env borrow only during run_frontend/show_title. Neither returns
// through the resident slot dispatch; gameplay uses separate scene metadata.
boot_bytes!(TITLE_CAMERA, "../../data/title.otcm");
boot_bytes!(TITLE_ENVIRONMENT, "../../data/scenes/spot00_title.oenv");
// The title script's own commands (light settings, logo flags, the music's fade, the destination; `--cs-script-of title`).
boot_bytes!(TITLE_SCRIPT, "../../data/title.ocs");

/// The title script's commands, read by the title loop (`intro::run`).
#[inline(always)]
pub fn title_script() -> Option<crate::cutscene::Commands<'static>> {
    crate::cutscene::Commands::new(&TITLE_SCRIPT.0)
}


#[cfg(feature = "menuonly")]
#[inline(never)]
#[link_section = ".text.oot_boot"]
pub fn init_menu() {
    loader::reset();
    upload_font();
    hud::init_textbox(HUD_TEXTBOX_BLOB);
    title::init_at(stream(CHUNK_TITLE), 256, 480);
}

/// All borrowed title assets remain live until this returns. Retirement is
/// performed by the resident caller after the drains.
#[cfg(not(feature = "skipfront"))]
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
pub fn run_frontend(fb: &mut FrameBuffer) -> crate::save_startup::Startup {
    loader::reset();
    upload_font();
    // Sound for the front end: the effects bank (it also takes over the SPU), the music clock, and
    // the title theme's bank. The game keeps all three running.
    let sfx_mark = loader::mark();
    crate::sfx::init(stream(CHUNK_SFX));
    loader::release(sfx_mark);
    crate::frametime::start_clock();
    crate::music::init();
    let field = match prm::Prm::new(stream(CHUNK_FIELD)) {
        Some(field) => field,
        None => {
            tty::println("FATAL: field PRM parse failed");
            loop {}
        }
    };
    vram::upload(&field);
    hud::init_textbox(HUD_TEXTBOX_BLOB);
    title::init_at(stream(CHUNK_TITLE), 256, 480);
    hud::init_moon(&MOON.0);
    let camera = titlecam::TitleCam::new(&TITLE_CAMERA.0);
    // Epona's skeleton and the workspace she is posed in each frame (`intro::TitleHorse`).
    let mut horse = crate::skin::PrmSkin::new(stream(CHUNK_EPONA)).and_then(|mut skin| {
        // Her rider's seat limb is read after every pose (`EnHorse_PostDraw`).
        skin.keep_limb(intro::EPONA_RIDER_LIMB);
        let ws = loader::reserve_frontend_words(skin.workspace_words()).ok()?;
        Some(intro::TitleHorse { skin, ws })
    });
    let link = skeleton::Skm::new(stream(CHUNK_ADULT_LINK));
    if let (Some(ref horse), Some(ref link)) = (&horse, &link) {
        vram::upload_title_actors(horse.skin.base(), link);
    }
    skybox::init(stream(CHUNK_SKYBOX));
    let environment = env::Env::new(&TITLE_ENVIRONMENT.0);
    let sky = env::Sky::new(SKY_BLOB);
    // Read once before the first title note. Re-reading after File Select
    // would lose session-only edits when the card could not be written.
    let mut card = crate::manual_save::game_card();
    crate::brightness::load(&mut card);
    loop {
        crate::music::play(crate::music::Cue::Title);
        let intro::IntroExit::Start = boot_bank::show_title(
            fb,
            &field,
            camera.as_ref(),
            horse.as_mut(),
            link.as_ref(),
            environment.as_ref(),
            sky.as_ref(),
        );
        crate::music::play(crate::music::Cue::FileSelect);
        let startup = match boot_bank::show_files_menu(fb,&mut card,unsafe{&mut crate::SAVE_CONTEXT}) {
            menu::MenuExit::Loaded(startup)=>startup,
            menu::MenuExit::NewGame(slot)=>crate::save_startup::Startup::new_file(slot,None),
        };
        // The file is chosen: the file select's music ends with the menu.
        crate::music::stop_now();
        if startup.entrance.is_none() {
            // A new game: the prologue plays its own music (or none) before Kokiri Forest's starts.
            crate::music::hold_scene();
        }
        return startup;
    }
}

/// One-shot uploads at the gameplay start. Every read is released before it returns and every upload is a copy (VRAM, SPU, or
/// owned packet words), so nothing borrows the bank after `boot_bank::finish`. The textbox blob is resident (`draw_textbox`
/// keeps it).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.oot_boot"]
pub fn gameplay_init(
    publications: &'static mut core::mem::MaybeUninit<boot_bank::Publications>,
) -> &'static boot_bank::Publications {
    // Nothing the front end read is used again: start the uploads at the bank floor.
    loader::reset();
    loader::plan_begin(0xFE, 0xFE); // the six chunks below read back to back from their plan copy (scenes/load-plans.txt)
    let upload = |chunk: u32, f: fn(&[u8])| {
        let mark = loader::mark();
        f(stream(chunk));
        loader::release(mark);
    };
    hud::init(&HEART.0);
    hud::init_rupee(&RUPEE_ICON.0, &COUNTER_DIGITS.0);
    upload(crate::CHUNK_HUD_BUTTONS, hud::init_buttons);
    upload(crate::CHUNK_ITEM_ICONS, hud::init_item_icons);
    upload(crate::CHUNK_MINIMAP, crate::minimap::init);
    crate::room::fx::init(&SHADOWS.0);
    upload(crate::CHUNK_NAVI_FX, crate::room::fx::init_navi);
    upload(crate::CHUNK_HIT_MARK, crate::room::fx::init_hit_marks);
    // sfx::init keeps only copied SPU descriptors and waits for the upload.
    let mark = loader::mark();
    crate::sfx::init(stream(CHUNK_SFX));
    loader::release(mark);
    // main loads Link, the three rooms and collision next on this same plan.
    // The heart quarters go up with the full heart's row (`hud::init_health_parts`: HUD texels 32..95, which nothing else takes).
    if !hud::init_health_parts(&HEALTH_PARTS.0, &HEART.0) {
        loop {}
    }
    #[cfg(feature = "skipfront")]
    upload_font();
    hud::init_textbox(HUD_TEXTBOX_BLOB);
    // SAFETY: the descriptors and call tables are this runtime's own resident statics (`calls::publications`).
    publications.write(unsafe { crate::scene_actors::calls::publications() })
}
