//! Print the climbable wall polys (wall flags 2: vine or ladder, 8: free climb) of the Deku Tree scene within R units of x,z: wall_probe x z r
use oot_player_check::collision::Col;
fn main() {
    let raw = std::fs::read(format!("{}/scenes/ydan_scene.col", std::env::var("OOT_ROUTE_DATA").unwrap())).unwrap();
    let words: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    let col = Col::new(unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }).unwrap();
    let a: Vec<i32> = std::env::args().skip(1).map(|v| v.parse().unwrap()).collect();
    let (x, z, r) = (a[0], a[1], a[2]);
    let vs = col.vertices();
    for (i, p) in col.polys().iter().enumerate() {
        let f = col.surface(i as u16).wall_flags().unwrap_or(0);
        if f & 10 == 0 { continue; }
        let t = [vs[(p.v0 & 0x1fff) as usize], vs[(p.v1 & 0x1fff) as usize], vs[(p.v2 & 0x1fff) as usize]];
        let cx = t.iter().map(|v| v.x as i32).sum::<i32>() / 3;
        let cz = t.iter().map(|v| v.z as i32).sum::<i32>() / 3;
        if (cx - x).abs() > r || (cz - z).abs() > r { continue; }
        let (lx, hx) = (t.iter().map(|v| v.x as i32).min().unwrap(), t.iter().map(|v| v.x as i32).max().unwrap());
        let (lz, hz) = (t.iter().map(|v| v.z as i32).min().unwrap(), t.iter().map(|v| v.z as i32).max().unwrap());
        let (ly, hy) = (t.iter().map(|v| v.y as i32).min().unwrap(), t.iter().map(|v| v.y as i32).max().unwrap());
        println!("poly {i} flags {f} normal {:?} x {lx}..{hx} z {lz}..{hz} y {ly}..{hy} centre ({}, {})", col.normal(i as u16), (lx + hx) / 2, (lz + hz) / 2);
    }
}
