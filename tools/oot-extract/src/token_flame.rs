//! The flame of the Gold Skulltula's token (gSkulltulaTokenFlameDL): two intensity tiles, the noise (32x32) scrolling under the
//! flame's shape (32x64), that the runtime mixes into one 4-bit texture as the noise moves.
use crate::model::Ps1Texture;
use crate::rom::Segments;
use crate::texture::{decode_rgba, TexInfo};

/// The flame's texture in the cooked token, and the noise appended last (`game/src/gold_token.rs` reads both).
pub const FLAME_TEXTURE: usize = 1;
const PRIM: [i32; 3] = [0xAA, 0xFF, 0xAA];
const ENV: [i32; 3] = [0, 0, 0xFF];
const LOD: i32 = 0x80;

/// The palette entry of alpha step `i`: `alpha = (noise - 255) * LOD + shape`, and the colour cycle in terms of it, times alpha.
fn ramp(i: i32) -> u16 {
    let alpha = i * 17;
    let mut out = 0u16;
    for channel in 0..3 {
        let c = (alpha + (255 - PRIM[channel]) * LOD / 255).clamp(0, 255);
        let light = (ENV[channel] + (PRIM[channel] - ENV[channel]) * c / 255) * alpha / 255;
        out |= ((light >> 3) as u16) << (channel * 5);
    }
    if out == 0 { 0 } else { out | 0x8000 }
}

fn steps(info: &TexInfo, segs: &Segments) -> Option<Ps1Texture> {
    let texels = decode_rgba(info, segs, None)?;
    let nibble = |p: &[u8; 4]| ((u32::from(p[0]) * 15 + 127) / 255) as u8;
    let pixels = texels.chunks_exact(2).map(|p| nibble(&p[0]) | nibble(&p[1]) << 4).collect();
    Some(Ps1Texture { width: info.width, height: info.height, format: 0, wrap_s: 0, wrap_t: 0, pixels, clut: (0..16).map(ramp).collect(), mips: Vec::new() })
}

/// Put the shape's steps in the flame's texture and append the noise's.
pub fn cook(textures: &mut Vec<Ps1Texture>, noise: &TexInfo, shape: &TexInfo, segs: &Segments) -> Result<(), String> {
    if (noise.width, noise.height, shape.width, shape.height) != (32, 32, 32, 64) || textures.len() != 3 {
        return Err(format!("token flame: noise {}x{}, shape {}x{}, {} textures", noise.width, noise.height, shape.width, shape.height, textures.len()));
    }
    textures[FLAME_TEXTURE] = steps(shape, segs).ok_or("token flame: unbound shape")?;
    textures.push(steps(noise, segs).ok_or("token flame: unbound noise")?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ramp_is_clear_then_blue_then_pale_green() {
        assert_eq!(ramp(0), 0);
        let channels = |v: u16| [v & 31, v >> 5 & 31, v >> 10 & 31];
        assert_eq!(channels(ramp(15)), [21, 31, 21]);
        let low = channels(ramp(4));
        assert!(low[2] > low[0] && low[2] > low[1], "{low:?}");
        assert!((1..16).all(|i| ramp(i) & 0x8000 != 0));
    }
}
