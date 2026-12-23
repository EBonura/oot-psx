//! Native ordinary child damage8: grounded recoil, airborne knockdown, lethal
//! fall/ground death. Every hit has an answer, whatever its damage; the halved
//! damage of a second defence and a bottled fairy come later in the game than
//! this section. The game-over/title owner is separate from this Player action.
use crate::{fixed,rumble::Rumble,player::{Player,Input,Action,AnimPlayer},save::SaveContext,skeleton::{Skm,Pose}};
#[derive(Clone,Copy)]
pub struct Attack { pub origin:[i32;3], pub damage:u8 }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Outcome { None, Ignored, Hurt(Rumble) }
// func_80837C0C ends before the rumble request on death. A zero strength
// request leaves any previous pulse alone, as in Rumble_Request.
const LETHAL: Outcome = Outcome::Hurt(Rumble {strength:0,duration:0,decrease:0});
const LIGHT: Outcome = Outcome::Hurt(Rumble {strength:120,duration:20,decrease:10});
const HEAVY: Outcome = Outcome::Hurt(Rumble {strength:180,duration:20,decrease:100});
const KNOCKDOWN: Outcome = Outcome::Hurt(Rumble {strength:255,duration:20,decrease:150});
pub struct Hurt {
    pending:Option<Attack>,
    /// `Actor_SetPlayerKnockbackLargeNoDamage` from an actor this pass: the push's yaw, speed and rise (units a tick).
    knock:Option<(i16,i32,i32)>,
    pub invincibility:i16,
    pub animation:AnimPlayer,
    recovering:bool,
    airborne_phase:u8,
    front_down:bool,
    morph:[i16;66],
    morph_weight:i32,
}
/// Resident services; bank/state/save borrows last only for one Player update.
pub struct Tick<'a,'data> {
    pub state:&'a mut Hurt,
    pub save:&'a mut SaveContext,
    pub bank:&'a Skm<'data>,
    pub gameplay_owned:bool,
    pub r_held:bool,
    pub b_press:bool,
    /// Native preceding-collision AT_HIT. None refuses unknown weapon collision
    /// ordering rather than applying damage through an unresolved melee hit.
    pub melee_at_hit:Option<bool>,
}
/// A mesh-less 21-limb clip bank whose clips have exactly `frames` frames (one copy for every
/// animation-only bank: hurt, guard).
#[inline(never)]
#[optimize(size)]
pub fn clip_bank_matches(bank:&Skm<'_>,frames:&[u16])->bool {
    bank.num_limbs==21&&bank.num_textures==0&&bank.anims().len()==frames.len()
        &&bank.anims().iter().zip(frames).all(|(clip,&n)|clip.frame_count==n)
        &&bank.limbs().iter().all(|limb|limb.num_verts==0&&limb.num_tris==0)
}
impl Hurt {
    pub fn bank_valid(bank:&Skm<'_>)->bool {clip_bank_matches(bank,&[16,16,5,6,12,14,39,36,85,8,8,8,8,16,16])}
    pub const fn new()->Self {Self{pending:None,knock:None,invincibility:0,animation:AnimPlayer::new(),recovering:false,airborne_phase:0,front_down:false,morph:[0;66],morph_weight:0}}
    pub fn record_hit(&mut self,origin:[i32;3],damage:u8) {
        // Native player body stores one accepted AC owner per collision pass.
        if self.pending.is_none(){self.pending=Some(Attack{origin,damage});}
    }
    pub fn discard_body_hit_for_bounce(&mut self) {self.pending=None;}
    /// An actor's `Actor_SetPlayerKnockbackLargeNoDamage` (z_actor.c: `knockbackType` PLAYER_KNOCKBACK_LARGE, damage 0), taken by the next update.
    pub fn record_knockback(&mut self,yaw:i16,speed:i32,rise:i32) {self.knock=Some((yaw,speed,rise));}
    pub fn begin_update(&mut self) {
        // Player_UpdateCommon advances intangibility before collision response.
        if self.invincibility>0 {self.invincibility-=1;} else if self.invincibility<0 {self.invincibility+=1;}
        self.morph_weight=(self.morph_weight-fixed::ONE/4).max(0);
    }
    /// `Player_SetInvulnerability`: a negative timer (intangible, no flicker) counts up to zero; a shorter one already running stays.
    pub fn set_invulnerability(&mut self,timer:i16) {if self.invincibility>timer {self.invincibility=timer;}}
    /// func_80843E64 and D_80854600. A safe fall over 200 saturates the
    /// doubled distance to 255, with a tenth of that as the duration.
    /// Player_InflictDamage ends the response before feedback on death.
    pub fn landing(&mut self, save:&mut SaveContext, impact:u8)->Option<Rumble> {
        let pulse = match impact {
            4 => return Some(Rumble {strength:255,duration:25,decrease:255}),
            1 => Rumble {strength:180,duration:40,decrease:100},
            2 => Rumble {strength:255,duration:140,decrease:150},
            _ => return None,
        };
        self.fall_damage(save,8 << (impact-1)).then_some(pulse)
    }
    /// A fall that hurts (`func_80843E64`): `Player_InflictDamage(-damage)` takes nothing while a timer runs (`func_80837B18`);
    /// health down to 0 begins the death as a lethal hit does and ends there; else `Player_SetIntangibility(40)` (from a timer of 0
    /// or more). False when he died.
    pub fn fall_damage(&mut self,save:&mut SaveContext,damage:u8)->bool {
        if self.invincibility==0 {
            if save.health<=u16::from(damage) {save.health=0;self.recovering=true;self.morph_weight=0;self.airborne_phase=4;return false;}
            save.health-=u16::from(damage);
        }
        if self.invincibility>=0 {self.invincibility=40;}
        true
    }
    pub fn lethal_falling(&self)->bool {self.airborne_phase==4}
    /// An enemy that hurts by touch and throws Link off his feet (`EnSt_CheckHitPlayer`: `damagePlayer(-damage)`, then
    /// `Actor_SetPlayerKnockbackLargeNoDamage(4, yawTowardsPlayer, 6)`): the health goes unless a timer runs (`func_80837B18`), and
    /// the large knockback is taken even while intangible. Health down to 0 begins the death as a lethal hit does.
    pub fn touch_knockdown(&mut self,save:&mut SaveContext,player_pos:[i32;3],origin:[i32;3],damage:u8) {
        if self.dead() {return;}
        if self.invincibility==0 {
            if save.health<=u16::from(damage) {save.health=0;self.recovering=true;self.morph_weight=0;self.airborne_phase=4;self.knock=None;return;}
            save.health-=u16::from(damage);
        }
        self.record_knockback(fixed::yaw_of(player_pos[0]-origin[0],player_pos[2]-origin[2]),4,6);
    }
    pub fn dead(&self)->bool {self.airborne_phase>=4}
    pub fn player_dead_flag(&self)->bool {self.airborne_phase==5}
    pub fn death_animation_complete(&self)->bool {self.airborne_phase==5&&self.animation.frame==self.animation.end_frame}
    pub fn owns_player(&self)->bool {self.recovering}
    /// Deep water took Link (`func_8083D53C`): the knockdown ends unless he is dying.
    pub fn leave_for_water(&mut self) {if !self.dead(){self.recovering=false;self.airborne_phase=0;}}
    pub fn owns_pose(&self)->bool {(self.recovering&&!self.lethal_falling())||self.morph_weight>0}
    pub fn body_ac_enabled(&self)->bool {self.invincibility<=0&&!self.player_dead_flag()&&self.airborne_phase!=3}
    /// Wake action sets PLAYER_STATE1_26; lethal airborne phase4 has not yet
    /// set DEAD. Both flags come from the actual action owner, not health alone.
    pub fn body_flags(&self)->u32 {if self.player_dead_flag(){crate::player_body::DEAD}else if self.airborne_phase==3{1<<26}else{0}}
    pub fn consume(&mut self,player:&mut Player,save:&mut SaveContext,bank:&Skm<'_>,owned:bool,melee_at_hit:Option<bool>)->Outcome {
        // z_player.c func_80843188's damage pass: a large knockback is taken even while intangible (`knockbackType >= PLAYER_KNOCKBACK_LARGE`),
        // and func_80837C0C answers it with PLAYER_HIT_RESPONSE_KNOCKBACK_LARGE: Player_Action_8084377C, the knockback's own speed and rise along
        // its yaw, front_downA or back_downA by that yaw against Link's facing, 20 frames intangible. No damage: the health stays.
        if let Some((yaw,speed,rise))=self.knock.take(){
            if owned&&!player.is_crawling()&&!self.dead(){
                self.pending=None;self.invincibility=20;
                self.knock_down(player,bank,yaw,speed,rise);
                return KNOCKDOWN;
            }
        }
        let Some(hit)=self.pending.take()else{return Outcome::None;};
        // func_80837B18: any timer, the spin's negative one too, takes no damage.
        if !owned||player.is_crawling()||self.invincibility!=0||self.dead()||melee_at_hit==Some(true) {return Outcome::Ignored;}
        // Damage 8 is the ordinary enemy hit, 4 En_Goroiwa's boulder (a quarter heart), 16 a gold Skulltula's touch (EnSw_Init
        // doubles its 8). func_80837C0C answers them alike, and only asks whether the damage is under 5.
        if save.health<=u16::from(hit.damage) {
            save.health=0;self.recovering=true;self.morph_weight=0;
            self.airborne_phase=4;
            // Common Player update defers death setup until an actual floor;
            // airborne health0 enters the existing native fall action first.
            return LETHAL;
        }
        // z_player.c func_80837C0C: actual actor-origin world yaw, then facing
        // decides normal front/back hit; both actual actors carry damage8.
        let pos=player.pos_units();
        let yaw=fixed::yaw_of(pos[0]-hit.origin[0],pos[2]-hit.origin[2]);
        let relative=yaw.wrapping_sub(player.shape_yaw);
        save.health-=u16::from(hit.damage);self.invincibility=20;
        crate::hit_mark::spawn_hurt(pos,yaw);
        if !player.on_ground {
            // Ordinary AC response uses4XZ/5Y; actual front/back facing selects
            // downA. The native action waits for both clip completion and floor.
            self.knock_down(player,bank,yaw,4,5);
            return KNOCKDOWN;
        }
        if player.speed_xz>4*fixed::ONE && !player.hostile_lock {
            // Original non-hostile-lock-on running branch: damage and20 i-frames
            // apply, current movement/action stays owned, no forced hit clip.
            return LIGHT;
        }
        self.recovering=true;self.morph_weight=0;
        // D_808544B0 selects by severity, angle and hostile targeting.
        // Keep the established heavy pair at 0..1 for the native action bank.
        let pair=match (hit.damage<5, player.hostile_lock) {
            (false,false)=>0, (true,false)=>9, (true,true)=>11, (false,true)=>13,
        };
        self.animation.play_once_speed(bank,pair + u8::from(relative.unsigned_abs()<=0x4000),2731);
        player.yaw=yaw;player.shape_yaw=yaw;
        if relative.unsigned_abs()>0x4000 {player.shape_yaw=player.shape_yaw.wrapping_add(i16::MIN);}
        player.action=Action::Hurt;
        if hit.damage<5 {LIGHT} else {player.speed_xz=23*fixed::ONE; HEAVY}
    }
    /// Player_Action_8084377C's setup (func_80837C0C): off his feet along `yaw` at `speed` and `rise` (units a tick), front_downA when the push
    /// runs against his facing (he keeps facing what pushed him), back_downA otherwise.
    #[inline(never)]
    #[optimize(size)]
    fn knock_down(&mut self,player:&mut Player,bank:&Skm<'_>,yaw:i16,speed:i32,rise:i32){
        self.front_down=yaw.wrapping_sub(player.shape_yaw).unsigned_abs()>0x4000;
        self.airborne_phase=1;self.recovering=true;self.morph_weight=0;
        self.animation.play_once_speed(bank,if self.front_down{2}else{3},2731);
        player.speed_xz=speed*fixed::ONE;player.vel_y=rise*fixed::ONE;
        player.yaw=yaw;player.shape_yaw=yaw;
        if self.front_down{player.shape_yaw=player.shape_yaw.wrapping_add(i16::MIN);}
        player.on_ground=false;player.action=Action::Hurt;
    }
    /// Player_Action8084370C deceleration and16-frame interrupt. Current source
    /// supports ordinary movement/A/B/guard owners; hostile targeting is separate.
    // Called exclusively from update_tick_focus_background in the Player image.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_player.text")]
    #[inline(never)]
    #[optimize(size)]
    pub fn action(&mut self,player:&mut Player,input:&Input,r:bool,b:bool,a:bool,bank:&Skm<'_>,base:&Skm<'_>)->bool {
        if !self.recovering{return false;}
        if self.airborne_phase==4 {
            if player.on_ground {
                self.airborne_phase=5;
                self.animation.play_once(bank,8);
                player.action=Action::Hurt;
            }else{player.enter_lethal_fall(base);}
            return false;
        }
        if self.airborne_phase==5 {
            fixed::step_to(&mut player.speed_xz,0,8*fixed::ONE);
            self.animation.update();player.action=Action::Hurt;
            if self.animation.frame==60*fixed::ONE{crate::sfx::play_id(0x0850);} // D_808545F0: NA_SE_PL_BOUND, in the game over bank
            return false;
        }
        // Native knockdown actions refresh intangibility throughout fall,
        // landing and wake. DownA keeps horizontal recoil until landing.
        if self.airborne_phase!=0 {
            if self.invincibility>=0&&self.invincibility<20{self.invincibility=20;}
            if self.airborne_phase==1 {
                if self.animation.frame==self.animation.end_frame&&player.on_ground {
                    self.airborne_phase=2;
                    self.animation.play_once(bank,if self.front_down{4}else{5});
                }else{self.animation.update();}
                player.action=Action::Hurt;return false;
            }
            if self.airborne_phase==2 {
                fixed::step_to(&mut player.speed_xz,0,8*fixed::ONE);
                if self.animation.frame==self.animation.end_frame&&player.speed_xz==0 {
                    self.airborne_phase=3;
                    self.animation.play_once_speed(bank,if self.front_down{6}else{7},2731);
                    player.yaw=player.shape_yaw;
                }else{self.animation.update();}
                player.action=Action::Hurt;return false;
            }
        }
        if self.airborne_phase==0 {fixed::step_to(&mut player.speed_xz,0,8*fixed::ONE);}
        let window=self.animation.end_frame-16*fixed::ONE<=self.animation.frame;
        if window&&(input.stick_x!=0||input.stick_y!=0||a||r||b)
            || self.animation.frame==self.animation.end_frame {
            if !r&&!b&&!a {
                // func80853080 -> Player_AnimChangeOnceMorph(-6): keep the
                // outgoing native joint table, decay over4 update ticks at1.5.
                if let Some(frame)=bank.frame(self.animation.anim as usize,(self.animation.frame>>12)as usize) {
                    self.morph.copy_from_slice(frame);self.morph_weight=fixed::ONE;
                }
            }
            self.recovering=false;self.airborne_phase=0;player.action=Action::Idle;player.yaw=player.shape_yaw;
            player.anim.play_once(base,crate::player::ANIM_IDLE);
            return true;
        }
        self.animation.update();player.action=Action::Hurt;false
    }
    pub fn clear_recovery_morph(&mut self){self.morph_weight=0;}
    #[optimize(size)]
    pub fn compute_recovery_pose(&self,base:&Skm<'_>,player:&Player,pose:&mut Pose)->bool {
        let Some(frame)=base.frame(player.anim.anim as usize,(player.anim.frame.max(0)>>12)as usize)else{return false;};
        if frame.len()!=66{return false;}
        let mut blended=[0i16;66];
        for i in 0..66 {
            let difference=if i<3 {i32::from(self.morph[i])-i32::from(frame[i])}
                else {i32::from(self.morph[i].wrapping_sub(frame[i]))};
            blended[i]=(i32::from(frame[i])+(difference*self.morph_weight/fixed::ONE))as i16;
        }
        pose.root_scale=2621;
        pose.compute_joint_table(base,&blended,&crate::skeleton::rot_y16(player.shape_yaw))
    }
    pub fn compute_pose(&self,bank:&Skm<'_>,player:&Player,pose:&mut Pose)->bool {
        pose.root_scale=2621;
        pose.compute_q12_with_root(bank,self.animation.anim as usize,
            (self.animation.frame.max(0)as u32)&!4095,&crate::skeleton::rot_y16(player.shape_yaw),None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{shield_guard::{Guard,Tick as GuardTick},shield::Equipment,shield_collision::{self,Frame,Body}};
    fn model(bytes:&[u8])->Skm<'_>{Skm::new(bytes).unwrap()}
    #[repr(C,align(4))]struct Aligned<const N:usize>([u8;N]);
    static BANK:Aligned<{include_bytes!("../../data/hurt.skm").len()}>=Aligned(*include_bytes!("../../data/hurt.skm"));
    static LINK:Aligned<{include_bytes!("../../data/link.skm").len()}>=Aligned(*include_bytes!("../../data/link.skm"));
    static COL:Aligned<{include_bytes!("../../data/scenes/spot04_scene.col").len()}>=Aligned(*include_bytes!("../../data/scenes/spot04_scene.col"));
    fn step(player:&mut Player,guard:&mut Guard,hurt:&mut Hurt,save:&mut SaveContext,input:Input)->crate::player::Events {
        let bank=model(&BANK.0);let guard_bank=crate::shield_guard::test_bank();let base=model(&LINK.0);let col=crate::collision::Col::new(&COL.0).unwrap();
        player.update_with_combat(&input,0,Some(&col),&base,guard,
            GuardTick{equipment:Equipment{deku:false,kokiri_on_b:false},bank:Some(&guard_bank),r_held:false,
                gameplay_owned:true,parallel:false,focus:false,sword_in_hand:false,stick_out:false},
            Tick{state:hurt,save,bank:&bank,gameplay_owned:true,r_held:false,b_press:false,melee_at_hit:Some(false)})
    }
    #[test]
    fn original_grounded_damage_knockback_pose_recovery_and_twenty_i_frames() {
        let mut player=Player::new([-461,0,-680],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);let mut hurt=Hurt::new();let mut save=SaveContext::new_game();
        let before=player.pos;hurt.record_hit([-461,20,-660],8);
        let event=step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());
        assert!(event.body_hurt);assert_eq!(save.health,0x28);assert_eq!(hurt.invincibility,20);
        assert!(!guard.can_accept_drop(&hurt));
        assert_eq!(player.pos[2],before[2],"collision consumption follows integration");
        assert_eq!(player.speed_xz,15*fixed::ONE);assert_eq!(hurt.animation.anim,0);
        assert_eq!(player.shape_yaw,0);assert_eq!(player.yaw,i16::MIN);
        let mut pose=Pose::new();assert!(hurt.compute_pose(&model(&BANK.0),&player,&mut pose));assert_eq!(pose.num_limbs,21);
        hurt.record_hit([-461,20,-660],8);
        step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());
        assert_eq!(save.health,0x28);assert_eq!(hurt.invincibility,19);assert_eq!(player.speed_xz,7*fixed::ONE);
        // The recoil crosses the wall's plane at z -697.05, and 14 along its normal is z -683.81.
        assert!((player.pos[2]*100+68_381*256).abs()<=15*256,"original COL resolves the recoil against its wall: {}",player.pos[2]);
        assert!(player.touching_wall);
        for _ in 0..14 {step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());}
        assert!(!hurt.owns_player());assert_eq!(player.action,Action::Idle);assert!(!hurt.body_ac_enabled());
        assert!(guard.can_accept_drop(&hurt), "invincibility alone must not suppress a pickup");
        for _ in 0..5 {step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());}
        assert_eq!(hurt.invincibility,0);assert!(hurt.body_ac_enabled());
        hurt.record_hit(player.pos_units().map(|v|v),8);
        let event=step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());assert!(event.body_hurt);assert_eq!(save.health,0x20);
    }
    #[test]
    fn rear_hit_uses_original_back_clip_and_movement_interrupt_has_no_second_action() {
        let mut player=Player::new([-461,0,-680],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);let mut hurt=Hurt::new();let mut save=SaveContext::new_game();
        hurt.record_hit([-461,20,-700],8);
        step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());assert_eq!(hurt.animation.anim,1);
        assert_eq!(player.speed_xz,15*fixed::ONE);
        step(&mut player,&mut guard,&mut hurt,&mut save,Input{stick_y:60,..Input::default()});
        assert!(!hurt.owns_player());assert_eq!(player.action,Action::Idle);
        assert_eq!(player.speed_xz,7*fixed::ONE,"recovery cannot run the idle deceleration again");
    }
    #[test]
    fn recovery_retains_native_joint_morph_and_global_bounce_suppresses_body_damage() {
        let bank=model(&BANK.0);let guard_bank=crate::shield_guard::test_bank();let base=model(&LINK.0);
        let mut player=Player::new([-461,0,-680],0);player.on_ground=true;
        let mut guard=Guard::new(player.pos);let mut hurt=Hurt::new();let mut save=SaveContext::new_game();
        hurt.record_hit([-461,20,-660],8);step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());
        for _ in 0..15 {step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());}
        assert!(!hurt.owns_player());assert!(hurt.owns_pose());assert_eq!(hurt.morph_weight,fixed::ONE);
        let mut pose=Pose::new();assert!(hurt.compute_recovery_pose(&base,&player,&mut pose));
        assert_eq!(pose.root,hurt.morph[..3].iter().map(|&v|i32::from(v)).collect::<Vec<_>>()[..]);
        for _ in 0..4 {hurt.begin_update();}
        assert!(!hurt.owns_pose());assert_eq!(hurt.morph_weight,0);
        let mut clean=Hurt::new();clean.record_hit([0;3],8);
        guard.record_hit(shield_collision::Hit::Bounce{shield_matrix_yaw:0,point:[crate::nf::W::ZERO;3]});
        let before=save.health;
        player.update_with_combat(&Input::default(),0,None,&base,&mut guard,
            GuardTick{equipment:Equipment{deku:true,kokiri_on_b:true},bank:Some(&bank),r_held:true,
                gameplay_owned:true,parallel:false,focus:false,sword_in_hand:false,stick_out:false},
            Tick{state:&mut clean,save:&mut save,bank:&bank,gameplay_owned:true,r_held:true,b_press:false,melee_at_hit:Some(false)});
        assert_eq!(save.health,before);assert_eq!(clean.invincibility,0);
    }
    #[test]
    fn native_intangibility_disables_body_ac_but_retains_oc_for_projectiles() {
        let frame=Frame{shield:None,body:Some(Body{bottom:[0;3],height:40,radius:12,oc:true,immovable:false}),body_ac_enabled:false};
        assert_eq!(frame.nutsball([0,20,0],0xFFCFFFFF,true),Some(shield_collision::Hit::BodyOcOnly));
        assert_eq!(frame.nutsball([0,20,0],0xFFCFFFFF,false),Some(shield_collision::Hit::BodyOcOnly));
        let active=Frame{body_ac_enabled:true,..frame};
        assert_eq!(active.nutsball([0,20,0],0xFFCFFFFF,true),Some(shield_collision::Hit::BodyHit));
        assert_eq!(active.enemy_cylinder([16,20,0],crate::nf::W::units(4),crate::nf::W::units(25),0xFFCFFFFF,true),Some(shield_collision::Hit::BodyHit));
        assert_eq!(active.enemy_cylinder([17,20,0],crate::nf::W::units(4),crate::nf::W::units(25),0xFFCFFFFF,true),None);
    }
    #[test]
    fn airborne_native_down_landing_wake_preserves_collision_and_intangibility() {
        let mut player=Player::new([-461,100,-680],0);player.on_ground=false;
        let mut guard=Guard::new(player.pos);let mut hurt=Hurt::new();let mut save=SaveContext::new_game();
        hurt.record_hit([-461,100,-660],8);
        let ev=step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());
        assert!(ev.body_hurt);assert_eq!(save.health,0x28);
        assert_eq!(hurt.airborne_phase,1);assert_eq!(player.vel_y,5*fixed::ONE);
        assert_eq!(player.speed_xz,4*fixed::ONE);
        let mut phases=[false;4];
        for _ in 0..180 {
            step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());
            phases[hurt.airborne_phase as usize]=true;
            if hurt.owns_player(){assert_eq!(hurt.invincibility,20);}
            if !hurt.owns_player(){break;}
        }
        assert!(phases[2]&&phases[3],"landing and wake are distinct native owners");
        assert!(!hurt.owns_player());assert!(player.on_ground);
        assert_eq!(player.pos_units()[1],55);assert_eq!(player.speed_xz,0);
    }
    #[test]
    fn lethal_airborne_falls_to_native_floor_then_plays_complete_death() {
        let mut player=Player::new([-461,100,-680],0);
        let mut guard=Guard::new(player.pos);let mut hurt=Hurt::new();let mut save=SaveContext::new_game();save.health=8;
        hurt.record_hit([-461,100,-660],8);
        assert!(step(&mut player,&mut guard,&mut hurt,&mut save,Input::default()).body_hurt);
        assert_eq!(save.health,0);assert!(hurt.lethal_falling());assert!(!hurt.player_dead_flag());assert!(!hurt.owns_pose());
        assert_eq!(player.action,Action::Fall);
        for _ in 0..180 {
            step(&mut player,&mut guard,&mut hurt,&mut save,Input::default());
            if hurt.death_animation_complete(){break;}
        }
        assert!(player.on_ground);assert_eq!(player.pos_units()[1],0);
        assert!(hurt.death_animation_complete());assert!(hurt.player_dead_flag());assert_eq!(hurt.animation.anim,8);
        assert_eq!(hurt.animation.frame,84*fixed::ONE);
        assert!(!hurt.body_ac_enabled());assert!(hurt.owns_pose());assert_eq!(save.health,0);
    }
    #[test]
    fn native_damage_reaction_depends_on_running_lock_and_hit_strength() {
        let bank=model(&BANK.0);
        for (damage,speed,locked,health,expected,recoil) in [
            (4,2,false,48,(120,20,10),2),  // small grounded hit keeps existing speed
            (8,2,false,48,(180,20,100),23),
            (8,6,false,48,(120,20,10),6),
            (8,6,true,48,(180,20,100),23),
            (16,2,false,48,(180,20,100),23), // a gold Skulltula
            (16,6,false,48,(120,20,10),6),
            (8,2,false,8,(0,0,0),2),
            (16,2,false,16,(0,0,0),2),
        ] {
            let mut save=SaveContext::new_game();save.health=health;
            let mut player=Player::new([0;3],0);player.on_ground=true;
            player.speed_xz=speed*fixed::ONE;player.hostile_lock=locked;
            let mut hurt=Hurt::new();hurt.record_hit([0,0,40],damage);
            let Outcome::Hurt(pulse)=hurt.consume(&mut player,&mut save,&bank,true,Some(false)) else {panic!()};
            assert_eq!((pulse.strength,pulse.duration,pulse.decrease),expected);
            assert_eq!(player.speed_xz,recoil*fixed::ONE);
            assert_eq!(save.health,health-u16::from(damage));
        }
    }
    #[test]
    fn all_eight_grounded_reactions_use_the_native_clip_and_duration() {
        let bank=model(&BANK.0);
        assert!(Hurt::bank_valid(&bank));
        for (damage,locked,pair,frames) in [(4,false,9,8),(4,true,11,8),(8,false,0,16),(8,true,13,16)] {
            for (z,clip) in [(40,pair),(-40,pair+1)] {
                let mut player=Player::new([0;3],0);
                player.on_ground=true;player.hostile_lock=locked;
                let mut hurt=Hurt::new();hurt.record_hit([0,0,z],damage);
                let mut save=SaveContext::new_game();
                assert!(matches!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),Outcome::Hurt(_)));
                assert_eq!(hurt.animation.anim,clip);
                assert_eq!(hurt.animation.end_frame,(frames-1)*fixed::ONE);
            }
        }
    }
    #[test]
    fn fall_feedback_only_follows_a_surviving_landing() {
        for (impact,health,timer,after,new_timer,expected) in [
            (4,48,0,48,0,Some((255,25,255))),
            (1,48,0,40,40,Some((180,40,100))),
            (2,48,0,32,40,Some((255,140,150))),
            (1,8,0,0,0,None),(2,16,0,0,0,None),
            (2,16,1,16,40,Some((255,140,150))),
            (1,8,-2,8,-2,Some((180,40,100))),
            (0,48,0,48,0,None),(3,48,0,48,0,None),
        ] {
            let mut save=SaveContext::new_game();save.health=health;
            let mut hurt=Hurt::new();hurt.invincibility=timer;
            let result=hurt.landing(&mut save,impact);
            assert_eq!(result.map(|p|(p.strength,p.duration,p.decrease)),expected);
            assert_eq!((save.health,hurt.invincibility,hurt.dead()),(after,new_timer,after==0));
        }
    }
    #[test]
    fn kokiri_boulder_hurts_once_then_knocks_the_runner_down() {
        let mut player=Player::new([-461,0,-680],0);
        player.on_ground=true;
        player.speed_xz=6*fixed::ONE;
        let mut hurt=Hurt::new();
        let mut save=SaveContext::new_game();
        let bank=model(&BANK.0);
        hurt.record_hit([-461,0,-640],4);
        assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),LIGHT);
        assert_eq!(save.health,0x2c);
        hurt.begin_update();
        hurt.record_knockback(i16::MIN,2,0);
        assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),KNOCKDOWN);
        assert_eq!((save.health,hurt.invincibility,player.speed_xz,player.vel_y),(0x2c,20,2*fixed::ONE,0));
        assert_eq!((player.action,player.on_ground,hurt.animation.anim),(Action::Hurt,false,2));
        assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),Outcome::None);
    }
    #[test]
    fn a_large_knockback_without_damage_knocks_link_down_along_its_yaw_and_keeps_his_health() {
        // Bg_Ydan_Maruta's spiked log (z_bg_ydan_maruta.c): Actor_SetPlayerKnockbackLargeNoDamage(7, its yaw, 6), taken even while intangible.
        let bank=model(&BANK.0);let mut save=SaveContext::new_game();let mut player=Player::new([0;3],0);let mut hurt=Hurt::new();
        player.on_ground=true;hurt.invincibility=5;hurt.record_knockback(i16::MIN,7,6);
        assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),KNOCKDOWN);
        assert_eq!((save.health,hurt.invincibility,player.speed_xz,player.vel_y,player.yaw),(0x30,20,7*fixed::ONE,6*fixed::ONE,i16::MIN));
        assert!(!player.on_ground&&player.action==Action::Hurt&&hurt.owns_player());
        // Pushed back against his facing: the front knockdown (front_downA), and he keeps facing the log.
        assert_eq!((hurt.animation.anim,player.shape_yaw),(2,0));
    }
    #[test]
    fn deep_water_ends_a_knockdown_but_not_a_death() {
        // func_8083D53C: the log throws Link into room 5's pool; the swim check replaces the knockdown's action (func_8083D36C).
        let bank=model(&BANK.0);let mut save=SaveContext::new_game();let mut player=Player::new([0;3],0);let mut hurt=Hurt::new();
        player.on_ground=true;hurt.record_knockback(i16::MIN,7,6);
        assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),KNOCKDOWN);
        assert!(hurt.owns_player());hurt.leave_for_water();assert!(!hurt.owns_player());
        // The 20 intangible updates stay: the next hit cannot land on the following tick.
        assert!(hurt.invincibility==20&&!hurt.body_ac_enabled());
        // A death (health 0, STATE1_DEAD: Player_InBlockingCsMode) keeps its action.
        let mut hurt=Hurt::new();save.health=8;hurt.touch_knockdown(&mut save,[0,0,0],[0,0,-40],8);
        let mut player=Player::new([0;3],0);player.on_ground=true;let _=hurt.consume(&mut player,&mut save,&bank,true,Some(false));
        let dying=hurt.dead();hurt.leave_for_water();assert!(dying&&hurt.dead());
    }
    #[test]
    fn a_skulltula_touch_takes_half_a_heart_and_throws_link_down_away_from_her() {
        // EnSt_CheckHitPlayer: damagePlayer(-8) (none while a timer runs), then the large knockback (4, yawTowardsPlayer, 6) all the same.
        let bank=model(&BANK.0);let mut save=SaveContext::new_game();let mut player=Player::new([0;3],0);let mut hurt=Hurt::new();
        player.on_ground=true;hurt.touch_knockdown(&mut save,[0,0,0],[0,0,-40],8);
        assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),KNOCKDOWN);
        assert_eq!((save.health,hurt.invincibility,player.speed_xz,player.vel_y,player.yaw),(0x28,20,4*fixed::ONE,6*fixed::ONE,0));
        assert!(!player.on_ground&&player.action==Action::Hurt);
        // Still intangible: thrown again, no health taken.
        let mut player=Player::new([0;3],0);player.on_ground=true;hurt.touch_knockdown(&mut save,[0,0,0],[0,0,-40],8);
        assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(false)),KNOCKDOWN);assert_eq!(save.health,0x28);
        // The last half heart: the death begins, no knockback.
        let mut hurt=Hurt::new();save.health=8;hurt.touch_knockdown(&mut save,[0,0,0],[0,0,-40],8);
        assert!(hurt.dead()&&save.health==0&&hurt.knock.is_none());
    }
    #[test]
    fn every_damage_is_taken_and_only_a_landed_blade_ignores_it() {
        let bank=model(&BANK.0);
        // 48 kills outright; 0x18 is a bottled fairy, which does not bring him back here.
        for damage in 1..=48u8 {for (defense,item,melee) in [(0,0xff,Some(false)),(20,0xff,Some(false)),(0,0x18,Some(false)),(0,0xff,None)] {
            let mut save=SaveContext::new_game();save.health=48;save.inventory.defense_hearts=defense;save.inventory.items[18]=item;
            let mut player=Player::new([0;3],0);player.on_ground=true;
            let mut hurt=Hurt::new();hurt.record_hit([0,0,40],damage);
            assert!(matches!(hurt.consume(&mut player,&mut save,&bank,true,melee),Outcome::Hurt(_)),"damage {damage}");
            assert_eq!(save.health,48-u16::from(damage));assert_eq!(hurt.dead(),damage==48);
        }}
        let mut save=SaveContext::new_game();let mut player=Player::new([0;3],0);let mut hurt=Hurt::new();save.health=0x30;
        hurt.record_hit([0;3],8);assert_eq!(hurt.consume(&mut player,&mut save,&bank,true,Some(true)),Outcome::Ignored);assert_eq!(save.health,0x30);
    }
}
