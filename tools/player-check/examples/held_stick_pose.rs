//! The held Deku Stick's pose against the retail capture (oot-gohma, N64 room 3 of the Deku Tree): in the idle with the stick out the
//! tip is 69.0 above Link's feet and 24.9 ahead of them (+19.9 x, +15.0 z), the left hand 22.5 above. The idle clip is
//! `gPlayerAnim_link_fighter_wait_long` (animation type 3); the free-hands idle puts the tip 40 up and 43 out.
//! `OOT_ROUTE_DATA=data cargo run --release --example held_stick_pose`
use oot_player_check::{
    collision::Col,
    player::{Input, Player},
    player_items, skeleton::{Pose, Skm},
};
fn aligned(raw: &[u8]) -> Vec<u32> {
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] { unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) } }
/// COL v2: a flat floor at y = 0.
fn floor() -> Vec<u8> {
    let verts: [[i16; 3]; 4] = [[-500, 0, -500], [500, 0, -500], [500, 0, 500], [-500, 0, 500]];
    let polys: [[i16; 8]; 2] = [[0, 1, 2, 0, 0, 32767, 0, 0], [0, 2, 3, 0, 0, 32767, 0, 0]];
    let mut b = b"COL\x02".to_vec();
    for v in [4u16, 2, 0] { b.extend(v.to_le_bytes()); }
    b.extend(0i16.to_le_bytes()); b.extend(120i16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    for v in verts { for c in v { b.extend(c.to_le_bytes()); } }
    while b.len() % 4 != 0 { b.push(0); }
    for p in polys { for c in p { b.extend(c.to_le_bytes()); } }
    b.extend(0u32.to_le_bytes()); b.extend(0u32.to_le_bytes());
    b.extend(0u16.to_le_bytes()); b.extend(0u16.to_le_bytes());
    b
}
/// Tip height, tip horizontal distance squared and left hand height against the feet, for a clip at a frame.
fn measure(skm: &Skm, clip: u8, frame: usize) -> (i32, i32, i32) {
    let mut pose = Pose::new();
    pose.root_scale = 2621; // CHILD_LINK_ROOT_SCALE
    assert!(pose.compute_q12(skm, clip as usize, (frame as u32) << 12, &psx_gte::math::Mat3I16::IDENTITY));
    let feet = [0, 0, 0];
    let tip = player_items::tip(feet, pose.pos[15], &pose.rot[15].m, 4096);
    let hand = player_items::hand_point(feet, pose.pos[15], &pose.rot[15].m, 0);
    (tip[1], tip[0] * tip[0] + tip[2] * tip[2], hand[1])
}
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let s = aligned(&std::fs::read(format!("{root}/link.skm")).unwrap());
    let skm = Skm::new(bytes(&s)).unwrap();
    for (name, clip) in [("free idle", 0u8), ("fighter_wait_long", 26)] {
        let n = skm.anims()[clip as usize].frame_count as usize;
        let rows: Vec<_> = (0..n).map(|f| measure(&skm, clip, f)).collect();
        let (lo, hi) = (rows.iter().map(|r| r.0).min().unwrap(), rows.iter().map(|r| r.0).max().unwrap());
        let (dlo, dhi) = (rows.iter().map(|r| r.1).min().unwrap(), rows.iter().map(|r| r.1).max().unwrap());
        let (hlo, hhi) = (rows.iter().map(|r| r.2).min().unwrap(), rows.iter().map(|r| r.2).max().unwrap());
        println!("{name}: {n} frames, tip y {lo}..{hi}, tip dist^2 {dlo}..{dhi} (dist {:.1}..{:.1}), hand y {hlo}..{hhi}; frame 0 {:?}",
            (dlo as f64).sqrt(), (dhi as f64).sqrt(), rows[0]);
        if clip == 26 {
            // Retail: tip 69.0 up and 24.9 out (621 squared), left hand 22.5 up; the clip's frames bracket all three.
            assert!(lo >= 64 && hi >= 68 && hi <= 70, "tip height {lo}..{hi}");
            assert!(dlo <= 621 && dhi >= 621, "tip distance squared {dlo}..{dhi}");
            assert!(hlo >= 20 && hhi >= 22 && hhi <= 23, "hand height {hlo}..{hhi}");
        } else {
            assert!(hi < 50 && dlo > 1500, "the free idle is the 40 up, 43 out the old port had");
        }
    }
    // The stance chain: a Player with the stick out idles on the fighter clip, and runs and walks on its own clips.
    if std::env::var_os("OOT_STICK_FRAMES").is_some() {
        for clip in [26u8, 27, 2] {
            for f in 0..6 {
                let mut pose = Pose::new();
                pose.root_scale = 2621;
                pose.compute_q12(&skm, clip as usize, (f as u32) << 12, &psx_gte::math::Mat3I16::IDENTITY);
                println!("clip {clip} frame {f}: pos0 {:?} pos15 {:?} root {:?} rot15 {:?}", pose.pos[0], pose.pos[15], pose.root, pose.rot[15].m);
            }
        }
    }
    if std::env::var_os("OOT_STICK_SEARCH").is_some() {
        for clip in 0..skm.anims().len() {
            for f in 0..skm.anims()[clip].frame_count as usize {
                let m = measure(&skm, clip as u8, f);
                if (62..=64).contains(&m.0) && (800..=880).contains(&m.1) { println!("clip {clip} frame {f}: {m:?}"); }
            }
        }
    }
    if std::env::var_os("OOT_STICK_RANGES").is_some() {
        for clip in [0u8, 1, 2, 26, 27, 28] {
            let n = skm.anims()[clip as usize].frame_count as usize;
            let rows: Vec<_> = (0..n).map(|f| measure(&skm, clip, f)).collect();
            let r = |g: fn(&(i32, i32, i32)) -> i32| (rows.iter().map(g).min().unwrap(), rows.iter().map(g).max().unwrap());
            println!("range clip {clip}: tip y {:?} dist2 {:?} hand y {:?}", r(|x| x.0), r(|x| x.1), r(|x| x.2));
        }
    }
    let c = aligned(&floor());
    let col = Col::new(bytes(&c)).expect("synthetic floor");
    let mut p = Player::new([0, 0, 0], 0);
    let col = Some(&col);
    p.set_item_action(6, true);
    for _ in 0..3 { p.update(&Input::default(), 0, col, &skm); }
    assert_eq!(p.anim.anim, 26, "idle with the stick out is fighter_wait_long");
    for _ in 0..30 { p.update(&Input { stick_y: 70, ..Input::default() }, 0, col, &skm); }
    assert!(p.anim.anim == 27 || p.anim.anim == 28, "moving with the stick out walks or runs on the fighter clips: {}", p.anim.anim);
    p.set_item_action(0, true);
    for _ in 0..3 { p.update(&Input { stick_y: 70, ..Input::default() }, 0, col, &skm); }
    assert!(p.anim.anim == 1 || p.anim.anim == 2, "the stick away, the free clips again: {}", p.anim.anim);
    for _ in 0..80 { p.update(&Input::default(), 0, col, &skm); }
    assert_eq!(p.anim.anim, 0, "and the free idle");
    println!("stance chain ok");
}
