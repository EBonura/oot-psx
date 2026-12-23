//! Test-only (`ticktest`): one scripted run whose input depends on the tick alone, to compare frames of one, two and three ticks.
//!
//! A pad route cannot do that: the pad is read once a frame. The pad held at the start only picks the run: LEFT two ticks a frame, DOWN
//! three (else one); R1 leaves out what a tick without a picture owes the next (the comparison's other side); L2 the rock of Kokiri
//! Forest, R2 the scrub of the Deku Tree's room 1 (else room 0: Babas, Skulltulas, Skullwalltulas). [`OOT_TICK_LAB`] is one tick's state.
use crate::{held_items::HeldItems, player::Player, save::SaveContext};
use psx_pad::{button, ButtonState, PadState};

/// Script tick, the run's bits (ticks a frame, 0x10 old, 0x20 rock, 0x40 scrub), then the words of [`record`].
#[no_mangle]
pub static mut OOT_TICK_LAB: [i32; 40] = [0; 40];
const OLD: i32 = 0x10;
const ROCK: i32 = 0x20;
const SCRUB: i32 = 0x40;

fn run() -> i32 { unsafe { OOT_TICK_LAB[1] } }
/// One until the script starts, so every run comes to its first tick with the same past.
pub fn ticks() -> u32 { if unsafe { OOT_TICK_LAB[0] } == 0 { 1 } else { (run() & 15).max(1) as u32 } }
pub fn old() -> bool { run() & OLD != 0 }
pub fn rock() -> bool { run() & ROCK != 0 }
pub fn scrub() -> bool { run() & SCRUB != 0 }

/// Read the choice (every tick until the script starts), and keep it from the game.
pub fn choose(b: &mut ButtonState) {
    let on = |k, v| if b.is_held(k) { v } else { 0 };
    let n = if b.is_held(button::DOWN) { 3 } else if b.is_held(button::LEFT) { 2 } else { 1 };
    unsafe { if OOT_TICK_LAB[0] == 0 { OOT_TICK_LAB[1] = n | on(button::R1, OLD) | on(button::L2, ROCK) | on(button::R2, SCRUB); *b = ButtonState::from_bits(0); } }
}

/// `at`: from this tick on, until the next row, these buttons (pressed on the first tick only with `EDGE`) and this stick.
struct Row { at: i32, buttons: u16, x: u8, y: u8, place: Option<([i32; 3], i16)> }
const fn row(at: i32, buttons: u16, x: u8, y: u8) -> Row { Row { at, buttons, x, y, place: None } }
const fn put(at: i32, pos: [i32; 3], yaw: i16) -> Row { Row { at, buttons: 0, x: 128, y: 128, place: Some((pos, yaw)) } }
const B: u16 = button::SQUARE;
const A: u16 = button::CROSS;
const Z: u16 = button::L1;
const R: u16 = button::R1;
const C: u16 = button::CIRCLE;

static TREE: &[Row] = &[
    // The third Baba: it grows and lunges; swings, the shield, a jump slash.
    put(1, [194, 0, 62], 0), row(60, B, 128, 128), row(62, 0, 128, 128), row(80, B, 128, 128), row(82, 0, 128, 128), row(90, R, 128, 128),
    row(150, 0, 128, 128), row(153, Z, 128, 128), row(160, Z | A, 128, 0), row(162, Z, 128, 128), row(185, 0, 128, 128),
    // Running, turning, a roll, the side hops.
    put(200, [300, 0, 0], 27300), row(203, 0, 128, 0), row(225, A, 128, 0), row(227, 0, 128, 0), row(245, 0, 255, 40), row(262, 0, 10, 60),
    row(280, Z, 128, 128), row(284, Z | A, 0, 128), row(286, Z, 128, 128), row(300, Z | A, 255, 128), row(302, Z, 128, 128), row(316, 0, 128, 128),
    // The Deku Nut (C-down until 400), thrown standing and after a run.
    put(330, [194, 0, 0], 0), row(340, C, 128, 128), row(342, 0, 128, 128), row(365, 0, 128, 0), row(378, C, 128, 0), row(380, 0, 128, 0), row(386, 0, 128, 128),
    // The Deku Stick (C-down from 400): out, a swing at the Baba, a walk with it, put away.
    put(405, [194, 0, 62], 0), row(410, C, 128, 128), row(412, 0, 128, 128), row(430, B, 128, 128), row(432, 0, 128, 128), row(455, 0, 200, 40), row(480, 0, 128, 128),
    row(485, R, 128, 128), row(500, 0, 128, 128), row(505, A, 128, 128), row(507, 0, 128, 128),
    // Under the Skulltula, against it, a swing.
    put(530, [176, 0, -62], 0x4000), row(560, B, 128, 128), row(562, 0, 128, 128), put(580, [256, 0, -62], 0x4000), row(610, B, 128, 128), row(612, 0, 128, 128),
    // The Skullwalltula: the shield, a touch, swings.
    put(640, [223, 360, 357], 0x4000), row(650, B, 128, 128), row(652, 0, 128, 128), put(680, [270, 360, 357], 0x4000), row(700, B, 128, 128), row(702, 0, 128, 128),
    // The Slingshot (C-right): out, aimed, two seeds.
    put(730, [194, 0, 0], 0), row(735, button::L2, 128, 128), row(745, 0, 128, 128), row(752, button::L2, 150, 110), row(765, 0, 150, 128),
    row(775, button::L2, 128, 128), row(785, 0, 128, 128), row(800, A, 128, 128), row(802, 0, 128, 128),
    // A fall from the upper platform, and running off a ledge.
    put(820, [194, 848, 145], 0), put(870, [-238, 400, 209], 0), row(872, 0, 128, 0), row(905, 0, 128, 128),
];
static FOREST: &[Row] = &[
    // The rock: lifted, carried at a run, thrown; again standing.
    put(1, [248, 0, 566], 0), row(20, A, 128, 128), row(22, 0, 128, 128), row(60, 0, 128, 0), row(85, 0, 220, 60), row(100, A, 220, 60), row(102, 0, 220, 60),
    row(115, 0, 128, 128),
];
static ROOM1: &[Row] = &[
    put(1, [-585, 432, 467], -4745), row(90, R, 128, 128), row(330, 0, 128, 128), row(340, 0, 128, 40), row(400, B, 128, 128), row(402, 0, 128, 128),
];

/// The script's part of a tick, before anything reads the pad.
#[inline(never)]
#[optimize(size)]
pub fn drive(state: &mut PadState, link: &mut Player, save: &mut SaveContext) {
    let t = unsafe { OOT_TICK_LAB[0] += 1; OOT_TICK_LAB[0] };
    save.health = save.health_capacity;
    save.equipment.button_items[0] = 0x3B;
    save.equipment.current = (save.equipment.current & !0xFF) | 0x11;
    save.inventory.owned_equipment |= 0x11;
    save.inventory.upgrades |= (1 << 17) | (1 << 20) | (1 << 14);
    for (item, n) in [(0, 5), (1, 5), (6, 30)] { save.inventory.items[item] = item as u8; save.inventory.ammo[item] = n; }
    save.equipment.button_items[2] = u8::from(t < 400);
    save.equipment.button_items[3] = 6;
    let script = if rock() { FOREST } else if scrub() { ROOM1 } else { TREE };
    let (mut buttons, mut x, mut y) = (0, 128, 128);
    for r in script {
        if r.at > t { break; }
        (buttons, x, y) = (r.buttons, r.x, r.y);
        if let (true, Some((at, yaw))) = (r.at == t, r.place) {
            link.set_pos_units(at);
            link.speed_xz = 0;
            link.yaw = yaw;
            link.shape_yaw = yaw;
        }
    }
    state.buttons = ButtonState::from_bits(buttons);
    (state.sticks.left_x, state.sticks.left_y, state.sticks.right_x, state.sticks.right_y) = (x, y, 128, 128);
}

/// One tick's state, as its end leaves it: what the next tick reads.
#[inline(never)]
#[optimize(size)]
pub fn record(link: &Player, items: &HeldItems, navi: [i32; 3], eye: [i32; 3], lock: i32) {
    let c = link.body_cylinder();
    let far = [0; 3];
    let lift = unsafe { &*core::ptr::addr_of!(crate::lift::OOT_LIFT) };
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OOT_TICK_LAB) };
    let mut k = 2;
    let mut add = |v: &[i32]| for &v in v { out[k] = v; k += 1; };
    add(&link.pos);
    add(&[link.action as i32 | i32::from(link.anim.anim) << 8, link.speed_xz, i32::from(c.height), i32::from(c.y_shift)]);
    add(&link.attention_focus);
    add(&link.waist);
    add(&eye);
    add(&navi);
    add(&items.tip);
    add(&items.hand);
    add(&items.nut.flying.map_or(far, |n| n.pos));
    add(&items.seeds[0].map_or(far, |n| n.pos));
    add(&lift.pos);
    add(&[i32::from(lift.phase) | i32::from(lift.attached) << 8, lock]);
    // The tick is whole: a log row counts only while this equals word 0.
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(OOT_TICK_LAB[39]), OOT_TICK_LAB[0]); }
}
