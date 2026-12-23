//! oot-psx: a bring-your-own-ROM Ocarina of Time room renderer for the PS1.
//!
//! Milestone 1: load one extracted PRM v3 room, project it through the GTE, and
//! draw it via an ordering table in the PSoXide emulator. The room blob is
//! embedded at build time from `data/rooms/` (gitignored, ROM-derived -- never
//! committed). Stage 1 renders Gouraud-shaded geometry (no textures) under an
//! auto-orbiting camera to prove the pipeline; textures + free-fly follow.

#![no_std]
#![no_main]
#![allow(static_mut_refs)]
// COP0 Status save/restore in `vbl` needs MIPS inline asm (same as the SDK).
#![feature(asm_experimental_arch, stmt_expr_attributes, optimize_attribute)]
// The `modeltest` scene replaces the normal flow, so its support items
// (run_game + the imports/statics it alone uses) are deliberately unused there.
#![cfg_attr(feature = "modeltest", allow(dead_code, unused_imports))]

extern crate psx_rt;

// psx-rt declares the HAZARD_TRAMPOLINES array `make build` patches (tools/psxfix).

mod game_over; mod minimap; mod place_name; mod rumble; mod shield_particles; mod hit_mark; mod death_fx; mod finishing; mod water_fx; mod gossip;
mod scene_core;
#[cfg(feature = "padsteer")]
mod steer;
#[cfg(feature = "ticktest")]
mod tick_lab;
mod gameplay_objects;
mod scene_bundle;
mod game_over_backdrop;
mod game_over_asset;
mod game_over_ui;
mod manual_save;
mod save_startup;
mod actors;
#[path="actors/box_actor.rs"]
mod box_actor;
#[path="chest_site.rs"]
mod chest_site;
#[path="actors/chest_clock.rs"]
mod chest_clock;
mod actor_owner; mod item_hits; mod c_items; mod player_items; mod held_items; mod seed; mod puzzle_world; mod room_puzzles; mod room_actors; mod dyna_pool;
mod dyna_owners;
mod dynamic_floor;
mod sfx;
mod sfx_row;
mod river_sound;
mod sfx_ids;
mod bg;
mod boot_assets;
mod boot_bank;
mod brightness;
mod brightness_card; mod control_card;
mod camera;
mod chest_camera;
#[path="actors/chest_curve.rs"]
mod chest_curve;
#[path="actors/chest_light.rs"]
mod chest_light;
#[path="actors/chest_light_draw.rs"]
mod chest_light_draw;
#[path="actors/chest_light_geometry.rs"]
mod chest_light_geometry;
#[path="actors/chest_light_bank.rs"]
mod chest_light_bank;

mod clip_depth;
mod collision;
mod camera_collision;
mod env;
mod fixed;
mod wdiv;
mod nf;
mod followcam;
mod onepoint;
mod font;
mod frametime;
mod padtap;
mod loading_text;
mod wide_uv;
#[cfg(feature = "consolediag")]
mod diag;
mod hud;
/// The port's bindings (`game/bindings.rs`), shared with the build's prompt bakers.
#[allow(dead_code)]
#[path = "../bindings.rs"]
mod bind;
// The table names the pad's own buttons: every other read of `psx_pad::button` in the game agrees with it by these.
const _: () = {
    use psx_pad::button as b;
    assert!(bind::A == b::CROSS && bind::B == b::SQUARE && bind::Z == b::L1 && bind::R == b::R1 && bind::L == b::SELECT && bind::START == b::START);
    assert!(bind::C_UP == b::R2 && bind::C_DOWN == b::CIRCLE && bind::C_LEFT == b::TRIANGLE && bind::C_RIGHT == b::L2);
    assert!(bind::STICK_UP == b::UP && bind::STICK_RIGHT == b::RIGHT && bind::STICK_DOWN == b::DOWN && bind::STICK_LEFT == b::LEFT);
};
mod health_meter;
mod intro;
mod loader;
/// The scene changes' read plans (scenes/load-plans.txt, see loader.rs `plan_begin`).
mod load_plans { include!(concat!(env!("OUT_DIR"), "/load_plans.rs")); }
mod world_directory;mod chunk_bundle;
mod menu;
mod name_entry;
mod message;
mod mido; mod ko_text; mod lift; mod lift_math; mod npc_track; mod villager;
mod pause;
mod pause_asset;
#[cfg(feature = "pausemem")]
mod pause_memory;
mod pause_ui;
mod shopkeeper;
mod shopkeeper_actor;
mod shop_purchase; mod shop_goods; mod shop_assets;
mod pace;
mod cs_text;
mod cutscene;
mod ending;
// The creation story's own actors (the Story owner's image): the vision's horse, Ganondorf, his cape and the flames.
mod story;
mod kankyo;
// Saria's farewell on the bridge: the trigger, Saria's bridge actions and the script's routing (played by farewell_update).
#[allow(dead_code)]
mod farewell; mod field; // Hyrule Field's first-arrival pan (played by greeting_update) and its bundle
mod navi;
mod navi_cs;
#[cfg(feature = "modeltest")]
mod modeltest;
#[cfg(not(feature = "nomusic"))]
mod music;
#[cfg(feature = "nomusic")]
#[path = "music_off.rs"]
mod music;
mod player;
mod attention;
mod attention_frame;
mod attention_reticle;
mod attention_arrow;
mod actor_categories;
mod attention_math;
mod focus_math;
mod focus_camera;
mod talk_camera;
mod talk_math;
mod player_focus_bank;
mod player_body;
mod prm;
mod room_stream;
mod skin;
mod room;
mod save;
mod scene_runtime;
mod scene_data;
mod text_index;
mod text_pack;
mod skeleton;
mod skeleton_depth;
mod sword;
mod grass;
mod wonder;
mod kanban;
mod goroiwa;
mod grass_models;
mod skel_anim;
mod sphere_services;
mod skulltula;
mod skulltula_world;
mod skullwall;
mod gold;
mod gold_draw;
mod skullwall_world;
mod dekubaba_bank;
mod dekubaba;
mod dekubaba_world;
mod karebaba;
mod karebaba_actor;
mod actor_collision;
mod karebaba_draw;
mod scene_actors;
mod treemouth;
mod treemouth_bank;
mod web_floor;
mod web_world;
mod tree_sequence;
mod tree_door;
mod lintel;
mod tree_door_bank;
mod hintnuts;
mod hintnuts_world;
mod gohma;
mod gohma_bank;
mod gohma_warp;
mod gohma_world;
// En_Goma twice (goma.rs): the lair's children in the Gohma image, Deku Tree room 7's placed eggs in the Eggs image.
macro_rules! goma_game{($($item:item)*)=>{$($item)*}}
macro_rules! goma_section{()=>{".overlay.oot_gohma.text"}} macro_rules! goma_lair{()=>{true}} mod goma;
macro_rules! goma_section{()=>{".overlay.oot_eggs.text"}} macro_rules! goma_lair{()=>{false}} #[path="goma.rs"] mod goma_eggs;
macro_rules! scoped_actor {
    ($owner:expr,$scene:ident,$selector:ident,$root:ident($($argument:expr),* $(,)?)) => {
        unsafe { $owner.call(scene_actors::admission::Scene::$scene,
            scene_actors::calls::$selector, || scene_actors::calls::$root($($argument),*)) }
            .expect("scene actor admission")
    };
}

mod scene_change;

/// Shared resident transport for every Mode model transaction. The closure
/// type and large Models result ABI occur once, under the caller's Mode lease.
#[inline(never)]
fn admit_scene_models(code:&mut scene_actors::consumer::Consumer,kit:gameplay_objects::Kit,combat:bool,out:&mut core::mem::MaybeUninit<gameplay_objects::Models>)
    ->Result<(),loader::LoadError>{
    scoped_actor!(code,Mode,MODE_ADMIT_MODELS,oot_mode_call_admit_models(kit,combat,out))
}
/// Caller has drained old model users before this synchronous admitted call.
#[inline(never)]
unsafe fn retire_scene_models(code:&mut scene_actors::consumer::Consumer,models:&mut gameplay_objects::Models){
    scoped_actor!(code,Mode,MODE_RETIRE_MODELS,oot_mode_call_retire_models(models));
}

/// The Dive image's part of a frame, where it is installed: the dive's pitch on Link's pose (no camera), then the water's effects and
/// sounds (`water_fx`).
#[inline(never)]
#[optimize(size)]
fn dive_frame(code:&mut scene_actors::consumer::Consumer,link:&player::Player,view:Option<water_fx::View<'_>>){
    if code.contains(scene_actors::admission::Scene::Dive){
        scoped_actor!(code,Dive,DIVE_FRAME,oot_dive_call_frame(link,unsafe{&mut *core::ptr::addr_of_mut!(LINK_POSE)},view));
    }
}

/// The A button where nothing is offered: Link's own label ([`player::label`]), and Navi called or sent off with it.
#[inline(never)]
#[optimize(size)]
fn own_action(offered:hud::ActionLabel,link:&mut player::Player,navi:&mut navi::Navi)->hud::ActionLabel{
    use hud::ActionLabel as L;
    const _:()=assert!(L::Grab as u8==player::label::GRAB&&L::Attack as u8==player::label::ATTACK&&L::Jump as u8==player::label::JUMP
        &&L::PutAway as u8==player::label::PUT_AWAY&&L::Climb as u8==player::label::CLIMB&&L::Down as u8==player::label::DOWN
        &&L::Dive as u8==player::label::DIVE&&L::Three as u8==player::label::DIVE+3);
    link.navi_out=navi.out_for_link();
    if offered!=L::None{link.a_idle=player::AIdle::None;return offered;}
    if link.a_idle==player::AIdle::Navi{
        link.a_idle=player::AIdle::None;
        sfx::play_if_held(navi.toggle());
    }
    // SAFETY: `a_label` is one of `player::label`'s values, checked above against the enum's.
    unsafe{core::mem::transmute::<u8,L>(core::mem::take(&mut link.a_label))}
}

/// Attention_Draw's arrow over Navi's hover actor into the frame's overlay (the Arrow image, when its owner is installed; drawn
/// under the reticle when the frame is presented). Attention_Update ran this tick only in the follow-camera scenes and the Kokiri houses. Kept out of
/// `run_game`, closures and lines: the sample profile names run_game's closures by their index and its call sites by their line
/// offset, and a closure or a line added there moves every later one (the restamp does not follow them).
#[inline(never)]
#[optimize(size)]
fn draw_attention_arrow(code:&mut scene_actors::consumer::Consumer,scene_id:scene_runtime::SceneId,attention:&attention_frame::Runtime,
    actors:&attention_arrow::Actors<'_>,o:&mut Overlay<'_>){
    let hover=attention.hover.arrow.filter(|_|scene_id.follow_camera()||scene_id.actor_list());
    if let Some(hover)=hover.filter(|_|code.contains(scene_actors::admission::Scene::Arrow)){
        scoped_actor!(code,Arrow,ARROW_DRAW,oot_arrow_call_draw(hover,actors,o));
    }
    // The hover actor's profile << 16 | category << 8 | triangles drawn, then the profile of the actor Link is locked on to.
    #[cfg(feature = "scenecheck")]
    unsafe { OOT_ATTENTION_ARROW = [hover.map_or(0, |owner| u32::from(owner.profile) << 16) | u32::from(hover.and_then(|owner| actors.pool.attention_category(owner)).unwrap_or(0)) << 8 | u32::from(o.arrow.count),
        attention.player.focus.filter(|owner| actors.pool.attention_owner_valid(*owner)).map_or(0, |owner| u32::from(owner.profile))];
        OOT_ATTENTION_PROBE = attention.probe; }
}
/// The pause art into VRAM at an area load, when it is not there (`pause_ui::Ui::upload_art`, in the Mode image the caller has
/// installed): once per session, and again after game over or a cutscene drew over the modal band. Kept out of `run_game`.
#[inline(never)]
pub(crate) fn upload_pause_art(code:&mut scene_actors::consumer::Consumer)->Result<(),loader::LoadError>{
    if vram_map::pause_art_live(){return Ok(());}
    scoped_actor!(code,Mode,MODE_UPLOAD_PAUSE_ART,oot_mode_call_upload_pause_art())
}
/// One lift update (`lift.rs`) inside the talk-offer phase's lease, before Link's own tick: the lift owns the carry input. The
/// A label it wants, if any. Kept out of `run_game` (its closures and lines carry the sample profile).
#[inline(never)]
#[optimize(size)]
fn lift_tick(link:&mut player::Player,actors:&mut actors::ActorSystem,prm:&scene_bundle::ScenePrm,room:usize,col:Option<&collision::Col<'_>>,
    objects:&gameplay_objects::Models,body:Option<&skeleton::Skm<'_>>,pad:&PadState,prev:&PadState,a:bool,throw_press:bool,frozen:bool,full_health:bool)->Option<hud::ActionLabel>{
    let body=body?;
    let input=player::Input::from_pad(pad,prev);
    let room0=if room==0&&prm.is_live(){Some(&**prm)}else{None};
    let label=scene_actors::calls::oot_lift_call_tick(lift::Update::Step(lift::Tick{link,actors,room0,room:room as u8,col,bank:objects.ledge_bank.as_ref(),body,
        a_press:a,throw_press,full_health,stick:input.stick_x!=0||input.stick_y!=0,frozen}));
    if label==lift::LABEL_GRAB{Some(hud::ActionLabel::Grab)}else if label==lift::LABEL_THROW{Some(hud::ActionLabel::Throw)}else{None}
}
/// Nothing for the Lift to do this tick (`lift::resting`): the talk-offer phase leaves it out of its lease.
#[inline(never)]
fn lift_resting(link:&player::Player,actors:&actors::ActorSystem,prm:&scene_bundle::ScenePrm,room:usize)->bool{
    lift::resting(link.pos,if room==0&&prm.is_live(){Some(&**prm)}else{None},actors.pool_len())
}
/// Link's pose while he carries a rock (`lift::carry_pose`), leased only while a carry pose is pending. False: the usual pose path.
#[inline(never)]
fn lift_pose(code:&mut scene_actors::consumer::Consumer,model:&skeleton::Skm<'_>,link:&player::Player)->bool{
    if !lift::carry_pending()||!code.contains(scene_actors::admission::Scene::Lift){return false;}
    scoped_actor!(code,Lift,LIFT_POSE,oot_lift_call_pose(model,link.anim.anim,link.anim.frame.max(0) as u32,&skeleton::rot_y16(link.shape_yaw),
        unsafe{&mut *core::ptr::addr_of_mut!(LINK_POSE)}))
}
/// The rock or the pot in Link's hands or in the air (`lift.rs`), leased only while there is one. A rock is a baked instance of room 0's
/// mesh; a pot (`pot`, the house kit's model) needs no mesh and takes the model's place in the root's first argument.
#[inline(never)]
#[optimize(size)]
fn lift_draw(code:&mut scene_actors::consumer::Consumer,prm:&scene_bundle::ScenePrm,pot:Option<&prm::Prm<'_>>,room:usize,source:Option<&[u8]>,link:&player::Player,cam_r:&Mat3I16,cam_t:[i32;3]){
    if !lift::drawing(room as u8)||!code.contains(scene_actors::admission::Scene::Lift){return;}
    let model=if lift::pot_out(){match pot{Some(model)=>model,None=>return}}else if prm.is_live(){&**prm}else{return};
    let home=if room==0{None}else{match source{Some(bytes)=>Some(bytes),None=>return}};
    scoped_actor!(code,Lift,LIFT_DRAW,oot_lift_call_draw(model,pot,home,link,unsafe{&*core::ptr::addr_of!(LINK_POSE)},cam_r,cam_t));
}
/// One resident typed bridge specialization for all original attention phases.
#[inline(never)]
fn run_attention(code:&mut scene_actors::consumer::Consumer,call:attention_frame::Call<'_, '_, '_>)
    ->Result<Option<dyna_owners::ActorOwner>,attention_frame::Error>{
    unsafe { code.call(scene_actors::admission::Scene::Player,
        scene_actors::calls::PLAYER_ATTENTION_FRAME,
        ||scene_actors::calls::oot_player_call_attention_frame(call)) }
        .expect("scene actor admission")
}
// A prologue beat: the Prologue owner is installed for the beat (`layout.rs` group 9, beside the HUD, Pause and Forest owners), borrows
// the shared message renderer for the full loop, and is retired once the GPU has finished the beat's last frame.
macro_rules! scoped_opening {
    ($code:expr,$selector:ident,$root:ident($($argument:expr),* $(,)?)) => {{
        let requests=[
            scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Prologue,selector:scene_actors::calls::$selector},
            scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Hud,selector:scene_actors::calls::HUD_MESSAGE},
            scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Hud,selector:scene_actors::calls::HUD_PANORAMA_UPLOAD},
            scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Hud,selector:scene_actors::calls::HUD_PANORAMA_DRAW},
        ];
        need(&mut $code,scene_actors::admission::Scene::Prologue);
        let result=unsafe{$code.call_mixed(&requests,||scene_actors::calls::$root($($argument),*))}.expect("opening and HUD message lease");
        room::flush_wait();gpu_wait_idle();
        unsafe{$code.retire(scene_actors::admission::Scene::Prologue)}.expect("prologue code retirement");
        result
    }};
}
macro_rules! scoped_attention {
    ($code:ident,$call:expr)=>{run_attention(&mut $code,$call)};
}

/// The placed Gohma eggs of the Deku Tree room Link is in (room 7; `goma_eggs::Eggs`, in words its room kit reserves), run by the Eggs owner.
static mut EGGS:Option<&'static mut goma_eggs::Eggs>=None;

/// The room's Withered Babas and placed Gohma eggs take their Destroy (the Eggs owner leaves first).
fn retire_native_babas(code:&mut scene_actors::consumer::Consumer,world:&mut Option<karebaba_actor::World>,pool:&mut actors::ActorSystem)
 ->Result<(),scene_actors::admission::Error>{
 if unsafe{(*core::ptr::addr_of!(EGGS)).is_some()}{
  scoped_actor!(code,Eggs,EGGS_RUN,oot_eggs_call_run(goma_eggs::EggsOp::Destroy{slot:unsafe{&mut *core::ptr::addr_of_mut!(EGGS)},pool}));
  unsafe{code.retire(scene_actors::admission::Scene::Eggs)?;}
 }
 if world.is_some(){
  unsafe{code.call(scene_actors::admission::Scene::Karebaba,scene_actors::calls::KAREBABA_DESTROY,
   ||scene_actors::calls::oot_en_karebaba_call_destroy(world,pool))?;}
 }
 if code.contains(scene_actors::admission::Scene::Karebaba){unsafe{code.retire(scene_actors::admission::Scene::Karebaba)?;}}
 Ok(())
}

/// The Meeting's box (Bg_Treemouth's own Dialogue, not the gameplay message): published in OOT_MESSAGE_STATE as any other talk.
fn mouth_dialogue<'a,'b>(tree:&'a Option<tree_sequence::Sequence<'b>>)->Option<&'a message::Dialogue<'b>>{tree.as_ref()?.dialogue.as_ref()}

/// Native BG Destroy runs while its owner is admitted, before generic pool or
/// asset retirement. Contacts are copied identities; invalidate them first.
fn destroy_mouth(code:&mut scene_actors::consumer::Consumer,tree:&mut Option<tree_sequence::Sequence<'static>>,
    collision:&mut Option<collision::Col<'static>>,actors:&mut actors::ActorSystem,
    owners:&mut dyna_owners::Owners<'_>,player:&mut player::Player){
    if tree.is_some(){
        player.background_wall=None;player.background_floor=None;
        scoped_actor!(code,Treemouth,TREEMOUTH_DESTROY,oot_treemouth_call_destroy(tree,collision,actors,owners));
    }
}

/// What the drop tables read of Link and his wallet (`Item_DropCollectibleRandom`, `EnKusa_DropCollectible`).
fn drop_context(save:&save::SaveContext)->collectible::Context{
    collectible::Context {
        adult: false, health: if cfg!(feature = "gatehearts") { save.health.min(0x20) } else { save.health }, health_capacity: save.health_capacity,
        magic_level: 0, magic: 0, rupees: save.rupees(),
        owns_bombs: save.inventory.items[2] == 2,
        owns_bow: save.inventory.items[3] == 3,
        owns_slingshot: save.inventory.items[6] == 6,
        bomb_ammo: save.inventory.ammo[2], bow_ammo: save.inventory.ammo[3],
        seed_ammo: save.inventory.ammo[6],
    }
}

/// Native BG Destroy of the Room 0 floor web, while the Dungeon owner is admitted and before the pool or any
/// asset retires. Link's copied contacts with its Dyna are cleared first.
#[optimize(size)]
fn destroy_web(code:&mut scene_actors::consumer::Consumer,web:&mut Option<web_world::World>,babas:&mut Option<dekubaba_world::World>,
    stalls:&mut Option<skulltula_world::World>,walls:&mut Option<skullwall_world::World>,pool:&mut actors::ActorSystem,owners:&mut dyna_owners::Owners<'_>,player:&mut player::Player){
    use scene_actors::{admission::{CallRequest,Scene},calls::*};
    // One lease for every owner that has something to destroy (was one per owner): the Deku Tree's Dungeon, Skulltula, Skullwalltula and
    // Door owners (the scrubs ride the Door owner's root) are all admitted while a world of theirs exists.
    let door=code.contains(Scene::Door);
    let wanted=[
        (babas.is_some(),CallRequest{scene:Scene::Dungeon,selector:DUNGEON_BABA_DESTROY}),
        (stalls.is_some(),CallRequest{scene:Scene::Skulltula,selector:SKULLTULA_DESTROY}),
        (walls.is_some(),CallRequest{scene:Scene::Skullwall,selector:SKULLWALL_DESTROY}),
        (door,CallRequest{scene:Scene::Door,selector:DOOR_RUN}),
        (web.is_some(),CallRequest{scene:Scene::Dungeon,selector:DUNGEON_WEB_DESTROY}),
    ];
    let mut requests=[wanted[0].1;5];let mut count=0;
    for(on,request)in wanted{if on{requests[count]=request;count+=1;}}
    if count==0{return;}
    unsafe{code.call_mixed(&requests[..count],||{
        if babas.is_some(){oot_dungeon_call_baba_destroy(babas,pool);}
        if stalls.is_some(){oot_skulltula_call_destroy(stalls,pool);}
        if walls.is_some(){oot_skullwall_call_destroy(walls,pool);}
        if door{oot_door_call_run(tree_door::Op::Scrub(hintnuts_world::ScrubOp::Destroy{pool:&mut *pool}));}
        if web.is_some(){
            player.background_wall=None;player.background_floor=None;
            oot_dungeon_call_web_destroy(web,pool,owners).expect("web Destroy");
        }
    })}.expect("scene actor admission");
}

/// Gohma's lair, one room: the door set of the room (Door owner) and, in room 1, Gohma (Gohma owner), built in one lease from the
/// room's placements (`Room_Init` and the actors' Init). `slab` is the bundle's world slab (`scene_bundle::load`).
#[inline(never)]
#[optimize(size)]
fn lair_construct(code:&mut scene_actors::consumer::Consumer,gohma:&mut Option<&'static mut gohma_world::World>,
    slab:&mut Option<&'static mut [u32]>,pool:&mut actors::ActorSystem,objects:&gameplay_objects::Models,placements:&actors::Oact<'_>,
    room:u8,flags:&save::ActiveSceneFlags,doors:&mut tree_door::Set,joints:&[u8],seed:u32)->Result<(),scene_actors::admission::Error>{
    let format=||scene_actors::admission::Error::from(loader::LoadError::Format);
    let (Some(bytes),Some(slab))=(objects.gohma_bytes,slab.as_mut()) else{return Err(format());};
    code.ensure(scene_actors::admission::Scene::Gohma)?;
    code.ensure(scene_actors::admission::Scene::Door)?;
    // The Dive image carries Gohma's blue warp (`gohma_warp`); installed last, as the lair's live group lists it.
    code.ensure(scene_actors::admission::Scene::Dive)?;
    // SAFETY: the slab belongs to this scene's bundle and holds exactly one world at a time (the previous one was destroyed first).
    let memory:&'static mut [u32]=unsafe{core::slice::from_raw_parts_mut(slab.as_mut_ptr(),slab.len())};
    let requests=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Door,selector:scene_actors::calls::DOOR_INIT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Gohma,selector:scene_actors::calls::GOHMA_RUN},
    ];
    let built=unsafe{code.call_mixed(&requests,||->bool{
        let Some(trn)=transitions::Trn::new(joints) else{return false};
        *doors=scene_actors::calls::oot_door_call_init(&trn,room,flags,doors,None);
        if room==1{
            scene_actors::calls::oot_gohma_call_run(gohma_world::Op::Init{slot:gohma,memory,pool,placements,bytes,flags,seed});
        }
        true
    })}?;
    if built{Ok(())}else{Err(format())}
}

/// Gohma's `Destroy` at a room or scene change, under the Gohma owner's lease.
#[inline(never)]
#[optimize(size)]
fn gohma_destroy(code:&mut scene_actors::consumer::Consumer,gohma:&mut Option<&'static mut gohma_world::World>,pool:&mut actors::ActorSystem){
    if gohma.is_some()&&code.contains(scene_actors::admission::Scene::Gohma){
        let _=warp_op(code,gohma_warp::Op::ReleaseChildren{pool});
        scoped_actor!(code,Gohma,GOHMA_RUN,oot_gohma_call_run(gohma_world::Op::Destroy{slot:gohma,pool}));
    }
    *gohma=None;
}

/// Link crossed the lair's door into room `dest`: the old room's actors take their Destroy, the new room's
/// placements are requested and its actors built.
#[inline(never)]
#[optimize(size)]
fn change_lair_room(dest:usize,fb:&mut FrameBuffer,code:&mut scene_actors::consumer::Consumer,gohma:&mut Option<&'static mut gohma_world::World>,
    slab:&mut Option<&'static mut [u32]>,pool:&mut actors::ActorSystem,objects:&gameplay_objects::Models,flags:&mut save::ActiveSceneFlags,
    col:Option<&collision::Col<'_>>,rooms:&[Option<&'static [u8]>;3],prm:&mut scene_bundle::ScenePrm,doors:&mut tree_door::Set,seed:u32){
    // The last finished frame stays on screen while the room is built (no black frame).
    room::flush_wait();gpu_draw_sync();
    gohma_destroy(code,gohma,pool);
    prm.clear();
    let mark=loader::mark();
    let list=Some(stream(if dest==1{CHUNK_BOSS_ACTORS}else{CHUNK_BOSS_ROOM0_ACTORS}));
    let (Some(list),Some(mesh)) = (list,rooms.get(dest).copied().flatten()) else{loop{}};
    let (Some(placements),Some(p))=(actors::Oact::new(list),Prm::new(mesh)) else{loop{}};
    room::forget_room_caches();
    vram::upload(&p);
    texanim::setup(&p,fb);
    *prm=scene_bundle::ScenePrm::live(p);
    loader::require(true);
    if scoped_actor!(code,Forest,FOREST_ENTER_ROOM,oot_forest_call_enter_room(pool,dest as u8,col,Some(&placements),flags,false)).is_err()
      ||lair_construct(code,gohma,slab,pool,objects,&placements,dest as u8,flags,doors,rooms[2].unwrap_or(&[]),seed).is_err(){
        loop{}
    }
    loader::require(false);
    loader::release(mark);
}

/// One tick of Gohma (`BossGoma_Update`) under the Gohma owner's lease, after the other actors of the room. `drawn`: this is the frame's
/// last tick, and the picture that follows poses her.
#[inline(never)]
#[optimize(size)]
fn gohma_phase(code:&mut scene_actors::consumer::Consumer,gohma:&mut Option<&'static mut gohma_world::World>,pool:&mut actors::ActorSystem,
    objects:&gameplay_objects::Models,col:Option<&collision::Col<'_>>,link:&mut player::Player,model:Option<&skeleton::Skm<'_>>,
    cam:&mut followcam::FollowCam,save:&mut save::SaveContext,flags:&mut save::ActiveSceneFlags,frames:u32,body_hit:&mut player_hit::Hurt,
    items:gohma_world::ItemInput,drawn:bool){
    let Some(world)=gohma.as_deref_mut() else{return};
    // SAFETY: the item hit table is only touched by the phases of this loop, one at a time (as the puzzles' ticks do).
    let hits=unsafe{&mut (*core::ptr::addr_of_mut!(HELD_ITEMS)).hits};
    if !code.contains(scene_actors::admission::Scene::Gohma){return}
    #[cfg(feature="bossseen")]
    {let _=save.set_event_check(0x70,true);}
    let (cr,ct,_)=cam.view();
    // Actor_UpdateAll caches range and yaw before the boss callback,
    // including before its doorway pushes Link away from the block.
    world.attention_cache = [nf::raw3(world.boss.pos), link.pos];
    let out=scoped_actor!(code,Gohma,GOHMA_RUN,oot_gohma_call_run(gohma_world::Op::Tick{world,pool,col,link,model,cam,save,flags,frames,view:(&cr,ct),items,hits,drawn}));
    if let Some(origin)=out.hurt{body_hit.record_hit(origin,8);}
    let _=warp_op(code,gohma_warp::Op::Tick{world,pool,link,model,cam});
}

/// Link's pose in one of the lair's own clips (`gohma_warp::Op::Pose`); false when he has none.
#[inline(never)]
#[optimize(size)]
fn gohma_pose(code:&mut scene_actors::consumer::Consumer,world:Option<&gohma_world::World>,bank:Option<&skeleton::Skm<'_>>,skm:&skeleton::Skm<'_>,
    link:&player::Player)->bool{
    let (Some(world),Some(bank))=(world,bank) else{return false};
    // SAFETY: single-threaded; the pose is only written by this phase of the loop.
    let pose=unsafe{&mut *core::ptr::addr_of_mut!(LINK_POSE)};
    matches!(world.cs,2|3|6)&&warp_op(code,gohma_warp::Op::Pose{world,bank,skm,link,pose})
}

/// The `bosspilot` test bot of the lair journeys: Link takes the places a player takes in the fight (a throw away from Gohma, in front
/// of its stunned eye, at a larva) and uses the real buttons (Triangle throws the nut, Square swings). Test-only.
#[cfg(feature="bosspilot")]
#[inline(never)]
#[optimize(size)]
fn boss_pilot(state:&mut PadState,link:&mut player::Player,save:&mut save::SaveContext,gohma:Option<&mut gohma_world::World>,tick:u32){
    use gohma::Action;
    save.health=save.health_capacity;
    let Some(g)=gohma else{return};
    if g.boss.killed{
        // The reward: stand on the heart container until the item get is done (A turns its text), then in the blue warp's light.
        // SELECT held: the journey walks Link itself (with `padsteer`), so the warp is entered on foot, from where the journey chooses,
        // with or without the heart.
        if g.cs!=0||state.buttons.is_held(button::SELECT){return}
        let at=if let Some(h)=g.heart{Some(h.pos)}else{g.warp.map(|w|w.pos)};
        if let Some(p)=at{
            let (x,z)=(p[0].trunc(),p[2].trunc());
            link.set_pos_units([x+10,link.pos[1]>>8,z]);
            link.speed_xz=0;
            if tick%6==0{state.buttons=ButtonState::from_bits(button::CROSS);}
        }
        return
    }
    if g.cs==4{
        // First person: aim the view at Gohma on the ceiling (the stick would do it slowly), then leave through the encounter.
        let at=[g.boss.pos[0].trunc(),g.boss.pos[1].trunc(),g.boss.pos[2].trunc()];
        let here=link.pos_units();
        let (dx,dz)=(at[0]-here[0],at[2]-here[2]);
        g.fp_yaw=fixed::yaw_of(dx,dz);
        g.fp_pitch=fixed::atan2s(fixed::isqrt(dx*dx+dz*dz),at[1]-here[1]-40);
        state.buttons=ButtonState::NONE;
        return
    }
    // Her own updates time the presses: the loop's count depends on where the loads before fell in a frame.
    let tick=g.boss.frame_count as u32;
    if g.cs!=0{return}
    if g.boss.action==Action::Encounter{if g.boss.state!=3{return}
        if tick%90==0{state.buttons=ButtonState::from_bits(button::R2);}
        return
    }
    // Link stands `gap` units from `to` on the side of the room's centre, facing it (the doorway and the walls are not floor).
    let face=|link:&mut player::Player,_from:[i32;3],to:[i32;3],gap:i32|{
        let (cx,cz)=(-150,-350);
        let (mut dx,mut dz)=(cx-to[0],cz-to[2]);
        let mut len=fixed::isqrt(dx*dx+dz*dz);
        if len<gap{dx=1;dz=0;len=1;}
        let (px,pz)=(to[0]+dx*gap/len,to[2]+dz*gap/len);
        let yaw=fixed::yaw_of(to[0]-px,to[2]-pz);
        link.set_pos_units([px,link.pos[1]>>8,pz]);
        link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;
    };
    let here=link.pos_units();
    let mut bits=0u16;
    let larva=g.brood.larvae.iter().flatten().filter(|l|!l.killed&&l.health>0).map(|l|[l.pos[0].trunc(),l.pos[1].trunc(),l.pos[2].trunc()]).next();
    if let Some(at)=larva{
        // SELECT hands the brood fight to the pad as it does for the reward.
        // Keep the real actor positions so lock-on cannot rely on pilot aim.
        if state.buttons.is_held(button::SELECT){return}
        face(link,here,at,45);
        if tick%14==0{bits|=button::SQUARE;}
    }else if g.boss.action==Action::FloorStunned{
        let eye=[i32::from(g.sph[0][0]),i32::from(g.sph[0][1]),i32::from(g.sph[0][2])];
        face(link,here,eye,55);
        if matches!(g.boss.until_next,33|16){bits|=button::SQUARE;}
    }else if (1u32<<(g.boss.action as u32))&(1<<Action::FloorMain as u32|1<<Action::FloorIdle as u32|1<<Action::FloorAttackPosture as u32|1<<Action::FloorPrepareAttack as u32|1<<Action::FloorAttack as u32|1<<Action::FloorLand as u32|1<<Action::FloorLandStruckDown as u32)!=0{
        let at=[g.boss.pos[0].trunc(),g.boss.pos[1].trunc(),g.boss.pos[2].trunc()];
        face(link,here,at,170);
        if tick%40==0{bits|=button::TRIANGLE;} else if tick%40==20{bits|=button::SQUARE;}
    }
    state.buttons=ButtonState::from_bits(bits);
}

/// The blade quads of one tick against Gohma's eye (inside the sword-hit lease).
#[inline(never)]
#[optimize(size)]
fn gohma_sword(world:&mut gohma_world::World,pool:&actors::ActorSystem,quads:&[Option<sword_collision::Quad>;2])->bool{
    scene_actors::calls::oot_gohma_call_run(gohma_world::Op::Sword{world,pool,quads}).alive
}

/// Gohma's colliders against Link (inside the actor-update lease).
#[inline(never)]
#[optimize(size)]
fn gohma_contacts(world:&mut gohma_world::World,pool:&actors::ActorSystem,frame:shield_collision::Frame,link:&mut player::Player,
    guard:&mut shield_guard::Guard,hurt:&mut player_hit::Hurt){
    let _=scene_actors::calls::oot_gohma_call_run(gohma_world::Op::Contacts{world,pool,frame,player:link,guard,hurt});
}

/// What the lair hands the game once Gohma has ticked: the heart container's item get when Link touches it
/// (`Actor_OfferGetItem(GI_HEART_CONTAINER_2)`, the item get takes it from there; `idle`: no item get or text box is open), and the
/// blue warp's exit (`DoorWarp1_ChildWarpOut`: the Deku Tree's spirit is Link's, EVENTCHKINF 07 and 09 and the Kokiri Emerald, and the
/// white fade takes him to the forest).
#[inline(never)]
#[optimize(size)]
fn gohma_hand_overs(g:&mut gohma_world::World,flow:&mut save::item_get::ItemGet,phase:&mut Option<u8>,started:&mut bool,
    flags:&mut save::ActiveSceneFlags,link:&mut player::Player,save:&mut save::SaveContext,sword:&mut sword::Sword,
    bank:Option<&sword::Bank<'_>>,idle:bool,exit:&mut Option<scene_runtime::Transition>){
    if exit.is_some(){return}
    if idle&&g.heart_offer&&flow.accept(0x4F1F,0x4F,save).is_ok(){
        g.heart=None;g.heart_offer=false;let _=flags.set_collectible(0x1F);link.speed_xz=0;link.vel_y=0;*phase=Some(10);*started=true;
        if let Some(bank)=bank{sword.begin_putaway(bank);}
    }
    if g.warp_exit{
        g.warp_exit=false;
        // The first time: ENTR_KOKIRI_FOREST_0 with CS_INDEX_1, Link set down at the cutscene layer's own spawn and the Deku Tree's
        // ending waiting for the arrival (ending.rs). After that: ENTR_KOKIRI_FOREST_11, no cutscene.
        if !save.event_check(0x07).unwrap_or(true){
            let _=save.set_event_check(0x07,true);let _=save.set_event_check(0x09,true);save.inventory.quest_items|=1<<18;
            if let Some((pos,yaw,params))=ending::arrival(ENDING_ARRIVAL_SPAWNS){
                unsafe{scene_change::START_POSE=Some((pos,yaw));scene_change::START_PARAMS=Some(params);ENDING_PENDING=true;}music::set_cut(music::CUT_ENDING);
            }
            *exit=Some(scene_runtime::Transition::new(scene_runtime::Entrance{fade:scene_runtime::Fade::WhiteSlow,..scene_runtime::KOKIRI_FROM_WARP}));
        }else{
            *exit=scene_runtime::entrance(ending::EXIT_ENTRANCE).map(|e|scene_runtime::Transition::new(scene_runtime::Entrance{fade:scene_runtime::Fade::WhiteSlow,..e}));
        }
    }
}

/// The scrub test hooks (`scrubtest` builds): L1 stands Link 250 units in front of the hint scrub looking at it, L2 (held) keeps him against it. The
/// pressed edges as bits for the Door owner's scrub op; the shipping build passes zero.
#[cfg(feature = "scrubtest")]
fn scrub_test(now:&ButtonState,before:&ButtonState)->u8{
    u8::from(now.is_held(button::L1)&&!before.is_held(button::L1))|(u8::from(now.is_held(button::L2))<<1)|(u8::from(now.is_held(button::UP))<<2)|(u8::from(now.is_held(button::RIGHT))<<3)|(u8::from(now.is_held(button::DOWN))<<4)
}
#[cfg(not(feature = "scrubtest"))]
#[inline(always)]
fn scrub_test(_now:&ButtonState,_before:&ButtonState)->u8{0}

/// The door tour of the `doortest` build, out of line so `run_game`'s stack frame does not grow by its locals. R1: the next crossing.
/// Crossing n is door n / 2 (the scene's Door_Shutters in list order), entered 40 units in front of it from its front room (even n) or
/// its back room (odd n), facing it; the room is requested like a joint would. SELECT: what the unported puzzles of the room would do:
/// its clear flag (the Hintnuts of room 1 are not ported) and the switch of every Door_Shutter that borders it.
/// A test hook's request for a fresh follow camera behind Link (position, yaw): the main loop re-initialises the camera from it.
#[cfg(feature = "doortest")]
static mut CAM_RESET:Option<([i32;3],i16)>=None;
/// What the door tour hook has read, for the journeys: the next crossing, the D-pad button whose release it waits for (1 DOWN, 2 RIGHT), the SELECT
/// presses and the R2 presses it acted on. A real-time build reads the pad once a simulation tick, and a slow frame can fall over a
/// short press whole, so a journey holds a hook button until the matching word moves (gate-locked builds see every press).
#[cfg(feature = "doortest")]
#[no_mangle]
pub static mut OOT_TEST_HOOK:[u32;4]=[0;4];
/// The fresh follow camera a test hook asked for (`CAM_RESET`), built outside `run_game` (a closure there renumbers its profile).
#[cfg(feature = "doortest")]
#[inline(never)]
fn camera_reset(code:&mut scene_actors::consumer::Consumer)->Option<followcam::FollowCam>{
    let (p,y)=unsafe{(*core::ptr::addr_of_mut!(CAM_RESET)).take()}?;
    Some(scoped_actor!(code,Camera,CAMERA_INIT,oot_camera_call_init(p,y)))
}
/// Room 2's test spot (door tour hook): Link on the floor (y 280) `out` units from the hanging ladder's foot, facing its face, the camera
/// behind him.
#[cfg(feature = "doortest")]
fn ladder_foot(link:&mut player::Player,out:i32){
    let yaw:i16=0x6000;
    let p=[-1066-out*fixed::sin(yaw)/fixed::ONE,280,1066-out*fixed::cos(yaw)/fixed::ONE];
    link.set_pos_units(p);
    link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
    unsafe{CAM_RESET=Some((p,yaw));}
}
#[cfg(feature = "doortest")]
#[inline(never)]
fn door_tour_hook(col:Option<&collision::Col<'_>>,joints:Option<&'static [u8]>,now:&ButtonState,before:&ButtonState,link:&mut player::Player,flags:&mut save::ActiveSceneFlags,
    save:&mut save::SaveContext,    cur_room:usize,tour:&mut usize,hook_room:&mut Option<i8>){
    let Some(trn)=joints.and_then(transitions::Trn::new) else{return};
    // R1 is the shield: with `scrubtest` the tour is on R2.
    #[cfg(feature = "scrubtest")] const TOUR:u16=button::R2;
    #[cfg(not(feature = "scrubtest"))] const TOUR:u16=button::R1;
    // With a Deku Stick in hand R kneels (it is not a door crossing): the kneel-burn journey needs it.
    // DOWN released (chest room builds; held, the D-pad is the stick pulled back and turns Link from the door): crossing 12, door 6 into room 10.
    // The press is kept in OOT_TEST_HOOK[1] until the release is read: a journey holds DOWN until that word says the press was read.
    // SAFETY: single-threaded; the journeys only read this word.
    let hook=unsafe{&mut *core::ptr::addr_of_mut!(OOT_TEST_HOOK)};
    if cfg!(feature="chestroom")&&now.is_held(button::DOWN)&&!before.is_held(button::DOWN){hook[1]=1;}
    let to_room10=hook[1]==1&&!now.is_held(button::DOWN);
    if to_room10{hook[1]=0;}
    // UP released (chest room builds; kept as 3 until the release, like DOWN): crossing 14, door 7 (rooms 7 and 6) on its room 7 side.
    if cfg!(feature="chestroom")&&now.is_held(button::UP)&&!before.is_held(button::UP){hook[1]=3;}
    let to_room7=hook[1]==3&&!now.is_held(button::UP);
    if to_room7{hook[1]=0;}
    // LEFT released (kept as 5 until the release, like DOWN): outside room 2, Link before door 5 on its room 2 side; in room 2, facing the
    // hanging ladder as RIGHT sets him but 160 units out and with no seed, so room 2's Elf_Msg2 spot over the ladder (-1065, 590, 1074) lives
    // and is on screen (journey-deku-elf-msg2): from the ladder's foot it is 310 up and projects far above Attention_ActorOnScreen's y > -160.
    if now.is_held(button::LEFT)&&!before.is_held(button::LEFT){hook[1]=5;}
    let left=hook[1]==5&&!now.is_held(button::LEFT);
    if left{hook[1]=0;}
    if left&&cur_room==2{ladder_foot(link,160);}
    let left=left&&cur_room!=2;
    if (left||to_room10||to_room7||now.is_held(TOUR)&&!before.is_held(TOUR))&&!unsafe{(*core::ptr::addr_of!(HELD_ITEMS)).stick.out}{
        #[cfg(feature="scrubroom9")] { *tour=9; }
        // 10 and 11 alternate: room 2 side of door 5, then room 1 side.
        #[cfg(feature="chestroom")] { *tour=if to_room7{14}else if to_room10{12}else if *tour>=10&&*tour&1==1{11}else{10}; }
        if left{*tour=10;}
        if let Some(e)=trn.entries().iter().filter(|e|e.id==0x2e).nth(*tour/2){
            let back=*tour&1!=0;
            let yaw=if back{e.rot_y.wrapping_add(0x8000u16 as i16)}else{e.rot_y};
            let d=if back{40}else{-40};
            let p=[e.pos_x as i32+d*fixed::sin(e.rot_y)/fixed::ONE,e.pos_y as i32,e.pos_z as i32+d*fixed::cos(e.rot_y)/fixed::ONE];
            link.set_pos_units(p);
            link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
            // A player walks up to a door with the camera behind him: the camera left in the room the hook took Link from would put the
            // door camera's eye (Camera_Special9 holds it, then offsets it from the stale at point) anywhere, a wall or Link's head included.
            unsafe{CAM_RESET=Some((p,yaw));}
            *hook_room=Some(if back{e.back_room}else{e.front_room});
        }
        *tour+=1;
        hook[0]=*tour as u32;
    }
    // RIGHT released in room 4 (kept as 6 until the release): a seed's hit through the item hit pass on the eye switch over the door to
    // room 5 (Obj_Switch 0x0412 at -314, -759, 960, facing +x), arriving from in front of it as a Slingshot seed would.
    if cur_room==4{
        if now.is_held(button::RIGHT)&&!before.is_held(button::RIGHT){hook[1]=6;}
        if hook[1]==6&&!now.is_held(button::RIGHT){
            hook[1]=0;
            let _=unsafe{(*core::ptr::addr_of_mut!(HELD_ITEMS)).hits.stage_at(item_hits::Attack{from:[-274,-759,960],to:[-314,-759,960],radius:10,height:20,
                dmg:item_hits::DMG_SLINGSHOT,damage:1,tag:3})};
        }
    }
    #[cfg(feature="diveroom")]
    if now.is_held(button::L1)&&!before.is_held(button::L1){
        // L1: Link afloat (30 under the -900 surface) over room 5's sunken floor switch (Obj_Switch 0x3e00 at -835, -1020, 1264), facing north.
        link.set_pos_units([-835,-930,1264]);
        link.yaw=0;link.shape_yaw=0;link.speed_xz=0;link.vel_y=0;
        unsafe{CAM_RESET=Some(([-835,-930,1264],0));}
    }
    #[cfg(feature="chestroom")]
    if now.is_held(button::R2)&&!before.is_held(button::R2){
        // R2: 38 units in front of the room's chest, facing it: room 2's Slingshot chest (En_Box 00a1 at -1391, 480, 1391, yaw -8192), the lobby's
        // Map chest (0823 at 333, 360, 253, yaw 8374), room 10's Compass chest (0802 at -1491, 840, 1, yaw -16384). A second R2 in the same room
        // goes to its small chest: room 2's (5905 at -1108, 656, 1582, yaw 8192), room 10's (5906 at -1082, 820, 387, yaw 0); a third back to the big.
        // In room 7 (no chest) R2 sets Link on the floor 38 units south of its first ceiling egg (En_Goma 0008 at -1869, -320, 14), facing north.
        static mut R2_ROOM:(usize,u32)=(usize::MAX,0);
        let small=unsafe{let n=if R2_ROOM.0==cur_room{R2_ROOM.1+1}else{0};R2_ROOM=(cur_room,n);n&1==1};
        let (at,yaw):([i32;3],i16)=match (cur_room,small){(0,_)=>([333,360,253],8374),(7,_)=>([-1869,col.and_then(|c|c.floor_y(-1869,14,-400)).unwrap_or(-760),14],0),(10,false)=>([-1491,840,1],-16384),(10,true)=>([-1082,820,387],0),(_,true)=>([-1108,656,1582],8192),_=>([-1391,480,1391],-8192)};
        let p=[at[0]-38*fixed::sin(yaw)/fixed::ONE,at[1],at[2]-38*fixed::cos(yaw)/fixed::ONE];
        link.set_pos_units(p);
        // The camera starts behind him again (it stays in the old room's walls otherwise).
        unsafe{CAM_RESET=Some((p,yaw));}
        link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
        hook[3]=hook[3].wrapping_add(1);
    }
    // RIGHT released in room 2 (chest room builds; kept in OOT_TEST_HOOK[1] as 2 until the release, like DOWN): a seed's hit on the hanging
    // ladder (Bg_Ydan_Maruta type 1, 0x0051 at -1066, 560, 1066, yaw -0x2000; a standing cylinder through the item hit pass, so the ladder's own
    // code shakes and drops it), and Link on the floor at its foot (y 280) 40 units out, facing its face, the camera behind him.
    #[cfg(feature="chestroom")]
    if cur_room==2{
        if now.is_held(button::RIGHT)&&!before.is_held(button::RIGHT){hook[1]=2;}
        if hook[1]==2&&!now.is_held(button::RIGHT){
            hook[1]=0;
            let _=unsafe{(*core::ptr::addr_of_mut!(HELD_ITEMS)).hits.stage_at(item_hits::Attack{from:[-1066,600,1066],to:[-1066,600,1066],radius:10,height:20,
                dmg:item_hits::DMG_SLINGSHOT,damage:1,tag:3})};
            ladder_foot(link,40);
        }
    }
    // RIGHT released in room 7 (chest room builds; kept as 4 until the release): a seed's hit through the item hit pass on the room's first
    // larva out of its shell (En_Goma takes at least one point from it, EnGoma_UpdateHit), as a shot from Link's slingshot would land.
    #[cfg(feature="chestroom")]
    if cur_room==7{
        if now.is_held(button::RIGHT)&&!before.is_held(button::RIGHT){hook[1]=4;}
        if hook[1]==4&&!now.is_held(button::RIGHT){
            hook[1]=0;
            let larva=unsafe{(*core::ptr::addr_of!(EGGS)).as_deref()}.and_then(|e|e.brood.larvae.iter().flatten().find(|l|!l.egg&&l.health>0).map(|l|l.pos));
            if let Some(p)=larva{
                let at=[p[0].trunc() as i16,(p[1].trunc()+15) as i16,p[2].trunc() as i16];
                let _=unsafe{(*core::ptr::addr_of_mut!(HELD_ITEMS)).hits.stage_at(item_hits::Attack{from:at,to:at,radius:10,height:20,dmg:item_hits::DMG_SLINGSHOT,damage:1,tag:3})};
            }
        }
    }
    #[cfg(feature="chestroom")]
    if now.is_held(button::L1)&&!before.is_held(button::L1){
        // L1: Link on room 2's lower floor (y 280) 64 units south of the climbable wall that leads up to the chest's platform (y 480), facing it.
        link.set_pos_units([-1200,280,1300]);
        link.yaw=0;link.shape_yaw=0;link.speed_xz=0;link.vel_y=0;
        // The camera starts behind him again, so the stick forward is due +z.
        unsafe{CAM_RESET=Some(([-1200,280,1300],0));}
    }
    #[cfg(feature="chestroom")]
    if now.is_held(button::L2)&&!before.is_held(button::L2)&&cur_room==2{
        // L2: Link dropped onto room 2's Obj_Lift (0x012c at -1188, 390, 1190; its top 18 over it), facing the ladder (south-east, 0x6000).
        link.set_pos_units([-1188,420,1190]);
        link.yaw=0x6000;link.shape_yaw=0x6000;link.speed_xz=0;link.vel_y=0;
        unsafe{CAM_RESET=Some(([-1188,420,1190],0x6000));}
    }
    #[cfg(feature="chestroom")]
    if now.is_held(button::L2)&&!before.is_held(button::L2)&&cur_room!=2{
        // L2 outside room 2: Link 40 units in front of room 7's bombable wall (Bg_Breakwall 0x2012 at -2345, -760, -381, yaw 0x2000), facing it
        // (between it and the room's Deku Baba, 81 out), with the room's wall web (Bg_Ydan_Sp 0x1FC8, 166 out) already burnt (its destroyed flag
        // 0x08, as a stick lit at the room's torch leaves it), and room 7 requested like a crossing. Counted in OOT_TEST_HOOK word 3, like R2.
        let (yaw,x,z):(i16,i32,i32)=(-0x6000,-2345+40*fixed::sin(0x2000)/fixed::ONE,-381+40*fixed::cos(0x2000)/fixed::ONE);
        let p=[x,col.and_then(|c|c.floor_y(x,z,-700)).unwrap_or(-760),z];
        let _=flags.set_switch(0x08,true);
        link.set_pos_units(p);
        link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
        unsafe{CAM_RESET=Some((p,yaw));}
        *hook_room=Some(7);
        hook[3]=hook[3].wrapping_add(1);
    }
    #[cfg(feature="torchtest")]
    if now.is_held(button::L1)&&!before.is_held(button::L1){
        // L1: Link 130 units from room 3's floor web (-635, -820, 0) on the first side with floor at its height, facing it, with a stick burning (210 ticks).
        // With the real Deku Stick out (an `itemtest` build) Link is set on the web's middle at its floor (10 below the actor: no fall, no landing crouch that would dip the stick into its reach): R kneels him over it.
        if unsafe{(*core::ptr::addr_of!(HELD_ITEMS)).stick.out}{
            link.set_pos_units([-635,-830,0]);
            link.yaw=16384;link.shape_yaw=16384;link.speed_xz=0;link.vel_y=0;
        } else if let Some(col)=col{
            for (dx,dz) in [(130,0),(-130,0),(0,130),(0,-130)]{
                let (x,z)=(-635+dx,dz);
                if col.floor_y(x,z,-780).map_or(false,|y|(y+820).abs()<=12){
                    link.set_pos_units([x,-820,z]);
                    let yaw=fixed::yaw_of(-dx,-dz);
                    link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
                    unsafe{TEST_TIP_Y=-10;(*core::ptr::addr_of_mut!(HELD_ITEMS)).hits.set_stick(None,210);}
                    break;
                }
            }
        }
    }
    #[cfg(feature="torchtest")]
    if now.is_held(button::R2)&&!before.is_held(button::R2){
        // R2: Link 60 units from the first torch of the room on the first side that has floor at the torch's height, facing it.
        if let (Some(t),Some(col))=(unsafe{(*core::ptr::addr_of!(PUZZLES)).torches[0]},col){
            // The side whose floor is nearest the torch's own height (a stick lit from the idle pose reaches the flame only from the torch's floor).
            let mut best:Option<(i32,i32,i32)>=None;
            for (dx,dz) in [(0,-60),(60,0),(-60,0),(0,60)]{
                let (x,z)=(t.pos[0]+dx,t.pos[2]+dz);
                if let Some(fy)=col.floor_y(x,z,t.pos[1]+40).filter(|y|(0..=70).contains(&(t.pos[1]-y))){
                    if best.map_or(true,|b|fy>b.2){best=Some((dx,dz,fy));}
                }
            }
            if let Some((dx,dz,fy))=best{
                link.set_pos_units([t.pos[0]+dx,fy,t.pos[2]+dz]);
                unsafe{TEST_TIP_Y=t.pos[1]+67-fy;}
                let yaw=fixed::yaw_of(-dx,-dz);
                link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
            }
        }
    }
    #[cfg(feature="torchtest")]
    if now.is_held(button::L2)&&!before.is_held(button::L2){
        // L2: Link at the golden torch (the one a room's switch lights), on its floor, facing east with the idle stick's tip (24 ahead, 13 to his left, 66 up) on the flame:
        // the walk to the switch is the pad's, the last metres are placed because the host's rehearsal of an approach ends a few units off the in-game one.
        if let Some(t)=unsafe{(*core::ptr::addr_of!(PUZZLES)).torches.iter().flatten().find(|t|(t.params>>12)==0).copied()}{
            link.set_pos_units([t.pos[0]-24,t.pos[1],t.pos[2]+13]);
            #[cfg(feature="walkgear")]
            unsafe { CAM_RESET = Some((link.pos_units(), 16384)); }
            let yaw=fixed::yaw_of(1,0);
            link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
        }
    }
    #[cfg(all(feature="torchtest",feature="doortest"))]
    if now.is_held(button::SELECT)&&!before.is_held(button::SELECT){
        // SELECT: Link on room 3's west ring 60 units west of the push block (-605,-820,-290), facing east (+x), the camera behind him.
        link.set_pos_units([-665,-820,-290]);
        link.yaw=16384;link.shape_yaw=16384;link.speed_xz=0;link.vel_y=0;
        unsafe{CAM_RESET=Some(([-665,-820,-290],16384));}
    }
    // The combined torch and combat harness needs Square for the real sword.
    #[cfg(all(feature="torchtest", not(feature="walkgear")))]
    if now.is_held(button::SQUARE)&&!before.is_held(button::SQUARE){
        // SQUARE: Link where the lobby web's fall leaves him, on the pool bed of room 3 (the port has no swimming: he stands on the bed), facing north.
        // (The floor query would miss: the collision cache only holds the polygons near Link. The bed is at y -940 at the middle of the room.)
        {
            link.set_pos_units([0,-930,0]);
            let yaw=fixed::yaw_of(0,-1);
            link.yaw=yaw;link.shape_yaw=yaw;link.speed_xz=0;link.vel_y=0;
        }
    }
    // The door tour keeps the New Game save as it is: a build that tests the items in the tree gives the pack once.
    #[cfg(all(feature="itemtest",feature="doortest"))]
    if save.inventory.items[0]!=0{
        save.inventory.items[0]=0;save.inventory.items[1]=1;save.inventory.items[6]=6;
        save.inventory.ammo[0]=5;save.inventory.ammo[1]=12;save.inventory.ammo[6]=30;
        save.inventory.upgrades|=(1<<17)|(1<<20)|(1<<14);
        // The nut on C-left and the stick on C-down, as the pause menu's item page would put them (that flow is not driven in the door tour builds).
        c_items::assign(&mut save.equipment.button_items,&mut save.equipment.c_button_slots,0,1);
        c_items::assign(&mut save.equipment.button_items,&mut save.equipment.c_button_slots,1,0);
    }
    let _=&save;
    if now.is_held(button::SELECT)&&!before.is_held(button::SELECT){
        let _=flags.set_clear(cur_room as u8,true);
        for e in trn.entries().iter().filter(|e|e.id==0x2e&&(e.front_room as usize==cur_room||e.back_room as usize==cur_room)){
            let _=flags.set_switch((e.params&0x3f) as u8,true);
        }
        hook[2]=hook[2].wrapping_add(1);
    }
}

/// The Door owner's tick, out of line so the Player phase closure that calls it stays the size it had without doors (the hot functions
/// after it keep their addresses and the instruction cache its conflicts). Called only inside a lease that binds `DOOR_RUN`.
#[inline(never)]
fn door_tick(set:&mut tree_door::Set,walk:&mut Option<tree_door::Walk>,link:&mut player::Player,cam:&mut followcam::FollowCam,
    model:&skeleton::Skm<'_>,flags:&save::ActiveSceneFlags,accept:bool,surprised:bool)->tree_door::Out{
    scene_actors::calls::oot_door_call_run(tree_door::Op::Tick{set,walk,link,cam,model,flags,accept,surprised})
}

/// The Dungeon, Skulltula and Skullwalltula owners' actors of one Deku Tree room, built from its placements once the pool holds
/// them (scene load, or a room change after `request_original_room`): the floor web (Bg_Ydan_Sp, room 0 only: the other rooms'
/// 000f placements are other Bg_Ydan_Sp types), the Deku Babas (En_Dekubaba 0055, params 0), the Skulltulas (En_St 0037) and
/// the Skullwalltulas (En_Sw 0095, params 0), in this order inside ONE lease: the owners are admitted one after another first
/// (the install order decides which free gap of the code window each takes, layout.rs).
/// Run one step of a scene's actor construction in a frame of its own. The step's frame holds the
/// value its owner returns (a few KB each); outlined, the steps' frames follow one another instead of
/// piling up in the caller's, which keeps the Deku Tree's room entry off the deepest stack path of the
/// game (the stack there is what the end of the static data has to stay clear of).
/// The `torchtest` stand-in for Link's Deku Stick (oot-items' stick replaces it): the tip is 35 units in front of Link at 67 above his feet, and a
/// stick lit at a torch burns 210 ticks (`STICK_LIT`), counted down here.
/// Height of the stand-in stick's tip above Link's feet: 67 by default, -10 once L1 has set him down at the floor web (the web is reached by a tip 0..50 above web height minus 50, so at or just below the web's own height).
#[cfg(feature="torchtest")]
static mut TEST_TIP_Y:i32=67;
#[cfg(feature="torchtest")]
#[inline(never)]
unsafe fn torch_test_stick(link:&player::Player){
    // A real stick in Link's hand (the C button, an `itemtest` build) is the stick; the stand-in only serves builds that have none.
    if (*core::ptr::addr_of!(HELD_ITEMS)).stick.out{return;}
    let held=&mut *core::ptr::addr_of_mut!(HELD_ITEMS);
    let hits=&mut held.hits;
    let p=link.pos_units();
    let yaw=link.shape_yaw;
    let tip=[p[0]+35*fixed::sin(yaw)/fixed::ONE,p[1]+TEST_TIP_Y,p[2]+35*fixed::cos(yaw)/fixed::ONE];
    let burn=hits.stick_burn();
    let burn=if burn>0{burn-1}else{0};
    // The items update takes its burn timer from `stick.burn` each tick, so the stand-in keeps that in step.
    held.stick.burn=burn;
    hits.set_stick(Some(tip),burn);
}

/// The puzzle actors' draw (Door owner), out of line like `puzzle_tick`: the torches of the room, if it has any. Called inside the lease that binds `DOOR_RUN`.
#[inline(never)]
#[optimize(size)]
fn puzzle_draw(objects:&gameplay_objects::Models,camera:&Mat3I16,camera_t:[i32;3],camera_yaw:i16,puzzles:bool){
    unsafe{
        if let (Some(torch),Some(flame),true)=(objects.torch.as_ref(),objects.flame.as_ref(),PUZZLES.torches[0].is_some()){
        let (golden,timed)=(room_model(objects,chest_site::RoomModel::GoldenTorch),room_model(objects,chest_site::RoomModel::TimedTorch));
        let args=puzzle_world::DrawArgs{torch,torch_slots:vram::actor_model_slots(vram::ACTOR_MODEL_TORCH),flame,flame_slots:vram::actor_model_slots(vram::ACTOR_MODEL_FLAME),
            golden:golden.as_ref().map(|(m,k)|(m,vram::room_model_slots(*k))),timed:timed.as_ref().map(|(m,k)|(m,vram::room_model_slots(*k))),camera,camera_t,camera_yaw};
        scene_actors::calls::oot_door_call_run(tree_door::Op::Puzzle(puzzle_world::Op::Draw{set:&*core::ptr::addr_of!(PUZZLES),args:&args}));
        }
        // The Puzzles owner's actors (the switches) draw in the same lease.
        if let (Some(switch),true)=(objects.switch.as_ref(),puzzles&&ROOM_PUZZLES.any()){
            let (eye,wall)=(vram::eye_model(),room_model(objects,chest_site::RoomModel::BombableWall));
            let args=room_puzzles::DrawArgs{switch,switch_slots:vram::actor_model_slots(vram::ACTOR_MODEL_SWITCH),web:objects.web_wall.as_ref().map(|m|(m,vram::actor_model_slots(vram::ACTOR_MODEL_WEB_WALL))),block:objects.pushblock_ref().map(|m|(m,vram::actor_model_slots(vram::ACTOR_MODEL_PUSHBLOCK))),wall:wall.as_ref().map(|(m,k)|(m,vram::room_model_slots(*k))),eye:eye.as_ref().map(|m|(m,vram::eye_slots())),camera,camera_t};
            scene_actors::calls::oot_puzzles_call_run(room_puzzles::Op::Draw{set:&*core::ptr::addr_of!(ROOM_PUZZLES),args:&args});
        }
        if (*core::ptr::addr_of!(ROOM_ACTORS)).any(){room_draw(objects,camera,camera_t);}
    }
}

/// The Room owner's tick (inside the puzzles' lease, which binds `ROOM_RUN` whenever the owner is installed), and the knock-back it asks of Link
/// (`Actor_SetPlayerKnockbackLargeNoDamage`: thrown along the actor's yaw, up and off his feet, into the knockdown; `player_hit` takes it next update).
#[inline(never)]
#[optimize(size)]
fn room_tick(flags:&mut save::ActiveSceneFlags,link:&mut player::Player,col:Option<&collision::Col<'_>>,scripted:bool){
    let mut knock=None;
    let me=room_puzzles::Link{pos:link.pos_units(),grounded:link.on_ground,floor_actor:link.background_floor.map(|hit|hit.actor),push:room_puzzles::Push::NONE,scripted};
    unsafe{scene_actors::calls::oot_room_call_run(room_actors::Op::Tick{set:&mut *core::ptr::addr_of_mut!(ROOM_ACTORS),flags,link:me,col,knock:&mut knock});}
    if let (Some(k),false)=(knock,scripted){unsafe{ROOM_KNOCK=Some(k);}}
}
/// A room actor's knockback this tick (`room_tick`), handed to the Player's hurt state where run_game holds it.
static mut ROOM_KNOCK:Option<room_actors::Knock>=None;

/// The dive bank, when Link's clip is one of its (`player::dive::DIVE_CLIP`).
fn dive_bank(objects:&gameplay_objects::Models,link:&player::Player)->Option<skeleton::Skm<'static>>{
    if link.anim.anim&player::dive::DIVE_CLIP==0{return None;}
    objects.dive_bank(unsafe{OOT_TREE_ROOM} as u8)
}

/// The Room owner's draw (in the draws' lease).
#[inline(never)]
#[optimize(size)]
fn room_draw(objects:&gameplay_objects::Models,camera:&Mat3I16,camera_t:[i32;3]){
    let room=unsafe{OOT_TREE_ROOM} as u8;
    let mut models:[Option<(chest_site::RoomModel,Prm<'static>,&'static [vram::TexSlot])>;vram::ROOM_MODELS]=[None,None,None,None];
    for (k,kind) in chest_site::room_models(room).iter().enumerate().take(vram::ROOM_MODELS){
        models[k]=objects.room_kit_chunk(chest_site::room_model_part(room,k)).and_then(Prm::new).map(|p|(*kind,p,vram::room_model_slots(k)));
    }
    let args=room_actors::DrawArgs{models:&models,camera,camera_t};
    unsafe{scene_actors::calls::oot_room_call_run(room_actors::Op::Draw{set:&*core::ptr::addr_of!(ROOM_ACTORS),args:&args});}
}

/// A model of the current room's bundle (`chest_site::room_models`) and its slot-set index, when the room kit holds it.
fn room_model(objects:&gameplay_objects::Models,model:chest_site::RoomModel)->Option<(Prm<'static>,usize)>{
    let room=unsafe{OOT_TREE_ROOM} as u8;
    let k=chest_site::room_model_index(room,model)?;
    objects.room_kit_chunk(chest_site::room_model_part(room,k)).and_then(Prm::new).map(|m|(m,k))
}

/// The puzzle actors' tick (Door owner), out of line like `door_tick`. called only inside a lease that binds `DOOR_RUN`.
/// `owners` carries the Dyna boxes of the room's puzzle actors (the pool in `dyna_pool.rs`).
#[inline(never)]
#[optimize(size)]
fn puzzle_tick(flags:&mut save::ActiveSceneFlags,link:&mut player::Player,puzzles:bool,owners:&mut dyna_owners::Owners<'_>,col:Option<&collision::Col<'_>>,scripted:bool){
    unsafe{
        if (*core::ptr::addr_of!(ROOM_ACTORS)).any(){room_tick(flags,link,col,scripted);}
        // DynaPoly_SetPlayerOnTop: only a Link on the ground (BGCHECKFLAG_GROUND) is on top of a plate; the floor under a swimmer is not.
        if puzzles&&(ROOM_PUZZLES.any()||(*core::ptr::addr_of!(ROOM_ACTORS)).any()||dyna_pool::chest_requested()){let mut shove=[0i32;2];scene_actors::calls::oot_puzzles_call_run(room_puzzles::Op::Tick{set:&mut *core::ptr::addr_of_mut!(ROOM_PUZZLES),flags:&mut *flags,link:room_puzzles::Link{pos:link.pos_units(),grounded:link.on_ground,floor_actor:link.background_floor.filter(|_|link.on_ground).map(|hit|hit.actor),push:block_push(link),scripted},hits:&mut (*core::ptr::addr_of_mut!(HELD_ITEMS)).hits,owners,col,shove:&mut shove,room:&mut *core::ptr::addr_of_mut!(ROOM_ACTORS)});if shove!=[0;2]{link.shove(shove[0],shove[1]);}}
        let _=scene_actors::calls::oot_door_call_run(tree_door::Op::Puzzle(puzzle_world::Op::Tick{set:&mut *core::ptr::addr_of_mut!(PUZZLES),hits:&mut (*core::ptr::addr_of_mut!(HELD_ITEMS)).hits,flags,link}));
        // The items update runs after the actors and takes the burn timer from `stick.burn`: hand it what the torches did to the stick.
        let held=&mut *core::ptr::addr_of_mut!(HELD_ITEMS);
        held.stick.burn=held.hits.stick_burn();
        // Free-clock route B reads words 4..=10 and 14..=15. Keep the other counters on gatelock.
        #[cfg(any(feature = "gatelock", feature = "routecheck"))]
        {
            #[cfg(feature = "gatelock")]
            {
                let set=&*core::ptr::addr_of!(PUZZLES);
                OOT_PUZZLE_STATE[0]=i32::from(set.lit_mask);OOT_PUZZLE_STATE[1]=i32::from(held.hits.stick_burn());
                OOT_PUZZLE_STATE[2]=i32::from(set.ignitions);
                OOT_PUZZLE_STATE[3]=set.torches[0].map_or(0,|t|t.pos[1]);
            }
            OOT_PUZZLE_STATE[4]=i32::from((*core::ptr::addr_of!(ROOM_PUZZLES)).down_mask());
            OOT_PUZZLE_STATE[5]=i32::from(flags.switch(2)==Ok(true));
            OOT_PUZZLE_STATE[6]=i32::from((*core::ptr::addr_of!(ROOM_PUZZLES)).webs_live());
            {
                let block=(*core::ptr::addr_of!(ROOM_PUZZLES)).block_state();
                OOT_PUZZLE_STATE[7]=block[0];OOT_PUZZLE_STATE[8]=block[1];OOT_PUZZLE_STATE[9]=block[2];OOT_PUZZLE_STATE[10]=block[3];
            }
            #[cfg(feature = "gatelock")]
            {
                OOT_PUZZLE_STATE[11]=i32::from(flags.switch(16)==Ok(true));OOT_PUZZLE_STATE[12]=i32::from((*core::ptr::addr_of!(ROOM_PUZZLES)).walls_standing());OOT_PUZZLE_STATE[13]=i32::from(flags.switch(0x12)==Ok(true));
            }
            {let ra=&*core::ptr::addr_of!(ROOM_ACTORS);OOT_PUZZLE_STATE[14]=ra.hasi[..usize::from(ra.hasi_count)].iter().find(|h|h.kind==room_actors::WATER_BLOCK).map_or(0,|h|h.at[0]);OOT_PUZZLE_STATE[15]=ra.water_y;}
        }
        #[cfg(any(feature = "gatelock", feature = "routecheck"))]
        {
            let room=&*core::ptr::addr_of!(ROOM_ACTORS);
            OOT_ROOM_ACTOR_STATE=[i32::from(room.ladder.phase)|i32::from(room.ladder.live)<<8,room.ladder.pos[1],
                i32::from(room.lift.phase)|i32::from(room.lift.live)<<8,room.lift.pos[1]>>8,dyna_pool::used() as i32,i32::from(flags.switch(0x14)==Ok(true))];
        }
    }
}
#[inline(never)]
fn outlined_step(step:&mut dyn FnMut()->bool)->bool{step()}
#[inline(never)]
#[optimize(size)]
fn construct_tree_room(code:&mut scene_actors::consumer::Consumer,pool:&mut actors::ActorSystem,owners:&mut dyna_owners::Owners<'_>,
    objects:&gameplay_objects::Models,placements:&actors::Oact<'_>,room:u8,flags:&save::ActiveSceneFlags,col:Option<&collision::Col<'_>>,
    web:&mut Option<web_world::World>,babas:&mut Option<dekubaba_world::World>,stalls:&mut Option<skulltula_world::World>,
    walls:&mut Option<skullwall_world::World>,doors:&mut tree_door::Set,joints:&[u8],withered:&mut Option<karebaba_actor::World>)->Result<(),scene_actors::admission::Error>{
    let format=||scene_actors::admission::Error::from(loader::LoadError::Format);
    let (Some(baba_model),Some(stalker_model))=(objects.baba_model.as_ref(),objects.mido_skm.as_ref()) else{return Err(format());};
    // In the order of their live groups (`layout.rs` rows 5, 8 and 10): it decides where the room owners after them fit.
    code.ensure(scene_actors::admission::Scene::Dungeon)?;
    code.ensure(scene_actors::admission::Scene::Skullwall)?;
    code.ensure(scene_actors::admission::Scene::Skulltula)?;
    code.ensure(scene_actors::admission::Scene::Door)?;
    code.ensure(scene_actors::admission::Scene::Puzzles)?;
    let web_source=placements.entries().iter().copied().find(|e|e.id==0x000f&&e.params>>12==0).zip(objects.web_collision.as_ref());
    let requests=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_WEB_INIT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_INIT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skulltula,selector:scene_actors::calls::SKULLTULA_INIT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skullwall,selector:scene_actors::calls::SKULLWALL_INIT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Door,selector:scene_actors::calls::DOOR_INIT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Door,selector:scene_actors::calls::DOOR_RUN},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Puzzles,selector:scene_actors::calls::PUZZLES_RUN},
    ];
    let built=unsafe{code.call_mixed(&requests,||->bool{
        *web=None;*babas=None;*stalls=None;*walls=None;
        // One outlined call per owner: each returns its whole world by value, and in one frame the four
        // return slots (about 4.6 KB) sat under every owner's own init, on the deepest path the Deku Tree
        // takes (see `outlined_step`).
        if let Some((entry,source))=web_source{
            if !outlined_step(&mut ||match scene_actors::calls::oot_dungeon_call_web_init(pool,owners,entry,room,flags,source){Ok(world)=>{*web=world;true},Err(_)=>false}){return false}
        }
        if !outlined_step(&mut ||match scene_actors::calls::oot_dungeon_call_baba_init(pool,placements,baba_model,room){Ok(world)=>{*babas=Some(world);true},Err(_)=>false}){return false}
        if !outlined_step(&mut ||match scene_actors::calls::oot_skulltula_call_init(&mut *stalls,pool,placements,stalker_model,col,room){Ok(())=>true,Err(_)=>false}){return false}
        if !outlined_step(&mut ||match scene_actors::calls::oot_skullwall_call_init(&mut *walls,pool,placements,stalker_model,col,room){Ok(())=>true,Err(_)=>false}){return false}
        if !outlined_step(&mut ||{let Some(trn)=transitions::Trn::new(joints) else{return false};*doors=scene_actors::calls::oot_door_call_init(&trn,room,flags,doors,Some((unsafe{&mut *core::ptr::addr_of_mut!(PUZZLES)},placements)));true}){return false}
        if !outlined_step(&mut ||{scene_actors::calls::oot_puzzles_call_run(room_puzzles::Op::Init{set:unsafe{&mut *core::ptr::addr_of_mut!(ROOM_PUZZLES)},placements,flags,owners:&mut *owners});true}){return false}
        // The room's Deku scrubs (the Door owner's root): Init also takes the scrubs of the room that is being left.
        // (The door tour's builds teleport Link to the doors: a live scrub's nuts would hit him there, so they run without scrubs unless `scrubtest`.)
        if objects.scrub_bytes.is_some()&&cfg!(not(all(feature="doortest",not(feature="scrubtest")))){
            scene_actors::calls::oot_door_call_run(tree_door::Op::Scrub(hintnuts_world::ScrubOp::Init{pool:&mut *pool,placements,objects,room,scene:hintnuts_world::Scene::DekuTree,flags,seed:0x5c2b_0001}));
        }
        true
    })}?;
    if !built{return Err(format());}
    // The room's Withered Babas (En_Karebaba, rooms 3, 6, 7 and 10): their owner goes in after every other owner of the room (`layout.rs`;
    // room 7's eggs owner, Gohma, is already in: `change_tree_room`).
    if placements.entries().iter().any(|e|e.id==karebaba::ACTOR_ID){
        code.ensure(scene_actors::admission::Scene::Karebaba)?;
        let world=unsafe{code.call(scene_actors::admission::Scene::Karebaba,scene_actors::calls::KAREBABA_INIT,
            ||scene_actors::calls::oot_en_karebaba_call_init(pool,placements,baba_model,room))}?;
        *withered=Some(world.map_err(|_|format())?);
    }
    Ok(())
}

/// The room's placed Gohma eggs (En_Goma params 6 to 9; `EnGoma_Init`): the Gohma owner (installed before the Karebaba owner by
/// `change_tree_room`, `layout.rs` row 10) builds them in `memory`, which the room kit reserved. A room whose eggs do not build plays on without them.
#[inline(never)]
#[optimize(size)]
fn construct_eggs(code:&mut scene_actors::consumer::Consumer,pool:&mut actors::ActorSystem,placements:&actors::Oact<'_>,room:u8,memory:&'static mut [u32]){
    if code.ensure(scene_actors::admission::Scene::Eggs).is_err(){return;}
    let slot=unsafe{&mut *core::ptr::addr_of_mut!(EGGS)};
    scoped_actor!(code,Eggs,EGGS_RUN,oot_eggs_call_run(goma_eggs::EggsOp::Init{slot,memory,pool,placements,room,seed:0x60a5_0007}));
}

/// The placed eggs' tick (inside the actor-update lease, which binds EGGS_RUN and FOREST_SPAWN_CURRENCY): the item hit table's last pass
/// and the next one's shapes, as the Skullwalltulas', and a dead larva's `Item_DropCollectibleRandom(TABLE_3)` in the Forest owner.
#[inline(never)]
#[optimize(size)]
fn eggs_tick(pool:&mut actors::ActorSystem,objects:&gameplay_objects::Models,col:Option<&collision::Col<'_>>,link:&player::Player,melee:bool,
    flags:&mut save::ActiveSceneFlags,save:&save::SaveContext,random:&mut collectible::Random){
    let Some(eggs)=(unsafe{(*core::ptr::addr_of_mut!(EGGS)).as_deref_mut()}) else{return};
    let Some(model)=egg_set(objects).0 else{return};
    // SAFETY: the item hit table is only touched by the phases of this loop, one at a time.
    let hits=unsafe{&mut (*core::ptr::addr_of_mut!(HELD_ITEMS)).hits};
    let out=scene_actors::calls::oot_eggs_call_run(goma_eggs::EggsOp::Tick{eggs,pool:&mut *pool,col,link,model:&model,melee,hits,flags});
    if let Some((pos,index))=out.drop{
        if let collectible::Selection::Items(drop)=collectible::table_drop(3,index,&drop_context(save)){
            if scene_actors::calls::oot_forest_call_spawn_currency(pool,drop,pos,random).is_err(){telemetry::dprint("ACT unsupported collectible\n");}
        }
    }
}

/// The larva skeleton, the egg and the shell fragment of the room kit's eggs' set (`chest_site::eggs_part`).
#[optimize(size)]
fn egg_set(objects:&gameplay_objects::Models)->(Option<skeleton::Skm<'static>>,Option<Prm<'static>>,Option<Prm<'static>>){
    let Some(at)=chest_site::eggs_part(unsafe{OOT_TREE_ROOM} as u8) else{return (None,None,None)};
    (objects.room_kit_chunk(at).and_then(skeleton::Skm::new),objects.room_kit_chunk(at+1).and_then(Prm::new),objects.room_kit_chunk(at+2).and_then(Prm::new))
}

/// The blade quads of one tick against the placed eggs' larvae (inside the sword-hit lease).
#[inline(never)]
#[optimize(size)]
fn eggs_sword(quads:&[Option<sword_collision::Quad>;2])->bool{
    let Some(eggs)=(unsafe{(*core::ptr::addr_of_mut!(EGGS)).as_deref_mut()}) else{return false};
    scene_actors::calls::oot_eggs_call_run(goma_eggs::EggsOp::Sword{eggs,quads}).alive
}

/// The placed eggs' larvae against Link (inside the actor-update lease).
#[inline(never)]
#[optimize(size)]
fn eggs_contacts(frame:shield_collision::Frame,link:&mut player::Player,guard:&mut shield_guard::Guard,hurt:&mut player_hit::Hurt){
    let Some(eggs)=(unsafe{(*core::ptr::addr_of_mut!(EGGS)).as_deref_mut()}) else{return};
    let _=scene_actors::calls::oot_eggs_call_run(goma_eggs::EggsOp::Contacts{eggs,frame,player:link,guard,hurt});
}

/// The placed eggs, their larvae and the fragments (in the draws' lease), with the room model slot sets their textures went to.
#[inline(never)]
#[optimize(size)]
fn eggs_draw(objects:&gameplay_objects::Models,camera:&Mat3I16,camera_t:[i32;3]){
    let Some(eggs)=(unsafe{(*core::ptr::addr_of!(EGGS)).as_deref()}) else{return};
    let (larva,egg,fragment)=egg_set(objects);
    let base=chest_site::eggs_slots(unsafe{OOT_TREE_ROOM} as u8);let slots=[vram::room_model_slots(base),vram::room_model_slots(base+1),vram::room_model_slots(base+2)];
    unsafe{scene_actors::calls::oot_eggs_call_run(goma_eggs::EggsOp::Draw{eggs,pose:&mut *core::ptr::addr_of_mut!(POSE),camera,camera_t,larva:larva.as_ref(),egg:egg.as_ref(),fragment:fragment.as_ref(),slots});}
}

/// Link crossed into Deku Tree room `dest`: the room streams into the bundle's room slot under the last finished frame, the old room's
/// native actors take their Destroy, the pool swaps the placements of the two rooms (z_room Room_RequestNewRoom, finished
/// by the next update) and the new room's owners build their actors.
#[inline(never)]
#[optimize(size)]
fn change_tree_room(dest:usize,fb:&mut FrameBuffer,code:&mut scene_actors::consumer::Consumer,pool:&mut actors::ActorSystem,
    owners:&mut dyna_owners::Owners<'_>,objects:&mut gameplay_objects::Models,link:&mut player::Player,flags:&mut save::ActiveSceneFlags,
    col:Option<&collision::Col<'_>>,slot:&mut [u32],rooms:&mut [Option<&'static [u8]>;3],prm:&mut scene_bundle::ScenePrm,
    web:&mut Option<web_world::World>,babas:&mut Option<dekubaba_world::World>,stalls:&mut Option<skulltula_world::World>,
    walls:&mut Option<skullwall_world::World>,doors:&mut tree_door::Set,
    chest:&mut box_actor::Chests,light:&mut Option<scene_actors::treasure_light_profile::World>,withered:&mut Option<karebaba_actor::World>,save:&mut save::SaveContext,from:usize){
    let started=vbl::count();
    // The last finished frame stays on screen while the room streams (no black frame): the GPU only finishes what it was given, so
    // the old room's mesh in the slot is no longer read when the new one overwrites it.
    // Map_InitRoomData records physical rooms. Map_Update below samples the floor
    // after placement, since Link can still have the outgoing scene's Y here.
    save.visit_map(0,from as u8,u8::MAX);save.visit_map(0,dest as u8,u8::MAX);
    room::flush_wait();gpu_draw_sync();
    destroy_web(code,web,babas,stalls,walls,pool,owners,link);
    if retire_native_babas(code,withered,pool).is_err(){loop{}}
    prm.clear();
    // The old room's chest and its kit go first (nothing above the kit may be loaded when it is released); the new room's kit is admitted once its
    // mesh is set up and BEFORE its actor list is loaded, so releasing the list's mark leaves the kit alone.
    if retire_native_chest(code,light,objects,chest,pool,owners,link).is_err(){loop{}}
    unsafe{(*core::ptr::addr_of_mut!(ROOM_ACTORS)).clear_room();}
    if code.contains(scene_actors::admission::Scene::Dive)&&unsafe{code.retire(scene_actors::admission::Scene::Dive)}.is_err(){loop{}}
    if code.contains(scene_actors::admission::Scene::Room)&&unsafe{code.retire(scene_actors::admission::Scene::Room)}.is_err(){loop{}}
    // The room's actor list is read once: the peek keeps a copy (a list over 1 KB is read again below, after the kit).
    let mut kept_list=[0u32;256];let mut kept_bytes=0usize;
    // A room with its own bundle (`chest_site::list_bundle`): its actor list chunk is the bundle, read once as the room kit (the list is part 0).
    let bundle=chest_site::list_bundle(dest as u8);
    // A chest room's Room owner goes in with the chest's owners (`admit_tree_chest`, the order of their live group); room 5's here.
    // The room has to come: only the placed eggs may stay away (`construct_eggs`).
    loader::require(true);
    if chest_site::room_actors(dest as u8)&&chest_site::list_bundle(dest as u8)&&ensure_live(code,objects,scene_actors::admission::Scene::Room).is_err(){loop{}}
    if chest_site::dive_part(dest as u8).is_some()&&ensure_live(code,objects,scene_actors::admission::Scene::Dive).is_err(){loop{}}
    // The renderer and actors have retired the outgoing mesh. Use its slot for
    // this one read, before the next mesh claims it. The kit keeps no slot views.
    if bundle { rooms[0] = None; }
    if bundle&&(!door_op(code,tree_door::Op::Kit{scratch:Some(&mut *slot),models:&mut *objects,#[cfg(feature="slotkit")] tail:None,bundle:Some((CHUNK_YDAN_ACTORS+dest as u32,chest_site::room_parts(dest as u8)))})||!objects.room_kit_ready()){loop{}}
    let chest_params=if !bundle{tree_chest_params(code,dest,&mut kept_list,&mut kept_bytes)}else{None};
    // The mesh and tables into the slot, the textures straight into VRAM (`room_stream`).
    #[cfg(feature="slotkit")] let mut kit_tail=None;
    let mut mesh=None;
    if !door_op(code,tree_door::Op::Room{#[cfg(feature="slotkit")] tail:&mut kit_tail,id:if dest==0{48}else{CHUNK_YDAN_ROOM+dest as u32},slot,out:&mut mesh}){loop{}}
    let Some(p)=mesh.and_then(Prm::new) else{loop{}};
    rooms[0]=mesh;
    room::forget_room_caches();
    texanim::setup(&p,fb);
    *prm=scene_bundle::ScenePrm::live(p);
    if let Some(params)=chest_params{
        // The Withered Babas' owner goes in before the chest's owners (`layout.rs` row 5: about 14 KB less workspace than after them).
        if chest_site::withered_babas(dest as u8)&&code.ensure(scene_actors::admission::Scene::Karebaba).is_err(){loop{}}
        if admit_tree_chest(code,objects,params,chest_site::room_actors(dest as u8),#[cfg(feature="slotkit")] kit_tail).is_err(){loop{}}
    }
    // The placed eggs' world sits on top of the kit and leaves with it (`room_kit_reserve`).
    let egg_memory=if chest_site::eggs_part(dest as u8).is_some(){objects.room_kit_reserve(goma_eggs::EGGS_WORDS)}else{None};
    let mark=loader::mark();
    // SAFETY: `kept_bytes` of `kept_list` were written by the peek as bytes; the buffer outlives the placements.
    let kept=unsafe{core::slice::from_raw_parts(kept_list.as_ptr().cast::<u8>(),kept_bytes)};
    let list=if dest==0{Some(YDAN_ACT_BLOB)}else if bundle{objects.room_kit_chunk(0)}else if kept_bytes!=0{Some(kept)}else{loader::load_result(CHUNK_YDAN_ACTORS+dest as u32).ok()};
    let Some(placements)=list.and_then(actors::Oact::new) else{loop{}};
    // Room 7's Eggs owner goes in before the Withered Babas' Karebaba owner (`layout.rs` row 10). A failed install here is retried,
    // and handled, by `construct_eggs`.
    if egg_memory.is_some(){loader::require(false);let _=code.ensure(scene_actors::admission::Scene::Eggs);loader::require(true);}
    if scoped_actor!(code,Forest,FOREST_ENTER_ROOM,oot_forest_call_enter_room(pool,dest as u8,col,Some(&placements),flags,false)).is_err()
      ||construct_tree_room(code,pool,owners,objects,&placements,dest as u8,flags,col,web,babas,stalls,walls,doors,rooms[1].unwrap_or(&[]),withered).is_err(){
        loop{}
    }
    loader::require(false);
    if let Some(memory)=egg_memory{construct_eggs(code,pool,&placements,dest as u8,memory);}
    // The Room owner's actors, after the Puzzles Init (which released the room's boxes).
    if code.contains(scene_actors::admission::Scene::Room)&&!unsafe{code.call(scene_actors::admission::Scene::Room,scene_actors::calls::ROOM_RUN,||scene_actors::calls::oot_room_call_run(room_actors::Op::Init{set:&mut *core::ptr::addr_of_mut!(ROOM_ACTORS),placements:&placements,flags:&*flags,col}))}.is_ok(){loop{}}
    if chest_params.is_some(){tree_chest_init(code,pool,owners,objects,&placements,dest as u8,flags,chest,false);}
    loader::release(mark);
    music::tree_room(dest as u8);
    unsafe{OOT_TREE_ROOM=dest as u32;OOT_TREE_ROOM_VBLANKS=vbl::count().wrapping_sub(started);}
}

mod collectible;
mod sword_collision;
mod sword_material;
mod skm_material;
mod skybox;
mod panorama; mod house_view; mod lightning;
mod shield_material;
mod shield;
mod shield_guard;
#[cfg(feature = "moving-guard")]
mod target_guard;
mod player_hit;
mod shield_collision;
mod shield_models;
mod sling_models;
mod telemetry;
mod comp_region;
mod texanim;
mod title;
mod cam_roll;
mod wake_clip;
mod titlecam;
mod transitions;
mod vbl;
mod vram;
mod vram_map;

// Stable RAM observations for the normal pad-input scene journey. These are
// written by the same collision/scene path in every build configuration.
#[no_mangle]
pub static mut OOT_SCENE_ID: u32 = 0;
#[no_mangle]
pub static mut OOT_PLAYER_POS: [i32; 3] = [0; 3];
/// Link's clip (`scenecheck`): [0] its body-bank index | his action << 8 | the clip's whole frame << 16, [1] the play speed (Q12).
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_PLAYER_ANIM: [u32; 2] = [0; 2];
/// Actual child callback counts and copied last sample; never gameplay input.
#[no_mangle]
pub static mut OOT_TREASURE_LIGHT_STATE:[u32;8]=[0;8];
/// Native Mido presence, placement, action, worldXYZ, offered text and entry.
#[no_mangle]
pub static mut OOT_MIDO_STATE: [i32; 8] = [0; 8];
/// Native denial event02, repeat-info0C and passed event04, observed from save.
#[no_mangle]
pub static mut OOT_MIDO_FLAGS: [u32; 3] = [0; 3];
/// The A button's label this frame (`hud::ActionLabel` as a number: 2 is Speak), for journeys that press A once an offer stands.
#[cfg(any(feature = "gatelock", feature = "routecheck"))]
#[no_mangle]
pub static mut OOT_ACTION_LABEL: u32 = 0;
/// Link: health (sixteenths of a heart), whether an item-get presentation runs, the Player action id and the
/// pool slot (plus one) of the actor he is targeting, his Deku Stick and Deku Nut counts, and his rupees (word 6, `gSaveContext.rupees`).
#[no_mangle]
pub static mut OOT_PLAYER_HEALTH: [i32; 7] = [0; 7];
/// The Room 0 floor web: Dyna alive (0 or 1), collision-disabled count, action (0 idle .. 4 dead), timer, wobble Y (Q8).
#[no_mangle]
pub static mut OOT_WEB_STATE: [i32; 5] = [0; 5];
/// Kokiri Forest's rooms at the start of play (`run_game`), once nothing will draw over the room bands before play (scenes.toml
/// `vram_rooms`): bound as a VRAM room set, every room's textures into VRAM and the rooms' texture data given back, the collision
/// (loaded after them) moved down with them (`vram::room_set_settle`), and the room `cur_room` uploaded (its table back) and set up
/// as `texanim::setup` leaves it.
#[inline(never)]
#[optimize(size)]
fn settle_kokiri_rooms(rooms: &mut [Option<&'static [u8]>; 3], col_bytes: &mut Option<&'static [u8]>, col: &mut Option<collision::Col<'static>>,
    prm: &mut scene_bundle::ScenePrm, cur_room: usize, fb: &FrameBuffer) {
    let ([Some(r0), Some(r1), Some(r2)], Some(bytes)) = (*rooms, *col_bytes) else { return };
    let mut views = [r0, r1, r2];
    // Until now each room was uploaded alone, as any room is.
    let Ok(moved) = vram::room_set_settle(&mut views, bytes.len().div_ceil(4) * 4, cur_room) else { loop {} };
    *rooms = views.map(Some);
    // SAFETY: the collision's bytes moved down by `moved` (`room_set_settle`).
    let bytes: &'static [u8] = unsafe { core::slice::from_raw_parts(bytes.as_ptr().sub(moved), bytes.len()) };
    if let Some(c) = col.as_ref() {
        *col = Some(c.moved(bytes));
    }
    *col_bytes = Some(bytes);
    let Some(view) = Prm::new(views[cur_room]) else { loop {} };
    *prm = scene_bundle::ScenePrm::live(view);
    vram::upload(prm);
    texanim::setup(prm, fb);
}

/// Put back what a scene that drew its own pictures took: the opening beats (the nightmare field, the house panorama) borrow the
/// texture bands, and when their loan ends the map says which owners lost their pixels. The room is re-uploaded here, its
/// composites rebuilt; the owed bits come back so the caller puts back the actor atlas (it holds the scene's models) when it is owed.
#[inline(never)]
fn settle_room(prm: &Prm, fb: &FrameBuffer) -> u32 {
    let owed = vram_map::take_pending();
    if owed & vram_map::ROOM_BITS != 0 {
        vram::upload(prm);
        texanim::setup(prm, fb);
    }
    owed
}

/// `NA_SE_PL_WALK_GROUND`: the first of Link's footsteps, one per floor material.
const SFX_WALK_GROUND: u16 = 0x0800;
/// Link's footstep on the floor polygon he stands on: the first walk sound plus the floor material's offset.
fn walk_sfx(poly: Option<u16>, col: Option<&collision::Col>) -> u16 {
    let offset = match (poly, col) {
        (Some(poly), Some(col)) => col.surface(poly).sfx_offset() as u16,
        _ => 0,
    };
    SFX_WALK_GROUND + offset
}
/// Receipt: footsteps played since boot (the journey gate asserts Link's walk makes sound).
#[no_mangle]
pub static mut OOT_FOOTSTEPS: u32 = 0;
/// `NA_SE_SY_GET_BOXITEM`: a chest's rupee or recovery heart.
const SFX_GET_BOXITEM: u16 = 0x4831;
/// Receipt of the enemy sound requests: how many, and the last original `NA_SE_*` id.
#[no_mangle]
pub static mut OOT_ENEMY_SFX: [u32; 2] = [0; 2];
/// The item textbox opened (`func_8084DFF4`): the item fanfare; a rupee or recovery heart reward gets the chime
/// (`NA_SE_SY_GET_BOXITEM`) instead, and the heart's `Item_Give` (`Health_ChangeBy`) its NA_SE_SY_HP_RECOVER.
#[inline(never)]
fn announce_item(flow: &save::item_get::ItemGet) {
    if flow.is_currency() {
        sfx::play_id(SFX_GET_BOXITEM);
        if flow.heals() {
            sfx::play_id(collectible::NA_SE_SY_HP_RECOVER);
        }
    } else {
        music::play_fanfare(music::Fanfare::ItemGet);
    }
}
/// What Link walked into this tick (`update_dropped_currency` reports rupees and, above them, one
/// `HEART_PICKUP` per recovery heart): the hearts go into the health fill, the rupees are returned for the wallet.
/// The caller plays their sounds ([`collectible::pickup_sounds`]).
#[inline(never)]
fn collect_hearts(save: &mut save::SaveContext, picked: u16) -> u16 {
    let hearts = picked / collectible::HEART_PICKUP;
    let rupees = picked % collectible::HEART_PICKUP;
    if hearts != 0 {
        #[cfg(feature = "gatehearts")]
        { save.health = save.health.min(0x20); }
        save.queue_health(hearts * collectible::HEART_HEAL);
    }
    // SAFETY: single-threaded receipt.
    unsafe {
        collectible::OOT_DROPS[4] += u32::from(rupees);
        collectible::OOT_DROPS[5] += u32::from(hearts);
        collectible::OOT_DROPS[6] += 1; // the caller plays the pickup sound right after
    }
    rupees
}
#[no_mangle]
static mut OOT_FINISH_TIMER: finishing::Timer = finishing::Timer::OFF;

/// Called by the actor that took fatal damage, never by the delayed drop.
/// The dungeon carries NA_SE_EN_LAST_DAMAGE. The forest and lair reuse its
/// sample RAM, so play it only if the installed bank actually carries it.
#[inline(never)]
fn enemy_finish() {
    // SAFETY: the gameplay thread owns the timer between unpaused ticks.
    unsafe { (*core::ptr::addr_of_mut!(OOT_FINISH_TIMER)).start(); }
    sfx::play_if_held(0x388B);
}

/// Start a diagnostic at either side of the farewell with the same earned items.
/// The actual L2 request, note, sound memory transfer and put-away remain unscripted.
#[cfg(all(any(feature="forestwalk",feature="fieldtest"),feature="gatelock"))]
fn seed_free_play(save: &mut save::SaveContext) {
    if option_env!("OOT_OCARINA_STREAM").is_some() {
        save.inventory.items[7] = c_items::OCARINA_FAIRY;
        c_items::assign(&mut save.equipment.button_items,
            &mut save.equipment.c_button_slots, 2, c_items::OCARINA_FAIRY);
        save.equipment.button_items[0] = 0x3B;
        save.equipment.current = (save.equipment.current & !0xF) | 1;
        save.inventory.owned_equipment |= 1;
    }
}

/// An enemy sound request of the original actors (enemy bank ids), played by its id.
fn enemy_sfx(id: u16) {
    unsafe {
        OOT_ENEMY_SFX[0] = OOT_ENEMY_SFX[0].wrapping_add(1);
        OOT_ENEMY_SFX[1] = u32::from(id);
    }
    sfx::play_id(id);
}
/// Native crawl phase, Enter offer, animation ID/frame and authored movement.
#[no_mangle]
pub static mut OOT_CRAWL_STATE: [u32; 5] = [0; 5];
/// Native ledge action (0 none, 1 step, 2 jump, 3 hang, 4 climb), classified type | delay << 8,
/// animation | frame << 8, and which clips hold the shared slot (1 ledge, 2 hurt).
#[no_mangle]
#[cfg(feature = "emulator-telemetry")]
pub static mut OOT_LEDGE_STATE: [u32; 4] = [0; 4];
/// Current room, chest state, treasure0, item phase, owned/equipped gear and awards.
#[no_mangle]
pub static mut OOT_CHEST_STATE: [u32; 8] = [0; 8];
/// Gate builds: Link's clip in a chest's opening (word 0) and in its get-item (word 1), `clip | 0x100` when posed from the universal
/// clip bank (`chest_get_tick`): a short opening reads 0x15B (the bank's box_kick, 91) then 23 (get_itemB), a long one 21 then 22.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_CHEST_CLIP: [u32; 2] = [0; 2];
/// Gate builds: the arena stack as the models see it, `[loader mark, slot_end, ledge_end, flags, mark after the last retire minus the kit base]` (`Models::gate_words`).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_KIT_STATE: [u32; 5] = [0; 5];
/// Vblanks the last Deku Tree room change took (the black frame to the new room's actors, the room kit included).
#[no_mangle]
pub static mut OOT_TREE_ROOM_VBLANKS: u32 = 0;
/// Diagnostic builds only (`chestdiag`): item phase, Link position, facing and clip frame, the item camera or follow camera eye and
/// at (Q8), the chest lid clock and lid factor, the follow camera height and Link's clip.
#[cfg(feature = "chestdiag")]
#[no_mangle]
pub static mut OOT_CHEST_DIAG: [i32; 27] = [0; 27];
#[cfg(feature = "chestdiag")]
#[no_mangle]
pub static mut OOT_CAM_DIAG: [i32; 12] = [0; 12];
#[no_mangle]
pub static mut OOT_CAMERA_YAW: i32 = 0;
/// Gate builds only: the camera mode word (`talk_camera::mode_word`: talk camera on, its timer, letterbox lines), the eye and `at`
/// (Q8) and the field of view (Q12 degrees) the frame is drawn from, for the talk camera journeys.
#[cfg(any(feature = "gatelock", feature = "routecheck"))]
#[no_mangle]
pub static mut OOT_TALK_CAMERA: [i32; 8] = [0; 8];
/// Gate builds (and real-time `csview` builds, for filming): which opening cutscene is playing (1 nightmare, 2 Deku Tree and flight, 3 house sleep, 4 wake-up, 5 the title) and its frame,
/// so a journey can wait for an exact cutscene frame (`wait_until`) and pair its pictures with the retail ones.
#[cfg(any(feature = "gatelock", feature = "csview"))]
#[no_mangle]
pub static mut OOT_CS_FRAME: [u32; 2] = [0; 2];
/// Gate builds only: the nightmare's cutscene camera as drawn (eye and at in Q4 world units, fov Q12 degrees, roll binang),
/// to pair with the retail trace's active camera.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_CS_CAMERA: [i32; 8] = [0; 8];
/// Gate and `csview` builds: the cutscene camera the last tick built (`titlecam::cutscene_view`): eye and at in Q4 world units,
/// the script frame and the VBlank count then.
#[cfg(any(feature = "gatelock", feature = "csview"))]
#[no_mangle]
pub static mut OOT_CS_VIEW: [i32; 8] = [0; 8];
/// Gate builds only: the nightmare's Link as drawn (position, cue yaw, clip, clip frame Q12, cue id, cue start).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_CS_LINK: [i32; 8] = [0; 8]; /* Gate builds only: Navi's position (units) and whether she is drawn, each frame. */ #[cfg(feature = "gatelock")] #[no_mangle] pub static mut OOT_NAVI_POS: [i32; 4] = [0; 4];
/// Gate builds only: the Deku Tree's mouth in the speech, each frame: whether the Forest kit has its model and the triangles it drew.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_SPEECH_MOUTH: [u32; 2] = [0; 2];
/// Gate builds only: the nightmare Link's focus point (head), world Q4.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_CS_HEAD: [i32; 3] = [0; 3];
/// Gate builds only: the nightmare Link's limb origins (21 limbs), world Q4.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_CS_LIMBS: [[i32; 3]; 21] = [[0; 3]; 21];
#[inline(always)]
pub(crate) fn cs_mark(_which: u32, _frame: u32) {
    #[cfg(any(feature = "gatelock", feature = "csview"))]
    unsafe { OOT_CS_FRAME = [_which, _frame]; }
}
/// Normal pause ownership, native page/cursor, UI tick and frozen world tick.
#[no_mangle]
pub static mut OOT_PAUSE_STATE: [u32; 8] = [0; 8];

/// Active flag, native text ID, page index, visible/total characters, input wait,
/// age in update ticks, terminal code. Observes the normal gameplay message path.
#[no_mangle]
pub static mut OOT_MESSAGE_STATE: [u32; 8] = [0; 8];
#[no_mangle]
pub static mut OOT_GRASS_CUTS: u32 = 0;
#[no_mangle]
pub static mut OOT_SWORD_STATE: [u32; 4] = [0; 4];
/// Upper action phase, clip, Q12 position and actual published shield quad.
#[cfg(all(feature="moving-guard",feature="routecheck"))]
#[no_mangle]
pub static mut OOT_UPPER_GUARD: [u32;4] = [0;4];
/// The sword move for the journeys (not folded into the frame chain): clip | meleeWeaponAnimation << 8 | `unk_845` << 16 | stick << 24,
/// the charge (Q12) | walking << 16, moves begun, Link's invincibility timer (as u16) | his action << 16, his speed (Q12), his yaw | shape yaw << 16.
#[no_mangle]
pub static mut OOT_SWORD_MOVE: [u32; 6] = [0; 6];
/// Native meadow receipt: cuts, first placed actor stage/position/parent,
/// actual stick ammo/slot and item phase. This observes normal play only.
#[no_mangle]
pub static mut OOT_BABA_STATE: [i32; 9] = [0; 9];
/// Bits of the actual item attack tags that touched a Withered Baba during
/// this run. Seed slots 0..2, Nut burst 3. No injected hits or aim assist.
#[cfg(feature="scenecheck")]
#[no_mangle]
pub static mut OOT_KAREBABA_CONTACTS: u32 = 0;
#[no_mangle]
pub static mut OOT_LAST_ENTRANCE: u32 = 0;
#[no_mangle]
pub static mut OOT_EXIT_CONTACTS: u32 = 0;
#[no_mangle]
pub static mut OOT_SCENE_HANDOFFS: u32 = 0;
#[no_mangle]
pub static mut OOT_KEEPER_STATE: [i32; 8] = [0; 8];
/// Read-only normal-play receipt: actual wallet, purchase lifecycle, owned and
/// equipped bits. This never supplies currency or changes transaction state.
#[no_mangle]
pub static mut OOT_SHOP_STATE: [u32; 4] = [0; 4];
// Single-threaded Play state stays outside the loader arena and stack.
static mut SAVE_CONTEXT: save::SaveContext = save::SaveContext::new_game();
#[cfg(feature = "savecheck")]
#[no_mangle]
pub static mut OOT_SAVE_FLAG_RECEIPT: u32 = 0;
/// The scene's collectible flags `[collect, tempCollect]` after each tick (gate builds): Saria's house hearts are temporary flags 0x38..0x3B.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_COLLECT_FLAGS: [u32; 2] = [0; 2];
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_KOKIRI_GRASS_ACTIVE: u32 = 0;
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_NAVI_KOKIRI_TARGET: u32 = 0;
/// The A button's label this frame (`hud::ActionLabel` as drawn: 0 none, 1 Check, 2 Speak, 3 Enter, 4 Open, 5 Next, 6 Return).
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_A_LABEL: u32 = 0;
/// The attention arrow this frame: the hover actor's profile << 16 | category << 8 | triangles drawn (0: none);
/// then the profile of the actor Link is locked on to (0: none).
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_ATTENTION_ARROW: [u32; 2] = [0; 2];
/// The last Attention_Update search, as `attention_frame::Runtime::probe` documents it (copied when the arrow word is).
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_ATTENTION_PROBE: [u32; 4] = [0; 4];

use prm::Prm;
use psx_gpu::material::BlendMode;
use psx_gpu::{self as gpu, framebuf::FrameBuffer, display::Resolution, display::VideoMode};
use psx_gte::math::{Mat3I16, Vec3I32};
use psx_gte::scene;
use psx_pad::{button, ButtonState, PadState, PadTracker};
use padtap::read_pad;
mod tty;

/// Embed a byte blob 4-byte aligned so the PRM reader's zero-copy array
/// reinterprets are sound. (`include_bytes!` alone yields alignment 1.)
macro_rules! include_bytes_aligned {
    ($path:expr) => {{
        #[repr(C, align(4))]
        struct Aligned<T: ?Sized>(T);
        static ALIGNED: &Aligned<[u8]> = &Aligned(*include_bytes!($path));
        &ALIGNED.0
    }};
}

/// Link's House: the new-game first room. It is an OoT Type-1 (pre-rendered
/// image) room, so its visual is a baked JPEG background (OBG1) with 3D actors
/// composited on top -- the classic PS1 technique. (`PRM`/`col` are the room's
/// small 3D + collision; the background carries the look.)
/// Link's House wake-up intro (`gLinkHouseIntroWakeUpCs`,
/// `cutsceneIndex == CS_INDEX_0`, layer 4): the beat after Navi reaches the house.
static LINKHOME_WAKEUP_CS_BLOB: &[u8] =
    include_bytes_aligned!("../../data/scenes/link_home_wakeup.otcm");
/// Link's House sleep intro (`gLinkHouseIntroSleepCs`): Prologue image rodata, read only by that image's sleep beat (`prologue::opening_sleep`).
#[repr(C, align(4))]
pub(crate) struct SleepCs(pub(crate) [u8; include_bytes!("../../data/scenes/link_home_sleep.otcm").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.rodata")]
pub(crate) static LINKHOME_SLEEP_CS: SleepCs = SleepCs(*include_bytes!("../../data/scenes/link_home_sleep.otcm"));
/// Saria's greeting outside Link's House (`gKokiriForestSariaGreetingCs`): its camera and cues, and the script's text and MISC
/// commands (`cutscene::Script`).
static SARIA_GREETING_CS_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_saria_greeting.otcm");
static SARIA_GREETING_SCRIPT_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_saria_greeting.ocs"); static mut GREETING: Option<cutscene::Play<'static>> = None; static mut MOUTH: Option<tree_sequence::Sequence<'static>> = None; // the greeting while it plays: a static, off run_game's frame (scene loads run deepest under it)
/// The Deku Tree's ending while it plays, and the warp's arrival waiting for Kokiri gameplay: statics, off run_game's frame.
static mut ENDING: Option<ending::Ending> = None;
pub(crate) static mut ENDING_PENDING: bool = false;
/// The ending's bundle (`ending::PARTS`), read with the Forest kit while the arrival waits.
pub(crate) const CHUNK_ENDING: u32 = 244;
/// Layer 5's spawn list (where the blue warp sets Link down): read in the lair, before the Kokiri load that brings the ending's bundle (the
/// parts' scripts ride there, `ending::PARTS`).
static ENDING_ARRIVAL_SPAWNS: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_cs5.spawns");
/// The part a scene load brings in (`ending::HOPS`, a destination of the part before it); `None` for the blue warp's arrival (Kokiri
/// Forest's layer 5). Read by the load (the part's bundle, `ending_views`; the music it leaves alone) and taken when the part starts.
pub(crate) static mut ENDING_HOP: Option<ending::Hop> = None;
/// The destination the part playing has reached, for the frame loop to start its transition.
static mut ENDING_NEXT: Option<ending::Hop> = None;
/// Spawn 0 of each hop's layer (`ending::Hop::spawn`): where each part's scene load sets Link down.
static ENDING_SPAWNS: &[u8] = include_bytes_aligned!("../../data/scenes/ending_spawns.bin");
/// Lost Woods scene layer 4's spawn list (`ENTR_LOST_WOODS_0` with `CS_INDEX_0`): where Saria's farewell sets Link down on the bridge.
pub(crate) static FAREWELL_SPAWNS: &[u8] = include_bytes_aligned!("../../data/scenes/spot10_cs4.spawns");
/// Saria's farewell while it plays: a static, off run_game's frame.
static mut FAREWELL: Option<farewell::Farewell> = None;
/// The farewell's bundle (`farewell::PARTS`), read with the Forest kit while the farewell waits for its Lost Woods load.
pub(crate) const CHUNK_FAREWELL: u32 = 260; pub(crate) const CHUNK_FIELD_ARRIVAL: u32 = 299; // field::PARTS: the Field's pan and minimap, read with its Forest kit
/// The pot (`Obj_Tsubo` from object_tsubo, chunk 28): the House kit draws it in the gossip slot (gameplay_objects.rs).
const CHUNK_HOUSE_POT: u32 = 28;
/// Kokiri Forest room 0's actor list for the new game's flight over the village (scene layer 7: seven `En_Ko`, `En_Md`).
#[repr(C, align(4))]
struct FlightActors([u8; include_bytes!("../../data/scenes/spot04_flight_room_0.oact").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.rodata")]
static FLIGHT_ACTORS: FlightActors = FlightActors(*include_bytes!("../../data/scenes/spot04_flight_room_0.oact"));
/// Kokiri Forest scene layer 7's spawn list (one record, `--scene-layer-spawns`): where Link waits, unseen, while the flight plays.
#[repr(C, align(4))]
struct FlightSpawns([u8; include_bytes!("../../data/scenes/spot04_flight.spawns").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.rodata")]
static FLIGHT_SPAWNS: FlightSpawns = FlightSpawns(*include_bytes!("../../data/scenes/spot04_flight.spawns"));
const EN_KO: u16 = 0x0163;
const EN_MD: u16 = 0x016D;
/// `Item_Shield` (`z_item_shield.c`), params 0: the Deku Shield lying where layer 7 places it, drawn by the flight (its model is
/// `gLinkChildDekuShieldDL`, cooked into this chunk by the Makefile's `item-shield` line).
const ITEM_SHIELD: u16 = 0x00EE;
const CHUNK_ITEM_SHIELD: u32 = 265;
/// Kokiri Forest new-game Navi flythrough (`gKokiriForestIntroNaviFlyingCs`):
/// the real outdoor opening camera from the Deku Tree side toward Link's House.
/// Prologue image rodata (read only by `play_kokiri_navi_opening`, in that image): loaded with the beat, not resident.
#[repr(C, align(4))]
struct NaviCsBlob([u8; include_bytes!("../../data/scenes/spot04_navi_opening.otcm").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.rodata")]
static KOKIRI_NAVI_CS: NaviCsBlob = NaviCsBlob(*include_bytes!("../../data/scenes/spot04_navi_opening.otcm"));
/// The prologue scripts' own commands (text, fades, music, destination; `oot-extract --cs-script-of`), read by `cutscene::Commands`. Prologue
/// image rodata like the flight's camera: each is read only by its beat's function in that image.
#[repr(C, align(4))]
struct NaviScript([u8; include_bytes!("../../data/scenes/spot04_navi_opening.ocs").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.rodata")]
static KOKIRI_NAVI_SCRIPT: NaviScript = NaviScript(*include_bytes!("../../data/scenes/spot04_navi_opening.ocs"));
#[repr(C, align(4))]
struct SleepScript([u8; include_bytes!("../../data/scenes/link_home_sleep.ocs").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.rodata")]
static LINKHOME_SLEEP_SCRIPT: SleepScript = SleepScript(*include_bytes!("../../data/scenes/link_home_sleep.ocs"));
#[repr(C, align(4))]
struct WakeupScript([u8; include_bytes!("../../data/scenes/link_home_wakeup.ocs").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.rodata")]
static LINKHOME_WAKEUP_SCRIPT: WakeupScript = WakeupScript(*include_bytes!("../../data/scenes/link_home_wakeup.ocs"));
/// Hyrule Field new-game nightmare (`gHyruleFieldIntroNightmareCs`): Link's
/// dream after the opening sleep narration, before the Deku Tree calls Navi.
/// Nightmare image rodata: only the Nightmare owner's run reads it (`scene_actors::nightmare`), so it is loaded with the beat.
#[repr(C, align(4))]
pub(crate) struct NightmareCs(pub(crate) [u8; include_bytes!("../../data/scenes/spot00_intro_nightmare.otcm").len()]);
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.rodata")]
pub(crate) static HYRULE_FIELD_NIGHTMARE_CS: NightmareCs = NightmareCs(*include_bytes!("../../data/scenes/spot00_intro_nightmare.otcm"));
/// Epona's bind-pose mesh (static PRM v3), shown by the model-debug scene.
#[cfg(feature = "modeltest")]
static EPONA_BLOB: &[u8] = include_bytes_aligned!("../../data/epona.prm");
/// Kokiri Forest room 0's real actor list (OACT -- the ROM `ActorEntry[]`), and
/// the static actor models we render from it. Slice 1: the Gossip Stone
/// (`En_Gs`, `object_gs`). ROM-derived, gitignored.
static ROOM0_ACT_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_room_0.oact");
static STICK_MSG_BLOB: &[u8] = include_bytes_aligned!("../../data/text/stick_0037.omsg");
static NUT_MSG_BLOB: &[u8] = include_bytes_aligned!("../../data/text/nut_0034.omsg");
static ROOM1_ACT_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_room_1.oact");
static ROOM2_ACT_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_room_2.oact");
/// En_Kanban signpost (object_kanban post + gameplay_keep gSignRectangularDL).
/// En_Item00 rupees (gameplay_keep gRupeeDL with each sRupeeTex colour).
/// The chest the flow works on: the get-item id its placement holds (the sword's when there is none), the text that opens,
/// the clip Link lifts the item with.
fn chest_get_item(chest: Option<&box_actor::Actor>) -> u8 {
    chest.map_or(0x27, |c| chest_site::get_item_id(c.entry.params))
}
fn chest_text(chest: Option<&box_actor::Actor>, save: &save::SaveContext) -> u16 {
    chest_site::text_id(chest.map(|c| c.entry.params), save)
}
fn chest_get_anim(flow: &save::item_get::ItemGet) -> u8 {
    if flow.chest_animation() == Some(save::item_get::ChestAnimation::Short) { ANIM_GET_ITEM_SHORT } else { ANIM_GET_ITEM_LONG }
}
/// Link's short chest opening in the Sword image (`chest_motion::kick`): with `clips` (a chest accepted with a short opening, z_player.c
/// Player_ActionHandler_2) he kicks the lid with the universal clip bank's box_kick, true when he does (the caller plays the child's
/// long open clip otherwise); with `camera` (each tick of get_itemB, Player_Action_8084E6D4) his shape turns toward the active camera,
/// the item camera before its own update this tick (the N64 player runs before Camera_Update). Out of `run_game` (its closures key the profile).
#[inline(never)]
fn chest_kick(code: &mut scene_actors::consumer::Consumer, link: &mut player::Player, clips: Option<&skeleton::Skm<'static>>,
    camera: Option<([i32; 3], [i32; 3])>) -> bool {
    scoped_actor!(code, Sword, SWORD_CHEST_KICK, oot_sword_call_chest_kick(link, clips, camera, ANIM_GET_ITEM_SHORT))
}
/// Each tick of a chest's opening (phase 0) and get-item clip (phase 1), after Link's clip advanced: get_itemB's turn ([`chest_kick`])
/// and the gate's record of the clip ([`OOT_CHEST_CLIP`]).
#[inline(never)]
fn chest_get_tick(code: &mut scene_actors::consumer::Consumer, link: &mut player::Player, phase: u8, camera: Option<&chest_camera::ChestCamera>) {
    if let (Some(c), true) = (camera, phase == 1 && link.anim.anim == ANIM_GET_ITEM_SHORT) { chest_kick(code, link, None, Some((c.eye, c.at))); }
    #[cfg(feature = "gatelock")]
    unsafe { OOT_CHEST_CLIP[usize::from(phase & 1)] = u32::from(link.anim.anim) | u32::from(link.uses_ledge_pose()) << 8; }
}
/// A get-item's message: the sword's from the Forest kit's text pack (`text_pack::message`), the others from the room kit's reward.
fn reward_text(objects: &gameplay_objects::Models, id: u16) -> Option<message::Message<'static>> {
    if id == 0x00a4 { text_pack::message(objects.texts, id) } else { objects.reward_message(id).copied() }
}
/// The model and its VRAM slot set for the item the flow has accepted.
fn reward_of<'a>(objects: &'a gameplay_objects::Models, flow: &save::item_get::ItemGet) -> Option<&'a Prm<'static>> {
    objects.reward_model(flow.original_get_id().unwrap_or(0x27)).map(|(model, _)| model)
}
fn reward_set(objects: &gameplay_objects::Models, flow: &save::item_get::ItemGet) -> usize {
    objects.reward_model(flow.original_get_id().unwrap_or(0x27)).map_or(vram::ACTOR_MODEL_KOKIRI_SWORD_GET, |(_, set)| set)
}
static TRN_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_scene.trn");
/// The scene's real spawn-0 player entry: 6 little-endian s16 -- pos(x,y,z) then
/// rot(x,y,z) -- extracted from the ROM scene data (`Scene_CommandPlayerEntryList`).
static SPAWN_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_scene.spawn");
static KOKIRI_SHOP_BROWSING_CAMERA: &[u8] = include_bytes_aligned!("../../data/scenes/kokiri_shop_browsing.bgcam");
/// The actor list of the room a scene starts in: the tree's room 0 is resident, the lair's room 1 is a chunk.
#[inline(never)]
fn scene_placements(scene: scene_runtime::SceneId) -> Result<&'static [u8], loader::LoadError> {
    match scene {
        scene_runtime::SceneId::DekuBoss => Ok(&EMPTY_OACT.0),
        _ => Ok(YDAN_ACT_BLOB),
    }
}
const CHUNK_BOSS_ACTORS: u32 = 215;
/// A placement list with no actor: the lair's room 0 has none, and the lair is built as room 0 before its room 1 is requested.
#[repr(C, align(4))]
struct EmptyOact([u8; 8]);
static EMPTY_OACT: EmptyOact = EmptyOact(*b"OACT\x01\0\0\0");
/// Gohma's lair: its only spawn (room 1) and its six light settings (Gohma switches between them) are in the scene manifest (`SceneId::DekuBoss.spawns()` and `.env()`).
/// Room 0's actor list: 27 original placements (the bushes are admitted by the Forest owner).
static YDAN_ACT_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/ydan_room_0.oact");
/// Deku Tree room mesh and actor-list chunks: `160 + room` (rooms 1..11; room 0 is chunk 48 and the resident list) and `176 + room`.
/// Deku Tree Door_Shutter models (DDB1) and Link's door-surprise clip.
const CHUNK_TREE_DOOR: u32 = 189;
const CHUNK_DOOR_SURPRISE: u32 = 190;
/// The lair's clips of Link (`lair_link.skm`): the door surprise's turn, the Deku Nut throw and the blue warp (`gohma_warp`).
const CHUNK_LAIR_LINK: u32 = 124;
/// Link's House wake-up clips (`link_opening.skm`: okiagari, tatiagari), read by the wake-up beat only.
const CHUNK_LINK_OPENING: u32 = 237;
const CHUNK_SCRUB: u32 = 250;
const CHUNK_SCRUB_TEXT: u32 = 251;
/// The Forest kit's text pack (`text_pack`): every message a Kokiri Forest talk opens.
const CHUNK_TEXT_FOREST: u32 = 29;
const CHUNK_TEXT_HOUSE: u32 = 381;
const CHUNK_SARIA: u32 = 31;
const CHUNK_MIDO: u32 = 32;
/// Gohma's bank (`GMB1`).
const CHUNK_GOHMA_BANK: u32 = 208;
const CHUNK_LARVA: u32 = 209;
const CHUNK_EGG: u32 = 210;
const CHUNK_FRAGMENT: u32 = 218;
const CHUNK_HEART_MODEL: u32 = 219;
const CHUNK_LAIR_TEXT: u32 = 220;
const CHUNK_WARP: u32 = 221;
const CHUNK_GOHMA_DOOR: u32 = 222;
/// The lair door models (DDB1) and room 0's empty actor list.
const CHUNK_LAIR_DOOR: u32 = 216;
const CHUNK_BOSS_ROOM0_ACTORS: u32 = 217;
const CHUNK_YDAN_ROOM: u32 = 160;
const CHUNK_YDAN_ACTORS: u32 = 176;
const YDAN_ROOMS: usize = 12;
/// The Deku Tree room Link is in (ydan room number), for the journeys.
#[no_mangle]
pub static mut OOT_TREE_ROOM: u32 = 0;
/// The door nearest to Link (Door_Shutter) for the door journey: action (0 idle, 1 waiting, 2 unbarring, 3 opening, 4 closing, 5 surprise),
/// bars in fifths, height, the room Link is in by the door, Link walking through (1), the surprise frame (-1 none), the offered Open.
#[cfg(any(feature = "dekutest", feature = "routecheck"))]
#[no_mangle]
pub static mut OOT_DOOR_STATE: [i32; 8] = [0; 8];
static KOKIRI_SHOP_ACTORS: &[u8] = include_bytes_aligned!("../../data/rooms/kokiri_shop_room_0.oact");
static KEEPER_TEXTS: &[u16] = &[ // The keeper's and the shelf's messages are the shop's text pack (shop_assets::TEXT_PACK); the room load checks these.
    shopkeeper::HELLO,
    shopkeeper::MENU,
    shopkeeper::TALK,
];

static SHIELD_TEXTS: &[u16] = &[
    0x009f,
    0x0089,
    0x0085,
    0x0086,
    0x004c,
    0x006b,
];

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
fn shield_message(id: u16) -> Option<message::Message<'static>> {
    // The shop's text pack (shop_assets::TEXT_PACK), which the room load read.
    let message = shop_assets::text(id)?;
    let supported = match id {
        0x009f | 0x0085 | 0x0086 => message.terminal == message::Terminal::Persistent,
        0x0089 | 0x006b => matches!(message.terminal, message::Terminal::Choice { .. }),
        0x004c => message.gameplay_supported(),
        _ => shop_assets::supported(id, &message),
    };
    if supported { Some(message) } else { None }
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
fn keeper_message(id: u16) -> Option<message::Message<'static>> {
    // The shop's text pack (shop_assets::TEXT_PACK), which the room load read.
    let message = shop_assets::text(id)?;
    if shopkeeper::message_supported(id, message.terminal) { Some(message) } else { None }
}
/// The scene's intro cutscene camera (`gDekuTreeIntroCs`), OTCM v1.
#[cfg(feature = "dekucs")]
static DEKU_CS_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/ydan_scene.otcm");
/// Hyrule Field (spot00) environment light settings (OENV): the title's real
/// ambient/fog colours (time-of-day cycle) for faithful sky + depth fog.
static FIELD_ENV_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot00_nightmare.oenv");
/// Real skydome colours (zenith/horizon per time-of-day), sampled from OoT's
/// `vr_fine*` skybox textures -- drives the title's faithful sky gradient.
static SKY_BLOB: &[u8] = include_bytes_aligned!("../../data/textures/sky.osky");
static SKEL_BLOB: &[u8] = include_bytes_aligned!("../../data/link.skm");
#[cfg(any(feature = "skipfront", feature = "modeltest"))]
static FONT_BLOB: &[u8] = include_bytes_aligned!(env!("OOT_FONT_PATH"));
/// Opening Deku Tree line: "Navi... Navi, where art thou? Come hither...."
static DEKU_NAVI_CALL_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/deku_navi_call.omsg");
/// Opening Deku Tree line: "Oh, Navi the fairy... Listen to my words..."
static DEKU_NAVI_WORDS_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/deku_navi_words.omsg");
/// Opening narration: "In the vast, deep forest of Hyrule..."
static INTRO_DEEP_FOREST_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/intro_deep_forest.omsg");
/// Opening narration: "The children of the forest, the Kokiri..."
static INTRO_KOKIRI_CHILDREN_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/intro_kokiri_children.omsg");
/// Opening narration: "However, there is one boy who does not have a fairy..."
static INTRO_NO_FAIRY_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/intro_no_fairy.omsg");
/// Navi wake-up line: "Hello, Link! Wake up!"
static NAVI_HELLO_WAKEUP_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/navi_hello_wakeup.omsg");
/// Navi wake-up line: "Hey! C'mon!"
static NAVI_HEY_CMON_MSG_BLOB: &[u8] = include_bytes_aligned!("../../data/text/navi_hey_cmon.omsg");
/// Navi self-introduction: "You finally woke up! I'm Navi the fairy!"
static NAVI_SELF_INTRO_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/navi_self_intro.omsg");
/// Navi summons line: "The Great Deku Tree has summoned you! ..."
static NAVI_DEKU_SUMMONED_MSG_BLOB: &[u8] =
    include_bytes_aligned!("../../data/text/navi_deku_summoned.omsg");
/// Gossip Stone normal talk prompt (`En_Gs`, textId 0x2053).
static GOSSIP_STONE_MSG_BLOB: &[u8] = include_bytes_aligned!("../../data/text/gossip_stone.omsg");
/// One real OoT NES (English) message -- textId 0x0140, Navi's "The Great Deku
/// Tree has summoned you! Please come with me!" -- extracted from the ROM's
/// message table (OMSG; gitignored).
static MSG_BLOB: &[u8] = include_bytes_aligned!("../../data/text/navi_summons.omsg");
/// `PLAYER_LIMB_*` minus one (the SKM drops the enum's NONE entry): the ankles,
/// hat and right hand.
const PLAYER_LIMB_R_FOOT: usize = 5;
const PLAYER_LIMB_L_FOOT: usize = 8;
const PLAYER_LIMB_HAT: usize = 11;
const PLAYER_LIMB_R_HAND: usize = 18;
/// The ROM's actor shadow textures (`gCircleShadowTex`, `gFootShadowTex`; OSPR,
/// gitignored).
// (boot rodata: boot_assets::SHADOWS, read only by the gameplay init in the boot bank)
static HUD_TEXTBOX_BLOB: &[&[u8]] = &[
    include_bytes!(concat!(env!("OUT_DIR"), "/textbox0.lzss")), include_bytes!(concat!(env!("OUT_DIR"), "/textbox1.lzss")),
    include_bytes!(concat!(env!("OUT_DIR"), "/textbox2.lzss")), include_bytes!(concat!(env!("OUT_DIR"), "/textbox3.lzss")),
];
/// Rupee counter: `gRupeeCounterIconTex` + the ten `gCounterDigit0Tex` glyphs.
// (boot rodata: boot_assets::RUPEE_ICON and COUNTER_DIGITS, read only by the gameplay init)
//
/// Link's pose lives in `.bss` (statically sized, no heap).
static mut POSE: skeleton::Pose = skeleton::Pose::new();
/// Link's pose for the gameplay frame, computed while the GPU is still walking
/// the previous frame's OT (see the present step in the gameplay loop); the
/// villagers keep using [`POSE`].
static mut LINK_POSE: skeleton::Pose = skeleton::Pose::new();
static mut CHEST_POSE: skeleton::Pose = skeleton::Pose::new();
/// The room's En_Box (`box_actor::Chests`, four with Mido's house): a static, not a run_game local, so the four slots do not deepen
/// run_game's frame (the stack's deepest word is checked by the gate journeys).
static mut CHEST_ACTORS: box_actor::Chests = box_actor::Chests::NONE;

/// A complete, source-bound snapshot of the gameplay frame being built. The
/// phase is two during publication and one only after all fields are written.
#[repr(C)]
pub struct OotGateState {
    pub version: u32,
    pub phase: u32,
    pub frame: u32,
    pub npc_draws: u32,
    // Preserve offsets used by controller replays and the occlusion recorder.
    pub npc_ids: [u8; 2],
    pub npc_prims: [u16; 2],
    pub third_id: u16,
    pub link: [i32; 3],
    pub cam_r: [[i16; 3]; 3],
    pub cam_t: [i32; 3],
    pub third_prims: u32,
}

#[no_mangle]
pub static mut OOT_GATE_STATE: OotGateState = OotGateState {
    version: 1,
    phase: 0,
    frame: 0,
    npc_draws: 0,
    npc_ids: [u8::MAX; 2],
    npc_prims: [0; 2],
    third_id: u8::MAX as u16,
    third_prims: 0,
    link: [0; 3],
    cam_r: [[0; 3]; 3],
    cam_t: [0; 3],
};
/// Child Link's root translation scale (0.64 in Q12, rounded): the N64 draws his
/// limbs with the animation's root translation scaled by it.
const CHILD_LINK_ROOT_SCALE: i32 = 2621;

/// Projection plane distance (focal length). The psn00b prototype used 180.
const H_PROJ: u16 = 180;
/// Room affine-warp subdivision depth for gameplay (`room::render`).
const GAMEPLAY_SUBDIV: u8 = 4;

/// Link's on-foot animation indices (extraction order in `link.skm`).
const ANIM_IDLE: u8 = 0;
const ANIM_WALK: u8 = 1;
const ANIM_RUN: u8 = 2;
// 3/4 = the new-game opening cutscene: child Link asleep
// (gPlayerAnim_clink_op3_wait1) and turning over / waking (clink_op3_negaeri).
const ANIM_SLEEP: u8 = 3;
const ANIM_WAKE: u8 = 4;
// Crawl reserves child clips19/20. These follow that accepted cook order.
const ANIM_CHEST_OPEN: u8 = 21;
const ANIM_GET_ITEM_LONG: u8 = 22;
const ANIM_GET_ITEM_SHORT: u8 = 23;
// PLAYER_ANIM_ADJUSTED_SPEED=2/3; times R_UPDATE_RATE/2 gives one frame/tick.
const ITEM_GET_PLAYER_SPEED: i32 = 2731;
const GRASS_BURST_FRAMES: u8 = 24;
/// The day time of everything after the prologue. A new save starts at 10:00 (`Sram_InitNewSave`, z_sram.c), but the flight's
/// room header (spot04 rooms 0..2, cutscene layers 4..7 and 12) carries `SCENE_CMD_TIME_SETTINGS(12, 0, 0)`, which
/// `Scene_CommandTimeSettings` (z_scene.c) writes into `dayTime` with a time speed of 0; Link's House, Kokiri Forest's own layers,
/// the houses, the shop and the Deku Tree carry hour 0xFF (keep the time) and speed 0, so the clock stays at 12:00 (retail RAM
/// reads `dayTime` 0x8000 from the flight through Kokiri). Every scene of the slice lights with it.
const NEW_GAME_DAY_TIME: u16 = env::clock_time(12, 0);

#[no_mangle]
fn main() {
    // The VBlank IRQ runtime stays on for the whole run (see `vbl.rs`); the game clock, the cutscene
    // pacing and every VBlank wait read its count.
    vbl::install();
    frametime::start_clock();
    // The SDK boot splash from .boot (scene_core.rs). OoT reads nothing of the scene core at boot.
    #[cfg(feature = "bootsplash")]
    scene_core::splash();
    // Two-pass textured fog (exact N64 fog on far textured tris) is off by
    // default: it costs ~6% on the Kokiri test view (9.97 -> 9.32 fps).
    #[cfg(feature = "fog2pass")]
    room::set_fog_two_pass(true);

    gpu::init(VideoMode::Ntsc, Resolution::R320X240);
    // Type-1 backgrounds carry opaque-black STP texels for proxy sampling.
    // Keep framebuffer writes and every later actor draw independent of the
    // destination mask bit, including after a scene handoff.
    psx_io::gpu::wait_command_ready();
    psx_io::gpu::write_command(0xE200_0000); // Reset the inherited texture window.
    psx_io::gpu::write_command(psx_hw::gpu::gp0::mask_bit(false, false));
    psx_io::gpu::set_draw_done_scratch(vram_map::DRAW_DONE_AT.0, vram_map::DRAW_DONE_AT.1);
    // The title, loading and cutscene loops flip once per VBlank and count iterations: keep them uncapped, as before the SDK's 30 fps default.
    psx_rt::present::set_cap(psx_tick::PresentCap::UNCAPPED);
    let mut fb = FrameBuffer::new(320, 240);
    // The entry state shows (0, 0), where a launcher's loading frame stays until the first flip: the first frame is drawn into the other buffer.
    fb.drawing = 1; fb.apply_draw_target(); hud::note_draw_target(&fb);

    // Model-debug scene (cargo feature `modeltest`): bypass the game and inspect
    // models against a reference grid + axis gizmo. Never returns.
    #[cfg(feature = "modeltest")]
    {
        let mut fb = fb;
        // Every character skeleton the game draws, embedded for the viewer (the
        // game streams these from WORLD.PAK; the viewer's disc has no pack). The
        // order is the CROSS cycle order `tools/modelcheck.sh` relies on.
        static MT_SKELS: [modeltest::SkelEntry; 7] = [
            modeltest::SkelEntry { name: "CHILD LINK", blob: SKEL_BLOB },
            modeltest::SkelEntry {
                name: "ADULT LINK",
                blob: include_bytes_aligned!("../../data/link_adult.skm"),
            },
            modeltest::SkelEntry {
                name: "KOKIRI BOY",
                blob: include_bytes_aligned!("../../data/actors/kokiri_boy.skm"),
            },
            modeltest::SkelEntry {
                name: "KOKIRI GIRL",
                blob: include_bytes_aligned!("../../data/actors/kokiri_girl.skm"),
            },
            modeltest::SkelEntry {
                name: "ZELDA RIDER",
                blob: include_bytes_aligned!("../../data/actors/zelda_horse.skm"),
            },
            modeltest::SkelEntry {
                name: "IMPA RIDER",
                blob: include_bytes_aligned!("../../data/actors/impa_horse.skm"),
            },
            modeltest::SkelEntry {
                name: "GANONDORF RIDER",
                blob: include_bytes_aligned!("../../data/actors/ganondorf_horse.skm"),
            },
        ];
        modeltest::run(&mut fb, &MT_SKELS, EPONA_BLOB, FONT_BLOB);
    }

    #[cfg(not(feature = "modeltest"))]
    run_game(fb);
}

// WORLD.PAK chunk ids -- MUST match the Makefile `disc` target's room_<id>.psxc.
// The big per-scene assets stream from the disc into the loader arena instead of
// being `include_bytes!`-resident. (Tiny assets stay embedded.)
const CHUNK_FIELD: u32 = 0;
const CHUNK_EPONA: u32 = 1;
const CHUNK_ADULT_LINK: u32 = 2;
const CHUNK_KOKIRI_R0: u32 = scene_runtime::SceneId::Kokiri.bundle().rooms[0];
const CHUNK_KOKIRI_R1: u32 = scene_runtime::SceneId::Kokiri.bundle().rooms[1];
const CHUNK_KOKIRI_R2: u32 = scene_runtime::SceneId::Kokiri.bundle().rooms[2];
const CHUNK_KOKIRI_COL: u32 = scene_runtime::SceneId::Kokiri.bundle().col;
const CHUNK_CHILD_LINK: u32 = 7;
const CHUNK_ZELDA_HORSE: u32 = 8;
const CHUNK_GANON_HORSE: u32 = 9;
const CHUNK_GANON_RIDER: u32 = 10;
const CHUNK_ZELDA_RIDER: u32 = 11;
const CHUNK_IMPA_RIDER: u32 = 12;
const CHUNK_HANEBASI: u32 = 223;
const CHUNK_WOODS_MINIMAP: u32 = 363;
const CHUNK_HUD_BUTTONS: u32 = 224; const CHUNK_NAVI_FX: u32 = 226; const CHUNK_HIT_MARK: u32 = 267; const CHUNK_ITEM_ICONS: u32 = 227; const CHUNK_MINIMAP: u32 = 241;
const CHUNK_KOKIRI_BODIES: u32 = 13; /* the Kokiri boy and girl as one chunk_bundle::skm_pair chunk (shared os_anime clips once): the Kokiri houses' kit */
const CHUNK_KOKIRI_GIRL: u32 = 287; /* the Kokiri girl alone: the Kokiri Shop's kit, whose only Kokiri is her (En_Ko type 10) */
const CHUNK_CAST_TEXELS: u32 = 380; // the Kokiri Forest cast (Kokiri pair, Saria, Fado, Mido, the chest) and its texel tail: gameplay_objects::cast_views
const CHUNK_SWORD_ACTION: u32 = 38;
const CHUNK_GRASS_MODELS: u32 = 40;
const CHUNK_SEED_ITEMS: u32 = 382;
const CHUNK_DEKU_SHIELD_MODELS: u32 = 42;
/// Child Link's first person Slingshot (`sling_models`).
const CHUNK_SLING_MODELS: u32 = 296;
const CHUNK_GUARD_ANIMS: u32 = 56;
//119vine/118ladder/117ranged reserved by separate dungeon owner.
const CHUNK_HURT_ANIMS:u32=120;
// Original free/one-handed targeting clips, admitted with the scene action kit.
const CHUNK_FOCUS_ANIMS:u32=149;
const CHUNK_CLIPS:u32=240; const CHUNK_CLIPS_NO_BLOCKS:u32=262; const CHUNK_CLIPS_LAIR:u32=297; const CHUNK_CLIPS_TREE:u32=298; // 298: the Deku Tree's (no slope clips), read in plan 0x00 where 240 was. // 297 (after 293, so the lair clear chunk keeps its place): the lair's (gameplay_objects::admit_clip_bank). // 262 (next to 240, away from the title chunks): the same bank without the block push/pull clips (empty slots), for Kokiri Forest (no Obj_Oshihiki); 240: the universal clip bank (ledge, vine, free-climb and block clips, both weapon variants, packed): every combat scene loads it once above the hurt clips
// Chunk 113 (the heart quarters) is no longer read: the boot bank carries them (boot_assets::HEALTH_PARTS).
const CHUNK_BABA_MODELS: u32 = 43;
const CHUNK_TREEMOUTH_BANK:u32=46;
const CHUNK_TREEMOUTH_MODEL:u32=47;
const CHUNK_WEB_FLOOR:u32=50;
const CHUNK_WEB_FRAGMENT:u32=51;
const CHUNK_WEB_COLLISION:u32=52;
const CHUNK_DEKU_STICK_GET: u32 = 44;
const CHUNK_NUT_GET: u32 = 53; const CHUNK_HELD_STICK: u32 = 228;
const CHUNK_NUT_DROP: u32 = 54;
const CHUNK_SKULLTULA: u32 = 62;
const CHUNK_TORCH_WOODEN: u32 = 230;
const CHUNK_TORCH_FLAME: u32 = 231;
const CHUNK_SWITCH_FLOOR: u32 = 234;
/// Obj_Switch's eye: the open eye (the model) and the half-shut and shut eyes (their texture only), oot-puzzles.
const CHUNK_SWITCH_EYE: u32 = 238;
const CHUNK_SWITCH_EYE_HALF: u32 = 239;
const CHUNK_SWITCH_EYE_SHUT: u32 = 259;
const CHUNK_WEB_WALL: u32 = 235;
const CHUNK_PUSHBLOCK: u32 = 236;
/// The room's puzzle actors (torches), owned by the Dungeon owner; the set holds numbers only.
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
static mut PUZZLES: puzzle_world::Set = puzzle_world::Set::EMPTY;
/// The room's puzzle actors of the Puzzles owner (the switches), numbers only.
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
static mut ROOM_PUZZLES: room_puzzles::Set = room_puzzles::Set::EMPTY;
/// The room's moving actors of the Room owner (`room_actors`), numbers only.
static mut ROOM_ACTORS: room_actors::Set = room_actors::Set::EMPTY;
/// Torches lit (bit per torch), the stick's burn timer, the torches ignitions so far; words 12 and 13: the bombable walls standing (boxed in the
/// pool) and room 7's wall flag (0x12); words 14 and 15: room 5's floating block's x and the water surface it floats on (0 elsewhere).
#[cfg(any(feature = "gatelock", feature = "routecheck"))]
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
#[no_mangle]
pub static mut OOT_PUZZLE_STATE: [i32; 16] = [0; 16];
/// The Room owner's falling actors for the journeys: ladder phase | live << 8, ladder y, lift phase | live << 8, lift y, pool boxes in use,
/// the lift's flag (0x14).
#[cfg(any(feature = "gatelock", feature = "routecheck"))]
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
#[no_mangle]
pub static mut OOT_ROOM_ACTOR_STATE: [i32; 6] = [0; 6];
/// The `skulltest` hook: where Link is set (whole units) and his yaw.
#[allow(dead_code)]
const SKULL_SPOT: [i32; 3] = [176, 0, -62];
/// TRIANGLE: Link inside the Skulltula's body cylinders (the second one, at (256, -62), hangs 700 units lower here).
#[allow(dead_code)]
const SKULL_TOUCH: [i32; 3] = [256, 0, -62];
#[allow(dead_code)]
const SKULL_YAW: i16 = 0x4000;
/// The `swtest` hook: Link in front of the first Skullwalltula (283, 478, 357; the test build hangs it 80 lower; the floor of that ledge is at 360), facing it, and inside its sphere.
#[allow(dead_code)]
const SW_SPOT: [i32; 3] = [223, 360, 357];
#[allow(dead_code)]
const SW_TOUCH: [i32; 3] = [270, 360, 357];
#[allow(dead_code)]
const SW_YAW: i16 = 0x4000;
// (The chest skeleton, chunk 33, is in the cast bundle and in every chest room kit bundle.)
// Original object_box gTreasureChestCol, reserved actor source chunk132.
const CHUNK_CHEST_COLLISION:u32=132;
const CHUNK_KOKIRI_SWORD_GET: u32 = 34;
static MIDO_PATH_BLOB: &[u8] = include_bytes_aligned!("../../data/scenes/spot04_path_1.opth");
const CHUNK_GOSSIP:u32=57;
const CHUNK_SIGN:u32=58;
const CHUNK_RUPEE_GREEN:u32=59;
const CHUNK_RUPEE_BLUE:u32=60;
const CHUNK_RUPEE_RED:u32=61;
/// The recovery heart's drop quad (the forest's and the Deku Tree's grass both drop one).
const CHUNK_HEART_DROP:u32=63;
const CHUNK_SKYBOX: u32 = 15;
const CHUNK_TITLE: u32 = 16;
/// Link's House pre-rendered background (153 KB; streamed for the two prologue
/// beats that draw it instead of sitting in the image for the whole run).
const CHUNK_LINKHOME_BG: u32 = scene_runtime::SceneId::LinkHome.bundle().rooms[0];

const CHUNK_KOKIRI_SHOP_BG: u32 = scene_runtime::SceneId::KokiriShop.bundle().rooms[0];
const CHUNK_KOKIRI_SHOP_COL: u32 = scene_runtime::SceneId::KokiriShop.bundle().col;
const CHUNK_KOKIRI_SHOP_PRM: u32 = scene_runtime::SceneId::KokiriShop.bundle().rooms[1];
const CHUNK_KEEPER: u32 = 35;
const CHUNK_DEKU_SHIELD: u32 = 36;
const CHUNK_SHOP_SHELVES: u32 = 37; const CHUNK_SHOP_GOODS: u32 = 242; const CHUNK_SHOP_TEXTS: u32 = 243; // shop_assets.rs
const CHUNK_SFX: u32 = 41;

type InteriorAssets=(Prm<'static>, collision::Col<'static>, bg::Background<'static>,
    Option<skeleton::Skm<'static>>, Option<shopkeeper_actor::Keeper>,
    Option<Prm<'static>>, Option<Prm<'static>>);

/// Scene entry and Pause re-admission share this one typed Shop load site.
#[inline(never)]
#[optimize(size)]
fn load_admitted_interior(scene:scene_runtime::SceneId,
    actor_code:&mut scene_actors::consumer::Consumer)->Result<InteriorAssets,loader::LoadError>{
    match scene{
        scene_runtime::SceneId::KokiriShop=>unsafe{actor_code.call(scene_actors::admission::Scene::Shop,
            scene_actors::calls::SHOP_LOAD_INTERIOR,||scene_actors::calls::oot_shop_call_load_interior())}
            .map_err(scene_actors::consumer::transport)?,
        // Link's House and the Kokiri houses: the background, collision and depth proxy of the manifest row (`BundleDesc` of an interior).
        _ if scene.bundle().kind==scene_runtime::BundleKind::Interior=>{let desc=scene.bundle();
            let (prm,col,bg)=load_interior_base(desc.rooms[0],desc.col,desc.rooms[1])?;
            Ok((prm,col,bg,None,None,None,None))},
        _=>Err(loader::LoadError::Format),
    }
}
/// Shared native data transport/parser service; no actor code or constructor.
#[optimize(size)]
fn load_interior_base(bg_chunk:u32,col_chunk:u32,prm_chunk:u32)
    ->Result<(Prm<'static>,collision::Col<'static>,bg::Background<'static>),loader::LoadError>{
    let bg=bg::Background::new(loader::load_result(bg_chunk)?).ok_or(loader::LoadError::Format)?;
    if !bg.supports_proxy()||panorama::bind(bg.tail).is_none(){return Err(loader::LoadError::Format);} // the box behind the picture
    let col=collision::Col::new(loader::load_result(col_chunk)?).ok_or(loader::LoadError::Format)?;
    let prm=Prm::new(loader::load_result(prm_chunk)?).ok_or(loader::LoadError::Format)?;
    Ok((prm,col,bg))
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
#[optimize(size)]
fn load_shop_interior()->Result<InteriorAssets,loader::LoadError>{
    let (prm,col,bg)=load_interior_base(CHUNK_KOKIRI_SHOP_BG,CHUNK_KOKIRI_SHOP_COL,CHUNK_KOKIRI_SHOP_PRM)?; // the shop's text pack came with its kit (`Models::load`)
    let model=skeleton::Skm::new(loader::load_result(CHUNK_KEEPER)?).ok_or(loader::LoadError::Format)?;
    // Actual constructor after model validation, before later object reads;
    // this is a same-image leaf, not a nested resident admission callback.
    let placements=actors::Oact::new(KOKIRI_SHOP_ACTORS).ok_or(loader::LoadError::Format)?;
    let keeper=scene_actors::shop::create_keeper_checked(&placements,&model).ok_or(loader::LoadError::Format)?;
    if !placements.entries().iter().any(|entry|entry.id==0x00c2&&entry.params==0
        &&entry.pos()==[0,0,-20]&&entry.rot_y==0)
        || KEEPER_TEXTS.iter().any(|id|keeper_message(*id).is_none()){
        return Err(loader::LoadError::Format);
    }
    let shield=Prm::new(loader::load_result(CHUNK_DEKU_SHIELD)?).ok_or(loader::LoadError::Format)?;
    let shelves=Prm::new(loader::load_result(CHUNK_SHOP_SHELVES)?).ok_or(loader::LoadError::Format)?;
    if shield.num_textures!=4||shield.bytes().get(3)!=Some(&5)||shield.num_chunks!=1
        ||shield.num_verts>255||shelves.num_textures!=3||KOKIRI_SHOP_BROWSING_CAMERA.len()!=20
        ||SHIELD_TEXTS.iter().any(|id|shield_message(*id).is_none())||!shop_assets::texts_ready(){
        return Err(loader::LoadError::Format);
    }
    shop_assets::load(loader::load_result(CHUNK_SHOP_GOODS)?).ok_or(loader::LoadError::Format)?;
    Ok((prm,col,bg,Some(model),Some(keeper),Some(shield),Some(shelves)))
}

/// Bytes of one spawn record in a scene chunk (`oot-extract` col.rs `SPAWN_RECORD`): position, rotation, the player entry's `params`.
const SPAWN_RECORD: usize = 14;

/// A spawn's position, facing and `params` (start mode in bits 8..12, start camera in the low byte), and whether the scene has a place-name
/// card (uploaded here, from the chunk the spawn was just read from: the card waits in VRAM for the arrival).
fn scene_spawn(scene_id: scene_runtime::SceneId, index: u8) -> Result<([i32; 3], i16, u16, bool), loader::LoadError> {
    let blobs = scene_data::get(scene_id);
    let start = (index as usize) * SPAWN_RECORD;
    let entry = blobs.spawns.get(start..start + SPAWN_RECORD).ok_or(loader::LoadError::Format)?;
    let (pos, yaw) = read_spawn_blob(entry);
    Ok((pos, yaw, u16::from_le_bytes([entry[12], entry[13]]), place_name::load(blobs.card)))
}

fn interior_bgcam(scene: scene_runtime::SceneId) -> &'static [u8] {
    scene.bgcam()
}

#[optimize(size)]
fn interior_camera(scene: scene_runtime::SceneId) -> (Mat3I16, [i32; 3], u16) {
    let bgcam = interior_bgcam(scene);
    // A house in its pivot view: its second camera, turned to Link.
    let (record, yaw) = unsafe { (usize::from(house_view::HOUSE.record), house_view::HOUSE.yaw) };
    // A scene whose load failed after a leave has no cameras: anything will do under the retry.
    if bgcam.len() < record + 14 { return (Mat3I16::IDENTITY, [0; 3], 320); }
    let rd = |o: usize| i16::from_le_bytes([bgcam[record + o], bgcam[record + o + 1]]);
    let eye = [rd(0) as i32, rd(2) as i32, rd(4) as i32];
    let pitch = rd(6);
    let cp = fixed::cos(pitch);
    let forward = [
        fixed::sin(yaw) * cp >> 12,
        -fixed::sin(pitch),
        fixed::cos(yaw) * cp >> 12,
    ];
    let eye_q4 = [eye[0] << 4, eye[1] << 4, eye[2] << 4];
    // A 512-unit ray retains angular precision in Q4 while avoiding a
    // camera Euler convention mismatch at this steep, X-dominant viewpoint.
    let at_q4 = [eye_q4[0] + forward[0] * 2, eye_q4[1] + forward[1] * 2, eye_q4[2] + forward[2] * 2];
    let (r, t) = titlecam::look_at(eye_q4, at_q4);
    let h = titlecam::proj_for_fov((rd(12) as i32 * 4096) / 100);
    (r, t, h)
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_shop.text")]
fn shop_browsing_camera(degrees_q12: i32) -> (Mat3I16, [i32; 3], u16) {
    let data = KOKIRI_SHOP_BROWSING_CAMERA;
    let rd = |offset: usize| i16::from_le_bytes([data[offset], data[offset + 1]]);
    let eye = [i32::from(rd(0)) << 4, i32::from(rd(2)) << 4, i32::from(rd(4)) << 4];
    // Camera_SetCameraData takes s16 degrees even though EnOssan approaches
    // its cameraFaceAngle as a float. Preserve that truncation before binang.
    let face_degrees = degrees_q12 / 4096;
    let flags = rd(16);
    let yaw = rd(8).wrapping_add(if flags & 1 != 0 {
        // CAM_DEG_TO_BINANG: truncate(degrees * 182.04167 + 0.5),
        // including its asymmetric negative rounding.
        ((face_degrees * 131070 + 360) / 720) as i16
    } else { 0 });
    let pitch = rd(6);
    let cp = fixed::cos(pitch);
    let ray = [fixed::sin(yaw) * cp >> 12, -fixed::sin(pitch), fixed::cos(yaw) * cp >> 12];
    let at = core::array::from_fn(|axis| eye[axis] + ray[axis] * 2);
    let (r, t) = titlecam::look_at(eye, at);
    let fov = match rd(12) {
        -1 => 60 * fixed::ONE,
        value if value <= 360 => i32::from(value) * fixed::ONE,
        value => i32::from(value) * fixed::ONE / 100,
    };
    (r, t, titlecam::proj_for_fov(fov))
}

#[inline(never)]
#[optimize(size)]
fn apply_scene_env(scene: scene_runtime::SceneId) {
    // A LIGHT_MODE_SETTINGS scene holds its light setting 0 until an actor switches it; the outdoor scenes follow the clock.
    let (blob, fixed) = (scene.env(), scene.env_fixed());
    if let Some(e) = env::Env::new(blob) {
        let s = if fixed { e.get(0) } else { e.start_setting(NEW_GAME_DAY_TIME) };
        room::set_fog(s.fog_color, s.fog_near as i32, s.z_far as i32);
        room::set_env_lights(s.ambient, s.light1_dir, s.light1_color, s.light2_dir, s.light2_color);
    } else {
        room::clear_fog();
        room::set_env_lights((255, 255, 255), (0, 0, 0), (0, 0, 0), (0, 0, 0), (0, 0, 0));
    }
    room::set_ambient((255, 255, 255));
    room::set_ot_shift(12);
}

/// Stream a chunk from WORLD.PAK or die loudly (the disc always carries the pack;
/// a miss means a build/format mismatch, not a recoverable condition).
fn stream(id: u32) -> &'static [u8] {
    loader::require(true);
    let read = loader::load(id);
    loader::require(false);
    match read {
        Some(bytes) => bytes,
        // Not in the pack: a build fault, not the drive's.
        None => loop {},
    }
}

/// The seeds in the air as small cyan-white glows. (The child's Slingshot has no reticle: the first person view shows his arm and
/// the Slingshot, `sling_models`.)
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")]
#[optimize(size)]
fn draw_slingshot_overlay(r: &Mat3I16, t: [i32; 3], plane: i32, seeds: &[Option<[i32; 3]>; held_items::DOTS]) {
    for (i, seed) in seeds.iter().enumerate() {
        let Some(seed) = seed else { continue };
        let Some((sx, sy, _)) = project_world_point(r, t, plane, *seed) else { continue };
        // The last is a Deku Nut (`En_Arrow` ARROW_NUT), a brown glow.
        let (outer, inner) = if i == held_items::SEEDS { ((90, 60, 20), (150, 110, 50)) } else { ((40, 110, 110), (110, 150, 150)) };
        draw_navi_disc(sx, sy, 4, outer);
        draw_navi_disc(sx, sy, 2, inner);
    }
}

/// The burning stick's flame: stacked additive glows at the tip, flickering with the tick.
#[inline(never)]
#[cfg_attr(target_arch="mips", link_section = ".overlay.oot_hud.text")]
fn draw_stick_flame(r: &Mat3I16, t: [i32; 3], plane: i32, tip: [i32; 3], size: i32, tick: u32) {
    let Some((sx, sy, _)) = project_world_point(r, t, plane, [tip[0], tip[1] + 4, tip[2]]) else { return };
    let flicker = (fixed::sin((tick as i16).wrapping_mul(0x1900)) * 2) >> 12;
    let radius = |base: i32| ((base * size) >> 12) + flicker;
    draw_navi_disc(sx, sy - 3, radius(9), (120, 40, 0));
    draw_navi_disc(sx, sy - 4, radius(6), (160, 90, 0));
    draw_navi_disc(sx, sy - 5, radius(3), (120, 120, 40));
}

/// Link's held items (the Deku Stick and the item hit table) live in a static: on `run_game`'s frame they cost the
/// deepest stack of the Deku journeys about a kilobyte, which its reserve cannot spare.
static mut HELD_ITEMS: held_items::HeldItems = held_items::HeldItems::new();

// Keep late object parsing out of the large gameplay function's MIPS branches.

/// Seed the grass and lift streams separately from the frame clock.
/// Pin both for journeys so timing differences cannot change rupee income
/// or the initial orientation of the collapsing platform.
fn gameplay_seed() -> u32 {
    #[cfg(feature = "gateseed")]
    { 1 }
    #[cfg(not(feature = "gateseed"))]
    { frametime::clock() }
}

/// The normal title + gameplay flow (bypassed by the `modeltest` scene).
#[cfg(not(feature = "modeltest"))]
#[cfg_attr(feature = "guard-stab", optimize(size))]
fn run_game(mut fb: FrameBuffer) -> ! {
    #[cfg(feature = "gatelock")]
    frametime::paint_stack();
    // Cache the WORLD.PAK header so per-scene assets can be streamed from disc.
    boot_bank::init_loader();
    // One-shot GTE projection setup: screen-centre offset + focal length.
    scene::set_screen_offset(160 << 16, 120 << 16);
    scene::set_projection_plane(H_PROJ);
    room::set_proj_h(H_PROJ as i32);

    // Poll the pad once up front: the first answer of a pad runs the analog handshake, so the title/menu
    // read input from their first frame (under fast-boot an unprepared pad misses the first presses).
    let _ = padtap::read_pad();

    // Boot straight into the file-select menu (skip the title), for capturing /
    // iterating on it without driving the pad through the title.
    #[cfg(feature = "menuonly")]
    {
        boot_bank::init_menu();
        loop {
            let _ = boot_bank::show_menu(&mut fb);
        }
    }

    #[cfg(feature="skipfront")]
    let startup=save_startup::Startup::new_file(0,None);

    // ── Title / intro: a Hyrule Field fly-through (the field room rendered
    // under a choreographed camera) until START/CROSS. The field's textures own
    // the texture region for the duration; gameplay re-uploads it on exit.
    // Skipped by the `skipfront` feature (boot straight into the Deku Tree).
    #[cfg(not(feature = "skipfront"))]
    let startup = boot_bank::start_frontend(&mut fb);
    let file_slot=startup.slot;
    let new_game=startup.entrance.is_none(); let publications=boot_bank::gameplay_init(); // the one-shot uploads, then the bank retires (before the arena reset)

    // ── Gameplay room (replaces the field in the texture region) ──
    // Stream the Kokiri bundle (3 rooms + scene collision + child Link) from the
    // disc into the loader arena -- this is the per-scene load. `reset()` discards
    // the title's streamed assets (the shared arena IS the unload). The 3 rooms
    // are indexed by room number; crossing an En_Holl boundary (below) swaps the
    // rendered one, re-uploading its textures to VRAM.
    loader::reset();
    // Common Player geometry and numeric Dyna backing outlive scene doors.
    // No scene bank/reference lies below the removable forest bundle mark.
    let skm = skeleton::Skm::new(stream(CHUNK_CHILD_LINK));
    let background_words=loader::reserve_scene_words(dyna_owners::BACKING_BYTES/4)
        .expect("native Dyna registry admission");
    assert_eq!(core::mem::size_of::<[dyna_owners::Slot;dyna_owners::CAPACITY]>(),dyna_owners::BACKING_BYTES);
    let background_slots=unsafe{&mut *background_words.as_mut_ptr().cast::<[dyna_owners::Slot;dyna_owners::CAPACITY]>()};
    let mut background_owners=dyna_owners::Owners::new(background_slots,0);
    let box_geometry_words=loader::reserve_scene_words(80).expect("native Box geometry backing");
    // The Room 0 floor web's transformed collision (16 vertices, 22 polygons).
    let web_geometry_words=loader::reserve_scene_words(120).expect("native web geometry backing");
    let mut forest_bundle_mark=Some(loader::mark());
    let mut tree_room_slot:Option<&'static mut [u32]>=None;
    let mut rooms:[Option<&'static [u8]>;3]=[
        Some(stream(CHUNK_KOKIRI_R0)),Some(stream(CHUNK_KOKIRI_R1)),Some(stream(CHUNK_KOKIRI_R2)),
    ];
    let mut cur_room: usize = 0;
    let mut prm = scene_bundle::ScenePrm::live(match rooms[cur_room].and_then(Prm::new) {
        Some(p) => p,
        None => {
            loop {}
        }
    });

    // Scene collision (streamed) + transitions (tiny, kept embedded). Then, when play starts in Kokiri Forest with no prologue beat to draw over the room bands, every room's textures go up (`settle_kokiri_rooms`) where room 0's always went, before the music clock starts; a new game's prologue does it after the wake-up beat, a cold start into another scene not at all. (Six lines, as before: the sample profile is keyed by line offsets, pgo/README.md.)
    let mut kokiri_col_bytes = Some(stream(CHUNK_KOKIRI_COL));
    let mut col = kokiri_col_bytes.and_then(collision::Col::new);
    if (!new_game || cfg!(any(feature = "roomtest", feature = "nightmareonly", feature = "skipprologue")))
        && startup.entrance.and_then(scene_runtime::respawn).map_or(true, |e| e.scene == scene_runtime::SceneId::Kokiri) {
        settle_kokiri_rooms(&mut rooms, &mut kokiri_col_bytes, &mut col, &mut prm, cur_room, &fb); }
    let trn = transitions::Trn::new(TRN_BLOB);
    // Room 0's real actor list + the static actor models we render from it.
    let oact = actors::Oact::new(ROOM0_ACT_BLOB);
    let gossip: Option<Prm> = None;
    let sign: Option<Prm> = None;
    let rupee_green: Option<Prm> = None;
    let rupee_blue: Option<Prm> = None;
    let rupee_red: Option<Prm> = None;
    let sword_room_actors = actors::Oact::new(ROOM2_ACT_BLOB);
    // The static actor models' textures ride in the actor VRAM band with the
    // skeletons (order = `vram::ACTOR_MODEL_*`).
    let mut actor_model_prms: [Option<&Prm>;vram::NUM_ACTOR_MODELS] = [
        gossip.as_ref(),
        None,
        sign.as_ref(),
        rupee_green.as_ref(),
        rupee_blue.as_ref(),
        rupee_red.as_ref(),
        None,
        None, // native stick get-item, streamed after the prologue
        None, None, None, None, None, None, None, None, // (slots 8..15, the last the room kit's reward) original Mouth object is also streamed after the prologue; the heart drop quad likewise; Gohma's doorway block (the lair's kit)
    ];
    // Link is needed by the house and nightmare; forest villagers load later.
    if let Some(ref s) = skm {
        vram::upload_gameplay_actors(s, None, None, None, None, &actor_model_prms, None);
        #[cfg(feature = "emulator-telemetry")]
        for i in 0..vram::NUM_ACTOR_MODELS {
            let n = vram::actor_model_slots(i).iter().filter(|s| s.valid).count() as u32;
            let total = actor_model_prms[i].map_or(0, |p| p.num_textures as u32);
            dbg_stat("ACTOR_MODEL ", i as u32);
            dbg_stat(" valid=", n);
            dbg_stat(" of=", total);
            telemetry::dprint("\n");
        }
    }

    // Gameplay HUD heart sprite -> a free VRAM corner (X>=960, clear of room and
    // actor textures, so room swaps don't disturb it). Uploaded once.
    // (The HUD sprites, button atlas, item icons, minimap, shadows, Navi's and the hit marks' images, the sound
    // effects bank, the font under skipfront and the textbox backgrounds were uploaded by boot_bank::gameplay_init,
    // boot-bank code that runs before the gameplay arena reset above and is gone with the bank.)
    //
    //
    //

    //
    //
    //
    //
    //
    //
    let mut pad = PadTracker::new();

    //
    //
    //
    #[cfg(not(feature = "skipfront"))]
    if !font::ready() {
        loop {}
    }
    //

    // Background music (SPU voices 4-17; SFX keeps 0-3 and 18-23). After sfx::init so the
    // SPU is already initialised and the music bank knows where the sound effects end.
    // The music counts wall-clock time from Timer 1 (see frametime::music_updates).
    frametime::start_clock();
    music::init();
    let mut frame: u32 = 0;
    // Play_Init clears gameplayFrames. The pause loop skips both clocks,
    // but the session clock also drives input traces across scene changes.
    let mut scene_start = 0u32;
    let gossip_stone_msg = message::Message::new(GOSSIP_STONE_MSG_BLOB);
    // The gameplay dialogue (textId -> message) is not resident: each object kit carries a text pack that loads with
    // the kit (`gameplay_objects::Models::texts`, `text_pack::message`), so a message costs disc space and its kit's
    // arena, never resident RAM, and opening one reads no disc (a binary search in the pack).
    // A message borrows the kit's arena: valid until the kit is released at the next scene change.
    // (These lines keep run_game's line count: the sample profile is keyed by line offsets, pgo/README.md.)
    let mut gameplay_msg: Option<message::Dialogue<'_>> = None; let mut token_freeze = gold::TokenFreeze::default();
    let mut keeper_skm: Option<skeleton::Skm<'static>> = None;
    let mut keeper_actor: Option<shopkeeper_actor::Keeper> = None;
    let mut shop_shield: Option<Prm<'static>> = None;
    let mut shop_shelves: Option<Prm<'static>> = None;
    let mut shop_shelf: Option<shop_purchase::Shelf> = None;
    let mut shop_input = shop_purchase::ShelfInput::new();
    let mut shop_purchase = shop_purchase::Purchase::new();
    let mut shop_closing_ticks: u8 = 0;
    let mut shop_shield_rotation: i16 = 0;
    let mut shop_out_of_stock = false;
    let mut choice_input = message::ChoiceInput::new();
    // gSaveContext.save.info.playerData.rupees (child wallet holds 99).
    let save = unsafe {
        // The selected save was validated and opened while frontend code was
        // live. Only an empty/explicit new-file choice initializes fresh RAM.
        if new_game {
            SAVE_CONTEXT.reset_new_game(); if cfg!(any(feature = "roomtest", feature = "nightmareonly", feature = "skipprologue")) { SAVE_CONTEXT.set_info(0x00, true).unwrap(); } // a test start skips Saria's greeting with the prologue (INFTABLE_SARIA_GREETED_LINK)
            SAVE_CONTEXT.entrance_index=if cfg!(any(feature = "roomtest", feature = "nightmareonly", feature = "skipprologue")) {0x0ee} else {0x0bb}; // the prologue ends in Link's House (a test start: Kokiri spawn 0)
        }
        &mut SAVE_CONTEXT
    };
    let mut scene_flags = save.enter_scene(scene_runtime::SceneId::Kokiri.original_id()).unwrap();
    let mut chest_actor=unsafe{&mut *core::ptr::addr_of_mut!(CHEST_ACTORS)};
    let mut treasure_light:Option<scene_actors::treasure_light_profile::World>=None;
    let mut treasure_light_inside=false;
    let mut item_get_flow = save::item_get::ItemGet::new();
    // 0 opening, 1 presentation animation, 2 owned reward textbox.
    let mut item_get_phase: Option<u8> = None;
    let mut sword_pending_chest = false;
    let mut sword_pending_talk: Option<(u16,u16)> = None;
    let mut sword_awards: u32 = 0;
    let mut chest_motion: Option<actors::chest_motion::ChestMotion> = None;
    let mut item_camera: Option<chest_camera::ChestCamera> = None;
    #[cfg(feature = "savecheck")]
    {
        scene_flags.set_switch(31, true).unwrap();
        scene_flags.set_switch(32, true).unwrap();
        update_save_receipt(&scene_flags);
    }
    // Play owns Link, rupees, and the Kokiri actor state across both scenes.
    // The house borrows a temporary allocation above the Kokiri live set.
    let mut scene_id = scene_runtime::SceneId::Kokiri;
    unsafe { OOT_SCENE_ID = 85; }
    let mut interior_bg: Option<bg::Background<'static>> = None;
    let mut proxy_is_panorama = false;
    let mut interior_mark: Option<usize> = None;
    let mut exit_transition: Option<scene_runtime::Transition> = startup.entrance.or((new_game && save.entrance_index == 0x0bb).then_some(0x0bb))
        .and_then(scene_runtime::respawn).map(|route| {
            let mut transition=scene_runtime::Transition::new(route);
            // Cold-open resolves before any old world is shown; retain normal
            // load failure/retry and scene ownership through the black boundary.
            transition.tick=route.fade.ticks()-1;transition
        });
    let mut cold_start_pending=exit_transition.is_some(); let prologue_house=new_game && cold_start_pending; let card_start_elsewhere=!new_game && startup.entrance.and_then(scene_runtime::respawn).map_or(false, |e| e.scene != scene_runtime::SceneId::Kokiri); // a file opened from the card into another scene: its load admits its own clips (the Kokiri rooms stay whole for it, so the Kokiri clips would not fit) // the prologue's last beat hands to the House
    // A cold start resolves its scene through `exit_transition` and starts that scene's music when the
    // load completes; every other start is in Kokiri Forest.
    // Even files that will open in another scene first load the Forest kit.
    // plan_begin replaces the finished boot upload and room plan. The destination
    // takes its own plan when the actual transition begins.
    loader::plan_begin(scene_id.original_id() as u8, 0xFE); // boot source, distinct from a Forest reload
    if !cold_start_pending { music::enter_scene(scene_id); }
    let mut load_failure: Option<loader::LoadError> = None;
    // The previous frame's overlays, drawn when it is presented (see below).
    let mut pending_overlay: Option<Overlay<'_>> = None;
    let mut grass_burst_pos = [0i32; 3];
    let mut grass_burst_timer = 0u8;

    // Spawn Link at the scene's real spawn-0 player entry (pos + facing), taken
    // from the ROM scene data exactly as OoT's `Scene_CommandPlayerEntryList`
    // resolves it. Settle to the floor under that XZ (as OoT physics would),
    // keeping the entry Y if there's no sane floor there.
    #[allow(unused_mut)]
    let (mut spawn_pos, mut spawn_yaw) = read_spawn();
    // Capture-only: start on the raised y=120 plateau facing +X so holding
    // forward walks Link off its edge (a ledge drop + landing on the y=0 ground).
    #[cfg(feature = "ledgetest")]
    {
        spawn_pos = [-498, 120, 650];
        spawn_yaw = 0x4000;
    }
    // Capture-only: start west of the two green rupees at (-537, 1, 194) and
    // (-459, 1, 181) facing +X, so walking forward collects them and ends near
    // the Kokiri villagers on the village floor.
    #[cfg(feature = "npctest")]
    {
        spawn_pos = [10, 0, -470];
        spawn_yaw = 0;
    }
    // Capture-only: start on the village floor south of Saria's house door
    // (exit polys 69/70 at ~(517, 1, 719)) facing +Z, and walk onto the exit.
    #[cfg(feature = "exittest")]
    {
        spawn_pos = [517, 1, 640];
        spawn_yaw = 0;
    }
    // Capture-only: start in front of the En_Kanban sign at (49, -80, 967)
    // (which faces -Z), looking at it, and press A on tick 30 to read it.
    #[cfg(feature = "signtest")]
    {
        spawn_pos = [30, -80, 920];
        spawn_yaw = fixed::yaw_of(49 - 30, 967 - 920);
    }
    let mut spawn = spawn_pos;
    if let Some(ref c) = col {
        // Snap to the floor under the spawn XZ. Query well ABOVE the entry Y so a
        // floor that sits above the stored Y is still found (some entries store a
        // Y below their floor); accept any floor within a generous range.
        if let Some(fy) = c.floor_y(spawn[0], spawn[2], spawn[1] + 400) {
            if (fy - spawn[1]).abs() < 2000 {
                spawn[1] = fy;
            }
        }
    }
    // Faithful z_player.c Link (s16 facing) + the Camera_Normal1 follow camera,
    // initialised behind him exactly as Camera_InitDataUsingPlayer does.
    // Gameplay skeletons (Link, villagers) take the scene's light rig.
    room::set_skel_lit(true);
    let mut link = player::Player::new(spawn, spawn_yaw);
    if let Some(ref s) = skm { link.start_idle(s); }
    // Navi, hovering by Link (`FAIRY_NAVI`, spawned by `Player_Init`).
    let mut navi = navi::Navi::new([spawn[0], spawn[1] + 40, spawn[2]]);
    // Construct the numeric camera only after its code owner is admitted.
    let mut prev_pad = PadState::NONE;

    // The pad is already in analog mode (dual-stick when a DualShock is up): the boot poll ran the handshake.

    // Depth fog from the scene's own env light settings (colour + the real fog
    // near/far ramp), so each scene fogs faithfully and the title's field fog
    // doesn't leak in.
    match env::Env::new(scene_runtime::SceneId::Kokiri.env()) {
        Some(e) => {
            let s = e.start_setting(NEW_GAME_DAY_TIME);
            room::set_fog(s.fog_color, s.fog_near as i32, s.z_far as i32);
            // Room geometry now carries real normals, so relight it from the
            // scene's own env rig (ambient + directional lights) -- the same
            // faithful path the title uses.
            room::set_env_lights(
                s.ambient,
                s.light1_dir,
                s.light1_color,
                s.light2_dir,
                s.light2_color,
            );
        }
        None => {
            room::clear_fog();
            room::set_env_lights((255, 255, 255), (0, 0, 0), (0, 0, 0), (0, 0, 0), (0, 0, 0));
        }
    }
    // The culling tour flies scenes whose fog is not this scene's: no fog, so
    // the far cull cannot hide anything either.
    #[cfg(feature = "culltour")]
    room::clear_fog();
    // Non-lit path (flat decals / baked-shade actors): full-bright.
    room::set_ambient((255, 255, 255));
    // Reset the title's wide depth range to the fine one (Kokiri is a tight scene).
    room::set_ot_shift(12);

    // Backdrop behind the room. Kokiri Forest's skybox id is 0x1D, which the
    // N64 never draws: it fills the whole screen with the scene's fog colour
    // instead, so the haze past the far geometry is one flat cream. A scene
    // whose skybox is set (or whose blob predates the id) keeps the day sky:
    // `SKYBOX_NORMAL_SKY` at 10am is the solid `vr_fine1` day sky, drawn as
    // the screen-space gradient the title uses (the real zenith/horizon
    // colours, not the textured vr dome).
    let day_sky = match env::Sky::new(SKY_BLOB) {
        Some(sky) => {
            let (zenith, horizon) = sky.config(env::SKY_DAY);
            // Lower band the terrain covers: the horizon haze, darkened (as the title).
            let ground = (horizon.0 / 2, horizon.1 / 2, horizon.2 / 2);
            Backdrop::Gradient(zenith, horizon, ground)
        }
        None => Backdrop::Flat((0, 0, 24)),
    };
    let sky_colors = match env::Env::new(scene_runtime::SceneId::Kokiri.env()) {
        Some(e) if e.skybox_id() == Some(env::SKYBOX_UNSET_1D) => Backdrop::Fog,
        _ => day_sky,
    };
    // ── New-game prologue, beat 1: Link's House sleep narration ──
    // A newly-created save starts at ENTR_LINKS_HOUSE_0 + CS_INDEX_1, i.e.
    // gLinkHouseIntroSleepCs. This is the close sleeping-Link shot plus the
    // Great Deku Tree's opening narration.
    #[cfg(not(any(feature = "roomtest", feature = "nightmareonly", feature = "skipprologue")))]
    if new_game {
        // The sleep beat precedes the high-water nightmare assets. Its HUD
        // epoch ends completely before that tail is released for the riders;
        // no actor state, handle, callback or message loan crosses the epoch.
        loader::require(true); let mut intro_code=scene_actors::consumer::Consumer::new(publications,
            scene_actors::admission::Scene::Hud,scene_actors::calls::site_range(),scene_actors::Class::Overworld).expect("sleep HUD admission"); loader::require(false);
        need(&mut intro_code,scene_actors::admission::Scene::Forest);
        let bg_mark = loader::mark();
        if let Some(bg) = bg::Background::new(stream(CHUNK_LINKHOME_BG)) {
            if panorama::bind(bg.tail).is_some() { scoped_opening!(intro_code,PROLOGUE_OPENING_SLEEP,oot_prologue_call_opening_sleep(
                &mut fb, &bg, skm.as_ref())); }
            scene::set_projection_plane(H_PROJ);
            room::set_proj_h(H_PROJ as i32);
        }
        room::flush_wait();gpu_wait_idle();
        loader::release(bg_mark);
        unsafe{
            intro_code.retire(scene_actors::admission::Scene::Forest).expect("sleep opening retirement");
            intro_code.retire(scene_actors::admission::Scene::Hud).expect("sleep HUD retirement");
            intro_code.release_empty().expect("sleep HUD workspace retirement");
        }
    }

    // The nightmare beat's assets (~600 KB: field, two horses, three riders) are
    // streamed only when the prologue plays, on top of the Kokiri bundle, and
    // handed back once the beat is over. A `skipprologue` build never loads them.
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_mark = loader::mark();
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_field = if new_game {Prm::new(stream(CHUNK_FIELD))}else{None};
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_zelda_horse = if new_game {skin::PrmSkin::new(stream(CHUNK_ZELDA_HORSE))}else{None};
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_ganon_horse = if new_game {skin::PrmSkin::new(stream(CHUNK_GANON_HORSE))}else{None};
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_ganon_rider = if new_game {skeleton::Skm::new(stream(CHUNK_GANON_RIDER))}else{None};
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_zelda_rider = if new_game {skeleton::Skm::new(stream(CHUNK_ZELDA_RIDER))}else{None};
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let (nightmare_impa_rider, nightmare_drawbridge) = if new_game {(skeleton::Skm::new(stream(CHUNK_IMPA_RIDER)), Prm::new(stream(CHUNK_HANEBASI)))}else{(None, None)};
    // The horses pose and skin into one shared workspace above the beat's chunks (each is posed just before it is drawn).
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_skin_ws = [nightmare_zelda_horse.as_ref(), nightmare_ganon_horse.as_ref()].iter().flatten().map(|h| h.workspace_words()).max()
        .and_then(|words| loader::reserve_scene_words(words).ok());
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_env = env::Env::new(FIELD_ENV_BLOB);
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    let nightmare_sky = env::Sky::new(SKY_BLOB);

    // ── New-game prologue, beat 2: Hyrule Field nightmare ──
    // Link's House sleep cutscene destinations to Hyrule Field with CS_INDEX_0:
    // Zelda/Impa flee and Ganondorf appears. The horses use En_Viewer's real
    // SKIN assets; Zelda, Impa and Ganondorf use their cutscene SKM bakes with
    // the same channel cues as the original actor.
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    if let (
        Some(field),
        Some(zelda_horse),
        Some(ganon_horse),
        Some(skin_ws),
        Some(zelda_rider),
        Some(impa_rider),
        Some(ganon_rider),
    ) = (
        nightmare_field.as_ref(),
        nightmare_zelda_horse.as_ref(),
        nightmare_ganon_horse.as_ref(),
        nightmare_skin_ws,
        nightmare_zelda_rider.as_ref(),
        nightmare_impa_rider.as_ref(),
        nightmare_ganon_rider.as_ref(),
    ) {
        vram_map::begin_loan(); vram::upload(field);
        // The actors' upload (vram::upload_nightmare_actors) runs in the Nightmare image, before the beat.
        nightmare_beat(&mut fb, field, Some(zelda_horse), Some(ganon_horse), skin_ws, Some(zelda_rider), Some(impa_rider), Some(ganon_rider), skm.as_ref(), nightmare_drawbridge.as_ref(), nightmare_env.as_ref(), nightmare_sky.as_ref());
        // The beat's drawing code is the Nightmare owner's (`scene_actors::nightmare`): `nightmare_beat` admits it alone, runs the beat
        // and gives the workspace back (the beat's assets leave the loader arena room for that one small image only).










        // Restore Kokiri room + child-Link / Kokiri texture ownership after the
        // field beat.
        vram_map::end_loan(); let owed = settle_room(&prm, &fb);
        // (the house panorama of the wake-up beat covers the same bands: its loan ends the same way, see `settle_room`)
        if let (true, Some(s)) = (owed & vram_map::ACT_BITS != 0, skm.as_ref()) {
            vram::upload_gameplay_actors(s, None, None, None, None, &actor_model_prms, None);
        }
        scene::set_projection_plane(H_PROJ);
        room::set_proj_h(H_PROJ as i32);
        match env::Env::new(scene_runtime::SceneId::Kokiri.env()) {
            Some(e) => {
                let s = e.start_setting(NEW_GAME_DAY_TIME);
                room::set_fog(s.fog_color, s.fog_near as i32, s.z_far as i32);
                room::set_env_lights(
                    s.ambient,
                    s.light1_dir,
                    s.light1_color,
                    s.light2_dir,
                    s.light2_color,
                );
            }
            None => {
                room::clear_fog();
                room::set_env_lights((255, 255, 255), (0, 0, 0), (0, 0, 0), (0, 0, 0), (0, 0, 0));
            }
        }
        room::set_ambient((255, 255, 255));
        room::set_ot_shift(12);
    }
    // The beat is over: the field, horses and riders are no longer referenced.
    #[cfg(not(any(feature = "roomtest", feature = "skipprologue")))]
    loader::release(nightmare_mark);

    // Prop init calls belong to the forest code owner. The nightmare uses no
    // prop runtime; initialize only after its tail is released, before the
    // native Kokiri flythrough first draws/updates these original placements.
    loader::require(true); let mut actor_code=scene_actors::consumer::Consumer::new(publications,
        scene_actors::admission::Scene::Hud,scene_actors::calls::site_range(),scene_actors::Class::Overworld).expect("actor code metadata/admission"); loader::require(false);
    need(&mut actor_code,scene_actors::admission::Scene::Pause);

    let mouth=unsafe{&mut *core::ptr::addr_of_mut!(MOUTH)}; *mouth=None; let greeting=unsafe{&mut *core::ptr::addr_of_mut!(GREETING)}; *greeting=None; let ending=unsafe{&mut *core::ptr::addr_of_mut!(ENDING)}; *ending=None; let farewell=unsafe{&mut *core::ptr::addr_of_mut!(FAREWELL)}; *farewell=None; // the Deku Tree's mouth and Saria's greeting (EnSa_Init, SARIA_TYPE_GREETING): statics, off run_game's frame
    let mut mouth_collision:Option<collision::Col<'static>>=None;
    let mut mouth_choice=message::ChoiceInput::new();
    // The Deku Tree room 0 floor web (Bg_Ydan_Sp), owned by the Dungeon code owner.
    let mut web_world:Option<web_world::World>=None;
    /* The Deku Tree room's Door_Shutters (Dungeon owner), Link's walk through the accepted one and the surprise frame once its bars dropped. */ let mut door_tour=0usize; let mut door_hook_room:Option<i8>=None; let mut tree_doors=tree_door::Set::EMPTY;unsafe{PUZZLES=puzzle_world::Set::EMPTY;(*core::ptr::addr_of_mut!(ROOM_PUZZLES)).clear();} let mut door_walk:Option<tree_door::Walk>=None; let mut door_surprise:Option<usize>=None; let mut web_disabled=0i32; let mut gohma:Option<&'static mut gohma_world::World>=None;
    // The Deku Tree room 0 Deku Babas (En_Dekubaba 0055), also owned by the Dungeon code owner.
    let mut deku_babas:Option<dekubaba_world::World>=None;
    // The room's Skulltulas (En_St 0037), owned by the Skulltula code owner.
    let mut skulltulas:Option<skulltula_world::World>=None;
    // The room's Skullwalltulas (En_Sw 0095), owned by the Skullwalltula code owner.
    let mut skullwalls:Option<skullwall_world::World>=None;
    let mut native_attention=attention_frame::Runtime::default();
    let mut native_reticle=attention_reticle::Reticle::new();
    let mut reticle_initialize=true;
    let mut mouth_attention_cache=([0;3],[0;3]);
    let mut mido_attention_cache=([0;3],[0;3]);
    let mut props_attention_player=[0;3];
    // ONE scratch backing is reused for the body tick and end-category LOS. The transformed
    // Bg_Treemouth COL (27 vertices, 42 polygons, one surface type, one camera setting) is 866
    // bytes: 217 words is the least that holds it (216 was two bytes short, so the Mouth's
    // first tick in room 1 would panic).
    let mut background_scratch=[0u32;218];
    // Original static actor objects are needed only for ordinary forest play.
    // Stream after nightmare release and before every interior rollback mark.
    // (The heart quarters went up in boot_bank::gameplay_init.)


    need(&mut actor_code,scene_actors::admission::Scene::Mode);
    // (A start in Kokiri Forest settled its rooms' textures above, before the music clock started: here, after the admission and
    // the music, the settle moved the music's phase against the gameplay that follows and showed as sequencer time in busy-run.)
    //
    //
    //
    //
    //
    // A new game's wake-up beat below draws over the modal band: its art goes up after that beat instead.
    if !new_game || cfg!(any(feature = "roomtest", feature = "nightmareonly", feature = "skipprologue")) { loader::require(true); upload_pause_art(&mut actor_code).expect("pause art upload"); loader::require(false); }
    // Fixture for the post-Tree room kit. The actual drop, proximity,
    // item transaction, textbox and refill all run on normal gameplay code.
    #[cfg(all(feature = "forestwalk", feature = "gatelock"))]
    if option_env!("OOT_FOREST_REFILL").is_some() {
        save.inventory.owned_equipment |= 1;
        save.inventory.items[6] = c_items::SLINGSHOT;
        save.inventory.ammo[6] = 18;
        save.inventory.upgrades |= 1 << 14;
        save.equipment.button_items[2] = c_items::SLINGSHOT;
    }
    // One-heart fixture for En_Kusa table 2. Only the initial health
    // and RNG seed are fixed. Roll, movement and healing use live actors.
    #[cfg(all(feature = "forestwalk", feature = "gatelock"))]
    if option_env!("OOT_FOREST_HEAL").is_some() { save.health=0x10; }
    gameplay_objects::select_pickups(save);
    let mut objects_slot=core::mem::MaybeUninit::uninit();loader::require(true);admit_scene_models(&mut actor_code,gameplay_objects::Kit::Forest,true,&mut objects_slot).unwrap_or_else(|_|{
        loop{}
    });loader::require(false);
    let mut objects=unsafe{objects_slot.assume_init_mut()};
    // Asset views survive mode eviction; actor constructors run only after
    // the scene image is admitted, never while mode code occupies its tail.
    unsafe{actor_code.retire(scene_actors::admission::Scene::Mode).expect("initial object code retirement");}
    need(&mut actor_code,scene_actors::admission::Scene::Forest);
    let meadow_placements=actors::Oact::new(ROOM1_ACT_BLOB);
    let mut actor_world = actors::LocalActorSystem::uninit();
    scoped_actor!(actor_code, Forest, FOREST_CREATE_PROPS, oot_forest_call_create_props(&mut actor_world,oact.as_ref(), sword_room_actors.as_ref(),meadow_placements.as_ref()));
    actor_world.snap_grass_floor(|position| col.as_ref()?.grass_floor(position));
    let ko_focus_y=objects.kokiri_boy.as_ref().map_or(36,|s|unsafe {
        POSE.compute_q12(s,0,0,&skeleton::rot_y16(0));(POSE.pos[14][1]/100).clamp(20,60)
    });
    let mut held_sword=sword::Sword::new(); let held_items=unsafe{&mut *core::ptr::addr_of_mut!(HELD_ITEMS)};
    let mut held_guard=shield_guard::Guard::new(link.pos);
    let mut body_hit=player_hit::Hurt::new();
    #[cfg(any(feature="hittest",feature="hanghit"))]
    let (mut gate_hit_prev,mut gate_hit_fired)=(false,false);
    let baba_placements=actors::Oact::new(ROOM1_ACT_BLOB);
    // Original room1 actor Init is deferred until Room_RequestNewRoom;
    // room0 and room2 do not eagerly reserve a third set of placements.
    let mut baba_world:Option<karebaba_actor::World>=None;
    let mut baba_room_active=false;
    let mut drop_random = collectible::Random(gameplay_seed());
    #[cfg(all(feature = "forestwalk", feature = "gatelock"))]
    if option_env!("OOT_FOREST_HEAL").is_some() { drop_random.0=86; }
    let mut drop_scene = scene_runtime::SceneId::Kokiri;
    let mido_path = mido::Path::new(MIDO_PATH_BLOB);
    let mut mido_actor = oact.as_ref().zip(mido_path.as_ref())
        .and_then(|(actors, path)| scoped_actor!(actor_code, Forest, FOREST_CREATE_MIDO, oot_forest_call_create_mido(actors, Some(path), save)));
    if let (Some(actor), Some(model)) = (mido_actor.as_mut(), objects.mido_skm.as_ref()) { scoped_actor!(actor_code, Forest, FOREST_INITIALISE_MIDO, oot_forest_call_initialise_mido(actor,model)); }
    if let Some(ref s) = skm {
        objects.upload_actor_atlas(s);
    }
    scoped_actor!(actor_code,Forest,FOREST_VALIDATE_RESOURCES,oot_forest_call_validate_resources(&objects));

    // ── New-game prologue, beat 3: Deku Tree -> Navi -> Kokiri flythrough ──
    // Plays the real `gKokiriForestIntroNaviFlyingCs` camera over Kokiri Forest,
    // with real message-table dialogue and a lightweight PS1 fairy glow driven by
    // the cutscene's channel-8 Navi cues. It hands off to the wake-up beat below.
    #[cfg(not(any(feature = "roomtest", feature = "nightmareonly", feature = "skipprologue")))]
    if new_game {
        // The Deku Tree clearing is Kokiri room 1; the flythrough starts there.
        let tree_room=rooms[1].and_then(Prm::new);
        scoped_opening!(actor_code,PROLOGUE_OPENING_NAVI,oot_prologue_call_opening_navi(
            &mut fb,&prm,tree_room.as_ref(),sky_colors,Some(&actor_world),objects.gossip.as_ref(),
            objects.grass_bank.as_ref().map(|bank| &bank.grass),
            objects.grass_bank.as_ref().map(|bank| &bank.bush),
            objects.grass_bank.as_ref().map(|bank| &bank.stump),objects.sign.as_ref(),objects.kokiri_boy.as_ref(),objects.kokiri_girl.as_ref(),objects.mido_skm.as_ref(),
            objects.treemouth_model.as_ref()));
        scene::set_projection_plane(H_PROJ);
        room::set_proj_h(H_PROJ as i32);
    }

    // ── New-game prologue, beat 4: Navi wakes Link ──
    // Kokiri's `CS_DEST_LINKS_HOUSE_INTRO` sets CS_INDEX_0, not CS_INDEX_1. This
    // is the wake-up cutscene with Navi's "Hello, Link!" / "I'm Navi" dialogue.
    #[cfg(not(any(feature = "roomtest", feature = "nightmareonly", feature = "skipprologue")))]
    if new_game {
        // Navi's model loans ended above. Wakeup consumes only common Link and
        // its own background; retire the unused Forest kit before its DMA.
        // Numeric prop/Mido identities remain unchanged across this beat.
        room::flush_wait();gpu_wait_idle();
        unsafe { objects.retire_all_clips(); }
        unsafe { actor_code.retire(scene_actors::admission::Scene::Forest).expect("pre-wakeup forest retirement"); }
        need(&mut actor_code,scene_actors::admission::Scene::Mode);
        let object_mark=objects.mark;
        unsafe { retire_scene_models(&mut actor_code,&mut objects); }
        loader::release(object_mark);
        unsafe { actor_code.retire(scene_actors::admission::Scene::Mode).expect("wakeup mode retirement"); }
        need(&mut actor_code,scene_actors::admission::Scene::Forest);
        let bg_mark = loader::mark();
        if let Some(bg) = bg::Background::new(stream(CHUNK_LINKHOME_BG)) {
            if panorama::bind(bg.tail).is_some() { need(&mut actor_code,scene_actors::admission::Scene::Prologue); scoped_opening!(actor_code,PROLOGUE_OPENING_WAKEUP,oot_prologue_call_opening_wakeup(&mut fb,&bg,skm.as_ref(),LINKHOME_WAKEUP_CS_BLOB)); } unsafe { scene_change::START_POSE = wake_end_pose(); }
            scene::set_projection_plane(H_PROJ);
            room::set_proj_h(H_PROJ as i32);
        }
        room::flush_wait();gpu_wait_idle();
        loader::release(bg_mark); if prologue_house { scoped_actor!(actor_code,Forest,FOREST_RETIRE_SCENE,oot_forest_call_retire_scene(&mut actor_world,&mut baba_world)); mido_actor=None; unsafe { scene_change::QUIET_LOAD = true; } } // play starts in the House: no Kokiri kit is read for it; the village's props retire with the Forest owner (as an exit retires them)
        unsafe { actor_code.retire(scene_actors::admission::Scene::Forest).expect("post-wakeup forest retirement"); } if !prologue_house {
        need(&mut actor_code,scene_actors::admission::Scene::Mode);
        // The wake-up beat was the last to draw over the room bands: the rooms' textures all go up again (from the rooms, still whole)
        // and the rooms give their texture data back before the kit loads.
        settle_kokiri_rooms(&mut rooms, &mut kokiri_col_bytes, &mut col, &mut prm, cur_room, &fb);
        loader::require(true); upload_pause_art(&mut actor_code).expect("pause art upload"); loader::require(false);
        loader::require(true); admit_scene_models(&mut actor_code,gameplay_objects::Kit::Forest,true,objects.as_slot())
            .unwrap_or_else(|_| { loop{} }); loader::require(false);
        // The Forest owner is deferred to `admit_treasure_materials`, which retires Mode and installs it once after the materials.
        // Nothing between needs the Forest's code.
        actor_code.defer(true);
        need(&mut actor_code,scene_actors::admission::Scene::Forest); let owed = settle_room(&prm, &fb);
        if let (true, Some(model)) = (owed & vram_map::ACT_BITS != 0, skm.as_ref()) {
            objects.upload_actor_atlas(model);
        } }
    }

    // The scene's intro cutscene (the real gDekuTreeIntroCs camera) is gated off
    // by default: without the Great Deku Tree actor + dialogue and with only the
    // single extracted room, its camera just pans across close shaft walls for
    // ~20 s, which reads as "stuck in a corner". Re-enable (with `dekucs`) once
    // multi-room + the tree actor exist. For now, drop straight into gameplay.
    #[cfg(feature = "dekucs")]
    {
        unsafe{actor_code.call(scene_actors::admission::Scene::Hud,scene_actors::calls::HUD_MESSAGE,||
            play_intro_cutscene(&mut fb, &prm, skm.as_ref(), link.pos_units(), (link.shape_yaw as u16) >> 8))}.expect("intro message lease");
        // The cutscene drove the projection plane from its per-frame fov; restore
        // the gameplay focal length before the follow-camera loop.
        scene::set_projection_plane(H_PROJ);
        room::set_proj_h(H_PROJ as i32);
    }

    // The world ticks at OoT's 20 Hz (R_UPDATE_RATE = 3). Each loop runs the
    // simulation ticks that came due since the last frame (one when the frame
    // keeps up; more after a slow one, see `frametime::wait_tick`), then draws.
    frametime::init();
    let mut sim_ticks = 1u32;
    let mut guard_freeze = false;
    let mut pause = pause::Pause::new();
    let mut pause_ui = pause_ui::Ui::new();
    let mut game_over = game_over::GameOver::new();
    let mut game_over_ui = game_over_ui::Ui::new();
    let mut submitted_scene_frame:Option<game_over_backdrop::SceneFrame>=None;
    let mut modal_backdrop=game_over_backdrop::Backdrop::new();
    let mut modal_objects_retired=prologue_house;
    let mut modal_actor_construct_pending=false;
    let mut modal_scene_admitted=false;
    let mut pause_backdrop=game_over_backdrop::Backdrop::new();
    let mut modal_vram_epoch:Option<gpu::RecoveryStats>=None;
    // Link's eye blink: the state `Blink` advanced to on the last tick, and the one on screen.
    let mut blink = skeleton::Blink::new();
    let mut eyes = 0u8;
    let mut eyes_shown = 0u8;
    #[cfg(any(feature = "scenetest", feature = "dekutest", feature = "fieldtest", feature = "farewelltest"))]
    let mut scene_test_phase = 0u8;
    #[cfg(any(feature = "scenetest", feature = "dekutest"))]
    let mut scene_test_tick = 0u32;
    loader::require(true); admit_treasure_materials(&mut actor_code,&mut objects).expect("initial native child destinations"); loader::require(false);
    need(&mut actor_code,scene_actors::admission::Scene::Player);
    need(&mut actor_code,scene_actors::admission::Scene::PlayerAction);
    need(&mut actor_code,scene_actors::admission::Scene::CollisionEngine);
    need(&mut actor_code,scene_actors::admission::Scene::Camera); if !prologue_house && !card_start_elsewhere { // the House's (or the opened file's scene's) load admits its own clips
    // A load that fails is tried again after the drive has had half a second to settle: the banks admitted so far
    // stay, and a failed one leaves the arena at its mark, so asking again resumes where it stopped.
    for _ in 0..3 {
        if objects.admit_action_clips(true).is_ok() { break; }
        #[cfg(feature = "consolediag")]
        diag::note_retry();
        for _ in 0..30 { vbl::wait(); }
    }
    if objects.admit_action_clips(true).is_err() { admit_initial_clips_until_done(&mut objects); } }
    let mut cam=scoped_actor!(actor_code,Camera,CAMERA_INIT,oot_camera_call_init(spawn,spawn_yaw));
    let mut focused_camera=None;
    let mut friendly_camera=focus_camera::Friendly::new();
    let mut battle_camera=focus_camera::Battle::new();
    let mut focused_mode:Option<bool>=None;
    let mut previous_camera_player=spawn.map(nf::W::units);
    let mut actor_projection=cam.view();
    loop {
        telemetry::frame_begin(frame);
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::GAME_TOP);
        #[cfg(feature = "simprof")]
        telemetry::stage_begin(telemetry::stage::UPDATE);
        // The A button's label follows what Link could talk to on the last tick
        // (`DO_ACTION_SPEAK` for villagers, `DO_ACTION_CHECK` for signs and stones).
        let mut action_label = hud::ActionLabel::None;
        for tick in 0..sim_ticks {
            // A catch-up tick: the timers that count rendered frames below also
            // advance once per extra tick, so a text box types and a grass burst
            // plays at game speed, not at the frame rate.
            let mut state = padtap::play_pad(); link.manual = padtap::in_force(); #[cfg(feature="padsteer")] steer::apply(&mut state,&padtap::read_pad2(),link.pos_units(),cam.input_dir_yaw); #[cfg(feature="ticktest")] { tick_lab::choose(&mut state.buttons); if scene_test_phase==2 && exit_transition.is_none() { if tick_lab::scrub() && unsafe{tick_lab::OOT_TICK_LAB[0]==0} { door_hook_room=Some(1); } tick_lab::drive(&mut state,&mut link,save); } } #[cfg(feature="bosspilot")] if scene_id==scene_runtime::SceneId::DekuBoss { boss_pilot(&mut state,&mut link,save,gohma.as_deref_mut(),frame); } pad.update(state.buttons.bits()); let prev_buttons = ButtonState::from_bits(pad.previous());
            let pressed_cross =
                pad.just_pressed(button::CROSS);
            let dialogue_edges = held_items::button_edges(link.gameplay_buttons(state.buttons),prev_buttons);
            let pressed_start =
                pad.just_pressed(button::START);
            if body_hit.player_dead_flag(){if !game_over.owns_input(){music::game_over();}game_over.start();}
            if game_over.owns_input(){
                if modal_backdrop.owns_mode() && matches!(load_failure,Some(loader::LoadError::Stop)) {
                    // Native menus own input only after the cached background
                    // is ready. Lost GPU/CD ownership cannot authorize an unseen
                    // manual Save or Continue, and held buttons cannot leak out.
                    prev_pad=state;frametime::pump_music();continue;
                }
                let previous=game_over.phase;
                let mapped=player::Input::from_pad(&state,&prev_pad);
                let effect=if matches!(game_over.phase,game_over::Phase::WaitGround|game_over::Phase::DelayMenu) {
                    game_over.tick_entry(body_hit.death_animation_complete())
                }else if actor_code.contains(scene_actors::admission::Scene::Mode) {
                    scoped_actor!(actor_code,Mode,MODE_TICK_GAME_OVER,oot_mode_call_tick_game_over(
                        &mut game_over,game_over::Input{x:mapped.stick_x as i8,confirm:pressed_cross,start:pressed_start}))
                }else{game_over::Effect::None};
                match effect{
                    game_over::Effect::PrepareUi=>{
                        /* The pause UI closed here when it held Mode; this keeps the closure numbering pgo/oot.prof binds by index. */ let _=||();
                        modal_backdrop.begin_mode();
                        // Copy the submitted, completed death scene before any
                        // GPU overlay/flip or retirement of texture/model owners.
                        if !modal_backdrop.ready() && !matches!(load_failure,Some(loader::LoadError::Stop)) {
                            room::flush_wait();
                            if !submitted_scene_frame.map_or(false,|f|modal_backdrop.capture(&fb,f)) {
                                // A lost completed-frame token cannot be reconstructed by
                                // retrying CD admission or copying a stale framebuffer.
                                load_failure=Some(loader::LoadError::Stop);
                            }
                        }
                        if modal_backdrop.ready() && !modal_objects_retired
                            && !matches!(load_failure,Some(loader::LoadError::Stop))
                            && (load_failure.is_none()||pressed_cross) {
                            room::flush_wait();gpu_draw_sync();
                            // Native cached-frame mode stops all old renderer
                            // consumers. These base views precede objects.mark.
                            interior_bg=None;keeper_skm=None;shop_shield=None;
                            shop_shelves=None;panorama::clear();shop_shelf=None;
                            gameplay_msg=None;item_camera=None;
                            prm.clear();col=None;
                            if actor_code.contains(scene_actors::admission::Scene::Forest) {
                                destroy_web(&mut actor_code,&mut web_world,&mut deku_babas,&mut skulltulas,&mut skullwalls,&mut actor_world,&mut background_owners,&mut link);
                                gohma_destroy(&mut actor_code,&mut gohma,&mut actor_world);tree_doors=tree_door::Set::EMPTY;unsafe{PUZZLES=puzzle_world::Set::EMPTY;(*core::ptr::addr_of_mut!(ROOM_PUZZLES)).clear();(*core::ptr::addr_of_mut!(ROOM_ACTORS)).clear_room();}dyna_pool::release_all(&mut background_owners);door_walk=None;door_surprise=None; destroy_mouth(&mut actor_code,&mut *mouth,&mut mouth_collision,&mut actor_world,&mut background_owners,&mut link);
                                retire_native_babas(&mut actor_code,&mut baba_world,&mut actor_world).expect("C7 Destroy before pool retirement");
                                retire_native_chest(&mut actor_code,&mut treasure_light,&mut objects,&mut chest_actor,&mut actor_world,&mut background_owners,&mut link).expect("native Box teardown");
                                scoped_actor!(actor_code,Forest,FOREST_RETIRE_SCENE,
                                    oot_forest_call_retire_scene(&mut actor_world,&mut baba_world));
                                mido_actor=None;modal_actor_construct_pending=true;
                            }
                            baba_world=None; // native action/pose state owns no model borrow
                            // The game-over screen can interrupt free play. The saved backdrop owns
                            // the last draw. Drop its hand view, then retire images before loading Mode.
                            unsafe{scene_actors::ocarina::OOT_OCARINA=scene_actors::ocarina::Play::new();}
                            let _=||(); // Keep run_game closure numbering for the existing profile.
                            let retired=unsafe{actor_code.retire_present(&[scene_actors::admission::Scene::Ocarina,scene_actors::admission::Scene::Dive,scene_actors::admission::Scene::Room,scene_actors::admission::Scene::Puzzles,scene_actors::admission::Scene::Gohma,scene_actors::admission::Scene::Eggs,scene_actors::admission::Scene::Door,scene_actors::admission::Scene::Skullwall,scene_actors::admission::Scene::Skulltula,scene_actors::admission::Scene::Dungeon,scene_actors::admission::Scene::TreasureLight,scene_actors::admission::Scene::Treemouth,scene_actors::admission::Scene::Box,scene_actors::admission::Scene::Karebaba,scene_actors::admission::Scene::Camera,scene_actors::admission::Scene::CollisionEngine,scene_actors::admission::Scene::PlayerAction,scene_actors::admission::Scene::Player,scene_actors::admission::Scene::Shop,scene_actors::admission::Scene::Forest])};
                            // All interior PRM/COL/SKM/panorama views above
                            // this mark were cleared after the GPU drain. Keep
                            // forest model views valid while staging Mode; the
                            // retired interior cannot consume its former data.
                            pending_overlay=None;
                            if let Some(mark)=interior_mark.take(){loader::release(mark);}
                            // Cached death frame owns presentation. All later interior
                            // views are gone; retire action clips before Mode transport.
                            unsafe{objects.retire_all_clips();}
                            let retired=retired.and_then(|_|{
                                if loader::mark()!=objects.action_mark{return Err(loader::LoadError::Stop.into());}
                                actor_code.ensure(scene_actors::admission::Scene::Mode)
                            });
                            if retired.is_ok() {
                                unsafe { retire_scene_models(&mut actor_code,&mut objects); }
                                loader::release(objects.mark);
                                if loader::mark()==objects.mark {
                                    interior_mark=None;modal_objects_retired=true;
                                    cold_start_pending=true;
                                }
                            }
                            if !modal_objects_retired {
                                load_failure=Some(retired.err().map(scene_actors::consumer::transport).unwrap_or(loader::LoadError::Stop));
                            }
                        }
                        if modal_objects_retired && !matches!(load_failure,Some(loader::LoadError::Stop))
                            && (load_failure.is_none()||pressed_cross) {
                            let ui_gpu_before=gpu::recovery_stats();
                            let prepared=actor_code.ensure(scene_actors::admission::Scene::Pause).and_then(|_|actor_code.ensure(scene_actors::admission::Scene::Mode))
                                .map_err(scene_actors::consumer::transport).and_then(|_|{
                                    scoped_actor!(actor_code,Mode,MODE_PREPARE_GAME_OVER,oot_mode_call_prepare_game_over(&mut game_over_ui))
                                });
                            match prepared{
                                Ok(())=>{load_failure=None;pending_overlay=None;game_over.ui_ready();},
                                Err(error)=>{
                                    if gpu::recovery_stats()!=ui_gpu_before{modal_backdrop.cached_pixels_lost();}
                                    load_failure=Some(error);
                                }
                            }
                        }
                    },
                    game_over::Effect::ManualSave=>{
                        room::flush_wait();
                        scoped_actor!(actor_code,Pause,PAUSE_SAVE,oot_pause_call_save(
                            // The answer goes straight to the prompt: a value through the call costs resident code.
                            save,(file_slot,scene_id.original_id(),&scene_flags),&mut game_over));
                        frametime::init();
                    },
                    game_over::Effect::Continue=>{
                        if let Ok(request)=scoped_actor!(actor_code,Mode,MODE_CONTINUE_REQUEST,
                            oot_mode_call_continue_request(save,scene_id.original_id(),&scene_flags)){
                            if let Some(transition)=request{
                                scoped_actor!(actor_code,Mode,MODE_CLOSE_GAME_OVER,oot_mode_call_close_game_over(&mut game_over_ui));
                                // Every modal asset view is drained before the
                                // same workspace can admit the returning scene.
                                if let Err(error)=unsafe{actor_code.retire(scene_actors::admission::Scene::Mode)} {
                                    load_failure=Some(scene_actors::consumer::transport(error));
                                    prev_pad=state;continue;
                                }
                                if actor_code.contains(scene_actors::admission::Scene::Forest) {
                                    scoped_actor!(actor_code, Forest, FOREST_CLEAR_RUNTIME_CURRENCY,
                                        oot_forest_call_clear_runtime_currency(&mut actor_world));
                                }
                                // Copied native decision returned before Mode
                                // eviction; no scene transport ran in that lease.
                                exit_transition=Some(transition);

                            }
                        }
                    },
                    game_over::Effect::Title=>loader::return_to_title(),
                    game_over::Effect::None=>{},
                }
                if previous==game_over::Phase::ShowWindow&&game_over.phase==game_over::Phase::SavePrompt{
                    save.deaths=save.deaths.saturating_add(1).min(999);
                }
                if game_over.pauses_world() || (modal_backdrop.owns_mode() && game_over.phase!=game_over::Phase::Respawning){
                    prev_pad=state;frametime::pump_music();continue;
                }
            }
            let textbox_open = gameplay_msg.is_some()||mouth.as_ref().map_or(false,|tree|tree.active())||greeting.is_some()||ending.is_some()||farewell.is_some();
            // Minimap_Draw: the map button outside Play_InCsMode, in the scenes whose map it draws (not the houses or the boss room).
            // The Deku Tree test builds keep SELECT for their geometry resets.
            if !cfg!(any(feature = "swtest", feature = "skulltest", feature = "babatest")) && !game_over.owns_input() && !pause.owns_input()
                && !textbox_open && item_get_phase.is_none() && !matches!(link.action,player::Action::Cutscene|player::Action::Talk)
                && !unsafe { scene_change::CUTSCENE_LAYER }
                && matches!(scene_id,scene_runtime::SceneId::Kokiri|scene_runtime::SceneId::DekuTree|scene_runtime::SceneId::HyruleField|scene_runtime::SceneId::LostWoods)
                && state.buttons.is_held(button::SELECT) && !prev_buttons.is_held(button::SELECT) {
                minimap::toggle();
            }
            let mut opened_pause = false;
            // The pause (the Pause image, installed all play): Start freezes the last scene frame and the menu
            // draws over it; nothing is retired, read or reloaded, so closing it goes straight back to play.
            if !game_over.owns_input() && !pause.owns_input() && pressed_start && !textbox_open
                && exit_transition.is_none() && item_get_phase.is_none() && !link.is_crawling() && !scene_actors::ocarina::active()
                // Play_InCsMode: a shot that halts Link (the first entry's pan of the Deku Tree), or Gohma's own scenes.
                && !onepoint::halting() && match gohma.as_deref(){Some(g)=>g.cs==0,None=>true}
                && actor_code.contains(scene_actors::admission::Scene::Pause) {
                room::flush_wait();
                if submitted_scene_frame.map_or(false,|f|scoped_actor!(actor_code,Pause,PAUSE_OPEN,oot_pause_call_open(&mut pause_ui,pause.page,&fb,pause_ui::source(f,scene_id)))) {
                    pause_backdrop.begin_mode(); #[cfg(feature = "pausegrants")] if state.buttons.is_held(button::R2) { save.inventory.dungeon_items[0] |= 6; save.inventory.quest_items |= 1 << 12 | 1 << 23 | 2 << 28; save.inventory.tokens = 12; if state.buttons.is_held(button::SQUARE) { let _ = scene_flags.set_chest(2); } } /* R2 held: the map, compass, Zelda's Lullaby, two heart pieces and 12 tokens; SQUARE too: chest 2 opened (tests/journey-deku-pause-marks.toml) */
                    pause.world_area=scene_id.map_area(); pause.open(if scene_id==scene_runtime::SceneId::DekuTree { pause::Area::DekuTree { room: cur_room as u8, floor: pause::deku_map::floor_at_q8(link.pos[1]), chest: scene_flags.saved.chest } } else if scene_id==scene_runtime::SceneId::DekuBoss { pause::Area::DekuLair } else { pause::Area::World });opened_pause=true;proxy_is_panorama=true;frametime::init();
                }
            }
            if pause.owns_input() {
                /* Six closures stood here (the pause's Mode admission and resource retries): these keep the numbering of the ones below, which pgo/oot.prof binds by index. */ let _=||();let _=||();let _=||();let _=||();let _=||();let _=||();
                let edge = |button| state.buttons.is_held(button) && !prev_buttons.is_held(button);
                let mapped = player::Input::from_pad(&state, &prev_pad);
                let resumed = scoped_actor!(actor_code,Pause,PAUSE_TICK,oot_pause_call_tick(&mut pause,pause::Input {
                    start: pressed_start,
                    confirm: pressed_cross,
                    left_page: edge(button::L1),
                    right_page: edge(button::R1),
                    stick_x: mapped.stick_x as i16,
                    stick_y: mapped.stick_y as i16, c_press: u8::from(edge(button::TRIANGLE)) | u8::from(edge(button::CIRCLE)) << 1 | u8::from(edge(button::L2)) << 2, select: edge(button::SELECT), cancel: edge(button::SQUARE),
                }, save, pause::Age::Child, (file_slot, scene_id.original_id(), &scene_flags)));
                prev_pad = state;
                // (the tracker's update at the top of the next tick makes this tick's buttons its previous state)
                // func_800F64E0: the songs are muted from the menu's first tick until it starts to close.
                music::pause_mute(!matches!(pause.phase, pause::Phase::Closing | pause::Phase::Resume | pause::Phase::Off));
                frametime::pump_music();
                unsafe {
                    OOT_PAUSE_STATE = [pause.phase as u32, pause.page as u32,
                        match pause.cursor { pause::Cursor::Grid { x, y } => u32::from(x) | (u32::from(y) << 8),
                            pause::Cursor::Left => 0x10000, pause::Cursor::Right => 0x20000 },
                        pause.ticks, frame, save.equipment.current as u32,
                        save.inventory.owned_equipment as u32, 1];
                }
                if resumed {
                    room::flush_wait();gpu_draw_sync();
                    scoped_actor!(actor_code,Pause,PAUSE_CLOSE,oot_pause_call_close(&mut pause_ui));
                    // Every owner, room, interior view and texture stayed: the next frame is a gameplay frame.
                    pause_backdrop.end_mode();pad.settle();frametime::init();
                    break;
                }
                if opened_pause { break; }
                continue;
            }
            if tick != 0 {
                grass_burst_timer = grass_burst_timer.saturating_sub(1);
            }
            unsafe { OOT_PAUSE_STATE[0] = 0; OOT_PAUSE_STATE[4] = frame; OOT_PAUSE_STATE[7] = 0; }
            // Play_Update advances the scene clock before actor updates, even in
            // rooms where the moving platform's owner is absent. Pause exits above.
            if scene_id == scene_runtime::SceneId::DekuTree {
                unsafe { (*core::ptr::addr_of_mut!(ROOM_ACTORS)).play_update(); }
            }
            // z_play.c:974. Consume pad edges even on frozen updates. The
            // pause menu bypasses this point and keeps the timer intact.
            if unsafe { (*core::ptr::addr_of_mut!(OOT_FINISH_TIMER)).advance(core::mem::take(&mut guard_freeze)) } {
                prev_pad=state;frametime::pump_music();continue;
            }
            let mut item_get_started = false;
            let mut link_events = player::Events::default(); let mut scrub_out=hintnuts_world::Out::NONE;
            // A cached/loading epoch owns no active old scene. No actors,
            // pickups or Player tick before the selected scene fully commits.
            chest_actor.select(link.pos, item_get_phase.is_none() && chest_motion.is_none() && !sword_pending_chest, &mut background_owners); if !cold_start_pending && !modal_backdrop.owns_mode() && !pause_backdrop.owns_mode() {
            let raw_buttons = state.buttons;
            state.buttons = link.gameplay_buttons(raw_buttons);
            let pressed_cross = dialogue_edges & button::CROSS != 0;
            // Sample once for the melee and held-item passes. Prev_pad still
            // records the physical press so holding through a shot cannot replay it.
            let item_buttons = cam.item_buttons_active();
            let item_edges = if item_buttons { dialogue_edges } else { 0 };
            let pressed_square = item_edges & button::SQUARE != 0;
            // Player_ActionHandler_2 accepts A on the same offered chest whether
            // or not Link needs to put away the sword. A running approach must
            // not consume that edge while waiting for Idle.
            let resume_chest=held_sword.take_pending_chest(&mut sword_pending_chest);
            let chest_requested = item_get_phase.is_none() && !textbox_open && exit_transition.is_none()
                && (pressed_cross || resume_chest)
                && link.on_ground && matches!(link.action, player::Action::Idle | player::Action::TurnInPlace | player::Action::Run)
                && (chest_actor.as_ref().map_or(false,|actor|
                    scoped_actor!(actor_code,Box,BOX_OFFER,oot_box_call_offer(actor,&actor_world,&background_owners,
                        box_actor::OfferInput{position_q8:link.pos,shape_yaw:link.shape_yaw}))));
            if chest_requested && pressed_cross && !held_sword.ready_for_item_get()
            {
                if let (Some(bank),Some(placed)) = (objects.sword_bank.as_ref(),chest_actor.as_ref()) {
                    held_sword.begin_putaway(bank);
                    link.align_for_chest(placed.position_q8,placed.entry.rot_y);
                    sword_pending_chest = true;
                    link.action = player::Action::Sword;
                }
            }
            if chest_requested && held_sword.ready_for_item_get()
            {
                // The message of the chest's get-item (a resident text or the room kit's), see `reward_text`.
                let text_ready = reward_text(&objects, chest_text(chest_actor.as_ref(), save))
                    .map_or(false, |m| m.gameplay_supported());
                let clips_ready = skm.as_ref().map_or(false, |s| {
                    s.anims().get(ANIM_CHEST_OPEN as usize).map_or(false, |a| a.frame_count == 133)
                        && s.anims().get(ANIM_GET_ITEM_LONG as usize).map_or(false, |a| a.frame_count == 22)
                });
                let chest_ready = objects.chest_skm.as_ref().map_or(false, |s| {
                    s.anims().first().map_or(false, |a| a.frame_count > 1)
                        && vram::chest_slots().len() >= s.num_textures as usize
                        && vram::chest_slots().iter().take(s.num_textures as usize).all(|slot| slot.valid)
                });
                let model_ready = objects.reward_model(chest_get_item(chest_actor.as_ref())).map_or(false, |(p, set)| {
                    vram::actor_model_slots(set).len() >= p.num_textures as usize
                        && vram::actor_model_slots(set)
                        .iter().take(p.num_textures as usize).all(|slot| slot.valid)
                });
                if let (Some(placed), Some(link_skm), Some(_box_skm)) =
                    (chest_actor.as_mut(), skm.as_ref(), objects.chest_skm.as_ref())
                {
                    let ready=save::item_get::resolve(-i16::from(((placed.entry.params>>5)&127)as u8),save).map_err(actors::chest::Error::ItemGet);
                    let result=ready.and_then(|contract|{
                        if contract.text_id==0
                            ||!text_ready||!clips_ready||!chest_ready||!model_ready{return Err(actors::chest::Error::UnavailablePresentation);}
                        scoped_actor!(actor_code,Box,BOX_REQUEST,oot_box_call_request(placed,&actor_world,&background_owners,
                            &mut item_get_flow,save,contract))
                    });
                    if result.is_ok() {
                        let yaw = placed.entry.rot_y;
                        link.align_for_chest(placed.position_q8,yaw);
                        link.action = player::Action::Idle;
                        chest_motion = Some(actors::chest_motion::ChestMotion::begin(&link));
                        /* A short open (box_kick) requests no CAM_SET_SLOW_CHEST_CS: the main camera carries on (z_player.c Player_ActionHandler_2). */ item_camera = if chest_get_anim(&item_get_flow) == ANIM_GET_ITEM_SHORT { None } else { Some(scoped_actor!(actor_code,Camera,CAMERA_CHEST_INIT,oot_camera_call_chest_init(link.pos,link.floor_y,yaw,frame,col.as_ref(),&cam))) };
                        if chest_get_anim(&item_get_flow) == ANIM_GET_ITEM_SHORT && chest_kick(&mut actor_code, &mut link, objects.ledge_bank.as_ref(), None) { chest_motion = None; } else { link.anim.play_once_speed(link_skm, ANIM_CHEST_OPEN, ITEM_GET_PLAYER_SPEED); } // the kick has no animation movement
                        // Actor request is consumed once in the later CHEST update.
                        item_get_phase = Some(0);
                        item_get_started = true;
                    }
                }
            }

            #[cfg(feature = "scenetest")]
            {
                if scene_test_phase == 0 && frame >= 30 {
                    if let Some(p) = col.as_ref().and_then(|c| c.exit_probe_point(scene_runtime::HOUSE_FROM_KOKIRI.index)) {
                        link.set_pos_units(p);
                        scene_test_phase = 1;
                        telemetry::dprint("J2 contact kokiri\n");
                    }
                } else if scene_test_phase == 1 && scene_id == scene_runtime::SceneId::LinkHome && exit_transition.is_none() {
                    scene_test_phase = 2;
                    scene_test_tick = frame;
                } else if scene_test_phase == 2 && !cfg!(feature = "noactors") && frame.wrapping_sub(scene_test_tick) >= 30 {
                    if let Some(p) = col.as_ref().and_then(|c| c.exit_probe_point(scene_runtime::KOKIRI_FROM_HOUSE.index)) {
                        link.set_pos_units(p);
                        scene_test_phase = 3;
                        telemetry::dprint("J2 contact house\n");
                    }
                } else if scene_test_phase == 3 && scene_id == scene_runtime::SceneId::Kokiri && exit_transition.is_none() {
                    scene_test_phase = 4;
                    telemetry::dprint("J2 roundtrip complete\n");
                }
            }

            #[cfg(feature = "fieldtest")]
            {
                // Straight into Hyrule Field through its first entrance (ENTR_HYRULE_FIELD_0, the real scene load), then stand there.
                if scene_test_phase == 0 && frame >= 30 && scene_id == scene_runtime::SceneId::Kokiri && exit_transition.is_none() {
                    exit_transition = scene_runtime::respawn(0x0cd).map(scene_runtime::Transition::new);
                    scene_test_phase = 1;
                }
                #[cfg(feature = "gatelock")]
                if scene_test_phase == 1 && scene_id == scene_runtime::SceneId::HyruleField
                    && exit_transition.is_none() && option_env!("OOT_PLAYER_START").is_some() {
                    seed_free_play(save);
                    // Test-only placement after the real Field load. The actor
                    // still decides its offer and Link must press the button.
                    let (at, heading) = player::start::preset(0);
                    link.set_pos_units(at);
                    link.yaw = heading;
                    link.shape_yaw = heading;
                    cam = scoped_actor!(actor_code,Camera,CAMERA_INIT,oot_camera_call_init(at,heading));
                    scene_test_phase = 2;
                }
            } #[cfg(feature = "farewelltest")] farewell_test(&mut scene_test_phase, frame, scene_id, save, &mut exit_transition);

            #[cfg(feature = "dekutest")]
            {
                // 0: onto the mouth exit polygon (spot04 exit list entry 0, polys 1492 and
                // 1493); 1: inside the tree, wait for the scene to settle; 2: walk forward;
                // 3: onto the room 0 exit polygon (ydan entrance 0x209, polys 108 and 109);
                // 4: back in Kokiri. A cold New Game first plays Saria's greeting on the balcony: the hook waits for her greeted flag
                // (INFTABLE_SARIA_GREETED_LINK, set at reset by the test starts that skip the prologue). Set down in room 1 under the
                // greeting, Link would bring in the meadow's Karebaba owner beside the greeting's owners, which no layout group allows.
                #[cfg(feature = "ticktest")]
                if scene_test_phase == 0 && frame >= 30 && tick_lab::rock() { scene_test_phase = 2; }
                if scene_test_phase == 0 && frame >= 30 && scene_id == scene_runtime::SceneId::Kokiri && save.info(0x00).unwrap_or(true) && greeting.is_none() {
                    #[cfg(not(feature = "mouthtest"))]
                    { link.set_pos_units(if cfg!(feature = "forestwalk") { player::start::preset(usize::from(state.buttons.is_held(button::R2))|usize::from(state.buttons.is_held(button::L2))<<1|usize::from(state.buttons.is_held(button::R1))<<2|usize::from(state.buttons.is_held(button::L1))<<3).0 } else { [4216, -153, -1318] }); #[cfg(feature = "forestwalk")] { let (at, heading) = player::start::preset(usize::from(state.buttons.is_held(button::R2))|usize::from(state.buttons.is_held(button::L2))<<1|usize::from(state.buttons.is_held(button::R1))<<2|usize::from(state.buttons.is_held(button::L1))<<3); link.yaw = heading; link.shape_yaw = heading; held_items.aim.active = false; /* the preset's buttons are held from boot, and the pad tracker starts empty, so its R2 (C-up) was a fresh press to the first gameplay update and opened the first person view (held_items::LOOK); the start puts it away */ native_attention.player.release(); native_attention.player.parallel_yaw = heading; /* L1 is held from boot, so its press already latched Z (attention.rs: a lock, or the Z-parallel facing at the spawn's yaw); the jump keeps no lock and holds the new facing */ let start_room = player::start::room(usize::from(state.buttons.is_held(button::R2))|usize::from(state.buttons.is_held(button::L2))<<1|usize::from(state.buttons.is_held(button::R1))<<2|usize::from(state.buttons.is_held(button::L1))<<3); if start_room != 0 { door_hook_room = Some(start_room); /* the start's room, requested like a crossing (tests/walks/world.env R1L2: the boulder's room 2) */ } cam = scoped_actor!(actor_code,Camera,CAMERA_INIT,oot_camera_call_init(at,heading)); if state.buttons.is_held(button::SELECT) { save.inventory.quest_items |= 1 << 18; /* SELECT held: the Kokiri Emerald (tests/journey-talk-ko-emerald.toml) */ } if state.buttons.is_held(button::L1) && state.buttons.is_held(button::R1) && !state.buttons.is_held(button::R2) && !state.buttons.is_held(button::L2) { save.equipment.button_items[0] = 0x3B; save.equipment.current = (save.equipment.current & !0xF) | 1; save.inventory.owned_equipment |= 1; save.inventory.items[0] = 0; save.inventory.ammo[0] = 5; save.inventory.upgrades |= 1 << 17; save.equipment.button_items[1] = 0; /* L1+R1 alone: the Kokiri Sword on B and five Deku Sticks, one on C-left (tests/journey-stick-wall-kokiri.toml); not with R2 or L2, whose presets start without sticks (the shelf journey buys its first, a get-item fanfare: z_en_girla.c EnGirlA_CanBuy_DekuSticks) */ } if state.buttons.is_held(button::R1) && state.buttons.is_held(button::R2) { save.equipment.button_items[0] = 0x3B; save.equipment.current = (save.equipment.current & !0xF) | 1; save.inventory.owned_equipment |= 1; /* R1+R2 held: the Kokiri Sword on B (tests/journey-kokiri-sounds.toml) */ if state.buttons.is_held(button::L2) { save.collect_rupees(99); /* R1+R2+L2: a full wallet by the shop (tests/journey-kokiri-shop-goods.toml) */ } } } }
                    // Forest free play after Saria's gift. Both inputs and
                    // the shared seven-sector voice loan remain unscripted.
                    #[cfg(all(feature="forestwalk",feature="gatelock"))]
                    seed_free_play(save);
                    // Return from the Tree with a Slingshot. Only seed the
                    // pack and button so the shot uses ordinary pad aiming.
                    #[cfg(feature = "forestwalk")]
                    if option_env!("OOT_FOREST_SLING").is_some() {
                        save.inventory.items[6] = c_items::SLINGSHOT;
                        save.inventory.ammo[6] = 30;
                        save.inventory.upgrades |= 1 << 14;
                        save.equipment.button_items[2] = c_items::SLINGSHOT;
                    }
                    #[cfg(feature = "forestwalk")]
                    if option_env!("OOT_FOREST_NUT").is_some() {
                        save.inventory.items[1] = c_items::NUT;
                        save.inventory.ammo[1] = 5;
                        save.inventory.upgrades |= 1 << 20;
                        save.equipment.button_items[1] = c_items::NUT;
                    }
                    // spot04 spawn 1 (room 1, in front of the Mouth) through the real scene load.
                    #[cfg(feature = "mouthtest")]
                    if exit_transition.is_none() {
                        exit_transition = Some(scene_runtime::Transition::new(scene_runtime::KOKIRI_FROM_DEKU));
                    }
                    scene_test_phase = 1;
                } else if scene_test_phase == 1 && scene_id == scene_runtime::SceneId::Kokiri
                    && mouth.as_ref().map_or(false, |tree| tree.mouth.pos[0] <= 3869 && save.event_check(5).unwrap_or(false)) {
                    // The Meeting walks Link back into the tunnel, 1400 units from the Mouth. Once the
                    // opening has completed, stand him at the choice spot (3827, -161, -1142), facing
                    // the exit polygon (atan2(389, -176) = 20822), and let the pad walk him in.
                    #[cfg(feature = "mouthtest")]
                    {
                        link.set_pos_units([3827, -161, -1142]);
                        link.yaw = 20822;
                        link.shape_yaw = 20822;
                    }
                    scene_test_phase = 5;
                } else if (scene_test_phase == 1 || scene_test_phase == 5) && scene_id == scene_runtime::SceneId::DekuTree && exit_transition.is_none() {
                    scene_test_phase = 2;
                    scene_test_tick = frame; /* bosstest: straight on to Gohma's lair through the tree's own exit-to-lair entrance (the real scene load). */ #[cfg(feature = "bosstest")] { exit_transition = Some(scene_runtime::Transition::new(scene_runtime::DEKU_BOSS_FROM_TREE)); /* The Deku Nuts on C-left, as the original puts a first pack there. */ save.equipment.button_items[1] = 0x01; save.inventory.items[1] = 0x01; save.inventory.ammo[1] = 20; save.equipment.button_items[0] = 0x3B; save.inventory.owned_equipment |= 1; /* With `itemtest` (tests/journey-sling-lair.toml): the Slingshot on C-down (the pack, with two seeds in a lair build, is given on the way in). */ #[cfg(feature = "itemtest")] { save.equipment.button_items[2] = 6; } }
                    // Exercise production target tracking without itemtest's
                    // forced aim or nearest-target button.
                    #[cfg(feature = "bosstest")]
                    if option_env!("OOT_BOSS_SLING").is_some() {
                        save.inventory.items[6] = c_items::SLINGSHOT;
                        save.inventory.ammo[6] = 2;
                        save.inventory.upgrades |= 1 << 14;
                        save.equipment.button_items[2] = c_items::SLINGSHOT;
                    }
                    // Face the three bushes along the north-east of the ring (original placements
                    // 6 to 8, from (391, 0, -156) to (307, 0, -289)) from 180 units away. The floor
                    // there is y 0; the middle of the room is the web's hole.
                    #[cfg(any(feature = "webtest", feature = "vinetest"))]
                    {
                        // The middle of room 0: the floor web's hole. Link is set 40 units above it. (`vinetest`: 60 units out from the foot of the room 0 vine, facing it.)
                        link.set_pos_units(if cfg!(feature = "vinetest") { [-199, 0, 169] } else { [0, 40, 0] });
                        link.yaw = if cfg!(feature = "vinetest") { -8192 } else { 27300 }; /* `webtest` with `itemtest` (route B scratch starts): the pack a route through the lobby brings to the drop, the Deku Nut on C-left, the stick on C-down, the Slingshot on C-right */ #[cfg(feature = "itemtest")] { save.inventory.items[0] = 0; save.inventory.items[1] = 1; save.inventory.items[6] = 6; save.inventory.ammo[0] = 5; save.inventory.ammo[1] = 12; save.inventory.ammo[6] = 30; save.inventory.upgrades |= (1 << 17) | (1 << 20) | (1 << 14); c_items::assign(&mut save.equipment.button_items, &mut save.equipment.c_button_slots, 0, 1); c_items::assign(&mut save.equipment.button_items, &mut save.equipment.c_button_slots, 1, 0); c_items::assign(&mut save.equipment.button_items, &mut save.equipment.c_button_slots, 2, 6); }
                        link.shape_yaw = link.yaw;
                    }
#[cfg(not(any(feature = "mouthtest", feature = "webtest", feature = "vinetest", feature = "babatest", feature = "skulltest", feature = "swtest", feature = "treetour", feature = "doortest", feature = "walktest")))]
                    {
                        // The Kokiri Sword on B (the New Game save has none), to cut them.
                        save.equipment.button_items[0] = 0x3B;
                        save.equipment.current = (save.equipment.current & !0xF) | 1;
                        save.inventory.owned_equipment |= 1; #[cfg(feature = "itemtest")] { save.inventory.items[0] = 0; save.inventory.items[1] = 1; save.inventory.items[6] = 6; save.inventory.ammo[0] = 5; save.inventory.ammo[1] = 12; save.inventory.ammo[6] = if cfg!(feature = "bosstest") { 2 } else { 30 }; save.inventory.upgrades |= (1 << 17) | (1 << 20) | (1 << 14); }
                        link.set_pos_units([300, 0, 0]);
                        link.yaw = 27300;
                        link.shape_yaw = 27300;
                    }
                    #[cfg(feature = "swtest")]
                    {
                        // The Kokiri Sword on B and the Deku Shield, in front of the first Skullwalltula.
                        save.equipment.button_items[0] = 0x3B;
                        save.equipment.current = (save.equipment.current & !0xFF) | 0x11;
                        save.inventory.owned_equipment |= 0x11;
                        link.set_pos_units(SW_SPOT);
                        link.yaw = SW_YAW;
                        link.shape_yaw = SW_YAW;
                    }
                    #[cfg(feature = "skulltest")]
                    {
                        // The Kokiri Sword on B and the Deku Shield, under a ceiling Skulltula.
                        save.equipment.button_items[0] = 0x3B;
                        save.equipment.current = (save.equipment.current & !0xFF) | 0x11;
                        save.inventory.owned_equipment |= 0x11;
                        link.set_pos_units(SKULL_SPOT);
                        link.yaw = SKULL_YAW;
                        link.shape_yaw = SKULL_YAW;
                    } #[cfg(any(feature = "scrubtest", feature = "walkgear"))] { save.equipment.button_items[0] = 0x3B; save.equipment.current = (save.equipment.current & !0xFF) | 0x11; save.inventory.owned_equipment |= 0x11; }
                    #[cfg(feature = "babatest")]
                    {
                        // The Kokiri Sword on B and the Deku Shield, 215 units south of the third Baba (194, 0, 105).
                        save.equipment.button_items[0] = 0x3B;
                        save.equipment.current = (save.equipment.current & !0xFF) | 0x11;
                        save.inventory.owned_equipment |= 0x11;
                        // With `itemtest` (the seed journey): the Slingshot with 30 seeds, already on C-down.
                        #[cfg(feature = "itemtest")]
                        { save.inventory.items[6] = 6; save.inventory.ammo[6] = 30; save.inventory.upgrades |= 1 << 14; save.equipment.button_items[2] = 6; save.inventory.items[0] = 0; save.inventory.ammo[0] = 5; save.inventory.upgrades |= 1 << 17; /* and the Deku Stick, five of them, in the pack (tests/journey-stick-baba.toml) */ }
                        link.set_pos_units([194, 0, 62]);
                        link.yaw = 0;
                        link.shape_yaw = 0;
                    }
                } else if cfg!(feature = "swtest") && scene_test_phase == 2 && scene_id == scene_runtime::SceneId::DekuTree
                    && state.buttons.is_held(button::SELECT) && !prev_buttons.is_held(button::SELECT) {
                    // The Skullwalltula journey resets the geometry with SELECT.
                    link.set_pos_units(SW_SPOT);
                    link.speed_xz = 0;
                    link.yaw = SW_YAW;
                    link.shape_yaw = SW_YAW;
                } else if cfg!(feature = "swtest") && scene_test_phase == 2 && scene_id == scene_runtime::SceneId::DekuTree
                    && state.buttons.is_held(button::TRIANGLE) && !prev_buttons.is_held(button::TRIANGLE) {
                    // TRIANGLE: inside the sphere of the first Skullwalltula.
                    link.set_pos_units(SW_TOUCH);
                    link.speed_xz = 0;
                    link.yaw = SW_YAW;
                    link.shape_yaw = SW_YAW;
                } else if cfg!(feature = "skulltest") && scene_test_phase == 2 && scene_id == scene_runtime::SceneId::DekuTree
                    && state.buttons.is_held(button::SELECT) && !prev_buttons.is_held(button::SELECT) {
                    // The Skulltula journeys reset the geometry with SELECT.
                    link.set_pos_units(SKULL_SPOT);
                    link.speed_xz = 0;
                    link.yaw = SKULL_YAW;
                    link.shape_yaw = SKULL_YAW;
                } else if cfg!(feature = "skulltest") && scene_test_phase == 2 && scene_id == scene_runtime::SceneId::DekuTree
                    && state.buttons.is_held(button::TRIANGLE) && !prev_buttons.is_held(button::TRIANGLE) {
                    // TRIANGLE: inside the body cylinders of the Skulltula.
                    link.set_pos_units(SKULL_TOUCH);
                    link.speed_xz = 0;
                    link.yaw = SKULL_YAW;
                    link.shape_yaw = SKULL_YAW;
                } else if cfg!(feature = "babatest") && scene_test_phase == 2 && scene_id == scene_runtime::SceneId::DekuTree
                    && state.buttons.is_held(button::SELECT) && !prev_buttons.is_held(button::SELECT) {
                    // The journeys reset the fight geometry with SELECT: Link 62 units south of the third Baba, facing it.
                    link.set_pos_units([194, 0, 62]);
                    link.speed_xz = 0;
                    link.yaw = 0;
                    link.shape_yaw = 0;
                } else if cfg!(feature = "babatest") && scene_test_phase == 2 && scene_id == scene_runtime::SceneId::DekuTree
                    && state.buttons.is_held(button::TRIANGLE) && !prev_buttons.is_held(button::TRIANGLE) {
                    // TRIANGLE: 25 units from the same spot, in reach of a Baba head that has lunged and pulls back.
                    link.set_pos_units([194, 0, 25]);
                    link.speed_xz = 0;
                    link.yaw = 0;
                    link.shape_yaw = 0;
                } else if cfg!(feature = "treetour") && scene_test_phase == 2 && matches!(frame.wrapping_sub(scene_test_tick), 60 | 180 | 300 | 420 | 540) {
                    // The room tour: stand Link in the band of each room joint of the scene in turn.
                    let p = match frame.wrapping_sub(scene_test_tick) {
                        60 => [-1130, -800, 0],  // west of the 7|3 horizontal En_Holl (-1055, -820, 0): room 7
                        180 => [-980, -800, 0],  // east of it: room 3
                        300 => [-635, -1200, 0], // 100 units under the 3|9 vertical En_Holl (-635, -1100, 0): room 9
                        420 => [-635, -1000, 0], // 100 units over it: room 3
                        _ => [0, -220, 0],       // 100 units over the web hole joint (0, -320, 0): room 0
                    };
                    link.set_pos_units(p);
                    link.speed_xz = 0;
                    link.vel_y = 0;
                } else if cfg!(feature = "webtest") && scene_test_phase == 2 && frame.wrapping_sub(scene_test_tick) == 80 {
                    // A fall of 1000 units onto the web, close to its centre: it breaks (fall over 750, within 80 units).
                    link.set_pos_units([10, 1000, 20]);
                } else if scene_test_phase == 2 && !cfg!(feature = "dekustay") && frame.wrapping_sub(scene_test_tick) >= 400 {
                    link.set_pos_units([-27, 0, 714]);
                    scene_test_phase = 3;
                } else if scene_test_phase == 3 && scene_id == scene_runtime::SceneId::Kokiri && exit_transition.is_none() {
                    scene_test_phase = 4;
                }
            }

            // Exercise the actual splash and resurfacing conditions. Skip
            // the walk to the bank only after the ordinary grab completes.
            #[cfg(all(feature="dekutest",feature="forestwalk",feature="gatelock"))]
            if option_env!("OOT_WATER_AUDIO").is_some() && exit_transition.is_none() {
                let at = if scene_test_phase == 2 && scene_id == scene_runtime::SceneId::DekuTree {
                    door_hook_room = Some(9);
                    Some([-635, -1154, -18])
                } else if scene_test_phase == 1 && scene_id == scene_runtime::SceneId::Kokiri
                    // SAFETY: the foreground owns the lift state between ticks.
                    && unsafe { crate::lift::OOT_LIFT.phase == 2 } {
                    Some([1200, 0, -292])
                } else { None };
                if let Some(at) = at {
                    link.set_pos_units(at);
                    link.yaw = 0;
                    link.shape_yaw = 0;
                    cam = scoped_actor!(actor_code,Camera,CAMERA_INIT,oot_camera_call_init(at,0));
                    scene_test_phase = 6;
                }
            }

            // Guest-only starts. Let the game process the fall, sword
            // input, room bank transfer and hit feedback normally.
            #[cfg(all(feature="dekutest",feature="gatelock"))]
            if option_env!("OOT_TREE_AUDIO").is_some() && scene_test_phase == 2
                && scene_id == scene_runtime::SceneId::DekuTree && exit_transition.is_none() {
                let map = state.buttons.is_held(button::R1);
                let lip = state.buttons.is_held(button::L2);
                let at = if lip && state.buttons.is_held(button::L1) {
                    door_hook_room = Some(10);
                    [-694, 800, -132] // Beside the lit torch after leaving the lobby.
                } else if state.buttons.is_held(button::L1) {
                    save.equipment.button_items[0] = 0x3B;
                    save.equipment.current = (save.equipment.current & !0xFF) | 0x11;
                    save.inventory.owned_equipment |= 0x11;
                    door_hook_room = Some(2);
                    [-1360, 480, 1327]
                } else if lip {
                    [-236, 400, 237] // Ten units inside the bridge approach.
                } else if map {
                    [306, 360, 227] // 38 units in front of the placed map chest.
                } else if state.buttons.is_held(button::R2) {
                    [194, 848, 145] // Past the lip of the upper platform, beside the web.
                } else {
                    [-238, 500, 209]
                };
                let yaw = if lip { 24576 } else if map { 8374 } else { 0 };
                link.set_pos_units(at);
                link.yaw = yaw;
                link.shape_yaw = yaw;
                cam = scoped_actor!(actor_code,Camera,CAMERA_INIT,oot_camera_call_init(at,yaw));
                scene_test_phase = 6;
            }

            // This diagnostic requests the actual room, collision and block.
            // Only Link’s initial placement and camera are supplied.
            #[cfg(all(feature="dekutest",feature="gatelock"))]
            if option_env!("OOT_BLOCK_HOLD").is_some() && scene_test_phase == 2
                && scene_id == scene_runtime::SceneId::DekuTree && exit_transition.is_none() {
                let at = [-665, -820, -290];
                door_hook_room = Some(3);
                link.set_pos_units(at);
                link.yaw = 16384;
                link.shape_yaw = 16384;
                cam = scoped_actor!(actor_code,Camera,CAMERA_INIT,oot_camera_call_init(at,16384));
                scene_test_phase = 6;
            }

            /* The door tour (test-only, kept out of the shipping build whole: a closure here would renumber the ones after it and lose the */ /* profile of run_game). R1: the next crossing. Crossing n is door n / 2 (the scene's Door_Shutters in list order), entered 40 units */ /* in front of it from its front room (even n) or its back room (odd n), facing it; the room is requested like a joint would. */ /* SELECT: what the unported puzzles of the room would do. Its clear flag is set (the Hintnuts of room 1 are not ported) and the */ /* switch of every Door_Shutter that borders it (the Tree's switches are floor and eye puzzles). */ #[cfg(feature = "doortest")] if scene_test_phase == 2 { door_tour_hook(col.as_ref(),rooms[1],&state.buttons,&prev_buttons,&mut link,&mut scene_flags,&mut *save,cur_room,&mut door_tour,&mut door_hook_room); if let Some(fresh)=camera_reset(&mut actor_code) { cam = fresh; } } // One lease for the talk-offer phase (was one per call).
            let carried_before_lift = link.carrying;
            {
                const PHASE:[scene_actors::admission::CallRequest;6]=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_OFFER_PROPS},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::World,selector:scene_actors::calls::WORLD_OFFER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_OFFER_MIDO},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Shop,selector:scene_actors::calls::SHOP_OFFER_KEEPER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Box,selector:scene_actors::calls::BOX_OFFER},scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Lift,selector:scene_actors::calls::LIFT_TICK}];
                let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                // Include the Field's automatic owl offer in the Forest code lease.
                // No live Lift owner in this scene means no carried actor, regardless of a prior room's state.
                link.carrying = false;
                // Grab runs before Player refreshes this flag, including the first tick after a C-button hand change.
                link.holds_item = held_sword.in_hand || held_items.stick.out;
                let lift_rest=scene_id==scene_runtime::SceneId::Kokiri&&lift_resting(&link,&actor_world,&prm,cur_room); let count=if matches!(scene_id,scene_runtime::SceneId::Kokiri|scene_runtime::SceneId::KokiriShop)||scene_id.house()||objects.field_intro.is_some()||(scene_id==scene_runtime::SceneId::DekuTree&&chest_actor.is_some()){actor_code.leasable(if lift_rest{&PHASE[..5]}else{&PHASE},&mut requests)}else{0}; let actor_code_lift = !lift_rest && count != 0 && actor_code.contains(scene_actors::admission::Scene::Lift); let actor_code_world = count != 0 && actor_code.contains(scene_actors::admission::Scene::World);
                unsafe{actor_code.call_leased(&requests[..count],||{
                // Talk offers for this tick (Actor_OfferTalk from signs, Kokiri and the
                // Gossip Stone). Accepted by Link's own talk handler on A.
                if (scene_id == scene_runtime::SceneId::Kokiri || scene_id.actor_list() || objects.field_intro.is_some()) && !textbox_open && item_get_phase.is_none() && exit_transition.is_none() && !link.is_crawling() {
                    let (rotation, translation, plane) = &actor_projection;
                    let talk_view = villager::TalkView { lock: &native_attention.player.focus, rotation: &rotation.m, translation, plane: *plane };
                    scene_actors::calls::oot_forest_call_offer_props(&mut actor_world, &mut link, save, &talk_view, objects.field_intro.as_ref());
                    if actor_code_world { scene_actors::calls::oot_world_call_offer(&actor_world, &mut link); }
                    if cur_room == 0 {
                        if let Some(mido) = mido_actor.as_ref() {
                            // Npc_UpdateTalking uses the current generation's last drawn head (EnMd_PostLimbDraw).
                            if let Some(owner) = actor_world.unique_focus_owner(mido::ACTOR_ID, 0) {
                                if let Some(head) = actor_world.actor_focus(owner) {
                                    scene_actors::calls::oot_forest_call_offer_mido(mido, &mut link, save, &talk_view, owner, head);
                                }
                            }
                        }
                    }
                }
                if scene_id == scene_runtime::SceneId::KokiriShop && !textbox_open && exit_transition.is_none() {
                    if let Some(keeper) = keeper_actor.as_ref() { scene_actors::calls::oot_shop_call_offer_keeper(keeper, &mut link); }
                }
                action_label = match link.talk_offer_is_npc() {
                    Some(true) => hud::ActionLabel::Speak,
                    Some(false) => hud::ActionLabel::Check,
                    None => hud::ActionLabel::None,
                };
                if item_get_phase.is_none() && !textbox_open && exit_transition.is_none()
                    && link.on_ground && matches!(link.action, player::Action::Idle | player::Action::TurnInPlace | player::Action::Run)
                    && (chest_actor.as_ref().map_or(false,|actor|
                        scene_actors::calls::oot_box_call_offer(actor,&actor_world,&background_owners,
                            box_actor::OfferInput{position_q8:link.pos,shape_yaw:link.shape_yaw})))
                {
                    action_label = hud::ActionLabel::Open;
                } if (scene_id == scene_runtime::SceneId::Kokiri || scene_id.house()) && actor_code_lift { let frozen = textbox_open || item_get_phase.is_some() || exit_transition.is_some() || link.is_crawling(); if let Some(label) = lift_tick(&mut link, &mut actor_world, &prm, cur_room, col.as_ref(), &objects, skm.as_ref(), &state, &prev_pad, pressed_cross, lift_math::throw_press(state.buttons, prev_buttons), frozen, save.health == save.health_capacity) { action_label = label; } }
                })}.expect("the talk-offer phase lease");
            }
            // Consume the preceding registered blade quads against actor collider
            // state before this tick's Player/actor actions. Publish the same
            // nearest owners to Player; no current-pose collision recomputation.
            let melee_at_hit = if scene_id.follow_camera() {
                // After the Camera's World install, including a pause resume. Never displace the ending's Story owner.
                if scene_id==scene_runtime::SceneId::Kokiri && cur_room==0 && !actor_code.contains(scene_actors::admission::Scene::Story) {
                    music::river_room(true);
                    need(&mut actor_code,scene_actors::admission::Scene::Dive);
                }
/* The meadow Baba room is Kokiri's room 1 (the Deku Tree's room 1 is reached through a door and has no Karebaba). */ let meadow_room = scene_id == scene_runtime::SceneId::Kokiri && cur_room == 1; if meadow_room && !baba_room_active {
                    retire_native_babas(&mut actor_code,&mut baba_world,&mut actor_world).expect("native C7 teardown");
                    need(&mut actor_code,scene_actors::admission::Scene::Karebaba);
                    let (placements,model)=baba_placements.as_ref().zip(objects.baba_model.as_ref())
                        .expect("required original C7 resources");
                    baba_world=Some(scoped_actor!(actor_code,Karebaba,KAREBABA_INIT,
                        oot_en_karebaba_call_init(&mut actor_world,placements,model,1)).expect("original C7 Init"));
                }
                if meadow_room && baba_world.is_none(){loop{}}
baba_room_active = meadow_room || (scene_id == scene_runtime::SceneId::DekuTree && baba_world.is_some());
                // One lease for the sword-hit consumption (was one per call). In the Deku Tree the Dungeon
                // owner's Babas bound the grass search by their nearest sphere hit, and take the blades the
                // bushes did not win.
                const PHASE:[scene_actors::admission::CallRequest;11]=[
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Karebaba,selector:scene_actors::calls::KAREBABA_REGISTER},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_NEAREST},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skulltula,selector:scene_actors::calls::SKULLTULA_NEAREST},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skullwall,selector:scene_actors::calls::SKULLWALL_NEAREST},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_CONSUME_SWORD_HITS},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Karebaba,selector:scene_actors::calls::KAREBABA_APPLY_AC},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_APPLY},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skulltula,selector:scene_actors::calls::SKULLTULA_APPLY},
                    scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skullwall,selector:scene_actors::calls::SKULLWALL_APPLY},scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Gohma,selector:scene_actors::calls::GOHMA_RUN},scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Eggs,selector:scene_actors::calls::EGGS_RUN}];
                let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                // With no blade registered nothing is consumed: no lease either.
                let quads=[held_sword.sweeps[0].take(), held_sword.sweeps[1].take()];
                let idle=quads[0].is_none()&&quads[1].is_none();
                let count=if idle{0}else{actor_code.leasable(&PHASE,&mut requests)};
                unsafe{actor_code.call_leased(&requests[..count],||{
                    if idle{return Some(false);}
                    let _=sword_collision::take_contact();
                    let records=if let Some(world)=baba_world.as_ref().filter(|world| usize::from(world.room)==cur_room){
                        scene_actors::calls::oot_en_karebaba_call_register(world,&actor_world)
                    }else{[None;karebaba_actor::MAX_PLACED]};
                    let baba_hits=match deku_babas.as_ref(){
                        Some(world)=>scene_actors::calls::oot_dungeon_call_baba_nearest(world,&actor_world,&quads),
                        None=>[None;2],
                    };
                    let st_hits=match skulltulas.as_ref(){
                        Some(world)=>scene_actors::calls::oot_skulltula_call_nearest(world,&actor_world,&quads),
                        None=>[None;2],
                    };
                    let sw_hits=match skullwalls.as_ref(){
                        Some(world)=>scene_actors::calls::oot_skullwall_call_nearest(world,&actor_world,&quads),
                        None=>[None;2],
                    };
                    // Per blade the nearest of the Babas', Skulltulas' and Skullwalltulas' hits bounds the grass search.
                    let far=nf::Sq::MAX;
                    let dist=|i:usize|[baba_hits[i].map_or(far,|hit|hit.distance),st_hits[i].map_or(far,|hit|hit.distance),
                        sw_hits[i].map_or(far,|hit|hit.distance)];
                    let bounds=[0,1].map(|i|{let d=dist(i);d[0].min(d[1]).min(d[2])});
                    actor_world.set_cut_attack(held_sword.attack_code(),held_sword.dmg_flags());
                    // Same gate as ScrubOp::Init. The bundle owns this collision state until the scene exits.
                    let scrubs = objects.scrub_bytes.is_some()
                        && cfg!(not(all(feature="doortest",not(feature="scrubtest"))));
                    let owners = scene_actors::calls::oot_forest_call_consume_sword_hits(
                        &mut actor_world, &records, bounds, (cur_room as u8, scrubs), quads);
                    for winner in owners.iter().flatten(){
                        if let actor_collision::SwordWinner::Karebaba(owner)=winner{
                            let world=baba_world.as_mut().expect("winning original C7 payload");
                            assert!(scene_actors::calls::oot_en_karebaba_call_apply_ac(world,&actor_world,*owner),"stale C7 AC winner");
                        }
                    }
                    let mut struck=match gohma.as_deref_mut(){Some(world)=>gohma_sword(world,&actor_world,&quads),None=>false}|eggs_sword(&quads);
                    for i in 0..2{
                        if owners[i].is_some(){continue;}
                        let d=dist(i);
                        let best=d[0].min(d[1]).min(d[2]);
                        if best==far{continue;}
                        // The nearest hit wins; a tie goes to the Babas, then the Skulltulas.
                        if d[0]==best{
                            if let (Some(world),Some(hit))=(deku_babas.as_mut(),baba_hits[i]){struck|=scene_actors::calls::oot_dungeon_call_baba_apply(world,&actor_world,hit);}
                        }else if d[1]==best{
                            if let (Some(world),Some(hit))=(skulltulas.as_mut(),st_hits[i]){struck|=scene_actors::calls::oot_skulltula_call_apply(world,&actor_world,hit);}
                        }else if let (Some(world),Some(hit))=(skullwalls.as_mut(),sw_hits[i]){
                            struck|=scene_actors::calls::oot_skullwall_call_apply(world,&actor_world,hit);
                        }
                    }
                    if struck||owners.iter().any(|w|matches!(w,Some(actor_collision::SwordWinner::Karebaba(_)|actor_collision::SwordWinner::Scrub))){
                        sword::Sword::flesh_effect();
                    }
                    Some(owners.iter().any(Option::is_some)||struck)
                })}.expect("sword-hit phase lease")
            } else if held_sword.weapon_active() {
                // Dungeon actor owner must publish its registered collision pass.
                None
            } else { Some(false) };
            // func_80842DF4 -> func_80842AC4: a Deku Stick that struck something breaks while more than half of it is left and one is in
            // the pack (one fewer, out of the hand); the swing goes on with no stick (`sMeleeWeaponLengths[0]`).
            // The same break when the stick's wall probe finds a wall (func_80842DF4: a swing at speed 0 or more, the floor type neither 6 nor 8).
            #[cfg(feature="guard-stab")]
            let guarded=held_sword.guarded;
            #[cfg(not(feature="guard-stab"))]
            let guarded=false;
            let hard=actor_world.take_bounce();
            let stick_wall=held_sword.wall_rebound(col.as_ref().filter(|_|!guarded),&mut link,hard.filter(|_|!guarded));
            if !guarded&&(melee_at_hit==Some(true)||stick_wall)&&held_sword.stick&&held_items.stick.out&&held_items.stick.length>2048&&save.inventory.ammo[0]!=0 {
                save.inventory.ammo[0]-=1; held_items.stick.put_away(); held_sword.stick_length=0; sfx::play_id(sfx::NA_SE_IT_WOODSTICK_BROKEN);
            }
            #[cfg(not(feature = "roomtest"))]
            {
                #[allow(unused_mut)]
                let mut input = player::Input::from_pad(&state, &prev_pad); scene_actors::ocarina::step(&mut actor_code, core::mem::take(&mut held_items.ocarina), &mut link);
                // Scene transitions freeze the pad (play->transitionTrigger).
                if exit_transition.is_some() || textbox_open || item_get_phase.is_some() || held_items.aim.first_person() || scene_actors::ocarina::active() || match gohma.as_deref(){Some(g)=>g.cs!=0,None=>false} || cam.onepoint_halts() {
                    input = player::Input::default();
                }
                if sword_pending_chest || sword_pending_talk.is_some() { input = player::Input::default(); }
                // Player_Action_80845CA4 owns the walk off an exit and the spawn walk before control returns to the stick.
                let walk_out = exit_transition.and_then(|t| if t.loaded { None } else { t.walk });
                let walk_in = unsafe { scene_change::ARRIVAL };
                link.arrival_step(walk_in.2, if walk_out.is_none() { walk_in.0 } else { 0 });
                let walk_stick: u8 = match walk_out { Some(stick) => stick, None if walk_in.0 != 0 => { unsafe { scene_change::ARRIVAL.0 -= 1; } walk_in.1 }, None => 0 };
                if walk_stick != 0 || walk_out.is_some() { input = player::Input { stick_y: i32::from(walk_stick), ..player::Input::default() }; }
                #[cfg(feature = "scenecheck")]
                unsafe { scene_change::OOT_WALK = [u32::from(scene_change::ARRIVAL.0), u32::from(walk_stick), input.stick_y as u32, (link.speed_xz as u32) >> 4, scene_change::exit_yaw_word(), u32::from(link.shape_yaw as u16)]; }
                // ledgetest: hold the stick forward from tick 20 without a pad script.
                #[cfg(feature = "ledgetest")]
                if frame >= 20 {
                    input.stick_y = 60;
                }
                #[cfg(feature = "npctest")]
                {
                    if (20..34).contains(&frame) {
                        input.stick_y = 60;
                    }
                }
                #[cfg(feature = "exittest")]
                if frame >= 20 {
                    input.stick_y = 60;
                }
#[cfg(all(feature = "dekutest", not(feature = "webtest"), not(feature = "vinetest"), not(feature = "babatest"), not(feature = "skulltest"), not(feature = "swtest"), not(feature = "doortest"), not(feature = "bosstest"), not(feature = "walktest")))]
                if scene_test_phase == 2 {
                    input.stick_y = 60;
                }
                #[cfg(feature = "signtest")]
                if frame == 30 || frame == 90 {
                    input.a_press = true;
                }
                if scene_id==scene_runtime::SceneId::DekuTree && web_world.is_some() && exit_transition.is_none() {
                    // Bg_Ydan_Sp consumes the PRIOR tick's Dyna floor owner (DYNA_INTERACT_PLAYER_ON_TOP), so it
                    // updates before this tick's Player.
                    let web_on_top=web_world.as_ref().map_or(false,|web|link.background_floor.map_or(false,|hit|hit.actor==web.identity));
                    let moved=link.speed_xz!=0;
                    let web_input=web_world::Input{player_q8:link.pos,player_on_top:web_on_top,fall_distance:link.fall_distance,
                        moving:moved,burning_stick_tip:web_world.as_ref().and_then(|web|held_items.hits.burning_stick_at_floor_web(web.state.position)),ac_hit:false};
                    let output=scoped_actor!(actor_code,Dungeon,DUNGEON_WEB_UPDATE,oot_dungeon_call_web_update(
                        &mut web_world,&mut actor_world,&mut background_owners,&mut scene_flags,web_input)).expect("web Update");
                    if output.events.disable_collision{web_disabled+=1;}
                }
                if scene_id==scene_runtime::SceneId::Kokiri && cur_room==1 && mouth.is_none(){
                    need(&mut actor_code,scene_actors::admission::Scene::Treemouth);
                    let bytes=objects.treemouth_bytes.expect("native mouth bank admission");
                    let candidate_col=scoped_actor!(actor_code,Treemouth,TREEMOUTH_COLLISION,oot_treemouth_call_collision(bytes))
                        .expect("native mouth collision format");
                    let candidate=scoped_actor!(actor_code,Treemouth,TREEMOUTH_INIT,oot_treemouth_call_init(
                        bytes,&mut actor_world,meadow_placements.as_ref().expect("original meadow placements"),&mut background_owners))
                        .expect("native mouth Init");
                    mouth_collision=Some(candidate_col);*mouth=Some(candidate);
                }else if mouth.is_some() && (scene_id!=scene_runtime::SceneId::Kokiri||cur_room!=1){
                    destroy_mouth(&mut actor_code,&mut *mouth,&mut mouth_collision,&mut actor_world,&mut background_owners,&mut link);
                    unsafe{actor_code.retire(scene_actors::admission::Scene::Treemouth).expect("native room background retirement");}
                }
                /* The Deku Tree's Door_Shutters: the previous update left a door offered (Door_Shutter sets the player's door fields in its own */ /* update), so Link's A accepts it before his own tick (which would take the press for something else) and carries him through; */ /* the room he crosses into is requested when he stands past its plane. The tick runs first inside the Player phase lease below. */ let door_on = matches!(scene_id,scene_runtime::SceneId::DekuTree|scene_runtime::SceneId::DekuBoss) && skm.is_some() && actor_code.contains(scene_actors::admission::Scene::Door); let door_accept = door_on && pressed_cross && link.on_ground && matches!(link.action, player::Action::Idle | player::Action::Run | player::Action::TurnInPlace) && !held_sword.busy() && !held_guard.owns_player() && exit_transition.is_none() && item_get_phase.is_none() && !textbox_open && gameplay_msg.is_none() && door_walk.is_none() && door_surprise.is_none(); let mut door_out: Option<tree_door::Out> = None; // One lease for the targeting, mouth and Player phase (was one per call).
                const PHASE:[scene_actors::admission::CallRequest;14]=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Player,selector:scene_actors::calls::PLAYER_ACTOR_CACHE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Treemouth,selector:scene_actors::calls::TREEMOUTH_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Treemouth,selector:scene_actors::calls::TREEMOUTH_SCRIPT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Treemouth,selector:scene_actors::calls::TREEMOUTH_CAMERA},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::CollisionEngine,selector:scene_actors::calls::ENGINE_BACKGROUND_TRANSFORM},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Sword,selector:scene_actors::calls::SWORD_FRAME},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Player,selector:scene_actors::calls::PLAYER_ATTENTION_FRAME},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Treemouth,selector:scene_actors::calls::TREEMOUTH_PLAYER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Player,selector:scene_actors::calls::PLAYER_TICK},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::PlayerAction,selector:scene_actors::calls::PLAYER_ACTION_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dive,selector:scene_actors::calls::DIVE_RUN}, scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Ocarina,selector:scene_actors::ocarina::RUN},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::PlayerAction,selector:scene_actors::calls::PLAYER_ACTION_LEDGE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::PlayerAction,selector:scene_actors::calls::PLAYER_ACTION_LEDGE_CLIPS}];
                let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                // The two ledge roots close the list: bound only while Link touches a wall or a climb is
                // classified or running, so other ticks keep the old lease.
                let ledge_hot=scene_id.follow_camera()
                    &&(link.touching_wall||link.ledge_wanted());
                let phase:&[scene_actors::admission::CallRequest]=&PHASE;
let puzzles_on=actor_code.contains(scene_actors::admission::Scene::Puzzles); let dive_on=actor_code.contains(scene_actors::admission::Scene::Dive); let mut count=actor_code.leasable(&phase[..phase.len()-if ledge_hot{0}else{2}],&mut requests); /* The Deku Tree doors tick first in this lease (the roots of one lease may come in any order). */ if door_on{requests[count]=scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Door,selector:scene_actors::calls::DOOR_RUN};count+=1;if actor_code.contains(scene_actors::admission::Scene::Puzzles){requests[count]=scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Puzzles,selector:scene_actors::calls::PUZZLES_RUN};count+=1;} if actor_code.contains(scene_actors::admission::Scene::Room){requests[count]=scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Room,selector:scene_actors::calls::ROOM_RUN};count+=1;}}
                unsafe{actor_code.call_leased(&requests[..count],||{
                    if door_on { if let Some(model)=skm.as_ref(){ door_out=Some(door_tick(&mut tree_doors,&mut door_walk,&mut link,&mut cam,model,&scene_flags,door_accept,door_surprise.is_some())); } }
                    if PUZZLES.torches[0].is_some() || ROOM_PUZZLES.any() || (*core::ptr::addr_of!(ROOM_ACTORS)).any() || dyna_pool::chest_requested() {
                        puzzle_tick(&mut scene_flags,&mut link,puzzles_on,&mut background_owners,col.as_ref(),door_walk.is_some());
                        if puzzles_on && (*core::ptr::addr_of!(ROOM_ACTORS)).lift.starts_shake() {
                            cam.request_lift_quake();
                        }
                    } // BG observes the PRIOR Player focus, not this tick's new hover.
                    let prior_focus=scene_actors::calls::oot_player_call_attention_frame((
                        attention_frame::Call::BeforeBg{runtime:&mut native_attention,pool:&mut actor_world}))
                        .expect("native prior-focus lineage");
                    if let Some(tree)=mouth.as_mut().filter(|_|ending.is_some()||unsafe{ENDING_PENDING}){tree.mouth.cutscene_layer();}
                    else if let Some(tree)=mouth.as_mut(){
                        mouth_attention_cache=(tree.mouth.pos.map(|n|n<<8),link.pos);
                        let cache=scene_actors::calls::oot_player_call_actor_cache(mouth_attention_cache.0,link.pos);
                        scene_actors::calls::oot_treemouth_call_update(
                            tree,&actor_world,save,&mut link,prior_focus,cache,&mut background_owners);
                        scene_actors::calls::oot_treemouth_call_script(tree,dialogue_edges,input.stick_y,&mut mouth_choice);
                        scene_actors::calls::oot_treemouth_call_camera(tree);
                    }
                    // PLAYER consumes the previous Attention_Update hover.
                    let (attention_r,attention_t,attention_h)=cam.view();
                    let mut source=attention_frame::Sources::from_controllers(&actor_world,baba_world.as_ref(),deku_babas.as_ref(),skulltulas.as_ref(),skullwalls.as_ref(),mouth.as_ref(),mouth_attention_cache,
                        mido_actor.as_ref(),mido_attention_cache,props_attention_player);
                    source.eggs=unsafe{(*core::ptr::addr_of!(EGGS)).as_deref()}; source.boss=gohma.as_deref();
                    // The Lift lease completed above. No actor updates occur
                    // while this single-threaded sample is consumed.
                    let (in_cutscene,carrying)=lift_math::attention_input(&link,unsafe{lift::OOT_LIFT.phase},carried_before_lift);
                    let conditions=attention::Conditions{
                        held:state.buttons.is_held(button::L1),pressed:state.buttons.is_held(button::L1)&&!prev_pad.buttons.is_held(button::L1),
                        prohibited:mouth.as_ref().map_or(false,|tree|tree.active())||item_get_phase.is_some()
                            ||body_hit.player_dead_flag()||in_cutscene,
                        talking:link.is_talking(),charging:held_sword.take_charge_for_targeting(),boomerang:false,fishing_blocked:false,carrying,
                        closing_speaker:if link.closing_talk() {cam.talk.owner} else {None},
                        auto_focus:None,clear_airborne_flags:link.on_ground||(link.pos[1]/256-link.floor_y)<100,
                    };
                    scene_actors::calls::oot_player_call_attention_frame((
                        attention_frame::Call::Player{runtime:&mut native_attention,sources:source,
                            projection:attention_frame::Projection{rotation:attention_r.m,translation:attention_t,plane:attention_h},
                            // Original fresh header default is Switch0. Saved option UI is separate.
                            setting:attention::Setting::from_saved_header(brightness::hold_target() as u8),input:conditions,position:link.pos,shape_yaw:link.shape_yaw}))
                        .expect("native Player targeting phase");
                    if let Some(key)=native_attention.player.focus{assert!(actor_world.set_attention_priority(key,40));}
                    if let Some(ref s) = skm {
                        let transformed=mouth.as_ref().zip(mouth_collision.as_ref()).map(|(tree,source)|{
                            scene_actors::calls::oot_collision_engine_call_background_transform(
                                source,&mut background_scratch,&skeleton::rot_y16(0),tree.mouth.pos.map(|n|n*256),1,None)
                                .expect("original mouth transform bounds")
                        });
                        let geometry=mouth.as_ref().zip(transformed.as_ref()).map(|(tree,collision)|{
                            let actor=tree.owner.expect("mouth pool identity");
                            dyna_owners::Geometry{handle:tree.background.expect("mouth Dyna identity"),
                                actor:dyna_owners::ActorOwner{profile:0x003e,slot:actor.slot,generation:actor.generation},collision,origin:[0;3]}
                        });
                        let input_yaw = if walk_stick != 0 || walk_out.is_some() {
                            scene_change::walk_yaw(walk_out.is_some(), link.shape_yaw)
                        } else {
                            cam.input_dir_yaw
                        };
                        let guard_owned = exit_transition.is_none() && !textbox_open && item_get_phase.is_none()
                            && !sword_pending_chest && sword_pending_talk.is_none();
                        let hit_sword_input=pressed_square&&!held_items.aim.first_person()&&!scene_actors::ocarina::active()&&save.equipment.button_items[0]==0x3B&&save.inventory.owned_equipment&1!=0;
                        if token_freeze.held() || item_get_phase.is_some() || door_walk.is_some() || door_surprise.is_some() { body_hit.discard_body_hit_for_bounce(); } else {
                            #[cfg(any(feature="hittest",feature="hanghit"))]
                            {
                                #[cfg(feature="hittest")]
                                let fire=gate_hit_prev&&!link.is_ledge_action()&&link.on_ground;
                                #[cfg(feature="hanghit")]
                                let fire=link.action==player::Action::LedgeHang&&link.anim.anim==5;
                                if fire&&!gate_hit_fired{
                                    let p=link.pos_units();body_hit.record_hit([p[0]+40,p[1],p[2]],8);gate_hit_fired=true;
                                }
                                gate_hit_prev=link.is_ledge_action();
                            }
                            // The ledge clips load above the hurt clips: admit them once
                            // a climb is classified (or resume one after a pause). They stay until a pause,
                            // a door or a code install (`ensure_live`). Before the Player tick, inside its lease.
                            if ledge_hot
                                && !scene_actors::calls::oot_player_action_call_ledge_clips(&mut objects,&link,held_sword.in_hand) {
                                loop{}
                            }
                            // Transform is a scoped Player service; its returned COL
                            // borrows only our persistent plain scratch, not code.
                            let box_geometry=if let (Some(actor),Some(source))=(chest_actor.as_ref().filter(|a|!a.pooled()),objects.chest_collision.as_ref()) {
                                let registration=actor.collision(&actor_world,&background_owners).expect("live Box registration");
                                scene_actors::calls::oot_collision_engine_call_background_transform(source,box_geometry_words,&registration.current.rotation(),registration.current.pos,registration.scale[0],None)
                            } else {None};
                            let geometry_records=match (chest_actor.as_ref().filter(|a|!a.pooled()),box_geometry.as_ref()) {
                                (Some(actor),Some(collision))=>{
                                    let (handle,actor)=actor.geometry_key(&actor_world,&background_owners).expect("live Box geometry key");
                                    Some([dyna_owners::Geometry{handle,actor,collision,origin:[0;3]}])
                                },(None,None)=>None,_=>{loop{}}
                            };
                            // One complete validated loan feeds the ONE Player tick.
                            // Native room teardown prevents Mouth/Box co-liveness.
                            let web_geometry=web_world.as_ref().zip(objects.web_collision.as_ref()).map(|(web,source)|
                                scene_actors::calls::oot_collision_engine_call_background_transform(source,web_geometry_words,
                                    &skeleton::rot_y16(web.entry.rot_y),web.state.position.map(|w|w.0),10,
                                    Some((web_floor::State::RIM_MASK,web.state.rim_y()))).expect("original web transform"));
                            let web_records=web_world.as_ref().zip(web_geometry.as_ref()).map(|(web,collision)|
                                [dyna_owners::Geometry{handle:web.collision,actor:web.identity,collision,origin:[0;3]}]);
                            let geometry_views=match (geometry.as_ref(),geometry_records.as_ref(),web_records.as_ref()){
                                (Some(mouth),None,None)=>core::slice::from_ref(mouth),
                                (None,Some(records),None)=>&records[..],
                                (None,None,Some(records))=>&records[..],
                                (None,None,None)=>&[],
                                _=>{loop{}}
                            };
                            let collision_set=dyna_owners::CollisionSet::new(&background_owners,geometry_views)
                                .expect("complete current native collision loan");
                            let guard_services=shield_guard::Tick {equipment:shield::Equipment::read(save,true),bank:objects.guard_bank.as_ref(),
                                r_held:state.buttons.is_held(button::R1),gameplay_owned:guard_owned,
                                parallel:native_attention.player.parallel,focus:native_attention.player.focus.is_some(),sword_in_hand:held_sword.in_hand,stick_out:held_items.stick.out};
                            let melee_equipped=save.equipment.button_items[0]==0x3B
                                && save.equipment.current&15==1 && save.inventory.owned_equipment&1!=0;
                            let focus=objects.focus_bank.as_ref().map(|bank|player::focus::FocusTick{
                                bank,input:player::focus::FocusInput{
                                    // Player_SetupTalk sets focusActor to the talk actor: while Link talks, its focus turns him (Player_Action_Talk).
                                    target:native_attention.target.filter(|t|native_attention.player.focus==Some(t.owner)
                                        &&actor_world.attention_owner_valid(t.owner))
                                        .map(|t|player::focus::FocusTarget{owner:t.owner,focus:nf::w3(t.focus)})
                                        .or_else(||cam.talk.owner.filter(|_|link.is_talking()).and_then(|owner|actor_world.actor_focus(owner)
                                            .map(|focus|player::focus::FocusTarget{owner,focus:nf::w3(focus)}))),
                                    friendly:native_attention.player.friendly,parallel:native_attention.player.parallel,
                                    parallel_yaw:native_attention.player.parallel_yaw,reticle_spin:native_reticle.spin as u16,
                                    rotation_blocked:held_guard.owns_player()||held_sword.busy(),
                                    model:if held_sword.in_hand{player_focus_bank::Model::OneHanded}else{player_focus_bank::Model::Free},
                                },
                            });
                            let sword_in_hand=held_sword.in_hand;
                            held_sword.moves=objects.ledge_bank.filter(|b|b.num_anims==sword::CLIP_BANK_ANIMS);
                            let melee=objects.sword_bank.as_ref().map(|bank|sword::Tick {
                                sword:&mut held_sword,bank,edges:item_edges,
                                stick:&held_items.stick,buttons:save.equipment.button_items,
                                held:state.buttons.is_held(button::SQUARE),equipped:melee_equipped,
                                outdoors:!link.indoors,
                                gameplay_owned:guard_owned&&scene_id.follow_camera(),
                                targeting:native_attention.player.targeting||native_attention.player.parallel,hostile:native_attention.player.focus.is_some()&&!native_attention.player.friendly,
                            });
                            link.health_critical=save.health_is_critical(); // Player_ChooseNextIdleAnim (before `hit` borrows the save)
                            let hit=objects.hurt_bank.as_ref().map(|bank|player_hit::Tick {
                                state:&mut body_hit,save:&mut *save,bank,gameplay_owned:guard_owned,
                                r_held:state.buttons.is_held(button::R1),b_press:hit_sword_input,melee_at_hit,
                            });
                            if let Some(tree)=mouth.as_mut().filter(|tree|tree.active()){
                                held_sword.interrupt_for_damage();held_guard.cancel_for_body_hit();
                                scene_actors::calls::oot_treemouth_call_player(
                                    tree,&actor_world,&mut link,col.as_ref(),s,Some(&collision_set));
                                link_events=player::Events::default();
                            }else if let Some(g)=greeting.as_mut().or(ending.as_mut().map(|e|&mut e.play)).or(farewell.as_mut().map(farewell::Farewell::play_mut)){
                                held_sword.interrupt_for_damage();held_guard.cancel_for_body_hit();
                                g.player_tick(&mut link,col.as_ref(),s,Some(&collision_set),scene_id);link_events=player::Events::default();
                            }else{
                            // Both code owners are bound by this phase's lease, and the Dive owner (Link's dive, before his tick) whenever it is installed.
                            if dive_on&&link.is_swimming(){scene_actors::calls::oot_dive_call_run(&mut link,&input,input_yaw,unsafe{OOT_TREE_ROOM} as u8,&objects);} if scene_actors::ocarina::posing(){scene_actors::ocarina::oot_ocarina_call_run(&mut link,&state,&prev_pad.buttons,&objects);} link.navi_text=navi.text_id(); link.navi_forced=navi.forced(); /* player->naviTextId from Navi's last tick (C-up) */ /* Player_ChooseNextIdleAnim reads it and health_critical */ link.water_room=cur_room as u8;let ledge=scene_id.follow_camera().then(||player::LedgeTick{
                                bank:objects.ledge_bank.as_ref(),bank_free:objects.ledge_free,in_hand:sword_in_hand,leased:ledge_hot});
                            link_events=scene_actors::calls::oot_player_call_tick(
                                &mut link,&input,input_yaw,col.as_ref(),s,Some((&mut held_guard,guard_services)),hit,melee,Some(&collision_set),focus,ledge);
                            }
                            // func_80843E64: Player_InflictDamage(-8 / -16), Player_RequestQuake(32967, 2, 30).
                            if link_events.fall_impact == 3 {
                                cam.request_quake(33267u16 as i16, 3, 12);
                            } else if let Some(pulse) = body_hit.landing(save, link_events.fall_impact) {
                                rumble::request(pulse);
                                if link_events.fall_impact < 3 {
                                    cam.request_quake(32967u16 as i16, 2, 30);
                                    sfx::play_if_held(0x083E); // NA_SE_PL_BODY_HIT
                                    sfx::play_if_held(0x683A); // child NA_SE_VO_LI_LAND_DAMAGE_S
                                }
                            }
                            if link_events.body_hurt { held_sword.interrupt_for_damage(); /* func_80837C0C: his hurt voice when the hit leaves him alive on the ground (knocked into the air: NA_SE_VO_LI_FALL_L, not cooked) */ if save.health != 0 && link.on_ground { sfx::play_id(sfx::NA_SE_VO_LI_DAMAGE_S_KID); } }
                            link.movement_sounds(col.as_ref()); if link.take_step() && link.on_ground {
                                sfx::play_id(walk_sfx(link.floor_poly, col.as_ref()));
                                unsafe { OOT_FOOTSTEPS = OOT_FOOTSTEPS.wrapping_add(1) };
                            }
                        }
                        #[cfg(feature="guard-stab")]
                        {
                            if guarded && held_guard.stabbing() {
                                guard_freeze=held_guard.stab_contact(&mut link,&mut held_sword,col.as_ref(),hard,
                                    &mut held_items.stick,&mut save.inventory.ammo[0]);
                                if melee_at_hit==Some(true) {
                                    shield_guard::Guard::break_stick(&mut held_sword,&mut held_items.stick,&mut save.inventory.ammo[0]);
                                }
                            }
                            held_guard.update_blade(&mut held_sword);
                        }
                        if let Some(bank) = objects.sword_bank.as_ref().filter(|_| !held_guard.owns_player() && !body_hit.owns_player() && !mouth.as_ref().map_or(false,|tree|tree.active())) {
                            let swinging = held_sword.weapon_active(); scene_actors::calls::oot_sword_call_frame(
                                &mut held_sword,bank,&mut link,s); /* func_80833A20: blade and voice as the melee state turns on */ if !swinging && held_sword.weapon_active() { held_sword.play_swing(); }
                            // func_80844BE4's Player_SetInvulnerability(-8) and EnMThunder_EmptySpinAttack's sounds as a spin is let go (no magic: no wave);
                            // func_8083BA90's voice as the jump slash leaves the ground.
                            let events=held_sword.take_events();
                            if events&sword::EV_SPIN_RELEASE!=0 { body_hit.set_invulnerability(-8); sfx::play_id(sfx::NA_SE_IT_ROLLING_CUT); sfx::play_id(sfx::NA_SE_IT_SWORD_SWING_HARD); }
                            if events&sword::EV_JUMP_LAUNCH!=0 { sfx::play_id(sfx::NA_SE_VO_LI_SWORD_L_KID); }
                            if held_sword.busy() {
                                link.action = player::Action::Sword;
                            } else if link.action == player::Action::Sword {
                                link.action = player::Action::Idle;
                                link.speed_xz = 0;
                                link.anim.play_loop(s, player::ANIM_IDLE);
                            }
                        }
                    }
                            })}.expect("player phase lease");
            if link.drop_after_movement(&link_events) {
                scoped_actor!(actor_code,Lift,LIFT_TICK,oot_lift_call_tick(lift::Update::Drop {
                    yaw:link.shape_yaw, col:col.as_ref(), room:cur_room as u8,
                }));
                action_label=hud::ActionLabel::None;
            }
            if let Some(out) = door_out { for &id in out.sounds.iter().filter(|&&id| id != 0) { sfx::play_id(id); } if let Some(door) = out.door_cam { cam.door = Some(door); } if out.offer && door_walk.is_none() { action_label = hud::ActionLabel::Open; } #[cfg(any(feature = "dekutest", feature = "routecheck"))] { /* The door nearest to Link: action, bars in fifths, height, its room, Link walking, the surprise frame, the offer. */ let me = link.pos_units(); let door = tree_doors.doors.iter().flatten().min_by_key(|d| (d.home[0] - me[0]).pow(2) + (d.home[2] - me[2]).pow(2)); if let Some(door) = door { unsafe { OOT_DOOR_STATE = [door.action as i32, door.bars as i32, door.height, door.room as i32, door_walk.is_some() as i32, door_surprise.map_or(-1, |f| f as i32), out.offer as i32, door_accept as i32]; } } } if let Some(room) = out.clear { let _ = scene_flags.set_clear(room, true); } if let Some(frame) = door_surprise.as_mut() { *frame = (*frame + 1).min(45); } match out.event { tree_door::Event::Cross { room } if scene_id==scene_runtime::SceneId::DekuBoss && room as usize != cur_room => { change_lair_room(room as usize,&mut fb,&mut actor_code,&mut gohma,&mut tree_room_slot,&mut actor_world,&objects,&mut scene_flags,col.as_ref(),&rooms,&mut prm,&mut tree_doors,frame); cur_room = room as usize; } tree_door::Event::Cross { room } if scene_id==scene_runtime::SceneId::DekuTree && tree_room_slot.is_some() && room as usize != cur_room => { change_tree_room(room as usize,&mut fb,&mut actor_code,&mut actor_world,&mut background_owners,&mut objects,&mut link,&mut scene_flags,col.as_ref(), tree_room_slot.as_deref_mut().unwrap_or(&mut []),&mut rooms,&mut prm,&mut web_world,&mut deku_babas,&mut skulltulas,&mut skullwalls,&mut tree_doors,&mut chest_actor,&mut treasure_light,&mut baba_world,&mut *save,cur_room); cur_room = room as usize; } tree_door::Event::Closed { surprise: true } => { door_surprise = Some(0); } tree_door::Event::Restore => { door_surprise = None; link.action = player::Action::Idle; } _ => {} } } }
            if link.crawl_offer { action_label = hud::ActionLabel::Enter; }
            if link.is_crawling() { action_label = hud::ActionLabel::None; }
            action_label = own_action(action_label, &mut link, &mut navi);
            if let Some(owner) = link_events.talk {
                if !held_sword.ready_for_item_get() && link.talking_to_npc() {
                    if let Some(bank) = objects.sword_bank.as_ref() {
                        held_sword.begin_putaway(bank);
                        sword_pending_talk = Some(owner);
                        link_events.talk = None;
                        link.action = player::Action::Sword;
                    }
                }
            }
            if held_sword.ready_for_item_get() {
                if let (Some(owner),Some(model)) = (sword_pending_talk.take(), skm.as_ref()) {
                    link.resume_putaway_talk(model);
                    link_events.talk = Some(owner);
                }
            }
            // Navi: toward Link's head, or what the attention system offers her; into
            // his hat when idle. Positions come from the last posed skeleton.
            {
                // One lease for Navi's target search (was one per call).
                const PHASE:[scene_actors::admission::CallRequest;3]=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_ATTENTION},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Shop,selector:scene_actors::calls::SHOP_TICK_NAVI_PIVOT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_ELF_NAVI}];
                let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                let count=actor_code.leasable(&PHASE,&mut requests);
                unsafe{actor_code.call_leased(&requests[..count],||{
                    let o = link.pos_units();
                    let limb = |i: usize| unsafe {
                        [
                            o[0] + LINK_POSE.pos[i][0] / 100,
                            o[1] + LINK_POSE.pos[i][1] / 100,
                            o[2] + LINK_POSE.pos[i][2] / 100,
                        ]
                    };
                    // Every kit below has a Forest owner for the fairy, but only the
                    // Tree proper has an Elf_Msg bank and its Dungeon owner.
                    let leaving = exit_transition.is_some() || link_events.exit.is_some();
                    let village = scene_runtime::kokiri_interactions_active(scene_id, leaving);
                    let tree = matches!(scene_id, scene_runtime::SceneId::DekuTree | scene_runtime::SceneId::DekuBoss);
                    let target = if village || (tree && !leaving) {
                        let want = village && !link.is_talking();
                        let lock = native_attention.player.focus;
                        let actor = scene_actors::calls::oot_forest_call_attention(&actor_world,o,link.shape_yaw,ko_focus_y,&mut navi,&link,scene_id.navi_hints(),lock,item_get_phase.is_some()||ending.is_some(),save,if let Some(c)=item_camera.as_ref(){c.eye}else{cam.eye},want);
                        // Inside the Deku Tree Navi's call runs too: her C-up talk and the tree's Navi spots
                        // (Elf_Msg), whose table rides in the tree's text bank.
                        let spots = match objects.scrub_text { Some(bank) => text_pack::htx(bank, text_pack::ELF_SPOTS), None => None };
                        if let Some(s) = spots {
                            // SAFETY: this view lasts only until the call returns, before eggs_tick mutates it.
                            scene_actors::calls::oot_dungeon_call_elf_navi(&mut navi, &mut actor_world, s, cur_room as u8, &mut scene_flags,
                                &link, lock, tree_doors.hint, unsafe { (*core::ptr::addr_of!(EGGS)).as_deref() });
                        }
                        actor
                            .map(|a| navi::Target {
                                pos: a.pos,
                                kind: if a.npc { navi::TargetKind::Npc } else { navi::TargetKind::Prop },
                            }).or_else(|| mido_actor.as_ref().and_then(|m| { let m = m.pos.map(|v| v >> 8); let d = [o[0] - m[0], o[1] - m[1], o[2] - m[2]]; (want && d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 100 * 100 && fixed::yaw_of(d[0], d[2]).wrapping_sub(0x8000u16 as i16).wrapping_sub(link.shape_yaw).unsigned_abs() <= 0x2AAA).then(|| navi::Target { pos: [m[0], m[1] + ko_focus_y, m[2]], kind: navi::TargetKind::Npc }) })) // Mido (En_Md, ATTENTION_RANGE_6: 100 units) is an NPC Navi hovers over too
                    } else {
                        None
                    };
                    let target = if !link.is_talking() && item_get_phase.is_none()
                        && exit_transition.is_none() && link_events.exit.is_none()
                    { native_attention.fairy_enemy.or(target) } else { target };
                    #[cfg(feature = "scenecheck")]
                    unsafe { OOT_NAVI_KOKIRI_TARGET = target.is_some() as u32; }
                    if scene_id == scene_runtime::SceneId::KokiriShop
                        && keeper_actor.as_ref().map_or(false, |keeper| keeper.conversation.hides_player(item_get_phase))
                    {
                        scene_actors::calls::oot_shop_call_tick_navi_pivot(&mut navi);
                    } else if item_get_phase.is_some() {
                        // Short chest openings stay on the ordinary camera.
                        navi.camera_orbit(item_camera.as_ref().map_or(cam.eye, |c| c.eye));
                    } else if let Some(cue) = mouth.as_ref().and_then(|tree| tree.navi_cue()).or_else(|| ending.as_ref().map(|e| &e.play).or(farewell.as_ref().map(farewell::Farewell::play)).and_then(cutscene::Play::navi_cue)) {
                        navi.cue(cue); // EnElf under csCtx.actorCues[8]
                    } else {
                        navi.update({ let f = link.attention_focus; [f[0] >> 8, (f[1] >> 8) + 5, f[2] >> 8] }, limb(PLAYER_LIMB_HAT), target); // over Link she hovers at his focus (head + (1100,-700,0)) + lockOnArrowOffset 500 * 0.01 (Attention_SetNaviState)
                    }
                            })}.expect("Navi target lease");
            }
            prev_pad = state;
            prev_pad.buttons = raw_buttons;
            // Test harness: drive Link across each En_Holl boundary on a fixed script
            // (no pad, no collision) so a capture can verify the room swap fires and
            // the destination room renders.
            #[cfg(feature = "roomtest")]
            {
                let (p, y, _cy, force_room) = roomtest_script(frame);
                link.set_pos_units(p);
                link.yaw = (y << 8) as i16;
                link.shape_yaw = link.yaw;
                if let Some(room) = force_room {
                    if room < rooms.len() && room != cur_room {
                        if let Some(p) = rooms[room].and_then(Prm::new) {
                            let placements=match room{0=>oact.as_ref(),1=>meadow_placements.as_ref(),2=>sword_room_actors.as_ref(),_=>None};
                            if cur_room==1 && room!=1 {retire_native_babas(&mut actor_code,&mut baba_world,&mut actor_world).expect("C7 Destroy before room request");}
                            if room!=1 && mouth.is_some(){
                                destroy_mouth(&mut actor_code,&mut *mouth,&mut mouth_collision,&mut actor_world,&mut background_owners,&mut link);
                                unsafe{actor_code.retire(scene_actors::admission::Scene::Treemouth).expect("roomtest background retirement");}
                            }
                            retire_native_chest(&mut actor_code,&mut treasure_light,&mut objects,&mut chest_actor,&mut actor_world,&mut background_owners,&mut link)
                                .expect("roomtest native Box Destroy");
                            scoped_actor!(actor_code,Forest,FOREST_ENTER_ROOM,oot_forest_call_enter_room(
                                &mut actor_world,room as u8,col.as_ref(),placements,&mut scene_flags,false))
                                .expect("roomtest original placement request");
                            if cur_room==1 {baba_room_active=false;}
                            if cur_room==0 {mido_actor=None;}
                            room::flush_wait(); // the previous OT may still be drawing
                            vram::upload(&p);
                            texanim::setup(&p, &fb);


                            music::river_room(room == 0);
                            loader::require(true); actor_code.enter_kokiri_room(room != 1).expect("World owner room change"); loader::require(false);
                            loader::require(true); admit_treasure_materials(&mut actor_code,&mut objects).expect("roomtest child destinations"); loader::require(false);
                            prm = scene_bundle::ScenePrm::live(p);
                            cur_room = room;
                        }
                    }
                }
            }



            // Advance the background music sequencer.
            frametime::pump_music();
            frame = frame.wrapping_add(1);
            place_name::place_update();
            eyes = skeleton::face_state(blink.tick());

            // Inside the Deku Tree: the En_Holl joints of the scene (TRN) request the room Link is crossing into. One
            // room is resident: it streams into the bundle's room slot (the arena is a stack and the banks above the
            // bundle cannot move), behind a black frame; the old room's native actors take their Destroy first, then
            // the pool swaps the placements of the two rooms (z_room Room_RequestNewRoom / Room_FinishRoomChange) and
            // the new room's owners build their actors.
            if scene_id == scene_runtime::SceneId::DekuTree && exit_transition.is_none() && tree_room_slot.is_some() {
              // The scene's transition actors ride in rooms[1] (the tree has no room 1 mesh slot): chunk 188.
              if let Some(t) = rooms[1].and_then(transitions::Trn::new) {
                let lp = link.pos_units();
let hooked = door_hook_room.take(); if let Some(dest) = if hooked.is_some() { hooked } else { t.next_room(lp[0], lp[1], lp[2], cur_room as i8) } {
                    let dest = dest as usize;
                    if dest != cur_room && dest < YDAN_ROOMS {
                        change_tree_room(dest,&mut fb,&mut actor_code,&mut actor_world,&mut background_owners,&mut objects,&mut link,&mut scene_flags,col.as_ref(),
tree_room_slot.as_deref_mut().unwrap_or(&mut []),&mut rooms,&mut prm,&mut web_world,&mut deku_babas,&mut skulltulas,&mut skullwalls,&mut tree_doors,&mut chest_actor,&mut treasure_light,&mut baba_world,&mut *save,cur_room);
                        cur_room = dest;
                        
                    }
                }
              }
            }

            if scene_id == scene_runtime::SceneId::DekuTree {
                pause::deku_map::visit(&mut *save, cur_room as u8, link.pos[1]);
            }

            // Room transitions: the faithful En_Holl boundary test. When Link crosses
            // a tunnel boundary into a different room, swap the rendered geometry and
            // re-upload that room's textures. Collision/fog are scene-wide, so they
            // are untouched -- Link's position is continuous across the swap.
            if scene_id == scene_runtime::SceneId::Kokiri {
              if let Some(ref t) = trn {
                let lp = link.pos_units();
let hooked = door_hook_room.take(); if let Some(dest) = if hooked.is_some() { hooked } else { t.next_room(lp[0], lp[1], lp[2], cur_room as i8) } {
                    let dest = dest as usize;
                    if dest < rooms.len() && dest != cur_room {
                        if let Some(p) = rooms[dest].and_then(Prm::new) {
                            let placements=match dest{0=>oact.as_ref(),1=>meadow_placements.as_ref(),2=>sword_room_actors.as_ref(),_=>None};
                            if cur_room==1 && dest!=1 {retire_native_babas(&mut actor_code,&mut baba_world,&mut actor_world).expect("C7 Destroy before room request");}
                            if dest!=1 && mouth.is_some(){
                                destroy_mouth(&mut actor_code,&mut *mouth,&mut mouth_collision,&mut actor_world,&mut background_owners,&mut link);
                                unsafe{actor_code.retire(scene_actors::admission::Scene::Treemouth).expect("native mouth room Destroy");}
                            }
                            retire_native_chest(&mut actor_code,&mut treasure_light,&mut objects,&mut chest_actor,&mut actor_world,&mut background_owners,&mut link).expect("native Box room teardown");
                            if scoped_actor!(actor_code,Forest,FOREST_ENTER_ROOM,oot_forest_call_enter_room(
                                &mut actor_world,dest as u8,col.as_ref(),placements,&mut scene_flags,false)).is_err(){
                                loop{}
                            }
                            if cur_room==1 {baba_room_active=false;}
                            if cur_room==0 {mido_actor=None;}
                            room::flush_wait(); // the previous OT may still be drawing
                            vram::upload(&p);
                            texanim::setup(&p, &fb);

                            music::river_room(dest == 0);
                            loader::require(true); actor_code.enter_kokiri_room(dest != 1).expect("World owner room change"); loader::require(false);
                            loader::require(true); admit_treasure_materials(&mut actor_code,&mut objects).expect("native room child destinations"); loader::require(false);
                            prm = scene_bundle::ScenePrm::live(p);
                            cur_room = dest;

                            if dest==2 {
                                need(&mut actor_code,scene_actors::admission::Scene::Box);
                                if let (Some(placements),Some(model),Some(collision))=(sword_room_actors.as_ref(),objects.chest_skm.as_ref(),objects.chest_collision.as_ref()){
                                    if let Some(entry)=placements.entries().iter().find(|entry|entry.id==chest_site::BOX_ACTOR&&chest_site::admitted(entry.params)){
                                        assert!(chest_actor.put(scoped_actor!(actor_code,Box,BOX_INIT,oot_box_call_init(&mut actor_world,&mut background_owners,*entry,2,&scene_flags,model,collision,false)).expect("native Box Init")));
                                    }
                                }
                            }

                        }
                    }
                }
              }
            }

            let mut baba_out=dekubaba_world::Output::default();
            let mut st_out=skulltula_world::Output::default();
            let mut sw_out=skullwall_world::Output::default();
            // One lease for the whole actor-update phase (was one per call).
            let mut picked = {
                const PHASE:[scene_actors::admission::CallRequest;31]=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_ENTER_ROOM},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_CREATE_MIDO},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_INITIALISE_MIDO},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Player,selector:scene_actors::calls::PLAYER_PUBLISH_BODY},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Karebaba,selector:scene_actors::calls::KAREBABA_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_TICK_MIDO},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Villager,selector:scene_actors::calls::VILLAGER_TICK},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Villager,selector:scene_actors::calls::VILLAGER_FAIRIES_TICK},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_UPDATE_PROPS},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::World,selector:scene_actors::calls::WORLD_TICK},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Karebaba,selector:scene_actors::calls::KAREBABA_OFFER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Karebaba,selector:scene_actors::calls::KAREBABA_PARENT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_OFFER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_PARENT},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_CONTACTS},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skulltula,selector:scene_actors::calls::SKULLTULA_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skulltula,selector:scene_actors::calls::SKULLTULA_CONTACTS},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skullwall,selector:scene_actors::calls::SKULLWALL_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skullwall,selector:scene_actors::calls::SKULLWALL_CONTACTS},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Player,selector:scene_actors::calls::PLAYER_SWORD_REGISTER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Player,selector:scene_actors::calls::PLAYER_GUARD_REGISTER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Karebaba,selector:scene_actors::calls::KAREBABA_REGISTER},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::CollisionEngine,selector:scene_actors::calls::ENGINE_PLAYER_CONTACTS},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_SPAWN_CURRENCY},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::World,selector:scene_actors::calls::WORLD_STEP},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:scene_actors::calls::FOREST_UPDATE_CURRENCY},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Shop,selector:scene_actors::calls::SHOP_TICK_KEEPER},scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Gohma,selector:scene_actors::calls::GOHMA_RUN},scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Eggs,selector:scene_actors::calls::EGGS_RUN},scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Door,selector:scene_actors::calls::DOOR_RUN}];
                const _:()=assert!(PHASE.len()<=scene_actors::admission::MAX_LEASE_CALLS);
                let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                let count=actor_code.leasable(&PHASE,&mut requests); let world_on=actor_code.contains(scene_actors::admission::Scene::World);
                unsafe{actor_code.call_leased(&requests[..count],||{
                if scene_id.follow_camera() {
                    scene_actors::calls::oot_forest_call_enter_room(
                        &mut actor_world,cur_room as u8,col.as_ref(),None,&mut scene_flags,true)
                        .expect("native old-room Destroy before FinishRoom");
                    if scene_id == scene_runtime::SceneId::Kokiri && cur_room==0 && mido_actor.is_none(){
                        mido_actor=oact.as_ref().zip(mido_path.as_ref()).and_then(|(placements,path)|
                            scene_actors::calls::oot_forest_call_create_mido(placements,Some(path),save));
                        if let (Some(actor),Some(model))=(mido_actor.as_mut(),objects.mido_skm.as_ref()){
                            scene_actors::calls::oot_forest_call_initialise_mido(actor,model);
                        }
                    }
                }

                // Single registration after Player motion; copied previous actual
                // gameplay draw survives catch-up ticks and paused/pivot frames.
                let door_flags=player_body::door_flags(door_walk.is_some(),door_surprise.is_some());
                let door_locked=door_flags!=0;
                #[cfg(feature="moving-guard")]
                if door_locked || exit_transition.is_some() || item_get_phase.is_some() || textbox_open
                    || held_items.aim.active || token_freeze.held() || sword_pending_chest || sword_pending_talk.is_some()
                { held_guard.upper=Default::default(); }
                let body_state=player_body::State {
                    // Player_ActionHandler_2 (7330..7384) sets bit29 on
                    // accepted GetItem/chest parenting, including putaway wait.
                    flags1:(if link.action==player::Action::Talk || sword_pending_chest || item_get_flow.owner().is_some() {player_body::LOCKED_29}else{0})
                        |door_flags
                        |if held_guard.defending(){player_body::SHIELDING}else{0}
                        |body_hit.body_flags(),
                    flags2:0,
                    invincibility:body_hit.invincibility
                };
                scene_actors::calls::oot_player_call_publish_body(&mut link,body_state);
                // Actor tick: culling, NPC animation, rupee pickup (Rupees_ChangeBy caps
                // at the child wallet's 99).
                // Both Babas use ENEMY and then MISC for their drops. Both
                // categories pause under bit 29 (z_actor.c:2369..2391).
                // Keep the room and draw owners live throughout the shutter.
                let in_tree=scene_id==scene_runtime::SceneId::DekuTree;
                let update_karebaba=baba_room_active && !door_locked;
                let mut active_deku=deku_babas.as_mut().filter(|_|in_tree && !door_locked);
                let mut picked = if scene_id.follow_camera() || scene_id.actor_list() {
                    if update_karebaba {
                        actor_world.clear_attention_category_priorities(5,native_attention.player.focus);
                        actor_world.clear_attention_category_priorities(8,native_attention.player.focus);
                        if let (Some(world),Some(model))=(baba_world.as_mut(),objects.baba_model.as_ref()) {
                            scene_actors::calls::oot_en_karebaba_call_update(world,link.pos,&mut actor_world,&mut scene_flags,model,col.as_ref(),&mut held_items.hits);
                        }
                    }
                    if scene_id==scene_runtime::SceneId::DekuTree {
                        actor_world.clear_attention_category_priorities(5,native_attention.player.focus);
                        actor_world.clear_attention_category_priorities(8,native_attention.player.focus);
                        if let (Some(world),Some(model))=(active_deku.as_deref_mut(),objects.baba_model.as_ref()) {
                            baba_out=scene_actors::calls::oot_dungeon_call_baba_update(world,&mut actor_world,link.pos,col.as_ref(),model,&mut held_items.hits,(tick!=0&&!cfg_old()).then_some(&actor_projection)).expect("original 0055 Update");
                            // The same En_Item00 actor as a larva or Skullwalltula's
                            // Nut, with the Baba's direct throw instead of a table yaw.
                            for pos in baba_out.nuts.into_iter().flatten() {
                                let drop=collectible::Drop {kind:collectible::NUTS,quantity:1,origin:collectible::Origin::Direct};
                                let _=scene_actors::calls::oot_forest_call_spawn_currency(&mut actor_world,drop,pos,&mut drop_random);
                            }
                        }
                        // No talk/held/parent exception is possible for En_St.
                        if let (Some(world),Some(model))=(body_state.active_enemy(skulltulas.as_mut()),objects.mido_skm.as_ref()) {
                            st_out=scene_actors::calls::oot_skulltula_call_update(world,&mut actor_world,&link.pos,frame,col.as_ref(),model,&mut held_items.hits).expect("original 0037 Update");
                            // Item_DropCollectibleRandom(TABLE_14) of the dying Skulltula, in this phase's Forest lease.
                            if let Some((pos,index))=st_out.drop {
                                if let collectible::Selection::Items(drop)=collectible::table_drop(14,index,&drop_context(save)) {
                                    if scene_actors::calls::oot_forest_call_spawn_currency(&mut actor_world,drop,pos,&mut drop_random).is_err() {
                                        telemetry::dprint("ACT unsupported collectible\n");
                                    }
                                }
                            }
                        }
                        if let (Some(world),Some(model))=(skullwalls.as_mut(),objects.mido_skm.as_ref()) {
                            sw_out=scene_actors::calls::oot_skullwall_call_update(world,&mut actor_world,link.pos,&cam,col.as_ref(),model,&mut held_items.hits).expect("original 0095 Update");
                            // Item_DropCollectibleRandom(TABLE_3) of the burnt Skullwalltula, in this phase's Forest lease.
                            if let Some((pos,index))=sw_out.drop {
                                if let collectible::Selection::Items(drop)=collectible::table_drop(3,index,&drop_context(save)) {
                                    if scene_actors::calls::oot_forest_call_spawn_currency(&mut actor_world,drop,pos,&mut drop_random).is_err() {
                                        telemetry::dprint("ACT unsupported collectible\n");
                                    }
                                }
                            }
                        }
                    if !link.is_talking() { eggs_tick(&mut actor_world,&objects,col.as_ref(),&link,held_sword.weapon_active(),&mut scene_flags,save,&mut drop_random); } }
                    actor_world.clear_attention_category_priorities(4,native_attention.player.focus);
                    if cur_room == 0 {
                        if let Some(mido) = mido_actor.as_mut() {
                            mido_attention_cache=(mido.pos,link.pos);
                            scene_actors::calls::oot_forest_call_tick_mido(mido, &mut link,
                                objects.mido_skm.as_ref(), mido_path.as_ref(), col.as_ref(), frame);
                        }
                    }
                    actor_world.clear_attention_category_priorities(6,native_attention.player.focus);
                    if gohma.is_some() { actor_world.clear_attention_category_priorities(9,native_attention.player.focus); }
                    props_attention_player=link.pos;
                    // The villagers' fade, look and blink (the Villager owner, Kokiri only) ahead of the Forest's prop update.
                    if scene_id==scene_runtime::SceneId::Kokiri || scene_id.actor_list() {scene_actors::calls::oot_villager_call_tick(&mut actor_world,&link,cur_room as u8,frame,save,scene_id==scene_runtime::SceneId::Kokiri,gameplay_msg.as_ref().map_or((0,0),|d|(d.message.text_id,d.message.page_index as u8)),mido_actor.as_ref());}
                    let picked=scene_actors::calls::oot_forest_call_update_props(&mut actor_world, &mut link, cur_room as u8, &mut objects, &scene_flags, &mut cam, &mut held_items.hits);
                    // Object_Kankyo follows the props in Kokiri's actor list.
                    if scene_id==scene_runtime::SceneId::Kokiri { scene_actors::calls::oot_villager_call_fairies_tick(&actor_world,&link); }
                    // The hidden rupees, Navi's text spots and the signs (the World owner, Kokiri rooms 0 and 2) after the Forest's update.
                    if world_on {picked+scene_actors::calls::oot_world_call_tick(&mut actor_world,&link,cur_room as u8)} else {picked}
                } else {
                    0
                };
                if (update_karebaba || (in_tree && !door_locked) || (!door_locked && gameplay_objects::seeds().is_some()))
                    && !sword_pending_chest && item_get_phase.is_none() && !textbox_open && exit_transition.is_none()
                    // Actor_OfferGetItem (z_actor.c:1867) checks the current action.
                    && !held_sword.charging_spin && held_guard.can_accept_drop(&body_hit)
                    && !link.is_crawling() {
                    // The stick of a pruned Karebaba (the meadow, the Deku Tree's Withered Babas) or of a pruned Deku Baba (the Deku Tree).
                    let mut offered=active_deku.as_deref()
                        .and_then(|world|scene_actors::calls::oot_dungeon_call_baba_offer(world,&actor_world,link.pos))
                        .or_else(||baba_world.as_ref()
                            .and_then(|world|scene_actors::calls::oot_en_karebaba_call_offer(world,&actor_world,link.pos))
                            .map(|owner|dekubaba_world::Offer{get_id:7,id:owner.generation,owner}));
                    if offered.is_none(){offered=actor_world.pickup_offer();}
                    {
                        if let Some(offer)=offered {
                            // SAME globally issued pool generation as installed EnBox.
                            // ItemGet::accept rejects every active transaction; finish
                            // clears history. Parent still revalidates the full key.
                            let owner=offer.id;
                            let get=i16::from(offer.get_id);
                            let reward_text=objects.pickup_text(offer.get_id);
                            let contract=save::item_get::resolve(get,save);
                            let resources=contract.as_ref().map_or(false,|contract|
                                contract.presentation==save::item_get::Presentation::Immediate
                                || (skm.as_ref().map_or(false,|model|
                                        model.anims().get(ANIM_GET_ITEM_SHORT as usize).map_or(false,|clip|clip.frame_count==22))
                                    && objects.sword_bank.is_some()
                                    && objects.reward_model(offer.get_id).map_or(false,|(model,reward_slot)|
                                        vram::actor_model_slots(reward_slot)
                                            .iter().take(model.num_textures as usize).all(|slot|slot.valid))
                                    && message::Message::new(reward_text).map_or(false,|text|text.gameplay_supported())));
                            if resources {
                                if let Ok(contract)=item_get_flow.accept(owner,get,save) {
                                    let parented=if offer.owner.profile==actors::EN_ITEM00 { actor_world.parent_pickup(offer.owner) } else if in_tree && offer.owner.profile!=karebaba::ACTOR_ID {
                                        active_deku.as_deref_mut().map_or(false,|world|scene_actors::calls::oot_dungeon_call_baba_parent(world,&actor_world,offer))
                                    } else {
                                        baba_world.as_mut().map_or(false,|world|scene_actors::calls::oot_en_karebaba_call_parent(world,&actor_world,offer.owner))
                                    };
                                    assert!(parented,"stale original item parent");
                                    if contract.presentation==save::item_get::Presentation::Immediate {
                                        if item_get_flow.award(save,None).is_ok(){let _=item_get_flow.finish();}
                                    } else {
                                        link.speed_xz=0;link.vel_y=0;
                                        item_get_phase=Some(10);item_get_started=true;
                                        if let Some(bank)=objects.sword_bank.as_ref(){held_sword.begin_drop_putaway(bank,&mut held_guard);}
                                    }
                                }
                            }
                        }
                    }
                }
                // Consume the preceding tick's AT above, then register this tick's
                // native hand pose independently of GPU presentation cadence.
                #[cfg(feature="guard-stab")]
                let ordinary_blade=!held_sword.guarded;
                #[cfg(not(feature="guard-stab"))]
                let ordinary_blade=true;
                if let Some(bank) = objects.sword_bank.as_ref().filter(|_|ordinary_blade) {
                    scene_actors::calls::oot_player_call_sword_register(
                        &mut held_sword,bank,&mut link);
                }
                // Publish native shield/body collision geometry for the next actor
                // collision result, without tying registration to GPU presentation.
                unsafe {
                    #[cfg(feature="moving-guard")]
                    let moving = skm.as_ref().is_some_and(|model|held_guard.register_upper(model,&link,&mut LINK_POSE));
                    #[cfg(not(feature="moving-guard"))]
                    let moving = false;
                    if !moving { scene_actors::calls::oot_player_call_guard_register(
                        &mut held_guard,objects.guard_bank.as_ref(),&link,&mut LINK_POSE,
                        !textbox_open && item_get_phase.is_none() && exit_transition.is_none() && !body_hit.player_dead_flag(),
                        #[cfg(feature="guard-stab")] &mut held_sword); }
                    // AC and OC share the native pose-derived registration gates;
                    // Hurt supplies invincibility/DEAD to Player publication above.
                }
                if update_karebaba {
                    if let Some(world)=baba_world.as_ref(){
                        let records=scene_actors::calls::oot_en_karebaba_call_register(world,&actor_world);
                        scene_actors::calls::oot_collision_engine_call_player_contacts(&actor_world,&records,held_guard.collision,
                                &mut link,&mut held_guard,&mut body_hit);
                    }
                }
                if scene_id==scene_runtime::SceneId::DekuBoss && !link.is_talking(){if let Some(world)=gohma.as_deref_mut(){gohma_contacts(world,&actor_world,held_guard.collision,&mut link,&mut held_guard,&mut body_hit);}} if scene_id==scene_runtime::SceneId::DekuTree && !link.is_talking(){eggs_contacts(held_guard.collision,&mut link,&mut held_guard,&mut body_hit);} if scene_id==scene_runtime::SceneId::DekuTree {
                    if let Some(world)=active_deku.as_deref_mut(){
                        scene_actors::calls::oot_dungeon_call_baba_contacts(world,&actor_world,held_guard.collision,
                                &mut link,&mut held_guard,&mut body_hit);
                    }
                    // publish_player_contacts already rejects an immovable body.
                    // The Talk action above also publishes LOCKED_29.
                    if let Some(world)=skulltulas.as_mut(){
                        scene_actors::calls::oot_skulltula_call_contacts(world,&actor_world,held_guard.collision,&mut link);
                    }
                    if let Some(world)=skullwalls.as_mut(){
                        scene_actors::calls::oot_skullwall_call_contacts(world,&actor_world,held_guard.collision,
                                &mut link,&mut held_guard,&mut body_hit);
                    } if objects.scrub_bytes.is_some(){ scrub_out=scene_actors::calls::oot_door_call_run(tree_door::Op::Scrub(hintnuts_world::ScrubOp::Step{ door_locked, focus:&native_attention.player.focus,pool:&mut actor_world,objects:&objects,col:col.as_ref(),flags:&mut scene_flags,link:&mut link,frame:held_guard.collision, guard:&mut held_guard,hurt:&mut body_hit,talk:link_events.talk.or(sword_pending_talk),message:gameplay_msg.as_ref(),cam:&cam, test:scrub_test(&state.buttons,&prev_buttons), hits:&mut held_items.hits})).scrub; if let Some(pos)=scrub_out.heart { let drop=collectible::Drop::SCRUB_HEART; let _=scene_actors::calls::oot_forest_call_spawn_currency(&mut actor_world,drop,pos,&mut drop_random); } }
                }
                for cut in actor_world.take_grass_drops().into_iter().flatten() {
                    let pos = cut.pos;
                    unsafe { OOT_GRASS_CUTS = OOT_GRASS_CUTS.wrapping_add(u32::from(!cut.rock)); }
                    grass_burst_pos = pos;
                    if !cut.rock { grass_burst_timer = GRASS_BURST_FRAMES; } // a broken rock's drop (`lift.rs`) bursts no grass
                    let context = drop_context(save);
                    if let collectible::Selection::Items(drop) = collectible::grass_drop(cut.params, &mut drop_random, &context) {
                        if scene_actors::calls::oot_forest_call_spawn_currency(&mut actor_world,drop,pos,&mut drop_random).is_err() {
                            telemetry::dprint("ACT unsupported collectible\n");
                        }
                    }
                }
                if scene_id.follow_camera() || scene_id.actor_list() {
                    // The same queue receives broken pots in houses and hidden rupees in the shop.
                    // The sign pieces in flight and the rolling boulder (the World owner) just before the dropped currency's pass (the shop: its hidden rupee's flight).
                    if world_on {scene_actors::calls::oot_world_call_step(&mut actor_world,link.pos_units(),&held_guard.collision,&mut drop_random,col.as_ref(),&mut body_hit);}
                    picked += scene_actors::calls::oot_forest_call_update_currency(&mut actor_world,&link,frame,(!textbox_open && !door_locked && item_get_phase.is_none() && exit_transition.is_none()).then_some(&mut *save),&mut drop_random,col.as_ref());
                }
                if scene_id == scene_runtime::SceneId::KokiriShop {
                    if let (Some(keeper), Some(model)) = (keeper_actor.as_mut(), keeper_skm.as_ref()) {
                        scene_actors::calls::oot_shop_call_tick_keeper(keeper, model);
                    }
                }
                    picked
            })}.expect("actor update phase lease")
            };
            if baba_out.finishing_blow | st_out.finishing_blow | sw_out.finishing_blow { enemy_finish(); }
            // The sounds the Dungeon owner's actors asked for this tick.
            for &id in &baba_out.sounds[..usize::from(baba_out.sound_count)] { enemy_sfx(id); }
            for &id in &st_out.sounds[..usize::from(st_out.sound_count)] { enemy_sfx(id); }
            for &id in &sw_out.sounds[..usize::from(sw_out.sound_count)] { enemy_sfx(id); } if let Some(text)=sw_out.text{gameplay_msg=message::Message::new(text).map(message::Dialogue::new);} if scrub_out.close_text { gameplay_msg=None; link.end_talk(); }
            // `play->damagePlayer(play, -8)` of a Skulltula's body: the half heart goes through the body hit path.
            /* The lair: Gohma takes the item hit table's last pass and registers its shapes (`gohma_phase`) before the items close this tick's pass. */ if scene_id==scene_runtime::SceneId::DekuBoss && !link.is_talking() { let items=gohma_world::ItemInput{pad:state,before:prev_buttons,hand_centi:unsafe{LINK_POSE.pos[18]},free:link.on_ground&&item_get_phase.is_none()&&!textbox_open&&exit_transition.is_none()&&door_walk.is_none()&&door_surprise.is_none()&&!held_sword.busy()&&!body_hit.owns_player(),melee:held_sword.weapon_active()}; gohma_phase(&mut actor_code,&mut gohma,&mut actor_world,&objects,col.as_ref(),&mut link,objects.mido_skm.as_ref(),&mut cam,save,&mut scene_flags,frame,&mut body_hit,items,tick+1==sim_ticks); } { { held_items.scene=scene_id; held_items.cutscene_layer=unsafe{scene_change::CUTSCENE_LAYER}; let free=item_buttons&&link_events.exit.is_none()&&(link.on_ground||link.is_swimming())&&item_get_phase.is_none()&&!textbox_open&&exit_transition.is_none()&&door_walk.is_none()&&door_surprise.is_none()&&!held_sword.busy()&&!body_hit.owns_player()&&!scene_actors::ocarina::active()&&!matches!(gohma.as_deref(),Some(g) if g.cs!=0); #[cfg(feature="ocadiag")] unsafe{let d=&mut *core::ptr::addr_of_mut!(held_items::OOT_OCA_DIAG);d[8]=u8::from(link.on_ground)|u8::from(item_get_phase.is_none())<<1|u8::from(!textbox_open)<<2|u8::from(exit_transition.is_none())<<3|u8::from(door_walk.is_none())<<4|u8::from(door_surprise.is_none())<<5|u8::from(!held_sword.busy())<<6|u8::from(!body_hit.owns_player())<<7;d[9]=u8::from(!scene_actors::ocarina::active())|u8::from(!matches!(gohma.as_deref(),Some(g) if g.cs!=0))<<1;d[10]=d[10].wrapping_add(1);} scoped_actor!(actor_code,PlayerAction,PLAYER_ACTION_ITEMS_TICK,oot_player_action_call_items_tick(held_items,&state,&prev_buttons,save,&mut link,unsafe{&LINK_POSE},free,&mut held_sword,col.as_ref(),unsafe{&mut *core::ptr::addr_of_mut!(held_items::OOT_ITEMS_STATE)})); }  } if let Some(origin)=st_out.hurt { body_hit.touch_knockdown(save,link.pos_units(),origin,8); } if let Some(k)=unsafe{(*core::ptr::addr_of_mut!(ROOM_KNOCK)).take()} { body_hit.record_knockback(k.yaw,k.speed,k.rise); } if scene_id==scene_runtime::SceneId::DekuBoss { let idle=item_get_phase.is_none()&&!textbox_open; if let Some(g)=gohma.as_deref_mut(){ gohma_hand_overs(g,&mut item_get_flow,&mut item_get_phase,&mut item_get_started,&mut scene_flags,&mut link,save,&mut held_sword,objects.sword_bank.as_ref(),idle,&mut exit_transition); } }
            held_items.after_player_actions(&link, &link_events, item_get_started);
            #[cfg(all(feature="torchtest", not(feature="walkgear")))] unsafe{torch_test_stick(&link);} // after the items tick: the stand-in stick is what the web and the torches read next tick
            state.buttons = raw_buttons; // actor scripts and dialogue keep the physical sample

            // Native ITEMACTION precedes CHEST; a child spawned below first
            // updates on the following gameplay tick, using the previous clock.
            if treasure_light.as_ref().map_or(false,|child|!actor_world.treasure_light_alive(child.owner())){
                retire_treasure_light(&mut actor_code,&mut treasure_light,&mut objects,&mut actor_world)
                    .expect("native child Destroy after Kill");
                treasure_light_inside=false;
            }
            // One lease for the treasure light child and the chest (was one per call).
            let mut spawn_light=false;
            if treasure_light.is_some()||chest_actor.is_some(){
                const PHASE:[scene_actors::admission::CallRequest;3]=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Camera,selector:scene_actors::calls::CAMERA_CULLING},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::TreasureLight,selector:scene_actors::calls::TREASURE_LIGHT_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Box,selector:scene_actors::calls::BOX_UPDATE}];
                let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                let count=actor_code.leasable(&PHASE,&mut requests);
                unsafe{actor_code.call_leased(&requests[..count],||{
                if let Some(child)=treasure_light.as_mut(){
                    let (rotation,translation,plane)=actor_projection;
                    treasure_light_inside=scene_actors::calls::oot_camera_call_culling(nf::w3(child.position()),&rotation,translation,plane,nf::W::units(1000),nf::W::units(350),nf::W::units(700));
                    let parent=chest_actor.as_ref().map(|actor|scene_actors::treasure_light_profile::ParentFrame{
                        owner:box_actor::Actor::identity(actor.owner),frame_q12:actor.clock.animation.frame,
                        speed_q12:actor.clock.animation.play_speed});
                    let events=scene_actors::calls::oot_treasure_light_call_update(child,&mut actor_world,parent);
                    unsafe{OOT_TREASURE_LIGHT_STATE[3]=1;OOT_TREASURE_LIGHT_STATE[4]=child.light.frame_q12 as u32;
                        OOT_TREASURE_LIGHT_STATE[5]=u32::from(child.light.alpha_main);OOT_TREASURE_LIGHT_STATE[6]=u32::from(child.light.alpha_secondary);
                        if events.map_or(false,|event|event.finished){OOT_TREASURE_LIGHT_STATE[1]=OOT_TREASURE_LIGHT_STATE[1].saturating_add(1);}}
                }
                // Original CHEST category follows PROP/ITEMACTION callbacks.
                if let Some(model)=objects.chest_skm.as_ref(){for actor in chest_actor.iter_mut(){
                    let position=actor.position_q8.map(|v|v/256);
                    let ground=col.as_ref().and_then(|collision|collision.entity_floor(position[0],position[1]+1,position[2])).map(|hit|hit.0);
                    let events=scene_actors::calls::oot_box_call_update(actor,&actor_world,&mut background_owners,
                        &mut scene_flags,model,ground).expect("native CHEST update");
                    // EnBox_Open: the lock at frame 30 of the lid clip, the lid at frame 90 (the two ids are adjacent; at most one event a tick).
                    if events.unlock_sound|events.open_sound {sfx::play_id(sfx::NA_SE_EV_TBOX_UNLOCK+u16::from(events.open_sound));}
                    if events.light_child_and_fanfare {
                        assert!(treasure_light.is_none(),"one native light child per ordinary opening");
                        spawn_light=true;music::play_fanfare(music::Fanfare::ChestOpen);
                        // EnBox_WaitOpen: the light child and the chest fanfare start together.
                    }
                }}
            })}.expect("chest phase lease");
            }
            if spawn_light{
                // Code admission cannot run under a lease, so the child Init follows the chest update.
                if let Some(actor)=chest_actor.as_ref(){
                                            need(&mut actor_code,scene_actors::admission::Scene::TreasureLight);
                        let mut entry=actor.entry;entry.id=0x00aa;entry.params=0xffff;
                        treasure_light=scoped_actor!(actor_code,TreasureLight,TREASURE_LIGHT_INIT,
                            oot_treasure_light_call_init(&mut actor_world,entry,cur_room as u8,
                                box_actor::Actor::identity(actor.owner),actor.position_q8,
                                [actor.entry.rot_x,actor.entry.rot_y,actor.entry.rot_z],
                                objects.chest_light.as_ref().expect("native child resources")));
                        if treasure_light.is_some(){unsafe{OOT_TREASURE_LIGHT_STATE[0]=OOT_TREASURE_LIGHT_STATE[0].saturating_add(1);OOT_TREASURE_LIGHT_STATE[3]=1;}}
                }
            }

            if (scene_id.follow_camera() || scene_id.actor_list()) && !modal_backdrop.owns_mode() && !pause_backdrop.owns_mode(){
                // One lease for the end-of-tick attention and reticle phase (was one per call).
                const PHASE:[scene_actors::admission::CallRequest;3]=[
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::CollisionEngine,selector:scene_actors::calls::ENGINE_BACKGROUND_TRANSFORM},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Sword,selector:scene_actors::calls::SWORD_RETICLE_UPDATE},
        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Player,selector:scene_actors::calls::PLAYER_ATTENTION_FRAME}];
                let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                let count=actor_code.leasable(&PHASE,&mut requests);
                unsafe{actor_code.call_leased(&requests[..count],||{
                    // Attention_Update is AFTER category callbacks. Re-stage current
                    // registered geometry for its LOS, with no extra Player update.
                    let transformed=mouth.as_ref().zip(mouth_collision.as_ref()).map(|(tree,source)|
                        scene_actors::calls::oot_collision_engine_call_background_transform(
                            source,&mut background_scratch,&skeleton::rot_y16(0),tree.mouth.pos.map(|n|n*256),1,None)
                            .expect("original Mouth attention geometry"));
                    let mouth_geometry=mouth.as_ref().zip(transformed.as_ref()).map(|(tree,collision)|{
                        let key=tree.owner.expect("Mouth attention lineage");
                        dyna_owners::Geometry{handle:tree.background.expect("Mouth attention registration"),
                            actor:dyna_owners::ActorOwner{profile:0x003e,slot:key.slot,generation:key.generation},collision,origin:[0;3]}
                    });
                    let box_geometry=chest_actor.as_ref().filter(|a|!a.pooled()).zip(objects.chest_collision.as_ref()).map(|(actor,source)|{
                        let registration=actor.collision(&actor_world,&background_owners).expect("Box attention registration");
                        scene_actors::calls::oot_collision_engine_call_background_transform(
                            source,box_geometry_words,&registration.current.rotation(),registration.current.pos,registration.scale[0],None)
                            .expect("original Box attention geometry")
                    });
                    let box_view=chest_actor.as_ref().filter(|a|!a.pooled()).zip(box_geometry.as_ref()).map(|(actor,collision)|{
                        let (handle,owner)=actor.geometry_key(&actor_world,&background_owners).expect("Box attention lineage");
                        dyna_owners::Geometry{handle,actor:owner,collision,origin:[0;3]}
                    });
                    let web_geometry=web_world.as_ref().zip(objects.web_collision.as_ref()).map(|(web,source)|
                        scene_actors::calls::oot_collision_engine_call_background_transform(source,web_geometry_words,
                            &skeleton::rot_y16(web.entry.rot_y),web.state.position.map(|w|w.0),10,
                            Some((web_floor::State::RIM_MASK,web.state.rim_y()))).expect("original web attention geometry"));
                    let web_view=web_world.as_ref().zip(web_geometry.as_ref()).map(|(web,collision)|
                        dyna_owners::Geometry{handle:web.collision,actor:web.identity,collision,origin:[0;3]});
                    let geometry=match(mouth_geometry.as_ref(),box_view.as_ref(),web_view.as_ref()){
                        (Some(view),None,None)|(None,Some(view),None)|(None,None,Some(view))=>core::slice::from_ref(view),
                        (None,None,None)=>&[],_=>{loop{}}
                    };
                    let collision_set=dyna_owners::CollisionSet::new(&background_owners,geometry)
                        .expect("complete native attention geometry");
                    if let Some(col)=col.as_ref(){
                        let (r,t,h)=if !scene_id.follow_camera() {interior_camera(scene_id)} else {cam.view()};
                        let mut sources=attention_frame::Sources::from_controllers(&actor_world,baba_world.as_ref(),deku_babas.as_ref(),skulltulas.as_ref(),skullwalls.as_ref(),mouth.as_ref(),mouth_attention_cache,
                            mido_actor.as_ref(),mido_attention_cache,props_attention_player);
                        sources.eggs=unsafe{(*core::ptr::addr_of!(EGGS)).as_deref()}; sources.boss=gohma.as_deref();
                        scene_actors::calls::oot_player_call_attention_frame((
                            attention_frame::Call::AfterActors{runtime:&mut native_attention,sources,
                                projection:attention_frame::Projection{rotation:r.m,translation:t,plane:h},
                                position:link.pos,shape_yaw:link.shape_yaw,
                                player_focus:link.attention_focus,in_cutscene:mouth.as_ref().map_or(false,|tree|tree.active())
                                    ||matches!(link.action,player::Action::Cutscene|player::Action::Talk),backward:link.attention_backward(),col,dynamic:&collision_set}))
                            .expect("native end-category attention search");
                        let target=native_attention.target.filter(|t|native_attention.player.focus==Some(t.owner)
                            &&actor_world.attention_owner_valid(t.owner));
                        let _cue=scene_actors::calls::oot_sword_call_reticle_update(
                            &mut native_reticle,target,native_attention.player.timer,nf::w3(cam.eye),
                            attention_frame::Projection{rotation:r.m,translation:t,plane:h},reticle_initialize);
                        reticle_initialize=false;

                    }
                })}.expect("attention phase lease");
            }

            let collectible_awards=actor_world.take_collectible_flags();
            let switch_awards=actor_world.take_switch_flags();
            for flag in 0..64u8 {if collectible_awards.test(usize::from(flag)) {
                scene_flags.set_collectible(flag).expect("original collectible flag");
            } if switch_awards.test(usize::from(flag)) {let _=scene_flags.set_switch(flag,true);}}
            if picked != 0 {
                let rupees = collect_hearts(save, picked); save.collect_rupees(rupees);
                let (rupee, heart) = collectible::pickup_sounds(picked);
                if rupee { sfx::play_id(collectible::NA_SE_SY_GET_RUPY); }
                if heart {
                    sfx::play_id(collectible::NA_SE_SY_GET_ITEM);
                    sfx::play_id(collectible::NA_SE_SY_HP_RECOVER);
                }
                telemetry::dprint("ACT rupee\n");
            }

            } // cold startup owns the world until successful scene load

            // Scene exits (Player_HandleExitsAndVoids -> the scene's exit list).
            if exit_transition.is_none() && item_get_phase.is_none() {
                if let Some(entrance) = link_events.exit {
                    telemetry::dprint("EXIT entrance=");
                    telemetry::dprint(font::dec_i32(entrance as i32).as_str());
                    telemetry::dprint("\n");
                    if let Some(route) = scene_runtime::resolve(scene_id, entrance) {
                        unsafe {
                            OOT_LAST_ENTRANCE = entrance as u32;
                            OOT_EXIT_CONTACTS = OOT_EXIT_CONTACTS.saturating_add(1);
                        }
                        // Player_HandleExitsAndVoids: entranceSpeed is the speed Link walks onto the exit with.
                        let mut transition = scene_runtime::Transition::new(route);
                        let stick = link.stick_magnitude();
                        transition.walk = Some(stick);
                        unsafe { scene_change::ENTRANCE_STICK = stick; scene_change::EXIT_YAW = link_events.exit_yaw; }
                        exit_transition = Some(transition);
                    }
                }
            }
            if let Some(mut transition) = exit_transition {
                let loaded = transition.is_loaded();
                let mut scalars = scene_change::Scalars { baba_room_active, cold_start_pending, cur_room, drop_scene, grass_burst_timer, load_failure, modal_actor_construct_pending, modal_objects_retired, modal_scene_admitted, modal_vram_epoch, reticle_initialize, scene_id, submitted_scene_frame, sword_pending_chest, sword_pending_talk };
                scene_change::advance(&mut scene_change::Ctx { actor_code: &mut actor_code, actor_world: &mut actor_world, baba_world: &mut baba_world, background_owners: &mut background_owners, body_hit: &mut body_hit, cam: &mut cam, chest_actor: &mut chest_actor, col: &mut col, deku_babas: &mut deku_babas, door_surprise: &mut door_surprise, door_walk: &mut door_walk, drop_random: &mut drop_random, forest_bundle_mark: &mut forest_bundle_mark, game_over: &mut game_over, gameplay_msg: &mut gameplay_msg, gohma: &mut gohma, held_guard: &mut held_guard, held_sword: &mut held_sword, held_items, interior_bg: &mut interior_bg, interior_mark: &mut interior_mark, keeper_actor: &mut keeper_actor, keeper_skm: &mut keeper_skm, kokiri_col_bytes: &mut kokiri_col_bytes, link: &mut link, meadow_placements: &meadow_placements, mido_actor: &mut mido_actor, mido_path: &mido_path, modal_backdrop: &mut modal_backdrop, mouth: &mut *mouth, mouth_collision: &mut mouth_collision, native_attention: &mut native_attention, native_reticle: &mut native_reticle, navi: &mut navi, objects: &mut objects, pending_overlay: &mut pending_overlay, prm: &mut prm, rooms: &mut rooms, save: &mut *save, scene_flags: &mut scene_flags, shop_shelf: &mut shop_shelf, shop_shelves: &mut shop_shelves, shop_shield: &mut shop_shield, skm: &skm, skulltulas: &mut skulltulas, skullwalls: &mut skullwalls, sword_room_actors: &sword_room_actors, treasure_light: &mut treasure_light, tree_doors: &mut tree_doors, tree_room_slot: &mut tree_room_slot, web_world: &mut web_world, fb: &mut fb, oact: &oact }, &mut scalars, &mut transition, pressed_cross, frame);
                scene_change::Scalars { baba_room_active: baba_room_active, cold_start_pending: cold_start_pending, cur_room: cur_room, drop_scene: drop_scene, grass_burst_timer: grass_burst_timer, load_failure: load_failure, modal_actor_construct_pending: modal_actor_construct_pending, modal_objects_retired: modal_objects_retired, modal_scene_admitted: modal_scene_admitted, modal_vram_epoch: modal_vram_epoch, reticle_initialize: reticle_initialize, scene_id: scene_id, submitted_scene_frame: submitted_scene_frame, sword_pending_chest: sword_pending_chest, sword_pending_talk: sword_pending_talk } = scalars;
                // Success only, including same-scene respawns and retries.
                // Crossing a room inside a scene leaves this phase running.
                if !loaded && transition.is_loaded() { scene_start = frame; }
                exit_transition = if transition.done() { None } else { Some(transition) };
            }

            // EnSa_Init: with INFTABLE_SARIA_GREETED_LINK clear and no Kokiri Emerald, Saria in Kokiri Forest starts her greeting
            // (gKokiriForestSariaGreetingCs); her actor cue 1 moves her, its text opens 0x1001, its stop hands play back.
            let held_black = exit_transition.map_or(false, scene_runtime::Transition::held_at_black); let start = scene_id==scene_runtime::SceneId::Kokiri && cur_room==0 && exit_transition.is_none() && !save.info(0x00).unwrap_or(true)
                && save.inventory.quest_items & (1 << 18) == 0 && actor_world.npc_pose(actors::EN_SA).is_some() || field::due(scene_id, exit_transition.map_or(true, scene_runtime::Transition::is_loaded)); // or the Field's first-arrival pan (field.rs)
            if (start || greeting.is_some()) && !held_black { scoped_actor!(actor_code,Villager,VILLAGER_GREETING,oot_villager_call_greeting(greeting,&mut gameplay_msg,&objects,&mut actor_world,oact.as_ref(),save,&mut cam,&mut link,start)); }
            // The blue warp's arrival (ENTR_KOKIRI_FOREST_0 with CS_INDEX_1): the Deku Tree's ending starts once Kokiri gameplay is live, in the
            // Camera owner as the greeting; at the end, ENTR_KOKIRI_FOREST_11 at black: the scene is the one already loaded with its base
            // layer's actors, so Link is set down at the spawn and its room is requested like a crossing; the camera and Navi start again.
            // A creation-story part (ending::HOPS) starts the same way once its own scene is live.
            let start = scene_id.original_id()==unsafe { ENDING_HOP }.map_or(ending::SCENE_KOKIRI, |h| h.scene) && exit_transition.map_or(true, scene_runtime::Transition::is_loaded) && greeting.is_none() && unsafe { ENDING_PENDING };
            if (start || ending.is_some()) && !held_black {
                if start { unsafe { ENDING_PENDING = false; } }
                ending_listen(&mut actor_code, ending);
                let leave = scoped_actor!(actor_code,Villager,VILLAGER_ENDING,oot_villager_call_ending(ending,&mut gameplay_msg,&objects,&mut cam,&mut link,col.as_ref(),start));
                // The script's music, rumble and the tree's death cry acted in ending_listen; its fills go over the frame (ending_fill).
                // A destination of the story (CutsceneCmd_Destination): the next part's scene load, behind the transition it names.
                if leave && exit_transition.is_none() && unsafe { ENDING_NEXT }.is_some() {
                    exit_transition = unsafe { ENDING_NEXT.take() }.and_then(ending_hop);
                } else if leave && exit_transition.is_none() {
                    // Part9's CS_DEST_KOKIRI_FOREST_FROM_KOKIRI_EMERALD (CutsceneCmd_Destination): ENTR_KOKIRI_FOREST_11 with
                    // TRANS_TYPE_FADE_BLACK, a scene load as any exit; Play_Init builds Kokiri Forest again from its base layer.
                    // The kit, owners and actors are rebuilt as a crossing from another scene builds them (scene_change::RELOAD).
                    unsafe { scene_change::RELOAD = true; } music::set_cut(music::CUT_OFF);
                    exit_transition = scene_runtime::entrance(ending::EXIT_ENTRANCE).map(scene_runtime::Transition::new);
                }
            } if !held_black { farewell_step(&mut actor_code, farewell, &mut gameplay_msg, &objects, &mut link, scene_id, &mut exit_transition); } // Saria's farewell on the bridge (farewell_update); not while a failed load waits at black (its owner is retired)
            if scene_id==scene_runtime::SceneId::KokiriShop && gameplay_msg.is_some() && (item_get_phase.is_some()||keeper_actor.as_ref().map_or(false,|keeper|keeper.conversation.active()))
                && !matches!(item_get_phase,Some(3|4)) {
                let context=scene_actors::shop_play::Context{
                    gameplay_msg:&mut gameplay_msg,keeper_actor:&mut keeper_actor,
                    shop_shelf:&mut shop_shelf,shop_input:&mut shop_input,shop_purchase:&mut shop_purchase,
                    choice_input:&mut choice_input,item_get_flow:&mut item_get_flow,item_get_phase:&mut item_get_phase,
                    item_camera:&mut item_camera,shop_out_of_stock:&mut shop_out_of_stock,
                    shop_closing_ticks:&mut shop_closing_ticks,item_get_started:&mut item_get_started,
                    link:&mut link,save,cam:&mut cam,skm:skm.as_ref(),shop_shield:shop_shield.as_ref(),
                };
                scoped_actor!(actor_code,Shop,SHOP_TICK_DIALOGUE,oot_shop_call_tick_dialogue(context,
                    scene_actors::shop_play::Input{pad:player::Input::from_pad(&state,&prev_pad),
                        edges:dialogue_edges}));
            }else if let Some(dialogue)=gameplay_msg.as_mut().filter(|_|!matches!(item_get_phase,Some(3|4))){
                let advance=bind::message_advance(dialogue_edges);
                let fill=bind::message_fill(dialogue_edges);
                let result=match mido_actor.as_mut().filter(|mido|mido.offered_text.is_some()){
                    Some(mido)=>scoped_actor!(actor_code,Forest,FOREST_UPDATE_MIDO_DIALOGUE,oot_forest_call_update_mido_dialogue(mido,dialogue,advance,fill)),
                    None if link.talk_actor() == Some(field::OWL_HANDLE) => match objects.field_intro.as_mut() {
                        Some(bundle) => scoped_actor!(actor_code,Forest,FOREST_OWL_DIALOGUE,oot_forest_call_owl_dialogue(bundle,dialogue,advance,fill,player::Input::from_pad(&state,&prev_pad).stick_y,&mut choice_input,&mut scene_flags)),
                        None => message::Update::Closed,
                    },
                    None if scene_id.house()=>house_dialogue(&mut actor_code,dialogue,advance,fill,player::Input::from_pad(&state,&prev_pad).stick_y,&mut choice_input,objects.texts), None=>match ending.as_ref().map(ending::Ending::play).or(farewell.as_ref().map(farewell::Farewell::play)) { Some(e) => scoped_actor!(actor_code,Player,PLAYER_ENDING_DIALOGUE,oot_player_call_ending_dialogue(e, dialogue, advance, fill, player::Input::from_pad(&state,&prev_pad).stick_y, &mut choice_input, &objects)), None => dialogue.update(advance,fill) },
                };
                token_freeze.message(dialogue.message.text_id, result==message::Update::Closed); if result==message::Update::Closed{
                    if let Some(mido)=Some(&mut mido_actor).filter(|_|scene_id==scene_runtime::SceneId::Kokiri||scene_id.actor_list()){ // Mido's or a Kokiri's close
                        scoped_actor!(actor_code,Forest,FOREST_CLOSE_TALK,oot_forest_call_close_talk(mido.as_mut(),&mut actor_world,link.talk_actor(),save));
                        if scene_id==scene_runtime::SceneId::Kokiri && save.event_check(0x1C).unwrap_or(false) { *mido = None; }
                    }
                    gameplay_msg=None;
                    if matches!(item_get_phase,Some(2|9)) && item_get_flow.finish().is_ok(){
                        item_get_phase=None;
                        if let Some(camera)=item_camera.take(){cam.resume_after_item(camera.eye,camera.at);}
                        link.speed_xz=0;link.vel_y=0;link.action=player::Action::Idle; actors::chest_motion::turn_after_item(&mut link, skm.as_ref(), [ANIM_GET_ITEM_LONG, ANIM_GET_ITEM_SHORT]);
                        if let Some(model)=skm.as_ref(){link.anim.play_loop(model,ANIM_IDLE);}
                    }else{link.end_talk();}
                }
            } else if let Some((actor, text_id)) = link_events.talk {
                if scene_id == scene_runtime::SceneId::KokiriShop && keeper_actor.is_some() && actor==shopkeeper_actor::TALK_HANDLE {
                    let accepted=keeper_actor.as_mut()
                        .and_then(|keeper|scoped_actor!(actor_code,Shop,SHOP_BEGIN_KEEPER_TALK,
                            oot_shop_call_begin_keeper_talk(keeper,&mut shop_input)));
                    gameplay_msg = accepted.map(message::Dialogue::new);
                    if gameplay_msg.is_none() { link.end_talk(); }
                } else {
                // Message_StartTextbox(textId): look the text up in the table.
                let msg = if actor == field::OWL_HANDLE {
                    objects.field_intro.as_ref().and_then(|f| message::Message::new(f.words[0]))
                } else if let (Some(text),true)=(scrub_out.text,scene_id==scene_runtime::SceneId::DekuTree) { message::Message::new(text) } else if text_id == 0 {
                    gossip_stone_msg.as_ref().copied()
                } else {
                    // The kit's text pack (`text_pack::message`); `None` when the kit has no pack or the pack lacks the id (the talk
                    // ends below). Two closures, as the old table lookup had: run_game's later closures keep their profile numbers.
                    Some(text_id).filter(|id| *id != 0)
                        .and_then(|id| text_pack::message(objects.texts.or(objects.scrub_text), id))
                };
                // Generic dialogue cannot finish EVENT. Only Mido owns the 0x1045 walk-away.
                let talking_mido = mido_actor.as_mut().filter(|mido| actor == mido.placement);
                match msg {
                    Some(m) if m.gameplay_supported() || actor == field::OWL_HANDLE || (talking_mido.is_some() && m.text_id == 0x1045) || scrub_out.text.is_some() || (scene_id.house() && villager::house_choice_next(m.text_id, 0).is_some()) => {
                        if actor == field::OWL_HANDLE {
                            if let Some(f) = objects.field_intro.as_mut() {
                                f.owl.greet(drop_random.zero_one() < 0x400000);
                                let _ = save.set_event_check(field::OWL_EVENT, true);
                                music::play_fanfare(music::Fanfare::Owl);
                            }
                        }
                        if let Some(mido) = talking_mido {
                            scoped_actor!(actor_code, Forest, FOREST_BEGIN_MIDO_TALK, oot_forest_call_begin_mido_talk(mido, text_id));
                        }
                        gameplay_msg = Some(message::Dialogue::new(m)); /* The talk camera frames the talk actor (Player_SetupTalk's focus); kept in the camera, not as the attention focus, which would leave the attention state friendly after the talk. */ cam.talk.owner = actor_world.talk_camera_owner(actor as u8); if actor == navi::TALK_HANDLE { navi.accept_talk(text_id); }
                        telemetry::dprint("ACT talk text=");
                        telemetry::dprint(font::dec_i32(text_id as i32).as_str());
                        telemetry::dprint("\n");
                    }
                    _ => link.end_talk(),
                }
                }
            }
            if let Some(phase) = item_get_phase {
                if phase==10 {
                    if held_sword.ready_for_item_get() {
                        if let Some(model)=skm.as_ref() {
                            link.action=player::Action::Idle;
                            link.anim.play_once_speed(model,ANIM_GET_ITEM_SHORT,ITEM_GET_PLAYER_SPEED);
                            item_camera=Some(chest_camera::ChestCamera::actor_presentation(cam.eye,cam.at));
                            item_get_phase=Some(8);item_get_started=true;
                        }
                    } else if let Some(bank)=objects.sword_bank.as_ref(){held_sword.begin_putaway(bank);}
                }
                if phase==8 && !item_get_started {
                    let completed=link.anim.frame==link.anim.end_frame;
                    link.anim.update();
                    if completed {
                        if let Some(text)=message::Message::new(objects.pickup_text(item_get_flow.original_get_id().unwrap_or(0))) {
                            if item_get_flow.award(save,None).is_ok() { announce_item(&item_get_flow);
                                gameplay_msg=Some(message::Dialogue::new(text));item_get_phase=Some(9);
                            }
                        }
                    }
                }
                if scene_id==scene_runtime::SceneId::KokiriShop && matches!(phase,3|4){
                    scoped_actor!(actor_code,Shop,SHOP_TICK_PRESENTATION,oot_shop_call_tick_presentation(scene_actors::shop_play::Context{
                    gameplay_msg:&mut gameplay_msg,keeper_actor:&mut keeper_actor,
                    shop_shelf:&mut shop_shelf,shop_input:&mut shop_input,shop_purchase:&mut shop_purchase,
                    choice_input:&mut choice_input,item_get_flow:&mut item_get_flow,item_get_phase:&mut item_get_phase,
                    item_camera:&mut item_camera,shop_out_of_stock:&mut shop_out_of_stock,
                    shop_closing_ticks:&mut shop_closing_ticks,item_get_started:&mut item_get_started,
                    link:&mut link,save,cam:&mut cam,skm:skm.as_ref(),shop_shield:shop_shield.as_ref(),
                },phase));
                }
                // Native LinkAnimation_Once completes only when already at end.
                // Preserve the final displayed frame before changing phase.
                let completed = phase < 2 && !item_get_started && link.anim.frame == link.anim.end_frame;
                if phase < 2 && !item_get_started { link.anim.update(); chest_get_tick(&mut actor_code, &mut link, phase, item_camera.as_ref()); }
                if phase == 0 {
                    if let (Some(motion), Some(s)) = (chest_motion.as_ref(), skm.as_ref()) {
                        if let Some(frame) = s.frame(ANIM_CHEST_OPEN as usize, (link.anim.frame.max(0) >> 12) as usize) {
                            motion.apply(&mut link, [i32::from(frame[0]), i32::from(frame[1]), i32::from(frame[2])]);
                            if completed { motion.finish(&mut link, frame[4]); }
                        }
                    }
                }
                if completed {
                    if phase == 0 {
                        chest_motion = None; if let Some(c) = chest_actor.as_ref() { if chest_site::kind(c.entry.params) != Some(chest_site::Kind::Small) { actors::chest_motion::push_out_of_chest(&mut link, c.position_q8, c.entry.rot_y); } } // a small chest's half-size front stops short of him
                        if let Some(camera) = item_camera.as_mut() { camera.begin_presentation(); } else { item_camera = Some(chest_camera::ChestCamera::actor_presentation(cam.eye, cam.at)); } // the small chest: CAM_ITEM_TYPE_9 from the main camera (Player_Action_8084E6D4)
                        if let Some(s) = skm.as_ref() {
                            link.set_bank_pose(false); link.anim.play_once_speed(s, chest_get_anim(&item_get_flow), ITEM_GET_PLAYER_SPEED);
                        }
                        item_get_phase = Some(1);
                    } else {
                        let text = reward_text(&objects,
                            item_get_flow.text_id().unwrap_or(0));
                        if let Some(text) = text {
                            if item_get_flow.award(save, chest_site::dungeon_of(scene_id)).is_ok() { announce_item(&item_get_flow);
                                sword_awards = sword_awards.saturating_add(u32::from(item_get_flow.original_get_id() == Some(0x27)));
                                gameplay_msg = Some(message::Dialogue::new(text));
                                item_get_phase = Some(2);
                            }
                        }
                    }
                }

                if !item_get_started {
                    if let Some(camera) = item_camera.as_mut() { scoped_actor!(actor_code,Camera,CAMERA_CHEST_UPDATE,oot_camera_call_chest_update(camera,link.pos,col.as_ref(),&cam,&talk_camera::Occlusion {pool: &actor_world, room: cur_room as u8, mido: mido_actor.as_ref().map(|m| &m.pos)})); }
                }
            }
            if !modal_backdrop.owns_mode() && !pause_backdrop.owns_mode()
                && scene_id==scene_runtime::SceneId::KokiriShop {
                scoped_actor!(actor_code,Shop,SHOP_TICK_SHELF_ROTATION,oot_shop_call_tick_shelf_rotation(
                    shop_shelf.as_ref(),&mut shop_shield_rotation));
            }

            let message_state = gameplay_msg.as_ref().or(mouth_dialogue(mouth)).map_or([0; 8], |dialogue| {
                let terminal = match dialogue.message.terminal {
                    message::Terminal::End => 2,
                    message::Terminal::Next => 4,
                    message::Terminal::Linked => 7,
                    message::Terminal::Event => 11,
                    message::Terminal::Persistent => 10,
                    message::Terminal::Delayed(_) => 12,
                    message::Terminal::Choice { .. } => 16,
                };
                [1, dialogue.message.text_id as u32, dialogue.message.page_index as u32,
                    dialogue.revealed() as u32, dialogue.message.total_chars() as u32,
                    dialogue.awaiting_input() as u32, dialogue.age, terminal]
            });
            unsafe {
                OOT_KEEPER_STATE = keeper_actor.as_ref().map_or([0; 8], |keeper| [
                    1, keeper.placement as i32, keeper.conversation.state as i32,
                    keeper.pos[0], keeper.pos[1], keeper.pos[2], keeper.eye as i32,
                    gameplay_msg.as_ref().and_then(|dialogue| dialogue.choice_index()).map_or(-1, i32::from),
                ]);
            }
            unsafe {
                core::ptr::write_volatile(core::ptr::addr_of_mut!(OOT_MESSAGE_STATE), message_state);
            }

            #[cfg(feature = "scenecheck")]
            unsafe { OOT_KOKIRI_GRASS_ACTIVE = actor_world.active_grass_count(); }

            // Emulator-only trace of the player + camera state (--guest-debug-log).
            #[cfg(feature = "emulator-telemetry")]
            if frame % 10 == 0 {
                let lp = link.pos_units();
                telemetry::dprint("LNK f=");
                telemetry::dprint(font::dec_i32(frame as i32).as_str());
                telemetry::dprint(" p=");
                telemetry::dprint(font::dec_i32(lp[0]).as_str());
                telemetry::dprint(",");
                telemetry::dprint(font::dec_i32(lp[1]).as_str());
                telemetry::dprint(",");
                telemetry::dprint(font::dec_i32(lp[2]).as_str());
                telemetry::dprint(" yaw=");
                telemetry::dprint(font::dec_i32(link.shape_yaw as i32).as_str());
                telemetry::dprint(" spd=");
                telemetry::dprint(font::dec_i32(link.speed_xz).as_str());
                telemetry::dprint(" act=");
                telemetry::dprint(font::dec_i32(link.action as i32).as_str());
                telemetry::dprint(" gnd=");
                telemetry::dprint(font::dec_i32(link.on_ground as i32).as_str());
                telemetry::dprint(" wall=");
                telemetry::dprint(font::dec_i32(link.touching_wall as i32).as_str());
                telemetry::dprint(" eye=");
                telemetry::dprint(font::dec_i32(cam.eye[0] >> 8).as_str());
                telemetry::dprint(",");
                telemetry::dprint(font::dec_i32(cam.eye[1] >> 8).as_str());
                telemetry::dprint(",");
                telemetry::dprint(font::dec_i32(cam.eye[2] >> 8).as_str());
                telemetry::dprint(" dist=");
                telemetry::dprint(font::dec_i32(cam.dist >> 12).as_str());
                let (pitch, adj) = cam.debug_pitches();
                telemetry::dprint(" pitch=");
                telemetry::dprint(font::dec_i32(pitch as i32).as_str());
                telemetry::dprint(" sadj=");
                telemetry::dprint(font::dec_i32(adj as i32).as_str());
                telemetry::dprint("\n");
            }

            // A house has no first person view: C-up changes its viewpoint instead (Play_Update, outside Player_InCsMode).
            if scene_id.house() {
                let free = !game_over.owns_input() && !pause.owns_input() && gameplay_msg.is_none() && item_get_phase.is_none() && exit_transition.is_none();
                house_view::tick(scene_id.bgcam(), &link, free && state.buttons.is_held(bind::C_UP) && !prev_buttons.is_held(bind::C_UP), &mut cam.input_dir_yaw);
            }
            // Camera_Normal1 follow camera (Z = L1 swings it behind Link); it runs
            // after the player like Camera_Update does.
            let z_held = state.buttons.is_held(button::L1);
            if !modal_backdrop.owns_mode() && !pause_backdrop.owns_mode() && scene_id.follow_camera() && !cam.owl && (item_get_phase.is_none() || item_camera.is_none())
                // CAM_SET_SCENE_TRANSITION (z_player.c Player_HandleExitsAndVoids): the camera holds while Link walks out of a scene.
                && !exit_transition.map_or(false, |t| t.walk.is_some() && !t.loaded) {
                let position=nf::w3(link.pos);
                let target=native_attention.target.filter(|target|native_attention.player.focus==Some(target.owner)
                    &&target.active&&!body_hit.player_dead_flag()&&actor_world.attention_owner_valid(target.owner)); /* While Link talks, the talk actor's focus position (the attention target only stands when Z holds it). */ let target=match (target,cam.talk.owner) { (Some(target),_)=>Some(target), (None,Some(owner)) if link.is_talking() => match actor_world.actor_focus(owner) { Some(focus)=>Some(attention::Snapshot{owner,focus,..attention::Snapshot::EMPTY}), None=>None }, _=>None };
                if let (Some(target),Some(static_col))=(target,col.as_ref()) {
                    use scene_actors::calls::{ENGINE_BACKGROUND_TRANSFORM,ENGINE_CAMERA_QUERY,
                        CAMERA_FRIENDLY_BEGIN,CAMERA_FRIENDLY_FINISH,CAMERA_BATTLE_BEGIN,CAMERA_BATTLE_FINISH,
                        oot_collision_engine_call_background_transform,oot_collision_engine_call_camera_query,
                        oot_camera_call_friendly_begin,oot_camera_call_friendly_finish,
                        oot_camera_call_battle_begin,oot_camera_call_battle_finish};
                    let friendly=native_attention.player.friendly||link.is_talking();
                    let requests=[
                        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::CollisionEngine,selector:ENGINE_BACKGROUND_TRANSFORM},
                        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::CollisionEngine,selector:ENGINE_CAMERA_QUERY},
                        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Camera,selector:if friendly{CAMERA_FRIENDLY_BEGIN}else{CAMERA_BATTLE_BEGIN}},
                        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Camera,selector:if friendly{CAMERA_FRIENDLY_FINISH}else{CAMERA_BATTLE_FINISH}},
                    ];
                    // Admit the real synchronous phase once. The driver remains
                    // resident; Camera and Engine never call one another.
                    unsafe{actor_code.call_mixed(&requests,||{
                let transformed=mouth.as_ref().zip(mouth_collision.as_ref()).map(|(tree,source)|
                    oot_collision_engine_call_background_transform(
                        source,&mut background_scratch,&skeleton::rot_y16(0),tree.mouth.pos.map(|n|n*256),1,None)
                        .expect("original Mouth camera geometry"));
                let mouth_geometry=mouth.as_ref().zip(transformed.as_ref()).map(|(tree,collision)|{
                    let key=tree.owner.expect("Mouth camera lineage");
                    dyna_owners::Geometry{handle:tree.background.expect("Mouth camera registration"),
                        actor:dyna_owners::ActorOwner{profile:0x003e,slot:key.slot,generation:key.generation},collision,origin:[0;3]}
                });
                let box_geometry=chest_actor.as_ref().filter(|a|!a.pooled()).zip(objects.chest_collision.as_ref()).map(|(actor,source)|{
                    let registration=actor.collision(&actor_world,&background_owners).expect("Box camera registration");
                    oot_collision_engine_call_background_transform(
                        source,box_geometry_words,&registration.current.rotation(),registration.current.pos,registration.scale[0],None)
                        .expect("original Box camera geometry")
                });
                let box_view=chest_actor.as_ref().filter(|a|!a.pooled()).zip(box_geometry.as_ref()).map(|(actor,collision)|{
                    let (handle,owner)=actor.geometry_key(&actor_world,&background_owners).expect("Box camera lineage");
                    dyna_owners::Geometry{handle,actor:owner,collision,origin:[0;3]}
                });
                let web_geometry=web_world.as_ref().zip(objects.web_collision.as_ref()).map(|(web,source)|
                    oot_collision_engine_call_background_transform(source,web_geometry_words,
                        &skeleton::rot_y16(web.entry.rot_y),web.state.position.map(|w|w.0),10,
                        Some((web_floor::State::RIM_MASK,web.state.rim_y()))).expect("original web camera geometry"));
                let web_view=web_world.as_ref().zip(web_geometry.as_ref()).map(|(web,collision)|
                    dyna_owners::Geometry{handle:web.collision,actor:web.identity,collision,origin:[0;3]});
                let geometry=match(mouth_geometry.as_ref(),box_view.as_ref(),web_view.as_ref()){
                    (Some(view),None,None)|(None,Some(view),None)|(None,None,Some(view))=>core::slice::from_ref(view),
                    (None,None,None)=>&[],_=>{loop{}}
                };
                let collision_set=dyna_owners::CollisionSet::new(&background_owners,geometry)
                    .expect("complete native camera geometry");
                    let floor_key=link.background_floor.map(|hit|(Some((hit.handle,hit.actor)),hit.poly))
                        .or_else(||link.floor_poly.map(|poly|(None,poly)));
                    let floor=match oot_collision_engine_call_camera_query(static_col,&collision_set,
                            scene_actors::collision_engine::CameraQuery::Floor(floor_key)) {
                        scene_actors::collision_engine::CameraResult::Floor(result)=>result,
                        scene_actors::collision_engine::CameraResult::Eye(_)=>unreachable!("typed floor operation"),
                    };
                    let reload=focused_mode!=Some(friendly);
                    let difference=[position[0]-previous_camera_player[0],position[2]-previous_camera_player[2]];
                    let speed=(difference[0]*difference[0]+difference[1]*difference[1]).sqrt();
                    let input=scene_actors::camera_profile::FocusInput {
                        player:focus_camera::PlayerFrame{position,shape_yaw:link.shape_yaw,height:nf::W::units(player::HEIGHT),
                            ground_y:nf::W::units(link.floor_y),gravity:link.gravity_units(),climbing_or_hanging:link.camera_climbing_or_hanging(),
                            // The cooked normal is 1.0 == 32767; the camera keeps Q12.
                            floor_normal:floor.map_or([nf::S::ZERO;3],|plane|plane.normal.map(|n|nf::S(wdiv::div_nearest(psx_math::Wide::mul(n,4096),32767))))},
                        target:Some((target.owner,nf::w3(target.focus))),previous_player_y:previous_camera_player[1],
                        // speed / (5.5 * 1.5), at most 1.0
                        speed_ratio:(speed/nf::W::ratio(33,4)).min(nf::S::ONE),active:true,reload,talking:link.is_talking(),room:cur_room as u8,mido:match mido_actor.as_ref() { Some(mido)=>Some(mido.pos), None=>None },
                    };
                    if friendly {
                        let request=oot_camera_call_friendly_begin(&mut friendly_camera,&mut focused_camera,&mut cam,&input,Some(static_col),&actor_world)
                            .expect("native friendly camera input");
                        let resolved=if let Some(request)=request {
                            match oot_collision_engine_call_camera_query(static_col,&collision_set,
                                    scene_actors::collision_engine::CameraQuery::Eye(camera_collision::EyeQuery {
                                        from:request.at,desired:request.desired,extended:request.extended,
                                        reverse_normal:request.reverse_normal,alternate:false,player_floor:floor_key})) {
                                scene_actors::collision_engine::CameraResult::Eye(result)=>result,
                                scene_actors::collision_engine::CameraResult::Floor(_)=>unreachable!("typed eye operation"),
                            }
                        }else{None};
                        oot_camera_call_friendly_finish(&mut friendly_camera,&mut focused_camera,&mut cam,
                                request,resolved,!link.on_ground,input.player).expect("native friendly camera collision");
                    }else{
                        let output=oot_camera_call_battle_begin(&mut battle_camera,&mut focused_camera,&mut cam,&input,held_sword.charging_spin,
                                scene_id.battle_skybox_disabled())
                            .expect("native battle camera input");
                        let request=match output {focus_camera::BattleOutput::Reload=>None,
                            focus_camera::BattleOutput::Frame{eye,..}=>eye};
                        let resolved=if let Some(request)=request {
                            match oot_collision_engine_call_camera_query(static_col,&collision_set,
                                    scene_actors::collision_engine::CameraQuery::Eye(camera_collision::EyeQuery {
                                        from:request.at,desired:request.desired,extended:request.extended,
                                        reverse_normal:request.reverse_normal,
                                        alternate:matches!(request.kind,focus_camera::CollisionKind::Alternate),player_floor:floor_key})) {
                                scene_actors::collision_engine::CameraResult::Eye(result)=>result,
                                scene_actors::collision_engine::CameraResult::Floor(_)=>unreachable!("typed eye operation"),
                            }
                        }else{None};
                        oot_camera_call_battle_finish(&mut battle_camera,&mut focused_camera,&mut cam,
                                output,resolved,held_sword.collider_active,save.health,input.player)
                            .expect("native battle camera collision");
                        // Battle1 target changes set animState=0 and return;
                        // reload the same numeric Camera next tick, not forever
                        // re-enter with the old target identity.
                        if matches!(output,focus_camera::BattleOutput::Reload) {
                            focused_mode=None;
                        }else{focused_mode=Some(friendly);}
                    }
                    if friendly {focused_mode=Some(true);}
                    })}.expect("native focused camera phase admission");
                }else{
                    focused_camera=None;focused_mode=None;
                    /* A script's sub-camera owns the view (the blue warp's OnePointCutscene too, gohma_world::warp_camera); the main camera waits (CAM_STAT_WAIT, z_demo.c) and resumes as it was. */ if greeting.is_none() && ending.is_none() && farewell.is_none() && !gohma.as_deref().is_some_and(|g| g.cs>=5) { cam.health = save.health; cam.charging = held_sword.charging_spin; // PLAYER_STATE1_18 (CAM_MODE_JUMP): an auto-jump until it lands, a hop or a jump slash in the air.
                    cam.orbit = if padtap::direct() && state.mode.has_sticks() {
                        [state.sticks.right_x, state.sticks.right_y]
                    } else { [128; 2] };
                    cam.jumping = !link.on_ground && (link.jumped || link.action == player::Action::Hop || held_sword.phase == sword::Phase::JumpAir);
                    // Player_ClearZTargeting latches free fall above a 100-unit drop.
                    cam.free_fall = !link.on_ground && !cam.jumping && link.action == player::Action::Fall
                        && (cam.free_fall || link.pos_units()[1] - link.floor_y >= 100);
                    if link.action != player::Action::Fall { link.jumped = false; }
                    #[cfg(feature = "climbcam")] { cam.ledge_hang = link.is_ledge_hang_state(); cam.waist = link.waist; } unsafe{
                    // The Door owner with the camera's where there are doors: its image starts the one-point shots (`Op::Shot`).
                    let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
                    let count=actor_code.leasable(&[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Camera,selector:scene_actors::calls::CAMERA_NORMAL},
                        scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Door,selector:scene_actors::calls::DOOR_RUN}],&mut requests);
                    actor_code.call_leased(&requests[..count],||scene_actors::calls::oot_camera_call_normal(&mut cam,link.pos_units(),link.shape_yaw,link.floor(),z_held,col.as_ref(),link.camera_setting_request() | if cfg!(feature = "climbcam") && link.is_climb_action() { 0x8000 } else { 0 } | if unsafe { scene_change::ARRIVAL.0 } != 0 { followcam::REQUEST_ARRIVAL_WALK } else { 0 },&mut item_camera,if body_hit.player_dead_flag() {2} else if held_items.aim.active {held_items.aim.button+3} else {u8::from(link.talk_actor()==Some(navi::TALK_HANDLE))},link.pos,&talk_camera::Occlusion {pool: &actor_world, room: cur_room as u8, mido: mido_actor.as_ref().map(|m| &m.pos)}))}.expect("camera phase lease"); apply_crawl_snap(&mut cam, &mut link); }
                }
                previous_camera_player=position; if held_items.aim.first_person() { cam.eye=held_items.eye; cam.at=held_items.at; }
            }
            // Player_UpdateCamAndSeqModes: what he asks the camera for this frame, for the sound the camera makes of it. A fixed camera has no
            // Z_PARALLEL row; a script's camera and the first person view ask for none.
            {
                let scripted = matches!(link.action, player::Action::Cutscene) || item_get_phase.is_some() || held_items.aim.first_person()
                    || greeting.is_some() || ending.is_some() || farewell.is_some() || exit_transition.is_some();
                let calm = chest_site::dungeon_of(scene_id).is_none();
                let (mode, heard) = if scripted { (0, false) }
                    else if link.is_push_action() { (1, calm) }
                    else if link.is_talking() { (2, calm) }
                    else if native_attention.player.focus.is_some() { (1, native_attention.player.friendly) }
                    else if held_sword.charging_spin { (1, false) }
                    else { (u8::from(state.buttons.is_held(button::L1) && scene_id.follow_camera()), calm) };
                sfx::camera_mode(mode, heard);
            }
            if save.update_rupees() { sfx::play_id(sfx::NA_SE_SY_RUPY_COUNT); }
            // Pause and game over already skip this simulation update.
            // Suppress the cue during cutscenes, item handovers and transitions.
            if save.alarm_beat(frame) && exit_transition.is_none() && item_get_phase.is_none()
                && !matches!(link.action, player::Action::Cutscene)
                && greeting.is_none() && ending.is_none() && farewell.is_none()
                && !mouth.as_ref().is_some_and(|tree| tree.active())
                && !gohma.as_deref().is_some_and(|g| g.cs >= 5)
                && !unsafe { scene_change::CUTSCENE_LAYER }
            {
                sfx::play_id(0x481B);
            }
            unsafe {
                OOT_PLAYER_POS = link.pos_units(); #[cfg(feature = "scenecheck")] { OOT_PLAYER_ANIM = [u32::from(link.anim.anim) | (link.action as u32) << 8 | ((link.anim.frame >> 12) as u32) << 16, link.anim.play_speed as u32]; } #[cfg(feature = "gatelock")] { OOT_COLLECT_FLAGS = scene_flags.collect_words(); }
                OOT_PLAYER_HEALTH = [i32::from(save.health), i32::from(item_get_phase.is_some()), i32::from(link.action as u8),
                    native_attention.player.focus.map_or(0, |key| i32::from(key.slot) + 1),
                    i32::from(save.inventory.ammo[0]), i32::from(save.inventory.ammo[1]), i32::from(save.rupees())];
                OOT_MIDO_STATE = mido_actor.as_ref().map_or([0; 8], |mido| [
                    1, mido.placement as i32, mido.action as i32,
                    mido.pos[0] / 256, mido.pos[1] / 256, mido.pos[2] / 256,
                    mido.offered_text.unwrap_or(0) as i32, mido.message_entry as i32,
                ]);
                OOT_MIDO_FLAGS = [save.event_check(2).unwrap_or(false) as u32,
                    save.info(0x0C).unwrap_or(false) as u32, save.event_check(4).unwrap_or(false) as u32];
                OOT_SWORD_STATE = [held_sword.phase as u32, held_sword.in_hand as u32,
                    held_sword.animation.frame as u32, held_sword.collider_active as u32];
                #[cfg(all(feature="moving-guard",feature="routecheck"))]
                { OOT_UPPER_GUARD = held_guard.upper_probe(); }
                #[cfg(feature="routecheck")]
                {
                    // Targeting updates before rendering. Keep the previous completed draw
                    // attached to its room until the next draw actually returns.
                    lift::OOT_LIFT.probe[1] = (lift::OOT_LIFT.probe[1] & !1) | u8::from(native_attention.player.friendly);
                }
                { let [a,b,c]=held_sword.probe(); OOT_SWORD_MOVE = [a, b, c, (body_hit.invincibility as u16 as u32) | (link.action as u32) << 16,
                    link.speed_xz as u32, (link.yaw as u16 as u32) | (link.shape_yaw as u16 as u32) << 16]; }
                #[cfg(feature="scenecheck")]
                for tag in 0..=held_items::SEEDS as u8 {
                    if held_items.hits.attack_result(tag).is_some_and(|owner| owner.profile == karebaba::ACTOR_ID) {
                        OOT_KAREBABA_CONTACTS |= 1 << tag;
                    }
                }
                OOT_BABA_STATE = baba_world.as_ref().map_or([0; 9], |world| {
                    let actor=world.actors[0].as_ref();
                    let pos=actor.map_or([0;3],|actor|actor.state.pos.map(nf::W::trunc));
                    [world.cuts as i32,actor.map_or(-1,|actor|actor.state.stage as i32),
                        pos[0],pos[1],pos[2],actor.map_or(0,|actor|actor.item_parent as i32),
                        save.inventory.ammo[0] as i32,save.inventory.items[0] as i32,
                        item_get_phase.map_or(0,|p|p as i32+1)]
                });
                OOT_SHOP_STATE = [u32::from(save.rupees()), shop_purchase.phase as u32,
                    u32::from(save.inventory.owned_equipment), u32::from(save.equipment.current)];
                OOT_CRAWL_STATE = link.crawl_state();
                OOT_WEB_STATE = web_world.as_ref().map_or([0,web_disabled,4,0,0],|web|
                    [1,web_disabled,web.state.action as i32,i32::from(web.state.timer),web.state.position[1].0]);
                #[cfg(feature = "emulator-telemetry")]
                { OOT_LEDGE_STATE = link.ledge_telemetry(u32::from(objects.ledge_bank.is_some())
                    | u32::from(objects.hurt_bank.is_some()) << 1); }
                #[cfg(feature = "gatelock")] { OOT_KIT_STATE = objects.gate_words() ; } OOT_CHEST_STATE = [cur_room as u32,
                    chest_actor.as_ref().map_or(0, |p| match p.state.state() {
                        actors::chest::State::Closed => 1,
                        actors::chest::State::Opening => 2,
                        actors::chest::State::Open => 3,
                    }), chest_flag(chest_actor.as_ref(), &scene_flags) as u32,
                    item_get_phase.map_or(0, |p| u32::from(p) + 1),
                    u32::from(save.inventory.owned_equipment),
                    u32::from(save.equipment.current), sword_awards, u32::from(save.inventory.items[6]) | u32::from(save.inventory.ammo[6] as u8) << 8 | u32::from(save.inventory.dungeon_items[0]) << 16]; #[cfg(feature = "chestdiag")] { OOT_CHEST_DIAG = [item_get_phase.map_or(0, |p| i32::from(p) + 1), link.pos[0], link.pos[1], link.pos[2], i32::from(link.shape_yaw as u16), link.anim.frame, item_camera.as_ref().map_or(cam.eye[0], |c| c.eye[0]), item_camera.as_ref().map_or(cam.eye[1], |c| c.eye[1]), item_camera.as_ref().map_or(cam.eye[2], |c| c.eye[2]), item_camera.as_ref().map_or(cam.at[0], |c| c.at[0]), item_camera.as_ref().map_or(cam.at[1], |c| c.at[1]), item_camera.as_ref().map_or(cam.at[2], |c| c.at[2]), chest_actor.as_ref().map_or(-1, |c| c.clock.animation.frame), chest_actor.as_ref().map_or(-1, |c| c.clock.lid_factor.0), i32::from(LINK_POSE.rot[0].m[0][0]), i32::from(LINK_POSE.rot[0].m[0][2]), i32::from(LINK_POSE.rot[0].m[2][0]), i32::from(LINK_POSE.rot[0].m[2][2]), LINK_POSE.pos[0][0], LINK_POSE.pos[0][1], LINK_POSE.pos[0][2], LINK_POSE.pos[15][0], LINK_POSE.pos[15][1], LINK_POSE.pos[15][2], link.anim.anim as i32, i32::from(objects.sword_get.is_some()), i32::from(link.focus_state().active) | i32::from(link.focus_state().head_active) << 1]; }
                #[cfg(any(feature = "gatelock", feature = "routecheck"))] { OOT_TALK_CAMERA = [talk_camera::mode_word(&cam.talk, &cam.interface), cam.eye[0], cam.eye[1], cam.eye[2], cam.at[0], cam.at[1], cam.at[2], cam.fov]; } OOT_CAMERA_YAW = cam.input_dir_yaw as i32;
            }
            // (as above: the next tick's update moves this tick's buttons to the tracker's previous state)

            #[cfg(feature = "ticktest")]
            tick_lab::record(&link, &held_items, navi.pos_units(), cam.eye, native_attention.player.focus.map_or(0, |key| i32::from(key.slot) + 1));
            // The original draws after every update, and the next update reads what the draw leaves: Link's hands, feet, head and waist, the
            // place of what he carries, the view the actors are culled against. A tick no picture follows leaves them here.
            #[cfg(not(feature = "noactors"))]
            // Not over a failed load (as the draw below): the owners these call are retired.
            if tick + 1 < sim_ticks && !cfg_old() && (!modal_backdrop.owns_mode() || modal_scene_admitted) {
                if let Some(s) = skm.as_ref() { unsafe {
                    pose_link(&mut actor_code, s, &LinkState { link: &link, objects: &objects, body_hit: &body_hit, held_guard: &held_guard, held_sword: &held_sword,
                        cam: &cam, ending: ending.as_ref(), farewell: farewell.as_ref(), gohma: gohma.as_deref(), scene_id, item_get_phase, door_surprise });
                    lift::hold(&link, &LINK_POSE);
                    if !crawl_hidden(&link, &cam) && !held_items.aim.first_person() {
                        leave_body(&mut actor_code, &mut link);
                    }
                } }
                actor_projection = if scene_id.follow_camera() { play_view(&mut actor_code, mouth.as_ref(), greeting.as_ref().or(ending.as_ref().map(|e|&e.play)).or(farewell.as_ref().map(farewell::Farewell::play)), item_camera.as_ref(), &link, &cam) } else { interior_camera(scene_id) };
            }
        }
        #[cfg(feature = "simprof")]
        telemetry::stage_end(telemetry::stage::UPDATE);
        #[cfg(feature = "gatetrace")]
        frametime::phase::set(frametime::phase::PRESENT);
        #[cfg(feature = "consolediag")]
        {
            diag::mark(diag::site::GAME_PRESENT);
            diag::tick(frame, unsafe { OOT_SCENE_ID });
        }

        if pause_backdrop.owns_mode() {
            // A pause frame: the box of pages over the snapshot from `pause_ui::Ui::open`.
            pending_overlay=None;room::flush_wait();
            let pause_gpu_before=gpu::recovery_stats();
            scoped_actor!(actor_code,Pause,PAUSE_DRAW,oot_pause_call_draw(&mut pause_ui,&pause,save,pause::Age::Child,&fb,skm.as_ref(),eyes,scene_id));
            gpu_draw_sync();
            // A GPU recovery mid-frame keeps the last presented pause frame on screen.
            // The pause draws the brightness setting itself (`pause_ui::Ui::present_brightness`), over the whole frame.
            if gpu::recovery_stats()==pause_gpu_before {fb.swap(); crate::hud::note_draw_target(&fb);telemetry::visual_frame();}
            sim_ticks=frametime::wait_pause_tick();continue;
        }
        if modal_backdrop.owns_mode() && !modal_scene_admitted {
            pending_overlay=None;room::flush_wait();
            let before=gpu::recovery_stats();
            let displayed=if modal_backdrop.ready() {modal_backdrop.restore(&fb)}
                else if game_over.phase==game_over::Phase::Respawning&&game_over.fade==255 || exit_transition.map_or(false,scene_runtime::Transition::held_at_black) {
                    // Native Continue has already completed its own black fade.
                    // The House read has no cached backdrop. Use black behind its error as for a failed target upload.
                    fb.clear(0,0,0);gpu_draw_sync();gpu::recovery_stats()==before
                }else{false};
            if displayed {
                if actor_code.contains(scene_actors::admission::Scene::Mode){
                    scoped_actor!(actor_code,Mode,MODE_DRAW_GAME_OVER,oot_mode_call_draw_game_over(&mut game_over_ui,&game_over));
                }
                if game_over.fade!=0 {draw_scene_fade(scene_runtime::Fade::Black,game_over.fade);}
                // Native error/retry remains visible ABOVE the transition fade.
                if let Some(error)=load_failure {
                    font::draw_text(56,100,"SCENE LOAD FAILED",(255,96,96));
                    font::draw_text(72,120,"ERROR",(255,255,255));
                    font::draw_text(134,120,font::dec_i32(error.code()as i32).as_str(),(255,255,255));
                    if !matches!(error,loader::LoadError::Stop) {
                        font::draw_text(72,140,"X: RETRY",(255,255,255));
                    }
                }
                gpu_draw_sync();
                if gpu::recovery_stats()==before {brightness::swap(&mut fb);}
                else {#[cfg(oot_chunkfault)] unsafe{loader::OOT_TEST_STOP_SITE=7;} modal_backdrop.cached_pixels_lost();load_failure=Some(loader::LoadError::Stop);}
            }else{#[cfg(oot_chunkfault)] unsafe{loader::OOT_TEST_STOP_SITE=8;} modal_backdrop.cached_pixels_lost();load_failure=Some(loader::LoadError::Stop);}
            // Recovery/copy failure freezes the last displayed frame and keeps
            // input/loading ownership; no retired renderer can be called.
            sim_ticks=frametime::wait_pause_tick();continue;
        }

        // Link's pose only needs this tick's animation cursor and yaw, not the
        // arenas the GPU is still reading, so compute it before waiting on the
        // previous frame's OT walk (the wait below is idle CPU otherwise).
        #[cfg(not(feature = "noactors"))]
        if let Some(ref s) = skm {
            unsafe {
                pose_link(&mut actor_code, s, &LinkState { link: &link, objects: &objects, body_hit: &body_hit, held_guard: &held_guard, held_sword: &held_sword,
                    cam: &cam, ending: ending.as_ref(), farewell: farewell.as_ref(), gohma: gohma.as_deref(), scene_id, item_get_phase, door_surprise });
            }
        }

        // Present the previous frame: its OT walk ran on the GPU while this
        // tick's input, player, collision and camera ran on the CPU. Its 2D
        // overlays (captured when it was built) go on top first, then the
        // flip. Done before this frame loads its view into the GTE, since the
        // grass burst projects through the GTE.
        if let Some(o) = pending_overlay.take() {
            #[cfg(feature = "consolediag")]
            diag::mark(diag::site::GAME_FLUSH_WAIT);
            room::flush_wait();
            #[cfg(feature = "consolediag")]
            diag::mark(diag::site::GAME_PRESENT);
            if !game_over.pauses_world(){attention_arrow::present(&o.arrow);scoped_actor!(actor_code,Hud,HUD_DRAW,oot_hud_call_draw(&o));}
            // Match the button row's visibility during scene changes and scripted shots.
            if o.fade.is_none() && !o.interface.hidden && !game_over.owns_input() && o.item_get_phase.is_none() && !scene_actors::ocarina::stop_hud() {
                pause_ui.draw_equipped_sword(save);
            }
            /* The pause drew here when it held Mode; this keeps the closure numbering pgo/oot.prof binds by index. */ let _=||();
            if actor_code.contains(scene_actors::admission::Scene::Mode){
                    scoped_actor!(actor_code,Mode,MODE_DRAW_GAME_OVER,oot_mode_call_draw_game_over(&mut game_over_ui,&game_over));
                }
            if game_over.fade!=0&&game_over.phase!=game_over::Phase::Respawning{draw_scene_fade(scene_runtime::Fade::Black,game_over.fade);}
            #[cfg(feature = "consolediag")]
            diag::overlay();
            brightness::swap(&mut fb);
            telemetry::visual_frame();
        }
        #[cfg(feature = "simprof")]
        telemetry::stage_begin(telemetry::stage::RENDER);
        #[cfg(feature = "gatetrace")]
        frametime::phase::set(frametime::phase::SKY);
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::GAME_SKY);
        telemetry::jit("play", frame.wrapping_mul(48));
        #[allow(unused_mut)]
        let (base_r, base_t, base_h) = play_view(&mut actor_code, mouth.as_ref(), greeting.as_ref().or(ending.as_ref().map(|e|&e.play)).or(farewell.as_ref().map(farewell::Farewell::play)), item_camera.as_ref(), &link, &cam);
        #[allow(unused_mut)]
        let shop_pivot = scene_id == scene_runtime::SceneId::KokiriShop
            && keeper_actor.as_ref().map_or(false, |keeper| keeper.conversation.hides_player(item_get_phase));
        // The views that draw the interior's VR box in place of its picture.
        let vr_view = shop_pivot || unsafe { house_view::HOUSE.pivot };
        let (mut cam_r, mut cam_t, cam_h) = if shop_pivot {
            scoped_actor!(actor_code,Shop,SHOP_BROWSING_CAMERA,oot_shop_call_browsing_camera(shop_shelf.as_ref().map_or(0, |shelf| shelf.camera_degrees_q12)))
        } else if !scene_id.follow_camera() {
            interior_camera(scene_id)
        } else { (base_r, base_t, base_h) };
        #[cfg(feature = "viewtest")]
        if let Some(v) = viewtest_pose() {
            if v.0 < rooms.len() && v.0 != cur_room {
                if let Some(p) = rooms[v.0].and_then(Prm::new) {
                    vram::upload(&p);
                    texanim::setup(&p, &fb);
                    prm = scene_bundle::ScenePrm::live(p);
                    cur_room = v.0;
                }
            }
            (cam_r, cam_t) = titlecam::look_at(v.1, v.2);
            // The exact GTE view for the warp instrument (tools: warp truth
            // render): rotation rows (Q12), translation, projection plane.
            #[cfg(feature = "emulator-telemetry")]
            {
                telemetry::dprint("LINK");
                for v in link.pos_units() {
                    dbg_stat(" ", v as u32);
                }
                dbg_stat(" ", link.shape_yaw as i32 as u32);
                telemetry::dprint("\n");
                telemetry::dprint("VIEW");
                for row in cam_r.m.iter() {
                    for &e in row.iter() {
                        dbg_stat(" ", e as i32 as u32);
                    }
                }
                for &e in cam_t.iter() {
                    dbg_stat(" ", e as u32);
                }
                dbg_stat(" ", cam_h as u32);
                telemetry::dprint("\n");
            }
        }
        #[cfg(feature = "culltour")]
        let tour_stamp = {
            let idx = frame / TOUR_PERIOD;
            let mode = ((frame % TOUR_PERIOD) / TOUR_WINDOW) as u8;
            room::set_cull_mode(match mode {
                0 => room::CULL_EXACT,
                1 => room::CULL_NONE,
                _ => room::CULL_LEGACY,
            });
            let (eye, at) = culltour_pose(&prm, idx);
            (cam_r, cam_t) = titlecam::look_at(eye, at);
            (idx as u8, mode)
        };
        actor_projection=(cam_r,cam_t,cam_h);
        scene::set_projection_plane(cam_h);
        room::set_proj_h(cam_h as i32);
        scene::load_rotation(&cam_r);
        scene::load_translation(Vec3I32::new(cam_t[0], cam_t[1], cam_t[2]));

        // Cached Pause/transition/GameOver owners returned above. A released
        // scene can never reach room/texture/actor submission through a fallback.
        assert!(prm.is_live(), "normal draw requires committed scene resources");
        // Scene-config scrolled materials (the water): redraw their composites
        // before anything samples them this frame.
        // (The culling tour freezes the scrolling so frames of one pose match.)
        // The Deku Tree's bark (segment 0x0B's env alpha): alive, withering over Part9, withered once it has died (ending::tree_env_alpha).
        if scene_id == scene_runtime::SceneId::Kokiri {
            let (part, arriving) = (ending.as_ref(), unsafe { ENDING_PENDING });
            texanim::set_env(0x0B, ending::tree_env_alpha(part, arriving, save.event_check(0x07).unwrap_or(false)));
            texanim::set_env(0x0A, ending::grass_env_alpha(part));
        }
        #[cfg(feature = "culltour")]
        texanim::update(0, &fb);
        #[cfg(not(feature = "culltour"))]
        texanim::update(frame, &fb);
        // The eyes texture follows the blink (rewritten in VRAM only when the state changes).
        if eyes != eyes_shown {
            if let Some(ref s) = skm {
                vram::skm_swap_texture(s, eyes as usize);
            }
            eyes_shown = eyes;
            #[cfg(feature = "emulator-telemetry")]
            {
                dbg_stat("EYES ", eyes as u32);
                telemetry::dprint("\n");
            }
        }

        // Backdrop behind the room (see `sky_colors`). The room geometry
        // depth-sorts over it, so it fills only what terrain doesn't cover.
        if vr_view {
            fb.clear(0, 0, 0);
            scoped_actor!(actor_code,Hud,HUD_PANORAMA_DRAW,oot_hud_call_panorama_draw(&cam_r,panorama::PLAY_X));
            if let Some(background) = interior_bg.as_ref() {
                background.capture_panorama_proxy(&fb);
                proxy_is_panorama = true;
            }
            scene::load_rotation(&cam_r);
            scene::load_translation(Vec3I32::new(cam_t[0], cam_t[1], cam_t[2]));
        } else if let Some(ref bg) = interior_bg {
            if proxy_is_panorama {
                bg.upload_proxy_texture();
                proxy_is_panorama = false;
            }
            #[cfg(feature = "consolediag")]
            if diag::flag_upload_background() { bg.draw(&fb); } else { bg.draw_resident(&fb); }
            #[cfg(not(feature = "consolediag"))]
            bg.draw_resident(&fb);
        } else if scene_id == scene_runtime::SceneId::DekuTree {
            // Skybox id 0x1D is never drawn: the screen fills with the scene's fog colour
            // (light setting 0 of ydan_scene).
            proxy_is_panorama = false;
            fb.clear(35, 14, 0);
        } else if let Some(e) = ending.as_ref() {
            proxy_is_panorama = false;
            let (r, g, b) = unsafe { ENDING_BACKDROP };
            fb.clear(r, g, b);
            ending_sky(&mut actor_code, e, &cam_r, &cam_t);
            scene::load_rotation(&cam_r);
            scene::load_translation(Vec3I32::new(cam_t[0], cam_t[1], cam_t[2]));
        } else {
            proxy_is_panorama = false;
            // Each scene its own: no skybox (0x1D, Kokiri Forest, Lost Woods) shows the fog colour, a set one (Hyrule Field's
            // SKYBOX_NORMAL_SKY) the day sky.
            if env::Env::new(scene_id.env()).and_then(|e| e.skybox_id()).is_some_and(|id| id != env::SKYBOX_UNSET_1D) { day_sky } else { sky_colors }.draw(&mut fb);
        }
        // One ordering table for the whole scene: room + actors + Link sort into it
        // by real depth (begin clears, flush submits), so e.g. terrain occludes Link.
        #[cfg(feature = "gatetrace")]
        frametime::phase::set(frametime::phase::ROOM);
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::GAME_ROOM);
        room::begin();
        // Navi's glow (`EnElf_UpdateLights`: white, radius 100 at her position; radius 0 in the hat, state 8) lights every actor
        // drawn within reach of her, as `Actor_Draw` binds the light list to each actor: Link beside her, the villager she hovers over.
        if !body_hit.player_dead_flag() /* game_over_lights has the slot */ { room::set_world_point_light(navi.visible().then(|| (navi.pos_units(), 100, (255, 255, 255)))); } #[cfg(feature = "gatelock")] unsafe { let p = navi.pos_units(); OOT_NAVI_POS = [p[0], p[1], p[2], navi.visible() as i32]; }
        // Cull + 3-level per-edge affine-warp subdivision (see room.rs; level 3
        // is where the WARP_PX=2 criterion converges on this scene).
        let stats = if vr_view {
            // Play_Draw retains room depth under the non-Z-tested panorama.
            // Sample this frame's panorama through the unchanged proxy mesh
            // so its depth still occludes actors without painting yellow faces.
            room::render_bg_proxy(&prm, vram::slots())
        } else if interior_bg.is_some() {
            #[cfg(feature = "noproxy")]
            { room::Stats::default() }
            #[cfg(not(feature = "noproxy"))]
            {
                #[cfg(feature = "consolediag")]
                let retained = !diag::flag_no_retained();
                #[cfg(not(feature = "consolediag"))]
                let retained = true;
                if retained {
                    room::render_bg_proxy_retained(&prm, vram::slots(), room::proxy_key(&prm, &cam_r, cam_t, cam_h))
                } else {
                    room::render_bg_proxy(&prm, vram::slots())
                }
            }
        } else if scene_id == scene_runtime::SceneId::HyruleField {
            room::render_field(&prm, vram::slots(), GAMEPLAY_SUBDIV)
        } else {
            room::render(&prm, vram::slots(), true, GAMEPLAY_SUBDIV)
        };
        #[cfg(feature = "gatetrace")]
        frametime::phase::set(frametime::phase::ACTORS);
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::GAME_ACTORS);
        #[cfg(feature = "emulator-telemetry")]
        if frame % 32 == 0 {
            // Per-frame primitive counts on the emulator debug log
            // (`frontend launch --guest-debug-log`), for perf work.
            dbg_stat("STATS f=", frame);
            dbg_stat(" tex=", stats.textured as u32);
            dbg_stat(" flat=", stats.flat as u32);
            dbg_stat(" split=", stats.split as u32);
            dbg_stat(" budget=", stats.budget as u32);
            dbg_stat(" near=", stats.near as u32);
            dbg_stat(" off=", stats.offscreen as u32);
            telemetry::dprint("\n");
        }
        #[cfg(not(feature = "emulator-telemetry"))]
        let _ = stats;
        // The music is fed wall-clock time, so a slow frame only delays a note,
        // never the tempo; pump it between the heavy stages to keep that delay short.
        frametime::pump_music();

        // Static actors from the room's REAL actor list, now flowing through the
        // fixed actor runtime so gameplay can build update/action state on top.
        let (cr, ct) = (cam_r, cam_t);
        let actor_models = actors::Models {
            gossip: objects.gossip.as_ref(),
            grass: objects.grass_bank.as_ref().map(|bank| &bank.grass),
            bush: objects.grass_bank.as_ref().map(|bank| &bank.bush),
            grass_stump: objects.grass_bank.as_ref().map(|bank| &bank.stump),
            sign: objects.sign.as_ref(),
            rupee_green: objects.rupee_green.as_ref(),
            rupee_blue: objects.rupee_blue.as_ref(),
            rupee_red: objects.rupee_red.as_ref(), nut: objects.nut_drop.as_ref(), heart: objects.heart_drop.as_ref(), heart_get: objects.heart_get(), pot: if scene_id.house() { objects.gossip.as_ref() } else { None },
        };
        #[cfg(feature = "routecheck")]
        unsafe { lift::OOT_LIFT.draw_flags = 0; }
        #[cfg(not(feature = "noactors"))]
        if scene_id.follow_camera() || scene_id.actor_list() {
            // The prop pass and the subsequent Kokiri effects share one
            // admission. Rooms without villagers request only the props.
            use scene_actors::admission::{CallRequest,Scene};
            const DRAW:[CallRequest;2]=[
                CallRequest{scene:Scene::Forest,selector:scene_actors::calls::FOREST_DRAW_PROPS},
                CallRequest{scene:Scene::Villager,selector:scene_actors::calls::VILLAGER_FAIRIES_DRAW},
            ];
            let forest = scene_id==scene_runtime::SceneId::Kokiri;
            unsafe { actor_code.call_mixed(if forest { &DRAW } else { &DRAW[..1] }, || {
                scene_actors::calls::oot_forest_call_draw_props(&actor_world, &actor_models, &cr, ct, objects.field_intro.as_ref());
                if forest { scene_actors::calls::oot_villager_call_fairies_draw(&cr, ct); }
            }) }.expect("scene actor admission");
            let home=if forest {rooms[0]} else {None};
            lift_draw(&mut actor_code, &prm, actor_models.pot, cur_room, home, &link, &cr, ct);
            // What a sword cut off a sign, its pieces and the boulder (the World owner), leased only while there is one.
            if actor_world.world_drawing() && actor_code.contains(scene_actors::admission::Scene::World) { scoped_actor!(actor_code, World, WORLD_DRAW, oot_world_call_draw(&actor_world, &actor_models, &cr, ct)); }
        }
        #[cfg(feature = "routecheck")]
        unsafe {
            lift::OOT_LIFT.probe = [cur_room as u8, (lift::OOT_LIFT.probe[1] & 1) | lift::OOT_LIFT.draw_flags];
        }
        room::fx::set_shadow_col(col.as_ref());
        #[cfg(not(feature = "noactors"))]
        if baba_room_active {
            if let (Some(world),Some(bank))=(baba_world.as_ref(),objects.baba_bank.as_ref()) {
                unsafe {scoped_actor!(actor_code, Karebaba, KAREBABA_DRAW, oot_en_karebaba_call_draw(world,&actor_world,bank,&mut POSE,&cr,ct));}
            }
        }
        #[cfg(not(feature = "noactors"))]
        if matches!(scene_id,scene_runtime::SceneId::DekuTree|scene_runtime::SceneId::DekuBoss) {
            // One lease for both owners' draws (a lease flushes the instruction cache twice).
const DRAWS:[scene_actors::admission::CallRequest;8]=[ scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Room,selector:scene_actors::calls::ROOM_RUN}, scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Gohma,selector:scene_actors::calls::GOHMA_RUN}, scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Eggs,selector:scene_actors::calls::EGGS_RUN}, scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Door,selector:scene_actors::calls::DOOR_RUN}, scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Puzzles,selector:scene_actors::calls::PUZZLES_RUN},
                scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Dungeon,selector:scene_actors::calls::DUNGEON_BABA_DRAW},
                scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skulltula,selector:scene_actors::calls::SKULLTULA_DRAW},
                scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Skullwall,selector:scene_actors::calls::SKULLWALL_DRAW}];
            let mut requests=[scene_actors::admission::CallRequest{scene:scene_actors::admission::Scene::Forest,selector:0};scene_actors::admission::MAX_LEASE_CALLS];
let puzzles_on=actor_code.contains(scene_actors::admission::Scene::Puzzles); let count=if unsafe{PUZZLES.torches[0].is_some()||ROOM_PUZZLES.any()}||deku_babas.is_some()||skulltulas.is_some()||skullwalls.is_some()||tree_doors.doors[0].is_some()||gohma.is_some(){actor_code.leasable(&DRAWS,&mut requests)}else{0};
            unsafe{actor_code.call_leased(&requests[..count],||{
                if let (Some(world),Some(bank))=(deku_babas.as_mut(),objects.baba_bank.as_ref()) {
                    unsafe {scene_actors::calls::oot_dungeon_call_baba_draw(world,&actor_world,bank,&mut POSE,&cr,ct,cam_h);}
                }
                if let (Some(world),Some(model))=(skulltulas.as_ref(),objects.mido_skm.as_ref()) {
                    unsafe {scene_actors::calls::oot_skulltula_call_draw(world,&actor_world,model,vram::mido_slots(),&mut POSE,&cr,ct,cam_h);}
                }
                if let (Some(world),Some(model))=(skullwalls.as_ref(),objects.mido_skm.as_ref()) {
                    unsafe {scene_actors::calls::oot_skullwall_call_draw(world,&actor_world,model,vram::mido_slots(),&mut POSE,&cr,ct,cam_h);}
                } if let (Some(bank),true)=(objects.door_bank.as_ref(),tree_doors.doors[0].is_some()) { scene_actors::calls::oot_door_call_run(tree_door::Op::Draw{set:&tree_doors,bank,camera:&cr,camera_t:ct,player:link.pos_units()}); if objects.scrub_bytes.is_some() { unsafe { scene_actors::calls::oot_door_call_run(tree_door::Op::Scrub(hintnuts_world::ScrubOp::Draw{pool:&actor_world,objects:&objects,pose:&mut POSE,camera:&cr,camera_t:ct,plane:cam_h,cam_yaw:cam.input_dir_yaw as i16})); } } } puzzle_draw(&objects,&cr,ct,cam.input_dir_yaw,puzzles_on); if let Some(world)=gohma.as_deref_mut() { unsafe { scene_actors::calls::oot_gohma_call_run(gohma_world::Op::Draw{world,pose:&mut POSE,camera:&cr,camera_t:ct,larva:objects.mido_skm.as_ref(),egg:objects.egg.as_ref(),fragment:objects.fragment.as_ref(),heart:objects.stick_get.as_ref(),warp:objects.warp.as_ref(),door_block:objects.door_block.as_ref()}); } } eggs_draw(&objects,&cr,ct);
            })}.expect("scene actor admission");
            if let Some(world) = gohma.as_deref() {
                let _ = warp_op(&mut actor_code, gohma_warp::Op::DrawSprays { world, camera: &cr, camera_t: ct });
            }
        }
        #[cfg(not(feature = "noactors"))]
        if let (Some(child),Some(resources),Some(workspace))=(treasure_light.as_ref(),objects.chest_light.as_ref(),objects.chest_light_workspace.as_mut()){
            // Actor_Kill stops Draw immediately, while its generation remains
            // available to admitted Destroy at the next category update.
            if actor_world.treasure_light_alive(child.owner()){
                assert!(scoped_actor!(actor_code,TreasureLight,TREASURE_LIGHT_DRAW,
                    oot_treasure_light_call_draw(child,&actor_world,treasure_light_inside,resources,workspace,frame,&cr,ct)),
                    "native child Draw contract");
                if treasure_light_inside&&child.light.visible(){unsafe{OOT_TREASURE_LIGHT_STATE[7]=OOT_TREASURE_LIGHT_STATE[7].saturating_add(1);}}
            }
        }
        #[cfg(not(feature = "noactors"))]
        if chest_actor.is_some() {
            if let Some(model)=objects.chest_skm.as_ref(){for actor in chest_actor.iter(){
                unsafe {scoped_actor!(actor_code,Box,BOX_DRAW,oot_box_call_draw(actor,&actor_world,&background_owners,
                    model,&mut CHEST_POSE,vram::chest_slots(),&cr,ct));}
            }}
        }
        #[cfg(not(feature = "noactors"))]
        if matches!(item_get_phase, Some(2 | 5 | 6 | 7 | 9))
            || (matches!(item_get_phase, Some(1 | 4 | 8)) && link.anim.frame >= 21 * fixed::ONE)
        {
            let (reward, set) = if scene_id == scene_runtime::SceneId::KokiriShop {
                shop_assets::reward(shop_shield.as_ref(), &item_get_flow)
            } else {
                // The model of the get-item being presented (the sword when nothing is accepted), see `Models::reward_model`.
                (reward_of(&objects, &item_get_flow), reward_set(&objects, &item_get_flow))
            };
            // Its textures sit in the slot set of that model.
            let reward_slots = vram::actor_model_slots(set);
            if let Some(model) = reward {
                let origin = link.pos_units();
                // Player_DrawGetItemImpl: midpoint of both hand body parts,
                // then14up and3.3forward, with a0.2scale and frame*1000yaw.
                let hands = unsafe { [LINK_POSE.pos[15], LINK_POSE.pos[18]] };
                let pos = [
                    origin[0] + (hands[0][0] + hands[1][0]) / 200 + ((fixed::sin(link.shape_yaw) * 845) >> 20),
                    origin[1] + (hands[0][1] + hands[1][1]) / 200 + 14,
                    origin[2] + (hands[0][2] + hands[1][2]) / 200 + ((fixed::cos(link.shape_yaw) * 845) >> 20),
                ];
                if scene_id == scene_runtime::SceneId::KokiriShop {
                    room::render_actor_reflected(model,
                        reward_slots,
                        &cr, ct, pos, frame.wrapping_sub(scene_start).wrapping_mul(1000) as i16, 819, pos);
                } else {
                    room::render_actor_reflected(model,
                        reward_slots,
                        &cr, ct, pos, frame.wrapping_sub(scene_start).wrapping_mul(1000) as i16, chest_site::held_scale_q12(item_get_flow.original_get_id().unwrap_or(0x27)), pos);
                }
            }
        }
        if scene_id==scene_runtime::SceneId::KokiriShop{
            scoped_actor!(actor_code,Shop,SHOP_DRAW_SHELF,oot_shop_call_draw_shelf(shop_shelves.as_ref(),shop_shield.as_ref(),
                shop_shelf.as_ref(),shop_out_of_stock,shop_shield_rotation,&cr,ct));
        }

        // Kokiri villagers: pose each visible En_Ko skeleton in its fresh-save
        // idle clip and draw it into the shared OT.
        let mut drawn = 0u32;
        let mut drawn_ids = [u8::MAX; actors::MAX_NPC_DRAWS];
        let mut drawn_prims = [0u16; actors::MAX_NPC_DRAWS];
        #[cfg(not(feature = "noactors"))]
        {
            let mut draws = [actors::NpcDraw {
                actor_index: u8::MAX,
                pos: [0; 3],
                rot_y: 0,
                girl: false,
                fado: false,
                anim: 0,
                frame_q12: 0,
            }; actors::MAX_NPC_DRAWS];
            // The room's actual frustum and fog-far cull decide visibility.
            let in_view = |p: [i32; 3]| room::sphere_in_view(p, VILLAGER_VIEW_RADIUS, &cr, ct);
            let n = if scene_id == scene_runtime::SceneId::Kokiri || scene_id.actor_list() {
                scoped_actor!(actor_code, Forest, FOREST_NPC_DRAW_RECORDS, oot_forest_call_npc_draw_records(&actor_world,&mut draws,&cr,ct,VILLAGER_VIEW_RADIUS))
            } else { 0 };
            for d in draws.iter().take(n) {
                // Fado: posed on her own skeleton (the girl's limbs and clips plus her head's continuation), the girl's body drawn
                // on that pose without its head (limb 15), her head after it.
                let fado = if d.fado { unsafe { (*core::ptr::addr_of!(gameplay_objects::FADO)).as_ref() } } else { None };
                let (skel, slots) = if let Some(f) = fado {
                    (Some(f), vram::fado_slots())
                } else if d.girl {
                    (objects.kokiri_girl.as_ref(), vram::kokiri_girl_slots())
                } else if d.anim & ko_text::SARIA_ANIM != 0 { (unsafe { (*core::ptr::addr_of!(gameplay_objects::SARIA)).as_ref() }, vram::saria_slots()) } else {
                    (objects.kokiri_boy.as_ref(), vram::kokiri_boy_slots())
                };
                if let Some(s) = skel {
                    let before = room::skel_prim_count();
                    // Fado plays the girl's clips (the pose call's model; `actors::pose_villager` poses her own skeleton).
                    let fado_girl = if fado.is_some() { objects.kokiri_girl.as_ref() } else { None };
                    unsafe {
                        if scoped_actor!(actor_code, Villager, VILLAGER_POSE, oot_villager_call_pose(&actor_world, d, fado_girl.unwrap_or(s), &mut POSE)){
                            if let Some(girl) = fado_girl {
                                // Her split head limb is appended last, so the first 15 matrices are the girl's.
                                let n = POSE.num_limbs;
                                POSE.num_limbs = girl.num_limbs;
                                room::render_skeleton_hidden(girl, &POSE, vram::kokiri_girl_slots(), &cr, ct, d.pos, 1 << 14);
                                POSE.num_limbs = n;
                            }
                            room::render_skeleton(s, &POSE, slots, &cr, ct, d.pos);
                            // EnKo and EnSa use different head-local points.
                            // Cache only this generation's real prior draw.
                            if let Some(owner)=actor_world.attention_owner(d.actor_index){
                                let focus = villager::npc_focus_q8(d.pos, d.anim, &POSE);
                                actor_world.record_actor_focus(owner,focus);
                            }
                        }
                    }
                    let added = room::skel_prim_count() - before;
                    if added != 0 {
                        drawn_ids[drawn as usize] = d.actor_index;
                        drawn_prims[drawn as usize] = added as u16;
                        drawn += 1;
                    }
                }
                // `ActorShadow_DrawCircle`, radius 18 (`z_en_ko.c`).
                room::fx::queue_circle_shadow(col.as_ref(), d.pos);
            }
            if cur_room == 0 {
                if let (Some(mido), Some(model)) = (mido_actor.as_ref(), objects.mido_skm.as_ref()) {
                    let pos = mido.pos.map(|coordinate| coordinate / 256);
                    if mido.alpha != 0 && in_view(pos) {
                        unsafe {
                            if let Some(focus)=scoped_actor!(actor_code, Forest, FOREST_DRAW_MIDO, oot_forest_call_draw_mido(mido,model,&mut POSE,&cr,ct,pos)){
                                if let Some(owner)=actor_world.unique_focus_owner(mido::ACTOR_ID,0){actor_world.record_actor_focus(owner,focus);}
                            }
                        }
                        room::fx::queue_circle_shadow_shape(col.as_ref(), pos, 24, mido.alpha as i32);
                    }
                }
            }
        }
        if scene_id==scene_runtime::SceneId::KokiriShop{
            if let (Some(keeper),Some(model))=(keeper_actor.as_ref(),keeper_skm.as_ref()){
                unsafe{scoped_actor!(actor_code,Shop,SHOP_DRAW_KEEPER,oot_shop_call_draw_keeper(
                    keeper,model,&mut POSE,&cr,ct,col.as_ref(),shop_pivot));}
            }
        }

        unsafe {
            core::ptr::write_volatile(core::ptr::addr_of_mut!(OOT_GATE_STATE.phase), 2);
            core::ptr::write_volatile(
                core::ptr::addr_of_mut!(OOT_GATE_STATE),
                OotGateState {
                    version: 1,
                    phase: 2,
                    frame,
                    npc_draws: drawn,
                    npc_ids: [drawn_ids[0], drawn_ids[1]],
                    npc_prims: [drawn_prims[0], drawn_prims[1]],
                    third_id: drawn_ids[2] as u16,
                    third_prims: drawn_prims[2] as u32,
                    link: link.pos_units(),
                    cam_r: cr.m,
                    cam_t: ct,
                },
            );
            core::ptr::write_volatile(core::ptr::addr_of_mut!(OOT_GATE_STATE.phase), 1);
        }

        // The Slingshot's first person view (`Player_OverrideLimbDrawGameplayFirstPerson`, `unk_6AD` 2): of Link only the right shoulder
        // and the hand holding the Slingshot out, posed by the upper body's `bow_bow_wait` (1.5 frames an update), turned with the aim
        // about the eye so the arm keeps its place in the view; and the string.
        #[cfg(not(feature = "noactors"))]
        if held_items.aim.active && held_items.aim.button != held_items::LOOK {
            if let Some(bank) = vram::sling_bank().filter(|_| vram::sling_slots(false).iter().all(|slot| slot.valid)) {
                unsafe {
                    let feet = link.draw_pos_units();
                    let draw = if held_items.aim.locked {
                        // Both models use the same child hierarchy. The upper
                        // bow animation is already laid over the moving legs.
                        Some((&*core::ptr::addr_of!(LINK_POSE), feet))
                    } else {
                        // Actor draws finish before this pass. Reuse their pose
                        // scratch and restore the scale for the next actor.
                        let pose = &mut *core::ptr::addr_of_mut!(POSE);
                        let turn = skeleton::rot_math::mul(&skeleton::rot_y16(held_items.aim.yaw), &skeleton::rot_x16(held_items.aim.pitch.wrapping_neg()));
                        let scale = pose.root_scale;
                        pose.root_scale = CHILD_LINK_ROOT_SCALE;
                        let valid = pose.compute_q12(&bank.arm, 0, frame.wrapping_mul(6144), &turn);
                        pose.root_scale = scale;
                        let origin = [0, 1, 2].map(|i| feet[i] + 40 * (i == 1) as i32 - ((40 * i32::from(turn.m[i][1])) >> 12));
                        valid.then_some((&*pose, origin))
                    };
                    if let Some((pose, origin)) = draw {
                        room::render_skeleton(&bank.arm, pose, vram::sling_slots(false), &cr, ct, origin);
                        room::render_skeleton(&bank.string, pose, vram::sling_slots(true), &cr, ct, origin);
                    }
                }
            }
        }
        // Draw Link from the pose computed before the present step.
        #[cfg(not(feature = "noactors"))]
        if !shop_pivot && !crawl_hidden(&link, &cam) && !held_items.aim.first_person() {
          if let Some(ref s) = skm {
            unsafe {
                let sword_equipped = save.equipment.button_items[0] == 0x3B
                    && save.equipment.current & 15 == 1 && save.inventory.owned_equipment & 1 != 0;
                let shield_models = shield::models(shield::Equipment::read(save, true), held_sword.in_hand, held_guard.defending()&&!held_items.stick.out)
                    .filter(|_| objects.shield_bank.is_some() && (0..3).all(|index| vram::shield_slots(index).iter().all(|slot| slot.valid)));
                let hidden = if sword_equipped && objects.sword_bank.is_some() {
                    (1 << 19) | if held_sword.in_hand { (1 << 15) | (1 << 18) } else { 0 }
                } else { 0 } | shield_models.map_or(0, |models|
                    (1 << 19) | if models.right_hand_shield { 1 << 18 } else { 0 });
                // The farewell's ocarina hand (farewell::ocarina_in_hand) is drawn in place of his right hand.
                let ocarina_hand = farewell.as_ref().filter(|f| farewell::ocarina_in_hand(&f.play)).and(objects.reward.as_ref());
                let hidden = hidden | if held_items.aim.locked { 7 << 16 } else { 0 };
                let hidden = hidden | if ocarina_hand.is_some() || scene_actors::ocarina::posing() { 1 << PLAYER_LIMB_R_HAND } else { 0 };
                let body_origin=link.draw_pos_units();
                // The surface is an integral scene height. Compare each joint in the same local units as the pose.
                if link.water_depth() > 0 && cam.eye[1] > link.pos[1] + link.water_depth() {
                    room::set_swimmer_plane(((link.pos[1] + link.water_depth()) >> 8) - body_origin[1]);
                }
                room::render_skeleton_hidden(s, &LINK_POSE, vram::skm_slots(), &cr, ct, body_origin, hidden);
                if let Some(hand) = ocarina_hand.or(scene_actors::ocarina::hand()) { farewell_hand(&mut actor_code, hand, body_origin, &cr, ct); }
                leave_body(&mut actor_code, &mut link); if held_items.shown&&scene_id!=scene_runtime::SceneId::DekuBoss { if let Some(prm)=objects.held_stick.as_ref() { room::render_actor_rotated(prm,&[],&cr,ct,held_items.place,&Mat3I16{m:held_items.model});
                    #[cfg(feature="guard-stab")]
                    if let Some((pos,m))=held_items.short_stick {room::render_actor_rotated(prm,&[],&cr,ct,pos,&Mat3I16{m});}
                     scene::load_rotation(&cr); scene::load_translation(Vec3I32::new(ct[0],ct[1],ct[2])); } }
                if sword_equipped {
                    if let Some(bank) = objects.sword_bank.as_ref() {
                        let model = if held_sword.in_hand { &bank.held } else { &bank.sheathed };
                        room::render_skeleton_reflect_hidden(model, &LINK_POSE, vram::sword_slots(held_sword.in_hand),
                            &cr, ct, body_origin, cam.eye, link.pos,
                            if shield_models.is_some() { if held_sword.in_hand { 1 << 18 } else { 1 << 19 } } else { 0 });
                    }
                }
                if let (Some(selection), Some(bank)) = (shield_models, objects.shield_bank.as_ref()) {
                    if selection.right_hand_shield {
                        room::render_skeleton(&bank.hand, &LINK_POSE, vram::shield_slots(0), &cr, ct, body_origin);
                    }
                    if let Some(back) = bank.back(selection) {
                        let index = if selection.back == shield::Back::ShieldOnly { 2 } else { 1 };
                        room::render_skeleton(back, &LINK_POSE, vram::shield_slots(index), &cr, ct, body_origin);
                    }
                }
                room::set_swimmer_plane(i16::MIN as i32);
            }
          }
        }

        // Shadows under Link and the villagers and Navi's glow, sorted into the
        // same OT (see `room::fx`).
        #[cfg(not(feature = "noactors"))]
        {
            let o = link.pos_units();
            // The two feet's world x, z from the posed ankle limbs.
            let foot = |i: usize| unsafe {
                [o[0] + LINK_POSE.pos[i][0] / 100, o[2] + LINK_POSE.pos[i][2] / 100]
            };
            room::fx::queue_link_shadow(
                col.as_ref(),
                o,
                if link.is_swimming() { None } else { link.floor() },
                [foot(PLAYER_LIMB_R_FOOT), foot(PLAYER_LIMB_L_FOOT)],
            );
            if navi.visible() && (item_camera.is_none() || item_get_phase.is_none()) && !held_items.aim.first_person() { // in the original she sits on the item camera's eye through the chest cutscene (behind the lens)
                let (inner, outer) = navi.colors();
                room::fx::queue_navi(navi.pos_units(), navi.pulse_q12(), inner, outer, navi.wing_frame());
            }
            if let Some(f) = farewell.as_ref() { farewell_fairy(&mut actor_code, f); }
            dive_frame(&mut actor_code, &link, Some((&cr, ct, cam_h, link.draws_under_water(cam.eye[1]), col.as_ref().map_or(&[][..], |c| c.water_boxes()))));
            room::fx::flush(&cr, ct, cam_h, &actor_world.healing_glows);
        }

        if let Some(tree)=mouth.as_ref(){
            if let Some(model)=objects.treemouth_model.as_ref(){scoped_actor!(actor_code,Treemouth,TREEMOUTH_DRAW,
                oot_treemouth_call_draw(tree,&actor_world,model,&cr,ct));}
        }
        // The Kokiri Emerald and Farore over the Deku Tree's ending (Demo_Effect's jewel, goddess of light and light shower: ending_effects_draw),
        // and the creation story's own actors outside Kokiri Forest.
        if let Some(e) = ending.as_ref() {
            ending_effects_draw(&mut actor_code, e, &objects, &cr, ct);
        } if let Some(f) = farewell.as_ref() { farewell_draw(&mut actor_code, f, &objects, &link, gameplay_msg.as_ref(), col.as_ref(), &cr, ct); }
        if let (Some(web),Some(floor),Some(fragment))=(web_world.as_ref(),objects.web_floor.as_ref(),objects.web_fragment.as_ref()){
            scoped_actor!(actor_code,Dungeon,DUNGEON_WEB_DRAW,oot_dungeon_call_web_draw(web,&actor_world,floor,
                vram::actor_model_slots(vram::ACTOR_MODEL_WEB_FLOOR),fragment,vram::actor_model_slots(vram::ACTOR_MODEL_WEB_FRAGMENT),&cr,ct));
        }
        /* The scene's flush moved below the overlay; this keeps the closure numbering pgo/oot.prof binds by index. */ let _=||();
        let mut reticle_triangles=scene_actors::sword::ReticleTriangles::new();
        let focus_owner=native_attention.player.focus.filter(|owner|actor_world.attention_owner_valid(*owner));
        scoped_actor!(actor_code,Sword,SWORD_RETICLE_DRAW,oot_sword_call_reticle_draw(
            &mut native_reticle,link.action==player::Action::Talk,focus_owner,
            attention_frame::Projection{rotation:cr.m,translation:ct,plane:cam_h},&mut reticle_triangles));
        #[cfg(any(feature = "gatelock", feature = "routecheck"))]
        unsafe { OOT_ACTION_LABEL = action_label as u32; }
        let mut overlay = Overlay {
            cam: (cr, ct),
            reticle:reticle_triangles,arrow:attention_arrow::Triangles::new(),
            tick: frame.wrapping_sub(scene_start),
            action: action_label,
            item_get_phase: if matches!(item_get_phase, Some(7)) { None } else { item_get_phase }, // 7: shopping again after a purchase, the whole HUD
            navi_cue: navi.calling() && (navi.timer / 10) % 2 == 0,
            grass: None,
            rupees: save.rupees(), c_items: (save.equipment.button_items, save.inventory.ammo, save.inventory.upgrades),
            swimming: link.is_swimming(),
            restrictions: if unsafe { scene_change::CUTSCENE_LAYER } { [0; 3] } else { scene_id.restrictions() }, plane: i32::from(cam_h), view: held_items.n & 1,
            health:save.health,health_capacity:save.health_capacity,
            // Keep the flash with the matching frame in the delayed overlay.
            finish: unsafe { (*core::ptr::addr_of!(OOT_FINISH_TIMER)).pulse() },
            fade: None,
            interface: cutscene::letterbox(greeting.as_ref().or(ending.as_ref().map(|e|&e.play)).or(farewell.as_ref().map(farewell::Farewell::play)), cam.interface),
            load_error: None,
            scene_title: None,
            msg: None,
            #[cfg(feature = "debughud")]
            debug: (link.pos_units(), cur_room as i32),
            #[cfg(feature = "msgtest")]
            frame,
            #[cfg(feature = "culltour")]
            tour: tour_stamp,
        };/* Player_Init's `infTable[INFTABLE_INDEX_1AX] |= gBitFlags[sceneId]` (a u16 word: scenes 0..15), which shows the overworld map's dungeon entrance icon. */ let id=scene_id.original_id(); if id<16 { let _=save.set_info(0x1A0+u16::from(id),true); } minimap::capture(scene_id,&link.pos,link.shape_yaw,cur_room as u8,save.inventory.dungeon_items[0],scene_flags.saved.chest,save.info_word(0x1A));draw_attention_arrow(&mut actor_code,scene_id,&native_attention,&attention_arrow::Actors{pool:&actor_world,babas:&baba_world,deku:&deku_babas,stalls:&skulltulas,walls:&skullwalls,eggs:unsafe{(*core::ptr::addr_of!(EGGS)).as_deref()},boss:gohma.as_deref()},&mut overlay);
        if grass_burst_timer != 0 {
            overlay.grass = Some((grass_burst_pos, grass_burst_timer, frame));
            if !pause.owns_input() { grass_burst_timer -= 1; }
        }
        // The entrance selects both fade duration and colour. The Deku Tree's ending leaves by ENTR_KOKIRI_FOREST_11's
        // transition (TRANS_TYPE_FADE_BLACK): its fade is this one, over the last part's held frame and then over the
        // scene loaded again.
        if let Some(t) = exit_transition {
            overlay.fade = Some((t.entrance.fade, t.entrance.fade.opacity(t.tick)));
        } else if let Some(fill) = ending_fill(&mut actor_code, ending.as_ref(), farewell.as_ref()) { overlay.fade = Some(fill); }
        if let Some(e) = load_failure {
            overlay.load_error = Some(e.code());
        }
        // The card starts only on an entrance that carries the card flag, into a scene that has a place-name file.
        let alpha = place_name::place_alpha();
        if alpha != 0 { overlay.scene_title = Some(alpha); }

        if let Some(dialogue) = mouth.as_ref().and_then(|tree|tree.dialogue.as_ref()).or(gameplay_msg.as_ref()) {
            let owned_event_wait = keeper_actor.as_ref().map_or(false, |keeper| keeper.conversation.active())
                && dialogue.message.terminal == message::Terminal::Event
                && dialogue.revealed() == dialogue.message.total_chars();
            overlay.msg = Some((dialogue.message, dialogue.revealed(),
                dialogue.age, dialogue.awaiting_input() || owned_event_wait, dialogue.choice_index()));
        }
        // The text box's darkening goes into the ordering table when nothing the present draws first falls inside it.
        queue_box_darken(&overlay, scene_id, game_over.owns_input() || modal_scene_admitted);
        // Kick the scene OT and let the GPU draw it while the CPU runs the next
        // tick; the 2D overlays are captured now and drawn on top at present
        // time (the start of the next iteration). Kicked once the overlay is known, for queue_box_darken.
        #[cfg(feature = "gatetrace")]
        frametime::phase::set(frametime::phase::FLUSH);
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::GAME_FLUSH);
        frametime::pump_music();
        // This buffer is the scene OT target. FrameBuffer::swap flips drawing
        // afterward, so a modal capture must use this submitted token rather
        // than infer the previous/front/back buffer from its later value.
        submitted_scene_frame=Some(if modal_scene_admitted {
            game_over_backdrop::SceneFrame::submitted_since(fb.drawing,modal_vram_epoch.unwrap_or_else(gpu::recovery_stats))
        }else{game_over_backdrop::SceneFrame::submitted(fb.drawing)});
        room::flush_async();
        if modal_scene_admitted {
            room::flush_wait();
            if match submitted_scene_frame {Some(f)=>modal_backdrop.scene_restored(f),None=>false} {
                modal_scene_admitted=false;cold_start_pending=false;modal_vram_epoch=None;
                game_over.respawn_succeeded();
                // Cross/Start are already consumed by the modal input owner.
                pad.settle();
            } else {
                // Data admission already committed, but GPU recovery lost
                // the scene. CD retry cannot repair that ownership boundary.
                // Keep the modal owner stopped until explicit GPU restoration
                // is implemented; never advertise a nonfunctional Cross retry.
                #[cfg(oot_chunkfault)] unsafe{loader::OOT_TEST_STOP_SITE=9;} load_failure=Some(loader::LoadError::Stop);
                modal_scene_admitted=false;
            }
        }
        pending_overlay = Some(overlay);

        #[cfg(feature = "simprof")]
        telemetry::stage_end(telemetry::stage::RENDER);
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::GAME_WAIT);
        sim_ticks = if pause.owns_input() { frametime::wait_pause_tick() } else { frametime::wait_tick() };
    }
}

/// Player_DrawPause/DrawPlayerWork: original child pose, transform and 64x112 view.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
#[optimize(size)]
fn draw_pause_portrait(
    fb: &FrameBuffer,
    skm: &skeleton::Skm,
    table: &[u8],
    eyes: u8,
    scene_id: scene_runtime::SceneId,
) {
    let root = skeleton::rot_y16(32300);
    unsafe {
        if !POSE.compute_pause_table(skm, table, &root) {
            return;
        }
    }
    let y = fb.buffer_y(fb.drawing);
    gpu::set_draw_area(96, y + 70, 159, y + 181);
    scene::set_screen_offset(128 << 16, 126 << 16);
    scene::set_projection_plane(97); // native60deg vertical FOV,112px portrait height
    room::set_proj_h(97);
    let (r, t) = titlecam::look_at([0, 0, -400 * 16], [0, 0, 0]);
    vram::skm_swap_texture(skm, 0); // PLAYER_FACE_NEUTRAL
    room::set_skel_scale_ratio(46, 10);
    room::set_fog((0, 0, 0), 997, 4000);
    room::set_env_lights(
        (80, 80, 80),
        (84, 84, -84),
        (255, 255, 255),
        (0, 0, 0),
        (0, 0, 0),
    );
    room::begin();
    #[cfg(feature = "pausemem")]
    room::reserve_pause_background();
    unsafe {
        room::render_skeleton(skm, &POSE, vram::skm_slots(), &r, t, [2, -130, -150]);
    }
    room::flush();
    gpu_wait_idle();
    room::set_skel_scale_ratio(1, 1);
    apply_scene_env(scene_id);
    vram::skm_swap_texture(skm, eyes as usize);
    fb.apply_draw_target();
    scene::set_screen_offset(160 << 16, 120 << 16);
    scene::set_projection_plane(H_PROJ);
    room::set_proj_h(H_PROJ as i32);
}

#[cfg(feature = "savecheck")]
fn update_save_receipt(flags: &save::ActiveSceneFlags) {
    let persistent = flags.switch(31).unwrap() as u32;
    let temporary = flags.switch(32).unwrap() as u32;
    unsafe { OOT_SAVE_FLAG_RECEIPT = persistent | (temporary << 1); }
}

/// A gameplay frame's 2D overlays, captured when its OT is kicked and drawn
/// over it at present time (see the gameplay loop): the grass-cut burst, the
/// HUD, the exit fade, the textbox.
pub(crate) struct Overlay<'m> {
    cam: (Mat3I16, [i32; 3]),
    reticle:scene_actors::sword::ReticleTriangles,
    /// Navi's hover arrow (`attention_arrow`), drawn by the Arrow image before the HUD (under the reticle).
    arrow:attention_arrow::Triangles,
    /// Game tick (drives the heart beat) and the A button's label.
    tick: u32,
    action: hud::ActionLabel,
    item_get_phase: Option<u8>,
    /// The C-up Navi cue is on (she has a hint, in its blink's visible half).
    navi_cue: bool,
    grass: Option<([i32; 3], u8, u32)>,
    rupees: u16,
    /// The save fields the C buttons show (the HUD overlay reads them with `c_items::view`).
    c_items: ([u8; 4], [i8; 16], u32),
    /// The scene's button restrictions as `func_80083108` applies them (none on a cutscene layer).
    restrictions: [u8; 3],
    swimming: bool,
    /// The camera\'s projection plane (the follow camera\'s field of view moves it).
    plane: i32,
    /// Which copy of the held items' `View` this frame draws.
    view: u8,
    finish: bool,
    health:u16,health_capacity:u16,
    /// The camera rows' letterbox and button alphas (`talk_camera::Interface`).
    interface: talk_camera::Interface,
    fade: Option<(scene_runtime::Fade, u8)>,
    load_error: Option<u32>,
    /// The place-name card's alpha while it shows.
    scene_title: Option<u8>,
    msg: Option<(message::Message<'m>, usize, u32, bool, Option<u8>)>,
    #[cfg(feature = "debughud")]
    debug: ([i32; 3], i32),
    #[cfg(feature = "msgtest")]
    frame: u32,
    /// Culling tour: (pose index, cull mode) stamped into the frame corner.
    #[cfg(feature = "culltour")]
    tour: (u8, u8),
}

/// [`hud::queue_textbox_darken`] for the frame `o` presents, when `o` has a box whose inside nothing drawn before it at
/// present time covers; `held`: the HUD may not be presented (game over, the modal backdrop's scene).
#[inline(never)]
#[optimize(size)]
fn queue_box_darken(o: &Overlay<'_>, scene_id: scene_runtime::SceneId, held: bool) {
    let boxed = o.msg.as_ref().filter(|_| !held).and_then(|(m, _, age, _, _)| {
        let (kind, x, y) = message::box_at(m)?;
        present_clear_of(o, scene_id, hud::textbox_darken_bounds(kind, x, y, *age)?).then_some((kind, x, y, *age))
    });
    hud::queue_textbox_darken(boxed);
}

/// Whether the present draws nothing before `o`'s text box inside `inside` (screen x0, y0, x1, y1, exclusive): the
/// darkening of the box can then be drawn before all of it ([`hud::queue_textbox_darken`]) and the picture is the same.
/// Conservative: anything that may cover the box's rows, or is not known when the frame is built, says no.
fn present_clear_of(o: &Overlay<'_>, scene_id: scene_runtime::SceneId, inside: (i16, i16, i16, i16)) -> bool {
    let (x0, y0, x1, y1) = inside;
    let outside = |(a, b, c, d): (i16, i16, i16, i16)| c <= x0 || a >= x1 || d <= y0 || b >= y1;
    if cfg!(any(feature = "debughud", feature = "culltour", feature = "msgtest"))
        || o.fade.is_some() || o.load_error.is_some() || o.scene_title.is_some() || o.grass.is_some() || o.item_get_phase.is_some()
        || o.reticle.triangles[..o.reticle.count as usize].iter().any(|t| t.alpha != 0)
        // The boss's card is stepped by the update that runs before the present: no box over its room at all.
        || scene_id == scene_runtime::SceneId::DekuBoss
        || unsafe { place_name::OOT_TITLE_CARDS[place_name::BOSS] } != scene_runtime::TitleCard::CLEAR
    {
        return false;
    }
    let v = unsafe { &(*core::ptr::addr_of!(HELD_ITEMS)).view[usize::from(o.view)] };
    if (v.stick && v.flame != 0) || v.aim || o.finish || v.flash != 0 || v.seeds.iter().any(|s| s.is_some()) {
        return false;
    }
    let h = i16::from(o.interface.letterbox);
    if h != 0 && (y0 < h || y1 > 240 - h) {
        return false;
    }
    let tri_outside = |xy: [[i16; 2]; 3]| {
        let (xs, ys) = (xy.map(|p| p[0]), xy.map(|p| p[1]));
        outside((*xs.iter().min().unwrap(), *ys.iter().min().unwrap(), *xs.iter().max().unwrap(), *ys.iter().max().unwrap()))
    };
    if !o.arrow.as_slice().iter().all(|t| tri_outside(t.xy)) {
        return false;
    }
    // draw_overlay's HUD block: hearts and buttons at the top, the rupees at the bottom left, the minimap.
    #[cfg(not(feature = "noactors"))]
    if !o.interface.hidden && (y0 < hud::TOP_HUD_BOTTOM || !outside(hud::RUPEES_RECT) || minimap::draws(o.interface.minimap_alpha())) {
        return false;
    }
    true
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
#[cfg_attr(target_arch="mips",optimize(size))]
fn draw_overlay(o: &Overlay<'_>) {
    for triangle in &o.reticle.triangles[..o.reticle.count as usize]{
        if triangle.alpha==0{continue;}
        let xy=triangle.xy.map(|p|(p[0],p[1]));let [r,g,b]=triangle.color;
        if triangle.alpha==255{gpu::draw_tri_flat(xy,r,g,b);}
        else{
            // Same PS1 Average translation as the room's native XLU material.
            // PS1 lacks arbitrary framebuffer alpha:170/85 fade is approximate.
            let tint=|c:u8|if triangle.alpha<128{(u16::from(c)*u16::from(triangle.alpha)*2/255)as u8}else{c};
            gpu::draw_tri_flat_blended(xy,tint(r),tint(g),tint(b),psx_gpu::material::BlendMode::Average);
        }
    }

    #[cfg(feature = "culltour")]
    {
        // Ten 6x6 squares at the top-left: a white sync square, then the pose
        // index (8 bits, MSB first) and the cull mode (2 bits).
        let bits: u32 = 1 << 10 | (o.tour.0 as u32) << 2 | o.tour.1 as u32;
        for i in 0..11 {
            let on = (bits >> (10 - i)) & 1 != 0;
            let c = if on { (255, 255, 255) } else { (0, 0, 0) };
            let x = 2 + 8 * i as i16;
            gpu::draw_tri_gouraud([(x, 2), (x + 6, 2), (x, 8)], [c, c, c]);
            gpu::draw_tri_gouraud([(x + 6, 2), (x + 6, 8), (x, 8)], [c, c, c]);
        }
    }
    if let Some((pos, timer, frame)) = o.grass {
        draw_grass_cut_burst(&o.cam.0, o.cam.1, H_PROJ as i32, pos, timer, frame);
    }
    if let Some(phase) = o.item_get_phase {
        // Camera_Demo3 uses large (32px) bars; KeepOn4 type9 uses medium (27px).
        let h = if phase == 0 { 32 } else { 27 };
        for y in [0, 240 - h] {
            let black = (0, 0, 0);
            gpu::draw_tri_gouraud([(0, y), (320, y), (0, y + h)], [black; 3]);
            gpu::draw_tri_gouraud([(320, y), (320, y + h), (0, y + h)], [black; 3]);
        }
    }
    // The camera's letterbox (Letterbox_Update: the talk row's 32 lines, the Z rows' 27), under the HUD.
    if o.interface.letterbox != 0 {
        let h = i16::from(o.interface.letterbox);
        for y in [0, 240 - h] { gpu::draw_rect_flat(0, y, 320, h as u16, 0, 0, 0); }
    }
    // Link's held items are read where they are drawn: the Play loop's state, not a copy in the frame.
    let v = unsafe { &(*core::ptr::addr_of!(HELD_ITEMS)).view[usize::from(o.view)] };
    if v.stick && v.flame != 0 { draw_stick_flame(&o.cam.0, o.cam.1, o.plane, v.tip, v.flame, o.tick); }
    if v.seeds.iter().any(|s| s.is_some()) { draw_slingshot_overlay(&o.cam.0, o.cam.1, o.plane, &v.seeds); }
    // A Deku Nut's burst: the play state's flash fade (`transitionFadeFlash`, the grey of TRANS_TYPE_FADE_WHITE).
    // Approximate the finishing blow’s grey (150, alpha 80) with one PS1
    // Average pass. A brighter Nut flash retains priority on overlap.
    let flash = v.flash.max((o.finish as u8) << 7);
    if flash != 0 { draw_scene_fade(scene_runtime::Fade::White, flash); }
    // Life meter: child Link's hearts (top-left, OoT z_lifemeter layout).
    #[cfg(not(feature = "noactors"))]
    {
        // Interface_ChangeHudVisibilityMode(HUD_VISIBILITY_NOTHING) at the transition's setup (z_play.c): no HUD while a scene change runs.
        if scene_actors::ocarina::stop_hud() && o.fade.is_none() {
            // Free play (HUD_VISIBILITY_B_ALT): B reads "Stop" above the five note prompts.
            hud::draw_ocarina_stop(scene_actors::ocarina::sounding_key());
        } else if o.item_get_phase != Some(0) && o.fade.is_none() && !o.interface.hidden {
            // While a message box is open the A button says Next or Return (z_message.c's Interface_SetDoAction), else the player's action.
            let msg_label = o.msg.map_or(if o.item_get_phase.is_some() { hud::ActionLabel::None } else { o.action }, |m| message::action_label(&m.0, m.1));
            #[cfg(feature = "scenecheck")]
            unsafe { OOT_A_LABEL = msg_label as u32; }
            hud::draw_health(o.health,o.health_capacity,hud::beat_oscillator(o.tick));
            if o.item_get_phase.is_some() {
                // The A button reads "Next" while the item's text box is up, and the rupee counter stays on, as on the retail frames.
                hud::draw_action_button(msg_label);
                hud::draw_rupees(o.rupees);
            } else {
                hud::draw_buttons(msg_label, o.navi_cue, &core::array::from_fn(|c| hud::c_view(&o.c_items.0, &o.c_items.1, o.c_items.2, c)), &o.interface, c_items::gameplay_buttons(o.restrictions, &o.c_items.0, o.swimming));
                hud::draw_rupees(o.rupees);
            }
        } if o.item_get_phase.is_none() && o.fade.is_none() && !o.interface.hidden && !scene_actors::ocarina::stop_hud() { minimap::draw(o.interface.minimap_alpha()); } // last: nothing after it waits on the GPU's blend
    }
    // TitleCard_Draw: a boss's name card (Gohma's), drawn with the actors, under the screen fade.
    place_name::draw_boss();
    if let Some((fade, alpha)) = o.fade {
        draw_scene_fade(fade, alpha);
    }
    if let Some(code) = o.load_error {
        if font::ready() {
            font::draw_text(56, 100, "SCENE LOAD FAILED", (255, 96, 96));
            font::draw_text(72, 120, "ERROR", (255, 255, 255));
            font::draw_text(134, 120, font::dec_i32(code as i32).as_str(), (255, 255, 255));
            if code != loader::LoadError::Stop.code() {
                font::draw_text(72, 140, "X: RETRY", (255, 255, 255));
            }
        }
    }
    #[cfg(feature = "scenecheck")]
    unsafe { place_name::OOT_PLACE_NAME = [0; 4]; }
    if let Some(alpha) = o.scene_title {
        place_name::draw(alpha);
    }
    #[cfg(feature = "debughud")]
    {
        let (pos, cur_room) = o.debug;
        let link_pos = pos;
        // Optional developer readout: Link's world position + the current room.
    #[cfg(feature = "debughud")]
    if font::ready() {
        font::draw_text(4, 178, "X", (0x60, 0x60, 0x60));
        font::draw_text(
            20,
            178,
            font::dec_i32(link_pos[0]).as_str(),
            (0x80, 0xC0, 0xE0),
        );
        font::draw_text(4, 190, "Y", (0x60, 0x60, 0x60));
        font::draw_text(
            20,
            190,
            font::dec_i32(link_pos[1]).as_str(),
            (0x80, 0xC0, 0xE0),
        );
        font::draw_text(4, 202, "Z", (0x60, 0x60, 0x60));
        font::draw_text(
            20,
            202,
            font::dec_i32(link_pos[2]).as_str(),
            (0x80, 0xC0, 0xE0),
        );
        font::draw_text(4, 214, "ROOM", (0x60, 0x60, 0x60));
        font::draw_text(
            44,
            214,
            font::dec_i32(cur_room).as_str(),
            (0xE0, 0xC0, 0x80),
        );
    }

    }
    if let Some((m, revealed, age, awaiting, choice)) = o.msg {
        message::draw_owned(&m, revealed, age, awaiting, choice);
    }
    // Test harness: draw a real extracted OoT textbox over gameplay so a
    // capture can verify the message renderer. Real triggering needs actors.
    #[cfg(feature = "msgtest")]
    if font::ready() {
        if let Some(m) = message::Message::new(MSG_BLOB) {
            // Type-in ~1 char/frame (OoT's default text speed), after a short
            // delay so the empty box appears first.
            let revealed = (o.frame as usize).saturating_sub(8);
            message::draw_owned(&m, revealed, hud::BOX_OPEN_TICKS, false, None);
        }
    }
}

#[optimize(size)]
fn draw_scene_fade(fade: scene_runtime::Fade, alpha: u8) {
    use scene_runtime::Fade;
    match fade {
        Fade::Black | Fade::FastBlack => intro::fade_to_black(alpha as i32),
        Fade::White | Fade::WhiteSlow => {
            // TRANS_TYPE_FADE_WHITE (z_play.c): a fill of RGBA (160, 160, 160), alpha blended, that ends as a flat grey. The PS1 blends
            // halves: each pass moves the frame half way to the grey, so n passes are an alpha of 1 - 1 / 2^n; the last step is the fill.
            const W: i16 = 320;
            const H: i16 = 240;
            let (passes, mode) = if alpha == 255 { (1, BlendMode::Opaque) } else { ([128u8, 192, 224, 240].iter().filter(|&&t| alpha >= t).count(), BlendMode::Average) };
            for _ in 0..passes {
                gpu::draw_tri_flat_blended([(0, 0), (W, 0), (0, H)], 160, 160, 160, mode);
                gpu::draw_tri_flat_blended([(W, 0), (W, H), (0, H)], 160, 160, 160, mode);
            }
        }
        Fade::Fill(r, g, b) => {
            intro::fade_to_black(alpha as i32);
            let scale = |c: u8| ((c as u16 * alpha as u16) / 255) as u8;
            const W: i16 = 320;
            const H: i16 = 240;
            gpu::draw_tri_flat_blended([(0, 0), (W, 0), (0, H)], scale(r), scale(g), scale(b), BlendMode::Add);
            gpu::draw_tri_flat_blended([(W, 0), (W, H), (0, H)], scale(r), scale(g), scale(b), BlendMode::Add);
        }
    }
}

/// What fills the screen behind the room each frame.
#[derive(Clone, Copy)]
pub(crate) enum Backdrop {
    /// One flat colour.
    Flat((u8, u8, u8)),
    /// The fog colour on screen (a scene with no skybox, `SKYBOX_UNSET_1D`): it follows whatever light setting is up, a cutscene's
    /// `CS_CMD_LIGHT_SETTING`s and its layer's own lights included.
    Fog,
    /// Zenith, horizon and ground colours of the screen-space day sky.
    Gradient((u8, u8, u8), (u8, u8, u8), (u8, u8, u8)),
}

impl Backdrop {
    #[optimize(size)]
    fn draw(self, fb: &mut FrameBuffer) {
        let c = match self {
            Backdrop::Flat(c) => c,
            Backdrop::Fog => room::fog_rgb(),
            // Behind the scene in its ordering table: sent here it held the CPU until the GPU had drawn it.
            Backdrop::Gradient(zenith, horizon, ground) => {
                room::set_sky(intro::sky(zenith, horizon, ground).map(|(corners, colors)| psx_gpu::prim::TriGouraud::new(corners, colors)));
                zenith
            }
        };
        fb.clear(c.0, c.1, c.2);
    }
}

/// Play Kokiri Forest's new-game outdoor prologue: the real
/// `gKokiriForestIntroNaviFlyingCs` camera, the Deku Tree's ten boxes (each waits for A and
/// freezes the cutscene clock, `CutsceneCmd_Text`) and a small PS1-native Navi glow tracking the
/// spline target. The scene starts under the gray fill the nightmare left; the scene's
/// transition fades it out from frame 70 (after the first box closes). Skippable with START.
/// The message of a prologue script's text command (`CS_CMD_TEXT`): the Deku Tree's call and words in the flight, the sleep's
/// narration, Navi's wake-up lines (each cooked by its id, `oot-extract --msg --textid`). Resident, out of line: a compare chain
/// on the id may become a table, which must not sit in resident data under an owner image's code.
#[inline(never)]
#[optimize(size)]
fn prologue_message(id: u16) -> Option<message::Message<'static>> {
    message::Message::new(if id == 0x1099 {
        DEKU_NAVI_CALL_MSG_BLOB
    } else if id == 0x109A {
        DEKU_NAVI_WORDS_MSG_BLOB
    } else if id == 0x109D {
        INTRO_DEEP_FOREST_MSG_BLOB
    } else if id == 0x109E {
        INTRO_KOKIRI_CHILDREN_MSG_BLOB
    } else if id == 0x109F {
        INTRO_NO_FAIRY_MSG_BLOB
    } else if id == 0x1095 {
        NAVI_HELLO_WAKEUP_MSG_BLOB
    } else if id == 0x1096 {
        NAVI_HEY_CMON_MSG_BLOB
    } else if id == 0x1000 {
        NAVI_SELF_INTRO_MSG_BLOB
    } else if id == 0x1098 {
        NAVI_DEKU_SUMMONED_MSG_BLOB
    } else {
        return None;
    })
}

/// ObjectKankyo_Fairies' one-shots on the flight (layer 7), each the first frame the script reaches its `curFrame`: Navi's
/// two calls (NA_SE_VO_NA_HELLO_3 at 473, _HELLO_2 at 583), her crash into Link (NA_SE_EV_NAVY_CRASH at 763) and his cry
/// (NA_SE_VO_RT_THROW at 771). Frames passed between two loops still fire once.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn flight_sounds(from: u32, to: u32) {
    const AT: [(u32, u16); 4] = [(473, 0x6844), (583, 0x685F), (763, 0x2872), (771, 0x6865)];
    for &(f, id) in AT.iter() {
        if from < f && f <= to {
            sfx::play_id(id);
        }
    }
}

/// Navi's loop pitch from the camera eye `eye` (Q4) at the clock `t` (frame << 12 | fraction): `was` holds the last eye and
/// its clock (clock u32::MAX before the first), `freq` the scale, moved on only when the clock has.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn flight_navy_pitch(was: &mut ([i32; 3], u32), freq: &mut i32, eye: [i32; 3], t: u32) {
    if was.1 != u32::MAX && t > was.1 {
        *freq = flight_fly_freq(flight_eye_speed(eye, was.0, t - was.1));
    }
    *was = (eye, t);
}

/// The camera's speed over `dt_q12` cutscene frames (Q12) as ObjectKankyo_Fairies measures it for Navi's loop: the eye's
/// move per frame over 30 units, at most 1 (Q12). `eye` and `was` are Q4.
fn flight_eye_speed(eye: [i32; 3], was: [i32; 3], dt_q12: u32) -> i32 {
    let axis = |i: usize| (eye[i] - was[i]).clamp(-(1 << 14), 1 << 14) as u32;
    let sq = (0..3).map(|i| { let d = axis(i) as i32; (d * d) as u32 }).fold(0u32, u32::wrapping_add);
    let len_q4 = nf::isqrt64(psx_math::WideU::from_parts(0, sq)).min(0x7FFFF);
    const LIMIT_Q4: u32 = 30 << 4;
    let per_frame = (len_q4 << 12) / dt_q12.max(1);
    (per_frame.min(LIMIT_Q4) * 4096 / LIMIT_Q4) as i32
}

/// func_800F436C's frequency scale for Navi's loop from the camera speed `d_q12`: a = 0.4 d + 0.6, then a / 3 + 0.5 below
/// 0.75, a above it (Q12).
fn flight_fly_freq(d_q12: i32) -> i32 {
    let a = d_q12 * 2 / 5 + 2458;
    if a < 3072 { a / 3 + 2048 } else { a }
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn play_kokiri_navi_opening(
    fb: &mut FrameBuffer,
    prm: &Prm,
    tree: Option<&Prm>,
    sky_colors: Backdrop,
    actor_world: Option<&actors::ActorSystem>,
    sign: Option<&Prm>,
    boy: Option<&skeleton::Skm>,
    girl: Option<&skeleton::Skm>,
    mido: Option<&skeleton::Skm>,
    mouth: Option<&Prm>,
) {
    let (Some(cs), Some(commands)) = (titlecam::TitleCam::new(&KOKIRI_NAVI_CS.0), cutscene::Commands::new(&KOKIRI_NAVI_SCRIPT.0)) else {
        return;
    };
    // The Deku Tree's two lines (0x1099, 0x109A) from the script's text command.
    let mut script = cs_text::Script::from_commands(&commands, prologue_message);
    let mut navi_cs = navi_cs::NaviCs::start(Some(&cs), 0);
    // The flight sees the village through the scene's own haze: the far cliffs fade into the sky as in retail.
    apply_scene_env(scene_runtime::SceneId::Kokiri);
    let mut spline = titlecam::SplineState::new();
    // The flythrough opens on the Deku Tree's theme (the speech before it, `NA_BGM_DEKU_TREE_CS`); the script's own `STOP_SEQ`
    // stops it at frame 192 and its `START_SEQ` starts `NA_BGM_NAVI_OPENING` at 200 (`cutscene::events`). Both songs sit in the
    // Kokiri bank, read here before the beat's clock starts, with the forest's cutscene sounds (`music::set_cut`).
    music::set_cut(music::CUT_FLIGHT);
    music::play(music::Cue::DekuTreeCs);
    // Item_Shield's model rides the first room-model slot set for the beat (read before the clock starts, like the songs).
    let shield_mark = loader::mark();
    let shield_bytes = loader::load_result(CHUNK_ITEM_SHIELD).ok();
    vram::upload_room_models(&[shield_bytes]);
    let shield_model = shield_bytes.and_then(Prm::new);
    // SAFETY: single-threaded receipt.
    unsafe { OOT_FLIGHT_SHIELD = [u32::from(shield_model.is_some()), 0, 0]; }
    let mut acted = 0u32;
    let mut clock = pace::CutClock::hblank();
    let mut stepped = 1u32;
    let mut raw = 0u32;
    let mut held = !0; // a press that opened the beat does not count
    let mut edges = 0;
    // Room 1 (the Deku Tree clearing and the path out of it) draws first; room 0, the village, from the frame retail has it loaded:
    // its room context turns to room 0 at frame 346 and the village's En_Ko are spawned at 347 (RAM, VI 29616..29622), with the eye
    // at x 2140 in the path. Both rooms carry the path, so the cut does not show.
    const VILLAGE_FRAME: u32 = 347;
    let mut in_tree = false;
    // The clock tick the villagers' looks (`draw_flight_kids`) were stepped to.
    let mut looked = 0u32;
    // EnKo_Init: each villager's modelAlpha starts at 0.
    unsafe { OOT_FLIGHT_ALPHA = [0; 9]; FLIGHT_BLINKS = [npc_track::Blink::OPEN; 9]; }
    if let Some(t) = tree {
        vram::upload(t);
        in_tree = true;
    }

    // The script's `CS_DESTINATION` (CS_DEST_LINKS_HOUSE_INTRO at frame 940; the header's 3000 is only the lifetime) starts
    // TRANS_TYPE_FADE_BLACK (z_demo.c), 20 ticks over the village while the script runs on.
    let (dest, end_frame) = commands.destination().map_or((0, 940), |(d, f)| (d, u32::from(f)));
    const FADE_TICKS: u32 = 20;
    // The gray the speech left falls to the scene when the script's `CS_TRANS_TRIGGER_INSTANCE` (frame 70) starts the scene's
    // transition: measured on retail over about 20 frames (the command's end, 131, is not the fade length).
    let gray_out = commands.trigger_frame().map_or(70, u32::from);
    const GRAY_OUT_FRAMES: u32 = 20;
    // The script's gray flash (`CS_TRANS_GRAY_FILL_IN` 195..198, `_OUT` 200..216) starts here: from it the bars go under the fills.
    let flash = commands.fill_start().map_or(u32::MAX, u32::from);
    // ObjectKankyo_Fairies (layer 7) holds Navi's flight loop every frame, its pitch from the camera's speed, and plays her
    // calls, the crash and Link's cry at fixed script frames (`flight_sounds`).
    let mut sounds_at = 0u32;
    let mut navy_eye = ([0i32; 3], u32::MAX);
    let mut navy_freq = flight_fly_freq(0);
    let mut skipped = false;

    loop {
        let (raw_now, frac) = clock.time();
        let st = read_pad();
        edges |= st.buttons.bits() & !held;
        held = st.buttons.bits();
        // A press waits for the next 20 Hz tick: frames can come faster than ticks.
        while raw < raw_now {
            raw += 1;
            script.tick(bind::message_advance(edges), bind::message_fill(edges));
            navi_cs.update(Some(&cs), script.frame);
            edges = 0;
        }
        let frame = script.frame;
        cs_mark(2, frame);
        flight_sounds(core::mem::replace(&mut sounds_at, frame), frame);
        sfx::hold_pitched(0x2871, 256, 64, navy_freq);
        if frame >= end_frame + FADE_TICKS {
            cutscene::mark_destination(2, dest, end_frame);
            break;
        }
        cutscene::events(&commands, &mut acted, frame, 2);
        let (tick_frac, frac) = (frac, if script.holding() { 0 } else { frac });
        telemetry::frame_begin(frame);
        // CutsceneCmd_UpdateCamEyeSpline starts a shot only once curFrame is past its start frame, and Camera_Demo1 then steps
        // once a game frame: the camera at clock F is the spline stepped for F - 1 (as `tree_sequence::camera_tick`). Retail RAM
        // over frames 256..700 shows the port one frame ahead without this.
        while stepped <= frame {
            cs.step(&mut spline, stepped - 1);
            stepped += 1;
        }
        // The gray fill: solid until the scene transition triggers, then fading out; then the script's own fills
        // (`CutsceneCmd_Transition`: the flash in over 195..198 and out over 200..216).
        let t = (frame << 12) | frac as u32;
        let gray = match commands.fill(t) {
            Some((_, alpha)) => alpha,
            None => (255 - (t.saturating_sub(gray_out << 12)).min(GRAY_OUT_FRAMES << 12) * 255 / (GRAY_OUT_FRAMES << 12)) as u8,
        };
        cutscene::mark_fill(2, true, gray);
        if gray == 255 {
            flight_draw_target(fb);
            fb.clear(160, 160, 160);
        } else {
            let (eye, at, fov, _) = cs.eval_interp(&spline, frame.saturating_sub(1), frac, end_frame - 1);
            flight_navy_pitch(&mut navy_eye, &mut navy_freq, eye, t);
            flight_waterfall(frame, eye, at);
            // The flight builds its own view, so it records the camera for the journeys as `titlecam::cutscene_view` does.
            #[cfg(any(feature = "gatelock", feature = "csview"))]
            unsafe { OOT_CS_VIEW = [eye[0], eye[1], eye[2], at[0], at[1], at[2], frame as i32, vbl::count() as i32]; }
            let h = titlecam::proj_for_fov(fov);
            scene::set_projection_plane(h);
            room::set_proj_h(h as i32);
            let mut view = titlecam::look_at_fine(eye, at);
            titlecam::apply_roll(&mut view, spline.roll);
            let (r, t) = view;
            scene::load_rotation(&r);
            scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));

            telemetry::jit("navi", frame * 48 + ((frac as u32 * 48) >> 12));

            if let Some(t) = tree {
                let tree_now = frame < VILLAGE_FRAME;
                if tree_now != in_tree {
                    in_tree = tree_now;
                    vram::upload(if in_tree { t } else { prm });
                }
            }
            room::begin();
            // Room 0 on the flight's own layer (scene layer 7): its bushes and rock ring, not the default layer's props.
            if !in_tree { room::show_layer_instances(prm); }
            let _ = room::render(if in_tree { tree.unwrap_or(prm) } else { prm }, vram::slots(), true, 1);
            // The Deku Tree's mouth (Bg_Treemouth, layer 7 room 1) is in every shot of the speech: on the opening's layer
            // BgTreemouth_Init leaves it shut (unk_168 = 0, BgTreemouth_DoNothing), so BgTreemouth_Update holds it at
            // (4029, 136, -1255), drawn unturned at scale 1 (BgTreemouth_Draw).
            if let Some(model) = mouth.filter(|_| in_tree) {
                let _drawn = room::render_actor(model, vram::actor_model_slots(vram::ACTOR_MODEL_TREE_MOUTH), &r, t, [4029, 136, -1255], 0, 4096);
                #[cfg(feature = "gatelock")]
                unsafe { OOT_SPEECH_MOUTH = [1, u32::from(_drawn.textured) + u32::from(_drawn.flat)]; }
            }
            if actor_world.is_some() && !in_tree {
                let steps = raw.saturating_sub(core::mem::replace(&mut looked, raw)).min(30);
                draw_flight_kids(&r, t, h as i32, frame, boy, girl, mido, steps, eye.map(|v| v >> 4), false);
                // Layer 7 room 0 places fourteen En_Kanban (EnKanban_Init: scale 0.01, a child's world 15 units lower).
                if let (Some(model), Some(list)) = (sign, actors::Oact::new(&FLIGHT_ACTORS.0)) {
                    for e in list.entries().iter().filter(|e| e.id == actors::EN_KANBAN) {
                        room::render_actor(model, vram::actor_model_slots(vram::ACTOR_MODEL_SIGN), &r, t, [e.pos_x as i32, e.pos_y as i32 - 15, e.pos_z as i32], e.rot_y, 41);
                    }
                }
            }
            if !in_tree {
                if let Some(model) = shield_model.as_ref() { draw_flight_shield(model, &r, t); }
            }
            draw_dust_motes(&r, t, h as i32, eye.map(|v| v >> 4), frame);
            // The ordering table is built while the last picture waits for its flip; the sky clears the buffer that showed
            // the picture before it, so it goes in once that flip has landed, still ahead of the table.
            flight_draw_target(fb);
            sky_colors.draw(fb);
            room::flush();

            if let Some((pos, look)) = navi_cs.draw_at(&cs, frame, tick_frac) {
                draw_navi_glow_world(&r, t, h as i32, pos, frame, true, look);
            }
            // The villagers' fairies, over the frame once the room and models are submitted (see `draw_flight_kids`).
            if actor_world.is_some() && !in_tree {
                draw_flight_kids(&r, t, h as i32, frame, boy, girl, mido, 0, [0; 3], true);
            }
            // Retail layers the two fills differently (measured at cs0, cs80 and cs200): the gray of the first 131
            // frames (the environment fill) covers the bars as well, so it goes on after them; the flash of
            // frames 195..216 (a transition fill) goes on under the bars.
            if frame < flash {
                intro::letterbox();
            }
            intro::screen_fill(true, gray);
        }
        if frame >= end_frame {
            darken((((t - (end_frame << 12)) * 255) / (FADE_TICKS << 12)) as i32);
        }
        if frame >= flash {
            intro::letterbox();
        }
        script.draw();

        frametime::pump_music();
        flight_present(fb);
        telemetry::visual_frame();
        clock.presented();

        if frame > 30 && st.buttons.is_held(button::START) {
            skipped = true;
            break;
        }
    }
    // Back to the immediate swap the callers use: the last picture on screen and the draw side set.
    flight_draw_target(fb);
    if skipped {
        loading_text::show(fb);
    }
    room::clear_fog();
    if in_tree {
        vram::upload(prm);
    }
    vram::clear_room_models();
    loader::release(shield_mark);
    // Play draws room 0 on the default layer.
    room::forget_room_caches();
}

/// Show the flight's finished picture at the next blank edge once the GPU has drawn it, without waiting: the CPU goes on to
/// build the next frame's ordering table meanwhile ([`flight_draw_target`] holds the first draw into the other buffer).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
fn flight_present(fb: &mut FrameBuffer) {
    let shown = fb.buffer_y(fb.drawing);
    let _ = fb.begin_deferred_swap();
    crate::hud::note_draw_target(fb);
    psx_rt::present::show_drawn((0, shown));
}

/// Wait until [`flight_present`]'s picture is on screen (at once when none waits), then point the GPU at the draw buffer.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
fn flight_draw_target(fb: &FrameBuffer) {
    psx_rt::present::wait_drawn_idle();
    fb.apply_draw_target();
}

/// The flight's frame from which the village's En_River_Sound asks for its waterfall: the room's actors are spawned at 347 and the
/// cartridge's first request is at 349 (VI 29632, retail capture of the flight).
const FLIGHT_WATERFALL_FRAME: u32 = 349;

/// En_River_Sound of the flight's village (scene layer 7, room 0, params 1: the small waterfall): `EnRiverSound_Draw` asks for
/// NA_SE_EV_WATER_WALL on every frame, placed from the cutscene camera (eye and at, Q4), which is the listener in a cutscene.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn flight_waterfall(frame: u32, eye: [i32; 3], at: [i32; 3]) {
    if frame < FLIGHT_WATERFALL_FRAME {
        return;
    }
    let Some(list) = actors::Oact::new(&FLIGHT_ACTORS.0) else { return };
    let Some(entry) = list.entries().iter().find(|e| e.id == river_sound::EN_RIVER_SOUND) else { return };
    let Some(id) = river_sound::sound_of(entry.params) else { return };
    let yaw = fixed::yaw_of(at[0] - eye[0], at[2] - eye[2]);
    let (gain, pan) = river_sound::listen(entry.pos(), eye.map(|v| v >> 4), yaw);
    sfx::hold_at(id, gain, pan);
}

/// The villagers the flight passes: scene layer 7 of Kokiri Forest, room 0 (`FLIGHT_ACTORS`, position, yaw and params
/// from the ROM): seven `En_Ko` and Mido at the tree's mouth. Each child holds the pose its type gives a fresh save
/// (`ko_anim_for_type`, so the rock lifters lift, the puncher punches), blended between frames as SkelAnime does. Mido stands in his
/// idle pose, hands on his hips (`gMidoIdleAnim` frame 0, play speed 0), swaying by his fidget tables. The girls and Mido blink. Each
/// turns its head and torso toward the camera, stepped once per tick (`steps`) from `eye` (units).
///
/// Each child's fairy (`EnKo_Init` spawns an `En_Elf` of type `FAIRY_KOKIRI` that follows it) circles above it as a small glow,
/// drawn by a second call with `glows` once the room and models are submitted (drawn with them, the scene covered the glows).
///
/// The rock lifter stands in the middle of layer 7's own rock ring, which room 0 bakes for the flight (`--bake-layer 6`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn draw_flight_kids(r: &Mat3I16, t: [i32; 3], proj_h: i32, frame: u32,
    boy: Option<&skeleton::Skm>, girl: Option<&skeleton::Skm>, mido: Option<&skeleton::Skm>, steps: u32, eye: [i32; 3], glows: bool) {
    let Some(list) = actors::Oact::new(&FLIGHT_ACTORS.0) else { return };
    // SAFETY: single-threaded; only the flight's draw uses the looks.
    let looks = unsafe { &mut *core::ptr::addr_of_mut!(OOT_FLIGHT_LOOKS) };
    // SAFETY: as the looks.
    let alphas = unsafe { &mut *core::ptr::addr_of_mut!(OOT_FLIGHT_ALPHA) };
    // SAFETY: as the looks.
    let blinks = unsafe { &mut *core::ptr::addr_of_mut!(FLIGHT_BLINKS) };
    for (index, entry) in list.entries().iter().enumerate() {
        let (mut pos, mut rot, ty) = (entry.pos(), entry.rot_y, (entry.params & 0xFF) as u8);
        let ko = entry.id == EN_KO;
        if !ko && entry.id != EN_MD {
            continue;
        }
        // func_80A995CC: before the Emerald the exit blocker (type 3) stands 80 units from his spawn on the line toward Link and faces
        // him, from his first update in view on (retail RAM in the flight: (-1392, -71, -298), yaw 16893). Link waits at the layer's
        // spawn, so the point is fixed. His y stays the spawn's, as in play (the N64's floor check lifts him 9 units there).
        if ko && ty == 3 {
            let s = |o: usize| i32::from(i16::from_le_bytes([FLIGHT_SPAWNS.0[o], FLIGHT_SPAWNS.0[o + 1]]));
            let yaw = fixed::yaw_of(s(0) - pos[0], s(4) - pos[2]);
            pos[0] += fixed::sin(yaw) * 80 >> 12;
            pos[2] += fixed::cos(yaw) * 80 >> 12;
            rot = yaw;
        }
        // While a cutscene runs every En_Ko but the rock lifter (type 0) turns its head and torso to the camera's eye
        // (func_80A9877C, z_en_ko.c), and so does Mido (EnMd_Update, z_en_md.c); the camera trails Navi, so they watch her pass.
        // Each look steps once per 20 Hz tick, seen or not.
        let look = &mut looks[index.min(8)];
        if !ko || ty != 0 {
            for _ in 0..steps {
                villager::cutscene_look(look, pos, rot, eye);
            }
        }
        // func_80A98DB4: while a cutscene runs, an En_Ko shows only while a quarter of its distance from the eye is within
        // its appearDist, its modelAlpha easing each tick (EnKo_Init starts it at 0). Drawn from half way, as in play.
        let alpha = &mut alphas[index.min(8)];
        if ko && steps != 0 {
            let d = [pos[0] - eye[0], pos[1] - eye[1], pos[2] - eye[2]];
            let reach = villager::appear_dist(ty) * 4;
            let near = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= reach * reach;
            for _ in 0..steps {
                *alpha = villager::fade_step(*alpha, near);
            }
        }
        if glows {
            if ko && frame > navi_cs::KOKIRI_FAIRY_SPAWN {
                // Each villager's fairy (EnElf FAIRY_KOKIRI, func_80A0353C) hovers by case 0 of func_80A01C38 round a point 52 over its
                // Kokiri (1500 x scale 0.008 + 40), its phases counted from when room 0 spawned it, and faces the way it moves.
                let (off, yaw) = navi_cs::kokiri_hover(frame - navi_cs::KOKIRI_FAIRY_SPAWN);
                let fairy = [pos[0] + (off[0] >> 8), pos[1] + 52 + (off[1] >> 8), pos[2] + (off[2] >> 8)];
                draw_navi_glow_world(r, t, proj_h, fairy, frame, false, (frame << 12, frame << 12, yaw));
            }
            continue;
        }
        if !room::sphere_in_view([pos[0], pos[1] + 24, pos[2]], 60, r, t) {
            continue;
        }
        let is_girl = matches!(ty, 1 | 5 | 6 | 9 | 10 | 12);
        let (model, slots) = if !ko { (mido, vram::mido_slots()) } else if is_girl { (girl, vram::kokiri_girl_slots()) } else { (boy, vram::kokiri_boy_slots()) };
        let Some(model) = model else { continue };
        if ko && (*alpha < villager::DRAW_ALPHA || !slots.iter().all(|s| s.valid)) {
            continue;
        }
        let ka = actors::ko_anim_for_type_prologue(ty);
        let total = model.anims().get(ka.anim as usize).map_or(1, |c| c.frame_count as i32).max(1);
        let end = if ka.end < 0 { total - 1 } else { ka.end.min(total - 1) };
        let start = ka.start.min(end);
        let q12 = if ka.play_speed != 0 {
            let span = (end - start + 1) << 12;
            ((start << 12) + (frame as i32).wrapping_mul(fixed::mul(ka.play_speed, fixed::UPDATE_SCALE)) % span) as u32
        } else {
            (start << 12) as u32
        };
        // Mido holds gMidoIdleAnim frame 0; a child plays its type's clip. The head and torso turn by the look
        // (EnKo_OverrideLimbDraw, EnMd_OverrideLimbDraw).
        let (anim, q12) = if ko { (ka.anim as usize, q12) } else { (0, 0) };
        // SkelAnime_AnimateFrame blends the frames either side of curFrame (it runs 1.5 frames a tick).
        let mut joints = [0i16; 3 + skeleton::MAX_LIMBS * 3];
        let count = skeleton::interp_frame_table(model, anim, q12, &mut joints);
        if count < 14 * 3 {
            continue;
        }
        // The fidget tables (EnKo_OverrideLimbDraw, EnMd_OverrideLimbDraw: torso and upper arms). An En_Ko updates its tables only
        // in its type's start function (func_80A98ECC), which func_80A9877C skips while a cutscene runs, so in the flight they keep
        // EnKo_Init's zeros (a fixed lean of the cos term). Mido's EnMd_Idle updates his every tick while gMidoIdleAnim plays.
        if ko {
            npc_track::add_fidget(&mut joints, 0, villager::FIDGET_LIMBS);
        } else {
            npc_track::add_fidget(&mut joints, frame, [9, 10, 13]);
        }
        // EnKo_Blink and EnMd_UpdateEyes run in every update (an En_Ko only while modelAlpha is not 0): the girls' and Mido's eyes.
        let blink = &mut blinks[index.min(8)];
        if !ko || villager::blinks(ty) {
            for _ in 0..steps {
                // SAFETY: single-threaded; only the flight's draw uses the seed.
                unsafe { blink.tick(&mut *core::ptr::addr_of_mut!(FLIGHT_BLINK_SEED)); }
            }
            if ko { vram::girl_eye(model, usize::from(blink.eye)); } else { vram::mido_swap_texture(model, usize::from(blink.eye)); }
        }
        unsafe {
            if POSE.compute_joint_table_overrides(model, &joints[..count], &skeleton::rot_y16(rot), &npc_track::overrides_prologue(look, ko)) {
                room::render_skeleton(model, &POSE, slots, r, t, pos);
            }
        }
    }
}

/// Item_Shield params 0 (`ItemShield_Init`: `ActorShape_Init(1400)`, `shape.rot.x` 0x4000, `Actor_SetScale(0.01)`): the Deku Shield
/// lies flat on its back 14 units over its placement. It only waits (`func_80B86BC8` offers it to Link, who is not in the flight).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn draw_flight_shield(model: &Prm, r: &Mat3I16, t: [i32; 3]) {
    let Some(list) = actors::Oact::new(&FLIGHT_ACTORS.0) else { return };
    for e in list.entries().iter().filter(|e| e.id == ITEM_SHIELD && e.params == 0) {
        let pos = [e.pos_x as i32, e.pos_y as i32 + 14, e.pos_z as i32];
        // SAFETY: single-threaded receipt.
        unsafe { OOT_FLIGHT_SHIELD[1] += 1; }
        if !room::sphere_in_view(pos, 30, r, t) {
            continue;
        }
        // Actor_Draw's RotateYXZ at scale 0.01 (Q12 41).
        let mut turn = skeleton::rot_y16(e.rot_y).mul(&skeleton::rot_x16(0x4000));
        for row in turn.m.iter_mut() {
            for v in row.iter_mut() {
                *v = (i32::from(*v) * 41 >> 12) as i16;
            }
        }
        room::render_actor_rotated(model, vram::room_model_slots(0), r, t, pos, &turn);
        // SAFETY: single-threaded receipt.
        unsafe { OOT_FLIGHT_SHIELD[2] += 1; }
    }
}

/// Receipts for the journey: the shield's model is loaded (1), the frames the layer's list placed it in room 0's draw, and the frames it
/// was inside the view and drawn.
#[cfg_attr(feature = "gatelock", no_mangle)]
static mut OOT_FLIGHT_SHIELD: [u32; 3] = [0; 3];

/// The flight's villager looks, one per `FLIGHT_ACTORS` entry up to Mido's (entries 1..=8), 8 bytes an entry (head pitch and yaw,
/// then the torso's). Named in gate builds for the journey that checks them. A new flight starts from the last one's looks: they
/// settle within a few ticks, as the catch-up in `play_kokiri_navi_opening` steps them before the first villager is in view.
#[cfg_attr(feature = "gatelock", no_mangle)]
static mut OOT_FLIGHT_LOOKS: [npc_track::Tracking; 9] = [npc_track::Tracking::ZERO; 9];

/// The flight's En_Ko `modelAlpha` (`func_80A98DB4`), one per `FLIGHT_ACTORS` entry like the looks (0 for Mido). Zeroed when a
/// flight starts (`EnKo_Init`). Named in gate builds for the journey that checks it.
#[cfg_attr(feature = "gatelock", no_mangle)]
static mut OOT_FLIGHT_ALPHA: [u8; 9] = [0; 9];

/// The flight's eyes, one per `FLIGHT_ACTORS` entry like the looks (`EnKo_Blink`, `EnMd_UpdateEyes`), and the seed their waits draw from.
static mut FLIGHT_BLINKS: [npc_track::Blink; 9] = [npc_track::Blink::OPEN; 9];
static mut FLIGHT_BLINK_SEED: u32 = 0x1234_5678;

/// Object_Kankyo type 0's dust motes ([`kankyo::draw_motes`]) in the flight, where scene layer 7 stands it in both rooms; effects 0
/// to 31 stay invisible until Link has stood still for 256 frames, which he does not in the flight. Into the frame's ordering table.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn draw_dust_motes(r: &Mat3I16, t: [i32; 3], proj_h: i32, eye: [i32; 3], frame: u32) {
    // `ObjectKankyo_Init` case 0: the layer's Object_Kankyo with params 0 runs `ObjectKankyo_Fairies` (layer 7 room 0 places it at
    // (355, 1, -150); room 1's has the same params, and `sIsSpawned` keeps one per scene).
    let placed = actors::Oact::new(&FLIGHT_ACTORS.0).is_some_and(|l| l.entries().iter().any(|e| e.id == kankyo::OBJECT_KANKYO && e.params == 0));
    if placed {
        kankyo::draw_motes(r, t, proj_h, eye, frame, kankyo::Mote::of);
    }
}

#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
pub(crate) fn draw_navi_glow_world(r: &Mat3I16, t: [i32; 3], proj_h: i32, p: [i32; 3], frame: u32, arrival: bool, look: (u32, u32, i16)) {
    navi_glow_world(r, t, proj_h, p, frame, arrival, look);
}

/// [`draw_navi_glow_world`] for the nightmare (`intro::run_nightmare`, Navi over Link's head): the Nightmare image cannot call into
/// the Prologue image, so it keeps its own copy of the one source.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
pub(crate) fn draw_navi_glow_world_nightmare(r: &Mat3I16, t: [i32; 3], proj_h: i32, p: [i32; 3], frame: u32, look: (u32, u32, i16)) {
    navi_glow_world(r, t, proj_h, p, frame, false, look);
}

#[inline(always)]
fn navi_glow_world(r: &Mat3I16, t: [i32; 3], proj_h: i32, p: [i32; 3], frame: u32, arrival: bool, look: (u32, u32, i16)) {
    let Some((sx, sy, z)) = project_world_point(r, t, proj_h, p) else {
        return;
    };
    // Her body is about 6.5 world units across and her halo three times that (retail `EnElf` glow), so the sprite
    // scales with distance: `size` is Q8, 256 = the 6 px core the sprite was drawn with at first.
    let size = (proj_h * 138 / z.max(1)).clamp(64, 1400);
    // `arrival`: the Deku Tree scene's first beats, where she fades in; every other cutscene has her at full strength from her first frame.
    let fade = if arrival && frame < 96 {
        (frame.saturating_sub(60) * 255 / 36).clamp(0, 255) as u8
    } else {
        255
    };
    draw_navi_sprite(sx, sy, look, &room::fx::navi_axes(&r.m, look.2), fade, size);
}

pub(crate) fn project_world_point(
    r: &Mat3I16,
    t: [i32; 3],
    proj_h: i32,
    p: [i32; 3],
) -> Option<(i16, i16, i32)> {
    project_world_point_inline(r, t, proj_h, p)
}

/// [`project_world_point`]'s body, for a caller that projects in a loop from owner-image code: inlined there, it shares the
/// loop's cache lines. The resident copy sits wherever the image is installed relative to it, and since owner images are placed
/// anywhere (12-06 round 20) the Villager image's mote loop (`kankyo::draw_motes` in `draw_play`) aliased it in the 4 KB cache:
/// +2,692 of the +2,835 busy line refills of ko-exit-blocker polls 4..7 (12-06 round 21).
#[inline(always)]
pub(crate) fn project_world_point_inline(
    r: &Mat3I16,
    t: [i32; 3],
    proj_h: i32,
    p: [i32; 3],
) -> Option<(i16, i16, i32)> {
    let vx = view_dot(&r.m[0], &p) + t[0];
    let vy = view_dot(&r.m[1], &p) + t[1];
    let vz = view_dot(&r.m[2], &p) + t[2];
    if vz <= 8 || proj_h <= 0 {
        return None;
    }
    let sx = 160 + vx * proj_h / vz;
    let sy = 120 + vy * proj_h / vz;
    if sx < -48 || sx > 368 || sy < -48 || sy > 288 {
        return None;
    }
    Some((sx as i16, sy as i16, vz))
}

#[inline]
fn view_dot(row: &[i16; 3], v: &[i32; 3]) -> i32 {
    ((row[0] as i32 * v[0]) + (row[1] as i32 * v[1]) + (row[2] as i32 * v[2])) >> 12
}

/// Navi as the original draws her (`EnElf`): a white-hot core in a soft lavender glow, with two pale wings
/// that lean up and out, one longer than the other. Measured against the retail Deku Tree and wake-up
/// frames: the core is about 8 px across at the Deku Tree's distance, the glow about 50 px, and the wings
/// rise some 25 px above it, tilted to either side. The glow and core are stacked additive discs, so they
/// read as a soft ball rather than a diamond; the wings are thin diamonds that beat a little with the
/// frame (`draw_navi_wing`, `draw_navi_disc`). `fade` scales every colour, for her arrival.
///
/// There is no cross-shaped flare and no hard blue: retail shows neither. Position and bobbing are the
/// caller's (`draw_navi_glow_world` for the cutscene cues, `intro::run_nightmare` for the gate).
///
/// Colours are additive on purpose: the glow brightens whatever is behind her, like the original's
/// translucent billboard, and a dark wing over a bright sky simply disappears.
// Inlined into both `navi_glow_world` copies (Prologue and Nightmare images), so no resident copy stays.
#[inline(always)]
fn draw_navi_sprite(x: i16, y: i16, look: (u32, u32, i16), axes: &[[i32; 3]; 2], fade: u8, size: i32) {
    // `size` is Q8 with 256 = the 6 px core of the first sprite; the world unit is about 138/256 of a pixel per that, i.e. `size * 256 / 138`
    // pixels per unit in Q8. Her colours are the cutscene's own: a white core in a lavender halo.
    room::fx::draw_navi_screen(x, y, size * 256 / 138, look.1, navi::glow_pulse(look.0), axes, fade, (255, 255, 255), (120, 120, 255));
}

fn draw_grass_cut_burst(r: &Mat3I16, t: [i32; 3], proj_h: i32, p: [i32; 3], timer: u8, frame: u32) {
    let p = [p[0], p[1] + 20, p[2]];
    let Some((sx, sy, _z)) = project_world_point(r, t, proj_h, p) else {
        return;
    };
    let age = (GRASS_BURST_FRAMES - timer) as i16;
    let flutter = ((fixed::sin((frame as i16).wrapping_mul(0x0700)) * 3) >> 12) as i16;
    draw_leaf(sx - 8 - age, sy - 5 - age / 2, 4, 7, (56, 150, 48));
    draw_leaf(sx + 8 + age, sy - 6 - age / 2, 4, 7, (72, 180, 56));
    draw_leaf(sx - 2 + flutter, sy - 12 - age, 3, 6, (104, 196, 68));
    draw_leaf(sx + 2 - flutter, sy - 1 + age / 3, 3, 5, (42, 118, 42));
}

fn draw_leaf(x: i16, y: i16, rx: i16, ry: i16, c: (u8, u8, u8)) {
    gpu::draw_tri_flat([(x, y - ry), (x + rx, y), (x - rx, y)], c.0, c.1, c.2);
    gpu::draw_tri_flat([(x, y + ry), (x - rx, y), (x + rx, y)], c.0, c.1, c.2);
}

/// A round additive disc of `radius` pixels centred on (`x`, `y`): an eight-sided triangle fan whose
/// vertices come from the full-resolution sine table. Stacked with growing brightness towards the
/// middle, the discs make the soft glow of [`draw_navi_sprite`] without a texture. Each triangle is
/// one flat additive draw, so a sprite costs about fifty small primitives.
/// Eight sides are enough at this size: the largest disc has a 26 px radius.
#[inline(never)]
#[optimize(size)] #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_hud.text")] // the slingshot overlay and the stick flame (the HUD image) call it
pub(crate) fn draw_navi_disc(x: i16, y: i16, radius: i32, c: (u8, u8, u8)) {
    // The eight corners of the fan at unit radius, Q12.
    const UNIT: [(i32, i32); 8] = [(4096, 0), (2896, 2896), (0, 4096), (-2896, 2896), (-4096, 0), (-2896, -2896), (0, -4096), (2896, -2896)];
    let corner = |i: usize| (x + ((UNIT[i % 8].0 * radius) >> 12) as i16, y + ((UNIT[i % 8].1 * radius) >> 12) as i16);
    for i in 0..8 {
        add_tri([(x, y), corner(i), corner(i + 1)], c);
    }
}

/// Play the scene's intro cutscene -- the real `gDekuTreeIntroCs` camera spline
/// (extracted to OTCM) -- over the room before control begins, with Link standing
/// (idle) at his spawn. The camera is faithful; the Deku Tree actor + dialogue
/// are not reproduced yet. Skippable with START / (X). Gated behind `dekucs`.
#[cfg(feature = "dekucs")]
fn play_intro_cutscene(
    fb: &mut FrameBuffer,
    prm: &Prm,
    skm: Option<&skeleton::Skm>,
    link_pos: [i32; 3],
    link_yaw: u16,
) {
    let cs = match titlecam::TitleCam::new(DEKU_CS_BLOB) {
        Some(c) => c,
        None => return,
    };
    let total = cs.total_frames();
    let mut idle = skeleton::AnimState::new(ANIM_IDLE);
    // Faithful cubic B-spline playback (z_cutscene_spline.c / Camera_Demo1),
    // stepped once per frame; ends when the spline plays out (`done`).
    let mut spline = titlecam::SplineState::new();
    let mut frame = 0u32;
    while frame < total {
        telemetry::frame_begin(frame);
        let st = read_pad();
        cutscene::camera_step(&cs, &mut spline, frame);
        // Faithful per-frame fov (the Deku intro holds ~60 deg).
        let h = titlecam::proj_for_fov(spline.fov);
        scene::set_projection_plane(h);
        room::set_proj_h(h as i32);
        let (r, t) = titlecam::look_at_fine(spline.eye, spline.at);
        scene::load_rotation(&r);
        scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));

        fb.clear(0, 0, 24);
        room::begin();
        let _ = room::render(prm, vram::slots(), true, 1);
        if let Some(s) = skm {
            idle.advance(s);
            unsafe {
                POSE.compute(
                    s,
                    ANIM_IDLE as usize,
                    idle.frame as usize,
                    &Mat3I16::rotate_y(link_yaw),
                );
                room::render_skeleton(s, &POSE, vram::skm_slots(), &r, t, link_pos);
            }
        }
        room::flush();
        frametime::pump_music();
        crate::vbl::wait();
        fb.swap(); crate::hud::note_draw_target(&fb);
        telemetry::visual_frame();
        // Ignore skip for the first few frames so a still-held menu-confirm
        // (START/CROSS) doesn't instantly skip the cutscene.
        if frame > 8 && (st.buttons.is_held(button::START) || st.buttons.is_held(button::CROSS)) {
            break;
        }
        // The camera spline has played out (Camera_Demo1 reached its end): the
        // visual cutscene is over, hand control to the player.
        if spline.done && frame > 8 {
            break;
        }
        frame = frame.wrapping_add(1);
    }
}

/// Read the scene's real spawn-0 player entry from [`SPAWN_BLOB`] (6 little-endian
/// s16: pos x,y,z then rot x,y,z). Returns the world position and Link's facing,
/// converting the OoT s16 angle (65536/rev) to the player's 256/rev yaw.
fn read_spawn() -> ([i32; 3], i16) {
    read_spawn_blob(SPAWN_BLOB)
}

/// Test-only (`roomtest`): scripted Link position/facing/camera-yaw per frame,
/// marching across Kokiri Forest's two En_Holl boundaries so a headless capture
/// can confirm the room swap. Phase 1 marches north (+Z) through the room-0/2
/// tunnel at `(-785, 120, 1219)`; phase 2 marches south (-Z) through the
/// room-1/0 tunnel at `(2160, -1, -148)`. The final actor-interaction pose
/// teleports back to room 0 and forces that room's render/actor state.
/// The boundaries lie at `rotY = 0`, so the camera looks straight along the
/// march axis. Returns `(pos, yaw, cam_yaw, forced_room)`.
/// `viewtest`: the fixed (room, eye Q4, at Q4) parsed from OOT_VIEW at build
/// time ("room ex ey ez ax ay az" in world units).
#[cfg(feature = "viewtest")]
fn viewtest_pose() -> Option<(usize, [i32; 3], [i32; 3])> {
    let s = option_env!("OOT_VIEW")?;
    let mut v = [0i32; 7];
    let mut n = 0;
    for w in s.split(' ').filter(|w| !w.is_empty()) {
        if n == 7 {
            return None;
        }
        let (neg, d) = match w.strip_prefix('-') {
            Some(d) => (true, d),
            None => (false, w),
        };
        let mut x = 0i32;
        for c in d.bytes() {
            if !c.is_ascii_digit() {
                return None;
            }
            x = x * 10 + (c - b'0') as i32;
        }
        v[n] = if neg { -x } else { x };
        n += 1;
    }
    if n != 7 {
        return None;
    }
    Some((v[0] as usize, [v[1] << 4, v[2] << 4, v[3] << 4], [v[4] << 4, v[5] << 4, v[6] << 4]))
}

/// Bounding radius (world units, about the villager's origin at its feet) the
/// frustum test uses when picking which villagers to draw.
#[cfg(not(feature = "noactors"))]
const VILLAGER_VIEW_RADIUS: i32 = 100;

/// Culling tour: polls per pose window / per cull mode, see `culltour_pose`.
#[cfg(feature = "culltour")]
const TOUR_WINDOW: u32 = 24;
#[cfg(feature = "culltour")]
const TOUR_PERIOD: u32 = 3 * TOUR_WINDOW;

/// Culling tour pose `idx`: a random room vertex, an eye 60..200 above it (and
/// up to 80 aside), looking along a random yaw with a slight downward pitch.
/// Integer-only and a pure function of `idx`, so every cull mode sees the same
/// camera. Returns (eye, at) in Q4 world units like `viewtest`.
#[cfg(feature = "culltour")]
fn culltour_pose(prm: &Prm, idx: u32) -> ([i32; 3], [i32; 3]) {
    let mut s = idx.wrapping_mul(2654435761).wrapping_add(0x9E37_79B9) | 1;
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let chunks = prm.chunks();
    let mut eye = [0i32; 3];
    for _ in 0..8 {
        let c = &chunks[(rnd() % chunks.len() as u32) as usize];
        let pos = prm.positions(c);
        if pos.is_empty() {
            continue;
        }
        let v = &pos[(rnd() % pos.len() as u32) as usize];
        eye = [
            v.x as i32 + (rnd() % 161) as i32 - 80,
            v.y as i32 + 60 + (rnd() % 141) as i32,
            v.z as i32 + (rnd() % 161) as i32 - 80,
        ];
        break;
    }
    let yaw = (rnd() & 0xFFFF) as i16;
    let pitch = -((rnd() % 400) as i32);
    let (sn, cs) = (fixed::sin(yaw), fixed::cos(yaw));
    let at = [eye[0] + ((sn * 1000) >> 12), eye[1] + pitch, eye[2] + ((cs * 1000) >> 12)];
    ([eye[0] << 4, eye[1] << 4, eye[2] << 4], [at[0] << 4, at[1] << 4, at[2] << 4])
}

#[cfg(feature = "roomtest")]
fn roomtest_script(frame: u32) -> ([i32; 3], u16, u16, Option<usize>) {
    let f = frame as i32;
    if f < 30 {
        // Hold on the room-0 side of the room-0/2 tunnel: shows room 0.
        ([-785, 120, 1100], 0, 0, None)
    } else if f < 200 {
        // March north (+Z) across the boundary, then hold inside room 2. The swap
        // fires as z passes ~1269 (|local z| in the 50..100 band); past the band
        // next_room returns None, so room 2 stays selected during the hold.
        ([-785, 120, (1150 + (f - 30) * 4).min(1360)], 0, 0, None)
    } else if f < 340 {
        // March south (-Z) across the room-1/0 tunnel, then hold inside room 1.
        // The swap fires as z passes ~-198.
        ([2160, 0, (-100 - (f - 200) * 4).max(-320)], 128, 128, None)
    } else {
        // Stand over a cluster of En_Kusa grass (~x560, z542..643), facing south
        // so the tufts are in front of Link.
        ([560, 20, 720], 128, 128, Some(0))
    }
}

/// Full-screen subtractive darken: `v` = 0 (no-op) .. 255 (black). The opening's
/// fade in/out (mirrors `menu::fade`).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
fn darken(v: i32) {
    let v = v.clamp(0, 255) as u8;
    if v == 0 {
        return;
    }
    const W: i16 = 320;
    const H: i16 = 240;
    gpu::draw_tri_flat_blended([(0, 0), (W, 0), (0, H)], v, v, v, BlendMode::Subtract);
    gpu::draw_tri_flat_blended([(W, 0), (W, H), (0, H)], v, v, v, BlendMode::Subtract);
}

/// The house's bed view of the sleep and wake-up cutscenes at `frame` + `frac`: the cutscene camera, the VR box behind, Link asleep or
/// waking at his cue and Navi's glow at hers.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn draw_house_bed_view(fb: &mut FrameBuffer, cs: &titlecam::TitleCam, s: &skeleton::Skm,
    spline: &titlecam::SplineState, frame: u32, frac: i32, link_anim: &skeleton::AnimState, root: &Mat3I16, link_pos: [i32; 3], end: u32, navi: Option<([i32; 3], (u32, u32, i16))>, clip: Option<(&skeleton::Skm, usize, u32)>) {
    // The spline is in the shot applied at the frame before the clock's (`cutscene::camera_step`).
    let (eye, at, fov, _) = cs.eval_interp(spline, frame.saturating_sub(1), frac, end - 1);
    // The bed view builds its own view, so it records the camera for the journeys as `titlecam::cutscene_view` does.
    #[cfg(any(feature = "gatelock", feature = "csview"))]
    unsafe { OOT_CS_VIEW = [eye[0], eye[1], eye[2], at[0], at[1], at[2], frame as i32, vbl::count() as i32]; }
    let h = titlecam::proj_for_fov(fov);
    scene::set_projection_plane(h);
    room::set_proj_h(h as i32);
    let mut view = titlecam::look_at_fine(eye, at);
    titlecam::apply_roll(&mut view, spline.roll);
    let (r, t) = view;
    fb.clear(0, 0, 0);
    scene_actors::calls::oot_hud_call_panorama_draw(&r, panorama::OPENING_X);
    room::begin();
    unsafe {
        match clip {
            Some((bank, index, q12)) => { POSE.compute_q12(bank, index, q12, root); }
            None => { POSE.compute_q12(s, link_anim.anim as usize, ((link_anim.frame as u32) << 12) + frac as u32, root); }
        }
        // EnElf_UpdateLights uses the same world position for the white
        // radius-100 point light as for the sprite. Sleep has no fairy.
        room::set_world_point_light(navi.map(|(pos, _)| (pos, 100, (255, 255, 255))));
        room::render_skeleton(s, &POSE, vram::skm_slots(), &r, t, link_pos);
    }
    room::set_world_point_light(None);
    room::flush();
    if let Some((pos, look)) = navi {
        draw_navi_glow_world(&r, t, h as i32, pos, frame, false, look);
    }
}

/// Play the first Link's House new-save beat (`gLinkHouseIntroSleepCs`, CS_INDEX_1): the Great Deku
/// Tree narrates over black, the screen fades up to the pre-rendered interior under the half black fill
/// (alpha 255 to 100 over frames 55..81, `CS_TRANS_BLACK_FILL_OUT_TO_HALF`) while the Kokiri are described,
/// and fades out toward the dream. Link lies asleep on his bed (player cue 28 from frame 0) and the room's
/// pot (its actor list) stands on the floor, both drawn through the scene's fixed background camera over the image; from frame
/// 130 the bed view. The text commands (frames 40, 100, 160) freeze the clock until each narration closes.
/// Skippable with START.
/// The sleep beat's overhead still (the room's own floor view, before the bed view of frame 130): Link asleep at his
/// cue (the sleep cutscene's scene layer 5 has no actors in room 0, so no pot stands there), through the scene's fixed background camera (`interior_camera`, the
/// same view gameplay in the house uses), over the pre-rendered image already drawn.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn draw_house_overhead(s: &skeleton::Skm, link_anim: &skeleton::AnimState, frac: u32, root: &Mat3I16, link_pos: [i32; 3]) {
    house_view::enter(scene_runtime::SceneId::LinkHome.bgcam(), &[0; 3], false, &mut 0);
    let (r, t, h) = interior_camera(scene_runtime::SceneId::LinkHome);
    scene::set_projection_plane(h);
    room::set_proj_h(h as i32);
    room::begin();
    unsafe {
        POSE.compute_q12(s, link_anim.anim as usize, ((link_anim.frame as u32) << 12) + frac, root);
        room::render_skeleton(s, &POSE, vram::skm_slots(), &r, t, link_pos);
    }
    room::flush();
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn play_links_house_sleep_intro(
    fb: &mut FrameBuffer,
    bg: &bg::Background,
    skm: Option<&skeleton::Skm>,
    cs_blob: &[u8],
) {
    let Some(commands) = cutscene::Commands::new(&LINKHOME_SLEEP_SCRIPT.0) else { return };
    // The narration's three lines (0x109D, 0x109E, 0x109F) from the script's text command.
    let mut script = cs_text::Script::from_commands(&commands, prologue_message);
    // From cutscene frame 130 the camera is the bed view (camera setting PREREND_PIVOT): the room draws no JPEG, the house's VR box
    // stands behind Link asleep on his bed; before it the floor view shows the JPEG with Link and the pot over it.
    let cs = titlecam::TitleCam::new(cs_blob);
    vram_map::begin_loan();
    scene_actors::calls::oot_hud_call_panorama_upload(panorama::OPENING_X, panorama::pixels(scene_runtime::SceneId::LinkHome));
    bg.upload_dimmable();
    // Link's atlas: the title's actors took the actor band of VRAM since Link's was last uploaded.
    if let Some(s) = skm {
        vram::upload_house_actors(s, None);
    }
    let (link_pos, link_yaw) = match cs.as_ref().and_then(|cs| cs.first_cue_pose()) {
        Some((p, ry)) => (p, (ry as u16) >> 8),
        None => ([0; 3], 0),
    };
    let root = Mat3I16::rotate_y(link_yaw);
    let mut navi_cs = navi_cs::NaviCs::start(cs.as_ref(), 0);
    let mut spline = titlecam::SplineState::new();
    let mut link_anim = skeleton::AnimState::new(ANIM_SLEEP);
    let mut stepped = 0u32;
    let mut clock = pace::CutClock::hblank();
    let mut raw = 0u32;
    // The script's `CS_DESTINATION` (CS_DEST_HYRULE_FIELD_INTRO_DREAM, frame 280): its TRANS_TYPE_FADE_BLACK_FAST (z_demo.c)
    // closes over the scene, which runs on under it: TransitionFade's duration 20 at 3 a tick, 7 ticks.
    let (dest, end_frame) = commands.destination().map_or((0, 280), |(d, f)| (d, u32::from(f)));
    const FADE_TICKS: u32 = 7;
    let mut skipped = false;
    loop {
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::SLEEP_TOP);
        let (raw_now, frac) = clock.time();
        let st = read_pad();
        while raw < raw_now {
            raw += 1;
            script.tick(false, false);
            navi_cs.update(cs.as_ref(), script.frame);
        }
        let frame = script.frame;
        cs_mark(3, frame);
        if frame >= end_frame + FADE_TICKS {
            cutscene::mark_destination(3, dest, end_frame);
            break;
        }
        let (tick_frac, frac) = (frac, (if script.holding() { 0 } else { frac }) as u32);
        telemetry::jit("sleep", frame * 48 + ((frac * 48) >> 12));
        // The script's fills: black (the scene's transition in) stays solid to frame 55, falls to alpha 100 by 81
        // (`CS_TRANS_BLACK_FILL_OUT_TO_HALF`), then rises back from 100 to black over 230..301 (`..._IN_FROM_HALF`).
        let t = (frame << 12) + frac;
        let alpha = commands.fill(t).map_or(255, |(_, a)| u32::from(a));
        cutscene::mark_fill(3, false, alpha as u8);
        let alpha = if t > end_frame << 12 {
            let fade = ((t - (end_frame << 12)) * 255 / (FADE_TICKS << 12)).min(255);
            alpha + (255 - alpha) * fade / 255
        } else {
            alpha
        };
        // Link's sleep clip runs from frame 0 (player cue 28), seen in the overhead still and the bed view alike.
        if let (Some(cs), Some(s)) = (cs.as_ref(), skm) {
            while stepped <= frame {
                cutscene::camera_step(cs, &mut spline, stepped);
                // Player cue 29 from frame 200 (`gLinkHouseIntroSleepCs`): he tosses and turns (`negaeri`, ANIM_WAKE).
                link_anim.set(if stepped < 200 { ANIM_SLEEP } else { ANIM_WAKE });
                link_anim.advance(s);
                stepped += 1;
            }
        }
        if alpha >= 255 {
            fb.clear(0, 0, 0);
        } else if let (true, Some(cs), Some(s)) = (frame >= 130, cs.as_ref(), skm) {
            draw_house_bed_view(fb, cs, s, &spline, frame, frac as i32, &link_anim, &root, link_pos, end_frame, navi_cs.draw_at(cs, frame, tick_frac), None);
            intro::screen_fill(false, alpha as u8);
        } else {
            // The original multiplies this picture by (1 - alpha)^2 (its black fill is drawn twice, `z_play.c` FILL_SCREEN_OPA
            // then XLU); the fill below is one half of that, so the picture carries what its half blend lacks.
            let left = 255 - alpha as u32;
            bg.draw_dimmed((256 * left * left / 65025).min(128) as u8);
            if let Some(s) = skm {
                draw_house_overhead(s, &link_anim, frac, &root, link_pos);
            }
            intro::screen_fill(false, alpha as u8);
        }
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::SLEEP_BG);
        intro::letterbox();
        script.draw();
        #[cfg(feature = "consolediag")]
        {
            diag::mark(diag::site::SLEEP_TEXT);
            diag::tick(frame, 0x34);
            diag::overlay();
        }
        frametime::pump_music();
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::SLEEP_PRESENT);
        crate::vbl::wait();
        fb.swap(); crate::hud::note_draw_target(&fb);
        telemetry::visual_frame();
        clock.presented();
        if frame > 30 && st.buttons.is_held(button::START) {
            skipped = true;
            break;
        }
    }
    vram_map::end_loan();
    // The wake-up beat and the title of the next loads set their own projection.
    scene::set_projection_plane(H_PROJ);
    room::set_proj_h(H_PROJ as i32);
    // Hold black through the loads that follow; a START skip says so.
    fb.clear(0, 0, 0);
    if skipped {
        loading_text::draw();
    } else {
        intro::letterbox();
    }
    crate::vbl::wait();
    fb.swap(); crate::hud::note_draw_target(&fb);
}

/// Link's House wake-up (`gLinkHouseIntroWakeUpCs`, CS_INDEX_0): Navi flies in and wakes Link. Four
/// text commands (frames 160, 250, 550, 570) hold the clock until each closes with A; the script
/// stops at frame 647 (`CS_MISC_STOP_CUTSCENE`). Skippable with START.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
#[optimize(size)]
fn play_links_house_wakeup_intro(
    fb: &mut FrameBuffer,
    bg: &bg::Background,
    skm: Option<&skeleton::Skm>,
    cs_blob: &[u8],
) {
    let Some(cs) = titlecam::TitleCam::new(cs_blob) else {
        return;
    };
    let (link_pos, link_yaw) = match cs.first_cue_pose() {
        Some((p, ry)) => (p, (ry as u16) >> 8),
        None => return,
    };
    let root = Mat3I16::rotate_y(link_yaw);
    let Some(commands) = cutscene::Commands::new(&LINKHOME_WAKEUP_SCRIPT.0) else { return };
    // Navi's four lines (0x1095, 0x1096, 0x1000, 0x1098) from the script's text command.
    let mut script = cs_text::Script::from_commands(&commands, prologue_message);
    let mut navi_cs = navi_cs::NaviCs::start(Some(&cs), 50);
    let mut spline = titlecam::SplineState::new();
    let mut link_anim = skeleton::AnimState::new(ANIM_SLEEP);
    // The wake-up view is camera setting PREREND_PIVOT: the room draws no JPEG, the VR box of the house is what stands behind Link.
    vram_map::begin_loan();
    scene_actors::calls::oot_hud_call_panorama_upload(panorama::OPENING_X, panorama::pixels(scene_runtime::SceneId::LinkHome));
    // Link's atlas: the nightmare riders and horses took the actor band of VRAM since it was last uploaded.
    if let Some(s) = skm {
        vram::upload_skm(s);
    }

    // The script's `CS_MISC_STOP_CUTSCENE` (frame 647) ends the beat.
    let end_frame = commands.stop_frame().map_or(647, u32::from);
    let opening_bank = skeleton::Skm::new(loader::load(CHUNK_LINK_OPENING).unwrap_or(&[]));
    // Retail is at full light by frame 10 (mean luma 78 at cs10 against 26 at cs0) and has no fade out.
    const FADE_IN: u32 = 8;

    let mut clock = pace::CutClock::hblank();
    let mut stepped = 0u32;
    let mut raw = 0u32;
    let mut held = !0; // a press that opened the beat does not count
    let mut edges = 0;
    loop {
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::WAKE_TOP);
        let (raw_now, frac) = clock.time();
        let st = read_pad();
        edges |= st.buttons.bits() & !held;
        held = st.buttons.bits();
        // A press waits for the next 20 Hz tick: frames can come faster than ticks.
        while raw < raw_now {
            raw += 1;
            script.tick(bind::message_advance(edges), bind::message_fill(edges));
            navi_cs.update(Some(&cs), script.frame);
            edges = 0;
        }
        let frame = script.frame;
        cs_mark(4, frame);
        if frame >= end_frame {
            break;
        }
        let (tick_frac, frac) = (frac, if script.holding() { 0 } else { frac });
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::WAKE_CLOCK);
        while stepped <= frame {
            cutscene::camera_step(&cs, &mut spline, stepped);
            if let Some(s) = skm {
                let anim = if stepped < 200 { ANIM_SLEEP } else if stepped < 320 { ANIM_WAKE } else { ANIM_IDLE };
                link_anim.set(anim);
                link_anim.advance(s);
            }
            stepped += 1;
        }
        // Player cues 30 and 31 (frames 320..580 and 580..645) play `clink_op3_okiagari` and `clink_op3_tatiagari` 1.5 clip frames per
        // cutscene frame (the clips run at 30 Hz, the cutscene at 20 Hz), held on their last frame (the turn-over before them is cue 29, `ANIM_WAKE`).
        let open_clip = match (&opening_bank, skm) {
            (Some(bank), Some(main)) => {
                let (in_bank, clip, q12) = wake_clip::select(frame, frac as u32, ANIM_SLEEP as usize, ANIM_WAKE as usize);
                Some((if in_bank { bank } else { main }, clip, q12))
            }
            _ => None,
        };
        telemetry::jit("wake", frame * 48 + ((frac as u32 * 48) >> 12));
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::WAKE_STEP);
        if let Some(s) = skm {
            draw_house_bed_view(fb, &cs, s, &spline, frame, frac, &link_anim, &root, link_pos, end_frame, navi_cs.draw_at(&cs, frame, tick_frac), open_clip);
        } else {
            bg.draw(fb);
        }
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::WAKE_BG);
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::WAKE_GLOW);
        if frame < FADE_IN {
            darken((255 * (FADE_IN - frame) / FADE_IN) as i32);
        }
        intro::letterbox();
        script.draw();
        #[cfg(feature = "consolediag")]
        {
            diag::mark(diag::site::WAKE_TEXT);
            diag::tick(frame, 0x35);
            diag::overlay();
        }

        frametime::pump_music();
        #[cfg(feature = "consolediag")]
        diag::mark(diag::site::WAKE_PRESENT);
        crate::vbl::wait();
        fb.swap(); crate::hud::note_draw_target(&fb);
        telemetry::visual_frame();
        clock.presented();

        if frame > 30 && st.buttons.is_held(button::START) {
            break;
        }
    }
    // The House read freezes both buffers for several seconds, with a
    // quiet flip in the middle. Keep the final view on a natural finish,
    // or clear on a skip. Put the note in both lower letterbox bars.
    for _ in 0..2 {
        if script.frame < end_frame { fb.clear(0, 0, 0); }
        loading_text::draw();
        crate::vbl::wait();
        fb.swap(); crate::hud::note_draw_target(&fb);
        telemetry::visual_frame();
    }
    vram_map::end_loan();
}

/// The Deku Tree's ending for the journeys: 0: the scene layer of the part playing (0: none); 1: its clock; 2: parts finished.
#[no_mangle]
#[link_section = ".bss.oot_pad"]
pub static mut OOT_ENDING_STATE: [i32; 3] = [0; 3];

/// Gate builds: the ambient colour (`r << 16 | g << 8 | b`) of the light the ending's script last set (`Ending::light`).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_ENDING_LIGHT: u32 = 0;

/// Gate builds: Farore's draws in Part7 (word 0: pictures with her aura and goddess; word 1: light-shower draws).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_ENDING_FARORE: [u32; 2] = [0; 2];

/// Gate builds: the ending's other placed actors. Word 0: the arrival layer's Door_Warp1 `WARP_DESTINATION` after its init (0: not
/// placed or not yet started; 1: killed by its init, as on the N64; 2: alive); word 1: Part9's Demo_Effect light drawn (pictures);
/// word 2: its last drawn scale (Q12).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_ENDING_FX: [u32; 3] = [0; 3];

/// Gate builds: Link's arrival from the blue warp (`ending::Descent`). Word 0: the height he started at (units); word 1: his height
/// when his cue took him over (on the ground); word 2: Part1's clock then; word 3: the last clip frame drawn while he floated and
/// landed (gPlayerAnim_link_okarina_warp_goal, 44 at its end).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_ENDING_DESCENT: [i32; 4] = [0; 4];

/// Where the blue warp's arrival sets Link down (`ending::arrival` of layer 5's own spawn list), for the Sword image: resident, out of line.
#[inline(never)]
fn ending_arrival_spawn() -> Option<([i32; 3], i16, u16)> {
    ending::arrival(ENDING_ARRIVAL_SPAWNS)
}

/// Before the part's tick: once ENTR_KOKIRI_FOREST_11 has loaded the scene again the ending is over (resident, below); otherwise the
/// part's sounds, commands and lights in the Villager owner ([`ending_listen_play`], the `VILLAGER_ENDING_LISTEN` root).
#[inline(never)]
#[optimize(size)]
fn ending_listen(code: &mut scene_actors::consumer::Consumer, ending: &mut Option<ending::Ending>) {
    let Some(e) = ending.as_mut() else { return };
    if e.leaving.is_some_and(|handoffs| handoffs != scene_handoffs()) {
        *ending = None;
        // No part plays any more: the journeys' word says so (it kept Part9's layer, 6, after the reload).
        unsafe { OOT_ENDING_STATE[0] = 0; }
        cutscene::rumble_off();
        return;
    }
    scoped_actor!(code,Villager,VILLAGER_ENDING_LISTEN,oot_villager_call_ending_listen(e));
    story_run(code, e, None);
}

/// A creation scene's own actors (story.rs, the Story owner, installed there only): their tick (`view` none) or their draw.
#[inline(never)]
fn story_run(code: &mut scene_actors::consumer::Consumer, e: &ending::Ending, view: Option<(&Mat3I16, &[i32; 3])>) {
    if code.contains(scene_actors::admission::Scene::Story) { scoped_actor!(code,Story,STORY_RUN,oot_story_call_run(e,view)); }
}

/// The part's tick prologue, in the Villager owner (installed in Kokiri Forest whenever the ending plays): the frame's commands. The script's music and rumble act through `cutscene::events` (each on `curFrame == startFrame`;
/// NA_BGM_DEKU_TREE_CS and NA_BGM_SPIRITUAL_STONE by `music::play_sequence`), `CS_MISC_DEKU_TREE_DEATH` sounds `NA_SE_EV_DEKU_DEATH`,
/// and the scene's lights follow the script's `CS_CMD_LIGHT_SETTING`s against the layer's own list (`Ending::light`). Once
/// ENTR_KOKIRI_FOREST_11 has loaded the scene again the ending is over: its scripts went with the old kit, so it is dropped before
/// anything reads them (and a rumble still running stops, `Rumble_Reset`).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
pub(crate) fn ending_listen_play(e: &mut ending::Ending) {
    #[cfg(feature = "gatelock")]
    if let Some(alive) = e.warp {
        unsafe { OOT_ENDING_FX[0] = 1 + u32::from(alive); }
    }
    #[cfg(feature = "gatelock")]
    unsafe {
        if let Some(d) = e.descent.as_ref() {
            OOT_ENDING_DESCENT[0] = d.start_y;
            OOT_ENDING_DESCENT[3] = OOT_ENDING_DESCENT[3].max((d.time >> 12) as i32);
        }
        if let Some((y, frame)) = e.landed {
            OOT_ENDING_DESCENT[1] = y;
            OOT_ENDING_DESCENT[2] = frame as i32;
        }
    }
    if e.death_cry_due() {
        sfx::play_id(0x288E);
    }
    // Part9: the light's white-out (Demo_Effect's DEMO_EFFECT_LIGHT plays NA_SE_EV_WHITE_OUT at curFrame 197), and the Emerald's hum
    // held while its cue is not id 1, no cue counting (DemoEffect_PlayJewelSfx, NA_SE_EV_SPIRIT_STONE).
    if e.kokiri_layer() == 6 {
        if e.acted <= ending::WHITE_OUT_FRAME && e.play.frame >= ending::WHITE_OUT_FRAME {
            sfx::play_id(0x2846);
        }
        if e.play.actor_cue(1).is_none_or(|(_, _, id, _, _)| id != 1) {
            sfx::play_id(0x286E);
        }
        // The death cry's own set, read over the white-out's and the hum's once the hum has ended (the Emerald's cue id 1 by frame
        // 697, its held voice let go 120 updates later) and before the cry at 783: both halves do not fit beside the forest's music.
        if ending::death_bank_due(e.acted, e.play.frame) {
            music::cut_now(music::CUT_PART9B);
        }
    }
    // Farore's flight held while she is drawn (NA_SE_EV_GOD_FLYING), and her dash on cue id 3 (NA_SE_IT_DM_FLYING_GOD_DASH).
    if let Some(f) = ending::farore(&e.play, e.kokiri_layer()) {
        sfx::play_id(0x288B);
        if f.dash && e.acted <= e.play.frame {
            sfx::play_id(0x1841);
            sfx::play_id(0x6403); // DemoEffect_UpdateGodLgtFarore starts her magic with the dash.
        }
    }
    let frame = e.play.frame;
    cutscene::events(&e.play.script.commands, &mut e.acted, frame, ending::CS_BEAT);
    if let Some(s) = e.light(NEW_GAME_DAY_TIME) {
        room::set_fog(s.fog_color, s.fog_near as i32, s.z_far as i32);
        unsafe { ENDING_BACKDROP = s.fog_color; }
        room::set_env_lights(s.ambient, s.light1_dir, s.light1_color, s.light2_dir, s.light2_color);
        #[cfg(feature = "gatelock")]
        unsafe { OOT_ENDING_LIGHT = u32::from(s.ambient.0) << 16 | u32::from(s.ambient.1) << 8 | u32::from(s.ambient.2) };
    }
}

/// The part's skybox over its fog fill (`Skybox_Draw` at the eye, `ending::Ending::sky`), turned about y by the sky's own rotation.
/// `Ending::sky` is `Fill` (nothing drawn) unless the part's scene is the cutscene map or Death Mountain Trail, or its skybox is the
/// cutscene map's: all creation-story scenes, which install the Story owner (scene_change.rs, `layout.rs` row 15). So the work lives
/// in that image ([`ending_sky_play`], the `STORY_SKY` root) and Kokiri Forest's parts, without the owner, draw no sky as before.
#[inline(never)]
#[optimize(size)]
fn ending_sky(code: &mut scene_actors::consumer::Consumer, e: &ending::Ending, cam_r: &Mat3I16, cam_t: &[i32; 3]) {
    if code.contains(scene_actors::admission::Scene::Story) { scoped_actor!(code,Story,STORY_SKY,oot_story_call_sky(e,cam_r,cam_t)); }
}

/// [`ending_sky`]'s work, in the Story owner (the `STORY_SKY` root).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_story.text")]
pub(crate) fn ending_sky_play(e: &ending::Ending, cam_r: &Mat3I16) {
    match e.sky(NEW_GAME_DAY_TIME) {
        ending::Sky::Normal { a, b, blend, rot } => skybox::draw(&cam_r.mul(&skeleton::rot_y16(rot)), usize::from(a), usize::from(b), blend),
        ending::Sky::Holy { blend, rot } => skybox::draw_faces::<6>(&cam_r.mul(&skeleton::rot_y16(rot)), 4, 5, blend),
        ending::Sky::Fill => {}
    }
}

/// A creation-story scene's sky (`ending::PART_SKY` of its bundle, `gameplay_objects::ending_views`): uploaded into the actor band as
/// its part starts (`ending_update`).
pub(crate) static mut ENDING_SKY: Option<&'static [u8]> = None;

/// The fog colour of the light the ending's part has the scene in (`ending_listen`): the screen behind the room while a part plays. The
/// parts' scenes draw a skybox the port does not have (the cutscene map, Gerudo Valley, Death Mountain Trail) or none (Kokiri Forest's
/// 0x1D fills with the fog colour), so the fog colour stands in for both.
static mut ENDING_BACKDROP: (u8, u8, u8) = (0, 0, 0);

/// The part's screen fill over the frame (`CutsceneCmd_Transition`, Part9's gray flash): gray as the white fade draws it (160, 160,
/// 160), black as the black fade, the others as a fill of their colour.
#[inline(never)]
#[optimize(size)]
fn ending_fill(code: &mut scene_actors::consumer::Consumer, ending: Option<&ending::Ending>, farewell: Option<&farewell::Farewell>) -> Option<(scene_runtime::Fade, u8)> {
    if (ending.is_none() && farewell.is_none()) || !code.contains(scene_actors::admission::Scene::Player) { return None; }
    scoped_actor!(code,Player,PLAYER_ENDING_FILL,oot_player_call_ending_fill(ending,farewell))
}

/// [`ending_fill`]'s work, in the Player owner (the `PLAYER_ENDING_FILL` root).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
pub(crate) fn ending_fill_play(ending: Option<&ending::Ending>, farewell: Option<&farewell::Farewell>) -> Option<(scene_runtime::Fade, u8)> {
    // One inlined copy of the transition walk: the script and clock are picked first (`Ending::fill` is the same call).
    let (play, beat) = match (ending, farewell) {
        (Some(e), _) => (&e.play, ending::CS_BEAT),
        (None, Some(f)) => (&f.play, farewell::CS_BEAT),
        _ => return None,
    };
    let (color, alpha) = play.script.commands.fill(play.frame << 12).filter(|f| f.1 != 0)?;
    cutscene::mark_fill(beat, color == cutscene::FillColor::Gray, alpha);
    let fade = match color {
        cutscene::FillColor::Gray => scene_runtime::Fade::White,
        cutscene::FillColor::Black => scene_runtime::Fade::Black,
        cutscene::FillColor::Blue => scene_runtime::Fade::Fill(0, 0, 255),
        cutscene::FillColor::Red => scene_runtime::Fade::Fill(255, 0, 0),
        cutscene::FillColor::Green => scene_runtime::Fade::Fill(0, 255, 0),
    };
    Some((fade, alpha))
}

/// The ending's Demo_Effect actors over the frame: the Kokiri Emerald (`DemoEffect_DrawJewel`, ending::emerald: on its edge, spinning,
/// at a tenth of its size) and, in Part7, Farore (`DemoEffect_DrawGodLgt`: the aura at actor scale 2.4 drawn as light, additive; the
/// goddess turned about the aura's axis, stood on it (`Matrix_RotateX(M_PI / 2)`), 140 down it and at 0.03 more) with her light showers
/// (`DemoEffect_DrawLgtShower`, each fading by its alpha); in Part9, the green light on the treetop (`DemoEffect_DrawLightEffect`).
#[inline(never)]
#[optimize(size)]
fn ending_effects_draw(code: &mut scene_actors::consumer::Consumer, e: &ending::Ending, objects: &gameplay_objects::Models, cr: &Mat3I16, ct: [i32; 3]) {
    if e.scene == ending::SCENE_KOKIRI && code.contains(scene_actors::admission::Scene::Villager) {
        scoped_actor!(code,Villager,VILLAGER_ENDING_EFFECTS_DRAW,oot_villager_call_ending_effects_draw(e,objects,cr,ct));
    }
    story_run(code, e, Some((cr, &ct)));
}

/// [`ending_effects_draw`]'s work, in the Villager owner (the `VILLAGER_ENDING_EFFECTS_DRAW` root).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
pub(crate) fn ending_effects_draw_play(e: &ending::Ending, objects: &gameplay_objects::Models, cr: &Mat3I16, ct: [i32; 3]) {
    if let (Some((pos, yaw)), Some(model)) = (ending::emerald(&e.play), objects.reward.as_ref()) {
        // The gem's translucent tris add their colour (its bake, `oot-extract` dl.rs, is colour times alpha); the setting is opaque.
        room::set_additive(true);
        // Segment 9's two-tile scroll (Gfx_TwoTexScroll) is the gem's composite (`texanim`), each tile at its own rate. Without room
        // for it the frame-0 bake moves by tile 0's scroll alone: `frames * 4` across and `-frames * 2` down, in quarter texels.
        let slots = vram::actor_model_slots(vram::ACTOR_MODEL_REWARD);
        let frames = e.play.frame;
        let scroll = if texanim::actor_live(slots) { (0, 0) } else { (frames as u8, ((frames >> 1) as u8).wrapping_neg()) };
        room::render_actor_reflected_pitched(model, slots, cr, ct, pos, yaw, 0x4000, 410, scroll);
        room::set_additive(false);
    }
    let Some([aura, body, shower, flash]) = objects.goddess.as_ref() else { return };
    room::set_additive(true);
    // Part9's light (DemoEffect_DrawLightEffect): the flash billboarded (`play->billboardMtxF`, the camera's rotation undone), turned
    // `light.rotation` degrees about the view axis, then again turned the other way, at the actor's scale, drawn as light.
    if let Some((pos, scale, turn)) = e.light.and_then(|l| l.draw()) {
        let mut facing = *cr;
        for (i, row) in facing.m.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = cr.m[j][i];
            }
        }
        for t in [turn, turn.wrapping_neg()] {
            let mut model = facing.mul(&skeleton::rot_z16(t));
            for row in model.m.iter_mut() {
                for v in row.iter_mut() {
                    *v = ((i32::from(*v) * scale) >> 12) as i16;
                }
            }
            room::render_actor_rotated(flash, vram::actor_model_slots(vram::ENDING_SET), cr, ct, pos, &model);
        }
        #[cfg(feature = "gatelock")]
        unsafe { OOT_ENDING_FX[1] += 1; OOT_ENDING_FX[2] = scale as u32; }
    }
    if let Some(f) = ending::farore(&e.play, e.kokiri_layer()) {
        // 2.4 in Q12.
        room::render_actor(aura, vram::actor_model_slots(vram::ENDING_SET), cr, ct, f.pos, f.yaw, 9830);
        let model = skeleton::rot_y16(f.yaw).mul(&skeleton::rot_z16(f.turn)).mul(&skeleton::rot_x16(0x4000));
        let at = core::array::from_fn(|axis| f.pos[axis] - ((i32::from(model.m[axis][1]) * 336) >> 12));
        let mut scaled = model;
        for row in scaled.m.iter_mut() {
            for v in row.iter_mut() {
                // 2.4 * 0.03 in Q12.
                *v = ((i32::from(*v) * 295) >> 12) as i16;
            }
        }
        room::render_actor_rotated(body, vram::actor_model_slots(vram::ENDING_BODY_SET), cr, ct, at, &scaled);
        #[cfg(feature = "gatelock")]
        unsafe { OOT_ENDING_FARORE[0] += 1 };
    }
    for (pos, alpha, xz, y) in ending::showers(&e.play, e.kokiri_layer()).into_iter().flatten() {
        let k = ((u32::from(alpha) * 128 + 127) / 255) as u8;
        room::set_model_tint((k, k, k));
        room::render_actor_axes(shower, vram::actor_model_slots(vram::ENDING_SET), cr, ct, pos, 0, [xz, y, xz], 0);
        #[cfg(feature = "gatelock")]
        unsafe { OOT_ENDING_FARORE[1] += 1 };
    }
    room::set_model_tint((128, 128, 128));
    room::set_additive(false);
}

/// Scene loads so far (`OOT_SCENE_HANDOFFS`), for the Camera image: resident, out of line.
#[inline(never)]
fn scene_handoffs() -> u32 {
    unsafe { OOT_SCENE_HANDOFFS }
}

/// A box the ending opened: as any other, and a choice line's answer opens the line the script names for it (`CutsceneCmd_Text`,
/// `Message_ContinueTextbox(altTextId)`), or closes the box and lets the clock go on. In the Player image (the `PLAYER_ENDING_DIALOGUE`
/// root), installed wherever the ending or the farewell plays.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
pub(crate) fn ending_dialogue(e: &cutscene::Play, dialogue: &mut message::Dialogue<'_>, advance: bool, fill: bool, stick_y: i32,
    choices: &mut message::ChoiceInput, objects: &gameplay_objects::Models) -> message::Update {
    match dialogue.update_owned(advance, fill, stick_y, choices) {
        message::Update::Choice(choice) => match e.script.commands.answer(dialogue.message.text_id, choice).and_then(|id| text_pack::message(objects.texts, id)) {
            Some(m) => { *dialogue = message::Dialogue::new(m); message::Update::Active }
            None => message::Update::Closed,
        },
        update => update,
    }
}

/// The Deku Tree's ending, one tick, in the Villager owner (the `VILLAGER_ENDING` root, installed with the Forest kit). `start`: the blue warp's arrival is waiting, so
/// Part1 (scene layer 5) starts. The part's clock runs (a text command opens its box from the kit's text pack; Link's pose goes in for
/// the player-relative shots); once its destination frame comes and no box is up, the next Kokiri part starts at once (the letterbox
/// stays). After the last one it returns true once: the caller starts ENTR_KOKIRI_FOREST_11's transition, and the part holds its last
/// frame under the fade until the scene load ends it ([`ending_listen`]).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
pub(crate) fn ending_update(ending: &mut Option<ending::Ending>, msg: &mut Option<message::Dialogue<'_>>, objects: &gameplay_objects::Models,
    _cam: &mut followcam::FollowCam, link: &mut player::Player, col: Option<&collision::Col>, start: bool) -> bool {
    if start && ending.is_none() {
        // Created here, played from the next tick on: its frame 0 is heard first (ending_listen). A creation-story part plays its
        // destination's layer from the bundle its scene load read (ending_views).
        let hop = unsafe { ENDING_HOP.take() };
        *ending = objects.ending_scripts.as_ref().and_then(|blobs| ending::Ending::start(hop.map_or(ending::ARRIVAL_LAYER, |h| h.layer), blobs));
        if let (Some(e), Some(h)) = (ending.as_mut(), hop) {
            e.scene = h.scene;
            if let Some(sky) = unsafe { ENDING_SKY.take() } { skybox::upload(sky); }
            // Part9's own sounds (the death cry, the white-out, the Emerald) replace the forest cutscene set as it starts, and Part7 reads
            // the ending's again (Farore); the creation story's parts outside Kokiri Forest read theirs as they start (story.rs).
            if e.scene == ending::SCENE_KOKIRI { music::cut_now(if e.layer == 6 { music::CUT_PART9 } else { music::CUT_ENDING }); }
            return false;
        }
        // DoorWarp1_Init of the arrival layer's Door_Warp1: room actors spawn on the first update, with Link where the arrival set him down.
        if let Some(e) = ending.as_mut() {
            e.warp = ending_arrival_spawn().and_then(|(pos, _, params)| ending::arrival_warp(e.actors, pos, params));
            // Player_StartMode_BlueWarp (the spawn's start mode 2): Link starts 800 up and floats down before his cue takes him.
            e.descent = Some(ending::Descent::start(link));
            e.play.player_own_action = true;
        }
        return false;
    }
    let Some(e) = ending.as_mut() else { return false };
    if let Some(d) = e.descent.as_mut() {
        // Player_Action_BlueWarpArrive after this update's player code (the player phase moved him with no cue).
        let step = d.step(link, e.play.script.camera.player_command(e.play.frame));
        if step == ending::DescentStep::Landed {
            // Player_PlayLandingSfx: NA_SE_PL_LAND with the floor's offset (silent where the area's bank has no landing).
            let floor = link.floor_poly.zip(col).map_or(0, |(poly, col)| col.surface(poly).sfx_offset() as u16);
            sfx::play_if_held(player::SFX_LAND + floor);
        } else if step == ending::DescentStep::Done {
            // Player_StartCsAction: the script's player cue takes him from here (cue 5, PLAYER_CSACTION_8).
            e.descent = None;
            e.play.player_own_action = false;
            e.landed = Some((link.pos_units()[1], e.play.frame));
        }
        link.action = player::Action::Cutscene;
    }
    e.play.player = (link.pos_units(), link.yaw);
    if let Some(id) = e.play.tick(msg.is_some()) {
        *msg = text_pack::message(objects.texts, id).map(message::Dialogue::new);
    }
    e.light_tick();
    // The journeys' word: the part playing, held from the moment it leaves (a destination clears it: no part until the next starts).
    if e.leaving.is_none() { unsafe { OOT_ENDING_STATE[0] = i32::from(e.layer); OOT_ENDING_STATE[1] = e.play.frame as i32; } }
    // CutsceneCmd_Destination acts at its frame whatever box is up (a text past it is not waited for: the scene load's Play_Init
    // closes it, scene_change). Play's own return (Part9's last line) still waits for the box, as the journeys have it.
    let Some(next) = e.next().filter(|n| msg.is_none() || matches!(n, ending::Next::Scene(_))) else { return false };
    if e.leaving.is_some() { return false; }
    // Every destination is a scene load: the part holds its last frame under the transition until the load ends it (ending_listen).
    e.leaving = Some(scene_handoffs());
    unsafe {
        OOT_ENDING_STATE[2] += 1;
        ENDING_NEXT = if let ending::Next::Scene(h) = next { Some(h) } else { None };
        if ENDING_NEXT.is_some() { OOT_ENDING_STATE[0] = 0; }
    }
    link.speed_xz = 0;
    true
}

/// A destination of the ending's story (`CutsceneCmd_Destination`, `ending::HOPS`): its entrance's scene with Link at the layer's own
/// spawn, built from nothing even when it is the scene already loaded (`Play_Init`, scene_change::RELOAD), the part waiting for it
/// (`ENDING_HOP`). `TRANS_TYPE_FILL_WHITE` is the grey fill the white fade draws, `TRANS_TYPE_FILL_BROWN` a fill of its colour; the
/// one `TRANS_TYPE_INSTANT` (Part8 to Part9) leaves under Part8's own grey flash, so it takes the grey fill too.
#[inline(never)]
#[optimize(size)]
fn ending_hop(hop: ending::Hop) -> Option<scene_runtime::Transition> {
    use scene_runtime::Fade;
    // ENTR_KOKIRI_FOREST_0's table row is spawn 0; the cutscene layers' own spawns stand in room 1, as the warp's arrival does.
    let row = if hop.scene == ending::SCENE_KOKIRI { scene_runtime::KOKIRI_FROM_WARP } else { scene_runtime::entrance(hop.entrance)? };
    let (pos, yaw, params) = ending::hop_spawn(ENDING_SPAWNS, &hop)?;
    unsafe {
        scene_change::START_POSE = Some((pos, yaw));
        scene_change::START_PARAMS = Some(params);
        scene_change::RELOAD = true;
        ENDING_PENDING = true;
        ENDING_HOP = Some(hop);
    }
    let fade = match hop.fade {
        ending::HopFade::Black => Fade::Black,
        ending::HopFade::FillBrown => Fade::Fill(170, 160, 150),
        ending::HopFade::FillWhite | ending::HopFade::Instant => Fade::White,
    };
    Some(scene_runtime::Transition::new(scene_runtime::Entrance { fade, title: false, ..row }))
}

/// The farewell test hook (`farewelltest` builds, tests/journey-saria-farewell.toml): once Kokiri gameplay is live, the state the Deku
/// Tree's ending leaves (EVENTCHKINF 07 and 09, the Kokiri Emerald) and the bridge exit's own entrance, ENTR_LOST_WOODS_9 (the Kokiri
/// Forest exit polygon onto the bridge), through the real scene change: the trigger there starts the farewell.
#[cfg(feature = "farewelltest")]
#[inline(never)]
fn farewell_test(phase: &mut u8, frame: u32, scene: scene_runtime::SceneId, save: &mut save::SaveContext, exit: &mut Option<scene_runtime::Transition>) {
    if *phase == 0 && frame >= 30 && scene == scene_runtime::SceneId::Kokiri && exit.is_none() {
        let _ = save.set_event_check(0x07, true);
        let _ = save.set_event_check(0x09, true);
        save.inventory.quest_items |= 1 << 18;
        // Diagnostic: the Kokiri Sword on B, as the route has it when free play ends.
        #[cfg(feature = "ocadiag")] { save.equipment.button_items[0] = 0x3B; save.equipment.current = (save.equipment.current & !0xF) | 1; save.inventory.owned_equipment |= 1; }
        *exit = scene_runtime::entrance(farewell::BRIDGE_ENTRANCE).map(scene_runtime::Transition::new);
        *phase = 1;
    }
}

/// Saria's farewell, resident: once Lost Woods gameplay is live with the farewell waiting it starts (`Cutscene_HandleConditionalTriggers`
/// set it up at the scene change), each tick runs it in the Villager owner, and its destination starts ENTR_HYRULE_FIELD_3's transition.
#[inline(never)]
#[optimize(size)]
fn farewell_step(code: &mut scene_actors::consumer::Consumer, f: &mut Option<farewell::Farewell>, msg: &mut Option<message::Dialogue<'static>>,
    objects: &gameplay_objects::Models, link: &mut player::Player, scene: scene_runtime::SceneId, exit: &mut Option<scene_runtime::Transition>) {
    let start = scene == scene_runtime::SceneId::LostWoods && exit.is_none() && unsafe { scene_change::FAREWELL_PENDING };
    if !start && f.is_none() {
        return;
    }
    if start { unsafe { scene_change::FAREWELL_PENDING = false; } }
    let leave = scoped_actor!(code,Villager,VILLAGER_FAREWELL,oot_villager_call_farewell(f,msg,objects,link,start));
    // CS_DEST_HYRULE_FIELD_FROM_FAIRY_OCARINA (CutsceneCmd_Destination): ENTR_HYRULE_FIELD_3 with TRANS_TYPE_FADE_BLACK, a scene load as any exit.
    if leave && exit.is_none() {
        *exit = scene_runtime::entrance(farewell::EXIT_ENTRANCE).map(scene_runtime::Transition::new);
        // The play sounds come back with the next forest music.
        music::set_cut(music::CUT_OFF);
    }
}

/// Saria's farewell on the bridge, one tick, in the Villager owner (the `VILLAGER_FAREWELL` root, beside the ending: the script player of
/// `cutscene.rs` is linked there). `start`: the farewell waits and Lost Woods gameplay is live, so `gLostWoodsFairyOcarinaCs` starts
/// from the kit's bundle. The clock runs (its text commands open boxes from the kit's text pack, its music acts through
/// `cutscene::events`), Saria takes her channel-1 cues (`DemoSa_CsBridge_CheckNextAction`, farewell::Bridge). Once the clock reaches
/// `CS_DEST_HYRULE_FIELD_FROM_FAIRY_OCARINA` and no box is up, it returns true once: the caller starts ENTR_HYRULE_FIELD_3's
/// transition (`CutsceneCmd_Destination`, black fade) and the script holds its last frame under the fade until the load ends it.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
pub(crate) fn farewell_update(f: &mut Option<farewell::Farewell>, msg: &mut Option<message::Dialogue<'_>>, objects: &gameplay_objects::Models,
    link: &mut player::Player, start: bool) -> bool {
    if start && f.is_none() {
        *f = objects.farewell.and_then(|(otcm, bytes, saria)| cutscene::Script::new(otcm, bytes).map(|s| farewell::Farewell::new(cutscene::Play::start(s), saria, vbl::count())));
        return false;
    }
    let Some(s) = f.as_mut() else { return false };
    if s.leaving.is_some_and(|handoffs| handoffs != scene_handoffs()) {
        *f = None;
        cutscene::rumble_off();
        return false;
    }
    s.play.player = (link.pos_units(), link.yaw);
    let frame = s.play.frame;
    cutscene::events(&s.play.script.commands, &mut s.acted, frame, farewell::CS_BEAT);
    if let Some(id) = s.play.tick(msg.is_some()) {
        *msg = text_pack::message(objects.texts, id).map(message::Dialogue::new);
    }
    s.fairy_tick();
    let cue = s.play.script.camera.actor_command(1, s.play.frame).map(|c| (c.id, c.from, c.yaw));
    let saria = unsafe { (*core::ptr::addr_of!(gameplay_objects::SARIA)).as_ref() };
    s.saria.update(cue, |clip| saria.and_then(|m| m.anims().get(usize::from(clip))).map_or(1, |a| u32::from(a.frame_count)));
    #[cfg(any(feature = "gatelock", feature = "csview"))]
    unsafe { OOT_FAREWELL = [s.play.frame, s.saria.action as u32, u32::from(s.saria.alpha()), s.saria.clip as u32]; }
    if msg.is_some() || s.leaving.is_some() || farewell::next(&s.play.script.commands, s.play.frame).is_none() {
        return false;
    }
    if let Some((dest, at)) = s.play.script.commands.destination() { cutscene::mark_destination(farewell::CS_BEAT, dest, u32::from(at)); }
    s.leaving = Some(scene_handoffs());
    link.speed_xz = 0;
    true
}

/// Gate builds: the farewell at its last tick: the script's clock, Saria's action (farewell::Saria as its index), her alpha and clip.
#[cfg(any(feature = "gatelock", feature = "csview"))]
#[no_mangle]
pub static mut OOT_FAREWELL: [u32; 4] = [0; 4];

/// Saria and the Fairy Ocarina over the farewell: Saria (Demo_Sa, `DemoSa_DrawOpa`/`_DrawXlu`) posed in her bridge clip where her cue
/// put her, drawn once her fade reaches the villagers' draw alpha (the port has no translucent skeleton), with her circle shadow; the
/// ocarina (`GID_OCARINA_FAIRY`, `GetItem_DrawOpa0Xlu1`) in Link's raised hands while the script's text 0x004A is up (`Player_DrawGetItem`).
#[inline(never)]
#[optimize(size)]
fn farewell_draw(code: &mut scene_actors::consumer::Consumer, f: &farewell::Farewell, objects: &gameplay_objects::Models, link: &player::Player, msg: Option<&message::Dialogue<'_>>, col: Option<&collision::Col>,
    cr: &Mat3I16, ct: [i32; 3]) {
    if code.contains(scene_actors::admission::Scene::Player) {
        let _ = (objects, link, msg);
        scoped_actor!(code,Player,PLAYER_FAREWELL_DRAW,oot_player_call_farewell_draw(f,col,cr,ct));
    }
}

/// [`farewell_draw`]'s work, in the Player owner (the `PLAYER_FAREWELL_DRAW` root).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
pub(crate) fn farewell_draw_play(f: &farewell::Farewell, col: Option<&collision::Col>, cr: &Mat3I16, ct: [i32; 3]) {
    if f.saria.alpha() >= villager::DRAW_ALPHA {
        if let Some(model) = unsafe { (*core::ptr::addr_of!(gameplay_objects::SARIA)).as_ref() } {
            unsafe {
                let mut scratch = [0; farewell::BRIDGE_JOINTS];
                let Some(joints) = f.saria.joints(model, &mut scratch) else { return };
                if !POSE.compute_joint_table(model, joints, &skeleton::rot_y16(f.saria.yaw)) { return; }
                (*core::ptr::addr_of_mut!(vram::SARIA_FACE)).show(model, f.saria.face());
                room::render_skeleton_hidden(model, &POSE, vram::saria_slots(), cr, ct, f.saria.pos, f.saria.hidden_limbs());
            }
            room::fx::queue_circle_shadow(col, f.saria.pos);
        }
    }
}

/// Link's right hand holding the Fairy Ocarina (`gLinkChildRightHandHoldingFairyOcarinaNearDL`, the farewell's reward model) at the
/// posed right hand limb, in its place: the display list's vertices are in that limb's space (model units, 1/100 of a world unit).
#[inline(never)]
#[optimize(size)]
fn farewell_hand(code: &mut scene_actors::consumer::Consumer, hand: &prm::Prm<'_>, origin: [i32; 3], cr: &Mat3I16, ct: [i32; 3]) {
    if code.contains(scene_actors::admission::Scene::Player) {
        scoped_actor!(code,Player,PLAYER_FAREWELL_HAND,oot_player_call_farewell_hand(hand,origin,cr,ct));
    }
}

/// [`farewell_hand`]'s work, in the Player owner (the `PLAYER_FAREWELL_HAND` root).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
pub(crate) fn farewell_hand_play(hand: &prm::Prm<'_>, origin: [i32; 3], cr: &Mat3I16, ct: [i32; 3]) {
    let (pos, rot) = unsafe { (LINK_POSE.pos[PLAYER_LIMB_R_HAND], LINK_POSE.rot[PLAYER_LIMB_R_HAND].m) };
    let place = [0, 1, 2].map(|k| origin[k] + pos[k] / 100);
    let model = Mat3I16 { m: rot.map(|row| row.map(|v| ((i32::from(v) * 41) >> 12) as i16)) };
    room::render_actor_rotated(hand, vram::actor_model_slots(vram::ACTOR_MODEL_REWARD), cr, ct, place, &model);
    scene::load_rotation(cr);
    scene::load_translation(Vec3I32::new(ct[0], ct[1], ct[2]));
}

/// Saria's fairy (`farewell::Farewell::fairy`), as a Kokiri's (`EnElf_Draw` with `FAIRY_KOKIRI`): the white core and its halo, pulsing
/// with its update count (`villager::fairy_glow`), into this frame's fairy queue.
#[inline(never)]
#[optimize(size)]
fn farewell_fairy(code: &mut scene_actors::consumer::Consumer, f: &farewell::Farewell) {
    if code.contains(scene_actors::admission::Scene::Player) {
        scoped_actor!(code,Player,PLAYER_FAREWELL_FAIRY,oot_player_call_farewell_fairy(f));
    }
}

/// [`farewell_fairy`]'s work, in the Player owner (the `PLAYER_FAREWELL_FAIRY` root).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
pub(crate) fn farewell_fairy_play(f: &farewell::Farewell) {
    let timer = f.fairy_timer;
    let pulse = fixed::ONE + (fixed::sin((timer as u16).wrapping_mul(0x1000) as i16) * 410 >> 12);
    let env = (timer * 50) & 0x1FF;
    let env = if env > 255 { 511 - env } else { env };
    let halo = |c: u8| (u32::from(c) * env / 255) as u8;
    let outer = f.fairy_outer;
    room::fx::clear_fairies();
    room::fx::queue_fairy(f.fairy.units(), pulse, (255, 255, 255), (halo(outer[0]), halo(outer[1]), halo(outer[2])), timer);
    room::fx::show_fairies();
}

/// `EnSa`'s `stepTimer`: updates to her greeting walk's next footstep.
static mut SARIA_STEP: u8 = 0;

/// Saria's greeting, one tick, in the Villager owner (the `VILLAGER_GREETING` root, installed with the Forest kit). `start`: `EnSa_Init`'s condition holds, so a
/// greeting starts when none plays and no box is up. The script's clock runs (a text command opens its box from the kit's text
/// pack) and her actor cue walks her (`EnSa_HandleCutscene`: actor cue 1 by velocity, whatever Link's distance). At its stop
/// (`EnSa_BecomeIdle`) Saria goes back to her placement, INFTABLE_SARIA_GREETED_LINK is set, and the gameplay camera's view returns.
/// The slot also plays Hyrule Field's first-arrival pan (field.rs, `field::PENDING` at the start): no cues or text; `CS_MISC_SHOW_TITLE_CARD` starts the place-name card.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_villager.text")]
pub(crate) fn greeting_update(greeting: &mut Option<cutscene::Play<'static>>, msg: &mut Option<message::Dialogue<'_>>, objects: &gameplay_objects::Models,
    actor_world: &mut actors::ActorSystem, oact: Option<&actors::Oact>, save: &mut save::SaveContext, cam: &mut followcam::FollowCam,
    link: &mut player::Player, start: bool) {
    if start && greeting.is_none() && msg.is_none() {
        let pan = unsafe { core::mem::take(&mut field::PENDING) }.then(|| objects.field_intro.as_ref().map(|f| f.pan)).flatten(); unsafe { field::PAN = field::Pan::new(pan.is_some()); }
        *greeting = match pan { Some((otcm, bytes)) => cutscene::Script::new(otcm, bytes), None => cutscene::Script::new(SARIA_GREETING_CS_BLOB, SARIA_GREETING_SCRIPT_BLOB) }.map(cutscene::Play::start);
    }
    let mut timer = unsafe { field::PAN };
    let pan = timer.active(); unsafe { actors::SARIA_CUE = greeting.is_some() && !pan; }
    let Some(g) = greeting.as_mut() else { return };
    if pan && field::title_card_at(&g.script.commands, g.frame) { place_name::place_start(true); #[cfg(feature = "gatelock")] unsafe { field::OOT_FIELD[2] = g.frame; } }
    if let Some(id) = g.tick(msg.is_some()) { *msg = text_pack::message(objects.texts, id).map(message::Dialogue::new); }
    let finished = timer.finished(g.stopped);
    unsafe { field::PAN = timer; }
    #[cfg(feature = "gatelock")] unsafe { if pan { field::OOT_FIELD[0] = g.frame; field::OOT_FIELD[1] = if finished { 2 } else { 1 }; } }
    if let (false, Some((pos, yaw, cue))) = (pan, g.actor_walk(1)) {
        actor_world.place_npc(actors::EN_SA, pos, yaw, ko_text::saria_cue_clip(cue));
        // EnSa_HandleCutscene: on cue 3 (her walk) a dirt footstep (NA_SE_PL_WALK_GROUND + SURFACE_SFX_OFFSET_DIRT) every 8 updates,
        // the first as the timer is 0. The original places it at her projected position; here it plays centred.
        if cue == 3 {
            // SAFETY: single-threaded.
            let step = unsafe { &mut *core::ptr::addr_of_mut!(SARIA_STEP) };
            *step = step.saturating_sub(1);
            if *step == 0 {
                sfx::play_id(0x0800);
                *step = 8;
            }
        }
    }
    if msg.is_some() || !finished { return; }
    // The script drove its own camera (the cutscene's sub-camera) while the main camera waited; the main camera takes the view back as
    // it was (z_demo.c: Play_ChangeCameraStatus(sReturnToCamId, CAM_STAT_ACTIVE)). Its own Letterbox_Update eases the bars away.
    cam.interface.letterbox = g.letterbox;
    *greeting = None;
    unsafe { actors::SARIA_CUE = false; }
    if let (false, Some(home)) = (pan, oact.and_then(|o| o.entries().iter().find(|e| e.id == actors::EN_SA).copied())) {
        actor_world.place_npc(actors::EN_SA, home.pos(), home.rot_y, ko_text::SARIA_ANIM_IDLE);
    }
    if !pan { let _ = save.set_info(0x00, true); }
    link.speed_xz = 0;
    link.action = player::Action::Idle;
}

/// Where the wake-up cutscene leaves Link: its last player cue (`gLinkHouseIntroWakeUpCs` stops at 647 with cue 5 holding him).
#[inline(never)]
fn wake_end_pose() -> Option<([i32; 3], i16)> {
    titlecam::TitleCam::new(LINKHOME_WAKEUP_CS_BLOB)?.last_cue_pose()
}

/// Parse a 6-s16 spawn blob (pos x,y,z then rot x,y,z). Returns the world
/// position and Link's facing as a 256/rev yaw (from the OoT 65536/rev rot.y).
fn read_spawn_blob(s: &[u8]) -> ([i32; 3], i16) {
    if s.len() < 12 {
        return ([0, 0, 0], 0);
    }
    let rd = |o: usize| i16::from_le_bytes([s[o], s[o + 1]]) as i32;
    let pos = [rd(0), rd(2), rd(4)];
    let rot_y = i16::from_le_bytes([s[8], s[9]]); // rot.y (OoT s16, 65536/rev)
    (pos, rot_y)
}

/// Debug-log a labelled hex stat (emulator-telemetry builds only).
#[cfg(feature = "emulator-telemetry")]
fn dbg_stat(label: &str, v: u32) {
    telemetry::dprint(label);
    let mut buf = [b'0'; 8];
    for i in 0..8 {
        let d = ((v >> ((7 - i) * 4)) & 0xF) as u8;
        buf[i] = if d < 10 { b'0' + d } else { b'A' + d - 10 };
    }
    telemetry::dprint(core::str::from_utf8(&buf).unwrap_or("????????"));
}

/// Native Destroy runs under the same profile lease before original pool reuse.
#[optimize(size)]
fn retire_native_chest(code:&mut scene_actors::consumer::Consumer,
    light:&mut Option<scene_actors::treasure_light_profile::World>,models:&mut gameplay_objects::Models,
    actor:&mut box_actor::Chests,pool:&mut actors::ActorSystem,
    owners:&mut dyna_owners::Owners,player:&mut player::Player)->Result<(),scene_actors::admission::Error>{
    retire_treasure_light(code,light,models,pool)?;
    while let Some(mut state)=actor.take(){
        let identity=box_actor::Actor::identity(state.owner);
        if player.background_floor.map_or(false,|hit|hit.actor==identity){player.background_floor=None;}
        if player.background_wall.map_or(false,|hit|hit.actor==identity){player.background_wall=None;}
        if !unsafe{code.call(scene_actors::admission::Scene::Box,scene_actors::calls::BOX_DESTROY,
            ||scene_actors::calls::oot_box_call_destroy(&mut state,pool,owners))}? {return Err(scene_actors::admission::Error::Missing);}
    }
    if code.contains(scene_actors::admission::Scene::Box){unsafe{code.retire(scene_actors::admission::Scene::Box)?;}}
    // A Deku Tree chest room's kit goes with its chest (a no-op everywhere else).
    if !retire_tree_kit(code,models){return Err(scene_actors::admission::Error::Missing);}
    Ok(())
}

/// Telemetry: the treasure flag of the room's chest (flag 0 without one).
fn chest_flag(actor:Option<&box_actor::Actor>,flags:&save::ActiveSceneFlags)->bool{
    flags.chest(actor.map_or(0,|p|chest_site::treasure_flag(p.entry.params))).unwrap_or(false)
}

/// The first admitted En_Box of a Deku Tree room's actor list (its params), if the room has a chest: the room needs a kit. The peek runs in the Door owner.
#[inline(never)]
#[optimize(size)]
fn tree_chest_params(code:&mut scene_actors::consumer::Consumer,dest:usize,keep:&mut [u32],kept:&mut usize)->Option<u16>{
    let mut found=None;
    door_op(code,tree_door::Op::KitPeek{chunk:CHUNK_YDAN_ACTORS+dest as u32,blob:if dest==0{Some(YDAN_ACT_BLOB)}else{None},out:&mut found,keep,kept});
    // A room whose chest is not a native actor yet has no kit: Box Init would refuse it and the room change would panic (82aa914 hung every walk back to the lobby).
    found.filter(|_|actors::ActorSystem::background_admitted(0x000a,dest as u8))
}

/// One call of the Door owner's kit ops (`tree_door::Op::Kit`, `KitPeek`): the one typed bridge for every room kit transaction.
#[inline(never)]
#[optimize(size)]
fn door_op(code:&mut scene_actors::consumer::Consumer,op:tree_door::Op<'_,'_>)->bool{
    unsafe{code.call(scene_actors::admission::Scene::Door,scene_actors::calls::DOOR_RUN,||scene_actors::calls::oot_door_call_run(op))}.is_ok()
}

/// Gohma's blue warp in the Dive image (installed in the lair after the Door): false when the image is not installed.
#[inline(never)]
#[optimize(size)]
fn warp_op(code:&mut scene_actors::consumer::Consumer,op:gohma_warp::Op<'_,'_>)->bool{
    unsafe{code.call(scene_actors::admission::Scene::Dive,scene_actors::calls::DIVE_WARP,||scene_actors::calls::oot_dive_call_warp(op))}.is_ok()
}

/// Give the room kit back (a no-op without one): `false` when something other than the ledge clips was loaded above it.
#[inline(never)]
#[optimize(size)]
fn retire_tree_kit(code:&mut scene_actors::consumer::Consumer,models:&mut gameplay_objects::Models)->bool{
    !models.room_kit_ready()||(code.ensure(scene_actors::admission::Scene::Door).is_ok()&&door_op(code,tree_door::Op::Kit{scratch:None,models:&mut *models,bundle:None,#[cfg(feature="slotkit")] tail:None})&&!models.room_kit_ready())
}

/// Admit the room kit of a Deku Tree chest room: the Box and TreasureLight owners, then (in the Door owner) the chest and reward chunks, their views and
/// textures and the light. After the room's uploads and texture-animation setup.
#[inline(never)]
#[optimize(size)]
fn admit_tree_chest(code:&mut scene_actors::consumer::Consumer,objects:&mut gameplay_objects::Models,params:u16,room_actors:bool,#[cfg(feature="slotkit")] tail:Option<&'static [u8]>)->Result<(),scene_actors::admission::Error>{
    let bundle=chest_site::kit_bundle(params);
    // The owners first (their packages stage above the clips); the loads and the checks are the Door op's.
    // In the order of their live group (scene_actors::layout::LIVE_GROUPS rows 5 and 12).
    ensure_live(code,objects,scene_actors::admission::Scene::Box)?;
    if room_actors{ensure_live(code,objects,scene_actors::admission::Scene::Room)?;}
    ensure_live(code,objects,scene_actors::admission::Scene::TreasureLight)?;
    if !door_op(code,tree_door::Op::Kit{scratch:None,models:&mut *objects,bundle:Some(bundle),#[cfg(feature="slotkit")] tail})||!objects.room_kit_ready(){return Err(scene_actors::admission::Error::Missing);}
    Ok(())
}

/// One tick of a Kokiri house talk (the Villager owner's `house_dialogue`: the choice and its continuation). Out of `run_game`, so the
/// admission's closure does not renumber run_game's closures (their sample profile).
#[inline(never)]
fn house_dialogue(code:&mut scene_actors::consumer::Consumer,dialogue:&mut message::Dialogue<'static>,advance:bool,fill:bool,stick_y:i32,
    choice:&mut message::ChoiceInput,texts:Option<&'static [u8]>)->message::Update{
    scoped_actor!(code,Villager,VILLAGER_HOUSE_DIALOGUE,oot_villager_call_house_dialogue(dialogue,advance,fill,stick_y,choice,texts))
}

/// Box Init of every chest of a room's actor list (the admitted En_Box, big and small; the kit is the first one's), then each one's solid: a box
/// of the Dyna pool made from its own COL (`dyna_pool::request_chest`), so the room's one cooked-COL owner (the floor web) stays free. `admit`:
/// admit the kit first (the lobby when the scene starts there: its actor list is the resident blob, so the kit can follow the room's
/// construction; a Kokiri house: its Box owner, after the house kit); a room change admitted it already. The entry for any room with chests
/// and a loaded kit (the Kokiri Forest houses' small chests too, from their own placements and room number).
#[inline(never)]
#[optimize(size)]
fn tree_chest_init(code:&mut scene_actors::consumer::Consumer,pool:&mut actors::ActorSystem,owners:&mut dyna_owners::Owners<'_>,
    objects:&mut gameplay_objects::Models,placements:&actors::Oact<'_>,room:u8,flags:&save::ActiveSceneFlags,chest:&mut box_actor::Chests,admit:bool){
    let Some(first)=placements.entries().iter().copied().find(|e|e.id==chest_site::BOX_ACTOR&&chest_site::admitted(e.params)) else{return};
    // Inside the Deku Tree each chest's solid is a Dyna pool box made from the kit's COL; a Kokiri house (no pool, its chest set read with
    // the house kit) registers the COL itself, transformed at the chest's scale for the chest nearest Link (`Chests::select`, the geometry
    // passes of run_game), and admits only the Box owner.
    let pooled=objects.kit()==gameplay_objects::Kit::Dungeon;
    loader::require(admit);
    let missing=admit&&(!actors::ActorSystem::background_admitted(chest_site::BOX_ACTOR,room)
        ||if pooled{admit_tree_chest(code,objects,first.params,false,#[cfg(feature="slotkit")] None).is_err()}else{objects.chest_skm.is_none()||ensure_live(code,objects,scene_actors::admission::Scene::Box).is_err()});
    loader::require(false);
    if missing{return}
    let (Some(model),Some(collision))=(objects.chest_skm.as_ref(),objects.chest_collision.as_ref()) else{loop{}};
    let bytes=if pooled{let Some(bytes)=objects.room_kit_chunk(1) else{loop{}};bytes}else{&[]};
    for entry in placements.entries().iter().copied().filter(|e|e.id==chest_site::BOX_ACTOR&&chest_site::admitted(e.params)).take(chest_site::CHESTS){
        let actor=scoped_actor!(code,Box,BOX_INIT,oot_box_call_init(pool,owners,entry,room,flags,model,collision,pooled)).expect("native Box Init");
        let scale=chest_site::kind(entry.params).map_or(100,chest_site::scale_percent);
        if !chest.put(actor)||(pooled&&!dyna_pool::request_chest(bytes,10_000/scale,entry.rot_y,entry.pos())){loop{}}
    }
}

/// A code install in mid-gameplay stages its package above the clips, which the arena only has
/// room for without the ledge clips (arena-check: ledge-resident): release them first. No disc read.
#[inline(never)]
fn ensure_live(code:&mut scene_actors::consumer::Consumer,objects:&mut gameplay_objects::Models,
    scene:scene_actors::admission::Scene)->Result<(),scene_actors::admission::Error>{
    let _=&objects;
    code.ensure(scene)
}

/// Texture destinations are rebuilt only after room and actor uploads. Code
/// eviction retains all numeric actors; no lease is live across this operation.
/// Failure returns to the cached-backdrop caller without drawing stale slots.
#[optimize(size)]
fn admit_treasure_materials(code:&mut scene_actors::consumer::Consumer,models:&mut gameplay_objects::Models)
    ->Result<(),loader::LoadError>{
    use scene_actors::admission::Scene;
    const ORDER:[Scene;11]=[Scene::Forest,Scene::Shop,Scene::Player,Scene::PlayerAction,Scene::CollisionEngine,Scene::Camera,Scene::Karebaba,Scene::Treemouth,Scene::Box,Scene::TreasureLight,Scene::Story];
    const ORDER_BITS:u32={let mut bits=0;let mut i=0;while i<ORDER.len(){bits|=1u32<<(ORDER[i] as u8);i+=1;}bits};
    // Owners the caller asked for under `Consumer::defer` (the pause resume, Forest kit only) are installed here, before the materials.
    let deferred=code.take_deferred();
    if deferred&!ORDER_BITS!=0||(deferred!=0&&models.kit()!=gameplay_objects::Kit::Forest){return Err(loader::LoadError::Stop);}
    if models.kit()!=gameplay_objects::Kit::Forest{return Ok(());}
    // Mode leaves as it always did here (the wake-up keeps it installed up to this point), the deferred owners come in, and the
    // Forest image's root clears and admits the materials: every installed owner (and the action clips) stays where it is.
    if code.contains(Scene::Mode){unsafe{code.retire(Scene::Mode)}.map_err(scene_actors::consumer::transport)?;}
    for &owner in ORDER.iter(){
        if deferred>>(owner as u8)&1!=0{code.ensure(owner).map_err(scene_actors::consumer::transport)?;}
    }
    code.ensure(Scene::Forest).map_err(scene_actors::consumer::transport)?;
    unsafe{code.call(Scene::Forest,scene_actors::calls::FOREST_ADMIT_TREASURE_MATERIALS,||scene_actors::calls::oot_forest_call_admit_treasure_materials(models))}
        .map_err(scene_actors::consumer::transport)?
}

fn retire_treasure_light(code:&mut scene_actors::consumer::Consumer,
    light:&mut Option<scene_actors::treasure_light_profile::World>,models:&mut gameplay_objects::Models,
    pool:&mut actors::ActorSystem)->Result<(),scene_actors::admission::Error>{
    if let Some(child)=light.as_mut(){
        let workspace=models.chest_light_workspace.as_mut().ok_or(scene_actors::admission::Error::Missing)?;
        if !unsafe{code.call(scene_actors::admission::Scene::TreasureLight,scene_actors::calls::TREASURE_LIGHT_DESTROY,
            ||scene_actors::calls::oot_treasure_light_call_destroy(pool,child,workspace))}?{
            return Err(scene_actors::admission::Error::Missing);
        }
        *light=None;
        unsafe{OOT_TREASURE_LIGHT_STATE[2]=OOT_TREASURE_LIGHT_STATE[2].saturating_add(1);OOT_TREASURE_LIGHT_STATE[3]=0;}
    }
    if code.contains(scene_actors::admission::Scene::TreasureLight){unsafe{code.retire(scene_actors::admission::Scene::TreasureLight)?;}}
    Ok(())
}

/// Four failed attempts in a row: keep going, never stop. The console stopped here once (the picture stays up from the
/// last cutscene frame and nothing moves) and a stop is worse than a long wait. The drive gets longer to settle after
/// each failure (two seconds, growing to four). Out of line: the shipping path is
/// the first call succeeding.
#[inline(never)]
#[cold]
fn admit_initial_clips_until_done(objects: &mut gameplay_objects::Models) {
    let mut attempts = 4u32;
    loop {
        #[cfg(feature = "clipfault")]
        // SAFETY: the guest is single-threaded; the word is a receipt only read from outside.
        unsafe { loader::OOT_ADMISSION_RETRIES = attempts; }
        for _ in 0..30 * attempts.min(8) { vbl::wait(); }
        if objects.admit_action_clips(true).is_ok() { break; }
        attempts += 1;
    }
}

/// The first-person crawlspace view while Link crawls (see [`player::Player::crawl_camera`]): the GTE
/// rotation and translation for the eye and look point, with the follow camera's projection plane.
/// Kept at the end of the file so no function above it moves (the guest link's profile is line-keyed).
fn crawl_view(link: &player::Player, proj_h: u16) -> Option<(Mat3I16, [i32; 3], u16)> {
    // With the crawlspace camera (Camera_Subj4) the main camera is the view.
    if cfg!(feature = "crawlcam") {
        return None;
    }
    let (eye, at) = link.crawl_camera()?;
    let q4 = |p: [i32; 3]| [p[0] >> 4, p[1] >> 4, p[2] >> 4];
    let (r, t) = titlecam::look_at(q4(eye), q4(at));
    Some((r, t, proj_h))
}

/// `Camera_Subj4` puts Link on the crawl line, on the floor, facing along it (`player->actor.world.pos`, `shape.rot.y`): applied after
/// the camera's update, as the N64 camera does it after the player's.
#[inline(never)]
fn apply_crawl_snap(cam: &mut followcam::FollowCam, link: &mut player::Player) {
    if let Some((pos, yaw)) = cam.crawl_snap.take() {
        link.pos = pos;
        link.shape_yaw = yaw;
    }
}

/// The `ticktest` run that leaves out what a tick without a picture owes the next.
#[inline(always)]
fn cfg_old() -> bool {
    #[cfg(feature = "ticktest")]
    { return tick_lab::old(); }
    #[cfg(not(feature = "ticktest"))]
    false
}

/// What poses Link (see [`pose_link`]).
struct LinkState<'a> {
    link: &'a player::Player,
    objects: &'a gameplay_objects::Models,
    body_hit: &'a player_hit::Hurt,
    held_guard: &'a shield_guard::Guard,
    held_sword: &'a sword::Sword,
    cam: &'a followcam::FollowCam,
    ending: Option<&'a ending::Ending>,
    farewell: Option<&'a farewell::Farewell>,
    gohma: Option<&'a gohma_world::World>,
    scene_id: scene_runtime::SceneId,
    item_get_phase: Option<u8>,
    door_surprise: Option<usize>,
}

/// Pose Link ([`LINK_POSE`]) for the tick that just ran: from its animation cursor and yaw, by whichever owner has him.
#[cfg(not(feature = "noactors"))]
#[inline(never)]
#[optimize(size)]
fn pose_link(actor_code: &mut scene_actors::consumer::Consumer, s: &skeleton::Skm<'static>, state: &LinkState<'_>) {
    let &LinkState { link, objects, body_hit, held_guard, held_sword, cam, ending, farewell, gohma, scene_id, item_get_phase, door_surprise } = state;
    // SAFETY: single-threaded; the pose is only written by one phase of the loop at a time.
    unsafe {
        LINK_POSE.root_scale = CHILD_LINK_ROOT_SCALE;
        let (turn, anim, frame) = (skeleton::rot_y16(link.shape_yaw), usize::from(link.anim.anim), link.anim.frame.max(0) as u32);
        #[cfg(feature = "onepointcam")]
        let reaction = cam.onepoint.as_ref().and_then(|shot| {
            if scene_id != scene_runtime::SceneId::DekuTree { return None; }
            let (hatto, clip, at, weight) = shot.reaction(link.is_swimming(), link.carrying, held_sword.in_hand)?;
            let bank = if hatto { objects.door_surprise.as_ref() } else { objects.focus_bank.as_ref() }?;
            Some((bank, clip, at, weight, hatto))
        });
        #[cfg(not(feature = "onepointcam"))]
        let reaction: Option<(&skeleton::Skm, usize, u32, i32, bool)> = None;
        if let Some((bank, clip, at, weight, hatto)) = reaction {
            if weight < 4096 {
                skeleton::ZERO_MORPH_SOURCE_YAW = hatto;
                LINK_POSE.compute_q12_morph(bank, (s, anim, frame),
                    (bank, clip, at), weight, &turn);
                skeleton::ZERO_MORPH_SOURCE_YAW = false;
            } else {
                LINK_POSE.compute_q12_with_root(bank, clip, at, &turn, None);
            }
        } else if scene_actors::ocarina::posing() { /* Free play: the Ocarina image posed him from its clips (scene_actors::ocarina, ocarina_run). */ } else if let Some((bank, clip, at)) = ending.and_then(|e| ending::link_pose(e)).or_else(|| farewell.and_then(|f| farewell::link_pose(&f.play))).and_then(|(own, clip, at)| if own { objects.door_surprise.as_ref() } else { Some(s) }.map(|bank| (bank, clip, at))) { /* The ending's and the farewell's cue poses (ending::link_pose, farewell::link_pose); the cutscene idle and the turn zero the root limb's yaw (func_808515A4, func_80851030). */ skeleton::ZERO_ROOT_LIMB_YAW = clip == usize::from(player::ANIM_NWAIT) || clip == usize::from(player::ANIM_FURIMUKI); let root = if ending.is_none() && farewell::native_root(!core::ptr::eq(bank, s), clip) { bank.frame(clip, 0).map(|f| ([f[0], f[2]], true)) } else { None }; LINK_POSE.compute_q12_with_root(bank, clip, at, &turn, root); skeleton::ZERO_ROOT_LIMB_YAW = false; } else if let (Some(frame),Some(bank)) = (door_surprise,objects.door_surprise.as_ref()) { /* PLAYER_CSACTION_2: the clip is the whole pose, 46 frames played once. */ LINK_POSE.compute_q12_with_root(bank, 0, (frame as u32) << 12, &turn, None); } else if gohma_pose(actor_code, gohma, objects.door_surprise.as_ref(), s, link) { /* The lair's own clips (Gohma image). */ } else if let (Some(t),Some(bank))=(unsafe{(*core::ptr::addr_of!(HELD_ITEMS)).nut.throw}.filter(|_|scene_id==scene_runtime::SceneId::DekuTree),objects.door_surprise.as_ref()) { /* Link throwing a Deku Nut himself (`held_items::Nut`, half frames: the original's 1.5 frames an update): the Deku Tree's door-surprise bank carries the throw as clip 1. */ LINK_POSE.compute_q12_with_root(bank,1,u32::from(t)<<11,&turn,None); } else if let Some(bank) = objects.hurt_bank.as_ref().filter(|_| body_hit.owns_player()) {
            body_hit.compute_pose(bank,link,&mut LINK_POSE);
        } else if body_hit.owns_pose() {
            body_hit.compute_recovery_pose(s,link,&mut LINK_POSE);
        } else if let Some(bank) = objects.guard_bank.as_ref().filter(|_| held_guard.owns_player()) {
            scoped_actor!(actor_code,Player,PLAYER_GUARD_POSE,oot_player_call_guard_pose(held_guard,bank,link,&mut LINK_POSE));
        } else if let Some(bank) = objects.sword_bank.as_ref().filter(|_| held_sword.busy()) {
            LINK_POSE.compute_q12_with_root(held_sword.skm(bank), held_sword.animation.anim as usize,
                (held_sword.animation.frame.max(0) as u32) & !4095, &turn, held_sword.pose_root());
        } else if item_get_phase == Some(0) && !link.uses_ledge_pose() {
            LINK_POSE.compute_q12_chest(s, anim, frame, &turn);
        } else if !link.uses_ledge_pose() && item_get_phase.is_none() && lift_pose(actor_code,s,link) {
            // Link carries a rock: the Lift image posed him (`lift_pose`).
        } else if {
            #[cfg(feature="moving-guard")]
            { held_guard.compose_upper(s,link,&mut LINK_POSE).is_some() }
            #[cfg(not(feature="moving-guard"))]
            { false }
        } {
            // Same complete pose as the independent collision update.
        } else if link.uses_ledge_pose() || item_get_phase.is_some() || !scoped_actor!(actor_code,PlayerAction,PLAYER_ACTION_POSE,
            oot_player_action_call_pose(link.focus_state(),s,link.anim.anim,frame,&turn,&mut LINK_POSE)) {
            // The ledge clips are a bank of the same skeleton; the focus pose never applies to them.
            let dive=dive_bank(objects,link); let model = if let Some(d)=dive.as_ref() { d } else if link.uses_ledge_pose() { objects.ledge_bank.as_ref().unwrap_or(s) } else { s };
            if link.is_climb_action() { LINK_POSE.compute_q12_chest(model, anim, frame, &turn); } else if link.anim.morph_weight > 0 && core::ptr::eq(model, s) {
                // A frozen transition pose or the other moving leg of the walk/run cycle.
                LINK_POSE.compute_q12_morph(s, (s, usize::from(link.anim.morph_anim), link.anim.morph_frame.max(0) as u32),
                    (s, anim, frame), fixed::ONE - link.anim.morph_weight, &turn);
            } else { LINK_POSE.compute_q12_movement(model, (link.anim.anim & !player::dive::DIVE_CLIP) as usize,
                frame, &turn, link.crawl_pose_root(), None, link.landing_model_y); }
        }
        dive_frame(actor_code, link, None);
    }
}

/// What the picture leaves of Link's body for the next tick (`Player_PostLimbDraw`), from [`LINK_POSE`].
#[cfg(not(feature = "noactors"))]
#[inline(never)]
#[optimize(size)]
fn leave_body(actor_code: &mut scene_actors::consumer::Consumer, link: &mut player::Player) {
    let origin = link.draw_pos_units();
    // SAFETY: single-threaded; the pose is complete.
    unsafe { scoped_actor!(actor_code,Player,PLAYER_RECORD_BODY_DRAW,oot_player_call_record_body_draw(link,&LINK_POSE,origin)); }
}

/// The view of a gameplay picture: a script's camera, or the follow camera.
#[inline(never)]
#[optimize(size)]
fn play_view(actor_code: &mut scene_actors::consumer::Consumer, mouth: Option<&tree_sequence::Sequence>, script: Option<&cutscene::Play>,
    item_camera: Option<&chest_camera::ChestCamera>, link: &player::Player, cam: &followcam::FollowCam) -> (Mat3I16, [i32; 3], u16) {
    mouth.and_then(|tree|scoped_actor!(actor_code,Treemouth,TREEMOUTH_VIEW,oot_treemouth_call_view(tree,link)))
        .or(script.map(|play| play.view)).or_else(||crawl_view(link,cam.view().2)).unwrap_or_else(||item_camera.map_or_else(||cam.view(),|camera|camera.view()))
}

/// Link is not drawn while he crawls with his feet behind the camera (`Player_Draw`: `Player_OverrideLimbDrawGameplayCrawling` drops
/// every limb when `projectedPos.z < 0`, which with the near plane at 10 is a view depth under 2 * 10 * 12800 / 12810, about 20 units);
/// without the crawlspace camera, the whole crawl (the first-person view of [`crawl_view`]).
#[inline(never)]
fn crawl_hidden(link: &player::Player, cam: &followcam::FollowCam) -> bool {
    if !link.is_crawling() {
        return false;
    }
    if !cfg!(feature = "crawlcam") {
        return true;
    }
    let (e, a, p) = (cam.eye, cam.at, link.pos);
    let view = [(a[0] - e[0]) >> 8, (a[1] - e[1]) >> 8, (a[2] - e[2]) >> 8];
    let feet = [(p[0] - e[0]) >> 8, (p[1] - e[1]) >> 8, (p[2] - e[2]) >> 8];
    let length = fixed::hypot(fixed::hypot(view[0], view[2]), view[1]);
    view[0] * feet[0] + view[1] * feet[1] + view[2] * feet[2] < 20 * length
}

/// One flat additive triangle: the single copy of the draw call the glows, wings and discs of the opening
/// beats share (each inlined copy of `draw_tri_flat_blended` is a few hundred bytes of the resident image).
#[inline(never)]
#[optimize(size)]
pub(crate) fn add_tri(verts: [(i16, i16); 3], c: (u8, u8, u8)) {
    gpu::draw_tri_flat_blended(verts, c.0, c.1, c.2, BlendMode::Add);
}


/// The new game's Hyrule Field nightmare beat: its drawing code is the Nightmare owner's, admitted alone (the beat's assets, already
/// loaded, leave the loader arena room for that one small image only) and retired when the beat ends. Out of line so the
/// consumer's frame lives only for the beat, not in `run_game`'s.
#[inline(never)]
#[optimize(size)]
fn nightmare_beat(fb: &mut FrameBuffer, field: &Prm, zelda_horse: Option<&skin::PrmSkin>, ganon_horse: Option<&skin::PrmSkin>,
    skin_ws: &mut [u32],
    zelda: Option<&skeleton::Skm>, impa: Option<&skeleton::Skm>, ganondorf: Option<&skeleton::Skm>, link: Option<&skeleton::Skm>,
    drawbridge: Option<&Prm>, env: Option<&env::Env>, sky: Option<&env::Sky>) {
    use scene_actors::admission::Scene;
    // The whole table (boot_bank::gameplay_init built it): the class admits the Nightmare owner alone.
    let publications = boot_bank::publications();
    loader::require(true); let mut code = scene_actors::consumer::Consumer::new(publications, Scene::Nightmare, scene_actors::calls::site_range(), scene_actors::Class::Nightmare).expect("nightmare code admission"); loader::require(false);
    let mut args = scene_actors::nightmare::Args { fb, field, zelda_horse, ganon_horse, skin_ws, zelda, impa, ganondorf, link, drawbridge, env, sky };
    scoped_actor!(code, Nightmare, NIGHTMARE_RUN, oot_nightmare_call_run(&mut args));
    unsafe { code.retire(Scene::Nightmare).expect("nightmare code retirement"); code.release_empty().expect("nightmare workspace retirement"); }
}

/// What Link asks of a push block this tick, as the few bytes the Puzzles ops take (`room_puzzles::Push`).
#[inline(never)]
fn block_push(link:&player::Player)->room_puzzles::Push{
    match link.push_request(){
        Some(req)if req.speed!=0&&req.wall.is_some_and(|w|w.actor.profile==room_puzzles::BLOCK_ID)=>room_puzzles::Push{
            block:req.wall.map_or(0,|w|w.actor.slot+1),yaw:req.yaw,sign:if req.speed>0{1}else{-1}},
        _=>room_puzzles::Push::NONE,
    }
}
// Skeleton draw scale ratios in lowest terms (an actor's millionths overflowed the folded limb cells of a close-up).
mod skel_ratio;

/// `psx_gpu::wait_idle` out of line: a wait, whose inlined copies (the chain walk and DMA waits) cost run_game kilobytes.
#[inline(never)]
fn gpu_wait_idle() {
    gpu::wait_idle();
}

/// `psx_gpu::draw_sync` out of line, as [`gpu_wait_idle`].
#[inline(never)]
pub(crate) fn gpu_draw_sync() {
    gpu::draw_sync();
}

/// Install `owner`, whose code play cannot go on without (`loader::require`: a read the drive refuses is asked for until it comes).
#[inline(never)]
#[optimize(size)]
fn need(code: &mut scene_actors::consumer::Consumer, owner: scene_actors::admission::Scene) {
    loader::require(true);
    code.ensure(owner).expect("code admission");
    loader::require(false);
}
