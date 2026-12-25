//! What the screen decides without touching anything: tap tempo, and
//! whether a press was a tap or a hold.

use std::time::Duration;

use web_time::Instant;

use signal_performance::Outcome;

/// Holding a switch this long is its hold-row action.
pub const HOLD: Duration = Duration::from_millis(500);

/// A gap longer than this starts a new tap count.
const TAP_RESET: Duration = Duration::from_secs(2);

/// How many taps the tempo averages over.
const TAPS: usize = 4;
/// Two presses nearer than this are one, bounced: 300 bpm.
const TAP_BOUNCE: Duration = Duration::from_millis(200);
/// A beat this much longer or shorter than the ones before is a new tempo.
const TAP_ANOTHER: f64 = 0.35;

/// Whether a press held for `held` is a hold (else a tap).
#[must_use]
pub fn is_hold(held: Duration) -> bool {
    held >= HOLD
}

/// What the tuner does with an outcome, as old Signal's rig did
/// (`toggle_tuner`, `tap_tempo`): `(shown after, carry the outcome out)`.
/// The Tuner switch shows or hides it; while it's shown, Tap Tempo only
/// dismisses it, and a patch played dismisses it and plays.
#[must_use]
pub fn tuner_rule(shown: bool, outcome: &Outcome) -> (bool, bool) {
    match outcome {
        Outcome::Tuner => (!shown, false),
        Outcome::Tap if shown => (false, false),
        Outcome::Play(_) => (false, true),
        Outcome::Tap | Outcome::Toggle { .. } | Outcome::Song | Outcome::Moved(_) | Outcome::Nothing => (shown, true),
    }
}

/// The last few taps.
#[derive(Debug, Default, Clone)]
pub struct TapTempo {
    taps: Vec<Instant>,
}

impl TapTempo {
    /// A tap at `at`: the tempo the taps so far average to, once there are two.
    pub fn tap(&mut self, at: Instant) -> Option<f64> {
        if self.taps.last().is_some_and(|last| at.saturating_duration_since(*last) > TAP_RESET) {
            self.taps.clear();
        }
        if let (Some(first), Some(last)) = (self.taps.first(), self.taps.last()) {
            let gap = at.saturating_duration_since(*last);
            if gap < TAP_BOUNCE {
                return None;
            }
            let gaps = self.taps.len() - 1;
            if gaps > 0 {
                let beat = last.saturating_duration_since(*first).as_secs_f64() / gaps as f64;
                if (gap.as_secs_f64() / beat - 1.0).abs() > TAP_ANOTHER {
                    self.taps.drain(..gaps);
                }
            }
        }
        self.taps.push(at);
        if self.taps.len() > TAPS {
            self.taps.remove(0);
        }
        let (first, last) = (self.taps.first()?, self.taps.last()?);
        let gaps = self.taps.len() - 1;
        if gaps == 0 {
            return None;
        }
        let beat = last.saturating_duration_since(*first).as_secs_f64() / gaps as f64;
        (beat > 0.0).then(|| (60.0 / beat * 10.0).round() / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_under_half_a_second_is_a_tap_and_longer_a_hold() {
        assert!(!is_hold(Duration::from_millis(499)));
        assert!(is_hold(Duration::from_millis(500)));
        assert!(is_hold(Duration::from_secs(2)));
    }

    /// A switch that bounces doesn't make 1500 bpm, and a new tempo is there
    /// at its first beat.
    #[test]
    fn a_bounce_is_no_tap_and_another_tempo_starts_anew() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut tempo = TapTempo::default();
        tempo.tap(at(0));
        assert_eq!(tempo.tap(at(40)), None);
        assert_eq!(tempo.tap(at(500)), Some(120.0));
        assert_eq!(tempo.tap(at(1000)), Some(120.0));
        assert_eq!(tempo.tap(at(2000)), Some(60.0));
        assert_eq!(tempo.tap(at(3000)), Some(60.0));
    }

    #[test]
    fn taps_average_to_a_tempo() {
        let start = Instant::now();
        let mut tempo = TapTempo::default();
        assert_eq!(tempo.tap(start), None);
        assert_eq!(tempo.tap(start + Duration::from_millis(500)), Some(120.0));
        // 500 then 600 ms: 550 on average.
        assert_eq!(tempo.tap(start + Duration::from_millis(1100)), Some(109.1));
        // 500, 600 and 400 ms: 120 again.
        assert_eq!(tempo.tap(start + Duration::from_millis(1500)), Some(120.0));
        // The oldest drops out: 600, 400, 600 ms average 533 ms.
        assert_eq!(tempo.tap(start + Duration::from_millis(2100)), Some(112.5));
    }

    #[test]
    fn the_tuner_switch_toggles_and_tap_or_a_patch_dismisses() {
        use signal_performance::{PatchId, Playing, StackId};
        assert_eq!(tuner_rule(false, &Outcome::Tuner), (true, false));
        assert_eq!(tuner_rule(true, &Outcome::Tuner), (false, false));
        // Tap Tempo with the tuner up: dismissed, no tap.
        assert_eq!(tuner_rule(true, &Outcome::Tap), (false, false));
        assert_eq!(tuner_rule(false, &Outcome::Tap), (false, true));
        let play = Outcome::Play(Playing {
            stack: StackId("clean".into()),
            patch: PatchId("clean".into()),
        });
        assert_eq!(tuner_rule(true, &play), (false, true));
        assert_eq!(tuner_rule(false, &play), (false, true));
        let boost = Outcome::Toggle { block: "boost".into() };
        assert_eq!(tuner_rule(true, &boost), (true, true));
    }

    #[test]
    fn a_long_gap_starts_over() {
        let start = Instant::now();
        let mut tempo = TapTempo::default();
        tempo.tap(start);
        tempo.tap(start + Duration::from_millis(500));
        let later = start + Duration::from_secs(10);
        assert_eq!(tempo.tap(later), None);
        assert_eq!(tempo.tap(later + Duration::from_millis(1000)), Some(60.0));
    }
}
