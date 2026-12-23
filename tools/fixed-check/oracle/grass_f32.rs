//! Original En_Kusa type1 cut/regrowth action.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage { Whole, Cut, Growing }

pub fn pack(stage: Stage, timer: u16) -> i32 { ((stage as u32) << 16 | u32::from(timer)) as i32 }
pub fn stage(value: i32) -> Stage {
    match (value as u32) >> 16 { 1 => Stage::Cut, 2 => Stage::Growing, _ => Stage::Whole }
}
pub fn timer(value: i32) -> u16 { value as u16 }

/// EnKusa_SetScaleSmall followed by the original Math_StepToF increments.
/// Recompute the short native float sequence before quantising the draw matrix;
/// repeated Q12 rounding would change the growth shape and completion tick.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn regrow_scale(ticks: i32) -> ([i32; 3], bool) {
    let (mut x, mut y) = (0.120000005f32, 0.16000001f32);
    for _ in 0..ticks.clamp(0, 26) {
        x = (x + 0.011f32).min(0.4);
        y = (y + 0.014f32).min(0.4);
    }
    ([(x * 4096.0) as i32, (y * 4096.0) as i32, (x * 4096.0) as i32], x == 0.4 && y == 0.4)
}


