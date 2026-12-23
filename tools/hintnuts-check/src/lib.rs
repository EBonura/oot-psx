//! Host checks of the Deku scrub's logic: the actual `hintnuts.rs` against the cooked skeleton, with scripted contexts instead of the
//! game. No GPU or guest claim. `cargo test --release --manifest-path tools/hintnuts-check/Cargo.toml -- --nocapture`.
#![allow(dead_code, unused_imports)]
#![feature(optimize_attribute)]
#[path = "../../../game/src/fixed.rs"] pub mod fixed;
#[path = "../../../game/src/wdiv.rs"] pub mod wdiv;
#[path = "../../../game/src/nf.rs"] pub mod nf;
#[path = "../../../game/src/skeleton.rs"] pub mod skeleton;
#[path = "../../../game/src/skel_anim.rs"] pub mod skel_anim;
#[path = "../../../game/src/actor_owner.rs"] pub mod dyna_owners;
#[path = "../../../game/src/attention.rs"] pub mod attention;
#[path = "../../../game/src/attention_math.rs"] mod attention_math;
#[path = "../../../game/src/hintnuts.rs"] pub mod hintnuts;
#[path = "../../../game/src/skm_material.rs"] pub mod skm_material;
#[path = "../../../game/src/titlecam.rs"] pub mod titlecam;
#[path = "../../../game/src/cam_roll.rs"] pub mod cam_roll;
pub use dyna_owners as actor_owner;
#[path = "../../../game/src/item_hits.rs"] pub mod item_hits;
#[path = "../../../game/src/karebaba.rs"] pub mod karebaba;
#[path = "../../../game/src/death_fx.rs"] pub mod death_fx;
// Host checks run effects without a sound device.
pub mod sfx { pub fn play_id(_: u16) {} }
#[path = "../../../game/src/player_body.rs"] pub mod player_body;
#[path = "../../../game/src/sword_collision.rs"] pub mod sword_collision;
#[path = "../../../game/src/shield_collision.rs"] pub mod shield_collision;
/// The collision the scrub reads: a flat floor at y = 400 and no walls (the real service is checked by the journeys).
pub mod collision {
    pub struct Col<'a>(pub core::marker::PhantomData<&'a ()>);
    impl<'a> Col<'a> {
        pub fn sph_vs_wall(&self, _next: [i32; 3], _prev: [i32; 3], _radius: i32, _height: i32) -> Option<([i32; 3], u16)> { None }
        pub fn normal(&self, _poly: u16) -> [i32; 3] { [0; 3] }
        pub fn entity_floor(&self, _x: i32, _y: i32, _z: i32) -> Option<(i32, u16)> { Some((400, 0)) }
    }
}
#[path = "../../../game/src/actors/data.rs"] mod actors_data;
pub mod actors { pub use super::actors_data::*; }
