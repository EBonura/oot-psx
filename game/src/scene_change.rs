//! Scene changes: the black-screen handoff from one manifest scene to the next.
//!
//! This was the largest block of `run_game`: exit resolve, fade, teardown of the departing scene's code and data, the
//! destination's bundle, kit and class, the owners' construction and the entry state of Link. It lives here so `run_game`
//! keeps one call (its line count is what the sample profile is keyed by) and so a scene is wired by its manifest row
//! (`SceneId::kit`, `class`, `bundle`) instead of by arms in `run_game`.
//!
//! `run_game`'s locals come in two ways. The scalars (scene id, room, the pending flags) are copied in and out as `Scalars`,
//! so they stay in registers in the frame loop; everything else is a `&mut` borrow in `Ctx`, built only on a scene change.

// The body was moved out of `run_game` unchanged and uses most of what main.rs imports.
#[allow(clippy::wildcard_imports)]
use super::*;

pub struct Scalars {
    pub baba_room_active: bool,
    pub cold_start_pending: bool,
    pub cur_room: usize,
    pub drop_scene: scene_runtime::SceneId,
    pub grass_burst_timer: u8,
    pub load_failure: Option<loader::LoadError>,
    pub modal_actor_construct_pending: bool,
    pub modal_objects_retired: bool,
    pub modal_scene_admitted: bool,
    pub modal_vram_epoch: Option<gpu::RecoveryStats>,
    pub reticle_initialize: bool,
    pub scene_id: scene_runtime::SceneId,
    pub submitted_scene_frame: Option<game_over_backdrop::SceneFrame>,
    pub sword_pending_chest: bool,
    pub sword_pending_talk: Option<(u16, u16)>,
}

pub struct Ctx<'a> {
    pub actor_code: &'a mut scene_actors::consumer::Consumer,
    pub actor_world: &'a mut actors::LocalActorSystem,
    pub baba_world: &'a mut Option<karebaba_actor::World>,
    pub background_owners: &'a mut dyna_owners::Owners<'static>,
    pub body_hit: &'a mut player_hit::Hurt,
    pub cam: &'a mut followcam::FollowCam,
    pub chest_actor: &'a mut box_actor::Chests,
    pub col: &'a mut Option<collision::Col<'static>>,
    pub deku_babas: &'a mut Option<dekubaba_world::World>,
    pub door_surprise: &'a mut Option<usize>,
    pub door_walk: &'a mut Option<tree_door::Walk>,
    pub drop_random: &'a mut collectible::Random,
    pub forest_bundle_mark: &'a mut Option<usize>,
    pub game_over: &'a mut game_over::GameOver,
    pub gameplay_msg: &'a mut Option<message::Dialogue<'static>>,
    pub gohma: &'a mut Option<&'static mut gohma_world::World>,
    pub held_guard: &'a mut shield_guard::Guard,
    pub held_sword: &'a mut sword::Sword,
    pub held_items: &'a mut held_items::HeldItems,
    pub interior_bg: &'a mut Option<bg::Background<'static>>,
    pub interior_mark: &'a mut Option<usize>,
    pub keeper_actor: &'a mut Option<shopkeeper_actor::Keeper>,
    pub keeper_skm: &'a mut Option<skeleton::Skm<'static>>,
    pub kokiri_col_bytes: &'a mut Option<&'static [u8]>,
    pub link: &'a mut player::Player,
    pub meadow_placements: &'a Option<actors::Oact<'static>>,
    pub mido_actor: &'a mut Option<mido::Mido>,
    pub mido_path: &'a Option<mido::Path<'static>>,
    pub modal_backdrop: &'a mut game_over_backdrop::Backdrop,
    pub mouth: &'a mut Option<tree_sequence::Sequence<'static>>,
    pub mouth_collision: &'a mut Option<collision::Col<'static>>,
    pub native_attention: &'a mut attention_frame::Runtime,
    pub native_reticle: &'a mut attention_reticle::Reticle,
    pub navi: &'a mut navi::Navi,
    pub objects: &'a mut gameplay_objects::Models,
    pub pending_overlay: &'a mut Option<Overlay<'static>>,
    pub prm: &'a mut scene_bundle::ScenePrm,
    pub rooms: &'a mut [Option<&'static [u8]>; 3],
    pub save: &'a mut save::SaveContext,
    pub scene_flags: &'a mut save::ActiveSceneFlags,
    pub shop_shelf: &'a mut Option<shop_purchase::Shelf>,
    pub shop_shelves: &'a mut Option<Prm<'static>>,
    pub shop_shield: &'a mut Option<Prm<'static>>,
    pub skm: &'a Option<skeleton::Skm<'static>>,
    pub skulltulas: &'a mut Option<skulltula_world::World>,
    pub skullwalls: &'a mut Option<skullwall_world::World>,
    pub sword_room_actors: &'a Option<actors::Oact<'static>>,
    pub treasure_light: &'a mut Option<scene_actors::treasure_light_profile::World>,
    pub tree_doors: &'a mut tree_door::Set,
    pub tree_room_slot: &'a mut Option<&'static mut [u32]>,
    pub web_world: &'a mut Option<web_world::World>,
    pub fb: &'a mut FrameBuffer,
    pub oact: &'a Option<actors::Oact<'static>>,
}

/// `gSaveContext.entranceSpeed` as the control stick that makes it: set by a scene exit (the speed Link walks onto it with) and by the slow
/// start mode (speed 2.0).
pub static mut ENTRANCE_STICK: u8 = 0;
/// The exit Link walked onto is a floor conveyor (every house's and the shop's door-less exit): `sConveyorYaw`, which
/// `Player_HandleExitsAndVoids` passes to `func_80838E70` and `Player_Action_80845CA4` keeps walking him along while the screen fades.
pub static mut EXIT_YAW: Option<i16> = None;

/// The yaw Link's forced walk follows: the exit's conveyor yaw on a walk out when it has one (he turns to it at the walk's yaw step,
/// `func_8083DF68`), else his own facing (the arrival's walk, an exit without a conveyor).
#[inline(never)]
pub fn walk_yaw(walking_out: bool, facing: i16) -> i16 {
    match unsafe { EXIT_YAW } {
        Some(yaw) if walking_out => yaw,
        _ => facing,
    }
}
/// The walk on arrival: game ticks left, the forced stick and the spawn's start mode.
pub static mut ARRIVAL: (u8, u8, u8) = (0, 0, 0);
/// The last arrival: the walk's ticks and stick, the spawn's params (journeys).
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_ARRIVAL: [u32; 3] = [0; 3];
/// Every tick: the arrival walk's ticks left, the stick it forces, the stick Link is given, his speed (Q12 >> 4), the last exit's
/// conveyor yaw ([`exit_yaw_word`]) and his facing (u16) before the tick (journeys).
#[cfg(feature = "scenecheck")]
#[no_mangle]
pub static mut OOT_WALK: [u32; 6] = [0; 6];

/// [`EXIT_YAW`] for [`OOT_WALK`]: the yaw as u16, 0x10000 for an exit without a conveyor or before any exit.
#[cfg(feature = "scenecheck")]
pub fn exit_yaw_word() -> u32 {
    match unsafe { EXIT_YAW } {
        Some(yaw) => u32::from(yaw as u16),
        None => 0x1_0000,
    }
}
/// Where the next scene load puts Link instead of its spawn: the new game's wake-up cutscene leaves him at its last player cue
/// (`gLinkHouseIntroWakeUpCs` stops at 647, CS_MISC_STOP_CUTSCENE, with Link where cue 5 put him), and play starts there.
pub static mut START_POSE: Option<([i32; 3], i16)> = None;
/// The next load's start mode and camera (the player entry's params) in place of its spawn's: a cutscene layer's own spawn list.
pub static mut START_PARAMS: Option<u16> = None;
/// The wake-up scene already prepared both buffers. Keep them visible while loading the House and skip the entrance fade.
pub static mut QUIET_LOAD: bool = false;
/// The scene loaded last was entered on a cutscene layer (the wake-up's House): `func_80083108` does not run there
/// (`cutsceneIndex >= CS_INDEX_0`), so the scene's button restrictions are not applied and the buttons keep the new game's state.
pub static mut CUTSCENE_LAYER: bool = false;
/// The next load builds its scene from nothing even when it is the scene already loaded (its kit, owners, actors and rooms), as
/// `Play_Init` does for every scene change: the Deku Tree's ending hands play back by ENTR_KOKIRI_FOREST_11 from inside Kokiri Forest.
pub static mut RELOAD: bool = false;
/// Saria's farewell waits for the Lost Woods load it starts in (set by [`farewell_trigger`], taken when the script starts).
pub static mut FAREWELL_PENDING: bool = false;

/// Whether an entrance cutscene's event flag was clear; it is set now.
#[inline(never)]
#[optimize(size)]
fn first_time(save: &mut save::SaveContext, flag: u16) -> bool {
    let first = !save.event_check(flag).unwrap_or(true);
    if first {
        let _ = save.set_event_check(flag, true);
    }
    first
}

/// `Cutscene_HandleConditionalTriggers` (z_demo.c) for the bridge: entering Lost Woods by `ENTR_LOST_WOODS_9` with EVENTCHKINF_C1
/// clear sets the flag, gives `ITEM_OCARINA_FAIRY` (`Item_Give`) and enters `ENTR_LOST_WOODS_0` with `CS_INDEX_0` instead: scene
/// layer 4, whose spawn 0 is on the bridge (room 5, as spawn 9's) and whose script is Saria's farewell. The entrance keeps spawn 9's
/// room and takes index 0x011E; Link starts at layer 4's spawn, with no place-name card (a cutscene arrival).
#[inline(never)]
#[optimize(size)]
fn farewell_trigger(entrance: &mut scene_runtime::Entrance, save: &mut save::SaveContext) {
    // Cutscene_HandleEntranceTriggers, the Field's row (field.rs): ENTR_HYRULE_FIELD_3 with EVENTCHKINF_A0 clear sets the flag and plays
    // gHyruleFieldIntroCs once the Field is live; `showTitleCard` is cleared, so the script's own command shows the card.
    // A retried load finds the flag set: the pan noted by the failed attempt stays pending until the Field's gameplay takes it.
    let pan = crate::field::trigger(entrance.index, false) && first_time(save, crate::field::EVENT_ARRIVED);
    if pan {
        unsafe { crate::field::PENDING = true; }
        entrance.title = false;
    }
    // The Deku Tree's row: ENTR_DEKU_TREE_0 with EVENTCHKINF_A8 clear plays gDekuTreeIntroCs, whose frame 0 shows the place-name card
    // the entrance shows already. The Door owner asks for the pan on its first tick (`tree_door::tick`).
    if entrance.index == 0 && first_time(save, crate::onepoint::EVENT_TREE_ENTERED) {
        unsafe { crate::onepoint::ENTRY_PAN = true; }
    }
    let (index, start) = farewell::trigger(entrance.index, false);
    if !start || !first_time(save, farewell::EVENT_FAREWELL) {
        return;
    }
    let _ = save.give_item(farewell::ITEM_OCARINA_FAIRY, None);
    entrance.index = index;
    entrance.title = false;
    if let Some((pos, yaw, params)) = farewell::spawn(crate::FAREWELL_SPAWNS) {
        unsafe {
            START_POSE = Some((pos, yaw));
            START_PARAMS = Some(params);
        }
    }
    unsafe { FAREWELL_PENDING = true; }
    // The farewell's sound set comes with Lost Woods' music (the Fairy Ocarina's fanfare plays from it).
    crate::music::set_cut(crate::music::CUT_FAREWELL);
}

/// The stick that walks at speed 2.0 on level ground (`Player_GetMovementSpeedAndYaw`: stick 44 gives 2.0, stick 52 gives 3.7).
const SLOW_STICK: u8 = 44;

/// `Player_Init`'s `sStartModeFuncs[PLAYER_GET_START_MODE]` (z_player.c): idle waits 20 ticks (walking at the last exit's speed, so only a
/// walk-in after an exit moves), the slow modes (8..12, 14) walk 15 ticks at speed 2.0, the forward mode walks at the exit's speed for
/// `80 / speed` ticks, at least 20. Other modes (cutscene arrivals, none of this scene set's spawns) leave Link standing.
unsafe fn arrive(params: u16) {
    let mode = (params >> 8) & 15;
    if matches!(mode, 8..=12 | 14) {
        ENTRANCE_STICK = SLOW_STICK;
    }
    let stick = ENTRANCE_STICK;
    let (ticks, stick) = match mode {
        13 => (20, stick),
        15 => (if stick <= 52 { 20 } else { 72 - stick }, stick),
        8..=12 | 14 => (15, SLOW_STICK),
        _ => (0, 0),
    };
    ARRIVAL = (ticks, stick, mode as u8);
    #[cfg(feature = "scenecheck")]
    {
        OOT_ARRIVAL = [u32::from(ARRIVAL.0), u32::from(ARRIVAL.1), u32::from(params)];
    }
}

/// What the Mode image's model swap (`scene_actors::mode::swap_models`) reads and writes of the scene change's state.
pub struct ModelSwap<'a> {
    pub objects: &'a mut gameplay_objects::Models,
    pub rooms: &'a mut [Option<&'static [u8]>; 3],
    pub tree_room_slot: &'a mut Option<&'static mut [u32]>,
    pub kokiri_col_bytes: &'a mut Option<&'static [u8]>,
    pub prm: &'a mut scene_bundle::ScenePrm,
    pub col: &'a mut Option<collision::Col<'static>>,
    pub forest_bundle_mark: &'a mut Option<usize>,
    pub objects_retired: &'a mut bool,
    pub construct_pending: &'a mut bool,
}

/// One step of a scene change (called every frame while an exit transition is live): advances the fade and, at black, swaps the scene.
#[inline(never)]
#[optimize(size)]
pub fn advance(c: &mut Ctx<'_>, s: &mut Scalars, transition: &mut scene_runtime::Transition, pressed_cross: bool, frame: u32) {
                #[cfg(oot_chunkfault)]
                unsafe { let w = &mut *core::ptr::addr_of_mut!(loader::OOT_TEST_LOAD_STEP); *w = [w[0] + 1, s.load_failure.map_or(0, |e| e.code()), transition.tick, u32::from(transition.loaded)]; }
                if s.load_failure.is_none() || (pressed_cross && !matches!(s.load_failure, Some(loader::LoadError::Stop))) {
                    let retry = s.load_failure.take().is_some();
                    // Play_Update TRANS_MODE_SETUP: the music fades with the screen (a cold start's transition begins at black).
                    // The ending's story keeps its song across its scene loads (the parts' own script commands steer it).
                    if transition.tick == 0 && !retry && unsafe { crate::ENDING_HOP }.is_none() { music::scene_exit(); }
                    if !retry { transition.advance(); }
                    if transition.at_black() && !transition.loaded {
                        // The last old-scene OT and overlay must finish before
                        // releasing any arena bytes or replacing VRAM textures.
                        if let Some(o) = c.pending_overlay.take() {
                            room::flush_wait();
                            scoped_actor!(c.actor_code,Hud,HUD_DRAW,oot_hud_call_draw(&o));
                            c.fb.swap(); crate::hud::note_draw_target(&c.fb);
                            telemetry::visual_frame();
                        }
                        if unsafe { crate::ENDING_HOP }.is_some() || !unsafe { QUIET_LOAD } {
                            // The load runs under the fade's last frame, as the N64's does (no loading screen there); a part of the
                            // ending's story loads behind its transition's own fill.
                            let (r, g, b) = transition.entrance.fade.colour();
                            c.fb.clear(r, g, b);
                        }
                        // Record this genuine native black/loading submission
                        // before flip; cold startup may have no ordinary scene
                        // token yet. It is not inferred from a later fb index.
                        let loading_frame=game_over_backdrop::SceneFrame::submitted(c.fb.drawing);
                        room::flush_wait();crate::gpu_draw_sync();
                        s.submitted_scene_frame=Some(loading_frame);
                        c.fb.swap(); crate::hud::note_draw_target(&c.fb);
                        telemetry::visual_frame();
                        let source_scene = s.scene_id;
                        farewell_trigger(&mut transition.entrance, c.save);
                        loader::plan_begin(transition.entrance.scene.original_id() as u8, source_scene.original_id() as u8);
                        // The scene being entered shows its place-name card: the entrance's flag and a card in the scene's chunk.
                        let mut place_card = false;
                        let swap_result = match scene_spawn(transition.entrance.scene, transition.entrance.spawn) {
                          Err(e) => Err(e),
                          Ok((dest_pos, dest_yaw, dest_params, has_card)) => {
                            // Read, not taken: a retry of a load that fails below needs them again (cleared once the load is done).
                            let (dest_pos, dest_yaw) = unsafe { START_POSE }.unwrap_or((dest_pos, dest_yaw));
                            let dest_params = unsafe { START_PARAMS }.unwrap_or(dest_params);
                            place_card = transition.entrance.title && has_card;
                            // Complete-frame ownership holds failure/retry off all
                            // old scene code and model views during exact kit swap.
                            s.cold_start_pending=true;
                            s.modal_scene_admitted=false;
                            if !c.modal_backdrop.owns_mode(){
                                c.modal_backdrop.begin_mode();
                                if unsafe { QUIET_LOAD } {
                                    // After wake-up both buffers already hold the loading picture.
                                    // Keep ownership of the retired room band until scene_restored,
                                    // but don't copy a third picture. Errors draw over black.
                                    crate::vram_map::lend(crate::vram_map::BACKDROP);
                                } else if let Some(frame) = s.submitted_scene_frame {
                                    c.modal_backdrop.capture(&c.fb, frame);
                                }
                            }
                            let desired_kit=transition.entrance.scene.kit();
                            // Resolve permanent words from the destination. Only
                            // Continue carries DOWN flags into actor construction,
                            // including the return from Gohma to the tree.
                            let mut destination_flags=c.save.enter_scene(transition.entrance.scene.original_id()).unwrap();
                            if transition.entrance.scene==source_scene {destination_flags.saved=c.scene_flags.saved;}
                            if c.game_over.phase == game_over::Phase::Respawning {
                                destination_flags.restore_continue(c.scene_flags);
                            }
                            // The lobby list borrows the resident YDAN_ACT_BLOB, never the room
                            // slot or a leased actor. Retain it only for this admission attempt.
                            let mut lobby: Option<actors::Oact<'static>> = None;
                            let code_result=(||->Result<(),scene_actors::admission::Error>{
                                let change_kit=c.objects.kit()!=desired_kit||s.modal_objects_retired||transition.entrance.scene!=source_scene||unsafe{core::mem::take(&mut *core::ptr::addr_of_mut!(RELOAD))}
                                    // A room set whose rooms gave their textures back and are no longer in VRAM is read again.
                                    ||!vram::room_set_intact()
                                    // A retry builds everything again: a read of several packages that failed part way leaves the first ones installed,
                                    // and `ensure` takes the one it names for the whole set (a same-scene Continue without the Sword's owner).
                                    ||retry;
                                // No interior Prm/keeper/shelf/panorama view lies
                                // above a released mark, even on failed retries.
                                *c.interior_bg=None;*c.keeper_actor=None;*c.keeper_skm=None;
                                *c.shop_shield=None;*c.shop_shelves=None;panorama::clear();*c.shop_shelf=None;
                                c.prm.clear();*c.col=None;
                                if c.actor_code.contains(scene_actors::admission::Scene::Shop){unsafe{c.actor_code.retire(scene_actors::admission::Scene::Shop)?;}}
                                if let Some(mark)=c.interior_mark.take(){loader::release(mark);}
                                if change_kit {
                                    if c.actor_code.contains(scene_actors::admission::Scene::Forest){
                                        destroy_web(c.actor_code,c.web_world,c.deku_babas,c.skulltulas,c.skullwalls,c.actor_world,c.background_owners,c.link);
                                        gohma_destroy(c.actor_code,c.gohma,c.actor_world);*c.tree_doors=tree_door::Set::EMPTY;unsafe{PUZZLES=puzzle_world::Set::EMPTY;(*core::ptr::addr_of_mut!(ROOM_PUZZLES)).clear();}dyna_pool::release_all(c.background_owners);*c.door_walk=None;*c.door_surprise=None; destroy_mouth(c.actor_code,c.mouth,c.mouth_collision,c.actor_world,c.background_owners,c.link);
                                        retire_native_chest(c.actor_code,c.treasure_light,c.objects,c.chest_actor,c.actor_world,c.background_owners,c.link).expect("native Box teardown");
                                retire_native_babas(c.actor_code,c.baba_world,c.actor_world).expect("C7 Destroy before pool retirement");
                                scoped_actor!(c.actor_code,Forest,FOREST_RETIRE_SCENE,
                                            oot_forest_call_retire_scene(c.actor_world,c.baba_world));
                                        *c.mido_actor=None;s.baba_room_active=false;
                                        unsafe{c.actor_code.retire(scene_actors::admission::Scene::Forest)?;}
                                    }
                                    // The Camera's `retire` takes the World, Villager and Lift owners with it; they are named too because they go in before it,
                                    // so a Camera read that failed leaves them behind, and every retry's `resize` would refuse them.
                                    unsafe{
                                        use scene_actors::admission::Scene;
                                        c.actor_code.retire_present(&[Scene::Story,Scene::Dive,Scene::Puzzles,Scene::Gohma,Scene::Eggs,Scene::Door,Scene::Skullwall,Scene::Skulltula,Scene::Dungeon,Scene::Treemouth,
                                            Scene::Camera,Scene::World,Scene::Villager,Scene::Lift,Scene::CollisionEngine,Scene::PlayerAction,Scene::Player])?;
                                    }
                                    // Every gameplay owner is retired: the next scene's bundle loads through Mode under the overworld workspace (the Deku Tree's
                                    // larger one is taken once Mode has left, below).
                                    c.actor_code.resize(scene_actors::Class::Overworld)?;
                                    // The cached transition frame has no animation loans.
                                    // Free clips after interior teardown, before loading Mode.
                                    if !s.modal_objects_retired {
                                        unsafe{c.objects.retire_all_clips();}
                                        if loader::mark()!=c.objects.action_mark{#[cfg(oot_chunkfault)] unsafe{loader::OOT_TEST_STOP_SITE=3;loader::OOT_TEST_STOP_MARKS=[loader::mark() as u32,c.objects.action_mark as u32,c.objects.mark as u32];} return Err(loader::LoadError::Stop.into());}
                                    }
                                    c.actor_code.ensure(scene_actors::admission::Scene::Mode)?;
                                    // The old scene's models out and the new scene's bundle and models in, inside the Mode image (the code runs only here).
                                    let mut swap=ModelSwap{objects:&mut *c.objects,rooms:&mut *c.rooms,tree_room_slot:&mut *c.tree_room_slot,
                                        kokiri_col_bytes:&mut *c.kokiri_col_bytes,prm:&mut *c.prm,col:&mut *c.col,forest_bundle_mark:&mut *c.forest_bundle_mark,
                                        objects_retired:&mut s.modal_objects_retired,construct_pending:&mut s.modal_actor_construct_pending};
                                    // The bundle's room textures go over the cached frame inside the swap (`scene_bundle::load`): a read error from here on
                                    // shows black, not what was uploaded there.
                                    if transition.entrance.scene.follow_camera(){c.modal_backdrop.target_vram_begins();}
                                    gameplay_objects::select_pickups(c.save);
                                    scoped_actor!(c.actor_code,Mode,MODE_SWAP_MODELS,
                                        oot_mode_call_swap_models(&mut swap,transition.entrance.scene,transition.entrance.spawn,desired_kit))?;
                                }
                                if c.actor_code.contains(scene_actors::admission::Scene::Mode){unsafe{c.actor_code.retire(scene_actors::admission::Scene::Mode)?;}}
                                // The code workspace takes the size of the scene that starts: the Deku Tree and Gohma's lair reserve their larger group span here.
                                c.actor_code.resize(transition.entrance.scene.class())?;
                                c.actor_code.villager_room=matches!(transition.entrance.scene,scene_runtime::SceneId::LostWoods|scene_runtime::SceneId::KokiriShop);
                                if desired_kit.combat() {
                                    c.actor_code.ensure(scene_actors::admission::Scene::Forest)?;
                                    // The Forest kit's treasure materials need Mode again below, which retires every owner: the rest are
                                    // noted here (as the pause resume does) and read once, after Mode, not installed and read twice.
                                    c.actor_code.defer(desired_kit==gameplay_objects::Kit::Forest);
                                }else if transition.entrance.scene==scene_runtime::SceneId::KokiriShop {
                                    // The shop's actor list (its girl and hidden rupee) runs on the Forest owner, the girl on the Villager owner
                                    // (`villager_room`: the Camera's install brings it, without the Lift owner) and the rupee on the World owner
                                    // (after the Arrow's, `world_room`); `layout.rs` row 2.
                                    c.actor_code.world_room=true;
                                    c.actor_code.ensure(scene_actors::admission::Scene::Forest)?;
                                    c.actor_code.ensure(scene_actors::admission::Scene::Shop)?;
                                }else if desired_kit==gameplay_objects::Kit::House {
                                    // A Kokiri house runs its actor list on the Forest owner (the Camera's install below brings the Lift and Villager
                                    // owners with it, as in Kokiri Forest; `layout.rs` row 0 holds this set), never the World owner.
                                    // Link's House keeps the World owner for its En_Wonder_Talk2 (its records board); the other houses have no such actor.
                                    c.actor_code.world_room=transition.entrance.scene==scene_runtime::SceneId::LinkHome;
                                    c.actor_code.ensure(scene_actors::admission::Scene::Forest)?;
                                }
                                c.actor_code.ensure(scene_actors::admission::Scene::Player)?;
                                c.actor_code.ensure(scene_actors::admission::Scene::PlayerAction)?;
                                c.actor_code.ensure(scene_actors::admission::Scene::CollisionEngine)?;
                                c.actor_code.ensure(scene_actors::admission::Scene::Camera)?;
                                // A creation-story scene's own actors (story.rs), last: `layout.rs` row 15.
                                if matches!(transition.entrance.scene,scene_runtime::SceneId::CutsceneMap|scene_runtime::SceneId::GerudoValley|scene_runtime::SceneId::DeathMountainTrail){
                                    c.actor_code.ensure(scene_actors::admission::Scene::Story)?;
                                }
                                // The Forest kit's clips follow its treasure materials (they would be retired and read again around Mode).
                                if desired_kit!=gameplay_objects::Kit::Forest{c.objects.admit_action_clips(desired_kit.combat())?;}
                                if s.modal_actor_construct_pending && matches!(desired_kit,gameplay_objects::Kit::Dungeon|gameplay_objects::Kit::Boss) {
                                    // The tree's room 0 (or the lair's room 1) is the whole scene: its placements fill the one pool and no Mido, Karebaba or Mouth exists.
                                    // The Forest owner updates and draws the bushes. A tree spawn in another room changes room once the scene is built.
                                    let placements=actors::Oact::new(scene_placements(transition.entrance.scene)?).ok_or(loader::LoadError::Format)?;
                                    scoped_actor!(c.actor_code,Forest,FOREST_RECONSTRUCT_SCENE,
                                        oot_forest_call_reconstruct_scene(c.actor_world,Some(&placements),None,None,&destination_flags,c.col.as_ref()));
                                    *c.baba_world=None;s.baba_room_active=false;*c.mido_actor=None;
                                    if desired_kit==gameplay_objects::Kit::Dungeon{construct_tree_room(c.actor_code,c.actor_world,c.background_owners,&c.objects,&placements,0,&destination_flags,c.col.as_ref(),
c.web_world,c.deku_babas,c.skulltulas,c.skullwalls,c.tree_doors,c.rooms[1].unwrap_or(&[]),c.baba_world)?;} else {let mark=loader::mark();let list=loader::load_result(CHUNK_BOSS_ACTORS)?;let room1=actors::Oact::new(list).ok_or(loader::LoadError::Format)?;scoped_actor!(c.actor_code,Forest,FOREST_ENTER_ROOM,oot_forest_call_enter_room(c.actor_world,1,c.col.as_ref(),Some(&room1),&mut destination_flags,false)).map_err(|_|loader::LoadError::Format)?;lair_construct(c.actor_code,c.gohma,c.tree_room_slot,c.actor_world,&c.objects,&room1,1,&destination_flags,c.tree_doors,c.rooms[2].unwrap_or(&[]),frame)?;loader::release(mark);}
                                    let start_room=scene_runtime::spawn_room(transition.entrance.scene,transition.entrance.spawn) as usize; if desired_kit==gameplay_objects::Kit::Dungeon && start_room==0{lobby=Some(placements);} else if desired_kit==gameplay_objects::Kit::Dungeon{change_tree_room(start_room,c.fb,c.actor_code,c.actor_world,c.background_owners,c.objects,c.link,&mut destination_flags,c.col.as_ref(),c.tree_room_slot.as_deref_mut().unwrap_or(&mut []),c.rooms,c.prm,c.web_world,c.deku_babas,c.skulltulas,c.skullwalls,c.tree_doors,c.chest_actor,c.treasure_light,c.baba_world,&mut *c.save,start_room);} s.modal_actor_construct_pending=false;
                                }
                                if s.modal_actor_construct_pending && transition.entrance.scene.actor_list_chunk(0) != 0 {
                                    // A scene cooked from its manifest row alone: its room 0 actor list is a chunk of its own, and its owners are the
                                    // forest kit's (no Mido, Karebaba or chest of Kokiri's rooms).
                                    let mark = loader::mark();
                                    let list = loader::load_result(transition.entrance.scene.actor_list_chunk(0))?;
                                    let placements = actors::Oact::new(list).ok_or(loader::LoadError::Format)?;
                                    scoped_actor!(c.actor_code,Forest,FOREST_RECONSTRUCT_SCENE,
                                        oot_forest_call_reconstruct_scene(c.actor_world,Some(&placements),None,None,&destination_flags,c.col.as_ref()));
                                    // A Kokiri house or the shop: the placements whose Init kills them for the child Link go before the first tick (the Villager owner).
                                    if matches!(desired_kit,gameplay_objects::Kit::House|gameplay_objects::Kit::Shop) {scoped_actor!(c.actor_code,Villager,VILLAGER_HOUSE_SPAWNS,
                                        oot_villager_call_house_spawns(c.actor_world,transition.entrance.scene.original_id(),c.save));}
                                    // Its En_Box (house_spawns leaves them in the pool): Box Init of each, as a Deku Tree room's (EnBox_Init).
                                    if desired_kit==gameplay_objects::Kit::House {tree_chest_init(c.actor_code,c.actor_world,c.background_owners,c.objects,&placements,0,&destination_flags,c.chest_actor,true);}
                                    *c.mido_actor=None;
                                    if transition.entrance.scene.original_id()==villager::SCENE_MIDOS_HOUSE && !mido::forest_spawn_required(c.save) {
                                        let model=c.objects.mido_skm.as_ref().ok_or(loader::LoadError::Format)?;
                                        let mut actor=scoped_actor!(c.actor_code,Forest,FOREST_CREATE_MIDO,
                                            oot_forest_call_create_mido(&placements,None,c.save)).ok_or(loader::LoadError::Format)?;
                                        scoped_actor!(c.actor_code,Forest,FOREST_INITIALISE_MIDO,oot_forest_call_initialise_mido(&mut actor,model));
                                        *c.mido_actor=Some(actor);
                                    }
                                    loader::release(mark);
                                    *c.baba_world=None;s.baba_room_active=false;
                                    s.modal_actor_construct_pending=false;
                                }
                                if s.modal_actor_construct_pending {
                                    // Validate required source/model views before
                                    // rebuilding the one pool or consuming pending.
                                    let path=c.mido_path.as_ref().ok_or(loader::LoadError::Format)?;
                                    let actor_placements=c.oact.as_ref().ok_or(loader::LoadError::Format)?;
                                    let next_mido=scoped_actor!(c.actor_code,Forest,FOREST_CREATE_MIDO,
                                        oot_forest_call_create_mido(actor_placements,Some(path),c.save));
                                    if next_mido.is_none() && mido::forest_spawn_required(c.save) {
                                        return Err(loader::LoadError::Format.into());
                                    }
                                    scoped_actor!(c.actor_code,Forest,FOREST_RECONSTRUCT_SCENE,
                                        oot_forest_call_reconstruct_scene(c.actor_world,c.oact.as_ref(),c.sword_room_actors.as_ref(),c.meadow_placements.as_ref(),&destination_flags,c.col.as_ref()));
                                    *c.baba_world=None;s.baba_room_active=false;*c.mido_actor=next_mido;
                                    if let (Some(actor),Some(model))=(c.mido_actor.as_mut(),c.objects.mido_skm.as_ref()){
                                        scoped_actor!(c.actor_code,Forest,FOREST_INITIALISE_MIDO,oot_forest_call_initialise_mido(actor,model));
                                    }
                                    s.modal_actor_construct_pending=false;
                                }
                                Ok(())
                            })();
                            let load_result = match code_result {
                              Err(error)=>Err(scene_actors::consumer::transport(error)),
                              Ok(())=>match transition.entrance.scene.bundle().kind {
                              scene_runtime::BundleKind::Interior => {
                                // Respawn can reload the same interior. End all
                                // old views before releasing its allocation.
                                if let Some(old_mark)=c.interior_mark.take(){
                                    *c.keeper_actor=None;*c.keeper_skm=None;*c.shop_shield=None;*c.shop_shelves=None;
                                    panorama::clear();*c.shop_shelf=None;*c.interior_bg=None;
                                    c.prm.clear();*c.col=None;
                                    loader::release(old_mark);
                                }
                                let mark = loader::mark();
                                #[cfg(feature = "cdfault")]
                                loader::arm_test_fault();
                                match load_admitted_interior(transition.entrance.scene,c.actor_code) {
                                    Ok((next_prm, next_col, next_bg, next_keeper, next_keeper_actor, next_shield, next_shelves)) => {
                                        if c.modal_backdrop.owns_mode(){s.modal_vram_epoch=Some(gpu::recovery_stats());c.modal_backdrop.target_vram_begins();}
                                        vram::upload(&next_prm);
                                        next_bg.upload_proxy_texture();
                                        texanim::setup(&next_prm, &c.fb);
                                        if let (Some(link_model), Some(model)) = (c.skm.as_ref(), next_keeper.as_ref()) {
                                            vram::upload_shop_selection_actors(link_model, model, c.objects.kokiri_girl.as_ref(), c.objects.rupee_blue.as_ref(),
                                                next_shield.as_ref(), next_shelves.as_ref());
                                        }else if let Some(link_model)=c.skm.as_ref(){
                                            // The house kit's Kokiri bodies (None in the other interiors).
                                            vram::upload_gameplay_actors(link_model,c.objects.kokiri_boy.as_ref(),c.objects.kokiri_girl.as_ref(),c.objects.mido_skm.as_ref(),c.objects.chest_skm.as_ref(),&c.objects.prms(),c.objects.rupee_green.as_ref());
                                        }
                                        *c.keeper_actor = next_keeper_actor;
                                        *c.keeper_skm = next_keeper;
                                        *c.shop_shield = next_shield;
                                        *c.shop_shelves = next_shelves;
                                        scoped_actor!(c.actor_code,Hud,HUD_PANORAMA_UPLOAD,oot_hud_call_panorama_upload(panorama::PLAY_X,panorama::pixels(transition.entrance.scene)));
                                        *c.shop_shelf = None;
                                        *c.prm = scene_bundle::ScenePrm::live(next_prm);
                                        *c.col = Some(next_col);
                                        *c.interior_bg = Some(next_bg);
                                        *c.interior_mark = Some(mark);
                                        s.scene_id = transition.entrance.scene;
                                        unsafe {
                                            OOT_SCENE_ID = s.scene_id.original_id() as u32;
                                            OOT_SCENE_HANDOFFS = OOT_SCENE_HANDOFFS.saturating_add(1);
                                        }
                                        s.cur_room = 0;
                                        apply_scene_env(s.scene_id);
                                        Ok(())
                                    }
                                    Err(e) => {
                                        if transition.entrance.scene == scene_runtime::SceneId::KokiriShop && source_scene != scene_runtime::SceneId::KokiriShop && c.actor_code.contains(scene_actors::admission::Scene::Shop) {
                                            unsafe { let _=c.actor_code.retire(scene_actors::admission::Scene::Shop); }
                                        }
                                        loader::release(mark);
                                        Err(e)
                                    }
                                }
                              }
                              _ => (|| -> Result<(),loader::LoadError> {
                                *c.interior_bg = None;
                                *c.keeper_skm = None;
                                *c.keeper_actor = None;
                                *c.shop_shield = None;
                                *c.shop_shelves = None;
                                panorama::clear();
                                *c.shop_shelf = None;
                                let spawn_room = scene_runtime::spawn_room(transition.entrance.scene, transition.entrance.spawn) as usize;
                                *c.prm = scene_bundle::ScenePrm::live(c.rooms[if transition.entrance.scene.bundle().kind == scene_runtime::BundleKind::Slot { 0 } else { spawn_room }].and_then(Prm::new).ok_or(loader::LoadError::Format)?);
                                *c.col = c.kokiri_col_bytes.and_then(collision::Col::new);
                                if let Some(mark) = c.interior_mark.take() { loader::release(mark); }
                                if c.modal_backdrop.owns_mode(){s.modal_vram_epoch=Some(gpu::recovery_stats());c.modal_backdrop.target_vram_begins();}
                                vram::upload(&c.prm);
                                texanim::setup(&c.prm, &c.fb);
                                if let Some(model) = c.skm.as_ref() {
                                    c.objects.upload_actor_atlas(model);
                                }
                                // As on a room change, the kit needs the destination atlas and
                                // treasure rectangles. The departing meadow has only one free layer.
                                if let Some(placements) = lobby.as_ref() {
                                    tree_chest_init(c.actor_code,c.actor_world,c.background_owners,c.objects,placements,0,&destination_flags,c.chest_actor,true);
                                }
                                // Material failure retains the source scene's
                                // numeric flags/identity on the cached backdrop.
                                // The chest light's child materials belong to the forest kit.
                                let materials = if desired_kit == gameplay_objects::Kit::Forest {
                                    // Kokiri Forest's meadow (room 1) has none of the World owner's actors: arriving there, it is not read.
                                    c.actor_code.world_room = spawn_room != 1;
                                    match admit_treasure_materials(c.actor_code,c.objects) {
                                        Ok(()) => c.objects.admit_action_clips(true),
                                        Err(error) => Err(error),
                                    }
                                } else { Ok(()) };
                                materials.map(|()|{
                                    s.scene_id = transition.entrance.scene;
                                    unsafe {
                                        OOT_SCENE_ID = s.scene_id.original_id() as u32;
                                        OOT_SCENE_HANDOFFS = OOT_SCENE_HANDOFFS.saturating_add(1);
                                    }
                                    s.cur_room = spawn_room;
                                    if s.scene_id == scene_runtime::SceneId::LostWoods {
                                        c.save.enter_woods(unsafe { FAREWELL_PENDING });
                                    }
                                    apply_scene_env(s.scene_id);
                                })
                              })()
                            },
                            };
                            c.actor_code.defer(false);
                            if load_result.is_ok() {
                            // EnSa_GetType drops Saria from Kokiri Forest after the Emerald.
                            // The Villager owner only becomes available after the deferred Camera install.
                            if s.scene_id==scene_runtime::SceneId::Kokiri && c.save.inventory.quest_items&(1<<18)!=0 {
                                scoped_actor!(c.actor_code,Villager,VILLAGER_HOUSE_SPAWNS,
                                    oot_villager_call_house_spawns(c.actor_world,s.scene_id.original_id(),c.save));
                            }
                            // A committed scene starts a new PlayState. Room streams do not.
                            unsafe { ROOM_ACTORS.frames = 0; }
                            if unsafe { crate::ENDING_HOP }.is_none() { music::enter_scene(s.scene_id); }
                            // Complete original scene-change Item00 teardown
                            // while the departing forest code is still admitted
                            // (or the returning forest has just been admitted).
                            // Failure/retry never clears currency or reseeds.
                            if s.scene_id != s.drop_scene {
                                if c.actor_code.contains(scene_actors::admission::Scene::Forest){
                                    scoped_actor!(c.actor_code,Forest,FOREST_CLEAR_RUNTIME_CURRENCY,oot_forest_call_clear_runtime_currency(c.actor_world));
                                }
                                c.drop_random.0 = gameplay_seed(); // Native Play_Init seed.
                                s.drop_scene = s.scene_id;
                            }
                            // GPU packets are already synchronized at the transition boundary.
                            // Failure remains on the cached loading owner after
                            // teardown; no old actor/model is reconstructed.
                            if !s.scene_id.follow_camera() && !s.scene_id.actor_list() && c.actor_code.contains(scene_actors::admission::Scene::Forest) {
                                unsafe { c.actor_code.retire(scene_actors::admission::Scene::Forest).expect("forest teardown"); }
                            }
                            if source_scene == scene_runtime::SceneId::KokiriShop && s.scene_id!=scene_runtime::SceneId::KokiriShop
                                && c.actor_code.contains(scene_actors::admission::Scene::Shop) {
                                unsafe { c.actor_code.retire(scene_actors::admission::Scene::Shop).expect("shop teardown"); }
                            }
                            if c.modal_backdrop.owns_mode(){s.modal_scene_admitted=true;}else{s.cold_start_pending=false;}
                            c.save.leave_scene(source_scene.original_id(), &c.scene_flags).unwrap();
                            c.save.entrance_index=transition.entrance.index;
                            *c.scene_flags=destination_flags; // same flags used by validated constructor
                            if s.scene_id==scene_runtime::SceneId::Kokiri && s.cur_room!=0 {
                                // Room_Init requests the spawn's room like an En_Holl crossing and
                                // finishes it (Room_FinishRoomChange) before the first update.
                                *c.mido_actor=None;
                                if scoped_actor!(c.actor_code,Forest,FOREST_ENTER_ROOM,oot_forest_call_enter_room(
                                    c.actor_world,s.cur_room as u8,c.col.as_ref(),c.meadow_placements.as_ref(),c.scene_flags,false)).is_err()
                                  || scoped_actor!(c.actor_code,Forest,FOREST_ENTER_ROOM,oot_forest_call_enter_room(
                                    c.actor_world,s.cur_room as u8,c.col.as_ref(),None,c.scene_flags,true)).is_err(){
                                    tty::println("FATAL: original spawn room placement admission");loop{}
                                }
                            }
                            #[cfg(feature = "savecheck")]
                            update_save_receipt(&c.scene_flags);
                            s.grass_burst_timer = 0;
                            *c.gameplay_msg = None;
                            let mut dest = dest_pos;
                            if let Some(ref c) = c.col {
                                // `func_8002E2AC` (Actor_UpdateBgCheckInfo): the floor is looked for from 50 units above the spawn, so a spawn under an
                                // overhang (ENTR_KOKIRI_FOREST_11 in the meadow tunnel, its roof 319 above) stands on the floor below it. The 400 of
                                // before stays as the fallback when nothing is found within reach.
                                if let Some(y) = c.floor_y(dest[0], dest[2], dest[1] + 50).or_else(|| c.floor_y(dest[0], dest[2], dest[1] + 400)) {
                                    if (y - dest[1]).abs() < 2000 { dest[1] = y; }
                                }
                            }
                            *c.link = player::Player::new(dest, dest_yaw);
                            crate::lift::new_scene();
                            if let Some(s) = c.skm.as_ref() { c.link.start_idle(s); }
                            // Scene_CommandRoomBehavior of the spawn's room (Player_SetBootData reads curRoom.type, Player_ChooseNextIdleAnim its environmentType). Every room of a scene the
                            // port enters has the same behaviour, so a room crossing keeps it.
                            let (room_type, environment) = scene_data::room_behaviour(s.scene_id, s.cur_room as u8);
                            c.link.indoors = room_type == scene_data::ROOM_TYPE_INDOORS;
                            c.link.environment = environment;
                            // Player_Init and Play_Init read the spawn's params: the start mode (`Player_StartMode_*`) here, the start camera on the fresh camera below.
                            unsafe { arrive(dest_params); }
                            *c.native_attention=attention_frame::Runtime::default();
                            *c.native_reticle=attention_reticle::Reticle::new();s.reticle_initialize=true;
                            *c.held_guard = shield_guard::Guard::new(c.link.pos);
                            *c.body_hit = player_hit::Hurt::new();
                            let died=c.game_over.phase==game_over::Phase::Respawning; if !c.modal_backdrop.owns_mode(){c.game_over.respawn_succeeded();}
                            *c.held_sword = sword::Sword::new();
                            c.held_items.retire_spawn_stick();
                            s.sword_pending_chest = false;
                            s.sword_pending_talk = None;
                            *c.cam = scoped_actor!(c.actor_code,Camera,CAMERA_INIT,oot_camera_call_init(dest,dest_yaw));
                            c.cam.start_request = c.col.as_ref().and_then(|col| col.bgcam_setting_at(usize::from(dest_params as u8))).map_or(0, |s| s | (dest_params & 0x3F) << crate::followcam::REQUEST_BGCAM_SHIFT);
                            *c.navi = c.navi.respawn([dest[0], dest[1] + 40, dest[2]], died);
                            telemetry::dprint("EVT scene=");
                            telemetry::dprint(s.scene_id.name());
                            telemetry::dprint(" room=0 entrance=");
                            telemetry::dprint(font::dec_i32(transition.entrance.index as i32).as_str());
                            telemetry::dprint("\n");
                            }
                            load_result
                          }
                        };
                        match swap_result {
                            Ok(()) => {
                                transition.loaded = true;
                                unsafe { START_POSE = None; START_PARAMS = None; }
                                let quiet = unsafe { core::mem::take(&mut QUIET_LOAD) }; unsafe { CUTSCENE_LAYER = quiet; } house_view::enter(s.scene_id.bgcam(), &c.link.pos, s.scene_id.house() && !quiet, &mut c.cam.input_dir_yaw); if quiet { transition.tick = transition.entrance.fade.total_ticks(); }
                                // Player_Init: the place-name card when the entrance says so and the scene has a title file (never on a respawn).
                                place_name::place_start(place_card);
                            }
                            Err(e) => {
                                s.load_failure = Some(e);
                                unsafe { loader::OOT_LOAD_ERROR = e.code(); }
                                telemetry::dprint("EVT load_error code=");
                                telemetry::dprint(font::dec_i32(e.code() as i32).as_str());
                                telemetry::dprint("\n");
                            }
                        }
                    }
                }
}
