//! A pool of generated Dyna boxes: the moving and standing solids of a room's puzzles (switch plates, platforms, push blocks, a ladder).
//!
//! Each slot holds an eight-vertex, twelve-polygon COL image in the Dungeon kit's arena (288 bytes per slot).
//! Translation alone changes `Geometry::origin` and the registration used by `Owners::carry`. Only a change
//! in orientation requires rebuilding the geometry.
//!
//! `dyna_owners::CollisionSet::new` appends [`views`] to the scene's own geometry, so every query (the Player's walls, floors and ceilings,
//! the attention and camera lines) sees every live box with no change at its call sites.
//!
//! A box may be turned about y ([`BoxSpec::yaw`]): its image is written turned (`Matrix_RotateY`), so a placement at any yaw (the Deku Tree's
//! actors at -45 degrees) is still one generated image. During Obj_Lift's shake the shared Dyna kernel transforms an unturned box and rebuilds
//! its planes in world coordinates. Other slanted faces beyond the frustum use a cooked
//! COL (the scene owners' path); a room has at most [`SLOTS`] boxes; a box has two surface types (`flat`: its top and bottom, `side`: its four sides).
//!
//! Owners register in `background_owners` (50 slots, `Owners`); the pool must be released with [`release`] / [`release_all`] before a room
//! or scene retires, because `Owners` asserts that nothing is registered when it drops.

use core::mem::MaybeUninit;

use crate::{
    actor_owner::ActorOwner,
    collision::{Col, SurfaceType},
    dyna_owners::{Geometry, Handle, Owners, Registration},
    dynamic_floor::Transform,
};

/// Boxes a room can have.
pub const SLOTS: usize = 6;
/// Words of one box's COL image: 16 B header, 8 vertices, 12 polygons, 2 surface types and the 4 B tail are 276 B.
const WORDS: usize = 72;
const IMAGE_BYTES: usize = 276;

/// Words of the COL images of every slot (the Dungeon kit reserves them in the arena and hands them to [`attach`]).
pub const IMAGE_WORDS: usize = SLOTS * WORDS;

/// A claimed pool slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot(pub u8);

/// What a box is made of: half extents (model units, one per axis) and the two surface types of its faces.
#[derive(Clone, Copy)]
pub struct BoxSpec {
    pub half: [i16; 3],
    /// How far each top edge is inset from the bottom edge (a frustum: the four sides slope and are floors when the slope is under 60 degrees:
    /// the switch plate Link walks up); 0 for a box. At most 2000, with `half[1]` at most 1000 (the plane maths is 32 bit).
    pub inset: i16,
    /// Top and bottom faces (`SurfaceType::NONE` is ordinary floor).
    pub flat: SurfaceType,
    /// The four sides (for a push block, wall type 7; for a ladder, the climbable wall type).
    pub side: SurfaceType,
    /// The box's turn about y (binary angle, `shape.rot.y`): x and z of every vertex and normal turn with it; 0 keeps the faces on the axes.
    pub yaw: i16,
}

/// Wall type bits of `SurfaceType::data0` (`SurfaceType_GetWallType`): the surface word of a side that Link can push.
pub const WALL_PUSH: SurfaceType = SurfaceType { data0: 7 << 21, data1: 0 };

#[derive(Clone, Copy)]
struct Entry {
    used: bool,
    /// [`set_box`] has written the COL.
    boxed: bool,
    enabled: bool,
    actor_profile: u16,
    actor_slot: u8,
    actor_generation: u32,
    handle_slot: u8,
    handle_generation: u32,
    origin: [i32; 3],
}

impl Entry {
    const ZERO: Self = Self {
        used: false,
        boxed: false,
        enabled: false,
        actor_profile: 0,
        actor_slot: 0,
        actor_generation: 0,
        handle_slot: 0,
        handle_generation: 0,
        origin: [0; 3],
    };
    fn actor(&self) -> ActorOwner {
        ActorOwner { profile: self.actor_profile, slot: self.actor_slot, generation: self.actor_generation }
    }
    fn handle(&self) -> Handle {
        Handle::from_parts(self.handle_slot, self.handle_generation)
    }
}

struct Pool {
    /// The COL images, `SLOTS * WORDS` words of the Dungeon kit's arena (null until a Dungeon kit loads; a released kit leaves it dangling, which is harmless: boxes are only set in a dungeon, whose kit attaches again first).
    images: *mut u32,
    entries: [Entry; SLOTS],
    /// The views of the used slots, compacted (valid up to `count`).
    views: [MaybeUninit<Geometry<'static, 'static>>; SLOTS],
    count: usize,
}

// SAFETY: single-threaded, like every static of the game; zero bytes are a valid `Pool` (the `MaybeUninit`s are never read before they are
// written).
// Not in the resident padding any more: the SDK repin grew the text and the padding went to the statics that need it (see docs/resident-headroom.md).
static mut POOL: Pool = Pool {
    images: core::ptr::null_mut(),
    entries: [Entry::ZERO; SLOTS],
    views: [const { MaybeUninit::uninit() }; SLOTS],
    count: 0,
};

// Views borrow these records. Keeping them outside Pool lets bookkeeping
// take &mut Pool without invalidating the shared collision references.
static mut COLS: [MaybeUninit<Col<'static>>; SLOTS] = [const { MaybeUninit::uninit() }; SLOTS];

#[inline(always)]
fn pool() -> &'static mut Pool {
    // SAFETY: single-threaded; every caller finishes with the reference before the next call.
    unsafe { &mut *core::ptr::addr_of_mut!(POOL) }
}

/// The live boxes' geometry (the used slots, enabled or not: `CollisionSet` skips a disabled owner by its registration).
pub fn views() -> &'static [Geometry<'static, 'static>] {
    // SAFETY: queries share the pool until the next actor update.
    let p = unsafe { &*core::ptr::addr_of!(POOL) };
    // SAFETY: `refresh` initialised `views[..count]`.
    unsafe { core::slice::from_raw_parts(p.views.as_ptr().cast::<Geometry<'static, 'static>>(), p.count) }
}

/// Rebuild the compacted views from the used slots.
#[inline(never)]
#[optimize(size)]
fn refresh(p: &mut Pool) {
    let mut count = 0;
    for i in 0..SLOTS {
        let e = p.entries[i];
        if !e.used || !e.boxed {
            continue;
        }
        // SAFETY: `COLS[i]` was written by the box generator for a used slot; the pool is a static, so the borrow lives for the program.
        let collision: &'static Col<'static> = unsafe { &*COLS[i].as_ptr() };
        p.views[count] = MaybeUninit::new(Geometry { handle: e.handle(), actor: e.actor(), collision, origin: e.origin });
        count += 1;
    }
    p.count = count;
}

/// Take a slot for `actor`'s box and register it (enabled, at the origin). `carry` makes the box carry Link when it moves (a platform).
/// The box has no collision until [`set_box`]. `None` when the pool or `owners` is full.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn claim(owners: &mut Owners<'_>, actor: ActorOwner, carry: bool) -> Option<Slot> {
    let p = pool();
    let index = p.entries.iter().position(|e| !e.used)?;
    let at = Transform { pos: [0; 3], rot: [0; 3] };
    let handle = owners.register(Registration {
        actor,
        previous: at,
        current: at,
        scale: [100; 3],
        enabled: true,
        ceiling_enabled: true,
        carry_position: carry,
    })?;
    let (handle_slot, handle_generation) = handle.parts();
    p.entries[index] = Entry {
        used: true,
        boxed: false,
        enabled: true,
        actor_profile: actor.profile,
        actor_slot: actor.slot,
        actor_generation: actor.generation,
        handle_slot,
        handle_generation,
        origin: [0; 3],
    };
    Some(Slot(index as u8))
}

/// Write the box's COL image (local coordinates around its origin) and make it live. Returns false when a half extent is not positive.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn set_box(slot: Slot, spec: BoxSpec) -> bool {
    let p = pool();
    let i = usize::from(slot.0);
    if i >= SLOTS || !p.entries[i].used || spec.half.iter().any(|&h| h <= 0) || spec.inset < 0 || spec.inset >= spec.half[0].min(spec.half[2]) || spec.half[1] > 1000 || spec.inset > 2000 {
        return false;
    }
    let bytes = {
        let base = p.images;
        if base.is_null() {
            return false;
        }
        // SAFETY: `attach` was given `SLOTS * WORDS` words, 4-aligned; slot `i` owns the `WORDS * 4` bytes at `i * WORDS * 4`.
        unsafe { core::slice::from_raw_parts_mut(base.add(i * WORDS).cast::<u8>(), WORDS * 4) }
    };
    let used = write_box(bytes, spec);
    // SAFETY: the pool is a static; the image outlives every borrow.
    let image: &'static [u8] = unsafe { core::slice::from_raw_parts(bytes.as_ptr(), used) };
    let Some(col) = Col::new_dynamic(image) else { return false };
    // SAFETY: no prior geometry loans survive a shape update.
    unsafe { COLS[i] = MaybeUninit::new(col) };
    p.entries[i].boxed = true;
    refresh(p);
    true
}

/// Move the box to `origin` (world units): its views and its registration's transform (the previous one is kept for the carry).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn move_to(owners: &mut Owners<'_>, slot: Slot, origin: [i32; 3]) -> bool {
    place(owners, slot, origin, Transform { pos: origin.map(|v| v * 256), rot: [0; 3] })
}

/// Transformed vertices already include the translation. Carry still needs the full pose.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn place(owners: &mut Owners<'_>, slot: Slot, origin: [i32; 3], current: Transform) -> bool {
    let p = pool();
    let i = usize::from(slot.0);
    if i >= SLOTS || !p.entries[i].used {
        return false;
    }
    let e = &mut p.entries[i];
    e.origin = origin;
    let ok = owners.update(e.handle(), e.actor(), current);
    refresh(p);
    ok
}

/// `DynaPoly_EnableCollision` / `DisableCollision`.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn set_enabled(owners: &mut Owners<'_>, slot: Slot, enabled: bool) -> bool {
    let p = pool();
    let i = usize::from(slot.0);
    if i >= SLOTS || !p.entries[i].used {
        return false;
    }
    p.entries[i].enabled = enabled;
    owners.set_enabled(p.entries[i].handle(), p.entries[i].actor(), enabled)
}

/// Unregister the box and free its slot.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn release(owners: &mut Owners<'_>, slot: Slot) -> bool {
    let p = pool();
    let i = usize::from(slot.0);
    if i >= SLOTS || !p.entries[i].used {
        return false;
    }
    let ok = owners.remove(p.entries[i].handle(), p.entries[i].actor());
    p.entries[i] = Entry::ZERO;
    refresh(p);
    ok
}

/// Release every box (a room change, a scene exit).
#[inline(never)]
#[optimize(size)]
pub fn release_all(owners: &mut Owners<'_>) {
    clear_requests();
    let p = pool();
    for e in p.entries.iter_mut().filter(|e| e.used) {
        let _ = owners.remove(e.handle(), e.actor());
        *e = Entry::ZERO;
    }
    refresh(p);
}

/// The Deku Tree has two chests with Dyna boxes. Kokiri house chests register
/// their own collision instead (tree_chest_init in main.rs).
const POOLED_CHESTS: usize = 2;

/// Boxes another owner wants (the Room owner's moving platforms, `room_actors`): it writes what it wants of each here, and the Puzzles tick, whose
/// image holds the pool's code, claims, shapes and moves them ([`serve_requests`]). Zeroed with the room (`clear_requests`).
pub const REQUEST_SLOTS: usize = CHEST_REQUEST + POOLED_CHESTS;
/// The first request the Deku Tree's chests use for their collision (`box_actor`), one each: after the Room owner's (room 10's platforms take up
/// to four; with its two chests the room uses all [`SLOTS`]).
pub const CHEST_REQUEST: usize = 4;
#[derive(Clone, Copy)]
pub struct Request {
    pub live: bool,
    pub carry: bool,
    pub claimed: bool,
    pub boxed: bool,
    pub slot: u8,
    pub spec: BoxSpec,
    pub origin: [i32; 3],
}
const NO_REQUEST: Request = Request { live: false, carry: false, claimed: false, boxed: false, slot: 0, spec: BoxSpec { half: [0; 3], inset: 0, flat: SurfaceType::NONE, side: SurfaceType::NONE, yaw: 0 }, origin: [0; 3] };
pub static mut REQUESTS: [Request; REQUEST_SLOTS] = [NO_REQUEST; REQUEST_SLOTS];
pub fn clear_requests() {
    unsafe { *core::ptr::addr_of_mut!(REQUESTS) = [NO_REQUEST; REQUEST_SLOTS]; }
}
/// Ask for box `index`: shaped by `spec`, its centre at `origin`.
pub fn request(index: usize, spec: BoxSpec, origin: [i32; 3], carry: bool) {
    // SAFETY: single-threaded; the requests are plain numbers.
    if let Some(r) = unsafe { (*core::ptr::addr_of_mut!(REQUESTS)).get_mut(index) } {
        r.live = true;
        r.carry = carry;
        r.spec = spec;
        r.origin = origin;
    }
}
/// Give back box `index` (its actor is gone): the next [`serve_requests`] releases it.
pub fn retire_request(index: usize) {
    // SAFETY: single-threaded; the requests are plain numbers.
    if let Some(r) = unsafe { (*core::ptr::addr_of_mut!(REQUESTS)).get_mut(index) } {
        r.live = false;
    }
}
/// The Player phase already leases the collision engine together with Puzzles.
/// Generate the source on the stack so no extra image persists between updates.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn tilt_box(slot: Slot, spec: BoxSpec, pose: Transform) {
    #[repr(align(4))]
    struct Image([u8; IMAGE_BYTES]);
    let mut source = Image([0; IMAGE_BYTES]);
    write_box(&mut source.0, BoxSpec { yaw: 0, ..spec });
    let col = Col::new_dynamic(&source.0).expect("lift box");
    let p = pool();
    let i = usize::from(slot.0);
    // SAFETY: a claimed slot owns WORDS aligned words in the attached kit.
    // The prior frame's geometry loans end before the puzzle update.
    assert!(!p.images.is_null());
    let dst: &'static mut [u32] = unsafe { core::slice::from_raw_parts_mut(p.images.add(i * WORDS), WORDS) };
    let rotation = pose.rotation();
    #[cfg(target_arch = "mips")]
    let result = crate::scene_actors::calls::oot_collision_engine_call_background_transform(
        &col, dst, &rotation, pose.pos, 1, None);
    #[cfg(not(target_arch = "mips"))]
    let result = col.transform_background_vertices_owned(dst, &rotation, pose.pos, 1, None);
    // SAFETY: only this slot changes and the prior loans have ended.
    unsafe { COLS[i] = MaybeUninit::new(result.expect("lift transform")) };
    p.entries[i].boxed = true;
}

/// Claim, shape and move the requested boxes (the Puzzles tick; the boxes were released with the room's Init, so a fresh room claims anew).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn serve_requests(owners: &mut Owners<'_>, lift: Option<(usize, Transform)>) {
    // SAFETY: single-threaded.
    for (index, r) in unsafe { (*core::ptr::addr_of_mut!(REQUESTS)).iter_mut() }.enumerate() {
        if !r.live {
            if r.claimed {
                let _ = release(owners, Slot(r.slot));
                r.claimed = false;
                r.boxed = false;
            }
            continue;
        }
        if !r.claimed {
            let Some(slot) = claim(owners, ActorOwner { profile: 0x50, slot: index as u8, generation: 1 }, r.carry) else { continue };
            r.claimed = true;
            r.slot = slot.0;
        }
        let pose = lift.filter(|&(id, _)| id == index).map(|(_, pose)| pose);
        if let Some(current) = pose {
            if current.rot[0] != 0 || current.rot[2] != 0 {
                tilt_box(Slot(r.slot), r.spec, current);
                // The slot now holds world geometry. Rebuild the local box on reset.
                r.boxed = false;
                let _ = place(owners, Slot(r.slot), [0; 3], current);
                continue;
            }
        }
        if !r.boxed {
            // A chest's box is shaped from its COL first ([`request_chest`]): its half extents, surfaces and the height of its centre.
            if r.spec.half[0] == 0 {
                // SAFETY: single-threaded.
                let (bytes, recip) = unsafe { CHEST_SOURCE[index.saturating_sub(CHEST_REQUEST).min(POOLED_CHESTS - 1)] };
                if let Some((spec, centre)) = bytes.and_then(Col::new_dynamic).and_then(|col| box_of(&col, recip, r.spec.yaw)) {
                    r.spec = spec;
                    r.origin[1] += centre;
                }
            }
            r.boxed = set_box(Slot(r.slot), r.spec);
        }
        if let Some(current) = pose {
            let _ = place(owners, Slot(r.slot), r.origin, current);
        } else {
            let _ = move_to(owners, Slot(r.slot), r.origin);
        }
    }
}

/// The cooked COL bytes and reciprocal scale of each chest box [`request_chest`] asked for (request [`CHEST_REQUEST`] + k).
static mut CHEST_SOURCE: [(Option<&'static [u8]>, i32); POOLED_CHESTS] = [(None, 0); POOLED_CHESTS];

/// Ask for a chest's solid (`box_actor`): the box its own cooked COL makes ([`box_of`] at reciprocal scale `recip`, 200 for a small chest, turned
/// by `yaw`), at the placement `at`, as the first free chest request. The next [`serve_requests`] (the Puzzles tick, whose image holds `box_of`)
/// shapes and claims it. `false` when every chest request is taken.
pub fn request_chest(col: &'static [u8], recip: i32, yaw: i16, at: [i32; 3]) -> bool {
    let Some(k) = (0..POOLED_CHESTS).find(|&k| !requested(CHEST_REQUEST + k)) else { return false };
    // SAFETY: single-threaded; plain numbers and a slice of a kit chunk that outlives the request (the room change retires both).
    unsafe { (*core::ptr::addr_of_mut!(CHEST_SOURCE))[k] = (Some(col), recip) };
    request(CHEST_REQUEST + k, BoxSpec { half: [0; 3], inset: 0, flat: SurfaceType::NONE, side: SurfaceType::NONE, yaw }, at, false);
    true
}

/// Whether any chest wants its box (the Puzzles tick serves it).
pub fn chest_requested() -> bool {
    (0..POOLED_CHESTS).any(|k| requested(CHEST_REQUEST + k))
}

/// Give back the box of the chest placed at `at` (its Destroy): the chest request whose centre stands over that point.
pub fn retire_chest(at: [i32; 3]) {
    // SAFETY: single-threaded; the requests are plain numbers.
    let requests = unsafe { &*core::ptr::addr_of!(REQUESTS) };
    if let Some(k) = (0..POOLED_CHESTS).find(|&k| requests[CHEST_REQUEST + k].live && requests[CHEST_REQUEST + k].origin[0] == at[0] && requests[CHEST_REQUEST + k].origin[2] == at[2]) {
        retire_request(CHEST_REQUEST + k);
    }
}

/// Whether request `index` is live (a box wanted).
pub fn requested(index: usize) -> bool {
    // SAFETY: single-threaded; the requests are plain numbers.
    unsafe { (*core::ptr::addr_of!(REQUESTS)).get(index).is_some_and(|r| r.live) }
}

/// The box a cooked COL that is itself a box (8 vertices) makes at reciprocal scale `recip` (100 is 0.01), turned by `yaw`, and the height of its
/// centre over the actor (world units): the faces' surface types are the COL's (`flat` from an up or down face, `side` from the others). The centre's x
/// and z are taken as the actor's: gTreasureChestCol is centred on x and 10 off on z, a tenth of a unit at its scale. `None` for a COL that is not
/// 8 vertices. In the Puzzles image, with the pool's code ([`serve_requests`] of a [`request_chest`]).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
pub fn box_of(col: &Col<'_>, recip: i32, yaw: i16) -> Option<(BoxSpec, i32)> {
    let verts = col.vertices();
    if verts.len() != 8 {
        return None;
    }
    let (mut lo, mut hi) = ([i32::MAX; 3], [i32::MIN; 3]);
    for v in verts {
        let c = [v.x, v.y, v.z];
        for k in 0..3 {
            lo[k] = lo[k].min(i32::from(c[k]));
            hi[k] = hi[k].max(i32::from(c[k]));
        }
    }
    let mut half = [0i16; 3];
    for k in 0..3 {
        half[k] = ((hi[k] - lo[k] + recip) / (2 * recip)) as i16;
    }
    let (mut flat, mut side) = (0u16, 0u16);
    for p in col.polys() {
        if p.ny != 0 { flat = p.ty } else { side = p.ty }
    }
    let types = col.surface_types();
    let at = |ty: u16| types.get(usize::from(ty)).copied().unwrap_or(SurfaceType::NONE);
    Some((BoxSpec { half, inset: 0, flat: at(flat), side: at(side), yaw }, (lo[1] + hi[1]) / (2 * recip)))
}

/// Boxes in use now (for the journeys).
pub fn used() -> usize {
    // SAFETY: read-only, including when a geometry view is live.
    unsafe { &*core::ptr::addr_of!(POOL) }.entries.iter().filter(|e| e.used).count()
}

// Integer square root (floor) of a 32 bit number: the SDK's exact root. The Newton function this replaced aborted the guest at
// u32::MAX (x + 1 wrapped to 0, then n / 0); every other input is equal (checked over all 2^32 inputs).
use crate::fixed::isqrt_u32 as isqrt;

/// Write the COL image of a box (`COL\x02`, vertices, polygons, surface types, tail) and return its length.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn write_box(bytes: &mut [u8], spec: BoxSpec) -> usize {
    bytes.fill(0);
    bytes[..4].copy_from_slice(b"COL\x02");
    let [hx, hy, hz] = spec.half;
    bytes[4..6].copy_from_slice(&8u16.to_le_bytes());
    bytes[6..8].copy_from_slice(&12u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&(-hy).to_le_bytes());
    bytes[12..14].copy_from_slice(&hy.to_le_bytes());
    bytes[14..16].copy_from_slice(&2u16.to_le_bytes());
    // `Matrix_RotateY`: x' = x cos + z sin, z' = z cos - x sin (Q12, rounded); the plane distances do not change (the box turns about its origin).
    let (sin, cos) = (crate::fixed::sin(spec.yaw), crate::fixed::cos(spec.yaw));
    let turn = |x: i32, z: i32| [((x * cos + z * sin + 2048) >> 12) as i16, ((z * cos - x * sin + 2048) >> 12) as i16];
    // Vertex v: bit 0 is +x, bit 1 +y, bit 2 +z.
    for v in 0..8usize {
        let at = 16 + v * 6;
        // The top vertices (bit 1) are inset on x and z.
        let shrink = if v >> 1 & 1 == 1 { spec.inset } else { 0 };
        let coord = |bit: usize, half: i16| if v >> bit & 1 == 1 { half - shrink } else { -(half - shrink) };
        let [x, z] = turn(i32::from(coord(0, hx)), i32::from(coord(2, hz)));
        bytes[at..at + 2].copy_from_slice(&x.to_le_bytes());
        bytes[at + 2..at + 4].copy_from_slice(&(if v >> 1 & 1 == 1 { hy } else { -hy }).to_le_bytes());
        bytes[at + 4..at + 6].copy_from_slice(&z.to_le_bytes());
    }
    // Triangles (outward, counter-clockwise), the unit axis of each face's normal and its surface type (0 flat, 1 side).
    static FACES: [([u16; 3], [i16; 3], u16); 12] = [
        ([2, 6, 7], [0, 1, 0], 0),
        ([2, 7, 3], [0, 1, 0], 0),
        ([0, 1, 5], [0, -1, 0], 0),
        ([0, 5, 4], [0, -1, 0], 0),
        ([1, 3, 7], [1, 0, 0], 1),
        ([1, 7, 5], [1, 0, 0], 1),
        ([0, 6, 2], [-1, 0, 0], 1),
        ([0, 4, 6], [-1, 0, 0], 1),
        ([4, 5, 7], [0, 0, 1], 1),
        ([4, 7, 6], [0, 0, 1], 1),
        ([0, 2, 3], [0, 0, -1], 1),
        ([0, 3, 1], [0, 0, -1], 1),
    ];
    for (i, (tri, axis, ty)) in FACES.iter().enumerate() {
        let at = 64 + i * 16;
        for (j, v) in [tri[0], tri[1], tri[2], *ty].iter().enumerate() {
            bytes[at + j * 2..at + j * 2 + 2].copy_from_slice(&v.to_le_bytes());
        }
        // The plane `n . p / 32767 + dist = 0`. Top and bottom: dist is -half. A side leans by the inset: its normal is (2 hy, inset) over its length.
        let (normal, dist) = if axis[1] != 0 {
            ([0, axis[1] * 32767, 0], -hy)
        } else {
            let (a, b) = (2 * i32::from(hy), i32::from(spec.inset));
            let len = isqrt((a * a + b * b) as u32) as i32;
            let (side, up) = ((a * 32767 / len) as i16, (b * 32767 / len) as i16);
            let half = if axis[0] != 0 { hx } else { hz };
            let dist = -((i32::from(side) * i32::from(half) - i32::from(up) * i32::from(hy)) / 32767) as i16;
            let [x, z] = turn(i32::from(axis[0] * side), i32::from(axis[2] * side));
            ([x, up, z], dist)
        };
        for (j, v) in [normal[0], normal[1], normal[2], dist].iter().enumerate() {
            bytes[at + 8 + j * 2..at + 10 + j * 2].copy_from_slice(&v.to_le_bytes());
        }
    }
    let surface_at = 64 + 12 * 16;
    for (k, s) in [spec.flat, spec.side].iter().enumerate() {
        bytes[surface_at + k * 8..surface_at + k * 8 + 4].copy_from_slice(&s.data0.to_le_bytes());
        bytes[surface_at + k * 8 + 4..surface_at + k * 8 + 8].copy_from_slice(&s.data1.to_le_bytes());
    }
    // The tail (no bgcam, no exits) is the four zero bytes already there.
    IMAGE_BYTES
}

// Tests: `tools/player-check/examples/dyna_pool_check.rs` (the lib's own test cfg does not build: it still wants the deleted audio.rs).

/// Give the pool its image storage (the Dungeon kit's arena reservation, `IMAGE_WORDS` zeroed words). Every box must be released first.
pub fn attach(words: &'static mut [u32]) {
    assert!(words.len() >= IMAGE_WORDS);
    pool().images = words.as_mut_ptr();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_chest_of_a_room_has_its_own_request() {
        static COL: [u8; 4] = [0; 4];
        clear_requests();
        // Room 10: the Compass chest (0.01) and the small heart chest (0.005), each its own request with its own scale.
        assert!(request_chest(&COL, 100, -16384, [-1491, 840, 1]));
        assert!(request_chest(&COL, 200, 0, [-1082, 820, 387]));
        assert!(!request_chest(&COL, 200, 0, [0, 0, 0]), "two chests a room at most");
        assert!(requested(CHEST_REQUEST) && requested(CHEST_REQUEST + 1) && chest_requested());
        // SAFETY: single-threaded test.
        assert_eq!(unsafe { (*core::ptr::addr_of!(CHEST_SOURCE)).map(|s| s.1) }, [100, 200]);
        // The small chest's Destroy gives back its own box only.
        retire_chest([-1082, 820, 387]);
        assert!(requested(CHEST_REQUEST) && !requested(CHEST_REQUEST + 1));
        retire_chest([-1491, 840, 1]);
        assert!(!chest_requested());
        clear_requests();
    }
}

/// Rehearse a stationary push block on the host using the same faces,
/// normals and surface types that a live room registers in the pool.
#[cfg(not(target_arch = "mips"))]
pub fn push_block_image(half: i16) -> [u8; IMAGE_BYTES] {
    assert!((1..=1000).contains(&half));
    let mut image = [0; IMAGE_BYTES];
    let spec = BoxSpec { half: [half; 3], inset: 0, flat: SurfaceType::NONE, side: WALL_PUSH, yaw: 0 };
    write_box(&mut image, spec);
    image
}
