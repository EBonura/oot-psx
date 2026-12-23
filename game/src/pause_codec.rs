pub const FIRST_ID: u32 = 64;
pub const COUNT: usize = 47;
pub const JOINT_TABLE_ID: u32 = 111;
/// The pause art pack (Makefile `pack-assets`): read once per session at an area load, and again after game over or a cutscene
/// drew over the modal band.
pub const ART_ID: u32 = 148;
pub const JOINT_TABLE_BYTES: usize = 8 + 2 * 24 * 6;
pub const BANK_BYTES: usize = JOINT_TABLE_BYTES + 12 * 1024;
pub const MAX_SECTOR_BYTES: usize = 4096;

pub struct Texture<'a> {
    pub width: u16,
    pub height: u16,
    pub depth: u16,
    pub pixels: &'a [u8],
    pub palette: &'a [u8],
}

impl<'a> Texture<'a> {
    /// The first tile of `bytes` (a pack of them, back to back) and what follows it.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")] // only the mode image calls it (the art upload)
    pub fn split(bytes: &'a [u8]) -> Option<(Self, &'a [u8])> {
        if bytes.len() < 16 {
            return None;
        }
        let word = |o| usize::from(u16::from_le_bytes([bytes[o], bytes[o + 1]]));
        let n = word(6) * word(8);
        let len = 16 + match word(10) {
            4 => n / 2 + 32,
            8 => n + 512,
            16 => n * 2,
            _ => return None,
        };
        let (tile, rest) = (bytes.get(..len)?, bytes.get(len..)?);
        Some((Self::parse(tile)?, rest))
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")] // only the mode image calls it (pad room)
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 16 || &bytes[..4] != b"OPUI" {
            return None;
        }
        let word = |o| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
        if word(4) != 1 || word(12) != 0 || word(14) != 0 {
            return None;
        }
        let width = word(6);
        let height = word(8);
        let depth = word(10);
        if width == 0 || width > 152 || height == 0 || height > LOW_PAGE_SIZE.1 || width % 4 != 0 {
            return None;
        }
        let n = usize::from(width) * usize::from(height);
        let (pixel_len, palette_len) = match depth {
            4 => (n / 2, 32),
            8 => (n, 512),
            16 => (n * 2, 0),
            _ => return None,
        };
        if bytes.len() != 16 + pixel_len + palette_len
            || bytes.len().div_ceil(2048) * 2048 > MAX_SECTOR_BYTES
        {
            return None;
        }
        // IA8 tiles use transparent zero plus sixteen native intensity entries.
        // Remaining CLUT memory belongs to other resources and is never sampled.
        if depth == 8 && bytes[16..16 + pixel_len].iter().any(|index| *index > 16) {
            return None;
        }
        Some(Self {
            width,
            height,
            depth,
            pixels: &bytes[16..16 + pixel_len],
            palette: &bytes[16 + pixel_len..],
        })
    }
}

/// The page labels the item and equipment pages show beside their own: "To Map" (the item page's right edge, the quest page's
/// left) and "To Quest Status" (the map page's right edge, the equipment page's left). Tile indices 48 and 49 (47 is the names'
/// palette, `pause_ui::Ui::name_quad`); the art pack holds them after the 47 tiles of chunks 64..110.
pub const LABEL_TO_MAP: usize = 48;
pub const LABEL_TO_QUEST: usize = 49;
/// The equipment, quest status and map pages' backgrounds at a quarter of their width and half their height (tiles 50, 51 and 52,
/// in `pause::Page` order less the item page), for the side faces of the pause box (z_kaleido_scope.c draws all four pages):
/// the full pages have room in VRAM only for the item page and the one in the side slot (`SIDE_EQUIPMENT_ID`).
pub const LOW_PAGE_FIRST: usize = 50;
/// A low page's size in texels: three 20-texel columns of five 16-row tiles, the page's 3 x 5 tiles shrunk.
pub const LOW_PAGE_SIZE: (u16, u16) = (60, 80);
/// The pause's frame furniture (z_kaleido_scope.c KaleidoScope_DrawInfoPanel), 4-bit in the white ramp `FURNITURE_CLUT`: tile 53
/// the info panel's two halves side by side (gInfoPanelBgLeftTex, gInfoPanelBgRightTex, 72 x 24 each), tile 54 the page buttons
/// and the prompts' symbols and labels (`Furniture`).
pub const FURNITURE_PANEL: usize = 53;
pub const FURNITURE_PARTS: usize = 54;
/// The furniture's palette: index 0 clear, k white at k of 15 (the source's intensity nibble, as the HUD's button ramp).
pub const FURNITURE_CLUT: (u16, u16) = (672, 436);
/// The info panel's item names (item_name_static, English, 128 x 16 IA4, in `FURNITURE_CLUT`'s ramp), one tile each from 55, for
/// what the slice can own off the equipment page: Deku Stick, Deku Nut, Fairy Slingshot, Fairy Ocarina and Kokiri's Emerald.
pub const ITEM_NAMES_FIRST: usize = 55;
pub const ITEM_NAME_ITEMS: [u8; 5] = [0x00, 0x01, 0x06, 0x07, 0x6C];
/// The tiles of the art pack, in pack order: the 47 of chunks 64..110, then the two labels, the three low pages, the furniture and
/// the item names.
pub const PACK_TILES: usize = COUNT + 12;

/// Item `item`'s name tile (`ITEM_NAME_ITEMS`).
#[inline(always)]
pub fn item_name(item: u8) -> Option<usize> {
    Some(ITEM_NAMES_FIRST + ITEM_NAME_ITEMS.iter().position(|i| *i == item)?)
}

/// A piece of tile `FURNITURE_PARTS`: (u, v, width, height) in its texels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Furniture {
    /// gLButtonTex (the left page button, "Z" on the N64) and gRButtonTex, 24 x 32.
    LeftButton,
    RightButton,
    /// gABtnSymbolTex 24 x 16, gCBtnSymbolsTex 48 x 16: the prompts' button symbols.
    ASymbol,
    CSymbols,
    /// The direct scheme's three item prompts (`bind::DIRECT`: D-pad Left, Down, Right), 16 px each, one under the other.
    DirectSymbols,
    /// The English DO_ACTION_SAVE and DO_ACTION_DECIDE labels of do_action_static (48 x 16), the B and A labels while paused.
    Save,
    Decide,
}

impl Furniture {
    #[inline(always)]
    pub const fn rect(self) -> (u8, u8, u8, u8) {
        match self {
            Furniture::LeftButton => (0, 0, 24, 32),
            Furniture::RightButton => (24, 0, 24, 32),
            Furniture::ASymbol => (48, 0, 24, 16),
            Furniture::CSymbols => (0, 32, 48, 16),
            Furniture::DirectSymbols => (48, 16, 16, 48),
            Furniture::Save => (0, 48, 48, 16),
            Furniture::Decide => (0, 64, 48, 16),
        }
    }
}

/// The tile index at pack position `position`.
pub const fn pack_index(position: usize) -> usize {
    if position < COUNT {
        position
    } else {
        position + 1
    }
}

/// Validate the asset's expected native dimensions before any VRAM upload.
pub fn expected(index: usize) -> Option<(u16, u16, u16)> {
    match index {
        0..=29 => Some((80, 32, 4)),
        30..=41 => Some((32, 32, 16)),
        42 => Some((32, 32, 4)),
        43 => Some((32, 32, 8)),
        44 => Some((56, 16, 8)),
        45 | 46 => Some((128, 16, 8)),
        47..=49 | 55..=59 => Some((128, 16, 4)),
        50..=52 => Some((LOW_PAGE_SIZE.0, LOW_PAGE_SIZE.1, 4)),
        FURNITURE_PANEL => Some((144, 24, 4)),
        FURNITURE_PARTS => Some((72, 80, 4)),
        _ => None,
    }
}

/// Physical word rectangles: the equipment page's tiles, the icons and the small parts in the modal band (X 640..767, Y 256..495),
/// the item page's tiles in the pause's own column (X 896..959, Y 256..415, `vram_map::PAUSE_LO`), so neither page uploads anything.
pub fn location(index: usize) -> Option<(u16, u16)> {
    Some(match index {
        0..=14 => (640 + (index / 5) as u16 * 20, 256 + (index % 5) as u16 * 32),
        15..=29 => {
            let tile = index - 15;
            (896 + (tile / 5) as u16 * 20, 256 + (tile % 5) as u16 * 32)
        }
        30..=41 => {
            let icon = index - 30;
            (704 + (icon % 2) as u16 * 32, 256 + (icon / 2) as u16 * 32)
        }
        42 => (640, 416),
        43 => (648, 416),
        44 => (664, 416),
        45 => (672, 448),
        46 => (640, 464),
        47 => (640, 448),
        // Below the stash in the pause's own column (`vram_map::PAUSE_HI`).
        LABEL_TO_MAP => (896, 208),
        LABEL_TO_QUEST => (928, 208),
        // Between the names and the labels, side by side.
        50..=52 => (896 + (index - LOW_PAGE_FIRST) as u16 * (LOW_PAGE_SIZE.0 / 4), NAMES_END_Y),
        // Under the low pages, the width of the column; and right of the low pages, beside them.
        FURNITURE_PANEL => (896, NAMES_END_Y + LOW_PAGE_SIZE.1),
        FURNITURE_PARTS => (896 + 3 * (LOW_PAGE_SIZE.0 / 4), NAMES_END_Y),
        // The modal band's foot right of the "To Equipment" label, under the icons beside "To Select Item", and under the labels.
        55 => (704, 464),
        56 => (736, 464),
        57 => (736, 448),
        58 => (896, 224),
        59 => (928, 224),
        _ => return None,
    })
}

/// Where equipment name `index` (0..12, 128 x 16 4-bit, tile 47's palette) lives: two columns of 32 words in `vram_map::PAUSE_HI`.
pub const fn name_location(index: usize) -> (u16, u16) {
    (896 + (index % 2) as u16 * 32, (index / 2) as u16 * 16)
}
pub const NAME_COUNT: usize = 12;
/// The rows of `vram_map::PAUSE_HI` the names take (under the labels below them, the A button's strip, `hud.rs` `LABEL_STRIP`, has a corner).
pub const NAMES_END_Y: u16 = 96;


pub fn palette(index: usize) -> Option<(u16, u16, u16)> {
    match index {
        0..=29 | 50..=52 => Some((688, 434, 16)),
        42 | 47 => Some((672, 434, 16)),
        43..=46 => Some((672, 432, 32)),
        LABEL_TO_MAP | LABEL_TO_QUEST | FURNITURE_PANEL | FURNITURE_PARTS | 55..=59 => Some((FURNITURE_CLUT.0, FURNITURE_CLUT.1, 16)),
        _ => None,
    }
}

// The side pages. The art pack keeps the item and equipment pages in VRAM all session; the quest status and map pages have no room
// of their own there, so the one shown is read into the equipment page's place (its background tiles, `PANEL`, and the icons it
// draws besides the Kokiri Sword's, `EXTRA`), and the equipment page is read back into it when it is shown after one of them. Each
// chunk is VRAM rows, sector-aligned: ten sectors of 16 `PANEL` lines (1,920 bytes and padding), then `EXTRA` lines, 16 to a
// sector (the last one may be short). The 4-bit tiles use the item pages' palette (688, 434), the 8-bit ones the labels' (672, 432).

/// The equipment page as the art pack lays it out (tiles 0..14 and icons 32..41), read back after a quest or map page.
pub const SIDE_EQUIPMENT_ID: u32 = 152;
/// The quest status page (z_kaleido_collect.c): its background and the quest icons.
pub const SIDE_QUEST_ID: u32 = 153;
/// The Deku Tree's map page (z_kaleido_map.c KaleidoScope_DrawDungeonMap): its background, title, floor buttons and icons.
pub const SIDE_DEKU_MAP_ID: u32 = 154;
/// The Deku Tree's floor maps, floor slots 3..7 (3F, 2F, 1F, B1, B2): two 48 x 85 4-bit halves each, one sector a half.
pub const DEKU_FLOOR_MAP_FIRST_ID: u32 = 155;
/// The save prompt (z_kaleido_scope.c SAVE_TEXS): its background, its two messages, Yes and No, the cursor and "to Decide".
pub const SIDE_SAVE_ID: u32 = 277;
/// The save prompt's `EXTRA` lines in its chunk: 4-bit grey tiles (`SAVE_CLUT`), and the cursor in palette `SAVE_CURSOR_CLUT`.
pub const SAVE_EXTRA_LINES: u16 = 80;
/// Message `k`, 152 x 16: 0 "Would you like to save?", 1 the confirmation.
pub const fn save_message_location(k: u16) -> (u16, u16) {
    (704, 288 + k * 16)
}
/// Yes (0) and No (1), 48 x 16.
pub const fn save_choice_location(k: u16) -> (u16, u16) {
    (742 + k * 12, 288)
}
pub const TO_DECIDE_LOCATION: (u16, u16) = (742, 304);
pub const TO_DECIDE_WIDTH: u16 = 64;
pub const SAVE_CURSOR_LOCATION: (u16, u16) = (744, 320);
pub const SAVE_CLUT: (u16, u16) = (704, 320);
pub const SAVE_CURSOR_CLUT: (u16, u16) = (720, 320);
/// The first floor slot with a map in the Deku Tree (`sFloorID`: slots 0..2 are unused).
pub const DEKU_FIRST_FLOOR: u8 = 3;
/// The page's fifteen 80 x 32 background tiles, laid out as tiles 0..14 (x, y, width in halfwords, height).
pub const PANEL: [u16; 4] = [640, 256, 60, 160];
pub const PANEL_SECTORS: u32 = 10;
pub const PANEL_LINES_PER_SECTOR: u16 = 16;
/// The page's own icons: where the equipment page keeps icons 32..41.
pub const EXTRA: [u16; 4] = [704, 288, 64, 160];
pub const EXTRA_LINES_PER_SECTOR: u16 = 16;
/// The quest page's `EXTRA` lines in its chunk: six rows of two quest icons, the heart pieces and the song note beside them, and
/// the token digits and the grey ramp on the last 16 lines (all of the slot, as the equipment page's).
pub const QUEST_EXTRA_LINES: u16 = 160;
/// The map page's `EXTRA` lines in its chunk (the CLUT row `MAP_CLUT` stays below them).
pub const MAP_EXTRA_LINES: u16 = 128;

/// The VRAM rectangle (x, y, width, height) side page sector `sector` goes to, for a sector with `valid` bytes of the chunk.
pub const fn side_rect(sector: u32, valid: usize) -> Option<[u16; 4]> {
    if sector < PANEL_SECTORS {
        let y = PANEL[1] + sector as u16 * PANEL_LINES_PER_SECTOR;
        return Some([PANEL[0], y, PANEL[2], PANEL_LINES_PER_SECTOR]);
    }
    let first = (sector - PANEL_SECTORS) as u16 * EXTRA_LINES_PER_SECTOR;
    let line_bytes = EXTRA[2] as usize * 2;
    let lines = valid / line_bytes;
    let lines = if lines > EXTRA_LINES_PER_SECTOR as usize { EXTRA_LINES_PER_SECTOR } else { lines as u16 };
    if lines == 0 || first + lines > EXTRA[3] {
        return None;
    }
    Some([EXTRA[0], EXTRA[1] + first, EXTRA[2], lines])
}

/// Bytes of a side page sector that go to VRAM (a panel sector's padding does not).
pub const fn side_bytes(sector: u32) -> usize {
    if sector < PANEL_SECTORS {
        PANEL[2] as usize * 2 * PANEL_LINES_PER_SECTOR as usize
    } else {
        EXTRA[2] as usize * 2 * EXTRA_LINES_PER_SECTOR as usize
    }
}

/// Where floor map sector `sector` (0: the left half, 1: the right) goes: 12 halfwords (48 4-bit texels) by 85 lines.
pub const fn floor_rect(sector: u32) -> Option<[u16; 4]> {
    if sector > 1 {
        return None;
    }
    Some([EXTRA[0] + sector as u16 * 12, EXTRA[1], 12, 85])
}
/// Bytes of one floor map half.
pub const FLOOR_HALF_BYTES: usize = 48 * 85 / 2;

/// Quest icon `k` (z_kaleido_collect.c order: the six medallions, the three stones, the Stone of Agony, the Gerudo's Card, the Gold
/// Skulltula token), 24 x 24 at 16 bits: two to a row in `EXTRA`.
pub const fn quest_icon_location(k: usize) -> (u16, u16) {
    (EXTRA[0] + (k % 2) as u16 * 24, EXTRA[1] + (k / 2) as u16 * 24)
}
pub const QUEST_ICONS: usize = 12;
/// The song note (gSongNoteTex, 16 x 24), 4-bit in the grey ramp.
pub const NOTE_LOCATION: (u16, u16) = (764, 288);
/// The 16 entries of the quest page's 4-bit grey tiles (the note, the heart pieces, the token digits): 0 clear, k the intensity
/// k of 15 (a source texel's intensity 0 and 1 share entry 1). On the page's last lines, beside the digits.
pub const RAMP_CLUT: (u16, u16) = (736, 432);
/// The three heart piece images gHeartPieceIcon1Tex..3Tex (48 x 48 IA8, 4-bit here: 12 halfwords wide), stacked beside the quest
/// icons; image `n` is the one for n + 1 pieces (z_kaleido_collect.c KaleidoScope_DrawQuestStatus: ITEM_HEART_PIECE_2 - 1 + count).
pub const fn heart_piece_location(n: usize) -> (u16, u16) {
    (752, EXTRA[1] + n as u16 * 48)
}
pub const HEART_PIECES: usize = 3;
/// The ten token digits (gCounterDigit0Tex.., 8 x 16 I8, 4-bit here), side by side: digit `d` is 2 halfwords on from the first.
pub const DIGITS_LOCATION: (u16, u16) = (704, 432);
/// The dungeon items boss key, compass, map (24 x 24 at 16 bits).
pub const fn dungeon_item_location(i: usize) -> (u16, u16) {
    (728, EXTRA[1] + i as u16 * 24)
}
/// Link's head and the boss skull of the dungeon map (16 x 16 at 16 bits).
pub const LINK_HEAD_LOCATION: (u16, u16) = (752, 288);
pub const SKULL_LOCATION: (u16, u16) = (752, 304);
/// Floor button `k` of the dungeon (24 x 16 at 8 bits): k = floor slot - the first slot with a floor, or `BLANK_FLOOR_BUTTON`
/// (gDungeonMapBlankFloorButtonTex, drawn for the slots with no floor once the map is owned).
pub const fn floor_button_location(k: usize) -> (u16, u16) {
    (752, 320 + k as u16 * 16)
}
/// The Deku Tree's floors (slots 3..7).
pub const DEKU_FLOORS: usize = 5;
pub const BLANK_FLOOR_BUTTON: usize = DEKU_FLOORS;
/// The compass's marks (z_lmap_mark.c sMapMarkInfoTable): the chest icon (gMapChestIconTex, 8 x 8 at 16 bits) and the boss icon
/// (gMapBossIconTex, 8 x 8 IA8) below the title.
pub const MAP_CHEST_LOCATION: (u16, u16) = (704, 392);
pub const MAP_BOSS_LOCATION: (u16, u16) = (712, 392);
/// The dungeon's title (96 x 16 at 8 bits).
pub const DUNGEON_TITLE_LOCATION: (u16, u16) = (704, 376);
/// The floor map's 16-entry palette, made at run time from the rooms Link has been in (Map_SetFloorPalettesData).
pub const MAP_CLUT: (u16, u16) = (704, 440);
/// The palette of the 8-bit intensity tiles (uploaded with tiles 43..46).
const GREY8: (u16, u16) = (672, 432);

// The world map page (z_kaleido_map.c KaleidoScope_DrawWorldMap), one chunk per overworld area the port reaches: `PANEL` holds the map
// page's background with the area's own pieces in the part the world map image covers (page texels 12..228 x 22..150, never seen:
// the image is drawn over it), `EXTRA` the image itself, 4-bit in 6 x 4 blocks of 36 x 32 texels with a palette each, the palettes
// below it.

/// The world map chunk of `WORLD_MAP_AREAS[k]` is `WORLD_MAP_FIRST_ID + k`.
pub const WORLD_MAP_FIRST_ID: u32 = 121;
/// The world map areas (`WORLD_MAP_AREA_*`) with a chunk: Kokiri Forest, Hyrule Field, the Lost Woods.
pub const WORLD_MAP_AREAS: [u8; 3] = [4, 0, 10];
/// gWorldMapImageTex's size, and the blocks it is cut into (each its own 16-colour palette).
pub const WORLD_IMAGE_SIZE: (u16, u16) = (216, 128);
pub const WORLD_BLOCK: (u16, u16) = (36, 32);
pub const WORLD_BLOCKS: (u16, u16) = (WORLD_IMAGE_SIZE.0 / WORLD_BLOCK.0, WORLD_IMAGE_SIZE.1 / WORLD_BLOCK.1);
/// Where the image sits on the page (screen x, y of its top left on the page shown: page units -108, 58).
pub const WORLD_IMAGE_AT: (i16, i16) = (52, 62);
/// Block `k`'s palette (row-major blocks, four palettes to a line under the image).
pub const fn world_block_clut(k: usize) -> (u16, u16) {
    (EXTRA[0] + (k % 4) as u16 * 16, EXTRA[1] + WORLD_IMAGE_SIZE.1 + (k / 4) as u16)
}
/// The palettes of the area's 4-bit pieces: the grey ramp (as `RAMP_CLUT`), the CURRENT POSITION title's (clear, black at half,
/// black) and the two the points' colours are written into each frame (the pulsing one, the steady one).
pub const WORLD_RAMP_CLUT: (u16, u16) = (EXTRA[0], EXTRA[1] + WORLD_IMAGE_SIZE.1 + 6);
pub const WORLD_SHADOW_CLUT: (u16, u16) = (EXTRA[0] + 16, EXTRA[1] + WORLD_IMAGE_SIZE.1 + 6);
pub const WORLD_DOT_CLUTS: [(u16, u16); 2] = [(EXTRA[0] + 32, EXTRA[1] + WORLD_IMAGE_SIZE.1 + 6), (EXTRA[0] + 48, EXTRA[1] + WORLD_IMAGE_SIZE.1 + 6)];
/// The world map chunk's `EXTRA` lines: the image, its palettes and the pieces' palettes.
pub const WORLD_EXTRA_LINES: u16 = WORLD_IMAGE_SIZE.1 + 7;
/// The area's pieces in the covered part of `PANEL` (4-bit): its box (up to 96 x 59, gWorldMapAreaBox*Tex), its name (80 x 32,
/// map_name_static's second texture), the CURRENT POSITION title (64 x 8) and the point (gWorldMapDotTex, 8 x 8).
pub const AREA_BOX_LOCATION: (u16, u16) = (644, 288);
pub const AREA_NAME_LOCATION: (u16, u16) = (670, 288);
pub const CURRENT_POSITION_LOCATION: (u16, u16) = (670, 320);
pub const WORLD_DOT_LOCATION: (u16, u16) = (686, 320);
/// The part of `PANEL` the image covers with a two-texel margin (x, y, halfwords, lines): the pieces stay inside it.
pub const WORLD_COVERED: [u16; 4] = [644, 288, 52, 96];

/// z_kaleido_map.c areaBoxPosX, areaBoxPosY, areaBoxWidths, areaBoxHeights of `WORLD_MAP_AREAS` (page units, the box's top left).
pub const AREA_BOXES: [(i16, i16, u8, u8); 3] = [(49, 7, 48, 38), (-41, 30, 96, 59), (50, 2, 16, 16)];

/// A piece of a side page, or one corner of the cursor (tile 42's quarters), as `pause_ui` draws it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    /// Quest icon `k` (`quest_icon_location`).
    QuestIcon(u8),
    Note,
    /// Heart piece image `n` (`heart_piece_location`).
    HeartPiece(u8),
    /// Token counter digit `d` (0..9).
    Digit(u8),
    /// The compass's chest and boss marks on a dungeon map.
    MapChest,
    MapBoss,
    /// Dungeon item 0 boss key, 1 compass, 2 map.
    DungeonItem(u8),
    LinkHead,
    Skull,
    /// Floor button `k` (`floor_button_location`).
    FloorButton(u8),
    Title,
    /// Half 0 (left) or 1 of the shown floor's map.
    FloorMap(u8),
    /// Cursor corner 0 top left, 1 top right, 2 bottom left, 3 bottom right.
    Corner(u8),
    /// Block `k` of the world map image (row-major, `WORLD_BLOCKS`).
    WorldBlock(u8),
    /// The area's box, `(width, height)` in texels (z_kaleido_map.c areaBoxWidths, areaBoxHeights).
    AreaBox(u8, u8),
    AreaName,
    CurrentPosition,
    /// A world map point in palette `k` of `WORLD_DOT_CLUTS`.
    WorldDot(u8),
    /// The save prompt's message (`save_message_location`), choice, cursor and "to Decide".
    SaveMessage(u8),
    SaveChoice(u8),
    SaveCursor,
    ToDecide,
}

/// A tile's VRAM place (x, y), its texels (width, height, bits) and its palette (x, y; unused at 16 bits).
pub type Tile = ((u16, u16), (u16, u16, u16), (u16, u16));

impl Side {
    /// Its `Tile`. Always inlined: callers name the piece, so the match folds away (`pause_ui::Ui::side_quad`).
    #[inline(always)]
    pub const fn tile(self) -> Tile {
        match self {
            Side::QuestIcon(k) => (quest_icon_location(k as usize), (24, 24, 16), (0, 0)),
            Side::Note => (NOTE_LOCATION, (16, 24, 4), RAMP_CLUT),
            Side::HeartPiece(n) => (heart_piece_location(n as usize), (48, 48, 4), RAMP_CLUT),
            Side::Digit(d) => ((DIGITS_LOCATION.0 + d as u16 * 2, DIGITS_LOCATION.1), (8, 16, 4), RAMP_CLUT),
            Side::MapChest => (MAP_CHEST_LOCATION, (8, 8, 16), (0, 0)),
            Side::MapBoss => (MAP_BOSS_LOCATION, (8, 8, 8), GREY8),
            Side::DungeonItem(i) => (dungeon_item_location(i as usize), (24, 24, 16), (0, 0)),
            Side::LinkHead => (LINK_HEAD_LOCATION, (16, 16, 16), (0, 0)),
            Side::Skull => (SKULL_LOCATION, (16, 16, 16), (0, 0)),
            Side::FloorButton(k) => (floor_button_location(k as usize), (24, 16, 8), GREY8),
            Side::Title => (DUNGEON_TITLE_LOCATION, (96, 16, 8), GREY8),
            Side::FloorMap(half) => ((EXTRA[0] + half as u16 * 12, EXTRA[1]), (48, 85, 4), MAP_CLUT),
            Side::Corner(c) => ((640 + (c & 1) as u16 * 4, 416 + (c >> 1) as u16 * 16), (16, 16, 4), (672, 434)),
            Side::WorldBlock(k) => (
                (EXTRA[0] + (k as u16 % WORLD_BLOCKS.0) * (WORLD_BLOCK.0 / 4), EXTRA[1] + (k as u16 / WORLD_BLOCKS.0) * WORLD_BLOCK.1),
                (WORLD_BLOCK.0, WORLD_BLOCK.1, 4),
                world_block_clut(k as usize),
            ),
            Side::AreaBox(w, h) => (AREA_BOX_LOCATION, (w as u16, h as u16, 4), WORLD_RAMP_CLUT),
            Side::AreaName => (AREA_NAME_LOCATION, (80, 32, 4), WORLD_RAMP_CLUT),
            Side::CurrentPosition => (CURRENT_POSITION_LOCATION, (64, 8, 4), WORLD_SHADOW_CLUT),
            Side::SaveMessage(k) => (save_message_location(k as u16), (152, 16, 4), SAVE_CLUT),
            Side::SaveChoice(k) => (save_choice_location(k as u16), (48, 16, 4), SAVE_CLUT),
            Side::SaveCursor => (SAVE_CURSOR_LOCATION, (48, 48, 4), SAVE_CURSOR_CLUT),
            Side::ToDecide => (TO_DECIDE_LOCATION, (TO_DECIDE_WIDTH, 16, 4), SAVE_CLUT),
            Side::WorldDot(k) => (WORLD_DOT_LOCATION, (8, 8, 4), WORLD_DOT_CLUTS[k as usize & 1]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_vram_layout_has_disjoint_uploads_and_bounded_texture_reads() {
        let mut rectangles = Vec::new();
        for index in (0..PACK_TILES).map(pack_index) {
            let (w, h, depth) = expected(index).unwrap();
            let (x, y) = location(index).unwrap();
            let words = w / (16 / depth);
            let modal = x >= 640 && x + words <= 768 && y >= 256 && y + h <= 480;
            let own = x >= 896 && x + words <= 960 && y >= 256 && y + h <= 416;
            let high = x >= 896 && x + words <= 960 && y + h <= 240;
            let label = index == LABEL_TO_MAP || index == LABEL_TO_QUEST || (50..=52).contains(&index)
                || index == FURNITURE_PANEL || index == FURNITURE_PARTS || index == 58 || index == 59;
            assert!(label == high, "label {index} outside the pause column");
            assert!(label || (modal != (15..30).contains(&index) && (modal || own)), "tile {index} outside its band");
            let u = (x % 64) * (16 / depth);
            let v = y % 256;
            assert!(u + w <= 256 && v + h <= 256, "page crossing {index}");
            rectangles.push((x, y, words, h));
        }
        // Shared palettes are uploaded once conceptually; all users agree.
        rectangles.extend([(688, 434, 16, 1), (672, 434, 16, 1), (672, 432, 32, 1), (FURNITURE_CLUT.0, FURNITURE_CLUT.1, 16, 1)]);
        // Every furniture piece lies inside its tile.
        for piece in [Furniture::LeftButton, Furniture::RightButton, Furniture::ASymbol, Furniture::CSymbols, Furniture::Save,
            Furniture::Decide, Furniture::DirectSymbols] {
            let (u, v, w, h) = piece.rect();
            let (tw, th, _) = expected(FURNITURE_PARTS).unwrap();
            assert!(u16::from(u) + u16::from(w) <= tw && u16::from(v) + u16::from(h) <= th, "{piece:?}");
        }
        for index in 0..NAME_COUNT {
            let (x, y) = name_location(index);
            assert!(x >= 896 && x + 32 <= 960 && y + 16 <= NAMES_END_Y);
            rectangles.push((x, y, 32, 16));
        }
        for (i, a) in rectangles.iter().enumerate() {
            for b in rectangles.iter().skip(i + 1) {
                assert!(
                    !(a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3),
                    "overlap {a:?} {b:?}"
                );
            }
        }
    }

    fn overlaps(a: [u16; 4], b: [u16; 4]) -> bool {
        a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
    }

    #[test]
    fn the_side_page_slot_is_exactly_what_only_the_equipment_page_draws() {
        // The panel is tiles 0..14, the extra rows are icons 32..41: a side page overwrites nothing another page or the HUD draws.
        let tile = |index: usize| {
            let (w, h, depth) = expected(index).unwrap();
            let (x, y) = location(index).unwrap();
            [x, y, w / (16 / depth), h]
        };
        for index in (0..PACK_TILES).map(pack_index) {
            let inside = |slot: [u16; 4], r: [u16; 4]| r[0] >= slot[0] && r[0] + r[2] <= slot[0] + slot[2]
                && r[1] >= slot[1] && r[1] + r[3] <= slot[1] + slot[3];
            let equipment_only = (0..15).contains(&index) || (32..42).contains(&index);
            let covered = overlaps(PANEL, tile(index)) || overlaps(EXTRA, tile(index));
            assert_eq!(covered, equipment_only, "tile {index}");
            if equipment_only {
                assert!(inside(PANEL, tile(index)) || inside(EXTRA, tile(index)), "tile {index} only partly in the slot");
            }
        }
        for clut in [(688u16, 434u16, 16u16), (672, 434, 16), (672, 432, 32)] {
            assert!(!overlaps(EXTRA, [clut.0, clut.1, clut.2, 1]) && !overlaps(PANEL, [clut.0, clut.1, clut.2, 1]));
        }
        // Every sector of a full chunk lands in the slot, in order, with no gap.
        let mut next = [PANEL[1], EXTRA[1]];
        for sector in 0..PANEL_SECTORS + 10 {
            let r = side_rect(sector, 2048).unwrap();
            let part = usize::from(sector >= PANEL_SECTORS);
            assert_eq!(r[1], next[part]);
            next[part] += r[3];
            assert_eq!(usize::from(r[2]) * 2 * usize::from(r[3]), side_bytes(sector));
        }
        assert_eq!(next, [PANEL[1] + PANEL[3], EXTRA[1] + EXTRA[3]]);
        assert!(side_rect(PANEL_SECTORS + 10, 2048).is_none());
        assert_eq!(side_rect(PANEL_SECTORS + 1, 256), Some([EXTRA[0], EXTRA[1] + 16, EXTRA[2], 2]));
    }

    #[test]
    fn the_side_pages_own_icons_fit_their_rows_without_overlap() {
        let mut quest = vec![
            [NOTE_LOCATION.0, NOTE_LOCATION.1, 4, 24],
            [DIGITS_LOCATION.0, DIGITS_LOCATION.1, 32, 16],
            [RAMP_CLUT.0, RAMP_CLUT.1, 16, 1],
        ];
        for n in 0..HEART_PIECES {
            let (x, y) = heart_piece_location(n);
            quest.push([x, y, 12, 48]);
        }
        for k in 0..QUEST_ICONS {
            let (x, y) = quest_icon_location(k);
            quest.push([x, y, 24, 24]);
        }
        let mut map = vec![
            [LINK_HEAD_LOCATION.0, LINK_HEAD_LOCATION.1, 16, 16],
            [SKULL_LOCATION.0, SKULL_LOCATION.1, 16, 16],
            [DUNGEON_TITLE_LOCATION.0, DUNGEON_TITLE_LOCATION.1, 48, 16],
            [MAP_CHEST_LOCATION.0, MAP_CHEST_LOCATION.1, 8, 8],
            [MAP_BOSS_LOCATION.0, MAP_BOSS_LOCATION.1, 4, 8],
            floor_rect(0).unwrap(),
            floor_rect(1).unwrap(),
        ];
        for i in 0..3 {
            let (x, y) = dungeon_item_location(i);
            map.push([x, y, 24, 24]);
        }
        for k in 0..=BLANK_FLOOR_BUTTON {
            let (x, y) = floor_button_location(k);
            map.push([x, y, 12, 16]);
        }
        let mut prompt = vec![
            [TO_DECIDE_LOCATION.0, TO_DECIDE_LOCATION.1, TO_DECIDE_WIDTH / 4, 16],
            [SAVE_CURSOR_LOCATION.0, SAVE_CURSOR_LOCATION.1, 12, 48],
            [SAVE_CLUT.0, SAVE_CLUT.1, 16, 1],
            [SAVE_CURSOR_CLUT.0, SAVE_CURSOR_CLUT.1, 16, 1],
        ];
        for k in 0..2 {
            let ((x, y), (cx, cy)) = (save_message_location(k), save_choice_location(k));
            prompt.extend([[x, y, 38, 16], [cx, cy, 12, 16]]);
        }
        for (set, lines) in [(&quest, QUEST_EXTRA_LINES), (&map, MAP_EXTRA_LINES), (&prompt, SAVE_EXTRA_LINES)] {
            for (i, a) in set.iter().enumerate() {
                assert!(a[0] >= EXTRA[0] && a[0] + a[2] <= EXTRA[0] + EXTRA[2], "{a:?}");
                assert!(a[1] >= EXTRA[1] && a[1] + a[3] <= EXTRA[1] + lines, "{a:?}");
                // A texture page holds 64 halfwords by 256 lines: no icon crosses one.
                assert!((a[0] % 64) + a[2] <= 64 && (a[1] % 256) + a[3] <= 256, "{a:?}");
                for b in set.iter().skip(i + 1) {
                    assert!(!overlaps(*a, *b), "{a:?} {b:?}");
                }
            }
        }
        // The pieces `pause_ui` draws are the ones laid out above, and the corners are the quarters of the cursor tile.
        assert_eq!(Side::Note.tile().0, NOTE_LOCATION);
        assert_eq!(Side::Digit(9).tile().0, (DIGITS_LOCATION.0 + 18, DIGITS_LOCATION.1));
        assert_eq!(Side::HeartPiece(2).tile().0, heart_piece_location(2));
        assert_eq!(Side::MapBoss.tile().2, (palette(43).unwrap().0, palette(43).unwrap().1));
        assert_eq!(Side::FloorMap(1).tile().0, (floor_rect(1).unwrap()[0], floor_rect(1).unwrap()[1]));
        assert_eq!(Side::Corner(0).tile().0, location(42).unwrap());
        assert_eq!(Side::Corner(3).tile().0, (location(42).unwrap().0 + 4, location(42).unwrap().1 + 16));
        assert_eq!(Side::Corner(0).tile().2, (palette(42).unwrap().0, palette(42).unwrap().1));
        assert_eq!(Side::Title.tile().2, (palette(43).unwrap().0, palette(43).unwrap().1));
        // The floor map's palette is below the map page's rows and inside the slot.
        assert!(MAP_CLUT.1 >= EXTRA[1] + MAP_EXTRA_LINES && MAP_CLUT.1 < EXTRA[1] + EXTRA[3] && MAP_CLUT.0 % 16 == 0);
        assert_eq!(FLOOR_HALF_BYTES, 12 * 2 * 85);
        assert!(floor_rect(2).is_none());
    }

    #[test]
    fn the_world_map_pieces_fit_the_slot_without_overlap() {
        assert_eq!(WORLD_BLOCKS.0 * WORLD_BLOCK.0, WORLD_IMAGE_SIZE.0);
        assert_eq!(WORLD_BLOCKS.1 * WORLD_BLOCK.1, WORLD_IMAGE_SIZE.1);
        assert_eq!(WORLD_BLOCK.0 % 4, 0, "a block starts on a halfword");
        let blocks = usize::from(WORLD_BLOCKS.0 * WORLD_BLOCKS.1);
        let mut extra = vec![[EXTRA[0], EXTRA[1], WORLD_IMAGE_SIZE.0 / 4, WORLD_IMAGE_SIZE.1]];
        for k in 0..blocks {
            let (x, y) = world_block_clut(k);
            extra.push([x, y, 16, 1]);
            let ((bx, by), _, clut) = Side::WorldBlock(k as u8).tile();
            assert_eq!(clut, (x, y));
            assert!(bx + WORLD_BLOCK.0 / 4 <= EXTRA[0] + WORLD_IMAGE_SIZE.0 / 4 && by + WORLD_BLOCK.1 <= EXTRA[1] + WORLD_IMAGE_SIZE.1);
        }
        for clut in [WORLD_RAMP_CLUT, WORLD_SHADOW_CLUT, WORLD_DOT_CLUTS[0], WORLD_DOT_CLUTS[1]] {
            assert_eq!(clut.0 % 16, 0);
            extra.push([clut.0, clut.1, 16, 1]);
        }
        let panel = [
            [AREA_BOX_LOCATION.0, AREA_BOX_LOCATION.1, 96 / 4, 59],
            [AREA_NAME_LOCATION.0, AREA_NAME_LOCATION.1, 80 / 4, 32],
            [CURRENT_POSITION_LOCATION.0, CURRENT_POSITION_LOCATION.1, 64 / 4, 8],
            [WORLD_DOT_LOCATION.0, WORLD_DOT_LOCATION.1, 2, 8],
        ];
        let inside = |slot: [u16; 4], r: [u16; 4]| r[0] >= slot[0] && r[0] + r[2] <= slot[0] + slot[2] && r[1] >= slot[1] && r[1] + r[3] <= slot[1] + slot[3];
        for (set, slot) in [(&extra[..], [EXTRA[0], EXTRA[1], EXTRA[2], WORLD_EXTRA_LINES]), (&panel[..], WORLD_COVERED)] {
            for (i, a) in set.iter().enumerate() {
                assert!(inside(slot, *a), "{a:?}");
                assert!((a[0] % 64) + a[2] <= 64 && (a[1] % 256) + a[3] <= 256, "{a:?}");
                for b in set.iter().skip(i + 1) {
                    assert!(!overlaps(*a, *b), "{a:?} {b:?}");
                }
            }
        }
        // The covered part is under the image (page texels 12..228 x 22..150, `PANEL` is the page's 240 x 160 at 4 bits).
        let (px, py) = ((WORLD_COVERED[0] - PANEL[0]) * 4, WORLD_COVERED[1] - PANEL[1]);
        assert!(px >= 12 + 2 && px + WORLD_COVERED[2] * 4 <= 228 - 2 && py >= 22 + 2 && py + WORLD_COVERED[3] <= 150 - 2);
        // The extra lines are whole sectors' worth but the last, and leave the floor map's palette row alone.
        assert!(side_rect(PANEL_SECTORS + u32::from(WORLD_EXTRA_LINES / EXTRA_LINES_PER_SECTOR), usize::from(WORLD_EXTRA_LINES % EXTRA_LINES_PER_SECTOR) * 128).is_some());
    }

    #[test]
    fn malformed_stream_tile_cannot_escape_upload_or_arena_bounds() {
        let mut b = vec![0; 16 + 80 * 32 / 2 + 32];
        b[..4].copy_from_slice(b"OPUI");
        for (offset, value) in [(4, 1u16), (6, 80), (8, 32), (10, 4)] {
            b[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        assert!(Texture::parse(&b).is_some());
        b.push(0);
        assert!(Texture::parse(&b).is_none());
        b.pop();
        b[12] = 1;
        assert!(Texture::parse(&b).is_none());
        b[12] = 0;
        b[8] = 33;
        assert!(Texture::parse(&b).is_none());
    }
}

/// Native gameplay_keep arrays: each has 24 Vec3s, including root translation.
pub fn joint_tables(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() != BANK_BYTES || &bytes[..4] != b"OPJP" || bytes[4..8] != [2, 0, 24, 0] {
        return None;
    }
    Some(&bytes[8..JOINT_TABLE_BYTES])
}

/// The twelve 1 KB equipment-name strips of chunk 111's bank, at the end of the art pack.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")] // only the mode image calls it (the art upload)
pub fn names(bytes: &[u8]) -> Option<&[u8]> {
    joint_tables(bytes)?;
    bytes.get(JOINT_TABLE_BYTES..)
}
