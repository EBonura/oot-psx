//! The draw of the Gold Skulltulas and their tokens (`gold.rs`), in the Skullwalltula owner's image: `EnSw_Draw` with the ten gold limbs
//! of `EnSw_OverrideLimbDraw` from the kit's set over the Skullwalltula's skeleton, and `EnSi_Draw` with the token's moving flame.
use crate::{
    chest_site,
    gold::{part, texel, Stage, World, PART_TOKEN, S_STEPS, T_STEPS, V},
    nf::W,
    skeleton::{self, Pose, Skm},
    vram::TexSlot,
};
use psx_gte::math::Mat3I16;

macro_rules! ovl {
    ($(#[$m:meta])* $vis:vis fn $($rest:tt)*) => {
        $(#[$m])*
        #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_skullwall.text")]
        #[inline(never)]
        #[optimize(size)]
        $vis fn $($rest)*
    };
}

/// The gold limbs (0-based; `EnSw_OverrideLimbDraw`'s ten), drawn from the set instead of the Skullwalltula's.
pub const GOLD_LIMBS: u32 = 1 << 3 | 1 << 4 | 1 << 7 | 1 << 10 | 1 << 13 | 1 << 16 | 1 << 19 | 1 << 22 | 1 << 25 | 1 << 28;
/// `Matrix_RotateX(-80 degrees)` of `EnSw_Draw`, through the resident `euler_zyx` (equal to `rot_x16`, whose call from here outlined it into
/// the resident image; `skeleton.rs` tests the two agree).
const TILT: i16 = -14564;
/// The environment-mapped vertices of the shell: limb, first vertex, end (the cooker keeps them apart from the others).
pub const SHELL: [(usize, usize, usize); 2] = [(3, 38, 44), (4, 132, 165)];

impl World {
    ovl! {
    /// `EnSw_Draw` of the gold ones and `EnSi_Draw`.
    pub fn draw(&self, model: &Skm<'_>, slots: &[TexSlot], pose: &mut Pose, cam_r: &Mat3I16, cam_t: [i32; 3], plane: u16) {
        let Some(set) = self.set else { return };
        let gold = crate::vram::room_model_slots(chest_site::GOLD_SLOTS);
        for g in &self.actors {
            if matches!(g.stage, Stage::Gone | Stage::Message)
                || !crate::nf::in_culling_volume(crate::nf::view_of(g.pos, cam_r.m, cam_t), plane, W::units(1000), W::units(350), W::units(700)) { continue; }
            let at = g.pos.map(W::trunc);
            let eye: V = core::array::from_fn(|i| {
                let t = |r: usize| psx_math::Wide::mul(i32::from(cam_r.m[r][i]), cam_t[r]);
                (t(0) + t(1) + t(2)).shr_i32(8).wrapping_neg()
            });
            let (look, _) = crate::titlecam::look_at(eye, at.map(|v| v << 4));
            if g.stage == Stage::Token {
                let Some(token) = crate::prm::Prm::new(part(set, PART_TOKEN)) else { continue };
                mix_flame(&token, &gold[6 + FLAME], self.frames);
                let scale = i32::from(g.scale);
                // yOffset 42 at the actor's scale.
                let origin = [at[0], at[1] + ((42 * scale + 2048) >> 12), at[2]];
                crate::room::set_additive(true);
                crate::room::render_actor_reflected(&token, &gold[6..], cam_r, cam_t, origin, g.heading, scale, at);
                crate::room::set_additive(false);
                continue;
            }
            let Some(limbs) = self.limbs.as_ref() else { continue };
            let [right, forward] = g.axes();
            let basis = Mat3I16 { m: core::array::from_fn(|r| [right[r] as i16, g.normal[r] as i16, forward[r] as i16]) };
            // Matrix_RotateX(-80 degrees), then 200 units along its own Z while it lives: 4 units at its scale.
            if !pose.compute_joint_table(model, &g.anim.joints, &basis.mul(&skeleton::euler_zyx((TILT, 0, 0)))) { continue; }
            let lift = if g.health != 0 { 1 } else { 0 };
            let origin = core::array::from_fn(|i| at[i] + (((g.normal[i] * 63 + forward[i] * 11) * lift + (1 << 15)) >> 16));
            shell_uvs(limbs, pose, &look);
            if g.color_timer != 0 { crate::skullwall_world::tint(g.color_timer); }
            const RATIO: (i32, i32) = crate::skel_ratio::lowest(20_000, 10_000);
            crate::room::set_skel_scale_ratio(RATIO.0, RATIO.1);
            crate::room::render_skeleton_hidden(model, pose, slots, cam_r, cam_t, origin, GOLD_LIMBS);
            crate::room::render_skeleton(limbs, pose, &gold[..6], cam_r, cam_t, origin);
            if g.color_timer != 0 { crate::room::set_skel_tint((128, 128, 128)); }
        }
        crate::room::set_skel_scale_ratio(1, 1);
    }
    }
}

ovl! {
/// The shell's texture coordinates (`G_TEXTURE_GEN_LINEAR`, scale 2700 x 900, as the cook's 32 x 32 tile wraps them), written into the
/// set's own arrays before its draw: the arc cosine of each normal against the look-at pair of `func_8002EBCC` in its limb's space.
fn shell_uvs(limbs: &Skm<'static>, pose: &Pose, look: &Mat3I16) {
    // Row 1 is screen down, the RSP's look-at Y is up: the pair is look's row 0 and its row 1 negated. Through the resident matrix product
    // (`>> 12`, floor) and `>> 5` more, the 1 / 128 steps of the normals: `floor(floor(x / 2^12) / 2^5) = floor(x / 2^17)`, the plain
    // loops' sums this replaced, bit for bit (no cell nears the product's saturation: both are rotations).
    let pair = Mat3I16 { m: [look.m[0], look.m[1].map(|v| v.wrapping_neg()), [0; 3]] };
    for &(limb, first, end) in &SHELL {
        let m = pair.mul(&pose.rot[limb]).m;
        let across: V = [i32::from(m[0][0]) >> 5, i32::from(m[0][1]) >> 5, i32::from(m[0][2]) >> 5];
        let up: V = [i32::from(m[1][0]) >> 5, i32::from(m[1][1]) >> 5, i32::from(m[1][2]) >> 5];
        let (colors, uvs) = limbs.colors_uvs_skullwall(limb);
        if colors.len() < end || uvs.len() < end { return; }
        for i in first..end {
            // SAFETY: i < end <= both lengths.
            let (n, uv) = unsafe { (colors.get_unchecked(i), uvs.get_unchecked(i)) };
            let cosine = |d: V| (d[0] * i32::from(n.r as i8) + d[1] * i32::from(n.g as i8) + d[2] * i32::from(n.b as i8)) >> 2;
            let (s, t) = (texel(&S_STEPS, cosine(across)), texel(&T_STEPS, cosine(up)));
            let uv = core::ptr::from_ref(uv).cast_mut();
            // SAFETY: the set is kit memory nothing else borrows during the draw; the coordinates are plain bytes of it.
            unsafe {
                core::ptr::addr_of_mut!((*uv).u).write_volatile((s + 128) as u8);
                core::ptr::addr_of_mut!((*uv).v).write_volatile((t + 128) as u8);
            }
        }
    }
}
}

/// The token's textures: the flame's shape (drawn) and its noise (only read here). The kit keeps their bytes with the token (the
/// Makefile's `--split-set ... 1,3`, chunk_bundle::split_head); the others go once they are in VRAM.
const FLAME: usize = 1;
const NOISE: usize = 3;
/// Header and palette before a 4-bit `.psxt` blob's pixels.
const PIXELS: usize = 28 + 32;

ovl! {
/// The flame of `gSkulltulaTokenFlameDL`: its noise slides 5 quarter texels a frame under the shape (`Gfx_TwoTexScroll`), and the sum,
/// `noise / 2 + shape - 7` in steps of 15, is the texture the draw reads. Written over the flame's own place in VRAM.
fn mix_flame(token: &crate::prm::Prm, slot: &TexSlot, frames: u8) {
    let (Some(shape), Some(noise)) = (token.texture_blob(FLAME), token.texture_blob(NOISE)) else { return };
    let (Some(shape), Some(noise)) = (shape.get(PIXELS..PIXELS + 1024), noise.get(PIXELS..PIXELS + 512)) else { return };
    if !slot.valid { return; }
    let page = slot.packet.tpage_high_word >> 16;
    let x = (page as u16 & 15) * 64 + u16::from(slot.u_off) / 4;
    let y = (page as u16 >> 4 & 1) * 256 + u16::from(slot.v_off);
    let scroll = usize::from(frames) * 5 / 4;
    const ROWS: usize = 8;
    for strip in 0..64 / ROWS {
        let mut words = [0u32; ROWS * 4];
        for (i, word) in words.iter_mut().enumerate() {
            let (row, col) = (strip * ROWS + i / 4, i % 4 * 4);
            for byte in 0..4 {
                let s = i32::from(shape[row * 16 + col + byte]);
                let n = i32::from(noise[((row + scroll) & 31) * 16 + col + byte]);
                let mix = |n: i32, s: i32| ((n + 2 * s - 14) >> 1).clamp(0, 15) as u32;
                *word |= (mix(n & 15, s & 15) | mix(n >> 4, s >> 4) << 4) << (8 * byte);
            }
        }
        // SAFETY: the words are plain bytes.
        let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), ROWS * 16) };
        crate::vram_map::put_band(256, psx_vram::VramRect::new(x, y + (strip * ROWS) as u16, 8, ROWS as u16), bytes);
    }
}
}
