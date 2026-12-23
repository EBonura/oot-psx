//! EnKarebaba_Draw's original model groups and matrix sequence.
//! Base shadow is queued by the scene owner with its actual bound floor.

use psx_math::Wide;
use crate::karebaba::Stage;
use crate::nf::W;
use crate::skeleton::{self, Pose};
use psx_gte::math::{Mat3I16, Vec3I16};

/// `model_units * scale` in world units, Q8, with the scale in millionths.
#[inline(always)]
fn scaled_offset(model_units: i32, millionths: i32) -> W {
    W(crate::wdiv::div_nearest(Wide::mul(model_units, millionths).times(256), 1_000_000))
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn scale(millionths: i32) -> bool {
    if millionths <= 0 {
        return false;
    }
    // SKM's usual unit is .01. Retain the .00025 Grow head increments without
    // rounding them to the coarser stem increments or scaling normal matrices.
    let (n, d) = crate::skel_ratio::lowest(millionths, 10_000);
    crate::room::set_skel_scale_ratio(n, d);
    true
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn part(
    bank: &crate::dekubaba_bank::Bank,
    index: usize,
    pose: &mut Pose,
    rotation: &Mat3I16,
    origin: [W; 3],
    size: i32,
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
) {
    if !scale(size) {
        return;
    }
    if let Some(model) = bank.part(index) {
        pose.compute_bind(&model, rotation);
        crate::room::render_skeleton(
            &model,
            pose,
            crate::vram::baba_slots(index),
            cam_r,
            cam_t,
            origin.map(W::trunc),
        );
    }
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
#[cfg_attr(target_arch="mips",inline(never))]
fn draw_impl(
    world: &crate::karebaba_actor::World,
    pool: Option<&crate::actors::ActorSystem>,
    bank: &crate::dekubaba_bank::Bank,
    pose: &mut Pose,
    cam_r: &Mat3I16,
    cam_t: [i32; 3],
) {
    pose.root_scale = 4096;
    for actor in world.actors.iter().flatten() {
        if pool.map_or(false,|pool|!pool.native_enemy_active(actor.owner)){continue;}
        let state = &actor.state;
        // ActorShadow_DrawCircle: shadowScale 22, 3 for the dropped stick (SetupDeadItemDrop), 0 once dead (SetupDead), times the
        // scale over 0.01.
        let shadow = match state.stage { Stage::DeadItemDrop => 3, Stage::Dead => 0, _ => 22 };
        crate::room::fx::queue_actor_shadow(state.pos.map(W::trunc), shadow * state.scale / 10_000, 255);
        let rotation = skeleton::euler_zyx((state.pitch, state.yaw, 0));
        if state.stage == Stage::DeadItemDrop {
            if state.params > 40 || state.params & 1 != 0 {
                // Actor_Draw applies shape.yOffset before the local translation
                // in Draw. SetupDeadItemDrop uses .03 and yOffset1000.
                let offset = rotation.transform(Vec3I16::new(0, 0, 200));
                let mut origin = state.pos;
                // offset and yOffset are model units; the scale is in millionths.
                origin[1] += scaled_offset(1000, state.scale);
                for axis in 0..3 {
                    origin[axis] += scaled_offset(offset[axis].into(), state.scale);
                }
                part(
                    bank,
                    5,
                    pose,
                    &rotation,
                    origin,
                    state.scale,
                    cam_r,
                    cam_t,
                );
            }
        } else if state.stage != Stage::Dead {
            if scale(state.scale) {
                if let Some(head) = bank.part(0) {
                    if pose.compute_joint_table(&head, &actor.joints, &rotation) {
                        crate::room::render_skeleton(
                            &head,
                            pose,
                            crate::vram::baba_slots(0),
                            cam_r,
                            cam_t,
                            state.pos.map(W::trunc),
                        );
                    }
                }
            }
            let stem_scale = if matches!(state.stage, Stage::Grow | Stage::Regrow) {
                i32::from(state.params) * 500
            } else {
                10_000
            };
            let sections = if state.stage == Stage::Dying { 2 } else { 3 };
            for section in 0..sections {
                // Repeated post-multiplied Translate(0,0,-2000) in the native
                // rotated/scaled stem matrix; retain all three authored DLs.
                let offset = rotation.transform(Vec3I16::new(0, 0, -2000 * (section as i16 + 1)));
                let origin =
                    core::array::from_fn(|axis| state.pos[axis] + scaled_offset(offset[axis].into(), stem_scale));
                part(
                    bank,
                    section + 2,
                    pose,
                    &rotation,
                    origin,
                    stem_scale,
                    cam_r,
                    cam_t,
                );
            }
        }
        let home_rotation = skeleton::rot_y16(actor.home_yaw);
        let leaves_scale = if state.stage == Stage::Grow {
            i32::from(state.params) * 500
        } else {
            10_000
        };
        part(
            bank,
            1,
            pose,
            &home_rotation,
            state.home,
            leaves_scale,
            cam_r,
            cam_t,
        );
        if state.stage == Stage::Dying {
            let fallen_rotation = home_rotation.mul(&skeleton::euler_zyx((
                -0x4000,
                state.yaw.wrapping_sub(actor.home_yaw),
                0,
            )));
            part(
                bank,
                4,
                pose,
                &fallen_rotation,
                state.home,
                10_000,
                cam_r,
                cam_t,
            );
        }
    }
    crate::room::set_skel_scale_ratio(1, 1);
    pose.root_scale = 4096;
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn draw_owned(world:&crate::karebaba_actor::World,pool:&crate::actors::ActorSystem,
 bank:&crate::dekubaba_bank::Bank,pose:&mut Pose,cam_r:&Mat3I16,cam_t:[i32;3]){
 draw_impl(world,Some(pool),bank,pose,cam_r,cam_t)
}
/// Kernel-only fixture compatibility; production uses same-generation draw_owned.
#[cfg(test)]
pub fn draw(world:&crate::karebaba_actor::World,bank:&crate::dekubaba_bank::Bank,
 pose:&mut Pose,cam_r:&Mat3I16,cam_t:[i32;3]){draw_impl(world,None,bank,pose,cam_r,cam_t)}
