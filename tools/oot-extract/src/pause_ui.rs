//! Original English item/equipment pages, kept in native small texture tiles.

use crate::rom::Rom;
use std::path::Path;

#[path = "../../../game/src/pause_codec.rs"]
mod codec;

const STATIC_XML: &str =
    include_str!("../../../third_party/oot/assets/xml/textures/icon_item_static.xml");
const ENGLISH_XML: &str =
    include_str!("../../../third_party/oot/assets/xml/textures/icon_item_nes_static.xml");
const PARAMETER_XML: &str =
    include_str!("../../../third_party/oot/assets/xml/textures/parameter_static.xml");

fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split_once(&format!("{name}=\""))?.1.split('"').next()
}

fn texture<'a>(rom: &Rom, name: &str) -> Result<(Vec<u8>, u16, u16, String), String> {
    for (xml, bank) in [
        (STATIC_XML, "icon_item_static"),
        (ENGLISH_XML, "icon_item_nes_static"),
        (PARAMETER_XML, "parameter_static"),
        (include_str!("../../../third_party/oot/assets/xml/textures/icon_item_gameover_static.xml"), "icon_item_gameover_static"),
        (include_str!("../../../third_party/oot/assets/xml/textures/icon_item_24_static.xml"), "icon_item_24_static"),
        (include_str!("../../../third_party/oot/assets/xml/textures/icon_item_dungeon_static.xml"), "icon_item_dungeon_static"),
        (include_str!("../../../third_party/oot/assets/xml/textures/icon_item_field_static.xml"), "icon_item_field_static"),
    ] {
        if let Some(line) = xml
            .lines()
            .find(|line| attribute(line, "Name") == Some(name))
        {
            let parse =
                |key| attribute(line, key).ok_or_else(|| format!("missing {key} in {name}"));
            let width = parse("Width")?
                .parse::<u16>()
                .map_err(|_| format!("bad width {name}"))?;
            let height = parse("Height")?
                .parse::<u16>()
                .map_err(|_| format!("bad height {name}"))?;
            let format = parse("Format")?.to_owned();
            let offset = usize::from_str_radix(parse("Offset")?.trim_start_matches("0x"), 16)
                .map_err(|_| format!("bad offset {name}"))?;
            let count = usize::from(width) * usize::from(height);
            let size = match format.as_str() {
                "ia8" | "ci8" => count,
                "ia4" | "i4" => count / 2,
                "rgba16" => count * 2,
                "rgba32" => count * 4,
                _ => return Err(format!("unsupported texture {name}")),
            };
            let bank_data = rom.file_by_name(bank).map_err(|e| format!("{bank}: {e}"))?;
            let bytes = bank_data
                .get(offset..offset + size)
                .ok_or_else(|| format!("short ROM texture {name}"))?
                .to_vec();
            return Ok((bytes, width, height, format));
        }
    }
    Err(format!("native texture {name} missing"))
}

fn color(r: u8, g: u8, b: u8, opaque: bool) -> u16 {
    if !opaque {
        return 0;
    }
    let c = u16::from(r >> 3) | (u16::from(g >> 3) << 5) | (u16::from(b >> 3) << 10);
    // PS1 texture zero is transparent; opaque native black needs STP set.
    if c == 0 {
        0x8000
    } else {
        c
    }
}

fn header(width: u16, height: u16, depth: u16) -> Vec<u8> {
    let mut out = b"OPUI".to_vec();
    for word in [1, width, height, depth, 0, 0] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out
}

fn cook(bytes: &[u8], width: u16, height: u16, format: &str) -> Result<Vec<u8>, String> {
    let mut out = header(width, height, if format == "rgba32" { 16 } else { 8 });
    match format {
        "rgba32" => {
            for pixel in bytes.chunks_exact(4) {
                out.extend_from_slice(
                    &color(pixel[0], pixel[1], pixel[2], pixel[3] >= 128).to_le_bytes(),
                );
            }
        }
        "ia8" => {
            // Exact displayed colors: zero is transparent,1..16 are the sixteen
            // native intensity levels. No brightness level is quantized away.
            out.extend(
                bytes
                    .iter()
                    .map(|pixel| if pixel & 15 >= 8 { (pixel >> 4) + 1 } else { 0 }),
            );
            for index in 0..256u16 {
                let intensity = index.saturating_sub(1).min(15) as u8 * 17;
                out.extend_from_slice(
                    &color(intensity, intensity, intensity, index > 0 && index <= 16).to_le_bytes(),
                );
            }
        }
        _ => return Err("unexpected tile format".to_owned()),
    }
    if codec::Texture::parse(&out).is_none() {
        return Err("tile exceeds runtime bounds".to_owned());
    }
    Ok(out)
}

/// A page background tile (IA8, alpha from 8 of 15) as 4-bit texels in the pages' one palette. The black page interiors are
/// translucent (alpha 11 of 15: the scene shows at 27% through them, z_kaleido_scope.c draws the pages XLU): index 0, black with STP
/// set, which the pause blends (the PS1 average, twice: the scene at 25%). The opaque levels keep STP clear, so they stay opaque in
/// a blended draw: index `i` is intensity `i`, and opaque black shares index 1 with intensity 1 (8 of 255 for 17).
fn cook_background(bytes: &[u8], width: u16, height: u16, format: &str) -> Result<Vec<u8>, String> {
    if format != "ia8" || bytes.iter().any(|pixel| pixel & 15 < 8) {
        return Err("native pause background is not IA8 from alpha 8".to_owned());
    }
    let index = |pixel: u8| match (pixel >> 4, pixel & 15) {
        (0, 0..=11) => 0,
        (0, _) => 1,
        (intensity, _) => intensity,
    };
    let mut out = header(width, height, 4);
    for pair in bytes.chunks_exact(2) {
        out.push(index(pair[0]) | (index(pair[1]) << 4));
    }
    out.extend_from_slice(&0x8000u16.to_le_bytes());
    out.extend_from_slice(&0x0421u16.to_le_bytes());
    for intensity in 2..16u8 {
        let i = intensity * 17;
        out.extend_from_slice(&color(i, i, i, true).to_le_bytes());
    }
    Ok(out)
}

pub fn extract(rom: &Rom, directory: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut index = 0usize;
    let mut write = |blob: Vec<u8>| -> Result<(), String> {
        let parsed = codec::Texture::parse(&blob).ok_or("invalid pause tile")?;
        if Some((parsed.width, parsed.height, parsed.depth)) != codec::expected(index) {
            return Err(format!("native tile dimensions mismatch {index}"));
        }
        let id = codec::FIRST_ID + index as u32;
        std::fs::write(directory.join(format!("chunk_{id}.opui")), &blob)
            .map_err(|e| e.to_string())?;
        index += 1;
        Ok(())
    };
    // z_kaleido_scope.c411/432: column-major, five native rows per column.
    for page in ["Equipment", "SelectItem"] {
        for column in 0..3 {
            for row in 0..5 {
                let english = row == 0 && (page == "SelectItem" || column == 1);
                let name = format!(
                    "gPause{page}{column}{row}{}Tex",
                    if english { "ENG" } else { "" }
                );
                let (bytes, width, height, format) = texture(rom, &name)?;
                write(cook_background(&bytes, width, height, &format)?)?;
            }
        }
    }
    for name in [
        "SwordKokiri",
        "SwordMaster",
        "SwordBiggoron",
        "ShieldDeku",
        "ShieldHylian",
        "ShieldMirror",
        "TunicKokiri",
        "TunicGoron",
        "TunicZora",
        "BootsKokiri",
        "BootsIron",
        "BootsHover",
    ] {
        let (bytes, width, height, format) = texture(rom, &format!("gItemIcon{name}Tex"))?;
        write(cook(&bytes, width, height, &format)?)?;
    }
    // Four native IA4 corners share one atlas, without inventing cursor art.
    let mut pixels = [0u8; 32 * 32];
    for (corner, name) in ["TopLeft", "TopRight", "BottomLeft", "BottomRight"]
        .iter()
        .enumerate()
    {
        let (bytes, width, height, format) = texture(rom, &format!("gPauseMenuCursor{name}Tex"))?;
        if (width, height, format.as_str()) != (16, 16, "ia4") {
            return Err("native cursor dimensions".to_owned());
        }
        for p in 0..256 {
            let nibble = if p & 1 == 0 {
                bytes[p / 2] >> 4
            } else {
                bytes[p / 2] & 15
            };
            let index = if nibble & 1 == 0 {
                0
            } else {
                (nibble >> 1) + 1
            };
            let x = (corner % 2) * 16 + p % 16;
            let y = (corner / 2) * 16 + p / 16;
            pixels[y * 32 + x] = index;
        }
    }
    let mut cursor = header(32, 32, 4);
    for pair in pixels.chunks_exact(2) {
        cursor.push(pair[0] | (pair[1] << 4));
    }
    for entry in 0..16 {
        let intensity = if entry == 0 {
            0
        } else {
            (((entry - 1).min(7) * 255) / 7) as u8
        };
        cursor.extend_from_slice(&color(intensity, intensity, intensity, entry != 0).to_le_bytes());
    }
    write(cursor)?;
    for name in [
        "gEquippedItemOutlineTex",
        "gPauseToEquipENGTex",
        "gPauseToEquipmentENGTex",
        "gPauseToSelectItemENGTex",
    ] {
        let (bytes, width, height, format) = texture(rom, name)?;
        write(cook(&bytes, width, height, &format)?)?;
    }
    if index != codec::COUNT {
        return Err("native pause asset count mismatch".to_owned());
    }
    // The labels of the quest status and map pages, which the resident pages show at their edges (pause_asset::LABEL_TO_MAP).
    for (tile, name) in [(codec::LABEL_TO_MAP, "gPauseToMapENGTex"), (codec::LABEL_TO_QUEST, "gPauseToQuestStatusENGTex")] {
        let (bytes, width, height, format) = texture(rom, name)?;
        if format != "ia8" {
            return Err(format!("{name} is not IA8"));
        }
        // 4-bit in the furniture's white ramp (the labels are drawn tinted yellow), so both fit one row of the pause's column.
        let blob = furniture_tile(&ramp_indices(&bytes, true), width);
        let parsed = codec::Texture::parse(&blob).ok_or("invalid pause label")?;
        if Some((parsed.width, parsed.height, parsed.depth)) != codec::expected(tile) {
            return Err(format!("native label dimensions mismatch {tile}"));
        }
        std::fs::write(directory.join(format!("label_{tile}.opui")), &blob).map_err(|e| e.to_string())?;
    }
    // The side pages' backgrounds shrunk for the box's side faces (pause_asset::LOW_PAGE_FIRST), in page order.
    for (k, page) in ["Equipment", "QuestStatus", "Map"].iter().enumerate() {
        let tile = codec::LOW_PAGE_FIRST + k;
        let blob = low_page(&page_panel(rom, page)?);
        let parsed = codec::Texture::parse(&blob).ok_or("invalid low page")?;
        if Some((parsed.width, parsed.height, parsed.depth)) != codec::expected(tile) {
            return Err(format!("low page dimensions mismatch {tile}"));
        }
        std::fs::write(directory.join(format!("low_{tile}.opui")), &blob).map_err(|e| e.to_string())?;
    }
    for (tile, blob) in furniture(rom)? {
        let parsed = codec::Texture::parse(&blob).ok_or("invalid furniture tile")?;
        if Some((parsed.width, parsed.height, parsed.depth)) != codec::expected(tile) {
            return Err(format!("furniture dimensions mismatch {tile}"));
        }
        std::fs::write(directory.join(format!("furniture_{tile}.opui")), &blob).map_err(|e| e.to_string())?;
    }
    for (tile, blob) in item_names(rom)? {
        let parsed = codec::Texture::parse(&blob).ok_or("invalid item name tile")?;
        if Some((parsed.width, parsed.height, parsed.depth)) != codec::expected(tile) {
            return Err(format!("item name dimensions mismatch {tile}"));
        }
        std::fs::write(directory.join(format!("names_{tile}.opui")), &blob).map_err(|e| e.to_string())?;
    }
    side_pages(rom, directory)?;
    world_map_pages(rom, directory)?;
    // Player_DrawPause selects original static child joint tables, not an idle clip.
    let keep = rom
        .file_by_name("gameplay_keep")
        .map_err(|e| e.to_string())?;
    let mut joints = b"OPJP".to_vec();
    joints.extend_from_slice(&[2, 0, 24, 0]);
    for offset in [0x2040, 0x20d0] {
        let table = keep
            .get(offset..offset + 24 * 6)
            .ok_or("short child pause joint table")?;
        for word in table.chunks_exact(2) {
            joints.extend_from_slice(&i16::from_be_bytes([word[0], word[1]]).to_le_bytes());
        }
    }
    // Native English equipment names are contiguous 128x16 IA4 textures.
    let names = rom
        .file_by_name("item_name_static")
        .map_err(|e| e.to_string())?;
    let source = names
        .get(0x2d800..0x2d800 + 12 * 1024)
        .ok_or("short native equipment names")?;
    for pair in source {
        let index = |nibble: u8| {
            if nibble & 1 == 0 {
                0
            } else {
                (nibble >> 1) + 1
            }
        };
        joints.push(index(pair >> 4) | (index(pair & 15) << 4));
    }
    if codec::joint_tables(&joints).is_none() {
        return Err("invalid native joint tables".to_owned());
    }
    std::fs::write(
        directory.join(format!("chunk_{}.opjp", codec::JOINT_TABLE_ID)),
        &joints,
    )
    .map_err(|e| e.to_string())?;
    Ok(index)
}

/// A rectangle of VRAM being filled on the host: `width` halfwords by `height` lines from (x, y).
struct Canvas {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    bytes: Vec<u8>,
}

impl Canvas {
    fn new(rect: [u16; 4], height: u16) -> Self {
        Self { x: rect[0], y: rect[1], width: rect[2], height, bytes: vec![0; usize::from(rect[2]) * 2 * usize::from(height)] }
    }

    /// `rows` (`words` halfwords to a line) at VRAM (x, y).
    fn blit(&mut self, x: u16, y: u16, words: u16, rows: &[u8]) -> Result<(), String> {
        let line = usize::from(words) * 2;
        let lines = rows.len() / line;
        if rows.len() % line != 0 || x < self.x || y < self.y || x + words > self.x + self.width
            || usize::from(y - self.y) + lines > usize::from(self.height)
        {
            return Err(format!("blit {x},{y} {words}x{lines} outside {},{} {}x{}", self.x, self.y, self.width, self.height));
        }
        let stride = usize::from(self.width) * 2;
        for (row, source) in rows.chunks_exact(line).enumerate() {
            let at = (usize::from(y - self.y) + row) * stride + usize::from(x - self.x) * 2;
            self.bytes[at..at + line].copy_from_slice(source);
        }
        Ok(())
    }
}

/// The pixels of a cooked tile (`cook`, `cook_background`) and its width in halfwords.
fn pixels(blob: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let tile = codec::Texture::parse(blob).ok_or("invalid cooked tile")?;
    Ok((tile.width / (16 / tile.depth), tile.pixels.to_vec()))
}

/// A 16-bit N64 texture (RGBA5551, big-endian) as PS1 15-bit pixels: alpha 0 is transparent, opaque black keeps STP.
fn cook_rgba16(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for pixel in bytes.chunks_exact(2) {
        let value = u16::from_be_bytes([pixel[0], pixel[1]]);
        let expand = |shift: u16| ((value >> shift) & 31) as u8 * 8;
        out.extend_from_slice(&color(expand(11), expand(6), expand(1), value & 1 != 0).to_le_bytes());
    }
    out
}

/// A side page's chunk: `PANEL` (sector-padded) then `lines` of `EXTRA` (`pause_asset` has the layout).
fn side_chunk(panel: &Canvas, extra: &Canvas) -> Vec<u8> {
    let mut out = Vec::new();
    for sector in 0..codec::PANEL_SECTORS {
        let bytes = codec::side_bytes(sector);
        out.extend_from_slice(&panel.bytes[sector as usize * bytes..(sector as usize + 1) * bytes]);
        out.resize((sector as usize + 1) * 2048, 0);
    }
    out.extend_from_slice(&extra.bytes);
    out
}

/// A page's fifteen background tiles in `PANEL`, as tiles 0..14 sit (z_kaleido_scope.c KaleidoScope_DrawPageSections: column-major).
fn page_panel(rom: &Rom, page: &str) -> Result<Canvas, String> {
    let mut panel = Canvas::new(codec::PANEL, codec::PANEL[3]);
    for column in 0..3u16 {
        for row in 0..5u16 {
            let name = format!("gPause{page}{column}{row}");
            let (bytes, width, height, format) =
                texture(rom, &format!("{name}ENGTex")).or_else(|_| texture(rom, &format!("{name}Tex")))?;
            let (words, rows) = pixels(&cook_background(&bytes, width, height, &format)?)?;
            panel.blit(codec::PANEL[0] + column * 20, codec::PANEL[1] + row * 32, words, &rows)?;
        }
    }
    Ok(panel)
}

/// A page's background (`page_panel`) at a quarter of its width and half its height, in the same palette: each texel the
/// mean of the 4 x 2 it stands for, translucent black (index 0) when half of them or more are, else the mean of the others'
/// levels (opaque black, index 1, is level 1).
fn low_page(panel: &Canvas) -> Vec<u8> {
    let (width, height) = codec::LOW_PAGE_SIZE;
    let stride = usize::from(panel.width) * 2;
    let texel = |x: usize, y: usize| (panel.bytes[y * stride + x / 2] >> ((x & 1) * 4)) & 15;
    let mut indices = Vec::with_capacity(usize::from(width) * usize::from(height));
    for y in 0..usize::from(height) {
        for x in 0..usize::from(width) {
            let block: Vec<u8> = (0..8).map(|k| texel(x * 4 + k % 4, y * 2 + k / 4)).collect();
            let opaque: Vec<u32> = block.iter().filter(|&&i| i != 0).map(|&i| u32::from(i)).collect();
            indices.push(if opaque.len() * 2 <= block.len() { 0 } else { ((opaque.iter().sum::<u32>() + opaque.len() as u32 / 2) / opaque.len() as u32) as u8 });
        }
    }
    let mut out = header(width, height, 4);
    out.extend(pack_nibbles(&indices));
    out.extend_from_slice(&0x8000u16.to_le_bytes());
    out.extend_from_slice(&0x0421u16.to_le_bytes());
    for intensity in 2..16u8 {
        let i = intensity * 17;
        out.extend_from_slice(&color(i, i, i, true).to_le_bytes());
    }
    out
}

/// Cook texture `name` (rgba32/ia8 through `cook`, rgba16 straight) into `canvas` at (x, y).
/// The live minimap has one direct-colour tile beside its lobby strip.
pub fn map_marker(rom: &Rom, boss: bool) -> Result<Vec<u8>, String> {
    let name = if boss { "gMapBossIconTex" } else { "gMapChestIconTex" };
    let (bytes, width, height, format) = texture(rom, name)?;
    if (width, height) != (8, 8) || format != if boss { "ia8" } else { "rgba16" } {
        return Err(format!("unexpected minimap icon {name}"));
    }
    if boss {
        Ok(bytes.into_iter().flat_map(|p| {
            let i = (p >> 4) * 17;
            color(i, i, i, p & 15 >= 8).to_le_bytes()
        }).collect())
    } else {
        Ok(cook_rgba16(&bytes))
    }
}

fn place(rom: &Rom, canvas: &mut Canvas, name: &str, x: u16, y: u16) -> Result<(), String> {
    let (bytes, width, height, format) = texture(rom, name)?;
    let (words, rows) = if format == "rgba16" {
        (width, cook_rgba16(&bytes))
    } else {
        pixels(&cook(&bytes, width, height, &format)?)?
    };
    if rows.len() != usize::from(words) * 2 * usize::from(height) {
        return Err(format!("{name}: unexpected size"));
    }
    canvas.blit(x, y, words, &rows)
}

/// Source texels as 4-bit entries of the quest page's grey ramp (`pause_asset::RAMP_CLUT`): 0 where clear, else the intensity
/// (a nibble, at least 1). `ia8` texels carry intensity above alpha (opaque from 8 of 15, as `cook` takes it), `i8` ones are
/// intensity alone (clear at zero).
fn ramp_indices(bytes: &[u8], ia8: bool) -> Vec<u8> {
    bytes
        .iter()
        .map(|&b| match (ia8, b) {
            (true, b) if b & 15 < 8 => 0,
            (true, b) => (b >> 4).max(1),
            (false, 0) => 0,
            (false, b) => (b >> 4).max(1),
        })
        .collect()
}

/// Entries (one per texel, row-major, `width` to a line) as 4-bit rows, the first texel of a pair in the low nibble.
fn pack_nibbles(indices: &[u8]) -> Vec<u8> {
    indices.chunks(2).map(|pair| pair[0] | pair.get(1).copied().unwrap_or(0) << 4).collect()
}

/// The ramp's sixteen palette entries (opaque black keeps STP, as `color` makes it).
fn ramp_clut() -> Vec<u8> {
    (0..16u8).flat_map(|k| if k == 0 { 0 } else { color(k * 17, k * 17, k * 17, true) }.to_le_bytes()).collect()
}

/// The English do_action_static labels the paused HUD shows (`DO_ACTION_SAVE`, `DO_ACTION_DECIDE`: IA4 48 x 16, 0x180 bytes each,
/// the English block from `DO_ACTION_MAX` (29) labels in).
const DO_ACTION_SAVE_OFFSET: usize = (29 + 14) * 0x180;
const DO_ACTION_DECIDE_OFFSET: usize = (29 + 6) * 0x180;

/// An IA4 texture (3-bit intensity over a 1-bit alpha) as ramp entries: 0 where clear, else the intensity on the 15-step ramp.
fn ia4_ramp_indices(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .flat_map(|&b| [b >> 4, b & 15])
        .map(|nibble| if nibble & 1 == 0 { 0 } else { ((u32::from(nibble >> 1) * 15 + 3) / 7).clamp(1, 15) as u8 })
        .collect()
}

/// Copy `source` (`width` texels to a row) into `target` (`stride` to a row) at (x, y).
fn paste(target: &mut [u8], stride: usize, source: &[u8], width: usize, x: usize, y: usize) {
    for (row, line) in source.chunks_exact(width).enumerate() {
        let at = (y + row) * stride + x;
        target[at..at + width].copy_from_slice(line);
    }
}

/// A furniture tile: `indices` (row-major, `width` to a row) as a 4-bit OPUI in the white ramp (`pause_asset::FURNITURE_CLUT`).
fn furniture_tile(indices: &[u8], width: u16) -> Vec<u8> {
    let mut out = header(width, (indices.len() / usize::from(width)) as u16, 4);
    out.extend(pack_nibbles(indices));
    out.extend(ramp_clut());
    out
}

/// The pause's frame furniture (`pause_asset::FURNITURE_PANEL`, `FURNITURE_PARTS`): the info panel's halves side by side, and the
/// page buttons, the prompts' button symbols and the paused HUD's Save and Decide labels, laid out as `pause_asset::Furniture`.
fn furniture(rom: &Rom) -> Result<[(usize, Vec<u8>); 2], String> {
    let ia8 = |name: &str, size: (u16, u16)| -> Result<Vec<u8>, String> {
        let (bytes, width, height, format) = texture(rom, name)?;
        if (width, height, format.as_str()) != (size.0, size.1, "ia8") {
            return Err(format!("{name} is not {}x{} IA8", size.0, size.1));
        }
        Ok(ramp_indices(&bytes, true))
    };
    let mut panel = vec![0u8; 144 * 24];
    paste(&mut panel, 144, &ia8("gInfoPanelBgLeftTex", (72, 24))?, 72, 0, 0);
    paste(&mut panel, 144, &ia8("gInfoPanelBgRightTex", (72, 24))?, 72, 72, 0);
    let (width, height) = (72usize, 80usize);
    let mut parts = vec![0u8; width * height];
    let do_action = rom.file_by_name("do_action_static").map_err(|e| e.to_string())?;
    let label = |offset: usize| -> Result<Vec<u8>, String> {
        Ok(ia4_ramp_indices(do_action.get(offset..offset + 48 * 16 / 2).ok_or("short do_action_static")?))
    };
    // The direct scheme's item prompts, stacked: each 16 px ink tile is a row of the 16 x 48 cell.
    let direct: Vec<u8> = DIRECT_SYMBOLS.iter().flat_map(|&mask| prompts(16, 16, 16, 0, &[mask])).collect();
    let pieces: [(codec::Furniture, Vec<u8>); 7] = [
        // The page buttons and the prompts' symbols are the SDK's ink tiles of the buttons the port binds (the pause tints them as
        // it tinted the N64's): 24 px in the 24 x 32 cells, 16 px in the symbol cells, the three item buttons left to right.
        (codec::Furniture::LeftButton, prompts(24, 32, 24, 4, &[bind::Z])),
        (codec::Furniture::RightButton, prompts(24, 32, 24, 4, &[bind::R])),
        (codec::Furniture::ASymbol, prompts(24, 16, 16, 0, &[bind::A])),
        (codec::Furniture::CSymbols, prompts(48, 16, 16, 0, &[bind::C_LEFT, bind::C_DOWN, bind::C_RIGHT])),
        (codec::Furniture::Save, label(DO_ACTION_SAVE_OFFSET)?),
        (codec::Furniture::Decide, label(DO_ACTION_DECIDE_OFFSET)?),
        (codec::Furniture::DirectSymbols, direct),
    ];
    for (piece, indices) in &pieces {
        let (u, v, w, h) = piece.rect();
        if indices.len() != usize::from(w) * usize::from(h) {
            return Err(format!("{piece:?} size"));
        }
        paste(&mut parts, width, indices, usize::from(w), usize::from(u), usize::from(v));
    }
    Ok([
        (codec::FURNITURE_PANEL, furniture_tile(&panel, 144)),
        (codec::FURNITURE_PARTS, furniture_tile(&parts, width as u16)),
    ])
}

use crate::pad_icons::bind;

/// The pause's "to Equip" prompts under the direct scheme, in the C items' order.
const DIRECT_SYMBOLS: [u16; 3] = [bind::physical(bind::C_LEFT, true), bind::physical(bind::C_DOWN, true), bind::physical(bind::C_RIGHT, true)];

/// A `width` x `height` cell of ink prompts `n` px square, side by side and centred across, `top` rows down.
fn prompts(width: usize, height: usize, n: usize, top: usize, masks: &[u16]) -> Vec<u8> {
    let mut cell = vec![0u8; width * height];
    let left = (width - n * masks.len()) / 2;
    for (k, &mask) in masks.iter().enumerate() {
        crate::pad_icons::paste(&mut cell, width, mask, n, crate::pad_icons::buttons::Style::Ink, left + k * n, top);
    }
    cell
}

/// The info panel's item names (`pause_asset::ITEM_NAME_ITEMS`, a tile each): item_name_static's English block starts 123 names
/// in (z_kaleido_scope.c KaleidoScope_UpdateNamePanel), 0x400 bytes a name.
fn item_names(rom: &Rom) -> Result<Vec<(usize, Vec<u8>)>, String> {
    let names = rom.file_by_name("item_name_static").map_err(|e| e.to_string())?;
    let mut tiles = Vec::new();
    for (k, item) in codec::ITEM_NAME_ITEMS.iter().enumerate() {
        let at = (123 + usize::from(*item)) * 0x400;
        let indices = ia4_ramp_indices(names.get(at..at + 0x400).ok_or("short item_name_static")?);
        tiles.push((codec::ITEM_NAMES_FIRST + k, furniture_tile(&indices, 128)));
    }
    Ok(tiles)
}

/// A 4-bit ramp tile of `width` x `height` texels (`indices` row-major) at (x, y) of `canvas`.
fn place_ramp(canvas: &mut Canvas, indices: &[u8], width: u16, x: u16, y: u16) -> Result<(), String> {
    let height = indices.len() / usize::from(width);
    if indices.len() % usize::from(width) != 0 || width % 4 != 0 || height > usize::from(u16::MAX) {
        return Err("ramp tile size".to_owned());
    }
    canvas.blit(x, y, width / 4, &pack_nibbles(indices))
}

/// A floor map chunk: the two 4-bit halves (first texel in the low nibble), each starting on a sector as the runtime sink takes
/// them (`pause_asset::floor_rect`: one half a sector). Packed back to back, the second half's sector held 2,032 of its 2,040 bytes and
/// the read was refused.
fn floor_chunk(halves: &[u8]) -> Vec<u8> {
    let swap = |half: &[u8]| half.iter().map(|b| b.rotate_left(4)).collect::<Vec<u8>>();
    let mut out = swap(&halves[..codec::FLOOR_HALF_BYTES]);
    out.resize(2048, 0);
    out.extend(swap(&halves[codec::FLOOR_HALF_BYTES..2 * codec::FLOOR_HALF_BYTES]));
    out
}

/// The side pages (`pause_asset::SIDE_*`): the equipment page as the art pack lays it out, the quest status page, the Deku Tree's map
/// page and its five floor maps. Written as `side_<id>.bin` (the Makefile packs each under its id).
fn side_pages(rom: &Rom, directory: &Path) -> Result<(), String> {
    let write = |id: u32, bytes: &[u8]| {
        std::fs::write(directory.join(format!("side_{id}.bin")), bytes).map_err(|e| e.to_string())
    };
    // The equipment page: its tiles and icons 32..41 (the twelve equipment icons but the two swords on the art pack's first row).
    let mut extra = Canvas::new(codec::EXTRA, codec::EXTRA[3]);
    for (i, name) in ["SwordBiggoron", "ShieldDeku", "ShieldHylian", "ShieldMirror", "TunicKokiri", "TunicGoron", "TunicZora",
        "BootsKokiri", "BootsIron", "BootsHover"].iter().enumerate()
    {
        let (x, y) = codec::location(32 + i).ok_or("equipment icon location")?;
        place(rom, &mut extra, &format!("gItemIcon{name}Tex"), x, y)?;
    }
    write(codec::SIDE_EQUIPMENT_ID, &side_chunk(&page_panel(rom, "Equipment")?, &extra))?;
    // The quest status page (z_kaleido_collect.c KaleidoScope_DrawQuestStatus): the quest icons in gItemIcons order and the song note.
    let mut extra = Canvas::new(codec::EXTRA, codec::QUEST_EXTRA_LINES);
    for (k, name) in ["MedallionForest", "MedallionFire", "MedallionWater", "MedallionSpirit", "MedallionShadow", "MedallionLight",
        "KokiriEmerald", "GoronRuby", "ZoraSapphire", "StoneOfAgony", "GerudosCard", "GoldSkulltula"].iter().enumerate()
    {
        let (x, y) = codec::quest_icon_location(k);
        place(rom, &mut extra, &format!("gQuestIcon{name}Tex"), x, y)?;
    }
    // The 4-bit grey tiles (`pause_asset::RAMP_CLUT`): the song note, the three heart pieces and the token digits (the counter strip
    // of the HUD, parameter_static at `COUNTER_DIGIT0_OFFSET`), with the ramp.
    let (bytes, width, height, format) = texture(rom, "gSongNoteTex")?;
    if (width, height, format.as_str()) != (16, 24, "ia8") {
        return Err("gSongNoteTex is not 16 x 24 IA8".to_owned());
    }
    place_ramp(&mut extra, &ramp_indices(&bytes, true), width, codec::NOTE_LOCATION.0, codec::NOTE_LOCATION.1)?;
    for n in 0..codec::HEART_PIECES {
        let (bytes, width, height, format) = texture(rom, &format!("gHeartPieceIcon{}Tex", n + 1))?;
        if (width, height, format.as_str()) != (48, 48, "ia8") {
            return Err("a heart piece is not 48 x 48 IA8".to_owned());
        }
        let (x, y) = codec::heart_piece_location(n);
        place_ramp(&mut extra, &ramp_indices(&bytes, true), width, x, y)?;
    }
    let counters = rom.file_by_name("parameter_static").map_err(|e| format!("parameter_static: {e}"))?;
    let mut strip = vec![0u8; 128 * 16];
    for digit in 0..10usize {
        let glyph = counters
            .get(crate::hud::COUNTER_DIGIT0_OFFSET + digit * 8 * 16..crate::hud::COUNTER_DIGIT0_OFFSET + (digit + 1) * 8 * 16)
            .ok_or("short counter digits")?;
        for (i, indices) in ramp_indices(glyph, false).into_iter().enumerate() {
            strip[(i / 8) * 128 + digit * 8 + i % 8] = indices;
        }
    }
    place_ramp(&mut extra, &strip, 128, codec::DIGITS_LOCATION.0, codec::DIGITS_LOCATION.1)?;
    extra.blit(codec::RAMP_CLUT.0, codec::RAMP_CLUT.1, 16, &ramp_clut())?;
    write(codec::SIDE_QUEST_ID, &side_chunk(&page_panel(rom, "QuestStatus")?, &extra))?;
    // The save prompt (z_kaleido_scope.c SAVE_TEXS, sVtxPagePromptQuadsX): its messages, choices and cursor, and the panel's "to Decide".
    let mut extra = Canvas::new(codec::EXTRA, codec::SAVE_EXTRA_LINES);
    for (name, at, width) in [
        ("gPauseSavePromptENGTex", codec::save_message_location(0), 152),
        ("gPauseSaveConfirmationENGTex", codec::save_message_location(1), 152),
        ("gPauseYesENGTex", codec::save_choice_location(0), 48),
        ("gPauseNoENGTex", codec::save_choice_location(1), 48),
        ("gPauseToDecideENGTex", codec::TO_DECIDE_LOCATION, codec::TO_DECIDE_WIDTH),
    ] {
        let (bytes, w, h, format) = texture(rom, name)?;
        if (w, h, format.as_str()) != (width, 16, "ia8") {
            return Err(format!("{name} is not {width} x 16 IA8"));
        }
        place_ramp(&mut extra, &ramp_indices(&bytes, true), width, at.0, at.1)?;
    }
    let (bytes, w, h, format) = texture(rom, "gPausePromptCursorTex")?;
    if (w, h, format.as_str()) != (48, 48, "i4") {
        return Err("gPausePromptCursorTex is not 48 x 48 I4".to_owned());
    }
    let cursor: Vec<u8> = bytes.iter().flat_map(|b| [b >> 4, b & 15]).collect();
    place_ramp(&mut extra, &cursor, w, codec::SAVE_CURSOR_LOCATION.0, codec::SAVE_CURSOR_LOCATION.1)?;
    extra.blit(codec::SAVE_CLUT.0, codec::SAVE_CLUT.1, 16, &ramp_clut())?;
    // KALEIDO_PROMPT_CURSOR_R, G, B (100, 100, 255) at each intensity, every entry blended.
    let blue: Vec<u8> = (0..16u16)
        .flat_map(|k| if k == 0 { 0 } else { 0x8000 | color((k * 100 / 15) as u8, (k * 100 / 15) as u8, (k * 17) as u8, true) }.to_le_bytes())
        .collect();
    extra.blit(codec::SAVE_CURSOR_CLUT.0, codec::SAVE_CURSOR_CLUT.1, 16, &blue)?;
    write(codec::SIDE_SAVE_ID, &side_chunk(&page_panel(rom, "Save")?, &extra))?;
    // The Deku Tree's map page (z_kaleido_map.c KaleidoScope_DrawDungeonMap): title, dungeon items, Link's head, the boss skull and
    // the buttons of its floors (z_map_data.c sFloorID[0]: 3F, 2F, 1F, B1, B2) and the blank one.
    let mut extra = Canvas::new(codec::EXTRA, codec::MAP_EXTRA_LINES);
    let (x, y) = codec::DUNGEON_TITLE_LOCATION;
    place(rom, &mut extra, "gPauseDekuTitleENGTex", x, y)?;
    for (i, name) in ["DungeonBossKey", "DungeonCompass", "DungeonMap"].iter().enumerate() {
        let (x, y) = codec::dungeon_item_location(i);
        place(rom, &mut extra, &format!("gQuestIcon{name}Tex"), x, y)?;
    }
    place(rom, &mut extra, "gDungeonMapLinkHeadTex", codec::LINK_HEAD_LOCATION.0, codec::LINK_HEAD_LOCATION.1)?;
    place(rom, &mut extra, "gDungeonMapSkullTex", codec::SKULL_LOCATION.0, codec::SKULL_LOCATION.1)?;
    // The compass's marks (z_lmap_mark.c sMapMarkInfoTable).
    place(rom, &mut extra, "gMapChestIconTex", codec::MAP_CHEST_LOCATION.0, codec::MAP_CHEST_LOCATION.1)?;
    place(rom, &mut extra, "gMapBossIconTex", codec::MAP_BOSS_LOCATION.0, codec::MAP_BOSS_LOCATION.1)?;
    for (k, floor) in ["3F", "2F", "1F", "B1", "B2", "BlankFloor"].iter().enumerate() {
        let (x, y) = codec::floor_button_location(k);
        place(rom, &mut extra, &format!("gDungeonMap{floor}ButtonTex"), x, y)?;
    }
    write(codec::SIDE_DEKU_MAP_ID, &side_chunk(&page_panel(rom, "Map")?, &extra))?;
    // The floor maps: KaleidoScope_LoadDungeonMap reads textures R_MAP_TEX_INDEX and R_MAP_TEX_INDEX + 1 of map_48x85_static,
    // R_MAP_TEX_INDEX = sDgnTexIndexBase[0] (0) + sFloorTexIndexOffset[0][slot] (0, 2, 4, 6, 8 for slots 3..7). Colour-index 4-bit
    // (the palette is made at run time), first texel in the high nibble on the N64 and the low one on the PS1.
    let maps = rom.file_by_name("map_48x85_static").map_err(|e| format!("map_48x85_static: {e}"))?;
    for floor in 0..codec::DEKU_FLOORS {
        let first = floor * 2 * codec::FLOOR_HALF_BYTES;
        let halves = maps.get(first..first + 2 * codec::FLOOR_HALF_BYTES).ok_or("short map_48x85_static")?;
        write(codec::DEKU_FLOOR_MAP_FIRST_ID + floor as u32, &floor_chunk(halves))?;
    }
    Ok(())
}

/// The sixteen clouds of the world map (z_kaleido_map.c cloudTexs, WORLD_MAP_QUAD_CLOUDS_*) and their quads' top left
/// (sVtxPageMapWorldQuadsX/Y, page units).
const CLOUDS: [(&str, i16, i16); 16] = [
    ("SacredForestMeadow", 47, 15), ("HyruleField", -49, 40), ("LonLonRanch", -17, 11), ("Market", -15, 45),
    ("HyruleCastle", -9, 52), ("KakarikoVillage", 24, 37), ("Graveyard", 43, 36), ("DeathMountainTrail", 14, 57),
    ("GoronCity", 9, 54), ("ZorasRiver", 38, 33), ("ZorasDomain", 82, 31), ("ZorasFountain", 71, 45),
    ("GerudoValley", -76, 32), ("GerudosFortress", -87, 42), ("DesertColossus", -108, 49), ("LakeHylia", -54, -10),
];
/// z_kaleido_map.c areaBoxTexs of `pause_asset::WORLD_MAP_AREAS`.
const AREA_BOX_TEXTURES: [&str; 3] = ["gWorldMapAreaBox2Tex", "gWorldMapAreaBox7Tex", "gWorldMapAreaBox8Tex"];

/// The 4-bit texels of an N64 4-bit texture, first texel in the high nibble.
fn nibbles(bytes: &[u8]) -> impl Iterator<Item = u8> + '_ {
    bytes.iter().flat_map(|b| [b >> 4, b & 15])
}

/// gWorldMapImageTex in RGB with every cloud over it: each cloud is grey 235 at its texels' intensity as alpha (the cloud
/// draw's G_CC PRIMITIVE colour, TEXEL0 * PRIMITIVE alpha). No area the port reaches clears a cloud (worldMapAreaData).
fn world_image(rom: &Rom) -> Result<Vec<[u8; 3]>, String> {
    let (indices, width, height, format) = texture(rom, "gWorldMapImageTex")?;
    let (tlut, ..) = texture(rom, "gWorldMapImageTLUT")?;
    if (width, height, format.as_str()) != (codec::WORLD_IMAGE_SIZE.0, codec::WORLD_IMAGE_SIZE.1, "ci8") || tlut.len() != 512 {
        return Err("gWorldMapImageTex is not 216 x 128 CI8 with a 256-entry TLUT".to_owned());
    }
    let rgb = |i: u8| {
        let v = u16::from_be_bytes([tlut[usize::from(i) * 2], tlut[usize::from(i) * 2 + 1]]);
        let e = |shift: u16| (((v >> shift) & 31) * 255 / 31) as u8;
        [e(11), e(6), e(1)]
    };
    let mut image: Vec<[f32; 3]> = indices.iter().map(|&i| rgb(i).map(f32::from)).collect();
    for (name, qx, qy) in CLOUDS {
        let (bytes, w, h, format) = texture(rom, &format!("gWorldMapCloud{name}Tex"))?;
        if format != "i4" {
            return Err(format!("cloud {name} is not I4"));
        }
        let (left, top) = (i32::from(qx) + 108, 58 - i32::from(qy));
        for (k, i) in nibbles(&bytes).enumerate() {
            let (x, y) = (left + (k % usize::from(w)) as i32, top + (k / usize::from(w)) as i32);
            if k >= usize::from(w) * usize::from(h) || !(0..i32::from(width)).contains(&x) || !(0..i32::from(height)).contains(&y) {
                continue;
            }
            let a = f32::from(i) / 15.0;
            for c in &mut image[y as usize * usize::from(width) + x as usize] {
                *c = *c * (1.0 - a) + 235.0 * a;
            }
        }
    }
    Ok(image.into_iter().map(|p| p.map(|c| c.round().clamp(0.0, 255.0) as u8)).collect())
}

/// The world map image as `pause_asset::WORLD_BLOCK` blocks of 16 colours each: the 4-bit rows of the whole image and the
/// blocks' palettes, row-major.
fn world_blocks(image: &[[u8; 3]]) -> (Vec<u8>, Vec<Vec<u8>>) {
    let (width, (bw, bh), (cols, rows)) = (usize::from(codec::WORLD_IMAGE_SIZE.0), codec::WORLD_BLOCK, codec::WORLD_BLOCKS);
    let (bw, bh) = (usize::from(bw), usize::from(bh));
    let mut indices = vec![0u8; image.len()];
    let mut cluts = Vec::new();
    for k in 0..usize::from(cols * rows) {
        let (x0, y0) = ((k % usize::from(cols)) * bw, (k / usize::from(cols)) * bh);
        let block: Vec<[u8; 4]> = (0..bw * bh).map(|i| {
            let [r, g, b] = image[(y0 + i / bw) * width + x0 + i % bw];
            [r, g, b, 255]
        }).collect();
        let (palette, block_indices) = crate::title::median_cut_quantize(&block, 16);
        for (i, index) in block_indices.into_iter().enumerate() {
            indices[(y0 + i / bw) * width + x0 + i % bw] = index;
        }
        cluts.push(palette.iter().flat_map(|c| color(c[0], c[1], c[2], true).to_le_bytes()).collect());
    }
    (pack_nibbles(&indices), cluts)
}

/// An IA4 texture as entries of the grey ramp: clear where its alpha bit is clear, else its 3-bit intensity spread over 1..15.
fn ia4_ramp(bytes: &[u8]) -> Vec<u8> {
    nibbles(bytes).map(|n| if n & 1 == 0 { 0 } else { (u16::from(n >> 1) * 15 / 7).max(1) as u8 }).collect()
}

/// The world map pages (`pause_asset::WORLD_MAP_FIRST_ID`), one per area of `WORLD_MAP_AREAS`: the map page's background with the
/// area's box, name, CURRENT POSITION and the point in the part the image covers, and the image with its palettes.
fn world_map_pages(rom: &Rom, directory: &Path) -> Result<(), String> {
    let image = world_image(rom)?;
    let (rows, cluts) = world_blocks(&image);
    let mut extra = Canvas::new(codec::EXTRA, codec::WORLD_EXTRA_LINES);
    extra.blit(codec::EXTRA[0], codec::EXTRA[1], codec::WORLD_IMAGE_SIZE.0 / 4, &rows)?;
    for (k, clut) in cluts.iter().enumerate() {
        let (x, y) = codec::world_block_clut(k);
        extra.blit(x, y, 16, clut)?;
    }
    extra.blit(codec::WORLD_RAMP_CLUT.0, codec::WORLD_RAMP_CLUT.1, 16, &ramp_clut())?;
    // CURRENT POSITION: clear, black blended at half (STP set), black (near black, STP clear: drawn over in a blended draw).
    let shadow: Vec<u8> = [0u16, 0x8000, 0x0421].iter().chain([0u16; 13].iter()).flat_map(|c| c.to_le_bytes()).collect();
    extra.blit(codec::WORLD_SHADOW_CLUT.0, codec::WORLD_SHADOW_CLUT.1, 16, &shadow)?;
    let (title, ..) = texture(rom, "gPauseCurrentPositionENGTex")?;
    let title: Vec<u8> = nibbles(&title).map(|i| match i { 0..=4 => 0, 5..=11 => 1, _ => 2 }).collect();
    let (dot, ..) = texture(rom, "gWorldMapDotTex")?;
    let names = rom.file_by_name("map_name_static").map_err(|e| format!("map_name_static: {e}"))?;
    for (k, area) in codec::WORLD_MAP_AREAS.iter().enumerate() {
        let mut panel = page_panel(rom, "Map")?;
        let (bytes, w, h, format) = texture(rom, AREA_BOX_TEXTURES[k])?;
        let (_, _, bw, bh) = codec::AREA_BOXES[k];
        if format != "ia4" || (w, h) != (u16::from(bw), u16::from(bh)) {
            return Err(format!("{} is not the {bw} x {bh} IA4 box", AREA_BOX_TEXTURES[k]));
        }
        place_ramp(&mut panel, &ia4_ramp(&bytes), w, codec::AREA_BOX_LOCATION.0, codec::AREA_BOX_LOCATION.1)?;
        // map_name_static: 24 128 x 16 point names (two languages), then the 80 x 32 IA8 area names, English from area 22.
        let at = 24 * 0x400 + (usize::from(*area) + 22) * 0xA00;
        let name = names.get(at..at + 0xA00).ok_or("short map_name_static")?;
        place_ramp(&mut panel, &ramp_indices(name, true), 80, codec::AREA_NAME_LOCATION.0, codec::AREA_NAME_LOCATION.1)?;
        place_ramp(&mut panel, &title, 64, codec::CURRENT_POSITION_LOCATION.0, codec::CURRENT_POSITION_LOCATION.1)?;
        place_ramp(&mut panel, &ramp_indices(&dot, true), 8, codec::WORLD_DOT_LOCATION.0, codec::WORLD_DOT_LOCATION.1)?;
        let bytes = side_chunk(&panel, &extra);
        std::fs::write(directory.join(format!("side_{}.bin", codec::WORLD_MAP_FIRST_ID + k as u32)), bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_chunk_puts_every_line_where_the_runtime_sink_uploads_it() {
        let mut panel = Canvas::new(codec::PANEL, codec::PANEL[3]);
        let mut extra = Canvas::new(codec::EXTRA, codec::QUEST_EXTRA_LINES);
        // Mark each line with its own number in both canvases.
        for line in 0..codec::PANEL[3] {
            let row = vec![line as u8; usize::from(codec::PANEL[2]) * 2];
            panel.blit(codec::PANEL[0], codec::PANEL[1] + line, codec::PANEL[2], &row).unwrap();
        }
        for line in 0..codec::QUEST_EXTRA_LINES {
            let row = vec![0x80 | line as u8; usize::from(codec::EXTRA[2]) * 2];
            extra.blit(codec::EXTRA[0], codec::EXTRA[1] + line, codec::EXTRA[2], &row).unwrap();
        }
        let chunk = side_chunk(&panel, &extra);
        assert_eq!(chunk.len(), 10 * 2048 + usize::from(codec::QUEST_EXTRA_LINES) * 128);
        // Replay the runtime: sector by sector, the rectangle `side_rect` names gets the sector's first `side_bytes`.
        let mut seen = 0usize;
        for (sector, bytes) in chunk.chunks(2048).enumerate() {
            let rect = codec::side_rect(sector as u32, bytes.len()).unwrap();
            let used = usize::from(rect[2]) * 2 * usize::from(rect[3]);
            assert!(used <= codec::side_bytes(sector as u32) && used <= bytes.len());
            for (i, line) in bytes[..used].chunks_exact(usize::from(rect[2]) * 2).enumerate() {
                let expect = if (sector as u32) < codec::PANEL_SECTORS {
                    (rect[1] - codec::PANEL[1]) as u8 + i as u8
                } else {
                    0x80 | ((rect[1] - codec::EXTRA[1]) as u8 + i as u8)
                };
                assert!(line.iter().all(|b| *b == expect), "sector {sector} line {i}");
                seen += 1;
            }
        }
        assert_eq!(seen, usize::from(codec::PANEL[3] + codec::QUEST_EXTRA_LINES));
        assert!(panel.blit(codec::PANEL[0] + 50, codec::PANEL[1], 20, &[0; 40]).is_err());
    }

    #[test]
    fn a_floor_chunk_gives_each_half_a_whole_sector_of_its_own() {
        let halves: Vec<u8> = (0..2 * codec::FLOOR_HALF_BYTES).map(|i| if i < codec::FLOOR_HALF_BYTES { 0x12 } else { 0x34 }).collect();
        let chunk = floor_chunk(&halves);
        // Replay the runtime sink: each sector needs the half's bytes in full.
        for (sector, bytes) in chunk.chunks(2048).enumerate() {
            let rect = codec::floor_rect(sector as u32).unwrap();
            let used = usize::from(rect[2]) * 2 * usize::from(rect[3]);
            assert!(used <= bytes.len(), "sector {sector}: {} of {used} bytes", bytes.len());
            let expect = if sector == 0 { 0x21 } else { 0x43 };
            assert!(bytes[..used].iter().all(|b| *b == expect), "sector {sector}");
        }
        assert_eq!(chunk.len(), 2048 + codec::FLOOR_HALF_BYTES);
    }

    #[test]
    fn ramp_tiles_keep_clear_texels_clear_and_pack_low_nibble_first() {
        // IA8: intensity above alpha; clear below alpha 8.
        assert_eq!(ramp_indices(&[0xF0, 0xF8, 0x08, 0x1F, 0x88], true), vec![0, 15, 1, 1, 8]);
        // I8: zero is clear.
        assert_eq!(ramp_indices(&[0x00, 0x01, 0xFF, 0x80], false), vec![0, 1, 15, 8]);
        assert_eq!(pack_nibbles(&[1, 2, 3, 4]), vec![0x21, 0x43]);
        let clut = ramp_clut();
        assert_eq!(clut.len(), 32);
        assert_eq!(u16::from_le_bytes([clut[0], clut[1]]), 0);
        assert_eq!(u16::from_le_bytes([clut[30], clut[31]]), 0x7FFF);
        assert!((1..16).all(|k| u16::from_le_bytes([clut[k * 2], clut[k * 2 + 1]]) != 0));
        let mut canvas = Canvas::new(codec::EXTRA, codec::QUEST_EXTRA_LINES);
        let (x, y) = codec::heart_piece_location(2);
        place_ramp(&mut canvas, &vec![15; 48 * 48], 48, x, y).unwrap();
        assert!(place_ramp(&mut canvas, &vec![1; 48 * 48], 48, x, y + 120).is_err());
        assert!(place_ramp(&mut canvas, &[1; 6], 6, x, y).is_err());
    }

    #[test]
    fn rgba16_keeps_transparency_and_opaque_black() {
        // Opaque white, transparent, opaque black, opaque pure red.
        let source = [0xFF, 0xFF, 0x00, 0x00, 0x00, 0x01, 0xF8, 0x01];
        let out = cook_rgba16(&source);
        let value = |i: usize| u16::from_le_bytes([out[i * 2], out[i * 2 + 1]]);
        assert_eq!(value(0), 0x7FFF);
        assert_eq!(value(1), 0);
        assert_eq!(value(2), 0x8000);
        assert_eq!(value(3), 31);
    }

    #[test]
    fn the_real_side_pages_cook_when_the_rom_is_present() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (rom, csv) = (root.join("rom/baserom.z64"), root.join("third_party/oot/baseroms/ntsc-1.2/segments.csv"));
        let Ok(rom) = Rom::load(&rom, &csv) else { return };
        let directory = std::env::temp_dir().join(format!("oot-side-pages-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        side_pages(&rom, &directory).unwrap();
        let size = |id: u32| std::fs::metadata(directory.join(format!("side_{id}.bin"))).unwrap().len() as usize;
        assert_eq!(size(codec::SIDE_EQUIPMENT_ID), 10 * 2048 + 160 * 128);
        assert_eq!(size(codec::SIDE_QUEST_ID), 10 * 2048 + usize::from(codec::QUEST_EXTRA_LINES) * 128);
        // The quest chunk's last lines hold the token digits (a drawn glyph in every one) and the ramp.
        let quest = std::fs::read(directory.join(format!("side_{}.bin", codec::SIDE_QUEST_ID))).unwrap();
        let line = |y: u16| &quest[10 * 2048 + usize::from(y - codec::EXTRA[1]) * 128..][..128];
        let digit_rows: Vec<u8> = (0..16).flat_map(|row| line(codec::DIGITS_LOCATION.1 + row)[..64].to_vec()).collect();
        assert!(digit_rows.iter().any(|b| *b != 0));
        for digit in 0..10 {
            assert!((0..16).any(|row| line(codec::DIGITS_LOCATION.1 + row)[digit * 4..digit * 4 + 4] != [0; 4]), "digit {digit}");
        }
        assert_eq!(&line(codec::RAMP_CLUT.1)[(codec::RAMP_CLUT.0 - codec::EXTRA[0]) as usize * 2..][..32], &ramp_clut()[..]);
        for n in 0..codec::HEART_PIECES {
            let (x, y) = codec::heart_piece_location(n);
            let at = (x - codec::EXTRA[0]) as usize * 2;
            assert!((0..48).any(|row| line(y + row)[at..at + 24].iter().any(|b| *b != 0)), "heart piece {n}");
        }
        assert_eq!(size(codec::SIDE_DEKU_MAP_ID), 10 * 2048 + usize::from(codec::MAP_EXTRA_LINES) * 128);
        for floor in 0..5 {
            let bytes = std::fs::read(directory.join(format!("side_{}.bin", codec::DEKU_FLOOR_MAP_FIRST_ID + floor))).unwrap();
            assert_eq!(bytes.len(), 2048 + codec::FLOOR_HALF_BYTES);
            // Every floor of the tree has rooms on it (non-zero palette indices).
            assert!(bytes.iter().any(|b| *b != 0), "floor {floor}");
        }
        // The equipment chunk's panel is the art pack's tiles 0..14, line for line.
        let chunk = std::fs::read(directory.join(format!("side_{}.bin", codec::SIDE_EQUIPMENT_ID))).unwrap();
        let tiles = std::env::temp_dir().join(format!("oot-side-tiles-{}", std::process::id()));
        extract(&rom, &tiles).unwrap();
        for index in 0..15usize {
            let blob = std::fs::read(tiles.join(format!("chunk_{}.opui", codec::FIRST_ID + index as u32))).unwrap();
            let (words, rows) = pixels(&blob).unwrap();
            let (x, y) = codec::location(index).unwrap();
            for line in 0..32usize {
                let panel_line = usize::from(y - codec::PANEL[1]) + line;
                let sector = panel_line / 16;
                let at = sector * 2048 + (panel_line % 16) * 120 + usize::from(x - codec::PANEL[0]) * 2;
                assert_eq!(&chunk[at..at + usize::from(words) * 2], &rows[line * 80 / 2..(line + 1) * 80 / 2], "tile {index}");
            }
        }
        for tile in [codec::LABEL_TO_MAP, codec::LABEL_TO_QUEST] {
            let blob = std::fs::read(tiles.join(format!("label_{tile}.opui"))).unwrap();
            let parsed = codec::Texture::parse(&blob).unwrap();
            assert_eq!(Some((parsed.width, parsed.height, parsed.depth)), codec::expected(tile));
        }
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&tiles);
    }

    #[test]
    fn page_background_keeps_its_levels_and_blends_only_the_translucent_black() {
        // Intensity 0..15 opaque, then translucent black (alpha 11) and a translucent grey (kept opaque).
        let mut source: Vec<u8> = (0..16u8).map(|i| (i << 4) | 15).collect();
        source.extend([0x0B, 0x5B, 0x0F, 0xFF]);
        let blob = cook_background(&source, 20, 1, "ia8").unwrap();
        let tile = codec::Texture::parse(&blob).unwrap();
        assert_eq!(tile.depth, 4);
        let entry = |pixel: usize| {
            let index = if pixel & 1 == 0 { tile.pixels[pixel / 2] & 15 } else { tile.pixels[pixel / 2] >> 4 };
            u16::from_le_bytes([tile.palette[index as usize * 2], tile.palette[index as usize * 2 + 1]])
        };
        assert_eq!(entry(16), 0x8000);
        for pixel in (0..16).chain([17]) {
            let value = entry(pixel);
            assert_ne!(value, 0);
            assert_eq!(value & 0x8000, 0, "opaque texel {pixel} must keep STP clear");
        }
        for intensity in 2..16usize {
            let i = intensity as u8 * 17;
            assert_eq!(entry(intensity), color(i, i, i, true));
        }
        assert_eq!(entry(0), entry(1));
    }

    #[test]
    fn ia8_index_remap_preserves_every_native_displayed_color() {
        let source: Vec<u8> = (0..=255u8).collect();
        let blob = cook(&source, 16, 16, "ia8").unwrap();
        let tile = codec::Texture::parse(&blob).unwrap();
        for (pixel, index) in source.iter().zip(tile.pixels) {
            assert!(*index <= 16);
            let value = u16::from_le_bytes([
                tile.palette[*index as usize * 2],
                tile.palette[*index as usize * 2 + 1],
            ]);
            let intensity = (pixel >> 4) * 17;
            assert_eq!(
                value,
                color(intensity, intensity, intensity, pixel & 15 >= 8)
            );
        }
    }
}

/// Original game-over pages/prompts plus unmodified IA8 message/mask pixels.
/// Raw message alpha is retained for the runtime's native two-texture combine.
pub fn extract_game_over(rom:&Rom,path:&Path)->Result<usize,String>{
    let mut blobs=Vec::new();
    for column in 0..3 {for row in 0..5 {
        let name=if column==1&&row==0 {"gPauseGameOver10Tex".to_owned()}
            else {format!("gPauseSave{column}{row}Tex")};
        let (b,w,h,f)=texture(rom,&name)?;blobs.push(cook_background(&b,w,h,&f)?);
    }}
    for name in ["gPauseSavePromptENGTex","gPauseSaveConfirmationENGTex","gContinuePlayingENGTex","gPauseYesENGTex","gPauseNoENGTex"] {
        let (b,w,h,f)=texture(rom,name)?;blobs.push(cook(&b,w,h,&f)?);
    }
    let (cursor,w,h,f)=texture(rom,"gPausePromptCursorTex")?;
    if (w,h,f.as_str())!=(48,48,"i4"){return Err("native prompt cursor dimensions".to_owned());}
    let mut cooked=header(w,h,4);
    cooked.extend(cursor.iter().map(|b|(b>>4)|(b<<4)));
    for i in 0..16u8 {cooked.extend_from_slice(&color(i*17,i*17,i*17,i!=0).to_le_bytes());}
    blobs.push(cooked);
    for name in ["gGameOverP1Tex","gGameOverP2Tex","gGameOverP3Tex","gGameOverMaskTex"] {
        let (b,w,h,f)=texture(rom,name)?;
        if (w,h,f.as_str())!=(64,32,"ia8"){return Err("native GameOver dimensions".to_owned());}
        blobs.push(b);
    }
    let count=blobs.len();let mut out=b"OGOV".to_vec();out.extend_from_slice(&1u32.to_le_bytes());out.extend_from_slice(&(count as u32).to_le_bytes());
    let mut offset=12+count*8;
    for b in &blobs {out.extend_from_slice(&(offset as u32).to_le_bytes());out.extend_from_slice(&(b.len() as u32).to_le_bytes());offset+=b.len();}
    for b in blobs {out.extend_from_slice(&b);}
    std::fs::write(path,&out).map_err(|e|e.to_string())?;Ok(out.len())
}

#[cfg(test)]
mod pad_icon_tests {
    use super::*;
    use crate::pad_icons::{self, buttons::Style};

    /// A prompt cell is the module's ink tiles of its bindings, centred across, clear elsewhere.
    #[test]
    fn a_prompt_cell_holds_the_modules_tiles() {
        for (width, height, n, top, masks) in [(24, 32, 24, 4, &[bind::Z][..]), (24, 32, 24, 4, &[bind::R]), (24, 16, 16, 0, &[bind::A]),
            (48, 16, 16, 0, &[bind::C_LEFT, bind::C_DOWN, bind::C_RIGHT])] {
            let cell = prompts(width, height, n, top, masks);
            let left = (width - n * masks.len()) / 2;
            let mut seen = 0;
            for y in 0..height {
                for x in 0..width {
                    let inside = (top..top + n).contains(&y) && (left..left + n * masks.len()).contains(&x);
                    let want = if inside { pad_icons::tile(masks[(x - left) / n], n, Style::Ink)[(y - top) * n + (x - left) % n] } else { 0 };
                    assert_eq!(cell[y * width + x], want);
                    seen += usize::from(want != 0);
                }
            }
            assert!(seen > 0);
        }
    }

    /// The direct scheme's cell is D-pad Left, Down and Right, the buttons the scheme reads for the three items.
    #[test]
    fn the_direct_cell_holds_the_dpad_tiles_of_the_three_items() {
        assert_eq!(DIRECT_SYMBOLS, [bind::STICK_LEFT, bind::STICK_DOWN, bind::STICK_RIGHT]);
        for (k, item) in [bind::C_LEFT, bind::C_DOWN, bind::C_RIGHT].into_iter().enumerate() {
            assert_eq!(bind::logical(DIRECT_SYMBOLS[k], true), item);
            assert_eq!(prompts(16, 16, 16, 0, &[DIRECT_SYMBOLS[k]]), pad_icons::tile(DIRECT_SYMBOLS[k], 16, Style::Ink));
        }
    }
}
