//! Kokiri actor behavior boundary; includes the atomic enemy/prop AT pass.
use crate::{actors::ActorSystem, collision::Col, karebaba_actor::World,
    mido::{Mido, Path}, player::Player, skeleton::Skm, sword_collision::Quad, vram};

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_consume_sword_hits")]
#[optimize(size)]
pub fn consume_sword_hits(props:&mut ActorSystem,records:&[Option<super::karebaba_profile::Registration>;crate::karebaba_actor::MAX_PLACED],bounds:[crate::nf::Sq;2],
 (room,scrubs):(u8,bool),sweeps:[Option<Quad>;2])->[Option<crate::actor_collision::SwordWinner>;2]{
 // The caller supplies registrations for the current room, including the Deku Tree.
 use crate::actor_collision::SwordWinner;
 // The room's puzzle records own their positions. This pass does not
 // cross the Door lease or retain a pointer into that image.
 let torches = unsafe { &(*core::ptr::addr_of!(crate::PUZZLES)).torches };
 let targets = crate::actor_collision::sword_winners(props, records, sweeps, bounds, |quad, bound| {
     let blade = props.blade_flags();
     let grass = props.nearest_sword_grass(quad, room, bound, blade);
     let limit = grass.map_or(bound, |(_, d)| d);
     if torches[0].is_none() {
         // The three Scrub rooms have no torch stands.
         if scrubs && crate::hintnuts_world::strike(quad, limit) {
             return Some(SwordWinner::Scrub);
         }
         return grass.map(|(slot, _)| SwordWinner::Grass(slot));
     }
     let positions = torches.iter().enumerate().filter_map(|(i, t)| Some((i, t.as_ref()?.pos)));
     crate::sword_collision::nearest_stand(quad, blade, limit, positions)
         .map(SwordWinner::Torch)
         .or_else(|| grass.map(|(slot, _)| SwordWinner::Grass(slot)))
 });
 for (blade, target) in targets.iter().enumerate() {
     match *target {
         Some(SwordWinner::Grass(slot)) => {
             if props.register_sword_grass(slot, sweeps[blade].as_ref()) {
                 crate::sfx::play_id(crate::sfx::NA_SE_EV_PLANT_BROKEN);
             }
         }
         Some(SwordWinner::Torch(slot)) => {
             if let (Some(quad), Some(t)) = (&sweeps[blade], &torches[slot]) {
                 props.register_stand_hit(quad, t.pos);
             }
         }
         _ => {}
     }
 }
 targets
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_tick_mido")]
pub fn tick_mido(mido: &mut Mido, player: &mut Player, model: Option<&Skm<'_>>,
    path: Option<&Path<'_>>, col: Option<&Col<'_>>, frame: u32) {
    mido.queue_collision(player);
    if let Some(model) = model { mido.animation_tick(model); }
    if let Some(model) = model { vram::mido_swap_texture(model, mido.eye()); }
    mido.tracking_tick(player.pos);
    mido.alpha_tick(player.pos, false);
    mido.block_tick(player.pos);
    if let Some(path) = path { mido.walk_tick(path, col); }
    mido.fidget_tick(frame);
}

// Call roots cover normal gameplay and the opening flythrough. They take
// borrowed views only; Play retains poses, fixed slots and asset ownership.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_update_props")]
#[optimize(size)]
pub fn update_props(props: &mut ActorSystem, player: &mut Player, room: u8,
    objects: &mut crate::gameplay_objects::Models, flags: &crate::save::ActiveSceneFlags,
    cam: &mut crate::followcam::FollowCam, hits: &mut crate::item_hits::ItemHits) -> u16 {
    if let Some(data) = objects.field_intro.as_mut() {
        let owl = &mut data.owl;
        let model = if matches!(owl.stage, crate::field::Stage::Perch | crate::field::Stage::Talking) { &data.perch } else { &data.flight };
        let duration = model.anims()[owl.clip()].frame_count as u8;
        if owl.step(player.pos_units(), flags.switch(crate::field::OWL_SWITCH).unwrap_or(false), duration) {
            crate::sfx::play_if_held(0x3926);
        }
        owl.camera(cam, player.pos_units(), player.shape_yaw);
        #[cfg(feature = "gatelock")]
        unsafe { crate::field::OOT_OWL = [owl.stage as u32, u32::from(owl.frame), owl.yaw as u32]; }
    }
    // The frame-count callback exists only inside the forest code lease.
    // It borrows original model metadata and never crosses back into main.
    let frames = |is_girl: bool, anim: u8| -> i32 {
        // Saria's clips (ko_text::SARIA_ANIM) are her own skeleton's.
        // SAFETY: single-threaded read of the Forest kit's Saria.
        let saria = unsafe { (*core::ptr::addr_of!(crate::gameplay_objects::SARIA)).as_ref() };
        let model = if anim & crate::ko_text::SARIA_ANIM != 0 { saria } else if is_girl { objects.kokiri_girl.as_ref() } else { objects.kokiri_boy.as_ref() };
        model.and_then(|model| model.anims().get((anim & !crate::ko_text::SARIA_ANIM) as usize).map(|clip|clip.frame_count as i32)).unwrap_or(1)
    };
    let picked=props.update_items(player.pos, room, &frames, hits);
    // Store this tick's registration result for the next OC/Player boundary;
    // never move Player again inside the grass update.
    player.queue_oc_displacement(props.player_oc_displacement(player.body_cylinder(),room));
    picked
}



#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_draw_props")]
pub fn draw_props(props: &ActorSystem, models: &crate::actors::Models<'_, '_>,
    rotation: &psx_gte::math::Mat3I16, translation: [i32; 3], field: Option<&crate::gameplay_objects::FieldBundle>) {
    props.draw_visible(models, rotation, translation);
    // Chunk 1 is object_tsubo_DL_001960. Chunk 0 remains the intact pot.
    if let Some(model) = models.pot {
        use crate::{death_fx, room, vram};
        let slots = vram::actor_model_slots(vram::ACTOR_MODEL_GOSSIP);
        room::set_chunk_mask(2);
        for piece in death_fx::pot_fragments() {
            let at = piece.pos.map(|v| v >> 8);
            let rot = [death_fx::binang(piece.pitch), death_fx::binang(piece.yaw), 0];
            let mut m = crate::dynamic_floor::Transform { pos: at, rot }.rotation();
            for cell in m.m.iter_mut().flatten() {
                *cell = (i32::from(*cell) * i32::from(piece.scale) >> 8) as i16;
            }
            room::render_actor_rotated(model, slots, rotation, translation, at, &m);
            #[cfg(all(feature = "gatelock", feature = "forestwalk"))]
            if option_env!("OOT_ROCK_TEST").is_some() {
                // SAFETY: the foreground thread alone counts draw submissions.
                unsafe { crate::lift::OOT_ROCK_EFFECTS[1] += 1; }
            }
        }
        room::set_chunk_mask(u32::MAX);
    }
    if let Some(data) = field {
        use crate::field::Stage;
        let owl = &data.owl;
        if owl.stage == Stage::Gone { return; }
        let eye = if owl.blink < 3 { usize::from(owl.blink) } else { 0 };
        let (model, slots) = if matches!(owl.stage, Stage::Perch | Stage::Talking) {
            vram::girl_eye(&data.perch, eye);
            (&data.perch, vram::kokiri_girl_slots())
        } else {
            vram::mido_swap_texture(&data.flight, eye);
            (&data.flight, vram::mido_slots())
        };
        // POSE is the shared actor scratch, released before any other draw.
        let pose = unsafe { &mut *core::ptr::addr_of_mut!(crate::POSE) };
        if pose.compute(model, owl.clip(), usize::from(owl.frame), &crate::skeleton::rot_y16(owl.yaw)) {
            crate::room::set_skel_scale_ratio(5, 2); // Actor scale 0.025
            crate::room::render_skeleton(model,pose,slots,rotation,translation,owl.at());
            crate::room::set_skel_scale_ratio(1, 1);
        }
    }
}



// Boot calls these roots at the original point. Future SDK admission must
// precede them; initialization is never implicitly replaced by a fallback.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_create_props")]
pub fn create_props(world: &mut crate::actors::LocalActorSystem, room0: Option<&crate::actors::Oact<'_>>,
    room2: Option<&crate::actors::Oact<'_>>,room1:Option<&crate::actors::Oact<'_>>) {
    world.initialize(room0, 0);
    world.reserve_original_room(room2, 2).expect("room2 placement span");
    let _=room1; // destination room placements are admitted on request
}



#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_create_mido")]
pub fn create_mido(placements: &crate::actors::Oact<'_>, path: Option<&Path<'_>>,
    save: &crate::save::SaveContext) -> Option<Mido> {
    Mido::spawn(placements, path, save)
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_offer_props")]
pub fn offer_props(props: &mut ActorSystem, player: &mut Player, save: &crate::save::SaveContext,
    view: &crate::villager::TalkView<'_>, field: Option<&crate::gameplay_objects::FieldBundle>) {
    if let Some(data) = field {
        if let Some(xz_dist) = data.owl.offer(player.pos_units()) {
            player.offer_talk(crate::player::TalkOffer {
                actor: crate::field::OWL_HANDLE, text_id: 0x2064, xz_dist, npc: true, auto: true,
            });
            return;
        }
    }
    // The seven Field arrow signs still offer their own messages when
    // the owl is not starting his automatic conversation.
    props.offer_talks(player, save, view);
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_offer_mido")]
pub fn offer_mido(mido: &Mido, player: &mut Player, save: &crate::save::SaveContext,
    view: &crate::villager::TalkView<'_>, owner: crate::dyna_owners::ActorOwner, head: [i32; 3]) {
    mido.offer(player, save, view, owner, head);
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_begin_mido_talk")]
pub fn begin_mido_talk(mido: &mut Mido, text: u16) { mido.begin_talk(text); }
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_update_mido_dialogue")]
pub fn update_mido_dialogue(mido: &mut Mido, dialogue: &mut crate::message::Dialogue<'_>,
    advance: bool, skip: bool) -> crate::message::Update {
    mido.update_dialogue(dialogue, advance, skip)
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_close_talk")]
/// A Kokiri Forest talk closed: Mido's (when he offered the text) or a placed actor's (`actor`, Link's talk partner).
pub fn close_talk(mido: Option<&mut Mido>, props: &mut ActorSystem, actor: Option<u16>, save: &mut crate::save::SaveContext) {
    match (mido.filter(|mido| mido.offered_text.is_some()), actor) {
        (Some(mido), _) => mido.close_talk(save),
        (None, Some(actor)) => props.close_talk(actor, save),
        (None, None) => {}
    }
}

// Scene-change teardown belongs to the same lease as the Item00 destroy leaf.
// Original placed slots/once-only state remain owned by Play.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_clear_runtime_currency")]
pub fn clear_runtime_currency(props: &mut ActorSystem) {
    #[cfg(target_arch="mips")] crate::navi::step_glints(true);
    props.clear_dropped_currency();
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_enter_room")]
pub fn enter_room(props: &mut ActorSystem, room: u8, col: Option<&Col<'_>>,
    placements:Option<&crate::actors::Oact<'_>>,flags:&mut crate::save::ActiveSceneFlags,finish:bool)->Result<(),()> {
    if !finish {return props.request_original_room(placements.ok_or(())?,room,flags);}
    // Called every tick; only a finished room change places grass (EnKusa_Init's snap to the floor), and a snap leaves each
    // En_Kusa on its fixpoint (tools/player-check one_grass_snap_is_a_fixpoint_in_every_cooked_room), so the other ticks probe nothing.
    let changed=props.in_room()!=room;
    props.finish_original_room(room,flags)?;
    if changed {props.snap_grass_floor(|position|col?.grass_floor(position));}
    Ok(())
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_initialise_mido")]
pub fn initialise_mido(mido: &mut Mido, model: &Skm<'_>) { mido.initialise_pose(model); }
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_mido_resources")]
pub fn mido_resources(model: &Skm<'_>) -> bool {crate::mido::resources_supported(model)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_draw_mido")]
pub fn draw_mido(mido: &Mido, model: &Skm<'_>, pose: &mut crate::skeleton::Pose,
    rotation: &psx_gte::math::Mat3I16, translation: [i32;3], position: [i32;3])->Option<[i32;3]> {
    if !pose.compute_joint_table_overrides(model,&mido.draw_joints(),&crate::skeleton::rot_y16(mido.yaw),&mido.limb_overrides())||pose.num_limbs<=15{return None;}
    crate::room::render_skeleton(model,pose,vram::mido_slots(),rotation,translation,position);
    // EnMd_PostLimbDraw transforms (400,0,0) at actual MIDO_LIMB_HEAD
    // (original limb16, cooked index15), including native head overrides.
    let offset=pose.rot[15].transform(psx_gte::math::Vec3I16::new(400,0,0));
    Some(core::array::from_fn(|axis|crate::nf::W::centi(position[axis],pose.pos[15][axis]+offset[axis]).0))
}


#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_spawn_currency")]
pub fn spawn_currency(props: &mut ActorSystem, drop: crate::collectible::Drop,
    position: [i32;3], random: &mut crate::collectible::Random) -> Result<u8,()> {
    props.spawn_currency(drop,position,random)
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_update_currency")]
#[optimize(size)]
pub fn update_currency(props: &mut ActorSystem, link:&Player, frame: u32, mut save:Option<&mut crate::save::SaveContext>,
    random: &mut crate::collectible::Random, col: Option<&Col<'_>>) -> u16 {
    let player=link.pos_units();
    #[cfg(all(feature="gatelock",feature="forestwalk"))]
    if option_env!("OOT_FOREST_HEAL").is_some() {unsafe{OOT_FAIRY=[0;4];}}
    #[cfg(target_arch="mips")] crate::navi::step_glints(false);
    for (slot, glow) in props.healers.iter_mut().zip(&mut props.healing_glows) {
        let Some(fairy)=slot else {continue};
        // The previous drawn waist is the body part En_Elf targets.
        let waist=player[1]+unsafe{crate::LINK_POSE.pos[1][1]}/100;
        if fairy.tick_q8(link.pos,link.shape_yaw,waist,save.is_some(),random) {
            if let Some(save)=save.as_deref_mut() { save.queue_health(crate::collectible::healing::HEAL); }
        }
        if fairy.expired() { *slot=None; *glow=None; continue; }
        // En_Elf's healing colors. These do not evict a villager's fairy.
        let pos=fairy.pos.map(|v|v>>8);
        *glow=Some(crate::room::fx::Glow{pos,halo_r:14,core_r:6,
            halo:(127,25,50),core:(127,110,110),pulse_q12:fairy.pulse,frame:u32::from(fairy.age)});
        #[cfg(all(feature="gatelock",feature="forestwalk"))]
        if option_env!("OOT_FOREST_HEAL").is_some() {unsafe{OOT_FAIRY=[pos[0],pos[1],pos[2],fairy.age as i32];}}
    }
    props.update_dropped_currency(link.pos,frame,random,|previous,mut next|{
        let Some(col)=col else{return(next,false);};
        use crate::nf::W;
        let p=previous.map(W::trunc);let n=next.map(W::trunc);
        if let Some((resolved,_))=col.sph_vs_wall(n,p,10,15){
            next[0]+=W::units(resolved[0]-n[0]);next[2]+=W::units(resolved[2]-n[2]);
        }
        if let Some((y,_))=col.entity_floor(next[0].trunc(),(next[1]+W::units(50)).trunc(),next[2].trunc()){
            if next[1]<=W::units(y){let grounded=next[1]<=previous[1];next[1]=W::units(y);return(next,grounded);}
        }
        (next,false)
    })
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_attention")]
pub fn attention(props: &ActorSystem, position: [i32;3], yaw: i16, focus_y: i32, navi: &mut crate::navi::Navi, link: &Player, hints: crate::navi::Hints, focus: Option<crate::dyna_owners::ActorOwner>, item_get: bool, save: &crate::save::SaveContext, eye: [i32;3], want: bool)
    -> Option<crate::actors::AttentionActor> {let talking=link.talk_actor()==Some(crate::navi::TALK_HANDLE); let tick=crate::navi::Tick{hints,focus:focus.map(|k|(k.profile,props.child_advice(k))),talking,in_cs:link.is_talking()||item_get,head:link.attention_focus,yaw:link.shape_yaw}; if let Some(k)=navi.tick(&tick,save){navi_talk_lights(k,eye,link.pos);} if want {props.attention_target(position,yaw,focus_y)} else {None}}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_npc_draw_records")]
pub fn npc_draw_records(props: &ActorSystem, out: &mut [crate::actors::NpcDraw;crate::actors::MAX_NPC_DRAWS],
    rotation: &psx_gte::math::Mat3I16, translation: [i32;3], radius: i32) -> usize {
    // The villagers' fairies (En_Elf FAIRY_KOKIRI, queued by the Villager tick) are drawn this frame beside Navi's glow.
    crate::room::fx::show_fairies();
    props.npc_draws(out,&|position|crate::room::sphere_in_view(position,radius,rotation,translation))
}



#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_retire_scene")]
pub fn retire_scene(props:&mut ActorSystem,babas:&mut Option<World>){
    // No model loans/colliders/parents may survive the scene owner retirement.
    assert!(babas.is_none(),"C7 Destroy must precede Forest pool retirement");
    props.retire_scene();
    crate::kankyo::reset();
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_reconstruct_scene")]
pub fn reconstruct_scene(props:&mut ActorSystem,room0:Option<&crate::actors::Oact>,room2:Option<&crate::actors::Oact>,room1:Option<&crate::actors::Oact>,
    flags:&crate::save::ActiveSceneFlags,col:Option<&Col>){props.reconstruct_forest(room0,room2,room1,flags,col);crate::kankyo::reset();}

/// The chest light's materials after a room's upload (Kokiri Forest only: the Forest kit's chest): cleared, then admitted again.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_admit_treasure_materials")]
pub fn admit_treasure_materials(models:&mut crate::gameplay_objects::Models)->Result<(),crate::loader::LoadError>{
    models.clear_chest_light_materials();models.admit_chest_light_materials()
}

/// Original Forest kit guards run before Navi while all model loans are live.
/// This root only reads resources; it never loads or retires its code owner.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_validate_resources")]
#[cfg_attr(target_arch="mips",optimize(size))]
pub fn validate_resources(objects:&crate::gameplay_objects::Models){
    if objects.grass_bank.as_ref().map_or(true, |_| !vram::grass_bush_slots().iter().all(|slot| slot.valid)
        || !vram::actor_model_slots(vram::ACTOR_MODEL_GRASS)[0].valid) {
        crate::tty::println(unsafe { core::str::from_utf8_unchecked(&GRASS_RESOURCE_ERROR) });
        loop {}
    }
    if objects.sword_bank.as_ref().map_or(true,|bank|
        !vram::sword_slots(true).iter().take(bank.held.num_textures as usize).all(|slot|slot.valid)
        || !vram::sword_slots(false).iter().take(bank.sheathed.num_textures as usize).all(|slot|slot.valid)) {
        crate::tty::println(unsafe { core::str::from_utf8_unchecked(&SWORD_RESOURCE_ERROR) });
        loop {}
    }
    if objects.baba_bank.as_ref().map_or(true,|bank|
        (0..6).any(|index|bank.part(index).map_or(true,|model|
            !vram::baba_slots(index).iter().take(model.num_textures as usize).all(|slot|slot.valid)))) {
        crate::tty::println(unsafe { core::str::from_utf8_unchecked(&BABA_RESOURCE_ERROR) });loop {}
    }
    // Mido has 16 textures. The same page holds 21 only during the Field
    // visit. Check the complete active model, including the eye slot.
    if objects.mido_skm.as_ref().map_or(true, |model| !mido_resources(model)
        || vram::mido_slots().get(..model.num_textures as usize)
            .map_or(true, |slots| !slots.iter().all(|slot| slot.valid))) {
        crate::tty::println(unsafe { core::str::from_utf8_unchecked(&MIDO_RESOURCE_ERROR) });
        loop {}
    }

}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.rodata")]
static GRASS_RESOURCE_ERROR: [u8;41]=*b"FATAL: native grass resources unavailable";
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.rodata")]
static SWORD_RESOURCE_ERROR: [u8;48]=*b"FATAL: native sword action resources unavailable";
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.rodata")]
static BABA_RESOURCE_ERROR: [u8;44]=*b"FATAL: native Karebaba resources unavailable";
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.rodata")]
static MIDO_RESOURCE_ERROR: [u8;40]=*b"FATAL: Mido native resources unavailable";

/// `Environment_AdjustLights(play, k, player->actor.projectedPos.z + 780, 0.2, 0.5)` while Navi talks (z_en_elf.c `func_80A04F94`),
/// over Kokiri's light setting (as `apply_scene_env` picks it): the fog's near edge pulled toward 780 units past Link by `k - 0.2`, the
/// fog colour to black by `5k`, the ambient and first light colours dimmed by `k / 2`. `k == 0` restores the setting. Link's view
/// depth is taken as his distance from the eye (`eye`, `link` Q8).
#[inline(always)] // into oot_forest_attention (as Navi::tick): code added before the props loop's callees moves them in the I-cache
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
fn navi_talk_lights(k: i32, eye: [i32; 3], link: [i32; 3]) {
    let scene = crate::scene_runtime::SceneId::Kokiri;
    let Some(e) = crate::env::Env::new(scene.env()) else { return };
    let s = if scene.env_fixed() { e.get(0) } else { e.start_setting(crate::NEW_GAME_DAY_TIME) };
    let d = [(link[0] - eye[0]) >> 8, (link[1] - eye[1]) >> 8, (link[2] - eye[2]) >> 8];
    let view_z = crate::fixed::isqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    let base = s.fog_near as i32;
    let near = base + (((view_z + 780 - base) * (k - 819).max(0)) >> 12);
    let scale = |c: (u8, u8, u8), f: i32| (((c.0 as i32 * f) >> 12) as u8, ((c.1 as i32 * f) >> 12) as u8, ((c.2 as i32 * f) >> 12) as u8);
    crate::room::set_fog(scale(s.fog_color, crate::fixed::ONE - (k * 5).min(crate::fixed::ONE)), near, s.z_far as i32);
    let dim = crate::fixed::ONE - k / 2;
    crate::room::set_env_lights(scale(s.ambient, dim), s.light1_dir, scale(s.light1_color, dim), s.light2_dir, s.light2_color);
}


#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",export_name="oot_forest_owl_dialogue")]
pub fn owl_dialogue(field: &mut crate::gameplay_objects::FieldBundle, dialogue: &mut crate::message::Dialogue<'_>,
    advance: bool, fill: bool, stick_y: i32, choices: &mut crate::message::ChoiceInput, flags: &mut crate::save::ActiveSceneFlags) -> crate::message::Update {
    use crate::message::{Message, Dialogue, Update};
    match dialogue.update_owned(advance, fill, stick_y, choices) {
        Update::Choice(index) => {
            // EnOwl_ConfirmKokiriMessage. No repeats from 2065, Yes advances to 2067.
            // Both the introduction and the repeat include the linked 2066 choice.
            let next = if index == 0 { 1 } else { 2 };
            if let Some(message) = Message::new(field.words[next]) {
                *dialogue = Dialogue::continued(message);
            }
            Update::Active
        }
        Update::Closed => {
            crate::music::stop_owl();
            let _ = flags.set_switch(crate::field::OWL_SWITCH, true);
            field.owl.leave();
            Update::Closed
        }
        other => other,
    }
}

#[cfg(all(feature="gatelock",feature="forestwalk"))]
#[no_mangle]
pub static mut OOT_FAIRY:[i32;4]=[0;4];
