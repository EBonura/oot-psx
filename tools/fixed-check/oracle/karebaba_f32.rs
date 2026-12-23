//! Original placed EnKarebaba action state and dying movement.
use crate::oracle::actors::Entry;
#[path = "karebaba_sin_f32.rs"]
pub(crate) mod native;
pub const ACTOR_ID: u16 = 0x00C7;
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage { Grow, Idle, Awaken, Upright, Spin, Retract, Dying, DeadItemDrop, Dead, Regrow }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event { None, AwakenFastChomp, AdvanceFastChomp, Upright, Spin, RetractFastChomp, Dying, Land, Stick, Dead, Regrow }
#[derive(Debug, PartialEq, Eq)]
pub struct NeedsNextRuntime;
#[repr(C)]
pub struct State {
    pub home: [f32; 3], pub pos: [f32; 3], pub scale: f32,
    pub damage_mask: u32,
    pub pitch: i16, pub yaw: i16, pub params: i16,
    pub body_radius: i16, pub body_height: i16,
    pub head_radius: i16, pub head_height: i16,
    pub stage: Stage, pub hard: bool,
    pub speed: f32, pub velocity_y: f32, pub movement_yaw: i16,
}
impl State {
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn from_entry(entry: &Entry) -> Option<Self> {
        if entry.id != ACTOR_ID { return None; }
        let home = entry.pos().map(|value| value as f32);
        Some(Self { home, pos: [home[0],home[1]+14.0,home[2]],
            scale: if entry.params == 0 { 0.0 } else { 0.005 },
            damage_mask: 0xFFCFFFFF, pitch: -0x4000, yaw: entry.rot_y,
            params: entry.params as i16, body_radius: 7, body_height: 25,
            head_radius: 4, head_height: 25,
            stage: if entry.params == 0 { Stage::Grow } else { Stage::Idle }, hard: true,
            speed: 0.0, velocity_y: 0.0, movement_yaw: entry.rot_y })
    }
    /// Receive Actor's actual cached distances, without replacing its float
    /// distance calculation. Animation events bind original bank clip1:
    /// Awaken sets speed4/start0/end23/loop/morph-3 and plays NA_SE_EN_DUMMY482;
    /// Advance and Upright update that same native animation before this
    /// action's motion; Upright additionally applies the native collider setup.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn tick(&mut self, xz_distance: f32, y_distance: f32, adult: bool)
        -> Result<Event, NeedsNextRuntime> {
        self.tick_collision(xz_distance,y_distance,adult,false)
    }
    /// ac_hit is the actual preceding body AC_HIT, not a proximity substitute.
    /// Dying emits native setup: gravity-0.8, velocityY4, speed3,
    /// movement yaw=shape yaw+0x8000, finishing blow and death sound/flags.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn tick_collision(&mut self, xz_distance: f32, y_distance: f32, adult: bool, ac_hit: bool)
        -> Result<Event, NeedsNextRuntime> {
        self.tick_world(xz_distance,y_distance,adult,ac_hit,false,false,false)
    }
    /// Ground touch and wall are the preceding native background pass; parent
    /// is the ordinary item-get ownership handshake, never a wallet shortcut.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn tick_world(&mut self, xz_distance: f32, y_distance: f32, adult: bool,
        ac_hit: bool, ground_touch: bool, wall: bool, parent: bool)
        -> Result<Event, NeedsNextRuntime> {
        match self.stage {
            Stage::Grow => {
                self.params = self.params.wrapping_add(1);
                let scale = f32::from(self.params) * 0.05;
                self.scale = 0.005 * scale;
                self.pos[1] = self.home[1] + 14.0 * scale;
                if self.params == 20 {
                    self.scale = 0.005;
                    self.pitch = -0x4000;
                    self.pos[1] = self.home[1] + 14.0;
                    self.stage = Stage::Idle;
                }
                Ok(Event::None)
            }
            Stage::Idle => {
                if xz_distance < 200.0 && y_distance.abs() < 30.0 {
                    self.stage = Stage::Awaken;
                    Ok(Event::AwakenFastChomp)
                } else { Ok(Event::None) }
            }
            Stage::Awaken => {
                // Original Math_StepToF, including target clamp and float step.
                self.scale += 0.0005;
                if self.scale >= 0.01 { self.scale = 0.01; }
                self.pos[1] += 5.0;
                let reached = self.pos[1] >= self.home[1] + 60.0;
                if reached { self.pos[1] = self.home[1] + 60.0; }
                self.yaw = self.yaw.wrapping_add(0x1999);
                if reached {
                    self.scale = 0.01;
                    self.hard = false;
                    self.damage_mask = if adult { 0x0FC00710 } else { 0x07C00710 };
                    self.body_radius = 15;
                    self.body_height = 80;
                    self.head_height = 80;
                    self.params = 40;
                    self.stage = Stage::Upright;
                    Ok(Event::Upright)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Upright => {
                if self.params != 0 { self.params = self.params.wrapping_sub(1); }
                if ac_hit { return Ok(self.setup_dying()); }
                if xz_distance > 240.0 {
                    self.body_radius = 7; self.body_height = 25; self.head_height = 25;
                    self.hard = true; self.damage_mask = 0xFFCFFFFF;
                    self.stage = Stage::Retract;
                    return Ok(Event::RetractFastChomp);
                }
                if self.params == 0 {
                    self.params = 40; self.stage = Stage::Spin;
                    Ok(Event::Spin)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Spin => {
                if self.params != 0 { self.params = self.params.wrapping_sub(1); }
                let value = (20 - (20 - i32::from(self.params)).abs()).min(10);
                self.head_radius = 4 + (value * 2) as i16;
                self.pitch = (0xC000 - value * 0x100) as i16;
                self.yaw = self.yaw.wrapping_add((value * 0x2C0) as i16);
                self.pos[1] = native::sin(self.pitch) * -60.0 + self.home[1];
                let cos60 = native::sin(self.pitch.wrapping_add(0x4000)) * 60.0;
                self.pos[0] = native::sin(self.yaw) * cos60 + self.home[0];
                self.pos[2] = native::sin(self.yaw.wrapping_add(0x4000)) * cos60 + self.home[2];
                if ac_hit { return Ok(self.setup_dying()); }
                if self.params == 0 {
                    self.params = 40; self.stage = Stage::Upright;
                    Ok(Event::Upright)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Retract => {
                self.scale = (self.scale - 0.0005).max(0.005);
                self.pos[1] = (self.pos[1] - 5.0).max(self.home[1]+14.0);
                if self.pos[1] == self.home[1]+14.0 {
                    self.scale = 0.005; self.pitch = -0x4000; self.stage = Stage::Idle;
                }
                self.yaw = self.yaw.wrapping_add(0x1999);
                Ok(Event::AdvanceFastChomp)
            }
            Stage::Dying => {
                self.speed = (self.speed - 0.1).max(0.0);
                if self.params == 0 {
                    crate::oracle::fixed::scaled_step_to_s(&mut self.pitch,0x4800,0x71c);
                    if self.scale > 0.005 && (ground_touch || wall) {
                        self.scale = 0.0; self.speed = 0.0;
                    }
                    if ground_touch { self.params = 1; return Ok(Event::Land); }
                    Ok(Event::None)
                } else {
                    self.scale = 0.03;
                    self.pitch = self.pitch.wrapping_sub(0x4000);
                    self.velocity_y = 0.0; self.params = 200;
                    self.stage = Stage::DeadItemDrop;
                    Ok(Event::Stick)
                }
            }
            Stage::DeadItemDrop => {
                if self.params != 0 { self.params -= 1; }
                if parent || self.params == 0 {
                    self.reset_collider(); self.pitch = -0x4000;
                    self.params = 200; self.pos = self.home; self.stage = Stage::Dead;
                    Ok(Event::Dead)
                } else { Ok(Event::None) }
            }
            Stage::Dead => {
                if self.params != 0 { self.params -= 1; }
                if self.params == 0 {
                    self.head_radius = 4; self.scale = 0.0; self.stage = Stage::Regrow;
                    Ok(Event::Regrow)
                } else { Ok(Event::AdvanceFastChomp) }
            }
            Stage::Regrow => {
                self.params += 1;
                let factor = f32::from(self.params)*0.05;
                self.scale = 0.005*factor;
                self.pos[1] = self.home[1]+14.0*factor;
                if self.params == 20 {
                    self.scale = 0.005; self.pitch = -0x4000;
                    self.pos[1] = self.home[1]+14.0; self.stage = Stage::Idle;
                }
                Ok(Event::None)
            }
        }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn setup_dying(&mut self) -> Event {
        self.params = 0; self.stage = Stage::Dying;
        self.speed = 3.0; self.velocity_y = 4.0;
        self.movement_yaw = self.yaw.wrapping_add(i16::MIN);
        Event::Dying
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn reset_collider(&mut self) {
        self.body_radius = 7; self.body_height = 25;
        self.head_height = 25; self.hard = true; self.damage_mask = 0xFFCFFFFF;
    }
    /// Actor_MoveXZGravity after action, only while the resulting action is
    /// Dying. Original R_UPDATE_RATE3 displacement factor is1.5.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn move_dying(&mut self) {
        if self.stage != Stage::Dying { return; }
        self.velocity_y = (self.velocity_y - 0.8).max(-20.0);
        self.pos[0] += self.speed*native::sin(self.movement_yaw)*1.5;
        self.pos[1] += self.velocity_y*1.5;
        self.pos[2] += self.speed*native::sin(self.movement_yaw.wrapping_add(0x4000))*1.5;
    }
}


