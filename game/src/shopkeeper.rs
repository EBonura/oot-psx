//! Kokiri En_Ossan greeting and owner conversation. Shelf buying is not active.
use crate::message::{ChoiceInput, Dialogue, Terminal, Update};

pub const HELLO: u16 = 0x009e;
pub const MENU: u16 = 0x0083;
pub const TALK: u16 = 0x10ba;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Idle,
    Greeting,
    Menu,
    Talk,
    Closing,
    ContinueShopping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Result {
    Active,
    Continue(u16),
    Closed,
}

pub struct Conversation {
    pub state: State,
    closing_ticks: u8,
}

impl Conversation {
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub const fn new() -> Self {
        Self {
            state: State::Idle,
            closing_ticks: 0,
        }
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn begin(&mut self) -> u16 {
        self.state = State::Greeting;
        self.closing_ticks = 0;
        HELLO
    }

    pub fn active(&self) -> bool {
        self.state != State::Idle
    }

    /// EnOssan sets PLAYER_STATE2_29 on acceptance, clears it before fanfare
    /// and in EndInteraction, then sets it again when browsing resumes.
    pub fn hides_player(&self, item_phase: Option<u8>) -> bool {
        self.active()
            && !matches!(self.state, State::Closing | State::ContinueShopping)
            && !matches!(item_phase, Some(3 | 4 | 5 | 6))
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn resume_menu(&mut self) -> u16 {
        self.state = State::Menu;
        MENU
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn end_shopping(&mut self) {
        self.close();
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn continue_shopping_prompt(&mut self) {
        self.state = State::ContinueShopping;
    }

    /// Original EnOssan_State_* observes the message state before advancing it.
    /// ChoiceInput belongs to Play, preserving the native function-static latch.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn update(
        &mut self,
        dialogue: &mut Dialogue<'_>,
        advance: bool,
        cancel: bool,
        stick_y: i32,
        choice_input: &mut ChoiceInput,
    ) -> Result {
        if self.state == State::Closing {
            self.closing_ticks -= 1;
            if self.closing_ticks == 0 {
                self.state = State::Idle;
                return Result::Closed;
            }
            return Result::Active;
        }
        let waiting = dialogue.revealed() == dialogue.message.total_chars();
        // EnOssan_TestEndInteraction in the ready choice states; the greeting tests it below, once its box advances.
        if matches!(self.state, State::Menu | State::ContinueShopping) && waiting && cancel {
            self.close();
            return Result::Active;
        }
        // Message_ShouldAdvance accepts B at EVENT; shop YREG(31)=1 prevents
        // B from skipping displaying text. A retains the existing reveal edge.
        match dialogue.update_owned(advance, advance && !cancel, stick_y, choice_input) {
            Update::Event if waiting && advance => {
                // EnOssan_State_StartConversation: B ends the conversation at the greeting.
                if self.state == State::Greeting && cancel {
                    self.close();
                } else if self.state == State::Greeting || self.state == State::Talk {
                    self.state = State::Menu;
                    return Result::Continue(MENU);
                }
            }
            Update::Choice(0) if self.state == State::Menu => {
                self.state = State::Talk;
                return Result::Continue(TALK);
            }
            Update::Choice(1) if self.state == State::Menu => {
                // EnOssan_State_FacingShopkeeper: NA_SE_SY_DECIDE for Quit too (EnOssan_FacingShopkeeperDialogResult returns true).
                crate::sfx::play_id(0x4808);
                self.close();
            }
            Update::Choice(0) if self.state == State::ContinueShopping => {
                return Result::Continue(self.resume_menu());
            }
            Update::Choice(1) if self.state == State::ContinueShopping => self.close(),
            _ => {}
        }
        Result::Active
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn close(&mut self) {
        // EnOssan_EndInteraction: MSGMODE_TEXT_CLOSING, stateTimer = 4.
        self.state = State::Closing;
        self.closing_ticks = 4;
    }
}

pub fn message_supported(id: u16, terminal: Terminal) -> bool {
    match id {
        HELLO | TALK => terminal == Terminal::Event,
        MENU => terminal == Terminal::Choice { first_line: 2 },
        _ => false,
    }
}
