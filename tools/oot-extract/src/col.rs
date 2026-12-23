//! COL v2 writer. Walks the scene header (segment 2) for the collision-header
//! command (`0x03`), parses the N64 `CollisionHeader` / `CollisionPoly` /
//! `WaterBox` structs, and emits the little-endian PS1 blob the runtime reader
//! (`game/src/collision.rs`) expects.
//!
//! Authoritative N64 layout (decomp `include/bgcheck.h`, NTSC 1.2):
//!
//! ```text
//! CollisionHeader  (0x2C)
//!   0x00 Vec3s minBounds          (s16 x,y,z)
//!   0x06 Vec3s maxBounds          (s16 x,y,z)
//!   0x0C u16   numVertices
//!   0x10 ptr   vtxList            -> Vec3s[numVertices]   (seg 2)
//!   0x14 u16   numPolygons
//!   0x18 ptr   polyList           -> CollisionPoly[..]    (seg 2)
//!   0x1C ptr   surfaceTypeList    -> SurfaceType[..] (2 x u32 each)
//!   0x20 ptr   bgCamList          -> BgCamInfo[..] { u16 setting; s16 count; ptr }
//!   0x24 u16   numWaterBoxes
//!   0x28 ptr   waterBoxes         -> WaterBox[..]         (seg 2)
//!
//! CollisionPoly    (0x10)
//!   0x00 u16   type               (surface-type index)
//!   0x02 u16   flags_vIA          (low 13 bits = vtx A index)
//!   0x04 u16   flags_vIB          (low 13 bits = vtx B index)
//!   0x06 u16   vIC                (vtx C index)
//!   0x08 Vec3s normal             (s16, 0x7FFF ~= 1.0)
//!   0x0E s16   dist               (plane distance from origin)
//!
//! WaterBox         (0x10)
//!   0x00 s16   xMin
//!   0x02 s16   ySurface
//!   0x04 s16   zMin
//!   0x06 s16   xLength
//!   0x08 s16   zLength
//!   0x0C u32   properties         (dropped; COL v1 keeps a u16 pad)
//! ```
//!
//! COL v2 output (little-endian, 4-byte aligned). v1 was the same without the
//! surface-type / camera / exit tail and with the vertex flag bits masked off;
//! the runtime reader (`game/src/collision.rs`) accepts both.
//!
//! ```text
//!   Header     16 B   magic "COL\x02", num_verts, num_polys, num_water_boxes,
//!                     min_y, max_y, num_surface_types
//!   Vertex[]   num_verts * 6   (s16 x,y,z), padded to 4-byte align
//!   Poly[]     num_polys * 16  (u16 v0,v1,v2,type ; s16 nx,ny,nz,dist)
//!                     v0 bits 13..15 = the N64 `flags_vIA` bits (0x2000
//!                     COLPOLY_IGNORE_CAMERA, 0x4000 COLPOLY_IGNORE_ENTITY,
//!                     0x8000 COLPOLY_IGNORE_PROJECTILES); v1 bit 13 = the
//!                     `flags_vIB` COLPOLY_IS_FLOOR_CONVEYOR bit. Indices are
//!                     the low 13 bits, exactly as on the N64.
//!   WaterBox[] num_water_boxes * 12 (s16 x_min,y_surface,z_min,x_length,
//!                                    z_length ; u16 pad)
//!   SurfaceType[] num_surface_types * 8 (u32 data0, u32 data1) -- the raw
//!                     N64 words; `z_bgcheck.c`'s SurfaceType_Get* bit fields
//!                     apply unchanged (bgCamIndex = data0 & 0xFF, exitIndex =
//!                     data0 >> 8 & 0x1F, floorType = data0 >> 13 & 0x1F, ...)
//!   Tail       u16 num_bgcam, u16 num_exits,
//!              u16 bgcam_setting[num_bgcam]  (BgCamInfo.setting, the
//!                                             CameraSettingType per index)
//!              u16 exit[num_exits]           (scene cmd 0x13 exit list:
//!                                             entrance indices, 1-based via
//!                                             the poly's exitIndex)
//!              "CAMD", s16 bgcam_data[num_bgcam][9]  (each BgCamInfo.bgCamFuncData:
//!                                             pos, rot, fov, timer/flags, next;
//!                                             zeros for a camera with no position)
//!              "CAMP", u16 num_lines, u16 0, then per camera whose data has more than
//!                                             3 Vec3s (a crawlspace's points, Camera_Subj4):
//!                                             u16 bgcam index, u16 count, s16 points[count][3]
//!              padded to 4-byte align
//! ```

use crate::n64::{be_s16, be_u16, be_u32, seg_split};
use crate::rom::Segments;

/// Scene-header command id for `COLLISION_HEADER`.
const CMD_COL_HEADER: u8 = 0x03;
/// Scene-header command id for `END`.
const CMD_END: u8 = 0x14;
/// Scene-header command id for `EXIT_LIST` (`SCENE_CMD_ID_EXIT_LIST`).
const CMD_EXIT_LIST: u8 = 0x13;

/// N64 struct sizes.
const COLLISION_HEADER_SIZE: usize = 0x2C;
const VTX_SIZE: usize = 6; // Vec3s
const POLY_SIZE: usize = 0x10; // CollisionPoly
const WATERBOX_SIZE: usize = 0x10; // WaterBox

/// One parsed collision vertex (N64 Vec3s).
struct Vertex {
    x: i16,
    y: i16,
    z: i16,
}

/// One parsed collision polygon (vertex indices + plane).
struct Poly {
    v0: u16,
    v1: u16,
    v2: u16,
    ty: u16,
    nx: i16,
    ny: i16,
    nz: i16,
    dist: i16,
}

/// `--water-off`: the scene's water boxes are cooked disabled (bit 6 of the props), so Link wades through them instead of swimming. Data, not code:
/// only for scenes without swimming support. Kokiri Forest needs its original water box.
static WATER_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Cook this run's water boxes disabled (see [`WATER_OFF`]).
pub fn set_water_off() {
    WATER_OFF.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// One parsed water box. Of the N64 `properties` u32 the room (bits 13..18), the disabled bit (19) and the BgCam index (0..7) are
/// kept, packed into the blob's pad: `room | disabled << 6 | bgcam << 7` (the light index, bits 8..12, is dropped).
struct WaterBox {
    props: u16,
    x_min: i16,
    y_surface: i16,
    z_min: i16,
    x_length: i16,
    z_length: i16,
}

/// Walk the scene header bound to segment 2, parse its collision header, and
/// return a COL v1 blob. `None` if the scene has no collision command, the
/// pointer is malformed, or required arrays don't resolve.
/// Extract the scene's spawn-0 player position + facing, resolved exactly like
/// OoT's `Scene_CommandPlayerEntryList`:
/// `playerEntryList[ spawnList[play->spawn].playerEntryIndex ]`, with
/// `play->spawn = 0` (the scene's first/default entrance, e.g. `ENTR_*_0`).
///
/// Scene-header command ids (the `z_scene.c` command-table order): `0x00` =
/// PLAYER_ENTRY_LIST (`ActorEntry[]`), `0x06` = SPAWN_LIST
/// (`Spawn { u8 playerEntryIndex, u8 room }[]`). `ActorEntry` (0x10 B): `id` s16,
/// `pos` Vec3s @0x02, `rot` Vec3s @0x08, `params` s16 @0x0E.
///
/// Returns 12 bytes little-endian: `pos(x, y, z)` then `rot(x, y, z)` as s16 (the first 12 bytes of a [`extract_spawns`] record).
pub fn extract_spawn(segs: &Segments) -> Option<Vec<u8>> {
    Some(extract_spawns(segs)?.get(..12)?.to_vec())
}

/// Every player entry selected by the scene's spawn list, as consecutive
/// 14-byte little-endian records: position and rotation as in [`extract_spawn`], then the entry's `params` s16
/// (`PLAYER_GET_START_MODE` in bits 8..12, `PLAYER_GET_START_BG_CAM_INDEX` in the low byte; `Player_Init`, `Play_Init`). The
/// player-entry command supplies the count; the spawn-list command has no count of its own.
pub const SPAWN_RECORD: usize = 14;

pub fn extract_spawns(segs: &Segments) -> Option<Vec<u8>> {
    let (scene, scene_off) = segs.resolve(0x0200_0000)?;
    if scene_off != 0 {
        return None;
    }
    spawns_at(scene, 0)
}

/// The spawns of scene layer `layer` (`SCENE_CMD_ALTERNATE_HEADER_LIST`: layer L >= 1 reads the header at `altHeaders[L - 1]`, whose own
/// player-entry and spawn lists a cutscene arrival uses), as [`extract_spawns`] writes the base header's.
pub fn layer_spawns(scene: &[u8], layer: usize) -> Option<Vec<u8>> {
    let mut off = 0usize;
    while off + 8 <= scene.len() && scene[off] != CMD_END {
        if scene[off] == 0x18 {
            let (seg, list) = seg_split(be_u32(scene, off + 4));
            let entry = list.checked_add(layer.checked_sub(1)? * 4)?;
            if seg != 2 || entry + 4 > scene.len() {
                return None;
            }
            let (hseg, header) = seg_split(be_u32(scene, entry));
            return (hseg == 2 && header != 0).then(|| spawns_at(scene, header)).flatten();
        }
        off += 8;
    }
    None
}

/// The spawn records of the scene header at `header` in the scene file.
fn spawns_at(scene: &[u8], header: usize) -> Option<Vec<u8>> {
    // Walk the 8-byte scene commands for the player-entry (0x00) + spawn (0x06)
    // list pointers (u32 at +4), as `extract_col` does for 0x03.
    let (mut player_ptr, mut spawn_ptr, mut count) = (None, None, 0usize);
    let mut off = header;
    while off + 8 <= scene.len() {
        match scene[off] {
            CMD_END => break,
            0x00 => {
                player_ptr = Some(be_u32(scene, off + 4));
                count = scene[off + 1] as usize;
            }
            0x06 => spawn_ptr = Some(be_u32(scene, off + 4)),
            _ => {}
        }
        off += 8;
    }
    let (player_ptr, spawn_ptr) = (player_ptr?, spawn_ptr?);

    // spawn 0: spawnList[0].playerEntryIndex (Spawn = { u8 playerEntryIndex, u8 room }).
    let (sseg, sbase) = seg_split(spawn_ptr);
    if sseg != 2 || count == 0 || sbase.checked_add(count * 2)? > scene.len() {
        return None;
    }

    // playerEntryList[spawnList[i].playerEntryIndex] (ActorEntry, 0x10 B).
    let (pseg, pbase) = seg_split(player_ptr);
    if pseg != 2 {
        return None;
    }
    let mut out = Vec::with_capacity(count * SPAWN_RECORD);
    for i in 0..count {
        let entry_index = scene[sbase + i * 2] as usize;
        if entry_index >= count {
            return None;
        }
        let a = pbase.checked_add(entry_index * 0x10)?;
        if a + 0x10 > scene.len() {
            return None;
        }
        // Spawn { playerEntryIndex, room }: the blob carries the entry only; the room it starts in
        // is a runtime constant of the entrance (game/src/scene_runtime.rs).
        eprintln!("  spawn {i}: player entry {entry_index}, room {}", scene[sbase + i * 2 + 1]);
        for o in [0x02, 0x04, 0x06, 0x08, 0x0A, 0x0C, 0x0E] {
            out.extend_from_slice(&be_s16(scene, a + o).to_le_bytes());
        }
    }
    Some(out)
}

/// Extract a room's fixed "prerender" camera, used to composite 3D actors over a
/// Type-1 pre-rendered background. It is `BgCamInfo[0].bgCamFuncData` reached via
/// the collision header's `bgCamList` (+0x20). `BgCamFuncData`: `pos` Vec3s @0x00,
/// `rot` Vec3s @0x06 (s16 binang pitch/yaw/roll), `fov` s16 @0x0C (degrees*100).
///
/// Returns 16 bytes LE: `eye(x,y,z)`, `rot(pitch,yaw,roll)`, `fov`, pad (8 x s16).
///
/// A scene whose camera the player toggles (`SCENE_CAM_TYPE_FIXED_TOGGLE_VIEWPOINT`, SCENE_CMD_MISC_SETTINGS) gets `BgCamInfo[1]`,
/// its pivot view, in 16 more.
pub fn extract_bgcam(segs: &Segments) -> Option<Vec<u8>> {
    let mut out = extract_bgcam_entry(segs, 0, false)?;
    let (scene, _) = segs.resolve(0x0200_0000)?;
    if scene.chunks_exact(8).take_while(|c| c[0] != CMD_END).any(|c| c[0] == 0x19 && c[1] == 0x20) {
        out.extend(extract_bgcam_entry(segs, 1, false)?);
    }
    Some(out)
}

/// Native viewpoint camera including room image override and Data4 flags.
/// The existing fixed-camera output remains byte-identical at 16 bytes.
pub fn extract_viewpoint_camera(segs: &Segments, index: usize) -> Option<Vec<u8>> {
    extract_bgcam_entry(segs, index, true)
}

fn extract_bgcam_entry(segs: &Segments, index: usize, extended: bool) -> Option<Vec<u8>> {
    let (scene, scene_off) = segs.resolve(0x0200_0000)?;
    if scene_off != 0 {
        return None;
    }
    // Collision-header command (0x03) -> CollisionHeader.
    let mut off = 0usize;
    let mut col_ptr: Option<u32> = None;
    while off + 8 <= scene.len() {
        match scene[off] {
            CMD_END => break,
            CMD_COL_HEADER => {
                col_ptr = Some(be_u32(scene, off + 4));
                break;
            }
            _ => {}
        }
        off += 8;
    }
    let (seg, hdr_off) = seg_split(col_ptr?);
    if seg != 2 || hdr_off + COLLISION_HEADER_SIZE > scene.len() {
        return None;
    }
    // bgCamList (+0x20) -> BgCamInfo[0] { u16 setting, s16 count, ptr data }.
    let (bseg, bcam) = seg_split(be_u32(scene, hdr_off + 0x20));
    let entry = bcam.checked_add(index.checked_mul(8)?)?;
    // Scene camera records precede their polygon surface table. Reject an
    // index whose descriptor reaches the next collision resource.
    let (surface_seg, surfaces) = seg_split(be_u32(scene, hdr_off + 0x1c));
    if bseg != 2 || entry.checked_add(8)? > scene.len()
        || (extended && (surface_seg != 2 || entry + 8 > surfaces)) {
        return None;
    }
    let count = be_s16(scene, entry + 2);
    let (dseg, d) = seg_split(be_u32(scene, entry + 4));
    if dseg != 2 || d.checked_add(if extended { 0x12 } else { 0x0e })? > scene.len()
        || (extended && count < 3) {
        return None;
    }
    // BgCamFuncData: pos@0x00, rot@0x06, fov@0x0C (s16 each).
    let fields = [0x00, 0x02, 0x04, 0x06, 0x08, 0x0A, 0x0C];
    let mut out = Vec::with_capacity(16);
    for o in fields {
        out.extend_from_slice(&be_s16(scene, d + o).to_le_bytes());
    }
    if extended {
        out.extend_from_slice(&be_s16(scene, d + 0x0e).to_le_bytes());
        out.extend_from_slice(&be_s16(scene, d + 0x10).to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
    } else {
        out.extend_from_slice(&0i16.to_le_bytes()); // pad to 16 B
    }
    eprintln!(
        "BGCAM: eye=({},{},{}) rot=({},{},{}) fov={}",
        be_s16(scene, d),
        be_s16(scene, d + 2),
        be_s16(scene, d + 4),
        be_s16(scene, d + 6),
        be_s16(scene, d + 8),
        be_s16(scene, d + 0x0A),
        be_s16(scene, d + 0x0C),
    );
    Some(out)
}

pub fn extract_col(segs: &Segments) -> Option<Vec<u8>> {
    // Scene data is segment 2; the header starts at offset 0.
    let (scene, scene_off) = segs.resolve(0x0200_0000)?;
    if scene_off != 0 {
        // The scene must be bound at the base of segment 2 (it is in main.rs).
        return None;
    }

    // ── 1. Find the collision-header command (8-byte commands; u32 at +4). ──
    let mut off = 0usize;
    let mut col_ptr: Option<u32> = None;
    while off + 8 <= scene.len() {
        let cmd = scene[off];
        if cmd == CMD_END {
            break;
        }
        if cmd == CMD_COL_HEADER {
            col_ptr = Some(be_u32(scene, off + 4));
            break;
        }
        off += 8;
    }
    let col_ptr = col_ptr?;

    extract_col_header(segs, col_ptr, Some(scene))
}

/// Original object_box gTreasureChestCol, authored offset0x5FC8 in segment6.
/// Uses the existing COL writer; object bytes are not mistaken for scene cmds.
/// No scene exits or water metadata is fabricated for this original object.
pub fn extract_box_col(segs: &Segments) -> Option<Vec<u8>> {
    let (object, offset) = segs.resolve(0x0600_5fc8)?;
    if offset + COLLISION_HEADER_SIZE > object.len() || be_u16(object, offset + 0x24) != 0 {
        return None;
    }
    extract_col_header(segs, 0x0600_5fc8, None)
}

/// Original Bg_Ydan_Sp floor collision, object_ydan_objects.xml0x6460.
/// Retain raw local vertices: actor scale.1 and its eight per-tick rim edits
/// belong to the runtime Dyna owner, not an offline baked collision variant.
pub fn extract_web_floor_col(segs: &Segments) -> Option<Vec<u8>> {
    let (object, offset) = segs.resolve(0x0600_6460)?;
    if offset + COLLISION_HEADER_SIZE > object.len()
        || be_u16(object, offset + 0x0c) < 15
        || be_u16(object, offset + 0x24) != 0 { return None; }
    extract_col_header(segs, 0x0600_6460, None)
}

/// Original Bg_Treemouth collision, `gDekuTreeMouthCol` (object_spot04_objects.xml 0xE94). Raw local
/// vertices: the actor's scale of 1 is applied by the runtime, not baked here.
pub fn extract_mouth_col(segs: &Segments) -> Option<Vec<u8>> {
    let (object, offset) = segs.resolve(0x0600_0e94)?;
    if offset + COLLISION_HEADER_SIZE > object.len() || be_u16(object, offset + 0x24) != 0 {
        return None;
    }
    extract_col_header(segs, 0x0600_0e94, None)
}

fn extract_col_header(segs: &Segments, col_ptr: u32, scene_commands: Option<&[u8]>) -> Option<Vec<u8>> {
    let (scene, hdr_off) = segs.resolve(col_ptr)?;
    let (seg, _) = seg_split(col_ptr);
    if hdr_off + COLLISION_HEADER_SIZE > scene.len() {
        return None;
    }
    let min_y = be_s16(scene, hdr_off + 0x02);
    let max_y = be_s16(scene, hdr_off + 0x08);
    let num_verts = be_u16(scene, hdr_off + 0x0C) as usize;
    let vtx_ptr = be_u32(scene, hdr_off + 0x10);
    let num_polys = be_u16(scene, hdr_off + 0x14) as usize;
    let poly_ptr = be_u32(scene, hdr_off + 0x18);
    if seg_split(vtx_ptr).0 != seg || seg_split(poly_ptr).0 != seg
        || seg_split(vtx_ptr).1.checked_add(num_verts.checked_mul(VTX_SIZE)?)? > scene.len()
        || seg_split(poly_ptr).1.checked_add(num_polys.checked_mul(POLY_SIZE)?)? > scene.len() {
        return None;
    }
    let num_wb = be_u16(scene, hdr_off + 0x24) as usize;
    let wb_ptr = be_u32(scene, hdr_off + 0x28);

    // ── 3. Vertices (Vec3s[]). Stop early on any out-of-range entry so a
    //       malformed table truncates rather than panicking. ──
    let mut verts: Vec<Vertex> = Vec::with_capacity(num_verts);
    let vtx_base = (vtx_ptr & 0x00FF_FFFF) as usize;
    for i in 0..num_verts {
        let vo = vtx_base + i * VTX_SIZE;
        if vo + VTX_SIZE > scene.len() {
            break;
        }
        verts.push(Vertex {
            x: be_s16(scene, vo),
            y: be_s16(scene, vo + 2),
            z: be_s16(scene, vo + 4),
        });
    }

    // ── 4. Polygons (CollisionPoly[]). Mask the low 13 bits off the flag
    //       words to recover the vertex indices. ──
    let mut polys: Vec<Poly> = Vec::with_capacity(num_polys);
    let poly_base = (poly_ptr & 0x00FF_FFFF) as usize;
    for i in 0..num_polys {
        let po = poly_base + i * POLY_SIZE;
        if po + POLY_SIZE > scene.len() {
            break;
        }
        let ty = be_u16(scene, po);
        // Keep the N64 flag bits (see the module docs): the runtime's camera
        // line tests honour COLPOLY_IGNORE_CAMERA and the entity checks honour
        // COLPOLY_IGNORE_ENTITY, exactly as `z_bgcheck.c` does.
        let v0 = be_u16(scene, po + 2);
        let v1 = be_u16(scene, po + 4) & 0x3FFF;
        let v2 = be_u16(scene, po + 6) & 0x1FFF;
        polys.push(Poly {
            v0,
            v1,
            v2,
            ty,
            nx: be_s16(scene, po + 8),
            ny: be_s16(scene, po + 10),
            nz: be_s16(scene, po + 12),
            dist: be_s16(scene, po + 14),
        });
    }

    // ── 5. Water boxes (optional). N64 WaterBox is 16 B; we keep 5 s16 fields
    //       and drop the `properties` u32. ──
    let mut water_boxes: Vec<WaterBox> = Vec::with_capacity(num_wb);
    if num_wb > 0 && wb_ptr != 0 {
        let wb_base = (wb_ptr & 0x00FF_FFFF) as usize;
        for i in 0..num_wb {
            let wo = wb_base + i * WATERBOX_SIZE;
            if wo + WATERBOX_SIZE > scene.len() {
                break;
            }
            let properties = be_u32(scene, wo + 12);
            water_boxes.push(WaterBox {
                props: ((properties >> 13) & 0x3F
                    | (((properties >> 19) & 1) | u32::from(WATER_OFF.load(std::sync::atomic::Ordering::Relaxed))) << 6
                    | (properties & 0xFF) << 7) as u16,
                x_min: be_s16(scene, wo),
                y_surface: be_s16(scene, wo + 2),
                z_min: be_s16(scene, wo + 4),
                x_length: be_s16(scene, wo + 6),
                z_length: be_s16(scene, wo + 8),
            });
        }
    }

    // ── 6. Surface types (2 x u32 each). The N64 header carries no count;
    //       OoT indexes it by `CollisionPoly.type`, so the table is exactly
    //       `max(type) + 1` entries long. ──
    let surf_ptr = be_u32(scene, hdr_off + 0x1C);
    let num_surf = polys.iter().map(|p| p.ty as usize + 1).max().unwrap_or(0);
    let mut surface_types: Vec<(u32, u32)> = Vec::with_capacity(num_surf);
    let (sseg, surf_base) = seg_split(surf_ptr);
    if sseg == seg {
        for i in 0..num_surf {
            let so = surf_base + i * 8;
            if so + 8 > scene.len() {
                break;
            }
            surface_types.push((be_u32(scene, so), be_u32(scene, so + 4)));
        }
    }

    // ── 7. BgCamInfo settings: `bgCamList[i].setting` for every camera index
    //       the surface types reference (`SurfaceType_GetBgCamIndex` = data0 & 0xFF). ──
    let num_bgcam = surface_types
        .iter()
        .map(|(d0, _)| (d0 & 0xFF) as usize + 1)
        .max()
        .unwrap_or(0);
    let mut bgcam_settings: Vec<u16> = Vec::with_capacity(num_bgcam);
    // Each BgCamInfo's `bgCamFuncData` (pos, rot, fov, the timer/flags word, the next word: 9 x s16) when it has the 3+ entries a
    // position-carrying camera reads (`Camera_GetBgCamFuncData`: the start cameras' Camera_Unique0, Camera_Fixed2/Fixed4); zeros otherwise.
    let mut bgcam_data: Vec<[i16; 9]> = Vec::with_capacity(num_bgcam);
    // The cameras whose bgCamFuncData is a list of more than 3 points (CAM_SET_CRAWLSPACE: Camera_Subj4 reads points[1] and
    // points[count - 2] through Camera_GetBgCamFuncDataUnderPlayer and its count): index, every point.
    let mut bgcam_lines: Vec<(u16, Vec<i16>)> = Vec::new();
    let (bseg, bcam_base) = seg_split(be_u32(scene, hdr_off + 0x20));
    if bseg == seg {
        for i in 0..num_bgcam {
            let bo = bcam_base + i * 8;
            if bo + 8 > scene.len() {
                break;
            }
            bgcam_settings.push(be_u16(scene, bo));
            let count = be_s16(scene, bo + 2);
            let (dseg, d) = seg_split(be_u32(scene, bo + 4));
            let mut data = [0i16; 9];
            if count >= 3 && dseg == seg && d + 0x12 <= scene.len() {
                for (k, v) in data.iter_mut().enumerate() {
                    *v = be_s16(scene, d + k * 2);
                }
            }
            if count > 3 && dseg == seg && d + count as usize * 6 <= scene.len() {
                bgcam_lines.push((i as u16, (0..count as usize * 3).map(|k| be_s16(scene, d + k * 2)).collect()));
            }
            bgcam_data.push(data);
        }
    }

    // ── 8. Exit list (scene cmd 0x13, `Scene_CommandExitList`): u16 entrance
    //       indices. No count on the N64 either; polys reference it 1-based via
    //       `SurfaceType_GetExitIndex` (data0 >> 8 & 0x1F), so keep `max` entries. ──
    let num_exits = surface_types
        .iter()
        .map(|(d0, _)| ((d0 >> 8) & 0x1F) as usize)
        .max()
        .unwrap_or(0);
    let mut exits: Vec<u16> = Vec::with_capacity(num_exits);
    let mut off = 0usize;
    let mut exit_ptr: Option<u32> = None;
    let commands = scene_commands.unwrap_or(&[]);
    while off + 8 <= commands.len() {
        match commands[off] {
            CMD_END => break,
            CMD_EXIT_LIST => exit_ptr = Some(be_u32(commands, off + 4)),
            _ => {}
        }
        off += 8;
    }
    if let Some(ptr) = exit_ptr {
        let (eseg, ebase) = seg_split(ptr);
        if eseg == 2 {
            for i in 0..num_exits {
                if ebase + i * 2 + 2 > scene.len() {
                    break;
                }
                exits.push(be_u16(scene, ebase + i * 2));
            }
        }
    }

    eprintln!(
        "COL: {} verts, {} polys, {} water boxes, {} surface types, {} bgcam settings {:?}, {} exits {:?}",
        verts.len(),
        polys.len(),
        water_boxes.len(),
        surface_types.len(),
        bgcam_settings.len(),
        bgcam_settings,
        exits.len(),
        exits
    );

    Some(write_col(
        &verts,
        &polys,
        &water_boxes,
        &surface_types,
        &bgcam_settings,
        &exits,
        &bgcam_data,
        &bgcam_lines,
        min_y,
        max_y,
    ))
}

/// Serialize parsed collision into a COL v2 blob (little-endian, 4-aligned).
fn write_col(
    verts: &[Vertex],
    polys: &[Poly],
    water: &[WaterBox],
    surface_types: &[(u32, u32)],
    bgcam_settings: &[u16],
    exits: &[u16],
    bgcam_data: &[[i16; 9]],
    bgcam_lines: &[(u16, Vec<i16>)],
    min_y: i16,
    max_y: i16,
) -> Vec<u8> {
    let num_verts = verts.len();
    let num_polys = polys.len();
    let num_wb = water.len();

    let verts_size = num_verts * 6;
    let verts_size_padded = (verts_size + 3) & !3;
    let tail = 4 + 2 * (bgcam_settings.len() + exits.len()) + 4 + 18 * bgcam_data.len()
        + 8 + bgcam_lines.iter().map(|(_, p)| 4 + 2 * p.len()).sum::<usize>();
    let total =
        16 + verts_size_padded + num_polys * 16 + num_wb * 12 + surface_types.len() * 8 + ((tail + 3) & !3);

    let mut out: Vec<u8> = Vec::with_capacity(total);

    // ── Header (16 B) ──
    out.extend_from_slice(b"COL\x02");
    push_u16(&mut out, num_verts as u16);
    push_u16(&mut out, num_polys as u16);
    push_u16(&mut out, num_wb as u16);
    push_s16(&mut out, min_y);
    push_s16(&mut out, max_y);
    push_u16(&mut out, surface_types.len() as u16);

    // ── Vertices (6 B each, then pad to 4-byte align) ──
    for v in verts {
        push_s16(&mut out, v.x);
        push_s16(&mut out, v.y);
        push_s16(&mut out, v.z);
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }

    // ── Polygons (16 B each) ──
    for p in polys {
        push_u16(&mut out, p.v0);
        push_u16(&mut out, p.v1);
        push_u16(&mut out, p.v2);
        push_u16(&mut out, p.ty);
        push_s16(&mut out, p.nx);
        push_s16(&mut out, p.ny);
        push_s16(&mut out, p.nz);
        push_s16(&mut out, p.dist);
    }

    // ── Water boxes (12 B each) ──
    for w in water {
        push_s16(&mut out, w.x_min);
        push_s16(&mut out, w.y_surface);
        push_s16(&mut out, w.z_min);
        push_s16(&mut out, w.x_length);
        push_s16(&mut out, w.z_length);
        push_u16(&mut out, w.props);
    }

    // ── Surface types (8 B each, raw N64 words) ──
    for (d0, d1) in surface_types {
        out.extend_from_slice(&d0.to_le_bytes());
        out.extend_from_slice(&d1.to_le_bytes());
    }

    // ── Tail: camera settings + exit list ──
    push_u16(&mut out, bgcam_settings.len() as u16);
    push_u16(&mut out, exits.len() as u16);
    for s in bgcam_settings {
        push_u16(&mut out, *s);
    }
    for e in exits {
        push_u16(&mut out, *e);
    }
    // The cameras' bgCamFuncData, tagged so readers of blobs cooked before it see none.
    out.extend_from_slice(b"CAMD");
    for d in bgcam_data {
        for v in d {
            push_s16(&mut out, *v);
        }
    }
    // The crawl lines (every point of a camera with more than 3), tagged the same way.
    out.extend_from_slice(b"CAMP");
    push_u16(&mut out, bgcam_lines.len() as u16);
    push_u16(&mut out, 0);
    for (idx, points) in bgcam_lines {
        push_u16(&mut out, *idx);
        push_u16(&mut out, (points.len() / 3) as u16);
        for v in points {
            push_s16(&mut out, *v);
        }
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }

    debug_assert_eq!(out.len(), total);
    append_grid(&mut out, verts, polys);
    out
}

/// Append the XZ lookup grid (OoT walks `StaticLookup` subdivisions; scanning
/// every poly per query was ~19% of a gameplay frame): square cells of
/// `1 << shift` units, at most 32x32 of them over the polys' XZ extent (36x36 for
/// Hyrule Field, the one scene past 0x4000 units: at 32 its cells are 1,024 units
/// and hold 129 polys by the forest's exit, at 36 half that), each
/// listing (ascending) every poly whose XZ bounding box grown by the queries'
/// 1-unit `chkDist` touches it. Layout, 4-aligned, after the tail:
/// `nx u16, nz u16, min_x s16, min_z s16, shift u16, pad u16, entries u32,
/// cell_start u16[nx*nz + 1] (pad 4), entry u16[entries] (pad 4)`, then the
/// footer `offset u32, "GRID"`. Readers without grid support ignore it.
fn append_grid(out: &mut Vec<u8>, verts: &[Vertex], polys: &[Poly]) {
    if polys.is_empty() {
        return;
    }
    let bbox: Vec<[i32; 4]> = polys
        .iter()
        .map(|p| {
            let v: Vec<&Vertex> = [p.v0, p.v1, p.v2]
                .iter()
                .map(|&i| &verts[(i & 0x1FFF) as usize])
                .collect();
            let (x0, x1) = (v.iter().map(|v| v.x as i32).min().unwrap(), v.iter().map(|v| v.x as i32).max().unwrap());
            let (z0, z1) = (v.iter().map(|v| v.z as i32).min().unwrap(), v.iter().map(|v| v.z as i32).max().unwrap());
            [x0 - 1, x1 + 1, z0 - 1, z1 + 1]
        })
        .collect();
    let min_x = bbox.iter().map(|b| b[0]).min().unwrap();
    let max_x = bbox.iter().map(|b| b[1]).max().unwrap();
    let min_z = bbox.iter().map(|b| b[2]).min().unwrap();
    let max_z = bbox.iter().map(|b| b[3]).max().unwrap();
    let extent = (max_x - min_x).max(max_z - min_z) + 1;
    let mut shift = 4u32;
    let most = if extent > 0x4000 { 36 } else { 32 };
    while (extent >> shift) >= most {
        shift += 1;
    }
    let nx = ((max_x - min_x) >> shift) as usize + 1;
    let nz = ((max_z - min_z) >> shift) as usize + 1;
    let mut cells: Vec<Vec<u16>> = vec![Vec::new(); nx * nz];
    for (i, b) in bbox.iter().enumerate() {
        for cz in ((b[2] - min_z) >> shift)..=((b[3] - min_z) >> shift) {
            for cx in ((b[0] - min_x) >> shift)..=((b[1] - min_x) >> shift) {
                cells[cz as usize * nx + cx as usize].push(i as u16);
            }
        }
    }
    let entries: usize = cells.iter().map(|c| c.len()).sum();
    if entries > u16::MAX as usize {
        return;
    }
    let start = out.len() as u32;
    push_u16(out, nx as u16);
    push_u16(out, nz as u16);
    push_s16(out, min_x as i16);
    push_s16(out, min_z as i16);
    push_u16(out, shift as u16);
    push_u16(out, 0);
    out.extend_from_slice(&(entries as u32).to_le_bytes());
    let mut acc = 0u16;
    for c in &cells {
        push_u16(out, acc);
        acc += c.len() as u16;
    }
    push_u16(out, acc);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    for c in &cells {
        for &i in c {
            push_u16(out, i);
        }
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(b"GRID");
    println!("  collision grid: {nx}x{nz} cells of {} units, {entries} entries", 1 << shift);
}

#[inline]
fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[inline]
fn push_s16(v: &mut Vec<u8>, x: i16) {
    v.extend_from_slice(&x.to_le_bytes());
}

#[cfg(test)]
mod spawn_tests {
    use super::*;

    fn scene() -> Segments {
        let mut bytes = vec![0u8; 0x90];
        bytes[0] = 0x00;
        bytes[1] = 2;
        bytes[4..8].copy_from_slice(&0x0200_0040u32.to_be_bytes());
        bytes[8] = 0x06;
        bytes[12..16].copy_from_slice(&0x0200_0080u32.to_be_bytes());
        bytes[16] = CMD_END;
        bytes[0x42..0x44].copy_from_slice(&11i16.to_be_bytes());
        bytes[0x52..0x54].copy_from_slice(&22i16.to_be_bytes());
        bytes[0x4E..0x50].copy_from_slice(&0x0e05i16.to_be_bytes());
        bytes[0x80..0x84].copy_from_slice(&[1, 0, 0, 0]);
        let mut segs = Segments::new();
        segs.set(2, bytes);
        segs
    }

    #[test]
    fn every_spawn_uses_its_player_entry_index() {
        let segs = scene();
        let all = extract_spawns(&segs).unwrap();
        assert_eq!(all.len(), 2 * SPAWN_RECORD);
        assert_eq!(&all[0..2], &22i16.to_le_bytes());
        assert_eq!(&all[SPAWN_RECORD..SPAWN_RECORD + 2], &11i16.to_le_bytes());
        // Spawn 1 uses entry 0 (at 0x40, params at +0x0E); spawn 0 uses entry 1 (at 0x50), which has none.
        assert_eq!(&all[SPAWN_RECORD + 12..SPAWN_RECORD + 14], &0x0e05i16.to_le_bytes());
        assert_eq!(&all[12..14], &0i16.to_le_bytes());
        assert_eq!(extract_spawn(&segs).unwrap(), all[0..12]);
    }

    #[test]
    fn bad_spawn_entry_is_rejected() {
        let mut segs = scene();
        let (bytes, _) = segs.resolve(0x0200_0000).unwrap();
        let mut bytes = bytes.to_vec();
        bytes[0x80] = 2;
        segs.set(2, bytes);
        assert!(extract_spawns(&segs).is_none());
    }
}

/// The floor triangles of a scene's collision (the scene file bound at segment 2, its header at offset 0): every
/// polygon `z_bgcheck.c` files as a floor (normal y above 0.5) that entities collide with (no `COLPOLY_IGNORE_ENTITY`),
/// as world-space vertex triples. For the cook's stand-in of `BgCheck_EntityRaycastDown4` (instances.rs).
pub fn scene_floors(scene: &[u8]) -> Vec<[[f64; 3]; 3]> {
    let mut off = 0usize;
    let mut col_ptr = None;
    while off + 8 <= scene.len() && scene[off] != CMD_END {
        if scene[off] == CMD_COL_HEADER {
            col_ptr = Some(be_u32(scene, off + 4));
            break;
        }
        off += 8;
    }
    let Some(col_ptr) = col_ptr else { return Vec::new() };
    let hdr = seg_split(col_ptr).1;
    if hdr + COLLISION_HEADER_SIZE > scene.len() {
        return Vec::new();
    }
    let num_verts = be_u16(scene, hdr + 0x0C) as usize;
    let vtx = seg_split(be_u32(scene, hdr + 0x10)).1;
    let num_polys = be_u16(scene, hdr + 0x14) as usize;
    let polys = seg_split(be_u32(scene, hdr + 0x18)).1;
    let vertex = |i: usize| -> Option<[f64; 3]> {
        let o = vtx + i * VTX_SIZE;
        (i < num_verts && o + VTX_SIZE <= scene.len())
            .then(|| [0, 2, 4].map(|k| f64::from(be_s16(scene, o + k))))
    };
    let mut out = Vec::new();
    for i in 0..num_polys {
        let po = polys + i * POLY_SIZE;
        if po + POLY_SIZE > scene.len() {
            break;
        }
        let flags = be_u16(scene, po + 2);
        if flags & 0x4000 != 0 || f64::from(be_s16(scene, po + 10)) <= 0.5 * 32767.0 {
            continue;
        }
        let ids = [flags & 0x1FFF, be_u16(scene, po + 4) & 0x1FFF, be_u16(scene, po + 6) & 0x1FFF];
        if let [Some(a), Some(b), Some(c)] = ids.map(|v| vertex(usize::from(v))) {
            out.push([a, b, c]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::rom::Rom;

    /// `object_bwall_Col_000118` (Bg_Breakwall wall types 0 and 1): the game's pool box for the wall (`room_puzzles::BREAKWALL_HALF`,
    /// `BREAKWALL_LIFT`, `BREAKWALL_SURFACE`) is this plane at the actor's scale of 0.1.
    #[test]
    fn the_bombable_wall_collision_is_one_plane_when_the_rom_is_present() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom, csv) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        let Ok(rom) = Rom::load(&rom, &csv) else { return };
        let o = rom.file_by_name("object_bwall").unwrap();
        let s16 = |p: usize| i16::from_be_bytes([o[p], o[p + 1]]);
        let u16b = |p: usize| u16::from_be_bytes([o[p], o[p + 1]]);
        let u32b = |p: usize| u32::from_be_bytes([o[p], o[p + 1], o[p + 2], o[p + 3]]);
        let h = 0x118;
        // Bounds: x -1000..1000, y -100..2000, z 0 (a plane facing +z), four vertices, two polygons, one surface type, no water.
        assert_eq!([s16(h), s16(h + 2), s16(h + 4), s16(h + 6), s16(h + 8), s16(h + 10)], [-1000, -100, 0, 1000, 2000, 0]);
        assert_eq!((u16b(h + 12), u16b(h + 20), u16b(h + 36)), (4, 2, 0));
        let (vtx, poly, surface) = ((u32b(h + 16) & 0xff_ffff) as usize, (u32b(h + 24) & 0xff_ffff) as usize, (u32b(h + 28) & 0xff_ffff) as usize);
        for i in 0..4 {
            let v = [s16(vtx + 6 * i), s16(vtx + 6 * i + 2), s16(vtx + 6 * i + 4)];
            assert!(v[0].abs() == 1000 && (v[1] == -100 || v[1] == 2000) && v[2] == 0, "vertex {i} {v:?}");
        }
        for i in 0..2 {
            let p = poly + 16 * i;
            assert_eq!((u16b(p), s16(p + 8), s16(p + 10), s16(p + 12), s16(p + 14)), (0, 0, 0, 0x7fff, 0), "polygon {i}");
        }
        assert_eq!((u32b(surface), u32b(surface + 4)), (0, 0x7cb));
    }
}
