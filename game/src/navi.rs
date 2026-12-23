//! Navi in gameplay (`EnElf`, `FAIRY_NAVI`): the follow states of `z_en_elf.c`.
//!
//! * **Follow** (state 0 of `func_80A01C38`): she steers toward a point 12 units
//!   above Link's head (or above the actor the attention system hovers her over)
//!   plus a slow orbit offset (a 20-unit circle every 128 ticks, a 5-unit bob every
//!   64), with the velocity law of `func_80A03148`: the target velocity is a fifth
//!   of the way, capped, and the velocity steps toward it by 5 units a tick
//!   (vertically half the gap, at most 20, in steps of 32). More than 100 units
//!   behind she dashes with the higher cap until she is within 30 (`fairyFlags & 2`).
//! * **ToHat** (state 7): after 100 ticks with nothing to hover over she flies into
//!   Link's hat (`func_80A02C98`, the rate rising from 0 to 1 over 30 ticks), her
//!   glow shrinking over the last 25 units, and is hidden once within 7 (**InHat**,
//!   state 8) until the attention system has a target again.
//! * Colours: the attention colours of what she hovers over (`sAttentionColors`),
//!   blended in once she is within 50 units of it.
//! * `naviTimer` (`z_en_elf.c` `func_80A053F0`): between 600 and 3000 ticks of play, with no lock-on, the scene's quest hint is
//!   `player->naviTextId`: the C-up cue shows and C-up opens it (the C-up call, at the end of this file).
//!
//! * A with nothing else to do sends her into the hat or out of it again, in a widening spiral of one entry tick and a 42-tick countdown (state 11).
//!
//! Mode 3 handles conversation. The player fairy leaves dispersed sparks when dashing and flying to or from the hat.

use crate::fixed::{self, ONE};

/// `1500.0 * scale.y` (scale 0.008): how far above the hover point she sits.
const HOVER_LIFT: i32 = 12;
/// Orbit radius and bob amplitude (`unk_2B8`, `unk_2B4`) and their angle steps
/// per tick (`unk_2B0`, `unk_2AE`).
const ORBIT_R: i32 = 20;
const BOB_A: i32 = 5;
const ORBIT_STEP: u16 = 0x200;
const BOB_STEP: u16 = 0x400;
/// The speed caps (`unk_2A0 + 30`, the middle of 3..10 where the game draws a random
/// value every 32 ticks; 20 + 30 when dashing or hovering over an actor).
const CAP: i32 = 6 + 30;
const DASH_CAP: i32 = 20 + 30;
/// Ticks of idling (`unk_2C0`) before she goes into the hat.
const IDLE_TICKS: i32 = 100;
/// State 11 moves once on entry and again at each countdown value 41..=0.
const SPIRAL_TICKS: u8 = 1 + 42;
/// `NA_SE_EV_FAIRY_DASH`, `NA_SE_EV_NAVY_VANISH`.
const SFX_DASH: u16 = 0x281B;
const SFX_VANISH: u16 = 0x285F;
/// `naviTimer` window in which she has something to say.
const CALL_FROM: u32 = 600;
const CALL_TO: u32 = 3000;
const CALL_WRAP: u32 = 25800;

/// `Attention` colours (`sAttentionColors`): `(inner, outer)`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// `ACTORCAT_NPC`: villagers.
    Npc,
    /// `ACTORCAT_PROP`: signs, the Gossip Stone.
    Prop,
    /// ACTORCAT_ENEMY or ACTORCAT_BOSS.
    Enemy,
}

/// What the attention system has her hover over: the actor's focus position (units).
#[derive(Clone, Copy)]
pub struct Target {
    pub pos: [i32; 3],
    pub kind: TargetKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Follow,
    ToHat,
    InHat,
}

const PLAYER_COLORS: ([i32; 3], [i32; 3]) = ([255, 255, 255], [0, 0, 255]);
const NPC_COLORS: ([i32; 3], [i32; 3]) = ([150, 150, 255], [150, 150, 255]);
const ENEMY_COLORS: ([i32; 3], [i32; 3]) = ([255, 255, 0], [200, 155, 0]);
const PROP_COLORS: ([i32; 3], [i32; 3]) = ([0, 255, 0], [0, 255, 0]);

pub struct Navi {
    /// World position, Q8 units.
    pos: [i32; 3],
    vel: [i32; 3],
    orbit: u16,
    bob: u16,
    dash: bool,
    state: State,
    /// `unk_2C0` while following; `unk_2AE` while flying to the hat.
    idle: i32,
    hat_ticks: i32,
    /// State 11: ticks left of the spiral out of the hat.
    spiral: u8,
    /// Glow scale relative to full (Q12), < 1 on the way into the hat.
    scale: i32,
    inner: [i32; 3],
    outer: [i32; 3],
    /// The colour transition (`func_80A04414`): the hover target kind it runs for (0 none, 1 villager, 2 prop), whether she has
    /// come within 50 units of the hover point since it changed (`unk_2C6`), and the quarter steps left (`unk_29C`).
    color_for: u8,
    color_latched: bool,
    color_steps: u8,
    /// `timer`: ticks since she appeared; drives the glow pulse.
    pub timer: u32,
    /// Extra wing frames accumulated while hovering over non-NPC targets.
    wing_extra: u32,
    /// `naviTimer`: ticks of play; `player->naviTextId` (0: no hint); `fairyFlags & 0x80` (she gave the hint: the timer stops wrapping).
    play_ticks: u32, text_id: u16, gave_hint: bool, /* the text is an Elf_Msg spot's forced one; the switch flag of the spot that set it (`elfMsg`, 0x3F none) */ forced: bool, elf_flag: u8, /* `unk_2A4`, Q12: how far the talk has dimmed the scene */ dark: i32, /* while Link talks to her: the point by his face (Q8) and his yaw */ talk_goal: Option<([i32; 3], i16)>,
    /// `interfaceCtx->naviCalling`: the C-up cue was asked for (`PLAYER_STATE2_21`) on the last tick that set it.
    calling: bool,
}

impl Navi {
    #[inline(always)]
    pub fn update_shop_pivot(&mut self, eye: [i32; 3]) {
        self.camera_orbit(eye.map(|v| v << 8));
    }

    /// EnElf mode 12. PLAYER_STATE1_10 during item get and the shop
    /// browsing pivot share the five-unit orbit around the camera eye (Q8).
    #[inline(never)]
    #[optimize(size)]
    pub fn camera_orbit(&mut self, eye: [i32; 3]) {
        self.timer = self.timer.wrapping_add(1);
        #[cfg(target_arch="mips")] advance_trail(false);
        // naviTimer counts in `select_hint`.
        self.state = State::Follow;
        self.idle = IDLE_TICKS;
        self.spiral = 0;
        // 2000 * actor.scale.y, at full size 16 units. Q12 of full
        // scale directly equals this displacement in Q8 world units.
        let [x, y, z] = self.offset(10, 1, 0);
        self.steer([eye[0] + x, eye[1] - self.scale + y, eye[2] + z], DASH_CAP);
        self.scale = grow(self.scale);
    }

    #[inline(never)]
    #[optimize(size)]
    fn offset(&mut self, diameter: i32, amplitude: i32, shift: u32) -> [i32; 3] {
        let ox = (fixed::sin(self.orbit as i16) * diameter) >> 5;
        let oz = (fixed::cos(self.orbit as i16) * diameter) >> 5;
        let oy = (fixed::sin(self.bob as i16) * amplitude) >> 4;
        self.orbit = self.orbit.wrapping_add(ORBIT_STEP << shift);
        self.bob = self.bob.wrapping_add(BOB_STEP << shift);
        [ox, oy, oz]
    }

    /// func_80A03148 with rates 0.2 in XZ and 0.5 in Y.
    #[inline(never)]
    #[optimize(size)]
    fn steer(&mut self, goal: [i32; 3], cap: i32) -> i32 {
        let gx = (goal[0] - self.pos[0]) / 5;
        let gz = (goal[2] - self.pos[2]) / 5;
        let speed = fixed::hypot(gx >> 4, gz >> 4);
        let cap = cap << 4;
        let (tx, tz) = if speed > cap {
            let (c, s) = (cap, speed);
            ((((gx >> 4) * c) / s) << 4, (((gz >> 4) * c) / s) << 4)
        } else { (gx, gz) };
        let ty = fixed::clamp((goal[1] - self.pos[1]) / 2, -20 << 8, 20 << 8);
        self.fly([tx, ty, tz], 5 << 8);
        speed.min(cap)
    }

    /// Navi appears at Link's hover point.
    pub fn new(head: [i32; 3]) -> Navi {
        #[cfg(target_arch="mips")] { advance_trail(true); step_glints(true); }
        Navi {
            pos: [head[0] << 8, (head[1] + HOVER_LIFT) << 8, head[2] << 8],
            vel: [0; 3],
            orbit: 0,
            bob: 0,
            dash: false,
            state: State::Follow,
            idle: IDLE_TICKS,
            hat_ticks: 0,
            spiral: 0,
            scale: ONE,
            inner: PLAYER_COLORS.0,
            outer: PLAYER_COLORS.1,
            color_for: 0,
            color_latched: true,
            color_steps: 0,
            timer: 0,
            wing_extra: 0,
            play_ticks: 0, text_id: 0, gave_hint: false, forced: false, elf_flag: 0x3F, dark: 0, talk_goal: None, calling: false,
        }
    }

    /// World position in units.
    pub fn pos_units(&self) -> [i32; 3] {
        [self.pos[0] >> 8, self.pos[1] >> 8, self.pos[2] >> 8]
    }

    /// `PLAYER_STATE2_NAVI_ACTIVE` with no `naviHoverActor`: she is about Link for herself.
    #[inline(always)]
    pub fn out_for_link(&self) -> bool {
        self.state == State::Follow && self.color_for == 0
    }

    /// `Player_ActionHandler_Roll`: A with nothing else to do sends her into Link's hat, or out of it (`EnElf_Update`'s states 7 and 11).
    /// The sound she makes.
    #[inline(always)]
    pub fn toggle(&mut self) -> u16 {
        match self.state {
            State::Follow => {
                self.idle = 0;
                0
            }
            State::InHat => {
                self.state = State::Follow;
                self.spiral = SPIRAL_TICKS;
                self.idle = IDLE_TICKS + i32::from(SPIRAL_TICKS);
                self.orbit = 0;
                if self.timer >= 20 { SFX_DASH } else { 0 }
            }
            State::ToHat => 0,
        }
    }

    pub fn wing_frame(&self) -> u32 { self.timer.wrapping_add(self.wing_extra) }

    /// Whether she is drawn at all (not inside the hat).
    pub fn visible(&self) -> bool {
        self.state != State::InHat && self.scale > 0
    }

    /// The `(inner, outer)` colours, 0..255.
    pub fn colors(&self) -> ((u8, u8, u8), (u8, u8, u8)) {
        let c = |v: [i32; 3]| (v[0] as u8, v[1] as u8, v[2] as u8);
        (c(self.inner), c(self.outer))
    }

    /// Has a hint to give (`naviTextId != 0`, `PLAYER_STATE2_21`): the C-up cue shows (`Interface_SetNaviCall`).
    pub fn calling(&self) -> bool {
        self.text_id != 0
    }

    /// One 20 Hz tick. `head` and `hat` are Link's head and hat positions (units),
    /// `target` what the attention system offers her.
    #[inline(never)]
    #[optimize(size)]
    pub fn update(&mut self, head: [i32; 3], hat: [i32; 3], target: Option<Target>) {
        self.timer = self.timer.wrapping_add(1);
        #[cfg(target_arch="mips")] advance_trail(false);
        // naviTimer counts in `select_hint`.
        if self.talk_goal.is_some() { return; }
        // func_80A0461C selects the hover mode before the movement step,
        // even when a new target interrupts entry into the hat.
        if target.is_some() {
            self.state = State::Follow;
            self.spiral = 0;
        }
        match self.state {
            State::Follow => {
                // State 11: round the hat, an eighth of a turn a tick at first, out to the hover's circle.
                if self.spiral > 0 {
                    self.spiral -= 1;
                    let left = i32::from(self.spiral);
                    // func_80A02E30 snaps XZ but keeps the displacement as
                    // velocity for the next follow tick. Y uses the ordinary
                    // actor update with a slower one-fifth approach.
                    let radius = (i32::from(SPIRAL_TICKS - 1) - left).min(ORBIT_R);
                    let [x, y, z] = self.offset(radius * 2, BOB_A, 0);
                    // The new speed takes effect on the next tick.
                    self.orbit = self.orbit.wrapping_add(if left < 31 { ((left + 1) * 0xF0) as u16 } else { 0x2000 - ORBIT_STEP });
                    let dy = (hat[1] << 8) + self.scale * 3 / 4 + y - self.pos[1];
                    self.fly([(hat[0] << 8) + x - self.pos[0], (dy / 5).clamp(-20 << 8, 20 << 8), (hat[2] << 8) + z - self.pos[2]], 0);
                    self.scale = grow(self.scale);
                    self.idle -= 1;
                    self.sparkle();
                } else {
                    self.follow(head, hat, target);
                }
            }
            State::ToHat => self.to_hat(hat),
            State::InHat => {
                self.pos = [hat[0] << 8, hat[1] << 8, hat[2] << 8];
                self.vel = [0; 3];
                self.scale = 0;
                self.orbit = self.orbit.wrapping_add(ORBIT_STEP);
                self.bob = self.bob.wrapping_add(0x1000);
            }
        }
    }

    /// One tick under a script's channel-8 cue `(position in units, action id)` (`EnElf` while `csCtx.actorCues[8]` is set): she
    /// flies to it with the hover its id picks, out of Link's hat (`func_80A0461C`), and play has her back from there after it.
    #[inline(never)]
    #[optimize(size)]
    pub fn cue(&mut self, cue: ([i32; 3], u16)) {
        self.timer = self.timer.wrapping_add(1);
        #[cfg(target_arch="mips")] advance_trail(false);
        self.state = State::Follow;
        self.idle = IDLE_TICKS;
        self.spiral = 0;
        self.scale = grow(self.scale);
        crate::navi_cs::chase_cue(&mut self.pos, &mut self.vel, [&mut self.orbit, &mut self.bob], cue);
    }

    // Actor_UpdatePos at 20 Hz, shared by the shop, following,
    // returning to the hat and talking.
    #[inline(never)]
    #[optimize(size)]
    fn fly(&mut self, goal: [i32; 3], step: i32) {
        for k in 0..3 {
            let limit = if k == 1 { 32 << 8 } else { step };
            if limit == 0 {
                self.vel[k] = goal[k];
                self.pos[k] += goal[k];
            } else {
                self.vel[k] += (goal[k] - self.vel[k]).clamp(-limit, limit);
                self.pos[k] += self.vel[k] * 3 / 2;
            }
        }
    }

    // Only the 7, 25, 30, 50 and 100 unit thresholds matter. Clip each
    // axis before squaring, including after a scene jump. 3 * (101 * 256)^2 fits i32.
    #[optimize(size)]
    fn distance_sq(&self, point: [i32; 3]) -> i32 {
        let mut sum = 0;
        for i in 0..3 {
            let d = ((point[i] << 8) - self.pos[i]).clamp(-(101 << 8), 101 << 8);
            sum += d * d;
        }
        sum
    }

    #[optimize(size)]
    fn follow(&mut self, head: [i32; 3], hat: [i32; 3], target: Option<Target>) {
        // EnElf mode 1 orbits non-NPC attention targets in 32 ticks
        // at radius 7.5. Link and villagers keep mode 0.
        let close = matches!(target, Some(Target {kind: TargetKind::Enemy | TargetKind::Prop, ..}));
        let diameter = if close { 15 } else { ORBIT_R * 2 };
        self.wing_extra = self.wing_extra.wrapping_add(u32::from(close));

        if target.is_some() {
            self.idle = IDLE_TICKS;
        } else if self.idle > 0 {
            self.idle -= 1;
        } else {
            self.state = State::ToHat;
            self.hat_ticks = 30;
            if self.timer > 20 { crate::sfx::play_if_held(SFX_VANISH); }
            return self.to_hat(hat);
        }

        let [ox, oy, oz] = self.offset(diameter, BOB_A, if close { 2 } else { 0 });
        let hover = target.map_or(head, |t| t.pos);
        let goal = [
            (hover[0] << 8) + ox,
            (hover[1] << 8) + self.scale * 3 / 4 + oy,
            (hover[2] << 8) + oz,
        ];
        // EnElf uses the hat, not the orbit centre, and takes the old
        // dash branch through the update that flips the flag.
        let fast = self.dash || target.is_some();
        if target.is_none() {
            let d = self.distance_sq(hat);
            if self.dash {
                if d < (30 << 8) * (30 << 8) { self.dash = false; }
            } else if d > (100 << 8) * (100 << 8) {
                self.dash = true;
                self.idle = IDLE_TICKS;
                if self.timer > 20 { crate::sfx::play_if_held(SFX_DASH); }
            }
        }

        let speed = self.steer(goal, if fast { DASH_CAP } else { CAP });
        if fast && (target.is_none() || speed >= 5 << 4) { self.sparkle(); }

        // Colours (`func_80A04414`): a new hover target restarts the transition; it waits until she has been within 50 units
        // of the hover point once (or there is no target), then reaches the target's colours in four steps (`unk_29C` 1 -> 0 by
        // 0.25, rate 0.25 / unk_29C, the last step exact), however far she drifts meanwhile.
        let ((ti, to), kind) = match target.map(|t| t.kind) {
            None => (PLAYER_COLORS, 0),
            Some(TargetKind::Npc) => (NPC_COLORS, 1),
            Some(TargetKind::Prop) => (PROP_COLORS, 2),
            Some(TargetKind::Enemy) => (ENEMY_COLORS, 3),
        };
        if kind != self.color_for {
            self.color_for = kind;
            self.color_latched = false;
            self.color_steps = 4;
        }
        if !self.color_latched {
            self.color_latched = target.is_none() || self.distance_sq(hover) < (50 << 8) * (50 << 8);
        } else if self.color_steps > 0 {
            self.color_steps -= 1;
            // unk_29C = steps / 4 after the step: rates 1/3, 1/2, 1, then exact.
            let n = i32::from(self.color_steps.max(1));
            for k in 0..3 {
                self.inner[k] += (ti[k] - self.inner[k]) / n;
                self.outer[k] += (to[k] - self.outer[k]) / n;
            }
        }
        self.scale = grow(self.scale);
    }

    /// `func_80A02C98` toward the hat, rate `1 - unk_2AE / 30`.
    #[optimize(size)]
    fn to_hat(&mut self, hat: [i32; 3]) {
        self.orbit = self.orbit.wrapping_add(ORBIT_STEP);
        self.bob = self.bob.wrapping_add(self.hat_ticks as u16);
        let before = self.distance_sq(hat);
        let rate = ONE - self.hat_ticks * ONE / 30;
        let mut goal_vel = [0i32; 3];
        for k in 0..3 {
            let d = ((hat[k] << 8) - self.pos[k]) >> 4;
            let v = fixed::mul(d, rate) << 4;
            goal_vel[k] = fixed::clamp(v, -20 << 8, 20 << 8);
        }
        self.fly(goal_vel, 3 << 7);
        self.sparkle();
        // Eligibility uses the previous distance. Fade uses the new one.
        if before < (7 << 8) * (7 << 8) {
            self.state = State::InHat;
            self.scale = 0;
            return;
        } else if before < (25 << 8) * (25 << 8) {
            let after = fixed::isqrt(self.distance_sq(hat));
            let x = ONE - (after - (5 << 8)) * 16 / 20;
            self.scale = (ONE - fixed::mul(x, x)).max(0);
        } else {
            self.scale = ONE;
        }
        if self.hat_ticks > 0 {
            self.hat_ticks -= 1;
        } else {
            // Not there in 30 ticks: back to hovering (`temp = 0`).
            self.state = State::Follow;
            self.idle = IDLE_TICKS;
            self.scale = ONE;
        }
    }

    /// The glow's size scale in Q12: `1 + 0.1 * sin(timer * 4096)`
    /// (`EnElf_OverrideLimbDraw`, limb 8), times the shrink on the way into the hat.
    pub fn pulse_q12(&self) -> i32 {
        let pulse = glow_pulse(self.timer << 12);
        fixed::mul(pulse, self.scale)
    }
}

// Navi's C-up call. Kept apart at the end of the file so no function above it moves: the profile that guides the guest link is
// keyed by source line.

/// Navi's quest hint file (`play->naviQuestHints`, `sNaviQuestHintFiles`): the scene header's `SCENE_CMD_SPECIAL_FILES` picks it
/// (`scene_runtime::SceneId::navi_hints`, the manifest's `navi_hints`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hints {
    /// No file: `QuestHint_GetNaviTextId` is 0.
    None,
    /// `gOverworldNaviQuestHints` (elf_message_field).
    Overworld,
    /// `gDungeonNaviQuestHints` (elf_message_ydan): only `QUEST_HINT_END(0x5F)`, so 0x15F, which `func_80A053F0` reads as no hint.
    Dungeon,
}

/// The talk handle of a C-up talk to Navi (`player->naviActor`): no actor slot has it.
pub const TALK_HANDLE: u16 = 0xFFFF;

/// `QuestHint_GetNaviTextId` with 0x15F (`QUEST_HINT_END(0x5F)`, nothing to say) read as 0, as `func_80A053F0` does.
/// The overworld script (`gOverworldNaviQuestHints`, the ROM's elf_message_field) opens with three CHECK commands on event flags
/// (ROM bytes 00054000 00094100 00124200): EVENTCHKINF_05 clear (the Deku Tree has not opened his mouth) 0x140, EVENTCHKINF_09 clear
/// (the Deku Tree not cleared) 0x141, EVENTCHKINF_RECEIVED_WEIRD_EGG (0x12) clear 0x142. Nothing in the port sets 0x12, so the script
/// never gets past its third command; a port that can set it must carry the rest of the script.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
pub fn quest_hint(hints: Hints, save: &crate::save::SaveContext) -> u16 {
    let flag = |f: u16| save.event_check(f).unwrap_or(false);
    match hints {
        Hints::Overworld if !flag(0x05) => 0x140,
        Hints::Overworld if !flag(0x09) => 0x141,
        Hints::Overworld => 0x142,
        Hints::Dungeon | Hints::None => 0,
    }
}

impl Navi {
    /// `func_80A053F0`, once a tick after her movement: with no lock-on (`player->focusActor == NULL`) and `naviTimer` in
    /// 600..=3000 the hint is `player->naviTextId` (else 0, as `Player_UpdateCommon` clears it every frame). Then `naviTimer` counts
    /// outside cutscene mode (`Play_InCsMode`: a talk is one): up to 25800, where it wraps to 0 unless she has given the hint.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    pub fn select_hint(&mut self, hints: Hints, save: &crate::save::SaveContext, focus: Option<(u16, u8)>, in_cs: bool) {
        let was = self.text_id;
        // The forest meadow has En_Karebaba. Its naviEnemyId is 9. Inside
        // the Tree, elf_spots handles the same actor plus forced hints.
        self.text_id = if hints == Hints::Overworld && focus == Some((crate::karebaba::ACTOR_ID, 0)) && !in_cs {
            0x609
        } else if hints == Hints::Dungeon && !in_cs && focus.is_some() {
            // Boss_Goma uses NAVI_ENEMY_GOHMA. The lair has no Elf_Msg pass.
            match focus {
                Some((0x28, _)) => 0x601,
                Some((0x2b, form @ (2 | 3))) => 0x600 + u16::from(form),
                _ => 0,
            }
        } else if focus.is_none() && (CALL_FROM..=CALL_TO).contains(&self.play_ticks) {
            quest_hint(hints, save)
        } else {
            0
        };
        // Interface_SetNaviCall(0x1D) as the call starts with no lock-on, outside a cutscene: her "Hey!".
        #[cfg(target_arch = "mips")]
        if was == 0 && self.text_id != 0 && !in_cs {
            if focus.is_some() {
                crate::sfx::play_if_held(0x6843);
            } else {
                crate::sfx::play_id(crate::sfx::NA_SE_VO_NA_HELLO_2);
            }
        }
        #[cfg(not(target_arch = "mips"))]
        let _ = was;
        if in_cs {
        } else if self.play_ticks < CALL_WRAP {
            self.play_ticks += 1;
        } else if !self.gave_hint {
            self.play_ticks = 0;
        }
        #[cfg(feature = "gatelock")]
        // SAFETY: single-threaded receipt words.
        unsafe { OOT_NAVI_HINT = [self.play_ticks, u32::from(self.text_id)]; }
    }

    /// The hint `C-up` opens (`player->naviTextId`; 0: none).
    pub fn text_id(&self) -> u16 {
        self.text_id
    }

    /// The text is one Link must hear at once (`forceTalkToNavi`).
    pub fn forced(&self) -> bool {
        self.forced
    }

    /// The Deku Tree's Navi spots (`ElfMsg_Update`), once a tick after her own: a talk to her that one of them started sets that spot's
    /// switch flag (they all die with it, `ElfMsg_KillCheck`); then the spot Link stands in gives `player->naviTextId` (the C-up cue, or
    /// with a negative id a talk at once). `spots` is the bank's [`crate::text_pack::ELF_SPOTS`] entry, `link_q8` his position (Q8).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
    #[optimize(size)]
    pub fn elf_spots(&mut self, spots: &[u8], room: u8, flags: &mut crate::save::ActiveSceneFlags, link_q8: [i32; 3], talking: bool,
        lock: Option<u16>, door: bool) {
        if talking && self.elf_flag != 0x3F {
            let _ = flags.set_switch(self.elf_flag, true);
        }
        // Elf_Msg is ACTORCAT_ITEMACTION. Its kill check still runs while
        // Link talks, though no fresh hint can replace the current dialogue.
        let (id, flag) = elf_msg(spots, room, flags, link_q8);
        if talking {
            self.elf_flag = 0x3F;
            return;
        }
        // A barred door Link faces (tree_door::Set::hint) updates after the spots (ACTORCAT_DOOR after ACTORCAT_ITEMACTION): its -0x202 wins.
        let id = if door { -0x202 } else { id };
        // Her "Hey!" as the C-up cue starts (`Interface_SetNaviCall(0x1D)`), heard with the tree's bank.
        let hey = self.spot_call(id, flag, lock);
        #[cfg(target_arch = "mips")]
        if hey == crate::sfx::NA_SE_VO_NA_HELLO_2 {
            crate::sfx::play_id(hey);
        } else if hey != 0 { crate::sfx::play_if_held(hey); }
        #[cfg(not(target_arch = "mips"))]
        let _ = hey;
    }

    /// `func_80A053F0` when Link's C-up talk to her is accepted: the hint she gives stops the call (`naviTimer` 3001, `fairyFlags |= 0x80`).
    pub fn accept_talk(&mut self, text_id: u16) {
        // Only the three quest_hint results can stop the quest timer.
        // C-up enemy descriptions and room hints share this actor handle.
        if (0x140..=0x142).contains(&text_id) && text_id == self.text_id {
            self.gave_hint = true;
            self.play_ticks = CALL_TO + 1;
        }
        self.text_id = 0;
    }

    /// EnElf_Init (FAIRY_NAVI) restarts early and expired calls on scene
    /// entry. The final call tick and cooldown carry over unless Link died.
    pub fn respawn(&self, head: [i32; 3], game_over: bool) -> Navi {
        let mut navi = Navi::new(head);
        if !game_over && (CALL_TO..CALL_WRAP).contains(&self.play_ticks) {
            navi.play_ticks = self.play_ticks;
        }
        navi
    }
}

/// The lock-on actor’s answer to C-up. Zero keeps the lock but offers no
/// answer. En_Goma retains its owner and placement parameters through
/// hatching, so read its current form just as EnGoma_Draw does.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
pub(crate) fn lock_message(e: crate::actors::Entry, egg: Option<bool>) -> u16 {
    match e.id {
        0x002B => match egg { Some(true) => 0x602, Some(false) => 0x603, None => 0 },
        crate::actors::ELF_MSG2 => 0x100 + (e.params & 0xFF),
        _ => navi_enemy_id(e.id, e.params).map_or(0, |n| 0x600 + u16::from(n)),
    }
}

/// The `naviEnemyId` of the Deku Tree's enemies, by actor id and params: En_Dekubaba (big with params 1), En_St (big with params 1),
/// En_Sw (gold with params bits 13..15 1 or 2), En_Hintnuts, En_Karebaba (their Init and InitChain).
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
fn navi_enemy_id(id: u16, params: u16) -> Option<u8> {
    Some(match id {
        0x0055 => 0x07 + u8::from(params == 1),
        0x0037 => 0x04 + u8::from(params == 1),
        0x0095 => if matches!(params >> 13, 1 | 2) { 0x20 } else { 0x1F },
        0x0192 => 0x0A,
        0x00C7 => 0x09,
        _ => return None,
    })
}

/// Bytes of one spot row in the bank's [`crate::text_pack::ELF_SPOTS`] entry: the room (u16, then two zero bytes) and the OACT entry
/// (id, position, rotation, params).
const SPOT_ROW: usize = 20;

/// Round a Q16 square to the native 24 significant bits, nearest even.
/// Caller bounds the Q8 axis to less than 160 units before squaring.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
#[inline(never)]
fn spot_square(axis: u32) -> u32 {
    let product = axis * axis;
    let mut shift = 0;
    while product >> shift >= 1 << 24 { shift += 1; }
    if shift == 0 { return product; }
    let mask = (1 << shift) - 1;
    (product + (mask >> 1) + ((product >> shift) & 1)) & !mask
}

/// ElfMsg_WithinXZDistance. The native sum rounds up to the excluded
/// squared radius at its half-ULP boundary (all four significands even).
/// In Q16, scale*100 squared rounds below the integer square by 64 or
/// 256 at radii 80 and 160. The HTX1 oracle checks every boundary column.
#[inline(always)]
fn spot_across(x: u32, z: u32, radius: i32, cuboid: bool) -> bool {
    let r = (radius << 8).unsigned_abs();
    if x >= r || z >= r { return false; }
    if cuboid { return radius > 0; }
    let bias = match radius {
        40 => 4,
        80 => 64 + 16,
        112 => 32,
        160 => 256 + 64,
        _ => {
            // Other placements use strict Q8 geometry, without claiming
            // native rounding. Widen both squares for arbitrary i16 scales.
            use psx_math::Wide;
            let (x, z, r) = (x as i32, z as i32, r as i32);
            return Wide::mul(x,x).mul_add(z,z) < Wide::mul(r,r);
        }
    };
    spot_square(x) + spot_square(z) < r*r - bias
}

/// `ElfMsg_KillCheck`, the appearing switch of `ElfMsg_Update` and `ElfMsg_CallNaviCylinder` / `_CallNaviCuboid` over the spots of `room`:
/// `(naviTextId, switch flag)` of the last live spot Link stands in (`ElfMsg_GetMessageId`: params bit 15 set, `0x100 + low byte`; clear,
/// its negative), or `(0, 0x3F)`. The volume is `100 * scale`: `rot.x * 0.04` across (0.4 when 0), `rot.z * 0.04` up (0.4 when 0), from the
/// spot's height up. A spot dying with the room's clear flag (`rot.y` -1) is not used in the Deku Tree and is not modelled.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_dungeon.text")]
#[optimize(size)]
pub fn elf_msg(spots: &[u8], room: u8, flags: &mut crate::save::ActiveSceneFlags, link_q8: [i32; 3]) -> (i16, u8) {
    let mut out = (0, 0x3F);
    for raw in spots.as_chunks::<SPOT_ROW>().0 {
        // HTX1 records have ten halfwords and are word aligned. A borrowed
        // unaligned slice needs a local copy, never an unaligned MIPS load.
        #[repr(align(2))]
        struct Aligned([u8; SPOT_ROW]);
        let copy;
        let row = if raw.as_ptr().cast::<i16>().is_aligned() {
            raw
        } else {
            copy = Aligned(*raw);
            &copy.0
        };
        // SAFETY: alignment checked above, array lengths match, all bit
        // patterns are valid, and the borrowed row outlives its reads.
        let words = unsafe { &*row.as_ptr().cast::<[i16; SPOT_ROW / 2]>() };
        let h = |k: usize| i32::from(i16::from_le(words[k / 2]));
        if h(0) != i32::from(room) || h(4) != 0x11B {
            continue;
        }
        let (rx, ry, rz, params) = (h(12), h(14), h(16), h(18) as u16);
        let flag = ((params >> 8) & 0x3F) as u8;
        if flag != 0x3F && flags.switch(flag).unwrap_or(false) {
            continue;
        }
        // rot.y 1..64 retires with switch y-1, 66..128 appears with
        // switch y-65. 65 is unconditional in ElfMsg_Update.
        if (1..=0x80).contains(&ry) && ry != 0x41 {
            let set = flags.switch(((ry - 1) & 63) as u8).unwrap_or(false);
            if (ry < 0x41) == set {
                // ElfMsg_KillCheck sets the spot's own flag even if unread.
                if set && flag != 0x3F { let _ = flags.set_switch(flag, true); }
                continue;
            }
        }
        let r = if rx == 0 { 40 } else { rx * 4 };
        let up = if rz == 0 { 40 } else { rz * 4 };
        let dy = link_q8[1].wrapping_sub(h(8) << 8);
        if dy < 0 || dy >= up << 8 { continue; }
        // Even a wrapped difference from an extreme i32 is well outside
        // the largest i16 placement radius (32768 * 4 units).
        let dx = link_q8[0].wrapping_sub(h(6) << 8).unsigned_abs();
        let dz = link_q8[2].wrapping_sub(h(10) << 8).unsigned_abs();
        if spot_across(dx, dz, r, params & 0x4000 != 0) {
            let id = 0x100 + (params & 0xFF) as i16;
            out = (if params & 0x8000 != 0 { id } else { -id }, flag);
        }
    }
    out
}

/// Gate builds only: `naviTimer` and `naviTextId` after each tick.
#[cfg(feature = "gatelock")]
#[no_mangle]
pub static mut OOT_NAVI_HINT: [u32; 2] = [0; 2];

#[cfg(test)]
mod hint_tests {
    use super::*;
    use crate::save::SaveContext;

    fn hint_bank(room: u16, name: &str) -> Vec<u8> {
        let file = match std::env::var("OOT_TEST_PAK") {
            Ok(dir) if !dir.is_empty() => format!("{dir}/room_{room}.psxc"),
            _ => format!("{}/text/{name}.htx", std::env::var("OOT_MIDO_DATA").unwrap()),
        };
        std::fs::read(&file).unwrap_or_else(|e| panic!("{file}: {e}"))
    }

    #[test]
    fn lair_and_tree_banks_hold_gohma_advice_and_the_heart_reward() {
        for (room, name, ids) in [(220, "lair", &[0x00c6, 0x601, 0x602, 0x603][..]), (251, "hintnuts", &[0x602, 0x603][..])] {
            let bytes = hint_bank(room, name);
            assert_eq!(&bytes[..4], b"HTX1");
            let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            let start = 8 + u32_at(4) * 8;
            let mut pos = start;
            let mut found = Vec::new();
            for at in (8..start).step_by(8) {
                let id = u32_at(at) as u16;
                let len = u32_at(at + 4);
                if ids.contains(&id) {
                    let text = crate::message::Message::new(&bytes[pos..pos + len]).unwrap();
                    assert_eq!(text.text_id, id);
                    assert!(id == 0xc6 || text.gameplay_supported(), "{id:#x}");
                    found.push(id);
                }
                pos += (len + 3) & !3;
            }
            assert_eq!(found, ids);
        }
    }

    /// One spot row of the tree's bank: room, then the OACT entry.
    fn spot(room: u16, e: [i16; 6], params: u16) -> Vec<u8> {
        let mut row = room.to_le_bytes().to_vec();
        row.extend_from_slice(&[0, 0]);
        for v in [0x11B_i16].iter().chain(e.iter()) {
            row.extend_from_slice(&v.to_le_bytes());
        }
        row.extend_from_slice(&params.to_le_bytes());
        row
    }

    #[test]
    fn elf_msg_packed_and_unaligned_views_match() {
        let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut bytes = vec![0];
        bytes.extend(spot(0, [-513,800,10,0,0,0], 0x0A03));
        bytes.push(0);
        assert_eq!(elf_msg(&bytes[1..],0,&mut flags,[-513 << 8,800 << 8,10 << 8]),(-0x103,10));
        assert_eq!(elf_msg(&bytes[1..SPOT_ROW],0,&mut flags,[-513 << 8,800 << 8,10 << 8]),(0,0x3F));
    }

    #[test]
    fn elf_msg_rotation_switches_follow_the_original_ranges() {
        for ry in -1i16..=129 {
            let row = spot(0, [0,0,0,0,ry,0], 0x9301);
            for switch in 0..=63 {
                let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
                flags.set_switch(switch, true).unwrap();
                let kill = (1..=64).contains(&ry) && i16::from(switch) == ry-1;
                let wait = (66..=128).contains(&ry) && i16::from(switch) != ry-65;
                let got = elf_msg(&row,0,&mut flags,[0;3]);
                assert_eq!(got.0 != 0, switch != 19 && !kill && !wait);
                assert_eq!(flags.switch(19).unwrap(), switch == 19 || kill);
            }
        }
    }

    #[test]
    fn other_cylinders_use_wide_strict_geometry() {
        let radius = i32::from(i16::MAX)*4;
        let axis = (radius as u32) << 8;
        assert!(spot_across(axis-1,0,radius,false));
        assert!(!spot_across(axis,0,radius,false));
        assert!(!spot_across(axis-1,axis-1,radius,false));
        assert!(!spot_across(u32::MAX,0,40,false));
        assert!(!spot_across(0,u32::MAX,160,false));
        assert!(!spot_across(0,0,-40,true));
        let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let rows=spot(0,[i16::MIN,0,i16::MAX,i16::MAX,0,0],0x9301);
        assert_eq!(elf_msg(&rows,0,&mut flags,[i32::MAX,0,i32::MIN]),(0,0x3F));
    }

    #[test]
    fn elf_msg_cylinder_and_box_edges_match_native_single_precision() {
        let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        // Verify the radii covered by the oracle against the actual HTX1 bank.
        let bank = hint_bank(251, "hintnuts");
        let word = |i| u32::from_le_bytes(bank[i..i+4].try_into().unwrap()) as usize;
        let end = 8 + word(4) * 8;
        let mut at = end;
        let mut shapes = Vec::new();
        for header in (8..end).step_by(8) {
            let len = word(header + 4);
            if word(header) == 0xFFFF {
                for row in bank[at..at+len].chunks_exact(SPOT_ROW) {
                    let h = |i| i16::from_le_bytes([row[i], row[i+1]]);
                    if h(4) == 0x11B { shapes.push((h(12), h(18) & 0x4000 != 0)); }
                }
            }
            at += (len + 3) & !3;
        }
        shapes.sort_unstable();
        shapes.dedup();
        assert_eq!(shapes,[(0,false),(20,false),(28,false),(30,true),(40,false),(60,true)]);
        for (rx, cuboid) in shapes {
            let row=spot(0,[0,0,0,rx,0,0],if cuboid {0xD301} else {0x9301});
            let mut inside=|x,y,z|elf_msg(&row,0,&mut flags,[x,y,z])==(0x101,0x13);
            let scale=if rx==0 {0.4f32} else {rx as f32 * 0.04};
            let r=scale*100.0;
            let edge=(r*256.0).round() as i32;
            assert!(!inside(0,-1,0));
            assert!(inside(0,40*256-1,0));
            assert!(!inside(0,40*256,0));
            for sign in [-1,1] {
                assert!(inside(sign*(edge-1),0,0),"inside radius {r}, sign {sign}");
                assert!(!inside(sign*edge,0,0));
                assert!(!inside(sign*(edge+1),0,0));
                assert_eq!(inside(sign*(edge-1),0,edge-1),cuboid);
            }
            if cuboid {continue;}
            // z is the first point outside in the previous column. Both
            // tests are monotone, so an inside/outside pair proves the column.
            let mut z=edge;
            for x in 0..edge {
                let xf=x as f32/256.0;
                while z>0 {
                    let zf=(z-1) as f32/256.0;
                    if xf*xf+zf*zf<r*r {break;}
                    z-=1;
                }
                assert!(inside(x,0,z-1),"last inside {x},{z} r={r}");
                assert!(!inside(x,0,z),"first outside {x},{z} r={r}");
            }
        }
    }

    #[test]
    fn talking_to_the_lobby_baba_does_not_consume_the_underlying_web_hint() {
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let room = std::fs::read(format!("{root}/scenes/ydan_room_0.oact")).unwrap();
        let bank = hint_bank(251, "hintnuts");
        let row = spot(0, [0, -24, 0, 40, 6, 0], 0x9301);
        let row = bank.windows(SPOT_ROW).find(|entry| *entry == row).unwrap();
        let actors = crate::actors::Oact::new(&room).unwrap();
        let baba = *actors.entries().iter().find(|e|
            e.id == 0x55 && [e.pos_x, e.pos_y, e.pos_z] == [194, 0, 105] && e.params == 0).unwrap();
        // 134 units from the web's center and 87 from this actor's home
        // (radius 160 and attention range 170 respectively).
        let pos = [120 << 8, 0, 60 << 8];
        let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut navi = Navi::new([0; 3]);
        navi.elf_spots(row, 0, &mut flags, pos, false, Some(lock_message(baba, None)), false);
        assert_eq!(navi.text_id(), 0x607);
        // While Link remains locked on, the enemy owns the C-up reply.
        // The Navi pass clears the hint id, then Elf_Msg checks the saved owner.
        navi.select_hint(Hints::Dungeon, &SaveContext::new_game(), Some((0x55, 0)), true);
        navi.elf_spots(row, 0, &mut flags, pos, true, Some(lock_message(baba, None)), false);
        assert!(!flags.switch(0x13).unwrap());
        navi.elf_spots(row, 0, &mut flags, pos, false, None, false);
        assert_eq!(navi.text_id(), 0x101);
        navi.select_hint(Hints::Dungeon, &SaveContext::new_game(), None, true);
        navi.elf_spots(row, 0, &mut flags, pos, true, None, false);
        assert!(flags.switch(0x13).unwrap());
    }

    #[test]
    fn breaking_the_web_permanently_retires_the_lobby_hint() {
        let root = std::env::var("OOT_MIDO_DATA").unwrap();
        let room = std::fs::read(format!("{root}/scenes/ydan_room_0.oact")).unwrap();
        let bank = hint_bank(251, "hintnuts");
        let entries = room[8..].chunks_exact(16);
        let web = entries.clone().find(|e| e[..2] == 15u16.to_le_bytes()).unwrap();
        let switch = web[14] & 63;
        assert_eq!(switch, 5);
        let row = spot(0, [0, -24, 0, 40, 6, 0], 0x9301);
        assert!(entries.into_iter().any(|e| e == &row[4..]));
        let row = bank.windows(SPOT_ROW).find(|entry| *entry == row).unwrap();
        for talking in [false, true] {
            let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
            let mut navi = Navi::new([0; 3]);
            navi.elf_spots(row, 0, &mut flags, [0; 3], false, None, false);
            assert_eq!(navi.text_id(), 0x101);
            // Move out of the hint. Reading it must not be required.
            navi.select_hint(Hints::Dungeon, &SaveContext::new_game(), None, false);
            navi.elf_spots(row, 0, &mut flags, [200 << 8; 3], false, None, false);
            assert_eq!(navi.text_id(), 0);
            assert!(!flags.switch(19).unwrap());
            flags.set_switch(switch, true).unwrap();
            navi.elf_spots(row, 2, &mut flags, [200 << 8; 3], false, None, false);
            assert!(!flags.switch(19).unwrap(), "only the loaded room can retire the hint");
            navi.elf_spots(row, 0, &mut flags, [200 << 8; 3], talking, None, false);
            assert_eq!(flags.saved.switch, (1 << switch) | (1 << 19), "talking={talking}");
            let mut loaded = crate::save::ActiveSceneFlags::new(flags.saved);
            let mut navi = navi.respawn([0; 3], false);
            loaded.set_switch(switch, false).unwrap();
            navi.elf_spots(row, 0, &mut loaded, [0; 3], false, None, false);
            assert_eq!(navi.text_id(), 0);
        }
    }

    #[test]
    fn the_lobby_spots_give_their_texts_in_their_volumes_and_die_with_their_switches() {
        let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        // Room 0's C-up spot over the web (0x9301: text 0x101, flag 0x13, dies with switch 5: rot.y 6), radius 160, 40 up from -24.
        let mut rows = spot(0, [0, -24, 0, 40, 6, 0], 0x9301);
        // Room 5's forced cuboid (0x510C: text -0x10C, flag 0x11), 240 across.
        rows.extend(spot(5, [-700, -880, 941, 60, 0, 0], 0x510C));
        assert_eq!(elf_msg(&rows, 0, &mut flags, [100, 0, 100].map(|v| v << 8)), (0x101, 0x13));
        assert_eq!(elf_msg(&rows, 0, &mut flags, [150, 0, 150].map(|v| v << 8)), (0, 0x3F));
        assert_eq!(elf_msg(&rows, 0, &mut flags, [0, 20, 0].map(|v| v << 8)), (0, 0x3F));
        assert_eq!(elf_msg(&rows, 5, &mut flags, [-700 + 230, -870, 941 - 230].map(|v| v << 8)), (-0x10C, 0x11));
        assert_eq!(elf_msg(&rows, 5, &mut flags, [-700 + 250, -870, 941].map(|v| v << 8)), (0, 0x3F));
        flags.set_switch(5, true).unwrap();
        assert_eq!(elf_msg(&rows, 0, &mut flags, [0, 0, 0].map(|v| v << 8)), (0, 0x3F));
        flags.set_switch(0x11, true).unwrap();
        assert_eq!(elf_msg(&rows, 5, &mut flags, [-700, -870, 941].map(|v| v << 8)), (0, 0x3F));
        assert_eq!(navi_enemy_id(0x0037, 1), Some(0x05));
        assert_eq!(navi_enemy_id(0x0095, 0), Some(0x1F));
        assert_eq!(navi_enemy_id(0x0055, 0), Some(0x07));
    }

    #[test]
    fn overworld_script_follows_the_deku_tree_flags() {
        let mut save = SaveContext::new_game();
        assert_eq!(quest_hint(Hints::Overworld, &save), 0x140);
        save.set_event_check(0x0C, true).unwrap(); // met the Deku Tree, mouth still shut
        assert_eq!(quest_hint(Hints::Overworld, &save), 0x140);
        save.set_event_check(0x05, true).unwrap();
        assert_eq!(quest_hint(Hints::Overworld, &save), 0x141);
        save.set_event_check(0x07, true).unwrap();
        save.set_event_check(0x09, true).unwrap();
        assert_eq!(quest_hint(Hints::Overworld, &save), 0x142);
        // Sword, shield and Mido's flags play no part.
        let mut save = SaveContext::new_game();
        save.set_event_check(0x04, true).unwrap();
        save.inventory.owned_equipment |= 0x0011;
        assert_eq!(quest_hint(Hints::Overworld, &save), 0x140);
        assert_eq!(quest_hint(Hints::Dungeon, &save), 0);
        assert_eq!(quest_hint(Hints::None, &save), 0);
    }
    #[test]
    fn getting_an_item_wakes_the_fairy_and_follows_the_camera() {
        let mut n = Navi::new([0; 3]);
        n.update_shop_pivot([0, 60, 40]);
        assert_eq!(n.pos_units(), [0, 36, 7]);
        for _ in 0..180 { n.update([0; 3], [0; 3], None); }
        assert!(!n.visible());
        for _ in 0..110 { n.camera_orbit([35 << 8, 60 << 8, 40 << 8]); }
        let [x, y, z] = n.pos_units();
        assert!(n.visible() && (29..=41).contains(&x) && (42..=45).contains(&y) && (34..=46).contains(&z));
        for _ in 0..40 { n.update([0; 3], [0; 3], None); }
        assert!(n.pos_units()[1] < 20);
    }
    #[test]
    fn enemy_highlight_follows_mode_one_and_releases() {
        let mut n = Navi::new([0; 3]);
        let t = Target { pos: [0; 3], kind: TargetKind::Enemy };
        n.update([0; 3], [0; 3], Some(t));
        assert_eq!((n.orbit, n.bob), (0x800, 0x1000));
        assert!((574..=576).contains(&n.pos[2]));
        for _ in 0..4 { n.update([0; 3], [0; 3], Some(t)); }
        assert_eq!(n.colors(), ((255,255,0), (200,155,0)));
        assert!(!n.out_for_link());
        for _ in 0..5 { n.update([0; 3], [0; 3], None); }
        assert_eq!(n.colors(), ((255,255,255), (0,0,255)));
        assert!(n.out_for_link());
    }

    #[test]
    fn follow_uses_actor_update_rate_and_hat_distance() {
        let mut n = Navi::new([0; 3]);
        n.update([0; 3], [0; 3], None);
        assert_eq!(n.pos[2], 6 << 8); // 20-unit orbit * .2 * 1.5
        n.idle = 2;
        n.timer = 40;
        crate::sfx::take_requests();
        n.update([0; 3], [101, 12, 6], None);
        assert!(n.dash);
        assert_eq!(n.idle, IDLE_TICKS);
        assert_eq!(crate::sfx::take_requests(), [SFX_DASH]);
        n.update([0; 3], [101, 12, 6], None);
        assert!(crate::sfx::take_requests().is_empty());
        n.update([200, 0, 0], n.pos_units(), None);
        assert!(!n.dash);
    }

    #[test]
    fn interrupted_hat_flight_steers_at_once_and_grows_while_tracking() {
        for state in [State::InHat, State::ToHat] {
            let mut n = Navi::new([0; 3]);
            n.state = state;
            n.scale = 0;
            n.pos = [0; 3];
            let target = |kind| Some(Target { pos: [50, 0, 0], kind });
            n.update([0; 3], [0; 3], target(TargetKind::Enemy));
            assert_eq!((n.pos[0], n.pos[1], n.scale), (5 * 384, 0, ONE / 10));
            assert_eq!((n.timer, n.wing_frame()), (1, 2));
            n.update([0; 3], [0; 3], target(TargetKind::Prop));
            assert_eq!((n.scale, n.wing_frame()), (2 * (ONE / 10), 4));
            n.update([0; 3], [0; 3], target(TargetKind::Npc));
            assert_eq!(n.wing_frame(), 5);
        }
    }

    #[test]
    fn motion_starts_during_the_twenty_tick_spawn_mute() {
        let mut n = Navi::new([0; 3]);
        crate::sfx::take_requests();
        n.toggle();
        n.update([0; 3], [0; 3], None);
        assert_eq!(n.hat_ticks, 29);
        assert_eq!(n.vel, [0; 3]);
        assert!(crate::sfx::take_requests().is_empty());
        n.state = State::InHat;
        assert_eq!(n.toggle(), 0);
    }

    #[test]
    fn hat_entry_checks_distance_before_motion() {
        let mut n = Navi::new([0; 3]);
        n.state = State::ToHat;
        n.hat_ticks = 15;
        n.pos = [8 << 8, 0, 0];
        n.to_hat([0; 3]);
        assert_eq!(n.pos[0], (8 << 8) - 576);
        assert!(n.state == State::ToHat);
        n.to_hat([0; 3]);
        assert!(n.state == State::InHat);
    }


    #[test]
    fn hat_exit_bobs_and_keeps_the_horizontal_velocity_on_release() {
        let mut n = Navi::new([0; 3]);
        n.state = State::InHat;
        n.bob = 0x3000;
        n.update([0; 3], [0; 3], None);
        assert_eq!(n.bob, 0x4000);
        n.toggle();
        n.update([0; 3], [0; 3], None);
        assert_eq!(n.pos, [0, (5 << 8) * 3 / 10, 0]);
        assert_eq!(n.bob, 0x4400);
        assert_eq!(n.scale, ONE / 10);
        for _ in 1..42 { n.update([0; 3], [0; 3], None); }
        let before = n.pos;
        n.update([0; 3], [0; 3], None);
        assert_eq!(n.spiral, 0);
        assert_eq!((n.vel[0], n.vel[2]), (n.pos[0] - before[0], n.pos[2] - before[2]));
        assert_ne!((n.vel[0], n.vel[2]), (0, 0));
    }

    #[test]
    fn a_sends_her_into_the_hat_and_out_again_in_a_spiral() {
        let (head, hat) = ([0, 60, 0], [0, 50, -8]);
        let mut navi = Navi::new(head);
        navi.timer = 20;
        navi.update(head, hat, None);
        crate::sfx::take_requests();
        assert!(navi.out_for_link());
        assert_eq!(navi.toggle(), 0);
        let mut ticks = 0;
        while navi.visible() {
            navi.update(head, hat, None);
            ticks += 1;
            assert!(ticks < 60, "she never reached the hat");
        }
        assert_eq!(crate::sfx::take_requests(), [SFX_VANISH]);
        assert!(!navi.out_for_link());
        assert_eq!(navi.toggle(), SFX_DASH);
        let mut widest = 0;
        for _ in 0..SPIRAL_TICKS {
            navi.update(head, hat, None);
            let p = navi.pos_units();
            widest = widest.max(fixed::hypot(p[0] - hat[0], p[2] - hat[2]));
        }
        assert!((19..=21).contains(&widest) && navi.visible() && navi.spiral == 0, "widest {widest}");
        navi.update(head, hat, None);
        assert!(navi.out_for_link());
    }

    #[test]
    fn the_call_opens_at_600_and_closes_after_3000() {
        let save = SaveContext::new_game();
        let mut navi = Navi::new([0, 0, 0]);
        for t in 0..600 {
            navi.select_hint(Hints::Overworld, &save, None, false);
            assert_eq!(navi.text_id(), 0, "tick {t}");
        }
        navi.select_hint(Hints::Overworld, &save, None, false);
        assert_eq!(navi.text_id(), 0x140);
        assert!(navi.calling());
        // A lock-on hides it, a cutscene stops the timer.
        navi.select_hint(Hints::Overworld, &save, Some((0x55, 0)), true);
        assert_eq!(navi.text_id(), 0);
        navi.select_hint(Hints::Overworld, &save, None, true);
        assert_eq!((navi.text_id(), navi.play_ticks), (0x140, 601));
        while navi.play_ticks <= 3000 {
            navi.select_hint(Hints::Overworld, &save, None, false);
            assert_eq!(navi.text_id(), 0x140);
        }
        navi.select_hint(Hints::Overworld, &save, None, false);
        assert_eq!(navi.text_id(), 0);
        // Not given: it wraps at 25800 and calls again.
        navi.play_ticks = 25800;
        navi.select_hint(Hints::Overworld, &save, None, false);
        assert_eq!(navi.play_ticks, 0);
        // No call in a dungeon.
        navi.play_ticks = 1000;
        navi.select_hint(Hints::Dungeon, &save, None, false);
        assert_eq!(navi.text_id(), 0);
    }

    /// Every hint the port can pick is cooked from the ROM (`make extract`, the Makefile's NAVI_HINT_IDS) and plays as a gameplay talk.
    #[test]
    fn reachable_hints_are_cooked_and_play() {
        let root = std::env::var("OOT_MIDO_DATA").expect("actual cooked native data required");
        for id in [0x140u16, 0x141, 0x142] {
            let bytes = std::fs::read(format!("{root}/text/msg_{id:#X}.omsg").replace("0X", "0x")).unwrap();
            let message = crate::message::Message::new(&bytes).unwrap_or_else(|| panic!("{id:#x} parses"));
            assert_eq!(message.text_id, id);
            assert!(message.gameplay_supported(), "{id:#x} plays as a gameplay talk");
        }
    }

    #[test]
    fn scene_entry_restarts_early_calls_and_keeps_cooldown_only() {
        let save=SaveContext::new_game();
        let mut navi=Navi::new([0;3]);
        for _ in 0..701 { navi.select_hint(Hints::Overworld,&save,None,false); }
        assert_eq!(navi.text_id(),0x140);
        let mut next=navi.respawn([0;3],false);
        for tick in 0..600 {
            next.select_hint(Hints::Overworld,&save,None,false);
            assert_eq!(next.text_id(),0,"scene tick {tick}");
        }
        next.select_hint(Hints::Overworld,&save,None,false);
        assert_eq!(next.text_id(),0x140);
        for (old,expected) in [(0,0),(599,0),(2999,0),(3000,3000),(3001,3001),(25799,25799),(25800,0),(25801,0)] {
            navi.play_ticks=old;
            navi.gave_hint=true;
            let next=navi.respawn([0;3],false);
            assert_eq!((next.play_ticks,next.gave_hint),(expected,false),"timer {old}");
            assert_eq!(navi.respawn([0;3],true).play_ticks,0,"game over, timer {old}");
        }
    }

    #[test]
    fn giving_the_hint_stops_the_call_and_the_wrap() {
        let save = SaveContext::new_game();
        let mut navi = Navi::new([0, 0, 0]);
        navi.play_ticks = 700;
        navi.select_hint(Hints::Overworld, &save, None, false);
        navi.accept_talk(0x140);
        assert_eq!((navi.play_ticks, navi.text_id()), (3001, 0));
        navi.select_hint(Hints::Overworld, &save, None, false);
        assert!(!navi.calling());
        navi.play_ticks = 25800;
        navi.select_hint(Hints::Overworld, &save, None, false);
        assert_eq!(navi.play_ticks, 25800, "fairyFlags 0x80 holds the timer");
        // At 25800 only the current actor holds the timer. EnElf_Init clears it.
        let next = navi.respawn([0, 0, 0], false);
        assert_eq!((next.play_ticks, next.gave_hint), (0, false));
        assert_eq!(navi.respawn([0, 0, 0], true).play_ticks, 0);
    }
}

impl Navi {
    /// `unk_2A4` and the `Environment_AdjustLights` strength it asks for (Q12). While Link talks to her (`func_80A04F94`) it steps
    /// to 1 by 0.05 a tick and every tick dims with its square; afterwards (`func_80A053F0`) it steps back by 0.05 and dims with
    /// its cube while above 0, the last call at 0 clearing the adjustment. `None`: nothing to apply this tick.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    pub fn light_step(&mut self, talking: bool) -> Option<i32> {
        const STEP: i32 = 205; // 0.05
        if talking {
            self.dark = (self.dark + STEP).min(ONE);
            Some(fixed::mul(self.dark, self.dark))
        } else if self.dark > 0 {
            self.dark = (self.dark - STEP).max(0);
            Some(fixed::mul(fixed::mul(self.dark, self.dark), self.dark))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod light_tests {
    use super::*;

    #[test]
    fn the_talk_dims_in_twenty_ticks_and_clears_after() {
        let mut navi = Navi::new([0, 0, 0]);
        assert_eq!(navi.light_step(false), None);
        let mut last = 0;
        for _ in 0..20 { last = navi.light_step(true).unwrap(); }
        assert_eq!(last, ONE);
        assert_eq!(navi.light_step(true), Some(ONE));
        let mut n = 0;
        while let Some(k) = navi.light_step(false) { n += 1; last = k; }
        assert_eq!((n, last), (20, 0), "twenty ticks back, the last one at 0");
    }
}

impl Navi {
    /// Link's C-up talk to her begins (`func_80A01C38(this, 3)`, `fairyFlags |= 0x10`): `func_80A04DE4` latches the point 20 units in
    /// front of his head and 5 above (no lock-on), and she flies there. `head` is Link's head position (Q8), `yaw` his shape yaw.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    pub fn begin_talk_flight(&mut self, head: [i32; 3], yaw: i16) {
        let goal = [head[0] + fixed::mul(20 << 8, fixed::sin(yaw)), head[1] + (5 << 8), head[2] + fixed::mul(20 << 8, fixed::cos(yaw))];
        self.talk_goal = Some((goal, yaw));
        self.state = State::Follow;
    }

    /// The talk closed: back to following (`func_80A01C38(this, 0)`, `unk_2C0` 100).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    pub fn end_talk(&mut self) {
        if self.talk_goal.take().is_some() {
            self.idle = IDLE_TICKS;
        }
    }

    /// `func_80A04DE4` while she talks: state 3's offset (`func_80A02B38`: one unit side to side across Link's facing at the
    /// orbit angle, one unit up and down at twice it, the angle stepping 0x600) on the latched point, reached with
    /// `func_80A03148(pos, 0, 20, 0.2)`: a fifth of the gap across (its 50-unit cap never binds this close), half of it vertically (at most 20, steps of
    /// 32), velocity steps of 5, and `Actor_UpdatePos`'s 1.5.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    fn talk_flight(&mut self) {
        let Some((goal, yaw)) = self.talk_goal else { return };
        let side = fixed::sin(self.orbit as i16) >> 4; // Q8, one unit
        let lift = fixed::sin(self.orbit.wrapping_mul(2) as i16) >> 4;
        self.orbit = self.orbit.wrapping_add(0x600);
        let target = [
            goal[0] + fixed::mul(side, fixed::cos(yaw)),
            goal[1] + lift,
            goal[2] - fixed::mul(side, fixed::sin(yaw)),
        ];
        self.steer(target, DASH_CAP);
        // Out of the hat she grows back as she flies (`Math_SmoothStepToF(&scale.x, 0.008, 0.3, 0.0008, 0.00008)`).
        self.scale = grow(self.scale);
    }
}

#[cfg(test)]
mod flight_tests {
    use super::*;

    #[test]
    fn she_flies_to_links_face_and_back_to_following() {
        let mut navi = Navi::new([0, 60, 0]);
        // Link faces +x (yaw 0x4000): the point is 20 units out along x and 5 up from his head.
        let save = crate::save::SaveContext::new_game();
        let talk = Tick { hints: Hints::Overworld, focus: None, talking: true, in_cs: true, head: [0, 40 << 8, 0], yaw: 0x4000 };
        for _ in 0..60 {
            navi.update([0, 60, 0], [0, 50, 0], None);
            navi.tick(&talk, &save);
        }
        let p = navi.pos_units();
        assert!((p[0] - 20).abs() <= 2 && (p[1] - 45).abs() <= 2 && p[2].abs() <= 2, "{p:?}");
        assert!(navi.visible());
        navi.tick(&Tick { talking: false, in_cs: false, ..talk }, &save);
        assert!(navi.talk_goal.is_none());
    }
}

/// What Navi's Kokiri tick reads of the rest of the game.
#[derive(Clone, Copy)]
pub struct Tick {
    /// The scene's hint file.
    pub hints: Hints,
    /// Locked profile and dynamic naviEnemyId, if published by a lair child.
    pub focus: Option<(u16, u8)>,
    /// Link is talking to her (C-up).
    pub talking: bool,
    /// `Play_InCsMode`: any talk, an item get.
    pub in_cs: bool,
    /// Link's head (Q8) and shape yaw.
    pub head: [i32; 3],
    pub yaw: i16,
}

impl Navi {
    /// The C-up call's work once a Kokiri tick, run from the forest code (the only kit with a text pack, so the only place a hint can
    /// open): her flight by Link's face while he talks to her, then the hint and `naviTimer` (`func_80A053F0`), then the lights. Returns
    /// the `Environment_AdjustLights` strength to apply this tick, if any. Elsewhere (the shop, the Deku Tree) the timer holds still,
    /// where the original's keeps counting: no hint is offered there either way.
    #[inline(always)] // into oot_forest_attention, past the forest's hot props loop: as its own function it sat before `within`/`dist_sq` and moved them onto `update_q8`'s I-cache lines
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_forest.text")]
    pub fn tick(&mut self, t: &Tick, save: &crate::save::SaveContext) -> Option<i32> {
        if t.talking {
            if self.talk_goal.is_none() {
                self.begin_talk_flight(t.head, t.yaw);
            }
            self.talk_flight();
        } else {
            self.end_talk();
        }
        self.select_hint(t.hints, save, t.focus, t.in_cs);
        self.light_step(t.talking)
    }
}

/// The glow's size (Q12) at `timer_q12` (`timer` in Q12): `EnElf_OverrideLimbDraw` scales limb 8 by `1 + 0.1 * sin(timer * 4096)`,
/// so one tick of `timer` is 4096 of angle and the Q12 time is the angle itself.
#[inline(always)]
pub fn glow_pulse(timer_q12: u32) -> i32 {
    ONE + (fixed::sin(timer_q12 as u16 as i16) * 410 >> 12)
}

impl Navi {
    /// What the spots, the doors and a lock-on leave in `player->naviTextId` this tick, and her call. `id`/`flag` are the spot's
    /// (`navi::elf_msg`, 0 / 0x3F for none). A negative id outside 0x2XX is a talk at once (`forceTalkToNavi`); a lock-on target with
    /// a `naviEnemyId` takes C-up unless the text is forced, and the talk is Navi's text about it, `naviEnemyId + 0x600`
    /// (`Player_ActionHandler_Talk`, `canTalkToLockOnWithCUp`).
    ///
    /// Then `Player_UpdateInterface`: the C-up cue is asked for (`PLAYER_STATE2_21`) while there is a text that is not forced, and
    /// `Interface_SetNaviCall` answers the first tick of a call: with no lock-on (0x1D) her "Hey!", `NA_SE_VO_NA_HELLO_2`; with one
    /// (0x1E) `NA_SE_VO_NAVY_CALL`: this returns the sound (0 for none), played where the area's set carries it. A talk (the message
    /// box is up) does not reach it: the caller does not call this while Link talks, and `calling` holds.
    #[inline(always)]
    fn spot_call(&mut self, id: i16, flag: u8, lock: Option<u16>) -> u16 {
        self.forced = id < 0 && (id.unsigned_abs() & 0xFF00) != 0x200;
        self.elf_flag = flag;
        if id != 0 {
            self.text_id = id.unsigned_abs();
        }
        if let (false, Some(text)) = (self.forced, lock.filter(|&text| text != 0)) {
            self.text_id = text;
            // C-up queried the lock-on actor. Only Navi's own accepted talk
            // sets ACTOR_FLAG_TALK on the underlying Elf_Msg (func_80A053F0).
            self.elf_flag = 0x3F;
        }
        let call = self.text_id != 0 && !self.forced;
        let hey = if !call || self.calling { 0 } else if lock.is_none() { 0x685F } else { 0x6843 };
        self.calling = call;
        #[cfg(feature = "gatelock")]
        // SAFETY: single-threaded receipt words.
        unsafe { OOT_NAVI_HINT[1] = u32::from(self.text_id) | u32::from(self.forced) << 16; }
        hey
    }
}

#[cfg(test)]
mod call_tests {
    use super::*;

    fn entry(id: u16, params: u16) -> crate::actors::Entry {
        crate::actors::Entry { id, pos_x: 0, pos_y: 0, pos_z: 0, rot_x: 0, rot_y: 0, rot_z: 0, params }
    }

    #[test]
    fn hey_sounds_once_as_a_c_up_spot_starts_and_never_for_a_forced_one() {
        let mut navi = Navi::new([0, 0, 0]);
        assert_eq!(0, navi.spot_call(0, 0x3F, None));
        // Room 0's C-up spot over the web (0x101): the first tick says "Hey!", the next ones keep the cue silently.
        assert_eq!(0x685F, navi.spot_call(0x101, 0x13, None));
        assert_eq!(0, navi.spot_call(0x101, 0x13, None));
        assert!(navi.calling && navi.text_id() == 0x101 && !navi.forced());
        // Out of the spot the call ends; back in, it sounds again.
        navi.text_id = 0;
        assert_eq!(0, navi.spot_call(0, 0x3F, None));
        assert!(!navi.calling);
        assert_eq!(0x685F, navi.spot_call(0x101, 0x13, None));
        // A forced text (0x103 by door 0) is a talk at once: no cue, no "Hey!".
        let mut navi = Navi::new([0, 0, 0]);
        assert_eq!(0, navi.spot_call(-0x103, 0x0A, None));
        assert!(navi.forced() && !navi.calling);
    }

    #[test]
    fn withered_baba_has_its_own_advice_outside_the_quest_window() {
        let mut navi = Navi::new([0; 3]);
        let save = crate::save::SaveContext::new_game();
        let plant = Some((crate::karebaba::ACTOR_ID, 0));
        for (hints, key, cutscene, expected) in [
            (Hints::Overworld, plant, false, 0x609),
            (Hints::Overworld, plant, true, 0),
            (Hints::Overworld, Some((0x55, 0)), false, 0),
            (Hints::Dungeon, plant, false, 0),
            (Hints::Overworld, None, false, 0),
        ] {
            navi.select_hint(hints, &save, key, cutscene);
            assert_eq!(navi.text_id(), expected);
        }
        navi.play_ticks = 700;
        navi.select_hint(Hints::Overworld, &save, plant, false);
        assert_eq!(navi.text_id(), 0x609);
        navi.accept_talk(0x609);
        navi.select_hint(Hints::Overworld, &save, None, false);
        assert_eq!(navi.text_id(), 0x140);
    }

    #[test]
    fn enemy_and_room_advice_do_not_consume_the_quest_hint() {
        for id in [0x609, 0x104, 0x202] {
            let mut navi = Navi::new([0; 3]);
            navi.play_ticks = 700;
            navi.text_id = id;
            navi.accept_talk(id);
            assert_eq!((navi.play_ticks, navi.text_id(), navi.gave_hint), (700, 0, false));
        }
    }

    #[test]
    fn egg_hatch_changes_the_advice_without_reacquiring() {
        let owner = entry(0x2B, 8);
        let mut navi = Navi::new([0; 3]);
        for (egg, text, sound) in [(Some(true), 0x602, 0x6843), (Some(false), 0x603, 0)] {
            assert_eq!(navi.spot_call(0, 0x3F, Some(lock_message(owner, egg))), sound);
            assert_eq!(navi.text_id(), text);
        }
        assert_eq!(lock_message(owner, None), 0);
    }

    #[test]
    fn gohma_hint_belongs_to_a_live_lair_lock() {
        let mut navi = Navi::new([0; 3]);
        let save = crate::save::SaveContext::new_game();
        for (focus, in_cs, expected) in [(Some((0x28, 0)), false, 0x601), (Some((0x28, 0)), true, 0),
            (Some((0x2b, 2)), false, 0x602), (Some((0x2b, 3)), false, 0x603),
            (Some((0x28, 0)), false, 0x601), (None, false, 0)] {
            navi.select_hint(Hints::Dungeon, &save, focus, in_cs);
            assert_eq!(navi.text_id(), expected);
        }
    }

    #[test]
    fn a_lock_on_call_is_not_hey() {
        let mut navi = Navi::new([0, 0, 0]);
        // A big Deku Baba locked on: enemy info 0x608 and the cue, the call is 0x1E: NA_SE_VO_NAVY_CALL, not "Hey!".
        assert_eq!(0x6843, navi.spot_call(0, 0x3F, Some(lock_message(entry(0x0055, 1), None))));
        assert_eq!((navi.text_id(), navi.calling), (0x608, true));
        // A forced text wins over the lock-on.
        let mut navi = Navi::new([0, 0, 0]);
        assert_eq!(0, navi.spot_call(-0x102, 0x1F, Some(lock_message(entry(0x0055, 0), None))));
        assert_eq!((navi.text_id(), navi.forced()), (0x102, true));
    }

    #[test]
    fn a_targeted_elf_msg2_gives_its_own_text() {
        // Room 2's spot (params 0x3F04): text 0x104 as a C-up cue, her call and not "Hey!" (a focus actor: Interface_SetNaviCall 0x1E).
        let mut navi = Navi::new([0, 0, 0]);
        assert_eq!(0x6843, navi.spot_call(0, 0x3F, Some(lock_message(entry(crate::actors::ELF_MSG2, 0x3F04), None))));
        assert_eq!((navi.text_id(), navi.calling, navi.forced()), (0x104, true, false));
    }
}

/// `Math_SmoothStepToF(&scale.x, 0.008, 0.3, 0.0008, 0.00008)`, EnElf's way back to full size, in Q12 of the full 0.008: a step of
/// 0.3 of the gap, at least 1/100 and at most 1/10 of full size.
#[inline(never)]
fn grow(scale: i32) -> i32 {
    (scale + fixed::clamp((ONE - scale) * 3 / 10, ONE / 100, ONE / 10)).min(ONE)
}

#[cfg(test)]
mod fly_out_tests {
    use super::*;

    /// A forced text while she hides in Link's hat (`func_80A04DE4` from state 8): she leaves the hat where it is and grows back to
    /// full size over the flight to his face instead of appearing there at full size.
    #[test]
    fn a_talk_from_the_hat_flies_out_and_grows() {
        let mut navi = Navi::new([0, 60, 0]);
        let hat = [0, 50, 0];
        // 100 idle ticks, then into the hat.
        for _ in 0..200 {
            navi.update([0, 60, 0], hat, None);
        }
        assert!(!navi.visible(), "in the hat");
        let save = crate::save::SaveContext::new_game();
        let talk = Tick { hints: Hints::Dungeon, focus: None, talking: true, in_cs: true, head: [0, 60 << 8, 0], yaw: 0 };
        navi.update([0, 60, 0], hat, None);
        navi.tick(&talk, &save);
        let first = navi.pos_units();
        assert!(first[2] < 10 && navi.scale > 0 && navi.scale <= ONE / 10, "leaves the hat small: {first:?} scale {}", navi.scale);
        let mut ticks = 1;
        while navi.scale < ONE {
            navi.update([0, 60, 0], hat, None);
            navi.tick(&talk, &save);
            ticks += 1;
        }
        assert!((10..=40).contains(&ticks), "full size after {ticks} ticks");
        let p = navi.pos_units();
        assert!((p[1] - 65).abs() <= 3 && (p[2] - 20).abs() <= 3, "by Link's face: {p:?}");
    }
}

#[cfg(test)]
mod door_tests {
    use super::*;

    /// A barred door Link faces (`DoorShutter_WaitClear`: `player->naviTextId = -0x202`) is a C-up hint, not a talk at once, with her
    /// "Hey!"; it wins over a spot's text (the door updates later), and a lock-on target's own text wins over it on C-up.
    #[test]
    fn a_barred_door_offers_0x202_on_c_up() {
        let mut flags = crate::save::ActiveSceneFlags::new(crate::save::SavedSceneFlags::EMPTY);
        let mut navi = Navi::new([0, 0, 0]);
        navi.elf_spots(&[], 1, &mut flags, [0, 0, 0], false, None, true);
        assert_eq!((navi.text_id(), navi.forced(), navi.calling), (0x202, false, true));
        // Room 0's forced spot by door 0 (0x103) under the same tick: the door's text is the one left.
        let mut row = 0u16.to_le_bytes().to_vec();
        row.extend_from_slice(&[0, 0]);
        for v in [0x11B_i16, -513, 800, 10, 0, 0, 0] {
            row.extend_from_slice(&v.to_le_bytes());
        }
        row.extend_from_slice(&0x0A03u16.to_le_bytes());
        let mut navi = Navi::new([0, 0, 0]);
        navi.elf_spots(&row, 0, &mut flags, [-513, 800, 10].map(|v| v << 8), false, None, false);
        assert_eq!((navi.text_id(), navi.forced()), (0x103, true));
        navi.elf_spots(&row, 0, &mut flags, [-513, 800, 10].map(|v| v << 8), false, None, true);
        assert_eq!((navi.text_id(), navi.forced()), (0x202, false));
        let baba = crate::actors::Entry { id: 0x0055, pos_x: 0, pos_y: 0, pos_z: 0, rot_x: 0, rot_y: 0, rot_z: 0, params: 0 };
        navi.elf_spots(&[], 1, &mut flags, [0, 0, 0], false, Some(lock_message(baba, None)), true);
        assert_eq!(navi.text_id(), 0x607);
    }
}

// EnElf_SpawnSparkles and EffectSsKiraKira_SpawnDispersed. This instance
// belongs to the player fairy only. At most one particle per gameplay tick,
// through life zero. The ring uses a separate stream from combat and drops.
#[derive(Clone, Copy, Default)]
pub(crate) struct Spark {
    pub pos: [i32; 3],
    velocity: [i16; 3],
    fall: i8,
    pub remaining: u8,
    pub life: u8,
    pub yaw: i16,
    pub color: [u8; 3],
}

#[cfg_attr(not(test), allow(dead_code))]
impl Spark {
    #[inline(never)]
    #[optimize(size)]
    fn advance(&mut self, seed: &mut u32) {
        if self.remaining == 0 { return; }
        self.remaining -= 1;
        for i in 0..3 {
            self.pos[i] += i32::from(self.velocity[i]);
        }
        // Dispersed mode chooses the lateral acceleration for the next
        // update. The launch tick only has its downward velocity.
        self.velocity[1] += i16::from(self.fall);
        self.velocity[0] += ((random(seed) * 102 >> 16) - 51) as i16;
        self.velocity[2] += ((random(seed) * 102 >> 16) - 51) as i16;
        self.yaw = self.yaw.wrapping_add(0x1518);
    }

    #[optimize(size)]
    fn launch(pos: [i32; 3], inner: [i32; 3], seed: &mut u32) -> Self {
        let jitter = |r: &mut u32| (random(r) * 6) >> 8;
        let pos = [pos[0] + jitter(seed) - 768, pos[1] + jitter(seed), pos[2] + jitter(seed) - 768];
        Self {
            pos,
            velocity: [0, -((random(seed) * 7 >> 16) + 6) as i16, 0],
            fall: -((random(seed) * 4 >> 16) + 3) as i8,
            remaining: 17,
            life: 16,
            yaw: (random(seed) >> 2) as i16,
            color: inner.map(|v| v as u8),
        }
    }
}

fn random(seed: &mut u32) -> i32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 16) as i32
}

// z_play reserves 0x55 soft-effect slots. Reserve Navi's trail separately
// so even a full set of flying drops cannot steal her next spark or RNG.
const GLINT_COUNT: usize = 0x55;
pub(crate) struct Glints {
    pub sparks: [Spark; GLINT_COUNT],
    seed: u32,
    next: usize,
    pub live: u8,
}

impl Glints {
    #[inline(never)]
    #[optimize(size)]
    fn add(&mut self, p: Spark) {
        let mut i = self.next;
        while self.sparks[i].remaining != 0 {
            i = (i + 1) % GLINT_COUNT;
            if i == self.next { break; }
        }
        self.live = self.live.max(p.remaining);
        self.sparks[i] = p;
        self.next = (i + 1) % GLINT_COUNT;
    }

    #[inline(never)]
    #[optimize(size)]
    fn tick(&mut self, clear: bool) {
        if self.live == 0 { return; }
        self.live = if clear { 0 } else { self.live - 1 };
        for p in &mut self.sparks {
            if clear { p.remaining = 0; } else { p.advance(&mut self.seed); }
        }
    }

    #[inline(never)]
    #[optimize(size)]
    fn fairy(&mut self, pos: [i32; 3], life: u8) {
        let mut p = Spark::launch(pos, [255,220,220], &mut self.seed);
        p.life = life;
        p.remaining = life + 1;
        self.add(p);
    }

    #[inline(never)]
    #[optimize(size)]
    fn pickup(&mut self, pos: [i32; 3]) {
        // SpawnSmall uses the item's upward 0.1 velocity and 0.01
        // acceleration. Both are randomized over the upper half in Q8.
        let rise = ((random(&mut self.seed) * 13 >> 16) + 13) as i16;
        let accel = ((random(&mut self.seed) * 1280 >> 16) + 1280 + 500) / 1000;
        let yaw = (random(&mut self.seed) >> 2) as i16;
        self.add(Spark {
            pos, velocity: [0, rise, 0], fall: accel as i8,
            remaining: 17, life: 16, yaw, color: [255,255,127],
        });
    }
}

// Single simulation thread. The renderer only borrows after update returns.
#[cfg(target_arch="mips")]
pub(crate) static mut GLINTS: Glints = unsafe { core::mem::zeroed() };

#[cfg(target_arch="mips")]
pub(crate) fn step_glints(clear: bool) {
    unsafe { (*core::ptr::addr_of_mut!(GLINTS)).tick(clear); }
}

#[cfg(target_arch="mips")]
pub(crate) fn fairy_glint(pos: [i32; 3], life: u8) {
    unsafe { (*core::ptr::addr_of_mut!(GLINTS)).fairy(pos, life); }
}

#[cfg(target_arch="mips")]
pub(crate) fn pickup_glint(pos: [i32; 3]) {
    unsafe { (*core::ptr::addr_of_mut!(GLINTS)).pickup(pos); }
}

#[test]
fn healing_and_pickup_glints_have_independent_trajectories_and_lifetimes() {
    let mut g: Glints = unsafe { core::mem::zeroed() };
    g.fairy([0;3], 16);
    g.fairy([0;3], 32);
    g.pickup([0;3]);
    assert_eq!(g.sparks[1].color, [255,220,220]);
    assert_eq!(g.sparks[2].color, [255,255,127]);
    let start = g.sparks[1].pos[1];
    for _ in 0..17 { g.tick(false); }
    assert_eq!(g.sparks[0].remaining, 0);
    assert_eq!(g.sparks[1].remaining, 16);
    assert_eq!(g.sparks[2].remaining, 0);
    assert!(g.sparks[1].pos[1] < start && g.sparks[2].pos[1] > 0);
    for _ in 0..16 { g.tick(false); }
    assert_eq!(g.live, 0);
    for _ in 0..GLINT_COUNT * 2 { g.pickup([0;3]); }
    assert_eq!(g.sparks.iter().filter(|p|p.remaining>0).count(),GLINT_COUNT);
    g.tick(true);
    assert!(g.sparks.iter().all(|p|p.remaining==0));
}

#[cfg(target_arch="mips")]
pub(crate) static mut TRAIL: [Spark; 17] = unsafe { core::mem::zeroed() };
#[cfg(target_arch="mips")]
static mut TRAIL_SEED: u32 = 1;

#[cfg(target_arch="mips")]
#[inline(never)]
#[optimize(size)]
fn advance_trail(clear: bool) {
    // SAFETY: one simulation thread, before any effect draws.
    unsafe {
        for p in &mut *core::ptr::addr_of_mut!(TRAIL) {
            if clear { p.remaining = 0; } else { p.advance(&mut *core::ptr::addr_of_mut!(TRAIL_SEED)); }
        }
    }
}

impl Navi {
    #[inline(never)]
    #[optimize(size)]
    fn sparkle(&self) {
        #[cfg(target_arch="mips")]
        // SAFETY: no renderer or other emitter holds the ring here.
        unsafe {
            TRAIL[self.timer as usize % 17] = Spark::launch(self.pos, self.inner, &mut *core::ptr::addr_of_mut!(TRAIL_SEED));
        }
    }
}

#[test]
fn trail_moves_falls_spins_and_retires() {
    let mut seed = 1;
    for _ in 0..64 {
        let mut p = Spark::launch([0;3], [255, 255, 0], &mut seed);
        assert!((-768..768).contains(&p.pos[0]) && (0..1536).contains(&p.pos[1]) && (-768..768).contains(&p.pos[2]));
        let (start, yaw) = (p.pos, p.yaw);
        assert_eq!(p.color, [255, 255, 0]);
        for n in 1..=17 {
            p.advance(&mut seed);
            assert_eq!(p.remaining, 17-n);
            assert_eq!(p.yaw, yaw.wrapping_add(0x1518i16.wrapping_mul(i16::from(n))));
            assert!(p.pos[1] < start[1]);
        }
        let end = p.pos;
        p.advance(&mut seed);
        assert_eq!(p.pos, end);
    }
}
