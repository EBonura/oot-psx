//! The real `cam_roll.rs`, with the sine the guest takes from `fixed` supplied here (binang in, Q12 out).
#![allow(dead_code)]
#![feature(optimize_attribute)]
pub mod fixed {
    pub fn sin(a: i16) -> i32 {
        ((a as u16 as f64 / 65536.0 * std::f64::consts::TAU).sin() * 4096.0).round() as i32
    }
    pub fn cos(a: i16) -> i32 {
        sin(a.wrapping_add(0x4000))
    }
}
#[path = "../../../game/src/cam_roll.rs"]
pub mod cam_roll;
#[path = "../../../game/src/wake_clip.rs"]
pub mod wake_clip;
