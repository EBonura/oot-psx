//! Shared by oot-walk and gate-lock. Keep gate-lock standalone and check the
//! sector tables against the game's fixed-point math in oot-walk's tests.
use std::fmt::Write as _;

pub const SEEK_NEAR: i32 = 60;
pub const EDGES: [(i32, i32); 16] = [
    (251, -50),
    (251, 50),
    (213, 142),
    (142, 213),
    (50, 251),
    (-50, 251),
    (-142, 213),
    (-213, 142),
    (-251, 50),
    (-251, -50),
    (-213, -142),
    (-142, -213),
    (-50, -251),
    (50, -251),
    (142, -213),
    (213, -142),
];
pub const RUN: [(u8, u8); 16] = [
    (128, 19),
    (86, 27),
    (51, 51),
    (27, 86),
    (19, 128),
    (27, 170),
    (51, 205),
    (86, 229),
    (128, 237),
    (170, 229),
    (205, 205),
    (229, 170),
    (237, 128),
    (229, 86),
    (205, 51),
    (170, 27),
];
pub const WALK: [(u8, u8); 16] = [
    (128, 68),
    (105, 73),
    (86, 86),
    (73, 105),
    (68, 128),
    (73, 151),
    (86, 170),
    (105, 183),
    (128, 188),
    (151, 183),
    (170, 170),
    (183, 151),
    (188, 128),
    (183, 105),
    (170, 86),
    (151, 73),
];

/// The steps of a `seek` leg: a loop until Link is within `r` of (x, z); each pass reads the stick from where the target lies on the screen.
/// The camera looks along at - eye (OOT_TALK_CAMERA, Q8; the yaw Player reads the stick against, Camera_GetInputDirYaw); with
/// f = (at - eye) / 128 and d = target - Link, F = d . f and S = d x f are the target's forward and sideways parts on the screen, and the
/// target lies in the stick sector k (k * 22.5 degrees from straight up, clockwise) when S cos b1 - F sin b1 >= 0 and F sin b2 - S cos b2 > 0
/// for the sector's edges b1 and b2 (constants in 1/256). The stick for sector k is the one `steer::stick_for` gives for that angle. A text
/// that opens on the way is read with A page by page (a Navi spot), as the `steer` legs do.
pub fn body(o: &mut String, x: i32, z: i32, walk: bool, buttons: &[String]) {
    let held = if buttons.is_empty() {
        String::new()
    } else {
        format!(
            "press = [{}]\n",
            buttons
                .iter()
                .map(|b| format!("\"{b}\""))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let d =
        format!("let dx = {x} - i32(OOT_PLAYER_POS) in let dz = {z} - i32(OOT_PLAYER_POS + 8) in");
    o.push_str("[[step.body]]\nwhen = { kind = \"expr\", expr = \"i32(OOT_MESSAGE_STATE) != 0\" }\n[[step.body.body]]\nwait_until = { kind = \"expr\", expr = \"i32(OOT_MESSAGE_STATE + 20) == 1 || i32(OOT_MESSAGE_STATE) == 0\" }\ntimeout = 600\n[[step.body.body]]\nwhen = { kind = \"expr\", expr = \"i32(OOT_MESSAGE_STATE) != 0\" }\n[[step.body.body.body]]\npress = [\"cross\"]\nhold_until = { kind = \"ram\", sym = \"OOT_MESSAGE_STATE\", offset = 20, signed = true, op = \"eq\", value = 0 }\ntimeout = 20\n");
    let cam = "let fx = (i32(OOT_TALK_CAMERA + 16) - i32(OOT_TALK_CAMERA + 4)) / 128 in let fz = (i32(OOT_TALK_CAMERA + 24) - i32(OOT_TALK_CAMERA + 12)) / 128 in let f = dx * fx + dz * fz in let s = dx * fz - dz * fx in";
    let near = SEEK_NEAR * SEEK_NEAR;
    let zones: &[(&str, i32)] = if walk {
        &[("", 33)]
    } else {
        &[("far", 60), ("near", 33)]
    };
    for &(zone, mag) in zones {
        let zcond = match zone {
            "far" => format!(" && dx * dx + dz * dz > {near}"),
            "near" => format!(" && dx * dx + dz * dz <= {near}"),
            _ => String::new(),
        };
        for k in 0..16 {
            let (c1, s1) = EDGES[k];
            let (c2, s2) = EDGES[(k + 1) % 16];
            let (lx, ly) = if mag == 60 { RUN[k] } else { WALK[k] };
            let _ = write!(
                o,
                "[[step.body]]\nwhen = {{ kind = \"expr\", expr = \"i32(OOT_MESSAGE_STATE) == 0 && ({d} {cam} s * {} - f * {} >= 0 && f * {} - s * {} > 0{zcond})\" }}\n[[step.body.body]]\n{held}lstick = [{lx}, {ly}]\nhold = 1\n",
                c1, s1, s2, c2
            );
        }
    }
}
