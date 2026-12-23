//! OoT on the SDK's scene core (`psx-core`, scene-system CORE-ABI.md).
//!
//! The core is the CD owner every program on a disc shares; `__core_boot` puts it in its window
//! (0x801FDF00..0x801FFF00) before psx-rt's `_start`. OoT is one program with one scene and only
//! switches to itself, when game over returns to the title (`loader::return_to_title`).
//!
//! The disc base: OoT's reads go through psx-io's `SectorReader`, which already shifts every
//! program-relative LBA by `psx_io::disc_base` (WORLD.PAK at 1024 is member-relative). `_start`
//! takes that base from the same `$a1` the core records in the handoff block.

// The embedded core image and `__core_boot` (the link's entry, psoxide-core.ld): nothing in OoT
// calls into the crate, so name it for the link.
extern crate psx_core;

/// The SDK boot splash, once, from boot-only memory (psoxide-boot.ld lays this function in
/// `.boot`, and psx-splash places its own code and data there). It must return before anything
/// writes over `.boot`'s run range.
#[cfg(feature = "bootsplash")]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.boot_only.oot_splash")]
pub fn splash() {
    use psx_gpu::display::{DisplayConfig, DoubleBuffer, Resolution, VideoMode};
    let Some(peripherals) = psx_rt::Peripherals::take() else {
        return;
    };
    let mut gpu = psx_gpu::Gpu::new(
        peripherals.gpu_dma,
        DisplayConfig::new(VideoMode::Ntsc, Resolution::R320X240),
    );
    let mut buffers = DoubleBuffer::new(Resolution::R320X240);
    gpu.set_draw_area((0, 0), (319, 239));
    gpu.set_draw_offset((0, 0));
    psx_splash::show(
        &mut gpu,
        &mut buffers,
        "Built with PSoXide",
        psx_display::Brightness::DEFAULT,
        || crate::padtap::read_pad().buttons,
    );
}
