//! Original scene room/collision ownership. The common Child model and numeric
//! Dyna registry precede this mark; all scene/model loans retire before release.
use crate::{collision::Col, loader, prm::Prm};
pub struct ForestBundle {
    pub mark: usize,
    pub rooms: [&'static [u8]; 3],
    pub collision: &'static [u8],
    /// The Deku Tree's room slot: every room mesh streams into it in turn (`loader::load_into`). Empty in the forest.
    pub slot: Option<&'static mut [u32]>,
}
// The world slab Gohma's lair reserves in its bundle (`slab_sectors` of its manifest row) must hold `gohma_world::World`.
const _: () = assert!(
    crate::gohma_world::WORLD_WORDS <= crate::scene_runtime::SceneId::DekuBoss.bundle().slab_sectors as usize * loader::SECTOR_WORDS
);
/// Loads a scene's bundle as its manifest row (`scenes/scenes.toml`, `SceneId::bundle`) says. The shapes are the three
/// the port has: resident rooms (the forest, Gohma's lair), rooms streamed through one slot (the Deku Tree: the slot is
/// the largest room mesh, `slot_sectors`, `make arena-check` fails if a packed room outgrows it) and, for the
/// interiors, nothing here (the interior owner loads them). Chunk ids match the Makefile pack list.
///
/// * Resident: the room meshes (the third `rooms` entry is the scene's transition actors when it has them), then the
///   collision; a lair also reserves its world slab first. With `vram_rooms` the rooms' textures go to VRAM and the rooms keep
///   the rest (`vram::room_set_settle`) before the collision loads.
/// * Slot: the slot and the scrubs' world sector first, then the start room (`BundleDesc::slot_room`) into the slot, the collision,
///   and the scene's transition actors (they ride in `rooms[1]`).
///
/// `room` is the room the entrance's spawn starts in (`Spawn::room`, `scene_runtime::spawn_room`).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
#[optimize(size)]
pub fn load(scene: crate::scene_runtime::SceneId, room: u8) -> Result<ForestBundle, loader::LoadError> {
    use crate::scene_runtime::{BundleKind, Slab};
    let desc = scene.bundle();
    let mark = loader::mark();
    let result = (|| {
        match desc.kind {
            BundleKind::Slot => {
                // The room slot, then the sector the Deku scrubs' world lives in (`hintnuts_world`).
                let slot_words = desc.slot_sectors as usize * loader::SECTOR_WORDS;
                let whole = loader::reserve_scene_words(slot_words + crate::hintnuts_world::WORLD_WORDS)?;
                let (slot, world) = whole.split_at_mut(slot_words);
                crate::hintnuts_world::bind_memory(Some(world));
                // Play_Init loads the spawn's room (`Room_SetupFirstRoom`): Saria's farewell starts on the Lost Woods bridge, room 5.
                let first = desc.slot_room(room);
                let id = desc.rooms[0] + u32::from(first);
                // A streaming slot keeps the room's mesh and tables only; its textures go to VRAM from the whole chunk, read above it for the moment.
                let room = if desc.stream_textures { crate::room_stream::whole(id, &mut *slot)? } else { loader::load_into(id, &mut *slot)? };
                #[cfg(feature = "gatelock")]
                unsafe { OOT_BUNDLE_ROOM = u32::from(first); }
                let collision = loader::load_result(desc.col)?;
                // The scene's transition actors (TRN) ride in the unused rooms[1].
                let joints = loader::load_result(desc.trn)?;
                Prm::new(room).ok_or(loader::LoadError::Format)?;
                Col::new(collision).ok_or(loader::LoadError::Format)?;
                Ok(ForestBundle { mark, rooms: [room, joints, &[]], collision, slot: Some(slot) })
            }
            _ => {
                let slab = match desc.slab {
                    Slab::Gohma => Some(loader::reserve_scene_words(desc.slab_sectors as usize * loader::SECTOR_WORDS)?),
                    _ => None,
                };
                let mut rooms: [&'static [u8]; 3] = [&[], &[], &[]];
                for (i, room) in rooms.iter_mut().enumerate().take(desc.room_count as usize) {
                    *room = loader::load_result(desc.rooms[i])?;
                }
                // Every room's textures into VRAM now; the rooms keep the rest, packed, and the collision loads above them.
                if desc.vram_rooms {
                    crate::vram::room_set_settle(&mut rooms[..desc.room_count as usize], 0, 0)?;
                }
                if desc.trn != 0 {
                    rooms[desc.room_count as usize] = loader::load_result(desc.trn)?;
                }
                let collision = loader::load_result(desc.col)?;
                for bytes in rooms.iter().take(desc.room_count as usize) {
                    Prm::new(bytes).ok_or(loader::LoadError::Format)?;
                }
                Col::new(collision).ok_or(loader::LoadError::Format)?;
                Ok(ForestBundle { mark, rooms, collision, slot: slab })
            }
        }
    })();
    if result.is_err() {
        loader::release(mark);
    }
    result
}
/// Gate builds: the room whose mesh the last slot bundle load put in the slot (the room drawn on arrival).
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_BUNDLE_ROOM: u32 = 0;

/// Absence is a real cached/loading epoch, never a fabricated fallback model.
/// Drawing can borrow only after the transaction commits a live scene.
pub struct ScenePrm(Option<Prm<'static>>);
impl ScenePrm {
    #[inline(always)]
    pub fn live(prm: Prm<'static>) -> Self {
        Self(Some(prm))
    }
    #[inline(always)]
    pub fn clear(&mut self) {
        self.0 = None;
    }
    #[inline(always)]
    pub fn is_live(&self) -> bool {
        self.0.is_some()
    }
}
impl core::ops::Deref for ScenePrm {
    type Target = Prm<'static>;
    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.0
            .as_ref()
            .expect("scene drawable only after complete admission")
    }
}
