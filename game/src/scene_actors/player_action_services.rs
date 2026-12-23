//! Original Player focused lower action and pose owner. Loans are synchronous.
use crate::{
    player::focus::{Motion, Outcome, Request, State},
    skeleton::{Pose, Skm},
};
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(target_arch = "mips", export_name = "oot_player_action_update")]
pub fn update(
    state: &mut State,
    motion: &mut Motion,
    request: Request,
    body: &Skm,
    focus: &Skm,
) -> Option<Outcome> {
    crate::player::focus::update(state, motion, request, body, focus)
}
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(target_arch = "mips", export_name = "oot_player_action_pose")]
pub fn pose(
    state: &State,
    model: &Skm,
    body_clip: u8,
    body_frame_q12: u32,
    root: &psx_gte::math::Mat3I16,
    pose: &mut Pose,
) -> bool {
    crate::player::focus::pose(state, model, body_clip, body_frame_q12, root, pose)
}
/// Original Player ledge classification and actions; numeric state stays in Player.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(target_arch = "mips", export_name = "oot_player_action_ledge")]
pub fn ledge(player: &mut crate::player::Player, request: &crate::player::ledge::Request<'_, '_>) -> bool {
    crate::player::ledge::run(player, request)
}
/// Admission and release of the ledge clip banks above the hurt clips.
/// Returns false when a bank failed to admit.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(target_arch = "mips", export_name = "oot_player_action_ledge_clips")]
pub fn ledge_clips(models: &mut crate::gameplay_objects::Models, player: &crate::player::Player, in_hand: bool) -> bool {
    models.sync_ledge(player.ledge_wanted(), player.ledge_variant_in_use(), !in_hand).is_ok()
}

/// Link's held items: one update (the Deku Stick's C button, burn and published tip).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(target_arch = "mips", export_name = "oot_player_action_items_tick")]
#[optimize(size)]
pub fn items_tick(
    held: &mut crate::held_items::HeldItems,
    pad: &psx_pad::PadState,
    before: &psx_pad::ButtonState,
    save: &mut crate::save::SaveContext,
    link: &mut crate::player::Player,
    pose: &Pose,
    free: bool, sword: &mut crate::sword::Sword,
    col: Option<&crate::collision::Col<'_>>,
    state: &mut [i32; 16],
) {
    crate::held_items::update_items(held, pad, before, save, link, pose, free, sword, col, state);
    if held.aim.locked {
        if let Some(bank) = crate::vram::sling_bank() {
            link.set_upper_clip(Some((&bank.arm, 0, u32::from(held.n) * 6144)));
            link.aim_upper_body();
        }
    }
}
