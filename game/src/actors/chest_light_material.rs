//! Demo_Tre_Lgt's actual two-cycle material. This is NOT the room ENV_ALPHA
//! lerp. Original I8 supplies equal R/G/B/A, including texel alpha. The caller
//! owns the raw source and output scratch under the same OBJECT_BOX kit loan.
//! PS1's binary STP/50% blend remains an approximation to continuous RDP alpha.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    pub shift: i8,
    pub origin: i16,
    pub rate: i16,
    pub period: u16,
    pub mask: u8,
    pub mode: u8,
}
impl Axis {
    #[inline(always)]
    fn sample(self, coordinate: i32, frame: u32, size: usize) -> Option<(usize, usize, u8)> {
        if self.period == 0 || self.mask > 10 || self.mode > 3 || !(-7..=7).contains(&self.shift) {
            return None;
        }
        let fixed = coordinate.checked_mul(32)?;
        let shifted = if self.shift >= 0 {
            fixed.checked_shl(self.shift as u32)?
        } else {
            fixed >> (-self.shift as u32)
        };
        // GameState.frames is u32 (game.h25). The original *-2 expression is
        // unsigned wrapping multiplication BEFORE %256: frame1 gives254.
        // Keep the separate 10.2 packing wrap and fractional filter precision.
        let phase = frame.wrapping_mul(self.rate as u32) % self.period as u32;
        let origin = (self.origin as i32 + phase as i32).rem_euclid(2048);
        let mut relative = shifted.checked_sub(origin.checked_mul(8)?)?;
        if self.mode & 2 != 0 {
            relative = relative.clamp(0, (size.checked_sub(1)? as i32).checked_mul(32)?);
        }
        let texel = relative >> 5;
        let fraction = (relative & 31) as u8;
        let map = |mut texel: i32| -> Option<usize> {
            if self.mask != 0 {
                let width = 1i32 << self.mask;
                if self.mode & 1 != 0 {
                    let phase = texel.rem_euclid(width * 2);
                    texel = if phase >= width {
                        width * 2 - 1 - phase
                    } else {
                        phase
                    };
                } else {
                    texel = texel.rem_euclid(width);
                }
            }
            usize::try_from(texel).ok().filter(|&i| i < size)
        };
        Some((
            map(texel)?,
            map(if fraction == 0 {
                texel
            } else {
                texel.checked_add(1)?
            })?,
            fraction,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub s: Axis,
    pub t: Axis,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Material {
    pub primitive: [u8; 3],
    pub environment: [u8; 3],
    pub primitive_lod: u8,
    pub filter: u8,
    pub tiles: [Tile; 2],
}

/// Bytes 2..48 of either material record: LOD 128, filter 2, primitive (255, 255, 180), environment (200, 255, 0), padding, then the
/// axes of both tiles (shift, mask, mode, origin, rate, period): S scrolls by 2 and by -2 at half scale over 64 texels, T is 32 texels
/// clamped and mirrored.
static WANT: [u8; 46] = [
    0x80, 2, 255, 255, 180, 200, 255, 0, 0, 0, //
    0, 6, 0, 0, 0, 2, 0, 0, 1, //
    0, 5, 3, 0, 0, 0, 0, 0, 8, //
    0xFF, 6, 0, 0, 0, 0xFE, 0xFF, 0, 1, //
    0, 5, 3, 0, 0, 0, 0, 0, 8,
];

pub struct Bank<'a> {
    records: &'a [u8],
    pub source: &'a [u8],
}
#[derive(Clone, Copy)]
pub struct Record {
    pub texture: u8,
    pub secondary: bool,
    pub material: Material,
}
impl<'a> Bank<'a> {
    #[inline(always)]
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() != 8 + 2 * 48 + 2048 || bytes.get(..8)? != b"TCM1\x02\x00\x00\x00" {
            return None;
        }
        let bank = Self {
            records: bytes.get(8..104)?,
            source: bytes.get(104..)?,
        };
        // Every byte of a record but its two identity bytes is fixed (`WANT`): the primitive and environment colours, the LOD, the
        // filter, the padding and both tiles' axes, so one comparison checks what reading each field would.
        for record in bank.records.chunks_exact(48) {
            if record[0] > 1 || record[1] > 1 {
                return None;
            }
            for (at, want) in WANT.iter().enumerate() {
                if record[2 + at] != *want {
                    return None;
                }
            }
        }
        if bank.records[0] == bank.records[48] || bank.records[1] == bank.records[49] {
            return None;
        }
        Some(bank)
    }
    /// The texture and "is the secondary" bytes of record `index` (`new` checked both records whole).
    #[inline(always)]
    pub fn ident(&self, index: usize) -> Option<(u8, bool)> {
        let e = self.records.chunks_exact(48).nth(index)?;
        Some((e[0], e[1] != 0))
    }
    #[inline(always)]
    pub fn record(&self, index: usize) -> Option<Record> {
        let e = self
            .records
            .get(index.checked_mul(48)?..index.checked_add(1)?.checked_mul(48)?)?;
        if e[1] > 1 || e[3] != 2 || e[10] != 0 || e[11] != 0 {
            return None;
        }
        let axis = |at: usize| Axis {
            shift: e[at] as i8,
            mask: e[at + 1],
            mode: e[at + 2],
            origin: i16::from_le_bytes([e[at + 3], e[at + 4]]),
            rate: i16::from_le_bytes([e[at + 5], e[at + 6]]),
            period: u16::from_le_bytes([e[at + 7], e[at + 8]]),
        };
        Some(Record {
            texture: e[0],
            secondary: e[1] != 0,
            material: Material {
                primitive: [e[4], e[5], e[6]],
                environment: [e[7], e[8], e[9]],
                primitive_lod: e[2],
                filter: e[3],
                tiles: [
                    Tile {
                        s: axis(12),
                        t: axis(21),
                    },
                    Tile {
                        s: axis(30),
                        t: axis(39),
                    },
                ],
            },
        })
    }
}

/// RDP's intermediate COMBINED is nine bits, NOT an eight-bit clamped colour.
/// Reference: angrylion-rdp-plus combiner.c color_combiner_equation and
/// combiner_2cycle_cycle0/1. Clamp only the final nine-bit pixel result.
#[inline(always)]
fn cycle(a: i32, b: i32, c: i32, d: i32) -> i32 {
    let ext = |v: i32| {
        if v & 0x180 == 0x180 {
            v | !0x1ff
        } else {
            v & 0x1ff
        }
    };
    let signed_c = (c << 23) >> 23;
    ((((ext(a) - ext(b)) * signed_c + (ext(d) << 8) + 128) & 0x1ffff) >> 8) & 0x1ff
}
#[inline(always)]
fn clamp9(v: i32) -> u8 {
    match (v >> 7) & 3 {
        0 | 1 => v as u8,
        2 => 255,
        _ => 0,
    }
}

// Two combiner cycles for the validated primitive [255,255,180], environment [200,255,0] and LOD 128, then `ps1_pixel`, with every
// constant folded: green is always 255, and its premultiplied value is twice the opacity. Blue alone can cross the signed nine-bit
// boundary in the first cycle, where it clamps to 255 and, for the brightest texels only, to 0. `v / 255` is `(v + 1 + (v >> 8)) >> 8`
// for every 16-bit `v`.
#[inline(always)]
fn light_pixel(a: u32, b: u32, alpha: u32) -> u16 {
    let opacity = (((a + b + 1) >> 1) * alpha + 128) >> 8;
    if opacity == 0 { return 0; }
    let ab = a * b;
    let red = (ab + a + 128) >> 8;
    let blue = (ab + a * 76 + 128) >> 8;
    let mut red = 200 + ((55 * red + 128) >> 8);
    let mut green = 255;
    let mut blue = if blue < 256 { (180 * blue + 128) >> 8 } else if blue < 330 { 255 } else { 0 };
    if opacity < 128 {
        let over_255 = |v: u32| (v + 1 + (v >> 8)) >> 8;
        green = opacity * 2;
        red = over_255(red * green + 127);
        blue = over_255(blue * green + 127);
    }
    let word = red >> 3 | green >> 3 << 5 | blue >> 3 << 10;
    // An opaque pixel is never black here: its green is 255.
    (if opacity < 217 { word | 0x8000 } else { word }) as u16
}

impl Bank<'_> {
    /// Compose the exact four-row upload used by the chest light.
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treasure_light.text")]
    #[cfg_attr(target_arch="mips",optimize(size))]
    pub(crate) fn compose_strip(&self, frame: u32, alpha: u8, origin_y: i32, output: &mut [u16]) -> bool {
        if self.source.len() != 2048 || output.len() != 512 || !(-8..=52).contains(&origin_y) {
            return false;
        }
        if alpha == 0 {
            output.fill(0);
            return true;
        }
        // Kept out of the products' constants: folded in as `alpha << 16` it makes the multiplier take its longest path.
        let alpha = core::hint::black_box(u32::from(alpha));
        for y in 0..4 {
            let t = (origin_y + y).clamp(0,31) as usize;
            let row: &[u8;64] = self.source[t*64..t*64+64].try_into().unwrap();
            // Every texel is read twice: from the scratchpad, in the room stack's bytes, which hold nothing between its calls.
            #[cfg(target_arch="mips")]
            let row = {
                // SAFETY: 64 bytes of the scratchpad that no live frame or reference covers; this runs on the RAM stack.
                let near = unsafe { &mut *(crate::room::ROOM_STACK::REGION.addr() as *mut [u8;64]) };
                *near = *row;
                &*near
            };
            let start = y as usize * 128;
            // `Bank::new` verified that both tiles sample this one I8 image, clamped down the picture. In half texels their columns are
            // 2*x-frame and x+frame, wrapping every 64 texels; on whole rows the RDP's triangle filter is one texel or the rounded
            // midpoint of two. Each tile walks the row in order, so every texel is read once and kept as the next pixel's left one.
            let texel = |at: u32| u32::from(row[at as usize & 63]);
            let mut at = 0u32.wrapping_sub(frame) >> 1;
            let mut half = frame;
            let mut left = texel(at);
            let (mut near, mut far) = (texel(half >> 1), texel((half >> 1) + 1));
            for pixel in &mut output[start..start + 128] {
                at += 1;
                let right = texel(at);
                let a = if frame & 1 == 0 { left } else { (left + right + 1) >> 1 };
                left = right;
                let b = if half & 1 == 0 { near } else { (near + far + 1) >> 1 };
                if half & 1 != 0 {
                    near = far;
                    far = texel((half >> 1) + 2);
                }
                half = half.wrapping_add(1);
                *pixel = light_pixel(a, b, alpha);
            }
            // All four rows above or below the texture clamp to one scanline.
            if y == 0 && (origin_y <= -3 || origin_y >= 31) {
                output.copy_within(0..128,128);
                output.copy_within(0..256,256);
                break;
            }
        }
        true
    }
}

impl Material {
    #[inline(always)]
    pub fn sample_rgba(
        self,
        source: &[u8],
        frame: u32,
        primitive_alpha: u8,
        u: i32,
        v: i32,
    ) -> Option<[u8; 4]> {
        if source.len() != 2048 || self.filter != 2 {
            return None;
        }
        let mut texels = [0; 2];
        for (index, tile) in self.tiles.iter().enumerate() {
            let (s, s1, sf) = tile.s.sample(u, frame, 64)?;
            let (t, t1, tf) = tile.t.sample(v, frame, 32)?;
            // Original G_TF_BILERP uses the RDP's triangular three-point
            // filter, not a four-corner bilinear or a point-only sample.
            // tex.c texture_pipeline_cycle, five-bit fractional precision.
            let a = source[t * 64 + s] as i32;
            let b = source[t * 64 + s1] as i32;
            let c = source[t1 * 64 + s] as i32;
            let d = source[t1 * 64 + s1] as i32;
            texels[index] = if sf as u16 + tf as u16 >= 32 {
                d + (((32 - sf as i32) * (c - d) + (32 - tf as i32) * (b - d) + 16) >> 5)
            } else {
                a + ((sf as i32 * (b - a) + tf as i32 * (c - a) + 16) >> 5)
            } as u8;
        }
        Some(self.rgba(texels[0], texels[1], primitive_alpha))
    }
    /// Original I8 format-derived alpha, not an opaque intensity substitute.
    #[inline(always)]
    pub fn rgba(self, texel0: u8, texel1: u8, primitive_alpha: u8) -> [u8; 4] {
        let mut pixel = [0; 4];
        for channel in 0..3 {
            let first = cycle(
                texel1 as i32,
                self.primitive[channel] as i32,
                texel0 as i32,
                texel0 as i32,
            );
            pixel[channel] = clamp9(cycle(
                self.primitive[channel] as i32,
                self.environment[channel] as i32,
                first,
                self.environment[channel] as i32,
            ));
        }
        let first_alpha = cycle(
            texel1 as i32,
            texel0 as i32,
            self.primitive_lod as i32,
            texel0 as i32,
        );
        pixel[3] = clamp9(cycle(first_alpha, 0, primitive_alpha as i32, 0));
        pixel
    }

    /// Output coordinates retain the signed original mesh domain. In
    /// particular T=-7..32 cannot be replaced with a wrapping 32-row bake.
    #[inline(never)]
    #[cfg_attr(
        target_arch = "mips",
        link_section = ".overlay.oot_treasure_light.text"
    )]
    pub fn compose(
        self,
        source: &[u8],
        source_size: [usize; 2],
        frame: u32,
        primitive_alpha: u8,
        origin: [i32; 2],
        size: [usize; 2],
        output: &mut [u16],
    ) -> bool {
        let Some(source_len) = source_size[0].checked_mul(source_size[1]) else {
            return false;
        };
        let Some(output_len) = size[0].checked_mul(size[1]) else {
            return false;
        };
        if source_size != [64, 32] || source.len() != source_len || output.len() != output_len {
            return false;
        }
        // Validate every sample before publishing any partial GPU upload.
        for y in 0..size[1] {
            for x in 0..size[0] {
                let Some(u) = origin[0].checked_add(x as i32) else {
                    return false;
                };
                let Some(v) = origin[1].checked_add(y as i32) else {
                    return false;
                };
                let Some(pixel) = self.sample_rgba(source, frame, primitive_alpha, u, v) else {
                    return false;
                };
                output[y * size[0] + x] = ps1_pixel(pixel);
            }
        }
        true
    }
}

/// Existing port policy: transparent zero, opaque high alpha, otherwise
/// Average blend with colour premultiplied below 50%. STP does not preserve
/// continuous original alpha. Actual before/after visual acceptance is needed.
#[inline(always)]
fn ps1_pixel(mut rgba: [u8; 4]) -> u16 {
    if rgba[3] == 0 {
        return 0;
    }
    let semi = rgba[3] < 217;
    let alpha = rgba[3] as u32;
    if rgba[3] < 128 {
        for c in &mut rgba[..3] {
            *c = ((*c as u32 * alpha * 2 + 127) / 255) as u8;
        }
    }
    let word = (rgba[0] as u16 >> 3) | ((rgba[1] as u16 >> 3) << 5) | ((rgba[2] as u16 >> 3) << 10);
    if semi {
        word | 0x8000
    } else {
        // PS1 zero is transparent regardless of a nonzero original alpha.
        // Keep a black texel black using the existing STP policy, not a
        // fabricated nonzero red channel to evade the transparent sentinel.
        if word == 0 {
            0x8000
        } else {
            word
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Both records use the TCM1 layout accepted by Bank::new. Vary every
    // source column and row so the oracle can detect wrap and clamp errors.
    fn fixture() -> [u8; 2152] {
        let mut data = [0; 2152];
        data[..8].copy_from_slice(b"TCM1\x02\x00\x00\x00");
        for i in 0..2 {
            let r = &mut data[8 + 48*i..56 + 48*i];
            r[..10].copy_from_slice(&[i as u8, i as u8, 128, 2, 255, 255, 180, 200, 255, 0]);
            for (j, a) in r[12..].chunks_exact_mut(9).enumerate() {
                if j % 2 == 0 {
                    a[0] = if j == 0 { 0 } else { 255 };
                    a[1] = 6;
                    a[5..7].copy_from_slice(&(if j == 0 { 2i16 } else { -2 }).to_le_bytes());
                    a[8] = 1;
                } else {
                    a[1] = 5;
                    a[2] = 3;
                    a[8] = 8;
                }
            }
        }
        for (i, v) in data[104..].iter_mut().enumerate() {
            *v = (i * 113 + (i >> 6) * 53) as u8;
        }
        data
    }

    /// The field-by-field check `Bank::new` made before it compared `WANT`.
    fn each_field_holds(bank: &Bank) -> Option<()> {
        let first = bank.record(0)?;
        let second = bank.record(1)?;
        if first.texture == second.texture || first.secondary == second.secondary {
            return None;
        }
        for record in [first, second] {
            if record.texture >= 2 {
                return None;
            }
            let m = record.material;
            if m.primitive != [255, 255, 180]
                || m.environment != [200, 255, 0]
                || m.primitive_lod != 0x80
                || m.filter != 2
            {
                return None;
            }
            for (index, tile) in m.tiles.iter().enumerate() {
                if tile.s.shift != -(index as i8)
                    || tile.s.mask != 6
                    || tile.s.mode != 0
                    || tile.s.origin != 0
                    || tile.s.rate != if index == 0 { 2 } else { -2 }
                    || tile.s.period != 256
                    || tile.t.shift != 0
                    || tile.t.mask != 5
                    || tile.t.mode != 3
                    || tile.t.origin != 0
                    || tile.t.period != 2048
                    || tile.t.rate != 0
                {
                    return None;
                }
            }
        }
        Some(())
    }

    #[test]
    fn one_comparison_refuses_what_each_field_check_refused() {
        let good = fixture();
        assert!(Bank::new(&good).is_some());
        let mut accepted = 0;
        for at in 8..104 {
            for value in 0..=255 {
                let mut data = good;
                data[at] = value;
                let fields = each_field_holds(&Bank { records: &data[8..104], source: &data[104..] }).is_some();
                assert_eq!(Bank::new(&data).is_some(), fields, "byte {at} = {value}");
                accepted += u32::from(fields);
            }
        }
        // Each byte's own value only: swapping one record's identity byte makes it equal the other's.
        assert_eq!(accepted, 96);
    }

    #[test]
    fn ident_is_the_records_own_identity() {
        let data = fixture();
        let bank = Bank::new(&data).unwrap();
        for i in 0..4 {
            assert_eq!(bank.ident(i), bank.record(i).map(|r| (r.texture, r.secondary)));
        }
    }

    #[test]
    fn every_light_pixel_matches_the_two_cycle_combiner() {
        let data = fixture();
        let material = Bank::new(&data).unwrap().record(0).unwrap().material;
        for a in 0..=255 {
            for b in 0..=255 {
                for alpha in 0..=255 {
                    assert_eq!(light_pixel(a.into(),b.into(),alpha.into()), ps1_pixel(material.rgba(a,b,alpha)),
                        "texels {a} {b}, alpha {alpha}");
                }
            }
        }
    }

    #[test]
    fn all_scroll_phases_match_the_original_three_point_sampler() {
        let data = fixture();
        let bank = Bank::new(&data).unwrap();
        for frame in (0..128).chain([u32::MAX - 1, u32::MAX]) {
            let material = bank.record((frame & 1) as usize).unwrap().material;
            for alpha in [0, 127, 255] {
                for y in (-8..56).step_by(4) {
                    let mut got = [0x5555; 512];
                    let mut want = [0; 512];
                    assert!(bank.compose_strip(frame, alpha, y, &mut got));
                    assert!(material.compose(bank.source, [64,32], frame, alpha, [0,y], [128,4], &mut want));
                    assert_eq!(got, want, "frame {frame} alpha {alpha} y {y}");
                }
            }
        }
    }
}
