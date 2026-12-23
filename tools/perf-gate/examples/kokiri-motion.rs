//! Reuse the seven moving legs in a controller gate. See kokiri-aligned.md.
//! The gate step number changes with the control card. Match its label instead.
use std::{
    env, fs,
    io::{BufRead, BufReader},
};

const LEGS: [&str; 7] = [
    "northwest lower floor",
    "north village ramp",
    "north ramp bend",
    "west ramp",
    "south upper ramp",
    "east upper floor",
    "south upper bend",
];
const CPU_HZ: f64 = 33_868_800.0;
const FIELD: u64 = 571_236; // NTSC fields in this emulator calibration

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Window {
    cycles: u64,
    moving: usize,
    stationary: usize,
    worst: u64,
    on_time: usize,
}

impl Window {
    fn observe(&mut self, cycles: u64, moved: bool) {
        assert!(cycles > 0);
        if !moved {
            self.stationary += 1;
            return;
        }
        self.cycles += cycles;
        self.moving += 1;
        let fields = (cycles + FIELD / 2) / FIELD;
        self.worst = self.worst.max(fields);
        self.on_time += usize::from(fields <= 4);
    }
    fn report(&self, name: &str) {
        assert!(self.moving > 0, "no movement for {name}");
        println!(
            "{name:21} {:6.3} fps  {:3}/{:3} within four fields  worst {}  stationary {}",
            CPU_HZ * self.moving as f64 / self.cycles as f64,
            self.on_time,
            self.moving,
            self.worst,
            self.stationary
        );
    }
}

fn first_step(log: &str) -> usize {
    let mut first = None;
    let mut n = 0;
    for line in log.lines().filter(|s| s.starts_with("[gate] tick")) {
        let Some((_, step)) = line.split_once(" step ") else {
            continue;
        };
        let Some((id, label)) = step.split_once(' ') else {
            continue;
        };
        if label != LEGS[n] {
            continue;
        }
        let id: usize = id.parse().unwrap();
        assert_eq!(
            id,
            *first.get_or_insert(id) + 2 * n,
            "unexpected order of Kokiri legs"
        );
        n += 1;
        if n == LEGS.len() {
            return first.unwrap();
        }
    }
    panic!("missing gate step {}", LEGS[n]);
}

fn measure(log: &str, input: impl BufRead) -> [Window; 8] {
    let start = first_step(log);
    let mut lines = input.lines();
    let header = lines.next().unwrap().unwrap();
    let [boot, step, bus, flip, load, music, scene, pause, x, z] = [
        "boot",
        "step",
        "bus_cycles",
        "flipped",
        "LOAD",
        "MUSIC",
        "SCENE",
        "PAUSE",
        "X",
        "Z",
    ]
    .map(|name| {
        header
            .split(',')
            .position(|v| v == name)
            .unwrap_or_else(|| panic!("missing column {name}"))
    });
    let mut result = [Window::default(); 8];
    let mut end = None;
    let mut last = None;
    for line in lines {
        let line = line.unwrap();
        let row: Vec<_> = line.split(',').collect();
        if row[boot] != "1" {
            break;
        }
        let Some(leg) = row[step].parse::<usize>().unwrap().checked_sub(start) else {
            continue;
        };
        if leg >= 14 {
            break;
        }
        assert_eq!(
            [row[load], row[music], row[scene], row[pause]],
            ["0", "0", "85", "0"],
            "not uninterrupted Kokiri play"
        );
        let pos = [x, z].map(|i| row[i].parse::<u32>().unwrap() as i32);
        if leg == 13 {
            end = Some(pos);
        }
        if leg % 2 != 0 || row[flip] != "1" {
            continue;
        }
        let t = row[bus].parse::<u64>().unwrap();
        if let Some((old_leg, previous, old_pos)) = last.replace((leg, t, pos)) {
            if old_leg == leg {
                let delta = t.checked_sub(previous).expect("cycles went backwards");
                result[leg / 2].observe(delta, pos != old_pos);
                result[7].observe(delta, pos != old_pos);
            }
        }
    }
    assert_eq!(end, Some([-586, 665]), "route did not reach the final bend");
    assert!(
        result.iter().all(|w| w.moving != 0),
        "missing moving frames in a leg"
    );
    result
}

fn main() {
    let args: Vec<_> = env::args().collect();
    assert_eq!(args.len(), 3, "usage: kokiri-motion run.log trace.csv");
    let windows = measure(
        &fs::read_to_string(&args[1]).unwrap(),
        BufReader::new(fs::File::open(&args[2]).unwrap()),
    );
    windows[7].report("whole walk");
    for (label, w) in LEGS.iter().zip(&windows) {
        w.report(label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(start: usize) -> (String, String) {
        let mut log = String::new();
        let mut csv = String::from("boot,step,bus_cycles,flipped,LOAD,MUSIC,SCENE,PAUSE,X,Z\n");
        for (i, name) in LEGS.iter().enumerate() {
            let step = start + 2 * i;
            log.push_str(&format!("[gate] tick 123 step {step} {name}\n"));
            for (j, x) in [0, 0, 1].iter().enumerate() {
                let bus = FIELD * (i as u64 * 20 + j as u64 * 4);
                csv.push_str(&format!("1,{step},{bus},1,0,0,85,0,{x},100\n"));
            }
        }
        csv.push_str(&format!(
            "1,{},0,0,0,0,85,0,{},665\n",
            start + 13,
            -586i32 as u32
        ));
        (log, csv)
    }
    #[test]
    fn excludes_stops_and_step_boundaries_in_both_schemes() {
        for start in [182, 184] {
            let (log, csv) = fixture(start);
            assert_eq!(
                measure(&log, csv.as_bytes())[7],
                Window {
                    cycles: 28 * FIELD,
                    moving: 7,
                    stationary: 7,
                    worst: 4,
                    on_time: 7
                }
            );
        }
    }
    #[test]
    #[should_panic(expected = "final bend")]
    fn rejects_an_early_stop() {
        let (log, csv) = fixture(184);
        measure(&log, csv.replace(",665\n", ",664\n").as_bytes());
    }
    #[test]
    #[should_panic(expected = "uninterrupted Kokiri play")]
    fn refuses_a_loading_error() {
        let (log, csv) = fixture(184);
        measure(&log, csv.replacen(",0,0,85,", ",1,0,85,", 1).as_bytes());
    }
}
