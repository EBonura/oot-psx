//! The real collision stack plus the fixed-point and f32 `camera_collision`, for a differential test on the
//! cooked Kokiri scene (`data/scenes/spot04_scene.col`, ROM-derived, not in the repo).
#![allow(dead_code, warnings)]
#![feature(optimize_attribute)]
#[path = "../../../game/src/wdiv.rs"]
pub mod wdiv;
#[path = "../../../game/src/karebaba_sin.rs"]
pub mod karebaba_sin;
pub mod karebaba {
    pub use super::karebaba_sin as native;
}
#[path = "../../../game/src/nf.rs"]
pub mod nf;
#[path = "../../../game/src/skm_material.rs"]
pub mod skm_material;
#[path = "../../../game/src/skeleton.rs"]
pub mod skeleton;
#[path = "../../../game/src/prm.rs"]
pub mod prm;
#[path = "../../../game/src/camera.rs"]
pub mod camera;
#[path = "../../../game/src/titlecam.rs"]
pub mod titlecam;
#[path = "../../../game/src/cam_roll.rs"]
pub mod cam_roll;
#[path = "../../../game/src/dyna_pool.rs"]
pub mod dyna_pool;
#[path = "../../../game/src/fixed.rs"]
pub mod fixed;
#[path = "../../../game/src/actor_owner.rs"]
pub mod actor_owner;
#[path = "../../../game/src/dynamic_floor.rs"]
pub mod dynamic_floor;
#[path = "../../../game/src/dyna_owners.rs"]
pub mod dyna_owners;
#[path = "../../../game/src/sword_collision.rs"]
pub mod sword_collision;
#[path = "../../../game/src/collision.rs"]
pub mod collision;
#[path = "../../../game/src/camera_collision.rs"]
pub mod camera_collision;

/// The f32 camera collision, verbatim from a790b54 with its paths retargeted to the real collision stack.
#[path = "../../fixed-check/oracle/camera_collision_f32.rs"]
pub mod o_camera_collision;
pub mod oracle {
    pub use super::{collision, dyna_owners};
    pub use super::o_camera_collision as camera_collision;
}

/// Crate-private doors of the real modules, for the tests.
pub fn transform<'b>(source: &collision::Col, words: &'b mut [u32], yaw: i16, origin: [i32; 3], divisor: i32) -> Option<collision::Col<'b>> {
    let rotation = skeleton::rot_y16(yaw);
    source.transform_background_vertices_owned(words, &rotation, origin, divisor, None)
}
