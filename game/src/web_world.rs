//! The Room 0 floor web (Bg_Ydan_Sp 000F) as a placed actor: identity in the shared pool, a Dyna floor for
//! Link, the original wobble/break/burn state, and the draw. The state machine is `web_floor.rs`; this file
//! is the caller side the decomp's actor class has (`Actor_Init`, `DynaPolyActor`, `Actor_Kill`, `Destroy`).
//! Everything here runs inside the Dungeon owner's code lease; nothing keeps a code or data reference.
use psx_gte::math::Mat3I16;
use crate::{
    actors::{ActorSystem, BackgroundHandle, Entry},
    collision::Col,
    dyna_owners::{ActorOwner, Handle, Owners, Registration},
    dynamic_floor::Transform,
    nf::{S, W},
    prm::Prm,
    save::ActiveSceneFlags,
    vram::TexSlot,
    web_floor::{self, Context, State, WaveSample},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Data, Capacity, Stale }

pub struct World {
    pub owner: BackgroundHandle,
    pub identity: ActorOwner,
    pub state: State,
    pub collision: Handle,
    pub entry: Entry,
}

/// What Link and the weapon are doing; the caller samples it before the web updates.
#[derive(Clone, Copy)]
pub struct Input {
    /// Link's position, Q8 (the Player's own format).
    pub player_q8: [i32; 3],
    /// `DYNA_INTERACT_PLAYER_ON_TOP`: Link's floor this tick is this web's Dyna.
    pub player_on_top: bool,
    pub fall_distance: i32,
    pub moving: bool,
    /// Already gated by ItemHits::burning_stick_at_floor_web for this update.
    pub burning_stick_tip: Option<[W; 3]>,
    pub ac_hit: bool,
}

/// What the tick asks the caller to do besides what this file already did to the pool and the Dyna set.
#[derive(Clone, Copy, Default)]
pub struct Output {
    pub events: web_floor::Events,
    /// The web was destroyed this tick (killed and its Destroy ran): the caller's world is empty.
    pub gone: bool,
}

#[inline(always)]
fn identity(owner: BackgroundHandle) -> ActorOwner {
    ActorOwner { profile: 0x000f, slot: owner.slot, generation: owner.generation }
}

impl World {
    /// `BgYdanSp_Init`. `None` when the original destroyed-switch is already set: the actor kills itself
    /// in Init and never exists (the floor stays a hole).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn init(pool: &mut ActorSystem, dyna: &mut Owners, entry: Entry, room: u8,
        flags: &ActiveSceneFlags, source: &Col) -> Result<Option<Self>, Error> {
        if entry.id != 0x000f || entry.params >> 12 != 0 || entry.rot_x != 0 || entry.rot_z != 0
            || (source.num_verts, source.num_polys, source.num_surface_types) != (16, 22, 1)
            || source.num_water_boxes != 0 { return Err(Error::Data); }
        let destroyed = flags.switch((entry.params & 63) as u8).map_err(|_| Error::Data)?;
        if destroyed { return Ok(None); }
        let state = State::new(entry.params, entry.pos(), room as i8, false).map_err(|_| Error::Data)?;
        let owner = pool.bind_background(entry, room).ok_or(Error::Capacity)?;
        let transform = Transform { pos: entry.pos().map(|v| v * 256), rot: [entry.rot_x, entry.rot_y, entry.rot_z] };
        // Actor scale 0.1: the reciprocal is 10.
        let registration = Registration { actor: identity(owner), previous: transform, current: transform,
            scale: [10; 3], enabled: true, ceiling_enabled: true, carry_position: true };
        let Some(collision) = dyna.register(registration) else {
            pool.release_background_after_destroy(owner);
            return Err(Error::Capacity);
        };
        Ok(Some(Self { owner, identity: identity(owner), state, collision, entry }))
    }

    #[inline(always)]
    fn valid(&self, pool: &ActorSystem, dyna: &Owners) -> bool {
        pool.background_entry(self.owner).map_or(false, |e| e.id == 0x000f && e.params == self.entry.params)
            && dyna.registration(self.collision, self.identity).is_some()
    }

    /// One `BgYdanSp_Update`: the floor action, then the Dyna transform, the switch and the kill/disable
    /// requests it returned. After a kill the actor's `Destroy` runs the same tick (native Actor_Kill then
    /// the end-of-frame Destroy), so the world is handed back empty.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn update(world: &mut Option<Self>, pool: &mut ActorSystem, dyna: &mut Owners,
        flags: &mut ActiveSceneFlags, input: Input) -> Result<Output, Error> {
        let Some(web) = world.as_mut() else { return Ok(Output::default()); };
        if !web.valid(pool, dyna) { return Err(Error::Stale); }
        // Actor.xzDistToPlayer as a length (both coordinates Q8; the square stays in Wide).
        let dx = input.player_q8[0] - web.state.position[0].0;
        let dz = input.player_q8[2] - web.state.position[2].0;
        let distance = crate::nf::Sq(psx_math::Wide::mul(dx, dx).mul_add(dz, dz)).sqrt();
        let prepared = web.state.prepare(Context {
            player_on_top: input.player_on_top,
            fall_distance: input.fall_distance,
            player_distance_xz: distance,
            player_moving: input.moving,
            burning_stick_tip: input.burning_stick_tip,
            ac_hit: input.ac_hit,
        });
        let sample = prepared.wave.map(|request| WaveSample { request, sine: S(crate::fixed::sin(request.angle)) });
        let events = web.state.finish(prepared, sample).map_err(|_| Error::Stale)?;
        // `NA_SE_EV_WEB_BROKEN` as Link's fall breaks it, `NA_SE_EV_WEB_VIBRATION` (asked for every tick) while it sways
        // (BgYdanSp_FloorWebIdle).
        if events.correct_chime { crate::sfx::play_id(0x4802); }
        if events.broken_sound { crate::sfx::play_id(0x2862); }
        if events.vibration_sound { crate::sfx::play_id(0x2861); }
        let transform = Transform { pos: web.state.position.map(|w| w.0),
            rot: [web.entry.rot_x, web.entry.rot_y, web.entry.rot_z] };
        if !dyna.update(web.collision, web.identity, transform) { return Err(Error::Stale); }
        if events.set_destroyed_switch {
            flags.set_switch(web.state.destroyed_switch, true).map_err(|_| Error::Stale)?;
        }
        if events.disable_collision && !dyna.set_enabled(web.collision, web.identity, false) {
            return Err(Error::Stale);
        }
        if events.burn_particle_burst {
            crate::death_fx::burn_floor_web(transform.pos, web.state.home.map(|v| v.0));
        }
        if events.break_particle_burst { crate::death_fx::break_web(transform.pos); }
        let mut gone = false;
        if events.kill {
            // Actor_Kill, then the end-of-frame Destroy: Dyna delete, then the pool slot.
            assert!(pool.kill_background(web.owner));
            assert!(dyna.remove(web.collision, web.identity));
            assert!(pool.release_background_after_destroy(web.owner));
            *world = None;
            gone = true;
        }
        Ok(Output { events, gone })
    }

    /// `BgYdanSp_Destroy` at a scene change or a kit change: Link's copied contacts are cleared by the caller
    /// first; the Dyna delete precedes the pool slot, as in the original.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn destroy(world: &mut Option<Self>, pool: &mut ActorSystem, dyna: &mut Owners) -> Result<(), Error> {
        let Some(web) = world.as_ref() else { return Ok(()); };
        if !web.valid(pool, dyna) { return Err(Error::Stale); }
        let (owner, handle, identity) = (web.owner, web.collision, web.identity);
        assert!(dyna.remove(handle, identity));
        assert!(pool.release_background_after_destroy(owner));
        *world = None;
        Ok(())
    }

    /// `BgYdanSp_Draw`: the floor mesh (translated and Y-scaled with the wobble) and, while it is broken,
    /// eight fragments of the second mesh. `floor_slots`/`fragment_slots` are the models' VRAM textures.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn draw(&self, pool: &ActorSystem, floor: &Prm, floor_slots: &[TexSlot], fragment: &Prm,
        fragment_slots: &[TexSlot], camera: &Mat3I16, camera_t: [i32; 3]) {
        if !pool.background_alive(self.owner) { return; }
        let state = &self.state;
        let yaw = self.entry.rot_y;
        // Actor scale 0.1 in Q12.
        const SCALE: i32 = 410;
        if state.draw_floor() {
            // Base (.1) * Translate(deltaY * 10) cancels the actor's Y displacement at the mesh origin, so the
            // floor mesh's origin stays at home Y; only X/Z follow the actor.
            let origin = [state.position[0].trunc(), state.home[1].trunc(), state.position[2].trunc()];
            let scale_y = (state.floor_scale_y() * S(SCALE)).0;
            crate::room::render_actor_axes(floor, floor_slots, camera, camera_t, origin, yaw, [SCALE, scale_y, SCALE], 0);
        }
        for index in 0..state.broken_fragments() {
            let [pitch, spin] = web_floor::fragment_angles(index);
            let pose = crate::skeleton::euler_zyx((pitch, spin, 0));
            let actor = crate::skeleton::rot_y16(yaw);
            let rotation = camera.mul(&actor).mul(&pose);
            // R_pose * (0, 700, -900) * .1 in actor-local units, then the actor rotation: a world offset.
            let local = [0, 700, -900];
            let offset: [i32; 3] = core::array::from_fn(|axis| {
                let v = (0..3).map(|k| i32::from(pose.m[axis][k]) * local[k]).sum::<i32>();
                v / 4096 / 10
            });
            let rotated: [i32; 3] = core::array::from_fn(|axis| {
                (0..3).map(|k| i32::from(actor.m[axis][k]) * offset[k]).sum::<i32>() / 4096
            });
            let world = [state.position[0].trunc() + rotated[0], state.position[1].trunc() + rotated[1],
                state.position[2].trunc() + rotated[2]];
            let translation: [i32; 3] = core::array::from_fn(|axis| {
                camera_t[axis] + (0..3).map(|k| i32::from(camera.m[axis][k]) * world[k]).sum::<i32>() / 4096
            });
            crate::room::render_actor_axes(fragment, fragment_slots, &rotation, translation, [0; 3], 0,
                [SCALE * 7 / 2, SCALE * 5, SCALE], 0);
        }
    }
}

