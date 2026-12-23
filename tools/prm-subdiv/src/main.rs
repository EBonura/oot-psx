//! prm-subdiv: cook-time subdivision of a room PRM (v3/v4/v5).
//!
//! ```text
//! prm-subdiv info <in.prm>                        chunks, vertices, triangles, edge-length histogram
//! prm-subdiv cook <in.prm> <out.prm> <max-edge>   split every triangle edge longer than max-edge (model units) at its midpoint
//!                                                 until none is, as far as the chunk's 255-vertex index space allows
//! ```
//!
//! The runtime subdivides per frame by screen-space affine error (`room.rs`, `subdivide`): every generated vertex is projected,
//! coloured and fogged on its own and the tris it makes take the slow emitter. A vertex cooked into the chunk goes through the
//! chunk's batched projection and the tris through the fast emitter, and the runtime still splits whatever a close view needs.
//!
//! Crack freedom: whether an edge splits depends only on its two end positions (symmetric), and the midpoint is a function of
//! them, so tris sharing an edge (in a chunk or across chunks, which duplicate the boundary vertices) agree on the split point.
//! Chunk, tri order inside a chunk (new tris follow in place of their parent), texture ids and flags are kept; the chunk table
//! keeps its length, so the `INST` trailer's chunk indices stay valid, and the trailers' absolute record offsets are rebased.

use std::collections::HashMap;
use std::process::ExitCode;

#[derive(Clone, Copy)]
struct Vert {
    p: [i16; 3],
    col: [u8; 4],
    uv: [u8; 2],
}

#[derive(Clone, Copy)]
struct Tri {
    v: [u8; 3],
    tex: u8,
    flags: u8,
    prim: [u8; 3],
}

struct Chunk {
    desc: [i16; 4],
    verts: Vec<Vert>,
    tris: Vec<Tri>,
}

struct Prm {
    magic: [u8; 4],
    chunks: Vec<Chunk>,
    num_textures: u16,
    /// Everything from the texture table to the end (textures and trailers), unchanged but for the trailer offsets.
    tail: Vec<u8>,
    old_tex_start: usize,
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn i16_at(b: &[u8], o: usize) -> i16 {
    i16::from_le_bytes([b[o], b[o + 1]])
}

fn parse(b: &[u8]) -> Result<Prm, String> {
    if b.len() < 20 || &b[0..3] != b"PRM" || !(3..=5).contains(&b[3]) {
        return Err("not a PRM v3/v4/v5".into());
    }
    let n = u16_at(b, 4) as usize;
    let num_textures = u16_at(b, 10);
    let data_start = u32_at(b, 12) as usize;
    let tex_start = u32_at(b, 16) as usize;
    let mut chunks = Vec::new();
    for i in 0..n {
        let c = 20 + i * 16;
        let desc = [i16_at(b, c), i16_at(b, c + 2), i16_at(b, c + 4), i16_at(b, c + 6)];
        let nv = u16_at(b, c + 8) as usize;
        let nt = u16_at(b, c + 10) as usize;
        let off = data_start + u32_at(b, c + 12) as usize;
        let mut verts = Vec::with_capacity(nv);
        for k in 0..nv {
            let p = off + k * 8;
            let col = off + nv * 8 + k * 4;
            let uv = off + nv * 12 + k * 2;
            verts.push(Vert {
                p: [i16_at(b, p), i16_at(b, p + 2), i16_at(b, p + 4)],
                col: [b[col], b[col + 1], b[col + 2], b[col + 3]],
                uv: [b[uv], b[uv + 1]],
            });
        }
        let tri_off = off + nv * 12 + ((nv * 2 + 3) & !3);
        let mut tris = Vec::with_capacity(nt);
        for k in 0..nt {
            let t = tri_off + k * 8;
            tris.push(Tri { v: [b[t], b[t + 1], b[t + 2]], tex: b[t + 3], flags: b[t + 4], prim: [b[t + 5], b[t + 6], b[t + 7]] });
        }
        chunks.push(Chunk { desc, verts, tris });
    }
    Ok(Prm { magic: [b[0], b[1], b[2], b[3]], chunks, num_textures, tail: b[tex_start..].to_vec(), old_tex_start: tex_start })
}

fn push16(v: &mut Vec<u8>, x: i16) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn write(prm: &Prm) -> Vec<u8> {
    let n = prm.chunks.len();
    let mut data: Vec<u8> = Vec::new();
    let mut offs = Vec::new();
    for c in &prm.chunks {
        offs.push(data.len() as u32);
        for v in &c.verts {
            for k in v.p {
                push16(&mut data, k);
            }
            push16(&mut data, 0);
        }
        for v in &c.verts {
            data.extend_from_slice(&v.col);
        }
        for v in &c.verts {
            data.extend_from_slice(&v.uv);
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        for t in &c.tris {
            data.extend_from_slice(&[t.v[0], t.v[1], t.v[2], t.tex, t.flags, t.prim[0], t.prim[1], t.prim[2]]);
        }
    }
    let data_start = (20 + n * 16 + 3) & !3;
    let tex_start = (data_start + data.len() + 3) & !3;
    let tv: usize = prm.chunks.iter().map(|c| c.verts.len()).sum();
    let tt: usize = prm.chunks.iter().map(|c| c.tris.len()).sum();
    let mut out = Vec::new();
    out.extend_from_slice(&prm.magic);
    out.extend_from_slice(&(n as u16).to_le_bytes());
    out.extend_from_slice(&(tv as u16).to_le_bytes());
    out.extend_from_slice(&(tt as u16).to_le_bytes());
    out.extend_from_slice(&prm.num_textures.to_le_bytes());
    out.extend_from_slice(&(data_start as u32).to_le_bytes());
    out.extend_from_slice(&(tex_start as u32).to_le_bytes());
    for (i, c) in prm.chunks.iter().enumerate() {
        for d in c.desc {
            push16(&mut out, d);
        }
        out.extend_from_slice(&(c.verts.len() as u16).to_le_bytes());
        out.extend_from_slice(&(c.tris.len() as u16).to_le_bytes());
        out.extend_from_slice(&offs[i].to_le_bytes());
    }
    out.resize(data_start, 0);
    out.extend_from_slice(&data);
    out.resize(tex_start, 0);
    let mut tail = prm.tail.clone();
    // The trailer footers chain from the end of the blob; each holds the absolute offset of its records, which moved with the tail.
    let delta = tex_start as i64 - prm.old_tex_start as i64;
    let mut end = tail.len() + prm.old_tex_start; // old absolute end
    loop {
        if end < 12 + prm.old_tex_start {
            break;
        }
        let at = end - 12 - prm.old_tex_start;
        let off = u32_at(&tail, at) as usize;
        match &tail[at + 8..at + 12] {
            b"INST" => {
                tail[at..at + 4].copy_from_slice(&((off as i64 + delta) as u32).to_le_bytes());
                break;
            }
            b"TANM" if off < end - 12 => {
                tail[at..at + 4].copy_from_slice(&((off as i64 + delta) as u32).to_le_bytes());
                end = off;
            }
            _ => break,
        }
    }
    out.extend_from_slice(&tail);
    out
}

fn len2(a: &Vert, b: &Vert) -> f64 {
    let d = |i: usize| f64::from(a.p[i]) - f64::from(b.p[i]);
    (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)).sqrt()
}

/// Midpoint vertex of an edge, identical for either end order (the ends are put in a canonical order first): position
/// floor((a+b)/2), colour (or normal) averaged, UV along the short way around the 256 wrap.
fn mid(a: &Vert, b: &Vert, lit: bool) -> Vert {
    let (a, b) = if (a.p, a.col, a.uv) <= (b.p, b.col, b.uv) { (a, b) } else { (b, a) };
    let pc = |i: usize| ((i32::from(a.p[i]) + i32::from(b.p[i])) >> 1) as i16;
    let col = |i: usize| -> u8 {
        if lit && i < 3 {
            // N64 vertex normal bytes are signed.
            (((i32::from(a.col[i] as i8) + i32::from(b.col[i] as i8)) >> 1) as i8) as u8
        } else {
            ((u32::from(a.col[i]) + u32::from(b.col[i]) + 1) >> 1) as u8
        }
    };
    let uv = |i: usize| -> u8 {
        let d = ((i32::from(b.uv[i]) - i32::from(a.uv[i]) + 128) & 255) - 128;
        (i32::from(a.uv[i]) + d / 2).rem_euclid(256) as u8
    };
    Vert { p: [pc(0), pc(1), pc(2)], col: [col(0), col(1), col(2), col(3)], uv: [uv(0), uv(1)] }
}

const TRI_LIT: u8 = 32;

/// Split every edge longer than `max`, to a fixed point, as far as the 255-vertex index space allows.
fn subdivide(c: &mut Chunk, max: f64, budget_tris: usize) -> (usize, usize) {
    let mut edge_mid: HashMap<(u8, u8), u8> = HashMap::new();
    let mut work: Vec<Tri> = std::mem::take(&mut c.tris);
    work.reverse();
    let mut out: Vec<Tri> = Vec::new();
    let (mut added_v, mut skipped) = (0, 0);
    while let Some(t) = work.pop() {
        let lit = t.flags & TRI_LIT != 0;
        let e = [(t.v[0], t.v[1]), (t.v[1], t.v[2]), (t.v[2], t.v[0])];
        let long = e.map(|(a, b)| len2(&c.verts[a as usize], &c.verts[b as usize]) > max);
        if !long.iter().any(|x| *x) || out.len() + work.len() >= budget_tris {
            out.push(t);
            continue;
        }
        // Vertices for the long edges (shared through `edge_mid` so neighbours in the chunk reuse them).
        let mut m = [None; 3];
        let mut ok = true;
        for k in 0..3 {
            if !long[k] {
                continue;
            }
            let key = (e[k].0.min(e[k].1), e[k].0.max(e[k].1));
            if let Some(&i) = edge_mid.get(&key) {
                m[k] = Some(i);
                continue;
            }
            // Midpoints are formed from the lower index first, so both tris sharing the edge build the identical vertex.
            let (a, b) = (c.verts[key.0 as usize], c.verts[key.1 as usize]);
            let mv = mid(&a, &b, lit);
            // A vertex already in the chunk with the same attributes (a neighbour's duplicate of the same corner) is reused.
            if let Some(i) = c.verts.iter().position(|v| v.p == mv.p && v.col == mv.col && v.uv == mv.uv) {
                edge_mid.insert(key, i as u8);
                m[k] = Some(i as u8);
                continue;
            }
            if c.verts.len() >= 255 {
                ok = false;
                break;
            }
            c.verts.push(mv);
            added_v += 1;
            edge_mid.insert(key, (c.verts.len() - 1) as u8);
            m[k] = Some((c.verts.len() - 1) as u8);
        }
        if !ok {
            skipped += 1;
            out.push(t);
            continue;
        }
        let mk = |v: [u8; 3]| Tri { v, ..t };
        let [a, b, cc] = t.v;
        let mask = (long[0] as u8) | (long[1] as u8) << 1 | (long[2] as u8) << 2;
        let mut push = |v: [u8; 3]| work.push(mk(v));
        match mask {
            7 => {
                let (ab, bc, ca) = (m[0].unwrap(), m[1].unwrap(), m[2].unwrap());
                push([ab, bc, ca]);
                push([ca, bc, cc]);
                push([ab, b, bc]);
                push([a, ab, ca]);
            }
            1 => {
                let ab = m[0].unwrap();
                push([ab, b, cc]);
                push([a, ab, cc]);
            }
            2 => {
                let bc = m[1].unwrap();
                push([bc, cc, a]);
                push([b, bc, a]);
            }
            4 => {
                let ca = m[2].unwrap();
                push([ca, a, b]);
                push([cc, ca, b]);
            }
            3 => {
                let (ab, bc) = (m[0].unwrap(), m[1].unwrap());
                push([ab, bc, cc]);
                push([a, ab, cc]);
                push([ab, b, bc]);
            }
            6 => {
                let (bc, ca) = (m[1].unwrap(), m[2].unwrap());
                push([bc, ca, a]);
                push([b, bc, a]);
                push([bc, cc, ca]);
            }
            _ => {
                // 5: edges a-b and c-a
                let (ab, ca) = (m[0].unwrap(), m[2].unwrap());
                push([ca, ab, b]);
                push([cc, ca, b]);
                push([ca, a, ab]);
            }
        }
    }
    c.tris = out;
    (added_v, skipped)
}

fn info(prm: &Prm) {
    let (mut nv, mut nt) = (0, 0);
    let mut hist = [0usize; 16];
    for c in &prm.chunks {
        nv += c.verts.len();
        nt += c.tris.len();
        for t in &c.tris {
            let e = [(t.v[0], t.v[1]), (t.v[1], t.v[2]), (t.v[2], t.v[0])];
            let l = e.map(|(a, b)| len2(&c.verts[a as usize], &c.verts[b as usize])).into_iter().fold(0.0, f64::max);
            hist[((l / 100.0) as usize).min(15)] += 1;
        }
    }
    println!("{} chunks, {nv} vertices, {nt} triangles; longest edge per tri, 100-unit buckets:", prm.chunks.len());
    for (i, h) in hist.iter().enumerate() {
        if *h > 0 {
            println!("  {:>4}..{:<4} {h}", i * 100, if i == 15 { "inf".to_string() } else { ((i + 1) * 100).to_string() });
        }
    }
    let big = prm.chunks.iter().filter(|c| c.verts.len() > 200).count();
    println!("  chunks over 200 vertices: {big}");
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("info") if args.len() == 2 => {
            info(&parse(&std::fs::read(&args[1]).map_err(|e| e.to_string())?)?);
            Ok(())
        }
        Some("cook") if args.len() == 4 => {
            let mut prm = parse(&std::fs::read(&args[1]).map_err(|e| e.to_string())?)?;
            let max: f64 = args[3].parse().map_err(|_| "bad max-edge")?;
            let (t0, v0): (usize, usize) = (prm.chunks.iter().map(|c| c.tris.len()).sum(), prm.chunks.iter().map(|c| c.verts.len()).sum());
            let (mut av, mut sk) = (0, 0);
            for c in &mut prm.chunks {
                let (a, s) = subdivide(c, max, 4000);
                av += a;
                sk += s;
            }
            let (t1, v1): (usize, usize) = (prm.chunks.iter().map(|c| c.tris.len()).sum(), prm.chunks.iter().map(|c| c.verts.len()).sum());
            std::fs::write(&args[2], write(&prm)).map_err(|e| e.to_string())?;
            println!("{} -> {}: tris {t0} -> {t1}, vertices {v0} -> {v1} (+{av}), {sk} tris left whole (chunk index space)", args[1], args[2]);
            Ok(())
        }
        _ => Err("usage: prm-subdiv info <in.prm> | cook <in.prm> <out.prm> <max-edge>".into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("prm-subdiv: {e}");
            ExitCode::FAILURE
        }
    }
}
