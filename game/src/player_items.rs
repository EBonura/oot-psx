//! Link's held items. The Deku Stick: taken out and swung with its C button, lit at a flame, burning down
//! as `Player_UpdateBurningDekuStick` does, drawn in the left hand with its tip where the torches and webs look
//! for it. Pure state and integer geometry (the pose is passed in as plain arrays), so a host test can check it.
//!
//! The numbers are the original's: `Player.unk_860` is the burn timer ([`BURN`] on ignition, one per update),
//! `unk_85C` the stick's length factor (1.0, shrinking over the last [`SHRINK`] updates), the tip is
//! `5000 * length` model units out of the left hand along its X axis, and the stick model sits at
//! (-428.26, 267.2, -33.82) in the hand, turned with its Y axis along the hand's X.

use crate::item_hits::STICK_LIT;

/// A stick lit at a flame burns this many updates (`unk_860 = 210`).
pub const BURN: i16 = STICK_LIT;
/// The last updates in which the stick shortens.
pub const SHRINK: i16 = 20;
/// The tip's reach out of the left hand along the hand's X axis, in model units at full length.
pub const TIP_REACH: i32 = 5000;

/// What a tick of the burning stick asks of the caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Burn {
    /// Nothing, or the stick burns on.
    None,
    /// The stick burnt out: one stick is spent (`Inventory_ChangeAmmo(ITEM_DEKU_STICK, -1)`).
    Spent,
    /// The burnt stick is put away this update.
    PutAway,
}

#[derive(Clone, Copy, Debug)]
pub struct Stick {
    /// The stick is in Link's hand.
    pub out: bool,
    /// `unk_860`: 0 unlit, else the updates of fire left.
    pub burn: i16,
    /// `unk_85C`, Q12: the length factor.
    pub length: i32,
    /// Upper updates left before the held item changes.
    hand_change: u8,
    /// The item change clip that plays (`Player_StartChangingHeldItem`): 0 none; 1 the sword to the stick (`fighter2long`, 2.4);
    /// 2 empty hands to the stick (`long2free` reversed, 2.4); 3 the stick put away (`long2free`, 1.2).
    pub change: u8,
    /// Its frame in tenths: the upper clip steps 1.5 times its speed a tick.
    pub change_frame: i16,
}

impl Stick {
    /// Player_SetupWaitForPutAway -> PLAYER_ITEM_CHG_6 (3 -> 0).
    /// Frame 7 is crossed on upper update four (1.2 * 1.5). Burning
    /// has already run on acceptance and runs before the change tick.
    #[inline]
    pub fn begin_putaway(&mut self) {
        if self.out { self.hand_change = 4; self.change = 3; self.change_frame = 0; }
    }

    /// A carry flag or missing button persists through the callback.
    /// Don't restart a pending hand change on each update.
    #[inline(always)]
    pub fn ensure_putaway(&mut self) {
        if self.hand_change == 0 { self.begin_putaway(); }
    }
    pub fn changing(&self) -> bool { self.hand_change != 0 }

    pub const fn new() -> Self {
        Self { out: false, burn: 0, length: 4096, hand_change: 0, change: 0, change_frame: 0 }
    }

    /// Take out a fresh stick. Re-use goes to Handler 7 and must preserve the current weapon.
    /// True when it is in the hand afterwards.
    #[optimize(size)]
    pub fn equip(&mut self, ammo: i8) -> bool {
        if !self.out && ammo > 0 {
            self.out = true;
            self.burn = 0;
            self.length = 4096;
        }
        self.out
    }

    #[optimize(size)]
    pub fn put_away(&mut self) {
        *self = Self::new();
    }

    #[optimize(size)]
    pub fn tick(&mut self) -> Burn {
        let result = self.burn_tick();
        // A spent stick and a completed hand change have the same reset.
        // Preserve Spent if burnout coincides with the change.
        let changing = self.hand_change == 1;
        self.hand_change = self.hand_change.saturating_sub(1);
        if result == Burn::PutAway || changing {
            // The put-away clip plays on past its change frame.
            let clip = (self.change, self.change_frame);
            self.put_away();
            if changing { (self.change, self.change_frame) = clip; }
        }
        result
    }

    /// One update of `Player_UpdateBurningDekuStick` for a lit stick in the hand.
    fn burn_tick(&mut self) -> Burn {
        if !self.out || self.burn == 0 {
            return Burn::None;
        }
        if self.length == 0 {
            return Burn::PutAway;
        }
        self.burn -= 1;
        if self.burn == 0 {
            // The pack loses a stick, the timer parks at 1 and the stick has no length: put away next update.
            self.burn = 1;
            self.length = 0;
            return Burn::Spent;
        }
        if self.burn < SHRINK {
            self.length = i32::from(self.burn) * 4096 / i32::from(SHRINK);
        }
        Burn::None
    }

    /// The flame's size, Q12: it grows over the first ten updates (`(210 - burn) / 10`), holds, and shrinks away with
    /// the stick over the last twenty.
    #[inline(always)]
    #[optimize(size)]
    pub fn flame(&self) -> i32 {
        if !self.out || self.burn == 0 {
            0
        } else if self.burn > 200 {
            (i32::from(BURN - self.burn) * 4096 / 10).clamp(0, 4096)
        } else if self.burn < SHRINK {
            i32::from(self.burn) * 4096 / i32::from(SHRINK)
        } else {
            4096
        }
    }
}

/// A row of a Q12 matrix against a vector.
#[optimize(size)]
fn row_dot(row: &[i16; 3], x: i32, y: i32, z: i32) -> i32 {
    (i32::from(row[0]) * x + i32::from(row[1]) * y + i32::from(row[2]) * z) >> 12
}

/// A point `reach` model units out of the left hand along its X axis, in world units. `hand` is the left hand
/// limb's translation (model units, the pose's `pos`), `rot` its rotation (Q12), `origin` Link's position.
// Only the player_action image calls it: linked there, not in the resident code.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
#[optimize(size)]
pub fn hand_point(origin: [i32; 3], hand: [i32; 3], rot: &[[i16; 3]; 3], reach: i32) -> [i32; 3] {
    core::array::from_fn(|k| origin[k] + (hand[k] + row_dot(&rot[k], reach, 0, 0)) / 100)
}

/// The free guard pose leaves the tip 37..46 units high. Keep the posed
/// horizontal direction but aim the full-length stick down to foot level. Do
/// this before shortening so the last embers retreat towards the hand.
/// Both model_placement and tip consume this same hand axis.
#[inline(always)]
pub fn lower_stick(hand_y: i32, rot: &mut [[i16; 3]; 3]) {
    let x = i32::from(rot[0][0]);
    let z = i32::from(rot[2][0]);
    let horizontal = crate::fixed::isqrt(x * x + z * z);
    if horizontal == 0 {
        return;
    }
    let down = (hand_y.clamp(0, TIP_REACH) << 12) / TIP_REACH;
    let reach = crate::fixed::isqrt(4096 * 4096 - down * down);
    rot[0][0] = (x * reach / horizontal) as i16;
    rot[1][0] = -down as i16;
    rot[2][0] = (z * reach / horizontal) as i16;
}

/// The stick tip in world units (`MELEE_WEAPON_INFO_TIP`).
#[optimize(size)]
pub fn tip(origin: [i32; 3], hand: [i32; 3], rot: &[[i16; 3]; 3], length: i32) -> [i32; 3] {
    hand_point(origin, hand, rot, TIP_REACH * length >> 12)
}

/// The stick model's placement: where its origin is in world units, and the Q12 matrix (rotation and length)
/// that takes its model units to world units once `scale` (Q12; 41 is the 1/100 of a model unit) is folded in.
/// Written with scalars only: an overlay may not read a constant table from the resident image.
#[optimize(size)]
pub fn model_placement(origin: [i32; 3], hand: [i32; 3], rot: &[[i16; 3]; 3], length: i32, scale: i32) -> ([i32; 3], [[i16; 3]; 3]) {
    // The model's Y axis (scaled by the length) lies along the hand's X, its X along the hand's Y and its Z
    // against the hand's Z: `RotateZYX(-0x8000, 0, 0x4000)` then `Scale(1, length, 1)`.
    let place = core::array::from_fn(|k| {
        origin[k] + (hand[k] * 100 + row_dot(&rot[k], -42826, 26720, -3382)) / 10000
    });
    let fold = |v: i32| (((v * scale) >> 12).clamp(-32768, 32767)) as i16;
    let m = core::array::from_fn(|row| {
        [
            fold(i32::from(rot[row][1])),
            fold(i32::from(rot[row][0]) * length >> 12),
            fold(-i32::from(rot[row][2])),
        ]
    });
    (place, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [[i16; 3]; 3] = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];

    #[test]
    fn a_kneeling_stick_reaches_the_floor_web_then_recedes_as_it_burns_down() {
        use crate::{item_hits::ItemHits, nf::W};
        let feet = [-685, -820, 0];
        let web = [-635, -820, 0].map(W::units);
        let mut hits = ItemHits::new();
        for height in [3700, 4113, 4600] {
            let hand = [0, height, 0];
            let mut axis = IDENTITY;
            hits.set_stick(Some(tip(feet, hand, &axis, 4096)), BURN);
            assert_eq!(hits.burning_stick_at_floor_web(web), None);
            lower_stick(height, &mut axis);
            let full = tip(feet, hand, &axis, 4096);
            hits.set_stick(Some(full), BURN);
            assert_eq!(full[1], feet[1]);
            assert_eq!(hits.burning_stick_at_floor_web(web), Some(full.map(W::units)));
            let dx = full[0] - feet[0];
            assert!(dx > 0 && dx < 50);
            assert!((49 * 49..=50 * 50).contains(&(dx * dx + (height / 100).pow(2))));
            let (_, model) = model_placement(feet, hand, &axis, 4096, 41);
            assert!((height / 100 + ((i32::from(model[1][1]) * TIP_REACH) >> 12)).abs() <= 2);
            let half = tip(feet, hand, &axis, 2048);
            assert_eq!(half[1], feet[1] + height / 200);
            hits.set_stick(Some(half), SHRINK / 2);
            assert_eq!(hits.burning_stick_at_floor_web(web), None);
        }
    }

    #[test]
    fn lowering_preserves_yaw_and_cannot_extend_a_stick_to_reach_a_high_ledge() {
        let mut axis = [[-2458, 0, 3277], [0, 4096, 0], [-3277, 0, -2458]];
        lower_stick(3000, &mut axis);
        let [x, y, z] = tip([0; 3], [0, 3000, 0], &axis, 4096);
        assert_eq!(y, 0);
        assert!((-25..=-23).contains(&x) && (-33..=-31).contains(&z));
        lower_stick(5500, &mut axis);
        assert_eq!(tip([0; 3], [0, 5500, 0], &axis, 4096), [0, 5, 0]);
    }

    #[test]
    fn combined_putaway_matches_independent_expiry_and_hand_change() {
        for burn in 0..=BURN {
            for length in [0, 204, 4096] {
                for remaining in 0..=5 {
                    let mut actual = Stick { out:true, burn, length, hand_change:remaining, change:0, change_frame:0 };
                    let mut expected = actual;
                    let event = expected.burn_tick();
                    if event == Burn::PutAway { expected.put_away(); }
                    if expected.hand_change != 0 {
                        expected.hand_change -= 1;
                        if expected.hand_change == 0 { expected.put_away(); }
                    }
                    assert_eq!(actual.tick(), event);
                    assert_eq!((actual.out, actual.burn, actual.length, actual.hand_change),
                               (expected.out, expected.burn, expected.length, expected.hand_change));
                }
            }
        }
    }

    #[test]
    fn only_equip_a_fresh_stick_with_ammo_and_never_replace_one_already_in_hand() {
        let mut stick = Stick::new();
        assert!(!stick.equip(0));
        // A blade break can precede puzzle_tick's last write from the old tip.
        stick.burn = 180;
        assert!(stick.equip(3));
        assert_eq!(stick.burn, 0);
        stick.burn = 10;
        stick.length = 1900;
        assert!(stick.equip(3));
        assert_eq!((stick.burn, stick.length), (10, 1900));
    }

    #[test]
    fn a_lit_stick_burns_210_updates_shrinks_over_the_last_20_then_is_spent_and_put_away() {
        let mut stick = Stick::new();
        stick.equip(5);
        stick.burn = BURN;
        let mut spent_at = None;
        let mut shortest_before_spent = 4096;
        for update in 1..=300 {
            match stick.tick() {
                Burn::Spent => spent_at = Some(update),
                Burn::PutAway => {
                    assert_eq!(spent_at, Some(210));
                    assert_eq!(update, 211);
                    assert!(!stick.out);
                    assert_eq!(stick.burn, 0);
                    assert!(shortest_before_spent < 4096 / 10);
                    return;
                }
                Burn::None => {
                    if stick.burn >= SHRINK {
                        assert_eq!(stick.length, 4096);
                    }
                    shortest_before_spent = shortest_before_spent.min(stick.length);
                }
            }
        }
        panic!("never put away");
    }

    #[test]
    fn the_flame_grows_holds_and_shrinks() {
        let mut stick = Stick::new();
        stick.equip(1);
        assert_eq!(stick.flame(), 0);
        stick.burn = 209;
        assert_eq!(stick.flame(), 4096 / 10);
        stick.burn = 195;
        assert_eq!(stick.flame(), 4096);
        stick.burn = 10;
        assert_eq!(stick.flame(), 2048);
    }

    #[test]
    fn the_tip_is_5000_units_along_the_hand_and_the_model_lies_along_it() {
        // Hand at the origin facing +X: the tip is 50 world units out.
        assert_eq!(tip([100, 0, 0], [0, 0, 0], &IDENTITY, 4096), [150, 0, 0]);
        // A half length stick reaches 25.
        assert_eq!(tip([0, 0, 0], [0, 0, 0], &IDENTITY, 2048), [25, 0, 0]);
        // A hand turned a quarter about Y points the tip along -Z.
        let quarter_y = [[0, 0, 4096], [0, 4096, 0], [-4096, 0, 0]];
        assert_eq!(tip([0, 0, 0], [0, 0, 0], &quarter_y, 4096), [0, 0, -50]);
        // The stick model's own Y (its length) maps to the hand's X.
        let (place, m) = model_placement([0, 0, 0], [0, 0, 0], &IDENTITY, 4096, 4096);
        assert_eq!(place, [-4, 2, 0]);
        assert_eq!(m, [[0, 4096, 0], [4096, 0, 0], [0, 0, -4096]]);
    }
}
