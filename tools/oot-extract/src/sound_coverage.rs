//! Sound coverage: per sound phase, every sound id the original code of what the port runs there can ask for, against the ids that
//! phase's cooked sets carry, so a sound the port leaves out is a line in a report rather than a silence someone hears.
//!
//! What can ask (all read from the decomp, nothing hand-listed but the exceptions):
//! - the actors of each scene's room lists (scene layer 0, or the scene's `actors_layer`, from the ROM) whose name the game source names (the same test as the
//!   scene cook's `_actors.txt`: an actor the game never names is not ported and asks for nothing);
//! - the actors those spawn (`ACTOR_*` names in their sources), by the same test, and [`ALWAYS`] (Player, Navi, the seed, the
//!   interface code), which every scene runs;
//! - in each source, every `NA_SE_*` name, mapped to its id by the decomp's sound tables (`include/tables/sfx/*.h`). Link's voices
//!   (`NA_SE_VO_LI_*`) are the child's: `ageProperties->unk_92` adds 0x20 (`Player_PlayVoiceSfx`).
//!
//! A phase carries the resident ids (with the enemy ids the area keeps) and its area's own set (`audio_cook.rs` [`crate::audio_cook::phases`]).
//! An id asked for and not carried is a gap. A gap the port does not need (an item or gear the slice does not have) is listed in
//! [`NOT_NEEDED`] with the reason. Every other gap is either in the baseline of known gaps (`tests/audio/sound-gaps.txt`, OPEN: a
//! sound still to cook) or fails the cook; so does a baseline line that is no longer a gap (the baseline only shrinks by hand, or is
//! rewritten with `OOT_SOUND_GAPS_UPDATE=1`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

/// Sources every play scene runs: Player (and its items), Navi (En_Elf), the seed (En_Arrow, `ARROW_SEED`), the collectibles
/// (z_en_item00.c), and the interface, attention and collision code that plays sounds.
const ALWAYS: &[&str] = &[
    "src/overlays/actors/ovl_player_actor/z_player.c",
    "src/overlays/actors/ovl_En_Elf/z_en_elf.c",
    "src/overlays/actors/ovl_En_Arrow/z_en_arrow.c",
    "src/code/z_en_item00.c",
    "src/code/z_parameter.c",
    "src/code/z_actor.c",
    "src/code/z_collision_check.c",
    "src/code/z_lifemeter.c",
];

/// The known open gaps, from the repository root.
const BASELINE: &str = "tests/audio/sound-gaps.txt";

/// Gaps the port does not need, by sound name (a trailing `*` is a prefix), with the reason. `phase` limits an entry to one phase
/// (`""`: every phase).
const NOT_NEEDED: &[(&str, &str, &str)] = &[
    // Demo_Kankyo's other kinds: the port runs its blue rain and Din's rocks in the creation story (game/src/story.rs), not the Door of
    // Time, the warp songs' arrivals and departures or their sparkles.
    ("NA_SE_EV_STONE_STATUE_OPEN", "", "Demo_Kankyo's Door of Time"),
    ("NA_SE_EV_STONEDOOR_STOP", "", "Demo_Kankyo's Door of Time"),
    ("NA_SE_EV_LINK_WARP_OUT", "", "Demo_Kankyo's warp songs"),
    // Only where Demo_Kankyo alone asks for it: the forest's own known gap (En_River_Sound's Saria's song) stays open.
    ("NA_SE_EV_SARIA_MELODY", "shop", "Demo_Kankyo's warp sparkles"),
    ("NA_SE_EV_SARIA_MELODY", "deku", "Demo_Kankyo's warp sparkles"),
    ("NA_SE_EV_SARIA_MELODY", "lair", "Demo_Kankyo's warp sparkles"),
    // Items and gear the slice does not have (child Link in the Kokiri Forest, the Deku Tree and Gohma's lair, with the Kokiri Sword,
    // the Deku Shield, Deku Sticks, Deku Nuts and the Slingshot).
    ("NA_SE_IT_ARROW_*", "", "adult's Bow (En_Arrow, Player)"),
    ("NA_SE_IT_BOW_*", "", "adult's Bow"),
    ("NA_SE_IT_MAGIC_ARROW_SHOT", "", "magic arrows"),
    ("NA_SE_IT_HOOKSHOT_*", "", "Hookshot"),
    ("NA_SE_IT_BOOMERANG_*", "", "Boomerang"),
    ("NA_SE_IT_BOMB_*", "", "bombs"),
    ("NA_SE_IT_HAMMER_*", "", "Megaton Hammer"),
    ("NA_SE_IT_MASTER_SWORD_SWING", "", "adult's sword"),
    ("NA_SE_IT_SWORD_STRIKE_HARD", "", "Biggoron's Sword"),
    // CollisionCheck also uses SW on sword contact with metal torch stands.
    ("NA_SE_IT_SHIELD_REFLECT_MG*", "", "magic reflection"),
    ("NA_SE_IT_SHIELD_REFLECT_SW", "forest", "no metal torch stands"),
    ("NA_SE_IT_SHIELD_REFLECT_SW", "shop", "no metal torch stands"),
    ("NA_SE_IT_SHIELD_REFLECT_SW", "lair", "no metal torch stands"),
    ("NA_SE_IT_SHIELD_BEAM", "", "Mirror Shield"),
    ("NA_SE_IT_MASK_*", "", "masks"),
    ("NA_SE_IT_LASH*", "", "fishing / horse whip"),
    ("NA_SE_IT_FISHING_*", "", "fishing"),
    ("NA_SE_IT_LURE_*", "", "fishing"),
    ("NA_SE_PL_MAGIC_*", "", "magic spells"),
    ("NA_SE_IT_EXPLOSION_*", "", "bombs"),
    ("NA_SE_PL_HOBBERBOOTS_*", "", "Hover Boots"),
    ("NA_SE_PL_WALK_HEAVYBOOTS", "", "Iron Boots"),
    ("NA_SE_PL_*_HEAVYBOOTS", "", "Iron Boots"),
    ("NA_SE_PL_FREEZE*", "", "freezard/ice"),
    ("NA_SE_PL_GET_BOOMERANG", "", "Boomerang"),
    ("NA_SE_PL_CATCH_BOOMERANG", "", "Boomerang"),
    ("NA_SE_PL_ICE_BROKEN", "", "frozen Link"),
    ("NA_SE_PL_HORSE_*", "", "Epona"),
    ("NA_SE_EV_HORSE_*", "", "Epona"),
    ("NA_SE_PL_BOTTLE_*", "", "bottles"),
    ("NA_SE_PL_PUT_OUT_ITEM", "", "bottles"),
    ("NA_SE_PL_PUT_IN_ITEM", "", "bottles"),
    ("NA_SE_EV_BOTTLE_CAP_OPEN", "", "bottles"),
    ("NA_SE_VO_LI_DRINK*", "", "bottles"),
    ("NA_SE_PL_FISH_*", "", "bottles"),
    ("NA_SE_SY_TIMER*", "", "timers"),
    ("NA_SE_SY_WARNING_COUNT_*", "", "timers"),
    ("NA_SE_SY_GAUGE_UP", "", "magic meter"),
    ("NA_SE_SY_GLASSMODE_OFF", "", "Lens of Truth"),
    ("NA_SE_EN_LIGHT_ARROW_HIT", "", "light arrows"),
    ("NA_SE_EV_BOMB_BOUND", "", "bombs"),
    ("NA_SE_IT_WALL_HIT_BUYO", "", "jelly walls (Jabu)"),
    ("NA_SE_OC_*", "", "ocarina playing (the slice has no ocarina in play)"),
    ("NA_SE_VO_LI_*_ADULT", "", "adult voices"),
];

/// The decomp's sound names and ids (`/* 0x1820 */ DEFINE_SFX(CHAN_1208, NA_SE_IT_SLING_SHOT, ...`).
fn sound_ids(decomp: &Path) -> Result<BTreeMap<String, u16>, String> {
    let dir = decomp.join("include/tables/sfx");
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let text = std::fs::read_to_string(e.path()).map_err(|err| format!("{}: {err}", e.path().display()))?;
        for line in text.lines() {
            let Some(rest) = line.trim().strip_prefix("/* 0x") else { continue };
            let Some((id, rest)) = rest.split_once(" */") else { continue };
            let Some(args) = rest.trim().strip_prefix("DEFINE_SFX(") else { continue };
            if let (Ok(id), Some(name)) = (u16::from_str_radix(id, 16), args.split(',').nth(1)) {
                out.insert(name.trim().to_string(), id);
            }
        }
    }
    Ok(out)
}

/// `actor_table.h`: actor id to `(name, enum)` (`/* 0x0125 */ DEFINE_ACTOR(En_Kusa, ACTOR_EN_KUSA, ...`).
fn actors(decomp: &Path) -> Result<BTreeMap<u16, (String, String)>, String> {
    let path = decomp.join("include/tables/actor_table.h");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("/* 0x") else { continue };
        let Some((id, rest)) = rest.split_once(" */") else { continue };
        let Some(args) = rest.trim().strip_prefix("DEFINE_ACTOR(") else { continue };
        let mut it = args.split(',');
        if let (Ok(id), Some(name), Some(en)) = (u16::from_str_radix(id, 16), it.next(), it.next()) {
            out.insert(id, (name.trim().to_string(), en.trim().to_string()));
        }
    }
    Ok(out)
}

/// The C sources of an actor (`src/overlays/actors/ovl_<Name>/*.c`), relative to the decomp.
fn actor_sources(decomp: &Path, name: &str) -> Vec<String> {
    let dir = format!("src/overlays/actors/ovl_{name}");
    let mut out: Vec<String> = std::fs::read_dir(decomp.join(&dir))
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|f| f.ends_with(".c")).map(|f| format!("{dir}/{f}")).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// Every `PREFIX[A-Z0-9_]*` token of a text.
fn tokens<'a>(text: &'a str, prefix: &str) -> BTreeSet<&'a str> {
    let mut out = BTreeSet::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(prefix) {
        let start = from + at;
        let end = text[start..].find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')).map_or(text.len(), |n| start + n);
        if start == 0 || !text.as_bytes()[start - 1].is_ascii_alphanumeric() {
            out.insert(&text[start..end]);
        }
        from = end.max(start + 1);
    }
    out
}

/// The actors a source spawns: the `ACTOR_*` name inside each `Actor_Spawn` / `Actor_SpawnAsChild` call (a name only compared
/// against, as `En_Goma` checks its parent's id, spawns nothing).
fn spawned<'a>(text: &'a str) -> BTreeSet<&'a str> {
    let mut out = BTreeSet::new();
    for (at, _) in text.match_indices("Actor_Spawn") {
        let call = &text[at..];
        let end = call.find(';').unwrap_or(call.len());
        out.extend(tokens(&call[..end], "ACTOR_"));
    }
    out
}

/// The game source, lowercased (the scene cook's "is it ported" test, [`crate::scenes::actor_report`]).
fn game_source(root: &Path) -> String {
    fn walk(dir: &Path, out: &mut String) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                if let Ok(t) = std::fs::read_to_string(&p) {
                    out.push_str(&t.to_lowercase());
                }
            }
        }
    }
    let mut out = String::new();
    walk(&root.join("game/src"), &mut out);
    out
}

fn matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) if prefix.contains('*') => {
            let (a, b) = prefix.split_once('*').unwrap_or((prefix, ""));
            name.starts_with(a) && name.ends_with(b)
        }
        Some(prefix) => name.starts_with(prefix),
        None => match pattern.split_once('*') {
            Some((a, b)) => name.starts_with(a) && name.ends_with(b),
            None => pattern == name,
        },
    }
}

/// One sound a phase's code asks for.
struct Ask {
    name: String,
    id: u16,
    sources: BTreeSet<String>,
}

/// EnOwl's air rush and pass-by belong exclusively to ride cutscenes
/// (func_80ACB748 cases 7..9). A perch can still trigger wing beats.
fn owl_ride(params: u16) -> bool {
    matches!((params >> 6) & 0x3f, 7..=9)
}

/// Build the report; `Err` lists the gaps not in [`NOT_NEEDED`].
pub fn check(rom: &crate::rom::Rom, root: &Path) -> Result<String, String> {
    let decomp = root.join("third_party/oot");
    let baseline_path = root.join(BASELINE);
    let baseline: BTreeSet<String> = std::fs::read_to_string(&baseline_path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect();
    let mut open = Vec::new();
    let ids = sound_ids(&decomp)?;
    let names: BTreeMap<u16, &str> = ids.iter().map(|(n, &id)| (id, n.as_str())).collect();
    let table = actors(&decomp)?;
    let by_enum: BTreeMap<&str, &str> = table.values().map(|(n, e)| (e.as_str(), n.as_str())).collect();
    let game = game_source(root);
    let ported = |name: &str, id: Option<u16>| game.contains(&name.to_lowercase()) || id.is_some_and(|id| game.contains(&format!("0x{id:04x}")));
    let manifest = std::fs::read_to_string(root.join("scenes/scenes.toml")).map_err(|e| format!("scenes.toml: {e}"))?;
    let scenes = crate::scenes::scenes_of(&crate::scenes::parse_manifest(&manifest)?)?;
    let phases = crate::audio_cook::phases();
    let mut report = String::from(
        "# Sound coverage: per phase, the sound ids the original code of what the port runs can ask for, against what the phase carries\n\
         # (tools/oot-extract/src/sound_coverage.rs). OPEN = asked, not carried, a known gap (tests/audio/sound-gaps.txt); GAP = a new one: the cook fails on it.\n",
    );
    let mut gaps = Vec::new();
    for (phase, carried) in &phases {
        // The actors of every scene whose music area is this phase, and what they spawn, ported ones only.
        let mut sources: BTreeMap<String, String> = ALWAYS.iter().map(|s| (s.to_string(), "always".to_string())).collect();
        let mut queue: Vec<(String, String)> = Vec::new();
        let mut skipped = BTreeSet::new();
        let mut rides = false;
        for s in scenes.iter().filter(|s| s.music.0.to_lowercase() == *phase) {
            for r in 0..s.rooms {
                // The layer the scene cook writes the room's list from (`actors_layer`, a cutscene-only scene), else the base header's;
                // a layer whose list pointer is 0 reuses the default list.
                let room = format!("{}_room_{r}", s.name);
                let list = s.actors_layer.filter(|&l| l > 0).and_then(|l| crate::actor::room_actors_layer(rom, &room, (l - 1) as usize));
                for a in list.or_else(|| crate::actor::room_actors(rom, &room)).unwrap_or_default() {
                    if let Some((name, _)) = table.get(&a.id) {
                        // The Forest OSFX points both pot effects into the LINK_HOUSE song patch.
                        if *phase == "forest" && a.id == 0x0111 && s.music.1 != 196 {
                            return Err(format!("{room}: pot placement without house sound patch"));
                        }
                        if name == "En_Owl" {
                            rides |= owl_ride(a.params);
                        }
                        if ported(name, Some(a.id)) {
                            queue.push((name.clone(), format!("{} room {r}", s.name)));
                        } else {
                            skipped.insert(name.clone());
                        }
                    }
                }
            }
        }
        for src in ALWAYS {
            if let Ok(text) = std::fs::read_to_string(decomp.join(src)) {
                for en in spawned(&text) {
                    if let Some(name) = by_enum.get(en) {
                        if ported(name, None) {
                            queue.push((name.to_string(), format!("spawned from {src}")));
                        }
                    }
                }
            }
        }
        let mut seen = BTreeSet::new();
        while let Some((name, why)) = queue.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            for src in actor_sources(&decomp, &name) {
                if let Ok(text) = std::fs::read_to_string(decomp.join(&src)) {
                    for en in spawned(&text) {
                        if let Some(child) = by_enum.get(en) {
                            if ported(child, None) && !seen.contains(*child) {
                                queue.push((child.to_string(), format!("spawned by {name}")));
                            }
                        }
                    }
                }
                sources.entry(src).or_insert_with(|| why.clone());
            }
        }
        let mut asks: BTreeMap<u16, Ask> = BTreeMap::new();
        for src in sources.keys() {
            let text = std::fs::read_to_string(decomp.join(src)).map_err(|e| format!("{src}: {e}"))?;
            let player = src.contains("ovl_player_actor");
            for token in tokens(&text, "NA_SE_") {
                let Some(&id) = ids.get(token) else { continue };
                // Link's voices are the child's in the player's own calls (`ageProperties->unk_92`).
                let id = if player && token.starts_with("NA_SE_VO_LI_") { id + 0x20 } else { id };
                let name = names.get(&id).map_or(token.to_string(), |n| n.to_string());
                let name = if player && token.starts_with("NA_SE_VO_LI_") { format!("{token} (child)") } else { name };
                asks.entry(id).or_insert_with(|| Ask { name, id, sources: BTreeSet::new() }).sources.insert(src.rsplit('/').next().unwrap_or(src).to_string());
            }
        }
        let _ = writeln!(report, "\n== {phase}: {} sources, {} ids asked, {} carried", sources.len(), asks.len(), carried.len());
        let _ = writeln!(report, "   not ported (asks nothing): {}", skipped.into_iter().collect::<Vec<_>>().join(" "));
        for ask in asks.values() {
            let token = ask.name.trim_end_matches(" (child)");
            let status = if carried.contains(&ask.id) {
                "ok".to_string()
            } else if !rides && matches!(token, "NA_SE_EV_FLYING_AIR" | "NA_SE_EV_PASS_AIR")
                && ask.sources.len() == 1 && ask.sources.contains("z_en_owl.c")
            {
                "not needed: no owl ride in this phase".to_string()
            } else if let Some((_, _, why)) = NOT_NEEDED.iter().find(|(p, ph, _)| (ph.is_empty() || ph == phase) && matches(p, token)) {
                format!("not needed: {why}")
            } else {
                let line = format!("{phase} {:#06x} {}", ask.id, ask.name);
                let known = baseline.contains(&line);
                if known { open.push(line) } else { gaps.push(line) }
                if known { "OPEN".to_string() } else { "GAP".to_string() }
            };
            let _ = writeln!(report, "   {:#06x} {:<34} {status:<12} {}", ask.id, ask.name, ask.sources.iter().cloned().collect::<Vec<_>>().join(" "));
        }
    }
    let stale: Vec<&String> = baseline.iter().filter(|l| !open.contains(l)).collect();
    if std::env::var_os("OOT_SOUND_GAPS_UPDATE").is_some() {
        let mut all: Vec<String> = open.iter().chain(&gaps).cloned().collect();
        all.sort();
        let text = format!("# The sound gaps known and still open: `<phase> <id> <name>` (tools/oot-extract/src/sound_coverage.rs). A line goes when\n# its sound is cooked into the phase; a new gap fails the cook.\n{}\n", all.join("\n"));
        std::fs::write(&baseline_path, text).map_err(|e| format!("{}: {e}", baseline_path.display()))?;
        let _ = writeln!(report, "\n# baseline rewritten: {} line(s)", all.len());
        return Ok(report);
    }
    let _ = writeln!(report, "\n# {} open (in {BASELINE}), {} new gap(s), {} baseline line(s) no longer a gap", open.len(), gaps.len(), stale.len());
    for g in &gaps {
        let _ = writeln!(report, "GAP {g}");
    }
    for g in &stale {
        let _ = writeln!(report, "CLOSED (drop from the baseline) {g}");
    }
    if gaps.is_empty() && stale.is_empty() { Ok(report) } else { Err(report) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owl_ride_sounds_follow_placed_variants() {
        for params in [0x02c7, 0x0308, 0x004c, 0x00ff, 0x013f, 0x014b] {
            assert!(!owl_ride(params));
        }
        for ty in 0..64 {
            assert_eq!(owl_ride((ty << 6) | 0xf03f), (7..=9).contains(&ty));
        }
    }

    #[test]
    fn tokens_find_whole_names_only() {
        let t = tokens("Player_PlaySfx(this, NA_SE_IT_SLING_DRAW); xNA_SE_NO; NA_SE_VO_LI_SWORD_N + 0x20", "NA_SE_");
        assert_eq!(t.into_iter().collect::<Vec<_>>(), vec!["NA_SE_IT_SLING_DRAW", "NA_SE_VO_LI_SWORD_N"]);
    }

    #[test]
    fn patterns_match_prefixes_and_infixes() {
        assert!(matches("NA_SE_IT_BOW_*", "NA_SE_IT_BOW_DRAW"));
        assert!(matches("NA_SE_PL_*_HEAVYBOOTS", "NA_SE_PL_LAND_HEAVYBOOTS"));
        assert!(!matches("NA_SE_IT_BOW_*", "NA_SE_IT_SLING_DRAW"));
        assert!(matches("NA_SE_IT_SLING_DRAW", "NA_SE_IT_SLING_DRAW"));
    }
}
