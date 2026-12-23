//! The direction a shielded nut leaves in. Every deflection in the game (En_Nutsball: `shieldRot.y + 0x8000`) reads the yaw of the right
//! hand's matrix in the guard pose, so the clip set the guard plays decides where a nut goes.
//! N64 reference (oot-actors/n64/shield.pilot, Link in the Deku Tree room 1, sword stowed, R held, nut from the room 1 scrub): Link's
//! shape yaw 54955, the reflected nut flew along 54622 (-0x3F, about -2 degrees from his facing, 0.5 degrees of a rounding of the
//! trace). The sword-and-shield clips (guard bank 3..5) are the ones Player_ActionHandler_11 picks even with the sword stowed
//! (Player_SetModelsForHoldingShield sets ANIMTYPE_2 before it takes the clip); the `_free` clips (0..2) point the shield sideways.
use oot_hintnuts_check::{shield_collision, skeleton::{LimbOverride, Pose, Skm}};
use psx_gte::math::Mat3I16;

#[repr(C, align(4))]
struct Aligned<const N: usize>([u8; N]);
static SKM: Aligned<{ include_bytes!("../../../data/guard.skm").len() }> = Aligned(*include_bytes!("../../../data/guard.skm"));

/// Yaw a nut leaves the neutral guard pose in, relative to Link's facing (shape yaw 0), as `i16` binary angle.
fn reflect(anim: usize, frame: usize) -> i16 {
    let bank = Skm::new(&SKM.0).expect("guard bank");
    let joints = bank.frame(anim, frame).expect("frame");
    let mut pose = Pose::new();
    pose.root_scale = 2621;
    assert!(pose.compute_joint_table_overrides(&bank, joints, &Mat3I16::IDENTITY,
        &[LimbOverride { limb: 9, rotation: Mat3I16::IDENTITY, translation: [0; 3] }]));
    let quad = shield_collision::right_hand(&pose, [0, 0, 0], true).expect("shield quad");
    quad.matrix_yaw.wrapping_add(0x8000u16 as i16)
}

#[test]
fn the_sword_and_shield_hold_throws_a_nut_back_along_the_facing() {
    for (anim, frame) in [(3usize, 1usize), (4, 0), (4, 10), (4, 19)] {
        let yaw = i32::from(reflect(anim, frame));
        assert!(yaw.abs() < 0x400, "anim {anim} frame {frame}: reflect yaw {yaw:#x} is not along the facing");
    }
}

#[test]
fn the_stowed_sword_clips_point_the_shield_sideways() {
    // The clips the original only plays while the shield is not raised; the guard must not hold on them.
    assert!(i32::from(reflect(1, 10)).abs() > 0x3000);
}
