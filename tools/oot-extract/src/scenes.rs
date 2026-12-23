//! The scene manifest (`scenes/scenes.toml`) and its generated runtime table (`game/src/scene_table.rs`).
//!
//! `oot-extract --scene-table <scenes.toml> <decomp include/tables dir> <out.rs>` writes the table;
//! `--scene-table-check` compares instead of writing, so `make scenes-check` fails when the checked-in table is stale.
//! The manifest format is a small TOML subset (see the header of the manifest); this module has no dependencies.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// One manifest value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Str(String),
    Bool(bool),
    List(Vec<Value>),
}

/// One `[[scene]]` or `[[entrance]]` table.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub kind: String,
    pub line: usize,
    pub keys: BTreeMap<String, Value>,
}

impl Table {
    fn int(&self, key: &str) -> Result<i64, String> {
        match self.keys.get(key) {
            Some(Value::Int(n)) => Ok(*n),
            _ => Err(format!("line {}: [[{}]] needs an integer `{key}`", self.line, self.kind)),
        }
    }
    fn int_or(&self, key: &str, default: i64) -> Result<i64, String> {
        if self.keys.contains_key(key) { self.int(key) } else { Ok(default) }
    }
    fn str(&self, key: &str) -> Result<&str, String> {
        match self.keys.get(key) {
            Some(Value::Str(s)) => Ok(s),
            _ => Err(format!("line {}: [[{}]] needs a string `{key}`", self.line, self.kind)),
        }
    }
    fn str_or<'a>(&'a self, key: &str, default: &'a str) -> Result<&'a str, String> {
        if self.keys.contains_key(key) { self.str(key) } else { Ok(default) }
    }
    fn boolean(&self, key: &str) -> Result<bool, String> {
        match self.keys.get(key) {
            Some(Value::Bool(b)) => Ok(*b),
            _ => Err(format!("line {}: [[{}]] needs a boolean `{key}`", self.line, self.kind)),
        }
    }
    fn bool_or(&self, key: &str, default: bool) -> Result<bool, String> {
        if self.keys.contains_key(key) { self.boolean(key) } else { Ok(default) }
    }
    fn list(&self, key: &str) -> Result<&[Value], String> {
        match self.keys.get(key) {
            Some(Value::List(l)) => Ok(l),
            None => Ok(&[]),
            _ => Err(format!("line {}: `{key}` must be a list", self.line)),
        }
    }
    fn ints(&self, key: &str) -> Result<Vec<u32>, String> {
        self.list(key)?
            .iter()
            .map(|v| match v {
                Value::Int(n) if *n >= 0 => Ok(*n as u32),
                _ => Err(format!("line {}: `{key}` must hold non-negative integers", self.line)),
            })
            .collect()
    }
}

fn parse_scalar(text: &str, line: usize) -> Result<Value, String> {
    let t = text.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return Ok(Value::Str(inner.to_string()));
    }
    match t {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    let n = if let Some(hex) = t.strip_prefix("0x") { i64::from_str_radix(hex, 16) } else { t.parse::<i64>() };
    n.map(Value::Int).map_err(|_| format!("line {line}: cannot read the value `{t}`"))
}

/// Split a list body on commas that are outside strings.
fn split_list(body: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (i, c) in body.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                parts.push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&body[start..]);
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

/// Strip a `#` comment that is not inside a string.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Parse the manifest into its tables, in file order.
pub fn parse_manifest(text: &str) -> Result<Vec<Table>, String> {
    let mut tables: Vec<Table> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = n + 1;
        let t = strip_comment(raw).trim();
        if t.is_empty() {
            continue;
        }
        if let Some(name) = t.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            tables.push(Table { kind: name.trim().to_string(), line, keys: BTreeMap::new() });
            continue;
        }
        let Some((key, value)) = t.split_once('=') else {
            return Err(format!("line {line}: expected `key = value`"));
        };
        let table = tables.last_mut().ok_or_else(|| format!("line {line}: a key before any [[table]]"))?;
        let value = value.trim();
        let parsed = if let Some(body) = value.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            Value::List(split_list(body).into_iter().map(|p| parse_scalar(p, line)).collect::<Result<_, _>>()?)
        } else {
            parse_scalar(value, line)?
        };
        if table.keys.insert(key.trim().to_string(), parsed).is_some() {
            return Err(format!("line {line}: `{}` is set twice", key.trim()));
        }
    }
    Ok(tables)
}

/// A scene row of the manifest.
#[derive(Clone, Debug)]
pub struct Scene {
    pub konst: String,
    pub name: String,
    pub id: u8,
    pub rooms: u8,
    pub class: String,
    pub kit: String,
    pub bundle: String,
    pub follow: bool,
    pub env_fixed: bool,
    pub music: (String, u32, u32),
    pub spawn_rooms: Vec<(u8, u8)>,
    pub room_chunks: Vec<u32>,
    pub col_chunk: u32,
    pub trn_chunk: u32,
    pub interior_chunks: Vec<u32>,
    pub slot_sectors: u32,
    /// A slot scene whose room textures go from the disc straight into VRAM (`room_stream`): its slot holds only each room's
    /// mesh, texture table and trailers.
    pub stream_textures: bool,
    /// A resident scene whose rooms' textures all stay in VRAM at once (`vram::room_set_settle`): the rooms keep only their mesh, texture
    /// table and trailers in RAM.
    pub vram_rooms: bool,
    pub slab: String,
    pub slab_sectors: u32,
    pub spawns: String,
    pub env: String,
    pub bgcam: String,
    /// The WORLD chunk holding the scene's spawn list, light settings and fixed camera (`scn`; a generic scene defaults to the id after its last chunk).
    pub scn_chunk: u32,
    /// Generic scenes (`chunk_base` set) get their chunk ids from the base and are cooked and packed from this row alone.
    pub chunk_base: u32,
    /// A scene with its own legacy chunks (no `chunk_base`) that still has an actor list in the pack: the chunk holding room 0's.
    pub actor_chunk: u32,
    /// File stem under data/ (default: `name`); a scene sharing its ROM name with another cook, like the title's Field, needs its own.
    pub stem: String,
    pub bake_actors: bool,
    pub uv_narrow: bool,
    pub env_first: Option<u32>,
    /// The Navi quest hint file of the scene header's `SCENE_CMD_SPECIAL_FILES` (`naviQuestHintFileId`): none | overworld | dungeon.
    pub navi_hints: String,
    /// `actors_layer`: the scene layer whose room actor lists the cook writes (`--actors-layer`) instead of the base header's: a scene
    /// only a cutscene enters (the creation story's) runs the actors of the layer it is entered on.
    pub actors_layer: Option<u32>,
    /// `sRestrictionFlags` (z_parameter.c) for the scene: flags1, flags2, flags3; a scene missing from that table has none.
    pub restrictions: [u8; 3],
    /// The scene header's `SCENE_CMD_MISC_SETTINGS` area (`gSaveContext.worldMapArea`, `WORLD_MAP_AREA_*`).
    pub map_area: u8,
}

/// An explicit entrance row of the manifest.
#[derive(Clone, Debug)]
pub struct EntranceRow {
    pub name: String,
    pub index: u16,
    pub scene: String,
    pub spawn: u8,
    pub fade: String,
    pub in_table: bool,
}

/// The decomp's view of one entrance.
#[derive(Clone, Debug, PartialEq)]
pub struct DecompEntrance {
    pub index: u16,
    pub scene_enum: String,
    pub spawn: u8,
    pub fade: String,
    /// `displayTitleCard` (argument 5): `Player_Init` shows the scene's place-name card on arrival.
    pub title: bool,
}

/// One row of the generated entrance table.
#[derive(Clone, Debug, PartialEq)]
pub struct TableRow {
    pub index: u16,
    pub scene: usize,
    pub spawn: u8,
    pub fade: &'static str,
    pub title: bool,
}

pub fn scenes_of(tables: &[Table]) -> Result<Vec<Scene>, String> {
    let mut out: Vec<Scene> = Vec::new();
    for t in tables.iter().filter(|t| t.kind == "scene") {
        let music = match t.list("music")? {
            [Value::Str(area), Value::Int(song), Value::Int(seq)] => (area.clone(), *song as u32, *seq as u32),
            _ => return Err(format!("line {}: music = [area, song chunk, sequence]", t.line)),
        };
        let mut spawn_rooms = Vec::new();
        for v in t.list("spawn_rooms")? {
            let Value::Str(s) = v else { return Err(format!("line {}: spawn_rooms holds \"spawn:room\" strings", t.line)) };
            let (a, b) = s.split_once(':').ok_or_else(|| format!("line {}: spawn_rooms entry `{s}`", t.line))?;
            spawn_rooms.push((
                a.parse().map_err(|_| format!("line {}: spawn_rooms entry `{s}`", t.line))?,
                b.parse().map_err(|_| format!("line {}: spawn_rooms entry `{s}`", t.line))?,
            ));
        }
        let chunk_base = t.int_or("chunk_base", 0)? as u32;
        let mut room_chunks = t.ints("room_chunks")?;
        let mut col_chunk = t.int_or("col_chunk", 0)? as u32;
        let mut trn_chunk = t.int_or("trn_chunk", 0)? as u32;
        let rooms = t.int("rooms")? as u32;
        let mut interior_chunks = t.ints("interior_chunks")?;
        let interior = t.str("bundle")? == "interior";
        if chunk_base != 0 {
            if !room_chunks.is_empty() || col_chunk != 0 || trn_chunk != 0 || !interior_chunks.is_empty() {
                return Err(format!("line {}: a scene with chunk_base takes its chunk ids from it", t.line));
            }
            let resident = t.str("bundle")? == "resident";
            room_chunks = (0..if resident { rooms } else { 1 }).map(|i| chunk_base + i).collect();
            col_chunk = chunk_base + rooms;
            trn_chunk = chunk_base + rooms + 1;
            if interior {
                // An interior's pre-rendered background takes the id after its scene chunk: [background, collision, room mesh].
                interior_chunks = vec![interior_background_chunk(chunk_base, rooms), col_chunk, chunk_base];
            }
        }
        let scene = Scene {
            konst: t.str("const")?.to_string(),
            name: t.str("name")?.to_string(),
            id: t.int("id")? as u8,
            rooms: t.int("rooms")? as u8,
            class: t.str("class")?.to_string(),
            kit: t.str("kit")?.to_string(),
            bundle: t.str("bundle")?.to_string(),
            follow: t.boolean("follow")?,
            env_fixed: t.bool_or("env_fixed", false)?,
            music,
            spawn_rooms,
            room_chunks,
            col_chunk,
            trn_chunk,
            chunk_base,
            actor_chunk: t.int_or("actor_chunk", 0)? as u32,
            stem: t.str_or("stem", t.str("name")?)?.to_string(),
            bake_actors: t.bool_or("bake_actors", true)?,
            uv_narrow: t.bool_or("uv_narrow", false)?,
            env_first: match t.keys.get("env_first") { Some(Value::Int(n)) => Some(*n as u32), _ => None },
            interior_chunks,
            slot_sectors: t.int_or("slot_sectors", 0)? as u32,
            stream_textures: t.bool_or("stream_textures", false)?,
            vram_rooms: t.bool_or("vram_rooms", false)?,
            slab: t.str_or("slab", "none")?.to_string(),
            slab_sectors: t.int_or("slab_sectors", 0)? as u32,
            spawns: if chunk_base != 0 && !t.keys.contains_key("spawns") { format!("{}_scene.spawns", t.str_or("stem", t.str("name")?)?) } else { t.str("spawns")?.to_string() },
            env: if chunk_base != 0 && !t.keys.contains_key("env") { format!("{}_scene.oenv", t.str_or("stem", t.str("name")?)?) } else { t.str("env")?.to_string() },
            bgcam: if chunk_base != 0 && interior && !t.keys.contains_key("bgcam") {
                format!("{}_scene.bgcam", t.str_or("stem", t.str("name")?)?)
            } else {
                t.str_or("bgcam", "")?.to_string()
            },
            navi_hints: t.str("navi_hints")?.to_string(),
            actors_layer: match t.keys.get("actors_layer") { Some(Value::Int(n)) => Some(*n as u32), _ => None },
            restrictions: match t.ints("restrictions")?.as_slice() {
                [] => [0; 3],
                &[a, b, c] if a < 256 && b < 256 && c < 256 => [a as u8, b as u8, c as u8],
                _ => return Err(format!("line {}: restrictions = [flags1, flags2, flags3]", t.line)),
            },
            map_area: u8::try_from(t.int("map_area")?).map_err(|_| format!("line {}: map_area is a WORLD_MAP_AREA_* index", t.line))?,
            scn_chunk: t.int_or("scn", if chunk_base != 0 { i64::from(chunk_base) + 2 * i64::from(rooms) + 2 } else { 0 })? as u32,
        };
        validate_scene(&scene, t.line)?;
        if out.iter().any(|s| s.konst == scene.konst || s.id == scene.id || s.name == scene.name) {
            return Err(format!("line {}: scene `{}` repeats a const, id or name", t.line, scene.konst));
        }
        out.push(scene);
    }
    if out.is_empty() {
        return Err("the manifest has no [[scene]]".into());
    }
    Ok(out)
}

fn validate_scene(s: &Scene, line: usize) -> Result<(), String> {
    let one_of = |what: &str, v: &str, ok: &[&str]| {
        if ok.contains(&v) { Ok(()) } else { Err(format!("line {line}: {what} `{v}` is not one of {ok:?}")) }
    };
    one_of("class", &s.class, &["overworld", "tree", "nightmare"])?;
    one_of("kit", &s.kit, &["forest", "interior", "house", "shop", "dungeon", "boss"])?;
    one_of("bundle", &s.bundle, &["resident", "slot", "interior"])?;
    one_of("slab", &s.slab, &["none", "hintnuts", "gohma"])?;
    one_of("navi_hints", &s.navi_hints, &["none", "overworld", "dungeon"])?;
    if s.scn_chunk == 0 {
        return Err(format!("line {line}: a scene needs `scn`, the WORLD chunk of its scene blobs"));
    }
    if s.bundle == "interior" && s.bgcam.is_empty() {
        return Err(format!("line {line}: an interior scene needs a bgcam (its fixed view)"));
    }
    match s.bundle.as_str() {
        "interior" if s.interior_chunks.len() != 3 => Err(format!("line {line}: an interior needs interior_chunks = [bg, col, prm]")),
        "resident" if s.room_chunks.is_empty() || s.room_chunks.len() > 3 || s.col_chunk == 0 => {
            Err(format!("line {line}: a resident scene needs 1 to 3 room_chunks and a col_chunk"))
        }
        "resident" if s.room_chunks.len() == 3 && s.trn_chunk != 0 => {
            Err(format!("line {line}: a resident scene with three rooms has no slot left for transition actors (scene_bundle::load keeps them in rooms[room_count])"))
        }
        "slot" if s.room_chunks.len() != 1 || s.col_chunk == 0 || s.slot_sectors == 0 => {
            Err(format!("line {line}: a slot scene needs one room chunk (room 0), a col_chunk and slot_sectors"))
        }
        b if b != "slot" && s.stream_textures => Err(format!("line {line}: only a slot scene streams its room textures")),
        b if b != "resident" && s.vram_rooms => Err(format!("line {line}: only a resident scene keeps its rooms' textures in VRAM")),
        _ => Ok(()),
    }
}

pub fn entrance_rows_of(tables: &[Table]) -> Result<Vec<EntranceRow>, String> {
    tables
        .iter()
        .filter(|t| t.kind == "entrance")
        .map(|t| {
            Ok(EntranceRow {
                name: t.str_or("name", "")?.to_string(),
                index: t.int("index")? as u16,
                scene: t.str("scene")?.to_string(),
                spawn: t.int("spawn")? as u8,
                fade: t.str("fade")?.to_string(),
                in_table: t.bool_or("table", true)?,
            })
        })
        .collect()
}

/// `scene_table.h`: scene id to enum name (`/* 0x55 */ DEFINE_SCENE(spot04_scene, g_pn_31, SCENE_KOKIRI_FOREST, ...`).
pub fn scene_enum_names(scene_table_h: &str) -> BTreeMap<u8, String> {
    let mut out = BTreeMap::new();
    for line in scene_table_h.lines() {
        let Some(rest) = line.trim().strip_prefix("/* 0x") else { continue };
        let Some((id, rest)) = rest.split_once(" */") else { continue };
        let Some(args) = rest.trim().strip_prefix("DEFINE_SCENE(").and_then(|s| s.strip_suffix(')')) else { continue };
        let fields: Vec<&str> = args.split(',').map(str::trim).collect();
        if let (Ok(id), Some(name)) = (u8::from_str_radix(id, 16), fields.get(2)) {
            out.insert(id, name.to_string());
        }
    }
    out
}

/// `scene_table.h`: the place-name file (`titleFile`, `g_pn_31`) of each scene id, `none` for the scenes without one.
pub fn scene_title_files(scene_table_h: &str) -> BTreeMap<u8, String> {
    let mut out = BTreeMap::new();
    for line in scene_table_h.lines() {
        let Some(rest) = line.trim().strip_prefix("/* 0x") else { continue };
        let Some((id, rest)) = rest.split_once(" */") else { continue };
        let Some(args) = rest.trim().strip_prefix("DEFINE_SCENE(").and_then(|s| s.strip_suffix(')')) else { continue };
        let fields: Vec<&str> = args.split(',').map(str::trim).collect();
        if let (Ok(id), Some(file)) = (u8::from_str_radix(id, 16), fields.get(1)) {
            out.insert(id, file.to_string());
        }
    }
    out
}

/// The place-name cards of the manifest's scenes, in manifest order: the scene id and the ROM file of each scene that has one.
/// A scene's slot in the place-name pack is its position in this list.
pub fn place_name_files(scenes: &[Scene], scene_table_h: &str) -> Vec<(u8, String)> {
    let files = scene_title_files(scene_table_h);
    scenes.iter().filter_map(|s| files.get(&s.id).filter(|f| f.as_str() != "none").map(|f| (s.id, f.clone()))).collect()
}

/// `entrance_table.h`: every entrance (`/* 0x0CD */ DEFINE_ENTRANCE(ENTR_HYRULE_FIELD_0, SCENE_HYRULE_FIELD, 0, false, true, TRANS.., TRANS..)`).
pub fn decomp_entrances(entrance_table_h: &str) -> Vec<DecompEntrance> {
    let mut out = Vec::new();
    for line in entrance_table_h.lines() {
        let Some(rest) = line.trim().strip_prefix("/* 0x") else { continue };
        let Some((index, rest)) = rest.split_once(" */") else { continue };
        let Some(args) = rest.trim().strip_prefix("DEFINE_ENTRANCE(") else { continue };
        let fields: Vec<&str> = args.splitn(7, ',').map(str::trim).collect();
        if fields.len() < 7 {
            continue;
        }
        if let (Ok(index), Ok(spawn)) = (u16::from_str_radix(index, 16), fields[2].parse::<u8>()) {
            // The transition type is the `in` half (argument 6); it may carry its own commas (TRANS_TYPE_CIRCLE(..)).
            let fade = fields[5].split('(').next().unwrap_or("").trim().to_string();
            out.push(DecompEntrance { index, scene_enum: fields[1].to_string(), spawn, fade, title: fields[4] == "true" });
        }
    }
    out
}

fn fade_of_transition(t: &str) -> &'static str {
    match t {
        "TRANS_TYPE_FADE_BLACK_FAST" => "FastBlack",
        "TRANS_TYPE_FADE_WHITE" | "TRANS_TYPE_FADE_WHITE_FAST" => "White",
        _ => "Black",
    }
}

fn fade_of_name(name: &str) -> Result<&'static str, String> {
    match name {
        "black" => Ok("Black"),
        "white" => Ok("White"),
        "fast_black" => Ok("FastBlack"),
        other => Err(format!("fade `{other}` is not black, white or fast_black")),
    }
}

/// The entrance table: every decomp entrance whose scene is in the manifest, with the manifest's rows replacing the
/// decomp's by index. Sorted by index.
pub fn entrance_table(
    scenes: &[Scene],
    rows: &[EntranceRow],
    names: &BTreeMap<u8, String>,
    decomp: &[DecompEntrance],
) -> Result<Vec<TableRow>, String> {
    let index_of = |konst: &str| scenes.iter().position(|s| s.konst == konst).ok_or_else(|| format!("entrance names unknown scene `{konst}`"));
    let mut by_index: BTreeMap<u16, TableRow> = BTreeMap::new();
    for d in decomp {
        for (i, s) in scenes.iter().enumerate() {
            if names.get(&s.id) == Some(&d.scene_enum) {
                by_index.insert(d.index, TableRow { index: d.index, scene: i, spawn: d.spawn, fade: fade_of_transition(&d.fade), title: d.title });
            }
        }
    }
    let mut seen = Vec::new();
    for r in rows.iter().filter(|r| r.in_table) {
        if seen.contains(&r.index) {
            return Err(format!("entrance {:#x} is listed twice", r.index));
        }
        seen.push(r.index);
        // A manifest row replaces the route, not the decomp's card flag.
        let title = decomp.iter().any(|d| d.index == r.index && d.title);
        by_index.insert(r.index, TableRow { index: r.index, scene: index_of(&r.scene)?, spawn: r.spawn, fade: fade_of_name(&r.fade)?, title });
    }
    Ok(by_index.into_values().collect())
}

fn class_path(c: &str) -> &'static str {
    match c {
        "overworld" => "Class::Overworld",
        "tree" => "Class::Tree",
        _ => "Class::Nightmare",
    }
}

fn kit_path(k: &str) -> &'static str {
    match k {
        "forest" => "Kit::Forest",
        "interior" => "Kit::Interior",
        "house" => "Kit::House",
        "shop" => "Kit::Shop",
        "dungeon" => "Kit::Dungeon",
        _ => "Kit::Boss",
    }
}

fn ident(name: &str) -> String {
    name.to_string()
}

/// Render `game/src/scene_table.rs`. The text is a pure function of the manifest and the decomp tables.
pub fn generate(tables: &[Table], scene_table_h: &str, entrance_table_h: &str) -> Result<String, String> {
    let scenes = scenes_of(tables)?;
    let rows = entrance_rows_of(tables)?;
    let names = scene_enum_names(scene_table_h);
    let decomp = decomp_entrances(entrance_table_h);
    for s in &scenes {
        if !names.contains_key(&s.id) {
            return Err(format!("scene {} (id {:#x}) is not in the decomp scene table", s.konst, s.id));
        }
    }
    let table = entrance_table(&scenes, &rows, &names, &decomp)?;
    let mut o = String::new();
    let w = &mut o;
    let _ = writeln!(w, "// @generated by `oot-extract --scene-table` from scenes/scenes.toml and the decomp's entrance table.");
    let _ = writeln!(w, "// Do not edit: change the manifest and run `make scenes`. `make scenes-check` fails when this file is stale.");
    let _ = writeln!(w, "// Included by scene_runtime.rs, so everything below lives in `scene_runtime`.");
    let _ = writeln!(w);
    let _ = writeln!(w, "use crate::gameplay_objects::Kit;");
    let _ = writeln!(w, "use crate::scene_actors::Class;");
    let _ = writeln!(w);
    let _ = writeln!(w);
    let mut areas: Vec<String> = Vec::new();
    for s in &scenes {
        if !areas.contains(&s.music.0) {
            areas.push(s.music.0.clone());
        }
    }
    let _ = writeln!(w, "/// The sample bank (and so the SPU memory) a scene's music needs; music.rs maps each to its bank.");
    let _ = writeln!(w, "#[derive(Clone, Copy, Debug, Eq, PartialEq)]");
    let _ = writeln!(w, "pub enum MusicArea {{");
    for a in &areas {
        let _ = writeln!(w, "    {a},");
    }
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "/// A scene's music: its area, the chunk holding the song and the original's sequence id.");
    let _ = writeln!(w, "#[derive(Clone, Copy, Debug)]");
    let _ = writeln!(w, "pub struct SceneMusic {{");
    let _ = writeln!(w, "    pub area: MusicArea,");
    let _ = writeln!(w, "    pub song_chunk: u32,");
    let _ = writeln!(w, "    pub seq: u8,");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "/// How a scene's data is loaded.");
    let _ = writeln!(w, "#[derive(Clone, Copy, Debug, Eq, PartialEq)]");
    let _ = writeln!(w, "pub enum BundleKind {{");
    let _ = writeln!(w, "    /// Every room stays in memory.");
    let _ = writeln!(w, "    Resident,");
    let _ = writeln!(w, "    /// Rooms stream through one slot.");
    let _ = writeln!(w, "    Slot,");
    let _ = writeln!(w, "    /// Background, collision and mesh, loaded by the interior owner.");
    let _ = writeln!(w, "    Interior,");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "/// The world memory a bundle reserves next to its rooms.");
    let _ = writeln!(w, "#[derive(Clone, Copy, Debug, Eq, PartialEq)]");
    let _ = writeln!(w, "pub enum Slab {{");
    let _ = writeln!(w, "    None,");
    let _ = writeln!(w, "    Hintnuts,");
    let _ = writeln!(w, "    Gohma,");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "/// The chunks and memory of a scene's bundle (`scene_bundle::load`).");
    let _ = writeln!(w, "#[derive(Clone, Copy, Debug)]");
    let _ = writeln!(w, "pub struct BundleDesc {{");
    let _ = writeln!(w, "    pub kind: BundleKind,");
    let _ = writeln!(w, "    /// Room mesh chunks (a slot scene lists room 0 only; the rest follow the scene's own numbering).");
    let _ = writeln!(w, "    pub rooms: [u32; 3],");
    let _ = writeln!(w, "    /// Resident: the rooms listed. Slot: the rooms whose meshes follow room 0's chunk (every room of a scene cooked from its");
    let _ = writeln!(w, "    /// row; 1 for the Deku Tree, which streams its others from its own ids).");
    let _ = writeln!(w, "    pub room_count: u8,");
    let _ = writeln!(w, "    pub col: u32,");
    let _ = writeln!(w, "    pub trn: u32,");
    let _ = writeln!(w, "    pub slot_sectors: u32,");
    let _ = writeln!(w, "    /// Slot: the rooms' textures stream from the disc into VRAM (`room_stream`); the slot holds the rest of each room.");
    let _ = writeln!(w, "    pub stream_textures: bool,");
    let _ = writeln!(w, "    /// Resident: every room's textures stay in VRAM at once and the rooms keep only their mesh, table and trailers in RAM");
    let _ = writeln!(w, "    /// (`vram::room_set_settle`).");
    let _ = writeln!(w, "    pub vram_rooms: bool,");
    let _ = writeln!(w, "    pub slab: Slab,");
    let _ = writeln!(w, "    pub slab_sectors: u32,");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "/// Number of scenes in the manifest.");
    let _ = writeln!(w, "pub const SCENE_COUNT: usize = {};", scenes.len());
    let _ = writeln!(w);
    let _ = writeln!(w, "#[allow(non_upper_case_globals)]");
    let _ = writeln!(w, "impl SceneId {{");
    for (i, s) in scenes.iter().enumerate() {
        let _ = writeln!(w, "    /// {} (original scene {:#04x}).", s.name, s.id);
        let _ = writeln!(w, "    pub const {}: SceneId = SceneId({i});", ident(&s.konst));
    }
    let _ = writeln!(w);
    let _ = writeln!(w, "    /// The scene at a manifest index (`index()` inverts it); anything out of range is the first scene.");
    let _ = writeln!(w, "    pub const fn from_index(index: u8) -> SceneId {{");
    let _ = writeln!(w, "        if (index as usize) < SCENE_COUNT {{ SceneId(index) }} else {{ SceneId(0) }}");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w);
    let _ = writeln!(w, "    /// The manifest index.");
    let _ = writeln!(w, "    pub const fn index(self) -> u8 {{");
    let _ = writeln!(w, "        self.0");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w);
    let mut accessor = |doc: &str, sig: &str, arm: &dyn Fn(&Scene) -> String, default: &str| {
        let _ = writeln!(w, "    /// {doc}");
        let _ = writeln!(w, "    pub const fn {sig} {{");
        let _ = writeln!(w, "        match self.0 {{");
        for (i, s) in scenes.iter().enumerate() {
            let _ = writeln!(w, "            {i} => {},", arm(s));
        }
        let _ = writeln!(w, "            _ => {default},");
        let _ = writeln!(w, "        }}");
        let _ = writeln!(w, "    }}");
        let _ = writeln!(w);
    };
    accessor("Scenes played under the gameplay follow camera (the others use a fixed pre-rendered view).", "follow_camera(self) -> bool", &|s| s.follow.to_string(), "false");
    accessor("Original scene-table index, independent of the manifest order.", "original_id(self) -> u8", &|s| format!("{:#04x}", s.id), "0");
    accessor("The ROM's scene name (`spot04`).", "name(self) -> &'static str", &|s| format!("{:?}", s.name), "\"\"");
    accessor("The workspace class the scene's actor code lives in.", "class(self) -> Class", &|s| class_path(&s.class).to_string(), "Class::Overworld");
    accessor("The object kit the scene admits.", "kit(self) -> Kit", &|s| kit_path(&s.kit).to_string(), "Kit::Interior");
    accessor(
        "A LIGHT_MODE_SETTINGS scene holds light setting 0 until an actor switches it; the others follow the clock.",
        "env_fixed(self) -> bool",
        &|s| s.env_fixed.to_string(),
        "false",
    );
    accessor(
        "The scene's music: sample bank, song chunk and sequence.",
        "music(self) -> SceneMusic",
        &|s| format!("SceneMusic {{ area: MusicArea::{}, song_chunk: {}, seq: {} }}", s.music.0, s.music.1, s.music.2),
        &format!("SceneMusic {{ area: MusicArea::{}, song_chunk: 0, seq: 0 }}", areas[0]),
    );
    accessor(
        "Navi's quest hint file (`play->naviQuestHints`, from the scene header's `SCENE_CMD_SPECIAL_FILES`).",
        "navi_hints(self) -> crate::navi::Hints",
        &|s| format!("crate::navi::Hints::{}", match s.navi_hints.as_str() { "overworld" => "Overworld", "dungeon" => "Dungeon", _ => "None" }),
        "crate::navi::Hints::None",
    );
    accessor(
        "The scene's `sRestrictionFlags` row (z_parameter.c `Interface_SetSceneRestrictions`): flags1, flags2, flags3.",
        "restrictions(self) -> [u8; 3]",
        &|s| format!("[{:#04x}, {:#04x}, {:#04x}]", s.restrictions[0], s.restrictions[1], s.restrictions[2]),
        "[0, 0, 0]",
    );
    accessor(
        "The world map area the scene header names (`SCENE_CMD_MISC_SETTINGS`, `gSaveContext.worldMapArea`).",
        "map_area(self) -> u8",
        &|s| s.map_area.to_string(),
        "0",
    );
    let bundle_expr = |s: &Scene| -> String {
            let kind = match s.bundle.as_str() {
                "resident" => "Resident",
                "slot" => "Slot",
                _ => "Interior",
            };
            let (rooms, count): ([u32; 3], usize) = if s.bundle == "interior" {
                ([s.interior_chunks[0], s.interior_chunks[2], 0], 2)
            } else {
                let mut r = [0u32; 3];
                for (i, c) in s.room_chunks.iter().enumerate() {
                    r[i] = *c;
                }
                // A slot scene cooked from its row numbers every room mesh from room 0's chunk (`pack_files`), so its start room loads
                // first (`scene_bundle::slot_room`).
                (r, if s.bundle == "slot" && s.chunk_base != 0 { usize::from(s.rooms) } else { s.room_chunks.len() })
            };
            let col = if s.bundle == "interior" { s.interior_chunks[1] } else { s.col_chunk };
            let slab = match s.slab.as_str() {
                "hintnuts" => "Hintnuts",
                "gohma" => "Gohma",
                _ => "None",
            };
            format!(
                "BundleDesc {{ kind: BundleKind::{kind}, rooms: [{}, {}, {}], room_count: {count}, col: {col}, trn: {}, slot_sectors: {}, stream_textures: {}, vram_rooms: {}, slab: Slab::{slab}, slab_sectors: {} }}",
                rooms[0], rooms[1], rooms[2], s.trn_chunk, s.slot_sectors, s.stream_textures, s.vram_rooms, s.slab_sectors
            )
    };
    // A table, not a match: a match this size compiles to a jump table, and a jump table in resident rodata that points into
    // cold overlay code (this is called from `scene_bundle::load`) is refused by overlay-compose.
    let _ = writeln!(w, "    /// The chunks and memory of the scene's bundle.");
    let _ = writeln!(w, "    pub const fn bundle(self) -> BundleDesc {{");
    let _ = writeln!(w, "        BUNDLES[self.0 as usize % SCENE_COUNT]");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w);
    let _ = writeln!(w, "    /// The WORLD chunk of a room's actor list (scenes cooked from their row alone; 0 for the others).");
    let _ = writeln!(w, "    pub const fn actor_list_chunk(self, room: u8) -> u32 {{");
    let _ = writeln!(w, "        match self.0 {{");
    for (i, s) in scenes.iter().enumerate() {{
        if s.chunk_base != 0 || s.actor_chunk != 0 {{
            let _ = writeln!(w, "            {i} if room < {} => {} + room as u32,", s.rooms, actor_list_chunk(s, 0));
        }}
    }}
    let _ = writeln!(w, "            _ => 0,");
    let _ = writeln!(w, "        }}");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w);
    let _ = writeln!(w, "    /// The room a spawn starts in: `Spawn {{ playerEntryIndex, room }}` of the scene header.");
    let _ = writeln!(w, "    pub const fn spawn_room(self, spawn: u8) -> u8 {{");
    let _ = writeln!(w, "        match (self.0, spawn) {{");
    for (i, s) in scenes.iter().enumerate() {
        for (spawn, room) in &s.spawn_rooms {
            let _ = writeln!(w, "            ({i}, {spawn}) => {room},");
        }
    }
    let _ = writeln!(w, "            _ => 0,");
    let _ = writeln!(w, "        }}");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w);
    let _ = writeln!(w, "    /// The WORLD chunk of the scene's blobs (spawn list, light settings, fixed camera): `scene_data` reads it when the scene is entered.");
    let _ = writeln!(w, "    pub const fn scn_chunk(self) -> u32 {{");
    let _ = writeln!(w, "        match self.0 {{");
    for (i, s) in scenes.iter().enumerate() {
        let _ = writeln!(w, "            {i} => {},", s.scn_chunk);
    }
    let _ = writeln!(w, "            _ => 0,");
    let _ = writeln!(w, "        }}");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "const BUNDLES: [BundleDesc; SCENE_COUNT] = [");
    for s in &scenes {
        let _ = writeln!(w, "    {},", bundle_expr(s));
    }
    let _ = writeln!(w, "];");
    let _ = writeln!(w);
    let _ = writeln!(w);
    // Four bytes a row: the index, and scene (6 bits), spawn (6 bits), fade (2 bits) and the place-name card flag (1 bit) packed in a u16.
    if scenes.len() > 63 || table.iter().any(|r| r.spawn > 63) {
        return Err("the entrance table packs 63 scenes and 63 spawns".into());
    }
    let _ = writeln!(w, "/// The entrance table, sorted by index: `ENTRANCE_INDEX[i]` leads to the scene, spawn and fade packed in `ENTRANCE_PACKED[i]`");
    let _ = writeln!(w, "/// (scene in bits 0..6, spawn in 6..12, fade in 12..14: 0 black, 1 white, 2 fast black; bit 14: the arrival shows the scene's place-name card).");
    let _ = writeln!(w, "const ENTRANCE_INDEX: [u16; {}] = [", table.len());
    for r in &table {
        let _ = writeln!(w, "    {:#06x},", r.index);
    }
    let _ = writeln!(w, "];");
    let _ = writeln!(w, "const ENTRANCE_PACKED: [u16; {}] = [", table.len());
    for r in &table {
        let fade = match r.fade {
            "White" => 1u16,
            "FastBlack" => 2,
            _ => 0,
        };
        let _ = writeln!(w, "    {:#06x}, // {:#06x}: {} spawn {}", r.scene as u16 | (u16::from(r.spawn) << 6) | (fade << 12) | (u16::from(r.title) << 14), r.index, scenes[r.scene].konst, r.spawn);
    }
    let _ = writeln!(w, "];");

    let _ = writeln!(w);
    let _ = writeln!(w, "/// Named entrances the code starts itself (and the table rows the manifest overrides).");
    for e in rows.iter().filter(|e| !e.name.is_empty()) {
        let scene = scenes.iter().find(|s| s.konst == e.scene).ok_or_else(|| format!("entrance {} names unknown scene {}", e.name, e.scene))?;
        let _ = writeln!(
            w,
            "pub const {}: Entrance = Entrance {{ index: {:#06x}, scene: SceneId::{}, spawn: {}, fade: Fade::{}, title: {} }};",
            e.name,
            e.index,
            ident(&scene.konst),
            e.spawn,
            fade_of_name(&e.fade)?,
            // A route outside the table (the blue warp) arrives on a cutscene layer, where `Player_Init` shows no card.
            e.in_table && decomp.iter().any(|d| d.index == e.index && d.title)
        );
    }
    let _ = writeln!(w);
    Ok(o)
}

/// The actors of an OACT list (id, count), by id.
pub fn oact_ids(oact: &[u8]) -> Vec<(u16, usize)> {
    let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
    if oact.len() >= 8 && &oact[..4] == b"OACT" {
        let n = u16::from_le_bytes([oact[6], oact[7]]) as usize;
        for i in 0..n {
            if let Some(entry) = oact.get(8 + i * 16..8 + i * 16 + 2) {
                *counts.entry(u16::from_le_bytes([entry[0], entry[1]])).or_default() += 1;
            }
        }
    }
    counts.into_iter().collect()
}

/// `actor_table.h`: actor id to its name (`/* 0x0125 */ DEFINE_ACTOR(En_Kusa, ACTOR_EN_KUSA, ...`).
fn actor_names(actor_table_h: &str) -> BTreeMap<u16, String> {
    let mut out = BTreeMap::new();
    for line in actor_table_h.lines() {
        let Some(rest) = line.trim().strip_prefix("/* 0x") else { continue };
        let Some((id, rest)) = rest.split_once(" */") else { continue };
        let Some(args) = rest.trim().strip_prefix("DEFINE_ACTOR(") else { continue };
        if let (Ok(id), Some(name)) = (u16::from_str_radix(id, 16), args.split(',').next()) {
            out.insert(id, name.trim().to_string());
        }
    }
    out
}

/// The report of which actors a cooked room list names that the game source mentions (by hex id or enum name). "Not referenced" is a
/// heuristic for "no owner handles it": the pool keeps such an actor with the unknown profile, which neither updates nor draws.
pub fn actor_report(scene: &str, ids: &[(u16, usize)], actor_table_h: &str, game_source_lowercase: &str) -> String {
    let names = actor_names(actor_table_h);
    let mut out = format!("# actors of {scene} room 0: id, count, name, status (referenced in game/src by hex id or enum name)\n");
    let mut missing = 0;
    for (id, count) in ids {
        let name = names.get(id).cloned().unwrap_or_else(|| "?".into());
        let hex = format!("0x{id:04x}");
        let token = name.to_lowercase();
        let found = game_source_lowercase.contains(&hex) || (name != "?" && game_source_lowercase.contains(&token));
        if !found {
            missing += 1;
        }
        out.push_str(&format!("{id:#06x}\t{count}\t{name}\t{}\n", if found { "referenced" } else { "NOT PORTED (skipped silently)" }));
    }
    out.push_str(&format!("# {} distinct ids, {} not referenced in the game source\n", ids.len(), missing));
    out
}

fn read_sources(dir: &std::path::Path, out: &mut String) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            read_sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            if let Ok(t) = std::fs::read_to_string(&p) {
                out.push_str(&t.to_lowercase());
            }
        }
    }
}

/// The chunk holding a generic scene's actor list of a room (`chunk_base + rooms + 2 + room`).
pub fn actor_list_chunk(s: &Scene, room: u32) -> u32 {
    if s.chunk_base == 0 { return s.actor_chunk + room; }
    s.chunk_base + u32::from(s.rooms) + 2 + room
}

/// What a generic scene packs: `(file under the data dir, WORLD chunk id)`, in chunk order. Room meshes, collision,
/// transition actors, actor lists.
pub fn pack_files(s: &Scene) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    if s.chunk_base == 0 {
        return out;
    }
    for r in 0..u32::from(s.rooms) {
        out.push((format!("rooms/{}_room_{r}.prm", s.stem), s.chunk_base + r));
    }
    out.push((format!("scenes/{}_scene.col", s.stem), s.chunk_base + u32::from(s.rooms)));
    out.push((format!("scenes/{}_scene.trn", s.stem), s.chunk_base + u32::from(s.rooms) + 1));
    for r in 0..u32::from(s.rooms) {
        out.push((format!("scenes/{}_room_{r}.oact", s.stem), actor_list_chunk(s, r)));
    }
    if s.bundle == "interior" {
        out.push((format!("rooms/{}_room_0.bg", s.stem), interior_background_chunk(s.chunk_base, u32::from(s.rooms))));
    }
    out
}

/// The chunk of a generic interior's pre-rendered background: the id after the scene chunk (`chunk_base + 2 * rooms + 3`), so an
/// interior's block is `2 * rooms + 4` ids.
pub fn interior_background_chunk(chunk_base: u32, rooms: u32) -> u32 {
    chunk_base + 2 * rooms + 3
}

/// Cook one generic scene by running this tool once per output (the flags the Makefile recipes used to spell out).
/// `exe` is this binary; `data` the data directory.
pub fn cook(s: &Scene, exe: &std::path::Path, rom: &str, segments: &str, data: &str) -> Result<(), String> {
    if s.chunk_base == 0 {
        return Err(format!("scene {} has no chunk_base: it is cooked by its Makefile recipe", s.konst));
    }
    for dir in ["rooms", "scenes"] {
        std::fs::create_dir_all(format!("{data}/{dir}")).map_err(|e| format!("{data}/{dir}: {e}"))?;
    }
    let run = |args: Vec<String>| -> Result<bool, String> {
        let status = std::process::Command::new(exe).args(&args).status().map_err(|e| format!("{}: {e}", exe.display()))?;
        Ok(status.success())
    };
    for r in 0..u32::from(s.rooms) {
        let room = format!("{}_room_{r}", s.name);
        let out_room = format!("{}_room_{r}", s.stem);
        let mut args: Vec<String> = vec![rom.into(), room.clone(), "--prm".into(), format!("{data}/rooms/{out_room}.prm")];
        if s.bake_actors {
            args.push("--bake-actors".into());
        }
        if s.uv_narrow && r == 0 {
            args.push("--uv-narrow".into());
        }
        if r == 0 && s.bundle == "interior" {
            // An OoT type-1 room: the JPEG background under the room's untextured depth proxy.
            args.extend(["--bg".to_string(), format!("{data}/rooms/{out_room}.bg")]);
        }
        if r == 0 {
            let scene_file = |ext: &str| format!("{data}/scenes/{}_scene.{ext}", s.stem);
            for (flag, ext) in [("--col", "col"), ("--trn", "trn"), ("--spawns", "spawns"), ("--env", "oenv")] {
                args.extend([flag.to_string(), scene_file(ext)]);
            }
            if !s.bgcam.is_empty() {
                args.extend(["--bgcam".to_string(), scene_file("bgcam")]);
            }
            if let Some(n) = s.env_first {
                args.extend(["--env-first".to_string(), n.to_string()]);
            }
        }
        args.extend(["--segments".to_string(), segments.to_string()]);
        if !run(args)? {
            return Err(format!("cooking {room} failed"));
        }
        // A room without an actor list gets an empty one (the loader expects every room to have a chunk).
        let list = format!("{data}/scenes/{out_room}.oact");
        let mut list_args: Vec<String> = vec![rom.into(), room.clone(), "--actors".into(), list.clone(), "--segments".into(), segments.into()];
        // `--actors-layer` counts the room's alternate headers from 0: scene layer N is entry N - 1.
        if let Some(layer) = s.actors_layer.filter(|&l| l > 0) {
            list_args.extend(["--actors-layer".to_string(), (layer - 1).to_string()]);
        }
        let ok = run(list_args)?;
        if !ok {
            std::fs::write(&list, b"OACT\x01\0\0\0").map_err(|e| format!("{list}: {e}"))?;
        }
        // Which of its actors the game does not know yet: a list next to the cooked files, so the survey of what a scene lacks is a file.
        if let (Ok(bytes), Some(root)) = (std::fs::read(&list), std::path::Path::new(data).parent()) {
            let table = std::fs::read_to_string(root.join("third_party/oot/include/tables/actor_table.h")).unwrap_or_default();
            let mut source = String::new();
            read_sources(&root.join("game/src"), &mut source);
            let report = actor_report(&format!("{} (room {r})", s.name), &oact_ids(&bytes), &table, &source);
            let path = format!("{data}/scenes/{out_room}_actors.txt");
            std::fs::write(&path, report).map_err(|e| format!("{path}: {e}"))?;
        }
    }
    Ok(())
}

/// One WORLD sector: `scene_data` reads a scene chunk into a one-sector buffer, so a scene chunk may not be larger.
pub const SCN_MAX: usize = 2048;

/// The scene chunk (`SCN`, read by `game/src/scene_data.rs`): a header of six u16 (the byte counts of the spawn list, the light
/// settings, the fixed camera, the place-name card and the room behaviours, then 0), followed by those five blobs, each padded to four
/// bytes.
pub fn scn_bytes(spawns: &[u8], env: &[u8], bgcam: &[u8], card: &[u8], rooms: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for len in [spawns.len(), env.len(), bgcam.len(), card.len(), rooms.len(), 0] {
        out.extend_from_slice(&u16::try_from(len).map_err(|_| "a scene blob is longer than 65,535 bytes".to_string())?.to_le_bytes());
    }
    for blob in [spawns, env, bgcam, card, rooms] {
        out.extend_from_slice(blob);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    if out.len() > SCN_MAX {
        return Err(format!("the scene blobs are {} bytes: a scene chunk holds {SCN_MAX} (one sector)", out.len()));
    }
    Ok(out)
}

/// The scene chunk file of a row, under the data dir, and its chunk id.
pub fn scn_file(s: &Scene) -> (String, u32) {
    (format!("scenes/{}_scene.scn", s.stem), s.scn_chunk)
}

/// The place-name card file of a row, under the data dir.
pub fn card_file(s: &Scene) -> String {
    format!("scenes/{}_scene.pln", s.stem)
}

/// `SCENE_CMD_ID_ROOM_BEHAVIOR` and `SCENE_CMD_ID_ECHO_SETTINGS`, room header commands.
const CMD_ROOM_BEHAVIOR: u8 = 0x08;
const CMD_ECHO_SETTINGS: u8 = 0x16;
const CMD_END: u8 = 0x14;

/// One room's behaviour, four bytes, from the default header of its room file (`Scene_CommandRoomBehavior`, `Scene_CommandEchoSettings`):
/// `curRoom.type` (gpFlag1), `curRoom.environmentType` (gpFlag2 & 0xFF), `curRoom.lensMode` (gpFlag2 bit 8) | `msgCtx.disableWarpSongs`
/// (gpFlag2 bit 10) << 1, and `curRoom.echo`. A header without the commands leaves them 0, as `Room` starts.
pub fn room_behaviour(room: &[u8]) -> [u8; 4] {
    let mut out = [0u8; 4];
    let mut off = 0;
    while off + 8 <= room.len() && room[off] != CMD_END {
        match room[off] {
            CMD_ROOM_BEHAVIOR => {
                out[0] = room[off + 1];
                out[1] = room[off + 7];
                out[2] = (room[off + 6] & 1) | ((room[off + 6] >> 2) & 1) << 1;
            }
            CMD_ECHO_SETTINGS => out[3] = room[off + 7],
            _ => {}
        }
        off += 8;
    }
    out
}

/// Write the scene chunk of a row from its cooked blobs and its rooms' behaviours (`rooms`: 4 bytes per room in room
/// order, [`room_behaviour`] of each room header; read by the caller so this file needs no ROM reader: arena-pack-check
/// includes it by path).
pub fn write_scn(s: &Scene, data: &str, rooms: &[u8]) -> Result<(), String> {
    let read = |file: &str| -> Result<Vec<u8>, String> {
        if file.is_empty() {
            return Ok(Vec::new());
        }
        let path = format!("{data}/scenes/{file}");
        std::fs::read(&path).map_err(|e| format!("{path}: {e}"))
    };
    // The place-name card, when the scene has one (`write_cards`).
    let card = std::fs::read(format!("{data}/{}", card_file(s))).unwrap_or_default();
    let bytes = scn_bytes(&read(&s.spawns)?, &read(&s.env)?, &read(&s.bgcam)?, &card, rooms).map_err(|e| format!("scene {}: {e}", s.konst))?;
    let path = format!("{data}/{}", scn_file(s).0);
    std::fs::write(&path, bytes).map_err(|e| format!("{path}: {e}"))
}

/// Bytes the manifest costs the resident image: the entrance table (4 bytes a row) and a scene's chunk id and scalar rows (the
/// scene blobs are in scene chunks). The limit is a tripwire for the entrance table, which is the next thing to leave the image.
pub const RESIDENT_LIMIT: usize = 3072;

pub fn resident_bytes(tables: &[Table], scene_table_h: &str, entrance_table_h: &str, _data: &str) -> Result<usize, String> {
    let scenes = scenes_of(tables)?;
    let rows = entrance_rows_of(tables)?;
    let table = entrance_table(&scenes, &rows, &scene_enum_names(scene_table_h), &decomp_entrances(entrance_table_h))?;
    Ok(table.len() * 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = r#"
# comment
[[scene]]
const = "A"
name = "spot04"
id = 0x55
rooms = 3
class = "overworld"
kit = "forest"
bundle = "resident"
follow = true
music = ["Forest", 195, 60]
spawn_rooms = ["1:1"]
room_chunks = [3, 4, 5]
col_chunk = 6
spawns = "a.spawns"
env = "a.oenv"
scn = 310
navi_hints = "overworld"
map_area = 4

[[entrance]]
name = "X"
index = 0x209
scene = "A"
spawn = 1
fade = "white"
"#;

    #[test]
    fn parses_values_and_comments() {
        let t = parse_manifest(MINI).unwrap();
        let s = scenes_of(&t).unwrap();
        assert_eq!(s[0].room_chunks, vec![3, 4, 5]);
        assert_eq!(s[0].spawn_rooms, vec![(1, 1)]);
        assert_eq!(s[0].id, 0x55);
    }

    #[test]
    fn a_generic_interior_takes_its_background_after_its_scene_chunk() {
        let row = "[[scene]]\nconst = \"H\"\nname = \"kokiri_home4\"\nid = 0x28\nrooms = 1\nclass = \"overworld\"\nkit = \"interior\"\n\
            bundle = \"interior\"\nfollow = false\nmusic = [\"Forest\", 196, 31]\nnavi_hints = \"none\"\nmap_area = 4\nchunk_base = 317\n";
        let s = &scenes_of(&parse_manifest(row).unwrap()).unwrap()[0];
        // Room mesh, collision, transition actors, actor list, scene chunk, background.
        assert_eq!((s.room_chunks.clone(), s.col_chunk, s.trn_chunk, actor_list_chunk(s, 0), s.scn_chunk), (vec![317], 318, 319, 320, 321));
        assert_eq!(s.interior_chunks, vec![322, 318, 317]);
        assert_eq!(s.bgcam, "kokiri_home4_scene.bgcam");
        let files = pack_files(s);
        assert_eq!(files.last(), Some(&("rooms/kokiri_home4_room_0.bg".to_string(), 322)));
        assert!(scenes_of(&parse_manifest(&format!("{row}interior_chunks = [1, 2, 3]\n")).unwrap()).is_err());
    }

    #[test]
    fn scene_chunk_layout() {
        let bytes = scn_bytes(&[1; 12], &[2; 5], &[], &[], &[3; 4]).unwrap();
        assert_eq!(&bytes[..12], &[12, 0, 5, 0, 0, 0, 0, 0, 4, 0, 0, 0]);
        assert_eq!(bytes.len(), 12 + 12 + 8 + 4);
        assert_eq!(bytes[12 + 12], 2);
        assert_eq!(bytes[12 + 12 + 8], 3);
        assert!(scn_bytes(&[0; 2036], &[0; 12], &[], &[], &[]).is_err(), "a scene chunk is one sector");
    }

    #[test]
    fn room_behaviour_reads_the_type_environment_flags_and_echo() {
        // SCENE_CMD_ECHO_SETTINGS(3), SCENE_CMD_ROOM_BEHAVIOR(ROOM_TYPE_INDOORS, ROOM_ENV_UNK_STRETCH_2, false, true), SCENE_CMD_END.
        let mut room = vec![0x16, 0, 0, 0, 0, 0, 0, 3, 0x08, 2, 0, 0, 0, 0, 0x04, 5];
        room.extend_from_slice(&[0x14, 0, 0, 0, 0, 0, 0, 0, 0x08, 9, 0, 0, 0, 0, 0, 9]);
        assert_eq!(room_behaviour(&room), [2, 5, 2, 3]);
        room[14] = 0x01;
        assert_eq!(room_behaviour(&room)[2], 1);
        assert_eq!(room_behaviour(&[0x14, 0, 0, 0, 0, 0, 0, 0]), [0; 4]);
    }

    #[test]
    fn rejects_a_scene_without_a_scene_chunk() {
        let bad = MINI.replace("scn = 310\n", "");
        assert!(scenes_of(&parse_manifest(&bad).unwrap()).is_err());
    }

    #[test]
    fn navi_hints_is_required_and_checked() {
        assert_eq!(scenes_of(&parse_manifest(MINI).unwrap()).unwrap()[0].navi_hints, "overworld");
        assert!(scenes_of(&parse_manifest(&MINI.replace("navi_hints = \"overworld\"\n", "")).unwrap()).is_err());
        assert!(scenes_of(&parse_manifest(&MINI.replace("navi_hints = \"overworld\"", "navi_hints = \"field\"")).unwrap()).is_err());
    }

    #[test]
    fn rejects_a_resident_scene_without_collision() {
        let bad = MINI.replace("col_chunk = 6\n", "");
        assert!(scenes_of(&parse_manifest(&bad).unwrap()).is_err());
    }

    #[test]
    fn decomp_rows_parse() {
        let h = "/* 0x0CD */ DEFINE_ENTRANCE(ENTR_HYRULE_FIELD_0, SCENE_HYRULE_FIELD, 0, false, true, TRANS_TYPE_CIRCLE(TCA_NORMAL, TCC_BLACK, TCS_SLOW), TRANS_TYPE_FADE_WHITE)\n/* 0x0BB */ DEFINE_ENTRANCE(ENTR_LINKS_HOUSE_0, SCENE_LINKS_HOUSE, 2, false, true, TRANS_TYPE_FADE_BLACK_FAST, TRANS_TYPE_FADE_BLACK_FAST)";
        let d = decomp_entrances(h);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].index, d[0].spawn), (0xCD, 0));
        assert_eq!(d[1].fade, "TRANS_TYPE_FADE_BLACK_FAST");
    }

    /// The real manifest against the decomp checkout: the routing the port had before the manifest, row for row.
    #[test]
    fn manifest_reproduces_the_hand_written_routing() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (Ok(manifest), Ok(st), Ok(et)) = (
            std::fs::read_to_string(root.join("scenes/scenes.toml")),
            std::fs::read_to_string(root.join("third_party/oot/include/tables/scene_table.h")),
            std::fs::read_to_string(root.join("third_party/oot/include/tables/entrance_table.h")),
        ) else {
            return; // no decomp checkout: nothing to compare against
        };
        let tables = parse_manifest(&manifest).unwrap();
        let scenes = scenes_of(&tables).unwrap();
        let rows = entrance_rows_of(&tables).unwrap();
        let table = entrance_table(&scenes, &rows, &scene_enum_names(&st), &decomp_entrances(&et)).unwrap();
        let find = |i: u16| table.iter().find(|r| r.index == i).map(|r| (scenes[r.scene].konst.as_str(), r.spawn, r.fade));
        // scene_runtime::resolve before the manifest.
        assert_eq!(find(626), Some(("LinkHome", 1, "FastBlack")));
        assert_eq!(find(529), Some(("Kokiri", 3, "FastBlack")));
        assert_eq!(find(0x0c1), Some(("KokiriShop", 0, "FastBlack")));
        assert_eq!(find(0x266), Some(("Kokiri", 4, "FastBlack")));
        assert_eq!(find(0x000), Some(("DekuTree", 0, "Black")));
        assert_eq!(find(0x209), Some(("Kokiri", 1, "White")));
        assert_eq!(find(0x40f), Some(("DekuBoss", 0, "Black")));
        assert_eq!(find(0x252), Some(("DekuTree", 1, "Black")));
        // scene_runtime::respawn before the manifest (scene and spawn; its fade is always black).
        for (i, scene, spawn) in [
            (0x0ee, "Kokiri", 0),
            (0x0ef, "Kokiri", 0),
            (0x0f0, "Kokiri", 0),
            (0x0f1, "Kokiri", 0),
            (0x211, "Kokiri", 3),
            (0x266, "Kokiri", 4),
            (0x000, "DekuTree", 0),
            (0x40f, "DekuBoss", 0),
            (0x252, "DekuTree", 1),
            (0x0c1, "KokiriShop", 0),
            (0x272, "LinkHome", 1),
            (0x0bb, "LinkHome", 0),
        ] {
            let got = find(i).unwrap_or_else(|| panic!("entrance {i:#x} missing"));
            assert_eq!((got.0, got.1), (scene, spawn), "entrance {i:#x}");
        }
        // Rows the hand-written respawn did not know are new (the Deku Tree's exit 0x209 now continues too).
        assert!(generate(&tables, &st, &et).unwrap().contains("pub const KOKIRI_FROM_WARP"));
        assert!(!table.iter().any(|r| r.index == 0x0ee && r.spawn != 0), "the blue warp is a route, not a table row");
    }

    /// Every manifest scene's `restrictions` is its `sRestrictionFlags` row in the decomp (none when the table leaves it out).
    #[test]
    fn restrictions_match_the_decomp() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (Ok(manifest), Ok(st), Ok(param)) = (
            std::fs::read_to_string(root.join("scenes/scenes.toml")),
            std::fs::read_to_string(root.join("third_party/oot/include/tables/scene_table.h")),
            std::fs::read_to_string(root.join("third_party/oot/src/code/z_parameter.c")),
        ) else {
            return;
        };
        let rows: Vec<(String, [u8; 3])> = param
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.trim().strip_prefix("{ SCENE_")?.strip_suffix("},")?.split(',').map(str::trim).collect();
                let hex = |v: &str| u8::from_str_radix(v.trim_start_matches("0x"), 16).ok();
                Some((format!("SCENE_{}", f[0]), [hex(f[1])?, hex(f[2])?, hex(f[3])?]))
            })
            .collect();
        assert!(rows.len() > 40, "sRestrictionFlags parsed {} rows", rows.len());
        let names = scene_enum_names(&st);
        for s in scenes_of(&parse_manifest(&manifest).unwrap()).unwrap() {
            let name = &names[&s.id];
            let want = rows.iter().find(|(n, _)| n == name).map_or([0; 3], |r| r.1);
            assert_eq!(s.restrictions, want, "{} ({name})", s.konst);
        }
    }
}

/// Solve the augmented system `m` (n rows of n+1) by Gaussian elimination with partial pivoting.
fn solve(mut m: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let d = m.len();
    for c in 0..d {
        let p = (c..d).max_by(|x, y| m[*x][c].abs().total_cmp(&m[*y][c].abs()))?;
        if m[p][c].abs() < 1e-12 {
            return None;
        }
        m.swap(c, p);
        let pivot = m[c].clone();
        for (r, row) in m.iter_mut().enumerate() {
            if r != c {
                let f = row[c] / pivot[c];
                for (cell, pv) in row.iter_mut().zip(&pivot).skip(c) {
                    *cell -= f * pv;
                }
            }
        }
    }
    Some((0..d).map(|i| m[i][d] / m[i][i]).collect())
}
