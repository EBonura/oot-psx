/// The chime still has seven notes queued when the ladder schedules ten
/// delayed pairs. Allow three more groups for concurrent effects.
pub(super) const MAX_PENDING: usize = 20;
/// Consecutive voice records from one request with a common start field.
#[derive(Clone, Copy)]
pub(super) struct Pending {
    due: u32,
    pub(super) id: u16,
    /// Low nine bits select a resident or area row. A long run
    /// splits at 127 voices so it cannot carry into the index.
    span: u16,
}

impl Pending {
    pub(super) const EMPTY: Self = Self { due: 0, id: 0, span: 0 };

    pub(super) fn count(self) -> u8 {
        (self.span >> 9) as u8
    }

    pub(super) fn rec(self) -> u16 {
        self.span & 511
    }

    #[inline(always)]
    pub(super) fn take_due(&mut self, now: u32) -> Option<Self> {
        if self.span == 0 || (now.wrapping_sub(self.due) as i32) < 0 {
            return None;
        }
        let group = *self;
        self.span = 0;
        Some(group)
    }

    // Only join adjacent records from this strike. A second strike of the
    // same effect at the same time still owns its own voices.
    #[optimize(size)]
    pub(super) fn queue(slots: &mut [Self; MAX_PENDING], last: usize, due: u32, id: u16, rec: u16) -> usize {
        debug_assert!(rec < 512);
        if let Some(p) = slots.get_mut(last) {
            if p.span != 0 && p.count() < 127 && p.id == id && p.due == due && p.rec() + u16::from(p.count()) == rec {
                p.span += 512;
                return last;
            }
        }
        if let Some(index) = slots.iter().position(|p| p.span == 0) {
            slots[index] = Self { due, id, span: 512 | rec };
            return index;
        }
        MAX_PENDING
    }
}

const _: () = assert!(core::mem::size_of::<Pending>() == 8);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resident_and_area_rows_with_the_same_low_byte_stay_distinct() {
        assert_eq!(core::mem::size_of::<Pending>(), 8);
        let mut slots = [Pending::EMPTY; MAX_PENDING];
        let mut last = Pending::queue(&mut slots, MAX_PENDING, 11, 0x4802, 2);
        for rec in 258..511 {
            last = Pending::queue(&mut slots, last, 11, 0x4802, rec);
        }
        for (i, want) in [(2, 1), (258, 127), (385, 126)].into_iter().enumerate() {
            assert!(slots[i].take_due(10).is_none());
            let p = slots[i].take_due(11).unwrap();
            assert_eq!((p.rec(), p.count()), want);
            assert!(slots[i].take_due(11).is_none());
        }
    }

    #[test]
    fn all_ten_delayed_ladder_pairs_fit_and_start_once_across_clock_wrap() {
        let mut slots = [Pending::EMPTY; MAX_PENDING];
        let mut last = MAX_PENDING;
        let origin = u32::MAX - 12;
        let starts = [18u32, 34, 51, 68, 85, 102, 119, 136, 153, 169];
        for (i, start) in starts.into_iter().enumerate() {
            let due = origin.wrapping_add((start - 1).div_ceil(3));
            for rec in 0..2 {
                last = Pending::queue(&mut slots, last, due, 0x2858, 0xdc + i as u16 * 2 + rec);
                assert_eq!(last, i);
            }
        }
        let mut seen = 0;
        for field in 0..=61 {
            for slot in &mut slots {
                if let Some(group) = slot.take_due(origin.wrapping_add(field)) {
                    assert_eq!(field, (starts[seen] - 1).div_ceil(3));
                    assert_eq!((group.id, group.rec(), group.count()), (0x2858, 0xdc + seen as u16 * 2, 2));
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 10);
    }

    #[test]
    fn puzzle_chime_and_ladder_overlap_without_dropping_the_last_pair() {
        let mut slots = [Pending::EMPTY; MAX_PENDING];
        let mut last = MAX_PENDING;
        for (i, start) in [23u32, 46, 68, 91, 113, 136, 158].into_iter().enumerate() {
            last = Pending::queue(&mut slots, last, (start - 1).div_ceil(3), 0x4802, i as u16 + 1);
        }
        last = MAX_PENDING;
        for (i, start) in [18u32, 34, 51, 68, 85, 102, 119, 136, 153, 169].into_iter().enumerate() {
            for rec in 0..2 {
                last = Pending::queue(&mut slots, last, 3 + (start - 1).div_ceil(3), 0x2858, 223 + 2 * i as u16 + rec);
            }
        }
        let mut voices = [0; 2];
        for field in 0..=60 {
            for slot in &mut slots {
                if let Some(group) = slot.take_due(field) {
                    voices[usize::from(group.id == 0x2858)] += group.count();
                }
            }
        }
        assert_eq!(voices, [7, 20]);
    }

    #[test]
    fn separate_strikes_and_gaps_never_merge_and_full_slots_can_finish_a_pair() {
        let mut slots = [Pending::EMPTY; MAX_PENDING];
        for i in 0..MAX_PENDING {
            assert_eq!(Pending::queue(&mut slots, MAX_PENDING, 1, 7, i as u16), i);
        }
        let last = MAX_PENDING - 1;
        assert_eq!(Pending::queue(&mut slots, last, 1, 7, MAX_PENDING as u16 + 1), MAX_PENDING);
        assert_eq!(Pending::queue(&mut slots, last, 1, 7, MAX_PENDING as u16), last);
        assert_eq!(slots[last].take_due(1).unwrap().count(), 2);
        assert_eq!(Pending::queue(&mut slots, MAX_PENDING, 3, 8, 0), last);
        assert_eq!(slots[last].take_due(3).unwrap().id, 8);
    }
}
