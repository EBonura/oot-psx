//! Gohma's bank (`GMB1`): the 85 limb skeleton of object_goma cooked as one bank the runtime draws in parts.
//!
//! The runtime poser and renderer hold 32 limbs, Gohma has 85 (36 with a mesh). The bank therefore keeps the whole skeleton as a
//! plain limb table (the actor poses it in its own buffer) and the meshes as several small SKM blobs ("parts"), each of at most
//! 32 limb entries, every entry naming the skeleton limb it draws under. A part holds only the faces of one draw class:
//!
//! * class 0, SHADE: TEXEL0 * SHADE, drawn untinted;
//! * class 1, ENV: the shell-underside texture (TEXEL0 * ENV with `mainEnvColor`, no shade): the actor modulates that texture's
//!   CLUT every frame, the faces carry neutral vertex colours;
//! * class 2, EYE and class 3, IRIS: the eye and iris textures (TEXEL0 * ENV with the eye and iris colours), one limb each.
//!
//! Animations keep the original's split between static and per-frame values: per clip a bit mask over the 258 joint values, the
//! static values once and the dynamic ones per frame (about a quarter of the expanded size).
//!
//! ```text
//!   0  "GMB1"   4 u8 limbs, u8 anims, u8 parts, u8 0   8 u32 limb table, u32 anim table, u32 part table, u32 length
//!   limb table  85 * { s16 joint[3], u8 child, u8 sibling }
//!   anim table  anims * { u16 frames, u16 dynamic values, u32 blob offset }
//!   part table  parts * { u32 offset, u32 length, u8 class, u8 limb entries, u8 0, u8 0, u8 limb[32] } (44 bytes)
//!   anim blob   mask (36 B), statics (s16, padded to 4), dynamic (s16 * frames * dynamic)
//! ```

use crate::model::{Chunk, Ps1Texture, Rgba, Tri, Uv, Vtx, TRI_NO_SHADE};
use crate::rom::Rom;
use crate::skm::{build_actor_skm, write_skm, ActorSkmOptions, Limb, SkmBuild};

/// The clips of `object_goma` in the order the runtime names them (`game/src/gohma_bank.rs`).
pub const ANIMATIONS: [usize; 19] = [
    0xAE8, 0x193C, 0x2360, 0x29F0, 0x4318, 0x4A20, 0x5330, 0x58C0, 0x5F28, 0x66DC, 0x6E60, 0xB2FC, 0xC468, 0xCCD8, 0xF70C,
    0x10918, 0x113BC, 0x12678, 0x1D74C,
];
const SKELETON: usize = 0x1C8F8;
/// Texels of the three env-modulated images (segment 6 addresses).
const TEX_ENV_MAIN: u32 = 0x0601_85A8;
const TEX_EYE: u32 = 0x0601_91A8;
const TEX_IRIS: u32 = 0x0601_93A8;
const CLASS_SHADE: u8 = 0;
const CLASS_ENV: u8 = 1;
const CLASS_EYE: u8 = 2;
const CLASS_IRIS: u8 = 3;
const MAX_PART_LIMBS: usize = 32;
/// Joint values per frame: the root translation and three angles per limb.
const VALUES: usize = 3 + 85 * 3;
const MASK_BYTES: usize = 36;

fn copy_texture(t: &Ps1Texture) -> Ps1Texture {
    Ps1Texture {
        width: t.width,
        height: t.height,
        format: t.format,
        wrap_s: t.wrap_s,
        wrap_t: t.wrap_t,
        pixels: t.pixels.clone(),
        clut: t.clut.clone(),
        mips: Vec::new(),
    }
}

/// One part under construction: `(skeleton limb, class)` entries, each with its faces' mesh.
struct Part {
    class: u8,
    map: Vec<u8>,
    meshes: Vec<Chunk>,
    normals: Vec<Vec<Option<[i8; 3]>>>,
    words: Vec<Vec<u32>>,
    textures: Vec<usize>,
}

fn class_of(build: &SkmBuild, tex: usize) -> u8 {
    match build.tex_truth[tex].timg_addr {
        TEX_ENV_MAIN => CLASS_ENV,
        TEX_EYE => CLASS_EYE,
        TEX_IRIS => CLASS_IRIS,
        _ => CLASS_SHADE,
    }
}

/// The faces of `limb` whose texture is of `class`, as a chunk of their own.
fn limb_faces(build: &SkmBuild, limb: usize, class: u8, slot: usize, part: &mut Part) -> bool {
    let mesh = &build.meshes[limb];
    let words = &build.face_materials[limb];
    let mut out = Chunk::default();
    let mut normals: Vec<Option<[i8; 3]>> = Vec::new();
    let mut new_words = Vec::new();
    let mut remap: std::collections::HashMap<(u8, bool), u8> = std::collections::HashMap::new();
    for (tri, &word) in mesh.tris.iter().zip(words) {
        // Flat (untextured) words have no texture; Gohma has none.
        assert!(word >> 24 == 0, "gohma: unexpected tagged material at limb {limb}");
        let tex = (word & 0xFF) as usize;
        if class_of(build, tex) != class {
            continue;
        }
        let unlit = tri.flags & TRI_NO_SHADE != 0;
        let mut ids = [0u8; 3];
        for (k, &v) in [tri.v0, tri.v1, tri.v2].iter().enumerate() {
            ids[k] = *remap.entry((v, unlit)).or_insert_with(|| {
                let i = v as usize;
                out.verts.push(Vtx { ..mesh.verts[i] });
                // An unlit face never shows its authored vertex colour: neutral, and no normal for the runtime light.
                out.colors.push(if unlit { Rgba { r: 128, g: 128, b: 128, a: 255 } } else { mesh.colors[i] });
                out.uvs.push(Uv { ..mesh.uvs[i] });
                out.mtx.push(slot as u8);
                normals.push(if unlit { None } else { build.normals[limb][i] });
                assert!(out.verts.len() <= 255, "gohma: limb {limb} part vertex overflow");
                (out.verts.len() - 1) as u8
            });
        }
        out.tris.push(Tri { v0: ids[0], v1: ids[1], v2: ids[2], flags: tri.flags & !TRI_NO_SHADE, ..*tri });
        new_words.push(word);
    }
    if out.tris.is_empty() {
        return false;
    }
    let (mut lo, mut hi) = ([i16::MAX; 3], [i16::MIN; 3]);
    for v in &out.verts {
        for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[k] = lo[k].min(c);
            hi[k] = hi[k].max(c);
        }
    }
    out.center = [0; 3];
    out.radius = 0;
    let _ = (lo, hi);
    part.map.push(limb as u8);
    part.meshes.push(out);
    part.normals.push(normals);
    part.words.push(new_words);
    true
}

fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

/// One clip in the bank's static/dynamic form from its expanded frames (LE s16, `VALUES` per frame).
fn pack_clip(frames: usize, data: &[u8]) -> (u16, Vec<u8>) {
    assert_eq!(data.len(), frames * VALUES * 2);
    let value = |f: usize, i: usize| i16::from_le_bytes([data[(f * VALUES + i) * 2], data[(f * VALUES + i) * 2 + 1]]);
    let mut mask = vec![0u8; MASK_BYTES];
    let (mut statics, mut dynamics) = (Vec::new(), 0u16);
    let mut columns = Vec::new();
    for i in 0..VALUES {
        if (0..frames).all(|f| value(f, i) == value(0, i)) {
            statics.push(value(0, i));
        } else {
            mask[i / 8] |= 1 << (i % 8);
            columns.push(i);
            dynamics += 1;
        }
    }
    let mut blob = mask;
    for s in &statics {
        blob.extend_from_slice(&s.to_le_bytes());
    }
    pad4(&mut blob);
    for f in 0..frames {
        for &i in &columns {
            blob.extend_from_slice(&value(f, i).to_le_bytes());
        }
    }
    pad4(&mut blob);
    (dynamics, blob)
}

/// The bank, or `None` when the ROM data does not cook.
pub fn build_bank(rom: &Rom) -> Option<Vec<u8>> {
    let mut options = ActorSkmOptions::default();
    options.allow_large = true;
    // Segment 8 is the empty display list (`BossGoma_EmptyDlist`): the lair's cull-mode toggle is a runtime flag of the actor.
    options.env_segments.push((8, [255, 255, 255, 255]));
    options.draw_setup = Some(crate::material::DrawSetup {
        high: 0x00182C10,
        low: 0xC8112078,
        prim: 0xFFFFFFFF,
        env: 0xFFFFFFFF,
        combine: [0xFC127E03, 0xFF0FF3FF],
    });
    let build = build_actor_skm(rom, "object_goma", SKELETON, "object_goma", &ANIMATIONS, &options)?;
    if build.limbs.len() != 85 {
        return None;
    }
    println!("{}", build.describe());

    // Parts: shade faces first (as many limb entries as a part holds), then the env main, eye and iris faces.
    let mut parts: Vec<Part> = Vec::new();
    for class in [CLASS_SHADE, CLASS_ENV, CLASS_EYE, CLASS_IRIS] {
        for limb in 0..build.limbs.len() {
            if build.meshes[limb].tris.is_empty() {
                continue;
            }
            let open = parts.last().is_some_and(|p| p.class == class && p.map.len() < MAX_PART_LIMBS);
            if !open {
                parts.push(Part { class, map: Vec::new(), meshes: Vec::new(), normals: Vec::new(), words: Vec::new(), textures: Vec::new() });
            }
            let part = parts.last_mut()?;
            let slot = part.map.len();
            if !limb_faces(&build, limb, class, slot, part) {
                continue;
            }
        }
        // A class with no face leaves an empty trailing part.
        if parts.last().is_some_and(|p| p.map.is_empty()) {
            parts.pop();
        }
    }

    let mut part_blobs = Vec::new();
    for part in &mut parts {
        // Texture table of the part: the textures its faces name, in first-use order; the material words follow.
        let mut used: Vec<usize> = Vec::new();
        for words in &part.words {
            for &w in words {
                let t = (w & 0xFF) as usize;
                if !used.contains(&t) {
                    used.push(t);
                }
            }
        }
        for words in &mut part.words {
            for w in words.iter_mut() {
                *w = used.iter().position(|&t| t == (*w & 0xFF) as usize)? as u32;
            }
        }
        part.textures = used;
        // A chain: the runtime reader accepts only a connected tree, and the actor sets every limb's pose itself.
        let limbs: Vec<Limb> = (0..part.map.len())
            .map(|k| Limb { joint: [0; 3], child: if k + 1 < part.map.len() { (k + 1) as u8 } else { 0xFF }, sibling: 0xFF, dl_near: 0, matrix: true })
            .collect();
        let textures: Vec<Ps1Texture> = part.textures.iter().map(|&t| copy_texture(&build.textures[t])).collect();
        let blob = write_skm(&limbs, &part.meshes, &part.normals, &[], &[], &textures, &[], &part.words, &[]);
        println!(
            "part class {} limbs {:?} textures {:?}: {} bytes",
            part.class, part.map, part.textures, blob.len()
        );
        part_blobs.push(blob);
    }

    // Anim blobs.
    let mut clips = Vec::new();
    for (index, spec) in build.anims.iter().enumerate() {
        let frames = spec.frame_count as usize;
        let (dynamics, blob) = pack_clip(frames, &build.frame_data[index]);
        println!("clip {index}: {frames} frames, {dynamics} dynamic values, {} bytes", blob.len());
        clips.push((spec.frame_count, dynamics, blob));
    }

    let limb_table = 24usize;
    let anim_table = limb_table + 85 * 8;
    let part_table = anim_table + clips.len() * 8;
    let mut at = part_table + parts.len() * 44;
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"GMB1");
    out.extend_from_slice(&[85, clips.len() as u8, parts.len() as u8, 0]);
    push_u32(&mut out, limb_table as u32);
    push_u32(&mut out, anim_table as u32);
    push_u32(&mut out, part_table as u32);
    push_u32(&mut out, 0); // length, patched below
    for limb in &build.limbs {
        for c in limb.joint {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.push(limb.child);
        out.push(limb.sibling);
    }
    let mut data: Vec<u8> = Vec::new();
    for (frames, dynamics, blob) in &clips {
        push_u16(&mut out, *frames);
        push_u16(&mut out, *dynamics);
        push_u32(&mut out, (at + data.len()) as u32);
        data.extend_from_slice(blob);
    }
    let mut part_rows = Vec::new();
    for (part, blob) in parts.iter().zip(&part_blobs) {
        push_u32(&mut part_rows, (at + data.len()) as u32);
        push_u32(&mut part_rows, blob.len() as u32);
        part_rows.extend_from_slice(&[part.class, part.map.len() as u8, 0, 0]);
        let mut map = [0u8; 32];
        map[..part.map.len()].copy_from_slice(&part.map);
        part_rows.extend_from_slice(&map);
        data.extend_from_slice(blob);
    }
    // The part offsets were taken before `part_rows` sits in the table: the table precedes the data.
    out.extend_from_slice(&part_rows);
    out.extend_from_slice(&data);
    at = out.len();
    out[20..24].copy_from_slice(&(at as u32).to_le_bytes());
    Some(out)
}
