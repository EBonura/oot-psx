//! Play-owned progress and inventory. Scene flags follow the original lifetime
//! rules; this module defines runtime state, not a memory-card file format.

#![allow(dead_code)]

const SCENE_COUNT: usize = 124;
pub const ITEM_NONE: u8 = 0xff;

#[path = "inventory.rs"]
pub mod inventory;
#[path = "item_get.rs"]
pub mod item_get;
#[path = "save_codec.rs"]
pub mod codec;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlagError {
    OutOfRange,
}

#[derive(Clone, Copy)]
pub struct Inventory {
    pub items: [u8; 24],
    pub ammo: [i8; 16],
    pub owned_equipment: u16,
    pub upgrades: u32,
    pub quest_items: u32,
    pub dungeon_items: [u8; 20],
    pub dungeon_keys: [i8; 19],
    pub defense_hearts: i8,
    pub tokens: i16,
}

#[derive(Clone, Copy)]
pub struct Equipment {
    pub button_items: [u8; 4],
    pub c_button_slots: [u8; 3],
    pub current: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SavedSceneFlags {
    pub chest: u32,
    pub switch: u32,
    pub clear: u32,
    pub collect: u32,
    pub unknown: u32,
    pub rooms: u32,
    pub floors: u32,
}

impl SavedSceneFlags {
    pub const EMPTY: Self = Self {
        chest: 0, switch: 0, clear: 0, collect: 0,
        unknown: 0, rooms: 0, floors: 0,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActiveSceneFlags {
    pub saved: SavedSceneFlags,
    temp_switch: u32,
    temp_collect: u32,
    temp_clear: u32,
}

impl ActiveSceneFlags {
    /// Play_TriggerRespawn snapshots DOWN. Player_Init (-2) restores
    /// its temporary words with the same lifetime mask as a room change.
    #[inline]
    pub fn restore_continue(&mut self, source: &Self) {
        self.temp_switch = source.temp_switch;
        self.temp_collect = source.temp_collect;
        self.finish_room_change();
    }

    pub const fn new(saved: SavedSceneFlags) -> Self {
        Self { saved, temp_switch: 0, temp_collect: 0, temp_clear: 0 }
    }

    pub fn switch(&self, index: u8) -> Result<bool, FlagError> {
        split_get(self.saved.switch, self.temp_switch, index)
    }

    #[optimize(size)]
    pub fn set_switch(&mut self, index: u8, value: bool) -> Result<(), FlagError> {
        split_set(&mut self.saved.switch, &mut self.temp_switch, index, value)
    }

    pub fn collectible(&self, index: u8) -> Result<bool, FlagError> {
        split_get(self.saved.collect, self.temp_collect, index)
    }

    /// The collectible words, `[collect, tempCollect]` (`actorCtx.flags`): a receipt for the journeys.
    pub fn collect_words(&self) -> [u32; 2] { [self.saved.collect, self.temp_collect] }

    pub fn set_collectible(&mut self, index: u8) -> Result<(), FlagError> {
        if index == 0 { return Ok(()); }
        split_set(&mut self.saved.collect, &mut self.temp_collect, index, true)
    }

    pub fn chest(&self, index: u8) -> Result<bool, FlagError> {
        bit_get(self.saved.chest, index)
    }

    pub fn set_chest(&mut self, index: u8) -> Result<(), FlagError> {
        bit_set(&mut self.saved.chest, index, true)
    }

    pub fn clear(&self, index: u8) -> Result<bool, FlagError> {
        bit_get(self.saved.clear, index)
    }

    pub fn set_clear(&mut self, index: u8, value: bool) -> Result<(), FlagError> {
        bit_set(&mut self.saved.clear, index, value)
    }

    /// Original func_80031B14 room finish preserves tempCollect.
    pub fn finish_room_change(&mut self){self.temp_clear=0;self.temp_switch&=0x00ff_ffff;}

    pub fn temp_clear(&self, index: u8) -> Result<bool, FlagError> {
        bit_get(self.temp_clear, index)
    }

    pub fn set_temp_clear(&mut self, index: u8, value: bool) -> Result<(), FlagError> {
        bit_set(&mut self.temp_clear, index, value)
    }
}

fn bit_get(word: u32, index: u8) -> Result<bool, FlagError> {
    if index >= 32 { return Err(FlagError::OutOfRange); }
    Ok(word & (1u32 << index) != 0)
}

fn bit_set(word: &mut u32, index: u8, value: bool) -> Result<(), FlagError> {
    if index >= 32 { return Err(FlagError::OutOfRange); }
    let mask = 1u32 << index;
    if value { *word |= mask; } else { *word &= !mask; }
    Ok(())
}

fn split_get(saved: u32, temporary: u32, index: u8) -> Result<bool, FlagError> {
    if index < 32 { bit_get(saved, index) } else { bit_get(temporary, index - 32) }
}

fn split_set(saved: &mut u32, temporary: &mut u32, index: u8, value: bool) -> Result<(), FlagError> {
    if index < 32 { bit_set(saved, index, value) } else { bit_set(temporary, index - 32, value) }
}

fn word_flag<const N: usize>(words: &[u16; N], flag: u16) -> Result<bool, FlagError> {
    let word = words.get((flag >> 4) as usize).ok_or(FlagError::OutOfRange)?;
    Ok(*word & (1u16 << (flag & 15)) != 0)
}

fn set_word_flag<const N: usize>(words: &mut [u16; N], flag: u16, value: bool) -> Result<(), FlagError> {
    let word = words.get_mut((flag >> 4) as usize).ok_or(FlagError::OutOfRange)?;
    let mask = 1u16 << (flag & 15);
    if value { *word |= mask; } else { *word &= !mask; }
    Ok(())
}

/// `FILENAME_SPACE` (message.h, NTSC): the filename code of a blank.
pub const FILENAME_SPACE: u8 = 0xDF;

/// A build's file name for starts that skip the file select (`OOT_PLAYER_NAME` at build time: letters, digits, space, '.' and
/// '-', up to eight): the journeys name the file the way the name entry would. Unset, a skipped file select leaves it blank.
const BUILD_NAME: Option<[u8; 8]> = match option_env!("OOT_PLAYER_NAME") {
    Some(text) => Some(filename_codes(text.as_bytes())),
    None => None,
};

/// ASCII as message.h `FILENAME_*` codes (`FILENAME_DIGIT`, `FILENAME_UPPERCASE`, `FILENAME_LOWERCASE`, `FILENAME_PERIOD`,
/// `FILENAME_DASH`), blanks after it.
const fn filename_codes(text: &[u8]) -> [u8; 8] {
    let mut out = [FILENAME_SPACE; 8];
    let mut i = 0;
    while i < text.len() && i < 8 {
        let c = text[i];
        out[i] = match c {
            b'0'..=b'9' => c - b'0',
            b'A'..=b'Z' => c - b'A' + 0xAB,
            b'a'..=b'z' => c - b'a' + 0xC5,
            b'.' => 0xEA,
            b'-' => 0xE4,
            _ => FILENAME_SPACE,
        };
        i += 1;
    }
    out
}

pub struct SaveContext {
    /// `playerName`: eight filename codes (message.h FILENAME_*), blanks at the end; set by the file select's name entry.
    pub player_name: [u8; 8],
    pub entrance_index:u16,
    pub saved_scene:u8,
    pub deaths:u16,
    pub health: u16,
    pub health_capacity: u16,
    rupees: u16,
    rupee_accumulator: i16,
    /// `healthAccumulator`: health still to be added, 4 a tick (not saved).
    health_accumulator: u16,
    pub inventory: Inventory,
    pub equipment: Equipment,
    scene_flags: [SavedSceneFlags; SCENE_COUNT],
    event_check: [u16; 14],
    item_get: [u16; 4],
    info: [u16; 30],
}

impl SaveContext {
    pub const fn new_game() -> Self {
        // Sram_InitNewSave applies these two flags after copying its tables.
        let mut scene_flags = [SavedSceneFlags::EMPTY; SCENE_COUNT];
        scene_flags[0x05].switch = 0x40000000;
        let mut info = [0; 30];
        info[0x1d] = 1;
        Self {
            player_name: [FILENAME_SPACE; 8],
            entrance_index:0x00bb,saved_scene:0x34,deaths:0,
            health: 0x30,
            health_capacity: 0x30,
            rupees: 0,
            rupee_accumulator: 0,
            health_accumulator: 0,
            inventory: Inventory {
                items: [ITEM_NONE; 24], ammo: [0; 16], owned_equipment: 0x1100,
                upgrades: 0, quest_items: 0, dungeon_items: [0; 20],
                dungeon_keys: [-1; 19], defense_hearts: 0, tokens: 0,
            },
            equipment: Equipment {
                button_items: [ITEM_NONE; 4], c_button_slots: [ITEM_NONE; 3], current: 0x1100,
            },
            scene_flags,
            event_check: [0; 14], item_get: [0; 4], info,
        }
    }

    /// Native Play_SaveSceneFlags runs for Save Yes and Continue Yes alike.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
    pub fn manual_save_scene(&mut self,scene:u8,flags:&ActiveSceneFlags)->Result<(),FlagError>{
        self.leave_scene(scene,flags)?;self.saved_scene=scene;Ok(())
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    pub fn continue_game(&mut self,scene:u8,flags:&ActiveSceneFlags)->Result<u16,FlagError>{
        self.leave_scene(scene,flags)?;
        // z_kaleido_scope.c: ENTR_DEKU_TREE_BOSS_0 (0x40F, Gohma's lair) continues at ENTR_DEKU_TREE_0, the only boss scene of the child package.
        if self.entrance_index==0x40f{self.entrance_index=0x000;}
        // z_kaleido_scope.c: the health to 3 hearts and `healthAccumulator` to 0 (a heart still filling at the death is lost).
        self.health=0x30;self.health_accumulator=0;Ok(self.entrance_index)
    }
    /// Card-open is a different operation from Continue. Supported child
    /// saved scenes follow Sram_OpenSave; other scene families remain pending.
    pub fn open_saved_child(&mut self)->Option<u16>{
        // A dense match emits a resident jump table pointing into the retired
        // boot bank. Test membership in each 32-scene group instead.
        const INTERIORS: u32 = (0xf << (0x26 - 0x20)) | (1 << (0x2d - 0x20)) | (1 << (0x34 - 0x20));
        const OVERWORLD: u32 = (1 << (0x51 - 0x40)) | (1 << (0x55 - 0x40)) | (1 << (0x5b - 0x40));
        let scene = self.saved_scene;
        let bit = 1u32 << (scene & 31);
        self.entrance_index = if matches!(scene, 0x00 | 0x11) {
            0x000 // Deku Tree and its boss room
        } else if (scene >> 5 == 1 && bit & INTERIORS != 0)
            || (scene >> 5 == 2 && bit & OVERWORLD != 0) {
            0x0bb
        } else {
            return None;
        };
        if self.health<0x30{self.health=0x30;}Some(self.entrance_index)
    }

    /// Reset in place so the full saved scene table is never a stack temporary. The name stays: the file select's name entry
    /// wrote it for this new file (`Sram_InitSave` copies `fileSelect->fileNames`), and `MESSAGE_NAME` prints it.
    pub fn reset_new_game(&mut self) {
        if let (Some(name), true) = (BUILD_NAME, self.player_name == [FILENAME_SPACE; 8]) {
            self.player_name = name;
        }
        self.entrance_index=0x00bb;self.saved_scene=0x34;self.deaths=0;
        self.health = 0x30;
        self.health_capacity = 0x30;
        self.rupees = 0;
        self.rupee_accumulator = 0;
        self.health_accumulator = 0;
        self.inventory.items.fill(ITEM_NONE);
        self.inventory.ammo.fill(0);
        self.inventory.owned_equipment = 0x1100;
        self.inventory.upgrades = 0;
        self.inventory.quest_items = 0;
        self.inventory.dungeon_items.fill(0);
        self.inventory.dungeon_keys.fill(-1);
        self.inventory.defense_hearts = 0;
        self.inventory.tokens = 0;
        self.equipment.button_items.fill(ITEM_NONE);
        self.equipment.c_button_slots.fill(ITEM_NONE);
        self.equipment.current = 0x1100;
        self.scene_flags.fill(SavedSceneFlags::EMPTY);
        self.scene_flags[0x05].switch = 0x40000000;
        self.event_check.fill(0);
        self.item_get.fill(0);
        let scheme = self.info[0x1c] & 0x8000; self.info.fill(0); self.info[0x1c] = scheme; // the control scheme is the player's, not the file's progress (`bind::SCHEME_INFO_FLAG`)
        self.info[0x1d] = 1;
    }

    pub fn rupees(&self) -> u16 { self.rupees }

    /// `Health_IsCritical` (z_lifemeter.c): health above 0 and at most one heart (capacity up to five hearts), 1.5 (up to ten), two
    /// (up to fifteen) or 2.75.
    pub fn health_is_critical(&self) -> bool {
        let threshold = match self.health_capacity { 0..=0x50 => 0x10, 0x51..=0xA0 => 0x18, 0xA1..=0xF0 => 0x20, _ => 0x2C };
        self.health > 0 && self.health <= threshold
    }

    /// Health_UpdateBeatingHeart sounds at the zero crossing after the
    /// health accumulator has advanced. The HUD uses this same 20 tick phase.
    #[inline]
    pub fn alarm_beat(&self, frame: u32) -> bool {
        self.health_is_critical() && frame % 20 == 0
    }

    pub fn collect_rupees(&mut self, amount: u16) {
        inventory::credit_rupees(self, amount);
    }

    /// A test's wallet: [`Self::collect_rupees`] with the counter run to its end.
    #[cfg(test)]
    pub fn fill_wallet(&mut self, amount: u16) {
        self.collect_rupees(amount);
        while self.update_rupees() {}
    }

    pub fn queue_rupee_spend_checked(&mut self, amount: u16) -> bool {
        if self.rupees < amount { return false; }
        let Ok(amount) = i16::try_from(amount) else { return false; };
        let Some(pending) = self.rupee_accumulator.checked_sub(amount) else { return false; };
        self.rupee_accumulator = pending;
        true
    }

    /// Native Interface_Update drains the signed Rupees_ChangeBy accumulator
    /// once per gameplay update, not once per rendered frame. Returns whether
    /// the counter moved: each move plays NA_SE_SY_RUPY_COUNT.
    pub fn update_rupees(&mut self) -> bool {
        self.update_health_fill();
        let pending = self.rupee_accumulator;
        let step = if pending > 0 { 1 } else if pending <= -50 { -10 } else { -1 };
        let end = if pending > 0 { inventory::wallet_capacity(self) } else { 0 };
        if pending == 0 || self.rupees == end {
            self.rupee_accumulator = 0;
            return false;
        }
        self.rupees = self.rupees.saturating_add_signed(step);
        self.rupee_accumulator = pending - step;
        true
    }

    /// `Health_ChangeBy` for a gain: the amount joins the accumulator that [`Self::update_health_fill`] drains.
    pub fn queue_health(&mut self, amount: u16) {
        self.health_accumulator = self.health_accumulator.saturating_add(amount);
    }

    /// Native Interface_Update: while the accumulator is not empty, 4 health move into the heart row each gameplay
    /// update, ending at the capacity.
    fn update_health_fill(&mut self) {
        if self.health_accumulator == 0 { return; }
        self.health_accumulator = self.health_accumulator.saturating_sub(4);
        self.health += 4;
        if self.health >= self.health_capacity {
            self.health = self.health_capacity;
            self.health_accumulator = 0;
        }
    }

    pub fn give_item(
        &mut self,
        original_item: u8,
        map_index: Option<u8>,
    ) -> Result<inventory::GrantResult, inventory::GrantError> {
        let item = inventory::Item::from_original(original_item)?;
        inventory::give(self, item, map_index)
    }

    pub fn mido_equipment_ready(&self) -> bool {
        inventory::mido_equipment_ready(self)
    }

    /// `GET_GS_FLAGS(group)`: the tokens taken of a group of Gold Skulltulas. The six words of `gsFlags` are kept in the unused word of
    /// the scene records 0x70 to 0x75, scenes no save ever enters, so the card format stays as it is.
    #[inline(always)]
    pub fn gs_flags(&self, group: u8) -> u8 {
        let word = self.scene_flags.get(0x70 + usize::from(group >> 2)).map_or(0, |flags| flags.unknown);
        (word >> (8 * (group & 3))) as u8
    }
    /// `SET_GS_FLAGS(group, bits)`.
    #[inline(always)]
    pub fn set_gs_flags(&mut self, group: u8, bits: u8) {
        if let Some(flags) = self.scene_flags.get_mut(0x70 + usize::from(group >> 2)) { flags.unknown |= u32::from(bits) << (8 * (group & 3)); }
    }

    pub fn enter_scene(&self, scene: u8) -> Result<ActiveSceneFlags, FlagError> {
        let saved = *self.scene_flags.get(scene as usize).ok_or(FlagError::OutOfRange)?;
        Ok(ActiveSceneFlags::new(saved))
    }

    pub fn leave_scene(&mut self, scene: u8, flags: &ActiveSceneFlags) -> Result<(), FlagError> {
        let saved = self.scene_flags.get_mut(scene as usize).ok_or(FlagError::OutOfRange)?;
        // Play_SaveSceneFlags copies these four words, not temporary flags.
        saved.chest = flags.saved.chest;
        saved.switch = flags.saved.switch;
        saved.clear = flags.saved.clear;
        saved.collect = flags.saved.collect;
        Ok(())
    }

    /// The rooms and floor slots of dungeon map `map` (its scene id) Link has been in: `sceneFlags[mapIndex].rooms` and `.floors`,
    /// which z_map_exp.c writes straight into the save (Play_SaveSceneFlags does not carry them). Out of range: none.
    #[inline(always)] // only the Pause image reads it: no resident copy
    pub fn map_visits(&self, map: u8) -> (u32, u32) {
        self.scene_flags.get(usize::from(map)).map_or((0, 0), |flags| (flags.rooms, flags.floors))
    }

    /// Link is in `room` on floor slot `floor` of dungeon map `map` (Map_InitRoomData's room mark, Map_Update's floor mark).
    #[inline(always)]
    pub fn visit_map(&mut self, map: u8, room: u8, floor: u8) {
        if let Some(flags) = self.scene_flags.get_mut(usize::from(map)) {
            flags.rooms |= 1u32.checked_shl(u32::from(room)).unwrap_or(0);
            flags.floors |= 1u32.checked_shl(u32::from(floor)).unwrap_or(0);
        }
    }

    /// Scene_CommandMiscSettings records a playable visit, not the bridge cutscene. The Woods have no
    /// dungeon map. Use their otherwise unused map word to store WORLD_MAP_AREA_LOST_WOODS (10).
    const LOST_WOODS: usize = 0x5B;
    const WOODS_AREA: u32 = 1 << 10;
    pub fn enter_woods(&mut self, cutscene: bool) {
        if !cutscene {
            self.scene_flags[Self::LOST_WOODS].rooms |= Self::WOODS_AREA;
        }
    }

    pub fn visited_woods(&self) -> bool {
        self.scene_flags[Self::LOST_WOODS].rooms & Self::WOODS_AREA != 0
    }

    pub fn event_check(&self, flag: u16) -> Result<bool, FlagError> { word_flag(&self.event_check, flag) }
    pub fn set_event_check(&mut self, flag: u16, value: bool) -> Result<(), FlagError> { set_word_flag(&mut self.event_check, flag, value) }
    pub fn item_get(&self, flag: u16) -> Result<bool, FlagError> { word_flag(&self.item_get, flag) }
    pub fn set_item_get(&mut self, flag: u16) -> Result<(), FlagError> { set_word_flag(&mut self.item_get, flag, true) }
    pub fn info(&self, flag: u16) -> Result<bool, FlagError> { word_flag(&self.info, flag) }
    /// One infTable word (0 past the table).
    pub fn info_word(&self, word: usize) -> u16 { self.info.get(word).copied().unwrap_or(0) }
    pub fn set_info(&mut self, flag: u16, value: bool) -> Result<(), FlagError> { set_word_flag(&mut self.info, flag, value) }
}

#[cfg(test)]mod death_ownership_tests{
    use super::*;
    #[test]
    fn continue_restores_down_flags_without_writing_them_to_the_card() {
        let mut save = SaveContext::new_game();
        let mut live = save.enter_scene(0).unwrap();
        for i in 32..64 {
            live.set_switch(i, true).unwrap();
            live.set_collectible(i).unwrap();
        }
        live.set_temp_clear(1, true).unwrap();
        save.continue_game(0, &live).unwrap();
        let mut retry = save.enter_scene(0).unwrap();
        retry.restore_continue(&live);
        assert_eq!(retry.temp_switch, 0x00ff_ffff);
        assert_eq!(retry.temp_collect, u32::MAX);
        assert!(!retry.temp_clear(1).unwrap());
        save.manual_save_scene(0, &retry).unwrap();
        let mut bytes = [0; codec::SIZE];
        codec::encode(&save, &mut bytes).unwrap();
        let mut cold = SaveContext::new_game();
        codec::decode(&bytes, &mut cold).unwrap();
        for fresh in [save.enter_scene(0).unwrap(), cold.enter_scene(0).unwrap()] {
            assert_eq!(fresh.temp_switch, 0);
            assert_eq!(fresh.temp_collect, 0);
        }
    }

    #[test]
    fn low_health_alarm_tracks_heart_capacity_and_simulation_ticks() {
        let mut save = SaveContext::new_game();
        for (cap, threshold) in [(0x30, 16), (0x50, 16), (0x60, 24), (0xa0, 24),
                                 (0xb0, 32), (0xf0, 32), (0x100, 44), (0x140, 44)] {
            save.health_capacity = cap;
            for hp in 0..=cap {
                save.health = hp;
                let count = (1..=61).filter(|&t| save.alarm_beat(t)).count();
                assert_eq!(count, if (1..=threshold).contains(&hp) { 3 } else { 0 });
            }
        }
        save.health_capacity = 48;
        save.health = 16;
        assert!(save.alarm_beat(20));
        assert!(!save.alarm_beat(19) && !save.alarm_beat(21));
        save.queue_health(16);
        save.update_rupees();
        assert!(!save.alarm_beat(40));
    }

    #[test]
    fn boss_continue_uses_tree_progress_and_lair_down_flags() {
        let mut save = SaveContext::new_game();
        save.entrance_index = 0x40f;
        let mut tree = save.enter_scene(0).unwrap();
        tree.set_switch(3, true).unwrap();
        save.leave_scene(0, &tree).unwrap();
        let mut lair = save.enter_scene(0x11).unwrap();
        lair.set_switch(4, true).unwrap();
        lair.set_switch(37, true).unwrap();
        assert_eq!(save.continue_game(0x11, &lair).unwrap(), 0);
        let mut retry = save.enter_scene(0).unwrap();
        retry.restore_continue(&lair);
        assert!(retry.switch(3).unwrap());
        assert!(!retry.switch(4).unwrap());
        assert!(retry.switch(37).unwrap());
    }
    #[test]fn ordinary_continue_retains_current_overworld_entry_while_cold_open_maps_saved_scene(){
        let mut save=SaveContext::new_game();save.entrance_index=0x266;save.health=0;save.fill_wallet(41);
        let mut flags=save.enter_scene(0x55).unwrap();flags.set_collectible(3).unwrap();flags.set_switch(37,true).unwrap();
        assert_eq!(save.continue_game(0x55,&flags).unwrap(),0x266);assert_eq!(save.health,0x30);assert_eq!(save.rupees(),41);
        let restored=save.enter_scene(0x55).unwrap();assert!(restored.collectible(3).unwrap());assert!(!restored.switch(37).unwrap());
        save.manual_save_scene(0x55,&flags).unwrap();let mut bytes=[0u8;codec::SIZE];codec::encode(&save,&mut bytes).unwrap();
        let mut cold=SaveContext::new_game();codec::decode(&bytes,&mut cold).unwrap();assert_eq!(cold.entrance_index,0x266);
        assert_eq!(cold.open_saved_child(),Some(0x0bb));assert_eq!(cold.rupees(),41);assert!(cold.enter_scene(0x55).unwrap().collectible(3).unwrap());
    }
    #[test]
    fn boot_scene_masks_reject_every_unsupported_id() {
        let mut save = SaveContext::new_game();
        for scene in 0..=u8::MAX {
            save.saved_scene = scene;
            let expected = match scene {
                0x00 | 0x11 => Some(0x000),
                0x26..=0x29 | 0x2d | 0x34 | 0x51 | 0x55 | 0x5b => Some(0x0bb),
                _ => None,
            };
            assert_eq!(save.open_saved_child(), expected, "scene {scene:#x}");
        }
    }
    #[test]fn a_death_in_gohmas_lair_continues_at_the_deku_tree_entrance(){
        let mut save=SaveContext::new_game();save.entrance_index=0x40f;save.health=0;
        let flags=save.enter_scene(0x11).unwrap();
        assert_eq!(save.continue_game(0x11,&flags).unwrap(),0x000);assert_eq!(save.health,0x30);
    }
}

#[cfg(test)]
mod build_name_tests {
    use super::{filename_codes, FILENAME_SPACE};

    #[test]
    fn a_build_name_becomes_filename_codes() {
        let s = FILENAME_SPACE;
        assert_eq!(filename_codes(b"Epona"), [0xAF, 0xC5 + 15, 0xC5 + 14, 0xC5 + 13, 0xC5, s, s, s]);
        assert_eq!(filename_codes(b"A-1.zz9xyz"), [0xAB, 0xE4, 1, 0xEA, 0xC5 + 25, 0xC5 + 25, 9, 0xC5 + 23]);
    }
}
