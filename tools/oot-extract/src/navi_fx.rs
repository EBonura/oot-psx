//! Navi's look from `EnElf`'s own assets (`gFairySkel`, `gFairyAnim`, the wing and glow textures in `gameplay_keep`).
//!
//! `EnElf_Draw` draws her skeleton through `Actor_Draw`'s matrix (her position, `shape.rot.y`, which `EnElf_UpdateLights` sets
//! to the yaw of her velocity, and her scale): the four veined wings are 3D quads that turn with her facing. This cook walks the
//! skeleton for each of the ten animation frames and writes the wing quads' corners in the fairy's own space, with the textures cut
//! down to 4-bit images for the PS1 (the wing 16x32, the big and the small glow 32x32), so the game can turn and project the corners
//! and draw her as a few textured quads.
//!
//! Blob: `NFX2`, u16 frame count, u16 wing count, then the three images (wing, halo, core: 4-bit, low nibble first, rows
//! unpadded), then for each frame and wing the corners top-left, top-right, bottom-left, bottom-right as `(x, y, z)` i16
//! triples in model units. A final 128 bytes hold gEffSparklesTex (I4 16x16).

use crate::rom::Rom;

const SKEL: usize = 0x16EE8;
const ANIM: usize = 0x15044;
/// `gFairyWingTex` (I8 32x64) and the two glow layers as left and right halves (I8 32x64 each): `gCircleGlow*Tex`.
const WING_TEX: usize = 0x15060;
const GLOW_BIG: (usize, usize) = (0x592E0, 0x59AE0);
const GLOW_SMALL: (usize, usize) = (0x5A2E0, 0x5AAE0);
/// The four wing limbs and their display lists (`gFairyWing1..4DL`).
const WINGS: [(usize, usize); 4] = [(3, 0x158A0), (6, 0x15968), (10, 0x15A30), (13, 0x15AF8)];

fn s16(b: &[u8], o: usize) -> i32 {
    i16::from_be_bytes([b[o], b[o + 1]]) as i32
}
fn u32be(b: &[u8], o: usize) -> usize {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize
}

type M = [[f64; 4]; 4];

fn mul(a: &M, b: &M) -> M {
    let mut r = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            r[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

/// `T(pos) * Rz * Ry * Rx` with OoT's s16 angles (a vertex turns by Rx first).
fn local(pos: [i32; 3], rot: [i32; 3]) -> M {
    let a = |v: i32| f64::from(v) * std::f64::consts::TAU / 65536.0;
    let (sx, cx, sy, cy, sz, cz) = (a(rot[0]).sin(), a(rot[0]).cos(), a(rot[1]).sin(), a(rot[1]).cos(), a(rot[2]).sin(), a(rot[2]).cos());
    let rx: M = [[1.0, 0.0, 0.0, 0.0], [0.0, cx, -sx, 0.0], [0.0, sx, cx, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let ry: M = [[cy, 0.0, sy, 0.0], [0.0, 1.0, 0.0, 0.0], [-sy, 0.0, cy, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let rz: M = [[cz, -sz, 0.0, 0.0], [sz, cz, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let mut m = mul(&rz, &mul(&ry, &rx));
    for k in 0..3 {
        m[k][3] = f64::from(pos[k]);
    }
    m
}

struct Limb {
    pos: [i32; 3],
    child: u8,
    sibling: u8,
}

fn walk(limbs: &[Limb], i: usize, parent: &M, rot: &dyn Fn(usize) -> [i32; 3], out: &mut [Option<M>]) {
    let m = mul(parent, &local(limbs[i].pos, rot(i)));
    out[i] = Some(m);
    if limbs[i].child != 255 {
        walk(limbs, limbs[i].child as usize, &m, rot, out);
    }
    if limbs[i].sibling != 255 {
        walk(limbs, limbs[i].sibling as usize, parent, rot, out);
    }
}

/// Average `f`x`f` blocks of an I8 image down to 4-bit.
fn shrink(src: &[u8], w: usize, h: usize, f: usize) -> Vec<u8> {
    let (ow, oh) = (w / f, h / f);
    let mut out = vec![0u8; ow * oh / 2];
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = 0u32;
            for dy in 0..f {
                for dx in 0..f {
                    sum += u32::from(src[(y * f + dy) * w + x * f + dx]);
                }
            }
            let v = ((sum / (f * f) as u32) >> 4).min(15) as u8;
            let n = y * ow + x;
            out[n / 2] |= if n % 2 == 0 { v } else { v << 4 };
        }
    }
    out
}

/// A glow layer: its left and right 32x64 halves joined into 64x64, then cut to 32x32.
fn glow(keep: &[u8], (l, r): (usize, usize)) -> Option<Vec<u8>> {
    let (lh, rh) = (keep.get(l..l + 32 * 64)?, keep.get(r..r + 32 * 64)?);
    let mut full = vec![0u8; 64 * 64];
    for y in 0..64 {
        full[y * 64..y * 64 + 32].copy_from_slice(&lh[y * 32..y * 32 + 32]);
        full[y * 64 + 32..y * 64 + 64].copy_from_slice(&rh[y * 32..y * 32 + 32]);
    }
    Some(shrink(&full, 64, 64, 2))
}

pub fn extract(rom: &Rom) -> Option<Vec<u8>> {
    let keep = rom.file_by_name("gameplay_keep").ok()?;
    let table = u32be(&keep, SKEL) & 0x00FF_FFFF;
    let count = keep[SKEL + 4] as usize;
    let mut limbs = Vec::new();
    for i in 0..count {
        let l = u32be(&keep, table + 4 * i) & 0x00FF_FFFF;
        limbs.push(Limb { pos: [s16(&keep, l), s16(&keep, l + 2), s16(&keep, l + 4)], child: keep[l + 6], sibling: keep[l + 7] });
    }
    let frames = s16(&keep, ANIM) as usize;
    let frame_data = u32be(&keep, ANIM + 4) & 0x00FF_FFFF;
    let joint_indices = u32be(&keep, ANIM + 8) & 0x00FF_FFFF;
    let static_max = keep[ANIM + 13] as usize | (keep[ANIM + 12] as usize) << 8;
    let mut out = b"NFX2".to_vec();
    out.extend_from_slice(&(frames as u16).to_le_bytes());
    out.extend_from_slice(&(WINGS.len() as u16).to_le_bytes());
    out.extend_from_slice(&shrink(keep.get(WING_TEX..WING_TEX + 32 * 64)?, 32, 64, 2));
    out.extend_from_slice(&glow(&keep, GLOW_BIG)?);
    out.extend_from_slice(&glow(&keep, GLOW_SMALL)?);
    for f in 0..frames {
        let rot = |limb: usize| -> [i32; 3] {
            let mut v = [0i32; 3];
            for (k, slot) in v.iter_mut().enumerate() {
                // Joint 0 of the table is the root's translation; limb `i` is joint `i + 1`.
                let index = (u16::from_be_bytes([keep[joint_indices + 6 * (limb + 1) + 2 * k], keep[joint_indices + 6 * (limb + 1) + 2 * k + 1]])) as usize;
                *slot = s16(&keep, frame_data + 2 * if index < static_max { index } else { index + f });
            }
            v
        };
        let mut worlds = vec![None; limbs.len()];
        let identity: M = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        walk(&limbs, 0, &identity, &rot, &mut worlds);
        for &(limb, dl) in &WINGS {
            // The wing's one G_VTX: four corners with their texture coordinates (u 0|1024, v 0|2048).
            let mut at = dl;
            let vtx = loop {
                let (w0, w1) = (u32be(&keep, at), u32be(&keep, at + 4));
                if w0 >> 24 == 0x01 {
                    break w1 & 0x00FF_FFFF;
                }
                at += 8;
                if at > dl + 8 * 40 {
                    return None;
                }
            };
            let m = worlds[limb]?;
            let mut corners = [(0i16, 0i16, 0i16); 4];
            for k in 0..4 {
                let v = vtx + 16 * k;
                let p = [f64::from(s16(&keep, v)), f64::from(s16(&keep, v + 2)), f64::from(s16(&keep, v + 4)), 1.0];
                let x = (0..4).map(|c| m[0][c] * p[c]).sum::<f64>();
                let y = (0..4).map(|c| m[1][c] * p[c]).sum::<f64>();
                let z = (0..4).map(|c| m[2][c] * p[c]).sum::<f64>();
                let (u, w) = (s16(&keep, v + 8), s16(&keep, v + 10));
                // Top-left, top-right, bottom-left, bottom-right by texture coordinate. The lower wings' u runs -120..1114 (a slanted
                // mapping), so the side is split at the middle of the 1024 span, not at 0 (at 0 two corners shared a slot and one stayed
                // at the origin).
                let slot = usize::from(u > 512) + 2 * usize::from(w > 1024);
                corners[slot] = (x.round() as i16, y.round() as i16, z.round() as i16);
            }
            for (x, y, z) in corners {
                out.extend_from_slice(&x.to_le_bytes());
                out.extend_from_slice(&y.to_le_bytes());
                out.extend_from_slice(&z.to_le_bytes());
            }
        }
    }
    // gEffSparklesDL starts with an image load of this I4 texture. The
    // N64 takes the high nibble first and the PS1 takes the low nibble.
    if u32be(&keep, 0x37D24) != 0x0403_7D80 { return None; }
    out.extend(keep.get(0x37D80..0x37E00)?.iter().map(|b| b.rotate_left(4)));
    Some(out)
}
