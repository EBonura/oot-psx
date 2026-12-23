//! Curve skeleton animation (`SkelCurve`, `include/curve.h`) cooked to `OCVL` version 2, the
//! layout `game/src/actors/chest_curve.rs` reads: a 16 byte header (limb count, frame count),
//! one 12 byte limb record per limb (child, sibling, two display-list offsets), a 9 entry table per
//! limb (scale, rotation, position, each axis: key count and data offset) and then the data, in
//! table order: a constant is a word, a run of keys is `count` 12 byte records.
use crate::n64::{be_s16, be_u16, be_u32, seg_split};
use crate::rom::Rom;

/// Components per limb: scale xyz, rotation xyz, position xyz.
const COMPONENTS: usize = 9;

/// Cook the animation header at `anim_off` of the skeleton at `skel_off`, both in `object`, with
/// a play length of `frames` (default: the header's frame count).
pub fn extract(
    rom: &Rom,
    object: &str,
    skel_off: usize,
    anim_off: usize,
    frames: Option<u16>,
) -> Option<Vec<u8>> {
    let data = rom.file_by_name(object).ok()?;
    let at = |address: u32| -> Option<usize> {
        let (segment, offset) = seg_split(address);
        (segment == 6 && offset < data.len()).then_some(offset)
    };
    // CurveSkeletonHeader: limb pointer table, limb count.
    let table = at(be_u32(&data, skel_off))?;
    let limbs = usize::from(*data.get(skel_off + 4)?);
    if limbs == 0 || limbs > 32 {
        return None;
    }
    // CurveAnimationHeader: key counts, keys, constants, unused, frame count.
    let counts = at(be_u32(&data, anim_off))?;
    let keys = at(be_u32(&data, anim_off + 4))?;
    let constants = at(be_u32(&data, anim_off + 8))?;
    // The header's own frame count is not used by the game; the play length is the caller's.
    let frames = match frames {
        Some(frames) => frames,
        None => u16::try_from(be_s16(&data, anim_off + 14)).ok()?,
    };

    let mut out = b"OCVL".to_vec();
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&(limbs as u16).to_le_bytes());
    out.extend_from_slice(&frames.to_le_bytes());
    out.extend_from_slice(&[0; 6]);
    for limb in 0..limbs {
        let record = at(be_u32(&data, table + limb * 4))?;
        out.push(*data.get(record)?);
        out.push(*data.get(record + 1)?);
        out.extend_from_slice(&[0, 0]);
        for list in 0..2 {
            // A null display list is stored as all ones, a real one as its object offset.
            match be_u32(&data, record + 4 + list * 4) {
                0 => out.extend_from_slice(&u32::MAX.to_le_bytes()),
                address => out.extend_from_slice(&(at(address)? as u32).to_le_bytes()),
            }
        }
    }
    // The data starts after the per-component table; every offset is relative to the blob.
    let mut next = out.len() + limbs * COMPONENTS * 8;
    let mut payload = Vec::new();
    let (mut key_at, mut constant_at) = (keys, constants);
    for component in 0..limbs * COMPONENTS {
        let count = usize::from(*data.get(counts + component)?);
        out.extend_from_slice(&(count as u16).to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&(next as u32).to_le_bytes());
        if count == 0 {
            payload.extend_from_slice(&be_u16(&data, constant_at).to_le_bytes());
            payload.extend_from_slice(&[0, 0]);
            constant_at += 2;
            next += 4;
        } else {
            for _ in 0..count {
                payload.extend_from_slice(&be_u16(&data, key_at).to_le_bytes());
                for field in 0..3 {
                    payload.extend_from_slice(&be_u16(&data, key_at + 2 + field * 2).to_le_bytes());
                }
                payload.extend_from_slice(&be_u32(&data, key_at + 8).to_le_bytes());
                key_at += 12;
            }
            next += count * 12;
        }
    }
    out.extend_from_slice(&payload);
    Some(out)
}
