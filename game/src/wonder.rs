//! En_Wonder_Item (`z_en_wonder_item.c`) and En_Wonder_Talk2 (`z_en_wonder_talk2.c`): the params decode and the per-tick
//! state steps, as plain integer functions. `actors.rs` owns the placements and applies what these return.
//!
//! Both actors are invisible volumes around a point, so they share one test ([`inside`]). The value tables here are
//! tables, not `match` arms: the callers run inside the forest overlay, which cannot hold a code-address jump table.
//!
//! Placements (decoded from the cooked actor lists, checked by the tests below): Kokiri room 0 has ten En_Wonder_Item
//! (a slash-switch blue rupee, an ordered two-tag blue rupee, a free two-tag blue rupee and three single-spot rupees
//! among the tag-point markers) and four En_Wonder_Talk2; room 2 has two single-spot green rupees.

pub const MULTITAG_FREE: u8 = 0;
pub const TAG_POINT_FREE: u8 = 1;
pub const PROXIMITY_DROP: u8 = 2;
pub const INTERACT_SWITCH: u8 = 3;
pub const MULTITAG_ORDERED: u8 = 5;
pub const TAG_POINT_ORDERED: u8 = 6;

/// `WONDERITEM_*` mode, `PARAMS_GET_U(params, 11, 5)`.
#[inline(always)]
pub fn mode(params: u16) -> u8 {
    (params >> 11) as u8 & 31
}
/// `itemDrop`, `PARAMS_GET_U(params, 6, 5)`.
#[inline(always)]
pub fn drop_id(params: u16) -> u8 {
    (params >> 6) as u8 & 31
}
/// `switchFlag`, `PARAMS_GET_U(params, 0, 6)` with 0x3F meaning none.
#[inline(always)]
pub fn switch_flag(params: u16) -> Option<u8> {
    let flag = (params & 63) as u8;
    if flag == 63 { None } else { Some(flag) }
}

/// The collectible kind (collectible.rs numbering: green, blue, red rupee, recovery heart) each `WONDERITEM_DROP_*` id
/// gives; 255 for the ids the port has no drop for (Nuts, heart piece, magic, arrows, flexible, random table).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_world.rodata")]
static DROP_KIND: [u8; 12] = [255, 255, 255, 255, 3, 255, 255, 255, 0, 1, 2, 255];
#[inline(always)]
pub fn port_kind(drop: u8) -> Option<u8> {
    DROP_KIND.get(usize::from(drop)).copied().filter(|kind| *kind != 255)
}

/// `numTagPoints` and `timerMod` of the two multitag modes from the placement's `rot.z` (`rot.z % 10` points and
/// `rot.z / 10 * 20` ticks of extra time per tag). A negative `rot.z` never completes.
#[inline(always)]
pub fn multitag_shape(rot_z: i16) -> Option<(u8, u16)> {
    if rot_z < 0 {
        return None;
    }
    let tens = rot_z as u16 / 10;
    Some(((rot_z as u16 - tens * 10) as u8, tens * 20))
}

/// A multitag actor's live state, packed into the placement's spare animation word: the timer (9 bits), the tags reached
/// (9), their count (4) and the next one an ordered chain expects (4).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Multi {
    pub timer: u16,
    pub flags: u16,
    pub count: u8,
    pub next: u8,
}
impl Multi {
    #[inline]
    pub fn unpack(word: i32) -> Self {
        let w = word as u32;
        Self { timer: (w & 0x1FF) as u16, flags: (w >> 9 & 0x1FF) as u16, count: (w >> 18 & 15) as u8, next: (w >> 22 & 15) as u8 }
    }
    #[inline]
    pub fn pack(self) -> i32 {
        (u32::from(self.timer & 0x1FF) | u32::from(self.flags & 0x1FF) << 9 | u32::from(self.count & 15) << 18 | u32::from(self.next & 15) << 22) as i32
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Idle,
    /// `Actor_Kill`.
    Kill,
    /// `EnWonderItem_DropCollectible(autoCollect = true)`, then the kill it ends with.
    Drop,
}

/// The first tag point (index below `num`) not yet reached for which `near(index)` holds: the order both loops scan in.
#[inline(always)]
pub fn first_hit(flags: u16, num: u8, mut near: impl FnMut(u8) -> bool) -> Option<u8> {
    (0..num.min(9)).find(|&i| flags >> i & 1 == 0 && near(i))
}

/// One `EnWonderItem_MultitagFree` / `EnWonderItem_MultitagOrdered` update. `hit` is [`first_hit`] of this tick. The timer
/// counts down before the update function runs (`EnWonderItem_Update`); a tag reached restarts it at `timerMod + 81`.
#[inline(always)]
pub fn multitag_step(m: &mut Multi, ordered: bool, num: u8, timer_mod: u16, hit: Option<u8>) -> Step {
    if m.timer != 0 {
        m.timer -= 1;
    }
    if let Some(i) = hit {
        if ordered && i != m.next {
            return Step::Kill;
        }
        m.flags |= 1 << i;
        m.count += 1;
        m.next += 1;
        m.timer = timer_mod + 81;
        return Step::Idle;
    }
    if m.timer == 1 {
        return Step::Kill;
    }
    if m.count == num {
        return Step::Drop;
    }
    Step::Idle
}

/// Horizontal distance squared below `radius` and height difference below `half_height`, both strict: the proximity test
/// of En_Wonder_Item (`xzDistToPlayer < 50`, `|dy| < 30`) and the forced trigger of En_Wonder_Talk2 (`< 40 + range`,
/// `< 100`).
#[inline(always)]
pub fn inside(from: [i32; 3], player: [i32; 3], radius: i32, half_height: i32) -> bool {
    let (dx, dz) = (player[0] - from[0], player[2] - from[2]);
    dx * dx + dz * dz < radius * radius && (player[1] - from[1]).abs() < half_height
}

/// Whether a drop that waits for Link (not auto-collected) is a hit of the slash switch: `colTypeIndex` 0 is
/// `DMG_SLASH | DMG_DEKU_STICK`, which excludes both jump attacks.
#[inline(always)]
pub fn slash_switch(rot_z: i16) -> bool {
    rot_z & 0xFF == 0
}

// ── En_Wonder_Talk2 ─────────────────────────────────────────────────────────

/// `textId = 0x200 | PARAMS_GET_U(params, 6, 8)`.
#[inline(always)]
pub fn talk_text(params: u16) -> u16 {
    0x200 | (params >> 6 & 0xFF)
}
/// `talkMode`, `PARAMS_GET_U(params, 14, 2)`: 0 talk on A, 1 forced when Link enters, 2 check only (A, no switch), 3 a
/// target spot that never talks.
#[inline(always)]
pub fn talk_mode(params: u16) -> u8 {
    (params >> 14) as u8 & 3
}
pub const TALK_FORCED: u8 = 1;
pub const TALK_CHECK: u8 = 2;
pub const TALK_LOCK_ONLY: u8 = 3;

/// `triggerRange` from `rot.z` (`EnWonderTalk2_Init`: `while (v > 10) v -= 10`, then `v * 40`).
#[inline(always)]
pub fn talk_range(rot_z: i16) -> i32 {
    let mut v = i32::from(rot_z);
    if v <= 0 {
        return 0;
    }
    while v > 10 {
        v -= 10;
    }
    v * 40
}

/// The talk state of a Talk2 placement, in its spare animation word.
pub const TALKING: i32 = 1;
/// `unk_156`: the forced text played and Link has not left the volume yet.
pub const LOCKED: i32 = 2;
/// The switch is set: the actor drops its attention flag and never offers again.
pub const DONE: i32 = 4;

/// What Link's talk with the actor ending does to the actor: the switch to set (`Flags_SetSwitch`, skipped for a
/// check-only actor) and the state it keeps. Called once when `talk_actor` is no longer the placement.
#[inline(always)]
pub fn talk_closed(params: u16, state: i32) -> (Option<u8>, i32) {
    let flag = if talk_mode(params) == TALK_CHECK { None } else { switch_flag(params) };
    (flag, (state & !TALKING) | if flag.is_some() { DONE } else { 0 })
}

/// Whether Link's position is in the volume for an offer: forced actors test the cylinder (`func_80B3A4F8`), the others
/// also need Link in front of the placement (`func_80B3A15C`: yaw difference under 0x4000).
#[inline(always)]
pub fn talk_offered(params: u16, rot_z: i16, xz: i32, dy: i32, yaw_diff: i16) -> bool {
    let range = 40 + talk_range(rot_z);
    if talk_mode(params) == TALK_FORCED {
        xz < range && dy.abs() < 100
    } else {
        xz <= range && dy.abs() <= 100 && yaw_diff.unsigned_abs() < 0x4000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kokiri_params_decode() {
        // spot04_room_0 entries 32 to 41 (params from the cooked list).
        assert_eq!((mode(0x1a53), drop_id(0x1a53), switch_flag(0x1a53)), (INTERACT_SWITCH, 9, Some(0x13)));
        assert_eq!((mode(0x2a63), drop_id(0x2a63), switch_flag(0x2a63)), (MULTITAG_ORDERED, 9, Some(0x23)));
        assert_eq!((mode(0x37e3), drop_id(0x37e3)), (TAG_POINT_ORDERED, 31));
        assert_eq!((mode(0x0fe0), drop_id(0x0fe0)), (TAG_POINT_FREE, 31));
        assert_eq!((mode(0x0260), drop_id(0x0260), switch_flag(0x0260)), (MULTITAG_FREE, 9, Some(0x20)));
        assert_eq!((mode(0x1214), drop_id(0x1214), switch_flag(0x1214)), (PROXIMITY_DROP, 8, Some(0x14)));
        assert_eq!((mode(0x1256), drop_id(0x1256)), (PROXIMITY_DROP, 9));
        // Room 2 has no switch: the drop returns every visit.
        assert_eq!((mode(0x123f), drop_id(0x123f), switch_flag(0x123f)), (PROXIMITY_DROP, 8, None));
        assert_eq!(port_kind(8), Some(0));
        assert_eq!(port_kind(9), Some(1));
        assert_eq!(port_kind(4), Some(3));
        assert_eq!(port_kind(0), None);
    }

    #[test]
    fn multitag_shape_is_points_and_time() {
        assert_eq!(multitag_shape(2), Some((2, 0)));
        assert_eq!(multitag_shape(27), Some((7, 40)));
        assert_eq!(multitag_shape(-1), None);
    }

    #[test]
    fn packed_state_round_trips() {
        let m = Multi { timer: 261, flags: 0x1A5, count: 5, next: 9 };
        assert_eq!(Multi::unpack(m.pack()), m);
        assert_eq!(Multi::unpack(0), Multi::default());
    }

    #[test]
    fn free_chain_drops_when_every_tag_was_reached_in_time() {
        let mut m = Multi::default();
        // Nothing reached: idle, the timer stays off.
        assert_eq!(multitag_step(&mut m, false, 2, 0, None), Step::Idle);
        assert_eq!(m.timer, 0);
        // Tag 1 first (any order is fine), the 81 tick window opens.
        assert_eq!(multitag_step(&mut m, false, 2, 0, Some(1)), Step::Idle);
        assert_eq!((m.flags, m.count, m.timer), (2, 1, 81));
        assert_eq!(first_hit(m.flags, 2, |_| true), Some(0));
        assert_eq!(multitag_step(&mut m, false, 2, 0, Some(0)), Step::Idle);
        assert_eq!(m.count, 2);
        // The next update sees the full count and drops.
        assert_eq!(multitag_step(&mut m, false, 2, 0, None), Step::Drop);
    }

    #[test]
    fn chain_dies_when_the_window_runs_out() {
        let mut m = Multi::default();
        multitag_step(&mut m, false, 2, 0, Some(0));
        for _ in 0..79 {
            assert_eq!(multitag_step(&mut m, false, 2, 0, None), Step::Idle);
        }
        assert_eq!(m.timer, 2);
        // Timer 81 counts down to 1 on the 80th update after the tag: killed there.
        assert_eq!(multitag_step(&mut m, false, 2, 0, None), Step::Kill);
        // timerMod adds 20 ticks per ten of rot.z.
        let mut slow = Multi::default();
        multitag_step(&mut slow, false, 2, 40, Some(0));
        assert_eq!(slow.timer, 121);
    }

    #[test]
    fn ordered_chain_dies_on_the_wrong_tag() {
        let mut m = Multi::default();
        assert_eq!(multitag_step(&mut m, true, 2, 0, Some(1)), Step::Kill);
        let mut m = Multi::default();
        assert_eq!(multitag_step(&mut m, true, 2, 0, Some(0)), Step::Idle);
        assert_eq!(m.next, 1);
        assert_eq!(multitag_step(&mut m, true, 2, 0, Some(1)), Step::Idle);
        assert_eq!(multitag_step(&mut m, true, 2, 0, None), Step::Drop);
    }

    #[test]
    fn a_zero_tag_chain_drops_at_once() {
        // rot.z 0: numTagPoints == tagCount == 0 on the first update, as in the original.
        let mut m = Multi::default();
        assert_eq!(multitag_step(&mut m, false, 0, 0, None), Step::Drop);
    }

    #[test]
    fn proximity_is_strict() {
        let spot = [100, 10, 100];
        assert!(inside(spot, [100, 10, 149], 50, 30));
        assert!(!inside(spot, [100, 10, 150], 50, 30));
        assert!(inside(spot, [100, 39, 100], 50, 30));
        assert!(!inside(spot, [100, 40, 100], 50, 30));
        assert!(!inside(spot, [100, -20, 100], 50, 30));
    }

    #[test]
    fn talk2_decode_matches_the_kokiri_lists() {
        // Entry 74: forced Navi text 0x218, switch 0x1F, three ranges of 40 under the 3 in rot.z.
        assert_eq!((talk_text(0x461f), talk_mode(0x461f), switch_flag(0x461f), talk_range(3)), (0x218, TALK_FORCED, Some(31), 120));
        // Entries 75 to 77: lock-only target spots, no text, no switch.
        assert_eq!((talk_text(0xffff), talk_mode(0xffff), switch_flag(0xffff)), (0x2ff, TALK_LOCK_ONLY, None));
        // Link's house: check only, text 0x22A.
        assert_eq!((talk_text(0x8abf), talk_mode(0x8abf), switch_flag(0x8abf)), (0x22a, TALK_CHECK, None));
        // The `while (v > 10)` loop stops at 10: rot.z 40 gives 10 * 40.
        assert_eq!(talk_range(40), 400);
        assert_eq!(talk_range(10), 400);
        assert_eq!(talk_range(11), 40);
        assert_eq!(talk_range(0), 0);
    }

    #[test]
    fn forced_talk_closes_into_its_switch_once() {
        assert_eq!(talk_closed(0x461f, TALKING | LOCKED), (Some(31), LOCKED | DONE));
        // A check-only text sets nothing and may be read again.
        assert_eq!(talk_closed(0x8abf, TALKING), (None, 0));
    }

    #[test]
    fn talk2_volume() {
        // Forced: inside 40 + 120 and 100 high, any facing.
        assert!(talk_offered(0x461f, 3, 159, 99, 0x7000));
        assert!(!talk_offered(0x461f, 3, 160, 0, 0));
        assert!(!talk_offered(0x461f, 3, 0, 100, 0));
        // On A: also in front of the placement.
        assert!(talk_offered(0x8abf, 0, 40, 100, 0x3fff));
        assert!(!talk_offered(0x8abf, 0, 40, 100, 0x4000));
        assert!(!talk_offered(0x8abf, 0, 41, 0, 0));
    }
}
