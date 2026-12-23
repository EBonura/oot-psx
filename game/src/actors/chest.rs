//! Bounded EnBox ordinary chest state. Room-clear, falling and song chests need
//! their original actor actions and are rejected here rather than made visible.

use crate::save::{
    item_get::{resolve, Contract, Error as ItemGetError, ItemGet},
    ActiveSceneFlags, FlagError, SaveContext,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedType(u8),
    Flag(FlagError),
    ItemGet(ItemGetError),
    NotReady,
    UnavailablePresentation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Closed,
    Opening,
    Open,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chest {
    get_item_id: u8,
    treasure_flag: u8,
    state: State,
    owner: Option<u32>,
    opening_requested: bool,
}

impl Chest {
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn new(params: u16, flags: &ActiveSceneFlags) -> Result<Self, Error> {
        let kind = (params >> 12) as u8;
        if !matches!(kind, 0 | 2 | 5) {
            return Err(Error::UnsupportedType(kind));
        }
        let treasure_flag = (params & 31) as u8;
        let opened = flags.chest(treasure_flag).map_err(Error::Flag)?;
        Ok(Self {
            get_item_id: ((params >> 5) & 127) as u8,
            treasure_flag,
            state: if opened { State::Open } else { State::Closed },
            owner: None,
            opening_requested: false,
        })
    }

    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn state(&self) -> State {
        self.state
    }

    /// Actor_WorldToActorCoords supplies local Q8 coordinates. Caller must
    /// evaluate native Player_IsFacingActor with yaw threshold0x3000. Exact
    /// strict bounds follow EnBox_WaitOpen, without a radius approximation.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn offers(&self, local_q8: [i32; 3], facing: bool) -> bool {
        self.state == State::Closed
            && !self.opening_requested
            && facing
            && local_q8[0] > -20 * 256
            && local_q8[0] < 20 * 256
            && local_q8[1] > -10 * 256
            && local_q8[1] < 10 * 256
            && local_q8[2] > -50 * 256
            && local_q8[2] < 0
    }

    /// EnBox_WaitOpen requires both the local rectangle and the nearby
    /// item test in world space. Apply the latter first to bound the
    /// transform: |dx|, |dz| < 50*256 and |sin|, |cos| <= 4096, so each
    /// signed dot product is smaller than 104857600 before the Q12 shift.
    #[inline(always)]
    pub fn offers_at(&self, center: [i32;3], yaw: i16, player: [i32;3], shape_yaw: i16) -> bool {
        use crate::fixed;
        if !crate::collectible::nearby_item(crate::nf::w3(center), player) { return false; }
        let dx = player[0] - center[0];
        let dz = player[2] - center[2];
        let sin = fixed::sin(yaw);
        let cos = fixed::cos(yaw);
        let local = [
            (dx * cos - dz * sin) >> 12,
            player[1] - center[1],
            (dx * sin + dz * cos) >> 12,
        ];
        if !self.offers(local, true) { return false; }
        // Bounds keep atan2 inputs within its supported magnitude.
        let diff = fixed::atan2s(dz, dx).wrapping_add(i16::MIN).wrapping_sub(shape_yaw);
        i32::from(diff).abs() < 0x3000
    }

    /// Called only after normal A-press, player acceptance, model/message
    /// availability and native animation prerequisites are established. EnBox
    /// receives only a copied pending request here. Its later actor update
    /// sets treasure when the opening action starts, before Item_Give.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn request_open(
        &mut self,
        owner: u32,
        flow: &mut ItemGet,
        save: &SaveContext,
        presentation_ready: impl FnOnce(&Contract) -> bool,
    ) -> Result<Contract, Error> {
        if self.state != State::Closed || self.opening_requested {
            return Err(Error::NotReady);
        }
        let raw = -i16::from(self.get_item_id);
        let candidate = resolve(raw, save).map_err(Error::ItemGet)?;
        // Check the resolved reward: duplicate equipment can select a different
        // message/model. No owner or persistent treasure bit is consumed here.
        if !presentation_ready(&candidate) {
            return Err(Error::UnavailablePresentation);
        }
        let contract = flow.accept(owner, raw, save).map_err(Error::ItemGet)?;
        self.owner = Some(owner);
        self.opening_requested = true;
        Ok(contract)
    }

    /// EnBox_WaitOpen consumes Player's accepted opening request during the
    /// later CHEST-category actor update. This is when native treasure flags
    /// change, not when Player accepts the negative get-item offer.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn consume_open_request(&mut self, flags: &mut ActiveSceneFlags) -> Result<bool, Error> {
        if !self.opening_requested { return Ok(false); }
        flags.set_chest(self.treasure_flag).map_err(Error::Flag)?;
        self.opening_requested = false;
        self.state = State::Opening;
        Ok(true)
    }

    /// Legacy resident caller compatibility until the admitted actor update is
    /// wired. New profile callers must use request_open then consume during
    /// the actual later actor update; this wrapper is not native timing proof.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn begin_open(
        &mut self, owner: u32, flow: &mut ItemGet, flags: &mut ActiveSceneFlags,
        save: &SaveContext, presentation_ready: impl FnOnce(&Contract) -> bool,
    ) -> Result<Contract, Error> {
        let contract = self.request_open(owner, flow, save, presentation_ready)?;
        self.consume_open_request(flags)?;
        Ok(contract)
    }

    /// Native opening animation completion changes appearance, without paying
    /// the reward a second time. The player presentation owner awards via flow.
    #[cfg_attr(target_arch="mips", inline(always))]
    pub fn finish_open_animation(&mut self) -> Result<(), Error> {
        if self.state != State::Opening {
            return Err(Error::NotReady);
        }
        self.state = State::Open;
        Ok(())
    }
}

#[cfg(test)]
mod actor_order_tests {
    use super::*;
    use crate::save::SavedSceneFlags;

    #[test]
    fn nearby_first_matches_wide_local_first_for_every_yaw() {
        use crate::fixed;
        use psx_math::Wide;
        let chest = Chest::new(0x04e0, &ActiveSceneFlags::new(SavedSceneFlags::EMPTY)).unwrap();
        let center = [-232,178,2245].map(|v|v*256);
        for yaw in i16::MIN..=i16::MAX {
            let (s,c) = (fixed::sin(yaw),fixed::cos(yaw));
            assert!(s.abs() <= 4096 && c.abs() <= 4096);
            for (dx,dy,dz) in [
                (0,0,-1), (-1,0,1), (5119,2559,-10240), (-5120,-2559,-10240),
                (5119,-2560,-10240), (-5119,2560,-10240), (3583,0,-12288),
                (-3584,0,-12288), (12799,0,0), (-12800,0,0), (0,0,12799),
                (31000*256,0,-31000*256),
            ] {
                let player = [center[0]+dx, center[1]+dy, center[2]+dz];
                let local = [Wide::mul(dx,c).mul_sub(dz,s).shr_i32(12),dy,
                    Wide::mul(dx,s).mul_add(dz,c).shr_i32(12)];
                let near = crate::collectible::nearby_item(crate::nf::w3(center),player);
                if near {
                    assert_eq!([local[0],local[2]],[(dx*c-dz*s)>>12,(dx*s+dz*c)>>12]);
                }
                let facing = if chest.offers(local,true) {
                    fixed::atan2s(dz,dx).wrapping_add(i16::MIN)
                } else { 0 };
                for angle in [0i16,0x2fff,-0x3000] {
                    let old = chest.offers(local,true) && angle.abs()<0x3000 && near;
                    assert_eq!(chest.offers_at(center,yaw,player,facing.wrapping_add(angle)),old);
                }
            }
        }
    }

    #[test]
    fn accepted_player_request_does_not_set_treasure_until_actor_update() {
        let mut flags = ActiveSceneFlags::new(SavedSceneFlags::EMPTY);
        let save = SaveContext::new_game();
        let mut chest = Chest::new(0x04e0, &flags).unwrap();
        let mut flow = ItemGet::new();
        chest.request_open(1, &mut flow, &save, |_| true).unwrap();
        assert!(!flags.chest(0).unwrap());
        assert_eq!(chest.state(), State::Closed);
        assert!(!chest.offers([0, 0, -25 * 256], true));
        assert!(chest.consume_open_request(&mut flags).unwrap());
        assert!(flags.chest(0).unwrap());
        assert_eq!(chest.state(), State::Opening);
        assert!(!chest.consume_open_request(&mut flags).unwrap());
    }
}
