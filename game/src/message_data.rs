//! Zero-copy native textbox pages. Shared with the host message checks.

/// Line bytes the cook (`tools/oot-extract` `msg.rs`) uses for the control codes `Message_DrawText` draws, from OMSG3 on:
/// the NES button and stick glyphs 0xA0..0xAA as 0x01..0x0B, `MESSAGE_SHIFT` as 0x0D followed by its pixel count (below
/// 0x80), `MESSAGE_ITEM_ICON`'s place as 0x0E, and `MESSAGE_NAME` as eight slots 0x18..0x1F, one per character of the
/// save's name (`Message_Decode`); slots past the name's end draw nothing and take no time.
pub const TOKEN_GLYPH_FIRST: u8 = 0x01;
pub const TOKEN_GLYPH_LAST: u8 = 0x0B;
pub const TOKEN_SHIFT: u8 = 0x0D;
/// `MESSAGE_TIME` as five pairs, this byte then the character's place 0..5 (below 0x80), for "hh:mm" (`Message_Decode`): the font
/// prints the scene's time of day there (`gossip::clock_char`).
pub const TOKEN_TIME: u8 = 0x0C;
/// MESSAGE_TOKENS reserves three places. Missing digits draw nothing and cost no ticks.
pub const TOKEN_SKULL: u8 = 0x0F;

#[inline(never)]
pub fn skull_digit(place: u8) -> u8 {
    #[cfg(target_arch = "mips")]
    // SAFETY: same single-threaded save as player_name_codes, read during text processing.
    let count = unsafe { crate::SAVE_CONTEXT.inventory.tokens };
    #[cfg(not(target_arch = "mips"))]
    let count = 0;
    token_digit(count, place)
}

#[inline(always)]
pub fn token_digit(count: i16, place: u8) -> u8 {
    let n = count.clamp(0, 100) as u8;
    let places = u8::from(n >= 10) + u8::from(n == 100);
    if place > places { return 0; }
    b'0' + match places - place {
        2 => 1,
        1 => n / 10 % 10,
        _ => n % 10,
    }
}

pub const TOKEN_ITEM_ICON: u8 = 0x0E;
pub const TOKEN_NAME: u8 = 0x18;
pub const TOKEN_NAME_LAST: u8 = 0x1F;
/// A page's item icon: the item id and a 32x32 OSPR (`hud::upload_message_icon`).
pub const ICON_BYTES: usize = 1 + 560;

/// The save's name in the file select's codes (message.h `FILENAME_*`), read where the console keeps it.
#[cfg(target_arch = "mips")]
fn name_codes() -> [u8; 8] {
    crate::message::player_name_codes()
}
/// The host checks' name (`FILENAME_*` codes): blank by default, which reads as "Link".
#[cfg(not(target_arch = "mips"))]
pub static mut HOST_NAME_CODES: [u8; 8] = [0xDF; 8];
#[cfg(not(target_arch = "mips"))]
fn name_codes() -> [u8; 8] {
    // SAFETY: host checks are single-threaded.
    unsafe { HOST_NAME_CODES }
}

/// `Message_Decode`'s `MESSAGE_NAME`: the save's name as text, trailing blanks dropped, and its length. A save with no
/// name (a start that skipped the file select's name entry) reads as "Link", the name the cook used to bake in.
pub fn player_name() -> ([u8; 8], usize) {
    let codes = name_codes();
    let mut len = codes.len();
    while len > 0 && codes[len - 1] == 0xDF {
        len -= 1;
    }
    if len == 0 {
        return (*b"Link    ", 4);
    }
    let mut out = [b' '; 8];
    for (o, &c) in out.iter_mut().zip(codes.iter()).take(len) {
        *o = match c {
            0xDF => b' ',
            0xEA => b'.',
            0xE4 => b'-',
            0x00..=0x09 => b'0' + c,
            0xAB..=0xC4 => b'A' + (c - 0xAB),
            0xC5..=0xDE => b'a' + (c - 0xC5),
            _ => b'?',
        };
    }
    (out, len)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminal {
    End,
    Next,
    Linked,
    Event,
    Persistent,
    Delayed(u16),
    Choice { first_line: u8 },
}

#[derive(Clone, Copy)]
pub struct Message<'a> {
    bytes: &'a [u8],
    page: usize,
    lines: usize,
    end: usize,
    remaining: u16,
    pub page_index: u16,
    pub text_id: u16,
    pub box_type: u8,
    pub box_pos: u8,
    pub num_lines: usize,
    pub terminal: Terminal,
    pub unskippable: bool,
    /// Where this page's item icon starts in `bytes` (0: none): its own (flags bit 2) or an earlier page's (bit 3).
    icon: usize,
}

fn word(bytes: &[u8], offset: usize) -> Option<u16> {
    let b = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

impl<'a> Message<'a> {
    #[optimize(size)]
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        if bytes.get(..4)? != b"OMSG" {
            return None;
        }
        match word(bytes, 4)? {
            2 | 3 | 4 | 5 => {
                let count = word(bytes, 10)?;
                if count == 0 {
                    return None;
                }
                let first = Self::page(bytes, 12, count)?;
                if first.text_id != word(bytes, 6)? {
                    return None;
                }
                // Validate every record once, including linkage and the final boundary.
                let mut current = first;
                let mut has_choice = false;
                let mut has_persistent = false;
                loop {
                    current.validate_lines()?;
                    has_choice |= matches!(current.terminal, Terminal::Choice { .. });
                    has_persistent |= current.terminal == Terminal::Persistent;
                    if current.remaining == 1 {
                        if current.end != bytes.len()
                            || matches!(
                                current.terminal,
                                Terminal::Next | Terminal::Linked | Terminal::Delayed(_)
                            )
                        {
                            return None;
                        }
                        break;
                    }
                    let next = current.next_box()?;
                    if current.terminal == Terminal::Linked
                        && word(bytes, current.page + 8)? != next.text_id
                    {
                        return None;
                    }
                    current = next;
                }
                if word(bytes, 4)? == 4 && !has_choice { return None; }
                if word(bytes, 4)? == 5 && !has_persistent { return None; }
                Some(first)
            }
            _ => None,
        }
    }

    fn page(bytes: &'a [u8], offset: usize, remaining: u16) -> Option<Self> {
        let length = word(bytes, offset)? as usize;
        if length < 12 {
            return None;
        }
        let end = offset.checked_add(length)?;
        bytes.get(offset..end)?;
        let argument = word(bytes, offset + 8)?;
        let terminal = match bytes[offset + 6] {
            0x02 => Terminal::End,
            0x04 => Terminal::Next,
            0x07 => Terminal::Linked,
            0x0B => Terminal::Event,
            0x0A if word(bytes, 4)? == 5 && argument == 0 => Terminal::Persistent,
            0x0C => Terminal::Delayed(argument),
            0x1B if matches!(word(bytes, 4), Some(4 | 5))
                && matches!(argument & 0xff, 2 | 3)
                && (argument >> 8) + (argument & 0xff) == u16::from(bytes[offset + 10]) => {
                Terminal::Choice { first_line: (argument >> 8) as u8 }
            }
            _ => return None,
        };
        // Flags: bit 0 no-skip, bit 1 the record ends with the sound (character index, id), bit 2 it carries an item icon
        // before that, bit 3 it shows an earlier page's icon.
        let flags = bytes[offset + 7];
        if flags > 15 || flags & 12 == 12 || bytes[offset + 11] > 2 {
            return None;
        }
        let sfx_bytes = if flags & 2 != 0 { 4 } else { 0 };
        let icon = if flags & 4 != 0 { end.checked_sub(sfx_bytes + ICON_BYTES)? } else { 0 };
        Some(Self {
            bytes,
            page: offset,
            lines: offset + 12,
            end,
            remaining,
            page_index: 0,
            text_id: word(bytes, offset + 2)?,
            box_type: bytes[offset + 4],
            box_pos: bytes[offset + 5],
            num_lines: bytes[offset + 10] as usize,
            terminal,
            unskippable: flags & 1 != 0,
            icon,
        })
    }

    #[optimize(size)]
    fn validate_lines(&self) -> Option<()> {
        if self.num_lines == 0 || self.num_lines > 4 {
            return None;
        }
        if let Terminal::Choice { first_line } = self.terminal {
            if (first_line as usize..self.num_lines).any(|i| self.line(i).is_empty()) {
                return None;
            }
        }
        let mut offset = self.lines;
        for _ in 0..self.num_lines {
            let length = *self.bytes.get(offset)? as usize;
            offset = offset.checked_add(1)?;
            let end = offset.checked_add(length)?;
            if end > self.end {
                return None;
            }
            let line = self.bytes.get(offset..end)?;
            let tokens = matches!(word(self.bytes, 4), Some(3 | 4 | 5));
            let mut k = 0;
            while k < line.len() {
                let b = line[k];
                k += 1;
                if tokens && (b == TOKEN_SHIFT || b == TOKEN_TIME || b == TOKEN_SKULL) {
                    // The pixel count (or the clock character's place) rides in the next byte, inside the line.
                    if line.get(k).map_or(true, |a| *a >= if b == TOKEN_SKULL { 3 } else { 0x80 }) {
                        return None;
                    }
                    k += 1;
                    continue;
                }
                let token = b == 0x7f
                    || (TOKEN_GLYPH_FIRST..=TOKEN_GLYPH_LAST).contains(&b)
                    || (TOKEN_NAME..=TOKEN_NAME_LAST).contains(&b)
                    || (b == TOKEN_ITEM_ICON && self.icon != 0);
                if !((0x20..=0x7E).contains(&b) || (0x10..=0x17).contains(&b) || (tokens && token)) {
                    return None;
                }
            }
            offset = end;
        }
        if self.bytes[self.page + 11] == 2 {
            // Format 2: one byte per line, the steps before its first character beyond one a character.
            offset += self.num_lines;
        } else if self.bytes[self.page + 11] == 1 {
            let mut previous = 0;
            for _ in 0..self.total_chars() {
                let tick = word(self.bytes, offset)?;
                if tick < previous {
                    return None;
                }
                previous = tick;
                offset += 2;
            }
        }
        let flags = self.bytes[self.page + 7];
        let sfx_bytes = if flags & 2 != 0 { 4 } else { 0 };
        if flags & 4 != 0 {
            if offset != self.icon || self.bytes.get(self.icon + 1..self.icon + 5)? != b"OSPR" {
                return None;
            }
            offset += ICON_BYTES;
        }
        (offset + sfx_bytes == self.end).then_some(())
    }

    /// The page's sound (`MESSAGE_SFX`: Navi's voice in her wake-up text, a Deku Scrub's cry) and the character it plays
    /// at, when the record's flags say it ends with them.
    pub fn sfx(&self) -> Option<(u16, usize)> {
        if self.bytes[self.page + 7] & 2 == 0 {
            return None;
        }
        Some((word(self.bytes, self.end - 2)?, word(self.bytes, self.end - 4)? as usize))
    }

    /// The page's item icon (`MESSAGE_ITEM_ICON`): the item id and its 32x32 OSPR.
    pub fn icon(&self) -> Option<(u8, &'a [u8])> {
        if self.icon == 0 {
            return None;
        }
        Some((self.bytes[self.icon], self.bytes.get(self.icon + 1..self.icon + ICON_BYTES)?))
    }

    pub fn next_box(&self) -> Option<Self> {
        if self.remaining <= 1
            || !matches!(
                self.terminal,
                Terminal::Next | Terminal::Linked | Terminal::Delayed(_)
            )
        {
            return None;
        }
        let mut next = Self::page(self.bytes, self.end, self.remaining - 1)?;
        next.page_index = self.page_index + 1;
        if self.bytes[next.page + 7] & 8 != 0 {
            next.icon = self.icon;
        }
        Some(next)
    }

    /// Options a choice box offers: its option lines (`MESSAGE_TWO_CHOICE` two, `MESSAGE_THREE_CHOICE` three); 0 for other boxes.
    pub fn choices(&self) -> u8 {
        match self.terminal {
            Terminal::Choice { first_line } => (self.num_lines - first_line as usize) as u8,
            _ => 0,
        }
    }

    pub fn line(&self, index: usize) -> &'a str {
        let mut offset = self.lines;
        for i in 0..self.num_lines {
            let Some(&length) = self.bytes.get(offset) else {
                return "";
            };
            offset += 1;
            let end = offset + length as usize;
            if end > self.end {
                return "";
            }
            if i == index {
                return core::str::from_utf8(&self.bytes[offset..end]).unwrap_or("");
            }
            offset = end;
        }
        ""
    }

    #[optimize(size)]
    pub fn gameplay_supported(&self) -> bool {
        let mut page = *self;
        loop {
            if matches!(page.terminal, Terminal::Event | Terminal::Persistent | Terminal::Choice { .. }) {
                return false;
            }
            match page.next_box() {
                Some(next) => page = next,
                None => return page.terminal == Terminal::End,
            }
        }
    }

    /// How many line bytes are out `ticks` updates into the page. Name slots past the save's name come out with the
    /// character before them and give back their ticks, so the text after a short name comes sooner (`Message_Decode`
    /// writes only the name's own characters).
    pub fn revealed_after(&self, ticks: u32) -> usize {
        let format = self.bytes[self.page + 11];
        let mut tick_at = self.lines;
        for _ in 0..self.num_lines {
            tick_at += 1 + self.bytes[tick_at] as usize;
        }
        let name_len = player_name().1;
        let (mut index, mut previous, mut slack, mut argument) = (0usize, 0u32, 0u32, false);
        let mut line_at = self.lines;
        for line in 0..self.num_lines {
            let len = self.bytes[line_at] as usize;
            for (k, &b) in self.bytes[line_at + 1..line_at + 1 + len].iter().enumerate() {
                let tick = match format {
                    1 => word(self.bytes, tick_at + 2 * index).map_or(u32::MAX, u32::from),
                    // A token's argument byte shares its tick; a line's first byte comes after the line's extra steps.
                    2 if argument => previous,
                    2 => previous + 1 + if k == 0 { u32::from(self.bytes[tick_at + line]) } else { 0 },
                    _ => index as u32 + 1,
                };
                let unused = !argument && (
                    ((TOKEN_NAME..=TOKEN_NAME_LAST).contains(&b) && usize::from(b - TOKEN_NAME) >= name_len)
                    || (b == TOKEN_SKULL && skull_digit(self.bytes[line_at + k + 2]) == 0));
                argument = !argument && (b == TOKEN_SHIFT || b == TOKEN_TIME || b == TOKEN_SKULL);
                if unused {
                    slack += tick.saturating_sub(previous);
                }
                previous = tick;
                if tick.saturating_sub(slack) > ticks {
                    return index;
                }
                index += 1;
            }
            line_at += 1 + len;
        }
        index
    }

    #[inline(never)] // seven inlined sites
    pub fn total_chars(&self) -> usize {
        (0..self.num_lines).map(|i| self.line(i).len()).sum()
    }
}

/// One update per gameplay tick. Inputs are press edges supplied by the pad loop.
/// Rendering reads this state and cannot advance it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    Active,
    Closed,
    Event,
    Persistent,
    Choice(u8),
}

/// Native function-static choice stick latch. The Play owner retains this
/// across message/actor reopen; non-choice messages do not rearm it.
pub struct ChoiceInput {
    stick_held: bool,
}

impl ChoiceInput {
    pub const fn new() -> Self { Self { stick_held: false } }

    fn select(&mut self, index: &mut u8, stick_y: i32, last: u8) -> bool {
        let previous = *index;
        if stick_y >= 30 && !self.stick_held {
            self.stick_held = true;
            *index = index.saturating_sub(1);
        } else if stick_y <= -30 && !self.stick_held {
            self.stick_held = true;
            *index = (*index + 1).min(last);
        } else if stick_y > -30 && stick_y < 30 {
            self.stick_held = false;
        }
        // Message_HandleChoiceSelection only sounds a real move, not a clamp.
        *index != previous
    }
}

/// `NA_SE_SY_MESSAGE_PASS` (`Message_ShouldAdvance`: the press that moves to the next box or answers a choice),
/// `NA_SE_SY_MESSAGE_END` (`Message_DrawText`: the last box's text all out) and `NA_SE_SY_DECIDE` (`Message_Update`: the
/// press that closes the box). Resident sounds: every area opens text boxes.
const SFX_MESSAGE_PASS: u16 = 0x4818;
const SFX_MESSAGE_END: u16 = 0x482E;
const SFX_DECIDE: u16 = 0x4808;

/// A text box sound (0: none), on the console only (the host checks share this file).
#[inline(always)]
fn play(id: u16) {
    #[cfg(target_arch = "mips")]
    if id != 0 {
        crate::sfx::play_id(id);
    }
    #[cfg(not(target_arch = "mips"))]
    let _ = id;
}

/// A page's own sound (0: none), where the area's bank has it: silent elsewhere, not counted as a miss.
#[inline(always)]
fn play_held(id: u16) {
    #[cfg(target_arch = "mips")]
    if id != 0 {
        crate::sfx::play_if_held(id);
    }
    #[cfg(not(target_arch = "mips"))]
    let _ = id;
}

#[derive(Clone, Copy)]
enum Wait {
    Boundary(u16),
    ActorContinuation(u8),
}

pub struct Dialogue<'a> {
    pub message: Message<'a>,
    pub age: u32,
    revealed: usize,
    delay: Option<Wait>,
    choice_index: u8,
}

impl<'a> Dialogue<'a> {
    pub fn new(message: Message<'a>) -> Self {
        Self {
            message,
            age: 0,
            revealed: 0,
            delay: None,
            choice_index: 0,
        }
    }

    /// Message_ContinueTextbox retains the open box and waits three updates
    /// before decoding the actor's replacement text. The wait kind preserves
    /// the full legacy boundary duration without reserving a duration bit.
    pub fn continued(message: Message<'a>) -> Self {
        let mut dialogue = Self::new(message);
        dialogue.age = 8;
        dialogue.delay = Some(Wait::ActorContinuation(3));
        dialogue
    }

    pub fn revealed(&self) -> usize {
        self.revealed
    }
    pub fn choice_index(&self) -> Option<u8> {
        matches!(self.message.terminal, Terminal::Choice { .. }).then_some(self.choice_index)
    }

    pub fn awaiting_input(&self) -> bool {
        self.delay.is_none()
            && self.revealed == self.message.total_chars()
            && !matches!(
                self.message.terminal,
                Terminal::Delayed(_) | Terminal::Event | Terminal::Persistent
            )
    }

    fn advance(&mut self) {
        if let Some(next) = self.message.next_box() {
            self.message = next;
            // Native continuation retains the already-open textbox.
            self.age = 8;
            self.revealed = 0;
            self.delay = None;
            self.choice_index = 0;
        }
    }

    pub fn update(&mut self, advance_pressed: bool, skip_pressed: bool) -> Update {
        self.update_body(advance_pressed, skip_pressed, None)
    }

    /// Message_HandleChoiceSelection: one step per excursion past +/-30,
    /// clamped at each end; only a strict neutral release rearms the stick.
    /// The actor owns Choice/Event completion and the full consumed input tick.
    pub fn update_owned(&mut self, advance_pressed: bool, skip_pressed: bool,
        stick_y: i32, choice_input: &mut ChoiceInput) -> Update {
        self.update_body(advance_pressed, skip_pressed, Some((stick_y, choice_input)))
    }

    fn update_body(&mut self, advance_pressed: bool, skip_pressed: bool,
        choice: Option<(i32, &mut ChoiceInput)>) -> Update {
        if let Some(wait) = self.delay {
            match wait {
                Wait::ActorContinuation(remaining) if remaining <= 1 => self.delay = None,
                Wait::ActorContinuation(remaining) => self.delay = Some(Wait::ActorContinuation(remaining - 1)),
                Wait::Boundary(remaining) if remaining <= 1 => self.advance(),
                Wait::Boundary(remaining) => self.delay = Some(Wait::Boundary(remaining - 1)),
            }
            return Update::Active;
        }
        if self.revealed < self.message.total_chars() {
            let before = self.revealed;
            self.age = self.age.saturating_add(1);
            self.revealed = if self.age < 8 {
                0
            } else {
                self.message.revealed_after(self.age - 8)
            };
            // A press fills the page, even where the original sets its no-skip flag (the Mido, Navi and Great
            // Deku Tree intro texts): a port convenience. The page still waits for its own press to move on, and
            // the narration (box type 4) keeps its fixed pace.
            if skip_pressed && self.message.box_type != 4 {
                self.revealed = self.message.total_chars();
                self.age = 8 + self.revealed as u32;
            }
            // Message_DrawText: the text id's first MESSAGE_SFX as the text reaches it (sMessageHasSetSfx), MESSAGE_END as an
            // ending box's text is all out.
            if let Some((id, at)) = self.message.sfx() {
                let total = self.message.total_chars();
                if self.revealed != before && before <= at && (self.revealed > at || self.revealed == total) {
                    play_held(id);
                }
            }
            if self.revealed == self.message.total_chars() && matches!(self.message.terminal, Terminal::End | Terminal::Event) {
                play(SFX_MESSAGE_END);
            }
            // A press used during display can never consume a page boundary.
            return Update::Active;
        }
        match self.message.terminal {
            Terminal::Delayed(ticks) => self.delay = Some(Wait::Boundary(ticks)),
            Terminal::Next if advance_pressed => {
                play(SFX_MESSAGE_PASS);
                self.advance();
            }
            Terminal::Linked if advance_pressed => {
                play(SFX_MESSAGE_PASS);
                // Message_ContinueTextbox uses a three-update continuation timer.
                self.delay = Some(Wait::Boundary(3));
            }
            Terminal::End if advance_pressed => {
                play(SFX_DECIDE);
                return Update::Closed;
            }
            Terminal::Event => return Update::Event,
            Terminal::Persistent => return Update::Persistent,
            Terminal::Choice { .. } => {
                let Some((stick_y, input)) = choice else { return Update::Active; };
                if input.select(&mut self.choice_index, stick_y, self.message.choices() - 1) { play(0x4809); }
                if advance_pressed {
                    play(SFX_MESSAGE_PASS);
                    return Update::Choice(self.choice_index);
                }
            }
            _ => {}
        }
        Update::Active
    }
}

/// A textbox owns the entire tick, including the edge that closes it.
pub fn gameplay_input_allowed(was_open: bool, is_open: bool) -> bool {
    !was_open && !is_open
}


#[cfg(test)]
#[test]
fn choice_sound_requires_a_move_and_a_rearmed_stick() {
    for last in [1, 2] {
        let mut input = ChoiceInput::new();
        let mut i = 0;
        assert!(!input.select(&mut i, 30, last));
        assert!(!input.select(&mut i, -30, last));
        for n in 1..=last {
            assert!(!input.select(&mut i, 0, last));
            assert!(input.select(&mut i, -30, last));
            assert!(!input.select(&mut i, -80, last));
            assert_eq!(i, n);
        }
        assert!(!input.select(&mut i, 0, last));
        assert!(!input.select(&mut i, -30, last));
        assert!(!input.select(&mut i, 0, last));
        assert!(input.select(&mut i, 30, last));
        assert_eq!(i, last - 1);
    }
}
