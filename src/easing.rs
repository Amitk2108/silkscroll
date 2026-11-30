//! Easing curves that shape how a glide is spread out over time.
//!
//! Every curve maps normalized time `t` in `[0, 1]` to normalized distance in
//! `[0, 1]`, starts at 0, ends at exactly 1 and never moves backwards.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    /// Full speed at once, then a gentle stop: `1 - (1 - t)^n`, where `n` is
    /// the profile's tail-to-head ratio. Config files written by SilkScroll
    /// 0.4 and older say `pulse`, which now loads as this curve.
    #[default]
    #[serde(alias = "pulse")]
    EaseOut,
    /// Constant speed.
    Linear,
}

impl Easing {
    #[cfg(test)]
    pub const ALL: [Easing; 2] = [Easing::EaseOut, Easing::Linear];

    /// Distance covered at time `t`. `shape` (the tail-to-head ratio) only
    /// affects [`Easing::EaseOut`].
    pub fn apply(self, t: f64, shape: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        match self {
            Easing::EaseOut => 1.0 - (1.0 - t).powf(exponent(shape)),
            Easing::Linear => t,
        }
    }

    /// Speed at time `t`: the slope of [`Easing::apply`], where 1 is the
    /// average speed over the whole glide.
    pub fn velocity(self, t: f64, shape: f64) -> f64 {
        if t >= 1.0 {
            return 0.0;
        }
        let t = t.max(0.0);
        match self {
            Easing::EaseOut => {
                let n = exponent(shape);
                n * (1.0 - t).powf(n - 1.0)
            }
            Easing::Linear => 1.0,
        }
    }
}

fn exponent(shape: f64) -> f64 {
    shape.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPES: [f64; 5] = [1.5, 2.0, 3.0, 5.0, 10.0];

    #[test]
    fn every_curve_starts_at_zero_and_ends_at_one() {
        for easing in Easing::ALL {
            for shape in SHAPES {
                assert_eq!(easing.apply(0.0, shape), 0.0, "{easing:?}");
                assert_eq!(easing.apply(1.0, shape), 1.0, "{easing:?}");
                let near_end = easing.apply(0.999_999, shape);
                assert!((near_end - 1.0).abs() < 1e-3, "{easing:?} shape {shape}: {near_end}");
            }
        }
    }

    #[test]
    fn every_curve_is_monotonic() {
        for easing in Easing::ALL {
            for shape in SHAPES {
                let mut prev = 0.0;
                for i in 1..=1000 {
                    let v = easing.apply(i as f64 / 1000.0, shape);
                    assert!(v >= prev, "{easing:?} shape {shape} went backwards at {i}");
                    prev = v;
                }
            }
        }
    }

    #[test]
    fn velocity_is_the_slope_of_the_curve() {
        for easing in Easing::ALL {
            for shape in SHAPES {
                for t in [0.0, 0.1, 0.4, 0.8, 0.95] {
                    let h = 1e-6;
                    let slope = (easing.apply(t + h, shape) - easing.apply(t, shape)) / h;
                    let v = easing.velocity(t, shape);
                    assert!((slope - v).abs() < 1e-3 * v.max(1.0), "{easing:?} shape {shape} t {t}: {slope} vs {v}");
                }
            }
        }
    }

    #[test]
    fn ease_out_starts_at_full_speed_and_stops_gently() {
        for shape in SHAPES {
            // Fastest at the start, so a notch moves the moment it arrives.
            assert!(Easing::EaseOut.velocity(0.0, shape) > 1.0);
            // No hard stop at the end.
            assert!(Easing::EaseOut.velocity(0.999, shape) < 0.15, "shape {shape}");
        }
        // A bigger ratio covers more of the distance early.
        assert!(Easing::EaseOut.apply(0.2, 5.0) > Easing::EaseOut.apply(0.2, 2.0));
    }

    #[test]
    fn configs_from_older_versions_still_load() {
        assert_eq!(serde_json::from_str::<Easing>(r#""pulse""#).unwrap(), Easing::EaseOut);
        assert_eq!(serde_json::from_str::<Easing>(r#""ease_out""#).unwrap(), Easing::EaseOut);
        assert_eq!(serde_json::to_string(&Easing::EaseOut).unwrap(), r#""ease_out""#);
    }
}
