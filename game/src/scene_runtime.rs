//! Scene ownership and native entrance routing.
//!
//! Which scenes exist, their entrances, spawn rooms, bundle chunks, music and kit are data: `scenes/scenes.toml`,
//! turned into `scene_table.rs` (included at the end of this file) by `oot-extract --scene-table`. Adding a scene is a
//! manifest row, see `docs/adding-a-scene.md`. This file holds the types and the lookups over the generated table.
//!
//! The chunk lists are live sets. Kokiri stays resident while Link is in the
//! adjacent interiors; their allocation is released before returning. Link,
//! rupees, and the Kokiri actor state belong to Play, outside these sets.

/// A scene of the manifest, by its index in `scenes/scenes.toml` (the associated consts name them).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SceneId(u8);

/// Kokiri actors remain resident in the House, but can only be targeted or
/// changed while their scene (Kokiri Forest, one of its houses or the shop) is active and no handoff is underway.
pub const fn kokiri_interactions_active(scene: SceneId, transition_pending: bool) -> bool {
    (matches!(scene, SceneId::Kokiri) || scene.actor_list()) && !transition_pending
}


#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fade {
    Black,
    White,
    /// `TRANS_TYPE_FADE_WHITE_SLOW` out (`transFadeDuration` 150), `TRANS_TYPE_FADE_WHITE` back in: the blue warp's exit
    /// (`DoorWarp1_ChildWarpOut`), under which the warp keeps lifting Link.
    WhiteSlow,
    FastBlack,
    Fill(u8, u8, u8),
}

impl Fade {
    /// `gSaveContext.transFadeDuration` (`Play_Update`, TRANS_MODE_INSTANCE_INIT): 20 for the fast types, 60 otherwise.
    const fn duration(self) -> u32 {
        match self {
            Self::FastBlack => 20,
            Self::WhiteSlow => 150,
            _ => 60,
        }
    }

    /// The fade the way back in: the slow white comes back as the normal white (`nextTransitionType`).
    const fn fade_in(self) -> Self {
        match self {
            Self::WhiteSlow => Self::White,
            f => f,
        }
    }

    /// Game ticks out and back in.
    pub const fn total_ticks(self) -> u32 {
        self.ticks() + self.fade_in().ticks()
    }

    /// Game ticks a fade takes each way: `TransitionFade_Update` adds `R_UPDATE_RATE` (3) a tick to its timer until the duration, so
    /// 7 ticks for the fast fade and 20 for the others.
    pub const fn ticks(self) -> u32 {
        self.duration().div_ceil(3)
    }

    /// The fade's alpha after `tick` ticks of the way out, then back in (`alpha = 255 * timer / duration`, the timer 3 a tick).
    pub const fn opacity(self, tick: u32) -> u8 {
        let n = self.ticks();
        if tick <= n {
            self.ramp(tick)
        } else if tick < self.total_ticks() {
            255 - self.fade_in().ramp(tick - n)
        } else {
            0
        }
    }

    /// The colour the fade ends on, which stays up while the next scene loads (the N64 shows no loading screen: `Play_Init` runs
    /// under the transition's last frame): black, the white fade's (160, 160, 160) fill, or a fill's own colour.
    pub const fn colour(self) -> (u8, u8, u8) {
        match self {
            Self::Black | Self::FastBlack => (0, 0, 0),
            Self::White | Self::WhiteSlow => (160, 160, 160),
            Self::Fill(r, g, b) => (r, g, b),
        }
    }

    const fn ramp(self, tick: u32) -> u8 {
        let (timer, d) = (3 * tick, self.duration());
        (255 * if timer < d { timer } else { d } / d) as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entrance {
    pub index: u16,
    pub scene: SceneId,
    pub spawn: u8,
    pub fade: Fade,
    /// `ENTRANCE_INFO_DISPLAY_TITLE_CARD_FLAG`: `Player_Init` shows the scene's place-name card on arrival.
    pub title: bool,
}


/// The entrance table row for an index (the ROM's entrance table restricted to the manifest's scenes, with the
/// manifest's own rows on top).
const fn entrance_row(index: u16) -> Option<Entrance> {
    let mut i = 0;
    while i < ENTRANCE_INDEX.len() {
        if ENTRANCE_INDEX[i] == index {
            let packed = ENTRANCE_PACKED[i];
            let fade = match packed >> 12 & 3 {
                1 => Fade::White,
                2 => Fade::FastBlack,
                _ => Fade::Black,
            };
            return Some(Entrance { index, scene: SceneId((packed & 63) as u8), spawn: ((packed >> 6) & 63) as u8, fade, title: packed >> 14 & 1 != 0 });
        }
        i += 1;
    }
    None
}

/// The entrance table's row for `index` (`gEntranceTable`, restricted to the manifest's scenes).
#[optimize(size)]
pub const fn entrance(index: u16) -> Option<Entrance> {
    entrance_row(index)
}

/// Play_LoadToLastEntrance preserves the current entrance on ordinary
/// Continue; its transition is black, independent of the entrance-table fade.
pub const fn respawn(index: u16) -> Option<Entrance> {
    match entrance_row(index) {
        // `Player_Init` shows the card when `respawnFlag` is 0 or below -1: Continue sets -2 (z_kaleido_scope.c), so the entrance's own
        // flag decides, as on a walk in. (A void-out, -1, has its own path.)
        Some(row) => Some(Entrance { index, scene: row.scene, spawn: row.spawn, fade: Fade::Black, title: row.title }),
        None => None,
    }
}

/// `TitleCardContext` stepped by `TitleCard_Update` (`z_actor.c`), for the place-name card and a boss's name card alike: nothing while
/// the delay timer runs, then alpha +10 and intensity +20 a tick (up to 255) while the duration timer counts down from 80, then -30 and
/// -70 a tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct TitleCard {
    delay: u8,
    duration: u8,
    pub alpha: u8,
    pub intensity: u8,
}

impl TitleCard {
    /// `TitleCard_Init`.
    pub const CLEAR: Self = Self { delay: 0, duration: 0, alpha: 0, intensity: 0 };

    /// `TitleCard_InitPlaceName` (an arrival's `delay`, 20) or `TitleCard_InitBossName` (no delay), then that tick's update.
    #[inline(always)]
    pub const fn start(self, delay: u8) -> Self {
        Self { delay, duration: 80, ..self }.update()
    }

    /// `TitleCard_Update`, once a tick.
    #[inline(always)]
    pub const fn update(mut self) -> Self {
        if self.delay != 0 {
            self.delay -= 1;
        }
        if self.delay == 0 {
            if self.duration != 0 {
                self.duration -= 1;
            }
            if self.duration == 0 {
                self.alpha = self.alpha.saturating_sub(30);
                self.intensity = self.intensity.saturating_sub(70);
            } else {
                self.alpha = self.alpha.saturating_add(10);
                self.intensity = self.intensity.saturating_add(20);
            }
        }
        self
    }
}

/// The room a spawn starts in: `Spawn { playerEntryIndex, room }` of the scene header. Spawns not listed in the
/// manifest start in room 0.
pub const fn spawn_room(scene: SceneId, spawn: u8) -> u8 {
    scene.spawn_room(spawn)
}

impl BundleDesc {
    /// The room a slot bundle loads into its slot (`scene_bundle::load`): the start room when its mesh chunk follows room 0's
    /// (`room_count`: every room of a scene cooked from its row), else room 0 (the Deku Tree, whose start room
    /// `change_tree_room` streams afterwards).
    #[inline(always)]
    pub const fn slot_room(self, room: u8) -> u8 {
        if room < self.room_count { room } else { 0 }
    }
}

/// What `mode::swap_models` loads for an entrance: the scene's manifest index (`SceneId::from_index` inverts it).
/// The bundle's shape comes from the scene's `bundle()` row.
pub const fn bundle_kind(scene: SceneId) -> u8 {
    scene.index()
}

/// Where an exit-list entrance index leads, or `None` when the scene it names is not in the manifest. As in the original
/// the index alone decides (the exit list of the scene Link stands in is what produced it).
pub const fn resolve(from: SceneId, index: u16) -> Option<Entrance> {
    // The door tour (`doortest`) teleports Link in front of every door, and door 4's front lies on the lair's exit: that build keeps the exit shut.
    if cfg!(feature = "doortest") && from.0 == SceneId::DekuTree.0 && index == 0x40f {
        return None;
    }
    entrance_row(index)
}

impl SceneId {
    /// Camera_Battle1 reads the room's SCENE_CMD_SKYBOX_DISABLES (0x12),
    /// independent of skybox ID 0x1d. Constant across each follow scene's
    /// base rooms. Use a room lookup if adding a scene with mixed flags.
    pub const fn battle_skybox_disabled(self) -> bool {
        matches!(self, Self::DekuTree | Self::DekuBoss)
    }

    /// A Kokiri house (kit `House`): an interior whose actor list runs on the Forest owner, as Kokiri Forest's does.
    pub const fn house(self) -> bool {
        matches!(self.kit(), crate::gameplay_objects::Kit::House)
    }

    /// An interior whose actor list runs on the Forest owner and the Villager owner: a Kokiri house or the Kokiri Shop (its girl,
    /// En_Ko type 10, and its hidden blue rupee, En_Wonder_Item 0x1250).
    pub const fn actor_list(self) -> bool {
        matches!(self.kit(), crate::gameplay_objects::Kit::House | crate::gameplay_objects::Kit::Shop)
    }

    /// The scene's spawn list (12 bytes a spawn). Read from the scene's chunk (`scene_data`); valid until another scene's blobs are asked for.
    pub fn spawns(self) -> &'static [u8] {
        crate::scene_data::get(self).spawns
    }

    /// The scene's light settings (OENV); the same lifetime as [`SceneId::spawns`].
    pub fn env(self) -> &'static [u8] {
        crate::scene_data::get(self).env
    }

    /// The scene's fixed camera (empty when it plays under the follow camera); the same lifetime as [`SceneId::spawns`].
    pub fn bgcam(self) -> &'static [u8] {
        crate::scene_data::get(self).bgcam
    }
}

// The manifest tables: SceneId consts and accessors, bundle rows, the entrance table and the named entrances.
include!("scene_table.rs");

#[derive(Clone, Copy)]
pub struct Transition {
    pub entrance: Entrance,
    pub tick: u32,
    pub loaded: bool,
    /// Set for a scene exit Link walked onto (`Player_HandleExitsAndVoids`): the stick he holds. Until the new scene is built the camera
    /// is held (`CAM_SET_SCENE_TRANSITION`) and he walks on at that stick (`Player_Action_80845CA4` at `entranceSpeed`).
    pub walk: Option<u8>,
}

impl Transition {
    pub const fn new(entrance: Entrance) -> Self {
        Self {
            entrance,
            tick: 0,
            loaded: false,
            walk: None,
        }
    }

    pub fn advance(&mut self) {
        self.tick += 1;
    }

    pub const fn at_black(self) -> bool {
        self.tick == self.entrance.fade.ticks()
    }

    /// At black with the new scene not built: its load failed and waits for a retry. The old scene's owners are retired, so nothing
    /// of either scene's script may run.
    pub const fn held_at_black(self) -> bool {
        self.at_black() && !self.loaded
    }

    /// The new scene is built (`Play_Init` has run): its actors update while the fade comes back in.
    pub const fn is_loaded(self) -> bool {
        self.loaded
    }

    pub const fn done(self) -> bool {
        self.loaded && self.tick >= self.entrance.fade.total_ticks()
    }
}

/// Narrow ownership of the existing interior-to-Kokiri black handoff.
/// Failure has no live departing scene to roll back to.
pub struct RetiredReturn { retryable: bool, admitted: bool }
impl RetiredReturn {
    pub const fn new() -> Self { Self { retryable: false, admitted: false } }
    pub fn failed(&mut self, retryable: bool) { self.retryable = retryable; }
    pub fn retry(&self, fresh_cross: bool) -> bool { !self.admitted && self.retryable && fresh_cross }
    pub fn admitted(&mut self) { self.admitted = true; self.retryable = false; }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_return_retry_and_measured_peak() {
        let mut owner = RetiredReturn::new();
        owner.failed(true);
        assert!(!owner.retry(false));
        assert!(owner.retry(true));
        owner.failed(false); // poisoned DMA cannot reuse released/staged bytes
        assert!(!owner.retry(true));
        owner.failed(true);
        owner.admitted();
        assert!(!owner.retry(true));
        // Retained forest base + both-image/window tail + complete CD staging.
        // Both Shop and House release to the same pre-interior forest mark.
        for old_assets in [1_003_520, 798_720] {
            let retired = old_assets - 624_640;
            let peak = old_assets - retired + 67_752 + 63_488;
            assert_eq!(peak, 755_880);
            assert!(peak <= 1_105_920);
        }
        // House may already have Forest admitted and has no Shop lease to retire.
        let mut house = RetiredReturn::new();
        house.admitted();
        assert!(!house.retry(true));
        let peak = 624_640 + 67_752 + 63_488;
        assert_eq!(peak, 755_880);
        assert!(peak <= 1_105_920);
        assert!(1_003_520 + 67_752 + 57_344 > 1_105_920);
    }

    #[test]
    fn native_shop_pair_retains_exact_original_routing() {
        assert_eq!(resolve(SceneId::Kokiri, 0x0c1), Some(SHOP_FROM_KOKIRI));
        assert_eq!(resolve(SceneId::KokiriShop, 0x266), Some(KOKIRI_FROM_SHOP));
        assert_eq!(KOKIRI_FROM_SHOP.spawn, 4);
        assert_eq!(SHOP_FROM_KOKIRI.spawn, 0);
        assert_eq!(SHOP_FROM_KOKIRI.fade, Fade::FastBlack);
        assert_eq!(SceneId::KokiriShop.original_id(), 0x2d);
        assert_eq!(resolve(SceneId::LinkHome, 0x7ffe), None); // an entrance of no manifest scene
        // The shop's girl (En_Ko type 10) is targeted and talked to as a house Kokiri is.
        assert!(kokiri_interactions_active(SceneId::KokiriShop, false) && SceneId::KokiriShop.actor_list() && !SceneId::KokiriShop.house());
    }

    #[test]
    fn the_deku_tree_mouth_and_its_exit_route_to_the_original_entrances() {
        // entrance_table.h: 0x000 is Inside the Deku Tree (spawn 0, black), 0x209 is Kokiri
        // spawn 1 (white). spot04's exit list entry 0 and ydan's entry 0 carry exactly these.
        assert_eq!(resolve(SceneId::Kokiri, 0x000), Some(DEKU_FROM_KOKIRI));
        assert_eq!(resolve(SceneId::DekuTree, 0x209), Some(KOKIRI_FROM_DEKU));
        assert_eq!((DEKU_FROM_KOKIRI.scene, DEKU_FROM_KOKIRI.spawn), (SceneId::DekuTree, 0));
        assert_eq!(DEKU_FROM_KOKIRI.fade, Fade::Black);
        assert_eq!((KOKIRI_FROM_DEKU.scene, KOKIRI_FROM_DEKU.spawn), (SceneId::Kokiri, 1));
        assert_eq!(KOKIRI_FROM_DEKU.fade, Fade::White);
        assert_eq!(SceneId::DekuTree.original_id(), 0x00);
        // The index alone decides, as in the original: the exit list of the scene Link stands in produced it.
        assert_eq!(resolve(SceneId::DekuTree, 0x000), Some(DEKU_FROM_KOKIRI));
        assert_eq!(resolve(SceneId::DekuTree, 0x40f), Some(DEKU_BOSS_FROM_TREE));
        assert_eq!(resolve(SceneId::DekuBoss, 0x252), Some(TREE_FROM_BOSS));
        assert_eq!((SceneId::DekuBoss.original_id(), spawn_room(SceneId::DekuBoss, 0), spawn_room(SceneId::DekuTree, 1)), (0x11, 1, 9));
        // Continue inside the tree reloads the tree at its entrance.
        assert_eq!(respawn(0x000).map(|e| (e.scene, e.spawn)), Some((SceneId::DekuTree, 0)));
        assert_eq!(spawn_room(KOKIRI_FROM_DEKU.scene, KOKIRI_FROM_DEKU.spawn), 1);
        assert_eq!(spawn_room(KOKIRI_FROM_HOUSE.scene, KOKIRI_FROM_HOUSE.spawn), 0);
        assert_eq!(spawn_room(KOKIRI_FROM_SHOP.scene, KOKIRI_FROM_SHOP.spawn), 0);
        assert_eq!(spawn_room(DEKU_FROM_KOKIRI.scene, DEKU_FROM_KOKIRI.spawn), 0);
        assert!(SceneId::DekuTree.follow_camera() && SceneId::Kokiri.follow_camera());
        assert!(!SceneId::LinkHome.follow_camera() && !SceneId::KokiriShop.follow_camera());
        assert!(!kokiri_interactions_active(SceneId::DekuTree, false));
    }

    #[test]
    fn slot_bundle_loads_the_spawn_room() {
        // Saria's farewell keeps ENTR_LOST_WOODS_9's spawn (9, room 5: the bridge); the slot takes room 5's mesh, chunk 340 + 5.
        let bridge = entrance(0x05E0).unwrap();
        let lost_woods = SceneId::LostWoods.bundle();
        assert_eq!((bridge.scene, spawn_room(bridge.scene, bridge.spawn)), (SceneId::LostWoods, 5));
        assert_eq!(lost_woods.rooms[0] + u32::from(lost_woods.slot_room(5)), 345);
        // The Deku Tree loads room 0 and streams its start room afterwards (change_tree_room).
        assert_eq!(SceneId::DekuTree.bundle().slot_room(spawn_room(SceneId::DekuTree, 1)), 0);
    }

    #[test]
    fn round_trip_uses_distinct_door_spawns() {
        assert_eq!(resolve(SceneId::Kokiri, 626), Some(HOUSE_FROM_KOKIRI));
        assert_eq!(resolve(SceneId::LinkHome, 529), Some(KOKIRI_FROM_HOUSE));
        assert_eq!(resolve(SceneId::Kokiri, 0x7ffe), None);
    }

    #[test]
    fn the_kokiri_houses_route_through_the_decomp_doors() {
        // spot04's exit list holds 0x0C9, 0x09C, 0x433, 0x437 (the four house doors); each house's exit list holds the way back
        // (entrance_table.h: 0x26A, 0x33C, 0x443, 0x447 are Kokiri spawns 5, 8, 9, 10). Every door fades fast and starts at spawn 0.
        for (into, house, out, spawn) in [
            (0x0c9, SceneId::KnowItAllHouse, 0x26a, 5),
            (0x09c, SceneId::TwinsHouse, 0x33c, 8),
            (0x433, SceneId::MidoHouse, 0x443, 9),
            (0x437, SceneId::SariaHouse, 0x447, 10),
        ] {
            let door = resolve(SceneId::Kokiri, into).unwrap();
            assert_eq!((door.scene, door.spawn, door.fade), (house, 0, Fade::FastBlack));
            let back = resolve(house, out).unwrap();
            assert_eq!((back.scene, back.spawn, back.fade), (SceneId::Kokiri, spawn, Fade::FastBlack));
            assert_eq!(spawn_room(SceneId::Kokiri, spawn), 0);
            assert!(!house.follow_camera() && house.bundle().kind == BundleKind::Interior);
            assert!(house.house() && kokiri_interactions_active(house, false));
        }
        assert_eq!(
            [SceneId::KnowItAllHouse, SceneId::TwinsHouse, SceneId::MidoHouse, SceneId::SariaHouse].map(SceneId::original_id),
            [0x26, 0x27, 0x28, 0x29]
        );
    }

    #[test]
    fn fade_reaches_black_before_scene_swap() {
        let f = Fade::Black;
        assert_eq!(f.opacity(0), 0);
        assert_eq!(f.opacity(10), 127);
        assert_eq!(f.opacity(20), 255);
        assert_eq!(f.opacity(30), 128); // 255 - 127: TransitionFade_Update's fade-in half
        assert_eq!(f.opacity(40), 0);
    }

    #[test]
    fn the_card_is_clear_for_the_delay_rises_ten_a_tick_holds_and_falls_thirty_a_tick() {
        // The alpha `t` ticks after the arrival's start.
        let alpha = |t: u32| (0..t).fold(TitleCard::CLEAR.start(20), |c, _| c.update()).alpha;
        assert_eq!((alpha(0), alpha(18)), (0, 0));
        assert_eq!((alpha(19), alpha(20), alpha(44)), (10, 20, 255));
        assert_eq!((alpha(60), alpha(97)), (255, 255));
        assert_eq!(alpha(98), 225);
        assert_eq!((alpha(105), alpha(106), alpha(200)), (15, 0, 0));
        // The boss card: no delay, intensity twice as fast.
        let boss = TitleCard::CLEAR.start(0);
        assert_eq!((boss.alpha, boss.intensity), (10, 20));
    }

    #[test]
    fn the_fast_fade_runs_seven_ticks_each_way() {
        // z_play.c: transFadeDuration 20 for TRANS_TYPE_FADE_BLACK_FAST, z_fbdemo_fade.c: the timer gains R_UPDATE_RATE (3) a tick.
        assert_eq!((Fade::FastBlack.ticks(), Fade::Black.ticks(), Fade::White.ticks()), (7, 20, 20));
        assert_eq!(Fade::FastBlack.opacity(1), 38); // 255 * 3 / 20
        assert_eq!(Fade::FastBlack.opacity(6), 229);
        assert_eq!(Fade::FastBlack.opacity(7), 255);
        assert_eq!(Fade::FastBlack.opacity(8), 255 - 38);
        assert_eq!(Fade::FastBlack.opacity(14), 0);
    }

    #[test]
    fn only_the_entrances_the_original_flags_show_a_place_name() {
        // entrance_table.h: 0x211 (forest from the house) and 0x0c1 (shop) show it, 0x266 (forest from the shop) does not.
        assert!(KOKIRI_FROM_HOUSE.title && SHOP_FROM_KOKIRI.title && DEKU_FROM_KOKIRI.title);
        assert!(!KOKIRI_FROM_SHOP.title && !respawn(0x266).unwrap().title);
        // Continue (respawnFlag -2) shows it where the entrance does.
        assert!(respawn(0x211).unwrap().title && respawn(0x000).unwrap().title == DEKU_FROM_KOKIRI.title);
    }

    #[test]
    fn transition_loads_once_at_black() {
        // The house doors fade fast (7 ticks); the Deku Tree's mouth fades slowly (20).
        for (entrance, ticks) in [(HOUSE_FROM_KOKIRI, 7), (DEKU_FROM_KOKIRI, 20)] {
            let mut t = Transition::new(entrance);
            for _ in 0..ticks {
                t.advance();
            }
            assert!(t.at_black());
            assert!(!t.done());
            t.loaded = true;
            t.advance();
            assert!(!t.at_black());
            for _ in 0..ticks - 1 {
                t.advance();
            }
            assert!(t.done());
        }
    }

    #[test]
    fn retained_kokiri_actors_are_inert_in_house_and_during_handoff() {
        assert!(kokiri_interactions_active(SceneId::Kokiri, false));
        assert!(!kokiri_interactions_active(SceneId::Kokiri, true));
        // Link's House is a house too (its actor list runs on the Forest owner).
        assert!(kokiri_interactions_active(SceneId::LinkHome, false));
        assert!(!kokiri_interactions_active(SceneId::LinkHome, true));
    }
}
