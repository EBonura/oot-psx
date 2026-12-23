//! Shop behavior boundary. Wallet, equipment and item-get transactions stay in Play.
use crate::{shopkeeper_actor::Keeper, skeleton::Skm, vram};

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_tick_keeper")]
pub fn tick_keeper(keeper: &mut Keeper, model: &Skm<'_>) {
    keeper.update(model);
    vram::mido_swap_texture(model, keeper.eye);
    // EnOssan_StartShopping turns both prompts on and the A label to Decide; a shelf's own come with its draw (`shop_play::draw_shelf`).
    use crate::shopkeeper::State;
    let state = keeper.conversation.state;
    // SAFETY: single-threaded; the HUD reads it after the tick.
    unsafe {
        let overlay = &mut *core::ptr::addr_of_mut!(crate::shop_assets::OVERLAY);
        overlay.ticks = if overlay.ticks >= 439 { 0 } else { overlay.ticks + 1 };
        overlay.keeper = if state == State::Menu { 3 } else { 0 };
        overlay.decide = matches!(state, State::Menu | State::Talk);
    }
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_resources_supported")]
pub fn resources_supported(model: &Skm<'_>) -> bool {
    crate::shopkeeper_actor::resources_supported(model)
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_create_keeper")]
pub fn create_keeper(placements: &crate::actors::Oact<'_>) -> Option<Keeper> {
    Keeper::from_oact(placements, crate::vbl::count())
}
/// The model check and original actor construction run in one shop lease.
/// Keeper/Conversation contain owned numeric state only, never model views.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_create_keeper_checked")]
pub fn create_keeper_checked(placements: &crate::actors::Oact<'_>, model: &Skm<'_>) -> Option<Keeper> {
    if !resources_supported(model) { return None; }
    create_keeper(placements)
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_offer_keeper")]
pub fn offer_keeper(keeper: &Keeper, player: &mut crate::player::Player) { keeper.offer(player); }
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_begin_keeper_talk")]
pub fn begin_keeper_talk(keeper: &mut Keeper) -> u16 { keeper.conversation.begin() }
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_resume_keeper_menu")]
pub fn resume_keeper_menu(keeper: &mut Keeper) -> u16 { keeper.conversation.resume_menu() }
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_continue_shopping")]
pub fn continue_shopping(keeper: &mut Keeper) { keeper.conversation.continue_shopping_prompt(); }
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
pub fn end_shopping(keeper: &mut Keeper) { keeper.conversation.end_shopping(); }
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_update_keeper_dialogue")]
pub fn update_keeper_dialogue(keeper: &mut Keeper, dialogue: &mut crate::message::Dialogue<'_>,
    advance: bool, cancel: bool, stick_y: i32, choice: &mut crate::message::ChoiceInput)
    -> crate::shopkeeper::Result {
    keeper.conversation.update(dialogue, advance, cancel, stick_y, choice)
}
