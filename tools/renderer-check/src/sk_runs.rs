include!(concat!(env!("OUT_DIR"), "/sk_runs.rs"));

/// Compare with the old unpacked (matrix, exclusive end) representation.
/// Keep all calls in one test because the guest cache is single-threaded.
#[test]
fn cached_runs_match_unpacked_ranges_and_expire_with_triangle_checks() {
    use crate::skeleton::{Tri, MAX_LIMBS};
    let mut key = 0;
    for nv in 0..=256 {
        for groups in 1..=8 {
            key += 1;
            let slot = sk_run_slot(key);
            let tags: Vec<_> = (0..nv)
                .map(|k| match k * groups / nv {
                    1 => 255,
                    n => n as u8,
                })
                .collect();
            let mut old = Vec::new();
            for (j, &tag) in tags.iter().enumerate() {
                let m = usize::from(tag).min(MAX_LIMBS - 1);
                if old.last().map(|&(matrix, _)| matrix) != Some(m) {
                    old.push((m, j + 1));
                } else {
                    old.last_mut().unwrap().1 = j + 1;
                }
            }
            for _ in 0..2 {
                let n = sk_runs(slot, 0, &tags, nv, MAX_LIMBS);
                if old.len() > 6 {
                    assert_eq!(n, SK_RUNS_SCAN);
                } else {
                    assert_eq!(n, old.len());
                    for (r, &expected) in old.iter().enumerate() {
                        assert_eq!(sk_cached_run(slot, 0, r), expected);
                    }
                }
            }
        }
    }

    let triangle = [Tri {
        v0: 0,
        v1: 1,
        v2: 2,
        tex_id: 0,
    }];
    for frame in 0..25 {
        for actor in 1..=7 {
            let slot = sk_run_slot(key + actor);
            if frame > 0 {
                assert_eq!(unsafe { SK_RUN_N[slot][1] }, 1);
                assert_eq!(unsafe { SK_TRI_OK[slot][1] }, 1);
            }
            assert_eq!(sk_runs(slot, 1, &[actor as u8; 3], 3, MAX_LIMBS), 1);
            assert_eq!(sk_cached_run(slot, 1, 0), (actor, 3));
            assert!(sk_tris_ok(slot, 1, &triangle, 3));
        }
    }
    let replaced = sk_run_slot(key + 8);
    assert_eq!(sk_runs(replaced, 1, &[4, 5], 2, MAX_LIMBS), 2);
    assert!(!sk_tris_ok(replaced, 1, &triangle, 2));
}
