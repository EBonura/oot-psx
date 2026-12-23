//! oot-walk: rehearse a walk on the host with the real Player, FollowCam and scene collision, and compile it to gate journey steps.
//!
//! A walk is the route of a section written as goals (`goto X Z`), not as recorded input. The host runs the same gameplay code
//! the guest runs (the harness in tools/player-check includes game/src/player.rs, collision.rs, followcam.rs), steers Link to
//! each goal from the camera's input yaw, and records the pad bytes it used. The compiler emits them as tick-denominated
//! `lstick`/`hold` steps (a gatelock build plays one tick per frame, so the same input from the same state gives the same path)
//! with a position check after every leg, so a divergence (an actor in the way, a collision the host does not model) fails at the
//! leg where it happens and says where Link was. Rooms are fragments (one file each); a later section is a new fragment on the
//! same scene data, not new code.
//!
//! ```text
//! include FILE.walk              the text of another walk file (relative to this one) in place, so a section starts where the earlier one ends
//! scene NAME                      data/scenes/NAME_scene.col (ydan, spot04, ...)
//! solid FILE X Y Z [YAW [RECIP]] merge Dyna collision at X Y Z with scale 1/RECIP (100 for chests by default, 10 for a web, 1 for world units)
//! pushblock X Y Z HALF           a stationary block at its base coordinates, HALF world units from its center to a face
//! start X Y|auto Z YAW [cam CYAW]           Link's spawn (units, yaw s16; auto: the floor under X Z); the camera starts as the guest's FollowCam::new does
//! wait N                          N neutral ticks (the camera settles)
//! push X Z until prompt [cap N]    the stick aimed at X Z until the crawlspace offer shows (OOT_CRAWL_STATE+4), emitted as a hold that ends on that word
//! scripted SX SY N             the host steps N ticks under raw stick bytes, nothing emitted (the guest moves on its own: a scene walk-in)
//! camyaw N|off                    read the stick against this camera input yaw (probed on the guest) instead of the host camera's
//! zhold on|off                    L1 held through the legs that follow (the Parallel camera's latched heading); emitted steps carry press = ["l1"]
//! goto X Z [r R] [cap N] [label TEXT]   steer to within R units (default 20) in at most N ticks (default 3000)
//! steer X Z [r R] [mode stop|through|walk] [timeout N] [label TEXT]   closed loop on the guest (a `padsteer` build, game/src/steer.rs):
//!                                 the waypoint goes on the second pad and the game steers the stick toward it every tick from Link's
//!                                 position and its own camera, until Link is within R units (8..128, a multiple of 8; default 16). `through`
//!                                 keeps the push on arrival (the next waypoint follows), `walk` at most half the stick. A text that opens on
//!                                 the way (Navi's forced spots, a sign) is read with A page by page and the leg goes on. The host walks
//!                                 the same closed loop with its own camera, so the commands after it start from where the host ends.
//! hold SX SY until py ge|le V [cap N] [label TEXT]   raw stick bytes (128 centre, 0 up) until Link's y crosses V
//! hold SX SY for N [label TEXT]         raw stick bytes for N ticks (`keep keep`: the last tick's stick)
//! hold SX SY until ram SYM[+OFF] OP V [timeout N] [host N] [buttons BTN,BTN] [label TEXT]   raw stick bytes until a guest RAM word compares (OP: eq ne ge le); the host cannot see
//!                                 guest state, so it steps `host` ticks (default 0) under the same stick; OFF is a byte offset, V a number
//! wait until ram SYM[+OFF] OP V [timeout N] [label TEXT]   neutral stick until a guest RAM word compares
//! press BTN[,BTN] [hold N] [wait M] [sx X|keep] [sy Y] [host N] [label TEXT]   pad buttons (cross, square, circle, triangle, l1, r1, ...) for N ticks, then M neutral ticks
//! place X Y Z YAW                put the host's Link there (after a door walk or a cutscene the host does not model); the host camera carries on
//! start ...                       a second `start` keeps the steps written so far and re-places the host's Link and camera (after a door, a scene change, a cutscene)
//! autocheck TOL [EVERY]         a position check (within TOL units of the host's end point) after every goto leg, and every EVERY ticks inside one
//! raw FILE                        the journey steps in FILE (relative to the walk) emitted as written, for what the host does not model; `start` or `place` after it
//! probe NAME [SYM[+OFF] ...]                       a checkpoint that always fails and reports the guest's x y z and camera yaw (calibration)
//! check NAME X Z [tol T] [yaw Y]  assert Link within T (default 40) of X Z and centre the yaw guard on Y (default host yaw)
//! ```
use oot_player_check::{
    collision::Col,
    fixed, steer,
    followcam::FollowCam,
    player::{Input, LedgeTick, Player},
    skeleton::Skm,
};
use std::fmt::Write as _;

fn aligned(path: &str) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(raw.len() % 4, 0);
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] {
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
}

/// The longest run of ticks one position guard covers. Short guarded holds keep the guest on the host's path (the camera chases Link, so a long open-loop hold drifts); 4 ticks passed the lobby walk in the guest, merged runs did not.
const HOLD_MAX: u32 = 4;

/// One emitted gate step.
enum Step {
    Hold { label: String, stick: (u8, u8), ticks: u32, from: [i32; 3], to: [i32; 3], z: bool },
    Wait { label: String, ticks: u32, z: bool },
    /// Neutral stick until a guest RAM word compares.
    WaitRam { label: String, sym: String, offset: i32, op: String, value: i32, timeout: u32 },
    /// Pad buttons for `hold` ticks, then `wait` neutral ticks.
    Press { label: String, buttons: Vec<String>, stick: (u8, u8), hold: u32, wait: u32 },
    /// The stick held until a guest RAM word compares (an event the host does not model: a cutscene trigger, a door, a fight's end).
    HoldRam { label: String, stick: (u8, u8), buttons: Vec<String>, sym: String, offset: i32, op: String, value: i32, timeout: u32 },
    Check { name: String, x: i32, z: i32, tol: i32, cam: i32 },
    /// Journey steps copied in as written (`raw FILE`): the pad actions of a section the host does not model (a crawl, a chest, a pause menu).
    Raw { text: String },
    /// A checkpoint that always fails and so reports the guest's x, y, z and camera yaw (a probe for calibrating a walk).
    Probe { name: String, extra: Vec<(String, i32)> },
    /// A closed-loop leg (`steer`): the waypoint on the second pad until the guest's hook reports Link within the radius.
    /// `until`: the leg ends on this guest RAM word instead of on arrival (`SYM`, byte offset, op, value).
    Steer { label: String, x: i32, z: i32, r: i32, through: bool, walk: bool, timeout: u32, until: Option<(String, i32, String, i32)> },
    /// A closed-loop leg on the plain build (`seek`): the journey itself picks the stick each tick from Link's position and the camera's
    /// eye and at (OOT_TALK_CAMERA), as a player pushes toward a spot on the screen. No game hook: only pad input reaches the guest.
    Seek { label: String, x: i32, z: i32, r: i32, walk: bool, timeout: u32, buttons: Vec<String>, until: Option<String> },
}

struct Sim<'a> {
    p: Player,
    cam: FollowCam,
    col: &'a Col<'a>,
    skm: &'a Skm<'a>,
    bank: &'a Skm<'a>,
    tick: u32,
    steps: Vec<Step>,
    /// While a goto runs, a position check every this many ticks (0: none), within `mid_tol`.
    mid_every: u32,
    mid_tol: i32,
    mid_n: u32,
    probe_every: u32,
    stem: String,
    /// The stick bytes of the last tick (`press ... keep` holds them through the press).
    last_raw: (u8, u8),
    /// L1 (Z) held this tick: the camera swings behind Link (`press l1` for the length of one press, `zhold on` until `zhold off`, and the emitted hold and wait steps then carry L1).
    z_held: bool,
    /// `camyaw N`: the camera input yaw measured on the guest, used instead of the host camera's (a latched Parallel camera holds one yaw).
    cam_override: Option<i16>,
    /// `navispots FILE`: Navi's forced text spots of a room (Elf_Msg with params bit 15 clear), which stop Link to talk on the guest.
    spots: Vec<NaviSpot>,
    /// `naviplace TEXT X Y Z YAW`: where the guest's Link stands and faces after that text (probed): the talk turns him to Navi, which the host does not model.
    navi_place: Vec<(i32, [i32; 3], i16)>,
}

/// One forced Elf_Msg volume (z_elf_msg.c `ElfMsg_CallNaviCylinder` / `ElfMsg_CallNaviCuboid`): Link inside it is made to talk to Navi
/// (`forceTalkToNavi`) with text `0x100 + params & 0xff`; reading it sets the switch flag `params >> 8 & 0x3f`, which kills every spot of that flag.
#[derive(Clone, Copy)]
struct NaviSpot {
    pos: [i32; 3],
    /// `world.rot.x * 0.04 * 100` (40 when 0): the cylinder's radius, the cuboid's half side.
    r: i32,
    /// `world.rot.z * 0.04 * 100` (40 when 0): the height above `pos`.
    h: i32,
    cuboid: bool,
    text: i32,
    flag: u8,
    done: bool,
}

impl NaviSpot {
    fn inside(&self, p: [i32; 3], margin: i32) -> bool {
        let (dx, dy, dz) = (p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]);
        let r = self.r + margin;
        let across = if self.cuboid { dx.abs() < r && dz.abs() < r } else { dx * dx + dz * dz < r * r };
        across && dy >= 0 && dy < self.h
    }
}

/// The pad bytes to the Player's input, as `Input::from_pad` maps an analog pad.
fn input_of(raw: (u8, u8)) -> Input {
    let (lx, ly) = (i32::from(raw.0) - 128, i32::from(raw.1) - 128);
    Input { stick_x: lx * 70 / 127, stick_y: -ly * 70 / 127, a_press: false, a_held: false, c_up_press: false }
}

impl Sim<'_> {
    fn pos(&self) -> [i32; 3] {
        self.p.pos_units()
    }
    /// The yaw the stick is read against: the host camera's, or the measured guest's while `camyaw` holds one.
    fn input_yaw(&self) -> i16 {
        self.cam_override.unwrap_or(self.cam.input_dir_yaw)
    }
    /// One tick: the Player, then the camera, as run_game orders them.
    fn step(&mut self, raw: (u8, u8)) {
        self.last_raw = raw;
        let tick = LedgeTick { bank: Some(self.bank), bank_free: false, in_hand: true, leased: true };
        let cam_yaw = self.input_yaw();
        let _ = self.p.update_with_ledge(&input_of(raw), cam_yaw, Some(self.col), self.skm, Some(tick));
        self.cam.update(self.p.pos_units(), self.p.shape_yaw, self.p.floor(), self.z_held, Some(self.col), self.p.camera_setting_request());
        self.tick += 1;
    }
    /// Record a run of ticks under one stick value, merging with the previous step when it is the same.
    fn push_hold(&mut self, label: &str, stick: (u8, u8), ticks: u32, from: [i32; 3], to: [i32; 3]) {
        let z = self.z_held;
        if let Some(Step::Hold { stick: s, ticks: t, label: l, to: e, z: zz, .. }) = self.steps.last_mut() {
            if *s == stick && l == label && *zz == z && *t + ticks <= HOLD_MAX {
                *t += ticks;
                *e = to;
                return;
            }
        }
        self.steps.push(Step::Hold { label: label.to_string(), stick, ticks, from, to, z });
    }
    /// Navi's forced spots: when the host's Link comes within a few units of one, the guest's is about to be stopped to talk. The steps go on
    /// under the same stick until her text opens (so a guest a few ticks ahead or behind the host meets it the same way), then turn its pages
    /// until it closes (the journey's `turn-page` block, which the walk's tail defines); the host walks on into the spot and stands as the guest does.
    fn navi_talk(&mut self, raw: (u8, u8)) {
        let at = self.pos();
        let Some(k) = self.spots.iter().position(|s| !s.done && s.inside(at, 16)) else { return };
        let spot = self.spots[k];
        for s in self.spots.iter_mut().filter(|s| s.flag == spot.flag && spot.flag != 0x3f) {
            s.done = true;
        }
        self.spots[k].done = true;
        let text = spot.text;
        self.steps.push(Step::HoldRam { label: format!("Navi's spot (Elf_Msg text {text:#x}, forced: z_elf_msg.c): Link walks on until he is made to talk to her"), stick: raw, buttons: Vec::new(), sym: "OOT_MESSAGE_STATE".to_string(), offset: 4, op: "eq".to_string(), value: text, timeout: 90 });
        for _ in 0..60 {
            if spot.inside(self.pos(), 0) {
                break;
            }
            self.step(raw);
        }
        self.p.speed_xz = 0;
        self.steps.push(Step::Raw { text: format!("[[step]]\nlabel = \"A turns each page of Navi's text {text:#x} as it finishes printing until the box closes\"\nblock = \"turn-page\"\nuntil = {{ kind = \"ram\", sym = \"OOT_MESSAGE_STATE\", offset = 0, op = \"eq\", value = 0 }}\nmax_iter = 40\ntimeout = 12000\n\n[[step]]\nwait = 20\n") });
        for _ in 0..20 {
            self.step((128, 128));
        }
        if let Some(&(_, at, yaw)) = self.navi_place.iter().find(|p| p.0 == text) {
            self.p.set_pos_units(at);
            self.p.yaw = yaw;
            self.p.shape_yaw = yaw;
            self.p.speed_xz = 0;
        }
        // The talk camera leaves the follow camera wherever the text ended it: Z (L1, no target) swings it behind Link again, as `press l1` does.
        self.z_held = true;
        for _ in 0..2 {
            self.step((128, 128));
        }
        self.z_held = false;
        for _ in 0..25 {
            self.step((128, 128));
        }
        self.steps.push(Step::Press { label: "Z swings the camera behind Link after the talk".to_string(), buttons: vec!["l1".to_string()], stick: (128, 128), hold: 2, wait: 25 });
        println!("navi spot {text:#x}: tick {} at {:?} camera {}", self.tick, self.pos(), self.cam.input_dir_yaw);
    }
    fn wait(&mut self, label: &str, n: u32) {
        for _ in 0..n {
            self.step((128, 128));
        }
        let z = self.z_held;
        self.steps.push(Step::Wait { label: label.to_string(), ticks: n, z });
    }
    fn goto(&mut self, label: &str, tx: i32, tz: i32, r: i32, cap: u32) -> Result<(), String> {
        let mut since_dir = 99u32;
        let leg_start = self.tick;
        let mut raw = (128u8, 128u8);
        let (mut best, mut best_tick) = (i32::MAX, self.tick);
        for _ in 0..cap {
            let [px, _, pz] = self.pos();
            let (dx, dz) = (tx - px, tz - pz);
            let dist = fixed::hypot(dx, dz);
            if dist <= r {
                return Ok(());
            }
            if dist + 2 < best {
                best = dist;
                best_tick = self.tick;
            } else if self.tick - best_tick > 240 {
                return Err(format!("{label}: no progress toward ({tx},{tz}) for 240 ticks, Link at {:?}", self.pos()));
            }
            // The stick direction is re-aimed every 8 ticks and quantised to 1/128 of a turn, so a leg is a few long holds.
            if since_dir >= 8 {
                since_dir = 0;
                let want = fixed::yaw_of(dx, dz);
                let rel = want.wrapping_sub(self.input_yaw());
                let q = (i32::from(rel) + 256) & !511;
                let rel = q as i16;
                let (s, c) = (fixed::sin(rel), fixed::cos(rel));
                raw = ((128 - ((s * 127) >> 12)).clamp(0, 255) as u8, (128 - ((c * 127) >> 12)).clamp(0, 255) as u8);
            }
            since_dir += 1;
            if self.probe_every > 0 && (self.tick - leg_start) > 0 && (self.tick - leg_start) % self.probe_every == 0 {
                self.mid_n += 1;
                let name = format!("probe-{}-{:03}", self.stem, self.mid_n);
                self.steps.push(Step::Probe { name, extra: Vec::new() });
            }
            if self.mid_every > 0 && (self.tick - leg_start) > 0 && (self.tick - leg_start) % self.mid_every == 0 {
                let [mx, _, mz] = self.pos();
                self.mid_n += 1;
                let name = format!("{}-mid-{:03}", self.stem, self.mid_n);
                self.steps.push(Step::Check { name, x: mx, z: mz, tol: self.mid_tol, cam: i32::from(self.input_yaw()) });
            }
            if std::env::var("OOT_WALK_TRACE").is_ok() && self.tick % std::env::var("OOT_WALK_TRACE").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(10) == 0 {
                eprintln!("t={} pos={:?} cam={} act={:?} raw={:?} eye={:?} at={:?}", self.tick, self.pos(), self.cam.input_dir_yaw, self.p.action, raw, self.cam.eye.map(|v| v >> 8), self.cam.at.map(|v| v >> 8));
            }
            let before = self.pos();
            self.step(raw);
            let after = self.pos();
            self.push_hold(label, raw, 1, before, after);
            self.navi_talk(raw);
        }
        Err(format!("{label}: cap {cap} ticks reached at {:?}, goal ({tx},{tz}) r {r}", self.pos()))
    }
}


/// A static scene collision blob with a Dyna actor's collision added at `origin` (units, yaw rotation, the actor's reciprocal scale applied to the
/// source vertices as `Col::transform_background_vertices_owned` does), so the host's camera and Player see the solid the guest's collision set holds. The
/// scene's lookup grid is dropped (the host scans every poly). The solid's camera-setting list is not merged: only polys Link stands on use it.
fn merge_solid(scene: &[u8], solid: &[u8], origin: [i32; 3], yaw: i16, recip: i32) -> Vec<u8> {
    assert!(recip > 0, "solid: reciprocal scale must be positive");
    // Matrix_RotateY: x' = x cos + z sin, z' = z cos - x sin (host tool: floating point is fine here).
    let (sn, cs) = ((f64::from(yaw) * std::f64::consts::PI / 32768.0).sin(), (f64::from(yaw) * std::f64::consts::PI / 32768.0).cos());
    let turn = |v: [i32; 3]| -> [i32; 3] {
        let (x, z) = (f64::from(v[0]), f64::from(v[2]));
        [(x * cs + z * sn).round() as i32, v[1], (z * cs - x * sn).round() as i32]
    };
    let u16_at = |b: &[u8], o: usize| u16::from_le_bytes([b[o], b[o + 1]]) as usize;
    let i16_at = |b: &[u8], o: usize| i16::from_le_bytes([b[o], b[o + 1]]);
    assert!(&scene[..4] == b"COL\x02" && &solid[..4] == b"COL\x02", "solid: COL v2 blobs");
    let (nv, np, nw, nst) = (u16_at(scene, 4), u16_at(scene, 6), u16_at(scene, 8), u16_at(scene, 14));
    let (sv, sp, sw, sst) = (u16_at(solid, 4), u16_at(solid, 6), u16_at(solid, 8), u16_at(solid, 14));
    assert_eq!(sw, 0);
    let polys_at = |nv: usize| 16 + ((nv * 6 + 3) & !3);
    let (scene_polys, solid_polys) = (polys_at(nv), polys_at(sv));
    let scene_water = scene_polys + np * 16;
    let scene_surf = scene_water + nw * 12;
    let scene_tail = scene_surf + nst * 8;
    let tail_len = 4 + u16_at(scene, scene_tail) * 2 + u16_at(scene, scene_tail + 2) * 2;
    let solid_surf = solid_polys + sp * 16;
    let mut verts: Vec<[i16; 3]> = (0..nv).map(|i| [i16_at(scene, 16 + i * 6), i16_at(scene, 18 + i * 6), i16_at(scene, 20 + i * 6)]).collect();
    let (mut lo, mut hi) = (i16_at(scene, 10), i16_at(scene, 12));
    let mut moved = Vec::new();
    for i in 0..sv {
        let mut v = [0i16; 3];
        let input = turn([0, 1, 2].map(|a| i32::from(i16_at(solid, 16 + i * 6 + a * 2))));
        for a in 0..3 {
            v[a] = ((origin[a] * 256 + input[a] * 256 / recip) / 256) as i16;
        }
        lo = lo.min(v[1]);
        hi = hi.max(v[1]);
        moved.push(v);
        verts.push(v);
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"COL\x02");
    for n in [verts.len() as u16, (np + sp) as u16, nw as u16] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&lo.to_le_bytes());
    out.extend_from_slice(&hi.to_le_bytes());
    out.extend_from_slice(&((nst + sst) as u16).to_le_bytes());
    for v in &verts {
        for c in v {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out.extend_from_slice(&scene[scene_polys..scene_polys + np * 16]);
    for i in 0..sp {
        let at = solid_polys + i * 16;
        let idx = |o: usize| {
            let raw = u16_at(solid, at + o) as u16;
            (raw & 0xE000) | ((raw & 0x1FFF) + nv as u16)
        };
        let a = moved[(u16_at(solid, at) & 0x1FFF) as usize];
        let n = turn([i32::from(i16_at(solid, at + 8)), i32::from(i16_at(solid, at + 10)), i32::from(i16_at(solid, at + 12))]);
        let dot = n[0] * i32::from(a[0]) + n[1] * i32::from(a[1]) + n[2] * i32::from(a[2]);
        let dist = (-(f64::from(dot) / 32767.0)).round() as i16;
        for w in [idx(0), idx(2), idx(4), (u16_at(solid, at + 6) + nst) as u16] {
            out.extend_from_slice(&w.to_le_bytes());
        }
        for c in n {
            out.extend_from_slice(&(c as i16).to_le_bytes());
        }
        out.extend_from_slice(&dist.to_le_bytes());
    }
    out.extend_from_slice(&scene[scene_water..scene_surf]);
    out.extend_from_slice(&scene[scene_surf..scene_tail]);
    out.extend_from_slice(&solid[solid_surf..solid_surf + sst * 8]);
    out.extend_from_slice(&scene[scene_tail..scene_tail + tail_len]);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}

/// `SYM` or `SYM+OFFSET` (a byte offset).
fn split_sym(word: &str) -> (String, i32) {
    match word.split_once('+') {
        Some((s, o)) => (s.to_string(), o.parse().expect("byte offset")),
        None => (word.to_string(), 0),
    }
}

/// The text of a walk file with every `include OTHER.walk` line (a path relative to this file) replaced by that file's text, so a section's walk can
/// start from where the earlier section's walk ends.
fn expand_includes(file: &str, depth: u32) -> String {
    assert!(depth < 8, "{file}: includes nest too deep");
    let dir = std::path::Path::new(file).parent().map_or_else(std::path::PathBuf::new, std::path::Path::to_path_buf);
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
    let mut out = String::new();
    for line in text.lines() {
        match line.strip_prefix("include ") {
            Some(rel) => out.push_str(&expand_includes(&dir.join(rel.trim()).to_string_lossy(), depth + 1)),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

fn parse_opts(words: &[&str]) -> std::collections::BTreeMap<String, String> {
    let mut m = std::collections::BTreeMap::new();
    let mut i = 0;
    while i < words.len() {
        if words[i] == "label" {
            m.insert("label".into(), words[i + 1..].join(" "));
            break;
        }
        if i + 1 < words.len() {
            m.insert(words[i].to_string(), words[i + 1].to_string());
        }
        i += 2;
    }
    m
}

#[path = "../../seek.rs"]
mod seek;
use seek::SEEK_NEAR;

#[test]
fn controller_sectors_match_game_math() {
    for k in 0..16 {
        let yaw = (k * 4096) as i16;
        let edge = yaw.wrapping_sub(2048);
        let q8 = |n: i32| (n * 256 + 2048).div_euclid(4096);
        assert_eq!(seek::EDGES[k], (q8(fixed::cos(edge)), q8(fixed::sin(edge))));
        assert_eq!(seek::RUN[k], steer::stick_for(yaw, 0, 60));
        assert_eq!(seek::WALK[k], steer::stick_for(yaw, 0, 33));
    }
}

fn seek_steps(label: &str, x: i32, z: i32, r: i32, walk: bool, timeout: u32, buttons: &[String], until: Option<&str>) -> String {
    let d = format!("let dx = {x} - i32(OOT_PLAYER_POS) in let dz = {z} - i32(OOT_PLAYER_POS + 8) in");
    let mut o = format!(
        "\n[[step]]\nlabel = \"{label}\"\nuntil = {{ kind = \"expr\", expr = \"{}({d} dx * dx + dz * dz <= {})\" }}\nmax_iter = {}\ntimeout = {}\n",
        until.map_or(String::new(), |u| format!("{u} || ")),
        r * r,
        timeout + 400,
        timeout + 400
    );
    if std::env::var_os("OOT_COMPACT_SEEK").is_some() {
        let mode = if walk { "walk" } else { "run" };
        writeln!(o, "seek_body = \"{x} {z} {mode}{}\"", buttons.iter().map(|b| format!(" {b}")).collect::<String>()).unwrap();
    } else {
        seek::body(&mut o, x, z, walk, buttons);
    }
    o
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(file) = args.get(1) else {
        eprintln!("usage: oot-walk FILE.walk [OUT.toml]   (OOT_ROUTE_DATA=data OOT_LEDGE_BANK=data/actors/clips.skm)");
        std::process::exit(2);
    };
    let root = std::env::var("OOT_ROUTE_DATA").expect("OOT_ROUTE_DATA");
    let skm_w = aligned(&format!("{root}/link.skm"));
    let bank_w = aligned(&std::env::var("OOT_LEDGE_BANK").expect("OOT_LEDGE_BANK"));
    let skm = Skm::new(bytes(&skm_w)).expect("link.skm");
    let bank = Skm::new(bytes(&bank_w)).expect("ledge bank");
    let text = expand_includes(file, 0);
    let mut col_w: Vec<u32> = Vec::new();
    let mut sim: Option<Sim> = None;
    let mut autocheck: Option<i32> = None;
    let mut legs = 0u32;
    let col_store: std::cell::RefCell<Option<Col>> = std::cell::RefCell::new(None);
    let _ = &col_store;
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| -> i32 { if w[i] == "auto" { return 0 } w[i].parse().unwrap_or_else(|_| panic!("{file}:{}: number expected: {}", n + 1, w[i])) };
        match w[0] {
            "scene" => col_w = aligned(&format!("{root}/scenes/{}_scene.col", w[1])),
            "floormap" => {
                // floormap X0 Z0 X1 Z1 STEP YTOP [ROOM]: the floor height under each grid point (from YTOP down), and `~` where a water box of ROOM
                // covers it, printed as a table (planning a walk; nothing emitted)
                let col = Col::new(bytes(&col_w)).expect("collision");
                let room = if w.len() > 7 { num(7) as u8 } else { 255 };
                let step = num(5).max(1) as usize;
                print!("{:>6}", "z\\x");
                for x in (num(1)..=num(3)).step_by(step) { print!("{x:>6}"); }
                println!();
                for z in (num(2)..=num(4)).step_by(step) {
                    print!("{z:>6}");
                    for x in (num(1)..=num(3)).step_by(step) {
                        let f = col.entity_floor(x, num(6), z).map(|f| f.0);
                        let wtr = if room != 255 { col.water_surface(x, z, room).map(|s| s.0) } else { None };
                        match (f, wtr) {
                            (Some(f), Some(s)) if s > f => print!("{:>6}", format!("{f}~")),
                            (Some(f), _) => print!("{f:>6}"),
                            (None, _) => print!("{:>6}", "."),
                        }
                    }
                    println!();
                }
            }
            "solid" | "pushblock" => {
                let merged = if w[0] == "pushblock" {
                    let half = i16::try_from(num(4)).expect("block half edge");
                    let image = oot_player_check::dyna_pool::push_block_image(half);
                    let center = [num(1), num(2) + i32::from(half), num(3)];
                    merge_solid(bytes(&col_w), &image, center, 0, 1)
                } else {
                    let yaw = if w.len() > 5 { num(5) as i16 } else { 0 };
                    let recip = if w.len() > 6 { num(6) } else { 100 };
                    merge_solid(bytes(&col_w), bytes(&aligned(&format!("{root}/{}", w[1]))), [num(2), num(3), num(4)], yaw, recip)
                };
                let mut words = vec![0u32; (merged.len() + 3) / 4];
                // SAFETY: `words` is `merged.len()` rounded up to whole words; the copy stays inside it.
                unsafe { core::ptr::copy_nonoverlapping(merged.as_ptr(), words.as_mut_ptr().cast::<u8>(), merged.len()) };
                col_w = words;
            }
            "start" => {
                let col: &'static Col<'static> = Box::leak(Box::new(Col::new(bytes(Box::leak(Box::new(col_w.clone())))).expect("collision")));
                let y = if w[2] == "auto" { col.entity_floor(num(1), 4000, num(3)).expect("floor under start").0 } else { num(2) };
                let p = Player::new([num(1), y, num(3)], num(4) as i16);
                let cam_yaw = w.iter().position(|x| *x == "cam").map_or(p.yaw, |i| num(i + 1) as i16); // `cam`: the camera yaw the guest was probed at
                let cam = FollowCam::new(p.pos_units(), cam_yaw);
                let skm_ref: &'static Skm<'static> = Box::leak(Box::new(Skm::new(bytes(Box::leak(Box::new(skm_w.clone())))).unwrap()));
                let bank_ref: &'static Skm<'static> = Box::leak(Box::new(Skm::new(bytes(Box::leak(Box::new(bank_w.clone())))).unwrap()));
                // A second `start` (after a scene change, a door, a cutscene or anything else the host does not model) re-places Link and
                // the camera and keeps the steps, the tick count and the checks already written.
                let spots = sim.as_ref().map_or_else(Vec::new, |o| o.spots.clone());
                let navi_place = sim.as_ref().map_or_else(Vec::new, |o| o.navi_place.clone());
                let (tick, steps, mid_every, mid_tol, mid_n, probe_every) = sim.take().map_or((0, Vec::new(), 0, 0, 0, 0), |o| (o.tick, o.steps, o.mid_every, o.mid_tol, o.mid_n, o.probe_every));
                sim = Some(Sim { p, cam, col, skm: skm_ref, bank: bank_ref, tick, steps, mid_every, mid_tol, mid_n, probe_every, stem: std::path::Path::new(file).file_stem().unwrap().to_string_lossy().into_owned(), last_raw: (128, 128), z_held: false, cam_override: None, spots, navi_place });
            }
            "push" => {
                // push X Z until prompt [cap N] [label ...]: the stick aimed at X Z (read once, at the start) until the host Player's crawlspace offer shows
                // (the guest's OOT_CRAWL_STATE+4 word); emitted as one hold that ends on that word
                assert_eq!(w[3], "until", "{file}:{}: push X Z until prompt", n + 1);
                assert_eq!(w[4], "prompt", "{file}:{}: push X Z until prompt", n + 1);
                let o = parse_opts(&w[5..]);
                let cap: u32 = o.get("cap").map_or(200, |v| v.parse().unwrap());
                let label = o.get("label").cloned().unwrap_or_else(|| format!("push toward {} {} until the crawlspace offer", w[1], w[2]));
                let s = sim.as_mut().expect("start first");
                let [px, _, pz] = s.pos();
                let rel = fixed::yaw_of(num(1) - px, num(2) - pz).wrapping_sub(s.input_yaw());
                let (sn, cs) = (fixed::sin(rel), fixed::cos(rel));
                let raw = ((128 - ((sn * 127) >> 12)).clamp(0, 255) as u8, (128 - ((cs * 127) >> 12)).clamp(0, 255) as u8);
                let mut done = 0u32;
                while done < cap && s.p.crawl_state()[1] != 1 {
                    s.step(raw);
                    done += 1;
                }
                if s.p.crawl_state()[1] != 1 {
                    eprintln!("{file}:{}: {label}: no crawlspace offer within {cap} ticks, Link at {:?}", n + 1, s.pos());
                    std::process::exit(1);
                }
                println!("{label}: tick {} at {:?} after {done} ticks, Link yaw {}", s.tick, s.pos(), s.p.shape_yaw);
                s.steps.push(Step::HoldRam { label, stick: raw, buttons: Vec::new(), sym: "OOT_CRAWL_STATE".to_string(), offset: 4, op: "eq".to_string(), value: 1, timeout: done * 3 + 60 });
            }
            "navispots" => {
                // navispots FILE: the forced Elf_Msg spots (actor 0x11b, params bit 15 clear) of a room's actor list (FILE under the data root, e.g.
                // scenes/ydan_room_0.oact), for the goto legs that follow
                let words = aligned(&format!("{root}/{}", w[1]));
                let d = bytes(&words);
                let count = u16::from_le_bytes([d[6], d[7]]) as usize;
                let s = sim.as_mut().expect("start first");
                for i in 0..count {
                    let e = &d[8 + 16 * i..24 + 16 * i];
                    let h = |o: usize| i32::from(i16::from_le_bytes([e[o], e[o + 1]]));
                    let (id, params) = (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[14], e[15]]));
                    if id != 0x11b || params & 0x8000 != 0 {
                        continue;
                    }
                    let scale = |v: i32| if v == 0 { 40 } else { v * 4 };
                    s.spots.push(NaviSpot { pos: [h(2), h(4), h(6)], r: scale(h(8)), h: scale(h(12)), cuboid: params & 0x4000 != 0, text: i32::from(params & 0xff) + 0x100, flag: ((params >> 8) & 0x3f) as u8, done: false });
                }
                println!("navispots {}: {} forced", w[1], s.spots.len());
            }
            "naviplace" => {
                // naviplace TEXT X Y Z YAW: after Navi's text TEXT the host's Link is put where the guest's stands, facing as it does (probed)
                sim.as_mut().expect("start first").navi_place.push((num(1), [num(2), num(3), num(4)], num(5) as i16));
            }
            "navidone" => {
                // navidone FLAG: the spots of a switch flag already read (an earlier section of the run talked to Navi there)
                let f = num(1) as u8;
                for s in sim.as_mut().expect("start first").spots.iter_mut().filter(|s| s.flag == f) {
                    s.done = true;
                }
            }
            "scripted" => {
                // scripted SX SY N: the host steps N ticks under raw stick bytes and nothing is emitted: motion the guest makes on its own (a scene's
                // walk-in from its entrance), so the host's Link and camera come out of it in the state the guest's are in
                let s = sim.as_mut().expect("start first");
                for _ in 0..num(3) as u32 {
                    s.step((num(1) as u8, num(2) as u8));
                }
                s.last_raw = (128, 128);
                println!("scripted: tick {} at {:?} camera input yaw {}", s.tick, s.pos(), s.cam.input_dir_yaw);
            }
            "camyaw" => {
                // camyaw N|off: read the stick against this camera input yaw (measured on the guest with a probe) instead of the host camera's, for a
                // camera the host models differently (a latched Parallel camera); Checks then carry this yaw too
                sim.as_mut().expect("start first").cam_override = if w[1] == "off" { None } else { Some(num(1) as i16) };
            }
            "raw" => {
                // raw FILE: the journey steps in FILE (relative to this walk) are emitted here as written; the host does not model them, so follow with
                // `start` or `place` to put its Link where the guest stands
                let dir = std::path::Path::new(file).parent().map_or_else(std::path::PathBuf::new, std::path::Path::to_path_buf);
                let text = std::fs::read_to_string(dir.join(w[1])).unwrap_or_else(|e| panic!("{file}:{}: {}: {e}", n + 1, w[1]));
                sim.as_mut().expect("start first").steps.push(Step::Raw { text });
            }
            "zhold" => {
                // zhold on|off: L1 (Z, no target) stays held through the goto, hold and wait legs that follow (the Parallel camera keeps its latched
                // heading); the emitted steps carry `press = ["l1"]`. `press l1` inside a zhold leaves it on.
                sim.as_mut().expect("start first").z_held = match w[1] {
                    "on" => true,
                    "off" => false,
                    other => panic!("{file}:{}: zhold on|off, not {other}", n + 1),
                };
            }
            "room" => {
                // room N: the room whose water boxes apply (`roomCtx.curRoom.num`), from here on.
                sim.as_mut().expect("start first").p.water_room = num(1) as u8;
            }
            "place" => {
                // place X Y Z YAW: the host's Link is put where the guest was probed (after a door walk or a cutscene the host does not model); the
                // camera state carries on, which a second `start` (a new camera) would lose
                let s = sim.as_mut().expect("start first");
                s.p.set_pos_units([num(1), num(2), num(3)]);
                s.p.yaw = num(4) as i16;
                s.p.shape_yaw = s.p.yaw;
                s.p.speed_xz = 0;
            }
            "probe" => sim.as_mut().expect("start first").steps.push(Step::Probe { name: format!("probe-{}", w[1]), extra: w[2..].iter().map(|x| split_sym(x)).collect() }),
            "autoprobe" => sim.as_mut().expect("start first").probe_every = num(1) as u32,
            "autocheck" => {
                autocheck = Some(num(1));
                if let Some(s) = sim.as_mut() {
                    s.mid_tol = num(1);
                    s.mid_every = if w.len() > 2 { num(2) as u32 } else { 0 };
                }
            }
            "wait" if w.get(1) == Some(&"until") => {
                // wait until ram SYM[+OFF] OP V [timeout N] [label ...]: neutral stick until a guest RAM word compares
                let (sym, offset) = split_sym(w[3]);
                let value = num(5);
                let o = parse_opts(&w[6..]);
                let timeout: u32 = o.get("timeout").map_or(600, |v| v.parse().unwrap());
                let label = o.get("label").cloned().unwrap_or_else(|| format!("wait until {} {} {value}", w[3], w[4]));
                sim.as_mut().expect("start first").steps.push(Step::WaitRam { label, sym, offset, op: w[4].to_string(), value, timeout });
            }
            "press" => {
                // press BTN[,BTN...] [hold N] [wait M] [host N] [label ...]: pad buttons for N ticks (default 2), then M neutral ticks (default 25);
                // the host does not model what the press does (a door, a chest, a swing), so it steps `host` neutral ticks (default 0)
                let buttons: Vec<String> = w[1].split(',').map(str::to_string).collect();
                let o = parse_opts(&w[2..]);
                let n = |k: &str, d: u32| o.get(k).map_or(d, |v| v.parse().unwrap());
                let label = o.get("label").cloned().unwrap_or_else(|| format!("press {}", w[1]));
                let s = sim.as_mut().expect("start first");
                for _ in 0..n("host", 0) {
                    s.step((128, 128));
                }
                if buttons.iter().any(|b| b == "l1") {
                    // L1 (Z) with no target swings the camera behind Link: the host mirrors the hold and the neutral ticks after it, so the
                    // camera is in a known state whatever happened before (a door walk, a cutscene, a fight)
                    let held_before = s.z_held;
                    s.z_held = true;
                    for _ in 0..n("hold", 2) {
                        s.step((128, 128));
                    }
                    s.z_held = held_before;
                    for _ in 0..n("wait", 25) {
                        s.step((128, 128));
                    }
                }
                let stick = if o.get("sx").map(String::as_str) == Some("keep") { s.last_raw } else { (n("sx", 128) as u8, n("sy", 128) as u8) }; // `keep`: the stick of the last tick stays on
                s.steps.push(Step::Press { label, buttons, stick, hold: n("hold", 2), wait: n("wait", 25) });
            }
            "wait" => {
                let s = sim.as_mut().expect("start first");
                s.wait(&format!("wait {}", w[1]), num(1) as u32);
                println!("wait {}: tick {} camera input yaw {} Link yaw {} eye {:?} at {:?} (Q8)", w[1], s.tick, s.cam.input_dir_yaw, s.p.shape_yaw, s.cam.eye, s.cam.at);
            }
            "goto" => {
                let o = parse_opts(&w[3..]);
                let r: i32 = o.get("r").map_or(20, |v| v.parse().unwrap());
                let cap: u32 = o.get("cap").map_or(3000, |v| v.parse().unwrap());
                let label = o.get("label").cloned().unwrap_or_else(|| format!("goto {} {}", w[1], w[2]));
                let s = sim.as_mut().expect("start first");
                // `stair S`: a staircase of axis-aligned moves of at most S units, each guarded on the coordinate it moves along, so the error of
                // one move does not carry into the next (the guest's camera does not always follow Link the way the host's does).
                if let Some(st) = o.get("stair").map(|v| v.parse::<i32>().unwrap()) {
                    let (tx, tz) = (num(1), num(2));
                    let mut guard = 0;
                    while fixed::hypot(tx - s.pos()[0], tz - s.pos()[2]) > r && guard < 400 {
                        guard += 1;
                        let [px, _, pz] = s.pos();
                        let (dx, dz) = (tx - px, tz - pz);
                        let (mx, mz) = (dx.clamp(-st, st), dz.clamp(-st, st));
                        let mut leg = |s: &mut Sim, x: i32, z: i32| {
                            if let Err(e) = s.goto(&label, x, z, 22, cap) {
                                eprintln!("{file}:{}: {e}", n + 1);
                                std::process::exit(1);
                            }
                        };
                        if dz.abs() > 22 { leg(s, px, pz + mz); }
                        let [px, _, pz] = s.pos();
                        if (tx - px).abs() > 22 { leg(s, px + (tx - px).clamp(-st, st), pz); }
                    }
                } else                 if let Err(e) = s.goto(&label, num(1), num(2), r, cap) {
                    eprintln!("{file}:{}: {e}", n + 1);
                    std::process::exit(1);
                }
                println!("{label}: tick {} at {:?}", s.tick, s.pos());
                legs += 1;
                if let Some(tol) = autocheck {
                    let [px, _, pz] = s.pos();
                    s.steps.push(Step::Check { name: format!("{}-leg-{legs:02}", std::path::Path::new(file).file_stem().unwrap().to_string_lossy()), x: px, z: pz, tol, cam: i32::from(s.input_yaw()) });
                }
            }
            "hold" => {
                let s = sim.as_mut().expect("start first");
                // `hold keep keep ...`: the stick of the last tick stays on (the push of a goto into a door)
                let raw = if w[1] == "keep" { s.last_raw } else { (num(1) as u8, num(2) as u8) };
                match w[3] {
                    "for" => {
                        let k = num(4) as u32;
                        let label = parse_opts(&w[5..]).get("label").cloned().unwrap_or_else(|| format!("hold {} {} for {k}", w[1], w[2]));
                        let before = s.pos();
                        for _ in 0..k {
                            s.step(raw);
                        }
                        let after = s.pos();
                        s.push_hold(&label, raw, k, before, after);
                    }
                    "until" if w[4] == "ram" => {
                        // hold SX SY until ram SYM[+OFF] OP V [timeout N] [host N] [label ...]
                        let (sym, offset) = split_sym(w[5]);
                        assert!(matches!(w[6], "eq" | "ne" | "ge" | "le"), "{file}:{}: op eq|ne|ge|le", n + 1);
                        let value = num(7);
                        let o = parse_opts(&w[8..]);
                        let timeout: u32 = o.get("timeout").map_or(600, |v| v.parse().unwrap());
                        let host: u32 = o.get("host").map_or(0, |v| v.parse().unwrap());
                        let label = o.get("label").cloned().unwrap_or_else(|| format!("hold {} {} until {} {} {value}", w[1], w[2], w[5], w[6]));
                        for _ in 0..host {
                            s.step(raw);
                        }
                        let buttons: Vec<String> = o.get("buttons").map(|b| b.split(',').map(str::to_string).collect()).unwrap_or_default();
                        s.steps.push(Step::HoldRam { label, stick: (raw.0, raw.1), buttons, sym, offset, op: w[6].to_string(), value, timeout });
                    }
                    "until" => {
                        // hold SX SY until py ge|le V [cap N] [label ...]
                        assert_eq!(w[4], "py", "only py is a goal so far");
                        let ge = w[5] == "ge";
                        let v = num(6);
                        let o = parse_opts(&w[7..]);
                        let cap: u32 = o.get("cap").map_or(1200, |v| v.parse().unwrap());
                        let label = o.get("label").cloned().unwrap_or_else(|| format!("hold {} {} until py {} {v}", w[1], w[2], w[5]));
                        let mut done = 0u32;
                        let before = s.pos();
                        while done < cap && !(if ge { s.pos()[1] >= v } else { s.pos()[1] <= v }) {
                            s.step(raw);
                            done += 1;
                        }
                        if done >= cap {
                            eprintln!("{file}:{}: {label}: cap {cap} reached, Link at {:?}", n + 1, s.pos());
                            std::process::exit(1);
                        }
                        let after = s.pos();
                        s.push_hold(&label, raw, done, before, after);
                        println!("{label}: tick {} at {:?}", s.tick, s.pos());
                    }
                    other => panic!("{file}:{}: hold ... {other}", n + 1),
                }
            }
            "seek" => {
                // seek X Z [r R] [mode stop|walk] [timeout N] [buttons B,B] [until SYM[+OFF] OP V] [label TEXT]: the journey-side closed loop
                // (see Step::Seek); `until` also ends the leg when a guest RAM word compares (OP: eq ne ge le gt lt)
                let cut = w.iter().position(|x| *x == "label").unwrap_or(w.len());
                let ui = w[..cut].iter().position(|x| *x == "until");
                let until = ui.map(|i| {
                    let (sym, off) = split_sym(w[i + 1]);
                    let op = match w[i + 2] { "eq" => "==", "ne" => "!=", "ge" => ">=", "le" => "<=", "gt" => ">", "lt" => "<", o => panic!("seek until: op {o}") };
                    format!("i32({sym} + {off}) {op} {}", w[i + 3])
                });
                let rest: Vec<&str> = match ui { Some(i) => w[3..i].iter().chain(&w[i + 4..]).copied().collect(), None => w[3..].to_vec() };
                let o = parse_opts(&rest);
                let r: i32 = o.get("r").map_or(16, |v| v.parse().unwrap());
                let walk = o.get("mode").map_or(false, |m| m == "walk");
                let timeout: u32 = o.get("timeout").map_or(1500, |v| v.parse().unwrap());
                let buttons: Vec<String> = o.get("buttons").map_or(Vec::new(), |v| v.split(',').map(str::to_string).collect());
                let label = o.get("label").cloned().unwrap_or_else(|| format!("seek {} {}", w[1], w[2]));
                let (tx, tz) = (num(1), num(2));
                let s = sim.as_mut().expect("start first");
                let mut arrived = false;
                for _ in 0..timeout {
                    let [px, _, pz] = s.pos();
                    let (dx, dz) = (tx - px, tz - pz);
                    let dist = fixed::hypot(dx.clamp(-16000, 16000), dz.clamp(-16000, 16000));
                    if dist <= r {
                        arrived = true;
                        break;
                    }
                    let mag = if walk || dist <= SEEK_NEAR { 33 } else { 60 };
                    let raw = steer::stick_for(fixed::yaw_of(dx, dz), s.input_yaw(), mag);
                    s.step(raw);
                }
                if arrived {
                    println!("{label}: host arrives at tick {} at {:?}", s.tick, s.pos());
                } else {
                    println!("{label}: the host does not arrive in {timeout} ticks (at {:?}); the guest decides", s.pos());
                }
                s.steps.push(Step::Seek { label, x: tx, z: tz, r, walk, timeout, buttons, until });
            }
            "steer" => {
                // `until SYM[+OFF] OP V` (before any label): the leg ends on a guest RAM word (a door's offer, a grab), not on arrival
                let cut = w.iter().position(|x| *x == "label").unwrap_or(w.len());
                let until = w[..cut].iter().position(|x| *x == "until").map(|i| {
                    let (sym, off) = split_sym(w[i + 1]);
                    (sym, off, w[i + 2].to_string(), w[i + 3].parse::<i32>().unwrap())
                });
                let rest: Vec<&str> = match w[..cut].iter().position(|x| *x == "until") {
                    Some(i) => w[3..i].iter().chain(&w[i + 4..]).copied().collect(),
                    None => w[3..].to_vec(),
                };
                let o = parse_opts(&rest);
                let r: i32 = o.get("r").map_or(16, |v| v.parse().unwrap());
                let r = ((r + 7) / 8 * 8).clamp(8, 128);
                let mode = o.get("mode").map_or("stop", String::as_str);
                let (through, walk) = (mode == "through", mode == "walk");
                let timeout: u32 = o.get("timeout").map_or(1500, |v| v.parse().unwrap());
                let label = o.get("label").cloned().unwrap_or_else(|| format!("steer {} {}", w[1], w[2]));
                let (tx, tz) = (num(1), num(2));
                let s = sim.as_mut().expect("start first");
                // the host walks the same closed loop (the hook's arithmetic, steer.rs) against its own camera
                let mut arrived = false;
                for _ in 0..timeout {
                    let [px, _, pz] = s.pos();
                    let (dx, dz) = (tx - px, tz - pz);
                    let dist = fixed::hypot(dx.clamp(-16000, 16000), dz.clamp(-16000, 16000));
                    if dist <= r {
                        arrived = true;
                        break;
                    }
                    let mag = if through { if walk { 34 } else { 60 } } else { steer::magnitude(dist, walk) };
                    let raw = steer::stick_for(fixed::yaw_of(dx, dz), s.input_yaw(), mag);
                    s.step(raw);
                }
                if arrived {
                    println!("{label}: host arrives at tick {} at {:?}", s.tick, s.pos());
                } else {
                    println!("{label}: the host does not arrive in {timeout} ticks (at {:?}); the guest decides", s.pos());
                }
                s.steps.push(Step::Steer { label, x: tx, z: tz, r, through, walk, timeout, until });
            }
            "check" => {
                let s = sim.as_mut().expect("start first");
                let options = parse_opts(&w[4..]);
                let tol = options.get("tol").map_or(40, |v| v.parse().unwrap());
                let cam = options.get("yaw").map_or_else(|| s.input_yaw(), |v| v.parse().unwrap());
                let [px, _, pz] = s.pos();
                println!("check {}: host Link ({px},{pz}) vs ({},{}) tol {tol}", w[1], num(2), num(3));
                s.steps.push(Step::Check { name: w[1].to_string(), x: num(2), z: num(3), tol, cam: i32::from(cam) });
            }
            other => panic!("{file}:{}: unknown directive {other}", n + 1),
        }
    }
    let sim = sim.expect("no start");
    let mut out = String::new();
    out.push_str("# generated by tools/oot-walk from ");
    out.push_str(file);
    let steers = sim.steps.iter().any(|s| matches!(s, Step::Steer { .. }));
    let seeks = sim.steps.iter().any(|s| matches!(s, Step::Seek { .. }));
    // a walk with closed-loop legs writes loop bodies, whose timing keys are ticks too
    out.push_str(if steers || seeks { "; ticks mode\n# gate-lock: ticks nested\n" } else { "; ticks mode\n# gate-lock: ticks\n" });
    for s in &sim.steps {
        match s {
            Step::Hold { label, stick, ticks, from, to, z } => {
                let l1 = if *z { "press = [\"l1\"]\n" } else { "" };
                // The hold ends when Link reaches where the host had him (the axis he moved most along), so a different run speed does not
                // shift the later legs; the tick count stays the host's and the timeout is three times it.
                let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                let a = (0..3).max_by_key(|&i| d[i].abs()).unwrap();
                if d[a].abs() >= 30 {
                    let (op, margin) = if d[a] > 0 { ("ge", -8) } else { ("le", 8) };
                    let _ = write!(out, "\n[[step]]\nlabel = \"{label}\"\n{l1}lstick = [{}, {}]\nhold_until = {{ kind = \"ram\", sym = \"OOT_PLAYER_POS\", offset = {}, signed = true, op = \"{op}\", value = {} }}\ntimeout = {}\n", stick.0, stick.1, a * 4, to[a] + margin, ticks * 3 + 30);
                } else {
                    let _ = write!(out, "\n[[step]]\nlabel = \"{label}\"\n{l1}lstick = [{}, {}]\nhold = {ticks}\n", stick.0, stick.1);
                }
            }
            Step::HoldRam { label, stick, buttons, sym, offset, op, value, timeout } => {
                let held = if buttons.is_empty() { String::new() } else { format!("press = [{}]\n", buttons.iter().map(|b| format!("\"{b}\"")).collect::<Vec<_>>().join(", ")) };
                let _ = write!(out, "\n[[step]]\nlabel = \"{label}\"\n{held}lstick = [{}, {}]\nhold_until = {{ kind = \"ram\", sym = \"{sym}\", offset = {offset}, signed = true, op = \"{op}\", value = {value} }}\ntimeout = {timeout}\n", stick.0, stick.1);
            }
            Step::WaitRam { label, sym, offset, op, value, timeout } => {
                let _ = write!(out, "\n[[step]]\nlabel = \"{label}\"\nwait_until = {{ kind = \"ram\", sym = \"{sym}\", offset = {offset}, signed = true, op = \"{op}\", value = {value} }}\ntimeout = {timeout}\n");
            }
            Step::Press { label, buttons, stick, hold, wait } => {
                let list: Vec<String> = buttons.iter().map(|b| format!("\"{b}\"")).collect();
                let _ = write!(out, "\n[[step]]\nlabel = \"{label}\"\npress = [{}]\nlstick = [{}, {}]\nhold = {hold}\nwait = {wait}\n", list.join(", "), stick.0, stick.1);
            }
            Step::Wait { label, ticks, z } => {
                let l1 = if *z { "press = [\"l1\"]\n" } else { "" };
                let _ = write!(out, "\n[[step]]\nlabel = \"{label}\"\n{l1}lstick = [128, 128]\nhold = {ticks}\n");
            }
            Step::Raw { text } => {
                let _ = write!(out, "\n{}\n", text.trim_matches('\n'));
            }
            Step::Seek { label, x, z, r, walk, timeout, buttons, until } => {
                let _ = write!(out, "{}", seek_steps(label, *x, *z, *r, *walk, *timeout, buttons, until.as_deref()));
            }
            Step::Steer { label, x, z, r, through, walk, timeout, until } => {
                let mut buttons = vec!["r1"];
                let n = r / 8 - 1;
                for (bit, name) in [(1, "up"), (2, "right"), (4, "down"), (8, "left")] {
                    if n & bit != 0 {
                        buttons.push(name);
                    }
                }
                if *through {
                    buttons.push("l1");
                }
                if *walk {
                    buttons.push("l2");
                }
                let list: Vec<String> = buttons.iter().map(|b| format!("\"{b}\"")).collect();
                let ([xl, xh], [zl, zh]) = ((*x as i16).to_le_bytes(), (*z as i16).to_le_bytes());
                let here = match until {
                    Some((sym, off, op, v)) => {
                        let op = match op.as_str() { "eq" => "==", "ne" => "!=", "ge" => ">=", "le" => "<=", o => panic!("op {o}") };
                        format!("i32({sym} + {off}) {op} {v}")
                    }
                    None => format!("i32(OOT_STEER) == 2 && i32(OOT_STEER + 8) == {x} && i32(OOT_STEER + 12) == {z}"),
                };
                let _ = write!(
                    out,
                    "\n[[step]]\nlabel = \"{label}: steer to ({x}, {z}) within {r}\"\nuntil = {{ kind = \"expr\", expr = \"{here}\" }}\nmax_iter = 16\ntimeout = {timeout}\n\
                     [[step.body]]\nlstick = [128, 128]\nother = {{ press = [{}], lstick = [{xl}, {xh}], rstick = [{zl}, {zh}] }}\n\
                     hold_until = {{ kind = \"expr\", expr = \"({here}) || i32(OOT_MESSAGE_STATE) != 0\" }}\ntimeout = {timeout}\n\
                     [[step.body]]\nblock = \"read-text\"\nwhen = {{ kind = \"ram\", sym = \"OOT_MESSAGE_STATE\", offset = 0, signed = true, op = \"ne\", value = 0 }}\n",
                    list.join(", ")
                );
            }
            Step::Probe { name, extra } => {
                let _ = write!(out, "\n[[step]]\ncheckpoint = \"{name}\"\ngolden = false\n");
                for (sym, off, note) in [("OOT_PLAYER_POS", 0, "x"), ("OOT_PLAYER_POS", 4, "y"), ("OOT_PLAYER_POS", 8, "z"), ("OOT_CAMERA_YAW", 0, "camera yaw"), ("OOT_PLAYER_HEALTH", 0, "health"), ("OOT_PLAYER_HEALTH", 8, "action")]
                    .into_iter()
                    .map(|(s, o, n)| (s.to_string(), o, n.to_string()))
                    .chain(extra.iter().map(|(s, o)| (s.clone(), *o, format!("{s}+{o}"))))
                {
                    let _ = write!(out, "[[step.assert]]\nkind = \"ram\"\nsym = \"{sym}\"\noffset = {off}\nsigned = true\nop = \"between\"\nvalue = 1\nvalue_hi = 2\nnote = \"probe {note}\"\n");
                }
            }
            Step::Check { name, x, z, tol, cam } => {
                let _ = write!(
                    out,
                    "\n[[step]]\ncheckpoint = \"{name}\"\ngolden = false\n\
                     [[step.assert]]\nkind = \"ram\"\nsym = \"OOT_PLAYER_POS\"\noffset = 0\nsigned = true\nop = \"between\"\nvalue = {}\nvalue_hi = {}\nnote = \"rehearsed x\"\n\
                     [[step.assert]]\nkind = \"ram\"\nsym = \"OOT_PLAYER_POS\"\noffset = 8\nsigned = true\nop = \"between\"\nvalue = {}\nvalue_hi = {}\nnote = \"rehearsed z\"\n",
                    x - tol,
                    x + tol,
                    z - tol,
                    z + tol
                );
                if cam.abs() < 29000 {
                    let _ = write!(out, "[[step.assert]]\nkind = \"ram\"\nsym = \"OOT_CAMERA_YAW\"\nsigned = true\nop = \"between\"\nvalue = {}\nvalue_hi = {}\nnote = \"rehearsed camera yaw\"\n", cam - 3000, cam + 3000);
                }
            }
        }
    }
    if steers {
        // read a text that opens on a closed-loop leg: A on each page once it is fully shown, until the box closes
        out.push_str("\n[[block]]\nname = \"read-text\"\n\n[[block.step]]\nlabel = \"a text is open: A on each page once it is fully shown, until the box closes\"\n\
            until = { kind = \"ram\", sym = \"OOT_MESSAGE_STATE\", offset = 0, signed = true, op = \"eq\", value = 0 }\nmax_iter = 24\ntimeout = 6000\n\
            [[block.step.body]]\nwait_until = { kind = \"expr\", expr = \"i32(OOT_MESSAGE_STATE + 20) == 1 || i32(OOT_MESSAGE_STATE) == 0\" }\ntimeout = 1500\n\
            [[block.step.body]]\nwhen = { kind = \"expr\", expr = \"i32(OOT_MESSAGE_STATE) != 0 && i32(OOT_MESSAGE_STATE + 20) == 1\" }\n\
            [[block.step.body.body]]\npress = [\"cross\"]\nhold_until = { kind = \"ram\", sym = \"OOT_MESSAGE_STATE\", offset = 20, signed = true, op = \"eq\", value = 0 }\ntimeout = 20\n");
    }
    println!("{} ticks, {} steps", sim.tick, sim.steps.len());
    match args.get(2) {
        Some(path) => std::fs::write(path, out).unwrap(),
        None => print!("{out}"),
    }
}

#[test]
fn merged_solid_respects_the_actor_scale() {
    // Minimal COL v2 scene and one marker vertex, including the four-byte tail.
    let mut scene = [0u8; 20];
    scene[..4].copy_from_slice(b"COL\x02");
    let mut solid = [0u8; 28];
    solid[..4].copy_from_slice(b"COL\x02");
    solid[4] = 1;
    solid[16..18].copy_from_slice(&1200i16.to_le_bytes());
    for (recip, x) in [(100, -623), (10, -515), (1, 565)] {
        let merged = merge_solid(&scene, &solid, [-635, -820, 0], 0, recip);
        assert_eq!(i16::from_le_bytes([merged[16], merged[17]]), x);
    }
}

#[test]
fn full_size_block_stands_above_the_lower_shelf() {
    let mut scene = [0u8; 20];
    scene[..4].copy_from_slice(b"COL\x02");
    let block = oot_player_check::dyna_pool::push_block_image(30);
    let merged = merge_solid(&scene, &block, [-365, -875, -290], 0, 1);
    let vertices = merged[16..64].chunks_exact(6);
    let heights = vertices.map(|v| i16::from_le_bytes([v[2], v[3]]));
    assert_eq!(heights.clone().min(), Some(-905));
    assert_eq!(heights.max(), Some(-845));
}

#[test]
#[should_panic(expected = "reciprocal scale must be positive")]
fn reject_zero_solid_scale() {
    merge_solid(&[], &[], [0; 3], 0, 0);
}
