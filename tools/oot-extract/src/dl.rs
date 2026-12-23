//! F3DEX2 display-list walker + room/scene header parser.
//!
//! Walks the room's mesh display lists, maintaining the RDP/RSP state the
//! geometry depends on (current tile/texture, texture scale, render mode,
//! geometry mode, prim colour, combiner), and emits vertices + triangles into
//! chunks. Fixes carried over the Python's bugs: correct sync-opcode handling,
//! `G_RDPSETOTHERMODE` (0xEF) render-mode, and a full draw-state reset per DL
//! list.

use std::collections::{BTreeMap, HashMap};

use crate::model::Ps1Texture;
use crate::model::{
    Chunk, Rgba, Tri, Uv, Vtx, TRI_CUTOUT, TRI_DECAL_SUB, TRI_DOUBLE_SIDED, TRI_FLAT_COLOR, TRI_LIT, TRI_MODE_DECB, TRI_NO_SHADE,
    TRI_QUAD,
};
use crate::n64::{be_s16, be_u16, be_u32};
use crate::rom::Segments;
use crate::scenecfg::{self, Bind, Op, TileScroll};

/// One layer of an animated composite: which cooked texture it samples, how
/// its tile maps onto the composite grid (log2 tile texels per composite
/// texel, per axis; negative = magnified) and how its tile origin scrolls.
#[derive(Clone, Copy, Debug)]
pub struct AnimLayer {
    pub src: u8,
    pub sh_s: i8,
    pub sh_t: i8,
    pub scroll: TileScroll,
}

/// A two-tile material whose tile origins the scene config scrolls every frame
/// (the N64 water and lava: one or two textures at their own scales sliding in
/// their own directions, lerped by env alpha). The PRM carries a frame-0 bake
/// of the composite as texture `comp`; the runtime redraws that texture on the
/// GPU each frame from the layers' sources (`game/src/texanim.rs`).
#[derive(Clone, Copy, Debug)]
pub struct AnimTex {
    pub comp: u8,
    pub w: u16,
    pub h: u16,
    pub env_a: u8,
    pub seg: u8,
    /// The layers are added at full weight (Add blend) instead of lerped by `env_a`.
    pub sum: bool,
    pub layers: [AnimLayer; 2],
}

/// Original child-only two-cycle material; multiplication samples the raw I8
/// source, never the palette-quantized stand-in used for ordinary PS1 upload.
#[derive(Clone, Debug)]
pub struct TreasureMaterial {
    pub texture: u8,
    pub secondary: bool,
    pub material: crate::chest_light::material::Material,
}

/// A single-tile scroll (`Gfx_TexScroll`, or a two-tile scroll on a material
/// that only samples TEXEL0): the runtime slides texture `tex`'s UV origin, no
/// GPU or CPU texel work.
#[derive(Clone, Copy, Debug)]
pub struct UvScroll {
    pub tex: u8,
    pub scroll: TileScroll,
}

/// A segment texture flipbook: slot `base` shows texture `frames[(f & mask) >>
/// shift]` (Dodongo's Cavern lava).
#[derive(Clone, Debug)]
pub struct Flip {
    pub base: u8,
    pub frames: Vec<u8>,
    pub mask: u32,
    pub shift: u8,
}

/// A cullable room entry, for the env-colour draw-order leak (see
/// [`LeakAlias`]): its bounding sphere and, per pass, the index into the
/// pass's env value list it leaves set (`None` = it sets no env).
#[derive(Clone, Copy, Debug)]
pub struct LeakEntry {
    pub center: [i16; 3],
    pub radius: i16,
    pub end: [Option<u8>; 2],
}

/// A two-texture blend in entry `entry` that inherits the env colour from
/// whichever entries the N64 drew before it this frame (`Room_DrawCullable`
/// draws entries nearest-first, and an env colour a segment DL sets persists
/// in the buffer). Tris use texture `alias`; the runtime points it at
/// `variants[i]`, the blend baked at the pass's env value `i`.
#[derive(Clone, Debug)]
pub struct LeakAlias {
    pub alias: u8,
    pub entry: u8,
    pub xlu: bool,
    pub variants: Vec<u8>,
}

use crate::texture::{cook, decode_rgba, CookOpts, Rgba8, TexInfo, FMT_CI, FMT_I, FMT_IA};

mod uvfit;
pub use uvfit::{ShiftPreference, MAX_VALUE_8BIT};

// F3DEX2 geometry-mode bits (`include/ultra64/gbi.h`, `F3DEX_GBI_2`). The
// cull bits moved in F3DEX2: 0x1000/0x2000 are the F3DEX 1.x values, which no
// OoT display list sets or clears, so with them every room tri came out
// single-sided and the double-sided fence/foliage cards vanished from behind.
const G_CULL_FRONT: u32 = 0x0000_0200;
const G_CULL_BACK: u32 = 0x0000_0400;
const G_LIGHTING: u32 = 0x0002_0000;

/// Geometry mode OoT loads before drawing a room (`z_rcp.c` setup DLs 25/26,
/// issued by `z_room.c`: `gsSPLoadGeometryMode(G_ZBUFFER | G_SHADE |
/// G_CULL_BACK | G_LIGHTING | G_SHADING_SMOOTH)`). Room DLs assume this is
/// already set -- they only toggle it -- so the walker must seed it. `G_LIGHTING`
/// matters for shading: without it the field's lit terrain falls through to the
/// RGBA path and reads its per-vertex normals as wild rainbow colours.
/// `G_CULL_BACK` matters for the tri flags: the N64 culls room back faces, so a
/// room tri is single-sided unless its DL clears the bit (which the walker
/// tracks); the runtime then culls the same faces the N64 does instead of
/// projecting and filling every hillside's far side.
const ROOM_GEOM_SEED: u32 = G_LIGHTING | G_CULL_BACK;

const NO_TEX: u8 = 0xFF;

/// `G_SETENVCOLOR` the scene draw configs issue before the room DLs run
/// (`Scene_DrawConfigKokiriForest` / `HyruleField` / `DekuTree` in
/// `z_scene_table.c`: `gDPSetEnvColor(128, 128, 128, 128)`). The room's
/// two-texture terrain lerps by ENV_ALPHA, so this is what makes the blend a
/// 50/50 mix rather than pure TEXEL1.
const SCENE_ENV_SEED: u32 = 0x8080_8080;
/// The backdrop a flame's half blend is balanced against: see the fire bake. Between the vision's `vr_cloud1` sky (grey near
/// 128) and the dark horse and rider the flames cross: balanced on the sky alone, a faint texel drew a grey veil over them (up to
/// 30 levels lighter than the original's blend, more where flames stack); at 64 the error is within about 6 either way.
const FLAME_BACKDROP: i32 = 64;
/// The flame's baked scroll phases (its tile 1 at `k * 512 / FIRE_PHASES` quarter texels): texture k of the cooked model.
pub const FIRE_PHASES: usize = 8;
/// A flame's texel at or over this alpha is drawn solid (STP clear) in the original's own colour over the backdrop: from the
/// blend model, above it solid is nearer the original's `C * A + B * (1 - A)` than the half blend over both the sky and the riders.
const FLAME_SOLID: i32 = 184;
/// Demo_Effect's flash (gEffFlash1DL): a texel under this intensity (its alpha in the original) is cut from the added light.
const FLASH_CUT: i32 = 48;
/// A flame's texel whose alpha is under this is cut (the faintest drew the half blend's veil and are near invisible in the original).
const FLAME_CUT: i32 = 80;

/// Runtime 8-bit texel budget per room PRM: the 8-bit texture band is two
/// 256x256-texel pages (vram.rs `NUM_PAGES_8`). Kept a little under so the
/// power-of-two atlas packing has slack.
const CACHE: usize = 32;

/// Effective inputs to the established opaque terrain bake. Raw sampler words
/// retain masks, origins and load layout; decoded texels also bind the palette.
#[derive(Clone, PartialEq, Eq, Hash)]
struct BlendKey {
    source0: [u32; 6],
    source1: [u32; 6],
    tiles: [[u32; 2]; 2],
    rects: [[u32; 2]; 2],
    scale: [u16; 2],
    shifts: [u8; 4],
    upscale: [i32; 2],
    alpha: u8,
    pixels0: Vec<[u8; 4]>,
    pixels1: Vec<[u8; 4]>,
}

fn blend_source(t: &TexInfo) -> [u32; 6] {
    [t.timg_addr,t.tlut_addr,t.width as u32 | ((t.height as u32)<<16),
     t.fmt as u32 | ((t.siz as u32)<<8),t.wrap_s as u32 | ((t.wrap_t as u32)<<8),
     t.needs_alpha as u32 | ((t.no_prefilter as u32)<<1)]
}

#[derive(Clone, Copy)]
struct RawTri {
    v: [u32; 3],
    tex_id: u8,
    flags: u8,
    prim: [u8; 3],
    /// Set by [`uvfit::audit`]: the stored texture coordinates differ from the ROM's.
    bad: bool,
}

#[derive(Default)]
struct RawChunk {
    verts: Vec<Vtx>,
    colors: Vec<Rgba>,
    uvs: Vec<Uv>,
    /// Unbiased texel-space (s, t) per vertex, for the texture usage stats.
    uv_tex: Vec<(i32, i32)>,
    /// The same coordinates in 1/32 texel (S10.5 after the tile shift), for cutting triangles.
    uv_fine: Vec<(i32, i32)>,
    /// Per vertex, the coordinate bits above the stored 8 (see `Chunk::uv_hi`); set by
    /// `uvfit::normalize`.
    uv_hi: Vec<u8>,
    tris: Vec<RawTri>,
}

/// How a texture is used by the geometry that samples it: the RDP state active
/// on its triangles (combiner, othermode_L, prim/env colours) plus surface
/// statistics (orientation, texel density). Drives the cook policy and the
/// `--dump-textures` survey.
#[derive(Clone, Debug, Default)]
pub struct TexUsage {
    pub tris: u32,
    /// Distinct (w0, w1) G_SETCOMBINE words seen on this texture's tris.
    pub combines: Vec<(u32, u32)>,
    /// Distinct othermode_L words (render mode) seen on this texture's tris.
    pub othermodes: Vec<u32>,
    /// Distinct G_SETPRIMCOLOR RGBA words seen.
    pub prims: Vec<u32>,
    /// Distinct G_SETENVCOLOR RGBA words seen.
    pub envs: Vec<u32>,
    /// Sum over tris of world area * |unit normal . Y| (area-weighted "floorness").
    pub area_floor: f64,
    /// Sum of world area (N64 units^2) over tris.
    pub area_world: f64,
    /// Sum of texel-space area over tris.
    pub area_texel: f64,
}

impl TexUsage {
    /// Area-weighted |normal.y| in 0..1 (1 = a flat floor/ceiling, 0 = walls).
    pub fn floorness(&self) -> f64 {
        if self.area_world > 0.0 {
            self.area_floor / self.area_world
        } else {
            0.0
        }
    }
    /// Texels per N64 world unit (sqrt of the texel/world area ratio).
    pub fn texel_density(&self) -> f64 {
        if self.area_world > 0.0 {
            (self.area_texel / self.area_world).sqrt()
        } else {
            0.0
        }
    }
}

fn push_unique<T: PartialEq + Copy>(v: &mut Vec<T>, x: T) {
    if !v.contains(&x) {
        v.push(x);
    }
}

pub struct Extractor<'a> {
    /// Native Demo_Tre_Lgt binds segment8 to its own two-tile scroll, rather
    /// than a scene header. Used only by the original OBJECT_BOX child cook.
    treasure_light: bool,
    treasure_secondary: bool,
    primitive_lod: u8,
    pub treasure_materials: Vec<TreasureMaterial>,
    /// PRM5 opt-in for the bounded native Deku Shield generated-coordinate recipe.
    pub shield_linear_uv: bool,
    /// The sword item's generated coordinates (see `--sword-linear-uv`): tagged like the Shield's, without its material bake.
    pub sword_linear_uv: bool,
    /// Demo_Effect's goddess of light (object_god_lgt, `DemoEffect_DrawGodLgt`) and its light shower (object_efc_lgt_shower,
    /// `DemoEffect_DrawLgtShower`): the aura's and the shower's two-cycle light baked for an additive draw, the body's gold baked as the Emerald's setting is (on its stored coordinates: its generated ones are not modelled).
    /// Also its light (gEffFlash1DL of gameplay_keep, `DemoEffect_DrawLightEffect`), baked as the aura.
    pub goddess: bool,
    /// The Gold Skulltula's token (gSkulltulaTokenDL, gSkulltulaTokenFlameDL of object_st): its blue flame and its red eyes.
    pub token: bool,
    /// The flame's two tiles as the walk bound them: the scrolling noise and the flame's shape (`main.rs` cooks both).
    pub token_flame: Option<[TexInfo; 2]>,
    /// The vision's flames (gEffFire1DL in the aura's bake): the colour kept whole and the texel's alpha cut at half, drawn
    /// translucent over what is behind (the original blends each flame by its alpha) instead of added as light.
    pub fire: bool,
    pub torch: bool,
    /// Din's creation fireball (gCreationFireBallDL in the aura's bake): its vertices map tile 0 (gCreationFireBallMaskTex, the
    /// round 32x32 mask) and tile 1 (the 32x64 flame) is that space scaled by its own shifts. Baked in tile 0's space, tile 1
    /// sampled where its shifts put it, so the quad shows the whole round mask instead of a 32x32 corner of the flame.
    pub mask_space: bool,
    /// The blue warp's cone (gWarpPortalDL): its first ring of vertices is loaded under the matrix of segment 0x0A (the warp's floor), the
    /// second under segment 0x09 (lifted by `unk_194 * 230` and scaled on XZ, `DoorWarp1_DrawWarp`). Both rings are flat (y 0) in the
    /// ROM, so the cook marks the second ring y = 1 and the runtime places it (`room::render_warp_cone`).
    pub two_ring: bool,
    /// Segment of the last G_MTX (0xDA) the walk read.
    mtx_seg: u8,
    /// The colours an actor sets before each of its object display lists (prim RGBA, prim LOD fraction, env RGBA), in the order
    /// `extract_object_dls` walks them: Demo_Effect's jewels set them in `DemoEffect_DrawJewel`, not in the lists.
    pub dl_colors: Vec<([u8; 4], u8, u32)>,
    shield_materials: HashMap<(u8, u32, u32), u8>,
    /// An env-lerp material was baked (its texture copies leave the originals unused).
    env_lerps: bool,
    /// Shade-lerp materials ([`Self::shade_lerp`]): (texture, cycle-2 constant) to the recoloured texture and, per channel, the
    /// vertex colour as `a + b * shade`.
    shade_lerps: HashMap<(u8, [u8; 3]), (u8, [[f64; 2]; 3])>,
    /// Vertices of `cur` whose colour [`Self::shade_lerp`] has replaced (with the recoloured texture they were mapped for).
    shade_lerp_verts: HashMap<u32, u8>,
    segs: &'a Segments,
    pub chunks: Vec<Chunk>,
    /// Spatial chunking cell size (model units) for room meshes, 0 = off. A
    /// room mesh entry can span the whole map (Hyrule Field's do: bounding
    /// radii of 5000-7000 units), so its chunk never frustum-culls and every
    /// vertex is projected each frame. Bucketing its triangles by the XZ cell
    /// of their centroid first gives the runtime tight spheres to cull with.
    pub spatial_cell: i32,
    /// How a triangle picks among shifts of its texture coordinates (see `uvfit::ShiftPreference`).
    pub uv_shift: uvfit::ShiftPreference,
    /// The largest texel coordinate a vertex may store (see `uvfit`): the 10 bits the room renderer resolves by cutting, or 8 for
    /// a model drawn on the actor path, which does not cut (`room::render_actor_rotated` draws with no subdivision).
    pub uv_max: i32,
    pub textures: Vec<TexInfo>,
    /// Per-texture usage stats (parallel to `textures`).
    pub usage: Vec<TexUsage>,
    tex_dedup: HashMap<(u32, u16, u16), u8>,
    blend_dedup: HashMap<BlendKey, u8>,
    blend_tiles: [[u32;2];2],
    blend_rects: [[u32;2];2],

    cur: RawChunk,
    /// Chunks walked so far, not yet fitted and split into output chunks ([`Self::finish_chunks`]).
    raws: Vec<RawChunk>,
    cache: [Option<u32>; CACHE],

    // RDP/RSP draw state.
    timg_addr: u32,
    tlut_addr: u32,
    t0_fmt: u8,
    t0_siz: u8,
    t0_cms: u8,
    t0_cmt: u8,
    t0_shifts: u8,
    t0_shiftt: u8,
    /// Tile 1 state (fmt, siz, cmt, cms, shiftt, shifts, timg) for the blend bake.
    t1: (u8, u8, u8, u8, u8, u8, u32),
    t1_size: (u32, u32),
    cur_tex: u8,
    scale_s: u16,
    scale_t: u16,
    render_mode: u8,
    /// Full othermode_L word (render mode + alpha compare), for the usage stats.
    othermode_l: u32,
    geom_mode: u32,
    prim: [u8; 4],
    /// Raw G_SETCOMBINE words, for the usage stats.
    combine: (u32, u32),
    combine_class: u8,
    /// Whether the active combiner uses SHADE (vertex colour / lighting).
    combine_uses_shade: bool,
    /// How the active combiner's colour cycles use PRIMITIVE: 0 not at all (a prim
    /// colour left over from earlier in the list means nothing), 1 its colour, 2 only
    /// its alpha (`TEXEL0 * PRIM_ALPHA`).
    combine_prim: u8,
    /// Last G_SETENVCOLOR (RGBA); for the two-texture blend's ENV_ALPHA. Room
    /// DLs never set it themselves: the scene draw config does, from the game
    /// code (`z_scene_table.c`), and every scene we extract (Kokiri Forest,
    /// Hyrule Field, Deku Tree) sets `gDPSetEnvColor(128, 128, 128, 128)` on
    /// both passes, so that is the seed (see [`SCENE_ENV_SEED`]).
    env: u32,
    /// The XLU pass's env colour while the OPA pass is being walked (and the
    /// reverse): the N64 builds the two passes in separate display-list
    /// buffers, so an env colour a segment DL sets in one never reaches the
    /// other, but it does persist across the room's mesh entries.
    env_other: u32,
    /// Scene draw config (`scenecfg`) the segment 0x08..0x0D calls resolve
    /// through: the decomp scene name without `_scene`, empty for none.
    pub scene: String,
    /// Tile 0/1 origins a scene-config scroll DL last set; a later static
    /// `G_SETTILESIZE` on that tile replaces it, as on the RDP.
    tile_scroll: [Option<TileScroll>; 2],
    /// Segment of the scroll that set `tile_scroll` (for the records).
    scroll_seg: u8,
    /// The material's env alpha segment is set at run time (`scenecfg::Op::Live`): it is kept as a composite tagged with it. A texture
    /// load (the next material) clears it.
    live_seg: Option<u8>,
    /// Walking the XLU list of the current entry.
    pass_xlu: bool,
    /// Index of the cullable entry being walked (None for other room shapes).
    entry: Option<u8>,
    /// The current entry has set an env colour on the current pass.
    env_set: bool,
    /// Env values the passes can leave set, `[opa, xlu]`, index 0 = the scene
    /// config's base env (from a first walk of the room; see `room_leak_values`).
    pub leak_values: [Vec<u32>; 2],
    /// Survey of the translucent tris: constant combiner alpha (percent) -> tris.
    pub xlu_stats: BTreeMap<u32, u32>,
    /// Translucent textures whose blend alpha is the texel's own (the combiner reads TEXEL0 alpha) times a
    /// constant of at least 0.85: texture id -> that constant. Their tris are pushed opaque and
    /// [`Self::bake_soft_alpha`] turns the texel alpha into holes and Average-blend texels.
    pub texel_alpha_xlu: BTreeMap<usize, f64>,
    /// Layer textures of a translucent two-texture composite whose blend alpha is the layers' own I/IA alpha, already
    /// baked by [`Self::bake_xlu_layers`] to the colour the Average blend must draw (see there).
    xlu_layers: std::collections::BTreeSet<u8>,
    /// The colour a soft-alpha texel is blended toward (the back pixel the bake assumes): the scene's own
    /// default fog colour (`env::default_fog_color`), Kokiri's cream when the scene has none.
    pub soft_alpha_reference: [f64; 3],
    /// An object model (no scene) that takes the rooms' texel-alpha rule: its translucent tris whose blend alpha is the
    /// texel's own go to [`Self::bake_soft_alpha`] instead of being drawn opaque with every texel solid (`--texel-alpha`).
    pub texel_alpha_object: bool,
    pub anims: Vec<AnimTex>,
    /// Two-tile scrolls an actor's draw binds to a segment before its object display list (`Gfx_TwoTexScroll` in
    /// `GetItem_DrawRecoveryHeart`, `DemoEffect_DrawJewel`): a call into that segment sets them, as a scene config's does.
    pub object_scrolls: Vec<(u8, [TileScroll; 2])>,
    pub uv_scrolls: Vec<UvScroll>,
    pub flips: Vec<Flip>,
    pub leak_entries: Vec<LeakEntry>,
    pub leak_aliases: Vec<LeakAlias>,
    anim_dedup: HashMap<(u32, u32, u32, u8), u8>,
    scroll_dedup: HashMap<(u8, u8), u8>,
    alias_dedup: HashMap<(u8, bool, u8), u8>,
    /// For a Type-1 (pre-rendered image) room: (width, height, raw JFIF bytes).
    pub bg: Option<(u16, u16, Vec<u8>)>,
    /// Colour multiplied into the intensity textures when they are cooked (`--obj-model --tint`).
    pub texture_tint: Option<(u8, u8, u8)>,
    /// The env colour the actor's own draw sets before its display lists (`EnWood02_Draw`: `gDPSetEnvColor` of the oval
    /// trees' green or yellow). A textured tri whose combiner reads ENVIRONMENT as a colour takes it like a prim colour.
    pub object_env: Option<[u8; 3]>,
}

impl<'a> Extractor<'a> {
    pub fn new(segs: &'a Segments) -> Self {
        Self {
            treasure_light: false,
            treasure_secondary: false,
            primitive_lod: 0,
            treasure_materials: Vec::new(),
            shield_linear_uv: false,
            sword_linear_uv: false,
            goddess: false,
            token: false,
            token_flame: None,
            fire: false,
            torch: false,
            mask_space: false,
            two_ring: false,
            mtx_seg: 0,
            dl_colors: Vec::new(),
            shield_materials: HashMap::new(),
            env_lerps: false,
            shade_lerps: HashMap::new(),
            shade_lerp_verts: HashMap::new(),
            segs,
            chunks: Vec::new(),
            spatial_cell: 0,
            uv_shift: uvfit::ShiftPreference::ReuseFirst,
            uv_max: uvfit::MAX_VALUE,
            textures: Vec::new(),
            usage: Vec::new(),
            tex_dedup: HashMap::new(),
            blend_dedup: HashMap::new(),
            blend_tiles: [[0;2];2],
            blend_rects: [[0;2];2],
            cur: RawChunk::default(),
            raws: Vec::new(),
            cache: [None; CACHE],
            timg_addr: 0,
            tlut_addr: 0,
            t0_fmt: 0,
            t0_siz: 0,
            t0_cms: 0,
            t0_cmt: 0,
            t0_shifts: 0,
            t0_shiftt: 0,
            t1: (0, 0, 0, 0, 0, 0, 0),
            t1_size: (0, 0),
            cur_tex: NO_TEX,
            scale_s: 0xFFFF,
            scale_t: 0xFFFF,
            render_mode: 0,
            othermode_l: 0,
            geom_mode: ROOM_GEOM_SEED,
            prim: [255; 4],
            combine: (0, 0),
            combine_class: 0,
            combine_uses_shade: true,
            combine_prim: 0,
            env: SCENE_ENV_SEED,
            env_other: SCENE_ENV_SEED,
            scene: String::new(),
            tile_scroll: [None; 2],
            scroll_seg: 0,
            live_seg: None,
            pass_xlu: false,
            entry: None,
            env_set: false,
            leak_values: [Vec::new(), Vec::new()],
            xlu_stats: BTreeMap::new(),
            texel_alpha_xlu: BTreeMap::new(),
            xlu_layers: std::collections::BTreeSet::new(),
            soft_alpha_reference: [200.0, 200.0, 150.0],
            texel_alpha_object: false,
            anims: Vec::new(),
            object_scrolls: Vec::new(),
            uv_scrolls: Vec::new(),
            flips: Vec::new(),
            leak_entries: Vec::new(),
            leak_aliases: Vec::new(),
            anim_dedup: HashMap::new(),
            scroll_dedup: HashMap::new(),
            alias_dedup: HashMap::new(),
            bg: None,
            texture_tint: None,
            object_env: None,
        }
    }

    pub fn configure_treasure_light(&mut self,setup:crate::material::DrawSetup){
        assert_eq!((setup.high>>12)&3,2,"original SetupDL25 bilerp required");
        self.treasure_light=true;
        self.othermode_l=setup.low;
        self.set_render_mode(setup.low);
        self.combine=(setup.combine[0],setup.combine[1]);
        self.combine_class=classify_combine(setup.combine[0],setup.combine[1]);
        self.combine_uses_shade=combine_uses_shade(setup.combine[0],setup.combine[1]);
        self.combine_prim=combine_prim_use(setup.combine[0],setup.combine[1]);
        self.prim=[255,255,180,255];
        self.primitive_lod=0x80;
        self.env=0xc8ff0000; // DemoTreLgt_Draw's original200/255/0/0.
        self.env_other=self.env;
        self.env_set=true;
    }

    /// Native override emits a primitive color only on these limbs. Preserve
    /// every other chronological material command from the original lists.
    pub fn treasure_light_limb(&mut self,limb:usize){
        if matches!(limb,1|4|7|10|13){self.prim=[255,255,180,255];self.primitive_lod=0x80;
            self.treasure_secondary=limb!=1;}
    }

    // ── Room / scene header ────────────────────────────────────────────────

    /// Walk the room header commands (seg 3, offset 0) and extract every mesh.
    pub fn extract_room(&mut self) {
        let segs = self.segs;
        let (room, _) = match segs.resolve(0x0300_0000) {
            Some(x) => x,
            None => return,
        };
        let mut off = 0usize;
        while off + 8 <= room.len() {
            match room[off] {
                0x14 => break,                                        // END
                0x0A => self.parse_room_shape(be_u32(room, off + 4)), // ROOM_SHAPE
                _ => {}
            }
            off += 8;
        }
        self.finish_chunks();
    }

    /// Walk a sequence of object display lists (e.g. an actor's material DL then
    /// its geometry DL) into ONE chunk, at segment addresses (typically
    /// `0x06000000 + offset`, the object bound to segment 6). Walking them in
    /// order without a state reset means a leading material/texture-setup DL
    /// configures the texture the following geometry DL uses -- exactly how the
    /// actor's draw issues them. Used by the `--obj-model` extractor.
    pub fn extract_object_dls(&mut self, addrs: &[u32]) {
        self.begin_chunk();
        for (i, &a) in addrs.iter().enumerate() {
            if let Some(&(prim, lod, env)) = self.dl_colors.get(i) {
                self.prim = prim;
                self.primitive_lod = lod;
                self.env = env;
                self.env_set = true;
            }
            if a != 0 {
                self.walk(a, 0);
            }
        }
        self.end_chunk();
        self.finish_chunks();
    }

    fn parse_room_shape(&mut self, shape_ptr: u32) {
        let segs = self.segs;
        let (data, off) = match segs.resolve(shape_ptr) {
            Some(x) => x,
            None => return,
        };
        let shape_type = data[off];
        let num = data[off + 1] as usize;
        let (edata, eoff) = match segs.resolve(be_u32(data, off + 4)) {
            Some(x) => x,
            None => return,
        };
        match shape_type {
            0 => {
                // NORMAL: 8-byte entries { Gfx* opa, Gfx* xlu }.
                for i in 0..num {
                    let e = eoff + i * 8;
                    if e + 8 > edata.len() {
                        break;
                    }
                    let opa = be_u32(edata, e);
                    let xlu = be_u32(edata, e + 4);
                    self.mesh_entry(opa, xlu);
                }
            }
            2 => {
                // CULLABLE: 16-byte entries { Vec3s center, s16 radius, opa, xlu }.
                for i in 0..num {
                    let e = eoff + i * 16;
                    if e + 16 > edata.len() {
                        break;
                    }
                    let opa = be_u32(edata, e + 8);
                    let xlu = be_u32(edata, e + 12);
                    self.entry = Some(i as u8);
                    self.leak_entries.push(LeakEntry {
                        center: [be_s16(edata, e), be_s16(edata, e + 2), be_s16(edata, e + 4)],
                        radius: be_s16(edata, e + 6),
                        end: [None; 2],
                    });
                    self.mesh_entry(opa, xlu);
                    self.entry = None;
                }
            }
            1 => {
                // IMAGE (pre-rendered background): a single {opa, xlu} DL entry
                // drawn OVER a background image. `off+4` is the entry pointer
                // (already resolved into edata/eoff above). The background image
                // fields follow (single-image layout).
                let opa = be_u32(edata, eoff);
                let xlu = be_u32(edata, eoff + 4);
                self.mesh_entry(opa, xlu);
                // Log the background descriptor (extract_room_bg decodes it).
                let amount = num; // 1 = single, 2 = multi
                if amount == 1 {
                    let source = be_u32(data, off + 8);
                    let width = be_u16(data, off + 0x14);
                    let height = be_u16(data, off + 0x16);
                    // The source is a JFIF (JPEG) the N64 RSP decodes at runtime.
                    // Capture from the SOI (already FFD8) to the EOI (FFD9).
                    if let Some((sd, so)) = segs.resolve(source) {
                        if sd[so] == 0xFF && sd[so + 1] == 0xD8 {
                            let mut end = so + 2;
                            while end + 1 < sd.len() {
                                if sd[end] == 0xFF && sd[end + 1] == 0xD9 {
                                    end += 2;
                                    break;
                                }
                                end += 1;
                            }
                            self.bg = Some((width, height, sd[so..end].to_vec()));
                            eprintln!(
                                "ROOM_SHAPE image(single): {width}x{height} JFIF {} bytes",
                                end - so
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn mesh_entry(&mut self, opa: u32, xlu: u32) {
        self.begin_chunk();
        self.pass_xlu = false;
        self.env_set = false;
        if opa != 0 {
            self.walk(opa, 0);
        }
        self.end_pass();
        // Reset per-pass state between the opaque and translucent passes.
        self.render_mode = 0;
        self.prim = [255; 4];
        std::mem::swap(&mut self.env, &mut self.env_other);
        self.pass_xlu = true;
        self.env_set = false;
        if xlu != 0 {
            self.walk(xlu, 0);
        }
        self.end_pass();
        std::mem::swap(&mut self.env, &mut self.env_other);
        self.pass_xlu = false;
        self.end_chunk();
    }

    /// Record the env value a cullable entry's pass leaves set.
    fn end_pass(&mut self) {
        let (Some(e), true) = (self.entry, self.env_set) else { return };
        let p = self.pass_xlu as usize;
        let idx = match self.leak_values[p].iter().position(|&v| v == self.env) {
            Some(i) => i,
            None => {
                self.leak_values[p].push(self.env);
                self.leak_values[p].len() - 1
            }
        };
        if let Some(le) = self.leak_entries.get_mut(e as usize) {
            le.end[p] = Some(idx as u8);
        }
    }

    /// Seed both passes' env with the scene config's and the leak value lists
    /// with it at index 0. Call before [`Self::extract_room`].
    pub fn seed_scene_env(&mut self) {
        let [o, x] = scenecfg::base_env(&self.scene);
        self.env = o;
        self.env_other = x;
        for (p, v) in [o, x].into_iter().enumerate() {
            if self.leak_values[p].first() != Some(&v) {
                self.leak_values[p].retain(|&e| e != v);
                self.leak_values[p].insert(0, v);
            }
        }
    }

    fn begin_chunk(&mut self) {
        self.cur = RawChunk::default();
        self.cache = [None; CACHE];
        // Original SkelCurve issues its lists in one chronological draw.
        // Preserve the preceding OverrideLimbDraw primitive/LOD state.
        if self.treasure_light { return; }
        // Full draw-state reset at each chunk boundary.
        self.timg_addr = 0;
        self.tlut_addr = 0;
        self.t0_fmt = 0;
        self.t0_siz = 0;
        self.t0_cms = 0;
        self.t0_cmt = 0;
        self.t0_shifts = 0;
        self.t0_shiftt = 0;
        self.blend_tiles = [[0;2];2];
        self.blend_rects = [[0;2];2];
        self.cur_tex = NO_TEX;
        self.scale_s = 0xFFFF;
        self.scale_t = 0xFFFF;
        self.render_mode = 0;
        self.othermode_l = 0;
        self.geom_mode = ROOM_GEOM_SEED;
        self.prim = [255; 4];
        self.combine = (0, 0);
        self.combine_class = 0;
        self.combine_uses_shade = true;
        self.combine_prim = 0;
    }

    fn end_chunk(&mut self) {
        let raw = std::mem::take(&mut self.cur);
        self.shade_lerp_verts.clear();
        if raw.tris.is_empty() {
            return;
        }
        self.raws.push(raw);
    }

    /// Fit every walked chunk's texture coordinates into the GPU's 8-bit range (see [`uvfit`]) and
    /// split them into output chunks. Runs once per extraction, after the last chunk, because the
    /// triangles that need cutting must be cut along the same edges in all chunks.
    fn finish_chunks(&mut self) {
        let mut raws = std::mem::take(&mut self.raws);
        let (cut, added, left) = uvfit::refine(&mut raws, &self.textures, self.uv_max);
        if cut > 0 {
            eprintln!(
                "uvfit: cut {cut} triangle(s) wider than the stored coordinate range, \
                 +{added} triangles, {left} left unfitted"
            );
        }
        for raw in &mut raws {
            uvfit::normalize(raw, &self.textures, self.uv_shift, self.uv_max);
        }
        let (mut bad, mut total, mut wide) = (0, 0, 0);
        for raw in &mut raws {
            bad += uvfit::audit(raw, &self.textures);
            total += raw.tris.len();
            wide += uvfit::wide_count(raw);
        }
        if bad > 0 || wide > 0 {
            eprintln!(
                "uvaudit: {bad} of {total} triangles store texture coordinates that differ from \
                 the ROM's; {wide} use the extra bits"
            );
        }
        for raw in raws {
            split_into_chunks(raw, self.spatial_cell, &mut self.chunks);
        }
    }

    // ── F3DEX2 walker ──────────────────────────────────────────────────────

    fn walk(&mut self, start: u32, depth: u32) {
        if depth > 16 {
            return;
        }
        let segs = self.segs;
        let mut a = start;
        loop {
            let (w0, w1) = match segs.read_cmd(a) {
                Some(c) => c,
                None => return,
            };
            a = a.wrapping_add(8);
            match (w0 >> 24) as u8 {
                0x01 => self.op_vtx(w0, w1),
                0xDA => self.mtx_seg = (w1 >> 24) as u8,
                0x05 => {
                    self.op_tri(w0);
                }
                0x06 => {
                    // G_TRI2: tri0 indices in w0, tri1 indices in w1 (same byte
                    // positions), each vertex index encoded as cache_slot * 2.
                    self.op_tri(w0);
                    self.op_tri(w1);
                }
                0xFD => { self.timg_addr = w1; self.live_seg = None; } // G_SETTIMG (a new material: its live segment is bound after)
                0xFB => {
                    // G_SETENVCOLOR (RGBA)
                    self.env = w1;
                    self.env_set = true;
                }
                0xF0 => self.op_loadtlut(),
                0xF5 => self.op_settile(w0, w1),
                0xF2 => self.op_settilesize(w0, w1),
                0xD7 => {
                    // G_TEXTURE: w1 = (scaleS << 16) | scaleT.
                    self.scale_s = (w1 >> 16) as u16;
                    self.scale_t = w1 as u16;
                }
                0xE2 => {
                    // G_SETOTHERMODE_L: w0 packs (len-1) and the shift; only the
                    // addressed bit field of othermode_L changes.
                    let len = (w0 & 0xFF) + 1;
                    let shift = 32 - len - ((w0 >> 8) & 0xFF);
                    let mask: u32 = if len >= 32 { u32::MAX } else { ((1u32 << len) - 1) << shift };
                    self.othermode_l = (self.othermode_l & !mask) | (w1 & mask);
                    self.set_render_mode(w1);
                }
                0xEF => {
                    // G_RDPSETOTHERMODE: w1 is the whole othermode_L word.
                    self.othermode_l = w1;
                    self.set_render_mode(w1);
                }
                0xD9 => {
                    // G_GEOMETRYMODE (F3DEX2). `gsSPGeometryMode(clear, set)` packs
                    // the *inverted* clear mask into w0, so `w0 & 0xFFFFFF` is the
                    // KEEP mask (bits to retain) and w1 is the set mask:
                    //   geom = (geom & keep) | set
                    // The old `geom & !(w0 & 0xFFFFFF)` read w0 as a direct clear
                    // mask, so it never kept G_LIGHTING -- the field's lit terrain
                    // fell through to the RGBA path and read its normals as wild
                    // rainbow vertex colours (same bug skm.rs already fixed).
                    let keep = w0 & 0x00FF_FFFF;
                    let set = w1 & 0x00FF_FFFF;
                    self.geom_mode = (self.geom_mode & keep) | set;
                }
                0xFA => {
                    // G_SETPRIMCOLOR
                    self.primitive_lod = w0 as u8;
                    self.prim = [
                        (w1 >> 24) as u8,
                        (w1 >> 16) as u8,
                        (w1 >> 8) as u8,
                        w1 as u8,
                    ];
                }
                0xFC => {
                    // G_SETCOMBINE
                    self.combine = (w0, w1);
                    self.combine_class = classify_combine(w0, w1);
                    self.combine_uses_shade = combine_uses_shade(w0, w1);
                    self.combine_prim = combine_prim_use(w0, w1);
                }
                0xDE => {
                    // Segments 0x08..0x0D are bound per frame by the scene draw
                    // config (z_scene_table.c); resolve what it binds instead of
                    // walking (or skipping) bytes the ROM doesn't have there.
                    let seg = (w1 >> 24) as u8 & 0x0F;
                    if self.treasure_light && seg==8 {
                        use crate::scenecfg::Axis;
                        self.tile_scroll=[
                            Some(TileScroll{s:Axis::up(2,256),t:Axis::fixed(0),w:64,h:32}),
                            Some(TileScroll{s:Axis::down(0,2,256),t:Axis::fixed(0),w:64,h:32}),
                        ];
                        self.scroll_seg=8;
                        if (w0>>16)&0xff!=0{return;}
                        continue;
                    }
                    if let Some(&(_, sc)) = self.object_scrolls.iter().find(|(s, _)| *s == seg) {
                        self.tile_scroll = [Some(sc[0]), Some(sc[1])];
                        self.scroll_seg = seg;
                        if (w0 >> 16) & 0xFF != 0 {
                            return;
                        }
                        continue;
                    }
                    if (0x08..=0x0D).contains(&seg) && !self.scene.is_empty() {
                        if let Some(Bind::Dl(ops)) = scenecfg::lookup(&self.scene, seg, self.pass_xlu) {
                            for op in ops {
                                match *op {
                                    Op::Env(rgba) => {
                                        self.env = rgba;
                                        self.env_set = true;
                                    }
                                    Op::Prim(rgba) => {
                                        self.prim = [(rgba >> 24) as u8, (rgba >> 16) as u8, (rgba >> 8) as u8, rgba as u8];
                                    }
                                    Op::Tile(t, sc) => {
                                        self.tile_scroll[(t & 1) as usize] = Some(sc);
                                        self.scroll_seg = seg;
                                    }
                                    Op::Live => self.live_seg = Some(seg),
                                }
                            }
                        }
                        // A branch (nopush) into the segment never returns here.
                        if (w0 >> 16) & 0xFF != 0 {
                            return;
                        }
                        continue;
                    }
                    // G_DL: push(0) = call, nopush(1) = branch.
                    if (w0 >> 16) & 0xFF == 0 {
                        self.walk(w1, depth + 1);
                    } else {
                        a = w1;
                    }
                }
                0xDF => return, // G_ENDDL
                _ => {}         // sync / unhandled: ignore
            }
        }
    }

    fn op_tri(&mut self, w0: u32) {
        let a = (((w0 >> 16) & 0xFF) / 2) as usize;
        let b = (((w0 >> 8) & 0xFF) / 2) as usize;
        let c = ((w0 & 0xFF) / 2) as usize;
        self.emit_tri(a, b, c);
    }

    fn op_vtx(&mut self, w0: u32, w1: u32) {
        let n = ((w0 >> 12) & 0xFF) as usize;
        let end = ((w0 >> 1) & 0x7F) as usize;
        let v0 = end.saturating_sub(n);
        for i in 0..n {
            let slot = v0 + i;
            if slot >= CACHE {
                break;
            }
            let (mut vtx, color, uv, uv_tex, uv_fine) = self.read_vertex(w1 + (i * 16) as u32);
            if self.two_ring && self.mtx_seg == 9 { vtx.y = 1; }
            let local = self.cur.verts.len() as u32;
            self.cur.verts.push(vtx);
            self.cur.colors.push(color);
            self.cur.uvs.push(uv);
            self.cur.uv_tex.push(uv_tex);
            self.cur.uv_fine.push(uv_fine);
            self.cur.uv_hi.push(0);
            self.cache[slot] = Some(local);
        }
    }

    fn read_vertex(&self, addr: u32) -> (Vtx, Rgba, Uv, (i32, i32), (i32, i32)) {
        let src = match self.segs.slice(addr, 16) {
            Some(s) => s,
            None => {
                return (
                    Vtx::default(),
                    Rgba {
                        r: 255,
                        g: 255,
                        b: 255,
                        a: 255,
                    },
                    Uv::default(),
                    (0, 0),
                    (0, 0),
                )
            }
        };
        let x = be_s16(src, 0);
        let y = be_s16(src, 2);
        let z = be_s16(src, 4);

        // UV: S10.5 -> scale -> tile shift -> /32 -> +128 bias.
        let mut s = be_s16(src, 8) as i32;
        let mut t = be_s16(src, 10) as i32;
        if self.scale_s != 0xFFFF {
            s = (s * self.scale_s as i32) >> 16;
        }
        if self.scale_t != 0xFFFF {
            t = (t * self.scale_t as i32) >> 16;
        }
        // A two-texture bake at 2x tile 0's grid maps one shift finer.
        // A flame is baked at twice tile 0's grid too (the fire bake).
        let (ks, kt) = if self.torch { (0, 0) } else if self.fire { (1, 1) } else { self.blend_upscale() };
        s = apply_shift_signed(s, eff_shift(self.t0_shifts) - ks);
        t = apply_shift_signed(t, eff_shift(self.t0_shiftt) - kt);
        let mut s_texel = s >> 5;
        let mut t_texel = t >> 5;
        // Child output preserves the authored signed T domain -7..32.
        // Its dynamic destination has origin -8, not a wrapping 32-row tile.
        if self.treasure_light {
            assert_eq!(self.combine, (0xfc20ac60, 0x350c937f));
            assert!((-8..56).contains(&t_texel), "native child UV outside destination");
            t_texel += 8;
        }
        // A flame's doubled grid is 128 rows: its far edge (row 128) would wrap the 8-bit coordinate to 0, so it ends on row
        // 127 (the flame's last rows are cut).
        if self.fire {
            t_texel = t_texel.min(if self.torch { 63 } else { 127 });
        }
        let uv_tex = (s_texel, t_texel);
        let uv_fine = (s, t);
        if self.cur_tex != NO_TEX {
            let tex = &self.textures[self.cur_tex as usize];
            if tex.wrap_s == 2 {
                s_texel = s_texel.clamp(0, tex.width as i32 - 1);
            }
            if tex.wrap_t == 2 {
                t_texel = t_texel.clamp(0, tex.height as i32 - 1);
            }
        }
        let uv = Uv {
            u: ((s_texel + 128) & 0xFF) as u8,
            v: ((t_texel + 128) & 0xFF) as u8,
        };

        // Colour OR normal: store the raw vertex bytes [12..15] verbatim. On a
        // G_LIGHTING tri these three signed bytes are the vertex NORMAL, which the
        // runtime relights per frame from the scene's env lights (room.rs); on a
        // flat tri they are the vertex colour. The per-tri TRI_LIT flag (set in
        // emit_tri) tells the runtime which. We used to bake a fixed "noon sun"
        // shade from the normal here, which froze one lighting state -- the root
        // of the title's red-castle / neon-field fakery.
        let generated = (self.shield_linear_uv || self.sword_linear_uv) && self.geom_mode & 0x0008_0000 != 0;
        if generated && self.shield_linear_uv {
            assert_eq!(self.geom_mode & 0x000e_0000, 0x000e_0000);
            assert_eq!((self.scale_s, self.scale_t), (0x0fa0, 0x0fa0));
            assert_eq!((self.t0_shifts, self.t0_shiftt), (1, 1),
                "Shield generated vertex {addr:08x} tile {:?}", self.blend_tiles[0]);
            assert_eq!((self.t0_cms, self.t0_cmt), (0, 0));
        }
        let color = Rgba {
            r: src[12],
            g: src[13],
            b: src[14],
            // 3: a generated coordinate on the Kokiri Emerald's gem, whose tiles scroll (`DemoEffect_DrawJewel`, segment 9).
            a: if generated { if self.combine == (0xfc27_2c60, 0x350c_937f) { 3 } else { 2 } } else { src[15] },
        };
        (Vtx { x, y, z }, color, uv, uv_tex, uv_fine)
    }

    /// log2 of the bake grid's upscale over tile 0's texel grid, per axis, for
    /// the active two-texture blend: 1 when tile 1 is at least 2x finer than tile
    /// 0 on that axis (the bake then samples tile 0 bilinearly at 2x, halving the
    /// magnified texel blocks), else 0. Capped so the bake stays <= 128 texels.
    /// A scroll with a per-frame rate is active on tile 0 or 1.
    fn anim_active(&self) -> bool {
        self.live_seg.is_some() || self.tile_scroll.iter().flatten().any(|t| !t.is_static())
    }

    fn blend_upscale(&self) -> (i32, i32) {
        if !(self.combine_class == 4 || (self.treasure_light && self.combine == (0xfc20ac60,0x350c937f))) || self.cur_tex == NO_TEX || self.t1.6 == 0 {
            return (0, 0);
        }
        if self.anim_active() {
            // Animated composite: its grid resolves the finer tile on each axis.
            let ks = (eff_shift(self.t0_shifts) - eff_shift(self.t1.5)).clamp(0, 2);
            let kt = (eff_shift(self.t0_shiftt) - eff_shift(self.t1.4)).clamp(0, 2);
            return (ks, kt);
        }
        let t0 = &self.textures[self.cur_tex as usize];
        if self.t1.6 == t0.timg_addr {
            return (0, 0);
        }
        let ks = if eff_shift(self.t0_shifts) - eff_shift(self.t1.5) >= 1 && t0.width * 2 <= 128 { 1 } else { 0 };
        let kt = if eff_shift(self.t0_shiftt) - eff_shift(self.t1.4) >= 1 && t0.height * 2 <= 128 { 1 } else { 0 };
        (ks, kt)
    }

    /// The texture tile 1 samples, unregistered.
    fn tile1_info(&self) -> TexInfo {
        let (uls, ult) = ((self.t1_size.0 >> 12) & 0xFFF, self.t1_size.0 & 0xFFF);
        let (lrs, lrt) = ((self.t1_size.1 >> 12) & 0xFFF, self.t1_size.1 & 0xFFF);
        TexInfo {
            timg_addr: self.t1.6,
            fmt: self.t1.0,
            siz: self.t1.1,
            width: ((lrs >> 2).wrapping_sub(uls >> 2) + 1) as u16,
            height: ((lrt >> 2).wrapping_sub(ult >> 2) + 1) as u16,
            tlut_addr: self.tlut_addr,
            wrap_s: self.t1.3,
            wrap_t: self.t1.2,
            needs_alpha: false,
            no_prefilter: false,
            baked: None,
        }
    }

    /// Register (or reuse) the texture tile 1 samples, for a composite layer.
    fn tile1_texture(&mut self) -> Option<u8> {
        let info = self.tile1_info();
        let key = (self.t1.6, info.width, info.height);
        if let Some(&id) = self.tex_dedup.get(&key) {
            return Some(id);
        }
        if self.textures.len() >= 250 {
            return None;
        }
        let id = self.textures.len() as u8;
        self.textures.push(info);
        self.usage.push(TexUsage::default());
        self.tex_dedup.insert(key, id);
        Some(id)
    }

    /// The constant `K` of a second combiner cycle `(SHADE - K) * COMBINED + K` (K = PRIM or ENV): the first cycle's value `c`
    /// lerps from K to the vertex shade S. In the ROM only the recovery heart draws with it (gGiRecoveryHeartDL, K = PRIM (200, 0, 50),
    /// shade (150, 0, 0) on the rim and (255, 150, 255) at the centre); `None` for any other combiner.
    fn shade_lerp_constant(&self) -> Option<[u8; 3]> {
        let (w0, w1) = self.combine;
        let (a1, c1, b1, d1) = ((w0 >> 5) & 15, w0 & 31, (w1 >> 24) & 15, (w1 >> 6) & 7);
        // The draws that set such a combiner are two-cycle (Gfx_SetupDL_25Xlu, G_CYC_2CYCLE); a lit tri's vertex bytes are a normal.
        if self.geom_mode & G_LIGHTING == 0 && a1 == 4 && c1 == 0 && (b1 == 3 || b1 == 5) && d1 == b1 {
            let k = if b1 == 3 { u32::from_be_bytes(self.prim) } else { self.env };
            Some([(k >> 24) as u8, (k >> 16) as u8, (k >> 8) as u8])
        } else {
            None
        }
    }

    /// The second cycle `(SHADE - K) * COMBINED + K` ([`Self::shade_lerp_constant`]) on a PS1 that can only multiply a texel by a vertex
    /// colour. Per channel the material is `F(c, S) = K + (S - K) c`, affine in the texel value c and in the shade S; its best product
    /// approximation (the leading singular pair over the texture's values of c and the loaded vertices' shades) is
    /// `(b0 + b1 c) (v0 + v1 S)`, both factors affine. The texture `tex` becomes `T(c) = (b0 + b1 c) * Vmax` and each vertex colour
    /// `255 (v0 + v1 S) / Vmax`, so that the GPU's `T * colour / 255` is the product. For an animated composite the layers are
    /// recoloured the same way: `T` is affine, so the average the runtime draws of two recoloured layers is `T` of their average.
    /// The recovery heart (RMS 4 of 255 against the true material on its own texture and shades): the grey texture drawn tinted by
    /// PRIM and the shade (dark maroon) becomes the lerp from PRIM's red to the rim's red and the centre's pink.
    fn shade_lerp(&mut self, tex: u8, verts: [u32; 3]) -> u8 {
        let Some(k) = self.shade_lerp_constant() else { return tex };
        if tex == NO_TEX || usize::from(tex) >= self.textures.len() {
            return tex;
        }
        let (out, raw) = if let Some(&m) = self.shade_lerps.get(&(tex, k)) {
            m
        } else {
            let texels = |info: &TexInfo, segs| info.baked.clone().or_else(|| decode_rgba(info, segs, None));
            let Some(pixels) = texels(&self.textures[usize::from(tex)], self.segs) else { return tex };
            let loaded: Vec<u32> = self.cache.iter().flatten().copied().collect();
            let mut fit = [[0.0f64; 4]; 3];
            for ch in 0..3 {
                let span = |v: &mut dyn Iterator<Item = u8>| v.fold((255u8, 0u8), |(lo, hi), x| (lo.min(x), hi.max(x)));
                let c = span(&mut pixels.iter().map(|p| p[ch]));
                let shade = span(&mut loaded.iter().map(|&i| self.colour_channel(i, ch)));
                fit[ch] = product_fit(f64::from(k[ch]), c, shade);
            }
            // The vertex factor's largest value over the loaded shades sets the scale: that vertex is drawn at full colour (255).
            let vmax = core::array::from_fn::<f64, 3, _>(|ch| {
                loaded.iter().map(|&i| fit[ch][2] + fit[ch][3] * f64::from(self.colour_channel(i, ch))).fold(1e-6, f64::max)
            });
            let recolour = |p: [u8; 4]| -> [u8; 4] {
                let t = |ch: usize| ((fit[ch][0] + fit[ch][1] * f64::from(p[ch])) * vmax[ch]).round().clamp(0.0, 255.0) as u8;
                // Opaque: the tri is drawn opaque (an actor model's texel-alpha translucency is not modelled), so no texel is a hole.
                [t(0), t(1), t(2), 255]
            };
            let mut copy = |this: &mut Self, src: u8| -> u8 {
                let mut info = this.textures[usize::from(src)].clone();
                let Some(px) = texels(&info, this.segs) else { return src };
                info.baked = Some(px.into_iter().map(recolour).collect());
                let id = u8::try_from(this.textures.len()).expect("shade-lerp texture capacity");
                this.textures.push(info);
                this.usage.push(TexUsage::default());
                id
            };
            let out = copy(self, tex);
            // An animated composite: its layers too (the frame-0 bake above is their average, recoloured alike).
            if let Some(n) = self.anims.iter().position(|a| a.comp == tex) {
                let layers = self.anims[n].layers.map(|l| l.src);
                let first = copy(self, layers[0]);
                let second = if layers[1] == layers[0] { first } else { copy(self, layers[1]) };
                let anim = &mut self.anims[n];
                anim.comp = out;
                anim.layers[0].src = first;
                anim.layers[1].src = second;
            }
            let raw = core::array::from_fn(|ch| [255.0 * fit[ch][2] / vmax[ch], 255.0 * fit[ch][3] / vmax[ch]]);
            self.shade_lerps.insert((tex, k), (out, raw));
            if std::env::var_os("OOT_SHADE_LERP_DEBUG").is_some() {
                eprintln!("shade lerp: texture {tex} -> {out}, K {k:?}, fit {fit:?}, vertex colour {raw:?}");
            }
            (out, raw)
        };
        for v in verts {
            if self.shade_lerp_verts.get(&v).is_some_and(|&t| t != out) {
                eprintln!("shade lerp: vertex {v} shared by two shade-lerp materials, kept the first");
                continue;
            }
            if self.shade_lerp_verts.insert(v, out).is_none() {
                let c = &mut self.cur.colors[v as usize];
                let map = |ch: usize, s: u8| (raw[ch][0] + raw[ch][1] * f64::from(s)).round().clamp(0.0, 255.0) as u8;
                *c = Rgba { r: map(0, c.r), g: map(1, c.g), b: map(2, c.b), a: c.a };
            }
        }
        out
    }

    /// Whether a shade-lerp material ([`Self::shade_lerp`]) was cooked (its texture copies leave the originals unused).
    pub fn has_shade_lerps(&self) -> bool {
        !self.shade_lerps.is_empty() || self.env_lerps
    }

    /// Channel `ch` (0 red, 1 green, 2 blue) of loaded vertex `v`'s colour as loaded (the shade, before [`Self::shade_lerp`]).
    fn colour_channel(&self, v: u32, ch: usize) -> u8 {
        let c = self.cur.colors[v as usize];
        [c.r, c.g, c.b][ch]
    }

    /// The recovery heart's material (gGiRecoveryHeartDL, combine 0xfc272a80 / 0x13fc92f8): `(TEXEL1 - TEXEL0) * PRIM_LOD_FRAC +
    /// TEXEL0`, its one I8 sampled by both tiles (tile 1 at twice tile 0's frequency) under the two-tile scroll its draw binds
    /// (`GetItem_DrawRecoveryHeart`, segment 8). An animated composite lerped by the prim LOD fraction (128: the GPU's average).
    /// Its second cycle (`(SHADE - PRIM) * COMBINED + PRIM`) is [`Self::shade_lerp`]'s.
    fn heart_composite(&mut self) -> Option<u8> {
        if self.object_scrolls.is_empty() || self.combine != (0xfc27_2a80, 0x13fc_92f8) {
            return None;
        }
        self.bake_anim(self.primitive_lod)
    }

    /// The Kokiri Emerald's gem under `DemoEffect_DrawJewel`'s two-tile scroll (segment 9): its baked frame-0 material `comp`
    /// becomes an animated composite of two layers the GPU adds each frame, tile 0's scintillation (I4 64 x 64) and tile 1's
    /// I8 at twice its frequency, each at its own rate. The material is `(ENV + (PRIM - ENV) * C) * I` with `C = T0 + (T1 -
    /// PRIM) / 2` and `I = (T0 + T1) / 2`, not a sum of a function of each tile; the layers are its split about tile 0 at
    /// intensity 50 (layer 0 `f(t0, 0)`, layer 1 `f(50, t1) - f(50, 0)`, both non-negative as the material grows with t1),
    /// which has the smallest error of the splits tried against the true material over the 64 x 64 composite (RMS 15 of
    /// 255, against 20 to 33 for the frozen frame-0 bake drawn with tile 0's scroll).
    fn gem_composite(&mut self, comp: u8) {
        let (Some(l0), Some(l1)) = (self.tile_scroll[0], self.tile_scroll[1]) else { return };
        if self.object_scrolls.is_empty() || self.anims.iter().any(|a| a.comp == comp) {
            return;
        }
        let prim = u32::from_be_bytes(self.prim);
        let (env, lod) = (self.env, i32::from(self.primitive_lod));
        // The material at tile texels (a, b), alpha 0 where it adds nothing (the clear texel the layers skip).
        let f = |a: i32, b: i32| -> [i32; 3] {
            let intensity = (a + (b - a) * lod / 255).clamp(0, 255);
            core::array::from_fn(|channel| {
                let shift = 24 - channel * 8;
                let p = ((prim >> shift) & 255) as i32;
                let e = ((env >> shift) & 255) as i32;
                let c = (a + (b - p) * lod / 255).clamp(0, 255);
                ((e + (p - e) * c / 255).clamp(0, 255) * intensity / 255).clamp(0, 255)
            })
        };
        let pixel = |c: [i32; 3]| -> [u8; 4] {
            let c = c.map(|v| v.clamp(0, 255) as u8);
            [c[0], c[1], c[2], if c == [0, 0, 0] { 0 } else { 200 }]
        };
        const SPLIT: i32 = 50;
        let t0 = self.textures[self.cur_tex as usize].clone();
        let t1 = self.tile1_info();
        let (Some(p0), Some(p1)) = (decode_rgba(&t0, self.segs, None), decode_rgba(&t1, self.segs, None)) else { return };
        let base = f(SPLIT, 0);
        let mut layer = |mut info: TexInfo, baked: Vec<[u8; 4]>| -> u8 {
            info.baked = Some(baked);
            info.needs_alpha = true;
            info.no_prefilter = true;
            let id = u8::try_from(self.textures.len()).expect("gem layer capacity");
            self.textures.push(info);
            self.usage.push(TexUsage::default());
            id
        };
        let src0 = layer(t0.clone(), p0.iter().map(|t| pixel(f(i32::from(t[0]), 0))).collect());
        let src1 = layer(t1.clone(), p1.iter().map(|t| {
            let v = f(SPLIT, i32::from(t[0]));
            pixel(core::array::from_fn(|k| v[k] - base[k]))
        }).collect());
        let d = (eff_shift(self.t0_shifts) - eff_shift(self.t1.5), eff_shift(self.t0_shiftt) - eff_shift(self.t1.4));
        self.anims.push(AnimTex {
            comp,
            w: t0.width,
            h: t0.height,
            env_a: 0,
            seg: self.scroll_seg,
            sum: true,
            layers: [
                AnimLayer { src: src0, sh_s: 0, sh_t: 0, scroll: l0 },
                AnimLayer { src: src1, sh_s: d.0 as i8, sh_t: d.1 as i8, scroll: l1 },
            ],
        });
    }

    /// Record the active scrolled two-tile material as an animated composite and
    /// bake its frame-0 image as the texture the tris sample (the runtime
    /// redraws it per frame; see [`AnimTex`]). `None` (composite too large, a
    /// source unreadable) falls back to the static bake.
    fn bake_anim(&mut self, lerp: u8) -> Option<u8> {
        if !self.anim_active() || self.cur_tex == NO_TEX || self.t1.6 == 0 {
            return None;
        }
        let src0 = self.cur_tex;
        let t0 = self.textures[src0 as usize].clone();
        let src1 = if self.t1.6 == t0.timg_addr { src0 } else { self.tile1_texture()? };
        let t1 = self.textures[src1 as usize].clone();
        let fixed = TileScroll {
            s: scenecfg::Axis::fixed(0),
            t: scenecfg::Axis::fixed(0),
            w: 0,
            h: 0,
        };
        let l0 = self.tile_scroll[0].unwrap_or(fixed);
        let l1 = self.tile_scroll[1].unwrap_or(fixed);
        let a = u32::from(lerp);
        let seg = self.live_seg.unwrap_or(self.scroll_seg);
        let key = (t0.timg_addr, t1.timg_addr, a, seg);
        if let Some(&id) = self.anim_dedup.get(&key) {
            return Some(id);
        }
        let (ks, kt) = self.blend_upscale();
        let (e0s, e0t) = (eff_shift(self.t0_shifts), eff_shift(self.t0_shiftt));
        let (e1s, e1t) = (eff_shift(self.t1.5), eff_shift(self.t1.4));
        // log2 tile texels per composite texel.
        let d = [(-ks, -kt), (e0s - e1s - ks, e0t - e1t - kt)];
        let period = |n: u16, d: i32| if d <= 0 { (n as i32) << (-d) } else { (n as i32) >> d };
        let wb = period(t0.width, d[0].0).max(period(t1.width, d[1].0));
        let hb = period(t0.height, d[0].1).max(period(t1.height, d[1].1));
        // The runtime composites into a 128x256 15bpp region (texanim.rs).
        let ok = |n: i32| (8..=128).contains(&n) && (n as u32).is_power_of_two();
        let pow2 = |n: u16| n.is_power_of_two();
        if !ok(wb) || !ok(hb) || !pow2(t0.width) || !pow2(t0.height) || !pow2(t1.width) || !pow2(t1.height) {
            return None;
        }
        let px0 = decode_rgba(&t0, self.segs, None)?;
        let px1 = decode_rgba(&t1, self.segs, None)?;
        // Tile texel = composite coord scaled by 2^d, minus the tile origin
        // (SetTileSize uls/ult, quarter texels; frame 0 here).
        let texel = |x: i32, d: i32, origin_q: i32, n: u16| -> usize {
            let c = if d >= 0 { x << d } else { x >> (-d) };
            (c - (origin_q >> 2)).rem_euclid(n as i32) as usize
        };
        let composite = |f: u32| -> Vec<[u8; 4]> {
            let mut out: Vec<[u8; 4]> = Vec::with_capacity((wb * hb) as usize);
            for y in 0..hb {
                for x in 0..wb {
                    let c0 = px0[texel(y, d[0].1, l0.t.at(f), t0.height) * t0.width as usize
                        + texel(x, d[0].0, l0.s.at(f), t0.width)];
                    let c1 = px1[texel(y, d[1].1, l1.t.at(f), t1.height) * t1.width as usize
                        + texel(x, d[1].0, l1.s.at(f), t1.width)];
                    let l = |k: usize| ((c0[k] as u32 * (255 - a) + c1[k] as u32 * a + 127) / 255) as u8;
                    out.push([l(0), l(1), l(2), 255]);
                }
            }
            out
        };
        let baked = composite(0);
        // Debug: OOT_ANIMDUMP=<frame>:<dir> writes the N64-truth composite (ROM
        // texels, the combiner's lerp) at that game frame, for parity checks.
        if let Some(v) = std::env::var_os("OOT_ANIMDUMP") {
            let v = v.to_string_lossy().to_string();
            if let Some((f, dir)) = v.split_once(':') {
                let f: u32 = f.parse().unwrap_or(0);
                let path = std::path::PathBuf::from(dir).join(format!("anim_{}_f{}.png", self.textures.len(), f));
                let _ = crate::texdump::write_png(&path, wb as usize, hb as usize, &composite(f));
            }
        }
        let id = self.textures.len() as u8;
        let mut ti = t0;
        ti.width = wb as u16;
        ti.height = hb as u16;
        ti.wrap_s = 0;
        ti.wrap_t = 0;
        ti.baked = Some(baked);
        self.textures.push(ti);
        self.usage.push(TexUsage::default());
        self.anim_dedup.insert(key, id);
        self.anims.push(AnimTex {
            comp: id,
            w: wb as u16,
            h: hb as u16,
            env_a: a as u8,
            seg,
            sum: false,
            layers: [
                AnimLayer { src: src0, sh_s: d[0].0 as i8, sh_t: d[0].1 as i8, scroll: l0 },
                AnimLayer { src: src1, sh_s: d[1].0 as i8, sh_t: d[1].1 as i8, scroll: l1 },
            ],
        });
        Some(id)
    }

    /// Actual Demo_Tre_Lgt two-cycle material. Unknown original state is an
    /// extraction failure, never the generic single-tile/static fallback.
    fn bake_treasure(&mut self)->u8 {
        use crate::chest_light::material::{Axis,Material,Tile};
        assert_eq!(self.combine,(0xfc20ac60,0x350c937f));
        assert_eq!(self.primitive_lod,0x80);
        assert_eq!(self.prim,[255,255,180,255]);
        assert_eq!(self.env,0xc8ff0000);
        let original=self.textures[self.cur_tex as usize].clone();
        assert_eq!((original.timg_addr,original.fmt,original.siz,original.width,original.height),
            (0x06004f80,4,1,64,32));
        assert_eq!((self.t1.6,self.t1.0,self.t1.1),(original.timg_addr,4,1));
        let (ks,kt)=self.blend_upscale();
        let shifts=[[-ks,-kt],[eff_shift(self.t0_shifts)-eff_shift(self.t1.5)-ks,
            eff_shift(self.t0_shiftt)-eff_shift(self.t1.4)-kt]];
        assert_eq!(shifts,[[0,0],[-1,0]]);
        let tiles=core::array::from_fn(|index|{
            let sc=self.tile_scroll[index].expect("missing original child scroll");
            assert_eq!((sc.w,sc.h),(64,32));
            let word=self.blend_tiles[index][1];
            let axis=|a:crate::scenecfg::Axis,shift:i32,mask:u8,mode:u8|Axis{
                shift:shift as i8,origin:a.c,rate:if a.neg{-a.k}else{a.k},period:a.m,mask,mode};
            Tile{s:axis(sc.s,shifts[index][0],((word>>4)&15)as u8,((word>>8)&3)as u8),
                t:axis(sc.t,shifts[index][1],((word>>14)&15)as u8,((word>>18)&3)as u8)}
        });
        let material=Material{primitive:[255,255,180],environment:[200,255,0],
            primitive_lod:self.primitive_lod,filter:2,tiles};
        if let Some(record)=self.treasure_materials.iter().find(|r|
            r.secondary==self.treasure_secondary&&r.material==material){return record.texture;}
        let (object,offset)=self.segs.resolve(original.timg_addr).expect("unbound child I8 source");
        let source=&object[offset..offset+2048];
        let mut baked=Vec::with_capacity(128*64);
        for y in -8..56{for x in 0..128{
            baked.push(material.sample_rgba(source,0,255,x,y).expect("invalid original child tile"));
        }}
        let mut texture=original;
        texture.width=128;texture.height=64;texture.wrap_s=0;texture.wrap_t=2;
        texture.baked=Some(baked);texture.needs_alpha=true;texture.no_prefilter=true;
        let id=u8::try_from(self.textures.len()).expect("child texture capacity");
        self.textures.push(texture);self.usage.push(TexUsage::default());
        self.treasure_materials.push(TreasureMaterial{texture:id,secondary:self.treasure_secondary,material});
        id
    }

    /// A single-tile material with a scrolling tile 0: give it its own texture
    /// id (other materials may share the image unscrolled) and record the scroll.
    fn scroll_texture(&mut self) -> u8 {
        let Some(sc) = self.tile_scroll[0] else { return self.cur_tex };
        // An actor's two-tile scroll is played by its composite, not by sliding tile 0 alone.
        if sc.is_static() || self.cur_tex == NO_TEX || self.textures.len() >= 250 || !self.object_scrolls.is_empty() {
            return self.cur_tex;
        }
        let key = (self.cur_tex, self.scroll_seg);
        if let Some(&id) = self.scroll_dedup.get(&key) {
            return id;
        }
        let id = self.textures.len() as u8;
        let ti = self.textures[self.cur_tex as usize].clone();
        self.textures.push(ti);
        self.usage.push(TexUsage::default());
        self.scroll_dedup.insert(key, id);
        self.uv_scrolls.push(UvScroll { tex: id, scroll: sc });
        id
    }

    /// The flipbook frames for texture `base` if its image is read through a
    /// scene-config flipbook segment (registered once).
    fn flipbook(&mut self, base: u8) {
        if base == NO_TEX || self.flips.iter().any(|f| f.base == base) {
            return;
        }
        let ti = self.textures[base as usize].clone();
        let seg = ((ti.timg_addr >> 24) & 0x0F) as u8;
        if !(0x08..=0x0D).contains(&seg) {
            return;
        }
        let Some(Bind::Flipbook { offsets, mask, shift }) = scenecfg::lookup(&self.scene, seg, self.pass_xlu) else {
            return;
        };
        let mut frames = Vec::new();
        for off in offsets {
            if self.textures.len() >= 250 {
                return;
            }
            let mut f = ti.clone();
            f.timg_addr = 0x0200_0000 | (off + (ti.timg_addr & 0x00FF_FFFF));
            frames.push(self.textures.len() as u8);
            self.textures.push(f);
            self.usage.push(TexUsage::default());
        }
        self.flips.push(Flip { base, frames, mask, shift });
    }

    /// The texture a two-texture blend in a cullable entry samples when its
    /// env colour is inherited from earlier entries (see [`LeakAlias`]):
    /// variants baked at every env value the pass can carry, plus a per-entry
    /// alias the runtime repoints each frame. `None` when nothing can leak in.
    fn leak_alias(&mut self) -> Option<u8> {
        let e = self.entry?;
        let p = self.pass_xlu;
        let values = self.leak_values[p as usize].clone();
        if self.env_set || values.len() < 2 || self.cur_tex == NO_TEX {
            return None;
        }
        let key = (e, p, self.cur_tex);
        if let Some(&id) = self.alias_dedup.get(&key) {
            return Some(id);
        }
        let env = self.env;
        let mut variants = Vec::new();
        for v in &values {
            self.env = *v;
            variants.push(self.bake_blend());
        }
        self.env = env;
        let default = self.bake_blend();
        if variants.iter().all(|&v| v == variants[0]) || self.textures.len() >= 250 {
            return Some(default);
        }
        let id = self.textures.len() as u8;
        let ti = self.textures[default as usize].clone();
        self.textures.push(ti);
        self.usage.push(TexUsage::default());
        self.alias_dedup.insert(key, id);
        self.leak_aliases.push(LeakAlias { alias: id, entry: e, xlu: p, variants });
        Some(id)
    }

    /// Bake the active two-texture blend `(TEXEL1-TEXEL0)*env_a + TEXEL0` into a
    /// single PS1 texture (the N64 multi-texture terrain composite) on TILE 0's
    /// texel grid (the UVs are computed with tile 0's shift, so the bake keeps
    /// tile 0's mapping). Tile 1 is sampled at ITS OWN scale: the two tiles
    /// usually differ in `G_SETTILE` shift (Hyrule Field: tile 0 shifted right 3,
    /// tile 1 shifted left 1, a 16x scale gap -- a coarse colour map over a fine
    /// grain), so each bake texel samples tile 1 inside the tile-1 footprint it
    /// covers: a 2x2 average (the RDP's bilinear footprint) at a per-texel
    /// jittered position. Three earlier resamplings failed: pasting tile 1 at
    /// tile 0's scale smeared its 32-texel pattern over 16x its real area
    /// (blotchy patches); area-averaging the whole footprint (8x8 tile-1 texels
    /// per bake texel on the field) flattened tile 1 to its mean and left the
    /// composite with half the contrast the RDP draws (tile 1 is a strong
    /// pattern, luma std 26, not a faint grain, and the screen resolves it);
    /// and a fixed-phase point sample kept the contrast but, hitting the
    /// 32-texel period at a stride of 8, produced a rigid 4-texel grid that
    /// showed on the near ground as streaks (the box average had the same grid
    /// as a faint diagonal hatch). The jitter breaks that periodicity the way
    /// the screen's own per-pixel phases do. Measured on the field grass
    /// against the true composite, local luma std at 16 / 32 / 64 tile-1
    /// texels: truth 13.2 / 16.6 / 18.9, box bake 4.6 / 9.5 / 13.2, point bake
    /// 10.9 / 16.8 / 19.2. (A 4x-upscaled box bake only reached 8.1 / 11.7 /
    /// 14.8 and would double the field's UV spans past the u8 limit.) Lerps in
    /// RGBA8 by the env colour's alpha; returns the id of a baked texture
    /// (deduped), or TEXEL0 if either source is unreadable.
    fn bake_blend(&mut self) -> u8 {
        if self.cur_tex == NO_TEX {
            return 0;
        }
        let t0 = self.textures[self.cur_tex as usize].clone();
        let tex1_addr = self.t1.6;
        if tex1_addr == 0 || tex1_addr == t0.timg_addr {
            if std::env::var_os("OOT_TEXDEBUG").is_some() {
                eprintln!("blend: skipped tex0 {:08X} (tile1 timg {:08X}, last timg {:08X})", t0.timg_addr, tex1_addr, self.timg_addr);
            }
            return self.cur_tex; // nothing to blend
        }
        let a = (self.env & 0xFF) as u32; // env_alpha, 0..255
        // Tile 1 descriptor from its own SETTILE/SETTILESIZE.
        let (uls, ult) = ((self.t1_size.0 >> 12) & 0xFFF, self.t1_size.0 & 0xFFF);
        let (lrs, lrt) = ((self.t1_size.1 >> 12) & 0xFFF, self.t1_size.1 & 0xFFF);
        let w1 = ((lrs >> 2).wrapping_sub(uls >> 2) + 1) as u16;
        let h1 = ((lrt >> 2).wrapping_sub(ult >> 2) + 1) as u16;
        let mut t1 = t0.clone();
        t1.timg_addr = tex1_addr;
        t1.fmt = self.t1.0;
        t1.siz = self.t1.1;
        t1.width = w1.max(1);
        t1.height = h1.max(1);
        t1.tlut_addr = self.tlut_addr;
        t1.baked = None;
        let (Some(s0), Some(s1)) = (
            decode_rgba(&t0, self.segs, None),
            decode_rgba(&t1, self.segs, None),
        ) else {
            return self.cur_tex;
        };
        let (ks,kt)=self.blend_upscale();
        let key=BlendKey { source0:blend_source(&t0),source1:blend_source(&t1),
            tiles:self.blend_tiles,rects:self.blend_rects,scale:[self.scale_s,self.scale_t],
            shifts:[self.t0_shifts,self.t0_shiftt,self.t1.5,self.t1.4],upscale:[ks,kt],
            alpha:a as u8,pixels0:s0.clone(),pixels1:s1.clone() };
        if let Some(&id)=self.blend_dedup.get(&key) { return id; }
        // Debug: dump both source tiles (OOT_BLENDDUMP=<dir>) so the composite
        // the RDP samples can be reproduced offline against a bake.
        if let Some(dir) = std::env::var_os("OOT_BLENDDUMP") {
            let dir = std::path::PathBuf::from(dir);
            let _ = crate::texdump::write_png(&dir.join(format!("blend_{:08X}_t0.png", t0.timg_addr)), t0.width as usize, t0.height as usize, &s0);
            let _ = crate::texdump::write_png(&dir.join(format!("blend_{:08X}_t1.png", tex1_addr)), t1.width as usize, t1.height as usize, &s1);
        }
        // Tile-1 texels per tile-0 texel along S / T: 2^(shift0 - shift1) with
        // shifts as signed right-shift amounts (left shifts negative).
        let scale_s = 2f64.powi(eff_shift(self.t0_shifts) - eff_shift(self.t1.5));
        let scale_t = 2f64.powi(eff_shift(self.t0_shiftt) - eff_shift(self.t1.4));
        if std::env::var_os("OOT_TEXDEBUG").is_some() {
            eprintln!(
                "blend: tex0 {:08X} {}x{} shift {}/{} | tex1 {:08X} {}x{} shift {}/{} -> tile1 texels per tile0 texel {}x{}, bake upscale {:?}, env_a {}",
                t0.timg_addr, t0.width, t0.height, self.t0_shifts, self.t0_shiftt,
                tex1_addr, t1.width, t1.height, self.t1.5, self.t1.4, scale_s, scale_t, self.blend_upscale(), a
            );
        }
        let (ks,kt)=self.blend_upscale();
        let (wb,hb)=((t0.width as usize)<<ks,(t0.height as usize)<<kt);
        let baked=crate::texture_bake::terrain_blend(&s0,&s1,
            (t0.width as usize,t0.height as usize),(t1.width as usize,t1.height as usize),
            scale_s,scale_t,(ks as usize,kt as usize),a);
        let id = self.textures.len() as u8;
        let mut ti = t0;
        ti.width = wb as u16;
        ti.height = hb as u16;
        ti.baked = Some(baked);
        self.textures.push(ti);
        self.usage.push(TexUsage::default());
        self.blend_dedup.insert(key, id);
        id
    }

    fn emit_tri(&mut self, a: usize, b: usize, c: usize) {
        let (la, lb, lc) = match (
            self.cache.get(a).copied().flatten(),
            self.cache.get(b).copied().flatten(),
            self.cache.get(c).copied().flatten(),
        ) {
            (Some(a), Some(b), Some(c)) => (a, b, c),
            _ => return,
        };
        let flat = self.cur_tex == NO_TEX || self.combine_class == 3;
        let double_sided = self.geom_mode & (G_CULL_FRONT | G_CULL_BACK) == 0;
        let mut flags = self.render_mode & 0x3;
        if flat {
            flags |= TRI_FLAT_COLOR;
        }
        if double_sided {
            flags |= TRI_DOUBLE_SIDED;
        }
        // Textured tri whose combiner ignores SHADE: the vertex colour must not
        // tint the texel (else the two-texture-blend terrain reds out).
        if !flat && !self.combine_uses_shade {
            flags |= TRI_NO_SHADE;
        }
        // Lit tri: its vertices store a NORMAL, not a colour -- the runtime
        // relights it per frame from the scene env lights (matches OoT's RSP
        // `ambient + Σ light·N·L`, no baked shade).
        if self.geom_mode & G_LIGHTING != 0 {
            flags |= TRI_LIT;
        }
        // CVG_X_ALPHA (bit 12) or an alpha compare (bits 0..1): texel alpha
        // cuts the surface. The runtime's additive fog pass must skip it, or
        // the haze would fill the see-through texels.
        if !flat && (self.othermode_l & 0x1000 != 0 || self.othermode_l & 0x3 != 0) {
            flags |= TRI_CUTOUT;
        }
        // A translucent composite whose alpha is its layers' texel alpha keeps its Average blend, with the layers baked to
        // the colour that blend must draw (before the composite reads them).
        let xlu_layers = !self.treasure_light && self.combine_class == 4 && flags & 3 == 1
            && std::env::var_os("OOT_NO_XLU_ALPHA").is_none() && self.bake_xlu_layers();
        // Two-texture blend (combine class 4): bake the composite into one PS1
        // texture and draw that. Otherwise draw the current tile-0 texture.
        let mut tex_id = if self.treasure_light {
            self.bake_treasure()
        } else if self.combine_class == 4 {
            match self.bake_anim((self.env & 0xFF) as u8) {
                Some(id) => id,
                None => match self.leak_alias() {
                    Some(id) => id,
                    None => self.bake_blend(),
                },
            }
        } else if let Some(id) = self.heart_composite() {
            id
        } else if self.cur_tex == NO_TEX {
            0
        } else {
            let base = self.cur_tex;
            self.flipbook(base);
            self.scroll_texture()
        };
        // A second cycle `(SHADE - K) * COMBINED + K` (the recovery heart): the texture and the vertex colours become its product fit.
        let shade_lerp = !flat && self.shade_lerp_constant().is_some();
        if shade_lerp {
            tex_id = self.shade_lerp(tex_id, [la, lb, lc]);
        }
        // The Deku Stick and Nut use the same `(PRIM - ENV) * TEXEL0 + ENV` under the shade as the Shield, so they take the
        // same bake (a grey texture drawn tinted by its prim was the wrong colours).
        let lerp_shade = !flat && self.combine == (0xfc30_ec04, 0x5fda_edf6);
        if self.shield_linear_uv && !flat {
            assert_eq!(self.combine, (0xfc30_ec04, 0x5fda_edf6));
        }
        if (self.shield_linear_uv || lerp_shade) && !flat {
            let prim_word = u32::from_be_bytes(self.prim);
            if prim_word != self.env {
                let key = (tex_id, prim_word, self.env);
                tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                    existing
                } else {
                    let mut texture = self.textures[tex_id as usize].clone();
                    let pixels = decode_rgba(&texture, self.segs, None)
                        .expect("unbound native Shield texture");
                    let env = self.env;
                    texture.baked = Some(pixels.into_iter().map(|mut pixel| {
                        for channel in 0..3 {
                            let shift = 24 - channel * 8;
                            let p = ((prim_word >> shift) & 255) as i32;
                            let e = ((env >> shift) & 255) as i32;
                            pixel[channel] = (e + (p - e) * i32::from(pixel[channel]) / 255)
                                .clamp(0, 255) as u8;
                        }
                        pixel
                    }).collect());
                    let index = u8::try_from(self.textures.len()).expect("Shield material capacity");
                    self.textures.push(texture);
                    self.usage.push(TexUsage::default());
                    self.shield_materials.insert(key, index);
                    index
                };
            } else {
                // Native (PRIM-ENV)*TEXEL0+ENV is constant when PRIM==ENV.
                flags |= TRI_FLAT_COLOR | TRI_NO_SHADE;
            }
        }
        // The Kokiri sword's blade is `((PRIM - ENV) * C + ENV)` with `C = (TEXEL0 - PRIM) * PRIM_LOD_FRAC + TEXEL0` (combine
        // 0xfc177e60 / 0x35fcfd7e): the grey environment texture turned into the blue steel that runs from ENV (0, 40, 80) to
        // PRIM white. Bake that into the texture, as the Shield's two-cycle material is.
        let mut sword_blade = false;
        // The Kokiri Emerald's setting (0xfc177e60 / 0x35fcfd78) is the same colour cycle with another alpha; its gem
        // (0xfc272c60 / 0x350c937f, `C = (TEXEL1 - PRIM) * PRIM_LOD_FRAC + TEXEL0`) reads two textures (gGiKokiriEmeraldGemDL):
        // tile 0 the scintillation (I4 64 x 64), tile 1 a gameplay_keep I8 at twice its frequency, both scrolled
        // (`DemoEffect_DrawJewel`). Baked without the scroll, on tile 0's texels.
        let jewel_gem = self.combine == (0xfc27_2c60, 0x350c_937f);
        if (self.sword_linear_uv || self.goddess) && !flat && (self.combine == (0xfc17_7e60, 0x35fc_fd7e) || self.combine == (0xfc17_7e60, 0x35fc_fd78) || jewel_gem) {
            sword_blade = true;
            let prim_word = u32::from_be_bytes(self.prim);
            let lod = i32::from(self.primitive_lod);
            let key = (tex_id, prim_word, self.env);
            tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                existing
            } else {
                let mut texture = self.textures[tex_id as usize].clone();
                let pixels = decode_rgba(&texture, self.segs, None).expect("unbound sword blade texture");
                let env = self.env;
                // The gem's TEXEL1: tile 1's texture where tile 0's texel (x, y) samples it (2^(shift0 - shift1) texels a texel).
                let tile1 = if jewel_gem {
                    let t1 = self.tile1_info();
                    let texels = decode_rgba(&t1, self.segs, None).expect("unbound gem tile 1 texture");
                    let scale = (eff_shift(self.t0_shifts) - eff_shift(self.t1.5), eff_shift(self.t0_shiftt) - eff_shift(self.t1.4));
                    Some((texels, usize::from(t1.width), usize::from(t1.height), scale))
                } else {
                    None
                };
                let width = usize::from(texture.width);
                let texel1 = |i: usize| {
                    tile1.as_ref().map(|(texels, w, h, (ss, st))| {
                        let at = |n: usize, shift: i32, size: usize| (if shift >= 0 { n << shift } else { n >> -shift }) % size;
                        texels[at(i / width, *st, *h) * w + at(i % width, *ss, *w)]
                    })
                };
                texture.baked = Some(pixels.into_iter().enumerate().map(|(i, mut pixel)| {
                    let one = texel1(i).unwrap_or(pixel);
                    // The gem's alpha: `(TEXEL1 - TEXEL0) * PRIM_LOD_FRAC + TEXEL0` (I formats: alpha is the intensity).
                    let intensity = {
                        let (t0, t1) = (i32::from(pixel[0]), i32::from(one[0]));
                        (t0 + (t1 - t0) * lod / 255).clamp(0, 255)
                    };
                    for channel in 0..3 {
                        let shift = 24 - channel * 8;
                        let p = ((prim_word >> shift) & 255) as i32;
                        let e = ((env >> shift) & 255) as i32;
                        let t = i32::from(pixel[channel]);
                        let c = if jewel_gem { t + (i32::from(one[channel]) - p) * lod / 255 } else { t + (t - p) * lod / 255 }.clamp(0, 255);
                        pixel[channel] = (e + (p - e) * c / 255).clamp(0, 255) as u8;
                        // Then `* PRIM_ALPHA` (255), blended (Gfx_SetupDL_25Xlu, G_RM_AA_ZB_XLU_SURF): `C * A + B * (1 - A)`, with A about
                        // a quarter (the scintillation is mostly clear). Drawn added (`room::set_additive`, B + F), the colour times its
                        // alpha keeps the front's weight, every texel blends (the PS1 average needed 2 * C * A and cut the alpha in three
                        // steps, which left clear holes) and the back shows whole where the original shows three quarters of it.
                        if jewel_gem {
                            pixel[channel] = (i32::from(pixel[channel]) * intensity / 255).clamp(0, 255) as u8;
                        }
                    }
                    // The combiner's alpha is not the texel's (the texture is an I8 whose "alpha" is its intensity), so the blade
                    // is opaque: the V-shaped dark texels are steel, not holes (they made the notched tip and the serrated edge).
                    // 254, not 255: an opaque texel that keeps the cook from building mip levels (the item's slot table holds six textures).
                    // The gem is drawn translucent (Gfx_SetupDL_25Xlu) at the texel's intensity: the tri's mode is set below.
                    pixel[3] = 254;
                    // Every texel blends (STP set) but the clear ones.
                    if jewel_gem {
                        pixel[3] = if intensity == 0 { 0 } else { 200 };
                    }
                    pixel
                }).collect());
                texture.needs_alpha |= jewel_gem;
                let index = u8::try_from(self.textures.len()).expect("sword material capacity");
                self.textures.push(texture);
                self.usage.push(TexUsage::default());
                self.shield_materials.insert(key, index);
                index
            };
        }
        if jewel_gem && sword_blade {
            self.gem_composite(tex_id);
        }
        // The gem's tris are semi-transparent (mode XLU, drawn added) so that its STP texels blend; not the plain 50% below.
        let jewel_xlu = jewel_gem && sword_blade;
        if jewel_xlu {
            flags = (flags & !3) | 1;
        }
        // The Kokiri sword's guard, grip and pommel are `(PRIM - ENV) * TEXEL0 + ENV` under the shade (combine 0xfc30fe04 /
        // 0x5ffefdfe): the one grey texture turned into the brown guard, the orange wrapped grip and the yellow pommel, each its
        // own prim and env. Bake each into its own opaque texture (the texture's intensity is not alpha: the combiner's alpha is
        // 1), so the guard is solid and the grip keeps its wrap.
        if self.sword_linear_uv && !flat && self.combine == (0xfc30_fe04, 0x5ffe_fdfe) {
            sword_blade = true;
            let prim_word = u32::from_be_bytes(self.prim);
            let key = (tex_id, prim_word, self.env);
            tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                existing
            } else {
                let mut texture = self.textures[tex_id as usize].clone();
                let pixels = decode_rgba(&texture, self.segs, None).expect("unbound sword hilt texture");
                let env = self.env;
                texture.baked = Some(pixels.into_iter().map(|mut pixel| {
                    for channel in 0..3 {
                        let shift = 24 - channel * 8;
                        let p = ((prim_word >> shift) & 255) as i32;
                        let e = ((env >> shift) & 255) as i32;
                        pixel[channel] = (e + (p - e) * i32::from(pixel[channel]) / 255).clamp(0, 255) as u8;
                    }
                    pixel[3] = 254;
                    pixel
                }).collect());
                let index = u8::try_from(self.textures.len()).expect("sword material capacity");
                self.textures.push(texture);
                self.usage.push(TexUsage::default());
                self.shield_materials.insert(key, index);
                index
            };
        }
        // The blue warp's portal and ray (gWarpPortalDL, `DoorWarp1_DrawWarp`): combine 0xfc26a060 / 0x150c937f, two cycles,
        // `(TEXEL1 - TEXEL0) * LOD_FRACTION + TEXEL0` (two scrolls of the one I8 texture) then `(PRIM - ENV) * COMBINED + ENV`,
        // alpha `COMBINED * PRIM_ALPHA`, drawn translucent (Gfx_SetupDL_25Xlu). The texture is baked to the colour that light adds:
        // `lerp(ENV, PRIM, i) * i` with the actor's colours (`--obj-model object_warp1` sets them), one texture standing for both
        // scrolls. The runtime draws the tris additively and scales them by the warp's alpha (`room::set_additive`).
        let warp_portal = !flat && self.combine == (0xfc26_a060, 0x150c_937f) && self.env_set;
        if warp_portal {
            let prim_word = u32::from_be_bytes(self.prim);
            let key = (tex_id, prim_word, self.env);
            tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                existing
            } else {
                let mut texture = self.textures[tex_id as usize].clone();
                let pixels = decode_rgba(&texture, self.segs, None).expect("unbound warp portal texture");
                let env = self.env;
                texture.baked = Some(pixels.into_iter().map(|mut pixel| {
                    let i = i32::from(pixel[0]);
                    for channel in 0..3 {
                        let shift = 24 - channel * 8;
                        let p = ((prim_word >> shift) & 255) as i32;
                        let e = ((env >> shift) & 255) as i32;
                        pixel[channel] = ((e + (p - e) * i / 255) * i / 255).clamp(0, 255) as u8;
                    }
                    pixel[3] = 255;
                    pixel
                }).collect());
                let index = u8::try_from(self.textures.len()).expect("warp material capacity");
                self.textures.push(texture);
                self.usage.push(TexUsage::default());
                self.shield_materials.insert(key, index);
                index
            };
            flags = (flags & !3) | 1 | TRI_NO_SHADE | TRI_DOUBLE_SIDED;
        }
        // The goddess's aura (gGoldenGoddessAuraDL, `DemoEffect_DrawGodLgt`) and the light shower (gEnliveningLightDL, `DemoEffect_DrawLgtShower`): combine 0xfc272c60 / 0x350ce37f, two cycles,
        // `C = (TEXEL1 - PRIM) * PRIM_LOD_FRAC + TEXEL0` then `(PRIM - ENV) * C + ENV`, alpha `(TEXEL1 - 1) * PRIM_LOD_FRAC + TEXEL0`
        // then `* PRIM_ALPHA`, translucent (Gfx_SetupDL_25Xlu), the two tiles scrolled apart (segments 8 and 9). Baked as the warp's
        // light: the colour times its alpha from tile 1's texture standing for both tiles (the head's two tiles are one texture; the
        // tail's tile 0 is a 16x96 mask the PS1 cannot window), with the actor's colours (`--obj-model object_god_lgt` and `object_efc_lgt_shower` set them).
        // The Triforce (gTriforceDL, `DemoEffect_DrawTriforceSpot`) mixes its colour the same way with the primitive's alpha: baked
        // as light at full alpha (the runtime adds it; it is drawn opaque once whole). Its light column (gTriforceLightColumnDL) too, with the alpha
        // `(TEXEL1 - TEXEL0) * PRIM_LOD_FRAC + TEXEL0` times the vertices' (the column's opacity): baked as light, the texel standing
        // for both tiles.
        let triforce = self.combine == (0xfc27_7e60, 0x35fc_f778);
        // The light ring (gGoldenGoddessLightRingDL, `DemoEffect_DrawLightRing`, combine 0xfc271860 / 0x350cff7f) and the crystal light
        // (gCrystalLightDL, `DemoEffect_DrawCrystalLight`, 0xfc272c60 / 0x340c933f) mix their colour as the aura and take their alpha
        // from the texel times the primitive's (the runtime's tint): baked as the column's light.
        let column = self.combine == (0xfc27_2c60, 0x3510_937f) || self.combine == (0xfc27_1860, 0x350c_ff7f)
            || self.combine == (0xfc27_2c60, 0x340c_933f);
        let goddess_aura = self.goddess && !flat && (self.combine == (0xfc27_2c60, 0x350c_e37f) || triforce || column) && self.env_set;
        if goddess_aura {
            // A flame's shape is its tile 0 (gDecorativeFlameMaskTex, the alpha's main term); tile 1 is the flame scrolled through it.
            let src = if self.fire || self.mask_space { tex_id } else { self.tile1_texture().expect("aura tile 1 texture") };
            let prim_word = u32::from_be_bytes(self.prim);
            let lod = i32::from(self.primitive_lod);
            // The goddesses' aura (gGoldenGoddessAuraDL) mixes its two tiles: `(TEXEL1 - PRIM) * PRIM_LOD_FRAC + TEXEL0`, alpha
            // `(TEXEL1 - 1) * PRIM_LOD_FRAC + TEXEL0`. Tile 0 is the round glow whose edge is clear; tile 1 the light scrolled over it.
            // Each texel takes tile 0's at the same place (the scroll's offset left out); the others bake tile 1 as both.
            let aura = !triforce && !column && !self.fire && !self.mask_space;
            let mask = if aura { Some(tex_id) } else { None };
            // In tile 0's space (a flame, `mask_space`): tile 1's texels and the scale its shifts give each axis (shift 1..10
            // divides, 11..15 multiplies by 2^(16 - shift)), sampled at the scroll's first frame. A flame's tile 1
            // (gDecorativeFlameMaskTex) scrolls up through it every frame (`Gfx_TwoTexScroll`); its mean, baked before, left the
            // flame a smooth blob whose straight sides showed as vertical edges near the camera. One frame of it keeps the
            // flame's tongues and ragged edge, frozen.
            let tile1_over_mask = if self.mask_space || self.fire {
                let info = self.tile1_info();
                let p1 = decode_rgba(&info, self.segs, None).expect("unbound aura tile 1");
                let scale = |shift: u8| -> (usize, usize) {
                    match shift {
                        1..=10 => (1, 1 << shift),
                        11..=15 => (1 << (16 - shift), 1),
                        _ => (1, 1),
                    }
                };
                Some((p1, usize::from(info.width).max(1), usize::from(info.height).max(1), scale(self.t1.5), scale(self.t1.4)))
            } else {
                None
            };
            let key = (src, prim_word, self.env);
            tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                existing
            } else {
                let mut texture = self.textures[src as usize].clone();
                let pixels = decode_rgba(&texture, self.segs, None).expect("unbound aura texture");
                let (w, h) = (usize::from(texture.width).max(1), usize::from(texture.height).max(1));
                let tile0 = mask.filter(|&m| m != src).map(|m| {
                    let t0 = &self.textures[m as usize];
                    (decode_rgba(t0, self.segs, None).expect("unbound aura tile 0"), usize::from(t0.width).max(1), usize::from(t0.height).max(1))
                });
                let env = self.env;
                let fire = self.fire;
                texture.needs_alpha = true;
                // A flame's further scroll phases (`FIRE_PHASES`), pushed after its first.
                let mut phases: Vec<Vec<Rgba8>> = Vec::new();
                if fire {
                    // A flame is baked at twice tile 0's grid (its vertices map one shift finer, `read_vertex`), both tiles
                    // sampled bilinearly as the RDP filters them (tile 0 clamped, tile 1 wrapped), so a flame near the camera
                    // steps half as coarsely and its cut follows the filtered alpha.
                    let (p1, w1, h1) = match &tile1_over_mask {
                        Some((p1, w1, h1, _, _)) => (p1.clone(), *w1, *h1),
                        None => unreachable!("a flame samples tile 1"),
                    };
                    let count = if self.torch { crate::torch_scroll::PHASES } else { FIRE_PHASES };
                    let (w2, h2) = if self.torch { (w, h) } else { (w * 2, h * 2) };
                    let bilerp = |img: &[Rgba8], iw: usize, ih: usize, wrap: bool, x2: usize, y2: usize, dy: i32| -> i32 {
                        // Texel centres: (x2 + 0.5) / 2 - 0.5 in 1/4 texel units, less the tile's upper-left `dy` (quarter texels).
                        let (fx, fy) = if self.torch {
                            (x2 as i32 * 4, y2 as i32 * 4 - dy)
                        } else {
                            (x2 as i32 * 2 - 1, y2 as i32 * 2 - 1 - dy)
                        };
                        let (x0, y0) = (fx.div_euclid(4), fy.div_euclid(4));
                        let (ax, ay) = (fx.rem_euclid(4), fy.rem_euclid(4));
                        let at = |x: i32, y: i32| -> i32 {
                            let (x, y) = if wrap {
                                (x.rem_euclid(iw as i32) as usize, y.rem_euclid(ih as i32) as usize)
                            } else {
                                (x.clamp(0, iw as i32 - 1) as usize, y.clamp(0, ih as i32 - 1) as usize)
                            };
                            i32::from(img[y * iw + x][3])
                        };
                        let top = at(x0, y0) * (4 - ax) + at(x0 + 1, y0) * ax;
                        let bot = at(x0, y0 + 1) * (4 - ax) + at(x0 + 1, y0 + 1) * ax;
                        (top * (4 - ay) + bot * ay + 8) / 16
                    };
                    for k in 0..count {
                    // Tile 1's scroll (Gfx_TwoTexScroll's `(10 * i - 20 * frames) % 512` quarter texels, wrapping its 128 rows)
                    // at phase k: the runtime picks each flame's phase from the same formula.
                    let dy = (k * 512 / count) as i32;
                    let mut baked = Vec::with_capacity(w2 * h2);
                    for y2 in 0..h2 {
                        for x2 in 0..w2 {
                            let t0 = bilerp(&pixels, w, h, false, x2, y2, 0);
                            let t1 = bilerp(&p1, w1, h1, true, x2, y2, dy);
                            let alpha = (t0 + (t1 - 255) * lod / 255).clamp(0, 255);
                            let mut pixel = [0u8; 4];
                            for channel in 0..3 {
                                let shift = 24 - channel * 8;
                                let p = ((prim_word >> shift) & 255) as i32;
                                let e = ((env >> shift) & 255) as i32;
                                let c = (t0 + (t1 - p) * lod / 255).clamp(0, 255);
                                let light = e + (p - e) * c / 255;
                                // Three bands. The solid band (STP clear: opaque inside the translucent tri) draws the original's
                                // own `C * A + B * (1 - A)` over the backdrop B; the half band the colour that gives it at the half
                                // blend (`2A * C + (1 - 2A) * B`, A capped at half so the red keeps); the faint band is cut.
                                let solid = (light * alpha + FLAME_BACKDROP * (255 - alpha)) / 255;
                                let half = alpha.min(128);
                                let blended = (2 * half * light / 255 + (255 - 2 * half) * FLAME_BACKDROP / 255).clamp(0, 255);
                                pixel[channel] = if alpha >= FLAME_SOLID { solid } else { blended }.clamp(0, 255) as u8;
                            }
                            // 254: solid; 253: blended (STP set), both without mip levels.
                            pixel[3] = if alpha < FLAME_CUT { 0 } else if alpha >= FLAME_SOLID { 254 } else { 253 };
                            baked.push(pixel);
                        }
                    }
                    phases.push(baked);
                    }
                    texture.width = w2 as u16;
                    texture.height = h2 as u16;
                    texture.baked = Some(phases.remove(0));
                } else {
                // Din's fireball uses a fixed matte plus a moving 32-row flame.
                // Preserve the matte in every phase instead of translating the entire billboard.
                let bake = |phase: usize| pixels.iter().copied().enumerate().map(|(i, mut pixel)| {
                    let t = i32::from(pixel[0]);
                    let (t0, t0a) = match &tile0 {
                        Some((p0, w0, h0)) => {
                            let q = p0[(i / w) * h0 / h * w0 + (i % w) * w0 / w];
                            (i32::from(q[0]), i32::from(q[3]))
                        }
                        None => (t, t),
                    };
                    // A flame and the fireball: tile 1 where its shifts map this texel of tile 0 (wrapped).
                    let t1 = if let Some((p1, w1, h1, (sm, sd), (tm, td))) = &tile1_over_mask {
                        let (x, y) = ((i % w) * sm / sd % w1, (i / w) * tm / td % h1);
                        let row = (y + phase * h1 / FIRE_PHASES) % h1;
                        i32::from(p1[row * w1 + x][0])
                    } else {
                        t
                    };
                    let alpha = if triforce { 255 } else if column { t } else { (t0a + (t1 - 255) * lod / 255).clamp(0, 255) };
                    for channel in 0..3 {
                        let shift = 24 - channel * 8;
                        let p = ((prim_word >> shift) & 255) as i32;
                        let e = ((env >> shift) & 255) as i32;
                        let c = (t0 + (t1 - p) * lod / 255).clamp(0, 255);
                        let light = e + (p - e) * c / 255;
                        // Light under 1/16 adds nothing the eye sees but the PS1's 5-bit colour and its dither leave a trace of it:
                        // the aura's polygons showed their edges.
                        let added = (light * alpha / 255).clamp(0, 255);
                        // A flame is drawn half over what is behind; the original lays it on at its alpha (`C * A + B * (1 - A)`).
                        // The colour that gives that over the backdrop `FLAME_BACKDROP` (B): `2A * C + (1 - 2A) * B`,
                        // so the flame's edge thins into the sky as its alpha falls instead of ending on a hard step. Over half its
                        // alpha the colour stays the flame's own: more would clip its red and turn the core green-white.
                        let half = alpha.min(128);
                        let flame = (2 * half * light / 255 + (255 - 2 * half) * FLAME_BACKDROP / 255).clamp(0, 255);
                        pixel[channel] = if fire { flame } else if added < 16 { 0 } else { added } as u8;
                    }
                    // 253: blended (STP set; a texel left opaque drew its dark light over the sky, the aura's polygons showing),
                    // no mip levels. A flame's texel under FLAME_CUT is cut (an opaque core, tried, drew the mask's square
                    // texels as panels over the horse).
                    pixel[3] = if fire && alpha < FLAME_CUT { 0 } else { 253 };
                    pixel
                }).collect();
                texture.baked = Some(bake(0));
                if self.mask_space {
                    phases.extend((1..FIRE_PHASES).map(bake));
                }
                }
                let index = u8::try_from(self.textures.len()).expect("aura material capacity");
                let later: Vec<_> = phases.into_iter().map(|baked| TexInfo { baked: Some(baked), ..texture.clone() }).collect();
                for t in core::iter::once(texture).chain(later) {
                    self.textures.push(t);
                    self.usage.push(TexUsage::default());
                }
                self.shield_materials.insert(key, index);
                index
            };
            // The Triforce too: the runtime adds it as light, which over the creation's dark sky draws it as the opaque whole it
            // becomes, and lets it fade in see-through as the original's primitive alpha rises.
            flags = (flags & !3) | 1 | TRI_NO_SHADE | TRI_DOUBLE_SIDED;
            if self.fire {
                flags |= TRI_CUTOUT;
            }
        }
        // Demo_Effect's light (gEffFlash1DL of gameplay_keep, `DemoEffect_DrawLightEffect`): combine 0xfc171660 / 0x35fcff78, two
        // cycles, `C = (TEXEL0 - PRIM) * PRIM_LOD_FRAC + TEXEL0` then `(PRIM - ENV) * C + ENV`, alpha `TEXEL0 * PRIM_ALPHA`, translucent
        // (Gfx_SetupDL_25Xlu). Baked as the aura's light: the colour times the texel's alpha, with the actor's colours.
        // Demo_Kankyo's rain (object_efc_star_field's DL_000080, `DemoKankyo_DrawRain`): `(PRIM - ENV) * TEXEL0 + ENV`, alpha
        // `TEXEL0 * PRIM_ALPHA`, both cycles: the light's bake at primitive LOD 0.
        let rain = self.combine == (0xfc30_9661, 0x552e_ff7f);
        let effect_flash = self.goddess && !flat && (self.combine == (0xfc17_1660, 0x35fc_ff78) || rain) && self.env_set;
        if effect_flash {
            let prim_word = u32::from_be_bytes(self.prim);
            let lod = i32::from(self.primitive_lod);
            let key = (tex_id, prim_word, self.env);
            tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                existing
            } else {
                let mut texture = self.textures[tex_id as usize].clone();
                let pixels = decode_rgba(&texture, self.segs, None).expect("unbound flash texture");
                let env = self.env;
                texture.baked = Some(pixels.into_iter().map(|mut pixel| {
                    let t = i32::from(pixel[0]);
                    for channel in 0..3 {
                        let shift = 24 - channel * 8;
                        let p = ((prim_word >> shift) & 255) as i32;
                        let e = ((env >> shift) & 255) as i32;
                        let c = (t + (t - p) * lod / 255).clamp(0, 255);
                        let added = ((e + (p - e) * c / 255) * t / 255).clamp(0, 255);
                        // The flash's faint outer texels: the original blends them at their alpha (the texel), so under about a
                        // fifth they leave the backdrop nearly as it was; added, they drew the quads' straight borders over the
                        // bright tree (Part9's green light) and the sky (Din's blue orb read as a soft square). Cut, with any
                        // light under 1/16; the rain keeps its faint streak tails.
                        pixel[channel] = if !rain && (added < 16 || t < FLASH_CUT) { 0 } else { added } as u8;
                    }
                    // Blended light (STP set), no mip levels, as the aura's.
                    pixel[3] = 253;
                    pixel
                }).collect());
                let index = u8::try_from(self.textures.len()).expect("flash material capacity");
                self.textures.push(texture);
                self.usage.push(TexUsage::default());
                self.shield_materials.insert(key, index);
                index
            };
            flags = (flags & !3) | 1 | TRI_NO_SHADE | TRI_DOUBLE_SIDED;
        }
        // Any other two-cycle material whose second cycle is `(PRIM - ENV) * COMBINED + ENV` and whose first cycle reads only
        // texels and constants (no SHADE): the heart container and its border (gGiHeartContainerDL, gGiHeartBorderDL,
        // `GetItem_DrawHeartContainer`). The colour is a function of the texel alone, so it is baked into the texture:
        // `lerp(ENV, PRIM, C1(texel))` per channel, TEXEL1 read as TEXEL0 (both tiles load the one texture), and the tri drawn
        // with a neutral prim. The texel alpha and the translucent pass are left as they were.
        let mut env_lerp = false;
        if !flat && !self.treasure_light && !(warp_portal || goddess_aura || effect_flash || sword_blade) && self.env_set && combine_second_cycle_env_lerp(self.combine.0, self.combine.1) {
            let prim_word = u32::from_be_bytes(self.prim);
            let (w0, w1, lod, env) = (self.combine.0, self.combine.1, self.primitive_lod, self.env);
            let probe = [128u8, 128, 128, 255];
            if combine_cycle1_colour(w0, w1, probe, self.prim, env, lod).is_some() {
                let key = (tex_id, prim_word ^ w0.rotate_left(7) ^ w1, env);
                tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                    existing
                } else {
                    let mut texture = self.textures[tex_id as usize].clone();
                    let pixels = decode_rgba(&texture, self.segs, None).expect("unbound env-lerp texture");
                    let prim = self.prim;
                    let opaque_texels = combine_alpha_ignores_texels(w0, w1);
                    texture.baked = Some(pixels.into_iter().map(|mut pixel| {
                        let c = combine_cycle1_colour(w0, w1, pixel, prim, env, lod).expect("cycle 1 checked above");
                        for channel in 0..3 {
                            let p = i32::from(prim[channel]);
                            let e = ((env >> (24 - channel * 8)) & 255) as i32;
                            pixel[channel] = (e + (p - e) * i32::from(c[channel]) / 255).clamp(0, 255) as u8;
                        }
                        // A combiner alpha that reads no texel leaves the texel's own alpha (an I texture's intensity) out of it:
                        // opaque, 254 so the cook builds no mip levels for it (the Emerald's and the sword's bakes do the same).
                        if opaque_texels { pixel[3] = 254; }
                        pixel
                    }).collect());
                    if std::env::var_os("OOT_XLU_DEBUG").is_some() || std::env::var_os("OOT_ENV_LERP_DEBUG").is_some() {
                        eprintln!("env-lerp bake: tex {} combine {:08x}/{:08x} prim {:08x} env {:08x}", tex_id, w0, w1, prim_word, env);
                    }
                    let index = u8::try_from(self.textures.len()).expect("env-lerp material capacity");
                    self.textures.push(texture);
                    self.usage.push(TexUsage::default());
                    self.shield_materials.insert(key, index);
                    index
                };
                env_lerp = true;
                self.env_lerps = true;
            }
        }
        // The token's flame (combine 0xfc171c60 / 0x35fd6578): `C = (TEXEL0 - PRIM) * PRIM_LOD_FRAC + TEXEL1` then `(PRIM - ENV) * C +
        // ENV`, alpha `(TEXEL0 - 1) * PRIM_LOD_FRAC + TEXEL1`, translucent. Both are one function of the two texels, so the runtime
        // mixes the tiles' indices as the noise scrolls and the palette is that function: the colour times its alpha, drawn added.
        let token_flame = self.token && !flat && self.combine == (0xfc17_1c60, 0x35fd_6578);
        if token_flame {
            let shape = self.tile1_info();
            self.token_flame = Some([self.textures[self.cur_tex as usize].clone(), shape.clone()]);
            let key = (tex_id, u32::from_be_bytes(self.prim), self.env);
            tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                existing
            } else {
                let index = u8::try_from(self.textures.len()).expect("token material capacity");
                self.textures.push(shape);
                self.usage.push(TexUsage::default());
                self.shield_materials.insert(key, index);
                index
            };
            flags = (flags & !3) | 1 | TRI_NO_SHADE | TRI_DOUBLE_SIDED;
        }
        // Its eyes (combine 0xfc30fe04 / 0x5f0ef3ff): `((PRIM - ENV) * TEXEL0 + ENV) * SHADE`, alpha TEXEL0, translucent over the
        // skull. The PS1 blends at a half: texels over three quarters draw solid, under a quarter are clear.
        let token_eyes = self.token && !flat && self.combine == (0xfc30_fe04, 0x5f0e_f3ff);
        if token_eyes {
            let key = (tex_id, u32::from_be_bytes(self.prim), self.env);
            tex_id = if let Some(&existing) = self.shield_materials.get(&key) {
                existing
            } else {
                let mut texture = self.textures[tex_id as usize].clone();
                let pixels = decode_rgba(&texture, self.segs, None).expect("unbound token eye texture");
                let (prim, env) = (self.prim, self.env.to_be_bytes());
                texture.baked = Some(pixels.into_iter().map(|pixel| {
                    let t = i32::from(pixel[0]);
                    let mut out = [0, 0, 0, match t { 0..=63 => 0, 64..=191 => 200, _ => 254 }];
                    for channel in 0..3 {
                        let (p, e) = (i32::from(prim[channel]), i32::from(env[channel]));
                        out[channel] = (e + (p - e) * t / 255) as u8;
                    }
                    out
                }).collect());
                texture.needs_alpha = true;
                let index = u8::try_from(self.textures.len()).expect("token material capacity");
                self.textures.push(texture);
                self.usage.push(TexUsage::default());
                self.shield_materials.insert(key, index);
                index
            };
            flags = (flags & !3) | 1;
        }
        let warp_portal = warp_portal || goddess_aura || effect_flash || token_flame || token_eyes;
        // A textured tri takes the prim colour only when its combiner multiplies by it
        // (`TEXEL0 * PRIMITIVE`); a stale SETPRIMCOLOR (black shadow blobs drawn
        // earlier in the list, a decal's tint) must not darken the next surface.
        // Black prim then draws black, as on the N64. A combiner that reads only the
        // prim ALPHA modulates by that grey. Flat tris use the prim as their colour.
        let mut prim = if self.treasure_light || self.combine_class == 4 || (!flat && self.combine_prim == 0) {
            [255, 255, 255]
        } else if !flat && self.combine_prim == 2 {
            [self.prim[3]; 3]
        } else {
            [self.prim[0], self.prim[1], self.prim[2]]
        };
        if let (Some(env), false) = (self.object_env, flat) {
            if combine_env_colour(self.combine.0, self.combine.1) {
                prim = [0, 1, 2].map(|k| (u16::from(prim[k]) * u16::from(env[k]) / 255) as u8);
            }
        }
        if ((self.shield_linear_uv || lerp_shade) && flags & TRI_FLAT_COLOR == 0) || sword_blade || warp_portal || shade_lerp || env_lerp { prim = [255; 3]; }
        // Translucent tris carry the combiner's constant alpha (prim/env alpha, 39% for
        // the Kokiri water) which the PS1 cannot blend at: its Average mode is a fixed
        // 50%. Closest per material: below 50% scale the colour by 2 alpha (the front
        // keeps its N64 weight, the back is a little dark); from 85% draw opaque.
        // The one exception is a black I or IA texture whose alpha is a ramp read from the texel (below).
        if !self.treasure_light && !xlu_layers && !warp_portal && !jewel_xlu && flags & 3 == 1 && std::env::var_os("OOT_NO_XLU_ALPHA").is_none() {
            // `None`: the alpha comes from the vertices (SHADE alpha), which the cook does
            // not model, so the tri keeps the plain 50% blend.
            let a = self.combiner_alpha().unwrap_or(0.5);
            *self.xlu_stats.entry((a * 100.0).round() as u32).or_insert(0) += 1;
            if std::env::var_os("OOT_XLU_DEBUG").is_some() && a < 0.5 {
                let v = self.cur.verts[la as usize];
                eprintln!("xlu {:.0}% tri at ({}, {}, {}) tex {}", a * 100.0, v.x, v.y, v.z, tex_id);
            }
            if a >= 0.85 {
                // An IA or I texture of intensity 0 whose own alpha is a ramp (the soft black shade volumes of the
                // Deku Tree mouth) takes its alpha from the texel, which `combiner_alpha` takes as 1: drawn opaque it
                // is a hard black solid. Hand it to `bake_decals` as a black decal (the ramp goes into the CLUT).
                if self.combiner_alpha_uses_texel() && self.black_alpha_ramp(tex_id as usize) {
                    if std::env::var_os("OOT_XLU_DEBUG").is_some() {
                        eprintln!("black alpha ramp decal: tex {}", tex_id);
                    }
                    flags = (flags & !3) | 2;
                    prim = [0, 0, 0];
                } else {
                    // The texel's own alpha ramp (or its 1-bit holes) is the blend: draw the tri opaque here and let
                    // `bake_soft_alpha` cut the holes and blend the partial texels (the Death Mountain cloud ring,
                    // the Deku Tree's light shafts). Taken as 1, the texel alpha made every texel solid.
                    // Rooms, and the object models checked against the N64 (`texel_alpha_object`): any other model
                    // extracted outside a scene keeps its opaque treatment until it is (the warp portal, heart container
                    // and door models read texel alpha too).
                    if self.texel_alpha_bake() && self.combiner_alpha_uses_texel() && std::env::var_os("OOT_NO_TEXEL_XLU").is_none() {
                        let scale = self.texel_alpha_xlu.entry(tex_id as usize).or_insert(a);
                        *scale = scale.min(a);
                    }
                    flags &= !3;
                }
            } else if self.texel_alpha_bake() && self.combiner_alpha_uses_texel() && std::env::var_os("OOT_NO_TEXEL_XLU").is_none() {
                // The same texel-times-constant blend under 0.85 (the Deku Tree's wall webs at 0.80, Kokiri's 0.66 and
                // 0.75 cards): left XLU here the texel alpha was cut at 128 and the rest drawn at a flat 50%, and a
                // texture whose other tris sit at 0.90 lost its bake (`bake_soft_alpha` skips a texture any XLU tri
                // uses), so those tris drew opaque. One rule: every texel-alpha translucent surface takes the bake,
                // its texel alpha scaled by the smallest constant it is drawn with.
                let scale = self.texel_alpha_xlu.entry(tex_id as usize).or_insert(a);
                *scale = scale.min(a);
                flags &= !3;
            } else if a < 0.5 {
                let k = 2.0 * a;
                for c in &mut prim {
                    *c = (*c as f64 * k).round() as u8;
                }
            }
        }
        if !flat {
            self.record_usage(tex_id as usize, [la, lb, lc]);
        }
        self.cur.tris.push(RawTri {
            v: [la, lb, lc],
            tex_id,
            flags,
            prim,
            bad: false,
        });
    }

    /// Gohma's lair floor (`ydan_boss_room_1`, XLU list): an IA8 light pattern of intensity 1 drawn twice over itself
    /// with scrolling tiles, combiner `(TEXEL1 - TEXEL0) * ENV_ALPHA + TEXEL0` then `COMBINED * SHADE`, alpha
    /// `(TEXEL1 - TEXEL0) * ENV + TEXEL0` then `COMBINED * PRIMITIVE` (prim alpha 0x7F), blended
    /// `CLR_IN * A_IN + CLR_MEM * (1 - A_IN)`: the floor shows through by one minus half the texel alpha. Composited
    /// opaque (the composite's alpha is 1) the pattern covered the floor in white.
    ///
    /// The PS1 blends at a fixed half. Each layer texel of alpha `a` (texel alpha times the combiner's constant) is
    /// baked to the colour `f` that half blend must draw so that `(back + f) / 2` is the N64's `a c + (1 - a) back`
    /// where the back is the soft-alpha reference `g`: `f = 2 a c + (1 - 2 a) g` (from a = 0.5 up,
    /// `2 a c - (2 a - 1) g`), as [`Self::bake_soft_alpha`] does for one texture. `f` is linear in `a`, so the
    /// runtime's env-128 average of two baked layers is the bake of the averaged alpha (exact where `c` is one
    /// colour, as here). The shade still multiplies the texel, as the combiner's second cycle does.
    ///
    /// Applies to I and IA layers only (their alpha is the texel's own); false leaves the tri to the other rules.
    fn bake_xlu_layers(&mut self) -> bool {
        if self.scene.is_empty() || self.cur_tex == NO_TEX || self.t1.6 == 0 || !self.combiner_alpha_uses_texel() {
            return false;
        }
        let Some(a) = self.combiner_alpha() else { return false };
        if a >= 0.85 {
            return false;
        }
        let src0 = self.cur_tex;
        let Some(src1) = (if self.t1.6 == self.textures[src0 as usize].timg_addr { Some(src0) } else { self.tile1_texture() }) else {
            return false;
        };
        if [src0, src1].iter().any(|&i| !matches!(self.textures[i as usize].fmt, FMT_I | FMT_IA)) {
            return false;
        }
        let g = self.soft_alpha_reference;
        for i in [src0, src1] {
            if !self.xlu_layers.insert(i) {
                continue;
            }
            let tex = self.textures[i as usize].clone();
            let Some(texels) = decode_rgba(&tex, self.segs, None) else { return false };
            let baked = texels
                .iter()
                .map(|p| {
                    let t = p[3] as f64 / 255.0 * a;
                    let mut out = [0u8, 0, 0, 255];
                    for k in 0..3 {
                        let c = p[k] as f64;
                        let v = if t < 0.5 { 2.0 * t * c + (1.0 - 2.0 * t) * g[k] } else { 2.0 * t * c - (2.0 * t - 1.0) * g[k] };
                        out[k] = v.clamp(0.0, 255.0).round() as u8;
                    }
                    out
                })
                .collect();
            self.textures[i as usize].baked = Some(baked);
            self.textures[i as usize].no_prefilter = true;
            if std::env::var_os("OOT_XLU_DEBUG").is_some() {
                eprintln!("xlu composite layer: texture {i} ({}x{} fmt {}), alpha x{a:.2}", tex.width, tex.height, tex.fmt);
            }
        }
        *self.xlu_stats.entry((a * 100.0).round() as u32).or_insert(0) += 1;
        true
    }

    /// Whether a texel-alpha translucent tri takes the soft-alpha bake: every room, and an object model cooked with `--texel-alpha`.
    fn texel_alpha_bake(&self) -> bool {
        !self.scene.is_empty() || self.texel_alpha_object
    }

    /// True when a cycle of the alpha combiner reads TEXEL0 or TEXEL1 alpha (selector 1 or 2 in any of A, B, C, D),
    /// so the tri's blend alpha is the texture's own alpha ramp and not a PRIMITIVE or ENVIRONMENT constant.
    fn combiner_alpha_uses_texel(&self) -> bool {
        alpha_combiner_reads_texel(self.combine)
    }

    /// True for an I or IA texture whose intensity is 0 everywhere and whose alpha is a ramp (some texels
    /// neither transparent nor opaque).
    fn black_alpha_ramp(&self, tex_id: usize) -> bool {
        let Some(tex) = self.textures.get(tex_id) else { return false };
        if !matches!(tex.fmt, FMT_I | FMT_IA) || tex.baked.is_some() {
            return false;
        }
        let Some(texels) = decode_rgba(tex, self.segs, None) else { return false };
        is_black_alpha_ramp(&texels)
    }

    /// The alpha the combiner outputs for the current state, with the texel and vertex
    /// alphas taken as 1 (the texture's own alpha ramp is baked into the texture) and
    /// PRIMITIVE / ENVIRONMENT alpha as set: `(A - B) * C + D` per cycle, the second
    /// cycle only when its words differ from the first (a one-cycle list repeats them).
    fn combiner_alpha(&self) -> Option<f64> {
        let (w0, w1) = self.combine;
        let prim = self.prim[3] as f64 / 255.0;
        let env = (self.env & 0xFF) as f64 / 255.0;
        let abd = |m: u32, combined: f64| match m {
            0 => combined,
            3 => prim,
            5 => env,
            6 => 1.0,
            7 => 0.0,
            _ => 1.0, // texel / shade alpha
        };
        let c = |m: u32, combined: f64| match m {
            3 => prim,
            5 => env,
            7 => 0.0,
            0 | 6 => 0.0, // LOD fractions
            _ => {
                let _ = combined;
                1.0
            }
        };
        let cyc0 = (
            (w0 >> 12) & 7,
            (w1 >> 12) & 7,
            (w0 >> 9) & 7,
            (w1 >> 9) & 7,
        );
        let cyc1 = ((w1 >> 21) & 7, (w1 >> 3) & 7, (w1 >> 18) & 7, w1 & 7);
        let eval = |f: (u32, u32, u32, u32), comb: f64| (abd(f.0, comb) - abd(f.1, comb)) * c(f.2, comb) + abd(f.3, comb);
        let shade = |f: (u32, u32, u32, u32)| f.0 == 4 || f.1 == 4 || f.2 == 4 || f.3 == 4;
        let a0 = eval(cyc0, 1.0);
        let (a, vertex) = if cyc0 == cyc1 { (a0, shade(cyc0)) } else { (eval(cyc1, a0), shade(cyc0) || shade(cyc1)) };
        if vertex {
            None
        } else {
            Some(a.clamp(0.0, 1.0))
        }
    }

    /// Accumulate the RDP state + surface stats of one textured tri into the
    /// texture's [`TexUsage`].
    fn record_usage(&mut self, tex_id: usize, v: [u32; 3]) {
        let p: Vec<[f64; 3]> = v
            .iter()
            .map(|&i| {
                let vt = self.cur.verts[i as usize];
                [vt.x as f64, vt.y as f64, vt.z as f64]
            })
            .collect();
        let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
        let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let twice_area = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let area_world = twice_area * 0.5;
        let ny = if twice_area > 0.0 { (n[1] / twice_area).abs() } else { 0.0 };
        let t: Vec<(f64, f64)> = v
            .iter()
            .map(|&i| {
                let (s, tt) = self.cur.uv_tex[i as usize];
                (s as f64, tt as f64)
            })
            .collect();
        let area_texel =
            ((t[1].0 - t[0].0) * (t[2].1 - t[0].1) - (t[2].0 - t[0].0) * (t[1].1 - t[0].1)).abs()
                * 0.5;
        let Some(u) = self.usage.get_mut(tex_id) else {
            return;
        };
        u.tris += 1;
        push_unique(&mut u.combines, self.combine);
        push_unique(&mut u.othermodes, self.othermode_l);
        push_unique(&mut u.prims, u32::from_be_bytes(self.prim));
        push_unique(&mut u.envs, self.env);
        u.area_world += area_world;
        u.area_floor += area_world * ny;
        u.area_texel += area_texel;
    }

    fn set_render_mode(&mut self, w1: u32) {
        let zmode = (w1 >> 10) & 0x3;
        let force_bl = (w1 >> 14) & 1;
        self.render_mode = if zmode == 3 {
            2 // DEC
        } else if zmode == 2 || force_bl == 1 {
            1 // XLU
        } else {
            0 // OPA
        };
    }

    fn op_settile(&mut self, w0: u32, w1: u32) {
        let tile=((w1>>24)&7) as usize;
        if tile < 2 { self.blend_tiles[tile]=[w0,w1]; }
        if (w1 >> 24) & 0x7 == 1 {
            // Tile 1 (the two-texture blend's TEXEL1): record its wrap + shifts so
            // the bake can check it maps like tile 0.
            self.t1 = (
                ((w0 >> 21) & 0x7) as u8,
                ((w0 >> 19) & 0x3) as u8,
                ((w1 >> 18) & 0x3) as u8,
                ((w1 >> 8) & 0x3) as u8,
                ((w1 >> 10) & 0xF) as u8,
                (w1 & 0xF) as u8,
                self.timg_addr,
            );
            return;
        }
        if (w1 >> 24) & 0x7 != 0 {
            return; // render tile (0) only
        }
        self.t0_fmt = ((w0 >> 21) & 0x7) as u8;
        self.t0_siz = ((w0 >> 19) & 0x3) as u8;
        self.t0_cmt = ((w1 >> 18) & 0x3) as u8;
        self.t0_shiftt = ((w1 >> 10) & 0xF) as u8;
        self.t0_cms = ((w1 >> 8) & 0x3) as u8;
        self.t0_shifts = (w1 & 0xF) as u8;
    }

    fn op_settilesize(&mut self, w0: u32, w1: u32) {
        let tile=((w1>>24)&7) as usize;
        if tile < 2 { self.blend_rects[tile]=[w0,w1]; }
        if (w1 >> 24) & 0x7 <= 1 {
            self.tile_scroll[((w1 >> 24) & 1) as usize] = None;
        }
        if (w1 >> 24) & 0x7 == 1 {
            self.t1_size = (w0 & 0x00FF_FFFF, w1 & 0x00FF_FFFF);
            return;
        }
        if (w1 >> 24) & 0x7 != 0 {
            return;
        }
        let uls = (w0 >> 12) & 0xFFF;
        let ult = w0 & 0xFFF;
        let lrs = (w1 >> 12) & 0xFFF;
        let lrt = w1 & 0xFFF;
        let width = ((lrs >> 2).wrapping_sub(uls >> 2) + 1) as u16;
        let height = ((lrt >> 2).wrapping_sub(ult >> 2) + 1) as u16;
        let key = (self.timg_addr, width, height);
        let id = if let Some(&id) = self.tex_dedup.get(&key) {
            id
        } else {
            let id = self.textures.len() as u8;
            self.textures.push(TexInfo {
                timg_addr: self.timg_addr,
                fmt: self.t0_fmt,
                siz: self.t0_siz,
                width,
                height,
                tlut_addr: self.tlut_addr,
                wrap_s: self.t0_cms,
                wrap_t: self.t0_cmt,
                needs_alpha: false,
            no_prefilter: false,
                baked: None,
            });
            self.usage.push(TexUsage::default());
            self.tex_dedup.insert(key, id);
            id
        };
        self.cur_tex = id;
    }

    fn op_loadtlut(&mut self) {
        self.tlut_addr = self.timg_addr;
        // Retroactively bind CI textures created before their TLUT was loaded.
        for tex in &mut self.textures {
            if tex.fmt == FMT_CI && tex.tlut_addr == 0 {
                tex.tlut_addr = self.tlut_addr;
            }
        }
    }

    // ── Finalise ───────────────────────────────────────────────────────────

    /// Bake the alpha blend of N64 decals (`ZMODE_DEC | FORCE_BL`, blend
    /// `CLR_IN * A_IN + CLR_MEM * (1 - A_IN)`) into their textures, for the PS1's
    /// fixed blends. The decal's alpha comes from its I/IA texture (times the prim
    /// alpha when the combiner's alpha C input is PRIMITIVE) and its colour is the
    /// texel intensity times the prim colour (the runtime applies the shade). Per
    /// texel, with `a` the alpha, `c` the colour and `g` the ground colour the room's
    /// floor textures average to:
    ///
    /// * bright decals use the half blend `(back + front) / 2` with
    ///   `front = 2 a c + (1 - 2 a) g`: exact where the ground is `g`, and the
    ///   feathered edge falls to `g` (invisible) as `a` -> 0;
    /// * black ones (prim under 64) use `back - front` with `front = a g`, which is
    ///   `back (1 - a)` where the ground's luma is `g` (grey, so no hue shift).
    ///
    /// Textures all of whose decal tris share one prim are baked in place; their
    /// tris become mode 3 (`TRI_MODE_DECB`, plus `TRI_DECAL_SUB` for the second kind)
    /// with a white prim. Others (RGBA/CI decals) keep the 1-bit mask.
    pub fn bake_decals(&mut self) {
        use std::collections::BTreeSet;
        let n = self.textures.len();
        // Tris per texture: decal ones (mode 2, textured) and the rest.
        let mut decal_prims: Vec<BTreeSet<[u8; 3]>> = vec![BTreeSet::new(); n];
        let mut other = vec![false; n];
        for chunk in &self.chunks {
            for t in &chunk.tris {
                let i = t.tex_id as usize;
                if i >= n || t.flags & TRI_FLAT_COLOR != 0 {
                    continue;
                }
                if t.flags & 0x3 == 2 {
                    decal_prims[i].insert(t.prim);
                } else {
                    other[i] = true;
                }
            }
        }
        // Ground colour: the floor textures' mean, weighted by their floor area.
        let (mut sum, mut wsum) = ([0f64; 3], 0f64);
        for i in 0..n {
            let w = self.usage.get(i).map_or(0.0, |u| u.area_floor);
            if w <= 0.0 || !decal_prims[i].is_empty() {
                continue;
            }
            let Some(px) = decode_rgba(&self.textures[i], self.segs, None) else { continue };
            let (mut m, mut c) = ([0f64; 3], 0f64);
            for p in px.iter().filter(|p| p[3] >= 128) {
                for k in 0..3 {
                    m[k] += p[k] as f64;
                }
                c += 1.0;
            }
            if c > 0.0 {
                for k in 0..3 {
                    sum[k] += m[k] / c * w;
                }
                wsum += w;
            }
        }
        if wsum <= 0.0 {
            return;
        }
        let ground = [sum[0] / wsum, sum[1] / wsum, sum[2] / wsum];
        // Black decals subtract a grey (no hue shift): a multiple of the ground's luma.
        // The floor mean is dark (the forest ground in shade); shadows fall on the
        // brighter lit surfaces, so the reference is 1.6x the floor luma.
        let ground_luma = (1.6 * (0.299 * ground[0] + 0.587 * ground[1] + 0.114 * ground[2])).min(255.0);
        eprintln!("decals: ground mean ({:.0},{:.0},{:.0}), subtract reference {:.0}", ground[0], ground[1], ground[2], ground_luma);
        for i in 0..n {
            let tex = self.textures[i].clone();
            if other[i] || decal_prims[i].is_empty() || !matches!(tex.fmt, FMT_I | FMT_IA) || tex.baked.is_some() {
                continue;
            }
            let Some(usage) = self.usage.get(i) else { continue };
            let Some(texels) = decode_rgba(&tex, self.segs, None) else { continue };
            // One prim, or a texture whose intensity is zero everywhere (a black
            // shadow blob: the colour is black whatever the prim says).
            let prim = if decal_prims[i].len() == 1 {
                *decal_prims[i].iter().next().unwrap()
            } else if texels.iter().all(|p| p[0] == 0) {
                [0, 0, 0]
            } else {
                continue;
            };
            let prim_a = usage.prims.first().map_or(255, |p| (p & 0xFF) as u8) as f64 / 255.0;
            // Alpha C input PRIMITIVE (3) in either cycle: the prim alpha scales it.
            let alpha_prim = usage.combines.first().map_or(false, |&(w0, w1)| {
                (w0 >> 9) & 7 == 3 || (w1 >> 18) & 7 == 3
            });
            let subtract = prim.iter().max().copied().unwrap_or(0) < 64;
            let baked: Vec<[u8; 4]> = texels
                .iter()
                .map(|p| {
                    let inten = p[0] as f64 / 255.0;
                    let a = p[3] as f64 / 255.0 * if alpha_prim { prim_a } else { 1.0 };
                    if a < 1.0 / 32.0 {
                        return [0, 0, 0, 0];
                    }
                    let mut out = [0u8, 0, 0, 255];
                    for k in 0..3 {
                        let c = inten * prim[k] as f64;
                        let v = if subtract { a * ground_luma } else { 2.0 * a * c + (1.0 - 2.0 * a) * ground[k] };
                        out[k] = v.clamp(0.0, 255.0).round() as u8;
                    }
                    out
                })
                .collect();
            self.textures[i].baked = Some(baked);
            self.textures[i].needs_alpha = true;
            self.textures[i].no_prefilter = true;
            let kind = if subtract { TRI_MODE_DECB | TRI_DECAL_SUB } else { TRI_MODE_DECB };
            for chunk in &mut self.chunks {
                for t in &mut chunk.tris {
                    if t.tex_id as usize == i && t.flags & TRI_FLAT_COLOR == 0 && t.flags & 0x3 == 2 {
                        t.flags = (t.flags & !0x3) | kind;
                        t.prim = [255, 255, 255];
                    }
                }
            }
        }
    }

    /// Mark textures that need a transparent (0x0000) entry: those used by any
    /// XLU/DEC triangle, or CI textures whose TLUT contains an alpha-0 colour.
    /// Soft-alpha foliage. The N64 blends a cut-out's edge by its texel alpha
    /// (`CVG_X_ALPHA`); the cook used to keep a texel from alpha 128 up and drop the
    /// rest, so tufts and leaves came out thinner and harder. For an I / IA / RGBA
    /// cut-out texture with a real alpha ramp (more than a tenth of its texels
    /// partial) that only opaque tris draw, bake the ramp for the PS1 Average blend
    /// (a semi-transparent tri blends only the texels whose STP bit is set):
    /// * alpha under 0.15: transparent;
    /// * from 0.85: opaque, STP clear (texel alpha 254 to `to_ps1`);
    /// * between: STP set and a lifted front colour, `2 a c + (1 - 2 a) G` under 0.5 and
    ///   `2 a c - (2 a - 1) G` over it, which equals the N64's `a c + (1 - a) B` when
    ///   the back pixel is `G`, here the Kokiri fog colour (the canopy fades to it).
    /// The tris using such a texture become mode XLU (semi-transparent).
    ///
    /// A translucent texture whose alpha is its own texels' (`texel_alpha_xlu`, pushed opaque) takes the same
    /// bake without the tenth-partial test, its texel alpha scaled by the combiner's constant: a 1-bit alpha
    /// (IA4, IA8 at 0 or 15) only gains its holes and stays opaque.
    pub fn bake_soft_alpha(&mut self) {
        let background = self.soft_alpha_reference;
        let n = self.textures.len();
        let mut opa = vec![false; n];
        let mut other = vec![false; n];
        for chunk in &self.chunks {
            for t in &chunk.tris {
                let i = t.tex_id as usize;
                if i >= n || t.flags & TRI_FLAT_COLOR != 0 {
                    continue;
                }
                if t.flags & 0x3 == 0 {
                    opa[i] = true;
                } else {
                    other[i] = true;
                }
            }
        }
        let mut baked_n = 0;
        for i in 0..n {
            let tex = self.textures[i].clone();
            if !opa[i] || other[i] || !tex.needs_alpha || tex.baked.is_some() || tex.fmt == FMT_CI {
                continue;
            }
            let Some(texels) = decode_rgba(&tex, self.segs, None) else { continue };
            let texel_scale = self.texel_alpha_xlu.get(&i).copied();
            let scale = texel_scale.unwrap_or(1.0).clamp(0.0, 1.0);
            let alpha = |p: &[u8; 4]| p[3] as f64 / 255.0 * scale;
            let partial = texels.iter().filter(|p| (0.15..0.85).contains(&alpha(p))).count();
            if texel_scale.is_none() {
                let ramp = texels.iter().filter(|p| p[3] >= 8 && p[3] < 248).count();
                if ramp * 10 < texels.len() {
                    continue;
                }
            }
            let baked: Vec<[u8; 4]> = texels
                .iter()
                .map(|p| {
                    let a = alpha(p);
                    if a < 0.15 {
                        return [0, 0, 0, 0];
                    }
                    if a >= 0.85 {
                        return [p[0], p[1], p[2], 254];
                    }
                    let mut out = [0u8, 0, 0, 255];
                    for k in 0..3 {
                        let c = p[k] as f64;
                        let v = if a < 0.5 {
                            2.0 * a * c + (1.0 - 2.0 * a) * background[k]
                        } else {
                            2.0 * a * c - (2.0 * a - 1.0) * background[k]
                        };
                        out[k] = v.clamp(0.0, 255.0).round() as u8;
                    }
                    out
                })
                .collect();
            self.textures[i].baked = Some(baked);
            self.textures[i].no_prefilter = true;
            // Only texels the Average blend shows partly need the semi-transparent tri; holes alone draw opaque.
            let blended = partial > 0 || texel_scale.is_none();
            for chunk in &mut self.chunks {
                for t in &mut chunk.tris {
                    let opaque = t.flags & TRI_FLAT_COLOR == 0 && t.flags & 0x3 == 0;
                    if blended && opaque && t.tex_id as usize == i {
                        t.flags |= 1;
                    }
                }
            }
            if std::env::var_os("OOT_XLU_DEBUG").is_some() {
                let mut at = None;
                for chunk in &self.chunks {
                    if let Some(t) = chunk.tris.iter().find(|t| t.tex_id as usize == i) {
                        let v = chunk.verts[t.v0 as usize];
                        at = Some((v.x, v.y, v.z));
                        break;
                    }
                }
                eprintln!("soft texture {i} ({}x{}) first tri near {:?}", tex.width, tex.height, at);
            }
            if let Some(scale) = texel_scale {
                let tris: usize = self.chunks.iter()
                    .map(|chunk| chunk.tris.iter().filter(|t| t.tex_id as usize == i).count()).sum();
                let class = if blended { "average blend" } else { "cut-out" };
                println!("  texel-alpha xlu: texture {i} ({}x{} fmt {} siz {}, alpha x{scale:.2}): {tris} tris \
                    opaque -> {class}, {partial} of {} texels partial", tex.width, tex.height, tex.fmt, tex.siz,
                    texels.len());
            }
            baked_n += 1;
        }
        if baked_n > 0 {
            eprintln!("soft alpha: baked {baked_n} cut-out texture(s) for the Average blend");
        }
    }

    pub fn compute_needs_alpha(&mut self) {
        let n = self.textures.len();
        let mut xlu = vec![false; n];
        for chunk in &self.chunks {
            for tri in &chunk.tris {
                let mode = tri.flags & 0x3;
                if mode != 0 && (tri.tex_id as usize) < n {
                    xlu[tri.tex_id as usize] = true;
                }
            }
        }
        for &i in self.texel_alpha_xlu.keys() {
            if i < n {
                xlu[i] = true;
            }
        }
        for (i, tex) in self.textures.iter_mut().enumerate() {
            // OPA-pass cut-outs: `CVG_X_ALPHA` (coverage x alpha, the TEX_EDGE
            // render modes) or an alpha-compare threshold both discard texels by
            // alpha, so the cooked texture needs its transparent entry.
            let cutout = self
                .usage
                .get(i)
                .map_or(false, |u| u.othermodes.iter().any(|&o| o & 0x1000 != 0 || o & 3 != 0));
            // An I or IA texture whose every combiner takes its alpha from a constant (not TEXEL0) is not a cut-out: the
            // N64 reads the texel's intensity as alpha only when the combiner uses it. The cook would cut the dark texels
            // out as holes (the forest's trunk wall, Hyrule Field's castle and trees, the Deku Stick and Nut). Keep the
            // flag but bake the texels opaque (alpha 254: a fully opaque texture would get mip levels, and the item
            // models' slot tables hold six textures).
            let const_alpha = !xlu[i]
                && matches!(tex.fmt, FMT_I | FMT_IA)
                && self.usage.get(i).map_or(false, |u| {
                    !u.combines.is_empty() && u.combines.iter().all(|&(a, b)| combine_alpha_ignores_texels(a, b))
                });
            if const_alpha && cutout {
                tex.needs_alpha = true;
                let mut pixels = match tex.baked.take() {
                    Some(p) => p,
                    None => decode_rgba(tex, self.segs, None).expect("unbound intensity texture"),
                };
                for pixel in &mut pixels {
                    pixel[3] = 254;
                }
                tex.baked = Some(pixels);
            } else if xlu[i] || cutout {
                tex.needs_alpha = true;
            } else if tex.fmt == FMT_CI {
                let count = if tex.siz == 0 { 16 } else { 256 };
                if let Some(src) = self.segs.slice(tex.tlut_addr, count * 2) {
                    let has_a0 = (0..count).any(|j| (src[j * 2 + 1] & 1) == 0);
                    if has_a0 {
                        tex.needs_alpha = true;
                    }
                }
            }
        }
    }

    /// Decode every captured texture into its cooked PS1 form (with mip levels
    /// for tiling textures); every result is 4-bit.
    pub fn decode_textures(&self) -> Vec<Ps1Texture> {
        let opts = CookOpts {
            dither: 0.0,
            tint: self.texture_tint,
            mips: true,
            prefilter: std::env::var_os("OOT_NO_PREFILTER").is_none(),
        };
        let out: Vec<Ps1Texture> = self
            .textures
            .iter()
            .map(|t| cook(t, self.segs, &opts))
            .collect();
        // The runtime's GP0(E2) texture window needs power-of-two 8..=128 dims; a
        // texture outside that (e.g. a 128-wide MIRROR tile doubled to 256) is
        // dropped to flat colour at upload. Say so here rather than silently.
        for (i, t) in out.iter().enumerate() {
            let ok = |d: u16| (8..=128).contains(&d) && d.is_power_of_two();
            if !ok(t.width) || !ok(t.height) {
                eprintln!(
                    "warning: texture {i} is {}x{} after cook; the runtime cannot window it and will draw its tris flat",
                    t.width, t.height
                );
            }
        }
        out
    }

    /// Shield's two-cycle RGB is ((PRIM-ENV)*TEXEL0+ENV)*SHADE.
    /// Bake only its constant first cycle; retain the original lighting normals.
    pub fn bake_shield_materials(&mut self) -> Result<(), String> {
        let mut remap = vec![u8::MAX; self.textures.len()];
        let mut used = Vec::new();
        let mut usage = Vec::new();
        for chunk in &mut self.chunks {
            for triangle in &mut chunk.tris {
                if triangle.flags & TRI_FLAT_COLOR != 0 { continue; }
                let old = triangle.tex_id as usize;
                if remap[old] == u8::MAX {
                    remap[old] = u8::try_from(used.len()).map_err(|_| "Shield texture capacity")?;
                    used.push(self.textures[old].clone());
                    usage.push(self.usage[old].clone());
                }
                triangle.tex_id = remap[old];
            }
        }
        // An animated composite's layers are drawn by no triangle (the runtime composites them into the slot the tris sample).
        for anim in &mut self.anims {
            for id in core::iter::once(&mut anim.comp).chain(anim.layers.iter_mut().map(|l| &mut l.src)) {
                let old = usize::from(*id);
                if remap[old] == u8::MAX {
                    remap[old] = u8::try_from(used.len()).map_err(|_| "Shield texture capacity")?;
                    used.push(self.textures[old].clone());
                    usage.push(self.usage[old].clone());
                }
                *id = remap[old];
            }
        }
        self.textures = used;
        self.usage = usage;
        Ok(())
    }
}

/// Tile shift as a signed right-shift amount: 0..=10 -> +n, 11..=15 -> -(16-n).
fn eff_shift(shift: u8) -> i32 {
    match shift {
        0..=10 => shift as i32,
        _ => -(16 - shift as i32),
    }
}

/// Apply a signed right-shift amount (negative = left shift).
fn apply_shift_signed(v: i32, shift: i32) -> i32 {
    if shift >= 0 {
        v >> shift
    } else {
        v << (-shift)
    }
}

/// Does the colour combiner reference SHADE (the per-vertex colour / lighting)
/// in EITHER cycle? If not, the vertex colour must NOT modulate the texel. The
/// two-texture terrain `(TEXEL1-TEXEL0)*ENV_ALPHA + TEXEL0` samples SHADE in its
/// second cycle (`(COMBINED-0)*SHADE+0`), so it IS lit -- the old cycle-0-only
/// check wrongly rendered it unshaded. SHADE = mux 4 (a/b/c/d); SHADE_ALPHA = 11
/// (c slot).
/// Does neither cycle of this combiner read a texel's alpha (TEXEL0 / TEXEL1 in an alpha input)?
pub(crate) fn combine_alpha_ignores_texels(w0: u32, w1: u32) -> bool {
    crate::texdump::combine_text(w0, w1)
        .split(" ; ")
        .all(|cycle| cycle.split_once('|').map_or(true, |(_, alpha)| !alpha.contains("TEXEL")))
}

pub(crate) fn combine_uses_shade(w0: u32, w1: u32) -> bool {
    let a0 = (w0 >> 20) & 0xF;
    let c0 = (w0 >> 15) & 0x1F;
    let a1 = (w0 >> 5) & 0xF;
    let c1 = w0 & 0x1F;
    let b0 = (w1 >> 28) & 0xF;
    let b1 = (w1 >> 24) & 0xF;
    let d0 = (w1 >> 15) & 0x7;
    let d1 = (w1 >> 6) & 0x7;
    let shade = |v: u32| v == 4;
    shade(a0) || shade(b0) || shade(c0) || c0 == 11 || shade(d0)
        || shade(a1) || shade(b1) || shade(c1) || c1 == 11 || shade(d1)
}

/// How the colour combiner uses PRIMITIVE: 1 when the prim colour (mux 3) is an input
/// of either cycle, 2 when only PRIMITIVE_ALPHA (mux 10 in the c slot) is, else 0.
pub(crate) fn combine_prim_use(w0: u32, w1: u32) -> u8 {
    let a0 = (w0 >> 20) & 0xF;
    let c0 = (w0 >> 15) & 0x1F;
    let a1 = (w0 >> 5) & 0xF;
    let c1 = w0 & 0x1F;
    let b0 = (w1 >> 28) & 0xF;
    let b1 = (w1 >> 24) & 0xF;
    let d0 = (w1 >> 15) & 0x7;
    let d1 = (w1 >> 6) & 0x7;
    let prim = |v: u32| v == 3;
    if prim(a0) || prim(b0) || prim(c0) || prim(d0) || prim(a1) || prim(b1) || prim(c1) || prim(d1) {
        1
    } else if c0 == 10 || c1 == 10 {
        2
    } else {
        0
    }
}

/// Is the second colour cycle `(PRIM - ENV) * COMBINED + ENV` (a = 3, b = 5, c = 0, d = 5)?
pub(crate) fn combine_second_cycle_env_lerp(w0: u32, w1: u32) -> bool {
    (w0 >> 5) & 0xF == 3 && (w1 >> 24) & 0xF == 5 && w0 & 0x1F == 0 && (w1 >> 6) & 0x7 == 5
}

/// The first colour cycle `(a - b) * c + d` evaluated for one texel (TEXEL1 read as TEXEL0) and the constant colours, per channel.
/// `None` when it reads an input that is not a texel or a constant (SHADE, NOISE, COMBINED, the key or convert terms).
pub(crate) fn combine_cycle1_colour(w0: u32, w1: u32, texel: [u8; 4], prim: [u8; 4], env: u32, lod: u8) -> Option<[u8; 3]> {
    let env = env.to_be_bytes();
    let (a, c, b, d) = ((w0 >> 20) & 0xF, (w0 >> 15) & 0x1F, (w1 >> 28) & 0xF, (w1 >> 15) & 0x7);
    let mut out = [0u8; 3];
    for ch in 0..3 {
        let colour = |v: u32| -> Option<i32> {
            Some(i32::from(match v {
                1 | 2 => texel[ch],
                3 => prim[ch],
                5 => env[ch],
                _ => return None,
            }))
        };
        let av = match a { 6 => Some(255), 8..=15 => Some(0), v => colour(v) }?;
        let bv = match b { 8..=15 => Some(0), v => colour(v) }?;
        let cv = match c {
            8 | 9 => i32::from(texel[3]),
            10 => i32::from(prim[3]),
            12 => i32::from(env[3]),
            14 => i32::from(lod),
            16..=31 => 0,
            v => colour(v)?,
        };
        let dv = match d { 6 => Some(255), 7 => Some(0), v => colour(v) }?;
        out[ch] = ((av - bv) * cv / 255 + dv).clamp(0, 255) as u8;
    }
    Some(out)
}

/// Does the colour combiner read ENVIRONMENT (mux 5 in any a, b, c or d slot of either cycle)?
pub(crate) fn combine_env_colour(w0: u32, w1: u32) -> bool {
    let slots = [(w0 >> 20) & 0xF, (w0 >> 15) & 0x1F, (w0 >> 5) & 0xF, w0 & 0x1F, (w1 >> 28) & 0xF, (w1 >> 24) & 0xF,
        (w1 >> 15) & 0x7, (w1 >> 6) & 0x7];
    slots.contains(&5)
}

/// The best product approximation of `F(c, S) = k + (S - k) c` (c and S in 0..=255, c read as c / 255) over `c` in `cs` and `S` in
/// `ss`: `(b0 + b1 c)(v0 + v1 S)`, returned as `[b0, b1, v0, v1]`. It is the leading singular pair of F sampled on a 17 x 17 grid
/// (power iteration); F is affine in each argument, so both singular vectors are, and two grid points give each line. The B factor
/// is non-negative at the middle of its range.
fn product_fit(k: f64, cs: (u8, u8), ss: (u8, u8)) -> [f64; 4] {
    const N: usize = 17;
    let grid = |(lo, hi): (u8, u8)| -> [f64; N] { core::array::from_fn(|i| f64::from(lo) + (f64::from(hi) - f64::from(lo)) * i as f64 / (N - 1) as f64) };
    let (c, s) = (grid(cs), grid(ss));
    let f = |i: usize, j: usize| k + (s[j] - k) * c[i] / 255.0;
    let mut v = [1.0f64; N];
    let mut u = [0.0f64; N];
    for _ in 0..64 {
        for i in 0..N { u[i] = (0..N).map(|j| f(i, j) * v[j]).sum(); }
        let nu = u.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
        u.iter_mut().for_each(|x| *x /= nu);
        for j in 0..N { v[j] = (0..N).map(|i| f(i, j) * u[i]).sum(); }
    }
    // Converged, u is the unit left vector and v = F^T u = sigma v' (v' the unit right vector): F ~ sigma u v'^T, B = sigma u, V = v'.
    let nv = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
    let mut b: [f64; N] = core::array::from_fn(|i| u[i] * nv);
    let mut vv: [f64; N] = core::array::from_fn(|j| v[j] / nv);
    if b[N / 2] < 0.0 {
        b.iter_mut().for_each(|x| *x = -*x);
        vv.iter_mut().for_each(|x| *x = -*x);
    }
    let line = |x: &[f64; N], y: &[f64; N]| -> [f64; 2] {
        let dx = x[N - 1] - x[0];
        let slope = if dx.abs() < 1e-9 { 0.0 } else { (y[N - 1] - y[0]) / dx };
        [y[0] - slope * x[0], slope]
    };
    let (bl, vl) = (line(&c, &b), line(&s, &vv));
    [bl[0], bl[1], vl[0], vl[1]]
}

pub(crate) fn classify_combine(w0: u32, w1: u32) -> u8 {
    let a0 = (w0 >> 20) & 0xF;
    let c0 = (w0 >> 15) & 0x1F;
    let b0 = (w1 >> 28) & 0xF;
    let d0 = (w1 >> 15) & 0x7;
    // (TEXEL1 - TEXEL0) * ENV_ALPHA + TEXEL0
    if a0 == 2 && b0 == 1 && c0 == 12 && d0 == 1 {
        return 4;
    }
    // Does RGB cycle 0 sample TEXEL0 / TEXEL0_ALPHA anywhere?
    let tex = |x: u32| x == 1 || x == 8;
    if tex(a0) || tex(b0) || tex(c0) || tex(d0) {
        0
    } else {
        3
    }
}

/// Split a raw chunk into >=1 output chunks of at most 255 vertices each,
/// remapping triangle indices and computing per-chunk bounding spheres. With
/// `cell > 0` the triangles are first bucketed by the XZ grid cell of their
/// centroid (see `Extractor::spatial_cell`), one run of chunks per cell.
fn split_into_chunks(raw: RawChunk, cell: i32, out: &mut Vec<Chunk>) {
    if cell <= 0 {
        pack_chunks(&raw, &raw.tris, out);
        return;
    }
    let mut cells: BTreeMap<(i32, i32), Vec<RawTri>> = BTreeMap::new();
    for tri in &raw.tris {
        let mut cx = 0i32;
        let mut cz = 0i32;
        for &vi in &tri.v {
            let v = &raw.verts[vi as usize];
            cx += v.x as i32;
            cz += v.z as i32;
        }
        let key = ((cx / 3).div_euclid(cell), (cz / 3).div_euclid(cell));
        cells.entry(key).or_default().push(*tri);
    }
    for tris in cells.values() {
        pack_chunks(&raw, tris, out);
    }
}

/// Pack `tris` (indices into `raw`) into output chunks of at most 255 vertices.
fn pack_chunks(raw: &RawChunk, tris: &[RawTri], out: &mut Vec<Chunk>) {
    let mut sub = Chunk::default();
    let mut map: HashMap<u32, u8> = HashMap::new();
    let paired = if std::env::var("OOT_QUADS").map_or(false, |v| v == "1") { pair_quads(raw, tris) } else { tris.to_vec() };
    let tris = &paired[..];

    for (n, tri) in tris.iter().enumerate() {
        // A quad's two tris land in one chunk: count the partner's new vertices too.
        let mut new_count = tri.v.iter().filter(|v| !map.contains_key(v)).count();
        if tri.flags & TRI_QUAD != 0 {
            if let Some(next) = tris.get(n + 1) {
                new_count += next.v.iter().filter(|v| !map.contains_key(v) && !tri.v.contains(v)).count();
            }
        }
        if !sub.verts.is_empty() && sub.verts.len() + new_count > 255 && !(n > 0 && tris[n - 1].flags & TRI_QUAD != 0) {
            finish(&mut sub);
            out.push(std::mem::take(&mut sub));
            map.clear();
        }
        let mut idx = [0u8; 3];
        for (k, &vi) in tri.v.iter().enumerate() {
            idx[k] = match map.get(&vi) {
                Some(&l) => l,
                None => {
                    let l = sub.verts.len() as u8;
                    sub.verts.push(raw.verts[vi as usize]);
                    sub.colors.push(raw.colors[vi as usize]);
                    sub.uvs.push(raw.uvs[vi as usize]);
                    sub.uv_hi.push(raw.uv_hi[vi as usize]);
                    map.insert(vi, l);
                    l
                }
            };
        }
        sub.tris.push(Tri {
            v0: idx[0],
            v1: idx[1],
            v2: idx[2],
            tex_id: tri.tex_id,
            flags: tri.flags,
            prim: tri.prim,
        });
        sub.uv_bad.push(tri.bad);
    }
    if !sub.verts.is_empty() {
        finish(&mut sub);
        out.push(sub);
    }
}

fn finish(chunk: &mut Chunk) {
    if chunk.verts.is_empty() {
        return;
    }
    let mut mn = [i32::MAX; 3];
    let mut mx = [i32::MIN; 3];
    for v in &chunk.verts {
        let p = [v.x as i32, v.y as i32, v.z as i32];
        for i in 0..3 {
            mn[i] = mn[i].min(p[i]);
            mx[i] = mx[i].max(p[i]);
        }
    }
    let c = [
        (mn[0] + mx[0]) / 2,
        (mn[1] + mx[1]) / 2,
        (mn[2] + mx[2]) / 2,
    ];
    let mut max_d2 = 0i64;
    for v in &chunk.verts {
        let d = [
            v.x as i64 - c[0] as i64,
            v.y as i64 - c[1] as i64,
            v.z as i64 - c[2] as i64,
        ];
        max_d2 = max_d2.max(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    }
    chunk.center = [c[0] as i16, c[1] as i16, c[2] as i16];
    chunk.radius = ((max_d2 as u64).isqrt() as i64 + 1).min(32767) as i16;
}

/// Pair same-material tris that share an edge into GPU quads (see `TRI_QUAD`):
/// greedily, each unpaired tri with the unpaired neighbour across its longest
/// shareable edge (so the quad's diagonal is that edge and the quad stays well
/// shaped). Returns the tris reordered, each pair adjacent as `(a, b, c)`,
/// `(c, b, d)` with `TRI_QUAD` on the first.
fn pair_quads(raw: &RawChunk, tris: &[RawTri]) -> Vec<RawTri> {
    let same = |a: &RawTri, b: &RawTri| a.tex_id == b.tex_id && a.flags == b.flags && a.prim == b.prim;
    let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for e in 0..3 {
            let (a, b) = (t.v[e], t.v[(e + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    let len2 = |a: u32, b: u32| {
        let (p, q) = (raw.verts[a as usize], raw.verts[b as usize]);
        let d = [(p.x - q.x) as i64, (p.y - q.y) as i64, (p.z - q.z) as i64];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
    };
    let mut taken = vec![false; tris.len()];
    let mut out = Vec::with_capacity(tris.len());
    for i in 0..tris.len() {
        if taken[i] {
            continue;
        }
        let t = tris[i];
        let mut best: Option<(i64, usize, usize)> = None; // (len2, edge, partner)
        if t.flags & TRI_QUAD == 0 {
            for e in 0..3 {
                let (a, b) = (t.v[e], t.v[(e + 1) % 3]);
                for &j in &edges[&(a.min(b), a.max(b))] {
                    if j == i || taken[j] || !same(&t, &tris[j]) {
                        continue;
                    }
                    // The partner must run the shared edge the other way (same winding).
                    let u = tris[j];
                    let rev = (0..3).any(|k| u.v[k] == b && u.v[(k + 1) % 3] == a);
                    if !rev {
                        continue;
                    }
                    let l = len2(a, b);
                    if best.map_or(true, |(bl, _, _)| l > bl) {
                        best = Some((l, e, j));
                    }
                }
            }
        }
        match best {
            Some((_, e, j)) => {
                // A = (x, b0, c0) with the shared edge (b0, c0) = A's edge e.
                let (b0, c0) = (t.v[e], t.v[(e + 1) % 3]);
                let x = t.v[(e + 2) % 3];
                let u = tris[j];
                let k = (0..3).find(|&k| u.v[k] == c0 && u.v[(k + 1) % 3] == b0).unwrap();
                let d = u.v[(k + 2) % 3];
                let mut a = t;
                a.v = [x, b0, c0];
                a.flags |= TRI_QUAD;
                let mut bt = u;
                bt.v = [c0, b0, d];
                out.push(a);
                out.push(bt);
                taken[i] = true;
                taken[j] = true;
            }
            None => {
                out.push(t);
                taken[i] = true;
            }
        }
    }
    out
}

/// True when a cycle of the alpha combiner `(w0, w1)` reads TEXEL0 or TEXEL1 alpha (selector 1 or 2 in any of
/// A, B, C, D of either cycle).
fn alpha_combiner_reads_texel((w0, w1): (u32, u32)) -> bool {
    let sel = [(w0 >> 12) & 7, (w1 >> 12) & 7, (w0 >> 9) & 7, (w1 >> 9) & 7, (w1 >> 21) & 7, (w1 >> 3) & 7, (w1 >> 18) & 7, w1 & 7];
    sel.iter().any(|&s| s == 1 || s == 2)
}

/// True for texels of intensity 0 everywhere whose alpha is a ramp: at least one texel neither transparent
/// (<= 8) nor opaque (>= 247). A plain opaque black texture, a black cutout (alpha 0 or 255 only) and any
/// texture with a lit texel are not ramps.
fn is_black_alpha_ramp(texels: &[Rgba8]) -> bool {
    texels.iter().all(|p| p[0] == 0) && texels.iter().any(|p| p[3] > 8 && p[3] < 247)
}

#[cfg(test)]
mod black_alpha_ramp_tests {
    use super::*;

    #[test]
    fn a_black_texture_with_a_real_alpha_ramp_is_matched() {
        // The Deku Tree mouth shade volumes: IA8 of intensity 0, alpha 255 falling to 0.
        let ramp: Vec<Rgba8> = (0..32u32).map(|row| [0, 0, 0, (255 - row * 8) as u8]).collect();
        assert!(is_black_alpha_ramp(&ramp));
    }

    #[test]
    fn an_opaque_black_texture_is_not_matched() {
        assert!(!is_black_alpha_ramp(&[[0, 0, 0, 255]; 64]));
    }

    #[test]
    fn a_black_cutout_with_only_0_and_255_alpha_is_not_matched() {
        let cutout: Vec<Rgba8> = (0..64u32).map(|i| [0, 0, 0, if i % 2 == 0 { 0 } else { 255 }]).collect();
        assert!(!is_black_alpha_ramp(&cutout));
    }

    #[test]
    fn a_texture_with_any_lit_texel_is_not_matched() {
        let mut ramp: Vec<Rgba8> = (0..32u32).map(|row| [0, 0, 0, (255 - row * 8) as u8]).collect();
        ramp[5][0] = 40;
        assert!(!is_black_alpha_ramp(&ramp));
    }

    #[test]
    fn only_a_combiner_that_reads_texel_alpha_qualifies() {
        // G_CC_MODULATEIDECALA-style alpha (TEXEL0 alpha as A, 0 as B and D, PRIMITIVE as C is not needed): A = 1.
        let texel_a = (1u32 << 12, 0u32);
        assert!(alpha_combiner_reads_texel(texel_a));
        // Alpha A=0 B=0 C=0 D=PRIMITIVE (3 at bits 0..3 of w1 in cycle 1 and bits 9..11 of w1 ... cycle 0 D = w1 >> 9):
        let prim_only = (0u32, 3u32 << 9);
        assert!(!alpha_combiner_reads_texel(prim_only));
        // SHADE alpha (4) alone is not the texel.
        assert!(!alpha_combiner_reads_texel((4u32 << 12, 0)));
    }
}
