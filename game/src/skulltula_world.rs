//! The Deku Tree's placed Skulltulas (En_St 0x0037, room 0): identity in the shared actor pool, the sword and Link
//! contact services, the seeds' hits (`item_hits`) and the draw. The state machine is `skulltula.rs`; this file is what the actor system and the
//! collision system do around `EnSt_Update`. Everything here runs inside the Skulltula owner's code lease and keeps no
//! code or data reference after a root returns.
use psx_gte::math::Mat3I16;
use crate::{
    actors::{ActorSystem, Oact},
    collision::Col,
    item_hits::{AcShape, ItemHits},
    nf::{self, Sq, W},
    player::Player,
    shield_collision::{Body, Frame},
    skeleton::{self, Pose, Skm},
    skulltula::{self as st, Context, State, Strike, MAX_PLACED},
    sword_collision::{cylinder_hit_distance, Quad},
};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skulltula.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Data, Capacity, Stale }

pub struct Actor {
    pub s: State,
    /// The attention system's numeric pre-action cache: the position and Link's Q8 position of this tick's callback.
    pub cached_world: [W; 3],
    pub cached_player: [i32; 3],
}
pub struct World {
    pub actors: [Option<Actor>; MAX_PLACED],
    random: crate::collectible::Random,
}

/// What the tick asks the caller to do.
#[derive(Clone, Copy, Default)]
pub struct Output {
    pub sounds: [u16; 8],
    pub sound_count: u8,
    pub finishing_blow: bool,
    /// `play->damagePlayer(play, -8)` with the Skulltula's position as the origin.
    pub hurt: Option<[i32; 3]>,
    /// `Item_DropCollectibleRandom(TABLE_14)`: where, and `Rand_ZeroOne() * 16`.
    pub drop: Option<([i32; 3], u8)>,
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

/// The AC masks of the legs cylinders (`EnSt_InitColliders`): `DMG_DEFAULT` without the body's ranged and magic weapons
/// (fire, arrows, hookshot, hammer swing, boomerang, explosives, the nut), the back also without light and ice magic.
const LEGS_FRONT: u32 = 0xFFCC_0706;
const LEGS_BACK: u32 = 0xFFC0_0706;

#[derive(Clone, Copy)]
pub struct SwordHit {
    pub owner: crate::dyna_owners::ActorOwner,
    pub distance: Sq,
}

/// Receipt words the journeys read. 0: Skulltulas alive; 1..=3: action of each placement (-1 gone); 4..=6: health;
/// 7: sword hits on the back; 8: sword hits on the shield side; 9: touches of Link; 10: drops; 11: sounds played;
/// 12: last sound id; 13..=15: height of each placement (whole units); 16..=18: the first placement's position; 19..=21: bit 0 shield side towards Link, 1 AC registered, 2 OC registered;
/// 27: hits of the item hit table taken (seeds).
#[no_mangle]
pub static mut OOT_SKULLTULA_STATE: [i32; 28] = [0; 28];

macro_rules! receipt {
    ($i:expr, $v:expr) => { unsafe { OOT_SKULLTULA_STATE[$i] = $v; } };
}
macro_rules! receipt_add {
    ($i:expr, $v:expr) => { unsafe { OOT_SKULLTULA_STATE[$i] = OOT_SKULLTULA_STATE[$i].wrapping_add($v); } };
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
    /// `EnSt_Init` for every 0037 placement of room 0: bind the pool identity and build the state, with the ceiling
    /// point of `EnSt_CheckCeilingPos`. Nothing is published unless all of them fit.
    /// The world is built where it lives, in `slot` (`None` again unless every placement fits): a world returned by value sat
    /// twice on the deepest stack path of the Deku Tree's room entry, here and in the caller's frame.
    pub fn init(slot: &mut Option<Self>, pool: &mut ActorSystem, placements: &Oact<'_>, model: &Skm<'_>, col: Option<&Col<'_>>, room: u8) -> Result<(), Error> {
        if model.num_limbs != 29 || model.anims().len() != 3 { return Err(Error::Data); }
        let world = slot.insert(Self { actors: [const { None }; MAX_PLACED], random: crate::collectible::Random(7) });
        let built = world.fill(pool, placements, model, col, room);
        if built.is_err() { *slot = None; }
        built
    }
    }
    ovl! {
    fn fill(&mut self, pool: &mut ActorSystem, placements: &Oact<'_>, model: &Skm<'_>, col: Option<&Col<'_>>, room: u8) -> Result<(), Error> {
        let world = self;
        let mut count = 0;
        for &entry in placements.entries().iter().filter(|e| e.id == st::ACTOR_ID) {
            if count == MAX_PLACED { world.rollback(pool); return Err(Error::Capacity); }
            let Some(owner) = pool.bind_native_enemy(entry, room) else { world.rollback(pool); return Err(Error::Capacity); };
            // A line up from the placement, ceilings only.
            let [x, y, z] = entry.pos();
            let ceiling = col.and_then(|col| col.line_test([x, y, z], [x, y + 1000, z], crate::collision::CHECK_CEILING, crate::collision::IGNORE_ENTITY))
                .map_or([W::ZERO; 3], |hit| hit.pos.map(W::units));
            // The test hook hangs them 700 units lower, where Link can reach them from the floor (the ceiling point stays).
            #[allow(unused_mut)]
            let mut placed = entry;
            #[cfg(feature = "skulltest")]
            { placed.pos_y -= 700; }
            let state = State::new(owner, placed, ceiling).and_then(|mut s| s.start(model).map(|_| s));
            let Some(s) = state else {
                assert!(pool.release_native_enemy_after_destroy(owner));
                world.rollback(pool);
                return Err(Error::Data);
            };
            world.actors[count] = Some(Actor { s, cached_world: [W::ZERO; 3], cached_player: [0; 3] });
            count += 1;
        }
        receipt!(0, count as i32);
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
    /// `EnSt_Destroy` at a scene or kit change: the colliders and the pool slots go.
    pub fn destroy(world: &mut Option<Self>, pool: &mut ActorSystem) {
        // In place: a world taken out by value sat on the stack of every room change.
        if let Some(w) = world.as_mut() {
            for actor in w.actors.iter_mut().filter_map(Option::take) {
                // A killed actor's slot was already released with its Destroy.
                let _ = pool.release_native_enemy_after_destroy(actor.s.owner);
            }
        }
        *world = None;
        receipt!(0, 0);
    }
    }

    ovl! {
    /// One tick of every placed Skulltula: the actor system's distances, the callback, the pool bookkeeping (kill).
    /// `player` is Link's Q8 position. `hits` is the item hit table: the hit of its last pass is read like a blade's
    /// (table 2 takes one point for a seed, as for the Kokiri sword), and the legs cylinder is registered for its next pass.
    pub fn update(&mut self, pool: &mut ActorSystem, player: [i32; 3], frames: u32, col: Option<&Col<'_>>,
        model: &Skm<'_>, hits: &mut ItemHits, out: &mut Output) -> Result<(), Error> {
        let player_q8 = player;
        let player = nf::w3(player);
        for slot in 0..MAX_PLACED {
            let Some(actor) = self.actors[slot].as_mut() else { continue };
            let owner = actor.s.owner;
            if !pool.native_enemy_active(owner) { continue; }
            actor.cached_world = actor.s.pos;
            actor.cached_player = player_q8;
            let s = &mut actor.s;
            if let Some(hit) = hits.take(owner) {
                // The element is the legs cylinder that was registered: 2 the shield side (metal), 1 the back.
                if s.pending == Strike::None { s.pending = match hit.element { 2 => Strike::Front, 0 if hit.dmg & crate::item_hits::DMG_DEKU_NUT != 0 => Strike::Stun, _ => Strike::Back }; }
                receipt_add!(27, 1);
            }
            let ctx = Context {
                distance: distance_xz(s.pos, player),
                player,
                player_yaw: yaw_of(player[0] - s.pos[0], player[2] - s.pos[2]),
                frames,
            };
            let events = s.update(model, &ctx, col).ok_or(Error::Data)?;
            // `EnSt_SetLegsCylinderAC`: the shield side's cylinder while it faces Link, else the back's (both 32 x 50 x -24,
            // scaled). The body cylinder takes only what Link does not have outside the lair (the nut, arrows, fire).
            if s.hittable() {
                let (radius, height, shift) = s.ac_cylinder();
                let (element, accepts) = if s.front { (2, LEGS_FRONT) } else { (1, LEGS_BACK) };
                let _ = hits.register(AcShape { owner, element, centre: [s.pos[0].trunc() as i16, (s.pos[1].trunc() + shift) as i16,
                    s.pos[2].trunc() as i16], radius: radius as i16, height: height as i16, accepts });
                // `EnSt_SetBodyCylinderAC`: the body (element 0, same size) takes the nut's flash whichever way it faces.
                let _ = hits.register(AcShape { owner, element: 0, centre: [s.pos[0].trunc() as i16, (s.pos[1].trunc() + shift) as i16,
                    s.pos[2].trunc() as i16], radius: radius as i16, height: height as i16, accepts: crate::item_hits::DMG_DEKU_NUT });
            }
            for &id in &events.sounds[..usize::from(events.sound_count)] { out.sound(id); }
            if events.finishing_blow { out.finishing_blow = true; }
            if events.hit_player {
                out.hurt = Some(s.pos.map(W::trunc));
                receipt_add!(9, 1);
            }
            if events.drop {
                // Rand_ZeroOne() * 16.
                out.drop = Some((s.pos.map(W::trunc), (self.random.zero_one() >> 19) as u8));
                receipt_add!(10, 1);
            }
            if events.kill {
                if !pool.kill_native_enemy(owner) { return Err(Error::Stale); }
                // The end-of-frame Destroy of a killed actor.
                assert!(pool.release_native_enemy_after_destroy(owner));
                self.actors[slot] = None;
            }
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
                    receipt!(13 + i, a.s.pos[1].trunc());
                    receipt!(19 + i, i32::from(a.s.front) | i32::from(a.s.ac) << 1 | i32::from(a.s.oc) << 2);
                    if i == 0 { for k in 0..3 { receipt!(16 + k, a.s.pos[k].trunc()); } }
                    if i == 1 { receipt!(22, a.s.floor().trunc()); receipt!(23, a.s.pos[0].trunc()); for k in 0..3 { receipt!(24 + k, a.s.ceiling()[k].trunc()); } }
                }
                None => {
                    receipt!(1 + i, -1);
                    receipt!(4 + i, -1);
                }
            }
        }
        receipt!(0, alive);
        for &id in &out.sounds[..usize::from(out.sound_count)] {
            receipt_add!(11, 1);
            receipt!(12, i32::from(id));
        }
    }
    }

    ovl! {
    /// `CollisionCheck_ATQuadVsACCyl` for one blade quad: the nearest hit closer than `bound` on the AC cylinder of a
    /// Skulltula that registered one (the body cylinder takes no sword: its damage flags are the ranged weapons).
    pub fn nearest_sword(&self, pool: &ActorSystem, quad: &Quad, bound: Sq) -> Option<SwordHit> {
        let mut distance = bound;
        let mut best = None;
        for actor in self.actors.iter().flatten() {
            let s = &actor.s;
            if !pool.native_enemy_active(s.owner) || !s.hittable() { continue; }
            let (radius, height, shift) = s.ac_cylinder();
            let base = [s.pos[0].trunc(), s.pos[1].trunc() + shift, s.pos[2].trunc()];
            if let Some(d) = cylinder_hit_distance(quad, base, W::units(radius), W::units(height), distance) {
                distance = d;
                best = Some(SwordHit { owner: s.owner, distance: d });
            }
        }
        best
    }
    }
    ovl! {
    /// The AC hit of the winning blade, consumed by the next update: the shield side or the back.
    pub fn register_sword(&mut self, pool: &ActorSystem, hit: SwordHit) -> bool {
        if !pool.native_enemy_active(hit.owner) { return false; }
        let Some(actor) = self.actors.iter_mut().flatten().find(|a| a.s.owner == hit.owner) else { return false; };
        if !actor.s.hittable() { return false; }
        let flags = pool.blade_flags();
        // `EnSt_CheckBodyStickHit`: while the stick burns (`unk_860`) the body cylinder takes it and the legs' do not, so a lit stick
        // hurts from the shield side too (the body hit is the back's, `EnSt_CheckHitBackside`).
        // SAFETY: single-threaded; the items write the burn timer (word 1) every update.
        let lit_stick = flags & crate::sword::DMG_DEKU_STICK != 0 && unsafe { crate::held_items::OOT_ITEMS_STATE[1] } != 0;
        if actor.s.front && !lit_stick {
            // The legs on this side are COL_MATERIAL_METAL with ACELEM_NO_AT_INFO: sparks and a clang, no rebound, and the stick
            // does not count it as a hit (func_80842AC4).
            actor.s.pending = Strike::Front;
            receipt_add!(8, 1);
            crate::sword::Sword::metal_effect(flags & crate::sword::DMG_DEKU_STICK != 0);
            return false;
        } else {
            actor.s.pending = Strike::Back;
            actor.s.pending_damage = crate::sword::skulltula_damage(flags);
            receipt_add!(7, 1);
        }
        true
    }
    }

    ovl! {
    /// The player-side result of this tick's colliders: Link is pushed out of the three OC cylinders (the Skulltula is
    /// immovable) and the touch is queued for its next update.
    pub fn publish_player_contacts(&mut self, pool: &ActorSystem, frame: Frame, player: &mut Player) {
        let Some(body) = frame.body else { return };
        if !body.oc || body.immovable { return; }
        for actor in self.actors.iter_mut().rev().flatten() {
            let s = &mut actor.s;
            if !pool.native_enemy_active(s.owner) || !s.oc { continue; }
            let (radius, height, shift, _) = s.oc_cylinder();
            let mut push = [0i32; 2];
            let mut any = false;
            for i in 0..3 {
                let c = s.oc_position(i);
                if let Some((overlap, distance)) = cylinder_overlap(&body, c, radius, height, shift) {
                    let dx = W::units(body.bottom[0] - c[0]);
                    let dz = W::units(body.bottom[2] - c[2]);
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
                s.oc_hit = true;
            }
        }
    }
    }

    ovl! {
    /// `EnSt_Draw`: the skeleton, scaled 0.04 (1.4 times that for the big one), with the red flash of a hit.
    pub fn draw(&self, pool: &ActorSystem, model: &Skm<'_>, slots: &[crate::vram::TexSlot], pose: &mut Pose,
        cam_r: &Mat3I16, cam_t: [i32; 3], plane: u16) {
        pose.root_scale = 4096;
        for actor in self.actors.iter().flatten() {
            let s = &actor.s;
            if !pool.native_enemy_active(s.owner) { continue; }
            // The original never culls it (update and draw culling are both disabled); one outside the view frustum is not
            // drawn (the far limit is far beyond the fog), which changes nothing visible.
            if !nf::in_culling_volume(nf::view_of(s.pos, cam_r.m, cam_t), plane, W::units(6000), W::units(350), W::units(700)) { continue; }
            // ActorShadow_DrawCircle: shadowScale 14 times the scale over 0.01 (none while it hangs 500 or more above the floor).
            crate::room::fx::queue_actor_shadow(s.pos.map(W::trunc), 14 * s.scale / 10_000, 255);
            if s.trail() != 0 { trail(s, cam_r, cam_t, i32::from(plane)); }
            if let Some(age) = s.blast() { shockwave(s, age, cam_r, cam_t, i32::from(plane)); }
            let rotation = skeleton::rot_y16(s.shape[1]).mul(&skeleton::rot_x16(s.shape[0])).mul(&skeleton::rot_z16(s.shape[2]));
            if !pose.compute_joint_table(model, &s.anim.joints, &rotation) { continue; }
            if s.color_timer != 0 { tint(s); }
            let (n, d) = crate::skel_ratio::lowest(s.scale, 10_000);
            crate::room::set_skel_scale_ratio(n, d);
            let mut origin = s.pos.map(W::trunc);
            origin[1] += s.y_offset.scale(s.scale, 1_000_000).trunc();
            // EnSt_OverrideLimbDraw changes the environment of limb 4's first material.
            let teeth = crate::room::RedRun { limb: 3, vertices: 12, red: s.teeth_red };
            crate::room::render_skeleton_context(model, pose, slots, cam_r, cam_t, origin, true, Some(teeth));
            if s.color_timer != 0 { crate::room::set_skel_tint((128, 128, 128)); }
        }
        crate::room::set_skel_scale_ratio(1, 1);
        pose.root_scale = 4096;
    }
    }
}

ovl! {
/// `EffectSsBlast_SpawnWhiteShockwaveSetScale(floor, 100, 220, 8)`, `age` updates old: `gEffShockwaveTex`'s ring (texels 24 to 31 of
/// 32, 111 of 255 at its brightest, the quad 32 units at scale 400) flat on the floor and 5 units up, its scale growing by 220 and
/// 35 less each update, its alpha falling by 31. Twelve pieces of the soft glow make the ring.
fn shockwave(s: &State, age: i32, camera: &Mat3I16, camera_t: [i32; 3], plane: i32) {
    let scale = 100 + 220 * age - 35 * age * (age - 1) / 2;
    let light = ((255 - 31 * age) * 55 / 255) as u8;
    let mut last: [Option<(i16, i16, i32)>; 2] = [None; 2];
    for k in 0..=12 {
        let angle = (k * 65536 / 12) as i16;
        let next = [24, 31].map(|texel| {
            let radius = scale * texel; // 400ths of a unit
            crate::project_world_point(camera, camera_t, plane, [s.pos[0].trunc() + (radius * (nf::sin_q15(angle) >> 5) / (400 << 10)),
                s.floor().trunc() + 5, s.pos[2].trunc() + (radius * (nf::cos_q15(angle) >> 5) / (400 << 10))])
        });
        if let ([Some(a), Some(b)], [Some(c), Some(d)]) = (last, next) {
            crate::room::fx::push_glow_band(c.2.min(d.2), [(a.0, a.1), (b.0, b.1), (c.0, c.1), (d.0, d.1)], (light, light, light));
        }
        last = next;
    }
}
}
ovl! {
/// `EnSt_CreateBlureEffect`'s trail: a band from 834 to -584 model units up, 834 out, along the turn of the last updates (0x2000 each), closing
/// to its middle and fading from 75 of 255 over 6 updates (`calcMode` 3). It follows the body, where the original's pieces stay put.
fn trail(s: &State, camera: &Mat3I16, camera_t: [i32; 3], plane: i32) {
    // Model units to world units, Q12: the actor's scale, and the collider's 1.4 for the big one.
    let unit = if s.big { s.scale / 174 } else { s.scale / 244 };
    let up = s.pos[1].trunc() + s.y_offset.scale(s.scale, 1_000_000).trunc();
    let mut last: [Option<(i16, i16, i32)>; 2] = [None; 2];
    for age in 0..=s.trail() {
        let angle = s.shape[1].wrapping_sub((age * 0x2000) as i16);
        let reach = 834 * unit >> 12;
        let half = 709 * (6 - age) / 6;
        let next = [125 + half, 125 - half].map(|y| crate::project_world_point(camera, camera_t, plane, [
            s.pos[0].trunc() + (reach * nf::cos_q15(angle) >> 15), up + (y * unit >> 12), s.pos[2].trunc() - (reach * nf::sin_q15(angle) >> 15)]));
        if let ([Some(a), Some(b)], [Some(c), Some(d)]) = (last, next) {
            let light = (38 * (6 - age) / 6) as u8;
            crate::room::fx::push_flat_band(a.2.min(d.2), [(a.0, a.1), (b.0, b.1), (c.0, c.1), (d.0, d.1)], (light, light, light));
        }
        last = next;
    }
}
}
ovl! {
/// Actor_SetColorFilter: the red flash of a hit, fading out over the filter's duration.
fn tint(s: &State) {
    let fade = (i32::from(s.color_timer).min(16) * 7) as u8;
    // A nut's stun is the blue filter (COLORFILTER_COLORFLAG_BLUE), a hit the red one.
    crate::room::set_skel_tint(if s.stun != 0 { (128 - fade, 128 - fade, 255) } else { (255, 128 - fade, 128 - fade) });
}
}
ovl! {
/// Whether Link's body cylinder and an OC cylinder overlap in the ground plane and in height: (overlap, distance).
fn cylinder_overlap(body: &Body, c: [i32; 3], radius: i32, height: i32, shift: i32) -> Option<(W, W)> {
    if radius <= 0 || body.radius <= 0 { return None; }
    let dx = W::units(c[0] - body.bottom[0]);
    let dz = W::units(c[2] - body.bottom[2]);
    let distance = (dx * dx + dz * dz).sqrt();
    let overlap = W::units(radius + i32::from(body.radius)) - distance;
    let bottom = c[1] + shift;
    if overlap < W::ZERO || bottom + height < body.bottom[1] || bottom > body.bottom[1] + i32::from(body.height) { return None; }
    Some((overlap, distance))
}
}
