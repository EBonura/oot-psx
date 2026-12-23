//! Minimap textures and compass transforms from z_map_exp.c for `game/src/minimap.rs`.
//! `--deku-minimaps <dir>` cooks 13 I4 maps from map_i_static. Index 0 is transparent,
//! indices 1..15 carry intensity. The original variable opacity is approximated by PS1 average blending.
//!
//! `--minimap <out> --minimap-index <n>` cooks one area's map (`n` = scene id - SCENE_HYRULE_FIELD, Kokiri Forest 4):
//! * the texture: IA4 (3-bit intensity, 1-bit alpha) in `map_grand_static` at `owMinimapTexOffset[n]`, `owMinimapWidth[n]`
//!   x `owMinimapHeight[n]`, drawn 1:1 at (`owMinimapPosX[n]`, `owMinimapPosY[n]`) with `G_CC_MODULATEIA_PRIM`, the primitive
//!   colour `R_MINIMAP_COLOR` (0, 255, 255; z_construct.c) and the overworld `minimapAlpha` 170 (z_parameter.c);
//! * `owCompassInfo[n]`: the scale and offset that put Link's x/z on the map;
//! * the compass arrow (`gCompassArrowDL`, gameplay_keep): its three vertices, drawn by `Minimap_DrawCompassIcons` at
//!   `Matrix_Scale(0.4)` and `Matrix_RotateX(-1.6)` after the yaw.
//!
//! The map tables are `gMapDataTable`'s arrays in the `code` file (z_map_data.c). They are found by their shape, not by an
//! address: `owMinimapTexSize[24]` followed by `owMinimapTexOffset[24]` with offset 0 first and every offset the previous one
//! plus its size; the widths and heights are the two `[24]` arrays after them whose `w * h / 2` is every size. The positions
//! and the compass rows sit between them in source order (z_map_data.c), so their place is fixed once the two ends match.
//!
//! Output, little endian (`MMP1`, 32-byte header):
//! * `"MMP1"`, `i16` x, y (screen), `u16` w, h, `i16` compass scale x, scale y, offset x, offset y
//! * the arrow: three `[i16; 2]` vertices (model x, z times the 0.4 scale, Q8 pixels; the model's y is 0)
//! * `w * h / 2` bytes: 4-bit indices, low nibble first (0 = transparent, 1 + intensity where the texel's alpha bit is set)
//! * 16 ABGR1555 CLUT entries, STP set on the opaque ones so the PS1 draws them with the average blend
//! * `u8` span count, then each span `[u8; 4]` x0, y0, x1, y1 (map texels, end exclusive): the rectangles the PS1 draws
//!   instead of the whole map. Bands of `BAND` rows, each cut to the column runs that hold an opaque texel (runs closer than
//!   `GAP` merged). The GPU's time goes with the pixels it blends, and Kokiri's map is half transparent.
//!
//! The PS1's average blend is `(back + front) / 2`; the N64 weighs the map at 170/255. As `hud.rs dim_clut` does for the
//! buttons, the front colour is `2a * colour + (1 - 2a) * FLOOR` with a = 170/255, exact where the background is FLOOR and
//! off by `(2a - 1) / 2 * (back - FLOOR)` elsewhere; it clamps at 255 for the brightest texels.

/// `R_MINIMAP_COLOR` (z_construct.c) and the overworld `minimapAlpha` (z_parameter.c Interface_UpdateHudAlphas).
const COLOR: [u32; 3] = [0, 255, 255];
const ALPHA: u32 = 170;
/// The background level the blend compensation is exact at (the same as the dimmed buttons').
const FLOOR: i32 = 100;
/// `gCompassArrowDL` and its vertices in gameplay_keep (assets/xml/objects/gameplay_keep.xml, NTSC 1.2).
const ARROW_DL: usize = 0xC820;
const ARROW_VTX: usize = 0xC848;
/// `VREG(9) / 100` (z_construct.c: 40).
const ARROW_SCALE: f64 = 0.4;
const AREAS: usize = 24;
/// Span bands and the gap two runs merge across (Kokiri: 10 rectangles, 3,306 of 5,952 texels).
const BAND: u32 = 8;
const GAP: u32 = 4;
/// The most spans the game keeps (`game/src/minimap.rs` `SPANS`).
const MAX_SPANS: usize = 16;

fn be16(b: &[u8], at: usize) -> i32 {
    i16::from_be_bytes([b[at], b[at + 1]]) as i32
}
fn beu16(b: &[u8], at: usize) -> u32 {
    u16::from_be_bytes([b[at], b[at + 1]]) as u32
}

/// The tables: (sizes, offsets, posX, posY, compass[4], width, height), each `AREAS` long.
struct Tables {
    size: Vec<u32>,
    offset: Vec<u32>,
    pos: Vec<(i32, i32)>,
    compass: Vec<[i32; 4]>,
    dims: Vec<(u32, u32)>,
    /// `owEntranceIconPosX`, `owEntranceIconPosY` (`AREAS` each) and `owEntranceFlag` (`ENTRANCE_FLAGS`), the arrays after the
    /// heights in z_map_data.c.
    entrance: Vec<(i32, i32)>,
    entrance_flag: Vec<u32>,
    at: usize,
}

/// `owEntranceFlag` has one row for each of the 20 overworld areas.
const ENTRANCE_FLAGS: usize = 20;
/// `gMapDungeonEntranceIconTex` (assets/xml/textures/parameter_static.xml): 8x8 RGBA16.
const ENTRANCE_ICON: usize = 0x2500;

/// The dungeon entrance icon of an area, ready for [`encode`]: its place on the map (texels from the map's corner), the infTable
/// word 0x1A bit that shows it (0xFFFF: always) and its 64 RGBA5551 texels.
pub struct Entrance {
    at: (i32, i32),
    flag: u16,
    texels: [u16; 64],
}

fn find_tables(code: &[u8]) -> Result<Tables, String> {
    let n = AREAS * 2;
    let mut found = Vec::new();
    let mut at = 0;
    while at + 2 * n <= code.len() {
        let size = |i: usize| beu16(code, at + 2 * i);
        let offset = |i: usize| beu16(code, at + n + 2 * i);
        if offset(0) == 0 && size(0) != 0 && (1..AREAS).all(|i| size(i) != 0 && offset(i) == offset(i - 1) + size(i - 1)) {
            found.push(at);
        }
        at += 2;
    }
    let [at] = found[..] else { return Err(format!("owMinimapTexSize/Offset: {} matches in code", found.len())) };
    let size: Vec<u32> = (0..AREAS).map(|i| beu16(code, at + 2 * i)).collect();
    let offset: Vec<u32> = (0..AREAS).map(|i| beu16(code, at + n + 2 * i)).collect();
    // z_map_data.c order: sizes, offsets, posX, posY, owCompassInfo[24][4], dgnTexIndexBase[10], dgnCompassInfo[10][4],
    // width, height.
    let pos_x = at + 2 * n;
    let pos_y = pos_x + n;
    let compass = pos_y + n;
    let width = compass + AREAS * 8 + 10 * 2 + 10 * 8;
    let height = width + n;
    if height + n > code.len() {
        return Err("truncated minimap table".into());
    }
    let dims: Vec<(u32, u32)> = (0..AREAS).map(|i| (beu16(code, width + 2 * i), beu16(code, height + 2 * i))).collect();
    let (ent_x, ent_y) = (height + n, height + 2 * n);
    let ent_flag = height + 3 * n;
    if ent_flag + 2 * ENTRANCE_FLAGS > code.len() {
        return Err("truncated entrance icon table".into());
    }
    let entrance_flag: Vec<u32> = (0..ENTRANCE_FLAGS).map(|i| beu16(code, ent_flag + 2 * i)).collect();
    // gBitFlags[flag] of a u16 infTable word: a bit 0..15, or 0xFFFF for an icon that is always shown.
    if let Some(i) = entrance_flag.iter().position(|&f| f != 0xFFFF && f > 15) {
        return Err(format!("owEntranceFlag at code+{ent_flag:#x}: area {i} is {:#x}", entrance_flag[i]));
    }
    if let Some(i) = (0..AREAS).find(|&i| dims[i].0 * dims[i].1 / 2 != size[i]) {
        return Err(format!("owMinimapWidth/Height at code+{width:#x}: area {i} is {:?}, size {}", dims[i], size[i]));
    }
    Ok(Tables {
        pos: (0..AREAS).map(|i| (be16(code, pos_x + 2 * i), be16(code, pos_y + 2 * i))).collect(),
        compass: (0..AREAS).map(|i| std::array::from_fn(|k| be16(code, compass + 8 * i + 2 * k))).collect(),
        entrance: (0..AREAS).map(|i| (be16(code, ent_x + 2 * i), be16(code, ent_y + 2 * i))).collect(),
        entrance_flag,
        size,
        offset,
        dims,
        at,
    })
}

/// The arrow's three vertices (x, y, z), from `gCompassArrowDL`: one G_VTX of three, one G_TRI1 of them.
fn arrow(keep: &[u8]) -> Result<[[i32; 3]; 3], String> {
    if keep.len() < ARROW_VTX + 3 * 16 {
        return Err("truncated gameplay_keep compass vertices".into());
    }
    let word = |at: usize| u32::from_be_bytes([keep[at], keep[at + 1], keep[at + 2], keep[at + 3]]);
    let mut order = None;
    let mut loaded = false;
    for k in 0..5 {
        let (w0, w1) = (word(ARROW_DL + 8 * k), word(ARROW_DL + 8 * k + 4));
        match w0 >> 24 {
            0x01 => {
                if (w0 >> 12) & 0xFF != 3 || (w0 >> 1) & 0x7F != 3 || w1 != 0x0400_0000 | ARROW_VTX as u32 {
                    return Err(format!("gCompassArrowDL G_VTX {w0:08x} {w1:08x}"));
                }
                loaded = true;
            }
            0x05 => order = Some([(w0 >> 16) & 0xFF, (w0 >> 8) & 0xFF, w0 & 0xFF].map(|s| s as usize / 2)),
            0xDF => break,
            // G_RDPPIPESYNC, G_GEOMETRYMODE and G_TEXTURE off: no effect on the flat shape.
            0xE7 | 0xD9 => {}
            0xD7 if w0 & 0xFF == 0 => {}
            _ => return Err(format!("gCompassArrowDL command {w0:08x} {w1:08x}")),
        }
    }
    let order = order.filter(|_| loaded).ok_or("gCompassArrowDL: no G_VTX + G_TRI1")?;
    if order.iter().any(|&s| s > 2) {
        return Err(format!("gCompassArrowDL triangle {order:?}"));
    }
    Ok(order.map(|s| {
        let o = ARROW_VTX + 16 * s;
        [be16(keep, o), be16(keep, o + 2), be16(keep, o + 4)]
    }))
}

pub fn extract(code: &[u8], keep: &[u8], grand: &[u8], param: &[u8], index: usize) -> Result<(String, Vec<u8>), String> {
    if index >= 20 {
        return Err(format!("minimap index {index}: the overworld areas are 0..19"));
    }
    let t = find_tables(code)?;
    let (w, h) = t.dims[index];
    let (x, y) = t.pos[index];
    let (start, size) = (t.offset[index] as usize, t.size[index] as usize);
    let tex = grand.get(start..start + size).ok_or("map_grand_static is shorter than the table")?;
    if w % 4 != 0 {
        return Err(format!("width {w} is not a whole number of VRAM halfwords"));
    }
    // `Minimap_Draw` puts the icon with gSPTextureRectangle, whose coordinates are 12-bit 10.2 fixed point: the table's negative
    // rows wrap onto the screen (Kokiri Forest's (273, -850) is (273, 174), inside its map). Areas whose icon would land outside
    // the map (the (1, 0) rows: the screen's top left corner, in the overscan) get none.
    let wrap = |v: i32| ((v << 2) & 0xFFF) >> 2;
    let (ex, ey) = t.entrance[index];
    let at = (wrap(ex) - x, wrap(ey) - y);
    let entrance = if at.0 >= 0 && at.1 >= 0 && at.0 + 8 <= w as i32 && at.1 + 8 <= h as i32 {
        let icon = param.get(ENTRANCE_ICON..ENTRANCE_ICON + 128).ok_or("parameter_static is shorter than the entrance icon")?;
        Some(Entrance { at, flag: t.entrance_flag[index] as u16, texels: std::array::from_fn(|i| beu16(icon, 2 * i) as u16) })
    } else {
        None
    };
    encode(keep, tex, (x, y), (w, h), t.compass[index], false, entrance,
        format!("map tables at code+{:#x}; area {index}: {w}x{h} at ({x},{y}), map_grand_static+{start:#x} ({size} B)", t.at))
}

/// z_map_data.c stores the X and Y offsets separately, each with 44
/// entries per dungeon. The last two maps are extra views of the lobby.
pub fn deku(code: &[u8], keep: &[u8], maps: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    const ROW: usize = 10 * 44 * 2;
    const SIZE: usize = 96 * 85 / 2;
    let t = find_tables(code)?;
    let count = t.at.checked_sub(12 + 10 * 2).ok_or("missing dungeon counts")?;
    let x = count.checked_sub(2 * ROW).ok_or("missing room compass offsets")?;
    let scale = t.at + AREAS * 16 + 10 * 2;
    let base = beu16(code, count + 12) as usize;
    if code[count] != 13 || beu16(code, count + 14) as usize != base + 13 {
        return Err("expected 13 Deku Tree minimaps".into());
    }
    (0..13).map(|room| {
        let start = (base + room) * SIZE;
        let tex = maps.get(start..start + SIZE).ok_or("truncated map_i_static")?;
        let compass = [be16(code, scale), be16(code, scale + 2),
                       be16(code, x + room * 2), be16(code, x + ROW + room * 2)];
        encode(keep, tex, (204, 140), (96, 85), compass, true, None, format!("Deku Tree map {room}"))
            .map(|(_, blob)| blob)
    }).collect()
}

/// Prefix small texture blobs before writing the PRM's absolute trailer
/// offsets. The streaming ring discards these pixels after upload. Mesh
/// offsets, texture indices and the size of the retained room stay fixed.
pub fn attach(prm: &mut Vec<u8>, room: u8, marker: impl Fn(bool) -> Result<Vec<u8>, String>,
              read: impl Fn(u8) -> Result<Vec<u8>, String>) -> Result<(), String> {
    if room > 11 || prm.len() < 20 || &prm[..4] != b"PRM\x04" {
        return Err("expected a v4 Deku Tree room".into());
    }
    let mut records = Vec::new();
    let lobby = matches!(room, 0 | 11);
    let ids: &[u8] = if lobby { &[0, 11, 12] } else { std::slice::from_ref(&room) };
    for &id in ids {
        let m = read(id)?;
        if m.len() < 4145 || &m[..4] != b"MMP1" || m[8..12] != [96, 0, 85, 0] {
            return Err(format!("bad Deku map {id}"));
        }
        let side = match id { 1 | 2 | 4 | 6 | 8 => 48, 7 => 72, _ => 64 };
        let mut record = vec![b'D', b'M', b'A', b'P', room, id, side as u8, side as u8];
        record.extend_from_slice(&m[4..32]);
        record.extend_from_slice(&m[4112..4144]);
        for (y, row) in m[32..4112].chunks_exact(48).enumerate() {
            let skip = if y < 85 - side { 48 } else { 48 - side / 2 };
            if row[..skip].iter().any(|&b| b != 0) {
                return Err(format!("Deku map {id} exceeds its crop"));
            }
            record.extend_from_slice(&row[skip..]);
        }
        records.push(record);
    }
    if lobby {
        // Map 11 shares its first 24 rows with 0 and last 16 with 12.
        // The two full 64x64 squares sit above the message icon, and
        // the 64x24 middle strip sits beside it. No CD read on a climb.
        let a = 68 + 24 * 32;
        let b = 68 + 48 * 32;
        if records[0][68..a] != records[1][68..a] || records[1][b..] != records[2][b..] {
            return Err("Deku lobby shared rows changed".into());
        }
        records[1].copy_within(a..b, 68);
        records[1].truncate(68 + b - a);
        records[1][7] = 24;
    }
    if matches!(ids[0], 0 | 2 | 3 | 9 | 10) {
        let tile = marker(room == 9)?;
        if tile.len() != 128 {
            return Err("invalid minimap marker".into());
        }
        records[0].extend(tile);
    }
    let count = u16::from_le_bytes(prm[10..12].try_into().unwrap()) as usize;
    let word = |p: &[u8], i| u32::from_le_bytes(p[i..i+4].try_into().unwrap()) as usize;
    let table = word(prm, 16);
    let base = table + 12 * count;
    if base > prm.len() || count < records.len() || count > 144 {
        return Err("invalid Deku texture table".into());
    }
    let mut entries: Vec<_> = (table..base).step_by(12).collect();
    entries.sort_by_key(|&at| word(prm, at + 4));
    for (&at, record) in entries.iter().zip(records) {
        let start = base + word(prm, at);
        let size = word(prm, at + 4);
        if start + size > prm.len() || size + record.len() > 4156 {
            return Err(format!("Deku room {room} map exceeds texture ring"));
        }
        let n = record.len() as u32;
        prm.splice(start..start, record);
        prm[at+4..at+8].copy_from_slice(&(size as u32 + n).to_le_bytes());
        for next in (at + 12..base).step_by(12) {
            let offset = word(prm, next) as u32 + n;
            prm[next..next+4].copy_from_slice(&offset.to_le_bytes());
        }
    }
    Ok(())
}

fn encode(keep: &[u8], tex: &[u8], (x, y): (i32, i32), (w, h): (u32, u32),
          compass: [i32; 4], dungeon: bool, entrance: Option<Entrance>, label: String) -> Result<(String, Vec<u8>), String> {
    let verts = arrow(keep)?;
    if verts.iter().any(|v| v[1] != 0) {
        return Err(format!("gCompassArrowVtx {verts:?} is not flat (y != 0)"));
    }

    let mut out = b"MMP1".to_vec();
    for v in [x, y, w as i32, h as i32] {
        out.extend_from_slice(&(v as i16).to_le_bytes());
    }
    for v in compass {
        out.extend_from_slice(&(v as i16).to_le_bytes());
    }
    for v in &verts {
        for c in [v[0], v[2]] {
            let q8 = (f64::from(c) * ARROW_SCALE * 256.0).round() as i16;
            out.extend_from_slice(&q8.to_le_bytes());
        }
    }
    debug_assert_eq!(out.len(), 32);
    // IA4 nibble: intensity in bits 3..1, alpha in bit 0; high nibble first on the N64, low nibble first on the PS1.
    // Dungeon maps use I4. All four bits modulate coverage, including even indices.
    let index_of = |n: u8| if dungeon { n } else if n & 1 == 0 { 0 } else { 1 + (n >> 1) };
    for b in tex {
        out.push(index_of(b >> 4) | index_of(b & 0xF) << 4);
    }
    let mut clut = [0u16; 16];
    if dungeon {
        // The guest uses one average-blend pass. Keep zero transparent and
        // modulate the original primitive colour by the I4 coverage.
        for i in 1..16u16 {
            let cyan = (255 * i / 15) >> 3;
            clut[i as usize] = 0x8000 | cyan << 10 | cyan << 5 | ((100 * i / 15) >> 3);
        }
    } else {
        for i in 0..8u32 {
            let i8 = (i << 5) | (i << 2) | (i >> 1);
            let ch = |c: u32| {
                let colour = (c * i8 / 255) as i32;
                let front = (2 * ALPHA as i32 * colour + (255 - 2 * ALPHA as i32) * FLOOR) / 255;
                (front.clamp(0, 255) >> 3) as u16
            };
            clut[1 + i as usize] = 0x8000 | ch(COLOR[2]) << 10 | ch(COLOR[1]) << 5 | ch(COLOR[0]);
        }
    }
    // The entrance icon is drawn after the map with the same G_CC_MODULATEIA_PRIM: each opaque texel times R_MINIMAP_COLOR at
    // minimapAlpha, here through the same average-blend compensation, in the CLUT's free entries 9..15.
    let mut icon_index = [0u8; 64];
    if let Some(e) = entrance.as_ref() {
        let front = |c5: u16, prim: u32| {
            let c = u32::from(c5) * 255 / 31 * prim / 255;
            ((2 * ALPHA as i32 * c as i32 + (255 - 2 * ALPHA as i32) * FLOOR) / 255).clamp(0, 255) as u16 >> 3
        };
        let mut colours: Vec<(u16, u32)> = Vec::new();
        let mut cooked = [0u16; 64];
        for (k, &t) in e.texels.iter().enumerate() {
            if t & 1 == 0 { continue; }
            let c = 0x8000 | front(t >> 1 & 31, COLOR[2]) << 10 | front(t >> 6 & 31, COLOR[1]) << 5 | front(t >> 11, COLOR[0]);
            cooked[k] = c;
            match colours.iter_mut().find(|p| p.0 == c) { Some(p) => p.1 += 1, None => colours.push((c, 1)) }
        }
        // At most seven: the least used colour merges into its nearest until they fit.
        let dist = |a: u16, b: u16| (0..3).map(|s| { let d = i32::from(a >> (5 * s) & 31) - i32::from(b >> (5 * s) & 31); d * d }).sum::<i32>();
        while colours.len() > 7 {
            colours.sort_by_key(|p| std::cmp::Reverse(p.1));
            colours.pop();
        }
        for (k, &c) in cooked.iter().enumerate() {
            if c == 0 { continue; }
            let best = (0..colours.len()).min_by_key(|&i| dist(colours[i].0, c)).unwrap_or(0);
            icon_index[k] = 9 + best as u8;
        }
        for (i, p) in colours.iter().enumerate() { clut[9 + i] = p.0; }
    }
    for c in clut {
        out.extend_from_slice(&c.to_le_bytes());
    }
    let opaque = |x: u32, y: u32| {
        let n = (y * w + x) as usize;
        index_of((tex[n / 2] >> if n % 2 == 0 { 4 } else { 0 }) & 15) != 0
    };
    let mut spans: Vec<[u8; 4]> = Vec::new();
    for y0 in (0..h).step_by(BAND as usize) {
        let y1 = (y0 + BAND).min(h);
        let mut run: Option<(u32, u32)> = None;
        for x in 0..=w {
            let on = x < w && (y0..y1).any(|y| opaque(x, y));
            match (on, run) {
                (true, None) => run = Some((x, x + 1)),
                (true, Some((a, e))) if x <= e + GAP => run = Some((a, x + 1)),
                (true, Some((a, e))) => {
                    spans.push([a as u8, y0 as u8, e as u8, y1 as u8]);
                    run = Some((x, x + 1));
                }
                (false, _) => {}
            }
        }
        if let Some((a, e)) = run {
            spans.push([a as u8, y0 as u8, e as u8, y1 as u8]);
        }
    }
    // Merge across the cheapest transparent gap in a band until the HUD
    // table fits. No opaque texel is removed or blended twice.
    while spans.len() > MAX_SPANS {
        let (i, _) = spans.windows(2).enumerate()
            .filter(|(_, pair)| pair[0][1] == pair[1][1])
            .min_by_key(|(_, pair)| u32::from(pair[1][0] - pair[0][2]) * u32::from(pair[0][3] - pair[0][1]))
            .ok_or("more nonempty bands than HUD spans")?;
        spans[i][2] = spans.remove(i + 1)[2];
    }
    // The icon's rectangle is a span of its own (its texels may sit where the map is transparent).
    let patch = entrance.as_ref().map(|e| {
        let (x0, y0) = ((e.at.0 as u32) & !3, e.at.1 as u32);
        let x1 = (e.at.0 as u32 + 8 + 3) & !3;
        (e, x0, y0, x1, y0 + 8)
    });
    if let Some((_, x0, y0, x1, y1)) = patch {
        if spans.len() >= MAX_SPANS { return Err("no HUD span left for the entrance icon".into()); }
        spans.push([x0 as u8, y0 as u8, x1 as u8, y1 as u8]);
    }
    out.push(spans.len() as u8);
    out.extend(spans.iter().flatten());
    // Then the entrance patch: u8 present; x0 (texels, a multiple of 4), y0, width (a multiple of 4), height, the u16 infTable
    // word 0x1A bit (0xFFFF: always), and the map's texels under it with the icon's opaque ones over them, 4-bit, low nibble first.
    match patch {
        None => out.push(0),
        Some((e, x0, y0, x1, y1)) => {
            out.extend_from_slice(&[1, x0 as u8, y0 as u8, (x1 - x0) as u8, (y1 - y0) as u8]);
            out.extend_from_slice(&e.flag.to_le_bytes());
            let map_texel = |x: u32, y: u32| {
                let n = (y * w + x) as usize;
                index_of((tex[n / 2] >> if n % 2 == 0 { 4 } else { 0 }) & 15)
            };
            for y in y0..y1 {
                for x in (x0..x1).step_by(2) {
                    let texel = |x: u32| {
                        let (ix, iy) = (x as i32 - e.at.0, y as i32 - e.at.1);
                        let icon = if (0..8).contains(&ix) && (0..8).contains(&iy) { icon_index[(iy * 8 + ix) as usize] } else { 0 };
                        if icon != 0 { icon } else if x < w { map_texel(x, y) } else { 0 }
                    };
                    out.push(texel(x) | texel(x + 1) << 4);
                }
            }
        }
    }
    // Then, for an overworld map, the fade's two CLUTs (`minimapAlpha` below 170, `Interface_UpdateHudAlphas` ramps it from 0): the
    // N64 blends `B (1 - a) + C a`; with the background at the floor level the compensation above assumes, that is `B + a (C - FLOOR)`,
    // drawn as an additive pass of `max(C - FLOOR, 0)` and a subtractive pass of `max(FLOOR - C, 0)`, each at `a` (the vertex tint).
    // C is recovered from each front entry by undoing the average-blend compensation.
    if !dungeon {
        let raw = |front5: u16| ((255 * i32::from(front5 << 3 | front5 >> 2) - (255 - 2 * ALPHA as i32) * FLOOR) / (2 * ALPHA as i32)).clamp(0, 255);
        for sign in [1i32, -1] {
            for (i, &c) in clut.iter().enumerate() {
                let entry = if i == 0 || c == 0 { 0 } else {
                    let ch = |s: u16| ((sign * (raw(c >> s & 31) - FLOOR)).clamp(0, 255) >> 3) as u16;
                    0x8000 | ch(10) << 10 | ch(5) << 5 | ch(0)
                };
                out.extend_from_slice(&entry.to_le_bytes());
            }
        }
    }
    let note = format!(
        "{label}, compass {compass:?}, arrow {verts:?}, {} spans of {} texels",
        spans.len(), spans.iter().map(|s| u32::from(s[2] - s[0]) * u32::from(s[3] - s[1])).sum::<u32>()
    );
    Ok((note, out))
}

#[test]
fn dungeon_i4_keeps_even_texels_when_sparse_rows_exceed_the_span_budget() {
    let mut keep = vec![0; ARROW_VTX + 48];
    for (k, word) in [0x0100_3006u32, 0x0400_0000 | ARROW_VTX as u32, 0x0500_0204, 0, 0xdf00_0000].iter().enumerate() {
        let start = ARROW_DL + k * 4;
        keep[start..start + 4].copy_from_slice(&word.to_be_bytes());
    }
    let mut tex = [0; 96 * 85 / 2];
    for y in (0..85).step_by(8) {
        for x in [0, 20, 95] {
            tex[y * 48 + x / 2] = if x == 95 { 0x02 } else { 0x40 };
        }
    }
    let (_, blob) = encode(&keep, &tex, (204, 140), (96, 85), [3, 3, 1090, -660], true, None, String::new()).unwrap();
    assert_eq!((blob[32], blob[79]), (4, 0x20));
    let count = 32 + tex.len() + 32;
    assert_eq!(usize::from(blob[count]), MAX_SPANS);
    let rects = blob[count + 1..].chunks_exact(4);
    for y in (0..85).step_by(8) {
        for x in [0, 20, 95] {
            assert_eq!(rects.clone().filter(|r| r[0] <= x && x < r[2] && r[1] <= y && y < r[3]).count(), 1);
        }
    }
}
