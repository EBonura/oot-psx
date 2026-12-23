//! Resident typed incoming calls. Each veneer contains exactly one cold-root call.
//! The central SAME-link extractor must reject missing or multiple sites per pair.
use crate::{actors::ActorSystem, collision::Col, karebaba_actor::World,
    mido::{Mido, Path}, player::Player, skeleton::Skm, sword_collision::Quad,
    shopkeeper_actor::Keeper};
use psx_residency::arena::{PackedCall, PackedDescriptor};
use crate::save::SaveContext;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_consume_sword_hits(props: &mut ActorSystem, records:&[Option<super::karebaba_profile::Registration>;crate::karebaba_actor::MAX_PLACED],
    bounds: [crate::nf::Sq; 2], room: (u8, bool), sweeps: [Option<Quad>; 2]) -> [Option<crate::actor_collision::SwordWinner>;2] {
    super::forest::consume_sword_hits(props, records, bounds, room, sweeps)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_tick_mido(mido: &mut Mido, player: &mut Player, model: Option<&Skm<'_>>,
    path: Option<&Path<'_>>, col: Option<&Col<'_>>, frame: u32) {
    super::forest::tick_mido(mido, player, model, path, col, frame)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_update_props(props: &mut ActorSystem, player: &mut Player, room: u8,
    objects: &mut crate::gameplay_objects::Models, flags: &crate::save::ActiveSceneFlags,
    cam: &mut crate::followcam::FollowCam, hits: &mut crate::item_hits::ItemHits) -> u16 {
    super::forest::update_props(props, player, room, objects, flags, cam, hits)
}

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_draw_props(props: &ActorSystem, models: &crate::actors::Models<'_, '_>,
    rotation: &psx_gte::math::Mat3I16, translation: [i32; 3], field: Option<&crate::gameplay_objects::FieldBundle>) {
    super::forest::draw_props(props, models, rotation, translation, field)
}

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_create_props(world: &mut crate::actors::LocalActorSystem, room0: Option<&crate::actors::Oact<'_>>,
    room2: Option<&crate::actors::Oact<'_>>,room1:Option<&crate::actors::Oact<'_>>) {
    super::forest::create_props(world, room0, room2,room1)
}

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_create_mido(placements: &crate::actors::Oact<'_>, path: Option<&Path<'_>>,
    save: &crate::save::SaveContext) -> Option<Mido> {
    super::forest::create_mido(placements, path, save)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_offer_props(props: &mut ActorSystem, player: &mut Player, save: &crate::save::SaveContext,
    view: &crate::villager::TalkView<'_>, field: Option<&crate::gameplay_objects::FieldBundle>) {
    super::forest::offer_props(props, player, save, view, field)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_offer_mido(mido: &Mido, player: &mut Player, save: &crate::save::SaveContext,
    view: &crate::villager::TalkView<'_>, owner: crate::dyna_owners::ActorOwner, head: [i32; 3]) {
    super::forest::offer_mido(mido, player, save, view, owner, head)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_begin_mido_talk(mido: &mut Mido, text: u16) {
    super::forest::begin_mido_talk(mido, text)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_update_mido_dialogue(mido: &mut Mido, dialogue: &mut crate::message::Dialogue<'_>,
    advance: bool, skip: bool) -> crate::message::Update {
    super::forest::update_mido_dialogue(mido, dialogue, advance, skip)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_close_talk(mido: Option<&mut Mido>, props: &mut ActorSystem, actor: Option<u16>,
    save: &mut crate::save::SaveContext) {
    super::forest::close_talk(mido, props, actor, save)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_clear_runtime_currency(props: &mut ActorSystem) {
    super::forest::clear_runtime_currency(props)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_enter_room(props: &mut ActorSystem, room: u8, col: Option<&Col<'_>>,
    placements:Option<&crate::actors::Oact<'_>>,flags:&mut crate::save::ActiveSceneFlags,finish:bool)->Result<(),()> {
    super::forest::enter_room(props, room, col,placements,flags,finish)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_initialise_mido(mido: &mut Mido, model: &Skm<'_>) {
    super::forest::initialise_mido(mido, model)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_mido_resources(model: &Skm<'_>) -> bool {
    super::forest::mido_resources(model)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_draw_mido(mido: &Mido, model: &Skm<'_>, pose: &mut crate::skeleton::Pose,
    rotation: &psx_gte::math::Mat3I16, translation: [i32;3], position: [i32;3])->Option<[i32;3]> {
    super::forest::draw_mido(mido, model, pose, rotation, translation, position)
}


#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_spawn_currency(props: &mut ActorSystem, drop: crate::collectible::Drop,
    position: [i32;3], random: &mut crate::collectible::Random) -> Result<u8,()> {
    super::forest::spawn_currency(props, drop, position, random)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_update_currency(props: &mut ActorSystem, link: &Player, frame: u32, save:Option<&mut SaveContext>,
    random: &mut crate::collectible::Random, col: Option<&Col<'_>>) -> u16 {
    super::forest::update_currency(props, link, frame, save, random, col)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_attention(props: &ActorSystem, position: [i32;3], yaw: i16, focus_y: i32, navi: &mut crate::navi::Navi, link: &Player, hints: crate::navi::Hints, focus: Option<crate::dyna_owners::ActorOwner>, item_get: bool, save: &SaveContext, eye: [i32;3], want: bool)
    -> Option<crate::actors::AttentionActor> {
    super::forest::attention(props, position, yaw, focus_y, navi, link, hints, focus, item_get, save, eye, want)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_npc_draw_records(props: &ActorSystem, out: &mut [crate::actors::NpcDraw;crate::actors::MAX_NPC_DRAWS],
    rotation: &psx_gte::math::Mat3I16, translation: [i32;3], radius: i32) -> usize {
    super::forest::npc_draw_records(props, out, rotation, translation, radius)
}
pub const FOREST_OWL_DIALOGUE: u32 = 24;
pub const FOREST_CALL_COUNT: usize = 25;
#[used]
#[link_section = ".data.oot_actor_metadata"]
#[no_mangle]
pub static mut OOT_FOREST_DESCRIPTOR: PackedDescriptor = PackedDescriptor {words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[link_section = ".data.oot_actor_metadata"]
#[no_mangle]
pub static mut OOT_FOREST_CALLS: [PackedCall; FOREST_CALL_COUNT] = [PackedCall {selector:0,site:0,offset:0}; FOREST_CALL_COUNT];
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_tick_keeper(keeper: &mut Keeper, model: &Skm<'_>) {
    super::shop::tick_keeper(keeper, model)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_load_interior()->Result<crate::InteriorAssets,crate::loader::LoadError>{super::shop_play::load_interior()}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_offer_keeper(keeper: &Keeper, player: &mut crate::player::Player) {
    super::shop::offer_keeper(keeper, player)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_begin_keeper_talk(keeper:&mut Keeper,input:&mut crate::shop_purchase::ShelfInput)
    ->Option<crate::message::Message<'static>>{super::shop_play::begin_talk(keeper,input)}
pub const SHOP_CALL_COUNT: usize = 11;
#[used]
#[link_section = ".data.oot_actor_metadata"]
#[no_mangle]
pub static mut OOT_SHOP_DESCRIPTOR: PackedDescriptor = PackedDescriptor {words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[link_section = ".data.oot_actor_metadata"]
#[no_mangle]
pub static mut OOT_SHOP_CALLS: [PackedCall; SHOP_CALL_COUNT] = [PackedCall {selector:0,site:0,offset:0}; SHOP_CALL_COUNT];

pub const FOREST_CONSUME_SWORD_HITS: u32 = 0;
pub const FOREST_TICK_MIDO: u32 = 1;
pub const FOREST_UPDATE_PROPS: u32 = 2;

pub const FOREST_DRAW_PROPS: u32 = 3;

pub const FOREST_CREATE_PROPS: u32 = 4;

pub const FOREST_CREATE_MIDO: u32 = 5;
pub const FOREST_OFFER_PROPS: u32 = 6;
pub const FOREST_OFFER_MIDO: u32 = 7;
pub const FOREST_BEGIN_MIDO_TALK: u32 = 8;
pub const FOREST_UPDATE_MIDO_DIALOGUE: u32 = 9;
pub const FOREST_CLOSE_TALK: u32 = 10;
pub const FOREST_CLEAR_RUNTIME_CURRENCY: u32 = 11;
pub const FOREST_ENTER_ROOM: u32 = 12;
pub const FOREST_INITIALISE_MIDO: u32 = 13;
pub const FOREST_MIDO_RESOURCES: u32 = 14;
pub const FOREST_DRAW_MIDO: u32 = 15;


pub const FOREST_SPAWN_CURRENCY: u32 = 16;
pub const FOREST_UPDATE_CURRENCY: u32 = 17;
pub const FOREST_ATTENTION: u32 = 18;
pub const FOREST_NPC_DRAW_RECORDS: u32 = 19;

pub const SHOP_TICK_KEEPER:u32=0;
pub const SHOP_LOAD_INTERIOR:u32=1;
pub const SHOP_OFFER_KEEPER:u32=2;
pub const SHOP_BEGIN_KEEPER_TALK:u32=3;
pub const SHOP_TICK_DIALOGUE:u32=4;
pub const SHOP_TICK_PRESENTATION:u32=5;
pub const SHOP_BROWSING_CAMERA:u32=6;

// Actual additional cold root; central final-link publication verifies its one
// incoming site, alongside all retained roots. No local metadata patching.



// Mode ID2 / WORLD chunk126 / mirror80438000. These typed roots become
// callable only through the same persistent Registry mode lease.
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_prepare_game_over(ui:&mut crate::game_over_ui::Ui)->Result<(),crate::loader::LoadError>{super::mode::prepare_game_over(ui)}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_draw_game_over(ui:&mut crate::game_over_ui::Ui, over:&crate::game_over::GameOver)->(){super::mode::draw_game_over(ui,over)}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_close_game_over(ui:&mut crate::game_over_ui::Ui)->(){super::mode::close_game_over(ui)}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_tick_game_over(over:&mut crate::game_over::GameOver, input:crate::game_over::Input)->crate::game_over::Effect{super::mode::tick_game_over(over,input)}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_upload_pause_art()->Result<(),crate::loader::LoadError>{super::mode::upload_pause_art()}

pub const MODE_CALL_COUNT:usize=9;
#[used]
#[link_section=".data.oot_actor_metadata"]
#[no_mangle]
pub static mut OOT_MODE_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[link_section=".data.oot_actor_metadata"]
#[no_mangle]
pub static mut OOT_MODE_CALLS:[PackedCall;MODE_CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};MODE_CALL_COUNT];
pub const MODE_PREPARE_GAME_OVER:u32=0;
pub const MODE_DRAW_GAME_OVER:u32=1;
pub const MODE_CLOSE_GAME_OVER:u32=2;
pub const MODE_TICK_GAME_OVER:u32=3;
pub const MODE_UPLOAD_PAUSE_ART:u32=4;

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_admit_models(kit:crate::gameplay_objects::Kit,combat:bool,out:&mut core::mem::MaybeUninit<crate::gameplay_objects::Models>)->Result<(),crate::loader::LoadError>{super::mode::admit_models(kit,combat,out)}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub unsafe fn oot_mode_call_retire_models(models:&mut crate::gameplay_objects::Models){super::mode::retire_models(models);}
pub const MODE_ADMIT_MODELS:u32=5;
pub const MODE_RETIRE_MODELS:u32=6;

/// All copied descriptors and tables belong to this SAME final runtime.
/// Boot-bank code: `boot_assets::gameplay_init` builds the table once, and run_game hands copies to its consumers.
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".text.oot_boot")]
pub unsafe fn publications()->[Option<super::consumer::Publication>;31]{
    use super::consumer::Publication;
    [Some(Publication::new(core::ptr::addr_of!(OOT_FOREST_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_FOREST_CALLS).cast(),FOREST_CALL_COUNT)),
     Some(Publication::new(core::ptr::addr_of!(OOT_SHOP_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_SHOP_CALLS).cast(),SHOP_CALL_COUNT)),
     Some(super::dungeon::publication()),
     Some(Publication::new(core::ptr::addr_of!(OOT_MODE_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_MODE_CALLS).cast(),MODE_CALL_COUNT)),
     Some(Publication::new(core::ptr::addr_of!(OOT_PLAYER_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_PLAYER_CALLS).cast(),PLAYER_CALL_COUNT)),
     Some(Publication::new(core::ptr::addr_of!(OOT_TREEMOUTH_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_TREEMOUTH_CALLS).cast(),TREEMOUTH_CALL_COUNT)),
     Some(Publication::new(core::ptr::addr_of!(OOT_BOX_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_BOX_CALLS).cast(),BOX_CALL_COUNT)),
     Some(super::karebaba_profile::publication()),
     Some(super::treasure_light_profile::publication()),
     Some(super::camera_profile::publication()),
     Some(super::collision_engine::publication()),
     Some(super::player_action_profile::publication()),
     Some(super::hud_profile::publication()),
     Some(super::skulltula::publication()),
     Some(super::skullwall::publication()),
     Some(super::door::publication()),
     Some(super::gohma::publication()),
     Some(super::nightmare::publication()),
     Some(super::puzzles::publication()),
     Some(super::arrow::publication()),
     Some(super::pause::publication()),
     Some(super::lift::publication()),
     Some(super::villager::publication()),
     Some(super::world::publication()),
     Some(super::room::publication()),
     Some(super::dive::publication()),
     Some(super::sword::publication()),
     Some(super::prologue::publication()),
     Some(super::eggs::publication()),
     Some(super::story::publication()),
     Some(super::ocarina::publication())]
}
/// Bound incoming instruction references to actual resident executable storage.
/// Final-link extraction still proves each exact veneer site's identity/count.
pub fn site_range()->super::admission::SiteRange{
    extern "C"{static __text_start:u8;static __resident_text_end:u8;}
    unsafe{super::admission::SiteRange{start:core::ptr::addr_of!(__text_start)as usize as u32,
        end:core::ptr::addr_of!(__resident_text_end)as usize as u32}}
}

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_continue_request(save:&mut crate::save::SaveContext,scene:u8,flags:&crate::save::ActiveSceneFlags)
    ->Result<Option<crate::scene_runtime::Transition>,crate::save::FlagError>{super::mode::continue_request(save,scene,flags)}
pub const MODE_CONTINUE_REQUEST:u32=7;

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_tick_dialogue(context:super::shop_play::Context<'_>,input:super::shop_play::Input)->(){super::shop_play::tick_dialogue(context,input)}

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_tick_presentation(context:super::shop_play::Context<'_>,phase:u8)->(){super::shop_play::tick_presentation(context,phase)}

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_browsing_camera(degrees:i32)->(psx_gte::math::Mat3I16,[i32;3],u16){super::shop_play::browsing_camera(degrees)}

pub const SHOP_DRAW_SHELF:u32=7;
pub const SHOP_TICK_SHELF_ROTATION:u32=8;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_draw_shelf(shelves:Option<&crate::prm::Prm<'_>>,shield:Option<&crate::prm::Prm<'_>>,
    shelf:Option<&crate::shop_purchase::Shelf>,out_of_stock:bool,rotation:i16,
    camera:&psx_gte::math::Mat3I16,translation:[i32;3]){
    super::shop_play::draw_shelf(shelves,shield,shelf,out_of_stock,rotation,camera,translation)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_tick_shelf_rotation(shelf:Option<&crate::shop_purchase::Shelf>,rotation:&mut i16){
    super::shop_play::tick_shelf_rotation(shelf,rotation)
}

pub const SHOP_DRAW_KEEPER:u32=9;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_draw_keeper(keeper:&Keeper,model:&Skm<'_>,pose:&mut crate::skeleton::Pose,
    camera:&psx_gte::math::Mat3I16,translation:[i32;3],col:Option<&Col<'_>>,foreground:bool){
    super::shop_play::draw_keeper(keeper,model,pose,camera,translation,col,foreground)
}

pub const SHOP_TICK_NAVI_PIVOT:u32=10;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_shop_call_tick_navi_pivot(navi:&mut crate::navi::Navi){super::shop_play::tick_navi_pivot(navi)}

// Exact original Player domain pairs; one incoming cold call per veneer.
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_tick(player:&mut Player,input:&crate::player::Input,yaw:i16,
    col:Option<&Col>,skm:&Skm,
    guard:Option<(&mut crate::shield_guard::Guard,crate::shield_guard::Tick<'_, '_>)>,
    hit:Option<crate::player_hit::Tick<'_, '_>>,melee:Option<crate::sword::Tick<'_, '_>>,dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>,focus:Option<crate::player::focus::FocusTick<'_>>,
    ledge:Option<crate::player::LedgeTick<'_>>)->crate::player::Events {
    super::player_services::tick(player,input,yaw,col,skm,guard,hit,melee,dynamic,focus,ledge)
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_sword_register(sword:&mut crate::sword::Sword,bank:&crate::sword::Bank,
    player:&mut Player){super::player_services::sword_register(sword,bank,player);}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_publish_body(player:&mut Player,state:crate::player_body::State){super::player_services::publish_body(player,state);}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_record_body_draw(player:&mut Player,pose:&crate::skeleton::Pose,origin:[i32;3]){super::player_services::record_body_draw(player,pose,origin);}
pub const PLAYER_TICK:u32=0;
pub const PLAYER_SWORD_REGISTER:u32=1;
pub use super::sword::oot_sword_call_frame;
pub const SWORD_FRAME:u32=super::sword::FRAME;
pub const PLAYER_PUBLISH_BODY:u32=2;
pub const PLAYER_RECORD_BODY_DRAW:u32=3;
pub const PLAYER_CALL_COUNT:usize=13;
#[used]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_PLAYER_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_PLAYER_CALLS:[PackedCall;PLAYER_CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};PLAYER_CALL_COUNT];

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_retire_scene(props:&mut ActorSystem,babas:&mut Option<World>){super::forest::retire_scene(props,babas);}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_reconstruct_scene(props:&mut ActorSystem,room0:Option<&crate::actors::Oact>,room2:Option<&crate::actors::Oact>,room1:Option<&crate::actors::Oact>,
    flags:&crate::save::ActiveSceneFlags,col:Option<&Col>){super::forest::reconstruct_scene(props,room0,room2,room1,flags,col);}
pub const FOREST_RETIRE_SCENE:u32=20;
pub const FOREST_RECONSTRUCT_SCENE:u32=21;

// Original profile003E is separate from package module8/chunk133.
pub const TREEMOUTH_CALL_COUNT:usize=9;
pub const TREEMOUTH_INIT:u32=0;pub const TREEMOUTH_UPDATE:u32=1;pub const TREEMOUTH_PLAYER:u32=2;
pub const TREEMOUTH_SCRIPT:u32=3;pub const TREEMOUTH_CAMERA:u32=4;pub const TREEMOUTH_VIEW:u32=5;
pub const TREEMOUTH_COLLISION:u32=6;pub const TREEMOUTH_DRAW:u32=7;pub const TREEMOUTH_DESTROY:u32=8;
#[used] #[no_mangle] #[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")] pub static mut OOT_TREEMOUTH_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used] #[no_mangle] #[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")] pub static mut OOT_TREEMOUTH_CALLS:[PackedCall;TREEMOUTH_CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};TREEMOUTH_CALL_COUNT];
macro_rules! mouth_call{($name:ident,$root:ident,($($arg:ident:$ty:ty),*)->$ret:ty)=>{
 #[inline(never)] #[no_mangle] #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
 pub fn $name($($arg:$ty),*)->$ret{super::treemouth_actor::$root($($arg),*)}
};}
mouth_call!(oot_treemouth_call_init,init,(bytes:&'static[u8],actors:&mut ActorSystem,placements:&crate::actors::Oact,owners:&mut crate::dyna_owners::Owners<'_>)->Result<crate::tree_sequence::Sequence<'static>,crate::tree_sequence::InitError>);
mouth_call!(oot_treemouth_call_update,update,(tree:&mut crate::tree_sequence::Sequence,actors:&ActorSystem,save:&mut SaveContext,player:&mut Player,focus:Option<crate::dyna_owners::ActorOwner>,cache:crate::attention::ActorCache,owners:&mut crate::dyna_owners::Owners<'_>)->());
mouth_call!(oot_treemouth_call_player,player,(tree:&mut crate::tree_sequence::Sequence,actors:&ActorSystem,player:&mut Player,col:Option<&Col>,model:&Skm,dynamic:Option<&crate::dyna_owners::CollisionSet<'_, '_, '_>>)->());
mouth_call!(oot_treemouth_call_script,script,(tree:&mut crate::tree_sequence::Sequence,edges:u16,stick_y:i32,choices:&mut crate::message::ChoiceInput)->());
mouth_call!(oot_treemouth_call_camera,camera,(tree:&mut crate::tree_sequence::Sequence)->());
mouth_call!(oot_treemouth_call_view,view,(tree:&crate::tree_sequence::Sequence,player:&Player)->Option<(psx_gte::math::Mat3I16,[i32;3],u16)>);
mouth_call!(oot_treemouth_call_collision,collision,(bytes:&'static[u8])->Option<Col<'static>>);
mouth_call!(oot_treemouth_call_draw,draw,(tree:&crate::tree_sequence::Sequence,actors:&ActorSystem,model:&crate::prm::Prm,rotation:&psx_gte::math::Mat3I16,translation:[i32;3])->());
mouth_call!(oot_treemouth_call_destroy,destroy,(tree:&mut Option<crate::tree_sequence::Sequence<'static>>,collision:&mut Option<Col<'static>>,actors:&mut ActorSystem,owners:&mut crate::dyna_owners::Owners<'_>)->());







pub const PLAYER_ACTOR_CACHE:u32=4;
#[inline(never)] #[no_mangle] #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_actor_cache(world:[i32;3],player_q8:[i32;3])->crate::attention::ActorCache{
 super::player_services::actor_cache(world,player_q8)
}
// Original En_Box000A profile bank: module7/chunk131/80488000.
pub const BOX_CALL_COUNT:usize=6;
pub const BOX_INIT:u32=0;pub const BOX_DESTROY:u32=1;pub const BOX_REQUEST:u32=2;
pub const BOX_UPDATE:u32=3;pub const BOX_OFFER:u32=4;pub const BOX_DRAW:u32=5;
#[used] #[no_mangle] #[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_BOX_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used] #[no_mangle] #[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_BOX_CALLS:[PackedCall;BOX_CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};BOX_CALL_COUNT];
macro_rules! box_call{($name:ident,$root:ident,($($arg:ident:$ty:ty),*)->$ret:ty)=>{
 #[inline(never)] #[no_mangle] #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
 pub fn $name($($arg:$ty),*)->$ret{super::box_profile::$root($($arg),*)}
};}
box_call!(oot_box_call_init,init,(pool:&mut ActorSystem,dyna:&mut crate::dyna_owners::Owners,entry:crate::actors::Entry,room:u8,flags:&crate::save::ActiveSceneFlags,model:&Skm,collision:&Col,pooled:bool)->Result<crate::box_actor::Actor,crate::box_actor::InitError>);
box_call!(oot_box_call_destroy,destroy,(actor:&mut crate::box_actor::Actor,pool:&mut ActorSystem,dyna:&mut crate::dyna_owners::Owners)->bool);
box_call!(oot_box_call_request,request,(actor:&mut crate::box_actor::Actor,pool:&ActorSystem,dyna:&crate::dyna_owners::Owners,flow:&mut crate::save::item_get::ItemGet,save:&crate::save::SaveContext,ready:crate::save::item_get::Contract)->Result<crate::save::item_get::Contract,crate::actors::chest::Error>);
box_call!(oot_box_call_update,update,(actor:&mut crate::box_actor::Actor,pool:&ActorSystem,dyna:&mut crate::dyna_owners::Owners,flags:&mut crate::save::ActiveSceneFlags,model:&Skm,ground:Option<i32>)->Result<crate::chest_clock::Events,crate::actors::chest::Error>);
box_call!(oot_box_call_offer,offer,(actor:&crate::box_actor::Actor,pool:&ActorSystem,dyna:&crate::dyna_owners::Owners,player:crate::box_actor::OfferInput)->bool);
box_call!(oot_box_call_draw,draw,(actor:&crate::box_actor::Actor,pool:&ActorSystem,dyna:&crate::dyna_owners::Owners,model:&Skm,pose:&mut crate::skeleton::Pose,slots:&[crate::vram::TexSlot],camera:&psx_gte::math::Mat3I16,translation:[i32;3])->bool);

pub const PLAYER_ATTENTION_FRAME:u32=5;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_attention_frame(call:crate::attention_frame::Call<'_, '_, '_>)
 ->Result<Option<crate::dyna_owners::ActorOwner>,crate::attention_frame::Error>{super::player_services::attention_frame(call)}

pub use super::karebaba_profile::{oot_en_karebaba_call_init,oot_en_karebaba_call_destroy,oot_en_karebaba_call_update,oot_en_karebaba_call_draw,oot_en_karebaba_call_register,oot_en_karebaba_call_apply_ac,oot_en_karebaba_call_offer,oot_en_karebaba_call_parent};
pub const KAREBABA_INIT:u32=super::karebaba_profile::INIT;
pub const KAREBABA_DESTROY:u32=super::karebaba_profile::DESTROY;
pub const KAREBABA_UPDATE:u32=super::karebaba_profile::UPDATE;
pub const KAREBABA_DRAW:u32=super::karebaba_profile::DRAW;
pub const KAREBABA_REGISTER:u32=super::karebaba_profile::REGISTER;
pub const KAREBABA_APPLY_AC:u32=super::karebaba_profile::APPLY_AC;
pub const KAREBABA_OFFER:u32=super::karebaba_profile::OFFER;
pub const KAREBABA_PARENT:u32=super::karebaba_profile::PARENT;
pub use super::dungeon::oot_dungeon_call_elf_navi;
pub const DUNGEON_ELF_NAVI:u32=super::dungeon::ELF_NAVI;
pub use super::dungeon::{oot_dungeon_call_web_init,oot_dungeon_call_web_update,oot_dungeon_call_web_draw,oot_dungeon_call_web_destroy,
 oot_dungeon_call_baba_init,oot_dungeon_call_baba_update,oot_dungeon_call_baba_draw,oot_dungeon_call_baba_destroy,oot_dungeon_call_baba_nearest,
 oot_dungeon_call_baba_apply,oot_dungeon_call_baba_contacts,oot_dungeon_call_baba_offer,oot_dungeon_call_baba_parent};
pub const DUNGEON_WEB_INIT:u32=super::dungeon::WEB_INIT;
pub const DUNGEON_WEB_UPDATE:u32=super::dungeon::WEB_UPDATE;
pub const DUNGEON_WEB_DRAW:u32=super::dungeon::WEB_DRAW;
pub const DUNGEON_WEB_DESTROY:u32=super::dungeon::WEB_DESTROY;
pub const DUNGEON_BABA_INIT:u32=super::dungeon::BABA_INIT;
pub const DUNGEON_BABA_UPDATE:u32=super::dungeon::BABA_UPDATE;
pub const DUNGEON_BABA_DRAW:u32=super::dungeon::BABA_DRAW;
pub const DUNGEON_BABA_DESTROY:u32=super::dungeon::BABA_DESTROY;
pub const DUNGEON_BABA_NEAREST:u32=super::dungeon::BABA_NEAREST;
pub const DUNGEON_BABA_APPLY:u32=super::dungeon::BABA_APPLY;
pub const DUNGEON_BABA_CONTACTS:u32=super::dungeon::BABA_CONTACTS;
pub const DUNGEON_BABA_OFFER:u32=super::dungeon::BABA_OFFER;
pub const DUNGEON_BABA_PARENT:u32=super::dungeon::BABA_PARENT;
pub use super::skulltula::{oot_skulltula_call_init,oot_skulltula_call_update,oot_skulltula_call_draw,oot_skulltula_call_destroy,oot_skulltula_call_nearest,
 oot_skulltula_call_apply,oot_skulltula_call_contacts};
pub const SKULLTULA_INIT:u32=super::skulltula::INIT;
pub const SKULLTULA_UPDATE:u32=super::skulltula::UPDATE;
pub const SKULLTULA_DRAW:u32=super::skulltula::DRAW;
pub const SKULLTULA_DESTROY:u32=super::skulltula::DESTROY;
pub const SKULLTULA_NEAREST:u32=super::skulltula::NEAREST;
pub const SKULLTULA_APPLY:u32=super::skulltula::APPLY;
pub const SKULLTULA_CONTACTS:u32=super::skulltula::CONTACTS;
pub use super::skullwall::{oot_skullwall_call_init,oot_skullwall_call_update,oot_skullwall_call_draw,oot_skullwall_call_destroy,oot_skullwall_call_nearest,
 oot_skullwall_call_apply,oot_skullwall_call_contacts};
pub const SKULLWALL_INIT:u32=super::skullwall::INIT;
pub const SKULLWALL_UPDATE:u32=super::skullwall::UPDATE;
pub const SKULLWALL_DRAW:u32=super::skullwall::DRAW;
pub const SKULLWALL_DESTROY:u32=super::skullwall::DESTROY;
pub const SKULLWALL_NEAREST:u32=super::skullwall::NEAREST;
pub const SKULLWALL_APPLY:u32=super::skullwall::APPLY;
pub const SKULLWALL_CONTACTS:u32=super::skullwall::CONTACTS;
pub use super::door::{oot_door_call_init,oot_door_call_run};
pub const DOOR_INIT:u32=super::door::INIT;
pub const DOOR_RUN:u32=super::door::RUN;
pub use super::gohma::oot_gohma_call_run;
pub const GOHMA_RUN:u32=super::gohma::RUN;
pub use super::eggs::oot_eggs_call_run;
pub const EGGS_RUN:u32=super::eggs::RUN;
pub use super::story::oot_story_call_run;
pub const STORY_RUN:u32=super::story::RUN;
pub use super::story::oot_story_call_sky;
pub const STORY_SKY:u32=super::story::SKY;
pub use super::nightmare::oot_nightmare_call_run;
pub const NIGHTMARE_RUN:u32=super::nightmare::RUN;
pub use super::puzzles::oot_puzzles_call_run;
pub const PUZZLES_RUN:u32=super::puzzles::RUN;
pub use super::arrow::oot_arrow_call_draw;
pub const ARROW_DRAW:u32=super::arrow::DRAW;
pub use super::pause::{oot_pause_call_open,oot_pause_call_draw,oot_pause_call_tick,oot_pause_call_close,oot_pause_call_save};
pub const PAUSE_OPEN:u32=super::pause::OPEN;
pub const PAUSE_DRAW:u32=super::pause::DRAW;
pub const PAUSE_TICK:u32=super::pause::TICK;
pub const PAUSE_CLOSE:u32=super::pause::CLOSE;
pub const PAUSE_SAVE:u32=super::pause::SAVE;
pub use super::lift::{oot_lift_call_tick,oot_lift_call_draw,oot_lift_call_pose};
pub const LIFT_TICK:u32=super::lift::TICK;
pub const LIFT_DRAW:u32=super::lift::DRAW;
pub use super::villager::{oot_villager_call_tick,oot_villager_call_pose,oot_villager_call_house_spawns,oot_villager_call_house_dialogue};
pub use super::villager::{oot_villager_call_fairies_tick,oot_villager_call_fairies_draw};
pub const VILLAGER_FAIRIES_TICK:u32=super::villager::FAIRIES_TICK;
pub const VILLAGER_FAIRIES_DRAW:u32=super::villager::FAIRIES_DRAW;
pub const VILLAGER_TICK:u32=super::villager::TICK;
pub const VILLAGER_POSE:u32=super::villager::POSE;
pub const VILLAGER_HOUSE_SPAWNS:u32=super::villager::HOUSE_SPAWNS;
pub const VILLAGER_HOUSE_DIALOGUE:u32=super::villager::HOUSE_DIALOGUE;
pub use super::world::{oot_world_call_tick,oot_world_call_offer,oot_world_call_step,oot_world_call_draw};
pub const WORLD_TICK:u32=super::world::TICK;
pub const WORLD_OFFER:u32=super::world::OFFER;
pub const WORLD_STEP:u32=super::world::STEP;
pub const WORLD_DRAW:u32=super::world::DRAW;
pub const LIFT_POSE:u32=super::lift::POSE;
pub use super::room::oot_room_call_run;
pub const ROOM_RUN:u32=super::room::RUN;
pub use super::dive::{oot_dive_call_frame,oot_dive_call_run,oot_dive_call_warp};
pub const DIVE_RUN:u32=super::dive::RUN;
pub const DIVE_FRAME:u32=super::dive::FRAME;
pub const DIVE_WARP:u32=super::dive::WARP;

pub use super::camera_profile::{oot_camera_call_init,oot_camera_call_normal,oot_camera_call_chest_init,oot_camera_call_chest_update,oot_camera_call_friendly_begin,oot_camera_call_friendly_finish,oot_camera_call_battle_begin,oot_camera_call_battle_finish};
pub const CAMERA_INIT:u32=0;
pub const CAMERA_NORMAL:u32=1;
pub const CAMERA_CHEST_INIT:u32=2;
pub const CAMERA_CHEST_UPDATE:u32=3;

pub use super::treasure_light_profile::{oot_treasure_light_call_init,oot_treasure_light_call_destroy,oot_treasure_light_call_update,oot_treasure_light_call_draw};
pub const TREASURE_LIGHT_INIT:u32=0;
pub const TREASURE_LIGHT_DESTROY:u32=1;
pub const TREASURE_LIGHT_UPDATE:u32=2;
pub const TREASURE_LIGHT_DRAW:u32=3;

pub use super::camera_profile::oot_camera_call_culling;
pub const CAMERA_CULLING:u32=8;
pub use super::sword::oot_sword_call_chest_kick;
pub use super::villager::{oot_villager_call_greeting,oot_villager_call_ending,oot_villager_call_farewell,oot_villager_call_ending_listen,oot_villager_call_ending_effects_draw};
pub const VILLAGER_GREETING:u32=super::villager::GREETING;
pub const VILLAGER_ENDING:u32=super::villager::ENDING;
pub const VILLAGER_FAREWELL:u32=super::villager::FAREWELL;
pub const VILLAGER_ENDING_LISTEN:u32=super::villager::ENDING_LISTEN;
pub const VILLAGER_ENDING_EFFECTS_DRAW:u32=super::villager::ENDING_EFFECTS_DRAW;
pub const SWORD_CHEST_KICK:u32=super::sword::CHEST_KICK;

pub const PLAYER_GUARD_REGISTER:u32=6;
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_guard_register(guard:&mut crate::shield_guard::Guard,bank:Option<&Skm<'_>>,
    player:&Player,previous_pose:&mut crate::skeleton::Pose,body_enabled:bool,
    #[cfg(feature="guard-stab")] blade:&mut crate::sword::Sword){
    super::player_services::guard_register(guard,bank,player,previous_pose,body_enabled,
        #[cfg(feature="guard-stab")] blade);
}

pub use super::collision_engine::{oot_collision_engine_call_background_transform,oot_collision_engine_call_player_contacts};
pub const ENGINE_BACKGROUND_TRANSFORM:u32=0;
pub const ENGINE_PLAYER_CONTACTS:u32=1;

pub const PLAYER_GUARD_POSE:u32=7;
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_guard_pose(guard:&crate::shield_guard::Guard,bank:&Skm,player:&Player,pose:&mut crate::skeleton::Pose)->bool{
 super::player_services::guard_pose(guard,bank,player,pose)
}

pub use super::collision_engine::oot_collision_engine_call_camera_query;
pub const ENGINE_CAMERA_QUERY:u32=2;
pub const CAMERA_FRIENDLY_BEGIN:u32=4;
pub const CAMERA_FRIENDLY_FINISH:u32=5;
pub const CAMERA_BATTLE_BEGIN:u32=6;
pub const CAMERA_BATTLE_FINISH:u32=7;

// The prologue beats run in the Prologue owner (`super::prologue`): its own selectors and veneers.
#[allow(unused_imports)] // the skipprologue builds call none of them
pub use super::prologue::{oot_prologue_call_opening_navi,oot_prologue_call_opening_wakeup,oot_prologue_call_opening_sleep};
pub const PROLOGUE_OPENING_NAVI:u32=super::prologue::OPENING_NAVI;
pub const PROLOGUE_OPENING_WAKEUP:u32=super::prologue::OPENING_WAKEUP;
pub const PROLOGUE_OPENING_SLEEP:u32=super::prologue::OPENING_SLEEP;

pub const PLAYER_ACTION_UPDATE:u32=0;
pub const PLAYER_ACTION_POSE:u32=1;
pub const PLAYER_ACTION_LEDGE:u32=2;
pub const PLAYER_ACTION_LEDGE_CLIPS:u32=3;
pub const PLAYER_ACTION_ITEMS_TICK:u32=4;
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_action_call_items_tick(held:&mut crate::held_items::HeldItems,pad:&psx_pad::PadState,before:&psx_pad::ButtonState,
 save:&mut crate::save::SaveContext,link:&mut Player,pose:&crate::skeleton::Pose,free:bool,sword:&mut crate::sword::Sword,col:Option<&crate::collision::Col<'_>>,state:&mut [i32;16]){
 super::player_action_services::items_tick(held,pad,before,save,link,pose,free,sword,col,state)
}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_action_call_ledge(player:&mut Player,request:&crate::player::ledge::Request<'_, '_>)->bool{
 super::player_action_services::ledge(player,request)
}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_action_call_ledge_clips(models:&mut crate::gameplay_objects::Models,player:&Player,in_hand:bool)->bool{
 super::player_action_services::ledge_clips(models,player,in_hand)
}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_action_call_update(state:&mut crate::player::focus::State,motion:&mut crate::player::focus::Motion,
 request:crate::player::focus::Request,body:&Skm,focus:&Skm)->Option<crate::player::focus::Outcome>{
 super::player_action_services::update(state,motion,request,body,focus)
}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_action_call_pose(state:&crate::player::focus::State,model:&Skm,body_clip:u8,body_frame_q12:u32,
 root:&psx_gte::math::Mat3I16,pose:&mut crate::skeleton::Pose)->bool{
 super::player_action_services::pose(state,model,body_clip,body_frame_q12,root,pose)
}

pub use super::sword::{oot_sword_call_reticle_update,oot_sword_call_reticle_draw};
pub const SWORD_RETICLE_UPDATE:u32=super::sword::RETICLE_UPDATE;
pub const SWORD_RETICLE_DRAW:u32=super::sword::RETICLE_DRAW;

pub const HUD_DRAW:u32=0;
pub const HUD_MESSAGE:u32=1;
pub const HUD_PANORAMA_UPLOAD:u32=2;
pub const HUD_PANORAMA_DRAW:u32=3;
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_hud_call_panorama_upload(page_x:u16,chunk:u32){super::hud_profile::panorama_upload(page_x,chunk)}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_hud_call_panorama_draw(view:&psx_gte::math::Mat3I16,page_x:u16){super::hud_profile::panorama_draw(view,page_x)}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_hud_call_draw(overlay:&crate::Overlay<'_>){super::hud_profile::draw(overlay)}
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_hud_call_message(message:&crate::message::Message<'_>,revealed:usize,age:u32,await_input:bool,choice:Option<u8>){
 super::hud_profile::message(message,revealed,age,await_input,choice)
}

pub const MODE_SWAP_MODELS:u32=8;
#[inline(never)] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_mode_call_swap_models(swap:&mut crate::scene_change::ModelSwap<'_>,scene:crate::scene_runtime::SceneId,spawn:u8,
 desired_kit:crate::gameplay_objects::Kit)->Result<(),crate::loader::LoadError>{super::mode::swap_models(swap,scene,spawn,desired_kit)}

// The kit validation and treasure-material roots follow the Forest's other selectors (22 and 23: the prologue beats moved to the Prologue owner).
pub const FOREST_VALIDATE_RESOURCES:u32=22;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_validate_resources(objects:&crate::gameplay_objects::Models){super::forest::validate_resources(objects)}
pub const FOREST_ADMIT_TREASURE_MATERIALS:u32=23;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_admit_treasure_materials(models:&mut crate::gameplay_objects::Models)->Result<(),crate::loader::LoadError>{super::forest::admit_treasure_materials(models)}


// The Deku Tree's ending and Saria's farewell, out of the resident image: the ending's listener and effects in the Villager owner (its roots 7
// and 8, installed in Kokiri Forest only, never in the Deku Tree), the fill and the farewell's draws in the Player owner (8 to 11).
pub const PLAYER_ENDING_FILL:u32=8;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_ending_fill(ending:Option<&crate::ending::Ending>,farewell:Option<&crate::farewell::Farewell>)->Option<(crate::scene_runtime::Fade,u8)>{
    super::player_services::ending_fill(ending,farewell)
}
pub const PLAYER_FAREWELL_DRAW:u32=9;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_farewell_draw(farewell:&crate::farewell::Farewell,col:Option<&Col<'_>>,rotation:&psx_gte::math::Mat3I16,translation:[i32;3]){
    super::player_services::farewell_draw(farewell,col,rotation,translation)
}
pub const PLAYER_FAREWELL_HAND:u32=10;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_farewell_hand(hand:&crate::prm::Prm<'_>,origin:[i32;3],rotation:&psx_gte::math::Mat3I16,translation:[i32;3]){
    super::player_services::farewell_hand(hand,origin,rotation,translation)
}
pub const PLAYER_FAREWELL_FAIRY:u32=11;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_farewell_fairy(farewell:&crate::farewell::Farewell){super::player_services::farewell_fairy(farewell)}
pub const PLAYER_ENDING_DIALOGUE:u32=12;
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_player_call_ending_dialogue(play:&crate::cutscene::Play<'_>,dialogue:&mut crate::message::Dialogue<'_>,advance:bool,fill:bool,stick_y:i32,
    choices:&mut crate::message::ChoiceInput,objects:&crate::gameplay_objects::Models)->crate::message::Update{
    super::player_services::ending_dialogue(play,dialogue,advance,fill,stick_y,choices,objects)
}

#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub fn oot_forest_call_owl_dialogue(field: &mut crate::gameplay_objects::FieldBundle, dialogue: &mut crate::message::Dialogue<'_>,
    advance: bool, fill: bool, stick_y: i32, choices: &mut crate::message::ChoiceInput, flags: &mut crate::save::ActiveSceneFlags) -> crate::message::Update {
    super::forest::owl_dialogue(field, dialogue, advance, fill, stick_y, choices, flags)
}
