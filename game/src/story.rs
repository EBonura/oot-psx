//! The creation story's own actors, the ones the Deku Tree's ending shows outside Kokiri Forest (the Story owner's image,
//! `scene_actors/story.rs`; installed with the creation scenes only).
//!
//! Part2, the vision (the cutscene map's layer 5, `En_Viewer` types 5 and 6): Ganondorf's horse galloping in place
//! (`gHorseGanonGallopingAnim`, speed 3), Ganondorf riding it (`gYoungGanondorfHorsebackRideAnim`, speed 3, 6 units down, the
//! open hand hidden), his cape (`En_Ganon_Mant` with params 0x23: twelve strands of twelve joints hung from his forearms and
//! pushed back each update, `EnGanonMant_UpdateStrand`), the twenty flames streaming past on either side
//! (`EnViewer_DrawFireEffects`), the fire's burning and the hooves (`NA_SE_EV_BURNING`, `NA_SE_EV_HORSE_RUN_LEVEL`, every update).
//! All of it while actor cue 1 lasts (`csCtx.actorCues[1]`, frames 0 to 962 of the part).
//!
//! The flames cycle through eight cooked scroll phases. The cape still uses texture colour alone.
//! En_Viewer registers a horse shadow but never gets a floor polygon. ActorShadow_Draw returns without drawing it.
//!
//! Parts 3 and 8 (the cutscene map's layers 4 and 6) and Part6 (Death Mountain Trail's layer 4): the goddesses (Demo_Effect
//! `DEMO_EFFECT_GOD_LGT_DIN`, `_NAYRU`, `_FARORE`, cue channels 0 to 2, `DemoEffect_DrawGodLgt`: the aura in her colours, then the
//! goddess turning about its axis), at actor scale 0.1 in the cutscene map and Nayru alone at 1.0 on the trail, each at her cue's
//! point and staying at her last one when her cue ends, hidden while her cue is id 2, with her flight's sound and her pass and dash
//! at their frames. Part8's Triforce (`DEMO_EFFECT_TRIFORCE_SPOT`, cue channel 3): turning, fading in over 30 counts of its cue id 2,
//! then its light column over the next 30, with their sounds and the ring explosion at frame 143. Demo_Kankyo's blue rain
//! (`DEMOKANKYO_BLUE_RAIN`, both layers): thirty streaks falling in front of the camera, each drawn five times.
//!
//! Din's fireball uses eight baked scroll phases. Part8 restores the light ring, blue orb and three crystal beams.
//! The goddesses and their auras still use static textures. Nayru's magic on the trail (`SEQ_CS_EFFECTS_NAYRU_MAGIC`, frame 80) is effect
//! 0x6404. The Triforce is added as light (see-through as it fades in; over the dark sky it looks opaque once
//! whole).
//!
//! Parts 4 and 5 (Gerudo Valley's layers 5 and 4): the bridge's sides (Bg_Spot09_Obj params 0, the one kind a cutscene layer
//! keeps), Din's five rocks flying over in Part4 (Demo_Kankyo `DEMOKANKYO_ROCK_1` to `_5`: each at its cue's point, turning 1 to
//! 4 degrees about each axis an update, at 0.5 to 1.0), and the river and the big waterfall (En_River_Sound params 0 and 3) held
//! where they are placed. Part6 also has the cloud ring over the summit (Bg_Spot16_Doughnut, child Link's: turning 0x20 an update).
//! Not there: the river's sound follows its path to the nearest point (`EnRiverSound_GetSfxPos`), here it stays at its placement;
//! Nayru's light rings on her cue id 3 (Part6 frames 40 to 100).
//!
//! The bundles (chunk 269, the cutscene map's, `Makefile` STORY_269; 270, the valley's, STORY_270; 271, the trail's, STORY_271) carry
//! the models after their skies; the state lives in scene memory reserved as the bundle is read ([`bind`]), so a new scene starts it from nothing.
use crate::ending::{self, Ending};
use crate::fixed;
use crate::lightning::{self, Lightning};
use crate::prm::{Pos, Prm};
use crate::skeleton::Skm;
use crate::{room, vram};
use psx_gte::{math::{Mat3I16, Vec3I16, Vec3I32}, scene};

/// The story's parts in the cutscene map's bundle, after its sky (`ending::PART_SKY`) and the cloud sky: the vision's, then Parts 3 and
/// 8's (Din's and Nayru's auras, the Triforce, its light column, the rain).
const PART_GALLOP: usize = ending::PART_SKY + 2;
const PART_RIDER: usize = PART_GALLOP + 1;
const PART_FIRE: usize = PART_GALLOP + 2;
/// The flame's cooked scroll phases (`oot-extract` dl.rs `FIRE_PHASES`).
const FIRE_PHASES: i32 = 8;
const PART_CAPE: usize = PART_GALLOP + 3;
const PART_DIN: usize = PART_GALLOP + 4;
const PART_NAYRU: usize = PART_GALLOP + 5;
const PART_TRIFORCE: usize = PART_GALLOP + 6;
const PART_COLUMN: usize = PART_GALLOP + 7;
const PART_RAIN: usize = PART_GALLOP + 8;
/// Part3's own: Din's creation fireball and the light ring (its blue orb is the bundle's Demo_Effect light, `ending::PART_GODDESS` + 3).
const PART_FIRE_BALL: usize = PART_GALLOP + 9;
const PART_DIN_RING: usize = PART_GALLOP + 10;
const PART_CRYSTAL: usize = PART_GALLOP + 11;
/// Death Mountain Trail's, after its sky: Nayru's aura, the cloud ring, her light ring.
const PART_TRAIL_NAYRU: usize = ending::PART_SKY + 1;
const PART_TRAIL_RING: usize = ending::PART_SKY + 2;
const PART_TRAIL_LIGHT_RING: usize = ending::PART_SKY + 3;
/// Nayru's light rings on the trail: one every 5 updates while her cue is id 3 (frames 40 to 99), each living 59 updates.
const LIGHT_RINGS: usize = 12;
/// The trail's Nayru cue's rotX (both id 3 cues of spot16's layer 4) plus the ring's own quarter turn (`DemoEffect_UpdateGodLgtNayru`).
const LIGHT_RING_PITCH: i16 = 0x04A4 + 0x4000;
/// Gerudo Valley's (no sky): the bridge's sides, Din's rock.
const PART_VALLEY_BRIDGE: usize = ending::PARTS;
const PART_VALLEY_ROCK: usize = ending::PARTS + 1;
const ROCKS: usize = 5;
/// The textures of the bridge's sides and of the cape, before the bolt's sheet.
const BRIDGE_TEXTURES: usize = 2;
const CAPE_TEXTURES: usize = 1;
/// `ACTOR_DEMO_KANKYO`, `ACTOR_BG_SPOT09_OBJ`, `ACTOR_BG_SPOT16_DOUGHNUT`; `NA_SE_EV_RIVER_STREAM`, `NA_SE_EV_WATER_WALL_BIG`.
const DEMO_KANKYO: u16 = 0x008C;
const BG_SPOT09_OBJ: u16 = 0x00B8;
const BG_SPOT16_DOUGHNUT: u16 = 0x00E5;
const RIVER_STREAM: u16 = 0x2806;
const WATER_WALL_BIG: u16 = 0x2807;
const RAIN: usize = 30;

const STRANDS: usize = 12;
const JOINTS: usize = 12;
/// The cape's vertices: strand `s`, joint `j` is vertex `12 * s + 11 - j` (`sVerticesMap`).
const CAPE_VERTS: usize = STRANDS * JOINTS;
const FIRES: usize = 20;
/// The galloping horse's skin workspace (`PrmSkin::workspace_words`: 2075 for the cooked gallop).
const SKIN_WORDS: usize = 2080;

mod fire;
use fire::Fire;

/// A goddess: her point (units) and yaw, hidden (her cue is id 2), and whether she has a point yet.
#[derive(Clone, Copy)]
#[repr(C)]
struct God {
    pos: [i32; 3],
    yaw: i16,
    hidden: u8,
    placed: u8,
}

/// A rain streak: its offset from the point ahead of the camera (units), its fall an update, its state (0 new, 1 falling, 2 past).
#[derive(Clone, Copy)]
#[repr(C)]
struct Drop {
    off: [i16; 3],
    speed: u8,
    phase: u8,
}

/// One of Nayru's light rings (`DEMO_EFFECT_LIGHTRING_EXPANDING`): where she was when it was spawned (units) and its timer (0 when
/// there is none).
#[derive(Clone, Copy)]
#[repr(C)]
struct LightRing {
    pos: [i32; 3],
    timer: u32,
}

/// The trail's rings and the spawn countdown (`lightRingSpawnTimer`), in the horse's skin words: the vision is the cutscene map's.
#[repr(C)]
struct Rings {
    spawn: u32,
    ring: [LightRing; LIGHT_RINGS],
}
const _: () = assert!(core::mem::size_of::<Rings>() <= SKIN_WORDS * 4);

/// The trail's light rings.
#[inline(always)]
fn rings(st: &mut State) -> &mut Rings {
    // SAFETY: the skin words are 4-aligned, zeroed with the scene memory and only the vision's (the cutscene map) besides; Rings is
    // plain words and fits (above).
    unsafe { &mut *st.skin.as_mut_ptr().cast::<Rings>() }
}

/// One of Din's rocks: its point (units), turn (binary angles) and turn an update about x, y and z, scale (Q12), placed.
#[derive(Clone, Copy)]
#[repr(C)]
struct Rock {
    pos: [i32; 3],
    turn: [u16; 3],
    speed: [u16; 3],
    scale: u16,
    placed: u16,
}

/// Din's creation fireball (Part3, her cue id 3 at frame 625: `DemoEffect_InitCreationFireball`, `_UpdateCreationFireball`) and
/// what it leaves when its timer runs out: the blue orb (`DEMO_EFFECT_BLUE_ORB`, growing then shrinking) and the two light rings
/// (`DEMO_EFFECT_LIGHTRING_EXPANDING` at 0.1, `_SHRINKING` at 0.2). Positions and speeds Q12.
#[derive(Clone, Copy)]
#[repr(C)]
struct Din {
    pos: [i32; 3],
    vel_y: i32,
    speed: i32,
    yaw: i16,
    /// 0 none, 1 spawned, 2 flying, 3 burst, 4 the Triforce burst in Part8.
    ball: u8,
    timer: u8,
    /// The orb's `blueOrb.scale` count, its phase (0 none, 1 growing, 2 shrinking), turn and scale (Q12).
    orb_count: u8,
    orb_phase: u8,
    orb_turn: u16,
    orb_scale: i32,
    /// The rings' timers (0 when there is none).
    ring_out: u16,
    ring_in: u16,
}

const _: () = assert!(core::mem::size_of::<Din>() <= SKIN_WORDS * 4);

/// The two bursts reuse the horse skin. Part3, the vision and Part8 each load a separate layer.
#[inline(always)]
fn din(st: &mut State) -> &mut Din {
    // SAFETY: as [`rings`]: the skin words are 4-aligned, zeroed with the scene memory, the vision's only in layer 5; Din is plain
    // words and fits (above).
    unsafe { &mut *st.skin.as_mut_ptr().cast::<Din>() }
}

#[repr(C)]
struct State {
    skin: [u32; SKIN_WORDS],
    /// The cape's joints and their velocities (world, Q8).
    joints: [[[i32; 3]; JOINTS]; STRANDS],
    vel: [[[i32; 3]; JOINTS]; STRANDS],
    /// The cape's vertices for the draw (quarter units about `origin`) and the draw's scratch.
    verts: [Pos; CAPE_VERTS],
    scratch: [Pos; CAPE_VERTS],
    fires: [Fire; FIRES],
    gods: [God; 3],
    rain: [Drop; RAIN],
    rocks: [Rock; ROCKS],
    origin: [i32; 3],
    /// The part's VRAM upload is done; the last cutscene frame (plus one) the actors stepped and the cape followed.
    uploaded: u32,
    stepped: u32,
    capped: u32,
    rained: u32,
    seed: u32,
    bolts: Lightning,
}

/// Scene memory the state takes (`arena-pack-check` reads this line).
pub const STATE_WORDS: usize = 3660;
const _: () = assert!(core::mem::size_of::<State>() <= STATE_WORDS * 4);

/// The creation scene's bundle (its parts) and its state, while one is loaded.
static mut BUNDLE: Option<&'static [u8]> = None;
static mut STATE: *mut State = core::ptr::null_mut();

/// The kit's read of an ending bundle (`gameplay_objects::ending_views`): a creation scene's bundle and fresh state for its actors,
/// or none (Kokiri Forest's). Inlined into the Mode image, its one caller.
#[inline(always)]
pub fn bind(bundle: Option<&'static [u8]>) -> Result<(), crate::loader::LoadError> {
    let state = match bundle {
        Some(_) => crate::loader::reserve_scene_words(STATE_WORDS)?.as_mut_ptr().cast(),
        None => core::ptr::null_mut(),
    };
    // SAFETY: single-threaded; the memory is the scene's, zeroed, and lives as long as the bundle.
    unsafe {
        BUNDLE = bundle;
        STATE = state;
    }
    Ok(())
}

#[inline(always)]
fn state() -> Option<&'static mut State> {
    // SAFETY: single-threaded; set by [`bind`] for the scene's lifetime.
    unsafe { STATE.as_mut() }
}

/// The scene's bundle, as parts.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
fn parts() -> Option<[Option<&'static [u8]>; ending::BUNDLE_PARTS]> {
    let mut parts = [None; ending::BUNDLE_PARTS];
    // SAFETY: single-threaded.
    crate::chunk_bundle::parts(unsafe { BUNDLE }?, &mut parts)?;
    Some(parts)
}

/// `x` from the story's generator: 0 to `n - 1`.
#[inline(always)]
fn rand(st: &mut State, n: u32) -> i32 {
    st.seed = st.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
    ((st.seed >> 16) % n) as i32
}

/// The layer's placement `nth` of actor `id` (`e.actors`, OACT): position and params.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
fn placement(e: &Ending, id: u16, nth: usize) -> Option<([i32; 3], u16)> {
    let n = e.actors.get(6..8).map_or(0, |c| usize::from(u16::from_le_bytes([c[0], c[1]])));
    let a = e.actors.get(8..).unwrap_or(&[]).chunks_exact(16).take(n).filter(|a| u16::from_le_bytes([a[0], a[1]]) == id).nth(nth)?;
    let h = |o: usize| u16::from_le_bytes([a[o], a[o + 1]]);
    Some(([h(2) as i16 as i32, h(4) as i16 as i32, h(6) as i16 as i32], h(14)))
}

/// The goddesses' part: the cutscene map's layers 4 and 6, the trail's layer 4.
#[inline(always)]
fn gods_part(e: &Ending) -> bool {
    matches!((e.scene, e.layer), (ending::SCENE_CUTSCENE_MAP, 4 | 6) | (ending::SCENE_DEATH_MOUNTAIN_TRAIL, 4))
}

/// Whether the vision plays: Part2, while actor cue 1 lasts (frame below its end).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
fn vision_cue(e: &Ending) -> Option<[i32; 3]> {
    if e.scene != ending::SCENE_CUTSCENE_MAP || e.layer != 5 {
        return None;
    }
    let (pos, _, _, _, end) = e.play.actor_cue(1)?;
    (e.play.frame < end).then_some(pos)
}

/// The viewers' yaw: their placement's (`shape.rot.y`, both En_Viewer the same); turned only by a cue id 12, which Part2 has not.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
fn viewer_yaw(e: &Ending) -> i16 {
    let n = e.actors.get(6..8).map_or(0, |c| usize::from(u16::from_le_bytes([c[0], c[1]])));
    e.actors.get(8..).unwrap_or(&[]).chunks_exact(16).take(n).find(|a| u16::from_le_bytes([a[0], a[1]]) == 0x2A)
        .map_or(0, |a| i16::from_le_bytes([a[10], a[11]]))
}

/// One tick after the ending's own: the part's upload as it starts, then once per cutscene frame the vision's flames and sounds.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
pub fn tick(e: &Ending) {
    let Some(st) = state() else { return };
    if st.uploaded == 0 {
        st.uploaded = 1;
        // The part's sound set, read over the one before as it starts (`music::cut_now`).
        crate::music::cut_now(match (e.scene, e.layer) {
            (ending::SCENE_CUTSCENE_MAP, 5) => crate::music::CUT_CREATION,
            (ending::SCENE_CUTSCENE_MAP, 6) => crate::music::CUT_TRIFORCE,
            (ending::SCENE_GERUDO_VALLEY, _) => crate::music::CUT_VALLEY,
            // Nayru and Farore use the same two magic samples, with different envelopes.
            (ending::SCENE_DEATH_MOUNTAIN_TRAIL, _) => crate::music::CUT_ENDING,
            _ => crate::music::CUT_GODS,
        });
        let Some(p) = parts() else { return };
        // The first model in the horse's set (the vision: the horse, with Ganondorf), the others in the room model sets.
        let own = e.scene == ending::SCENE_CUTSCENE_MAP;
        let skin = if own && e.layer == 5 { p[PART_GALLOP].and_then(crate::skin::PrmSkin::new) } else { None };
        let rider = if skin.is_some() { p[PART_RIDER].and_then(Skm::new) } else { None };
        let (first, models) = match (e.scene, e.layer) {
            (ending::SCENE_GERUDO_VALLEY, _) => (p[PART_VALLEY_BRIDGE], [p[PART_VALLEY_ROCK], None, None, None]),
            (ending::SCENE_DEATH_MOUNTAIN_TRAIL, _) => (p[PART_TRAIL_NAYRU], [p[PART_TRAIL_RING], p[PART_TRAIL_LIGHT_RING], None, None]),
            (_, 5) => (None, [p[PART_FIRE], p[PART_CAPE], None, None]),
            (_, 4) => (p[PART_RAIN], [p[PART_DIN], p[PART_NAYRU], p[PART_FIRE_BALL], p[PART_DIN_RING]]),
            _ => (p[PART_RAIN], [p[PART_DIN], p[PART_NAYRU], p[PART_TRIFORCE], p[PART_COLUMN]]),
        };
        let first = first.and_then(Prm::new);
        if let Some(horse) = skin.as_ref().map(|h| h.base()).or(first.as_ref()) {
            let lights = if own && e.layer == 6 {
                [p[PART_DIN_RING], p[PART_CRYSTAL]]
            } else { [None; 2] };
            vram::upload_story(horse, rider.as_ref(), &models, own, lights);
        }
    }
    if e.scene == ending::SCENE_GERUDO_VALLEY {
        valley_tick(st, e);
    }
    if st.stepped == e.play.frame + 1 {
        return;
    }
    st.stepped = e.play.frame + 1;
    if gods_part(e) {
        gods_tick(st, e);
        return;
    }
    if vision_cue(e).is_none() {
        return;
    }
    // SFX_PLAY_CENTERED(NA_SE_EV_BURNING - SFX_FLAG) and Actor_PlaySfx(NA_SE_EV_HORSE_RUN_LEVEL - SFX_FLAG), every update.
    crate::sfx::play_id(0x28B3);
    crate::sfx::play_id(0x2878);
    let mut random = crate::collectible::Random(st.seed);
    for (i, f) in st.fires.iter_mut().enumerate() {
        f.tick(i, &mut random);
    }
    st.seed = random.0;
}

/// The storm over the sky, under the scene: Gerudo Valley's (Parts 4 and 5) and the vision's (Part2).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
pub fn storm(e: &Ending, cr: &Mat3I16, ct: &[i32; 3]) {
    let Some(st) = state() else { return };
    // The bolt's sheet is the first texture past the bridge's or the cape's own (`oot-extract --append-lightning`).
    let slot = match e.scene {
        ending::SCENE_GERUDO_VALLEY => vram::ganon_horse_slots().get(BRIDGE_TEXTURES),
        ending::SCENE_CUTSCENE_MAP => vram::room_model_slots(1).get(CAPE_TEXTURES),
        _ => return,
    };
    let started = ending::strikes(e.scene, e.layer).iter().map(|&at| u32::from(at)).find(|at| (st.bolts.next..=e.play.frame).contains(at));
    let eye = eye_of(cr, *ct);
    let yaw = fixed::yaw_of(i32::from(cr.m[2][0]), i32::from(cr.m[2][2]));
    scene::load_rotation(cr);
    scene::load_translation(Vec3I32::new(ct[0], ct[1], ct[2]));
    lightning::draw(&mut st.bolts, started, e.play.frame, [eye[0], eye[2]], yaw, slot, #[inline(always)] |p: [i32; 3]| {
        let p = scene::project_vertex(Vec3I16::new(p[0] as i16, p[1] as i16, p[2] as i16));
        (p.sz > 16).then_some((p.sx, p.sy))
    });
}

/// The camera's eye (units) and heading (binary angle) from its view (`cam = R * world + t`).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn eye_of(cr: &Mat3I16, ct: [i32; 3]) -> [i32; 3] {
    core::array::from_fn(|i| -((0..3).map(|j| i32::from(cr.m[j][i]) * ct[j]).sum::<i32>() >> 12))
}

/// Every tick in Gerudo Valley: the river and the big waterfall kept going while they are placed (`EnRiverSound_Draw`, at full
/// level and centred here); once a cutscene frame Din's rocks (Part4: `DemoKankyo_UpdateRock`, to their cues, turning).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn valley_tick(st: &mut State, e: &Ending) {
    let mut k = 0;
    while let Some((_, params)) = placement(e, crate::river_sound::EN_RIVER_SOUND, k) {
        match params & 0xFF {
            0 => crate::sfx::play_id(RIVER_STREAM),
            3 => crate::sfx::play_id(WATER_WALL_BIG),
            _ => {}
        }
        k += 1;
    }
    if e.layer != 5 || st.stepped == e.play.frame + 1 {
        return;
    }
    if st.rocks[0].placed == 0 {
        // DemoKankyo_Init: at its placement, scale 0.5 to 1.0, 1 to 4 degrees an update about each axis.
        let mut k = 0;
        while let Some((pos, params)) = placement(e, DEMO_KANKYO, k) {
            if let Some(r) = usize::from(params & 0xFF).checked_sub(2).and_then(|i| st.rocks.get_mut(i)) {
                r.pos = pos;
            }
            k += 1;
        }
        for k in 0..ROCKS {
            st.rocks[k].scale = (2048 + rand(st, 2048)) as u16;
            for a in 0..3 {
                st.rocks[k].speed[a] = (182 + rand(st, 546)) as u16;
            }
            st.rocks[k].placed = 1;
        }
    }
    for k in 0..ROCKS {
        let r = &mut st.rocks[k];
        if let Some((pos, _, _, _, _)) = e.play.actor_cue(k as u16) {
            r.pos = pos;
        }
        for a in 0..3 {
            r.turn[a] = r.turn[a].wrapping_add(r.speed[a]);
        }
    }
}

/// Gerudo Valley's and the trail's own actors over the frame: the bridge's sides, Din's rocks; the cloud ring.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn scenery_draw(st: &State, e: &Ending, cr: &Mat3I16, ct: [i32; 3]) {
    use crate::skeleton::{rot_x16, rot_y16, rot_z16};
    let Some(p) = parts() else { return };
    if e.scene == ending::SCENE_DEATH_MOUNTAIN_TRAIL {
        // BgSpot16Doughnut_Draw (child Link: the normal ring, env alpha 255) at 0.1, turned -0x20 an update.
        if let Some(ring) = p[PART_TRAIL_RING].and_then(Prm::new) {
            let yaw = ((e.play.frame + 1) * 0x20).wrapping_neg() as i16;
            if let Some((pos, _)) = placement(e, BG_SPOT16_DOUGHNUT, 0) {
                room::render_actor(&ring, vram::room_model_slots(0), cr, ct, pos, yaw, 410);
            }
        }
        return;
    }
    if let Some(bridge) = p[PART_VALLEY_BRIDGE].and_then(Prm::new) {
        let mut k = 0;
        while let Some((pos, params)) = placement(e, BG_SPOT09_OBJ, k) {
            if params & 0xFF == 0 {
                room::render_actor(&bridge, vram::ganon_horse_slots(), cr, ct, pos, 0, 4096);
            }
            k += 1;
        }
    }
    if e.layer != 5 {
        return;
    }
    if let Some(rock) = p[PART_VALLEY_ROCK].and_then(Prm::new) {
        for r in st.rocks.iter().filter(|r| r.placed != 0) {
            let m = scaled(&rot_x16(r.turn[0] as i16).mul(&rot_y16(r.turn[1] as i16)).mul(&rot_z16(r.turn[2] as i16)), i32::from(r.scale));
            room::render_actor_rotated(&rock, vram::room_model_slots(0), cr, ct, r.pos, &m);
        }
    }
}

/// `NA_SE_EV_GOD_FLYING`, `NA_SE_IT_DM_FLYING_GOD_PASS`, `_DASH`, `NA_SE_IT_DM_RING_EXPLOSION`, `NA_SE_EV_TRIFORCE`, `NA_SE_EV_AURORA`.
const GOD_FLYING: u16 = 0x288B;
const GOD_PASS: u16 = 0x1840;
const GOD_DASH: u16 = 0x1841;
const RING_EXPLOSION: u16 = 0x1842;
const TRIFORCE: u16 = 0x288C;
const AURORA: u16 = 0x288D;

/// The Triforce's count (`primXluColor[0]`: one an update while its cue is id 2, to 140) at the clock, Part8 only.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
#[optimize(size)]
fn triforce(e: &Ending) -> Option<(u32, [i32; 3])> {
    if e.scene != ending::SCENE_CUTSCENE_MAP || e.layer != 6 {
        return None;
    }
    let (pos, _, id, start, _) = e.play.actor_cue(3)?;
    (id == 2).then(|| ((e.play.frame + 1 - start).min(140), pos))
}

/// One update of the goddesses (`DemoEffect_UpdateGodLgtDin`, `_Nayru`, `_Farore`: each to her cue, with her pass or dash at its
/// frame; her flight's sound while she is drawn) and the Triforce's sounds.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn gods_tick(st: &mut State, e: &Ending) {
    let frame = e.play.frame;
    let map = e.scene == ending::SCENE_CUTSCENE_MAP;
    for k in 0..3 {
        if !map && k != 1 {
            continue;
        }
        let mut g = st.gods[k];
        if g.placed == 0 {
            // Spawned at her placement (Demo_Effect, params & 0xFF = 4 + k) until a cue moves her.
            let n = e.actors.get(6..8).map_or(0, |c| usize::from(u16::from_le_bytes([c[0], c[1]])));
            if let Some(a) = e.actors.get(8..).unwrap_or(&[]).chunks_exact(16).take(n)
                .find(|a| u16::from_le_bytes([a[0], a[1]]) == ending::DEMO_EFFECT && usize::from(a[14]) == 4 + k) {
                let h = |o: usize| i32::from(i16::from_le_bytes([a[o], a[o + 1]]));
                g.pos = [h(2), h(4), h(6)];
            }
            g.placed = 1;
        }
        if let Some((pos, yaw, id, _, _)) = e.play.actor_cue(k as u16) {
            g.pos = pos;
            g.yaw = yaw;
            g.hidden = u8::from(id == 2);
            if map && e.layer == 4 && k == 0 && id == 3 && din(st).ball == 0 {
                // DemoEffect_UpdateGodLgtDin: her fireball spawned where she is (its cue lasts one update).
                let d = din(st);
                *d = Din { pos: pos.map(|c| c << 12), yaw, ball: 1, ..*d };
            }
            if !map && id == 3 {
                // A light ring where she is every 5 updates (lightRingSpawnDelay 4), the first at her first id 3 update.
                let r = rings(st);
                if r.spawn != 0 {
                    r.spawn -= 1;
                } else if let Some(free) = r.ring.iter_mut().find(|l| l.timer == 0) {
                    r.spawn = 4;
                    *free = LightRing { pos, timer: 20 - 4 };
                }
            }
            if !map {
                // Death Mountain Trail has Nayru alone.
                match frame {
                    72 => crate::sfx::play_id(GOD_DASH),
                    80 => crate::sfx::play_id(0x6404),
                    _ => {}
                }
            } else if e.layer == 4 {
                if frame == [288, 298, 315][k] || (k == 0 && frame == 635) {
                    crate::sfx::play_id(GOD_PASS);
                }
            } else if frame == [55, 105, 80][k] {
                crate::sfx::play_id(GOD_DASH);
            }
        }
        // DemoEffect_DrawGodLgt: the flight's sound with each draw (in Part3 to frame 680).
        if g.hidden == 0 && (!map || e.layer != 4 || frame <= 680) {
            crate::sfx::play_id(GOD_FLYING);
        }
        st.gods[k] = g;
    }
    // DemoEffect_UpdateLightRingExpanding: each ring's timer 4 on an update, gone past 255 (a ring spawned this update moves too).
    if !map {
        for l in rings(st).ring.iter_mut().filter(|l| l.timer != 0) {
            l.timer += 4;
            if l.timer > 255 {
                l.timer = 0;
            }
        }
    }
    if map {
        let d = din(st);
        if e.layer == 4 || d.ring_out != 0 {
            din_step(d);
        } else if d.ball == 0 && matches!(e.play.actor_cue(4), Some((_, _, 2, _, _))) {
            // DemoEffect_UpdateLightRingTriforce follows the crystal’s
            // parent, then spawns a separate orb. Channel 4 changes before
            // the Triforce itself fades in on channel 3.
            if let Some((at, _, _, _, _)) = e.play.actor_cue(3) {
                d.pos = at.map(|v| v << 12);
                d.pos[1] += 14 << 12; // DemoEffect_UpdateCrystalLight, the ring’s parent
                d.ball = 4;
                d.orb_count = 5;
                d.orb_phase = 1;
                d.ring_out = 20;
            }
        }
    }
    if map && e.layer == 6 && frame == 143 && e.play.actor_cue(3).is_some() {
        crate::sfx::play_id(RING_EXPLOSION);
    }
    // The goddesses are hidden from frame 145 and the light column starts at 200: the aurora's set reads over theirs between.
    if map && e.layer == 6 && frame == 160 {
        crate::music::cut_now(crate::music::CUT_AURORA);
    }
    if let Some((c, _)) = triforce(e) {
        crate::sfx::play_id(TRIFORCE);
        if c > 30 {
            crate::sfx::play_id(AURORA);
        }
    }
}

/// `m` with every cell times `k` (Q12).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn scaled(m: &Mat3I16, k: i32) -> Mat3I16 {
    let mut out = Mat3I16 { m: [[0; 3]; 3] };
    for (dst, src) in out.m.as_flattened_mut().iter_mut().zip(m.m.as_flattened()) {
        *dst = ((i32::from(*src) * k) >> 12) as i16;
    }
    out
}

/// A light ring at its count `t` (`DemoEffect_DrawLightRing`): faded over its last counts (alpha 2048 - 8 * t from 225), the texture
/// moved by Gfx_TwoTexScroll's (t * 5 % 64, 511 - t * 2 % 512) quarter texels; none while the count is 0 or over 255.
/// Keep this small helper resident so the last streamed Story fixups fit the Overworld window.
#[optimize(size)]
#[inline(never)]
fn light_ring(ring: &Prm, slots: &[crate::vram::TexSlot], cr: &Mat3I16, ct: [i32; 3], at: [i32; 3], m: &Mat3I16, t: u32) {
    if t == 0 || t > 255 {
        return;
    }
    let k = ((if t >= 225 { 2048 - 8 * t } else { 255 }) >> 1) as u8;
    room::set_model_tint((k, k, k));
    let scroll = (((t * 5) % 64 / 4) as u8, ((511 - (t * 2) % 512) / 4) as u8);
    room::render_actor_scrolled(ring, slots, cr, ct, at, m, scroll, false, 0);
}

/// One update of Din's fireball, orb and rings. What the burst spawns first moves on the next update.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn din_step(d: &mut Din) {
    match d.orb_phase {
        // DemoEffect_UpdateBlueOrbGrow: the scale (5 - count) hundredths, the count down to 0, then 15 to shrink from.
        1 => {
            d.orb_scale = (5 - i32::from(d.orb_count)) * 41;
            if d.orb_count != 0 {
                d.orb_count -= 1;
            } else {
                d.orb_count = 15;
                d.orb_phase = 2;
            }
        }
        // DemoEffect_UpdateBlueOrbShrink: alpha 16 a count, 0.9 of the scale an update, gone at 0.
        2 => {
            d.orb_count -= 1;
            d.orb_scale = (d.orb_scale * 3686) >> 12;
            if d.orb_count == 0 {
                d.orb_phase = 0;
            }
        }
        _ => {}
    }
    // DemoEffect_UpdateLightRingExpanding (4 a count, gone past 255) and _Shrinking (2 a count down, gone under 2).
    if d.ring_out != 0 {
        d.ring_out += 4;
        if d.ring_out > 255 {
            d.ring_out = 0;
        }
    }
    d.ring_in = if d.ring_in < 2 { 0 } else { d.ring_in - 2 };
    if d.ring_in == 255 {
        // DemoEffect_UpdateLightRingShrinking starts Din's magic at this timer value.
        crate::sfx::play_id(0x6405);
    }
    match d.ball {
        // DemoEffect_InitCreationFireball: Din's yaw (kept from the spawn), 50 updates, 1.5 an update.
        1 => {
            d.timer = 50;
            d.speed = 6144;
            d.ball = 2;
        }
        // DemoEffect_UpdateCreationFireball: Actor_MoveXZGravity (gravity -0.03, down to -1.5), the speed less half the gravity,
        // then the burst: the orb, the rings and NA_SE_IT_DM_RING_EXPLOSION.
        2 => {
            d.vel_y = (d.vel_y - 123).max(-6144);
            d.pos[0] += q12(d.speed, fixed::sin(d.yaw));
            d.pos[1] += d.vel_y;
            d.pos[2] += q12(d.speed, fixed::cos(d.yaw));
            d.speed -= 61;
            if d.timer != 0 {
                d.timer -= 1;
            } else {
                d.ball = 3;
                d.orb_count = 5;
                d.orb_phase = 1;
                d.orb_scale = 0;
                d.ring_out = 20;
                d.ring_in = 351;
                crate::sfx::play_id(RING_EXPLOSION);
            }
        }
        _ => {}
    }
}

/// Din's fireball (billboard, 0.02), her orb (billboard turned 0x1F4 a draw, at its alpha) and the rings (unturned, at their fade,
/// the texture moved as Nayru's), all added as light.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn din_draw(d: &mut Din, frame: u32, p: &[Option<&'static [u8]>; ending::BUNDLE_PARTS], cr: &Mat3I16, ct: [i32; 3]) {
    use crate::skeleton::rot_z16;
    let at = d.pos.map(|c| c >> 12);
    let facing = Mat3I16 { m: core::array::from_fn(|i| core::array::from_fn(|j| cr.m[j][i])) };
    if d.ball == 2 {
        if let Some(ball) = p[PART_FIRE_BALL].and_then(Prm::new) {
            // DemoEffect_DrawFireBall scrolls tile 1 by -20 quarter texels per frame,
            // so each output row samples five rows further down. Pick the nearest of eight phases.
            let phase = (((frame * 5 + 2) >> 2) & 7) as usize;
            let slots = vram::room_model_slots(2);
            room::render_actor_rotated(&ball, slots.get(phase..).unwrap_or(&[]), cr, ct, at, &scaled(&facing, 82));
        }
    }
    if d.orb_phase != 0 {
        if let Some(orb) = p[ending::PART_GODDESS + 3].and_then(Prm::new) {
            let k = if d.orb_phase == 1 { 128 } else { (d.orb_count + 1) * 8 };
            room::set_model_tint((k, k, k));
            d.orb_turn = d.orb_turn.wrapping_add(0x1F4);
            let m = scaled(&facing.mul(&rot_z16(d.orb_turn as i16)), d.orb_scale);
            room::render_actor_rotated(&orb, vram::actor_model_slots(vram::ENDING_SET), cr, ct, at, &m);
        }
    }
    if let Some(ring) = p[PART_DIN_RING].and_then(Prm::new) {
        let (slots, outward) = if d.ball == 4 {
            (vram::ganon_rider_slots(), 1638) // scale 0.4
        } else {
            (vram::room_model_slots(3), 410) // scale 0.1
        };
        for (t, scale) in [(d.ring_out, outward), (d.ring_in, 819)] {
            light_ring(&ring, slots, cr, ct, at, &scaled(&Mat3I16::IDENTITY, scale), u32::from(t));
        }
    }
    room::set_model_tint((128, 128, 128));
}

/// The goddesses, the Triforce and the rain over the frame.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[optimize(size)]
#[inline(never)]
fn gods_draw(st: &mut State, e: &Ending, cr: &Mat3I16, ct: [i32; 3]) {
    use crate::skeleton::{rot_x16, rot_y16, rot_z16};
    let Some(p) = parts() else { return };
    let map = e.scene == ending::SCENE_CUTSCENE_MAP;
    let model = |i: usize| p[i].and_then(Prm::new);
    let Some(body) = model(ending::PART_GODDESS + 1) else { return };
    let scale = if map { 410 } else { 4096 };
    // godLgt.rotation: 1 to 120 then 0, one a draw, times 3 degrees.
    let turn = (((e.play.frame + 1) % 121) * 32768 / 60) as i16;
    room::set_additive(true);
    for k in 0..3 {
        let g = st.gods[k];
        if g.placed == 0 || g.hidden != 0 || (!map && k != 1) {
            continue;
        }
        let (aura, slots) = match k {
            0 => (model(PART_DIN), vram::room_model_slots(0)),
            1 if map => (model(PART_NAYRU), vram::room_model_slots(1)),
            1 => (model(PART_TRAIL_NAYRU), vram::ganon_horse_slots()),
            _ => (model(ending::PART_GODDESS), vram::actor_model_slots(vram::ENDING_SET)),
        };
        if let Some(aura) = aura {
            room::render_actor(&aura, slots, cr, ct, g.pos, g.yaw, scale);
        }
        // The goddess turned about the aura's axis, stood on it, 140 down it, at 0.03 of the actor's scale.
        let m = rot_y16(g.yaw).mul(&rot_z16(turn)).mul(&rot_x16(0x4000));
        let down = (140 * scale) >> 12;
        let at = core::array::from_fn(|a| g.pos[a] - ((i32::from(m.m[a][1]) * down) >> 12));
        let small = (scale * 123) >> 12;
        let sm = scaled(&m, small);
        // The original draws the goddess first (opaque) and adds the aura over her; here she sorts in front of the aura's head, so
        // she takes the light it would have added: twice her lit colour.
        room::set_model_tint((255, 255, 255));
        room::render_actor_rotated(&body, vram::actor_model_slots(vram::ENDING_BODY_SET), cr, ct, at, &sm);
        room::set_model_tint((128, 128, 128));
    }
    if !map {
        // Nayru's light rings (DemoEffect_DrawLightRing): at scale 1, faded over their last counts (alpha 2048 - 8 * timer from 225),
        // the texture moved by Gfx_TwoTexScroll's (timer * 5 % 64, 511 - timer * 2 % 512) quarter texels.
        if let Some(ring) = model(PART_TRAIL_LIGHT_RING) {
            let m = rot_x16(LIGHT_RING_PITCH);
            for l in rings(st).ring.iter() {
                light_ring(&ring, vram::room_model_slots(1), cr, ct, l.pos, &m, l.timer);
            }
            room::set_model_tint((128, 128, 128));
        }
        room::set_additive(false);
        return;
    }
    if e.layer == 4 || din(st).ring_out != 0 {
        din_draw(din(st), e.play.frame, &p, cr, ct);
    }
    // The Triforce at scale 0.02 (Part8): its light column (1, 2.4, 1) as light at its opacity, then the Triforce turned 0x3E8 an
    // update, faded in over its first 30 counts (both added as light: see-through while they fade).
    if let Some((c, pos)) = triforce(e) {
        if c > 30 {
            if let Some(column) = model(PART_COLUMN) {
                let k = if c < 60 { (c - 30) * 34 / 8 } else { 128 } as u8;
                room::set_model_tint((k, k, k));
                room::render_actor_axes(&column, vram::room_model_slots(3), cr, ct, pos, 0, [82, 197, 82], 0);
            }
        }
        if c > 60 {
            if let Some(ray) = model(PART_CRYSTAL) {
                // DemoEffect_DrawCrystalLight draws the same mesh at
                // yaw 0,120,240 with Rx(11°), scale 0.6, local Y +150.
                // Precompose in Q12. The parent adds 14 to world Y.
                let k = ((c - 60) * 51 / 32) as u8;
                room::set_model_tint((k, k, k));
                let slots = &vram::ganon_rider_slots()[vram::STORY_LIGHT_TEX..];
                let scroll = ((e.play.frame >> 1) as u8, ((511 - (e.play.frame & 511)) >> 2) as u8);
                for &(x, z, ref m) in &[
                    (0, 17, Mat3I16 { m: [[2458, 0, 0], [0, 2412, -469], [0, 469, 2412]] }),
                    (15, -9, Mat3I16 { m: [[-1229, 406, 2089], [0, 2412, -469], [-2128, -234, -1206]] }),
                    (-15, -9, Mat3I16 { m: [[-1229, -406, -2089], [0, 2412, -469], [2128, -234, -1206]] }),
                ] {
                    let at = [pos[0] + x, pos[1] + 102, pos[2] + z];
                    room::render_actor_scrolled(&ray, slots, cr, ct, at, m, scroll, false, 0);
                }
            }
        }
        if let Some(tri) = model(PART_TRIFORCE) {
            let k = if c < 30 { (c * 17 * 128 / 510) as u8 } else { 128 };
            room::set_model_tint((k, k, k));
            room::render_actor(&tri, vram::room_model_slots(2), cr, ct, pos, ((e.play.frame + 1) * 0x3E8) as i16, 82);
        }
        room::set_model_tint((128, 128, 128));
    }
    // The rain: the point 350 ahead of the eye (80 in height), each streak's fall, drawn five times 12 and 32 units apart.
    if let Some(rain) = model(PART_RAIN) {
        let eye = eye_of(cr, ct);
        let f = cr.m[2].map(i32::from);
        let c = [eye[0] + ((f[0] * 350) >> 12), eye[1] + ((f[1] * 80) >> 12), eye[2] + ((f[2] * 350) >> 12)];
        if st.rained != e.play.frame + 1 {
            st.rained = e.play.frame + 1;
            let floor = eye[1] + ((f[1] * 150) >> 12) - 300;
            for i in 0..RAIN {
                let mut d = st.rain[i];
                if d.phase != 1 {
                    // func_80989B54: 250 to either side, 500 up (a new streak anywhere from 0 to 500), 10 to 50 an update.
                    d.off = [(rand(st, 500) - 250) as i16, if d.phase == 0 { rand(st, 500) } else { 500 } as i16, (rand(st, 500) - 250) as i16];
                    d.speed = (10 + rand(st, 40)) as u8;
                    d.phase = 1;
                } else {
                    d.off[1] -= i16::from(d.speed);
                    if c[1] + i32::from(d.off[1]) < floor {
                        d.phase = 2;
                    }
                }
                st.rain[i] = d;
            }
        }
        for d in st.rain.iter().filter(|d| d.phase != 0) {
            let o = d.off.map(i32::from);
            for j in 0..5i32 {
                let side = |v: i32| if v >= 0 { -j * 12 } else { j * 12 };
                let up = if j % 2 != 0 { j * 32 } else { -j * 32 };
                let at = [c[0] + o[0] + side(o[0]), c[1] + o[1] + up, c[2] + o[2] + side(o[2])];
                room::render_actor_axes(&rain, vram::ganon_horse_slots(), cr, ct, at, 0, [33; 3], 0);
            }
        }
    }
    room::set_additive(false);
}

/// `x` (Q12) times `y`, Q12 out.
#[inline(always)]
fn q12(x: i32, y: i32) -> i32 {
    (x * y) >> 12
}

/// `v` turned by `yaw` about Y (`Matrix_RotateY`).
#[inline(always)]
fn turn_y(v: [i32; 3], yaw: i16) -> [i32; 3] {
    let (s, c) = (fixed::sin(yaw), fixed::cos(yaw));
    [q12(v[0], c) + q12(v[2], s), v[1], q12(v[2], c) - q12(v[0], s)]
}

/// `d` scaled to `length` (both Q8): `Matrix_RotateY(yaw) Matrix_RotateX(pitch)` on (0, 0, length) with the yaw and pitch of `d`.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
fn reach(d: [i32; 3], length: i32) -> [i32; 3] {
    let mut v = d;
    while v.iter().any(|c| c.abs() > 0x3FFF) {
        v = v.map(|c| c >> 1);
    }
    let len = fixed::isqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
    if len == 0 {
        return [0, 0, length];
    }
    v.map(|c| c * length / len)
}

/// The cape's coefficients (Q8): `sBackSwayCoefficients`, `sSideSwayCoefficients`.
const BACK: [i32; JOINTS] = [0, 256, 128, 64, 26, 0, 0, 0, 0, 0, 0, 0];
const SIDE: [i32; JOINTS] = [0, 256, 230, 205, 179, 154, 128, 102, 77, 51, 26, 0];

/// One update of the cape from Ganondorf's forearms (world, Q8): `EnGanonMant_Draw`'s roots from the forearms, then each strand
/// (`EnGanonMant_UpdateStrand`) with En_Viewer's settings (`EnViewer_UpdateGanondorfCape`: no back push, back sway 0.25, side sway
/// -4.5, gravity -1, no floor, no distance) and params 0x23's: joints 6.5 apart, pushed 30 back each update, speeds unclamped.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
fn cape_step(st: &mut State, right: [i32; 3], left: [i32; 3], shape_yaw: i16) {
    let d = [left[0] - right[0], left[1] - right[1], left[2] - right[2]];
    let mid = [right[0] + d[0] / 2, right[1] + d[1] / 2, right[2] + d[2] / 2];
    let flat = fixed::hypot(d[0] >> 4, d[2] >> 4);
    let yaw = fixed::yaw_of(d[0], d[2]);
    let pitch = fixed::atan2s(flat, d[1] >> 4).wrapping_neg();
    let half = fixed::isqrt((d[0] >> 4) * (d[0] >> 4) + (d[1] >> 4) * (d[1] >> 4) + (d[2] >> 4) * (d[2] >> 4)) * 8;
    let base_yaw = yaw.wrapping_sub(0x4000);
    let push = turn_y([0, 0, -30 << 8], shape_yaw);
    let (ps, pc) = (fixed::sin(pitch), fixed::cos(pitch));
    for s in 0..STRANDS {
        // The strand's root on the half circle from the right forearm to the left, bulging back.
        let a = ((s as i32 * 32768 + 5) / 11) as i16;
        let (x, z) = (q12(fixed::sin(a), half), -q12(fixed::cos(a), half));
        let off = turn_y([x, -q12(z, ps), q12(z, pc)], yaw);
        let root = [mid[0] + off[0], mid[1] + off[1], mid[2] + off[2]];
        let back = (q12(fixed::sin((s as i32 * 31208) as i16), 64), q12(fixed::cos(a), -1152));
        let joints = &mut st.joints[s];
        let vel = &mut st.vel[s];
        for p in joints.iter_mut() {
            p[0] += push[0];
            p[2] += push[2];
        }
        joints[0] = root;
        for j in 1..JOINTS {
            let sway = turn_y([(back.1 * SIDE[j]) >> 8, 0, (back.0 * BACK[j]) >> 8], base_yaw);
            for k in 0..3 {
                vel[j][k] -= vel[j][k].clamp(-26, 26);
            }
            let old = joints[j];
            let prev = joints[j - 1];
            let d = [old[0] + vel[j][0] - prev[0] + sway[0], old[1] + vel[j][1] - prev[1] - 256, old[2] + vel[j][2] - prev[2] + sway[2]];
            let step = reach(d, 1664);
            let new = [prev[0] + step[0], prev[1] + step[1], prev[2] + step[2]];
            joints[j] = new;
            vel[j] = [(new[0] - old[0]) * 4 / 5, (new[1] - old[1]) * 4 / 5, (new[2] - old[2]) * 4 / 5];
        }
    }
}

/// The vision over the frame.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_story.text")]
#[inline(never)]
pub fn draw(e: &Ending, cr: &Mat3I16, ct: [i32; 3]) {
    let Some(st) = state() else { return };
    if matches!(e.scene, ending::SCENE_GERUDO_VALLEY | ending::SCENE_DEATH_MOUNTAIN_TRAIL) {
        scenery_draw(st, e, cr, ct);
    }
    if gods_part(e) {
        gods_draw(st, e, cr, ct);
        return;
    }
    let Some(pos) = vision_cue(e) else { return };
    let Some(p) = parts() else { return };
    let (Some(gallop), Some(rider), Some(fire), Some(cape)) = (p[PART_GALLOP], p[PART_RIDER], p[PART_FIRE], p[PART_CAPE]) else { return };
    let yaw = viewer_yaw(e);
    let frame = e.play.frame;
    // Type 6: the horse at the cue, speed 3.
    if let Some(horse) = crate::skin::PrmSkin::new(gallop).filter(|h| h.workspace_words() <= SKIN_WORDS) {
        room::render_actor_skinned(&horse, frame as usize * 3, &mut st.skin[..horse.workspace_words()], vram::ganon_horse_slots(), cr, ct,
            pos, yaw, 41);
    }
    // Type 5: Ganondorf, 6 units down, speed 3; the open hand (limb 23 of the cook) hidden; lit as every En_Viewer.
    let Some(skm) = Skm::new(rider) else { return };
    let at = [pos[0], pos[1] - 6, pos[2]];
    room::set_skel_scale(100);
    room::set_skel_tint((128, 128, 128));
    let lit = room::skel_lit();
    room::set_skel_lit(true);
    // SAFETY: single-threaded; the riding pose's scratch is free outside the title and the nightmare.
    let pose = unsafe { &mut *core::ptr::addr_of_mut!(crate::intro::RIDE_POSE) };
    pose.compute_q12(&skm, 0, (frame << 12) * 3, &Mat3I16::rotate_y((yaw as u16) >> 8));
    room::render_skeleton_hidden(&skm, pose, vram::ganon_rider_slots(), cr, ct, at, 1 << 23);
    room::set_skel_lit(lit);
    // The cape: the neck (limb HEAD's origin, EnViewer_GanondorfPostLimbDrawUpdateCapeVec) and the forearms 13 to either side, 3 up
    // and 10 back of it, turned by his yaw; one update a cutscene frame.
    let neck = [0, 1, 2].map(|k| (at[k] << 8) + pose.pos[14][k] * 256 / 100);
    if st.capped != frame + 1 {
        st.capped = frame + 1;
        let r = turn_y([-13 << 8, 3 << 8, -10 << 8], yaw);
        let l = turn_y([13 << 8, 3 << 8, -10 << 8], yaw);
        cape_step(st, [neck[0] + r[0], neck[1] + r[1], neck[2] + r[2]], [neck[0] + l[0], neck[1] + l[1], neck[2] + l[2]], yaw);
        st.origin = neck.map(|c| c >> 8);
        let o = st.origin.map(|c| c << 8);
        for (s, strand) in st.joints.iter().enumerate() {
            for (j, p) in strand.iter().enumerate() {
                let q = |k: usize| ((p[k] - o[k]) >> 6).clamp(-32767, 32767) as i16;
                st.verts[JOINTS * s + JOINTS - 1 - j] = Pos { x: q(0), y: q(1), z: q(2), pad: 0 };
            }
        }
    }
    if let Some(cape) = Prm::new(cape) {
        room::render_placed(&cape, vram::room_model_slots(1), cr, ct, st.origin, 1024, &st.verts, &mut st.scratch);
    }
    // The flames, 100 to either side and 420 down, from 400 ahead to 400 behind, each billboarded (D_01000000: its axes the camera's,
    // its height along the camera's up): translucent (Gfx_SetupDL_25Xlu), each blended over what is behind (the cook's three bands),
    // so the flames stacked along the line keep their yellow-to-red colours where a sum goes white. Each draws the cooked scroll phase
    // (texture k of `FIRE_PHASES`) nearest its tile 1's (Gfx_TwoTexScroll's `(10 * i - 20 * frames) % 512` quarter texels).
    if let Some(flame) = Prm::new(fire) {
        // The camera's right and up in the world (rows of `cr`), up being the one that points skyward.
        let up = if cr.m[1][1] < 0 { -1 } else { 1 };
        let slots = vram::room_model_slots(0);
        for (i, f) in st.fires.iter().enumerate() {
            let s = i32::from(f.scale);
            let mut model = Mat3I16::IDENTITY;
            for r in 0..3 {
                model.m[r][0] = ((i32::from(cr.m[0][r]) * s) >> 12) as i16;
                model.m[r][1] = ((i32::from(cr.m[1][r]) * s * up) >> 12) as i16;
                model.m[r][2] = ((i32::from(cr.m[2][r]) * s) >> 12) as i16;
            }
            let scroll = (10 * i as i32 - 20 * frame as i32).rem_euclid(512);
            let phase = ((scroll * FIRE_PHASES + 256) / 512 % FIRE_PHASES) as usize;
            room::render_actor_rotated(&flame, slots.get(phase..).unwrap_or(&[]), cr, ct, f.position(i), &model);
        }
    }
}
