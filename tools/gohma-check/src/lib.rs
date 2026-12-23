//! Host checks of Gohma's logic: the actual `gohma.rs` state machine and its bank reader against the cooked bank, with scripted
//! contexts instead of the game. No GPU or guest claim.
#![allow(dead_code, unused_imports)]
#![feature(optimize_attribute)]
#[path = "../../../game/src/fixed.rs"] pub mod fixed;
#[path = "../../../game/src/death_fx.rs"] pub mod death_fx;
// Host checks run effects without a sound device.
pub mod sfx { pub fn play_id(_: u16) {} }
#[path = "../../../game/src/wdiv.rs"] pub mod wdiv;
#[path = "../../../game/src/nf.rs"] pub mod nf;
#[path = "../../../game/src/skeleton.rs"] pub mod skeleton;
#[path = "../../../game/src/skel_anim.rs"] pub mod skel_anim;
#[path = "../../../game/src/gohma_bank.rs"] pub mod gohma_bank;
#[path = "../../../game/src/gohma.rs"] pub mod gohma;
#[path = "../../../game/src/blade_damage.rs"] pub mod sword;
// goma.rs twice, as in the game (main.rs): the lair's copy and the placed eggs' copy; the brood (`goma_game!`) is game-only.
macro_rules! goma_game { ($($item:item)*) => {} }
#[allow(unused_macros)] macro_rules! goma_section { () => { ".text" } }
macro_rules! goma_lair { () => { true } }
#[path = "../../../game/src/goma.rs"] pub mod goma;
macro_rules! goma_lair { () => { false } }
#[path = "../../../game/src/goma.rs"] pub mod goma_eggs;
#[path = "../../../game/src/titlecam.rs"] pub mod titlecam;
#[path = "../../../game/src/cam_roll.rs"] pub mod cam_roll;
#[path = "../../../game/src/actor_owner.rs"] pub mod actor_owner;
#[path = "../../../game/src/item_hits.rs"] pub mod item_hits;
#[path = "../../../game/src/karebaba.rs"] pub mod karebaba;
#[path = "../../../game/src/skm_material.rs"] pub mod skm_material;
#[path = "../../../game/src/skel_ratio.rs"] pub mod skel_ratio;
/// The collision the boss reads: a flat floor at y = -640 and no walls (the real service is checked by the journeys).
pub mod collision {
    pub struct Col<'a>(pub core::marker::PhantomData<&'a ()>);
    impl<'a> Col<'a> {
        pub fn sph_vs_wall(&self, _next: [i32; 3], _prev: [i32; 3], _radius: i32, _height: i32) -> Option<([i32; 3], u16)> { None }
        pub fn normal(&self, _poly: u16) -> [i32; 3] { [0; 3] }
        pub fn entity_floor(&self, _x: i32, _y: i32, _z: i32) -> Option<(i32, u16)> { Some((-640, 0)) }
    }
}
#[path = "../../../game/src/actors/data.rs"] mod actors_data;
pub mod actors { pub use super::actors_data::*; }

#[test]
fn warp_motion_matches_wide_q12_at_every_heading() {
    for heading in i16::MIN..=i16::MAX {
        for incoming in [0, 1, fixed::ONE, 5 * fixed::ONE / 2] {
            let mut pos = [0; 3];
            let mut yaw = heading;
            let mut speed = gohma::warp_speed(incoming);
            let v = i32::from(speed);
            let step = |d| (fixed::mul(v, d) * 3) >> 5;
            gohma::warp_walk(&mut pos, [nf::W::ZERO; 3], &mut yaw, &mut speed);
            assert_eq!(pos, [step(fixed::sin(heading)), 0, step(fixed::cos(heading))]);
        }
    }
}
