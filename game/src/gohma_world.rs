//! Gohma's lair: the boss, its children and the pieces of its body (`gohma.rs`, `goma.rs`), the pool identity of Gohma in the
//! shared actor system, the skeleton pose and the draw of its parts. The state machines are in their own files; this one is what the
//! actor system, the collision system and the draw do around them. Everything here runs inside the Gohma owner's code lease and keeps
//! no code or data reference after a root returns.
use psx_gte::math::{Mat3I16, Vec3I16};
use psx_pad::{button, ButtonState, PadState};
use crate::{
    actors::{ActorSystem, Oact},
    collision::Col,
    dyna_owners::ActorOwner,
    env::Env,
    followcam::FollowCam,
    goma::{self, Brood, Larva},
    item_hits::{AcShape, Attack, ItemHits, DMG_DEFAULT, DMG_DEKU_NUT, DMG_SLINGSHOT},
    gohma::{self, Context, Events, State},
    gohma_bank::{self as bank, Bank},
    nf::{self, S, W},
    player::Player,
    player_hit::Hurt,
    save::{ActiveSceneFlags, SaveContext},
    shield_collision::{Frame, Hit as ShieldHit},
    shield_guard::Guard,
    prm::Prm,
    skeleton::{euler_zyx, rot_x16, rot_y16, rot_z16, Pose, Skm},
    sword_collision::{cylinder_hit_distance, cylinder_quad_hit, sphere_quad, Quad},
};

crate::sphere_services!(".overlay.oot_gohma.text");

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Data,
    Capacity,
}

/// `EVENTCHKINF_BEGAN_GOHMA_BATTLE`.
const EVENT_BEGAN_BATTLE: u16 = 0x70;

/// The lair's world: everything the owner keeps while the room is live. It lives in a slab of the scene bundle (`scene_bundle::load`).
pub struct World {
    pub owner: ActorOwner,
    pub boss: State,
    /// Distance and yaw use the positions just before BossGoma_Update.
    pub attention_cache: [[i32; 3]; 2],
    /// Link's cutscene state: 0 free, 1 standing (`PLAYER_CSACTION_1`, 8), 2 turning to look (`PLAYER_CSACTION_2`), 3 throwing a nut,
    /// 4 the first person view, 5 walking into the blue warp (`PLAYER_CSACTION_10`), 6 in its light (`PLAYER_CSACTION_11`).
    pub cs: u8,
    /// The main camera as the cutscene found it (`mainCam->eye`, `at`: the camera sleeps while the sub camera runs), Q8.
    main_eye: [i32; 3],
    main_at: [i32; 3],
    /// `envCtx.lightSettingOverride` as a blend between two of the lair's six settings (`light_blend` 0 to 255).
    light_from: u8,
    light_to: u8,
    light_blend: u8,
    light_dirty: bool,
    /// The skeleton of the last pose: world rotation and position of each of the 85 limbs (model units, before the 1/100 scale).
    rot: [Mat3I16; bank::LIMBS],
    pos: [[i32; 3]; bank::LIMBS],
    /// The cooked bank, parsed in place at the room's construction (the scene kit keeps only its bytes).
    bank: Bank<'static>,
    /// The centres of the body collider's spheres in whole world units, as the last draw left them (`Collider_UpdateSpheres`).
    pub sph: [[i16; 3]; gohma::SPHERE_LIMBS.len()],
    /// What hit the eye since the last tick, and whether any of Gohma's attack spheres touched Link in the last contact pass.
    hit: gohma::Hit,
    at_hit: bool,
    /// The half frames of Link's clip while `cs` is 2 (turning to look at Gohma), 3 (throwing a nut: both the original's 1.5 frames an
    /// update) or 6 (the blue warp: 2/3 of that, one frame).
    pub link_frame2: i32,
    /// The first person view (C-up, `cs` 4): the heading and pitch the stick has turned it to.
    pub fp_yaw: i16,
    pub fp_pitch: i16,
    nut: Option<Nut>,
    flash: Option<Flash>,
    /// The three children of Boss_Goma.
    pub brood: Brood,
    pub(crate) rand: u32,
    /// `Item_B_Heart`, and whether Link stands where it offers itself (the main loop starts the item get).
    pub heart: Option<Heart>,
    pub heart_offer: bool,
    /// `Door_Warp1` of the dungeon child, and whether it has taken Link out (the main loop starts the transition).
    pub warp: Option<Warp>,
    pub warp_exit: bool,
    /// `Door_Shutter` of style Gohma block: its height while it falls into the doorway and its fall speed (Q12).
    block: Option<(W, S)>,
}

/// `Door_Warp1` (`WARP_DUNGEON_CHILD`): the blue warp. Values are the original's: `scale` 0 to 100, `ray_xz` and `portal_xz` the
/// two layers' growth, alphas 0 to 255, `lift` the `unk_194` and `unk_198` heights.
#[derive(Clone, Copy)]
pub struct Warp {
    pub pos: [W; 3],
    pub(crate) portal_xz: i32,
    pub(crate) ray_xz: i32,
    pub(crate) ray_alpha: i32,
    pub(crate) warp_alpha: i32,
    pub(crate) portal_lift: S,
    pub(crate) ray_lift: S,
    pub(crate) scroll: i32,
    /// Updates since it appeared (`play->state.frames` for its scroll).
    pub(crate) frames: u32,
    /// 0 appearing, 1 waiting for Link, 2 taking Link out.
    pub(crate) phase: u8,
    pub(crate) timer: i16,
    pub(crate) walk_speed: i16,
    /// The view when Link stepped in (OnePointCutscene 9703's first keyframe holds it): eye and at (Q8), fov (Q12 degrees).
    pub(crate) cam_eye: [i32; 3],
    pub(crate) cam_at: [i32; 3],
    pub(crate) cam_fov: i32,
    /// Link's rise out of the warp (`DoorWarp1_ChildWarpOut`: gravity +0.1 once `unk_1B2` reaches 101, none past 10 units an update):
    /// height above the warp and speed, Q8 units.
    pub(crate) lift: i32,
    pub(crate) lift_v: i32,
}

/// `Item_B_Heart`: the heart container that rises out of the dead boss.
#[derive(Clone, Copy)]
pub struct Heart {
    home: [W; 3],
    pub pos: [W; 3],
    tick: i16,
    rise: S,
    scale: S,
    yaw: i16,
}





/// What the main loop knows of Link's hands this tick: the C buttons pressed (bit 0 left, 1 down, 2 right), the right hand's world
/// position (Q8) and whether he can act (on the ground, no text, no sword swing, no door).
#[derive(Clone, Copy)]
pub struct ItemInput {
    /// This tick's pad poll and the previous tick's buttons (the C buttons are edges).
    pub pad: PadState,
    pub before: ButtonState,
    /// The pose's right-hand limb position, hundredths of a unit (`bodyPartsPos[PLAYER_BODYPART_R_HAND]`).
    pub hand_centi: [i32; 3],
    pub free: bool,
    /// `player->meleeWeaponState != 0`.
    pub melee: bool,
}

/// `EnArrow` of type `ARROW_NUT` in flight: position and velocity in Q8.
#[derive(Clone, Copy)]
struct Nut {
    pos: [i32; 3],
    speed: i32,
    vy: i32,
    yaw: i16,
    timer: i8,
    started: bool,
    touched: bool,
}

/// `EnMFire1`: the cylinder (radius 200, height 200) of a burst nut, for five updates.
#[derive(Clone, Copy)]
struct Flash {
    pos: [i32; 3],
    timer: u8,
}

/// `ITEM_DEKU_NUT`, its inventory slot, and `NA_SE_IT_DEKU` and `NA_SE_VO_LI_SWORD_N`.
const ITEM_NUT: u8 = 0x01;
const SLOT_NUT: usize = 1;
const SFX_NUT_BURST: u16 = 0x182B;
/// The child's voice: `Player_PlayVoiceSfx` adds the age's offset (0x20) to `NA_SE_VO_LI_SWORD_N`.
const SFX_LINK_THROW: u16 = 0x6820;
pub const WORLD_WORDS: usize = (core::mem::size_of::<World>() + 3) / 4;

/// What the tick asks the caller to do.
#[derive(Clone, Copy, Default)]
pub struct Out {
    pub alive: bool,
    /// `play->damagePlayer(play, -8)`: where from.
    pub hurt: Option<[i32; 3]>,
    /// A placed larva's `Item_DropCollectibleRandom(TABLE_3)`: where, and `Rand_ZeroOne() * 16`.
    pub drop: Option<([i32; 3], u8)>,
}

pub enum Op<'a, 'b> {
    /// Construct the lair's actors from room 1's placements into `memory`.
    Init { slot: &'a mut Option<&'static mut World>, memory: &'static mut [u32], pool: &'a mut ActorSystem, placements: &'a Oact<'b>,
        bytes: &'static [u8], flags: &'a ActiveSceneFlags, seed: u32 },
    Tick { world: &'a mut World, pool: &'a mut ActorSystem, col: Option<&'a Col<'b>>, link: &'a mut Player,
        model: Option<&'a Skm<'b>>, cam: &'a mut FollowCam, save: &'a mut SaveContext, flags: &'a mut ActiveSceneFlags, frames: u32,
        view: (&'a Mat3I16, [i32; 3]), items: ItemInput, hits: &'a mut ItemHits, drawn: bool },
    Draw { world: &'a mut World, pose: &'a mut Pose, camera: &'a Mat3I16, camera_t: [i32; 3],
        larva: Option<&'a Skm<'b>>, egg: Option<&'a Prm<'b>>, fragment: Option<&'a Prm<'b>>, heart: Option<&'a Prm<'b>>,
        warp: Option<&'a Prm<'b>>, door_block: Option<&'a Prm<'b>> },
    /// The blade quads of this tick against the eye; true when one struck it.
    Sword { world: &'a mut World, pool: &'a ActorSystem, quads: &'a [Option<Quad>; 2] },
    /// The collider pass against Link: the push of the OC spheres, the touch (or the shield's bounce) of the AT spheres.
    Contacts { world: &'a mut World, pool: &'a ActorSystem, frame: Frame, player: &'a mut Player, guard: &'a mut Guard, hurt: &'a mut Hurt },
    Destroy { slot: &'a mut Option<&'static mut World>, pool: &'a mut ActorSystem },
}

/// Receipt words the journeys read. 0: Gohma alive (1) or gone (0); 1: action; 2: health; 3..=5: position (whole units); 6: the
/// clip; 7: its frame; 8: larvae alive; 9: Link's cutscene state; 10: visual state; 11: events (bit 0 camera, 1 title card, 2 boss music,
/// 3 door, 4 heart, 5 warp); 12: blade quads tested against the eye; 13: blades that struck it; 14..16: the eye's centre; 17: the heart (0 none, 1 floating, 2 offered); 18: the warp (0 none, 1 appearing, 2 waiting, 3 taking Link); 19: the doorway block.
#[no_mangle]
#[link_section = ".bss.oot_pad"]
pub static mut OOT_GOHMA_STATE: [i32; 20] = [0; 20];

macro_rules! receipt {
    ($i:expr, $v:expr) => { unsafe { OOT_GOHMA_STATE[$i] = $v; } };
}

ovl! {
pub fn run(op: Op<'_, '_>) -> Out {
    match op {
        Op::Init { slot, memory, pool, placements, bytes, flags, seed } => {
            let _ = init(slot, memory, pool, placements, bytes, flags, seed);
            Out::default()
        }
        Op::Tick { world, pool, col, link, model, cam, save, flags, frames, view, items, hits, drawn } => {
            let out = tick(world, pool, col, link, model, cam, save, flags, frames, view, items, hits);
            // The original draws after every update, and the draw leaves the points the next update reads.
            if !drawn && !world.boss.killed {
                // SAFETY: the bank is read-only after construction.
                compute_pose(world, unsafe { &*core::ptr::addr_of!(world.bank) }, false);
            }
            out
        }
        Op::Draw { world, pose, camera, camera_t, larva, egg, fragment, heart, warp, door_block } => {
            draw(world, pose, camera, camera_t);
            draw_children(world, larva, egg, fragment, heart, warp, door_block, pose, camera, camera_t);
            Out::default()
        }
        Op::Destroy { slot, pool } => {
            destroy(slot, pool);
            Out::default()
        }
        Op::Sword { world, pool, quads } => Out { alive: sword(world, pool, quads), ..Out::default() },
        Op::Contacts { world, pool, frame, player, guard, hurt } => {
            contacts(world, pool, frame, player, guard, hurt);
            Out::default()
        }
    }
}
}

/// The frame of Link's throw at which the nut leaves his hand.
const NUT_LEAVES: i32 = 6;

ovl! {
/// The C buttons newly pressed (bit 0 C-left on Triangle, 1 C-down on Circle, 2 C-right on L2, 3 C-up on R2) and B (Square, bit 4), A (Cross, bit 5).
fn c_buttons(now: &ButtonState, before: &ButtonState) -> u8 {
    let edge = |b: u16| u8::from(now.is_held(b) && !before.is_held(b));
    edge(button::TRIANGLE) | edge(button::CIRCLE) << 1 | edge(button::L2) << 2 | edge(button::R2) << 3 | edge(button::SQUARE) << 4 | edge(button::CROSS) << 5
}

/// The left stick (or the D-pad) as the original reads it: right and up positive, at most 70.
fn pad_stick(state: &PadState) -> [i32; 2] {
    let b = state.buttons;
    let (mut x, mut y) = if state.mode.has_sticks() { let (lx, ly) = state.sticks.left_centered(); ((lx as i32 * 70) / 127, -(ly as i32 * 70) / 127) } else { (0, 0) };
    if b.is_held(button::UP) { y = 70 }
    if b.is_held(button::DOWN) { y = -70 }
    if b.is_held(button::LEFT) { x = -70 }
    if b.is_held(button::RIGHT) { x = 70 }
    [x, y]
}

/// Link's Deku Nut in the lair: the C button, the throw, the nut's flight and its burst (`EnMFire1`, an attack of the item hit table).
fn use_items(world: &mut World, col: Option<&Col<'_>>, link: &mut Player, save: &mut SaveContext, items: ItemInput, hits: &mut ItemHits) {
    let pressed = c_buttons(&items.pad.buttons, &items.before);
    // The lair owns first person and thrown nuts. Both use the same upper
    // action admission as the regular Player item tick.
    let can_start = items.free && link.guard_items == crate::shield_guard::ItemUse::Free;
    let stick = pad_stick(&items.pad);
    let hand: [i32; 3] = core::array::from_fn(|k| nf::from_link_hand(link.pos[k], items.hand_centi[k]));
    if world.cs == 4 {
        // The first person view: the stick turns Link and his view, C-up, B or A put it away.
        link.speed_xz = 0;
        world.fp_yaw = world.fp_yaw.wrapping_sub((stick[0] * 30) as i16);
        world.fp_pitch = (i32::from(world.fp_pitch) + stick[1] * 30).clamp(-0x3E80, 0x3E80) as i16;
        link.yaw = world.fp_yaw;
        link.shape_yaw = world.fp_yaw;
        if pressed & 0x38 != 0 { world.cs = 0; }
    } else if world.cs == 0 && can_start && pressed & 8 != 0 {
        world.cs = 4;
        world.fp_yaw = link.shape_yaw;
        world.fp_pitch = 0;
    } else if world.cs == 3 {
        let before = world.link_frame2;
        world.link_frame2 += 3;
        link.speed_xz = 0;
        if before < NUT_LEAVES && world.link_frame2 >= NUT_LEAVES {
            let ammo = &mut save.inventory.ammo[SLOT_NUT];
            *ammo = (*ammo - 1).max(0);
            // `rot.x` 4000: the nut leaves at 80 units an update, aimed down.
            let (sin, cos) = (nf::sin_q15(4000), nf::cos_q15(4000));
            world.nut = Some(Nut {
                pos: hand,
                speed: (80 * 256 * cos) >> 15,
                vy: -((80 * 256 * sin) >> 15),
                yaw: link.shape_yaw,
                timer: 0,
                started: false,
                touched: false,
            });
            crate::enemy_sfx(SFX_LINK_THROW);
        }
        // The clip is 12 frames: 8 updates, then Link is his own again (the original plays the 19 frame stand-up over his idle).
        if world.link_frame2 >= 24 { world.cs = 0; }
    } else if world.cs == 0 && can_start && pressed & 7 != 0 {
        let k = (pressed & 7).trailing_zeros() as usize;
        if save.equipment.button_items[1 + k] == ITEM_NUT && save.inventory.ammo[SLOT_NUT] > 0 {
            world.cs = 3;
            world.link_frame2 = 0;
        }
    }
    if let Some(mut nut) = world.nut.take() {
        if !nut.started {
            nut.started = true;
            nut.timer = 15;
            world.nut = Some(nut);
        } else {
            nut.timer -= 1;
            if nut.timer <= 0 {
                // Gone without a sound.
            } else if nut.touched {
                world.flash = Some(Flash { pos: nut.pos, timer: 0 });
                crate::enemy_sfx(SFX_NUT_BURST);
            } else {
                let gravity = if nut.timer <= 7 { -102 } else { 0 };
                nut.vy = (nut.vy + gravity).max(-150 * 256);
                let from = nut.pos;
                // `Actor_UpdatePos` at the 20 Hz update rate (1.5).
                nut.pos[0] += ((nut.speed * nf::sin_q15(nut.yaw)) >> 15) * 3 / 2;
                nut.pos[2] += ((nut.speed * nf::cos_q15(nut.yaw)) >> 15) * 3 / 2;
                nut.pos[1] += nut.vy * 3 / 2;
                let units = |p: [i32; 3]| p.map(|v| v >> 8);
                if let Some(hit) = col.and_then(|c| c.line_test(units(from), units(nut.pos), crate::collision::CHECK_ALL, crate::collision::IGNORE_PROJECTILES)) {
                    nut.touched = true;
                    nut.pos = hit.pos.map(|v| v << 8);
                }
                world.nut = Some(nut);
            }
        }
    }
    if let Some(mut flash) = world.flash.take() {
        flash.timer += 1;
        if flash.timer < 5 {
            // `EnMFire1`: a cylinder of radius 200 and height 200 at the burst, `DMG_DEKU_NUT`, for this tick's pass.
            let at = flash.pos.map(|v| (v >> 8) as i16);
            let _ = hits.stage_at(Attack { from: at, to: at, radius: 200, height: 200, dmg: DMG_DEKU_NUT, damage: 0, tag: 3 });
            world.flash = Some(flash);
        }
    }
}
}

ovl! {
/// The item hit table's last pass, read as the blades' are: Gohma's eye (`BossGoma_UpdateHit`: a seed or a nut on element 0) and the
/// larvae (`brood_take_hits`). A blade's hit of this tick (the sword phase ran first) is kept.
fn take_item_hits(world: &mut World, hits: &mut ItemHits) {
    if let Some(hit) = hits.take(world.owner) {
        if world.hit == gohma::Hit::None {
            world.hit = if hit.dmg & DMG_DEKU_NUT != 0 { gohma::Hit::Nut } else if hit.dmg & DMG_SLINGSHOT != 0 { gohma::Hit::Seed } else { gohma::Hit::None };
        }
    }
    goma::brood_take_hits(&mut world.brood, hits);
}
}

ovl! {
/// `CollisionCheck_SetAC` of the eye (the body JntSph's element 0, the only one Gohma reads) and of the larvae's AC cylinders.
fn register_item_shapes(world: &World, pool: &ActorSystem, hits: &mut ItemHits, melee: bool) {
    if pool.native_enemy_active(world.owner) && !world.boss.killed {
        let _ = hits.register(AcShape { owner: world.owner, element: 0, centre: world.sph[0], radius: gohma::SPHERE_RADIUS[0], height: 0,
            accepts: DMG_DEFAULT });
    }
    goma::brood_register(&world.brood, hits, melee);
}
}

ovl! {
/// `DoorWarp1_Init` of `WARP_DUNGEON_CHILD` at (x, the boss's floor, z).
fn make_warp(world: &mut World, at: [W; 2]) {
    if world.warp.is_some() { return; }
    let y = world.boss.pos[1];
    world.warp = Some(Warp {
        pos: [at[0], y, at[1]], portal_xz: -140, ray_xz: -80, ray_alpha: 0, warp_alpha: 0,
        portal_lift: S::ratio(3, 10), ray_lift: S::ratio(3, 10), scroll: 0, frames: 0, phase: 0, timer: 0, walk_speed: 0,
        cam_eye: [0; 3], cam_at: [0; 3], cam_fov: 0, lift: 0, lift_v: 0,
    });
}
}

ovl! {
/// `DoorShutter_GohmaBlockFall`: gravity -2 (at the 20 Hz rate) until the doorway's floor, where it stays.
fn block_tick(world: &mut World, col: Option<&Col<'_>>) {
    let Some((y, vel)) = world.block.as_mut() else { return };
    let floor = col.and_then(|c| c.entity_floor(165, y.trunc() + 50, 398)).map_or(W::units(-640), |(f, _)| W::units(f));
    if *y > floor {
        *vel = (*vel + S::int(-2)).max(S::int(-20));
        *y = (*y + (*vel * S::ratio(3, 2)).to_w()).max(floor);
        // `NA_SE_EV_STONE_BOUND` as it lands (DoorShutter_GohmaBlockFall).
        if *y == floor { crate::sfx::play_id(0x281D); }
    }
}
}

ovl! {
/// `ItemBHeart_Update`: it floats above where Gohma fell, turning, and offers itself to Link within 30 units (40 high).
fn heart_tick(world: &mut World, spawn: bool, link: &Player) {
    if spawn && world.heart.is_none() {
        let home = world.boss.pos;
        world.heart = Some(Heart { home, pos: home, tick: 0, rise: S::ZERO, scale: S::ZERO, yaw: 0 });
    }
    world.heart_offer = false;
    let Some(h) = world.heart.as_mut() else { return };
    h.tick += 1;
    // `Math_SinS(unk_164 * 0x60C) * 5 + 20`.
    let wave = (nf::sin_q15(h.tick.wrapping_mul(0x60C)) * 5) >> 15;
    let target = h.home[1] + W::units(20 + wave);
    gohma::approach_w(&mut h.pos[1], target, S::ratio(1, 10), h.rise.to_w());
    gohma::approach_s32(&mut h.rise, S::int(2), S::ONE, S::ratio(1, 10));
    h.yaw = h.yaw.wrapping_add(0x400);
    gohma::approach_s32(&mut h.scale, S::ratio(4, 10), S::ratio(1, 10), S::ratio(1, 100));
    let (dx, dz) = (W(link.pos[0]) - h.pos[0], W(link.pos[2]) - h.pos[2]);
    let near = dx * dx + dz * dz <= W::units(30) * W::units(30);
    // `Actor_OfferGetItem` refuses while Link is in a cutscene that halts the actors (PLAYER_STATE1_29: the blue warp's walk and light).
    world.heart_offer = near && (W(link.pos[1]) - h.pos[1]).abs() <= W::units(40) && world.cs == 0;
}
}

ovl! {
/// The children of Boss_Goma for one tick: the egg a tail laid, then the brood (`brood_tick`).
fn children_tick(world: &mut World, spawn: Option<u8>, col: Option<&Col<'_>>, link: &Player, larva_skm: Option<&Skm<'_>>, melee: bool) {
    if let Some(i) = spawn {
        let tail = world.boss.last_tail;
        let yaw = (i32::from(i) * 21845) as i16;
        let seed = world.rand ^ 0xE66;
        world.brood.larvae[usize::from(i)] = Some(Larva::new(i, [tail[0], tail[1] - W::units(50), tail[2]], yaw, seed));
    }
    let Some(skm) = larva_skm else { return };
    let out = goma::brood_tick(&mut world.brood, &mut world.rand, col, link, skm, melee, world.boss.door_down);
    for i in 0..3 { if out.child_dead >> i & 1 != 0 { world.boss.children[i] = -1; } }
}
}


ovl! {
/// `EnGoma_Draw`: the eggs, the larvae's skeletons and the fragments.
fn draw_children(world: &World, larva: Option<&Skm<'_>>, egg: Option<&Prm<'_>>, fragment: Option<&Prm<'_>>, heart: Option<&Prm<'_>>,
    warp: Option<&Prm<'_>>, door_block: Option<&Prm<'_>>, pose: &mut Pose, camera: &Mat3I16, camera_t: [i32; 3]) {
    if let (Some((y, _)), Some(model)) = (world.block.as_ref(), door_block) {
        crate::room::render_actor(model, crate::vram::actor_model_slots(crate::vram::ACTOR_MODEL_GOHMA_DOOR), camera, camera_t, [165, y.trunc(), 398], -0x705C, 4096);
    }
    if let (Some(w), Some(model)) = (world.warp.as_ref(), warp) {
        // `DoorWarp1_DrawWarp`: the portal cone, then the same cone again as the ray, each a little higher and wider.
        let slots = crate::vram::actor_model_slots(crate::vram::ACTOR_MODEL_RUPEE_GREEN);
        let at = [w.pos[0].trunc(), w.pos[1].trunc() + 1, w.pos[2].trunc()];
        let growth = |xz: i32, lift: S| {
            let k = if lift >= S::ONE { 0 } else { 4096 - lift.0 };
            ((4096 + xz * k / 100).max(41) as i32).min(40000)
        };
        // The cooked texture 0 is the light each texel adds at full alpha with the idle colours (`lerp(ENV, PRIM, i) * i`, prim (0, 255,
        // 255), env (0, 0, 255)); texture 1 the same at `temp_f0` 1, where prim and env are both white. The light at `temp_f0`
        // (`1 - (2 - unk_194) / 1.7`, 0 until the warp lifts Link) is linear in it, so the two are drawn additively, each scaled by its
        // share and the layer's alpha (`warpAlpha` for the portal, `lightRayAlpha` for the ray): the warp goes white as it lifts Link.
        // Both tiles scroll alike (segment 8): `frames * 10` across, `-2 * unk_19C` down, in quarter texels.
        let white = (4096 - (2 * 4096 - w.portal_lift.0) * 10 / 17).clamp(0, 4096);
        let white_slots = [slots.get(1).copied().unwrap_or(slots[0])];
        let shift = ((((w.frames * 10) & 0xFF) >> 2) as u8).wrapping_neg();
        let shift = (shift, (((w.scroll * 2) & 511) >> 2) as u8);
        let tint = |a: i32, share: i32| { let k = ((a.clamp(0, 255) * share / 4096 * 128 + 127) / 255) as u8; (k, k, k) };
        crate::room::set_additive(true);
        for (lift, xz, a, rise) in [(w.portal_lift, w.portal_xz, w.warp_alpha, 230), (w.ray_lift, w.ray_xz, w.ray_alpha, 60)] {
            if a <= 0 { continue; }
            // `Matrix_Translate(0, unk_194 * 230, 0)` then `Matrix_Scale(xzScale, 1, xzScale)` for the cone's second ring (segment 9).
            let height = (lift.0 * rise) >> 12;
            let xz = growth(xz, lift);
            crate::room::set_model_tint(tint(a, 4096 - white));
            crate::room::render_warp_cone(model, slots, camera, camera_t, at, height, xz, shift);
            if white > 0 {
                crate::room::set_model_tint(tint(a, white));
                crate::room::render_warp_cone(model, &white_slots, camera, camera_t, at, height, xz, shift);
            }
        }
        crate::room::set_model_tint((128, 128, 128));
        crate::room::set_additive(false);
    }
    if let (Some(h), Some(model)) = (world.heart.as_ref(), heart) {
        crate::room::render_actor(model, crate::vram::actor_model_slots(crate::vram::ACTOR_MODEL_DEKU_STICK_GET), camera, camera_t,
            [h.pos[0].trunc(), h.pos[1].trunc(), h.pos[2].trunc()], h.yaw, h.scale.0);
    }
    let slots = [crate::vram::mido_slots(), crate::vram::actor_model_slots(crate::vram::ACTOR_MODEL_GOSSIP),
        crate::vram::actor_model_slots(crate::vram::ACTOR_MODEL_SIGN)];
    goma::draw_brood(&world.brood, larva, egg, fragment, slots, pose, camera, camera_t);
}
}

ovl! {
/// `BossGoma_Init`: the placement binds Gohma's pool identity, the state is built in place in the bundle's slab.
fn init(slot: &mut Option<&'static mut World>, memory: &'static mut [u32], pool: &mut ActorSystem, placements: &Oact<'_>, bytes: &'static [u8],
    flags: &ActiveSceneFlags, seed: u32) -> Result<(), Error> {
    // The bot's fight has the same chances in every build, whatever tick the lair was entered on.
    let seed = if cfg!(feature = "bosspilot") { 0x5A } else { seed };
    if memory.len() * 4 < core::mem::size_of::<World>() || memory.as_ptr() as usize % 4 != 0 { return Err(Error::Capacity); }
    let entry = placements.entries().iter().copied().find(|e| e.id == gohma::ACTOR_ID).ok_or(Error::Data)?;
    // A defeated Gohma is not there: Boss_Goma leaves the warp at the room's centre and the heart (unless Link took it) and kills itself.
    let cleared = flags.clear(1).unwrap_or(false) || cfg!(feature = "bosscleared");
    let owner = if cleared {
        ActorOwner { profile: 0, slot: 0, generation: 0 }
    } else {
        pool.bind_native_enemy(entry, 1).ok_or(Error::Data)?
    };
    let ptr = memory.as_mut_ptr().cast::<World>();
    // SAFETY: the slab is word aligned and large enough (checked above); the boss is built where it lives.
    // SAFETY: the bank is built where it lives, before the boss that reads it.
    // Her name card follows the bank in its chunk (the bank's length is its header's word at 20).
    // A chunk with no card, or a card that does not load, is a broken chunk: the boss does not start without it.
    if bytes.len() < 24 { return Err(Error::Data); }
    let (bytes, card) = bytes.split_at_checked(psx_math::le::read_u32(bytes, 20) as usize).ok_or(Error::Data)?;
    if !crate::place_name::load_into(crate::place_name::BOSS, card) { return Err(Error::Data); }
    if !Bank::new_at(unsafe { core::ptr::addr_of_mut!((*ptr).bank) }, bytes)
        || State::new_at(unsafe { core::ptr::addr_of_mut!((*ptr).boss) }, unsafe { &*core::ptr::addr_of!((*ptr).bank) }, seed).is_none() {
        if !cleared { let _ = pool.release_native_enemy_after_destroy(owner); }
        return Err(Error::Data);
    }
    unsafe {
        let boss = &mut (*ptr).boss;
        boss.pos[0] = W::units(i32::from(entry.pos_x));
        boss.pos[2] = W::units(i32::from(entry.pos_z));
        boss.killed = cleared;
    }
    // SAFETY: the slab is word aligned, at least `size_of::<World>()` bytes (checked above) and owned by this scene; nothing else
    // refers to it, and `World` holds no destructor. The world is built field by field in place: a `World` value on the stack would
    // be one of the deepest frames of the scene load (the link guarantees a stack of `STACK_RESERVE`, which it overran by 1 KB).
    unsafe {
        macro_rules! put {
            ($field:ident, $value:expr) => { core::ptr::addr_of_mut!((*ptr).$field).write($value) };
        }
        put!(owner, owner);
        put!(attention_cache, [[0; 3]; 2]);
        put!(cs, 0);
        put!(main_eye, [0; 3]);
        put!(main_at, [0; 3]);
        // `BossGoma_SetupEncounter`: light setting 4 at once.
        put!(light_from, 4);
        put!(light_to, 4);
        put!(light_blend, 255);
        put!(light_dirty, true);
        for l in 0..bank::LIMBS {
            core::ptr::addr_of_mut!((*ptr).rot[l]).write(Mat3I16::IDENTITY);
            core::ptr::addr_of_mut!((*ptr).pos[l]).write([0; 3]);
        }
        for k in 0..gohma::SPHERE_LIMBS.len() { core::ptr::addr_of_mut!((*ptr).sph[k]).write([0; 3]); }
        put!(hit, gohma::Hit::None);
        put!(at_hit, false);
        put!(link_frame2, 0);
        put!(fp_yaw, 0);
        put!(fp_pitch, 0);
        put!(nut, None);
        put!(flash, None);
        // The larvae are Boss_Goma's children, not pool actors: their identity in the item hit table is En_Goma's profile, the slot
        // and the boss's generation.
        goma::Brood::init_at(core::ptr::addr_of_mut!((*ptr).brood), core::array::from_fn(|i| ActorOwner { profile: 0x002B, slot: i as u8, generation: owner.generation }));
        put!(rand, seed ^ 0x5EED);
        put!(heart, None);
        put!(heart_offer, false);
        put!(warp, None);
        put!(warp_exit, false);
        put!(block, None);
        *slot = Some(&mut *ptr);
    }
    if cleared {
        // `BossGoma_Init` of a defeated Gohma: the warp at the centre of the room, the heart where it fell.
        if let Some(world) = slot.as_deref_mut() {
            let y = W::units(-640);
            if flags.collectible(0x1F).map_or(true, |taken| !taken) {
                let home = [W::units(141), y, W::units(-84)];
                world.heart = Some(Heart { home, pos: home, tick: 0, rise: S::ZERO, scale: S::ZERO, yaw: 0 });
            }
            world.boss.pos[1] = y;
            make_warp(world, [W::ZERO, W::ZERO]);
        }
    }
    Ok(())
}
}

ovl! {
/// `BossGoma_Destroy` at a room or scene change: the pool slot goes.
fn destroy(slot: &mut Option<&'static mut World>, pool: &mut ActorSystem) {
    if let Some(world) = slot.take() {
        let _ = pool.release_native_enemy_after_destroy(world.owner);
    }
}
}

/// En_Goma's actor id: the placed eggs' entries.
pub const EGG_ACTOR_ID: u16 = 0x002B;

/// Receipt words the journeys read of a room's placed eggs. 0: eggs (still in their shells); 1: larvae out of their shells; 2: eggs
/// and larvae gone; 3: hits of the item hit table taken; 4: drops; 5: blade strikes; 6: contact passes in which a larva touched Link;
/// 7: height of the first egg or larva (whole units).
#[no_mangle]
#[link_section = ".bss.oot_pad"]
pub static mut OOT_EGG_STATE: [i32; 8] = [0; 8];

ovl! {
/// `Math_Vec3f_Yaw` on Q8 deltas.
fn yaw_of(dx: W, dz: W) -> i16 {
    let (mut x, mut z) = (dx.0, dz.0);
    while x.abs() > 65000 || z.abs() > 65000 {
        x >>= 1;
        z >>= 1;
    }
    crate::fixed::yaw_of(x, z)
}
}

ovl! {
/// `actor.projectedPos`: the position in the view, as the original's projection leaves it (x and y scaled by the field of view
/// of the default camera, z the depth), in whole units.
fn projected(pos: [W; 3], camera: &Mat3I16, camera_t: [i32; 3]) -> [i32; 3] {
    let v = nf::view_of(pos, camera.m, camera_t);
    [(v[0].trunc() * 1299) / 1000, (v[1].trunc() * 1732) / 1000, v[2].trunc()]
}
}

/// One channel of `light_mix3`.
#[inline(always)]
fn light_mix(x: u8, y: u8, k: i32) -> u8 {
    ((i32::from(x) * (255 - k) + i32::from(y) * k) / 255) as u8
}

ovl! {
/// One blend step of `apply_light`: `x` to `y` by `k` of 255, per channel.
fn light_mix3(x: (u8, u8, u8), y: (u8, u8, u8), k: i32) -> (u8, u8, u8) {
    (light_mix(x.0, y.0, k), light_mix(x.1, y.1, k), light_mix(x.2, y.2, k))
}
}

ovl! {
/// The environment adjustment of `apply_light`: `d` added to `c`, per channel, clamped.
fn light_add(c: (u8, u8, u8), d: [i16; 3]) -> (u8, u8, u8) {
    ((i32::from(c.0) + i32::from(d[0])).clamp(0, 255) as u8, (i32::from(c.1) + i32::from(d[1])).clamp(0, 255) as u8,
        (i32::from(c.2) + i32::from(d[2])).clamp(0, 255) as u8)
}
}

ovl! {
/// The light of the lair as the environment's override leaves it: a blend of two settings plus the flash of the dying body.
fn apply_light(world: &World) {
    let Some(env) = Env::new(crate::scene_runtime::SceneId::DekuBoss.env()) else { return };
    let (a, b) = (env.get(usize::from(world.light_from)), env.get(usize::from(world.light_to)));
    let k = i32::from(world.light_blend);
    // Functions of this image, not closures: a closure is a symbol of its own, linked in the resident code.
    let (adj_a, adj_f) = (world.boss.adj_ambient, world.boss.adj_fog);
    let fog = light_add(light_mix3(a.fog_color, b.fog_color, k), adj_f);
    let near = (i32::from(a.fog_near) * (255 - k) + i32::from(b.fog_near) * k) / 255;
    let far = (i32::from(a.z_far) * (255 - k) + i32::from(b.z_far) * k) / 255;
    crate::room::set_fog(fog, near, far);
    crate::room::set_env_lights(light_add(light_mix3(a.ambient, b.ambient, k), adj_a), a.light1_dir, light_mix3(a.light1_color, b.light1_color, k),
        a.light2_dir, light_mix3(a.light2_color, b.light2_color, k));
}
}

ovl! {
/// One `BossGoma_Update` and the actor system's work around it, then its requests of the rest of the game.
fn tick(world: &mut World, pool: &mut ActorSystem, col: Option<&Col<'_>>, link: &mut Player, model: Option<&Skm<'_>>,
    cam: &mut FollowCam, save: &mut SaveContext, flags: &mut ActiveSceneFlags, frames: u32, view: (&Mat3I16, [i32; 3]), items: ItemInput,
    hits: &mut ItemHits) -> Out {
    let mut out = Out::default();
    // `TitleCard_Update` (Actor_UpdateAll): the name card's timers run every tick.
    crate::place_name::boss_update();
    if !world.boss.killed && !pool.native_enemy_active(world.owner) { return out; }
    world.rand = psx_fx::NrLcg::step(world.rand);
    take_item_hits(world, hits);
    use_items(world, col, link, save, items, hits);
    if world.boss.door_down {
        // Link too stands inside the block: `DynaPoly` of the block pushes him as a wall of radius 20.
        let mut at = nf::w3(link.pos);
        if gohma::door_push(&mut at, 20).is_some() { link.pos[0] = at[0].0; link.pos[2] = at[2].0; }
    }
    if world.cs == 4 {
        // `Camera_FirstPerson`: the eye at his head, looking along the heading and pitch.
        let (cp, sp) = (nf::cos_q15(world.fp_pitch), nf::sin_q15(world.fp_pitch));
        let (sy, cy) = (nf::sin_q15(world.fp_yaw), nf::cos_q15(world.fp_yaw));
        let eye = [link.pos[0], link.pos[1] + (40 << 8), link.pos[2]];
        let dir = [(((sy * cp) >> 15) * 100) >> 7, (sp * 100) >> 7, (((cy * cp) >> 15) * 100) >> 7];
        cam.eye = eye;
        cam.eye_next = eye;
        cam.at = [eye[0] + dir[0], eye[1] + dir[1], eye[2] + dir[2]];
    }
    let player = nf::w3(link.pos);
    let boss = &mut world.boss;
    let dx = player[0] - boss.pos[0];
    let dz = player[2] - boss.pos[2];
    let distance = (dx * dx + dz * dz).sqrt();
    let ctx = Context {
        player,
        distance,
        player_yaw: yaw_of(dx, dz),
        player_pitch: crate::fixed::atan2s(distance.0 >> 4, (boss.pos[1] - player[1]).0 >> 4),
        frames,
        began_battle: save.event_check(EVENT_BEGAN_BATTLE).unwrap_or(false),
        cleared: flags.clear(1).unwrap_or(false),
        main_eye: nf::w3(world.main_eye),
        main_at: nf::w3(world.main_at),
        projected: projected(boss.pos, view.0, view.1),
        hit: core::mem::take(&mut world.hit),
        at_hit_any: core::mem::take(&mut world.at_hit),
        ..Context::default()
    };
    // SAFETY: the bank is written once at the room's construction and only read after; `boss` is another field of the world.
    let bank = unsafe { &*core::ptr::addr_of!(world.bank) };
    let Some(e) = boss.update(bank, &ctx, col) else { return out };
    world.brood.bursts = u8::from(e.burst) << 3;
    out.alive = !boss.killed;
    apply(world, &e, link, model, cam, save, flags);
    effects(world.boss.floor, &e);
    children_tick(world, e.spawn_child, col, link, model, items.melee);
    register_item_shapes(world, pool, hits, items.melee);
    heart_tick(world, e.spawn_heart, link);
    block_tick(world, col);
    if let Some(at) = e.spawn_warp { make_warp(world, at); }
    publish(world, &e);
    out
}
}

ovl! {
/// The effects of one tick of Gohma (`z_boss_goma.c`): the floor dust rings (`BossGoma_PlayEffectsAndSfx`: radius, 8 drift, scale 500,
/// step 10, lit), the ceiling and defeat debris (`EffectSsHahen_Spawn`, falling at 0.5, size 10 + 0..5) and the defeat's blue-white
/// flames (`func_8002836C`: rising at 1, scale 500, step 10, 10 ticks).
fn effects(floor: W, e: &Events) {
    for &(at, radius, amount) in e.dust.iter().flatten() {
        crate::death_fx::floor_ring([at[0].0, at[2].0], floor.0, i32::from(radius), amount, 8, 500, 10, true);
    }
    for at in e.hahen.iter().flatten() {
        let size = 10 + (crate::death_fx::spread(5) + 640 >> 8) as i16;
        crate::death_fx::fragment(at.map(|w| w.0), [0; 3], -128, size, 10);
    }
    for at in e.flames.iter().flatten() {
        crate::death_fx::dust(at.map(|w| w.0), [0; 3], [0, 256, 0], [255, 255, 255], [0, 100, 255], 0, 500, 10, 10);
    }
}
}

ovl! {
/// The requests of one tick of Gohma: sounds, Link, the cameras, the light.
fn apply(world: &mut World, e: &Events, link: &mut Player, model: Option<&Skm<'_>>, cam: &mut FollowCam, save: &mut SaveContext,
    flags: &mut ActiveSceneFlags) {
    for &id in &e.sounds[..usize::from(e.sound_count)] { crate::enemy_sfx(id); }
    // `SEQCMD_STOP_SEQUENCE` / `NA_BGM_BOSS` / `NA_BGM_BOSS_CLEAR` (BossGoma_SetupEncounterState4, _Encounter, _Defeated).
    if e.finishing_blow { crate::enemy_finish(); }
    if e.boss_music != 0 { crate::music::boss(e.boss_music); }
    // A cleared-room visit creates the warp during init, before the lair bank is installed. Its first
    // update needs the same clear set as BossGoma_Defeated, before DoorWarp1 requests the hole loop.
    if e.spawn_warp.is_some() || world.warp.as_ref().is_some_and(|w| w.frames == 0) { crate::music::lair_clear(); }
    // `TitleCard_InitBossName(play, &titleCtx, gGohmaTitleCardTex, 160, 180, 128, 40)` (BossGoma_Encounter, frame 40); this tick's
    // update ran before it, so the card takes its first step now, as Actor_UpdateAll's update after the actors does.
    if e.title_card { crate::place_name::boss_start(); }
    // Actor_RequestQuakeAndRumble(y, duration): Actor_RequestQuake's type-3 quake at speed 20000 on the main camera; y 4 lasts 12
    // frames (the stun), the others 15 (z_boss_goma.c).
    if let Some(y) = e.quake { cam.request_quake(20000, i16::from(y), if y == 4 { 12 } else { 15 }); let p = nf::w3(link.pos); let b = world.boss.pos; let (s, d) = if y >= 5 { (255, 150) } else { (180, 100) }; if let Some(strength) = gohma::rumble_at(nf::length([b[0] - p[0], b[1] - p[1], b[2] - p[2]]).0 >> 8, s) { crate::rumble::request(crate::rumble::Rumble { strength, duration: 20, decrease: d }); } } if e.rumble != 0 { crate::rumble::request(crate::rumble::Rumble { strength: e.rumble, duration: 20, decrease: 20 }); }
    if e.cam_start {
        // The main camera sleeps while the sub camera runs: it keeps the eye and at it had.
        world.main_eye = cam.eye;
        world.main_at = cam.at;
    }
    if e.player_cs != 0 {
        let before = world.cs;
        world.cs = match e.player_cs { 7 => 0, 2 => 2, _ => 1 };
        if world.cs == 1 { link.speed_xz = 0; }
        if world.cs == 2 && before != 2 { world.link_frame2 = 0; }
    }
    // `PLAYER_CSACTION_2`: the clip runs once and holds its last frame.
    if world.cs == 2 { world.link_frame2 = (world.link_frame2 + 3).min(90); }
    if let Some([x, z]) = e.player_pos {
        link.pos[0] = x.0;
        link.pos[2] = z.0;
    }
    if let Some(yaw) = e.player_yaw {
        link.yaw = yaw;
        link.shape_yaw = yaw;
    }
    if let Some((at, eye)) = e.cam {
        cam.eye = eye.map(|v| v.0);
        cam.eye_next = cam.eye;
        cam.at = at.map(|v| v.0);
    }
    if e.spawn_door {
        world.boss.door_down = true;
        // `Actor_SpawnAsChild(ACTOR_DOOR_SHUTTER, 164.72, -480, 397.68)`: the block starts 160 units above the floor.
        // `NA_SE_EV_SLIDE_DOOR_CLOSE` as it starts to fall (DoorShutter_Init, SHUTTER_GOHMA_BLOCK).
        if world.block.is_none() { world.block = Some((W::units(-480), S::ZERO)); crate::sfx::play_id(0x281C); }
    }
    if e.set_began_battle { let _ = save.set_event_check(EVENT_BEGAN_BATTLE, true); }
    if e.set_clear { let _ = flags.set_clear(1, true); }
    if let Some((setting, instant)) = e.light_override {
        // `lightSettingOverride`: the blend restarts from the light on screen; `lightBlendRateOverride` 255 jumps.
        world.light_from = if world.light_blend == 255 { world.light_to } else { world.light_from };
        world.light_to = setting;
        world.light_blend = if instant != 0 { 255 } else { 0 };
        world.light_dirty = true;
    }
    // The blend runs at the target setting's own rate (`ENV_LIGHT_SETTINGS_BLEND_RATE_U8`).
    if world.light_blend < 255 {
        let rate = Env::new(crate::scene_runtime::SceneId::DekuBoss.env()).map_or(1, |env| env.get(usize::from(world.light_to)).blend_rate.max(1));
        world.light_blend = world.light_blend.saturating_add(rate);
        world.light_dirty = true;
    }
    if world.boss.adj_ambient != [0; 3] || world.boss.adj_fog != [0; 3] || world.light_dirty {
        world.light_dirty = false;
        apply_light(world);
    }
}
}

ovl! {
fn publish(world: &World, e: &Events) {
    let b = &world.boss;
    receipt!(0, i32::from(!b.killed));
    receipt!(1, b.action as i32);
    receipt!(2, i32::from(b.health));
    for k in 0..3 { receipt!(3 + k, b.pos[k].trunc()); }
    receipt!(6, i32::from(b.anim.clip));
    receipt!(7, b.anim.frame.trunc());
    receipt!(9, i32::from(world.cs));
    receipt!(10, b.visual_state as i32);
    let mut bits = unsafe { OOT_GOHMA_STATE[11] };
    bits |= i32::from(e.cam.is_some()) | i32::from(e.title_card) << 1 | i32::from(e.boss_music != 0) << 2 | i32::from(e.spawn_door) << 3
        | i32::from(e.spawn_heart) << 4 | i32::from(e.spawn_warp.is_some()) << 5;
    receipt!(11, bits);
    receipt!(8, world.brood.larvae.iter().flatten().count() as i32);
    for k in 0..3 { receipt!(14 + k, i32::from(world.sph[0][k])); }
    receipt!(17, world.heart.map_or(0, |_| 1 + i32::from(world.heart_offer)));
    receipt!(18, world.warp.map_or(0, |w| 1 + i32::from(w.phase)));
    receipt!(19, i32::from(world.boss.door_down));
}
}

ovl! {
/// The skeleton's pose: every limb's world rotation and position from the joint table, as `SkelAnime_DrawLimb` composes them
/// (the root from the table's translation, the others from the limb table's joint position), under the actor's rotation.
/// Not `whole`: only the limbs `publish_pose` takes its points from, and theirs up to the root.
fn compute_pose(world: &mut World, bank: &Bank<'_>, whole: bool) {
    let boss = &world.boss;
    let j = &boss.anim.joints;
    let actor = rot_y16(boss.shape[1]).mul(&rot_x16(boss.shape[0])).mul(&rot_z16(boss.shape[2]));
    // `Matrix_Translate(0, -4000, 0)` of BossGoma_Draw, then the root limb's own translation.
    let root = Vec3I16::new(j[0], j[1].wrapping_sub(4000), j[2]);
    let angles = |limb: usize| -> (i16, i16, i16) {
        let (mut x, mut y, z) = (j[3 + limb * 3], j[4 + limb * 3], j[5 + limb * 3]);
        // `BossGoma_OverrideLimbDraw`: the lids and the iris turn with the eye state.
        match limb + 1 {
            32 => x = x.wrapping_add(boss.eye_lid_bottom),
            35 => x = x.wrapping_add(boss.eye_lid_top),
            38 => {
                x = x.wrapping_add(boss.eye_iris[0]);
                y = y.wrapping_add(boss.eye_iris[1]);
            }
            _ => {}
        }
        (x, y, z)
    };
    // `rot_math::mul`: `Mat3I16::mul`'s cells without its saturating adds (about 1.8 thousand cycles a product).
    world.rot[0] = crate::skeleton::rot_math::mul(&actor, &euler_zyx(angles(0)));
    let p = actor.transform(root);
    world.pos[0] = [p[0], p[1], p[2]];
    // The limbs borrow the GTE rotation until the pose is done.
    #[cfg(target_arch = "mips")]
    let saved = psx_gte::scene::read_rotation();
    let mut turn = crate::skeleton::Turn::new();
    let mut held = usize::MAX;
    let mut parent = [0xFFu8; bank::LIMBS];
    for l in 0..bank::LIMBS {
        let mut c = bank.limb(l).child;
        while (c as usize) < bank::LIMBS {
            parent[c as usize] = l as u8;
            c = bank.limb(c as usize).sibling;
        }
    }
    let mut wanted = [whole; bank::LIMBS];
    if !whole {
        for &limb in gohma::SPHERE_LIMBS.iter().chain(&[RIGHT_HAND, LEFT_HAND]) { wanted[usize::from(limb) - 1] = true; }
        for l in (1..bank::LIMBS).rev() {
            if wanted[l] && usize::from(parent[l]) < bank::LIMBS { wanted[usize::from(parent[l])] = true; }
        }
    }
    for l in 1..bank::LIMBS {
        let pl = parent[l] as usize;
        if pl >= bank::LIMBS || !wanted[l] { continue; }
        let row = bank.limb(l);
        if held != pl {
            turn.set(&world.rot[pl]);
            held = pl;
        }
        let off = turn.offset(row.joint);
        world.pos[l] = [world.pos[pl][0] + off[0], world.pos[pl][1] + off[1], world.pos[pl][2] + off[2]];
        world.rot[l] = turn.compose(angles(l));
    }
    #[cfg(target_arch = "mips")]
    psx_gte::scene::load_rotation(&saved);
    publish_pose(world);
}
}

ovl! {
/// `shape.yOffset` (4000 model units, `ActorShape_Init` of Boss_Goma) at the actor scale: the body is drawn this far above `world.pos`.
fn lift(boss: &State) -> W { W((4000 * boss.scale * 4) / 15625) }
}

ovl! {
/// A point of limb `limb` (the 1-based number of the original's enums), `local` in its model space, in world Q8 units.
fn limb_point(world: &World, limb: usize, local: [i32; 3]) -> [W; 3] {
    let l = limb - 1;
    let o = world.rot[l].transform(Vec3I16::new(local[0] as i16, local[1] as i16, local[2] as i16));
    core::array::from_fn(|k| world.boss.pos[k] + if k == 1 { lift(&world.boss) } else { W::ZERO } + W(((world.pos[l][k] + o[k]) * world.boss.scale * 4) / 15625))
}
}

/// The claws' limbs (1-based), whose places `BossGoma_PostLimbDraw` keeps; its focus and tail ends are limbs of the spheres.
const RIGHT_HAND: u8 = 21;
const LEFT_HAND: u8 = 73;

ovl! {
/// What `BossGoma_PostLimbDraw` leaves after a draw: the tail ends, the claws and the focus, the limbs' positions for the falling
/// pieces, and the collider spheres (`Collider_UpdateSpheres`).
fn publish_pose(world: &mut World) {
    let focus = limb_point(world, 5, [0, 300, 2650]);
    let last_tail = limb_point(world, 11, [0; 3]);
    let first_tail = limb_point(world, 14, [0; 3]);
    let right_hand = limb_point(world, usize::from(RIGHT_HAND), [0; 3]);
    let left_hand = limb_point(world, usize::from(LEFT_HAND), [0; 3]);
    for (i, &limb) in gohma::SPHERE_LIMBS.iter().enumerate() {
        let c = limb_point(world, usize::from(limb), if i == 0 { [0, 0, 1200] } else { [0; 3] });
        world.sph[i] = c.map(|v| v.trunc() as i16);
    }
    let boss = &mut world.boss;
    boss.focus = focus;
    boss.last_tail = last_tail;
    boss.first_tail = first_tail;
    boss.right_hand = right_hand;
    boss.left_hand = left_hand;
}
}

ovl! {
/// `CollisionCheck_ATQuadVsACJntSph` against the eye (element 0), the only element whose hit Gohma reads: a Kokiri blade does one
/// point of damage (`CollisionCheck_GetSwordDamage`). Returns whether a blade struck.
fn sword(world: &mut World, pool: &ActorSystem, quads: &[Option<Quad>; 2]) -> bool {
    let damage = crate::sword::sword_damage(pool.blade_flags());
    let struck = goma::brood_sword(&mut world.brood, quads, damage);
    if !pool.native_enemy_active(world.owner) || world.boss.killed { return struck; }
    let radius = gohma::SPHERE_RADIUS[0];
    for quad in quads.iter().flatten() {
        unsafe { OOT_GOHMA_STATE[12] += 1; }
        if let Some(at) = sphere_quad(quad, world.sph[0], radius) {
            // Her flesh is ELEM_MATERIAL_UNK2: the mark without the blade's sound, which the lair's set does not carry.
            crate::sword_collision::note_contact(nf::Sq::ZERO, &at);
            world.hit = gohma::Hit::Sword(damage);
            unsafe { OOT_GOHMA_STATE[13] += 1; }
            return true;
        }
    }
    struck
}
}

ovl! {
/// The player-side result of the collider pass: Link is pushed out of every OC sphere, and a touch of an AT sphere either bounces
/// off his shield or hurts him by 8 (the `0x08` of every element).
fn contacts(world: &mut World, pool: &ActorSystem, frame: Frame, player: &mut Player, guard: &mut Guard, hurt: &mut Hurt) {
    goma::larva_contacts(&mut world.brood, frame, player, guard, hurt);
    if !pool.native_enemy_active(world.owner) || world.boss.killed { return; }
    let at = world.boss.at;
    for i in 0..gohma::SPHERE_LIMBS.len() {
        let (center, radius) = (world.sph[i], gohma::SPHERE_RADIUS[i]);
        if let Some(body) = frame.body {
            if body.oc && !body.immovable {
                if let Some((overlap, distance)) = sphere_body_overlap(&body, center, radius) {
                    let dx = W::units(body.bottom[0] - i32::from(center[0]));
                    let dz = W::units(body.bottom[2] - i32::from(center[2]));
                    let mut push = [0i32; 2];
                    if distance >= W(2) {
                        push[0] = crate::wdiv::mul_div(dx.0, overlap.0, distance.0);
                        push[1] = crate::wdiv::mul_div(dz.0, overlap.0, distance.0);
                    } else if overlap != W::ZERO {
                        push[0] = -overlap.0;
                    } else {
                        push[0] = -256;
                    }
                    player.queue_oc_displacement(push);
                }
            }
        }
        if !at { continue; }
        if let Some(shield) = frame.shield {
            if let Some(point) = sphere_quad(&shield.vertices, center, radius) {
                guard.record_hit(ShieldHit::Bounce { shield_matrix_yaw: shield.matrix_yaw, point });
                world.at_hit = true;
                continue;
            }
        }
        if frame.body_ac_enabled {
            if let Some(body) = frame.body {
                if sphere_body_overlap(&body, center, radius).is_some() {
                    hurt.record_hit(world.boss.pos.map(W::trunc), 8);
                    world.at_hit = true;
                }
            }
        }
    }
}
}

ovl! {
/// A rotation matrix with its columns scaled (`Matrix_Scale(x, y, z, MTXMODE_APPLY)` after the limb's transform).
fn scaled(m: &Mat3I16, sx: i32, sy: i32, sz: i32) -> Mat3I16 {
    let mut out = *m;
    for row in out.m.iter_mut() {
        row[0] = ((i32::from(row[0]) * sx) >> 12).clamp(-32768, 32767) as i16;
        row[1] = ((i32::from(row[1]) * sy) >> 12).clamp(-32768, 32767) as i16;
        row[2] = ((i32::from(row[2]) * sz) >> 12).clamp(-32768, 32767) as i16;
    }
    out
}
}

ovl! {
/// `BossGoma_Draw`: the pose, then every part of the bank through the shared skeleton renderer.
fn draw(world: &mut World, pose: &mut Pose, camera: &Mat3I16, camera_t: [i32; 3]) {
    if world.boss.killed { return; }
    {
        // `ActorShadow_DrawCircle` (`BossGoma_Init`: shadowScale 150 at the actor scale; 0 from `BossGoma_SetupDefeated`).
        let b = &world.boss;
        let floor = (b.floor > W::units(-32000)).then(|| b.floor.trunc());
        crate::room::fx::queue_circle_shadow_floor(b.pos.map(W::trunc), floor, i32::from(b.shadow_scale) * b.scale / 10_000, 255);
    }
    // SAFETY: the bank is read-only after construction.
    let bank = unsafe { &*core::ptr::addr_of!(world.bank) };
    compute_pose(world, bank, true);
    let posed = &*world;
    let boss = &posed.boss;
    let mut origin = boss.pos.map(W::trunc);
    origin[1] += lift(boss).trunc();
    // In lowest terms: 10000 / 10000 overflowed the folded limb cells of a close-up (see `skel_ratio`).
    let (n, d) = crate::skel_ratio::lowest(boss.scale, 10_000);
    crate::room::set_skel_scale_ratio(n, d);
    crate::room::set_skel_no_cull(boss.no_backface_culling);
    // Her armour is large overlapping plates, which the three-vertex average interleaves: every triangle of a plate sorts by the
    // mean depth of its limb's mesh, which keeps the plates whole and puts a far leg behind the body and a near one in front
    // (`SkelAnime_DrawOpa` draws rigid limbs that the N64's z-buffer sorts).
    crate::room::set_skel_depth_key(crate::room::SKEL_KEY_LIMB_CENTRE);
    for (index, part) in bank.parts.iter().enumerate() {
        let Some(part) = part else { continue };
        let mut hidden = 0u32;
        pose.num_limbs = part.limbs;
        for k in 0..usize::from(part.limbs) {
            let limb = usize::from(part.map[k]);
            let mut rot = posed.rot[limb];
            match limb + 1 {
                // The tail limbs inflate, the iris scales across the eye.
                11..=14 => {
                    let s = boss.tail_scale[limb + 1 - 11].0;
                    rot = scaled(&rot, s, s, s);
                }
                39 => rot = scaled(&rot, boss.iris_scale[0].0, boss.iris_scale[1].0, 4096),
                _ => {}
            }
            pose.rot[k] = rot;
            pose.pos[k] = posed.pos[limb];
            if boss.dead_limbs[limb] >= 2 { hidden |= 1 << k; }
            // `BossGoma_OverrideLimbDraw`: a shut eyelid hides the eye and its iris.
            if matches!(limb + 1, 5 | 39) && boss.eye_state == 0 && boss.eye_lid_bottom < -0xA8C { hidden |= 1 << k; }
        }
        pose.root_scale = 4096;
        // The env colour the actor sets before each limb: the shell takes `mainEnvColor`, the eye `eyeEnvColor` (a random one while it
        // blinks under a hit), the iris white or grey. The cook left those faces untinted: PS1 modulation is texel * colour / 128.
        let half = |c: [S; 3]| ((c[0].trunc() >> 1) as u8, (c[1].trunc() >> 1) as u8, (c[2].trunc() >> 1) as u8);
        let tint = match part.class {
            bank::CLASS_ENV => half(boss.main_env),
            bank::CLASS_EYE if boss.invincibility != 0 => ((world.rand >> 17) as u8 >> 1, (world.rand >> 9) as u8 >> 1, (world.rand >> 1) as u8 >> 1),
            bank::CLASS_EYE => half(boss.eye_env),
            bank::CLASS_IRIS if boss.visual_state == 2 => (25, 25, 25),
            _ => (128, 128, 128),
        };
        crate::room::set_skel_tint(tint);
        crate::room::render_skeleton_hidden(&part.skm, pose, crate::vram::gohma_slots(index), camera, camera_t, origin, hidden);
    }
    crate::room::set_skel_tint((128, 128, 128));
    crate::room::set_skel_scale_ratio(1, 1);
    crate::room::set_skel_no_cull(false);
    crate::room::set_skel_depth_key(crate::room::SKEL_KEY_AVERAGE);
}
}

