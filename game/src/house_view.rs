//! The two views of the Kokiri houses (`SCENE_CAM_TYPE_FIXED_TOGGLE_VIEWPOINT`). `Play_Init` enters each house in VIEWPOINT_PIVOT: its bgcam 1,
//! CAM_SET_PREREND_PIVOT (`Camera_Unique7`), the eye fixed inside the room and turning at once to Link's heading, with the house's
//! VR box behind him ([`crate::panorama`]). C-up toggles to VIEWPOINT_LOCKED, bgcam 0, CAM_SET_PREREND_FIXED (`Camera_Fixed3`): the picture from
//! overhead. Nothing else in a house changes the view; only a new `Play_Init` (an entry, a Continue) starts it in the pivot view again.
//! After the wake-up the house starts overhead (`CS_MISC_SET_LOCKED_VIEWPOINT` at the script's frame 645).

/// NA_SE_SY_CAMERA_ZOOM_UP: into the pivot view. NA_SE_SY_CAMERA_ZOOM_DOWN: to the overhead one (`Play_SetViewpoint`).
const SFX_ZOOM_UP: u16 = 0x4813;
const SFX_ZOOM_DOWN: u16 = 0x4814;
/// `Camera_Fixed3`'s updDirTimer: the ticks after a change to the overhead view through which the stick keeps the old view's direction.
const HOLD: u8 = 5;
/// Bytes of one camera in the scene's `bgcam` blob: a house's holds bgcam 0, then bgcam 1.
const RECORD: usize = 16;

/// The camera of a pre-rendered interior: a house's two views, or the one of any other.
pub struct HouseView {
    /// VIEWPOINT_PIVOT: the VR box is drawn and not the picture.
    pub pivot: bool,
    hold: u8,
    /// Where the camera's record starts in the scene's `bgcam`.
    pub record: u16,
    /// The view's heading.
    pub yaw: i16,
}

/// The interior Link is in (`pivot` false outside the houses).
pub static mut HOUSE: HouseView = HouseView { pivot: false, hold: 0, record: 0, yaw: 0 };

fn field(cams: &[u8], at: usize) -> i16 {
    psx_math::le::read_i16(cams, at)
}

impl HouseView {
    /// `Camera_Update` with the viewpoint's bgcam. `link` is his position, Q8; `input_yaw` is `camera->inputDir.y`, what the stick is relative to.
    #[inline(never)]
    #[optimize(size)]
    pub fn update(&mut self, cams: &[u8], link: &[i32; 3], input_yaw: &mut i16) {
        // A scene whose load failed after a leave has no cameras: the view stays until the retry.
        if cams.len() < if self.pivot { 2 * RECORD } else { RECORD } {
            return;
        }
        self.record = if self.pivot { RECORD as u16 } else { 0 };
        self.yaw = if self.pivot {
            // Q7: a house is under 512 units across, and `yaw_of` takes 16 bits and a sign.
            let away = |axis: usize| (link[axis] >> 1) - (i32::from(field(cams, RECORD + 2 * axis)) << 7);
            crate::fixed::yaw_of(away(0), away(2))
        } else {
            field(cams, 8)
        };
        if self.hold != 0 {
            self.hold -= 1;
        } else {
            *input_yaw = self.yaw;
        }
    }

    /// `Play_SetViewpoint` to the other view. Its sound is left out in a cutscene layer (`cutsceneIndex`), as on the morning Navi wakes Link.
    pub fn toggle(&mut self, quiet: bool) {
        self.pivot = !self.pivot;
        self.hold = if self.pivot { 0 } else { HOLD };
        if !quiet {
            crate::sfx::play_id(if self.pivot { SFX_ZOOM_UP } else { SFX_ZOOM_DOWN });
        }
    }
}

/// `Play_Init` of an interior (`cams` empty elsewhere): a house in its pivot view, or in the overhead one after the wake-up.
#[inline(never)]
#[optimize(size)]
pub fn enter(cams: &[u8], link: &[i32; 3], pivot: bool, input_yaw: &mut i16) {
    // SAFETY: single-threaded.
    let view = unsafe { &mut *core::ptr::addr_of_mut!(HOUSE) };
    view.pivot = pivot;
    view.hold = 0;
    if !cams.is_empty() {
        view.update(cams, link, input_yaw);
    }
}

/// The house's camera after the player's tick (`Play_Update`). `pressed`: C-up with nothing over the game; Link's own part of `Player_InCsMode` is here
/// (with the ocarina up, C-up is a note).
#[inline(never)]
#[optimize(size)]
pub fn tick(cams: &[u8], link: &crate::player::Player, pressed: bool, input_yaw: &mut i16) {
    use crate::player::Action;
    // SAFETY: single-threaded.
    let view = unsafe { &mut *core::ptr::addr_of_mut!(HOUSE) };
    if pressed && !link.is_talking() && !crate::scene_actors::ocarina::active() && !matches!(link.action, Action::Cutscene | Action::Talk) {
        view.toggle(cutscene_layer());
    }
    view.update(cams, &link.pos, input_yaw);
}

/// `cutsceneIndex >= CS_INDEX_0`: the scene is played in one of its cutscene layers.
fn cutscene_layer() -> bool {
    #[cfg(target_arch = "mips")]
    // SAFETY: single-threaded.
    return unsafe { crate::scene_change::CUTSCENE_LAYER };
    #[cfg(not(target_arch = "mips"))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUSES: [(&[u8], [i16; 3]); 5] = [
        (include_bytes!("../../data/scenes/link_home_scene.bgcam"), [0, 34, 0]),
        (include_bytes!("../../data/scenes/kokiri_home_scene.bgcam"), [130, 32, 0]),
        (include_bytes!("../../data/scenes/kokiri_home3_scene.bgcam"), [-140, 40, -24]),
        (include_bytes!("../../data/scenes/kokiri_home4_scene.bgcam"), [-152, 40, -24]),
        (include_bytes!("../../data/scenes/kokiri_home5_scene.bgcam"), [-160, 40, 0]),
    ];

    /// Each house's own cameras: the pivot at its eye with no pitch and 60 degrees, turning to Link in one tick; the overhead one fixed.
    #[test]
    fn every_house_turns_to_link_and_c_up_goes_overhead_and_back() {
        for (cams, eye) in HOUSES {
            assert_eq!(cams.len(), 2 * RECORD);
            assert_eq!([0, 2, 4].map(|at| field(cams, RECORD + at)), eye);
            assert_eq!((field(cams, RECORD + 6), field(cams, RECORD + 12)), (0, 6000), "pitch and field of view");
            let mut input = 0;
            let mut house = HouseView { pivot: true, hold: 0, record: 0, yaw: 0 };
            let link = |dx: i32, dz: i32| [(i32::from(eye[0]) + dx) * 256, 0, (i32::from(eye[2]) + dz) * 256];
            for (dx, dz, yaw) in [(0, 40, 0), (40, 0, 0x4000), (0, -40, i16::MIN), (-40, 0, -0x4000), (40, 40, 0x2000), (290, 0, 0x4000)] {
                house.update(cams, &link(dx, dz), &mut input);
                assert_eq!((house.record, house.yaw, input), (16, yaw, yaw));
            }
            let _ = crate::sfx::take_requests();
            house.toggle(false);
            let overhead = field(cams, 8);
            // The stick keeps the pivot's direction for the five ticks of updDirTimer.
            for _ in 0..HOLD {
                house.update(cams, &link(40, 0), &mut input);
                assert_eq!((house.record, house.yaw, input), (0, overhead, 0x4000));
            }
            house.update(cams, &link(40, 0), &mut input);
            assert_eq!(input, overhead);
            house.toggle(false);
            house.update(cams, &link(40, 0), &mut input);
            assert_eq!((house.record, house.yaw, input), (16, 0x4000, 0x4000));
            house.toggle(true);
            assert_eq!(crate::sfx::take_requests(), [SFX_ZOOM_DOWN, SFX_ZOOM_UP]);
        }
    }
}
