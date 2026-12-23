//! Kokiri Forest's steep slopes (`FLOOR_EFFECT_1`, `SurfaceType_GetFloorEffect`): `Player_HandleSlopes` after the floor check,
//! `Player_Action_SlideOnSlope` and its end. Walking up or across such a slope, `pushedSpeed` pushes Link down it (it joins his velocity
//! next tick); moving down it (his velocity within 0x3E80 of the slope's downward yaw, which a push or standing still soon gives) he
//! slips and slides, facing up or down the slope as he stood, until a floor without the effect stops him and the `slope_slip_end` clip
//! of his animation type plays as `Player_Action_Idle` does. The clips are the universal clip bank's (`oot-extract`'s
//! `slope_slip_specs`, 83..=90). `Player_ActionHandler_10` refuses the hops and the jump slash on these floors (`player.rs`).
//!
//! The Player image has no room for it: [`Player::slope_frame`] runs in the Sword image right after Link's tick (`scene_actors::sword`),
//! as the hop's flight does. So the slope's push and the slip come at the end of the tick the N64 does them in, after that tick's
//! action, and the slide moves him from the next tick on; the push's decay (`player.rs`) comes before the next move, as on the N64.
//! The Sword image emits the two foot puffs on dirt and sand. The sustained slip sound and the item
//! handler during a slide remain separate.
use super::{Action, Player, Skm, ANIM_LANDING_WAIT, ONE};
use crate::fixed;

/// `gPlayerAnim_link_normal_down_slope_slip` / `_up_slope_slip` (10 frames, looped).
const DOWN_SLIP: u8 = 83;
const UP_SLIP: u8 = 84;
/// `PLAYER_ANIMGROUP_down_slope_slip_end`: `_free`, plain, `_long` (19 frames); the `up` row follows.
const DOWN_SLIP_END: u8 = 85;
const UP_SLIP_END: u8 = 88;
/// `0x3E80`: past it from the downward yaw, Link is going up or across the slope.
const ACROSS: u16 = 0x3E80;

/// `COLPOLY_GET_NORMAL` of a normal's y, Q12.
#[inline(always)]
fn ny_q12(ny: i16) -> i32 {
    i32::from(ny) * ONE / 32767
}

impl Player {
    /// Player_HandleSlopes calls func_80832564 as the slide starts. The
    /// Lift owner has already updated once, so deliver the drop now, before
    /// drawing the first slip pose. Guard can request the same handoff.
    #[inline(always)]
    pub fn drop_after_movement(&mut self, _events: &super::Events) -> bool {
        #[cfg(feature = "moving-guard")]
        if _events.detach_carried { return true; }
        if self.carrying && self.action == Action::Slide {
            self.carrying = false;
            return true;
        }
        false
    }


    /// After Link's tick (the Sword image): `Player_HandleSlopes` on the ground, then the slide's tick. `bank` is the universal clip bank.
    #[inline(always)]
    pub fn slope_frame(&mut self, bank: Option<&Skm>, skm: &Skm) {
        let Some(bank) = bank.filter(|bank| bank.num_anims >= crate::sword::CLIP_BANK_ANIMS) else {
            if self.action == Action::Slide { self.idle_here(skm); }
            return;
        };
        if self.on_ground {
            if let Some(up) = self.handle_slopes() { self.start_slide(up, bank); }
        }
        if self.action == Action::Slide { self.action_slide(bank, skm); }
    }

    /// `Player_HandleSlopes`. The push half acts in every action but the slide and a cue; the slip (`Some(facing up the slope)`) starts
    /// from the ordinary, rolling and airborne actions and the slide's end (not a swing, a guard, a hurt reaction, a ledge, block or talk
    /// action).
    #[inline(always)]
    fn handle_slopes(&mut self) -> Option<bool> {
        let sliding = self.action == Action::Slide && self.av2 == 0;
        if self.floor_effect != 1 || sliding || self.action == Action::Cutscene {
            return None;
        }
        let n = self.floor_normal?;
        let vel_yaw = fixed::atan2s(self.vel_xz[1], self.vel_xz[0]);
        let down = fixed::atan2s(i32::from(n[2]), i32::from(n[0]));
        if down.wrapping_sub(vel_yaw).unsigned_abs() > ACROSS {
            // Up or across: pushed down the slope, (1 - ny) * 40 reached by steps of its square * 0.015, at least 1.2.
            let target = (ONE - ny_q12(n[1])) * 40;
            let step = (fixed::mul(target, target) * 15 / 1000).max(12 * ONE / 10);
            self.pushed_yaw = down;
            fixed::step_to(&mut self.pushed_speed, target, step);
            None
        } else if matches!(self.action, Action::Idle | Action::TurnInPlace | Action::Run | Action::Roll | Action::Fall | Action::Hop | Action::Slide) {
            // sFloorShapePitch >= 0: the floor rises the way he faces (Math_Atan2S(1, v) rounds -1/2048 < v < 0 to 0).
            let num = -((i32::from(n[0]) * fixed::sin(self.shape_yaw)) >> 12) - ((i32::from(n[2]) * fixed::cos(self.shape_yaw)) >> 12);
            Some(num >= 0 || -num * 2048 < i32::from(n[1]))
        } else {
            None
        }
    }

    /// The slip itself (`Player_SetupAction(Player_Action_SlideOnSlope)`): the loop of the way he faces, his speed and yaw from his velocity.
    #[inline(always)]
    fn start_slide(&mut self, up: bool, bank: &Skm) {
        self.setup_action(Action::Slide);
        self.av2 = 0;
        self.ledge_bank_pose = true;
        self.slope_up = up;
        self.end_air_move();
        self.anim.play_loop(bank, if up { UP_SLIP } else { DOWN_SLIP });
        // sqrtf(SQ(velocity.x) + SQ(velocity.z)): halved first, so the squares stay in 32 bits.
        self.speed_xz = fixed::hypot(self.vel_xz[0] >> 1, self.vel_xz[1] >> 1) << 1;
        self.yaw = fixed::atan2s(self.vel_xz[1], self.vel_xz[0]);
    }

    /// `Player_Action_SlideOnSlope`, then (`av2` 1) the end clip under `Player_Action_Idle` (`func_8083A098`; its handlers run in Link's
    /// tick, `Player::idle_handlers`).
    #[inline(always)]
    fn action_slide(&mut self, bank: &Skm, skm: &Skm) {
        if self.av2 != 0 {
            if self.anim.update() {
                self.idle_here(skm);
            }
            return;
        }
        self.anim.update();
        let Some(n) = self.floor_normal else {
            // func_80837B9C: no floor, the fall in the landing_wait loop.
            self.setup_action(Action::Fall);
            self.anim.play_loop(skm, ANIM_LANDING_WAIT);
            self.av2 = 1;
            return;
        };
        let ny = ny_q12(n[1]);
        let mut down = fixed::atan2s(i32::from(n[2]), i32::from(n[0]));
        let shape_target = if self.slope_up { down.wrapping_add(i16::MIN) } else { down };
        if self.speed_xz < 0 {
            down = down.wrapping_add(i16::MIN);
        }
        // (1 - ny) * 40 clamped to 0..10, rising by its square * 0.015 (at least 1), falling by ny * 0.01; off the slope it stops at ny * 10.
        let mut target = fixed::clamp((ONE - ny) * 40, 0, 10 * ONE);
        let incr = (fixed::mul(target, target) * 15 / 1000).max(ONE);
        let mut decr = ny / 100;
        if self.floor_effect != 1 {
            target = 0;
            decr = ny * 10;
        }
        if fixed::asym_step_to(&mut self.speed_xz, target, incr, decr) && target == 0 {
            let variant = match self.anim_type { 1 | 2 => 1, 3 => 2, _ => 0 };
            self.anim.play_once(bank, if self.slope_up { UP_SLIP_END } else { DOWN_SLIP_END } + variant);
            self.av2 = 1;
        }
        fixed::smooth_step_to_s(&mut self.yaw, down, 10, 4000, 800);
        fixed::scaled_step_to_s(&mut self.shape_yaw, shape_target, 2000);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, LedgeTick};
    use super::*;
    use crate::collision::Col;

    fn words(var: &str) -> Vec<u32> {
        let raw = std::fs::read(std::env::var(var).unwrap()).unwrap();
        raw.chunks(4).map(|b| { let mut w = [0u8; 4]; w[..b.len()].copy_from_slice(b); u32::from_le_bytes(w) }).collect()
    }
    fn bytes(words: &[u32]) -> &[u8] {
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
    }
    /// One Kokiri gameplay tick with the universal clip bank (and the sword's tick when `melee`), as `moves_tick` in `player.rs`.
    fn tick(player: &mut Player, input: &Input, col: &Col, skm: &Skm, clips: &Skm, melee: Option<crate::sword::Tick<'_, '_>>) {
        let ledge = LedgeTick { bank: Some(clips), bank_free: false, in_hand: true, leased: false };
        player.update_tick_focus_background(input, 0, Some(col), skm, None, None, melee, None, None, Some(ledge));
        // The Sword owner's frame runs the slope after the tick (`scene_actors::sword`, not part of this host crate).
        player.slope_frame(Some(clips), skm);
    }
    /// The centroid of a cooked Kokiri Forest floor poly (`spot04_scene.col`), on it.
    fn centroid(col: &Col, poly: u16) -> [i32; 3] {
        let p = col.polys()[usize::from(poly)];
        let v = |i: u16| col.vertices()[usize::from(i & 0x1FFF)];
        let [a, b, c] = [v(p.v0), v(p.v1), v(p.v2)];
        let (x, y, z) = ((a.x as i32 + b.x as i32 + c.x as i32) / 3, (a.y as i32 + b.y as i32 + c.y as i32) / 3, (a.z as i32 + b.z as i32 + c.z as i32) / 3);
        let (floor, under) = col.entity_floor(x, y + 50, z).unwrap();
        assert_eq!(under, poly);
        [x, floor, z]
    }

    /// Kokiri Forest's poly 1409 (Deku Tree side) is a FLOOR_EFFECT_1 slope (normal -1508, 21958, -24275: down towards -z). On it with Z held,
    /// A and the stick back does not backflip (Player_ActionHandler_10); the slope pushes him and he slips. The A presses while he slides
    /// do not hop him either.
    #[test]
    fn hops_are_refused_on_a_kokiri_slope_and_the_push_slips_him() {
        let (col_words, skm_words) = (words("OOT_CRAWL_COL"), words("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&col_words)).unwrap();
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips = Skm::new(&clips_bytes).unwrap();
        assert_eq!(clips.num_anims, crate::sword::CLIP_BANK_ANIMS, "the clip bank with the slope clips (cook it fresh)");
        let bank_bytes = std::fs::read(std::env::var("OOT_TARGETED_SWORD_BANK").unwrap()).unwrap();
        let bank = crate::sword::Bank::parse(&bank_bytes).unwrap();
        assert_eq!(col.surface(1409).floor_effect(), 1);
        let start = centroid(&col, 1409);
        let mut player = Player::new(start, 0);
        let mut sword = crate::sword::Sword::new();
        sword.moves = Some(unsafe { core::mem::transmute::<Skm<'_>, Skm<'static>>(clips) });
        let back = Input { stick_x: 0, stick_y: -60, a_press: true, ..Input::default() };
        let melee = crate::sword::Tick { sword: &mut sword, bank: &bank, edges: 0, buttons: [0xff; 4], stick: &crate::player_items::Stick::new(), held: false, equipped: true, gameplay_owned: true,
            targeting: true, hostile: false, outdoors: true };
        tick(&mut player, &back, &col, &skm, &clips, Some(melee));
        assert!(player.on_ground);
        assert_eq!(player.floor_effect, 1);
        assert!(player.action != Action::Hop, "no backflip on a steep slope");
        assert!(player.pushed_speed > 0, "the slope pushes him down it");
        let mut slid = None;
        for t in 0..4 {
            tick(&mut player, &Input::default(), &col, &skm, &clips, None);
            if player.action == Action::Slide { slid = Some(t); break; }
        }
        assert!(slid.is_some(), "the push turns into the slide at once");
        assert!(matches!(player.anim.anim, UP_SLIP | DOWN_SLIP));
        assert!(player.uses_ledge_pose());
        let mut ended = false;
        for _ in 0..12 {
            tick(&mut player, &back, &col, &skm, &clips, None);
            ended |= player.action == Action::Slide && player.av2 == 1;
            assert!(player.action != Action::Hop);
        }
        assert!(!ended && player.pos_units()[2] < start[2] - 20, "still going down the slope, towards -z");
    }

    /// Kokiri Forest's poly 235 (normal -11431, 20502, 22862), on the slope at the foot of the Know-It-All Brothers' house: standing on
    /// it facing up it (yaw 27922, the start of tests/journey-kokiri-slope-slide.toml), Link slips backwards (up_slope_slip), slides down to
    /// the ground (120, no effect), stops, plays up_slope_slip_end and is idle there, still facing up the slope.
    #[test]
    fn link_slides_down_to_the_ground_and_stops() {
        let (col_words, skm_words) = (words("OOT_CRAWL_COL"), words("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&col_words)).unwrap();
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips = Skm::new(&clips_bytes).unwrap();
        let start = centroid(&col, 235);
        let mut player = Player::new(start, 27922);
        let mut slid = false;
        let mut ended = false;
        for _ in 0..80 {
            tick(&mut player, &Input::default(), &col, &skm, &clips, None);
            if !slid && player.action == Action::Slide { assert_eq!(player.anim.anim, UP_SLIP); slid = true; }
            if player.action == Action::Slide && player.av2 == 1 {
                assert_eq!(player.anim.anim, UP_SLIP_END);
                assert!(player.uses_ledge_pose());
                ended = true;
            }
            assert!(player.action != Action::Fall, "he stays on the ground");
            if ended && player.action == Action::Idle { break; }
        }
        assert!(slid && ended && player.action == Action::Idle, "the slide ends with its end clip, then idle");
        assert!(!player.uses_ledge_pose());
        assert_eq!((player.floor_effect, player.pos_units()[1]), (0, 120), "on the ground at the foot of the slope");
        assert!(player.pos_units()[2] > start[2] + 20, "down the slope, towards +z: {start:?} -> {:?}", player.pos_units());
        // The last slide tick steps his shape 3000 towards the flat floor's "up" (0x8000; Math_Atan2S(0, 0) is 0), as the N64 does.
        assert!(player.shape_yaw.wrapping_sub(27922).unsigned_abs() < 0x1000, "still facing up the slope");
    }

    #[test]
    fn slipping_releases_cargo_once_on_the_first_slide_frame() {
        let (col_words, skm_words) = (words("OOT_CRAWL_COL"), words("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&col_words)).unwrap();
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips = Skm::new(&clips_bytes).unwrap();
        let start = centroid(&col, 1409);
        // Facing -z (yaw 0x8000), the stick pushing that way (camera yaw 0: stick down is -z).
        let mut player = Player::new(start, i16::MIN);
        let down = Input { stick_x: 0, stick_y: -60, ..Input::default() };
        player.carrying = true;
        let events = super::super::Events::default();
        for _ in 0..6 {
            tick(&mut player, &down, &col, &skm, &clips, None);
            if player.action == Action::Slide {
                assert!(player.drop_after_movement(&events));
                assert!(!player.carrying);
                assert!(!player.drop_after_movement(&events));
                return;
            }
            assert!(!player.drop_after_movement(&events));
            assert!(player.carrying);
        }
        panic!("Link did not slip on the Forest slope");
    }

    /// Running down a slope facing down it: the slip is `down_slope_slip`, his speed climbs towards (1 - ny) * 40 (at most 10).
    #[test]
    fn running_down_a_slope_slips_facing_down_it() {
        let (col_words, skm_words) = (words("OOT_CRAWL_COL"), words("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&col_words)).unwrap();
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips = Skm::new(&clips_bytes).unwrap();
        let start = centroid(&col, 1409);
        // Facing -z (yaw 0x8000), the stick pushing that way (camera yaw 0: stick down is -z).
        let mut player = Player::new(start, i16::MIN);
        let down = Input { stick_x: 0, stick_y: -60, ..Input::default() };
        let mut seen = false;
        for _ in 0..6 {
            tick(&mut player, &down, &col, &skm, &clips, None);
            if player.action == Action::Slide { seen = true; break; }
        }
        assert!(seen, "he slips");
        assert_eq!(player.anim.anim, DOWN_SLIP);
        let mut top = 0;
        for _ in 0..8 {
            tick(&mut player, &down, &col, &skm, &clips, None);
            if player.action != Action::Slide || player.av2 != 0 { break; }
            top = top.max(player.speed_xz);
        }
        assert!(top > 0 && top <= 10 * ONE, "{top}");
    }

    /// Standing still facing up the slope (+z), the push becomes the slip a tick later and he slides backwards in `up_slope_slip`,
    /// facing up it all the way (his shape yaw stays the slope's upward yaw).
    #[test]
    fn standing_on_a_slope_facing_up_it_slips_backwards() {
        let (col_words, skm_words) = (words("OOT_CRAWL_COL"), words("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&col_words)).unwrap();
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips = Skm::new(&clips_bytes).unwrap();
        let mut player = Player::new(centroid(&col, 1409), 0);
        tick(&mut player, &Input::default(), &col, &skm, &clips, None);
        assert_eq!((player.action, player.pushed_yaw.unsigned_abs() > 0x7000), (Action::Idle, true), "pushed down (-z) first");
        tick(&mut player, &Input::default(), &col, &skm, &clips, None);
        assert_eq!((player.action, player.anim.anim, player.slope_up), (Action::Slide, UP_SLIP, true));
        for _ in 0..4 { tick(&mut player, &Input::default(), &col, &skm, &clips, None); }
        assert!(player.shape_yaw.unsigned_abs() < 0x1000, "still facing up the slope: {:#x}", player.shape_yaw);
        assert!(player.yaw.unsigned_abs() > 0x7000, "moving down it: {:#x}", player.yaw);
    }

    /// From the foot of poly 235 (where the slide above stops), running up the slope with the camera behind him: the push grows on the
    /// slope, his velocity turns down it and he slips back down (the journey's walk-up leg).
    #[test]
    fn running_up_the_slope_is_pushed_back_down() {
        let (col_words, skm_words) = (words("OOT_CRAWL_COL"), words("OOT_CRAWL_SKM"));
        let col = Col::new(bytes(&col_words)).unwrap();
        let skm = Skm::new(bytes(&skm_words)).unwrap();
        let clips_bytes = std::fs::read(std::env::var("OOT_CLIP_BANK").unwrap()).unwrap();
        let clips = Skm::new(&clips_bytes).unwrap();
        let mut player = Player::new([-1096, 120, 535], 27922);
        let up = Input { stick_x: 0, stick_y: 60, ..Input::default() };
        let (mut pushed, mut slipped, mut top) = (false, None, 120);
        for t in 0..60 {
            let ledge = LedgeTick { bank: Some(&clips), bank_free: false, in_hand: true, leased: false };
            player.update_tick_focus_background(&up, 27922, Some(&col), &skm, None, None, None, None, None, Some(ledge));
            player.slope_frame(Some(&clips), &skm);
            pushed |= player.pushed_speed > 0;
            top = top.max(player.pos_units()[1]);
            if player.action == Action::Slide { slipped = Some(t); break; }
        }
        assert!(pushed, "the slope pushes him while he runs up it");
        assert!(slipped.is_some(), "he slips back down");
        assert!(top > 120 && top < 150, "he gets part of the way up ({top})");
    }
}
