//! A synced tremolo follows the transport's tempo from its `timeline` input:
//! at a quarter note its level dips once every 24,000 frames at 120 bpm and
//! 48 kHz, every 48,000 at 60 bpm, and through a tempo change in the middle
//! of a block the pattern bends on the frame without a jump. With no
//! timeline (run by hand) the transport reads as stopped and a synced
//! tremolo stands still.

use crate::{Modulation, Values};
use audio::Audio;
use modulation::id;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 512;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// The one-cell tremolo, synced to a quarter note, all the way deep.
fn quarter_note_tremolo() -> Values {
    let mut values = Values::default();
    let at = |name: &str| modulation::position(name).expect("a modulation parameter");
    values.0[at(id::PROFILE)] = modulation::profiles::profile_index("trem_opto").expect("the opto tremolo") as f64;
    values.0[at(id::DEPTH)] = 1.0;
    values.0[at(id::RATE_SYNC)] = 1.0;
    values.0[at(id::RATE_NOTE)] = f64::from(modulation::DEFAULT_NOTE);
    values
}

/// Play `frames` of a steady level, the transport playing from 0 at `bpm`
/// and turning to `then` at `(frame, bpm)` when given (or no timeline at
/// all when `bpm` is `None`): the left channel out.
fn play(frames: usize, bpm: Option<f64>, then: Option<(usize, f64)>) -> Vec<f32> {
    let (_, mut tremolo) = Modulation::with_values(quarter_note_tremolo(), RATE, FRAMES);
    let mut rig = Rig::new(&tremolo, &FORMAT);
    let mut out = Vec::with_capacity(frames);
    let mut block = Block::new(0, FRAMES, RATE);
    while out.len() < frames {
        rig.clear_inputs(FRAMES);
        let start = block.start as usize;
        for channel in 0..2 {
            rig.input::<Audio>(0).unwrap().channel_mut(channel).fill(0.5);
        }
        if let Some(bpm) = bpm {
            let event = |offset: u32, bpm: f64| TimelineEvent {
                offset,
                position: Samples(start as i64 + i64::from(offset)),
                playing: true,
                bpm,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            };
            let at_start = then.filter(|(at, _)| *at <= start).map_or(bpm, |(_, then)| then);
            let timeline = rig.input::<Timeline>(1).unwrap();
            timeline.push(event(0, at_start));
            if let Some((at, then)) = then.filter(|(at, _)| (start + 1..start + FRAMES as usize).contains(at)) {
                timeline.push(event((at - start) as u32, then));
            }
        }
        rig.run(&mut tremolo, &block);
        out.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..FRAMES as usize]);
        block = block.next();
    }
    out.truncate(frames);
    out
}

/// Where the level is lowest in `range`.
fn quietest(heard: &[f32], range: std::ops::Range<usize>) -> usize {
    range.clone().min_by(|a, b| heard[*a].abs().total_cmp(&heard[*b].abs())).unwrap()
}

/// The frames between the dips in each of `windows`, one window a cycle.
fn cycles(heard: &[f32], windows: &[std::ops::Range<usize>]) -> Vec<usize> {
    let dips: Vec<usize> = windows.iter().map(|w| quietest(heard, w.clone())).collect();
    dips.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

/// `cycle` is `frames`, within a frame or two (the cell's lag is the same
/// every cycle; the minimum lands on one of the frames either side).
fn about(cycle: usize, frames: usize) -> bool {
    cycle.abs_diff(frames) <= 2
}

#[test]
fn a_quarter_note_cycles_every_24000_frames_at_120_bpm() {
    let heard = play(130_000, Some(120.0), None);
    let windows: Vec<_> = (1..5).map(|n| n * 24_000..n * 24_000 + 24_000).collect();
    let cycles = cycles(&heard, &windows);
    assert!(cycles.iter().all(|c| about(*c, 24_000)), "{cycles:?}");
}

#[test]
fn a_quarter_note_cycles_every_48000_frames_at_60_bpm() {
    let heard = play(250_000, Some(60.0), None);
    let windows: Vec<_> = (1..5).map(|n| n * 48_000..n * 48_000 + 48_000).collect();
    let cycles = cycles(&heard, &windows);
    assert!(cycles.iter().all(|c| about(*c, 48_000)), "{cycles:?}");
}

#[test]
fn a_tempo_change_mid_block_bends_the_pattern_without_a_jump() {
    // 120 bpm, then 60 from frame 60,100 (inside a block).
    let heard = play(330_000, Some(120.0), Some((60_100, 60.0)));
    let before: Vec<_> = (0..2).map(|n| 12_000 + n * 24_000..36_000 + n * 24_000).collect();
    assert!(cycles(&heard, &before).iter().all(|c| about(*c, 24_000)));
    let after: Vec<_> = (0..4).map(|n| 100_000 + n * 48_000..148_000 + n * 48_000).collect();
    assert!(
        cycles(&heard, &after).iter().all(|c| about(*c, 48_000)),
        "{:?}",
        cycles(&heard, &after)
    );
    // No jump: from frame to frame across the change the level moves no
    // more than it does anywhere else.
    let steepest = |range: std::ops::Range<usize>| range.map(|k| (heard[k + 1] - heard[k]).abs()).fold(0.0, f32::max);
    assert!(steepest(60_000..60_200) <= steepest(0..48_000) * 1.01);
}

#[test]
fn with_no_timeline_a_synced_tremolo_stands_still() {
    let heard = play(60_000, None, None);
    let settled = &heard[24_000..];
    let (low, high) = settled.iter().fold((f32::MAX, f32::MIN), |(lo, hi), s| (lo.min(*s), hi.max(*s)));
    assert!(high - low < 1e-3, "{low}..{high}");
}
