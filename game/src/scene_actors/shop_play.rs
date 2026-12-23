//! Whole native Kokiri shelf/dialogue transaction; all state stays in Play.
//! Context contains only temporary asset/state loans and no code callbacks.
use psx_math::Wide;
use crate::{player,message,shopkeeper,shop_purchase,shop_assets,shop_goods,vram,room,fixed};
pub struct Input{pub pad:player::Input,pub edges:u16}
pub struct Context<'a>{
 pub gameplay_msg:&'a mut Option<message::Dialogue<'static>>,
 pub keeper_actor:&'a mut Option<crate::shopkeeper_actor::Keeper>,
 pub shop_shelf:&'a mut Option<shop_purchase::Shelf>,
 pub shop_input:&'a mut shop_purchase::ShelfInput,
 pub shop_purchase:&'a mut shop_purchase::Purchase,
 pub choice_input:&'a mut message::ChoiceInput,
 pub item_get_flow:&'a mut crate::save::item_get::ItemGet,
 pub item_get_phase:&'a mut Option<u8>,
 pub item_camera:&'a mut Option<crate::chest_camera::ChestCamera>,
 pub shop_out_of_stock:&'a mut bool,pub shop_closing_ticks:&'a mut u8,
 pub item_get_started:&'a mut bool,
 pub link:&'a mut player::Player,pub save:&'a mut crate::save::SaveContext,
 pub cam:&'a mut crate::followcam::FollowCam,
 pub skm:Option<&'a crate::skeleton::Skm<'static>>,
 pub shop_shield:Option<&'a crate::prm::Prm<'static>>,
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_tick_dialogue")]
pub fn tick_dialogue(context:Context<'_>,input:Input){
 let Context{gameplay_msg,keeper_actor,shop_shelf,shop_input,shop_purchase,
 choice_input,item_get_flow,item_get_phase,item_camera,shop_out_of_stock,
 shop_closing_ticks,item_get_started,link,save,cam,skm,shop_shield}=context;
if let Some(dialogue) = gameplay_msg.as_mut()
    .filter(|_| !matches!(*item_get_phase, Some(3 | 4))) {
    let cancel = input.edges & crate::bind::B != 0;
    // The shop couples confirm to fast-forward while text is printing.
    let advance = crate::bind::message_advance(input.edges & !crate::bind::C_UP)
        || (input.edges & crate::bind::C_UP != 0 && dialogue.revealed() == dialogue.message.total_chars());
    let shop_pad = input.pad;
    shop_input.update(shop_pad.stick_x, shop_pad.stick_y);
    let keeper_menu_ready = keeper_actor.as_ref().map_or(false, |keeper|
        keeper.conversation.state == shopkeeper::State::Menu)
        && dialogue.awaiting_input();
    // EnOssan_State_FacingShopkeeper: a stick push turns to the shelf on that side.
    if shop_shelf.is_none() && keeper_menu_ready && !advance
        && !cancel && shop_input.accumulated_x != 0 {
        crate::sfx::play_id(0x4809);
        *shop_shelf = Some(shop_purchase::Shelf::open(shop_input.accumulated_x < 0, unsafe { shop_assets::CURSOR }));
    }
    let shelf_result = shop_shelf.as_mut()
        .filter(|_| matches!(*item_get_phase, None | Some(7))).map(|shelf| {
        let ready = dialogue.revealed() == dialogue.message.total_chars()
            && matches!(dialogue.message.terminal,
                message::Terminal::Persistent | message::Terminal::Choice { .. });
        // The shelf owns the final button press and its sounds, including
        // cancellation and the delay while the item comes off the shelf.
        dialogue.update_owned(advance && !ready, advance && !cancel,
            shop_pad.stick_y, choice_input);
        let event = shelf.update(ready, advance, cancel, dialogue.choice_index(),
            shop_input, save);
        // SAFETY: single-threaded; the draw reads the cursor this visit.
        unsafe { shop_assets::CURSOR = shelf.cursor; }
        event
    });
    if shop_shelf.as_ref().map_or(false, |shelf|
        matches!(shelf.state, shop_purchase::ShelfState::LookShelf | shop_purchase::ShelfState::LookFront)) {
        shop_input.accumulated_x = 0;
    }
    let was_closing = keeper_actor.as_ref().map_or(false, |keeper|
        keeper.conversation.state == shopkeeper::State::Closing);
    let keeper_result = keeper_actor.as_mut()
        .filter(|keeper| shelf_result.is_none() && keeper.conversation.active()
            && !matches!(*item_get_phase, Some(3 | 4 | 5)))
        .map(|keeper| super::shop::update_keeper_dialogue(keeper,
            dialogue, advance, cancel,
            input.pad.stick_y,
            choice_input,
        ));
    if was_closing && matches!(*item_get_phase, Some(6 | 7)) {
        let _ = shop_purchase.close_paid(item_get_flow);
        *item_get_phase = None;
        link.end_talk();
    }
    let result = if keeper_result.is_some() || shelf_result.is_some() {
        message::Update::Active
    } else {
dialogue.update(advance, advance)
    };
    if result == message::Update::Closed {
        if *item_get_phase == Some(5) {
            if let Some(owner) = item_get_flow.owner() {
                if let Ok(id) = shop_purchase.finish_reward_and_charge(owner,
                    item_get_flow, save) {
                    *gameplay_msg = crate::shield_message(id).map(message::Dialogue::continued);
                    *shop_shelf = None;
                    *item_get_phase = Some(6);
                    if let Some(keeper) = keeper_actor.as_mut() {
                        super::shop::continue_shopping(keeper);
                    }
                }
            }
        } else {
        *gameplay_msg = None;
        if matches!(*item_get_phase,Some(2|9)) && item_get_flow.finish().is_ok() {
            *item_get_phase = None;
            if let Some(camera) = item_camera.take() {
                cam.eye = camera.eye;
                cam.eye_next = camera.eye;
                cam.at = camera.at;
            }
            link.speed_xz = 0;
            link.vel_y = 0;
            link.action = player::Action::Idle;
            if let Some(s) = skm { link.anim.play_loop(s, crate::ANIM_IDLE); }
        } else {
            link.end_talk();
        }
        }
    }
    match keeper_result {
        Some(shopkeeper::Result::Continue(id)) => {
            // EnOssan_State_StartConversation's NA_SE_SY_MESSAGE_PASS, EnOssan_State_FacingShopkeeper's NA_SE_SY_DECIDE.
            let talk = keeper_actor.as_ref().is_some_and(|keeper| keeper.conversation.state == shopkeeper::State::Talk);
            crate::sfx::play_id(if talk { 0x4808 } else { 0x4818 });
            *gameplay_msg = crate::keeper_message(id).map(message::Dialogue::continued);
            if *item_get_phase == Some(6) {
                // EnOssan_State_ContinueShoppingPrompt, Yes: shopping starts again, so the paid purchase ends here (another fanfare
                // item can be offered); the conversation itself goes on.
                let _ = shop_purchase.close_paid(item_get_flow);
                *item_get_phase = Some(7);
                *shop_out_of_stock = false;
                link.shape_yaw = link.shape_yaw.wrapping_add(i16::MIN);
                link.action = player::Action::Talk;
            }
            if gameplay_msg.is_none() { link.end_talk(); }
        }
        Some(shopkeeper::Result::Closed) => {
            *shop_out_of_stock = false;
            if matches!(*item_get_phase, Some(6 | 7)) {
                let _ = shop_purchase.close_paid(item_get_flow);
                *item_get_phase = None;
            }
            *gameplay_msg = None;
            link.end_talk();
        }
        _ => {}
    }
    match shelf_result {
        Some(shop_purchase::ShelfEvent::Continue(id)) => {
            *gameplay_msg = crate::shield_message(id).map(message::Dialogue::continued);
        }
        Some(shop_purchase::ShelfEvent::ReturnToKeeper) => {
            *shop_shelf = None;
            if let Some(keeper) = keeper_actor.as_mut() {
                *gameplay_msg = crate::keeper_message(super::shop::resume_keeper_menu(keeper))
                    .map(message::Dialogue::continued);
            }
        }
        Some(shop_purchase::ShelfEvent::End) => {
            // EnOssan_EndInteraction: the camera faces front and the keeper closes the box.
            *shop_shelf = None;
            if let Some(keeper) = keeper_actor.as_mut() { super::shop::end_shopping(keeper); }
        }
        Some(shop_purchase::ShelfEvent::QuickBuy) => {
            // CANBUY_RESULT_SUCCESS: itemGiveFunc, then EnOssan_SetStateQuickBuyDialog(0x84).
            let slot = shop_shelf.as_ref().map_or(0, |shelf| usize::from(shelf.cursor));
            let bought = shop_goods::quick_buy(slot, save);
            // The heart's Health_ChangeBy plays NA_SE_SY_HP_RECOVER.
            if bought && shop_goods::SLOTS[slot].rule == shop_goods::Rule::RecoveryHeart {
                crate::sfx::play_id(crate::collectible::NA_SE_SY_HP_RECOVER);
            }
            let id = if bought { shop_goods::THANKS } else { shop_purchase::NEED_RUPEES };
            *gameplay_msg = crate::shield_message(id).map(message::Dialogue::continued);
        }
        Some(shop_purchase::ShelfEvent::Offer) => {
            if let Some(keeper) = keeper_actor.as_ref() {
                let owner = 0x8000_0000 | u32::from(0x2du8) << 16
                    | u32::from(keeper.placement);
                let slot = shop_shelf.as_ref().map_or(0, |shelf| shelf.cursor);
                let ready = skm.map_or(false, |model|
                    model.anims().get(crate::ANIM_GET_ITEM_SHORT as usize)
                        .map_or(false, |clip| clip.frame_count == 22))
                    && shop_assets::offer_ready(usize::from(slot), shop_shield);
                if shop_purchase.offer(owner, slot, save, |_| ready).is_ok() {
                    *shop_out_of_stock = true;
                    *shop_closing_ticks = 4;
                    *item_get_phase = Some(3);
                    *item_get_started = true;
                } else {
                    if let Some(shelf) = shop_shelf.as_mut() {
                        shelf.state = shop_purchase::ShelfState::Rejected;
                    }
                    crate::sfx::play_id(crate::held_items::SFX_ERROR);
                    *gameplay_msg = crate::shield_message(shop_purchase::CANT_GET_NOW)
                        .map(message::Dialogue::continued);
                }
            }
        }
        _ => {}
    }
    }
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_tick_presentation")]
pub fn tick_presentation(context:Context<'_>,phase:u8){
 let Context{gameplay_msg,keeper_actor,shop_purchase,item_get_flow,item_get_phase,
 shop_closing_ticks,item_get_started,link,save,skm,..}=context;
if matches!(phase, 3 | 4) && !*item_get_started && *shop_closing_ticks != 0 {
    *shop_closing_ticks -= 1;
    if *shop_closing_ticks == 0 { *gameplay_msg = None; }
}
if phase == 3 && !*item_get_started {
    if let (Some(keeper), Some(model)) = (keeper_actor.as_ref(), skm) {
        let owner = 0x8000_0000 | u32::from(0x2du8) << 16
            | u32::from(keeper.placement);
        let dx = link.pos[0] - keeper.pos[0] * 256;
        let dz = link.pos[2] - keeper.pos[2] * 256;
        let dy = (link.pos[1] - keeper.pos[1] * 256).abs();
        if Wide::mul(dx, dx).mul_add(dz, dz) < Wide::mul(120 * 256, 120 * 256) && dy < 120 * 256 {
            if shop_purchase.accept_by_player(owner, item_get_flow, save).is_ok() {
                link.speed_xz = 0;
                link.vel_y = 0;
                link.anim.play_once_speed(model, crate::ANIM_GET_ITEM_SHORT, crate::ITEM_GET_PLAYER_SPEED);
                *item_get_phase = Some(4);
            }
        }
    }
}
if phase == 4 && !*item_get_started {
    let completed = link.anim.frame == link.anim.end_frame;
    link.anim.update();
    // The shop's room is a picture, so `Player_RequestCameraSetting` is refused (`Play_CamIsNotFixed`): its fixed camera
    // (`Play_SetViewpoint`, VIEWPOINT_LOCKED) keeps the view through the get-item, and Link turns to face it.
    let facing = psx_math::le::read_i16(crate::scene_runtime::SceneId::KokiriShop.bgcam(), 8).wrapping_add(i16::MIN);
    let difference = i32::from(facing.wrapping_sub(link.shape_yaw));
    link.shape_yaw = link.shape_yaw.wrapping_add(difference.clamp(-6000, 6000) as i16);
    if completed {
        if let (Some(owner), Some(text)) = (item_get_flow.owner(), item_get_flow.text_id().and_then(crate::shield_message)) {
            if shop_purchase.award_at_textbox_start(owner, item_get_flow, save).is_ok() {
                *gameplay_msg = Some(message::Dialogue::new(text));
                *item_get_phase = Some(5);
            }
        }
    }
}
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_load_interior")]
pub fn load_interior()->Result<crate::InteriorAssets,crate::loader::LoadError>{crate::load_shop_interior()}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_begin_talk_checked")]
pub fn begin_talk(keeper:&mut crate::shopkeeper_actor::Keeper,input:&mut shop_purchase::ShelfInput)
    ->Option<message::Message<'static>>{
    let message=crate::keeper_message(shopkeeper::HELLO)?;
    super::shop::begin_keeper_talk(keeper);*input=shop_purchase::ShelfInput::new();Some(message)
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_browsing_camera")]
pub fn browsing_camera(degrees:i32)->(psx_gte::math::Mat3I16,[i32;3],u16){crate::shop_browsing_camera(degrees)}

/// The shelves and the eight EnGirlA items: each at its slot (the cursor's item on its take/return tween), turned by
/// `sItemShelfRot` and its own `yRotation`, scale 0.25 with shape.yOffset 24. An item is gone while its get-item presents
/// (`out_of_stock`) or a quick buy's thanks is up.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_draw_shelf")]
pub fn draw_shelf(shelves:Option<&crate::prm::Prm<'_>>,shield:Option<&crate::prm::Prm<'_>>,
    shelf:Option<&shop_purchase::Shelf>,out_of_stock:bool,_rotation:i16,
    camera:&psx_gte::math::Mat3I16,translation:[i32;3]){
if let Some(shelves) = shelves {
    room::render_actor(shelves, vram::actor_model_slots(vram::ACTOR_MODEL_RUPEE_RED),
        camera, translation, [0, 0, -20], 0, fixed::ONE);
}
// SAFETY: single-threaded reads of the visit's shelf state.
let (cursor, turns) = unsafe { (usize::from(shop_assets::CURSOR), *core::ptr::addr_of!(shop_assets::TURNS)) };
let rest = shop_purchase::Shelf::open(false, 0);
// The HUD has drawn this tick already: these show over the next picture, with the scene it shows.
let (prompts, mark) = match shelf {
    Some(shelf) if shelf.shows_cursor() => {
        // EnOssan_UpdateCursorPos: the item's own position (no shape offset) on the screen.
        let at = shelf.position_q8(cursor).map(|value| value >> 8);
        let plane = i32::from(crate::shop_browsing_camera(0).2);
        (shelf.prompts(), crate::project_world_point_inline(camera, translation, plane, at).map(|(x, y, _)| (x, y)))
    }
    Some(shelf) => (shelf.prompts(), None),
    None => (unsafe { shop_assets::OVERLAY.keeper }, None),
};
// SAFETY: single-threaded; the HUD reads them when that picture is shown.
unsafe { (shop_assets::OVERLAY.prompts, shop_assets::OVERLAY.cursor) = (prompts, mark); }
for slot in 0..8 {
    let state = shelf.unwrap_or(&rest);
    if (out_of_stock && slot == cursor) || state.hides(slot) { continue; }
    let Some(model) = shop_assets::model(slot, shield) else { continue };
    let mut position = state.position_q8(slot).map(|value| value >> 8);
    let reflection_position = position; // func_8002EBCC uses actor.world.pos.
    position[1] += 6; // EnGirlA shape.yOffset24 at actor.scale0.25.
    let yaw = shop_goods::shelf_yaw(slot).wrapping_add(turns[slot]);
    let slots = vram::actor_model_slots(shop_assets::set_of(slot));
    if shop_goods::SLOTS[slot].hilite {
        room::render_actor_reflected(model, slots, camera, translation, position, yaw, 1024, reflection_position);
    } else {
        room::render_actor(model, slots, camera, translation, position, yaw, 1024);
    }
}
}

/// EnGirlA_Update2: the selected item turns 0x1F4 a frame, the others ease back (Math_SmoothStepToS(.., 0, 10, 0x7D0, 0)).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_tick_shelf_rotation")]
pub fn tick_shelf_rotation(shelf:Option<&shop_purchase::Shelf>,_rotation:&mut i16){
let selected = shelf.filter(|shelf|
    matches!(shelf.state, shop_purchase::ShelfState::Browse
        | shop_purchase::ShelfState::Selected | shop_purchase::ShelfState::Rejected))
    .map(|shelf| usize::from(shelf.cursor));
// SAFETY: single-threaded; the shop tick owns the turns.
let turns = unsafe { &mut *core::ptr::addr_of_mut!(shop_assets::TURNS) };
for (slot, turn) in turns.iter_mut().enumerate() {
    if selected == Some(slot) {
        *turn = turn.wrapping_add(500);
    } else {
        let difference = i32::from(0i16.wrapping_sub(*turn));
        *turn = turn.wrapping_add((difference / 10).clamp(-2000, 2000) as i16);
    }
}
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_draw_keeper")]
pub fn draw_keeper(keeper:&crate::shopkeeper_actor::Keeper,model:&crate::skeleton::Skm<'_>,
    pose:&mut crate::skeleton::Pose,camera:&psx_gte::math::Mat3I16,translation:[i32;3],
    col:Option<&crate::collision::Col<'_>>,foreground:bool){
    // Native ANIMMODE_LOOP has no interpolation; retain the exact draw point.
    pose.compute(model,0,(keeper.frame_q12/4096)as usize,&crate::skeleton::rot_y16(keeper.yaw));
    if foreground{room::render_skeleton_foreground(model,pose,vram::mido_slots(),camera,translation,keeper.pos);}
    else{room::render_skeleton(model,pose,vram::mido_slots(),camera,translation,keeper.pos);}
    room::fx::queue_circle_shadow_shape(col,keeper.pos,20,255);
    let (at,pulse,inner,outer)=crate::villager::fairy_glow(&keeper.fairy);
    room::fx::clear_fairies();
    room::fx::queue_fairy(at,pulse,inner,outer,u32::from(keeper.fairy.timer));
    room::fx::show_fairies();
}

/// The shop supplies its fixed camera to the shared mode-12 flight. Numeric
/// fairy state returns to Play; the camera bytes remain resident asset data.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[cfg_attr(target_arch="mips",export_name="oot_shop_tick_navi_pivot")]
pub fn tick_navi_pivot(navi:&mut crate::navi::Navi){
    let eye=core::array::from_fn(|axis|{
        let offset=axis*2;
        i32::from(i16::from_le_bytes([crate::KOKIRI_SHOP_BROWSING_CAMERA[offset],
            crate::KOKIRI_SHOP_BROWSING_CAMERA[offset+1]]))
    });
    navi.update_shop_pivot(eye);
}
