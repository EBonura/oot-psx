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
    // x starts at 0.12 and grows 0.011 a tick, y at 0.16 and 0.014, both capped at 0.4. Millionths
    // are exact for these constants; the Q12 results truncate like the float casts.
    let ticks = ticks.clamp(0, 26);
    let x = (120_000 + 11_000 * ticks).min(400_000);
    let y = (160_000 + 14_000 * ticks).min(400_000);
    let q12 = |millionths: i32| millionths * 4096 / 1_000_000;
    ([q12(x), q12(y), q12(x)], x == 400_000 && y == 400_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_asymmetric_growth_completes_on_native_tick() {
        assert_eq!(regrow_scale(0), ([491, 655, 491], false));
        assert_eq!(regrow_scale(18).0[1], 1638);
        assert!(!regrow_scale(25).1);
        assert_eq!(regrow_scale(26), ([1638; 3], true));
    }
}
