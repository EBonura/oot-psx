//! NTSC File Select options. The caller owns repeat timing and persistence.
#[derive(Default, Clone, Copy)]
pub struct Options {
    pub sound: u8,
    pub hold: bool,
    pub target_row: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Cursor,
    Decide,
    CursorTwice,
    CursorDecide,
    Confirm([u8; 2]),
}
impl Options {
    /// dx and dy are discrete steps from Menu::stick. Cross = A, Square = B.
    pub fn tick(&mut self, dx: i32, dy: i32, cross: bool, square: bool) -> Effect {
        use Effect::{Confirm, Cursor, CursorDecide, CursorTwice, Decide, None};
        if square {
            return Confirm([self.sound, self.hold as u8]);
        }
        if dx != 0 {
            if self.target_row {
                self.hold = !self.hold;
            } else {
                self.sound = (self.sound + if dx < 0 { 3 } else { 1 }) & 3;
            }
        }
        if dy != 0 || cross {
            self.target_row = !self.target_row;
        }
        match (dx != 0, dy != 0, cross) {
            (true, true, _) => CursorTwice,
            (false, true, _) => Cursor,
            (true, false, true) => CursorDecide,
            (false, false, true) => Decide,
            (true, false, false) => Cursor,
            (false, false, false) => None,
        }
    }
}
