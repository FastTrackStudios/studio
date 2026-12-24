//! When each repeat comes, how loud, and on which side: the machine's real
//! heads and taps, the placed taps, the loop's crossing and its feedback,
//! worked out from the settings without running any sound ([`repeats`]).
//! What a panel draws its taps from.
//!
//! What it leaves out: how the loop's filters, tone and saturation change
//! a repeat (their curve is [`crate::loop_filter::response`]), the wobble,
//! and what the machines with no single repeat make of theirs: the reverse
//! machine's is where its middle falls, the spectral one's where its cloud
//! is, and the diffuse one's where its tail starts.

use delay::{DelayStyle, Repeat};

use crate::drum_delay::GOLDEN_HEADS;
use crate::engine::RHYTHM_TAPS;
use crate::multitap_delay::TapPreset;
use crate::oilcan_delay::OilCanDelay;
use crate::taps::{PLACED, Placed, matrix};

/// Everything a pattern depends on.
#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    pub style: DelayStyle,
    /// The delay's time each side, ms.
    pub time_ms: [f64; 2],
    /// 1 comes back as loud as it went.
    pub feedback: f64,
    pub cross: f64,
    pub invert: [bool; 2],
    /// Ping-pong, and the side (0 left) it starts on.
    pub ping_pong: Option<usize>,
    pub frozen: bool,
    /// The right side's lateness, ms.
    pub offset_ms: f64,
    /// Every trip's lateness, ms (the shifter in the loop).
    pub late_ms: f64,
    pub width: f64,
    pub pan: f64,
    /// The machine's own level and pan, and the placed taps, when on.
    pub taps: Option<(Placed, [Placed; PLACED])>,
}

/// What a machine plays of what it recorded, and what goes round again:
/// each at a share of its time.
struct Machine {
    plays: Vec<(f64, f64)>,
    returns: Vec<(f64, f64)>,
    /// What stays on the medium whatever the feedback (the oil can's).
    stays: Option<(f64, f64)>,
}

fn machine(style: DelayStyle) -> Machine {
    let (plays, returns, stays) = match style {
        DelayStyle::Rhythm => {
            let plays = RHYTHM_TAPS.iter().enumerate().map(|(k, level)| (k as f64 + 1.0, *level)).collect();
            (plays, vec![(8.0, 1.0)], None)
        }
        DelayStyle::Drum => (GOLDEN_HEADS.map(|at| (at, 1.0)).to_vec(), vec![(1.0, 1.0)], None),
        DelayStyle::MultiTap => {
            let taps = TapPreset::Quarters.taps();
            let on = || taps.iter().filter(|t| t.enabled);
            let plays = on().map(|t| (t.position, t.level)).collect();
            (
                plays,
                on().filter(|t| t.repeats > 0.0).map(|t| (t.position, t.repeats)).collect(),
                None,
            )
        }
        DelayStyle::OilCan => {
            let alpha = OilCanDelay::WRITE_ALPHA;
            (
                vec![(1.0, 1.0)],
                vec![(1.0, alpha - 0.02)],
                Some((OilCanDelay::ROTATION_RATIO, 1.0 - alpha)),
            )
        }
        _ => (vec![(1.0, 1.0)], vec![(1.0, 1.0)], None),
    };
    Machine { plays, returns, stays }
}

/// The quietest repeat worth a mark (−60 dB), and the least time between
/// two that are one.
const QUIETEST: f64 = 1e-3;
const SAME_MS: f64 = 0.05;
/// The most trips round looked at.
const TRIPS: usize = 512;

/// What was recorded at a moment: how much each side holds of the sound.
struct Laid {
    at: f64,
    level: [f64; 2],
    trip: u32,
}

/// The first `most` repeats of a sound as loud on both sides, earliest
/// first, up to `until_ms`.
#[must_use]
pub fn repeats(setup: &Setup, until_ms: f64, most: usize) -> Vec<Repeat> {
    let machine = machine(setup.style);
    let feedback = if setup.frozen { 1.0 } else { setup.feedback };
    // The diffuse machine has no way back to cross.
    let tank = setup.style == DelayStyle::Reverb;
    let bounces = setup.ping_pong.filter(|_| !tank);
    let cross = if tank {
        0.0
    } else if bounces.is_some() {
        1.0
    } else {
        setup.cross
    };
    let mut waiting = vec![Laid {
        at: 0.0,
        level: match bounces {
            Some(0) => [1.0, 0.0],
            Some(_) => [0.0, 1.0],
            None => [1.0, 1.0],
        },
        trip: 0,
    }];
    let mut found: Vec<Repeat> = Vec::new();
    let (main, placed) = setup.taps.unwrap_or((
        Placed {
            on: true,
            share: 1.0,
            level: 1.0,
            pan: 0.0,
        },
        [Placed::OFF; PLACED],
    ));
    let mut looked = 0;
    while let Some(first) = waiting.iter().enumerate().min_by(|a, b| a.1.at.total_cmp(&b.1.at)).map(|(k, _)| k) {
        let laid = waiting.swap_remove(first);
        looked += 1;
        if laid.at > until_ms || looked > TRIPS || (found.len() >= most && found.iter().filter(|r| r.time_ms[0] <= laid.at).count() >= most)
        {
            break;
        }
        // Its own heads and taps, then the placed ones, each side at its time.
        let own = machine
            .plays
            .iter()
            .map(|(share, level)| (*share, main.level * level, main.pan, 0, setup.late_ms));
        let extra = placed
            .iter()
            .zip(1..)
            .filter(|(p, _)| p.on)
            .map(|(p, at)| (p.share, p.level, p.pan, at, 0.0));
        for (share, level, pan, tap, late) in own.chain(extra) {
            for (ch, time) in setup.time_ms.iter().enumerate() {
                let [ll, lr, rl, rr] = matrix(level, pan);
                let from = if ch == 0 { [ll, rl] } else { [lr, rr] };
                add(
                    &mut found,
                    laid.at + time * share + late,
                    from.map(|g| g * laid.level[ch]),
                    laid.trip + 1,
                    tap,
                );
            }
        }
        if tank {
            continue;
        }
        for (ch, time) in setup.time_ms.iter().enumerate() {
            let here = laid.level[ch];
            let back = machine.returns.iter().map(|(share, gain)| (share, gain * feedback, true));
            for (share, gain, crosses) in back.chain(machine.stays.iter().map(|(share, gain)| (share, *gain, false))) {
                let level = here * gain;
                if level.abs() < QUIETEST {
                    continue;
                }
                let mut to = [0.0; 2];
                if crosses {
                    let sign = |side: usize| if setup.invert[side] && !setup.frozen { -1.0 } else { 1.0 };
                    to[ch] = level * (1.0 - cross) * sign(ch);
                    to[1 - ch] = level * cross * sign(1 - ch);
                } else {
                    to[ch] = level;
                }
                let at = laid.at + time * share + setup.late_ms;
                match waiting.iter_mut().find(|w| (w.at - at).abs() < SAME_MS) {
                    Some(w) => {
                        w.level = [w.level[0] + to[0], w.level[1] + to[1]];
                        w.trip = w.trip.min(laid.trip + 1);
                    }
                    None => waiting.push(Laid {
                        at,
                        level: to,
                        trip: laid.trip + 1,
                    }),
                }
            }
        }
    }
    let mut found = at_the_output(setup, &found);
    found.retain(|r| r.time_ms[0] <= until_ms && r.level.iter().any(|l| l.abs() >= QUIETEST));
    found.sort_by(|a, b| a.time_ms[0].total_cmp(&b.time_ms[0]));
    found.truncate(most);
    for repeat in &mut found {
        repeat.inverted = repeat.level.map(|l| l < 0.0);
        repeat.level = repeat.level.map(f64::abs);
    }
    found
}

/// `found` as the output has it: the right side late, then the width and
/// the pan. The late side is heard on its own time wherever they put it, so
/// a repeat they spread is two marks: the left's sound on both sides, and
/// the right's a few milliseconds after.
fn at_the_output(setup: &Setup, found: &[Repeat]) -> Vec<Repeat> {
    let late = if setup.width > 0.001 { setup.offset_ms } else { 0.0 };
    let as_is = setup.width == 1.0 && setup.pan == 0.0;
    let mut out = Vec::with_capacity(found.len() * 2);
    for repeat in found {
        let [left, right] = repeat.level;
        if late == 0.0 {
            out.push(Repeat {
                level: output(setup, [left, right]),
                ..*repeat
            });
        } else if as_is {
            out.push(Repeat {
                time_ms: [repeat.time_ms[0], repeat.time_ms[1] + late],
                ..*repeat
            });
        } else {
            out.push(Repeat {
                level: output(setup, [left, 0.0]),
                ..*repeat
            });
            out.push(Repeat {
                time_ms: repeat.time_ms.map(|t| t + late),
                level: output(setup, [0.0, right]),
                ..*repeat
            });
        }
    }
    out
}

/// What the wet's width and pan make of `[left, right]`.
fn output(setup: &Setup, [left, right]: [f64; 2]) -> [f64; 2] {
    let (left, right) = dsp_core::audio::stereo::width(left, right, setup.width);
    let [pl, pr] = line_pans(setup.pan);
    let quarter = core::f64::consts::FRAC_PI_4;
    let (al, ar) = ((pl + 1.0) * quarter, (pr + 1.0) * quarter);
    [left * al.cos() + right * ar.cos(), left * al.sin() + right * ar.sin()]
}

/// The two lines' pans for the wet panned to `pan`: the middle leaves them
/// hard left and right, and an end brings both to it.
#[must_use]
pub fn line_pans(pan: f64) -> [f64; 2] {
    let pan = pan.clamp(-1.0, 1.0);
    [2.0f64.mul_add(pan.max(0.0), -1.0), 2.0f64.mul_add(pan.min(0.0), 1.0)]
}

fn add(found: &mut Vec<Repeat>, time_ms: f64, level: [f64; 2], trip: u32, tap: u32) {
    match found.iter_mut().find(|r| r.tap == tap && (r.time_ms[0] - time_ms).abs() < SAME_MS) {
        Some(r) => {
            r.level = [r.level[0] + level[0], r.level[1] + level[1]];
            r.trip = r.trip.min(trip);
        }
        None => found.push(Repeat {
            time_ms: [time_ms; 2],
            level,
            inverted: [false; 2],
            trip,
            tap,
        }),
    }
}
