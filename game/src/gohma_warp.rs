//! Gohma's blue warp (`Door_Warp1` of type `WARP_DUNGEON_CHILD`) taking Link out, and Link's poses in the lair's own clips.
//!
//! In the Dive image, which the lair installs after its Door: Gohma's image has no room left in its 64 KB window, and the Door image is
//! in every Deku Tree room, so the warp there cost every room's workspace. The Dive image is installed only in the two dive rooms and the lair.
use crate::{
    followcam::FollowCam,
    gohma,
    gohma_world::{Warp, World},
    nf::{self, S, W},
    player::Player,
    skeleton::{rot_y16, Pose, Skm},
};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dive.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

/// `NA_SE_EV_LINK_WARP`.
const SFX_ENTER: u16 = 0x2826;
/// `NA_SE_EV_WARP_HOLE`, held while the warp opens and waits (Door_Warp1's WarpAppear and ChildWarpIdle).
const SFX_HOLE: u16 = 0x2825;

/// Lair pilot only. Bubble bursts from the boss and larvae, then
/// projected bubbles submitted to the renderer.
#[cfg(feature = "bosspilot")]
#[no_mangle]
pub static mut OOT_LAIR_SPRAY: [u32; 3] = [0; 3];

pub enum Op<'a, 'b> {
    DrawSprays { world: &'a World, camera: &'a psx_gte::math::Mat3I16, camera_t: [i32; 3] },
    ReleaseChildren { pool: &'a mut crate::actors::ActorSystem },
    /// The warp and hit effects update after Gohma.
    Tick { pool: &'a mut crate::actors::ActorSystem, world: &'a mut World, link: &'a mut Player, model: Option<&'a Skm<'b>>, cam: &'a mut FollowCam },
    /// Link's pose in the lair's own clips (`World::cs`): 2 turning to look at Gohma, 3 throwing a nut, 6 in the blue warp.
    Pose { world: &'a World, bank: &'a Skm<'b>, skm: &'a Skm<'b>, link: &'a Player, pose: &'a mut Pose },
}

ovl! {
pub fn run(op: Op<'_, '_>) {
    match op {
        Op::DrawSprays { world, camera, camera_t } => crate::goma::draw_sprays(&world.brood, camera, camera_t),
        Op::ReleaseChildren { pool } => pool.publish_gohma_children(None),
        Op::Tick { world, pool, link, model, cam } => {
            // Draw from a private copy so a visual effect cannot alter a
            // child's behaviour or the reward from a later hit.
            let mut seed = world.rand;
            let floor = W::units(link.floor_y);
            let brood = &mut world.brood;
            let bits = core::mem::take(&mut brood.bursts);
            #[cfg(feature = "bosspilot")]
            // SAFETY: one foreground tick owns the lair.
            unsafe {
                OOT_LAIR_SPRAY[0] += u32::from(bits >> 3);
                OOT_LAIR_SPRAY[1] += (bits & 7).count_ones();
            }
            if bits & 8 != 0 {
                crate::goma::spray(brood, &mut seed, world.boss.focus, floor);
            }
            for i in 0..3 {
                if bits & (1 << i) != 0 {
                    if let Some(l) = brood.larvae[i].as_ref() {
                        let [x, y, z] = l.pos;
                        crate::goma::spray(brood, &mut seed, [x, y + W::units(20), z], floor);
                    }
                }
            }
            pool.publish_gohma_children(Some(&world.brood));
            tick(world, link, model, cam);
        }

        Op::Pose { world, bank, skm, link, pose } => {
            let (clip, at, root) = (usize::from(world.cs - 2).min(2), (world.link_frame2 as u32) << 11, rot_y16(link.shape_yaw));
            // `Player_AnimChangeOnceMorphAdjustedZeroRootYawSpeed` (PLAYER_CSACTION_11, func_80851094): -8 morph frames at 1.5 an
            // update, 768 of 4096 an update, and `link_frame2` gains 2 an update.
            let weight = 384 * world.link_frame2;
            if clip == 2 && weight < 4096 {
                // SAFETY: single-threaded; cleared again after the call.
                unsafe { crate::skeleton::ZERO_MORPH_SOURCE_YAW = true; }
                pose.compute_q12_morph(bank, (skm, usize::from(link.anim.anim), link.anim.frame.max(0) as u32), (bank, clip, at), weight, &root);
                unsafe { crate::skeleton::ZERO_MORPH_SOURCE_YAW = false; }
            } else {
                pose.compute_q12_with_root(bank, clip, at, &root, None);
            }
        }
    }
}
}

ovl! {
/// `Math_SmoothStepToF` on an integer (alpha) value toward `target`.
fn step_to(value: &mut i32, target: i32, fraction_q12: i32, step: i32) {
    let mut amount = ((target - *value) * fraction_q12) >> 12;
    amount = amount.clamp(-step, step);
    if amount == 0 && *value != target { amount = if target > *value { 1 } else { -1 }; }
    *value += amount;
}
}

ovl! {
/// `DoorWarp1_WarpAppear`, `DoorWarp1_ChildWarpIdle` and `DoorWarp1_ChildWarpOut` of the blue warp: it grows out of the floor, waits
/// for Link within 60 units, then lifts him in its light and, 100 updates later, takes him out through a white fade.
fn tick(world: &mut World, link: &mut Player, model: Option<&Skm<'_>>, cam: &mut FollowCam) {
    let Some(w) = world.warp.as_mut() else { return };
    w.scroll = w.scroll.wrapping_add(((4096 - (2 * 4096 - w.portal_lift.0) * 10 / 17) * 15) >> 12);
    w.frames = w.frames.wrapping_add(1);
    if w.phase < 2 { crate::sfx::play_id(SFX_HOLE); }
    match w.phase {
        0 => {
            step_to(&mut w.ray_alpha, 255, 1638, 10);
            step_to(&mut w.warp_alpha, 255, 1638, 10);
            if w.portal_xz < 120 { w.portal_xz += 4; }
            if w.ray_xz < 230 { w.ray_xz += 4; } else { w.phase = 1; }
        }
        1 => {
            let (dx, dz) = (W(link.pos[0]) - w.pos[0], W(link.pos[2]) - w.pos[2]);
            let near = dx * dx + dz * dz < W::units(60) * W::units(60)
                && W(link.pos[1]) - W::units(20) < w.pos[1] && w.pos[1] < W(link.pos[1]) + W::units(20);
            if near {
                crate::enemy_sfx(SFX_ENTER);
                w.phase = 2;
                // func_80851788 sets the heading and caps the incoming speed. The lair owns movement
                // during the cutscene, so keep it separate from the normal player integration.
                link.yaw = crate::fixed::yaw_of(-dx.0, -dz.0);
                link.shape_yaw = link.yaw;
                w.walk_speed = gohma::warp_speed(link.speed_xz);
                link.speed_xz = 0;
                world.cs = 5;
                (w.cam_eye, w.cam_at, w.cam_fov) = (cam.eye, cam.at, cam.fov);
            }
        }
        _ => {
            step_to(&mut w.ray_alpha, 0, 819, 6);
            w.timer += 1;
            if w.portal_lift < S::int(2) { w.portal_lift = (w.portal_lift + S::ratio(1, 100)).min(S::int(2)); }
            if w.ray_lift < S::int(10) { w.ray_lift = (w.ray_lift + S::ratio(2, 100)).min(S::int(10)); }
            // func_80851828 changes to PLAYER_CSACTION_11 when ++actionVar2 > 20.
            link.speed_xz = 0;
            if w.timer <= 21 {
                let walking = w.walk_speed != 0;
                gohma::warp_walk(&mut link.pos, w.pos, &mut link.yaw, &mut w.walk_speed);
                link.shape_yaw = link.yaw;
                if let (true, Some(skm)) = (walking, model) { link.cue_walk(skm, i32::from(w.walk_speed)); }
            } else if world.cs == 5 {
                (world.cs, world.link_frame2) = (6, 0);
            } else {
                world.link_frame2 = (world.link_frame2 + 2).min(2 * 69);
            }
            // DoorWarp1_ChildWarpOut checks unk_1B2 (initially one) before incrementing it.
            if w.timer > 100 {
                if w.lift_v < 10 << 8 { w.lift_v += 26; }
                // Actor_UpdatePos: R_UPDATE_RATE * 0.5 of the speed an update.
                w.lift += w.lift_v * 3 / 2;
                link.pos[1] = w.pos[1].0 + w.lift;
                link.vel_y = 0;
                world.warp_exit = true;
            }
            camera(w, cam);
        }
    }
}
}

ovl! {
/// OnePointCutscene 9703 (`DoorWarp1_ChildWarpIdle`), Camera_Unique9 under CAM_SET_CS_C: the letterbox large and no HUD while it runs. Its
/// keyframes: 60 updates holding the view Link stepped in with (action 15, flags 0x0101), 30 on the warp from (0, 20, 40) above its
/// centre looking at (0, 28, 0), fov 50 (action 15, flags 0x4242: the warp's world position, its yaw 0), then 120 turning about that
/// point 2 degrees an update, at and eye following Link's rise at 0.4 and the fov easing toward 180 at step 0.4 (action 13). The scene
/// changes 100 updates in, during the third.
fn camera(w: &Warp, cam: &mut FollowCam) {
    let t = i32::from(w.timer);
    let base = [w.pos[0].0, w.pos[1].0, w.pos[2].0];
    if t <= 60 {
        (cam.eye, cam.at, cam.fov) = (w.cam_eye, w.cam_at, w.cam_fov);
    } else if t <= 90 {
        cam.at = [base[0], base[1] + (28 << 8), base[2]];
        cam.eye = [base[0], base[1] + (20 << 8), base[2] + (40 << 8)];
        cam.fov = 50 << 12;
    } else {
        // Camera_Unique9 action 13: `yaw += CAM_DEG_TO_BINANG(2)` about at; F32_LERPIMPINV(fov, 180, timer) then Camera_LERPCeilF at 0.4.
        let (s, c) = (nf::sin_q15(364), nf::cos_q15(364));
        let (x, z) = (cam.eye[0] - cam.at[0], cam.eye[2] - cam.at[2]);
        cam.eye[0] = cam.at[0] + ((x * c + z * s) >> 15);
        cam.eye[2] = cam.at[2] + ((z * c - x * s) >> 15);
        // `at.y += playerPosDelta.y * 0.4`: the view follows Link's rise.
        cam.at[1] += w.lift_v * 3 / 5;
        cam.eye[1] += w.lift_v * 3 / 5;
        let left = (211 - t).max(1);
        cam.fov += ((180 << 12) - cam.fov) / left * 2 / 5;
    }
    cam.eye_next = cam.eye;
    // CAM_SET_CS_C's interface: CAM_LETTERBOX_LARGE (Letterbox_Update, 10 lines an update) and HUD_VISIBILITY_NOTHING_ALT.
    cam.interface.letterbox = (cam.interface.letterbox + 10).min(crate::talk_math::LETTERBOX_LARGE);
    cam.interface.hidden = true;
}
}
