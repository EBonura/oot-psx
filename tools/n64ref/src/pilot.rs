//! Closed-loop input script for `retail-capture`.
//!
//! The recorded tape is open loop: it presses buttons at fixed frames. Walking Link to a
//! place needs the game's own state, so a pilot script steps through inputs that end when
//! a number read from RDRAM (Link's world position) crosses a threshold, the way the port's
//! journeys do. One script line is one step:
//!
//! ```text
//! # buttons   stickX stickY  end
//! l2          23     57      until pz le 480 timeout 600
//! -           128    128     hold 7
//! b           128    128     hold 4
//! ```
//!
//! `buttons` is `-` or a comma list of the names `retail-capture --press` takes. The stick
//! uses the 0..255 DualShock scale the journeys use (128 is centre, 0 is up). `until`
//! compares `px`, `py` or `pz` (Link's world position, whole units) or `cy` (camera yaw) and ends the step on the
//! first frame the comparison holds; a step whose condition already holds is skipped, and
//! `timeout` (frames, default 1200) ends it regardless.

use std::os::raw::c_uint;

/// A number the pilot can wait on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
    /// Yaw of the camera looking from its eye to its target, `-0x8000..0x7FFF`.
    CameraYaw,
}

/// Comparison of an axis with a threshold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Le,
    Ge,
}

/// When a step ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Hold(u64),
    Until { axis: Axis, cmp: Cmp, value: i32 },
    /// Steer toward a point on the ground until within `radius` of it (the stick is worked out each
    /// frame from the camera's yaw, so the step ignores its own stick fields).
    Goto { x: i32, z: i32, radius: i32 },
}

/// Link's placement, written into RDRAM on the first frame of a `tele` step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Teleport {
    pub pos: [f32; 3],
    pub yaw: u16,
    /// `warp ENTRANCE`: instead of placing Link, start a scene change to this entrance index (the capture writes
    /// `play->nextEntranceIndex` and sets the transition trigger, as an exit does).
    pub warp: Option<u16>,
    /// `poke ADDRESS SIZE VALUE` (SIZE 1, 2 or 4): write that big-endian value to RDRAM instead.
    pub poke: Option<(u32, u8, i32)>,
}

/// What the pilot asks for on one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Output {
    /// Bit `n` set holds libretro joypad id `n`.
    pub buttons: u32,
    pub x: i16,
    pub y: i16,
    pub teleport: Option<Teleport>,
}

/// One input held until its end.
#[derive(Clone, Debug)]
pub struct Step {
    pub teleport: Option<Teleport>,
    /// Bit `n` set holds libretro joypad id `n`.
    pub buttons: u32,
    pub x: i16,
    pub y: i16,
    pub end: End,
    pub timeout: u64,
    pub label: String,
}

/// Where Link is, when the pilot needs to know.
pub trait Probe {
    fn position(&self) -> Option<[i32; 3]>;
    fn camera_yaw(&self) -> Option<i32>;
}

/// The script and how far it has run.
pub struct Pilot {
    steps: Vec<Step>,
    index: usize,
    in_step: u64,
}

fn button_id(name: &str) -> Result<c_uint, String> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "b" => 0,
        "y" => 1,
        "select" => 2,
        "start" => 3,
        "up" => 4,
        "down" => 5,
        "left" => 6,
        "right" => 7,
        "a" => 8,
        "x" => 9,
        "l" => 10,
        "r" => 11,
        "l2" => 12,
        "r2" => 13,
        _ => return Err(format!("bad button {name}")),
    })
}

/// Stick axis from the 0..255 scale to the libretro range.
fn stick(raw: &str) -> Result<i16, String> {
    let v: i32 = raw.parse().map_err(|_| format!("bad stick value {raw}"))?;
    if !(0..=255).contains(&v) {
        return Err(format!("stick value {v} outside 0..255"));
    }
    Ok(((v - 128) * 256).clamp(-32767, 32767) as i16)
}

/// `@yaw FROM TO`: sticks written for a camera looking along yaw FROM (`s16` units) are turned to
/// give the same world heading under a camera looking along TO; `@yaw` alone ends the turn.
fn parse_yaw(args: &str) -> Result<Option<(i32, i32)>, String> {
    let w: Vec<&str> = args.split_whitespace().collect();
    match w.as_slice() {
        [] => Ok(None),
        [from, to] => Ok(Some((
            from.parse().map_err(|_| format!("bad yaw {from}"))?,
            to.parse().map_err(|_| format!("bad yaw {to}"))?,
        ))),
        _ => Err("@yaw takes FROM TO or nothing".into()),
    }
}

/// Stick (libretro range, up is negative y) that moves Link the way `(x, y)` does under a camera
/// with yaw `from`, but under a camera with yaw `to`.
fn turn_stick(x: i16, y: i16, from: i32, to: i32) -> (i16, i16) {
    let angle = |yaw: i32| f64::from(yaw) / 32768.0 * std::f64::consts::PI;
    let (sx, sy) = (f64::from(x), -f64::from(y));
    let turn = angle(from) - angle(to);
    let (s, c) = turn.sin_cos();
    // World heading is `sy * forward + sx * right`; forward is (sin yaw, cos yaw) and right is
    // (-cos yaw, sin yaw) in (x, z), so a turn of the camera by `turn` turns the stick by `turn`.
    let (nx, ny) = (sx * c - sy * s, sx * s + sy * c);
    (nx.round().clamp(-32767.0, 32767.0) as i16, (-ny).round().clamp(-32767.0, 32767.0) as i16)
}

fn parse_step(line: &str, label: &str, turn: Option<(i32, i32)>) -> Result<Step, String> {
    let w: Vec<&str> = line.split_whitespace().collect();
    if w[0] == "poke" {
        let parse = |s: &str| -> Result<i64, String> {
            s.strip_prefix("0x").map_or_else(|| s.parse(), |h| i64::from_str_radix(h, 16)).map_err(|_| format!("bad number {s} in {line}"))
        };
        let (address, size, value) = match w.as_slice() {
            [_, a, s, v] => (parse(a)? as u32, parse(s)? as u8, parse(v)? as i32),
            _ => return Err(format!("poke needs ADDRESS SIZE VALUE: {line}")),
        };
        if !matches!(size, 1 | 2 | 4) {
            return Err(format!("poke size is 1, 2 or 4: {line}"));
        }
        return Ok(Step {
            teleport: Some(Teleport { pos: [0.0; 3], yaw: 0, warp: None, poke: Some((address, size, value)) }),
            buttons: 0,
            x: 0,
            y: 0,
            end: End::Hold(1),
            timeout: 1,
            label: label.to_string(),
        });
    }
    if w[0] == "warp" {
        let entrance: u16 = match w.as_slice() {
            [_, n] => n.strip_prefix("0x").map_or_else(|| n.parse(), |h| u16::from_str_radix(h, 16)).map_err(|_| format!("bad entrance {n}"))?,
            _ => return Err(format!("warp needs ENTRANCE: {line}")),
        };
        return Ok(Step {
            teleport: Some(Teleport { pos: [0.0; 3], yaw: 0, warp: Some(entrance), poke: None }),
            buttons: 0,
            x: 0,
            y: 0,
            end: End::Hold(1),
            timeout: 1,
            label: label.to_string(),
        });
    }
    if w[0] == "tele" {
        if w.len() != 5 {
            return Err(format!("tele needs X Y Z YAW: {line}"));
        }
        let num = |i: usize| -> Result<f32, String> { w[i].parse().map_err(|_| format!("bad number {}", w[i])) };
        let yaw: i32 = w[4].parse().map_err(|_| format!("bad yaw {}", w[4]))?;
        return Ok(Step {
            teleport: Some(Teleport { pos: [num(1)?, num(2)?, num(3)?], yaw: (yaw & 0xFFFF) as u16, warp: None, poke: None }),
            buttons: 0,
            x: 0,
            y: 0,
            end: End::Hold(1),
            timeout: 1,
            label: label.to_string(),
        });
    }
    if w.len() < 4 {
        return Err(format!("short step: {line}"));
    }
    let mut buttons = 0u32;
    if w[0] != "-" {
        for name in w[0].split(',') {
            buttons |= 1 << button_id(name)?;
        }
    }
    let (mut x, mut y) = (stick(w[1])?, stick(w[2])?);
    if let Some((from, to)) = turn {
        (x, y) = turn_stick(x, y, from, to);
    }
    let mut timeout = 1200;
    let end = match w[3] {
        "hold" => {
            let n: u64 = w.get(4).and_then(|v| v.parse().ok()).ok_or("hold needs frames")?;
            if n == 0 {
                return Err("hold must be positive".into());
            }
            if w.len() > 5 {
                return Err(format!("trailing words after hold: {line}"));
            }
            End::Hold(n)
        }
        "goto" => {
            let num = |i: usize| -> Result<i32, String> {
                w.get(i).ok_or(format!("goto needs X Z: {line}"))?.parse().map_err(|_| format!("bad goto number in {line}"))
            };
            let radius = if w.len() > 6 && w[6] != "timeout" { num(6)? } else { 12 };
            let rest = if w.len() > 6 && w[6] != "timeout" { 7 } else { 6 };
            if w.len() > rest {
                if w.len() == rest + 2 && w[rest] == "timeout" {
                    timeout = w[rest + 1].parse().map_err(|_| format!("bad timeout in {line}"))?;
                } else {
                    return Err(format!("trailing words after goto: {line}"));
                }
            }
            End::Goto { x: num(4)?, z: num(5)?, radius }
        }
        "until" => {
            if w.len() < 7 {
                return Err(format!("until needs axis, comparison and value: {line}"));
            }
            let axis = match w[4] {
                "px" => Axis::X,
                "py" => Axis::Y,
                "pz" => Axis::Z,
                "cy" => Axis::CameraYaw,
                other => return Err(format!("bad axis {other}")),
            };
            let cmp = match w[5] {
                "le" => Cmp::Le,
                "ge" => Cmp::Ge,
                other => return Err(format!("bad comparison {other}")),
            };
            let value: i32 = w[6].parse().map_err(|_| format!("bad value {}", w[6]))?;
            if w.len() == 9 && w[7] == "timeout" {
                timeout = w[8].parse().map_err(|_| format!("bad timeout {}", w[8]))?;
            } else if w.len() != 7 {
                return Err(format!("trailing words after until: {line}"));
            }
            End::Until { axis, cmp, value }
        }
        other => return Err(format!("bad step end {other}")),
    };
    Ok(Step { teleport: None, buttons, x, y, end, timeout, label: label.to_string() })
}

/// Full stick toward ground point (x, z) given where Link is and where the camera looks.
fn goto_stick(probe: &dyn Probe, x: i32, z: i32) -> Option<(i16, i16)> {
    let p = probe.position()?;
    let cam = f64::from(probe.camera_yaw()?) / 32768.0 * std::f64::consts::PI;
    let (dx, dz) = (f64::from(x - p[0]), f64::from(z - p[2]));
    let rel = dx.atan2(dz) - cam;
    // right = -sin(rel), forward = cos(rel); up is negative y.
    let (sx, sy) = (-rel.sin(), rel.cos());
    Some(((sx * 32512.0).round() as i16, (-sy * 32512.0).round() as i16))
}

impl Pilot {
    /// Parse a script; `#` starts a comment, and the comment above a step labels it.
    pub fn parse(text: &str) -> Result<Pilot, String> {
        let mut steps = Vec::new();
        let mut label = String::new();
        let mut turn: Option<(i32, i32)> = None;
        for (n, raw) in text.lines().enumerate() {
            let (code, comment) = raw.split_once('#').unwrap_or((raw, ""));
            let code = code.trim();
            if code.is_empty() {
                if !comment.trim().is_empty() {
                    label = comment.trim().to_string();
                }
                continue;
            }
            if let Some(args) = code.strip_prefix("@yaw") {
                turn = parse_yaw(args).map_err(|e| format!("line {}: {e}", n + 1))?;
                continue;
            }
            steps.push(parse_step(code, &label, turn).map_err(|e| format!("line {}: {e}", n + 1))?);
        }
        if steps.is_empty() {
            return Err("empty pilot script".into());
        }
        Ok(Pilot { steps, index: 0, in_step: 0 })
    }

    /// True once every step has run.
    pub fn done(&self) -> bool {
        self.index >= self.steps.len()
    }

    /// The step now running, for logging.
    pub fn current(&self) -> Option<(usize, &Step)> {
        self.steps.get(self.index).map(|s| (self.index, s))
    }

    fn ended(&self, step: &Step, probe: &dyn Probe) -> bool {
        match step.end {
            End::Hold(n) => self.in_step >= n,
            End::Goto { x, z, radius } => {
                if self.in_step >= step.timeout {
                    return true;
                }
                probe.position().is_some_and(|p| {
                    let (dx, dz) = (i64::from(x - p[0]), i64::from(z - p[2]));
                    dx * dx + dz * dz <= i64::from(radius) * i64::from(radius)
                })
            }
            End::Until { axis, cmp, value } => {
                if self.in_step >= step.timeout {
                    return true;
                }
                let v = match axis {
                    Axis::CameraYaw => probe.camera_yaw(),
                    _ => probe.position().map(|p| p[axis as usize]),
                };
                let Some(v) = v else { return false };
                match cmp {
                    Cmp::Le => v <= value,
                    Cmp::Ge => v >= value,
                }
            }
        }
    }

    /// Choose the input for the next frame: finish steps that have ended, then return the
    /// input of the step that holds the frame, or `None` when the script is done.
    pub fn next_input(&mut self, probe: &dyn Probe) -> Option<Output> {
        while let Some(step) = self.steps.get(self.index) {
            if self.ended(step, probe) {
                self.index += 1;
                self.in_step = 0;
            } else {
                break;
            }
        }
        let step = self.steps.get(self.index)?;
        let first = self.in_step == 0;
        self.in_step += 1;
        let (x, y) = match step.end {
            End::Goto { x, z, .. } => goto_stick(probe, x, z).unwrap_or((0, 0)),
            _ => (step.x, step.y),
        };
        Some(Output { buttons: step.buttons, x, y, teleport: step.teleport.filter(|_| first) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct At(Option<[i32; 3]>);
    impl Probe for At {
        fn position(&self) -> Option<[i32; 3]> {
            self.0
        }
        fn camera_yaw(&self) -> Option<i32> {
            None
        }
    }

    #[test]
    fn hold_steps_run_their_frames_then_the_script_ends() {
        let mut p = Pilot::parse("b 128 128 hold 2\n- 128 128 hold 1\n").unwrap();
        let at = At(None);
        assert_eq!(p.next_input(&at).map(|o| (o.buttons, o.x, o.y)), Some((1, 0, 0)));
        assert_eq!(p.next_input(&at).map(|o| (o.buttons, o.x, o.y)), Some((1, 0, 0)));
        assert_eq!(p.next_input(&at).map(|o| (o.buttons, o.x, o.y)), Some((0, 0, 0)));
        assert_eq!(p.next_input(&at), None);
        assert!(p.done());
    }

    #[test]
    fn until_skips_when_already_true_and_times_out_otherwise() {
        let mut p = Pilot::parse("l2 23 57 until pz le 480 timeout 3\n- 128 128 hold 1\n").unwrap();
        let near = At(Some([0, 0, 400]));
        assert_eq!(p.next_input(&near).map(|o| o.buttons), Some(0));
        let mut p = Pilot::parse("l2 23 57 until pz le 480 timeout 3\n- 128 128 hold 1\n").unwrap();
        let far = At(Some([0, 0, 900]));
        for _ in 0..3 {
            assert_eq!(p.next_input(&far).map(|o| o.buttons), Some(1 << 12));
        }
        assert_eq!(p.next_input(&far).map(|o| o.buttons), Some(0));
    }

    #[test]
    fn turned_sticks_keep_the_world_heading() {
        // Same yaw: unchanged. Camera turned a quarter circle: up becomes a sideways push.
        assert_eq!(turn_stick(0, -20000, 100, 100), (0, -20000));
        let (x, y) = turn_stick(0, -20000, 0, 16384);
        assert!(x.abs() > 19990 && y.abs() < 10, "{x} {y}");
        let script = Pilot::parse("@yaw 0 16384\n- 128 0 hold 1\n@yaw\n- 128 0 hold 1\n").unwrap();
        assert_ne!(script.steps[0].x, 0);
        assert_eq!(script.steps[1].x, 0);
    }

    #[test]
    fn stick_scale_and_bad_lines() {
        assert_eq!(stick("128"), Ok(0));
        assert_eq!(stick("255"), Ok(32512));
        assert_eq!(stick("0"), Ok(-32767));
        assert!(Pilot::parse("b 300 0 hold 1").is_err());
        assert!(Pilot::parse("q 0 0 hold 1").is_err());
        assert!(Pilot::parse("b 0 0 until qx le 1").is_err());
        assert!(Pilot::parse("# nothing\n").is_err());
    }
}
