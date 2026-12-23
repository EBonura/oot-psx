//! ObjSyokudai_Update and ObjSyokudai_Draw advance tile 1 by -20
//! quarter-texels per update. Keep the cooker and runtime phase grid identical.
pub const PHASES: usize = 6;

#[inline(always)]
pub const fn frame(tick: u8) -> usize {
    let scroll = (tick as usize).wrapping_mul(0usize.wrapping_sub(20)) & 511;
    ((scroll * PHASES + 256) / 512) % PHASES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_phase_including_wrap_and_half_steps() {
        let mut counts = [0usize; PHASES];
        for tick in 0..=255u8 {
            let phase = frame(tick);
            counts[phase] += 1;
            let scroll = (-20 * i32::from(tick)).rem_euclid(512);
            let center = ((phase * 512) / PHASES) as i32;
            assert!(((center - scroll + 256).rem_euclid(512) - 256).abs() <= (256 / PHASES + 1) as i32);
            assert_eq!(frame(tick.wrapping_add(128)), phase);
        }
        assert!(counts.iter().all(|n| *n > 0));
    }
}
