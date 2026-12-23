//! SkelAnime (`z_skelanime.c`: ANIMMODE_LOOP / ANIMMODE_ONCE, negative morph frames) in fixed point, for the actors whose
//! code lives in one overlay owner. The overlay link section and the joint table length are macro parameters, so each
//! owner gets its own out-of-line copy inside its own image (one generic function would land in a single section).
#![allow(dead_code)]

/// `a * b > 0` for two signed values whose product may not fit.
#[inline(always)]
pub fn product_positive(a: i32, b: i32) -> bool {
    a != 0 && b != 0 && ((a > 0) == (b > 0))
}
/// `a * b >= 0`.
#[inline(always)]
pub fn product_not_negative(a: i32, b: i32) -> bool {
    a == 0 || b == 0 || ((a > 0) == (b > 0))
}

/// `skel_anim!(section, joints)` defines `Clips` and `Anim` for a skeleton with `joints` s16 values per frame (the root
/// translation and three angles per limb), with their functions linked into `section`.
#[macro_export]
macro_rules! skel_anim {
    ($section:expr, $n:literal) => {
        /// The animation clips of the skeleton, by clip index.
        pub trait Clips {
            /// Frame count of `clip`.
            fn frames(&self, clip: u8) -> Option<i32>;
            /// The joint values of `frame`.
            fn joints(&self, clip: u8, frame: usize) -> Option<[i16; $n]>;
        }

        #[derive(Clone, Copy)]
        pub struct Anim {
            pub clip: u8,
            pub looping: bool,
            pub frame: S,
            pub speed: S,
            end: S,
            length: S,
            /// Remaining morph weight and its per-tick decrement (Q12).
            weight: S,
            rate: S,
            pub joints: [i16; $n],
            morph: [i16; $n],
        }
        impl Anim {
            pub const fn empty() -> Self {
                Self { clip: 0, looping: true, frame: S::ZERO, speed: S::ONE, end: S::ZERO, length: S::ONE,
                    weight: S::ZERO, rate: S::ZERO, joints: [0; $n], morph: [0; $n] }
            }
            /// `Animation_Change` with the morph frame counts the actors use (0 or negative).
            #[cfg_attr(target_arch = "mips", link_section = $section)]
            #[inline(never)]
            #[optimize(size)]
            pub fn change<C: Clips>(&mut self, c: &C, clip: u8, speed: S, start: S, end: S, looping: bool, morph: i32) -> Option<()> {
                let length = S::int(c.frames(clip)?);
                if start < S::ZERO || start >= length || end < S::ZERO || end >= length { return None; }
                let changed = clip != self.clip || start != self.frame;
                let sample = c.joints(clip, start.trunc() as usize)?;
                if morph != 0 && changed {
                    self.morph = self.joints;
                    self.weight = S::ONE;
                    // 1 / frames, rounded up so the morph ends after exactly that many ticks.
                    let n = morph.abs();
                    self.rate = S((4096 + n - 1) / n);
                } else {
                    self.joints = sample;
                    self.weight = S::ZERO;
                    self.rate = S::ZERO;
                }
                self.clip = clip;
                self.speed = speed;
                self.end = if looping { length - S::ONE } else { end };
                self.looping = looping;
                self.length = length;
                self.frame = start;
                Some(())
            }
            /// `SkelAnime_AnimateFrame`: the joint table of the current frame, then the morph toward the old pose.
            #[cfg_attr(target_arch = "mips", link_section = $section)]
            #[inline(never)]
            #[optimize(size)]
            fn sample<C: Clips>(&mut self, c: &C) -> Option<()> {
                self.joints = c.joints(self.clip, self.frame.max(S::ZERO).trunc() as usize)?;
                if self.weight != S::ZERO {
                    self.weight -= self.rate;
                    if self.weight <= S::ZERO {
                        self.weight = S::ZERO;
                    } else {
                        for (joint, old) in self.joints.iter_mut().zip(self.morph) {
                            *joint = $crate::skeleton::morph_joint(*joint, old, self.weight.0);
                        }
                    }
                }
                Some(())
            }
            /// `Animation_OnFrame`: whether the last update crossed `frame` (a whole frame number).
            #[cfg_attr(target_arch = "mips", link_section = $section)]
            #[inline(never)]
            #[optimize(size)]
            pub fn on_frame(&self, frame: i32) -> bool {
                let speed = self.speed.0;
                let mut previous = self.frame.0 - speed;
                if previous < 0 { previous += self.length.0; } else if previous >= self.length.0 { previous -= self.length.0; }
                let mut target = frame << 12;
                if frame == 0 && speed > 0 { target = self.length.0; }
                let current = previous + speed - target;
                $crate::skel_anim::product_not_negative(current, speed) && !$crate::skel_anim::product_not_negative(current - speed, speed)
            }
            /// `SkelAnime_Update`; true once an ONCE animation sits at its end frame on entry.
            #[cfg_attr(target_arch = "mips", link_section = $section)]
            #[inline(never)]
            #[optimize(size)]
            pub fn advance<C: Clips>(&mut self, c: &C) -> Option<bool> {
                if !self.looping && self.frame == self.end {
                    self.sample(c)?;
                    return Some(true);
                }
                self.frame += self.speed;
                if !self.looping && $crate::skel_anim::product_positive((self.frame - self.end).0, self.speed.0) {
                    self.frame = self.end;
                } else if self.frame < S::ZERO {
                    self.frame += self.length;
                } else if self.frame >= self.length {
                    self.frame -= self.length;
                }
                self.sample(c)?;
                Some(false)
            }
        }
    };
}
