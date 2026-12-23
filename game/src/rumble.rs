//! The DualShock's rumble request as `sys_rumble.c` (`Rumble_Request`, `RumbleMgr_Update`) runs it: full strength for its duration,
//! then less by its decrease rate each frame (the motor's level, which the N64 pulses and the DualShock's large motor takes
//! directly). One request is live at a time; a new one replaces it. The cutscene scripts (`cutscene::events`) and the gameplay
//! (`Sword::wall_rebound`'s `Player_RequestRumble(this, 180, 20, 100, 0)`) share it.

/// A request: `Rumble_Request(0, sourceStrength, duration, decreaseRate)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rumble {
    pub strength: u8,
    pub duration: u8,
    pub decrease: u8,
}

static mut STATE: Rumble = Rumble { strength: 0, duration: 0, decrease: 0 };

/// Run `change` on the live request and send the motor level to the pad when it moved. Only a change reaches the pad: a game
/// that never rumbles never maps the motors.
#[inline(never)]
fn with_state(change: impl FnOnce(&mut Rumble)) {
    // SAFETY: single-threaded.
    let r = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    let was = r.strength;
    change(r);
    #[cfg(target_arch = "mips")]
    if r.strength != was {
        crate::padtap::set_rumble(r.strength);
    }
    let _ = was;
}

/// `Rumble_Request`: a request with no strength or no decrease rate is ignored (it would never end).
pub fn request(new: Rumble) {
    with_state(|r| {
        if new.strength != 0 && new.decrease != 0 {
            *r = new;
        }
    });
}

/// `RumbleMgr_Update` for a frame that made no request: the duration counts down, then the strength falls by the decrease rate.
pub fn step() {
    with_state(|r| {
        if r.duration > 0 {
            r.duration -= 1;
        } else {
            r.strength = r.strength.saturating_sub(r.decrease);
        }
    });
}

/// The motor off (`Rumble_Reset` on a scene change, a beat that ends or is skipped).
pub fn reset() {
    with_state(|r| r.strength = 0);
}

/// The motor's level now.
pub fn strength() -> u8 {
    // SAFETY: single-threaded.
    unsafe { (*core::ptr::addr_of!(STATE)).strength }
}

/// Frames of full strength still to run.
pub fn duration() -> u8 {
    // SAFETY: single-threaded.
    unsafe { (*core::ptr::addr_of!(STATE)).duration }
}
