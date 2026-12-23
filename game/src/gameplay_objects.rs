//! Concrete post-nightmare actor object owners. Base rooms/COL/ChildSKM
//! precede mark and stay outside this owner. No callback/model borrow may
//! survive the modal scene retirement boundary.
use crate::{prm::Prm,skeleton::Skm,sword,shield_models,grass_models,dekubaba_bank,vram};
/// Copied scene ownership; never a bank or actor pointer. Retired is a loading
/// state, not a drawable fallback after the previous kit's arena was released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// `Shop`: the Kokiri Shop, the interior kit plus what its actor list needs (the Kokiri girl, En_Ko type 10, and her text in the
/// forest text pack; the blue rupee of its En_Wonder_Item 0x1250).
pub enum Kit { Forest, Interior, House, Shop, Dungeon, Boss, Retired }
impl Kit {
    /// Kits that run the full Player combat set: hurt and ledge clips.
    #[inline(always)]
    pub const fn combat(self) -> bool { matches!(self, Self::Forest | Self::Dungeon | Self::Boss) }
}
/// Gate telemetry of the room kit: `[live, base mark, end mark, mark after the last retire]` (loader marks in words). A round trip is clean when
/// the fourth equals the second.
#[no_mangle]
pub static mut OOT_ROOM_KIT:[u32;4]=[0;4];
/// The room kit is live between the marks `base` and `end`. Resident and out of line: the Door image's kit load (tree_door::run) reached the
/// static by a HI16 whose LO16 the compiler put past a branch, which the image's relocation pass refuses.
#[inline(never)]
pub(crate) fn publish_room_kit(base:u32,end:u32){
    // SAFETY: single-threaded telemetry.
    unsafe{OOT_ROOM_KIT[0]=1;OOT_ROOM_KIT[1]=base;OOT_ROOM_KIT[2]=end;}
}
/// The room kit left; `mark` is the loader mark after the release (out of line, as [`publish_room_kit`]).
#[inline(never)]
pub(crate) fn publish_room_kit_left(mark:u32){
    // SAFETY: single-threaded telemetry.
    unsafe{OOT_ROOM_KIT[0]=0;OOT_ROOM_KIT[3]=mark;}
}
/// The most chunks a room kit loads (the fixed chest set is 4, then up to 3 get-item models and their messages).
pub const MAX_ROOM_KIT_CHUNKS:usize=12;
// Overwriting a live set in place ([`Models::as_slot`]) drops nothing.
const _:()=assert!(!core::mem::needs_drop::<Models>());
pub struct Models {
    kit:Kit,
    pub mark:usize,
    pub action_mark:usize,
    pub guard_mark:usize,
    pub hurt_mark:usize,
    pub gossip:Option<Prm<'static>>,
    pub sign:Option<Prm<'static>>,
    pub rupee_green:Option<Prm<'static>>,
    pub rupee_blue:Option<Prm<'static>>,
    pub rupee_red:Option<Prm<'static>>,
    /// The recovery heart's drop quad (gItemDropDL with gDropRecoveryHeartTex); the forest and the Deku Tree both have grass. Its bundle also
    /// holds the placed heart's model ([`HEART_GET`]).
    pub heart_drop:Option<Prm<'static>>,
    pub kokiri_boy:Option<Skm<'static>>,
    pub kokiri_girl:Option<Skm<'static>>,
    pub mido_skm:Option<Skm<'static>>,
    pub chest_skm:Option<Skm<'static>>,
    pub chest_collision:Option<crate::collision::Col<'static>>,
    pub chest_light:Option<crate::chest_light_bank::Resources<'static>>,
    pub chest_light_workspace:Option<crate::chest_light_bank::Workspace<'static>>,
    pub sword_get:Option<Prm<'static>>,
    pub stick_get:Option<Prm<'static>>,
    /// Link's held Deku Stick (`gLinkChildLinkDekuStickDL`), Dungeon kit only; drawn flat, so it has no texture slot.
    pub held_stick:Option<Prm<'static>>,
    pub sword_bank:Option<sword::Bank<'static>>,
    pub shield_bank:Option<shield_models::Bank<'static>>,
    pub grass_bank:Option<grass_models::Bank<'static>>,
    pub baba_bank:Option<dekubaba_bank::Bank<'static>>,
    pub baba_model:Option<Skm<'static>>,
    pub treemouth_bytes:Option<&'static[u8]>,
    pub treemouth_model:Option<Prm<'static>>,
    /// Room 0's floor web (Bg_Ydan_Sp): the floor mesh, the broken-piece mesh and the raw floor collision. Dungeon kit only.
    pub web_floor:Option<Prm<'static>>,
    pub web_fragment:Option<Prm<'static>>,
    pub web_collision:Option<crate::collision::Col<'static>>,
    /// The Deku Nut get-item model (object_gi_nuts) and drop quad (gItemDropDL), Dungeon kit only; they share the rupee slots.
    pub nut_get:Option<Prm<'static>>,
    pub nut_drop:Option<Prm<'static>>,
    /// Obj_Syokudai (oot-puzzles): the wooden torch and the flame billboard, Dungeon kit only; they take the lair-only door block slot (torch) and the slot after it (flame).
    pub torch:Option<Prm<'static>>,
    pub flame:Option<Prm<'static>>,
    /// Obj_Switch (oot-puzzles, Puzzles owner): the floor plate, Dungeon kit only; it has the slot after the flame.
    pub switch:Option<Prm<'static>>,
    /// Bg_Ydan_Sp's wall web (oot-puzzles), Dungeon kit only; slot 13.
    pub web_wall:Option<Prm<'static>>,
    /// The push block model is loaded (it lives in [`PUSHBLOCK`], not here: a `Prm` in this struct is copied down the deepest stack path four times).
    pub pushblock:bool,
    /// The Deku Tree's Door_Shutter models (door 1, door 2, the metal bars) and Link's start at the bars dropping behind him. Dungeon kit only.
    pub door_bank:Option<crate::tree_door_bank::Bank<'static>>,
    /// Link's scripted pose clips: the door surprise and the lair's (Dungeon, Boss); the Deku Tree's ending's cue poses (Forest, loaded
    /// with the kit while the blue warp's arrival waits, `ending::PARTS`).
    pub door_surprise:Option<Skm<'static>>,
    /// The Deku Tree's ending's scripts (`ending::Blobs`), with its bundle (Forest, while the blue warp's arrival waits).
    pub ending_scripts:Option<crate::ending::Blobs>,
    /// Farore over the ending's Part7 (Demo_Effect `DEMO_EFFECT_GOD_LGT_FARORE`): the aura, the goddess and the light shower, with its bundle;
    /// then Part9's light (Demo_Effect `DEMO_EFFECT_LIGHT`, gEffFlash1DL; Din's blue orb in the cutscene map's bundle). The aura's cook
    /// carries the light's and the shower's textures, which keep none of their own, so the aura's set ([`vram::ENDING_SET`]) holds all
    /// three and the goddess has the next ([`vram::ENDING_BODY_SET`]); both are dungeon-model sets past Saria's, absent from the Forest kit.
    pub goddess:Option<[Prm<'static>;4]>,
    /// Saria's farewell's script (OTCM blob, script bytes), with its bundle (Forest, while the farewell waits for its Lost Woods load,
    /// `farewell::PARTS`), and Saria's spawn (`farewell::saria_spawn`); her bridge skeleton goes to [`SARIA`], Link's hand holding the
    /// Fairy Ocarina to the reward's slot set and his cue poses to [`Self::door_surprise`].
    pub farewell:Option<(&'static [u8],&'static [u8],([i32;3],i16))>,
    /// Hyrule Field's first-arrival pan (OTCM blob, script bytes), from the Field's bundle while the pan waits (`field::PENDING`).
    pub field_intro:Option<FieldBundle>,
    /// The Deku scrubs (En_Hintnuts, module 15): the skeleton with the flower and the nut as extra limbs, and the hint texts (`HTX1`). Dungeon kit only.
    pub scrub_bytes:Option<&'static [u8]>,
    pub scrub_text:Option<&'static [u8]>,
    /// Gohma's bank (module 16 draws it), Boss kit only.
    pub gohma_bytes:Option<&'static [u8]>,
    /// Gohma's children (En_Goma, object_gol): the larva's skeleton rides the Mido slot, the egg and the shell fragment two model slots.
    pub egg:Option<Prm<'static>>,
    /// The boss's heart container text (`0x00C6`), Boss kit only; its model rides the Deku Stick get-item slot.
    pub heart_text:Option<&'static [u8]>,
    /// The Deku Stick's (forest, Deku Tree) and Deku Nut's (Deku Tree) get-item texts.
    pub stick_text:Option<&'static [u8]>,
    pub nut_text:Option<&'static [u8]>,
    /// The kit's text pack (`text_pack::message`): the messages its talks open, loaded with the kit. `None` for a kit without one.
    pub texts:Option<&'static [u8]>,
    /// The room kit's reward model and message (the chest's get-item), loaded with the room kit (`room_kit_load`) and nowhere else.
    pub reward:Option<Prm<'static>>,
    pub reward_text:Option<crate::message::Message<'static>>,
    /// The recovery heart a kit gives (`chest_site::kit_heart`, the small chest beside the big one, or `chest_site::heart_reward`, room 3's): its
    /// message. Its model is the Dungeon kit's placed heart ([`HEART_GET`], slot set `vram::ACTOR_MODEL_HEART_GET`).
    pub kit_heart:Option<crate::message::Message<'static>>,
    /// The blue warp's portal cone (`gWarpPortalDL`), Boss kit only, in the Deku Nut get-item slot (the lair has no Baba).
    pub warp:Option<Prm<'static>>,
    /// The block that falls into the lair's doorway (`gGohmaDoorDL`), Boss kit only.
    pub door_block:Option<Prm<'static>>,
    pub fragment:Option<Prm<'static>>,
    pub focus_bank:Option<Skm<'static>>,
    pub guard_bank:Option<Skm<'static>>,
    pub hurt_bank:Option<Skm<'static>>,
    /// Native ledge clips of one weapon variant, loaded on top of the hurt clips (which stay
    /// resident, so a hit is always handled) while a climb is wanted. Forest only.
    forest_dive: Option<&'static [u8]>,
    pub ledge_bank:Option<Skm<'static>>,
    /// The resident ledge variant is the weapon-free one.
    pub ledge_free:bool,
    /// Loader marks just above the hurt clips and just above the ledge clips.
    slot_end:usize,
    ledge_end:usize,
    /// The room kit (`room_kit_load`): the loader marks around its chunks and their views. `room_kit_live`: a kit is resident.
    room_kit_base:usize,
    room_kit_end:usize,
    room_kit_live:bool,
    room_kit_chunks:[Option<&'static [u8]>;MAX_ROOM_KIT_CHUNKS],
}
/// The shared body of every resident clip admission below: load and validate `chunk` at `expect`
/// into `slot`; returns the loader mark above it. A failure releases back to `expect`.
#[inline(never)]
#[optimize(size)]
/// The Deku Tree's ending's bundle (`ending::PARTS`) as Link's pose bank and the Emerald, read while the blue warp's arrival waits; none otherwise. Its own function: inlined
/// into `Models::load`, its error path shared a HI16 across a jump with another, which the image's relocation pass refuses.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
fn ending_views()->Result<(Option<Skm<'static>>,Option<Prm<'static>>,Option<crate::ending::Blobs>,Option<[Prm<'static>;4]>),crate::loader::LoadError>{
    use crate::{ending,loader::LoadError};
    // SAFETY: single-threaded; set by the lair's warp before the scene change that loads this kit.
    if !unsafe{crate::ENDING_PENDING}{return Ok((None,None,None,None));}
    let mut parts=[None;ending::BUNDLE_PARTS];
    let bundle=crate::loader::load_result(ending::bundle_chunk(unsafe{crate::ENDING_HOP}.map_or(ending::SCENE_KOKIRI,|h|h.scene)))?;
    let count=crate::chunk_bundle::parts(bundle,&mut parts);
    if !matches!(count,Some(n) if n>=ending::PARTS){return Err(LoadError::Format);}
    // A creation-story scene: its own actors' parts and their state, for the Story owner (`story::bind`), with the bundle's lifetime.
    crate::story::bind(unsafe{crate::ENDING_HOP}.filter(|h|h.scene!=ending::SCENE_KOKIRI).map(|_|bundle))?;
    // A creation-story scene's sky (ending::PART_SKY), uploaded as its part starts: the cutscene map's layer 5 has its own after it.
    unsafe{crate::ENDING_SKY=parts[ending::PART_SKY+usize::from(crate::ENDING_HOP.is_some_and(|h|h.scene==ending::SCENE_CUTSCENE_MAP&&h.layer==5))];}
    let poses=parts[ending::PART_POSES].and_then(Skm::new).ok_or(LoadError::Format)?;
    let emerald=parts[ending::PART_EMERALD].and_then(Prm::new).ok_or(LoadError::Format)?;
    let script=|i:usize|->Result<(&'static [u8],&'static [u8],&'static [u8],&'static [u8]),LoadError>{let p=|k:usize|parts[ending::PART_SCRIPTS+4*i+k].ok_or(LoadError::Format);
        Ok((p(0)?,p(1)?,p(2)?,p(3)?))};
    let model=|i:usize|parts[i].and_then(Prm::new).ok_or(LoadError::Format);
    let goddess=[model(ending::PART_GODDESS)?,model(ending::PART_GODDESS+1)?,model(ending::PART_GODDESS+2)?,model(ending::PART_GODDESS+3)?];
    Ok((Some(poses),Some(emerald),Some([script(0)?,script(1)?,script(2)?]),Some(goddess)))
}
/// Saria's farewell's bundle (`farewell::PARTS`, one CD read with the Forest kit while the farewell waits): its script, Saria's bridge
/// skeleton, Link's hand holding the Fairy Ocarina, his cue poses and Saria's spawn. Out of line in the Mode image, as `ending_views` (its error path inlined into `Models::load`
/// would share a HI16 across a jump).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[optimize(size)]
fn farewell_views()->Result<(Option<(&'static [u8],&'static [u8],([i32;3],i16))>,Option<Skm<'static>>,Option<Prm<'static>>,Option<Skm<'static>>),crate::loader::LoadError>{
    use crate::{farewell,loader::LoadError};
    // SAFETY: single-threaded; set by the scene change's trigger before the load that reads this kit.
    if !unsafe{crate::scene_change::FAREWELL_PENDING}{return Ok((None,None,None,None));}
    let mut parts=[None;farewell::PARTS];
    if crate::chunk_bundle::parts(crate::loader::load_result(crate::CHUNK_FAREWELL)?,&mut parts)!=Some(farewell::PARTS){return Err(LoadError::Format);}
    let part=|i:usize|parts[i].ok_or(LoadError::Format);
    let saria=Skm::new(part(farewell::PART_SARIA)?).ok_or(LoadError::Format)?;
    let ocarina=Prm::new(part(farewell::PART_OCARINA)?).ok_or(LoadError::Format)?;
    let link=Skm::new(part(farewell::PART_LINK)?).ok_or(LoadError::Format)?;
    let spawn=crate::actors::Oact::new(part(farewell::PART_ACTORS)?).as_ref().and_then(farewell::saria_spawn).ok_or(LoadError::Format)?;
    Ok((Some((part(farewell::PART_SCRIPT)?,part(farewell::PART_SCRIPT+1)?,spawn)),Some(saria),Some(ocarina),Some(link)))
}
#[optimize(size)]
fn admit_clip(slot:&mut Option<Skm<'static>>,expect:usize,chunk:u32,dive:&mut Option<&'static [u8]>)->Result<usize,crate::loader::LoadError> {
    use crate::loader::{self,LoadError};
    if loader::mark()!=expect{return Err(LoadError::Arena);}
    let loaded=loader::load_result(chunk).and_then(|b|{
        let b=if chunk==crate::CHUNK_CLIPS_NO_BLOCKS {
            // Chunk 262 reads both banks in one transfer. Only publish the second view on success.
            let mut parts=[None;2];
            if crate::chunk_bundle::parts(b,&mut parts)!=Some(2) ||
                !parts[1].and_then(Skm::new).as_ref().is_some_and(crate::player::dive::bank_valid) {
                return Err(LoadError::Format);
            }
            *dive=parts[1];
            parts[0].ok_or(LoadError::Format)?
        } else {b};
        Skm::new(b).filter(|bank|match chunk {
        crate::CHUNK_FOCUS_ANIMS=>crate::player_focus_bank::valid(bank),
        crate::CHUNK_GUARD_ANIMS=>crate::shield_guard::Guard::bank_valid(bank),
        crate::CHUNK_CLIPS=>crate::player::ledge::bank_valid(bank,0),
        crate::CHUNK_CLIPS_NO_BLOCKS=>crate::player::ledge::bank_valid(bank,crate::player::ledge::BANK_BLOCKS|crate::player::ledge::BANK_KICK),
        crate::CHUNK_CLIPS_LAIR=>crate::player::ledge::bank_valid(bank,crate::player::ledge::BANK_LAIR),
        crate::CHUNK_CLIPS_TREE=>crate::player::ledge::bank_valid(bank,crate::player::ledge::BANK_SLOPE|crate::player::ledge::BANK_CARRY),
        _=>crate::player_hit::Hurt::bank_valid(bank),
    }).ok_or(LoadError::Format)});
    match loaded {
        Ok(bank)=>{*slot=Some(bank);Ok(loader::mark())},
        Err(error)=>{*dive=None;loader::release(expect);Err(error)},
    }
}
/// Saria (En_Sa, `object_sa`), Forest kit only: a static beside the kit (not a [`Models`] field, which the scene load's stack path
/// copies), read by the actor upload (`vram::upload_gameplay_actors`), the villager update's frame counts and the villager draw.
pub static mut SARIA: Option<Skm<'static>> = None;
/// Fado's head (En_Ko `ENKO_TYPE_CHILD_FADO`, `sHead` KO_FADO from object_fa) on the girl's skeleton and clips, Forest kit only: a
/// static as [`SARIA`], read by the actor upload and the villager draw.
pub static mut FADO: Option<Skm<'static>> = None;
/// The placed recovery heart's model (object_gi_heart's gGiRecoveryHeartDL, `GetItem_Draw(GID_RECOVERY_HEART)`), with the drop quad in
/// every kit that has it: a static beside the kit, as [`SARIA`] (a `Prm` in [`Models`] is copied down the scene load's stack path).
/// Read by the actor upload (`vram::upload_gameplay_actors`) and the placed heart's draw.
pub static mut HEART_GET: Option<Prm<'static>> = None;
/// The sword chest precedes entry to the Tree. On returning with both
/// weapons the seed bundle replaces that already collected reward model.
static mut FOREST_SEEDS: bool = false;
pub fn select_pickups(save:&crate::save::SaveContext) {
    // SAFETY: single-threaded selection before a scene model transaction.
    unsafe { FOREST_SEEDS = save.inventory.items[6] == 6 && save.inventory.owned_equipment & 1 != 0; }
}
pub struct SeedItems {
    pub drop: Prm<'static>,
    pub held: Prm<'static>,
    pub text: &'static [u8],
}
static mut SEED_ITEMS: Option<SeedItems> = None;
pub fn seeds() -> Option<&'static SeedItems> {
    // SAFETY: the kit owns the arena and clears its views before retirement.
    unsafe { (*core::ptr::addr_of!(SEED_ITEMS)).as_ref() }
}
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
fn seed_views(bytes: &'static [u8]) -> Result<(), crate::loader::LoadError> {
    use crate::loader::LoadError::Format;
    let mut parts = [None;3];
    if crate::chunk_bundle::parts(bytes,&mut parts) != Some(3) { return Err(Format); }
    let drop = parts[0].and_then(Prm::new).ok_or(Format)?;
    let held = parts[1].and_then(Prm::new).ok_or(Format)?;
    let text = parts[2].ok_or(Format)?;
    if drop.num_textures != 3 || held.num_textures != 2 ||
        crate::message::Message::new(text).map(|m|m.text_id) != Some(0xdc) { return Err(Format); }
    // SAFETY: single-threaded kit installation, before first actor upload.
    unsafe { SEED_ITEMS = Some(SeedItems {drop,held,text}); }
    Ok(())
}
/// The recovery heart's bundle (`CHUNK_HEART_DROP`): the drop quad (gItemDropDL with gDropRecoveryHeartTex, a dropped heart) and the
/// get-item heart (a placed one). Out of line in the Mode image, as `farewell_views`.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
fn heart_views(bytes:Option<&'static [u8]>)->Result<(Option<Prm<'static>>,Option<Prm<'static>>),crate::loader::LoadError>{
    use crate::loader::LoadError;
    let Some(bytes)=bytes else{return Ok((None,None))};
    let mut parts=[None;2];
    if crate::chunk_bundle::parts(bytes,&mut parts)!=Some(2){return Err(LoadError::Format);}
    let model=|i:usize|parts[i].and_then(Prm::new).ok_or(LoadError::Format);
    Ok((Some(model(0)?),Some(model(1)?)))
}
/// The Kokiri Forest cast's texel bundle (`CHUNK_CAST_TEXELS`, `chunk-cp --texel-bundle`), loaded at arena word `start`: the Kokiri
/// boy and girl (one skeleton pair), Saria, Fado, Mido and the chest, each without the pixels of the textures no blink rewrites
/// (`skeleton::TexDesc::tail_offset`), then those pixels, the texel tail, bound for the actor atlas upload, which gives it back.
/// Sets [`SARIA`] and [`FADO`], returns the pair, Mido and the chest. Out of line in the Mode image, as `heart_views`.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
fn cast_views(bytes:&'static [u8],start:usize,
    #[cfg(feature="castgear")] gear:&mut Option<[&'static [u8];3]>)->Result<[Skm<'static>;4],crate::loader::LoadError>{
    use crate::loader::LoadError;
    const COUNT: usize = if cfg!(feature="castgear") {9} else {6};
    let mut parts=[None;COUNT];
    if crate::chunk_bundle::parts(bytes,&mut parts)!=Some(COUNT){return Err(LoadError::Format);}
    #[cfg(not(feature="castgear"))]
    let [Some(pair),Some(saria),Some(fado),Some(mido),Some(chest),Some(tail)]=parts else{return Err(LoadError::Format)};
    #[cfg(feature="castgear")]
    let [Some(pair),Some(saria),Some(fado),Some(mido),Some(chest),Some(sw),Some(sh),Some(sl),Some(tail)]=parts else{return Err(LoadError::Format)};
    #[cfg(feature="castgear")]
    { *gear = Some([sw,sh,sl]); }
    let (boy,girl)=crate::chunk_bundle::skm_pair(pair).ok_or(LoadError::Format)?;
    let mut views=[None;6];
    for (view,part) in views.iter_mut().zip([boy,girl,saria,fado,mido,chest]){*view=Skm::new(part);}
    let [Some(boy),Some(girl),Some(saria),Some(fado),Some(mido),Some(chest)]=views else{return Err(LoadError::Format)};
    // SAFETY: single-threaded; the kit load runs before any upload or draw that reads them. Saria's bridge skeleton, when the
    // farewell brought it, stays hers.
    unsafe { if SARIA.is_none(){SARIA=Some(saria);} FADO=Some(fado); }
    // The tail is the bundle's last part: word aligned, ending the chunk, so it spans the arena words from its offset to the mark.
    crate::vram::bind_texel_tail(tail,start+(tail.as_ptr() as usize-bytes.as_ptr() as usize)/4,crate::loader::mark());
    Ok([boy,girl,mido,chest])
}
/// Set by scene admission before the house kit is read. The original child
/// layer selects the villagers or homeowner, and Mido's chests.
pub static mut HOUSE_SCENE_ID: u8 = 0;
/// The Forest kit carries the Kokiri Forest cast (the Kokiri, Saria, Fado and Mido, the Kokiri Sword chest with its light and
/// get-item model, the Deku Tree's mouth) only for Kokiri Forest itself: the Lost Woods and Hyrule Field place none of them.
/// Set by the scene change for the scene it loads and put back to `true` after, so every other load keeps the whole kit.
pub static mut KIT_CAST: bool = true;
/// The Forest kit is loading for Hyrule Field: it reads the Field's bundle ([`field_views`]). Set by the scene change as [`KIT_CAST`].
pub static mut KIT_FIELD: bool = false;
/// The pan and the owl's two rigs and conversation live for the Field visit.
/// The actor atlas can use the girl and Mido pages here because the village
/// cast never loads on the Field.
pub struct FieldBundle {
    pub owl: crate::field::Owl,
    pub pan: (&'static [u8], &'static [u8]),
    pub perch: Skm<'static>,
    pub flight: Skm<'static>,
    pub words: [&'static [u8]; 3],
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
#[optimize(size)]
fn field_views(cast:bool,woods:bool)->Result<Option<FieldBundle>,crate::loader::LoadError>{
    use crate::{field,loader::{self,LoadError},minimap,scene_runtime::SceneId};
    // SAFETY: single-threaded; set by the scene change before the kit load.
    let (scene, chunk) = if unsafe { KIT_FIELD } {
        (SceneId::HyruleField, crate::CHUNK_FIELD_ARRIVAL)
    } else if cast {
        (SceneId::Kokiri, crate::CHUNK_MINIMAP)
    } else if woods {
        (SceneId::LostWoods, crate::CHUNK_WOODS_MINIMAP)
    } else {
        return Ok(None);
    };
    if scene != SceneId::HyruleField && minimap::loaded() == scene.original_id() {
        return Ok(None);
    }
    let mark=loader::mark();
    let bytes = loader::load_result(chunk)?;
    if scene != SceneId::HyruleField {
        minimap::load(bytes, scene.original_id());
        loader::release(mark);
        return Ok(None);
    }
    let mut parts=[None;field::PARTS];
    // The Field keeps its bundle while it is live: the music's day parts play from it (music::field_day), and the pan waits in it.
    if crate::chunk_bundle::parts(bytes,&mut parts)!=Some(field::PARTS){return Err(LoadError::Format);}
    let [Some(otcm),Some(script),Some(map),Some(day),Some(a),Some(b),Some(first),Some(repeat),Some(end)]=parts else{return Err(LoadError::Format)};
    minimap::load(map,scene.original_id());
    crate::music::field_day(Some(day));
    let perch = Skm::new(a).ok_or(LoadError::Format)?;
    let flight = Skm::new(b).ok_or(LoadError::Format)?;
    if (perch.num_limbs, perch.num_anims, perch.num_textures) != (15, 1, 16)
        || (flight.num_limbs, flight.num_anims, flight.num_textures) != (20, 4, 21) {
        return Err(LoadError::Format);
    }
    let words = [first, repeat, end];
    for (bytes, id) in words.into_iter().zip([0x2064, 0x2065, 0x2067]) {
        if crate::message::Message::new(bytes).map(|m| m.text_id) != Some(id) {
            return Err(LoadError::Format);
        }
    }
    Ok(Some(FieldBundle { owl: field::Owl::new(), pan: (otcm, script), perch, flight, words }))
}
/// A house's chest rewards (`chest_site::HOUSE_PARTS`, with the house kit; `None` in every other kit): the get-item models and the
/// messages, in part order. A static beside the kit, as [`HEART_GET`].
static mut HOUSE_REWARDS: Option<([Prm<'static>; 2], [crate::message::Message<'static>; 3])> = None;
/// A Kokiri house's chest bundle ([`crate::chest_site::house_bundle`]): the chest skeleton and collision for its En_Box, and the rewards into
/// [`HOUSE_REWARDS`]. Out of line in the Mode image, as `heart_views`.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
fn house_chest_views()->Result<(Option<Skm<'static>>,Option<crate::collision::Col<'static>>),crate::loader::LoadError>{
    use crate::{chest_site::HOUSE_PARTS,loader::LoadError,message::Message};
    // SAFETY: single-threaded; set by the scene change before the kit load, read once here. No view of an earlier kit survives.
    let scene=unsafe{HOUSE_REWARDS=None;HOUSE_SCENE_ID};
    let Some(bundle)=crate::chest_site::house_bundle(scene) else{return Ok((None,None));};
    let mut parts=[None;2+HOUSE_PARTS.len()];
    if crate::chunk_bundle::parts(crate::loader::load_result(bundle)?,&mut parts)!=Some(parts.len()){return Err(LoadError::Format);}
    // No closures: they would be outlined into the resident image.
    let [Some(skm),Some(collision),Some(green),Some(blue),Some(t0),Some(t1),Some(t2)]=parts else{return Err(LoadError::Format)};
    let (Some(skm),Some(collision))=(Skm::new(skm),crate::collision::Col::new_dynamic(collision)) else{return Err(LoadError::Format)};
    let (Some(green),Some(blue))=(Prm::new(green),Prm::new(blue)) else{return Err(LoadError::Format)};
    let (Some(t0),Some(t1),Some(t2))=(Message::new(t0),Message::new(t1),Message::new(t2)) else{return Err(LoadError::Format)};
    let rewards=([green,blue],[t0,t1,t2]);
    // SAFETY: single-threaded; the kit load runs before any upload or draw that reads it.
    unsafe{HOUSE_REWARDS=Some(rewards);}
    Ok((Some(skm),Some(collision)))
}
/// A house chest's reward model ([`HOUSE_REWARDS`]; the heart is the kit's placed heart, [`HEART_GET`]) and its slot set.
#[inline(never)]
fn house_reward_model(id:u8)->Option<(&'static Prm<'static>,usize)>{
    // SAFETY: single-threaded; both views are cleared by `Models::retire` before the kit is released.
    let (models,_)=unsafe{(*core::ptr::addr_of!(HOUSE_REWARDS)).as_ref()}?;
    match id {
        0x4c=>Some((&models[0],vram::ACTOR_MODEL_RUPEE_GREEN)),
        0x4d=>Some((&models[1],vram::ACTOR_MODEL_RUPEE_BLUE)),
        0x48=>unsafe{(*core::ptr::addr_of!(HEART_GET)).as_ref()}.map(|m|(m,vram::ACTOR_MODEL_HEART_GET)),
        _=>None,
    }
}
/// A house chest's reward message with text `id` ([`HOUSE_REWARDS`]).
#[inline(never)]
fn house_reward_message(id:u16)->Option<&'static crate::message::Message<'static>>{
    // SAFETY: as `house_reward_model`.
    unsafe{(*core::ptr::addr_of!(HOUSE_REWARDS)).as_ref()}.and_then(|(_,texts)|texts.iter().find(|m|m.text_id==id))
}
/// A house chest's rupee get-item model in its slot set (`0`: green, `1`: blue), for the actor upload ([`Models::prms`]).
#[inline(never)]
fn house_rupee(k:usize)->Option<&'static Prm<'static>>{
    // SAFETY: as `house_reward_model`.
    unsafe{(*core::ptr::addr_of!(HOUSE_REWARDS)).as_ref()}.map(|(models,_)|&models[k])
}
/// The Dungeon kit's push block model (oot-puzzles): a static, so that [`Models`] does not grow by a `Prm` (the struct is copied down the scene load's stack path).
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
static mut PUSHBLOCK: core::mem::MaybeUninit<Prm<'static>> = core::mem::MaybeUninit::uninit();

impl Models {
    /// The caller drains old actor/draw/CD users and clears/releases the old
    /// Models mark before invoking this Mode-owned factory. Interior geometry,
    /// keeper, shop shelves and their get-item presentation remain separate
    /// allocations admitted after this kit. Base ChildSKM/rooms/COL precede it.
    /// Nothing publishes on a failed load; a poisoned CD transfer cannot free
    /// or reuse its pending destination through loader::release.
    /// The set is written into `out` (left as it was on an error): a `Models` is about 2.3 KB, and returned by value it was copied
    /// in every frame between here and the caller, on the scene change's deepest stack.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    pub fn admit_kit(kit:Kit,combat:bool,out:&mut core::mem::MaybeUninit<Self>)->Result<(),crate::loader::LoadError> {
        if kit==Kit::Retired || (matches!(kit,Kit::Interior|Kit::House|Kit::Shop) && combat) {
            return Err(crate::loader::LoadError::Format);
        }
        let mark=crate::loader::mark();
        let loaded=Self::load(kit,combat,mark,out);
        if loaded.is_err(){unsafe{SEED_ITEMS=None;}crate::loader::release(mark);}
        loaded
    }
    /// A live set as the slot [`Self::admit_kit`] writes a new one into: overwriting it drops nothing (a `Models` holds views only).
    pub fn as_slot(&mut self)->&mut core::mem::MaybeUninit<Self>{
        // SAFETY: MaybeUninit<T> has T's layout, and only a whole valid Models is ever written through the slot.
        unsafe{&mut *(self as *mut Self).cast::<core::mem::MaybeUninit<Self>>()}
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    fn load(kit:Kit,_combat:bool,mark:usize,out:&mut core::mem::MaybeUninit<Self>)->Result<(),crate::loader::LoadError> {
        use crate::{loader::{self,LoadError},*};
        macro_rules! view {($ctor:path,$id:expr)=>{$ctor(loader::load_result($id)?).ok_or(LoadError::Format)?};}
        let forest=kit==Kit::Forest;
        // A Kokiri house (the interior kit plus what its actor list draws and says): the Kokiri bodies (En_Ko types 7..11 in
        // the Know-It-All Brothers' and the twins' houses), the recovery heart (Saria's house's four En_Item00) and the house
        // text pack, which holds the house Kokiri's lines.
        let house=kit==Kit::House;
        // The Kokiri Shop: the girl (En_Ko type 10, her own chunk) and her lines (the shop's text pack, which the shop's goods and keeper
        // read too), and the blue rupee its En_Wonder_Item drops into Link's hands (z_en_wonder_item.c, params 0x1250).
        let shop=kit==Kit::Shop;
        // SAFETY: single-threaded; set by the scene change before this load.
        let cast=forest&&unsafe{KIT_CAST};
        // The Field has no Karebaba or Deku Baba. The Field roster and its
        // wall flags are covered by field_kit_has_no_push_surfaces_or_baba_spawns.
        let field_set=forest&&unsafe{KIT_FIELD};
        // A Kokiri house has no Gossip Stone: its pots (Obj_Tsubo, object_tsubo) ride that slot.
        let gossip=if forest{Some(view!(Prm::new,CHUNK_GOSSIP))}else if house{Some(view!(Prm::new,crate::CHUNK_HOUSE_POT))}else{None};
        let sign=if forest{Some(view!(Prm::new,CHUNK_SIGN))}else{None};
        // Mido's and Saria's homes have no child En_Ko. Read the standalone
        // homeowner in place of the larger pair, even if the story hides them.
        // SAFETY: single-threaded, set with KIT_CAST before the kit is loaded.
        let home = unsafe { HOUSE_SCENE_ID };
        let mido_house=house && home==crate::villager::SCENE_MIDOS_HOUSE;
        let saria_house=house && home==crate::villager::SCENE_SARIAS_HOUSE;
        // Pots in Link's, the twins' and the brothers' homes. The other
        // homes have no pots and Mido's get-item models use these slots.
        let pots=house && !mido_house && !saria_house;
        let rupee_green=if forest||pots||kit==Kit::Dungeon||kit==Kit::Boss{Some(view!(Prm::new,CHUNK_RUPEE_GREEN))}else{None};
        let rupee_blue=if forest||shop||pots{Some(view!(Prm::new,CHUNK_RUPEE_BLUE))}else{None};
        let rupee_red=if forest{Some(view!(Prm::new,CHUNK_RUPEE_RED))}else{None};
        let heart_bytes=if forest||house||kit==Kit::Dungeon||kit==Kit::Boss{Some(loader::load_result(CHUNK_HEART_DROP)?)}else{None};
        let (heart_drop,heart_get)=heart_views(heart_bytes)?;
        // SAFETY: single-threaded; the kit load runs before any upload or draw that reads it.
        unsafe { HEART_GET = heart_get; }
        #[cfg(feature="gatelock")]
        crate::actors::reset_placed_hearts();
        // The boy and the girl are one chunk (`chunk_bundle::skm_pair`): the os_anime clips both play are stored once. The Kokiri Forest
        // cast (the pair, Saria, Fado, Mido and the chest) comes last, in the texel bundle (`cast_views`).
        let kokiri=if mido_house||saria_house{None}else if house{Some(crate::chunk_bundle::skm_pair(loader::load_result(CHUNK_KOKIRI_BODIES)?).ok_or(LoadError::Format)?)}else{None};
        let kokiri_boy=match kokiri{Some((boy,_))=>Some(Skm::new(boy).ok_or(LoadError::Format)?),None=>None};
        let kokiri_girl=match kokiri{Some((_,girl))=>Some(Skm::new(girl).ok_or(LoadError::Format)?),None=>None};
        // The shop's only Kokiri is the girl: her own chunk, without the boy the bodies' chunk carries.
        let kokiri_girl=if shop{Some(view!(Skm::new,CHUNK_KOKIRI_GIRL))}else{kokiri_girl};
        // Saria's farewell brings her bridge skeleton (her own, with the bridge clips and her sad eyes) in place of En_Sa's.
        let (farewell,bridge,ocarina,farewell_poses)=if forest{farewell_views()?}else{(None,None,None,None)};
        // The mandatory bridge cutscene hides the HUD and exits straight
        // into the Field. Preserve its contiguous disc reads. A later
        // playable entry uses the Woods map regardless of the room.
        let field_intro = if forest {
            let woods = home == crate::scene_runtime::SceneId::LostWoods.original_id()
                && farewell.is_none();
            field_views(cast, woods)?
        } else { None };
        // SAFETY: single-threaded; the kit load runs before any upload or draw that reads it. The cast's Saria and Fado and its texel
        // tail follow below.
        let saria=if saria_house{Some(view!(Skm::new,CHUNK_SARIA))}else{bridge};
        unsafe { SARIA = saria; FADO = None; }
        crate::vram::bind_texel_tail(&[],0,0);
        // The Deku Tree has no Mido: the Skulltula model rides his slot (the texture atlas and the model are per kit).
        let mido_skm=if mido_house{Some(view!(Skm::new,CHUNK_MIDO))}else if kit==Kit::Dungeon{Some(view!(Skm::new,CHUNK_SKULLTULA))}else if kit==Kit::Boss{Some(view!(Skm::new,CHUNK_LARVA))}else{None};
        // A Kokiri house with chests (Mido's) reads its chest set and their rewards in one bundle (`chest_site::house_bundle`).
        let (house_chest,house_chest_collision)=if house{house_chest_views()?}else{(None,None)};
        let chest_skm=house_chest;
        let chest_collision=if cast{Some(view!(crate::collision::Col::new_dynamic,CHUNK_CHEST_COLLISION))}else{house_chest_collision};
        // Seed drops become possible in the Tree itself, then on return to
        // the forest with the Slingshot. These two branches are size-checked.
        let seed_cast=forest&&unsafe{FOREST_SEEDS};
        if seed_cast||kit==Kit::Dungeon||kit==Kit::Boss{seed_views(loader::load_result(CHUNK_SEED_ITEMS)?)?;}
        let sword_get=if cast&&!seed_cast{Some(view!(Prm::new,CHUNK_KOKIRI_SWORD_GET))}else{None};
        let stick_get=if forest||kit==Kit::Dungeon{Some(view!(Prm::new,CHUNK_DEKU_STICK_GET))}else if kit==Kit::Boss{Some(view!(Prm::new,CHUNK_HEART_MODEL))}else{None};
        // Only Kokiri Forest can share the cast's upload lifetime. All other
        // kits keep their own texels, including Forest without the cast.
        let bundled_gear=cast && cfg!(feature="castgear");
        #[allow(unused_mut)]
        let mut gear=if bundled_gear{None}else{Some([
            loader::load_result(CHUNK_SWORD_ACTION)?,
            loader::load_result(CHUNK_DEKU_SHIELD_MODELS)?,
            // Not in the shop: its restrictions (scene_table restrictions, flags3 0x15) keep every C item but the ocarina, so the
            // Slingshot is never out there; an empty bank uploads and draws nothing (`vram::sling_bank`).
            if shop{&[]}else{loader::load_result(CHUNK_SLING_MODELS)?},
        ])};
        // Room 0 of the Deku Tree has five EnKusa bushes.
        let grass=kit.combat();
        let grass_bytes=if grass{loader::load_result(CHUNK_GRASS_MODELS)?}else{&[]};
        let grass_bank=if grass{Some(grass_models::Bank::parse(grass_bytes).ok_or(LoadError::Format)?)}else{None};
        // The Deku Tree's room 0 floor web (kit-exclusive like the bushes' bank above).
        let dungeon=kit==Kit::Dungeon;
        let held_stick=if dungeon{Some(view!(Prm::new,CHUNK_HELD_STICK))}else{None};
        let web_floor=if dungeon{Some(view!(Prm::new,CHUNK_WEB_FLOOR))}else{None};
        let web_fragment=if dungeon{Some(view!(Prm::new,CHUNK_WEB_FRAGMENT))}else{None};
        let web_collision=if dungeon{Some(view!(crate::collision::Col::new_dynamic,CHUNK_WEB_COLLISION))}else{None};
        let boss=kit==Kit::Boss;
        let nut_get=if dungeon{Some(view!(Prm::new,CHUNK_NUT_GET))}else{None};
        let warp=if boss{Some(view!(Prm::new,CHUNK_WARP))}else{None};
        let door_block=if boss{Some(view!(Prm::new,CHUNK_GOHMA_DOOR))}else{None};
        let nut_drop=if dungeon||boss{Some(view!(Prm::new,CHUNK_NUT_DROP))}else{None};
        let torch=if dungeon{Some(view!(Prm::new,CHUNK_TORCH_WOODEN))}else{None};
        let flame=if dungeon{Some(view!(Prm::new,CHUNK_TORCH_FLAME))}else{None};
        let switch=if dungeon{Some(view!(Prm::new,CHUNK_SWITCH_FLOOR))}else{None};
        // Obj_Switch's eye (room 4): the open eye as the model, the half-shut and shut eyes as two more textures of its slot set.
        let eye=if dungeon{Some(loader::load_result(CHUNK_SWITCH_EYE)?)}else{None};
        let eye_half=if dungeon{Some(loader::load_result(CHUNK_SWITCH_EYE_HALF)?)}else{None};
        let eye_shut=if dungeon{Some(loader::load_result(CHUNK_SWITCH_EYE_SHUT)?)}else{None};
        let web_wall=if dungeon{Some(view!(Prm::new,CHUNK_WEB_WALL))}else{None};
        let pushblock=dungeon;
        if dungeon{let model:Prm<'static>=view!(Prm::new,CHUNK_PUSHBLOCK);unsafe{(*core::ptr::addr_of_mut!(PUSHBLOCK)).write(model);}}
        let door_bank=if dungeon||boss{Some(crate::tree_door_bank::Bank::new(loader::load_result(if boss{CHUNK_LAIR_DOOR}else{CHUNK_TREE_DOOR})?).ok_or(LoadError::Format)?)}else{None};
        // The Deku Tree's ending waits for the blue warp's arrival: its bundle (one CD read, `ending::PARTS`) rides with the Forest kit,
        // the Emerald in the reward's slot set (the Forest kit has no room kit).
        let (ending_poses,emerald,ending_scripts,goddess)=if forest{ending_views()?}else{(None,None,None,None)};
        let door_surprise=if dungeon||boss{Some(view!(Skm::new,if boss{CHUNK_LAIR_LINK}else{CHUNK_DOOR_SURPRISE}))}else{ending_poses.or(farewell_poses)};
        let scrub_bytes=if dungeon{Some(loader::load_result(CHUNK_SCRUB)?)}else{None};
        let scrub_text=if dungeon{Some(loader::load_result(CHUNK_SCRUB_TEXT)?)}else{None};
        let gohma_bytes=if boss{loader::load_result(CHUNK_GOHMA_BANK)?}else{&[]};
        let gohma_bank=if boss{Some(gohma_bytes)}else{None};
        let egg=if boss{Some(view!(Prm::new,CHUNK_EGG))}else{None};
        let fragment=if boss{Some(view!(Prm::new,CHUNK_FRAGMENT))}else{None};
        // Keep the heart reward and Navi's Gohma advice in one lair-only HTX1 bank.
        let lair=if boss{Some(loader::load_result(CHUNK_LAIR_TEXT)?)}else{None};
        let heart_text=lair.and_then(|bank|crate::text_pack::htx(bank,0x00c6));
        let stick_text=if forest||dungeon{Some(crate::STICK_MSG_BLOB)}else{None};
        let nut_text=if dungeon{Some(crate::NUT_MSG_BLOB)}else{None};
        // The shop's pack is verbatim (no decode buffer); the shop's own code reads it through `shop_assets::TEXT_PACK`.
        let texts=if forest{Some(crate::text_pack::admit(loader::load_result(CHUNK_TEXT_FOREST)?)?)}
            else if house{Some(crate::text_pack::admit(loader::load_result(CHUNK_TEXT_HOUSE)?)?)}else{lair};
        // The shop's own pack (verbatim, no decode buffer) holds the girl's lines and Navi's hints with the keeper's and the goods'.
        let texts=if shop{Some(loader::load_result(CHUNK_SHOP_TEXTS)?)}else{texts};
        // SAFETY: single-threaded; the kit loads before any message of the visit opens. The shop's own code reads it there.
        if shop { unsafe { crate::shop_assets::TEXT_PACK = texts; } }
        let baba_bytes=if forest&&!field_set||dungeon{loader::load_result(CHUNK_BABA_MODELS)?}else{&[]};
        let baba_bank=if !baba_bytes.is_empty(){Some(dekubaba_bank::Bank::new(baba_bytes).ok_or(LoadError::Format)?)}else{None};
        let baba_model=baba_bank.as_ref().and_then(|b|b.part(0));
        if (forest&&!field_set||dungeon) && baba_model.is_none(){return Err(LoadError::Format);}
        // Raw object bytes are validated by the admitted original actor Init,
        // after Mode is evicted; no Mode-to-Bg_Treemouth call or cold borrow.
        let treemouth_bytes=if cast{Some(loader::load_result(CHUNK_TREEMOUTH_BANK)?)}else{None};
        let treemouth_model=if cast{Some(view!(Prm::new,CHUNK_TREEMOUTH_MODEL))}else{None};
        let chest_light=if cast{Some(crate::chest_light_bank::Resources::load(
            crate::chest_light_bank::ResourceIds{geometry:137,curve:138})?)}else{None};
        let chest_light_workspace=match chest_light.as_ref(){
            Some(resources)=>Some(crate::chest_light_bank::Workspace::reserve(resources)?),None=>None,
        };
        // The cast last, so that its texel tail is the top of the arena when the actor atlas has uploaded it (`vram::bind_texel_tail`).
        let views=if cast{let start=loader::mark();Some(cast_views(loader::load_result(CHUNK_CAST_TEXELS)?,start,#[cfg(feature="castgear")] &mut gear)?)}else{None};
        let [sword_bytes,shield_bytes,sling_bytes]=gear.ok_or(LoadError::Format)?;
        let sword_bank=Some(sword::Bank::parse(sword_bytes).ok_or(LoadError::Format)?);
        let shield_bank=Some(shield_models::Bank::parse(shield_bytes).ok_or(LoadError::Format)?);
        // Parsed where it is drawn (`vram::sling_bank`): kept out of `Models`, which the scene load passes by value.
        if !sling_bytes.is_empty(){crate::sling_models::Bank::parse(sling_bytes).ok_or(LoadError::Format)?;}
        let (kokiri_boy,kokiri_girl,mido_skm,chest_skm)=if let Some(v)=views{(Some(v[0]),Some(v[1]),Some(v[2]),Some(v[3]))}
            else{(kokiri_boy,kokiri_girl,mido_skm,chest_skm)};
        // The Dungeon kit's Dyna pool images (oot-puzzles): plain zeroed arena words the pool writes its generated COL boxes into.
        if dungeon{crate::dyna_pool::attach(loader::reserve_scene_words(crate::dyna_pool::IMAGE_WORDS)?);}
        // Action clips follow code admission. Their numeric controllers survive
        // modal/room reloads, while no animation slice crosses a cold-code load.
        let action_mark=loader::mark();
        let guard_mark=action_mark;
        let hurt_mark=action_mark;
        let focus_bank=None;
        let guard_bank=None;
        let hurt_bank=None;
        // Publish rebinding slices only after the entire set validates.
        vram::bind_sword_bank(sword_bytes);vram::bind_shield_bank(shield_bytes);vram::bind_sling_bank(sling_bytes);
        vram::bind_grass_bank(grass_bytes);vram::bind_baba_bank(baba_bytes);vram::bind_gohma_bank(gohma_bytes);vram::bind_scrub_bank(scrub_bytes.unwrap_or(&[]),9);
        vram::bind_eye([eye.unwrap_or(&[]),eye_half.unwrap_or(&[]),eye_shut.unwrap_or(&[])]);
        out.write(Self{kit,mark,action_mark,guard_mark,hurt_mark,gossip,sign,rupee_green,rupee_blue,rupee_red,heart_drop,
            kokiri_boy,kokiri_girl,mido_skm,chest_skm,chest_collision,chest_light,chest_light_workspace,sword_get,stick_get,held_stick,sword_bank,shield_bank,
            grass_bank,baba_bank,baba_model,treemouth_bytes,treemouth_model,web_floor,web_fragment,web_collision,nut_get,nut_drop,torch,flame,switch,web_wall,pushblock,door_bank,door_surprise,scrub_bytes,scrub_text,gohma_bytes:gohma_bank,egg,fragment,heart_text,stick_text,nut_text,texts,warp,door_block,focus_bank,guard_bank,hurt_bank,
            ending_scripts,goddess,farewell,field_intro,reward:emerald.or(ocarina),reward_text:None,kit_heart:None,forest_dive:None,ledge_bank:None,ledge_free:false,slot_end:0,ledge_end:0,room_kit_base:0,room_kit_end:0,room_kit_live:false,room_kit_chunks:[None;MAX_ROOM_KIT_CHUNKS]});
        Ok(())
    }
    /// A room's extra assets (`room_kit_load`), loaded on top of the combat clips and the clip bank for as long as the room needs them. The caller installs the owner
    /// images the kit needs first (`ensure_live`, which no callback inside a lease may do); `room_kit_load` then loads the chunks in the order given. The clip bank
    /// stays where it is (a room change neither releases nor reloads it), so ledges, climbs and block pushing keep working in the room.
    /// The overlay half (inside the Door owner): read the kit as a few chunks (`chest_site::kit_bundle`: one bundle chunk holding the parts in the order the views
    /// expect, then room 3's torch stand and the gold set), each read's textures uploaded and its bytes settled before the next read lands on them, record the marks,
    /// bind the chest's views and the light. Fails without side effects on the arena (everything the call took is released). `room_kit_leave` gives it back.
    #[inline(always)]
    pub fn room_kit_load(&mut self,bundle:u32,parts:usize,scratch:Option<&mut [u32]>,#[cfg(feature="slotkit")] tail:Option<&'static [u8]>)->Result<(),crate::loader::LoadError>{
        use crate::loader::{self,LoadError};
        if !self.kit.combat()||self.hurt_bank.is_none()||self.room_kit_live||parts>MAX_ROOM_KIT_CHUNKS{return Err(LoadError::Format);}
        // The clip bank is the top of the stack now: anything else above it would be released with the kit.
        if loader::mark()!=self.slot_end{return Err(LoadError::Arena);}
        let base=loader::mark();
        self.room_kit_base=base;
        // The kit's textures go after the scene's atlas, each read's after the one before.
        let mut bands=vram::KitBands::new();
        if let Err(error)=self.room_kit_reads(bundle,parts,scratch,#[cfg(feature="slotkit")] tail,&mut bands){
            psx_gpu::wait_idle();
            if let Some(workspace)=self.chest_light_workspace.as_mut(){workspace.clear_materials();}
            self.unbind_room_views();
            loader::release(base);self.room_kit_live=false;self.room_kit_end=0;self.room_kit_chunks=[None;MAX_ROOM_KIT_CHUNKS];
            return Err(error);
        }
        // Both kinds of kit (a chest kit, a room's list bundle) are live from here: `room_kit_leave` clears the word for either.
        publish_room_kit(base as u32,self.room_kit_end as u32);
        Ok(())
    }
    /// [`Self::room_kit_load`]'s reads, in the order `tools/arena-pack-check.rs` follows: the bundle (uploaded, then settled: a chest kit's texel tail
    /// goes), room 3's torch stand, the gold set's head and token, the light's workspace, the gold's world.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    fn room_kit_reads(&mut self,bundle:u32,parts:usize,scratch:Option<&mut [u32]>,#[cfg(feature="slotkit")] tail:Option<&'static [u8]>,bands:&mut vram::KitBands)->Result<(),crate::loader::LoadError>{
        use crate::loader::{self,LoadError};
        let end_of=|bytes:&[u8]|bytes.as_ptr() as usize+bytes.len();
        let list=crate::chest_site::ROOM_LIST_CHUNKS.contains(&bundle);
        if list != scratch.is_some() { return Err(LoadError::Format); }
        let bytes=match scratch {
            Some(slot) => loader::load_into(bundle,slot)?,
            None => loader::load_result(bundle)?,
        };
        let mut views=[None;MAX_ROOM_KIT_CHUNKS];
        #[cfg(feature="slotkit")]
        let valid = match tail {
            // Only the kits of rooms 2 and 10 (252, 254) are paired with their room slot, and always.
            Some(extra) => matches!(bundle, 252 | 254) && parts == 10 && crate::chunk_bundle::slot_parts(bytes, extra, &mut views),
            None => !matches!(bundle, 252 | 254) && crate::chunk_bundle::parts(bytes, &mut views) == Some(parts),
        };
        #[cfg(not(feature="slotkit"))]
        let valid = crate::chunk_bundle::parts(bytes, &mut views) == Some(parts);
        if !valid{return Err(LoadError::Format);}
        self.room_kit_end=loader::mark();self.room_kit_live=true;self.room_kit_chunks=views;
        // A room bundle (the room's actor list and its models): the models' textures, nothing to bind.
        if list{
            let room=(bundle-176) as u8;
            // A room with placed eggs (room 7): its models' slot sets first, then the larva, the egg and the fragment take the next three.
            let models=crate::chest_site::eggs_part(room).map_or(crate::chest_site::room_models(room).len(),|at|at+2);
            bands.read(&[],&[],&[],vram::Slots::Chest,Some(&views[1..=models]));
            // Texture uploads are complete. The actor list, mesh tables and
            // any clip banks now move out of the room slot as a single allocation.
            let live=&mut self.room_kit_chunks[..parts];
            // SAFETY: the null pass only measures. Each part starts on a word
            // in a sector-aligned slot. The new arena allocation is disjoint
            // and sized by the same walk over the unchanged parts.
            unsafe {
                let words=crate::chunk_bundle::settle(live,0)/4;
                let storage=loader::reserve_scene_words(words)?;
                crate::chunk_bundle::settle(live,storage.as_mut_ptr() as usize);
            }
            self.room_kit_end=loader::mark();
        }else{
            // A kit whose models came in the room slot has none of their bytes in its own words.
            let paired={#[cfg(feature="slotkit")]{tail.is_some()}#[cfg(not(feature="slotkit"))]{false}};
            self.bind_room_chest(bundle,parts,paired,end_of(bytes),bands)?;
            // Room 3's torch stand: a read of its own on the settled kit, settled in turn.
            if let Some((chunk,at,k))=crate::chest_site::kit_model_chunk(bundle){
                let model=loader::load_result(chunk)?;
                bands.read(&[],&[],model,vram::Slots::Room(k),None);
                self.room_kit_chunks[at]=Some(model);
                self.settle_room_kit(at,at+1,end_of(model));
            }
        }
        // The room's Gold Skulltulas' set (`chunk_bundle::split_head`): the head with the limbs, whose pixels go once they are in VRAM, then the
        // token, of which the table and the blobs the draw reads stay, right behind the head's kept bytes: together the set's bundle.
        let gold=crate::chest_site::bundle_gold(bundle);
        if let Some(at)=gold{
            let head=loader::load_result(crate::chest_site::GOLD_CHUNKS[0])?;
            let (limbs,texels,keep)=crate::chunk_bundle::split_head(head).ok_or(LoadError::Format)?;
            bands.read(limbs,texels,&[],vram::Slots::Gold,None);
            let kept=texels.as_ptr() as usize;
            self.room_kit_cut(end_of(head),kept);
            let token=loader::load_result(crate::chest_site::GOLD_CHUNKS[1])?;
            if token.as_ptr() as usize!=kept||keep>token.len(){return Err(LoadError::Format);}
            bands.read(&[],&[],token,vram::Slots::Gold,None);
            self.room_kit_cut(end_of(token),kept+((keep+3)&!3));
            // SAFETY: the head's kept bytes and the token's are one run of the kit's words, released with it.
            self.room_kit_chunks[at]=Some(unsafe{core::slice::from_raw_parts(head.as_ptr(),kept-head.as_ptr() as usize+keep)});
        }
        // Dungeon Map. Read on the settled bundle, before the light
        // workspace, so the final sector can use its future space.
        #[cfg(not(feature="nomusic"))]
        if bundle == 253 {
            let pair = loader::load_result(385)?;
            if pair.len() != 11872 { return Err(LoadError::Format); }
            // SAFETY: exactly two byte arrays, alignment one. Released
            // only after unbind_room_views clears the music borrow.
            crate::music::map_kit(Some(unsafe { &*pair.as_ptr().cast() }));
        }
        if !list{self.bind_room_light()?;}
        if let Some(at)=gold{
            let set=self.room_kit_chunk(at);
            let world=self.room_kit_reserve(crate::gold::GOLD_WORDS).and_then(|memory|crate::gold::World::reserve(memory,set));
            // SAFETY: single-threaded; the Skullwall owner's roots borrow it one at a time, and `room_kit_leave` takes it back.
            unsafe{crate::gold::GOLD=world;}
        }
        Ok(())
    }
    /// Parts `first..last` of the kit have their textures in VRAM: close them up over the bytes no draw reads (`chunk_bundle::settle`) and give the
    /// arena back everything from their kept end to `top`, the end of the last read (a chest kit's texel tail goes with it). Nothing points into
    /// those parts yet (they are read through `room_kit_chunk`), and the uploads copied them with the CPU.
    #[inline(always)]
    fn settle_room_kit(&mut self,first:usize,last:usize,top:usize){
        let Some(to)=self.room_kit_chunks.get(first).copied().flatten().map(|part|part.as_ptr() as usize) else{return};
        // SAFETY: the parts lie one after another in the kit's own arena words, each on a word, and move only down.
        let to=unsafe{crate::chunk_bundle::settle(&mut self.room_kit_chunks[first..last],to)};
        self.room_kit_cut(top,to);
    }
    /// Give the arena back the kit's words from `to` to `top` (the end of the last read, the loader's mark).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    fn room_kit_cut(&mut self,top:usize,to:usize){
        crate::loader::release(crate::loader::mark()-(((top+3)&!3)-to)/4);
        self.room_kit_end=crate::loader::mark();
    }
    /// Release the room kit's chunks (exactly what `room_kit_load` loaded: the arena returns to the mark below it). Owner images stay installed until the scene's
    /// code is retired. A no-op without a kit; refused (`false`) when anything was loaded above the kit. Runs inside the Door owner.
    #[inline(always)]
    pub fn room_kit_leave(&mut self)->bool{
        if !self.room_kit_live{return true;}
        if self.chest_skm.is_some(){
            psx_gpu::wait_idle();
            if let Some(workspace)=self.chest_light_workspace.as_mut(){workspace.clear_materials();}
        }
        self.unbind_room_views();vram::clear_room_models();
        unsafe{crate::gold::GOLD=None;}
        if crate::loader::mark()!=self.room_kit_end{return false;}
        crate::loader::release(self.room_kit_base);
        self.room_kit_live=false;self.room_kit_end=0;self.room_kit_chunks=[None;MAX_ROOM_KIT_CHUNKS];
        publish_room_kit_left(crate::loader::mark() as u32);
        true
    }
    /// `words` of storage for the room's own actors, reserved inside the kit (on top of it, so `room_kit_leave` releases them with it):
    /// `None` without a kit or when anything was loaded above it.
    pub fn room_kit_reserve(&mut self,words:usize)->Option<&'static mut [u32]>{
        if !self.room_kit_live||crate::loader::mark()!=self.room_kit_end{return None;}
        let memory=crate::loader::reserve_scene_words(words).ok()?;
        self.room_kit_end=crate::loader::mark();
        Some(memory)
    }
    /// All the kit's chunks are loaded and resident.
    #[inline]
    pub fn room_kit_ready(&self)->bool{self.room_kit_live}
    /// The `i`th chunk of the resident kit (the order of `RoomKit::chunks`).
    #[inline]
    pub fn dive_bank(&self, room:u8)->Option<Skm<'static>>{
        self.forest_dive.or_else(||self.room_kit_chunk(crate::chest_site::dive_part(room)?)).and_then(Skm::new)
    }
    pub fn room_kit_chunk(&self,i:usize)->Option<&'static [u8]>{self.room_kit_chunks.get(i).copied().flatten()}
    pub fn kit(&self)->Kit{self.kit}
    /// The room's models the kit carries after its chest's reward: free play's hand places them again (`vram::upload_ocarina_hand`).
    #[inline(always)]
    pub fn room_models_after_reward(&self)->&[Option<&'static [u8]>]{self.room_kit_chunks.get(crate::chest_site::KIT_PARTS.len()+2..).unwrap_or(&[])}
    /// The Deku Tree room kit's chest (chunks in the order `chest_site::kit_bundle` gives: the chest skeleton and collision, the light's curve and
    /// geometry, then the reward's model and message, the room's models and the heart's message, the skeleton's texel tail last), part one: the
    /// textures uploaded after the scene's atlas, the reward and what follows it settled (only the reward and its message in a kit `paired`
    /// with its room slot) and the texel tail given back, then the views. Part two, `bind_room_light`. Both run inside `room_kit_load`, in the
    /// Door owner.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn bind_room_chest(&mut self,bundle:u32,parts:usize,paired:bool,top:usize,bands:&mut vram::KitBands)->Result<(),crate::loader::LoadError>{
        use crate::loader::LoadError;
        let first=crate::chest_site::KIT_PARTS.len();
        if self.chest_skm.is_some()||parts<=first{return Err(LoadError::Format);}
        let chunk=|i:usize|self.room_kit_chunks.get(i).copied().flatten();
        let (Some(skm),Some(collision),Some(texels))=(chunk(0),chunk(1),chunk(parts-1)) else{return Err(LoadError::Format)};
        let skm=Skm::new(skm).ok_or(LoadError::Format)?;
        let collision=crate::collision::Col::new_dynamic(collision).ok_or(LoadError::Format)?;
        // A kit with a reward has its message; a recovery heart's model is the Dungeon kit's placed heart, so such a kit has no model and the message
        // is part 4.
        let rewarded=parts>first+1;
        let heart_reward=crate::chest_site::heart_reward(bundle);
        let model=rewarded&&!heart_reward;
        // (`black_box`: one copy of the upload and the settle, not one for each value of `model`.)
        bands.read(chunk(0).unwrap_or(&[]),texels,if core::hint::black_box(model){chunk(first).unwrap_or(&[])}else{&[]},vram::Slots::Chest,
            Some(self.room_kit_chunks.get(first+2..parts-1).unwrap_or(&[])));
        self.settle_room_kit(first,if paired{first+2}else{parts-1},top);
        // The views of the settled parts: the reward's model and message, and the heart the kit gives (room 3's reward, or the small chest's).
        let chunk=|i:usize|self.room_kit_chunks.get(i).copied().flatten();
        let reward=if model{Some(chunk(first).and_then(Prm::new).ok_or(LoadError::Format)?)}else{None};
        let reward_text=if model{Some(chunk(first+1).and_then(crate::message::Message::new).ok_or(LoadError::Format)?)}else{None};
        let heart_at=if heart_reward{Some(first)}else{crate::chest_site::heart_bundle_room(bundle).map(crate::chest_site::heart_text)};
        // The heart's model is the Dungeon kit's placed heart ([`HEART_GET`]), loaded for as long as the room kit.
        let kit_heart=match heart_at.filter(|_|rewarded){
            Some(at)=>Some(chunk(at).and_then(crate::message::Message::new).ok_or(LoadError::Format)?),
            None=>None,
        };
        self.chest_skm=Some(skm);self.chest_collision=Some(collision);self.reward=reward;self.reward_text=reward_text;self.kit_heart=kit_heart;
        Ok(())
    }
    /// Part two (after the room's texture-animation setup): the light's resources from the kit's chunks, its workspace reserved INSIDE the kit
    /// (so `room_kit_leave` still releases exactly to its base) and its materials. Everything it calls is inlined into it, in the Door owner,
    /// once (inlined into `room_kit_reads`, the optimiser copied it into each of the paths after the gold reads).
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_door.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn bind_room_light(&mut self)->Result<(),crate::loader::LoadError>{
        use crate::loader::{self,LoadError};
        let chunk=|i:usize|self.room_kit_chunks.get(i).copied().flatten();
        let (Some(curve),Some(geometry))=(chunk(2),chunk(3)) else{return Err(LoadError::Format)};
        let resources=crate::chest_light_bank::Resources::from_chunks(curve,geometry)?;
        let mut workspace=crate::chest_light_bank::Workspace::reserve(&resources)?;
        if !workspace.admit_materials(){return Err(LoadError::Format);}
        self.chest_light=Some(resources);self.chest_light_workspace=Some(workspace);
        // The workspace sits inside the kit: `room_kit_leave` releases exactly to the base.
        self.room_kit_end=loader::mark();
        Ok(())
    }
    /// Gate builds' view of the arena stack: `[loader mark, slot_end, ledge_end, flags, round trip]` (flags: ledge bank, hurt clips, kit live, light workspace).
    #[cfg(feature="gatelock")]
    pub fn gate_words(&self)->[u32;5]{
        [crate::loader::mark() as u32,self.slot_end as u32,self.ledge_end as u32,
            u32::from(self.ledge_bank.is_some())|u32::from(self.hurt_bank.is_some())<<1|u32::from(self.room_kit_live)<<2|u32::from(self.chest_light_workspace.is_some())<<3,
            // SAFETY: single-threaded telemetry. The mark after the last retire minus the kit's base: 0 after a clean round trip.
            unsafe{OOT_ROOM_KIT[3].wrapping_sub(OOT_ROOM_KIT[1])}]
    }
    /// Drop every view `bind_room_chest` made (they point into the kit, which is about to be released). The light's materials go first, GPU drained.
    #[inline(never)]
    #[optimize(size)]
    fn unbind_room_views(&mut self){
        #[cfg(not(feature="nomusic"))]
        crate::music::map_kit(None);
        // The GPU is drained and the light's materials cleared by the callers (`room_kit_leave`, `retire_all_clips`).
        if !self.room_kit_live||self.chest_skm.is_none()||self.kit!=Kit::Dungeon{return;}
        self.chest_skm=None;self.chest_collision=None;self.chest_light=None;self.chest_light_workspace=None;self.reward=None;self.reward_text=None;self.kit_heart=None;
        vram::clear_room_chest();
    }
    /// The model and VRAM actor-model slot set of a get-item the chest flow presents. The sword, the nut and the kit's rewards (the
    /// Slingshot, Compass, Map and the keys) have their own; every other id keeps the stick's slot set (the stick pickup, and the heart
    /// container whose model the boss kit puts in `stick_get`). A kit reward is `None` until its room kit is admitted.
    #[optimize(size)]
    pub fn reward_model(&self,id:u8)->Option<(&Prm<'static>,usize)>{
        if id==0x48&&self.kit_heart.is_some(){self.heart_get().map(|m|(m,crate::vram::ACTOR_MODEL_HEART_GET))}
        else if self.kit==Kit::House{house_reward_model(id)}
        else if id==0x27{self.sword_get.as_ref().map(|m|(m,crate::vram::ACTOR_MODEL_KOKIRI_SWORD_GET))}
        else if id==0x3c{seeds().map(|s|(&s.held,crate::vram::ACTOR_MODEL_SEED_GET))}
        else if id==0x02{self.nut_get.as_ref().map(|m|(m,crate::vram::ACTOR_MODEL_NUT_GET))}
        else if crate::chest_site::is_kit_reward(id){self.reward.as_ref().map(|m|(m,crate::vram::ACTOR_MODEL_REWARD))}
        else{self.stick_get.as_ref().map(|m|(m,crate::vram::ACTOR_MODEL_DEKU_STICK_GET))}
    }
    #[inline(never)]
    #[optimize(size)]
    pub fn pickup_text(&self,id:u8)->&'static [u8] {
        match id {
            2=>self.nut_text,
            0x3c=>seeds().map(|s|s.text),
            _=>self.heart_text.or(self.stick_text),
        }.unwrap_or(&[])
    }
    /// The message of a kit reward with text `id`.
    pub fn reward_message(&self,id:u16)->Option<&crate::message::Message<'static>>{
        self.reward_text.as_ref().filter(|m|m.text_id==id).or_else(||self.kit_heart.as_ref().filter(|m|m.text_id==id))
            .or_else(||house_reward_message(id))
    }
    /// Invoke AFTER the room's texture-animation setup and actor uploads.
    /// In the Forest image (its `admit_treasure_materials` root), installed wherever the Forest kit is. AA Draw never constructs a rect.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
    pub fn admit_chest_light_materials(&mut self)->Result<(),crate::loader::LoadError>{
        match self.chest_light_workspace.as_mut(){
            Some(workspace) if self.kit==Kit::Forest=>{
                // The root cleared the materials just before, so the only refusal is a room whose own composites fill the composite
                // region: Kokiri Forest's meadow (room 1), where the ending's grass and bark (Scene_DrawConfigKokiriForest segments 0x0A
                // and 0x0B, 128x128 and 32x32) leave no place for the light's two 128x64 layers. No chest opens there (the Forest kit's
                // chest is room 2's, whose room has the space: player-check `forest_chest_rooms_leave_the_treasure_light_its_layers`), so
                // the light has no destinations in such a room and gets them again in the next room that has them; its draw still
                // refuses a light without them.
                let _=workspace.admit_materials();Ok(())
            }
            // A Forest kit without the Kokiri Forest cast (the Lost Woods, Hyrule Field: KIT_CAST) has no chest light at all.
            None if matches!(self.kit,Kit::Interior|Kit::Shop|Kit::Dungeon|Kit::Boss)||self.chest_light.is_none()=>Ok(()),
            _=>Err(crate::loader::LoadError::Format),
        }
    }
    /// Native Pause retains World/Light and below-action resources, but its
    /// subsequent room upload invalidates texture destinations. Drain actual
    /// GPU users before clearing the material loan, not merely a view flag.
    /// Inlined into each image that calls it (Mode's model retirement, the Forest's material root).
    #[inline(always)]
    pub fn clear_chest_light_materials(&mut self){
        psx_gpu::wait_idle();
        if let Some(workspace)=self.chest_light_workspace.as_mut(){workspace.clear_materials();}
    }
    /// The placed recovery heart's model ([`HEART_GET`]), if the kit has loaded it.
    #[inline(never)]
    pub fn heart_get(&self)->Option<&Prm<'static>>{
        // SAFETY: single-threaded; `HEART_GET` views the kit, which is released only after `retire` cleared it.
        unsafe{(*core::ptr::addr_of!(HEART_GET)).as_ref()}
    }
    /// The push block model, if the kit has loaded it.
    pub fn pushblock_ref(&self)->Option<&Prm<'static>>{
        // SAFETY: `PUSHBLOCK` was written by `load` when `pushblock` was set, and the kit it views is released only with the kit.
        if self.pushblock{Some(unsafe{(*core::ptr::addr_of!(PUSHBLOCK)).assume_init_ref()})}else{None}
    }
    /// The complete scene cast, before a room kit appends to the atlas.
    /// Interiors have a different roster and do not use this path.
    #[inline(never)]
    #[optimize(size)]
    pub fn upload_actor_atlas(&self, link: &Skm<'_>) {
        let (girl, mido) = if let Some(bundle) = &self.field_intro {
            (Some(&bundle.perch), Some(&bundle.flight))
        } else {
            (self.kokiri_girl.as_ref(), self.mido_skm.as_ref())
        };
        vram::upload_gameplay_actors(link, self.kokiri_boy.as_ref(), girl, mido, self.chest_skm.as_ref(), &self.prms(), self.rupee_green.as_ref());
    }
    #[optimize(size)]
    pub fn prms(&self)->[Option<&Prm<'static>>;vram::NUM_ACTOR_MODELS] {
        [self.gossip.as_ref().or(self.web_floor.as_ref()).or(self.egg.as_ref()),self.grass_bank.as_ref().map(|b|&b.grass),self.sign.as_ref().or(self.web_fragment.as_ref()).or(self.fragment.as_ref()),self.nut_get.as_ref().or(self.warp.as_ref()).or(house_rupee(0)),self.rupee_blue.as_ref().or(self.nut_drop.as_ref()).or(house_rupee(1)),self.rupee_red.as_ref().or(self.door_bank.as_ref().map(|b|&b.models[0])),self.sword_get.as_ref().or(self.door_bank.as_ref().map(|b|&b.models[1])),self.stick_get.as_ref(),self.treemouth_model.as_ref().or(self.door_bank.as_ref().map(|b|&b.models[2])),self.heart_drop.as_ref(),self.door_block.as_ref().or(self.torch.as_ref()),self.flame.as_ref(),self.switch.as_ref(),self.web_wall.as_ref().or(self.goddess.as_ref().map(|g|&g[0])),self.pushblock_ref().or(self.goddess.as_ref().map(|g|&g[1])),self.reward.as_ref()]
    }
    /// The cast's texel tail went back to the arena after the actor upload (`vram::upload_gameplay_actors`): the clips start where it
    /// did. A load that failed between the two retires its clips with the marks still past the tail, so both sides ask.
    #[inline(never)]
    #[optimize(size)]
    fn follow_texel_tail(&mut self) {
        let [tail_end,tail_start]=crate::vram::texel_tail_given_back();
        if self.action_mark==tail_end{self.action_mark=tail_start;}
    }
    /// Re-admit frozen action clips after the Pause joint/tile borrowers have
    /// drained. Controller frames live in copied Guard/Hurt state, never here.
    #[optimize(size)]
    pub fn admit_action_clips(&mut self,combat:bool)->Result<(),crate::loader::LoadError> {
        use crate::{loader::{self,LoadError},shield_guard::Guard};
        if self.kit==Kit::Retired || (matches!(self.kit,Kit::Interior|Kit::House|Kit::Shop) && combat){return Err(LoadError::Format);}
        // A load that carries the Deku Tree's ending or Saria's farewell plays out as their cutscene: the ending leaves by
        // ENTR_KOKIRI_FOREST_11's reload, the farewell by Hyrule Field's load, and Link never fights, climbs, swims or lifts in
        // between. The hurt clips and the clip bank stay on the disc (the focus and guard clips still load, as in an interior).
        let combat=combat&&self.ending_scripts.is_none()&&self.farewell.is_none();
        self.follow_texel_tail();
        if self.focus_bank.is_none(){self.guard_mark=admit_clip(&mut self.focus_bank,self.action_mark,crate::CHUNK_FOCUS_ANIMS,&mut None)?;}
        if self.guard_bank.is_none(){self.hurt_mark=admit_clip(&mut self.guard_bank,self.guard_mark,crate::CHUNK_GUARD_ANIMS,&mut None)?;}
        if combat{self.admit_hurt_clips()?;}
        // A Kokiri house lifts its pots with the universal clip bank's lift and carry clips, above the guard clips (no hurt clips here).
        if self.kit==Kit::House&&self.ledge_bank.is_none(){self.slot_end=self.hurt_mark;self.admit_clip_bank()?;}
        Ok(())
    }
    /// The universal clip bank (`CHUNK_CLIPS`: ledge, vine, free-climb and block clips, both weapon variants) above the hurt clips, with the
    /// other action clips at scene entry. It stays resident for the whole scene: nothing is read from the disc when Link meets a wall, a ledge
    /// or a block, and a room kit sits above it. A failure leaves the arena as it was.
    #[inline(never)]
    #[optimize(size)]
    fn admit_clip_bank(&mut self)->Result<(),crate::loader::LoadError> {
        if self.ledge_bank.is_some(){return Ok(());}
        // Kokiri Forest and Hyrule Field have no pushable blocks, so they read the bank whose 11 block clips are empty
        // slots (oot-extract --clip-bank-no-blocks): every index is the universal bank's and player_push never starts on an empty clip.
        // SAFETY: single-threaded; KIT_CAST is set by the scene change before the kit and its clips load.
        // Gohma's lair reads the bank with every clip its floor, walls and actors cannot start as empty slots (oot-extract --clip-bank-lair).
        // The Deku Tree (the Dungeon kit) has no slope floor, fixed or moving: its bank's slope clips are empty slots (oot-extract --clip-bank-tree).
        let chunk=if self.kit==Kit::Forest&&unsafe{KIT_CAST||KIT_FIELD}{crate::CHUNK_CLIPS_NO_BLOCKS}else if self.kit==Kit::Boss{crate::CHUNK_CLIPS_LAIR}else if self.kit==Kit::Dungeon{crate::CHUNK_CLIPS_TREE}else{crate::CHUNK_CLIPS};
        self.slot_end=admit_clip(&mut self.ledge_bank,self.slot_end,chunk,&mut self.forest_dive)?;
        self.ledge_free=false;self.ledge_end=self.slot_end;
        Ok(())
    }
    /// Once per gameplay tick, before the Player tick. `wanted`: a climb needing the ledge clips is classified or running; `in_use`: one is
    /// running; `free`: no weapon in hand. The bank holds both weapon variants; switching is six descriptor swaps in RAM (no disc read).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player_action.text")]
    pub fn sync_ledge(&mut self,wanted:bool,in_use:bool,free:bool)->Result<(),crate::loader::LoadError> {
        if wanted&&!in_use&&self.ledge_free!=free{self.swap_ledge_variant();}
        Ok(())
    }
    /// Exchange the descriptors of the seven clips that differ with empty hands (ledge hold, up, wait; pull start, pulling, pull end; the
    /// walk-off hang's climb) with the parked ones at 27..=32 and 97 (`oot-extract`'s `build_clip_bank`). The frame data does not move.
    fn swap_ledge_variant(&mut self) {
        let Some(bank)=self.ledge_bank.as_ref() else {return;};
        // SAFETY: the bank lives in the loader arena, which is writable memory this struct owns while the bank is resident; admission (`ledge::bank_valid`) proved the
        // descriptor table holds `CLIP_BANK_ANIMS` (101) entries and nothing holds a descriptor across this call (the Player reads them through `Skm::anims` each tick).
        unsafe{
            let table=crate::loader::arena_ptr_mut(bank.anims().as_ptr().cast::<u8>()).cast::<crate::skeleton::AnimDesc>();
            for (weapon,empty) in [(3usize,27usize),(4,28),(5,29),(24,30),(25,31),(26,32),(96,97)]{core::ptr::swap(table.add(weapon),table.add(empty));}
        }
        self.ledge_free=!self.ledge_free;
    }
    /// Scene-entry preadmission only; never invoked by a hit/action tick.
    #[inline(always)]
    pub fn admit_hurt_clips(&mut self)->Result<(),crate::loader::LoadError> {
        use crate::loader::LoadError;
        if !self.kit.combat(){return Err(LoadError::Format);}
        if self.hurt_bank.is_none(){
            if self.guard_bank.is_none(){return Err(LoadError::Arena);}
            self.slot_end=admit_clip(&mut self.hurt_bank,self.hurt_mark,crate::CHUNK_HURT_ANIMS,&mut None)?;
        }
        self.admit_clip_bank()
    }
    /// No borrowers/presentation users or later arena allocations remain live.
    /// Forest combat clips never stream per hit; mode admission owns reload.
    pub unsafe fn retire_hurt_clips(&mut self) {
        self.unbind_room_views();
        self.room_kit_live=false;self.room_kit_end=0;self.room_kit_chunks=[None;MAX_ROOM_KIT_CHUNKS];
        self.hurt_bank=None;self.ledge_bank=None;self.forest_dive=None;self.ledge_end=0;crate::loader::release(self.hurt_mark);
    }
    /// Pause keeps numeric pose/action snapshots, not animation-bank views.
    /// Interior/pause allocations above these marks must retire first.
    #[optimize(size)]
    #[inline(never)] // two inlined copies in run_game
    pub unsafe fn retire_all_clips(&mut self) {
        psx_gpu::wait_idle();
        self.follow_texel_tail();
        self.unbind_room_views();
        if let Some(workspace)=self.chest_light_workspace.as_mut(){workspace.clear_materials();}
        self.room_kit_live=false;self.room_kit_end=0;self.room_kit_chunks=[None;MAX_ROOM_KIT_CHUNKS];
        self.hurt_bank=None;self.ledge_bank=None;self.forest_dive=None;self.ledge_end=0;self.guard_bank=None;self.focus_bank=None;
        crate::loader::release(self.action_mark);
    }
    /// Caller has stopped all old update/draw consumers and synchronized GPU
    /// and CD, with a copied modal backdrop already ready. This clears every
    /// retained borrowed view; caller releases exact mark only afterward.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    pub unsafe fn retire(&mut self) {
        self.clear_chest_light_materials();
        vram::retire_gameplay_object_bindings();
        self.kit=Kit::Retired;
        self.gossip=None;
        self.sign=None;
        self.rupee_green=None;
        self.rupee_blue=None;
        self.rupee_red=None;
        self.heart_drop=None;
        self.kokiri_boy=None;
        self.kokiri_girl=None;
        // SAFETY: single-threaded retirement.
        unsafe { SARIA = None; FADO = None; HEART_GET = None; SEED_ITEMS = None; HOUSE_REWARDS = None; }
        self.mido_skm=None;
        self.chest_skm=None;self.chest_collision=None;
        self.chest_light_workspace=None;self.chest_light=None;
        self.sword_get=None;
        self.stick_get=None;self.held_stick=None;
        self.sword_bank=None;
        self.shield_bank=None;
        self.grass_bank=None;
        self.baba_bank=None;
        self.baba_model=None;
        self.treemouth_bytes=None;self.treemouth_model=None;self.ending_scripts=None;self.goddess=None;self.farewell=None;self.field_intro=None;crate::music::field_day(None);
        self.web_floor=None;self.web_fragment=None;self.web_collision=None;self.egg=None;self.fragment=None;self.heart_text=None;self.stick_text=None;self.nut_text=None;self.warp=None;self.door_block=None;self.nut_get=None;self.nut_drop=None;self.torch=None;self.flame=None;self.switch=None;vram::bind_eye([&[];3]);self.web_wall=None;self.pushblock=false;
        self.focus_bank=None;self.guard_bank=None;
        self.hurt_bank=None;self.ledge_bank=None;self.forest_dive=None;
    }
}
