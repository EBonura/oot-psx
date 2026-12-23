//! Host tests for the item modules. `cargo test --release --manifest-path tools/items-check/Cargo.toml`.
#![allow(dead_code)]
#![feature(optimize_attribute)]
#[path = "../../../game/src/wdiv.rs"]
pub mod wdiv;
#[path = "../../../game/src/nf.rs"]
pub mod nf;
#[path = "../../../game/src/actor_owner.rs"]
pub mod actor_owner;
#[path = "../../../game/src/item_hits.rs"]
pub mod item_hits;
#[path = "../../../game/src/death_fx.rs"]
pub mod death_fx;
// Item tests run the effects without a sound device, like player-check.
pub mod sfx {
    pub fn play_id(_: u16) {}
}
#[path = "../../../game/src/karebaba.rs"]
pub mod karebaba;
pub mod fixed {
    pub use psx_math::int32::isqrt_i32 as isqrt;
    /// As game/src/fixed.rs.
    pub fn sin(a: i16) -> i32 {
        crate::skeleton::sin16(a) as i32
    }
    pub fn cos(a: i16) -> i32 {
        sin(a.wrapping_add(0x4000))
    }
    /// Verbatim from game/src/fixed.rs.
    pub fn scaled_step_to_s(v: &mut i16, target: i16, step: i16) -> bool {
        if step != 0 {
            let mut s = step as i32;
            if (v.wrapping_sub(target) as i16) > 0 { s = -s; }
            *v = v.wrapping_add(((s * 3) / 2) as i16);
            if ((v.wrapping_sub(target) as i16) as i32 * s) >= 0 { *v = target; return true; }
        } else if target == *v { return true; }
        false
    }
}
#[path = "../../../game/src/actors/data.rs"]
pub mod actors;
#[path = "../../../game/src/c_items.rs"]
pub mod c_items;
#[path = "../../../game/src/player_items.rs"]
pub mod player_items;
#[path = "../../../game/src/seed.rs"]
pub mod seed;
#[path = "../../../game/src/player_stance.rs"]
pub mod player_stance;
#[path = "../../../game/src/save.rs"]
pub mod save;
#[path = "../../../game/src/skeleton.rs"] pub mod skeleton;
#[path = "../../../game/src/skel_anim.rs"] pub mod skel_anim;
#[path = "../../../game/src/skm_material.rs"] pub mod skm_material;
