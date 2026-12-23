//! Windowless libretro capture of the user's unmodified N64 retail ROM.
//! Only software video callbacks are accepted. A hardware context request
//! makes the run fail instead of silently capturing a desktop window.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::{Mutex, OnceLock};

#[path = "pilot.rs"]
mod pilot;

#[cfg(target_arch = "aarch64")]
std::arch::global_asm!(".globl _retail_log\n_retail_log:\nret");
#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(".globl _retail_log\n_retail_log:\nret");
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
compile_error!("retail-capture logger shim supports macOS arm64 and x86_64 only");

const RTLD_NOW: c_int = 2;
const GET_SYSTEM_DIRECTORY: c_uint = 9;
const SET_PIXEL_FORMAT: c_uint = 10;
const GET_VARIABLE: c_uint = 15;
const SET_VARIABLES: c_uint = 16;
const GET_VARIABLE_UPDATE: c_uint = 17;
const GET_SAVE_DIRECTORY: c_uint = 31;
const GET_LOG_INTERFACE: c_uint = 27;
const GET_CORE_OPTIONS_VERSION: c_uint = 52;
const SET_HW_RENDER: c_uint = 14;
const DEVICE_JOYPAD: c_uint = 1;
const DEVICE_ANALOG: c_uint = 5;
const PIXEL_XRGB8888: c_int = 1;
const EXPECTED_ROM_SHA256: &str =
    "49acd3885f13b0730119b78fb970911cc8aba614fe383368015c21565983368d";

#[link(name = "System")]
unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn retail_log(level: c_int, format: *const c_char, ...);
}

#[repr(C)]
struct Variable {
    key: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct GameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

#[repr(C)]
struct LogCallback {
    log: unsafe extern "C" fn(c_int, *const c_char, ...),
}

#[repr(C)]
#[derive(Default)]
struct Geometry {
    base_width: c_uint,
    base_height: c_uint,
    max_width: c_uint,
    max_height: c_uint,
    aspect_ratio: f32,
}

#[repr(C)]
#[derive(Default)]
struct Timing {
    fps: f64,
    sample_rate: f64,
}

#[repr(C)]
#[derive(Default)]
struct AvInfo {
    geometry: Geometry,
    timing: Timing,
}

struct RawFrame {
    data: Vec<u8>,
    width: c_uint,
    height: c_uint,
    pitch: usize,
    source_frame: u64,
}

fn checked_frame_bytes(width: c_uint, height: c_uint, pitch: usize) -> Result<usize, String> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(format!("invalid video dimensions {width}x{height}"));
    }
    let min_pitch = (width as usize).checked_mul(4).ok_or("pitch overflow")?;
    if pitch < min_pitch || pitch > 65536 {
        return Err(format!("invalid video pitch {pitch} for width {width}"));
    }
    let bytes = pitch
        .checked_mul(height as usize)
        .ok_or("frame size overflow")?;
    if bytes > 64 * 1024 * 1024 {
        return Err(format!("video frame too large: {bytes}"));
    }
    Ok(bytes)
}

fn rgb_from_xrgb8888(raw: &RawFrame) -> Result<(Vec<u8>, usize), String> {
    let bytes = checked_frame_bytes(raw.width, raw.height, raw.pitch)?;
    if raw.data.len() != bytes {
        return Err("video buffer length does not match geometry".into());
    }
    let mut rgb = Vec::with_capacity(raw.width as usize * raw.height as usize * 3);
    let mut distinct = [false; 256];
    for row in 0..raw.height as usize {
        for x in 0..raw.width as usize {
            let p = &raw.data[row * raw.pitch + x * 4..][..4];
            // XRGB8888 is native endian. macOS arm64 stores B,G,R,X bytes.
            rgb.extend_from_slice(&[p[2], p[1], p[0]]);
            distinct[p[0] as usize] = true;
            distinct[p[1] as usize] = true;
            distinct[p[2] as usize] = true;
        }
    }
    Ok((rgb, distinct.iter().filter(|&&v| v).count()))
}

fn duplicate_age(requested: u64, raw: &RawFrame) -> Result<u64, String> {
    requested
        .checked_sub(raw.source_frame)
        .ok_or("video source is after requested frame".into())
}

#[derive(Clone)]
struct Press {
    first: u64,
    end: u64,
    button: c_uint,
}

#[derive(Clone)]
struct Stick {
    first: u64,
    end: u64,
    x: i16,
    y: i16,
}

struct State {
    frame: u64,
    /// `--wav-from F --wav-to T`: the core's audio from VI frame F through T, interleaved stereo.
    audio_window: Option<(u64, u64)>,
    audio: Vec<i16>,
    requested: Vec<u64>,
    out: PathBuf,
    dir: CString,
    options: Vec<(CString, CString)>,
    advertised: Vec<(String, Vec<String>)>,
    queried: Vec<(String, String)>,
    presses: Vec<Press>,
    sticks: Vec<Stick>,
    /// Buttons and stick the pilot script holds on this frame.
    pilot_mask: u32,
    pilot_stick: Option<(i16, i16)>,
    pixel_format: c_int,
    frames_written: Vec<u64>,
    hw_requested: bool,
    unsupported_format: bool,
    nonblack_frames: Vec<u64>,
    frame_records: Vec<(u64, u64, u64, usize)>,
    last_raw: Option<RawFrame>,
    last_dimensions: (c_uint, c_uint),
    av_info: Option<AvInfo>,
    errors: Vec<String>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> &'static Mutex<State> {
    STATE.get().expect("state initialized before core")
}

fn cstr(s: &str) -> CString {
    CString::new(s).expect("no NUL in argument")
}

fn parse_press(s: &str) -> Result<Press, String> {
    let v: Vec<_> = s.split(':').collect();
    if v.len() != 3 {
        return Err(format!("bad press {s}; use frame:button:hold"));
    }
    let first: u64 = v[0].parse().map_err(|_| format!("bad frame in {s}"))?;
    let button = match v[1].to_ascii_lowercase().as_str() {
        "b" => 0,
        "y" => 1,
        "select" => 2,
        "start" => 3,
        "up" => 4,
        "down" => 5,
        "left" => 6,
        "right" => 7,
        "a" => 8,
        "x" => 9,
        "l" => 10,
        "r" => 11,
        "l2" => 12,
        "r2" => 13,
        _ => return Err(format!("bad button in {s}")),
    };
    let hold: u64 = v[2].parse().map_err(|_| format!("bad hold in {s}"))?;
    if hold == 0 {
        return Err("hold must be positive".into());
    }
    let end = first
        .checked_add(hold)
        .ok_or_else(|| format!("press frame/hold overflow in {s}"))?;
    Ok(Press { first, end, button })
}

fn parse_stick(s: &str) -> Result<Stick, String> {
    let v: Vec<_> = s.split(':').collect();
    if v.len() != 4 {
        return Err(format!("bad stick {s}; use frame:x:y:hold"));
    }
    let first: u64 = v[0].parse().map_err(|_| format!("bad frame in {s}"))?;
    let x: i16 = v[1].parse().map_err(|_| format!("bad stick X in {s}"))?;
    let y: i16 = v[2].parse().map_err(|_| format!("bad stick Y in {s}"))?;
    let hold: u64 = v[3].parse().map_err(|_| format!("bad hold in {s}"))?;
    if hold == 0 {
        return Err("stick hold must be positive".into());
    }
    let end = first.checked_add(hold).ok_or("stick frame/hold overflow")?;
    Ok(Stick { first, end, x, y })
}

unsafe extern "C" fn environment(cmd: c_uint, data: *mut c_void) -> bool {
    let mut s = state().lock().unwrap();
    match cmd {
        GET_CORE_OPTIONS_VERSION => {
            // Version zero makes the core publish the legacy option table.
            unsafe {
                *(data as *mut c_uint) = 0;
            }
            true
        }
        SET_VARIABLES => {
            let mut entry = data as *const Variable;
            loop {
                let var = unsafe { &*entry };
                if var.key.is_null() {
                    break;
                }
                let key = unsafe { CStr::from_ptr(var.key) };
                if !var.value.is_null() {
                    let raw = unsafe { CStr::from_ptr(var.value) }.to_string_lossy();
                    if let Some(values) = raw.split_once(';') {
                        let allowed: Vec<String> =
                            values.1.trim().split('|').map(str::to_owned).collect();
                        s.advertised
                            .push((key.to_string_lossy().into_owned(), allowed.clone()));
                        if !s.options.iter().any(|(k, _)| k.as_c_str() == key) {
                            if let Some(default) = allowed.first() {
                                s.options
                                    .push((cstr(&key.to_string_lossy()), cstr(default)));
                            }
                        }
                    }
                }
                entry = unsafe { entry.add(1) };
            }
            true
        }
        GET_VARIABLE => {
            let var = unsafe { &mut *(data as *mut Variable) };
            var.value = ptr::null();
            if var.key.is_null() {
                return false;
            }
            let key = unsafe { CStr::from_ptr(var.key) };
            if let Some((_, value)) = s.options.iter().find(|(k, _)| k.as_c_str() == key) {
                var.value = value.as_ptr();
                let queried = (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                );
                s.queried.push(queried);
                true
            } else {
                false
            }
        }
        GET_VARIABLE_UPDATE => {
            unsafe {
                *(data as *mut bool) = false;
            }
            true
        }
        GET_SYSTEM_DIRECTORY | GET_SAVE_DIRECTORY => {
            unsafe {
                *(data as *mut *const c_char) = s.dir.as_ptr();
            }
            true
        }
        GET_LOG_INTERFACE => {
            // The installed core calls this logger unconditionally. The
            // variadic ABI shim discards messages without using OS logging.
            unsafe {
                *(data as *mut LogCallback) = LogCallback { log: retail_log };
            }
            true
        }
        SET_PIXEL_FORMAT => {
            let fmt = unsafe { *(data as *const c_int) };
            s.pixel_format = fmt;
            if fmt != PIXEL_XRGB8888 {
                s.unsupported_format = true;
            }
            fmt == PIXEL_XRGB8888
        }
        SET_HW_RENDER => {
            s.hw_requested = true;
            false
        }
        _ => false,
    }
}

unsafe extern "C" fn video(data: *const c_void, width: c_uint, height: c_uint, pitch: usize) {
    let mut s = state().lock().unwrap();
    let frame = s.frame;
    s.last_dimensions = (width, height);
    if s.pixel_format != PIXEL_XRGB8888 {
        s.errors
            .push(format!("frame {frame}: unsupported pixel format"));
        return;
    }
    if data as usize == usize::MAX {
        s.hw_requested = true;
        s.errors
            .push(format!("frame {frame}: hardware framebuffer sentinel"));
        return;
    }
    if !data.is_null() {
        let bytes = match checked_frame_bytes(width, height, pitch) {
            Ok(v) => v,
            Err(e) => {
                s.errors.push(format!("frame {frame}: {e}"));
                return;
            }
        };
        let pixels = unsafe { std::slice::from_raw_parts(data as *const u8, bytes) };
        s.last_raw = Some(RawFrame {
            data: pixels.to_vec(),
            width,
            height,
            pitch,
            source_frame: frame,
        });
    }
    if !s.requested.contains(&frame) {
        return;
    }
    let Some(raw) = s.last_raw.as_ref() else {
        s.errors
            .push(format!("frame {frame}: no video data or prior frame"));
        return;
    };
    let source_frame = raw.source_frame;
    let age = match duplicate_age(frame, raw) {
        Ok(v) => v,
        Err(e) => {
            s.errors.push(format!("frame {frame}: {e}"));
            return;
        }
    };
    let width = raw.width;
    let height = raw.height;
    let (rgb, colors) = match rgb_from_xrgb8888(raw) {
        Ok(v) => v,
        Err(e) => {
            s.errors.push(format!("frame {frame}: {e}"));
            return;
        }
    };
    if colors > 8 {
        s.nonblack_frames.push(frame);
    }
    s.frame_records.push((frame, source_frame, age, colors));
    let path = s.out.join(format!("n64-{frame:06}.ppm"));
    match File::create(&path) {
        Ok(file) => {
            let mut w = BufWriter::new(file);
            let result = write!(w, "P6\n{width} {height}\n255\n").and_then(|_| w.write_all(&rgb));
            if let Err(e) = result {
                s.errors.push(format!("{}: {e}", path.display()));
            } else {
                s.frames_written.push(frame);
            }
        }
        Err(e) => s.errors.push(format!("{}: {e}", path.display())),
    }
    eprintln!("capture frame={frame} source={source_frame} duplicate_age={age} size={width}x{height} distinct_channels={colors}");
}

unsafe extern "C" fn audio_sample(_: i16, _: i16) {}
unsafe extern "C" fn audio_batch(data: *const i16, frames: usize) -> usize {
    let mut s = state().lock().unwrap();
    if let Some((from, to)) = s.audio_window {
        if s.frame >= from && s.frame <= to && !data.is_null() {
            // SAFETY: the core hands `frames` interleaved stereo frames that stay valid for this call.
            let pcm = std::slice::from_raw_parts(data, frames * 2);
            s.audio.extend_from_slice(pcm);
        }
    }
    frames
}

/// A 16-bit stereo PCM WAV of `pcm` (interleaved) at `rate` Hz.
fn wav_bytes(rate: u32, pcm: &[i16]) -> Vec<u8> {
    let data = (pcm.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for v in pcm {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w
}
unsafe extern "C" fn input_poll() {}
unsafe extern "C" fn input_state(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
    if port != 0 || index != 0 {
        return 0;
    }
    if device == DEVICE_ANALOG {
        if id > 1 {
            return 0;
        }
        let s = state().lock().unwrap();
        if let Some((x, y)) = s.pilot_stick {
            return if id == 0 { x } else { y };
        }
        return s
            .sticks
            .iter()
            .rev()
            .find(|p| s.frame >= p.first && s.frame < p.end)
            .map_or(0, |p| if id == 0 { p.x } else { p.y });
    }
    if device != DEVICE_JOYPAD {
        return 0;
    }
    let s = state().lock().unwrap();
    i16::from(
        (id < 32 && (s.pilot_mask >> id) & 1 == 1)
            || s.presses
                .iter()
                .any(|p| p.button == id && s.frame >= p.first && s.frame < p.end),
    )
}

unsafe fn sym<T: Copy>(handle: *mut c_void, name: &str) -> Result<T, String> {
    let p = unsafe { dlsym(handle, cstr(name).as_ptr()) };
    if p.is_null() {
        return Err(format!(
            "missing symbol {name}: {}",
            unsafe { CStr::from_ptr(dlerror()) }.to_string_lossy()
        ));
    }
    Ok(unsafe { std::mem::transmute_copy(&p) })
}

/// `--frames` list: frame numbers, or `first-last/step` ranges, separated by commas.
fn parse_frames(list: &str) -> Result<Vec<u64>, String> {
    let mut frames = Vec::new();
    for item in list.split(',') {
        if let Some((range, step)) = item.split_once('/') {
            let (first, last) = range.split_once('-').ok_or(format!("bad frame range {item}"))?;
            let (first, last, step): (u64, u64, u64) = (
                first.parse().map_err(|_| format!("bad frame range {item}"))?,
                last.parse().map_err(|_| format!("bad frame range {item}"))?,
                step.parse().map_err(|_| format!("bad frame range {item}"))?,
            );
            if step == 0 || first > last {
                return Err(format!("bad frame range {item}"));
            }
            frames.extend((first..=last).step_by(step as usize));
        } else {
            frames.push(item.parse().map_err(|_| format!("bad frame {item}"))?);
        }
    }
    Ok(frames)
}

/// Reads of the console's RDRAM, which the core exposes as 32-bit words in host order
/// (an aligned word reads little-endian; each byte of a smaller field sits at its offset xor 3).
struct Rdram<'a>(&'a [u8]);

/// `gPlayState` and its actor lists in NTSC 1.2 (see `ram.rs`).
const PLAY_STATE: u32 = 0x801C_8D60;
/// `sSfxRequests` (256 x `SfxRequest`, 0x18 bytes: `u16 sfxId` at +0, `Vec3f* pos` at +4) and `gSfxRequestWriteIndex`
/// (`u8`) on this cartridge, found by diffing RDRAM across the nightmare's first cut sting (`NA_SE_SY_DEMO_CUT` landed in
/// slot 29 between VI 7988 and 7990 as the write index went 29 to 32).
const SFX_REQUESTS: u32 = 0x8012_3760;
const SFX_WRITE_INDEX: u32 = 0x8010_49A0;
const ACTOR_LISTS: u32 = PLAY_STATE + 0x1C24 + 0x0C;
const ACTOR_CATEGORIES: u32 = 12;
/// `PlayState.mainCamera` (at +0x1E0) and its `at` field (+0x50), the camera Link is played through.
const MAIN_CAMERA_AT: u32 = PLAY_STATE + 0x1E0 + 0x50;
/// The next-actor link in the N64 `Actor`.
const ACTOR_NEXT: u32 = 0x124;
/// `Actor.world.pos`.
const ACTOR_WORLD_POS: u32 = 0x24;

impl Rdram<'_> {
    fn u32(&self, addr: u32) -> Option<u32> {
        let o = (addr & 0x00FF_FFFF) as usize;
        let w = self.0.get(o..o + 4)?;
        Some(u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
    }

    fn f32(&self, addr: u32) -> Option<f32> {
        self.u32(addr).map(f32::from_bits)
    }

    fn u8(&self, addr: u32) -> Option<u8> {
        self.0.get((addr & 0x00FF_FFFF) as usize ^ 3).copied()
    }

    fn u16(&self, addr: u32) -> Option<u16> {
        let o = (addr & 0x00FF_FFFF) as usize;
        Some(u16::from_be_bytes([*self.0.get(o ^ 3)?, *self.0.get((o + 1) ^ 3)?]))
    }

    fn head(&self, category: u32) -> u32 {
        self.u32(ACTOR_LISTS + category * 8 + 4).unwrap_or(0)
    }

    /// Every actor of a category.
    fn actors(&self, category: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut a = self.head(category);
        while (0x8000_0000..0x8080_0000).contains(&a) && out.len() < 256 {
            out.push(a);
            a = self.u32(a + ACTOR_NEXT).unwrap_or(0);
        }
        out
    }

    /// Whether the 44 words from slot `i` look like a `Camera`: `at`, `eye`, `up`, `eyeNext` and
    /// `fov` at +0x50, +0x5C, +0x68, +0x74 and +0xFC (the structural test `n64ref find-cam` uses).
    fn camera_signature(&self, i: usize) -> bool {
        if (i + 44) * 4 > self.0.len() {
            return false;
        }
        let f = |k: usize| -> f64 {
            let o = 4 * (i + k);
            f64::from(f32::from_le_bytes([self.0[o], self.0[o + 1], self.0[o + 2], self.0[o + 3]]))
        };
        let (ax, ay, az, ex, ey, ez) = (f(0), f(1), f(2), f(3), f(4), f(5));
        let (ux, uy, uz, nx, ny, nz, fov) = (f(6), f(7), f(8), f(9), f(10), f(11), f(43));
        let up = (ux * ux + uy * uy + uz * uz).sqrt();
        let drift = ((ex - nx).powi(2) + (ey - ny).powi(2) + (ez - nz).powi(2)).sqrt();
        let span = ((ex - ax).powi(2) + (ey - ay).powi(2) + (ez - az).powi(2)).sqrt();
        [ax, ex, ux, fov].iter().all(|v| v.is_finite())
            && (0.85..1.15).contains(&up)
            && (30.0..90.0).contains(&fov)
            && drift < 400.0
            && (5.0..9000.0).contains(&span)
            && uy > 0.7
            && ax.abs() + az.abs() > 100.0
    }

    /// Address of the first `Camera`'s `at` field in RDRAM, if any.
    fn find_camera_at(&self) -> Option<u32> {
        (0..self.0.len() / 4)
            .find(|&i| self.camera_signature(i))
            .map(|i| 0x8000_0000 | (i as u32 * 4))
    }

    /// `[at, eye, fov]` of the camera at `at_addr`, or `None` when it no longer looks like one.
    fn camera(&self, at_addr: u32) -> Option<([f32; 3], [f32; 3], f32)> {
        if !self.camera_signature(((at_addr & 0x00FF_FFFF) / 4) as usize) {
            return None;
        }
        let at = [self.f32(at_addr)?, self.f32(at_addr + 4)?, self.f32(at_addr + 8)?];
        let eye = [self.f32(at_addr + 12)?, self.f32(at_addr + 16)?, self.f32(at_addr + 20)?];
        Some((at, eye, self.f32(at_addr + 0xFC - 0x50)?))
    }

    fn actor_pos(&self, a: u32) -> Option<[f32; 3]> {
        Some([
            self.f32(a + ACTOR_WORLD_POS)?,
            self.f32(a + ACTOR_WORLD_POS + 4)?,
            self.f32(a + ACTOR_WORLD_POS + 8)?,
        ])
    }
}

/// RDRAM plus the camera address found so far.
struct Live<'a> {
    ram: &'a Rdram<'a>,
    camera_at: Option<u32>,
}

impl<'a> Live<'a> {
    /// Keep the cached camera address while it still reads like a camera, else search again.
    fn new(ram: &'a Rdram<'a>, cache: &mut Option<u32>) -> Live<'a> {
        if ram.camera(MAIN_CAMERA_AT).is_some() {
            *cache = Some(MAIN_CAMERA_AT);
        } else if cache.is_none_or(|a| ram.camera(a).is_none()) {
            *cache = ram.find_camera_at();
        }
        Live { ram, camera_at: *cache }
    }

    /// `[at, eye, fov]` of the live camera.
    fn camera(&self) -> Option<([f32; 3], [f32; 3], f32)> {
        self.ram.camera(self.camera_at?)
    }
}

impl pilot::Probe for Live<'_> {
    /// Link: the head of the player category (category 2).
    fn position(&self) -> Option<[i32; 3]> {
        let p = self.ram.actors(2).first().copied()?;
        let pos = self.ram.actor_pos(p)?;
        if pos.iter().all(|v| v.is_finite()) {
            Some([pos[0].round() as i32, pos[1].round() as i32, pos[2].round() as i32])
        } else {
            None
        }
    }

    fn camera_yaw(&self) -> Option<i32> {
        let (at, eye, _) = self.camera()?;
        Some(yaw_s16(at[0] - eye[0], at[2] - eye[2]))
    }
}

/// `Math_Vec3f_Yaw`: the heading of an x/z offset in OoT's `s16` angle units.
fn yaw_s16(dx: f32, dz: f32) -> i32 {
    (f64::from(dx).atan2(f64::from(dz)) / std::f64::consts::PI * 32768.0).round() as i32
}

/// Write Link's position and facing (`Actor.world`, `Actor.home` and `Actor.shape`), clearing his speed.
fn place_link(ram: &mut [u8], t: pilot::Teleport) {
    let Some(link) = Rdram(ram).actors(2).first().copied() else { return };
    let base = (link & 0x00FF_FFFF) as usize;
    let put_f32 = |ram: &mut [u8], off: usize, v: f32| ram[base + off..base + off + 4].copy_from_slice(&v.to_le_bytes());
    let put_u16 = |ram: &mut [u8], off: usize, v: u16| {
        ram[(base + off) ^ 3] = (v >> 8) as u8;
        ram[(base + off + 1) ^ 3] = v as u8;
    };
    for (i, v) in t.pos.iter().enumerate() {
        put_f32(ram, ACTOR_WORLD_POS as usize + 4 * i, *v);
        put_f32(ram, 0x08 + 4 * i, *v);
    }
    put_f32(ram, 0x68, 0.0); // speed
    for off in [0x30 + 2, 0x14 + 2, 0xB4 + 2] {
        put_u16(ram, off, t.yaw);
    }
}

/// One trace line per actor: `frame,category,id,params,x,y,z,rotx,roty,rotz,address`, and one for the
/// camera: `frame,cam,yaw,fov,atx,aty,atz,eyex,eyey,eyez`, and one for the cutscene: `frame,cs,state,curFrame`.
fn trace_frame(live: &Live, frame: u64, out: &mut impl Write) -> std::io::Result<()> {
    let ram = live.ram;
    // `play->csCtx.state` and `curFrame` (+0x1D64, +0x10): which cutscene frame the game is on.
    if let (Some(state), Some(cur)) = (ram.u16(PLAY_STATE + 0x1D64), ram.u16(PLAY_STATE + 0x1D64 + 0x10)) {
        writeln!(out, "{frame},cs,{state},{cur}")?;
    }
    if let (Some((at, eye, fov)), Some(yaw)) = (live.camera(), pilot::Probe::camera_yaw(live)) {
        writeln!(
            out,
            "{frame},cam,{yaw},{fov:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1}",
            at[0], at[1], at[2], eye[0], eye[1], eye[2]
        )?;
    }
    // `play->envCtx` lights: mode, setting, then the live `CurrentEnvLightSettings` (ambient rgb, light 1 dir and
    // rgb, light 2 dir and rgb, fog rgb, fog near, z far).
    let env = PLAY_STATE + 0x10A24;
    if let (Some(mode), Some(setting)) = (ram.u8(env + 0x1E), ram.u8(env + 0xBD)) {
        let live_lights: Vec<String> = (0..0x16u32)
            .map(|i| {
                if i == 0x12 || i == 0x14 {
                    ram.u16(env + 0xC0 + i).unwrap_or(0).to_string()
                } else if i == 0x13 || i == 0x15 {
                    String::new()
                } else {
                    let b = ram.u8(env + 0xC0 + i).unwrap_or(0);
                    if (3..6).contains(&i) || (9..12).contains(&i) { i32::from(b as i8).to_string() } else { b.to_string() }
                }
            })
            .filter(|f| !f.is_empty())
            .collect();
        writeln!(out, "{frame},light,{mode},{setting},{}", live_lights.join(","))?;
    }
    // `play->lightCtx` (+0x7A8, include/light.h): the ambient every actor's Lights starts from, then each node of the light list
    // Lights_BindAll binds to an actor (`frame,lights,ambr,ambg,ambb` then per node `type x y z r g b glow radius`; a directional
    // node (type 1) writes its s8 direction and colour with glow and radius 0).
    {
        let ctx = PLAY_STATE + 0x7A8;
        if let (Some(mut node), Some(r), Some(g), Some(b)) = (ram.u32(ctx), ram.u8(ctx + 4), ram.u8(ctx + 5), ram.u8(ctx + 6)) {
            let mut fields = vec![r.to_string(), g.to_string(), b.to_string()];
            for _ in 0..32 {
                if !(0x8000_0000..0x8080_0000).contains(&node) {
                    break;
                }
                let Some(info) = ram.u32(node).filter(|i| (0x8000_0000..0x8080_0000).contains(i)) else { break };
                let ty = ram.u8(info).unwrap_or(0xFF);
                let p = info + 2;
                if ty == 1 {
                    let s8 = |o: u32| i32::from(ram.u8(p + o).unwrap_or(0) as i8);
                    let u8_ = |o: u32| i32::from(ram.u8(p + o).unwrap_or(0));
                    fields.extend([1, s8(0), s8(1), s8(2), u8_(3), u8_(4), u8_(5), 0, 0].map(|v| v.to_string()));
                } else {
                    let s16 = |o: u32| ram.u16(p + o).map_or(0, |v| i32::from(v as i16));
                    let u8_ = |o: u32| i32::from(ram.u8(p + o).unwrap_or(0));
                    fields.extend([i32::from(ty), s16(0), s16(2), s16(4), u8_(6), u8_(7), u8_(8), u8_(9), s16(10)].map(|v| v.to_string()));
                }
                node = ram.u32(node + 8).unwrap_or(0);
            }
            writeln!(out, "{frame},lights,{}", fields.join(","))?;
        }
    }
    // `play->gameplayFrames` (+0x11DE4): the clock the get-item model spins by (yaw = frames * 1000).
    if let Some(gf) = ram.u32(PLAY_STATE + 0x11DE4) {
        writeln!(out, "{frame},gf,{gf}")?;
    }
    // `play->view` (+0xB8), what the frame is projected with: viewport (4 s32), fovy, eye, at, up (include/view.h).
    {
        let v = PLAY_STATE + 0xB8;
        let f = |o: u32| ram.f32(v + o).map_or(f32::NAN, |x| x);
        let vp: Vec<String> = (0..4).map(|i| ram.u32(v + 8 + 4 * i).map_or(0, |x| x as i32).to_string()).collect();
        writeln!(out, "{frame},view,{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.3},{:.3},{:.3}", vp.join(","),
            f(0x18), f(0x28), f(0x2C), f(0x30), f(0x34), f(0x38), f(0x3C), f(0x40), f(0x44), f(0x48))?;
    }
    // The camera the game is actually drawn through: `cameraPtrs[activeCamId]` (a cutscene runs on a sub camera).
    if let Some(id) = ram.u16(PLAY_STATE + 0x7A0) {
        if let Some(ptr) = ram.u32(PLAY_STATE + 0x790 + 4 * u32::from(id & 3)) {
            if (0x8000_0000..0x8080_0000).contains(&ptr) {
                // Camera: at +0x50, eye +0x5C, up +0x68, fov +0xFC, roll +0x15A (include/camera.h).
                if let (Some(ax), Some(ay), Some(az), Some(ex), Some(ey), Some(ez), Some(fov)) = (
                    ram.f32(ptr + 0x50), ram.f32(ptr + 0x54), ram.f32(ptr + 0x58),
                    ram.f32(ptr + 0x5C), ram.f32(ptr + 0x60), ram.f32(ptr + 0x64), ram.f32(ptr + 0xFC)) {
                    let roll = ram.u16(ptr + 0x15A).map_or(0, |r| r as i16);
                    let up = [0x68, 0x6C, 0x70].map(|o| ram.f32(ptr + o).unwrap_or(0.0));
                    writeln!(out, "{frame},acam,{id},{fov:.1},{ax:.1},{ay:.1},{az:.1},{ex:.1},{ey:.1},{ez:.1},{roll},{:.3},{:.3},{:.3}", up[0], up[1], up[2])?;
                }
            }
        }
    }
    // Link's live animation: `player.skelAnime` (+0x1A4) curFrame (+0x18) and the animation pointer (+0x8), and the root
    // translation of his joint table, for the twitch measurement (`frame,link,curFrame,animptr,rootx,rooty,rootz`).
    if let Some(p) = ram.actors(2).first().copied() {
        let sk = p + 0x1A4;
        if let (Some(cur), Some(anim), Some(jt)) = (ram.f32(sk + 0x18), ram.u32(sk + 0x8), ram.u32(sk + 0x20)) {
            let r = |o: u32| ram.u16(jt + o).map_or(0, |v| i32::from(v as u16 as i16));
            writeln!(out, "{frame},link,{cur:.3},0x{anim:08x},{},{},{}", r(0), r(2), r(4))?;
        }
        // The head and upper-body limb rotations Player's limb override adds (`headLimbRot`, `upperLimbRot`, `unk_6C2`), as raw
        // s16s over Player +0x690..+0x6D0 (the decomp header's offsets are 0x10 past the retail ones, as skelAnime's are).
        let raw: Vec<String> = (0..32).map(|i| ram.u16(p + 0x690 + 2 * i).map_or(0, |v| i32::from(v as i16)).to_string()).collect();
        writeln!(out, "{frame},plr690,{}", raw.join(","))?;
        // `actor.focus.pos` (+0x38): Player_PostLimbDraw puts it at (1100, -700, 0) in the head limb.
        if let (Some(x), Some(y), Some(z)) = (ram.f32(p + 0x38), ram.f32(p + 0x3C), ram.f32(p + 0x40)) {
            writeln!(out, "{frame},head,{x:.2},{y:.2},{z:.2}")?;
        }
        // `bodyPartsPos` (header 0x908, retail 0x8F8): each body part limb's world origin, 18 of them.
        let parts: Vec<String> = (0..54).map(|i| ram.f32(p + 0x8F8 + 4 * i).map_or("nan".into(), |v| format!("{v:.1}"))).collect();
        writeln!(out, "{frame},parts,{}", parts.join(","))?;
    }
    for cat in 0..ACTOR_CATEGORIES {
        for a in ram.actors(cat) {
            let (Some(id), Some(pos)) = (ram.u16(a), ram.actor_pos(a)) else { continue };
            let params = ram.u16(a + 0x1C).unwrap_or(0);
            let rot: Vec<String> =
                (0..3).map(|i| ram.u16(a + 0x30 + 2 * i).unwrap_or(0).to_string()).collect();
            writeln!(
                out,
                "{frame},{cat},{id},{params},{:.2},{:.2},{:.2},{},{a:08x}",
                pos[0], pos[1], pos[2], rot.join(",")
            )?;
        }
    }
    Ok(())
}

fn arg_after(args: &[String], flag: &str) -> Result<String, String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .ok_or_else(|| format!("missing {flag}"))
}

fn sha256(path: &PathBuf) -> Result<String, String> {
    let o = std::process::Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("shasum failed for {}", path.display()));
    }
    Ok(String::from_utf8_lossy(&o.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string())
}

fn sha256_bytes(bytes: &[u8]) -> Result<String, String> {
    let mut child = Command::new("shasum")
        .args(["-a", "256"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("shasum stdin unavailable")?
        .write_all(bytes)
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("shasum failed on bytes".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string())
}

fn frame_hashes(path: &PathBuf) -> Result<(String, String), String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut newlines = bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
    let third = newlines
        .nth(2)
        .ok_or_else(|| format!("bad PPM header: {}", path.display()))?
        .0;
    Ok((sha256_bytes(&bytes)?, sha256_bytes(&bytes[third + 1..])?))
}

fn option_hash(s: &State) -> Result<String, String> {
    let mut entries: Vec<_> = s
        .options
        .iter()
        .map(|(k, v)| format!("{}={}\n", k.to_string_lossy(), v.to_string_lossy()))
        .collect();
    entries.sort();
    sha256_bytes(entries.concat().as_bytes())
}

fn input_prefix_hash(presses: &[Press], sticks: &[Stick], through: u64) -> Result<String, String> {
    let mut entries: Vec<_> = presses
        .iter()
        .filter(|p| p.first <= through)
        .map(|p| format!("{}:{}:{}\n", p.first, p.button, p.end))
        .collect();
    entries.sort();
    // Button presses combine, but overlapping sticks use the last supplied
    // record. Keep stick argument order in the checkpoint identity so a
    // reordered overlap cannot reuse a checkpoint with different input.
    let mut prefix = entries.concat();
    for p in sticks.iter().filter(|p| p.first <= through) {
        prefix.push_str(&format!("stick:{}:{}:{}:{}\n", p.first, p.end, p.x, p.y));
    }
    sha256_bytes(prefix.as_bytes())
}

fn read_meta(path: &PathBuf) -> Result<HashMap<String, String>, String> {
    let content = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(content
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 9 {
        return Err("usage: retail-capture --core CORE.dylib --rom baserom.z64 --out DIR --frames 100,200 [--tape INPUT.txt] [--press frame:button:hold ...] [--stick frame:x:y:hold ...] [--save-state-at FRAME --state-out FILE] [--load-state FILE]".into());
    }
    let core = PathBuf::from(arg_after(&args, "--core")?);
    let rom = PathBuf::from(arg_after(&args, "--rom")?);
    let out = PathBuf::from(arg_after(&args, "--out")?);
    let mut requested = parse_frames(&arg_after(&args, "--frames")?)?;
    requested.sort_unstable();
    requested.dedup();
    if requested.is_empty() {
        return Err("empty frame list".into());
    }
    let opt = |flag: &str| args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone());
    let save_at = opt("--save-state-at")
        .map(|v| {
            v.parse::<u64>()
                .map_err(|_| format!("bad --save-state-at {v}"))
        })
        .transpose()?;
    let state_out = opt("--state-out").map(PathBuf::from);
    // `--ram-frames A,B`: also write the console's RDRAM (libretro system memory) after those frames, as `rdram-NNNNNN.bin` in the output
    // directory, for reading what the game had loaded (a diagnosis tool; the receipts above are unaffected).
    let ram_frames: Vec<u64> = opt("--ram-frames")
        .map(|v| v.split(',').filter_map(|f| f.parse().ok()).collect())
        .unwrap_or_default();
    // `--pilot SCRIPT --pilot-start FRAME`: from that frame, steer with a closed-loop script (see
    // `pilot.rs`) on top of the tape. `--trace FILE --trace-from F --trace-to T --trace-every N`: write every
    // actor's world position at those frames.
    let pilot_start: u64 = opt("--pilot-start").map_or(Ok(0), |v| v.parse().map_err(|_| "bad --pilot-start"))?;
    let mut pilot = match opt("--pilot") {
        Some(path) => Some(pilot::Pilot::parse(
            &fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?,
        )?),
        None => None,
    };
    let mut trace = match opt("--trace") {
        Some(path) => Some(BufWriter::new(File::create(path).map_err(|e| e.to_string())?)),
        None => None,
    };
    let num = |flag: &str, default: u64| -> Result<u64, String> {
        opt(flag).map_or(Ok(default), |v| v.parse().map_err(|_| format!("bad {flag} {v}")))
    };
    let (trace_from, trace_to, trace_every) =
        (num("--trace-from", 0)?, num("--trace-to", u64::MAX)?, num("--trace-every", 3)?.max(1));
    let mut camera_cache: Option<u32> = None;
    let load_state = opt("--load-state").map(PathBuf::from);
    // `--wav FILE --wav-from F --wav-to T`: write the core's audio output over VI frames F..=T as a WAV.
    let wav_out = opt("--wav").map(PathBuf::from);
    let audio_window = match wav_out {
        Some(_) => Some((num("--wav-from", 0)?, num("--wav-to", u64::MAX)?)),
        None => None,
    };
    if save_at.is_some() != state_out.is_some() {
        return Err("--save-state-at and --state-out must be used together".into());
    }
    if let Some(frame) = save_at {
        if frame > *requested.last().unwrap() {
            return Err("save-state frame is after last requested capture".into());
        }
    }
    let mut presses = Vec::new();
    let tape = args
        .windows(2)
        .find(|w| w[0] == "--tape")
        .map(|w| PathBuf::from(&w[1]));
    let tape_hash = if let Some(path) = tape.as_ref() {
        let content = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        for (line_no, line) in content.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if !line.is_empty() {
                presses.push(
                    parse_press(line)
                        .map_err(|e| format!("{}:{}: {e}", path.display(), line_no + 1))?,
                );
            }
        }
        Some(sha256(path)?)
    } else {
        None
    };
    for w in args.windows(2).filter(|w| w[0] == "--press") {
        presses.push(parse_press(&w[1])?);
    }
    let mut sticks = Vec::new();
    for w in args.windows(2).filter(|w| w[0] == "--stick") {
        sticks.push(parse_stick(&w[1])?);
    }
    if !core.is_file() || !rom.is_file() {
        return Err("core or ROM missing".into());
    }
    let rom_hash = sha256(&rom)?;
    if rom_hash != EXPECTED_ROM_SHA256 {
        return Err(format!(
            "ROM SHA256 {rom_hash} does not match expected OoT NTSC 1.2 retail ROM"
        ));
    }
    let core_hash = sha256(&core)?;
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let executable_hash = sha256(&executable)?;
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let dir = out.canonicalize().map_err(|e| e.to_string())?;
    let options = [
        ("mupen64plus-rdp-plugin", "angrylion"),
        ("mupen64plus-rsp-plugin", "parallel"),
        ("mupen64plus-angrylion-multithread", "1"),
        ("mupen64plus-angrylion-vioverlay", "Filtered"),
        ("mupen64plus-angrylion-overscan", "disabled"),
    ]
    .iter()
    .map(|(k, v)| (cstr(k), cstr(v)))
    .collect();
    STATE
        .set(Mutex::new(State {
            frame: 0,
            audio_window,
            audio: Vec::new(),
            requested: requested.clone(),
            out: out.clone(),
            dir: cstr(&dir.to_string_lossy()),
            options,
            advertised: Vec::new(),
            queried: Vec::new(),
            presses,
            sticks,
            pilot_mask: 0,
            pilot_stick: None,
            pixel_format: -1,
            frames_written: Vec::new(),
            hw_requested: false,
            unsupported_format: false,
            nonblack_frames: Vec::new(),
            frame_records: Vec::new(),
            last_raw: None,
            last_dimensions: (0, 0),
            av_info: None,
            errors: Vec::new(),
        }))
        .map_err(|_| "state already initialized")?;
    let core_c = cstr(&core.to_string_lossy());
    let handle = unsafe { dlopen(core_c.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return Err(format!(
            "dlopen: {}",
            unsafe { CStr::from_ptr(dlerror()) }.to_string_lossy()
        ));
    }
    unsafe {
        let set_env: unsafe extern "C" fn(unsafe extern "C" fn(c_uint, *mut c_void) -> bool) =
            sym(handle, "retro_set_environment")?;
        let set_video: unsafe extern "C" fn(
            unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize),
        ) = sym(handle, "retro_set_video_refresh")?;
        let set_as: unsafe extern "C" fn(unsafe extern "C" fn(i16, i16)) =
            sym(handle, "retro_set_audio_sample")?;
        let set_ab: unsafe extern "C" fn(unsafe extern "C" fn(*const i16, usize) -> usize) =
            sym(handle, "retro_set_audio_sample_batch")?;
        let set_poll: unsafe extern "C" fn(unsafe extern "C" fn()) =
            sym(handle, "retro_set_input_poll")?;
        let set_input: unsafe extern "C" fn(
            unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16,
        ) = sym(handle, "retro_set_input_state")?;
        let set_device: unsafe extern "C" fn(c_uint, c_uint) =
            sym(handle, "retro_set_controller_port_device")?;
        let init: unsafe extern "C" fn() = sym(handle, "retro_init")?;
        let deinit: unsafe extern "C" fn() = sym(handle, "retro_deinit")?;
        let load: unsafe extern "C" fn(*const GameInfo) -> bool = sym(handle, "retro_load_game")?;
        let unload: unsafe extern "C" fn() = sym(handle, "retro_unload_game")?;
        let run_core: unsafe extern "C" fn() = sym(handle, "retro_run")?;
        let serialize_size: unsafe extern "C" fn() -> usize = sym(handle, "retro_serialize_size")?;
        let serialize: unsafe extern "C" fn(*mut c_void, usize) -> bool =
            sym(handle, "retro_serialize")?;
        let unserialize: unsafe extern "C" fn(*const c_void, usize) -> bool =
            sym(handle, "retro_unserialize")?;
        let memory_data: unsafe extern "C" fn(c_uint) -> *mut c_void =
            sym(handle, "retro_get_memory_data")?;
        let memory_size: unsafe extern "C" fn(c_uint) -> usize =
            sym(handle, "retro_get_memory_size")?;
        set_env(environment);
        set_video(video);
        set_as(audio_sample);
        set_ab(audio_batch);
        set_poll(input_poll);
        set_input(input_state);
        init();
        let option_error = {
            let s = state().lock().unwrap();
            let mut error = None;
            for (key, value) in s.options.iter().take(5) {
                let k = key.to_string_lossy();
                let v = value.to_string_lossy();
                let Some(allowed) = s.advertised.iter().find(|(name, _)| name == k.as_ref()) else {
                    error = Some(format!("requested option {k} not advertised by core"));
                    break;
                };
                if !allowed.1.iter().any(|candidate| candidate == v.as_ref()) {
                    error = Some(format!(
                        "requested {k}={v} not allowed by installed core: {:?}",
                        allowed.1
                    ));
                    break;
                }
            }
            error
        };
        if let Some(error) = option_error {
            deinit();
            return Err(error);
        }
        let path = cstr(
            &rom.canonicalize()
                .map_err(|e| e.to_string())?
                .to_string_lossy(),
        );
        let rom_bytes = fs::read(&rom).map_err(|e| e.to_string())?;
        let info = GameInfo {
            path: path.as_ptr(),
            data: rom_bytes.as_ptr().cast(),
            size: rom_bytes.len(),
            meta: ptr::null(),
        };
        if !load(&info) {
            deinit();
            return Err("core rejected retail ROM".into());
        }
        set_device(0, DEVICE_JOYPAD);
        let get_av: unsafe extern "C" fn(*mut AvInfo) = sym(handle, "retro_get_system_av_info")?;
        let mut av = AvInfo::default();
        get_av(&mut av);
        state().lock().unwrap().av_info = Some(av);
        let options_hash = option_hash(&state().lock().unwrap())?;
        let mut first_frame = 0;
        if let Some(path) = load_state.as_ref() {
            let meta_path = path.with_extension("meta");
            let meta = read_meta(&meta_path)?;
            let required = |key: &str| {
                meta.get(key)
                    .map(String::as_str)
                    .ok_or_else(|| format!("{} missing {key}", meta_path.display()))
            };
            if required("rom_sha256")? != rom_hash
                || required("core_sha256")? != core_hash
                || required("options_sha256")? != options_hash
            {
                return Err("checkpoint ROM, core, or effective options mismatch".into());
            }
            let checkpoint_frame: u64 = required("frame")?
                .parse()
                .map_err(|_| "bad checkpoint frame")?;
            let current_prefix = {
                let s = state().lock().unwrap();
                input_prefix_hash(&s.presses, &s.sticks, checkpoint_frame)?
            };
            if required("input_prefix_sha256")? != current_prefix {
                return Err("input tape before checkpoint differs".into());
            }
            let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if sha256_bytes(&bytes)? != required("state_sha256")? {
                return Err("checkpoint bytes changed".into());
            }
            // This core starts its graphics plugin on the first retro_run. It cannot
            // restore plugin state immediately after retro_load_game. The warm-up
            // also initializes SRAM, so restore that only after it completes.
            state().lock().unwrap().frame = 0;
            run_core();
            let expected_size = serialize_size();
            if expected_size != bytes.len() {
                return Err(format!(
                    "checkpoint size mismatch after core start: expected {expected_size}, got {}",
                    bytes.len()
                ));
            }
            let sram_path = path.with_extension("srm");
            let expected_sram_hash = required("sram_sha256")?;
            if expected_sram_hash != "none" {
                let sram = fs::read(&sram_path).map_err(|e| e.to_string())?;
                if sha256_bytes(&sram)? != expected_sram_hash {
                    return Err("checkpoint SRAM changed".into());
                }
                let dest = memory_data(0);
                let len = memory_size(0);
                if dest.is_null() || len != sram.len() {
                    return Err("checkpoint SRAM geometry mismatch".into());
                }
                ptr::copy_nonoverlapping(sram.as_ptr(), dest.cast::<u8>(), len);
            } else if sram_path.exists() {
                return Err("unexpected SRAM file for checkpoint without SRAM".into());
            }
            if !unserialize(bytes.as_ptr().cast(), bytes.len()) {
                return Err("core rejected checkpoint after core start".into());
            }
            first_frame = checkpoint_frame
                .checked_add(1)
                .ok_or("checkpoint frame overflow")?;
            if requested[0] < first_frame {
                return Err("requested capture precedes loaded checkpoint".into());
            }
            eprintln!("loaded checkpoint frame={checkpoint_frame} next={first_frame}");
        }
        let last = *requested.last().unwrap();
        let mut sfx_seen: Option<u8> = None;
        for frame in first_frame..=last {
            {
                let mut s = state().lock().unwrap();
                s.frame = frame;
                s.pilot_mask = 0;
                s.pilot_stick = None;
                if let (Some(p), true) = (pilot.as_mut(), frame >= pilot_start) {
                    let (data, len) = (memory_data(2), memory_size(2));
                    if !data.is_null() && len > 0 {
                        // The shared view of RDRAM ends with this block, before any write.
                        let (out, finished) = {
                            let ram = Rdram(std::slice::from_raw_parts(data.cast::<u8>(), len));
                            let live = Live::new(&ram, &mut camera_cache);
                            let before = p.current().map(|(i, _)| i);
                            let out = p.next_input(&live);
                            if let Some((i, step)) = p.current().filter(|(i, _)| Some(*i) != before) {
                                let pos = pilot::Probe::position(&live);
                                eprintln!("pilot frame={frame} step={i} pos={pos:?} {}", step.label);
                            }
                            (out, p.done() && before.is_some())
                        };
                        if let Some(o) = out {
                            s.pilot_mask = o.buttons;
                            s.pilot_stick = Some((o.x, o.y));
                            if let Some(t) = o.teleport {
                                // SAFETY: the core owns this block and is not running between frames;
                                // no other view of it is alive here.
                                let ram = std::slice::from_raw_parts_mut(data.cast::<u8>(), len);
                                if let Some((address, size, value)) = t.poke {
                                    poke_rdram(ram, address, size, value);
                                    eprintln!("pilot frame={frame} poke {address:#010x} size {size} value {value}");
                                } else if let Some(entrance) = t.warp {
                                    start_scene_change(ram, entrance);
                                    eprintln!("pilot frame={frame} warp entrance {entrance:#06x}");
                                } else {
                                    place_link(ram, t);
                                    eprintln!("pilot frame={frame} teleport {:?}", t.pos);
                                }
                            }
                        }
                        if finished {
                            eprintln!("pilot frame={frame} script done");
                        }
                    }
                }
            }
            run_core();
            if let Some(w) = trace.as_mut() {
                if frame >= trace_from && frame <= trace_to && (frame - trace_from) % trace_every == 0 {
                    let (data, len) = (memory_data(2), memory_size(2));
                    if !data.is_null() && len > 0 {
                        let ram = Rdram(std::slice::from_raw_parts(data.cast::<u8>(), len));
                        let live = Live::new(&ram, &mut camera_cache);
                        trace_frame(&live, frame, w).map_err(|e| e.to_string())?;
                        // Every sound request the game queued since the last traced frame: `frame,sfx,id,pos`.
                        if let Some(now) = ram.u8(SFX_WRITE_INDEX) {
                            let mut at = sfx_seen.unwrap_or(now);
                            while at != now {
                                let slot = SFX_REQUESTS + 0x18 * u32::from(at);
                                if let (Some(id), Some(pos)) = (ram.u16(slot), ram.u32(slot + 4)) {
                                    writeln!(w, "{frame},sfx,0x{id:04x},0x{pos:08x}").map_err(|e| e.to_string())?;
                                }
                                at = at.wrapping_add(1);
                            }
                            sfx_seen = Some(now);
                        }
                    }
                }
            }
            if ram_frames.contains(&frame) {
                // RETRO_MEMORY_SYSTEM_RAM = 2
                let (data, len) = (memory_data(2), memory_size(2));
                if data.is_null() || len == 0 {
                    return Err("core exposes no system RAM".into());
                }
                let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len);
                fs::write(out.join(format!("rdram-{frame:06}.bin")), bytes).map_err(|e| e.to_string())?;
                eprintln!("wrote rdram frame={frame} bytes={len}");
            }
            if save_at == Some(frame) {
                let path = state_out.as_ref().unwrap();
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let size = serialize_size();
                if size == 0 || size > 64 * 1024 * 1024 {
                    return Err(format!("bad core serialize size {size}"));
                }
                let mut bytes = vec![0u8; size];
                if !serialize(bytes.as_mut_ptr().cast(), bytes.len()) {
                    return Err("core serialization failed".into());
                }
                fs::write(path, &bytes).map_err(|e| e.to_string())?;
                let sram_ptr = memory_data(0);
                let sram_len = memory_size(0);
                let sram_hash =
                    if !sram_ptr.is_null() && sram_len > 0 && sram_len <= 8 * 1024 * 1024 {
                        let sram = std::slice::from_raw_parts(sram_ptr.cast::<u8>(), sram_len);
                        fs::write(path.with_extension("srm"), sram).map_err(|e| e.to_string())?;
                        sha256_bytes(sram)?
                    } else {
                        "none".into()
                    };
                let prefix = {
                    let s = state().lock().unwrap();
                    input_prefix_hash(&s.presses, &s.sticks, frame)?
                };
                let meta = format!(
                    "rom_sha256={rom_hash}\ncore_sha256={core_hash}\noptions_sha256={options_hash}\nframe={frame}\ninput_prefix_sha256={prefix}\nstate_sha256={}\nsram_sha256={sram_hash}\n",
                    sha256_bytes(&bytes)?,
                );
                fs::write(path.with_extension("meta"), meta).map_err(|e| e.to_string())?;
                eprintln!("saved checkpoint frame={frame} path={}", path.display());
            }
            if frame % 500 == 0 {
                eprintln!("progress frame={frame}/{last}");
            }
            if state().lock().unwrap().hw_requested {
                break;
            }
        }
        if let Some(w) = trace.as_mut() {
            w.flush().map_err(|e| e.to_string())?;
        }
        unload();
        deinit();
        dlclose(handle);
    }
    let s = state().lock().unwrap();
    let av = s.av_info.as_ref().ok_or("core omitted AV info")?;
    if let Some(path) = wav_out.as_ref() {
        let rate = av.timing.sample_rate.round() as u32;
        fs::write(path, wav_bytes(rate, &s.audio)).map_err(|e| format!("{}: {e}", path.display()))?;
        eprintln!("wrote audio {} frames at {rate} Hz to {}", s.audio.len() / 2, path.display());
    }
    let output_hashes = s
        .frames_written
        .iter()
        .map(|frame| {
            let path = out.join(format!("n64-{frame:06}.ppm"));
            let (file_hash, pixel_hash) = frame_hashes(&path)?;
            Ok::<_, String>((frame, file_hash, pixel_hash))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let manifest = format!(
        "capture_executable={}\ncapture_executable_sha256={}\nrom={}\nrom_sha256={}\ncore={}\ncore_sha256={}\ninitial_save={}\nloaded_checkpoint={}\nsaved_checkpoint={}\ncheckpoint_status={}\neffective_options_sha256={}\ntape={}\ntape_sha256={}\nframes_requested={requested:?}\nframes_written={:?}\noutput_hashes_frame_file_pixel={output_hashes:?}\nframe_records_frame_source_age_distinct={:?}\nnonblack_frames={:?}\npresses={}\nsticks={}\npixel_format={}\nhardware_requested={}\nunsupported_format={}\nav_base={}x{}\nav_max={}x{}\nav_aspect={}\nav_fps={}\nlast_callback_dimensions={}x{}\nqueried_options={:?}\nadvertised_options={:?}\nerrors={:?}\n",
        executable.display(), executable_hash,
        rom.display(), rom_hash, core.display(), core_hash,
        if load_state.is_some() { "checkpoint state and SRAM" } else { "none; core SRAM starts blank and is not persisted" },
        load_state.as_ref().map_or(String::from("none"), |p| p.display().to_string()),
        state_out.as_ref().map_or(String::from("none"), |p| p.display().to_string()),
        if load_state.is_some() { "diagnostic_resume_not_pixel_deterministic" } else { "canonical_cold_run" },
        option_hash(&s)?,
        tape.as_ref().map_or(String::from("none"), |p| p.display().to_string()),
        tape_hash.as_deref().unwrap_or("none"),
        s.frames_written, s.frame_records, s.nonblack_frames,
        s.presses.iter().map(|p| format!("{}:{}:{}", p.first,p.button,p.end-p.first)).collect::<Vec<_>>().join(","),
        s.sticks.iter().map(|p| format!("{}:{}:{}:{}", p.first,p.x,p.y,p.end-p.first)).collect::<Vec<_>>().join(","),
        s.pixel_format, s.hw_requested, s.unsupported_format,
        av.geometry.base_width, av.geometry.base_height,
        av.geometry.max_width, av.geometry.max_height,
        av.geometry.aspect_ratio, av.timing.fps,
        s.last_dimensions.0, s.last_dimensions.1,
        s.queried, s.advertised,
        s.errors,
    );
    fs::write(out.join("capture.txt"), manifest).map_err(|e| e.to_string())?;
    if s.hw_requested {
        return Err("core requested a hardware video context".into());
    }
    if s.unsupported_format {
        return Err("core requested an unsupported pixel format".into());
    }
    if s.frames_written != requested {
        return Err(format!("incomplete captures: {:?}", s.frames_written));
    }
    if s.nonblack_frames.is_empty() {
        return Err("all captures have too little color variation".into());
    }
    if !s.errors.is_empty() {
        return Err(format!("capture errors: {:?}", s.errors));
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("retail-capture: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xrgb8888_uses_native_little_endian_channels_and_row_stride() {
        let raw = RawFrame {
            data: vec![
                0x12, 0x34, 0x56, 0, 0x78, 0x9a, 0xbc, 0, 0xff, 0xff, 0xff, 0xff, 0xde, 0xf0, 0x11,
                0, 0x22, 0x33, 0x44, 0, 0xee, 0xee, 0xee, 0xee,
            ],
            width: 2,
            height: 2,
            pitch: 12,
            source_frame: 7,
        };
        let (rgb, _) = rgb_from_xrgb8888(&raw).unwrap();
        assert_eq!(
            rgb,
            [0x56, 0x34, 0x12, 0xbc, 0x9a, 0x78, 0x11, 0xf0, 0xde, 0x44, 0x33, 0x22]
        );
    }

    #[test]
    fn duplicate_frame_age_uses_last_source_not_callback_geometry() {
        let raw = RawFrame {
            data: vec![1, 2, 3, 0],
            width: 1,
            height: 1,
            pitch: 4,
            source_frame: 41,
        };
        assert_eq!(duplicate_age(44, &raw).unwrap(), 3);
        assert!(duplicate_age(40, &raw).is_err());
        assert!(checked_frame_bytes(1, 1, 0).is_err());
    }

    #[test]
    fn analog_stick_bounds_and_checkpoint_prefix() {
        assert!(parse_stick("46010:-30000:12000:200").is_ok());
        assert!(parse_stick("46010:0:0:0").is_err());
        assert!(parse_stick("18446744073709551615:0:0:1").is_err());
        assert!(parse_stick("46010:32768:0:1").is_err());
        let press = parse_press("42010:b:20").unwrap();
        let stick = parse_stick("46010:-30000:0:200").unwrap();
        let before = input_prefix_hash(&[press.clone()], &[], 46000).unwrap();
        assert_eq!(
            before,
            input_prefix_hash(&[press.clone()], &[stick.clone()], 46000).unwrap()
        );
        assert_ne!(
            before,
            input_prefix_hash(&[press], &[stick], 46010).unwrap()
        );
    }

    #[test]
    fn overlapping_stick_order_changes_checkpoint_identity() {
        let left = parse_stick("100:-20000:0:20").unwrap();
        let right = parse_stick("105:20000:0:20").unwrap();
        assert_ne!(
            input_prefix_hash(&[], &[left.clone(), right.clone()], 110).unwrap(),
            input_prefix_hash(&[], &[right, left], 110).unwrap(),
        );
    }
}

/// `play->transitionTrigger` (`s8`), `play->nextEntranceIndex` (`s16`) and `play->transitionType` (`u8`) of NTSC 1.2's `PlayState`.
const TRANSITION_TRIGGER: usize = 0x11E15;
const NEXT_ENTRANCE: usize = 0x11E1A;
const TRANSITION_TYPE: usize = 0x11E5E;

/// Start a scene change to `entrance` the way a scene exit does: the entrance index, a black fade, the start trigger (20).
fn start_scene_change(ram: &mut [u8], entrance: u16) {
    let base = (PLAY_STATE & 0x00FF_FFFF) as usize;
    ram[(base + TRANSITION_TYPE) ^ 3] = 2;
    ram[(base + NEXT_ENTRANCE) ^ 3] = (entrance >> 8) as u8;
    ram[(base + NEXT_ENTRANCE + 1) ^ 3] = entrance as u8;
    ram[(base + TRANSITION_TRIGGER) ^ 3] = 20;
}

/// Write a big-endian `size`-byte value at the RDRAM address (the dump is word-swapped, see `ram.rs`).
fn poke_rdram(ram: &mut [u8], address: u32, size: u8, value: i32) {
    let base = (address & 0x00FF_FFFF) as usize;
    let bytes = value.to_be_bytes();
    for k in 0..usize::from(size) {
        ram[(base + k) ^ 3] = bytes[4 - usize::from(size) + k];
    }
}
