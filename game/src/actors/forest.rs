//! Forest prop behavior leaves. Placement/lifecycle storage and dispatch stay in Play.
//! No resource view or callback is retained across a call.
use psx_math::Wide;
use super::*;

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub(super) fn item00_init(actor: &mut Actor) {
    actor.rot_y = actor.entry.rot_y;
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub(super) fn item00_update(actor: &mut Actor, player_pos: [i32; 3]) -> u16 {
    // EnItem00's existing rupee action, with the award returned to Play.
    actor.rot_y = actor.rot_y.wrapping_add(960);
    let dx = actor.entry.pos_x as i32 - player_pos[0];
    let dz = actor.entry.pos_z as i32 - player_pos[2];
    let dy = actor.entry.pos_y as i32 - player_pos[1];
    if dx * dx + dz * dz <= 30 * 30 && dy.abs() <= 50 {
        // EnItem00_Update's Item_Give: a recovery heart (ITEM_RECOVERY_HEART) is one HEART_PICKUP for the health fill, as a dropped
        // heart reports it; a non-zero award is also what sets the placement's collectibleFlag (Flags_SetCollectible).
        let value = if actor.is_heart() { crate::collectible::HEART_PICKUP } else { actor.rupee_color().map_or(0, RupeeColor::value) };
        actor.kill();
        value
    } else {
        0
    }
}

pub(super) fn item00_destroy(_: &mut Actor) {
    // No collider resource is allocated by the current rupee implementation.
}

/// A dropped heart: gItemDropDL with the heart texture, spinning like the rupees, shape.yOffset 430. A function of
/// its own: new blocks inside the profile-guided `draw_actor` have no samples, and the compiler then splits them
/// out of the overlay.
///
/// A placed heart (EnItem00_Draw, ITEM00_RECOVERY_HEART with despawnTimer < 0) is the get-item heart instead:
/// `Matrix_Scale(16)` over the actor's scale 0.02 (0.32), then `GetItem_Draw(GID_RECOVERY_HEART)` (gGiRecoveryHeartDL),
/// shape.yOffset 430 at the actor's scale 0.02 (8.6 units), turned by shape.rot.y (func_8001DFC8: 960 a frame, `item00_update`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
fn draw_heart(actor: &Actor, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
    // Runtime Item00 stores despawnTimer in rot_x. A stationary scrub heart
    // switches to the dropped-heart model only for its 15-tick pickup flight.
    if actor.dynamic_currency() && actor.entry.rot_x >= 0 {
        if let Some(model) = models.heart {
            let motion = actor.drop_motion();
            room::render_drop_offset(model, vram::actor_model_slots(vram::ACTOR_MODEL_HEART_DROP), cam_r, cam_t,
                actor.entry.pos(), actor.rot_y, motion.rotation_z, motion.scale * 4096 / 1_000_000, 430);
        }
    } else if let Some(model) = models.heart_get {
        let mut pos = actor.entry.pos();
        pos[1] += 9;
        let _stats = room::render_actor(model, vram::heart_get_slots(), cam_r, cam_t, pos, actor.rot_y, PLACED_HEART_SCALE_Q12);
        #[cfg(feature = "gatelock")]
        super::note_placed_heart(_stats.textured);
    }
}

/// The placed heart's model scale, Q12: the actor's 0.02 times EnItem00_Draw's `Matrix_Scale(16)`.
const PLACED_HEART_SCALE_Q12: i32 = 4096 * 2 * 16 / 100;

/// A standing pot (`ObjTsubo_Draw`: `Gfx_DrawDListOpa` of object_tsubo's pot at the actor's scale 0.15). A function of its own for
/// the same reason as [`draw_heart`].
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
fn draw_pot(actor: &Actor, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
    if let Some(model) = models.pot {
        room::set_chunk_mask(1);
        room::render_actor(model, vram::actor_model_slots(vram::ACTOR_MODEL_GOSSIP), cam_r, cam_t, actor.entry.pos(), actor.entry.rot_y,
            actor.meta.scale_q12);
        room::set_chunk_mask(u32::MAX);
    }
}

/// A Gossip Stone (`EnGs_Draw`): a function of its own like [`draw_pot`], so that its draw is not a tail of
/// `draw_actor`'s shared code (two renders there left a HI16 in a jump's delay slot that overlay-compose could not pair with its LO16).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
fn draw_gossip_stone(actor: &Actor, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
    if let Some(model) = models.gossip {
        // Chunk 1 of the model is En_Goroiwa's boulder.
        room::set_chunk_mask(1);
        // EnGs_Draw's `Matrix_Scale(unk_1B4)`: the model axes scale by (x, y, 1), (1, 1, 1) at rest. One call for both (render_actor is
        // this with the same scale on every axis: the product at rest is the actor's scale exactly), so no two paths share a tail.
        let (wide, tall) = crate::gossip::scale(actor.anim_frame);
        let scale = actor.meta.scale_q12;
        let slots = vram::actor_model_slots(vram::ACTOR_MODEL_GOSSIP);
        let phase = crate::gossip::phase(actor.anim_frame);
        if phase >= crate::gossip::SHOT {
            // EnGs_Draw applies opposite Z rotations around the squash. At
            // 45° increments the doubled angle is always on a cardinal axis.
            let wave = scale * (wide - 4096) >> 12;
            let signed = if phase & 2 == 0 { wave } else { -wave } as i16;
            let (diag, shear) = if phase & 1 == 0 { (signed, 0) } else { (0, signed) };
            let s = scale as i16;
            let squash = Mat3I16 { m: [[s + diag, shear, 0], [shear, s - diag, 0], [0, 0, s]] };
            let pose = crate::skeleton::rot_y16(actor.entry.rot_y).mul(&squash);
            room::render_actor_rotated(model, slots, cam_r, cam_t, actor.entry.pos(), &pose);
        } else {
            room::render_actor_axes(model, slots, cam_r, cam_t, actor.entry.pos(), actor.entry.rot_y,
                [scale * wide >> 12, scale * tall >> 12, scale], 0);
        }
        room::set_chunk_mask(u32::MAX);
    }
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",optimize(size))]
pub(super) fn draw_actor(actor: &Actor, models: &Models<'_, '_>, cam_r: &Mat3I16, cam_t: [i32; 3]) {
    match actor.meta.kind {
        Kind::GossipStone => draw_gossip_stone(actor, models, cam_r, cam_t),
        Kind::Grass => {
            let destroyed = crate::grass::stage(actor.anim_frame) == crate::grass::Stage::Cut;
            let (model, slots) = if destroyed {
                (models.grass_stump, vram::actor_model_slots(vram::ACTOR_MODEL_GRASS))
            } else if actor.entry.params & 3 == 0 {
                (models.bush, vram::grass_bush_slots())
            } else {
                (models.grass, vram::actor_model_slots(vram::ACTOR_MODEL_GRASS))
            };
            if let Some(model) = model {
                let scale = if crate::grass::stage(actor.anim_frame) == crate::grass::Stage::Growing {
                    crate::grass::regrow_scale(i32::from(crate::grass::timer(actor.anim_frame))).0
                } else { [actor.meta.scale_q12; 3] };
                room::render_actor_axes(
                    model,
                    slots,
                    cam_r,
                    cam_t,
                    actor.entry.pos(),
                    actor.entry.rot_y,
                    scale,
                    if destroyed { -25600 } else { 0 },
                );
            }
        }
        // The whole sign (chunk 0 of its model); the parts a sword left of a cut one are the World owner's draw (world.rs).
        Kind::Sign => {
            if let (Some(model), 0) = (models.sign, actor.anim_frame & super::world::SIGN_CUT) {
                room::set_chunk_mask(1);
                room::render_actor(
                    model,
                    vram::actor_model_slots(vram::ACTOR_MODEL_SIGN),
                    cam_r,
                    cam_t,
                    // EnKanban_Init: `if (LINK_IS_CHILD) world.pos.y -= 15`.
                    { let mut pos = actor.entry.pos(); pos[1] -= 15; pos },
                    actor.entry.rot_y,
                    actor.meta.scale_q12,
                );
                room::set_chunk_mask(u32::MAX);
            }
        }
        Kind::Rupee => {
            if actor.dynamic_currency() && crate::collectible::offered(actor.entry.params as u8) {
                let item = if actor.entry.params == crate::collectible::NUTS as u16 {
                    models.nut.map(|nut| (nut, vram::actor_model_slots(vram::ACTOR_MODEL_NUT_DROP)))
                } else {
                    crate::gameplay_objects::seeds().map(|s| (&s.drop, &vram::actor_model_slots(vram::ACTOR_MODEL_HEART_DROP)[3..]))
                };
                if let Some((model, slots)) = item {
                    let motion = actor.drop_motion();
                    room::render_drop_offset(model, slots, cam_r,cam_t,actor.entry.pos(),actor.rot_y,
                        motion.rotation_z,motion.scale * 4096 / 1_000_000,320);
                }
                return;
            }
            if actor.is_heart() {
                draw_heart(actor, models, cam_r, cam_t);
                return;
            }
            let (model, slot_idx) = match actor.rupee_color() {
                Some(RupeeColor::Green) => (models.rupee_green, vram::ACTOR_MODEL_RUPEE_GREEN),
                Some(RupeeColor::Blue) => (models.rupee_blue, vram::ACTOR_MODEL_RUPEE_BLUE),
                Some(RupeeColor::Red) => (models.rupee_red, vram::ACTOR_MODEL_RUPEE_RED),
                None => (None, 0),
            };
            if let Some(model) = model {
                let slots = vram::actor_model_slots(slot_idx);
                let slots = if slot_idx == vram::ACTOR_MODEL_RUPEE_GREEN { &slots[5..] } else { slots };
                if actor.dynamic_currency() {
                    let motion = actor.drop_motion();
                    room::render_currency_drop(model, slots, cam_r, cam_t,
                        actor.entry.pos(), actor.rot_y, motion.rotation_z, motion.scale * 4096 / 1_000_000);
                    return;
                }
                // shape.yOffset 750 at scale 0.015 = 11.25 units above the spawn.
                let mut pos = actor.entry.pos();
                pos[1] += 11;
                room::render_actor(
                    model,
                    slots,
                    cam_r,
                    cam_t,
                    pos,
                    actor.rot_y,
                    actor.meta.scale_q12,
                );
            }
        }
        // NPC skeletons are posed + drawn by the caller (`npc_draws`).
        // The directional signpost is baked into the room mesh (instances.rs KIND_DIRSIGN): the actor only talks and is targeted.
        Kind::Pot => draw_pot(actor, models, cam_r, cam_t),
        Kind::Npc | Kind::Unknown | Kind::NativeBackground | Kind::DirSign | Kind::Wonder | Kind::WonderTalk | Kind::Boulder | Kind::Hana => {}
        // NativeEnemy cannot acquire a generic PRM draw. Main separately calls
        // the admitted original C7 World/Draw root for the actual room-one
        // owners. update_q8/draw_unculled already exclude this numeric tag;
        // a visible generic invocation would violate that ownership boundary.
        Kind::NativeEnemy | Kind::NativeChild => panic!("native enemy Draw requires its admitted original profile"),
    }
}

/// One tick of a Gossip Stone's reaction (`EnGs_Update`'s AC branch and `func_80A4E910`, [`crate::gossip`]): the blade's hit
/// (`sword_ac_hit`, with this tick's damage flags `blade`) starts the wobble and its sound; the following ticks step it, up to the
/// tick it settles, which leaves the text for `offer_talks` to open. The state is the stone's `anim_frame`.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
#[cfg_attr(target_arch="mips",optimize(size))]
pub(super) fn prop_tick(actor: &mut Actor, blade: u32, owner: crate::actor_owner::ActorOwner, hits: &mut crate::item_hits::ItemHits) {
    let entry = actor.entry;
    let sign = actor.meta.kind == Kind::Sign;
    let shot = hits.forest_prop(owner, [entry.pos_x, entry.pos_y, entry.pos_z], sign);
    if sign {
        // The World pass just after this reads the hit before it cuts the board.
        if crate::kanban::post_hit(shot, actor.sword_ac_hit, blade) { actor.anim_frame |= crate::kanban::ITEM_HIT; }
        return;
    }
    let hit = core::mem::take(&mut actor.sword_ac_hit);
    let state = actor.anim_frame;
    let next = if shot || (hit && crate::gossip::on_hit(state, blade).is_some()) {
        crate::sfx::play_id(crate::sfx_ids::NA_SE_EN_STALKID_ATTACK);
        crate::gossip::count(0);
        if shot { crate::gossip::SHOT_START } else { crate::gossip::start() }
    } else if crate::gossip::phase(state) == crate::gossip::WOBBLING || crate::gossip::phase(state) >= crate::gossip::SHOT {
        crate::gossip::tick(state).0
    } else {
        state
    };
    if next != state {
        crate::gossip::note(next);
    }
    actor.anim_frame = next;
}

#[cfg_attr(target_arch="mips",link_section=".overlay.oot_forest.text")]
#[cfg_attr(target_arch="mips",inline(never))]
pub(super) fn tick_grass(actor: &mut Actor, player_q8:[i32;3]) -> Option<GrassCut> {
    if actor.sword_ac_hit {
        actor.sword_ac_hit = false;
        let cut = GrassCut { pos: actor.entry.pos(), params: actor.entry.params, rock: false };
        if actor.entry.params & 3 == 0 { actor.kill(); }
        else { actor.anim_frame = crate::grass::pack(crate::grass::Stage::Cut, 0); }
        return Some(cut);
    }
    let mut stage = crate::grass::stage(actor.anim_frame);
    let mut timer = crate::grass::timer(actor.anim_frame).wrapping_add(1);
    if stage==crate::grass::Stage::Whole && !actor.grass_player_oc {
        let pos=actor.entry.pos();
        let dx=player_q8[0]-pos[0]*256;
        let dz=player_q8[2]-pos[2]*256;
        if Wide::mul(dx,dx).mul_add(dz,dz)>Wide::mul(12*256,12*256) {actor.grass_player_oc=true;}
    }
    if actor.entry.params & 3 == 1 {
        if stage == crate::grass::Stage::Cut && timer >= 120 {
            stage = crate::grass::Stage::Growing; timer = 0;
        } else if stage == crate::grass::Stage::Growing && crate::grass::regrow_scale(i32::from(timer)).1 {
            stage = crate::grass::Stage::Whole; timer = 0;
            actor.grass_player_oc=false; // EnKusa_Regrow clears OC1_TYPE_PLAYER.
        }
    }
    actor.anim_frame = crate::grass::pack(stage, timer);
    None
}
