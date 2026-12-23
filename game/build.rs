//! Inject PSoXide's PSX linker script into the final link, by absolute
//! path derived from this crate's location. This keeps the crate buildable
//! from anywhere (no brittle relative `-T` paths in RUSTFLAGS) while the
//! script itself lives in the pinned submodule.

use std::path::PathBuf;
mod build_layout;
mod pad_font;
#[path = "../tools/lzss.rs"]
mod lzss;
#[allow(dead_code)]
#[path = "src/text_index.rs"]
mod text_index;

/// The HUD builds its own palettes. Encode only pixels, in strips small
/// enough for the projection buffer, and check each with the guest decoder.
fn pack_textboxes(root: &std::path::Path) {
    const STRIP: usize = 128 * 32 / 2;
    const IMAGE: usize = 16 + 2 * STRIP + 32;
    let path = root.join("data/textures/hud_textbox.ospr");
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rerun-if-changed=../tools/lzss.rs");
    println!("cargo:rerun-if-changed=src/text_index.rs");
    let data = std::fs::read(path).expect("read the two cooked textbox backgrounds");
    assert_eq!(data.len(), 2 * IMAGE);
    for image in data.chunks_exact(IMAGE) {
        assert_eq!(&image[..16], b"OSPR\x01\0\x80\0\x40\0\0\0\x10\0\0\0", "expected a 128x64 4-bit textbox");
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("build output"));
    for i in 0..4 {
        let start = (i / 2) * IMAGE + 16 + (i % 2) * STRIP;
        let pixels = &data[start..start + STRIP];
        let encoded = lzss::lzss(pixels);
        let mut decoded = [0; STRIP];
        text_index::inflate(&encoded, &mut decoded).expect("decode textbox strip");
        assert_eq!(decoded, pixels);
        std::fs::write(out.join(format!("textbox{i}.lzss")), encoded).expect("write textbox strip");
    }
}

fn main() {
    // This crate lives at <repo>/game, so the repo root is one level up.
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest.parent().expect("crate must live at <repo>/game");
    if std::env::var_os("CARGO_FEATURE_MOVING_GUARD").is_some() {
        println!("cargo:rerun-if-env-changed=OOT_MOVING_GUARD_BANK");
        let path = std::env::var_os("OOT_MOVING_GUARD_BANK")
            .map(PathBuf::from).unwrap_or_else(|| repo_root.join("data/target-guard.skm"));
        assert!(path.is_absolute() && path.is_file(), "missing targeting shield bank");
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-env=OOT_MOVING_GUARD_BANK={}", path.display());
    }
    pack_textboxes(repo_root);
    pad_font::select(repo_root);
    let base_ld = repo_root.join(".psoxide/sdk/psoxide.ld");
    let base_ld = base_ld.canonicalize().unwrap_or(base_ld);
    let original = std::fs::read_to_string(&base_ld).expect("read pinned linker script");
    let loader = std::fs::read_to_string(manifest.join("src/loader.rs")).unwrap();
    let counts: Vec<usize> = loader
        .lines()
        .filter_map(|line| arena_words(line.strip_prefix("const ARENA_WORDS: usize = ")?))
        .collect();
    assert_eq!(
        counts.len(),
        2,
        "unrecognized ordinary/telemetry arena declarations"
    );
    // Test-only read faults (loader.rs `chunk_fault`): a cfg, not a feature, so the layout profile (keyed by features) still binds.
    println!("cargo::rustc-check-cfg=cfg(oot_chunkfault)");
    println!("cargo:rerun-if-env-changed=OOT_CHUNK_FAULT");
    if std::env::var_os("OOT_CHUNK_FAULT").is_some() {
        println!("cargo:rustc-cfg=oot_chunkfault");
    }
    let telemetry = std::env::var_os("CARGO_FEATURE_EMULATOR_TELEMETRY").is_some();
    let arena_bytes = counts[usize::from(telemetry)] * 4;
    // Feature `devram` (8 MB development RAM, never shipped): the runtime arena lives above 2 MB (loader.rs), so the
    // link-time reservation that holds the title prefix and the cold images' storage gives DEV_IMAGE_SLACK back to
    // the resident image (room for a 64 KB pad jump and for statics) and the stack reserve takes DEV_STACK_EXTRA of it.
    let devram = std::env::var_os("CARGO_FEATURE_DEVRAM").is_some();
    let arena_bytes = if devram { arena_bytes - build_layout::DEV_IMAGE_SLACK as usize } else { arena_bytes };
    let stack_reserve = build_layout::STACK_RESERVE_BYTES + if devram { build_layout::DEV_STACK_EXTRA } else { 0 };
    let ld = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("oot-boot.ld");
    let dev = devram.then(|| {
        let words: Vec<usize> = loader
            .lines()
            .filter_map(|line| arena_words(line.strip_prefix("pub const DEV_ARENA_WORDS: usize = ")?))
            .collect();
        assert_eq!(words.len(), 1, "unrecognized development arena declaration");
        build_layout::DevArena { ship_bytes: counts[0] * 4, dev_bytes: words[0] * 4, start: dev_arena_start() }
    });
    build_layout::write(&ld, &original, arena_bytes, dev);
    std::fs::write(
        PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("dev_arena_start.rs"),
        format!("{:#x}\n", dev_arena_start()),
    )
    .expect("write dev_arena_start.rs");

    // The stack reserve goes in through the SDK's STACK_RESERVE_OVERRIDE hook: this script must come
    // before the SDK's on the link line.
    let reserve = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("oot-stack-reserve.ld");
    std::fs::write(
        &reserve,
        format!("STACK_RESERVE_OVERRIDE = {:#x};\n", stack_reserve),
    )
    .expect("write stack reserve script");
    println!("cargo:rustc-link-arg=-T{}", reserve.display());
    // The scene core (CORE-ABI.md 4.1): the RAM ends below the core's window (STACK_INIT 0x801FDF00),
    // and psoxide-core.ld stores the core's image after .data and makes `__core_boot` the entry.
    let ram = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("oot-core-ram.ld");
    std::fs::write(&ram, "RAM_SIZE_OVERRIDE = 0x1FE000;\n").expect("write core RAM script");
    println!("cargo:rustc-link-arg=-T{}", ram.display());
    // The scene core's script, then (feature `bootsplash`) the SDK's boot-only script, then the game's psoxide.ld: the SDK's
    // order. psoxide.ld's `__core_next` runs the boot mover whenever psoxide-boot.ld is linked, and .boot is stored right
    // after .data with the core's image after it, so the program's scene-table row covers both.
    let core_ld = repo_root.join(".psoxide/sdk/psoxide-core.ld");
    println!("cargo:rustc-link-arg=-T{}", core_ld.canonicalize().unwrap_or(core_ld).display());
    // The boot splash runs from boot-only memory (psoxide-boot.ld), from the end of .bss up. Not in the relaxed twin: it only supplies symbols for the profile rebind and may outgrow RAM (its boot-only code links as
    // ordinary text there, build_layout.rs).
    if std::env::var_os("CARGO_FEATURE_BOOTSPLASH").is_some() && std::env::var_os("OOT_LAYOUT_RELAX").is_none() {
        // OoT has no heap: its link slack (about 6.5 KB on ship) is smaller than the splash's .boot + .boot_inner, so the
        // SDK default (__heap_end) does not fit. What OoT reclaims after start-up is the bottom of its stack reserve: the
        // stack runs down from STACK_INIT and is shallow while the splash runs, before any scene load.
        // BOOT_STACK_OVERRIDE (psoxide-boot.ld) is the program's statement of its deepest stack while boot code is live:
        // .boot then runs from the end of .bss up to STACK_INIT - BOOT_STACK. 0x8000 covers main's frame, the splash entry
        // and the pad closure on top of psx-splash's own need (__psx_splash_stack_bytes, which the link checks).
        // OOT_BOOT_LD replaces this file.
        let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let over = out.join("oot-boot-stack.ld");
        std::fs::write(&over, "BOOT_STACK_OVERRIDE = 0x8000;\n").expect("write boot stack script");
        let over = std::env::var("OOT_BOOT_LD").map(PathBuf::from).unwrap_or(over);
        println!("cargo:rustc-link-arg=-T{}", over.display());
        let boot_ld = repo_root.join(".psoxide/sdk/psoxide-boot.ld");
        println!("cargo:rustc-link-arg=-T{}", boot_ld.canonicalize().unwrap_or(boot_ld.clone()).display());
        println!("cargo:rerun-if-changed={}", boot_ld.display());
    }
    println!("cargo:rerun-if-env-changed=OOT_BOOT_LD");
    // The relaxed twin (OOT_LAYOUT_RELAX, symbols for the profile rebind only, never run) may outgrow RAM, and its .bss then
    // runs over the core's window: let that link through.
    if std::env::var_os("OOT_LAYOUT_RELAX").is_some() {
        println!("cargo:rustc-link-arg=--no-check-sections");
    }
    // `-T` selects the linker script; `--oformat=binary` dumps a flat PSX-EXE
    // image (the script lays out the executable header) instead of an ELF.
    println!("cargo:rustc-link-arg=-T{}", ld.display());
    // The PGO driver links one build as an ELF to read its DWARF (PSOXIDE_LINK_ELF).
    println!("cargo:rerun-if-env-changed=PSOXIDE_LINK_ELF");
    if std::env::var_os("PSOXIDE_LINK_ELF").is_none() {
        println!("cargo:rustc-link-arg=--oformat=binary");
    } else {
        // The central packer owns extraction/publication from this SAME final
        // ELF. Relocations are required; never produce a second Rust link.
        println!("cargo:rustc-link-arg=--emit-relocs");
    }
    // The function order `psoxide-pgo search` found for the 4 KB instruction cache (see build_layout.rs).
    println!("cargo:rerun-if-env-changed=PSOXIDE_LINK_ORDER");
    println!("cargo:rerun-if-changed=../pgo/oot.order");
    if let Some(order) = build_layout::link_order() {
        println!("cargo:rustc-link-arg=--symbol-ordering-file={}", order.display());
    }
    println!("cargo:rerun-if-changed={}", base_ld.display());
    println!("cargo:rerun-if-changed=build_layout.rs");
    println!("cargo:rerun-if-changed=src/loader.rs");
    // OOT_LINK_MAP=<file> also writes the linker map, which `warpcheck pcmap`
    // reads to name the PCs of an emulator profile (the flat exe has no symbols).
    println!("cargo:rerun-if-env-changed=OOT_LINK_MAP");
    println!("cargo:rerun-if-env-changed=OOT_LAYOUT_RELAX");
    if let Ok(map) = std::env::var("OOT_LINK_MAP") {
        println!("cargo:rustc-link-arg=-Map={map}");
    }
    load_plans(repo_root);
}

/// `scenes/load-plans.txt` as `load_plans::PLANS` (loader.rs `plan_begin`): one `(destination scene id, source scene id or 0xFF for any,
/// first copy id, chunk ids)` per `plan` line, in copy-id order (the order the copies sit in the pack), and `FIRST_COPY`, the lowest copy
/// id. The Makefile reads the same lines to pack the copies.
fn load_plans(repo_root: &std::path::Path) {
    let path = repo_root.join("scenes/load-plans.txt");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).expect("scenes/load-plans.txt");
    let number = |w: &str| -> u32 {
        match w.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => w.parse(),
        }
        .unwrap_or_else(|_| panic!("load-plans.txt: bad number {w}"))
    };
    let mut plans = Vec::new();
    let mut copies = std::collections::BTreeSet::new();
    for line in text.lines().map(str::trim).filter(|l| l.starts_with("plan ")) {
        let (head, ids) = line.split_once(':').expect("load-plans.txt: plan <scene>[/<from>] <base> : <ids>");
        let head: Vec<&str> = head.split_whitespace().collect();
        assert_eq!(head.len(), 3, "load-plans.txt: plan <scene>[/<from>] <base> : <ids>");
        let (scene, from) = match head[1].split_once('/') {
            Some((scene, from)) => (number(scene), number(from)),
            None => (number(head[1]), 0xFF),
        };
        let base = number(head[2]);
        let ids: Vec<u32> = ids.split_whitespace().map(number).collect();
        assert!(scene < 0xFF && from <= 0xFF && !ids.is_empty() && base as usize + ids.len() <= 0x10000, "load-plans.txt: {line}");
        assert!(plans.iter().all(|&(s, f, _, _): &(u32, u32, u32, Vec<u32>)| (s, f) != (scene, from)), "load-plans.txt: two plans for {line}");
        for k in 0..ids.len() as u32 {
            assert!(copies.insert(base + k), "load-plans.txt: copy id {} used twice", base + k);
        }
        plans.push((scene, from, base, ids));
    }
    plans.sort_by_key(|p| p.2);
    let first = plans.first().map_or(0xFFFF, |p| p.2);
    for p in &plans {
        assert!(p.3.iter().all(|&id| id < first), "load-plans.txt: chunk ids must be below the first copy id {first}");
    }
    let mut out = format!("/// Generated by build.rs from scenes/load-plans.txt.\npub const FIRST_COPY: u32 = {first};\n");
    out += "pub static PLANS: &[(u8, u8, u16, &[u16])] = &[\n";
    for (scene, from, base, ids) in &plans {
        let list: Vec<String> = ids.iter().map(u32::to_string).collect();
        out += &format!("    ({scene}, {from}, {base}, &[{}]),\n", list.join(", "));
    }
    out += "];\n";
    let target = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("load_plans.rs");
    std::fs::write(target, out).expect("write load_plans.rs");
}

/// Words of an arena declaration in loader.rs: `K * 1024;` or `K * 1024 + W;` (the 2 MB arena takes the resident image's last
/// bytes word by word since owner images are placed anywhere, 12-06 round 21; tools/arena-pack-check.rs and
/// tools/qualified/build-disc.sh read the same form).
fn arena_words(expr: &str) -> Option<usize> {
    let expr = expr.strip_suffix(';')?;
    let (kilo, extra) = match expr.split_once(" + ") {
        Some((kilo, extra)) => (kilo, extra.parse::<usize>().ok()?),
        None => (expr, 0),
    };
    Some(kilo.strip_suffix(" * 1024")?.parse::<usize>().ok()? * 1024 + extra)
}

/// Feature `devram`: where the development arena starts, `OOT_DEV_ARENA_START` (hex) or 0x80200814. tools/qualified/build-disc.sh
/// links once, reads where this link's 2 MB arena would end, and links again with the start that puts the development arena's end
/// at the same address modulo 4 KB: owner images hang from the arena end, so they then alias resident code in the 4 KB I-cache as
/// they do in the 2 MB build (12-11; the fixed 0x8020E814 had drifted to a different offset once images were placed anywhere).
fn dev_arena_start() -> usize {
    println!("cargo:rerun-if-env-changed=OOT_DEV_ARENA_START");
    let start = match std::env::var("OOT_DEV_ARENA_START") {
        Ok(hex) => usize::from_str_radix(hex.trim_start_matches("0x"), 16).expect("OOT_DEV_ARENA_START is hex"),
        Err(_) => 0x8020_0814,
    };
    assert!(
        (0x8020_0000..0x8020_1000).contains(&start) && start % 4 == 0,
        "OOT_DEV_ARENA_START must be a word in 0x80200000..0x80201000"
    );
    start
}
