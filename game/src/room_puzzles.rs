//! Room puzzle actors (the Puzzles owner, module 19): the switches, and the other fixed-function actors that a room's puzzle is
//! built from. Everything here is data driven: a room's actors are built from its placements (actor id, position, yaw, params),
//! their state is plain numbers, and the only things they share with the rest of the game are the scene switch flags
//! (`ActiveSceneFlags`, which every scene has) and Link's position. A later dungeon needs no code here: its OACT lists the same
//! actor ids, and the scene's hooks (build on room change, tick, draw) are the three calls of [`Op`].
//!
//! `Obj_Switch` (`z_obj_switch.c`), floor and eye types. The eye is a wall target that a Slingshot seed closes (`ItemHits`: the actor
//! offers a hurtable cylinder each tick and reads last tick's hit) only when the seed flew against the eye's facing (`ObjSwitch_EyeIsHit`:
//! `ABS(yawDiff) > 0x5000`). Its four animation states select a texture in [`draw`].
//! The floor plate sinks when Link stands on it and sets its switch flag
//! (`params`: type bits 0..2, subtype bits 4..6 once/toggle/hold, flag bits 8..13). Its pooled collision box follows its
//! height. Pooled plates check the supporting actor, falling back to footprint only for an unpooled plate.
//! [`switch_flag`] sets the flag immediately. Motion waits for switch attention or the 100-tick timeout.
//! Crystal and rusty switches are outside the floor and eye handlers.
//!
//! `Bg_Breakwall` (`z_bg_breakwall.c`), the bombable wall of room 7 (params 0x2012: `BWALL_WALL`, switch flag 0x12): `BgBreakwall_Init` kills
//! it when its flag is set, `BgBreakwall_WaitForObject` makes its collision a Dyna wall (here a pool box turned to its yaw), `BgBreakwall_Draw`
//! draws object_bwall's quad (a model of the room's bundle). Not ported: `BgBreakwall_Wait`, the blast that breaks it (its quad collider takes
//! only explosions and the hammer, `0x48`, and the child section has neither: no Bombs, no Bombchus), with its fragments (En_A_Obj), sound and
//! the flag it sets; the King Dodongo types (2, 3).

use crate::{actor_owner::ActorOwner, actors::Oact, collision::Col, dyna_owners::Owners, dyna_pool::{self, BoxSpec}, item_hits::{AcShape, ItemHits, DMG_SLINGSHOT}, prm::Prm, save::ActiveSceneFlags, vram::TexSlot};
use psx_gte::math::Mat3I16;

/// `ACTOR_OBJ_SWITCH`.
pub const SWITCH_ID: u16 = 0x12a;
/// Switches a room can have (the Deku Tree's rooms have at most one each).
pub const MAX_SWITCHES: usize = 4;
/// `ACTOR_BG_YDAN_SP` (kind 1 is the wall web, kind 0 the floor web the Dungeon owner keeps) and the wall webs a room can have (room 3 has two).
pub const WEB_ID: u16 = 0x0f;
pub const MAX_WALL_WEBS: usize = 3;
/// Ticks a burning wall web lasts.
const WEB_BURN_TICKS: u8 = 30;
/// The wall web's collision (`gDTWebWallCol`: a plane 2800 wide and 2888 high at scale 0.1) in world units: half its width, its height,
/// and Link's `wallCheckRadius` that the plane keeps him out of.
const WEB_HALF_WIDTH: i32 = 140;
const WEB_HEIGHT: i32 = 289;
const LINK_WALL_RADIUS: i32 = 14;

/// `ACTOR_BG_BREAKWALL` (`z_bg_breakwall.c`, the bombable wall) and the walls a room can have (the Deku Tree has one: room 7's, before
/// door 3 to room 8, behind the room's wall web).
pub const BREAKWALL_ID: u16 = 0x59;
pub const MAX_BREAKWALLS: usize = 1;
/// `object_bwall_Col_000118` at the actor's scale of 0.1 (`sInitChain`): one plane 200 wide, from 10 under the actor to 200 over it, facing the
/// actor's +z, surface 0 / 0x7cb. The pool box has its front face on that plane and is 20 deep behind it (a fast knockback into a face with
/// nothing behind it could step through): its half extents, how far its centre is over the actor and behind the plane.
const BREAKWALL_HALF: [i16; 3] = [100, 105, 10];
const BREAKWALL_LIFT: i32 = 95;
const BREAKWALL_BACK: i32 = 10;
const BREAKWALL_SURFACE: crate::collision::SurfaceType = crate::collision::SurfaceType { data0: 0, data1: 0x7cb };

/// The actor scale of the floor plate: 0.1 across, and 33/200 high when up, 33/2000 when down (Q12). The model is in raw
/// object units (the plate is 200 wide and 100 high there).
const SCALE_XZ: i32 = 410;
const SCALE_UP: i16 = 676;
const SCALE_DOWN: i16 = 68;
/// `scale.y -= 99/2000` per tick while it sinks, `+=` while it rises (Q12).
const SCALE_STEP: i16 = 203;
/// Half the plate's width at which Link counts as standing on it (the top is 10 wide each side, the foot of its slope 24).
const HALF_WIDTH: i32 = 14;
/// The plate's Dyna frustum (`gFloorSwitchCol`: 24 across at its foot, 10 across at its top): Link walks up its sloping sides, which are floors.
const PLATE_BASE: i16 = 24;
const PLATE_INSET: i16 = 14;
/// How far above the plate's base Link's feet may be to count as standing on it (the plate is 18 high).
const STAND_HEIGHT: i32 = 30;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Up,
    Press,
    Down,
    Release,
}

#[derive(Clone, Copy)]
pub struct Switch {
    /// The plate's base: the placement's position, one unit up (`world.pos.y = home.pos.y + 1`).
    pub pos: [i32; 3],
    pub yaw: i16,
    pub params: u16,
    pub phase: Phase,
    /// `scale.y`, Q12.
    pub scale_y: i16,
    /// Press/release wait for camera attention. Only Down needs the six-tick
    /// hold release timer, so the two countdowns share this word.
    pub phase_timer: i16,
    /// The eye's texture index (0 open to 3 closed).
    pub tex: u8,
    /// Link stood on the plate in the previous tick (the toggle subtype acts on the edge).
    pub was_on_top: bool,
    /// The plate's pool slot (`pooled`) and the plate scale its box was last written for.
    pub pooled: bool,
    pub slot: u8,
    /// The switch's index in its set (its Dyna owner identity).
    pub idx: u8,
    pub synced: i16,
}

impl Switch {
    const ZERO: Self = Self { pos: [0; 3], yaw: 0, params: 0, phase: Phase::Up, scale_y: 0, phase_timer: 0, tex: 0, was_on_top: false, pooled: false, slot: 0, idx: 0, synced: 0 };

    fn is_eye(&self) -> bool {
        self.params & 7 == 2
    }
    fn owner(&self, index: usize) -> ActorOwner {
        ActorOwner { profile: SWITCH_ID, slot: index as u8, generation: 1 }
    }
    fn subtype(&self) -> u16 {
        (self.params >> 4) & 7
    }
    fn flag(&self) -> u8 {
        ((self.params >> 8) & 0x3f) as u8
    }

    /// `ObjSwitch_Init`.
    fn new(pos: [i32; 3], yaw: i16, params: u16, flags: &ActiveSceneFlags) -> Self {
        let down = flags.switch(((params >> 8) & 0x3f) as u8).unwrap_or(false);
        Self {
            pos: [pos[0], pos[1] + i32::from(params & 7 == 0), pos[2]],
            yaw,
            params,
            phase: if down { Phase::Down } else { Phase::Up },
            scale_y: if down { SCALE_DOWN } else { SCALE_UP },
            phase_timer: 0,
            tex: if down { 3 } else { 0 },
            was_on_top: false,
            pooled: false,
            slot: 0,
            idx: 0,
            synced: 0,
        }
    }

    /// Whether Link's feet are on the plate: inside its square (turned by the placement's yaw) and not above it.
    fn is_stood_on(&self, link: &Link) -> bool {
        if self.pooled {
            return link.floor_actor.is_some() && link.floor_actor == Some(self.owner(usize::from(self.idx)));
        }
        if !link.grounded || (link.pos[1] - self.pos[1]).abs() > STAND_HEIGHT {
            return false;
        }
        let (sin, cos) = (crate::fixed::sin(self.yaw), crate::fixed::cos(self.yaw));
        let (dx, dz) = (link.pos[0] - self.pos[0], link.pos[2] - self.pos[2]);
        let local_x = (dx * cos - dz * sin) / crate::fixed::ONE;
        let local_z = (dx * sin + dz * cos) / crate::fixed::ONE;
        local_x.abs() <= HALF_WIDTH && local_z.abs() <= HALF_WIDTH
    }
}

/// What the switches read of Link each tick.
#[derive(Clone, Copy)]
pub struct Link {
    pub pos: [i32; 3],
    pub grounded: bool,
    /// The Dyna owner Link's floor is (`Player::background_floor`).
    pub floor_actor: Option<ActorOwner>,
    /// What Link asks of the block he holds (`Player::push_request`).
    pub push: Push,
    /// A door carries Link through its walk (`tree_door::Walk`): the wall webs leave him to it.
    pub scripted: bool,
}

/// What Link asks of a block (a few bytes: the Op is passed by value down the owner's call chain, on the stack).
#[derive(Clone, Copy)]
pub struct Push {
    /// The block's index + 1 (0: Link holds none).
    pub block: u8,
    /// Link's yaw toward the block, and +1 pushing or -1 pulling.
    pub yaw: i16,
    pub sign: i8,
}
impl Push {
    pub const NONE: Self = Self { block: 0, yaw: 0, sign: 0 };
}

/// One `Bg_Ydan_Sp` wall web.
#[derive(Clone, Copy)]
pub struct WallWeb {
    // Latch the ignition point before the held item moves away.
    ignition: [i16; 3],
    pub pos: [i16; 3],
    pub yaw: i16,
    /// The placement's x and z rotation: the draw tilts the web by them (`Actor_Draw` with `shape.rot`), as room 3's web before the
    /// basement door (x -1,092) and room 2's (x 3,277, z 3,823). The burn test, like `Actor_WorldToActorCoords`, reads the yaw alone.
    pub tilt: [i16; 2],
    pub params: u16,
    /// 0 intact, else the ticks it still burns.
    pub timer: u8,
    pub live: bool,
    /// The side of the plane Link was last seen on outside its slab (-1, +1; 0 not yet): he is kept on that side, so a push never carries him
    /// through the plane (a door walk or a teleport into the slab).
    pub side: i8,
}

impl WallWeb {
    const ZERO: Self = Self { ignition: [0; 3], pos: [0; 3], yaw: 0, tilt: [0; 2], params: 0, timer: 0, live: false, side: 0 };

    fn position(&self) -> [i32; 3] { self.pos.map(i32::from) }

    fn destroyed_flag(&self) -> u8 {
        (self.params & 0x3f) as u8
    }
    fn burn_flag(&self) -> u8 {
        ((self.params >> 6) & 0x3f) as u8
    }

    /// `BgYdanSp_WallWebIdle`: whether a burning stick tip is on the web (in its frame: across under 100, behind the plane, under 200 up).
    fn touched_by(&self, tip: [i32; 3]) -> bool {
        // Actor_WorldToActorCoords uses Math_SinS, including its quadrant
        // rounding. Keep the dot products scaled through the strict tests.
        let (sin, cos) = (crate::nf::sin_q15(self.yaw), crate::nf::cos_q15(self.yaw));
        let [x, y, z] = self.position();
        let (dx, dy, dz) = (tip[0] - x, tip[1] - y, tip[2] - z);
        (dx * cos - dz * sin).abs() < 100 * 32767 && dx * sin + dz * cos < 32767 && dy < 200
    }
}

/// One `Bg_Breakwall` of the wall types that object_bwall draws (`BWALL_DC_ENTRANCE`, `BWALL_WALL`: params bits 13..14 under 2).
#[derive(Clone, Copy)]
pub struct Breakwall {
    pub pos: [i32; 3],
    pub yaw: i16,
    /// Its pool slot (`DynaPoly_SetBgActor`), and whether the box is written and placed.
    pub pooled: bool,
    pub slot: u8,
    pub boxed: bool,
}

impl Breakwall {
    const ZERO: Self = Self { pos: [0; 3], yaw: 0, pooled: false, slot: 0, boxed: false };

    fn owner(index: usize) -> ActorOwner {
        ActorOwner { profile: BREAKWALL_ID, slot: index as u8, generation: 1 }
    }

    /// `BgBreakwall_Init`: the switch flag (params bits 0..5) that `BgBreakwall_Wait` sets when the wall is blown up; a wall whose flag is set is
    /// killed at once.
    fn flag(params: u16) -> u8 {
        (params & 0x3f) as u8
    }
}

/// `ACTOR_OBJ_OSHIHIKI` (the push and pull block) and `ACTOR_OBJ_MAKEOSHIHIKI` (the spawner that places a block by a switch flag).
pub const BLOCK_ID: u16 = 0xff;
pub const MAKE_BLOCK_ID: u16 = 0x17d;
/// Blocks a room can have (the Deku Tree's rooms have one each).
pub const MAX_BLOCKS: usize = 2;
/// Half the edge of the block by `PUSHBLOCK_*` type (small, medium, large, huge; the START_OFF types share the sizes): `sScales` times 300.
static BLOCK_HALF: [i32; 4] = [30, 50, 60, 100];
/// Half an edge of the bottom face the floor is sampled at, as 29.99 in 30 (the original's `sColCheckPoints`).
const FLOOR_EDGE_NUM: i32 = 2999;
/// Q12 actor scale by block type (`sScales`: 0.1, 1/6, 0.2, 1/3).
static BLOCK_SCALE: [i32; 4] = [410, 683, 819, 1365];
/// A push moves the block 20 units: the speed (in halves of a unit) grows 1 a tick to 4 and the distance is 40 halves.
const PUSH_HALVES: i32 = 40;
const PUSH_SPEED_MAX: i32 = 4;
/// Ticks a block rests after a push before it takes the next (`timer = 10`).
const PUSH_COOLDOWN: u8 = 10;
/// `Obj_Makeoshihiki`'s two block configurations (`sBlocks`): the three positions the block is spawned at by flag state, what each
/// position does (bit 0: the appear sound, bit 1: the block cannot be moved there), the block type.
static MAKER_POS: [[[i32; 3]; 3]; 2] = [
    [[660, 460, 660], [660, 457, 540], [780, 454, 540]],
    [[-605, -820, -290], [-365, -905, -290], [-365, -905, -290]],
];
static MAKER_FIXED: [[bool; 3]; 2] = [[false, false, true], [false, true, false]];
static MAKER_TYPE: [u8; 2] = [2, 0];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlockPhase {
    /// On its floor (`ObjOshihiki_OnScene`).
    Rest,
    Push,
    Fall,
}

/// One `Obj_Oshihiki`.
#[derive(Clone, Copy)]
pub struct Block {
    /// The block's base (the middle of its bottom face), world units.
    pub pos: [i32; 3],
    /// Where the current push started (x, z).
    pub home: [i32; 2],
    pub phase: BlockPhase,
    /// Which edge of the block's frame the push goes along (0..3, a quarter turn each from +z), and its sign.
    pub axis: u8,
    pub sign: i8,
    /// The distance pushed and the push speed, in halves of a unit.
    pub dist: i16,
    pub speed: i16,
    pub vel_y: i16,
    pub timer: u8,
    /// `PUSHBLOCK_*` type (bits 0..3 of the params; 0..3 sizes).
    pub kind: u8,
    /// `Obj_Makeoshihiki`'s configuration and flags (`has_maker`), else the block is a plain placement.
    pub has_maker: bool,
    pub maker_cfg: u8,
    pub maker_flags: [u8; 2],
    /// The block cannot be moved (the maker's second position, or a block too heavy for a child).
    pub fixed: bool,
    pub live: bool,
    pub pooled: bool,
    pub slot: u8,
    pub idx: u8,
    /// The box was last written for / moved to this base.
    pub synced: [i32; 3],
    pub boxed: bool,
    /// At rest exactly on its floor: the static scene gives the same floor until the block moves.
    pub settled: bool,
}

impl Block {
    const ZERO: Self = Self {
        pos: [0; 3], home: [0; 2], phase: BlockPhase::Rest, axis: 0, sign: 0, dist: 0, speed: 0, vel_y: 0, timer: 0, kind: 0, has_maker: false,
        maker_cfg: 0, maker_flags: [0; 2], fixed: false, live: false, pooled: false, slot: 0, idx: 0, synced: [0; 3], boxed: false, settled: false,
    };

    /// `ObjOshihiki_Init` for a placed block, or `ObjMakeoshihiki_Init` (which spawns the block at the position its flags pick).
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
    #[optimize(size)]
    fn fill(block: &mut Self, id: u16, pos: [i32; 3], rot_z: i16, params: u16, flags: &ActiveSceneFlags) {
        block.live = true;
        block.pos = pos;
        block.home = [pos[0], pos[2]];
        if id == BLOCK_ID {
            block.kind = (params & 0xf) as u8;
            // Only the small and medium blocks move without the Goron's Bracelet.
            block.fixed = block.kind & 3 >= 2;
        } else {
            let cfg = (rot_z & 1) as usize;
            let (flag_a, skip_a) = ((params & 0x3f) as u8, params >> 6 & 1 == 1);
            let (flag_b, skip_b) = ((params >> 8 & 0x3f) as u8, params >> 14 & 1 == 1);
            let at = if !skip_a && flags.switch(flag_a).unwrap_or(false) {
                1
            } else if !skip_b && flags.switch(flag_b).unwrap_or(false) {
                2
            } else {
                0
            };
            block.pos = MAKER_POS[cfg][at];
            block.home = [block.pos[0], block.pos[2]];
            block.kind = MAKER_TYPE[cfg];
            block.fixed = MAKER_FIXED[cfg][at];
            block.has_maker = true;
            block.maker_cfg = cfg as u8;
            block.maker_flags = [if skip_a { 0xff } else { flag_a }, if skip_b { 0xff } else { flag_b }];
        }
    }

    fn owner(&self) -> ActorOwner {
        ActorOwner { profile: BLOCK_ID, slot: self.idx, generation: 1 }
    }
    fn half(&self) -> i32 {
        BLOCK_HALF[usize::from(self.kind & 3)]
    }

    /// The five floor samples of `ObjOshihiki_SetFloors` (the four bottom corners pulled in a hair, and the middle), at `y`.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
    #[optimize(size)]
    fn floor_under(&self, col: &Col<'_>, pos: [i32; 3]) -> Option<i32> {
        let edge = self.half() * FLOOR_EDGE_NUM / 3000;
        let mut best: Option<i32> = None;
        for (dx, dz) in [(edge, -edge), (-edge, -edge), (-edge, edge), (edge, edge), (0, 0)] {
            if let Some(floor) = col.block_floor(pos[0] + dx, pos[1] + 1, pos[2] + dz) {
                best = Some(best.map_or(floor, |b| b.max(floor)));
                // A probe finds nothing above its start, so no other sample can be higher.
                if floor == pos[1] { break; }
            }
        }
        best
    }

    /// `ObjOshihiki_CheckWall`: a wall within the block's reach (half its edge and 19.5 more) from the four points of the middle plane.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
    #[optimize(size)]
    fn wall_ahead(&self, col: &Col<'_>) -> bool {
        let reach = self.half() + 19;
        let (fx, fz) = quarter_vector(self.axis);
        let (sx, sz) = (fx * i32::from(self.sign), fz * i32::from(self.sign));
        let half = self.half();
        for (lateral, up) in [(1 - half, 1), (half - 1, 1), (1 - half, 2 * half - 1), (half - 1, 2 * half - 1)] {
            let from = [self.pos[0] + sz * lateral, self.pos[1] + up, self.pos[2] - sx * lateral];
            let to = [from[0] + sx * reach, from[1], from[2] + sz * reach];
            if col.entity_wall_line_test(from, to).is_some() {
                return true;
            }
        }
        false
    }
}

/// The unit vector (x, z) of a quarter turn from +z.
fn quarter_vector(axis: u8) -> (i32, i32) {
    match axis & 3 {
        0 => (0, 1),
        1 => (1, 0),
        2 => (0, -1),
        _ => (-1, 0),
    }
}

#[derive(Clone, Copy)]
pub struct Set {
    /// The room's switches, the first `count` of them. All-zero when empty: the set lives in the zero-filled pad (no `Option`, whose
    /// niche is not zero).
    pub switches: [Switch; MAX_SWITCHES],
    pub count: u8,
    pub webs: [WallWeb; MAX_WALL_WEBS],
    pub web_count: u8,
    pub blocks: [Block; MAX_BLOCKS],
    pub block_count: u8,
    pub walls: [Breakwall; MAX_BREAKWALLS],
    pub wall_count: u8,
}

impl Set {
    pub const EMPTY: Self = Self {
        switches: [Switch::ZERO; MAX_SWITCHES],
        count: 0,
        webs: [WallWeb::ZERO; MAX_WALL_WEBS],
        web_count: 0,
        blocks: [Block::ZERO; MAX_BLOCKS],
        block_count: 0,
        walls: [Breakwall::ZERO; MAX_BREAKWALLS],
        wall_count: 0,
    };

    /// Back to [`Self::EMPTY`] in place (all zero bytes, as the set lives in the zero-filled pad): no temporary `Set` on the stack of the scene change.
    #[inline(always)]
    pub fn clear(&mut self) {
        // SAFETY: `EMPTY` is all zero bytes (no `Option`, no niche), so a zeroed `Set` is a valid one.
        unsafe { core::ptr::write_bytes(self as *mut Self, 0, 1) }
    }

    /// Whether the room has any puzzle actor of this owner (the hooks skip the lease when it has none).
    pub fn any(&self) -> bool {
        self.count != 0 || self.web_count != 0 || self.block_count != 0 || self.wall_count != 0
    }

    /// Bombable walls standing with their box in the pool (for the journeys).
    pub fn walls_standing(&self) -> u8 {
        self.walls[..usize::from(self.wall_count)].iter().filter(|w| w.boxed).count() as u8
    }

    /// The first block's base, its phase (0 rest, 1 push, 2 fall) and the blocks of the room, for the journeys.
    pub fn block_state(&self) -> [i32; 5] {
        let b = &self.blocks[0];
        [b.pos[0], b.pos[1], b.pos[2], b.phase as i32, i32::from(self.block_count)]
    }

    /// Wall webs not burnt away yet (for the journeys).
    pub fn webs_live(&self) -> u8 {
        self.webs[..usize::from(self.web_count)].iter().filter(|w| w.live).count() as u8
    }

    /// Bit per switch that is down now, for the journeys.
    pub fn down_mask(&self) -> u8 {
        let mut mask = 0;
        for (index, s) in self.switches[..usize::from(self.count)].iter().enumerate() {
            if s.phase != Phase::Up {
                mask |= 1 << index;
            }
        }
        mask
    }
}

/// The eye's slot-set texture by `eyeTexIndex` (`eyeTextures[OBJSWITCH_SUBTYPE_TOGGLE]`: open, half, shut, shut). The once (gold) eye's four
/// textures are not cooked: no room of the child section has one.
static EYE_TEXTURE: [u8; 4] = [0, 1, 2, 2];

/// What the draw needs besides the set.
pub struct DrawArgs<'a, 'b> {
    pub switch: &'a Prm<'b>,
    pub switch_slots: &'a [TexSlot],
    /// The wall web model, when loaded.
    pub web: Option<(&'a Prm<'b>, &'a [TexSlot])>,
    /// The push block model, when loaded.
    pub block: Option<(&'a Prm<'b>, &'a [TexSlot])>,
    /// The bombable wall model (the room bundle's, `chest_site::RoomModel::BombableWall`), when the room kit holds it.
    pub wall: Option<(&'a Prm<'b>, &'a [TexSlot])>,
    /// The eye switch model and its slot set (texture 0 open, 1 half-shut, 2 shut), when loaded.
    pub eye: Option<(&'a Prm<'b>, &'a [TexSlot])>,
    pub camera: &'a Mat3I16,
    pub camera_t: [i32; 3],
}

pub enum Op<'a, 'b, 'c> {
    /// Build the room's actors from its placements.
    Init { set: &'a mut Set, placements: &'a Oact<'b>, flags: &'a ActiveSceneFlags, owners: &'a mut Owners<'c> },
    /// One update of every actor of the room.
    Tick { set: &'a mut Set, flags: &'a mut ActiveSceneFlags, link: Link, hits: &'a mut ItemHits, owners: &'a mut Owners<'c>, col: Option<&'a Col<'a>>, shove: &'a mut [i32; 2], room: &'a mut crate::room_actors::Set },
    /// Draw every actor of the room.
    Draw { set: &'a Set, args: &'a DrawArgs<'a, 'b> },
}

#[inline(always)]
pub fn run(op: Op<'_, '_, '_>) {
    match op {
        Op::Init { set, placements, flags, owners } => init(set, placements, flags, owners),
        Op::Tick { set, flags, link, hits, owners, col, shove, room } => {
            tick(set, flags, link, hits);
            web_walls(set, link, shove);
            tick_blocks(set, flags, link, col, shove);
            sync_dyna(set, owners);
            // The Room owner's falling actors (room 2's ladder and lift): their code is this image's, their boxes the pool's.
            if room.ladder.live || room.lift.live {
                crate::room_actors::tick_falling(room, flags, link, col, hits);
            }
            dyna_pool::serve_requests(owners, room.lift.collision_pose());
        }
        Op::Draw { set, args } => draw(set, args),
    }
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn init(set: &mut Set, placements: &Oact<'_>, flags: &ActiveSceneFlags, owners: &mut Owners<'_>) {
    // The previous room's boxes go first (a room change builds the next set here).
    dyna_pool::release_all(owners);
    *set = Set::EMPTY;
    for entry in placements.entries() {
        if entry.id == SWITCH_ID && entry.params & 5 == 0 && usize::from(set.count) < MAX_SWITCHES {
            set.switches[usize::from(set.count)] = Switch::new(entry.pos(), entry.rot_y, entry.params, flags);
            set.count += 1;
        }
        if (entry.id == BLOCK_ID || entry.id == MAKE_BLOCK_ID) && usize::from(set.block_count) < MAX_BLOCKS {
            Block::fill(&mut set.blocks[usize::from(set.block_count)], entry.id, entry.pos(), entry.rot_z, entry.params, flags);
            set.block_count += 1;
        }
        // Wall webs (kind 1 of Bg_Ydan_Sp): none that burnt before (its destroyed flag is set).
        if entry.id == WEB_ID && entry.params >> 12 == 1 && usize::from(set.web_count) < MAX_WALL_WEBS {
            let web = WallWeb { ignition: [0; 3], pos: [entry.pos_x, entry.pos_y, entry.pos_z], yaw: entry.rot_y, tilt: [entry.rot_x, entry.rot_z], params: entry.params, timer: 0, live: true, side: 0 };
            if !flags.switch(web.destroyed_flag()).unwrap_or(false) {
                set.webs[usize::from(set.web_count)] = web;
                set.web_count += 1;
            }
        }
        // `BgBreakwall_Init`: the object_bwall walls (the King Dodongo types are not in the child section); none whose switch flag is set.
        if entry.id == BREAKWALL_ID && (entry.params >> 13) & 3 < 2 && usize::from(set.wall_count) < MAX_BREAKWALLS
            && !flags.switch(Breakwall::flag(entry.params)).unwrap_or(false) {
            set.walls[usize::from(set.wall_count)] = Breakwall { pos: entry.pos(), yaw: entry.rot_y, ..Breakwall::ZERO };
            set.wall_count += 1;
        }
    }
    for index in 0..usize::from(set.count) {
        let sw = &mut set.switches[index];
        if sw.is_eye() {
            continue;
        }
        if let Some(slot) = dyna_pool::claim(owners, sw.owner(index), false) {
            sw.pooled = true;
            sw.slot = slot.0;
            sw.idx = index as u8;
            sw.synced = 0;
        }
    }
    for index in 0..usize::from(set.block_count) {
        let b = &mut set.blocks[index];
        b.idx = index as u8;
        if let Some(slot) = dyna_pool::claim(owners, b.owner(), false) {
            b.pooled = true;
            b.slot = slot.0;
        }
    }
    // `BgBreakwall_WaitForObject`: `DynaPoly_SetBgActor` with the wall's collision once its object is there (the room kit is).
    for index in 0..usize::from(set.wall_count) {
        if let Some(slot) = dyna_pool::claim(owners, Breakwall::owner(index), false) {
            set.walls[index].pooled = true;
            set.walls[index].slot = slot.0;
        }
    }
    sync_dyna(set, owners);
}

/// `NA_SE_EV_FOOT_SWITCH` (a plate or an eye at the end of its travel), `NA_SE_EV_ROCK_SLIDE` (asked for on every tick of a push,
/// `sfx.rs` holds it), `NA_SE_EV_BLOCK_BOUND` (a push against a wall, a landing).
const SFX_FOOT_SWITCH: u16 = 0x2815;
const SFX_ROCK_SLIDE: u16 = 0x280A;
const SFX_BLOCK_BOUND: u16 = 0x2835;

/// A switch flag set or cleared by a puzzle actor with no camera shot of its own.
#[optimize(size)]
fn set_flag(flags: &mut ActiveSceneFlags, flag: u8, on: bool) {
    let _ = flags.set_switch(flag, on);
}

/// `ObjSwitch_SetOn` / `ObjSwitch_SetOff`: the flag, and the attention shot on the switch when it turns on or a toggle turns off
/// (`OnePointCutscene_AttentionSetSfx`).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn switch_flag(sw: &mut Switch, flags: &mut ActiveSceneFlags, on: bool) {
    sw.phase_timer = 0;
    let flag = sw.flag();
    if flags.switch(flag).unwrap_or(false) != on {
        set_flag(flags, flag, on);
        if on || sw.subtype() == 1 {
            sw.phase_timer = 100;
            crate::onepoint::switch_attention(sw.pos, sw.yaw, sw.subtype());
        }
    }
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn tick(set: &mut Set, flags: &mut ActiveSceneFlags, link: Link, hits: &mut ItemHits) {
    tick_webs(set, flags, hits);
    let count = usize::from(set.count);
    for (index, sw) in set.switches[..count].iter_mut().enumerate() {
        // ObjSwitch_Update decrements before dispatch. The camera can skip
        // a duplicate category, so a missing shot must never stall the switch.
        if sw.phase_timer > 0 {
            sw.phase_timer -= 1;
        }
        let waiting = sw.phase_timer > 0 && crate::onepoint::last_category() != crate::onepoint::CAT_SWITCH;
        if sw.is_eye() {
            tick_eye(sw, index, flags, hits, waiting);
            continue;
        }
        let on_top = sw.is_stood_on(&link);
        let (subtype, flag) = (sw.subtype(), sw.flag());
        match sw.phase {
            // `ObjSwitch_FloorUp`: once and hold press when Link is on the plate, toggle on the edge of his stepping on.
            Phase::Up => {
                let pressed = if subtype == 1 { on_top && !sw.was_on_top } else { on_top };
                if pressed && subtype <= 2 {
                    sw.phase = Phase::Press;
                    switch_flag(sw, flags, true);
                }
            }
            // `ObjSwitch_FloorPress`: the plate sinks 99/2000 a tick until 33/2000.
            Phase::Press | Phase::Release if waiting => {}
            Phase::Press => {
                sw.scale_y -= SCALE_STEP;
                if sw.scale_y <= SCALE_DOWN {
                    sw.scale_y = SCALE_DOWN;
                    sw.phase = Phase::Down;
                    sw.phase_timer = 6;
                    crate::sfx::play_id(SFX_FOOT_SWITCH);
                }
            }
            // `ObjSwitch_FloorDown`.
            Phase::Down => match subtype {
                0 => {
                    if !flags.switch(flag).unwrap_or(false) {
                        sw.phase = Phase::Release;
                        sw.phase_timer = 0;
                    }
                }
                1 => {
                    if on_top && !sw.was_on_top {
                        sw.phase = Phase::Release;
                        switch_flag(sw, flags, false);
                    }
                }
                _ => {
                    if !on_top && !link.scripted && !crate::onepoint::halting() {
                        if sw.phase_timer <= 0 {
                            sw.phase = Phase::Release;
                            switch_flag(sw, flags, false);
                        }
                    } else {
                        sw.phase_timer = 6;
                    }
                }
            },
            // `ObjSwitch_FloorRelease`: back up 99/2000 a tick to 33/200.
            Phase::Release => {
                sw.scale_y += SCALE_STEP;
                if sw.scale_y >= SCALE_UP {
                    sw.scale_y = SCALE_UP;
                    sw.phase = Phase::Up;
                    crate::sfx::play_id(SFX_FOOT_SWITCH);
                }
            }
        }
        sw.was_on_top = on_top;
    }
}

/// `ObjOshihiki_Update` of every block: rest on the floor, take a push or pull Link asks for along one of the block's four axes (20 units, a
/// wall in the way refuses it), fall when the floor is gone, and (a block `Obj_Makeoshihiki` spawned) set the switch flags of the position it
/// stands at. `shove` is how far the block carried Link (a pulled block), in Q8 world units. Only the scene's own floors and walls count:
/// a block does not stand on another Dyna actor yet.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn tick_blocks(set: &mut Set, flags: &mut ActiveSceneFlags, link: Link, col: Option<&Col<'_>>, shove: &mut [i32; 2]) {
    let Some(col) = col else { return };
    for (index, b) in set.blocks[..usize::from(set.block_count)].iter_mut().enumerate() {
        if !b.live {
            continue;
        }
        b.timer = b.timer.saturating_sub(1);
        let asked = link.push.block == index as u8 + 1;
        match b.phase {
            BlockPhase::Rest => rest_block(b, col, asked.then_some(link.push)),
            BlockPhase::Push => push_block(b, col, shove),
            BlockPhase::Fall => fall_block(b, col),
        }
        maker_flags(b, flags);
    }
}

/// On its floor (`ObjOshihiki_OnScene`): stand on it or fall, and take a push or pull Link asks for if no wall is in the way. The block steps below are separate
/// functions so that only one small frame is live at a time: the Puzzles tick runs on the deepest stack path of the game.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn rest_block(b: &mut Block, col: &Col<'_>, ask: Option<Push>) {
    if !b.settled {
        match b.floor_under(col, b.pos) {
            Some(floor) if floor >= b.pos[1] => {
                b.settled = floor == b.pos[1];
                b.pos[1] = floor;
            }
            _ => {
                b.phase = BlockPhase::Fall;
                b.vel_y = 0;
                return;
            }
        }
    }
    if let (Some(ask), 0, false) = (ask, b.timer, b.fixed) {
        b.axis = ((i32::from(ask.yaw) + 0x2000) >> 14) as u8 & 3;
        b.sign = ask.sign;
        if !b.wall_ahead(col) {
            b.phase = BlockPhase::Push;
            b.settled = false;
            b.home = [b.pos[0], b.pos[2]];
            b.dist = 0;
            b.speed = 0;
        }
    }
}

/// `ObjOshihiki_Push`: the speed grows to 2 a tick and the block moves 20 units along its axis; it falls when its floor is gone.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn push_block(b: &mut Block, col: &Col<'_>, shove: &mut [i32; 2]) {
    crate::sfx::play_id(SFX_ROCK_SLIDE);
    b.speed = (b.speed + 1).min(PUSH_SPEED_MAX as i16);
    b.dist = (b.dist + b.speed).min(PUSH_HALVES as i16);
    let (fx, fz) = quarter_vector(b.axis);
    let moved = i32::from(b.sign) * i32::from(b.dist) / 2;
    let before = [b.pos[0], b.pos[2]];
    b.pos[0] = b.home[0] + fx * moved;
    b.pos[2] = b.home[1] + fz * moved;
    if b.sign < 0 {
        shove[0] += (b.pos[0] - before[0]) << 8;
        shove[1] += (b.pos[2] - before[1]) << 8;
    }
    let supported = matches!(b.floor_under(col, b.pos), Some(floor) if floor >= b.pos[1]);
    if !supported {
        b.home = [b.pos[0], b.pos[2]];
        b.phase = BlockPhase::Fall;
        b.vel_y = 0;
    } else if i32::from(b.dist) >= PUSH_HALVES {
        b.home = [b.pos[0], b.pos[2]];
        b.phase = BlockPhase::Rest;
        b.timer = PUSH_COOLDOWN;
        if b.wall_ahead(col) {
            crate::sfx::play_id(SFX_BLOCK_BOUND);
        }
    }
}

/// `ObjOshihiki_Fall`: gravity 1 a tick (at most 20), landing on the highest floor under it.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn fall_block(b: &mut Block, col: &Col<'_>) {
    let before = b.pos[1];
    b.vel_y = (b.vel_y - 1).max(-20);
    b.pos[1] += i32::from(b.vel_y);
    match b.floor_under(col, [b.pos[0], before, b.pos[2]]) {
        Some(floor) if floor >= b.pos[1] => {
            b.pos[1] = floor;
            b.phase = BlockPhase::Rest;
            b.vel_y = 0;
            crate::sfx::play_id(SFX_BLOCK_BOUND);
        }
        None if b.pos[1] < -30000 => b.live = false,
        _ => {}
    }
}

/// `ObjMakeoshihiki_Draw`: standing at one of the three spawn positions sets or clears the spawner's flags (so the block spawns there next time).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn maker_flags(b: &mut Block, flags: &mut ActiveSceneFlags) {
    if !b.has_maker {
        return;
    }
    let cfg = usize::from(b.maker_cfg);
    if let Some(at) = (0..3).find(|&i| MAKER_POS[cfg][i] == b.pos) {
        // A solved position locks the live block as soon as it arrives.
        b.fixed |= MAKER_FIXED[cfg][at];
        // Position 0: both clear; 1: the first set, the second clear; 2: the first clear, the second set.
        for (n, flag) in b.maker_flags.into_iter().enumerate() {
            if flag != 0xff {
                set_flag(flags, flag, at == n + 1);
            }
        }
    }
}

/// Keep every pooled plate's and block's Dyna box in step with its actor: the plate's box is its height (110 model units times the scale, rounded) on its base.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn sync_dyna(set: &mut Set, owners: &mut Owners<'_>) {
    let count = usize::from(set.count);
    for sw in set.switches[..count].iter_mut().filter(|s| s.pooled) {
        if sw.synced == sw.scale_y {
            continue;
        }
        let height = (110 * i32::from(sw.scale_y) + 2048) >> 12;
        let half_y = (height / 2).max(1);
        let slot = dyna_pool::Slot(sw.slot);
        let spec = BoxSpec { half: [PLATE_BASE, half_y as i16, PLATE_BASE], inset: PLATE_INSET, flat: crate::collision::SurfaceType::NONE, side: crate::collision::SurfaceType::NONE, yaw: 0 };
        if dyna_pool::set_box(slot, spec) {
            let _ = dyna_pool::move_to(owners, slot, [sw.pos[0], sw.pos[1] + half_y, sw.pos[2]]);
            sw.synced = sw.scale_y;
        }
    }
    for b in set.blocks[..usize::from(set.block_count)].iter_mut().filter(|b| b.pooled) {
        let slot = dyna_pool::Slot(b.slot);
        if b.live && !b.boxed {
            let half = b.half() as i16;
            let spec = BoxSpec { half: [half, half, half], inset: 0, flat: crate::collision::SurfaceType::NONE, side: dyna_pool::WALL_PUSH, yaw: 0 };
            b.boxed = dyna_pool::set_box(slot, spec);
            b.synced = [i32::MIN; 3];
        }
        if b.live && b.boxed && b.synced != b.pos {
            let half = b.half();
            if dyna_pool::move_to(owners, slot, [b.pos[0], b.pos[1] + half, b.pos[2]]) {
                b.synced = b.pos;
            }
        }
        if !b.live {
            let _ = dyna_pool::release(owners, slot);
            b.pooled = false;
        }
    }
    // The bombable wall's box is written and placed once: it stands until the room goes (nothing in the child section blows it up).
    for w in set.walls[..usize::from(set.wall_count)].iter_mut().filter(|w| w.pooled && !w.boxed) {
        let slot = dyna_pool::Slot(w.slot);
        let spec = BoxSpec { half: BREAKWALL_HALF, inset: 0, flat: BREAKWALL_SURFACE, side: BREAKWALL_SURFACE, yaw: w.yaw };
        let (sin, cos) = (crate::fixed::sin(w.yaw), crate::fixed::cos(w.yaw));
        let centre = [w.pos[0] - BREAKWALL_BACK * sin / crate::fixed::ONE, w.pos[1] + BREAKWALL_LIFT, w.pos[2] - BREAKWALL_BACK * cos / crate::fixed::ONE];
        w.boxed = dyna_pool::set_box(slot, spec) && dyna_pool::move_to(owners, slot, centre);
    }
}

/// The wall web is a Dyna wall until it is gone (`BgYdanSp_Init` registers `gDTWebWallCol`; it is removed with the actor when the burn ends): Link is
/// kept `wallCheckRadius` off its plane on the side he stands, across its width and height. The scene's wall test would need the plane in the
/// transform kernel (the webs stand at any yaw, which the box pool does not take), so the web pushes him out along its normal in `shove` (Q8).
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn web_walls(set: &mut Set, link: Link, shove: &mut [i32; 2]) {
    for web in set.webs[..usize::from(set.web_count)].iter_mut().filter(|w| w.live && !link.scripted) {
        let (sin, cos) = (crate::fixed::sin(web.yaw), crate::fixed::cos(web.yaw));
        let [x, y, z] = web.position();
        let (dx, dy, dz) = (link.pos[0] - x, link.pos[1] - y, link.pos[2] - z);
        let local_x = (dx * cos - dz * sin) / crate::fixed::ONE;
        let local_z = (dx * sin + dz * cos) / crate::fixed::ONE;
        if local_x.abs() >= WEB_HALF_WIDTH + LINK_WALL_RADIUS || !(-44..WEB_HEIGHT).contains(&dy) || local_z.abs() >= LINK_WALL_RADIUS {
            web.side = if local_z < 0 { -1 } else { 1 };
            continue;
        }
        if web.side == 0 {
            web.side = if local_z < 0 { -1 } else { 1 };
        }
        let out = i32::from(web.side) * LINK_WALL_RADIUS - local_z;
        shove[0] += (out * sin) >> 4;
        shove[1] += (out * cos) >> 4;
    }
}

/// `BgYdanSp_WallWebIdle` and `BgYdanSp_BurnWallWeb` of every wall web.
fn tick_webs(set: &mut Set, flags: &mut ActiveSceneFlags, hits: &ItemHits) {
    let tip = hits.burning_stick_tip().map(|t| t.map(|w| w.trunc()));
    for web in set.webs[..usize::from(set.web_count)].iter_mut() {
        if !web.live {
            continue;
        }
        if web.timer != 0 {
            web.timer -= 1;
            if web.timer == 0 {
                web.live = false;
            } else if web.timer % 3 == 0 {
                crate::death_fx::burn_wall_web(web.position(), web.ignition, web.yaw);
            }
        } else {
            let source = if flags.switch(web.burn_flag()).unwrap_or(false) {
                let [x, y, z] = web.position();
                [x, y + 80, z]
            } else if let Some(t) = tip.filter(|&t| web.touched_by(t)) {
                crate::onepoint::request(crate::onepoint::Request { alternate_chime: false, cs: 3020, timer: 40, cat: 1, pos: web.position(), rot: [0, web.yaw, 0], face: None });
                t
            } else {
                continue;
            };
            web.ignition = source.map(|v| v as i16);
            web.timer = WEB_BURN_TICKS;
            crate::sfx::play_id(0x4802); // BgYdanSp_BurnWeb
            set_flag(flags, web.destroyed_flag(), true);
        }
    }
}

/// `ObjSwitch_EyeOpen` / `EyeClosing` / `EyeClosed` / `EyeOpening`: open is [Phase::Up], closing [Phase::Press], closed [Phase::Down], opening [Phase::Release].
fn tick_eye(sw: &mut Switch, index: usize, flags: &mut ActiveSceneFlags, hits: &mut ItemHits, waiting: bool) {
    let owner = sw.owner(index);
    // `ObjSwitch_EyeIsHit`: the seed's yaw against the eye's facing, `ABS(yawDiff) > 0x5000` (a seed from behind or the side does nothing).
    let struck = hits.take(owner).is_some_and(|hit| {
        crate::fixed::yaw_of(i32::from(hit.dir[0]), i32::from(hit.dir[1])).wrapping_sub(sw.yaw).unsigned_abs() > 0x5000
    });
    let (subtype, flag) = (sw.subtype(), sw.flag());
    match sw.phase {
        Phase::Up => {
            if struck {
                sw.phase = Phase::Press;
                switch_flag(sw, flags, true);
            }
        }
        // Keep consuming and registering eye hits while its animation waits.
        Phase::Press | Phase::Release if waiting => {}
        Phase::Press => {
            sw.tex += 1;
            if sw.tex >= 3 {
                sw.tex = 3;
                sw.phase = Phase::Down;
                sw.phase_timer = 0;
                crate::sfx::play_id(SFX_FOOT_SWITCH);
            }
        }
        Phase::Down => {
            if subtype == 0 {
                if !flags.switch(flag).unwrap_or(false) {
                    sw.phase = Phase::Release;
                }
            } else if struck {
                sw.phase = Phase::Release;
                switch_flag(sw, flags, false);
            }
        }
        Phase::Release => {
            sw.tex = sw.tex.saturating_sub(1);
            if sw.tex == 0 {
                sw.phase = Phase::Up;
                crate::sfx::play_id(SFX_FOOT_SWITCH);
            }
        }
    }
    // `CollisionCheck_SetAC`: the eye's hurtable shape (its triangles span 23 units around the actor).
    let _ = hits.register(AcShape {
        owner,
        element: 0,
        centre: [sw.pos[0] as i16, (sw.pos[1] - 23) as i16, sw.pos[2] as i16],
        radius: 23,
        height: 46,
        accepts: DMG_SLINGSHOT,
    });
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_puzzles.text")]
#[optimize(size)]
fn draw(set: &Set, args: &DrawArgs<'_, '_>) {
    let DrawArgs { switch, switch_slots, web, block, wall, eye, camera, camera_t } = *args;
    // `BgBreakwall_Draw`: object_bwall_DL_000040 at the actor's scale of 0.1, opaque.
    if let Some((model, slots)) = wall {
        for w in set.walls[..usize::from(set.wall_count)].iter() {
            crate::room::render_actor_axes(model, slots, camera, camera_t, w.pos, w.yaw, [SCALE_XZ; 3], 0);
        }
    }
    if let Some((model, slots)) = web {
        for w in set.webs[..usize::from(set.web_count)].iter().filter(|w| w.live) {
            if w.tilt == [0; 2] {
                crate::room::render_actor_axes(model, slots, camera, camera_t, w.position(), w.yaw, [SCALE_XZ; 3], 0);
            } else {
                // `Matrix_RotateZYX` of shape.rot, the 0.1 scale folded in.
                let mut m = crate::skeleton::rot_y16(w.yaw).mul(&crate::skeleton::rot_x16(w.tilt[0])).mul(&crate::skeleton::rot_z16(w.tilt[1]));
                for row in m.m.iter_mut() { for v in row.iter_mut() { *v = ((i32::from(*v) * SCALE_XZ) >> 12) as i16; } }
                crate::room::render_actor_rotated(model, slots, camera, camera_t, w.position(), &m);
            }
        }
    }
    if let Some((model, slots)) = block {
        for b in set.blocks[..usize::from(set.block_count)].iter().filter(|b| b.live) {
            let scale = BLOCK_SCALE[usize::from(b.kind & 3)];
            crate::room::render_actor_axes(model, slots, camera, camera_t, b.pos, 0, [scale; 3], 0);
        }
    }
    for sw in set.switches[..usize::from(set.count)].iter() {
        if !sw.is_eye() {
            crate::room::render_actor_axes(switch, switch_slots, camera, camera_t, sw.pos, sw.yaw,
                [SCALE_XZ, i32::from(sw.scale_y), SCALE_XZ], 0);
        } else if let Some((model, slots)) = eye {
            // `ObjSwitch_DrawEye`: segment 8 is the eye texture of `eyeTexIndex` (the toggle eye's open, half, shut, shut).
            if let Some(tex) = slots.get(usize::from(EYE_TEXTURE[usize::from(sw.tex & 3)])) {
                crate::room::render_actor_axes(model, core::slice::from_ref(tex), camera, camera_t, sw.pos, sw.yaw, [SCALE_XZ; 3], 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate(subtype: u16, down: bool) -> Switch {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        if down {
            flags.set_switch(2, true).unwrap();
        }
        Switch::new([0, -845, 0], 0, 0x0200 | (subtype << 4), &flags)
    }

    #[test]
    #[ignore = "requires OOT_COL=data/scenes/ydan_scene.col"]
    fn deku_shortcut_loses_support_only_on_the_last_push_and_stays_open() {
        let raw = std::fs::read(std::env::var("OOT_COL").unwrap()).unwrap();
        let words: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        // SAFETY: read-only view of the aligned collision words for the duration of the test.
        let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) };
        let col = Col::new(bytes).unwrap();
        // The player still gets one unit of edge tolerance on polys 1066 and 1067.
        assert_eq!(col.entity_floor(-394, -819, -319).unwrap().0, -820);
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut b = Block::ZERO;
        // ydan_room_3.oact, Obj_Makeoshihiki configuration 1, switch 0x10.
        Block::fill(&mut b, MAKE_BLOCK_ID, [-365, -905, -290], 1, 0xff10, &flags);
        assert_eq!(b.pos, [-605, -820, -290]);
        assert_eq!(b.floor_under(&col, [-366, -820, -290]), Some(-820));
        assert_eq!(b.floor_under(&col, [-365, -820, -290]), Some(-905));
        let mut set = Set::EMPTY;
        set.blocks[0] = b;
        set.block_count = 1;
        let mut link = Link { pos: [-665, -820, -290], grounded: true, floor_actor: None,
            push: Push { block: 1, yaw: 0x4000, sign: 1 }, scripted: false };
        for _ in 0..400 {
            tick_blocks(&mut set, &mut flags, link, Some(&col), &mut [0; 2]);
            if set.blocks[0].phase == BlockPhase::Fall { break; }
        }
        assert_eq!(set.block_state(), [-365, -820, -290, 2, 1]);
        link.push = Push::NONE;
        for _ in 0..25 { tick_blocks(&mut set, &mut flags, link, Some(&col), &mut [0; 2]); }
        assert_eq!(set.block_state(), [-365, -905, -290, 0, 1]);
        assert_eq!(flags.switch(0x10), Ok(true));
        // A second interaction in the same visit cannot undo the bridge.
        assert!(set.blocks[0].fixed, "shortcut only locked after reloading the room");
        link.push = Push { block: 1, yaw: 0x4000, sign: -1 };
        for _ in 0..25 {
            tick_blocks(&mut set, &mut flags, link, Some(&col), &mut [0; 2]);
        }
        assert_eq!(set.block_state(), [-365, -905, -290, 0, 1]);
        let mut reloaded = Block::ZERO;
        Block::fill(&mut reloaded, MAKE_BLOCK_ID, [-365, -905, -290], 1, 0xff10, &flags);
        assert_eq!(reloaded.pos, set.blocks[0].pos);
        assert!(reloaded.fixed);
    }

    #[test]
    fn the_plate_sits_one_unit_up_and_starts_where_its_flag_says() {
        assert_eq!(plate(0, false).pos[1], -844);
        assert!(plate(0, false).phase == Phase::Up && plate(0, false).scale_y == SCALE_UP);
        assert!(plate(0, true).phase == Phase::Down && plate(0, true).scale_y == SCALE_DOWN);
    }

    fn start_attention(shot: crate::onepoint::Request) {
        let f = crate::onepoint::Frame { player: [0; 3], yaw: 0 };
        crate::onepoint::OnePoint::start(
            &shot, &f, [0, 80 << 8, -150 << 8], [0, 40 << 8, 0],
            60 * crate::fixed::ONE, 7, true, false,
        ).unwrap();
        assert_eq!(crate::onepoint::last_category(), shot.cat);
    }

    fn focus_player() {
        crate::onepoint::clear();
        crate::onepoint::attention(crate::onepoint::CAT_PLAYER, [0; 3], 0, None);
        start_attention(crate::onepoint::next(None).unwrap());
    }

    #[test]
    fn the_plate_waits_for_its_camera_then_sinks_in_three_ticks() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.switches[0] = plate(0, false);
        set.count = 1;
        let on = Link { pos: [3, -845, -4], grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        focus_player();
        tick(&mut set, &mut flags, on, &mut ItemHits::new());
        assert_eq!(flags.switch(2), Ok(true));
        // ObjSwitch_SetOn: OnePointCutscene_AttentionSetSfx on the switch.
        let shot = crate::onepoint::next(None).expect("the press asks for an attention shot");
        assert_eq!((shot.cs, shot.cat, shot.pos), (crate::onepoint::CS_ATTENTION, crate::onepoint::CAT_SWITCH, [0, -844, 0]));
        for _ in 0..4 {
            tick(&mut set, &mut flags, on, &mut ItemHits::new());
            assert_eq!(set.switches[0].scale_y, SCALE_UP);
        }
        start_attention(shot);
        let mut ticks = 0;
        while set.switches[0].phase != Phase::Down {
            tick(&mut set, &mut flags, on, &mut ItemHits::new());
            ticks += 1;
            assert!(ticks < 10);
        }
        assert_eq!(ticks, 3);
        assert_eq!(set.down_mask(), 1);
        // A once switch stays down when Link steps off.
        tick(&mut set, &mut flags, Link { pos: [200, -845, 0], grounded: true, floor_actor: None, push: Push::NONE, scripted: false }, &mut ItemHits::new());
        assert!(set.switches[0].phase == Phase::Down);
        assert!(!crate::onepoint::queued(), "one shot per press");
    }

    #[test]
    fn lost_attention_times_out_but_an_already_set_flag_has_no_wait() {
        let on = Link { pos: [0, -845, 0], grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.count = 1;
        set.switches[0] = plate(0, false);
        focus_player();
        tick(&mut set, &mut flags, on, &mut ItemHits::new());
        crate::onepoint::clear();
        for _ in 0..99 {
            tick(&mut set, &mut flags, on, &mut ItemHits::new());
        }
        assert_eq!(set.switches[0].scale_y, SCALE_UP);
        tick(&mut set, &mut flags, on, &mut ItemHits::new());
        assert_eq!(set.switches[0].scale_y, SCALE_UP - SCALE_STEP);
        set.switches[0] = plate(0, false);
        for _ in 0..2 {
            tick(&mut set, &mut flags, on, &mut ItemHits::new());
        }
        assert!(!crate::onepoint::queued());
        assert_eq!(set.switches[0].scale_y, SCALE_UP - SCALE_STEP);
    }

    #[test]
    fn pooled_toggle_needs_its_own_floor_and_waits_for_the_release_shot() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        flags.set_switch(2, true).unwrap();
        let mut set = Set::EMPTY;
        set.count = 1;
        let mut sw = plate(1, true);
        sw.pooled = true;
        set.switches[0] = sw;
        let link = Link { pos: sw.pos, grounded: true, floor_actor: Some(sw.owner(1)), push: Push::NONE, scripted: false };
        focus_player();
        tick(&mut set, &mut flags, link, &mut ItemHits::new());
        assert_eq!(flags.switch(2), Ok(true));
        assert!(!crate::onepoint::queued());
        let on = Link { floor_actor: Some(sw.owner(0)), ..link };
        tick(&mut set, &mut flags, on, &mut ItemHits::new());
        assert_eq!(flags.switch(2), Ok(false));
        tick(&mut set, &mut flags, on, &mut ItemHits::new());
        assert_eq!(set.switches[0].scale_y, SCALE_DOWN);
        start_attention(crate::onepoint::next(None).unwrap());
        for _ in 0..3 {
            tick(&mut set, &mut flags, on, &mut ItemHits::new());
        }
        assert_eq!(set.switches[0].scale_y, SCALE_UP);
        assert!(!crate::onepoint::queued());
    }

    #[test]
    fn a_jump_over_the_plate_or_a_step_beside_it_does_not_press() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.switches[0] = plate(0, false);
        set.count = 1;
        for link in [
            Link { pos: [0, -845, 0], grounded: false, floor_actor: None, push: Push::NONE, scripted: false },
            Link { pos: [0, -700, 0], grounded: true, floor_actor: None, push: Push::NONE, scripted: false },
            Link { pos: [40, -845, 0], grounded: true, floor_actor: None, push: Push::NONE, scripted: false },
            Link { pos: [0, -845, 40], grounded: true, floor_actor: None, push: Push::NONE, scripted: false },
        ] {
            tick(&mut set, &mut flags, link, &mut ItemHits::new());
        }
        assert_eq!(flags.switch(2), Ok(false));
    }

    #[test]
    fn attention_chimes_follow_shots_and_suppress_close_pairs() {
        use crate::onepoint::{self, CAT_DOOR, Frame, OnePoint};
        onepoint::clear();
        crate::sfx::take_requests();
        let run = |frame, expected: &[u16]| {
            let shot = onepoint::next(None).expect("queued shot");
            let f = Frame { player: [0; 3], yaw: 0 };
            OnePoint::start(&shot, &f, [0, 80 << 8, -150 << 8], [0, 40 << 8, 0],
                60 * crate::fixed::ONE, frame, true, false).unwrap();
            assert_eq!(crate::sfx::take_requests(), expected, "shot at {frame}");
        };
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut sw = eye(1, false); // room 4, toggle
        switch_flag(&mut sw, &mut flags, true);
        assert!(crate::sfx::take_requests().is_empty()); // no sound until the shot runs
        run(7, &[0x4807]);
        onepoint::attention(CAT_DOOR, [0, 0, 1000], 0, None);
        run(57, &[]);
        // Every shot, including a silent one, starts a fresh 50-frame window.
        onepoint::attention(CAT_DOOR, [0, 0, 1000], 0, None);
        run(100, &[]);
        switch_flag(&mut sw, &mut flags, false);
        run(151, &[0x4807]);
        switch_flag(&mut plate(0, false), &mut flags, true);
        run(202, &[0x4802]);
        onepoint::attention(CAT_DOOR, [0, 0, 1000], 0, None);
        run(253, &[0x4802]);
        onepoint::clear();
    }

    fn eye(subtype: u16, shut: bool) -> Switch {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        if shut {
            flags.set_switch(4, true).unwrap();
        }
        Switch::new([0, 360, 0], 0, 0x0402 | (subtype << 4), &flags)
    }

    #[test]
    fn a_seed_closes_the_eye_in_three_ticks_and_the_toggle_eye_opens_again() {
        focus_player();
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.switches[0] = eye(1, false);
        set.count = 1;
        let mut hits = ItemHits::new();
        let link = Link { pos: [500, 0, 500], grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        let seed = || crate::item_hits::Attack { from: [0, 360, 200], to: [0, 360, 10], radius: 6, height: 0, dmg: DMG_SLINGSHOT, damage: 1, tag: 0 };
        tick(&mut set, &mut flags, link, &mut hits);
        assert!(hits.stage_at(seed()));
        hits.end_tick();
        tick(&mut set, &mut flags, link, &mut hits);
        assert_eq!(flags.switch(4), Ok(true));
        hits.end_tick();
        tick(&mut set, &mut flags, link, &mut hits);
        assert_eq!(set.switches[0].tex, 0);
        start_attention(crate::onepoint::next(None).unwrap());
        for _ in 0..3 {
            hits.end_tick();
            tick(&mut set, &mut flags, link, &mut hits);
        }
        assert!(set.switches[0].phase == Phase::Down && set.switches[0].tex == 3);
        // A second seed on the toggle eye opens it and clears the flag.
        focus_player();
        hits.end_tick();
        tick(&mut set, &mut flags, link, &mut hits);
        assert!(hits.stage_at(seed()));
        hits.end_tick();
        tick(&mut set, &mut flags, link, &mut hits);
        assert_eq!(flags.switch(4), Ok(false));
        hits.end_tick();
        tick(&mut set, &mut flags, link, &mut hits);
        assert_eq!(set.switches[0].tex, 3);
        start_attention(crate::onepoint::next(None).unwrap());
        for _ in 0..3 {
            hits.end_tick();
            tick(&mut set, &mut flags, link, &mut hits);
        }
        assert_eq!(set.switches[0].tex, 0);
    }

    #[test]
    fn a_seed_from_behind_or_the_side_does_not_close_the_eye() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.switches[0] = eye(0, false);
        set.count = 1;
        let mut hits = ItemHits::new();
        let link = Link { pos: [500, 0, 500], grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        // The eye faces +z (yaw 0): a seed flying +z (yaw 0) or +x (0x4000) hits its shape but not its face.
        for (from, to) in [([0, 360, -200], [0, 360, -10]), ([-200, 360, 0], [-10, 360, 0])] {
            tick(&mut set, &mut flags, link, &mut hits);
            assert!(hits.stage_at(crate::item_hits::Attack { from, to, radius: 6, height: 0, dmg: DMG_SLINGSHOT, damage: 1, tag: 0 }));
            hits.end_tick();
            tick(&mut set, &mut flags, link, &mut hits);
            assert_eq!(flags.switch(4), Ok(false));
            assert!(set.switches[0].phase == Phase::Up);
            hits.end_tick();
        }
    }

    #[test]
    fn the_once_eye_that_starts_shut_opens_when_its_flag_goes_clear() {
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.switches[0] = eye(0, true);
        set.count = 1;
        let mut hits = ItemHits::new();
        let link = Link { pos: [500, 0, 500], grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        flags.set_switch(4, false).unwrap();
        for _ in 0..6 {
            tick(&mut set, &mut flags, link, &mut hits);
            hits.end_tick();
        }
        assert!(set.switches[0].phase == Phase::Up && set.switches[0].tex == 0);
    }

    fn web(params: u16) -> Set {
        let flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.webs[0] = WallWeb { ignition: [0; 3], pos: [21, -850, -277], yaw: -10923, tilt: [0; 2], params, timer: 0, live: true, side: 0 };
        let _ = flags;
        set.web_count = 1;
        set
    }

    #[test]
    fn wall_web_contact_matches_the_five_placed_yaws() {
        let mut w = WallWeb::ZERO;
        w.pos = [21, -850, -277];
        for yaw in [-10923i16, -27489, -6736, -16384, 8192] {
            w.yaw = yaw;
            let sin = crate::karebaba::native::sin(yaw);
            let cos = crate::karebaba::native::sin(yaw.wrapping_add(0x4000));
            for x in -160..=160 {
                for z in -160..=160 {
                    let across = x as f32 * cos - z as f32 * sin;
                    let depth = x as f32 * sin + z as f32 * cos;
                    let expected = across.abs() < 100.0 && depth < 1.0;
                    assert_eq!(w.touched_by([21 + x, -651, -277 + z]), expected, "{yaw} {x} {z}");
                }
            }
            assert!(!w.touched_by([21, -650, -277]));
        }
    }

    fn follow_web_fire(set: &mut Set, flags: &mut ActiveSceneFlags, origin: [i32; 3]) {
        use crate::death_fx as fx;
        let hits = ItemHits::new(); // The burning stick was put away.
        let yaw = set.webs[0].yaw;
        let sin = crate::karebaba::native::sin(yaw);
        let cos = crate::karebaba::native::sin(yaw.wrapping_add(0x4000));
        let mut peak = 0;
        for tick in 1..=42 {
            tick_webs(set, flags, &hits);
            assert_eq!(set.webs_live(), u8::from(tick < 30));
            assert_eq!(fx::probe() & 255, 6 * (tick / 3).min(9));
            let mut born = 0;
            for f in fx::flames() {
                let age = 14 - f.life;
                assert_eq!(f.scale, 80 + 6 * i16::from(age));
                if age == 0 {
                    born += 1;
                    assert_eq!(f.pos, origin.map(|v| v * 256));
                }
                let dx = f.pos[0] - origin[0] * 256;
                let dz = f.pos[2] - origin[2] * 256;
                assert!((dx as f32 * sin + dz as f32 * cos).abs() < 2.0);
            }
            assert_eq!(born, if tick < 30 && tick % 3 == 0 { 6 } else { 0 });
            peak = peak.max(fx::flames().count());
            fx::tick(0);
        }
        assert_eq!(peak, 30);
        assert!(!fx::live());
        assert_eq!(crate::sfx::take_requests(), vec![fx::SFX_EXTINCT; 18]);
    }

    #[test]
    fn a_wall_web_burns_when_its_switch_flag_is_set_and_is_gone_30_ticks_later() {
        let _ = crate::sfx::take_requests();
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        crate::death_fx::reset();
        let mut set = web(0x1080);
        let mut hits = ItemHits::new();
        for _ in 0..5 {
            tick_webs(&mut set, &mut flags, &hits);
            hits.end_tick();
        }
        assert!(set.webs[0].live && set.webs[0].timer == 0);
        assert!(crate::sfx::take_requests().is_empty());
        flags.set_switch(2, true).unwrap();
        tick_webs(&mut set, &mut flags, &hits);
        assert_eq!(flags.switch(0), Ok(true));
        assert_eq!(set.webs_live(), 1);
        assert_eq!(crate::sfx::take_requests(), [0x4802]);
        follow_web_fire(&mut set, &mut flags, [21, -770, -277]);
    }

    #[test]
    fn a_burning_stick_tip_in_front_of_the_web_burns_it_and_one_behind_does_not() {
        let _ = crate::sfx::take_requests();
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut hits = ItemHits::new();
        crate::death_fx::reset();
        let mut set = web(0x1080);
        let web = set.webs[0];
        // A tip 50 in front of the plane (local z -50), 30 up: inside.
        let (sin, cos) = (crate::fixed::sin(web.yaw), crate::fixed::cos(web.yaw));
        let pos = web.position();
        let at = |lz: i32| [pos[0] + (lz * sin) / crate::fixed::ONE, pos[1] + 30, pos[2] + (lz * cos) / crate::fixed::ONE];
        hits.set_stick(Some(at(60)), 150);
        tick_webs(&mut set, &mut flags, &hits);
        assert!(set.webs[0].timer == 0, "behind the plane");
        assert!(crate::sfx::take_requests().is_empty());
        hits.set_stick(Some(at(-60)), 150);
        tick_webs(&mut set, &mut flags, &hits);
        assert_eq!(crate::sfx::take_requests(), [0x4802]);
        assert!(set.webs[0].timer == WEB_BURN_TICKS, "in front of the plane");
        follow_web_fire(&mut set, &mut flags, at(-60));
    }

    #[test]
    fn link_is_kept_off_a_wall_web_on_the_side_he_stands_until_it_is_gone() {
        let mut set = web(0x1080);
        let web = set.webs[0];
        let (sin, cos) = (crate::fixed::sin(web.yaw), crate::fixed::cos(web.yaw));
        let pos = web.position();
        let at = |lz: i32| [pos[0] + (lz * sin) / crate::fixed::ONE, pos[1], pos[2] + (lz * cos) / crate::fixed::ONE];
        let link = |p: [i32; 3]| Link { pos: p, grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        for (lz, sign) in [(-6, -1), (5, 1)] {
            let mut shove = [0; 2];
            set.webs[0].side = 0;
            web_walls(&mut set, link(at(lz)), &mut shove);
            let pushed = [at(lz)[0] * 256 + shove[0], at(lz)[2] * 256 + shove[1]];
            let local = ((pushed[0] - pos[0] * 256) * sin + (pushed[1] - pos[2] * 256) * cos) / crate::fixed::ONE;
            assert!((local - sign * LINK_WALL_RADIUS * 256).abs() < 256 * 2, "lz {lz}: local z {local}");
        }
        let mut shove = [0; 2];
        web_walls(&mut set, link(at(-30)), &mut shove);
        assert_eq!(shove, [0; 2], "clear of the plane");
        // Seen in front, then carried into the slab past the plane (a door walk): he goes back to the front, not through.
        web_walls(&mut set, link(at(6)), &mut shove);
        let pushed = [at(6)[0] * 256 + shove[0], at(6)[2] * 256 + shove[1]];
        let local = ((pushed[0] - pos[0] * 256) * sin + (pushed[1] - pos[2] * 256) * cos) / crate::fixed::ONE;
        assert!((local + LINK_WALL_RADIUS * 256).abs() < 512, "kept in front: {local}");
        let mut shove = [0; 2];
        set.webs[0].live = false;
        web_walls(&mut set, link(at(-6)), &mut shove);
        assert_eq!(shove, [0; 2], "burnt away");
    }

    #[test]
    fn the_hold_subtype_lets_go_six_ticks_after_link_leaves() {
        focus_player();
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        set.switches[0] = plate(2, false);
        set.count = 1;
        let on = Link { pos: [0, -845, 0], grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        let off = Link { pos: [100, -845, 0], grounded: true, floor_actor: None, push: Push::NONE, scripted: false };
        tick(&mut set, &mut flags, on, &mut ItemHits::new());
        start_attention(crate::onepoint::next(None).unwrap());
        for _ in 0..7 {
            tick(&mut set, &mut flags, on, &mut ItemHits::new());
        }
        assert!(set.switches[0].phase == Phase::Down);
        for _ in 0..8 {
            tick(&mut set, &mut flags, Link { scripted: true, ..off }, &mut ItemHits::new());
        }
        assert_eq!(flags.switch(2), Ok(true));
        let mut left = 0;
        while flags.switch(2) == Ok(true) {
            tick(&mut set, &mut flags, off, &mut ItemHits::new());
            left += 1;
            assert!(left < 20);
        }
        assert_eq!(left, 6);
    }

    /// Room 7's placement of `Bg_Breakwall` (-2345, -760, -381, yaw 0x2000, params 0x2012) and a King Dodongo floor (type 2), as an OACT.
    #[repr(C, align(4))]
    struct Room7([u8; 8 + 2 * 16]);
    fn room7() -> Room7 {
        let mut b = [0u8; 8 + 2 * 16];
        b[..4].copy_from_slice(b"OACT");
        b[6] = 2;
        for (i, (params, x)) in [(0x2012u16, -2345i16), (0x4012, 0)].into_iter().enumerate() {
            let at = 8 + 16 * i;
            for (k, v) in [BREAKWALL_ID as i16, x, -760, -381, 0, 0x2000, 0, params as i16].into_iter().enumerate() {
                b[at + 2 * k..at + 2 * k + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
        Room7(b)
    }

    #[test]
    fn the_bombable_wall_stands_as_a_pool_box_unless_its_flag_is_set() {
        static mut WORDS: [u32; dyna_pool::IMAGE_WORDS] = [0; dyna_pool::IMAGE_WORDS];
        // SAFETY: single-threaded test (player-check runs one test at a time); the pool keeps the words for the program.
        dyna_pool::attach(unsafe { &mut *core::ptr::addr_of_mut!(WORDS) });
        let bytes = room7();
        let placements = Oact::new(&bytes.0).unwrap();
        let mut slots = [crate::dyna_owners::Slot::EMPTY; crate::dyna_owners::CAPACITY];
        let mut owners = Owners::new(&mut slots, 0);
        let mut flags = ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut set = Set::EMPTY;
        // BgBreakwall_Init + WaitForObject: the wall type is built (the King Dodongo floor is not) and its box is in the pool, its centre 95 over
        // the actor (the plane runs from 10 under it to 200 over it) and 10 behind the plane (7 on x and on z at yaw 0x2000).
        init(&mut set, &placements, &flags, &mut owners);
        assert!(set.any());
        assert_eq!((set.wall_count, set.walls_standing(), dyna_pool::used()), (1, 1, 1));
        let view = &dyna_pool::views()[0];
        assert_eq!((view.actor.profile, view.origin), (BREAKWALL_ID, [-2352, -665, -388]));
        // Its switch flag (0x12) set: Actor_Kill in Init, no box.
        let _ = flags.set_switch(0x12, true);
        init(&mut set, &placements, &flags, &mut owners);
        assert_eq!((set.wall_count, set.walls_standing(), dyna_pool::used()), (0, 0, 0));
        assert!(!set.any());
        dyna_pool::release_all(&mut owners);
    }
}
