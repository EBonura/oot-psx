//! EnIshi_SpawnFragmentsSmall reuses gFieldKakeraDL, the small rock
//! already baked into the room. Only its instance number survives a frame.
use crate::death_fx::spread;

pub const SCALES: [i32; 6] = [16, 13, 11, 9, 7, 5];

#[derive(Clone, Copy)]
pub struct Piece {
    pub pos: [i32; 3], // Q8
    speed: [i16; 3],   // Q8
    pub pitch: i16,
    pub yaw: i16,
    fast: bool,
    bounces: u8,
}

#[derive(Clone, Copy)]
pub struct Burst {
    pub shards: [Piece; 6],
    pub pivot: [i32; 3],
    pub life: u8,
    pub rock: u8,
    pub room: u8,
}

impl Burst {
    pub const EMPTY: Self = Self {
        shards: [Piece {
            pos: [0; 3],
            speed: [0; 3],
            pitch: 0,
            yaw: 0,
            fast: false,
            bounces: 0,
        }; 6],
        pivot: [0; 3],
        life: 0,
        rock: 0,
        room: 0,
    };

    /// Q8 impact position and velocity. A wall reflects XZ and the
    /// ground reflects Y. The original also offsets the dry dust by 2v.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
    #[optimize(size)]
    pub fn start(&mut self, pos: [i32; 3], mut velocity: [i32; 3], floor: bool, wet: bool) {
        self.life = 41;
        for (i, v) in velocity.iter_mut().enumerate() {
            if (i == 1) == floor {
                *v = -*v;
            }
        }
        for p in &mut self.shards {
            p.pos = [
                pos[0] + spread(8),
                pos[1] + spread(5) + 1920,
                pos[2] + spread(8),
            ];
            for (i, v) in p.speed.iter_mut().enumerate() {
                let extra = if i == 1 { spread(6) + 768 } else { spread(11) };
                *v = (velocity[i] * 4 / 5 + extra) as i16;
            }
            p.fast = spread(1) < 0;
            p.bounces = 3;
            p.pitch = (spread(128) + 16384) as i16;
            p.yaw = (spread(128) + 16384) as i16;
        }
        if !wet {
            for _ in 0..4 {
                let point = core::array::from_fn(|i| pos[i] + velocity[i] * 2 + spread(60));
                let scale = 88 + (spread(16) >> 8) as i16;
                crate::death_fx::dust(
                    point,
                    [0; 3],
                    [0, 77, 0],
                    [170, 130, 90],
                    [100, 60, 20],
                    5,
                    scale,
                    60,
                    10,
                );
            }
        }
    }

    #[inline(never)]
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_lift.text")]
    #[optimize(size)]
    pub fn tick(&mut self, room: u8, hit: impl Fn([i32; 3]) -> bool) {
        if self.room != room {
            self.life = 0;
        }
        self.life = self.life.saturating_sub(1);
        if self.life == 0 {
            return;
        }
        for p in &mut self.shards {
            p.pitch = p.pitch.wrapping_add(if p.fast { 65 } else { 11 });
            p.yaw = p.yaw.wrapping_add(if p.fast { 11 } else { 3 });
            // The engine moves the piece before the first gravity update.
            if self.life != 40 {
                p.speed[1] -= 420;
            }
            let mut y = 0;
            for i in 0..3 {
                let v = i32::from(p.speed[i]);
                p.pos[i] += v;
                let noisy = v - (spread(20) >> 8);
                // Kakera's Z drag uses Y's magnitude and Z's sign.
                if i == 1 {
                    y = noisy;
                }
                let d = if i == 2 { y } else { noisy };
                let square = d * d * 5;
                let drag = (d * 30 * 256 + if noisy > 0 { square } else { -square }) >> 18;
                p.speed[i] = (v - drag) as i16;
            }
            if p.bounces > 0 && p.speed[1] < 0 && hit(p.pos.map(|v| v >> 8)) {
                for i in [0, 2] {
                    p.speed[i] = (i32::from(p.speed[i]) * (230 + (spread(102) >> 8)) >> 8) as i16;
                }
                p.speed[1] = (-i32::from(p.speed[1]) * 4 / 5) as i16;
                p.bounces -= 1;
            }
        }
    }
}

#[test]
fn impacts_reflect_bounce_and_retire() {
    let mut b = Burst::EMPTY;
    for ground in [true, false] {
        b.start([0; 3], [2560, -2560, 0], ground, true);
        for p in &b.shards {
            assert_eq!(p.speed[0] > 0, ground);
            assert_eq!(p.speed[1] > 0, ground);
            assert!((1280..2560).contains(&p.pos[1]));
        }
        for _ in 0..40 {
            b.tick(0, |_| true);
        }
        assert_eq!(b.life, 1);
        assert!(b.shards.iter().all(|p| p.bounces == 0));
        b.tick(0, |_| false);
        assert_eq!(b.life, 0);
    }
    b.start([0; 3], [0; 3], true, false);
    b.tick(1, |_| false);
    assert_eq!(b.life, 0);
}
