//! Static display-list actors baked into a room's PRM.
//!
//! Rocks, bushes, direction signposts and bean soil never move, so the cook
//! places every instance at its spawn point, transforms the model's vertices and
//! normals into room space and appends the result as ordinary chunks after the
//! room's own. The runtime then gets the room renderer's chunk cull, backface
//! cull and per-chunk projection for free, and pays no per-actor matrix setup.
//!
//! Each instance is recorded in an `INST` trailer (see [`prm::append_inst_section`])
//! so the runtime can hide one (a lifted rock, a cut bush): `first` and `count`
//! name its chunks, `entry`/`sub` the ROM actor-list entry it came from
//! (`sub` numbers the members of an `Obj_Mure2` ring).

use std::collections::HashMap;

use crate::actor::{self, Actor};
use crate::dl::Extractor;
use crate::model::{Chunk, Ps1Texture, Rgba, Vtx, TRI_LIT};
use crate::rom::{Rom, Segments};
use crate::skin;

/// Instance kinds. The runtime mask (`OOT_KINDS`) uses these as bit numbers.
pub const KIND_ROCK: u8 = 0;
pub const KIND_BUSH: u8 = 1;
pub const KIND_DIRSIGN: u8 = 2;
pub const KIND_SOIL: u8 = 3;
pub const KIND_BOULDER: u8 = 4;
/// An `En_Wood02` tree or bush, and one of the types drawn at scale 1.5 (`EnWood02_Init`), which also cull farther.
pub const KIND_TREE: u8 = 5;
pub const KIND_TREE_LARGE: u8 = 6;
const NUM_KINDS: usize = 7;
/// Added to the kind of an instance baked from a cutscene layer's actor list (`--bake-layer`): drawn only while that
/// cutscene plays (the runtime switches them on and the default layer's off), and culled at the distances the actors
/// take in a cutscene (`EnKusa_Init`, `EnIshi_Init`: `cullingVolumeDistance += 1000` while `csCtx.state` is not idle).
pub const KIND_LAYER: u8 = 8;

/// Where a model's display lists live (the same `--obj-model` arguments the standalone actor cook takes), the env colour
/// the actor's draw sets before them, and whether the actor draws them with an alpha edge (the trees' translucent
/// canopies and bushes, `Gfx_SetupDL_25Xlu`).
struct Model {
    obj: &'static str,
    keep: Option<&'static str>,
    binds: &'static [(usize, &'static str)],
    dl_offs: &'static [u32],
    env: Option<[u8; 3]>,
    cutout: bool,
}

const fn model(obj: &'static str, keep: Option<&'static str>, binds: &'static [(usize, &'static str)], dl_offs: &'static [u32]) -> Model {
    Model { obj, keep, binds, dl_offs, env: None, cutout: false }
}

/// `EnWood02_Draw`: the opaque list (`D_80B3BF54`) then the translucent one (`D_80B3BF70`) under the env colour, or the
/// first alone as translucent where the second is NULL (the bushes).
const fn wood(dl_offs: &'static [u32], env: [u8; 3]) -> Model {
    Model { obj: "object_wood02", keep: None, binds: &[], dl_offs, env: Some(env), cutout: true }
}

const FIELD_KEEP: &[(usize, &str)] = &[(5, "gameplay_field_keep")];

const MODEL_ROCK: usize = 0;
const MODEL_BUSH: usize = 1;
const MODEL_TREE_CONICAL: usize = 5;
const MODEL_TREE_OVAL_GREEN: usize = 6;
const MODEL_TREE_OVAL_YELLOW: usize = 7;
const MODEL_TREE_KAKARIKO: usize = 8;
const MODEL_WOOD_BUSH_GREEN: usize = 9;
const MODEL_WOOD_BUSH_BLACK: usize = 10;

const MODELS: [Model; 11] = [
    // gFieldKakeraDL (En_Ishi, Obj_Hana type 1), gameplay_field_keep on segment 5.
    model("gameplay_field_keep", None, FIELD_KEEP, &[0xA880]),
    // gFieldBushDL (Obj_Hana type 2, En_Kusa type 0).
    model("gameplay_field_keep", None, FIELD_KEEP, &[0xB9D0]),
    // gSignDirectionalDL (En_A_Obj type 10), gameplay_keep on segment 4.
    model("gameplay_keep", Some("gameplay_keep"), &[], &[0x3DAC0]),
    // gMagicBeanSoftSoilDL (Obj_Bean).
    model("object_mamenoki", None, &[], &[0x650]),
    // gRollingRockDL (En_Goroiwa).
    model("object_goroiwa", None, &[], &[0x6B0]),
    // En_Wood02 draw types 0..4: the conical tree (env white), the oval tree in green (50, 170, 70) and in yellow
    // (180, 155, 0), the adult Kakariko tree, the green bush and the black bush.
    wood(&[0x78D0, 0x7968], [255, 255, 255]),
    wood(&[0x7CA0, 0x7D38], [50, 170, 70]),
    wood(&[0x7CA0, 0x7D38], [180, 155, 0]),
    wood(&[0x80D0, 0x81A8], [255, 255, 255]),
    wood(&[0x90], [255, 255, 255]),
    wood(&[0x340], [255, 255, 255]),
];

const EN_ISHI: u16 = 0x014E;
const OBJ_HANA: u16 = 0x014F;
const EN_A_OBJ: u16 = 0x0039;
const OBJ_BEAN: u16 = 0x0126;
const OBJ_MURE2: u16 = 0x0151;

/// One placed instance: kind, uniform scale, and the lift above the spawn point.
struct Placement {
    kind: u8,
    model: usize,
    scale: f64,
    y_off: f64,
}

/// Which static kind an actor is, with its `Actor_SetScale` and `shape.yOffset *
/// scale` (decomp: z_en_ishi, z_obj_hana, z_en_a_obj, z_obj_bean, z_en_goroiwa).
fn classify(id: u16, params: u16) -> Option<Placement> {
    let p = |kind: u8, scale, y_off| Some(Placement { kind, model: usize::from(kind), scale, y_off });
    match id {
        EN_ISHI if params & 1 == 0 => p(KIND_ROCK, 0.1, 5.8),
        OBJ_HANA if params & 3 == 1 => p(KIND_ROCK, 0.1, 5.8),
        OBJ_HANA if params & 3 == 2 => p(KIND_BUSH, 0.4, 0.0),
        EN_A_OBJ if params & 0xFF == 0x0A => p(KIND_DIRSIGN, 0.01, 0.0),
        OBJ_BEAN => p(KIND_SOIL, 0.1, 0.0),
        // En_Goroiwa is a live actor now (game/src/goroiwa.rs, its model is a chunk of gossip.prm): not baked.
        _ => None,
    }
}

/// Every kind is drawn by default (the boulder measured as cheap as the rest once
/// it draws through the room pass). The runtime can still hide single instances.
fn default_on(_kind: u8) -> bool {
    true
}

/// One `INST` record (8 bytes in the trailer).
pub struct Inst {
    pub entry: u16,
    pub sub: u8,
    pub kind: u8,
    pub on: bool,
    pub first: u16,
    pub count: u16,
}

/// The model of one kind, cooked once and shared by every instance.
pub struct Cooked {
    chunks: Vec<Chunk>,
    tex_base: usize,
}

/// The models cooked for one room, by index in `MODELS`.
pub type Models = HashMap<usize, Cooked>;

fn cook_model(rom: &Rom, m: &Model) -> (Vec<Chunk>, Vec<Ps1Texture>) {
    cook_object_as(rom, m.obj, m.keep, m.binds, m.dl_offs, m.env, m.cutout)
}

/// One object's display lists cooked into chunks and textures (the `--obj-model` cook without its PRM wrapper), colours
/// baked flat like the baked instances. `keep` binds segment 4, `binds` further segments.
pub fn cook_object(rom: &Rom, obj: &str, keep: Option<&str>, binds: &[(usize, &str)], dl_offs: &[u32]) -> (Vec<Chunk>, Vec<Ps1Texture>) {
    cook_object_as(rom, obj, keep, binds, dl_offs, None, false)
}

/// [`cook_object`] under the env colour the actor's draw sets (`env`), with every texture keeping its transparent texels
/// when the actor draws the lists with an alpha edge (`cutout`, as `--obj-model --cutout`).
fn cook_object_as(rom: &Rom, obj: &str, keep: Option<&str>, binds: &[(usize, &str)], dl_offs: &[u32], env: Option<[u8; 3]>,
    cutout: bool) -> (Vec<Chunk>, Vec<Ps1Texture>) {
    let mut segs = Segments::new();
    segs.set(6, rom.file_by_name(obj).unwrap_or_else(|e| crate::die(&e)));
    if let Some(k) = keep {
        segs.set(4, rom.file_by_name(k).unwrap_or_else(|e| crate::die(&e)));
    }
    for (n, name) in binds {
        segs.set(*n, rom.file_by_name(name).unwrap_or_else(|e| crate::die(&e)));
    }
    let mut ex = Extractor::new(&segs);
    ex.object_env = env;
    let addrs: Vec<u32> = dl_offs.iter().map(|o| 0x0600_0000 + o).collect();
    ex.extract_object_dls(&addrs);
    ex.compute_needs_alpha();
    if cutout {
        for texture in &mut ex.textures {
            texture.needs_alpha = true;
        }
    }
    let textures = ex.decode_textures();
    skin::bake_flat_colors(&mut ex.chunks, &textures);
    (std::mem::take(&mut ex.chunks), textures)
}

/// Place `ch` (model space) at `pos` with yaw `yaw` (OoT s16) and uniform `scale`:
/// positions rotate about Y (the engine's `rotate_y`, x' = c x + s z, z' = -s x + c z),
/// scale, then translate; the colour bytes of lit tris are signed normals and rotate
/// with the model. The bounding sphere is recomputed in room space.
fn place(ch: &Chunk, pos: [f64; 3], yaw: i16, scale: f64) -> Chunk {
    let a = (yaw as u16) as f64 / 65536.0 * std::f64::consts::TAU;
    let (s, c) = a.sin_cos();
    let rot = |x: f64, z: f64| (c * x + s * z, -s * x + c * z);
    let mut lit = vec![false; ch.verts.len()];
    for t in &ch.tris {
        if t.flags & TRI_LIT != 0 {
            for v in [t.v0, t.v1, t.v2] {
                if let Some(l) = lit.get_mut(v as usize) {
                    *l = true;
                }
            }
        }
    }
    let q = |v: f64| v.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
    let mut out = Chunk::default();
    for v in &ch.verts {
        let (x, z) = rot(v.x as f64 * scale, v.z as f64 * scale);
        out.verts.push(Vtx { x: q(x + pos[0]), y: q(v.y as f64 * scale + pos[1]), z: q(z + pos[2]) });
    }
    for (i, col) in ch.colors.iter().enumerate() {
        if lit.get(i).copied().unwrap_or(false) {
            let (nx, nz) = rot(col.r as i8 as f64, col.b as i8 as f64);
            let n8 = |v: f64| v.round().clamp(-128.0, 127.0) as i8 as u8;
            out.colors.push(Rgba { r: n8(nx), g: col.g, b: n8(nz), a: col.a });
        } else {
            out.colors.push(*col);
        }
    }
    out.uvs = ch.uvs.clone();
    out.uv_hi = ch.uv_hi.clone();
    out.tris = ch.tris.clone();
    // Bounding sphere: centre of the box, radius to the farthest vertex.
    let (mut lo, mut hi) = ([i32::MAX; 3], [i32::MIN; 3]);
    for v in &out.verts {
        for (k, w) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[k] = lo[k].min(w as i32);
            hi[k] = hi[k].max(w as i32);
        }
    }
    let cen = [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, (lo[2] + hi[2]) / 2];
    let mut r2 = 0i64;
    for v in &out.verts {
        let d = [v.x as i64 - cen[0] as i64, v.y as i64 - cen[1] as i64, v.z as i64 - cen[2] as i64];
        r2 = r2.max(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    }
    out.center = [cen[0] as i16, cen[1] as i16, cen[2] as i16];
    out.radius = ((r2 as f64).sqrt().ceil() as i32 + 1).min(i16::MAX as i32) as i16;
    out
}

/// Bake the room's static actors into `chunks`/`textures` (appended after the
/// room's own, whose ids and order stay put) and return the instance table.
/// `cooked` keeps each model cooked once per room (by index in `MODELS`), so a model the default layer and a cutscene
/// layer share ships its textures once.
pub fn bake(rom: &Rom, room: &str, chunks: &mut Vec<Chunk>, textures: &mut Vec<Ps1Texture>, cooked: &mut Models) -> Vec<Inst> {
    let Some(actors) = actor::room_actors(rom, room) else { return Vec::new() };
    let mut insts = Vec::new();
    let mut count = [0usize; NUM_KINDS];
    for (idx, a) in actors.iter().enumerate() {
        // Obj_Mure2 type 2 spawns a ring of eight rocks (ObjMure2_SetPosRockCircle:
        // radius 80, a step of 0x2000, the rocks share the spawner's yaw).
        let members: Vec<(u8, Actor)> = if a.id == OBJ_MURE2 && a.params & 3 == 2 {
            (0..8u8)
                .map(|i| {
                    let ang = (i as f64) * 0x2000 as f64 / 65536.0 * std::f64::consts::TAU;
                    let mut m = Actor { id: EN_ISHI, pos: a.pos, rot: a.rot, params: a.params & 0x0F00 };
                    m.pos[0] = a.pos[0] + (80.0 * ang.sin()).round() as i16;
                    m.pos[2] = a.pos[2] + (80.0 * ang.cos()).round() as i16;
                    (i, m)
                })
                .collect()
        } else {
            vec![(0u8, Actor { id: a.id, pos: a.pos, rot: a.rot, params: a.params })]
        };
        for (sub, m) in members {
            let Some(pl) = classify(m.id, m.params) else { continue };
            let k = pl.kind;
            let key = pl.model;
            if !cooked.contains_key(&key) {
                let (cs, ts) = cook_model(rom, &MODELS[key]);
                let tex_base = textures.len();
                textures.extend(ts);
                cooked.insert(key, Cooked { chunks: cs, tex_base });
            }
            let model = &cooked[&key];
            let first = chunks.len();
            let pos = [m.pos[0] as f64, m.pos[1] as f64 + pl.y_off, m.pos[2] as f64];
            for src in &model.chunks {
                let mut ch = place(src, pos, m.rot[1], pl.scale);
                for t in &mut ch.tris {
                    if t.tex_id != 0xFF {
                        t.tex_id = (t.tex_id as usize + model.tex_base).min(0xFE) as u8;
                    }
                }
                chunks.push(ch);
            }
            count[k as usize] += 1;
            insts.push(Inst {
                entry: idx as u16,
                sub,
                kind: k,
                on: default_on(k),
                first: first as u16,
                count: (chunks.len() - first) as u16,
            });
        }
    }
    let names = ["rock", "bush", "dirsign", "soil", "boulder"];
    let mut msg = String::new();
    for (i, n) in names.iter().enumerate() {
        if count[i] > 0 {
            let tris: usize = cooked.get(&i).map_or(0, |c| c.chunks.iter().map(|ch| ch.tris.len()).sum());
            let (verts, uniq) = cooked.get(&i).map_or((0, 0), |c| {
                let mut v = 0;
                let mut u = std::collections::HashSet::new();
                for ch in &c.chunks {
                    v += ch.verts.len();
                    for k in 0..ch.verts.len() {
                        let (p, c, t) = (ch.verts[k], ch.colors[k], ch.uvs[k]);
                        u.insert((p.x, p.y, p.z, c.r, c.g, c.b, c.a, t.u, t.v));
                    }
                }
                (v, u.len())
            });
            msg += &format!(" {}x {} ({} tris, {} verts, {} distinct)", count[i], n, tris, verts, uniq);
        }
    }
    println!("  instances:{msg}; textures now {}", textures.len());
    insts
}

// ── Cutscene-layer casts (`--bake-layer N`) ───────────────────────────────────
//
// A cutscene plays on its own scene layer (`SCENE_CMD_ALTERNATE_HEADER_LIST`), whose actor list replaces the default one
// for as long as it runs: the title's ride over Hyrule Field (spot00 layer 7) has its own trees and bushes, the new
// game's flight over Kokiri Forest (spot04 layer 7) its own bushes and rock ring. Their static props are baked like the
// default layer's, after them, as instances of kind + `KIND_LAYER` that are off by default: the runtime switches them on
// (and the default layer's off) while the cutscene draws the room.

const EN_KUSA_ID: u16 = 0x0125;
const EN_WOOD02: u16 = 0x0077;

/// `sSpawnDistance` and `sSpawnAngle` (z_en_wood02.c): where a spawner places its five offspring (entries 0..4), and
/// where it moves itself (entry 5).
const WOOD_SPAWN_DISTANCE: [f64; 6] = [707.0, 525.0, 510.0, 500.0, 566.0, 141.0];
const WOOD_SPAWN_ANGLE: [u16; 6] = [0x1FFF, 0x4C9E, 0x77F5, 0xA5C9, 0xD6C3, 0xA000];

/// `sScatteredShrubInfo` (z_obj_mure2.c): radius and angle of each of the twelve bushes of a scattered group.
const MURE2_SCATTERED: [(f64, u16); 12] = [
    (40.0, 0x0666), (40.0, 0x2CCC), (40.0, 0x5999), (40.0, 0x8666), (20.0, 0xC000), (80.0, 0x1333),
    (80.0, 0x4000), (80.0, 0x6CCC), (80.0, 0x9333), (80.0, 0xACCC), (80.0, 0xC666), (60.0, 0xE000),
];

/// One drawn prop of a layer actor: its model, kind, position (before the floor snap), yaw, scale, the draw lift above
/// its floor, and how far above its position the floor search starts (`None`: placed as is).
struct Member {
    model: usize,
    kind: u8,
    pos: [f64; 3],
    yaw: i16,
    scale: f64,
    y_off: f64,
    snap: Option<f64>,
}

fn sin_s(a: u16) -> f64 {
    (f64::from(a) / 65536.0 * std::f64::consts::TAU).sin()
}

fn cos_s(a: u16) -> f64 {
    (f64::from(a) / 65536.0 * std::f64::consts::TAU).cos()
}

/// `EnWood02_Init`'s reading of `params & 0xFF`: model, scale (1.5 for the large types), and the spawn role
/// (0 placed as is, 1 a spawned type, 2 a spawner). The falling leaves (0x17, 0x18) are not props.
fn wood_type(t: u16) -> Option<(usize, f64, u8)> {
    let model = match t {
        0..=4 => MODEL_TREE_CONICAL,
        5 | 8 | 9 => MODEL_TREE_OVAL_GREEN,
        6 | 7 => MODEL_TREE_OVAL_YELLOW,
        10 => MODEL_TREE_KAKARIKO,
        11..=16 => MODEL_WOOD_BUSH_GREEN,
        17..=22 => MODEL_WOOD_BUSH_BLACK,
        _ => return None,
    };
    let scale = match t {
        0 | 12 | 15 | 16 | 18 | 21 | 22 => 1.5,
        2 => 0.6,
        _ => 1.0,
    };
    let role = match t {
        3 | 6 | 8 | 13 | 15 | 19 | 21 => 2,
        4 | 7 | 9 | 14 | 16 | 20 | 22 => 1,
        _ => 0,
    };
    Some((model, scale, role))
}

/// A stand-in for `Rand_ZeroFloat(0x10000)`, the yaw `EnKusa_Init` and `EnIshi_Init` give a prop placed unturned: fixed
/// per actor and member so the cook stays reproducible.
fn member_yaw(entry: usize, member: usize) -> i16 {
    let mut s = (entry as u32).wrapping_mul(0x9E37_79B9) ^ (member as u32).wrapping_mul(0x85EB_CA6B);
    s ^= s >> 15;
    s = s.wrapping_mul(0x2C1B_3C6D);
    (s >> 16) as u16 as i16
}

/// What a layer actor draws (`EnWood02_Init` and `EnWood02_SpawnOffspring`, `ObjMure2_SpawnActors` with its three
/// position functions, else the default layer's [`classify`]).
fn layer_members(idx: usize, a: &Actor) -> Vec<Member> {
    let p = [f64::from(a.pos[0]), f64::from(a.pos[1]), f64::from(a.pos[2])];
    let yaw = a.rot[1];
    match a.id {
        EN_WOOD02 => {
            let t = a.params & 0xFF;
            let Some((model, scale, role)) = wood_type(t) else { return Vec::new() };
            let kind = if scale > 1.0 { KIND_TREE_LARGE } else { KIND_TREE };
            let one = |pos: [f64; 3], yaw: i16, snap: Option<f64>| Member { model, kind, pos, yaw, scale, y_off: 0.0, snap };
            if role != 2 {
                return vec![one(p, yaw, (role == 1).then_some(200.0))];
            }
            // The offspring stand around the spawner's home; the spawner then moves itself by entry 5. Every one snaps
            // to the floor from 200 units up (`BgCheck_EntityRaycastDown4`) and is removed over the void.
            let extra: u16 = if t == 0x0F { 0x4000 } else { 0 };
            let around = |i: usize| {
                let ang = WOOD_SPAWN_ANGLE[i].wrapping_add(yaw as u16).wrapping_add(extra);
                [p[0] + WOOD_SPAWN_DISTANCE[i] * sin_s(ang), p[1], p[2] + WOOD_SPAWN_DISTANCE[i] * cos_s(ang)]
            };
            let mut out: Vec<Member> = (0..5).rev().map(|i| one(around(i), WOOD_SPAWN_ANGLE[i] as i16, Some(200.0))).collect();
            out.push(one(around(5), yaw, Some(200.0)));
            out
        }
        OBJ_MURE2 => {
            let ty = a.params & 3;
            let offsets: Vec<(f64, f64)> = match ty {
                0 => std::iter::once((0.0, 0.0))
                    .chain((1..9u16).map(|i| (80.0 * sin_s((i - 1) * 0x2000), 80.0 * cos_s((i - 1) * 0x2000))))
                    .collect(),
                1 => MURE2_SCATTERED.iter().map(|&(r, ang)| (r * cos_s(ang), -r * sin_s(ang))).collect(),
                2 => (0..8u16).map(|i| (80.0 * sin_s(i * 0x2000), 80.0 * cos_s(i * 0x2000))).collect(),
                _ => Vec::new(),
            };
            // Types 0 and 1 spawn En_Kusa type 0 (gFieldBushDL, scale 0.4), type 2 En_Ishi small rocks; each snaps to the
            // floor from 30 units up (`EnKusa_SnapToFloor`, `EnIshi_SnapToFloor`).
            let (model, kind, scale, y_off) = if ty == 2 { (MODEL_ROCK, KIND_ROCK, 0.1, 5.8) } else { (MODEL_BUSH, KIND_BUSH, 0.4, 0.0) };
            offsets
                .iter()
                .enumerate()
                .map(|(m, &(dx, dz))| Member {
                    model,
                    kind,
                    pos: [p[0] + dx, p[1], p[2] + dz],
                    yaw: member_yaw(idx, m),
                    scale,
                    y_off,
                    snap: Some(30.0),
                })
                .collect()
        }
        EN_KUSA_ID => Vec::new(),
        _ => classify(a.id, a.params)
            .map(|pl| vec![Member { model: pl.model, kind: pl.kind, pos: p, yaw, scale: pl.scale, y_off: pl.y_off, snap: None }])
            .unwrap_or_default(),
    }
}

/// The highest floor of the scene collision (`floors`, from `col::scene_floors`) under (x, z) at or below `from`: the
/// cook's `BgCheck_EntityRaycastDown4` (static collision only; no dynapoly stands under a prop in these layers).
fn floor_below(floors: &[[[f64; 3]; 3]], x: f64, z: f64, from: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for [a, b, c] in floors {
        let det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
        if det.abs() < 1e-6 {
            continue;
        }
        let l0 = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / det;
        let l1 = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / det;
        let l2 = 1.0 - l0 - l1;
        if l0 < -1e-9 || l1 < -1e-9 || l2 < -1e-9 {
            continue;
        }
        let y = l0 * a[1] + l1 * b[1] + l2 * c[1];
        if y <= from && best.is_none_or(|b| y > b) {
            best = Some(y);
        }
    }
    best
}

/// Bake scene layer `layer`'s static props (see the block comment above) after everything in `chunks`, snapping to the
/// scene collision, and return their instances (one per actor-list entry; off by default).
pub fn bake_layer(rom: &Rom, room: &str, layer: usize, chunks: &mut Vec<Chunk>, textures: &mut Vec<Ps1Texture>,
    cooked: &mut Models) -> Vec<Inst> {
    let Some(actors) = actor::room_actors_layer(rom, room, layer) else {
        crate::die(&format!("--bake-layer {layer}: {room} has no actor list on that layer"))
    };
    // The scene of `<scene>_room_<n>`: its collision is what the props snap to.
    let scene = room.rsplit_once("_room_").map_or(room.to_string(), |(s, _)| format!("{s}_scene"));
    let ground = crate::col::scene_floors(&rom.file_by_name(&scene).unwrap_or_else(|e| crate::die(&e)));
    let mut insts = Vec::new();
    let (mut props, mut dropped) = (0usize, 0usize);
    for (idx, a) in actors.iter().enumerate() {
        let members = layer_members(idx, a);
        let Some(kind) = members.first().map(|m| m.kind) else { continue };
        let floors: Vec<Option<f64>> = members
            .iter()
            .map(|m| m.snap.map_or(Some(m.pos[1]), |raise| floor_below(&ground, m.pos[0], m.pos[2], m.pos[1] + raise)))
            .collect();
        let first = chunks.len();
        for (m, floor) in members.iter().zip(floors) {
            let Some(y) = floor else {
                if std::env::var_os("OOT_LAYER_DEBUG").is_some() {
                    eprintln!("layer {layer}: entry {idx} member at ({:.0}, {:.0}, {:.0}) has no floor below it (highest floor at any height: {:?})", m.pos[0], m.pos[1], m.pos[2], floor_below(&ground, m.pos[0], m.pos[2], f64::MAX));
                }
                dropped += 1;
                continue;
            };
            if !cooked.contains_key(&m.model) {
                let (cs, ts) = cook_model(rom, &MODELS[m.model]);
                let tex_base = textures.len();
                textures.extend(ts);
                cooked.insert(m.model, Cooked { chunks: cs, tex_base });
            }
            let model = &cooked[&m.model];
            for src in &model.chunks {
                let mut ch = place(src, [m.pos[0], y + m.y_off, m.pos[2]], m.yaw, m.scale);
                for t in &mut ch.tris {
                    if t.tex_id != 0xFF {
                        t.tex_id = (t.tex_id as usize + model.tex_base).min(0xFE) as u8;
                    }
                }
                chunks.push(ch);
            }
            props += 1;
        }
        if chunks.len() > first {
            insts.push(Inst { entry: idx as u16, sub: 0, kind: kind + KIND_LAYER, on: false, first: first as u16, count: (chunks.len() - first) as u16 });
        }
    }
    println!("  layer {layer} instances: {} actors, {props} props ({dropped} over no floor); textures now {}", insts.len(), textures.len());
    insts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(id: u16, pos: [i16; 3], params: u16) -> Actor {
        Actor { id, pos, rot: [0; 3], params }
    }

    #[test]
    fn wood_spawner_places_five_offspring_and_moves_itself() {
        // Title layer: the conical spawner (params 0xFF03) at (3178, -144, 7005).
        let m = layer_members(21, &actor(EN_WOOD02, [3178, -144, 7005], 0xFF03));
        assert_eq!(m.len(), 6);
        assert!(m.iter().all(|m| m.model == MODEL_TREE_CONICAL && m.snap == Some(200.0) && m.kind == KIND_TREE));
        // Offspring 0 (last in the list: they spawn from 4 down): 707 units at 0x1FFF, yaw 0x1FFF.
        let o0 = &m[4];
        assert_eq!(o0.yaw, 0x1FFF);
        assert!((o0.pos[0] - (3178.0 + 707.0 * sin_s(0x1FFF))).abs() < 1e-9);
        assert!((o0.pos[2] - (7005.0 + 707.0 * cos_s(0x1FFF))).abs() < 1e-9);
        // The spawner itself: 141 units at 0xA000.
        assert!((m[5].pos[0] - (3178.0 + 141.0 * sin_s(0xA000))).abs() < 1e-9);
    }

    #[test]
    fn wood_types_scale_and_draw() {
        assert_eq!(wood_type(0x00), Some((MODEL_TREE_CONICAL, 1.5, 0)));
        assert_eq!(wood_type(0x05), Some((MODEL_TREE_OVAL_GREEN, 1.0, 0)));
        assert_eq!(wood_type(0x0D), Some((MODEL_WOOD_BUSH_GREEN, 1.0, 2)));
        assert_eq!(wood_type(0x17), None);
        let large = layer_members(16, &actor(EN_WOOD02, [2771, 356, 4624], 0xFF00));
        assert_eq!((large.len(), large[0].kind, large[0].snap), (1, KIND_TREE_LARGE, None));
    }

    #[test]
    fn mure2_groups() {
        let circle = layer_members(25, &actor(OBJ_MURE2, [-761, 120, 947], 0xFF00));
        assert_eq!(circle.len(), 9);
        assert_eq!((circle[0].pos[0], circle[0].pos[2]), (-761.0, 947.0));
        assert!((circle[1].pos[2] - (947.0 + 80.0)).abs() < 1e-9);
        let scattered = layer_members(24, &actor(OBJ_MURE2, [797, 0, 643], 0xFF01));
        assert_eq!(scattered.len(), 12);
        assert!((scattered[4].pos[2] - (643.0 + 20.0)).abs() < 1e-9, "20 units at 0xC000: z - 20 * sin = z + 20");
        let rocks = layer_members(9, &actor(OBJ_MURE2, [-340, 0, -414], 0xFF02));
        assert_eq!(rocks.len(), 8);
        assert!(rocks.iter().all(|m| m.model == MODEL_ROCK && m.kind == KIND_ROCK));
    }

    #[test]
    fn floor_takes_the_highest_surface_below_the_start() {
        // Two floors over x, z in 0..100 (one triangle each) at y 0 and y 100.
        let room = [[[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 0.0, 100.0]], [[0.0, 100.0, 0.0], [100.0, 100.0, 0.0], [0.0, 100.0, 100.0]]];
        assert_eq!(floor_below(&room, 10.0, 10.0, 230.0), Some(100.0));
        assert_eq!(floor_below(&room, 10.0, 10.0, 50.0), Some(0.0));
        assert_eq!(floor_below(&room, 90.0, 90.0, 230.0), None);
    }
}
