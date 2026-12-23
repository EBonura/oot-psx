//! Zero-copy reader + queries for the **COL** scene-collision format, and the
//! integer ports of OoT's `z_bgcheck.c` static-mesh queries that gameplay uses.
//!
//! COL is the PS1-native static collision mesh emitted by the `tools/`
//! extractor (`tools/oot-extract/src/col.rs`). It is laid out for zero-copy
//! reads on the PS1 (2 MB RAM, no heap, no FPU -- every query here is
//! integer-only):
//!
//! ```text
//!   Header     16 B   magic "COL\x02", counts, min_y, max_y, num_surface_types
//!   Vertex[]   6 B    s16 x,y,z          (padded to a 4-byte boundary)
//!   Poly[]     16 B   u16 v0,v1,v2,type ; s16 nx,ny,nz,dist
//!   WaterBox[] 12 B   s16 x_min,y_surface,z_min,x_length,z_length ; u16 pad
//!   SurfaceType[] 8 B u32 data0, data1  (v2 only; the raw N64 words)
//!   Tail              u16 num_bgcam, u16 num_exits, u16 bgcam[], u16 exit[]
//!                     (then "CAMD", s16 bgcam_data[num_bgcam][9] in blobs cooked with the cameras' bgCamFuncData)
//!                     (then "CAMP", u16 lines, u16 0, {u16 bgcam, u16 count, s16 points[count][3]}[lines]: crawlspace lines)
//! ```
//!
//! `v0` carries the N64 `flags_vIA` bits above the 13-bit index (0x2000
//! `COLPOLY_IGNORE_CAMERA`, 0x4000 `COLPOLY_IGNORE_ENTITY`), `v1` the
//! `flags_vIB` bit 13 (floor conveyor). v1 blobs (magic `COL\x01`) have the
//! flags masked off and no tail; they still parse (empty surface data).
//!
//! All fields are little-endian and 4-byte aligned. The blob passed in must
//! itself be 4-byte aligned (use `include_bytes_aligned!` / the streamed
//! arena) so the array reinterprets below are sound.
//!
//! Plane convention (matches OoT `CollisionPoly`): the unit normal is stored as
//! s16 where `NORM_ONE` (0x7FFF) represents 1.0, and `dist` is the plane offset
//! such that `normal . p / NORM_ONE + dist = 0` for points `p` on the plane.
//! +Y is up.
//!
//! ## Query ports (z_bgcheck.c -> here)
//!
//! | OoT                                        | here                 |
//! |--------------------------------------------|----------------------|
//! | `StaticLookup_AddPoly` classification      | [`PolyClass`]        |
//! | `BgCheck_RaycastDownStaticList`            | [`Col::raycast_down`]|
//! | `BgCheck_SphVsStaticWall` (+`CheckWallImpl`)| [`Col::sph_vs_wall`] |
//! | `BgCheck_CheckLineAgainstSSList`/`LineVsPoly`| [`Col::line_test`] |
//! | `SurfaceType_Get*`                         | [`Col::surface`] etc |
//!
//! OoT walks a spatial subdivision; the scene here is small enough (Kokiri:
//! 1692 polys) that every query scans the whole list with cheap rejects.

#![allow(dead_code)]

use core::mem::size_of;
use psx_math::Wide;

/// s16 fixed-point value standing for 1.0 in stored normals (`0x7FFF`).
pub const NORM_ONE: i32 = 32767;

/// `COLPOLY_SNORMAL(0.5)`: floors are polys with `ny > 0.5` (z_bgcheck.c
/// `StaticLookup_AddPoly`).
pub const FLOOR_NY: i16 = 16383;
/// `COLPOLY_SNORMAL(-0.8)`: ceilings are `ny < -0.8`; everything between is a
/// wall.
pub const CEILING_NY: i16 = -26214;

/// `BGCHECK_Y_MIN`: the "no floor" height OoT's raycasts return.
pub const BGCHECK_Y_MIN: i32 = -32000;

/// `COLPOLY_IGNORE_CAMERA` (bit 13 of `flags_vIA`, kept in `v0`).
pub const IGNORE_CAMERA: u16 = 0x2000;
/// `COLPOLY_IGNORE_ENTITY` (bit 14 of `flags_vIA`, kept in `v0`).
pub const IGNORE_ENTITY: u16 = 0x4000;
/// `COLPOLY_IGNORE_PROJECTILES` (bit 15 of `flags_vIA`, kept in `v0`).
pub const IGNORE_PROJECTILES: u16 = 0x8000;
pub(crate) const VTX_INDEX_MASK: u16 = 0x1FFF;

/// `BgCheck_GetBccFlags` bits (`BGCHECK_CHECK_*`).
pub const CHECK_WALL: u32 = 1 << 0;
pub const CHECK_FLOOR: u32 = 1 << 1;
pub const CHECK_CEILING: u32 = 1 << 2;
pub const CHECK_ONE_FACE: u32 = 1 << 3;
const CHECK_HOLD: u32 = 1 << 4;
pub const CHECK_ALL: u32 = CHECK_WALL | CHECK_FLOOR | CHECK_CEILING;

/// `BGCHECK_RAYCAST_DOWN_CHECK_*` bits.
pub const RAY_FLOORS: u32 = 1 << 0;
pub const RAY_WALLS: u32 = 1 << 1;
pub const RAY_CEILINGS: u32 = 1 << 2;
/// `BGCHECK_RAYCAST_DOWN_CHECK_GROUND_ONLY`: skip walls/ceilings with `ny < 0`.
pub const RAY_GROUND_ONLY: u32 = 1 << 4;
/// EntityRaycastDown6 with chkDist 0. Preserve determinant tolerance.
const RAY_ZERO_MARGIN: u32 = 1 << 5;

/// A collision vertex. Binary-identical to `psx_gte::math::Vec3I16`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub x: i16,
    pub y: i16,
    pub z: i16,
}

/// A collision polygon: three vertex indices (+ the N64 flag bits in `v0`/`v1`),
/// a surface-type index, and the plane (s16 normal + s16 distance).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Poly {
    pub v0: u16,
    pub v1: u16,
    pub v2: u16,
    pub ty: u16,
    pub nx: i16,
    pub ny: i16,
    pub nz: i16,
    pub dist: i16,
}

impl Poly {
    /// `COLPOLY_VTX_CHECK_FLAGS_ANY(flags_vIA, mask)`.
    #[inline]
    pub fn ignores(&self, mask: u16) -> bool {
        self.v0 & mask != 0
    }

    /// Which list OoT's `StaticLookup_AddPoly` would file this poly under.
    #[inline]
    pub fn class(&self) -> PolyClass {
        if self.ny > FLOOR_NY {
            PolyClass::Floor
        } else if self.ny < CEILING_NY {
            PolyClass::Ceiling
        } else {
            PolyClass::Wall
        }
    }
}

/// OoT's three static poly lists.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PolyClass {
    Floor,
    Wall,
    Ceiling,
}

/// An axis-aligned water volume with a flat surface at `y_surface`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WaterBox {
    pub x_min: i16,
    pub y_surface: i16,
    pub z_min: i16,
    pub x_length: i16,
    pub z_length: i16,
    /// `room | disabled << 6 | bgcam << 7` (from the N64 `properties`: room 0x3F is every room; the BgCam index of the water camera).
    pub props: u16,
}

impl WaterBox {
    /// WaterBox_GetSurfaceImpl uses open edges. Keep fractional positions
    /// for bubbles without rounding the player's existing whole-unit probes.
    #[inline(always)]
    pub fn covers<const FRAC: u32>(&self, x: i32, z: i32, room: u8) -> bool {
        let tag = (self.props & 0x3f) as u8;
        let x0 = i32::from(self.x_min) << FRAC;
        let z0 = i32::from(self.z_min) << FRAC;
        (tag == room || tag == 0x3f) && self.props & 0x40 == 0
            && x > x0 && x < x0 + (i32::from(self.x_length) << FRAC)
            && z > z0 && z < z0 + (i32::from(self.z_length) << FRAC)
    }
}

/// One N64 `SurfaceType` (two raw u32 words; `z_bgcheck.c` bit fields).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SurfaceType {
    pub data0: u32,
    pub data1: u32,
}

impl SurfaceType {
    pub const NONE: SurfaceType = SurfaceType { data0: 0, data1: 0 };

    /// `SurfaceType_GetBgCamIndex`.
    #[inline]
    pub fn bgcam_index(&self) -> u32 {
        self.data0 & 0xFF
    }
    /// `SurfaceType_GetExitIndex` (1-based into the scene exit list; 0 = none).
    #[inline]
    pub fn exit_index(&self) -> u32 {
        (self.data0 >> 8) & 0x1F
    }
    /// `SurfaceType_GetFloorType`.
    #[inline]
    pub fn floor_type(&self) -> u32 {
        (self.data0 >> 13) & 0x1F
    }
    /// `SurfaceType_GetWallType` (index into `D_80119D90`).
    #[inline]
    pub fn wall_type(&self) -> u32 {
        (self.data0 >> 21) & 0x1f
    }
    /// `D_80119D90` wall flags of the eight defined wall types; undefined
    /// metadata is `None` and never becomes a climbable type 0.
    #[inline]
    pub fn wall_flags(&self) -> Option<u8> {
        [0u8, 1, 3, 5, 8, 16, 32, 64].get(self.wall_type() as usize).copied()
    }
    /// SurfaceType_GetMaterial. Wall strikes use the material, not the footstep sound.
    #[inline]
    pub fn material(&self) -> u32 {
        self.data1 & 0xF
    }
    /// SurfaceType_GetSfxOffset, including the dirt fallback for invalid materials.
    #[inline]
    pub fn sfx_offset(&self) -> u32 {
        const SOUND: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 10, 0, 15, 9, 0, 0];
        u32::from(SOUND[self.material() as usize])
    }
    /// `SurfaceType_GetFloorEffect`: 1 a steep slope Link slides down (`Player_HandleSlopes`), 2 a fall exit that sets the down respawn.
    #[inline]
    pub fn floor_effect(&self) -> u32 {
        (self.data1 >> 4) & 3
    }
    /// `SurfaceType_GetConveyorSpeed` (0: `CONVEYOR_SPEED_DISABLED`).
    #[inline]
    pub fn conveyor_speed(&self) -> u32 {
        (self.data1 >> 18) & 7
    }
    /// `SurfaceType_GetConveyorDirection`: 0..63, in 64ths of a turn.
    #[inline]
    pub fn conveyor_direction(&self) -> u32 {
        (self.data1 >> 21) & 0x3F
    }
}

/// `COLPOLY_IS_FLOOR_CONVEYOR` (bit 13 of `flags_vIB`, kept in `v1`).
pub const FLOOR_CONVEYOR: u16 = 0x2000;

/// A raycast / line-test hit: the intersection and the poly index.
#[derive(Clone, Copy)]
pub struct Hit {
    pub pos: [i32; 3],
    pub poly: u16,
}

const HEADER_SIZE: usize = 16;

/// Per-poly bounding box, built once per scene by [`Col::new`] so every query
/// can reject a poly on 4-6 compares before touching its vertices. OoT gets the
/// same effect from its `StaticLookup` subdivision.
///
/// Stored in 8 bytes: the exact X and Z low corner, the X and Z extents as a
/// 4-bit mantissa and 4-bit exponent rounded up ([`extent_code`]), and the Y
/// bottom and top on a grid of `1 << BOX_Y_SHIFT` units from `BOX_Y_ORIGIN`
/// (the blob's lowest vertex), rounded outward. The decoded box contains the
/// poly's exact box, so it rejects only polys the exact box rejects. Every query
/// re-tests the exact box wherever its later tests do not already cover it, so
/// results are those of the exact box.
#[derive(Clone, Copy)]
struct Bbox {
    min_x: i16,
    min_z: i16,
    extent_x: u8,
    extent_z: u8,
    low_y: u8,
    high_y: u8,
}

#[cfg(not(target_arch = "mips"))]
const EMPTY_BBOX: Bbox = Bbox { min_x: 0, min_z: 0, extent_x: 0, extent_z: 0, low_y: 0, high_y: 0 };

/// A decoded box in world units (contains the poly's exact box).
#[derive(Clone, Copy)]
struct Bounds {
    min: [i32; 3],
    max: [i32; 3],
}

/// Bits of an extent code's mantissa (the rest is the exponent): 4 covers any i16 span (15 << 15), rounding a width up by under
/// an eighth (exact below 16).
const EXTENT_MANTISSA_BITS: u32 = 4;
const EXTENT_MANTISSA: i32 = (1 << EXTENT_MANTISSA_BITS) - 1;

/// The smallest code whose [`extent_of`] covers `width` (a poly's X or Z span, 0..=65535).
fn extent_code(width: i32) -> u8 {
    let mut exponent = 0;
    while (width + (1 << exponent) - 1) >> exponent > EXTENT_MANTISSA {
        exponent += 1;
    }
    (exponent << EXTENT_MANTISSA_BITS | (width + (1 << exponent) - 1) >> exponent) as u8
}

/// The extent a code stands for: the mantissa (low bits) shifted by the exponent (high bits).
#[inline(always)]
fn extent_of(code: u8) -> i32 {
    ((code as i32) & EXTENT_MANTISSA) << (code >> EXTENT_MANTISSA_BITS)
}

/// The Y grid of the cached boxes ([`Bbox`]): the blob's lowest vertex and the smallest step that numbers its span in a byte.
static mut BOX_Y_ORIGIN: i32 = 0;
static mut BOX_Y_SHIFT: u32 = 0;
/// Tests: decode every box exactly from its vertices (the pre-packing cache) to compare query results against.
#[cfg(test)]
static mut EXACT_BOXES: bool = false;

// The exact reference depends only on the immutable vertices. Build it once
// per scene independently of the PS1 cache, then replay every original probe.
#[cfg(test)]
std::thread_local! {
    static REFERENCE_BOUNDS: std::cell::RefCell<Vec<Bounds>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Bytes of one cached box. The boxes live in the scene table (`loader::scene_table`, reserved below the actor workspace for the
/// scene's class, see `scene_actors::layout::Class::table_bytes`), not in the resident image: they used to be a 28 KB static in the
/// padding in front of the arena. A scene with more polys than its class's table covers still works, through the vertex tests, only
/// slower; `tools/arena-pack-check.rs` fails the pack when a cooked scene exceeds its class's count.
pub const BBOX_BYTES: usize = 8;
/// Polys the Overworld table covers: a multiple of 32 above the biggest overworld scene (Kokiri Forest, 1,692 polys).
pub const OVERWORLD_CACHED_POLYS: usize = 1696;
/// Polys the Tree table covers: a multiple of 32 above the biggest scene (the Deku Tree, 2,321 polys).
pub const TREE_CACHED_POLYS: usize = 2336;
/// The bitset width of a query ([`SET_WORDS`]): the largest scene the lookup grid serves.
const MAX_CACHED_POLYS: usize = TREE_CACHED_POLYS;
const _: () = assert!(BBOX_BYTES == size_of::<Bbox>() && MAX_CACHED_POLYS >= OVERWORLD_CACHED_POLYS);
/// The blob the cache was built for (the cache belongs to the last `Col::new`), where its boxes are, and how many.
static mut BBOX_OWNER: usize = 0;
static mut BBOX_BASE: *const Bbox = core::ptr::null();
/// Boxes the table holds for the owner (the journeys read it: 0 would mean the queries silently run through the vertex tests).
#[no_mangle]
pub static mut OOT_BBOX_N: usize = 0;
/// The last blob a caching parse saw (address, length): the scene table appears and moves with the actor workspace, after the blob
/// was parsed, so the workspace calls [`refresh_cache`] to rebuild the boxes in the table that now exists.
static mut LAST_BLOB: (usize, usize) = (0, 0);
/// The ceiling polys of the cached blob in ascending order: `entity_ceiling` visits only these
/// instead of classifying the whole list every call. `CEIL_N` is `CEIL_NONE` when the blob has more
/// than `CEIL_MAX` (the query then scans everything, as before).
const CEIL_MAX: usize = 192;
const CEIL_NONE: u16 = u16::MAX;
#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
static mut CEIL_LIST: [u16; CEIL_MAX] = [0; CEIL_MAX];
static mut CEIL_N: u16 = CEIL_NONE;

/// The boxes' backing: the scene table below the actor workspace.
#[cfg(target_arch = "mips")]
fn cache_slots() -> &'static mut [Bbox] {
    let words = crate::loader::scene_table();
    // SAFETY: the table is word aligned, `Bbox` is 8 bytes of i16 and u8 (align 2) and the slice covers whole boxes only.
    unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<Bbox>(), words.len() * 4 / BBOX_BYTES) }
}
#[cfg(not(target_arch = "mips"))]
fn cache_slots() -> &'static mut [Bbox] {
    static mut HOST: [Bbox; MAX_CACHED_POLYS] = [EMPTY_BBOX; MAX_CACHED_POLYS];
    // SAFETY: host tests are single-threaded.
    unsafe { &mut *core::ptr::addr_of_mut!(HOST) }
}

/// The scene table is going away or moving (the actor workspace is released or resized): no blob owns a cache any more.
pub fn forget_cache() {
    // SAFETY: single-threaded.
    unsafe {
        BBOX_OWNER = 0;
        OOT_BBOX_N = 0;
        CEIL_N = CEIL_NONE;
    }
}

/// Rebuild the boxes of the last blob a caching parse saw into the scene table that exists now. The blob was parsed before the
/// workspace was reserved or resized (the table did not exist or had the old size); a blob that is gone fails the header checks
/// and leaves the cache empty, and a different one is only a cache that no query owns.
pub fn refresh_cache() {
    forget_cache();
    // SAFETY: single-threaded; the address and length came from a live slice of the arena or a static blob, and `Col::new`
    // checks the magic and every size against the length before it reads any further.
    let (at, len) = unsafe { LAST_BLOB };
    if len != 0 {
        let _ = Col::new(unsafe { core::slice::from_raw_parts(at as *const u8, len) });
    }
}

/// A parsed, borrowed view over a COL blob. Holds no copies; the accessors
/// reinterpret sub-slices of the original bytes.
pub struct Col<'a> {
    bytes: &'a [u8],
    pub num_verts: u16,
    pub num_polys: u16,
    pub num_water_boxes: u16,
    pub num_surface_types: u16,
    pub min_y: i16,
    pub max_y: i16,
    polys_off: usize,
    water_off: usize,
    surf_off: usize,
    num_bgcam: u16,
    num_exits: u16,
    bgcam_off: usize,
    exits_off: usize,
    grid: Option<Grid>,
    /// A moving model's vertex extremes, `[[min, max] of x, of z]`: a query that ends outside them needs none of its polys. A scene has
    /// its grid instead, and the whole range here.
    xz: [[i16; 2]; 2],
}

/// The cook-time XZ lookup grid (see `tools/oot-extract/src/col.rs`
/// `append_grid`): per cell, the ascending indices of the polys whose XZ box
/// (grown by the 1-unit `chkDist`) touches it. OoT's `StaticLookup` plays the
/// same role; without it every query scanned all of Kokiri's 1,692 polys.
#[derive(Clone, Copy)]
struct Grid {
    nx: i32,
    nz: i32,
    min_x: i32,
    min_z: i32,
    shift: u32,
    starts_off: usize,
    entries_off: usize,
}

/// A query's box, tested against the cached [`Bbox`]es: X and Z in world units, Y also as cells of the boxes' Y grid (`low_cell`
/// rounded up, `high_cell` down, so a cell compare decides as the world compare against the decoded box would). Built once per
/// query (and again when the query's box moves), so the per-poly test reads no grid statics.
#[derive(Clone, Copy)]
struct Probe {
    lo: [i32; 3],
    hi: [i32; 3],
    low_cell: i32,
    high_cell: i32,
}

impl Probe {
    /// `lo[1] == i32::MIN` tests nothing against the boxes' tops.
    #[inline]
    fn new(lo: [i32; 3], hi: [i32; 3]) -> Probe {
        // SAFETY: single-threaded.
        let (origin, shift) = unsafe { (BOX_Y_ORIGIN, BOX_Y_SHIFT) };
        let low_cell = if lo[1] == i32::MIN { i32::MIN } else { (lo[1] - origin + (1 << shift) - 1) >> shift };
        Probe { lo, hi, low_cell, high_cell: (hi[1] - origin) >> shift }
    }
}

/// Run `f` with its frames in the scratchpad: the same stack as the room pass, whose bytes hold frames only, so any code may
/// use it. `stack-guard` checks the depth of every linked image.
#[inline(always)]
pub(crate) fn on_scratchpad_stack<R>(f: impl FnOnce() -> R) -> R {
    #[cfg(target_arch = "mips")]
    // SAFETY: nothing but this stack's frames lives in its bytes.
    return unsafe { crate::room::ROOM_STACK::run(f) };
    #[cfg(not(target_arch = "mips"))]
    f()
}

/// [`Col::box_misses`] with the boxes [`Col::own_boxes`] gave.
#[inline(always)]
fn box_misses(boxes: *const Bbox, i: usize, probe: &Probe) -> bool {
    if boxes.is_null() {
        return false;
    }
    // SAFETY: single-threaded; an owned cache covers every poly index (`build_bbox_cache`).
    unsafe {
        #[cfg(test)]
        if EXACT_BOXES {
            let e = REFERENCE_BOUNDS.with_borrow(|bounds| bounds[i]);
            return (0..3).any(|k| probe.hi[k] < e.min[k] || probe.lo[k] > e.max[k]);
        }
        let b = &*boxes.add(i);
        let (x, z) = (b.min_x as i32, b.min_z as i32);
        probe.hi[0] < x
            || probe.lo[0] > x + extent_of(b.extent_x)
            || probe.hi[2] < z
            || probe.lo[2] > z + extent_of(b.extent_z)
            || probe.high_cell < b.low_y as i32
            || probe.low_cell > b.high_y as i32
    }
}

/// [`Col::line_test`]'s running best hit and shortened segment end.
struct LineState {
    a: [i32; 3],
    check: u32,
    ignore: u16,
    best: Option<Hit>,
    best_dist_sq: Wide,
    b_cur: [i32; 3],
    /// The box of `a -> b_cur` grown by the chkDist of 1.
    probe: Probe,
}

impl LineState {
    #[inline]
    fn new(a: &[i32; 3], b: &[i32; 3], check: u32, ignore: u16) -> LineState {
        LineState { a: *a, check, ignore, best: None, best_dist_sq: Wide::MAX, b_cur: *b, probe: segment_probe(a, b) }
    }
}

/// The polys of a line query, ascending: the entries `at..end` of one cell's list or, with `cell` null, the bits of the words
/// `at..end` of a [`PolySet`] (`bits`: what is left of the last word taken).
#[derive(Clone, Copy)]
struct PolyList {
    cell: *const u16,
    set: *const u32,
    at: usize,
    end: usize,
    bits: u32,
}

impl PolyList {
    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        // SAFETY: [`Col::line_test`] made the ranges from a live list or set.
        unsafe {
            if !self.cell.is_null() {
                if self.at >= self.end {
                    return None;
                }
                self.at += 1;
                return Some(*self.cell.add(self.at - 1) as usize);
            }
            while self.bits == 0 {
                if self.at >= self.end {
                    return None;
                }
                self.bits = *self.set.add(self.at);
                self.at += 1;
            }
            let i = ((self.at - 1) << 5) | lowest_bit(self.bits);
            self.bits &= self.bits - 1;
            Some(i)
        }
    }
}

/// The box of the segment `a -> b` grown by the chkDist of 1.
fn segment_probe(a: &[i32; 3], b: &[i32; 3]) -> Probe {
    Probe::new(core::array::from_fn(|k| a[k].min(b[k]) - 1), core::array::from_fn(|k| a[k].max(b[k]) + 1))
}

/// How far (in sphere radii) a wall push-out may move the sphere before
/// [`Col::sph_vs_static_wall`] gives up on the grid lookup and scans every poly.
const WALL_REACH_SLACK_MUL: i32 = 2;

/// Words in a per-query poly bitset (covers `MAX_CACHED_POLYS`).
const SET_WORDS: usize = MAX_CACHED_POLYS / 32;
/// A poly bitset ([`Col::candidates`]): bit `i` of word `i / 32` is poly `i`.
pub type PolySet = [u32; SET_WORDS];

/// The last [`Col::transform_background_vertices_owned`] call: the backing it filled, the parameters it ran with, and
/// checksums of the source content it read and of the bytes it wrote. One entry is enough: the mouth, a box and the web
/// are exclusive room owners, and the table lives in the padding in front of the overlay arena, which is nearly full
/// in the test configurations.
#[derive(Clone, Copy, PartialEq)]
struct BgMemo {
    dst: usize,
    src: usize,
    rotation: [[i16; 3]; 3],
    origin: [i32; 3],
    y_mask: u32,
    content: u32,
    output: u32,
    y_value: i16,
    scale_divisor: u8,
    y_edit: bool,
    /// False in the zeroed table: the entry never matches.
    used: bool,
}

#[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]
static mut BG_MEMO: BgMemo = BgMemo { dst: 0, src: 0, rotation: [[0; 3]; 3], origin: [0; 3], y_mask: 0, content: 0, output: 0, y_value: 0, scale_divisor: 0, y_edit: false, used: false };

impl<'a> Col<'a> {
    /// Parse the header. Returns `None` if the magic is wrong or the blob is
    /// too short / misaligned for the zero-copy array reinterprets.
    pub fn new(bytes: &'a [u8]) -> Option<Col<'a>> { Self::parse(bytes, true) }

    /// The same blob after its bytes were moved to `bytes` (`vram::room_set_settle` packs a scene's collision down after its rooms):
    /// the parse and the boxes cached for it carry over.
    #[optimize(size)]
    pub fn moved(&self, bytes: &'a [u8]) -> Col<'a> {
        let (old, new) = (self.bytes.as_ptr() as usize, bytes.as_ptr() as usize);
        // SAFETY: single-threaded.
        unsafe {
            if BBOX_OWNER == old {
                BBOX_OWNER = new;
            }
            if LAST_BLOB.0 == old {
                LAST_BLOB = (new, bytes.len());
            }
        }
        Col { bytes, ..*self }
    }

    /// Scoped dynamic geometry must not replace the static scene bbox cache.
    pub fn new_dynamic(bytes: &'a [u8]) -> Option<Col<'a>> { Self::parse(bytes, false) }

    #[optimize(size)]
    fn parse(bytes: &'a [u8], cache: bool) -> Option<Col<'a>> {
        if bytes.len() < HEADER_SIZE || bytes.as_ptr() as usize % 4 != 0 {
            return None;
        }
        let v2 = match &bytes[0..4] {
            b"COL\x02" => true,
            b"COL\x01" => false,
            _ => return None,
        };
        let num_verts = u16_at(bytes, 4);
        let num_polys = u16_at(bytes, 6);
        let num_water_boxes = u16_at(bytes, 8);
        let min_y = i16_at(bytes, 10);
        let max_y = i16_at(bytes, 12);
        let num_surface_types = if v2 { u16_at(bytes, 14) } else { 0 };

        let verts_size = (num_verts as usize * size_of::<Vertex>() + 3) & !3;
        let polys_off = HEADER_SIZE + verts_size;
        let water_off = polys_off + num_polys as usize * size_of::<Poly>();
        let surf_off = water_off + num_water_boxes as usize * size_of::<WaterBox>();
        let tail_off = surf_off + num_surface_types as usize * size_of::<SurfaceType>();
        if tail_off > bytes.len() {
            return None;
        }
        let (mut num_bgcam, mut num_exits, mut bgcam_off, mut exits_off) = (0, 0, tail_off, tail_off);
        if v2 && tail_off + 4 <= bytes.len() {
            num_bgcam = u16_at(bytes, tail_off);
            num_exits = u16_at(bytes, tail_off + 2);
            bgcam_off = tail_off + 4;
            exits_off = bgcam_off + num_bgcam as usize * 2;
            if exits_off + num_exits as usize * 2 > bytes.len() {
                return None;
            }
        }

        let grid = parse_grid(bytes, num_polys as usize);
        let mut col = Col {
            xz: [[i16::MIN, i16::MAX]; 2],
            grid,
            bytes,
            num_verts,
            num_polys,
            num_water_boxes,
            num_surface_types,
            min_y,
            max_y,
            polys_off,
            water_off,
            surf_off,
            num_bgcam,
            num_exits,
            bgcam_off,
            exits_off,
        };
        if cache {
            col.build_bbox_cache();
        } else {
            let mut xz = [[i16::MAX, i16::MIN]; 2];
            for v in col.vertices() {
                xz = [[xz[0][0].min(v.x), xz[0][1].max(v.x)], [xz[1][0].min(v.z), xz[1][1].max(v.z)]];
            }
            col.xz = xz;
        }
        Some(col)
    }

    /// Whether the XZ box of `a` and `b`, grown by `margin`, lies clear of a moving model. The queries' own tests keep every contact
    /// within a unit of a poly on the two axes they project to, and on the third within what the plane's rounding moves it; both are
    /// far less than the 8 units added here.
    fn clear_of(&self, a: [i32; 3], b: [i32; 3], margin: i32) -> bool {
        let margin = margin + 8;
        [0, 2].into_iter().zip(self.xz).any(|(k, [low, high])| {
            a[k].max(b[k]) + margin < i32::from(low) || a[k].min(b[k]) - margin > i32::from(high)
        })
    }

    /// Original Dyna vertex/plane transform for scoped Mouth/Box geometry.
    /// The caller leases Player transform root4; no actor owns a second kernel.
    #[inline(never)]
    #[cfg_attr(target_arch="mips", link_section=".overlay.oot_collision_engine.text")]
    pub(crate) fn transform_background_vertices_owned<'b>(&self,words:&'b mut[u32],rotation:&psx_gte::math::Mat3I16,
        origin:[i32;3],scale_divisor:i32,y_edit:Option<(u32,i16)>)->Option<Col<'b>>{
        if self.num_verts>27||self.num_polys>42||self.num_water_boxes!=0||self.num_surface_types>2||self.num_bgcam>1||self.num_exits!=0||scale_divisor<=0{return None;}
        let bytes=unsafe{core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(),words.len()*4)};
        let poly_at=16+(self.num_verts as usize*6+3&!3);
        let surface_at=poly_at+self.num_polys as usize*16;
        let tail_at=surface_at+self.num_surface_types as usize*8;
        let end=tail_at+4+self.num_bgcam as usize*2;if end>bytes.len(){return None;}
        // A static Dyna (the Deku Tree's mouth, a resting box) transforms to the same bytes every tick, and the mouth is
        // transformed three times in one. The result is a pure function of the call's inputs, so a repeat of the same call
        // into the backing that still holds its result is already there. The table keeps the call's exact parameters, a
        // checksum of the source content the transform reads and a checksum of the bytes it wrote; a hit needs all three
        // to agree with what is there now, so a backing that was cleared, reused or rewritten fails it.
        let fnv=|sum:u32,part:&[u8]|{
            let mut hash=psx_pack::WordFnv32::from_state(sum);
            let mut words=part.chunks_exact(4);
            for w in &mut words{hash.push(psx_math::le::read_u32(w,0));}
            for &b in words.remainder(){hash.push(u32::from(b));}
            hash.finish()
        };
        let mut content=0x811C_9DC5u32;
        content=fnv(content,&self.bytes[16..16+self.num_verts as usize*6]);
        content=fnv(content,&self.bytes[poly_at..surface_at]);
        content=fnv(content,&self.bytes[self.surf_off..self.surf_off+self.num_surface_types as usize*8]);
        content=fnv(content,&self.bytes[self.bgcam_off..self.bgcam_off+self.num_bgcam as usize*2]);
        let (y_edit_on,y_mask,y_value)=match y_edit{Some((mask,value))=>(true,mask,value),None=>(false,0,0)};
        // `scale_divisor` is 1 or 100 at every call site; any other value is simply never remembered.
        let mut key=BgMemo{dst:bytes.as_ptr() as usize,src:self.bytes.as_ptr() as usize,rotation:rotation.m,origin,y_mask,content,output:0,y_value,
            scale_divisor:u8::try_from(scale_divisor).unwrap_or(0),y_edit:y_edit_on,used:scale_divisor>0&&scale_divisor<256};
        // SAFETY: single-threaded; the entry is only touched here.
        let memo=unsafe{&mut *core::ptr::addr_of_mut!(BG_MEMO)};
        key.output=memo.output;
        if key.used&&*memo==key&&fnv(0x811C_9DC5,&bytes[..end])==key.output{return Col::new_dynamic(&bytes[..end]);}
        bytes.fill(0);bytes[..4].copy_from_slice(b"COL\x02");
        bytes[4..6].copy_from_slice(&self.num_verts.to_le_bytes());bytes[6..8].copy_from_slice(&self.num_polys.to_le_bytes());bytes[14..16].copy_from_slice(&self.num_surface_types.to_le_bytes());
        let mut vertices=[[0i32;3];27];let mut low=i16::MAX;let mut high=i16::MIN;
        for (i,v) in self.vertices().iter().enumerate(){
            // `y_edit`: the source vertices (bit set in the mask) whose Y the owning actor rewrote this tick
            // (Bg_Ydan_Sp's eight rim vertices); the transform and the plane rebuild see the edited source.
            let y=match y_edit{Some((mask,edit)) if i<32&&mask>>i&1!=0=>edit,_=>v.y};
            let input=[v.x as i32,y as i32,v.z as i32];
            for axis in 0..3 {
                let q8=origin[axis]+crate::wdiv::div_wrap(Wide::mul(rotation.m[axis][0]as i32,input[0]).mul_add(rotation.m[axis][1]as i32,input[1]).mul_add(rotation.m[axis][2]as i32,input[2]).times(256),4096*scale_divisor);
                // BgCheck_Vec3fToVec3s truncates toward zero, including negative world coordinates.
                let value=i16::try_from(q8/256).ok()?;vertices[i][axis]=value as i32;
                let at=16+i*6+axis*2;bytes[at..at+2].copy_from_slice(&value.to_le_bytes());
            }
            low=low.min(vertices[i][1]as i16);high=high.max(vertices[i][1]as i16);
        }
        bytes[10..12].copy_from_slice(&low.to_le_bytes());bytes[12..14].copy_from_slice(&high.to_le_bytes());
        for (i,p) in self.polys().iter().enumerate(){
            let a=*vertices.get((p.v0&VTX_INDEX_MASK)as usize).filter(|_| (p.v0&VTX_INDEX_MASK)<self.num_verts)?;let b=*vertices.get((p.v1&VTX_INDEX_MASK)as usize).filter(|_| (p.v1&VTX_INDEX_MASK)<self.num_verts)?;let c=*vertices.get((p.v2&VTX_INDEX_MASK)as usize).filter(|_| (p.v2&VTX_INDEX_MASK)<self.num_verts)?;
            // Plane normal of the transformed triangle, scaled to 32767 and truncated toward zero.
            let u=core::array::from_fn::<_,3,_>(|j|b[j]-a[j]);let v=core::array::from_fn::<_,3,_>(|j|c[j]-a[j]);
            let cross=[Wide::mul(u[1],v[2]).mul_sub(u[2],v[1]),Wide::mul(u[2],v[0]).mul_sub(u[0],v[2]),Wide::mul(u[0],v[1]).mul_sub(u[1],v[0])];
            // The cross product's length in 1/256 units, so the unit normal keeps its precision.
            let length=Wide::of_u(crate::nf::isqrt64(crate::nf::unsigned((cross[0].mul_w(cross[0])+cross[1].mul_w(cross[1])+cross[2].mul_w(cross[2])).shl_by(16))));if length.is_zero(){return None;}
            let normal=cross.map(|x|crate::wdiv::div_fit(x.times(32767<<8),length)as i16);
            let dist=i16::try_from(-crate::wdiv::div_fit((cross[0].times(a[0])+cross[1].times(a[1])+cross[2].times(a[2])).shl_by(8),length)).ok()?;
            let at=poly_at+i*16;
            for(j,value)in[p.v0,p.v1,p.v2,p.ty].iter().enumerate(){bytes[at+j*2..at+j*2+2].copy_from_slice(&value.to_le_bytes());}
            for(j,value)in[normal[0],normal[1],normal[2],dist].iter().enumerate(){bytes[at+8+j*2..at+10+j*2].copy_from_slice(&value.to_le_bytes());}
        }
        bytes[surface_at..tail_at].copy_from_slice(&self.bytes[self.surf_off..self.surf_off+self.num_surface_types as usize*8]);
        bytes[tail_at..tail_at+2].copy_from_slice(&self.num_bgcam.to_le_bytes());
        bytes[tail_at+4..end].copy_from_slice(&self.bytes[self.bgcam_off..self.bgcam_off+self.num_bgcam as usize*2]);
        key.output=fnv(0x811C_9DC5,&bytes[..end]);
        *memo=key;
        Col::new_dynamic(&bytes[..end])
    }

    /// The poly indices listed in grid cell `(cx, cz)` (clamped into range).
    #[inline]
    fn cell(&self, g: &Grid, cx: i32, cz: i32) -> &'a [u16] {
        let i = (cz.clamp(0, g.nz - 1) * g.nx + cx.clamp(0, g.nx - 1)) as usize;
        let s = u16_at(self.bytes, g.starts_off + i * 2) as usize;
        let e = u16_at(self.bytes, g.starts_off + i * 2 + 2) as usize;
        // SAFETY: parse_grid checked the entry array fits; offsets are 2-aligned.
        unsafe { core::slice::from_raw_parts(self.bytes.as_ptr().add(g.entries_off).cast::<u16>().add(s), e - s) }
    }

    /// The cells under the XZ box `[x0, x1] x [z0, z1]`: first and last column, first and last row (last below first: none, no poly
    /// box reaches outside the grid). `None` (the caller scans everything) when the scene has no grid or more polys than a set holds.
    #[inline(never)] // three callers, one of them on every sphere and line query: resident text
    fn cells_under(&self, x0: i32, x1: i32, z0: i32, z1: i32) -> Option<(Grid, [i32; 4])> {
        let g = self.grid?;
        if self.num_polys as usize > MAX_CACHED_POLYS {
            return None;
        }
        Some((g, [
            ((x0 - g.min_x) >> g.shift).max(0),
            ((x1 - g.min_x) >> g.shift).min(g.nx - 1),
            ((z0 - g.min_z) >> g.shift).max(0),
            ((z1 - g.min_z) >> g.shift).min(g.nz - 1),
        ]))
    }

    /// Set the bits of every poly listed in `cells` ([`Self::cells_under`]) and return the first word with a bit and the word after
    /// the last (0, 0 when there are none).
    fn gather(&self, set: &mut PolySet, g: &Grid, cells: &[i32; 4]) -> (usize, usize) {
        let (mut first, mut end) = (SET_WORDS, 0);
        for cz in cells[2]..=cells[3] {
            for cx in cells[0]..=cells[1] {
                let list = self.cell(g, cx, cz);
                // The lists ascend, so their ends bound the words.
                if let (Some(&low), Some(&high)) = (list.first(), list.last()) {
                    first = first.min((low >> 5) as usize);
                    end = end.max((high >> 5) as usize + 1);
                }
                for &i in list {
                    set[(i >> 5) as usize] |= 1 << (i & 31);
                }
            }
        }
        (first.min(end), end)
    }

    /// Fill the scene table's boxes for this blob. A blob with more polys than the table holds caches nothing (the queries use the vertex
    /// tests), so an owned cache always covers every poly index the grid and the poly loops produce and `bbox` needs no bound.
    fn build_bbox_cache(&self) {
        let polys = self.polys();
        let slots = cache_slots();
        // SAFETY: single-threaded. Remembered even when there is no room yet: the workspace calls rebuild it once the table exists.
        unsafe { LAST_BLOB = (self.bytes.as_ptr() as usize, self.bytes.len()) };
        if polys.len() > slots.len() {
            forget_cache();
            return;
        }
        // The Y grid: the vertices' lowest Y, and the smallest step that numbers their span in a byte.
        let (mut low, mut high) = (i32::MAX, i32::MIN);
        for v in self.vertices() {
            (low, high) = (low.min(v.y as i32), high.max(v.y as i32));
        }
        if low > high {
            (low, high) = (0, 0);
        }
        let mut shift = 0;
        while (high - low) >> shift > 255 {
            shift += 1;
        }
        let round = (1 << shift) - 1;
        let mut ceilings = 0usize;
        for (i, p) in polys.iter().enumerate() {
            if p.class() == PolyClass::Ceiling {
                if ceilings < CEIL_MAX {
                    // SAFETY: single-threaded; in bounds.
                    unsafe { CEIL_LIST[ceilings] = i as u16 };
                }
                ceilings += 1;
            }
            let e = exact_bounds(&self.tri(p));
            slots[i] = Bbox {
                min_x: e.min[0] as i16,
                min_z: e.min[2] as i16,
                extent_x: extent_code(e.max[0] - e.min[0]),
                extent_z: extent_code(e.max[2] - e.min[2]),
                low_y: ((e.min[1] - low) >> shift) as u8,
                high_y: ((e.max[1] - low + round) >> shift) as u8,
            };
        }
        unsafe {
            (BOX_Y_ORIGIN, BOX_Y_SHIFT) = (low, shift);
            CEIL_N = if ceilings <= CEIL_MAX { ceilings as u16 } else { CEIL_NONE };
            BBOX_BASE = slots.as_ptr();
            OOT_BBOX_N = polys.len();
            BBOX_OWNER = self.bytes.as_ptr() as usize;
        }
    }

    /// Whether poly `i`'s cached box misses `probe` (false when this blob owns no boxes). The cached box contains the poly's exact
    /// box; a caller whose later tests do not cover the box re-tests it exactly.
    #[inline(always)]
    fn box_misses(&self, i: usize, probe: &Probe) -> bool {
        box_misses(self.own_boxes(), i, probe)
    }

    /// The box cache when this blob owns it, null otherwise. A query's loop reads it once.
    #[inline]
    fn own_boxes(&self) -> *const Bbox {
        // SAFETY: single-threaded.
        if self.owns_boxes() { unsafe { BBOX_BASE } } else { core::ptr::null() }
    }

    /// Whether this blob owns the box cache.
    #[inline]
    fn owns_boxes(&self) -> bool {
        // SAFETY: single-threaded.
        unsafe { BBOX_OWNER == self.bytes.as_ptr() as usize }
    }

    #[inline]
    pub fn vertices(&self) -> &'a [Vertex] {
        // SAFETY: base is 4-aligned, offset 16 is 4-aligned, Vertex is repr(C)
        // align 2; the count was bounds-checked against bytes.len() in `new`.
        unsafe { reinterpret(self.bytes, HEADER_SIZE, self.num_verts as usize) }
    }

    #[inline]
    pub fn polys(&self) -> &'a [Poly] {
        // SAFETY: polys_off is 4-aligned; Poly is repr(C) align 2; count
        // bounds-checked in `new`.
        unsafe { reinterpret(self.bytes, self.polys_off, self.num_polys as usize) }
    }

    #[inline]
    pub fn water_boxes(&self) -> &'a [WaterBox] {
        // SAFETY: water_off = polys_off + num_polys*16, still 4-aligned.
        unsafe { reinterpret(self.bytes, self.water_off, self.num_water_boxes as usize) }
    }

    #[inline]
    pub fn surface_types(&self) -> &'a [SurfaceType] {
        // SAFETY: surf_off = water_off + n*12, 4-aligned; SurfaceType align 4.
        unsafe { reinterpret(self.bytes, self.surf_off, self.num_surface_types as usize) }
    }

    /// The surface type of a poly (`SurfaceType::NONE` for v1 blobs).
    #[inline(always)]
    pub fn surface(&self, poly: u16) -> SurfaceType {
        let ty = self.polys()[poly as usize].ty as usize;
        self.surface_types().get(ty).copied().unwrap_or(SurfaceType::NONE)
    }

    /// `BgCheck_GetBgCamSetting` for a poly: the `CameraSettingType` of its
    /// `BgCamInfo`, or `None` when the blob carries no camera data.
    #[inline]
    pub fn bgcam_setting(&self, poly: u16) -> Option<u16> {
        self.bgcam_setting_at(self.surface(poly).bgcam_index() as usize)
    }

    /// `Camera_GetBgCamFuncData` for `BgCamInfo` number `idx`: pos (3), rot (3), fov, the timer/flags word and the next one, or `None`
    /// when the blob was cooked without them (or `idx` is past the list). A camera with no position reads as zeros.
    #[inline(always)]
    pub fn bgcam_data(&self, idx: usize) -> Option<[i16; 9]> {
        let tag = self.exits_off + self.num_exits as usize * 2;
        let off = tag + 4 + idx * 18;
        if idx >= self.num_bgcam as usize || self.bytes.get(tag..tag + 4) != Some(&b"CAMD"[..]) || off + 18 > self.bytes.len() {
            return None;
        }
        let mut d = [0i16; 9];
        for (k, v) in d.iter_mut().enumerate() {
            *v = i16_at(self.bytes, off + k * 2);
        }
        Some(d)
    }

    /// `Camera_GetBgCamFuncDataUnderPlayer` for a crawlspace (`Camera_Subj4`): the line's entrance `points[1]` and exit
    /// `points[count - 2]` of `BgCamInfo` number `idx`, or `None` when it has no point list (or the blob was cooked without them).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_camera.text")]
    pub fn crawl_line(&self, idx: u16) -> Option<([i32; 3], [i32; 3])> {
        let mut off = self.exits_off + self.num_exits as usize * 2 + 4 + self.num_bgcam as usize * 18;
        if self.bytes.get(off..off + 4) != Some(&b"CAMP"[..]) {
            return None;
        }
        let lines = u16_at(self.bytes, off + 4);
        off += 8;
        for _ in 0..lines {
            if off + 4 > self.bytes.len() {
                return None;
            }
            let count = u16_at(self.bytes, off + 2) as usize;
            let points = off + 4;
            if u16_at(self.bytes, off) == idx && count >= 3 && points + count * 6 <= self.bytes.len() {
                // Built for size this reader is not inlined and has no section of its own: 188 B of resident text, which the
                // Deku Tree workspace cannot take back into the Camera image (52 B short, d10 and d11).
                let p = |k: usize| [i16_at(self.bytes, points + k * 6) as i32, i16_at(self.bytes, points + k * 6 + 2) as i32, i16_at(self.bytes, points + k * 6 + 4) as i32];
                return Some((p(1), p(count - 2)));
            }
            off = points + count * 6;
        }
        None
    }

    /// The camera setting of `BgCamInfo` number `idx` (a floor poly's, or a water box's: `Camera_UpdateWater`).
    #[inline]
    pub fn bgcam_setting_at(&self, idx: usize) -> Option<u16> {
        if idx < self.num_bgcam as usize {
            Some(u16_at(self.bytes, self.bgcam_off + idx * 2))
        } else {
            None
        }
    }

    /// The entrance index the scene's exit list maps a poly's `exitIndex` to
    /// (`play->exitList[exitIndex - 1]`), or `None` when the poly is no exit.
    #[inline]
    pub fn exit_entrance(&self, poly: u16) -> Option<u16> {
        let idx = self.surface(poly).exit_index() as usize;
        if idx != 0 && idx <= self.num_exits as usize {
            Some(u16_at(self.bytes, self.exits_off + (idx - 1) * 2))
        } else {
            None
        }
    }

    /// `sConveyorYaw` of a floor Link stands on (`Player_ProcessSceneCollision`): `CONVEYOR_DIRECTION_TO_BINANG` of the poly's
    /// direction when its surface has a conveyor speed and the poly is a floor conveyor (`SurfaceType_IsFloorConveyor`); `None`
    /// otherwise (a water conveyor pushes only a swimmer). Every door-less exit of the houses and the shop is one: it points out.
    #[inline]
    pub fn floor_conveyor_yaw(&self, poly: u16) -> Option<i16> {
        let surface = self.surface(poly);
        let floor = self.polys()[poly as usize].v1 & FLOOR_CONVEYOR != 0;
        (surface.conveyor_speed() != 0 && floor).then(|| (surface.conveyor_direction() << 10) as u16 as i16)
    }

    /// A floor point for the scene round-trip probe. It is derived from the
    /// cooked collision instead of baking source-ROM coordinates into the game.
    #[cfg(feature = "scenetest")]
    pub fn exit_probe_point(&self, entrance: u16) -> Option<[i32; 3]> {
        for (i, poly) in self.polys().iter().enumerate() {
            if poly.class() != PolyClass::Floor || self.exit_entrance(i as u16) != Some(entrance) {
                continue;
            }
            let tri = self.tri(poly);
            let x = (tri[0].x as i32 + tri[1].x as i32 + tri[2].x as i32) / 3;
            let z = (tri[0].z as i32 + tri[1].z as i32 + tri[2].z as i32) / 3;
            let y = tri[0].y as i32 + 20;
            if let Some((floor_y, hit)) = self.entity_floor(x, y, z) {
                if self.exit_entrance(hit) == Some(entrance) {
                    return Some([x, floor_y, z]);
                }
            }
        }
        None
    }

    /// Whether the box spanned by `a` and `b`, grown by `margin`, misses poly `p`'s exact box on X, Z or (with `with_y`) Y: the
    /// re-test after the rounded [`Bbox`] where a query's later tests do not cover it. Reads the vertices itself, so the
    /// caller's copy stays in registers.
    #[inline(never)]
    #[optimize(size)]
    fn outside_exact_box(&self, p: &Poly, a: &[i32; 3], b: &[i32; 3], margin: i32, with_y: bool) -> bool {
        let (v, corners) = (self.vertices(), [p.v0 & VTX_INDEX_MASK, p.v1 & VTX_INDEX_MASK, p.v2]);
        for k in 0..3 {
            if k == 1 && !with_y {
                continue;
            }
            let (mut low, mut high) = (i32::MAX, i32::MIN);
            for &corner in &corners {
                // SAFETY: `Vertex` is `repr(C)` of three `i16` (x, y, z).
                let c = unsafe { &*(&v[corner as usize] as *const Vertex).cast::<[i16; 3]>() }[k] as i32;
                (low, high) = (low.min(c), high.max(c));
            }
            if a[k].max(b[k]) + margin < low || a[k].min(b[k]) - margin > high {
                return true;
            }
        }
        false
    }

    #[inline]
    fn tri(&self, p: &Poly) -> [Vertex; 3] {
        let v = self.vertices();
        [
            v[(p.v0 & VTX_INDEX_MASK) as usize],
            v[(p.v1 & VTX_INDEX_MASK) as usize],
            v[p.v2 as usize],
        ]
    }

    /// Unit normal of a poly (Q15 components).
    #[inline]
    pub fn normal(&self, poly: u16) -> [i32; 3] {
        let p = &self.polys()[poly as usize];
        [p.nx as i32, p.ny as i32, p.nz as i32]
    }

    // ── Raycast down ─────────────────────────────────────────────────────────

    /// `BgCheck_RaycastDownStatic`: the highest poly surface directly under
    /// `(x, z)` that lies below `y`, over the lists selected by `flags`
    /// (`RAY_FLOORS` / `RAY_WALLS` / `RAY_CEILINGS`, `RAY_GROUND_ONLY`).
    /// Returns `(surface_y, poly)`; `None` stands for `BGCHECK_Y_MIN`.
    ///
    /// Per poly this is `CollisionPoly_CheckYIntersectApprox1` with the
    /// usual entity `chkDist` of 1.0 (zero for push blocks): the XZ point-in-triangle test with OoT's
    /// determinant slack of 300 (`Math3D_TriChkPointParaYImpl`), then the plane
    /// solve. Polys the ray starts below (all three vertices above `y`) are
    /// skipped, as in `BgCheck_RaycastDownStaticList`.
    pub fn raycast_down(&self, x: i32, y: i32, z: i32, flags: u32, ignore: u16) -> Option<(i32, u16)> {
        // One grid cell holds every poly whose box can contain (x, z), in the
        // scan's ascending order, so the result is the full scan's. Without a grid every poly is visited.
        // One loop for both, so the (inlined) per-poly test exists once.
        let polys = self.polys();
        let cell: Option<&[u16]> = match self.grid {
            Some(g) => {
                let (cx, cz) = ((x - g.min_x) >> g.shift, (z - g.min_z) >> g.shift);
                if x < g.min_x || z < g.min_z || cx >= g.nx || cz >= g.nz {
                    return None;
                }
                Some(self.cell(&g, cx, cz))
            }
            None if self.clear_of([x, y, z], [x, y, z], 0) => return None,
            None => None,
        };
        let count = cell.map_or(polys.len(), |c| c.len());
        let list = cell.map_or(core::ptr::null(), |c| c.as_ptr());
        on_scratchpad_stack(#[inline(always)] move || self.raycast_polys([x, y, z], flags, ignore, list, count))
    }

    /// The loop of [`Self::raycast_down`]: the `count` polys `list` names, or the blob's first `count` when it is null.
    #[inline(never)]
    fn raycast_polys(&self, [x, y, z]: [i32; 3], flags: u32, ignore: u16, list: *const u16, count: usize) -> Option<(i32, u16)> {
        let mut best: Option<(i32, u16)> = None;
        let probe = Probe::new([x - 1, i32::MIN, z - 1], [x + 1, y, z + 1]);
        let (polys, boxes) = (self.polys(), self.own_boxes());
        for k in 0..count {
            // SAFETY: the caller's list holds `count` indices.
            let i = if list.is_null() { k } else { unsafe { *list.add(k) as usize } };
            self.raycast_poly(i, &polys[i], x, y, z, flags, ignore, boxes, &probe, &mut best);
        }
        best
    }

    /// One poly of [`Self::raycast_down`].
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn raycast_poly(
        &self,
        i: usize,
        p: &Poly,
        x: i32,
        y: i32,
        z: i32,
        flags: u32,
        ignore: u16,
        boxes: *const Bbox,
        probe: &Probe,
        best: &mut Option<(i32, u16)>,
    ) {
        {
            let class = p.class();
            let wanted = match class {
                PolyClass::Floor => flags & RAY_FLOORS != 0,
                PolyClass::Wall => flags & RAY_WALLS != 0,
                PolyClass::Ceiling => flags & RAY_CEILINGS != 0,
            };
            if !wanted || p.ignores(ignore) {
                return;
            }
            if class != PolyClass::Floor && flags & RAY_GROUND_ONLY != 0 && p.ny < 0 {
                return;
            }
            if p.ny == 0 {
                return; // IS_ZERO(ny): no Y solve
            }
            // chkDist 1 margin; the ray must start at or above the poly's
            // lowest vertex (RaycastDownStaticList's early-out). Both are
            // repeated exactly below (the vertex Y test and
            // tri_chk_point_para_y's chkDist square), so the rounded box
            // only filters.
            if box_misses(boxes, i, probe) {
                return;
            }
            let t = self.tri(p);
            if y < t[0].y as i32 && y < t[1].y as i32 && y < t[2].y as i32 {
                return;
            }
            if !tri_chk_point_para_y(&t, z, x, 300, i32::from(flags & RAY_ZERO_MARGIN == 0)) {
                return;
            }
            let fy = solve_plane_y(p, x, z);
            if fy < y && best.map_or(true, |(b, _)| fy > b) {
                *best = Some((fy, i as u16));
            }
        }
    }


    /// `BgCheck_EntityRaycastDown5` (Player's floor probe): floors + walls
    /// (ground only). `y` is already the probe height.
    #[inline]
    pub fn entity_floor(&self, x: i32, y: i32, z: i32) -> Option<(i32, u16)> {
        self.raycast_down(x, y, z, RAY_FLOORS | RAY_WALLS | RAY_GROUND_ONLY, IGNORE_ENTITY)
    }

    /// `ObjOshihiki_SetFloors` probes inset corners without the player's
    /// one-unit margin. A corner just past a ledge must not hold the block up.
    #[inline]
    pub fn block_floor(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        self.raycast_down(x, y, z, RAY_FLOORS | RAY_WALLS | RAY_GROUND_ONLY | RAY_ZERO_MARGIN, IGNORE_ENTITY)
            .map(|(height, _)| height)
    }

    /// Native ceiling Y intersection (Approx2: determinant300, one-unit XZ
    /// slack), with strict positive distance/checkHeight bounds. Uses the
    /// transported integer plane precision, as the existing floor query does.
    pub fn entity_ceiling(&self,pos:[i32;3],height:i32)->Option<(i32,u16)>{
        if height<=0{return None;}
        let mut y=pos[1];let mut selected=None;
        let polys=self.polys();
        // Same visit order as the full scan (ascending), over the ceilings alone.
        let listed=unsafe{BBOX_OWNER==(self.bytes.as_ptr() as usize)&&CEIL_N!=CEIL_NONE};
        // A scene with more ceilings than the list holds (the Deku Tree) used to scan every poly. The lookup grid lists,
        // ascending, every poly whose XZ box grown by the 1-unit chkDist touches the cell, and `tri_chk_2d` rejects a
        // point outside that box first, so the cell holds every poly that can pass the test below, in the same order.
        let cell:Option<&[u16]>=if listed{None}else{match self.grid{
            Some(g)=>{
                let (cx,cz)=((pos[0]-g.min_x)>>g.shift,(pos[2]-g.min_z)>>g.shift);
                if pos[0]<g.min_x||pos[2]<g.min_z||cx>=g.nx||cz>=g.nz{return None;}
                Some(self.cell(&g,cx,cz))
            }
            None if self.clear_of(pos,pos,0)=>return None,
            None=>None,
        }};
        let probe=Probe::new([pos[0]-1,i32::MIN,pos[2]-1],[pos[0]+1,i32::from(i16::MAX),pos[2]+1]);
        let count=if listed{unsafe{CEIL_N as usize}}else{cell.map_or(polys.len(),|c|c.len())};
        for k in 0..count{
            let i=if listed{(unsafe{CEIL_LIST[k]}) as usize}else{cell.map_or(k,|c|c[k] as usize)};
            let poly=&polys[i];
            // The XZ test below starts with the exact box and the same margin, so the cached one only filters.
            if poly.class()!=PolyClass::Ceiling||poly.ignores(IGNORE_ENTITY)||self.box_misses(i,&probe){continue;}
            let triangle=self.tri(poly);
            if !tri_chk_point_para_y(&triangle,pos[2],pos[0],300,1){continue;}
            let ceiling=solve_plane_y(poly,pos[0],pos[2]);let distance=ceiling-y;
            if distance>0&&distance<height&&!Wide::mul(distance,poly.ny as i32).is_positive(){
                y=ceiling-height;selected=Some((y,i as u16));
            }
        }
        selected
    }

    /// EnKusa_SnapToFloor uses EntityRaycastDown4 at placementY+30. Its static
    /// flags equal Down5, and it accepts only heights above BGCHECK_Y_MIN.
    pub fn grass_floor(&self, probe: [i32; 3]) -> Option<i32> {
        self.entity_floor(probe[0], probe[1], probe[2])
            .map(|(height, _)| height).filter(|height| *height > BGCHECK_Y_MIN)
    }

    /// `BgCheck_CameraRaycastDown2`: floors + walls, camera-ignore flags honoured.
    #[inline]
    pub fn camera_floor(&self, x: i32, y: i32, z: i32) -> Option<(i32, u16)> {
        self.raycast_down(x, y, z, RAY_FLOORS | RAY_WALLS, IGNORE_CAMERA)
    }

    /// Compatibility wrapper (old API): floor height under `(x, z)` at or below
    /// `y`, floors only.
    pub fn floor_y(&self, x: i32, z: i32, y: i32) -> Option<i32> {
        self.raycast_down(x, y + 1, z, RAY_FLOORS, 0).map(|(fy, _)| fy)
    }

    // ── Sphere vs wall ───────────────────────────────────────────────────────

    /// `BgCheck_CheckWallImpl` (the static-mesh half): tests moving from
    /// `prev` to `next` with a collision sphere of `radius` centred
    /// `check_height` above `next`, and returns the displaced position plus the
    /// wall poly, or `None` when nothing was touched.
    ///
    /// 1. If there is XZ movement (and `check_height + dy >= 5`) a horizontal
    ///    line test at `next.y + check_height` from `prev` to `next` catches
    ///    walls the sphere would tunnel through; a hit puts the position
    ///    `radius` in front of the wall along its XZ normal.
    /// 2. `BgCheck_SphVsStaticWall`: two passes over the wall list, first the
    ///    Z-facing walls (`|nz| / |n_xz| >= 0.4`, tested on the XY projection),
    ///    then the X-facing ones (YZ projection); each hit displaces the point
    ///    by `(radius - planeDist) / |n_xz|` along `(nx, nz)`.
    pub fn sph_vs_wall(
        &self,
        next: [i32; 3],
        prev: [i32; 3],
        radius: i32,
        check_height: i32,
    ) -> Option<([i32; 3], u16)> {
        self.sph_vs_wall_q8(next.map(|v| v << 8), prev, radius, check_height)
            .map(|(p, wall)| ([(p[0] + 128) >> 8, next[1], (p[2] + 128) >> 8], wall))
    }

    /// [`Self::sph_vs_wall`] with `next` and the result in Q8, as the walkers keep their positions: a push-out rounded to whole
    /// units leaves an oblique wall up to 0.7 units beyond the radius, and the next tick finds no wall.
    pub fn sph_vs_wall_q8(
        &self,
        next_q8: [i32; 3],
        prev: [i32; 3],
        radius: i32,
        check_height: i32,
    ) -> Option<([i32; 3], u16)> {
        let next = next_q8.map(|v| v >> 8);
        if self.grid.is_none() && self.clear_of(prev, next, radius) {
            return None;
        }
        let mut result = next_q8;
        let mut wall: Option<u16> = None;
        let dx = next[0] - prev[0];
        let dy = next[1] - prev[1];
        let dz = next[2] - prev[2];

        if (dx != 0 || dz != 0) && check_height + dy >= 5 {
            // The radius exceeds the per-frame move for every on-foot speed, so
            // (as in OoT for that case) only walls are line-tested here.
            let a = [prev[0], next[1] + check_height, prev[2]];
            let b = [next[0], next[1] + check_height, next[2]];
            if let Some(hit) = self.line_test(a, b, CHECK_WALL, IGNORE_ENTITY) {
                let p = &self.polys()[hit.poly as usize];
                let nxz = normal_xz(p);
                if nxz != 0 {
                    // radius / |n_xz| along (nx, nz), back to the front side.
                    let k = (radius << 23) / nxz; // Q8
                    result[0] = (hit.pos[0] << 8) + ((k * p.nx as i32 + (1 << 14)) >> 15);
                    result[2] = (hit.pos[2] << 8) + ((k * p.nz as i32 + (1 << 14)) >> 15);
                    wall = Some(hit.poly);
                }
            }
        }

        let cy = result[1] + (check_height << 8);
        if self.sph_vs_static_wall(&mut result, cy, radius, &mut wall) {
            // (wall already recorded)
        }
        wall.map(|w| (result, w))
    }

    /// `BgCheck_SphVsStaticWall`. `pos` (Q8) is displaced in place (X/Z); `cy` is the
    /// sphere centre height in Q8. Returns true on any contact.
    ///
    /// Only the polys whose XZ box can reach the sphere are visited: the grid
    /// cells under `pos +- (WALL_REACH_SLACK + radius + 1)` list every poly whose
    /// box passes the per-poly box test while `pos` stays within
    /// `WALL_REACH_SLACK` of where it started, visited in the same ascending
    /// order as the full scan. A push-out beyond that slack (never seen on
    /// foot) restarts as the full scan, so the result is the scan's either way.
    fn sph_vs_static_wall(&self, pos: &mut [i32; 3], cy: i32, radius: i32, wall: &mut Option<u16>) -> bool {
        let slack = WALL_REACH_SLACK_MUL * radius;
        let reach = slack + radius + 1;
        // The bbox cache must belong to this blob (the box test is what bounds
        // the polys a position can touch).
        let cells = if self.owns_boxes() {
            self.cells_under((pos[0] >> 8) - reach, (pos[0] >> 8) + reach + 1, (pos[2] >> 8) - reach, (pos[2] >> 8) + reach + 1)
        } else {
            None
        };
        if let Some((g, cells)) = cells {
            let mut set = [0u32; SET_WORDS];
            let (first, end) = self.gather(&mut set, &g, &cells);
            let (start, wall0) = (*pos, *wall);
            if let Some(hit) = self.static_wall_pass(Some((&set, first, end)), pos, cy, radius, wall, Some((start, slack))) {
                return hit;
            }
            *pos = start;
            *wall = wall0;
        }
        self.static_wall_pass(None, pos, cy, radius, wall, None).unwrap_or(false)
    }

    /// Both passes of [`Self::sph_vs_static_wall`] over the polys of a set's words
    /// `first..end` ([`Self::gather`]; all polys when `None`). With a `(start, slack)` guard, returns `None` as soon as
    /// `pos` has been pushed more than `slack` units from `start` on X or Z.
    #[inline(never)]
    fn static_wall_pass(
        &self,
        set: Option<(&PolySet, usize, usize)>,
        pos: &mut [i32; 3],
        cy: i32,
        radius: i32,
        wall: &mut Option<u16>,
        guard: Option<([i32; 3], i32)>,
    ) -> Option<bool> {
        let mut result = false;
        let polys = self.polys();
        let (cy_q8, cy) = (cy, cy >> 8);
        // A push-out is rounded to 1/256 on X and Z, so it can leave the point that far beyond the radius: still in contact.
        let limit = (radius << 8) + 2;
        let probe_at = |pos: &[i32; 3]| {
            Probe::new([(pos[0] - limit) >> 8, i32::MIN, (pos[2] - limit) >> 8], [(pos[0] + limit + 255) >> 8, cy, (pos[2] + limit + 255) >> 8])
        };
        let mut probe = probe_at(pos);
        // Pass 0: Z-facing walls (XY projection); pass 1: X-facing (YZ projection).
        for pass in 0..2 {
            let mut w = set.map_or(0, |(_, first, _)| first); // the word after `bits`
            let mut bits = 0;
            let mut next = 0usize; // next poly of the full scan
            loop {
                let i = match set {
                    Some((set, _, end)) => {
                        while bits == 0 && w < end {
                            bits = set[w];
                            w += 1;
                        }
                        if bits == 0 {
                            break;
                        }
                        let i = ((w - 1) << 5) | lowest_bit(bits);
                        bits &= bits - 1;
                        i
                    }
                    None => {
                        if next >= polys.len() {
                            break;
                        }
                        next += 1;
                        next - 1
                    }
                };
                let p = &polys[i];
                if p.class() != PolyClass::Wall || p.ignores(IGNORE_ENTITY) {
                    continue;
                }
                if self.box_misses(i, &probe) {
                    continue;
                }
                // The box's X and Z margins are repeated exactly below (the pass's axis range with `radius`, the other axis by
                // tri_chk_point_para_* with chkDist 1, which is no wider for any radius of 1 or more); a smaller radius re-tests them.
                if radius < 1 && self.owns_boxes() && self.outside_exact_box(p, &pos.map(|v| v >> 8), &pos.map(|v| v >> 8), radius, false) {
                    continue;
                }
                let t = self.tri(p);
                if cy < t[0].y as i32 && cy < t[1].y as i32 && cy < t[2].y as i32 {
                    continue;
                }
                let point = [pos[0], cy_q8, pos[2]];
                let plane_dist = plane_dist_q8(p, point);
                if plane_dist.abs() > limit {
                    continue;
                }
                let nxz = normal_xz(p);
                if nxz == 0 {
                    continue;
                }
                let major = if pass == 0 { p.nz as i32 } else { p.nx as i32 };
                // temp_f16 = |major| / |n_xz|; reject below 0.4.
                if major.abs() * 5 < nxz * 2 {
                    continue;
                }
                let axis = if pass == 0 { [t[0].z, t[1].z, t[2].z] } else { [t[0].x, t[1].x, t[2].x] };
                let (lo, hi) = min_max3(axis[0] as i32, axis[1] as i32, axis[2] as i32);
                let coord = pos[if pass == 0 { 2 } else { 0 }];
                if coord < (lo << 8) - limit || coord > (hi << 8) + limit {
                    continue;
                }
                let inside = if pass == 0 {
                    tri_chk_point_para_z(&t, pos[0] >> 8, cy, 300, 1)
                } else {
                    tri_chk_point_para_x(&t, cy, pos[2] >> 8, 300, 1)
                };
                if !inside {
                    continue;
                }
                // The plane is crossed `d = -planeDist / n_major` along the axis, so the original's `|d| <= radius / temp_f16` is
                // `|planeDist| <= radius * |n_xz|` and its `d * n_major <= 4` is `planeDist >= -4`.
                if plane_dist.abs() > ((radius * nxz + 127) >> 7) + 2 || plane_dist < -4 << 8 {
                    continue;
                }
                // BgCheck_ComputeWallDisplacement: (radius - planeDist) / |n_xz|
                // along (nx, nz). k in Q8.
                let k = (((radius << 8) - plane_dist) << 15) / nxz;
                pos[0] += (k * p.nx as i32 + (1 << 14)) >> 15;
                pos[2] += (k * p.nz as i32 + (1 << 14)) >> 15;
                probe = probe_at(pos);
                if wall.is_none() {
                    *wall = Some(i as u16);
                }
                result = true;
                if let Some((start, slack)) = guard {
                    if (pos[0] - start[0]).abs() > slack << 8 || (pos[2] - start[2]).abs() > slack << 8 {
                        return None;
                    }
                }
            }
        }
        Some(result)
    }

    // ── Line test ────────────────────────────────────────────────────────────

    /// `BgCheck_CheckLineImpl` over the static mesh: the closest poly (to `a`)
    /// the segment `a -> b` crosses, among the lists selected by `check`
    /// (`CHECK_WALL` / `CHECK_FLOOR` / `CHECK_CEILING`, plus `CHECK_ONE_FACE` to
    /// ignore crossings that exit through a poly's front). Polys flagged with
    /// `ignore` are skipped. Uses the entity/camera `chkDist` of 1.0.
    pub fn line_test(&self, a: [i32; 3], b: [i32; 3], check: u32, ignore: u16) -> Option<Hit> {
        // The cells under the segment's XZ box (chkDist margin) hold every
        // poly the scan's box test could pass; visiting them in ascending
        // index order keeps the scan's tie-breaking and segment shortening.
        let (x0, x1) = (a[0].min(b[0]) - 1, a[0].max(b[0]) + 1);
        let (z0, z1) = (a[2].min(b[2]) - 1, a[2].max(b[2]) + 1);
        let mut set: PolySet;
        let list = match self.cells_under(x0, x1, z0, z1) {
            // One cell: its list is the ascending order already.
            Some((g, [cx, last_x, cz, last_z])) if cx == last_x && cz == last_z => {
                let list = self.cell(&g, cx, cz);
                PolyList { cell: list.as_ptr(), set: core::ptr::null(), at: 0, end: list.len(), bits: 0 }
            }
            Some((g, cells)) => {
                set = [0u32; SET_WORDS];
                let (at, end) = self.gather(&mut set, &g, &cells);
                PolyList { cell: core::ptr::null(), set: set.as_ptr(), at, end, bits: 0 }
            }
            None if self.clear_of(a, b, 0) => return None,
            // A moving model: a few polys and no boxes of its own.
            None => {
                let mut st = LineState::new(&a, &b, check, ignore);
                for (i, p) in self.polys().iter().enumerate() {
                    self.line_poly(i, p, &mut st);
                }
                return st.best;
            }
        };
        let what = (check, ignore, list);
        on_scratchpad_stack(#[inline(always)] || self.line_polys(&a, &b, &what))
    }

    /// The loop of [`Self::line_test`] over the polys `what` lists, with its `check` and `ignore`.
    #[inline(never)]
    fn line_polys(&self, a: &[i32; 3], b: &[i32; 3], what: &(u32, u16, PolyList)) -> Option<Hit> {
        let (check, ignore, mut list) = *what;
        let mut st = LineState::new(a, b, check, ignore);
        let (polys, boxes) = (self.polys(), self.own_boxes());
        while let Some(i) = list.next() {
            // Most of the cells' polys end at the box: tested before the call.
            if !box_misses(boxes, i, &st.probe) {
                self.line_poly(i, &polys[i], &mut st);
            }
        }
        st.best
    }

    /// One poly of [`Self::line_test`] whose box the segment's box (1-unit chkDist margin) touches.
    #[inline(never)]
    fn line_poly(&self, i: usize, p: &Poly, st: &mut LineState) {
        let (a, check, ignore) = (st.a, st.check, st.ignore);
        let wanted = match p.class() {
            PolyClass::Floor => check & CHECK_FLOOR != 0,
            PolyClass::Wall => check & CHECK_WALL != 0,
            PolyClass::Ceiling => check & CHECK_CEILING != 0,
        };
        if !wanted || p.ignores(ignore) {
            return;
        }
        let b_cur = st.b_cur;
        let t = self.tri(p);
        let min_y = t[0].y.min(t[1].y).min(t[2].y) as i32;
        if a[1] < min_y && b_cur[1] < min_y {
            return;
        }
        if let Some(mut hit) = line_vs_poly(p, &t, a, b_cur, check & CHECK_ONE_FACE != 0) {
            // Use a point on the original wall rather than the Q12 split
            // when its normal leaves just one non-zero axis.
            if check & CHECK_HOLD != 0 {
                if p.nz | p.ny == 0 { hit[0] = i32::from(t[0].x); }
                if p.nx | p.ny == 0 { hit[2] = i32::from(t[0].z); }
            }
            let d = dist_sq(a, hit);
            // line_vs_poly does not repeat the box on every axis (only the two its projection tests), so a hit through the
            // rounded box is checked against the exact one (here, where it is rare: every test above only rejects).
            if d < st.best_dist_sq && !(self.owns_boxes() && self.outside_exact_box(p, &a, &st.b_cur, 1, true)) {
                st.best_dist_sq = d;
                st.best = Some(Hit { pos: hit, poly: i as u16 });
                st.b_cur = hit;
                st.probe = segment_probe(&a, &hit);
            }
        }
    }

    /// `BgCheck_CameraLineTest1(..., checkOneFace = false)`: walls + floors + ceilings, camera-ignore polys skipped, no one-face
    /// filter (z_camera.c Camera_CheckOOB).
    #[inline]
    pub fn camera_line_test(&self, a: [i32; 3], b: [i32; 3]) -> Option<Hit> {
        self.line_test(a, b, CHECK_ALL, IGNORE_CAMERA)
    }

    /// `BgCheck_CameraLineTest1(..., checkOneFace = -1)`: the camera's collision step (z_camera.c Camera_BGCheckInfo and
    /// func_80043F94). A poly the line leaves through its front does not stop the eye.
    #[inline]
    pub fn camera_bg_line_test(&self, a: [i32; 3], b: [i32; 3]) -> Option<Hit> {
        self.line_test(a, b, CHECK_ALL | CHECK_ONE_FACE, IGNORE_CAMERA)
    }

    /// `BgCheck_CameraLineTest1(..., checkOneFace = true)`: the attention search's sight line from Player's focus to an actor's
    /// (z_actor.c Attention_FindTargetableActorInCategory). A poly the line leaves through its front does not block it, so an
    /// actor standing against the back of a wall stays in sight from the open side.
    #[inline]
    pub fn attention_line_test(&self, a: [i32; 3], b: [i32; 3]) -> Option<Hit> {
        self.line_test(a, b, CHECK_ALL | CHECK_ONE_FACE, IGNORE_CAMERA)
    }

    /// The polys whose lookup-grid cells touch the XZ box `x0..=x1`, `z0..=z1` (units), as an ascending bitset: what
    /// `BgCheck_CameraLineTest1`'s `StaticLookup` walk visits, written into `set` (the caller's: a bitset returned by value is copied
    /// on the stack at the game's deepest point, the arrival's first camera update). `false` when the blob has no grid (every poly is
    /// a candidate).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_collision_engine.text")]
    pub fn candidates(&self, set: &mut PolySet, x0: i32, x1: i32, z0: i32, z1: i32) -> bool {
        *set = [0u32; SET_WORDS];
        let Some((g, cells)) = self.cells_under(x0, x1, z0, z1) else { return false };
        self.gather(set, &g, &cells);
        true
    }

    /// `BgCheck_EntityLineTest1(chkWall=1, chkFloor=0, chkCeil=0, chkOneFace=1)`
    /// -- Player's wall-interaction probe.
    #[inline]
    pub fn entity_wall_line_test(&self, a: [i32; 3], b: [i32; 3]) -> Option<Hit> {
        self.line_test(a, b, CHECK_WALL | CHECK_ONE_FACE, IGNORE_ENTITY)
    }

    /// Player_PosVsWallLineTest in the climb and block hold actions.
    /// The split ratio is truncated to Q12. On an axis-aligned wall a hit
    /// on x=100 can therefore come back as x=99. Recover the exact plane
    /// coordinate before applying any moving owner's translation.
    #[inline(always)]
    pub fn hold_wall_line_test(&self, a: [i32; 3], b: [i32; 3]) -> Option<Hit> {
        self.line_test(a, b, CHECK_WALL | CHECK_ONE_FACE | CHECK_HOLD, IGNORE_ENTITY)
    }

    /// `BgCheck_GetWaterSurface`: the surface Y of the first enabled water box of `room` (or of every room) whose XZ
    /// footprint contains `(x, z)`; the bounds are exclusive, as in the original. With the box's water camera setting (its `BgCamInfo`, 0: none).
    pub fn water_surface(&self, x: i32, z: i32, room: u8) -> Option<(i32, u16)> {
        for w in self.water_boxes() {
            if w.covers::<0>(x, z, room) {
                return Some((w.y_surface as i32, self.bgcam_setting_at(usize::from(w.props >> 7)).unwrap_or(0)));
            }
        }
        None
    }
}

/// The index of the lowest set bit of `bits` (not 0). The R3000 has no bit search: `trailing_zeros` is a multiply and a table
/// load; the GTE counts the leading zeros of the mask below the bit.
#[inline(always)]
fn lowest_bit(bits: u32) -> usize {
    #[cfg(target_arch = "mips")]
    {
        let below = !bits & bits.wrapping_sub(1); // sign bit clear, so LZCR counts zeros (32 for 0)
        let zeros: u32;
        // SAFETY: MTC2 to LZCS, two NOPs, MFC2 from LZCR and its load delay. Only $8 changes; nothing else uses LZCS.
        unsafe {
            core::arch::asm!(
                ".word {put}", ".word 0", ".word 0", ".word {get}", ".word 0",
                put = const psx_hw::gte::mtc2(8, 30), get = const psx_hw::gte::mfc2(8, 31),
                inlateout("$8") below => zeros,
                options(nostack, nomem, preserves_flags),
            );
        }
        32 - zeros as usize
    }
    #[cfg(not(target_arch = "mips"))]
    { bits.trailing_zeros() as usize }
}

// ── Plane helpers ────────────────────────────────────────────────────────────

/// Signed distance from `p` (Q8) to a poly's plane in Q8 (`Math3D_DistPlaneToPos`), to the nearest 1/256. Pure i32: the normal
/// is a unit vector, so no partial sum passes 32767 * |position|; the fractions are summed apart.
#[inline]
fn plane_dist_q8(p: &Poly, at: [i32; 3]) -> i32 {
    let dot = |v: [i32; 3]| p.nx as i32 * v[0] + p.ny as i32 * v[1] + p.nz as i32 * v[2];
    let sum = dot(at.map(|v| v >> 8)) + (dot(at.map(|v| v & 0xFF)) >> 8);
    // The normal's unit is 32767: the shift alone would leave a plane 8000 units out a quarter unit off its vertices.
    ((sum + (sum >> 15) + (1 << 6)) >> 7) + ((p.dist as i32) << 8)
}

/// Solve a poly's plane for Y at `(x, z)`: `y = -(nx*x + nz*z + dist*NORM_ONE) / ny`.
///
/// Pure i32, running-remainder division by the (non-zero) `ny` so the full
/// numerator is never formed (64-bit division is miscompiled on this target).
#[inline]
fn solve_plane_y(p: &Poly, x: i32, z: i32) -> i32 {
    solve_plane(p.ny as i32, [p.nx as i32 * x, p.nz as i32 * z, p.dist as i32 * NORM_ONE])
}

#[inline]
fn solve_plane(n: i32, terms: [i32; 3]) -> i32 {
    let mut q = 0i32;
    let mut carry = 0i32;
    for t in terms {
        let acc = t + carry;
        q += acc / n;
        carry = acc % n;
    }
    -q
}

/// `sqrt(nx^2 + nz^2)` of a poly normal in Q15.
#[inline]
fn normal_xz(p: &Poly) -> i32 {
    let nx = i32::from(p.nx);
    let nz = i32::from(p.nz);
    // Each square fits i32; their full sum can reach 2^31 for two i16::MIN
    // components. Preserve odd magnitudes: truncating before sqrt turns an
    // axis normal 32767 into 32766 and incorrectly rejects radius equality.
    let squared = (nx * nx) as u32 + (nz * nz) as u32;
    isqrt(squared) as i32
}

// Integer square root without narrowing the squared magnitude: the SDK's exact root, equal to the Newton function it replaced
// on every u32 input (checked over all 2^32 inputs).
use crate::fixed::isqrt_u32 as isqrt;

// ── Point-in-triangle projections (`Math3D_TriChkPointPara{X,Y,Z}Impl`) ─────

/// Determinant test shared by the three projections: the point `(u, v)` against
/// the triangle `(a, b, c)` in the same 2-D frame. Inside when all three
/// sub-determinants lie on one side within `det_max` (OoT's slack; 300 for the
/// approximate checks, 0 for the exact line tests). The vertex-proximity check
/// (`chk_dist`) is kept; the edge-distance one (only for the majority axis) is
/// subsumed by the determinant slack for the sizes of poly this port sees.
#[inline(never)] // seven sites of ~700 B each
fn tri_chk_2d(a: (i32, i32), b: (i32, i32), c: (i32, i32), u: i32, v: i32, det_max: i32, chk_dist: i32) -> bool {
    // Bounding square with `chk_dist` margin (Math3D_CirSquareVsTriSquare).
    let (lo_u, hi_u) = min_max3(a.0, b.0, c.0);
    let (lo_v, hi_v) = min_max3(a.1, b.1, c.1);
    if u < lo_u - chk_dist || u > hi_u + chk_dist || v < lo_v - chk_dist || v > hi_v + chk_dist {
        return false;
    }
    let cd = Wide::of(chk_dist * chk_dist);
    for p in [a, b, c] {
        let du = p.0 - u;
        let dv = p.1 - v;
        if Wide::mul(du, du).mul_add(dv, dv) < cd {
            return true;
        }
    }
    let det_max = Wide::of(det_max);
    let det = |p: (i32, i32), q: (i32, i32)| -> Wide {
        Wide::mul(p.0 - u, q.1 - v).mul_sub(p.1 - v, q.0 - u)
    };
    let d01 = det(a, b);
    let d12 = det(b, c);
    let d20 = det(c, a);
    (det_max >= d01 && det_max >= d12 && det_max >= d20)
        || (-det_max <= d01 && -det_max <= d12 && -det_max <= d20)
}

/// `Math3D_TriChkPointParaYImpl`: point `(z, x)` vs the XZ projection.
#[inline]
fn tri_chk_point_para_y(t: &[Vertex; 3], z: i32, x: i32, det_max: i32, chk_dist: i32) -> bool {
    tri_chk_2d(
        (t[0].z as i32, t[0].x as i32),
        (t[1].z as i32, t[1].x as i32),
        (t[2].z as i32, t[2].x as i32),
        z,
        x,
        det_max,
        chk_dist,
    )
}

/// `Math3D_TriChkPointParaZImpl`: point `(x, y)` vs the XY projection.
#[inline]
fn tri_chk_point_para_z(t: &[Vertex; 3], x: i32, y: i32, det_max: i32, chk_dist: i32) -> bool {
    tri_chk_2d(
        (t[0].x as i32, t[0].y as i32),
        (t[1].x as i32, t[1].y as i32),
        (t[2].x as i32, t[2].y as i32),
        x,
        y,
        det_max,
        chk_dist,
    )
}

/// `Math3D_TriChkPointParaXImpl`: point `(y, z)` vs the YZ projection.
#[inline]
fn tri_chk_point_para_x(t: &[Vertex; 3], y: i32, z: i32, det_max: i32, chk_dist: i32) -> bool {
    tri_chk_2d(
        (t[0].y as i32, t[0].z as i32),
        (t[1].y as i32, t[1].z as i32),
        (t[2].y as i32, t[2].z as i32),
        y,
        z,
        det_max,
        chk_dist,
    )
}

/// `CollisionPoly_LineVsPoly`: where the segment `a -> b` crosses the poly's
/// plane, if that point lies inside the poly (tested on the normal's majority
/// axis, exact determinant, `chkDist` 1). `one_face` rejects crossings from
/// behind the poly to its front.
fn line_vs_poly(p: &Poly, t: &[Vertex; 3], a: [i32; 3], b: [i32; 3], one_face: bool) -> Option<[i32; 3]> {
    // Plane distances in Q4 world units so the split ratio keeps some
    // precision (the sums fit: |n_i * coord| <= 2^30 >> 11 -> 2^19 each).
    let da = ((p.nx as i32 * a[0]) >> 11) + ((p.ny as i32 * a[1]) >> 11) + ((p.nz as i32 * a[2]) >> 11)
        + ((p.dist as i32) << 4);
    let db = ((p.nx as i32 * b[0]) >> 11) + ((p.ny as i32 * b[1]) >> 11) + ((p.nz as i32 * b[2]) >> 11)
        + ((p.dist as i32) << 4);
    if (da >= 0 && db >= 0) || (da < 0 && db < 0) || (one_face && da < 0 && db > 0) {
        return None;
    }
    let delta = da - db;
    if delta == 0 {
        return None;
    }
    // Math3D_LineSplitRatio: a + (b - a) * da / (da - db), in Q12. (No i64
    // division on this target: `__divdi3` is miscompiled.)
    let ratio = crate::fixed::div_wide_i32(Wide::of(da).shl_by(12), delta);
    let lerp = |ca: i32, cb: i32| -> i32 { ca + Wide::mul(cb - ca, ratio).shr_i32(12) };
    let hit = [lerp(a[0], b[0]), lerp(a[1], b[1]), lerp(a[2], b[2])];
    let nx = (p.nx as i32).abs();
    let ny = (p.ny as i32).abs();
    let nz = (p.nz as i32).abs();
    let inside = (nx > 16383 && tri_chk_point_para_x(t, hit[1], hit[2], 0, 1))
        || (ny > 16383 && tri_chk_point_para_y(t, hit[2], hit[0], 0, 1))
        || (nz > 16383 && tri_chk_point_para_z(t, hit[0], hit[1], 0, 1));
    if inside {
        Some(hit)
    } else {
        None
    }
}

#[inline]
fn dist_sq(a: [i32; 3], b: [i32; 3]) -> Wide {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    Wide::mul(dx, dx).mul_add(dy, dy).mul_add(dz, dz)
}

/// A poly's exact box (its vertices' extremes).
#[inline]
fn exact_bounds(t: &[Vertex; 3]) -> Bounds {
    let (lx, hx) = min_max3(t[0].x as i32, t[1].x as i32, t[2].x as i32);
    let (ly, hy) = min_max3(t[0].y as i32, t[1].y as i32, t[2].y as i32);
    let (lz, hz) = min_max3(t[0].z as i32, t[1].z as i32, t[2].z as i32);
    Bounds { min: [lx, ly, lz], max: [hx, hy, hz] }
}


#[inline]
fn min_max3(a: i32, b: i32, c: i32) -> (i32, i32) {
    (a.min(b).min(c), a.max(b).max(c))
}

use psx_asset::le::read_u16 as u16_at;

#[inline]
fn i16_at(b: &[u8], off: usize) -> i16 {
    psx_math::le::read_i16(b, off)
}

/// Reinterpret `n` elements of `T` starting at `off` in `b`.
///
/// SAFETY: caller guarantees `off + n * size_of::<T>()` is in bounds, the base
/// pointer is 4-aligned, and `off` is aligned for `T`.
#[inline]
unsafe fn reinterpret<T>(b: &[u8], off: usize, n: usize) -> &[T] {
    core::slice::from_raw_parts(b.as_ptr().add(off) as *const T, n)
}

/// Locate the `GRID` footer section (see `Grid`) and bounds-check it.
fn parse_grid(bytes: &[u8], num_polys: usize) -> Option<Grid> {
    let n = bytes.len();
    if n < 8 || &bytes[n - 4..] != b"GRID" {
        return None;
    }
    let off = psx_math::le::read_u32(bytes, n - 8) as usize;
    if off % 4 != 0 || off + 16 > n {
        return None;
    }
    let nx = u16_at(bytes, off) as i32;
    let nz = u16_at(bytes, off + 2) as i32;
    let min_x = i16_at(bytes, off + 4) as i32;
    let min_z = i16_at(bytes, off + 6) as i32;
    let shift = u16_at(bytes, off + 8) as u32;
    let entries = psx_math::le::read_u32(bytes, off + 12) as usize;
    let starts_off = off + 16;
    let cells = (nx * nz) as usize;
    let entries_off = (starts_off + (cells + 1) * 2 + 3) & !3;
    if nx <= 0 || nz <= 0 || shift > 15 || entries_off + entries * 2 > n - 8 {
        return None;
    }
    // Every listed index must name a poly (the queries index the poly array).
    for k in 0..entries {
        if u16_at(bytes, entries_off + k * 2) as usize >= num_polys {
            return None;
        }
    }
    Some(Grid { nx, nz, min_x, min_z, shift, starts_off, entries_off })
}

#[cfg(test)]
mod crawl_surface_tests {
    use super::SurfaceType;

    #[test]
    fn grass_floor_honors_native_entity_ignore_and_exact_probe_height() {
        let mut bytes = vec![0u8; 16];
        bytes[..4].copy_from_slice(b"COL\x02");
        bytes[4..6].copy_from_slice(&6u16.to_le_bytes());
        bytes[6..8].copy_from_slice(&2u16.to_le_bytes());
        bytes[12..14].copy_from_slice(&100i16.to_le_bytes());
        for vertex in [[-20i16,100,-20], [20,100,-20], [0,100,20],
                       [-20,0,-20], [20,0,-20], [0,0,20]] {
            for coordinate in vertex { bytes.extend(coordinate.to_le_bytes()); }
        }
        for (indices, distance) in [([super::IGNORE_ENTITY,1,2], -100i16), ([3,4,5],0)] {
            for index in indices { bytes.extend(index.to_le_bytes()); }
            bytes.extend(0u16.to_le_bytes());
            for value in [0i16, super::NORM_ONE as i16, 0, distance] {
                bytes.extend(value.to_le_bytes());
            }
        }
        bytes.extend([0;4]);
        let words: Vec<u32> = bytes.chunks_exact(4)
            .map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect();
        let aligned = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len()*4) };
        let col = super::Col::new(aligned).unwrap();
        assert_eq!(col.floor_y(0,0,150), Some(100), "compatibility query includes entity-ignored floor");
        assert_eq!(col.grass_floor([0,150,0]), Some(0), "native grass must attach to physical floor");
        assert_eq!(col.floor_y(0,0,0), Some(0));
        assert_eq!(col.grass_floor([0,0,0]), None, "native ray has no compatibility +1 extension");
    }
    #[test]
    fn full_normal_magnitude_preserves_signed_axes_and_extreme_sum() {
        let mut p = super::Poly { v0: 0, v1: 0, v2: 0, ty: 0,
            nx: 0, ny: 0, nz: 0, dist: 0 };
        for (x, z) in [(32767, 0), (-32767, 0), (0, 32767), (0, -32767)] {
            p.nx = x; p.nz = z;
            assert_eq!(super::normal_xz(&p), 32767);
        }
        p.nx = i16::MIN; p.nz = i16::MIN;
        assert_eq!(super::normal_xz(&p), 46340);
        assert_eq!(super::isqrt(1u32 << 31), 46340);
        assert_eq!(super::isqrt(u32::MAX), 65535);
    }

    #[test]
    fn original_kokiri_tunnel_accepts_stationary_radius_boundary() {
        let raw = std::fs::read(std::env::var("OOT_CRAWL_COL").unwrap()).unwrap();
        let words: Vec<u32> = raw.chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) };
        let col = super::Col::new(bytes).unwrap();
        let original_wall = &col.polys()[1497];
        assert_eq!((original_wall.nx, original_wall.nz), (0, -32767));
        assert_eq!(col.surface(1497).wall_type(), 5);
        let point = [-785, 120, 1045];
        let contact = col.sph_vs_wall(point, point, 14, 26);
        assert!(contact.is_some(), "native radius14 equality rejected at original tunnel; normal length {}",
            super::normal_xz(original_wall));
        assert_eq!(contact.unwrap().0, point);
    }

    #[test]
    fn native_wall_type_reads_five_bits_at_21() {
        for wall in 0..32 {
            let surface = SurfaceType {
                data0: (wall << 21) | 0xfc00ffff,
                data1: u32::MAX,
            };
            assert_eq!(surface.wall_type(), wall);
        }
    }
}

#[cfg(test)]
mod native_dyna_clock_regression {
    use super::*;
    fn plane(y:i16,ceiling:bool)->Vec<u32>{
        let mut bytes=vec![0u8;16];bytes[..4].copy_from_slice(b"COL\x02");
        bytes[4..6].copy_from_slice(&3u16.to_le_bytes());bytes[6..8].copy_from_slice(&1u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&y.to_le_bytes());bytes[12..14].copy_from_slice(&y.to_le_bytes());
        for vertex in [[-20i16,y,-20],[20,y,-20],[0,y,20]]{for value in vertex{bytes.extend(value.to_le_bytes());}}
        bytes.extend([0;2]);for value in [0u16,1,2,0]{bytes.extend(value.to_le_bytes());}
        for value in [0i16,if ceiling{-32767}else{32767},0,if ceiling{y}else{-y}]{bytes.extend(value.to_le_bytes());}
        bytes.extend([0;4]);bytes.chunks_exact(4).map(|word|u32::from_le_bytes(word.try_into().unwrap())).collect()
    }
    fn bytes(words:&[u32])->&[u8]{unsafe{core::slice::from_raw_parts(words.as_ptr().cast(),words.len()*4)}}
    /// Every query of a turned chest, near it and at its edges, against the same model with no bounds.
    fn moving_model_bounds_change_no_query(original:&Col){
        let mut state=0x2545_F491u32;
        let mut next=move|n:i32|{state=state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);((state>>8)%(2*n as u32+1)) as i32-n};
        let (mut hits,mut clear)=([0;4],0);
        for turn in 0..48{
            let rotation=psx_gte::math::Mat3I16::rotate_y((turn*37) as u16).mul(&psx_gte::math::Mat3I16::rotate_x(if turn&1==0{0}else{(turn*5) as u16}));
            let mut words=[0u32;80];
            let bounded=original.transform_background_vertices_owned(&mut words,&rotation,[-232*256,178*256,2245*256],100,None).unwrap();
            let open=Col{xz:[[i16::MIN,i16::MAX];2],bytes:bounded.bytes,grid:None,..bounded};
            for _ in 0..4000{
                let a=[-232+next(90),178+next(90),2245+next(90)];let b=[a[0]+next(70),a[1]+next(30),a[2]+next(70)];
                let q8=[(b[0]<<8)+next(128),b[1]<<8,(b[2]<<8)+next(128)];let radius=1+next(18).abs();
                let got=[bounded.entity_floor(a[0],a[1]+40,a[2]).map(|h|(h.0,h.1,0)),bounded.entity_ceiling(a,60).map(|h|(h.0,h.1,0)),
                    bounded.line_test(a,b,CHECK_ALL,0).map(|h|(h.pos[0]*4096+h.pos[2],h.poly,h.pos[1])),
                    bounded.sph_vs_wall_q8(q8,a,radius,26).map(|h|(h.0[0],h.1,h.0[2]))];
                let want=[open.entity_floor(a[0],a[1]+40,a[2]).map(|h|(h.0,h.1,0)),open.entity_ceiling(a,60).map(|h|(h.0,h.1,0)),
                    open.line_test(a,b,CHECK_ALL,0).map(|h|(h.pos[0]*4096+h.pos[2],h.poly,h.pos[1])),
                    open.sph_vs_wall_q8(q8,a,radius,26).map(|h|(h.0[0],h.1,h.0[2]))];
                assert_eq!(got,want,"turn {turn} {a:?} {b:?} radius {radius}");
                for (n,hit) in hits.iter_mut().zip(want){*n+=u32::from(hit.is_some());}
                clear+=u32::from(bounded.clear_of(a,b,0));
            }
        }
        assert!(hits.iter().all(|&n|n>500)&&clear>5000,"{hits:?} {clear}");
    }
    #[test]
    fn native_dyna_clock_and_static_cache_regression(){
        use crate::dyna_owners::{ActorOwner,Geometry,Owners,Registration,Slot,CAPACITY,CollisionSet};
        use crate::dynamic_floor::Transform;
        let ground_words=plane(0,false);let ground=Col::new(bytes(&ground_words)).unwrap();
        let cache=unsafe{BBOX_OWNER};assert_eq!(cache,ground.bytes.as_ptr()as usize);assert!(ground.owns_boxes());
        let first_words=plane(20,true);let first=Col::new_dynamic(bytes(&first_words)).unwrap();
        let second_words=plane(-5,true);let second=Col::new_dynamic(bytes(&second_words)).unwrap();
        assert_eq!(unsafe{BBOX_OWNER},cache,"temporary Dyna parsing cannot retire static acceleration");
        assert!(ground.owns_boxes());
        let mut slots=[Slot::EMPTY;CAPACITY];assert_eq!(core::mem::size_of_val(&slots),3600);
        let mut owners=Owners::new(&mut slots,0);
        let transform=Transform{pos:[0;3],rot:[0;3]};
        let a=ActorOwner{profile:0x003e,slot:0,generation:1};let b=ActorOwner{profile:0x000a,slot:1,generation:2};
        let registration=|actor|Registration{actor,previous:transform,current:transform,scale:[1;3],enabled:true,ceiling_enabled:true,carry_position:false};
        let ah=owners.register(registration(a)).unwrap();let bh=owners.register(registration(b)).unwrap();
        let views=[Geometry{handle:ah,actor:a,collision:&first,origin:[0;3]},Geometry{handle:bh,actor:b,collision:&second,origin:[0;3]}];
        let set=CollisionSet::new(&owners,&views).unwrap();
        let (position,hit)=set.ceiling([0,0,0],30).unwrap();
        assert_eq!(position,[0,-10,0]);assert_eq!(hit.unwrap().handle,ah,
            "second ceiling below ORIGINAL probe cannot be admitted after first displacement");
        drop(set);
        let floors=[Geometry{handle:ah,actor:a,collision:&ground,origin:[0;3]},Geometry{handle:bh,actor:b,collision:&ground,origin:[0;3]}];
        let set=CollisionSet::new(&owners,&floors).unwrap();
        assert!(set.floor([0,1,0],Some(0)).unwrap().is_none(),"static wins equal height");
        assert_eq!(set.floor([0,1,0],None).unwrap().unwrap().handle,ah,"first bgId wins equal dynamic height");
        drop(set);assert!(owners.remove(ah,a));assert!(owners.remove(bh,b));drop(owners);
        // Actual authored object_box geometry, not a replacement box collider.
        let raw_col=std::fs::read(std::env::var("OOT_BOX_COL").unwrap()).unwrap();
        // The cooker now includes CAMD (one camera) and CAMP (no crawl lines)
        // before the aligned grid, adding 28 bytes to this object.
        assert_eq!(raw_col.len(),3824);
        assert_eq!(&raw_col[278..282], b"CAMD");
        assert_eq!(&raw_col[300..308], b"CAMP\0\0\0\0");
        let original_words:Vec<u32>=raw_col.chunks_exact(4).map(|word|u32::from_le_bytes(word.try_into().unwrap())).collect();
        let original=Col::new_dynamic(bytes(&original_words)).unwrap();
        assert_eq!((original.num_verts,original.num_polys,original.num_surface_types),(8,12,2));
        moving_model_bounds_change_no_query(&original);
        let mut transformed_words=[0u32;80];
        let transformed=original.transform_background_vertices_owned(&mut transformed_words,
            &psx_gte::math::Mat3I16::IDENTITY,[-232*256,178*256,2245*256],100,None).unwrap();
        let (blocked,_)=transformed.sph_vs_wall([-234,178,2232],[-234,178,2208],14,26).unwrap();
        assert!(blocked[2]<=2211,"restored original front stops ordinary radius14 penetration");
        assert!(transformed.sph_vs_wall([-234,178,2208],[-234,178,2208],14,26).is_none(),"native outside offer remains reachable");
        assert_eq!(unsafe{BBOX_OWNER},cache,"real background transform cannot replace static cache");
        let raw=std::fs::read(std::env::var("OOT_CHEST_SKM").unwrap()).unwrap();
        let words:Vec<u32>=raw.chunks_exact(4).map(|word|u32::from_le_bytes(word.try_into().unwrap())).collect();
        let model=crate::skeleton::Skm::new(bytes(&words)).unwrap();assert_eq!(model.anims()[0].frame_count,130);
        let mut clock=crate::chest_clock::Clock::closed();
        clock.animation.play_once_speed(&model,0,6144);clock.opening_sign=1;
        let mut unlock=0;let mut open=0;let mut count=0;
        loop{count+=1;let events=clock.update();unlock+=events.unlock_sound as u32;open+=events.open_sound as u32;
            assert_eq!(clock.pose_frame_q12()&4095,0);
            if events.animation_finished{break;}assert!(count<100);}
        assert_eq!((count,unlock,open),(87,1,1));
        assert_eq!(clock.animation.frame,129*4096);assert_eq!(clock.opening_sign,2);
    }
}

#[cfg(test)]
mod packed_box_identity {
    use super::*;

    /// The cell lists and the sets give the full scan's answer: line tests and wall spheres of every size on a lattice over the
    /// three outdoor and Tree scenes (one cell, a few, and boxes past the grid's edge).
    #[test]
    fn the_grid_answers_as_the_full_scan() {
        let mut hits = [0u32; 2];
        for name in ["ydan", "spot04", "spot00_play"] {
            let raw = std::fs::read(format!("{}/../../data/scenes/{name}_scene.col", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let words: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
            let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), raw.len() / 4 * 4) };
            let col = Col::new(bytes).unwrap();
            let flat = Col { grid: None, ..Col::new(bytes).unwrap() };
            assert!(col.grid.is_some() && col.owns_boxes() && flat.owns_boxes());
            for v in col.vertices().iter().step_by(3) {
                let at = [v.x as i32 + 7, v.y as i32 + 12, v.z as i32 - 5];
                for d in [[0, -40, 0], [50, 0, 3], [-3, 0, 50], [400, 60, -300], [-1500, 200, 900]] {
                    let to: [i32; 3] = core::array::from_fn(|k| at[k] + d[k]);
                    for (from, to) in [(at, to), (to, at)] {
                        let key = |c: &Col| c.line_test(from, to, CHECK_ALL, IGNORE_ENTITY).map(|h| (h.pos, h.poly));
                        assert_eq!(key(&col), key(&flat), "{name} {from:?} {to:?}");
                        hits[0] += u32::from(key(&col).is_some());
                    }
                }
                for (x, z) in [(at[0], at[2]), (v.x as i32, v.z as i32), (at[0] - 130, at[2] + 210)] {
                    for flags in [RAY_FLOORS, RAY_FLOORS | RAY_WALLS | RAY_CEILINGS] {
                        let key = |c: &Col| c.raycast_down(x, at[1] + 60, z, flags, IGNORE_ENTITY);
                        assert_eq!(key(&col), key(&flat), "{name} {x} {z}");
                    }
                }
                for (radius, height) in [(14, 26), (18, 26), (60, 40)] {
                    let next = at.map(|v| (v << 8) + 77);
                    let key = |c: &Col| c.sph_vs_wall_q8(next, [at[0] - 9, at[1], at[2] + 6], radius, height);
                    assert_eq!(key(&col), key(&flat), "{name} {at:?} {radius}");
                    hits[1] += u32::from(key(&col).is_some());
                }
            }
        }
        assert!(hits[0] > 1000 && hits[1] > 500, "{hits:?}");
        println!("{hits:?}");
    }

    /// Every query kind over a lattice of probes through the whole scene, packed boxes against exact ones: identical results.
    /// `OOT_COL_SCENES` names the cooked scene blobs (comma separated).
    #[test]
    fn packed_boxes_answer_every_query_as_exact_boxes() {
        let Ok(list) = std::env::var("OOT_COL_SCENES") else { panic!("OOT_COL_SCENES") };
        // The box cache and EXACT_BOXES are global. Run each scene in a
        // separate process so a query never observes another scene's cache.
        // Children receive one path, which also terminates the fan-out.
        let mut paths: Vec<_> = list.split(',').collect();
        let jobs = std::env::var("OOT_COL_JOBS")
            .map_or_else(|_| std::thread::available_parallelism().map_or(1, usize::from).min(4),
                         |n| n.parse::<usize>().expect("OOT_COL_JOBS must be an integer"))
            .min(paths.len());
        if jobs > 1 {
            let exe = std::env::current_exe().unwrap();
            // Spread the largest scenes across workers before the smaller rooms.
            paths.sort_by_cached_key(|p| std::cmp::Reverse(std::fs::metadata(p).unwrap().len()));
            std::thread::scope(|scope| {
                for worker in 0..jobs {
                    let batch = paths.iter().skip(worker).step_by(jobs);
                    let exe = &exe;
                    scope.spawn(move || {
                        for &path in batch {
                            let out = std::process::Command::new(exe)
                                .args(["packed_boxes_answer_every_query_as_exact_boxes", "--nocapture"])
                                .env("OOT_COL_SCENES", path)
                                .output().unwrap();
                            let stdout = String::from_utf8_lossy(&out.stdout);
                            // A filter matching zero tests is also a successful exit.
                            let marker = format!("{path}: polys ");
                            let row = stdout.lines().find_map(|line| line.find(&marker).map(|i| &line[i..]));
                            assert!(out.status.success() && row.is_some(),
                                "{path}: {stdout}\n{}", String::from_utf8_lossy(&out.stderr));
                            println!("{}", row.unwrap());
                        }
                    });
                }
            });
            return;
        }
        for path in list.split(',') {
            let raw = std::fs::read(path).unwrap();
            let words: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
            let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), raw.len() / 4 * 4) };
            let col = Col::new(bytes).unwrap();
            assert!(col.owns_boxes(), "{path}: no box cache");
            REFERENCE_BOUNDS.with_borrow_mut(|bounds| {
                bounds.clear();
                bounds.extend(col.polys().iter().map(|poly| exact_bounds(&col.tri(poly))));
            });
            let shift = unsafe { BOX_Y_SHIFT };
            let v = col.vertices();
            let low = [v.iter().map(|v| v.x as i32).min().unwrap(), v.iter().map(|v| v.y as i32).min().unwrap(),
                v.iter().map(|v| v.z as i32).min().unwrap()];
            let hi = [v.iter().map(|v| v.x as i32).max().unwrap(), v.iter().map(|v| v.y as i32).max().unwrap(),
                v.iter().map(|v| v.z as i32).max().unwrap()];
            let step = |k: usize| ((hi[k] - low[k]) / 96).max(1);
            let (mut queries, mut packed_pass, mut exact_pass) = (0u64, 0u64, 0u64);
            // Compare one X slice at a time. Holding both complete lattices
            // can consume over a gigabyte on the larger scenes.
            let run = |x: i32, exact: bool, out: &mut Vec<i64>| {
                out.clear();
                unsafe { EXACT_BOXES = exact };
                {
                    let mut z = low[2] - 40;
                    while z <= hi[2] + 40 {
                        let mut y = low[1] - 40;
                        while y <= hi[1] + 40 {
                            for flags in [RAY_FLOORS, RAY_FLOORS | RAY_WALLS | RAY_CEILINGS, RAY_CEILINGS | RAY_GROUND_ONLY] {
                                let r = col.raycast_down(x, y, z, flags, IGNORE_ENTITY);
                                out.push(r.map_or(-1, |(y, p)| (y as i64) << 16 | p as i64));
                            }
                            for (radius, height) in [(14, 26), (20, 40), (1, 0), (0, 10)] {
                                for d in [[0, 0, 0], [9, 0, -7], [-23, 5, 31]] {
                                    let prev = [x - d[0], y - d[1], z - d[2]];
                                    let r = col.sph_vs_wall([x, y, z], prev, radius, height);
                                    out.extend(r.map_or([-1; 4], |(p, w)| [p[0] as i64, p[1] as i64, p[2] as i64, w as i64]));
                                }
                            }
                            for (d, check) in [([0, -200, 0], CHECK_ALL), ([150, 40, -90], CHECK_WALL | CHECK_ONE_FACE),
                                ([-60, 0, 260], CHECK_ALL), ([3, 120, 2], CHECK_FLOOR | CHECK_CEILING)] {
                                let r = col.line_test([x, y, z], [x + d[0], y + d[1], z + d[2]], check, IGNORE_CAMERA);
                                out.extend(r.map_or([-1; 4], |h| [h.pos[0] as i64, h.pos[1] as i64, h.pos[2] as i64, h.poly as i64]));
                            }
                            y += step(1).max(8);
                        }
                        z += step(2);
                    }
                }
                unsafe { EXACT_BOXES = false };
            };
            let (mut packed, mut exact) = (Vec::new(), Vec::new());
            for x in (low[0] - 40..=hi[0] + 40).step_by(step(0) as usize) {
                run(x, false, &mut packed);
                run(x, true, &mut exact);
                queries += packed.len() as u64;
                assert!(packed == exact, "{path}: a query differs between packed and exact boxes at X={x}");
            }
            // How much wider the packed boxes are: polys a raycast-style XZ test passes, per probe.
            let polys = col.polys().len();
            let mut x = low[0];
            while x <= hi[0] {
                let mut z = low[2];
                while z <= hi[2] {
                    for i in 0..polys {
                        let probe = Probe::new([x - 1, i32::MIN, z - 1], [x + 1, i16::MAX as i32, z + 1]);
                        packed_pass += !col.box_misses(i, &probe) as u64;
                        unsafe { EXACT_BOXES = true };
                        exact_pass += !col.box_misses(i, &probe) as u64;
                        unsafe { EXACT_BOXES = false };
                    }
                    z += step(2);
                }
                x += step(0);
            }
            println!("{path}: polys {polys} shift {shift} span {:?} results {queries} identical; XZ box passes packed {packed_pass} exact {exact_pass}",
                [hi[0] - low[0], hi[1] - low[1], hi[2] - low[2]]);
        }
    }
}


#[cfg(test)]
#[test]
fn surface_material_and_footstep_offsets_are_distinct() {
    // z_bgcheck.c, sSurfaceMaterialToSfxOffset. Include nonzero floor-effect bits.
    for (material, sound) in [(9, 11), (10, 10), (11, 0), (12, 15), (13, 9), (14, 0), (15, 0)] {
        let surface = SurfaceType { data0: 0, data1: 0xf0 | material };
        assert_eq!(surface.material(), material);
        assert_eq!(surface.sfx_offset(), sound);
    }
}
