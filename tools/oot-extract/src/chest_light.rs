//! The treasure chest's light (Demo_Tre_Lgt, OBJECT_BOX): the curve skeleton's geometry cooked as a
//! PRM with the material descriptors the runtime composites per frame
//! (`game/src/actors/chest_light_geometry.rs`). The curve animation is [`crate::curve`].
//!
//! Layout: the PRM (geometry only), `CLIM` (chunk count, limb count, one `[limb, lod]` per chunk),
//! the `TCM1` material bank (two records and the raw 64x32 I8 source), then the PRM's length and
//! `CLEN`.
#[path = "../../../game/src/actors/chest_light_material.rs"]
pub mod material;

use crate::{dl::Extractor, rom::{Rom, Segments}};

/// The raw 64x32 I8 texture the two scrolling tiles sample, in the object.
const SOURCE: std::ops::Range<usize> = 0x4f80..0x5780;

/// Limbs in the order `SkelCurve_Draw` visits them: self, child subtree, then sibling.
fn draw_order(links: &[(u8, u8)]) -> Option<Vec<usize>> {
    let mut stack = vec![0usize];
    let mut order = Vec::new();
    while let Some(limb) = stack.pop() {
        if limb >= links.len() || order.contains(&limb) {
            return None;
        }
        order.push(limb);
        let (child, sibling) = links[limb];
        for next in [sibling, child] {
            if next != 255 {
                stack.push(next as usize);
            }
        }
    }
    (order.len() == links.len()).then_some(order)
}

/// Cook the geometry of every limb display list (both LODs) of the curve skeleton. `setup` is the
/// actor's draw setup (`Gfx_SetupDL_25Xlu`: six hex words as for `--actor-skm`).
pub fn extract_geometry(rom: &Rom, setup: crate::material::DrawSetup, curve: &[u8]) -> Option<Vec<u8>> {
    let object = rom.file_by_name("object_box").ok()?;
    let keep = rom.file_by_name("gameplay_keep").ok()?;
    let limbs = *curve.get(6)? as usize;
    // Limb records of the OCVL blob: child, sibling, pad, then two display list offsets.
    let record = |limb: usize| curve.get(16 + limb * 12..16 + limb * 12 + 12);
    let links: Vec<(u8, u8)> =
        (0..limbs).map(|l| record(l).map(|r| (r[0], r[1]))).collect::<Option<_>>()?;
    let order = draw_order(&links)?;
    let mut segments = Segments::new();
    segments.set(6, object.clone());
    segments.set(4, keep);
    let mut ex = Extractor::new(&segments);
    ex.configure_treasure_light(setup);
    let mut mapping = Vec::new();
    for &limb in &order {
        ex.treasure_light_limb(limb);
        for lod in 0..2 {
            let at = 4 + lod * 4;
            let offset = u32::from_le_bytes(record(limb)?[at..at + 4].try_into().ok()?);
            if offset == u32::MAX {
                continue;
            }
            let before = ex.chunks.len();
            ex.extract_object_dls(&[0x0600_0000u32.checked_add(offset)?]);
            // Each limb list owns one bounded mesh; an extra chunk is not silently flattened.
            if ex.chunks.len() != before + 1 {
                return None;
            }
            mapping.push([limb as u8, lod as u8]);
        }
    }
    if mapping.is_empty() || mapping.len() > usize::from(u16::MAX) || ex.treasure_materials.len() != 2 {
        return None;
    }
    // Geometry-only PRM: every textured triangle binds one of the two material destinations by
    // index; no baked image, mip or CLUT travels with the original I8 source.
    let materials = ex.treasure_materials.clone();
    for chunk in &mut ex.chunks {
        for tri in &mut chunk.tris {
            tri.tex_id = materials.iter().position(|m| m.texture == tri.tex_id)? as u8;
        }
    }
    let mut blob = crate::prm::write_prm(&ex.chunks, &[]);
    let start = u32::try_from(blob.len()).ok()?;
    blob.extend_from_slice(b"CLIM");
    blob.extend_from_slice(&(mapping.len() as u16).to_le_bytes());
    blob.extend_from_slice(&(limbs as u16).to_le_bytes());
    for record in mapping {
        blob.extend_from_slice(&record);
    }
    blob.extend_from_slice(b"TCM1");
    blob.extend_from_slice(&2u16.to_le_bytes());
    blob.extend_from_slice(&0u16.to_le_bytes());
    for (index, record) in materials.iter().enumerate() {
        let m = record.material;
        blob.extend_from_slice(&[index as u8, record.secondary as u8, m.primitive_lod, m.filter]);
        blob.extend_from_slice(&m.primitive);
        blob.extend_from_slice(&m.environment);
        blob.extend_from_slice(&[0, 0]);
        for tile in m.tiles {
            for axis in [tile.s, tile.t] {
                blob.extend_from_slice(&[axis.shift as u8, axis.mask, axis.mode]);
                blob.extend_from_slice(&axis.origin.to_le_bytes());
                blob.extend_from_slice(&axis.rate.to_le_bytes());
                blob.extend_from_slice(&axis.period.to_le_bytes());
            }
        }
    }
    blob.extend_from_slice(object.get(SOURCE)?);
    blob.extend_from_slice(&start.to_le_bytes());
    blob.extend_from_slice(b"CLEN");
    Some(blob)
}


#[cfg(test)]
mod tests {
    use super::draw_order;

    #[test]
    fn limbs_draw_self_child_subtree_then_sibling() {
        // 0 -> child 1; 1 -> child 3, sibling 2; 3 and 2 are leaves.
        let links = [(1, 255), (3, 2), (255, 255), (255, 255)];
        assert_eq!(draw_order(&links), Some(vec![0, 1, 3, 2]));
    }

    #[test]
    fn a_cycle_or_an_unreachable_limb_is_refused() {
        assert_eq!(draw_order(&[(0, 255)]), None);
        assert_eq!(draw_order(&[(255, 255), (255, 255)]), None);
    }
}
