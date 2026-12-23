//! Native equipment selection contracts used by the pause equipment page.

use crate::save::SaveContext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Age {
    Adult = 0,
    Child = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EquipmentSlot {
    pub row: u8,
    pub value: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EquipResult {
    Equipped,
    Unowned,
    WrongAge,
    Invalid,
    Unsupported,
}

impl EquipmentSlot {
    pub const fn valid(self) -> bool {
        self.row < 4 && self.value >= 1 && self.value <= 3
    }

    pub fn owned(self, save: &SaveContext) -> bool {
        self.valid() && save.inventory.owned_equipment & (1 << (self.row * 4 + self.value - 1)) != 0
    }

    pub fn allowed(self, age: Age) -> bool {
        // z_kaleido_scope.c776 gEquipAgeReqs: Hylian shield and basic clothing
        // accept either age; Kokiri sword/Deku shield are child-only.
        // Masks over `owned`'s bits, not a `match`: one on the row became a jump table, which this image cannot use.
        const ADULT: u16 = 0x7766;
        const CHILD: u16 = 0x1131;
        let mask = if age == Age::Child { CHILD } else { ADULT };
        self.valid() && mask & (1 << (self.row * 4 + self.value - 1)) != 0
    }

    pub const fn item(self) -> Option<u8> {
        if self.valid() {
            Some(0x3b + self.row * 3 + self.value - 1)
        } else {
            None
        }
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    #[optimize(size)]
    pub fn equip(self, save: &mut SaveContext, age: Age) -> EquipResult {
        if !self.valid() {
            return EquipResult::Invalid;
        }
        if !self.owned(save) {
            return EquipResult::Unowned;
        }
        if !self.allowed(age) {
            return EquipResult::WrongAge;
        }
        // The giant knife variants also require swordHealth/bgsFlag. They are
        // outside this child equipment slice and must not become a generic B item.
        if self.row == 0 && self.value == 3 {
            return EquipResult::Unsupported;
        }
        // Inventory_ChangeEquipment z_inventory.c284 replaces one nibble.
        let shift = self.row * 4;
        save.equipment.current =
            (save.equipment.current & !(0xf << shift)) | (u16::from(self.value) << shift);
        if self.row == 0 {
            // z_kaleido_equipment.c554: sword changes the B item and clears
            // the full infTable[0x1d] word, not merely the new-save bit.
            save.equipment.button_items[0] = self.item().unwrap();
            for bit in 0..16 {
                let _ = save.set_info(0x1d0 + bit, false);
            }
        }
        EquipResult::Equipped
    }
}

/// The pause menu's resident `NA_SE_SY_*` sounds.
const SFX_CURSOR: u16 = 0x4809;
const SFX_WIN_OPEN: u16 = 0x4800;
const SFX_WIN_CLOSE: u16 = 0x4801;
const SFX_WIN_SCROLL_LEFT: u16 = 0x4825;
const SFX_WIN_SCROLL_RIGHT: u16 = 0x4826;
const SFX_ERROR: u16 = 0x4806;
const SFX_DECIDE: u16 = 0x4808;

/// The four pages, numbered as `PauseContext.pageIndex` (PAUSE_ITEM, PAUSE_MAP, PAUSE_QUEST, PAUSE_EQUIP).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Page {
    Items = 0,
    Map = 1,
    Quest = 2,
    Equipment = 3,
}

impl Page {
    /// z_kaleido_scope.c sPageSwitchNextPageIndex: R (or the stick past the right edge) turns to the page on the right.
    pub const fn next(self, left: bool) -> Self {
        match (self, left) {
            (Page::Items, false) | (Page::Quest, true) => Page::Map,
            (Page::Map, false) | (Page::Equipment, true) => Page::Quest,
            (Page::Quest, false) | (Page::Items, true) => Page::Equipment,
            (Page::Equipment, false) | (Page::Map, true) => Page::Items,
        }
    }
}

/// The quest status page's cursor points (z_kaleido_collect.c, QuestItem order).
pub mod quest {
    pub const MEDALLION_FOREST: u8 = 0;
    pub const SONG_MINUET: u8 = 6;
    pub const SONG_LULLABY: u8 = 12;
    pub const SONG_SARIA: u8 = 14;
    pub const SONG_TIME: u8 = 16;
    pub const KOKIRI_EMERALD: u8 = 18;
    pub const STONE_OF_AGONY: u8 = 21;
    pub const SKULL_TOKEN: u8 = 23;
    pub const HEART_PIECE: u8 = 24;
    pub const POINTS: usize = 25;
    /// No point that way: the cursor stays.
    pub const NONE: i8 = -1;
    /// The edge: the cursor goes to the page arrow on that side.
    pub const TO_RIGHT: i8 = -2;
    pub const TO_LEFT: i8 = -3;
    /// sCursorPointLinks: each point's {up, down, left, right}.
    pub const LINKS: [[i8; 4]; POINTS] = [
        [5, 1, 5, TO_RIGHT],
        [0, 2, 2, TO_RIGHT],
        [NONE, 19, 3, 1],
        [4, 2, 17, 2],
        [5, 3, 24, 5],
        [NONE, NONE, 4, 0],
        [12, NONE, TO_LEFT, 7],
        [13, NONE, 6, 8],
        [14, NONE, 7, 9],
        [15, NONE, 8, 10],
        [16, NONE, 9, 11],
        [17, NONE, 10, 18],
        [23, 6, TO_LEFT, 13],
        [23, 7, 12, 14],
        [23, 8, 13, 15],
        [24, 9, 14, 16],
        [24, 10, 15, 17],
        [24, 11, 16, 3],
        [2, NONE, 11, 19],
        [2, NONE, 18, 20],
        [2, NONE, 19, TO_RIGHT],
        [NONE, 23, TO_LEFT, 22],
        [NONE, 23, 21, 24],
        [21, 12, TO_LEFT, 24],
        [NONE, 16, 22, 4],
    ];
}

/// Where the pause opened, for the map page (z_map_exp.c Map_Update: the floor from Link's height, the room).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Area {
    /// Outside a dungeon: the world map page.
    World,
    /// Inside the Deku Tree (map index 0): Link's room and floor, and the scene's chest flags (a chest opened this visit is not in
    /// the save until the scene is left, and the compass does not mark it).
    DekuTree { room: u8, floor: u8, chest: u32 },
    /// Gohma's lair: the boss floor of the Deku Tree's map (sBossFloor).
    DekuLair,
}

/// The world map's points (z_kaleido_scope.c KaleidoScope_Update, PAUSE_STATE_INIT's worldMapPoints).
pub mod world_map {
    use crate::save::SaveContext;
    /// WORLD_MAP_POINT_*.
    pub const POINTS: usize = 12;
    pub const HYRULE_FIELD: u8 = 6;
    pub const LOST_WOODS: u8 = 9;
    pub const KOKIRI_FOREST: u8 = 10;
    /// WORLD_MAP_POINT_STATE_*.
    pub const HIDE: u8 = 0;
    pub const SHOW: u8 = 1;
    pub const HIGHLIGHT: u8 = 2;
    /// sVtxPageMapWorldQuadsX/Y of the points (page units: x right of the centre, y up from it, the 8 x 8 quad's top left).
    pub const AT: [(i16, i16); POINTS] =
        [(-93, 31), (-67, 27), (-56, 15), (-33, -49), (-10, 8), (1, 38), (14, 7), (24, 47), (35, 30), (58, 1), (74, -9), (89, 25)];
    /// QUEST_SONG_SARIA.
    const SONG_SARIA: u32 = 14;

    /// Each point's state for this save, as far as the port's save reaches: the conditions on Kokiri Forest, the Lost Woods and
    /// Hyrule Field (every other point waits on events and items the port does not have, and stays hidden). A regular visit reveals
    /// the Lost Woods before the later event and quest-item overrides (KaleidoScope_Update).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    pub fn points(save: &SaveContext) -> [u8; POINTS] {
        let event = |flag: u16| save.event_check(flag).unwrap_or(false);
        let mut points = [HIDE; POINTS];
        if event(0x09) {
            points[usize::from(HYRULE_FIELD)] = SHOW;
        }
        if save.visited_woods() {
            points[usize::from(LOST_WOODS)] = SHOW;
        }
        if event(0x0F) {
            points[usize::from(LOST_WOODS)] = HIGHLIGHT;
        }
        if save.inventory.quest_items & (1 << SONG_SARIA) != 0 || event(0x48) {
            points[usize::from(LOST_WOODS)] = SHOW;
        }
        let mut kokiri = HIGHLIGHT;
        if event(0x09) {
            kokiri = SHOW;
        }
        if event(0x6E) {
            kokiri = HIGHLIGHT;
        }
        if event(0x0F) {
            kokiri = SHOW;
        }
        points[usize::from(KOKIRI_FOREST)] = kokiri;
        points
    }
}

/// The Deku Tree's rows of z_map_data.c (map index 0).
pub mod deku_map {
    /// sFloorCoordY[0], whole units: Link is on the first floor slot whose height is below him.
    pub const FLOOR_Y: [i16; 8] = [9999, 9999, 9999, 760, 360, -40, -1000, -2000];
    /// sBossFloor[0]: the lair is on B2.
    pub const BOSS_FLOOR: u8 = 7;
    /// sFloorID[0] != 0: the slots with a floor (3F, 2F, 1F, B1, B2).
    pub const FIRST_FLOOR: u8 = 3;
    /// sRoomPalette[0]: each room's palette index in the floor maps.
    pub const ROOM_PALETTE: [u8; 11] = [10, 1, 2, 10, 4, 5, 6, 7, 8, 10, 11];
    /// sPaletteRoom[0]: the rooms drawn on each floor slot (255: none), sMaxPaletteCount[0] = 6.
    pub const FLOOR_ROOMS: [[u8; 6]; 8] = [
        [255; 6],
        [255; 6],
        [255; 6],
        [0, 10, 255, 255, 255, 255],
        [0, 1, 2, 255, 255, 255],
        [0, 255, 255, 255, 255, 255],
        [3, 4, 5, 6, 7, 8],
        [9, 255, 255, 255, 255, 255],
    ];
    /// sSkullFloorIconY[0]: the boss skull's height beside the floor buttons (page units, up from the centre).
    pub const SKULL_Y: i16 = -47;

    /// z_lmap_mark_data.c gPauseMapMarkDataTable[0] (Deku Tree map 0..4, one per floor map): the compass's marks as (floor map, chest
    /// flag, x, y), a chest flag of `BOSS` marking the boss; x and y are in page units from (-36, 21).
    pub const MARKS: [(u8, u8, i16, i16); 7] = [
        (0, 2, 40, -33),
        (0, 6, 49, -42),
        (1, 1, 48, -63),
        (1, 5, 52, -68),
        (2, 3, 84, -39),
        (3, 4, 77, -26),
        (4, BOSS, 55, 0),
    ];
    pub const BOSS: u8 = 255;
    /// Where the marks' page units start on the screen (Matrix_Translate(-36, 21) from the page's centre), x right and y down.
    pub const MARK_ORIGIN: (i16, i16) = (124, 99);

    /// Map_Update compares the unrounded player height strictly above each threshold.
    pub fn floor_at_q8(y: i32) -> u8 {
        let mut floor = 0;
        while floor < 8 && y <= i32::from(FLOOR_Y[floor]) << 8 {
            floor += 1;
        }
        floor.min(7) as u8
    }

    /// A single room can span several floors. Record each one even without
    /// the map item, while the HUD is disabled, and before the first pause.
    #[inline(always)]
    pub fn visit(save: &mut super::SaveContext, room: u8, y: i32) {
        save.visit_map(0, room, floor_at_q8(y));
    }
}

/// Dungeon item bits of `Inventory::dungeon_items` (DUNGEON_BOSS_KEY, DUNGEON_COMPASS, DUNGEON_MAP).
pub const DUNGEON_COMPASS: u8 = 1;
pub const DUNGEON_MAP: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Phase {
    Off,
    Opening,
    Main,
    Switching,
    Equipped,
    Closing,
    Resume,
    /// PAUSE_STATE_SAVE_PROMPT: the page turns over to the save prompt (APPEARING), which waits for a choice, then shows that it saved.
    Flipping,
    Choice,
    Saved,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cursor {
    Grid { x: u8, y: u8 },
    Left,
    Right,
}

#[derive(Default, Clone, Copy)]
struct Repeat {
    sign: i8,
    timer: i8,
}

impl Repeat {
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    fn update(&mut self, axis: i16) -> i8 {
        let sign = if axis < -30 {
            -1
        } else if axis > 30 {
            1
        } else {
            0
        };
        if sign == 0 {
            self.sign = 0;
            return 0;
        }
        if self.sign != sign {
            self.sign = sign;
            self.timer = 10;
            return sign;
        }
        self.timer -= 1;
        if self.timer < 0 {
            self.timer = 2;
            sign
        } else {
            0
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Input {
    pub start: bool,
    pub confirm: bool,
    pub left_page: bool,
    pub right_page: bool,
    pub stick_x: i16,
    pub stick_y: i16,
    /// C-left, C-down and C-right pressed this tick (bits 0..2).
    pub c_press: u8,
    /// SELECT pressed this tick: opens and closes the brightness row.
    pub select: bool,
    /// B pressed this tick.
    pub cancel: bool,
}

/// WREG(89) and WREG(88) (z_construct.c): the name shows for 40 ticks of every 71.
pub const NAME_SHOWN: u8 = 40;
pub const NAME_CYCLE: u8 = 70;

/// The item page is the original's six columns of four rows (24 inventory slots).
pub const ITEM_COLUMNS: u8 = 6;

pub struct Pause {
    pub phase: Phase,
    pub page: Page,
    pub cursor: Cursor,
    pub ticks: u32,
    /// nameDisplayTimer: the info panel shows the name while under `NAME_SHOWN`, else the prompt.
    pub name_timer: u8,
    remaining: u8,
    target: Page,
    remembered: (u8, u8),
    repeat_x: Repeat,
    repeat_y: Repeat,
    page_input_timer: i8,
    /// SELECT has the brightness row open: the stick steps it instead of the cursor.
    pub edit_brightness: bool,
    /// The step the stick asked for this tick (-1, 0 or 1), taken by the mode code that owns the setting.
    pub brightness_step: i8,
    /// The row was closed: the mode code writes the setting to the card once.
    pub brightness_commit: bool,
    /// Where the pause opened (the map page's dungeon, Link's room and height).
    pub area: Area,
    /// Link's floor slot (VREG(30)), from `area` when the pause opens.
    pub link_floor: u8,
    /// dungeonMapSlot: the map page's shown floor, as a cursor point (floor slot + 3).
    pub map_slot: u8,
    /// The rooms and floors of the map are marked visited on the first tick after `open`.
    visit_pending: bool,
    /// promptChoice: No.
    pub prompt_no: bool,
    /// The front face is the save prompt, until the menu has closed.
    pub prompted: bool,
    /// Yes was chosen: the mode code writes the file and answers with [`Pause::save_result`].
    pub save_request: bool,
    /// The file was written, or could not be (the choice is asked again).
    pub saved: bool,
    pub save_failed: bool,
    /// gSaveContext.worldMapArea, the scene header's (`scene_table` `map_area`): the world map's box and name.
    pub world_area: u8,
}

impl Pause {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Off,
            page: Page::Items,
            cursor: Cursor::Grid { x: 0, y: 0 },
            ticks: 0,
            name_timer: 0,
            remaining: 0,
            target: Page::Items,
            remembered: (1, 0),
            repeat_x: Repeat { sign: 0, timer: 0 },
            repeat_y: Repeat { sign: 0, timer: 0 },
            page_input_timer: -1,
            edit_brightness: false,
            brightness_step: 0,
            brightness_commit: false,
            area: Area::World,
            link_floor: 0,
            map_slot: 3,
            visit_pending: false,
            prompt_no: false,
            prompted: false,
            save_request: false,
            saved: false,
            save_failed: false,
            world_area: 4,
        }
    }

    pub fn owns_input(&self) -> bool {
        self.phase != Phase::Off
    }

    /// Start pressed in `area`.
    pub fn open(&mut self, area: Area) {
        self.phase = Phase::Opening;
        self.remaining = 16; // Native page rotation advances alongside 8 pitch updates.
        self.repeat_x = Repeat::default();
        self.repeat_y = Repeat::default();
        self.page_input_timer = -1;
        self.area = area;
        self.visit_pending = true;
        (self.prompted, self.saved, self.save_failed) = (false, false, false);
    }

    /// How far the front page has turned over to the save prompt, in sixteenths (promptPitch, from -314 to -628).
    pub fn flip(&self) -> u8 {
        if self.phase == Phase::Flipping {
            16 - self.remaining
        } else {
            u8::from(self.prompted) * 16
        }
    }

    /// R_KALEIDO_PROMPT_CURSOR_ALPHA: between 100 and 255, about 20 ticks each way.
    pub fn prompt_alpha(&self) -> i16 {
        let step = (self.ticks % 40) as i16;
        100 + 155 * step.min(40 - step) / 20
    }

    /// The file [`Pause::save_request`] asked for was written, or not: then the prompt stays.
    pub fn save_result(&mut self, saved: bool) {
        (self.saved, self.save_failed) = (saved, !saved);
        if !saved {
            self.phase = Phase::Choice;
        }
    }

    /// The menu starts to close: func_800F64E0(0), NA_SE_SY_WIN_CLOSE.
    fn close(&mut self) {
        Self::sound(SFX_WIN_CLOSE);
        self.phase = Phase::Closing;
        self.remaining = 8;
    }

    /// The map page shows a dungeon map (KaleidoScope_DrawDungeonMap) rather than the world map.
    pub fn in_dungeon(&self) -> bool {
        self.area != Area::World
    }

    /// The page switch under way (KaleidoScope_SwitchPage): the page it leaves, the one it turns to and the steps taken of the 16
    /// (PAGE_SWITCH_NSTEPS) the pause camera takes between them.
    pub fn turn(&self) -> Option<(Page, Page, u8)> {
        (self.phase == Phase::Switching).then(|| (self.page, self.target, 16 - self.remaining))
    }

    /// How far the pages lean back from upright, in sixteenths of the original's 160 (z_kaleido_scope.c itemPagePitch and the
    /// others, in hundredths of a radian): from 16 down to 0 as the menu opens (PAUSE_STATE_OPENING_1, eight steps of 20 on the
    /// N64, sixteen here as the page turn's), back up as it closes (PAUSE_STATE_CLOSING).
    pub fn pitch(&self) -> u8 {
        if self.phase == Phase::Opening {
            self.remaining
        } else if self.phase == Phase::Closing {
            16 - 2 * self.remaining.min(8)
        } else if self.phase == Phase::Resume {
            16
        } else {
            0
        }
    }

    /// PAUSE_STATE_INIT for the map page (z_kaleido_scope.c KaleidoScope_Update): Link's floor, the map shown at it, the cursor on
    /// its button; and Map_Update / Map_InitRoomData's marks of the room and floor Link is in.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    fn enter_area(&mut self, save: &mut SaveContext) {
        self.visit_pending = false;
        self.link_floor = match self.area {
            Area::World => {
                // z_kaleido_setup.c: cursorPoint[PAUSE_WORLD_MAP] = 10, Kokiri Forest, whatever the area.
                if self.page == Page::Map {
                    self.cursor = Cursor::Grid { x: world_map::KOKIRI_FOREST, y: 0 };
                }
                return;
            }
            Area::DekuTree { room, floor, .. } => {
                save.visit_map(0, room, floor);
                floor
            }
            Area::DekuLair => deku_map::BOSS_FLOOR,
        };
        self.map_slot = self.link_floor + 3;
        if self.page == Page::Map {
            self.cursor = Cursor::Grid { x: 0, y: self.map_slot };
        }
    }

    /// One update of the quest status page's cursor (z_kaleido_collect.c KaleidoScope_DrawQuestStatus, its input half; every point
    /// takes the cursor, KaleidoScope_UpdateQuestStatusPoint). Songs are not played back here.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn move_quest(&mut self, dx: i8, dy: i8) {
        match self.cursor {
            Cursor::Grid { x: previous, .. } => {
                let links = quest::LINKS[usize::from(previous).min(quest::POINTS - 1)];
                let mut point = previous;
                if dx != 0 {
                    match links[if dx < 0 { 2 } else { 3 }] {
                        quest::TO_LEFT => self.cursor = Cursor::Left,
                        quest::TO_RIGHT => self.cursor = Cursor::Right,
                        next if next >= 0 => point = next as u8,
                        _ => {}
                    }
                }
                // The vertical move starts from the point the tick began on, as the original's.
                if dy != 0 {
                    let next = links[if dy < 0 { 1 } else { 0 }];
                    if next >= 0 {
                        point = next as u8;
                    }
                }
                if let Cursor::Grid { .. } = self.cursor {
                    self.cursor = Cursor::Grid { x: point, y: 0 };
                }
            }
            Cursor::Left if dx > 0 => self.cursor = Cursor::Grid { x: quest::STONE_OF_AGONY, y: 0 },
            Cursor::Right if dx < 0 => self.cursor = Cursor::Grid { x: quest::MEDALLION_FOREST, y: 0 },
            _ => {}
        }
    }

    /// One update of the map page's cursor in a dungeon (z_kaleido_map.c KaleidoScope_DrawDungeonMap, its input half): `x` 1 is the
    /// dungeon items column (points 0..2), 0 the floor buttons (points 3..10, whose map is then shown). Outside a dungeon the world
    /// map's points are not there yet: the stick crosses the page from one edge to the other.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn move_map(&mut self, save: &SaveContext, dx: i8, dy: i8) {
        let dungeon_items = save.inventory.dungeon_items[0];
        let has = |i: u8| dungeon_items & (1 << i) != 0;
        let (_, floors) = save.map_visits(0);
        let floor_shown = |i: u8| floors & (1 << i) != 0 || (has(DUNGEON_MAP) && i >= deku_map::FIRST_FLOOR);
        // The first owned dungeon item from the top, or none (the cursor then goes on to the right edge).
        let first_item = || (0..3).find(|i| has(*i));
        if !self.in_dungeon() {
            // KaleidoScope_DrawWorldMap's input half: the stick steps along the points in their order, skipping the hidden ones, and off
            // the first or last to the page's edge; from an edge onto the nearest shown point.
            let shown = world_map::points(save);
            let step = |from: i8, by: i8| {
                let mut point = from;
                loop {
                    point += by;
                    if !(0..world_map::POINTS as i8).contains(&point) {
                        return None;
                    }
                    if shown[point as usize] != world_map::HIDE {
                        return Some(point as u8);
                    }
                }
            };
            let edge = |by: i8| if by > 0 { Cursor::Right } else { Cursor::Left };
            match self.cursor {
                Cursor::Grid { x, .. } if dx != 0 => {
                    let by = dx.signum();
                    self.cursor = step(x as i8, by).map_or(edge(by), |x| Cursor::Grid { x, y: 0 });
                }
                Cursor::Left if dx > 0 => self.cursor = step(-1, 1).map_or(Cursor::Right, |x| Cursor::Grid { x, y: 0 }),
                Cursor::Right if dx < 0 => self.cursor = step(world_map::POINTS as i8, -1).map_or(Cursor::Left, |x| Cursor::Grid { x, y: 0 }),
                _ => {}
            }
            return;
        }
        match self.cursor {
            Cursor::Grid { x: column, y: mut point } => {
                if dx > 0 {
                    if column != 0 {
                        self.cursor = Cursor::Right;
                        return;
                    }
                    match first_item() {
                        Some(item) => point = item,
                        None => {
                            self.cursor = Cursor::Right;
                            return;
                        }
                    }
                    self.cursor = Cursor::Grid { x: 1, y: point };
                } else if dx < 0 {
                    if column == 0 {
                        self.cursor = Cursor::Left;
                        return;
                    }
                    point = self.map_slot;
                    self.cursor = Cursor::Grid { x: 0, y: point };
                }
                let Cursor::Grid { x: column, .. } = self.cursor else { return };
                if point < 3 {
                    if dy > 0 {
                        if let Some(i) = (0..point).rev().find(|i| has(*i)) {
                            point = i;
                        }
                    } else if dy < 0 {
                        if let Some(i) = (point + 1..3).find(|i| has(*i)) {
                            point = i;
                        }
                    }
                } else {
                    // The original's downward search runs to slot 10 of an 8-slot row: past slot 7 it finds nothing.
                    if dy > 0 && point >= 4 {
                        if let Some(i) = (0..point - 3).rev().find(|i| floor_shown(*i)) {
                            point = i + 3;
                        }
                    } else if dy < 0 && point < 10 {
                        if let Some(i) = (point - 2..8).find(|i| floor_shown(*i)) {
                            point = i + 3;
                        }
                    }
                    self.map_slot = point;
                }
                self.cursor = Cursor::Grid { x: column, y: point };
            }
            Cursor::Left if dx > 0 => self.cursor = Cursor::Grid { x: 0, y: self.map_slot },
            Cursor::Right if dx < 0 => {
                self.cursor = match first_item() {
                    Some(item) => Cursor::Grid { x: 1, y: item },
                    None => Cursor::Grid { x: 0, y: self.map_slot },
                };
            }
            _ => {}
        }
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")] // the Pause image is its one caller
    #[optimize(size)]
    fn available(page: Page, save: &SaveContext, x: u8, y: u8) -> bool {
        if page == Page::Items {
            return x < ITEM_COLUMNS && save.inventory.items.get(usize::from(y * ITEM_COLUMNS + x)).is_some_and(|item| *item != crate::save::ITEM_NONE);
        }
        if x != 0 {
            return EquipmentSlot { row: y, value: x }.owned(save);
        }
        // Native equipment column zero: bullet bag, bomb bag, strength, scale.
        let shift = [14, 3, 6, 9][usize::from(y)];
        (save.inventory.upgrades >> shift) & 7 != 0
    }

    /// The rightmost grid column of the page being shown.
    fn last_column(&self) -> u8 {
        if self.page == Page::Items { ITEM_COLUMNS - 1 } else { 3 }
    }

    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_pause.text")]
    #[optimize(size)]
    fn enter_grid(&mut self, save: &SaveContext, from_left: bool) {
        let last = self.last_column();
        for column in 0..=last {
            let x = if from_left { column } else { last - column };
            for y in 0..4 {
                if Self::available(self.page, save, x, y) {
                    self.cursor = Cursor::Grid { x, y };
                    self.remembered = (x, y);
                    return;
                }
            }
        }
        self.cursor = if from_left {
            Cursor::Right
        } else {
            Cursor::Left
        };
    }

    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    #[optimize(size)]
    fn move_grid(&mut self, save: &SaveContext, dx: i8, dy: i8) {
        match self.cursor {
            Cursor::Left if dx > 0 => self.enter_grid(save, true),
            Cursor::Right if dx < 0 => self.enter_grid(save, false),
            Cursor::Grid { x, y } => {
                let (mut nx, mut ny) = (x, y);
                if dx != 0 {
                    loop {
                        if (dx < 0 && nx > 0) || (dx > 0 && nx < self.last_column()) {
                            nx = (nx as i8 + dx) as u8;
                            if Self::available(self.page, save, nx, ny) {
                                break;
                            }
                        } else {
                            nx = x;
                            ny = (ny + 1) % 4;
                            if ny == y {
                                self.cursor = if dx < 0 { Cursor::Left } else { Cursor::Right };
                                return;
                            }
                        }
                    }
                }
                if dy != 0 {
                    let before = ny;
                    loop {
                        // Native positive stick Y moves upward, without wrapping.
                        if (dy > 0 && ny == 0) || (dy < 0 && ny == 3) {
                            ny = before;
                            break;
                        }
                        ny = (ny as i8 - dy) as u8;
                        if Self::available(self.page, save, nx, ny) {
                            break;
                        }
                    }
                }
                self.cursor = Cursor::Grid { x: nx, y: ny };
                self.remembered = (nx, ny);
            }
            _ => {}
        }
    }

    /// A pause menu sound (the console's resident set; the host checks share this file).
    #[inline(always)]
    fn sound(id: u16) {
        #[cfg(target_arch = "mips")]
        crate::sfx::play_id(id);
        #[cfg(not(target_arch = "mips"))]
        let _ = id;
    }

    /// KaleidoScope_SetupPageSwitch: the page on that side, the cursor arriving at its near edge.
    #[optimize(size)]
    fn switch(&mut self, left: bool) {
        self.target = self.page.next(left);
        self.phase = Phase::Switching;
        self.remaining = 16;
        self.cursor = if left { Cursor::Right } else { Cursor::Left };
        self.page_input_timer = -1;
    }

    /// One original update tick. True means gameplay timing must be rebased.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    #[optimize(size)]
    pub fn update(&mut self, input: Input, save: &mut SaveContext, age: Age) -> bool {
        let shown = (self.page, self.cursor);
        let rebase = self.step(input, save, age);
        // KaleidoScope_UpdateNamePanel: the info panel's name, then its prompt, NAME_SHOWN of NAME_CYCLE ticks, counted on the
        // item page and off the equipment page's upgrade column, again from zero whenever the cursor moves.
        let counted = self.page == Page::Items || self.page == Page::Equipment && !matches!(self.cursor, Cursor::Grid { x: 0, .. });
        self.name_timer = if self.phase == Phase::Main && shown == (self.page, self.cursor) && counted && self.name_timer < NAME_CYCLE {
            self.name_timer + 1
        } else {
            0
        };
        rebase
    }

    #[inline(always)]
    fn step(&mut self, input: Input, save: &mut SaveContext, age: Age) -> bool {
        if !self.owns_input() {
            return false;
        }
        self.ticks = self.ticks.wrapping_add(1);
        // func_800F64E0(1) as KaleidoSetup opens the menu: NA_SE_SY_WIN_OPEN.
        if self.phase == Phase::Opening && self.remaining == 16 {
            Self::sound(SFX_WIN_OPEN);
        }
        if self.visit_pending {
            self.enter_area(save);
        }
        match self.phase {
            Phase::Opening | Phase::Switching | Phase::Equipped | Phase::Flipping => {
                self.remaining -= 1;
                if self.remaining == 0 {
                    if self.phase == Phase::Switching {
                        self.page = self.target;
                    }
                    self.prompted = self.phase == Phase::Flipping;
                    self.phase = if self.prompted { Phase::Choice } else { Phase::Main };
                }
            }
            Phase::Closing => {
                if self.remaining > 0 {
                    self.remaining -= 1;
                } else {
                    self.phase = Phase::Resume;
                }
            }
            Phase::Choice => {
                if input.confirm && !self.prompt_no {
                    self.phase = Phase::Saved;
                    self.remaining = 90; // sDelayTimer
                    self.save_request = true;
                } else if input.confirm || input.start || input.cancel {
                    self.close();
                }
            }
            Phase::Saved => {
                self.remaining -= 1;
                if self.remaining == 0 || input.confirm || input.start || input.cancel {
                    self.close();
                }
            }
            Phase::Resume => {
                self.phase = Phase::Off;
                return true;
            }
            Phase::Main => {
                if input.start {
                    self.close();
                }
                if input.cancel && !input.start {
                    Self::sound(SFX_DECIDE);
                    self.phase = Phase::Flipping;
                    self.remaining = 16;
                    self.prompt_no = false;
                }
                if self.phase != Phase::Main {
                    self.brightness_commit |= core::mem::take(&mut self.edit_brightness);
                    return false;
                }
                if input.select {
                    self.edit_brightness = !self.edit_brightness;
                    self.brightness_commit |= !self.edit_brightness;
                    return false;
                }
                if self.edit_brightness {
                    self.brightness_step = self.repeat_x.update(input.stick_x);
                    return false;
                }
                // Native page toggles use raw adjusted X before cursor repeat.
                let outward = matches!(self.cursor, Cursor::Left) && input.stick_x < -30
                    || matches!(self.cursor, Cursor::Right) && input.stick_x > 30;
                let mut left = input.left_page;
                let mut right = input.right_page;
                if outward {
                    self.page_input_timer = self.page_input_timer.saturating_add(1).min(10);
                    if self.page_input_timer == 0 || self.page_input_timer >= 10 {
                        left |= matches!(self.cursor, Cursor::Left);
                        right |= matches!(self.cursor, Cursor::Right);
                    }
                } else {
                    self.page_input_timer = -1;
                }
                if left || right {
                    self.switch(left && !right);
                    // KaleidoScope_SetupPageSwitch: NA_SE_SY_WIN_SCROLL_LEFT / _RIGHT as the page turns.
                    if self.phase == Phase::Switching {
                        Self::sound(if left && !right { SFX_WIN_SCROLL_LEFT } else { SFX_WIN_SCROLL_RIGHT });
                    }
                }
                if self.phase != Phase::Main {
                    return false;
                }
                let before = self.cursor;
                let dx = self.repeat_x.update(input.stick_x);
                let dy = self.repeat_y.update(input.stick_y);
                if self.page == Page::Items {
                    // An empty page (or a cursor on an emptied slot) reaches a side, as the original's traversal does.
                    if let Cursor::Grid { x, y } = self.cursor {
                        if !Self::available(Page::Items, save, x, y) {
                            self.enter_grid(save, true);
                        }
                    }
                    self.move_grid(save, dx, dy);
                    if input.c_press & 7 != 0 {
                        if let Cursor::Grid { x, y } = self.cursor {
                            let slot = usize::from(y * ITEM_COLUMNS + x);
                            let held = save.inventory.items.get(slot).copied();
                            if let Some(item) = crate::c_items::item_of_slot(slot).filter(|item| held == Some(*item)) {
                                let c = (input.c_press & 7).trailing_zeros() as usize;
                                let (items, slots) = (&mut save.equipment.button_items, &mut save.equipment.c_button_slots);
                                crate::c_items::assign(items, slots, c, item);
                                // KaleidoScope_UpdateItemCursor: NA_SE_SY_DECIDE as the item goes on the C button.
                                Self::sound(SFX_DECIDE);
                            }
                        }
                    }
                }
                if self.page == Page::Quest {
                    self.move_quest(dx, dy);
                }
                if self.page == Page::Map {
                    self.move_map(save, dx, dy);
                }
                if self.page == Page::Equipment {
                    self.move_grid(save, dx, dy);
                    if input.confirm {
                        if let Cursor::Grid { x, y } = self.cursor {
                            let result = EquipmentSlot { row: y, value: x }.equip(save, age);
                            if result == EquipResult::Equipped {
                                self.phase = Phase::Equipped;
                                self.remaining = 10;
                                // KaleidoScope_DrawEquipment: NA_SE_SY_DECIDE as the equipment is put on.
                                Self::sound(SFX_DECIDE);
                            } else if result == EquipResult::WrongAge {
                                Self::sound(SFX_ERROR);
                            }
                        }
                    }
                }
                if (dx != 0 || dy != 0) && self.cursor != before {
                    // The page arrows use MoveCursorToSpecialPos (DECIDE).
                    // Re-entering a page and ordinary grid moves use CURSOR.
                    Self::sound(if matches!(self.cursor, Cursor::Grid { .. }) { SFX_CURSOR } else { SFX_DECIDE });
                }
            }
            Phase::Off => {}
        }
        // KaleidoScope_UpdatePrompt runs in DrawPages after confirmation,
        // including the first frame the choice becomes visible.
        if self.phase == Phase::Choice {
            if (!self.prompt_no && input.stick_x >= 30) || (self.prompt_no && input.stick_x <= -30) {
                self.prompt_no = !self.prompt_no;
                Self::sound(SFX_CURSOR);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_page(save: &mut SaveContext, items: bool) -> Pause {
        let mut pause = Pause::new();
        pause.open(Area::World);
        for _ in 0..16 {
            pause.update(Input::default(), save, Age::Child);
        }
        if !items {
            pause.page = Page::Equipment;
        }
        pause
    }

    #[test]
    fn the_item_page_finds_the_first_item_and_a_c_press_assigns_it() {
        let mut save = SaveContext::new_game();
        save.inventory.items[0] = 0x00; // Deku Stick
        save.inventory.items[1] = 0x01; // Deku Nut
        save.inventory.items[6] = 0x06; // Slingshot
        let mut pause = open_page(&mut save, true);
        // The cursor starts on the first owned slot.
        pause.update(Input::default(), &mut save, Age::Child);
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 0 });
        // C-down puts the stick on the middle button.
        pause.update(Input { c_press: 2, ..Input::default() }, &mut save, Age::Child);
        assert_eq!(save.equipment.button_items, [0xff, 0xff, 0x00, 0xff]);
        // Right to the nut, C-left: the nut takes C-left.
        pause.update(Input { stick_x: 80, ..Input::default() }, &mut save, Age::Child);
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 0 });
        pause.update(Input::default(), &mut save, Age::Child);
        pause.update(Input { c_press: 1, ..Input::default() }, &mut save, Age::Child);
        assert_eq!(save.equipment.button_items, [0xff, 0x01, 0x00, 0xff]);
        // Down from the nut finds nothing in its column and stays; left then down reaches the slingshot.
        pause.update(Input::default(), &mut save, Age::Child);
        pause.update(Input { stick_y: -80, ..Input::default() }, &mut save, Age::Child);
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 0 });
        pause.update(Input::default(), &mut save, Age::Child);
        pause.update(Input { stick_x: -80, ..Input::default() }, &mut save, Age::Child);
        pause.update(Input::default(), &mut save, Age::Child);
        pause.update(Input { stick_y: -80, ..Input::default() }, &mut save, Age::Child);
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 1 });
        // The stick is already on C-down: giving it to C-right moves it, and the button it left stays empty.
        pause.update(Input::default(), &mut save, Age::Child);
        pause.cursor = Cursor::Grid { x: 0, y: 0 };
        pause.update(Input { c_press: 4, ..Input::default() }, &mut save, Age::Child);
        assert_eq!(save.equipment.button_items, [0xff, 0x01, 0xff, 0x00]);
    }

    #[test]
    fn b_turns_the_page_over_to_the_save_prompt_and_yes_asks_for_the_file_once() {
        let mut save = SaveContext::new_game();
        let press = |pause: &mut Pause, save: &mut SaveContext, input: Input| pause.update(input, save, Age::Child);
        let b = Input { cancel: true, ..Input::default() };
        let a = Input { confirm: true, ..Input::default() };
        let prompt = |save: &mut SaveContext| {
            let mut pause = open_page(save, true);
            press(&mut pause, save, b);
            assert_eq!((pause.phase, pause.flip()), (Phase::Flipping, 0));
            for _ in 0..16 {
                assert!(!pause.prompted);
                press(&mut pause, save, Input::default());
            }
            assert_eq!((pause.phase, pause.flip(), pause.prompt_no), (Phase::Choice, 16, false));
            pause
        };
        let closes = |pause: &mut Pause, save: &mut SaveContext| {
            assert_eq!(pause.phase, Phase::Closing);
            let mut ticks = 0;
            while !press(pause, save, Input::default()) {
                assert_eq!(pause.flip(), 16);
                ticks += 1;
                assert!(ticks < 12);
            }
            assert!(!pause.owns_input());
        };
        // Yes: one request; the confirmation goes by itself.
        let mut pause = prompt(&mut save);
        press(&mut pause, &mut save, a);
        assert!(core::mem::take(&mut pause.save_request));
        pause.save_result(true);
        for _ in 0..89 {
            press(&mut pause, &mut save, Input::default());
            assert_eq!((pause.phase, pause.save_request, pause.saved), (Phase::Saved, false, true));
        }
        press(&mut pause, &mut save, Input::default());
        closes(&mut pause, &mut save);
        // A card that refuses it: the choice again; then No closes the menu without a request.
        let mut pause = prompt(&mut save);
        press(&mut pause, &mut save, a);
        pause.save_request = false;
        pause.save_result(false);
        assert_eq!((pause.phase, pause.save_failed), (Phase::Choice, true));
        press(&mut pause, &mut save, Input { stick_x: 60, ..Input::default() });
        assert!(pause.prompt_no);
        // Left and A together must confirm the visible No, even after an error.
        press(&mut pause, &mut save, Input { stick_x: -30, ..a });
        assert!(!pause.save_request);
        closes(&mut pause, &mut save);
        let mut pause = open_page(&mut save, true);
        press(&mut pause, &mut save, b);
        for _ in 0..16 {
            press(&mut pause, &mut save, Input { stick_x: 30, ..Input::default() });
        }
        assert_eq!((pause.phase, pause.prompt_no), (Phase::Choice, true));
        press(&mut pause, &mut save, a);
        assert!(!pause.save_request);
        closes(&mut pause, &mut save);
        // B closes it too, and the next time the menu opens on its page.
        let mut pause = prompt(&mut save);
        press(&mut pause, &mut save, b);
        closes(&mut pause, &mut save);
        pause.open(Area::World);
        assert_eq!((pause.flip(), pause.save_failed), (0, false));
    }

    #[test]
    fn the_fairy_ocarina_goes_on_any_c_button_and_replaces_what_was_there() {
        let mut save = SaveContext::new_game();
        save.inventory.items[0] = 0x00; // Deku Stick
        save.inventory.items[7] = 0x07; // Fairy Ocarina
        let mut pause = open_page(&mut save, true);
        pause.update(Input::default(), &mut save, Age::Child);
        // The stick on C-left first.
        pause.cursor = Cursor::Grid { x: 0, y: 0 };
        pause.update(Input { c_press: 1, ..Input::default() }, &mut save, Age::Child);
        assert_eq!(save.equipment.button_items, [0xff, 0x00, 0xff, 0xff]);
        // The ocarina (slot 7, row 1 column 1) on C-left displaces the stick; then it moves to C-right and C-down, the button it
        // leaves taking what the new one held (nothing).
        pause.cursor = Cursor::Grid { x: 1, y: 1 };
        for (press, want) in [(1u8, [0xff, 0x07, 0xff, 0xff]), (4, [0xff, 0xff, 0xff, 0x07]), (2, [0xff, 0xff, 0x07, 0xff])] {
            pause.update(Input::default(), &mut save, Age::Child);
            pause.update(Input { c_press: press, ..Input::default() }, &mut save, Age::Child);
            assert_eq!(save.equipment.button_items, want);
        }
        assert_eq!(save.equipment.c_button_slots, [0xff, 7, 0xff]);
    }

    #[test]
    fn holding_right_turns_every_page_in_the_original_order_and_wraps() {
        let mut pause = Pause::new();
        let mut save = SaveContext::new_game();
        save.inventory.quest_items |= 1 << quest::KOKIRI_EMERALD;
        pause.open(Area::World);
        for _ in 0..16 {
            pause.update(Input::default(), &mut save, Age::Child);
        }
        pause.cursor = Cursor::Right;
        let mut pages = vec![pause.page];
        for _ in 0..4096 {
            pause.update(Input { stick_x: 80, ..Input::default() }, &mut save, Age::Child);
            assert_ne!(pause.phase, Phase::Closing);
            if *pages.last().unwrap() != pause.page {
                pages.push(pause.page);
            }
        }
        // sPageSwitchNextPageIndex, right: item -> map -> quest status -> equipment -> item.
        let order = [Page::Items, Page::Map, Page::Quest, Page::Equipment];
        assert!(pages.len() > 8, "{pages:?}");
        for (i, page) in pages.iter().enumerate() {
            assert_eq!(*page, order[i % 4]);
        }
    }

    #[test]
    fn l_and_r_turn_pages_both_ways_and_the_cursor_arrives_at_the_near_edge() {
        let mut save = SaveContext::new_game();
        let mut pause = open_page(&mut save, true);
        let press = |pause: &mut Pause, save: &mut SaveContext, left: bool| {
            pause.update(Input { left_page: left, right_page: !left, ..Input::default() }, save, Age::Child);
            for _ in 0..16 {
                pause.update(Input::default(), save, Age::Child);
            }
        };
        press(&mut pause, &mut save, false);
        assert_eq!((pause.page, pause.cursor), (Page::Map, Cursor::Left));
        press(&mut pause, &mut save, false);
        assert_eq!((pause.page, pause.cursor), (Page::Quest, Cursor::Left));
        press(&mut pause, &mut save, true);
        assert_eq!((pause.page, pause.cursor), (Page::Map, Cursor::Right));
        press(&mut pause, &mut save, true);
        assert_eq!((pause.page, pause.cursor), (Page::Items, Cursor::Right));
        press(&mut pause, &mut save, true);
        assert_eq!((pause.page, pause.cursor), (Page::Equipment, Cursor::Right));
        press(&mut pause, &mut save, true);
        assert_eq!((pause.page, pause.cursor), (Page::Quest, Cursor::Right));
    }

    fn on_page(save: &mut SaveContext, page: Page, area: Area) -> Pause {
        let mut pause = Pause::new();
        pause.page = page;
        pause.open(area);
        for _ in 0..16 {
            pause.update(Input::default(), save, Age::Child);
        }
        assert_eq!(pause.phase, Phase::Main);
        pause
    }

    /// One stick push and back to neutral, so the next push moves again.
    fn push(pause: &mut Pause, save: &mut SaveContext, stick_x: i16, stick_y: i16) {
        pause.update(Input { stick_x, stick_y, ..Input::default() }, save, Age::Child);
        pause.update(Input::default(), save, Age::Child);
    }

    #[test]
    fn the_quest_cursor_follows_the_original_links_over_owned_and_empty_points() {
        let mut save = SaveContext::new_game();
        save.inventory.quest_items |= 1 << quest::KOKIRI_EMERALD;
        let mut pause = on_page(&mut save, Page::Quest, Area::World);
        pause.cursor = Cursor::Left;
        // In from the left edge: the Stone of Agony, owned or not.
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: quest::STONE_OF_AGONY, y: 0 });
        // Down to the token, down to Zelda's Lullaby, right along the songs to Song of Time, down to Nocturne.
        push(&mut pause, &mut save, 0, -80);
        assert_eq!(pause.cursor, Cursor::Grid { x: quest::SKULL_TOKEN, y: 0 });
        push(&mut pause, &mut save, 0, -80);
        assert_eq!(pause.cursor, Cursor::Grid { x: quest::SONG_LULLABY, y: 0 });
        for _ in 0..4 {
            push(&mut pause, &mut save, 80, 0);
        }
        assert_eq!(pause.cursor, Cursor::Grid { x: quest::SONG_TIME, y: 0 });
        push(&mut pause, &mut save, 0, -80);
        assert_eq!(pause.cursor, Cursor::Grid { x: 10, y: 0 });
        // Prelude, then right to the Kokiri Emerald; down has no link there: it stays.
        push(&mut pause, &mut save, 80, 0);
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: quest::KOKIRI_EMERALD, y: 0 });
        push(&mut pause, &mut save, 0, -80);
        assert_eq!(pause.cursor, Cursor::Grid { x: quest::KOKIRI_EMERALD, y: 0 });
        // Right twice to the sapphire, then off the right edge.
        push(&mut pause, &mut save, 80, 0);
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: 20, y: 0 });
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Right);
        // Back in from the right: the Forest Medallion.
        push(&mut pause, &mut save, -80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: quest::MEDALLION_FOREST, y: 0 });
        // Every link names a point, the edge or nothing.
        for links in quest::LINKS {
            for link in links {
                assert!(link == quest::NONE || link == quest::TO_LEFT || link == quest::TO_RIGHT
                    || (0..quest::POINTS as i8).contains(&link));
            }
        }
    }

    #[test]
    fn deku_floor_crossings_without_a_door_or_pause_survive_a_card_roundtrip() {
        use crate::save::codec;
        let mut save = SaveContext::new_game();
        let mut flags = save.enter_scene(0).unwrap();
        flags.saved.chest = 1 << 3;
        // Lobby ascent, then drop through the web. No map or compass acquired.
        for (height, visited) in [
            (0, 0x20), (360 << 8, 0x20), ((360 << 8) + 1, 0x30),
            (760 << 8, 0x30), ((760 << 8) + 1, 0x38),
            ((-40 << 8) + 1, 0x38), (-40 << 8, 0x78),
        ] {
            deku_map::visit(&mut save, 0, height);
            assert_eq!(save.map_visits(0), (1, visited));
        }
        save.leave_scene(0, &flags).unwrap();
        let mut payload = [0; codec::SIZE];
        codec::encode(&save, &mut payload).unwrap();
        let mut restored = SaveContext::new_game();
        codec::decode(&payload, &mut restored).unwrap();
        assert_eq!(restored.map_visits(0), (1, 0x78));
        assert_eq!(restored.enter_scene(0).unwrap().saved.chest, 1 << 3);
        assert_eq!(restored.map_visits(1), (0, 0));
    }

    #[test]
    fn the_deku_map_opens_on_links_floor_and_marks_his_room_and_floor() {
        for (y, floor) in [(1000, 3), (760, 4), (0, 5), (-40, 6), (-1500, 7), (-3000, 7)] {
            assert_eq!(deku_map::floor_at_q8(y << 8), floor);
        }
        let mut save = SaveContext::new_game();
        let pause = on_page(&mut save, Page::Map, Area::DekuTree { room: 0, floor: deku_map::floor_at_q8(0), chest: 0 });
        assert_eq!((pause.link_floor, pause.map_slot), (5, 8));
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 8 });
        assert_eq!(save.map_visits(0), (1, 1 << 5));
        let pause = on_page(&mut save, Page::Map, Area::DekuLair);
        assert_eq!((pause.link_floor, pause.map_slot), (7, 10));
        // The lair marks nothing (Map_Update's boss case reads the floor only).
        assert_eq!(save.map_visits(0), (1, 1 << 5));
        // Another page keeps its cursor.
        let pause = on_page(&mut save, Page::Items, Area::DekuTree { room: 1, floor: deku_map::floor_at_q8(400 << 8), chest: 0 });
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 0 });
        assert_eq!(save.map_visits(0), (0b11, 1 << 5 | 1 << 4));
    }

    #[test]
    fn the_compass_marks_are_the_five_floor_maps_chests_and_the_boss() {
        use deku_map::{BOSS, MARKS};
        let mut flags: Vec<u8> = MARKS.iter().map(|m| m.1).filter(|f| *f != BOSS).collect();
        assert_eq!(flags.len(), 6);
        flags.sort_unstable();
        flags.dedup();
        assert_eq!(flags, [1, 2, 3, 4, 5, 6]);
        assert!(MARKS.iter().all(|m| m.0 < 5 && m.3 <= 0));
        // The only boss mark is on the last floor map (B2); every map but the last has a chest.
        assert_eq!(MARKS.iter().filter(|m| m.1 == BOSS).map(|m| m.0).collect::<Vec<_>>(), [4]);
        assert!((0..4).all(|map| MARKS.iter().any(|m| m.0 == map && m.1 != BOSS)));
    }

    #[test]
    fn a_visit_without_a_floor_marks_the_room_only() {
        let mut save = SaveContext::new_game();
        save.visit_map(0, 3, u8::MAX);
        assert_eq!(save.map_visits(0), (1 << 3, 0));
        save.visit_map(0, 1, 5);
        assert_eq!(save.map_visits(0), (1 << 3 | 1 << 1, 1 << 5));
    }

    #[test]
    fn the_dungeon_map_cursor_walks_the_visited_floors_and_the_owned_items() {
        let mut save = SaveContext::new_game();
        // Link has been on 2F and 1F; no map, no compass yet.
        save.visit_map(0, 0, 4);
        let mut pause = on_page(&mut save, Page::Map, Area::DekuTree { room: 0, floor: deku_map::floor_at_q8(0), chest: 0 });
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 8 });
        // Up to 2F (the only floor above that he has seen), up again stays.
        push(&mut pause, &mut save, 0, 80);
        assert_eq!((pause.cursor, pause.map_slot), (Cursor::Grid { x: 0, y: 7 }, 7));
        push(&mut pause, &mut save, 0, 80);
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 7 });
        // Down to 1F; B1 and B2 are unseen: it stays.
        push(&mut pause, &mut save, 0, -80);
        push(&mut pause, &mut save, 0, -80);
        assert_eq!((pause.cursor, pause.map_slot), (Cursor::Grid { x: 0, y: 8 }, 8));
        // No dungeon item: right goes straight to the right edge, and back in lands on the shown floor.
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Right);
        push(&mut pause, &mut save, -80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 8 });
        // With the map every floor of the tree is there, and the items column holds the map (point 2), then the compass (1).
        save.inventory.dungeon_items[0] |= 1 << DUNGEON_MAP;
        push(&mut pause, &mut save, 0, -80);
        push(&mut pause, &mut save, 0, -80);
        assert_eq!((pause.cursor, pause.map_slot), (Cursor::Grid { x: 0, y: 10 }, 10));
        push(&mut pause, &mut save, 0, -80);
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 10 });
        for _ in 0..5 {
            push(&mut pause, &mut save, 0, 80);
        }
        assert_eq!((pause.cursor, pause.map_slot), (Cursor::Grid { x: 0, y: 6 }, 6));
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 2 });
        save.inventory.dungeon_items[0] |= 1 << DUNGEON_COMPASS;
        push(&mut pause, &mut save, 0, 80);
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 1 });
        push(&mut pause, &mut save, 0, 80);
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 1 });
        // Left from the items goes back to the shown floor, which the item column did not change.
        push(&mut pause, &mut save, -80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 6 });
        push(&mut pause, &mut save, -80, 0);
        assert_eq!(pause.cursor, Cursor::Left);
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: 0, y: 6 });
        // From the right edge with the compass: the compass.
        pause.cursor = Cursor::Right;
        push(&mut pause, &mut save, -80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 1 });
    }

    #[test]
    fn woods_discovery_excludes_farewell_and_survives_a_card_reload() {
        use crate::save::codec;
        let point = |save: &SaveContext| world_map::points(save)[usize::from(world_map::LOST_WOODS)];
        let mut save = SaveContext::new_game();
        save.enter_woods(true);
        assert_eq!(point(&save), world_map::HIDE);
        let flags = save.enter_scene(0x5B).unwrap();
        save.enter_woods(false);
        save.leave_scene(0x5B, &flags).unwrap();
        let mut card = [0; codec::SIZE];
        codec::encode(&save, &mut card).unwrap();
        let mut restored = SaveContext::new_game();
        codec::decode(&card, &mut restored).unwrap();
        assert_eq!(point(&restored), world_map::SHOW);
        let mut pause = on_page(&mut restored, Page::Map, Area::World);
        pause.cursor = Cursor::Left;
        push(&mut pause, &mut restored, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: world_map::LOST_WOODS, y: 0 });
        restored.set_event_check(0x0F, true).unwrap();
        assert_eq!(point(&restored), world_map::HIGHLIGHT);
        restored.set_event_check(0x48, true).unwrap();
        assert_eq!(point(&restored), world_map::SHOW);
    }

    #[test]
    fn outside_a_dungeon_the_stick_walks_the_world_map_points_shown() {
        let mut save = SaveContext::new_game();
        // A new game shows Kokiri Forest alone, highlighted.
        let points = world_map::points(&save);
        assert_eq!(points.iter().filter(|p| **p != world_map::HIDE).count(), 1);
        assert_eq!(points[usize::from(world_map::KOKIRI_FOREST)], world_map::HIGHLIGHT);
        let mut pause = on_page(&mut save, Page::Map, Area::World);
        pause.cursor = Cursor::Left;
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: world_map::KOKIRI_FOREST, y: 0 });
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Right);
        push(&mut pause, &mut save, -80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: world_map::KOKIRI_FOREST, y: 0 });
        push(&mut pause, &mut save, -80, 0);
        assert_eq!(pause.cursor, Cursor::Left);
        assert_eq!(save.map_visits(0), (0, 0));
        // The Deku Tree's death (EVENTCHKINF_09) shows Hyrule Field and stops Kokiri Forest's pulse; the stick reaches the field first.
        save.set_event_check(0x09, true).unwrap();
        let points = world_map::points(&save);
        assert_eq!((points[6], points[10]), (world_map::SHOW, world_map::SHOW));
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: world_map::HYRULE_FIELD, y: 0 });
        push(&mut pause, &mut save, 80, 0);
        assert_eq!(pause.cursor, Cursor::Grid { x: world_map::KOKIRI_FOREST, y: 0 });
    }

    #[test]
    fn native_repeat_counts_update_ticks_and_neutral_rearms() {
        let mut repeat = Repeat::default();
        assert_eq!(repeat.update(80), 1);
        for _ in 0..10 {
            assert_eq!(repeat.update(80), 0);
        }
        assert_eq!(repeat.update(80), 1);
        assert_eq!(repeat.update(80), 0);
        assert_eq!(repeat.update(80), 0);
        assert_eq!(repeat.update(80), 1);
        assert_eq!(repeat.update(0), 0);
        assert_eq!(repeat.update(80), 1);
        assert_eq!(repeat.update(-80), -1);
    }

    #[test]
    fn pause_close_consumes_held_start_until_fresh_gameplay_edge() {
        let mut pause = Pause::new();
        let mut save = SaveContext::new_game();
        pause.open(Area::World);
        let start = Input {
            start: true,
            ..Input::default()
        };
        for _ in 0..16 {
            assert!(!pause.update(start, &mut save, Age::Child));
        }
        assert_eq!(pause.phase, Phase::Main);
        // Caller supplies press edges, not held button state: the opening press
        // is consumed by gameplay ownership and does not close the new page.
        assert!(!pause.update(Input::default(), &mut save, Age::Child));
        assert_eq!(pause.phase, Phase::Main);
        pause.update(start, &mut save, Age::Child);
        for _ in 0..9 {
            assert!(!pause.update(Input::default(), &mut save, Age::Child));
        }
        assert_eq!(pause.phase, Phase::Resume);
        assert!(pause.update(Input::default(), &mut save, Age::Child));
        assert!(!pause.owns_input());
    }

    #[test]
    fn fresh_save_native_equipment_navigation_and_equip_cooldown() {
        let mut pause = Pause::new();
        let mut save = SaveContext::new_game();
        pause.open(Area::World);
        for _ in 0..16 {
            pause.update(Input::default(), &mut save, Age::Child);
        }
        pause.update(
            Input {
                left_page: true,
                ..Input::default()
            },
            &mut save,
            Age::Child,
        );
        for _ in 0..16 {
            pause.update(Input::default(), &mut save, Age::Child);
        }
        assert_eq!(pause.page, Page::Equipment);
        assert_eq!(pause.cursor, Cursor::Right);
        pause.update(
            Input {
                stick_x: -80,
                ..Input::default()
            },
            &mut save,
            Age::Child,
        );
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 2 });
        pause.update(
            Input {
                stick_y: -80,
                ..Input::default()
            },
            &mut save,
            Age::Child,
        );
        assert_eq!(pause.cursor, Cursor::Grid { x: 1, y: 3 });
        pause.update(
            Input {
                confirm: true,
                ..Input::default()
            },
            &mut save,
            Age::Child,
        );
        assert_eq!(pause.phase, Phase::Equipped);
        for _ in 0..9 {
            pause.update(
                Input {
                    start: true,
                    ..Input::default()
                },
                &mut save,
                Age::Child,
            );
        }
        assert_eq!(pause.phase, Phase::Equipped);
        pause.update(Input::default(), &mut save, Age::Child);
        assert_eq!(pause.phase, Phase::Main);
        assert_eq!(save.equipment.current, 0x1100);
        assert_eq!(save.inventory.owned_equipment, 0x1100);
    }

    #[test]
    fn fresh_save_has_native_clothes_without_earned_weapons() {
        let save = SaveContext::new_game();
        assert!(!EquipmentSlot { row: 0, value: 1 }.owned(&save));
        assert!(!EquipmentSlot { row: 1, value: 1 }.owned(&save));
        assert!(EquipmentSlot { row: 2, value: 1 }.owned(&save));
        assert!(EquipmentSlot { row: 3, value: 1 }.owned(&save));
        assert_eq!(save.equipment.current, 0x1100);
    }

    #[test]
    fn unowned_or_wrong_age_selection_cannot_award_or_equip() {
        let mut save = SaveContext::new_game();
        let sword = EquipmentSlot { row: 0, value: 1 };
        assert_eq!(sword.equip(&mut save, Age::Child), EquipResult::Unowned);
        assert_eq!(save.inventory.owned_equipment, 0x1100);
        assert_eq!(save.equipment.current, 0x1100);
        assert_eq!(save.equipment.button_items[0], 0xff);
        save.inventory.owned_equipment |= 1;
        assert_eq!(sword.equip(&mut save, Age::Adult), EquipResult::WrongAge);
        assert_eq!(save.equipment.current, 0x1100);
        assert!(save.info(0x1d0).unwrap());
    }

    #[test]
    fn earned_kokiri_sword_changes_only_its_nibble_and_b_item() {
        let mut save = SaveContext::new_game();
        save.inventory.owned_equipment |= 1;
        save.equipment.current = 0x1120;
        save.equipment.button_items = [0xff, 1, 2, 3];
        save.set_info(0x1df, true).unwrap();
        save.set_info(0x1c0, true).unwrap();
        let sword = EquipmentSlot { row: 0, value: 1 };
        assert_eq!(sword.equip(&mut save, Age::Child), EquipResult::Equipped);
        assert_eq!(save.inventory.owned_equipment, 0x1101);
        assert_eq!(save.equipment.current, 0x1121);
        assert_eq!(save.equipment.button_items, [0x3b, 1, 2, 3]);
        for bit in 0..16 {
            assert!(!save.info(0x1d0 + bit).unwrap());
        }
        assert!(save.info(0x1c0).unwrap());
    }

    #[test]
    fn shield_age_rules_preserve_the_sword_button() {
        let mut save = SaveContext::new_game();
        save.inventory.owned_equipment |= 0x70;
        save.equipment.button_items[0] = 0x3b;
        assert_eq!(
            EquipmentSlot { row: 1, value: 1 }.equip(&mut save, Age::Child),
            EquipResult::Equipped
        );
        assert_eq!(
            EquipmentSlot { row: 1, value: 2 }.equip(&mut save, Age::Child),
            EquipResult::Equipped
        );
        assert_eq!(
            EquipmentSlot { row: 1, value: 3 }.equip(&mut save, Age::Child),
            EquipResult::WrongAge
        );
        assert_eq!(save.equipment.current, 0x1120);
        assert_eq!(save.equipment.button_items[0], 0x3b);
    }

    #[test]
    fn invalid_and_unimplemented_giant_knife_states_are_transactional() {
        let mut save = SaveContext::new_game();
        save.inventory.owned_equipment |= 4;
        for slot in [
            EquipmentSlot { row: 4, value: 1 },
            EquipmentSlot { row: 0, value: 0 },
        ] {
            assert_eq!(slot.equip(&mut save, Age::Child), EquipResult::Invalid);
        }
        assert_eq!(
            EquipmentSlot { row: 0, value: 3 }.equip(&mut save, Age::Adult),
            EquipResult::Unsupported
        );
        assert_eq!(save.equipment.current, 0x1100);
        assert!(save.info(0x1d0).unwrap());
    }

    #[test]
    fn select_opens_the_brightness_row_the_stick_steps_it_and_closing_commits_once() {
        let mut save = SaveContext::new_game();
        let mut pause = open_page(&mut save, true);
        let cursor = pause.cursor;
        let tick = |pause: &mut Pause, save: &mut SaveContext, input: Input| {
            pause.update(input, save, Age::Child);
        };
        // Closed row: the stick moves nothing of the setting.
        tick(&mut pause, &mut save, Input { stick_x: 80, ..Input::default() });
        assert_eq!((pause.brightness_step, pause.edit_brightness), (0, false));
        tick(&mut pause, &mut save, Input::default());
        pause.cursor = cursor;
        tick(&mut pause, &mut save, Input { select: true, ..Input::default() });
        assert!(pause.edit_brightness && !pause.brightness_commit);
        // Open row: the stick asks for one step, with the cursor frozen.
        tick(&mut pause, &mut save, Input { stick_x: 80, ..Input::default() });
        assert_eq!(pause.brightness_step, 1);
        assert_eq!(pause.cursor, cursor);
        tick(&mut pause, &mut save, Input::default());
        assert_eq!(pause.brightness_step, 0);
        tick(&mut pause, &mut save, Input { stick_x: -80, ..Input::default() });
        assert_eq!(pause.brightness_step, -1);
        // SELECT again closes the row and asks for the write; START while it is open does the same and closes the pause.
        tick(&mut pause, &mut save, Input { select: true, ..Input::default() });
        assert!(!pause.edit_brightness && pause.brightness_commit);
        pause.brightness_commit = false;
        tick(&mut pause, &mut save, Input { select: true, ..Input::default() });
        tick(&mut pause, &mut save, Input { start: true, ..Input::default() });
        assert!(!pause.edit_brightness && pause.brightness_commit && pause.phase == Phase::Closing);
    }
}
