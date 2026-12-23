//! Resident jump veneers for the typed overlay calls.
//!
//! A lease used to patch every typed call site and trap it again afterwards, each patch a
//! gated instruction-cache flush that waits for the GPU walk. With veneers the final-link
//! packer (`overlay-compose --veneers OOT_<OWNER>_VENEERS`) routes every shipped site through a
//! resident record of this table, and a lease only stores the module entry into the record's
//! target word and the trap back afterwards: no code word changes, so only an image install
//! flushes the instruction cache.
//!
//! Veneer `i` of an owner's table belongs to record `i` of its published call table. The packer
//! writes those records in export order, not in selector order: `Registry::bind_calls` finds
//! each selector's entry once, when the owner is installed.
use super::admission::Scene;
use super::{calls, camera_profile, collision_engine, dungeon, hud_profile, karebaba_profile};
use super::{arrow, door, lift, villager, sword, prologue, eggs, story, world, pause, room, dive, ocarina, gohma, nightmare, player_action_profile, puzzles, skulltula, skullwall, treasure_light_profile};
use psx_residency::arena::PackedVeneer;

/// Declares one owner's table in resident `.data` (the packer overwrites it in the final
/// ELF, so it must not live in `.bss`; the symbol is the one `prepare_plan.py` names).
macro_rules! veneer_table {
    ($name:ident, $count:expr) => {
        #[used]
        #[no_mangle]
        #[cfg_attr(target_arch = "mips", link_section = ".data.oot_actor_veneers")]
        static mut $name: [PackedVeneer; $count] = [PackedVeneer::PLACEHOLDER; $count];
    };
}

veneer_table!(OOT_FOREST_VENEERS, calls::FOREST_CALL_COUNT);
veneer_table!(OOT_SHOP_VENEERS, calls::SHOP_CALL_COUNT);
veneer_table!(OOT_MODE_VENEERS, calls::MODE_CALL_COUNT);
veneer_table!(OOT_PLAYER_VENEERS, calls::PLAYER_CALL_COUNT);
veneer_table!(OOT_TREEMOUTH_VENEERS, calls::TREEMOUTH_CALL_COUNT);
veneer_table!(OOT_BOX_VENEERS, calls::BOX_CALL_COUNT);
veneer_table!(OOT_EN_KAREBABA_VENEERS, karebaba_profile::CALL_COUNT);
veneer_table!(
    OOT_TREASURE_LIGHT_VENEERS,
    treasure_light_profile::CALL_COUNT
);
veneer_table!(OOT_CAMERA_VENEERS, camera_profile::CALL_COUNT);
veneer_table!(OOT_COLLISION_ENGINE_VENEERS, collision_engine::CALL_COUNT);
veneer_table!(OOT_PLAYER_ACTION_VENEERS, player_action_profile::CALL_COUNT);
veneer_table!(OOT_HUD_VENEERS, hud_profile::CALL_COUNT);
veneer_table!(OOT_DUNGEON_VENEERS, dungeon::CALL_COUNT);
veneer_table!(OOT_SKULLTULA_VENEERS, skulltula::CALL_COUNT);
veneer_table!(OOT_SKULLWALL_VENEERS, skullwall::CALL_COUNT);
veneer_table!(OOT_DOOR_VENEERS, door::CALL_COUNT);
veneer_table!(OOT_GOHMA_VENEERS, gohma::CALL_COUNT);
veneer_table!(OOT_NIGHTMARE_VENEERS, nightmare::CALL_COUNT);
veneer_table!(OOT_PUZZLES_VENEERS, puzzles::CALL_COUNT);
veneer_table!(OOT_ARROW_VENEERS, arrow::CALL_COUNT);
veneer_table!(OOT_PAUSE_VENEERS, pause::CALL_COUNT);
veneer_table!(OOT_LIFT_VENEERS, lift::CALL_COUNT);
veneer_table!(OOT_VILLAGER_VENEERS, villager::CALL_COUNT);
veneer_table!(OOT_SWORD_VENEERS, sword::CALL_COUNT);
veneer_table!(OOT_WORLD_VENEERS, world::CALL_COUNT);
veneer_table!(OOT_ROOM_VENEERS, room::CALL_COUNT);
veneer_table!(OOT_DIVE_VENEERS, dive::CALL_COUNT);
veneer_table!(OOT_PROLOGUE_VENEERS, prologue::CALL_COUNT);
veneer_table!(OOT_EGGS_VENEERS, eggs::CALL_COUNT);
veneer_table!(OOT_STORY_VENEERS, story::CALL_COUNT);
veneer_table!(OOT_OCARINA_VENEERS, ocarina::CALL_COUNT);

/// The first record of `scene`'s veneer table. It holds exactly as many records as the
/// owner has calls.
pub fn table(scene: Scene) -> *mut PackedVeneer {
    use core::ptr::addr_of_mut;
    match scene {
        Scene::Forest => addr_of_mut!(OOT_FOREST_VENEERS).cast(),
        Scene::Shop => addr_of_mut!(OOT_SHOP_VENEERS).cast(),
        Scene::Dungeon => addr_of_mut!(OOT_DUNGEON_VENEERS).cast(),
        Scene::Mode => addr_of_mut!(OOT_MODE_VENEERS).cast(),
        Scene::Player => addr_of_mut!(OOT_PLAYER_VENEERS).cast(),
        Scene::Treemouth => addr_of_mut!(OOT_TREEMOUTH_VENEERS).cast(),
        Scene::Box => addr_of_mut!(OOT_BOX_VENEERS).cast(),
        Scene::Karebaba => addr_of_mut!(OOT_EN_KAREBABA_VENEERS).cast(),
        Scene::TreasureLight => addr_of_mut!(OOT_TREASURE_LIGHT_VENEERS).cast(),
        Scene::Camera => addr_of_mut!(OOT_CAMERA_VENEERS).cast(),
        Scene::CollisionEngine => addr_of_mut!(OOT_COLLISION_ENGINE_VENEERS).cast(),
        Scene::PlayerAction => addr_of_mut!(OOT_PLAYER_ACTION_VENEERS).cast(),
        Scene::Hud => addr_of_mut!(OOT_HUD_VENEERS).cast(),
        Scene::Skulltula => addr_of_mut!(OOT_SKULLTULA_VENEERS).cast(),
        Scene::Skullwall => addr_of_mut!(OOT_SKULLWALL_VENEERS).cast(),
        Scene::Door => addr_of_mut!(OOT_DOOR_VENEERS).cast(),
        Scene::Gohma => addr_of_mut!(OOT_GOHMA_VENEERS).cast(),
        Scene::Nightmare => addr_of_mut!(OOT_NIGHTMARE_VENEERS).cast(),
        Scene::Puzzles => addr_of_mut!(OOT_PUZZLES_VENEERS).cast(),
        Scene::Arrow => addr_of_mut!(OOT_ARROW_VENEERS).cast(),
        Scene::Pause => addr_of_mut!(OOT_PAUSE_VENEERS).cast(),
        Scene::Lift => addr_of_mut!(OOT_LIFT_VENEERS).cast(),
        Scene::Villager => addr_of_mut!(OOT_VILLAGER_VENEERS).cast(),
        Scene::Sword => addr_of_mut!(OOT_SWORD_VENEERS).cast(),
        Scene::World => addr_of_mut!(OOT_WORLD_VENEERS).cast(),
        Scene::Room => addr_of_mut!(OOT_ROOM_VENEERS).cast(),
        Scene::Dive => addr_of_mut!(OOT_DIVE_VENEERS).cast(),
        Scene::Prologue => addr_of_mut!(OOT_PROLOGUE_VENEERS).cast(),
        Scene::Eggs => addr_of_mut!(OOT_EGGS_VENEERS).cast(),
        Scene::Story => addr_of_mut!(OOT_STORY_VENEERS).cast(),
        Scene::Ocarina => addr_of_mut!(OOT_OCARINA_VENEERS).cast(),
    }
}
