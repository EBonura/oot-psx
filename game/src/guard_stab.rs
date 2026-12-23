//! Guard-owned the five-frame defense_kiru action.
//! See tools/player-check/src/crouch.rs for the real clip and input cases.
use super::*;

impl Guard {
    pub(crate) fn stabbing(&self) -> bool {
        self.animation.anim == 7 && self.state.phase == Phase::Hold && self.parry_frame.is_none()
    }

    // Only the validated eight-clip bank admits this action.
    pub(crate) fn stab(
        &mut self,
        player: &mut Player,
        blade: &mut crate::sword::Sword,
        services: &Tick<'_, '_>,
        fresh: bool,
    ) {
        if let Some(bank) = services.bank.filter(|b| b.num_anims == 8) {
            let ready = if blade.stick {
                services.stick_out
                    && self.model_type == 0
                    && blade.phase == crate::sword::Phase::Sheathed
            } else {
                blade.in_hand && self.model_type == 3 && blade.phase == crate::sword::Phase::Held
            };
            if fresh
                && ready
                && services.r_held
                && self.state.phase == Phase::Hold
                && !self.stabbing()
            {
                // func_808428D8 selects the pose and MWA without starting Handler 7.
                self.animation.play_once(bank, 7);
                self.parry_frame = None;
                blade.begin_guard_stab();
                player.yaw = player.shape_yaw.wrapping_add(self.yaw);
            }
        }
    }

    /// Eggs read the attack edge before collision registration. Guard owns
    /// the clock here, so Sword::advance must not run on these updates.
    pub(crate) fn update_blade(&self, blade: &mut crate::sword::Sword) {
        let parried_now = self.parry_frame == Some(self.animation.frame);
        let guarded =
            self.animation.anim == 7 && self.state.phase == Phase::Hold && self.shielding();
        if guarded || blade.guarded {
            let live =
                guarded && (self.parry_frame.is_none() || parried_now) && self.animation.frame > 0;
            if live && !blade.collider_active {
                blade.play_swing();
            }
            blade.guarded = guarded;
            blade.collider_active = live;
        }
    }

    #[cfg(test)]
    pub(crate) fn register_stab(
        &mut self,
        bank: &Skm<'_>,
        player: &Player,
        blade: &mut crate::sword::Sword,
    ) -> Option<[crate::sword_collision::Point; 2]> {
        self.update_blade(blade);
        let mut pose = Pose::new();
        self.register_pose(Some(bank), player, &mut pose, blade.guarded);
        blade.register_trail(&pose, player.pos, self.shielding())
    }

    pub(crate) fn break_stick(
        blade: &mut crate::sword::Sword,
        stick: &mut crate::player_items::Stick,
        ammo: &mut i8,
    ) {
        // func_80842AC4 and the type 3 -> 0 upper item change.
        if blade.stick && stick.out && stick.length > fixed::ONE / 2 && *ammo > 0 {
            *ammo -= 1;
            stick.length = fixed::ONE / 2;
            blade.stick_length = stick.length;
            blade.guard_break = true;
            stick.begin_putaway();
            crate::sfx::play_id(crate::sfx_ids::NA_SE_IT_WOODSTICK_BROKEN);
        }
    }

    /// Defense evaluates the previous registered blade with the newly advanced
    /// defense frame, after decelerating. Return the one-frame freeze request.
    pub(crate) fn stab_contact(
        &mut self,
        player: &mut Player,
        blade: &mut crate::sword::Sword,
        col: Option<&crate::collision::Col>,
        hard: Option<crate::sword_collision::HardHit>,
        stick: &mut crate::player_items::Stick,
        ammo: &mut i8,
    ) -> bool {
        if !self.stabbing() || !blade.weapon_active() {
            return false;
        }
        let freeze = if let Some(at) = hard {
            // func_80842D20 skips SetupAction for Player_Action_80843188.
            // ATELEM_SFX_WOOD follows the previous attack, not the held model.
            let wood = blade.dmg_flags() == crate::sword::DMG_DEKU_STICK;
            crate::sword::Sword::hard_effect(at, wood);
            self.parry_frame = Some(self.animation.frame);
            player.speed_xz = -18 * fixed::ONE;
            true
        } else {
            if self.animation.frame < 2 * fixed::ONE || player.speed_xz < 0 {
                return false;
            }
            let Some((material, at)) = col.and_then(|c| blade.wall_line_contact(c)) else {
                return false;
            };
            crate::sword::Sword::wall_effect(material, at);
            player.speed_xz = -14 * fixed::ONE;
            false
        };
        crate::rumble::request(crate::rumble::Rumble {
            strength: 180,
            duration: 20,
            decrease: 100,
        });
        Self::break_stick(blade, stick, ammo);
        freeze
    }
}
