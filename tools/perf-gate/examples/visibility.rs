//! Cook conservative camera cells for a PRM4 room. Traces determine where
//! to spend table space. Rejection depends only on geometry and intervals.
use std::{env, fs, io::Write};
type View = [i32; 12];
struct Cell {
    center: View,
    dr: i32,
    dt: i32,
}
impl Cell {
    fn contains(&self, v: &View) -> bool {
        (0..12).all(|i| (v[i] - self.center[i]).abs() <= if i < 9 { self.dr } else { self.dt })
    }
    fn outside(&self, point: [i32; 3], h: i32) -> u8 {
        // Interval of each Q12 dot product over a box of matrices, including
        // all rotations and translations between samples. Round outwards.
        let delta =
            self.dt + ((point.iter().map(|n| n.abs()).sum::<i32>() * self.dr + 4095) >> 12) + 1;
        let [x, y, z]: [i32; 3] = std::array::from_fn(|i| {
            self.center[9 + i]
                + ((0..3)
                    .map(|j| point[j] * self.center[3 * i + j])
                    .sum::<i32>()
                    >> 12)
        });
        if [x, y, z].iter().any(|q| q.abs() + delta > 32000) {
            return 0;
        }
        let far = z + delta;
        // Keep a generous screen-space margin for GTE projection, clipping and rounding.
        let mut code = if far < 10 { 16 } else { 0 };
        for (k, (u, width)) in [(x, 160), (-x, 160), (y, 120), (-y, 120)]
            .into_iter()
            .enumerate()
        {
            let side = (u + delta) * h + width * far;
            if side < -(h * 8 + far.max(0) * 4) {
                code |= 1 << k;
            }
        }
        code
    }
}
fn main() {
    let args: Vec<_> = env::args().collect();
    let mut b = fs::read(&args[1]).unwrap();
    let csv = fs::read_to_string(&args[2]).unwrap();
    let read = |i| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
    let word = |i| u16::from_le_bytes(b[i..i + 2].try_into().unwrap()) as usize;
    assert_eq!(&b[..4], b"PRM\x04");
    let base = read(12);
    let tex = read(16);
    assert_eq!(base, 20 + word(4) * 16);
    let mut end = b.len();
    let mut pointers = vec![12, 16];
    while &b[end - 4..end] == b"TANM" {
        pointers.push(end - 12);
        end = read(end - 12);
    }
    assert_eq!(&b[end - 4..end], b"INST");
    pointers.push(end - 12);
    let own = word(read(end - 12) + 4);
    assert!(own <= 64);
    let mut views = vec![];
    let mut focal_counts = [0usize; 513];
    for l in csv.lines().skip(1) {
        let a: Vec<_> = l.split(',').collect();
        if a[6] != "1" || !(184..=197).contains(&a[2].parse::<i32>().unwrap()) {
            continue;
        }
        let v: View = std::array::from_fn(|i| a[8 + i].parse::<u32>().unwrap() as i32);
        let focal = a[20].parse::<usize>().unwrap();
        assert!((64..=512).contains(&focal));
        focal_counts[focal] += 1;
        views.push((v, focal));
    }
    let h = (64..=512).max_by_key(|&k| focal_counts[k]).unwrap();
    let views: Vec<_> = views
        .into_iter()
        .filter_map(|(v, f)| (f == h).then_some(v))
        .collect();
    let h = h as i32;
    assert!(!views.is_empty());
    // Merge neighboring camera intervals with the smallest increase in
    // worst-case position uncertainty. Preserve a little margin for replay drift.
    let fit = |a: usize, b: usize| {
        let mut lo = views[a];
        let mut hi = lo;
        for v in &views[a..b] {
            for i in 0..12 {
                lo[i] = lo[i].min(v[i]);
                hi[i] = hi[i].max(v[i]);
            }
        }
        let center = std::array::from_fn(|i| (lo[i] + hi[i]).div_euclid(2));
        let dr = (0..9).map(|i| hi[i] - center[i]).max().unwrap() + 4;
        let dt = (9..12).map(|i| hi[i] - center[i]).max().unwrap() + 10;
        Cell { center, dr, dt }
    };
    // Keep rejection independent of the samples used to partition the views.
    let reject = |cell: &Cell| {
        let mut masks = [0u32; 2];
        for j in 0..own {
            let o = 20 + 16 * j;
            let n = word(o + 8);
            let t = word(o + 10);
            let p = base + read(o + 12);
            let tris = p + 12 * n + ((2 * n + 3) & !3);
            assert!(tris + 8 * t <= tex);
            let flags: Vec<_> = (0..n)
                .map(|i| {
                    cell.outside(
                        std::array::from_fn(|k| word(p + i * 8 + 2 * k) as i16 as i32),
                        h,
                    )
                })
                .collect();
            let hidden = (0..t)
                .all(|i| (0..3).fold(31u8, |m, k| m & flags[b[tris + i * 8 + k] as usize]) != 0);
            if hidden {
                masks[j / 32] |= 1 << (j % 32);
            }
        }
        masks
    };
    let groups = if args.get(4).map(String::as_str) == Some("--weighted") {
        // The score is additive per view. Optimize the assignment of limited
        // mask storage to contiguous ranges, preserving exactly the same
        // projection bounds as the unweighted cooker.
        let n = views.len();
        let k = n.min(36);
        let mut scores = vec![vec![0usize; n + 1]; n];
        for start in 0..n {
            for end in start + 1..=n {
                let masks = reject(&fit(start, end));
                let work: usize = (0..own)
                    .filter(|&j| masks[j / 32] & (1 << (j % 32)) != 0)
                    .map(|j| 2 * word(28 + j * 16) + word(30 + j * 16))
                    .sum();
                scores[start][end] = work * (end - start);
            }
        }
        let mut plan = vec![vec![(0usize, 0usize); n + 1]; k + 1];
        for count in 1..=k {
            for end in count..=n {
                let starts = if count == 1 { 0..1 } else { count - 1..end };
                plan[count][end] = starts
                    .map(|a| (plan[count - 1][a].0 + scores[a][end], a))
                    .max()
                    .unwrap();
            }
        }
        let mut ranges = vec![];
        let mut end = n;
        for count in (1..=k).rev() {
            let start = plan[count][end].1;
            ranges.push((start, end));
            end = start;
        }
        assert_eq!(end, 0);
        // Search the most common intervals first. Overlap is safe because
        // both masks are valid for every view in their own box.
        ranges.sort_by_key(|&(a, b)| std::cmp::Reverse(b - a));
        ranges
    } else {
        let mut groups: Vec<_> = (0..views.len()).map(|k| (k, k + 1)).collect();
        let cost = |a, b| {
            let c = fit(a, b);
            (b - a) as i32 * (c.dt + c.dr * 3 / 5)
        };
        while groups.len() > 36 {
            let k = (0..groups.len() - 1)
                .min_by_key(|&i| {
                    let (a, b) = groups[i];
                    let end = groups[i + 1].1;
                    cost(a, end) - cost(a, b) - cost(b, end)
                })
                .unwrap();
            groups[k].1 = groups.remove(k + 1).1;
        }
        groups
    };
    let cells: Vec<_> = groups.iter().map(|&(a, b)| fit(a, b)).collect();
    assert!(views.iter().all(|v| cells.iter().any(|c| c.contains(v))));
    let mut table = b"PVS1".to_vec();
    table.extend_from_slice(&(cells.len() as u16).to_le_bytes());
    table.extend_from_slice(&(h as u16).to_le_bytes());
    println!(
        "views {} h {} cells {} dr {} dt {}",
        views.len(),
        h,
        cells.len(),
        cells[0].dr,
        cells[0].dt
    );
    for cell in cells {
        let masks = reject(&cell);
        for q in cell.center.into_iter().chain([cell.dr, cell.dt]) {
            table.extend_from_slice(&i16::try_from(q).unwrap().to_le_bytes());
        }
        for mask in masks {
            table.extend_from_slice(&mask.to_le_bytes());
        }
    }
    for off in pointers {
        let new = u32::from_le_bytes(b[off..off + 4].try_into().unwrap()) + table.len() as u32;
        b[off..off + 4].copy_from_slice(&new.to_le_bytes());
    }
    b.splice(base..base, table);
    fs::File::create_new(&args[3])
        .unwrap()
        .write_all(&b)
        .unwrap();
}
