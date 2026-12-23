//! Pose equality of the packed clip banks: for every .skm in a data directory cooked with --pack-clips and the same file cooked without it,
//! every frame of every clip from `Skm::frame` (the game's reader) must be equal.
//! `cargo run --release --example packed_banks -- <packed data dir> <raw data dir>`
use oot_player_check::skeleton::Skm;
fn aligned(path: &std::path::Path) -> Vec<u32> {
    let raw = std::fs::read(path).unwrap();
    assert_eq!(raw.len() % 4, 0, "{path:?}");
    raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn bytes(words: &[u32]) -> &[u8] {
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) }
}
fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "skm") {
            out.push(p);
        }
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (packed_dir, raw_dir) = (std::path::Path::new(&args[1]), std::path::Path::new(&args[2]));
    let mut files = Vec::new();
    walk(packed_dir, &mut files);
    files.sort();
    let (mut banks, mut frames, mut packed_clips) = (0, 0, 0);
    for file in files {
        let rel = file.strip_prefix(packed_dir).unwrap();
        let (p, r) = (aligned(&file), aligned(&raw_dir.join(rel)));
        let (pb, rb) = (Skm::new(bytes(&p)).unwrap_or_else(|| panic!("{rel:?}: packed bank rejected")), Skm::new(bytes(&r)).unwrap());
        assert_eq!(pb.num_anims, rb.num_anims, "{rel:?}");
        for a in 0..pb.num_anims as usize {
            packed_clips += usize::from(pb.anims()[a].flags & 2 != 0);
            assert_eq!(pb.anims()[a].frame_count, rb.anims()[a].frame_count, "{rel:?} clip {a}");
            for f in 0..pb.anims()[a].frame_count as usize {
                // Hold two frames at once, as Skm::compute does.
                let (x, y) = (pb.frame(a, f).unwrap(), pb.frame(a, (f + 1) % pb.anims()[a].frame_count as usize).unwrap());
                assert_eq!(x, rb.frame(a, f).unwrap(), "{rel:?} clip {a} frame {f}");
                assert_eq!(y, rb.frame(a, (f + 1) % rb.anims()[a].frame_count as usize).unwrap(), "{rel:?} clip {a} next frame {f}");
                frames += 1;
            }
        }
        banks += 1;
    }
    println!("packed_banks: {banks} banks, {packed_clips} packed clips, {frames} frames equal");
}
