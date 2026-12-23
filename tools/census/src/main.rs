mod assets;
mod identity;
const COMPILED_SOURCE: &str = env!("CENSUS_COMPILED_SOURCE_FNV64");

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process,
};
type Res<T> = Result<T, String>;
fn read(p: &Path) -> Res<String> {
    fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}
fn u16b(b: &[u8], p: usize) -> Res<u16> {
    let s = b.get(p..p + 2).ok_or("truncated u16")?;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}
fn u32b(b: &[u8], p: usize) -> Res<u32> {
    let s = b.get(p..p + 4).ok_or("truncated u32")?;
    Ok(u32::from_be_bytes(s.try_into().unwrap()))
}
fn yaz(b: &[u8]) -> Res<Vec<u8>> {
    if b.get(..4) != Some(b"Yaz0") {
        return Err("invalid Yaz0 magic".into());
    }
    let size = u32b(b, 4)? as usize;
    if size > 64 * 1024 * 1024 {
        return Err("oversized Yaz0".into());
    }
    let (mut out, mut p, mut mask, mut group) = (Vec::new(), 16, 0u8, 0u8);
    while out.len() < size {
        if mask == 0 {
            group = *b.get(p).ok_or("truncated Yaz0 group")?;
            p += 1;
            mask = 128
        }
        if group & mask != 0 {
            out.push(*b.get(p).ok_or("truncated Yaz0 literal")?);
            p += 1
        } else {
            let v = u16b(b, p)?;
            p += 2;
            let dist = (v & 4095) as usize + 1;
            let mut n = (v >> 12) as usize;
            if n == 0 {
                n = *b.get(p).ok_or("truncated Yaz0 length")? as usize + 18;
                p += 1
            } else {
                n += 2
            }
            if dist > out.len() || out.len() + n > size {
                return Err("invalid Yaz0 backreference".into());
            }
            for _ in 0..n {
                out.push(out[out.len() - dist])
            }
        }
        mask >>= 1
    }
    Ok(out)
}
struct Dma {
    name: String,
    start: u32,
    end: u32,
    physical: u32,
    physical_end: u32,
}
struct Rom {
    bytes: Vec<u8>,
    dma: Vec<Dma>,
    boundaries: BTreeMap<String, BTreeSet<usize>>,
    original_decoders_valid: bool,
}
impl Rom {
    fn load(path: &Path, csv: &Path) -> Res<Self> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let checksum = process::Command::new("/sbin/md5")
            .arg("-q")
            .arg(path)
            .output()
            .map_err(|e| format!("ROM identity check unavailable: {e}"))?;
        if !checksum.status.success() {
            return Err("ROM identity check failed".into());
        }
        let checksum = String::from_utf8_lossy(&checksum.stdout).trim().to_owned();
        let mut expected = BTreeSet::new();
        for name in [
            "checksum-JP-compressed.md5",
            "checksum-JP.md5",
            "checksum-US-compressed.md5",
            "checksum-US.md5",
        ] {
            expected.insert(
                read(&csv.parent().ok_or("segments parent")?.join(name))?
                    .split_whitespace()
                    .next()
                    .ok_or("checksum empty")?
                    .to_owned(),
            );
        }
        if !expected.contains(&checksum) {
            return Err("ROM does not match zeldaret NTSC 1.2 checksums".into());
        }
        if u32b(&bytes, 0)? != 0x80371240 {
            return Err("requires big-endian .z64 ROM".into());
        }
        if bytes.get(0x3f) != Some(&2) {
            return Err("only NTSC 1.2 revision supported; extraction refused".into());
        }
        let names: Vec<_> = read(csv)?
            .lines()
            .skip(1)
            .map(|l| l.split(',').next().unwrap().to_owned())
            .collect();
        let mut dma = Vec::new();
        for (i, name) in names.into_iter().enumerate() {
            let p = 0x7960 + i * 16;
            let end = u32b(&bytes, p + 4)?;
            if end == 0 {
                break;
            }
            let start = u32b(&bytes, p)?;
            if end < start {
                return Err("invalid DMA range".into());
            }
            dma.push(Dma {
                name,
                start,
                end,
                physical: u32b(&bytes, p + 8)?,
                physical_end: u32b(&bytes, p + 12)?,
            });
        }
        if dma.len() < 100 {
            return Err("implausible DMA table".into());
        }
        Ok(Self {
            bytes,
            dma,
            boundaries: BTreeMap::new(),
            original_decoders_valid: false,
        })
    }
    fn file(&self, name: &str) -> Res<Vec<u8>> {
        let d = self
            .dma
            .iter()
            .find(|d| d.name == name)
            .ok_or_else(|| format!("no DMA file {name}"))?;
        if d.physical == u32::MAX {
            return Err(format!("deleted DMA {name}"));
        }
        let end = if d.physical_end == 0 {
            d.physical
                .checked_add(d.end - d.start)
                .ok_or("DMA overflow")?
        } else {
            d.physical_end
        };
        let b = self
            .bytes
            .get(d.physical as usize..end as usize)
            .ok_or("DMA outside ROM")?;
        if d.physical_end == 0 {
            Ok(b.to_vec())
        } else {
            yaz(b)
        }
    }
    fn name(&self, start: u32, end: u32) -> Res<String> {
        self.dma
            .iter()
            .find(|d| d.start == start && d.end == end)
            .map(|d| d.name.clone())
            .ok_or_else(|| format!("unresolved room DMA {start:08x}..{end:08x}"))
    }
}
#[derive(Clone)]
struct Row {
    id: String,
    category: String,
    name: String,
    original: String,
    package: String,
    status: String,
    implementation: String,
    journey: String,
    progression_role: String,
    progression_priority: u8,
    progression_evidence: String,
}
fn row(rows: &mut BTreeMap<String, Row>, cat: &str, id: String, name: String, original: String) {
    let package = match cat {
        "scene" | "room" => "WP-04",
        "actor" => "WP-03/WP-07/WP-08",
        "message" => "WP-05",
        "item" | "equipment" | "song" | "quest_item" => "WP-05/WP-06",
        "save_flag" => "WP-03",
        "cutscene" => "WP-10",
        "minigame" => "WP-11+",
        _ => "WP-11+",
    };
    let r = Row {
        id: id.clone(),
        category: cat.into(),
        name,
        original,
        package: package.into(),
        status: "unresolved".into(),
        implementation: "No reviewed implementation evidence".into(),
        journey: "no: no current assertion receipt".into(),
        progression_role: "unknown".into(),
        progression_priority: 50,
        progression_evidence: "Original progression use has not yet been reviewed".into(),
    };
    if let Some(old) = rows.get_mut(&id) {
        if !old.original.contains(&r.original) {
            old.original.push_str("; ");
            old.original.push_str(&r.original)
        }
    } else {
        rows.insert(id, r);
    }
}
fn args(line: &str, marker: &str) -> Option<Vec<String>> {
    let p = line.find(marker)? + marker.len();
    Some(
        line[p..]
            .split(')')
            .next()?
            .split(',')
            .map(|s| s.trim().to_owned())
            .collect(),
    )
}
fn hex_comment(line: &str) -> Option<u16> {
    let s = line.split("0x").nth(1)?.split_whitespace().next()?;
    u16::from_str_radix(s, 16).ok()
}
fn offset(addr: u32, seg: u8, b: &[u8], len: usize) -> Res<usize> {
    if addr >> 24 != seg as u32 {
        return Err(format!("wrong segment {addr:08x}, expected {seg}"));
    }
    let p = (addr & 0xffffff) as usize;
    if p.checked_add(len).filter(|e| *e <= b.len()).is_none() {
        return Err("header pointer outside DMA file".into());
    }
    Ok(p)
}
fn spawned_skulltula_params(actor: u16, params: u16, rot_z: u16) -> Option<(u16, &'static str)> {
    match actor {
        0x01cf => Some((
            params | 0x8000,
            "src/overlays/actors/ovl_Obj_Makekinsuta/z_obj_makekinsuta.c:54-55",
        )),
        0x01a0 if params & 0x8000 == 0 => Some((
            params | 0x8000,
            "src/overlays/actors/ovl_Obj_Kibako2/z_obj_kibako2.c:172-174",
        )),
        0x0077 if params & 255 <= 10 && rot_z != 0 => Some((
            (((rot_z << 8) | (params >> 8)) & 0x1fff) | 0xe000,
            "src/overlays/actors/ovl_En_Wood02/z_en_wood02.c:187-197,344-364",
        )),
        _ => None,
    }
}
fn placed_skulltula_flags(actor: u16, mut params: u16) -> Res<Vec<(u16, u8)>> {
    if !matches!(actor, 0x0095 | 0x019c) || params & 255 == 0 {
        return Ok(Vec::new());
    }
    if actor == 0x0095 {
        if params & 0x8000 != 0 {
            let kind = ((params.wrapping_sub(0x8000) >> 13) & 7) + 1;
            params = (params & 0x1fff) | (kind << 13);
        }
        if (params >> 13) & 7 > 0 {
            let group = ((params >> 8) & 31).wrapping_sub(1);
            params = (params & !(31 << 8)) | (group << 8);
        }
    }
    let group = (params >> 8) & 31;
    if group >= 24 {
        return Err(format!(
            "skulltula group {group} outside original gsFlags[6]"
        ));
    }
    Ok((0..8)
        .filter(|bit| params & (1 << bit) != 0)
        .map(|bit| (group, bit))
        .collect())
}
fn reconcile_skulltula_masks(
    decomp: &Path,
    rows: &mut BTreeMap<String, Row>,
    issues: &mut BTreeSet<String>,
) -> Res<()> {
    let relative = "src/overlays/misc/ovl_kaleido_scope/z_kaleido_scope.c";
    let source = without_comments_and_strings(&read(&decomp.join(relative))?);
    let start = source
        .find("u8 gAreaGsFlags[]")
        .ok_or("gold-token completion mask missing")?;
    let start = start
        + source[start..]
            .find('{')
            .ok_or("gold-token mask body missing")?
        + 1;
    let end = start
        + source[start..]
            .find('}')
            .ok_or("gold-token mask body truncated")?;
    let mut expected = BTreeSet::new();
    let mut offset = start;
    for (group, piece) in source[start..end]
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .enumerate()
    {
        let mask = literal_u16(piece).ok_or("gold-token mask contains nonliteral value")?;
        if group >= 24 || mask > 255 {
            return Err("gold-token mask exceeds original packed storage".into());
        }
        let line = source[..offset].bytes().filter(|b| *b == b'\n').count() + 1;
        for bit in 0..8 {
            if mask & (1 << bit) != 0 {
                let id = format!("save_flag:GS:{group}:{bit}");
                expected.insert(id.clone());
                row(rows, "save_flag", id, format!("Gold skulltula group{group} bit{bit}"), format!("decomp:{relative}:{line}:gAreaGsFlags[{group}] completion mask bit{bit}; retail map comparison:1947-1949 and z_kaleido_map.c:321"));
            }
        }
        offset += piece.len() + 1;
    }
    let unmatched: Vec<_> = rows
        .values()
        .filter(|row| {
            row.id.starts_with("save_flag:GS:")
                && (!expected.contains(&row.id) || !row.original.contains("ROM:"))
        })
        .map(|row| row.id.clone())
        .collect();
    if !unmatched.is_empty() {
        issues.insert(format!("Gold-token original completion masks and decoded spawn placements disagree for {} identities: {:?}", unmatched.len(), unmatched));
    }
    Ok(())
}
fn placed_switch_flag(actor: u16, params: u16) -> Option<(u16, &'static str)> {
    match actor {
        0x012a => Some((
            (params >> 8) & 63,
            "src/overlays/actors/ovl_Obj_Switch/z_obj_switch.h:9;z_obj_switch.c:265-269",
        )),
        0x0009 if (params >> 7) & 7 == 1 => Some((
            params & 63,
            "src/overlays/actors/ovl_En_Door/z_en_door.h:32;z_en_door.c:205-208",
        )),
        0x002e if matches!((params >> 6) & 15, 2 | 5 | 7 | 11) => Some((
            params & 63,
            "src/overlays/actors/ovl_Door_Shutter/z_door_shutter.h:23-38;z_door_shutter.c:404-417,470-473,610-621",
        )),
        _ => None,
    }
}
fn placed_room_clear(
    actor: u16,
    params: u16,
    room: Option<u8>,
    transition_sides: Option<[i8; 2]>,
) -> Res<Option<(u8, &'static str)>> {
    let (value, source) = match actor {
        0x000a if matches!(params >> 12, 1 | 7) => (
            room.ok_or("room-clear chest lacks an original room-list ordinal")?,
            "src/overlays/actors/ovl_En_Box/z_en_box.h:25-32;z_en_box.c:157-165,364-365;src/code/z_actor.c:3300",
        ),
        0x002e if matches!((params >> 6) & 15, 1 | 7) => {
            let sides = transition_sides.ok_or("room-clear shutter lacks original transition sides")?;
            if sides.iter().any(|side| *side < -1 || *side >= 32) {
                return Err("room-clear transition side outside original clear-flag range".into());
            }
            // SetupDoor swaps type7 to clear on side0. Type1 retains its clear
            // behavior on side1; the other side becomes an ordinary shutter.
            let side = if (params >> 6) & 15 == 7 { 0 } else { 1 };
            if sides[side] == -1 { return Ok(None); }
            (sides[side] as u8, "src/overlays/actors/ovl_Door_Shutter/z_door_shutter.c:379-411,586-587,830-833;src/code/z_actor.c:722-751")
        }
        _ => return Ok(None),
    };
    if value >= 32 {
        return Err("room-clear ordinal outside original clear-flag range".into());
    }
    Ok(Some((value, source)))
}
fn placed_chest_switch(params: u16, rot_z: u16) -> Res<Option<u16>> {
    if !matches!(params >> 12, 3 | 8 | 11) {
        return Ok(None);
    }
    // EnBox.switchFlag is u8; the signed rotation assignment truncates first.
    let value = u16::from(rot_z as u8);
    if value >= 64 {
        return Err(format!(
            "chest switch flag out of range after u8 assignment: {value}"
        ));
    }
    Ok(Some(value))
}
fn placed_collectible_flag(
    actor: u16,
    params: u16,
    rot_x: i16,
    rot_z: u16,
) -> Option<(u16, &'static str)> {
    let decoded = match actor {
        0x0015 => ((params >> 8) & 63, "src/code/z_en_item00.c:404-408"),
        0x0110 if (params & 31) < 0x1a => (
            (params >> 8) & 63,
            "src/overlays/actors/ovl_Obj_Kibako/z_obj_kibako.c:81-83",
        ),
        0x011d if params >> 6 < 0x1a => (
            params & 63,
            "src/overlays/actors/ovl_En_Tubo_Trap/z_en_tubo_trap.c:88-91",
        ),
        0x019e if params & 31 == 6 => (
            (params >> 8) & 63,
            "src/overlays/actors/ovl_Obj_Comb/z_obj_comb.c:147-153",
        ),
        0x01a0 if (0..0x1a).contains(&rot_x) => (
            rot_z & 63,
            "src/overlays/actors/ovl_Obj_Kibako2/z_obj_kibako2.c:119-140",
        ),
        0x015c => (
            params & 63,
            "src/overlays/actors/ovl_Bg_Spot18_Basket/z_bg_spot18_basket.c:411-418",
        ),
        _ => return None,
    };
    // Original Flags_SetCollectible does not set zero; flags32..63 use the
    // transient collect bank rather than saved scene collectible bits.
    (decoded.0 != 0).then_some(decoded)
}
fn headers(
    rom: &Rom,
    file: &str,
    scene: &str,
    actors: &BTreeMap<u16, String>,
    rows: &mut BTreeMap<String, Row>,
    issues: &mut BTreeSet<String>,
) -> Res<()> {
    headers_in_room(rom, file, scene, actors, rows, issues, None)
}
fn headers_in_room(
    rom: &Rom,
    file: &str,
    scene: &str,
    actors: &BTreeMap<u16, String>,
    rows: &mut BTreeMap<String, Row>,
    issues: &mut BTreeSet<String>,
    room_index: Option<u8>,
) -> Res<()> {
    let b = rom.file(file)?;
    let seg = if file.ends_with("_scene") { 2 } else { 3 };
    let mut pending = vec![0usize];
    let mut seen = BTreeSet::new();
    let mut boundaries = rom.boundaries.get(file).cloned().unwrap_or_default();
    boundaries.insert(b.len());
    while let Some(base) = pending.pop() {
        if !seen.insert(base) {
            continue;
        }
        boundaries.insert(base);
        // Scan the whole command block first: alternate headers commonly precede
        // the lists that bound their pointer array in the same header.
        for i in 0..256 {
            let p = base + i * 8;
            let cmd = *b.get(p).ok_or("unterminated header")?;
            let addr = u32b(&b, p + 4)?;
            if cmd == 0x14 {
                boundaries.insert(p + 8);
                break;
            }
            if matches!(
                cmd,
                0x00 | 0x01
                    | 0x03
                    | 0x04
                    | 0x06
                    | 0x0a
                    | 0x0b
                    | 0x0c
                    | 0x0d
                    | 0x0e
                    | 0x0f
                    | 0x13
                    | 0x17
                    | 0x18
            ) && addr != 0
                && addr >> 24 == seg as u32
            {
                boundaries.insert(offset(addr, seg, &b, 1)?);
            }
        }
        let mut ended = false;
        for i in 0..256 {
            let p = base + i * 8;
            let cmd = *b.get(p).ok_or("unterminated header")?;
            let n = *b.get(p + 1).ok_or("truncated header")? as usize;
            let addr = u32b(&b, p + 4)?;
            let loc = format!("ROM:{file}:header@0x{base:x}:command@0x{p:x}");
            match cmd {
                0x14 => {
                    ended = true;
                    break;
                }
                0x01 | 0x00 | 0x0e => {
                    let stride = 16;
                    let q = offset(addr, seg, &b, n * stride)?;
                    for j in 0..n {
                        let at = q + j * stride;
                        let actor_offset = if cmd == 0x0e { 4 } else { 0 };
                        let raw_actor = u16b(&b, at + actor_offset)?;
                        let actor = if cmd == 0x0e {
                            raw_actor & 0x1fff
                        } else {
                            raw_actor
                        };
                        let name = actors
                            .get(&actor)
                            .cloned()
                            .unwrap_or_else(|| format!("UNKNOWN_ACTOR_{actor:04x}"));
                        if matches!(cmd, 0x01 | 0x0e) && rom.original_decoders_valid {
                            let params = u16b(&b, at + 14)?;
                            let spawned = if cmd == 0x01 {
                                spawned_skulltula_params(actor, params, u16b(&b, at + 12)?)
                            } else {
                                None
                            };
                            let (flag_actor, flag_params, spawn_source) = spawned
                                .map(|(value, source)| (0x0095, value, source))
                                .unwrap_or((actor, params, "direct placement"));
                            match placed_skulltula_flags(flag_actor, flag_params) {
                                Ok(flags) => {
                                    for (group, bit) in flags {
                                        row(rows, "save_flag", format!("save_flag:GS:{group}:{bit}"), format!("Gold skulltula group{group} bit{bit}"), format!("{loc}:actor[{j}]@0x{at:x}:params=0x{params:04x}:spawn-params=0x{flag_params:04x}; {spawn_source}; decomp:src/overlays/actors/ovl_En_Sw/z_en_sw.c:254-268;src/overlays/actors/ovl_En_Si/z_en_si.c:139;include/save.h:495-498"));
                                    }
                                }
                                Err(error) => {
                                    issues.insert(format!("{loc}:actor[{j}]:{error}"));
                                }
                            }
                            if let Some((value, decoder)) = placed_switch_flag(actor, params) {
                                let kind = if value < 32 { "switch" } else { "temp_switch" };
                                row(rows, "save_flag", format!("save_flag:{scene}:{kind}:{value}"), format!("{scene} used {kind} flag {value}"), format!("{loc}:actor[{j}]@0x{at:x}:params=0x{params:04x}; decomp:{decoder}"));
                            }
                            let sides = if cmd == 0x0e {
                                Some([b[at] as i8, b[at + 2] as i8])
                            } else {
                                None
                            };
                            match placed_room_clear(actor, params, room_index, sides) {
                                Ok(Some((value, source))) => {
                                    for kind in ["clear", "temp_clear"] {
                                        row(rows, "save_flag", format!("save_flag:{scene}:{kind}:{value}"), format!("{scene} used {kind} room flag {value}"), format!("{loc}:actor[{j}]@0x{at:x}:params=0x{params:04x}:room-list-ordinal={room_index:?}:transition-sides={sides:?}; decomp:{source}"));
                                    }
                                }
                                Ok(None) => {}
                                Err(error) => {
                                    issues.insert(format!("{loc}:actor[{j}]:{error}"));
                                }
                            }
                        }
                        if cmd == 0x01 && rom.original_decoders_valid {
                            let params = u16b(&b, at + 14)?;
                            let flag = if actor == 0x000a {
                                Some((
                                    "chest",
                                    params & 31,
                                    "src/overlays/actors/ovl_En_Box/z_en_box.h:12",
                                ))
                            } else {
                                placed_collectible_flag(
                                    actor,
                                    params,
                                    u16b(&b, at + 8)? as i16,
                                    u16b(&b, at + 12)?,
                                )
                                .map(|(value, decoder)| {
                                    (
                                        if value < 32 {
                                            "collectible"
                                        } else {
                                            "temp_collectible"
                                        },
                                        value,
                                        decoder,
                                    )
                                })
                            };
                            if let Some((kind, value, decoder)) = flag {
                                row(rows, "save_flag", format!("save_flag:{scene}:{kind}:{value}"), format!("{scene} used {kind} flag {value}"), format!("ROM:{file}:actor[{j}]@0x{at:x}:params=0x{params:04x}; decomp:{decoder}"));
                            }
                            if actor == 0x000a {
                                match placed_chest_switch(params, u16b(&b, at + 12)?) {
                                    Ok(Some(value)) => {
                                        let kind =
                                            if value < 32 { "switch" } else { "temp_switch" };
                                        row(rows, "save_flag", format!("save_flag:{scene}:{kind}:{value}"), format!("{scene} used {kind} flag {value}"), format!("ROM:{file}:actor[{j}]@0x{at:x}:rotZ=0x{:04x}:u8-switchFlag={value}; decomp:src/overlays/actors/ovl_En_Box/z_en_box.c:136;z_en_box.h:50",u16b(&b,at+12)?));
                                    }
                                    Ok(None) => {}
                                    Err(error) => {
                                        issues.insert(format!("{file}:actor[{j}]:{error}"));
                                    }
                                }
                            }
                        }
                        if !actors.contains_key(&actor) {
                            issues.insert(format!("unknown actor {actor:04x} at {loc}"));
                        }
                        row(
                            rows,
                            "actor",
                            format!("actor:{scene}:{actor:04x}"),
                            name,
                            format!(
                                "ROM:{file}:header@0x{base:x}:{}[{}]@0x{at:x}:params=0x{:04x}",
                                if cmd == 0x0e {
                                    "transition_actor"
                                } else if cmd == 0 {
                                    "spawn"
                                } else {
                                    "actor"
                                },
                                j,
                                u16b(&b, at + 14)?
                            ),
                        );
                    }
                }
                0x04 => {
                    if seg != 2 {
                        return Err("room header contains scene-only room-list command".into());
                    }
                    let q = offset(addr, seg, &b, n * 8)?;
                    for j in 0..n {
                        let room = rom.name(u32b(&b, q + j * 8)?, u32b(&b, q + j * 8 + 4)?)?;
                        if !room.contains("_room_") {
                            return Err("room-list entry does not name a room DMA file".into());
                        }
                        row(
                            rows,
                            "room",
                            format!("room:{scene}:{room}"),
                            room.clone(),
                            format!("{loc}:room[{j}]"),
                        );
                        headers_in_room(rom, &room, scene, actors, rows, issues, Some(j as u8))?;
                    }
                }
                0x17 => {
                    if addr != 0 {
                        let q = offset(addr, seg, &b, 4)?;
                        row(
                            rows,
                            "cutscene",
                            format!("cutscene:rom:{file}:{q:x}"),
                            format!("{file} cutscene @0x{q:x}"),
                            loc,
                        );
                    }
                }
                0x18 => {
                    if addr != 0 {
                        let q = offset(addr, seg, &b, 12)?;
                        let mut limit =
                            boundaries.range(q + 1..).next().copied().unwrap_or(b.len());
                        if limit < q + 12 {
                            return Err(
                                "alternate header array overlaps a declared resource".into()
                            );
                        }
                        let mut j = 0;
                        while q + j * 4 + 4 <= limit {
                            let alt = u32b(&b, q + j * 4)?;
                            if alt != 0 {
                                if alt >> 24 != seg as u32 {
                                    if j < 3 {
                                        return Err("invalid mandatory alternate header".into());
                                    }
                                    break;
                                }
                                let target = offset(alt, seg, &b, 8)?;
                                if target > q && target < limit {
                                    limit = target;
                                }
                                if q + j * 4 + 4 > limit || limit < q + 12 {
                                    return Err(
                                        "alternate header array overlaps a header target".into()
                                    );
                                }
                                if !plausible_header(&b, target) {
                                    if j < 3 {
                                        return Err(
                                            "invalid alternate header command sequence".into()
                                        );
                                    }
                                    break;
                                }
                                pending.push(target);
                            }
                            j += 1;
                        }
                        let house =
                            house_consumed_extent(rom.original_decoders_valid, file, q, limit, j);
                        let normal =
                            normal_consumed_extent(rom.original_decoders_valid, file, q, limit, j);
                        let ganon =
                            ganon_consumed_extent(rom.original_decoders_valid, file, q, limit, j);
                        if house || normal || ganon {
                            let id = if file.ends_with("_scene") {
                                format!("scene:{scene}")
                            } else {
                                format!("room:{scene}:{file}")
                            };
                            if let Some(entry) = rows.get_mut(&id) {
                                if house {
                                    entry.original.push_str("; native consumed alternate extent: five slots, bounded by the next resource; normal age/time selection z_play.c:378-386 supports layers1..3 (slots0..2); z_demo.c:704-709 selects House CS_INDEX_0, layer4/slot3; retail new-save z_sram.c:860-863 selects ENTR_LINKS_HOUSE_0=0xBB and CS_INDEX_1, z_play.c:375-407 computes layer4+(1&15)=5 and entrance0xBB+5=0xC0, entrance_table.h:253 keeps House spawn0, z_scene.c:467 consumes slot5-1=4. This proves consumed extent, not an independently recovered array declaration or full journey reachability");
                                } else if normal {
                                    entry.original.push_str("; native consumed alternate extent: three slots, bounded by the next resource; normal age/time selection z_play.c:378-386 supports layers1..3, z_scene.c:467 indexes layer-1=0..2. entrance_table.h:175-178 keeps Guard House scene/spawn0 for base0x7E+layers0..3; lines302-305 keep Zora River scene/spawn0 for base0xEA+layers0..3. This proves consumed extent, not an independently recovered array declaration or full journey reachability");
                                } else {
                                    entry.original.push_str("; native consumed alternate extent: four slots, bounded by the next resource; normal layers1..3 support slots0..2. Retail conditional trigger z_demo.c:2446-2450 tests EVENTCHKINF_C7 and SCENE_GANON_BOSS, sets entrance0x517 and CS_INDEX_0; z_play.c:375-407 computes layer4+(0&15)=4 and entrance0x517+4=0x51B; entrance_table.h:1620-1624 keeps Ganon boss scene/spawn0; z_scene.c:467 consumes slot4-1=3. This proves consumed extent, not an independently recovered array declaration or full journey reachability");
                                }
                            }
                        } else {
                            issues.insert(format!("{file}: alternate array@0x{q:x} traversed {j} slots within resource/header bound@0x{limit:x}; exact array length remains inferred, requires original relocation/array-length proof"));
                        }
                    }
                }
                0x00..=0x19 => {}
                _ => return Err(format!("unknown scene command 0x{cmd:02x} at {loc}")),
            }
        }
        if !ended {
            return Err(format!("{file}: header did not terminate"));
        }
    }
    Ok(())
}

fn house_consumed_extent(
    reviewed: bool,
    file: &str,
    start: usize,
    end: usize,
    slots: usize,
) -> bool {
    reviewed
        && slots == 5
        && matches!(
            (file, start, end),
            ("link_home_scene", 0x60, 0x74) | ("link_home_room_0", 0x48, 0x5c)
        )
}

fn normal_consumed_extent(
    reviewed: bool,
    file: &str,
    start: usize,
    end: usize,
    slots: usize,
) -> bool {
    reviewed
        && slots == 3
        && matches!(
            (file, start, end),
            ("miharigoya_scene", 0x68, 0x74)
                | ("miharigoya_room_0", 0x48, 0x54)
                | ("spot03_scene", 0x70, 0x7c)
                | ("spot03_room_0", 0x48, 0x54)
                | ("spot03_room_1", 0x48, 0x54)
        )
}

fn ganon_consumed_extent(
    reviewed: bool,
    file: &str,
    start: usize,
    end: usize,
    slots: usize,
) -> bool {
    reviewed
        && slots == 4
        && matches!(
            (file, start, end),
            ("ganon_demo_scene", 0x58, 0x68) | ("ganon_demo_room_0", 0x48, 0x58)
        )
}
fn plausible_header(b: &[u8], base: usize) -> bool {
    for i in 0..64 {
        let p = base + i * 8;
        let Some(cmd) = b.get(p) else {
            return false;
        };
        if *cmd == 0x14 {
            return true;
        }
        if *cmd > 0x19 || b.get(p + 8).is_none() {
            return false;
        }
    }
    false
}
fn minigame_signals(source: &str) -> Vec<(usize, &'static str)> {
    let patterns = [
        "minigame",
        "Minigame",
        "MINI_GAME",
        "MemoryGame",
        "HorseGame",
        "HIGH_SCORE(",
        "Interface_SetTimer(",
        "Interface_SetSubTimer(",
        "timerState",
        "timer2State",
        "Actor_OfferGetItem(",
        "Actor_OfferGetItemNearby(",
        "Rupees_ChangeBy(",
        "Item_DropCollectible(",
        "ocarinaMode",
        "shootingGalleryStatus",
    ];
    source
        .lines()
        .enumerate()
        .flat_map(|(line, text)| {
            patterns
                .into_iter()
                .filter(move |pattern| text.contains(pattern))
                .map(move |pattern| (line + 1, pattern))
        })
        .collect()
}
fn minigame_candidates(decomp: &Path) -> Res<Vec<(String, u64, String)>> {
    let mut sources = Vec::new();
    files(&decomp.join("src/overlays/actors"), &mut sources)?;
    sources.sort();
    let mut candidates = Vec::new();
    for source in sources {
        if source.extension().and_then(|e| e.to_str()) != Some("c") {
            continue;
        }
        let content = read(&source)?;
        let signals = minigame_signals(&content);
        if !signals.is_empty() {
            let locations = signals
                .into_iter()
                .map(|(line, signal)| format!("{line}:{signal}"))
                .collect::<Vec<_>>()
                .join("; ");
            candidates.push((
                source.strip_prefix(decomp).unwrap().display().to_string(),
                fnv(content.as_bytes()),
                locations,
            ));
        }
    }
    Ok(candidates)
}
fn review_minigame_candidates(
    decomp: &Path,
    ledger: &Path,
    issues: &mut BTreeSet<String>,
    rows: &mut BTreeMap<String, Row>,
    audit: &mut Vec<String>,
) -> Res<()> {
    let text = read(ledger)?;
    let original_tree = format!("{:016x}", source_tree(decomp)?);
    let original_review_valid = text
        .lines()
        .find_map(|line| line.strip_prefix("# original-source-tree-fnv64="))
        == Some(original_tree.as_str());
    if !original_review_valid {
        issues.insert("Minigame original source tree changed; header/caller/game classification review must be refreshed".into());
    }
    let mut reviewed = BTreeMap::new();
    for line in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let cells: Vec<_> = line.split('\t').collect();
        if cells.len() != 6
            || !matches!(cells[2], "game" | "participant" | "non_game")
            || cells[5].is_empty()
        {
            return Err("invalid minigame discovery ledger".into());
        }
        if reviewed
            .insert(cells[0], (cells[1], cells[2], cells[3], cells[4], cells[5]))
            .is_some()
        {
            return Err("duplicate minigame source review".into());
        }
    }
    let candidates = minigame_candidates(decomp)?;
    let mut unresolved = 0;
    let mut participants = Vec::new();
    for (path, hash, signals) in &candidates {
        match reviewed.remove(path.as_str()) {
            Some((expected, class, ids, name, reason))
                if original_review_valid && expected == format!("{hash:016x}") =>
            {
                if class == "game" {
                    if !ids.starts_with("minigame:")
                        || ids.contains(',')
                        || name.is_empty()
                        || name == "-"
                    {
                        return Err("invalid original minigame identity".into());
                    }
                    row(rows, "minigame", ids.into(), name.into(), format!("{path}: entrypoints {signals}; original-source FNV64 {hash:016x}; {reason}"));
                } else if class == "participant" {
                    participants.push((path.clone(), ids.to_string()));
                }
                audit.push(format!("{{\"source\":{},\"fnv64\":{},\"entrypoints\":{},\"classification\":{},\"game_ids\":{},\"name\":{},\"reason\":{}}}", json(path), json(&format!("{hash:016x}")), json(signals), json(class), json(ids), json(name), json(reason)));
            }
            _ => {
                unresolved += 1;
                issues.insert(format!("Minigame source candidate {path}: full-source review missing/stale; entrypoints {signals}"));
            }
        }
    }
    for (path, ids) in participants {
        for id in ids.split(',') {
            if !rows.contains_key(id) {
                issues.insert(format!(
                    "Minigame participant {path}: referenced game {id} is not inventoried"
                ));
            }
        }
    }
    for path in reviewed.keys() {
        issues.insert(format!(
            "Minigame source review {path}: no longer discovered; review scope changed"
        ));
    }
    issues.insert(format!("Minigame discovery: {} actor source candidates scanned for game, timer, score and reward entrypoints; {} source classifications unresolved; semantic games outside these signals remain unproven", candidates.len(), unresolved));
    Ok(())
}
fn files(dir: &Path, out: &mut Vec<PathBuf>) -> Res<()> {
    for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.is_dir() {
            files(&p, out)?
        } else if matches!(
            p.extension().and_then(|s| s.to_str()),
            Some("c" | "h" | "xml")
        ) {
            out.push(p)
        }
    }
    Ok(())
}
fn words(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect()
}
fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split(&format!("{name}=\"")).nth(1)?.split('"').next()
}
fn without_comments_and_strings(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let (mut i, mut state) = (0, 0u8);
    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();
        match state {
            0 if b == b'/' && next == Some(b'/') => {
                result.extend_from_slice(b"  ");
                i += 2;
                state = 1;
                continue;
            }
            0 if b == b'/' && next == Some(b'*') => {
                result.extend_from_slice(b"  ");
                i += 2;
                state = 2;
                continue;
            }
            0 if b == b'"' => {
                result.push(b' ');
                state = 3;
            }
            0 => result.push(b),
            1 if b == b'\n' => {
                result.push(b);
                state = 0;
            }
            2 if b == b'*' && next == Some(b'/') => {
                result.extend_from_slice(b"  ");
                i += 2;
                state = 0;
                continue;
            }
            3 if b == b'\\' && next.is_some() => {
                result.extend_from_slice(b"  ");
                i += 2;
                continue;
            }
            3 if b == b'"' => {
                result.push(b' ');
                state = 0;
            }
            _ => result.push(if b == b'\n' { b } else { b' ' }),
        }
        i += 1;
    }
    String::from_utf8(result).unwrap_or_default()
}
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325, |h, c| {
        (h ^ *c as u64).wrapping_mul(0x100000001b3)
    })
}
fn literal_u16(value: &str) -> Option<u16> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix("0x") {
        u16::from_str_radix(hex, 16).ok()
    } else {
        value.parse().ok()
    }
}
fn onepoint_cases(source: &str) -> Res<BTreeMap<u16, usize>> {
    let text = without_comments_and_strings(source);
    let start = text
        .find("switch (csId)")
        .ok_or("one-point dispatch missing")?;
    let start = start
        + text[start..]
            .find('{')
            .ok_or("one-point dispatch body missing")?;
    let mut depth = 0i32;
    let mut cases = BTreeMap::new();
    let mut offset = start;
    while offset < text.len() {
        let rest = &text[offset..];
        if depth == 1 && rest.starts_with("case ") {
            let end = rest.find(':').ok_or("unterminated one-point case")?;
            let id = literal_u16(&rest[5..end]).ok_or("nonliteral one-point dispatch ID")?;
            let line = text[..offset].bytes().filter(|b| *b == b'\n').count() + 1;
            if cases.insert(id, line).is_some() {
                return Err(format!("duplicate one-point dispatch ID {id}"));
            }
        }
        match text.as_bytes()[offset] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(cases);
                }
            }
            _ => {}
        }
        offset += 1;
    }
    Err("unterminated one-point dispatch".into())
}
fn inventory_onepoint(
    decomp: &Path,
    rows: &mut BTreeMap<String, Row>,
    issues: &mut BTreeSet<String>,
) -> Res<()> {
    let relative = "src/code/z_onepointdemo.c";
    let source = read(&decomp.join(relative))?;
    let cases = onepoint_cases(&source)?;
    let cleaned = without_comments_and_strings(&source);
    let source_lines: Vec<_> = cleaned.lines().collect();
    for (id, line) in &cases {
        let mut end = cases
            .values()
            .filter(|next| *next > line)
            .min()
            .copied()
            .unwrap_or(source_lines.len() + 1);
        if let Some(default_line) = source_lines[*line - 1..end - 1]
            .iter()
            .position(|text| text.trim() == "default:")
        {
            end = line + default_line;
        }
        let sequences: Vec<_> = source_lines[*line - 1..end - 1]
            .iter()
            .enumerate()
            .filter_map(|(index, text)| {
                if text.contains("static OnePointCsFull ")
                    || text.contains("static CutsceneCameraPoint ")
                {
                    let tokens = words(text);
                    tokens.get(2).map(|name| format!("{name}@{}", line + index))
                } else {
                    None
                }
            })
            .collect();
        let scope = if end == line + 1 && source_lines[end - 1].trim_start().starts_with("case ") {
            format!("shared following dispatch at line{end}")
        } else {
            format!(
                "dispatch span {line}..{}; sequence declarations [{}]",
                end - 1,
                sequences.join(",")
            )
        };
        row(rows, "cutscene", format!("cutscene:onepoint:{id}"), format!("One-point camera cutscene {id}"), format!("decomp:{relative}:{line}:OnePointCutscene_SetInfo {scope}; retail reachability not yet certified"));
    }
    let mut sources = Vec::new();
    files(&decomp.join("src"), &mut sources)?;
    sources.sort();
    let mut callers = BTreeSet::new();
    for path in sources
        .iter()
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("c"))
    {
        let text = without_comments_and_strings(&read(path)?);
        let relative = path
            .strip_prefix(decomp)
            .map_err(|e| e.to_string())?
            .display()
            .to_string();
        for (offset, _) in text.match_indices("OnePointCutscene_Init(") {
            let line = text[..offset].bytes().filter(|b| *b == b'\n').count() + 1;
            let arguments = &text[offset + "OnePointCutscene_Init(".len()..];
            let mut depth = 0i32;
            let mut separators = Vec::new();
            for (index, byte) in arguments.bytes().enumerate() {
                match byte {
                    b'(' => depth += 1,
                    b')' if depth == 0 => break,
                    b')' => depth -= 1,
                    b',' if depth == 0 => {
                        separators.push(index);
                        if separators.len() == 2 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if separators.len() != 2 {
                return Err(format!("{relative}:{line}: malformed one-point call"));
            }
            let expression = arguments[separators[0] + 1..separators[1]].trim();
            // The defining function is not a caller.
            if expression == "s16 csId" && relative == "src/code/z_onepointdemo.c" {
                continue;
            }
            let Some(id) = literal_u16(expression) else {
                issues.insert(format!(
                    "{relative}:{line}: unresolved one-point caller ID expression {expression}"
                ));
                continue;
            };
            if !cases.contains_key(&id) {
                issues.insert(format!(
                    "{relative}:{line}: one-point caller ID {id} lacks dispatch case"
                ));
                continue;
            }
            callers.insert(id);
            rows.get_mut(&format!("cutscene:onepoint:{id}"))
                .unwrap()
                .original
                .push_str(&format!("; caller:{relative}:{line}"));
        }
    }
    let uncalled: Vec<_> = cases
        .keys()
        .filter(|id| !callers.contains(id))
        .copied()
        .collect();
    issues.insert(format!("One-point cutscenes: {} semantic dispatch IDs, {} with literal source callers; IDs without literal callers {:?}. Source caller presence does not establish retail ROM reachability or conditional caller execution; camera sequence arrays and indirect entrypoints require reconciliation.", cases.len(), callers.len(), uncalled));
    Ok(())
}
fn constant_value(
    name: &str,
    definitions: &BTreeMap<String, (String, usize)>,
    seen: &mut BTreeSet<String>,
) -> Option<u16> {
    if !seen.insert(name.into()) {
        return None;
    }
    let value = &definitions.get(name)?.0;
    if let Some(hex) = value.strip_prefix("0x") {
        u16::from_str_radix(hex, 16).ok()
    } else if let Ok(value) = value.parse() {
        Some(value)
    } else {
        constant_value(value, definitions, seen)
    }
}
fn span(root: &Path, path: &str, start: usize, end: usize) -> Res<Vec<u8>> {
    let p = Path::new(path);
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("evidence path must remain within source tree".into());
    }
    let text = read(&root.join(p))?;
    let lines: Vec<_> = text.lines().collect();
    if start == 0 || end < start || end > lines.len() {
        return Err("invalid evidence line span".into());
    }
    Ok(lines[start - 1..end].join("\n").into_bytes())
}
fn evidence(
    port: &Path,
    map: &Path,
    rows: &mut BTreeMap<String, Row>,
    issues: &mut BTreeSet<String>,
) -> Res<()> {
    let ledger = read(map)?;
    let expected_tree = ledger
        .lines()
        .find_map(|l| l.strip_prefix("# source-tree-fnv64="));
    if expected_tree != Some(format!("{:016x}", source_tree(port)?).as_str()) {
        issues.insert("Reviewed evidence ledger does not match this gameplay/extractor source tree; all implementation rows require review".into());
        return Ok(());
    }
    let mut seen = BTreeSet::new();
    for (line, l) in ledger.lines().enumerate() {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let f: Vec<_> = l.split('\t').collect();
        if f.len() != 8 {
            return Err(format!("ledger line {}: expected 8 TSV columns", line + 1));
        }
        if !seen.insert(f[0]) {
            return Err("duplicate evidence id".into());
        }
        let ids: Vec<String> = if let Some(category) = f[0].strip_prefix("category:") {
            rows.values()
                .filter(|r| r.category == category)
                .map(|r| r.id.clone())
                .collect()
        } else if let Some(prefix) = f[0].strip_prefix("id-prefix:") {
            rows.keys()
                .filter(|id| id.starts_with(prefix))
                .cloned()
                .collect()
        } else {
            vec![f[0].to_owned()]
        };
        if ids.is_empty() {
            return Err(format!("stale ledger selector {}", f[0]));
        }
        let s: usize = f[3].parse().map_err(|_| "bad start")?;
        let e: usize = f[4].parse().map_err(|_| "bad end")?;
        let b = span(port, f[2], s, e)?;
        if format!("{:016x}", fnv(&b)) != f[5] {
            issues.insert(format!(
                "{}: implementation evidence changed; review required",
                f[0]
            ));
            continue;
        }
        if !matches!(f[1], "implemented" | "partial" | "missing") {
            return Err("invalid ledger status".into());
        }
        if f[6].trim().is_empty() {
            return Err("ledger rationale empty".into());
        }
        for id in ids {
            let r = rows
                .get_mut(&id)
                .ok_or_else(|| format!("stale ledger id {id}"))?;
            r.status = f[1].into();
            r.implementation = format!("{}:{}-{}: {}", f[2], s, e, f[6]);
            if f[7] != "no" {
                issues.insert(format!(
                    "{}: journey evidence unsupported; remains unexercised",
                    f[0]
                ));
            }
        }
    }
    Ok(())
}
fn source_tree(root: &Path) -> Res<u64> {
    let mut inputs = BTreeMap::new();
    collect_inputs(root, root, &mut BTreeSet::new(), &mut inputs)?;
    // Unknown tracked build inputs are included conservatively rather than relying on suffixes.
    if root.join(".git").exists() {
        let output = process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["ls-files", "-z"])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err("cannot enumerate tracked build inputs".into());
        }
        for raw in output.stdout.split(|b| *b == 0).filter(|n| !n.is_empty()) {
            let name = std::str::from_utf8(raw).map_err(|_| "non-UTF8 tracked input")?;
            let path = root.join(name);
            if name.starts_with("tools/census/")
                || name.starts_with("data/")
                || name.starts_with("rom/")
                || name.starts_with("third_party/")
                || matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("md" | "pdf" | "docx")
                )
            {
                continue;
            }
            if path.is_file() {
                inputs.insert(name.into(), path);
            } else if !path.exists() {
                inputs.insert(name.into(), path);
            }
        }
    }
    digest_inputs(inputs)
}
fn digest_inputs(inputs: BTreeMap<String, PathBuf>) -> Res<u64> {
    let mut hash = 0xcbf29ce484222325u64;
    for (name, path) in inputs {
        for b in name
            .as_bytes()
            .iter()
            .copied()
            .chain([0])
            .chain(fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)
            .chain([0])
        {
            hash = (hash ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    Ok(hash)
}
fn collect_inputs(
    root: &Path,
    dir: &Path,
    visited: &mut BTreeSet<PathBuf>,
    inputs: &mut BTreeMap<String, PathBuf>,
) -> Res<()> {
    let canonical = fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !visited.insert(canonical) {
        return Ok(());
    }
    let mut entries = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .map(|entry| entry.map(|entry| entry.path()).map_err(|e| e.to_string()))
        .collect::<Res<Vec<_>>>()?;
    entries.sort();
    for path in entries {
        let relative = path
            .strip_prefix(root)
            .map_err(|_| "source outside root")?
            .to_string_lossy()
            .replace('\\', "/");
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("non-UTF8 input path")?;
        if fs::symlink_metadata(&path)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
            && !path.exists()
            && !matches!(relative.as_str(), "data" | "rom" | "third_party" | "dist")
            && !relative.starts_with("tools/census/")
        {
            return Err(format!("dangling build-input symlink: {relative}"));
        }
        if path.is_dir() {
            if name == ".git"
                || matches!(
                    relative.as_str(),
                    "dist" | "data" | "rom" | "third_party" | "tools/census"
                )
                || name == "target" && !relative.starts_with("game/src/")
                || !relative.contains('/') && name.starts_with("target-")
                || name == ".cache"
            {
                continue;
            }
            collect_inputs(root, &path, visited, inputs)?;
        } else if path.is_file() {
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if (relative.starts_with("game/src/") || relative.starts_with("tools/"))
                && !matches!(extension, "md" | "pdf" | "docx")
                || name == "Makefile"
                || name == "makefile"
                || name == "Dockerfile"
                || name == "Cargo.lock"
                || matches!(
                    extension,
                    "rs" | "toml"
                        | "json"
                        | "lock"
                        | "prof"
                        | "ld"
                        | "lds"
                        | "S"
                        | "s"
                        | "c"
                        | "cpp"
                        | "h"
                        | "sh"
                        | "py"
                        | "pxtape"
                        | "yml"
                        | "yaml"
                        | "xml"
                        | "csv"
                        | "md5"
                        | "mk"
                        | "ninja"
                        | "ps1"
                        | "bat"
                        | "cmd"
                        | "js"
                        | "ts"
                        | "rb"
                        | "pl"
                        | "lua"
                        | "in"
                        | "cfg"
                        | "ini"
                        | "nix"
                        | "txt"
                )
                || relative.starts_with("tests/") && extension != "md"
            {
                inputs.insert(relative, path);
            }
        } else {
            return Err(format!("unreadable build input {}", path.display()));
        }
    }
    Ok(())
}
fn coverage(
    port: &Path,
    map: &Path,
    rows: &mut BTreeMap<String, Row>,
    issues: &mut BTreeSet<String>,
    asset_digest: Option<&str>,
) -> Res<()> {
    if !map.exists() {
        return Ok(());
    }
    let ledger = read(map)?;
    if ledger
        .lines()
        .find_map(|l| l.strip_prefix("# source-tree-fnv64="))
        != Some(format!("{:016x}", source_tree(port)?).as_str())
    {
        issues.insert(
            "Journey ledger source tree changed; current assertions need replay/review".into(),
        );
        return Ok(());
    }
    let mut seen = BTreeSet::new();
    for (i, line) in ledger.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<_> = line.split('\t').collect();
        if f.len() != 12 {
            return Err(format!("journey ledger line {}: expected 12 fields", i + 1));
        }
        if !seen.insert(f[0]) {
            return Err("duplicate journey evidence id".into());
        }
        let r = rows.get_mut(f[0]).ok_or("stale journey evidence id")?;
        let start = f[2].parse().map_err(|_| "journey start")?;
        let end = f[3].parse().map_err(|_| "journey end")?;
        span(port, f[1], start, end)?;
        let journey = fs::read(port.join(f[1])).map_err(|e| e.to_string())?;
        let receipt = fs::read(f[5]).map_err(|e| format!("receipt {}: {e}", f[5]))?;
        let log = fs::read(f[8]).map_err(|e| format!("assertion log {}: {e}", f[8]))?;
        let receipt_text = String::from_utf8_lossy(&receipt);
        let log_text = String::from_utf8_lossy(&log);
        let matched = format!("{:016x}", fnv(&journey)) == f[4]
            && format!("{:016x}", fnv(&receipt)) == f[6]
            && format!("{:016x}", fnv(&log)) == f[9]
            && receipt_text.contains(f[7])
            && receipt_text.contains(f[11])
            && asset_digest
                .map(|digest| receipt_text.contains(digest))
                .unwrap_or(true)
            && log_has_passes(&log_text, f[10]);
        if !matched {
            issues.insert(format!(
                "{}: journey definition, source/build receipt or exact PASS assertion changed",
                f[0]
            ));
            continue;
        }
        r.journey = format!(
            "yes: {}:{}-{}; {}; log {}; source {}; BIN {}; receipt {}",
            f[1], start, end, f[10], f[8], f[7], f[11], f[5]
        );
    }
    Ok(())
}
fn log_has_passes(log: &str, required: &str) -> bool {
    if required.starts_with("HTMLPASS ") {
        return log.contains("1 journeys, 0 failed, 0 missing")
            && !log.contains("class=\"badge fail\"")
            && required.split(" ;; ").all(|record| {
                let Some(record) = record.strip_prefix("HTMLPASS ") else { return false; };
                let fields: Vec<_> = record.split('|').collect();
                if fields.len() != 3 || fields.iter().any(|s| s.is_empty() || s.contains('<') || s.contains('>')) { return false; }
                let marker = format!("<section class=\"cp\"><h3>{} <span class=\"badge pass\">PASS</span>", fields[0]);
                let Some(start) = log.find(&marker) else { return false; };
                let section = log[start..].split("</section>").next().unwrap_or("");
                section.contains(&format!("<tr><td><span class=\"badge pass\">PASS</span></td><td>{}</td><td class=\"detail\">{}", fields[1], fields[2]))
            });
    }
    required.split(" ;; ").all(|prefix| {
        prefix.starts_with("PASS ") && log.lines().any(|l| l.trim().starts_with(prefix))
    }) && !log.lines().any(|l| l.trim().starts_with("FAIL "))
        && log.contains("gate: 1 journeys, 0 failed")
}
fn json(s: &str) -> String {
    format!(
        "\"{}\"",
        s.chars()
            .map(|c| match c {
                '"' => "\\\"".into(),
                '\\' => "\\\\".into(),
                '\n' => "\\n".into(),
                '\r' => "\\r".into(),
                '\t' => "\\t".into(),
                x if x < ' ' => format!("\\u{:04x}", x as u32),
                x => x.to_string(),
            })
            .collect::<String>()
    )
}
fn priority(r: &Row) -> u8 {
    r.progression_priority
}
fn review_progression(
    decomp: &Path,
    map: &Path,
    rows: &mut BTreeMap<String, Row>,
    issues: &mut BTreeSet<String>,
) -> Res<()> {
    for entry in rows.values_mut() {
        entry.progression_role = "unknown".into();
        entry.progression_priority = 50;
        entry.progression_evidence = "Original progression use has not yet been reviewed".into();
    }
    let ledger = read(map)?;
    if ledger
        .lines()
        .find_map(|line| line.strip_prefix("# original-source-tree-fnv64="))
        != Some(format!("{:016x}", source_tree(decomp)?).as_str())
    {
        issues.insert(
            "Progression ranking original source changed; rankings remain unknown pending review"
                .into(),
        );
        return Ok(());
    }
    let mut classified = BTreeSet::new();
    for (index, line) in ledger
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
    {
        let fields: Vec<_> = line.split('\t').collect();
        if fields.len() != 8 {
            return Err(format!(
                "progression ledger line{}: expected8fields",
                index + 1
            ));
        }
        let score = fields[2]
            .parse::<u8>()
            .map_err(|_| "invalid progression score")?;
        if !matches!(
            (fields[1], score),
            ("required" | "infrastructure", 0..=39) | ("unknown", 50) | ("optional", 90..=99)
        ) {
            return Err("invalid progression class/priority combination".into());
        }
        let first = fields[4]
            .parse::<usize>()
            .map_err(|_| "invalid progression first line")?;
        let last = fields[5]
            .parse::<usize>()
            .map_err(|_| "invalid progression last line")?;
        if format!("{:016x}", fnv(&span(decomp, fields[3], first, last)?)) != fields[6] {
            issues.insert(format!(
                "Progression ranking {} original span changed; classification remains unknown",
                fields[0]
            ));
            continue;
        }
        let mut matched = 0;
        for entry in rows.values_mut() {
            let applies = fields[0]
                .strip_prefix("id-prefix:")
                .map(|prefix| entry.id.starts_with(prefix))
                .unwrap_or(entry.id == fields[0]);
            if applies {
                if !classified.insert(entry.id.clone()) {
                    return Err(format!(
                        "overlapping progression selectors classify {} more than once",
                        entry.id
                    ));
                }
                entry.progression_role = fields[1].into();
                entry.progression_priority = score;
                entry.progression_evidence = format!(
                    "decomp:{}:{}-{}:{}, reviewed rationale:{}",
                    fields[3], first, last, fields[6], fields[7]
                );
                matched += 1;
            }
        }
        if matched == 0 {
            issues.insert(format!(
                "Progression ranking selector {} has no inventoried original rows",
                fields[0]
            ));
        }
    }
    Ok(())
}
fn roadmap(package: &str) -> String {
    let path = "work/oot-roadmap-2026-10-10/ROADMAP.md";
    package
        .split('/')
        .map(|p| {
            let line = match p {
                "WP-03" => 420,
                "WP-04" => 431,
                "WP-05" => 441,
                "WP-06" => 450,
                "WP-07" => 458,
                "WP-08" => 468,
                "WP-09" => 477,
                "WP-10" => 487,
                _ => 0,
            };
            if line == 0 {
                format!("[{p}](#onward-game-packages)")
            } else {
                format!("[{p}](<{path}:{line}>)")
            }
        })
        .collect::<Vec<_>>()
        .join(" / ")
}
fn needs_work(row: &Row) -> bool {
    row.status != "implemented" || !row.journey.starts_with("yes:")
}
fn run() -> Res<()> {
    let a: Vec<_> = env::args().collect();
    if a.get(1).map(String::as_str) == Some("fingerprint-file") {
        println!(
            "{:016x}",
            fnv(&fs::read(a.get(2).ok_or("file")?).map_err(|e| e.to_string())?)
        );
        return Ok(());
    }
    if a.get(1).map(String::as_str) == Some("source-tree") {
        println!("{:016x}", source_tree(Path::new(a.get(2).ok_or("root")?))?);
        return Ok(());
    }
    if a.get(1).map(String::as_str) == Some("fingerprint") {
        let root = Path::new(a.get(2).ok_or("root")?);
        let s = a.get(4).ok_or("start")?.parse().map_err(|_| "start")?;
        let e = a.get(5).ok_or("end")?.parse().map_err(|_| "end")?;
        println!("{:016x}", fnv(&span(root, a.get(3).ok_or("file")?, s, e)?));
        return Ok(());
    }
    if a.get(1).map(String::as_str) == Some("discover-minigames") {
        for (path, hash, signals) in minigame_candidates(Path::new(a.get(2).ok_or("decomp")?))? {
            println!("{path}\t{hash:016x}\t{signals}");
        }
        return Ok(());
    }
    if a.len() != 7 {
        return Err("usage: oot-census ROM DECOMP PORT EVIDENCE.tsv REPORT.md QUEUE.json".into());
    }
    invalidate_outputs(
        Path::new(&a[5]),
        Path::new(&a[6]),
        "Census rerun started; counts are not yet validated",
    )?;
    let decomp = Path::new(&a[2]);
    let port = Path::new(&a[3]);
    let selected_tool = verify_tool_source(&port.join("tools/census"))?;
    let mut rom = Rom::load(
        Path::new(&a[1]),
        &decomp.join("baseroms/ntsc-1.2/segments.csv"),
    )?;
    let mut resource_xml = Vec::new();
    files(&decomp.join("assets/xml"), &mut resource_xml)?;
    for path in resource_xml {
        let relative = path.strip_prefix(decomp).unwrap().display().to_string();
        if relative.contains("_pal")
            || relative.contains("_mq")
            || relative.contains("test_levels/")
        {
            continue;
        }
        let mut file = String::new();
        for line in read(&path)?.lines() {
            if line.contains("<File ") {
                file = attribute(line, "Name").unwrap_or("").into();
            }
            if (file.ends_with("_scene") || file.contains("_room_"))
                && line.trim_start().starts_with('<')
            {
                if let Some(raw) = attribute(line, "Offset") {
                    let value = usize::from_str_radix(raw.trim_start_matches("0x"), 16)
                        .map_err(|_| format!("invalid resource offset in {relative}"))?;
                    rom.boundaries
                        .entry(file.clone())
                        .or_default()
                        .insert(value);
                }
            }
        }
    }
    let rom_identity = format!("{:016x}", fnv(&rom.bytes));
    let original_identity = format!("{:016x}", source_tree(decomp)?);
    let reviewed_original = read(Path::new(&a[4]))?;
    rom.original_decoders_valid = reviewed_original
        .lines()
        .find_map(|line| line.strip_prefix("# original-decoder-source-tree-fnv64="))
        == Some(original_identity.as_str());
    let (mut rows, mut issues) = (BTreeMap::new(), BTreeSet::new());
    if !rom.original_decoders_valid {
        issues.insert("Original actor flag decoder source tree changed; parameter/rotation decoding requires renewed original-source review".into());
    }
    let actors: BTreeMap<_, _> = read(&decomp.join("include/tables/actor_table.h"))?
        .lines()
        .filter_map(|l| {
            let id = hex_comment(l)?;
            let v = args(l, "DEFINE_ACTOR(").or_else(|| args(l, "DEFINE_ACTOR_INTERNAL("))?;
            Some((id, v[0].clone()))
        })
        .collect();
    let scenes = read(&decomp.join("include/tables/scene_table.h"))?;
    let mut scene_count = 0;
    for (i, l) in scenes.lines().enumerate() {
        if l == "#if DEBUG_ASSETS" {
            break;
        }
        if let Some(v) = args(l, "DEFINE_SCENE(") {
            if !l.starts_with("/* 0x") {
                continue;
            }
            scene_count += 1;
            row(
                &mut rows,
                "scene",
                format!("scene:{}", v[0]),
                v[2].clone(),
                format!(
                    "include/tables/scene_table.h:{}; ROM:{}:header@0",
                    i + 1,
                    v[0]
                ),
            );
            if let Err(e) = headers(&rom, &v[0], &v[0], &actors, &mut rows, &mut issues) {
                issues.insert(format!("scene {} extraction failed: {e}", v[0]));
            }
        }
    }
    if scene_count == 0 {
        return Err("empty scene inventory".into());
    }
    let item = read(&decomp.join("include/item.h"))?;
    let mut section = String::new();
    for (i, l) in item.lines().enumerate() {
        if l.starts_with("typedef enum ") {
            section = l.split_whitespace().nth(2).unwrap_or("").into()
        }
        if !l.contains("/*") {
            continue;
        }
        let token = words(l).into_iter().find(|w| {
            w.starts_with("ITEM_")
                || w.starts_with("QUEST_")
                || w.starts_with("EQUIP_INV_")
                || w.starts_with("DUNGEON_")
        });
        if let Some(t) = token {
            if t.ends_with("_MAX")
                || t.ends_with("_NONE")
                || t.contains("_NONE_")
                || t.contains("INVALID")
                || t == "QUEST_HEART_PIECE_COUNT"
            {
                continue;
            }
            let cat = if section == "ItemID" {
                "item"
            } else if section == "QuestItem" {
                if t.starts_with("QUEST_SONG_") {
                    "song"
                } else {
                    "quest_item"
                }
            } else if section.starts_with("EquipInv") {
                "equipment"
            } else if section == "DungeonItem" {
                "quest_item"
            } else {
                continue;
            };
            row(
                &mut rows,
                cat,
                format!("{cat}:{t}"),
                t.into(),
                format!("include/item.h:{}", i + 1),
            );
        }
    }
    let code = rom.file("code")?;
    for (i, line) in read(&decomp.join("include/ocarina.h"))?.lines().enumerate() {
        if line.contains("typedef enum OcarinaSongActionId") {
            break;
        }
        if let Some(name) = words(line).into_iter().find(|w| {
            matches!(
                *w,
                "OCARINA_SONG_SCARECROW_SPAWN"
                    | "OCARINA_SONG_MEMORY_GAME"
                    | "OCARINA_SONG_SCARECROW_LONG"
            )
        }) {
            row(
                &mut rows,
                "song",
                format!("song:{name}"),
                name.into(),
                format!("include/ocarina.h:{}", i + 1),
            );
        }
    }
    let config = read(&decomp.join("baseroms/ntsc-1.2/config.yml"))?;
    if !config.contains("sNesMessageEntryTable") {
        return Err("missing message address metadata".into());
    }
    for (language, symbol) in [
        ("jpn", "sJpnMessageEntryTable"),
        ("nes", "sNesMessageEntryTable"),
        ("staff", "sStaffMessageEntryTable"),
    ] {
        let address = config
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("{symbol}: 0x")))
            .ok_or("missing message address")?;
        let address =
            usize::from_str_radix(address.trim(), 16).map_err(|_| "invalid message address")?;
        let base = address
            .checked_sub(0x800116e0)
            .ok_or("invalid message VRAM")?;
        let mut ended = false;
        for i in 0..4096 {
            let p = base + i * 8;
            let id = u16b(&code, p)?;
            if id == 0xffff {
                ended = true;
                break;
            }
            row(
                &mut rows,
                "message",
                format!("message:{language}:{id:04x}"),
                format!("{language} message 0x{id:04x}"),
                format!(
                    "ROM:code@0x{p:x}:{symbol}; ROM:{language}_message_data_static:seg@0x{:08x}",
                    u32b(&code, p + 4)?
                ),
            );
        }
        if !ended {
            return Err("message table missing terminator".into());
        }
    }
    let mut xml = Vec::new();
    files(&decomp.join("assets/xml"), &mut xml)?;
    for p in xml {
        let relative = p.strip_prefix(decomp).unwrap().display().to_string();
        if relative.contains("_pal")
            || relative.contains("_mq")
            || relative.contains("test_levels/")
        {
            continue;
        }
        let mut file = String::new();
        for (i, line) in read(&p)?.lines().enumerate() {
            if line.contains("<File ") {
                file = attribute(line, "Name").unwrap_or("").into();
            }
            if line.contains("<Cutscene ") {
                let name = attribute(line, "Name").ok_or("XML cutscene name missing")?;
                let raw = attribute(line, "Offset").ok_or("XML cutscene offset missing")?;
                let offset = usize::from_str_radix(raw.trim_start_matches("0x"), 16)
                    .map_err(|_| "XML cutscene offset invalid")?;
                match rom.file(&file) {
                    Ok(b) if offset + 8 <= b.len() => {
                        let id = format!("cutscene:rom:{file}:{offset:x}");
                        row(
                            &mut rows,
                            "cutscene",
                            id.clone(),
                            name.into(),
                            format!("{relative}:{}; ROM:{file}@0x{offset:x}", i + 1),
                        );
                        if let Some(r) = rows.get_mut(&id) {
                            r.name = name.into();
                        }
                    }
                    Ok(_) => {
                        issues.insert(format!(
                            "{relative}:{}: cutscene offset outside ROM file",
                            i + 1
                        ));
                    }
                    Err(e) => {
                        if !relative.contains("test_levels/") {
                            issues.insert(format!(
                                "{relative}:{}: cutscene extraction failed: {e}",
                                i + 1
                            ));
                        }
                    }
                }
            }
        }
    }
    let mut original = Vec::new();
    files(&decomp.join("src"), &mut original)?;
    let mut used = BTreeMap::<String, Vec<String>>::new();
    for p in original {
        let relative = p.strip_prefix(decomp).unwrap().display().to_string();
        let text = without_comments_and_strings(&read(&p)?);
        for (i, l) in text.lines().enumerate() {
            for w in words(l) {
                if (w.starts_with("EVENTCHKINF_")
                    || w.starts_with("ITEMGETINF_")
                    || w.starts_with("INFTABLE_")
                    || w.starts_with("EVENTINF_"))
                    && !w.contains("UNUSED")
                    && !w.contains("INDEX")
                    && !w.contains("MASK")
                {
                    used.entry(w.into())
                        .or_default()
                        .push(format!("{relative}:{}", i + 1));
                }
            }
            if l.contains("CutsceneData ") && l.contains('=') && l.contains('{') {
                if let Some(t) = l
                    .split("CutsceneData ")
                    .nth(1)
                    .and_then(|s| words(s).first().copied())
                {
                    if let Some(existing) = rows
                        .values_mut()
                        .find(|r| r.category == "cutscene" && r.name == t)
                    {
                        existing
                            .original
                            .push_str(&format!("; {relative}:{}", i + 1));
                    } else {
                        row(
                            &mut rows,
                            "cutscene",
                            format!("cutscene:symbol:{t}"),
                            t.into(),
                            format!("{relative}:{}", i + 1),
                        );
                    }
                }
            }
        }
    }
    let flag_definitions: BTreeMap<_, _> = read(&decomp.join("include/save.h"))?
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let mut pieces = line.split_whitespace();
            if pieces.next()? != "#define" {
                return None;
            }
            Some((
                pieces.next()?.to_owned(),
                (pieces.next()?.to_owned(), i + 1),
            ))
        })
        .collect();
    for (t, mut locations) in used {
        let value = constant_value(&t, &flag_definitions, &mut BTreeSet::new());
        let family = t.split('_').next().unwrap_or("unknown");
        let id = if let Some(value) = value {
            let line = flag_definitions.get(&t).unwrap().1;
            locations.push(format!("include/save.h:{line}:value=0x{value:x}"));
            format!("save_flag:{family}:{value:x}")
        } else {
            issues.insert(format!(
                "used named flag {t}: numeric/alias definition unresolved"
            ));
            format!("save_flag:reference:{t}")
        };
        if let Some(existing) = rows.get_mut(&id) {
            if !existing.name.split(" / ").any(|name| name == t) {
                existing.name.push_str(" / ");
                existing.name.push_str(&t);
            }
        }
        row(&mut rows, "save_flag", id, t, locations.join("; "));
    }
    if rom.original_decoders_valid {
        reconcile_skulltula_masks(decomp, &mut rows, &mut issues)?;
    }
    issues.insert("Save flags: named event/info references and supported placed chest/collectible/switch/door/skulltula and guarded door/chest room-clear flags extracted; other dynamic/numeric scene switches and room-clear consumers unresolved; unused bit capacity excluded".into());
    issues.insert("Cutscenes: XML names and scene header ROM pointers reconciled by DMA/offset; source-defined overlay scripts may alias".into());
    if rom.original_decoders_valid {
        inventory_onepoint(decomp, &mut rows, &mut issues)?;
    }
    let mut minigame_audit = Vec::new();
    review_minigame_candidates(
        decomp,
        &Path::new(&a[4]).with_file_name("minigames.tsv"),
        &mut issues,
        &mut rows,
        &mut minigame_audit,
    )?;
    let shipping_assets = assets::verify(port, &reviewed_original);
    if shipping_assets.is_ok() {
        evidence(port, Path::new(&a[4]), &mut rows, &mut issues)?;
        coverage(
            port,
            &Path::new(&a[4]).with_file_name("journeys.tsv"),
            &mut rows,
            &mut issues,
            shipping_assets
                .as_ref()
                .ok()
                .map(|proof| proof.digest.as_str()),
        )?;
    } else if let Err(error) = &shipping_assets {
        issues.insert(format!("Shipping assets are not certified; implementation and journey evidence revoked: {error}"));
    }
    review_progression(
        decomp,
        &Path::new(&a[4]).with_file_name("progression.tsv"),
        &mut rows,
        &mut issues,
    )?;
    let mut counts = BTreeMap::<String, [usize; 5]>::new();
    for r in rows.values() {
        let c = counts.entry(r.category.clone()).or_default();
        c[0] += 1;
        c[match r.status.as_str() {
            "implemented" => 1,
            "partial" | "missing" => 2,
            _ => 3,
        }] += 1;
        if !r.journey.starts_with("yes:") {
            c[4] += 1;
        }
    }
    let total = rows.len();
    let gap_queue_count = rows.values().filter(|r| needs_work(r)).count();
    let unexercised = counts.values().map(|c| c[4]).sum::<usize>();
    let exercised = total - unexercised;
    let missing = rows.values().filter(|r| r.status == "missing").count();
    let partial = rows.values().filter(|r| r.status == "partial").count();
    let required_rankings = rows
        .values()
        .filter(|r| r.progression_role == "required")
        .count();
    let optional_rankings = rows
        .values()
        .filter(|r| r.progression_role == "optional")
        .count();
    let infrastructure_rankings = rows
        .values()
        .filter(|r| r.progression_role == "infrastructure")
        .count();
    let unknown_rankings = total - required_rankings - optional_rankings - infrastructure_rankings;
    let candidate_references = rows
        .keys()
        .filter(|id| {
            id.starts_with("cutscene:symbol:")
                || id.starts_with("cutscene:onepoint:")
                || id.starts_with("save_flag:reference:")
        })
        .count();
    let implemented = counts.values().map(|c| c[1]).sum::<usize>();
    let gaps = counts.values().map(|c| c[2]).sum::<usize>();
    let unresolved = counts.values().map(|c| c[3]).sum::<usize>();
    if implemented + gaps + unresolved != total {
        return Err("counts do not reconcile".into());
    }
    let sha = process::Command::new("git")
        .args(["-C", &a[3], "rev-parse", "HEAD"])
        .output()
        .map_err(|e| e.to_string())?;
    let sha = String::from_utf8_lossy(&sha.stdout).trim().to_owned();
    let mut report=format!("# Ocarina of Time missing-feature census\n\nSource tree: `{sha}`. ROM revision: NTSC 1.2. ROM and message content are not included.\n\n**INCOMPLETE: extraction/evidence blockers remain. Whole-game completion is not established.**\n\nVerified inventory rows: {total}. Implemented: {implemented}. Missing/partial: {gaps}. Unresolved implementation evidence: {unresolved}. Exercised: {exercised}. Unexercised: {unexercised}. Ranked queue rows: {total}.\n\nCounts cover extracted rows only. They are not a claim of exhaustive game inventory. Actor rows aggregate an actor ID per scene with every observed placement location. Spawn and transition actors are included. Cutscene pointer and symbol rows may alias.\n\n| Category | Total | Implemented | Missing/partial | Unresolved | Exercised | Unexercised |\n|---|---:|---:|---:|---:|---:|---:|\n");
    report = report.replace("Verified inventory rows:", "Extracted feature/reference rows:").replace("Cutscene pointer and symbol rows may alias.", "XML cutscene names and header pointers are bound by ROM location; matching source definitions are merged. Unbound overlay definitions remain references awaiting ROM/usage reconciliation. Dynamic flag callsites and unused bit capacity are excluded.");
    for (cat, c) in &counts {
        report.push_str(&format!(
            "| {cat} | {} | {} | {} | {} | {} | {} |\n",
            c[0],
            c[1],
            c[2],
            c[3],
            c[0] - c[4],
            c[4]
        ));
    }
    report.push_str(&format!("\nProgression ranking uses reviewed original source dependencies: {required_rankings} required, {infrastructure_rankings} infrastructure, {optional_rankings} optional, {unknown_rankings} unknown. Required and infrastructure stages0..39 precede unknown uses at50 and reviewed optional collection goals at90..99. Infrastructure is an implementation dependency, not proof of required route traversal. Unknown does not mean optional. Rankings do not certify implementation or journey coverage.\n\n"));
    report.push_str("\n## Extraction and evidence blockers\n\n");
    report.push_str(&format!("Compiled census source FNV64: `{COMPILED_SOURCE}`. Selected census source FNV64: `{selected_tool}`. Tool source matches. Inspected port HEAD: `{sha}`.\n\nOriginal ROM FNV64: `{rom_identity}` (also validated against NTSC 1.2 MD5 manifests). Original decomp source/data metadata FNV64: `{original_identity}`. These identify inputs without including original content.\n\n"));
    report.push_str(&format!("Port root: `{}`. Source-only candidate references awaiting ROM/alias reconciliation: {candidate_references}. Rows with directly bound original data or enum/flag metadata: {}. No exhaustive denominator is claimed.\n\n", port.display(), total - candidate_references));
    report.push_str(&format!("Missing: {missing}. Partial: {partial}. Extraction/evidence blockers: {}. Unsupported extraction prevents a complete denominator.\n\n", issues.len()));
    for issue in &issues {
        report.push_str(&format!("- {issue}\n"));
    }
    report.push_str("\n## Onward game packages\n\nWP-11+ extends the existing first-dungeon roadmap: all later story regions and dungeons, adult Link progression, every original minigame and side quest, and the ending. Each original row stays separately queued and can be assigned a narrower package without losing its stable ID.\n\nJourney yes means the exact current definition and original scene assertion have a reviewed successful source-and-build receipt. It does not certify complete original behavior. Source mention, baked visuals and host unit tests do not establish playable completion.\n\n## Ranked rows\n\n| Rank | Stable ID | Original category/name | Original location | Port evidence | Journey assertion evidence | Package |\n|---|---|---|---|---|---|---|\n");
    let mut ranked: Vec<_> = rows.values().collect();
    ranked.sort_by_key(|r| (priority(r), r.id.clone()));
    let mut queue = String::from("{\n\"schema\":1,\"complete\":false,\"source_head\":");
    queue.push_str(&json(&sha));
    match &shipping_assets {
        Ok(proof) => {
            queue.push_str(&format!(",\"shipping_assets_valid\":true,\"shipping_asset_manifest\":{},\"shipping_asset_manifest_sha256\":{},\"shipping_asset_files\":{}", json(&proof.manifest), json(&proof.digest), proof.files));
            let asset_report = format!("Shipping assets verified: {} files; manifest [{}](<{}>); SHA256 `{}`. Retained shipping inputs and any materialized selected-checkout data/pack both match.\n\n", proof.files, proof.manifest, proof.manifest, proof.digest);
            report = report.replace("## Ranked rows", &format!("{asset_report}## Ranked rows"));
        }
        Err(error) => {
            queue.push_str(&format!(
                ",\"shipping_assets_valid\":false,\"shipping_asset_error\":{}",
                json(error)
            ));
            report = report.replace("## Ranked rows", &format!("Shipping asset certification failed: {error}. Implementation and journey claims are revoked.\n\n## Ranked rows"));
        }
    }

    queue.push_str(&format!(",\"compiled_census_source_fnv64\":{},\"selected_census_source_fnv64\":{},\"tool_source_matches\":true,\"inspected_port_head\":{}", json(COMPILED_SOURCE), json(&selected_tool), json(&sha)));
    queue.push_str(&format!(",\"progression_rankings\":{{\"required\":{required_rankings},\"infrastructure\":{infrastructure_rankings},\"optional\":{optional_rankings},\"unknown\":{unknown_rankings}}}"));
    queue.push_str(&format!(
        ",\"counts_valid\":true,\"gap_queue_count\":{gap_queue_count}"
    ));
    queue.push_str(&format!(
        ",\"rom_fnv64\":{},\"decomp_fnv64\":{}",
        json(&rom_identity),
        json(&original_identity)
    ));
    queue.push_str(&format!(",\"port_root\":{},\"original_source_root\":{},\"source_tree_fnv64\":{},\"candidate_reference_rows\":{candidate_references},\"bound_original_rows\":{}", json(&a[3]), json(&a[2]), json(&format!("{:016x}", source_tree(port)?)), total-candidate_references));
    queue.push_str(&format!(",\"total\":{total},\"implemented\":{implemented},\"missing\":{missing},\"partial\":{partial},\"missing_partial\":{gaps},\"unresolved\":{unresolved},\"exercised\":{exercised},\"unexercised\":{unexercised},\"blockers\":["));
    queue.push_str(&issues.iter().map(|s| json(s)).collect::<Vec<_>>().join(","));
    queue.push_str("],\"extraction_queue\":[");
    queue.push_str(
        &issues
            .iter()
            .map(|issue| {
                format!(
                    "{{\"id\":{},\"priority\":0,\"package\":\"CENSUS\",\"issue\":{}}}",
                    json(&format!("extraction:{:016x}", fnv(issue.as_bytes()))),
                    json(issue)
                )
            })
            .collect::<Vec<_>>()
            .join(","),
    );
    queue.push_str("],\"minigame_source_reviews\":[");
    queue.push_str(&minigame_audit.join(","));
    queue.push_str("],\"rows\":[\n");
    for (i, r) in ranked.iter().enumerate() {
        let clean = |s: &str| s.replace('|', "\\|").replace('\n', " ");
        report.push_str(&format!(
            "| {} | {} | {}: {} | {} | {}: {} | {} | {} |\n",
            format!("{} {}", priority(r), r.progression_role),
            r.id,
            r.category,
            r.name,
            clean(&if r.progression_role == "unknown" {
                r.original.clone()
            } else {
                format!("{}; priority review:{}", r.original, r.progression_evidence)
            }),
            r.status,
            clean(&r.implementation),
            r.journey,
            roadmap(&r.package)
        ));
        if i != 0 {
            queue.push_str(",\n")
        }
        queue.push_str(&format!("{{\"id\":{},\"category\":{},\"name\":{},\"original\":{},\"status\":{},\"implementation\":{},\"exercised\":{},\"assertion_evidence\":{},\"priority\":{},\"progression_role\":{},\"priority_evidence\":{},\"roadmap_packages\":[{}],\"roadmap_links\":{}}}",json(&r.id),json(&r.category),json(&r.name),json(&r.original),json(&r.status),json(&r.implementation),r.journey.starts_with("yes:"),json(&r.journey),priority(r),json(&r.progression_role),json(&r.progression_evidence),r.package.split('/').map(json).collect::<Vec<_>>().join(","), json(&roadmap(&r.package))));
    }
    queue.push_str("\n],\"gap_queue\":[");
    queue.push_str(
        &ranked
            .iter()
            .filter(|r| needs_work(r))
            .map(|r| json(&r.id))
            .collect::<Vec<_>>()
            .join(","),
    );
    queue.push_str("]}\n");
    fs::write(&a[5], report).map_err(|e| e.to_string())?;
    fs::write(&a[6], queue).map_err(|e| e.to_string())?;
    println!("INCOMPLETE total={total} implemented={implemented} missing_partial={gaps} unresolved={unresolved} exercised={exercised} unexercised={unexercised} blockers={}",issues.len());
    Ok(())
}
fn verify_tool_source(root: &Path) -> Res<String> {
    let selected = format!("{:016x}", identity::fingerprint(root)?);
    if selected != COMPILED_SOURCE {
        return Err(format!("Stale census executable: compiled source {COMPILED_SOURCE}, selected source {selected}; rebuild the selected tool before publishing counts"));
    }
    Ok(selected)
}
fn invalidate_outputs(report: &Path, queue: &Path, error: &str) -> Res<()> {
    let arguments: Vec<_> = env::args().collect();
    let port = (arguments.len() == 7).then(|| Path::new(&arguments[3]));
    let selected = port
        .and_then(|root| identity::fingerprint(&root.join("tools/census")).ok())
        .map(|hash| format!("{hash:016x}"));
    let inspected = port
        .and_then(|root| {
            process::Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["rev-parse", "HEAD"])
                .output()
                .ok()
        })
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    let selected_json = selected
        .as_deref()
        .map(json)
        .unwrap_or_else(|| "null".into());
    let inspected_json = inspected
        .as_deref()
        .map(json)
        .unwrap_or_else(|| "null".into());
    fs::write(report, format!("# Ocarina of Time census failure\n\nINCOMPLETE: {error}\n\nCompiled census source FNV64: `{COMPILED_SOURCE}`. Selected tool source FNV64: `{selected_json}`. Inspected port HEAD: `{inspected_json}`. Tool source has not been certified.\n\nCounts are unavailable. Previous census output has been invalidated. Whole-game completion is not established.\n")).map_err(|e| format!("invalidate {}: {e}", report.display()))?;
    fs::write(queue, format!("{{\"schema\":1,\"complete\":false,\"counts_valid\":false,\"compiled_census_source_fnv64\":\"{COMPILED_SOURCE}\",\"selected_census_source_fnv64\":{selected_json},\"inspected_port_head\":{inspected_json},\"tool_source_matches\":false,\"error\":{},\"rows\":[],\"gap_queue\":[],\"extraction_queue\":[{{\"id\":\"extraction:fatal-input\",\"priority\":0,\"package\":\"CENSUS\",\"issue\":{}}}]}}\n", json(error), json(error))).map_err(|e| format!("invalidate {}: {e}", queue.display()))?;
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        let a: Vec<_> = env::args().collect();
        if a.len() == 7 {
            if let Err(write_error) = invalidate_outputs(Path::new(&a[5]), Path::new(&a[6]), &e) {
                eprintln!("CENSUS OUTPUT INVALIDATION FAILED: {write_error}");
            }
        }
        eprintln!("CENSUS FAILED: {e}");
        process::exit(1)
    }
    if env::args().len() == 7 {
        process::exit(2);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chest_switch_normalizes_original_u8_assignment_before_bounds() {
        assert_eq!(placed_chest_switch(3 << 12, 0xff23).unwrap(), Some(35));
        assert_eq!(placed_chest_switch(8 << 12, 0x0100).unwrap(), Some(0));
        assert_eq!(placed_chest_switch(11 << 12, 63).unwrap(), Some(63));
        assert!(placed_chest_switch(3 << 12, 0xffff).is_err());
        assert_eq!(placed_chest_switch(1 << 12, 0xffff).unwrap(), None);
    }
    #[test]
    fn shutter_flags_follow_type_guards_and_transition_side_semantics() {
        for ty in 0..16 {
            assert_eq!(
                placed_switch_flag(0x002e, (ty << 6) | 35).is_some(),
                matches!(ty, 2 | 5 | 7 | 11)
            );
        }
        assert_eq!(placed_switch_flag(0x002e, 11 << 6).unwrap().0, 0);
        assert_eq!(
            placed_room_clear(0x002e, 1 << 6, None, Some([3, 4]))
                .unwrap()
                .unwrap()
                .0,
            4
        );
        assert_eq!(
            placed_room_clear(0x002e, 7 << 6, None, Some([3, 4]))
                .unwrap()
                .unwrap()
                .0,
            3
        );
        assert!(placed_room_clear(0x002e, 1 << 6, None, Some([3, -1]))
            .unwrap()
            .is_none());
        assert!(placed_room_clear(0x002e, 7 << 6, None, Some([-1, 3]))
            .unwrap()
            .is_none());
        assert_eq!(
            placed_room_clear(0x002e, 7 << 6, None, Some([0, 0]))
                .unwrap()
                .unwrap()
                .0,
            0
        );
        assert!(placed_room_clear(0x002e, 7 << 6, None, Some([32, 3])).is_err());
        assert!(placed_room_clear(0x002e, 7 << 6, None, None).is_err());
        assert!(placed_room_clear(0x002e, 6 << 6, Some(0), None)
            .unwrap()
            .is_none());
        assert_eq!(
            placed_room_clear(0x000a, 1 << 12, Some(0), None)
                .unwrap()
                .unwrap()
                .0,
            0
        );
        assert_eq!(
            placed_room_clear(0x000a, 7 << 12, Some(31), None)
                .unwrap()
                .unwrap()
                .0,
            31
        );
        assert!(placed_room_clear(0x000a, 7 << 12, Some(32), None).is_err());
        assert!(placed_room_clear(0x000a, 7 << 12, None, None).is_err());
        assert!(placed_room_clear(0x000a, 0, Some(0), None)
            .unwrap()
            .is_none());
    }
    #[test]
    fn chest_clear_uses_room_list_ordinal_and_excludes_unused_capacity() {
        let mut bytes = vec![0u8; 112];
        bytes[0] = 4;
        bytes[1] = 1;
        bytes[4..8].copy_from_slice(&0x02000010u32.to_be_bytes());
        bytes[8] = 0x14;
        bytes[16..20].copy_from_slice(&64u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&112u32.to_be_bytes());
        bytes[64] = 1;
        bytes[65] = 1;
        bytes[68..72].copy_from_slice(&0x03000010u32.to_be_bytes());
        bytes[72] = 0x14;
        bytes[80..82].copy_from_slice(&0x000au16.to_be_bytes());
        bytes[94..96].copy_from_slice(&0x1000u16.to_be_bytes());
        let rom = Rom {
            bytes,
            dma: vec![
                Dma {
                    name: "fixture_scene".into(),
                    start: 0,
                    end: 64,
                    physical: 0,
                    physical_end: 0,
                },
                Dma {
                    name: "misleading_room_7".into(),
                    start: 64,
                    end: 112,
                    physical: 64,
                    physical_end: 0,
                },
            ],
            boundaries: BTreeMap::new(),
            original_decoders_valid: true,
        };
        let mut rows = BTreeMap::new();
        let mut issues = BTreeSet::new();
        headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &BTreeMap::from([(0x000a, "En_Box".into())]),
            &mut rows,
            &mut issues,
        )
        .unwrap();
        assert!(issues.is_empty());
        assert!(rows.contains_key("save_flag:fixture_scene:clear:0"));
        assert!(rows.contains_key("save_flag:fixture_scene:temp_clear:0"));
        assert!(!rows.contains_key("save_flag:fixture_scene:clear:7"));
        assert_eq!(
            rows.values()
                .filter(|row| row.id.contains(":clear:") || row.id.contains(":temp_clear:"))
                .count(),
            2
        );
    }
    #[test]
    fn transition_shutter_emits_guarded_switch_and_actual_front_clear_room() {
        let mut bytes = vec![0u8; 64];
        bytes[0] = 0x0e;
        bytes[1] = 1;
        bytes[4..8].copy_from_slice(&0x02000010u32.to_be_bytes());
        bytes[8] = 0x14;
        bytes[16] = 3;
        bytes[18] = 4;
        bytes[20..22].copy_from_slice(&0x002eu16.to_be_bytes());
        bytes[30..32].copy_from_slice(&((7u16 << 6) | 35).to_be_bytes());
        let rom = fixture_rom(bytes);
        let mut rows = BTreeMap::new();
        let mut issues = BTreeSet::new();
        headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &BTreeMap::from([(0x002e, "Door_Shutter".into())]),
            &mut rows,
            &mut issues,
        )
        .unwrap();
        assert!(issues.is_empty());
        assert!(rows.contains_key("save_flag:fixture_scene:temp_switch:35"));
        assert!(rows.contains_key("save_flag:fixture_scene:clear:3"));
        assert!(rows.contains_key("save_flag:fixture_scene:temp_clear:3"));
        assert!(!rows.contains_key("save_flag:fixture_scene:clear:4"));
    }
    #[test]
    fn compiled_source_matches_and_new_source_invalidates() {
        let original = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(verify_tool_source(original).unwrap(), COMPILED_SOURCE);
        let root = env::temp_dir().join(format!("oot-tool-identity-{}", process::id()));
        fs::create_dir_all(root.join("src")).unwrap();
        for name in ["Cargo.toml", "Cargo.lock", "build.rs"] {
            fs::copy(original.join(name), root.join(name)).unwrap();
        }
        for entry in fs::read_dir(original.join("src")).unwrap() {
            let path = entry.unwrap().path();
            fs::copy(&path, root.join("src").join(path.file_name().unwrap())).unwrap();
        }
        assert_eq!(verify_tool_source(&root).unwrap(), COMPILED_SOURCE);
        fs::write(root.join("src/new.rs"), "// new source\n").unwrap();
        assert!(verify_tool_source(&root)
            .unwrap_err()
            .contains("Stale census executable"));
        fs::remove_file(root.join("src/new.rs")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(original.join("src/main.rs"), root.join("src/alias.rs"))
                .unwrap();
            assert!(verify_tool_source(&root)
                .unwrap_err()
                .contains("linked tool source"));
            fs::remove_file(root.join("src/alias.rs")).unwrap();
        }
        fs::write(root.join("Cargo.toml"), "changed manifest").unwrap();
        assert!(verify_tool_source(&root).is_err());
        fs::remove_file(root.join("build.rs")).unwrap();
        assert!(verify_tool_source(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn source_reviewed_story_priority_precedes_optional_flags_and_names_cannot_promote() {
        let root = std::env::temp_dir().join(format!("oot-ranking-{}", process::id()));
        fs::create_dir_all(root.join("src")).unwrap();
        let source = root.join("src/gate.c");
        let code = "required_gate();\noptional_marker();\n";
        fs::write(&source, code).unwrap();
        let map = root.join("ranking.tsv");
        fs::write(&map, format!("# original-source-tree-fnv64={:016x}\nmessage:story\trequired\t0\tsrc/gate.c\t1\t1\t{:016x}\tOriginal story gate.\nid-prefix:save_flag:GS:\toptional\t90\tsrc/gate.c\t2\t2\t{:016x}\tOriginal optional collection marker.\n", source_tree(&root).unwrap(), fnv(b"required_gate();"), fnv(b"optional_marker();"))).unwrap();
        let original_ledger = read(&map).unwrap();
        fs::write(&map, format!("{original_ledger}room:fixture\tinfrastructure\t5\tsrc/gate.c\t1\t1\t{:016x}\tLoading dependency, without a required-route claim.\n", fnv(b"required_gate();"))).unwrap();
        let mut rows = BTreeMap::new();
        for (category, id, name) in [
            ("message", "message:story", "plain text"),
            ("save_flag", "save_flag:GS:0:0", "DEKU SWORD MIDO"),
            ("actor", "actor:unknown", "DEKU SWORD MIDO"),
            ("room", "room:fixture", "fixture room"),
        ] {
            row(
                &mut rows,
                category,
                id.into(),
                name.into(),
                "fixture".into(),
            );
        }
        let mut issues = BTreeSet::new();
        review_progression(&root, &map, &mut rows, &mut issues).unwrap();
        assert!(issues.is_empty());
        assert!(priority(&rows["message:story"]) < priority(&rows["save_flag:GS:0:0"]));
        assert_eq!(rows["actor:unknown"].progression_role, "unknown");
        assert_eq!(priority(&rows["actor:unknown"]), 50);
        assert_eq!(rows["room:fixture"].progression_role, "infrastructure");
        assert_eq!(priority(&rows["room:fixture"]), 5);
        let valid_ledger = read(&map).unwrap();
        fs::write(&map, format!("{valid_ledger}message:story\toptional\t90\tsrc/gate.c\t1\t1\t{:016x}\tConflicting duplicate classification.\n", fnv(b"required_gate();"))).unwrap();
        assert!(review_progression(&root, &map, &mut rows, &mut issues)
            .unwrap_err()
            .contains("overlapping progression selectors"));
        fs::write(&map, valid_ledger).unwrap();
        fs::write(&source, format!("{code}changed();\n")).unwrap();
        let mut fresh_rows = BTreeMap::new();
        row(
            &mut fresh_rows,
            "message",
            "message:story".into(),
            "story".into(),
            "fixture".into(),
        );
        review_progression(&root, &map, &mut fresh_rows, &mut issues).unwrap();
        assert_eq!(fresh_rows["message:story"].progression_role, "unknown");
        assert!(issues
            .iter()
            .any(|issue| issue.contains("ranking original source changed")));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn skulltula_identities_normalize_original_spawn_form_and_split_used_bits() {
        assert_eq!(
            placed_skulltula_flags(0x0095, 0x8104).unwrap(),
            vec![(0, 2)]
        );
        assert_eq!(
            placed_skulltula_flags(0x0095, 0x2104).unwrap(),
            vec![(0, 2)]
        );
        assert_eq!(
            placed_skulltula_flags(0x019c, 0x0205).unwrap(),
            vec![(2, 0), (2, 2)]
        );
        assert!(placed_skulltula_flags(0x0095, 0).unwrap().is_empty());
        assert!(placed_skulltula_flags(0x0095, 0x8001).is_err());
        assert!(placed_skulltula_flags(0x019c, 0x1801).is_err());
        assert!(placed_skulltula_flags(0x0015, 0x2104).unwrap().is_empty());
    }
    #[test]
    fn indirect_skulltula_spawns_preserve_identity_and_source_conditions() {
        let soil = spawned_skulltula_params(0x01cf, 0x4104, 0).unwrap().0;
        assert_eq!(placed_skulltula_flags(0x0095, soil).unwrap(), vec![(0, 2)]);
        let crate_params = spawned_skulltula_params(0x01a0, 0x0208, 0).unwrap().0;
        assert_eq!(
            placed_skulltula_flags(0x0095, crate_params).unwrap(),
            vec![(1, 3)]
        );
        assert!(spawned_skulltula_params(0x01a0, 0x8208, 0).is_none());
        let tree = spawned_skulltula_params(0x0077, 0x080a, 2).unwrap().0;
        assert_eq!(placed_skulltula_flags(0x0095, tree).unwrap(), vec![(1, 3)]);
        assert!(spawned_skulltula_params(0x0077, 0x080b, 2).is_none());
        assert!(spawned_skulltula_params(0x0077, 0x080a, 0).is_none());
    }
    #[test]
    fn completion_masks_reconcile_used_bits_without_counting_capacity() {
        let root = std::env::temp_dir().join(format!("oot-gs-masks-{}", process::id()));
        let path = root.join("src/overlays/misc/ovl_kaleido_scope/z_kaleido_scope.c");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "u8 gAreaGsFlags[] = { 0x03, 0x00, };\n").unwrap();
        let mut rows = BTreeMap::new();
        row(
            &mut rows,
            "save_flag",
            "save_flag:GS:0:0".into(),
            "test".into(),
            "ROM:fixture".into(),
        );
        let mut issues = BTreeSet::new();
        reconcile_skulltula_masks(&root, &mut rows, &mut issues).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(issues
            .iter()
            .any(|issue| issue.contains("1 identities") && issue.contains("save_flag:GS:0:1")));
        row(
            &mut rows,
            "save_flag",
            "save_flag:GS:0:1".into(),
            "test".into(),
            "ROM:fixture2".into(),
        );
        issues.clear();
        reconcile_skulltula_masks(&root, &mut rows, &mut issues).unwrap();
        assert!(issues.is_empty());
        fs::write(&path, "u8 gAreaGsFlags[] = { SYMBOL };\n").unwrap();
        assert!(reconcile_skulltula_masks(&root, &mut rows, &mut issues).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn onepoint_dispatch_keeps_shared_case_ids_and_excludes_nested_switches() {
        let source = "switch (csId) {\ncase 3380:\ncase 0xbf9: { switch (other) { case 7: break; } break; }\n// case 1234:\ncase 1020: break;\n}";
        let cases = onepoint_cases(source).unwrap();
        assert_eq!(
            cases.keys().copied().collect::<Vec<_>>(),
            vec![1020, 3065, 3380]
        );
        assert_eq!(cases[&3065], 3);
        assert!(onepoint_cases("switch (csId) { case SYMBOL: break; }").is_err());
        assert!(onepoint_cases("switch (csId) { case 1: break;").is_err());
        assert!(onepoint_cases("switch (csId) { case 1: break; case 1: break; }").is_err());
    }
    #[test]
    fn onepoint_inventory_binds_callers_and_keeps_unresolved_entries_blocked() {
        let root = std::env::temp_dir().join(format!("oot-onepoint-{}", process::id()));
        fs::create_dir_all(root.join("src/code")).unwrap();
        fs::write(root.join("src/code/z_onepointdemo.c"), "switch (csId) {\ncase 1020: {\nstatic OnePointCsFull sequence[3] = {};\nbreak; }\ncase 1030: break;\n}\ns16 OnePointCutscene_Init(PlayState* play, s16 csId, s16 timer, Actor* actor, s16 parentCamId) {}\n").unwrap();
        fs::write(root.join("src/code/caller.c"), "OnePointCutscene_Init(play, 0x3fc, 1, actor, 0);\nOnePointCutscene_Init(play, dynamicId, 1, actor, 0);\nOnePointCutscene_Init(play, 999, 1, actor, 0);\n").unwrap();
        let mut rows = BTreeMap::new();
        let mut issues = BTreeSet::new();
        inventory_onepoint(&root, &mut rows, &mut issues).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows["cutscene:onepoint:1020"]
            .original
            .contains("sequence@3"));
        assert!(rows["cutscene:onepoint:1020"]
            .original
            .contains("caller:src/code/caller.c:1"));
        assert!(issues.iter().any(|issue| issue.contains("dynamicId")));
        assert!(issues
            .iter()
            .any(|issue| issue.contains("999 lacks dispatch")));
        assert!(issues.iter().any(|issue| issue.contains("[1030]")));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn locked_transition_door_flags_are_inventoried_and_checkable_ids_are_not_flags() {
        assert_eq!(placed_switch_flag(0x012a, 0x3f00).unwrap().0, 63);
        assert_eq!(placed_switch_flag(0x0009, 1 << 7).unwrap().0, 0);
        assert!(placed_switch_flag(0x0009, (5 << 7) | 12).is_none());
        let mut bytes = vec![0; 48];
        bytes[0] = 0x0e;
        bytes[1] = 1;
        bytes[4..8].copy_from_slice(&0x02000020u32.to_be_bytes());
        bytes[8] = 0x14;
        bytes[36..38].copy_from_slice(&0x4009u16.to_be_bytes());
        bytes[46..48].copy_from_slice(&((1u16 << 7) | 35).to_be_bytes());
        let rom = fixture_rom(bytes);
        let mut rows = BTreeMap::new();
        headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &BTreeMap::from([(9, "En_Door".into())]),
            &mut rows,
            &mut BTreeSet::new(),
        )
        .unwrap();
        assert!(rows.contains_key("save_flag:fixture_scene:temp_switch:35"));
        assert!(rows.contains_key("actor:fixture_scene:0009"));
    }
    #[test]
    fn collectible_parameter_decoders_respect_drop_guards_and_flag_banks() {
        assert_eq!(placed_collectible_flag(0x0015, 0x3a00, 0, 0).unwrap().0, 58);
        assert_eq!(placed_collectible_flag(0x0110, 0x0706, 0, 0).unwrap().0, 7);
        assert!(placed_collectible_flag(0x0110, 0x071a, 0, 0).is_none());
        assert_eq!(
            placed_collectible_flag(0x011d, (6 << 6) | 35, 0, 0)
                .unwrap()
                .0,
            35
        );
        assert!(placed_collectible_flag(0x011d, (0x1a << 6) | 7, 0, 0).is_none());
        assert!(placed_collectible_flag(0x019e, 0x0700, 0, 0).is_none());
        assert_eq!(placed_collectible_flag(0x019e, 0x0706, 0, 0).unwrap().0, 7);
        assert_eq!(placed_collectible_flag(0x01a0, 0, 6, 0xffa3).unwrap().0, 35);
        assert!(placed_collectible_flag(0x01a0, 0, -1, 7).is_none());
        assert!(placed_collectible_flag(0x01a0, 0, 0x1a, 7).is_none());
        assert_eq!(placed_collectible_flag(0x015c, 0xffa3, 0, 0).unwrap().0, 35);
        for actor in [0x0015, 0x0110, 0x011d, 0x019e, 0x01a0, 0x015c] {
            assert!(placed_collectible_flag(actor, 0, 0, 0).is_none());
        }
    }
    #[test]
    fn fully_implemented_exercised_rows_leave_gap_queue() {
        let mut rows = BTreeMap::new();
        row(
            &mut rows,
            "item",
            "item:test".into(),
            "test".into(),
            "fixture".into(),
        );
        let row = rows.get_mut("item:test").unwrap();
        assert!(needs_work(row));
        row.status = "implemented".into();
        assert!(needs_work(row));
        row.journey = "yes: exact assertion receipt".into();
        assert!(!needs_work(row));
        row.status = "partial".into();
        assert!(needs_work(row));
    }
    #[test]
    fn journey_requires_all_exact_assertions_and_successful_run() {
        let log = " PASS  gate/check: ram SCENE eq 52: value = [52]\n PASS  gate/check: ram ENTRANCE eq 626: value = [626]\ngate: 1 journeys, 0 failed";
        assert!(log_has_passes(log, "PASS  gate/check: ram SCENE eq 52: value = [52 ;; PASS  gate/check: ram ENTRANCE eq 626: value = [626"));
        assert!(!log_has_passes(
            log,
            "PASS  gate/check: ram SCENE eq 85: value = [85"
        ));
        assert!(!log_has_passes(
            &format!("{log}\n FAIL checkpoint"),
            "PASS  gate/check: ram SCENE eq 52"
        ));
        assert!(!log_has_passes(
            "mentioned PASS gate/check SCENE52",
            "PASS gate/check"
        ));
    }
    fn fixture_rom(bytes: Vec<u8>) -> Rom {
        let end = bytes.len() as u32;
        Rom {
            bytes,
            dma: vec![Dma {
                name: "fixture_scene".into(),
                start: 0,
                end,
                physical: 0,
                physical_end: 0,
            }],
            boundaries: BTreeMap::new(),
            original_decoders_valid: true,
        }
    }
    #[test]
    fn stale_original_review_revokes_flag_decoding_but_keeps_actor_inventory() {
        let mut bytes = vec![0; 48];
        bytes[0] = 0x01;
        bytes[1] = 1;
        bytes[4..8].copy_from_slice(&0x02000020u32.to_be_bytes());
        bytes[8] = 0x14;
        bytes[32..34].copy_from_slice(&0x0015u16.to_be_bytes());
        bytes[46..48].copy_from_slice(&0x3a00u16.to_be_bytes());
        let mut rom = fixture_rom(bytes);
        let mut rows = BTreeMap::new();
        let mut issues = BTreeSet::new();
        let actors = BTreeMap::from([(0x0015, "En_Item00".into())]);
        headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &actors,
            &mut rows,
            &mut issues,
        )
        .unwrap();
        assert!(rows.contains_key("save_flag:fixture_scene:temp_collectible:58"));
        rom.original_decoders_valid = false;
        rows.clear();
        headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &actors,
            &mut rows,
            &mut issues,
        )
        .unwrap();
        assert!(rows.contains_key("actor:fixture_scene:0015"));
        assert!(!rows.values().any(|row| row.category == "save_flag"));
    }
    #[test]
    fn html_assertions_require_exact_checkpoint_and_passing_check() {
        let report = "1 journeys, 0 failed, 0 missing<section class=\"cp\"><h3>entered <span class=\"badge pass\">PASS</span><table><tr><td><span class=\"badge pass\">PASS</span></td><td>ram SCENE eq 52</td><td class=\"detail\">value = [52 (@address)]</td></tr></table></section>";
        assert!(log_has_passes(
            report,
            "HTMLPASS entered|ram SCENE eq 52|value = [52"
        ));
        assert!(!log_has_passes(
            report,
            "HTMLPASS returned|ram SCENE eq 52|value = [52"
        ));
        assert!(!log_has_passes(
            report,
            "HTMLPASS entered|ram SCENE eq 85|value = [85"
        ));
        assert!(!log_has_passes(
            &report.replace(
                "<td><span class=\"badge pass\">",
                "<td><span class=\"badge fail\">"
            ),
            "HTMLPASS entered|ram SCENE eq 52|value = [52"
        ));
    }
    #[test]
    fn minigame_discovery_covers_game_timer_score_and_reward_entrypoints() {
        let found = minigame_signals("void HorseGame_Update() {}\nInterface_SetTimer(30);\nHIGH_SCORE(HS_FISHING) = 1;\nActor_OfferGetItem(actor, play, item, 1, 1);");
        assert!(found
            .iter()
            .any(|(line, signal)| *line == 1 && *signal == "HorseGame"));
        assert!(found
            .iter()
            .any(|(line, signal)| *line == 2 && *signal == "Interface_SetTimer("));
        assert!(found
            .iter()
            .any(|(line, signal)| *line == 3 && *signal == "HIGH_SCORE("));
        assert!(found
            .iter()
            .any(|(line, signal)| *line == 4 && *signal == "Actor_OfferGetItem("));
    }
    #[test]
    fn minigame_classification_revoked_when_original_source_changes() {
        let root = std::env::temp_dir().join(format!("oot-minigame-review-{}", process::id()));
        let source = root.join("src/overlays/actors/ovl_Game/game.c");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        let content = "void HorseGame_Update() {}";
        fs::write(&source, content).unwrap();
        let ledger = root.join("review.tsv");
        fs::write(&ledger, format!("# original-source-tree-fnv64={:016x}\nsrc/overlays/actors/ovl_Game/game.c\t{:016x}\tgame\tminigame:BeyondSeed\tNew source game\tReviewed original state machine.\n", source_tree(&root).unwrap(), fnv(content.as_bytes()))).unwrap();
        let mut issues = BTreeSet::new();
        let mut rows = BTreeMap::new();
        let mut audit = Vec::new();
        review_minigame_candidates(&root, &ledger, &mut issues, &mut rows, &mut audit).unwrap();
        assert!(rows.contains_key("minigame:BeyondSeed"));
        assert!(audit[0].contains("New source game"));
        assert!(issues
            .iter()
            .any(|s| s.contains("0 source classifications unresolved")));
        let header = source.with_extension("h");
        fs::write(&header, "#define GAME_MODE 2\n").unwrap();
        issues.clear();
        rows.clear();
        review_minigame_candidates(&root, &ledger, &mut issues, &mut rows, &mut audit).unwrap();
        assert!(rows.is_empty());
        assert!(issues
            .iter()
            .any(|s| s.contains("header/caller/game classification review")));
        fs::remove_file(header).unwrap();
        fs::write(&source, format!("{content}\nchanged")).unwrap();
        issues.clear();
        rows.clear();
        review_minigame_candidates(&root, &ledger, &mut issues, &mut rows, &mut audit).unwrap();
        assert!(rows.is_empty());
        assert!(issues.iter().any(|s| s.contains("review missing/stale")));
        fs::write(&ledger, format!("# original-source-tree-fnv64={:016x}\nsrc/overlays/actors/ovl_Game/game.c\t{:016x}\tparticipant\tminigame:Absent\t-\tReviewed reward helper.\n", source_tree(&root).unwrap(), fnv(&fs::read(&source).unwrap()))).unwrap();
        issues.clear();
        review_minigame_candidates(&root, &ledger, &mut issues, &mut rows, &mut audit).unwrap();
        assert!(issues
            .iter()
            .any(|s| s.contains("referenced game minigame:Absent is not inventoried")));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn declared_resource_bounds_stop_header_pointer_lookalikes() {
        let mut bytes = vec![0; 112];
        bytes[0] = 0x18;
        bytes[4..8].copy_from_slice(&0x02000010u32.to_be_bytes());
        bytes[8] = 0x14;
        // This fourth pointer belongs to a neighboring resource, not the array.
        bytes[28..32].copy_from_slice(&0x02000040u32.to_be_bytes());
        bytes[64] = 0x01;
        bytes[65] = 1;
        bytes[68..72].copy_from_slice(&0x02000050u32.to_be_bytes());
        bytes[72] = 0x14;
        bytes[80..82].copy_from_slice(&7u16.to_be_bytes());
        let mut rom = fixture_rom(bytes);
        rom.boundaries
            .insert("fixture_scene".into(), BTreeSet::from([28]));
        let mut rows = BTreeMap::new();
        let mut issues = BTreeSet::new();
        headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &BTreeMap::from([(7, "actor7".into())]),
            &mut rows,
            &mut issues,
        )
        .unwrap();
        assert!(rows.is_empty());
        assert!(issues
            .iter()
            .any(|s| s.contains("traversed 3 slots") && s.contains("bound@0x1c")));
        // A later setup after the three null slots must be visited when it is
        // inside the declared boundary, rather than lost at the null gap.
        rom.boundaries
            .insert("fixture_scene".into(), BTreeSet::from([32]));
        headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &BTreeMap::from([(7, "actor7".into())]),
            &mut rows,
            &mut issues,
        )
        .unwrap();
        assert!(rows.contains_key("actor:fixture_scene:0007"));
    }
    #[test]
    fn house_extent_requires_review_and_exact_consumed_ceiling() {
        assert_eq!(4 + (1 & 15), 5);
        assert_eq!(0xbb + 5, 0xc0);
        assert_eq!(5 - 1, 4);
        assert!(house_consumed_extent(
            true,
            "link_home_scene",
            0x60,
            0x74,
            5
        ));
        assert!(house_consumed_extent(
            true,
            "link_home_room_0",
            0x48,
            0x5c,
            5
        ));
        assert!(!house_consumed_extent(
            false,
            "link_home_scene",
            0x60,
            0x74,
            5
        ));
        assert!(!house_consumed_extent(
            true,
            "link_home_scene",
            0x60,
            0x78,
            6
        ));
        assert!(!house_consumed_extent(true, "spot04_scene", 0x70, 0xa4, 13));
        assert!(!house_consumed_extent(
            true,
            "link_home_scene",
            0x60,
            0x74,
            4
        ));
    }
    #[test]
    fn normal_extent_closes_only_reviewed_three_word_resources() {
        for (file, start, end) in [
            ("miharigoya_scene", 0x68, 0x74),
            ("miharigoya_room_0", 0x48, 0x54),
            ("spot03_scene", 0x70, 0x7c),
            ("spot03_room_0", 0x48, 0x54),
            ("spot03_room_1", 0x48, 0x54),
        ] {
            assert!(normal_consumed_extent(true, file, start, end, 3));
            assert!(!normal_consumed_extent(false, file, start, end, 3));
            assert!(!normal_consumed_extent(true, file, start, end + 4, 4));
            assert!(!normal_consumed_extent(true, file, start, end, 2));
        }
        assert!(!normal_consumed_extent(true, "other_scene", 0x70, 0x7c, 3));
    }
    #[test]
    fn ganon_extent_requires_native_fourth_slot_and_exact_ceiling() {
        assert!(ganon_consumed_extent(
            true,
            "ganon_demo_scene",
            0x58,
            0x68,
            4
        ));
        assert!(ganon_consumed_extent(
            true,
            "ganon_demo_room_0",
            0x48,
            0x58,
            4
        ));
        assert!(!ganon_consumed_extent(
            false,
            "ganon_demo_scene",
            0x58,
            0x68,
            4
        ));
        assert!(!ganon_consumed_extent(
            true,
            "ganon_demo_scene",
            0x58,
            0x6c,
            5
        ));
        assert!(!ganon_consumed_extent(true, "bdan_scene", 0x68, 0x78, 4));
        assert!(!ganon_consumed_extent(
            true,
            "ganon_demo_scene",
            0x58,
            0x68,
            3
        ));
    }
    #[test]
    fn alternate_array_must_fit_before_neighboring_resource() {
        let mut bytes = vec![0; 64];
        bytes[0] = 0x18;
        bytes[4..8].copy_from_slice(&0x02000010u32.to_be_bytes());
        bytes[8] = 0x14;
        let mut rom = fixture_rom(bytes);
        rom.boundaries
            .insert("fixture_scene".into(), BTreeSet::from([24]));
        assert!(headers(
            &rom,
            "fixture_scene",
            "fixture_scene",
            &BTreeMap::new(),
            &mut BTreeMap::new(),
            &mut BTreeSet::new()
        )
        .unwrap_err()
        .contains("overlaps a declared resource"));
    }
    #[test]
    fn cyclic_alternate_headers_terminate_and_preserve_blocker() {
        let mut bytes = vec![0; 64];
        bytes[0] = 0x18;
        bytes[4..8].copy_from_slice(&0x02000010u32.to_be_bytes());
        bytes[8] = 0x14;
        bytes[16..20].copy_from_slice(&0x02000000u32.to_be_bytes());
        let mut rows = BTreeMap::new();
        let mut issues = BTreeSet::new();
        headers(
            &fixture_rom(bytes),
            "fixture_scene",
            "fixture_scene",
            &BTreeMap::new(),
            &mut rows,
            &mut issues,
        )
        .unwrap();
        assert!(!issues.is_empty());
        assert!(rows.is_empty());
    }
    #[test]
    fn unknown_and_truncated_commands_fail() {
        for bytes in [vec![0xff; 8], vec![0x14], vec![0x18; 8]] {
            assert!(headers(
                &fixture_rom(bytes),
                "fixture_scene",
                "fixture_scene",
                &BTreeMap::new(),
                &mut BTreeMap::new(),
                &mut BTreeSet::new()
            )
            .is_err());
        }
    }
    #[test]
    fn changed_source_invalidates_reviewed_implementation_evidence() {
        let root = env::temp_dir().join(format!("oot-census-source-test-{}", process::id()));
        fs::create_dir_all(root.join("game")).unwrap();
        fs::write(root.join("game/source.rs"), "before\n").unwrap();
        assert!(process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        assert!(process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["add", "game"])
            .status()
            .unwrap()
            .success());
        let before = source_tree(&root).unwrap();
        let ledger = root.join("evidence.tsv");
        fs::write(&ledger, format!("# source-tree-fnv64={before:016x}\n")).unwrap();
        fs::write(root.join("game/source.rs"), "after\n").unwrap();
        let mut rows = BTreeMap::new();
        let mut issues = BTreeSet::new();
        row(
            &mut rows,
            "item",
            "item:test".into(),
            "test".into(),
            "fixture".into(),
        );
        evidence(&root, &ledger, &mut rows, &mut issues).unwrap();
        assert_eq!(rows["item:test"].status, "unresolved");
        assert_eq!(issues.len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn flag_aliases_resolve_to_one_original_bit() {
        let definitions = BTreeMap::from([
            ("original".into(), ("0x12".into(), 1)),
            ("alias".into(), ("original".into(), 2)),
        ]);
        assert_eq!(
            constant_value("alias", &definitions, &mut BTreeSet::new()),
            Some(0x12)
        );
        assert_eq!(
            constant_value("missing", &definitions, &mut BTreeSet::new()),
            None
        );
    }
    #[test]
    fn comments_and_strings_do_not_count_as_used_flags() {
        let code = without_comments_and_strings("/* EVENTCHKINF_FAKE */\nGET_EVENTCHKINF(EVENTCHKINF_REAL); // EVENTCHKINF_FAKE\n\"EVENTCHKINF_FAKE\"");
        assert_eq!(code.lines().count(), 3);
        assert!(!code.contains("EVENTCHKINF_FAKE"));
        assert!(code.contains("EVENTCHKINF_REAL"));
    }
    #[test]
    #[cfg(unix)]
    fn alias_directory_creation_order_does_not_change_fingerprint() {
        let base = std::env::temp_dir().join(format!("oot-alias-inputs-{}", process::id()));
        let shared = base.join("shared");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join("build.rs"), "fn main() {}").unwrap();
        for (name, aliases) in [("first", ["a", "z"]), ("second", ["z", "a"])] {
            let tools = base.join(name).join("tools");
            fs::create_dir_all(&tools).unwrap();
            for alias in aliases {
                std::os::unix::fs::symlink(&shared, tools.join(alias)).unwrap();
            }
        }
        assert_eq!(
            source_tree(&base.join("first")).unwrap(),
            source_tree(&base.join("second")).unwrap()
        );
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    #[cfg(unix)]
    fn dangling_build_setup_fails_instead_of_disappearing() {
        let root = std::env::temp_dir().join(format!("oot-broken-setup-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(root.join("absent-setup"), root.join(".psoxide")).unwrap();
        assert!(source_tree(&root)
            .unwrap_err()
            .contains("dangling build-input symlink: .psoxide"));
        fs::remove_file(root.join(".psoxide")).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn untracked_runtime_and_root_build_inputs_invalidate_tree() {
        let root = env::temp_dir().join(format!("oot-census-untracked-test-{}", process::id()));
        fs::create_dir_all(root.join("game/src")).unwrap();
        fs::write(root.join("game/src/main.rs"), "main\n").unwrap();
        let before = source_tree(&root).unwrap();
        fs::write(root.join("game/src/new_actor.rs"), "actor\n").unwrap();
        let after_actor = source_tree(&root).unwrap();
        assert_ne!(before, after_actor);
        fs::create_dir_all(root.join("game/src/data/targeting")).unwrap();
        fs::write(root.join("game/src/data/targeting/state.rs"), "state\n").unwrap();
        assert_ne!(after_actor, source_tree(&root).unwrap());
        fs::remove_dir_all(root.join("game/src/data")).unwrap();
        fs::write(root.join("rust-toolchain.toml"), "channel=nightly\n").unwrap();
        let after_toolchain = source_tree(&root).unwrap();
        assert_ne!(after_actor, after_toolchain);
        fs::write(root.join("components.lock.json"), "sdk-revision\n").unwrap();
        let after_lock = source_tree(&root).unwrap();
        assert_ne!(after_toolchain, after_lock);
        fs::create_dir_all(root.join("target/private")).unwrap();
        fs::write(root.join("target/private/build.rs"), "ignored artifact\n").unwrap();
        assert_eq!(after_lock, source_tree(&root).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn fatal_output_replaces_stale_counts() {
        let root = env::temp_dir().join(format!("oot-census-fatal-test-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let report = root.join("report.md");
        let queue = root.join("queue.json");
        fs::write(&report, "old successful report").unwrap();
        fs::write(&queue, "{\"complete\":true,\"total\":99}").unwrap();
        invalidate_outputs(&report, &queue, "truncated ROM").unwrap();
        assert!(!read(&report).unwrap().contains("old successful"));
        let text = read(&queue).unwrap();
        assert!(text.contains("\"complete\":false"));
        assert!(text.contains("\"counts_valid\":false"));
        assert!(!text.contains("\"total\":99"));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn full_journey_changes_revoke_narrow_checkpoint_evidence() {
        let root = env::temp_dir().join(format!("oot-census-journey-test-{}", process::id()));
        fs::create_dir_all(root.join("tests")).unwrap();
        let journey = root.join("tests/journey.toml");
        fs::write(&journey, "original pad input\nscene assertion\n").unwrap();
        let receipt = root.join("receipt.md");
        fs::write(&receipt, "tested-source tested-bin\n").unwrap();
        let log = root.join("run.log");
        fs::write(
            &log,
            "PASS exact scene assertion\ngate: 1 journeys, 0 failed\n",
        )
        .unwrap();
        let ledger = root.join("coverage.tsv");
        let record = format!("scene:test\ttests/journey.toml\t2\t2\t{:016x}\t{}\t{:016x}\ttested-source\t{}\t{:016x}\tPASS exact scene assertion\ttested-bin\n", fnv(&fs::read(&journey).unwrap()), receipt.display(), fnv(&fs::read(&receipt).unwrap()), log.display(), fnv(&fs::read(&log).unwrap()));
        fs::write(
            &ledger,
            format!(
                "# source-tree-fnv64={:016x}\n{record}",
                source_tree(&root).unwrap()
            ),
        )
        .unwrap();
        let mut rows = BTreeMap::new();
        row(
            &mut rows,
            "scene",
            "scene:test".into(),
            "test".into(),
            "fixture".into(),
        );
        coverage(&root, &ledger, &mut rows, &mut BTreeSet::new(), None).unwrap();
        assert!(rows["scene:test"].journey.starts_with("yes:"));
        fs::write(&journey, "changed earlier pad input\nscene assertion\n").unwrap();
        // Even refreshing the tree marker cannot preserve the old whole-file assertion receipt.
        fs::write(
            &ledger,
            format!(
                "# source-tree-fnv64={:016x}\n{record}",
                source_tree(&root).unwrap()
            ),
        )
        .unwrap();
        rows.get_mut("scene:test").unwrap().journey = "no".into();
        let mut issues = BTreeSet::new();
        coverage(&root, &ledger, &mut rows, &mut issues, None).unwrap();
        assert_eq!(rows["scene:test"].journey, "no");
        assert_eq!(issues.len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn malformed_header_candidates_rejected() {
        assert!(!plausible_header(&[], 0));
        assert!(!plausible_header(&[0xff; 16], 0));
        assert!(!plausible_header(&[0; 512], 0));
        let mut header = [0; 16];
        header[8] = 0x14;
        assert!(plausible_header(&header, 0));
    }
    #[test]
    fn evidence_path_cannot_escape_tree() {
        assert!(span(Path::new("/tmp"), "../outside", 1, 1).is_err());
        assert!(span(Path::new("/tmp"), "/outside", 1, 1).is_err());
    }
    #[test]
    fn truncated_rom_reads_fail() {
        assert!(u16b(&[0], 0).is_err());
        assert!(u32b(&[0; 3], 0).is_err())
    }
    #[test]
    fn bad_yaz_fails() {
        assert!(yaz(b"not a Yaz0 stream").is_err());
        let mut b = b"Yaz0".to_vec();
        b.extend(3u32.to_be_bytes());
        b.extend([0; 8]);
        b.extend([0, 0, 0]);
        assert!(yaz(&b).is_err())
    }
    #[test]
    fn segments_are_checked() {
        assert!(offset(0x03000000, 2, &[0; 8], 8).is_err());
        assert!(offset(0x02000001, 2, &[0; 8], 8).is_err());
        assert_eq!(offset(0x02000000, 2, &[0; 8], 8), Ok(0));
    }
    #[test]
    fn json_escapes() {
        assert_eq!(json("a\n\""), "\"a\\n\\\"\"")
    }
    #[test]
    fn aggregate_preserves_locations() {
        let mut rows = BTreeMap::new();
        row(
            &mut rows,
            "actor",
            "actor:scene:1".into(),
            "name".into(),
            "one".into(),
        );
        row(
            &mut rows,
            "actor",
            "actor:scene:1".into(),
            "name".into(),
            "two".into(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.values().next().unwrap().original, "one; two");
    }
}
