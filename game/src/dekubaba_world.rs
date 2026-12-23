//! The Deku Tree's placed Deku Babas (En_Dekubaba 0x0055, room 0): identity in the shared actor pool,
//! the seven JntSph colliders, the sword and Link contact services, the seeds' hits (`item_hits`), the stick
//! offer and the draw.
//! The state machine is `dekubaba.rs`; this file is what the actor system and the collision system do
//! around `EnDekubaba_Update`. Everything here runs inside the Dungeon owner's code lease and keeps no
//! code or data reference after a root returns.
use psx_gte::math::{Mat3I16, Vec3I16};
use psx_math::Wide;
use crate::{
    actors::{ActorSystem, Oact},
    collision::Col,
    dekubaba::{self as baba, cos, sin, Action, Clips, Context, Fx, State, MAX_PLACED},
    dekubaba_bank::Bank,
    dyna_owners::ActorOwner,
    item_hits::{AcShape, ItemHits, DMG_DEFAULT},
    nf::{self, S, Sq, W},
    player::Player,
    player_hit::Hurt,
    shield_collision::{Frame, Hit},
    shield_guard::Guard,
    skeleton::{self, Pose, Skm},
    sword_collision::{cap_sphere, nearer_hit, sphere_quad, Point, Quad},
};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Data, Capacity, Stale }

impl Clips for Skm<'_> {
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")] // only the Dungeon image calls it
    fn frames(&self, clip: u8) -> Option<i32> {
        if self.num_limbs != 7 { return None; }
        Some(i32::from(self.anims().get(usize::from(clip))?.frame_count))
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")] // as `frames`
    fn joints(&self, clip: u8, frame: usize) -> Option<[i16; 24]> {
        self.frame(usize::from(clip), frame)?.try_into().ok()
    }
}

/// The Baba's actor state and what the last background check (ground, wall) said, which its next
/// callback reads.
pub struct Actor {
    pub s: State,
    ground: bool,
    touch: bool,
    wall: bool,
    /// `Actor_HasParent`: Link took the stick.
    parent: bool,
    /// The attention system's numeric pre-action cache: the position and Link's Q8 position of this tick's callback.
    pub cached_world: [W; 3],
    pub cached_player: [i32; 3],
    /// `ACTOR_FLAG_INSIDE_CULLING_VOLUME` of the last draw, and whether this tick's update ran (an actor outside the volume neither
    /// updates nor registers colliders, unless its update culling is disabled).
    inside: bool,
    ran: bool,
}
pub struct World {
    pub actors: [Option<Actor>; MAX_PLACED],
}

/// A stick head or an En_Item00 pickup. Every transaction is keyed to
/// the issuing pool slot's generation, including thrown Deku Nuts.
#[derive(Clone, Copy)]
pub struct Offer {
    pub get_id: u8,
    pub id: u32,
    pub owner: ActorOwner,
}

/// What the tick asks the caller to do.
#[derive(Clone, Copy, Default)]
pub struct Output {
    pub sounds: [u16; 8],
    pub sound_count: u8,
    /// Deku Nuts to drop, at the head's position.
    pub nuts: [Option<[i32; 3]>; 3],
    pub finishing_blow: bool,
}
impl Output {
    #[inline(always)]
    fn sound(&mut self, id: u16) {
        if usize::from(self.sound_count) < self.sounds.len() {
            self.sounds[usize::from(self.sound_count)] = id;
            self.sound_count += 1;
        }
    }
}


#[derive(Clone, Copy)]
pub struct SwordHit {
    pub owner: ActorOwner,
    pub element: u8,
    pub distance: Sq,
}

/// Receipt words the journeys read. 0: Babas alive; 1..=3: action of each placement (-1 gone);
/// 4..=6: health; 7: sword hits registered; 8: hits on Link; 9: nuts dropped; 10: sticks parented;
/// 11: sounds played; 12: last sound id; 13: sticks dropped (pruned heads); 14: pushes of Link; 16..=18 third Baba's position and
/// 19..=21 its head sphere centre (whole units); 24: hits of the item hit table taken (seeds, a nut's burst).
#[no_mangle]
pub static mut OOT_DEKU_BABA_STATE: [i32; 25] = [0; 25];

macro_rules! receipt {
    ($i:expr, $v:expr) => { unsafe { OOT_DEKU_BABA_STATE[$i] = $v; } };
}
macro_rules! receipt_add {
    ($i:expr, $v:expr) => { unsafe { OOT_DEKU_BABA_STATE[$i] = OOT_DEKU_BABA_STATE[$i].wrapping_add($v); } };
}

ovl! {
/// `model_units * scale` as a length, with the scale in millionths.
fn scaled(model_units: i32, millionths: i32) -> W {
    W(crate::wdiv::div_nearest(Wide::mul(model_units, millionths).times(256), 1_000_000))
}
}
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
/// `Math_Vec3f_DistXZ`.
fn distance_xz(a: [W; 3], b: [W; 3]) -> W {
    let dx = a[0] - b[0];
    let dz = a[2] - b[2];
    (dx * dx + dz * dz).sqrt()
}
}

impl World {
    ovl! {
    /// `EnDekubaba_Init` for every 0055 placement of `room`: bind the pool identity and build the state.
    /// Nothing is published unless all of them fit.
    pub fn init(pool: &mut ActorSystem, placements: &Oact<'_>, model: &Skm<'_>, room: u8) -> Result<Self, Error> {
        if model.num_limbs != 7 || model.anims().len() < 2 { return Err(Error::Data); }
        if model.frames(baba::FAST) != Some(116) || model.frames(baba::PAUSE) != Some(24) { return Err(Error::Data); }
        let mut world = Self { actors: [const { None }; MAX_PLACED] };
        let mut count = 0;
        for &entry in placements.entries().iter().filter(|e| e.id == baba::ACTOR_ID) {
            if count == MAX_PLACED { world.rollback(pool); return Err(Error::Capacity); }
            let Some(owner) = pool.bind_native_enemy(entry, room) else { world.rollback(pool); return Err(Error::Capacity); };
            let state = State::new(owner, entry).and_then(|mut s| s.start(model).map(|_| s));
            let Some(s) = state else {
                assert!(pool.release_native_enemy_after_destroy(owner));
                world.rollback(pool);
                return Err(Error::Data);
            };
            world.actors[count] = Some(Actor { s, ground: false, touch: false, wall: false, parent: false, cached_world: [W::ZERO; 3], cached_player: [0; 3], inside: false, ran: false });
            count += 1;
        }
        receipt!(0, count as i32);
        Ok(world)
    }
    }
    ovl! {
    fn rollback(&mut self, pool: &mut ActorSystem) {
        for actor in self.actors.iter_mut().filter_map(Option::take) {
            assert!(pool.release_native_enemy_after_destroy(actor.s.owner));
        }
    }
    }
    ovl! {
    /// `EnDekubaba_Destroy` at a scene or kit change: the colliders and the pool slots go.
    pub fn destroy(world: &mut Option<Self>, pool: &mut ActorSystem) {
        if let Some(mut world) = world.take() {
            for actor in world.actors.iter_mut().filter_map(Option::take) {
                // A killed actor's slot was already released with its Destroy.
                let _ = pool.release_native_enemy_after_destroy(actor.s.owner);
            }
        }
        receipt!(0, 0);
    }
    }

    ovl! {
    /// One tick of every placed Baba: the actor system's distances, the callback, the movement of a pruned
    /// head and its background check, the collider centres for the next tick, and the pool bookkeeping
    /// (category, kill). `player` is Link's Q8 position. `hits` is the item hit table: the hit of its last pass
    /// joins the blade's on the element it struck, and the AC spheres are registered for its next pass. `view`: the tick before this one
    /// had no picture, and this is what it would have shown.
    pub fn update(&mut self, pool: &mut ActorSystem, player: [i32; 3], col: Option<&Col<'_>>,
        model: &Skm<'_>, hits: &mut ItemHits, view: Option<&(Mat3I16, [i32; 3], u16)>, out: &mut Output) -> Result<(), Error> {
        let player_q8 = player;
        let player = nf::w3(player);
        let mut drops = 0;
        for slot in 0..MAX_PLACED {
            let Some(actor) = self.actors[slot].as_mut() else { continue };
            let owner = actor.s.owner;
            if !pool.native_enemy_active(owner) { continue; }
            // Actor_UpdateAll runs only actors inside the culling volume (set by the last draw) or with their update culling disabled
            // (the pruned head and what follows).
            if let Some((rotation, translation, plane)) = view { actor.inside = seen(actor.s.pos, rotation, *translation, *plane); }
            actor.ran = actor.inside || matches!(actor.s.action, Action::PrunedSomersault | Action::ShrinkDie | Action::DeadStickDrop);
            if !actor.ran { continue; }
            if let Some(hit) = hits.take(owner) {
                let flags = &mut actor.s.pending[usize::from(hit.element) % 7];
                if *flags == 0 { *flags = hit.dmg; }
                receipt_add!(24, 1);
            }
            if actor.s.color_timer != 0 { actor.s.color_timer -= 1; }
            actor.cached_world = actor.s.pos;
            actor.cached_player = player_q8;
            let ctx = Context {
                distance: distance_xz(actor.s.pos, player),
                home_distance: distance_xz(actor.s.home, player),
                y_distance: player[1] - actor.s.pos[1],
                home_yaw: yaw_of(player[0] - actor.s.home[0], player[2] - actor.s.home[2]),
                player_yaw: yaw_of(player[0] - actor.s.pos[0], player[2] - actor.s.pos[2]),
                ground_touch: actor.touch,
                wall: actor.wall,
                parent: actor.parent,
            };
            let previous = actor.s.pos.map(W::trunc);
            let events = actor.s.update(model, ctx).ok_or(Error::Data)?;
            // Actor_UpdateBgCheckInfo after the action: a pruned head moves and checks wall and floor.
            actor.touch = false;
            actor.wall = false;
            if actor.s.action == Action::PrunedSomersault {
                actor.s.move_pruned();
                if let Some(col) = col {
                    let radius = (W::units(15).by(actor.s.size)).trunc();
                    let next = actor.s.pos.map(W::trunc);
                    if let Some((position, _)) = col.sph_vs_wall(next, previous, radius, 10) {
                        actor.s.pos[0] = W::units(position[0]);
                        actor.s.pos[2] = W::units(position[2]);
                        actor.wall = true;
                    }
                    let floor = col.entity_floor(actor.s.pos[0].trunc(), (actor.s.pos[1] + W::units(50)).trunc(), actor.s.pos[2].trunc());
                    match floor {
                        Some((floor, _)) if actor.s.pos[1] <= W::units(floor) && actor.s.velocity_y <= S::ZERO => {
                            actor.s.pos[1] = W::units(floor);
                            actor.s.velocity_y = S::ZERO;
                            actor.touch = !actor.ground;
                            actor.ground = true;
                        }
                        _ => actor.ground = false,
                    }
                }
            }
            refresh_spheres(&mut actor.s);
            // `CollisionCheck_SetAC` of the JntSph: every AC element (the head, and the stem while it stands stunned).
            if actor.s.hittable() {
                for (index, sphere) in actor.s.spheres.iter().enumerate().filter(|(_, sphere)| sphere.ac) {
                    let _ = hits.register(AcShape { owner, element: index as u8, centre: sphere.center, radius: sphere.radius, height: 0,
                        accepts: DMG_DEFAULT });
                }
            }
            for &id in &events.sounds[..usize::from(events.sound_count)] { out.sound(id); }
            if events.finishing_blow { out.finishing_blow = true; }
            if events.nuts != 0 {
                for _ in 0..events.nuts {
                    if drops < out.nuts.len() { out.nuts[drops] = Some(actor.s.pos.map(W::trunc)); drops += 1; }
                }
                receipt_add!(9, i32::from(events.nuts));
            }
            if events.to_misc {
                if !pool.change_native_enemy_category(owner, 8) { return Err(Error::Stale); }
                receipt_add!(13, 1);
            }
            if events.kill {
                if !pool.kill_native_enemy(owner) { return Err(Error::Stale); }
                // The end-of-frame Destroy of a killed actor.
                assert!(pool.release_native_enemy_after_destroy(owner));
                self.actors[slot] = None;
            }
        }
        self.publish();
        Ok(())
    }
    }
    ovl! {
    fn publish(&self) {
        let mut alive = 0;
        for (i, actor) in self.actors.iter().enumerate() {
            match actor {
                Some(a) => {
                    alive += 1;
                    if i == 2 {
                        for k in 0..3 { receipt!(16 + k, a.s.pos[k].trunc()); receipt!(19 + k, i32::from(a.s.spheres[0].center[k])); }
                    }
                    receipt!(1 + i, a.s.action as i32);
                    receipt!(4 + i, i32::from(a.s.health));
                }
                None => {
                    receipt!(1 + i, -1);
                    receipt!(4 + i, -1);
                }
            }
        }
        receipt!(0, alive);
    }
    }

    ovl! {
    /// `CollisionCheck_ATQuadVsACJntSph` for one blade quad: the nearest AC sphere hit closer than `bound`.
    pub fn nearest_sword(&self, pool: &ActorSystem, quad: &Quad, bound: Sq) -> Option<SwordHit> {
        let mut best = None;
        let mut distance = bound;
        for actor in self.actors.iter().flatten() {
            if !pool.native_enemy_active(actor.s.owner) || !actor.ran || !actor.s.hittable() { continue; }
            for (index, sphere) in actor.s.spheres.iter().enumerate() {
                if !sphere.ac { continue; }
                if let Some(hit) = sphere_quad(quad, sphere.center, sphere.radius) {
                    if nearer_hit(quad, &hit, &mut distance) {
                        best = Some(SwordHit { owner: actor.s.owner, element: index as u8, distance });
                    }
                }
            }
        }
        best
    }
    }
    ovl! {
    /// The AC hit of the winning blade on one element, consumed by the Baba's next update.
    pub fn register_sword(&mut self, pool: &ActorSystem, hit: SwordHit) -> bool {
        if !pool.native_enemy_active(hit.owner) { return false; }
        let Some(actor) = self.actors.iter_mut().flatten().find(|a| a.s.owner == hit.owner) else { return false; };
        if !actor.ran || !actor.s.hittable() || !actor.s.spheres[usize::from(hit.element)].ac { return false; }
        actor.s.pending[usize::from(hit.element)] = pool.blade_flags();
        receipt_add!(7, 1);
        if actor.s.hard { ActorSystem::bounce_contact(); }
        true
    }
    }

    ovl! {
    /// The player-side result of this tick's colliders: Link is pushed out of the OC spheres, and a lunging
    /// head either bounces off his shield or hurts him (`AT_HIT` queues the Baba's recovery).
    pub fn publish_player_contacts(&mut self, pool: &ActorSystem, frame: Frame, player: &mut Player,
        guard: &mut Guard, hurt: &mut Hurt) {
        for actor in self.actors.iter_mut().rev().flatten() {
            if !pool.native_enemy_active(actor.s.owner) || !actor.ran { continue; }
            let s = &mut actor.s;
            if s.killed || s.action == Action::DeadStickDrop { continue; }
            if let Some(body) = frame.body {
                if body.oc && !body.immovable {
                    let mut push = [0i32; 2];
                    let mut any = false;
                    for sphere in s.spheres.iter().filter(|sphere| sphere.oc) {
                        if let Some((overlap, distance)) = sphere_body_overlap(&body, sphere.center, sphere.radius) {
                            let dx = W::units(body.bottom[0] - i32::from(sphere.center[0]));
                            let dz = W::units(body.bottom[2] - i32::from(sphere.center[2]));
                            if distance >= W(2) {
                                push[0] += crate::wdiv::mul_div(dx.0, overlap.0, distance.0);
                                push[1] += crate::wdiv::mul_div(dz.0, overlap.0, distance.0);
                            } else if overlap != W::ZERO {
                                push[0] -= overlap.0;
                            } else {
                                push[0] -= 256;
                            }
                            any = true;
                        }
                    }
                    if any {
                        player.queue_oc_displacement(push);
                        receipt_add!(14, 1);
                    }
                }
            }
            if s.action != Action::Lunge { continue; }
            let head = s.spheres[0];
            if let Some(shield) = frame.shield {
                if let Some(point) = sphere_quad(&shield.vertices, head.center, head.radius) {
                    guard.record_hit(Hit::Bounce { shield_matrix_yaw: shield.matrix_yaw, point });
                    s.at_hit = true;
                    continue;
                }
            }
            if frame.body_ac_enabled {
                if let Some(body) = frame.body {
                    if sphere_body_overlap(&body, head.center, head.radius).is_some() {
                        // sJntSphElementsInit[0]: touch damage 8, at the head.
                        hurt.record_hit(s.pos.map(W::trunc), 8);
                        s.at_hit = true;
                        receipt_add!(8, 1);
                    }
                }
            }
        }
    }
    }
    ovl! {
    /// A dropped head offers GI_DEKU_STICKS_1 within 50 across and 10 high.
    /// Dropped Nuts go through the shared En_Item00 pickup actor.
    pub fn offered(&self, pool: &ActorSystem, player_q8: [i32; 3]) -> Option<Offer> {
        let mut offer = None;
        for actor in self.actors.iter().rev().flatten() {
            let s = &actor.s;
            if !pool.native_enemy_active(s.owner) || s.action != Action::DeadStickDrop || actor.parent { continue; }
            if crate::collectible::nearby_item(s.pos, player_q8) {
                offer = Some(Offer { get_id: 7, id: s.owner.generation, owner: s.owner });
            }
        }
        offer
    }
    }
    ovl! {
    /// Link accepted the offer: the stick head has a parent (it is killed next tick).
    pub fn parent(&mut self, pool: &ActorSystem, offer: Offer) -> bool {
        let owner = offer.owner;
        if !pool.native_enemy_active(owner) { return false; }
        let Some(actor) = self.actors.iter_mut().flatten().find(|a| a.s.owner == owner) else { return false; };
        if actor.s.action != Action::DeadStickDrop || actor.parent { return false; }
        actor.parent = true;
        receipt_add!(10, 1);
        true
    }
    }

    ovl! {
    /// `EnDekubaba_Draw`: the head skeleton, the stem sections, the base leaves, or the dropped stick.
    pub fn draw(&mut self, pool: &ActorSystem, bank: &Bank<'_>,
        pose: &mut Pose, cam_r: &Mat3I16, cam_t: [i32; 3], plane: u16) {
        pose.root_scale = 4096;
        for actor in self.actors.iter_mut().flatten() {
            if !pool.native_enemy_active(actor.s.owner) { continue; }
            // Actor_DrawAll: the culling test sets the flag the next update reads; the pruned
            // head draws regardless (its draw culling is disabled until it lands as a stick).
            actor.inside = seen(actor.s.pos, cam_r, cam_t, plane);
            if !actor.inside && !matches!(actor.s.action, Action::PrunedSomersault | Action::ShrinkDie) { continue; }
            let s = &actor.s;
            // ActorShadow_DrawCircle: shadowScale 22 (3 once SetupDeadStickDrop makes it a stick) times the scale over 0.01.
            let shadow = if s.action == Action::DeadStickDrop { 3 } else { 22 };
            crate::room::fx::queue_actor_shadow(s.pos.map(W::trunc), shadow * s.scale / 10_000, 255);
            let rotation = skeleton::rot_y16(s.yaw).mul(&skeleton::rot_x16(s.pitch)).mul(&skeleton::rot_z16(s.roll));
            if s.action == Action::DeadStickDrop {
                // Solid until 40 ticks are left, then blinking.
                if s.timer > 40 || s.timer & 1 != 0 {
                    // Translate(0, 0, 200) in the rotated frame, after shape.yOffset (1000) on Y.
                    let offset = rotation.transform(Vec3I16::new(0, 0, 200));
                    let mut origin = s.pos;
                    origin[1] += scaled(1000, s.scale);
                    for axis in 0..3 { origin[axis] += scaled(offset[axis], s.scale); }
                    draw_part(bank, 5, pose, &rotation, origin, s.scale, cam_r, cam_t);
                }
                continue;
            }
            if s.scale > 0 {
                if let Some(head) = bank.part(0) {
                    if s.color_timer != 0 { tint(s); }
                    if pose.compute_joint_table(&head, &s.anim.joints, &rotation) {
                        let (n, d) = crate::skel_ratio::lowest(s.scale, 10_000);
                        crate::room::set_skel_scale_ratio(n, d);
                        crate::room::render_skeleton(&head, pose, crate::vram::baba_slots(0), cam_r, cam_t, s.pos.map(W::trunc));
                    }
                    if s.color_timer != 0 { crate::room::set_skel_tint((128, 128, 128)); }
                }
            }
            let unit = s.size_unit();
            if s.action == Action::Wait {
                let mut origin = s.home;
                origin[1] -= W::units(6).by(s.size);
                let rotation = skeleton::euler_zyx((s.stem[0], s.yaw, 0));
                draw_part(bank, 2, pose, &rotation, origin, unit, cam_r, cam_t);
            } else {
                let count = if s.action == Action::PrunedSomersault { 2 } else { 3 };
                let origin = chain(s, count);
                for i in 0..count {
                    let rotation = skeleton::euler_zyx((s.stem[i], s.yaw, 0));
                    draw_part(bank, 2 + i, pose, &rotation, origin[i], unit, cam_r, cam_t);
                }
            }
            let leaves = skeleton::rot_y16(s.home_yaw);
            draw_part(bank, 1, pose, &leaves, s.home, unit, cam_r, cam_t);
            if s.action == Action::PrunedSomersault {
                let rotation = leaves.mul(&skeleton::euler_zyx((s.stem[2], s.yaw, 0)));
                draw_part(bank, 4, pose, &rotation, s.home, unit, cam_r, cam_t);
            }
        }
        crate::room::set_skel_scale_ratio(1, 1);
        pose.root_scale = 4096;
    }
    }
}

ovl! {
/// Actor_SetColorFilter: red (hit) or blue (stunned by a nut) flash, fading out over the filter's duration.
fn tint(s: &State) {
    let phase = i32::from(s.color_timer);
    let fade = (phase.min(16) * 7) as u8;
    crate::room::set_skel_tint(if s.color_blue { (128 - fade, 128 - fade / 2, 255) } else { (255, 128 - fade, 128 - fade) });
}
}
ovl! {
/// The culling test of `Actor_DrawAll` (distance 1000, scale 350, 700 below).
fn seen(pos: [W; 3], rotation: &Mat3I16, translation: [i32; 3], plane: u16) -> bool {
    nf::in_culling_volume(nf::view_of(pos, rotation.m, translation), plane, W::units(1000), W::units(350), W::units(700))
}
}

ovl! {
fn draw_part(bank: &Bank<'_>, index: usize, pose: &mut Pose, rotation: &Mat3I16, origin: [W; 3], millionths: i32,
    cam_r: &Mat3I16, cam_t: [i32; 3]) {
    if millionths <= 0 { return; }
    let Some(model) = bank.part(index) else { return; };
    // SKM's usual unit is .01: keep the sub-increments of Grow by scaling with a ratio.
    let (n, d) = crate::skel_ratio::lowest(millionths, 10_000);
    crate::room::set_skel_scale_ratio(n, d);
    pose.compute_bind(&model, rotation);
    crate::room::render_skeleton(&model, pose, crate::vram::baba_slots(index), cam_r, cam_t, origin.map(W::trunc));
}
}
ovl! {
/// The origin of each stem section's matrix in `EnDekubaba_DrawStemExtended`: the head position, moved back
/// along the sections by `20 * size` each.
fn chain(s: &State, count: usize) -> [[W; 3]; 3] {
    let reach = W::units(20).by(s.size);
    let (sin_yaw, cos_yaw) = (sin(s.yaw), cos(s.yaw));
    let mut origin = s.pos;
    let mut out = [origin; 3];
    for i in 0..count {
        origin[1] += reach.q15(sin(s.stem[i]));
        let horizontal = reach.q15(cos(s.stem[i]));
        origin[0] -= horizontal.q15(sin_yaw);
        origin[2] -= horizontal.q15(cos_yaw);
        out[i] = origin;
    }
    out
}
}
ovl! {
/// `Collider_UpdateSpheres` for a sphere whose model centre is `(0, 0, z)` on a section drawn with
/// `RotateZYX(angle, yaw, 0)`: the section's third axis is `(sin yaw cos a, -sin a, cos yaw cos a)`.
fn along(origin: [W; 3], angle: i16, yaw: i16, z: i32, unit: i32) -> [i16; 3] {
    let k = scaled(z, unit);
    let c = k.q15(cos(angle));
    [(origin[0] + c.q15(sin(yaw))).trunc() as i16, (origin[1] - k.q15(sin(angle))).trunc() as i16,
        (origin[2] + c.q15(cos(yaw))).trunc() as i16]
}
}
ovl! {
fn rotate(m: Mat3I16, v: [i32; 3]) -> [i32; 3] { m.transform_i32(v) }
}
ovl! {
/// The draw-time `Collider_UpdateSpheres` calls of `EnDekubaba_Draw`, run here at the end of the update so
/// the colliders do not depend on how often the picture is drawn: the head sphere on limb 1 and the six
/// stem spheres on the section matrices.
fn refresh_spheres(s: &mut State) {
    if s.killed || s.action == Action::DeadStickDrop { return; }
    // Limb 1 is the pose's limb 0, at the root translation of the joint table with its own rotation; the model
    // sphere centre (0, 100, 1000) in that frame, then the actor's rotation (Y, X, Z order) and scale.
    let j = s.anim.joints.map(i32::from);
    let t = skeleton::euler_zyx((s.anim.joints[3], s.anim.joints[4], s.anim.joints[5])).transform_i32([0, 100, 1000]);
    let mut v = [j[0] + t[0], j[1] + t[1], j[2] + t[2]];
    v = rotate(skeleton::rot_z16(s.roll), v);
    v = rotate(skeleton::rot_x16(s.pitch), v);
    v = rotate(skeleton::rot_y16(s.yaw), v);
    s.spheres[0].center = core::array::from_fn(|i| (s.pos[i] + scaled(v[i], s.scale)).trunc() as i16);
    // Actor_SetFocus: the head while retracted, a point above home while it sways, else the first stem section.
    s.focus = s.pos;
    if s.action == Action::Wait { return; }
    let unit = s.size_unit();
    let pruned = s.action == Action::PrunedSomersault;
    let count = if pruned { 2 } else { 3 };
    let origin = chain(s, count);
    s.focus = if s.action == Action::Sway { [s.home[0], s.home[1] + W::units(40).by(s.size), s.home[2]] } else { origin[0] };
    for i in 0..count {
        s.spheres[1 + 2 * i].center = along(origin[i], s.stem[i], s.yaw, 1500, unit);
        s.spheres[2 + 2 * i].center = along(origin[i], s.stem[i], s.yaw, 500, unit);
    }
    if pruned {
        // Ry(home yaw) * Ry(yaw) * Rx(stem 2): the same axis form with the yaws added.
        let yaw = s.home_yaw.wrapping_add(s.yaw);
        s.spheres[5].center = along(s.home, s.stem[2], yaw, 1500, unit);
        s.spheres[6].center = along(s.home, s.stem[2], yaw, 500, unit);
    }
}
}
// Blade and shield quads against a sphere, and Link's body against a sphere, linked into this owner.
crate::sphere_services!(".overlay.oot_dungeon.text");
