//! Link's held items outside the lair, as the Player action owner runs them: the Deku Stick taken out and
//! swung with its C button, burning, its tip published to the torches and webs, and its model in the hand.
//! The state is the Play loop's (`HeldItems`); the code lives in the overlay, so the resident image pays only
//! for the two veneers (`scene_actors::calls`).
use crate::{
    c_items, collision::Col, item_hits, nf, player, player_items, save, seed, skeleton,
};
use psx_pad::{button, ButtonState, PadState};
use crate::scene_runtime::SceneId;

/// The Slingshot in the hand: aiming (the first person view) and the seeds in the air.
#[derive(Clone, Copy)]
pub struct Aim {
    pub active: bool,
    /// The focus actor supplies yaw and pitch. Leave camera and feet under targeting control.
    pub locked: bool,
    /// The C button (0..=2) that raised it: letting go fires. [`LOOK`]: C-up's first person view, which fires nothing.
    pub button: u8,
    pub yaw: i16,
    pub pitch: i16,
    /// Updates before the slingshot can be raised again.
    pub cooldown: u8,
    /// Where the upper body is (`Player` upper action): [`RAISING`], [`HELD`] or [`DRAWN`].
    pub phase: u8,
    /// Updates left of the upper body's animation (`bow_bow_ready`, `bow_shoot_next`).
    pub timer: u8,
    /// A seed is on the string (`heldActor`, spawned at the draw when the pack holds one).
    pub nocked: bool,
}

impl Aim {
    #[inline(always)]
    pub fn first_person(&self) -> bool { self.active && !self.locked }
}

/// [`Aim::phase`]: the Slingshot coming up (the item change and `bow_bow_ready`); the C button still held at its end draws it.
pub const RAISING: u8 = 0;
/// [`Aim::phase`]: up and not drawn (`func_808353D8`): the next press of its C button draws.
pub const HELD: u8 = 1;
/// [`Aim::phase`]: drawn (`func_808351D4`): once `bow_shoot_next` has played, letting go of the C button lets the seed go.
pub const DRAWN: u8 = 2;
/// Updates from the C press to the draw: the retail capture's arms change to its draw (n64 g5 frames 40746 to 40774, 28 VBlanks).
const READY: u8 = 9;
/// Updates of `bow_shoot_next` (8 frames at the Player's 1.5 a tick) before a drawn shot can leave.
const NEXT: u8 = 6;

/// `NA_SE_PL_CHANGE_ARMS`, `NA_SE_SY_CAMERA_ZOOM_UP`, `NA_SE_IT_SLING_DRAW`, `NA_SE_IT_SLING_SHOT`, `NA_SE_IT_SLING_FLICK`,
/// `NA_SE_IT_SLING_REFLECT`.
pub const SFX_CHANGE_ARMS: u16 = 0x0835;
/// `NA_SE_IT_SWORD_PUTAWAY`.
pub const SFX_SWORD_PUTAWAY: u16 = 0x1802;
pub const SFX_ZOOM_UP: u16 = 0x4813;
pub const SFX_SLING_DRAW: u16 = 0x1821;
pub const SFX_SLING_SHOT: u16 = 0x1820;
pub const SFX_SLING_FLICK: u16 = 0x1835;
pub const SFX_SLING_REFLECT: u16 = 0x1825;

/// `EffectSsStick`'s life, in updates.
const PIECE: u8 = 20;

/// Seeds in the air at once.
pub const SEEDS: usize = 3;
/// What the overlay draws in the air: the seeds, then the Deku Nut.
pub const DOTS: usize = SEEDS + 1;

/// `NA_SE_VO_LI_SWORD_N` (the child's), `NA_SE_IT_DEKU`, `NA_SE_SY_ERROR`.
pub const SFX_NUT_THROW: u16 = 0x6820;
pub const SFX_NUT_BURST: u16 = 0x182B;
pub const SFX_ERROR: u16 = 0x4806;
/// `rot.x` 4000 of the spawned nut: it leaves aimed down (a seed's pitch is the other way up).
const NUT_PITCH: i16 = -4000;
/// Half frames of `link_normal_light_bom` at the nut's spawn (frame 3) and at the end of the throw (12 frames); the Player plays 1.5
/// frames an update. As the lair's (`gohma_world::use_items`).
const NUT_SPAWN: u8 = 6;
const NUT_THROWN: u8 = 24;
/// `En_M_Fire1`'s updates: its timer steps by 0.2 to 1.0, a cylinder of 200 x 200 for four of them.
const BURST: u8 = 5;
/// The item hit table's tag of the burst (the seeds' are their slots 0..=2; the table keeps four results).
const NUT_TAG: u8 = SEEDS as u8;

/// Link's Deku Nut outside the lair, whose owner has its own: the throw (`func_8083C61C`: on the ground, never in an indoor room; then
/// `Player_Action_8084E604`), the nut (`En_Arrow` with `ARROW_NUT`: a seed's flight with no attack collider, so it ends only on the
/// scene), its burst (`En_M_Fire1`, `DMG_DEKU_NUT`) and the screen's flash (`R_TRANS_FADE_FLASH_ALPHA_STEP`).
#[derive(Clone, Copy)]
pub struct Nut {
    /// Half frames of the throw, `None` when Link is not throwing.
    pub throw: Option<u8>,
    pub flying: Option<seed::Seed>,
    /// The nut was shot (`EnArrow_Shoot`, the update after its spawn), and it touched the scene (`touchedPoly`, read the update after).
    shot: bool,
    touched: bool,
    /// `En_M_Fire1`: where (world units) and its updates.
    burst: Option<([i16; 3], u8)>,
    /// `transitionFadeFlash`: its alpha and `R_TRANS_FADE_FLASH_ALPHA_STEP` (0xFF for -1).
    pub flash: u8,
    flash_step: u8,
}

impl Nut {
    pub const fn new() -> Self {
        Self { throw: None, flying: None, shot: false, touched: false, burst: None, flash: 0, flash_step: 0 }
    }
}

/// [`Aim::button`] of the C-up first person view (`unk_6AD` 1): no item, the A, B, R and C buttons put it away.
pub const LOOK: u8 = 3;

/// What the 2D overlay draws of Link's held items, as the update that built the frame left it (the overlay is drawn one
/// loop later, after the next update has run; the frame names its copy by `HeldItems::n`).
#[derive(Clone, Copy)]
pub struct View {
    /// The stick is out: the bar from `hand` to `tip`, and its flame (size, Q12; 0 unlit).
    pub stick: bool,
    pub flame: i32,
    pub hand: [i32; 3],
    pub tip: [i32; 3],
    pub aim: bool,
    /// The seeds in the air, then the Deku Nut, world units (`None` beyond the live ones).
    pub seeds: [Option<[i32; 3]>; DOTS],
    /// The flash of a nut's burst (alpha of the 160 grey fill).
    pub flash: u8,
}

impl View {
    pub const fn new() -> Self {
        Self { stick: false, flame: 0, hand: [0; 3], tip: [0; 3], aim: false, seeds: [None; DOTS], flash: 0 }
    }
}

pub struct HeldItems {
    /// Updates run so far: the overlay of the frame an update built reads `view[n & 1]`.
    pub n: u8,
    pub view: [View; 2],
    pub stick: player_items::Stick,
    pub hits: item_hits::ItemHits,
    pub aim: Aim,
    /// The ocarina's C button was pressed this update: free play starts (`scene_actors::ocarina::frame` takes it).
    pub ocarina: bool,
    /// Active scene for camera mode and C button restrictions.
    pub scene: SceneId,
    pub cutscene_layer: bool,
    /// The left hand and the stick tip in world units, as of the last update (the stand-in stick line is drawn between them).
    pub hand: [i32; 3],
    pub tip: [i32; 3],
    /// The held stick model's place (world units) and model-to-world matrix (Q12), as of the last update with the stick out.
    pub place: [i32; 3],
    pub model: [[i16; 3]; 3],
    /// The stick model is drawn: in the hand, or the broken piece in the air (`EffectSsStick`).
    pub shown: bool,
    /// Updates the broken piece has left, and the way it flies.
    pub piece: u8,
    pub piece_yaw: i16,
    #[cfg(feature="guard-stab")]
    pub short_stick: Option<([i32;3],[[i16;3];3])>,
    /// The first person camera while aiming (`Camera_FirstPerson`): the eye at Link\'s head and the point it looks at, Q8.
    pub eye: [i32; 3],
    pub at: [i32; 3],
    pub seeds: [Option<seed::Seed>; SEEDS],
    pub nut: Nut,
    /// Test builds: SELECT pins a target 150 units ahead while aiming; its hits are counted.
    #[cfg(feature = "itemtest")]
    pub target: Option<[i16; 3]>,
    #[cfg(feature = "itemtest")]
    pub target_hits: i32,
    /// Test builds: a torch that SELECT pins at the stick tip (the Deku Tree's own torches are another owner's).
    #[cfg(feature = "itemtest")]
    pub torch: Option<[i32; 3]>,
}

impl HeldItems {
    /// Player_Init starts empty-handed. Retire the old torch contact and both
    /// visual snapshots so the first update cannot mistake a stow for breakage.
    #[inline]
    pub fn retire_spawn_stick(&mut self) {
        self.stick.put_away();
        self.hits.set_stick(None, 0);
        self.shown = false;
        self.piece = 0;
        #[cfg(feature="guard-stab")]
        { self.short_stick = None; }
        self.view[0].stick = false;
        self.view[1].stick = false;
    }

    /// Player_StartTalking (16196) and Player_ActionHandler_2 (7356,7383).
    /// New NPC conversations and presented pickups enter WaitForPutAway here.
    /// This tick's burn has already run, even for a new chest presentation.
    #[inline]
    pub fn after_player_actions(&mut self, link: &player::Player, events: &player::Events, presentation: bool) {
        if presentation || (events.talk.is_some() && link.talking_to_npc()) {
            self.stick.begin_putaway();
        }
    }

    pub const fn new() -> Self {
        Self {
            n: 0,
            view: [View::new(); 2],
            stick: player_items::Stick::new(),
            hits: item_hits::ItemHits::new(),
            aim: Aim { locked: false, active: false, button: 0, yaw: 0, pitch: 0, cooldown: 0, phase: HELD, timer: 0, nocked: false },
            ocarina: false,
            scene: SceneId::LinkHome,
            cutscene_layer: false,
            hand: [0; 3],
            tip: [0; 3],
            place: [0; 3],
            model: [[0; 3]; 3],
            shown: false,
            piece: 0,
            piece_yaw: 0,
            #[cfg(feature="guard-stab")]
            short_stick: None,
            eye: [0; 3],
            at: [0; 3],
            seeds: [None; SEEDS],
            nut: Nut::new(),
            #[cfg(feature = "itemtest")]
            target: None,
            #[cfg(feature = "itemtest")]
            target_hits: 0,
            #[cfg(feature = "itemtest")]
            torch: None,
        }
    }
}

/// The stick: out flag, burn timer, length (Q12); the three C-button items packed (C-left | C-down << 8 |
/// C-right << 16); the stick ammo; the tip in world units; the aim, the seed ammo, the seeds in the air, the test target hits;
/// the tip's horizontal distance from Link's feet squared, its height above them and the left hand's.
#[no_mangle]
pub static mut OOT_ITEMS_STATE: [i32; 16] = [0; 16];
#[cfg(feature = "ocadiag")]
#[no_mangle]
pub static mut OOT_OCA_DIAG: [u8; 16] = [0; 16];

/// The stick deflection as the Player reads it, N64 units (up positive), 70 at most.
fn stick_of(pad: &PadState) -> [i32; 2] {
    let (mut x, mut y) = (0, 0);
    if pad.mode.has_sticks() {
        let (lx, ly) = pad.sticks.left_centered();
        x = i32::from(lx) * 70 / 127;
        y = -(i32::from(ly) * 70 / 127);
    }
    let b = pad.buttons;
    if b.is_held(button::UP) {
        y = 70;
    }
    if b.is_held(button::DOWN) {
        y = -70;
    }
    if b.is_held(button::LEFT) {
        x = -70;
    }
    if b.is_held(button::RIGHT) {
        x = 70;
    }
    [x, y]
}

pub(crate) const C_BUTTONS: u16 = button::TRIANGLE | button::CIRCLE | button::L2;
const CANCEL_AIM: u16 = button::CROSS | button::SQUARE | button::R1;
const CANCEL_LOOK: u16 = CANCEL_AIM | button::R2 | C_BUTTONS;

/// Every fresh edge, including presses while another item button remains down.
#[inline(always)]
pub(crate) fn button_edges(now: ButtonState, before: ButtonState) -> u16 {
    now.bits() & !before.bits()
}

/// Index into button_items[1..=3] for a nonempty C edge. Two bits per case
/// (Circle, Triangle): neither means L2, then Triangle, Circle, Triangle.
/// Player_ProcessItemButtons visits C-left before C-down before C-right.
#[inline(always)]
fn first_c_slot(edges: u16) -> u8 {
    const _: () = assert!(button::TRIANGLE == 1 << 12 && button::CIRCLE == 1 << 13);
    const SLOTS: u8 = 3 | 1 << 2 | 2 << 4 | 1 << 6;
    (SLOTS >> ((edges >> 11) & 6)) & 3
}

/// Player_ProcessItemButtons picks one fresh edge. A held stick may
/// swing only from its own slot, even if an earlier slot is empty.
#[inline(always)]
pub(crate) fn melee_press(edges: u16, buttons: &[u8; 4], stick: &player_items::Stick, equipped: bool) -> bool {
    // Player_TryActionHandlerList runs no handler while the sword is still changing to the stick: no swing, and the change goes on.
    !stick.changing() && !(stick.change == 1 && !stick.out) && if edges & button::SQUARE != 0 {
        equipped
    } else {
        stick.out && edges & C_BUTTONS != 0 && buttons[usize::from(first_c_slot(edges))] == c_items::STICK
    }
}

/// The pad button of C button `c` (0..=2): C-left, C-down, C-right.
fn c_pad(c: u8) -> u16 {
    match c {
        0 => button::TRIANGLE,
        1 => button::CIRCLE,
        _ => button::L2,
    }
}

// Test builds' hooks (feature `itemtest`), kept out of line in the resident code: inlined into `tick` they grew the PlayerAction
// image (its caller, `items_tick`) past a 64 KB window of the actor workspace, which the Kokiri arena has no room for.

/// A raised Slingshot faces the middle of the Deku Tree's first room (clear floor), whatever the walk-in.
#[cfg(feature = "itemtest")]
#[inline(never)]
#[optimize(size)]
fn test_face_room(held: &mut HeldItems, link: &player::Player) {
    held.aim.yaw = crate::fixed::yaw_of(-(link.pos[0] >> 8), -(link.pos[2] >> 8));
}

/// L1 while aiming: face the nearest registered shape.
#[cfg(feature = "itemtest")]
#[inline(never)]
#[optimize(size)]
fn test_aim_at_nearest(held: &mut HeldItems, link: &mut player::Player) {
    let head = [link.pos[0] >> 8, (link.pos[1] >> 8) + 40, link.pos[2] >> 8];
    if let Some(c) = held.hits.nearest_centre(head) {
        let (dx, dy, dz) = (c[0] - head[0], c[1] - head[1], c[2] - head[2]);
        held.aim.yaw = crate::fixed::yaw_of(dx, dz);
        held.aim.pitch = crate::fixed::atan2s(crate::fixed::isqrt(dx * dx + dz * dz), dy);
        link.yaw = held.aim.yaw;
        link.shape_yaw = held.aim.yaw;
    }
}

/// SELECT while aiming pins a target 150 units ahead; its hits are counted. SELECT with the stick out pins a torch at its tip.
#[cfg(feature = "itemtest")]
#[inline(never)]
#[optimize(size)]
fn test_target_and_torch(held: &mut HeldItems, link: &player::Player, tip: [i32; 3], select: bool, state: &mut [i32; 16]) {
    if held.aim.active && select {
        let (sin, cos) = (nf::sin_q15(held.aim.yaw), nf::cos_q15(held.aim.yaw));
        let at = |v: i32, k: i32| ((v >> 8) + ((k * 150) >> 15)) as i16;
        held.target = Some([at(link.pos[0], sin), (link.pos[1] >> 8) as i16, at(link.pos[2], cos)]);
    }
    if let Some(centre) = held.target {
        let owner = crate::actor_owner::ActorOwner { profile: 0x7fff, slot: 0, generation: 1 };
        held.hits.register(item_hits::AcShape { owner, element: 0, centre, radius: 20, height: 100, accepts: 0x0001_F824 });
        if held.hits.take(owner).is_some() {
            held.target_hits += 1;
        }
    }
    state[11] = held.target_hits;
    if held.stick.out && select {
        held.torch = Some([tip[0], tip[1] - item_hits::FLAME_HEIGHT, tip[2]]);
    }
    if let Some(torch) = held.torch {
        let _ = held.hits.flame_exchange(torch, &mut -1, 100);
    }
}

/// The broken piece of the stick (`EffectSsStick`), thrown when the Play loop `broke` the stick since the last update (`func_80842AC4`, the
/// only thing that takes it away out there): from the right hand, a quarter of its length, back from Link, 6 units an update along the
/// yaw, 26 up with 4 of gravity, gone after 20 updates (it falls through the floor).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[inline(never)]
#[optimize(size)]
fn fly_piece(held: &mut HeldItems, link: &player::Player, pose: &skeleton::Pose, broke: bool) {
    if broke {
        held.piece = PIECE;
        held.piece_yaw = link.shape_yaw.wrapping_add(-0x8000);
        held.place = player_items::hand_point(link.draw_pos_units(), pose.pos[18], &pose.rot[18].m, 0);
    }
    let (s, c) = (nf::sin_q15(held.piece_yaw), nf::cos_q15(held.piece_yaw));
    let (ms, mc) = ((s * 41 >> 15) as i16, (c * 41 >> 15) as i16);
    held.model = [[mc, 0, ms], [0, 10, 0], [-ms, 0, mc]];
    held.piece -= 1;
    held.place[0] += (s * 6 + 0x4000) >> 15;
    held.place[1] += 22 - 4 * i32::from(PIECE - 1 - held.piece);
    held.place[2] += (c * 6 + 0x4000) >> 15;
}

// The four held items use their own item ID as the bit index. The unused
// slot 2 records whether this owner handles first person and thrown nuts.
const LOOK_AND_NUT: u8 = 1 << 2;
const ITEM_BITS: u8 = (1 << c_items::STICK) | (1 << c_items::NUT)
    | (1 << c_items::SLINGSHOT) | (1 << c_items::OCARINA_FAIRY);
const _: () = assert!(ITEM_BITS & LOOK_AND_NUT == 0);

/// Derive the whole admission byte once from the same manifest and HUD checks.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.rodata")]
static BUTTONS: [u8; crate::scene_runtime::SCENE_COUNT] = {
    let mut bytes = [0; crate::scene_runtime::SCENE_COUNT];
    let mut i = 0;
    while i < bytes.len() {
        let scene = SceneId::from_index(i as u8);
        let mut mask = 0;
        let mut id = 0;
        while id < 8 {
            if c_items::c_enabled(scene.restrictions(), id) { mask |= (1 << id) & ITEM_BITS; }
            id += 1;
        }
        if scene.follow_camera() && scene.index() != SceneId::DekuBoss.index() { mask |= LOOK_AND_NUT; }
        bytes[i] = mask;
        i += 1;
    }
    bytes
};

#[inline(always)]
fn available_buttons(scene: SceneId, cutscene_layer: bool, ordinary: bool) -> u8 {
    let scene_mask = BUTTONS.get(usize::from(scene.index())).copied().unwrap_or(0);
    let enabled = scene_mask | (u8::from(cutscene_layer).wrapping_neg() & ITEM_BITS);
    enabled & (u8::from(ordinary).wrapping_neg() | (1 << c_items::STICK))
}

/// The clips of `sItemChangeInfo` the stick uses, in the universal clip bank (`oot-extract` `stick_change_specs`).
const CLIP_SWORD_TO_STICK: u8 = 99;
const CLIP_STICK_TO_FREE: u8 = 100;

/// One update of `Player_UpperAction_ChangeHeldItem` for the stick: the change clip steps (`Player_StartChangingHeldItem`: 1.2 a
/// frame, doubled when an item comes out, and the upper clip runs 1.5 frames a tick; frames here are tenths) and, as it crosses
/// `sItemChangeInfo`'s change frame (`Player_WaitToFinishItemChange`, `LinkAnimation_OnFrame`; one less played in reverse),
/// `Player_FinishItemChange` puts the stick in the hand with its sounds. The clip then plays to its end over the body's own
/// (`Player::set_upper_clip`). Without the clip bank the change is at once. A swing, the Slingshot or the Ocarina ends it.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
fn hand_over(held: &mut HeldItems, link: &mut player::Player, sword: &mut crate::sword::Sword, ammo: i8) {
    let stick = &mut held.stick;
    let (clip, speed, at) = match stick.change {
        1 => (CLIP_SWORD_TO_STICK, 36, 80),
        2 => (CLIP_STICK_TO_FREE, -36, 60),
        _ => (CLIP_STICK_TO_FREE, 18, 70),
    };
    let prev = stick.change_frame;
    let frame = (prev + speed).clamp(0, 190);
    stick.change_frame = frame;
    let bank = sword.moves.as_ref();
    let stop = held.aim.active || held.ocarina || sword.busy();
    let crossed = if speed > 0 { prev < at && frame >= at } else { frame <= at && prev > at };
    if stick.change != 3 && !stop && (bank.is_none() || crossed) {
        // Player_FinishItemChange: the sword put away sounds, then the stick taken out.
        if sword.in_hand {
            crate::sfx::play_id(SFX_SWORD_PUTAWAY);
        }
        crate::sfx::play_id(SFX_CHANGE_ARMS);
        stick.equip(ammo);
        sword.in_hand = false;
        sword.phase = crate::sword::Phase::Sheathed;
    }
    let done = stop || bank.is_none() || frame == if speed > 0 { 190 } else { 0 };
    if done {
        stick.change = 0;
    }
    link.set_upper_clip(if done { None } else { bank.map(|b| (b, clip, frame as u32 * 4096 / 10)) });
}

#[cfg(test)]
pub fn tick(
    held: &mut HeldItems, pad: &PadState, before: &ButtonState, save: &mut save::SaveContext,
    link: &mut player::Player, pose: &skeleton::Pose, free: bool,
    col: Option<&Col<'_>>, state: &mut [i32; 16],
) {
    update_items(held, pad, before, save, link, pose, free, &mut crate::sword::Sword::new(), col, state);
}

/// One update of Link's held items: the C buttons take the stick out or raise the Slingshot,
/// the stick burns and publishes its tip, the aim turns Link and lets the seeds go, the seeds fly. `pose` is the
/// last posed skeleton (the original reads its tip a tick late too). `state` is [`OOT_ITEMS_STATE`], passed in:
/// an overlay cannot name a resident static.
#[inline(always)]
#[optimize(size)]
pub fn update_items(
    held: &mut HeldItems,
    pad: &PadState,
    before: &ButtonState,
    save: &mut save::SaveContext,
    link: &mut player::Player,
    pose: &skeleton::Pose,
    free: bool,
    sword: &mut crate::sword::Sword,
    col: Option<&Col<'_>>,
    state: &mut [i32; 16],
) {
    // Advance existing throws first. This updates speed, projectiles and ammo
    // only. Read the new item's button and defense window after the throw.
    nut_tick(&mut held.nut, &mut held.hits, save, link, pose, col);
    // C items do nothing in the water (`Player_UseItem` refuses them while PLAYER_STATE1_27 is set). A stick in the hand stays there, lit or
    // not: the water entry (`func_8083D36C` -> `func_80832564`) only drops a carried actor or explosive, and `Player_UpdateBurningDekuStick`
    // has no water test, so the burn timer runs on while Link swims (Inside the Deku Tree basement 1: the lit stick crosses the pool to the web
    // in front of the door to room 4).
    use crate::shield_guard::ItemUse;
    let ready = free && link.guard_items != ItemUse::Locked;
    let free = ready && !link.is_swimming();
    let enabled = available_buttons(held.scene, held.cutscene_layer, link.guard_items == ItemUse::Free);
    let look = enabled & LOOK_AND_NUT != 0;
    let broke = held.view[usize::from(held.n & 1)].stick && !held.stick.out;
    // A fresh sword draw takes ownership on the existing change frame.
    // Like Put Away it must not spawn a broken stick fragment.
    let put_away = held.stick.out && link.a_idle == player::AIdle::PutAway;
    if put_away { link.a_idle = player::AIdle::None; }
    if held.stick.out && sword.in_hand {
        // Player_FinishItemChange: the stick put away sounds the hand change (the sword's own sound follows it).
        crate::sfx::play_id(SFX_CHANGE_ARMS);
        held.stick.put_away();
    }
    let edges = button_edges(pad.buttons, *before);
    let edge = |mask| edges & mask != 0;
    // Diagnostic: [c edges, free, the stick-free part, aim, held L2, before L2, ticks, frames since the last edge].
    #[cfg(feature = "ocadiag")]
    unsafe {
        let c = u8::from(edge(button::TRIANGLE)) | u8::from(edge(button::CIRCLE)) << 1 | u8::from(edge(button::L2)) << 2;
        let d = &mut *core::ptr::addr_of_mut!(OOT_OCA_DIAG);
        d[0] = c; d[1] = u8::from(free); d[2] = u8::from(link.is_swimming()); d[3] = u8::from(held.aim.active);
        d[4] = u8::from(pad.buttons.is_held(button::L2)); d[5] = u8::from(before.is_held(button::L2)); d[6] = d[6].wrapping_add(1);
        if c != 0 { d[7] = 0; } else { d[7] = d[7].saturating_add(1); }
    }
    // One admission check for both C items and C-up. Raising the
    // slingshot takes priority over a simultaneous first-person press.
    'buttons: {
        // Player_ProcessItemButtons still owns the other C buttons while
        // aiming. Only C-up's itemless look consumes them to leave the view.
        if !ready || (held.aim.active && held.aim.button == LOOK) { break 'buttons; }
        // Player_ProcessItemButtons leaves the C buttons to Player_ActionHandler_9 until detach.
        if free && !link.carrying {
            // Player_ProcessItemButtons requests ITEM_NONE and returns before reading
            // new presses when the item is no longer on any button. Player_CanUpdateItems
            // keeps the pending change in control even if pause puts the stick back.
            let buttons = &save.equipment.button_items;
            if held.stick.out &&
                (held.stick.changing() || !buttons.contains(&c_items::STICK)) {
                held.stick.ensure_putaway();
            } else if !edge(button::SQUARE) && edge(C_BUTTONS) {
                let slot = first_c_slot(edges);
                // C_BTN_ITEM returns ITEM_NONE for the first pressed button if disabled.
                // It does not fall through to another pressed slot or clear the assignment.
                let selected = buttons[usize::from(slot)];
                let item = if selected < 8 && (enabled & ITEM_BITS) >> selected & 1 != 0 {
                    selected
                } else {
                    c_items::NONE
                };
                // The pack's seeds do not gate the raise (`Player_UseItem` takes the Slingshot out with none; `func_8083442C` then draws
                // an empty string and the release only flicks it).
                if item == c_items::SLINGSHOT && !held.aim.active && held.aim.cooldown == 0 {
                    held.stick.put_away();
                    // The right arm and the shield cannot both occupy the hand.
                    if sword.in_hand {
                        sword.in_hand = false;
                        sword.phase = crate::sword::Phase::Sheathed;
                        crate::sfx::play_id(SFX_SWORD_PUTAWAY);
                    }
                    held.aim = Aim { locked: false, active: true, button: slot - 1, yaw: link.shape_yaw, pitch: 0, cooldown: 0, phase: RAISING, timer: READY, nocked: false };
                    crate::sfx::play_id(SFX_CHANGE_ARMS);
                    // Test builds face the middle of the Deku Tree's first room (clear floor), whatever the walk-in.
                    #[cfg(feature = "itemtest")]
                    test_face_room(held, link);
                    break 'buttons;
                } else if item == c_items::STICK || (item == c_items::NUT && held.nut.throw.is_none()) {
                    // Player_UseItem rejects both empty slots. The item IDs are their ammo slots.
                    let ammo = save.inventory.ammo[usize::from(item)];
                    if ammo <= 0 {
                        crate::sfx::play_id(SFX_ERROR);
                    } else if item == c_items::STICK {
                        held.aim.active = false;
                        // The pack check above admitted the assignment. Only an
                        // actual equip can put the idle sword back in its sheath.
                        // Player_StartChangingHeldItem: the change clip starts; the stick is in the hand at its change frame (`hand_over`).
                        if held.stick.out {
                            held.stick.equip(ammo);
                            sword.in_hand = false;
                            sword.phase = crate::sword::Phase::Sheathed;
                        } else if held.stick.change == 0 || held.stick.change == 3 {
                            held.stick.change = if sword.in_hand { 1 } else { 2 };
                            held.stick.change_frame = if sword.in_hand { 0 } else { 190 };
                        }
                    } else if look {
                        // func_8083C61C refuses indoor rooms. The lair handles its own nuts.
                        held.aim.active = false;
                        held.nut.throw = Some(0);
                    }
                } else if item == c_items::OCARINA_FAIRY {
                    // `Player_UseItem`'s cutscene-item branch: the stick goes away and free play starts (Player_Action_8084E3C4).
                    held.stick.put_away();
                    held.aim.active = false;
                    held.ocarina = true;
                }
                // Nothing else puts a stick away (`c_items::puts_stick_away`).
            }
        }
        // `Player_ActionHandler_0` / `func_8083B8F4`: C-up with no Navi hint and no enemy locked on (`Player_CheckHostileLockOn`;
        // Z held with nothing to target does not count), on the ground, opens the first person view.
        // Scripted clips (including pickup, tug and throw) never dispatch ActionHandler_0.
        // Afloat it opens too (`depthInWater < unk_2C`; sActionHandlerList11), but not in a dive.
        if !held.aim.active && look && !link.diving() && edge(button::R2) && link.navi_text == 0
            && !(link.focus_state().active && link.focus_state().was_hostile) && link.action != player::Action::Cutscene
        {
            if link.carrying || (link.is_swimming() && link.water_depth() >= 32 << 8) {
                crate::sfx::play_id(SFX_ERROR);
            } else {
                held.aim = Aim { locked: false, active: true, button: LOOK, yaw: link.shape_yaw, pitch: 0, cooldown: 2, phase: HELD, timer: 0, nocked: false };
                crate::sfx::play_id(SFX_ZOOM_UP);
            }
        }
    }
    held.aim.cooldown = held.aim.cooldown.saturating_sub(1);
    if held.aim.active && crate::onepoint::halting() {
        // A camera shot halts Link (`Player_SetCsActionWithHaltedActors`): his cutscene action ends the first person view.
        held.aim.active = false;
    }
    let focus = link.focus_state();
    let target = focus.active && focus.head_active && focus.action != player::focus::FocusAction::Release;
    // func_808353D8 lowers a spent bow when targeting ends. Don't pull
    // the camera into manual aim merely because a shot defeated its target.
    if held.aim.locked && (!free || (!target && held.aim.phase == HELD)) {
        held.aim.active = false;
    }
    held.aim.locked = false;
    if held.aim.active {
        // func_8083DC54 / func_8083DB98 already tracked the actor's focus
        // from Link's head this tick. Neither parallel targeting nor the
        // decaying head turn after release is an actor lock.
        if held.aim.button != LOOK && target {
            held.aim.locked = true;
            held.aim.yaw = focus.head.focus_yaw;
            held.aim.pitch = focus.head.focus_pitch.wrapping_neg();
        } else {
            let stick = stick_of(pad);
            held.aim.yaw = held.aim.yaw.wrapping_sub((stick[0] * 30) as i16);
            held.aim.pitch = (i32::from(held.aim.pitch) + stick[1] * 30).clamp(-0x3E80, 0x3E80) as i16;
            link.yaw = held.aim.yaw;
            link.shape_yaw = held.aim.yaw;
            link.speed_xz = 0;
        }
        // Test builds: L1 while aiming points the aim at the nearest shape the actors registered this tick.
        #[cfg(feature = "itemtest")]
        if edge(button::L1) {
            test_aim_at_nearest(held, link);
        }
        let (cp, sp) = (nf::cos_q15(held.aim.pitch), nf::sin_q15(held.aim.pitch));
        let (sy, cy) = (nf::sin_q15(held.aim.yaw), nf::cos_q15(held.aim.yaw));
        held.eye = [link.pos[0], link.pos[1] + (40 << 8), link.pos[2]];
        if held.aim.button != LOOK {
            // The Slingshot's camera (CAM_MODE_AIM_CHILD, `Camera_Subj3` with sSetNormal0ModeAimChildData): the point looked at is
            // the focus (his head) moved by atOffset (-0.9, -6.3, -3.0) in the view's frame, and the eye 14 units behind it along the
            // view (eyeDist), so the shoulder and the Slingshot sit low in the picture. Q8; cp, sp, sy, cy Q15.
            let (ay, az, ax) = (-1613, -768, -230);
            let (y, back) = ((ay * cp - az * sp) >> 15, (ay * sp + az * cp) >> 15);
            let at = [
                held.eye[0] - ((back * sy + ax * cy) >> 15),
                held.eye[1] + y,
                held.eye[2] - ((back * cy - ax * sy) >> 15),
            ];
            let horiz = (3584 * cp) >> 15;
            held.eye = [at[0] - ((horiz * sy) >> 15), at[1] - ((3584 * sp) >> 15), at[2] - ((horiz * cy) >> 15)];
        }
        // Both cameras look along the same ray from their final eye.
        held.at = [
            held.eye[0] + ((((sy * cp) >> 15) * 100) >> 7),
            held.eye[1] + ((sp * 100) >> 7),
            held.eye[2] + ((((cy * cp) >> 15) * 100) >> 7),
        ];
        if held.aim.button == LOOK {
            // `Player_Action_8084B1D8` (`unk_6AD` 1): A, B, R or any C button puts the view away, and so does an actor locked on.
            // (The cooldown keeps the C-up press that opened it from closing it in the same update.)
            if held.aim.cooldown == 0 && (target || edge(CANCEL_LOOK)) {
                held.aim.active = false;
                crate::sfx::play_id(SFX_ZOOM_UP);
            }
        } else if edge(CANCEL_AIM) {
            // `Player_Action_8084B1D8` (`unk_6AD` 2): A, B or R puts the Slingshot's view away (`func_8083C148`), whatever the string holds.
            held.aim.active = false;
            held.aim.cooldown = 6;
            if !held.aim.locked { crate::sfx::play_id(SFX_ZOOM_UP); }
            held.aim.locked = false;
        } else {
            let c_held = pad.buttons.is_held(c_pad(held.aim.button));
            held.aim.timer = held.aim.timer.saturating_sub(1);
            // The first person camera comes in an update after the arms change (`func_8083B010`, the retail capture's 4 VBlanks).
            if !held.aim.locked && held.aim.phase == RAISING && held.aim.timer == READY - 1 {
                crate::sfx::play_id(SFX_ZOOM_UP);
            }
            // `func_808353D8`: the C button still down when the raise ends, or pressed again after a shot, draws (`func_8083442C`).
            let draw = match held.aim.phase {
                RAISING if held.aim.timer == 0 => {
                    held.aim.phase = HELD;
                    c_held
                }
                HELD => edge(c_pad(held.aim.button)),
                _ => false,
            };
            if draw {
                held.aim.phase = DRAWN;
                held.aim.timer = NEXT;
                held.aim.nocked = save.inventory.ammo[6] > 0;
                crate::sfx::play_id(SFX_SLING_DRAW);
            } else if held.aim.phase == DRAWN && held.aim.timer == 0 && !c_held {
                // `func_808351D4`: the release lets the seed go (`func_808350A4`, En_Arrow plays the shot); an empty string flicks.
                // The view stays up (`unk_6AD` 2) for the next draw.
                held.aim.phase = HELD;
                link.speed_xz = 0; // Player_ZeroSpeedXZ on the release tick only.
                let slot = held.seeds.iter_mut().find(|s| s.is_none());
                match (held.aim.nocked, slot) {
                    (true, Some(free_slot)) => {
                        let (sin, cos) = (nf::sin_q15(held.aim.yaw), nf::cos_q15(held.aim.yaw));
                        // From his head, a hand's breadth ahead of him.
                        let at = [link.pos[0] + ((sin * 10) >> 7), link.pos[1] + (40 << 8), link.pos[2] + ((cos * 10) >> 7)];
                        *free_slot = Some(seed::Seed::new(at, held.aim.yaw, held.aim.pitch));
                        save.inventory.ammo[6] = (save.inventory.ammo[6] - 1).max(0);
                        crate::sfx::play_id(SFX_SLING_SHOT);
                    }
                    _ => crate::sfx::play_id(SFX_SLING_FLICK),
                }
                held.aim.nocked = false;
            }
        }
    }
    // Seeds: the ones that struck something last pass end; the rest fly on and stage their strike.
    for (index, slot) in held.seeds.iter_mut().enumerate() {
        let Some(flying) = slot.as_mut() else { continue };
        // En_Arrow (`ARROW_SEED`): a seed that touches an actor or a wall ends with `NA_SE_IT_SLING_REFLECT` where it struck
        // (played centred here: the port's one-shot sounds take no place).
        if held.hits.attack_result(index as u8).is_some() {
            crate::hit_mark::spawn(flying.halfway(), crate::hit_mark::Kind::Burst);
            *slot = None;
            crate::sfx::play_id(SFX_SLING_REFLECT);
            continue;
        }
        let trace = |a: [i32; 3], b: [i32; 3]| {
            col.and_then(|c| c.line_test(a, b, crate::collision::CHECK_ALL, crate::collision::IGNORE_PROJECTILES)).map(|hit| hit.pos)
        };
        let step = flying.step(trace);
        step.stage(&mut held.hits, index as u8);
        match step {
            seed::Step::Flying { .. } => {}
            seed::Step::Expired => *slot = None,
            seed::Step::Wall { to, .. } => {
                crate::hit_mark::spawn(to, crate::hit_mark::Kind::Burst);
                *slot = None;
                crate::sfx::play_id(SFX_SLING_REFLECT);
            }
        }
    }
    let feet = link.draw_pos_units();
    let hand = pose.pos[15];
    let mut axis = pose.rot[15].m;
    // R alone can be held during a blocked guard. Only lower the stick
    // while the player action actually owns the crouch, before release.
    #[cfg(feature="guard-stab")]
    let lowering=!sword.guarded;
    #[cfg(not(feature="guard-stab"))]
    let lowering=true;
    if lowering && held.stick.out && link.on_ground && pad.buttons.is_held(button::R1)
        && matches!(link.action, player::Action::GuardEnter | player::Action::Guard)
    {
        player_items::lower_stick(hand[1], &mut axis);
    }
    let tip = player_items::tip(feet, hand, &axis, held.stick.length);
    held.tip = tip;
    held.hand = player_items::hand_point(feet, hand, &axis, 0);
    #[cfg(feature="guard-stab")]
    let split=core::mem::take(&mut sword.guard_break);
    #[cfg(not(feature="guard-stab"))]
    let split=false;
    #[cfg(feature="guard-stab")]
    {held.short_stick=None;}
    if held.stick.out {
        let model=player_items::model_placement(feet, hand, &axis, held.stick.length, 41);
        if split || (cfg!(feature = "guard-stab") && held.piece!=0 && held.stick.changing()) {
            #[cfg(feature="guard-stab")]
            {held.short_stick=Some(model);}
            fly_piece(held,link,pose,split);
        } else {
            held.piece = 0;
            (held.place, held.model) = model;
        }
    } else if broke || held.piece != 0 {
        fly_piece(held, link, pose, broke);
    }
    // Only the test torch can refresh the timer between publishing a tip and
    // consuming burn. Production puzzle hits are already applied before tick.
    #[cfg(feature = "itemtest")]
    {
        held.hits.set_stick(if held.stick.out { Some(tip) } else { None }, held.stick.burn);
        test_target_and_torch(held, link, tip, edge(button::SELECT), state);
        held.stick.burn = held.hits.stick_burn();
    }
    if held.stick.change != 0 {
        hand_over(held, link, sword, save.inventory.ammo[0]);
    } else {
        link.set_upper_clip(None);
    }
    if held.stick.tick() == player_items::Burn::Spent {
        save.inventory.ammo[0] = (save.inventory.ammo[0] - 1).max(0);
    }
    // Drawing uses the post-change hand, even though the tip was sampled
    // before the hand change for this update's collisions.
    #[cfg(feature = "guard-stab")]
    if !held.stick.out { held.short_stick = None; }
    // The impact occurs after this update's upper-body change point.
    if split {held.stick.begin_putaway();}
    // Handler_Roll requests ITEM_NONE after this update's burn and upper
    // action. Like a grab, the change first advances on the following update.
    if put_away || link.carrying { held.stick.ensure_putaway(); }
    held.shown = held.stick.out || held.piece != 0;
    // The hit table keeps the timer as this update left it: the torch and web pass of the next tick (`puzzle_tick`) hands `hits.stick_burn()` back
    // to `stick.burn` before this update runs again, so a copy from before the decrement would undo it and the stick would never burn down in a room
    // with puzzle actors (`Player_UpdateBurningDekuStick` counts `unk_860` down every update; Obj_Syokudai only raises it to 200).
    held.hits.set_stick(if held.stick.out { Some(tip) } else { None }, held.stick.burn);
    held.hits.end_tick();
    // The stance of what the hands hold (`Player_SetModelGroup`): the stick out is animation type 3, with its own idle, walk and run.
    link.set_item_action(if held.stick.out { player::stance::IA_DEKU_STICK } else { player::stance::IA_NONE }, true);
    held.n = held.n.wrapping_add(1);
    held.view[usize::from(held.n & 1)] = View {
        stick: held.stick.out,
        flame: if held.stick.burn != 0 { held.stick.flame() } else { 0 },
        hand: held.hand,
        tip: held.tip,
        aim: held.aim.active && held.aim.button != LOOK,
        seeds: {
            let s = held.seeds.map(|s| s.map(|s| s.pos.map(|v| v >> 8)));
            [s[0], s[1], s[2], held.nut.flying.map(|n| n.pos.map(|v| v >> 8))]
        },
        flash: held.nut.flash,
    };
    let b = &save.equipment.button_items;
    *state = [
        i32::from(held.stick.out),
        i32::from(held.stick.burn),
        held.stick.length,
        i32::from(b[1]) | i32::from(b[2]) << 8 | i32::from(b[3]) << 16,
        i32::from(save.inventory.ammo[0]),
        tip[0],
        tip[1],
        tip[2],
        i32::from(held.aim.active),
        i32::from(save.inventory.ammo[6]),
        held.seeds.iter().flatten().count() as i32,
        // The test target's hits (test builds write it, `test_target_and_torch`; zero otherwise).
        state[11],
        // The stick tip against Link's feet (the retail idle puts it 69.0 up and 24.9 out), the horizontal distance squared; the
        // left hand's height above the feet.
        (tip[0] - feet[0]) * (tip[0] - feet[0]) + (tip[2] - feet[2]) * (tip[2] - feet[2]),
        tip[1] - feet[1],
        held.hand[1] - feet[1],
        // The C-up first person view is up.
        i32::from(held.aim.active && held.aim.button == LOOK),
    ];
}

/// One update of [`Nut`]: the flash, the throw (Link stands, the nut leaves his right hand at its frame), the nut's flight and burst.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player_action.text")]
#[optimize(size)]
fn nut_tick(nut: &mut Nut, hits: &mut item_hits::ItemHits, save: &mut save::SaveContext, link: &mut player::Player, pose: &skeleton::Pose,
    col: Option<&Col<'_>>) {
    // `TransitionFade_Update` of the flash: up to 255 at once, then down by a step that falls from 150 to 20 by 60 an update.
    match nut.flash_step {
        0 => {}
        0xFF => (nut.flash, nut.flash_step) = (255, 150),
        step => {
            let step = step.saturating_sub(60).max(20);
            nut.flash = nut.flash.saturating_sub(step);
            nut.flash_step = if nut.flash == 0 { 0 } else { step };
        }
    }
    if let Some(at) = nut.throw {
        // `Player_DecelerateToZero` while the clip plays.
        link.speed_xz = 0;
        let next = at + 3;
        if at < NUT_SPAWN && next >= NUT_SPAWN {
            let ammo = &mut save.inventory.ammo[1];
            *ammo = (*ammo - 1).max(0);
            let hand = pose.pos[18];
            // (No `core::array::from_fn`: its closure would be instantiated in the resident image.)
            let from = [nf::from_link_hand(link.pos[0], hand[0]), nf::from_link_hand(link.pos[1], hand[1]), nf::from_link_hand(link.pos[2], hand[2])];
            nut.flying = Some(seed::Seed::new(from, link.shape_yaw, NUT_PITCH));
            (nut.shot, nut.touched) = (false, false);
            crate::sfx::play_id(SFX_NUT_THROW);
        }
        nut.throw = if next >= NUT_THROWN { None } else { Some(next) };
    }
    if let Some(mut flying) = nut.flying.take() {
        if !nut.shot {
            nut.shot = true;
            nut.flying = Some(flying);
        } else if nut.touched {
            // The update after it touched: `En_M_Fire1` where it is, the flash, the burst's sound.
            nut.burst = Some((flying.pos.map(|v| (v >> 8) as i16), 0));
            crate::hit_mark::spawn(flying.pos.map(|v| v >> 8), crate::hit_mark::Kind::Burst);
            nut.flash_step = 0xFF;
            crate::sfx::play_id(SFX_NUT_BURST);
        } else {
            let trace = |a: [i32; 3], b: [i32; 3]| {
                col.and_then(|c| c.line_test(a, b, crate::collision::CHECK_ALL, crate::collision::IGNORE_PROJECTILES)).map(|hit| hit.pos)
            };
            match flying.step(trace) {
                seed::Step::Expired => {}
                seed::Step::Wall { .. } => {
                    nut.touched = true;
                    nut.flying = Some(flying);
                }
                seed::Step::Flying { .. } => nut.flying = Some(flying),
            }
        }
    }
    if let Some((at, timer)) = nut.burst.take() {
        let timer = timer + 1;
        if timer < BURST {
            let _ = hits.stage_at(item_hits::Attack { from: at, to: at, radius: 200, height: 200, dmg: item_hits::DMG_DEKU_NUT, damage: 0, tag: NUT_TAG });
            nut.burst = Some((at, timer));
        }
    }
}

#[cfg(test)]
mod nut_tests {
    use super::*;

    fn floor() -> Col<'static> {
        let dir = std::env::var("OOT_MIDO_DATA").expect("OOT_MIDO_DATA");
        let bytes = std::fs::read(format!("{dir}/scenes/ydan_scene.col")).unwrap();
        let words: Vec<u32> = bytes.chunks(4).map(|c| { let mut w = [0; 4]; w[..c.len()].copy_from_slice(c); u32::from_le_bytes(w) }).collect();
        let words = Vec::leak(words);
        Col::new(unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), bytes.len()) }).unwrap()
    }
    fn armed(nuts: i8) -> save::SaveContext {
        let mut save = save::SaveContext::new_game();
        save.inventory.items[1] = c_items::NUT;
        save.inventory.ammo[1] = nuts;
        save.equipment.button_items[1] = c_items::NUT;
        save
    }
    /// Link standing on the Deku Tree's lobby floor (y 0 at the room's middle), facing +z, his right hand 30 units up.
    fn link() -> (player::Player, skeleton::Pose) {
        let mut link = player::Player::new([0, 0, 0], 0);
        link.on_ground = true;
        let mut pose = skeleton::Pose::new();
        pose.pos[18] = [0, 3000, 1000];
        (link, pose)
    }

    #[test]
    #[cfg(feature = "guard-stab")]
    fn contact_break_shows_two_pieces_until_the_hand_change() {
        let (mut player, pose) = link();
        let mut save = save::SaveContext::new_game();
        save.inventory.items[0] = c_items::STICK;
        save.inventory.ammo[0] = 2;
        save.equipment.button_items[2] = c_items::STICK;
        let mut held = HeldItems::new();
        assert!(held.stick.equip(2));
        let mut blade = crate::sword::Sword::new();
        blade.stick = true;
        blade.guarded = true;
        crate::shield_guard::Guard::break_stick(&mut blade, &mut held.stick, &mut save.inventory.ammo[0]);
        for age in 0..=PIECE {
            update_items(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save,
                &mut player, &pose, false, &mut blade, None, &mut [0; 16]);
            assert_eq!(held.stick.out, age < 4, "hand at {age}");
            assert_eq!(held.short_stick.is_some(), age < 4, "draw at {age}");
            assert_eq!(held.piece, PIECE.saturating_sub(age + 1));
            assert_eq!(held.shown, held.piece > 0);
            assert_eq!(save.inventory.ammo[0], 1);
        }
    }

    #[test]
    fn production_stick_publishes_only_the_final_burn_after_a_torch_refresh() {
        let (mut player, pose) = link();
        let mut save = save::SaveContext::new_game();
        save.inventory.ammo[0] = 1;
        let mut held = HeldItems::new();
        assert!(held.stick.equip(1));
        held.stick.burn = 1;
        held.hits.set_stick(Some([0; 3]), 200);
        // puzzle_tick hands the torch result to the live stick before tick.
        held.stick.burn = held.hits.stick_burn();
        tick(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save,
            &mut player, &pose, false, None, &mut [0; 16]);
        assert_eq!(held.hits.stick_burn(), 199);
        assert_eq!(held.stick.burn, 199);
        assert_eq!(save.inventory.ammo[0], 1);
    }

    #[test]
    fn grab_putaway_stows_a_lit_stick_after_four_upper_updates_only_once() {
        let (mut player, pose) = link();
        let mut held = HeldItems::new();
        let mut save = save::SaveContext::new_game();
        save.inventory.ammo[0] = 2;
        assert!(held.stick.equip(2));
        held.stick.burn = 6;
        player.carrying = true;
        for age in 0..8 {
            tick(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save,
                &mut player, &pose, false, None, &mut [0; 16]);
            held.after_player_actions(&player, &player::Events::default(), false);
            assert_eq!(held.stick.out, age < 4, "tick {age}");
            assert_eq!(save.inventory.ammo[0], 2);
        }
    }

    #[test]
    fn stick_handoff_requires_an_accepted_npc_or_presented_item() {
        use crate::save::item_get::{ItemGet, Presentation};
        let data = std::path::PathBuf::from(std::env::var("OOT_MIDO_DATA").unwrap());
        let scene = std::fs::read(data.join("scenes/spot04_scene.col")).unwrap();
        let col = Col::new(&scene).unwrap();
        let bytes = std::fs::read(data.join("link.skm")).unwrap();
        let model = skeleton::Skm::new(&bytes).unwrap();
        let mut save = save::SaveContext::new_game();
        save.inventory.items[0] = c_items::STICK;
        save.inventory.ammo[0] = 2;
        let (_, pose) = link();
        let mut check = |player: &mut player::Player, events: player::Events, presentation, stow| {
            let mut held = HeldItems::new();
            assert!(held.stick.equip(2));
            held.stick.burn = 6;
            for age in 0..10 {
                tick(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save,
                    player, &pose, false, None, &mut [0; 16]);
                if age == 0 {
                    held.after_player_actions(player, &events, presentation);
                } else {
                    held.after_player_actions(player, &player::Events::default(), false);
                }
                assert_eq!(held.stick.out, age < if stow { 4 } else { 6 }, "tick {age}, stow {stow}");
            }
            assert_eq!(save.inventory.ammo[0], if stow { 2 } else { 1 });
            save.inventory.ammo[0] = 2;
        };

        // Talking to a non-NPC, C-up Navi, and merely seeing an NPC offer
        // do not request an item change. The Talk action persists for the test.
        for (npc, a, c_up) in [(false,true,false), (true,false,true), (true,false,false), (true,true,false)] {
            let mut p = player::Player::new([65, 0, -235], 0);
            for _ in 0..4 { p.update(&player::Input::default(), 0, Some(&col), &model); }
            p.set_item_action(player::stance::IA_DEKU_STICK, true);
            p.offer_talk(player::TalkOffer {actor:3, text_id:0x1005, xz_dist:30, npc, auto:false});
            if c_up { p.navi_text = 0x140; }
            let input = player::Input { a_press:a, a_held:a, c_up_press:c_up, ..Default::default() };
            let events = p.update(&input, 0, Some(&col), &model);
            assert_eq!(events.talk.is_some(), a || c_up);
            assert_eq!(p.talking_to_npc(), a && npc);
            check(&mut p, events, false, a && npc);
            if a && npc {
                // The NPC label persists after the event. It cannot own a
                // subsequent stick without a fresh acceptance.
                check(&mut p, player::Events::default(), false, false);
            }
        }
        let mut inventory = save::SaveContext::new_game();
        for (item, stow) in [(2,true), (2,false), (0x4f,true)] {
            let mut flow = ItemGet::new();
            let contract = flow.accept(1, item, &inventory).unwrap();
            let presentation = contract.presentation != Presentation::Immediate;
            assert_eq!(presentation, stow);
            check(&mut link().0, player::Events::default(), presentation, stow);
            flow.award(&mut inventory, None).unwrap();
            flow.finish().unwrap();
        }
    }

    #[test]
    fn chest_putaway_observes_the_burn_before_the_hand_change() {
        for (accepted, burn, cost) in [
            (true, 210, 0), (true, 0, 0), (true, 6, 0), (true, 5, 1), (true, 1, 1),
            (false, 210, 0), (false, 6, 1),
        ] {
            let (mut player, pose) = link();
            let mut save = save::SaveContext::new_game();
            save.inventory.ammo[0] = 3;
            let mut held = HeldItems::new();
            assert!(held.stick.equip(3));
            held.stick.burn = burn;
            // Input can also be blocked without an accepted chest.
            for age in 0..30 {
                tick(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save,
                    &mut player, &pose, false, None, &mut [0; 16]);
                held.after_player_actions(&player, &player::Events::default(), accepted && age == 0);
                let spent = burn != 0 && age >= burn && cost != 0;
                let out = !spent && (!accepted || age < 4);
                assert_eq!(held.stick.out, out, "accepted={accepted} burn={burn} age={age}");
                assert_eq!(held.view[usize::from(held.n & 1)].stick, out);
                assert_eq!(held.shown, out);
                assert_eq!(held.piece, 0);
                assert_eq!(held.hits.burning_stick_tip().is_some(), out && burn != 0);
                assert_eq!(save.inventory.ammo[0], 3 - if age + 1 >= burn { cost } else { 0 });
            }
        }
    }

    #[test]
    fn a_thrown_nut_costs_one_at_frame_three_bursts_on_the_floor_and_flashes() {
        let col = floor();
        let (mut link, pose) = link();
        let mut save = armed(5);
        let (mut nut, mut hits) = (Nut::new(), item_hits::ItemHits::new());
        crate::sfx::take_requests();
        nut.throw = Some(0);
        let mut spent_at = None;
        let mut burst_ticks = Vec::new();
        let mut flashes = Vec::new();
        for tick in 1..=40 {
            link.speed_xz = 100;
            let throwing = nut.throw.is_some();
            nut_tick(&mut nut, &mut hits, &mut save, &mut link, &pose, Some(&col));
            if throwing { assert_eq!(link.speed_xz, 0, "Link stands while he throws"); }
            if save.inventory.ammo[1] == 4 && spent_at.is_none() { spent_at = Some(tick); }
            if nut.burst.is_some() { burst_ticks.push(tick); }
            flashes.push(nut.flash);
            hits.end_tick();
        }
        assert_eq!(spent_at, Some(2), "the nut leaves at the clip's frame 3: the second update at 1.5 frames an update");
        assert_eq!(save.inventory.ammo[1], 4);
        assert!(nut.throw.is_none() && nut.flying.is_none());
        assert_eq!(burst_ticks.len(), 4, "En_M_Fire1 strikes four updates");
        let sounds = crate::sfx::take_requests();
        assert_eq!(sounds, vec![SFX_NUT_THROW, SFX_NUT_BURST]);
        let lit: Vec<u8> = flashes.into_iter().filter(|&a| a != 0).collect();
        assert_eq!(lit, vec![255, 165, 135, 115, 95, 75, 55, 35, 15], "TransitionFade_Update of the flash");
    }

    #[test]
    fn the_burst_stuns_what_takes_a_nut_and_spares_what_does_not() {
        let col = floor();
        let (mut link, pose) = link();
        let mut save = armed(1);
        let (mut nut, mut hits) = (Nut::new(), item_hits::ItemHits::new());
        nut.throw = Some(0);
        let owner = |slot| crate::actor_owner::ActorOwner { profile: 1, slot, generation: 1 };
        let (mut nutted, mut spared) = (0, 0);
        for _ in 0..40 {
            nut_tick(&mut nut, &mut hits, &mut save, &mut link, &pose, Some(&col));
            if hits.take(owner(1)).is_some_and(|h| h.dmg == item_hits::DMG_DEKU_NUT) { nutted += 1; }
            if hits.take(owner(2)).is_some() { spared += 1; }
            // A Skulltula's body 100 units ahead, and a Gold Skulltula's sphere (no nut in its bumper) beside it.
            hits.register(item_hits::AcShape { owner: owner(1), element: 0, centre: [0, 0, 100], radius: 32, height: 50, accepts: item_hits::DMG_DEKU_NUT });
            hits.register(item_hits::AcShape { owner: owner(2), element: 0, centre: [30, 20, 100], radius: 21, height: 0, accepts: 0xFFC3_FFFE });
            hits.end_tick();
        }
        assert_eq!((nutted, spared), (4, 0));
    }

    #[test]
    fn carry_item_buttons_match_every_combination_of_held_and_pressed_inputs() {
        // Compare the old individual edges for every pair of pad samples on the eight action buttons.
        let items = [button::TRIANGLE, button::CIRCLE, button::L2];
        let cancel = [button::CROSS, button::SQUARE, button::R1];
        for now in 0..=255 {
            for before in 0..=255 {
                let (now, before) = (ButtonState::from_bits(now << 8), ButtonState::from_bits(before << 8));
                let old = |&b: &u16| now.is_held(b) && !before.is_held(b);
                let edges = button_edges(now, before);
                assert_eq!((edges & C_BUTTONS != 0).then(|| first_c_slot(edges) as usize - 1), items.iter().position(old));
                assert_eq!(edges & CANCEL_AIM != 0, cancel.iter().any(old));
                assert_eq!(edges & CANCEL_LOOK != 0, cancel.iter().any(old) || items.iter().any(old) || old(&button::R2));
                assert_eq!(crate::lift_math::throw_press(now, before), items.iter().any(old) || cancel[..2].iter().any(old));
            }
        }
    }

    #[test]
    fn carry_item_buttons_do_not_use_items_or_replay_when_released() {
        for which in 0..3 {
            for item in [c_items::NUT, c_items::STICK, c_items::SLINGSHOT, c_items::OCARINA_FAIRY] {
                let (mut link, pose) = link();
                let mut held = HeldItems::new();
                held.scene = SceneId::Kokiri;
                let mut save = armed(3);
                save.inventory.ammo[0] = 3;
                save.equipment.button_items[1 + usize::from(which)] = item;
                let mut pressed = PadState::NONE;
                pressed.buttons = ButtonState::from_bits(c_pad(which));
                let mut state = [0; 16];
                for (carry, before, accepted) in [
                    (true, PadState::NONE.buttons, false),
                    (false, pressed.buttons, false),
                    (false, PadState::NONE.buttons, true),
                ] {
                    link.carrying = carry;
                    tick(&mut held, &pressed, &before, &mut save, &mut link, &pose, true, None, &mut state);
                    assert_eq!(held.nut.throw.is_some(), accepted && item == c_items::NUT);
                    assert_eq!(held.stick.out, accepted && item == c_items::STICK);
                    assert_eq!(held.aim.active, accepted && item == c_items::SLINGSHOT);
                    assert_eq!(held.ocarina, accepted && item == c_items::OCARINA_FAIRY);
                }
            }
        }
    }

    #[test]
    fn scene_spawn_retires_stick_without_spending_ammo_or_spawning_a_broken_piece() {
        for burnt in [false, true] {
            let (mut link, pose) = link();
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = save::SaveContext::new_game();
            save.inventory.ammo[0] = 2;
            save.equipment.button_items[1] = c_items::STICK;
            let mut press = PadState::NONE;
            press.buttons = ButtonState::from_bits(button::TRIANGLE);
            let mut state = [0; 16];
            tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut state);
            if burnt { held.stick.burn = 3; }
            // Crossing a room boundary leaves the Player alive and burn countdown intact.
            tick(&mut held, &PadState::NONE, &press.buttons, &mut save, &mut link, &pose, true, None, &mut state);
            assert_eq!(state[0], 1);
            assert_eq!(held.hits.stick_burn(), if burnt { 2 } else { 0 });
            assert!(held.shown && held.view.iter().all(|v| v.stick));
            // Only the full scene spawn retires the old hand. This includes a pending change.
            held.stick.begin_putaway();
            held.retire_spawn_stick();
            assert!(!held.stick.out && !held.shown);
            assert_eq!(held.hits.stick_burn(), 0);
            assert!(held.hits.burning_stick_tip().is_none());
            assert!(held.view.iter().all(|v| !v.stick));
            let mut player = player::Player::new([0; 3], 0);
            player.on_ground = true;
            held.scene = SceneId::KokiriShop;
            for _ in 0..6 {
                tick(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save, &mut player, &pose, true, None, &mut state);
                assert_eq!((state[0], state[1], state[4], held.piece), (0, 0, 2, 0));
            }
            held.scene = SceneId::Kokiri;
            tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut player, &pose, true, None, &mut state);
            assert_eq!((state[0], state[1], state[4]), (1, 0, 2));
        }
    }

    #[test]
    fn item_starts_match_the_hud_groups_across_all_scenes() {
        for index in 0..crate::scene_runtime::SCENE_COUNT as u8 {
            let scene = SceneId::from_index(index);
            for cutscene in [false, true] {
                for ordinary in [false, true] {
                    let enabled = available_buttons(scene, cutscene, ordinary);
                    assert_eq!(enabled & LOOK_AND_NUT != 0, ordinary && scene.follow_camera() && scene != SceneId::DekuBoss);
                    for item in 0u8..=255 {
                        let bit = 1u8.checked_shl(u32::from(item)).unwrap_or(0);
                        let allowed = matches!(item, c_items::STICK | c_items::NUT | c_items::SLINGSHOT | c_items::OCARINA_FAIRY)
                            && (ordinary || item == c_items::STICK)
                            && (cutscene || c_items::c_enabled(scene.restrictions(), item));
                        assert_eq!(enabled & ITEM_BITS & bit != 0, allowed);
                    }
                }
            }
            for item in [c_items::STICK, c_items::SLINGSHOT, c_items::NUT, c_items::OCARINA_FAIRY] {
                let (mut link, pose) = link();
                let mut held = HeldItems::new();
                held.scene = scene;
                let mut save = armed(3);
                save.inventory.ammo[0] = 2;
                save.equipment.button_items[1] = item;
                let mut press = PadState::NONE;
                press.buttons = ButtonState::from_bits(button::TRIANGLE);
                tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
                let on = c_items::c_enabled(scene.restrictions(), item);
                assert_eq!(held.stick.out, item == c_items::STICK && on);
                assert_eq!(held.aim.active, item == c_items::SLINGSHOT && on);
                assert_eq!(held.ocarina, item == c_items::OCARINA_FAIRY && on);
                assert_eq!(held.nut.throw.is_some(), item == c_items::NUT && on &&
                    scene.follow_camera() && scene != SceneId::DekuBoss);
            }
        }
    }

    #[test]
    fn final_look_point_matches_both_camera_paths_for_every_yaw() {
        let (mut link, pose) = link();
        link.pos = [(-1364 << 8) + 83, (280 << 8) - 1, (1364 << 8) - 111];
        let mut held = HeldItems::new();
        held.scene = SceneId::DekuTree;
        let mut save = armed(0);
        for button in [LOOK, 2] {
            for pitch in [-0x3e80, -8193, -1, 0, 1, 8193, 0x3e80] {
                let (cp, sp) = (nf::cos_q15(pitch), nf::sin_q15(pitch));
                for yaw in i16::MIN..=i16::MAX {
                    held.aim = Aim { locked: false, active:true, button, yaw, pitch, cooldown:0, phase:HELD, timer:0, nocked:false };
                    tick(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save, &mut link, &pose,
                         true, None, &mut [0; 16]);
                    let (sy, cy) = (nf::sin_q15(yaw), nf::cos_q15(yaw));
                    // Original two-write formulation as a bit-exact oracle.
                    let mut eye = [link.pos[0], link.pos[1] + (40 << 8), link.pos[2]];
                    let mut target = [
                        eye[0] + ((((sy * cp) >> 15) * 100) >> 7),
                        eye[1] + ((sp * 100) >> 7),
                        eye[2] + ((((cy * cp) >> 15) * 100) >> 7),
                    ];
                    if button != LOOK {
                        // The Slingshot's camera (CAM_MODE_AIM_CHILD, `Camera_Subj3` with sSetNormal0ModeAimChildData): the point looked at is
                        // the focus (his head) moved by atOffset (-0.9, -6.3, -3.0) in the view's frame, and the eye 14 units behind it along the
                        // view (eyeDist), so the shoulder and the Slingshot sit low in the picture. Q8; cp, sp, sy, cy Q15.
                        let (ay, az, ax) = (-1613, -768, -230);
                        let (y, back) = ((ay * cp - az * sp) >> 15, (ay * sp + az * cp) >> 15);
                        let at = [
                            eye[0] - ((back * sy + ax * cy) >> 15),
                            eye[1] + y,
                            eye[2] - ((back * cy - ax * sy) >> 15),
                        ];
                        let horiz = (3584 * cp) >> 15;
                        eye = [at[0] - ((horiz * sy) >> 15), at[1] - ((3584 * sp) >> 15), at[2] - ((horiz * cy) >> 15)];
                        target = [
                            eye[0] + ((((sy * cp) >> 15) * 100) >> 7),
                            eye[1] + ((sp * 100) >> 7),
                            eye[2] + ((((cy * cp) >> 15) * 100) >> 7),
                        ];
                    }
                    assert_eq!((held.eye, held.at), (eye, target), "button {button} pitch {pitch} yaw {yaw}");
                }
            }
        }
    }

    /// Player_FinishItemChange: the item put away sounds first (a sword NA_SE_IT_SWORD_PUTAWAY), then the one taken out (a stick
    /// NA_SE_PL_CHANGE_ARMS). A stick already in the hand is used, not taken out again.
    #[test]
    fn taking_the_stick_out_sounds_the_hand_change_and_the_sheath() {
        for (drawn, want) in [(false, vec![SFX_CHANGE_ARMS]), (true, vec![SFX_SWORD_PUTAWAY, SFX_CHANGE_ARMS])] {
            let (mut link, pose) = link();
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = save::SaveContext::new_game();
            save.inventory.items[0] = c_items::STICK;
            save.inventory.ammo[0] = 2;
            save.equipment.button_items[3] = c_items::STICK;
            let mut sword = crate::sword::Sword::new();
            sword.in_hand = drawn;
            let mut press = PadState::NONE;
            press.buttons = ButtonState::from_bits(button::L2);
            crate::sfx::take_requests();
            update_items(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, &mut sword, None, &mut [0; 16]);
            assert!(held.stick.out && !sword.in_hand);
            assert_eq!(crate::sfx::take_requests(), want);
            update_items(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, &mut sword, None, &mut [0; 16]);
            assert!(!crate::sfx::take_requests().contains(&SFX_CHANGE_ARMS));
        }
    }

    /// While `Player_UpperAction_ChangeHeldItem` runs, `Player_TryActionHandlerList` skips every handler, so B with the sword still
    /// in the hand (the change frame not reached) starts no swing and the change goes on: the stick is in the hand on the third
    /// update whether or not B was pressed on the first two.
    #[test]
    fn a_b_press_before_the_change_frame_neither_swings_nor_stops_the_change() {
        let stick = |change, out| { let mut s = player_items::Stick::new(); s.change = change; s.out = out; s };
        let buttons = [c_items::NONE, c_items::NONE, c_items::NONE, c_items::STICK];
        assert!(melee_press(button::SQUARE, &buttons, &stick(0, false), true));
        assert!(!melee_press(button::SQUARE, &buttons, &stick(1, false), true));
        // Past the change frame the stick is the held item: B asks for the sword again (`Player_UseItem` starts a new change).
        assert!(melee_press(button::SQUARE, &buttons, &stick(1, true), true));
        // From empty hands B is a new item: the change to the sword replaces the one to the stick.
        assert!(melee_press(button::SQUARE, &buttons, &stick(2, false), true));
    }

    /// With the clip bank the change plays as `Player_UpperAction_ChangeHeldItem` has it: `fighter2long` from the sword (3.6 frames a
    /// tick, the stick in the hand as frame 8 is crossed, the third update), `long2free` reversed from empty hands (frame 6, the
    /// fourth), each six updates long; the put-away is `long2free` at 1.8 (frame 7, the fourth; eleven updates).
    #[test]
    fn the_stick_changes_hands_on_the_change_frame_of_its_clip() {
        let Ok(path) = std::env::var("OOT_CLIP_BANK") else { return; };
        let clips: &'static [u8] = Box::leak(std::fs::read(path).unwrap().into_boxed_slice());
        for (drawn, at, want) in [(false, 3, vec![SFX_CHANGE_ARMS]), (true, 2, vec![SFX_SWORD_PUTAWAY, SFX_CHANGE_ARMS])] {
            let (mut link, pose) = link();
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = save::SaveContext::new_game();
            save.inventory.items[0] = c_items::STICK;
            save.inventory.ammo[0] = 2;
            save.equipment.button_items[3] = c_items::STICK;
            let mut sword = crate::sword::Sword::new();
            sword.moves = skeleton::Skm::new(clips);
            assert_eq!(sword.moves.as_ref().map(|m| m.num_anims), Some(crate::sword::CLIP_BANK_ANIMS));
            sword.in_hand = drawn;
            if drawn { sword.phase = crate::sword::Phase::Held; }
            let mut press = PadState::NONE;
            press.buttons = ButtonState::from_bits(button::L2);
            crate::sfx::take_requests();
            for t in 0..6 {
                let before = if t == 0 { PadState::NONE.buttons } else { press.buttons };
                update_items(&mut held, &press, &before, &mut save, &mut link, &pose, true, &mut sword, None, &mut [0; 16]);
                assert_eq!(held.stick.out, t >= at, "update {t}");
                assert_eq!(sword.in_hand, drawn && t < at, "update {t}");
                assert_eq!(crate::sfx::take_requests(), if t == at { want.clone() } else { vec![] }, "update {t}");
                // Link stands in the wait clip: the whole joint table is the change clip's until it ends.
                assert_eq!(link.focus_state().upper_live, if t < 5 { 2 } else { 0 }, "update {t}");
            }
            assert_eq!(held.stick.change, 0);
            held.stick.begin_putaway();
            for t in 0..11 {
                update_items(&mut held, &PadState::NONE, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, &mut sword, None, &mut [0; 16]);
                assert_eq!(held.stick.out, t < 3, "put-away update {t}");
                assert_eq!(link.focus_state().upper_live, if t < 10 { 2 } else { 0 }, "put-away update {t}");
            }
        }
    }

    #[test]
    fn raising_an_empty_slingshot_consumes_a_simultaneous_first_person_press() {
        for presses in [button::L2, button::L2 | button::R2] {
            let (mut link, pose) = link();
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = armed(0);
            save.equipment.button_items[3] = c_items::SLINGSHOT;
            save.inventory.ammo[6] = 0;
            let mut press = PadState::NONE;
            press.buttons = ButtonState::from_bits(presses);
            crate::sfx::take_requests();
            tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
            assert!(held.aim.active);
            assert_eq!(held.aim.button, 2);
            assert_eq!(crate::sfx::take_requests(), vec![SFX_CHANGE_ARMS, SFX_ZOOM_UP]);
        }
    }

    #[test]
    fn manual_aim_accepts_a_nut_before_releasing_the_seed() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        held.scene = SceneId::Kokiri;
        let mut save = armed(3);
        save.equipment.button_items[2] = c_items::SLINGSHOT;
        save.inventory.ammo[6] = 30;
        let mut press = PadState::NONE;
        let mut prev = press.buttons;
        for _ in 0..17 {
            press.buttons = ButtonState::from_bits(button::CIRCLE);
            tick(&mut held, &press, &prev, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
            prev = press.buttons;
        }
        assert!(held.aim.first_person() && held.aim.nocked);
        press.buttons = ButtonState::from_bits(button::TRIANGLE);
        tick(&mut held, &press, &prev, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
        assert!(held.nut.throw.is_some());
        assert!(!held.aim.active);
        assert_eq!(save.inventory.ammo[6], 30);
    }

    #[test]
    fn restricted_c_items_obey_the_scene_before_changing_hands() {
        for scene in [SceneId::LinkHome, SceneId::KokiriShop, SceneId::KnowItAllHouse,
                      SceneId::TwinsHouse, SceneId::MidoHouse, SceneId::SariaHouse] {
            for item in [c_items::STICK, c_items::SLINGSHOT, c_items::NUT, c_items::OCARINA_FAIRY] {
                let (mut link, pose) = link();
                let mut held = HeldItems::new();
                held.scene = scene;
                let mut save = armed(0);
                save.inventory.ammo[0] = 2;
                save.equipment.button_items[1] = item;
                let mut press = PadState::NONE;
                press.buttons = ButtonState::from_bits(button::TRIANGLE);
                crate::sfx::take_requests();
                tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
                assert!(!held.stick.out && !held.aim.active && held.nut.throw.is_none(), "{scene:?} item {item}");
                assert_eq!(held.ocarina, item == c_items::OCARINA_FAIRY);
                assert!(crate::sfx::take_requests().is_empty());
                assert_eq!(save.equipment.button_items[1], item);
            }
        }
    }

    #[test]
    fn restricted_c_items_keep_the_button_priority_and_cutscene_exception() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        held.scene = SceneId::KokiriShop;
        let mut save = armed(3);
        save.inventory.ammo[0] = 2;
        save.equipment.button_items[1] = c_items::STICK;
        save.equipment.button_items[2] = c_items::OCARINA_FAIRY;
        let mut press = PadState::NONE;
        press.buttons = ButtonState::from_bits(button::TRIANGLE | button::CIRCLE);
        tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
        assert!(!held.ocarina && !held.stick.out);
        held.cutscene_layer = true;
        tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
        assert!(!held.ocarina && held.stick.out);
    }

    #[test]
    fn restricted_c_items_disable_ocarina_in_lair_but_not_field() {
        for scene in [SceneId::DekuBoss, SceneId::Kokiri, SceneId::HyruleField] {
            let (mut link, pose) = link();
            let mut held = HeldItems::new();
            held.scene = scene;
            let mut save = armed(3);
            save.equipment.button_items[3] = c_items::OCARINA_FAIRY;
            let mut press = PadState::NONE;
            press.buttons = ButtonState::from_bits(button::L2);
            tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut [0; 16]);
            assert_eq!(held.ocarina, scene != SceneId::DekuBoss);
            assert_eq!(c_items::enabled(scene.restrictions(), &save.equipment.button_items) & 8 != 0, held.ocarina);
        }
    }

    #[test]
    fn lift_clip_c_buttons_respect_pickup_and_tug_before_attachment() {
        use crate::lift_math::phase::*;
        for (phase, attached) in [(LIFT, false), (LIFT, true), (TUG, false), (TUG_WAIT, false)] {
            let (mut player, pose) = link();
            player.action = player::Action::Cutscene;
            player.carrying = crate::lift_math::carrying(phase, attached);
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = armed(3);
            let mut press = PadState::NONE;
            press.buttons = ButtonState::from_bits(button::TRIANGLE);
            tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut player, &pose, true, None, &mut [0; 16]);
            assert!(held.nut.throw.is_none(), "phase {phase}, attached {attached}");
        }
        assert!(crate::lift_math::carrying(THROW, true));
        assert!(!crate::lift_math::carrying(THROW, false));
        assert!(!crate::lift_math::carrying(TUG_END, false));
    }

    #[test]
    fn lift_clip_c_up_does_not_start_look_or_play_a_rejection() {
        for carrying in [false, true] {
            let (mut player, pose) = link();
            player.action = player::Action::Cutscene;
            player.carrying = carrying;
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = armed(3);
            let mut press = PadState::NONE;
            press.buttons = ButtonState::from_bits(button::R2);
            let mut state = [0; 16];
            crate::sfx::take_requests();
            tick(&mut held, &press, &PadState::NONE.buttons, &mut save, &mut player, &pose, true, None, &mut state);
            assert_eq!((state[8], state[15]), (0, 0));
            assert!(crate::sfx::take_requests().is_empty());
        }
    }

    #[test]
    fn carrying_actor_c_up_errors_once_without_a_hint_and_looks_after_release() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        held.scene = SceneId::Kokiri;
        let mut save = armed(3);
        let mut pressed = PadState::NONE;
        pressed.buttons = ButtonState::from_bits(button::R2);
        let mut state = [0; 16];
        crate::sfx::take_requests();
        for (carry, hint, before, look, sound) in [
            (true, 0x140, 0, 0, None),
            (true, 0, 0, 0, Some(SFX_ERROR)),
            (true, 0, button::R2, 0, None),
            (false, 0, button::R2, 0, None),
            (false, 0, 0, 1, Some(SFX_ZOOM_UP)),
        ] {
            link.carrying = carry;
            link.navi_text = hint;
            tick(&mut held, &pressed, &ButtonState::from_bits(before), &mut save,
                 &mut link, &pose, true, None, &mut state);
            assert_eq!((state[8], state[15]), (look, look));
            assert_eq!(crate::sfx::take_requests(), sound.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn c_up_looks_around_afloat_but_not_deep_and_the_items_stay_off() {
        for (depth, keys, look, sound) in [
            (30, button::R2, 1, Some(SFX_ZOOM_UP)),
            (32, button::R2, 0, Some(SFX_ERROR)),
            (30, C_BUTTONS, 0, None),
        ] {
            let (mut link, pose) = link();
            link.set_afloat(depth << 8);
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = armed(3);
            let mut pressed = PadState::NONE;
            pressed.buttons = ButtonState::from_bits(keys);
            let mut state = [0; 16];
            crate::sfx::take_requests();
            tick(&mut held, &pressed, &PadState::NONE.buttons, &mut save, &mut link, &pose, true, None, &mut state);
            assert_eq!((state[8], state[15]), (look, look), "depth {depth}");
            assert_eq!(crate::sfx::take_requests(), sound.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn replacing_the_last_stick_button_stows_it_but_swapping_slots_preserves_it() {
        use crate::pause::{Age, Area, Input, Pause};
        for (swap, burn, spent) in [(true, 20, 0), (false, 20, 0), (false, 5, 0), (false, 4, 1)] {
            let (mut link, pose) = link();
            let mut held = HeldItems::new();
            held.scene = SceneId::Kokiri;
            let mut save = armed(3);
            save.inventory.items[0] = c_items::STICK;
            save.inventory.items[1] = c_items::NUT;
            save.inventory.ammo[0] = 2;
            let eq = &mut save.equipment;
            eq.button_items = [c_items::NONE; 4];
            c_items::assign(&mut eq.button_items, &mut eq.c_button_slots, 0, c_items::STICK);
            if swap { c_items::assign(&mut eq.button_items, &mut eq.c_button_slots, 1, c_items::NUT); }
            let idle = PadState::NONE;
            let mut press = idle;
            press.buttons = ButtonState::from_bits(button::TRIANGLE);
            let mut state = [0; 16];
            tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
            assert!(held.stick.out);
            held.stick.burn = burn;
            let mut pause = Pause::new();
            pause.open(Area::World);
            for _ in 0..17 { pause.update(Input::default(), &mut save, Age::Child); }
            pause.update(Input { stick_x: 80, ..Input::default() }, &mut save, Age::Child);
            pause.update(Input { c_press: 1, ..Input::default() }, &mut save, Age::Child);
            pause.update(Input { start: true, ..Input::default() }, &mut save, Age::Child);
            for _ in 0..16 { if pause.update(Input::default(), &mut save, Age::Child) { break; } }
            assert!(!pause.owns_input());
            assert_eq!(save.equipment.button_items[1], c_items::NUT);
            assert_eq!(c_items::button_of(&save.equipment.button_items, c_items::STICK), swap.then_some(1));
            // A fresh press on the first free update cannot both stow and use the replacement.
            for age in 1..=5 {
                let pad = if !swap && age == 1 { &press } else { &idle };
                tick(&mut held, pad, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
                assert_eq!(held.stick.out, swap || age < 4);
                assert!(held.nut.throw.is_none(), "unexpected nut at age {age}");
                assert_eq!(held.hits.burning_stick_tip().is_some(), swap || age < 4);
            }
            assert_eq!(held.piece, 0);
            assert_eq!(save.inventory.ammo[0], 2 - spent);
            assert_eq!(save.inventory.ammo[1], 3);
            if swap { assert_eq!(held.stick.burn, burn - 5); }
            tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
            assert_eq!(held.nut.throw, Some(0));
            assert_eq!(held.stick.out, swap);
        }
    }

    #[test]
    fn putting_the_stick_back_on_a_button_does_not_interrupt_a_hand_change() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        held.scene = SceneId::Kokiri;
        let mut save = armed(3);
        save.inventory.ammo[0] = 1;
        save.equipment.button_items = [c_items::NONE, c_items::STICK, c_items::NONE, c_items::NONE];
        let mut press = PadState::NONE;
        press.buttons = ButtonState::from_bits(button::TRIANGLE);
        let idle = PadState::NONE;
        let mut state = [0; 16];
        tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        save.equipment.button_items[1] = c_items::NUT;
        for _ in 0..5 {
            tick(&mut held, &idle, &idle.buttons, &mut save, &mut link, &pose, false, None, &mut state);
            assert!(held.stick.out && !held.stick.changing());
        }
        tick(&mut held, &idle, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(held.stick.changing());
        save.equipment.button_items[3] = c_items::STICK;
        for age in 2..=4 {
            let pad = if age == 3 { &press } else { &idle };
            tick(&mut held, pad, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
            assert_eq!(held.stick.out, age < 4);
            assert!(held.nut.throw.is_none());
        }
        assert_eq!(save.inventory.ammo[0], 1);
    }

    #[test]
    fn melee_owner_follows_the_first_fresh_item_button_even_when_empty() {
        let order = [button::SQUARE, button::TRIANGLE, button::CIRCLE, button::L2];
        for mask in 0..16 {
            let mut edges = button::CROSS | button::R1;
            for (i, key) in order.iter().enumerate() { if mask & (1 << i) != 0 { edges |= key; } }
            let first = order.iter().position(|key| edges & key != 0);
            for slot in 0..4 {
                let mut buttons = [c_items::NONE; 4];
                if slot != 0 { buttons[slot] = c_items::STICK; }
                for equipped in [false, true] {
                    let mut stick = player_items::Stick::new();
                    for phase in 0..3 {
                        if phase == 1 { stick.equip(1); }
                        if phase == 2 { stick.begin_putaway(); }
                        let expected = match first {
                            Some(0) => equipped && phase != 2,
                            Some(which) => phase == 1 && which == slot,
                            None => false,
                        };
                        assert_eq!(melee_press(edges, &buttons, &stick, equipped), expected);
                    }
                }
            }
        }
    }

    #[cfg(feature = "onepointcam")]
    #[test]
    fn onepoint_camera_owns_item_edges_without_extending_the_flame() {
        use crate::{followcam::FollowCam, onepoint, talk_camera};
        for (cs, halts) in [(3020, true), (3010, false)] {
            let (mut p, pose) = link();
            let mut cam = FollowCam::new([0; 3], 0);
            let mut held = HeldItems::new();
            held.scene = SceneId::DekuTree;
            let mut save = armed(0);
            save.equipment.button_items[1] = c_items::STICK;
            save.inventory.ammo[0] = 2;
            let mut state = [0; 16];
            let off = PadState::NONE;
            let on = PadState { buttons: ButtonState::from_bits(button::TRIANGLE), ..off };
            onepoint::request(onepoint::Request {
                alternate_chime: false, cs, timer: 40, cat: 1, pos: [100, 0, 100], rot: [0; 3], face: None,
            });
            for age in 0..40 {
                let free = cam.item_buttons_active();
                if age == 1 {
                    assert_eq!(cam.onepoint_halts(), halts);
                    assert!(held.stick.equip(2));
                    held.stick.burn = 60;
                }
                let edges = if free { button_edges(on.buttons, off.buttons) } else { 0 };
                assert!(!melee_press(edges, &save.equipment.button_items, &held.stick, false));
                tick(&mut held, &on, &off.buttons, &mut save, &mut p, &pose, free, None, &mut state);
                assert_eq!(held.stick.out, age != 0, "shot {cs}, update {age}");
                if age != 0 { assert_eq!(held.stick.burn, 60 - age); }
                cam.update([0; 3], 0, None, false, None, 0);
                if age >= 29 {
                    assert_eq!(cam.interface.letterbox < talk_camera::LETTERBOX_LARGE, age == 39);
                }
            }
            assert!(cam.onepoint.is_none());
            assert!(cam.item_buttons_active());
            assert!(!melee_press(button_edges(on.buttons, on.buttons), &save.equipment.button_items, &held.stick, false));
            assert!(melee_press(button_edges(on.buttons, off.buttons), &save.equipment.button_items, &held.stick, false));
        }
    }

    #[test]
    fn stick_repress_does_not_stow_the_lit_weapon_or_reset_its_timer() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        held.scene = SceneId::Kokiri;
        let mut save = armed(0);
        save.equipment.button_items = [c_items::NONE, c_items::STICK, c_items::NONE, c_items::NONE];
        save.inventory.ammo[0] = 2;
        let idle = PadState::NONE;
        let mut press = idle;
        press.buttons = ButtonState::from_bits(button::TRIANGLE);
        let mut state = [0; 16];
        tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(held.stick.out);
        held.stick.burn = 42;
        tick(&mut held, &idle, &press.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        // Even if melee was blocked, C-left must not put the stick away.
        tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(held.stick.out);
        assert_eq!((held.stick.burn, save.inventory.ammo[0]), (40, 2));
        link.a_idle = player::AIdle::PutAway;
        tick(&mut held, &idle, &press.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(held.stick.changing());
        for age in 1..=4 {
            tick(&mut held, &idle, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
            assert_eq!(held.stick.out, age < 4);
        }
        assert!(!held.stick.out);
        assert_eq!(save.inventory.ammo[0], 2);
    }

    #[test]
    fn manual_stick_putaway_burns_before_the_fourth_upper_update() {
        for burn in [0, 1, 4, 5, 6, 40] {
            let (mut p, pose) = link();
            let mut save = armed(0);
            save.equipment.button_items[1] = c_items::STICK;
            save.inventory.ammo[0] = 2;
            let mut held = HeldItems::new();
            held.scene = SceneId::DekuTree;
            assert!(held.stick.equip(2));
            held.stick.burn = burn;
            let mut prev = PadState::NONE;
            for age in 0..=6 {
                if age == 0 || age == 2 && held.stick.out { p.a_idle = player::AIdle::PutAway; }
                let mut pad = PadState::NONE;
                if (age == 1 || age == 3) && held.stick.out { pad.buttons = ButtonState::from_bits(button::TRIANGLE); }
                let edges = button_edges(pad.buttons, prev.buttons);
                assert!(!melee_press(edges, &save.equipment.button_items, &held.stick, true));
                tick(&mut held, &pad, &prev.buttons, &mut save, &mut p, &pose, true, None, &mut [0; 16]);
                prev = pad;
                let spent = burn != 0 && burn <= 5 && age + 1 >= burn;
                // Spent reduces ammo immediately but leaves the zero-length
                // model until the next update, unless the hands just changed.
                let out = age < 4 && (burn == 0 || age < burn);
                assert_eq!(held.stick.out, out, "age={age} burn={burn}");
                if out && spent { assert_eq!(held.stick.length, 0); }
                assert!(p.a_idle == player::AIdle::None);
                assert_eq!(save.inventory.ammo[0], 2 - i8::from(spent));
                assert_eq!(held.piece, 0);
            }
        }
    }

    #[test]
    fn exhausted_stick_errs_once_on_a_fresh_enabled_press() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        held.scene = SceneId::Kokiri;
        let mut save = armed(0);
        save.equipment.button_items[1] = c_items::STICK;
        save.inventory.items[0] = c_items::STICK;
        save.inventory.ammo[0] = 1;
        let idle = PadState::NONE;
        let mut press = idle;
        press.buttons = ButtonState::from_bits(button::TRIANGLE);
        let mut state = [0; 16];
        crate::sfx::take_requests();
        tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(held.stick.out);
        held.stick.burn = 1;
        tick(&mut held, &idle, &press.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        tick(&mut held, &idle, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert_eq!(save.inventory.ammo[0], 0);
        assert!(!held.stick.out);
        assert_eq!(save.equipment.button_items[1], c_items::STICK);
        // Only the take-out sounded (Player_FinishItemChange); the burn-out is silent here.
        assert_eq!(crate::sfx::take_requests(), vec![SFX_CHANGE_ARMS]);
        tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert_eq!(crate::sfx::take_requests(), vec![SFX_ERROR]);
        tick(&mut held, &press, &press.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        held.scene = SceneId::KokiriShop;
        tick(&mut held, &press, &idle.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(crate::sfx::take_requests().is_empty());
        assert!(!held.stick.out);
        assert_eq!(save.inventory.ammo[0], 0);
    }

    #[test]
    fn with_no_nuts_left_the_button_errs_and_indoors_it_does_nothing() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        let pad = PadState { buttons: ButtonState::from_bits(0), mode: psx_pad::PadMode::Digital, sticks: psx_pad::AnalogSticks::CENTERED, id_low: 0x41, negcon: None };
        let mut pressed = pad;
        pressed.buttons = ButtonState::from_bits(button::TRIANGLE);
        let mut state = [0; 16];
        crate::sfx::take_requests();
        let mut save = armed(0);
        held.scene = SceneId::Kokiri;
        tick(&mut held, &pressed, &pad.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert_eq!(crate::sfx::take_requests(), vec![SFX_ERROR]);
        assert!(held.nut.throw.is_none());
        let mut save = armed(3);
        held.scene = SceneId::LinkHome;
        tick(&mut held, &pressed, &pad.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(held.nut.throw.is_none() && crate::sfx::take_requests().is_empty(), "func_8083C61C refuses an indoor room");
        held.scene = SceneId::Kokiri;
        tick(&mut held, &pressed, &pad.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert_eq!(held.nut.throw, Some(0));
    }

    #[test]
    fn first_person_opens_with_z_held_and_only_an_enemy_lock_stops_it() {
        let (mut link, pose) = link();
        let mut held = HeldItems::new();
        held.scene = SceneId::Kokiri;
        let mut save = armed(0);
        let mut state = [0; 16];
        let z = PadState { buttons: ButtonState::from_bits(button::L1), mode: psx_pad::PadMode::Digital, sticks: psx_pad::AnalogSticks::CENTERED, id_low: 0x41, negcon: None };
        let mut press = z;
        press.buttons = ButtonState::from_bits(button::L1 | button::R2);
        crate::sfx::take_requests();
        tick(&mut held, &press, &z.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(held.aim.active && held.aim.button == LOOK, "Z held, nothing to target");
        assert_eq!(crate::sfx::take_requests(), vec![SFX_ZOOM_UP]);
        for _ in 0..3 {
            tick(&mut held, &z, &z.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        }
        assert!(held.aim.active, "parallel targeting leaves the view alone");
        // Player_Action_8084B1D8: an actor locked on puts it away, with the zoom's sound.
        let focus = link.focus_state_mut();
        (focus.active, focus.head_active, focus.was_hostile) = (true, true, true);
        focus.action = player::focus::FocusAction::Idle;
        tick(&mut held, &z, &z.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(!held.aim.active);
        assert_eq!(crate::sfx::take_requests(), vec![SFX_ZOOM_UP]);
        tick(&mut held, &press, &z.buttons, &mut save, &mut link, &pose, true, None, &mut state);
        assert!(!held.aim.active && crate::sfx::take_requests().is_empty(), "an enemy is locked on");
    }
}
