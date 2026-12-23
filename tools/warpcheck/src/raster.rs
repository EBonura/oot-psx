//! Per-pixel texel map of the displayed PS1 frame, rebuilt from the frontend's
//! GP0 draw dump (`--dump-hw X --dump-draws Y`).
//!
//! Follows PSoXide's rasteriser: quads are (v0,v1,v2)+(v1,v2,v3), pixel
//! centres at integer coordinates, top-left fill rule, drawing area clip and
//! offset. UV is the affine plane through the three vertices evaluated at the
//! pixel, as the GPU's UV DDA does to within its own truncation (~0.7 texel,
//! the noise floor of the instrument).

pub const W: usize = 320;
pub const H: usize = 240;

pub struct Prim {
    /// The GP0 draw as dumped (CSV line), for debugging.
    pub line: String,
    pub tw: u32,
}

pub struct Frame {
    pub prim: Vec<i32>,
    pub u: Vec<f64>,
    pub v: Vec<f64>,
    pub textured: Vec<bool>,
    pub semi: Vec<bool>,
    pub prims: Vec<Prim>,
}

#[derive(Clone, Copy)]
struct State {
    ox: i32,
    oy: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    tw: u32,
}

fn s11(v: u32) -> i32 {
    let v = (v & 0x7FF) as i32;
    if v & 0x400 != 0 {
        v - 0x800
    } else {
        v
    }
}

fn parse(line: &str) -> (u32, Vec<u32>) {
    let mut f = line.split(',');
    f.next();
    let op = u32::from_str_radix(f.next().unwrap_or("0"), 16).unwrap_or(0);
    let w = f.map(|x| u32::from_str_radix(x, 16).unwrap_or(0)).collect();
    (op, w)
}

impl State {
    fn apply(&mut self, op: u32, w0: u32) {
        match op {
            0xE2 => self.tw = w0 & 0xFFFFF,
            0xE3 => (self.x0, self.y0) = ((w0 & 0x3FF) as i32, ((w0 >> 10) & 0x1FF) as i32),
            0xE4 => (self.x1, self.y1) = ((w0 & 0x3FF) as i32, ((w0 >> 10) & 0x1FF) as i32),
            0xE5 => (self.ox, self.oy) = (s11(w0), s11(w0 >> 11)),
            _ => {}
        }
    }
}

/// Rasterise the frame whose clear (GP0 02h) fills the buffer at `display_y`;
/// the frame ends at the GPU IRQ (1Fh) or the next clear.
pub fn rasterise(csv: &str, display_y: i32) -> Frame {
    let lines: Vec<&str> = csv.lines().collect();
    let is = |l: &str, op: &str| l.split(',').nth(1) == Some(op);
    let start = (0..lines.len())
        .rev()
        .find(|&i| is(lines[i], "02") && ((parse(lines[i]).1[1] >> 16) & 0x3FF) as i32 == display_y)
        .expect("no display clear in draw dump");
    let mut end = start + 1;
    while end < lines.len() && !is(lines[end], "1F") && !is(lines[end], "02") {
        end += 1;
    }
    let mut st = State { ox: 0, oy: 0, x0: 0, y0: 0, x1: 1023, y1: 511, tw: 0 };
    for l in &lines[start.saturating_sub(400)..start] {
        let (op, w) = parse(l);
        if (0xE1..=0xE6).contains(&op) {
            st.apply(op, w[0]);
        }
    }
    let mut fr = Frame {
        prim: vec![-1; W * H],
        u: vec![f64::NAN; W * H],
        v: vec![f64::NAN; W * H],
        textured: vec![false; W * H],
        semi: vec![false; W * H],
        prims: Vec::new(),
    };
    let dy = display_y;
    for l in &lines[start..end] {
        let (op, w) = parse(l);
        if (0xE1..=0xE6).contains(&op) {
            st.apply(op, w[0]);
            continue;
        }
        if (0x20..=0x3F).contains(&op) {
            let (gour, quad, tex, semi) = (op & 0x10 != 0, op & 0x08 != 0, op & 0x04 != 0, op & 0x02 != 0);
            let n = if quad { 4 } else { 3 };
            let mut verts = Vec::new();
            let mut uvs = Vec::new();
            let mut k = 1;
            for i in 0..n {
                if gour && i > 0 {
                    k += 1;
                }
                let xy = w[k];
                k += 1;
                verts.push((s11(xy) + st.ox, s11(xy >> 16) + st.oy));
                if tex {
                    let uv = w[k];
                    k += 1;
                    uvs.push(((uv & 255) as f64, ((uv >> 8) & 255) as f64));
                }
            }
            let pid = fr.prims.len() as i32;
            fr.prims.push(Prim { line: l.to_string(), tw: st.tw });
            let uv = |a: usize| if tex { Some([uvs[a], uvs[a + 1], uvs[a + 2]]) } else { None };
            tri(&mut fr, &st, dy, pid, [verts[0], verts[1], verts[2]], uv(0), semi);
            if quad {
                tri(&mut fr, &st, dy, pid, [verts[1], verts[2], verts[3]], uv(1), semi);
            }
        } else if (0x60..=0x7F).contains(&op) {
            let (tex, semi) = (op & 0x04 != 0, op & 0x02 != 0);
            let size = (op >> 3) & 3;
            let (x, y) = (s11(w[1]) + st.ox, s11(w[1] >> 16) + st.oy);
            let k = if tex { 3 } else { 2 };
            let (ww, hh) = match size {
                0 => ((w[k] & 0x3FF) as i32, ((w[k] >> 16) & 0x1FF) as i32),
                1 => (1, 1),
                2 => (8, 8),
                _ => (16, 16),
            };
            let pid = fr.prims.len() as i32;
            fr.prims.push(Prim { line: l.to_string(), tw: st.tw });
            let (xa, xb) = (x.max(st.x0).max(0), (x + ww - 1).min(st.x1).min(W as i32 - 1));
            let (ya, yb) = (y.max(st.y0).max(dy), (y + hh - 1).min(st.y1).min(dy + H as i32 - 1));
            for py in ya..=yb {
                for px in xa..=xb {
                    let i = (py - dy) as usize * W + px as usize;
                    if semi {
                        fr.semi[i] = true;
                    } else {
                        fr.prim[i] = pid;
                        fr.textured[i] = false;
                        fr.u[i] = f64::NAN;
                    }
                }
            }
        }
    }
    fr
}

fn tri(
    fr: &mut Frame,
    st: &State,
    dy: i32,
    pid: i32,
    p: [(i32, i32); 3],
    uv: Option<[(f64, f64); 3]>,
    semi: bool,
) {
    let [(x0, y0), (mut x1, mut y1), (mut x2, mut y2)] = p;
    let mut uv = uv;
    let mut area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if area == 0 {
        return;
    }
    let big = |a: i32, b: i32, lim: i32| (a - b).abs() >= lim;
    if big(x1, x0, 1024) || big(x2, x0, 1024) || big(x2, x1, 1024) || big(y1, y0, 512) || big(y2, y0, 512) || big(y2, y1, 512) {
        return; // the GPU drops oversized primitives
    }
    if area < 0 {
        std::mem::swap(&mut x1, &mut x2);
        std::mem::swap(&mut y1, &mut y2);
        if let Some(t) = uv.as_mut() {
            t.swap(1, 2);
        }
        area = -area;
    }
    let bx0 = x0.min(x1).min(x2).max(st.x0).max(0);
    let bx1 = x0.max(x1).max(x2).min(st.x1).min(W as i32 - 1);
    let by0 = y0.min(y1).min(y2).max(st.y0).max(dy);
    let by1 = y0.max(y1).max(y2).min(st.y1).min(dy + H as i32 - 1);
    let edge = |ax: i32, ay: i32, bx: i32, by: i32, x: i32, y: i32| {
        let e = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
        let tl = (ay == by && bx < ax) || by < ay;
        e > 0 || (e == 0 && tl)
    };
    for y in by0..=by1 {
        for x in bx0..=bx1 {
            if !(edge(x1, y1, x2, y2, x, y) && edge(x2, y2, x0, y0, x, y) && edge(x0, y0, x1, y1, x, y)) {
                continue;
            }
            let i = (y - dy) as usize * W + x as usize;
            if semi {
                fr.semi[i] = true;
                continue;
            }
            fr.prim[i] = pid;
            match uv {
                Some([(u0, v0), (u1, v1), (u2, v2)]) => {
                    let (px, py, a) = (x as f64, y as f64, area as f64);
                    let l1 = ((px - x0 as f64) * (y2 - y0) as f64 - (x2 - x0) as f64 * (py - y0 as f64)) / a;
                    let l2 = ((x1 - x0) as f64 * (py - y0 as f64) - (px - x0 as f64) * (y1 - y0) as f64) / a;
                    let l0 = 1.0 - l1 - l2;
                    fr.u[i] = l0 * u0 + l1 * u1 + l2 * u2;
                    fr.v[i] = l0 * v0 + l1 * v1 + l2 * v2;
                    fr.textured[i] = true;
                }
                None => {
                    fr.textured[i] = false;
                    fr.u[i] = f64::NAN;
                }
            }
        }
    }
}
