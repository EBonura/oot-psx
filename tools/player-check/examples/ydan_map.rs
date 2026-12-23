//! Diagnostic: top-down ASCII map of a scene's floors (Deku Tree), plus special wall polys. OOT_COL=<scene.col>
use oot_player_check::collision::Col;
fn main() {
    let raw = std::fs::read(std::env::var("OOT_COL").unwrap()).unwrap();
    let w: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    let by: &[u8] = unsafe { core::slice::from_raw_parts(w.as_ptr().cast(), w.len() * 4) };
    let col = Col::new(by).unwrap();
    let (x0, x1, z0, z1, step) = std::env::var("OOT_BOX").ok().map(|v| { let p: Vec<i32> = v.split(',').map(|s| s.parse().unwrap()).collect(); (p[0], p[1], p[2], p[3], p[4]) }).unwrap_or((-1000i32, 1000, -1000, 1000, 25));
    let probe_y: i32 = std::env::var("OOT_Y").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    println!("floor under y={probe_y}; digit = floor height / 50 (clamped), '.' none");
    let mut z = z0;
    while z <= z1 {
        let mut line = String::new();
        let mut x = x0;
        while x <= x1 {
            let c = match col.entity_floor(x, probe_y, z) {
                Some((h, _)) => {
                    let d = (h as f32 / 50.0).round() as i32;
                    if d < 0 { char::from(b'a' + ((-d).min(25)) as u8 - 0) } else { char::from_digit((d.min(35)) as u32, 36).unwrap() }
                }
                None => '.',
            };
            line.push(c);
            x += step;
        }
        println!("{z:5} {line}");
        z += step;
    }
    println!("x from {x0} step {step}");
    for (i, p) in col.polys().iter().enumerate() {
        let s = col.surface(i as u16);
        let t = s.wall_type();
        if t != 0 && p.ny.abs() < 16000 {
            let vs = col.vertices();
            let v = [vs[(p.v0 & 0x1fff) as usize], vs[(p.v1 & 0x1fff) as usize], vs[(p.v2 & 0x1fff) as usize]];
            let (xs, ys, zs): (Vec<i32>, Vec<i32>, Vec<i32>) = (v.iter().map(|a| a.x as i32).collect(), v.iter().map(|a| a.y as i32).collect(), v.iter().map(|a| a.z as i32).collect());
            println!("wall type {t} poly {i}: x {}..{} y {}..{} z {}..{} n=({},{},{})", xs.iter().min().unwrap(), xs.iter().max().unwrap(), ys.iter().min().unwrap(), ys.iter().max().unwrap(), zs.iter().min().unwrap(), zs.iter().max().unwrap(), p.nx, p.ny, p.nz);
        }
    }
}
