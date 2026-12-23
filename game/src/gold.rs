//! The Gold Skulltula (En_Sw with variant 1: every placement of the Deku Tree) and the token it leaves (En_Si), in fixed point.
//!
//! It shares the Skullwalltula's skeleton, clips and owner image; what is its own (the ten gold limbs, the text 0xB4, the token) the
//! kits of the rooms that place one read after their own parts (`chest_site::gold_part`, `GOLD_CHUNKS`), and on top of them is this
//! state, which the kit's loader reserves ([`GOLD_WORDS`]). The draw is `gold_draw.rs`. Positions are Q8 ([`W`]), the surface basis and scalars Q12, angles s16 binang.
//!
//! Not here: variant 2 (spot04's, scaled to nothing by day, and Kokiri Forest has no night before Hyrule Field) and variants 3 and 4
//! (jumping out of soil, crates and trees, which no room in scope has), and a token pulled in by the boomerang or the hookshot.
use crate::{
    actors::Entry,
    collision::{self, Col},
    dyna_owners::ActorOwner,
    item_hits::{AcShape, ItemHits},
    nf::{S, W},
    skeleton::Skm,
    skullwall::{self as sw, Anim, Clips},
};

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

/// The most Gold Skulltulas one room places (room 3).
pub const MAX_GOLD: usize = 2;
/// Words of arena the kit of a room with gold reserves (`tools/arena-pack-check.rs` reads this line).
/// Exactly the world's size on the console (two actors of 460 B, the set, its parsed limbs, the seed and two bytes); a host build's references are wider.
#[cfg(target_arch = "mips")]
pub const GOLD_WORDS: usize = 242;
#[cfg(target_arch = "mips")]
const _: () = assert!(core::mem::size_of::<World>().div_ceil(4) == GOLD_WORDS);
#[cfg(not(target_arch = "mips"))]
pub const GOLD_WORDS: usize = core::mem::size_of::<World>().div_ceil(4);

/// The resident kit's gold (set by `Models::room_kit_load`, gone with the kit).
pub static mut GOLD: Option<&'static mut World> = None;

/// `object_st_Anim_000304`.
const SWING: u8 = 0;
const TEXT_TOKEN: u32 = 0xB4;

/// En_Si freezes Player on pickup and refreshes that hold until TEXT_STATE_CLOSING.
/// Blocking pad input alone lets an airborne Link land behind the token message.
#[derive(Default)]
pub struct TokenFreeze(u8);

impl TokenFreeze {
    /// Actor_UpdateAll decrements freezeTimer before testing whether Player may run.
    #[inline(always)]
    pub fn held(&mut self) -> bool {
        self.0 = self.0.saturating_sub(1);
        self.0 != 0
    }

    #[inline(always)]
    pub fn message(&mut self, text: u16, closing: bool) {
        if u32::from(text) == TEXT_TOKEN && !closing { self.0 = 10; }
    }
}

pub const SFX_ROLL: u16 = 0x39DA;
pub const SFX_MARK: u16 = 0x4843;
/// `unk_420`: 0.2 radians a tick at the middle of a step, 0.4 while it dies.
const TURN: i16 = 2086;
const TURN_DEAD: i16 = 4172;
/// Owner slots past the actor pool's: gold is in no pool category, so the pool never sees these.
const OWNER_SLOT: u8 = 200;

/// All zeros is a dead slot, as the reserved memory starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage { Gone = 0, Crawl, Die, Token, Message }

pub type V = [i32; 3];

pub struct Gold {
    pub stage: Stage,
    pub health: u8,
    /// `unk_392` invulnerability, `unk_390` touch cooldown, `unk_394` burn ticks, `unk_38A` ticks before a step, the red filter.
    invuln: u8,
    cooldown: u8,
    burn: u8,
    hold: u8,
    pub color_timer: u8,
    /// The flag group and bit of its token.
    group: u8,
    flag: u8,
    /// Damage of the last collision pass, and whether it touched Link (the spider's attack, then the token's pickup).
    hurt: u8,
    touched: bool,
    /// `unk_38E` rest and `unk_38C` crawl ticks.
    rest: i16,
    crawl: i16,
    turn: i16,
    /// The spider's turn about its wall's normal; the token's yaw.
    pub heading: i16,
    /// The token's scale (Q12).
    pub scale: i16,
    pub pos: [W; 3],
    /// `unk_370`, `unk_364`, `unk_37C` at heading 0.
    right: V,
    pub normal: V,
    forward: V,
    pub anim: Anim,
}

pub struct World {
    pub actors: [Gold; MAX_GOLD],
    /// The kit's gold set: a bundle of the gold limbs' skeleton, the text and the token ([`PART_LIMBS`]).
    pub set: Option<&'static [u8]>,
    /// The set's gold limbs ([`PART_LIMBS`]), parsed once by [`World::fill`]: the draw parsed (and so validated every triangle of) them
    /// twice a frame.
    pub limbs: Option<Skm<'static>>,
    random: u32,
    /// `play->state.frames`, low bits.
    pub frames: u8,
    /// A picked token's text is on screen.
    reading: bool,
}

/// What a tick asks of the owner's caller, past its sounds.
#[derive(Clone, Copy, Default)]
pub struct Events { pub finishing_blow: bool, pub text: Option<&'static [u8]> }

fn cross(a: V, b: V) -> V {
    [(a[1] * b[2] - a[2] * b[1]) >> 12, (a[2] * b[0] - a[0] * b[2]) >> 12, (a[0] * b[1] - a[1] * b[0]) >> 12]
}
fn dot(a: V, b: V) -> i32 { (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) >> 12 }

ovl! {
/// `Rand_ZeroOne() * range`, whole.
fn pick(seed: &mut u32, range: u32) -> i16 {
    *seed = psx_fx::NrLcg::step(*seed);
    ((*seed >> 8 & 0x7FFF) * range >> 15) as i16
}
}
/// The gold set's parts, in the order `chunk-cp --split-set` keeps them: the gold limbs, the text, the token (read last, its
/// flame and noise kept behind its table).
pub const PART_LIMBS: usize = 0;
pub const PART_TEXT: usize = 1;
pub const PART_TOKEN: usize = 2;
ovl! {
/// Part `k` of the gold set (`chunk_bundle`'s layout; the cook checked it).
pub fn part(set: &'static [u8], k: usize) -> &'static [u8] {
    let word = |at: usize| psx_math::le::read_u32(set, at) as usize;
    let mut at = 4 + 4 * word(0);
    for i in 0..k { at += (word(4 + 4 * i) + 3) & !3; }
    &set[at..at + word(4 + 4 * k)]
}
}

/// Where the shell's texel steps fall: `S_STEPS[k]` is the first cosine whose `(acos * 2700 >> 16) >> 5` (the arc cosine as
/// `shield_material::acos_angle` takes it, in binangs) is below `k + 1`, and `T_STEPS` the same for `((acos * 900 >> 16) << 1) >> 5`. Both
/// fall as the cosine rises, so the texel of a cosine is the count of steps above it ([`texel`]); `the_step_tables_equal_the_arc_cosine`
/// checks every cosine.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.rodata")]
pub static S_STEPS: [i16; 42] = [4085, 4051, 3994, 3916, 3816, 3695, 3552, 3391, 3210, 3012, 2797, 2567, 2323, 2065, 1796, 1517, 1230, 935, 637,
    334, 29, -275, -579, -879, -1174, -1462, -1743, -2014, -2274, -2521, -2754, -2973, -3173, -3357, -3522, -3668, -3793, -3898, -3980,
    -4041, -4079, -4095];
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.rodata")]
pub static T_STEPS: [i16; 28] = [4070, 3994, 3869, 3695, 3474, 3210, 2907, 2567, 2195, 1796, 1375, 935, 485, 29, -427, -879, -1319, -1743,
    -2145, -2521, -2865, -3173, -3442, -3668, -3849, -3980, -4063, -4095];

ovl! {
/// The texel along one axis of a vertex whose normal meets the look-at direction at `cosine` (Q12).
pub fn texel(steps: &[i16], cosine: i32) -> i32 {
    // A walk down the steps: a bisection took 88 bytes of the Skullwall image, which must not grow.
    // Eight steps at a time first: they only fall.
    let mut n = 0;
    while n + 8 <= steps.len() && cosine < i32::from(steps[n + 7]) { n += 8; }
    while n < steps.len() && cosine < i32::from(steps[n]) { n += 1; }
    n as i32
}
}

impl Gold {
    ovl! {
    /// `func_80B0BE20`: the basis turned from the old normal onto the surface's.
    fn stand_on(&mut self, normal: V) {
        let to = normal.map(|v| v >> 3);
        // Rotation by the angle between the normals about their cross product, without its sine: v c + a x v + a (a . v) / (1 + c).
        let axis = cross(self.normal, to);
        let c = dot(self.normal, to);
        if c > -4095 && axis != [0; 3] {
            let turned = cross(axis, self.right);
            let along = (dot(axis, self.right) << 12) / (4096 + c);
            self.right = core::array::from_fn(|i| ((self.right[i] * c) >> 12) + turned[i] + ((axis[i] * along) >> 12));
        }
        let forward = cross(self.right, to);
        let length = crate::fixed::isqrt(forward[0] * forward[0] + forward[1] * forward[1] + forward[2] * forward[2]).max(1);
        self.forward = forward.map(|v| (v << 12) / length);
        self.normal = to;
    }
    }
    ovl! {
    /// `func_80B0C0CC(this, play, 1)`: onto the surface under it, or the wall ahead of that, or round the edge it stands over.
    fn attach(&mut self, col: &Col<'_>) {
        let home = self.pos.map(W::trunc);
        let toward = |from: V, v: V, units: i32| -> V { core::array::from_fn(|i| from[i] + ((v[i] * units + 2048) >> 12)) };
        let hit = |from: V, to: V| col.line_test(from, to, collision::CHECK_ALL, collision::IGNORE_PROJECTILES);
        let (above, below) = (toward(home, self.normal, 18), toward(home, self.normal, -18));
        let found = match hit(above, below) {
            Some(under) => hit(above, toward(above, self.forward, 24)).or(Some(under)),
            None => hit(below, toward(below, self.forward, -24)).or_else(|| hit(below, toward(below, self.right, 24)))
                .or_else(|| hit(below, toward(below, self.right, -24))),
        };
        if let Some(found) = found {
            self.stand_on(col.normal(found.poly));
            self.pos = found.pos.map(W::units);
        }
    }
    }
    ovl! {
    /// `EnSw_Init` for variant 1 of `entry` (its params already known to be gold and not taken).
    fn place(&mut self, entry: &Entry, col: Option<&Col<'_>>, clips: &Skm<'_>, rest: i16) -> Option<()> {
        let (s, c) = (sw::sin(entry.rot_y) >> 3, sw::cos(entry.rot_y) >> 3);
        self.right = [c, 0, -s];
        self.normal = [0, 4096, 0];
        self.forward = [s, 0, c];
        self.pos = entry.pos().map(W::units);
        if let Some(col) = col { self.attach(col); }
        (self.group, self.flag) = token_flag(entry.params as u16);
        self.health = 2;
        self.rest = rest;
        self.stage = Stage::Crawl;
        self.anim.change(clips, SWING, S::ONE, S::ZERO, S::ZERO, true, 0)
    }
    }
    ovl! {
    /// Its right and forward axes now: the basis turned by `heading` about the normal.
    pub fn axes(&self) -> [V; 2] {
        let (s, c) = (sw::sin(self.heading), sw::cos(self.heading));
        let mix = |a: V, b: V, s: i32| -> V { core::array::from_fn(|i| (a[i] * c + b[i] * s) >> 15) };
        [mix(self.right, self.forward, -s), mix(self.forward, self.right, s)]
    }
    }
    ovl! {
    /// The one sphere's centre: limb 2's `(0, -300, 0)` through the draw's tilt, on the wall's side of it.
    fn centre(&self) -> [i16; 3] {
        let forward = self.axes()[1];
        core::array::from_fn(|i| (self.pos[i].trunc() + ((self.normal[i] * 3 + forward[i] * 7) >> 12)) as i16)
    }
    }
    fn owner(slot: usize) -> ActorOwner { ActorOwner { profile: sw::ACTOR_ID, slot: OWNER_SLOT + slot as u8, generation: 1 } }
    /// The sphere is registered for attacks on it: only while it crawls.
    fn hittable(&self) -> bool { self.stage == Stage::Crawl && self.invuln == 0 }

    ovl! {
    /// `func_80B0D590`: rest, then steps that turn it in place.
    fn crawl(&mut self, end: i32, odd: bool, random: &mut u32) -> bool {
        if self.rest != 0 {
            self.rest -= 1;
            if self.rest != 0 { return false; }
            self.turn = if odd { -TURN } else { TURN };
            self.hold = 1;
            self.crawl = (30 + pick(random, 60)) * 2;
            return true;
        }
        self.crawl -= 1;
        if self.crawl == 0 {
            self.rest = (15 + pick(random, 30)) / 2;
            self.hold = 0;
            self.anim.speed = S::ZERO;
        } else if self.hold != 0 {
            self.hold -= 1;
            self.anim.speed = if self.hold == 0 { S::int(8) } else { S::ZERO };
            return self.hold == 0;
        } else {
            if self.anim.on_frame(end) { self.hold = 2; }
            // sin(180 degrees * frame / end) * unk_420.
            let step = sw::sin((self.anim.frame.0 * 8 / end) as i16) * i32::from(self.turn);
            self.heading = self.heading.wrapping_add((step >> 15) as i16);
        }
        false
    }
    }
}

/// `EnSw_Init`'s decoding of a gold placement's params: the flag group (less one) and the token's bit in it.
pub fn token_flag(params: u16) -> (u8, u8) { ((params >> 8 & 0x1F) as u8 - 1, params as u8) }
/// A gold placement this owner builds: bit 15 set and variant 1 (`((params - 0x8000) >> 13) + 1`).
pub fn is_gold(entry: &Entry) -> bool { entry.id == sw::ACTOR_ID && entry.params as u16 >> 13 == 4 && entry.params & 0x1F00 != 0 }

impl World {
    /// The zeroed kit memory as a world without actors, and the set they are drawn from.
    #[inline(always)]
    pub fn reserve(memory: &'static mut [u32], set: Option<&'static [u8]>) -> Option<&'static mut Self> {
        if memory.len() * 4 < core::mem::size_of::<Self>() { return None; }
        // SAFETY: the memory is the kit's own words, zeroed, as long as the world and used for nothing else; all zeros is a valid
        // `World`: gone actors, zero numbers, `false`, and `None` for the set.
        let world = unsafe { &mut *memory.as_mut_ptr().cast::<Self>() };
        world.set = set;
        world.random = 0x95;
        Some(world)
    }
    ovl! {
    /// The room's gold placements whose tokens are not taken yet.
    pub fn fill(&mut self, entries: &[Entry], col: Option<&Col<'_>>, clips: &Skm<'_>, taken: impl Fn(u8) -> u8) -> Option<()> {
        self.limbs = self.set.and_then(|set| Skm::new(part(set, PART_LIMBS)));
        let mut slots = self.actors.iter_mut();
        for entry in entries.iter().filter(|e| is_gold(e)) {
            let (group, flag) = token_flag(entry.params as u16);
            if taken(group) & flag != 0 { continue; }
            let rest = 15 + pick(&mut self.random, 30);
            slots.next()?.place(entry, col, clips, rest)?;
        }
        Some(())
    }
    }
    ovl! {
    /// `EnSw_Update` and `EnSi_Update` of each.
    pub fn update(&mut self, eye: [W; 3], clips: &Skm<'_>, hits: &mut ItemHits, save: &mut crate::save::SaveContext, message: [u32; 2],
        mut sound: impl FnMut(u16)) -> Option<Events> {
        let mut out = Events::default();
        self.frames = self.frames.wrapping_add(1);
        let end = clips.frames(SWING)? - 1;
        for slot in 0..MAX_GOLD {
            let g = &mut self.actors[slot];
            match g.stage {
                Stage::Gone => continue,
                Stage::Token => {
                    // Math_SmoothStepToF(&scale, 0.25, 0.4, 1.0, 0.0).
                    g.scale += ((1024 - i32::from(g.scale)) * 2 / 5) as i16;
                    g.heading = g.heading.wrapping_add(0x400);
                    if core::mem::take(&mut g.touched) && message[0] == 0 {
                        save.inventory.tokens = save.inventory.tokens.saturating_add(1);
                        save.inventory.quest_items |= 1 << crate::pause::quest::SKULL_TOKEN;
                        out.text = self.set.map(|set| part(set, PART_TEXT));
                        g.stage = Stage::Message;
                        self.reading = false;
                    }
                    continue;
                }
                Stage::Message => {
                    let open = message[0] != 0 && message[1] == TEXT_TOKEN;
                    if self.reading && !open {
                        save.set_gs_flags(g.group, g.flag);
                        g.stage = Stage::Gone;
                    }
                    self.reading |= open;
                    continue;
                }
                Stage::Crawl | Stage::Die => {}
            }
            if g.color_timer != 0 { g.color_timer -= 1; }
            g.anim.advance(clips)?;
            if hits.take(Gold::owner(slot)).is_some() { g.hurt = g.hurt.max(1); }
            let hurt = core::mem::take(&mut g.hurt);
            if g.hittable() && hurt != 0 {
                g.invuln = 16;
                g.color_timer = 16;
                g.health = g.health.saturating_sub(hurt);
                if g.health != 0 {
                    sound(sw::SFX_DAMAGE);
                } else {
                    out.finishing_blow = true;
                    g.anim.speed = S::int(8);
                    g.turn = if self.frames & 1 == 0 { TURN_DEAD } else { -TURN_DEAD };
                    g.burn = 10;
                    g.stage = Stage::Die;
                    sound(sw::SFX_DEAD);
                }
            } else if g.cooldown == 0 && core::mem::take(&mut g.touched) {
                g.cooldown = 30;
            }
            let rolls = if g.stage == Stage::Crawl {
                g.crawl(end, self.frames & 1 != 0, &mut self.random)
            } else {
                g.heading = g.heading.wrapping_add(g.turn);
                let on = g.anim.on_frame(end);
                if g.invuln == 0 {
                    if g.burn == 0 {
                        sound(SFX_MARK);
                        for i in 0..3 { g.pos[i] += W((g.normal[i] * 10) >> 4); }
                        g.heading = 0;
                        g.scale = 102;
                        g.touched = false;
                        g.stage = Stage::Token;
                        continue;
                    }
                    g.burn -= 1;
                    if g.burn != 0 { sw::burn_flame(g.pos); }
                }
                on
            };
            // func_80B0CEA8: within 380 of the camera.
            if rolls && sw::distance(g.pos, eye) < W::units(380) { sound(SFX_ROLL); }
            if g.cooldown != 0 { g.cooldown -= 1; }
            if g.invuln != 0 { g.invuln -= 1; }
            if g.hittable() {
                let _ = hits.register(AcShape { owner: Gold::owner(slot), element: 0, centre: g.centre(), radius: 21, height: 0, accepts: 0xFFC3_FFFE });
            }
        }
        Some(out)
    }
    }

    /// The sphere of each that a blade can hit this tick, with the owner the winning hit names.
    pub fn targets(&self) -> impl Iterator<Item = (ActorOwner, [i16; 3])> + '_ {
        self.actors.iter().enumerate().filter(|(_, g)| g.hittable()).map(|(i, g)| (Gold::owner(i), g.centre()))
    }
    ovl! {
    /// A blade's hit of `damage` points; false when `owner` is no gold that can be hit.
    pub fn strike(&mut self, owner: ActorOwner, damage: u8) -> bool {
        let Some(g) = self.actors.get_mut(usize::from(owner.slot.wrapping_sub(OWNER_SLOT))) else { return false };
        if !g.hittable() { return false; }
        g.hurt = g.hurt.max(damage);
        true
    }
    }
    ovl! {
    /// What each does to Link's body this tick: `visit(centre, position, attack)` for a crawling spider's sphere, whether its attack
    /// collider is on, answers whether the attack landed; a token takes Link's cylinder `(bottom, radius, height)` against its own
    /// (radius 20, height 18, 2 up).
    pub fn contacts(&mut self, body: Option<([i32; 3], i32, i32)>, mut visit: impl FnMut([i16; 3], [i32; 3], bool) -> bool) {
        for g in &mut self.actors {
            let at = g.pos.map(W::trunc);
            match g.stage {
                Stage::Crawl => if visit(g.centre(), at, g.cooldown == 0) { g.touched = true; },
                Stage::Token => if let Some((bottom, radius, height)) = body {
                    let (dx, dz) = (bottom[0] - at[0], bottom[2] - at[2]);
                    let reach = radius + 20;
                    let (low, high) = (at[1] + 2, at[1] + 20);
                    g.touched = dx.abs() < reach && dz.abs() < reach && dx * dx + dz * dz < reach * reach
                        && bottom[1] <= high && bottom[1] + height >= low;
                },
                _ => {}
            }
        }
    }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_text_holds_a_falling_player_until_the_last_freeze_expires() {
        let mut freeze = TokenFreeze::default();
        freeze.message(0x102f, false);
        assert!(!freeze.held());
        for _ in 0..24 {
            freeze.message(0xb4, false);
            assert!(freeze.held());
        }
        freeze.message(0xb4, true);
        for _ in 0..8 { assert!(freeze.held()); }
        assert!(!freeze.held());
        assert!(!freeze.held());
    }

    /// `shield_material::acos_angle`, the arc cosine the shell's texture coordinates were computed with before the step tables.
    fn acos(cosine: i32) -> i32 {
        let c = cosine.clamp(-4096, 4096);
        if c == 4096 { return 0; }
        if c == -4096 { return 32768; }
        if c == 0 { return 16384; }
        let (mut low, mut high) = (0, 32768);
        while high - low > 1 {
            let middle = (low + high) / 2;
            if crate::fixed::cos(middle as i16) > c { low = middle } else { high = middle }
        }
        high
    }

    #[test]
    fn the_shell_look_pair_through_the_matrix_product_equals_the_plain_sums() {
        use psx_gte::math::Mat3I16;
        let mut seed = 0x1234_5678u32;
        let mut angle = || { seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345); (seed >> 16) as i16 };
        for _ in 0..20_000 {
            let look = crate::skeleton::euler_zyx((angle(), angle(), angle()));
            let rot = crate::skeleton::euler_zyx((angle(), angle(), angle()));
            let pair = Mat3I16 { m: [look.m[0], look.m[1].map(|v| v.wrapping_neg()), [0; 3]] };
            let m = pair.mul(&rot).m;
            for k in 0..3 {
                let (mut across, mut up) = (0i32, 0i32);
                for i in 0..3 {
                    across += i32::from(look.m[0][i]) * i32::from(rot.m[i][k]);
                    up += i32::from(look.m[1][i]) * i32::from(rot.m[i][k]);
                }
                assert_eq!(i32::from(m[0][k]) >> 5, across >> 17);
                assert_eq!(i32::from(m[1][k]) >> 5, (-up) >> 17);
            }
        }
    }

    #[test]
    fn the_step_tables_equal_the_arc_cosine() {
        for cosine in -6000..=6000 {
            assert_eq!(texel(&S_STEPS, cosine), (acos(cosine) * 2700 >> 16) >> 5, "s at {cosine}");
            assert_eq!(texel(&T_STEPS, cosine), ((acos(cosine) * 900 >> 16) << 1) >> 5, "t at {cosine}");
        }
    }
    use crate::actors::Oact;

    fn data(name: &str) -> Vec<u8> {
        let dir = std::env::var("OOT_MIDO_DATA").expect("OOT_MIDO_DATA");
        std::fs::read(format!("{dir}/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
    }
    fn words(bytes: &[u8]) -> &'static [u8] {
        let words: Vec<u32> = bytes.chunks(4).map(|c| { let mut w = [0; 4]; w[..c.len()].copy_from_slice(c); u32::from_le_bytes(w) }).collect();
        let words = Vec::leak(words);
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len()) }
    }
    struct Room { world: &'static mut World, model: Skm<'static>, save: crate::save::SaveContext, hits: ItemHits, sounds: Vec<u16> }
    fn room(n: u8, save: &crate::save::SaveContext) -> Room {
        // A byte copy: the save holds plain numbers only.
        let save: crate::save::SaveContext = unsafe { core::ptr::read(save) };
        let model = Skm::new(words(&data("actors/skulltula.skm"))).unwrap();
        let col = words(&data("scenes/ydan_scene.col"));
        let col = Col::new(col).unwrap();
        let oact = words(&data(&format!("scenes/ydan_room_{n}.oact")));
        let mut set = 3u32.to_le_bytes().to_vec();
        for len in [4u32, 8, 4] { set.extend(len.to_le_bytes()); }
        set.extend([1, 0, 0, 0, 3, 3, 3, 3, 3, 3, 3, 3, 2, 0, 0, 0]);
        let world = World::reserve(Vec::leak(vec![0u32; GOLD_WORDS]), Some(words(&set))).unwrap();
        world.fill(Oact::new(oact).unwrap().entries(), Some(&col), &model, |g| save.gs_flags(g)).unwrap();
        Room { world, model, save, hits: ItemHits::new(), sounds: Vec::new() }
    }
    impl Room {
        fn tick(&mut self, message: [u32; 2]) -> Events {
            let eye = self.world.actors[0].pos;
            let sounds = &mut self.sounds;
            let out = self.world.update(eye, &self.model, &mut self.hits, &mut self.save, message, |id| sounds.push(id)).unwrap();
            self.hits.end_tick();
            out
        }
    }
    fn save() -> crate::save::SaveContext { crate::save::SaveContext::new_game() }

    #[test]
    fn each_placement_of_the_tree_hangs_on_a_wall() {
        for (n, count) in [(3u8, 2), (8, 1), (10, 1), (0, 0)] {
            let r = room(n, &save());
            let live: Vec<_> = r.world.actors.iter().filter(|g| g.stage == Stage::Crawl).collect();
            assert_eq!(live.len(), count, "room {n}");
            for g in live {
                println!("room {n}: {:?} normal {:?} right {:?} forward {:?} flag {:02x}/{}", g.pos.map(W::trunc), g.normal, g.right, g.forward, g.flag, g.group);
                assert!(g.normal[1].abs() < 2048, "room {n}: stands on {:?}", g.normal);
                for (a, b) in [(g.right, g.normal), (g.right, g.forward), (g.normal, g.forward)] { assert!(dot(a, b).abs() < 40); }
                for v in [g.right, g.normal, g.forward] { assert!((dot(v, v) - 4096).abs() < 60, "{v:?}"); }
            }
        }
    }

    #[test]
    fn it_rests_then_steps_round_in_place_with_its_roll_sound() {
        let mut r = room(10, &save());
        let start = r.world.actors[0].pos;
        let mut headings = std::collections::BTreeSet::new();
        for _ in 0..600 { r.tick([0; 2]); headings.insert(r.world.actors[0].heading); }
        assert!(headings.len() > 20 && r.sounds.iter().all(|&id| id == SFX_ROLL) && r.sounds.len() > 10, "{} {}", headings.len(), r.sounds.len());
        assert_eq!(r.world.actors[0].pos, start);
    }

    #[test]
    fn a_stick_jump_kills_a_fresh_gold_skulltula_in_one_hit() {
        use crate::sword::*;
        for (blade, hp) in [(DMG_SLASH_KOKIRI, 1), (DMG_JUMP_KOKIRI, 2), (DMG_DEKU_STICK, 2), (DMG_JUMP_MASTER, 8)] {
            let mut r = room(10, &save());
            let damage = skulltula_damage(blade);
            assert_eq!(damage, hp);
            assert!(r.world.strike(Gold::owner(0), damage));
            assert_eq!(r.tick([0; 2]).finishing_blow, hp >= 2);
            assert_eq!(r.world.actors[0].health, 2u8.saturating_sub(hp));
        }
    }

    #[test]
    fn two_cuts_kill_it_and_its_token_counts_once_and_stays_taken() {
        let mut r = room(10, &save());
        let owner = Gold::owner(0);
        assert!(r.world.strike(owner, 1));
        r.tick([0; 2]);
        assert_eq!((r.world.actors[0].health, r.sounds.last()), (1, Some(&sw::SFX_DAMAGE)));
        assert!(!r.world.strike(owner, 1), "red filter");
        for _ in 0..20 { r.tick([0; 2]); }
        assert!(r.world.strike(owner, 2));
        assert!(r.tick([0; 2]).finishing_blow);
        assert!(r.sounds.contains(&sw::SFX_DEAD) && r.world.actors[0].stage == Stage::Die);
        let mut ticks = 0;
        while r.world.actors[0].stage == Stage::Die { r.tick([0; 2]); ticks += 1; assert!(ticks < 60); }
        assert_eq!((ticks, r.sounds.last()), (26, Some(&SFX_MARK)));
        // Killed without its token: it is back in the room.
        assert_eq!(room(10, &r.save).world.actors[0].stage, Stage::Crawl);
        for _ in 0..20 { r.tick([0; 2]); }
        assert!((1020..=1024).contains(&r.world.actors[0].scale));
        let at = r.world.actors[0].pos.map(W::trunc);
        let touch = |r: &mut Room, at: [i32; 3]| r.world.contacts(Some((at, 12, 60)), |_, _, _| false);
        touch(&mut r, [at[0] + 40, at[1], at[2]]);
        assert!(r.tick([0; 2]).text.is_none());
        touch(&mut r, [at[0] + 10, at[1] - 20, at[2]]);
        assert_eq!(r.tick([0; 2]).text, Some(&[3u8; 8][..]));
        assert_eq!((r.save.inventory.tokens, r.save.inventory.quest_items >> 23 & 1), (1, 1));
        r.tick([0; 2]);
        for _ in 0..5 { r.tick([1, 0xB4]); }
        assert_eq!(r.save.gs_flags(0), 0);
        r.tick([0; 2]);
        assert_eq!((r.save.gs_flags(0), r.save.inventory.tokens), (8, 1));
        assert!(room(10, &r.save).world.actors.iter().all(|g| g.stage == Stage::Gone));
        // The flag is the one token's: room 3's two are still there.
        assert_eq!(room(3, &r.save).world.actors.iter().filter(|g| g.stage == Stage::Crawl).count(), 2);
    }

    /// Kill the one Gold Skulltula of room 10 and take its token: the save after it.
    fn take_room_10_token() -> crate::save::SaveContext {
        let mut r = room(10, &save());
        let owner = Gold::owner(0);
        assert!(r.world.strike(owner, 1));
        for _ in 0..20 { r.tick([0; 2]); }
        assert!(r.world.strike(owner, 2));
        while r.world.actors[0].stage != Stage::Token { r.tick([0; 2]); }
        for _ in 0..20 { r.tick([0; 2]); }
        let at = r.world.actors[0].pos.map(W::trunc);
        r.world.contacts(Some(([at[0] + 10, at[1] - 20, at[2]], 12, 60)), |_, _, _| false);
        assert!(r.tick([0; 2]).text.is_some());
        r.tick([0; 2]);
        for _ in 0..5 { r.tick([1, 0xB4]); }
        r.tick([0; 2]);
        assert_eq!((r.save.gs_flags(0), r.save.inventory.tokens), (8, 1));
        r.save
    }

    #[test]
    fn a_taken_token_survives_a_card_write_and_an_independent_cold_read() {
        let taken = take_room_10_token();
        let mut bytes = [0u8; crate::save::codec::SIZE];
        crate::save::codec::encode(&taken, &mut bytes).unwrap();
        // A fresh context that never saw the token, as a console powered off and on.
        let mut cold = crate::save::SaveContext::new_game();
        cold.reset_new_game();
        assert_eq!((cold.gs_flags(0), cold.inventory.tokens), (0, 0));
        crate::save::codec::decode(&bytes, &mut cold).unwrap();
        assert_eq!((cold.gs_flags(0), cold.inventory.tokens, cold.inventory.quest_items >> 23 & 1), (8, 1, 1));
        assert!(room(10, &cold).world.actors.iter().all(|g| g.stage == Stage::Gone));
        assert_eq!(room(3, &cold).world.actors.iter().filter(|g| g.stage == Stage::Crawl).count(), 2);
        assert_eq!(room(8, &cold).world.actors.iter().filter(|g| g.stage == Stage::Crawl).count(), 1);
        // A save in the tree and a Continue copy the scene's four words only: the token's word stays.
        let flags = cold.enter_scene(0).unwrap();
        cold.manual_save_scene(0, &flags).unwrap();
        cold.continue_game(0, &flags).unwrap();
        assert_eq!((cold.gs_flags(0), cold.inventory.tokens), (8, 1));
        // A new game on the same file forgets it.
        cold.reset_new_game();
        assert_eq!((cold.gs_flags(0), cold.inventory.tokens), (0, 0));
        assert_eq!(room(10, &cold).world.actors[0].stage, Stage::Crawl);
    }

    #[test]
    fn a_missed_token_is_not_counted_and_its_skulltula_is_back_after_a_cold_read() {
        let mut r = room(10, &save());
        let owner = Gold::owner(0);
        assert!(r.world.strike(owner, 1));
        for _ in 0..20 { r.tick([0; 2]); }
        assert!(r.world.strike(owner, 2));
        for _ in 0..80 { r.tick([0; 2]); }
        assert_eq!(r.world.actors[0].stage, Stage::Token);
        // Link leaves without touching it.
        let mut bytes = [0u8; crate::save::codec::SIZE];
        crate::save::codec::encode(&r.save, &mut bytes).unwrap();
        let mut cold = crate::save::SaveContext::new_game();
        crate::save::codec::decode(&bytes, &mut cold).unwrap();
        assert_eq!((cold.gs_flags(0), cold.inventory.tokens, cold.inventory.quest_items >> 23 & 1), (0, 0, 0));
        assert_eq!(room(10, &cold).world.actors[0].stage, Stage::Crawl);
    }

    #[test]
    fn gold_flags_survive_a_card_round_trip_beside_each_other() {
        let mut save = save();
        save.set_gs_flags(0, 8);
        save.set_gs_flags(12, 2);
        save.set_gs_flags(0, 2);
        assert_eq!((save.gs_flags(0), save.gs_flags(12), save.gs_flags(1), save.gs_flags(13)), (10, 2, 0, 0));
    }
}
