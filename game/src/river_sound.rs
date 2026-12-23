//! En_River_Sound (`z_en_river_sound.c`): an invisible actor that keeps a place's sound going. The slice places one, in Kokiri
//! Forest's room 0, params 1 (`RS_SMALL_WATERFALL`): `EnRiverSound_Draw` asks for `NA_SE_EV_WATER_WALL` with `Actor_PlaySfx`
//! on every frame, and the audio engine keeps its looped voice going with the volume and pan of where the actor is from the
//! listener (Audio_SetSfxProperties: Audio_ComputeSfxVolume over the distance, Audio_ComputeSfxPanSigned over the view-space
//! x and z). The listener here is Link, turned by the camera's heading: the camera's eye is not kept outside the camera.
//! The other kinds (the river paths, Saria's song, the market's crowd, the nature ambience sequence ...) are outside the slice.

use crate::fixed;

/// `ACTOR_EN_RIVER_SOUND`.
pub const EN_RIVER_SOUND: u16 = 0x003B;
/// `NA_SE_EV_WATER_WALL` (`soundEffects[RS_SMALL_WATERFALL]`), cooked into the forest's bank (`audio_cook.rs` FOREST_IDS).
pub const NA_SE_EV_WATER_WALL: u16 = 0x2828;

/// The sound placement `params` keeps going (`EnRiverSound_Draw`'s `soundEffects` by `params & 0xFF`): the small
/// waterfall, the only kind the slice places.
pub const fn sound_of(params: u16) -> Option<u16> {
    if params & 0xFF == 1 { Some(NA_SE_EV_WATER_WALL) } else { None }
}

/// `Audio_ComputeSfxVolume` for a sound whose distance parameter is 0 (`NA_SE_EV_WATER_WALL`): full within 100 units,
/// 0.81 at 500, nothing past 10000; the inverse part linear, then squared. Q8.
pub fn gain_q8(dist: i32) -> i32 {
    if dist > 10000 {
        return 0;
    }
    let v = if dist < 100 {
        256
    } else if dist < 500 {
        207 + (500 - dist) * 49 / 400
    } else {
        (10000 - dist) * 207 / 9500
    };
    v * v / 256
}

/// `Audio_ComputeSfxPanSigned(x, z)`: 0 hard left, 64 centre, 127 hard right; to the side within 3.3 times the depth the
/// pan follows `x / z`, and very near the listener it eases back to the centre. Inlined, as [`listen`].
#[inline(always)]
pub fn pan(x: i32, z: i32) -> i32 {
    let (ax, az) = (x.abs().min(8000), z.abs().min(8000));
    if x == 0 && z == 0 {
        return 64;
    }
    let mut p = if az <= ax {
        let near = ((16000 - ax) * 1270 + 33 * (16000 - az) / 2) / (33 * (16000 - az));
        if x >= 0 { 127 - near } else { near }
    } else {
        x * 127 * 13 / (66 * az) + 64
    };
    if az < 50 && ax < 50 {
        p = (p - 64) * ax * ax / 2500 + 64;
    }
    p.clamp(0, 127)
}

/// The gain and pan of a sound at `src` heard from `listener` facing the binang `yaw` (0 = +z, 0x4000 = +x): the offset
/// in the listener's frame, x to the right (`cross(forward, up)`), z ahead.
/// Inlined into its callers in the World, Prologue and Nightmare images (one copy each, none resident).
#[inline(always)]
pub fn listen(src: [i32; 3], listener: [i32; 3], yaw: i16) -> (i32, i32) {
    let d = [
        (src[0] - listener[0]).clamp(-10001, 10001),
        (src[1] - listener[1]).clamp(-10001, 10001),
        (src[2] - listener[2]).clamp(-10001, 10001),
    ];
    let dist = crate::fixed::isqrt_u32((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as u32) as i32;
    let (s, c) = (fixed::sin(yaw), fixed::cos(yaw));
    let x = (-d[0] * c + d[2] * s) >> 12;
    let z = (d[0] * s + d[2] * c) >> 12;
    (gain_q8(dist), pan(x, z))
}

#[cfg(target_arch = "mips")]
/// The camera's heading, the listener's facing (resident: the World image reads it through here). An `i16` extended here, not by the
/// caller: a bare load would sit in the return's delay slot, which costs five words of the resident hazard trampolines.
#[inline(never)]
pub fn listener_yaw() -> i32 {
    // SAFETY: written by the frame loop, read on the same thread. Volatile: a whole-word load the extension follows.
    i32::from(unsafe { core::ptr::addr_of!(crate::OOT_CAMERA_YAW).read_volatile() } as i16)
}
#[cfg(not(target_arch = "mips"))]
pub fn listener_yaw() -> i32 {
    0
}

/// One En_River_Sound placement this frame (`EnRiverSound_Draw`): hold its sound at where it is from Link (`player`, whole
/// units).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
pub fn update(params: u16, pos: [i32; 3], player: [i32; 3]) {
    let Some(id) = sound_of(params) else { return };
    let (gain, pan) = listen(pos, player, listener_yaw() as i16);
    #[cfg(target_arch = "mips")]
    crate::sfx::hold_at(id, gain, pan);
    #[cfg(not(target_arch = "mips"))]
    let _ = (id, gain, pan);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_follows_audio_compute_sfx_volume() {
        assert_eq!(gain_q8(0), 256);
        assert_eq!(gain_q8(99), 256);
        assert_eq!(gain_q8(100), 256);
        assert_eq!(gain_q8(500), 207 * 207 / 256);
        assert_eq!(gain_q8(10000), 0);
        assert_eq!(gain_q8(10001), 0);
        assert!(gain_q8(300) < 256 && gain_q8(300) > gain_q8(500));
    }

    #[test]
    fn pan_is_centred_ahead_and_hard_to_the_sides() {
        assert_eq!(pan(0, 0), 64);
        assert_eq!(pan(0, 1000), 64);
        // Level with the listener 1000 units out: (16000 - 1000) / (3.3 x 16000) = 0.284 from the far side.
        assert_eq!(pan(1000, 0), 91);
        assert_eq!(pan(-1000, 0), 36);
        // 45 degrees: 1 - 15000 / (3.3 x 15000) = 0.697.
        assert_eq!(pan(1000, 1000), 89);
        // Ahead, the pan follows x / z: 0.5 + 500 / (5.077 x 1000).
        assert_eq!(pan(500, 1000), 76);
        // Within 50 units it eases to the centre by (x / 50) squared.
        assert_eq!(pan(10, 0), 65);
    }

    #[test]
    fn listener_faces_the_camera_heading() {
        // Facing +z (yaw 0): a source at -x is to the right (cross(+z, +y) = -x).
        let (_, right) = listen([-1000, 0, 0], [0, 0, 0], 0);
        assert_eq!(right, 91);
        // Facing +x (0x4000): the same source is behind, centred.
        let (gain, behind) = listen([-1000, 0, 0], [0, 0, 0], 0x4000);
        assert!((60..=68).contains(&behind));
        assert_eq!(gain, gain_q8(1000));
    }
}
