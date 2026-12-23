//! The pool's side of lifting (`crate::lift`): the placements the baked rocks came from, the bushes that offer themselves to be
//! carried (`EnKusa_Main`'s `Actor_OfferCarry`), and a broken rock's drop. Runs in the Lift owner image.
use super::*;

use crate::lift_math::{carry_offer_q8, CarryOffer};

impl ActorSystem {
    /// Placement `slot` of the pool (a room-0 placement's slot is its index in the room's list, `create_props`).
    #[inline(always)]
    pub(crate) fn placement(&self, slot: usize) -> Option<Entry> {
        (slot < self.placed_len).then(|| self.actors[slot].entry)
    }

    /// The whole bush or grass tuft (`En_Kusa`, any type) offering itself to Link, if one does (`EnKusa_Main`: within 100 units it calls
    /// `Actor_OfferCarry`). `quiet` takes the least `lift_math::out_of_reach_q8` of every grass actor in the pool, whatever its state.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
    #[optimize(size)]
    pub(crate) fn bush_carry_offer(&self, player: [i32; 3], shape_yaw: i16, mut best: u16, quiet: &mut i32) -> Option<CarryOffer> {
        let mut found = None;
        for a in &self.actors[..self.len] {
            if a.meta.kind != Kind::Grass {
                continue;
            }
            *quiet = (*quiet).min(crate::lift_math::out_of_reach_q8(a.entry.pos(), player));
            if a.lifecycle != Lifecycle::Alive || !a.active || crate::grass::stage(a.anim_frame) != crate::grass::Stage::Whole {
                continue;
            }
            if let Some(offer) = carry_offer_q8(a.entry.pos(), player, shape_yaw, best) {
                best = offer.direction;
                found = Some(offer);
            }
        }
        found
    }

    /// Actors in the pool (a new one can be a new candidate for `bush_carry_offer`).
    #[inline(always)]
    pub(crate) fn pool_len(&self) -> usize {
        self.len
    }

    /// A thrown rock broke at `pos`: `EnIshi_DropCollectible` (`Item_DropCollectibleRandom` from the drop table in `params` bits 8..11,
    /// the same draw as a cut bush's), through the grass-cut queue Play reads after the actors' update, marked a rock (no grass burst).
    #[inline(always)]
    pub(crate) fn push_rock_drop(&mut self, pos: [i32; 3], params: u16) {
        if let Some(out) = self.grass_cuts.iter_mut().find(|out| out.is_none()) {
            *out = Some(GrassCut { pos, params: params & 0x0F00, rock: true });
        }
    }
}

impl ActorSystem {
    /// A pot (`Obj_Tsubo`) offering itself to Link, if one does: `ObjTsubo_Idle` calls `Actor_OfferGetItem(GI_NONE, 30, 30)` while Link is
    /// within 100 units and the pot within 0x5556 of straight ahead (the offer's own 0x6000 is the stricter). Returns the offer, the pot's
    /// slot and its params. `quiet` takes the least `lift_math::out_of_reach_in_q8` of every pot still standing.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
    #[optimize(size)]
    pub(crate) fn pot_carry_offer(&self, player: [i32; 3], shape_yaw: i16, mut best: u16, quiet: &mut i32) -> Option<(CarryOffer, u8, u16)> {
        let mut found = None;
        for (slot, a) in self.actors[..self.len].iter().enumerate() {
            if a.meta.kind != Kind::Pot || a.lifecycle != Lifecycle::Alive {
                continue;
            }
            *quiet = (*quiet).min(crate::lift_math::out_of_reach_in_q8(a.entry.pos(), player, 30, 30));
            if !a.active {
                continue;
            }
            if let Some(offer) = crate::lift_math::carry_offer_in_q8(a.entry.pos(), player, shape_yaw, best, 30, 30) {
                best = offer.direction;
                found = Some((offer, slot as u8, a.entry.params));
            }
        }
        found
    }

    /// The pot in `slot` is in Link's hands (`ObjTsubo_SetupLiftedUp`): it leaves the pool's draw; the Lift owner draws it from now on.
    #[inline(always)]
    pub(crate) fn pot_lifted(&mut self, slot: usize) {
        if let Some(a) = self.actors.get_mut(slot) {
            a.kill();
        }
    }

    /// Whether the pot Link holds is still the one he lifted (a scene that is built anew puts a living pot in the slot).
    #[inline(always)]
    pub(crate) fn pot_is_held(&self, slot: usize, home: [i32; 3]) -> bool {
        self.actors.get(slot).is_some_and(|a| a.meta.kind == Kind::Pot && a.lifecycle != Lifecycle::Alive && a.entry.pos() == home)
    }

    /// A thrown pot broke at `pos`: `ObjTsubo_SpawnCollectible`, `Item_DropCollectible` of the type in `params` bits 0..4 (0 to 3: the
    /// rupees and the recovery heart are what the port has), queued for the dropped currency's next pass.
    #[inline(always)]
    pub(crate) fn push_pot_drop(&mut self, pos: [i32; 3], params: u16, full_health: bool) {
        if let Some(kind) = crate::collectible::pot_drop(params, full_health) {
            self.queue_drop(kind, pos);
        }
    }
}
