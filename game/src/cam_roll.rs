//! Camera roll for the cutscene cameras (see [`apply_roll`]). Its own file so a host test can include it.

use psx_gte::math::Mat3I16;

/// Turn the view about its forward axis by the spline's camera roll (`CutsceneCameraPoint.cameraRoll`, kept as an OoT binang in
/// `SplineState::roll`): the screen right and down axes and the translation's x and y rotate together, so the eye stays put.
/// `look_at` builds a level view, so every cutscene camera that has a roll calls this after it.
#[optimize(size)]
pub fn apply_roll(view: &mut (Mat3I16, [i32; 3]), roll: i32) {
    if roll == 0 {
        return;
    }
    let a = (roll as i16).wrapping_neg();
    let (c, s) = (crate::fixed::cos(a), crate::fixed::sin(a));
    let (r, t) = (&mut view.0, &mut view.1);
    for k in 0..3 {
        let (x, y) = (r.m[0][k] as i32, r.m[1][k] as i32);
        r.m[0][k] = ((x * c + y * s) >> 12) as i16;
        r.m[1][k] = ((y * c - x * s) >> 12) as i16;
    }
    let (x, y) = (t[0], t[1]);
    t[0] = (x * c + y * s) >> 12;
    t[1] = (y * c - x * s) >> 12;
}
