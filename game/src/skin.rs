//! Skinned skeletons (**PRMK**, `tools/oot-extract` `skin.rs` `extract_horse_skinned`): the nightmare's two horses, posed and
//! skinned every frame from the original's joint rotations instead of a baked vertex flipbook.
//!
//! The original (`z_skin.c`) builds a world matrix per limb (`Skin_ApplyAnimTransformations`), draws each NORMAL limb's
//! display list under its limb's matrix (`Skin_DrawLimb`) and fills the body's vertex buffer from the skin's modifs
//! (`Skin_ApplyLimbModifications`): every modif's position is its one transformation `M[limb] * offset`, or the weighted sum
//! `sum(scale / 100 * M[limb] * offset)` of several. Here the same, in 1.3.12 fixed point on the GTE: [`PrmSkin::pose`]
//! composes the limb matrices (MVMVA) and runs the modifs (MVMVA with the limb's translation), and the draw
//! (`room::render_actor_skinned`) puts each rigid chunk under its limb's matrix and the skinned chunks at the posed positions.
//!
//! Normals follow the limbs too. `Skin_UpdateVertices` turns every skin vertex's normal by its modif's first limb's matrix,
//! and the RSP lights it in model space. Turning the light directions into the limb's space instead gives the same dot
//! products, so every normal stays in its limb's space and the draw lights it there: a skinned chunk's lit vertices limb by limb
//! ([`PrmSkin::lit_group`]), a rigid chunk under its limb's matrix.
//!
//! ```text
//!   Header 20 B   "PRMK", limb count u8, clip count u8, skinned vertex count u16, base_len u32,
//!                 modif count u16, transformation count u16, chunk count u16, workspace words u16
//!   Base PRM v3   base_len bytes: rigid chunks in limb space, skinned chunks posed as clip 0 frame 0
//!   Limbs         limb count * 8 B: joint position i16 x3, parent u8 (0xFF root), pad
//!   Chunk limbs   chunk count u8: a rigid chunk's limb, 0xFF for a skinned chunk (pad 4)
//!   Limb starts   (limb count + 1) u16: first transformation of each limb, then the end (pad 4)
//!   Transforms    transformation count * 8 B, limb by limb: offset i16 x3, modif u8, weight u8 (percent; 100 for a
//!                 modif's only transformation)
//!   Vertex map    skinned vertex count u16 (pad 4): each skinned-chunk vertex's modif, 0xFFFF keeps the base position
//!   Normal starts (limb count + 1) u16 (pad 4): first entry of each limb's run in the normal list, then the end
//!   Normal list   u16 each (pad 4), limb by limb: the skinned vertices (numbered as the vertex map) whose normal the
//!                 limb turns; a lit vertex's colour bytes are its normal in that limb's space
//!   Clips         per clip: frame count u16, static index max u16, frame data words u16, reach u16 (farthest vertex from
//!                 the model's origin over the clip),
//!                 (limb count + 1) * 3 u16 joint indices (pad 4), frame data i16 (pad 4)
//! ```

use psx_gte::math::{Mat3I16, Vec3I16, Vec3I32};
use psx_gte::scene;

use crate::prm::{Color, Pos, Prm};

/// A rigid chunk's limb byte for a skinned chunk.
pub const SKINNED: u8 = 0xFF;
const HEADER: usize = 20;
const MAX_CLIPS: usize = 4;

/// One limb: its joint position in its parent's space and its parent (limbs come parent first).
#[repr(C)]
#[derive(Clone, Copy)]
struct Limb {
    joint: [i16; 3],
    parent: u8,
    _pad: u8,
}

/// One `SkinTransformation` (in its limb's run): the offset in the limb's space, its modif and its weight in percent.
/// Word aligned (the blob pads every table to 4), so the transform loop reads one as two words.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
struct Xf {
    off: [i16; 3],
    modif: u8,
    scale: u8,
}

/// One animation as the object stores it (`AnimationHeader`): joint indices into the frame data, which holds the static
/// values below `static_max` and one value a frame from each index above.
#[derive(Clone, Copy)]
struct Clip<'a> {
    frames: u16,
    static_max: u16,
    indices: &'a [u16],
    data: &'a [i16],
}

/// Limbs as bits (limb `l` is bit `l & 31` of word `l >> 5`); a limb past 63 always counts as set.
type Mask = [u32; 2];

/// Is limb `l` in `m`?
#[inline(always)]
fn posed(m: &Mask, l: usize) -> bool {
    m.get(l >> 5).map_or(true, |w| (w >> (l & 31)) & 1 != 0)
}

/// A borrowed view over a PRMK blob (see the module doc).
pub struct PrmSkin<'a> {
    base: Prm<'a>,
    limbs: &'a [Limb],
    chunk_limb: &'a [u8],
    first: &'a [u16],
    xfs: &'a [Xf],
    modifs: usize,
    vmap: &'a [u16],
    nfirst: &'a [u16],
    nlist: &'a [u16],
    clips: [Option<Clip<'a>>; MAX_CLIPS],
    frame_count: u16,
    workspace_words: u16,
    reach: u16,
    /// The limbs [`Self::pose`] places (limbs past 63 always): every limb something reads (a rigid chunk's, one with
    /// transformations or lit normals, one [`Self::keep_limb`] asked for) and their ancestors. The rest are not posed.
    need: Mask,
}

/// The pose [`PrmSkin::pose`] leaves in the workspace: each limb's world rotation and translation (model units), the
/// skinned chunks' vertex positions and their colour bytes (a lit vertex's normal still in its limb's space: the draw lights it
/// with [`PrmSkin::lit_group`]), in chunk order.
pub struct Posed<'w> {
    pub rot: &'w [Mat3I16],
    pub pos: &'w [[i32; 3]],
    pub verts: &'w [Pos],
    pub colors: &'w mut [Color],
}

impl<'a> PrmSkin<'a> {
    /// Parse a PRMK blob. `None` on bad magic, misalignment, truncation or a table that does not fit its counts.
    #[optimize(size)]
    pub fn new(b: &'a [u8]) -> Option<PrmSkin<'a>> {
        if b.len() < HEADER || b.as_ptr() as usize % 4 != 0 || &b[..4] != b"PRMK" {
            return None;
        }
        let n = b[4] as usize;
        let clip_count = b[5] as usize;
        let skinned = u16_at(b, 6) as usize;
        let base_len = u32_at(b, 8) as usize;
        let modifs = u16_at(b, 12) as usize;
        let transforms = u16_at(b, 14) as usize;
        let chunks = u16_at(b, 16) as usize;
        let workspace_words = u16_at(b, 18);
        if n == 0 || clip_count == 0 || clip_count > MAX_CLIPS || base_len % 4 != 0 {
            return None;
        }
        let base = Prm::new(b.get(HEADER..HEADER + base_len)?)?;
        if base.chunks().len() != chunks {
            return None;
        }
        let mut at = HEADER + base_len;
        let limbs: &[Limb] = slice(b, &mut at, n)?;
        let chunk_limb: &[u8] = slice(b, &mut at, chunks)?;
        let first: &[u16] = slice(b, &mut at, n + 1)?;
        let xfs: &[Xf] = slice(b, &mut at, transforms)?;
        let vmap: &[u16] = slice(b, &mut at, skinned)?;
        let nfirst: &[u16] = slice(b, &mut at, n + 1)?;
        let nlist: &[u16] = slice(b, &mut at, *nfirst.last()? as usize)?;
        let mut clips = [None; MAX_CLIPS];
        let mut frame_count = 0u16;
        let mut reach = 0u16;
        for clip in clips.iter_mut().take(clip_count) {
            let head: &[u16] = slice(b, &mut at, 4)?;
            let (frames, static_max, words) = (head[0], head[1], head[2] as usize);
            reach = reach.max(head[3]);
            let indices: &[u16] = slice(b, &mut at, (n + 1) * 3)?;
            let data: &[i16] = slice(b, &mut at, words)?;
            // Every index the frames read is inside the data (the cook sized it so).
            let reach = |i: u16| if i < static_max { i as usize } else { i as usize + frames as usize - 1 };
            if frames == 0 || indices.iter().any(|&i| reach(i) >= words) {
                return None;
            }
            frame_count = frame_count.checked_add(frames)?;
            *clip = Some(Clip { frames, static_max, indices, data });
        }
        let skinned_in_chunks: usize = base.chunks().iter().zip(chunk_limb)
            .filter(|(_, &l)| l == SKINNED).map(|(c, _)| c.num_verts as usize).sum();
        let ok = skinned_in_chunks == skinned
            && chunk_limb.iter().all(|&l| l == SKINNED || (l as usize) < n)
            && limbs.iter().enumerate().all(|(i, l)| if i == 0 { l.parent == 0xFF } else { (l.parent as usize) < i })
            && first.windows(2).all(|w| w[0] <= w[1]) && first.last().is_some_and(|&e| e as usize == transforms)
            && xfs.iter().all(|x| (x.modif as usize) < modifs && x.scale > 0)
            && vmap.iter().all(|&m| m == 0xFFFF || (m as usize) < modifs)
            && nfirst.windows(2).all(|w| w[0] <= w[1]) && nlist.iter().all(|&v| (v as usize) < skinned)
            && workspace_words as usize >= Self::words(n, modifs, skinned)
            // The copy loop reads a skinned chunk's positions and colours a word at a time.
            && base.chunks().iter().zip(chunk_limb).all(|(c, &l)| l != SKINNED || base.positions(c).as_ptr() as usize % 4 == 0);
        if !ok {
            return None;
        }
        let mut skin = PrmSkin { base, limbs, chunk_limb, first, xfs, modifs, vmap, nfirst, nlist, clips, frame_count, workspace_words, reach, need: [0; 2] };
        for l in 0..n {
            let rigid = chunk_limb.iter().any(|&c| c as usize == l);
            if rigid || first[l] != first[l + 1] || nfirst[l] != nfirst[l + 1] {
                skin.keep_limb(l);
            }
        }
        Some(skin)
    }

    /// Pose limb `l` (and its ancestors) every frame from now on: a limb read only from outside, by [`limb_point`].
    pub fn keep_limb(&mut self, l: usize) {
        let c = self.chain(l);
        self.need = [self.need[0] | c[0], self.need[1] | c[1]];
    }

    /// Limb `l` and its ancestors as a [`Self::need`] mask.
    fn chain(&self, mut l: usize) -> Mask {
        let mut m = [0u32; 2];
        while let Some(limb) = self.limbs.get(l) {
            if let Some(w) = m.get_mut(l >> 5) {
                *w |= 1 << (l & 31);
            }
            l = limb.parent as usize;
        }
        m
    }

    /// The workspace layout's size in words: per limb a translation (3 words) and a rotation (18 bytes), the joint table,
    /// per modif a weighted sum (3 words) and a position, and per skinned vertex a position and a colour (`skin_workspace_words`
    /// in the cook).
    const fn words(limbs: usize, modifs: usize, skinned: usize) -> usize {
        limbs * 3 + (limbs * 18).div_ceil(4) + ((limbs + 1) * 6).div_ceil(4) + modifs * 5 + skinned * 3
    }

    /// Words of workspace [`Self::pose`] needs.
    #[inline]
    pub fn workspace_words(&self) -> usize {
        self.workspace_words as usize
    }

    /// The farthest any vertex gets from the model's origin in any frame (model units): the whole-actor cull radius.
    #[inline]
    pub fn reach(&self) -> i32 {
        self.reach as i32
    }

    /// The base mesh (tris/UVs/colours/textures/chunk structure).
    #[inline]
    pub fn base(&self) -> &Prm<'a> {
        &self.base
    }

    /// Limbs in the skeleton.
    #[inline]
    pub fn limb_count(&self) -> usize {
        self.limbs.len()
    }

    /// The skinned vertices (indices into [`Posed::colors`]) whose lit normal limb `l` turns (`Skin_UpdateVertices`).
    #[inline]
    pub fn lit_group(&self, l: usize) -> &'a [u16] {
        match (self.nfirst.get(l), self.nfirst.get(l + 1)) {
            (Some(&a), Some(&b)) => self.nlist.get(a as usize..b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }

    /// Per chunk: the limb a rigid chunk is drawn under, or [`SKINNED`].
    #[inline]
    pub fn chunk_limbs(&self) -> &'a [u8] {
        self.chunk_limb
    }

    /// Frames of all clips together (a frame number counts through the clips back to back).
    #[inline]
    pub fn frame_count(&self) -> u16 {
        self.frame_count
    }

    /// Clip `clip` as (first frame, frame count), counting frames through the clips back to back.
    pub fn clip(&self, clip: usize) -> Option<(usize, usize)> {
        let len = |c: &Option<Clip>| c.map_or(0, |c| c.frames as usize);
        let this = self.clips.get(clip)?.as_ref()?;
        Some((self.clips[..clip].iter().map(len).sum(), this.frames as usize))
    }

    /// Pose frame `frame` (wraps over all clips) into `ws`: `SkelAnime_GetFrameData`, the limb matrices of
    /// `Skin_ApplyAnimTransformations` and the modif positions of `Skin_ApplyLimbModifications`, on the GTE. `None` if `ws` is
    /// smaller than [`Self::workspace_words`]. Resident: the nightmare's horses and the title's Epona share this one copy (the
    /// boot bank has no room for a second).
    #[inline]
    pub fn pose<'w>(&self, frame: usize, ws: &'w mut [u32]) -> Option<Posed<'w>> {
        self.pose_masked(frame, ws, self.need, true)
    }

    /// Only limb `limb` and its ancestors (their rotations and translations), for a horse out of view whose limb is still asked
    /// for ([`limb_point`]); the other limbs, the vertex positions and colours are left as they were.
    #[inline]
    pub fn pose_limb<'w>(&self, frame: usize, ws: &'w mut [u32], limb: usize) -> Option<Posed<'w>> {
        self.pose_masked(frame, ws, self.chain(limb), false)
    }

    /// [`Self::pose`] of the limbs in `need` (limbs past 63 always), and with `skin` false the limbs only. A limb
    /// outside `need` keeps whatever the workspace held.
    #[inline(never)]
    #[optimize(size)]
    pub fn pose_masked<'w>(&self, frame: usize, ws: &'w mut [u32], need: Mask, skin: bool) -> Option<Posed<'w>> {
        self.pose_impl::<false>(frame, ws, need, skin)
    }

    /// Host only: every limb posed the long way (each joint's rotation built and composed, as before the shortcuts), the
    /// reference [`Self::pose`] must match bit for bit.
    #[cfg(not(target_arch = "mips"))]
    pub fn pose_reference<'w>(&self, frame: usize, ws: &'w mut [u32]) -> Option<Posed<'w>> {
        self.pose_impl::<true>(frame, ws, [!0; 2], true)
    }

    /// Host only: does [`Self::pose`] place limb `l`?
    #[cfg(not(target_arch = "mips"))]
    pub fn needs(&self, l: usize) -> bool {
        posed(&self.need, l)
    }

    #[inline(always)]
    fn pose_impl<'w, const REFERENCE: bool>(&self, frame: usize, ws: &'w mut [u32], need: Mask, skin: bool) -> Option<Posed<'w>> {
        let n = self.limbs.len();
        let modifs = self.modifs;
        let skinned = self.vmap.len();
        if ws.len() < Self::words(n, modifs, skinned) {
            return None;
        }
        // Carve the workspace: translations (i32), rotations, joints, weighted sums, modif positions, vertex positions (all
        // 2-aligned or better from a 4-aligned base).
        let base = ws.as_mut_ptr();
        // SAFETY: the seven regions are disjoint, inside `ws` (sized above) and suitably aligned; `ws` is borrowed for 'w.
        let (pos, rot, joints, acc, mpos, verts, colors) = unsafe {
            let pos = core::slice::from_raw_parts_mut(base.cast::<[i32; 3]>(), n);
            let mut w = n * 3;
            let rot = core::slice::from_raw_parts_mut(base.add(w).cast::<Mat3I16>(), n);
            w += (n * 18).div_ceil(4);
            let joints = core::slice::from_raw_parts_mut(base.add(w).cast::<[i16; 3]>(), n + 1);
            w += ((n + 1) * 6).div_ceil(4);
            let acc = core::slice::from_raw_parts_mut(base.add(w).cast::<[i32; 3]>(), modifs);
            w += modifs * 3;
            let mpos = core::slice::from_raw_parts_mut(base.add(w).cast::<Pos>(), modifs);
            w += modifs * 2;
            let verts = core::slice::from_raw_parts_mut(base.add(w).cast::<Pos>(), skinned);
            w += skinned * 2;
            let colors = core::slice::from_raw_parts_mut(base.add(w).cast::<Color>(), skinned);
            (pos, rot, joints, acc, mpos, verts, colors)
        };

        // SkelAnime_GetFrameData: the frame's joint table (root translation, then each limb's ZYX rotation).
        let mut f = frame % self.frame_count.max(1) as usize;
        let clip = self.clips.iter().flatten().find(|c| {
            let inside = f < c.frames as usize;
            if !inside {
                f -= c.frames as usize;
            }
            inside
        })?;
        for (j, out) in joints.iter_mut().enumerate() {
            for (k, v) in out.iter_mut().enumerate() {
                let i = clip.indices[j * 3 + k];
                let at = if i < clip.static_max { i as usize } else { i as usize + f };
                *v = clip.data[at];
            }
        }

        // World matrices down the tree: limb 0 is its rotation at the root translation; every other limb is
        // `parent * Translate(joint) * RotateZYX(rotation)` (func_800A698C). Then Skin_ApplyLimbModifications (the arg3 == 0
        // path), limb by limb so each limb's matrix loads once: every transformation adds `weight * M * offset` to its
        // modif's sum (a modif's only transformation weighs 100, so it lands exactly, as the original's unweighted path).
        for a in acc.iter_mut() {
            *a = [0; 3];
        }
        for i in 0..n {
            if !posed(&need, i) {
                continue;
            }
            let [rx, ry, rz] = joints[i + 1];
            if i == 0 {
                let [x, y, z] = joints[0];
                pos[0] = [x as i32, y as i32, z as i32];
                rot[0] = crate::skeleton::euler_zyx((rx, ry, rz));
            } else {
                let p = self.limbs[i].parent as usize;
                pos[i] = place(&rot[p], pos[p], self.limbs[i].joint);
                // A joint with no rotation (most of a horse's still limbs) takes its parent's rotation as it is: the zero
                // angles give the exact identity (cosine 4096, sine 0), and the GTE's product with it is the parent's cells.
                rot[i] = if rx | ry | rz == 0 && !REFERENCE { rot[p] } else { compose(&rot[p], &crate::skeleton::euler_zyx((rx, ry, rz))) };
            }
            let xfs = &self.xfs[self.first[i] as usize..self.first[i + 1] as usize];
            if xfs.is_empty() || !skin {
                continue;
            }
            scene::load_rotation(&rot[i]);
            scene::load_translation(Vec3I32::new(pos[i][0], pos[i][1], pos[i][2]));
            for x in xfs {
                // SAFETY: `Xf` is 8 bytes, word aligned: two word loads instead of five narrow ones (RAM loads stall).
                let [xy, zw] = unsafe { *(x as *const Xf).cast::<[u32; 2]>() };
                let v = scene::transform_vertex_scheduled(Vec3I16::new(xy as i16, (xy >> 16) as i16, zw as i16));
                let s = (zw >> 24) as i32;
                let a = &mut acc[(zw >> 16) as u8 as usize];
                *a = [a[0] + v.x * s, a[1] + v.y * s, a[2] + v.z * s];
            }
        }
        if !skin {
            return Some(Posed { rot, pos, verts, colors });
        }
        // `(a +- 50) / 100` toward zero, as a multiply by the reciprocal (exact for every i32: high word of the product with
        // 0x51EB851F, shifted 5, plus one for a negative quotient) instead of a division (36 cycles).
        let round = |a: i32| {
            let d = a + if a < 0 { -50 } else { 50 };
            ((psx_math::Wide::mul(d, 0x51EB_851F).high() >> 5) + (d as u32 >> 31) as i32) as i16
        };
        for (out, a) in mpos.iter_mut().zip(acc.iter()) {
            *out = Pos { x: round(a[0]), y: round(a[1]), z: round(a[2]), pad: 0 };
        }

        // The skinned chunks' vertices take their modif's position (a vertex no modif writes keeps the base one), and their
        // colour bytes.
        let mut v = 0usize;
        for (chunk, &limb) in self.base.chunks().iter().zip(self.chunk_limb) {
            if limb != SKINNED {
                continue;
            }
            for (p, c) in self.base.positions(chunk).iter().zip(self.base.colors(chunk)) {
                let m = self.vmap[v];
                // SAFETY: the skinned chunks' positions are word aligned (checked in `new`), so are the colours after them and
                // the workspace: whole-word copies instead of unaligned pairs.
                unsafe {
                    let from: *const Pos = if m == 0xFFFF { p } else { &mpos[m as usize] };
                    *(&mut verts[v] as *mut Pos).cast::<[u32; 2]>() = *from.cast::<[u32; 2]>();
                    *(&mut colors[v] as *mut Color).cast::<u32>() = *(c as *const Color).cast::<u32>();
                }
                v += 1;
            }
        }
        Some(Posed { rot, pos, verts, colors })
    }
}

/// `left * right` on the GTE (three MVMVAs, one per column of `right`): a limb's world rotation from its parent's and its own.
/// Kept out of line; every skinned draw shares it.
#[inline(never)]
pub fn compose(left: &Mat3I16, right: &Mat3I16) -> Mat3I16 {
    scene::compose_rotation_scheduled(left, right)
}

/// `r * v + t` on the GTE (one MVMVA): a point given in a limb's space, placed by the limb's rotation and translation.
#[inline(never)]
pub fn place(r: &Mat3I16, t: [i32; 3], v: [i16; 3]) -> [i32; 3] {
    scene::load_rotation(r);
    scene::load_translation(Vec3I32::new(t[0], t[1], t[2]));
    let p = scene::transform_vertex_scheduled(Vec3I16::new(v[0], v[1], v[2]));
    [p.x, p.y, p.z]
}

/// A point given in limb `limb`'s space (`offset`, model units), placed in the model by the pose: `Skin_GetLimbPos` (Epona's
/// saddle for her rider, `EnHorse_PostDraw`). `None` past the skeleton.
#[inline]
pub fn limb_point(posed: &Posed, limb: usize, offset: [i16; 3]) -> Option<Pos> {
    let (r, t) = (posed.rot.get(limb)?, posed.pos.get(limb)?);
    let k = |row: &[i16; 3], t: i32| {
        let d = row.iter().zip(offset).map(|(&m, o)| m as i32 * o as i32).sum::<i32>();
        (t + ((d + 2048) >> 12)).clamp(i16::MIN as i32, i16::MAX as i32) as i16
    };
    Some(Pos { x: k(&r.m[0], t[0]), y: k(&r.m[1], t[1]), z: k(&r.m[2], t[2]), pad: 0 })
}

use psx_asset::le::{read_u16 as u16_at, read_u32 as u32_at};

/// `count` elements of `T` at `*at` (advanced past them and padded to 4).
fn slice<'a, T>(b: &'a [u8], at: &mut usize, count: usize) -> Option<&'a [T]> {
    let bytes = count.checked_mul(core::mem::size_of::<T>())?;
    let end = at.checked_add(bytes)?;
    if end > b.len() || *at % core::mem::align_of::<T>() != 0 {
        return None;
    }
    // SAFETY: in bounds and aligned (checked above; the blob base is 4-aligned); every T here is plain old data.
    let s = unsafe { core::slice::from_raw_parts(b.as_ptr().add(*at).cast::<T>(), count) };
    *at = (end + 3) & !3;
    Some(s)
}
