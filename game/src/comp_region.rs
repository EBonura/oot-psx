//! The 15bpp composite region (X 640..767, Y 0..255, `vram_map::COMP`): an animated room's composites (`texanim`) are placed in it
//! first, the treasure light's two 128x64 layers (Demo_Tre_Lgt, `chest_light_compositor`) below them. Pure placement, no VRAM access,
//! so the host tests place a cooked room's composites the way the game does.

/// The region's left edge (two 64-wide columns).
pub const PAGE_X: u16 = 640;
/// The region's height.
pub const REGION_H: u16 = 256;

/// Place a `w` x `h` composite in the region: two 64-px columns filled top
/// down, a 128-wide rect spanning both; each origin aligned to its own size
/// (the texture window needs it). `tops` are the columns' next free rows.
pub fn alloc_rect(tops: &mut [u16; 2], w: u16, h: u16) -> Option<(u16, u16)> {
    let align = |y: u16| (y + h - 1) / h * h;
    if w > 64 {
        let y = align(tops[0].max(tops[1]));
        if y + h > REGION_H {
            return None;
        }
        tops[0] = y + h;
        tops[1] = y + h;
        return Some((PAGE_X, y));
    }
    let col = if align(tops[0]) <= align(tops[1]) { 0 } else { 1 };
    let y = align(tops[col]);
    if y + h > REGION_H {
        return None;
    }
    tops[col] = y + h;
    Some((PAGE_X + 64 * col as u16, y))
}

/// Note a room composite already placed at `(x, y)`, `w` x `h`, in the columns' lowest used rows `tops`; `false` when it lies outside the region.
#[inline(always)]
pub fn note_placed(tops: &mut [u16; 2], x: u16, y: u16, w: u16, h: u16) -> bool {
    if x < PAGE_X || x + w > PAGE_X + 128 || y + h > REGION_H {
        return false;
    }
    if x < PAGE_X + 64 {
        tops[0] = tops[0].max(y + h);
    }
    if x + w > PAGE_X + 64 {
        tops[1] = tops[1].max(y + h);
    }
    true
}

/// The treasure light's two 128x64 layers below the room composites noted in `tops` ([`note_placed`]), or `None` when the room's
/// composites leave no room for them.
#[inline(always)]
pub fn treasure_pair(tops: &mut [u16; 2]) -> Option<[(u16, u16); 2]> {
    Some([alloc_rect(tops, 128, 64)?, alloc_rect(tops, 128, 64)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The composites `texanim::setup` places for a cooked room PRM: its `TANM` trailer's composite records (type 1, log2 width and
    /// height in bytes 2 and 3), at most eight, each 8..=128 texels a side, placed in record order (every source slot taken as valid,
    /// which places the most). `(x, y, w, h)` each.
    fn placed(prm: &[u8]) -> Vec<(u16, u16, u16, u16)> {
        let n = prm.len();
        let mut out = Vec::new();
        if n < 12 || &prm[n - 4..] != b"TANM" || u16::from_le_bytes([prm[n - 6], prm[n - 5]]) != 2 {
            return out;
        }
        let start = u32::from_le_bytes(prm[n - 12..n - 8].try_into().unwrap()) as usize;
        let count = u16::from_le_bytes([prm[n - 8], prm[n - 7]]) as usize;
        let mut tops = [0u16; 2];
        for e in prm[start..start + count * 48].chunks_exact(48) {
            if e[0] != 1 || out.len() == 8 {
                continue;
            }
            let (w, h) = (1u16 << e[2], 1u16 << e[3]);
            if !(8..=128).contains(&w) || !(8..=128).contains(&h) {
                continue;
            }
            if let Some((x, y)) = alloc_rect(&mut tops, w, h) {
                out.push((x, y, w, h));
            }
        }
        out
    }

    fn treasure_fits(room: &str) -> bool {
        let root = std::env::var("OOT_MIDO_DATA").expect("cooked data");
        let prm = std::fs::read(format!("{root}/rooms/{room}.prm")).unwrap();
        let mut tops = [0u16; 2];
        assert!(placed(&prm).iter().all(|&(x, y, w, h)| note_placed(&mut tops, x, y, w, h)));
        treasure_pair(&mut tops).is_some()
    }

    #[test]
    fn lobby_map_chest_needs_the_destination_composites_after_the_meadow() {
        let root = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
        let list = std::fs::read(root.join("scenes/ydan_room_0.oact")).unwrap();
        let placements = crate::actors::Oact::new(&list).unwrap();
        let map = placements.entries().iter().find(|e| {
            e.id == crate::chest_site::BOX_ACTOR && crate::chest_site::admitted(e.params)
        }).unwrap();
        assert_eq!((map.params, map.pos()), (0x0823, [333, 360, 253]));
        assert_eq!(crate::chest_site::kit_bundle(map.params).0, 253);

        let destinations = |room: &str| {
            let bytes = std::fs::read(root.join(format!("rooms/{room}.prm"))).unwrap();
            let mut tops = [0; 2];
            for (x, y, w, h) in placed(&bytes) {
                assert!(note_placed(&mut tops, x, y, w, h));
            }
            (tops, treasure_pair(&mut tops))
        };
        assert_eq!(destinations("spot04_room_1"), ([160, 128], None));
        assert_eq!(destinations("ydan_room_0"), ([0, 0], Some([(PAGE_X, 0), (PAGE_X, 64)])));
    }

    #[test]
    fn layers_go_below_the_room_composites() {
        // Kokiri Forest's room 0: the bark (32x32) and the two waters (64x64) end at rows 128 and 64; the light takes 128..256.
        let mut tops = [0u16; 2];
        let rooms: Vec<_> = [(32, 32), (64, 64), (64, 64)].iter().map(|&(w, h)| { let (x, y) = alloc_rect(&mut tops, w, h).unwrap(); (x, y, w, h) }).collect();
        let mut tops = [0u16; 2];
        assert!(rooms.iter().all(|&(x, y, w, h)| note_placed(&mut tops, x, y, w, h)));
        assert_eq!(treasure_pair(&mut tops), Some([(PAGE_X, 128), (PAGE_X, 192)]));
        // A 128x128 composite and a 32x32 one under it (the meadow's grass and bark) leave 64 rows: one layer, not two.
        let mut tops = [0u16; 2];
        assert_eq!(alloc_rect(&mut tops, 128, 128), Some((PAGE_X, 0)));
        assert_eq!(alloc_rect(&mut tops, 32, 32), Some((PAGE_X, 128)));
        assert_eq!(treasure_pair(&mut tops), None);
    }

    /// The Forest kit admits the treasure light's layers in every room it can (`Models::admit_chest_light_materials`) and goes on
    /// without them where the room's composites fill the region: that is never a room where a chest opens. Kokiri Forest's chest
    /// is room 2's; Lost Woods has none ported. The Deku Tree's chest rooms bind the light with their room kit and refuse a room
    /// without the space (`Models::bind_room_light`): every one of its rooms has it.
    #[test]
    fn forest_chest_rooms_leave_the_treasure_light_its_layers() {
        assert!(treasure_fits("spot04_room_2"), "Kokiri Forest's chest room");
        assert!(treasure_fits("spot04_room_0"));
        for room in 0..=11 {
            assert!(treasure_fits(&format!("ydan_room_{room}")), "Deku Tree room {room}");
        }
        for room in 0..=1 {
            assert!(treasure_fits(&format!("ydan_boss_room_{room}")), "Gohma's lair room {room}");
        }
        // The meadow (the Deku Tree's front, where the blue warp sets Link down) does not: a scene load or a room change into it
        // must not need the layers (the warp's arrival stayed on LOADING while it did).
        assert!(!treasure_fits("spot04_room_1"), "the meadow's composites leave the layers no room");
    }
}
