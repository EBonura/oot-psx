//! Chronological draw state used to reduce bound SKM recipes at triangle time.
//! Geometry extraction remains separate so a color cook cannot change culling.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct DrawSetup {
    pub high: u32,
    pub low: u32,
    pub prim: u32,
    pub env: u32,
    pub combine: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Alpha {
    One,
    Shade,
    Texel,
    Environment(u8),
    TexelEnvironment(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    Textured([u8; 3]),
    /// (`high` - `low`) * TEXEL0 * SHADE + `low`. The cook runs the texture from `low` to `high` and the runtime's SHADE
    /// multiplies the result, so `low` darkens with SHADE too: at most `low` * (1 - SHADE) under the original.
    Ramp { low: [u8; 3], high: [u8; 3] },
    ShadedFlat([u8; 3]),
}

impl Color {
    /// Fold the constant colours into decoded texels.
    pub fn bake(self, pixels: &mut [[u8; 4]]) {
        match self {
            Color::Textured(rgb) | Color::ShadedFlat(rgb) => multiply_rgb(pixels, rgb),
            Color::Ramp { low, high } => {
                for pixel in pixels {
                    for c in 0..3 {
                        let (from, to, t) = (u32::from(low[c]), u32::from(high[c]), u32::from(pixel[c]));
                        pixel[c] = ((from * (255 - t) + to * t) / 255) as u8;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SamplerKey {
    pub scale: [u32; 2],
    pub tile: [u32; 2],
    pub rect: [u32; 2],
    pub load: [u32; 6],
    pub palette: Option<[u32; 6]>,
    pub high: u32,
    pub low: u32,
    pub alpha: Alpha,
    pub color: Color,
}

pub struct State {
    pub draw: DrawSetup,
    tiles: [Option<[u32; 2]>; 8],
    rects: [Option<[u32; 2]>; 8],
    image: Option<[u32; 2]>,
    scale: Option<[u32; 2]>,
    loads: BTreeMap<u16, [u32; 6]>,
}

fn partial(old: u32, command: u32, value: u32) -> Result<u32, &'static str> {
    let len = (command & 255) + 1;
    let start = (command >> 8) & 255;
    if len > 32 || start + len > 32 {
        return Err("invalid partial othermode range");
    }
    let shift = 32 - start - len;
    let mask = (u32::MAX >> (32 - len)) << shift;
    Ok((old & !mask) | (value & mask))
}

fn rgb(value: u32) -> [u8; 3] {
    [(value >> 24) as u8, (value >> 16) as u8, (value >> 8) as u8]
}

impl State {
    pub fn new(draw: DrawSetup) -> Self {
        Self {
            draw,
            tiles: [None; 8],
            rects: [None; 8],
            image: None,
            scale: None,
            loads: BTreeMap::new(),
        }
    }

    /// Called in full DFS command order, including recipe callback lists.
    pub fn command(&mut self, a: u32, b: u32) -> Result<(), &'static str> {
        let tile = ((b >> 24) & 7) as usize;
        match a >> 24 {
            0xe2 => self.draw.low = partial(self.draw.low, a, b)?,
            0xe3 => self.draw.high = partial(self.draw.high, a, b)?,
            0xef => {
                self.draw.high = a & 0x00FF_FFFF;
                self.draw.low = b;
            }
            0xfa => self.draw.prim = b,
            0xfb => self.draw.env = b,
            0xfc => self.draw.combine = [a, b],
            0xf5 => self.tiles[tile] = Some([a, b]),
            0xf2 => self.rects[tile] = Some([a, b]),
            0xfd => self.image = Some([a, b]),
            0xd7 => self.scale = Some([a, b]),
            0xf0 | 0xf3 | 0xf4 => {
                let t = self.tiles[tile].ok_or("texture load without tile")?;
                let im = self.image.ok_or("texture load without image")?;
                self.loads
                    .insert((t[0] & 511) as u16, [im[0], im[1], a, b, t[0], t[1]]);
            }
            _ => {}
        }
        Ok(())
    }

    /// These exact two-cycle formulas cover all shipping face states. Alpha
    /// remains recorded for validation and keys; this concern preserves the
    /// existing PS1 alpha policy instead of approximating arbitrary blending.
    pub fn reduce(&self) -> Result<(Color, Alpha), &'static str> {
        if !matches!(self.draw.high, 0x0018_2C10 | 0x0018_AC10)
            || !matches!(self.draw.low, 0xC811_2078 | 0xC811_3078 | 0xC810_49D8 | 0x0C19_2078 | 0x0C19_3078)
        {
            return Err("unsupported effective cycle/render state");
        }
        let (a, b) = (self.draw.combine[0], self.draw.combine[1]);
        let (color, alpha) = match (a, b) {
            // Stick end grain: SHADE*PRIMITIVE then pass COMBINED,
            // including SHADE alpha. The SKM caller validates opaque vertices.
            (0xFC41_C7FF, 0xFFFF_FE38) if self.draw.prim as u8 == 255 => {
                (Color::ShadedFlat(rgb(self.draw.prim)), Alpha::Shade)
            }
            // Native Deku Baba stick DL uses primitive alpha directly.
            (0xFC12_7E03, 0xFFFF_F9FB) if self.draw.prim as u8 == 255 => {
                (Color::Textured(rgb(self.draw.prim)), Alpha::One)
            }
            // SetupDL25: cycle0 texel*shade, cycle1 combined*primitive;
            // alpha is texel*primitive-alpha, exactly texel for opaque prim.
            (0xFC12_7E03, 0xFF0F_F3FF) if self.draw.prim as u8 == 255 => {
                (Color::Textured(rgb(self.draw.prim)), Alpha::Texel)
            }
            (0xFC12_7E03, 0xFFFF_FDF8) => (Color::Textured(rgb(self.draw.prim)), Alpha::One),
            (0xFC12_7E60, 0xFFFF_F3F8) | (0xFC12_7E03, 0xFFFF_F3F8) => {
                (Color::Textured(rgb(self.draw.prim)), Alpha::Texel)
            }
            (0xFC12_7EA0, 0xFFFF_F3F8) => (Color::Textured(rgb(self.draw.env)), Alpha::Texel),
            // Gohma (object_goma): TEXEL0*SHADE, or TEXEL0*ENV (the env colour is set by the actor per frame: the cook
            // keeps the texture untinted and the runtime modulates its CLUT), with alpha TEXEL0*PRIMITIVE (opaque primitive).
            // Gohma's upper eyelid: TEXEL0*PRIMITIVE (the lid colour), vertex colours authored.
            (0xFC11_97FF, 0xFFFF_FE38) => (Color::Textured(rgb(self.draw.prim)), Alpha::One),
            (0xFC12_1603, 0xFFFF_FFF8) | (0xFC12_9603, 0xFFFF_FFF8) if self.draw.prim as u8 == 255 => {
                (Color::Textured(if a == 0xFC12_9603 { rgb(self.draw.env) } else { rgb(self.draw.prim) }), Alpha::Texel)
            }
            // Gohma's larva (object_gol): the shell is TEXEL0*PRIMITIVE with the texel's alpha, vertex colours authored.
            (0xFC12_FFFF, 0xFFFF_F238) => (Color::Textured(rgb(self.draw.prim)), Alpha::Texel),
            // The Deku scrub (object_hintnuts): TEXEL0*PRIMITIVE with the texel's alpha (the primitive stays white from its first display list).
            (0xFC11_FFFF, 0xFFFF_F238) => (Color::Textured(rgb(self.draw.prim)), Alpha::Texel),
            // Environment tint (cycle 1 COMBINED*ENV) with opaque alpha: the Skulltula body.
            (0xFC12_7E05, 0xFFFF_FDF8) => (Color::Textured(rgb(self.draw.env)), Alpha::One),
            (0xFC12_7E03, 0xFFFF_FBF8) => (
                Color::Textured(rgb(self.draw.prim)),
                Alpha::Environment(self.draw.env as u8),
            ),
            (0xFC12_7E05, 0xFFFF_FBF8) => (
                Color::Textured(rgb(self.draw.env)),
                Alpha::Environment(self.draw.env as u8),
            ),
            (0xFC12_7E60, 0xFF17_F3FF) => (
                Color::Textured(rgb(self.draw.prim)),
                Alpha::TexelEnvironment(self.draw.env as u8),
            ),
            // Fado's head (object_fa gFaDL): cycle 0 TEXEL0*SHADE with alpha TEXEL0*ENVIRONMENT, cycle 1 COMBINED*PRIMITIVE with
            // alpha TEXEL1*PRIM_LOD_FRAC + COMBINED. Under the opaque render modes this reducer accepts (no alpha compare) the
            // alpha only reaches coverage, so the TEXEL1 term is dropped and the texel's alpha is scaled by the environment's.
            (0xFC12_1A03, 0xFF5B_FFF8) => (
                Color::Textured(rgb(self.draw.prim)),
                Alpha::TexelEnvironment(self.draw.env as u8),
            ),
            (0xFC12_7EA0, 0xFF17_F3FF) => (
                Color::Textured(rgb(self.draw.env)),
                Alpha::TexelEnvironment(self.draw.env as u8),
            ),
            // The Gold Skulltula's shell: cycle 0 TEXEL0*SHADE, cycle 1 (PRIMITIVE-ENVIRONMENT)*COMBINED+ENVIRONMENT, opaque.
            (0xFC12_7E60, 0xF5FF_FD78) => {
                (Color::Ramp { low: rgb(self.draw.env), high: rgb(self.draw.prim) }, Alpha::One)
            }
            (0xFC41_FFFF, 0xFFFF_FC38) => (Color::ShadedFlat(rgb(self.draw.prim)), Alpha::One),
            // Native child empty sheath uses G_CC_PRIMITIVE, opaque black.
            // Black times any shade is exactly black; non-black constant
            // recipes still require a separately represented material.
            (0xFCFF_FFFF, 0xFFFD_FC38) if self.draw.prim == 0x0000_00FF => {
                (Color::ShadedFlat([0; 3]), Alpha::One)
            }
            _ => return Err("unsupported effective color/alpha combiner"),
        };
        Ok((color, alpha))
    }

    pub fn sampler(&self, color: Color, alpha: Alpha) -> Result<SamplerKey, &'static str> {
        self.sampler_coordinates(color, alpha, false)
    }

    /// Called only by walkers that implement the authored RDP coordinate shift.
    pub fn shifted_sampler(&self, color: Color, alpha: Alpha) -> Result<SamplerKey, &'static str> {
        self.sampler_coordinates(color, alpha, true)
    }

    fn sampler_coordinates(&self, color: Color, alpha: Alpha, shifts_supported: bool) -> Result<SamplerKey, &'static str> {
        let scale = self.scale.ok_or("textured face without scale")?;
        if scale[0] & 255 == 0 {
            return Err("textured face with texture disabled");
        }
        let i = ((scale[0] >> 8) & 7) as usize;
        let tile = self.tiles[i].ok_or("textured face without render tile")?;
        let rect = self.rects[i].ok_or("textured face without render rectangle")?;
        // Existing SKM UV extraction supports zero shift. Future shifted recipes
        // must add an explicit sampler implementation rather than silently bake.
        if !shifts_supported && tile[1] & 0x0000_3C0F != 0 {
            return Err("unsupported SKM texture shift");
        }
        let load = *self
            .loads
            .get(&((tile[0] & 511) as u16))
            .ok_or("render tile without TMEM load")?;
        let palette = if (tile[0] >> 21) & 7 == 2 {
            Some(
                *self
                    .loads
                    .get(&(256 + ((tile[1] >> 20) & 15) as u16 * 16))
                    .ok_or("CI sampler without palette load")?,
            )
        } else {
            None
        };
        Ok(SamplerKey {
            scale,
            tile,
            rect,
            load,
            palette,
            high: self.draw.high,
            low: self.draw.low,
            alpha,
            color,
        })
    }

    /// Whether the active combiner reads SHADE (mux 4) in a colour slot of either cycle. A face whose combiner does not (Gohma's
    /// TEXEL0*ENV and TEXEL0*PRIMITIVE faces) is drawn neutral: the authored vertex colours never reach the screen.
    pub fn color_uses_shade(&self) -> bool {
        let (w0, w1) = (self.draw.combine[0], self.draw.combine[1]);
        let a0 = (w0 >> 20) & 0xF;
        let c0 = (w0 >> 15) & 0x1F;
        let a1 = (w0 >> 5) & 0xF;
        let c1 = w0 & 0x1F;
        let b0 = (w1 >> 28) & 0xF;
        let b1 = (w1 >> 24) & 0xF;
        let d0 = (w1 >> 15) & 0x7;
        let d1 = (w1 >> 6) & 0x7;
        [a0, b0, c0, d0, a1, b1, c1, d1].iter().any(|&v| v == 4)
    }

    pub fn texture_enabled(&self) -> Option<bool> {
        self.scale.map(|s| s[0] & 255 != 0)
    }
}

/// Preserve existing intensity tint arithmetic while applying constant factors
/// to every decoded format. Alpha is deliberately untouched.
pub use crate::texture_bake::multiply_rgb;

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> DrawSetup {
        DrawSetup {
            high: 0x182C10,
            low: 0xC8112078,
            prim: 0x112233FF,
            env: 0x1E691B00,
            combine: [0xFC127EA0, 0xFFFFF3F8],
        }
    }
    #[test]
    fn native_setup25_preserves_texel_shade_primitive_and_opaque_alpha() {
        let mut draw = setup();
        draw.combine = [0xFC127E03, 0xFF0FF3FF];
        let mut state = State::new(draw);
        assert_eq!(state.reduce(), Ok((Color::Textured([17, 34, 51]), Alpha::Texel)));
        // This representation must not silently discard authored alpha scaling.
        state.draw.prim = 0x11223380;
        assert!(state.reduce().is_err());
    }

    #[test]
    fn native_dekubaba_stick_preserves_authored_primitive_color_and_alpha() {
        let mut draw = setup();
        draw.combine = [0xFC127E03, 0xFFFFF9FB];
        draw.prim = 0xF7A46DFF;
        let mut state = State::new(draw);
        assert_eq!(state.reduce(), Ok((Color::Textured([247, 164, 109]), Alpha::One)));
        state.draw.prim = 0xF7A46D80;
        assert!(state.reduce().is_err());
        state.draw.combine = [0xFC41C7FF, 0xFFFFFE38];
        state.draw.prim = 0xFFFF7FFF;
        assert_eq!(state.reduce(), Ok((Color::ShadedFlat([255, 255, 127]), Alpha::Shade)));
    }

    #[test]
    fn supported_color_families_and_alpha_are_explicit() {
        let mut s = State::new(setup());
        let cases = [
            (
                0xFC127E03,
                0xFFFFFDF8,
                Color::Textured([17, 34, 51]),
                Alpha::One,
            ),
            (
                0xFC127E60,
                0xFFFFF3F8,
                Color::Textured([17, 34, 51]),
                Alpha::Texel,
            ),
            (
                0xFC127EA0,
                0xFFFFF3F8,
                Color::Textured([30, 105, 27]),
                Alpha::Texel,
            ),
            (
                0xFC127E03,
                0xFFFFF3F8,
                Color::Textured([17, 34, 51]),
                Alpha::Texel,
            ),
            (
                0xFC127E03,
                0xFFFFFBF8,
                Color::Textured([17, 34, 51]),
                Alpha::Environment(0),
            ),
            (
                0xFC127E05,
                0xFFFFFBF8,
                Color::Textured([30, 105, 27]),
                Alpha::Environment(0),
            ),
            (
                0xFC127E60,
                0xFF17F3FF,
                Color::Textured([17, 34, 51]),
                Alpha::TexelEnvironment(0),
            ),
            (
                0xFC127EA0,
                0xFF17F3FF,
                Color::Textured([30, 105, 27]),
                Alpha::TexelEnvironment(0),
            ),
            (
                0xFC41FFFF,
                0xFFFFFC38,
                Color::ShadedFlat([17, 34, 51]),
                Alpha::One,
            ),
        ];
        for (a, b, c, alpha) in cases {
            s.command(a, b).unwrap();
            assert_eq!(s.reduce(), Ok((c, alpha)));
        }
        s.command(0xFC000000, 0).unwrap();
        assert!(s.reduce().is_err());
        s.draw = setup();
        s.draw.high = 0;
        assert!(s.reduce().is_err());
        s.draw = setup();
        s.draw.low = 0;
        assert!(s.reduce().is_err());
    }
    /// The Gold Skulltula's shell (object_st 0x3FB0, 0x43D8): cycle 0 TEXEL0*SHADE, cycle 1 (PRIMITIVE-ENVIRONMENT)*COMBINED+ENVIRONMENT.
    #[test]
    fn gold_shell_runs_from_environment_to_primitive() {
        let mut draw = setup();
        draw.combine = [0xFC12_7E60, 0xF5FF_FD78];
        draw.prim = 0xF0DC_1EFF;
        draw.env = 0x1414_00FF;
        let state = State::new(draw);
        assert_eq!(state.reduce(), Ok((Color::Ramp { low: [20, 20, 0], high: [240, 220, 30] }, Alpha::One)));
        let mut pixels = vec![[0, 0, 0, 255], [255, 255, 255, 255], [128, 128, 128, 9]];
        Color::Ramp { low: [20, 20, 0], high: [240, 220, 30] }.bake(&mut pixels);
        assert_eq!(pixels, vec![[20, 20, 0, 255], [240, 220, 30, 255], [130, 120, 15, 9]]);
    }
    #[test]
    fn partial_othermode_preserves_unselected_bits_and_rejects_bad_ranges() {
        assert_eq!(partial(0xFFFF0000, 0xE3000817, 0), Ok(0xFF000000));
        assert!(partial(0, 0xE300FF20, 0).is_err());
        assert_eq!(partial(0, 0xE300001F, 0x12345678), Ok(0x12345678));
    }
    #[test]
    fn full_sampler_requires_enabled_scale_loads_and_supported_shift() {
        let mut s = State::new(setup());
        s.command(0xFD100007, 0x06001000).unwrap();
        s.command(0xF5100000, 0x07000000).unwrap();
        s.command(0xF3000000, 0x07007000).unwrap();
        s.command(0xF5100000, 0).unwrap();
        s.command(0xF2000000, 0x0001C01C).unwrap();
        s.command(0xD7000001, 0xFFFFFFFF).unwrap();
        let key = s.sampler(Color::Textured([255; 3]), Alpha::Texel).unwrap();
        assert_eq!(key.load[1], 0x06001000);
        s.command(0xF5100000, 0x00001000).unwrap();
        assert!(s.sampler(Color::Textured([255; 3]), Alpha::Texel).is_err());
        s.command(0xF5100000, 0).unwrap();
        s.command(0xD7000000, 0xFFFFFFFF).unwrap();
        assert_eq!(s.texture_enabled(), Some(false));
        assert!(s.sampler(Color::Textured([255; 3]), Alpha::Texel).is_err());
    }
    #[test]
    fn native_empty_sheath_constant_black_is_exact_and_bounded() {
        let mut state = State::new(setup());
        state.draw.combine = [0xFCFF_FFFF, 0xFFFD_FC38];
        state.draw.prim = 255;
        assert_eq!(state.reduce(), Ok((Color::ShadedFlat([0; 3]), Alpha::One)));
        state.draw.prim = 0x0100_00FF;
        assert!(state.reduce().is_err());
        state.draw.prim = 254;
        assert!(state.reduce().is_err());
    }
    #[test]
    fn constant_factors_keep_alpha_and_original_floor_rounding() {
        for shade in 0..=255u8 {
            for factor in 0..=255u8 {
                let mut p = [[shade, shade, shade, 73]];
                multiply_rgb(&mut p, [factor; 3]);
                let expected = (shade as u16 * factor as u16 / 255) as u8;
                assert_eq!(p[0], [expected, expected, expected, 73]);
            }
        }
    }
}
