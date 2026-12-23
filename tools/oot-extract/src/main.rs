//! oot-extract: ROM -> PS1 asset blobs for oot-psx, in Rust.
//!
//! Usage:
//!   oot-extract <rom.z64> <room_name> --prm <out.prm> [--segments <csv>] [--scene <name>]
//!
//! `<room_name>` is a decomp DMA file name, e.g. `ydan_room_0`. The scene is
//! auto-derived (`ydan_room_0` -> `ydan_scene`) and bound to segment 2 so the
//! room's shared TLUTs resolve; the room is bound to segment 3.

mod actor;
mod camera_data;
mod lock_on_arrow;
mod minimap;
mod path;
mod audio_cook;
mod chime;
#[path = "../../../game/src/sfx_limits.rs"]
mod sfx_limits;
mod sound_coverage;
mod row_check;
mod lightning;
mod nightmare_sfx;
mod sfx_list;
mod script_notes;
mod small_adpcm;
mod scene_music;
mod bg;
mod burst_fx;
mod col;
mod chest_light;
mod curve;
mod cutscene;
mod dl;
#[path = "../../../game/src/torch_scroll.rs"]
mod torch_scroll;
mod env;
mod font;
mod hud;
mod instances;
mod material;
mod texture_bake;
mod model;
mod msg;
mod n64;
mod preview;
mod prm;
mod pad_icons;
mod pause_ui;
mod place_name;
#[path = "tex4bit/color.rs"]
mod color;
#[path = "tex4bit/panorama.rs"]
mod panorama;
#[path = "tex4bit/quant.rs"]
mod quant;
mod navi_fx;
mod hit_mark;
mod water_fx;
mod death_fx;
mod rom;
mod water;
mod scenecfg;
mod scenes;
mod skin;
mod mant;
mod clippack;
mod skm;
#[path = "../../../game/src/skm_material.rs"]
mod skm_material;
mod sky;
mod texdump;
mod texture;
mod token_flame;
mod title;
mod trn;
mod tree_door;
mod gohma;
mod treemouth;

use std::path::PathBuf;
use std::process::exit;

use dl::Extractor;
use rom::{Rom, Segments};

const DEFAULT_SEGMENTS: &str = "third_party/oot/baseroms/ntsc-1.2/segments.csv";
/// gEffFlash1DL in gameplay_keep: Demo_Effect's light quad (`DemoEffect_DrawLightEffect`), a 2000-unit square with gFlashTex.
const EFF_FLASH1_DL: u32 = 0x105D0;
/// gameplay_keep's gEffFire1DL (the torches' flame, the vision's fire).
const EFF_FIRE1_DL: u32 = 0x52A10;

/// `--pack-clips`: pack the blob's animation section (`clippack::pack_blob`) and prove, with the game's own decoder, that every frame of
/// every clip decodes to the raw frame. A packed bank that does not decode back exactly fails the cook.
fn pack_clips_if(args: &[String], blob: Vec<u8>) -> Vec<u8> {
    if !args.iter().any(|a| a == "--pack-clips") {
        return blob;
    }
    // `--half-rate-from N`: clips N and after keep every other keyframe (`clippack::pack_blob_half`).
    let half_from = flag(args, "--half-rate-from").map_or(usize::MAX, |n| n.parse().unwrap_or_else(|_| die("--half-rate-from <first clip>")));
    // `--half-rate-keep DEGREES`: the odd frames whose halfway point turns a joint further than this from the original are stored too.
    let keep = flag(args, "--half-rate-keep").map_or(1e9, |n| n.parse().unwrap_or_else(|_| die("--half-rate-keep <degrees>")));
    let streams = if args.iter().any(|a| a == "--sparse-streams") {
        if args.iter().any(|a| matches!(a.as_str(), "--hurt-bank" | "--clip-bank-no-blocks" | "--clip-bank-tree" | "--focus-bank")) {
            clippack::Streams::Predictive
        } else { clippack::Streams::Sparse }
    } else if args.iter().any(|a| a == "--delta-streams") {
        if half_from != usize::MAX { die("--delta-streams only accepts full-rate clips"); }
        clippack::Streams::Delta
    } else if args.iter().any(|a| a == "--share-streams") {
        clippack::Streams::Shared
    } else {
        clippack::Streams::Own
    };
    let packed = clippack::pack_blob_half(&blob, half_from, keep, streams);
    match clippack::compare(&blob, &packed) {
        Ok(frames) => println!("clips packed: {} -> {} bytes, {frames} frames decode to the raw frames (half-rate clips: to the rebuilt frames)", blob.len(), packed.len()),
        Err(e) => die(&format!("packed clips differ from the raw ones: {e}")),
    }
    for (clip, frames, stored, worst, mean, moved) in clippack::half_rate_errors(&blob, &packed) {
        println!("half-rate clip {clip}: {frames} frames, {stored} stored; rebuilt frames: largest limb move {moved:.0} model units, joint rotation error largest {worst:.1} degrees, mean {mean:.2}");
    }
    packed
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `oot-extract --check-carried <carrier.prm> <index> <source.prm> <user.prm>`: the carrier's texture `index` is the source cook's
    // texture 0 byte for byte, and the user keeps no texture of its own and draws only that one (the ending's light and shower,
    // carried by Farore's aura; bundle 269's aura carries Din's blue orb).
    if let Some(p) = args.iter().position(|a| a == "--check-carried") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--check-carried <carrier.prm> <index> <source.prm> <user.prm>"));
        let read = |path: String| std::fs::read(&path).unwrap_or_else(|e| die(&format!("read {path}: {e}")));
        let (carrier, source, user) = (read(arg(1)), read(arg(3)), read(arg(4)));
        let index: usize = arg(2).parse().unwrap_or_else(|_| die("--check-carried: index"));
        match prm::check_carried(&carrier, index, &source, &user) {
            Ok(()) => println!("carried: {} texture {index} = {} texture 0, drawn by {}", arg(1), arg(3), arg(4)),
            Err(e) => die(&format!("carried: {} {index} {} {}: {e}", arg(1), arg(3), arg(4))),
        }
        return;
    }
    // `oot-extract --wav-hashes <dump.wav> <window seconds> <windows>`: hashes of the emulator's audio dump.
    if let Some(wav) = flag(&args, "--wav-hashes") {
        let n = |i: usize, d: u32| args.iter().position(|a| a == "--wav-hashes").and_then(|p| args.get(p + i)).and_then(|s| s.parse().ok()).unwrap_or(d);
        match audio_cook::wav_window_hashes(&PathBuf::from(&wav), n(2, 10), n(3, 1000)) {
            Ok(text) => print!("{text}"),
            Err(e) => die(&format!("wav-hashes: {e}")),
        }
        return;
    }
    // `oot-extract --scene-table <scenes.toml> <decomp include/tables dir> <out.rs> [--check]`: the generated runtime scene table
    // (`--check` compares instead of writing).
    if let Some(p) = args.iter().position(|a| a == "--scene-table") {
        let arg = |i: usize| {
            args.get(p + i).cloned().unwrap_or_else(|| die("--scene-table <scenes.toml> <decomp tables dir> <out.rs> [--check]"))
        };
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
        let dir = arg(2);
        let tables = scenes::parse_manifest(&read(&arg(1))).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        let text = scenes::generate(&tables, &read(&format!("{dir}/scene_table.h")), &read(&format!("{dir}/entrance_table.h")))
            .unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        let out = arg(3);
        if args.iter().any(|a| a == "--check") {
            if std::fs::read_to_string(&out).ok().as_deref() != Some(text.as_str()) {
                die(&format!("{out} is stale: run `make scenes`"));
            }
        } else {
            std::fs::write(&out, text).unwrap_or_else(|e| die(&format!("{out}: {e}")));
        }
        return;
    }
    // `oot-extract --scene-resident <scenes.toml> <decomp tables dir> <data dir>`: resident bytes of the manifest; fails above the limit.
    if let Some(p) = args.iter().position(|a| a == "--scene-resident") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-resident <scenes.toml> <decomp tables dir> <data dir>"));
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
        let dir = arg(2);
        let tables = scenes::parse_manifest(&read(&arg(1))).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        let n = scenes::resident_bytes(&tables, &read(&format!("{dir}/scene_table.h")), &read(&format!("{dir}/entrance_table.h")), &arg(3)).unwrap_or_else(|e| die(&e));
        println!("scene-table: {n} B resident (limit {})", scenes::RESIDENT_LIMIT);
        if n > scenes::RESIDENT_LIMIT {
            die("the entrance table outgrew the resident limit: move it into a chunk (docs/adding-a-scene.md)");
        }
        return;
    }
    // `oot-extract --scene-cards <scenes.toml> <decomp tables dir> <rom> <data dir> <segments.csv>`: the place-name card (`data/scenes/<stem>_scene.pln`) of every scene
    // whose title file is not `none`; `--scene-scn` packs it into the scene's chunk.
    if let Some(p) = args.iter().position(|a| a == "--scene-cards") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-cards <scenes.toml> <decomp tables dir> <rom> <data dir> <segments.csv>"));
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
        let all = scenes::scenes_of(&scenes::parse_manifest(&read(&arg(1))).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")))).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        let rom = Rom::load(&PathBuf::from(arg(3)), &PathBuf::from(arg(5))).unwrap_or_else(|e| die(&e.to_string()));
        place_name::write_cards(&all, &read(&format!("{}/scene_table.h", arg(2))), &rom, &arg(4)).unwrap_or_else(|e| die(&format!("scene cards: {e}")));
        return;
    }
    // `oot-extract --scene-scn <scenes.toml> <data dir> <rom> <segments.csv>`: write the scene chunk (spawns, light settings, fixed camera,
    // place-name card, room behaviours) of every scene from its cooked blobs and its rooms' headers.
    if let Some(p) = args.iter().position(|a| a == "--scene-scn") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-scn <scenes.toml> <data dir> <rom> <segments.csv>"));
        let rom = Rom::load(&PathBuf::from(arg(3)), &PathBuf::from(arg(4))).unwrap_or_else(|e| die(&e.to_string()));
        let text = std::fs::read_to_string(arg(1)).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        let all = scenes::scenes_of(&scenes::parse_manifest(&text).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")))).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        for scene in &all {
            let rooms = room_behaviours(scene, &rom).unwrap_or_else(|e| die(&e));
            scenes::write_scn(scene, &arg(2), &rooms).unwrap_or_else(|e| die(&e));
        }
        return;
    }
    // `oot-extract --scene-cook <scenes.toml> <rom> <data dir> <segments.csv> <scene name>...`: cook scenes from their manifest rows alone.
    // `oot-extract --scene-pack-list <scenes.toml>`: "file under data/<TAB>chunk id" lines for those scenes (checked in as scenes/pack.list).
    if let Some(p) = args.iter().position(|a| a == "--scene-cook" || a == "--scene-pack-list") {
        let cook = args[p] == "--scene-cook";
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-cook <scenes.toml> <rom> <data> <segments> [scene...] | --scene-pack-list <scenes.toml>"));
        let text = std::fs::read_to_string(arg(1)).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        let all = scenes::scenes_of(&scenes::parse_manifest(&text).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")))).unwrap_or_else(|e| die(&format!("scenes.toml: {e}")));
        if cook {
            let exe = std::env::current_exe().unwrap_or_else(|e| die(&format!("current exe: {e}")));
            let wanted: Vec<&scenes::Scene> = if args.len() > p + 5 {
                args[p + 5..].iter().map(|name| all.iter().find(|s| s.name == *name || s.konst == *name).unwrap_or_else(|| die(&format!("no scene {name} in the manifest")))).collect()
            } else {
                all.iter().filter(|s| s.chunk_base != 0).collect()
            };
            for scene in wanted {
                scenes::cook(scene, &exe, &arg(2), &arg(4), &arg(3)).unwrap_or_else(|e| die(&e));
            }
        } else {
            for scene in &all {
                for (file, chunk) in scenes::pack_files(scene).into_iter().chain([scenes::scn_file(scene)]) {
                    println!("{file}\t{chunk}");
                }
            }
        }
        return;
    }
    // `oot-extract <rom> --nightmare-sfx-probe <segments.csv>`: what the nightmare's sound sources play.
    if let Some(p) = args.iter().position(|a| a == "--nightmare-sfx-probe") {
        let rom = psx_seq_cook::rom::Rom::load(&PathBuf::from(&args[1]), &PathBuf::from(&args[p + 1])).unwrap_or_else(|e| die(&e.to_string()));
        let data = psx_seq_cook::n64::AudioData::load(&rom).unwrap_or_else(|e| die(&e.to_string()));
        let (data, _) = small_adpcm::as_vadpcm(&data).unwrap_or_else(|e| die(&e));
        print!("{}", nightmare_sfx::report(&data).unwrap_or_else(|e| die(&e)));
        return;
    }
    // `oot-extract <rom> --sfx-probe <segments.csv> <id>...`: what each sound id plays (cartridge data, then with the sound lists as drums).
    if let Some(p) = args.iter().position(|a| a == "--sfx-probe") {
        let rom = psx_seq_cook::rom::Rom::load(&PathBuf::from(&args[1]), &PathBuf::from(&args[p + 1])).unwrap_or_else(|e| die(&e.to_string()));
        let data = psx_seq_cook::n64::AudioData::load(&rom).unwrap_or_else(|e| die(&e.to_string()));
        let (data, _) = small_adpcm::as_vadpcm(&data).unwrap_or_else(|e| die(&e));
        let ids: Vec<u16> = args[p + 2..].iter().map(|a| u16::from_str_radix(a.trim_start_matches("0x"), 16).unwrap_or_else(|_| die(&format!("not a hex id: {a}")))).collect();
        print!("{}", sfx_list::report(&data, &ids).unwrap_or_else(|e| die(&e)));
        return;
    }
    // `oot-extract <rom> --sound-coverage <segments.csv> <root>`: the sound coverage report alone (`sound_coverage.rs`).
    if let Some(p) = args.iter().position(|a| a == "--sound-coverage") {
        let rom = Rom::load(&PathBuf::from(&args[1]), &PathBuf::from(&args[p + 1])).unwrap_or_else(|e| die(&e.to_string()));
        match sound_coverage::check(&rom, &PathBuf::from(&args[p + 2])) {
            Ok(t) => print!("{t}"),
            Err(t) => { print!("{t}"); exit(1) }
        }
        return;
    }
    // `oot-extract <rom> --scene-music <segments.csv> <scene>...`: the sound settings of scene headers.
    if let Some(p) = args.iter().position(|a| a == "--scene-music") {
        let rom = Rom::load(&PathBuf::from(&args[1]), &PathBuf::from(&args[p + 1])).unwrap_or_else(|e| die(&e.to_string()));
        let names: Vec<&str> = args[p + 2..].iter().map(String::as_str).collect();
        print!("{}", scene_music::report(&rom, &names));
        return;
    }
    // `oot-extract --audio-gate <data/audio> <render-hashes.txt> [--update]`: the host render gate.
    if let Some(dir) = flag(&args, "--audio-gate") {
        let hashes = args.iter().position(|a| a == "--audio-gate").and_then(|i| args.get(i + 2)).cloned()
            .unwrap_or_else(|| die("--audio-gate <dir> <hashes-file> [--update]"));
        audio_cook::render_gate(&PathBuf::from(&dir), &PathBuf::from(&hashes), args.iter().any(|a| a == "--update"))
            .unwrap_or_else(|e| die(&format!("audio-gate: {e}")));
        return;
    }
    let mut positionals: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i].starts_with("--") {
            i += 2; // flag + value
        } else {
            positionals.push(args[i].clone());
            i += 1;
        }
    }
    if positionals.is_empty() {
        eprintln!(
            "usage: oot-extract <rom.z64> [<room_name>] --prm <out> [--col <out>] [--trn <out>] [--spawn <out>] [--cs <out>]\n       oot-extract <rom.z64> --skm <out.skm> [--anim <name>] [--audio <dir>] [--segments <csv>]"
        );
        exit(2);
    }
    let rom_path = PathBuf::from(&positionals[0]);
    let segments = flag(&args, "--segments").unwrap_or_else(|| DEFAULT_SEGMENTS.to_string());
    let rom = Rom::load(&rom_path, &PathBuf::from(&segments)).unwrap_or_else(|e| die(&e));

    // Debug aid: list every JFIF image in the ROM (file name, offset, size, SOF dimensions).
    if has_flag(&args, "--find-jfif") {
        for name in rom.file_names() {
            let Ok(bytes) = rom.file_by_name(&name) else { continue };
            let mut at = 0;
            while at + 4 < bytes.len() {
                if bytes[at] == 0xFF && bytes[at + 1] == 0xD8 && bytes[at + 2] == 0xFF {
                    let mut end = at + 2;
                    while end + 1 < bytes.len() && !(bytes[end] == 0xFF && bytes[end + 1] == 0xD9) {
                        end += 1;
                    }
                    // SOF0/SOF2 hold height then width (big endian).
                    let mut dims = (0u16, 0u16);
                    let mut k = at + 2;
                    while k + 9 < end {
                        if bytes[k] != 0xFF {
                            break;
                        }
                        let marker = bytes[k + 1];
                        let len = u16::from_be_bytes([bytes[k + 2], bytes[k + 3]]) as usize;
                        if marker == 0xC0 || marker == 0xC2 {
                            dims = (
                                u16::from_be_bytes([bytes[k + 7], bytes[k + 8]]),
                                u16::from_be_bytes([bytes[k + 5], bytes[k + 6]]),
                            );
                            break;
                        }
                        k += 2 + len;
                    }
                    if dims.0 != 0 {
                        println!("{name} @{at:#x} len {} {}x{}", end - at, dims.0, dims.1);
                    }
                    at = end;
                }
                at += 1;
            }
        }
        return;
    }

    // Debug aid: write a decompressed ROM file (decomp name) to disk.
    if let Some(name) = flag(&args, "--dump-file") {
        let out = flag(&args, "--out").unwrap_or_else(|| die("--dump-file needs --out <path>"));
        let bytes = rom.file_by_name(&name).unwrap_or_else(|e| die(&e));
        std::fs::write(&out, &bytes).unwrap_or_else(|e| die(&e.to_string()));
        println!("{name}: {} bytes -> {out}", bytes.len());
        return;
    }

    // Camera_KeepOn3's setting data (the talk camera), from the code file.
    if let Some(out) = flag(&args, "--camera-talk") {
        let code = rom.file_by_name("code").unwrap_or_else(|error| die(&error));
        let (offset, blob) = camera_data::extract_talk(&code).unwrap_or_else(|error| die(&error));
        std::fs::write(&out, &blob).unwrap_or_else(|error| die(&error.to_string()));
        println!("sSetNormal0ModeTalkData at code+{offset:#x}: {} bytes -> {out}", blob.len());
        return;
    }

    // The attention arrow (`gLockOnArrowDL`, gameplay_keep): model, texture and texgen tables.
    if let Some(out) = flag(&args, "--lock-on-arrow") {
        let keep = rom.file_by_name("gameplay_keep").unwrap_or_else(|error| die(&error));
        let blob = lock_on_arrow::extract(&keep).unwrap_or_else(|error| die(&error));
        std::fs::write(&out, &blob).unwrap_or_else(|error| die(&error.to_string()));
        println!("gLockOnArrowDL: {} bytes -> {out}", blob.len());
        return;
    }

    if let Some(dir) = flag(&args, "--deku-minimaps") {
        let file = |name: &str| rom.file_by_name(name).unwrap_or_else(|error| die(&error));
        let maps = minimap::deku(&file("code"), &file("gameplay_keep"), &file("map_i_static"))
            .unwrap_or_else(|error| die(&error));
        std::fs::create_dir_all(&dir).unwrap_or_else(|error| die(&error.to_string()));
        for (room, map) in maps.iter().enumerate() {
            let path = std::path::Path::new(&dir).join(format!("minimap_ydan_{room}.mmp"));
            std::fs::write(path, map).unwrap_or_else(|error| die(&error.to_string()));
        }
        println!("Deku Tree minimaps: {} textures -> {dir}", maps.len());
        return;
    }

    // The overworld minimap of one area (`Minimap_Draw`): texture, place, compass row and the arrow.
    if let Some(out) = flag(&args, "--minimap") {
        let index = flag(&args, "--minimap-index").and_then(|v| v.parse().ok()).unwrap_or_else(|| die("--minimap-index <n>"));
        let file = |name: &str| rom.file_by_name(name).unwrap_or_else(|error| die(&error));
        let (note, blob) = minimap::extract(&file("code"), &file("gameplay_keep"), &file("map_grand_static"), &file("parameter_static"), index)
            .unwrap_or_else(|error| die(&error));
        std::fs::write(&out, &blob).unwrap_or_else(|error| die(&error.to_string()));
        println!("minimap {note}: {} bytes -> {out}", blob.len());
        return;
    }

    if let Some(out) = flag(&args, "--web-floor-col") {
        let mut segments = Segments::new();
        segments.set(6, rom.file_by_name("object_ydan_objects").unwrap_or_else(|error| die(&error)));
        let blob = col::extract_web_floor_col(&segments)
            .unwrap_or_else(|| die("invalid original gDTWebFloorCol"));
        std::fs::write(&out, &blob).unwrap_or_else(|error| die(&error.to_string()));
        println!("Original object_ydan_objects web COL: {} bytes -> {out}", blob.len());
        return;
    }

    if let Some(out) = flag(&args, "--box-col") {
        let mut segments = Segments::new();
        segments.set(6, rom.file_by_name("object_box").unwrap_or_else(|error| die(&error)));
        let blob = col::extract_box_col(&segments).unwrap_or_else(|| die("invalid original gTreasureChestCol"));
        std::fs::write(&out, &blob).unwrap_or_else(|error| die(&error.to_string()));
        println!("Original object_box COL: {} bytes -> {out}", blob.len());
        return;
    }

    if let Some(path)=flag(&args,"--game-over-ui") {
        let size=pause_ui::extract_game_over(&rom,std::path::Path::new(&path))
            .unwrap_or_else(|e|die(&e));
        println!("Original GameOver bundle: {size} bytes -> {path}");return;
    }
    if let Some(directory) = flag(&args, "--pause-ui") {
        pause_ui::extract(&rom, std::path::Path::new(&directory))
            .unwrap_or_else(|e| die(&e));
        return;
    }

    // The chest light's geometry (`--chest-light-model out --chest-light-curve <ocvl> --draw-setup ...`).
    if let Some(out) = flag(&args, "--chest-light-model") {
        let setup = flag(&args, "--draw-setup")
            .unwrap_or_else(|| die("--chest-light-model needs the actor's --draw-setup"));
        let words: Vec<u32> = setup
            .split(',')
            .map(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16)
                .unwrap_or_else(|_| die("invalid --draw-setup hex word")))
            .collect();
        if words.len() != 6 {
            die("--draw-setup needs six hex words");
        }
        let curve_path = flag(&args, "--chest-light-curve")
            .unwrap_or_else(|| die("--chest-light-model needs --chest-light-curve <ocvl>"));
        let curve = std::fs::read(&curve_path)
            .unwrap_or_else(|e| die(&format!("read {curve_path}: {e}")));
        let setup = material::DrawSetup {
            high: words[0], low: words[1], prim: words[2], env: words[3],
            combine: [words[4], words[5]],
        };
        let blob = chest_light::extract_geometry(&rom, setup, &curve)
            .unwrap_or_else(|| die("unsupported original chest light geometry"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Chest light geometry: {} bytes -> {out}", blob.len());
        return;
    }

    // One SkelCurve animation (`--curve out --obj <dma> --skel-off N --anim-off N`).
    if let Some(out) = flag(&args, "--curve") {
        let obj = flag(&args, "--obj").unwrap_or_else(|| die("--curve needs --obj <dma>"));
        let skel_off = flag(&args, "--skel-off")
            .and_then(|s| parse_usize(&s))
            .unwrap_or_else(|| die("--curve needs --skel-off <offset>"));
        let anim_off = flag(&args, "--anim-off")
            .and_then(|s| parse_usize(&s))
            .unwrap_or_else(|| die("--curve needs --anim-off <offset>"));
        let frames = flag(&args, "--frames")
            .map(|s| parse_usize(&s).and_then(|n| u16::try_from(n).ok())
                .unwrap_or_else(|| die("--frames needs a 16 bit count")));
        let blob = curve::extract(&rom, &obj, skel_off, anim_off, frames)
            .unwrap_or_else(|| die("curve animation extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Curve animation: {} bytes -> {out}", blob.len());
        return;
    }

    // Skeleton extraction is independent of a room/scene.
    if let Some(skm_out) = flag(&args, "--actor-skm") {
        let obj = flag(&args, "--obj").unwrap_or_else(|| die("--actor-skm needs --obj <dma>"));
        let skel_off = flag(&args, "--skel-off")
            .and_then(|s| parse_usize(&s))
            .unwrap_or_else(|| die("--actor-skm needs --skel-off <offset>"));
        let anim_obj = flag(&args, "--anim-obj").unwrap_or_else(|| obj.clone());
        // `--anim-off none`: a mesh drawn with another model's clips (the gold limbs of the Skulltula).
        let anim_list = flag(&args, "--anim-off").unwrap_or_else(|| die("--actor-skm needs --anim-off <offset>"));
        let anim_offs = if anim_list == "none" { Vec::new() } else { parse_usize_list(&anim_list) };
        if anim_offs.is_empty() && anim_list != "none" {
            die("--actor-skm needs at least one --anim-off");
        }
        let mut opts = skm::ActorSkmOptions::default();
        let setup = flag(&args, "--draw-setup")
            .unwrap_or_else(|| die("--actor-skm needs explicit --draw-setup high,low,prim,env,combine0,combine1"));
        let words: Vec<u32> = setup.split(',').map(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"),16)
            .unwrap_or_else(|_| die("invalid --draw-setup hex word"))).collect();
        if words.len() != 6 { die("--draw-setup needs six hex words"); }
        opts.draw_setup = Some(material::DrawSetup { high:words[0], low:words[1],
            prim:words[2], env:words[3], combine:[words[4],words[5]] });
        if let Some(eye_off) = flag(&args, "--eye-off").and_then(|s| parse_usize(&s)) {
            opts.segment_offsets.push((8, eye_off));
            opts.segment_offsets.push((9, eye_off));
        }
        if let Some(alternates) = flag(&args, "--eye-alts") {
            if flag(&args, "--eye-off").is_none() {
                die("--eye-alts requires --eye-off");
            }
            opts.eye_alternates = parse_usize_list(&alternates);
            if opts.eye_alternates.is_empty() {
                die("--eye-alts requires at least one object offset");
            }
        }
        if let Some(seg_offsets) = flag(&args, "--seg-off") {
            opts.segment_offsets.extend(parse_seg_offsets(&seg_offsets));
        }
        opts.allow_large = has_flag(&args, "--allow-large");
        opts.split_limbs = has_flag(&args, "--split-limbs");
        opts.cutout = has_flag(&args, "--cutout");
        opts.prefilter_tiling = flag(&args, "--prefilter-tiling").map_or(0, |n| n.parse().expect("--prefilter-tiling PASSES"));
        if let Some(extra) = flag(&args, "--extra-limb-dl") {
            opts.extra_limb_dls = parse_usize_list(&extra);
        }
        if let Some(alternates) = flag(&args, "--limb-alt") {
            opts.limb_alternates = parse_usize_pairs(&alternates);
        }
        if let Some(face) = flag(&args, "--face-swaps") {
            // `SEG:OFF,OFF/SEG:OFF`: one swap record per segment, in order.
            for record in face.split('/') {
                let Some((segment, offsets)) = record.split_once(':') else { die("--face-swaps wants SEG:OFF,OFF/SEG:OFF") };
                let segment = parse_usize(segment).unwrap_or_else(|| die("--face-swaps: bad segment"));
                opts.face_swaps.push((segment, parse_usize_list(offsets)));
            }
        }
        if let Some(hide) = flag(&args, "--hide-limbs") {
            opts.hide_limbs = parse_usize_list(&hide);
        }
        if let Some(dl_overrides) = flag(&args, "--dl-override") {
            opts.dl_overrides = parse_usize_pairs(&dl_overrides);
        }
        if let Some(resources) = flag(&args, "--resource-seg") {
            for item in resources.split(',') {
                let words: Vec<_> = item.split(':').collect();
                if words.len() != 3 { die("--resource-seg needs segment:dma:offset"); }
                let segment = parse_usize(words[0]).unwrap_or_else(|| die("invalid resource segment"));
                let offset = parse_usize(words[2]).unwrap_or_else(|| die("invalid resource offset"));
                opts.resource_segments.push((segment, words[1].to_owned(), offset));
            }
        }
        if let Some(resources) = flag(&args, "--limb-resource") {
            opts.limb_resources = parse_usize_pairs(&resources);
        }
        if let Some(eyes) = flag(&args, "--resource-eyes") {
            let words: Vec<_> = eyes.split(':').collect();
            if words.len() != 3 { die("--resource-eyes needs dma:segment:offset,offset"); }
            let segment = parse_usize(words[1]).unwrap_or_else(|| die("invalid eye segment"));
            opts.resource_eyes = Some((words[0].to_owned(), segment, parse_usize_list(words[2])));
        }
        // `--empty-seg 8`: segments bound to a lone G_ENDDL, see ActorSkmOptions.
        if let Some(list) = flag(&args, "--empty-seg") {
            opts.empty_segments = parse_usize_list(&list).into_iter().filter(|&seg| seg < 16).collect();
        }
        // `--env-seg 8=0,130,70;9=110,170,20`: segments bound to a
        // SETENVCOLOR + ENDDL stub (alpha 255), see ActorSkmOptions.
        if let Some(list) = flag(&args, "--env-seg") {
            for item in list.split(';') {
                let Some((seg, rgb)) = item.split_once('=') else {
                    continue;
                };
                let seg: usize = seg.trim().parse().unwrap_or(16);
                let c: Vec<u8> = rgb.split(',').filter_map(|v| v.trim().parse().ok()).collect();
                if seg < 16 && c.len() == 3 {
                    opts.env_segments.push((seg, [c[0], c[1], c[2], 255]));
                }
            }
        }
        let build = skm::build_actor_skm(&rom, &obj, skel_off, &anim_obj, &anim_offs, &opts)
            .unwrap_or_else(|| die("actor SKM extraction failed"));
        // `--pack-clips`: the clips bit-packed per channel, every frame proved against the raw one (lossless).
        let blob = pack_clips_if(&args, build.to_bytes());
        if let Err(e) = std::fs::write(&skm_out, &blob) {
            die(&format!("write {skm_out}: {e}"));
        }
        println!("SKM (actor): {} bytes -> {skm_out}", blob.len());
        skm_extras(&args, &build, &obj);
        return;
    }
    if let Some(out) = flag(&args, "--shield-bank") {
        let blob = skm::build_shield_bank(&rom).unwrap_or_else(|| die("native child Shield bank extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Child Shield bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--sling-bank") {
        let blob = skm::build_sling_bank(&rom).unwrap_or_else(|| die("child first person Slingshot bank extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Child first person Slingshot bank: {} bytes -> {out}", blob.len());
        if let Some(arm) = skm::build_sling_arm(&rom) {
            skm_extras(&args, &arm, "sling arm");
        }
        return;
    }
    if let Some(out) = flag(&args, "--hurt-bank") {
        let blob=skm::build_hurt_bank(&rom).unwrap_or_else(||die("native child hurt bank extraction failed"));let blob=pack_clips_if(&args,blob);
        std::fs::write(&out,&blob).unwrap_or_else(|e|die(&format!("write {out}: {e}")));
        println!("Child hurt bank: {} bytes -> {out}",blob.len());return;
    }
    if let Some(out) = flag(&args, "--target-guard-bank") {
        let blob = skm::build_target_guard_bank(&rom)
            .unwrap_or_else(|| die("targeting guard bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Targeting guard bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--crouch-guard-bank") {
        let blob = skm::build_crouch_guard_bank(&rom)
            .unwrap_or_else(|| die("crouch guard bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Crouch guard bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--guard-bank") {
        let blob = skm::build_guard_bank(&rom).unwrap_or_else(|| die("native child guard bank extraction failed"));let blob=pack_clips_if(&args,blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Child guard bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out)=flag(&args,"--focus-bank"){
        let blob=skm::build_focus_bank(&rom).unwrap_or_else(||die("native child focus bank extraction failed"));let blob=pack_clips_if(&args,blob);
        std::fs::write(&out,&blob).unwrap_or_else(|e|die(&format!("write {out}: {e}")));
        println!("Native child focus bank: {} bytes -> {out}",blob.len());return;
    }
    for (name, free, climb, push) in [("--ledge-bank", false, false, true), ("--ledge-bank-free", true, false, true), ("--ledge-bank-climb", false, true, true), ("--ledge-bank-climb-free", true, true, true), ("--ledge-bank-climb-lean", false, true, false), ("--ledge-bank-climb-lean-free", true, true, false)] {
        if let Some(out) = flag(&args, name) {
            let blob = skm::build_ledge_bank(&rom, free, climb, push).unwrap_or_else(|| die("native ledge bank extraction failed"));let blob=pack_clips_if(&args,blob);
            std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
            println!("Native ledge bank ({}{}): {} bytes -> {out}", if free { "free hands" } else { "weapon in hand" }, if climb && push { ", with the climb and push clips" } else if climb { ", with the climb clips only" } else { "" }, blob.len());
            return;
        }
    }
    if let Some(out) = flag(&args, "--dive-bank") {
        let blob = skm::build_dive_bank(&rom).unwrap_or_else(|| die("dive bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Dive bank (swim_deep_start, swim_deep_end): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--clip-bank") {
        let blob = skm::build_clip_bank(&rom).unwrap_or_else(|| die("universal clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Universal clip bank (weapon variant clips 0..=26, empty-hand variants 27..=32): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--clip-bank-no-blocks") {
        let blob = skm::build_clip_bank_without_blocks(&rom).unwrap_or_else(|| die("clip bank without blocks extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Clip bank without the block clips (19..=26, 30..=32 empty): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--clip-bank-lair") {
        let blob = skm::build_clip_bank_lair(&rom).unwrap_or_else(|| die("lair clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Lair clip bank (block, ledge, climb, swim and slope clips empty): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--clip-bank-tree") {
        let blob = skm::build_clip_bank_tree(&rom).unwrap_or_else(|| die("Deku Tree clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Deku Tree clip bank (slope clips empty): {} bytes -> {out}", blob.len());
        return;
    }
    // Diagnosis: which ROM file (decompressed) holds the bytes of `--find-bytes <file>`; prints `name offset`.
    if let Some(needle_path) = flag(&args, "--find-bytes") {
        let needle = std::fs::read(&needle_path).unwrap_or_else(|e| die(&format!("read {needle_path}: {e}")));
        if needle.len() < 16 {
            die("--find-bytes needs at least 16 bytes");
        }
        for name in rom.file_names() {
            let Ok(data) = rom.file_by_name(&name) else { continue };
            let mut from = 0;
            while from + needle.len() <= data.len() {
                match data[from..].windows(needle.len()).position(|w| w == needle.as_slice()) {
                    Some(p) => {
                        println!("{name} {:#x} (file size {:#x})", from + p, data.len());
                        from += p + 1;
                    }
                    None => break,
                }
            }
        }
        return;
    }
    if let Some(out) = flag(&args, "--lair-door-bank") {
        let blob = tree_door::extract_lair(&rom).unwrap_or_else(|| die("lair door bank extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Lair door bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--gohma-bank") {
        let mut blob = gohma::build_bank(&rom).unwrap_or_else(|| die("Gohma bank extraction failed"));
        // Her name card follows the bank (the bank's own length is in its header): read with it on entering the lair.
        let card = place_name::boss_card(&rom).unwrap_or_else(|e| die(&format!("Gohma title card: {e}")));
        let bank = blob.len();
        blob.extend_from_slice(&card);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Gohma bank: {bank} bytes, title card {} x {} ({} bytes) -> {out}", card[2], card[3], card.len());
        return;
    }
    if let Some(out) = flag(&args, "--tree-door-bank") {
        let blob = tree_door::extract(&rom).unwrap_or_else(|| die("native tree door extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Native tree door bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--tree-mouth-bank") {
        let blob = treemouth::extract_bank(&rom)
            .unwrap_or_else(|| die("Deku Tree mouth bank extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Deku Tree mouth bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--opening-bank") {
        let blob = skm::build_opening_bank(&rom).unwrap_or_else(|| die("opening clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Opening clip bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--ending-link-bank") {
        let blob = skm::build_ending_link_bank(&rom).unwrap_or_else(|| die("ending Link clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Ending Link clip bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--farewell-link-bank") {
        let blob = skm::build_farewell_link_bank(&rom).unwrap_or_else(|| die("farewell Link clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Farewell Link clip bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--ocarina-voice") {
        let line = audio_cook::cook_ocarina_voice(&rom_path, &PathBuf::from(&segments), &PathBuf::from(&out))
            .unwrap_or_else(|e| die(&format!("ocarina voice: {e}")));
        println!("{line} -> {out}");
        return;
    }
    if let Some(out) = flag(&args, "--ocarina-labels") {
        let blob = hud::extract_ocarina_labels(&rom).unwrap_or_else(|| die("ocarina label extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Ocarina B labels: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--ocarina-bank") {
        let blob = skm::build_ocarina_bank(&rom).unwrap_or_else(|| die("ocarina clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Ocarina clip bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--door-surprise-bank") {
        let blob = skm::build_door_surprise_bank(&rom)
            .unwrap_or_else(|| die("native door surprise bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Native door surprise bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--lair-link-bank") {
        let blob = skm::build_lair_link_bank(&rom).unwrap_or_else(|| die("lair Link clip bank extraction failed"));
        let blob = pack_clips_if(&args, blob);
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Lair Link clip bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--sword-bank") {
        let blob = skm::build_sword_bank(&rom).unwrap_or_else(|| die("sword bank extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Sword bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--dekubaba-bank") {
        let blob = skm::build_dekubaba_bank(&rom).unwrap_or_else(|| die("native Deku Baba bank extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Deku Baba bank: {} bytes -> {out}", blob.len());
        // The body (part 0) alone, for the bank's own consistency test:
        // "DBB1", six part lengths, then the parts.
        if let Some(body_out) = flag(&args, "--dekubaba-body") {
            let length = u32::from_le_bytes(blob[4..8].try_into().unwrap()) as usize;
            let start = 4 + 6 * 4;
            std::fs::write(&body_out, &blob[start..start + length])
                .unwrap_or_else(|e| die(&format!("write {body_out}: {e}")));
            println!("Deku Baba body: {length} bytes -> {body_out}");
        }
        return;
    }
    if let Some(out) = flag(&args, "--grass-bank") {
        let inputs = flag(&args, "--grass-models").unwrap_or_else(|| die("--grass-bank needs bush,grass,stump PRMs"));
        let parts: Vec<_> = inputs.split(',').map(|path| std::fs::read(path)
            .unwrap_or_else(|e| die(&format!("read {path}: {e}")))).collect();
        if parts.len() != 3 || parts.iter().any(|p| p.len() % 4 != 0 || p.get(..3) != Some(b"PRM")) {
            die("grass bank needs three aligned original PRMs");
        }
        let mut blob = Vec::from(&b"GKB1"[..]);
        for part in &parts { blob.extend_from_slice(&(part.len() as u32).to_le_bytes()); }
        for part in &parts { blob.extend_from_slice(part); }
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("Grass bank: {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(skm_out) = flag(&args, "--skm") {
        let anim = flag(&args, "--anim").unwrap_or_else(|| "idle".to_string());
        // --skeleton picks the object DMA file: default child Link (gameplay), or
        // object_link_boy = adult Link, the faithful title Epona rider.
        let skel = flag(&args, "--skeleton").unwrap_or_else(|| skm::SKELETON_DMA_FILE.to_string());
        // `--equip <state>` picks the hand / sheath limb DLs the gameplay draw
        // override would select (see `skm::LinkEquip`); default = the table's.
        let equip = match flag(&args, "--equip") {
            Some(e) => skm::LinkEquip::parse(&e)
                .unwrap_or_else(|| die("--equip: table | newgame | kokiri | kokiri-deku | title-adult")),
            None => skm::LinkEquip::Table,
        };
        let _ = anim;
        let build = skm::build_skm(&rom, &skel, equip).unwrap_or_else(|| die("SKM extraction failed"));
        let blob = pack_clips_if(&args, build.to_bytes());
        if let Err(e) = std::fs::write(&skm_out, &blob) {
            die(&format!("write {skm_out}: {e}"));
        }
        println!("SKM: {} bytes -> {skm_out} (equip {equip:?})", blob.len());
        skm_extras(&args, &build, &skel);
        return;
    }

    // Audio (sequenced music and sound effects) is room-independent: cooked through the SDK's
    // clean-room psx-seq-cook, one directory out.
    if let Some(dir) = flag(&args, "--audio") {
        audio_cook::cook_audio(&rom_path, &PathBuf::from(&segments), &PathBuf::from(&dir))
            .unwrap_or_else(|e| die(&format!("audio: {e}")));
        println!("audio cooked -> {dir}");
        // Every sound the ported code can ask for, per phase, against what the phase carries (`sound_coverage.rs`).
        let out = PathBuf::from(&dir);
        let root = out.parent().and_then(|d| d.parent()).map(PathBuf::from).unwrap_or_default();
        let (text, ok) = match sound_coverage::check(&rom, &root) {
            Ok(t) => (t, true),
            Err(t) => (t, false),
        };
        std::fs::write(out.join("sound-coverage.txt"), &text).unwrap_or_else(|e| die(&format!("sound-coverage.txt: {e}")));
        if !ok {
            die(&format!("sound coverage: gaps, see {}", out.join("sound-coverage.txt").display()));
        }
        return;
    }

    // Font atlas extraction is also room-independent.
    if let Some(fnt_out) = flag(&args, "--fnt") {
        let blob = font::extract_font(&rom).unwrap_or_else(|| die("FNT extraction failed"));
        if let Err(e) = std::fs::write(&fnt_out, &blob) {
            die(&format!("write {fnt_out}: {e}"));
        }
        println!("FNT v{}: {} bytes -> {fnt_out}", blob[3], blob.len());
        return;
    }

    // NES (English) message text, also room-independent. `--msg-dump <n>` prints
    // the first n decoded messages (to choose one); `--msg <out> [--textid 0xNN]`
    // writes one message as an OMSG blob.
    if let Some(n) = flag(&args, "--msg-dump") {
        msg::dump_messages(&rom, n.parse().unwrap_or(40));
        return;
    }
    // Gameplay HUD heart sprite (gHeartFullTex), room-independent.
    if let Some(out)=flag(&args,"--hud-health"){
        let blob=hud::extract_heart_parts(&rom).unwrap_or_else(||die("native partial heart extraction failed"));
        std::fs::write(&out,&blob).unwrap_or_else(|e|die(&format!("write {out}: {e}")));
        println!("Native health HUD: {} bytes -> {out}",blob.len());return;
    }
    if let Some(out) = flag(&args, "--hud-heart") {
        let blob =
            hud::extract_heart(&rom).unwrap_or_else(|| die("heart sprite extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR (heart): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--hud-rupee") {
        let blob = hud::extract_rupee_icon(&rom).unwrap_or_else(|| die("rupee icon extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR (rupee icon): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--hud-digits") {
        let blob = hud::extract_counter_digits(&rom).unwrap_or_else(|| die("counter digits extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR (counter digits): {} bytes -> {out}", blob.len());
        return;
    }
    // Navi's wing quads and textures from EnElf's assets (navi_fx.rs).
    if let Some(out) = flag(&args, "--navi-fx") {
        let blob = navi_fx::extract(&rom).unwrap_or_else(|| die("Navi effect extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("NFX2 (Navi): {} bytes -> {out}", blob.len());
        return;
    }
    // EffectSsHitMark's pictures (hit_mark.rs).
    if let Some(out) = flag(&args, "--hit-mark") {
        let blob = hit_mark::extract(&rom).unwrap_or_else(|| die("hit mark extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("HMK1 (hit marks): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--item-icons") {
        let blob = hud::extract_item_icons(&rom).unwrap_or_else(|| die("item icon extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("ITM1 (stick, nut, slingshot, fairy ocarina icons and ammo digits): {} bytes -> {out}", blob.len());
        return;
    }
    // Gameplay HUD button / label atlas and the textbox backgrounds.
    if let Some(out) = flag(&args, "--hud-buttons") {
        let blob = hud::extract_hud_buttons(&rom).unwrap_or_else(|| die("HUD button atlas extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR (hud buttons): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--hud-textbox") {
        let blob = hud::extract_hud_textbox(&rom).unwrap_or_else(|| die("textbox background extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR x2 (textbox black + wooden): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--shadow-textures") {
        let blob = hud::extract_shadows(&rom).unwrap_or_else(|| die("shadow texture extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR x2 (circle + foot shadow): {} bytes -> {out}", blob.len());
        return;
    }
    // Title-screen moon sprite (gMoonTex, gameplay_keep).
    if let Some(out) = flag(&args, "--moon") {
        let blob = hud::extract_moon(&rom).unwrap_or_else(|| die("moon sprite extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR (moon): {} bytes -> {out}", blob.len());
        return;
    }
    // Room actor list. `--actors-dump` prints the room's actors (choose which to
    // render); `--actors <out>` writes the list as an OACT blob. The room name is
    // the positional (e.g. `oot-extract rom spot04_room_0 --actors-dump`).
    // `--actors-layer N` with `--actors-dump` or `--actors <out>` reads scene layer N's list instead of the default one.
    // `--actors-ring-rebase` with `--actors-layer`: the layer's actors on its rock ring's spawner move to the default layer's ring,
    // the one the room mesh bakes (see `actor::extract_actors`).
    let layer: Option<usize> = flag(&args, "--actors-layer").and_then(|v| v.parse().ok());
    if args.iter().any(|a| a == "--actors-dump") {
        let room = positionals
            .get(1)
            .map(|s| s.as_str())
            .unwrap_or("spot04_room_0");
        if let Some(layer) = layer {
            match actor::room_actors_layer(&rom, room, layer) {
                Some(list) => {
                    for (i, a) in list.iter().enumerate() {
                        eprintln!("  [{i:2}] id=0x{:04X} pos=({:6},{:6},{:6}) rotY={:6} params=0x{:04X}", a.id, a.pos[0], a.pos[1], a.pos[2], a.rot[1], a.params);
                    }
                }
                None => eprintln!("actor: {room} has no layer {layer}"),
            }
            return;
        }
        actor::dump_actors(&rom, room);
        return;
    }
    if let Some(out) = flag(&args, "--actors") {
        let room = positionals
            .get(1)
            .cloned()
            .unwrap_or_else(|| die("--actors needs a room-name positional"));
        let blob =
            actor::extract_actors(&rom, &room, layer, has_flag(&args, "--actors-ring-rebase")).unwrap_or_else(|| die("actor extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OACT: {} bytes -> {out}", blob.len());
        return;
    }
    // File-select "Please Select a File" header sprite (gFileSelPleaseSelectAFileENGTex).
    if let Some(out) = flag(&args, "--filesel-header") {
        let blob = hud::extract_filesel_header(&rom)
            .unwrap_or_else(|| die("file-select header extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSPR (filesel header): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(dir) = flag(&args, "--filesel-sprites") {
        // The real file-select buttons / controls strip / selection highlight
        // (ovl_file_choose CM_MAIN). Writes <dir>/filesel_<name>.ospr for each.
        let mut put = |name: &str, blob: Option<Vec<u8>>| {
            let b = blob.unwrap_or_else(|| die(&format!("filesel {name} extraction failed")));
            let p = format!("{dir}/filesel_{name}.ospr");
            if let Err(e) = std::fs::write(&p, &b) {
                die(&format!("write {p}: {e}"));
            }
            println!("OSPR (filesel {name}): {} bytes -> {p}", b.len());
        };
        put("file1", hud::extract_filesel_file1(&rom));
        put("file2", hud::extract_filesel_file2(&rom));
        put("file3", hud::extract_filesel_file3(&rom));
        put("copy", hud::extract_filesel_copy(&rom));
        put("erase", hud::extract_filesel_erase(&rom));
        put("options", hud::extract_filesel_options(&rom));
        put("controls", hud::extract_filesel_controls(&rom));
        put("highlight", hud::extract_filesel_highlight(&rom));
        // The window behind them (gFileSelWindow1Tex..20Tex): its own format, see hud::extract_filesel_window.
        let window = hud::extract_filesel_window(&rom).unwrap_or_else(|| die("filesel window extraction failed"));
        let p = format!("{dir}/filesel_window.ofsw");
        if let Err(e) = std::fs::write(&p, &window) {
            die(&format!("write {p}: {e}"));
        }
        println!("OFSW (filesel window): {} bytes -> {p}", window.len());
        // The name entry keyboard and the file confirmation art (z_file_nameset.c, z_file_choose.c select mode).
        let names = hud::extract_filesel_names(&rom).unwrap_or_else(|| die("filesel name entry extraction failed"));
        let p = format!("{dir}/filesel_names.ofsn");
        if let Err(e) = std::fs::write(&p, &names) {
            die(&format!("write {p}: {e}"));
        }
        println!("OFSN (filesel name entry): {} bytes -> {p}", names.len());
        return;
    }
    // `--msg-bank out --textids a,b,c`: several whole dialogues in one chunk. "HTX1", the count (u32), then per text its id (u16),
    // two zero bytes and its length (u32); the blobs follow in order, each padded to a multiple of 4.
    if let Some(bank_out) = flag(&args, "--msg-bank") {
        let ids = flag(&args, "--textids").unwrap_or_else(|| die("--msg-bank needs --textids"));
        let ids: Vec<u16> = ids.split(',').map(|s| parse_u16(s.trim()).unwrap_or_else(|| die("bad text id"))).collect();
        let blobs: Vec<Vec<u8>> = ids.iter().map(|&id| msg::extract_dialogue(&rom, id)
            .unwrap_or_else(|| die("MSG extraction failed (textId not found?)"))).collect();
        // `--elf-spots <prefix>`: one more entry, id 0xFFFF, the Navi spots (Elf_Msg 0x11B, Elf_Msg2 0x173) of `<prefix>0.oact` ..
        // `<prefix>11.oact`: per spot its room (u16), two zero bytes and its 16-byte OACT entry (`game/src/navi.rs` elf_msg).
        let (mut ids, mut blobs) = (ids, blobs);
        if let Some(prefix) = flag(&args, "--elf-spots") {
            let mut rows = Vec::new();
            for room in 0..12u16 {
                let path = format!("{prefix}{room}.oact");
                let Ok(oact) = std::fs::read(&path) else { continue };
                let count = usize::from(u16::from_le_bytes([oact[6], oact[7]]));
                for entry in oact[8..].chunks_exact(16).take(count) {
                    if matches!(u16::from_le_bytes([entry[0], entry[1]]), 0x11B | 0x173) {
                        rows.extend_from_slice(&room.to_le_bytes());
                        rows.extend_from_slice(&[0, 0]);
                        rows.extend_from_slice(entry);
                    }
                }
            }
            if rows.is_empty() { die("--elf-spots: no Navi spot in the rooms"); }
            ids.push(0xFFFF);
            blobs.push(rows);
        }
        let mut out = b"HTX1".to_vec();
        out.extend_from_slice(&(ids.len() as u32).to_le_bytes());
        for (id, blob) in ids.iter().zip(&blobs) {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        }
        for blob in &blobs { out.extend_from_slice(blob); while out.len() % 4 != 0 { out.push(0); } }
        if let Err(e) = std::fs::write(&bank_out, &out) { die(&format!("write {bank_out}: {e}")); }
        println!("HTX1: {} texts, {} bytes -> {bank_out}", ids.len(), out.len());
        return;
    }
    if let Some(msg_out) = flag(&args, "--msg") {
        let id = flag(&args, "--textid")
            .and_then(|s| parse_u16(&s))
            .unwrap_or(DEFAULT_MSG_TEXTID);
        let blob = msg::extract_dialogue(&rom, id)
            .unwrap_or_else(|| die("MSG extraction failed (textId not found?)"));
        if let Err(e) = std::fs::write(&msg_out, &blob) {
            die(&format!("write {msg_out}: {e}"));
        }
        println!(
            "OMSG v{}: {} bytes (textId 0x{id:04X}) -> {msg_out}",
            u16::from_le_bytes([blob[4], blob[5]]), blob.len()
        );
        return;
    }

    if let Some(output) = flag(&args, "--path") {
        let scene = flag(&args, "--scene").unwrap_or_else(|| die("--path requires --scene"));
        let index = flag(&args, "--path-index").and_then(|s| parse_usize(&s))
            .unwrap_or_else(|| die("--path requires --path-index"));
        let blob = path::extract(&rom, &scene, index).unwrap_or_else(|| die("native scene path extraction failed"));
        std::fs::write(&output, &blob).unwrap_or_else(|error| die(&format!("write {output}: {error}")));
        println!("OPTH: {} bytes -> {output}", blob.len());
        return;
    }

    // Epona's bind-pose mesh (the title-screen horse). Room-independent: parses
    // gEponaSkel from object_horse (segment 6) and bakes the SKIN skeleton's
    // bind pose into a PRM v3 blob the room renderer can draw.
    if let Some(epona_out) = flag(&args, "--epona") {
        let blob = skin::extract_epona(&rom).unwrap_or_else(|| die("Epona extraction failed"));
        if let Err(e) = std::fs::write(&epona_out, &blob) {
            die(&format!("write {epona_out}: {e}"));
        }
        match crate::prm::summary(&blob) {
            Some(s) => println!("PRM v3 (Epona): {} bytes -> {epona_out}\n  {s}", blob.len()),
            None => println!("PRM v3 (Epona): {} bytes -> {epona_out}", blob.len()),
        }
        return;
    }

    // Epona's galloping animation, baked frame-by-frame into a PRMA vertex
    // flipbook (all skinning done at build time; runtime just swaps position
    // arrays). Room-independent: parses gEponaGallopingAnim + gEponaSkel from
    // object_horse (segment 6).
    if let Some(anim_out) = flag(&args, "--epona-anim") {
        let blob =
            skin::extract_epona_anim(&rom).unwrap_or_else(|| die("Epona anim extraction failed"));
        write_prma_blob(&anim_out, blob, "Epona gallop");
        return;
    }

    // Epona's title gallop as a skinned skeleton (PRMK), posed and skinned at runtime like the nightmare's horses.
    if let Some(out) = flag(&args, "--epona-skin") {
        let blob = skin::extract_epona_skin(&rom).unwrap_or_else(|| die("Epona skin extraction failed"));
        write_prmk_blob(&out, blob, "Epona");
        return;
    }

    // Zelda and Ganondorf nightmare horses, both real SKIN assets from En_Viewer's opening actor data, cooked as skeletons with
    // their skin and animations (PRMK) and posed and skinned at runtime. Their bases keep the real texture table; the runtime
    // uploads both horses into the actor VRAM band.
    if let Some(out) = flag(&args, "--zelda-horse-skin") {
        let blob = skin::extract_zelda_horse_skin(&rom)
            .unwrap_or_else(|| die("Zelda horse skin extraction failed"));
        write_prmk_blob(&out, blob, "Zelda horse");
        return;
    }
    if let Some(out) = flag(&args, "--ganon-horse-skin") {
        let blob = skin::extract_ganon_horse_skin(&rom)
            .unwrap_or_else(|| die("Ganon horse skin extraction failed"));
        write_prmk_blob(&out, blob, "Ganon horse");
        return;
    }

    if let Some(out) = flag(&args, "--ganon-gallop-skin") {
        let blob = skin::extract_ganon_gallop_skin(&rom)
            .unwrap_or_else(|| die("Ganon horse gallop skin extraction failed"));
        write_prmk_blob(&out, blob, "Ganon horse gallop");
        return;
    }
    // Ganondorf's cape (ovl_En_Ganon_Mant): see `mant.rs`.
    if let Some(out) = flag(&args, "--ganon-mant") {
        let blob = mant::extract(&rom).unwrap_or_else(|| die("Ganondorf cape extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("Ganondorf cape: {} bytes -> {out}", blob.len());
        return;
    }

    // Title-screen texture pack (room-independent).
    if let Some(ttl_out) = flag(&args, "--ttl") {
        let blob = title::extract_title(&rom).unwrap_or_else(|| die("TTL extraction failed"));
        if let Err(e) = std::fs::write(&ttl_out, &blob) {
            die(&format!("write {ttl_out}: {e}"));
        }
        println!("TTL v1: {} bytes -> {ttl_out}", blob.len());
        return;
    }

    // ConsoleLogo "Nintendo" word (nintendo_rogo_static), as a TTL blob.
    if let Some(rogo_out) = flag(&args, "--rogo") {
        let blob = title::extract_rogo(&rom).unwrap_or_else(|| die("rogo extraction failed"));
        if let Err(e) = std::fs::write(&rogo_out, &blob) {
            die(&format!("write {rogo_out}: {e}"));
        }
        println!("TTL v1 (rogo): {} bytes -> {rogo_out}", blob.len());
        return;
    }

    // Title-screen cutscene camera (the Hyrule Field intro fly-through) +
    // Epona path. Room-independent: parses gHyruleFieldTitleScreenCs from
    // spot00_scene directly.
    if let Some(out) = flag(&args, "--titlecam") {
        let blob =
            cutscene::extract_title_cam(&rom).unwrap_or_else(|| die("titlecam extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OTCM v1: {} bytes -> {out}", blob.len());
        return;
    }

    // Link's House new-game opening cutscene camera (cutsceneIndex == CS_INDEX_1,
    // altHeaders[4] of link_home_scene). Room-independent like --titlecam.
    if let Some(out) = flag(&args, "--linkhome-cs") {
        let blob = cutscene::extract_links_house_opening(&rom)
            .unwrap_or_else(|| die("linkhome-cs extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!(
            "OTCM v1 (link's house opening): {} bytes -> {out}",
            blob.len()
        );
        return;
    }

    // Link's House first intro beat: sleeping Link + opening narration
    // (`gLinkHouseIntroSleepCs`, CS_INDEX_1/layer 5).
    if let Some(out) = flag(&args, "--linkhome-sleep-cs") {
        let blob = cutscene::extract_links_house_sleep(&rom)
            .unwrap_or_else(|| die("linkhome-sleep-cs extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!(
            "OTCM v1 (link's house sleep intro): {} bytes -> {out}",
            blob.len()
        );
        return;
    }

    // Link's House post-Navi beat: Navi wakes Link
    // (`gLinkHouseIntroWakeUpCs`, CS_INDEX_0/layer 4).
    if let Some(out) = flag(&args, "--linkhome-wakeup-cs") {
        let blob = cutscene::extract_links_house_wakeup(&rom)
            .unwrap_or_else(|| die("linkhome-wakeup-cs extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!(
            "OTCM v1 (link's house wake-up intro): {} bytes -> {out}",
            blob.len()
        );
        return;
    }

    // Kokiri Forest new-game Navi flythrough
    // (`gKokiriForestIntroNaviFlyingCs` in spot04_scene), room-independent like
    // --titlecam. This is the outdoor opening between the Deku Tree/Navi dialogue
    // and Link's House.
    // Saria's greeting outside Link's House (`gKokiriForestSariaGreetingCs`): the OTCM blob, and with `--cs-script` the script's
    // own bytes (text and MISC commands, read by the game's cutscene player).
    // A slice script's own commands (text, fades, music, light, rumble, MISC, destination), read by the game's cutscene reader:
    // `--cs-script-of NAME --cs-script OUT` (names in `cutscene::named_script`).
    if let Some(name) = flag(&args, "--cs-script-of") {
        let out = flag(&args, "--cs-script").unwrap_or_else(|| die("--cs-script-of needs --cs-script OUT"));
        let script = cutscene::named_script(&rom, &name)
            .unwrap_or_else(|| die(&format!("cutscene script {name} extraction failed")));
        if let Err(e) = std::fs::write(&out, &script) {
            die(&format!("write {out}: {e}"));
        }
        println!("cutscene script ({name}): {} bytes -> {out}", script.len());
        return;
    }
    if let Some(out) = flag(&args, "--kokiri-saria-greeting-cs") {
        let (otcm, script) = cutscene::extract_kokiri_saria_greeting(&rom)
            .unwrap_or_else(|| die("kokiri-saria-greeting-cs extraction failed"));
        if let Err(e) = std::fs::write(&out, &otcm) {
            die(&format!("write {out}: {e}"));
        }
        if let Some(script_out) = flag(&args, "--cs-script") {
            if let Err(e) = std::fs::write(&script_out, &script) {
                die(&format!("write {script_out}: {e}"));
            }
            println!("cutscene script: {} bytes -> {script_out}", script.len());
        }
        println!("OTCM v1 (kokiri saria greeting): {} bytes -> {out}", otcm.len());
        return;
    }

    // `--scene-layer-cs <scene file> <layer> <otcm out> <script out>`: the cutscene script a scene layer plays on arrival (the
    // layer's alternate header, SCENE_CMD_CUTSCENE_DATA), as the OTCM blob (player-relative cameras kept) and the script's bytes.
    if let Some(p) = args.iter().position(|a| a == "--scene-layer-cs") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-layer-cs <scene file> <layer> <otcm out> <script out>"));
        let layer = parse_usize(&arg(2)).unwrap_or_else(|| die("invalid layer"));
        let (otcm, script, off) = cutscene::extract_scene_layer_cs(&rom, &arg(1), layer)
            .unwrap_or_else(|| die(&format!("{} layer {layer}: no cutscene script", arg(1))));
        for (path, blob) in [(arg(3), &otcm), (arg(4), &script)] {
            std::fs::write(&path, blob).unwrap_or_else(|e| die(&format!("write {path}: {e}")));
        }
        println!("{} layer {layer}: script at {off:#x}, OTCM {} bytes, script {} bytes", arg(1), otcm.len(), script.len());
        return;
    }
    // `--scene-offset-cs <scene file> <offset> <otcm out> <script out>`: the script at an offset of a scene file (an entrance
    // cutscene, sEntranceCutsceneTable), as --scene-layer-cs writes a layer's.
    if let Some(p) = args.iter().position(|a| a == "--scene-offset-cs") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-offset-cs <scene file> <offset> <otcm out> <script out>"));
        let off = parse_usize(&arg(2)).unwrap_or_else(|| die("invalid offset"));
        let (otcm, script) = cutscene::extract_scene_offset_cs(&rom, &arg(1), off)
            .unwrap_or_else(|| die(&format!("{} {off:#x}: no cutscene script", arg(1))));
        for (path, blob) in [(arg(3), &otcm), (arg(4), &script)] {
            std::fs::write(&path, blob).unwrap_or_else(|e| die(&format!("write {path}: {e}")));
        }
        println!("{} script at {off:#x}: OTCM {} bytes, script {} bytes", arg(1), otcm.len(), script.len());
        return;
    }
    // `--scene-layer-env <scene file> <layer> <out>`: the light settings of a scene layer's own header (OENV), the list that layer's
    // cutscene `CS_CMD_LIGHT_SETTING`s index.
    if let Some(p) = args.iter().position(|a| a == "--scene-layer-env") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-layer-env <scene file> <layer> <out>"));
        let layer = parse_usize(&arg(2)).unwrap_or_else(|| die("invalid layer"));
        let blob = env::extract_layer_env(&rom, &arg(1), layer).unwrap_or_else(|| die(&format!("{} layer {layer}: no light settings", arg(1))));
        std::fs::write(arg(3), &blob).unwrap_or_else(|e| die(&format!("write {}: {e}", arg(3))));
        println!("OENV ({} layer {layer}): {} bytes -> {}", arg(1), blob.len(), arg(3));
        return;
    }
    // `--scene-layer-spawns <scene file> <layer> <out>`: the player entries a scene layer's own header selects (its spawn list),
    // as `--spawns` writes them for the base header.
    if let Some(p) = args.iter().position(|a| a == "--scene-layer-spawns") {
        let arg = |i: usize| args.get(p + i).cloned().unwrap_or_else(|| die("--scene-layer-spawns <scene file> <layer> <out>"));
        let layer = parse_usize(&arg(2)).unwrap_or_else(|| die("invalid layer"));
        let scene = rom.file_by_name(&arg(1)).unwrap_or_else(|e| die(&e));
        let blob = col::layer_spawns(&scene, layer).unwrap_or_else(|| die(&format!("{} layer {layer}: no spawn list", arg(1))));
        std::fs::write(arg(3), &blob).unwrap_or_else(|e| die(&format!("write {}: {e}", arg(3))));
        println!("{} layer {layer}: {} spawns -> {}", arg(1), blob.len() / col::SPAWN_RECORD, arg(3));
        return;
    }

    if let Some(out) = flag(&args, "--kokiri-navi-cs") {
        let blob = cutscene::extract_kokiri_navi_flying(&rom)
            .unwrap_or_else(|| die("kokiri-navi-cs extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!(
            "OTCM v1 (kokiri navi flythrough): {} bytes -> {out}",
            blob.len()
        );
        return;
    }

    // Hyrule Field new-game nightmare (`gHyruleFieldIntroNightmareCs`), the
    // dream beat between Link sleeping and Navi's Kokiri flythrough.
    if let Some(out) = flag(&args, "--hyrulefield-nightmare-cs") {
        let blob = cutscene::extract_hyrule_field_intro_nightmare(&rom)
            .unwrap_or_else(|| die("hyrulefield-nightmare-cs extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!(
            "OTCM v1 (hyrule field nightmare intro): {} bytes -> {out}",
            blob.len()
        );
        return;
    }

    // Skybox colours (zenith/horizon per time-of-day config), room-independent.
    // Title attract lighting: spot00's cutscene-layer-7 light settings (the list
    // gHyruleFieldTitleScreenCs's CS_CMD_LIGHT_SETTINGs index).
    if let Some(out) = flag(&args, "--title-env") {
        let blob = env::extract_layer_env(&rom, "spot00_scene", 7)
            .unwrap_or_else(|| die("title env extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("OENV (title layer 7): {} bytes -> {out}", blob.len());
        return;
    }
    // Hyrule Field new-game nightmare lighting: spot00's cutscene layer 4 (CS_INDEX_0).
    if let Some(out) = flag(&args, "--nightmare-env") {
        let blob = env::extract_layer_env(&rom, "spot00_scene", 4)
            .unwrap_or_else(|| die("nightmare env extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("OENV (nightmare layer 4): {} bytes -> {out}", blob.len());
        return;
    }
    // Textured normal-sky skybox (vr_fine0..3), 2x downsampled 8-bit faces.
    if let Some(out) = flag(&args, "--skybox") {
        let blob = sky::extract_skybox(&rom).unwrap_or_else(|| die("skybox extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("OSKB (skybox): {} bytes -> {out}", blob.len());
        return;
    }
    // The creation story's skies (`--story-sky day|holy|cloud <out>`): the bundle's sky part (game/src/ending.rs PART_SKY).
    if let Some(which) = flag(&args, "--story-sky") {
        let out = args.iter().position(|a| a == "--story-sky").and_then(|i| args.get(i + 2)).cloned().unwrap_or_else(|| die("--story-sky day|holy <out>"));
        let blob = sky::extract_story_sky(&rom, &which).unwrap_or_else(|| die("story sky extraction failed"));
        std::fs::write(&out, &blob).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("OSKB (story sky {which}): {} bytes -> {out}", blob.len());
        return;
    }
    if let Some(out) = flag(&args, "--sky") {
        let blob = sky::extract_sky(&rom).unwrap_or_else(|| die("sky extraction failed"));
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        println!("OSKY v1: {} bytes -> {out}", blob.len());
        return;
    }

    // `--dump-dma <out> --obj <dma_name>`: the decompressed bytes of one ROM file,
    // for locating display lists by hand.
    if let Some(out) = flag(&args, "--dump-dma") {
        let name = flag(&args, "--obj").unwrap_or_else(|| die("--dump-dma needs --obj <dma_name>"));
        let data = rom.file_by_name(&name).unwrap_or_else(|e| die(&e));
        std::fs::write(&out, &data).unwrap_or_else(|e| die(&format!("write {out}: {e}")));
        println!("{name}: {} bytes -> {out}", data.len());
        return;
    }
    // Static actor model: walk one display list inside an object (bound to
    // segment 6) into a PRM. `--obj-model <out> --obj <dma> --dl-off 0xNNNN`.
    if let Some(out) = flag(&args, "--obj-model") {
        let obj_name =
            flag(&args, "--obj").unwrap_or_else(|| die("--obj-model needs --obj <dma_name>"));
        // `--dl-off` is one or more comma-separated hex offsets (material then
        // geometry), walked in order into one model.
        let dl_offs: Vec<u32> = flag(&args, "--dl-off")
            .unwrap_or_else(|| die("--obj-model needs --dl-off 0xNNNN[,0xMMMM]"))
            .split(',')
            .map(|s| {
                let s = s.trim();
                let s = s
                    .strip_prefix("0x")
                    .or_else(|| s.strip_prefix("0X"))
                    .unwrap_or(s);
                u32::from_str_radix(s, 16).unwrap_or_else(|_| die("bad --dl-off hex"))
            })
            .collect();
        let obj_data = rom.file_by_name(&obj_name).unwrap_or_else(|e| die(&e));
        let mut segs = Segments::new();
        // BgYdanHasi_Draw selects the same CI8 water tile twice, with
        // independent S/T shifts. Walk a private copy with the second
        // shifts in tile zero to reuse the converter's normal UV packing.
        let water = obj_name == "object_ydan_objects" && dl_offs == [0x5DE0];
        if water {
            let mut pass = obj_data[0x5DE0..0x5EE0].to_vec();
            let cmd = |off: usize| u64::from_be_bytes(pass[off..off + 8].try_into().unwrap());
            assert_eq!(cmd(0x40), 0xf5480800_00017c5e, "Deku water tile 0");
            assert_eq!(cmd(0x58), 0xf5480800_0101785f, "Deku water tile 1");
            assert_eq!(cmd(0x98), 0xfc267e04_1f0cfdff, "Deku water combiner");
            assert_eq!(cmd(0xc0), 0xfb000000_00000080, "Deku water interpolation");
            assert_eq!(cmd(0xf8), 0xdf000000_00000000, "Deku water end");
            pass.copy_within(0x5e..0x60, 0x46);
            segs.set(15, pass);
        }
        segs.set(6, obj_data);
        // Many actor models pull geometry or textures from a shared keep object
        // (gameplay_keep / gameplay_field_keep) bound to segment 4. `--keep <dma>`
        // binds it so those SETTIMG/vertex references resolve.
        if let Some(keep_name) = flag(&args, "--keep") {
            let keep_data = rom.file_by_name(&keep_name).unwrap_or_else(|e| die(&e));
            segs.set(4, keep_data);
        }
        // `--bind <n>:<dma>[,..]`: further whole-file segment bindings (the
        // gameplay_field_keep models reference their textures through segment 5).
        if let Some(list) = flag(&args, "--bind") {
            for item in list.split(',') {
                let (n, name) = item
                    .split_once(':')
                    .unwrap_or_else(|| die("--bind wants <segment>:<dma_name>"));
                let n: usize = n.trim().parse().unwrap_or_else(|_| die("bad --bind segment"));
                let data = rom.file_by_name(name.trim()).unwrap_or_else(|e| die(&e));
                segs.set(n, data);
            }
        }
        // `--seg8-off <hex>` binds segment 8 to a slice of the keep file, for
        // models whose texture the actor selects at draw time by pointing
        // segment 8 at it (En_Item00's rupees: gSPSegment(0x08, sRupeeTex[i])).
        if let Some(off) = flag(&args, "--seg8-off").and_then(|s| parse_usize(&s)) {
            let keep_name = flag(&args, "--keep").unwrap_or_else(|| die("--seg8-off needs --keep"));
            let keep_data = rom.file_by_name(&keep_name).unwrap_or_else(|e| die(&e));
            if off < keep_data.len() {
                segs.set(8, keep_data[off..].to_vec());
            }
        }
        let mut ex = Extractor::new(&segs);
        // `--tint RRGGBB`: the colour an intensity texture is drawn through (Obj_Syokudai's flame: an intensity texture lit yellow).
        ex.texture_tint = flag(&args, "--tint").map(|hex| {
            let v = u32::from_str_radix(hex.trim_start_matches("0x"), 16).unwrap_or_else(|_| die("bad --tint hex"));
            ((v >> 16) as u8, (v >> 8) as u8, v as u8)
        });
        let shield_linear = flag(&args, "--shield-linear-uv").is_some();
        if shield_linear && (obj_name != "object_gi_shield_1" || dl_offs != [0xa50]
            || flag(&args, "--keep").as_deref() != Some("gameplay_keep")) {
            die("native Shield generated coordinates require the original Shield and keep binding");
        }
        ex.shield_linear_uv = shield_linear;
        // `--sword-linear-uv`: the Kokiri sword item's blade is drawn with generated (environment) texture coordinates,
        // the same linear mode as the Shield's, so its vertices carry their normals for the runtime to turn into UVs.
        let sword_linear = flag(&args, "--sword-linear-uv").is_some();
        let jewel = obj_name == "object_gi_jewel" && dl_offs == [0x10E0, 0x1240];
        // The heart container (gGiHeartBorderDL, gGiHeartContainerDL) is lit with G_TEXTURE_GEN too: its highlights are the generated coordinates.
        let heart = obj_name == "object_gi_hearts" && dl_offs == [0x1290, 0x1470];
        // The Gold Skulltula's token: the skull's generated coordinates (the sword item's recipe) and its flame.
        let token = obj_name == "object_st" && dl_offs == [0x4DB0, 0x4EB8];
        // gGiSeedDL shares the get-item reflection path. Its stored UVs sample a single texel.
        let seed = obj_name == "object_gi_seed" && dl_offs == [0x810];
        if sword_linear && !jewel && !heart && !token && !seed && (obj_name != "object_gi_sword_1" || dl_offs != [0x960]) {
            die("generated coordinates for the sword item require object_gi_sword_1 at 0x960 (or a supported Emerald, heart, token or Deku Seed display list)");
        }
        {
            use scenecfg::{Axis, TileScroll};
            let tile = |s: Axis, t: Axis, w: u16, h: u16| TileScroll { s, t, w, h };
            if obj_name == "object_gi_heart" {
                // GetItem_DrawRecoveryHeart: segment 8 is `Gfx_TwoTexScroll(0, -frames * 3, 32, 32, 1, 0, -frames * 2, 32, 32)`
                // (quarter texels; the tile size keeps 12 bits, and 128 quarter texels are the tile's 32-texel wrap).
                ex.object_scrolls = vec![(8, [tile(Axis::fixed(0), Axis::down(0, 3, 128), 32, 32),
                    tile(Axis::fixed(0), Axis::down(0, 2, 128), 32, 32)])];
            }
            if jewel {
                // DemoEffect_DrawJewel (DEMO_EFFECT_JEWEL_KOKIRI): segment 9 is `Gfx_TwoTexScroll((frames * 4) % 256, 255 - (frames * 2)
                // % 256, 64, 64, 1, (frames * 2) % 256, 255 - frames % 256, 16, 16)`.
                ex.object_scrolls = vec![(9, [tile(Axis::up(4, 256), Axis::down(255, 2, 256), 64, 64),
                    tile(Axis::up(2, 256), Axis::down(255, 1, 256), 16, 16)])];
            }
        }
        if jewel {
            // DemoEffect_InitJewelColor (DEMO_EFFECT_JEWEL_KOKIRI) and DemoEffect_DrawJewel: the setting (gGiKokiriEmeraldSettingDL) is drawn
            // opaque with primOpaColor (255, 255, 170) and envOpaColor (150, 120, 0), the gem (gGiKokiriEmeraldGemDL) translucent with
            // primXluColor (255, 255, 160) and envXluColor (0, 255, 0), both at primitive LOD 128.
            ex.dl_colors = vec![([255, 255, 170, 255], 128, 0x9678_00ff), ([255, 255, 160, 255], 128, 0x00ff_00ff)];
        }
        if obj_name == "object_warp1" && dl_offs == [0x1A0] {
            // DoorWarp1_DrawWarp's default (blue warp) colours while it appears and waits: `temp_f0 = 1 - (2 - unk_194) / 1.7` is 0 at
            // unk_194's 0.3, so prim (255 * temp_f0, 255, 255) is (0, 255, 255) and env (0, 255 * temp_f0, 255) is (0, 0, 255).
            ex.dl_colors = vec![([0, 255, 255, 255], 0, 0x0000_ffff)];
        }
        ex.goddess = obj_name == "object_god_lgt" || obj_name == "object_efc_lgt_shower";
        ex.two_ring = obj_name == "object_warp1";
        if ex.goddess && dl_offs == [0x330] {
            // DemoEffect_Init (DEMO_EFFECT_GOD_LGT_FARORE) and DemoEffect_DrawGodLgt: the aura is drawn with primXluColor (170, 255, 170) at
            // primitive LOD 128 and envXluColor (0, 200, 0). `--goddess din`: DEMO_EFFECT_GOD_LGT_DIN's (255, 170, 255) and (255, 0, 255);
            // `--goddess nayru`: DEMO_EFFECT_GOD_LGT_NAYRU's (170, 255, 255) and (0, 40, 255).
            ex.dl_colors = match flag(&args, "--goddess").as_deref() {
                None => vec![([170, 255, 170, 255], 128, 0x00c8_00ff)],
                Some("din") => vec![([255, 170, 255, 255], 128, 0xff00_ffff)],
                Some("nayru") => vec![([170, 255, 255, 255], 128, 0x0028_ffff)],
                Some(other) => die(&format!("--goddess {other}: din or nayru")),
            };
        }
        if obj_name == "object_triforce_spot" && dl_offs == [0x600] {
            // DemoEffect_DrawTriforceSpot once whole: gTriforceDL with prim (255, 255, 160) at primitive LOD 128 and env (170, 140, 0).
            ex.goddess = true;
            ex.dl_colors = vec![([255, 255, 160, 255], 128, 0xaa8c_00ff)];
        }
        if obj_name == "object_triforce_spot" && dl_offs == [0x840] {
            // DemoEffect_DrawTriforceSpot's light column: gTriforceLightColumnDL with prim (180, 255, 255) at primitive LOD 128 (its alpha,
            // the column's opacity, is the runtime's tint) and env (0, 255, 150).
            ex.goddess = true;
            ex.dl_colors = vec![([180, 255, 255, 255], 128, 0x00ff_96ff)];
        }
        if obj_name == "object_light_ring" && dl_offs == [0x190] {
            // DemoEffect_DrawLightRing: gGoldenGoddessLightRingDL with prim (170, 255, 255) at primitive LOD 128 (its alpha, the ring's
            // fade, is the runtime's tint) and env (0, 100, 255).
            ex.goddess = true;
            ex.dl_colors = vec![([170, 255, 255, 255], 128, 0x0064_ffff)];
        }
        if obj_name == "object_efc_fire_ball" && dl_offs == [0x40] {
            // DemoEffect_DrawFireBall: gCreationFireBallDL with prim (255, 200, 0) at primitive LOD 64 and env (255, 0, 0).
            ex.goddess = true;
            ex.mask_space = true;
            ex.dl_colors = vec![([255, 200, 0, 255], 64, 0xff00_00ff)];
        }
        if obj_name == "object_efc_crystal_light" && dl_offs == [0x980] {
            // DemoEffect_DrawCrystalLight: gCrystalLightDL with prim (255, 255, 170) at primitive LOD 128 (its alpha, the crystal light's
            // opacity, is the runtime's tint); the display list sets its own env.
            ex.goddess = true;
            ex.dl_colors = vec![([255, 255, 170, 255], 128, 0xffff_ffff)];
        }
        if obj_name == "object_efc_star_field" && dl_offs == [0x80] {
            // DemoKankyo_DrawRain outside Hyrule Field: prim (200, 255, 255), env (0, 150, 255).
            ex.goddess = true;
            ex.dl_colors = vec![([200, 255, 255, 255], 0, 0x0096_ffff)];
        }
        if obj_name == "gameplay_keep" && dl_offs == [EFF_FLASH1_DL] {
            // DemoEffect_Init (DEMO_EFFECT_LIGHT, DEMO_EFFECT_LIGHT_GREEN) and DemoEffect_DrawLightEffect: gEffFlash1DL drawn with
            // primXluColor (255, 255, 255) at primitive LOD 128 (its alpha, `light.alpha` 255, is the runtime's tint) and envXluColor
            // (0, 200, 0).
            ex.goddess = true;
            ex.dl_colors = vec![([255, 255, 255, 255], 128, 0x00c8_00ff)];
            if has_flag(&args, "--blue-orb") {
                // DemoEffect_DrawBlueOrb (Din's creation fireball's burst): the same list with prim (188, 255, 255) at primitive LOD 128
                // (its alpha, the orb's fade, is the runtime's tint) and env (0, 100, 255).
                ex.dl_colors = vec![([188, 255, 255, 255], 128, 0x0064_ffff)];
            }
        }
        if obj_name == "gameplay_keep" && dl_offs == [EFF_FIRE1_DL] && flag(&args, "--tint").is_none() {
            // EnViewer_DrawFireEffects (the creation story's vision): gEffFire1DL, the aura's combine, drawn with prim (255, 255, 170) at
            // primitive LOD 128 and env (255, 50, 0): the aura's colours, kept whole, the texel's alpha cut (the torch uses its own colors below).
            ex.goddess = true;
            ex.fire = true;
            ex.torch = args.iter().any(|a| a == "--torch-flame");
            ex.dl_colors = if ex.torch {
                // ObjSyokudai_Draw uses the same DL as EnViewer, but yellow
                // primitive and red environment at LOD 128, at native resolution.
                vec![([255, 255, 0, 255], 128, 0xff00_0000)]
            } else {
                vec![([255, 255, 170, 255], 128, 0xff32_00ff)]
            };
        }
        if obj_name == "object_efc_lgt_shower" && dl_offs == [0x11D0] {
            // DemoEffect_DrawLgtShower: prim (255, 255, 160) at primitive LOD 64 (its alpha, 255 falling by 3 an update, is the runtime's
            // tint) and env (50, 200, 0).
            ex.dl_colors = vec![([255, 255, 160, 255], 64, 0x32c8_00ff)];
        }
        ex.sword_linear_uv = sword_linear;
        ex.token = token;
        // `--texel-alpha SCENE`: the model's translucent tris whose alpha is the texel's own (Bg_Ydan_Sp's webs: IA16 strands
        // under `Gfx_SetupDL_25Xlu`) take the rooms' soft-alpha bake (holes cut, partial texels blended toward SCENE's default fog
        // colour) instead of drawing opaque with every texel solid.
        if let Some(scene) = flag(&args, "--texel-alpha") {
            let data = rom.file_by_name(&scene).unwrap_or_else(|e| die(&e));
            let mut scene_segs = Segments::new();
            scene_segs.set(2, data);
            ex.texel_alpha_object = true;
            if let Some(fog) = env::default_fog_color(&scene_segs) {
                ex.soft_alpha_reference = fog.map(f64::from);
            }
        }
        // `--uv-8bit`: the model is drawn on the actor path, which does not cut triangles, so a triangle whose texture repeats more
        // than 255 texels across it is cut here until every piece stores its coordinates in 8 bits (the castle drawbridge's chains
        // repeat their 32-texel link texture about sixteen times along one quad).
        if has_flag(&args, "--uv-8bit") {
            ex.uv_max = dl::MAX_VALUE_8BIT;
        }
        let mut addrs: Vec<u32> = dl_offs.iter().map(|o| 0x0600_0000 + o).collect();
        // `--keep-dl-off <hex>[,..]`: extra display lists that live in the keep
        // object (segment 4) rather than the actor object, walked after the
        // object DLs into the same model (En_Kanban's board is gameplay_keep's
        // gSignRectangularDL; its post is in object_kanban).
        if let Some(list) = flag(&args, "--keep-dl-off") {
            for o in parse_usize_list(&list) {
                addrs.push(0x0400_0000 + o as u32);
            }
        }
        ex.extract_object_dls(&addrs);
        if water { ex.extract_object_dls(&[0x0f00_0000]); }
        // `--part-dl-off <hex>[,..]`: display lists of the same object, each walked into a chunk of its own after the model's
        // (En_Kanban's eleven sign parts: the runtime draws a subset of the chunks).
        if let Some(list) = flag(&args, "--part-dl-off") {
            for o in parse_usize_list(&list) {
                ex.extract_object_dls(&[0x0600_0000 + o as u32]);
            }
        }
        // The texture table keeps only what tris and composites sample (the Shield and the sword bake copies of their textures; a
        // shade-lerp material, the recovery heart, recolours copies of its composite and layers).
        if shield_linear || sword_linear || ex.has_shade_lerps() { ex.bake_shield_materials().unwrap_or_else(|e| die(&e)); }
        let dl_off = dl_offs[0];
        ex.compute_needs_alpha();
        if ex.texel_alpha_object && std::env::var_os("OOT_NO_SOFT_ALPHA").is_none() {
            ex.bake_soft_alpha();
        }
        // `--cutout`: the actor's own setup display list (not part of the model) draws the model with an alpha edge
        // (En_Item00's Gfx_SetupDL_66 for the item-drop quads), so the transparent texels must stay transparent.
        if has_flag(&args, "--cutout") {
            for texture in &mut ex.textures { texture.needs_alpha = true; }
        }
        let mut textures = ex.decode_textures();
        // An animated composite's slot is redrawn in VRAM each frame and its layers are only read by that redraw: no mip levels.
        for anim in &ex.anims {
            for id in core::iter::once(anim.comp).chain(anim.layers.iter().map(|l| l.src)) {
                if let Some(t) = textures.get_mut(usize::from(id)) { t.mips.clear(); }
            }
        }
        // `--flat-textures`: a model drawn without texture slots (the held Deku Stick: the Tree has no slot to spare, and its own
        // lights cannot light a model that turns in Link's hand). Every triangle becomes an untextured, unlit one whose vertex colours
        // are what the original's combiner makes of it, TEXEL0 * SHADE * PRIM: the texture's mean intensity (1.0 for a triangle that
        // samples one texel everywhere, whose texture the display list had switched off), the primitive colour the triangle was drawn
        // with, and a mild shade from the vertex normal against a fixed light (the model turns in the hand, so the original's lights cannot be baked). The runtime's fallback for a triangle without a valid slot
        // then draws it in those colours whatever the scene's light.
        if has_flag(&args, "--flat-textures") {
            let mean: Vec<f64> = textures.iter().map(|t| {
                let (mut sum, mut n) = (0u64, 0u64);
                for i in 0..usize::from(t.width) * usize::from(t.height) {
                    let c = t.clut.get(usize::from(t.index_at(i))).copied().unwrap_or(0);
                    if c == 0 { continue; }
                    sum += u64::from(c & 31) + u64::from(c >> 5 & 31) + u64::from(c >> 10 & 31);
                    n += 3;
                }
                let m = if n == 0 { 0.5 } else { sum as f64 / n as f64 / 31.0 };
                eprintln!("flat-textures: texture {}x{} mean intensity {m:.3} over {} opaque texels", t.width, t.height, n / 3);
                m
            }).collect();
            for chunk in &mut ex.chunks {
                let normals: Vec<[f64; 3]> = chunk.colors.iter().map(|c| [f64::from(c.r as i8) / 127.0, f64::from(c.g as i8) / 127.0, f64::from(c.b as i8) / 127.0]).collect();
                let mut out = chunk.colors.clone();
                for tri in &chunk.tris {
                    let v = [usize::from(tri.v0), usize::from(tri.v1), usize::from(tri.v2)];
                    let uv = |k: usize| chunk.uvs.get(k).map(|u| (u.u, u.v));
                    let untextured = uv(v[0]).is_some() && uv(v[0]) == uv(v[1]) && uv(v[0]) == uv(v[2]);
                    let texel = if untextured { 1.0 } else { mean.get(usize::from(tri.tex_id)).copied().unwrap_or(0.5) };
                    for &k in &v {
                        let dot = (0.5 * normals[k][0] + 0.6 * normals[k][1] + 0.6 * normals[k][2]).clamp(-1.0, 1.0);
                        let shade = 0.9 + 0.1 * dot;
                        let c = |p: u8| (f64::from(p) * texel * shade).round().clamp(0.0, 255.0) as u8;
                        if std::env::var_os("OOT_FLATDEBUG").is_some() { eprintln!("v{k} tex {} texel {texel:.3} prim {:?} dot {dot:.2} shade {shade:.2} -> {}", tri.tex_id, tri.prim, c(tri.prim[0])); }
                        out[k] = crate::model::Rgba { r: c(tri.prim[0]), g: c(tri.prim[1]), b: c(tri.prim[2]), a: out[k].a };
                    }
                }
                chunk.colors = out;
                for tri in &mut chunk.tris {
                    tri.flags &= !(crate::model::TRI_LIT | crate::model::TRI_FLAT_COLOR | crate::model::TRI_NO_SHADE);
                }
            }
        }
        // Bake each textured tri to a flat colour (its texture's dominant colour)
        // so the model renders without an actor-texture VRAM upload (the runtime
        // draws actors flat for now), the same the Epona bind-pose mesh does.
        // `--prm-preview <png>`: reference render of the model before the
        // flat-colour bake (the textured truth vs the cooked PS1 textures).
        if let Some(png) = flag(&args, "--prm-preview") {
            let truth = truth_textures(&ex.textures, &segs);
            let model = preview::prm_model(&ex.chunks, &textures, &truth);
            let opts = preview::SheetOpts {
                rig: light_rig(&args),
                cull: flag(&args, "--preview-nocull").is_none(),
                title: format!("{obj_name} DL {:#X}", dl_offs[0]).to_uppercase(),
            };
            match preview::render_sheet(&model, &[], None, &opts, std::path::Path::new(&png)) {
                Ok((c, size)) => println!(
                    "PREVIEW -> {png}  (size {size:.0}, centre {:.0} {:.0} {:.0})",
                    c[0], c[1], c[2]
                ),
                Err(e) => die(&format!("preview: {e}")),
            }
        }
        // (`--flat-textures` has folded each texture's mean into the colours already.)
        if !shield_linear && !sword_linear && !has_flag(&args, "--flat-textures") { skin::bake_flat_colors(&mut ex.chunks, &textures); }
        // `--append-obj-model <object>:<hex>[,..]`: another object's display lists cooked into chunks after the model's, with
        // their textures after its own (En_Goroiwa's boulder rides in the Gossip Stone's model: both are Forest-kit props).
        let mut chunks = std::mem::take(&mut ex.chunks);
        let mut textures = textures;
        if let Some(item) = flag(&args, "--append-obj-model") {
            let (obj, list) = item.split_once(':').unwrap_or_else(|| die("--append-obj-model wants <object>:<hex>[,..]"));
            let offsets: Vec<u32> = parse_usize_list(list).into_iter().map(|o| o as u32).collect();
            let (extra, extra_textures) = instances::cook_object(&rom, obj.trim(), None, &[], &offsets);
            let base = textures.len();
            textures.extend(extra_textures);
            for mut chunk in extra {
                for tri in &mut chunk.tris {
                    if tri.tex_id != 0xFF {
                        tri.tex_id = (usize::from(tri.tex_id) + base).min(0xFE) as u8;
                    }
                }
                chunks.push(chunk);
            }
        }
        if (obj_name == "object_warp1" && dl_offs == [0x1A0]) || (obj_name == "object_god_lgt" && dl_offs == [0x330])
            || (obj_name == "object_efc_lgt_shower" && dl_offs == [0x11D0]) || (obj_name == "gameplay_keep" && dl_offs == [EFF_FLASH1_DL])
            || (obj_name == "gameplay_keep" && dl_offs == [EFF_FIRE1_DL] && flag(&args, "--tint").is_none())
            || (obj_name == "object_efc_fire_ball" && dl_offs == [0x40]) {
            // The warp's (and the aura's) baked texture replaces the I8 it was made from: the original is drawn by no triangle, so it is not kept.
            // The flame keeps its scroll phases after the texture its tris draw (the runtime picks one a flame).
            let phases = if ex.torch { torch_scroll::PHASES } else if ex.mask_space || dl_offs == [EFF_FIRE1_DL] { dl::FIRE_PHASES } else { 1 };
            let used: Vec<bool> = (0..textures.len())
                .map(|i| chunks.iter().any(|c| c.tris.iter().any(|t| (i + 1).saturating_sub(phases) <= usize::from(t.tex_id) && usize::from(t.tex_id) <= i)))
                .collect();
            let mut remap = Vec::with_capacity(used.len());
            let mut next = 0u8;
            for &u in &used { remap.push(next); if u { next += 1; } }
            for chunk in &mut chunks { for tri in &mut chunk.tris { if tri.tex_id != 0xFF { tri.tex_id = remap[usize::from(tri.tex_id)]; } } }
            let mut keep = used.iter();
            textures.retain(|_| *keep.next().unwrap());
            if obj_name == "object_warp1" {
                // Texture 1, drawn by no triangle (the runtime points the cone at it): the light at `temp_f0` 1, where DoorWarp1_DrawWarp's
                // prim (255 * temp_f0, 255, 255) and env (0, 255 * temp_f0, 255) are both white, so each texel adds `255 * i` on every
                // channel; the idle texture's blue is that `255 * i` already.
                let base = &textures[0];
                let mut white = model::Ps1Texture { width: base.width, height: base.height, format: base.format, wrap_s: base.wrap_s,
                    wrap_t: base.wrap_t, pixels: base.pixels.clone(), clut: base.clut.clone(), mips: Vec::new() };
                for c in &mut white.clut {
                    let b = (*c >> 10) & 31;
                    *c = (*c & 0x8000) | b | b << 5 | b << 10;
                }
                textures.push(white);
            }
        }
        if let Some([noise, shape]) = ex.token_flame.take() {
            token_flame::cook(&mut textures, &noise, &shape, &segs).unwrap_or_else(|e| die(&e));
        }
        // `--append-textures A.prm[,B.prm..]`: the other cooks' textures after this model's own, in order (Farore's aura carries the
        // ending light's and the light shower's, so one actor slot set holds all three: vram::ENDING_SET).
        if let Some(list) = flag(&args, "--append-textures") {
            for path in list.split(',') {
                let bytes = std::fs::read(path).unwrap_or_else(|e| die(&format!("read {path}: {e}")));
                textures.extend(prm::read_textures(&bytes).unwrap_or_else(|| die(&format!("{path}: no PRM textures"))));
            }
        }
        // `--append-lightning`: the lightning bolt's eight frames after the model's own textures (the drawbridge's, drawn in the same beat).
        if has_flag(&args, "--append-lightning") {
            textures.push(lightning::cook(&rom.file_by_name("gameplay_keep").unwrap_or_else(|e| die(&e))));
        }
        // `--tex-base N`: a model whose textures another cook carries (`--append-textures`): it keeps none of its own and its tris
        // draw texture N on (the light at 2, the shower at 3 of the aura's set).
        if let Some(base) = flag(&args, "--tex-base") {
            let base: u8 = base.parse().unwrap_or_else(|_| die("--tex-base wants a number"));
            let own = textures.len();
            for chunk in &mut chunks {
                for tri in &mut chunk.tris {
                    if tri.tex_id != 0xFF {
                        assert!(usize::from(tri.tex_id) < own);
                        tri.tex_id += base;
                    }
                }
            }
            textures.clear();
        }
        if water {
            // N64 combines the two texels at ENV_ALPHA = 128, then draws
            // at half alpha. PS1 draws average(B, T0/2), then adds T1/4.
            // Both passes must share the atlas and every OT bucket.
            assert_eq!(chunks.len(), 2);
            assert_eq!(textures.len(), 1);
            for (a, b) in chunks[0].tris.iter().zip(&chunks[1].tris) {
                for (v, w) in [(a.v0, b.v0), (a.v1, b.v1), (a.v2, b.v2)] {
                    let (p, q) = (chunks[0].verts[v as usize], chunks[1].verts[w as usize]);
                    assert_eq!([p.x, p.y, p.z], [q.x, q.y, q.z], "water pass depth mismatch");
                }
            }
            for (i, c) in chunks.iter_mut().enumerate() {
                assert_eq!(c.tris.len(), 8);
                assert!(c.tris.iter().all(|t| t.tex_id == 0 && t.flags & 3 == 1));
                assert!(c.uvs.len() <= 32 && c.uvs.iter().all(|uv| uv.u <= 224 && uv.v <= 224));
                for v in &mut c.colors {
                    let scale = |x: u8| ((u16::from(x) + (1 << i)) >> (i + 1)) as u8;
                    (v.r, v.g, v.b) = (scale(v.r), scale(v.g), scale(v.b));
                }
            }
        }
        let mut blob = prm::write_prm(&chunks, &textures);
        if shield_linear || sword_linear { blob[3] = 5; }
        prm::append_anim_section(&mut blob, &ex, &textures);
        if let Err(e) = std::fs::write(&out, &blob) {
            die(&format!("write {out}: {e}"));
        }
        match crate::prm::summary(&blob) {
            Some(s) => println!(
                "PRM v3 (obj {obj_name} @0x{dl_off:X}): {} bytes -> {out}\n  {s}",
                blob.len()
            ),
            None => println!("PRM v3 (obj model): {} bytes -> {out}", blob.len()),
        }
        return;
    }

    if positionals.len() < 2 {
        die("a <room_name> is required for room extraction");
    }
    let room_name = positionals[1].clone();
    let out = flag(&args, "--prm").unwrap_or_else(|| format!("{room_name}.prm"));
    let scene_name = flag(&args, "--scene").unwrap_or_else(|| scene_for(&room_name));
    let room_data = rom.file_by_name(&room_name).unwrap_or_else(|e| die(&e));
    let scene_data = rom.file_by_name(&scene_name).unwrap_or_else(|e| die(&e));

    let mut segs = Segments::new();
    segs.set(2, scene_data.clone());
    segs.set(3, room_data);

    // Textures the scene draw config binds to a segment (day/night tables and
    // flipbook frame 0; scenecfg.rs).
    let scene_key = scene_name.trim_end_matches("_scene").to_string();
    if let Some(cfg) = scenecfg::for_scene(&scene_key) {
        for (seg, _, bind) in cfg.binds {
            let off = match bind {
                scenecfg::Bind::Texture(off) => *off,
                scenecfg::Bind::Flipbook { offsets, .. } => offsets[0],
                _ => continue,
            };
            if let Some(tail) = scene_data.get(off as usize..) {
                segs.set(*seg as usize, tail.to_vec());
            }
        }
    }

    // First walk: which env colours the room's cullable entries leave set (the
    // N64 draws them in a camera-dependent order, so a blend that inherits its
    // env can see any of them; see dl::LeakAlias).
    let mut survey = Extractor::new(&segs);
    survey.scene = scene_key.clone();
    survey.seed_scene_env();
    survey.extract_room();
    let leak_values = survey.leak_values.clone();
    drop(survey);

    let mut ex = Extractor::new(&segs);
    ex.scene = scene_key;
    ex.leak_values = leak_values;
    ex.seed_scene_env();
    if let Some(fog) = env::default_fog_color(&segs) {
        ex.soft_alpha_reference = fog.map(f64::from);
    }
    // Chunk the room spatially so the renderer's per-chunk frustum cull bites
    // (see `Extractor::spatial_cell`). The field's own mesh tiles are ~2900
    // units; half a tile keeps the near, partly-behind-the-camera tiles cheap.
    ex.spatial_cell = flag(&args, "--chunk-cell")
        .map(|v| v.parse().unwrap_or_else(|_| die("--chunk-cell wants an integer")))
        .unwrap_or(1536);
    // Fewest triangles on the renderer's wide path, at the cost of some vertex copies (see `uvfit`).
    if args.iter().any(|a| a == "--uv-narrow") {
        ex.uv_shift = dl::ShiftPreference::NarrowFirst;
    }
    ex.extract_room();
    if std::env::var_os("OOT_NO_DECAL_BAKE").is_none() {
        ex.bake_decals();
    }
    ex.compute_needs_alpha();
    if std::env::var_os("OOT_NO_SOFT_ALPHA").is_none() {
        ex.bake_soft_alpha();
    }
    if !ex.xlu_stats.is_empty() {
        println!("  xlu alpha (percent: tris): {:?}", ex.xlu_stats);
    }
    let mut textures = ex.decode_textures();
    // `--bake-actors`: place the room's static display-list actors (rocks, bushes,
    // direction signs, bean soil, the boulder) into the room as extra chunks, with
    // an INST table for hiding single instances (instances.rs). The animated
    // texture records below only name the room's own textures (ids unchanged).
    let mut models = instances::Models::new();
    let mut insts = if args.iter().any(|a| a == "--bake-actors") {
        instances::bake(&rom, &room_name, &mut ex.chunks, &mut textures, &mut models)
    } else {
        Vec::new()
    };
    // `--bake-layer N`: scene layer N's static props after the default layer's, off until a cutscene of that layer switches
    // them on (instances.rs `bake_layer`).
    if let Some(layer) = flag(&args, "--bake-layer").and_then(|v| v.parse::<usize>().ok()) {
        let layered = instances::bake_layer(&rom, &room_name, layer, &mut ex.chunks, &mut textures, &mut models);
        insts.extend(layered);
    }

    if std::env::var_os("OOT_XLU_DEBUG").is_some() {
        let (mut v, mut d) = (0usize, 0usize);
        for ch in &ex.chunks {
            let mut u = std::collections::HashSet::new();
            for k in 0..ch.verts.len() {
                let (p, c, t) = (ch.verts[k], ch.colors[k], ch.uvs[k]);
                u.insert((p.x, p.y, p.z, c.r, c.g, c.b, c.a, t.u, t.v));
            }
            v += ch.verts.len();
            d += u.len();
        }
        eprintln!("verts {v}, distinct per chunk {d}");
    }
    // Identical vertices merge (see `Chunk::weld`): fewer to project, light and fog.
    if std::env::var_os("OOT_NO_WELD").is_none() {
        for c in &mut ex.chunks {
            c.weld();
        }
    }
    // Shading is queued before emission. After welding, keep differently
    // shaded corners distinct even when their geometry is identical.
    for (index, chunk) in ex.chunks.iter_mut().enumerate() {
        chunk.separate_materials().unwrap_or_else(|e| die(&format!("{room_name} chunk {index}: {e}")));
    }
    let total_verts: usize = ex.chunks.iter().map(|c| c.verts.len()).sum();
    let total_tris: usize = ex.chunks.iter().map(|c| c.tris.len()).sum();
    let (water_tris, below_tris) = water::mark(&mut ex.chunks);
    if water_tris > 0 {
        eprintln!("water: {water_tris} flat water tris, {below_tris} opaque tris beneath them");
    }
    let mut blob = prm::write_prm(&ex.chunks, &textures);
    if let Some(dir) = flag(&args, "--room-minimaps") {
        let room = room_name.strip_prefix("ydan_room_").and_then(|s| s.parse().ok())
            .unwrap_or_else(|| die("--room-minimaps requires a Deku Tree room"));
        minimap::attach(&mut blob, room, |boss| pause_ui::map_marker(&rom, boss), |id| {
            let path = PathBuf::from(&dir).join(format!("minimap_ydan_{id}.mmp"));
            std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
        }).unwrap_or_else(|error| die(&error));
    }
    prm::append_inst_section(&mut blob, &insts);
    prm::append_anim_section(&mut blob, &ex, &textures);

    if let Err(e) = std::fs::write(&out, &blob) {
        die(&format!("write {out}: {e}"));
    }
    // Census input: one byte per triangle of every chunk (1 = its stored texture coordinates
    // differ from the ROM's).
    if let Some(path) = std::env::var_os("OOT_UVAUDIT_OUT") {
        let mut audit = Vec::new();
        for c in &ex.chunks {
            audit.extend_from_slice(&(c.tris.len() as u16).to_le_bytes());
            let bad = |i: usize| u8::from(c.uv_bad.get(i).copied() == Some(true));
            audit.extend((0..c.tris.len()).map(bad));
        }
        if let Err(e) = std::fs::write(&path, &audit) {
            die(&format!("write {}: {e}", path.to_string_lossy()));
        }
    }

    // Offline texture parity: N64 truth vs cooked PS1 PNGs + metrics per texture.
    if let Some(dir) = flag(&args, "--dump-textures") {
        match texdump::dump(
            &PathBuf::from(&dir),
            &room_name,
            &ex.textures,
            &ex.usage,
            &textures,
            &segs,
        ) {
            Ok(summary) => println!("{summary}"),
            Err(e) => die(&format!("dump-textures {dir}: {e}")),
        }
    }

    let n4 = textures.iter().filter(|t| t.format == 0).count();
    let n8 = textures.len() - n4;
    println!(
        "PRM v3: {} bytes ({:.1} KB) -> {out}",
        blob.len(),
        blob.len() as f64 / 1024.0
    );
    println!(
        "  {} chunks, {} verts, {} tris, {} textures ({} 4-bit, {} 8-bit)",
        ex.chunks.len(),
        total_verts,
        total_tris,
        textures.len(),
        n4,
        n8
    );

    // Optional pre-rendered background (Type-1 image room): the raw JFIF, plus a
    // PS1 RGB16 background asset decoded from it.
    if let Some(bg_out) = flag(&args, "--bg") {
        match ex.bg.take() {
            // A house's pivot view and the shop's shelf draw a VR box in place of the picture: its palettes and maps follow the picture, its
            // pixels are a file of their own beside it (`.vrbox`).
            Some((w, h, jpeg)) => {
                let panorama = segs.resolve(0x0200_0000).map_or(Ok(None), |(scene, _)| sky::extract_panorama(&rom, scene)).unwrap_or_else(|e| die(&e));
                if let Some(panorama) = &panorama {
                    let out = std::path::Path::new(&bg_out).with_extension("vrbox");
                    std::fs::write(&out, &panorama.pixels).unwrap_or_else(|e| die(&format!("write {}: {e}", out.display())));
                }
                match bg::encode_bg(w, h, &jpeg, panorama.as_ref().map_or(&[], |p| &p.head), &bg_out) {
                    Ok(n) => println!("BG: {w}x{h} -> {bg_out} ({n} bytes)"),
                    Err(e) => die(&format!("background decode {bg_out}: {e}")),
                }
            }
            None => eprintln!("oot-extract: no Type-1 background (skipped {bg_out})"),
        }
    }

    // Optional per-scene collision + transitions (both read segment 2).
    if let Some(col_out) = flag(&args, "--col") {
        if args.iter().any(|arg| arg == "--water-off") {
            col::set_water_off();
        }
        match col::extract_col(&segs) {
            Some(blob) => {
                if let Err(e) = std::fs::write(&col_out, &blob) {
                    die(&format!("write {col_out}: {e}"));
                }
                println!("COL v1: {} bytes -> {col_out}", blob.len());
            }
            None => eprintln!("oot-extract: no collision header (skipped {col_out})"),
        }
    }
    if let Some(trn_out) = flag(&args, "--trn") {
        match trn::extract_trn(&segs) {
            Some(blob) => {
                if let Err(e) = std::fs::write(&trn_out, &blob) {
                    die(&format!("write {trn_out}: {e}"));
                }
                println!("TRN v1: {} bytes -> {trn_out}", blob.len());
            }
            None => eprintln!("oot-extract: no transitions (skipped {trn_out})"),
        }
    }
    if let Some(spawn_out) = flag(&args, "--spawn") {
        match col::extract_spawn(&segs) {
            Some(blob) => {
                if let Err(e) = std::fs::write(&spawn_out, &blob) {
                    die(&format!("write {spawn_out}: {e}"));
                }
                println!("SPAWN: {} bytes -> {spawn_out}", blob.len());
            }
            None => eprintln!("oot-extract: no spawn list (skipped {spawn_out})"),
        }
    }
    if let Some(spawns_out) = flag(&args, "--spawns") {
        match col::extract_spawns(&segs) {
            Some(blob) => {
                if let Err(e) = std::fs::write(&spawns_out, &blob) {
                    die(&format!("write {spawns_out}: {e}"));
                }
                println!("SPAWNS: {} bytes -> {spawns_out}", blob.len());
            }
            None => die(&format!("no spawn list for {spawns_out}")),
        }
    }
    // The room's fixed "prerender" camera (Type-1 image rooms) for compositing
    // 3D actors over the background.
    if let Some(cam_out) = flag(&args, "--bgcam") {
        let index = flag(&args, "--viewpoint-camera-index").map(|value|
            parse_usize(&value).unwrap_or_else(|| die("invalid viewpoint camera index")));
        let camera = match index {
            Some(index) => col::extract_viewpoint_camera(&segs, index),
            None => col::extract_bgcam(&segs),
        };
        match camera {
            Some(blob) => {
                if let Err(e) = std::fs::write(&cam_out, &blob) {
                    die(&format!("write {cam_out}: {e}"));
                }
                println!("BGCAM: {} bytes -> {cam_out}", blob.len());
            }
            None if index.is_some() => die("native viewpoint camera entry is unavailable"),
            None => eprintln!("oot-extract: no prerender camera (skipped {cam_out})"),
        }
    }
    // The scene's environment light settings (header cmd 0x0F): ambient + 2
    // directional lights + fog colour/near/far, for faithful lighting + fog.
    if let Some(env_out) = flag(&args, "--env") {
        let first = flag(&args, "--env-first").and_then(|n| n.parse::<usize>().ok());
        match env::extract_env(&segs, first) {
            Some(blob) => {
                if let Err(e) = std::fs::write(&env_out, &blob) {
                    die(&format!("write {env_out}: {e}"));
                }
                println!("OENV v1: {} bytes -> {env_out}", blob.len());
            }
            None => eprintln!("oot-extract: no light settings (skipped {env_out})"),
        }
    }
    // The scene's own cutscene (header cmd 0x17), e.g. the Deku Tree intro.
    if let Some(cs_out) = flag(&args, "--cs") {
        match cutscene::extract_scene_cutscene(&segs) {
            Some(blob) => {
                if let Err(e) = std::fs::write(&cs_out, &blob) {
                    die(&format!("write {cs_out}: {e}"));
                }
                println!("OTCM v1 (scene cutscene): {} bytes -> {cs_out}", blob.len());
            }
            None => eprintln!("oot-extract: no scene cutscene (skipped {cs_out})"),
        }
    }
}

fn write_prmk_blob(out: &str, blob: Vec<u8>, label: &str) {
    if let Err(e) = std::fs::write(out, &blob) {
        die(&format!("write {out}: {e}"));
    }
    let base_len = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]) as usize;
    println!("PRMK ({label}): {} bytes -> {out}, base PRM {base_len} bytes", blob.len());
    if let Some(s) = crate::prm::summary(&blob[20..20 + base_len]) {
        println!("  {s}");
    }
}

fn write_prma_blob(out: &str, blob: Vec<u8>, label: &str) {
    if let Err(e) = std::fs::write(out, &blob) {
        die(&format!("write {out}: {e}"));
    }
    if blob.len() >= 16 && &blob[0..4] == b"PRMA" {
        let u16_at = |o: usize| u16::from_le_bytes([blob[o], blob[o + 1]]);
        let u32_at =
            |o: usize| u32::from_le_bytes([blob[o], blob[o + 1], blob[o + 2], blob[o + 3]]);
        let frames = u16_at(4);
        let verts = u16_at(6);
        let base_len = u32_at(8);
        println!(
            "PRMA ({label}): {} bytes -> {out}\n  {frames} frames, {verts} verts/frame, base PRM {base_len} bytes",
            blob.len()
        );
        if let Some(s) = crate::prm::summary(&blob[16..16 + base_len as usize]) {
            println!("  base: {s}");
        }
    } else {
        println!("PRMA ({label}): {} bytes -> {out}", blob.len());
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Parse a `u16` from a decimal or `0x`-prefixed hex string (for `--textid`).
fn parse_u16(s: &str) -> Option<u16> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u16::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn parse_usize(s: &str) -> Option<usize> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => usize::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn parse_usize_list(s: &str) -> Vec<usize> {
    s.split(',').filter_map(|p| parse_usize(p.trim())).collect()
}

fn parse_usize_pairs(s: &str) -> Vec<(usize, usize)> {
    s.split(',')
        .filter_map(|p| {
            let (a, b) = p.split_once(':')?;
            Some((parse_usize(a.trim())?, parse_usize(b.trim())?))
        })
        .collect()
}

fn parse_seg_offsets(s: &str) -> Vec<(usize, usize)> {
    parse_usize_pairs(s)
        .into_iter()
        .filter(|(seg, _)| *seg < 16)
        .collect()
}

/// Default message to embed when `--textid` is omitted (see `msg.rs`): textId
/// 0x0140, Navi's line in Kokiri Forest -- "The Great Deku Tree has summoned
/// you! Please come with me!" (a standard black bottom textbox).
const DEFAULT_MSG_TEXTID: u16 = 0x0140;

/// `--light amb=r,g,b;col=r,g,b;dir=x,y,z` for the preview renderer.
fn light_rig(args: &[String]) -> preview::LightRig {
    match flag(args, "--light") {
        Some(s) => preview::LightRig::parse(&s),
        None => preview::LightRig::default_rig(),
    }
}

/// RDP-decoded truth of each captured texture (for the preview's row 0).
fn truth_textures(infos: &[texture::TexInfo], segs: &Segments) -> Vec<skm::TruthTex> {
    infos
        .iter()
        .map(|t| {
            let n = t.width as usize * t.height as usize;
            skm::TruthTex {
                width: t.width,
                height: t.height,
                rgba: texture::decode_rgba(t, segs, None).unwrap_or_else(|| vec![[255, 0, 255, 255]; n]),
                wrap_s: t.wrap_s,
                wrap_t: t.wrap_t,
                timg_addr: t.timg_addr,
                tlut_addr: t.tlut_addr,
                fmt: t.fmt,
                siz: t.siz,
            }
        })
        .collect()
}

/// The skeleton-extraction side flags shared by `--skm` and `--actor-skm`:
/// `--skm-info` (limb table + mesh/texture stats to stdout) and
/// `--skm-preview <png>` (reference contact sheet; `--preview-anim N`,
/// `--preview-frame F`, `--preview-bind` pick the pose, `--light` the rig).
fn skm_extras(args: &[String], build: &skm::SkmBuild, name: &str) {
    if flag(args, "--skm-info").is_some() || has_flag(args, "--skm-info") {
        print!("{}", build.describe());
    }
    if let Some(png) = flag(args, "--skm-preview") {
        let anim = flag(args, "--preview-anim").and_then(|s| parse_usize(&s)).unwrap_or(0);
        let frame = flag(args, "--preview-frame").and_then(|s| parse_usize(&s)).unwrap_or(0);
        let bind = has_flag(args, "--preview-bind");
        let f = if bind { None } else { build.frame(anim, frame) };
        if !bind && f.is_none() {
            die(&format!("--preview-anim {anim} --preview-frame {frame}: out of range"));
        }
        let model = preview::skm_model(build);
        let pose_label = if bind {
            "BIND".to_string()
        } else {
            format!("ANIM {anim} F{frame}")
        };
        let opts = preview::SheetOpts {
            rig: light_rig(args),
            cull: !has_flag(args, "--preview-nocull"),
            title: format!("{name} {pose_label}").to_uppercase(),
        };
        match preview::render_sheet(&model, &build.limbs, f.as_deref(), &opts, std::path::Path::new(&png)) {
            Ok((c, size)) => println!(
                "PREVIEW -> {png}  ({pose_label}; size {size:.0}, centre {:.0} {:.0} {:.0})",
                c[0], c[1], c[2]
            ),
            Err(e) => die(&format!("preview: {e}")),
        }
    }
}

/// A bare `--name` switch (no value) anywhere in the argument list.
fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn scene_for(room: &str) -> String {
    match room.rfind("_room_") {
        Some(idx) => format!("{}_scene", &room[..idx]),
        None => format!("{room}_scene"),
    }
}

fn die(msg: &str) -> ! {
    eprintln!("oot-extract: {msg}");
    exit(1);
}

/// The room behaviours of a row's rooms, in room order ([`scenes::room_behaviour`] of `<name>_room_<n>`).
fn room_behaviours(s: &scenes::Scene, rom: &Rom) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for r in 0..u32::from(s.rooms) {
        let name = format!("{}_room_{r}", s.name);
        out.extend_from_slice(&scenes::room_behaviour(&rom.file_by_name(&name).map_err(|e| format!("{name}: {e}"))?));
    }
    Ok(out)
}
