//! Cutscene text driver shared by the new-game opening beats.
//!
//! `CutsceneCmd_Text` (z_demo.c) opens a textbox once `curFrame > startFrame` and, when `curFrame`
//! reaches the entry's `endFrame` while the box is still open, subtracts the frame it just added:
//! the cutscene clock freezes until the dialogue closes. That is why the retail opening lasts
//! minutes (the Deku Tree speaks ten boxes, each waiting for the A button) while the script itself
//! is only a few hundred frames. This driver reproduces that rule on top of the gameplay
//! [`Dialogue`] state machine, which already owns page boundaries, the type-in clock and the
//! delayed boundaries of the narration (`MESSAGE_FADE` is extracted as a delayed box break).
//!
//! Every method lives in the Forest overlay with the opening beats that call it.

use crate::message::{self, Dialogue, Message, Terminal, Update};

/// One `CS_TEXT` entry: the box opens after `start` and holds the clock at `end`.
#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub start: u32,
    pub end: u32,
    pub text: Option<Message<'a>>,
}

pub const MAX_ENTRIES: usize = 4;

pub struct Script<'a> {
    entries: [Entry<'a>; MAX_ENTRIES],
    next: usize,
    open: Option<usize>,
    dialogue: Option<Dialogue<'a>>,
    /// Ticks the open box has shown its fully typed last delayed page.
    settled: u32,
    /// The cutscene frame (`csCtx->curFrame`).
    pub frame: u32,
}

impl<'a> Script<'a> {
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn new(entries: [Entry<'a>; MAX_ENTRIES]) -> Self {
        Script { entries, next: 0, open: None, dialogue: None, settled: 0, frame: 0 }
    }

    /// The boxes of a script's `CS_CMD_TEXT` entries (`CutsceneCmd_Text`), in script order, each with its id's message from
    /// `message` (an id it has none for opens nothing and ends the list).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn from_commands(commands: &crate::cutscene::Commands<'_>, message: fn(u16) -> Option<Message<'a>>) -> Self {
        let mut entries = [Entry { start: u32::MAX, end: 0, text: None }; MAX_ENTRIES];
        for (n, e) in entries.iter_mut().enumerate() {
            if let Some(t) = commands.text_entry(n) {
                *e = Entry { start: u32::from(t.start), end: u32::from(t.end), text: message(t.id) };
            }
        }
        Self::new(entries)
    }

    /// The clock is frozen by an open box that reached its end frame.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn holding(&self) -> bool {
        match (self.open, self.dialogue.is_some()) {
            (Some(i), true) => self.frame >= self.entries[i].end,
            _ => false,
        }
    }

    /// True while any box is open.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    pub fn talking(&self) -> bool {
        self.dialogue.is_some()
    }

    /// One 20 Hz tick: update the open box (`a` is the A button press edge, `fill` a press that may only complete the printing), then advance the
    /// cutscene clock unless a box is holding it, then open the next box that came due.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    #[optimize(size)]
    pub fn tick(&mut self, a: bool, fill: bool) {
        if let Some(d) = self.dialogue.as_mut() {
            let closed = match d.update(a, a || fill) {
                Update::Closed => true,
                _ => {
                    // A last page with no characters (the narration's trailing END) closes at
                    // once; a typed last page with a delayed boundary closes when it elapses.
                    let m = &d.message;
                    let last = m.next_box().is_none();
                    let empty = m.total_chars() == 0 && m.terminal == Terminal::End;
                    let timed = match m.terminal {
                        Terminal::Delayed(n) if last && d.revealed() >= m.total_chars() => {
                            self.settled += 1;
                            self.settled > n as u32
                        }
                        _ => false,
                    };
                    last && (empty || timed)
                }
            };
            if closed {
                self.dialogue = None;
                self.settled = 0;
            }
        }
        if !self.holding() {
            self.frame += 1;
        }
        if self.dialogue.is_none() && self.next < MAX_ENTRIES {
            let e = self.entries[self.next];
            if let Some(text) = e.text {
                if self.frame > e.start {
                    self.open = Some(self.next);
                    self.next += 1;
                    self.dialogue = Some(Dialogue::new(text));
                }
            } else {
                self.next = MAX_ENTRIES;
            }
        }
    }

    /// Draw the open box.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_prologue.text")]
    #[optimize(size)]
    pub fn draw(&self) {
        if let Some(d) = self.dialogue.as_ref() {
            message::draw_aged(&d.message, d.revealed(), d.age, d.awaiting_input());
        }
    }
}
