//! `padsteer` (test-only): a closed-loop pad for the walk journeys. The journey holds a waypoint on the second pad and this turns
//! it into the left stick of the first pad, each tick, from where Link is and from the camera input yaw the game reads the stick
//! against, as a player looks at the screen and pushes toward a spot. It only writes the stick of the pad state the tick reads
//! (`read_pad`), so everything after it (Player's input, the camera, the doors, the texts) runs on a normal stick; it never moves
//! Link. Port 1's buttons from the journey pass through untouched.
//!
//! The second pad (journey `pad2 = "analog"`, the waypoint in a step's `other` input):
//!
//! ```text
//! R1 held            steer on (off: port 1 passes through unchanged)
//! left stick  x, y   target x, low byte and high byte (i16 units)
//! right stick x, y   target z, low byte and high byte
//! UP RIGHT DOWN LEFT arrival radius, 8 * (1 + the four bits as a number 0..15) units
//! L1                 through: on arrival keep the push (the next waypoint follows on the next step)
//! L2                 walk: at most half the deflection
//! ```
//!
//! `OOT_STEER` words: 0 state (0 off, 1 steering, 2 arrived), 1 distance (units, x/z), 2 target x, 3 target z, 4 wanted world yaw,
//! 5 camera input yaw used, 6 stick bytes sent (x | y << 8), 7 ticks on this target.

use crate::fixed;
use psx_pad::{button, ButtonState, PadState};

/// What the hook publishes for the journeys (see the module doc).
#[no_mangle]
pub static mut OOT_STEER: [i32; 8] = [0; 8];

/// The N64 stick deflection (`Input::from_pad` units, the cap is 60) the hook pushes at `dist` units from the target: full
/// until 60 units out, then down toward the deadzone of the run (Player starts to move at 20), so Link brakes into the radius
/// instead of circling it.
pub fn magnitude(dist: i32, walk: bool) -> i32 {
    let full = if walk { 34 } else { 60 };
    (26 + dist / 2).clamp(26, full)
}

/// The left-stick bytes (128 centred, y 0 up) that make Player's stick angle plus `cam_yaw` equal `yaw`, at N64 deflection
/// `mag`. Player reads `angle = Math_Atan2S(stick_y, -stick_x)` and walks toward `cam_yaw + angle`
/// (`Player_GetMovementSpeedAndYaw`), with `stick_x = lx * 70 / 127` and `stick_y = -ly * 70 / 127` (`Input::from_pad`).
pub fn stick_for(yaw: i16, cam_yaw: i16, mag: i32) -> (u8, u8) {
    let angle = yaw.wrapping_sub(cam_yaw);
    // -stick_x = mag sin(angle), stick_y = mag cos(angle), in pad bytes (127 / 70 per N64 unit), rounded to the nearest byte
    let k = mag * 127; // at most 7,620: times a Q12 sine stays inside i32
    let round = |n: i32| if n >= 0 { (n + 70 * 2048) / (70 * 4096) } else { -((-n + 70 * 2048) / (70 * 4096)) };
    let lx = round(-k * fixed::sin(angle)).clamp(-127, 127);
    let ly = round(-k * fixed::cos(angle)).clamp(-127, 127);
    ((128 + lx) as u8, (128 + ly) as u8)
}

/// The waypoint on the second pad, if steering is on: `(x, z, radius, through, walk)`.
pub fn waypoint(cmd: &PadState) -> Option<(i32, i32, i32, bool, bool)> {
    let b = cmd.buttons;
    if !cmd.mode.has_sticks() || !b.is_held(button::R1) {
        return None;
    }
    let s = cmd.sticks;
    let x = i32::from(i16::from_le_bytes([s.left_x, s.left_y]));
    let z = i32::from(i16::from_le_bytes([s.right_x, s.right_y]));
    let n = i32::from((b.bits() >> 4) & 15);
    Some((x, z, 8 * (1 + n), b.is_held(button::L1), b.is_held(button::L2)))
}

/// One tick: steer `state`'s left stick from Link's position `pos` (units) and the camera input yaw `cam_yaw` toward the
/// waypoint the second pad holds (`cmd`).
pub fn apply(state: &mut PadState, cmd: &PadState, pos: [i32; 3], cam_yaw: i16) {
    // SAFETY: single-threaded; the journeys only read it.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OOT_STEER) };
    let Some((tx, tz, r, through, walk)) = waypoint(cmd) else {
        out[0] = 0;
        return;
    };
    if out[2] != tx || out[3] != tz || out[0] == 0 {
        out[0] = 1;
        out[2] = tx;
        out[3] = tz;
        out[7] = 0;
    }
    out[7] += 1;
    let (dx, dz) = (tx - pos[0], tz - pos[2]);
    let dist = fixed::hypot(dx.clamp(-16000, 16000), dz.clamp(-16000, 16000));
    out[1] = dist;
    out[5] = i32::from(cam_yaw);
    if dist <= r {
        out[0] = 2;
    }
    if out[0] == 2 && !through {
        out[6] = 0x8080;
        return;
    }
    let yaw = fixed::yaw_of(dx, dz);
    out[4] = i32::from(yaw);
    let mag = if through { if walk { 34 } else { 60 } } else { magnitude(dist, walk) };
    let (lx, ly) = stick_for(yaw, cam_yaw, mag);
    out[6] = i32::from(lx) | i32::from(ly) << 8;
    state.sticks.left_x = lx;
    state.sticks.left_y = ly;
    // the d-pad stands in for a full deflection in `Input::from_pad`: a journey's d-pad would override the steer
    state.buttons = ButtonState::from_bits(state.buttons.bits() & !(button::UP | button::DOWN | button::LEFT | button::RIGHT));
}
