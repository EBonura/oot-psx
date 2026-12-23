//! The horses' runtime skinning (`game/src/skin.rs`: the nightmare's two and the title's Epona) against the cooked vertex flipbook
//! it replaces: every frame of every clip posed through the host GTE, every vertex compared with the flipbook bake (positions in
//! model units), and Epona's rider seat with the flipbook's. The cooked files come from `make extract` (`data/horse_*.prmk`,
//! `data/epona.prmk`); the flipbook reference (`data/<name>.prma`, the earlier cook of the
//! same clips, or the directory `OOT_HORSE_FLIPBOOK_DIR` names) is optional: without it the test checks the posed first frame against the base mesh only.
//!
//! Normals the same way: every lit vertex's normal in model space (a skinned vertex's from the pose, a rigid limb's turned by the
//! limb's rotation, as the draw's light directions are turned the other way) against the cook's float bake of that frame, from
//! the reference `<name>.nrm` the cook writes with `OOT_SKIN_REF_DIR` (in the same directory, optional too).

use crate::prm::Pos;
use crate::skin::{PrmSkin, SKINNED};
use psx_gte::math::{Vec3I16, Vec3I32};
use psx_gte::scene;

fn aligned(bytes: Vec<u8>) -> &'static [u8] {
    let words: Vec<u32> = bytes.chunks(4).map(|c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        u32::from_le_bytes(w)
    }).collect();
    let words: &'static [u32] = Box::leak(words.into_boxed_slice());
    // SAFETY: the words outlive the test and are 4-aligned.
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), bytes.len()) }
}

/// Every vertex of frame `f` in model units, in the base mesh's chunk-vertex order (the flipbook's order).
fn posed_model(skin: &PrmSkin, f: usize, ws: &mut [u32]) -> Vec<[i32; 3]> {
    let posed = skin.pose(f, ws).expect("workspace");
    let mut out = Vec::new();
    let mut v = 0;
    for (chunk, &limb) in skin.base().chunks().iter().zip(skin.chunk_limbs()) {
        for p in skin.base().positions(chunk) {
            if limb == SKINNED {
                let q = posed.verts[v];
                v += 1;
                out.push([q.x as i32, q.y as i32, q.z as i32]);
            } else {
                let l = limb as usize;
                scene::load_rotation(&posed.rot[l]);
                scene::load_translation(Vec3I32::new(posed.pos[l][0], posed.pos[l][1], posed.pos[l][2]));
                let q = scene::transform_vertex(Vec3I16::new(p.x, p.y, p.z));
                out.push([q.x, q.y, q.z]);
            }
        }
    }
    out
}

/// Every vertex's colour bytes of frame `f` in model space, as signed normals (the base's for an unlit vertex).
fn posed_normals(skin: &PrmSkin, f: usize, ws: &mut [u32]) -> Vec<[i32; 3]> {
    let posed = skin.pose(f, ws).expect("workspace");
    // The limb whose rotation turns each skinned vertex's normal (the draw lights it in that limb's space, which gives the
    // same shade as turning it and lighting in model space).
    let mut limb_of = vec![None; posed.colors.len()];
    for l in 0..skin.limb_count() {
        for &i in skin.lit_group(l) {
            assert!(limb_of[i as usize].is_none(), "skinned vertex {i} in two limbs' normal lists");
            limb_of[i as usize] = Some(l);
        }
    }
    let s = |c: u8| c as i8 as i32;
    let turn = |l: usize, c: &crate::prm::Color| -> [i32; 3] {
        scene::load_rotation(&posed.rot[l]);
        let r = scene::rotate_vector_unshifted_scheduled(Vec3I16::new(s(c.r) as i16, s(c.g) as i16, s(c.b) as i16));
        [r.x, r.y, r.z].map(|x| ((x + 2048) >> 12).clamp(-127, 127))
    };
    let mut out = Vec::new();
    let mut v = 0;
    for (chunk, &limb) in skin.base().chunks().iter().zip(skin.chunk_limbs()) {
        for c in skin.base().colors(chunk) {
            if limb == SKINNED {
                let q = posed.colors[v];
                out.push(match limb_of[v] { Some(l) => turn(l, &q), None => [s(q.r), s(q.g), s(q.b)] });
                v += 1;
            } else {
                out.push(turn(limb as usize, c));
            }
        }
    }
    out
}

fn check_normals(skin: &PrmSkin, ws: &mut [u32], name: &str, dir: &str) {
    let Ok(r) = std::fs::read(format!("{dir}/{name}.nrm")) else {
        eprintln!("skin {name}: no normal reference, normals skipped");
        return;
    };
    assert_eq!(&r[..4], b"NRMR");
    let frames = u16::from_le_bytes([r[4], r[5]]) as usize;
    let verts = u16::from_le_bytes([r[6], r[7]]) as usize;
    assert_eq!(frames, skin.frame_count() as usize, "reference frame count");
    let (mut worst, mut sum, mut n) = (0i32, 0i64, 0i64);
    let mut per_frame = Vec::new();
    for f in 0..frames {
        let got = posed_normals(skin, f, ws);
        assert_eq!(got.len(), verts, "vertex count");
        let mut fw = 0;
        for (v, g) in got.iter().enumerate() {
            let at = 8 + (f * verts + v) * 4;
            if r[at + 3] == 0 {
                continue;
            }
            let w = [r[at], r[at + 1], r[at + 2]].map(|c| c as i8 as i32);
            let d = (g[0] - w[0]).abs().max((g[1] - w[1]).abs()).max((g[2] - w[2]).abs());
            sum += d as i64;
            n += 1;
            fw = fw.max(d);
        }
        worst = worst.max(fw);
        per_frame.push(fw);
    }
    eprintln!("skin {name}: {frames} frames, {} lit normals a frame against the float bake: worst {worst} (of 127), mean {:.3}",
        n / frames.max(1) as i64, sum as f64 / n.max(1) as f64);
    eprintln!("skin {name}: normals, worst per frame {per_frame:?}");
    // The cook rounds its float normal to whole units, the GTE its Q12 product: they differ by a unit where they round apart.
    assert!(worst <= 2, "a normal {worst} units off the bake");
}

/// The pose's shortcuts (limbs nothing reads are not posed, a joint without rotation takes its parent's) change nothing: every
/// frame's vertices, colour bytes and the placed limbs' rotations and translations equal the long way's bit for bit, and so do
/// the rider seat limb's from the limbs-only pose.
fn check_shortcuts(skin: &PrmSkin, name: &str) {
    let mut ws = vec![0u32; skin.workspace_words()];
    let mut wr = vec![0u32; skin.workspace_words()];
    let mut skipped = 0;
    // A checksum of every frame's vertices and colour bytes, for comparing two builds of the pose bit for bit.
    let mut sum = 0u32;
    for f in 0..skin.frame_count() as usize {
        // A fresh workspace each frame so nothing left from the last frame can hide a limb that was not placed.
        ws.iter_mut().for_each(|w| *w = 0xDEAD_BEEF);
        let a = skin.pose(f, &mut ws).expect("pose");
        let b = skin.pose_reference(f, &mut wr).expect("reference pose");
        assert!(a.verts.iter().zip(b.verts.iter()).all(|(p, q)| (p.x, p.y, p.z) == (q.x, q.y, q.z)), "{name} frame {f}: vertices");
        assert!(a.colors.iter().zip(b.colors.iter()).all(|(p, q)| (p.r, p.g, p.b) == (q.r, q.g, q.b)), "{name} frame {f}: colours");
        for (p, c) in a.verts.iter().zip(a.colors.iter()) {
            for w in [p.x as u16 as u32, p.y as u16 as u32, p.z as u16 as u32, u32::from_le_bytes([c.r, c.g, c.b, c.a])] {
                sum = sum.rotate_left(5) ^ w;
            }
        }
        skipped = 0;
        for l in 0..skin.limb_count() {
            if skin.needs(l) {
                assert!(a.rot[l].m == b.rot[l].m && a.pos[l] == b.pos[l], "{name} frame {f}: limb {l}");
            } else {
                skipped += 1;
            }
        }
        if name == "epona" {
            let want = (b.rot[30].m, b.pos[30]);
            ws.iter_mut().for_each(|w| *w = 0xDEAD_BEEF);
            let c = skin.pose_limb(f, &mut ws, 30).expect("limbs-only pose");
            assert!((c.rot[30].m, c.pos[30]) == want, "{name} frame {f}: rider seat limb");
        }
    }
    eprintln!("skin {name}: shortcuts exact over {} frames ({skipped} of {} limbs not posed), pose checksum {sum:08x}", skin.frame_count(), skin.limb_count());
}

fn check(name: &str) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/");
    let Ok(bytes) = std::fs::read(format!("{dir}{name}.prmk")) else {
        eprintln!("skin {name}: no data/{name}.prmk (make extract), skipped");
        return;
    };
    let mut skin = PrmSkin::new(aligned(bytes)).expect("PRMK parses");
    if name == "epona" {
        skin.keep_limb(30);
    }
    let mut ws = vec![0u32; skin.workspace_words()];
    check_shortcuts(&skin, name);
    // Frame 0 of clip 0 is the base mesh's pose: the skinned chunks must come back where the cook put them.
    let posed = skin.pose(0, &mut ws).expect("pose");
    let mut base_skinned: Vec<Pos> = Vec::new();
    for (chunk, &limb) in skin.base().chunks().iter().zip(skin.chunk_limbs()) {
        if limb == SKINNED {
            base_skinned.extend_from_slice(skin.base().positions(chunk));
        }
    }
    let worst0 = posed.verts.iter().zip(&base_skinned)
        .map(|(a, b)| (a.x - b.x).abs().max((a.y - b.y).abs()).max((a.z - b.z).abs())).max().unwrap_or(0);
    eprintln!("skin {name}: frame 0 skinned vertices within {worst0} units of the cook's");
    assert!(worst0 <= 8, "frame 0 drifts {worst0} units");

    let flip_dir = std::env::var("OOT_HORSE_FLIPBOOK_DIR").unwrap_or_else(|_| dir.to_owned());
    check_normals(&skin, &mut ws, name, &flip_dir);
    let Ok(flip) = std::fs::read(format!("{flip_dir}/{name}.prma")) else {
        eprintln!("skin {name}: no flipbook reference, frame-by-frame comparison skipped");
        return;
    };
    let frames = u16::from_le_bytes([flip[4], flip[5]]) as usize;
    let verts = u16::from_le_bytes([flip[6], flip[7]]) as usize;
    let base_len = u32::from_le_bytes([flip[8], flip[9], flip[10], flip[11]]) as usize;
    assert_eq!(frames, skin.frame_count() as usize, "flipbook frame count");
    let (mut worst, mut sum, mut n, mut worst_at) = (0i32, 0i64, 0i64, (0, 0));
    let mut per_frame = Vec::new();
    for f in 0..frames {
        let got = posed_model(&skin, f, &mut ws);
        assert_eq!(got.len(), verts, "vertex count");
        let mut frame_worst = 0;
        for (v, g) in got.iter().enumerate() {
            let at = 16 + base_len + (f * verts + v) * 8;
            let w = [0, 2, 4].map(|k| i16::from_le_bytes([flip[at + k], flip[at + k + 1]]) as i32);
            let d = (g[0] - w[0]).abs().max((g[1] - w[1]).abs()).max((g[2] - w[2]).abs());
            sum += d as i64;
            n += 1;
            frame_worst = frame_worst.max(d);
            if d > worst {
                worst = d;
                worst_at = (f, v);
            }
        }
        per_frame.push(frame_worst);
    }
    eprintln!("skin {name}: {frames} frames x {verts} vertices against the flipbook: worst {worst} units (frame {}, vertex {}), mean {:.3}",
        worst_at.0, worst_at.1, sum as f64 / n as f64);
    eprintln!("skin {name}: worst per frame {per_frame:?}");
    // The horses are drawn at 1/100 scale: 16 model units is under a sixth of a world unit.
    assert!(worst <= 16, "worst vertex {worst} units off the flipbook");

    // Epona's flipbook also holds her rider's seat each frame (`Skin_GetLimbPos(skin, 30, {600, -1670, 0})`).
    let rider = u32::from_le_bytes([flip[12], flip[13], flip[14], flip[15]]) as usize;
    if name == "epona" && rider != 0 {
        let mut worst_seat = 0;
        for f in 0..frames {
            let posed = skin.pose(f, &mut ws).expect("pose");
            let got = crate::skin::limb_point(&posed, 30, [600, -1670, 0]).expect("limb 30");
            let at = rider + f * 8;
            let w = [0, 2, 4].map(|k| i16::from_le_bytes([flip[at + k], flip[at + k + 1]]) as i32);
            let d = (got.x as i32 - w[0]).abs().max((got.y as i32 - w[1]).abs()).max((got.z as i32 - w[2]).abs());
            worst_seat = worst_seat.max(d);
        }
        eprintln!("skin {name}: rider seat over {frames} frames against the flipbook's: worst {worst_seat} units");
        assert!(worst_seat <= 16, "rider seat {worst_seat} units off the flipbook");
    }
}

#[test]
fn ganon_horse_skins_like_its_flipbook() {
    check("horse_ganon");
}

#[test]
fn zelda_horse_skins_like_its_flipbook() {
    check("horse_zelda");
}

#[test]
fn epona_skins_like_her_flipbook() {
    check("epona");
}
