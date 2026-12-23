//! Original Kokiri shelf transactions (EnOssan browse/select states, EnGirlA buy rules in `shop_goods.rs`). Presentation is
//! player-owned; a fanfare purchase charges only after its reward textbox reaches DONE and advances.
use crate::save::{item_get, SaveContext};
use crate::shop_goods::{can_buy, CanBuy, SLOTS};

pub const NEED_RUPEES: u16 = 0x0085;
pub const CANT_GET_NOW: u16 = 0x0086;
pub const CONTINUE_SHOPPING: u16 = 0x006b;
const MESSAGE_PASS: u16 = 0x4818;
const DECIDE: u16 = 0x4808;

/// EnOssan_UpdateJoystickInputState, separate from Message's choice latch.
/// Shop navigation uses strict >30; message choice uses inclusive >=30.
pub struct ShelfInput {
    pub accumulated_x: i16,
    pub moved_horizontal: bool,
    pub accumulated_y: i16,
}

/// One axis of EnOssan_UpdateJoystickInputState: returns whether this tick starts or reverses a push.
#[inline(always)]
fn accumulate(accumulated: &mut i16, stick: i16) -> bool {
    if *accumulated == 0 {
        if stick > 30 || stick < -30 {
            *accumulated = stick;
            return true;
        }
    } else if (-30..=30).contains(&stick) {
        *accumulated = 0;
    } else if i32::from(*accumulated) * i32::from(stick) < 0 {
        *accumulated = stick;
        return true;
    } else {
        *accumulated = (*accumulated + stick).clamp(-2000, 2000);
    }
    false
}

impl ShelfInput {
    pub const fn new() -> Self {
        Self { accumulated_x: 0, moved_horizontal: false, accumulated_y: 0 }
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn update(&mut self, stick_x: i32, stick_y: i32) {
        self.moved_horizontal = accumulate(&mut self.accumulated_x, stick_x.clamp(-128, 127) as i16);
        accumulate(&mut self.accumulated_y, stick_y.clamp(-128, 127) as i16);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfState {
    /// EnOssan_State_LookToRightShelf / LookToLeftShelf.
    LookShelf,
    Browse,
    Selected,
    /// OSSAN_STATE_CANT_GET_ITEM.
    Rejected,
    /// OSSAN_STATE_QUICK_BUY: the item was given; the thanks waits for A.
    QuickBuy,
    LookFront,
    Offering,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfEvent {
    Active,
    Continue(u16),
    ReturnToKeeper,
    /// EnOssan_TestEndInteraction: B on a shelf ends the conversation.
    End,
    /// CANBUY_RESULT_SUCCESS_FANFARE: the caller offers the slot's get-item.
    Offer,
    /// CANBUY_RESULT_SUCCESS: the caller gives the item (`shop_goods::quick_buy`) and opens the thanks.
    QuickBuy,
}

/// EnOssan_SetCursorIndexFromNeutral: the first slot of a shelf (`base` 0 right, 4 left) on the cursor's board, else the other.
#[inline(always)]
const fn neutral(cursor: u8, base: u8) -> u8 {
    // Every Kokiri slot is stocked, so the scan's first candidate always holds an item.
    base + (cursor & 1)
}

/// The native shelf browse: the eight `sShopkeeperStores[OSSAN_TYPE_KOKIRI]` slots, the camera turn to a shelf and back, the
/// cursor (EnOssan_CursorRight / CursorLeft / CursorUpDown) and the selected item's take/return animation.
pub struct Shelf {
    pub state: ShelfState,
    pub camera_degrees_q12: i32,
    /// `cursorIndex`: the slot the cursor is on.
    pub cursor: u8,
    tween_percent: i32,
    delay: u8,
}

impl Shelf {
    /// FacingShopkeeper's stick push: `left` turns to the left shelf (slots 4..7), else the right (0..3); `cursor` is where the
    /// cursor last was this visit.
    pub const fn open(left: bool, cursor: u8) -> Self {
        Self {
            state: ShelfState::LookShelf,
            camera_degrees_q12: 0,
            cursor: neutral(cursor, if left { 4 } else { 0 }),
            tween_percent: 0,
            delay: 0,
        }
    }

    fn left(&self) -> bool { self.cursor >= 4 }

    /// EnOssan_PositionSelectedItem: shelves actor (0,0,-20) + the slot's offset, toward sSelectedItemPosition by the tween.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn position_q8(&self, slot: usize) -> [i32; 3] {
        let offset = SLOTS[slot].offset;
        let shelf = [i32::from(offset[0]), i32::from(offset[1]), i32::from(offset[2]) - 20];
        let selected = [if slot < 4 { 17 } else { -17 }, 58, 10];
        let tween = if slot == usize::from(self.cursor) { self.tween_percent } else { 0 };
        core::array::from_fn(|axis| shelf[axis] * 256
            + (selected[axis] - shelf[axis]) * 256 * tween / 100)
    }

    /// The cursor's item is off the shelf for the thanks of a quick buy (`setOutOfStockFunc` until `updateStockedItemFunc`).
    pub fn hides(&self, slot: usize) -> bool {
        self.state == ShelfState::QuickBuy && slot == usize::from(self.cursor)
    }

    /// `drawCursor`: the item is back on the shelf and the delay after it is over.
    #[inline(always)]
    pub fn shows_cursor(&self) -> bool {
        self.state == ShelfState::Browse && self.tween_percent == 0 && self.delay == 0
    }

    /// The stick prompts (1 left, 2 right): the one back to the keeper while looking at a shelf, none once an item is picked.
    #[inline(always)]
    pub fn prompts(&self) -> u8 {
        if self.shows_cursor() || matches!(self.state, ShelfState::LookShelf | ShelfState::LookFront) {
            if self.left() { 2 } else { 1 }
        } else {
            0
        }
    }

    /// EnOssan_State_BrowseRightShelf / BrowseLeftShelf's cursor step: `None` when the push leaves the shelf for the keeper.
    #[inline(always)]
    fn step(&self, input: &ShelfInput) -> Option<u8> {
        let mut cursor = self.cursor;
        let x = input.accumulated_x;
        let (toward_keeper, away) = if self.left() { (x > 0, x < 0) } else { (x < 0, x > 0) };
        if input.moved_horizontal || x > 500 || x < -500 {
            let base = if self.left() { 4 } else { 0 };
            if toward_keeper {
                // EnOssan_CursorRight: two slots back toward the shelf's inner column.
                if cursor < base + 2 { return None; }
                cursor -= 2;
            } else if away && cursor + 2 < base + 4 {
                // EnOssan_CursorLeft.
                cursor += 2;
            }
        }
        // EnOssan_CursorUpDown follows the held vertical push.
        if input.accumulated_y < 0 { cursor &= 0xFE; } else if input.accumulated_y > 0 { cursor |= 1; }
        Some(cursor)
    }

    /// Ready/choice are read from the real message state before its update.
    /// Input ownership and actual item-parent acceptance remain caller-owned.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn update(
        &mut self,
        ready: bool,
        advance: bool,
        cancel: bool,
        choice: Option<u8>,
        input: &ShelfInput,
        save: &SaveContext,
    ) -> ShelfEvent {
        let description = SLOTS[usize::from(self.cursor)].description;
        match self.state {
            ShelfState::LookShelf | ShelfState::LookFront => {
                let target = match self.state {
                    ShelfState::LookFront => 0,
                    _ if self.left() => 30 * 4096,
                    _ => -30 * 4096,
                };
                self.camera_degrees_q12 += ((target - self.camera_degrees_q12) / 2)
                    .clamp(-10 * 4096, 10 * 4096);
                if (target - self.camera_degrees_q12).abs() < 2048 {
                    self.camera_degrees_q12 = target;
                    if self.state == ShelfState::LookFront {
                        return ShelfEvent::ReturnToKeeper;
                    }
                    self.state = ShelfState::Browse;
                    return ShelfEvent::Continue(description);
                }
            }
            ShelfState::Browse => {
                if self.tween_percent != 0 {
                    self.tween_percent = (self.tween_percent - 15).max(0);
                    if self.tween_percent <= 15 { self.tween_percent = 0; }
                    if self.tween_percent != 0 {
                        self.delay = 3;
                        return ShelfEvent::Active;
                    }
                }
                if self.delay != 0 {
                    self.delay -= 1;
                    return ShelfEvent::Active;
                }
                if ready {
                    if cancel {
                        return ShelfEvent::End;
                    } else if advance {
                        // EnOssan_HasPlayerSelectedItem calls Message_ShouldAdvance first.
                        crate::sfx::play_id(MESSAGE_PASS);
                        crate::sfx::play_id(DECIDE);
                        self.state = ShelfState::Selected;
                        return ShelfEvent::Continue(SLOTS[usize::from(self.cursor)].prompt);
                    } else {
                        // EnOssan: one cue on an actual shelf move or a turn
                        // back toward the keeper. Pushing the outer edge is silent.
                        let next = self.step(input);
                        if next != Some(self.cursor) {
                            crate::sfx::play_id(0x4809);
                            if let Some(cursor) = next {
                                self.cursor = cursor;
                                return ShelfEvent::Continue(SLOTS[usize::from(cursor)].description);
                            }
                            self.state = ShelfState::LookFront;
                        }
                    }
                }
            }
            ShelfState::Selected => {
                self.tween_percent = (self.tween_percent + 15).min(100);
                if self.tween_percent >= 85 { self.tween_percent = 100; }
                if self.tween_percent != 100 { return ShelfEvent::Active; }
                if ready {
                    // TestCancelOption consumes B before Message_ShouldAdvance.
                    if advance && !cancel { crate::sfx::play_id(MESSAGE_PASS); }
                    if cancel || (advance && choice == Some(1)) {
                        self.state = ShelfState::Browse;
                        return ShelfEvent::Continue(description);
                    }
                    if advance && choice == Some(0) {
                        match can_buy(usize::from(self.cursor), save) {
                            CanBuy::Fanfare => {
                                self.state = ShelfState::Offering;
                                return ShelfEvent::Offer;
                            }
                            CanBuy::Success => {
                                // shopItemSelectedTween = 0 and the item leaves the shelf until the thanks is read.
                                self.tween_percent = 0;
                                self.state = ShelfState::QuickBuy;
                                return ShelfEvent::QuickBuy;
                            }
                            result => {
                                crate::sfx::play_id(crate::held_items::SFX_ERROR);
                                self.state = ShelfState::Rejected;
                                return ShelfEvent::Continue(if result == CanBuy::NeedRupees {
                                    NEED_RUPEES
                                } else { CANT_GET_NOW });
                            }
                        }
                    }
                }
            }
            ShelfState::Rejected | ShelfState::QuickBuy if ready && advance => {
                crate::sfx::play_id(MESSAGE_PASS);
                self.state = ShelfState::Browse;
                return ShelfEvent::Continue(description);
            }
            ShelfState::Rejected | ShelfState::QuickBuy | ShelfState::Offering => {}
        }
        ShelfEvent::Active
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Offering,
    Parented,
    Awarded,
    Paid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Busy,
    Rejected(CanBuy),
    ResourcesUnavailable,
    WrongOwner,
    WrongPhase,
    FundsChanged,
    Item(item_get::Error),
}

pub struct Purchase {
    pub phase: Phase,
    owner: Option<u32>,
    /// The shelf slot being bought (its `getItemId` and `basePrice`).
    slot: u8,
}

impl Purchase {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Idle,
            owner: None,
            slot: 0,
        }
    }

    /// Called after native Yes and the completed shelf take animation. The
    /// callback must validate the real model, clip, textbox and atlas slots.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn offer(
        &mut self,
        owner: u32,
        slot: u8,
        save: &SaveContext,
        ready: impl FnOnce(item_get::Contract) -> bool,
    ) -> Result<(), Error> {
        if self.phase != Phase::Idle {
            return Err(Error::Busy);
        }
        let goods = &SLOTS[usize::from(slot)];
        let result = can_buy(usize::from(slot), save);
        if result != CanBuy::Fanfare {
            return Err(Error::Rejected(result));
        }
        let contract = item_get::resolve(i16::from(goods.get_id), save).map_err(Error::Item)?;
        if contract.source != item_get::OfferSource::Actor
            || contract.presentation != item_get::Presentation::Textbox
            || contract.text_id != goods.get_text
            || !ready(contract)
        {
            return Err(Error::ResourcesUnavailable);
        }
        self.owner = Some(owner);
        self.slot = slot;
        self.phase = Phase::Offering;
        Ok(())
    }

    /// Actual player acceptance parents the shop actor; an emitted offer alone
    /// cannot award equipment or debit money.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn accept_by_player(
        &mut self,
        owner: u32,
        flow: &mut item_get::ItemGet,
        save: &SaveContext,
    ) -> Result<item_get::Contract, Error> {
        self.check_owner(owner)?;
        if self.phase != Phase::Offering {
            return Err(Error::WrongPhase);
        }
        let contract = flow.accept(owner, i16::from(SLOTS[usize::from(self.slot)].get_id), save).map_err(Error::Item)?;
        self.phase = Phase::Parented;
        Ok(contract)
    }

    /// Player func_8084DFF4 starts the reward textbox and gives its item after
    /// the native get-item animation. The caller supplies that exact event.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn award_at_textbox_start(
        &mut self,
        owner: u32,
        flow: &mut item_get::ItemGet,
        save: &mut SaveContext,
    ) -> Result<(), Error> {
        self.check_owner(owner)?;
        if self.phase != Phase::Parented || flow.owner() != Some(owner) {
            return Err(Error::WrongPhase);
        }
        flow.award(save, None).map_err(Error::Item)?;
        self.phase = Phase::Awarded;
        Ok(())
    }

    /// EnOssan_State_ItemPurchased calls the price event only at reward DONE
    /// plus fresh advance, then continues textbox006b. Input stays owned.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn finish_reward_and_charge(
        &mut self,
        owner: u32,
        flow: &mut item_get::ItemGet,
        save: &mut SaveContext,
    ) -> Result<u16, Error> {
        self.check_owner(owner)?;
        if self.phase != Phase::Awarded || flow.owner() != Some(owner) {
            return Err(Error::WrongPhase);
        }
        let price = SLOTS[usize::from(self.slot)].price;
        if save.rupees() < price {
            return Err(Error::FundsChanged);
        }
        // Wallet-changing gameplay is excluded while this owner presents (EnGirlA_BuyEvent_ShieldDiscount).
        assert!(save.queue_rupee_spend_checked(price));
        self.phase = Phase::Paid;
        Ok(CONTINUE_SHOPPING)
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn may_leave_shop(&self) -> bool {
        matches!(self.phase, Phase::Idle | Phase::Paid)
    }

    /// Player clears the positive get-item owner only when the message
    /// actually closes, not when the shop continues its paid prompt.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn close_paid(&mut self, flow: &mut item_get::ItemGet) -> Result<(), Error> {
        if self.phase != Phase::Paid {
            return Err(Error::WrongPhase);
        }
        if flow.owner() != self.owner { return Err(Error::WrongOwner); }
        flow.finish().map_err(Error::Item)?;
        self.phase = Phase::Idle;
        self.owner = None;
        Ok(())
    }

    /// Teardown can retract an offer or cancel an unawarded acceptance. Once
    /// awarded, the original player/shop ownership must finish before exit.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
    pub fn cancel_unawarded(&mut self, flow: &mut item_get::ItemGet) -> bool {
        match self.phase {
            Phase::Offering => {}
            Phase::Parented => {
                if !flow.cancel_unawarded(self.owner.unwrap()) {
                    return false;
                }
            }
            _ => return false,
        }
        self.phase = Phase::Idle;
        self.owner = None;
        true
    }

    fn check_owner(&self, owner: u32) -> Result<(), Error> {
        if self.owner == Some(owner) {
            Ok(())
        } else {
            Err(Error::WrongOwner)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIELD: u8 = 0;
    const DESCRIPTION: u16 = 0x009f;
    const CONFIRMATION: u16 = 0x0089;

    fn neutral_input() -> ShelfInput { ShelfInput::new() }

    #[test]
    fn shop_stick_has_its_native_threshold_repeat_and_direction_edges() {
        let mut input = ShelfInput::new();
        input.update(30, 0);
        assert_eq!(input.accumulated_x, 0);
        assert!(!input.moved_horizontal);
        input.update(31, 0);
        assert!(input.moved_horizontal);
        input.update(31, 0);
        assert_eq!(input.accumulated_x, 62);
        assert!(!input.moved_horizontal);
        for _ in 0..1000 { input.update(127, 0); }
        assert_eq!(input.accumulated_x, 2000);
        input.update(-31, 0);
        assert_eq!(input.accumulated_x, -31);
        assert!(input.moved_horizontal);
        input.update(-30, 0);
        assert_eq!(input.accumulated_x, 0);
        input.update(-31, 0);
        assert!(input.moved_horizontal);
        input.update(0, 40);
        assert_eq!(input.accumulated_y, 40);
    }

    fn browse(shelf: &mut Shelf, save: &SaveContext) -> ShelfEvent {
        let input = neutral_input();
        loop {
            let event = shelf.update(false, false, false, None, &input, save);
            if event != ShelfEvent::Active { return event; }
        }
    }

    #[test]
    fn shelf_waits_for_the_item_then_plays_the_refusal_once_and_cancels_silently() {
        let input = neutral_input();
        for (left, refusal) in [(false, NEED_RUPEES), (true, CANT_GET_NOW)] {
            let save = SaveContext::new_game();
            let mut shelf = Shelf::open(left, 0);
            browse(&mut shelf, &save);
            let _ = crate::sfx::take_requests();
            let mut press = |cancel| shelf.update(true, true, cancel, Some(0), &input, &save);
            press(false);
            assert_eq!(crate::sfx::take_requests(), vec![0x4818, 0x4808]);
            for _ in 0..5 { assert_eq!(press(false), ShelfEvent::Active); }
            assert!(crate::sfx::take_requests().is_empty());
            assert_eq!(press(false), ShelfEvent::Continue(refusal));
            assert_eq!(crate::sfx::take_requests(), vec![0x4818, 0x4806]);
            press(false);
            assert_eq!(crate::sfx::take_requests(), vec![0x4818]);
            for _ in 0..40 { shelf.update(true, false, false, None, &input, &save); }
            shelf.update(true, true, false, None, &input, &save);
            assert_eq!(shelf.state, ShelfState::Selected);
            let _ = crate::sfx::take_requests();
            for _ in 0..6 { shelf.update(true, true, true, Some(0), &input, &save); }
            assert_eq!(shelf.state, ShelfState::Browse);
            assert!(crate::sfx::take_requests().is_empty());
        }
    }

    #[test]
    fn original_shelf_take_finishes_before_choice_and_poor_wallet_returns_description() {
        let save = SaveContext::new_game();
        let input = neutral_input();
        let mut shelf = Shelf::open(false, 0);
        assert_eq!(shelf.position_q8(0), [50 * 256, 52 * 256, -40 * 256]);
        assert_eq!(browse(&mut shelf, &save), ShelfEvent::Continue(DESCRIPTION));
        assert_eq!(shelf.camera_degrees_q12, -30 * 4096);
        assert_eq!(shelf.update(true, true, false, None, &input, &save),
            ShelfEvent::Continue(CONFIRMATION));
        // A ready choice cannot buy during native TakeItemOffShelf.
        for _ in 0..5 {
            assert_eq!(shelf.update(true, true, false, Some(0), &input, &save),
                ShelfEvent::Active);
        }
        assert_eq!(shelf.update(true, true, false, Some(0), &input, &save),
            ShelfEvent::Continue(NEED_RUPEES));
        assert_eq!(shelf.position_q8(0), [17 * 256, 58 * 256, 10 * 256]);
        assert_eq!(save.inventory.owned_equipment & 0x10, 0);
        assert_eq!(save.rupees(), 0);
        assert_eq!(shelf.update(true, true, false, None, &input, &save),
            ShelfEvent::Continue(DESCRIPTION));
        for _ in 0..6 { shelf.update(true, false, false, None, &input, &save); }
        assert_eq!(shelf.position_q8(0), [50 * 256, 52 * 256, -40 * 256]);
        for _ in 0..2 { shelf.update(true, false, false, None, &input, &save); }
        assert_eq!(shelf.update(true, true, false, None, &input, &save),
            ShelfEvent::Continue(CONFIRMATION));
    }

    #[test]
    fn cursor_walks_both_shelves_as_enossan() {
        let save = SaveContext::new_game();
        let mut input = ShelfInput::new();
        // Right shelf: up takes the upper board (Deku Nuts 5), away from the keeper the outer column, back past the inner one the keeper.
        let mut shelf = Shelf::open(false, 0);
        browse(&mut shelf, &save);
        input.update(0, 60);
        assert_eq!(shelf.update(true, false, false, None, &input, &save), ShelfEvent::Continue(0x00B2));
        input.update(0, 0);
        input.update(60, 0);
        assert_eq!(shelf.update(true, false, false, None, &input, &save), ShelfEvent::Continue(0x00A1));
        input.update(0, 0);
        input.update(0, -60);
        assert_eq!(shelf.update(true, false, false, None, &input, &save), ShelfEvent::Continue(0x00A2));
        input.update(0, 0);
        input.update(-60, 0);
        assert_eq!(shelf.update(true, false, false, None, &input, &save), ShelfEvent::Continue(DESCRIPTION));
        input.update(0, 0);
        input.update(-60, 0);
        assert_eq!(shelf.update(true, false, false, None, &input, &save), ShelfEvent::Active);
        assert_eq!(shelf.state, ShelfState::LookFront);
        assert_eq!(browse(&mut shelf, &save), ShelfEvent::ReturnToKeeper);
        // Left shelf from the lower board: the seeds, then the outer column (30 arrows).
        let mut shelf = Shelf::open(true, shelf.cursor);
        assert_eq!(shelf.cursor, 4);
        input.update(0, 0);
        assert_eq!(browse(&mut shelf, &save), ShelfEvent::Continue(0x00DF));
        assert_eq!(shelf.camera_degrees_q12, 30 * 4096);
        input.update(-60, 0);
        assert_eq!(shelf.update(true, false, false, None, &input, &save), ShelfEvent::Continue(0x00C1));
        assert_eq!(shelf.position_q8(6)[0], -80 * 256);
    }

    #[test]
    fn owned_goods_buy_at_once_and_missing_bag_refuses() {
        let mut save = SaveContext::new_game();
        save.fill_wallet(99);
        let input = neutral_input();
        // The seeds without a bag: CANT_GET_NOW.
        let mut shelf = Shelf::open(true, 0);
        browse(&mut shelf, &save);
        shelf.update(true, true, false, None, &input, &save);
        while shelf.update(true, true, false, Some(0), &input, &save) == ShelfEvent::Active {}
        assert_eq!(shelf.state, ShelfState::Rejected);
        // A stick already in the bag: CANBUY_RESULT_SUCCESS, no fanfare; the item hides for the thanks.
        crate::save::inventory::give(&mut save, crate::save::inventory::Item::DekuStick, None).unwrap();
        let mut shelf = Shelf::open(false, 0);
        browse(&mut shelf, &save);
        shelf.cursor = 3;
        shelf.update(true, true, false, None, &input, &save);
        let mut event = ShelfEvent::Active;
        while event == ShelfEvent::Active { event = shelf.update(true, true, false, Some(0), &input, &save); }
        assert_eq!(event, ShelfEvent::QuickBuy);
        assert!(shelf.hides(3) && !shelf.hides(1));
        assert!(shop_goods_quick_buy(&mut save));
        assert_eq!(shelf.update(true, true, false, None, &input, &save), ShelfEvent::Continue(0x00A1));
        assert!(!shelf.hides(3));
    }

    #[test]
    fn cursor_and_prompts_follow_the_shelf_states() {
        let save = SaveContext::new_game();
        for (left, back) in [(false, 1), (true, 2)] {
            let mut shelf = Shelf::open(left, 0);
            assert!(!shelf.shows_cursor());
            assert_eq!(shelf.prompts(), back);
            browse(&mut shelf, &save);
            assert!(shelf.shows_cursor());
            assert_eq!(shelf.prompts(), back);
            shelf.update(true, true, false, None, &neutral_input(), &save);
            assert!(!shelf.shows_cursor());
            assert_eq!(shelf.prompts(), 0);
            // "Don't buy": both come back once the item is on the shelf again and the 3 updates after it are over.
            let mut updates = 0;
            while shelf.state == ShelfState::Selected { shelf.update(true, true, false, Some(1), &neutral_input(), &save); }
            while !shelf.shows_cursor() { shelf.update(false, false, false, None, &neutral_input(), &save); updates += 1; }
            assert!(updates > 3);
            assert_eq!(shelf.prompts(), back);
        }
    }

    fn shop_goods_quick_buy(save: &mut SaveContext) -> bool { crate::shop_goods::quick_buy(3, save) }

    #[test]
    fn native_shield_ownership_rejects_before_wallet_and_resources() {
        let mut save = SaveContext::new_game();
        assert_eq!(can_buy(0, &save), CanBuy::NeedRupees);
        save.give_item(0x3e, None).unwrap();
        assert_eq!(can_buy(0, &save), CanBuy::CantGetNow);
        let mut purchase = Purchase::new();
        assert_eq!(
            purchase.offer(1, SHIELD, &save, |_| panic!("rejected item must not load")),
            Err(Error::Rejected(CanBuy::CantGetNow))
        );
        assert_eq!(purchase.phase, Phase::Idle);
        assert_eq!(save.rupees(), 0);
    }

    #[test]
    fn real_reward_flow_awards_before_price_event_and_never_twice() {
        let mut save = SaveContext::new_game();
        save.fill_wallet(45);
        let mut purchase = Purchase::new();
        let mut flow = item_get::ItemGet::new();
        assert_eq!(
            purchase.offer(7, SHIELD, &save, |_| false),
            Err(Error::ResourcesUnavailable)
        );
        assert_eq!(save.inventory.owned_equipment & 0x10, 0);
        assert_eq!(save.rupees(), 45);
        purchase.offer(7, SHIELD, &save, |_| true).unwrap();
        assert_eq!(flow.owner(), None);
        purchase.accept_by_player(7, &mut flow, &save).unwrap();
        assert_eq!(
            purchase.award_at_textbox_start(8, &mut flow, &mut save),
            Err(Error::WrongOwner)
        );
        assert_eq!(save.inventory.owned_equipment & 0x10, 0);
        purchase
            .award_at_textbox_start(7, &mut flow, &mut save)
            .unwrap();
        assert_ne!(save.inventory.owned_equipment & 0x10, 0);
        assert_eq!(save.equipment.current & 0x00f0, 0);
        assert_eq!(save.rupees(), 45);
        assert!(!purchase.may_leave_shop());
        assert!(!purchase.cancel_unawarded(&mut flow));
        assert_eq!(
            purchase.finish_reward_and_charge(7, &mut flow, &mut save),
            Ok(CONTINUE_SHOPPING)
        );
        assert_eq!(save.rupees(), 45);
        assert_eq!(flow.owner(), Some(7));
        // Stored balance has not drained yet, but original ownership is checked
        // first and prevents another shield transaction in that interval.
        assert_eq!(can_buy(0, &save), CanBuy::CantGetNow);
        assert_eq!(
            purchase.finish_reward_and_charge(7, &mut flow, &mut save),
            Err(Error::WrongPhase)
        );
        save.update_rupees();
        assert_eq!(save.rupees(), 44);
        for _ in 0..39 {
            save.update_rupees();
        }
        assert_eq!(save.rupees(), 5);
        for _ in 0..100 {
            save.update_rupees();
        }
        assert_eq!(save.rupees(), 5);
        purchase.close_paid(&mut flow).unwrap();
        assert_eq!(flow.owner(), None);
        assert_eq!(
            purchase.offer(7, SHIELD, &save, |_| true),
            Err(Error::Rejected(CanBuy::CantGetNow))
        );
    }

    #[test]
    fn first_nuts_and_stick_are_fanfares_that_charge_their_price() {
        for (slot, price, ammo_slot, ammo) in [(1u8, 15u16, 1usize, 5i8), (2, 30, 1, 10), (3, 10, 0, 1)] {
            let mut save = SaveContext::new_game();
            save.fill_wallet(99);
            let mut purchase = Purchase::new();
            let mut flow = item_get::ItemGet::new();
            purchase.offer(9, slot, &save, |contract| contract.text_id == SLOTS[usize::from(slot)].get_text).unwrap();
            purchase.accept_by_player(9, &mut flow, &save).unwrap();
            purchase.award_at_textbox_start(9, &mut flow, &mut save).unwrap();
            assert_eq!(save.inventory.ammo[ammo_slot], ammo, "slot {slot}");
            purchase.finish_reward_and_charge(9, &mut flow, &mut save).unwrap();
            for _ in 0..60 { save.update_rupees(); }
            assert_eq!(save.rupees(), 99 - price, "slot {slot}");
            purchase.close_paid(&mut flow).unwrap();
            // Now owned: the next one is a quick buy.
            assert_eq!(can_buy(usize::from(slot), &save), CanBuy::Success);
        }
    }

    /// EnOssan_HasPlayerSelectedItem tests EnOssan_TestEndInteraction first: B on a shelf ends the conversation. Only the stick
    /// turns back to the keeper.
    #[test]
    fn b_on_a_shelf_ends_the_conversation() {
        let save = SaveContext::new_game();
        for left in [false, true] {
            let mut shelf = Shelf::open(left, 0);
            browse(&mut shelf, &save);
            assert_eq!(shelf.update(true, true, true, None, &neutral_input(), &save), ShelfEvent::End);
            let mut shelf = Shelf::open(left, 0);
            browse(&mut shelf, &save);
            let mut input = neutral_input();
            input.update(if left { 127 } else { -127 }, 0);
            assert_eq!(shelf.update(true, false, false, None, &input, &save), ShelfEvent::Active);
            assert_eq!(shelf.state, ShelfState::LookFront);
        }
    }

    #[test]
    fn unawarded_teardown_cancels_only_its_actual_owner() {
        let mut save = SaveContext::new_game();
        save.fill_wallet(40);
        let mut purchase = Purchase::new();
        let mut flow = item_get::ItemGet::new();
        purchase.offer(7, SHIELD, &save, |_| true).unwrap();
        purchase.accept_by_player(7, &mut flow, &save).unwrap();
        assert!(purchase.cancel_unawarded(&mut flow));
        assert_eq!(save.rupees(), 40);
        assert_eq!(save.inventory.owned_equipment & 0x10, 0);
        assert_eq!(flow.owner(), None);
    }
}
