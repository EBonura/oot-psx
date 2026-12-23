//! EnKusa_DropCollectible and the child currency portion of En_Item00.

#[path = "../../../game/src/collectible_tables.rs"]
mod tables;

pub const GREEN: u8 = 0;
pub const BLUE: u8 = 1;
pub const RED: u8 = 2;
const HEART: u8 = 3;
const BOMBS: u8 = 4;
const ARROWS_SMALL: u8 = 8;
const ARROWS_MEDIUM: u8 = 9;
const STICK: u8 = 13;
const MAGIC_LARGE: u8 = 14;
const MAGIC_SMALL: u8 = 15;
const SEEDS: u8 = 16;
const FLEXIBLE: u8 = 18;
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
    pub fn zero_one(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        // NTSC N64 qrand samples the lower23 bits, before the later platform fix.
        f32::from_bits((self.0 & 0x007f_ffff) | 0x3f80_0000) - 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drop { pub kind: u8, pub quantity: u8, pub direct: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection { None, Fairy, Items(Drop) }

/// func_8001F404 age conversion, owned-item rejection and full-health conversion.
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
    if kind == HEART && c.health == c.health_capacity { kind = GREEN; }
    Some(kind)
}

pub fn table_drop(table: u8, index: u8, c: &Context) -> Selection {
    if index >= 16 { return Selection::None; }
    let table = if table >= 13 { 0 } else { table };
    let mut offset = usize::from(table) * 16 + usize::from(index);
    let mut kind = tables::DROP_IDS[offset];
    if kind == FLEXIBLE {
        if c.health <= 0x10 { return Selection::Fairy; }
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
            kind, quantity: tables::DROP_QUANTITIES[offset], direct: false,
        }),
        _ => Selection::None,
    }
}

pub fn grass_drop(params: u16, random: &mut Random, c: &Context) -> Selection {
    match params & 3 {
        0 | 2 => table_drop(((params >> 8) & 15) as u8, (random.zero_one() * 16.0) as u8, c),
        1 => {
            let kind = if random.zero_one() < 0.5 { SEEDS } else { HEART };
            eligible(kind, c).map_or(Selection::None,
                |kind| Selection::Items(Drop { kind, quantity: 1, direct: true }))
        }
        _ => Selection::None,
    }
}

pub fn spawn_yaw(random: &mut Random, direct: bool) -> i16 {
    let value = random.zero_one();
    if direct { ((value - 0.5) * 65536.0) as i32 as i16 }
    else { (value * 40000.0) as i32 as i16 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MotionStage { Airborne, Landed, Resting, Collected }

#[derive(Clone, Copy)]
pub struct Motion {
    pub pos: [f32; 3],
    pub velocity_y: f32,
    pub scale: f32,
    pub stage: MotionStage,
    pub timer: i16,
    pub rotation_z: i16,
}

impl Motion {
    pub fn new(pos: [i32; 3]) -> Self {
        Self { pos: pos.map(|v| v as f32), velocity_y: 8.0, scale: 0.0,
            stage: MotionStage::Airborne, timer: 220, rotation_z: 0 }
    }

    /// EnItem00_Update order: action, scale, movement/background, then pickup.
    /// The actor-context distances were calculated before this actor update.
    pub fn step(&mut self, kind: u8, player: [i32; 3], sin_yaw: f32, cos_yaw: f32,
        bounce_sin: f32, frame: u32, random: &mut Random,
        mut background: impl FnMut([f32; 3], [f32; 3]) -> ([f32; 3], bool),
    ) -> (u16, bool) {
        let distance_pos = self.pos;
        if self.timer > 0 { self.timer -= 1; }
        if self.stage == MotionStage::Collected {
            if self.timer == 0 { return (0, false); }
            self.pos = player.map(|v| v as f32);
            self.pos[1] += 40.0 + bounce_sin * (self.timer as f32 * 0.3);
            return (0, true);
        }
        if matches!(self.stage, MotionStage::Airborne | MotionStage::Landed) {
            self.timer += 1;
            if self.velocity_y <= 2.0 {
                let offset = i32::from(self.rotation_z as u16) + 10000;
                self.rotation_z = if offset < 65535 { offset as i16 } else { -1 };
            }
            if frame & 1 == 0 {
                // Native sparkle spawning consumes these three random positions.
                // The effect renderer remains a separate actor-effect slice.
                for _ in 0..3 { random.zero_one(); }
            }
            if self.stage == MotionStage::Landed {
                self.stage = MotionStage::Resting;
                self.rotation_z = 0;
                self.velocity_y = 0.0;
            }
        } else if self.timer == 0 { return (0, false); }
        self.scale += (0.015 - self.scale) * 0.1;
        if self.stage == MotionStage::Airborne {
            self.velocity_y = (self.velocity_y - 0.9).max(-20.0);
            let previous = self.pos;
            self.pos[0] += 2.0 * sin_yaw * 1.5;
            self.pos[1] += self.velocity_y * 1.5;
            self.pos[2] += 2.0 * cos_yaw * 1.5;
            let (position, grounded) = background(previous, self.pos);
            self.pos = position;
            if grounded { self.stage = MotionStage::Landed; }
        }
        let dx = distance_pos[0] - player[0] as f32;
        let dz = distance_pos[2] - player[2] as f32;
        let dy = distance_pos[1] - player[1] as f32;
        if dx * dx + dz * dz <= 900.0 && (-50.0..=50.0).contains(&dy) {
            self.stage = MotionStage::Collected;
            self.timer = 15;
            self.rotation_z = 0;
            self.velocity_y = 0.0;
            self.scale = 0.015;
            return (match kind { GREEN => 1, BLUE => 5, RED => 20, _ => 0 }, true);
        }
        (0, true)
    }
}


