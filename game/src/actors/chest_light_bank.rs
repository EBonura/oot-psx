//! OBJECT_BOX child resources and exact scoped workspace. Factory callers
//! supply approved WORLD IDs; this file assigns no chunk/publication numbers.
//! The existing Models transaction owns rollback and the low-arena mark.
use crate::{
    chest_curve::Curve,
    chest_light_draw::Transform,
    chest_light_geometry::compositor::Compositor,
    chest_light_geometry::Geometry,
    prm::Pos,
    vram::{TexSlot, NO_MIP},
};

#[derive(Clone, Copy)]
pub struct ResourceIds {
    pub curve: u32,
    pub geometry: u32,
}
pub struct Resources<'a> {
    pub curve: Curve<'a>,
    pub geometry: Geometry<'a>,
}
impl Resources<'static> {
    /// Load below the existing Forest kit Guard mark. Interior omits this
    /// OBJECT_BOX child. A failure returns no view; the caller rolls back the
    /// SAME kit transaction, never an independent reusable child allocator.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
    pub fn load(ids: ResourceIds) -> Result<Self, crate::loader::LoadError> {
        use crate::loader::{self, LoadError};
        if ids.curve == ids.geometry {
            return Err(LoadError::Format);
        }
        Self::from_chunks(loader::load_result(ids.curve)?, loader::load_result(ids.geometry)?)
    }
    /// The same resources from chunks that are already resident (a room kit's views).
    #[inline(always)]
    pub fn from_chunks(curve: &'static [u8], geometry: &'static [u8]) -> Result<Self, crate::loader::LoadError> {
        use crate::loader::LoadError;
        let curve = Curve::new(curve).ok_or(LoadError::Format)?;
        let geometry = Geometry::new(geometry, &curve).ok_or(LoadError::Format)?;
        if curve.limbs()!=14 || geometry.model.num_chunks!=5 {return Err(LoadError::Format);}
        Ok(Self { curve, geometry })
    }
}

pub struct Workspace<'a> {
    pub transforms: &'a mut [Transform],
    pub vertices: &'a mut [Pos],
    pub strip: &'a mut [u32],
    pub slots: &'a mut [TexSlot],
    pub compositor: Option<Compositor>,
}
impl<'a> Workspace<'a> {
    /// Scalar storage is target-width independent; the borrowed control
    /// object itself contains references and must be measured on MIPS.
    #[inline(always)]
    pub fn words(resources: &Resources) -> Option<usize> {
        resources
            .curve
            .limbs()
            .checked_mul(core::mem::size_of::<Transform>())?
            .checked_add(
                (resources.geometry.model.num_verts as usize)
                    .checked_mul(core::mem::size_of::<Pos>())?,
            )?
            .checked_add(Compositor::STRIP_WORDS.checked_mul(4)?)?
            .checked_add(2usize.checked_mul(core::mem::size_of::<TexSlot>())?)
            .map(|n| n.div_ceil(4))
    }
    /// Reinterpret only fresh exclusive zeroed loader words. No borrowed
    /// source/pose escapes a draw loan; no stack-sized array or static bank.
    #[inline(always)]
    pub fn new(resources: &Resources, words: &'a mut [u32]) -> Option<Self> {
        if core::mem::align_of::<Transform>() > 4
            || core::mem::align_of::<Pos>() > 4
            || core::mem::align_of::<TexSlot>() > 4
            || words.len() != Self::words(resources)?
        {
            return None;
        }
        let nt = resources.curve.limbs();
        let nv = resources.geometry.model.num_verts as usize;
        let tbytes = nt.checked_mul(core::mem::size_of::<Transform>())?;
        let vbytes = nv.checked_mul(core::mem::size_of::<Pos>())?;
        let sbytes = Compositor::STRIP_WORDS.checked_mul(4)?;
        if tbytes % 4 != 0 || vbytes % 4 != 0 || core::mem::size_of::<TexSlot>() % 4 != 0 {
            return None;
        }
        // Zero words are the transforms', vertices' and strip's starting values (plain integers).
        words.fill(0);
        let base = words.as_mut_ptr().cast::<u8>();
        // SAFETY: disjoint sizes checked against exclusive words; all fields
        // initialized with valid typed values before constructing the slices.
        let (transforms, vertices, strip, slots) = unsafe {
            let tp = base.cast::<Transform>();
            let vp = base.add(tbytes).cast::<Pos>();
            let sp = base.add(tbytes + vbytes).cast::<u32>();
            let qp = base.add(tbytes + vbytes + sbytes).cast::<TexSlot>();
            for i in 0..2 {
                qp.add(i).write(TexSlot {
                    packet: psx_gpu::material::TexturedGouraudPacketMaterial::from_texture(
                        psx_gpu::material::TextureMaterial::new(0, 0),
                    ),
                    u_off: 0,
                    v_off: 0,
                    valid: false,
                    mip: [NO_MIP; 3],
                    fog_inv: [256; 3],
                });
            }
            (
                core::slice::from_raw_parts_mut(tp, nt),
                core::slice::from_raw_parts_mut(vp, nv),
                core::slice::from_raw_parts_mut(sp, Compositor::STRIP_WORDS),
                core::slice::from_raw_parts_mut(qp, 2),
            )
        };
        Some(Self {
            transforms,
            vertices,
            strip,
            slots,
            compositor: None,
        })
    }
    /// AFTER room layout/actor uploads. Exactly one original active child owns
    /// these two destinations; a second parent cannot alias their rect loan.
    #[inline(always)]
    pub fn admit_materials(&mut self) -> bool {
        if self.compositor.is_some() {
            return false;
        }
        self.compositor = Compositor::new();
        self.compositor.is_some()
    }
    /// Drain GPU first. Pause preserves Light/child keys but retires this
    /// material loan before room setup; scene exit destroys the child first.
    #[inline(always)]
    pub fn clear_materials(&mut self) {
        if let Some(mut compositor) = self.compositor.take() {
            compositor.clear(self.slots);
        } else {
            for slot in self.slots.iter_mut() {
                slot.valid = false;
            }
        }
    }
}

impl Workspace<'static> {
    #[inline(always)]
    pub fn reserve(resources: &Resources) -> Result<Self, crate::loader::LoadError> {
        let count = Self::words(resources).ok_or(crate::loader::LoadError::Arena)?;
        let words = crate::loader::reserve_scene_words(count)?;
        Self::new(resources, words).ok_or(crate::loader::LoadError::Format)
    }
}

// Canonical pack accounting uses these exact target layouts.
const _: () = assert!(core::mem::size_of::<Transform>() == 48);
const _: () = assert!(core::mem::size_of::<Pos>() == 8);
const _: () = assert!(core::mem::size_of::<TexSlot>() == 28);
const _: () = assert!(Compositor::STRIP_WORDS == 256);
