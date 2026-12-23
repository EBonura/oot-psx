//! OOT_COL=data/scenes/ydan_scene.col. Follow the tunnel back onto room 3's upper shelf.
use oot_player_check::{collision::Col, followcam::FollowCam};

fn main() {
    let bytes = std::fs::read(std::env::var("OOT_COL").unwrap()).unwrap();
    let col = Col::new(&bytes).unwrap();
    let mut cam = FollowCam::new([-1000, -820, 1], 16384);
    for (x, z, expected, frames) in [(-1000, 1, 30, 24), (-908, 1, 62, 1), (-800, -40, 62, 6), (-800, 40, 62, 6)] {
        // Subj4 only projects moving players once its initial zoom ends.
        let floor = col.entity_floor(x, -770, z).unwrap();
        let request = col.bgcam_setting(floor.1).unwrap();
        assert_eq!(request, expected);
        for tick in 1..=frames {
            let pos_x = if expected == 30 { x + tick } else { x };
            let floor = col.entity_floor(pos_x, -770, z).unwrap();
            assert_eq!(col.bgcam_setting(floor.1), Some(request));
            cam.update([pos_x, floor.0, z], 16384, Some(floor), false, Some(&col), request);
            let snap = cam.crawl_snap.take();
            if expected != 30 || tick == frames {
                assert_eq!(snap.is_some(), expected == 30, "x={x} z={z} tick={tick} snap={snap:?}");
            }
            assert!(cam.setting_is(expected));
        }
        println!("x={x} z={z} setting={expected} frames={frames}");
    }
}
