//! The Deku Tree's placed Skullwalltulas (En_Sw 0x0095 with params 0, room 0): identity in the shared actor pool, the wall snap of
//! `EnSw_Init`, the sword and Link contact services of its one sphere, the seeds' hits (`item_hits`) and the draw. The state machine is `skullwall.rs`.
//! Everything here runs inside the Skullwalltula owner's code lease and keeps no code or data reference after a root returns.
use psx_gte::math::Mat3I16;
use crate::{
    actors::{ActorSystem, Oact},
    collision::Col,
    item_hits::{AcShape, ItemHits},
    nf::{self, Sq, W},
    player::Player,
    player_hit::Hurt,
    shield_collision::{Frame, Hit},
    shield_guard::Guard,
    skeleton::{self, Pose, Skm},
    skullwall::{self as sw, Context, State, MAX_PLACED},
    sword_collision::{nearer_hit, sphere_quad, Quad},
};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Data, Capacity, Stale }

pub struct Actor {
    pub s: State,
    pub cached_world: [W; 3],
    pub cached_player: [i32; 3],
}
pub struct World {
    pub actors: [Option<Actor>; MAX_PLACED],
    /// Link climbs (`PLAYER_STATE1_21`) as of the last contact pass.
    climbing: sw::Climb,
    random: crate::collectible::Random,
    /// The update count (`play->state.frames`, low bits only) for the dash's probe of the frame.
    frames: u8,
}

/// What the tick asks the caller to do.
#[derive(Clone, Copy, Default)]
pub struct Output {
    pub sounds: [u16; 8],
    pub sound_count: u8,
    pub finishing_blow: bool,
    /// `Item_DropCollectibleRandom(TABLE_3)`: where, and `Rand_ZeroOne() * 16`.
    pub drop: Option<([i32; 3], u8)>,
    /// `Message_StartTextbox`: a token's text.
    pub text: Option<&'static [u8]>,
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
    pub owner: crate::dyna_owners::ActorOwner,
    pub distance: Sq,
}

/// The resident kit's Gold Skulltulas.
#[inline(always)]
fn gold() -> Option<&'static mut crate::gold::World> {
    // SAFETY: single-threaded; set by the kit's loader and only used by this owner's roots, one at a time.
    unsafe { (*core::ptr::addr_of_mut!(crate::gold::GOLD)).as_deref_mut() }
}

/// Receipt words the journeys read. 0: Skullwalltulas alive; 1..=3: action of each placement (0 idle roll, 1 fall, 2 burn, -1 gone);
/// 4..=6: health (-1 gone); 7: sword hits; 8: touches of Link; 9: drops; 10: sounds played; 11: last sound id; 12..=14: height of each
/// placement (whole units); 15..=17: roll angle of each placement (the high half of the s16); 18..=20: x of each placement;
/// 21: hits of the item hit table taken (seeds); 22 and 23: each Gold Skulltula's stage (0 gone, 1 crawls, 2 dies, 3 token, 4 its text) |
/// health << 8.
#[no_mangle]
pub static mut OOT_SKULLWALL_STATE: [i32; 24] = [0; 24];

macro_rules! receipt {
    ($i:expr, $v:expr) => { unsafe { OOT_SKULLWALL_STATE[$i] = $v; } };
}
macro_rules! receipt_add {
    ($i:expr, $v:expr) => { unsafe { OOT_SKULLWALL_STATE[$i] = OOT_SKULLWALL_STATE[$i].wrapping_add($v); } };
}

// Blade and shield quads against a sphere, and Link's body against a sphere, linked into this owner.
crate::sphere_services!(".overlay.oot_skullwall.text");

ovl! {
fn distance_xyz(a: [W; 3], b: [W; 3]) -> W {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}
}

impl World {
    ovl! {
    /// `EnSw_Init` of every 0095 placement of room 0 with params 0: bind the pool identity and snap it to the wall behind it (a line
    /// 60 units along its back, walls facing it only; it ends 6 units off the wall). Nothing is published unless all of them fit.
    /// The world is built where it lives, in `slot` (`None` again unless every placement fits): a world returned by value sat
    /// twice on the deepest stack path of the Deku Tree's room entry, here and in the caller's frame.
    pub fn init(slot: &mut Option<Self>, pool: &mut ActorSystem, placements: &Oact<'_>, model: &Skm<'_>, col: Option<&Col<'_>>, room: u8) -> Result<(), Error> {
        if model.num_limbs != 29 || model.anims().len() != 3 { return Err(Error::Data); }
        let world = slot.insert(Self { actors: [const { None }; MAX_PLACED], climbing: sw::Climb::Off, random: crate::collectible::Random(11), frames: 0 });
        let built = world.fill(pool, placements, model, col, room);
        if built.is_err() { *slot = None; }
        built
    }
    }
    ovl! {
    fn fill(&mut self, pool: &mut ActorSystem, placements: &Oact<'_>, model: &Skm<'_>, col: Option<&Col<'_>>, room: u8) -> Result<(), Error> {
        let world = self;
        let mut count = 0;
        for &entry in placements.entries().iter().filter(|e| e.id == sw::ACTOR_ID && e.params == 0) {
            if count == MAX_PLACED { world.rollback(pool); return Err(Error::Capacity); }
            let Some(owner) = pool.bind_native_enemy(entry, room) else { world.rollback(pool); return Err(Error::Capacity); };
            // The test hook hangs them 80 units lower, at the chest height of Link on the ledge below.
            #[allow(unused_mut)]
            let mut placed = entry;
            #[cfg(feature = "swtest")]
            { placed.pos_y -= 80; }
            let state = State::new(owner, placed, placed.pos().map(W::units), 0).and_then(|mut s| {
                s.settle(col);
                s.start(model).map(|_| s)
            });
            let Some(s) = state else {
                assert!(pool.release_native_enemy_after_destroy(owner));
                world.rollback(pool);
                return Err(Error::Data);
            };
            world.actors[count] = Some(Actor { s, cached_world: [W::ZERO; 3], cached_player: [0; 3] });
            count += 1;
        }
        receipt!(0, count as i32);
        // SAFETY (the save): only read here, and the caller's borrow of it is idle during the lease.
        if let Some(gold) = gold() {
            let save = unsafe { &*core::ptr::addr_of!(crate::SAVE_CONTEXT) };
            if gold.fill(placements.entries(), col, model, |group| save.gs_flags(group)).is_none() { world.rollback(pool); return Err(Error::Data); }
        }
        Ok(())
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
    /// `EnSw_Destroy` at a scene or kit change: the collider and the pool slots go.
    pub fn destroy(world: &mut Option<Self>, pool: &mut ActorSystem) {
        // In place: a world taken out by value sat on the stack of every room change.
        if let Some(w) = world.as_mut() {
            for actor in w.actors.iter_mut().filter_map(Option::take) {
                let _ = pool.release_native_enemy_after_destroy(actor.s.owner);
            }
        }
        *world = None;
        receipt!(0, 0);
    }
    }

    ovl! {
    /// One tick of every placed Skullwalltula. `player` is Link's Q8 position. `hits` is the item hit table: the hit of its
    /// last pass counts as a blade's (table 14: a seed takes one point, as the Kokiri sword), and the sphere is registered for
    /// its next pass.
    pub fn update(&mut self, pool: &mut ActorSystem, player: [i32; 3], eye: [i32; 3], col: Option<&Col<'_>>, model: &Skm<'_>, hits: &mut ItemHits,
        out: &mut Output) -> Result<(), Error> {
        let player_q8 = player;
        let player = nf::w3(player);
        self.frames = self.frames.wrapping_add(1);
        for slot in 0..MAX_PLACED {
            let Some(actor) = self.actors[slot].as_mut() else { continue };
            let owner = actor.s.owner;
            if !pool.native_enemy_active(owner) { continue; }
            actor.cached_world = actor.s.pos;
            actor.cached_player = player_q8;
            let s = &mut actor.s;
            if hits.take(owner).is_some() {
                s.pending_ac = true;
                receipt_add!(21, 1);
            }
            let ctx = Context { near: distance_xyz(s.pos, player) < W::units(380), player, climbing: self.climbing, frame: self.frames };
            let events = s.update(model, &ctx, col).ok_or(Error::Data)?;
            // `CollisionCheck_SetAC` of the one JntSph element (bumper 0xFFC3FFFE: everything but the nut, ice and light magic, the
            // shield and the mirror ray).
            if s.hittable() {
                let (centre, radius) = s.sphere();
                let _ = hits.register(AcShape { owner, element: 0, centre, radius, height: 0, accepts: 0xFFC3_FFFE });
            }
            for &id in &events.sounds[..usize::from(events.sound_count)] { out.sound(id); }
            if events.finishing_blow { out.finishing_blow = true; }
            if events.drop {
                // Rand_ZeroOne() * 16.
                out.drop = Some((s.pos.map(W::trunc), (self.random.zero_one() >> 19) as u8));
                receipt_add!(9, 1);
            }
            if events.kill {
                if !pool.kill_native_enemy(owner) { return Err(Error::Stale); }
                assert!(pool.release_native_enemy_after_destroy(owner));
                self.actors[slot] = None;
            }
        }
        if let Some(gold) = gold() {
            // SAFETY: single-threaded; the caller's own borrow of the save is idle during the lease, and the receipt is plain words.
            let (save, message) = unsafe { (&mut *core::ptr::addr_of_mut!(crate::SAVE_CONTEXT), crate::OOT_MESSAGE_STATE) };
            let events = gold.update(nf::w3(eye), model, hits, save, [message[0], message[1]], |id| out.sound(id)).ok_or(Error::Data)?;
            out.finishing_blow |= events.finishing_blow;
            if events.text.is_some() { crate::music::play_fanfare(crate::music::Fanfare::SmallItem); }
            out.text = events.text;
        }
        self.publish(out);
        Ok(())
    }
    }
    ovl! {
    fn publish(&self, out: &Output) {
        let mut alive = 0;
        for (i, actor) in self.actors.iter().enumerate() {
            match actor {
                Some(a) => {
                    alive += 1;
                    receipt!(1 + i, a.s.action as i32);
                    receipt!(4 + i, i32::from(a.s.health));
                    receipt!(12 + i, a.s.pos[1].trunc());
                    receipt!(15 + i, i32::from(a.s.shape[2] >> 8));
                    receipt!(18 + i, a.s.pos[0].trunc());
                }
                None => {
                    receipt!(1 + i, -1);
                    receipt!(4 + i, -1);
                }
            }
        }
        receipt!(0, alive);
        for i in 0..crate::gold::MAX_GOLD {
            receipt!(22 + i, gold().map_or(0, |g| g.actors[i].stage as i32 | i32::from(g.actors[i].health) << 8));
        }
        for &id in &out.sounds[..usize::from(out.sound_count)] {
            receipt_add!(10, 1);
            receipt!(11, i32::from(id));
        }
    }
    }

    ovl! {
    /// `CollisionCheck_ATQuadVsACJntSph` for one blade quad: the nearest hit closer than `bound` on the sphere of a Skullwalltula
    /// that registered its body collider.
    pub fn nearest_sword(&self, pool: &ActorSystem, quad: &Quad, bound: Sq) -> Option<SwordHit> {
        let mut best = None;
        let mut distance = bound;
        let walls = self.actors.iter().flatten().filter(|a| pool.native_enemy_active(a.s.owner) && a.s.hittable()).map(|a| (a.s.owner, a.s.sphere().0));
        for (owner, center) in walls.chain(gold().into_iter().flat_map(|g| g.targets())) {
            let radius = 21;
            if let Some(hit) = sphere_quad(quad, center, radius) {
                if nearer_hit(quad, &hit, &mut distance) { best = Some(SwordHit { owner, distance }); }
            }
        }
        best
    }
    }
    ovl! {
    /// The AC hit of the winning blade, consumed by the next update.
    pub fn register_sword(&mut self, pool: &ActorSystem, hit: SwordHit) -> bool {
        let damage = crate::sword::skulltula_damage(pool.blade_flags());
        if gold().is_some_and(|g| g.strike(hit.owner, damage)) { receipt_add!(7, 1); return true; }
        if !pool.native_enemy_active(hit.owner) { return false; }
        let Some(actor) = self.actors.iter_mut().flatten().find(|a| a.s.owner == hit.owner) else { return false; };
        if !actor.s.hittable() { return false; }
        actor.s.pending_ac = true;
        receipt_add!(7, 1);
        true
    }
    }

    ovl! {
    /// The player-side result of this tick's colliders: Link is pushed out of the OC sphere, and a touch either bounces off his
    /// shield or hurts him (damage 8; `AT_HIT` starts the 30 tick cooldown of its attack collider).
    pub fn publish_player_contacts(&mut self, pool: &ActorSystem, frame: Frame, player: &mut Player, guard: &mut Guard, hurt: &mut Hurt) {
        // The `swlunge` builds let Link count as climbing on his ledge (the vine is the Dungeon owner's).
        self.climbing = if cfg!(feature = "swlunge") { sw::Climb::Moving }
            else if !player.camera_climbing_or_hanging() { sw::Climb::Off }
            else if player.climb_still() { sw::Climb::Still }
            else { sw::Climb::Moving };
        for actor in self.actors.iter_mut().rev().flatten() {
            if !pool.native_enemy_active(actor.s.owner) { continue; }
            let s = &mut actor.s;
            if s.killed { continue; }
            // sJntSphElementsInit[0]: touch damage 8.
            let (oc, at) = touch(&frame, s.sphere().0, s.pos.map(W::trunc), if s.at { 8 } else { 0 }, player, guard, hurt);
            s.oc_touch |= oc;
            s.pending_at |= at;
        }
        if let Some(gold) = gold() {
            let body = frame.body.map(|b| (b.bottom, i32::from(b.radius), i32::from(b.height)));
            // EnSw_Init doubles a gold one's.
            gold.contacts(body, |centre, at, attack| touch(&frame, centre, at, if attack { 16 } else { 0 }, player, guard, hurt).1);
        }
    }
    }

    ovl! {
    /// `EnSw_Draw`: the Skulltula's skeleton at scale 0.02, rolled on its wall, with the red flash of a hit.
    pub fn draw(&self, pool: &ActorSystem, model: &Skm<'_>, slots: &[crate::vram::TexSlot], pose: &mut Pose,
        cam_r: &Mat3I16, cam_t: [i32; 3], plane: u16) {
        pose.root_scale = 4096;
        for actor in self.actors.iter().flatten() {
            let s = &actor.s;
            if !pool.native_enemy_active(s.owner) { continue; }
            // The original never culls its update, draws it by the volume (distance 1000, scale 350, 700 below).
            if !nf::in_culling_volume(nf::view_of(s.pos, cam_r.m, cam_t), plane, W::units(1000), W::units(350), W::units(700)) { continue; }
            let rotation = skeleton::rot_y16(s.shape[1]).mul(&skeleton::rot_x16(s.shape[0])).mul(&skeleton::rot_z16(s.shape[2]));
            if !pose.compute_joint_table(model, &s.anim.joints, &rotation) { continue; }
            // func_80B0C9F0 sets scale 16 at actor scale 0.02, alpha 255.
            crate::room::fx::queue_circle_shadow_floor(s.pos.map(W::trunc), s.shadow_floor(), 32, 255);
            if s.color_timer != 0 { tint(s.color_timer); }
            // Twice the usual scale, in lowest terms (20000 / 10000 overflowed the folded limb cells of a close-up).
            const RATIO: (i32, i32) = crate::skel_ratio::lowest(20_000, 10_000);
            crate::room::set_skel_scale_ratio(RATIO.0, RATIO.1);
            crate::room::render_skeleton(model, pose, slots, cam_r, cam_t, s.pos.map(W::trunc));
            if s.color_timer != 0 { crate::room::set_skel_tint((128, 128, 128)); }
        }
        crate::room::set_skel_scale_ratio(1, 1);
        if let Some(gold) = gold() { gold.draw(model, slots, pose, cam_r, cam_t, plane); }
        pose.root_scale = 4096;
    }
    }
}

ovl! {
/// One immovable sphere (radius 21) at `center` against Link: he is pushed out of it, and with `damage` its attack bounces off his shield
/// or hurts him from `from`. Whether the bodies overlap, and whether the attack landed.
fn touch(frame: &Frame, center: [i16; 3], from: [i32; 3], damage: u8, player: &mut Player, guard: &mut Guard, hurt: &mut Hurt) -> (bool, bool) {
    let radius = 21;
    let mut oc = false;
    let overlap = frame.body.and_then(|body| sphere_body_overlap(&body, center, radius).map(|hit| (body, hit)));
    if let Some((body, (overlap, distance))) = overlap {
        if body.oc && !body.immovable {
            oc = true;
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
    if damage == 0 { return (oc, false); }
    if let Some(shield) = frame.shield {
        if let Some(point) = sphere_quad(&shield.vertices, center, radius) {
            guard.record_hit(Hit::Bounce { shield_matrix_yaw: shield.matrix_yaw, point });
            return (oc, true);
        }
    }
    if !frame.body_ac_enabled || overlap.is_none() { return (oc, false); }
    hurt.record_hit(from, damage);
    receipt_add!(8, 1);
    (oc, true)
}
}

ovl! {
/// Actor_SetColorFilter: the red flash of a hit, fading out over the filter's duration.
pub fn tint(timer: u8) {
    let fade = (i32::from(timer).min(16) * 7) as u8;
    crate::room::set_skel_tint((255, 128 - fade, 128 - fade));
}
}
