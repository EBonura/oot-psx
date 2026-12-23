//! Where a scene's floors name a bgcam: prints the XZ box (and floor heights) of the floors of each bgcam index found on a grid.
//! OOT_COL=data/scenes/spot04_scene.col X0 X1 Z0 Z1 STEP Y
use oot_player_check::collision::Col;
fn main() {
    let a: Vec<i32> = std::env::args().skip(1).map(|v| v.parse().unwrap()).collect();
    let bytes = std::fs::read(std::env::var("OOT_COL").unwrap()).unwrap();
    let col = Col::new(&bytes).unwrap();
    let mut boxes: std::collections::BTreeMap<u32, [i32; 6]> = Default::default();
    let mut x = a[0];
    while x <= a[1] {
        let mut z = a[2];
        while z <= a[3] {
            if let Some((y, poly)) = col.entity_floor(x, a[5], z) {
                let b = boxes.entry(col.surface(poly).bgcam_index()).or_insert([x, x, z, z, y, y]);
                *b = [b[0].min(x), b[1].max(x), b[2].min(z), b[3].max(z), b[4].min(y), b[5].max(y)];
            }
            z += a[4];
        }
        x += a[4];
    }
    if let Ok(n) = std::env::var("OOT_POLYS") {
        for p in 0..n.parse::<u16>().unwrap() {
            let k = col.surface(p).bgcam_index();
            if k == 7 || k == 8 { println!("poly {p} bgcam {k} normal {:?}", col.normal(p)); }
        }
    }
    for (k, b) in boxes {
        println!("bgcam {k} setting {:?}: x {}..{} z {}..{} y {}..{}", col.bgcam_setting_at(k as usize), b[0], b[1], b[2], b[3], b[4], b[5]);
    }
}
