//! Bounds on each recording the Deku Tree leaves room effects behind.
//! The real player writes the SPU pitch using floor(rate * q12 / 44100).
//! Each chest instrument has a constant pitch between key-on and mute.
//! Earlier pumps can combine updates, never start a voice before its
//! scheduled key-on. Give its mute a full catch-up batch of lateness.
//! Unbounded interrupt stalls must still never decode effect data.
use psx_seq::{format::Bank, Sequencer, MAX_CATCH_UP, UPDATE_HZ};
use psx_sfx::{hw::Hw, Sample};

#[derive(Clone, Copy, Default)]
struct Voice {
    start: u32,
    sample: usize,
    rate: u32,
    pitch: u32,
    live: bool,
    silent: bool,
}

struct Meter {
    addresses: Vec<u32>,
    tick: u32,
    voices: [Voice; 24],
    end: [usize; 13],
    invalid: bool,
}

impl Hw for Meter {
    fn configure(&mut self, index: u8, sample: &Sample, _: bool, pitch: u16) {
        let v = &mut self.voices[index as usize];
        self.invalid |= v.live;
        let Some(i) = self
            .addresses
            .iter()
            .position(|&a| a == sample.addr().byte_offset())
        else {
            self.invalid = true;
            return;
        };
        v.sample = i;
        v.rate = sample.sample_rate_hz();
        v.pitch = (v.rate * u32::from(pitch) / 44100).clamp(1, 0x3fff);
    }
    fn set_volume(&mut self, index: u8, l: i16, r: i16) {
        self.voices[index as usize].silent = l == 0 && r == 0;
    }
    fn set_pitch(&mut self, index: u8, pitch: u16) {
        let v = &mut self.voices[index as usize];
        let step = (v.rate * u32::from(pitch) / 44100).clamp(1, 0x3fff);
        self.invalid |= v.live && matches!(v.sample, 4 | 6 | 9 | 10 | 11) && step != v.pitch;
        v.pitch = step;
    }
    fn key_on(&mut self, mask: u32) {
        for (i, v) in self.voices.iter_mut().enumerate() {
            if mask & (1 << i) == 0 {
                continue;
            }
            self.invalid |= v.live;
            v.start = self.tick;
            v.live = true;
        }
    }
    fn key_off(&mut self, mask: u32) {
        for (i, v) in self.voices.iter_mut().enumerate() {
            if mask & (1 << i) == 0 || !v.live {
                continue;
            }
            v.live = false;
            if !matches!(v.sample, 4 | 6 | 9 | 10 | 11) {
                continue;
            }
            // KeyBatch applies zero volume before release. Include 128 output
            // samples of register latency, Gaussian taps and one whole ADPCM
            // block past the rounded-up reach. Reserve another silent block.
            self.invalid |= !v.silent;
            let outputs = (self.tick - v.start + MAX_CATCH_UP) * 246 + 128;
            let samples = (outputs as usize * v.pitch as usize).div_ceil(4096) + 3;
            self.end[v.sample] = self.end[v.sample].max(samples.div_ceil(28) * 16 + 32);
        }
    }
}

pub(super) fn verify(
    bank: &[u8],
    songs: &[Vec<u8>],
    stops: [(u16, usize); 4],
) -> Result<(), String> {
    let bank = Bank::parse(bank).map_err(|e| format!("Tree bank: {e:?}"))?;
    if bank.sample_count() != 13 || UPDATE_HZ != 180 {
        return Err("Tree bank changed".into());
    }
    let mut m = Meter {
        addresses: (0..13)
            .map(|i| 0x1010 + bank.sample(i).unwrap().adpcm_off)
            .collect(),
        tick: 0,
        voices: [Voice::default(); 24],
        end: [0; 13],
        invalid: false,
    };
    // The game replays this exact container after each chest or token.
    let theme = &songs[0];
    if theme.len() > 2048
        || psx_seq::format::SongHeader::parse(theme)
            .map_err(|e| format!("Tree theme: {e:?}"))?
            .flags
            != 0
    {
        return Err("Tree theme can no longer be kept across fanfares".into());
    }
    for (index, source) in songs.iter().enumerate() {
        let mut track = source.clone();
        let mut seq: Sequencer<'_, 1, 14> = Sequencer::new(((1 << 14) - 1) << 4);
        seq.set_bank(bank, 0x1010);
        seq.start(0, &mut track)
            .map_err(|e| format!("Tree song: {e:?}"))?;
        for tick in 0..60 * UPDATE_HZ {
            m.tick = tick;
            seq.update(&mut m);
        }
        seq.silence(&mut m);
        let unsupported = seq.unsupported_ops();
        if index == 0 && track != *source {
            return Err("Tree theme modified during playback".into());
        }
        if m.invalid || unsupported != 0 || m.end[11] != 0 {
            return Err("Tree note lifetime changed, recheck wave placement".into());
        }
    }
    for (i, at) in stops {
        let start = bank.sample(i).unwrap().adpcm_off as usize;
        let need = m.end[i as usize];
        if need == 0 || start + need > at {
            return Err(format!(
                "Tree instrument {i} exceeds parked limit {start}+{need} > {at}"
            ));
        }
        eprintln!(
            "Tree instrument {i} needs {need} B through delayed mute, has {} B",
            at - start
        );
    }
    Ok(())
}
