//! Scratch: water boxes of a scene (OOT_SCENE).
use oot_player_check::collision::Col;
fn main() {
    let root = std::env::var("OOT_ROUTE_DATA").unwrap();
    let scene = std::env::var("OOT_SCENE").unwrap_or("ydan_scene".into());
    let raw = std::fs::read(format!("{root}/scenes/{scene}.col")).unwrap();
    let w: Vec<u32> = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    let b = unsafe { core::slice::from_raw_parts(w.as_ptr().cast::<u8>(), w.len() * 4) };
    let col = Col::new(b).unwrap();
    for (i, wb) in col.water_boxes().iter().enumerate() { println!("{i}: {:?} room {} disabled {} bgcam {}", (wb.x_min, wb.y_surface, wb.z_min, wb.x_length, wb.z_length), wb.props & 0x3f, (wb.props >> 6) & 1, wb.props >> 7); }
}
