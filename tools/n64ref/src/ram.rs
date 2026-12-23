//! Reader over an 8 MB N64 RDRAM dump taken with `n64dump` (NTSC 1.2 offsets).
//!
//! RDRAM is 32-bit word-byteswapped: an aligned u32/f32 reads little-endian
//! straight from the file, while a sub-word byte at virtual address V is at
//! host index `(V & !3) | (3 - (V & 3))`.

/// gPlayState in NTSC 1.2.
pub const PLAY: u32 = 0x801C_8D60;
/// PlayState.csCtx.
pub const CSCTX: u32 = PLAY + 0x1D64;
/// actorCtx.actorLists (8 bytes per ACTORCAT entry: length, head).
pub const ACTORLISTS: u32 = PLAY + 0x1C24 + 0x0C;
pub const ACTORCAT_BG: u32 = 1;
pub const ACTORCAT_PLAYER: u32 = 2;
pub const EN_HORSE_ID: u32 = 0x14;

pub struct Ram {
    d: Vec<u8>,
}

impl Ram {
    pub fn load(path: &str) -> Ram {
        match std::fs::read(path) {
            Ok(d) => Ram { d },
            Err(e) => fail(&format!("{path}: {e}")),
        }
    }

    #[cfg(test)]
    pub fn from_bytes(d: Vec<u8>) -> Ram {
        Ram { d }
    }

    fn word(&self, v: u32) -> [u8; 4] {
        let o = (v & 0xFF_FFFF) as usize;
        match self.d.get(o..o + 4) {
            Some(s) => [s[0], s[1], s[2], s[3]],
            None => fail(&format!("read past the end of the dump at 0x{v:08x}")),
        }
    }

    pub fn u32(&self, v: u32) -> u32 {
        u32::from_le_bytes(self.word(v))
    }

    pub fn f32(&self, v: u32) -> f64 {
        f32::from_le_bytes(self.word(v)) as f64
    }

    pub fn u8(&self, v: u32) -> u8 {
        let o = (v & 0xFF_FFFF) as usize;
        match self.d.get((o & !3) | (3 - (o & 3))) {
            Some(&b) => b,
            None => fail(&format!("read past the end of the dump at 0x{v:08x}")),
        }
    }

    pub fn u16(&self, v: u32) -> u32 {
        ((self.u8(v) as u32) << 8) | self.u8(v + 1) as u32
    }

    pub fn s16(&self, v: u32) -> i32 {
        let x = self.u16(v) as i32;
        if x >= 0x8000 {
            x - 0x1_0000
        } else {
            x
        }
    }

    pub fn actor_id(&self, a: u32) -> u32 {
        (self.u32(a) >> 16) & 0xFFFF
    }

    /// Head of an ACTORCAT's actor list.
    pub fn first_in_cat(&self, cat: u32) -> u32 {
        self.u32(ACTORLISTS + cat * 8 + 4)
    }

    /// First actor with `want_id` in a category, or 0.
    pub fn find_in_cat(&self, cat: u32, want_id: u32) -> u32 {
        let mut a = self.first_in_cat(cat);
        let mut n = 0;
        while valid(a) && n < 400 {
            if self.actor_id(a) == want_id {
                return a;
            }
            a = self.u32(a + 0x124);
            n += 1;
        }
        0
    }
}

pub fn valid(p: u32) -> bool {
    (0x8000_0000..0x8080_0000).contains(&p)
}

pub fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1)
}

/// Python-style `{x:W.Pf}`: fixed precision, right-aligned, `nan`/`inf` spelled
/// the way Python spells them.
pub fn ff(x: f64, width: usize, prec: usize) -> String {
    let s = if x.is_nan() {
        "nan".to_string()
    } else if x.is_infinite() {
        if x > 0.0 { "inf" } else { "-inf" }.to_string()
    } else {
        format!("{x:.prec$}")
    };
    format!("{s:>width$}")
}
