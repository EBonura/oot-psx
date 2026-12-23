//! Summarize a single PSoXide gate run by actual display changes.
//! cargo run --release --example room-flips -- current-ticks.csv 177 372 576
//! The first step is inclusive. Choose these IDs from the expanded journey.
//! Use FIRST..=LAST for a bounded section, e.g. 1304..=1319 for the boss fight.
//! Optional final pair specifies the repeated steps, inclusive.
//! Use --tick-log, without --tick-log-polls. Log these words with --tick-log-ram
//! SCENE=OOT_SCENE_ID+0,ROOM=OOT_TREE_ROOM+0,ROOM_VBL=OOT_TREE_ROOM_VBLANKS+0,SCN=OOT_SCN_READS+0,HANDOFF=OOT_SCENE_HANDOFFS+0,PAUSE=OOT_PAUSE_STATE+0,MSG=OOT_MESSAGE_STATE+0,ACT=OOT_PLAYER_HEALTH+8
//! Count complete display intervals only. No long frame is hidden by a duration threshold.
//! Transition intervals contain any room change, scene change, scene-data read or handoff.
//! UI includes pause, open messages, Talk and Cutscene. Only Deku Tree owns OOT_TREE_ROOM.
use std::{collections::BTreeMap, env, fs};
const HZ: f64 = 33_868_800.;
#[derive(Default)]
struct Sample {
    cycles: u64,
    frames: Vec<(u64, u64, u64)>,
}
impl Sample {
    fn add(&mut self, tick: u64, step: u64, cycles: u64) {
        self.cycles += cycles;
        self.frames.push((cycles, tick, step));
    }
    fn row(&mut self, label: &str) {
        let n = self.frames.len();
        if n == 0 {
            return;
        }
        self.frames.sort_unstable();
        let t = self.cycles as f64 / HZ;
        let p95 = self.frames[(95 * n - 1) / 100].0 as f64 * 1000. / HZ;
        let (worst, tick, step) = self.frames[n - 1];
        let over = self.frames.iter().filter(|f| f.0 as f64 > HZ / 2.).count();
        println!(
            "{label:16} {n:7} {t:9.3} {:7.2} {p95:8.1} {:9.1} {tick:8} {step:5} {over:6}",
            n as f64 / t,
            worst as f64 * 1000. / HZ
        );
    }
}
#[derive(Default)]
struct Report {
    all: Sample,
    play: Sample,
    repeated: Sample,
    outside: Sample,
    by_scene_outside: BTreeMap<u64, Sample>,
    transitions: Sample,
    other: Sample,
    rooms: BTreeMap<(u64, u64), Sample>,
    entries: Vec<(u64, u64, u64, u64)>,
}
impl Report {
    fn print(&mut self) {
        println!(
            "Scope              flips   seconds     FPS   p95_ms    max_ms end_tick  step >500ms"
        );
        self.all.row("All intervals");
        self.play.row("Gameplay");
        self.transitions.row("Load/change");
        self.other.row("UI/dialog/cue");
        for (&(s, r), m) in &mut self.rooms {
            m.row(&format!("0x{s:02X} room {r}"))
        }
        if !self.repeated.frames.is_empty() {
            println!("Gameplay split by repeated segment (end step, inclusive)");
            self.repeated.row("Repeated");
            self.outside.row("Other play");
            for (&s, m) in &mut self.by_scene_outside {
                m.row(&format!("0x{s:02X} other play"))
            }
        }
        println!("Deku room change, guest-reported load duration");
        for &(t, before, after, v) in &self.entries {
            println!("tick {t} room {before} -> {after}  {v} VBlank")
        }
    }
}
fn window(value: &str) -> std::ops::RangeInclusive<u64> {
    let (lo, hi) = value
        .split_once("..=")
        .map_or((value, u64::MAX), |(lo, hi)| {
            (lo, hi.parse().expect("last gameplay step"))
        });
    let lo = lo.parse().expect("first gameplay step");
    assert!(lo <= hi, "empty step window");
    lo..=hi
}
fn read(input: &str, steps: std::ops::RangeInclusive<u64>, repeated: Option<(u64, u64)>) -> Report {
    let mut lines = input.lines();
    let header: Vec<_> = lines.next().expect("header").split(',').collect();
    let fields = [
        "boot",
        "tick",
        "step",
        "bus_cycles",
        "flipped",
        "SCENE",
        "ROOM",
        "ROOM_VBL",
        "SCN",
        "HANDOFF",
        "PAUSE",
        "MSG",
        "ACT",
    ]
    .map(|key| {
        header
            .iter()
            .position(|&h| h == key)
            .unwrap_or_else(|| panic!("missing {key}"))
    });
    let mut out = Report::default();
    let (mut prev, mut last_flip, mut transition, mut other) = (None, None, false, false);
    let mut last_tick = 0;
    let mut last_cycles = 0;
    let mut row = Vec::new();
    for line in lines {
        row.clear();
        row.extend(line.split(','));
        assert_eq!(
            row.len(),
            header.len(),
            "incomplete log row after tick {last_tick}"
        );
        let [boot, tick, step, cycles, flip, scene, room, load, reads, handoffs, pause, msg, act] =
            fields.map(|i| row[i].parse::<u64>().unwrap());
        assert_eq!(boot, 1, "single boot required");
        assert_eq!(
            tick,
            last_tick + 1,
            "per-vblank log required, do not use --tick-log-polls"
        );
        last_tick = tick;
        assert!(cycles > last_cycles || tick == 1, "bus clock must advance");
        last_cycles = cycles;
        assert!(flip <= 1, "expected zero or one flip per vblank");
        if !steps.contains(&step) {
            // Never charge a frame crossing a window boundary to this section.
            (prev, last_flip, transition, other) = (None, None, false, false);
            continue;
        }
        let id = (scene, if scene == 0 { room } else { 0 }, reads, handoffs);
        if let Some(old) = prev.replace(id) {
            if old != id {
                transition = true;
                if old.0 == 0 && scene == 0 && room != old.1 {
                    out.entries.push((tick, old.1, room, load))
                }
            }
        }
        // Action IDs come from game/src/player.rs (Talk and Cutscene).
        other |= pause != 0 || msg != 0 || matches!(act, 5 | 23);
        if flip == 0 {
            continue;
        }
        if let Some(begin) = last_flip.replace(cycles) {
            let dt = cycles - begin;
            assert!(dt > 0);
            out.all.add(tick, step, dt);
            if transition {
                out.transitions.add(tick, step, dt)
            } else if other {
                out.other.add(tick, step, dt)
            } else {
                out.play.add(tick, step, dt);
                if repeated.is_some_and(|(lo, hi)| (lo..=hi).contains(&step)) {
                    out.repeated.add(tick, step, dt)
                } else {
                    out.outside.add(tick, step, dt);
                    out.by_scene_outside
                        .entry(scene)
                        .or_default()
                        .add(tick, step, dt)
                }
                out.rooms
                    .entry((scene, id.1))
                    .or_default()
                    .add(tick, step, dt);
            }
        }
        transition = false;
        other = false;
    }
    assert_eq!(out.play.cycles, out.repeated.cycles + out.outside.cycles);
    assert!(!out.all.frames.is_empty(), "need two display changes");
    assert_eq!(
        out.all.cycles,
        out.play.cycles + out.other.cycles + out.transitions.cycles
    );
    out
}
fn main() {
    let mut args = env::args().skip(1);
    let input = fs::read_to_string(args.next().expect("tick log")).unwrap();
    read(
        &input,
        window(&args.next().expect("first gameplay step or FIRST..=LAST")),
        args.next().map(|lo| {
            (
                lo.parse().unwrap(),
                args.next().expect("last repeated step").parse().unwrap(),
            )
        }),
    )
    .print();
}
#[cfg(test)]
mod tests {
    use super::*;
    const HEAD: &str =
        "boot,tick,step,bus_cycles,flipped,SCENE,ROOM,ROOM_VBL,SCN,HANDOFF,PAUSE,MSG,ACT\n";
    #[test]
    fn keeps_long_frames_and_never_mixes_changes_with_play() {
        let rows = [
            "1,1,1,1,1,85,0,0,0,0,0,0,0",
            "1,2,2,2,1,0,3,0,0,0,0,0,0",
            "1,3,2,3,0,0,3,0,0,0,1,0,0",
            "1,4,2,5,1,0,3,0,0,0,0,0,0",
            "1,5,2,8,0,0,9,93,0,0,0,0,0",
            "1,6,2,10,1,0,9,93,0,0,0,0,0",
            "1,7,3,33868810,1,0,9,93,0,0,0,0,0",
            "1,8,3,33868820,0,0,9,93,0,0,0,0,0",
        ];
        let r = read(
            &format!("{HEAD}{}", rows.join("\n")),
            window("2"),
            Some((3, 3)),
        );
        assert_eq!(r.repeated.cycles, 33868800);
        assert_eq!(r.all.frames.len(), 3);
        assert_eq!(
            (r.other.cycles, r.transitions.cycles, r.play.cycles),
            (3, 5, 33868800)
        );
        assert_eq!(r.rooms[&(0, 9)].frames.len(), 1);
        assert_eq!(r.entries, [(5, 3, 9, 93)]);
    }
    #[test]
    fn bounded_steps_keep_only_complete_display_intervals() {
        let mut csv = HEAD.to_string();
        for (i, step) in [1, 2, 3, 4, 2, 2].iter().enumerate() {
            let tick = i + 1;
            csv.push_str(&format!("1,{tick},{step},{tick},1,85,0,0,0,0,0,0,0\n"));
        }
        let r = read(&csv, window("2..=3"), None);
        assert_eq!(r.play.frames, [(1, 3, 3), (1, 6, 2)]);
    }
    #[test]
    #[should_panic(expected = "per-vblank")]
    fn refuses_poll_samples() {
        read(
            &format!("{HEAD}1,19,1,70,1,0,0,0,0,0,0,0,0"),
            window("1"),
            None,
        );
    }
}
