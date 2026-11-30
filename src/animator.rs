//! Pure scroll math, kept free of Win32 so it can be unit tested.
//!
//! Each axis runs at most one [`Glide`]: a distance released bit by bit over
//! `animation_time_ms`, following an easing curve. Another notch in the same
//! direction folds whatever the glide still has to travel into a new glide
//! that starts right away, never slower than the motion already on screen, so
//! scrolling doesn't stall or surge as notches come in. On every frame the
//! animator hands back the whole wheel units to inject and carries the
//! fraction over to the next frame.

use crate::config::Profile;
use crate::easing::Easing;

/// Wheel units Windows uses for one standard notch.
pub const WHEEL_DELTA: f64 = 120.0;
/// Step size is expressed in "browser pixels": one 120-unit notch scrolls a
/// browser page by 100 px.
pub const UNITS_PER_PX: f64 = WHEEL_DELTA / 100.0;
/// Gaps between notches count as at least this long, so two notches that
/// arrive together don't jump straight to the acceleration limit.
const MIN_GAP_MS: f64 = 10.0;
/// Acceleration follows the average of this many recent gaps, so a steady
/// spin speeds up evenly.
const GAPS_AVERAGED: usize = 3;

#[derive(Clone, Copy, Debug)]
struct Glide {
    distance: f64,
    released: f64,
    start_ms: f64,
    duration_ms: f64,
    easing: Easing,
    shape: f64,
}

impl Glide {
    fn progress(&self, now_ms: f64) -> f64 {
        ((now_ms - self.start_ms) / self.duration_ms).clamp(0.0, 1.0)
    }

    fn position(&self, now_ms: f64) -> f64 {
        self.distance * self.easing.apply(self.progress(now_ms), self.shape)
    }

    /// Units per millisecond at `now_ms`, ignoring the sign.
    fn speed(&self, now_ms: f64) -> f64 {
        self.distance.abs() * self.easing.velocity(self.progress(now_ms), self.shape) / self.duration_ms
    }
}

/// Animation state for one scroll axis.
#[derive(Default, Debug)]
pub struct AxisAnimator {
    glide: Option<Glide>,
    /// Movement owed but not injected yet: the fraction of a unit left over
    /// from the last frame, plus anything moved between frames when a glide
    /// was folded into a new one.
    carry: f64,
    last_notch_ms: Option<f64>,
    gaps: Vec<f64>,
    direction: f64,
}

/// How much faster to scroll when notches arrive `gap_ms` apart: 1.5x at
/// half the acceleration window, 2x at a third, up to the profile's maximum.
pub fn acceleration_factor(gap_ms: f64, profile: &Profile) -> f64 {
    let window = profile.acceleration_delta_ms;
    if window <= 0.0 || gap_ms >= window {
        return 1.0;
    }
    let gap = gap_ms.max(MIN_GAP_MS);
    ((1.0 + window / gap) / 2.0).clamp(1.0, profile.acceleration_max.max(1.0))
}

impl AxisAnimator {
    /// Registers one real wheel event of `units` wheel units (signed, already
    /// scaled by the step size) that happened at `at_ms`.
    pub fn push(&mut self, at_ms: f64, units: f64, profile: &Profile) {
        if units == 0.0 {
            return;
        }
        let direction = units.signum();
        if direction != self.direction {
            // Turning the wheel the other way stops the current motion at
            // once instead of fighting it.
            *self = AxisAnimator { direction, ..AxisAnimator::default() };
        }

        if let Some(prev) = self.last_notch_ms {
            // Time per notch, so the small events of a high-resolution wheel
            // or a touchpad don't count as one fast notch each.
            let notches = units.abs() / (profile.step_size_px * UNITS_PER_PX);
            let gap = (at_ms - prev) / notches.max(1e-3);
            if gap >= profile.acceleration_delta_ms {
                self.gaps.clear();
            } else {
                if self.gaps.len() == GAPS_AVERAGED {
                    self.gaps.remove(0);
                }
                self.gaps.push(gap.max(MIN_GAP_MS));
            }
        }
        self.last_notch_ms = Some(at_ms);
        let factor = match self.gaps.len() {
            0 => 1.0,
            n => acceleration_factor(self.gaps.iter().sum::<f64>() / n as f64, profile),
        };

        let mut distance = units * factor;
        let mut duration_ms = profile.animation_time_ms.max(1.0);
        let mut speed = 0.0;
        if let Some(old) = self.glide.take() {
            // Movement up to now that hasn't been injected yet stays owed;
            // the rest of the old glide becomes part of the new one.
            let position = old.position(at_ms);
            self.carry += position - old.released;
            distance += old.distance - position;
            speed = old.speed(at_ms);
        }
        let start_speed = profile.easing.velocity(0.0, profile.tail_to_head_ratio);
        if distance.abs() * start_speed < speed * duration_ms {
            // Starting at the full duration would be slower than the current
            // motion: shorten the glide so the speed carries straight on.
            duration_ms = (distance.abs() * start_speed / speed).max(1.0);
        }
        self.glide = Some(Glide {
            distance,
            released: 0.0,
            start_ms: at_ms,
            duration_ms,
            easing: profile.easing,
            shape: profile.tail_to_head_ratio,
        });
    }

    /// Advances the glide to `now_ms` and returns the whole wheel units to
    /// inject for this frame.
    pub fn tick(&mut self, now_ms: f64) -> i32 {
        let mut moved = self.carry;
        if let Some(glide) = &mut self.glide {
            let position = glide.position(now_ms);
            moved += position - glide.released;
            glide.released = position;
            if glide.progress(now_ms) >= 1.0 {
                self.glide = None;
            }
        }
        // Once the glide has landed, round the leftover fraction instead of
        // dropping it, so a notch always travels its full distance. What the
        // rounding left over is owed to the next notch in this direction, so
        // step sizes that aren't whole units don't drift.
        let whole = if self.glide.is_none() { moved.round() } else { moved.trunc() };
        self.carry = moved - whole;
        whole as i32
    }

    pub fn is_idle(&self) -> bool {
        self.glide.is_none()
    }

    pub fn stop(&mut self) {
        *self = AxisAnimator::default();
    }
}

/// Wheel units one real event should travel under `profile`.
pub fn units_for(delta: i32, profile: &Profile) -> f64 {
    let notches = delta as f64 / WHEEL_DELTA;
    notches * profile.step_size_px * UNITS_PER_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One plain notch per wheel event (100 px = 120 units), no acceleration.
    fn profile() -> Profile {
        Profile { step_size_px: 100.0, acceleration_delta_ms: 0.0, ..Profile::default() }
    }

    /// Runs the animator at `fps` until it goes idle, returning every frame.
    fn run(anim: &mut AxisAnimator, start_ms: f64, fps: f64) -> Vec<i32> {
        let mut frames = Vec::new();
        let mut now = start_ms;
        while !anim.is_idle() {
            now += 1000.0 / fps;
            frames.push(anim.tick(now));
            assert!(frames.len() < 100_000, "animation never finished");
        }
        frames
    }

    /// Feeds notches at the given times while ticking at `fps`, then runs to
    /// the end. Returns every frame.
    fn play(notches: &[(f64, f64)], fps: f64, p: &Profile) -> Vec<i32> {
        let mut anim = AxisAnimator::default();
        let mut frames = Vec::new();
        let mut now = 0.0;
        for &(at, units) in notches {
            while now + 1000.0 / fps <= at {
                now += 1000.0 / fps;
                frames.push(anim.tick(now));
            }
            anim.push(at, units, p);
        }
        frames.extend(run(&mut anim, now, fps));
        frames
    }

    #[test]
    fn one_notch_travels_exactly_its_distance() {
        for easing in Easing::ALL {
            for shape in [1.5, 3.0, 10.0] {
                let p = Profile { easing, tail_to_head_ratio: shape, ..profile() };
                let mut anim = AxisAnimator::default();
                anim.push(0.0, units_for(120, &p), &p);
                let frames = run(&mut anim, 0.0, 144.0);
                assert_eq!(frames.iter().sum::<i32>(), 120, "{easing:?} {shape}");
            }
        }
    }

    #[test]
    fn motion_is_split_across_many_frames() {
        let p = profile();
        let mut anim = AxisAnimator::default();
        anim.push(0.0, units_for(120, &p), &p);
        let frames = run(&mut anim, 0.0, 144.0);
        let nonzero = frames.iter().filter(|&&f| f != 0).count();
        assert!(nonzero > 20, "only {nonzero} frames moved");
        assert!(frames.iter().all(|&f| f.abs() < 120));
    }

    #[test]
    fn a_notch_moves_from_the_first_frame() {
        let p = Profile { animation_time_ms: 360.0, ..profile() };
        let mut anim = AxisAnimator::default();
        anim.push(0.0, 144.0, &p);
        let frames = run(&mut anim, 0.0, 144.0);
        assert!(frames[0] >= 7, "first frame moved only {}", frames[0]);
        // Half the distance is covered within the first quarter of the glide.
        let first_quarter: i32 = frames.iter().take(13).sum();
        assert!(first_quarter >= 72, "{first_quarter}");
    }

    #[test]
    fn animation_lasts_about_animation_time() {
        let p = Profile { animation_time_ms: 300.0, ..profile() };
        let mut anim = AxisAnimator::default();
        anim.push(0.0, units_for(120, &p), &p);
        let frames = run(&mut anim, 0.0, 100.0);
        assert_eq!(frames.len(), 30);
    }

    #[test]
    fn downward_scroll_stays_negative() {
        let p = profile();
        let mut anim = AxisAnimator::default();
        anim.push(0.0, units_for(-240, &p), &p);
        let frames = run(&mut anim, 0.0, 60.0);
        assert!(frames.iter().all(|&f| f <= 0));
        assert_eq!(frames.iter().sum::<i32>(), -240);
    }

    #[test]
    fn step_size_scales_distance() {
        let p = Profile { step_size_px: 50.0, ..profile() };
        let mut anim = AxisAnimator::default();
        anim.push(0.0, units_for(120, &p), &p);
        assert_eq!(run(&mut anim, 0.0, 60.0).iter().sum::<i32>(), 60);
    }

    #[test]
    fn notches_folded_into_one_glide_keep_exact_totals() {
        // Odd gaps and frame rates, notches landing between and on frames.
        let gaps = [7.0, 33.0, 120.0, 4.0, 250.0, 16.7, 0.0, 61.0, 360.0, 12.0];
        for easing in Easing::ALL {
            for fps in [60.0, 144.0, 240.0] {
                let p = Profile { easing, ..profile() };
                let mut at = 0.0;
                let notches: Vec<_> = gaps
                    .iter()
                    .map(|gap| {
                        at += gap;
                        (at, 144.0)
                    })
                    .collect();
                let total: i32 = play(&notches, fps, &p).iter().sum();
                assert_eq!(total, 144 * gaps.len() as i32, "{easing:?} at {fps} fps");
            }
        }
    }

    #[test]
    fn another_notch_never_slows_the_motion_down() {
        // A big flick followed by single notches at different moments.
        let p = profile();
        for gap in [20.0, 60.0, 120.0, 200.0] {
            let mut anim = AxisAnimator::default();
            for i in 0..10 {
                anim.push(i as f64 * 8.0, 144.0, &p);
            }
            let at = 72.0 + gap;
            let before = anim.glide.unwrap().speed(at);
            anim.push(at, 144.0, &p);
            let after = anim.glide.unwrap().speed(at);
            assert!(after >= before * 0.999_999, "gap {gap}: {before} -> {after}");
        }
    }

    #[test]
    fn steady_scrolling_does_not_surge_at_every_notch() {
        // Notches every 100 ms: frame-to-frame speed must not drop to a crawl
        // and spike again around each notch the way stacked glides did.
        let p = Profile { acceleration_delta_ms: 0.0, ..Profile::default() };
        let notches: Vec<_> = (0..12).map(|i| (i as f64 * 100.0, 144.0)).collect();
        let frames = play(&notches, 144.0, &p);
        let steady = &frames[72..144];
        let (lo, hi) = (*steady.iter().min().unwrap(), *steady.iter().max().unwrap());
        assert!(lo >= 1 && hi <= 4 * lo.max(2), "speed swings from {lo} to {hi} units per frame");
    }

    #[test]
    fn reversing_direction_cancels_the_glide_in_flight() {
        let p = profile();
        let mut anim = AxisAnimator::default();
        anim.push(0.0, 120.0, &p);
        let early: i32 = (1..=5).map(|i| anim.tick(i as f64 * 10.0)).sum();
        anim.push(50.0, -120.0, &p);
        let rest = run(&mut anim, 50.0, 100.0);
        assert!(early > 0);
        assert!(rest.iter().all(|&f| f <= 0), "old upward motion leaked through");
        assert_eq!(rest.iter().sum::<i32>(), -120);
    }

    #[test]
    fn fast_notches_accelerate_up_to_the_limit() {
        let p = Profile { acceleration_delta_ms: 50.0, acceleration_max: 3.0, ..profile() };
        assert_eq!(acceleration_factor(80.0, &p), 1.0);
        assert_eq!(acceleration_factor(50.0, &p), 1.0);
        assert!((acceleration_factor(25.0, &p) - 1.5).abs() < 1e-9);
        assert_eq!(acceleration_factor(1.0, &p), 3.0);

        let mut anim = AxisAnimator::default();
        anim.push(0.0, 120.0, &p);
        anim.push(10.0, 120.0, &p);
        let total: i32 = run(&mut anim, 10.0, 120.0).iter().sum();
        assert_eq!(total, 120 + 360);
    }

    #[test]
    fn notches_arriving_together_are_not_treated_as_infinitely_fast() {
        // Two notches with the same timestamp count as 10 ms apart:
        // (1 + 70 / 10) / 2 = 4x, below a limit of 20.
        let p = Profile { acceleration_delta_ms: 70.0, acceleration_max: 20.0, ..profile() };
        let mut anim = AxisAnimator::default();
        anim.push(0.0, 120.0, &p);
        anim.push(0.0, 120.0, &p);
        let total: i32 = run(&mut anim, 0.0, 144.0).iter().sum();
        assert_eq!(total, 120 + 480);
    }

    #[test]
    fn a_steady_spin_accelerates_evenly() {
        // Notches exactly 25 ms apart get the same factor whatever the frame
        // rate: (1 + 70 / 25) / 2 = 1.9.
        let p = Profile { acceleration_delta_ms: 70.0, acceleration_max: 3.0, ..profile() };
        for fps in [60.0, 144.0] {
            let notches: Vec<_> = (0..8).map(|i| (i as f64 * 25.0, 120.0)).collect();
            let total: i32 = play(&notches, fps, &p).iter().sum();
            assert_eq!(total, 120 + 7 * 228, "{fps} fps");
        }
    }

    #[test]
    fn small_high_resolution_events_are_not_accelerated_like_notches() {
        // An eighth of a notch every 8 ms is one notch per 64 ms: barely
        // inside a 70 ms window, so hardly any faster than plain.
        let p = Profile { acceleration_delta_ms: 70.0, acceleration_max: 3.0, ..profile() };
        let per_event = units_for(15, &p);
        let notches: Vec<_> = (0..80).map(|i| (i as f64 * 8.0, per_event)).collect();
        let total: i32 = play(&notches, 144.0, &p).iter().sum();
        let plain = (per_event * 80.0) as i32;
        assert!(total <= plain * 11 / 10, "{total} vs {plain}");
    }

    #[test]
    fn step_sizes_that_are_not_whole_units_do_not_drift() {
        // 13 px is 15.6 units per notch.
        let p = Profile { step_size_px: 13.0, ..profile() };
        let notches: Vec<_> = (0..50).map(|i| (i as f64 * 600.0, units_for(120, &p))).collect();
        let total: i32 = play(&notches, 144.0, &p).iter().sum();
        assert_eq!(total, 780);
    }

    #[test]
    fn sampling_a_frame_ahead_keeps_totals_and_direction() {
        // The engine samples each frame one frame ahead of its deadline, so a
        // notch often arrives behind the latest sample.
        let p = profile();
        let frame = 1000.0 / 144.0;
        let notches = [0.0, 3.0, 37.0, 80.0, 95.0, 300.0, 305.0, 306.0];
        let mut anim = AxisAnimator::default();
        let (mut frames, mut next, mut t) = (Vec::new(), 0, 0.0);
        while next < notches.len() || !anim.is_idle() {
            while next < notches.len() && notches[next] <= t {
                anim.push(notches[next], 144.0, &p);
                next += 1;
            }
            if !anim.is_idle() {
                frames.push(anim.tick(t + frame));
            }
            t += frame;
        }
        assert!(frames.iter().all(|&f| f >= 0), "a frame went backwards: {frames:?}");
        assert_eq!(frames.iter().sum::<i32>(), 144 * notches.len() as i32);
    }

    #[test]
    fn acceleration_can_be_turned_off() {
        let p = Profile { acceleration_max: 1.0, ..Profile::default() };
        assert_eq!(acceleration_factor(1.0, &p), 1.0);
    }
}
