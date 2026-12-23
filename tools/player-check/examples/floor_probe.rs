//! Print the floor under a list of x,z points (Deku Tree scene): floor_probe x,z[;x,z] [probe_y]
use oot_player_check::collision::Col;
fn main() {
    let raw = std::fs::read(format!("{}/scenes/ydan_scene.col", std::env::var("OOT_ROUTE_DATA").unwrap())).unwrap();
    let words: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    let col = Col::new(unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }).unwrap();
    let a: Vec<String> = std::env::args().skip(1).collect();
    let py: i32 = a.get(1).map_or(2000, |v| v.parse().unwrap());
    for pt in a[0].split(';') {
        let c: Vec<i32> = pt.split(',').map(|v| v.parse().unwrap()).collect();
        println!("{:?} -> {:?}", c, col.entity_floor(c[0], py, c[1]));
    }
}
