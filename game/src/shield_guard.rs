//! Ordinary child, grounded non-target defense action and original pose.
//! The guard bank is late gameplay data; collision snapshots retain no borrow.
use crate::{fixed, player::{Player, Input, Action, AnimPlayer}, shield::{self, Equipment, Context, Motion, Phase},
    skeleton::{Skm, Pose, LimbOverride}, shield_collision::{self, Frame}};

/// Borrowed services for the native action point inside the Player tick.
pub struct Tick<'a,'data> {
    pub equipment: Equipment,
    pub bank: Option<&'a Skm<'data>>,
    pub r_held: bool,
    pub gameplay_owned: bool,
    pub parallel: bool,
    pub focus: bool,
    pub sword_in_hand: bool,
    /// A Deku Stick is in Link's hand: R kneels (the `_free` clips, no shield raised) instead of holding the shield (`Player_ActionHandler_11` with animation type 3).
    pub stick_out: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Interrupt {
    Locked,
    Talk,
    Lowering,
    Recoil,
}

/// Upper action that processed C buttons this tick, before the defense
/// action rechecked R or changed its pose.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemUse { Free, Melee, Locked }

pub struct Guard {
    pub state: shield::Shield,
    pub animation: AnimPlayer,
    pub pitch: i16,
    pub yaw: i16,
    pub collision: Frame,
    model_type: u8,
    pending_hit: Option<shield_collision::Hit>,
    hit_active: bool,
    #[cfg(feature = "guard-stab")]
    parry_frame: Option<i32>,
    #[cfg(feature = "moving-guard")]
    pub(crate) upper: crate::target_guard::State,
    #[cfg(feature = "moving-guard")]
    pub(crate) upper_bank: Skm<'static>,
}
#[cfg(feature = "guard-stab")]
#[path = "guard_stab.rs"]
mod guard_stab;

impl Guard {
    pub fn new(_origin: [i32; 3]) -> Self {
        Self { state:shield::Shield::new(), animation:AnimPlayer::new(), pitch:0,yaw:0,
            #[cfg(feature = "guard-stab")]
            parry_frame: None,
            #[cfg(feature = "moving-guard")]
            upper: crate::target_guard::State::default(),
            #[cfg(feature = "moving-guard")]
            upper_bank: crate::target_guard::embedded(),
            collision:Frame::EMPTY, model_type:0, pending_hit:None, hit_active:false }
    }
    pub fn owns_player(&self) -> bool { self.state.phase != Phase::Back }
    /// Player_Action_80843188 checks Handler_2 through func_80842964
    /// after the enter clip. A recoil or hit must finish its own action
    /// before WaitForPutAway suspends the normal Player update.
    #[inline]
    pub fn can_accept_drop(&self, hurt:&crate::player_hit::Hurt) -> bool {
        #[cfg(feature = "guard-stab")]
        if self.stabbing() { return false; }
        self.state.phase != Phase::Enter && !self.hit_active && !hurt.owns_player() && !hurt.player_dead_flag()
    }
    pub fn shielding(&self) -> bool { self.state.shielding() && !self.hit_active }
    /// A shield can protect the body without taking the locomotion action.
    pub fn defending(&self) -> bool {
        #[cfg(feature = "moving-guard")]
        if self.upper.shielding() {return true;}
        self.shielding()
    }
    pub fn bank_valid(bank: &Skm<'_>) -> bool {
        #[cfg(feature = "guard-stab")]
        let expected: &[u16] = &[5,20,5,2,20,5,9,5];
        #[cfg(not(feature = "guard-stab"))]
        let expected: &[u16] = &[5,20,5,2,20,5,9];
        crate::player_hit::clip_bank_matches(bank,expected)
    }
    /// Drop the action and its registered quad immediately. Damage, scripted
    /// actions, item presentations and conversation replace defense without a release.
    pub fn cancel_for_body_hit(&mut self) {
        #[cfg(feature = "moving-guard")]
        { self.upper = crate::target_guard::State::default(); }
        self.state.phase=Phase::Back;self.hit_active=false;self.pending_hit=None;
        self.collision.shield=None;
    }
    /// CollisionCheck runs after actors. Player consumes this copied result
    /// next tick. A hard shield result overrides any simultaneous body hit.
    pub fn record_hit(&mut self, hit: shield_collision::Hit) {
        if matches!(hit,shield_collision::Hit::BodyOcOnly) {return;}
        if !matches!(self.pending_hit,Some(shield_collision::Hit::Bounce{..})) {
            self.pending_hit=Some(hit);
        }
    }
    pub fn has_bounce(&self)->bool {matches!(self.pending_hit,Some(shield_collision::Hit::Bounce{..}))}
    #[cfg(feature = "moving-guard")]
    pub(crate) fn consume_upper_bounce(&mut self) {
        if self.has_bounce() { self.pending_hit = None; }
    }
    pub fn take_body_hit(&mut self) -> bool {
        if matches!(self.pending_hit,Some(shield_collision::Hit::BodyHit)) {
            self.pending_hit=None;true
        } else {false}
    }
    /// One Player-overlay action for all movement and damage paths. Snapshot
    /// interrupt eligibility before the action rechecks R and advances its pose.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", inline(never))]
    pub(crate) fn update(&mut self, player: &mut Player, input: &Input, input_yaw: i16, services: &Tick<'_, '_>) -> Interrupt {
        // Active defense checks Talk before R. During lowering, Idle
        // instead checks R first (sActionHandlerListIdle, z_player.c:4199).
        // Player_TryActionInterrupt checks recoil BEFORE updating the clip.
        // z_player.c:9165 sets SHIELDING around Player_UpdateUpperBody,
        // including the release tick. A recoil runs no upper action before
        // Player_TryActionInterrupt's final four frames (4343,9267).
        player.guard_items = if self.has_bounce() || (self.hit_active && !self.recoil_interruptible()) {
            ItemUse::Locked
        } else if self.shielding() {
            ItemUse::Melee
        } else {
            ItemUse::Free
        };
        let interrupt = if !services.gameplay_owned || services.focus || player.guard_items == ItemUse::Locked {
            Interrupt::Locked
        } else if player.guard_items == ItemUse::Melee {
            Interrupt::Talk
        } else if services.r_held || services.parallel || !player.on_ground {
            Interrupt::Locked
        } else if self.hit_active {
            Interrupt::Recoil
        } else if self.state.phase == Phase::Release {
            Interrupt::Lowering
        } else {
            Interrupt::Locked
        };
        self.tick(player, input, input_yaw, services.equipment, services.bank, services.r_held,
            services.gameplay_owned, services.parallel, services.focus, services.sword_in_hand, services.stick_out);
        #[cfg(feature = "guard-stab")]
        if self.stabbing() { return Interrupt::Locked; }
        interrupt
    }

    #[inline]
    fn recoil_interruptible(&self) -> bool {
        self.animation.end_frame - 4 * fixed::ONE <= self.animation.frame
    }

    /// The lowering pose remains visible until completion or interruption. Entry
    /// is unavailable during scripts, item-get, targeting, airborne or attacks.
    #[cfg_attr(target_arch = "mips", inline(always))]
    pub fn tick(&mut self, player:&mut Player, input:&Input, input_yaw:i16,
        equipment:Equipment, bank:Option<&Skm<'_>>, r:bool, gameplay_owned:bool,
        parallel:bool, focus:bool, sword_in_hand:bool, stick_out:bool) {
        if matches!(self.pending_hit,Some(shield_collision::Hit::Bounce{..})) {
            self.pending_hit=None;
            if equipment.deku && gameplay_owned && self.owns_player() {
                if let Some(bank)=bank {
                    // z_player.c4880: guarded hard AC bounce plays the original
                    // defense_hit and sets native recoil -18 facing model yaw.
                    self.animation.play_once(bank,6);self.hit_active=true;
                    player.speed_xz=-18*fixed::ONE;player.yaw=player.shape_yaw;
                }
            }
        }
        if self.hit_active && equipment.deku && gameplay_owned {
            // Player_Action_808435C4 owns recoil, not the defense action.
            // Player_SetupAction cleared SHIELDING, so no shield AC or upper
            // guard aim is registered until native defense is restored.
            let window=self.recoil_interruptible();
            let ordinary=player.on_ground&&!parallel&&!focus;
            let resume=window && ordinary && (r || input.stick_x!=0 || input.stick_y!=0);
            if resume || self.animation.frame==self.animation.end_frame {
                self.hit_active=false;self.state.phase=Phase::Enter;
                self.pitch=0;self.yaw=0;
                if let Some(bank)=bank {
                    self.animation.play_once(bank,self.model_type);
                    self.animation.set_frame(self.animation.end_frame);
                }
            } else {self.animation.update();}
            player.action=Action::Guard;
            return;
        }
        self.hit_active=false;
        #[cfg(feature = "guard-stab")]
        let was_terminal = self.animation.frame == self.animation.end_frame;
        let finished=if self.owns_player(){self.animation.update()}else{false};
        #[cfg(feature = "guard-stab")]
        if self.animation.anim == 7 && self.state.phase == Phase::Hold && equipment.deku && gameplay_owned {
            if let Some(bank) = bank.filter(|b| b.num_anims == 8) {
                // LinkAnimation_Once tests completion before advancing.
                if !was_terminal && self.parry_frame.is_none() {
                    // Action_80843188 still aims, but skips Handler 11 until completion.
                    self.aim(player,input,input_yaw);
                    player.action=Action::Guard;
                    return;
                }
                if was_terminal { self.animation.play_loop(bank,self.model_type+1); }
            }
        }
        let context=Context {grounded:player.on_ground,
            action_allowed:matches!(player.action,Action::Idle|Action::Run|Action::TurnInPlace|Action::Guard|Action::GuardEnter),
            friendly_or_parallel:parallel,focus_actor:focus,gameplay_owned,
            resources_ready:bank.map_or(false,Self::bank_valid)};
        let motion=self.state.update(equipment,context,r,finished,sword_in_hand);
        if let (Some(bank), Some(next)) = (bank, motion) {
            // Restore hands control back without selecting a clip. Keep it
            // outside the animation selector: a four-way jump table here
            // would put addresses inside the Player overlay in resident data.
            if !self.owns_player() {
                self.hit_active=false;
                if matches!(player.action,Action::Guard|Action::GuardEnter) {player.action=Action::Idle;}
            } else if next == Motion::HoldLoop {
                self.animation.play_loop(bank,self.model_type+1);
            } else {
                // Player_SetModelsForHoldingShield selects the shield clips
                // before entry even with a stowed sword. Stick uses free clips.
                let entering = next == Motion::EnterAtLast;
                if entering {
                    self.model_type=if stick_out{0}else{3};self.pitch=0;self.yaw=0;
                }
                self.animation.play_once(bank,self.model_type + if entering {0} else {2});
                if entering { self.animation.set_frame(self.animation.end_frame); }
            }
        }
        if self.state.phase==Phase::Hold { self.aim(player,input,input_yaw); }
        if self.owns_player(){
            // Entry action is selected after movement integration, without
            // executing the next frame's defense deceleration early.
            player.action=if matches!(motion,Some(Motion::EnterAtLast)){Action::GuardEnter}else{Action::Guard};
        }
    }
    #[cfg_attr(target_arch = "mips", inline(never))]
    fn aim(&mut self,player:&Player,input:&Input,input_yaw:i16) {
            // Player_Action_80843188: camera-relative stick aim, positive pitch
            // cap3500, native quarter-error/minimum scaled steps100/50.
            let delta=player.shape_yaw.wrapping_sub(input_yaw);
            let sx=input.stick_x*-120;let sy=input.stick_y*100;
            let target_pitch=(fixed::mul(sx,fixed::sin(delta))+fixed::mul(sy,fixed::cos(delta))).min(3500)as i16;
            let target_yaw=(fixed::mul(sx,fixed::cos(delta))-fixed::mul(sy,fixed::sin(delta)))as i16;
            let step_pitch=(i32::from(target_pitch.wrapping_sub(self.pitch)).abs()/4).max(100);
            let step_yaw=(i32::from(target_yaw.wrapping_sub(self.yaw)).abs()/4).max(50);
            fixed::scaled_step_to_s(&mut self.pitch,target_pitch,step_pitch as i16);
            fixed::scaled_step_to_s(&mut self.yaw,target_yaw,step_yaw as i16);
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[optimize(size)]
    pub fn compute_pose(&self, bank:&Skm<'_>, player:&Player, pose:&mut Pose)->bool {
        let Some(joints)=bank.frame(self.animation.anim as usize,(self.animation.frame.max(0)>>12)as usize)else{return false;};
        pose.root_scale=2621;
        // Native upper limb matrix multiplies Y then X BEFORE local joint ZYX.
        let rotation=if self.hit_active {psx_gte::math::Mat3I16::IDENTITY}
            else {crate::skeleton::euler_zyx((0,self.yaw,0))
                .mul(&crate::skeleton::euler_zyx((self.pitch,0,0)))};
        pose.compute_joint_table_overrides(bank,joints,&crate::skeleton::rot_y16(player.shape_yaw),
            &[LimbOverride{limb:9,rotation,translation:[0;3]}])
    }
    /// Called in the game-update domain, after actor updates, independent of
    /// GPU presentation. The consumer records hits for the NEXT actor tick.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    pub fn register_tick(&mut self, bank:Option<&Skm<'_>>, player:&Player,
        _previous_pose:&Pose, _body_enabled:bool) {
        self.register_pose(bank,player,&mut Pose::collision_scratch(),false)
    }

    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[inline(never)]
    pub(crate) fn register_pose(&mut self, bank:Option<&Skm<'_>>, player:&Player,
        pose:&mut Pose, guarded_blade:bool) {
        let cylinder=player.body_cylinder();
        let body=Some(shield_collision::Body::from_cylinder(cylinder));
        // A two-handed Deku Stick uses the free defense clips (base 0).
        // SHIELDING still shortens the body, but z_player_lib.c only registers
        // this quad on RH_SHIELD. The back quad is child Hylian Shield only.
        let raised=self.model_type==3;
        let posed=self.shielding() && (raised||guarded_blade)
            && bank.is_some_and(|bank| self.compute_pose(bank,player,pose));
        if !posed {pose.num_limbs=0;}
        let shield=shield_collision::right_hand(pose,player.pos,posed && raised);
        self.collision=Frame{shield,body,body_ac_enabled:cylinder.ac};
    }
}

/// Use the same bank shape in the fixtures as in the corresponding guest.
#[cfg(test)]
pub(crate) fn test_bank() -> Skm<'static> {
    #[cfg(not(feature = "guard-stab"))]
    {
        #[repr(C,align(4))] struct Aligned<const N:usize>([u8;N]);
        static BYTES:Aligned<{include_bytes!("../../data/guard.skm").len()}>=Aligned(*include_bytes!("../../data/guard.skm"));
        Skm::new(&BYTES.0).unwrap()
    }
    #[cfg(feature = "guard-stab")]
    {
        static BANK: std::sync::OnceLock<std::vec::Vec<u8>> = std::sync::OnceLock::new();
        Skm::new(BANK.get_or_init(|| std::fs::read(std::env::var_os("OOT_CROUCH_BANK").unwrap()).unwrap())).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::test_bank as bank;
    fn equip()->Equipment { Equipment{deku:true,kokiri_on_b:true} }

    fn body_and_room() -> (Skm<'static>, crate::collision::Col<'static>) {
        #[repr(align(4))]
        struct Aligned<const N: usize>([u8; N]);
        static BODY: Aligned<{include_bytes!("../../data/link.skm").len()}> = Aligned(*include_bytes!("../../data/link.skm"));
        static ROOM: Aligned<{include_bytes!("../../data/scenes/spot04_scene.col").len()}> = Aligned(*include_bytes!("../../data/scenes/spot04_scene.col"));
        (Skm::new(&BODY.0).unwrap(), crate::collision::Col::new(&ROOM.0).unwrap())
    }

    #[test]
    fn first_lowering_tick_takes_idle_movement_without_stealing_aim_or_recoil() {
        let (body, room) = body_and_room();
        let bank = bank();
        for drawn in [false, true] {
            for (stick, r, bounce, talk, expected) in [
                (0, false, false, false, Action::Guard),
                (60, true, false, false, Action::Guard),
                (60, false, true, false, Action::Guard),
                (60, false, false, false, Action::Run),
                (10, false, false, false, Action::TurnInPlace),
                (60, false, false, true, Action::Talk),
            ] {
                let mut player = Player::new([65, 0, -235], 0);
                let mut guard = Guard::new(player.pos);
                let tick = |p: &mut Player, g: &mut Guard, r_held, stick_y| {
                    p.update_with_guard(&Input { stick_y, ..Default::default() }, 4096, Some(&room), &body, g,
                        Tick { equipment:equip(), bank:Some(&bank), r_held, gameplay_owned:true,
                            parallel:false, focus:false, sword_in_hand:drawn, stick_out:false });
                    g.register_tick(Some(&bank), p, &Pose::new(), true);
                };
                for _ in 0..4 { tick(&mut player, &mut guard, false, 0); }
                for _ in 0..3 { tick(&mut player, &mut guard, true, 60); }
                assert!(guard.shielding() && guard.collision.shield.is_some());
                assert_eq!(player.action, Action::Guard);
                if bounce {
                    guard.record_hit(shield_collision::Hit::Bounce {
                        shield_matrix_yaw:0, point:[crate::nf::W::ZERO;3]
                    });
                    for _ in 0..3 { tick(&mut player, &mut guard, false, 0); }
                    assert!(guard.hit_active && guard.recoil_interruptible());
                } else {
                    tick(&mut player, &mut guard, false, 60);
                    assert_eq!(guard.state.phase, Phase::Release);
                    assert_eq!(player.action, Action::Guard);
                }
                if talk {
                    player.offer_talk(crate::player::TalkOffer {
                        actor:17, text_id:0x1033, npc:true, xz_dist:30, auto:true
                    });
                }
                tick(&mut player, &mut guard, r, stick);
                assert_eq!(player.action, expected, "drawn={drawn}, stick={stick}, R={r}, bounce={bounce}");
                assert_eq!(guard.owns_player(), expected == Action::Guard);
                assert_eq!(guard.collision.shield.is_some(), bounce || r);
                if expected == Action::Run {
                    assert_eq!(player.shape_yaw, 4096);
                    tick(&mut player, &mut guard, false, stick);
                    assert!(player.speed_xz > 0);
                }
            }
        }
    }

    #[test]
    fn stowed_sword_roll_needs_a_fresh_forward_press_after_release() {
        let (body, room) = body_and_room();
        let bank = bank();
        for (a_press, stick_y, expected) in [
            (true, 60, Action::Roll),
            (false, 60, Action::Run),
            (true, 0, Action::Guard),
        ] {
            let mut player = Player::new([65, 0, -235], 0);
            let mut guard = Guard::new(player.pos);
            let mut tick = |r_held, input:Input| {
                player.update_with_guard(&input, 0, Some(&room), &body, &mut guard,
                    Tick { equipment:equip(), bank:Some(&bank), r_held, gameplay_owned:true,
                           parallel:false, focus:false, sword_in_hand:false, stick_out:false });
            };
            for _ in 0..4 { tick(false, Input::default()); }
            for _ in 0..3 { tick(true, Input::default()); }
            tick(false, Input { a_press:!a_press, a_held:!a_press, ..Input::default() });
            tick(false, Input { a_press, a_held:true, stick_y, ..Input::default() });
            assert_eq!(player.action, expected);
            assert_eq!(guard.owns_player(), expected == Action::Guard);
        }
    }

    #[test]
    fn guard_talk_interrupts_active_hold_or_lowering_but_not_recoil() {
        let (body, room) = body_and_room();
        let bank = bank();
        let tick = |player: &mut Player, guard: &mut Guard, r, a| {
            player.update_with_guard(&Input { a_press:a, a_held:a, ..Default::default() }, 0, Some(&room), &body, guard,
                Tick { equipment:equip(), bank:Some(&bank), r_held:r, gameplay_owned:true,
                    parallel:false, focus:false, sword_in_hand:false, stick_out:false })
        };
        let offer = crate::player::TalkOffer { actor:17, text_id:0x1033, npc:true, xz_dist:30, auto:false };
        for (ticks, r, bounce) in [(1,true,false), (5,true,false), (5,false,false), (5,true,true)] {
            let mut player = Player::new([65,0,-235], 0);
            let mut guard = Guard::new(player.pos);
            for _ in 0..4 { tick(&mut player, &mut guard, false, false); }
            for _ in 0..ticks {
                player.offer_talk(offer);
                assert!(tick(&mut player, &mut guard, true, false).talk.is_none());
            }
            assert!(guard.shielding());
            guard.register_tick(Some(&bank), &player, &Pose::new(), true);
            assert!(guard.collision.shield.is_some());
            if bounce {
                guard.record_hit(shield_collision::Hit::Bounce { shield_matrix_yaw:0, point:[crate::nf::W::ZERO;3] });
            }
            player.offer_talk(offer);
            let events = tick(&mut player, &mut guard, r, true);
            if bounce {
                assert!(events.talk.is_none());
                assert!(guard.hit_active);
            } else {
                assert_eq!(events.talk, Some((17, 0x1033)));
                assert_eq!(player.action, Action::Talk);
                assert_eq!(player.anim.frame, 0);
                assert!(!guard.owns_player());
                assert!(guard.collision.shield.is_none());
            }
        }
        let mut player = Player::new([65,0,-235], 0);
        let mut guard = Guard::new(player.pos);
        for _ in 0..4 { tick(&mut player, &mut guard, false, false); }
        for _ in 0..3 { tick(&mut player, &mut guard, true, false); }
        player.offer_talk(offer);
        assert!(tick(&mut player, &mut guard, true, false).talk.is_none());
        // Offers expire each update. An empty A press cannot consume an old one.
        assert!(tick(&mut player, &mut guard, true, true).talk.is_none());
        assert!(guard.shielding());
        tick(&mut player, &mut guard, false, false);
        assert_eq!(guard.state.phase, Phase::Release);
        // Lowering plays on Idle. Its first tick accepts a fresh offer.
        player.offer_talk(offer);
        assert_eq!(tick(&mut player, &mut guard, false, true).talk, Some((17, 0x1033)));
        assert_eq!(player.action, Action::Talk);
        assert!(!guard.owns_player());
    }
    #[test]
    fn re_guard_during_lowering_wins_over_talk_and_restores_the_quad() {
        let bank = bank();
        let mut p = Player::new([0;3], 0);
        let mut guard = Guard::new(p.pos);
        let tick = |p:&mut Player, g:&mut Guard, r_held, a_press| {
            p.on_ground = true;
            let input = Input { a_press, a_held:a_press, ..Input::default() };
            p.update_with_guard(&input, 0, None, &bank, g,
                Tick {equipment:equip(), bank:Some(&bank), r_held, gameplay_owned:true,
                      parallel:false, focus:false, sword_in_hand:false, stick_out:false})
        };
        tick(&mut p, &mut guard, true, false);
        tick(&mut p, &mut guard, true, false);
        tick(&mut p, &mut guard, false, false);
        assert_eq!(guard.state.phase, Phase::Release);
        guard.register_tick(Some(&bank), &p, &Pose::new(), true);
        assert!(guard.collision.shield.is_none());
        p.offer_talk(crate::player::TalkOffer { actor:17, text_id:0x1033, npc:true, xz_dist:30, auto:false });
        assert!(tick(&mut p, &mut guard, true, true).talk.is_none());
        assert_eq!(guard.state.phase, Phase::Enter);
        assert_eq!(guard.animation.anim, 3);
        assert_eq!(guard.animation.frame, guard.animation.end_frame);
        guard.register_tick(Some(&bank), &p, &Pose::new(), true);
        assert!(guard.collision.shield.is_some());
    }
    #[test]
    fn guard_item_presses_use_the_phase_before_defense_rechecks_r() {
        use crate::{c_items, held_items, save::SaveContext, scene_runtime::SceneId};
        use psx_pad::{button, ButtonState, PadState};
        let bank = bank();
        let (body, room) = body_and_room();
        // Raise R, hold R, release R, and update once more in the lowering clip.
        // The upper action of the release update still ran with SHIELDING set.
        for (age, blocked) in [(2, true), (3, true), (4, true), (5, false), (0, false)] {
            for item in [c_items::NUT, c_items::SLINGSHOT, c_items::OCARINA_FAIRY, c_items::NONE, c_items::STICK] {
                let mut p = Player::new([65, 0, -235], 0);
                let mut g = Guard::new(p.pos);
                let mut held = held_items::HeldItems::new();
                held.scene = SceneId::Kokiri;
                let mut save = SaveContext::new_game();
                save.inventory.ammo[0] = 1;
                save.inventory.ammo[1] = 1;
                save.equipment.button_items[1] = item;
                let mut before = PadState::NONE.buttons;
                for i in -3..=age {
                    let r = (1..=3).contains(&i);
                    let mut pad = PadState::NONE;
                    let button = if item == c_items::NONE { button::R2 } else { button::TRIANGLE };
                    pad.buttons = ButtonState::from_bits(if r { button::R1 } else { 0 } |
                        if i == age { button } else { 0 });
                    p.update_with_guard(&Input::default(), 0, Some(&room), &body, &mut g,
                        Tick { equipment:equip(), bank:Some(&bank), r_held:r, gameplay_owned:true,
                            parallel:false, focus:false, sword_in_hand:false, stick_out:false });
                    held_items::tick(&mut held, &pad, &before, &mut save, &mut p, &Pose::new(), true,
                        Some(&room), &mut [0; 16]);
                    before = pad.buttons;
                }
                assert_eq!(g.shielding(), (1..=3).contains(&age));
                assert_eq!(held.nut.throw.is_some(), item == c_items::NUT && !blocked, "nut age={age}");
                assert_eq!(held.aim.active, matches!(item, c_items::NONE | c_items::SLINGSHOT) && !blocked,
                    "aim age={age} item={item}");
                assert_eq!(held.ocarina, item == c_items::OCARINA_FAIRY && !blocked);
                assert_eq!(held.stick.out, item == c_items::STICK);
            }
        }
    }

    #[test]
    fn bounce_defers_upper_items_until_the_pre_update_interrupt_window() {
        let bank = bank();
        let (body, room) = body_and_room();
        let mut p = Player::new([65, 0, -235], 0);
        let mut g = Guard::new(p.pos);
        let tick = |p: &mut Player, g: &mut Guard, r_held| {
            p.update_with_guard(&Input::default(), 0, Some(&room), &body, g,
                Tick { equipment:equip(), bank:Some(&bank), r_held, gameplay_owned:true,
                       parallel:false, focus:false, sword_in_hand:false, stick_out:false });
        };
        for _ in 0..4 { tick(&mut p, &mut g, false); }
        tick(&mut p, &mut g, true);
        tick(&mut p, &mut g, true);
        g.record_hit(shield_collision::Hit::Bounce {shield_matrix_yaw:0, point:[crate::nf::W::ZERO;3]});
        for _ in 0..3 {
            tick(&mut p, &mut g, true);
            assert!(p.guard_items == ItemUse::Locked);
        }
        assert_eq!(g.animation.frame, 9 * fixed::ONE / 2);
        tick(&mut p, &mut g, true);
        assert!(p.guard_items == ItemUse::Free);
        assert_eq!(g.state.phase, Phase::Enter);
        tick(&mut p, &mut g, true);
        assert!(p.guard_items == ItemUse::Melee);
    }

    #[test]
    fn original_guard_bank_and_native_enter_hold_release_registration() {
        let bank=bank();assert!(Guard::bank_valid(&bank));
        let mut player=Player::new([0;3],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);let mut pose=Pose::new();
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,false,false);
        assert_eq!(guard.state.phase,Phase::Enter);assert_eq!(guard.animation.frame,fixed::ONE);
        assert!(guard.compute_pose(&bank,&player,&mut pose));
        player.record_body_draw(&pose,player.pos_units());
        player.publish_body(crate::player_body::State {flags1:if guard.shielding(){crate::player_body::SHIELDING}else{0},..Default::default()});
        guard.register_tick(Some(&bank),&player,&pose,true);
        let quad=guard.collision.shield.unwrap();
        let center=core::array::from_fn::<_,3,_>(|i|quad.vertices.iter().map(|v|v[i].0).sum::<i32>()/4);
        let ball=[center[0]/256,(center[1]-6*256)/256,center[2]/256];
        assert!(matches!(guard.collision.nutsball(ball,0xFFCFFFFF,true),Some(shield_collision::Hit::Bounce{..})));
        assert_eq!(guard.collision.nutsball(ball,0xFFCFFFFF,false),Some(shield_collision::Hit::BodyOcOnly));
        assert_eq!(guard.collision.nutsball(ball,0,true),Some(shield_collision::Hit::BodyOcOnly));
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,false,false);
        assert_eq!(guard.state.phase,Phase::Hold);assert_eq!(guard.animation.anim,4);
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),false,true,false,false,false,false);
        assert_eq!(guard.state.phase,Phase::Release);assert!(guard.owns_player());
        player.record_body_draw(&pose,player.pos_units());
        player.publish_body(crate::player_body::State {flags1:if guard.shielding(){crate::player_body::SHIELDING}else{0},..Default::default()});
        guard.register_tick(Some(&bank),&player,&pose,true);assert!(guard.collision.shield.is_none());
        let mut ticks=0;
        while guard.owns_player()&&ticks<10 {guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),false,true,false,false,false,false);ticks+=1;}
        assert!(!guard.owns_player());assert_eq!(player.action,Action::Idle);
    }
    #[test]
    fn stick_crouch_keeps_short_body_without_an_invisible_right_hand_shield() {
        use crate::shield_collision::Hit;
        let bank = bank();
        let mut player = Player::new([0; 3], 0);
        player.on_ground = true;
        let mut guard = Guard::new(player.pos);
        for stick in [false, true, false] {
            for _ in 0..2 {
                guard.tick(&mut player, &Input::default(), 0, equip(), Some(&bank),
                    true, true, false, false, false, stick);
                assert!(guard.shielding());
                let mut pose = Pose::new();
                assert!(guard.compute_pose(&bank, &player, &mut pose));
                player.record_body_draw(&pose, player.pos_units());
                player.publish_body(crate::player_body::State::default());
                let height = player.body_cylinder().height;
                player.publish_body(crate::player_body::State {
                    flags1:crate::player_body::SHIELDING, ..Default::default()
                });
                guard.register_tick(Some(&bank), &player, &pose, true);
                let body = guard.collision.body.unwrap();
                assert_eq!(body.height, (i32::from(height) * 4 / 5) as i16);
                // Probe the exact location of the old right-hand quad, including
                // the stick pose that must never have registered one.
                let quad = shield_collision::right_hand(&pose, player.pos, true).unwrap();
                let center = core::array::from_fn::<_,3,_>(|axis|
                    quad.vertices.iter().map(|v|v[axis].0).sum::<i32>() / (4 * 256));
                let ball = [center[0], center[1]-6, center[2]];
                let hit = guard.collision.nutsball(ball, 0xFFCFFFFF, true);
                assert_eq!(matches!(hit, Some(Hit::Bounce{..})), !stick, "stick={stick}, hit={hit:?}");
                assert_eq!(guard.collision.shield.is_some(), !stick);
                if stick {
                    assert_eq!(guard.collision.nutsball(body.bottom, 0xFFCFFFFF, true), Some(Hit::BodyHit));
                }
            }
            guard.tick(&mut player, &Input::default(), 0, equip(), Some(&bank),
                false, true, false, false, false, stick);
            assert_eq!(guard.state.phase, Phase::Release);
        }
    }

    #[test]
    fn original_guard_aim_changes_shield_matrix_not_equipment_only_facing() {
        let bank=bank();let mut player=Player::new([0;3],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);let mut pose=Pose::new();
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,true,false);
        assert_eq!(guard.animation.anim,3);assert_eq!(guard.animation.frame,fixed::ONE);
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,true,false);
        guard.compute_pose(&bank,&player,&mut pose);
        shield_collision::check_hand(&pose, player.pos);
        let neutral=shield_collision::right_hand(&pose,player.pos,true).unwrap();
        for _ in 0..16 {guard.tick(&mut player,&Input{stick_x:60,stick_y:60,..Input::default()},0,equip(),Some(&bank),true,true,false,false,true,false);}
        assert!(guard.pitch>0&&guard.pitch<=3500);assert!(guard.yaw<0);
        guard.compute_pose(&bank,&player,&mut pose);
        shield_collision::check_hand(&pose, player.pos);
        let aimed=shield_collision::right_hand(&pose,player.pos,true).unwrap();
        assert_ne!(neutral.matrix_yaw,aimed.matrix_yaw);
        assert_eq!(player.shape_yaw,0);
        guard.tick(&mut player,&Input::default(),0,Equipment{deku:false,kokiri_on_b:true},Some(&bank),true,true,false,false,true,false);
        player.record_body_draw(&pose,player.pos_units());
        player.publish_body(crate::player_body::State {flags1:if guard.shielding(){crate::player_body::SHIELDING}else{0},..Default::default()});
        guard.register_tick(Some(&bank),&player,&pose,true);assert!(guard.collision.shield.is_none());
    }
    #[test]
    fn preceding_collision_bounce_wins_body_hit_and_plays_native_recoil() {
        let bank=bank();let mut player=Player::new([0;3],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);
        for _ in 0..2 {guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,false,false);}
        guard.record_hit(shield_collision::Hit::BodyHit);
        guard.record_hit(shield_collision::Hit::Bounce{shield_matrix_yaw:0,point:[crate::nf::W::ZERO;3]});
        assert!(!guard.take_body_hit());
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),false,true,false,false,false,false);
        assert_eq!(guard.animation.anim,6);assert!(guard.hit_active);
        assert!(!guard.can_accept_drop(&crate::player_hit::Hurt::new()));
        assert_eq!(player.speed_xz,-18*fixed::ONE);assert!(!guard.shielding());
        player.update(&Input::default(),0,None,&bank);
        assert_eq!(player.pos_units()[2],-27);assert_eq!(player.speed_xz,-10*fixed::ONE);
        for _ in 0..8 {guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),false,true,false,false,false,false);}
        assert_eq!(guard.state.phase,Phase::Release);
        assert!(guard.can_accept_drop(&crate::player_hit::Hurt::new()));
        guard.record_hit(shield_collision::Hit::BodyHit);assert!(guard.take_body_hit());assert!(!guard.take_body_hit());
    }
    #[test]
    fn actual_player_tick_consumes_bounce_after_motion_then_decelerates() {
        let bank=bank();let mut player=Player::new([0;3],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);
        let services=||Tick{equipment:equip(),bank:Some(&bank),r_held:true,gameplay_owned:true,
            parallel:false,focus:false,sword_in_hand:false,stick_out:false};
        for _ in 0..2 {player.update_with_guard(&Input::default(),0,None,&bank,&mut guard,services());}
        let before=player.pos;
        guard.record_hit(shield_collision::Hit::Bounce{shield_matrix_yaw:0,point:[crate::nf::W::ZERO;3]});
        player.update_with_guard(&Input::default(),0,None,&bank,&mut guard,services());
        assert_eq!(player.pos[2],before[2],"new recoil cannot move in the preceding integration");
        assert_eq!(player.speed_xz,-10*fixed::ONE);
        player.update_with_guard(&Input::default(),0,None,&bank,&mut guard,services());
        assert_eq!(player.pos[2],before[2]-15*256);assert_eq!(player.speed_xz,-2*fixed::ONE);
    }
    #[test]
    fn original_impact_unregistered_ac_until_four_frame_guard_interrupt() {
        let bank=bank();let mut player=Player::new([0;3],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);let mut pose=Pose::new();
        for _ in 0..2 {guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,false,false);}
        guard.record_hit(shield_collision::Hit::Bounce{shield_matrix_yaw:0,point:[crate::nf::W::ZERO;3]});
        for _ in 0..3 {
            guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,false,false);
            guard.compute_pose(&bank,&player,&mut pose);player.record_body_draw(&pose,player.pos_units());
        player.publish_body(crate::player_body::State {flags1:if guard.shielding(){crate::player_body::SHIELDING}else{0},..Default::default()});
        guard.register_tick(Some(&bank),&player,&pose,true);
            assert!(guard.hit_active);assert!(guard.collision.shield.is_none());
        }
        assert_eq!(guard.animation.frame,9*fixed::ONE/2);
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,false,false);
        assert!(!guard.hit_active);assert_eq!(guard.state.phase,Phase::Enter);
        assert_eq!(guard.animation.frame,fixed::ONE);
        player.record_body_draw(&pose,player.pos_units());
        player.publish_body(crate::player_body::State {flags1:if guard.shielding(){crate::player_body::SHIELDING}else{0},..Default::default()});
        guard.register_tick(Some(&bank),&player,&pose,true);assert!(guard.collision.shield.is_some());
    }
    #[test]
    fn native_body_height_uses_shared_previous_draw_dy_and_guard_shrink() {
        let bank=bank();let mut player=Player::new([0;3],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);let mut pose=Pose::new();
        guard.tick(&mut player,&Input::default(),0,equip(),Some(&bank),true,true,false,false,false,false);
        assert!(guard.compute_pose(&bank,&player,&mut pose));
        player.record_body_draw(&pose,[0;3]);
        player.publish_body(crate::player_body::State::default());
        let grounded=shield_collision::Body::from_cylinder(player.body_cylinder());
        player.pos[1]=2560;
        player.publish_body(crate::player_body::State::default());
        let regular=shield_collision::Body::from_cylinder(player.body_cylinder());
        player.publish_body(crate::player_body::State{flags1:crate::player_body::SHIELDING,..Default::default()});
        let protected=shield_collision::Body::from_cylinder(player.body_cylinder());
        assert_eq!(protected.bottom,regular.bottom);assert_eq!(protected.height,(i32::from(regular.height)*4/5)as i16);
        assert_eq!(regular.bottom[1],grounded.bottom[1]+10);
        let frame=Frame{shield:None,body:Some(grounded),body_ac_enabled:true};
        assert_eq!(frame.nutsball(grounded.bottom,0xFFCFFFFF,true),Some(shield_collision::Hit::BodyHit));
        assert_eq!(frame.nutsball([100,grounded.bottom[1],0],0xFFCFFFFF,true),None);
        player.publish_body(crate::player_body::State{flags2:1<<14,..Default::default()});
        guard.register_tick(Some(&bank),&player,&pose,true);
        assert!(!guard.collision.body_ac_enabled&&!guard.collision.body.unwrap().oc);
    }
}
