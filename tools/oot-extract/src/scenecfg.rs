//! Scene draw configs: what OoT's game code binds to segments 0x08..0x0D (and
//! the env/prim colours it leaves set) before a scene's rooms draw
//! (`Scene_DrawConfig*` in `src/code/z_scene_table.c`, scene -> config from
//! `include/tables/scene_table.h`).
//!
//! Room display lists call into those segments for anything the game animates
//! or swaps at runtime: env/prim colours that set a two-texture blend factor,
//! `Gfx_TexScroll` / `Gfx_TwoTexScroll` tile origins (water, lava, waterfalls),
//! day/night textures and flipbooks. The ROM alone can't resolve them, so the
//! walker asks this table.
//!
//! Values are for the state the port renders: a fresh save, child Link,
//! daytime (`nightFlag` 0, so index 0 of every day/night table), the scene's
//! base layer, no event flags and `roomCtx.drawParams` all 0. Anything that
//! depends on `gameplayFrames` is recorded as a rate so the runtime can play
//! it; colours that pulse with it (Death Mountain Crater's lava env, Outside
//! Ganon's Castle) are taken at frame 0.
//!
//! Texture offsets come from the NTSC 1.2 asset XMLs (`baseroms/ntsc-1.2/
//! config.yml` picks the file version).

/// One axis of a tile origin: `(c + sign * ((k * gameplayFrames) % m)) % 2048`
/// in 10.2 quarter texels (the helpers wrap at `512 << 2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub c: i16,
    pub k: i16,
    pub m: u16,
    pub neg: bool,
}

impl Axis {
    /// A constant origin.
    pub const fn fixed(c: i16) -> Axis {
        Axis { c, k: 0, m: 2048, neg: false }
    }
    /// `(k * f) % m`.
    pub const fn up(k: i16, m: u16) -> Axis {
        Axis { c: 0, k, m, neg: false }
    }
    /// `c - (k * f) % m`.
    pub const fn down(c: i16, k: i16, m: u16) -> Axis {
        Axis { c, k, m, neg: true }
    }
    pub fn is_static(&self) -> bool {
        self.k == 0
    }
    /// Origin in quarter texels at game frame `f`.
    pub fn at(&self, f: u32) -> i32 {
        let v = ((self.k as i64 * f as i64) % self.m as i64) as i32;
        let v = if self.neg { self.c as i32 - v } else { self.c as i32 + v };
        v.rem_euclid(2048)
    }
}

/// One tile's `SetTileSize` from a scroll helper: origin per axis and the tile
/// size the helper passes (`(w - 1) << 2` past the origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileScroll {
    pub s: Axis,
    pub t: Axis,
    pub w: u16,
    pub h: u16,
}

impl TileScroll {
    pub fn is_static(&self) -> bool {
        self.s.is_static() && self.t.is_static()
    }
}

/// What a segment DL does when a room DL calls it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Env(u32),
    Prim(u32),
    /// `SetTileSize` on tile 0 or 1.
    Tile(u8, TileScroll),
    /// The game changes this segment's env alpha at run time (Kokiri Forest's 0x0B: the Deku Tree withers in its ending and stays
    /// withered): a two-tile material bound through it is kept as a composite, which the runtime redraws at the alpha of the moment.
    Live,
}

/// What a segment is bound to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bind {
    /// A display list (scroll helper or a colour-setting DL); empty = gEmptyDL.
    Dl(&'static [Op]),
    /// A texture at `offset` inside the scene file.
    Texture(u32),
    /// A texture flipbook in the scene file: frame `(f & mask) >> shift`.
    Flipbook { offsets: &'static [u32], mask: u32, shift: u8 },
}

/// Which display-list buffer a binding was made on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pass {
    Opa,
    Xlu,
    Both,
}

pub struct SceneCfg {
    pub binds: &'static [(u8, Pass, Bind)],
    /// Env colour left set on the OPA / XLU buffer when the rooms draw.
    pub env: [u32; 2],
}

const G: u32 = 0x8080_8080;

const fn ts(s: Axis, t: Axis, w: u16, h: u16) -> TileScroll {
    TileScroll { s, t, w, h }
}

/// `Gfx_TwoTexScroll(...)` as a two-op DL.
const fn two(a: TileScroll, b: TileScroll) -> [Op; 2] {
    [Op::Tile(0, a), Op::Tile(1, b)]
}

/// The common water: `Gfx_TwoTexScroll(127 - f%128, k*f%128, w, h, 1, f%128,
/// k*f%128, w, h)` with the t modulus `mt`.
const fn water(k: i16, mt: u16, w: u16, h: u16) -> [Op; 2] {
    two(
        ts(Axis::down(127, 1, 128), Axis::up(k, mt), w, h),
        ts(Axis::up(1, 128), Axis::up(k, mt), w, h),
    )
}

const fn opa(seg: u8, b: Bind) -> (u8, Pass, Bind) {
    (seg, Pass::Opa, b)
}
const fn xlu(seg: u8, b: Bind) -> (u8, Pass, Bind) {
    (seg, Pass::Xlu, b)
}
const fn both(seg: u8, b: Bind) -> (u8, Pass, Bind) {
    (seg, Pass::Both, b)
}

const EMPTY: Bind = Bind::Dl(&[]);

macro_rules! dl {
    ($($op:expr),* $(,)?) => { Bind::Dl(&[$($op),*]) };
}

// ── The configs (z_scene_table.c, N64 order) ────────────────────────────────

const DEFAULT: SceneCfg = SceneCfg { binds: &[], env: [G, G] };

/// :1080. Seg 0x0A is the night overlay DL, empty from 7:00 to 18:30.
const HYRULE_FIELD: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Dl(&water(3, 128, 32, 32))),
        xlu(0x09, Bind::Dl(&water(10, 128, 32, 32))),
        xlu(0x0A, EMPTY),
    ],
    env: [G, G],
};

/// :1132.
const KAKARIKO: SceneCfg = SceneCfg { binds: &[opa(0x08, Bind::Texture(0x15B50))], env: [G, G] };

/// :1147.
const ZORAS_RIVER: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Dl(&water(6, 128, 32, 32))),
        xlu(0x09, Bind::Dl(&water(3, 128, 32, 32))),
        xlu(0x0A, Bind::Dl(&water(1, 128, 32, 32))),
    ],
    env: [G, G],
};

/// :1175. Fresh save, layer 0: spA3 = 128 (seg 0x0A), spA0 = 500 so seg
/// 0x0B's env alpha is spA0 * 0.1 = 50 (215 once EVENTCHKINF_07 is set, after
/// the Deku Tree dies), seg 0x0C scrolls by -drawParams[0] * 0.02 = 0.
const KOKIRI_FOREST: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x09, Bind::Dl(&water(1, 128, 32, 32))),
        xlu(0x08, Bind::Dl(&water(10, 128, 32, 32))),
        opa(0x0A, dl![Op::Env(0x8080_8080), Op::Live]),
        both(0x0B, dl![Op::Env(0x8080_8032), Op::Live]),
        opa(0x0C, Bind::Dl(&two(ts(Axis::fixed(0), Axis::fixed(0), 32, 16), ts(Axis::fixed(0), Axis::fixed(0), 32, 16)))),
    ],
    env: [G, G],
};

/// :1235. drawParams[0] = 0 for a child before the lake drains -> env alpha 168;
/// the OPA env is then set to (255,255,255,128).
const LAKE_HYLIA: SceneCfg = SceneCfg {
    binds: &[
        opa(
            0x08,
            dl![
                Op::Tile(0, ts(Axis::up(1, 2048), Axis::up(1, 2048), 32, 32)),
                Op::Tile(1, ts(Axis::fixed(0), Axis::fixed(0), 32, 32)),
                Op::Env(0x0000_00A8),
            ],
        ),
        opa(
            0x09,
            dl![
                Op::Tile(0, ts(Axis::down(0, 1, 2048), Axis::down(0, 1, 2048), 32, 32)),
                Op::Tile(1, ts(Axis::fixed(0), Axis::fixed(0), 16, 64)),
                Op::Env(0x0000_00A8),
            ],
        ),
    ],
    env: [0xFFFF_FF80, G],
};

/// :1263. Child: tile 1 t = 127 - f % 128.
const ZORAS_DOMAIN: SceneCfg = SceneCfg {
    binds: &[
        opa(0x0C, Bind::Dl(&two(ts(Axis::fixed(0), Axis::fixed(0), 64, 32), ts(Axis::fixed(0), Axis::down(127, 1, 128), 64, 32)))),
        xlu(0x08, Bind::Texture(0x8F98)),
    ],
    env: [G, G],
};

/// :1286.
const ZORAS_FOUNTAIN: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Dl(&two(ts(Axis::up(1, 128), Axis::fixed(0), 32, 32), ts(Axis::fixed(0), Axis::fixed(0), 32, 32)))),
        xlu(0x09, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(255, 2, 256), 64, 64), ts(Axis::fixed(0), Axis::down(255, 2, 256), 64, 64)))),
        xlu(0x0A, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 128), 32, 32), ts(Axis::fixed(0), Axis::up(1, 128), 32, 32)))),
    ],
    env: [G, G],
};

/// :1311.
const GERUDO_VALLEY: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(3, 1024), 32, 256), ts(Axis::fixed(0), Axis::up(3, 1024), 32, 256)))),
        xlu(0x09, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 256), 64, 64), ts(Axis::fixed(0), Axis::up(1, 256), 64, 64)))),
        xlu(0x0A, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(2, 128), 32, 32), ts(Axis::fixed(0), Axis::up(2, 128), 32, 32)))),
        opa(0x0B, Bind::Dl(&two(ts(Axis::fixed(0), Axis::fixed(0), 32, 32), ts(Axis::fixed(0), Axis::down(127, 3, 128), 32, 32)))),
        xlu(0x0C, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 128), 32, 32), ts(Axis::fixed(0), Axis::up(1, 128), 32, 32)))),
        xlu(0x0D, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 64), 16, 16), ts(Axis::fixed(0), Axis::up(1, 64), 16, 16)))),
    ],
    env: [G, G],
};

/// :1345.
const LOST_WOODS: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Dl(&two(ts(Axis::up(1, 128), Axis::fixed(0), 32, 16), ts(Axis::up(1, 128), Axis::fixed(0), 32, 16)))),
        xlu(0x09, Bind::Dl(&two(ts(Axis::down(127, 1, 128), Axis::up(1, 128), 32, 32), ts(Axis::up(1, 128), Axis::up(1, 128), 32, 32)))),
    ],
    env: [G, G],
};

/// :1375.
const DESERT_COLOSSUS: SceneCfg = SceneCfg {
    binds: &[opa(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::fixed(0), 32, 32), ts(Axis::fixed(0), Axis::down(127, 1, 128), 32, 32))))],
    env: [G, G],
};

/// :1399. The table is {night, day} and indexed by nightFlag, so day shows
/// gGerudoFortressNightWallTex.
const GERUDOS_FORTRESS: SceneCfg = SceneCfg { binds: &[opa(0x08, Bind::Texture(0x9678))], env: [G, G] };

/// :1408.
const HAUNTED_WASTELAND: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 128), 32, 32), ts(Axis::fixed(0), Axis::up(1, 128), 32, 32)))),
        xlu(0x09, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 128), 32, 32), ts(Axis::fixed(0), Axis::up(1, 128), 32, 32)))),
    ],
    env: [G, G],
};

/// :1430.
const HYRULE_CASTLE: SceneCfg = SceneCfg {
    binds: &[xlu(0x08, Bind::Dl(&water(10, 128, 32, 32))), xlu(0x09, Bind::Dl(&water(3, 128, 32, 32)))],
    env: [G, G],
};

/// :1454. Seg 0x08 is the night overlay, empty from 7:00 to 18:00.
const DEATH_MOUNTAIN_TRAIL: SceneCfg = SceneCfg { binds: &[xlu(0x08, EMPTY)], env: [G, G] };

/// :1488. OPA env (c, c, 255, 128), c = (coss(f * 1500) >> 8 >> 1) + 192: 0xFF
/// at frame 0 (coss(0) >> 8 = 127, 127 >> 1 = 63, + 192 = 255).
const DEATH_MOUNTAIN_CRATER: SceneCfg = SceneCfg {
    binds: &[opa(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 128), 32, 32), ts(Axis::fixed(0), Axis::up(1, 128), 32, 32))))],
    env: [0xFFFF_FF80, G],
};

/// :1517.
const GORON_CITY: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(127, 1, 128), 32, 32), ts(Axis::up(1, 128), Axis::fixed(0), 32, 32)))),
        xlu(0x08, Bind::Texture(0x9808)),
    ],
    env: [G, G],
};

/// :1544.
const LON_LON_RANCH: SceneCfg = SceneCfg { binds: &[opa(0x08, Bind::Texture(0x8180))], env: [G, G] };

/// :1559. Env alpha 64 on both passes.
const FIRE_TEMPLE: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(127, 1, 128), 32, 32), ts(Axis::down(127, 1, 128), Axis::fixed(0), 32, 32)))),
        opa(0x09, Bind::Dl(&two(ts(Axis::up(3, 128), Axis::down(127, 6, 128), 32, 32), ts(Axis::up(6, 128), Axis::down(127, 3, 128), 32, 32)))),
    ],
    env: [0x8080_8040, 0x8080_8040],
};

/// :234.
const DEKU_TREE: SceneCfg = SceneCfg {
    binds: &[xlu(0x09, Bind::Dl(&water(1, 128, 32, 32))), opa(0x08, Bind::Texture(0xBA08))],
    env: [G, G],
};

/// :278. Seg 0x09 OPA is the 8-frame lava flipbook, (f & 14) >> 1.
const DODONGOS_CAVERN: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Texture(0x12378)),
        opa(
            0x09,
            Bind::Flipbook {
                offsets: &[0x11F78, 0x14778, 0x14378, 0x13F78, 0x14B78, 0x13B78, 0x12F78, 0x12B78],
                mask: 14,
                shift: 1,
            },
        ),
        xlu(0x09, Bind::Dl(&two(ts(Axis::up(1, 256), Axis::fixed(0), 64, 32), ts(Axis::fixed(0), Axis::up(1, 128), 64, 32)))),
        opa(0x0A, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 128), 32, 32), ts(Axis::fixed(0), Axis::up(2, 128), 32, 32)))),
        opa(0x0B, dl![Op::Env(0xFFFF_FF00)]),
        opa(0x0C, dl![Op::Env(0xFFFF_FF00)]),
    ],
    env: [G, G],
};

/// :1584 (Jabu-Jabu proper; bdan_boss only scrolls seg 0x08 via TexScroll).
/// Seg 0x0D is a wobble matrix, not modelled here.
const JABU_JABU: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Dl(&two(ts(Axis::up(1, 128), Axis::up(2, 128), 32, 32), ts(Axis::down(127, 1, 128), Axis::up(2, 128), 32, 32)))),
        opa(0x0B, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(255, 4, 256), 32, 64), ts(Axis::fixed(0), Axis::down(255, 4, 256), 32, 64)))),
    ],
    env: [G, G],
};
const JABU_JABU_BOSS: SceneCfg = SceneCfg {
    binds: &[opa(0x08, dl![Op::Tile(0, ts(Axis::down(127, 1, 128), Axis::up(1, 128), 32, 32))])],
    env: [G, G],
};

/// :1040.
const FOREST_TEMPLE: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Texture(0x14D90)),
        xlu(0x09, Bind::Dl(&water(1, 128, 32, 32))),
        opa(0x0A, Bind::Dl(&water(1, 128, 32, 32))),
    ],
    env: [G, G],
};

/// :547 (non-MQ). drawParams[1] = 0: spB0 = 0, spAC = 0.
const WATER_TEMPLE: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x06, Bind::Texture(0x14CF0)),
        opa(0x08, dl![Op::Tile(0, ts(Axis::up(1, 2048), Axis::fixed(0), 32, 32)), Op::Tile(1, ts(Axis::fixed(0), Axis::fixed(0), 32, 32)), Op::Env(0x0000_00FF)]),
        opa(0x09, dl![Op::Tile(0, ts(Axis::up(1, 2048), Axis::fixed(0), 32, 32)), Op::Tile(1, ts(Axis::fixed(0), Axis::fixed(0), 32, 32)), Op::Env(0x0000_00FF)]),
        opa(0x0A, dl![Op::Tile(0, ts(Axis::up(1, 128), Axis::fixed(0), 32, 32)), Op::Tile(1, ts(Axis::fixed(0), Axis::fixed(0), 32, 32)), Op::Env(0x0000_00A0)]),
        opa(0x0B, dl![Op::Tile(0, ts(Axis::up(3, 2048), Axis::fixed(0), 32, 32)), Op::Tile(1, ts(Axis::fixed(0), Axis::fixed(0), 32, 32)), Op::Env(0x0000_00B9)]),
        xlu(0x0C, dl![Op::Tile(0, ts(Axis::up(1, 2048), Axis::up(1, 2048), 32, 32)), Op::Tile(1, ts(Axis::fixed(0), Axis::down(127, 1, 2048), 32, 32)), Op::Env(0x0000_0080)]),
        xlu(0x0D, dl![Op::Tile(0, ts(Axis::up(4, 2048), Axis::fixed(0), 32, 32)), Op::Tile(1, ts(Axis::up(4, 2048), Axis::fixed(0), 32, 32)), Op::Env(0x0000_0080)]),
    ],
    env: [G, G],
};

/// :497 (the boss room binds seg 0x08 on OPA instead of XLU).
const SHADOW_TEMPLE: SceneCfg = SceneCfg {
    binds: &[xlu(0x08, Bind::Dl(&two(ts(Axis::up(2, 128), Axis::fixed(0), 32, 32), ts(Axis::up(2, 128), Axis::fixed(0), 32, 32))))],
    env: [G, G],
};
const SHADOW_TEMPLE_BOSS: SceneCfg = SceneCfg {
    binds: &[opa(0x08, Bind::Dl(&two(ts(Axis::up(2, 128), Axis::fixed(0), 32, 32), ts(Axis::up(2, 128), Axis::fixed(0), 32, 32))))],
    env: [G, G],
};

/// :1071. Sets no env colour: the rooms draw with whatever the previous
/// buffer state was; the default DL's grey is assumed.
const SPIRIT_TEMPLE: SceneCfg = SceneCfg { binds: &[xlu(0x08, Bind::Texture(0x18940))], env: [G, G] };

/// :1662.
const INSIDE_GANONS_CASTLE: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Dl(&water(1, 512, 32, 128))),
        xlu(0x09, Bind::Dl(&water(1, 128, 32, 32))),
        opa(0x0A, Bind::Dl(&water(1, 128, 32, 32))),
    ],
    env: [G, G],
};

/// :876.
const GERUDO_TRAINING_GROUND: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Texture(0xF930)),
        opa(0x09, Bind::Dl(&water(1, 128, 32, 32))),
        xlu(0x0A, Bind::Dl(&water(1, 128, 32, 32))),
    ],
    env: [G, G],
};

/// :253.
const DEKU_TREE_BOSS: SceneCfg = SceneCfg {
    binds: &[xlu(0x08, Bind::Dl(&two(ts(Axis::up(2, 256), Axis::fixed(0), 64, 32), ts(Axis::fixed(0), Axis::up(2, 128), 64, 32))))],
    env: [G, G],
};

/// :620. OPA env alpha = drawParams[0] = 0, XLU 145.
const WATER_TEMPLE_BOSS: SceneCfg = SceneCfg {
    binds: &[opa(0x08, Bind::Dl(&two(ts(Axis::up(1, 2048), Axis::fixed(0), 32, 32), ts(Axis::fixed(0), Axis::fixed(0), 32, 32))))],
    env: [0x8080_8000, 0x8080_8091],
};

/// :315. temp = drawParams[0] / 255 = 0.
const TEMPLE_OF_TIME: SceneCfg = SceneCfg {
    binds: &[
        both(0x08, dl![Op::Prim(0xFFFF_FFFF)]),
        both(0x09, dl![Op::Prim(0x4C4C_4CFF)]),
        both(0x0A, dl![Op::Env(0x0000_0000)]),
        both(0x0B, dl![Op::Prim(0x5959_59FF), Op::Env(0x0000_0000)]),
        both(0x0C, dl![Op::Prim(0xFFFF_FFFF), Op::Env(0x0000_0000)]),
        both(0x0D, dl![Op::Env(0x0000_0000)]),
    ],
    env: [G, G],
};

/// :376.
const GROTTOS: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(1, 64), 256, 16))]),
        xlu(0x09, Bind::Dl(&water(1, 128, 32, 32))),
        opa(0x0A, Bind::Dl(&two(ts(Axis::fixed(0), Axis::fixed(0), 32, 32), ts(Axis::fixed(0), Axis::down(127, 1, 128), 32, 32)))),
        opa(0x0B, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(1, 128), 32, 32))]),
        xlu(0x0C, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(50, 2048), 8, 512), ts(Axis::fixed(0), Axis::up(60, 2048), 8, 512)))),
        opa(0x0D, Bind::Dl(&two(ts(Axis::fixed(0), Axis::fixed(0), 32, 64), ts(Axis::fixed(0), Axis::up(1, 128), 32, 32)))),
    ],
    env: [G, G],
};

/// :407.
const CHAMBER_OF_THE_SAGES: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(2, 256), 64, 64))]),
        opa(0x0A, Bind::Dl(&water(1, 128, 32, 32))),
        xlu(0x09, Bind::Dl(&two(ts(Axis::down(127, 1, 128), Axis::up(1, 256), 32, 64), ts(Axis::fixed(0), Axis::fixed(0), 32, 128)))),
    ],
    env: [G, G],
};

/// :435.
const GREAT_FAIRY_FOUNTAIN: SceneCfg = SceneCfg {
    binds: &[xlu(0x08, Bind::Dl(&water(3, 256, 32, 64))), xlu(0x09, Bind::Dl(&water(3, 128, 32, 32)))],
    env: [G, G],
};

/// :638.
const SHOOTING_GALLERY: SceneCfg = SceneCfg {
    binds: &[opa(0x08, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(1, 64), 4, 16))])],
    env: [G, G],
};

/// :652 (the day courtyard also scrolls seg 0x09).
const CASTLE_COURTYARD: SceneCfg = SceneCfg { binds: &[xlu(0x08, Bind::Dl(&water(3, 128, 32, 32)))], env: [G, G] };
const CASTLE_COURTYARD_DAY: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Dl(&water(3, 128, 32, 32))),
        xlu(0x09, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(10, 256), 32, 64))]),
    ],
    env: [G, G],
};

/// :676 (outside Ganon's castle proper adds segs 0x08/0x09). OPA env grey
/// pulses with coss(f * 1500): 255 at frame 0.
const OUTSIDE_GANONS_CASTLE: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x09, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(1, 256), 64, 64))]),
        xlu(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(255, 1, 256), 64, 64), ts(Axis::fixed(0), Axis::up(1, 256), 64, 64)))),
        opa(0x0B, Bind::Dl(&two(ts(Axis::down(255, 1, 128), Axis::up(1, 128), 32, 32), ts(Axis::up(1, 128), Axis::up(1, 128), 32, 32)))),
    ],
    env: [0xFFFF_FF80, G],
};
const GANON_DEMO: SceneCfg = SceneCfg {
    binds: &[opa(0x0B, Bind::Dl(&two(ts(Axis::down(255, 1, 128), Axis::up(1, 128), 32, 32), ts(Axis::up(1, 128), Axis::up(1, 128), 32, 32))))],
    env: [0xFFFF_FF80, G],
};

/// :775.
const ICE_CAVERN: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Texture(0xF9F0)),
        opa(0x09, Bind::Dl(&water(1, 128, 32, 32))),
        xlu(0x0A, Bind::Dl(&water(1, 128, 32, 32))),
    ],
    env: [G, G],
};

/// :730.
const GANONS_TOWER_COLLAPSE_EXTERIOR: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 512), 64, 128), ts(Axis::fixed(0), Axis::down(511, 1, 512), 64, 128)))),
        opa(0x09, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(1, 256), 32, 64), ts(Axis::fixed(0), Axis::down(255, 1, 256), 32, 64)))),
        xlu(0x0A, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(20, 2048), 16, 512), ts(Axis::fixed(0), Axis::up(30, 2048), 16, 512)))),
    ],
    env: [0xFFFF_FF80, G],
};

/// :476.
const FAIRYS_FOUNTAIN: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, Bind::Dl(&water(3, 128, 32, 32))),
        xlu(0x09, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(1, 64), 256, 16))]),
    ],
    env: [G, G],
};

/// :528. Sets no env colour (default grey assumed).
const THIEVES_HIDEOUT: SceneCfg = SceneCfg {
    binds: &[
        opa(0x09, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(3, 128), 32, 32))]),
        xlu(0x08, Bind::Texture(0xBD20)),
    ],
    env: [G, G],
};

/// :941.
const BOMBCHU_BOWLING: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, dl![Op::Tile(0, ts(Axis::down(127, 4, 128), Axis::fixed(0), 32, 32))]),
        opa(0x09, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(5, 64), 16, 16))]),
        opa(0x0A, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::down(63, 2, 64), 16, 16))]),
        xlu(0x0B, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(127, 3, 128), 32, 32), ts(Axis::fixed(0), Axis::fixed(0), 32, 32)))),
    ],
    env: [G, G],
};

/// :801.
const ROYAL_FAMILYS_TOMB: SceneCfg = SceneCfg {
    binds: &[
        xlu(0x08, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(1, 64), 256, 16))]),
        xlu(0x09, Bind::Dl(&two(ts(Axis::fixed(0), Axis::up(60, 2048), 8, 512), ts(Axis::fixed(0), Axis::up(50, 2048), 8, 512)))),
        opa(0x0A, Bind::Dl(&two(ts(Axis::down(127, 1, 128), Axis::fixed(0), 32, 32), ts(Axis::up(1, 128), Axis::fixed(0), 32, 32)))),
        xlu(0x0B, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(1023, 6, 1024), 16, 256), ts(Axis::fixed(0), Axis::down(1023, 3, 1024), 16, 256)))),
    ],
    env: [G, G],
};

/// :827.
const LAKESIDE_LABORATORY: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, Bind::Dl(&two(ts(Axis::fixed(0), Axis::fixed(0), 32, 32), ts(Axis::fixed(0), Axis::up(1, 128), 32, 32)))),
        xlu(0x0A, Bind::Dl(&water(1, 128, 32, 32))),
        xlu(0x09, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::down(255, 10, 256), 32, 64))]),
    ],
    env: [G, G],
};

/// :968.
const LON_LON_BUILDINGS: SceneCfg = SceneCfg { binds: &[xlu(0x08, Bind::Texture(0x5210))], env: [G, G] };

/// :992. Child by day: index 0 (view 2 on seg 0x08, view 1 on seg 0x09).
const MARKET_GUARD_HOUSE: SceneCfg = SceneCfg {
    binds: &[opa(0x08, Bind::Texture(0x2350)), opa(0x09, Bind::Texture(0x6550))],
    env: [G, G],
};

/// :1015.
const POTION_SHOP_GRANNY: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(3, 128), 32, 32))]),
        xlu(0x09, Bind::Dl(&two(ts(Axis::fixed(0), Axis::down(1023, 3, 1024), 16, 256), ts(Axis::fixed(0), Axis::down(1023, 6, 1024), 16, 256)))),
    ],
    env: [G, G],
};

/// :851.
const CALM_WATER: SceneCfg = SceneCfg { binds: &[xlu(0x08, Bind::Dl(&water(1, 128, 32, 32)))], env: [G, G] };

/// :459.
const GRAVE_EXIT_LIGHT_SHINING: SceneCfg = SceneCfg {
    binds: &[xlu(0x08, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(1, 64), 256, 16))])],
    env: [G, G],
};

/// :1699. Sets no... sets env grey on both passes.
const BESITU: SceneCfg = SceneCfg {
    binds: &[
        opa(0x08, dl![Op::Tile(0, ts(Axis::down(127, 2, 128), Axis::fixed(0), 32, 64))]),
        opa(0x09, dl![Op::Tile(0, ts(Axis::fixed(0), Axis::up(2, 512), 128, 128))]),
    ],
    env: [G, G],
};

/// :921. Prim alpha = drawParams[0] + 127 = 127.
const FISHING_POND: SceneCfg = SceneCfg {
    binds: &[xlu(
        0x08,
        dl![
            Op::Tile(0, ts(Axis::down(127, 1, 128), Axis::up(1, 128), 32, 32)),
            Op::Tile(1, ts(Axis::up(1, 128), Axis::up(1, 128), 32, 32)),
            Op::Prim(0xFFFF_FF7F),
        ],
    )],
    env: [G, G],
};

/// :1691, :1695: screen shake only (no segment binds, no colours set).
const COLLAPSE_INTERIOR: SceneCfg = SceneCfg { binds: &[], env: [G, G] };

/// The draw config of `scene` (decomp scene file name without `_scene`), or
/// `None` for a name the scene table doesn't list.
pub fn for_scene(scene: &str) -> Option<&'static SceneCfg> {
    Some(match scene {
        "spot00" => &HYRULE_FIELD,
        "spot01" => &KAKARIKO,
        "spot03" => &ZORAS_RIVER,
        "spot04" => &KOKIRI_FOREST,
        "spot06" => &LAKE_HYLIA,
        "spot07" => &ZORAS_DOMAIN,
        "spot08" => &ZORAS_FOUNTAIN,
        "spot09" => &GERUDO_VALLEY,
        "spot10" => &LOST_WOODS,
        "spot11" => &DESERT_COLOSSUS,
        "spot12" => &GERUDOS_FORTRESS,
        "spot13" => &HAUNTED_WASTELAND,
        "spot15" => &HYRULE_CASTLE,
        "spot16" => &DEATH_MOUNTAIN_TRAIL,
        "spot17" => &DEATH_MOUNTAIN_CRATER,
        "spot18" => &GORON_CITY,
        "spot20" => &LON_LON_RANCH,
        "HIDAN" | "FIRE_bs" => &FIRE_TEMPLE,
        "ydan" => &DEKU_TREE,
        "ddan" => &DODONGOS_CAVERN,
        "bdan" => &JABU_JABU,
        "bdan_boss" => &JABU_JABU_BOSS,
        "Bmori1" => &FOREST_TEMPLE,
        "MIZUsin" => &WATER_TEMPLE,
        "HAKAdan" | "HAKAdanCH" => &SHADOW_TEMPLE,
        "HAKAdan_bs" => &SHADOW_TEMPLE_BOSS,
        "jyasinzou" => &SPIRIT_TEMPLE,
        "ganontika" => &INSIDE_GANONS_CASTLE,
        "men" => &GERUDO_TRAINING_GROUND,
        "ydan_boss" => &DEKU_TREE_BOSS,
        "MIZUsin_bs" => &WATER_TEMPLE_BOSS,
        "tokinoma" => &TEMPLE_OF_TIME,
        "kakusiana" => &GROTTOS,
        "kenjyanoma" => &CHAMBER_OF_THE_SAGES,
        "daiyousei_izumi" | "yousei_izumi_yoko" => &GREAT_FAIRY_FOUNTAIN,
        "syatekijyou" => &SHOOTING_GALLERY,
        "hairal_niwa" => &CASTLE_COURTYARD_DAY,
        "hairal_niwa2" | "hairal_niwa_n" => &CASTLE_COURTYARD,
        "ganon_tou" => &OUTSIDE_GANONS_CASTLE,
        "ganon_demo" => &GANON_DEMO,
        "ice_doukutu" => &ICE_CAVERN,
        "ganon_final" => &GANONS_TOWER_COLLAPSE_EXTERIOR,
        "hakaana2" | "yousei_izumi_tate" => &FAIRYS_FOUNTAIN,
        "gerudoway" => &THIEVES_HIDEOUT,
        "bowling" => &BOMBCHU_BOWLING,
        "hakaana_ouke" => &ROYAL_FAMILYS_TOMB,
        "hylia_labo" => &LAKESIDE_LABORATORY,
        "souko" => &LON_LON_BUILDINGS,
        "miharigoya" => &MARKET_GUARD_HOUSE,
        "mahouya" => &POTION_SHOP_GRANNY,
        "nakaniwa" | "spot05" | "test01" => &CALM_WATER,
        "hakaana" | "hakasitarelay" => &GRAVE_EXIT_LIGHT_SHINING,
        "besitu" => &BESITU,
        "turibori" => &FISHING_POND,
        "ganon_sonogo" | "ganontikasonogo" => &COLLAPSE_INTERIOR,
        "alley_shop" | "ddan_boss" | "depth_test" | "drag" | "enrui" | "entra" | "entra_n" | "face_shop"
        | "ganon" | "ganon_boss" | "golon" | "hiral_demo" | "hut" | "impa" | "jyasinboss" | "kakariko"
        | "kakariko3" | "kinsuta" | "kokiri_home" | "kokiri_home3" | "kokiri_home4" | "kokiri_home5"
        | "kokiri_shop" | "labo" | "link_home" | "malon_stable" | "market_alley" | "market_alley_n"
        | "market_day" | "market_night" | "market_ruins" | "moribossroom" | "night_shop" | "sasatest"
        | "shop1" | "shrine" | "shrine_n" | "shrine_r" | "spot02" | "sutaru" | "syotes" | "syotes2"
        | "takaraya" | "tent" | "testroom" | "zoora" => &DEFAULT,
        _ => return None,
    })
}

/// The binding of segment `seg` as seen from `pass` (OPA = false, XLU = true):
/// the pass's own binding, else the other pass's (the RSP segment table is
/// shared and the XLU buffer runs after the OPA one, so a segment bound only
/// on one pass is what the other sees too).
pub fn lookup(scene: &str, seg: u8, xlu: bool) -> Option<Bind> {
    let cfg = for_scene(scene)?;
    let mine = |p: Pass| p == Pass::Both || (p == Pass::Xlu) == xlu;
    cfg.binds
        .iter()
        .find(|(s, p, _)| *s == seg && mine(*p))
        .or_else(|| cfg.binds.iter().find(|(s, _, _)| *s == seg))
        .map(|(_, _, b)| *b)
}

/// Env colour per pass `[opa, xlu]` when the rooms start drawing.
pub fn base_env(scene: &str) -> [u32; 2] {
    for_scene(scene).map(|c| c.env).unwrap_or([G, G])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kokiri_seg_b_is_the_fresh_save_alpha() {
        // spA0 = 500 -> env alpha 500 * 0.1 = 50.
        assert_eq!(lookup("spot04", 0x0B, false), Some(Bind::Dl(&[Op::Env(0x8080_8032), Op::Live])));
        assert_eq!(lookup("spot04", 0x0B, true), Some(Bind::Dl(&[Op::Env(0x8080_8032), Op::Live])));
    }

    #[test]
    fn water_axes_match_the_helper() {
        // 127 - f % 128 and (3 * f) % 128.
        let w = water(3, 128, 32, 32);
        let Op::Tile(0, t0) = w[0] else { panic!() };
        assert_eq!(t0.s.at(0), 127);
        assert_eq!(t0.s.at(130), 125);
        assert_eq!(t0.t.at(50), 150 % 128);
        // Lake Hylia's -gameplayFrames wraps at 512 << 2.
        assert_eq!(Axis::down(0, 1, 2048).at(5), 2043);
    }

    #[test]
    fn every_listed_scene_has_a_config() {
        for s in ["spot04", "ydan", "spot06", "HIDAN", "link_home", "MIZUsin", "ddan", "tokinoma"] {
            assert!(for_scene(s).is_some(), "{s}");
        }
        assert!(for_scene("nonexistent").is_none());
    }
}
