//! Cached-frame mode roots. Numeric state stays in Play; borrowed UI assets
//! must close before this owner is evicted. No scene-code dependency is legal.

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_prepare_game_over")]
pub fn prepare_game_over(ui:&mut crate::game_over_ui::Ui)->Result<(),crate::loader::LoadError>{ui.prepare()}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_draw_game_over")]
pub fn draw_game_over(ui:&mut crate::game_over_ui::Ui, over:&crate::game_over::GameOver)->(){ui.draw(over)}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_close_game_over")]
pub fn close_game_over(ui:&mut crate::game_over_ui::Ui)->(){ui.close()}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_tick_game_over")]
pub fn tick_game_over(over:&mut crate::game_over::GameOver, input:crate::game_over::Input)->crate::game_over::Effect{over.tick_modal(input)}

/// The pause art into VRAM at an area load (`pause_ui::Ui::upload_art`); the Pause image draws it all session.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_upload_pause_art")]
pub fn upload_pause_art()->Result<(),crate::loader::LoadError>{crate::pause_ui::Ui::upload_art()}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_admit_models")]
pub fn admit_models(kit:crate::gameplay_objects::Kit,combat:bool,out:&mut core::mem::MaybeUninit<crate::gameplay_objects::Models>)->Result<(),crate::loader::LoadError>{crate::gameplay_objects::Models::admit_kit(kit,combat,out)}
/// The caller has drained all scene actors/renderers and evicted scene code.
/// Returned model views remain asset-backed, never borrowed from mode words.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_retire_models")]
pub unsafe fn retire_models(models:&mut crate::gameplay_objects::Models){models.retire();}

/// Return only the copied native entrance/transition decision. Transport,
/// code eviction and first target-frame ownership remain in resident Play.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_continue_request")]
pub fn continue_request(save:&mut crate::save::SaveContext,scene:u8,flags:&crate::save::ActiveSceneFlags)
    ->Result<Option<crate::scene_runtime::Transition>,crate::save::FlagError>{
    let index=save.continue_game(scene,flags)?;
    Ok(crate::scene_runtime::respawn(index).map(|route|{
        let mut transition=crate::scene_runtime::Transition::new(route);
        transition.tick=route.fade.ticks()-1;
        transition
    }))
}

/// A scene change's model swap, after the caller has retired every gameplay owner and installed Mode (`scene_change::advance` is
/// its only caller, so the code is in this image rather than resident): the old scene's models and bundle out, the pause art back
/// into VRAM if it was drawn over, the new scene's bundle and models in. Mode's own roots are called directly (the caller's lease
/// covers them) and the Consumer is not touched.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[cfg_attr(target_arch="mips",export_name="oot_mode_swap_models")]
pub fn swap_models(c:&mut crate::scene_change::ModelSwap<'_>,scene:crate::scene_runtime::SceneId,spawn:u8,
    desired_kit:crate::gameplay_objects::Kit)->Result<(),crate::loader::LoadError>{
    use crate::loader;
    if !*c.objects_retired {
        let mark=c.objects.mark;
        // SAFETY: the caller drained every model user and holds the Mode lease (as `retire_scene_models`).
        unsafe{retire_models(c.objects);}
        loader::release(mark);*c.objects_retired=true;
    }
    // The pause art goes back into VRAM here if game over or a cutscene drew over it (the pause reads nothing in play).
    if !crate::vram_map::pause_art_live(){upload_pause_art()?;}
    // Genuine scene unload: numeric pool/Dyna identities already passed original owned Destroy. All PRM/COL/message/model loans
    // are now absent.
    *c.rooms=[None;3];*c.tree_room_slot=None;*c.kokiri_col_bytes=None;c.prm.clear();*c.col=None;
    if let Some(mark)=c.forest_bundle_mark.take(){loader::release(mark);}
    if scene.follow_camera() {
        let room=crate::scene_runtime::spawn_room(scene,spawn);
        let bundle=crate::scene_bundle::load(crate::scene_runtime::SceneId::from_index(crate::scene_runtime::bundle_kind(scene)),room)?;
        *c.forest_bundle_mark=Some(bundle.mark);
        *c.rooms=bundle.rooms.map(Some);*c.kokiri_col_bytes=Some(bundle.collision);*c.tree_room_slot=bundle.slot;
        unsafe{crate::OOT_TREE_ROOM=room as u32;}
        *c.col=c.kokiri_col_bytes.and_then(crate::collision::Col::new);
    }
    // Select the house's actual child models and chest bundle.
    unsafe{crate::gameplay_objects::HOUSE_SCENE_ID=scene.original_id();}
    // The new set is written over the retired one (left as it was on an error).
    unsafe{crate::gameplay_objects::KIT_CAST=scene==crate::scene_runtime::SceneId::Kokiri;crate::gameplay_objects::KIT_FIELD=scene==crate::scene_runtime::SceneId::HyruleField;}
    let admitted=admit_models(desired_kit,desired_kit.combat(),c.objects.as_slot());
    unsafe{crate::gameplay_objects::KIT_CAST=true;crate::gameplay_objects::KIT_FIELD=false;}
    if let Err(error)=admitted {
        // No staged forest reference survives failed object admission or the exact rollback mark.
        *c.rooms=[None;3];*c.tree_room_slot=None;*c.kokiri_col_bytes=None;*c.col=None;
        if let Some(mark)=c.forest_bundle_mark.take(){loader::release(mark);}
        return Err(error);
    }
    *c.objects_retired=false;
    *c.construct_pending=desired_kit.combat()||matches!(desired_kit,crate::gameplay_objects::Kit::House|crate::gameplay_objects::Kit::Shop);
    Ok(())
}
