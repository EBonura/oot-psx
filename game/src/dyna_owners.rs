//! Resident copied DynaPoly identities. This is the original50-entry background
//! actor capacity (bgcheck.h BG_ACTOR_MAX), not an actor-instance pool. Geometry
//! is borrowed only during collision; no cold code/data reference is retained.
use psx_math::Wide;
use crate::dynamic_floor::Transform;

pub const CAPACITY: usize = 50;
pub use crate::actor_owner::ActorOwner;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Handle {
    slot: u8,
    generation: u32,
}
impl Handle {
    /// The handle as two numbers, for owners that keep it in zero-initialised statics (see `dyna_pool`).
    pub const fn parts(self) -> (u8, u32) {
        (self.slot, self.generation)
    }
    pub const fn from_parts(slot: u8, generation: u32) -> Self {
        Self { slot, generation }
    }
}
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Registration {
    pub actor: ActorOwner,
    pub previous: Transform,
    pub current: Transform,
    /// The reciprocal of the actor scale per axis (0.01 is 100): the divisor the Dyna transform uses.
    pub scale: [i32; 3],
    pub enabled: bool,
    pub ceiling_enabled: bool,
    pub carry_position: bool,
}
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Slot {
    generation: u32,
    occupied: u32,
    registration: Registration,
}
impl Slot {
    pub const EMPTY: Self = Self {
        generation: 0,
        occupied: 0,
        registration: Registration {
            actor: ActorOwner {
                profile: 0,
                slot: 0,
                generation: 0,
            },
            previous: Transform {
                pos: [0; 3],
                rot: [0; 3],
            },
            current: Transform {
                pos: [0; 3],
                rot: [0; 3],
            },
            scale: [0; 3],
            enabled: false,
            ceiling_enabled: false,
            carry_position: false,
        },
    };
}
/// Scene-owned fixed arena backing; never a3600-byte resident static. Admission
/// must reserve this original capacity before any dependent asset/CD staging.
/// The resident owner contains only a scoped borrow and numeric generation.
pub struct Owners<'a> {
    slots: &'a mut [Slot; CAPACITY],
    next_generation: u32,
}
impl<'a> Owners<'a> {
    pub fn new(slots: &'a mut [Slot; CAPACITY], retained_generation: u32) -> Self {
        slots.fill(Slot::EMPTY);
        Self {
            slots,
            next_generation: retained_generation,
        }
    }
    #[inline(always)]
    pub fn register(&mut self, registration: Registration) -> Option<Handle> {
        if registration.actor.generation == 0 {
            return None;
        }
        // One pass: the actor must not be registered yet, and the first free slot is the new one.
        let mut free = None;
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.occupied == 0 {
                if free.is_none() {
                    free = Some(index);
                }
            } else if slot.registration.actor == registration.actor {
                return None;
            }
        }
        let index = free?;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        let generation = self.next_generation;
        self.slots[index] = Slot {
            generation,
            occupied: 1,
            registration,
        };
        Some(Handle {
            slot: index as u8,
            generation,
        })
    }
    #[optimize(size)]
    pub fn registration(&self, handle: Handle, actor: ActorOwner) -> Option<Registration> {
        let slot = self.slots.get(handle.slot as usize)?;
        if handle.generation == 0 || slot.generation != handle.generation {
            return None;
        }
        // `then`, not `then_some`: the copy must wait for the test (with a profile it is otherwise
        // a memmove call per slot).
        (slot.occupied != 0 && slot.registration.actor == actor).then(|| slot.registration)
    }
    #[optimize(size)]
    pub fn remove(&mut self, handle: Handle, actor: ActorOwner) -> bool {
        if self.registration(handle, actor).is_none() {
            return false;
        }
        self.slots[handle.slot as usize].occupied = 0;
        true
    }
    /// `DynaPoly_DisableCollision`: the registration stays (the actor's Destroy deletes it) but no query sees it.
    pub fn set_enabled(&mut self, handle: Handle, actor: ActorOwner, enabled: bool) -> bool {
        let Some(mut live) = self.registration(handle, actor) else {
            return false;
        };
        live.enabled = enabled;
        self.slots[handle.slot as usize].registration = live;
        true
    }
    #[inline(always)]
    pub fn update(&mut self, handle: Handle, actor: ActorOwner, current: Transform) -> bool {
        let Some(mut live) = self.registration(handle, actor) else {
            return false;
        };
        live.previous = live.current;
        live.current = current;
        self.slots[handle.slot as usize].registration = live;
        true
    }
    /// Native bgId order. The collision coordinator resolves each live owner's
    /// admitted geometry and tests ALL records, retaining selected bgId/poly.
    /// Returning one exclusive geometry pointer instead is not this contract.
    pub fn registrations(&self) -> impl Iterator<Item = (Handle, Registration)> + '_ {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            (slot.occupied != 0).then(|| (
                Handle {
                    slot: index as u8,
                    generation: slot.generation,
                },
                slot.registration,
            ))
        })
    }
}

// Pointer-free records have the same explicit layout on host and MIPS. Full
// native bgActor capacity is3600 arena bytes, not1740 actor-code recovery.
pub const BACKING_BYTES: usize = CAPACITY * core::mem::size_of::<Slot>();
const _: [(); 72] = [(); core::mem::size_of::<Slot>()];
const _: [(); 3600] = [(); BACKING_BYTES];

impl Drop for Owners<'_> {
    fn drop(&mut self) {
        assert!(
            self.slots.iter().all(|slot| slot.occupied == 0),
            "admitted actor Destroy must remove Dyna owners before backing retirement"
        );
    }
}

/// Geometry is already transformed with this exact registration's original
/// scale/rotation. Translation may remain separate. Caller owns the scoped COL
/// storage throughout collision; this record is never stored in Owners.
pub struct Geometry<'a, 'b> {
    pub handle: Handle,
    pub actor: ActorOwner,
    pub collision: &'a crate::collision::Col<'b>,
    pub origin: [i32; 3],
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FloorHit {
    pub handle: Handle,
    pub actor: ActorOwner,
    pub poly: u16,
    pub y: i32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryError {
    MissingGeometry,
    DuplicateGeometry,
    StaleGeometry,
}
impl Owners<'_> {
    /// Native bgId order, all admitted owners, highest actual polygon floor.
    /// Equal heights preserve the earlier bgId; no actor-proximity shortcut.
    /// Missing/duplicate geometry fails admission rather than dropping an owner.
    pub fn nearest_floor(
        &self,
        geometry: Views<'_, '_, '_>,
        probe: [i32; 3],
        static_y: Option<i32>,
        excluded_actor: Option<ActorOwner>,
    ) -> Result<Option<FloorHit>, QueryError> {
        let mut best: Option<FloorHit> = None;
        let mut highest = static_y.unwrap_or(crate::collision::BGCHECK_Y_MIN);
        for (handle, live) in self.registrations() {
            if !live.enabled || excluded_actor == Some(live.actor) {
                continue;
            }
            let mut matches = geometry
                .iter()
                .filter(|view| view.handle == handle && view.actor == live.actor);
            let view = matches.next().ok_or(QueryError::MissingGeometry)?;
            if matches.next().is_some() {
                return Err(QueryError::DuplicateGeometry);
            }
            let local = core::array::from_fn::<_, 3, _>(|axis| probe[axis] - view.origin[axis]);
            if let Some((floor, poly)) = view.collision.entity_floor(local[0], local[1], local[2]) {
                let y = floor + view.origin[1];
                if y > highest {
                    highest = y;
                    best = Some(FloorHit {
                        handle,
                        actor: live.actor,
                        poly,
                        y,
                    });
                }
            }
        }
        Ok(best)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WallHit {
    pub handle: Handle,
    pub actor: ActorOwner,
    pub poly: u16,
    pub position: [i32; 3],
}
impl Owners<'_> {
    /// Resolve every admitted background wall before the single final static
    /// and dynamic floor selection at displaced XZ. Returned poly belongs to
    /// the copied bgId, never the static scene's polygon namespace. `next` and the returned position are Q8.
    pub fn resolve_walls(
        &self,
        geometry: Views<'_, '_, '_>,
        mut next: [i32; 3],
        previous: [i32; 3],
        radius: i32,
        height: i32,
        excluded_actor: Option<ActorOwner>,
    ) -> Result<([i32; 3], Option<WallHit>), QueryError> {
        let mut hit = None;
        for (handle, live) in self.registrations() {
            if !live.enabled || excluded_actor == Some(live.actor) {
                continue;
            }
            let mut matches = geometry
                .iter()
                .filter(|view| view.handle == handle && view.actor == live.actor);
            let view = matches.next().ok_or(QueryError::MissingGeometry)?;
            if matches.next().is_some() {
                return Err(QueryError::DuplicateGeometry);
            }
            let local = core::array::from_fn(|axis| next[axis] - (view.origin[axis] << 8));
            let old = core::array::from_fn(|axis| previous[axis] - view.origin[axis]);
            if let Some((resolved, poly)) = view.collision.sph_vs_wall_q8(local, old, radius, height) {
                next = core::array::from_fn(|axis| resolved[axis] + (view.origin[axis] << 8));
                hit = Some(WallHit {
                    handle,
                    actor: live.actor,
                    poly,
                    position: next.map(|v| v >> 8),
                });
            }
        }
        Ok((next, hit))
    }
    /// Selected standing owner is generation-checked before native transform
    /// carry; ordinary En_Box DynaPolyActor_Init flags0 do not carry Player.
    pub fn carry(&self, contact: FloorHit, position_q8: [i32; 3]) -> Option<[i32; 3]> {
        let live = self.registration(contact.handle, contact.actor)?;
        if !live.enabled {
            return None;
        }
        Some(if live.carry_position {
            live.current.carry_from(&live.previous, position_q8)
        } else {
            position_q8
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CeilingHit {
    pub handle: Handle,
    pub actor: ActorOwner,
    pub poly: u16,
    pub y: i32,
}
impl Owners<'_> {
    pub fn resolve_ceilings(
        &self,
        geometry: Views<'_, '_, '_>,
        mut position: [i32; 3],
        height: i32,
        excluded_actor: Option<ActorOwner>,
    ) -> Result<([i32; 3], Option<CeilingHit>), QueryError> {
        let probe = position;
        let mut selected = None;
        for (handle, live) in self.registrations() {
            if !live.enabled || !live.ceiling_enabled || excluded_actor == Some(live.actor) {
                continue;
            }
            let mut matches = geometry
                .iter()
                .filter(|view| view.handle == handle && view.actor == live.actor);
            let view = matches.next().ok_or(QueryError::MissingGeometry)?;
            if matches.next().is_some() {
                return Err(QueryError::DuplicateGeometry);
            }
            let local = core::array::from_fn(|axis| probe[axis] - view.origin[axis]);
            if let Some((base_y, poly)) = view.collision.entity_ceiling(local, height) {
                let y = base_y + view.origin[1];
                if selected.is_none() || y < position[1] {
                    position[1] = y;
                    selected = Some(CeilingHit {
                        handle,
                        actor: live.actor,
                        poly,
                        y,
                    });
                }
            }
        }
        Ok((position, selected))
    }
}

/// The geometry of one tick: the scene owners' views (`a`: the mouth, the chest, the web) and the puzzle pool's boxes (`b`, `dyna_pool`).
/// Every query walks both, so any number of Dyna owners can be live at once.
#[derive(Clone, Copy)]
pub struct Views<'a, 'b, 'c> {
    pub a: &'a [Geometry<'b, 'c>],
    pub b: &'a [Geometry<'b, 'c>],
}
impl<'a, 'b, 'c> Views<'a, 'b, 'c> {
    pub fn iter(&self) -> ViewIter<'a, 'b, 'c> {
        ViewIter { a: self.a.iter(), b: self.b.iter() }
    }
}

/// The scene owners' views, then the pool's (one concrete iterator: `Chain` instantiated its helpers at every query).
pub struct ViewIter<'a, 'b, 'c> {
    a: core::slice::Iter<'a, Geometry<'b, 'c>>,
    b: core::slice::Iter<'a, Geometry<'b, 'c>>,
}
impl<'a, 'b, 'c> Iterator for ViewIter<'a, 'b, 'c> {
    type Item = &'a Geometry<'b, 'c>;
    fn next(&mut self) -> Option<Self::Item> {
        match self.a.next() {
            Some(view) => Some(view),
            None => self.b.next(),
        }
    }
}

/// A validated, temporary loan for ONE Player tick. Numeric registrations are
/// retained; every collision view is borrowed only while the owning scene code
/// and transformed-COL storage remain admitted. Construct before any Player
/// state/action/input update, so a missing owner cannot partially execute it.
pub struct CollisionSet<'a, 'slots, 'data> {
    owners: &'a Owners<'slots>,
    geometry: &'a [Geometry<'a, 'data>],
    extra: &'a [Geometry<'a, 'data>],
}
impl<'a, 'slots, 'data> CollisionSet<'a, 'slots, 'data> {
    #[inline(never)]
    #[optimize(size)]
    pub fn new(
        owners: &'a Owners<'slots>,
        geometry: &'a [Geometry<'a, 'data>],
    ) -> Result<Self, QueryError> {
        let extra: &'a [Geometry<'a, 'data>] = crate::dyna_pool::views();
        // The scene owners' views are checked as before; the pool's boxes are registered and viewed together (`dyna_pool`), so they only join the
        // check that every live owner has a view.
        let both = Views { a: geometry, b: extra };
        for (index, view) in geometry.iter().enumerate() {
            if owners.registration(view.handle, view.actor).is_none() {
                return Err(QueryError::StaleGeometry);
            }
            if geometry[..index]
                .iter()
                .any(|previous| previous.handle == view.handle)
            {
                return Err(QueryError::DuplicateGeometry);
            }
        }
        for (handle, live) in owners.registrations() {
            if live.enabled
                && !both
                    .iter()
                    .any(|view| view.handle == handle && view.actor == live.actor)
            {
                return Err(QueryError::MissingGeometry);
            }
        }
        Ok(Self { owners, geometry, extra })
    }
    /// Borrow only from this tick's validated slice. Dynamic polygon IDs must
    /// be queried through their exact bgId/actor, never the static scene COL.
    /// Original attention LOS (checkOneFace) uses the closest camera collision across static
    /// and every validated Dyna owner. Projectile-ignore is checked AFTER that
    /// closest hit, never used as the query exclusion mask. Coordinates here
    /// are world units, as in existing floor/wall queries.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    pub fn attention_line(
        &self,
        static_col: &crate::collision::Col,
        a: [i32; 3],
        b: [i32; 3],
    ) -> Option<AttentionLineHit> {
        let mut best = static_col
            .attention_line_test(a, b)
            .map(|hit| AttentionLineHit {
                owner: None,
                poly: hit.poly,
                position: hit.pos,
                ignored_by_projectiles: static_col.polys()[hit.poly as usize]
                    .ignores(crate::collision::IGNORE_PROJECTILES),
            });
        let mut best_dist = best
            .map(|h| line_distance(a, h.position))
            .unwrap_or(Wide::MAX);
        for (handle, live) in self.owners.registrations() {
            if !live.enabled {
                continue;
            }
            // CollisionSet::new validated the complete set before any query.
            let view = self
                .geometry_for(handle, live.actor)
                .expect("validated Dyna geometry");
            let local_a = core::array::from_fn(|i| a[i] - view.origin[i]);
            let local_b = core::array::from_fn(|i| b[i] - view.origin[i]);
            if let Some(hit) = view.collision.attention_line_test(local_a, local_b) {
                let position = core::array::from_fn(|i| hit.pos[i] + view.origin[i]);
                let dist = line_distance(a, position);
                if dist < best_dist {
                    best_dist = dist;
                    best = Some(AttentionLineHit {
                        owner: Some((handle, live.actor)),
                        poly: hit.poly,
                        position,
                        ignored_by_projectiles: view.collision.polys()[hit.poly as usize]
                            .ignores(crate::collision::IGNORE_PROJECTILES),
                    });
                }
            }
        }
        best
    }
    /// `BgCheck_EntityLineTest1` (walls, one face) over every enabled owner, origin-translated: the hit closest to `a`, in world units,
    /// with its owner's polygon. The scene's own COL is the caller's to test (a climb keeps the closer of the two).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
    pub fn wall_line(&self, a: [i32; 3], b: [i32; 3]) -> Option<WallHit> {
        // The callers' segments are short (a climb's is 70 units), so squared distances fit 32 bits.
        let mut best: Option<(i32, WallHit)> = None;
        for (handle, live) in self.owners.registrations() {
            if !live.enabled {
                continue;
            }
            let Some(view) = self.geometry_for(handle, live.actor) else { continue };
            let local_a = core::array::from_fn(|i| a[i] - view.origin[i]);
            let local_b = core::array::from_fn(|i| b[i] - view.origin[i]);
            if let Some(hit) = view.collision.hold_wall_line_test(local_a, local_b) {
                let position = core::array::from_fn(|i| hit.pos[i] + view.origin[i]);
                let dist = (0..3).map(|i| (position[i] - a[i]).pow(2)).sum::<i32>();
                if best.map_or(true, |(d, _)| dist < d) {
                    best = Some((dist, WallHit { handle, actor: live.actor, poly: hit.poly, position }));
                }
            }
        }
        best.map(|(_, hit)| hit)
    }
    /// Original bgId order from the already validated live geometry loan.
    /// The iterator cannot outlive or mutate this tick's Owners/Geometry set.
    pub fn enabled_geometry(
        &self,
    ) -> impl Iterator<Item = (Handle, Registration, &Geometry<'a, 'data>)> + '_ {
        self.owners
            .registrations()
            .filter(|(_, registration)| registration.enabled)
            .map(move |(handle, registration)| {
                (
                    handle,
                    registration,
                    self.geometry_for(handle, registration.actor)
                        .expect("validated Dyna geometry"),
                )
            })
    }
    fn views(&self) -> Views<'a, 'a, 'data> {
        Views { a: self.geometry, b: self.extra }
    }
    pub fn geometry_for(&self, handle: Handle, actor: ActorOwner) -> Option<&Geometry<'a, 'data>> {
        self.owners.registration(handle, actor)?;
        self.views()
            .iter()
            .find(|view| view.handle == handle && view.actor == actor)
    }
    pub fn walls(
        &self,
        next: [i32; 3],
        previous: [i32; 3],
        radius: i32,
        height: i32,
    ) -> Result<([i32; 3], Option<WallHit>), QueryError> {
        self.owners
            .resolve_walls(self.views(), next, previous, radius, height, None)
    }
    /// Caller supplies the ONE static floor result. Equal Y keeps static,
    /// then earlier dynamic bgId, matching original strict greater-than order.
    pub fn floor(
        &self,
        probe: [i32; 3],
        static_y: Option<i32>,
    ) -> Result<Option<FloorHit>, QueryError> {
        self.owners
            .nearest_floor(self.views(), probe, static_y, None)
    }
    pub fn ceiling(
        &self,
        position: [i32; 3],
        height: i32,
    ) -> Result<([i32; 3], Option<CeilingHit>), QueryError> {
        self.owners
            .resolve_ceilings(self.views(), position, height, None)
    }
    pub fn carry(&self, contact: FloorHit, position_q8: [i32; 3]) -> Option<[i32; 3]> {
        self.owners.carry(contact, position_q8)
    }
}

/// Copied namespace, no COL view escapes an attention query.
#[derive(Clone, Copy)]
pub struct AttentionLineHit {
    pub owner: Option<(Handle, ActorOwner)>,
    pub poly: u16,
    pub position: [i32; 3],
    pub ignored_by_projectiles: bool,
}
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
fn line_distance(a: [i32; 3], b: [i32; 3]) -> Wide {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    Wide::mul(d[0], d[0]).mul_add(d[1], d[1]).mul_add(d[2], d[2])
}
