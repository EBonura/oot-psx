//! The Deku Tree's placed Deku scrubs (En_Hintnuts 0x0192) and their nuts: identity in the shared actor pool, the services around the
//! callback of `hintnuts.rs` (Link's place, the collision results, the room's clear flag, the talk offer) and the draw. The code is
//! the Door owner's (one root, `tree_door::Op::Scrub`), called under its lease; the world lives in the tail of the Deku Tree bundle's
//! room slot (`bind_memory`), not on the stack, and no root keeps a code or data reference after it returns.
use psx_gte::math::Mat3I16;
use crate::{
    actors::{ActorSystem, Oact},
    collision::Col,
    dyna_owners::ActorOwner,
    item_hits::{AcShape, ItemHits, DMG_DEFAULT},
    hintnuts::{self as hn, Act, Context, Counter, Nut, NutContact, Scrub, Strike, CAT_ENEMY, LIMB_FLOWER, LIMB_NUT, MAX_NUTS, MAX_SCRUBS},
    nf::{self, W},
    player::{Player, TalkOffer},
    player_hit::Hurt,
    save::ActiveSceneFlags,
    shield_collision::{Frame, Hit},
    shield_guard::Guard,
    skeleton::{self, Pose, Skm},
    followcam::FollowCam,
    gameplay_objects::Models,
    message::{Dialogue, Terminal},
};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

/// What the scrubs read from the scene they stand in (the original reads `play->sceneId`): the text prefix of
/// `Actor_SetTextWithPrefix` and the text of the scrub that dies once its puzzle room is clear. A new area adds its scene here and
/// its texts to its `HTX1` bank; nothing else of the actor is area specific.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scene { DekuTree }
impl Scene {
    pub const fn text_prefix(self) -> u16 { match self { Scene::DekuTree => 0x1000 } }
    pub const fn kill_text(self) -> u16 { match self { Scene::DekuTree => 0x109B } }
}

#[derive(Clone, Copy)]
struct Placed {
    s: Scrub,
    owner: ActorOwner,
    /// Actor_UpdateAll caches distances before the actor moves.
    cached_world: [i32; 3],
    /// Link's body overlapped the scrub's cylinder on the last collision pass.
    oc_hit: bool,
}

/// The flower child (`EnHintnuts` params 0xA): it stays where the scrub lives after the scrub is gone. Its category is `ACTORCAT_ENEMY`
/// until the scrub leaves, then `ACTORCAT_PROP`.
#[derive(Clone, Copy)]
struct Flower {
    pos: [W; 3],
    yaw: i16,
    category: u8,
}

pub struct World {
    placed: [Option<Placed>; MAX_SCRUBS],
    cached_player_q8: [i32; 3],
    flowers: [Option<Flower>; MAX_SCRUBS],
    nuts: [Nut; MAX_NUTS],
    /// `sPuzzleCounter`.
    counter: Counter,
    room: u8,
}

impl World {
    /// Init packs successful spawns from slot zero. A flower becomes a prop
    /// when its scrub leaves and survives until destroy clears the entire set,
    /// including flying nuts. No first flower means no skeleton work at all.
    #[inline(always)]
    fn empty(&self) -> bool {
        self.flowers[0].is_none()
    }
}

/// The room slot is sector-aligned for CD reads. Its separate scrub world
/// is never read from disc, so it needs only the initialized words it owns.
pub const WORLD_WORDS: usize = 247;
const _: () = assert!(core::mem::size_of::<World>().div_ceil(4) == WORLD_WORDS);
const _: () = assert!(core::mem::align_of::<World>() <= core::mem::align_of::<u32>());

// The world's memory: set by the bundle that reserves it (`scene_bundle::load`), cleared when the scene ends.
static mut MEMORY: *mut World = core::ptr::null_mut();

/// Receipt words the journeys read. 0: scrubs alive; 1: action of the first (-1 none); 2: its category; 3, 4: its x and z; 5: nuts in the
/// air; 6: nuts the shield threw back; 7: nuts that hurt Link. With `scrubtest`: 8: `sPuzzleCounter`; 9, 10: the action of the scrub with params 1, 2; 11:
/// the category of the one with params 3 (-1 gone).
#[no_mangle]
pub static mut OOT_SCRUB_STATE: [i32; RECEIPT_WORDS] = [0; RECEIPT_WORDS];
#[cfg(feature = "scrubtest")]
const RECEIPT_WORDS: usize = 12;
#[cfg(not(feature = "scrubtest"))]
const RECEIPT_WORDS: usize = 8;
macro_rules! receipt {
    ($i:expr, $v:expr) => { unsafe { OOT_SCRUB_STATE[$i] = $v; } };
}
macro_rules! receipt_add {
    ($i:expr, $v:expr) => { unsafe { OOT_SCRUB_STATE[$i] = OOT_SCRUB_STATE[$i].wrapping_add($v); } };
}

/// Give the world its memory (`memory` is the word slice the Deku Tree bundle reserved), or take it away (`None`).
pub fn bind_memory(memory: Option<&'static mut [u32]>) {
    // SAFETY: single-threaded; the slice is the bundle's and outlives every use (the scene's Destroy runs before it is released).
    unsafe { MEMORY = memory.map_or(core::ptr::null_mut(), |m| m.as_mut_ptr().cast()); }
}

/// What the ops return besides the doors' own result.
#[derive(Clone, Copy, Default)]
pub struct Out {
    /// A scrub closes the textbox (it left).
    pub close_text: bool,
    /// An En_Item00 recovery heart where a scrub gave up its hint.
    pub heart: Option<[i32; 3]>,
    /// The text Link's talk with a scrub opens (a slice of the kit's `HTX1` bank).
    pub text: Option<&'static [u8]>,
}
impl Out {
    pub const NONE: Out = Out { close_text: false, heart: None, text: None };
}

pub enum ScrubOp<'a, 'b> {
    /// `EnHintnuts_Init` of every scrub of the room's placements.
    Init { pool: &'a mut ActorSystem, placements: &'a Oact<'b>, objects: &'a Models, room: u8, scene: Scene, flags: &'a ActiveSceneFlags, seed: u32 },
    /// One tick: the scrubs' and the nuts' updates, then the collision pass against Link.
    Step {
        /// PLAYER_STATE1_29 from the sliding-door walk or barred-door cutscene.
        door_locked: bool,
        focus: &'a Option<ActorOwner>,
        pool: &'a mut ActorSystem, objects: &'a Models, col: Option<&'a Col<'b>>, flags: &'a mut ActiveSceneFlags,
        link: &'a mut Player, frame: Frame, guard: &'a mut Guard, hurt: &'a mut Hurt,
        /// The talk Link accepted: from this tick, also while its text waits for his hands (`Player_StartTalking` marks the actor
        /// before `Player_SetupWaitForPutAway`; a scrub told only with the text could burrow first and never close it). Then the open textbox and the camera.
        talk: Option<(u16, u16)>, message: Option<&'a Dialogue<'b>>, cam: &'a FollowCam,
        /// Test hooks (`scrubtest` builds; zero otherwise): bit 0 stands Link 250 units from the first scrub looking at it, bit 1 beside it.
        test: u8,
        /// The item hit table: a seed's hit of its last pass makes a scrub burrow, and the AC cylinders go into its next pass.
        hits: &'a mut ItemHits,
    },
    Draw { pool: &'a ActorSystem, objects: &'a Models, pose: &'a mut Pose, camera: &'a Mat3I16, camera_t: [i32; 3], plane: u16, cam_yaw: i16 },
    Destroy { pool: &'a mut ActorSystem },
}

ovl! {
fn world() -> Option<&'static mut World> {
    // SAFETY: see `bind_memory`; one root runs at a time.
    unsafe { MEMORY.as_mut() }
}
}

/// The Forest sword pass reads only this room's live collision state.
/// No Door code or reference escapes the lease.
#[inline(always)]
pub(crate) fn strike(quad: &crate::sword_collision::Quad, bound: nf::Sq) -> bool {
    // SAFETY: The caller requires the active Tree scrub bundle after room
    // Init. Actor calls are sequential and no Door loan spans this pass.
    let Some(world) = (unsafe { MEMORY.as_mut() }) else { return false };
    hn::strike(quad, bound, world.placed.iter_mut().flatten().map(|p| &mut p.s), &mut world.nuts)
}

/// Player reads only the live scrub's numeric state between Door calls.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
#[optimize(size)]
pub(crate) fn snapshot(key: ActorOwner) -> Option<crate::attention::Snapshot> {
    // SAFETY: Sources validated a live En_Hintnuts in the current room before
    // this call. Its bundle is bound and no mutable Door loan spans this phase.
    let world = unsafe { MEMORY.as_ref()? };
    let p = world.placed.iter().flatten().find(|p| p.owner == key)?;
    Some(p.s.snapshot(key, p.cached_world, world.cached_player_q8))
}

ovl! {
pub fn run(op: ScrubOp<'_, '_>) -> Out {
    match op {
        ScrubOp::Init { pool, placements, objects, room, scene, flags, seed } =>
            init(pool, placements, objects.scrub_bytes.unwrap_or(&[]), room, scene, flags, seed),
        ScrubOp::Step { focus, pool, objects, col, flags, link, frame, guard, hurt, talk, message, cam, test, hits, door_locked } =>
            step(focus, pool, objects, col, flags, link, frame, guard, hurt, talk, message, cam, test, hits, door_locked),
        ScrubOp::Draw { pool, objects, pose, camera, camera_t, plane, cam_yaw } => {
            draw(pool, objects.scrub_bytes.unwrap_or(&[]), pose, camera, camera_t, plane, cam_yaw);
            Out::default()
        }
        ScrubOp::Destroy { pool } => {
            destroy(pool);
            Out::default()
        }
    }
}
}

ovl! {
fn init(pool: &mut ActorSystem, placements: &Oact<'_>, model: &[u8], room: u8, scene: Scene, flags: &ActiveSceneFlags, seed: u32) -> Out {
    destroy(pool);
    let Some(world) = world() else { return Out::default() };
    let Some(skm) = Skm::new(model) else { return Out::default() };
    world.placed = [None; MAX_SCRUBS];
    world.flowers = [None; MAX_SCRUBS];
    world.nuts = [Nut::empty(); MAX_NUTS];
    // `sPuzzleCounter = 0` in every `EnHintnuts_Init`.
    world.counter = 0;
    world.room = room;
    // Actor_Spawn rejects ACTORCAT_ENEMY in permanently cleared rooms.
    // Reset the outgoing room first, including its flowers and flying nuts.
    if flags.clear(room) == Ok(true) { return Out::default(); }
    let puzzle_clear = flags.clear(9) == Ok(true);
    let mut count = 0;
    for &entry in placements.entries().iter().filter(|e| e.id == hn::ACTOR_ID) {
        if count == MAX_SCRUBS { break; }
        let Some(owner) = pool.bind_native_enemy(entry, room) else { continue };
        match Scrub::new(owner.slot, &entry, &skm, scene.text_prefix(), scene.kill_text(), puzzle_clear, seed.wrapping_add(count as u32 * 7919)) {
            Some(s) => {
                world.flowers[count] = Some(Flower { pos: s.home, yaw: s.flower_yaw, category: CAT_ENEMY });
                world.placed[count] = Some(Placed { s, owner, cached_world: nf::raw3(s.pos), oc_hit: false });
                count += 1;
            }
            None => {
                // `Actor_Kill` from Init: the room 4 hint once room 9 is clear.
                let _ = pool.kill_native_enemy(owner);
                let _ = pool.release_native_enemy_after_destroy(owner);
            }
        }
    }
    receipt!(0, count as i32);
    Out::default()
}
}

ovl! {
fn destroy(pool: &mut ActorSystem) {
    if let Some(world) = world() {
        for placed in world.placed.iter_mut().filter_map(Option::take) {
            let _ = pool.kill_native_enemy(placed.owner);
            let _ = pool.release_native_enemy_after_destroy(placed.owner);
        }
        world.flowers = [None; MAX_SCRUBS];
        world.nuts = [Nut::empty(); MAX_NUTS];
    }
    receipt!(0, 0);
    receipt!(1, -1);
}
}

ovl! {
/// `Frame::heavy_oc` for a MASS_HEAVY cylinder, linked into this owner (the shared one is resident code): the push Link takes.
fn heavy_push(frame: &Frame, pos: [i32; 3], radius: W, height: W) -> Option<[i32; 2]> {
    let body = frame.body?;
    if !body.oc || body.immovable || radius <= W::ZERO || height <= W::ZERO || W::units(pos[1]) + height < W::units(body.bottom[1])
        || body.bottom[1] + i32::from(body.height) < pos[1] { return None; }
    let (dx, dz) = (body.bottom[0] - pos[0], body.bottom[2] - pos[2]);
    let distance = (W::units(dx) * W::units(dx) + W::units(dz) * W::units(dz)).sqrt();
    let overlap = W::units(i32::from(body.radius)) + radius - distance;
    if overlap < W::ZERO { return None; }
    if distance >= W(2) {
        Some([crate::wdiv::mul_div(dx << 8, overlap.0, distance.0), crate::wdiv::mul_div(dz << 8, overlap.0, distance.0)])
    } else if overlap != W::ZERO {
        Some([-overlap.0, 0])
    } else {
        Some([-256, 0])
    }
}
}

ovl! {
/// `Frame::nutsball` (`enemy_cylinder` of 13 by 13), linked into this owner: the shield bounce, the body hit or the body touch.
fn nut_contact(frame: &Frame, pos: [i32; 3], reflected: bool) -> Option<Hit> {
    let (radius, height) = (W::units(13), W::units(13));
    if !reflected {
        if let Some(shield) = frame.shield {
            if let Some(point) = crate::sword_collision::cylinder_quad_hit(&shield.vertices, pos, radius, height) {
                return Some(Hit::Bounce { shield_matrix_yaw: shield.matrix_yaw, point });
            }
        }
    }
    let body = frame.body?;
    if !body.oc && !frame.body_ac_enabled { return None; }
    // Both collider centers already hold whole world units. Reject distant
    // pairs before squaring, including opposite ends of the Vec3s range.
    let dx = pos[0] - body.bottom[0];
    let dz = pos[2] - body.bottom[2];
    let reach = i32::from(body.radius) + 13;
    if dx.abs() <= reach && dz.abs() <= reach && dx * dx + dz * dz <= reach * reach
        && pos[1] + 13 >= body.bottom[1] && body.bottom[1] + i32::from(body.height) >= pos[1] {
        return Some(if !reflected && frame.body_ac_enabled { Hit::BodyHit } else { Hit::BodyOcOnly });
    }
    None
}
}

ovl! {
/// The room's temporary clear flag: set when the last ENEMY of the room leaves the list (`Actor_RemoveFromCategory`).
fn clear_check(world: &World, pool: &ActorSystem, flags: &mut ActiveSceneFlags) {
    let flowers = world.flowers.iter().flatten().any(|f| f.category == CAT_ENEMY);
    if !flowers && pool.category_empty(CAT_ENEMY) {
        let _ = flags.set_temp_clear(world.room, true);
    }
}
}

ovl! {
fn step(focus: &Option<ActorOwner>, pool: &mut ActorSystem, objects: &Models, col: Option<&Col<'_>>, flags: &mut ActiveSceneFlags, link: &mut Player,
    frame: Frame, guard: &mut Guard, hurt: &mut Hurt, talk: Option<(u16, u16)>, message: Option<&Dialogue<'_>>, cam: &FollowCam, test: u8,
    hits: &mut ItemHits, door_locked: bool) -> Out {
    let mut out = Out::default();
    let Some(world) = world() else { return out };
    #[cfg(feature = "scrubtest")]
    test_hooks(world, link, test);
    #[cfg(not(feature = "scrubtest"))]
    let _ = test;
    let (Some(model), Some(texts)) = (objects.scrub_bytes, objects.scrub_text) else { return out };
    if world.empty() {
        world.cached_player_q8 = link.pos;
        publish(world);
        return out;
    }
    let talk = talk.map(|t| t.0);
    let message_event = message.map_or(false, |d| d.message.terminal == Terminal::Event && d.revealed() == d.message.total_chars());
    // EnNutsball_Update checks the lock independently. Nut::update keeps
    // the original one-shot WaitForObject exception even while frozen.
    let frozen = door_locked || link.is_talking() || hurt.player_dead_flag();
    let (cam_yaw, cam_eye) = (cam.input_dir_yaw, cam.eye);
    let Some(skm) = Skm::new(model) else { return out };
    world.cached_player_q8 = link.pos;
    let player = nf::w3(link.pos);
    let eye = nf::w3(cam_eye);
    let mut changed = false;
    for index in 0..MAX_SCRUBS {
        let Some(mut p) = world.placed[index] else { continue };
        if p.s.paused_by_door(door_locked) { continue; }
        if !pool.native_enemy_active(p.owner) && !p.s.always_update { continue; }
        // The pool says the slot is live; a scrub that moved out of the culling volume but must keep updating stays in.
        let behind = {
            let (dx, dz) = (p.s.pos[0] - eye[0], p.s.pos[2] - eye[2]);
            dx.mul_q15(nf::sin_q15(cam_yaw)) + dz.mul_q15(nf::cos_q15(cam_yaw)) < W::ZERO
        };
        p.cached_world = nf::raw3(p.s.pos);
        let ctx = Context {
            player, strike: Strike::None, oc_hit: p.oc_hit, locked_on: *focus == Some(p.owner), talk_accepted: talk == Some(u16::from(p.s.slot)),
            message_event, behind_camera: behind, cam_yaw,
            // Actor_UpdateBgCheckInfo sets WATER at or below the surface after resolving movement.
            // Only Run consumes that flag. Query its last position before the next motion.
            in_water: p.s.act == Act::Run && col.and_then(|c|
                c.water_surface(p.s.pos[0].trunc(), p.s.pos[2].trunc(), world.room)
            ).is_some_and(|(y, _)| p.s.pos[1] <= W::units(y)),
        };
        if talk == Some(u16::from(p.s.slot)) {
            out.text = text_range(texts, p.s.text);
        }
        // `EnHintnuts_ColCheck`: whatever hit the cylinder that is not an En_Nutsball (here a seed) makes it burrow.
        if hits.take(p.owner).is_some() && p.s.pending == Strike::None { p.s.pending = Strike::Other; }
        let mut flower_category = world.flowers[index].map_or(hn::CAT_PROP, |f| f.category);
        let Some(ev) = p.s.update(&skm, &ctx, &mut world.counter, &mut flower_category, col) else {
            world.placed[index] = None;
            continue;
        };
        if let Some(flower) = world.flowers[index].as_mut() { flower.category = flower_category; }
        for &id in &ev.sounds[..usize::from(ev.sound_count)] { crate::sfx::play_id(id); }
        if let Some((at, yaw)) = ev.nut {
            if let Some(nut) = world.nuts.iter_mut().find(|n| !n.alive) { *nut = Nut::spawn(at, yaw); }
        }
        if ev.heart.is_some() { out.heart = ev.heart; }
        if ev.close_text { out.close_text = true; }
        if let Some((text, distance)) = ev.offer {
            link.offer_talk_exchange(TalkOffer { actor: u16::from(p.s.slot), text_id: text, xz_dist: distance.trunc(), npc: false, auto: p.s.auto_talk }, ctx.locked_on);
        }
        if ev.set_clear { let _ = flags.set_clear(world.room, true); }
        if let Some(category) = ev.category { let _ = pool.change_native_enemy_category(p.owner, category); changed = true; }
        if ev.flower_category.is_some() { changed = true; }
        if ev.kill {
            let _ = pool.kill_native_enemy(p.owner);
            let _ = pool.release_native_enemy_after_destroy(p.owner);
            changed = true;
            world.placed[index] = None;
            continue;
        }
        if let Some((radius, height)) = p.s.ac_cylinder() {
            let centre = p.s.pos.map(|v| v.trunc() as i16);
            let _ = hits.register(AcShape { owner: p.owner, element: 0, centre, radius: radius as i16, height: height as i16, accepts: DMG_DEFAULT });
        }
        world.placed[index] = Some(p);
    }
    // Only nuts updated this tick register collisions for the next tick.
    for (slot, nut) in world.nuts.iter_mut().enumerate() {
        match nut.tick_items(col, frozen, hits, world.room, slot as u8) {
            hn::NutStep::Inactive => continue,
            hn::NutStep::Impact => { crate::sfx::play_id(hn::sfx::ROCK); continue; }
            hn::NutStep::Register => {}
        }
        let pos = nut.pos.map(W::trunc);
        match nut_contact(&frame, pos, nut.reflected) {
            Some(Hit::Bounce { shield_matrix_yaw, point }) => {
                guard.record_hit(Hit::Bounce { shield_matrix_yaw, point });
                nut.contact = NutContact::Bounce(shield_matrix_yaw);
                receipt_add!(6, 1);
            }
            Some(Hit::BodyHit) => {
                // sCylinderInit: damage 8.
                hurt.record_hit(pos, 8);
                nut.contact = NutContact::Hit;
                receipt_add!(7, 1);
            }
            Some(Hit::BodyOcOnly) => nut.contact = NutContact::Hit,
            None => {}
        }
        for p in world.placed.iter_mut().flatten() {
            if let Some((radius, height)) = p.s.ac_cylinder() {
                if nut.reflected && hn::cylinders_overlap(nut.pos, 13, 13, p.s.pos, radius, height) {
                    p.s.pending = Strike::Nut;
                    nut.contact = NutContact::Hit;
                }
            }
        }
    }
    // Link's body against the scrubs' cylinders: the push (the scrub is heavy) and the OC flag of the next update.
    for p in world.placed.iter_mut().flatten() {
        if p.s.paused_by_door(door_locked) { continue; }
        p.oc_hit = false;
        if let Some((radius, height)) = p.s.oc_cylinder() {
            if let Some(push) = heavy_push(&frame, p.s.pos.map(W::trunc), W::units(radius), W::units(height)) {
                link.queue_oc_displacement(push);
                p.oc_hit = true;
            }
        }
    }
    if changed { clear_check(world, pool, flags); }
    publish(world);
    out
}
}

#[cfg(feature = "scrubtest")]
ovl! {
/// The journeys' hooks: Link is set down in reach of the first scrub, facing it.
fn test_hooks(world: &mut World, link: &mut Player, test: u8) {
    // D-pad up, right, down (bits 2 to 4): a nut the shield threw back strikes the scrub with params 1, 2, 3 (room 9's puzzle in the order the
    // journey chooses; the geometry of a reflected nut is room 1's journey).
    for order in 1..=3u8 {
        if test & (2 << order) == 0 { continue; }
        let Some(target) = world.placed.iter().flatten().find(|p| p.s.params == order && p.s.ac_cylinder().is_some()).map(|p| p.s.pos) else { continue };
        if let Some(nut) = world.nuts.iter_mut().find(|n| !n.alive) {
            *nut = Nut::spawn(target, 0);
            nut.reflected = true;
        }
    }
    let Some(p) = world.placed.iter().flatten().last() else { return };
    if test & 3 == 0 { return; }
    let (x, y, z) = (p.s.pos[0].trunc(), p.s.pos[1].trunc(), p.s.pos[2].trunc());
    let at = match test & 3 {
        1 => [x + 110, y, z - 225],
        2 | 3 => [x + 20, y, z - 20],
        _ => return,
    };
    link.set_pos_units(at);
    let yaw = hn::yaw_of(p.s.pos[0] - W::units(at[0]), p.s.pos[2] - W::units(at[2]));
    link.yaw = yaw;
    link.shape_yaw = yaw;
    link.speed_xz = 0;
}
}

ovl! {
/// Text `id` of an `HTX1` bank: "HTX1", the count, then per text its id (u16), two zero bytes and its length (u32), the blobs following
/// in that order each padded to 4.
fn text_range(bank: &'static [u8], id: u16) -> Option<&'static [u8]> {
    if bank.len() < 8 || &bank[..4] != b"HTX1" { return None; }
    crate::text_pack::htx(bank, id)
}
}

ovl! {
fn publish(world: &World) {
    let mut alive = 0;
    for (index, p) in world.placed.iter().enumerate() {
        if let Some(p) = p {
            alive += 1;
            if index == 0 || alive == 1 {
                receipt!(1, p.s.act as i32);
                receipt!(2, i32::from(p.s.category));
                receipt!(3, p.s.pos[0].trunc());
                receipt!(4, p.s.pos[2].trunc());
            }
        }
    }
    if alive == 0 { receipt!(1, -1); }
    receipt!(0, alive);
    receipt!(5, world.nuts.iter().filter(|n| n.alive).count() as i32);
    #[cfg(feature = "scrubtest")]
    {
        receipt!(8, i32::from(world.counter));
        for order in 1..=3 {
            receipt!(8 + order, world.placed.iter().flatten().find(|p| usize::from(p.s.params) == order)
                .map_or(-1, |p| if order == 3 { i32::from(p.s.category) } else { p.s.act as i32 }));
        }
    }
}
}

ovl! {
/// EnHintnuts and its separate flower use the same culling parameters.
fn visible(pos: [W; 3], cam_r: &Mat3I16, cam_t: [i32; 3], plane: u16) -> bool {
    nf::in_culling_volume(nf::view_of(pos, cam_r.m, cam_t), plane, W::units(1000), W::units(350), W::units(700))
}
}

ovl! {
/// `EnHintnuts_Draw`: the flower where the scrub lives, the scrub's skeleton, and `EnNutsball_Draw`: the nut, turned to the camera.
#[optimize(size)]
fn draw(pool: &ActorSystem, model: &[u8], pose: &mut Pose, cam_r: &Mat3I16, cam_t: [i32; 3], plane: u16, cam_yaw: i16) {
    let Some(world) = world() else { return };
    if world.empty() {
        pose.root_scale = 4096;
        return;
    }
    let Some(skm) = Skm::new(model) else { return };
    let slots = crate::vram::scrub_slots();
    pose.root_scale = 4096;
    let all = (1u32 << skm.num_limbs) - 1;
    // The flower and the nut do not animate: a table with every joint zero.
    let rest = [0i16; 36];
    for flower in world.flowers.iter().flatten() {
        if !visible(flower.pos, cam_r, cam_t, plane) { continue; }
        if pose.compute_joint_table(&skm, &rest, &skeleton::rot_y16(flower.yaw)) {
            crate::room::render_skeleton_hidden(&skm, pose, slots, cam_r, cam_t, flower.pos.map(W::trunc), all & !(1 << LIMB_FLOWER));
        }
    }
    for p in world.placed.iter().flatten() {
        let s = &p.s;
        if !pool.native_enemy_active(p.owner) && !s.always_update { continue; }
        if !visible(s.pos, cam_r, cam_t, plane) { continue; }
        // ActorShadow_DrawCircle, shadowScale 35 at scale 0.01.
        crate::room::fx::queue_actor_shadow(s.pos.map(W::trunc), 35, 255);
        if hn::draw_pose(s, &skm, pose) {
            if s.faint { crate::room::set_skel_tint((96, 96, 255)); }
            crate::room::render_skeleton_hidden(&skm, pose, slots, cam_r, cam_t, s.pos.map(W::trunc), (1 << LIMB_FLOWER) | (1 << LIMB_NUT));
            if s.faint { crate::room::set_skel_tint((128, 128, 128)); }
        }
    }
    for nut in world.nuts.iter().filter(|n| n.alive) {
        if pose.compute_joint_table(&skm, &rest, &skeleton::rot_y16(cam_yaw)) {
            crate::room::render_skeleton_hidden(&skm, pose, slots, cam_r, cam_t, nut.pos.map(W::trunc), all & !(1 << LIMB_NUT));
        }
    }
}
}
