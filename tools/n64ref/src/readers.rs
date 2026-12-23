//! RDRAM readers: csframe, find-cam, posframe, print-rider, rider-mount.
//! See README_ramdump.md for how a dump is taken and where each offset comes from.

use crate::ram::{fail, ff, valid, Ram, ACTORCAT_BG, ACTORCAT_PLAYER, CSCTX, EN_HORSE_ID, PLAY};

/// The N64's live cutscene-script frame counter (csCtx.curFrame): +1 per VI
/// frame means 60 fps, +1 per 3 means 20 fps.
pub fn csframe(r: &Ram, tag: &str) {
    println!("emu={tag} csCtx.state={} csCtx.curFrame={}", r.u16(CSCTX), r.u16(CSCTX + 0x10));
}

/// Locate the OoT Camera struct by its structural signature: unit `up`, fov in
/// range, eye near eyeNext, and field-sized coordinates. The struct is searched
/// at every 4-byte slot (at@+0x50 is float index 0 of the window, eye@+0x5C,
/// up@+0x68, eyeNext@+0x74, fov@+0xFC).
pub fn find_cam(path: &str, tag: &str) {
    let data = std::fs::read(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    if data.len() % 4 != 0 {
        fail("cannot view the dump as f32: size is not a multiple of 4");
    }
    let arr: Vec<f64> = data.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64).collect();
    let n = arr.len();
    if n < 44 {
        return;
    }
    for i in 0..n - 44 {
        let s = |k: usize| arr[i + k];
        let (ax, ay, az, ex, ey, ez) = (s(0), s(1), s(2), s(3), s(4), s(5));
        let (ux, uy, uz, nx, ny, nz, fov) = (s(6), s(7), s(8), s(9), s(10), s(11), s(43));
        let upm = (ux * ux + uy * uy + uz * uz).sqrt();
        let end = ((ex - nx) * (ex - nx) + (ey - ny) * (ey - ny) + (ez - nz) * (ez - nz)).sqrt();
        let ead = ((ex - ax) * (ex - ax) + (ey - ay) * (ey - ay) + (ez - az) * (ez - az)).sqrt();
        let m = ax.is_finite()
            && ex.is_finite()
            && ux.is_finite()
            && fov.is_finite()
            && upm > 0.85
            && upm < 1.15
            && fov > 30.0
            && fov < 90.0
            && end < 400.0
            && ead > 5.0
            && ead < 9000.0
            && uy > 0.7
            && ax.abs() + az.abs() > 2000.0;
        if m {
            println!(
                "{tag}: N64 eye=({},{},{}) at=({},{},{}) fov={} up=({},{},{})",
                ff(ex, 0, 1),
                ff(ey, 0, 1),
                ff(ez, 0, 1),
                ff(ax, 0, 1),
                ff(ay, 0, 1),
                ff(az, 0, 1),
                ff(fov, 0, 1),
                ff(ux, 0, 2),
                ff(uy, 0, 2),
                ff(uz, 0, 2),
            );
        }
    }
}

/// En_Horse (Epona) world position and heading plus the cutscene frame.
pub fn posframe(r: &Ram, tag: &str) {
    let horse = r.find_in_cat(ACTORCAT_BG, EN_HORSE_ID);
    let cf = r.u16(PLAY + 0x1D64 + 0x10);
    if valid(horse) {
        let (x, y, z) = (r.f32(horse + 0x24), r.f32(horse + 0x28), r.f32(horse + 0x2C));
        let roty = r.s16(horse + 0x24 + 0x0C + 0x02);
        println!(
            "emu={tag} cf={cf} EPONA=({},{},{}) rotY={:#06x}",
            ff(x, 8, 1),
            ff(y, 7, 1),
            ff(z, 8, 1),
            roty & 0xFFFF
        );
    } else {
        println!("emu={tag} cf={cf} EPONA=(not present)");
    }
}

fn dump_skel(r: &Ram, name: &str, skel: u32, limbs: u32) {
    let lc = r.u8(skel) as u32;
    let cur = r.f32(skel + 0x18);
    let jt = r.u32(skel + 0x20);
    println!("\n{name}: limbCount={lc} curFrame={} jointTable=0x{jt:08x}", ff(cur, 0, 3));
    if !valid(jt) {
        println!("  (jointTable ptr not in RDRAM)");
        return;
    }
    let n = lc.min(limbs) + 1;
    for i in 0..n {
        let b = jt + i * 6;
        let (x, y, z) = (r.s16(b), r.s16(b + 2), r.s16(b + 4));
        let tag = if i == 0 { "root.translation".to_string() } else { format!("limb[{}]", i - 1) };
        println!("  {tag:16} ({x:7},{y:7},{z:7})");
    }
}

/// Live rider skeleton (Player + En_Horse jointTable and curFrame).
pub fn print_rider(r: &Ram) {
    let player = r.first_in_cat(ACTORCAT_PLAYER);
    if valid(player) {
        println!("PLAYER actor @0x{player:08x} id=0x{:04x}", r.actor_id(player));
        dump_skel(r, "PLAYER skelAnime", player + 0x1A4, 21);
    } else {
        println!("PLAYER not found in ACTORCAT_PLAYER list");
    }
    let horse = r.find_in_cat(ACTORCAT_BG, EN_HORSE_ID);
    if valid(horse) {
        println!("\nEN_HORSE actor @0x{horse:08x}");
        dump_skel(r, "EN_HORSE skin.skelAnime", horse + 0x19C, 47);
    } else {
        println!("En_Horse not found in ACTORCAT_BG list");
    }
}

type V3 = (f64, f64, f64);

fn vec3f(r: &Ram, a: u32) -> V3 {
    (r.f32(a), r.f32(a + 4), r.f32(a + 8))
}

fn fmt_vec(v: V3) -> String {
    format!("({},{},{})", ff(v.0, 8, 2), ff(v.1, 8, 2), ff(v.2, 8, 2))
}

/// Player/horse mount placement: player.world.pos should equal
/// horse.world.pos + horse.riderPos + (0, -27, 0).
pub fn rider_mount(r: &Ram, tag: &str) {
    let cf = r.u16(PLAY + 0x1D64 + 0x10);
    let player = r.first_in_cat(ACTORCAT_PLAYER);
    let horse = r.find_in_cat(ACTORCAT_BG, EN_HORSE_ID);
    println!("N64RID emu={tag} cf={cf}");
    if !valid(player) {
        println!("  PLAYER not found");
        return;
    }
    if !valid(horse) {
        println!("  EN_HORSE not found");
        return;
    }
    let ppos = vec3f(r, player + 0x24);
    let hpos = vec3f(r, horse + 0x24);
    let rider = vec3f(r, horse + 0x248);
    let formula = (hpos.0 + rider.0, hpos.1 + rider.1 - 27.0, hpos.2 + rider.2);
    let delta = (ppos.0 - formula.0, ppos.1 - formula.1, ppos.2 - formula.2);
    println!(
        "  PLAYER actor=0x{player:08x} world={} worldYaw=0x{:04x} shapeYaw=0x{:04x} curFrame={}",
        fmt_vec(ppos),
        r.s16(player + 0x32) & 0xFFFF,
        r.s16(player + 0xB6) & 0xFFFF,
        ff(r.f32(player + 0x1A4 + 0x18), 0, 3)
    );
    println!(
        "  HORSE  actor=0x{horse:08x} world={} riderPos={} worldYaw=0x{:04x} shapeYaw=0x{:04x} curFrame={} skinCur={} scale={}",
        fmt_vec(hpos),
        fmt_vec(rider),
        r.s16(horse + 0x32) & 0xFFFF,
        r.s16(horse + 0xB6) & 0xFFFF,
        ff(r.f32(horse + 0x214), 0, 3),
        ff(r.f32(horse + 0x19C + 0x18), 0, 3),
        fmt_vec(vec3f(r, horse + 0x50))
    );
    println!("  FORMULA playerFromHorse={} deltaPlayerMinusFormula={}", fmt_vec(formula), fmt_vec(delta));
}
