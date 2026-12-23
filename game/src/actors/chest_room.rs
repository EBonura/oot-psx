//! Active-room ordinary Kokiri sword chest. Placements come from OACT, and
//! reentry rebuilds opening state from the scene treasure flags.

use super::{chest, Entry, Oact};
use crate::{player::Player, save::ActiveSceneFlags};

pub struct PlacedChest {
    pub entry: Entry,
    pub placement: u16,
    pub state: chest::Chest,
}

pub struct ChestRoom {
    pub scene: u8,
    pub room: u8,
    pub chest: Option<PlacedChest>,
}

impl ChestRoom {
    pub fn empty(scene: u8, room: u8) -> Self {
        Self {
            scene,
            room,
            chest: None,
        }
    }

    pub fn from_oact(
        scene: u8,
        room: u8,
        actors: &Oact<'_>,
        flags: &ActiveSceneFlags,
    ) -> Result<Self, &'static str> {
        let mut out = Self::empty(scene, room);
        if scene != 0x55 || room != 2 {
            return Ok(out);
        }
        for (index, entry) in actors.entries().iter().enumerate() {
            if entry.id != 0x000a || entry.params != 0x04e0 {
                continue;
            }
            if out.chest.is_some() || index > u16::MAX as usize {
                return Err("unsupported chest placement count");
            }
            out.chest = Some(PlacedChest {
                entry: *entry,
                placement: index as u16,
                state: chest::Chest::new(entry.params, flags).map_err(|_| "invalid chest flags")?,
            });
        }
        if out.chest.is_none() {
            return Err("missing original sword chest placement");
        }
        Ok(out)
    }

    pub fn offers(&self, player: &Player, scene: u8, room: u8) -> bool {
        if self.scene != scene || self.room != room {
            return false;
        }
        let Some(chest) = self.chest.as_ref() else {
            return false;
        };
        chest.state.offers_at(chest.entry.pos().map(|v| v*256), chest.entry.rot_y,
            player.pos, player.shape_yaw)
    }
}
