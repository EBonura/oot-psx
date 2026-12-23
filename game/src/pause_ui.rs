//! The pause screen: original tiles kept in VRAM all session (`upload_art`), drawn as the original's box of four pages
//! (z_kaleido_scope.c KaleidoScope_DrawPages) over the last complete scene frame.

use crate::{loader, pause, pause_asset, save};
use psx_gpu::{self as gpu, framebuf::FrameBuffer, material::TextureMaterial};
use psx_vram::{Clut, TextureDepth, TexturePage, VramRect};

use crate::vram_map;
use crate::game_over_backdrop::SceneFrame;
#[cfg(feature = "pausemem")]
use crate::pause_memory as snapshot;

#[cfg(not(feature = "pausemem"))]
pub type Source = SceneFrame;
#[cfg(feature = "pausemem")]
pub type Source = (SceneFrame, bool);

#[inline(always)]
pub fn source(frame: SceneFrame, _scene: crate::scene_runtime::SceneId) -> Source {
    #[cfg(feature = "pausemem")]
    return (frame, _scene == crate::scene_runtime::SceneId::KokiriShop || _scene.house());
    #[cfg(not(feature = "pausemem"))]
    frame
}

#[inline(always)]
fn release_frame(_words: &[u32], mark: usize) {
    #[cfg(feature = "pausemem")]
    if _words.is_empty() { return; }
    loader::release(mark);
}

/// Top left of the item page's 6 x 4 grid (32 px cells), centred in the page's 240 x 160 area as the equipment grid is.
const ITEM_GRID_X: i16 = 64;
const ITEM_GRID_Y: i16 = 62;

pub struct Ui {
    page: Option<pause::Page>,
    ready: bool,
    /// The brightness step the frozen frame was drawn with.
    opened_at: i8,
    /// The frozen frame and its arena mark. With pausemem the packet pool and VRAM hold it, and the slice is empty.
    frozen: Option<(&'static [u32], usize)>,
    /// The VRAM column of the frozen frame's right strip.
    #[cfg(feature = "pausemem")]
    strip_x: u16,
    /// The side page contents whose read failed: not tried again until another one is wanted.
    side_failed: Option<[u8; 2]>,
    /// The dungeon map's current-room colour (z_kaleido_map.c mapBgPulseR/G/B, 5-bit), its step timer and stage.
    pulse: [i16; 3],
    pulse_timer: i16,
    pulse_stage: u8,
    /// The heart pieces' colour (z_kaleido_collect.c sHpPrimRed/Green/Blue), its timer and stage (sHpPrimTimer, sHpPrimState).
    heart: [i16; 3],
    heart_timer: i16,
    heart_stage: u8,
    /// The highlighted world map point's colours (z_kaleido_map.c pointPulsePrimColor, pointPulseEnvColor), timer and stage.
    dot: [[i16; 3]; 2],
    dot_timer: i16,
    dot_stage: u8,
}

/// Why the card refused the save and what to do, centred from line `y`: the pause menu's prompt and the one after a death.
#[inline(never)]
#[optimize(size)]
pub fn draw_refusal(y: i16) {
    // SAFETY: single-threaded.
    let lines = crate::manual_save::REFUSALS[usize::from(unsafe { crate::manual_save::REFUSED } & 3)];
    for (line, (y, tint)) in lines.into_iter().zip([(y, (255, 96, 96)), (y + 13, (255, 255, 255))]) {
        crate::font::draw_text(160 - crate::font::message_width(line) / 2, y, line, tint);
    }
}

impl Ui {
    pub const fn new() -> Self {
        Self {
            page: None,
            ready: false,
            opened_at: 0,
            frozen: None,
            #[cfg(feature = "pausemem")]
            strip_x: 0,
            side_failed: None,
            pulse: [0, 200 / 8, 140 / 8],
            pulse_timer: 20,
            pulse_stage: 0,
            heart: [0; 3],
            heart_timer: 20,
            heart_stage: 0,
            dot: [[0, 0, 255], [255, 255, 0]],
            dot_timer: 20,
            dot_stage: 1,
        }
    }

    /// Put the whole pause art into VRAM from its pack chunk (`pause_asset::ART_ID`): the equipment page, the icons and the small
    /// parts into the modal band, the item page into `vram_map::PAUSE_LO`, the twelve equipment names and the quest and map pages'
    /// labels into `vram_map::PAUSE_HI`. The equipment page is in its side slot again (`vram_map::side_page`).
    /// Called at an area load (the Mode image is installed then) when `vram_map::pause_art_live` says the art is gone: once per
    /// session, and again after game over or a cutscene drew over the modal band. The pack is staged above the arena mark and
    /// released before returning.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    pub fn upload_art() -> Result<(), loader::LoadError> {
        let gpu_before = gpu::recovery_stats();
        let mark = loader::mark();
        vram_map::modal_begin();
        let result = loader::load_result(pause_asset::ART_ID).and_then(|bytes| {
            let mut rest = bytes;
            for position in 0..pause_asset::PACK_TILES {
                let index = pause_asset::pack_index(position);
                let (tile, next) = pause_asset::Texture::split(rest).ok_or(loader::LoadError::Format)?;
                if Some((tile.width, tile.height, tile.depth)) != pause_asset::expected(index) {
                    return Err(loader::LoadError::Format);
                }
                let (x, y) = pause_asset::location(index).ok_or(loader::LoadError::Format)?;
                let owner = match index {
                    15..=29 => vram_map::PAUSE_LO,
                    pause_asset::LABEL_TO_MAP | pause_asset::LABEL_TO_QUEST | 50..=54 | 58 | 59 => vram_map::PAUSE_HI,
                    _ => vram_map::MODAL,
                };
                vram_map::put(owner, VramRect::new(x, y, tile.width / (16 / tile.depth), tile.height), tile.pixels);
                if tile.depth != 16 {
                    let (cx, cy, entries) = pause_asset::palette(index).ok_or(loader::LoadError::Format)?;
                    vram_map::put(vram_map::MODAL, VramRect::new(cx, cy, entries, 1), &tile.palette[..usize::from(entries) * 2]);
                }
                rest = next;
            }
            let names = pause_asset::names(rest).ok_or(loader::LoadError::Format)?;
            for index in 0..pause_asset::NAME_COUNT {
                let (x, y) = pause_asset::name_location(index);
                vram_map::put(vram_map::PAUSE_HI, VramRect::new(x, y, 32, 16), &names[index * 1024..index * 1024 + 1024]);
            }
            Ok(())
        });
        gpu::draw_sync();
        vram_map::unlend(vram_map::MODAL);
        vram_map::unlend(vram_map::MODAL_CLUTS);
        loader::release(mark);
        result?;
        if gpu::recovery_stats() != gpu_before {
            return Err(loader::LoadError::Stop);
        }
        vram_map::pause_art_uploaded();
        Ok(())
    }

    /// Keep the complete submitted frame under the turning pages. Fail closed
    /// if the art or storage is unavailable or a GPU recovery lost the frame.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    #[optimize(size)]
    pub fn open(&mut self, page: pause::Page, fb: &FrameBuffer, source: Source) -> bool {
        #[cfg(feature = "pausemem")]
        let (frame, panorama) = source;
        #[cfg(not(feature = "pausemem"))]
        let frame = source;
        let buffer = frame.buffer();
        if !vram_map::pause_art_live() || fb.width != 320 || fb.height != 240 || buffer > 1 || !frame.intact() {
            return false;
        }
        let mark = loader::mark();
        #[cfg(not(feature = "pausemem"))]
        let Ok(words) = loader::reserve_scene_words(FROZEN_WORDS) else {
            return false;
        };
        #[cfg(feature = "pausemem")]
        let words: &mut [u32] = &mut [];
        gpu::draw_sync();
        #[cfg(not(feature = "pausemem"))]
        read_back([0, fb.buffer_y(buffer)], [320, 240], words);
        #[cfg(feature = "pausemem")]
        {
            let y = fb.buffer_y(buffer);
            // SAFETY: flush_wait preceded PAUSE_OPEN. The scene is stopped
            // and the left strip fits the reserved low packet slots. Every
            // field of a textured packet is a u32 and accepts all bit patterns.
            let left = unsafe {
                core::slice::from_raw_parts_mut(crate::room::pause_background(), snapshot::LEFT_WORDS)
            };
            read_back([0, y], [snapshot::LEFT, snapshot::HEIGHT], left);
            // Room and actor composites are regenerated before the next scene draw. An interior's panorama keeps their band: its strip
            // goes over the copy of the picture in the room band, which the next frame makes again (`proxy_is_panorama` in main.rs).
            // No pause art, CLUT or portrait uses either.
            let (band, x) = if panorama { (vram_map::PROXY, 320) } else { (vram_map::COMP, 640) };
            vram_map::claim_for_scene(band);
            vram_map::permit(band, VramRect::new(x, 0, snapshot::RIGHT, snapshot::HEIGHT));
            crate::game_over_backdrop::copy_width([snapshot::LEFT, y], [x, 0], snapshot::RIGHT);
            gpu::draw_sync();
            self.strip_x = x;
        }
        if !frame.intact() {
            release_frame(words, mark);
            return false;
        }
        self.frozen = Some((words, mark));
        self.page = Some(page);
        self.ready = true;
        self.opened_at = crate::brightness::current().level();
        true
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    pub fn close(&mut self) {
        self.page = None;
        self.ready = false;
        if let Some((words, mark)) = self.frozen.take() {
            release_frame(words, mark);
        }
    }

    /// Link's pose on the equipment page (`pause_asset::JOINTS`), with or without the shield.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    pub fn joint_table(&self, shield: u16) -> Option<&'static [u8]> {
        let offset = if shield == 1 { 24 * 6 } else { 0 };
        pause_asset::JOINTS.get(offset..offset + 24 * 6)
    }

    /// The brightness setting over the whole pause frame (`draw` put the frozen frame back at the neutral step first).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    pub fn present_brightness(&self) {
        if self.ready {
            shade(crate::brightness::current().level(), [0, 0, 320, 240]);
        }
    }

    /// One textured quad from a 4-bit name strip (`pause_asset::name_location`, tile 47's palette).
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    fn name_quad(index: usize, x: i16, y: i16) {
        let (vx, vy) = pause_asset::name_location(index);
        let (cx, cy, _) = pause_asset::palette(47).unwrap_or((0, 0, 0));
        let (u, v) = (((vx % 64) * 4) as u8, (vy % 256) as u8);
        let material = TextureMaterial::new(Clut::new(cx, cy).uv_word(), TexturePage::new(vx / 64 * 64, vy / 256 * 256, TextureDepth::Bit4).uv_word(0));
        put(
            [(x, y), (x + 128, y), (x, y + 16), (x + 128, y + 16)],
            [(u, v), (u.wrapping_add(127), v), (u, v + 15), (u.wrapping_add(127), v + 15)],
            [(128, 128, 128); 4],
            material,
        );
    }

    #[inline(never)]
    // Shared by the cached menu and the ordinary equipped-sword HUD. This
    // GPU primitive service stays resident; the HUD never requires Mode.
    fn quad(index: usize, x: i16, y: i16, w: i16, h: i16, colors: [(u8, u8, u8); 4]) {
        let Some((width, height, depth)) = pause_asset::expected(index) else {
            return;
        };
        let (vx, vy) = pause_asset::location(index).unwrap();
        let (cx, cy, _) = pause_asset::palette(index).unwrap_or((0, 0, 0));
        sprite((vx, vy), (width, height, depth), (cx, cy), [x, y, w, h], colors);
    }

    /// One piece of a side page (`pause_asset::Side`) at `screen` (x, y, width, height). Inlined so that each call site resolves its
    /// piece to a constant place: a `match` on the piece in one function became a jump table in resident `.data` holding Pause-image
    /// addresses, which the composer cannot relocate.
    #[inline(always)]
    fn side_quad(piece: pause_asset::Side, screen: [i16; 4], color: (u8, u8, u8)) {
        Self::tile_quad(piece.tile(), screen, color);
    }

    /// One tile (`pause_asset::Side::tile`) at `screen`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn tile_quad(tile: pause_asset::Tile, screen: [i16; 4], color: (u8, u8, u8)) {
        let (at, texels, clut) = tile;
        let (corners, uvs, material) = sprite_parts(at, texels, clut, screen);
        put(corners, uvs, [color; 4], material);
    }

    /// Pause tile `index` (`pause_asset::location`), one of 30..=46 (the icons, "to Equip" and the 8-bit labels), at (x, y), w x h, on the page being drawn (`put`).
    /// Its size and palette are `pause_asset::expected` and `palette` for those tiles, spelled out: inlined here, those `match`es
    /// on every tile became a jump table in resident data holding this image's addresses.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn page_quad(index: usize, x: i16, y: i16, w: i16, h: i16, color: (u8, u8, u8)) {
        let Some(at) = pause_asset::location(index) else { return };
        // Width, height, depth and palette by tile: the 16-bit icons (to 41), then 42..=46. A table indexed, not a branch chain.
        const TILES: [(u16, u16, u16, (u16, u16)); 6] = [
            (32, 32, 16, (0, 0)),
            (32, 32, 4, (672, 434)),
            (32, 32, 8, (672, 432)),
            (56, 16, 8, (672, 432)),
            (128, 16, 8, (672, 432)),
            (128, 16, 8, (672, 432)),
        ];
        let (width, height, depth, (cx, cy)) = TILES[index.saturating_sub(41).min(5)];
        let (corners, uvs, material) = sprite_parts(at, (width, height, depth), (cx, cy), [x, y, w, h]);
        put(corners, uvs, [color; 4], material);
    }

    /// The cursor's four corners (z_kaleido_scope.c KaleidoScope_UpdateCursorVtx): the top-left one at (x, y), the right ones
    /// `right` further on, the bottom ones `bottom` lower.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn corners(x: i16, y: i16, right: i16, bottom: i16, color: (u8, u8, u8)) {
        for corner in 0..4u8 {
            let (cx, cy) = (i16::from(corner & 1), i16::from(corner >> 1));
            Self::side_quad(pause_asset::Side::Corner(corner), [x + cx * right, y + cy * bottom, 16, 16], color);
        }
    }

    /// Area and file loads upload the equipment art before the first frame.
    /// Use its VRAM lifetime, including invalidation on a modal loan, so a
    /// player with a sword never needs to open Pause to see it on the HUD.
    #[inline(never)]
    pub fn draw_equipped_sword(&self, save: &save::SaveContext) {
        if vram_map::pause_art_live()
            && save.equipment.current & 15 == 1
            && save.equipment.button_items[0] == 0x3B
        {
            // The sword's slot of the HUD's item row, at the items' 24 px.
            Self::quad(30, crate::hud::SLOT_X[0], crate::hud::SLOT_Y, 24, 24, [(128, 128, 128); 4]);
        }
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    #[optimize(size)]
    pub fn draw(&mut self, pause: &pause::Pause, save: &save::SaveContext, age: pause::Age, fb: &FrameBuffer) {
        if !self.ready {
            return;
        }
        // The frozen frame (z_play.c PreRender_RestoreFramebuffer), from the brightness step it was drawn with to the neutral one:
        // `present_brightness` puts the whole frame at the setting. (A frame drawn darker keeps what that step clipped to black.)
        let Some((_frozen, _)) = self.frozen else { return };
        gpu::draw_sync();
        #[cfg(not(feature = "pausemem"))]
        vram_map::put_aligned(vram_map::FB, VramRect::new(0, fb.buffer_y(fb.drawing), 320, 240), words_as_bytes(_frozen));
        #[cfg(feature = "pausemem")]
        {
            let y = fb.buffer_y(fb.drawing);
            // SAFETY: only the equipment portrait uses the packet pool while
            // the scene is paused, and it reserves these low words first.
            let left = unsafe {
                core::slice::from_raw_parts(crate::room::pause_background(), snapshot::LEFT_WORDS)
            };
            vram_map::put_aligned(vram_map::FB, VramRect::new(0, y, snapshot::LEFT, snapshot::HEIGHT), words_as_bytes(left));
            let right = VramRect::new(snapshot::LEFT, y, snapshot::RIGHT, snapshot::HEIGHT);
            vram_map::permit(vram_map::FB, right);
            crate::game_over_backdrop::copy_width([self.strip_x, 0], [snapshot::LEFT, y], snapshot::RIGHT);
        }
        shade(-self.opened_at, [0, 0, 320, 240]);
        if !pause.owns_input() {
            return;
        }
        let turn = pause.turn();
        let page = pause.page;
        // The quest status and map pages are read into the equipment page's place (`pause_asset::SIDE_EQUIPMENT_ID`): the page the
        // box turns to, else the one shown. While it cannot be read, its face is drawn from its low copy and without its icons.
        let wanted = turn.map_or(page, |(_, to, _)| to);
        // Half way over, edge on, the front page becomes the save prompt, read into the same place.
        let flip = pause.flip();
        let prompt = flip >= 8;
        if prompt || wanted != pause::Page::Items {
            self.side_ready(wanted, pause);
        }
        // A table, not a `match`: a jump table in resident data cannot hold this image's addresses (see `side_quad`).
        const HELD: [pause::Page; 3] = [pause::Page::Equipment, pause::Page::Quest, pause::Page::Map];
        let held = HELD.get(usize::from(vram_map::side_page()[0])).copied();
        let pitch = pause.pitch();
        let view = BoxView::new(turn.unwrap_or((page, page, 0)), pitch, flip);
        draw_box(&view, held);
        // Every page's icons on its face (KaleidoScope_DrawPages draws each page's with it): the item page's, and the page's in the
        // side slot (the others' are not in VRAM). The page shown, upright and still, is drawn as laid out; the cursor, the names
        // and the labels are the page shown's, also while it rises and falls.
        let still = turn.is_none() && pitch == 0 && flip % 16 == 0;
        for shown in [pause::Page::Items, pause::Page::Map, pause::Page::Quest, pause::Page::Equipment] {
            let over = prompt && shown == page;
            if !over && shown != pause::Page::Items && held != Some(shown) {
                continue;
            }
            let front = still && shown == page;
            // SAFETY: single-threaded; cleared below.
            unsafe { ON_FACE = if front { None } else { Some((view, PAGE_SIDE[shown as usize])) } };
            if over {
                self.draw_prompt(pause);
                continue;
            }
            let cursor = if turn.is_none() && shown == page { Some(pause.cursor) } else { None };
            self.draw_page(shown, cursor, pause, save, age);
        }
        unsafe { ON_FACE = None };
        self.draw_furniture(pause, save);
        if flip == 0 {
            crate::brightness::draw_row(pause.edit_brightness);
        }
    }

    /// The save prompt's message, cursor and choices (KaleidoScope_DrawPages, PAUSE_STATE_SAVE_PROMPT; sVtxPagePromptQuadsX/Y). The
    /// cursor's (100, 100, 255) is in its palette, blended by adding.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn draw_prompt(&self, pause: &pause::Pause) {
        use pause_asset::Side;
        if vram_map::side_page()[0] != SAVE_PAGE {
            return;
        }
        const WHITE: (u8, u8, u8) = (128, 128, 128);
        Self::side_quad(Side::SaveMessage(pause.saved as u8), [84, 84, 152, 16], WHITE);
        if pause.save_request && crate::font::ready() {
            crate::font::draw_text(124, 126, "SAVING...", (255, 255, 255));
            return;
        }
        if pause.saved {
            return;
        }
        let (at, texels, clut) = Side::SaveCursor.tile();
        let (corners, uvs, material) = sprite_parts(at, texels, clut, [if pause.prompt_no { 170 } else { 102 }, 110, 48, 48]);
        let tint = (pause.prompt_alpha() / 2) as u8;
        put(corners, uvs, [(tint, tint, tint); 4], material.with_blend_mode(psx_gpu::material::BlendMode::Add));
        for k in 0..2u8 {
            Self::side_quad(Side::SaveChoice(k), [102 + i16::from(k) * 68, 126, 48, 16], WHITE);
        }
        if pause.save_failed && crate::font::ready() {
            draw_refusal(160);
        }
    }

    /// Page `shown`'s icons, its cursor when it is the page shown (`cursor`), and that page's name and label.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn draw_page(&mut self, shown: pause::Page, cursor: Option<pause::Cursor>, pause: &pause::Pause, save: &save::SaveContext, age: pause::Age) {
        // A cursor nowhere on the grid draws none.
        let grid_cursor = cursor.unwrap_or(pause::Cursor::Left);
        if shown == pause::Page::Quest {
            self.draw_quest(grid_cursor, save);
        }
        if shown == pause::Page::Map {
            self.draw_map(grid_cursor, pause, save);
        }
        if shown == pause::Page::Items {
            // The item page: owned items on the original's 6 x 4 grid, the ones on a C button outlined, the cursor on top.
            for slot in 0..24usize {
                let (x, y) = (ITEM_GRID_X + (slot % 6) as i16 * 32, ITEM_GRID_Y + (slot / 6) as i16 * 32);
                let Some(item) = save.inventory.items.get(slot).copied().filter(|item| *item != save::ITEM_NONE) else { continue };
                if crate::c_items::button_of(&save.equipment.button_items, item).is_some() {
                    Self::page_quad(43, x, y, 32, 32, (128, 128, 128));
                }
                if let Some((corners, uvs, material)) = crate::c_items::icon_of(item).and_then(|icon| crate::hud::item_icon(icon, x + 2, y + 2, 28)) {
                    put(corners, uvs, [(128, 128, 128); 4], material);
                }
            }
            if let pause::Cursor::Grid { x, y } = grid_cursor {
                Self::page_quad(42, ITEM_GRID_X + x as i16 * 32, ITEM_GRID_Y + y as i16 * 32, 32, 32, (128, 128, 0));
            }
        }
        if shown == pause::Page::Equipment {
            for row in 0..4u8 {
                for value in 1..=3u8 {
                    let slot = pause::EquipmentSlot { row, value };
                    if !slot.owned(save) {
                        continue;
                    }
                    let tint = if slot.allowed(age) { (128, 128, 128) } else { (40, 40, 40) };
                    if (save.equipment.current >> (row * 4)) & 15 == u16::from(value) {
                        Self::page_quad(43, 172 + (value as i16 - 1) * 32, 62 + row as i16 * 32, 32, 32, (128, 128, 128));
                    }
                    // Native z_kaleido_equipment draws outlines before owned icons.
                    Self::page_quad(30 + usize::from(row * 3 + value - 1), 174 + (value as i16 - 1) * 32, 64 + row as i16 * 32, 28, 28, tint);
                }
            }
            if let pause::Cursor::Grid { x, y } = grid_cursor {
                if x != 0 {
                    // Native cursor texture consists of four separate 16px corners.
                    Self::page_quad(42, 172 + (x as i16 - 1) * 32, 62 + y as i16 * 32, 32, 32, (128, 128, 0));
                }
            }
        }
    }

    /// The frame furniture (z_kaleido_scope.c KaleidoScope_DrawInfoPanel), then the HUD over it (z_parameter.c Interface_Draw runs
    /// while paused). The overlay is drawn 208 units in front of the eye, one unit a pixel, so its quads are placed on the screen:
    /// x 160 + ob x, y 120 - ob y. The page buttons and the panel slide in over the opening (R_PAUSE_BUTTON_LEFT_X from -175 to
    /// -135, infoPanelOffsetY from -40 to 0, eight steps of 5) and out over the closing, here with the pages' pitch.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn draw_furniture(&self, pause: &pause::Pause, save: &save::SaveContext) {
        use pause_asset::{Furniture, FURNITURE_PANEL, FURNITURE_PARTS};
        let slide = i16::from(pause.pitch()) * 5 / 2;
        let idle = pause.phase == pause::Phase::Main;
        // The page buttons go out again as the save prompt comes over (R_PAUSE_BUTTON_LEFT_X in PAUSE_SAVE_PROMPT_STATE_APPEARING).
        let buttons = slide.max(i16::from(pause.flip()) * 5 / 2);
        // The panel's two halves, 72 x 24 each, at ob (-72, -76) and (0, -76), in the panel's colour (90, 100, 130).
        const PANEL: (u8, u8, u8) = (45, 50, 65);
        Self::furniture_quad(FURNITURE_PANEL, (0, 0, 144, 24), [88, 196 + slide, 144, 24], PANEL);
        // The page buttons: 24 x 32 at ob (-135, 10) and (115, 10) on the selected side, 3 in from each edge otherwise. L is drawn in
        // the panel's colour (the R colour, 180, 210, 255, is set after it); the selected one steps between sLRSelectedPrimColors,
        // (180, 210, 255) and (100, 100, 150), 20 ticks each way.
        let left = idle && pause.cursor == pause::Cursor::Left;
        let right = idle && pause.cursor == pause::Cursor::Right;
        let step = (pause.ticks % 40) as i16;
        let k = if step < 20 { step } else { 40 - step };
        let pulse = (((180 - 4 * k) * 128 / 255) as u8, ((210 - 11 * k / 2) * 128 / 255) as u8, ((255 - 21 * k / 4) * 128 / 255) as u8);
        let place = |selected: bool, x: i16| if selected { [x, 110, 24, 32] } else { [x + 3, 113, 18, 26] };
        Self::furniture_quad(FURNITURE_PARTS, Furniture::LeftButton.rect(), place(left, 25 - buttons), if left { pulse } else { PANEL });
        Self::furniture_quad(FURNITURE_PARTS, Furniture::RightButton.rect(), place(right, 275 + buttons), if right { pulse } else { (90, 105, 128) });
        // The cursor on the selected button (KaleidoScope_UpdateCursorVtx's page-edge offsets, white).
        if left || right {
            Self::corners(if left { 21 } else { 271 }, 106, 16, 16, (128, 128, 128));
        }
        // The panel's row, 16 high at ob y -80: at an edge the page the stick turns to in yellow (255, 200, 0); else the name while
        // nameDisplayTimer is under 40, then the page's prompt (A or the C buttons, "to Equip"). The map and quest pages have no
        // prompt here (no songs in the slice); the world map's area names are not cooked.
        if slide == 0 && (idle || pause.phase == pause::Phase::Equipped) {
            if let Some(turn_left) = if left { Some(true) } else if right { Some(false) } else { None } {
                // A table, not a `match` (see `side_quad`): the label tile of each page, in `pause::Page` order.
                const LABELS: [usize; 4] = [46, pause_asset::LABEL_TO_MAP, pause_asset::LABEL_TO_QUEST, 45];
                Self::label_quad(LABELS[pause.page.next(turn_left) as usize]);
            } else if let pause::Cursor::Grid { x, y } = pause.cursor {
                if pause.page == pause::Page::Equipment {
                    let named = (1..=3).contains(&x) && pause::EquipmentSlot { row: y, value: x }.owned(save);
                    if named && pause.name_timer < pause::NAME_SHOWN {
                        Self::name_quad(usize::from(y * 3 + x - 1), 97, 200);
                    } else {
                        // The A prompt (16 px in its 24 px cell), 4 px, "to Equip" (56): the group centred on the nameplate.
                        Self::furniture_quad(FURNITURE_PARTS, Furniture::ASymbol.rect(), [118, 200, 24, 16], (0, 50, 128));
                        Self::page_quad(44, 142, 200, 56, 16, (128, 128, 128));
                    }
                } else {
                    // Which item the cursor names off the equipment page, by a table on the page (a third page test made the chain
                    // a jump table in resident data): the item page's slot, else the quest page's Kokiri Emerald once owned (named
                    // for as long as the cursor stays, as no song is ownable here).
                    const KIND: [u8; 4] = [1, 0, 2, 0];
                    let kind = KIND[pause.page as usize];
                    let item = if kind == 1 {
                        save.inventory.items.get(usize::from(y) * usize::from(pause::ITEM_COLUMNS) + usize::from(x)).copied()
                    } else if kind == 2 && x == KOKIRI_EMERALD_POINT && save.inventory.quest_items & 1 << 18 != 0 {
                        Some(0x6C)
                    } else {
                        None
                    };
                    match item.and_then(pause_asset::item_name).filter(|_| kind == 2 || pause.name_timer < pause::NAME_SHOWN) {
                        Some(tile) => Self::furniture_quad(tile, (0, 0, 128, 16), [97, 200, 128, 16], (128, 128, 128)),
                        None if kind == 1 => {
                            // The three C prompts (48), 4 px, "to Equip" (56): 108 px centred on the nameplate, x 106 to 214.
                            // The scheme's own three: a digital pad's item buttons, or the D-pad's Left, Down and Right.
                            if crate::padtap::direct() {
                                let (u, v, w, _) = Furniture::DirectSymbols.rect();
                                for k in 0..3u8 {
                                    Self::furniture_quad(FURNITURE_PARTS, (u, v + 16 * k, w, 16), [106 + 16 * i16::from(k), 200, 16, 16], (128, 75, 0));
                                }
                            } else {
                                Self::furniture_quad(FURNITURE_PARTS, Furniture::CSymbols.rect(), [106, 200, 48, 16], (128, 75, 0));
                            }
                            Self::page_quad(44, 158, 200, 56, 16, (128, 128, 128));
                        }
                        None => {}
                    }
                }
            }
        }
        // A "to Decide" under the save prompt (R_PAUSE_INFO_PANEL_ICON_SAVE_PROMPT_X, R_PAUSE_INFO_PANEL_TEXT_X).
        let prompt = pause.flip() != 0;
        if prompt && slide == 0 && vram_map::side_page()[0] == SAVE_PAGE {
            // The A prompt (16 px in its 24 px cell), 4 px, "to Decide" (64): the group centred on the nameplate.
            Self::furniture_quad(FURNITURE_PARTS, Furniture::ASymbol.rect(), [114, 200, 24, 16], (0, 50, 128));
            Self::side_quad(pause_asset::Side::ToDecide, [138, 200, pause_asset::TO_DECIDE_WIDTH as i16, 16], (128, 128, 128));
        }
        // gPageSwitchNextButtonStatus: B on every page; the C buttons on the item page; A on the quest and equipment pages.
        const ENABLED: [u8; 4] = [0b011, 0b001, 0b101, 0b101];
        let enabled = if prompt { 0b100 } else { ENABLED[pause.page as usize] };
        let items = core::array::from_fn(|c| crate::hud::paused_c_view(&save.equipment.button_items, &save.inventory.ammo, save.inventory.upgrades, c));
        crate::hud::draw_paused(save.health, save.health_capacity, crate::hud::beat_oscillator(pause.ticks), save.rupees(), &items, enabled);
        // B reads "Save" and A "Decide" (dimmed with A), in the hint row's columns (`hud::PAUSE_COLUMNS`), texel for pixel.
        let lit = |on: bool| if on { (128, 128, 128) } else { (49, 49, 49) };
        Self::furniture_quad(FURNITURE_PARTS, Furniture::Save.rect(), crate::hud::pause_label(1), lit(!prompt));
        Self::furniture_quad(FURNITURE_PARTS, Furniture::Decide.rect(), crate::hud::pause_label(2), lit(enabled & 4 != 0));
    }

    /// Page label `label` in yellow on the info panel: the 8-bit "To Equipment" and "To Select Item" (45, 46) or the 4-bit "To Map"
    /// and "To Quest Status" (`pause_asset::LABEL_TO_MAP`). Out of line: inlined, the branch on the label folded into a switch on
    /// the page, a jump table in resident data.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    fn label_quad(label: usize) {
        if label > 46 {
            Self::furniture_quad(label, (0, 0, 128, 16), [97, 200, 128, 16], (128, 100, 0));
        } else {
            Self::page_quad(label, 97, 200, 128, 16, (128, 100, 0));
        }
    }

    /// The piece `(u, v, w, h)` of a 4-bit tile in the furniture ramp (`pause_asset::FURNITURE_PANEL`, `FURNITURE_PARTS`, the 4-bit
    /// labels and the item names) at `screen`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn furniture_quad(tile: usize, (u, v, w, h): (u8, u8, u8, u8), screen: [i16; 4], color: (u8, u8, u8)) {
        let Some((x, y)) = pause_asset::location(tile) else { return };
        let at = (x + u16::from(u) / 4, y + u16::from(v));
        let (corners, uvs, material) = sprite_parts(at, (u16::from(w), u16::from(h), 4), pause_asset::FURNITURE_CLUT, screen);
        put(corners, uvs, [color; 4], material);
    }

    /// The side page slot holds what `page` draws, reading it there if not (`pause_asset::SIDE_EQUIPMENT_ID`): the page's
    /// chunk, and on a dungeon's map page the shown floor's map (z_kaleido_scope.c KaleidoScope_LoadDungeonMap, read again whenever
    /// the floor changes, as the original's DMA). False when a read failed: the page is not drawn.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn side_ready(&mut self, page: pause::Page, pause: &pause::Pause) -> bool {
        let prompt = pause.flip() >= 8;
        let map = page == pause::Page::Map && !prompt;
        let floor = if map && pause.in_dungeon() { pause.map_slot - 3 } else { u8::MAX };
        // Outside a dungeon the area's world map chunk, told from the others by its second byte (0x80 + its index); an area
        // without one shows the map page's background (the dungeon map page's chunk, its pieces not drawn).
        let world = if map && !pause.in_dungeon() {
            pause_asset::WORLD_MAP_AREAS.iter().position(|a| *a == pause.world_area).map(|k| k as u8)
        } else {
            None
        };
        let page = match page {
            pause::Page::Quest => 1,
            pause::Page::Map => 2,
            _ => 0,
        };
        let page = if prompt { SAVE_PAGE } else { page };
        let chunk = |held: [u8; 2]| (held[0], if (0x80..u8::MAX).contains(&held[1]) { held[1] } else { 0 });
        let want_chunk = (page, world.map_or(0, |k| 0x80 | k));
        let want = [page, if world.is_some() { want_chunk.1 } else { floor }];
        let mut have = vram_map::side_page();
        if chunk(have) == want_chunk && (floor == u8::MAX || have[1] == floor) {
            return true;
        }
        if self.side_failed == Some(want) {
            return false;
        }
        gpu::draw_sync();
        vram_map::lend(vram_map::MODAL);
        let mut result = Ok(());
        if chunk(have) != want_chunk {
            // Until the read is whole the slot holds nothing usable.
            vram_map::set_side_page([u8::MAX, u8::MAX]);
            let first = if prompt { pause_asset::SIDE_SAVE_ID } else { pause_asset::SIDE_EQUIPMENT_ID + u32::from(page) };
            let id = world.map_or(first, |k| pause_asset::WORLD_MAP_FIRST_ID + u32::from(k));
            result = read_side(id, false);
            have = [page, if world.is_some() { want_chunk.1 } else { u8::MAX }];
        }
        if result.is_ok() && floor != u8::MAX {
            vram_map::set_side_page([page, u8::MAX]);
            // Slots without a floor of their own show the first floor's map (sFloorTexIndexOffset is 0 there).
            let index = floor.max(pause_asset::DEKU_FIRST_FLOOR) - pause_asset::DEKU_FIRST_FLOOR;
            result = read_side(pause_asset::DEKU_FLOOR_MAP_FIRST_ID + u32::from(index), true);
            have = [page, floor];
        }
        gpu::draw_sync();
        vram_map::unlend(vram_map::MODAL);
        if result.is_err() {
            self.side_failed = Some(want);
            return false;
        }
        vram_map::set_side_page(have);
        self.side_failed = None;
        true
    }

    /// The quest status page's icons and cursor (z_kaleido_collect.c KaleidoScope_DrawQuestStatus, z_kaleido_scope.c sQuestQuadsX/Y
    /// and KaleidoScope_UpdateCursorVtx; page units are screen x - 160 and 120 - screen y), the heart pieces in their pulsing colour
    /// (sHpPrimColors) and the Gold Skulltula token count once a token is owned. Not drawn yet: the medallions' shine and the songs'
    /// playback; the heart pieces and the digits are opaque where the original's blend by alpha.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn draw_quest(&mut self, cursor: pause::Cursor, save: &save::SaveContext) {
        let owned = |point: usize| save.inventory.quest_items & (1 << point) != 0;
        for point in 0..pause::quest::HEART_PIECE as usize {
            if !owned(point) {
                continue;
            }
            let (x, y) = QUEST_AT[point];
            let (mut screen, color) = if point < usize::from(pause::quest::SONG_MINUET) {
                ([160 + x, 120 - y, 24, 24], (128, 128, 128))
            } else if point < usize::from(pause::quest::KOKIRI_EMERALD) {
                let song = SONG_COLORS[point - usize::from(pause::quest::SONG_MINUET)];
                ([162 + x, 122 - y, 12, 20], (song[0] / 2, song[1] / 2, song[2] / 2))
            } else {
                ([162 + x, 122 - y, 20, 20], (128, 128, 128))
            };
            let note = (6..=17).contains(&point);
            let tile = if note {
                pause_asset::Side::Note.tile()
            } else {
                pause_asset::Side::QuestIcon(if point < 6 { point as u8 } else { point as u8 - 12 }).tile()
            };
            if note && cursor == (pause::Cursor::Grid { x: point as u8, y: 0 }) {
                // The song under the cursor is drawn two texels larger on each side, four lower.
                screen = [screen[0] - 2, screen[1] - 2, screen[2] + 6, screen[3] + 6];
            }
            Self::tile_quad(tile, screen, color);
        }
        // The heart pieces: the colour steps toward the stage's every frame (the quest page runs it whether or not a piece is owned).
        const HEART_COLORS: [[i16; 3]; 4] = [[255, 0, 0], [255, 70, 0], [255, 70, 0], [255, 0, 0]];
        const HEART_TIMERS: [i16; 4] = [20, 4, 20, 10];
        let target = HEART_COLORS[usize::from(self.heart_stage)];
        for (value, target) in self.heart.iter_mut().zip(target) {
            let step = (*value - target).abs() / self.heart_timer;
            *value += if *value >= target { -step } else { step };
        }
        self.heart_timer -= 1;
        if self.heart_timer == 0 {
            self.heart = target;
            self.heart_timer = HEART_TIMERS[usize::from(self.heart_stage)];
            self.heart_stage = (self.heart_stage + 1) & 3;
        }
        // One image per count of pieces (the fourth makes a container).
        let pieces = ((save.inventory.quest_items >> 28) & 15).min(3) as u8;
        if pieces != 0 {
            let [r, g, b] = self.heart;
            Self::side_quad(pause_asset::Side::HeartPiece(pieces - 1), [106, 62, 48, 48], (r as u8 / 2, g as u8 / 2, b as u8 / 2));
        }
        // The token count: black shadow then the digits, the hundreds and tens only from the first one not zero.
        let tokens = save.inventory.tokens.max(0);
        if owned(usize::from(pause::quest::SKULL_TOKEN)) {
            let digits = [(tokens / 100 % 10) as u8, (tokens / 10 % 10) as u8, (tokens % 10) as u8];
            for pass in 0..2 {
                let (x, y, color) = if pass == 0 {
                    (72, 92, (0, 0, 0))
                } else if tokens == 100 {
                    (70, 90, (100, 25, 25))
                } else {
                    (70, 90, (128, 128, 128))
                };
                let mut started = false;
                for slot in 0..3usize {
                    if slot == 2 || digits[slot] != 0 || started {
                        let at = [x + [0, 7, 16][slot], y, 8, 16];
                        Self::side_quad(pause_asset::Side::Digit(digits[slot]), at, color);
                        started = true;
                    }
                }
            }
        }
        if let pause::Cursor::Grid { x: point, .. } = cursor {
            // The cursor is white; on a song Link has it is blue (z_kaleido_collect.c cursorColorSet 8, sCursorColors).
            let song = (pause::quest::SONG_MINUET..pause::quest::KOKIRI_EMERALD).contains(&point) && owned(usize::from(point));
            let color = if song { (0, 25, 128) } else { (128, 128, 128) };
            let point = point.min(pause::quest::HEART_PIECE);
            let (x, y) = QUEST_AT[usize::from(point)];
            let inset = if point < pause::quest::SONG_MINUET { 0 } else { 2 };
            let (tl_x, tl_y, right, bottom) = match point {
                pause::quest::HEART_PIECE => (-2, 2, 32, 32),
                pause::quest::SKULL_TOKEN => (-4, 4, 34, 13),
                0..=5 => (-1, 1, 10, 10),
                6..=17 => (-5, 3, 8, 8),
                _ => (-4, 4, 12, 12),
            };
            Self::corners(160 + x + inset + tl_x, 120 - y + inset - tl_y, right, bottom, color);
        }
    }

    /// A dungeon's map page (z_kaleido_map.c KaleidoScope_DrawDungeonMap, z_kaleido_scope.c sVtxPageMapDungeonQuadsX/Y), drawn
    /// over its background: the title, the owned dungeon items, the floor buttons, Link's head by his floor, the boss skull with the
    /// compass and the shown floor's map in its palette of visited rooms. Outside a dungeon, the world map (`draw_world_map`).
    /// With the compass, the unopened chests and the boss on the shown floor's map (z_lmap_mark.c PauseMapMark_DrawForDungeon).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn draw_map(&mut self, cursor: pause::Cursor, pause: &pause::Pause, save: &save::SaveContext) {
        use pause::deku_map;
        if !pause.in_dungeon() {
            self.draw_world_map(cursor, save);
            return;
        }
        let items = save.inventory.dungeon_items[0];
        let has = |i: u8| items & (1 << i) != 0;
        let (rooms, floors) = save.map_visits(0);
        let shown = pause.map_slot - 3;
        let pointed = match cursor {
            pause::Cursor::Grid { x: 0, y } => y.checked_sub(3),
            _ => None,
        };
        // The current room's colour steps toward the other of its two colours every frame (in the tree, not the lair).
        let in_tree = matches!(pause.area, pause::Area::DekuTree { .. });
        if in_tree {
            let target = MAP_PULSE[usize::from(self.pulse_stage)];
            for (value, target) in self.pulse.iter_mut().zip(target) {
                *value -= (*value - target) / self.pulse_timer;
            }
            self.pulse_timer -= 1;
            if self.pulse_timer == 0 {
                self.pulse_stage ^= 1;
                self.pulse_timer = 20;
            }
        }
        // Map_SetFloorPalettesData: nothing but the visited rooms of the shown floor (and the outline once the map is owned).
        let mut clut = [0u16; 16];
        if has(pause::DUNGEON_MAP) {
            clut[15] = 0x8000;
        }
        for room in deku_map::FLOOR_ROOMS[usize::from(shown.min(7))] {
            if room != 255 && rooms & (1 << room) != 0 {
                clut[usize::from(deku_map::ROOM_PALETTE[usize::from(room)])] = MAP_VISITED;
            }
        }
        if let pause::Area::DekuTree { room, .. } = pause.area {
            if shown == pause.link_floor {
                if let Some(palette) = deku_map::ROOM_PALETTE.get(usize::from(room)) {
                    let [r, g, b] = self.pulse;
                    clut[usize::from(*palette)] = (r as u16 & 31) | (g as u16 & 31) << 5 | (b as u16 & 31) << 10;
                }
            }
        }
        let mut bytes = [0u8; 32];
        for (out, entry) in bytes.chunks_exact_mut(2).zip(clut) {
            out.copy_from_slice(&entry.to_le_bytes());
        }
        vram_map::lend(vram_map::MODAL);
        vram_map::put(vram_map::MODAL, VramRect::new(pause_asset::MAP_CLUT.0, pause_asset::MAP_CLUT.1, 16, 1), &bytes);
        vram_map::unlend(vram_map::MODAL);
        // The title, the dungeon items.
        const WHITE: (u8, u8, u8) = (128, 128, 128);
        Self::side_quad(pause_asset::Side::Title, [142, 74, 96, 16], WHITE);
        for i in 0..3u8 {
            if has(i) {
                Self::side_quad(pause_asset::Side::DungeonItem(i), [230, 92 + i16::from(i) * 30, 24, 24], WHITE);
            }
        }
        // The floor buttons: the seen floors (all with the map), the shown one in its own colour, the pointed one larger.
        for slot in 0..8u8 {
            if slot != shown && floors & (1 << slot) == 0 && !has(pause::DUNGEON_MAP) {
                continue;
            }
            let button = slot.checked_sub(deku_map::FIRST_FLOOR).map_or(pause_asset::BLANK_FLOOR_BUTTON as u8, |k| k);
            let mut screen = [72, 70 + i16::from(slot) * 14, 24, 16];
            if pointed == Some(slot) {
                screen = [70, 68 + i16::from(slot) * 14, 30, 22];
            }
            let color = if slot == shown { (75, 75, 128) } else { (128, 128, 100) };
            Self::side_quad(pause_asset::Side::FloorButton(button), screen, color);
        }
        Self::side_quad(pause_asset::Side::LinkHead, [54, 71 + i16::from(pause.link_floor) * 14, 16, 16], WHITE);
        if has(pause::DUNGEON_COMPASS) {
            Self::side_quad(pause_asset::Side::Skull, [98, 120 - deku_map::SKULL_Y, 16, 16], WHITE);
        }
        Self::side_quad(pause_asset::Side::FloorMap(0), [124, 92, 48, 85], WHITE);
        Self::side_quad(pause_asset::Side::FloorMap(1), [172, 92, 48, 85], WHITE);
        match cursor {
            pause::Cursor::Grid { x: 1, y: item } => Self::corners(230 - 3, 92 + i16::from(item) * 30 - 3, 13, 13, CURSOR),
            _ => {
                if let Some(slot) = pointed {
                    Self::corners(72 - 6, 70 + i16::from(slot) * 14 - 5, 19, 7, CURSOR);
                }
            }
        }
        // The marks of the map being shown (R_MAP_TEX_INDEX >> 1 is its floor index). A chest already opened is not marked, and
        // the boss's lair marks no chests at all.
        if has(pause::DUNGEON_COMPASS) {
            let chests = match pause.area {
                pause::Area::DekuTree { chest, .. } => chest,
                _ => u32::MAX,
            };
            let map = shown.max(deku_map::FIRST_FLOOR) - deku_map::FIRST_FLOOR;
            for (floor, flag, x, y) in deku_map::MARKS {
                let boss = flag == deku_map::BOSS;
                if floor != map || (!boss && chests & 1u32.wrapping_shl(u32::from(flag)) != 0) {
                    continue;
                }
                let at = [deku_map::MARK_ORIGIN.0 + x - 4, deku_map::MARK_ORIGIN.1 - y - 4, 8, 8];
                if boss {
                    Self::side_quad(pause_asset::Side::MapBoss, at, WHITE);
                } else {
                    Self::side_quad(pause_asset::Side::MapChest, at, WHITE);
                }
            }
        }
    }
}

impl Ui {
    /// The world map page (z_kaleido_map.c KaleidoScope_DrawWorldMap): the image with every cloud still over it (no area the port
    /// reaches clears one), the area's box, the points shown (the highlighted ones pulsing), the cursor on the point it is on, the
    /// area's name and CURRENT POSITION. Nothing but the background when the area has no world map chunk.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn draw_world_map(&mut self, cursor: pause::Cursor, save: &save::SaveContext) {
        use pause::world_map;
        let held = vram_map::side_page()[1];
        if !(0x80..u8::MAX).contains(&held) {
            return;
        }
        let area = usize::from(held & 0x7F).min(pause_asset::WORLD_MAP_AREAS.len() - 1);
        // The highlighted point's colours step toward the stage's every frame.
        const PRIM: [[i16; 3]; 2] = [[0, 0, 255], [255, 255, 0]];
        let stage = usize::from(self.dot_stage);
        let targets = [PRIM[stage], PRIM[stage ^ 1]];
        for (colour, target) in self.dot.iter_mut().zip(targets) {
            for (value, target) in colour.iter_mut().zip(target) {
                let step = (*value - target).abs() / self.dot_timer;
                *value += if *value >= target { -step } else { step };
            }
        }
        self.dot_timer -= 1;
        if self.dot_timer == 0 {
            self.dot = targets;
            self.dot_timer = 20;
            self.dot_stage ^= 1;
        }
        // The points' palettes: entry k is the texel intensity k of 15 between the environment colour and the primitive one
        // (G_CC (PRIM - ENV) * TEXEL0 + ENV), the pulsing pair then the steady one (pointPrimColors[0], pointEnvColors[0]).
        let mut bytes = [0u8; 64];
        for (half, [prim, env]) in [self.dot, [PRIM[0], PRIM[1]]].into_iter().enumerate() {
            for k in 1..16i32 {
                let ch = |c: usize| ((i32::from(env[c]) + (i32::from(prim[c]) - i32::from(env[c])) * k / 15).clamp(0, 255) >> 3) as u16;
                let entry = ch(0) | ch(1) << 5 | ch(2) << 10;
                // Black would be clear: STP set keeps it opaque (the points are drawn unblended).
                let entry = if entry == 0 { 0x8000 } else { entry };
                bytes[half * 32 + k as usize * 2..half * 32 + k as usize * 2 + 2].copy_from_slice(&entry.to_le_bytes());
            }
        }
        let (cx, cy) = pause_asset::WORLD_DOT_CLUTS[0];
        vram_map::lend(vram_map::MODAL);
        vram_map::put(vram_map::MODAL, VramRect::new(cx, cy, 32, 1), &bytes);
        vram_map::unlend(vram_map::MODAL);
        const WHITE: (u8, u8, u8) = (128, 128, 128);
        let (bw, bh) = pause_asset::WORLD_BLOCK;
        for k in 0..pause_asset::WORLD_BLOCKS.0 * pause_asset::WORLD_BLOCKS.1 {
            let (bx, by) = ((k % pause_asset::WORLD_BLOCKS.0) as i16, (k / pause_asset::WORLD_BLOCKS.0) as i16);
            let at = [pause_asset::WORLD_IMAGE_AT.0 + bx * bw as i16, pause_asset::WORLD_IMAGE_AT.1 + by * bh as i16, bw as i16, bh as i16];
            Self::side_quad(pause_asset::Side::WorldBlock(k as u8), at, WHITE);
        }
        // The area's box (prim 100, 255, 255), at areaBoxPosX/Y.
        let (x, y, w, h) = pause_asset::AREA_BOXES[area];
        Self::side_quad(pause_asset::Side::AreaBox(w, h), [160 + x, 120 - y, i16::from(w), i16::from(h)], (50, 128, 128));
        let points = world_map::points(save);
        for (point, state) in points.iter().enumerate() {
            if *state == world_map::HIDE {
                continue;
            }
            let (x, y) = world_map::AT[point];
            let palette = u8::from(*state != world_map::HIGHLIGHT);
            Self::side_quad(pause_asset::Side::WorldDot(palette), [160 + x, 120 - y, 8, 8], WHITE);
        }
        if let pause::Cursor::Grid { x: point, .. } = cursor {
            let (x, y) = world_map::AT[usize::from(point).min(world_map::POINTS - 1)];
            Self::corners(160 + x - 6, 120 - y - 6, 4, 4, WHITE);
        }
        // The area's name (quad 30, prim 150, 255, 255) and CURRENT POSITION (quad 31, black at the texel's alpha).
        Self::side_quad(pause_asset::Side::AreaName, [179, 152, 80, 32], (75, 128, 128));
        let (at, texels, clut) = pause_asset::Side::CurrentPosition.tile();
        let (corners, uvs, material) = sprite_parts(at, texels, clut, [188, 146, 64, 8]);
        put(corners, uvs, [WHITE; 4], material.with_blend_mode(psx_gpu::material::BlendMode::Average));
    }
}

/// The cursor's colour, as the item and equipment pages draw it.
const CURSOR: (u8, u8, u8) = (128, 128, 0);
/// The quest page's cursor point on the Kokiri Emerald (sCursorPointLinks).
const KOKIRI_EMERALD_POINT: u8 = 18;
/// sQuestQuadsX/Y of the 25 quest points (page units: x right of the centre, y up from it, the quad's top left).
const QUEST_AT: [(i16, i16); pause::quest::POINTS] = [
    (74, 38), (74, 6), (46, -12), (18, 6), (18, 38), (46, 56),
    (-108, -20), (-90, -20), (-72, -20), (-54, -20), (-36, -20), (-18, -20),
    (-108, 2), (-90, 2), (-72, 2), (-54, 2), (-36, 2), (-18, 2),
    (20, -46), (46, -46), (72, -46), (-110, 58), (-86, 58), (-110, 34), (-54, 58),
];
/// sSongsPrimRed/Green/Blue, Minuet to Storms.
const SONG_COLORS: [[u8; 3]; 12] = [
    [150, 255, 100], [255, 80, 40], [100, 150, 255], [255, 160, 0], [255, 100, 255], [255, 240, 100],
    [255, 255, 255], [255, 255, 255], [255, 255, 255], [255, 255, 255], [255, 255, 255], [255, 255, 255],
];
/// mapBgPulseColors (5-bit): the current room's colour runs between these two.
const MAP_PULSE: [[i16; 3]; 2] = [[0, 80 / 8, 255 / 8], [0, 200 / 8, 140 / 8]];
/// Map_SetPaletteData's visited-room colour, RGBA5551 0x02BF (red 0, green 10, blue 31), as a PS1 colour.
const MAP_VISITED: u16 = 10 << 5 | 31 << 10;

/// The save prompt in the side page slot (`vram_map::side_page`).
const SAVE_PAGE: u8 = 3;

/// Each sector of a side page or floor map read straight to its place in VRAM (`pause_asset::side_rect`, `floor_rect`).
struct SlotSink {
    floor: bool,
}

#[inline(always)]
fn read_side(id: u32, floor: bool) -> Result<(), loader::LoadError> {
    // SAFETY: the scene is frozen. The portrait projects only outside the
    // synchronous page read and SlotSink only uploads the received sector.
    let sector = unsafe { crate::room::pause_sector() };
    loader::read_with_scratch(id, 1, &mut SlotSink { floor }, Some(sector), (0, u32::MAX))
}

impl loader::SectorSink for SlotSink {
    fn place(&mut self, _part: usize, _index: u32) -> Option<*mut u32> {
        None
    }

    #[optimize(size)]
    fn take(&mut self, _part: usize, index: u32, scratch: &[u32], bytes: usize) -> bool {
        let valid = bytes.saturating_sub(index as usize * 2048).min(2048);
        let rect = if self.floor { pause_asset::floor_rect(index) } else { pause_asset::side_rect(index, valid) };
        let Some([x, y, w, h]) = rect else { return false };
        let len = usize::from(w) * 2 * usize::from(h);
        if len > valid || len > scratch.len() * 4 {
            return false;
        }
        // SAFETY: `scratch` is a whole sector of words; `len` bytes of it are read.
        let pixels = unsafe { core::slice::from_raw_parts(scratch.as_ptr().cast::<u8>(), len) };
        vram_map::put_aligned(vram_map::MODAL, VramRect::new(x, y, w, h), pixels);
        true
    }
}

/// One textured quad of `texels` (width, height, bits) at VRAM `at` (halfword x, y), its palette at `clut`, drawn over `screen`
/// (x, y, width, height). The one way the pause draws a tile: inlined into the resident `Ui::quad` and the Pause image's pieces.
#[inline(always)]
fn sprite(at: (u16, u16), texels: (u16, u16, u16), clut: (u16, u16), screen: [i16; 4], colors: [(u8, u8, u8); 4]) {
    let (corners, uvs, material) = sprite_parts(at, texels, clut, screen);
    gpu::draw_quad_textured_gouraud_material(corners, uvs, colors, material);
}

/// `sprite`'s quad: screen corners, texels and material.
#[inline(always)]
fn sprite_parts(at: (u16, u16), texels: (u16, u16, u16), clut: (u16, u16), screen: [i16; 4]) -> ([(i16, i16); 4], [(u8, u8); 4], TextureMaterial) {
    let (vx, vy) = at;
    let (width, height, depth) = texels;
    let px = vx / 64 * 64;
    let py = vy / 256 * 256;
    let u = ((vx - px) * (16 / depth)) as u8;
    let v = (vy - py) as u8;
    let depth = match depth {
        4 => TextureDepth::Bit4,
        8 => TextureDepth::Bit8,
        _ => TextureDepth::Bit15,
    };
    let material = TextureMaterial::new(Clut::new(clut.0, clut.1).uv_word(), TexturePage::new(px, py, depth).uv_word(0));
    let [x, y, w, h] = screen;
    let (u1, v1) = (u.wrapping_add(width as u8 - 1), v.wrapping_add(height as u8 - 1));
    ([(x, y), (x + w, y), (x, y + h), (x + w, y + h)], [(u, v), (u1, v), (u, v1), (u1, v1)], material)
}

/// The SDK's brightness overlay one step either way (`psx_display::BrightnessOverlay`: a grey rectangle added to brighten,
/// subtracted to darken, 8 of 255 a step).
const ONE_UP: [u32; 4] = psx_display::BrightnessOverlay::new(psx_display::Brightness::new(1), psx_gpu::display::Resolution::R320X240).words();
const ONE_DOWN: [u32; 4] = psx_display::BrightnessOverlay::new(psx_display::Brightness::new(-1), psx_gpu::display::Resolution::R320X240).words();

/// `steps` of that overlay over `rect` (x, y, w, h, from the draw offset). Nothing at zero.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
fn shade(steps: i8, rect: [u16; 4]) {
    use psx_io::gpu::{wait_command_ready, write_command};
    if steps == 0 {
        return;
    }
    let [mode, colour, _, _] = if steps > 0 { ONE_UP } else { ONE_DOWN };
    let grey = u32::from(steps.unsigned_abs()) * (colour & 0xFF);
    for word in [mode, (colour & 0xFF00_0000) | grey * 0x0001_0101, u32::from(rect[0]) | (u32::from(rect[1]) << 16),
        u32::from(rect[2]) | (u32::from(rect[3]) << 16)] {
        wait_command_ready();
        write_command(word);
    }
}

/// The frozen frame's words: 320 x 240 RGB555 pixels, two to a word.
#[cfg(not(feature = "pausemem"))]
const FROZEN_WORDS: usize = 320 * 240 / 2;

/// Read `size` pixels at `at` back from VRAM into `words` (GP0 C0h, GPUREAD), two pixels a word, row by row.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
fn read_back(at: [u16; 2], size: [u16; 2], words: &mut [u32]) {
    use psx_io::gpu::{read_data, status, wait_command_ready, write_command};
    for word in [0xC000_0000, u32::from(at[0]) | (u32::from(at[1]) << 16), u32::from(size[0]) | (u32::from(size[1]) << 16)] {
        wait_command_ready();
        write_command(word);
    }
    for word in words.iter_mut().take(usize::from(size[0]) * usize::from(size[1]) / 2) {
        // GPUSTAT bit 27: ready to send VRAM to the CPU.
        while status().bits() & (1 << 27) == 0 {}
        *word = read_data();
    }
}

fn words_as_bytes(words: &[u32]) -> &[u8] {
    // SAFETY: a `u32` slice is a valid `u8` slice four times as long, at the same (stricter) alignment.
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4) }
}

// The box of pages (z_kaleido_scope.c KaleidoScope_DrawPages, KaleidoScope_SetView), in sixteenths of a unit. Each page is its 15
// background tiles, 240 x 160 units scaled by 0.78, R_PAUSE_DEPTH_OFFSET (93.55) from the centre on its side (pause.h PAUSE_*_X/Z),
// facing in. The camera looks at the centre from PAUSE_EYE_DIST (64) opposite the page shown; a page switch moves it in a straight
// line to the next page's eye in PAGE_SWITCH_NSTEPS (16) steps (sPageSwitchEyeDx/Dz). The original's 60 degree field of view puts
// the page shown at 247 x 165 pixels; the focal length here is 2% longer (202 for 208) so that it covers the 240 x 160 the page's
// icons are laid out for. Tiles are cut in four columns, so the PS1's affine texturing bends the side pages little.
const BOX_DEPTH: i32 = 1497;
const BOX_HALF_WIDTH: i32 = 1498;
const BOX_HALF_HEIGHT: i32 = 998;
const BOX_EYE: i32 = 1024;
const BOX_FOCAL: i32 = 202;
const BOX_NEAR: i32 = 192;
const BOX_COLUMNS: usize = 12;

// Per page, in `pause::Page` order (item, map, quest status, equipment); tables rather than `match`es, whose jump tables would hold
// this image's addresses in resident data.
/// pause.h PAUSE_*_X / PAUSE_*_Z: the side of the box a page is on.
const PAGE_SIDE: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
/// z_kaleido_scope.c sPageBgColorRed/Green/Blue: the colour at each of a page's four column edges (halved for the texture blend
/// where they are used).
/// The last row is the save prompt's.
const PAGE_COLOURS: [[[u8; 4]; 3]; 5] = [
    [[10, 70, 70, 10], [50, 100, 100, 50], [80, 130, 130, 80]],
    [[80, 140, 140, 80], [40, 60, 60, 40], [30, 60, 60, 30]],
    [[80, 120, 120, 80], [80, 120, 120, 80], [50, 70, 70, 50]],
    [[10, 90, 90, 10], [50, 100, 100, 50], [40, 60, 60, 40]],
    [[50, 110, 110, 50]; 3],
];

/// The pages' low copies in the art pack (`pause_asset::LOW_PAGE_FIRST`), by page: none for the item page, always in VRAM whole.
const LOW_TILE: [usize; 4] = [0, pause_asset::LOW_PAGE_FIRST + 2, pause_asset::LOW_PAGE_FIRST + 1, pause_asset::LOW_PAGE_FIRST];
/// 1.6 radians (the pages' 160 hundredths of pitch as the menu opens) in s16 binary angle.
const OPEN_PITCH: i32 = 16_689;

/// The pause camera of one frame (z_kaleido_scope.c KaleidoScope_SetView: the eye on the turn between two pages' eyes, looking at
/// the centre) and the pages' pitch about their bottom edges (Matrix_RotateX(-itemPagePitch / 100) with the pages hung from
/// their bottom edge as PAUSE_PAGES_Y_ORIGIN_1_LOWER puts them while the menu opens).
#[derive(Clone, Copy)]
struct BoxView {
    eye: [i32; 2],
    /// The camera's forward and right directions, Q12.
    forward: [i32; 2],
    right: [i32; 2],
    /// sin and cos of the pitch, Q12.
    pitch: (i32, i32),
    /// The page in front, and sin and cos of its turn about its middle towards the save prompt on its back (the prompt's own from
    /// half way, `prompt`).
    front: (i32, i32),
    flip: (i32, i32),
    prompt: bool,
}

impl BoxView {
    #[inline(always)]
    fn new(turn: (pause::Page, pause::Page, u8), pitch: u8, flip: u8) -> Self {
        let (from, to, step) = turn;
        let ((fx, fz), (tx, tz)) = (PAGE_SIDE[from as usize], PAGE_SIDE[to as usize]);
        let step = i32::from(step.min(16));
        let eye = [-BOX_EYE * (fx * (16 - step) + tx * step) / 16, -BOX_EYE * (fz * (16 - step) + tz * step) / 16];
        // The SDK root inline (`fixed::hypot` calls the resident out-of-line root): the Pause image has no Tree window slack.
        let distance = psx_math::int32::isqrt_i32(eye[0] * eye[0] + eye[1] * eye[1]).max(1);
        let forward = [-eye[0] * 4096 / distance, -eye[1] * 4096 / distance];
        let angle = (OPEN_PITCH * i32::from(pitch.min(16)) / 16) as i16;
        let prompt = flip >= 8;
        let over = (i16::from(flip) - if prompt { 16 } else { 0 }) * 0x800;
        Self {
            eye,
            forward,
            right: [-forward[1], forward[0]],
            pitch: (crate::fixed::sin(angle), crate::fixed::cos(angle)),
            front: (fx, fz),
            flip: (crate::fixed::sin(over), crate::fixed::cos(over)),
            prompt,
        }
    }

    /// The screen point of the point of the page on `side` (`PAGE_SIDE`) `along` right of its centre (facing it) and `up` above it,
    /// in sixteenths of a unit; `None` nearer than `BOX_NEAR`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn project(&self, side: (i32, i32), along: i32, up: i32) -> Option<(i16, i16)> {
        let (px, pz) = side;
        // Leaning back about the bottom edge: the height above that edge turns outward.
        let rise = up + BOX_HALF_HEIGHT;
        let (mut out, mut height) = ((rise * self.pitch.0) >> 12, ((rise * self.pitch.1) >> 12) - BOX_HALF_HEIGHT);
        if self.flip.0 != 0 && side == self.front {
            (out, height) = (-(up * self.flip.0) >> 12, (up * self.flip.1) >> 12);
        }
        let d = [(BOX_DEPTH + out) * px - pz * along - self.eye[0], (BOX_DEPTH + out) * pz + px * along - self.eye[1]];
        let depth = (d[0] * self.forward[0] + d[1] * self.forward[1]) >> 12;
        if depth < BOX_NEAR {
            return None;
        }
        let x = (d[0] * self.right[0] + d[1] * self.right[1]) >> 12;
        Some(((160 + x * BOX_FOCAL / depth).clamp(-1000, 1000) as i16, (120 - height * BOX_FOCAL / depth).clamp(-1000, 1000) as i16))
    }

    /// Screen point (x, y) of the 240 x 160 page layout (40..280 x 40..200 on the page shown) on the page on `side`.
    #[inline(always)]
    fn page_point(&self, side: (i32, i32), point: (i16, i16)) -> Option<(i16, i16)> {
        self.project(side, (i32::from(point.0) - 160) * BOX_HALF_WIDTH / 120, (120 - i32::from(point.1)) * BOX_HALF_HEIGHT / 80)
    }
}

/// While a page's icons are drawn on a face that is not the page shown upright (`Ui::draw`): the view and the page's side.
static mut ON_FACE: Option<(BoxView, (i32, i32))> = None;

/// A textured quad of the page being drawn: as given on the page shown, else carried onto its face (`ON_FACE`), whole or not at all.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
#[optimize(size)]
fn put(corners: [(i16, i16); 4], uvs: [(u8, u8); 4], colors: [(u8, u8, u8); 4], material: TextureMaterial) {
    let mut corners = corners;
    // SAFETY: single-threaded; set and cleared around the pages' icons in `Ui::draw`.
    if let Some((view, side)) = unsafe { ON_FACE } {
        for corner in corners.iter_mut() {
            let Some(point) = view.page_point(side, *corner) else { return };
            *corner = point;
        }
        if corners.iter().all(|c| c.0 < 0) || corners.iter().all(|c| c.0 > 320) {
            return;
        }
    }
    gpu::draw_quad_textured_gouraud_material(corners, uvs, colors, material);
}

/// The four pages as `view` shows them. A page's tiles are drawn blended, twice (its black interior is translucent: the scene at a
/// quarter, the original's 27%); `held` is the page in the side slot. A page whose full tiles are not in VRAM (the slot holds one of
/// the other three) is drawn from its low copy (`LOW_TILE`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
#[optimize(size)]
fn draw_box(view: &BoxView, held: Option<pause::Page>) {
    const ROWS: usize = 5;
    for page in [pause::Page::Items, pause::Page::Map, pause::Page::Quest, pause::Page::Equipment] {
        let side = PAGE_SIDE[page as usize];
        // Each column edge and row edge's screen point.
        let mut grid = [[None::<(i16, i16)>; ROWS + 1]; BOX_COLUMNS + 1];
        for (c, column) in grid.iter_mut().enumerate() {
            let along = -BOX_HALF_WIDTH + c as i32 * 2 * BOX_HALF_WIDTH / BOX_COLUMNS as i32;
            for (row, point) in column.iter_mut().enumerate() {
                *point = view.project(side, along, BOX_HALF_HEIGHT - row as i32 * 2 * BOX_HALF_HEIGHT / ROWS as i32);
            }
        }
        // The full tiles (the item page's, or the page in the slot) or the low copy.
        let prompt = view.prompt && side == view.front;
        let full = if prompt { if vram_map::side_page()[0] == SAVE_PAGE { Some(0) } else { None } } else if page == pause::Page::Items { Some(15) } else if held == Some(page) { Some(0) } else { None };
        let colours = &PAGE_COLOURS[if prompt { 4 } else { page as usize }];
        let colour_at = |c: usize| {
            let (t, f) = ((c / 4).min(2), (c - (c / 4).min(2) * 4) as u16);
            let mix = |edge: &[u8; 4]| ((u16::from(edge[t]) * (4 - f) + u16::from(edge[t + 1]) * f) / 8) as u8;
            (mix(&colours[0]), mix(&colours[1]), mix(&colours[2]))
        };
        for c in 0..BOX_COLUMNS {
            let colour = [colour_at(c), colour_at(c + 1)];
            let colours = [colour[0], colour[1], colour[0], colour[1]];
            for row in 0..ROWS {
                let (Some(a), Some(b), Some(d), Some(e)) = (grid[c][row], grid[c + 1][row], grid[c][row + 1], grid[c + 1][row + 1]) else { continue };
                let verts = [a, b, d, e];
                if verts.iter().all(|v| v.0 < 0) || verts.iter().all(|v| v.0 > 320) || verts.iter().all(|v| v.1 < 0) || verts.iter().all(|v| v.1 > 240) {
                    continue;
                }
                let part = (c % 4) as u8;
                let (index, u, u1, v, v1) = match full {
                    Some(base) => {
                        let index = base + (c / 4) * ROWS + row;
                        let Some((vx, vy)) = pause_asset::location(index) else { continue };
                        let (u0, v0) = (((vx % 64) * 4) as u8, (vy % 256) as u8);
                        (index, u0 + part * 20, if part == 3 { u0 + 79 } else { u0 + part * 20 + 20 }, v0, v0 + 31)
                    }
                    None => {
                        // Five texels a column, sixteen rows a tile row.
                        let index = LOW_TILE[page as usize];
                        let Some((vx, vy)) = pause_asset::location(index) else { continue };
                        let (u0, v0) = (((vx % 64) * 4) as u8 + c as u8 * 5, (vy % 256) as u8 + row as u8 * 16);
                        (index, u0, if c == BOX_COLUMNS - 1 { u0 + 4 } else { u0 + 5 }, v0, v0 + 15)
                    }
                };
                let (Some((vx, vy)), Some((cx, cy, _))) = (pause_asset::location(index), pause_asset::palette(index)) else { continue };
                let material = TextureMaterial::new(Clut::new(cx, cy).uv_word(), TexturePage::new(vx / 64 * 64, vy / 256 * 256, TextureDepth::Bit4).uv_word(0))
                    .with_blend_mode(psx_gpu::material::BlendMode::Average);
                for _ in 0..2 {
                    gpu::draw_quad_textured_gouraud_material(verts, [(u, v), (u1, v), (u, v1), (u1, v1)], colours, material);
                }
            }
        }
    }
}
