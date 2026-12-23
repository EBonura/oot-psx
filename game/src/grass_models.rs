//! Original gFieldBushDL, object_kusa standing grass and destroyed stump.

use crate::prm::Prm;

pub struct Bank<'a> {
    pub bush: Prm<'a>,
    pub grass: Prm<'a>,
    pub stump: Prm<'a>,
}

impl<'a> Bank<'a> {
    #[optimize(size)]
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.get(..4)? != b"GKB1" { return None; }
        let mut at = 16usize;
        let mut model = |index: usize| {
            let size = psx_math::le::get_u32(bytes, 4 + index * 4)? as usize;
            let end = at.checked_add(size)?;
            let prm = Prm::new(bytes.get(at..end)?)?;
            at = end;
            if prm.num_textures != 1 { return None; }
            Some(prm)
        };
        let bush = model(0)?;
        let grass = model(1)?;
        let stump = model(2)?;
        bush.texture_blob(0)?;
        if at != bytes.len() || grass.texture_blob(0)? != stump.texture_blob(0)? { return None; }
        Some(Self { bush, grass, stump })
    }
}
