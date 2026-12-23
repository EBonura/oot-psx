//! Long chest Player_StartAnimMovement contract. Both world axes use the
//! actor's0.01scale; DISABLE_CHILD_ROOT_ADJUSTMENT selects Y diffScale1.

use psx_math::Wide;
use crate::{fixed, player::Player};

pub const BASE_ROOT: [i32; 3] = [-57, 3377, 0];

pub struct ChestMotion {
    anchor: [i32; 3],
    yaw: i16,
}

impl ChestMotion {
    pub fn begin(player: &Player) -> Self {
        Self {
            anchor: player.pos,
            yaw: player.shape_yaw,
        }
    }

    pub fn apply(&self, player: &mut Player, root: [i32; 3]) {
        // Player_ResetAnimMovementScaledByAge stores these in Vec3s, so the
        // native child0.64multiplication truncates toward zero before movement.
        let previous = BASE_ROOT.map(|v| v * 64 / 100);
        let dx = root[0] - previous[0];
        let dz = root[2] - previous[2];
        let sin = fixed::sin(self.yaw);
        let cos = fixed::cos(self.yaw);
        player.pos[0] = self.anchor[0] + crate::wdiv::div_wrap(Wide::mul(dx, cos).mul_add(dz, sin).times(256), 409600);
        player.pos[1] = self.anchor[1] + (root[1] - previous[1]) * 256 / 100;
        player.pos[2] = self.anchor[2] + crate::wdiv::div_wrap(Wide::mul(dz, cos).mul_sub(dx, sin).times(256), 409600);
    }

    pub fn finish(&self, player: &mut Player, root_limb_yaw: i16) {
        player.shape_yaw = player.shape_yaw.wrapping_add(root_limb_yaw);
        player.yaw = player.shape_yaw;
    }
}

/// Link's centre, measured from the chest centre along the chest's facing, at which the chest's front panel
/// (collision `frontZ` -19.42) stops his body (radius 14.58): the original ends the opening clip with him
/// 5.9 units inside that panel and its next Player update pushes him out to this distance (z 2211 in front of the
/// chest at 2245).
const FRONT_STAND_OFF: i32 = 34 * 256;

/// The wall check that follows the opening clip: if Link's centre is closer to the chest than
/// [`FRONT_STAND_OFF`] along the chest's `yaw`, move him straight back to it.
#[inline(never)]
#[optimize(size)]
pub fn push_out_of_chest(player: &mut Player, chest_q8: [i32; 3], yaw: i16) {
    let sin = fixed::sin(yaw);
    let cos = fixed::cos(yaw);
    let (dx, dz) = (chest_q8[0] - player.pos[0], chest_q8[2] - player.pos[2]);
    let along = (dx * sin + dz * cos) >> 12;
    if along < FRONT_STAND_OFF {
        let back = FRONT_STAND_OFF - along;
        player.pos[0] -= (sin * back) >> 12;
        player.pos[2] -= (cos * back) >> 12;
    }
}

/// `func_8084DFAC` after the item text: `Player_ApplyYawFromAnim` (the long get-item clip turns his root limb half a circle to show
/// the item to the camera, and when the text closes that turn becomes his facing; `clips` are the two get-item clips of his model),
/// then `this->yaw = shape.rot.y` (the short clip's turn toward the camera, [`kick`], was his shape's alone).
#[inline(never)]
#[optimize(size)]
pub fn turn_after_item(player: &mut Player, model: Option<&crate::skeleton::Skm>, clips: [u8; 2]) {
    let clip = player.anim.anim;
    if let (Some(model), true) = (model, (clip == clips[0] || clip == clips[1]) && !player.uses_ledge_pose()) {
        let last = model.anims().get(usize::from(clip)).map_or(0, |a| usize::from(a.frame_count).saturating_sub(1));
        if let Some(frame) = model.frame(usize::from(clip), last) {
            player.shape_yaw = player.shape_yaw.wrapping_add(frame[4]);
        }
    }
    player.yaw = player.shape_yaw;
}

/// The universal clip bank's `gPlayerAnim_link_normal_box_kick` (`oot-extract`'s `box_kick_spec`) and its length.
pub const BOX_KICK: u8 = 91;
const BOX_KICK_FRAMES: u16 = 50;

/// Link's short chest opening, in the Sword image (`scene_actors/sword.rs`, `SWORD_CHEST_KICK`: the Player image has no room).
/// `camera` `None`: z_player.c `Player_ActionHandler_2` accepts a chest whose reward opens short (`gi < 0`, or an item
/// `Item_CheckObtainability` says he has: the recovery heart) and plays `gPlayerAnim_link_normal_box_kick` once at speed 1
/// (`Player_AnimPlayOnce`, no animation movement: he stays where the chest set him); true when `clips` is the universal clip bank
/// with the clip (the pose is then read from it). `camera` `Some((eye, at))`, each tick of the get-item clip: `Player_Action_8084E6D4`
/// turns his shape toward the active camera (`Math_ScaledStepToS(shape.rot.y, Camera_GetCamDirYaw + 0x8000, 4000)`) while
/// `gPlayerAnim_link_demo_get_itemB` (`get_short`, his model's clip) plays after the kick; the long opening's get_itemA turns by its root limb.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_sword.text")]
#[inline(never)]
pub fn kick(player: &mut Player, clips: Option<&crate::skeleton::Skm>, camera: Option<([i32; 3], [i32; 3])>, get_short: u8) -> bool {
    if let Some((eye, at)) = camera {
        if player.anim.anim == get_short && !player.uses_ledge_pose() && player.anim.frame < player.anim.end_frame {
            fixed::scaled_step_to_s(&mut player.shape_yaw, fixed::yaw_of(eye[0] - at[0], eye[2] - at[2]), 4000);
        }
        return false;
    }
    let Some(bank) = clips.filter(|bank| bank.num_anims == crate::sword::CLIP_BANK_ANIMS
        && bank.anims().get(usize::from(BOX_KICK)).map_or(false, |a| a.frame_count == BOX_KICK_FRAMES)) else { return false };
    player.anim.play_once(bank, BOX_KICK);
    player.set_bank_pose(true);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::Skm;

    /// Link's model (`data/link.skm`): get_itemA and get_itemB are its clips 22 and 23 (`main.rs`'s `ANIM_GET_ITEM_*`).
    const GET_LONG: u8 = 22;
    const GET_SHORT: u8 = 23;
    fn words(var: &str) -> Vec<u32> {
        let raw = std::fs::read(std::env::var(var).unwrap()).unwrap();
        raw.chunks(4).map(|b| { let mut w = [0u8; 4]; w[..b.len()].copy_from_slice(b); u32::from_le_bytes(w) }).collect()
    }
    fn bytes(words: &[u32]) -> &[u8] {
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
    }

    /// Player_ActionHandler_2's short opening plays box_kick (50 frames) once at speed 1 from the universal clip bank: 1.5 frames an
    /// update (R_UPDATE_RATE / 2), so it ends on its last frame on the 33rd update; he does not move, and the pose comes from the bank.
    #[test]
    fn the_short_opening_kicks_with_the_bank_clip() {
        let clip_words = words("OOT_CLIP_BANK");
        let clips = Skm::new(bytes(&clip_words)).unwrap();
        assert_eq!(clips.num_anims, crate::sword::CLIP_BANK_ANIMS, "the clip bank with the chest kick (cook it fresh)");
        let mut player = Player::new([100, 0, 200], 0x4000);
        let start = player.pos;
        assert!(!kick(&mut player, None, None, GET_SHORT), "no bank, no kick: the caller plays the long clip");
        assert!(kick(&mut player, Some(&clips), None, GET_SHORT));
        assert_eq!((player.anim.anim, player.uses_ledge_pose()), (BOX_KICK, true));
        let mut updates = 1;
        while !player.anim.update() { updates += 1; assert!(updates < 100); }
        assert_eq!((updates, player.anim.frame >> 12), (33, 49));
        assert_eq!((player.pos, player.shape_yaw), (start, 0x4000));
    }

    /// Player_Action_8084E6D4: while get_itemB plays, his shape steps 4000 (6000 with Math_ScaledStepToS's 1.5) an update toward
    /// the camera's direction + 0x8000 (facing it); his movement yaw waits for the text's close (func_8084DFAC), when it takes the shape's.
    #[test]
    fn get_item_b_turns_link_to_face_the_camera() {
        let skm_words = words("OOT_CRAWL_SKM");
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        assert_eq!((skm.anims()[usize::from(GET_LONG)].frame_count, skm.anims()[usize::from(GET_SHORT)].frame_count), (22, 22));
        let mut player = Player::new([0, 0, 0], 0);
        player.anim.play_once_speed(&skm, GET_SHORT, 2731);
        // The camera behind him (eye at -z) looking along +z: facing it is yaw 0x8000.
        let camera = Some(([0, 40 * 256, -150 * 256], [0, 40 * 256, 0]));
        let mut turned = None;
        for update in 1..=8 {
            player.anim.update();
            kick(&mut player, None, camera, GET_SHORT);
            if turned.is_none() && player.shape_yaw == i16::MIN { turned = Some(update); }
        }
        assert_eq!(turned, Some(6), "0x8000 in 6000 steps");
        assert_eq!(player.yaw, 0, "the movement yaw is not turned yet");
        // The bank's clip 23 is not get_itemB: no turn while the bank poses him.
        let mut other = Player::new([0, 0, 0], 0);
        other.anim.play_once_speed(&skm, GET_SHORT, 2731);
        other.set_bank_pose(true);
        kick(&mut other, None, camera, GET_SHORT);
        assert_eq!(other.shape_yaw, 0);
        // The text closes: the clip's root yaw (Player_ApplyYawFromAnim), then yaw = shape.rot.y.
        while !player.anim.update() {}
        let root_yaw = skm.frame(usize::from(GET_SHORT), 21).unwrap()[4];
        turn_after_item(&mut player, Some(&skm), [GET_LONG, GET_SHORT]);
        assert_eq!((player.shape_yaw, player.yaw), (i16::MIN.wrapping_add(root_yaw), i16::MIN.wrapping_add(root_yaw)));
        eprintln!("get_itemB last-frame root yaw {root_yaw}");
    }
}
