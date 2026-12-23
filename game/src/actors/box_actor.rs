//! Original ordinary En_Box payload/lifecycle. No cold asset references live in
//! this state. Collision registration is resident and must be removed before
//! the existing actor-pool handle can be reused.
use crate::{actors::{ActorSystem,BackgroundHandle,Entry,chest},chest_clock};
use crate::{dyna_owners::{ActorOwner, Handle, Owners, Registration},
    dynamic_floor::Transform, save::{ActiveSceneFlags, SaveContext, item_get::{ItemGet, Contract, ChestAnimation}}, skeleton::Skm, collision::Col};

#[derive(Clone, Copy)]
pub struct OfferInput { pub position_q8: [i32; 3], pub shape_yaw: i16 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InitError { Data, Capacity, UnsupportedDrawType(u8) }
pub struct Actor {
    pub owner: BackgroundHandle,
    pub entry: Entry,
    pub state: chest::Chest,
    pub clock: chest_clock::Clock,
    collision: Handle,
    pub position_q8: [i32;3],
    pub world_yaw: i16,
    stick_to_ground: bool,
    pending_open: Option<ChestAnimation>,
    /// Inside the Deku Tree: the chest's solid is a box of the Dyna pool (`dyna_pool::box_of` of its own COL, request
    /// `CHEST_REQUEST`, posted by the room change), and its registration here is disabled, so the room's cooked-COL owner (the floor web) stays free.
    pooled: bool,
}
impl Actor {
    /// Caller validates original object_box skeleton AND gTreasureChestCol
    /// before this transaction. The geometry coordinator must bind that exact
    /// admitted COL to this copied owner before any Player collision pass.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn init(pool: &mut ActorSystem, dyna: &mut Owners, entry: Entry, room: u8,
        flags: &ActiveSceneFlags, model: &Skm<'_>, collision_data: &Col<'_>, pooled: bool) -> Result<Self, InitError> {
        if entry.id != 0x000a || (collision_data.num_verts,collision_data.num_polys,collision_data.num_surface_types)!=(8,12,2) { return Err(InitError::Data); }
        if model.anims().len() < 2 || model.anims()[..2].iter().any(|clip| clip.frame_count == 0)
            || collision_data.num_verts == 0 || collision_data.num_polys == 0 { return Err(InitError::Data); }
        // Big (type 0), boss-key (type 2, drawn as the big chest) and small (type 5, the big chest's skeleton at half the size: `draw`)
        // placements are admitted.
        if !crate::chest_site::admitted(entry.params) { return Err(InitError::UnsupportedDrawType((entry.params >> 12) as u8)); }
        for clip in 0..2 {
            let last = model.anims()[clip].frame_count.saturating_sub(1) as usize;
            if model.frame(clip, 0).map_or(true, |frame| frame.len() < 12)
                || model.frame(clip, last).map_or(true, |frame| frame.len() < 12) { return Err(InitError::Data); }
        }
        let state = chest::Chest::new(entry.params, flags).map_err(|_| InitError::Data)?;
        let mut clock = chest_clock::Clock::closed();
        clock.animation.play_once_speed(model, 0, 6144);
        if state.state() == chest::State::Open { clock.animation.frame = clock.animation.end_frame; }
        let owner = pool.bind_background(entry, room).ok_or(InitError::Capacity)?;
        let transform = Transform { pos: entry.pos().map(|value| value * 256),
            rot: [entry.rot_x, entry.rot_y, 0] };
        // Reciprocal scale: 0.005 is 200, 0.01 is 100.
        let scale = if entry.params >> 12 == 5 { 200 } else { 100 };
        let registration = Registration { actor: Self::identity(owner), previous: transform,
            current: transform, scale: [scale; 3], enabled: !pooled, ceiling_enabled: false, carry_position: false };
        let Some(collision) = dyna.register(registration) else {
            // Roll back only this transaction's handle; never an existing box.
            pool.release_background_after_destroy(owner);
            return Err(InitError::Capacity);
        };
        Ok(Self { owner, entry, state, clock, collision, position_q8: transform.pos,
            world_yaw: entry.rot_y.wrapping_add(i16::MIN), stick_to_ground: true, pending_open: None, pooled })
    }
    /// EnBox_ClipToGround runs once at the beginning of the original actor
    /// update, using a real ray from currentY+1 and excluding this Dyna owner.
    /// None leaves the placement unchanged; it is not a synthetic floor clamp.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn clip_to_ground(&mut self, pool: &ActorSystem, dyna: &mut Owners, floor: Option<i32>) -> bool {
        if !self.stick_to_ground { return true; }
        let Some(mut registration) = self.collision(pool, dyna) else { return false; };
        if let Some(y) = floor { self.position_q8[1] = y * 256; }
        registration.current.pos = self.position_q8;
        if !dyna.update(self.collision, Self::identity(self.owner), registration.current) { return false; }
        self.stick_to_ground = false;
        true
    }
    /// The Player-owned resource checker provides the exact resolved contract
    /// that is ready. The actor accepts only that copied contract and queues a
    /// request; it does not set treasure or run Link's camera/animation here.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn request_open(&mut self, pool: &ActorSystem, dyna: &Owners,
        flow: &mut ItemGet, save: &SaveContext, ready: Contract) -> Result<Contract, chest::Error> {
        if pool.background_entry(self.owner).is_none() || self.collision(pool, dyna).is_none() { return Err(chest::Error::NotReady); }
        let contract = self.state.request_open(self.owner.generation, flow, save, |resolved| *resolved == ready)?;
        self.pending_open = Some(contract.chest_animation);
        Ok(contract)
    }
    /// Actual CHEST callback after Player. Ground is a copied result of the
    /// admitted shared geometry stage, never a profile-owned callback pointer.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn update(&mut self, pool: &ActorSystem, dyna: &mut Owners,
        flags: &mut ActiveSceneFlags, model: &Skm, ground: Option<i32>)
        -> Result<chest_clock::Events, chest::Error> {
        if pool.background_entry(self.owner).is_none() { return Err(chest::Error::NotReady); }
        if !self.clip_to_ground(pool, dyna, ground) { return Err(chest::Error::NotReady); }
        if let Some(presentation) = self.pending_open {
            let mut candidate = self.clock;
            let events = candidate.begin(model, presentation, self.entry.params >> 12 == 5)
                .ok_or(chest::Error::UnavailablePresentation)?;
            if !self.state.consume_open_request(flags)? { return Err(chest::Error::NotReady); }
            self.clock = candidate;
            self.pending_open = None;
            return Ok(events); // WaitOpen changes action but does not tick Open twice.
        }
        if self.state.state() == chest::State::Closed { return Ok(chest_clock::Events::default()); }
        let mut candidate = self.clock;
        let events = candidate.update();
        if !events.animation_finished && !candidate.sample_native_lid(model) {
            return Err(chest::Error::UnavailablePresentation);
        }
        if events.animation_finished && self.state.state() == chest::State::Opening {
            self.state.finish_open_animation()?;
        }
        self.clock = candidate;
        Ok(events)
    }
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn offers(&self, pool: &ActorSystem, dyna: &Owners,
        player: OfferInput) -> bool {
        if pool.background_entry(self.owner).is_none() || self.collision(pool, dyna).is_none() { return false; }
        self.state.offers_at(self.position_q8, self.entry.rot_y, player.position_q8, player.shape_yaw)
    }
    /// Whether the chest's solid is a pool box (its cooked COL is not a scene owner's geometry).
    #[inline(always)]
    pub fn pooled(&self) -> bool { self.pooled }
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn identity(owner: BackgroundHandle) -> ActorOwner {
        ActorOwner { profile: 0x000a, slot: owner.slot, generation: owner.generation }
    }
    /// Numeric draw record and bg identity survive code eviction; no SKM/COL
    /// view is retained by the original actor state.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn geometry_key(&self, pool: &ActorSystem, dyna: &Owners) -> Option<(Handle, ActorOwner)> {
        self.collision(pool,dyna)?;
        Some((self.collision,Self::identity(self.owner)))
    }
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn draw(&self, pool: &ActorSystem, dyna: &Owners, model: &Skm,
        pose: &mut crate::skeleton::Pose, slots: &[crate::vram::TexSlot],
        camera: &psx_gte::math::Mat3I16, translation: [i32;3]) -> bool {
        if self.collision(pool,dyna).is_none() { return false; }
        // ANIMMODE_ONCE is integer sampled; geometry-only cook preserves the
        // original lid/front skeleton ownership and authored shape rotation.
        if !pose.compute_q12(model,self.clock.animation.anim as usize,
            self.clock.pose_frame_q12(),&Transform { pos:self.position_q8,rot:[self.entry.rot_x,self.entry.rot_y,0] }.rotation()) { return false; }
        // EnBox_Init's Actor_SetScale: a small chest is the same skeleton at 0.005, a geometry-only scale (the limb rotations stay orthonormal
        // for the scene rig's lighting).
        let scale=crate::chest_site::kind(self.entry.params).map_or(100,crate::chest_site::scale_percent);
        crate::room::set_skel_scale_ratio(scale,100);
        crate::room::render_chest(model,pose,slots,camera,translation,
            self.position_q8.map(|value|value/256),self.entry.rot_y);
        crate::room::set_skel_scale_ratio(1,1);
        true
    }
    /// DynaPoly_DeleteBgActor precedes actor identity invalidation. A stale
    /// collision token fails closed, so it cannot delete another generation.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn destroy(&mut self, pool: &mut ActorSystem, dyna: &mut Owners) -> bool {
        if !dyna.remove(self.collision, Self::identity(self.owner)) { return false; }
        if self.pooled { crate::dyna_pool::retire_chest(self.entry.pos()); }
        self.pending_open = None;
        pool.release_background_after_destroy(self.owner)
    }
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn collision(&self, pool: &ActorSystem, dyna: &Owners) -> Option<Registration> {
        // Actor_Kill removes Update/Draw, but native bg registration remains
        // until its later admitted Destroy callback deletes it.
        pool.background_entry(self.owner)?;
        dyna.registration(self.collision, Self::identity(self.owner))
    }
}

/// The En_Box of a room ([`crate::chest_site::CHESTS`] at most): every one updates, collides and draws; the chest flow (offer, opening, the item
/// get, the light) works on the current one, the chest nearest Link while no opening runs ([`Chests::select`]).
pub struct Chests { list: [Option<Actor>; crate::chest_site::CHESTS], current: usize }
impl Chests {
    pub const NONE: Self = Self { list: [const { None }; crate::chest_site::CHESTS], current: 0 };
    /// The current chest.
    #[inline(always)]
    pub fn as_ref(&self) -> Option<&Actor> { self.list[self.current].as_ref() }
    #[inline(always)]
    pub fn as_mut(&mut self) -> Option<&mut Actor> { self.list[self.current].as_mut() }
    /// Whether the room has a chest.
    #[inline(always)]
    pub fn is_some(&self) -> bool { self.list.iter().any(Option::is_some) }
    pub fn iter(&self) -> impl Iterator<Item = &Actor> { self.list.iter().flatten() }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Actor> { self.list.iter_mut().flatten() }
    /// Keep a new chest (`false` when the room's chests are all taken).
    pub fn put(&mut self, actor: Actor) -> bool {
        let Some(slot) = self.list.iter_mut().find(|slot| slot.is_none()) else { return false };
        *slot = Some(actor);
        true
    }
    /// Take every chest out, the current one first (their Destroy).
    pub fn take(&mut self) -> Option<Actor> {
        let current = self.list[self.current].take();
        self.current = 0;
        current.or_else(|| self.list.iter_mut().find_map(Option::take))
    }
    /// While `free` (no opening, item get or putaway runs), the current chest becomes the one nearest the player (`position_q8`, xz).
    /// A chest that registers its own COL (a Kokiri house's, not a pool box) has geometry only while it is the current one (the
    /// geometry passes of run_game transform that one), so the others' registrations are disabled: an enabled owner with no view fails
    /// `CollisionSet::new`.
    #[inline(never)]
    #[optimize(size)]
    pub fn select(&mut self, position_q8: [i32; 3], free: bool, dyna: &mut Owners) {
        if free {
            self.pick(position_q8);
        }
        for (index, actor) in self.list.iter().enumerate() {
            if let Some(actor) = actor.as_ref().filter(|actor| !actor.pooled) {
                dyna.set_enabled(actor.collision, Actor::identity(actor.owner), index == self.current);
            }
        }
    }
    #[inline(always)]
    fn pick(&mut self, position_q8: [i32; 3]) {
        let distance = |actor: &Actor| {
            let (dx, dz) = ((position_q8[0] - actor.position_q8[0]) >> 8, (position_q8[2] - actor.position_q8[2]) >> 8);
            dx.unsigned_abs().saturating_add(dz.unsigned_abs())
        };
        if let Some((index, _)) = self.list.iter().enumerate().filter_map(|(i, a)| a.as_ref().map(|a| (i, distance(a)))).min_by_key(|&(_, d)| d) {
            self.current = index;
        }
    }
}
