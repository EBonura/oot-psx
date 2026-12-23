mod options;
use options::{Effect, Options};
fn main() {
    let vals: [i32; 7] = [-80, -31, -30, 0, 30, 31, 80];
    let axis = |v: i32| if v.abs() > 30 { v.signum() } else { 0 };
    for sound in 0..4 {
        for hold in [false, true] {
            for target_row in [false, true] {
                for x in vals {
                    for y in vals {
                        for b in 0..4 {
                            let mut opt = Options {
                                sound,
                                hold,
                                target_row,
                            };
                            let (cues, writes) =
                                match opt.tick(axis(x), axis(y), b & 1 != 0, b & 2 != 0) {
                                    Effect::None => (0, 0),
                                    Effect::Cursor => (1, 0),
                                    Effect::Decide => (2, 0),
                                    Effect::CursorTwice => (11, 0),
                                    Effect::CursorDecide => (12, 0),
                                    Effect::Confirm(bytes) => {
                                        assert_eq!(bytes, [sound, hold as u8]);
                                        (2, 1)
                                    }
                                };
                            println!(
                                "{} {} {} {} {}",
                                opt.sound, opt.hold as u8, opt.target_row as u8, cues, writes
                            );
                        }
                    }
                }
            }
        }
    }
}
