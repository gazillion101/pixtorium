//! UX-274: pressure for the brush.
//!
//! Where it comes from (Settings: Pressure): nothing (every dab is as big as
//! the brush), the speed of the stroke (slow is full, fast thins out: for a
//! mouse or a finger), or the hardware: a pen's force, a trackpad's click
//! force, a browser's pointer pressure. Every hardware source reports into
//! one place (`set_hardware`), so the brush does not care which it is.

use crate::i18n::n_;
use eframe::egui::Pos2;
use std::sync::atomic::{AtomicU32, Ordering};

/// What decides how hard the brush is pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pressure {
    /// Every dab is as big as the brush.
    #[default]
    Off,
    /// Slow strokes are full, fast ones thin out.
    Speed,
    /// A pen's force, a trackpad's click force.
    Hardware,
}

/// What the pressure drives (UX-352).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// The size of the dab.
    #[default]
    Size,
    /// How strongly the dab paints.
    Opacity,
    Both,
}

impl Target {
    pub const ALL: [Target; 3] = [Target::Size, Target::Opacity, Target::Both];

    pub fn name(self) -> &'static str {
        match self {
            Target::Size => n_("Size"),
            Target::Opacity => n_("Opacity"),
            Target::Both => n_("Size and opacity"),
        }
    }

    pub fn size(self) -> bool {
        self != Target::Opacity
    }

    pub fn opacity(self) -> bool {
        self != Target::Size
    }
}

impl Pressure {
    pub const ALL: [Pressure; 3] = [Pressure::Off, Pressure::Speed, Pressure::Hardware];

    pub fn name(self) -> &'static str {
        match self {
            Pressure::Off => n_("Off"),
            Pressure::Speed => n_("Speed"),
            Pressure::Hardware => n_("Pen or trackpad"),
        }
    }
}

/// The hardware's pressure right now, as f32 bits; NaN when there is none.
static HARDWARE: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());

/// A hardware source reports its pressure (0 to 1, more is clamped), or
/// `None` when the pen is lifted or the source has nothing.
pub fn set_hardware(force: Option<f32>) {
    let v = force.map_or(f32::NAN, |f| f.clamp(0.0, 1.0));
    HARDWARE.store(v.to_bits(), Ordering::Relaxed);
}

pub fn hardware() -> Option<f32> {
    let v = f32::from_bits(HARDWARE.load(Ordering::Relaxed));
    (!v.is_nan()).then_some(v)
}

/// How slowly a stroke moves to be at full pressure, and how fast to be at
/// none, in brush widths per second.
const SLOW: f32 = 3.0;
const FAST: f32 = 40.0;
/// How quickly the speed's pressure follows the speed, in seconds.
const FOLLOW: f32 = 0.06;

/// Follows one stroke and says how hard it presses.
#[derive(Clone, Debug, Default)]
pub struct Pen {
    last: Option<(Pos2, f64)>,
    smoothed: Option<f32>,
}

impl Pen {
    /// The pressure, 0 to 1, at `at` and time `time` (seconds) of a stroke
    /// with a brush `width` pixels across; `down` says whether the stroke is
    /// on (a stroke that ended starts the next one afresh).
    pub fn sample(
        &mut self,
        mode: Pressure,
        down: bool,
        at: Option<Pos2>,
        time: f64,
        width: f32,
    ) -> f32 {
        let Some(at) = at.filter(|_| down) else {
            *self = Pen::default();
            return 1.0;
        };
        match mode {
            Pressure::Off => 1.0,
            Pressure::Hardware => hardware().unwrap_or(1.0),
            Pressure::Speed => {
                let target = match self.last {
                    Some((from, t0)) if time > t0 => {
                        let v = from.distance(at) / (time - t0) as f32 / width.max(1.0);
                        1.0 - smooth(SLOW, FAST, v)
                    }
                    Some(_) => self.smoothed.unwrap_or(1.0),
                    None => 1.0,
                };
                let dt = self.last.map_or(0.0, |(_, t0)| (time - t0).max(0.0) as f32);
                let k = 1.0 - (-dt / FOLLOW).exp();
                let now = self.smoothed.map_or(target, |s| s + (target - s) * k);
                self.smoothed = Some(now);
                self.last = Some((at, time));
                now
            }
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How strongly a dab paints at `pressure` (0 to 1): down to `least` percent
/// at no pressure, full at full pressure.
pub fn dab_opacity(pressure: f32, least: u8) -> f32 {
    let least = least.min(100) as f32 / 100.0;
    least + (1.0 - least) * pressure.clamp(0.0, 1.0)
}

/// The share of a dab to paint over what is there so that a stroke of dabs
/// that overlap `overlap` times (each paints over the last) reaches `opacity`
/// in all.
pub fn dab_share(opacity: f32, overlap: f32) -> f32 {
    1.0 - (1.0 - opacity.clamp(0.0, 1.0)).powf(1.0 / overlap.max(1.0))
}

/// The size of a dab at `pressure` (0 to 1) for a brush of `size`: down to
/// `least` percent of it at no pressure, never under one pixel.
pub fn dab_size(size: u32, pressure: f32, least: u8) -> u32 {
    let least = least.min(100) as f32 / 100.0;
    let f = least + (1.0 - least) * pressure.clamp(0.0, 1.0);
    ((size as f32 * f).round() as u32).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(pen: &mut Pen, mode: Pressure, step: f32, dt: f64, n: usize) -> f32 {
        let mut last = 1.0;
        for i in 0..n {
            last = pen.sample(
                mode,
                true,
                Some(Pos2::new(i as f32 * step, 0.0)),
                i as f64 * dt,
                20.0,
            );
        }
        last
    }

    /// Off is full pressure; a slow stroke is full, a fast one thins out,
    /// and a faster one is thinner still.
    #[test]
    fn opacity_follows_the_pressure() {
        assert_eq!(dab_opacity(1.0, 20), 1.0);
        assert!((dab_opacity(0.0, 20) - 0.2).abs() < 1e-6);
        assert!((dab_opacity(0.5, 20) - 0.6).abs() < 1e-6);
        // A stroke whose dabs overlap twice reaches the opacity asked for.
        let share = dab_share(0.6, 2.0);
        let two = 1.0 - (1.0 - share) * (1.0 - share);
        assert!((two - 0.6).abs() < 1e-5, "{two}");
        assert_eq!(dab_share(1.0, 2.0), 1.0);
        assert_eq!(dab_share(0.0, 2.0), 0.0);
    }

    /// The target says what pressure drives.
    #[test]
    fn the_target_says_what_pressure_drives() {
        assert!(Target::Size.size() && !Target::Size.opacity());
        assert!(!Target::Opacity.size() && Target::Opacity.opacity());
        assert!(Target::Both.size() && Target::Both.opacity());
    }

    #[test]
    fn speed_thins_a_fast_stroke() {
        let mut pen = Pen::default();
        assert_eq!(stroke(&mut pen, Pressure::Off, 50.0, 0.01, 30), 1.0);
        let slow = stroke(&mut Pen::default(), Pressure::Speed, 1.0, 0.016, 60);
        let quick = stroke(&mut Pen::default(), Pressure::Speed, 8.0, 0.016, 60);
        let fast = stroke(&mut Pen::default(), Pressure::Speed, 30.0, 0.016, 60);
        assert!(slow > 0.95, "slow: {slow}");
        assert!(quick < slow && quick > fast, "{slow} {quick} {fast}");
        assert!(fast < 0.1, "fast: {fast}");
    }

    /// The pressure follows the speed gradually, not in jumps, and a new
    /// stroke starts at full.
    #[test]
    fn speed_is_smoothed_and_each_stroke_starts_afresh() {
        let mut pen = Pen::default();
        let first = pen.sample(Pressure::Speed, true, Some(Pos2::new(0.0, 0.0)), 0.0, 20.0);
        assert_eq!(first, 1.0);
        // One sudden fast step does not drop it to nothing.
        let next = pen.sample(
            Pressure::Speed,
            true,
            Some(Pos2::new(200.0, 0.0)),
            0.016,
            20.0,
        );
        assert!(next > 0.5, "{next}");
        // Lifting resets it.
        pen.sample(Pressure::Speed, false, None, 1.0, 20.0);
        let again = pen.sample(Pressure::Speed, true, Some(Pos2::new(0.0, 0.0)), 2.0, 20.0);
        assert_eq!(again, 1.0);
    }

    /// The hardware source: a pen's force is the pressure, clamped, and no
    /// force is full pressure.
    #[test]
    fn hardware_force_is_the_pressure() {
        let mut pen = Pen::default();
        let at = Some(Pos2::new(1.0, 1.0));
        set_hardware(None);
        assert_eq!(pen.sample(Pressure::Hardware, true, at, 0.0, 20.0), 1.0);
        set_hardware(Some(0.3));
        assert_eq!(pen.sample(Pressure::Hardware, true, at, 0.1, 20.0), 0.3);
        set_hardware(Some(7.0));
        assert_eq!(pen.sample(Pressure::Hardware, true, at, 0.2, 20.0), 1.0);
        set_hardware(None);
    }

    /// The dab's size: full at full pressure, down to the least share at
    /// none, never under a pixel.
    #[test]
    fn dab_size_follows_the_pressure() {
        assert_eq!(dab_size(40, 1.0, 20), 40);
        assert_eq!(dab_size(40, 0.0, 20), 8);
        assert_eq!(dab_size(40, 0.5, 20), 24);
        assert_eq!(dab_size(3, 0.0, 0), 1);
        assert_eq!(dab_size(40, 2.0, 20), 40);
    }
}
