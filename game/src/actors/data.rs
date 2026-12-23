//! Shared zero-copy original room actor placement reader.

/// `Elf_Msg2`, a Navi spot Link targets and asks with C-up (`ElfMsg2_Init`: ACTOR_FLAG_ATTENTION_ENABLED | ACTOR_FLAG_TALK_WITH_C_UP).
pub const ELF_MSG2: u16 = 0x0173;

/// One `ElfMsg2_Update` of a live spot: `ElfMsg2_KillCheck` (dies with switch rot.y - 1, or with its own flag), then
/// `ElfMsg2_WaitForTextClose` (a talk it offered kills it as the text closes unless rot.z is 1). `talk` is its state, 0 idle,
/// 1 Navi's C-up text is its own (`here`), 2 that talk is open. `None`: the spot dies (the caller sets its flag, params bits 8..13,
/// unless 0x3F, as every kill path of z_elf_msg2.c does).
#[inline(always)]
pub fn elf_msg2_step(e: &Entry, talk: i32, talking: bool, here: bool, switch: impl Fn(u8) -> bool) -> Option<i32> {
    let flag = ((e.params >> 8) & 0x3F) as u8;
    let dies_with = (1..0x41).contains(&e.rot_y) && switch((e.rot_y - 1) as u8);
    if dies_with || (flag != 0x3F && switch(flag)) || (!talking && talk == 2 && e.rot_z != 1) {
        return None;
    }
    Some(if talking { if talk == 0 { 0 } else { 2 } } else { i32::from(here) })
}

/// One actor spawn, byte-for-byte as `tools/oot-extract/src/actor.rs` writes it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entry {
    /// OoT actor id (low 12 bits of the ROM id; the flag bits are masked off).
    pub id: u16,
    pub pos_x: i16,
    pub pos_y: i16,
    pub pos_z: i16,
    pub rot_x: i16,
    pub rot_y: i16,
    pub rot_z: i16,
    pub params: u16,
}

impl Entry {
    #[inline]
    pub fn pos(&self) -> [i32; 3] {
        [self.pos_x as i32, self.pos_y as i32, self.pos_z as i32]
    }
}

impl Entry {
    pub(super) const EMPTY: Entry = Entry {
        id: 0,
        pos_x: 0,
        pos_y: 0,
        pos_z: 0,
        rot_x: 0,
        rot_y: 0,
        rot_z: 0,
        params: 0,
    };
}

const MAGIC: &[u8; 4] = b"OACT";
const HEADER_SIZE: usize = 8;
const ENTRY_SIZE: usize = 16;

/// A parsed, borrowed view over an OACT blob.
pub struct Oact<'a> {
    bytes: &'a [u8],
    pub count: u16,
}

impl<'a> Oact<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Oact<'a>> {
        if bytes.len() < HEADER_SIZE || bytes.as_ptr() as usize % 4 != 0 || &bytes[0..4] != MAGIC {
            return None;
        }
        let count = u16::from_le_bytes([bytes[6], bytes[7]]);
        if bytes.len() < HEADER_SIZE + count as usize * ENTRY_SIZE {
            return None;
        }
        Some(Oact { bytes, count })
    }

    #[inline]
    pub fn entries(&self) -> &'a [Entry] {
        // SAFETY: offset 8 is 4-aligned; base is 4-aligned (checked in `new`);
        // `Entry` is repr(C), 16 bytes, align 2; `new` verified the byte count.
        unsafe {
            core::slice::from_raw_parts(
                self.bytes.as_ptr().add(HEADER_SIZE) as *const Entry,
                self.count as usize,
            )
        }
    }
}

#[cfg(test)]
mod elf_msg2_tests {
    use super::*;

    fn spot(rot_y: i16, rot_z: i16, params: u16) -> Entry {
        Entry { id: ELF_MSG2, pos_x: 0, pos_y: 0, pos_z: 0, rot_x: 2, rot_y, rot_z, params }
    }

    #[test]
    fn room_10s_spot_dies_after_its_text_and_room_2s_stays() {
        let none = |_: u8| false;
        // Room 10 (rot.y 61, rot.z 0, params 0x3F06): offered, talked, closed: gone.
        let s10 = spot(61, 0, 0x3F06);
        assert_eq!(elf_msg2_step(&s10, 0, false, true, none), Some(1));
        assert_eq!(elf_msg2_step(&s10, 1, true, false, none), Some(2));
        assert_eq!(elf_msg2_step(&s10, 2, true, false, none), Some(2));
        assert_eq!(elf_msg2_step(&s10, 2, false, false, none), None);
        // A talk it did not offer (another text) leaves it alone.
        assert_eq!(elf_msg2_step(&s10, 0, true, false, none), Some(0));
        // Room 2 (rot.z 1): back to waiting.
        let s2 = spot(36, 1, 0x3F04);
        assert_eq!(elf_msg2_step(&s2, 2, false, false, none), Some(0));
        // KillCheck: switch rot.y - 1 (0x23 for room 2) kills it.
        assert_eq!(elf_msg2_step(&s2, 0, false, false, |f| f == 0x23), None);
        // Its own flag kills it.
        assert_eq!(elf_msg2_step(&spot(0, 0, 0x1204), 0, false, false, |f| f == 0x12), None);
    }
}

/// What an actor slot holds as Link changes rooms.
#[derive(Clone, Copy)]
pub enum SlotUse {
    /// Nothing, or an actor of the room before this one.
    Free,
    Kept,
    /// A dropped item, which belongs to no room: `En_Item00`'s timer (a negative one never runs out).
    Drop(u16),
}

/// The slots the next room's `required` placements may take, into `slots`; returns how many. The original's dropped items come from its heap and
/// all stay. Here they share the slots, so when the room would not fit, those nearest to vanishing go, and no more than it needs.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text", inline(never))]
#[optimize(size)]
pub fn room_slots(slots: &mut [u8], required: usize, mut held: impl FnMut(usize) -> SlotUse) -> usize {
    let mut count = 0;
    for slot in 0..slots.len() {
        if matches!(held(slot), SlotUse::Free) {
            slots[count] = slot as u8;
            count += 1;
        }
    }
    while count < required {
        let mut next = None;
        for slot in 0..slots.len() {
            let SlotUse::Drop(timer) = held(slot) else { continue };
            if next.is_none_or(|(_, least)| timer < least) && !slots[..count].contains(&(slot as u8)) {
                next = Some((slot, timer));
            }
        }
        let Some((slot, _)) = next else { break };
        slots[count] = slot as u8;
        count += 1;
    }
    count
}

#[cfg(test)]
mod room_slot_tests {
    use super::*;

    /// Kokiri Forest's rooms hold 78, 9 and 12 of the 96 slots: with rooms 0 and 2, 6 are left for dropped items.
    #[test]
    fn a_room_comes_in_however_many_drops_are_lying_about() {
        for (here, next) in [(78, 12), (12, 78), (78, 9), (9, 78)] {
            let spare = 96 - here - next;
            for drops in 0..=96 - here {
                // Timers out of slot order, one of them everlasting.
                let timer = |k: usize| if k == 3 { u16::MAX } else { (k as u16 * 37) % 220 };
                let mut slots = [0; 96];
                let count = room_slots(&mut slots, next, |slot| match slot {
                    s if s < here => SlotUse::Kept,
                    s if s < here + drops => SlotUse::Drop(timer(s - here)),
                    _ => SlotUse::Free,
                });
                assert!(count >= next);
                let mut taken: std::vec::Vec<u16> = slots[..count].iter().filter(|&&s| usize::from(s) < here + drops)
                    .map(|&s| timer(usize::from(s) - here)).collect();
                assert_eq!(taken.len(), drops.saturating_sub(spare), "{here} {next} {drops}");
                let mut all: std::vec::Vec<u16> = (0..drops).map(timer).collect();
                (taken.sort(), all.sort());
                assert_eq!(taken, all[..taken.len()]);
                assert!(slots[..count].iter().all(|&s| usize::from(s) >= here));
            }
        }
        // Without a drop to give up, the room does not fit.
        assert!(room_slots(&mut [0; 96], 12, |slot| if slot < 90 { SlotUse::Kept } else { SlotUse::Free }) < 12);
    }
}
