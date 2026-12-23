//! What a doorway's wall leaves in view of a door rising behind it (`tree_door::draw`).
use crate::prm::Prm;

/// The largest mesh of the door bank, in words.
pub const MESH_WORDS: usize = 96;

/// The model's mesh without what is over `top`, its texture unmoved; `None` when nothing is left. A model of the bank is one chunk
/// whose upper corners are all at the first one's height and texel row, straight above a lower corner each.
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_door.text")]
#[inline(never)]
#[optimize(size)]
pub fn cut_at<'b>(model: &Prm<'_>, top: i32, words: &'b mut [u32; MESH_WORDS]) -> Option<Prm<'b>> {
    let chunk = model.chunks().first()?;
    let (positions, uvs) = (model.positions(chunk), model.uvs(chunk));
    let corner = |i: usize| Some((i32::from(positions.get(i)?.y), i32::from(uvs.get(i)?.v)));
    let high = corner(0)?;
    let mut low = high;
    for i in model.triangles(chunk).first()?.indices() {
        let c = corner(i)?;
        if c.0 < low.0 { low = c; }
    }
    if low.0 >= top { return None; }
    let row = low.1 + (high.1 - low.1) * (top - low.0) / (high.0 - low.0);
    let source = model.bytes();
    let (data, len) = (psx_math::le::get_u32(source, 12)? as usize, psx_math::le::get_u32(source, 16)? as usize);
    // SAFETY: any bytes are a valid word, and the slice is the array's own.
    let out: &'b mut [u8] = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), MESH_WORDS * 4) };
    let out = out.get_mut(..len)?;
    out.copy_from_slice(source.get(..len)?);
    out[crate::prm::TEXTURE_COUNT_AT] = 0;
    let at = data + chunk.data_offset as usize;
    for (i, p) in positions.iter().enumerate() {
        if i32::from(p.y) > top {
            out[at + i * 8 + 2] = top as u8;
            out[at + i * 8 + 3] = (top >> 8) as u8;
            out[at + positions.len() * 12 + i * 2 + 1] = row as u8;
        }
    }
    Prm::new(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aligned(bytes: &[u8]) -> &'static [u8] {
        let words: Vec<u32> = bytes.chunks(4).map(|c| { let mut w = [0; 4]; w[..c.len()].copy_from_slice(c); u32::from_le_bytes(w) }).collect();
        let words = Vec::leak(words);
        // SAFETY: the leaked words live on, and any bytes are valid.
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len()) }
    }

    fn models(bank: &str) -> [Prm<'static>; 3] {
        let raw = std::fs::read(format!("{}/actors/{bank}.ddb", std::env::var("OOT_TREE_DATA").expect("cooked data"))).unwrap();
        assert_eq!(&raw[..4], b"DDB1");
        let mut at = 16;
        core::array::from_fn(|i| {
            let len = u32::from_le_bytes(raw[4 + i * 4..8 + i * 4].try_into().unwrap()) as usize;
            let part = Prm::new(aligned(&raw[at..at + len])).unwrap();
            at = (at + len + 3) & !3;
            part
        })
    }

    /// Both banks at every height: nothing over the lintel, the lower corners where they were, the texture running as before
    /// (within the rounding of a texel), and nothing at all once the model is past it.
    #[test]
    fn a_risen_door_and_its_bars_end_at_the_lintel() {
        for bank in ["deku_tree_door", "lair_door"] {
            for model in models(bank) {
                assert_eq!(model.chunks().len(), 1);
                let low = model.chunks().iter().flat_map(|c| model.positions(c)).map(|p| i32::from(p.y)).min().unwrap();
                for top in -120..=100 {
                    let mut words = [0; MESH_WORDS];
                    let cut = cut_at(&model, top, &mut words);
                    assert_eq!(cut.is_some(), top > low, "{bank} {top}");
                    let Some(cut) = cut else { continue };
                    for (a, b) in model.chunks().iter().zip(cut.chunks()) {
                        assert_eq!(model.triangles(a).len(), cut.triangles(b).len());
                        for tri in model.triangles(a) {
                            let ids = tri.indices();
                            for i in ids {
                                let (p, q) = (model.positions(a)[i], cut.positions(b)[i]);
                                assert_eq!((q.x, q.z, i32::from(q.y)), (p.x, p.z, i32::from(p.y).min(top)));
                                let Some(j) = ids.into_iter().find(|&j| { let o = model.positions(a)[j]; o.x == p.x && o.z == p.z && o.y < p.y }) else { continue };
                                let o = model.positions(a)[j];
                                let (up, down, got) = (model.uvs(a)[i], model.uvs(a)[j], cut.uvs(b)[i]);
                                for (up, down, got) in [(up.u, down.u, got.u), (up.v, down.v, got.v)] {
                                    let want = f32::from(down) + (f32::from(up) - f32::from(down)) * f32::from(q.y - o.y) / f32::from(p.y - o.y);
                                    assert!((want - f32::from(got)).abs() <= 1.0, "{bank} {top}: {want} {got}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The bars are a cut-out (their texture's alpha is 0 or 15) laid on the door's face, 2 units behind them: a decal.
    #[test]
    fn the_bars_are_a_cut_out_decal() {
        for bank in ["deku_tree_door", "lair_door"] {
            let [_, _, bars] = models(bank);
            for tri in bars.chunks().iter().flat_map(|c| bars.triangles(c)) {
                assert_eq!((tri.mode(), tri.flags & crate::prm::TRI_CUTOUT), (crate::prm::TRI_MODE_DEC, crate::prm::TRI_CUTOUT));
            }
        }
    }
}
