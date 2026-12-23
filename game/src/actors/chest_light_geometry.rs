//! Borrowed original curve-limb mesh mapping. The PRM prefix retains its TANM
//! footer, so an actor compositor can consume it without changing room state.
//! Geometry and texture slots must be cleared before the OBJECT_BOX kit retires.
use crate::{chest_curve::Curve,prm::Prm};
#[path="chest_light_material.rs"]
pub mod material;
#[path="chest_light_compositor.rs"]
pub mod compositor;

pub struct Geometry<'a>{pub model:Prm<'a>,records:&'a[u8],pub materials:material::Bank<'a>}
impl<'a> Geometry<'a>{
    #[inline(always)]
    pub fn new(bytes:&'a[u8],curve:&Curve)->Option<Self>{
        let footer=bytes.len().checked_sub(8)?;
        if bytes.get(footer+4..)?!=b"CLEN"{return None;}
        let start=u32::from_le_bytes(bytes.get(footer..footer+4)?.try_into().ok()?)as usize;
        let head=bytes.get(start..start.checked_add(8)?)?;
        if head.get(..4)?!=b"CLIM"{return None;}
        let count=u16::from_le_bytes([head[4],head[5]])as usize;
        let limbs=u16::from_le_bytes([head[6],head[7]])as usize;
        if limbs!=curve.limbs()||count==0||count>64{return None;}
        let end=start.checked_add(8)?.checked_add(count.checked_mul(2)?)?;
        if end>footer{return None;}
        let model=Prm::new(bytes.get(..start)?)?;
        // This child container owns explicit dynamic destinations. Its PRM
        // prefix contains geometry ONLY, not pretend blank texture blobs.
        if model.num_textures!=0{return None;}
        let materials=material::Bank::new(bytes.get(end..footer)?)?;
        if model.num_chunks as usize!=count{return None;}
        let records=bytes.get(start+8..end)?;
        let mut seen=[0u32;2];
        for record in records.chunks_exact(2){
            let limb=record[0]as usize;let lod=record[1]as usize;
            if limb>=limbs||lod>1||seen[lod]&(1u32<<limb)!=0{return None;}
            seen[lod]|=1u32<<limb;
        }
        // Validate the complete external material binding before a draw root
        // can consume generic geometry. No global PRM parser relaxation.
        for (chunk_index,chunk) in model.chunks().iter().enumerate(){
            let limb=records[chunk_index*2]as usize;
            if !matches!(limb,1|4|7|10|13){return None;}
            let secondary=limb!=1;
            for triangle in model.triangles(chunk){
                if triangle.flags&crate::prm::TRI_FLAT_COLOR!=0{return None;}
                if materials.ident(triangle.tex_id as usize)?!=(triangle.tex_id,secondary){return None;}
                if triangle.indices().iter().any(|&i|i>=chunk.num_verts as usize){return None;}
            }
        }
        Some(Self{model,records,materials})
    }
    /// Original LOD1 draws BOTH slots: this does not select just one LOD.
    /// Chunk order is original tree/DL order, including primitive inheritance.
    #[inline(always)]
    pub fn record(&self,chunk:usize)->Option<(usize,usize)>{
        let at=chunk.checked_mul(2)?;
        let r=self.records.get(at..at.checked_add(2)?)?;
        Some((r[0]as usize,r[1]as usize))
    }
}
