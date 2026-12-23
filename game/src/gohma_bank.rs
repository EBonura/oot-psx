//! Gohma's cooked bank (`GMB1`, `tools/oot-extract/src/gohma.rs`): the 85 limb skeleton as a plain table, the clips in their
//! static/dynamic form and the meshes as SKM parts of at most 32 limb entries, each entry drawn under one skeleton limb.
//! The Mode owner parses it once with the rest of the boss kit, so the parser costs no resident code.
use crate::skeleton::Skm;

pub const LIMBS: usize = 85;
/// Joint values of one frame: the root translation and three angles per limb.
pub const VALUES: usize = 3 + LIMBS * 3;
pub const MAX_PARTS: usize = 6;
pub const MAX_BYTES: usize = 131072;
const MASK_BYTES: usize = 36;

/// Clips, in the order of the cook (`gohma::ANIMATIONS`).
pub const ANIM_STAND: u8 = 0;
pub const ANIM_HANG: u8 = 1;
pub const ANIM_WALK: u8 = 2;
pub const ANIM_PREPARE_EGGS: u8 = 3;
pub const ANIM_ATTACK: u8 = 4;
pub const ANIM_REST_AFTER_ATTACK: u8 = 5;
pub const ANIM_RECOVER_AFTER_ATTACK: u8 = 6;
pub const ANIM_CRASH: u8 = 7;
pub const ANIM_LAND: u8 = 8;
pub const ANIM_CLIMB: u8 = 9;
pub const ANIM_DAMAGE: u8 = 10;
pub const ANIM_DEATH: u8 = 11;
pub const ANIM_PREPARE_ATTACK: u8 = 12;
pub const ANIM_STUNNED: u8 = 13;
pub const ANIM_INITIAL_LANDING: u8 = 14;
pub const ANIM_EYE_ROLL: u8 = 15;
pub const ANIM_LAY_EGGS: u8 = 16;
pub const ANIM_IDLE_CROUCHED: u8 = 17;
pub const ANIM_WALK_CROUCHED: u8 = 18;

/// What a part's faces are modulated by (see the cook): its CLUT is the one the actor tints.
pub const CLASS_SHADE: u8 = 0;
pub const CLASS_ENV: u8 = 1;
pub const CLASS_EYE: u8 = 2;
pub const CLASS_IRIS: u8 = 3;

#[derive(Clone, Copy)]
pub struct LimbRow {
    pub joint: [i16; 3],
    pub child: u8,
    pub sibling: u8,
}

#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub skm: Skm<'a>,
    pub class: u8,
    pub limbs: u8,
    pub map: [u8; 32],
}

pub struct Bank<'a> {
    bytes: &'a [u8],
    limb_table: usize,
    anim_table: usize,
    pub anims: u8,
    pub parts: [Option<Part<'a>>; MAX_PARTS],
}

// Only the gohma image calls it: linked there, not in the resident code.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")]
#[cfg_attr(target_arch = "mips", inline(never))]
fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    psx_math::le::get_u16(b, at)
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    psx_math::le::get_u32(b, at)
}

impl<'a> Bank<'a> {
    /// Parse `bytes` into the bank at `dest` (the lair's world slab), part by part: a `Bank` by value is 0.8 KB, twice, of the scene
    /// load's stack. `false` for bytes that are not a bank.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")]
    pub fn new_at(dest: *mut Bank<'a>, bytes: &'a [u8]) -> bool {
        if bytes.len() < 24 || bytes.len() > MAX_BYTES || bytes.as_ptr() as usize % 4 != 0 || &bytes[..4] != b"GMB1" {
            return false;
        }
        let (limbs, anims, parts) = (bytes[4] as usize, bytes[5], bytes[6] as usize);
        let Some(declared) = u32_at(bytes, 20) else { return false };
        if limbs != LIMBS || anims == 0 || parts == 0 || parts > MAX_PARTS || declared as usize != bytes.len() {
            return false;
        }
        let (Some(limb_table), Some(anim_table), Some(part_table)) = (u32_at(bytes, 8), u32_at(bytes, 12), u32_at(bytes, 16)) else { return false };
        let (limb_table, anim_table, part_table) = (limb_table as usize, anim_table as usize, part_table as usize);
        if limb_table.saturating_add(LIMBS * 8) > bytes.len() || anim_table.saturating_add(anims as usize * 8) > bytes.len() {
            return false;
        }
        for clip in 0..anims as usize {
            let at = anim_table + clip * 8;
            let (Some(frames), Some(dynamic), Some(blob)) = (u16_at(bytes, at), u16_at(bytes, at + 2), u32_at(bytes, at + 4)) else { return false };
            let (frames, dynamic, blob) = (frames as usize, dynamic as usize, blob as usize);
            let end = blob.saturating_add(MASK_BYTES + VALUES.saturating_sub(dynamic) * 2 + 3).saturating_add(frames * dynamic * 2);
            if frames == 0 || dynamic > VALUES || blob % 4 != 0 || end > bytes.len() {
                return false;
            }
        }
        // SAFETY: `dest` is the storage of a `Bank` that nothing else uses; every field is written before the first read.
        unsafe {
            core::ptr::addr_of_mut!((*dest).bytes).write(bytes);
            core::ptr::addr_of_mut!((*dest).limb_table).write(limb_table);
            core::ptr::addr_of_mut!((*dest).anim_table).write(anim_table);
            core::ptr::addr_of_mut!((*dest).anims).write(anims);
            for slot in 0..MAX_PARTS { core::ptr::addr_of_mut!((*dest).parts[slot]).write(None); }
        }
        for index in 0..parts {
            let at = part_table + index * 44;
            let (Some(offset), Some(length)) = (u32_at(bytes, at), u32_at(bytes, at + 4)) else { return false };
            let (offset, length) = (offset as usize, length as usize);
            let (Some(&class), Some(&entries)) = (bytes.get(at + 8), bytes.get(at + 9)) else { return false };
            if offset % 4 != 0 || length % 4 != 0 || entries == 0 || entries > 32 || class > CLASS_IRIS {
                return false;
            }
            let Some(skm) = offset.checked_add(length).and_then(|end| bytes.get(offset..end)).and_then(Skm::new) else { return false };
            if skm.num_limbs != entries || skm.num_anims != 0 || skm.num_textures > 5 {
                return false;
            }
            // SAFETY: `index` is below `MAX_PARTS` (checked above); the part is written in place.
            unsafe {
                let part = core::ptr::addr_of_mut!((*dest).parts[index]);
                part.write(Some(Part { skm, class, limbs: entries, map: [0; 32] }));
                let Some(Part { map, .. }) = (*part).as_mut() else { return false };
                let Some(rows) = bytes.get(at + 12..at + 44) else { return false };
                map.copy_from_slice(rows);
                if map[..entries as usize].iter().any(|&l| l as usize >= LIMBS) {
                    return false;
                }
            }
        }
        true
    }

    /// The skeleton limb table row `i`.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")] // only the gohma image calls it (pad room)
    pub fn limb(&self, i: usize) -> LimbRow {
        let at = self.limb_table + i * 8;
        let b = &self.bytes[at..at + 8];
        LimbRow {
            joint: [psx_math::le::read_i16(b, 0), psx_math::le::read_i16(b, 2), psx_math::le::read_i16(b, 4)],
            child: b[6],
            sibling: b[7],
        }
    }

    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")] // only the gohma image calls it (pad room)
    pub fn frames(&self, clip: u8) -> Option<i32> {
        if clip >= self.anims {
            return None;
        }
        Some(i32::from(u16_at(self.bytes, self.anim_table + clip as usize * 8)?))
    }

    /// The joint values of `frame` of `clip`.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_gohma.text")]
    pub fn joints(&self, clip: u8, frame: usize) -> Option<[i16; VALUES]> {
        if clip >= self.anims {
            return None;
        }
        let at = self.anim_table + clip as usize * 8;
        let (frames, dynamic) = (u16_at(self.bytes, at)? as usize, u16_at(self.bytes, at + 2)? as usize);
        if frame >= frames {
            return None;
        }
        let blob = u32_at(self.bytes, at + 4)? as usize;
        let mask = self.bytes.get(blob..blob + MASK_BYTES)?;
        let statics = blob + MASK_BYTES;
        let dynamics = (statics + (VALUES - dynamic) * 2 + 3) & !3;
        let (mut s, mut d) = (statics, dynamics + frame * dynamic * 2);
        let mut out = [0i16; VALUES];
        for (i, value) in out.iter_mut().enumerate() {
            let p = if mask[i / 8] >> (i % 8) & 1 != 0 {
                d += 2;
                d - 2
            } else {
                s += 2;
                s - 2
            };
            *value = psx_math::le::get_i16(self.bytes, p)?;
        }
        Some(out)
    }
}

/// The SKM of part `index` of a bank the Mode owner already validated: the VRAM upload needs the textures of every part and
/// parses no more than this.
pub fn part_skm(bytes: &[u8], index: usize) -> Option<Skm<'_>> {
    if index >= usize::from(*bytes.get(6)?) { return None; }
    let at = u32_at(bytes, 16)? as usize + index * 44;
    let (offset, length) = (u32_at(bytes, at)? as usize, u32_at(bytes, at + 4)? as usize);
    Skm::new(bytes.get(offset..offset.checked_add(length)?)?)
}
