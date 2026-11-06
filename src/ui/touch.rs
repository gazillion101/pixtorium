//! UX-374: taps with several fingers. Two fingers tapped together undo,
//! three redo: the fingers land, hold still and lift within a moment.
//! Nothing here reads the screen; the canvas feeds it the touch events.

use eframe::egui::{Pos2, TouchPhase};

/// A tap is over within this many seconds of the first finger landing.
const WITHIN: f64 = 0.4;
/// A finger that travels farther than this (screen points) is not tapping.
const STILL: f32 = 10.0;

#[derive(Default)]
pub struct Taps {
    /// Fingers down now: id, where each landed.
    down: Vec<(u64, Pos2)>,
    /// The gesture under way: when the first finger landed and where, how
    /// many fingers it reached, and whether it is still a tap.
    gesture: Option<Gesture>,
}

struct Gesture {
    began: f64,
    at: Pos2,
    fingers: usize,
    tap: bool,
}

/// A tap that just ended: how many fingers, and where the first landed.
#[derive(Debug, PartialEq)]
pub struct Tap {
    pub fingers: usize,
    pub at: Pos2,
}

impl Taps {
    /// Feeds one touch event; `time` in seconds. The tap, if this event
    /// ended one with two or more fingers.
    pub fn feed(&mut self, id: u64, phase: TouchPhase, pos: Pos2, time: f64) -> Option<Tap> {
        match phase {
            TouchPhase::Start => {
                if self.down.is_empty() {
                    self.gesture = Some(Gesture {
                        began: time,
                        at: pos,
                        fingers: 0,
                        tap: true,
                    });
                }
                if !self.down.iter().any(|(i, _)| *i == id) {
                    self.down.push((id, pos));
                }
                if let Some(g) = &mut self.gesture {
                    g.fingers = g.fingers.max(self.down.len());
                    // Fingers landing long after the first are not a tap.
                    g.tap &= time - g.began <= WITHIN;
                }
                None
            }
            TouchPhase::Move => {
                if let Some((_, from)) = self.down.iter().find(|(i, _)| *i == id)
                    && (pos - *from).length() > STILL
                    && let Some(g) = &mut self.gesture
                {
                    g.tap = false;
                }
                None
            }
            TouchPhase::End | TouchPhase::Cancel => {
                let moved = self
                    .down
                    .iter()
                    .find(|(i, _)| *i == id)
                    .is_some_and(|(_, from)| (pos - *from).length() > STILL);
                self.down.retain(|(i, _)| *i != id);
                if let Some(g) = &mut self.gesture
                    && (moved || phase == TouchPhase::Cancel || time - g.began > WITHIN)
                {
                    g.tap = false;
                }
                if self.down.is_empty() {
                    let g = self.gesture.take()?;
                    (g.tap && g.fingers >= 2).then_some(Tap {
                        fingers: g.fingers,
                        at: g.at,
                    })
                } else {
                    None
                }
            }
        }
    }

    /// Fingers on the screen now.
    pub fn fingers(&self) -> usize {
        self.down.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    /// `fingers` land at `start` (a hundredth of a second apart) and lift
    /// at `lift`, having moved 2 points.
    fn tap(t: &mut Taps, fingers: u64, start: f64, lift: f64) -> Option<Tap> {
        for i in 0..fingers {
            let at = pos2(100.0 + 30.0 * i as f32, 100.0);
            assert!(
                t.feed(i, TouchPhase::Start, at, start + 0.01 * i as f64)
                    .is_none()
            );
        }
        let mut out = None;
        for i in 0..fingers {
            let r = t.feed(
                i,
                TouchPhase::End,
                pos2(100.0 + 30.0 * i as f32, 102.0),
                lift,
            );
            out = out.or(r);
        }
        out
    }

    #[test]
    fn two_and_three_fingers_tap() {
        let mut t = Taps::default();
        assert_eq!(
            tap(&mut t, 2, 0.0, 0.2),
            Some(Tap {
                fingers: 2,
                at: pos2(100.0, 100.0)
            })
        );
        assert_eq!(tap(&mut t, 3, 1.0, 1.3).map(|t| t.fingers), Some(3));
    }

    #[test]
    fn one_finger_a_slow_or_a_moving_touch_is_no_tap() {
        let mut t = Taps::default();
        assert_eq!(tap(&mut t, 1, 0.0, 0.1), None);
        assert_eq!(tap(&mut t, 2, 1.0, 1.6), None, "too slow");
        t.feed(0, TouchPhase::Start, pos2(0.0, 0.0), 0.0);
        t.feed(1, TouchPhase::Start, pos2(50.0, 0.0), 0.0);
        t.feed(1, TouchPhase::Move, pos2(80.0, 0.0), 0.1);
        assert_eq!(t.feed(1, TouchPhase::End, pos2(80.0, 0.0), 0.2), None);
        assert_eq!(
            t.feed(0, TouchPhase::End, pos2(0.0, 0.0), 0.2),
            None,
            "a pinch"
        );
        assert_eq!(t.fingers(), 0);
    }

    #[test]
    fn a_cancelled_touch_and_a_late_finger_are_no_tap() {
        let mut t = Taps::default();
        t.feed(0, TouchPhase::Start, pos2(0.0, 0.0), 0.0);
        t.feed(1, TouchPhase::Start, pos2(50.0, 0.0), 0.0);
        t.feed(1, TouchPhase::Cancel, pos2(50.0, 0.0), 0.1);
        assert_eq!(t.feed(0, TouchPhase::End, pos2(0.0, 0.0), 0.2), None);
        t.feed(0, TouchPhase::Start, pos2(0.0, 0.0), 1.0);
        t.feed(1, TouchPhase::Start, pos2(50.0, 0.0), 1.5);
        t.feed(1, TouchPhase::End, pos2(50.0, 0.0), 1.6);
        assert_eq!(t.feed(0, TouchPhase::End, pos2(0.0, 0.0), 1.6), None);
        // The next tap counts on its own.
        assert_eq!(tap(&mut t, 2, 2.0, 2.1).map(|t| t.fingers), Some(2));
    }
}
