//! The Kokiri shelf's models and the shop's messages (`shop_goods.rs` has the slots and rules).
//!
//! The Deku Shield (slot 0) keeps its own model (`CHUNK_DEKU_SHIELD`). The other seven draw from one bundle chunk (`CHUNK_SHOP_GOODS`, 242), and
//! every message the keeper and the shelf open is in the shop's text pack (`CHUNK_SHOP_TEXTS`, 243); the shop room load reads both into its
//! arena, so none of them costs resident RAM. [`GOODS`] and [`reward`] are resident (the actor upload and the
//! get-item draw read them); everything else runs in the shop image.
use crate::{prm::Prm, shop_goods::{Model, Rule, MODELS, SLOTS}};

/// The actor-model texture set each bundle model's textures go into in the shop (`vram::ACTOR_MODEL_*`): sets the shop has no
/// other use for. A fanfare's get-item draw reads the same set ([`reward`]). Both arrow bundles are object_gi_arrow's DLs over
/// the same seven textures ([`load`] checks it), so they share the one set with room for seven (the room kit's, which the shop has
/// no use for).
pub const SETS: [usize; MODELS] = [
    crate::vram::ACTOR_MODEL_NUT_GET,
    crate::vram::ACTOR_MODEL_DEKU_STICK_GET,
    crate::vram::ACTOR_MODEL_GOSSIP,
    crate::vram::ACTOR_MODEL_REWARD,
    crate::vram::ACTOR_MODEL_REWARD,
    crate::vram::ACTOR_MODEL_HEART_DROP,
];

// ── Models ────────────────────────────────────────────────────────────────────

/// The bundle's models for the shop visit ([`load`] fills them from the arena; they are read only while the shop is the scene).
pub static mut GOODS: [Option<Prm<'static>>; MODELS] = [None, None, None, None, None, None];

/// Parse the goods bundle the shop's room load read. Every model fits its texture set; `None` on any mismatch.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub fn load(bytes: &'static [u8]) -> Option<()> {
    let mut parts = [None; crate::chunk_bundle::MAX_PARTS];
    if crate::chunk_bundle::parts(bytes, &mut parts)? != MODELS {
        return None;
    }
    let mut models: [Option<Prm<'static>>; MODELS] = [const { None }; MODELS];
    for ((model, part), set) in models.iter_mut().zip(parts).zip(SETS) {
        let prm = Prm::new(part?)?;
        if prm.num_textures == 0 || usize::from(prm.num_textures) > crate::vram::actor_model_slots(set).len() {
            return None;
        }
        *model = Some(prm);
    }
    // The texture section (from the header's offset to the end) of the two arrow models is one and the same.
    let textures = |model: &Option<Prm<'static>>| model.as_ref().and_then(|prm| {
        let bytes = prm.bytes();
        bytes.get(u32::from_le_bytes(bytes.get(16..20)?.try_into().ok()?) as usize..)
    });
    if textures(&models[Model::ArrowsSmall as usize])? != textures(&models[Model::ArrowsMedium as usize])? {
        return None;
    }
    // SAFETY: single-threaded; the shop load runs before any reader of this visit.
    unsafe { GOODS = models; }
    Some(())
}

/// A model's view: the shield's own, else the bundle's.
#[inline(always)]
fn view<'a, 'b>(model: Model, shield: Option<&'a Prm<'b>>) -> Option<&'a Prm<'b>> {
    match model {
        Model::Shield => shield,
        // SAFETY: single-threaded reads of the visit's views.
        model => unsafe { (*core::ptr::addr_of!(GOODS))[model as usize].as_ref() },
    }
}

/// The model of shelf slot `slot`.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn model<'a, 'b>(slot: usize, shield: Option<&'a Prm<'b>>) -> Option<&'a Prm<'b>> {
    view(SLOTS[slot].model, shield)
}

/// The texture set of shelf slot `slot`'s model.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn set_of(slot: usize) -> usize {
    match SLOTS[slot].model {
        Model::Shield => crate::vram::ACTOR_MODEL_KOKIRI_SWORD_GET,
        model => SETS[model as usize],
    }
}

/// The fanfare of slot `slot` can present: its model is loaded with every texture placed, and its get-item text is cooked.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn offer_ready(slot: usize, shield: Option<&Prm<'_>>) -> bool {
    model(slot, shield).map_or(false, |model| crate::shield_message(SLOTS[slot].get_text).is_some()
        && crate::vram::actor_model_slots(set_of(slot)).iter().take(usize::from(model.num_textures)).all(|slot| slot.valid))
}

/// The model of the get-item being presented in the shop (`Player_DrawGetItem`) and its texture set.
#[inline(never)]
pub fn reward<'a>(shield: Option<&'a Prm<'static>>, flow: &crate::save::item_get::ItemGet) -> (Option<&'a Prm<'static>>, usize) {
    match crate::shop_goods::presented(flow.original_get_id()) {
        Model::Shield => (shield, crate::vram::ACTOR_MODEL_KOKIRI_SWORD_GET),
        model => (view(model, shield), SETS[model as usize]),
    }
}

// ── Texts ─────────────────────────────────────────────────────────────────────

/// The shop's text pack (`make pack-assets`, `chunk-cp --text-pack`; layout in `text_index.rs`): the keeper's and the shelf's
/// messages, the girl's lines and Navi's hints, cooked from the ROM. The shop kit reads it (`gameplay_objects::Models::load`, which
/// sets this and the kit's `texts`), so a Dialogue's view of one lasts until the shop is left.
pub static mut TEXT_PACK: Option<&'static [u8]> = None;

/// Message `id` from the shop's pack (`None` before the shop's room load, or when the pack lacks it).
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub fn text(id: u16) -> Option<crate::message::Message<'static>> {
    // SAFETY: single-threaded read.
    crate::message::Message::new(crate::text_index::find(unsafe { TEXT_PACK }?, id)?)
}

/// Every goods message (each slot's description, prompt and fanfare text, and the thanks) is in the pack with its shape.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub fn texts_ready() -> bool {
    crate::shield_message(crate::shop_goods::THANKS).is_some() && SLOTS.iter().all(|goods|
        [goods.description, goods.prompt].iter().all(|id| crate::shield_message(*id).is_some())
        // The arrows and the heart never buy with a fanfare, so their get-item texts are not in the pack.
        && (matches!(goods.rule, Rule::Arrows | Rule::RecoveryHeart) || crate::shield_message(goods.get_text).is_some()))
}

/// The textbox shape each goods message must have: a description, the thanks and the refusals wait (persistent), a prompt is a
/// choice, a get-item text plays through.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[optimize(size)]
pub fn supported(id: u16, message: &crate::message::Message<'_>) -> bool {
    use crate::message::Terminal;
    if SLOTS.iter().any(|goods| goods.prompt == id) {
        matches!(message.terminal, Terminal::Choice { .. })
    } else if SLOTS.iter().any(|goods| goods.get_text == id) {
        message.gameplay_supported()
    } else {
        message.terminal == Terminal::Persistent
    }
}

// ── Shelf presentation state ─────────────────────────────────────────────────

/// The slot the cursor is on (`EnOssan.cursorIndex`, kept for the visit) and each item's turn (`EnGirlA.yRotation`).
pub static mut CURSOR: u8 = 0;
pub static mut TURNS: [i16; 8] = [0; 8];

/// What En_Ossan draws over the screen itself (EnOssan_DrawCursor, EnOssan_DrawStickDirectionPrompts) and the A label it sets. The
/// shop image writes it, the HUD image draws it (`hud::draw_shop`); a conversation's end leaves it all off.
pub struct Overlay {
    /// The stick prompts shown: 1 left, 2 right. `keeper`: the keeper's own, for a tick that looks at no shelf.
    pub prompts: u8,
    pub keeper: u8,
    /// `DO_ACTION_DECIDE` instead of Next, from the keeper's menu on.
    pub decide: bool,
    /// The actor's updates so far, for the colours and the stick's swing.
    pub ticks: u16,
    /// The cursor's centre on the screen.
    pub cursor: Option<(i16, i16)>,
}
pub static mut OVERLAY: Overlay = Overlay { prompts: 0, keeper: 0, decide: false, ticks: 0, cursor: None };

