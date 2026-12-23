//! Scene behavior roots. State and services remain owned by Play.
//! Typed roots remain ordinary Rust; supported admission owns their code lease.
//! Roots stay out of line so LTO cannot erase a packing/admission boundary.
//! Central multi-function/cold-rodata packing is required before guest use.
pub mod forest;
pub mod shop;
pub mod shop_play;
pub mod mode;

pub mod admission;

pub mod calls;
pub mod consumer;

mod layout;
pub use layout::Class;
mod veneers;
mod typed_callback;

pub mod player_services;

pub mod treemouth_actor;
// Original En_Box bank; publication/caller wiring must precede use.
pub mod box_profile;

pub mod karebaba_profile;

pub mod camera_profile;
pub mod treasure_light_profile;

pub mod collision_engine;

pub mod player_action_profile;
pub mod player_action_services;

pub mod hud_profile;

pub mod dungeon;
pub mod skulltula;
pub mod skullwall;
pub mod door;
pub mod gohma;
pub mod eggs;
pub mod story;
pub mod nightmare;
pub mod room;
pub mod dive;
pub mod ocarina;
pub mod puzzles;
pub mod arrow;
pub mod pause;
pub mod lift;
pub mod villager;
pub mod world;
pub mod sword;
pub mod prologue;
