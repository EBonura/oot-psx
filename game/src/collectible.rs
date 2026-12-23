//! EnKusa_DropCollectible and the child currency portion of En_Item00.

#[path = "collectible_tables.rs"]
mod tables;
#[path = "healing_fairy.rs"]
pub mod healing;
use psx_math::Wide;
use crate::nf::{S, Sq, W};

/// Actor_OfferGetItemNearby (z_actor.c:1864..1892). Use the actor's
/// sampled position and Link's Q8 coordinates for both strict bounds.
#[inline(always)]
pub fn nearby_item(sample: [W; 3], player_q8: [i32; 3]) -> bool {
    let player = player_q8.map(W);
    let dx = sample[0] - player[0];
    let dz = sample[2] - player[2];
    dx * dx + dz * dz < Sq::of_units(50) && (sample[1] - player[1]).abs() < W::units(10)
}

pub const GREEN: u8 = 0;
pub const BLUE: u8 = 1;
pub const RED: u8 = 2;
/// `ITEM00_RECOVERY_HEART`.
pub const HEART: u8 = 3;
/// What [`Motion::step_q8`] reports (with the rupee value) when a recovery heart was picked up: one flag per
/// heart, above the largest rupee total of a tick.
pub const HEART_PICKUP: u16 = 0x1000;
/// En_Item00 made an offer this tick. The actor keeps it until Player
/// can parent the item. This marker is never added to the pickup total.
pub const OFFER: u16 = u16::MAX;
/// Hit points a recovery heart gives (`Item_Give(ITEM_RECOVERY_HEART)`: `Health_ChangeBy(0x10)`).
pub const HEART_HEAL: u16 = 0x10;
/// What walking into a drop of each kind (`GREEN`, `BLUE`, `RED`, `HEART`) reports. A table, not a `match`: the step
/// runs inside an overlay, which cannot hold the code-address jump table the compiler makes of four arms.
pub const PICKUP_VALUE: [u16; 4] = [1, 5, 20, HEART_PICKUP];
/// En_Item00's pickup sounds: `NA_SE_SY_GET_RUPY` for a rupee, `NA_SE_SY_GET_ITEM` for a recovery heart, and the heart's
/// `Item_Give` -> `Health_ChangeBy` `NA_SE_SY_HP_RECOVER`.
pub const NA_SE_SY_GET_RUPY: u16 = 0x4803;
pub const NA_SE_SY_GET_ITEM: u16 = 0x4824;
pub const NA_SE_SY_HP_RECOVER: u16 = 0x480B;
/// Which sounds a tick's pickups (`picked`, as [`Motion::step_q8`] totals them) play: a rupee's
/// ([`NA_SE_SY_GET_RUPY`]), and a heart's two ([`NA_SE_SY_GET_ITEM`], [`NA_SE_SY_HP_RECOVER`]).
pub fn pickup_sounds(picked: u16) -> (bool, bool) {
    (picked % HEART_PICKUP != 0, picked >= HEART_PICKUP)
}
/// Receipts for the journeys: drops spawned by `ITEM00_*` kind (green, blue, red rupee, recovery heart), then the
/// rupees collected, the hearts collected and the pickups that played their sound.
#[no_mangle]
pub static mut OOT_DROPS: [u32; 7] = [0; 7];
/// Count one drop of `kind` spawned (a receipt).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")] // the Forest image (actors::world drops) is its one caller
pub fn count_spawn(kind: u8) {
    // SAFETY: single-threaded receipt.
    unsafe { (*core::ptr::addr_of_mut!(OOT_DROPS)).get_mut(usize::from(kind)).map(|n| *n += 1) };
}
/// Actor scale of a drop, in millionths: the rupees' 0.015, the heart's 0.02.
pub const fn drop_scale(kind: u8) -> i32 { if offered(kind) { 30000 } else if kind == HEART { 20000 } else { 15000 } }
const BOMBS: u8 = 4;
const ARROWS_SMALL: u8 = 8;
const ARROWS_MEDIUM: u8 = 9;
const STICK: u8 = 13;
const MAGIC_LARGE: u8 = 14;
const MAGIC_SMALL: u8 = 15;
pub const NUTS: u8 = 12;
pub const SEEDS: u8 = 16;

/// EnItem00_Update hands both five-packs to Player through Actor_OfferGetItemNearby.
#[inline(always)]
pub const fn offered(kind: u8) -> bool { matches!(kind, NUTS | SEEDS) }
pub const FLEXIBLE: u8 = 18;
const NONE: u8 = 255;

#[derive(Clone, Copy)]
pub struct Context {
    pub adult: bool,
    pub health: u16,
    pub health_capacity: u16,
    pub magic_level: u8,
    pub magic: u8,
    pub rupees: u16,
    pub owns_bombs: bool,
    pub owns_bow: bool,
    pub owns_slingshot: bool,
    pub bomb_ammo: i8,
    pub bow_ammo: i8,
    pub seed_ammo: i8,
}

pub struct Random(pub u32);
impl Random {
    /// The next value in `[0, 1)` as a 23-bit fraction (`1.0 == 1 << 23`).
    pub fn zero_one(&mut self) -> u32 {
        self.0 = psx_fx::NrLcg::step(self.0);
        // NTSC N64 qrand samples the lower23 bits, before the later platform fix. The float the
        // original builds from them is exactly this fraction.
        self.0 & 0x007f_ffff
    }
}
/// `1.0` in [`Random::zero_one`]'s fraction.
const UNIT: u32 = 1 << 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drop { pub kind: u8, pub quantity: u8, pub origin: Origin }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Table,
    Direct,
    /// EnHintnuts_SetupLeave calls Actor_Spawn directly, bypassing Item_DropCollectible.
    ScrubHeart,
    /// Wonder Item already granted the award. Only the collection flight remains.
    Collected,
}

impl Drop {
    pub const SCRUB_HEART: Self = Self { kind: HEART, quantity: 1, origin: Origin::ScrubHeart };
}

impl Origin {
    /// The heart's Init samples home.rot.z once. It has no movement yaw.
    #[inline(always)]
    pub fn yaw(self, random: &mut Random) -> i16 {
        if self == Self::ScrubHeart {
            random.zero_one();
            0
        } else {
            spawn_yaw(random, self == Self::Direct)
        }
    }

    #[inline(always)]
    pub fn place(self, kind: u8, pos: [i32; 3], room: u8, slot: usize, placed_len: &mut usize) -> (u8, Motion) {
        let mut motion = Motion::new(pos);
        if self == Self::ScrubHeart || self == Self::Collected {
            motion.velocity_y = S::ZERO;
            motion.scale = drop_scale(kind);
            if self == Self::ScrubHeart {
                // Room_FinishRoomChange walks only this span. A freed slot may be inside it.
                *placed_len = (*placed_len).max(slot + 1);
                motion.stage = MotionStage::Resting;
                motion.timer = -1;
                return (room, motion);
            }
            motion.stage = MotionStage::Collected;
            motion.timer = 15;
        }
        (u8::MAX, motion)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection { None, Items(Drop) }

/// ObjTsubo_SpawnCollectible passes the low five bits to Item_DropCollectible.
/// The Kokiri pots only place currency or a heart. Convert when the pot
/// breaks, before the drop starts flying, as func_8001F404 does.
#[inline(always)]
pub fn pot_drop(params: u16, full_health: bool) -> Option<u8> {
    let kind = (params & 0x1f) as u8;
    (kind <= HEART).then_some(health_drop(kind, full_health))
}

#[inline(always)]
fn health_drop(kind: u8, full_health: bool) -> u8 {
    if kind == HEART && full_health { GREEN } else { kind }
}

/// func_8001F404 age conversion, owned-item rejection and full-health conversion.
#[optimize(size)]
pub fn eligible(mut kind: u8, c: &Context) -> Option<u8> {
    if kind == NONE { return None; }
    if c.adult {
        if kind == SEEDS { kind = ARROWS_SMALL; }
        else if kind == STICK { kind = GREEN; }
    } else if (8..=10).contains(&kind) { kind = SEEDS; }
    if ([4, 11, 25].contains(&kind) && !c.owns_bombs)
        || ((8..=10).contains(&kind) && !c.owns_bow)
        || ([MAGIC_LARGE, MAGIC_SMALL].contains(&kind) && c.magic_level == 0)
        || (kind == SEEDS && !c.owns_slingshot) { return None; }
    Some(health_drop(kind, c.health == c.health_capacity))
}

#[optimize(size)]
pub fn table_drop(table: u8, index: u8, c: &Context) -> Selection {
    if index >= 16 { return Selection::None; }
    let table = if table >= 15 { 0 } else { table };
    let mut offset = usize::from(table) * 16 + usize::from(index);
    let mut kind = tables::DROP_IDS[offset];
    if kind == FLEXIBLE {
        if c.health <= 0x10 { return Selection::Items(Drop {kind:FLEXIBLE, quantity:1, origin:Origin::Table}); }
        if c.health <= 0x30 { offset = 11 * 16; kind = HEART; }
        else if c.health <= 0x50 { offset = 10 * 16; kind = HEART; }
        else if c.magic_level != 0 && c.magic == 0 { offset = 10 * 16; kind = MAGIC_LARGE; }
        else if c.magic_level != 0 && c.magic <= c.magic_level >> 1 { offset = 10 * 16; kind = MAGIC_SMALL; }
        else if !c.adult && c.seed_ammo < 6 { offset = 10 * 16; kind = SEEDS; }
        else if c.adult && c.bow_ammo < 6 { offset = 10 * 16; kind = ARROWS_MEDIUM; }
        else if c.bomb_ammo < 6 { offset = 13 * 16; kind = BOMBS; }
        else if c.rupees < 11 { offset = 10 * 16; kind = RED; }
        else { return Selection::None; }
    }
    match eligible(kind, c) {
        Some(kind) if tables::DROP_QUANTITIES[offset] != 0 => Selection::Items(Drop {
            kind, quantity: tables::DROP_QUANTITIES[offset], origin: Origin::Table,
        }),
        _ => Selection::None,
    }
}

pub fn grass_drop(params: u16, random: &mut Random, c: &Context) -> Selection {
    match params & 3 {
        0 | 2 => {
            // EnKusa_DropCollectible: a table above 12 is table 0.
            let table = ((params >> 8) & 15) as u8;
            table_drop(if table >= 13 { 0 } else { table }, (random.zero_one() >> 19) as u8, c)
        }
        1 => {
            let kind = if random.zero_one() < UNIT / 2 { SEEDS } else { HEART };
            eligible(kind, c).map_or(Selection::None,
                |kind| Selection::Items(Drop { kind, quantity: 1, origin: Origin::Direct }))
        }
        _ => Selection::None,
    }
}

pub fn spawn_yaw(random: &mut Random, direct: bool) -> i16 {
    let value = random.zero_one();
    // (value - 0.5) * 65536 and value * 40000, truncated toward zero.
    if direct { ((value as i32 - (UNIT / 2) as i32) / 128) as i16 }
    else { crate::wdiv::mul_div(value as i32, 40000, UNIT as i32) as i16 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MotionStage { Airborne, Landed, Resting, Collected }

#[derive(Clone, Copy)]
pub struct Motion {
    pub pos: [W; 3],
    pub velocity_y: S,
    /// Actor scale in millionths (0.015 is 15000).
    pub scale: i32,
    pub stage: MotionStage,
    pub timer: i16,
    pub rotation_z: i16,
    /// home.rot.z for timed recovery hearts.
    pub flutter: i16,
}

#[inline(always)]
fn pickup_glint_point(pos: [W; 3], random: &mut Random) -> [i32; 3] {
    pos.map(|v| v.0 + ((random.zero_one() as i32 * 10) >> 15) - 5 * 256)
}

#[test]
fn pickup_glint_uses_three_centered_samples() {
    let mut random = Random(19);
    let mut reference = Random(19);
    let p = [W::units(-510),W::units(31),W::units(205)];
    for _ in 0..512 {
        let point = pickup_glint_point(p, &mut random);
        for i in 0..3 {
            reference.zero_one();
            assert!((-1280..1280).contains(&(point[i]-p[i].0)));
        }
        assert_eq!(random.0,reference.0);
    }
}

impl Motion {
    #[inline(always)]
    pub fn visible(&self) -> bool {
        self.stage == MotionStage::Collected || self.timer < 0 || self.timer >= 41 || self.timer & 1 == 0
    }
    /// EnItem00_Update tests the actor context sample before movement.
    /// Never floor a negative or fractional Link coordinate at the rim.
    #[inline(always)]
    fn contact_q8(&self, kind:u8, player:[i32;3])->bool {
        let dx=self.pos[0]-W(player[0]);
        let dz=self.pos[2]-W(player[2]);
        let dy=(self.pos[1]-W(player[1])).abs();
        dx*dx + dz*dz <= Sq::of_units(30) &&
            if offered(kind) { dy < W::units(10) } else { dy <= W::units(50) }
    }

    pub fn new(pos: [i32; 3]) -> Self {
        Self { pos: pos.map(W::units), velocity_y: S::int(8), scale: 0,
            stage: MotionStage::Airborne, timer: 220, rotation_z: 0, flutter: 0 }
    }

    /// EnItem00_Update order: action, scale, movement/background, then pickup.
    /// The actor-context distances were calculated before this actor update.
    pub fn step_q8(&mut self, kind: u8, player: [i32; 3], sin_yaw: S, cos_yaw: S,
        bounce_sin: S, frame: u32, random: &mut Random,
        mut background: impl FnMut([W; 3], [W; 3]) -> ([W; 3], bool),
    ) -> (u16, bool) {
        let touching = self.contact_q8(kind,player);
        if self.timer > 0 { self.timer -= 1; }
        if self.stage == MotionStage::Collected {
            if self.timer == 0 { return (0, false); }
            self.pos = player.map(W);
            // 40 + bounce * (timer * 0.3)
            self.pos[1] += W::units(40) + (bounce_sin * S(crate::wdiv::div_nearest(Wide::of(i32::from(self.timer)).times(4096 * 3), 10))).to_w();
            return (0, true);
        }
        if matches!(self.stage, MotionStage::Airborne | MotionStage::Landed) {
            self.timer += 1;
            if self.velocity_y <= S::int(2) {
                let offset = i32::from(self.rotation_z as u16) + 10000;
                self.rotation_z = if offset < 65535 { offset as i16 } else { -1 };
            }
            if frame & 1 == 0 {
                // func_8001E304 chooses the point before this tick moves
                // the drop. Keep the same three draws from the item RNG.
                let point = pickup_glint_point(self.pos, random);
                #[cfg(target_arch="mips")]
                crate::navi::pickup_glint(point);
                #[cfg(not(target_arch="mips"))]
                let _ = point;
            }
            if self.stage == MotionStage::Landed {
                self.stage = MotionStage::Resting;
                self.rotation_z = 0;
                self.velocity_y = S::ZERO;
            }
        } else if self.timer == 0 { return (0, false); }
        let target = drop_scale(kind);
        self.scale += crate::wdiv::div_nearest(Wide::of(target - self.scale), 10);
        if self.stage == MotionStage::Airborne {
            let previous = self.pos;
            // func_8001E304 stops the launch drift as soon as a heart
            // starts descending. It flutters across the line to Link.
            if kind == HEART && self.velocity_y < S::ZERO {
                self.velocity_y = self.velocity_y.max(S::ratio(-3, 2));
                let step = ((self.velocity_y.0 + (3 << 12)) * 1000) >> 12;
                self.flutter = self.flutter.wrapping_add(step as i16);
                let yaw = crate::fixed::yaw_of((player[0] - self.pos[0].0)>>8, (player[2] - self.pos[2].0)>>8);
                let drift = 3 * crate::fixed::cos(self.flutter);
                self.pos[0] -= W((crate::fixed::cos(yaw) * drift) >> 16);
                self.pos[2] += W((crate::fixed::sin(yaw) * drift) >> 16);
                self.velocity_y -= S::ratio(4, 10);
            } else {
                self.velocity_y = (self.velocity_y - S::ratio(9, 10)).max(S::int(-20));
                self.pos[0] += (S::int(3) * sin_yaw).to_w();
                self.pos[2] += (S::int(3) * cos_yaw).to_w();
            }
            self.pos[1] += (self.velocity_y * S::ratio(3, 2)).to_w();
            let (position, grounded) = background(previous, self.pos);
            self.pos = position;
            if grounded { self.stage = MotionStage::Landed; }
        }
        // The gate waits for full size so the camera can see the heart.
        if cfg!(feature = "gatehearts") && kind == HEART && self.scale < target * 95 / 100 { return (0, true); }
        if touching {
            if offered(kind) { return (OFFER,true); }
            self.stage = MotionStage::Collected;
            self.timer = 15;
            self.rotation_z = 0;
            self.velocity_y = S::ZERO;
            self.scale = target;
            return (PICKUP_VALUE.get(usize::from(kind)).copied().unwrap_or(0), true);
        }
        (0, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fresh() -> Context { Context { adult: false, health: 0x30, health_capacity: 0x30,
        magic_level: 0, magic: 0, rupees: 0, owns_bombs: false, owns_bow: false,
        owns_slingshot: false, bomb_ammo: 0, bow_ammo: 0, seed_ammo: 0 } }
    #[test]
    fn tree_grass_and_enemy_rewards_need_a_green_slot_alongside_nuts_and_warp() {
        let mut c = fresh();
        for data in [
            &include_bytes!("../../data/scenes/ydan_room_0.oact")[..],
            &include_bytes!("../../data/scenes/ydan_boss_room_1.oact")[..],
        ] {
            let bush = data[8..].chunks_exact(16)
                .find(|p| p[..2] == 0x125_u16.to_le_bytes()).unwrap();
            let params = u16::from_le_bytes([bush[14],bush[15]]);
            assert_eq!(params, 0xff01);
            c.health = c.health_capacity;
            assert_eq!(grass_drop(params, &mut Random(0), &c),
                Selection::Items(Drop {kind:GREEN, quantity:1, origin:Origin::Direct}));
            c.health -= 4;
            assert_eq!(grass_drop(params, &mut Random(0), &c),
                Selection::Items(Drop {kind:HEART, quantity:1, origin:Origin::Direct}));
        }
        for (table, index, quantity) in [(3,0,1), (14,0,3)] {
            assert_eq!(table_drop(table,index,&fresh()),
                Selection::Items(Drop {kind:GREEN, quantity, origin:Origin::Table}));
        }
        for (asset, count) in [
            (&include_bytes!("../../data/actors/rupee_green.prm")[..], 1),
            (&include_bytes!("../../data/actors/deku_nut_get.prm")[..], 2),
            (&include_bytes!("../../data/actors/warp_portal.prm")[..], 5),
        ] {
            #[repr(align(4))]
            struct Aligned([u8; 16384]);
            let mut buf = Aligned([0; 16384]);
            buf.0[..asset.len()].copy_from_slice(asset);
            let model = crate::prm::Prm::new(&buf.0[..asset.len()]).unwrap();
            assert_eq!(model.num_textures,count);
            for i in 0..count { assert!(model.texture_blob(i as usize).is_some()); }
        }
    }

    #[test]
    fn kokiri_pots_use_their_placed_rewards_and_the_full_health_conversion() {
        fn rewards(data: &[u8], full: bool) -> Vec<u8> {
            data[8..].chunks_exact(16)
                .filter(|p| u16::from_le_bytes([p[0],p[1]]) == 0x0111)
                .map(|p| pot_drop(u16::from_le_bytes([p[14],p[15]]), full).unwrap())
                .collect()
        }
        let link = include_bytes!("../../data/scenes/link_home_room_0.oact");
        assert_eq!(rewards(link, false), [HEART]);
        assert_eq!(rewards(link, true), [GREEN]);
        for full in [false, true] {
            assert_eq!(rewards(include_bytes!("../../data/scenes/kokiri_home_room_0.oact"), full), [GREEN, GREEN]);
            assert_eq!(rewards(include_bytes!("../../data/scenes/kokiri_home3_room_0.oact"), full), [GREEN, BLUE]);
        }
        assert_eq!(pot_drop(0xffff, true), None);
    }

    #[test]
    fn nearby_stick_offers_use_strict_fractional_ranges() {
        // A horizontal or vertical approach from the negative side can
        // move one Q8 step inside the boundary without changing whole units.
        let at = [-1674, -760, 1248].map(W::units);
        for sign in [-1, 1] {
            let test = |x: i32, y: i32, z: i32|
                nearby_item(at, [at[0].0 + sign*x, at[1].0 + sign*y, at[2].0 + sign*z]);
            assert!(!test(50*256, 0, 0));
            assert!(test(50*256-1, 0, 0));
            assert!(!test(0, 10*256, 0));
            assert!(test(0, 10*256-1, 0));
            assert!(!test(30*256, 0, 40*256));
            assert!(test(30*256, 0, 40*256-1));
            assert!(!test(30*256, 0, 40*256+1));
        }
        // The drop can be fractional too. A floored player would enter
        // this offer before reaching the strict range.
        let moving = [W(128), W::ZERO, W::ZERO];
        assert!(!nearby_item(moving, [50*256+128, 0, 0]));
        assert!(nearby_item(moving, [50*256+127, 0, 0]));
    }
    #[test]
    fn pickups_play_the_rupee_and_the_heart_sounds_of_the_original() {
        assert_eq!(pickup_sounds(5), (true, false));
        assert_eq!(pickup_sounds(HEART_PICKUP), (false, true));
        assert_eq!(pickup_sounds(2 * HEART_PICKUP + 1), (true, true));
    }
    #[test]
    fn native_n64_random_uses_lower_bits() {
        let mut random = Random(1);
        let value = random.zero_one();
        assert_eq!(random.0, 1015568748);
        assert_eq!(value, 1015568748 & 0x7fffff);
        assert_ne!(value, 1015568748 >> 9);
    }
    #[test]
    fn full_health_conversion_and_missing_inventory_are_native() {
        let c = fresh();
        assert_eq!(eligible(HEART, &c), Some(GREEN));
        for kind in [BOMBS, 11, 25, SEEDS, 8, 9, 10, MAGIC_LARGE, MAGIC_SMALL, NONE] {
            assert_eq!(eligible(kind, &c), None);
        }
    }
    #[test]
    fn original_table2_never_fabricates_blue_or_red_funding() {
        let c = fresh();
        for roll in 0..16 {
            if let Selection::Items(drop) = table_drop(2, roll, &c) { assert_eq!(drop.kind, GREEN); }
        }
        assert_eq!(table_drop(2,14,&c), Selection::Items(Drop {kind:GREEN,quantity:3,origin:Origin::Table}));
        assert_eq!(table_drop(2,4,&c), Selection::Items(Drop {kind:GREEN,quantity:1,origin:Origin::Table}));
        assert_eq!(table_drop(15,1,&c), table_drop(0,1,&c));
    }
    #[test]
    fn flexible_health_and_ammo_priorities_preserve_native_rejection() {
        let mut c = fresh();
        c.health = 0x10;
        assert_eq!(table_drop(2,14,&c), Selection::Items(Drop {kind:FLEXIBLE, quantity:1, origin:Origin::Table}));
        c.health = 0x20;
        assert_eq!(table_drop(2,14,&c), Selection::Items(Drop {kind:HEART,quantity:3,origin:Origin::Table}));
        c.health = 0x60; c.health_capacity = 0x60;
        assert_eq!(table_drop(2,14,&c), Selection::None);
        c.owns_slingshot = true;
        assert_eq!(table_drop(2,14,&c), Selection::Items(Drop {kind:SEEDS,quantity:1,origin:Origin::Table}));
    }
    #[test]
    fn pickup_edges_keep_links_fractional_position_on_both_sides() {
        let drop=Motion::new([0;3]);
        for sign in [-1,1] {
            for kind in [GREEN,HEART,NUTS,SEEDS] {
                assert!(drop.contact_q8(kind,[sign*30*256,0,0]));
                assert!(!drop.contact_q8(kind,[sign*(30*256+1),0,0]));
                assert!(drop.contact_q8(kind,[0,sign*(10*256-1),0]));
                assert_eq!(drop.contact_q8(kind,[0,sign*10*256,0]),!offered(kind));
                assert_eq!(drop.contact_q8(kind,[0,sign*50*256,0]),!offered(kind));
                assert!(!drop.contact_q8(kind,[0,sign*(50*256+1),0]));
            }
        }
    }

    #[test]
    fn larva_and_skullwall_nuts_wait_for_the_get_item_handshake() {
        let c = fresh();
        for index in [2,6] {
            assert_eq!(table_drop(3,index,&c),
                Selection::Items(Drop {kind:NUTS,quantity:1,origin:Origin::Table}));
        }
        let mut m=Motion::new([0;3]);
        m.stage=MotionStage::Resting;
        let mut r=Random(1);
        assert_eq!(drop_scale(NUTS),30000);
        for _ in 0..3 {
            assert_eq!(m.step_q8(NUTS,[0;3],S::ZERO,S::ONE,S::ZERO,1,&mut r,|_,_| unreachable!()),(OFFER,true));
            assert!(m.stage==MotionStage::Resting && m.contact_q8(SEEDS,[0;3]));
        }
    }

    #[test]
    fn seed_roll_requires_the_sling_and_waits_for_a_close_get_item_offer() {
        let mut c = fresh();
        assert_eq!(grass_drop(0xff01,&mut Random(1),&c), Selection::None);
        c.owns_slingshot = true;
        assert_eq!(grass_drop(0xff01,&mut Random(1),&c),
            Selection::Items(Drop {kind:SEEDS, quantity:1, origin:Origin::Direct}));
        assert_eq!(table_drop(3,4,&c),
            Selection::Items(Drop {kind:SEEDS, quantity:1, origin:Origin::Table}));
        let mut m=Motion::new([0;3]);
        assert!(m.contact_q8(SEEDS,[30,9,0].map(|v|v<<8)));
        assert!(!m.contact_q8(SEEDS,[30,0,1].map(|v|v<<8)));
        assert!(!m.contact_q8(SEEDS,[0,-10,0].map(|v|v<<8)));
        m.pos[1]=W(10*256-1);
        assert!(m.contact_q8(SEEDS,[0;3]));
        m.stage=MotionStage::Resting;
        let mut r=Random(1);
        for _ in 0..20 {
            assert_eq!(m.step_q8(SEEDS,[0;3],S::ZERO,S::ONE,S::ZERO,1,&mut r,|_,p|(p,true)),(OFFER,true));
            assert!(m.stage==MotionStage::Resting && m.contact_q8(SEEDS,[0;3]));
        }
        assert_eq!(m.timer,200);
        assert!(m.scale>26000 && m.scale<=30000);
    }
    #[test]
    fn native_spawn_integrates_gravity_at_update_rate_and_preserves_air_timer() {
        let mut m = Motion::new([0;3]);
        let mut r = Random(1);
        assert_eq!(m.step_q8(GREEN,[100;3].map(|v|v<<8),S::ZERO,S::ONE,S::ZERO,1,&mut r,|_,p|(p,false)),(0,true));
        // 8 - 0.9 = 7.1, and a 1.5 update-rate step of it
        assert_eq!(m.velocity_y,S::int(8)-S::ratio(9,10));
        assert_eq!(m.pos,[W::ZERO,(m.velocity_y*S::ratio(3,2)).to_w(),W::units(3)]);
        assert_eq!(m.timer,220);
        assert_eq!(m.scale,1500);
    }
    #[test]
    fn only_falling_hearts_flutter_across_the_line_to_link() {
        for kind in [HEART, SEEDS, GREEN] {
            let mut motion = Motion::new([0, 60, 0]);
            motion.velocity_y = S::int(-3);
            let mut random = Random(1);
            motion.step_q8(kind, [0, 0, 120].map(|v|v<<8), S::ZERO, S::ONE, S::ZERO, 1, &mut random, |_,p| (p,false));
            if kind == HEART {
                assert_eq!(motion.flutter, 1500);
                assert!(motion.pos[0] < W::units(-2));
                assert_eq!(motion.pos[2], W::units(0));
                assert_eq!(motion.velocity_y, S::ratio(-19, 10));
            } else {
                assert_eq!(motion.flutter, 0);
                assert_eq!(motion.pos[0], W::units(0));
                assert_eq!(motion.pos[2], W::units(3));
                assert_eq!(motion.velocity_y, S::ratio(-39, 10));
            }
        }
    }

    #[test]
    fn scrub_heart_stays_in_its_room_until_the_pickup_flight() {
        let pos = [-946, -1880, -767];
        let mut span = 3;
        let mut random = Random(77);
        let mut control = Random(77);
        control.zero_one();
        let drop = Drop::SCRUB_HEART;
        assert_eq!(drop.origin.yaw(&mut random), 0);
        let (owner, mut m) = drop.origin.place(drop.kind, pos, 9, 3, &mut span);
        assert_eq!((owner, span), (9, 4));
        assert_eq!(m.scale, 20000);
        assert_eq!(m.velocity_y, S::ZERO);
        for tick in 0..450 {
            assert_eq!(m.step_q8(HEART, [-915, -1880, -767].map(|v|v<<8), S::ZERO, S::ONE, S::ZERO, tick, &mut random,
                |_,_| panic!("stationary heart queried movement")), (0,true));
            assert!(m.timer < 0 && m.visible());
            assert_eq!(m.pos, pos.map(W::units));
        }
        assert_eq!(random.0, control.0);
        let link = [-916, -1830, -767];
        for tick in 0..=15 {
            let result = m.step_q8(HEART, link.map(|v|v<<8), S::ZERO, S::ONE, S::ZERO, tick, &mut random, |_,_| unreachable!());
            assert_eq!(result, (if tick == 0 { HEART_PICKUP } else { 0 }, tick < 15));
            assert_eq!(m.timer, 15 - tick as i16);
        }
    }

    #[test]
    fn thrown_and_auto_collected_hearts_keep_their_original_lifetime() {
        let mut span = 8;
        for origin in [Origin::Table, Origin::Direct, Origin::Collected] {
            let mut random = Random(118);
            if origin != Origin::Collected {
                let mut control = Random(118);
                assert_eq!(origin.yaw(&mut random), spawn_yaw(&mut control, origin == Origin::Direct));
                assert_eq!(random.0, control.0);
            }
            let (owner, mut motion) = origin.place(HEART, [0; 3], 9, 8, &mut span);
            assert_eq!((owner, span), (u8::MAX, 8));
            let end = if origin == Origin::Collected {
                assert!(motion.stage == MotionStage::Collected);
                15
            } else {
                assert!(motion.stage == MotionStage::Airborne);
                assert_eq!(motion.velocity_y, S::int(8));
                motion.stage = MotionStage::Resting;
                220
            };
            for tick in 1..=end {
                assert_eq!(motion.step_q8(HEART, [300; 3].map(|v|v<<8), S::ZERO, S::ONE, S::ZERO, tick, &mut random,
                    |_,_| unreachable!()), (0,tick < end));
                if motion.timer == 39 { assert!(!motion.visible()); }
            }
        }
        let _ = Origin::ScrubHeart.place(HEART, [0; 3], 9, 4, &mut span);
        assert_eq!(span, 8, "reusing an old slot cannot shrink the room span");
    }

    #[test]
    fn pickup_uses_preupdate_distances_and_awards_once_before_collection_visual() {
        let mut m = Motion::new([32,0,0]);
        let mut r = Random(1);
        assert_eq!(m.step_q8(BLUE,[0;3],-S::ONE,S::ZERO,S::ZERO,1,&mut r,|_,p|(p,false)),(0,true));
        assert_eq!(m.step_q8(BLUE,[0;3],-S::ONE,S::ZERO,S::ZERO,2,&mut r,|_,p|(p,false)),(5,true));
        assert_eq!(m.timer,15);
        for tick in 0..14 { assert_eq!(m.step_q8(BLUE,[0;3],S::ZERO,S::ONE,S::ZERO,tick,&mut r,|_,p|(p,false)),(0,true)); }
        assert_eq!(m.step_q8(BLUE,[0;3],S::ZERO,S::ONE,S::ZERO,15,&mut r,|_,p|(p,false)),(0,false));
    }
}
