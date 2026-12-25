//! A song's tempo on the rig: each synced delay's time as its note value
//! at the tempo. The rig's delays are given no transport, so a synced
//! delay plays its free time; Signal writes that time from the tempo it
//! follows (the followed show's) or the song's own map, so a 1/8 is an
//! eighth of the song wherever it is.

use dsp_core::time::{MusicalTime, SyncedTime, TimeMode};
use signal::{BlockKind, Chain};

/// The delay's contract's times, ms (`delay::MIN_TIME_MS`, `MAX_TIME_MS`).
const MIN_MS: f64 = 1.0;
const MAX_MS: f64 = 4_000.0;
/// The note value a new delay has, its number (`delay::DEFAULT_NOTE`; a test
/// of `old-signal-import`, which knows both, holds them equal).
const NEW_NOTE: f64 = 9.0;

/// One time to write: block `block`'s `parameter` (`time_l` or `time_r`),
/// `ms`, its note value `note` ("1/8D").
#[derive(Clone, Debug, PartialEq)]
pub struct SyncedTimeOf {
    pub block: String,
    pub parameter: &'static str,
    pub ms: f64,
    pub note: &'static str,
}

/// The note value a delay's division parameter holds ("1/8D").
#[must_use]
pub fn note_label(division: f64) -> &'static str {
    MusicalTime::from_param(division.round() as i32).label()
}

/// Note value `division` (a delay's `div_l`) at `bpm`, ms: halved while it's
/// longer than a delay holds, so it's still a note of the song.
#[must_use]
pub fn note_ms(division: f64, bpm: f64) -> f64 {
    let mut ms = SyncedTime {
        mode: TimeMode::Synced,
        free_ms: 0.0,
        division: MusicalTime::from_param(division.round() as i32),
    }
    .resolve_ms(Some(bpm));
    while ms > MAX_MS {
        ms /= 2.0;
    }
    ms.max(MIN_MS)
}

/// Every synced delay of `chain` (sync on), its times at `bpm`: the left
/// from `div_l`, the right from `div_r` (the left's when linked).
#[must_use]
pub fn synced_times(chain: &Chain, bpm: f64) -> Vec<SyncedTimeOf> {
    let mut out = Vec::new();
    if !(bpm > 0.0 && bpm.is_finite()) {
        return out;
    }
    for block in chain.lanes.iter().flat_map(|lane| &lane.blocks) {
        if block.kind != BlockKind::Signal("delay".to_owned()) || block.params.get("time_sync").copied().unwrap_or(1.0) < 0.5 {
            continue;
        }
        let left = block.params.get("div_l").copied().unwrap_or(NEW_NOTE);
        let linked = block.params.get("link").copied().unwrap_or(1.0) >= 0.5;
        let right = if linked {
            left
        } else {
            block.params.get("div_r").copied().unwrap_or(NEW_NOTE)
        };
        for (parameter, division) in [("time_l", left), ("time_r", right)] {
            out.push(SyncedTimeOf {
                block: block.id.clone(),
                parameter,
                ms: note_ms(division, bpm),
                note: note_label(division),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dotted_eighth_is_three_quarters_of_a_beat() {
        assert_eq!(note_label(10.0), "1/8D");
        assert_eq!(note_label(9.0), "1/8");
        assert_eq!(note_label(6.0), "1/4");
        assert!((note_ms(10.0, 107.0) - 0.75 * 60.0 / 107.0 * 1e3).abs() < 1e-9);
        assert!((note_ms(9.0, 160.0) - 187.5).abs() < 1e-9);
        assert!((note_ms(0.0, 50.0) - 2_400.0).abs() < 1e-9, "a whole note is too long: its half");
    }
}
