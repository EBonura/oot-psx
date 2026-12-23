use std::path::Path;

fn replace_once(script: &mut String, from: &str, to: &str) {
    assert_eq!(
        script.matches(from).count(),
        1,
        "unrecognized linker layout: {from}"
    );
    *script = script.replacen(from, to, 1);
}

/// The stack reserve this game links with (see the comment in `write`); `build.rs` hands it to the
/// SDK script through the `STACK_RESERVE_OVERRIDE` hook.
pub const STACK_RESERVE_BYTES: u32 = 0xB040;

/// Feature `devram` only (8 MB development RAM): what the link-time arena reservation gives back to the resident image
/// (192 KB for statics or a 64 KB pad jump, plus the stack's extra), and the stack reserve's extra. See build.rs.
/// 136 KB under 256 KB so the cold images' storage (the skinned nightmare horses' code, the prologue's, then the eggs') still packs
/// below the arena's end; whole 64 KB steps down from the 0x3E000 it was, so every address after the reservation keeps its 64 KB
/// window residue (the pad measure is unchanged). 0x2E000 left the eggs' storage 6.8 KB past the end once the gate builds' owner
/// images grew; 0x1E000 leaves the resident image 56 KB past the 2 MB bound after the stack's extra.
pub const DEV_IMAGE_SLACK: u32 = 0x1E000;
pub const DEV_STACK_EXTRA: u32 = 0x10000;

/// Feature `devram`: the shipping arena's bytes (the 2 MB build's reservation) and the development arena's (loader.rs
/// DEV_ARENA_WORDS), for the development arena's symbols.
pub struct DevArena {
    pub ship_bytes: usize,
    pub dev_bytes: usize,
    /// The development arena's first byte (game/build.rs `dev_arena_start`).
    pub start: usize,
}

/// The function order this link follows: `pgo/oot.order`, one mangled name a line, written by the SDK's `psoxide-pgo search` and `place`
/// from fetch traces of play, a cold boot and a scene load. It keeps functions that run together from sharing lines of the 4 KB
/// instruction cache. The boot and load traces matter: with `loader::directory_entry`, `vram::Bands::place` and memcpy on the same lines
/// the title loads one or two ticks later. Search again after a change to a busy function (pgo/README.md, "Function order").
/// `PSOXIDE_LINK_ORDER` names another file, or "-" for the compiler's own order.
pub fn link_order() -> Option<std::path::PathBuf> {
    let order = match std::env::var_os("PSOXIDE_LINK_ORDER") {
        Some(file) if file == "-" => return None,
        Some(file) => file.into(),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../pgo/oot.order"),
    };
    assert!(order.is_file(), "no function order at {}", order.display());
    Some(order)
}

pub fn write(path: &Path, original: &str, arena_bytes: usize, dev: Option<DevArena>) {
    let mut script = original.to_owned();
    // MEASUREMENT ONLY: OOT_LAYOUT_RELAX=1 lets the image grow past the RAM bound so the link still
    // yields a map of an over-size build.
    let relax = std::env::var_os("OOT_LAYOUT_RELAX").is_some();
    if relax {
        replace_once(&mut script, "LENGTH = EXE_HEAD_BYTES + RAM_BASE + RAM_SIZE - LOAD_ADDR - STACK_RESERVE", "LENGTH = EXE_HEAD_BYTES + RAM_BASE + RAM_SIZE - LOAD_ADDR - STACK_RESERVE + 0x400000");
    }
    // The stack. The SDK's script reserves 32 KB, but this game's stack goes deeper than that: the deepest
    // path measured (a scene load with the music engine live, and the Deku Tree's room construction) is
    // about 40,100 bytes below the top of RAM. The statics may only reach as far as the reserve leaves
    // them, so the reserve is what the link enforces: 44 KB (was 42 KB, which the deepest journey path used to within 256 B and every feature lane fought over; the 2 KB came from the scene-table headroom), with the journeys asserting the depth they
    // see stays under it (`OOT_STACK_DEPTH`, `frametime::lock`). A stack past the end of the statics
    // overwrites the runtime's own words (IRQ vectors, the VBlank count) and the game hangs.
    // True ELF VMAs in unused PS1 mirrors, as the shared guard module contract
    // requires. These are link identities, never runtime allocations. Explicit
    // low LMAs preserve the old arena storage envelopes in the same final link.
    replace_once(
        &mut script,
        "ENTRY(_start)",
        "MEMORY { OOT_FOREST (rx) : ORIGIN = 0x80408000, LENGTH = 64K\n OOT_SHOP (rx) : ORIGIN = 0x80418000, LENGTH = 64K\n OOT_MODE (rx) : ORIGIN = 0x80438000, LENGTH = 64K\n OOT_PLAYER (rx) : ORIGIN = 0x80468000, LENGTH = 64K\n OOT_BOX (rx) : ORIGIN = 0x80488000, LENGTH = 64K\n OOT_TREEMOUTH (rx) : ORIGIN = 0x80498000, LENGTH = 64K\n OOT_EN_KAREBABA (rx) : ORIGIN = 0x80478000, LENGTH = 64K\n OOT_CAMERA (rx) : ORIGIN = 0x804C8000, LENGTH = 64K\n OOT_TREASURE_LIGHT (rx) : ORIGIN = 0x804B8000, LENGTH = 64K\n OOT_COLLISION_ENGINE (rx) : ORIGIN = 0x804D8000, LENGTH = 64K\n OOT_PLAYER_ACTION (rx) : ORIGIN = 0x804E8000, LENGTH = 64K\n OOT_HUD (rx) : ORIGIN = 0x804F8000, LENGTH = 64K\n OOT_DUNGEON (rx) : ORIGIN = 0x80428000, LENGTH = 64K\n OOT_SKULLTULA (rx) : ORIGIN = 0x80448000, LENGTH = 64K\n OOT_SKULLWALL (rx) : ORIGIN = 0x80458000, LENGTH = 64K\n OOT_DOOR (rx) : ORIGIN = 0x804A8000, LENGTH = 64K\n OOT_GOHMA (rx) : ORIGIN = 0x80508000, LENGTH = 64K\n OOT_NIGHTMARE (rx) : ORIGIN = 0x80518000, LENGTH = 64K\n OOT_PUZZLES (rx) : ORIGIN = 0x80528000, LENGTH = 64K\n OOT_ARROW (rx) : ORIGIN = 0x80538000, LENGTH = 64K\n OOT_LIFT (rx) : ORIGIN = 0x80548000, LENGTH = 64K\n OOT_PAUSE (rx) : ORIGIN = 0x80558000, LENGTH = 64K\n OOT_VILLAGER (rx) : ORIGIN = 0x80568000, LENGTH = 64K\n OOT_WORLD (rx) : ORIGIN = 0x80578000, LENGTH = 64K\n OOT_SWORD (rx) : ORIGIN = 0x80588000, LENGTH = 64K\n OOT_ROOM (rx) : ORIGIN = 0x80598000, LENGTH = 64K\n OOT_DIVE (rx) : ORIGIN = 0x805A8000, LENGTH = 64K\n OOT_PROLOGUE (rx) : ORIGIN = 0x805B8000, LENGTH = 64K\n OOT_EGGS (rx) : ORIGIN = 0x805C8000, LENGTH = 64K\n OOT_STORY (rx) : ORIGIN = 0x805D8000, LENGTH = 64K\n OOT_OCARINA (rx) : ORIGIN = 0x805E8000, LENGTH = 64K }\nENTRY(_start)",
    );
    // Plain names belong only to the two explicitly attributed boot sections.
    // Unknown input text is collected below and makes the link fail.
    replace_once(
        &mut script,
        "*(.text .text.*);",
        r#"*(EXCLUDE_FILE (*compiler_builtins*) .text .text._* .text.oot_actor_veneer .text.hot.* .text.unlikely.* .text.bios.* .text.psx_rt_* .text.psx_diag_* .text.main .text.memcpy .text.memmove .text.memset .text.memcmp .text.fmaximum_numf .text.fminimum_numf);
        /* Shared integer, memory and single-precision builtins stay resident.
           The original libultra double polynomial is Camera-only (same-link
           IR attribution). Unknown new builtins fail .unexpected_text below. */
        *(.text.*17compiler_builtins3mem7memmove .text.*17compiler_builtins3int19specialized_div_rem11u64_div_rem);
        *(.text.*17compiler_builtins5float3add8___addsf3 .text.*17compiler_builtins5float3div8___divsf3 .text.*17compiler_builtins5float3mul8___mulsf3);
        *(.text.__addsf3 .text.__divsf3 .text.__eqsf2 .text.__fixsfsi .text.__fixunssfsi .text.__floatsisf .text.__floatunsisf);
        *(.text.__gesf2 .text.__gtsf2 .text.__lesf2 .text.__ltsf2 .text.__mulsf3 .text.__nesf2 .text.__subsf3 .text.__udivdi3 .text.__unordsf2);
        *(.text.memcpy .text.memmove .text.memset .text.memcmp .text.fmaximum_numf .text.fminimum_numf);"#
    );
    // The dispatch section is 8-aligned: end the resident text on the same boundary, whatever the last input was.
    replace_once(&mut script, "__text_end = .;", ". = ALIGN(8);\n    __resident_text_end = .;");
    let bank = format!(
        r#"
    .oot_dispatch : {{
        __oot_dispatch_start = .;
        *(.text.oot_dispatch);
        . = ALIGN(4);
        /* Zero-initialised statics tagged #[link_section = ".bss.oot_pad"] live in the padding below: the
           padding is dead space whatever happens (text grows into it for free), and an object here
           costs no image bytes at the far end. They are zero bytes in the image, and a zero word is a
           nop to the hazard scan that covers this range, so only zero-initialised statics may be tagged.
           The padding that is left over is __oot_dispatch_end - __oot_pad_used_end. */
        __oot_pad_start = .;
        *(.bss.oot_pad .bss.oot_pad.*);
        . = ALIGN(16);
        __oot_pad_used_end = .;
        /* Arena placement. Owner images are anywhere packages (overlay-compose --placement anywhere):
           the runtime places them first fit at any word address, so the code capacity
           (scene_actors::layout::capacity) no longer depends on the arena's address modulo 64 KB and
           the arena starts right after the resident statics, with no residue padding. */
        __oot_dispatch_end = .;
    }} > IMAGE
    .oot_boot : {{
        __oot_boot_start = .;
        *(.text.oot_boot);
        . = ALIGN(4);
        __oot_boot_text_end = .;
        __text_end = .;
    }} > IMAGE
    .oot_boot_constants : {{
        *(.rodata.oot_boot_assets);
        /* Title upload scratch is initialized in the image and protected by
           the same no-cross-reference rule as the one-shot asset bytes. */
        *(.data.oot_boot_scratch);
        *(.rodata.*5intro3run*);
        *(.rodata.*5intro12render_scene*);
        /* The file select is front-end code only: its jump tables and constants retire with the bank. */
        *(.rodata.*4menu*);
        *(.rodata.*11boot_assets12run_frontend* .rodata.*11boot_assets9init_menu*);
        . = ALIGN(4);
        __oot_boot_storage_end = .;
    }} > IMAGE
    __oot_arena_start = __oot_boot_start;
    __oot_arena_end = __oot_arena_start + {arena_bytes};
    /* Cold VMAs are real mirror-linked addresses in the SAME final ELF.
       Their low LMAs keep the original reusable arena storage reservation;
       the publisher excludes all cold sections from the resident executable.
       Registry relocation installs them only into the checked caller tail.
       The LMAs are a link-time reservation only (nothing reads the *_storage symbols, and the disc is byte-identical with
       either placement), so the images are packed back to back, each starting where the previous one ended: a new owner
       image costs its own size here, not a 64 KB window hop, and the tail left before __oot_arena_end (about 478 KB with
       the owners of 11-03) is the room every later dungeon's owners have. The only fixed point is the first image, which
       must stay clear of the live title prefix. */
    __oot_forest_link = ORIGIN(OOT_FOREST);
    __oot_shop_link = ORIGIN(OOT_SHOP);
    __oot_forest_storage = ALIGN(__oot_arena_start + 90112 + 0x8000, 0x10000) - 0x8000;
    .oot_arena_before_code (NOLOAD) : {{ . = __oot_forest_storage; }} > IMAGE
    .overlay.oot_forest.text __oot_forest_link : AT(__oot_forest_storage) {{
        __oot_forest_text_start = .;
        *(.overlay.oot_forest.text);
        . = ALIGN(4);
        __oot_forest_text_end = .;
    }} > OOT_FOREST
    .overlay.oot_forest.rodata : AT(__oot_forest_storage + SIZEOF(.overlay.oot_forest.text)) {{
        *(.overlay.oot_forest.rodata);
        /* En_Owl motion emits a switch into the Forest update root. */
        *(.rodata.oot_forest_update_props);
        /* Actual b6df5bae map-owned compiler tables (308 bytes before align).
           Keep self-code jump tables with their forest image. No broad module
           wildcard; final ELF relocations remain the ownership authority. */
        *(.rodata.*4mido*4Mido15advance_message*);
        *(.rodata.*6actors6forest10draw_actor*);
        *(.rodata.*6actors10ko_text_id*);
        *(.rodata.*6actors16ko_anim_for_type*);
        *(.rodata.*6actors8classify*);
        *(.rodata.*6actors6forest13item00_update*);
        . = ALIGN(4);
        __oot_forest_image_end = .;
    }} > OOT_FOREST
    __oot_forest_storage_end = ABSOLUTE(__oot_forest_storage) + SIZEOF(.overlay.oot_forest.text) + SIZEOF(.overlay.oot_forest.rodata);
    __oot_shop_storage = ALIGN(__oot_forest_storage_end + 136, 16);
    .oot_arena_between_code __oot_forest_storage_end (NOLOAD) : {{ . = __oot_shop_storage; }} > IMAGE
    .overlay.oot_shop.text __oot_shop_link : AT(__oot_shop_storage) {{
        __oot_shop_text_start = .;
        *(.overlay.oot_shop.text);
        . = ALIGN(4);
        __oot_shop_text_end = .;
    }} > OOT_SHOP
    .overlay.oot_shop.rodata : AT(__oot_shop_storage + SIZEOF(.overlay.oot_shop.text)) {{
        *(.overlay.oot_shop.rodata);
        /* Exact59ac resident jump tables contain38 R_MIPS_32 references to
           Shop code. These tables are wholly used by the admitted Shop leaves;
           they are owned readonly data, never resident callback bindings. */
        *(.rodata.*14shield_message*);
        *(.rodata.*13shop_purchase*5Shelf6update*);
        *(.rodata.*10shop_goods7can_buy*);
        *(.rodata.*10shop_goods9quick_buy*);
        *(.rodata.*11shop_assets9supported*);
        *(.rodata.oot_shop_tick_dialogue);
        /* The keeper's and the shelf's message ids (their payloads are the shop's text pack in the arena, which a Dialogue may
           view until the room is left). OACT is read only during checked owned Keeper construction. */
        *(.rodata.*12KEEPER_TEXTS0);
        *(.rodata.*12SHIELD_TEXTS0);
        *(.rodata.*18KOKIRI_SHOP_ACTORS7ALIGNED0);
        . = ALIGN(4);
        __oot_shop_image_end = .;
    }} > OOT_SHOP
    __oot_shop_storage_end = ABSOLUTE(__oot_shop_storage) + SIZEOF(.overlay.oot_shop.text) + SIZEOF(.overlay.oot_shop.rodata);
    __oot_mode_link = ORIGIN(OOT_MODE);
    __oot_mode_storage = ALIGN(__oot_shop_storage_end + 136, 16);
    .oot_arena_before_mode __oot_shop_storage_end (NOLOAD) : {{ . = __oot_mode_storage; }} > IMAGE
    .overlay.oot_mode.text __oot_mode_link : AT(__oot_mode_storage) {{
        __oot_mode_text_start = .;
        *(.overlay.oot_mode.text);
        . = ALIGN(4);
        __oot_mode_text_end = .;
    }} > OOT_MODE
    .overlay.oot_mode.rodata : AT(__oot_mode_storage + SIZEOF(.overlay.oot_mode.text)) {{
        *(.overlay.oot_mode.rodata);
        /* Exact measured Mode-owned controller/UI readonly families (the pause's own are the Pause image's). */
        *(.rodata.*9game_over*8GameOver10tick_modal*);
        *(.rodata.*12game_over_ui*2Ui4draw*);
        *(.rodata.*8pause_ui*2Ui10upload_art*);
        /* The scene change's model swap (its jump and switch tables). */
        *(.rodata.*oot_mode_swap_models);
        . = ALIGN(4);
        __oot_mode_image_end = .;
    }} > OOT_MODE
    __oot_mode_storage_end = ABSOLUTE(__oot_mode_storage) + SIZEOF(.overlay.oot_mode.text) + SIZEOF(.overlay.oot_mode.rodata);
    __oot_player_link = ORIGIN(OOT_PLAYER);
    __oot_player_storage = ALIGN(__oot_mode_storage_end + 136, 16);
    .oot_arena_before_player __oot_mode_storage_end (NOLOAD) : {{ . = __oot_player_storage; }} > IMAGE
    .overlay.oot_player.text __oot_player_link : AT(__oot_player_storage) {{
        __oot_player_text_start = .;
        *(.overlay.oot_player.text);
        . = ALIGN(4);
        __oot_player_text_end = .;
    }} > OOT_PLAYER
    .overlay.oot_player.rodata : AT(__oot_player_storage + SIZEOF(.overlay.oot_player.text)) {{
        *(.overlay.oot_player.rodata);
        *(.rodata.*16ending_fill_play*);
        *(.rodata.*15attention_frame*);
        *(.rodata.*9attention*);
        *(.rodata.*6actors*25static_attention_snapshot*);
        /* Exact newly owned action method compiler selector families only. */
        *(.rodata.*6player*11update_tick*);
        *(.rodata.*6player*22update_tick_background*);
        *(.rodata.*6player*28update_tick_focus_background*);
        *(.rodata.*6player*12action_crawl*);
        *(.rodata.*6player*15scene_collision*);
        *(.rodata.*6player*13process_stick*);
        *(.rodata.*6player*13speed_and_yaw*);
        *(.rodata.*6player*11action_idle*);
        *(.rodata.*6player*11action_turn*);
        *(.rodata.*6player*10action_run*);
        *(.rodata.*6player*8run_anim*);
        *(.rodata.*6player*11action_fall*);
        *(.rodata.*6player*11action_roll*);
        *(.rodata.*6player*21setup_idle_after_roll*);
        *(.rodata.*6player*11action_talk*);
        *(.rodata.*6player*12publish_body*);
        *(.rodata.*6player*16record_body_draw*);

        *(.rodata.*12shield_guard*12compute_pose*);
        *(.rodata.*5sword*6Attack*);
        /* The press that starts a move and the blade's registration stay in this image; the sword's frame is the Sword image's (its tables follow it there). */
        *(.rodata.*5sword*5Sword5begin* .rodata.*5sword*5Sword14press_selected* .rodata.*5sword*5Sword10press_jump* .rodata.*5sword*5Sword20register_active_tick* .rodata.*5sword*5Sword13register_tick*);
        . = ALIGN(4);
        __oot_player_image_end = .;
    }} > OOT_PLAYER
    __oot_player_storage_end = ABSOLUTE(__oot_player_storage) + SIZEOF(.overlay.oot_player.text) + SIZEOF(.overlay.oot_player.rodata);
    /* Original En_Box profile000A, shared reservation module7/chunk131. */
    __oot_box_link = ORIGIN(OOT_BOX);
    __oot_box_storage = ALIGN(__oot_player_storage_end + 136, 16);
    .oot_arena_before_box __oot_player_storage_end (NOLOAD) : {{ . = __oot_box_storage; }} > IMAGE
    .overlay.oot_box.text __oot_box_link : AT(__oot_box_storage) {{
        __oot_box_text_start = .; *(.overlay.oot_box.text); . = ALIGN(4); __oot_box_text_end = .;
    }} > OOT_BOX
    .overlay.oot_box.rodata : AT(__oot_box_storage + SIZEOF(.overlay.oot_box.text)) {{
        *(.overlay.oot_box.rodata); *(.rodata.*9box_actor*); *(.rodata.*11box_profile*);
        *(.rodata.*11chest_clock*); . = ALIGN(4); __oot_box_image_end = .;
    }} > OOT_BOX
    __oot_box_storage_end = ABSOLUTE(__oot_box_storage) + SIZEOF(.overlay.oot_box.text) + SIZEOF(.overlay.oot_box.rodata);
    ASSERT(__oot_box_image_end + 136 - __oot_box_link <= 65536, "box exceeds SDK signed-low window")
    ASSERT(__oot_box_storage >= __oot_player_storage_end + 136, "box storage overlaps player")
    ASSERT(__oot_box_storage_end + 136 <= __oot_arena_end, "box exceeds unchanged arena")
    /* Gohma module16/chunk146: Boss_Goma, En_Goma, the lair's heart and warp. Its backing sits right behind the Box's, in the part of
       that 64K window the Box leaves free (the 59 KB before the Treemouth: there is no room for a 17th window in the arena). */
    __oot_gohma_link = ORIGIN(OOT_GOHMA);
    __oot_gohma_storage = ALIGN(__oot_box_storage_end + 136, 16);
    .oot_arena_before_gohma __oot_box_storage_end (NOLOAD) : {{ . = __oot_gohma_storage; }} > IMAGE
    .overlay.oot_gohma.text __oot_gohma_link : AT(__oot_gohma_storage) {{
        __oot_gohma_text_start = .; *(.overlay.oot_gohma.text); . = ALIGN(4); __oot_gohma_text_end = .;
    }} > OOT_GOHMA
    .overlay.oot_gohma.rodata : AT(__oot_gohma_storage + SIZEOF(.overlay.oot_gohma.text)) {{
        *(.overlay.oot_gohma.rodata);
        *(.rodata.*5gohma*);
        *(.rodata.*4goma*);
        *(.rodata.*11gohma_world*);
        *(.rodata.*10gohma_bank*);
        . = ALIGN(4); __oot_gohma_image_end = .;
    }} > OOT_GOHMA
    __oot_gohma_storage_end = ABSOLUTE(__oot_gohma_storage) + SIZEOF(.overlay.oot_gohma.text) + SIZEOF(.overlay.oot_gohma.rodata);
    ASSERT(__oot_gohma_link >= 0x80200000 && __oot_gohma_image_end + 136 <= 0x80800000, "Gohma mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_gohma.text) == __oot_gohma_storage, "Gohma LMA changed")
    ASSERT(ADDR(.overlay.oot_gohma.rodata) == __oot_gohma_text_end, "Gohma readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_gohma.rodata) == __oot_gohma_storage + SIZEOF(.overlay.oot_gohma.text), "Gohma readonly LMA gap")
    ASSERT(__oot_gohma_text_end > __oot_gohma_text_start, "missing Gohma code image")
    ASSERT(__oot_gohma_image_end + 136 - __oot_gohma_link <= 65536, "Gohma signed-low window overflow")
    ASSERT(__oot_gohma_storage >= __oot_box_storage_end + 136, "Gohma backing overlaps the Box")
    ASSERT(__oot_gohma_storage_end + 136 <= __oot_treemouth_storage, "Gohma backing outgrew the Box's window")
    __oot_treemouth_link = ORIGIN(OOT_TREEMOUTH);
    __oot_treemouth_storage = ALIGN(__oot_gohma_storage_end + 136, 16);
    .oot_arena_before_treemouth __oot_gohma_storage_end (NOLOAD) : {{ . = __oot_treemouth_storage; }} > IMAGE
    .overlay.oot_treemouth.text __oot_treemouth_link : AT(__oot_treemouth_storage) {{
        __oot_treemouth_text_start = .; *(.overlay.oot_treemouth.text); . = ALIGN(4); __oot_treemouth_text_end = .;
    }} > OOT_TREEMOUTH
    .overlay.oot_treemouth.rodata : AT(__oot_treemouth_storage + SIZEOF(.overlay.oot_treemouth.text)) {{
        *(.overlay.oot_treemouth.rodata); *(.rodata.*14treemouth_bank*);
        /* tree_sequence InitError formatting remains resident, including its
           compiler switch table; it is used before Mouth code is admitted. */
        *(.rodata.*8titlecam*15player_relative*); *(.rodata.*8titlecam*12world_camera*); *(.rodata.*8titlecam*14player_command*);
        *(.rodata.*9treemouth*); *(.rodata.*14treemouth_actor*); . = ALIGN(4); __oot_treemouth_image_end = .;
    }} > OOT_TREEMOUTH
    __oot_treemouth_storage_end = ABSOLUTE(__oot_treemouth_storage) + SIZEOF(.overlay.oot_treemouth.text) + SIZEOF(.overlay.oot_treemouth.rodata);
    ASSERT(__oot_treemouth_image_end + 136 - __oot_treemouth_link <= 65536, "treemouth exceeds SDK signed-low window")
    ASSERT(__oot_treemouth_storage >= __oot_box_storage_end + 136, "treemouth storage overlaps player")
    ASSERT(__oot_treemouth_storage_end + 136 <= __oot_arena_end, "treemouth exceeds unchanged arena")
    __oot_en_karebaba_link = ORIGIN(OOT_EN_KAREBABA);
    /* Nightmare module17/chunk225: the new game's nightmare beat. Its backing sits right behind the Mouth's, in the part of that 64K
       window the Mouth leaves free (the Gohma owner does the same behind the Box's). */
    __oot_nightmare_link = ORIGIN(OOT_NIGHTMARE);
    __oot_nightmare_storage = ALIGN(__oot_treemouth_storage_end + 136, 16);
    .oot_arena_before_nightmare __oot_treemouth_storage_end (NOLOAD) : {{ . = __oot_nightmare_storage; }} > IMAGE
    .overlay.oot_nightmare.text __oot_nightmare_link : AT(__oot_nightmare_storage) {{
        __oot_nightmare_text_start = .; *(.overlay.oot_nightmare.text); . = ALIGN(4); __oot_nightmare_text_end = .;
    }} > OOT_NIGHTMARE
    .overlay.oot_nightmare.rodata : AT(__oot_nightmare_storage + SIZEOF(.overlay.oot_nightmare.text)) {{
        *(.overlay.oot_nightmare.rodata);
        /* run_nightmare is linked into this image; its jump table (real-time builds) stays with it. */
        *(.rodata.*5intro13run_nightmare);
        . = ALIGN(4); __oot_nightmare_image_end = .;
    }} > OOT_NIGHTMARE
    __oot_nightmare_storage_end = ABSOLUTE(__oot_nightmare_storage) + SIZEOF(.overlay.oot_nightmare.text) + SIZEOF(.overlay.oot_nightmare.rodata);
    ASSERT(__oot_nightmare_link >= 0x80200000 && __oot_nightmare_image_end + 136 <= 0x80800000, "Nightmare mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_nightmare.text) == __oot_nightmare_storage, "Nightmare LMA changed")
    ASSERT(ADDR(.overlay.oot_nightmare.rodata) == __oot_nightmare_text_end, "Nightmare readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_nightmare.rodata) == __oot_nightmare_storage + SIZEOF(.overlay.oot_nightmare.text), "Nightmare readonly LMA gap")
    ASSERT(__oot_nightmare_text_end > __oot_nightmare_text_start, "missing Nightmare code image")
    ASSERT(__oot_nightmare_image_end + 136 - __oot_nightmare_link <= 65536, "Nightmare signed-low window overflow")
    ASSERT(__oot_nightmare_storage >= __oot_treemouth_storage_end + 136, "Nightmare backing overlaps the Mouth")
    __oot_en_karebaba_storage = ALIGN(__oot_nightmare_storage_end + 136, 16);
    .oot_arena_before_en_karebaba __oot_nightmare_storage_end (NOLOAD) : {{ . = __oot_en_karebaba_storage; }} > IMAGE
    .overlay.oot_en_karebaba.text __oot_en_karebaba_link : AT(__oot_en_karebaba_storage) {{
        __oot_en_karebaba_text_start = .;
        *(.overlay.oot_en_karebaba.text);
        . = ALIGN(4);
        __oot_en_karebaba_text_end = .;
    }} > OOT_EN_KAREBABA
    .overlay.oot_en_karebaba.rodata : AT(__oot_en_karebaba_storage + SIZEOF(.overlay.oot_en_karebaba.text)) {{
        *(.overlay.oot_en_karebaba.rodata);
        *(.rodata.*8karebaba*5State*);
        *(.rodata.*14karebaba_actor*);
        *(.rodata.*13karebaba_draw*);
        *(.rodata.*16karebaba_profile*);
        . = ALIGN(4);
        __oot_en_karebaba_image_end = .;
    }} > OOT_EN_KAREBABA
    __oot_en_karebaba_storage_end = ABSOLUTE(__oot_en_karebaba_storage) + SIZEOF(.overlay.oot_en_karebaba.text) + SIZEOF(.overlay.oot_en_karebaba.rodata);
    ASSERT(__oot_en_karebaba_link >= 0x80200000 && __oot_en_karebaba_image_end + 136 <= 0x80800000, "C7 mirror outside SDK contract")
    ASSERT(ADDR(.overlay.oot_en_karebaba.rodata) == __oot_en_karebaba_text_end, "C7 readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_en_karebaba.rodata) == __oot_en_karebaba_storage + SIZEOF(.overlay.oot_en_karebaba.text), "C7 readonly LMA gap")
    ASSERT(__oot_en_karebaba_image_end + 136 - __oot_en_karebaba_link <= 65536, "C7 signed-low window overflow")
    ASSERT(__oot_en_karebaba_storage >= __oot_treemouth_storage_end + 136, "C7 backing overlaps Mouth")
    ASSERT(__oot_en_karebaba_storage_end + 136 <= __oot_arena_end, "C7 backing exceeds unchanged arena")
    /* Camera module11/chunk140 retains numeric state in its caller. */
    __oot_camera_link = ORIGIN(OOT_CAMERA);
    __oot_camera_storage = ALIGN(__oot_en_karebaba_storage_end + 136, 16);
    .oot_arena_before_camera __oot_en_karebaba_storage_end (NOLOAD) : {{ . = __oot_camera_storage; }} > IMAGE
    .overlay.oot_camera.text __oot_camera_link : AT(__oot_camera_storage) {{
        __oot_camera_text_start = .;
        *(.overlay.oot_camera.text);
        /* Keep exact soft-double arithmetic with its only callers, sinf/cosf.
           Include both compiler wrapper symbols and their real code bodies. */
        *(.text.*17compiler_builtins5float3add8___adddf3 .text.*17compiler_builtins5float3mul8___muldf3);
        *(.text.__adddf3 .text.__extendsfdf2 .text.__fixdfsi .text.__floatsidf .text.__gedf2 .text.__gtdf2 .text.__muldf3 .text.__truncdfsf2 .text.__unorddf2);
        . = ALIGN(4);
        __oot_camera_text_end = .;
    }} > OOT_CAMERA
    .overlay.oot_camera.rodata : AT(__oot_camera_storage + SIZEOF(.overlay.oot_camera.text)) {{
        *(.overlay.oot_camera.rodata);
        *(.rodata.oot_camera_normal);
        /* Only cold methods' compiler tables. Shared geometry and scalar
           helpers keep their resident readonly inputs. */
        *(.rodata.*9followcam*9FollowCam3new*);
        *(.rodata.*9followcam*9FollowCam15request_setting*);
        *(.rodata.*9followcam*9FollowCam6update*);
        *(.rodata.*9followcam*9FollowCam7normal1*);
        *(.rodata.*9followcam*9FollowCam9parallel1*);
        *(.rodata.*9followcam*9FollowCam7normal2* .rodata.*9followcam*9FollowCam7battle4* .rodata.*9followcam*9FollowCam7row_end*);
        /* The door and crawlspace cameras (Camera_Special9, Camera_Subj4) and the hand-back, which inlines request_setting's table. */
        *(.rodata.*9followcam*9FollowCam15change_door_cam* .rodata.*9followcam*9FollowCam8special9*);
        *(.rodata.*9followcam*9FollowCam12special9_end* .rodata.*9followcam*9FollowCam9check_oob*);
        *(.rodata.*9followcam*9FollowCam20restore_prev_setting* .rodata.*9followcam*9FollowCam5subj4*);
        /* The start camera's hand-back (CAM_SET_START0/1) inlines the same setting table. */
        *(.rodata.*9followcam*9FollowCam15start_hand_back*);
        *(.rodata.*9collision*3Col10crawl_line*);
        *(.rodata.*12chest_camera*11ChestCamera3new*);
        *(.rodata.*12chest_camera*11ChestCamera6update*);
        *(.rodata.*12chest_camera*11ChestCamera12presentation*);
        *(.rodata.*12focus_camera*8Friendly5begin* .rodata.*12focus_camera*8Friendly6finish*);
        *(.rodata.*12focus_camera*6Battle5begin* .rodata.*12focus_camera*6Battle6finish*);
        . = ALIGN(4);
        __oot_camera_image_end = .;
    }} > OOT_CAMERA
    __oot_camera_storage_end = ABSOLUTE(__oot_camera_storage) + SIZEOF(.overlay.oot_camera.text) + SIZEOF(.overlay.oot_camera.rodata);
    ASSERT(__oot_camera_link >= 0x80200000 && __oot_camera_image_end + 136 <= 0x80800000, "camera mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_camera.text) == __oot_camera_storage, "camera LMA changed")
    ASSERT(ADDR(.overlay.oot_camera.rodata) == __oot_camera_text_end, "camera readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_camera.rodata) == __oot_camera_storage + SIZEOF(.overlay.oot_camera.text), "camera readonly LMA gap")
    ASSERT(__oot_camera_text_end > __oot_camera_text_start, "missing camera code image")
    ASSERT(__oot_camera_image_end + 136 - __oot_camera_link <= 65536, "camera signed-low window overflow")
    ASSERT(__oot_camera_storage >= __oot_en_karebaba_storage_end + 136, "camera backing overlaps C7")
    ASSERT(__oot_camera_storage_end + 136 <= __oot_arena_end, "camera backing exceeds unchanged arena")
    /* Original Demo_Tre_Lgt00AA, module10/chunk136. */
    __oot_treasure_light_link = ORIGIN(OOT_TREASURE_LIGHT);
    __oot_treasure_light_storage = ALIGN(__oot_camera_storage_end + 136, 16);
    .oot_arena_before_treasure_light __oot_camera_storage_end (NOLOAD) : {{ . = __oot_treasure_light_storage; }} > IMAGE
    .overlay.oot_treasure_light.text __oot_treasure_light_link : AT(__oot_treasure_light_storage) {{
        __oot_treasure_light_text_start = .;
        *(.overlay.oot_treasure_light.text);
        . = ALIGN(4);
        __oot_treasure_light_text_end = .;
    }} > OOT_TREASURE_LIGHT
    .overlay.oot_treasure_light.rodata : AT(__oot_treasure_light_storage + SIZEOF(.overlay.oot_treasure_light.text)) {{
        *(.overlay.oot_treasure_light.rodata);
        /* Cold draw/update tables only; Mode resource parsers stay in Mode. */
        *(.rodata.oot_treasure_light_*);
        *(.rodata.*16chest_light_draw4draw*);
        *(.rodata.*11chest_curve*5Curve5joint*);
        *(.rodata.*11chest_light*5Light6update*);
        *(.rodata.*10compositor*10Compositor6update*);
        *(.rodata.*8material*8Material7compose*);
        . = ALIGN(4);
        __oot_treasure_light_image_end = .;
    }} > OOT_TREASURE_LIGHT
    __oot_treasure_light_storage_end = ABSOLUTE(__oot_treasure_light_storage) + SIZEOF(.overlay.oot_treasure_light.text) + SIZEOF(.overlay.oot_treasure_light.rodata);
    ASSERT(__oot_treasure_light_link >= 0x80200000 && __oot_treasure_light_image_end + 136 <= 0x80800000, "treasure light mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_treasure_light.text) == __oot_treasure_light_storage, "treasure light LMA changed")
    ASSERT(ADDR(.overlay.oot_treasure_light.rodata) == __oot_treasure_light_text_end, "treasure light readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_treasure_light.rodata) == __oot_treasure_light_storage + SIZEOF(.overlay.oot_treasure_light.text), "treasure light readonly LMA gap")
    ASSERT(__oot_treasure_light_text_end > __oot_treasure_light_text_start, "missing treasure light code image")
    ASSERT(__oot_treasure_light_image_end + 136 - __oot_treasure_light_link <= 65536, "treasure light signed-low window overflow")
    ASSERT(__oot_treasure_light_storage >= __oot_camera_storage_end + 136, "treasure light backing overlaps camera")
    ASSERT(__oot_treasure_light_storage_end + 136 <= __oot_arena_end, "treasure light backing exceeds unchanged arena")
    /* Shared original geometry/arbitration engine, module12/chunk141. */
    __oot_collision_engine_link = ORIGIN(OOT_COLLISION_ENGINE);
    __oot_collision_engine_storage = ALIGN(__oot_treasure_light_storage_end + 136, 16);
    .oot_arena_before_collision_engine __oot_treasure_light_storage_end (NOLOAD) : {{ . = __oot_collision_engine_storage; }} > IMAGE
    .overlay.oot_collision_engine.text __oot_collision_engine_link : AT(__oot_collision_engine_storage) {{
        __oot_collision_engine_text_start = .; *(.overlay.oot_collision_engine.text); . = ALIGN(4); __oot_collision_engine_text_end = .;
    }} > OOT_COLLISION_ENGINE
    .overlay.oot_collision_engine.rodata : AT(__oot_collision_engine_storage + SIZEOF(.overlay.oot_collision_engine.text)) {{
        *(.overlay.oot_collision_engine.rodata);
        *(.rodata.*16collision_engine*);
        *(.rodata.*16camera_collision*);
        *(.rodata.*9collision*35transform_background_vertices_owned*);
        *(.rodata.*15actor_collision*15player_contacts*);
        . = ALIGN(4); __oot_collision_engine_image_end = .;
    }} > OOT_COLLISION_ENGINE
    __oot_collision_engine_storage_end = ABSOLUTE(__oot_collision_engine_storage) + SIZEOF(.overlay.oot_collision_engine.text) + SIZEOF(.overlay.oot_collision_engine.rodata);
    ASSERT(__oot_collision_engine_link >= 0x80200000 && __oot_collision_engine_image_end + 136 <= 0x80800000, "collision engine mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_collision_engine.text) == __oot_collision_engine_storage, "collision engine LMA changed")
    ASSERT(ADDR(.overlay.oot_collision_engine.rodata) == __oot_collision_engine_text_end, "collision engine readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_collision_engine.rodata) == __oot_collision_engine_storage + SIZEOF(.overlay.oot_collision_engine.text), "collision engine readonly LMA gap")
    ASSERT(__oot_collision_engine_text_end > __oot_collision_engine_text_start, "missing collision engine code image")
    ASSERT(__oot_collision_engine_image_end + 136 - __oot_collision_engine_link <= 65536, "collision engine signed-low window overflow")
    ASSERT(__oot_collision_engine_storage >= __oot_treasure_light_storage_end + 136, "collision engine backing overlaps treasure light")
    ASSERT(__oot_collision_engine_storage_end + 136 <= __oot_arena_end, "collision engine backing exceeds unchanged arena")
    __oot_player_action_link = ORIGIN(OOT_PLAYER_ACTION);
    __oot_player_action_storage = ALIGN(__oot_collision_engine_storage_end + 136, 16);
    .oot_arena_before_player_action __oot_collision_engine_storage_end (NOLOAD) : {{ . = __oot_player_action_storage; }} > IMAGE
    .overlay.oot_player_action.text __oot_player_action_link : AT(__oot_player_action_storage) {{
        __oot_player_action_text_start = .; *(.overlay.oot_player_action.text); . = ALIGN(4); __oot_player_action_text_end = .;
    }} > OOT_PLAYER_ACTION
    .overlay.oot_player_action.rodata : AT(__oot_player_action_storage + SIZEOF(.overlay.oot_player_action.text)) {{
        *(.overlay.oot_player_action.rodata);
        *(.rodata.*6player5focus6update*);
        /* Ledge owner jump tables (module player::ledge and the dispatcher root). */
        *(.rodata.*6player5ledge*);
        *(.rodata.oot_player_action_ledge);
        /* The items dispatcher root's jump table (`oot_player_action_items_tick`) stays with its code. */
        *(.rodata.oot_player_action_items_tick);
        . = ALIGN(4); __oot_player_action_image_end = .;
    }} > OOT_PLAYER_ACTION
    __oot_player_action_storage_end = ABSOLUTE(__oot_player_action_storage) + SIZEOF(.overlay.oot_player_action.text) + SIZEOF(.overlay.oot_player_action.rodata);
    ASSERT(__oot_player_action_link >= 0x80200000 && __oot_player_action_image_end + 136 <= 0x80800000, "Player action mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_player_action.text) == __oot_player_action_storage, "Player action LMA changed")
    ASSERT(ADDR(.overlay.oot_player_action.rodata) == __oot_player_action_text_end, "Player action readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_player_action.rodata) == __oot_player_action_storage + SIZEOF(.overlay.oot_player_action.text), "Player action readonly LMA gap")
    ASSERT(__oot_player_action_text_end > __oot_player_action_text_start, "missing Player action code image")
    ASSERT(__oot_player_action_image_end + 136 - __oot_player_action_link <= 65536, "Player action signed-low window overflow")
    ASSERT(__oot_player_action_storage >= __oot_collision_engine_storage_end + 136, "Player action backing overlaps engine")
    ASSERT(__oot_player_action_storage_end + 136 <= __oot_arena_end, "Player action backing exceeds unchanged arena")
    __oot_hud_link = ORIGIN(OOT_HUD);
    __oot_hud_storage = ALIGN(__oot_player_action_storage_end + 136, 16);
    .oot_arena_before_hud __oot_player_action_storage_end (NOLOAD) : {{ . = __oot_hud_storage; }} > IMAGE
    .overlay.oot_hud.text __oot_hud_link : AT(__oot_hud_storage) {{
        __oot_hud_text_start = .; *(.overlay.oot_hud.text); . = ALIGN(4); __oot_hud_text_end = .;
    }} > OOT_HUD
    .overlay.oot_hud.rodata : AT(__oot_hud_storage + SIZEOF(.overlay.oot_hud.text)) {{
        *(.overlay.oot_hud.rodata);
        *(.rodata.*3hud18draw_action_button*);
        *(.rodata.*12draw_overlay*);
        . = ALIGN(4); __oot_hud_image_end = .;
    }} > OOT_HUD
    __oot_hud_storage_end = ABSOLUTE(__oot_hud_storage) + SIZEOF(.overlay.oot_hud.text) + SIZEOF(.overlay.oot_hud.rodata);
    ASSERT(__oot_hud_link >= 0x80200000 && __oot_hud_image_end + 136 <= 0x80800000, "HUD mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_hud.text) == __oot_hud_storage, "HUD LMA changed")
    ASSERT(ADDR(.overlay.oot_hud.rodata) == __oot_hud_text_end, "HUD readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_hud.rodata) == __oot_hud_storage + SIZEOF(.overlay.oot_hud.text), "HUD readonly LMA gap")
    ASSERT(__oot_hud_text_end > __oot_hud_text_start, "missing HUD code image")
    ASSERT(__oot_hud_image_end + 136 - __oot_hud_link <= 65536, "HUD signed-low window overflow")
    ASSERT(__oot_hud_storage >= __oot_player_action_storage_end + 136, "HUD backing overlaps Player action")
    ASSERT(__oot_hud_storage_end + 136 <= __oot_arena_end, "HUD backing exceeds unchanged arena")
    /* Dungeon module1/chunk125: the Deku Tree room actors (Bg_Ydan_Sp web first). */
    __oot_dungeon_link = ORIGIN(OOT_DUNGEON);
    __oot_dungeon_storage = ALIGN(__oot_hud_storage_end + 136, 16);
    .oot_arena_before_dungeon __oot_hud_storage_end (NOLOAD) : {{ . = __oot_dungeon_storage; }} > IMAGE
    .overlay.oot_dungeon.text __oot_dungeon_link : AT(__oot_dungeon_storage) {{
        __oot_dungeon_text_start = .; *(.overlay.oot_dungeon.text); . = ALIGN(4); __oot_dungeon_text_end = .;
    }} > OOT_DUNGEON
    .overlay.oot_dungeon.rodata : AT(__oot_dungeon_storage + SIZEOF(.overlay.oot_dungeon.text)) {{
        *(.overlay.oot_dungeon.rodata);
        *(.rodata.*9web_floor*);
        *(.rodata.*9web_world*);
        *(.rodata.*7dungeon*);
        *(.rodata.*8dekubaba*);
        *(.rodata.*14dekubaba_world*);
        . = ALIGN(4); __oot_dungeon_image_end = .;
    }} > OOT_DUNGEON
    __oot_dungeon_storage_end = ABSOLUTE(__oot_dungeon_storage) + SIZEOF(.overlay.oot_dungeon.text) + SIZEOF(.overlay.oot_dungeon.rodata);
    ASSERT(__oot_dungeon_link >= 0x80200000 && __oot_dungeon_image_end + 136 <= 0x80800000, "Dungeon mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_dungeon.text) == __oot_dungeon_storage, "Dungeon LMA changed")
    ASSERT(ADDR(.overlay.oot_dungeon.rodata) == __oot_dungeon_text_end, "Dungeon readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_dungeon.rodata) == __oot_dungeon_storage + SIZEOF(.overlay.oot_dungeon.text), "Dungeon readonly LMA gap")
    ASSERT(__oot_dungeon_text_end > __oot_dungeon_text_start, "missing Dungeon code image")
    ASSERT(__oot_dungeon_image_end + 136 - __oot_dungeon_link <= 65536, "Dungeon signed-low window overflow")
    ASSERT(__oot_dungeon_storage >= __oot_hud_storage_end + 136, "Dungeon backing overlaps HUD")
    ASSERT(__oot_dungeon_storage_end + 136 <= __oot_arena_end, "Dungeon backing exceeds unchanged arena")
    /* Skulltula module3/chunk127: En_St of the Deku Tree. */
    __oot_skulltula_link = ORIGIN(OOT_SKULLTULA);
    __oot_skulltula_storage = ALIGN(__oot_dungeon_storage_end + 136, 16);
    .oot_arena_before_skulltula __oot_dungeon_storage_end (NOLOAD) : {{ . = __oot_skulltula_storage; }} > IMAGE
    .overlay.oot_skulltula.text __oot_skulltula_link : AT(__oot_skulltula_storage) {{
        __oot_skulltula_text_start = .; *(.overlay.oot_skulltula.text); . = ALIGN(4); __oot_skulltula_text_end = .;
    }} > OOT_SKULLTULA
    .overlay.oot_skulltula.rodata : AT(__oot_skulltula_storage + SIZEOF(.overlay.oot_skulltula.text)) {{
        *(.overlay.oot_skulltula.rodata);
        *(.rodata.*9skulltula*);
        *(.rodata.*15skulltula_world*);
        . = ALIGN(4); __oot_skulltula_image_end = .;
    }} > OOT_SKULLTULA
    __oot_skulltula_storage_end = ABSOLUTE(__oot_skulltula_storage) + SIZEOF(.overlay.oot_skulltula.text) + SIZEOF(.overlay.oot_skulltula.rodata);
    ASSERT(__oot_skulltula_link >= 0x80200000 && __oot_skulltula_image_end + 136 <= 0x80800000, "Skulltula mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_skulltula.text) == __oot_skulltula_storage, "Skulltula LMA changed")
    ASSERT(ADDR(.overlay.oot_skulltula.rodata) == __oot_skulltula_text_end, "Skulltula readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_skulltula.rodata) == __oot_skulltula_storage + SIZEOF(.overlay.oot_skulltula.text), "Skulltula readonly LMA gap")
    ASSERT(__oot_skulltula_text_end > __oot_skulltula_text_start, "missing Skulltula code image")
    ASSERT(__oot_skulltula_image_end + 136 - __oot_skulltula_link <= 65536, "Skulltula signed-low window overflow")
    ASSERT(__oot_skulltula_storage >= __oot_dungeon_storage_end + 136, "Skulltula backing overlaps the Dungeon")
    ASSERT(__oot_skulltula_storage_end + 136 <= __oot_arena_end, "Skulltula backing exceeds unchanged arena")
    /* Skullwall module4/chunk128: En_Sw of the Deku Tree. */
    __oot_skullwall_link = ORIGIN(OOT_SKULLWALL);
    __oot_skullwall_storage = ALIGN(__oot_skulltula_storage_end + 136, 16);
    .oot_arena_before_skullwall __oot_skulltula_storage_end (NOLOAD) : {{ . = __oot_skullwall_storage; }} > IMAGE
    .overlay.oot_skullwall.text __oot_skullwall_link : AT(__oot_skullwall_storage) {{
        __oot_skullwall_text_start = .; *(.overlay.oot_skullwall.text); . = ALIGN(4); __oot_skullwall_text_end = .;
    }} > OOT_SKULLWALL
    .overlay.oot_skullwall.rodata : AT(__oot_skullwall_storage + SIZEOF(.overlay.oot_skullwall.text)) {{
        *(.overlay.oot_skullwall.rodata);
        *(.rodata.*9skullwall*);
        *(.rodata.*15skullwall_world*);
        . = ALIGN(4); __oot_skullwall_image_end = .;
    }} > OOT_SKULLWALL
    __oot_skullwall_storage_end = ABSOLUTE(__oot_skullwall_storage) + SIZEOF(.overlay.oot_skullwall.text) + SIZEOF(.overlay.oot_skullwall.rodata);
    ASSERT(__oot_skullwall_link >= 0x80200000 && __oot_skullwall_image_end + 136 <= 0x80800000, "Skullwall mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_skullwall.text) == __oot_skullwall_storage, "Skullwall LMA changed")
    ASSERT(ADDR(.overlay.oot_skullwall.rodata) == __oot_skullwall_text_end, "Skullwall readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_skullwall.rodata) == __oot_skullwall_storage + SIZEOF(.overlay.oot_skullwall.text), "Skullwall readonly LMA gap")
    ASSERT(__oot_skullwall_text_end > __oot_skullwall_text_start, "missing Skullwall code image")
    ASSERT(__oot_skullwall_image_end + 136 - __oot_skullwall_link <= 65536, "Skullwall signed-low window overflow")
    ASSERT(__oot_skullwall_storage >= __oot_skulltula_storage_end + 136, "Skullwall backing overlaps the Skulltula")
    ASSERT(__oot_skullwall_storage_end + 136 <= __oot_arena_end, "Skullwall backing exceeds unchanged arena")
    /* Door module15/chunk145: the Deku Tree Door_Shutters (tree_door). */
    __oot_door_link = ORIGIN(OOT_DOOR);
    __oot_door_storage = ALIGN(__oot_skullwall_storage_end + 136, 16);
    .oot_arena_before_door __oot_skullwall_storage_end (NOLOAD) : {{ . = __oot_door_storage; }} > IMAGE
    .overlay.oot_door.text __oot_door_link : AT(__oot_door_storage) {{
        __oot_door_text_start = .; *(.overlay.oot_door.text); . = ALIGN(4); __oot_door_text_end = .;
    }} > OOT_DOOR
    .overlay.oot_door.rodata : AT(__oot_door_storage + SIZEOF(.overlay.oot_door.text)) {{
        *(.overlay.oot_door.rodata);
        *(.rodata.*9tree_door*);
        *(.rodata.*8hintnuts*);
        *(.rodata.*14hintnuts_world*);
        /* The profiled build makes a jump table of its match; the code is Door code. */
        *(.rodata.*16gameplay_objects*6Models15bind_room_chest*);
        . = ALIGN(4); __oot_door_image_end = .;
    }} > OOT_DOOR
    __oot_door_storage_end = ABSOLUTE(__oot_door_storage) + SIZEOF(.overlay.oot_door.text) + SIZEOF(.overlay.oot_door.rodata);
    ASSERT(__oot_door_link >= 0x80200000 && __oot_door_image_end + 136 <= 0x80800000, "Door mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_door.text) == __oot_door_storage, "Door LMA changed")
    ASSERT(ADDR(.overlay.oot_door.rodata) == __oot_door_text_end, "Door readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_door.rodata) == __oot_door_storage + SIZEOF(.overlay.oot_door.text), "Door readonly LMA gap")
    ASSERT(__oot_door_text_end > __oot_door_text_start, "missing Door code image")
    ASSERT(__oot_door_image_end + 136 - __oot_door_link <= 65536, "Door signed-low window overflow")
    ASSERT(__oot_door_storage >= __oot_skullwall_storage_end + 136, "Door backing overlaps the Skullwall")
    ASSERT(__oot_door_storage_end + 136 <= __oot_arena_end, "Door backing exceeds unchanged arena")
    /* Puzzles module19/chunk233: the room puzzle actors (switches, platforms, blocks). Installed last in the Tree workspace. Its backing sits right behind the Door's, in the part of that 64K window the Door leaves free (as the Nightmare owner's behind the Mouth's): another window of backing would not fit the unchanged arena. */
    __oot_puzzles_link = ORIGIN(OOT_PUZZLES);
    __oot_puzzles_storage = ALIGN(__oot_door_storage_end + 136, 16);
    .oot_arena_before_puzzles __oot_door_storage_end (NOLOAD) : {{ . = __oot_puzzles_storage; }} > IMAGE
    .overlay.oot_puzzles.text __oot_puzzles_link : AT(__oot_puzzles_storage) {{
        __oot_puzzles_text_start = .; *(.overlay.oot_puzzles.text); . = ALIGN(4); __oot_puzzles_text_end = .;
    }} > OOT_PUZZLES
    .overlay.oot_puzzles.rodata : AT(__oot_puzzles_storage + SIZEOF(.overlay.oot_puzzles.text)) {{
        *(.overlay.oot_puzzles.rodata);
        *(.rodata.*12room_puzzles* .rodata.*11room_actors12tick_falling*);
        *(.rodata.*9dyna_pool* .rodata.oot_puzzles_run*);
        . = ALIGN(4); __oot_puzzles_image_end = .;
    }} > OOT_PUZZLES
    __oot_puzzles_storage_end = ABSOLUTE(__oot_puzzles_storage) + SIZEOF(.overlay.oot_puzzles.text) + SIZEOF(.overlay.oot_puzzles.rodata);
    ASSERT(__oot_puzzles_link >= 0x80200000 && __oot_puzzles_image_end + 136 <= 0x80800000, "Puzzles mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_puzzles.text) == __oot_puzzles_storage, "Puzzles LMA changed")
    ASSERT(ADDR(.overlay.oot_puzzles.rodata) == __oot_puzzles_text_end, "Puzzles readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_puzzles.rodata) == __oot_puzzles_storage + SIZEOF(.overlay.oot_puzzles.text), "Puzzles readonly LMA gap")
    ASSERT(__oot_puzzles_text_end > __oot_puzzles_text_start, "missing Puzzles code image")
    ASSERT(__oot_puzzles_image_end + 136 - __oot_puzzles_link <= 65536, "Puzzles signed-low window overflow")
    ASSERT(__oot_puzzles_storage >= __oot_door_storage_end + 136, "Puzzles backing overlaps the Door")
    ASSERT(__oot_puzzles_storage_end + 136 <= __oot_arena_end, "Puzzles backing exceeds unchanged arena")
    /* Arrow module20/chunk146: Navi's hover arrow (attention_arrow), installed after the Camera owner. Its backing sits behind the Puzzles'. */
    __oot_arrow_link = ORIGIN(OOT_ARROW);
    __oot_arrow_storage = ALIGN(__oot_puzzles_storage_end + 136, 16);
    .oot_arena_before_arrow __oot_puzzles_storage_end (NOLOAD) : {{ . = __oot_arrow_storage; }} > IMAGE
    .overlay.oot_arrow.text __oot_arrow_link : AT(__oot_arrow_storage) {{
        __oot_arrow_text_start = .; *(.overlay.oot_arrow.text); . = ALIGN(4); __oot_arrow_text_end = .;
    }} > OOT_ARROW
    .overlay.oot_arrow.rodata : AT(__oot_arrow_storage + SIZEOF(.overlay.oot_arrow.text)) {{
        *(.overlay.oot_arrow.rodata);
        . = ALIGN(4); __oot_arrow_image_end = .;
    }} > OOT_ARROW
    __oot_arrow_storage_end = ABSOLUTE(__oot_arrow_storage) + SIZEOF(.overlay.oot_arrow.text) + SIZEOF(.overlay.oot_arrow.rodata);
    ASSERT(__oot_arrow_link >= 0x80200000 && __oot_arrow_image_end + 136 <= 0x80800000, "Arrow mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_arrow.text) == __oot_arrow_storage, "Arrow LMA changed")
    ASSERT(ADDR(.overlay.oot_arrow.rodata) == __oot_arrow_text_end, "Arrow readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_arrow.rodata) == __oot_arrow_storage + SIZEOF(.overlay.oot_arrow.text), "Arrow readonly LMA gap")
    ASSERT(__oot_arrow_text_end > __oot_arrow_text_start, "missing Arrow code image")
    ASSERT(__oot_arrow_image_end + 136 - __oot_arrow_link <= 65536, "Arrow signed-low window overflow")
    ASSERT(__oot_arrow_storage >= __oot_puzzles_storage_end + 136, "Arrow backing overlaps the Puzzles")
    ASSERT(__oot_arrow_storage_end + 136 <= __oot_arena_end, "Arrow backing exceeds unchanged arena")
    /* Pause module22/chunk147: the pause menu (pause, pause_ui, the brightness row, the equipment portrait), installed after the HUD owner and kept all play. Its backing sits behind the Arrow's. */
    __oot_pause_link = ORIGIN(OOT_PAUSE);
    __oot_pause_storage = ALIGN(__oot_arrow_storage_end + 136, 16);
    .oot_arena_before_pause __oot_arrow_storage_end (NOLOAD) : {{ . = __oot_pause_storage; }} > IMAGE
    .overlay.oot_pause.text __oot_pause_link : AT(__oot_pause_storage) {{
        __oot_pause_text_start = .; *(.overlay.oot_pause.text); . = ALIGN(4); __oot_pause_text_end = .;
    }} > OOT_PAUSE
    .overlay.oot_pause.rodata : AT(__oot_pause_storage + SIZEOF(.overlay.oot_pause.text)) {{
        *(.overlay.oot_pause.rodata);
        /* The pause's own jump tables stay with its image (pause_ui::quad stays resident: the ordinary sword HUD uses it). */
        *(.rodata.*5pause*13EquipmentSlot5equip*);
        *(.rodata.*5pause*5Pause6update*);
        *(.rodata.*19draw_pause_portrait*);
        *(.rodata.*8pause_ui*2Ui4draw*);
        *(.rodata.*8pause_ui8draw_box*);
        *(.rodata.*8pause_ui*2Ui9draw_page*);
        *(.rodata.*8pause_ui*2Ui10draw_quest*);
        *(.rodata.*8pause_ui*2Ui8draw_map*);
        *(.rodata.*7BoxView7project*);
        *(.rodata.*8pause_ui3put*);
        /* The pause roots (scene_actors/pause.rs): oot_pause_draw's test of the phase (Pause::pitch) is a jump table. */
        *(.rodata.oot_pause_*);
        . = ALIGN(4); __oot_pause_image_end = .;
    }} > OOT_PAUSE
    __oot_pause_storage_end = ABSOLUTE(__oot_pause_storage) + SIZEOF(.overlay.oot_pause.text) + SIZEOF(.overlay.oot_pause.rodata);
    ASSERT(__oot_pause_link >= 0x80200000 && __oot_pause_image_end + 136 <= 0x80800000, "Pause mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_pause.text) == __oot_pause_storage, "Pause LMA changed")
    ASSERT(ADDR(.overlay.oot_pause.rodata) == __oot_pause_text_end, "Pause readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_pause.rodata) == __oot_pause_storage + SIZEOF(.overlay.oot_pause.text), "Pause readonly LMA gap")
    ASSERT(__oot_pause_text_end > __oot_pause_text_start, "missing Pause code image")
    ASSERT(__oot_pause_image_end + 136 - __oot_pause_link <= 65536, "Pause signed-low window overflow")
    ASSERT(__oot_pause_storage >= __oot_arrow_storage_end + 136, "Pause backing overlaps the Arrow")
    ASSERT(__oot_pause_storage_end + 136 <= __oot_arena_end, "Pause backing exceeds unchanged arena")
    /* Lift module21/chunk135: lifting and throwing in Kokiri Forest (lift.rs), installed after the Arrow owner there. Its backing sits behind the Pause's. */
    __oot_lift_link = ORIGIN(OOT_LIFT);
    __oot_lift_storage = ALIGN(__oot_pause_storage_end + 136, 16);
    .oot_arena_before_lift __oot_pause_storage_end (NOLOAD) : {{ . = __oot_lift_storage; }} > IMAGE
    .overlay.oot_lift.text __oot_lift_link : AT(__oot_lift_storage) {{
        __oot_lift_text_start = .; *(.overlay.oot_lift.text); . = ALIGN(4); __oot_lift_text_end = .;
    }} > OOT_LIFT
    .overlay.oot_lift.rodata : AT(__oot_lift_storage + SIZEOF(.overlay.oot_lift.text)) {{
        *(.overlay.oot_lift.rodata);
        /* The lift's own jump tables stay with its image. */
        *(.rodata.*4lift4tick* .rodata.*4lift4draw* .rodata.*4lift10carry_pose* .rodata.*4lift6sample* .rodata.*6actors4lift*);
        . = ALIGN(4); __oot_lift_image_end = .;
    }} > OOT_LIFT
    __oot_lift_storage_end = ABSOLUTE(__oot_lift_storage) + SIZEOF(.overlay.oot_lift.text) + SIZEOF(.overlay.oot_lift.rodata);
    ASSERT(__oot_lift_link >= 0x80200000 && __oot_lift_image_end + 136 <= 0x80800000, "Lift mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_lift.text) == __oot_lift_storage, "Lift LMA changed")
    ASSERT(ADDR(.overlay.oot_lift.rodata) == __oot_lift_text_end, "Lift readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_lift.rodata) == __oot_lift_storage + SIZEOF(.overlay.oot_lift.text), "Lift readonly LMA gap")
    ASSERT(__oot_lift_text_end > __oot_lift_text_start, "missing Lift code image")
    ASSERT(__oot_lift_image_end + 136 - __oot_lift_link <= 65536, "Lift signed-low window overflow")
    ASSERT(__oot_lift_storage >= __oot_pause_storage_end + 136, "Lift backing overlaps the Pause")
    ASSERT(__oot_lift_storage_end + 136 <= __oot_arena_end, "Lift backing exceeds unchanged arena")
    /* Villager module23/chunk134: the Kokiri villagers' fade, look, blink and pose (villager.rs), read with the Lift owner and installed after it. Its backing sits behind the Lift's. */
    __oot_villager_link = ORIGIN(OOT_VILLAGER);
    __oot_villager_storage = ALIGN(__oot_lift_storage_end + 136, 16);
    .oot_arena_before_villager __oot_lift_storage_end (NOLOAD) : {{ . = __oot_villager_storage; }} > IMAGE
    .overlay.oot_villager.text __oot_villager_link : AT(__oot_villager_storage) {{
        __oot_villager_text_start = .; *(.overlay.oot_villager.text); . = ALIGN(4); __oot_villager_text_end = .;
    }} > OOT_VILLAGER
    .overlay.oot_villager.rodata : AT(__oot_villager_storage + SIZEOF(.overlay.oot_villager.text)) {{
        *(.overlay.oot_villager.rodata);
        /* The villagers' own jump tables and limits stay with their image. */
        *(.rodata.*8villager* .rodata.*9npc_track* .rodata.oot_villager_*);
        /* The farewell player and the ending's next part (crate-root and ending functions linked into this image) keep their jump tables here. */
        *(.rodata.*7oot_psx15farewell_update);
        *(.rodata.*6ending*6Ending4next);
        /* The Kokiri ending's listener moved here with its code (3253f9b4); its jump tables follow it. */
        *(.rodata.*18ending_listen_play*);
        . = ALIGN(4); __oot_villager_image_end = .;
    }} > OOT_VILLAGER
    __oot_villager_storage_end = ABSOLUTE(__oot_villager_storage) + SIZEOF(.overlay.oot_villager.text) + SIZEOF(.overlay.oot_villager.rodata);
    ASSERT(__oot_villager_link >= 0x80200000 && __oot_villager_image_end + 136 <= 0x80800000, "Villager mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_villager.text) == __oot_villager_storage, "Villager LMA changed")
    ASSERT(ADDR(.overlay.oot_villager.rodata) == __oot_villager_text_end, "Villager readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_villager.rodata) == __oot_villager_storage + SIZEOF(.overlay.oot_villager.text), "Villager readonly LMA gap")
    ASSERT(__oot_villager_text_end > __oot_villager_text_start, "missing Villager code image")
    ASSERT(__oot_villager_image_end + 136 - __oot_villager_link <= 65536, "Villager signed-low window overflow")
    ASSERT(__oot_villager_storage >= __oot_lift_storage_end + 136, "Villager backing overlaps the Lift")
    ASSERT(__oot_villager_storage_end + 136 <= __oot_arena_end, "Villager backing exceeds unchanged arena")
    /* World module24/chunk136: Kokiri Forest's hidden rupees, Navi's text spots, cuttable signs and rolling boulder (actors/world.rs, wonder.rs, kanban.rs, goroiwa.rs), read with the Lift and Villager owners and installed after them in rooms 0 and 2. Its backing sits behind the villager's. */
    __oot_world_link = ORIGIN(OOT_WORLD);
    __oot_world_storage = ALIGN(__oot_villager_storage_end + 136, 16);
    .oot_arena_before_world __oot_villager_storage_end (NOLOAD) : {{ . = __oot_world_storage; }} > IMAGE
    .overlay.oot_world.text __oot_world_link : AT(__oot_world_storage) {{
        __oot_world_text_start = .; *(.overlay.oot_world.text); . = ALIGN(4); __oot_world_text_end = .;
    }} > OOT_WORLD
    .overlay.oot_world.rodata : AT(__oot_world_storage + SIZEOF(.overlay.oot_world.text)) {{
        *(.overlay.oot_world.rodata);
        /* Its own jump tables and constants stay with its image. */
        *(.rodata.*6wonder* .rodata.*6kanban* .rodata.*7goroiwa* .rodata.*5world*);
        . = ALIGN(4); __oot_world_image_end = .;
    }} > OOT_WORLD
    __oot_world_storage_end = ABSOLUTE(__oot_world_storage) + SIZEOF(.overlay.oot_world.text) + SIZEOF(.overlay.oot_world.rodata);
    ASSERT(__oot_world_link >= 0x80200000 && __oot_world_image_end + 136 <= 0x80800000, "World mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_world.text) == __oot_world_storage, "World LMA changed")
    ASSERT(ADDR(.overlay.oot_world.rodata) == __oot_world_text_end, "World readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_world.rodata) == __oot_world_storage + SIZEOF(.overlay.oot_world.text), "World readonly LMA gap")
    ASSERT(__oot_world_text_end > __oot_world_text_start, "missing World code image")
    ASSERT(__oot_world_image_end + 136 - __oot_world_link <= 65536, "World signed-low window overflow")
    ASSERT(__oot_world_storage >= __oot_villager_storage_end + 136, "World backing overlaps the villager")
    ASSERT(__oot_world_storage_end + 136 <= __oot_arena_end, "World backing exceeds unchanged arena")
    /* Room module26/chunk150: a Deku Tree room's moving actors (room_actors.rs), installed with a room that places them, last in the Tree workspace. Its backing sits behind the World's. */
    __oot_room_link = ORIGIN(OOT_ROOM);
    __oot_room_storage = ALIGN(__oot_world_storage_end + 136, 16);
    .oot_arena_before_room __oot_world_storage_end (NOLOAD) : {{ . = __oot_room_storage; }} > IMAGE
    .overlay.oot_room.text __oot_room_link : AT(__oot_room_storage) {{
        __oot_room_text_start = .; *(.overlay.oot_room.text); . = ALIGN(4); __oot_room_text_end = .;
    }} > OOT_ROOM
    .overlay.oot_room.rodata : AT(__oot_room_storage + SIZEOF(.overlay.oot_room.text)) {{
        *(.overlay.oot_room.rodata);
        /* The room actors' own jump tables stay with their image. */
        *(.rodata.*11room_actors* .rodata.oot_room_run);
        . = ALIGN(4); __oot_room_image_end = .;
    }} > OOT_ROOM
    __oot_room_storage_end = ABSOLUTE(__oot_room_storage) + SIZEOF(.overlay.oot_room.text) + SIZEOF(.overlay.oot_room.rodata);
    ASSERT(__oot_room_link >= 0x80200000 && __oot_room_image_end + 136 <= 0x80800000, "Room mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_room.text) == __oot_room_storage, "Room LMA changed")
    ASSERT(ADDR(.overlay.oot_room.rodata) == __oot_room_text_end, "Room readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_room.rodata) == __oot_room_storage + SIZEOF(.overlay.oot_room.text), "Room readonly LMA gap")
    ASSERT(__oot_room_text_end > __oot_room_text_start, "missing Room code image")
    ASSERT(__oot_room_image_end + 136 - __oot_room_link <= 65536, "Room signed-low window overflow")
    ASSERT(__oot_room_storage >= __oot_world_storage_end + 136, "Room backing overlaps the World")
    ASSERT(__oot_room_storage_end + 136 <= __oot_arena_end, "Room backing exceeds unchanged arena")
    /* Dive module27/chunk151: Link's dive (player_dive.rs), installed in the rooms whose bundle has the dive clips. Its backing sits behind the Room's. */
    __oot_dive_link = ORIGIN(OOT_DIVE);
    __oot_dive_storage = ALIGN(__oot_room_storage_end + 136, 16);
    .oot_arena_before_dive __oot_room_storage_end (NOLOAD) : {{ . = __oot_dive_storage; }} > IMAGE
    .overlay.oot_dive.text __oot_dive_link : AT(__oot_dive_storage) {{
        __oot_dive_text_start = .; *(.overlay.oot_dive.text); . = ALIGN(4); __oot_dive_text_end = .;
    }} > OOT_DIVE
    .overlay.oot_dive.rodata : AT(__oot_dive_storage + SIZEOF(.overlay.oot_dive.text)) {{
        *(.overlay.oot_dive.rodata);
        /* The dive's own jump tables stay with its image. */
        *(.rodata.*6player4dive* .rodata.oot_dive_run .rodata.*10gohma_warp3run);
        . = ALIGN(4); __oot_dive_image_end = .;
    }} > OOT_DIVE
    __oot_dive_storage_end = ABSOLUTE(__oot_dive_storage) + SIZEOF(.overlay.oot_dive.text) + SIZEOF(.overlay.oot_dive.rodata);
    ASSERT(__oot_dive_link >= 0x80200000 && __oot_dive_image_end + 136 <= 0x80800000, "Dive mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_dive.text) == __oot_dive_storage, "Dive LMA changed")
    ASSERT(ADDR(.overlay.oot_dive.rodata) == __oot_dive_text_end, "Dive readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_dive.rodata) == __oot_dive_storage + SIZEOF(.overlay.oot_dive.text), "Dive readonly LMA gap")
    ASSERT(__oot_dive_text_end > __oot_dive_text_start, "missing Dive code image")
    ASSERT(__oot_dive_image_end + 136 - __oot_dive_link <= 65536, "Dive signed-low window overflow")
    ASSERT(__oot_dive_storage >= __oot_room_storage_end + 136, "Dive backing overlaps the Room")
    ASSERT(__oot_dive_storage_end + 136 <= __oot_arena_end, "Dive backing exceeds unchanged arena")
    /* Sword module25/chunk140: the sword's frame: the swing and its recovery, the combos, the charge and the spins, the jump slash and its motion (sword.rs), and the Camera image's overflow (Saria's greeting, the Deku Tree's ending, the attention reticle), read with the Camera owner and installed right after it. Its backing sits behind the Dive's. */
    __oot_sword_link = ORIGIN(OOT_SWORD);
    __oot_sword_storage = ALIGN(__oot_dive_storage_end + 136, 16);
    .oot_arena_before_sword __oot_dive_storage_end (NOLOAD) : {{ . = __oot_sword_storage; }} > IMAGE
    .overlay.oot_sword.text __oot_sword_link : AT(__oot_sword_storage) {{
        __oot_sword_text_start = .; *(.overlay.oot_sword.text); . = ALIGN(4); __oot_sword_text_end = .;
    }} > OOT_SWORD
    .overlay.oot_sword.rodata : AT(__oot_sword_storage + SIZEOF(.overlay.oot_sword.text)) {{
        *(.overlay.oot_sword.rodata);
        /* Its own jump tables and constants stay with its image. */
        *(.rodata.*5sword*5Sword* .rodata.*12scene_actors5sword*);
        . = ALIGN(4); __oot_sword_image_end = .;
    }} > OOT_SWORD
    __oot_sword_storage_end = ABSOLUTE(__oot_sword_storage) + SIZEOF(.overlay.oot_sword.text) + SIZEOF(.overlay.oot_sword.rodata);
    ASSERT(__oot_sword_link >= 0x80200000 && __oot_sword_image_end + 136 <= 0x80800000, "Sword mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_sword.text) == __oot_sword_storage, "Sword LMA changed")
    ASSERT(ADDR(.overlay.oot_sword.rodata) == __oot_sword_text_end, "Sword readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_sword.rodata) == __oot_sword_storage + SIZEOF(.overlay.oot_sword.text), "Sword readonly LMA gap")
    ASSERT(__oot_sword_text_end > __oot_sword_text_start, "missing Sword code image")
    ASSERT(__oot_sword_image_end + 136 - __oot_sword_link <= 65536, "Sword signed-low window overflow")
    ASSERT(__oot_sword_storage >= __oot_dive_storage_end + 136, "Sword backing overlaps the Dive")
    ASSERT(__oot_sword_storage_end + 136 <= __oot_arena_end, "Sword backing exceeds unchanged arena")
    /* Prologue module28/chunk114: the new game's prologue beats (the sleep narration, the flight over Kokiri Forest, Navi waking Link; scene_actors/prologue.rs), installed for one beat beside the HUD, Pause and Forest owners. Its backing sits behind the Sword's. */
    __oot_prologue_link = ORIGIN(OOT_PROLOGUE);
    __oot_prologue_storage = ALIGN(__oot_sword_storage_end + 136, 16);
    .oot_arena_before_prologue __oot_sword_storage_end (NOLOAD) : {{ . = __oot_prologue_storage; }} > IMAGE
    .overlay.oot_prologue.text __oot_prologue_link : AT(__oot_prologue_storage) {{
        __oot_prologue_text_start = .; *(.overlay.oot_prologue.text); . = ALIGN(4); __oot_prologue_text_end = .;
    }} > OOT_PROLOGUE
    .overlay.oot_prologue.rodata : AT(__oot_prologue_storage + SIZEOF(.overlay.oot_prologue.text)) {{
        *(.overlay.oot_prologue.rodata);
        /* The beats' own jump tables stay with their image. */
        *(.rodata.*24play_kokiri_navi_opening* .rodata.*29play_links_house_wakeup_intro* .rodata.*28play_links_house_sleep_intro*);
        *(.rodata.*16draw_flight_kids* .rodata.*15draw_dust_motes* .rodata.*19draw_house_bed_view* .rodata.*19draw_house_overhead* .rodata.*7cs_text* .rodata.*6actors25ko_anim_for_type_prologue*);
        . = ALIGN(4); __oot_prologue_image_end = .;
    }} > OOT_PROLOGUE
    __oot_prologue_storage_end = ABSOLUTE(__oot_prologue_storage) + SIZEOF(.overlay.oot_prologue.text) + SIZEOF(.overlay.oot_prologue.rodata);
    ASSERT(__oot_prologue_link >= 0x80200000 && __oot_prologue_image_end + 136 <= 0x80800000, "Prologue mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_prologue.text) == __oot_prologue_storage, "Prologue LMA changed")
    ASSERT(ADDR(.overlay.oot_prologue.rodata) == __oot_prologue_text_end, "Prologue readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_prologue.rodata) == __oot_prologue_storage + SIZEOF(.overlay.oot_prologue.text), "Prologue readonly LMA gap")
    ASSERT(__oot_prologue_text_end > __oot_prologue_text_start, "missing Prologue code image")
    ASSERT(__oot_prologue_image_end + 136 - __oot_prologue_link <= 65536, "Prologue signed-low window overflow")
    ASSERT(__oot_prologue_storage >= __oot_sword_storage_end + 136, "Prologue backing overlaps the Sword")
    ASSERT(__oot_prologue_storage_end + 136 <= __oot_arena_end, "Prologue backing exceeds unchanged arena")
    /* Eggs module29/chunk119: the Gohma eggs Deku Tree room 7 places (goma.rs compiled as goma_eggs; scene_actors/eggs.rs). Its backing sits behind the Prologue's. */
    __oot_eggs_link = ORIGIN(OOT_EGGS);
    __oot_eggs_storage = ALIGN(__oot_prologue_storage_end + 136, 16);
    .oot_arena_before_eggs __oot_prologue_storage_end (NOLOAD) : {{ . = __oot_eggs_storage; }} > IMAGE
    .overlay.oot_eggs.text __oot_eggs_link : AT(__oot_eggs_storage) {{
        __oot_eggs_text_start = .; *(.overlay.oot_eggs.text); . = ALIGN(4); __oot_eggs_text_end = .;
    }} > OOT_EGGS
    .overlay.oot_eggs.rodata : AT(__oot_eggs_storage + SIZEOF(.overlay.oot_eggs.text)) {{
        *(.overlay.oot_eggs.rodata);
        *(.rodata.*9goma_eggs* .rodata.*4eggs*);
        . = ALIGN(4); __oot_eggs_image_end = .;
    }} > OOT_EGGS
    __oot_eggs_storage_end = ABSOLUTE(__oot_eggs_storage) + SIZEOF(.overlay.oot_eggs.text) + SIZEOF(.overlay.oot_eggs.rodata);
    ASSERT(__oot_eggs_link >= 0x80200000 && __oot_eggs_image_end + 136 <= 0x80800000, "Eggs mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_eggs.text) == __oot_eggs_storage, "Eggs LMA changed")
    ASSERT(ADDR(.overlay.oot_eggs.rodata) == __oot_eggs_text_end, "Eggs readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_eggs.rodata) == __oot_eggs_storage + SIZEOF(.overlay.oot_eggs.text), "Eggs readonly LMA gap")
    ASSERT(__oot_eggs_text_end > __oot_eggs_text_start, "missing Eggs code image")
    ASSERT(__oot_eggs_image_end + 136 - __oot_eggs_link <= 65536, "Eggs signed-low window overflow")
    ASSERT(__oot_eggs_storage >= __oot_prologue_storage_end + 136, "Eggs backing overlaps the Prologue")
    ASSERT(__oot_eggs_storage_end + 136 <= __oot_arena_end, "Eggs backing exceeds unchanged arena")
    /* Story module30/chunk116: the creation story's own actors (story.rs), installed in the cutscene map, Gerudo Valley and Death Mountain Trail. Its backing sits behind the Eggs'. */
    __oot_story_link = ORIGIN(OOT_STORY);
    __oot_story_storage = ALIGN(__oot_eggs_storage_end + 136, 16);
    .oot_arena_before_story __oot_eggs_storage_end (NOLOAD) : {{ . = __oot_story_storage; }} > IMAGE
    .overlay.oot_story.text __oot_story_link : AT(__oot_story_storage) {{
        __oot_story_text_start = .; *(.overlay.oot_story.text); . = ALIGN(4); __oot_story_text_end = .;
    }} > OOT_STORY
    .overlay.oot_story.rodata : AT(__oot_story_storage + SIZEOF(.overlay.oot_story.text)) {{
        *(.overlay.oot_story.rodata);
        *(.rodata.*5story*);
        /* The part's skybox (`main::ending_sky_play`, the `STORY_SKY` root): its jump tables stay with its code. */
        *(.rodata.*15ending_sky_play*);
        . = ALIGN(4); __oot_story_image_end = .;
    }} > OOT_STORY
    __oot_story_storage_end = ABSOLUTE(__oot_story_storage) + SIZEOF(.overlay.oot_story.text) + SIZEOF(.overlay.oot_story.rodata);
    ASSERT(__oot_story_link >= 0x80200000 && __oot_story_image_end + 136 <= 0x80800000, "Story mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_story.text) == __oot_story_storage, "Story LMA changed")
    ASSERT(ADDR(.overlay.oot_story.rodata) == __oot_story_text_end, "Story readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_story.rodata) == __oot_story_storage + SIZEOF(.overlay.oot_story.text), "Story readonly LMA gap")
    ASSERT(__oot_story_text_end > __oot_story_text_start, "missing Story code image")
    ASSERT(__oot_story_image_end + 136 - __oot_story_link <= 65536, "Story signed-low window overflow")
    ASSERT(__oot_story_storage >= __oot_eggs_storage_end + 136, "Story backing overlaps the Eggs")
    ASSERT(__oot_story_storage_end + 136 <= __oot_arena_end, "Story backing exceeds unchanged arena")
    /* Ocarina module31/chunk160: free play on the Fairy Ocarina (scene_actors/ocarina.rs) and its data, Link's ocarina clips and his hand holding it; installed in the retired Pause slot while Link plays. Its backing sits behind the Story's. */
    __oot_ocarina_link = ORIGIN(OOT_OCARINA);
    __oot_ocarina_storage = ALIGN(__oot_story_storage_end + 136, 16);
    .oot_arena_before_ocarina __oot_story_storage_end (NOLOAD) : {{ . = __oot_ocarina_storage; }} > IMAGE
    .overlay.oot_ocarina.text __oot_ocarina_link : AT(__oot_ocarina_storage) {{
        __oot_ocarina_text_start = .; *(.overlay.oot_ocarina.text); . = ALIGN(4); __oot_ocarina_text_end = .;
    }} > OOT_OCARINA
    .overlay.oot_ocarina.rodata : AT(__oot_ocarina_storage + SIZEOF(.overlay.oot_ocarina.text)) {{
        *(.overlay.oot_ocarina.rodata);
        /* The resident step may generate a switch table needed before the image loads. Only the explicitly tagged clips, voice, labels and hand belong here. */
        . = ALIGN(4); __oot_ocarina_image_end = .;
    }} > OOT_OCARINA
    __oot_ocarina_storage_end = ABSOLUTE(__oot_ocarina_storage) + SIZEOF(.overlay.oot_ocarina.text) + SIZEOF(.overlay.oot_ocarina.rodata);
    ASSERT(__oot_ocarina_link >= 0x80200000 && __oot_ocarina_image_end + 136 <= 0x80800000, "Ocarina mirror outside SDK contract")
    ASSERT(LOADADDR(.overlay.oot_ocarina.text) == __oot_ocarina_storage, "Ocarina LMA changed")
    ASSERT(ADDR(.overlay.oot_ocarina.rodata) == __oot_ocarina_text_end, "Ocarina readonly VMA gap")
    ASSERT(LOADADDR(.overlay.oot_ocarina.rodata) == __oot_ocarina_storage + SIZEOF(.overlay.oot_ocarina.text), "Ocarina readonly LMA gap")
    ASSERT(__oot_ocarina_text_end > __oot_ocarina_text_start, "missing Ocarina code image")
    ASSERT(__oot_ocarina_image_end + 136 - __oot_ocarina_link <= 65536, "Ocarina signed-low window overflow")
    ASSERT(__oot_ocarina_storage >= __oot_story_storage_end + 136, "Ocarina backing overlaps the Story")
    ASSERT(__oot_ocarina_storage_end + 136 <= __oot_arena_end, "Ocarina backing exceeds unchanged arena")
    .oot_arena_tail __oot_ocarina_storage_end (NOLOAD) : {{ . = __oot_arena_end; }} > IMAGE
    ASSERT(__oot_player_link >= 0x80200000 && __oot_player_image_end + 136 <= 0x80800000, "player VMA outside SDK mirror contract")
    ASSERT(LOADADDR(.overlay.oot_player.text) == __oot_player_storage, "player LMA changed")
    ASSERT(ADDR(.overlay.oot_player.rodata) == __oot_player_text_end, "player read-only VMA gap changed")
    ASSERT(LOADADDR(.overlay.oot_player.rodata) == __oot_player_storage + SIZEOF(.overlay.oot_player.text), "player read-only LMA gap changed")
    ASSERT(__oot_player_text_end > __oot_player_text_start, "missing player code image")
    ASSERT(__oot_player_image_end + 136 - __oot_player_link <= 0x10000, "player image crosses SDK signed-low window")
    ASSERT(__oot_player_storage >= __oot_mode_storage_end + 136, "player image overlaps stored mode")
    ASSERT(__oot_player_storage_end + 136 <= __oot_arena_end, "player image exceeds unchanged arena")
    ASSERT(__oot_mode_link >= 0x80200000 && __oot_mode_image_end + 136 <= 0x80800000, "mode VMA outside SDK mirror contract")
    ASSERT(LOADADDR(.overlay.oot_mode.text) == __oot_mode_storage, "mode LMA changed")
    ASSERT(ADDR(.overlay.oot_mode.rodata) == __oot_mode_text_end, "mode read-only VMA gap changed")
    ASSERT(LOADADDR(.overlay.oot_mode.rodata) == __oot_mode_storage + SIZEOF(.overlay.oot_mode.text), "mode read-only LMA changed")
    ASSERT(__oot_mode_text_end > __oot_mode_text_start, "missing mode code image")
    ASSERT(__oot_mode_image_end + 136 - __oot_mode_link <= 0x10000, "mode image crosses SDK signed-low window")
    ASSERT(__oot_mode_storage >= __oot_shop_storage_end + 136, "mode image overlaps scene storage")
    ASSERT(__oot_mode_storage_end + 136 <= __oot_arena_end, "mode image exceeds unchanged arena")

    /* Explicit separate executable ranges; neither read-only table is code.
       Central guard publication uses these text sections, not one broad span. */
    ASSERT(__oot_forest_link >= 0x80200000 && __oot_forest_image_end + 136 <= 0x80800000, "forest VMA outside SDK mirror contract")
    ASSERT(__oot_shop_link >= 0x80200000 && __oot_shop_image_end + 136 <= 0x80800000, "shop VMA outside SDK mirror contract")
    ASSERT(LOADADDR(.overlay.oot_forest.text) == __oot_forest_storage, "forest LMA changed")
    ASSERT(LOADADDR(.overlay.oot_shop.text) == __oot_shop_storage, "shop LMA changed")
    ASSERT(ADDR(.overlay.oot_forest.rodata) == __oot_forest_text_end, "forest read-only VMA gap changed")
    ASSERT(ADDR(.overlay.oot_shop.rodata) == __oot_shop_text_end, "shop read-only VMA gap changed")
    ASSERT(LOADADDR(.overlay.oot_forest.rodata) == __oot_forest_storage + SIZEOF(.overlay.oot_forest.text), "forest read-only LMA changed")
    ASSERT(LOADADDR(.overlay.oot_shop.rodata) == __oot_shop_storage + SIZEOF(.overlay.oot_shop.text), "shop read-only LMA changed")
    ASSERT(__oot_forest_text_end > __oot_forest_text_start, "missing forest code image")
    ASSERT(__oot_shop_text_end > __oot_shop_text_start, "missing shop code image")
    ASSERT(__oot_forest_image_end + 136 - __oot_forest_link <= 0x10000, "forest image crosses SDK signed-low window")
    ASSERT(__oot_shop_image_end + 136 - __oot_shop_link <= 0x10000, "shop image crosses SDK signed-low window")
    ASSERT(__oot_forest_storage >= __oot_arena_start + 90112, "cold image overlaps live title prefix")
    ASSERT(__oot_shop_storage >= __oot_forest_storage_end + 136, "scene images overlap")
    ASSERT(__oot_shop_storage_end + 136 <= __oot_arena_end, "scene images exceed unchanged arena")

    ASSERT(__oot_dispatch_start == __resident_text_end, "boot dispatch must follow resident text")
    ASSERT(__oot_boot_start == __oot_dispatch_end, "boot code must follow dispatch without a data gap")
    ASSERT(__oot_boot_text_end == __text_end, "resident/title executable span changed")
    ASSERT(__oot_boot_storage_end - __oot_boot_start <= 90112, "title bank outgrows its protected arena prefix")
    ASSERT(__oot_arena_end - __oot_arena_start == {arena_bytes}, "arena capacity changed")
    ASSERT(__oot_boot_storage_end <= __oot_arena_start + 90112, "title DMA floor does not protect all bank storage")
    ASSERT(__oot_arena_end <= STACK_INIT - STACK_RESERVE, "arena reaches reserved stack")

    "#
    );
    // Feature `devram`: the runtime arena (loader.rs, `__oot_dev_arena_start`) above the retail 2 MB at a fixed address. Owner
    // images install anywhere, so the workspace size does not depend on where the arena ends. It stays below the cold images'
    // link addresses (0x80408000 up), which nothing reads at run time but which are kept clear all the same.
    let bank = match dev {
        None => bank,
        Some(DevArena { ship_bytes: _, dev_bytes, start }) => bank + &format!(r#"
    __oot_dev_arena_start = ABSOLUTE({start:#X});
    __oot_dev_arena_end = __oot_dev_arena_start + {dev_bytes};
    ASSERT(__oot_dev_arena_end <= 0x80408000, "development arena reaches the cold images' link addresses")
"#),
    };
    replace_once(
        &mut script,
        "/* Initialised data + read-only data.",
        &(bank + "/* Initialised data + read-only data."),
    );
    // The relaxed twin links without psoxide-boot.ld (build.rs): its boot-only code goes with the resident text.
    if relax {
        replace_once(&mut script, "*(.text.memcpy .text.memmove .text.memset .text.memcmp .text.fmaximum_numf .text.fminimum_numf);", "*(.text.memcpy .text.memmove .text.memset .text.memcmp .text.fmaximum_numf .text.fminimum_numf);\n        *(.text.boot_only.* .text.boot_inner.*);");
    }
    let checks = if relax { r#"
    .unexpected_text : { *(.text.*); } > IMAGE
    ASSERT(SIZEOF(.unexpected_text) == 0, "unclassified executable input section")
"# } else { r#"
    .unexpected_text : { *(.text.*); } > IMAGE
    ASSERT(SIZEOF(.unexpected_text) == 0, "unclassified executable input section")
    .unexpected_overlay : { *(.overlay.*); } > IMAGE
    ASSERT(SIZEOF(.unexpected_overlay) == 0, "unclassified scene overlay input section")
    ASSERT(__data_start >= __oot_arena_end, "resident initializers overlap the reusable arena")
    ASSERT(__bss_start >= __oot_arena_end, "startup BSS clearing would erase live boot code")
    ASSERT(__bss_end <= STACK_INIT - STACK_RESERVE, "resident storage reaches reserved stack")

"# };
    let close = script.rfind('}').expect("linker SECTIONS must close");
    script.insert_str(close, checks);
    let owners=["forest","shop","mode","player","box","treemouth","en_karebaba","camera","treasure_light","collision_engine","player_action","hud","dungeon","skulltula","skullwall","door","gohma","nightmare","puzzles","arrow","lift","pause","villager","world","room","dive","sword","prologue","eggs","story","ocarina"];
    for target in [".oot_boot",".oot_boot_constants"] {
        let mut sources=String::from(".text .data .bss");
        for owner in owners {sources.push_str(&format!(" .overlay.oot_{owner}.text .overlay.oot_{owner}.rodata"));}
        script.push_str(&format!("\nNOCROSSREFS_TO({target} {sources})\n"));
    }
    for owner in owners {
        let mut sources=String::new();
        for other in owners {if other!=owner {sources.push_str(&format!(" .overlay.oot_{other}.text .overlay.oot_{other}.rodata"));}}
        for kind in ["text","rodata"] {script.push_str(&format!("\nNOCROSSREFS_TO(.overlay.oot_{owner}.{kind}{sources})\n"));}
    }
    if relax {
        // MEASUREMENT ONLY (the profile twin, which is never run and is rebound by name): an image may also outgrow its 64 KB
        // signed-low window there (the twin carries no profile, so its images are larger than the shipped ones; the shipped link
        // keeps every window). Each owner region gets 128 KB at twice the stride, so no region overlaps the next.
        let mut relaxed = String::with_capacity(script.len());
        let mut rest = script.as_str();
        while let Some(at) = rest.find("LENGTH = 64K").and_then(|end| rest[..end].rfind("ORIGIN = 0x")) {
            let (head, tail) = rest.split_at(at);
            let origin = u32::from_str_radix(&tail[11..19], 16).expect("overlay region origin");
            let length = "LENGTH = 64K";
            assert!(tail[19..].starts_with(", ") && tail[21..].starts_with(length), "unrecognized overlay region");
            relaxed.push_str(head);
            relaxed.push_str(&format!("ORIGIN = {:#x}, LENGTH = 128K", 0x8040_8000 + (origin - 0x8040_8000) * 2));
            rest = &tail[21 + length.len()..];
        }
        relaxed.push_str(rest);
        script = relaxed.lines().filter(|line| !(line.contains("ASSERT") && line.contains("signed-low"))).collect::<Vec<_>>().join("\n");
    }
    std::fs::write(path, script).expect("write game-owned boot layout");
}
