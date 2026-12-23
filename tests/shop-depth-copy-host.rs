//! Actual Background command ordering with hardware I/O recorded on the host.
//! This checks the GPU boundary, not rasterization or hardware parity.
extern crate self as psx_gpu;
extern crate self as psx_vram;
extern crate self as psx_hw;
extern crate self as psx_io;

use std::cell::RefCell;
thread_local! { static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) }; }
#[derive(Debug, PartialEq)]
enum Event { Idle, Ready, Word(u32), Upload(u16, u16, u16, u16) }
fn record(event: Event) { EVENTS.with(|events| events.borrow_mut().push(event)); }
pub fn wait_idle() { record(Event::Idle); }
pub mod framebuf {
    pub struct FrameBuffer { pub drawing: u8 }
    impl FrameBuffer {
        pub fn buffer_y(&self, index: u8) -> u16 { if index == 0 { 0 } else { 256 } }
    }
}
pub struct VramRect { x: u16, y: u16, w: u16, h: u16 }
impl VramRect {
    pub fn new(x: u16, y: u16, w: u16, h: u16) -> Self { Self { x, y, w, h } }
}
pub fn upload_bytes(rect: VramRect, _: &[u8]) {
    record(Event::Upload(rect.x, rect.y, rect.w, rect.h));
}
pub mod gpu {
    pub fn wait_command_ready() { super::record(super::Event::Ready); }
    pub fn write_command(word: u32) { super::record(super::Event::Word(word)); }
    pub mod gp0 {
        pub const COPY_VRAM_TO_VRAM: u32 = 0x8000_0000;
        pub const CLEAR_CACHE: u32 = 0x0100_0000;
        pub fn mask_bit(set: bool, check: bool) -> u32 {
            0xE600_0000 | u32::from(set) | (u32::from(check) << 1)
        }
    }
}
#[path = "../game/src/bg.rs"]
mod bg;

#[test]
fn copies_current_draw_buffer_after_drain_and_restores_texture_state() {
    let mut bytes = vec![0u8; 8 + 320 * 240 * 2];
    bytes[..4].copy_from_slice(b"OBG1");
    bytes[4..6].copy_from_slice(&320u16.to_le_bytes());
    bytes[6..8].copy_from_slice(&240u16.to_le_bytes());
    let background = bg::Background::new(&bytes).unwrap();
    for drawing in [0, 1] {
        EVENTS.with(|events| events.borrow_mut().clear());
        background.capture_panorama_proxy(&framebuf::FrameBuffer { drawing });
        let words = [0xE600_0001, 0x8000_0000, if drawing == 0 { 0 } else { 256 << 16 },
            320, 320 | (240 << 16), 0xE600_0000, 0x0100_0000];
        let mut expected = vec![Event::Idle];
        for word in words { expected.extend([Event::Ready, Event::Word(word)]); }
        expected.push(Event::Idle);
        EVENTS.with(|events| assert_eq!(*events.borrow(), expected));
        // The original borrowed image remains available for the fixed view.
        EVENTS.with(|events| events.borrow_mut().clear());
        background.upload_proxy_texture();
        background.draw(&framebuf::FrameBuffer { drawing });
        EVENTS.with(|events| assert_eq!(*events.borrow(), [
            Event::Upload(320, 0, 320, 240),
            Event::Upload(0, if drawing == 0 { 0 } else { 256 }, 320, 240),
        ]));
    }
}
