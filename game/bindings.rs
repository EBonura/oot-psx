//! The port's one binding table: each N64 input and the PS1 pad mask that plays it (`psx_pad::button` bit order, the
//! order of `sdk/buttons.rs`). The port has no remap menu, so these are constants. The guest reads the pad through
//! them (`player::Input::from_pad`, checked against `psx_pad::button` in `main.rs`), and every baked controller prompt
//! (`pad_font.rs` for the text page, `oot-extract`'s `pad_icons.rs` for the HUD, pause and file select art) takes its
//! tile from `Button::from_mask` of the same constant, so a prompt cannot show a button the game does not read.
pub const A: u16 = 1 << 14; // Cross
pub const B: u16 = 1 << 15; // Square
pub const Z: u16 = 1 << 10; // L1: target, and the pause's left page
pub const R: u16 = 1 << 11; // R1: shield, and the pause's right page
pub const L: u16 = 1 << 0; // Select: the map
pub const START: u16 = 1 << 3;
pub const C_UP: u16 = 1 << 9; // R2
pub const C_DOWN: u16 = 1 << 13; // Circle
pub const C_LEFT: u16 = 1 << 12; // Triangle
pub const C_RIGHT: u16 = 1 << 8; // L2

/// Message_ShouldAdvance accepts A, B or C-Up even during a scripted camera.
/// Keep Start as a shortcut. C-Up never rushes text, C-Down only fills it.
pub const fn message_advance(edges: u16) -> bool {
    edges & (A | B | C_UP | START) != 0
}
pub const fn message_fill(edges: u16) -> bool {
    edges & (A | B | C_DOWN | START) != 0
}

/// Logical inputs in ascending free-play pitch order (D4 F4 A4 B4 D5).
/// The voice owner and HUD must agree even on a pad changing mode.
pub const OCARINA_KEYS: [u16; 5] = [A, C_DOWN, C_RIGHT, C_LEFT, C_UP];
/// The control stick is the left analogue stick's axes (`player::Input::from_pad`); a prompt for moving shows that stick.
pub const MOVE_ON_LEFT_STICK: bool = true;
/// The control stick's four directions on the D-pad, which moves as well (the only way on a digital pad).
pub const STICK_UP: u16 = 1 << 4;
pub const STICK_RIGHT: u16 = 1 << 5;
pub const STICK_DOWN: u16 = 1 << 6;
pub const STICK_LEFT: u16 = 1 << 7;

// ── Direct item bindings, by pad mode ──
// A pad with sticks (a DualShock in analogue mode) moves Link with the left stick alone and puts the three C items on the
// D-pad: Left, Down and Right. A digital pad keeps the table above: the D-pad moves, the items are on C_LEFT, C_DOWN and
// C_RIGHT. Nothing chooses between the two but the pad's own mode. The game goes on reading the logical masks above: the pad
// is translated once a poll at the input boundary (`padtap::play_pad`) by `logical`, and every prompt takes its button from
// `physical` with the same scheme flag, so a prompt cannot show a button the scheme does not read.
/// The D-pad button of each C item under the direct scheme, with the item's logical mask.
pub const DIRECT: [(u16, u16); 3] = [(STICK_LEFT, C_LEFT), (STICK_DOWN, C_DOWN), (STICK_RIGHT, C_RIGHT)];
/// The physical buttons whose meaning depends on the scheme: the D-pad and the digital pad's three item buttons.
pub const SCHEME_BUTTONS: u16 = STICK_UP | STICK_RIGHT | STICK_DOWN | STICK_LEFT | C_LEFT | C_DOWN | C_RIGHT;

/// The scheme in force for this poll: `direct` was in force at the last one, the pad now has sticks or not, and `raw` is
/// what it holds. The scheme follows the pad's mode only while none of `SCHEME_BUTTONS` is held: a button held across a
/// mode change (the ANALOG button, a pad pulled out and put back) keeps the meaning it was pressed with until it is let
/// go, so the change makes no press and no release the player did not make.
pub const fn scheme(direct: bool, has_sticks: bool, raw: u16) -> bool {
    if raw & SCHEME_BUTTONS == 0 { has_sticks } else { direct }
}

/// The logical buttons the game reads for the physical ones held. Under the direct scheme the D-pad's Left, Down and Right
/// are the three C items; the D-pad moves nothing, D-pad Up and the digital pad's three item buttons are not bound.
pub const fn logical(raw: u16, direct: bool) -> u16 {
    if !direct {
        return raw;
    }
    raw & !SCHEME_BUTTONS | moved(raw, 0) | moved(raw, 1) | moved(raw, 2)
}
/// Item `k`'s logical bit while its D-pad button is held: the pad's bit moved up to the item's (a shift in the guest).
const fn moved(raw: u16, k: usize) -> u16 {
    let (pad, item) = DIRECT[k];
    assert!(pad.is_power_of_two() && item.is_power_of_two() && item > pad);
    (raw & pad) * (item / pad)
}

/// The physical button a prompt for the one-button logical mask `logical` shows under the scheme.
pub const fn physical(logical: u16, direct: bool) -> u16 {
    let mut k = 0;
    while direct && k < DIRECT.len() {
        if logical == DIRECT[k].1 {
            return DIRECT[k].0;
        }
        k += 1;
    }
    logical
}

// ── The jump, by pad mode ──
// Nothing launches Link but the jump button. A pad with sticks jumps on Triangle, which the direct scheme leaves free. A digital
// pad has no free button (Triangle is an item there): it jumps on a chord, Cross pressed while R2 is held. R2 alone is Navi
// (C-up), which acts only when she has something to say, so the hold costs nothing else; Cross pressed into the chord is the
// jump and not the action button, until it is let go.
/// The logical jump button: the L3 bit, which the game reads as nothing else. The pad's own L3 is never passed to it.
pub const JUMP: u16 = 1 << 1;
/// The physical jump button of a pad with sticks: Triangle.
pub const JUMP_DIRECT: u16 = 1 << 12;
/// The digital pad's chord: `JUMP_CHORD_HOLD` (R2) held, `JUMP_CHORD_PRESS` (Cross) pressed.
pub const JUMP_CHORD_HOLD: u16 = C_UP;
pub const JUMP_CHORD_PRESS: u16 = A;

/// The physical buttons a prompt for the jump shows under the scheme, in the order they are pressed (0: no second button).
pub const fn jump_prompt(modern: bool, direct: bool) -> [u16; 2] {
    if !modern { [0, 0] } else if direct { [JUMP_DIRECT, 0] } else { [JUMP_CHORD_HOLD, JUMP_CHORD_PRESS] }
}

/// `logical` (the buttons of `logical(raw, direct)`) with the jump: `JUMP` is held while Triangle is (a pad with sticks), or
/// from the poll the chord is complete until Cross is let go (a digital pad; `jumping`: `JUMP` was held at the last poll).
/// While the chord's Cross is the jump it is not the action button, so the jump makes no action and letting R2 go first
/// makes no late press of it.
pub const fn with_jump(logical: u16, raw: u16, modern: bool, direct: bool, jumping: bool) -> u16 {
    let logical = logical & !JUMP;
    if !modern {
        logical
    } else if direct {
        logical | (raw & JUMP_DIRECT) / (JUMP_DIRECT / JUMP)
    } else if raw & JUMP_CHORD_PRESS != 0 && (jumping || raw & JUMP_CHORD_HOLD != 0) {
        logical & !JUMP_CHORD_PRESS | JUMP
    } else {
        logical
    }
}

// ── The two control schemes ──
// The game has two schemes, Classic and Modern, chosen by the player (the card at a new file, Options on the file select)
// and kept in the file (`SCHEME_INFO_FLAG`). The scheme is data for the one input boundary (`padtap::play_pad`), which
// calls the same three functions for both: `scheme`, `logical`, `with_jump`.
//   Classic: the table at the top of this file on every pad (the pad's buttons are the logical ones), no jump button; Link
//            jumps by himself when he runs off an edge, as in the original.
//   Modern:  the direct items and the jump of the two sections above, by pad mode; nothing launches Link but the jump.
/// The bit of the file's `infTable` that holds the scheme (word 0x1C bit 15: no table of the original uses the word): set for Modern.
pub const SCHEME_INFO_FLAG: u16 = 0x1CF;

/// The scheme in force for this poll: `modern` was in force at the last one, `wanted` is the player's choice, `raw` what the
/// pad holds. A changed choice comes into force on the first poll with no button held, so the change makes no press and no
/// release the player did not make, whatever was held when it was confirmed.
pub const fn in_force(modern: bool, wanted: bool, raw: u16) -> bool {
    if raw == 0 { wanted } else { modern }
}

/// One poll of the input boundary: the state `(modern, direct, jumping)` of the last poll, the player's choice, the pad's mode
/// and buttons; gives the new state and the logical buttons. `padtap::play_pad` is this function over its three statics.
pub const fn poll(state: (bool, bool, bool), wanted: bool, has_sticks: bool, raw: u16) -> ((bool, bool, bool), u16) {
    let modern = in_force(state.0, wanted, raw);
    let direct = scheme(state.1, modern && has_sticks, raw);
    let out = with_jump(logical(raw, direct), raw, modern, direct, state.2);
    ((modern, direct, out & JUMP != 0), out)
}

#[cfg(test)]
mod scheme_tests {
    use super::*;

    /// Polls `(wanted modern, has sticks, physical buttons)` from a Classic start: the logical buttons of each.
    fn play(polls: &[(bool, bool, u16)]) -> Vec<u16> {
        let mut state = (false, false, false);
        polls.iter().map(|&(wanted, sticks, raw)| {
            let (next, out) = poll(state, wanted, sticks, raw);
            state = next;
            out
        }).collect()
    }

    #[test]
    fn dialogue_edges_across_pad_modes() {
        for modern in [false, true] {
            for sticks in [false, true] {
                let (state, _) = poll((false, false, false), modern, sticks, 0);
                let down = if modern && sticks { STICK_DOWN } else { C_DOWN };
                for (key, advance, fill) in [(A,true,true), (B,true,true), (START,true,true),
                                              (C_UP,true,false), (down,false,true), (Z,false,false)] {
                    let (next, first) = poll(state, modern, sticks, key);
                    assert_eq!((message_advance(first), message_fill(first)), (advance, fill));
                    let held = poll(next, modern, sticks, key).1 & !first;
                    assert!(!message_advance(held) && !message_fill(held));
                }
            }
        }
    }

    #[test]
    fn classic_reads_the_original_table_on_every_pad_and_never_jumps() {
        for sticks in [false, true] {
            for raw in 0..=u16::MAX {
                for jumping in [false, true] {
                    let (state, out) = poll((false, false, jumping), false, sticks, raw);
                    assert_eq!(out, raw & !JUMP, "{raw:#06x}");
                    assert_eq!(state, (false, false, false));
                }
            }
            // The chord and Triangle are what they were: R2 Navi with Cross the action, Triangle the first item.
            assert_eq!(play(&[(false, sticks, C_UP), (false, sticks, C_UP | A), (false, sticks, JUMP_DIRECT)]), [C_UP, C_UP | A, C_LEFT]);
        }
        assert_eq!(jump_prompt(false, false), [0, 0]);
        assert_eq!(jump_prompt(false, true), [0, 0]);
        for mask in [A, B, Z, R, L, START, C_UP, C_DOWN, C_LEFT, C_RIGHT] {
            assert_eq!(physical(mask, false), mask, "Classic prompts show the original buttons");
        }
    }

    #[test]
    fn modern_is_the_direct_items_and_the_jump_by_pad_mode() {
        for raw in 0..=u16::MAX {
            if raw == 0 { continue; }
            // From rest in Modern (the state a poll with nothing held leaves).
            let (rest, _) = poll((false, false, false), true, true, 0);
            assert_eq!(rest, (true, true, false));
            assert_eq!(poll(rest, true, true, raw).1, with_jump(logical(raw, true), raw, true, true, false), "{raw:#06x}");
            let (rest, _) = poll((false, false, false), true, false, 0);
            assert_eq!(rest, (true, false, false));
            assert_eq!(poll(rest, true, false, raw).1, with_jump(raw, raw, true, false, false), "{raw:#06x}");
        }
        assert_eq!(play(&[(true, true, 0), (true, true, JUMP_DIRECT), (true, true, STICK_LEFT)]), [0, JUMP, C_LEFT]);
        assert_eq!(play(&[(true, false, 0), (true, false, C_UP), (true, false, C_UP | A)]), [0, C_UP, C_UP | JUMP]);
    }

    #[test]
    fn a_changed_choice_waits_for_an_empty_pad_and_makes_no_edge() {
        let states = [0, JUMP_DIRECT, C_UP | A, C_UP, A, STICK_LEFT, STICK_DOWN | B, C_DOWN, C_RIGHT | STICK_UP, Z | R];
        for sticks in [false, true] {
            for first in [false, true] {
                for &held in &states {
                    for &next in &states {
                        // The choice changes while `held` is down; it is then changed to `next` without letting go, then let go.
                        let polls = [(first, sticks, 0), (first, sticks, held), (!first, sticks, held), (!first, sticks, held | next), (!first, sticks, 0), (!first, sticks, next)];
                        let out = play(&polls);
                        assert_eq!(out[2], out[1], "the choice alone changed a button: {polls:?}");
                        if held != 0 {
                            // Still the old scheme until the pad is empty: the same as never having changed.
                            let same = play(&[(first, sticks, 0), (first, sticks, held), (first, sticks, held), (first, sticks, held | next)]);
                            assert_eq!(out[..4], same[..], "{polls:?}");
                        }
                        assert_eq!(out[4], 0);
                        // After the empty poll the new scheme reads as from a cold start in it.
                        assert_eq!(out[5], play(&[(!first, sticks, 0), (!first, sticks, next)])[1], "{polls:?}");
                    }
                }
            }
        }
        // Triangle held as Classic's item while Modern is chosen: no jump until it is let go and pressed again.
        assert_eq!(play(&[(false, true, C_LEFT), (true, true, C_LEFT), (true, true, 0), (true, true, C_LEFT)]), [C_LEFT, C_LEFT, 0, JUMP]);
        // R2 and Cross held as Classic's Navi and action while Modern is chosen on a digital pad: no jump from the hold.
        assert_eq!(play(&[(false, false, C_UP | A), (true, false, C_UP | A), (true, false, 0)]), [C_UP | A, C_UP | A, 0]);
    }
}

#[cfg(test)]
mod jump_tests {
    use super::*;

    /// A pad as a list of polls `(has sticks, physical buttons)`: the logical buttons of each poll, as `padtap::play_pad` makes them.
    fn play(polls: &[(bool, u16)]) -> Vec<u16> {
        let (mut direct, mut out) = (false, 0);
        polls.iter().map(|&(sticks, raw)| {
            direct = scheme(direct, sticks, raw);
            out = with_jump(logical(raw, direct), raw, true, direct, out & JUMP != 0);
            out
        }).collect()
    }

    #[test]
    fn a_pad_with_sticks_jumps_on_triangle_and_on_nothing_else() {
        for raw in 0..=u16::MAX {
            let out = with_jump(logical(raw, true), raw, true, true, false);
            assert_eq!(out & JUMP != 0, raw & JUMP_DIRECT != 0, "{raw:#06x}");
            assert_eq!(out & !JUMP, logical(raw, true) & !JUMP, "the jump changes no other button: {raw:#06x}");
        }
        assert_eq!(with_jump(logical(JUMP, true), JUMP, true, true, false), 0, "the pad's L3 is not the jump");
        assert_eq!(jump_prompt(true, true), [JUMP_DIRECT, 0]);
    }

    #[test]
    fn a_digital_pad_jumps_on_cross_with_r2_held() {
        assert_eq!(play(&[(false, 0), (false, C_UP), (false, C_UP | A), (false, C_UP | A), (false, C_UP), (false, 0)]),
            [0, C_UP, C_UP | JUMP, C_UP | JUMP, C_UP, 0]);
        // Without the chord every button reads as before.
        for raw in 0..=u16::MAX {
            if raw & JUMP == 0 && raw & (C_UP | A) != C_UP | A {
                assert_eq!(with_jump(logical(raw, false), raw, true, false, false), raw, "{raw:#06x}");
            }
        }
        assert_eq!(jump_prompt(true, false), [C_UP, A]);
        // The chord's buttons are the ones the game reads for Navi and the action: the prompt cannot show others.
        assert_eq!([physical(C_UP, false), physical(A, false)], jump_prompt(true, false));
    }

    #[test]
    fn the_chords_cross_is_never_the_action_button() {
        // R2 let go first with Cross still down: no action press appears, the jump stays one press until Cross is let go.
        let out = play(&[(false, C_UP), (false, C_UP | A), (false, A), (false, A), (false, 0), (false, A)]);
        assert_eq!(out, [C_UP, C_UP | JUMP, JUMP, JUMP, 0, A]);
        // Cross alone is the action; Cross held when R2 comes down becomes the jump, the action is let go.
        assert_eq!(play(&[(false, A), (false, A | C_UP), (false, A)]), [A, C_UP | JUMP, JUMP]);
        // Other buttons held with the chord are untouched.
        assert_eq!(play(&[(false, STICK_UP | C_UP), (false, STICK_UP | C_UP | A | Z)]), [STICK_UP | C_UP, STICK_UP | C_UP | Z | JUMP]);
    }

    #[test]
    fn a_held_jump_is_one_edge_and_a_mode_change_makes_none() {
        let edges = |out: &[u16]| out.windows(2).filter(|w| w[1] & JUMP != 0 && w[0] & JUMP == 0).count();
        assert_eq!(edges(&play(&[(true, 0), (true, JUMP_DIRECT), (true, JUMP_DIRECT), (true, JUMP_DIRECT), (true, 0)])), 1);
        // Triangle held as the digital pad's item while the pad becomes analogue: it stays the item until let go, no jump.
        let out = play(&[(false, 0), (false, C_LEFT), (true, C_LEFT), (true, C_LEFT), (true, 0), (true, C_LEFT)]);
        assert_eq!(out, [0, C_LEFT, C_LEFT, C_LEFT, 0, JUMP]);
        // Triangle held as the jump while the pad becomes digital: no item press appears until it is pressed again.
        let out = play(&[(true, 0), (true, JUMP_DIRECT), (false, JUMP_DIRECT), (false, 0), (false, C_LEFT)]);
        assert_eq!(out, [0, JUMP, JUMP, 0, C_LEFT]);
    }
}

#[cfg(test)]
mod direct_tests {
    use super::*;

    const DPAD: u16 = STICK_UP | STICK_RIGHT | STICK_DOWN | STICK_LEFT;
    const OLD_ITEMS: u16 = C_LEFT | C_DOWN | C_RIGHT;
    const KEPT: u16 = !SCHEME_BUTTONS;

    #[test]
    fn a_digital_pad_reads_as_before() {
        for raw in 0..=u16::MAX {
            assert_eq!(logical(raw, false), raw);
        }
        for mask in [A, B, Z, R, L, START, C_UP, C_DOWN, C_LEFT, C_RIGHT, STICK_UP, STICK_LEFT] {
            assert_eq!(physical(mask, false), mask);
        }
    }

    #[test]
    fn the_direct_scheme_puts_each_item_on_its_dpad_direction_and_nothing_else() {
        assert_eq!(logical(STICK_LEFT, true), C_LEFT);
        assert_eq!(logical(STICK_DOWN, true), C_DOWN);
        assert_eq!(logical(STICK_RIGHT, true), C_RIGHT);
        assert_eq!(logical(STICK_UP, true), 0);
        // The digital pad's item buttons fire nothing, alone or with anything else.
        assert_eq!(logical(OLD_ITEMS, true), 0);
        for raw in 0..=u16::MAX {
            let out = logical(raw, true);
            // The D-pad never reaches the game as a direction, so it cannot move Link.
            assert_eq!(out & DPAD, 0, "{raw:#06x}");
            // Sword, action, Navi, shield, target, map and Start pass through untouched.
            assert_eq!(out & KEPT, raw & KEPT, "{raw:#06x}");
            // An item is held exactly while its D-pad direction is.
            for (pad, item) in DIRECT {
                assert_eq!(out & item != 0, raw & pad != 0, "{raw:#06x}");
            }
        }
    }

    #[test]
    fn a_prompt_shows_the_button_the_scheme_reads() {
        for direct in [false, true] {
            for item in [C_LEFT, C_DOWN, C_RIGHT] {
                let shown = physical(item, direct);
                assert_eq!(shown.count_ones(), 1);
                assert_eq!(logical(shown, direct), item, "pressing the prompt's button gives its item");
            }
            for kept in [A, B, Z, R, L, START, C_UP] {
                assert_eq!(physical(kept, direct), kept);
                assert_eq!(logical(kept, direct), kept);
            }
        }
        assert_eq!([physical(C_LEFT, true), physical(C_DOWN, true), physical(C_RIGHT, true)], [STICK_LEFT, STICK_DOWN, STICK_RIGHT]);
    }

    /// A pad as a list of polls `(has sticks, physical buttons)`: the logical buttons of each poll.
    fn play(polls: &[(bool, u16)]) -> Vec<u16> {
        let mut direct = false;
        polls.iter().map(|&(sticks, raw)| {
            direct = scheme(direct, sticks, raw);
            logical(raw, direct)
        }).collect()
    }

    fn edges(logical: &[u16]) -> Vec<(usize, u16, u16)> {
        let mut before = 0;
        let mut out = Vec::new();
        for (k, &now) in logical.iter().enumerate() {
            if now != before {
                out.push((k, now & !before, before & !now));
            }
            before = now;
        }
        out
    }

    #[test]
    fn the_scheme_follows_the_pad_mode_with_nothing_held() {
        assert_eq!(play(&[(true, 0), (true, STICK_LEFT), (true, 0), (false, 0), (false, STICK_LEFT), (false, C_LEFT)]),
            [0, C_LEFT, 0, 0, STICK_LEFT, C_LEFT]);
    }

    #[test]
    fn a_direction_held_across_the_analog_button_makes_no_item_press() {
        // Walking left on the D-pad of a digital pad, ANALOG pressed, the direction still held, then let go and pressed again.
        let out = play(&[(false, 0), (false, STICK_LEFT), (true, STICK_LEFT), (true, STICK_LEFT), (true, 0), (true, STICK_LEFT), (true, 0)]);
        assert_eq!(out, [0, STICK_LEFT, STICK_LEFT, STICK_LEFT, 0, C_LEFT, 0]);
        assert!(edges(&out[..5]).iter().all(|&(_, down, _)| down & OLD_ITEMS == 0), "no phantom item");
    }

    #[test]
    fn an_item_held_across_a_mode_change_is_released_only_by_the_player() {
        // The slingshot held on the digital pad's C-left while the pad becomes analogue: it stays held until the button is let go.
        let out = play(&[(false, C_LEFT), (true, C_LEFT), (true, C_LEFT), (true, 0), (true, C_LEFT)]);
        assert_eq!(out, [C_LEFT, C_LEFT, C_LEFT, 0, 0]);
        assert_eq!(edges(&out), [(0, C_LEFT, 0), (3, 0, C_LEFT)]);
        // And the other way: held on D-pad Left of an analogue pad while it becomes digital.
        let out = play(&[(true, 0), (true, STICK_LEFT), (false, STICK_LEFT), (false, STICK_LEFT), (false, 0), (false, STICK_LEFT)]);
        assert_eq!(out, [0, C_LEFT, C_LEFT, C_LEFT, 0, STICK_LEFT]);
        assert_eq!(edges(&out), [(1, C_LEFT, 0), (4, 0, C_LEFT), (5, STICK_LEFT, 0)]);
    }

    #[test]
    fn a_pad_pulled_out_and_put_back_makes_no_edge_of_its_own() {
        // An empty port reads no sticks and no buttons. Put back with a direction already held, the pad's first polls are
        // digital (the handshake) and then analogue: the direction moves, as it was read first, and fires no item.
        let out = play(&[(true, B), (false, 0), (false, 0), (false, STICK_DOWN), (true, STICK_DOWN), (true, 0), (true, STICK_DOWN)]);
        assert_eq!(out, [B, 0, 0, STICK_DOWN, STICK_DOWN, 0, C_DOWN]);
        // Put back answering in analogue mode at once with the direction held: the same, the scheme waits for the release.
        assert_eq!(play(&[(true, 0), (false, 0), (true, STICK_DOWN), (true, STICK_DOWN), (true, 0), (true, STICK_DOWN)]),
            [0, 0, STICK_DOWN, STICK_DOWN, 0, C_DOWN]);
    }

    #[test]
    fn every_change_of_a_logical_button_has_a_physical_change_behind_it() {
        // All mode flips over every pair of scheme-button states: a logical edge needs a physical edge on the same poll.
        let states = [0, STICK_LEFT, STICK_DOWN, STICK_RIGHT, STICK_UP, C_LEFT, C_DOWN, C_RIGHT, STICK_LEFT | C_LEFT, STICK_DOWN | B];
        for first_mode in [false, true] {
            for &held in &states {
                for &next in &states {
                    for second_mode in [false, true] {
                        let polls = [(first_mode, 0), (first_mode, held), (second_mode, held), (second_mode, next), (second_mode, 0)];
                        let out = play(&polls);
                        assert_eq!(out[2], out[1], "a mode change alone changed a button: {polls:?}");
                        for k in 1..polls.len() {
                            if polls[k].1 == polls[k - 1].1 {
                                assert_eq!(out[k], out[k - 1], "{polls:?} poll {k}");
                            }
                        }
                        assert_eq!(out[4], 0);
                    }
                }
            }
        }
    }
}
