//! Scoped original child focus animation view. Owned action cursors retain no
//! bank reference; frame132B structure is shared with the existing21-limb body.
use crate::skeleton::Skm;
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    WaitL,
    WaitR,
    WaitToWaitR,
    NormalToFighter,
    SideWalk,
    SideWalkL,
    SideWalkR,
    Turn,
    WaitLToWait,
    WaitRToWait,
    BackWalk,
}
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Free = 0,
    OneHanded = 1,
}
pub const CLIPS: usize = 25;
pub const EXPECTED_FRAMES: [u16; CLIPS] = [
    29, 29, 29, 29, 6, 6, 20, 20, 29, 29, 16, 16, 16, 16, 10, 13, 13, 13, 13, 29, 16, 12, 12, 16,
    18,
];
// 255 denotes ORIGINAL body bank clip6, not a fake cooked duplicate.
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_player_action.rodata"
)]
static GROUPS: [[u8; 2]; 11] = [
    [0, 1],
    [2, 3],
    [4, 5],
    [6, 7],
    [8, 9],
    [10, 11],
    [12, 13],
    [255, 14],
    [15, 16],
    [17, 18],
    [19, 19],
];
#[derive(Clone, Copy)]
pub enum FrameSource {
    BodyTurn,
    Focus(u8),
}
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
pub fn group(group: Group, model: Model) -> FrameSource {
    let n = GROUPS[group as usize][model as usize];
    if n == 255 {
        FrameSource::BodyTurn
    } else {
        FrameSource::Focus(n)
    }
}
pub const NORMAL_BACK_RUN: u8 = 20;
pub const NORMAL_BACK_BRAKE: u8 = 21;
pub const NORMAL_BACK_BRAKE_END: u8 = 22;
pub const ANCHOR_BACK_WALK: u8 = 23;
pub const ANCHOR_BACK_BRAKE: u8 = 24;
/// Shared data validation called by Mode asset factory before publication.
/// It neither admits code nor calls any Player-owned action method.
pub fn valid(bank: &Skm) -> bool {
    bank.num_limbs == 21
        && bank.num_anims as usize == CLIPS
        && EXPECTED_FRAMES.iter().enumerate().all(|(n, &frames)| {
            bank.frame(n, frames.saturating_sub(1) as usize).is_some()
                && bank.frame(n, frames as usize).is_none()
        })
}
