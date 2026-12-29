//! A synced delay follows the transport's tempo from its `timeline` input:
//! a quarter note repeats every 24,000 frames at 120 bpm and 48 kHz, and
//! every 48,000 at 60 bpm, through a tempo change in the middle of a block,
//! on the frame it happens. With no timeline (run by hand) a synced time
//! plays its free time.

use crate::{Delay, Values};
use audio::Audio;
use delay::id;
use dsp_core::time::{Flavour, MusicalTime, NoteValue};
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

/// A synced quarter-note delay, all wet, its repeats at half the level of
/// the one before, the tone wide open (a darker tone's filter, in the
/// loop, moves each later repeat's peak a few frames).
fn quarter_note() -> Values {
    let mut values = Values::default();
    let at = |name: &str| delay::position(name).expect("a delay parameter");
    values.0[at(id::TIME_SYNC)] = 1.0;
    values.0[at(id::LINK)] = 1.0;
    values.0[at(id::NOTE_LEFT)] = MusicalTime::new(NoteValue::Quarter, Flavour::Straight).index() as f64;
    values.0[at(id::FEEDBACK)] = 0.5;
    values.0[at(id::TONE)] = 1.0;
    values.0[at(id::MIX)] = 1.0;
    values
}

/// Play `frames` with impulses at `clicks`, the transport playing from 0
/// at `bpm` and turning to `then` at `(frame, bpm)` when given (or no
/// timeline at all when `bpm` is `None`): the left channel out.
fn play(frames: usize, clicks: &[usize], bpm: Option<f64>, then: Option<(usize, f64)>) -> Vec<f32> {
    play_values(quarter_note(), frames, clicks, bpm, then)
}

/// The same, set to `values`.
fn play_values(values: Values, frames: usize, clicks: &[usize], bpm: Option<f64>, then: Option<(usize, f64)>) -> Vec<f32> {
    let (_, mut delay) = Delay::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&delay, &FORMAT);
    let mut out = Vec::with_capacity(frames);
    let mut block = Block::new(0, FRAMES, RATE);
    while out.len() < frames {
        rig.clear_inputs(FRAMES);
        let start = block.start as usize;
        for &click in clicks.iter().filter(|k| (start..start + FRAMES as usize).contains(k)) {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[click - start] = 1.0;
            }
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
        rig.run(&mut delay, &block);
        out.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..FRAMES as usize]);
        block = block.next();
    }
    out.truncate(frames);
    out
}

/// Where the loudest sample is in `range`.
fn loudest(heard: &[f32], range: std::ops::Range<usize>) -> usize {
    range.clone().max_by(|a, b| heard[*a].abs().total_cmp(&heard[*b].abs())).unwrap()
}

#[test]
fn a_quarter_note_repeats_every_24000_frames_at_120_bpm() {
    let heard = play(80_000, &[1_000], Some(120.0), None);
    assert_eq!(loudest(&heard, 12_000..36_000), 25_000);
    assert_eq!(loudest(&heard, 36_000..60_000), 49_000);
    assert!(
        heard[..24_000].iter().all(|s| s.abs() < 1e-6),
        "all wet: nothing before the first repeat"
    );
}

#[test]
fn a_quarter_note_repeats_every_48000_frames_at_60_bpm() {
    let heard = play(110_000, &[1_000], Some(60.0), None);
    assert_eq!(loudest(&heard, 24_000..72_000), 49_000);
    assert_eq!(loudest(&heard, 72_000..110_000), 97_000);
}

#[test]
fn a_tempo_change_mid_block_is_followed_from_its_frame() {
    // 120 bpm, then 60 from frame 60,100 (inside a block); a click before
    // and one well after.
    let heard = play(220_000, &[1_000, 100_000], Some(120.0), Some((60_100, 60.0)));
    assert_eq!(loudest(&heard, 12_000..36_000), 25_000, "at 120: a quarter is 24,000 frames");
    assert_eq!(loudest(&heard, 130_000..170_000), 148_000, "at 60: a quarter is 48,000 frames");
    assert_eq!(loudest(&heard, 170_000..220_000), 196_000);
}

#[test]
fn with_no_timeline_a_synced_time_plays_its_free_time() {
    let free_ms = Values::default().0[delay::position(id::TIME_LEFT).unwrap()];
    let heard = play(60_000, &[1_000], None, None);
    let free = (free_ms / 1000.0 * 48_000.0).round() as usize;
    assert_eq!(loudest(&heard, 2_000..1_000 + free + 2_000), 1_000 + free);
}

#[test]
fn a_new_delay_repeats_on_the_songs_eighth() {
    // As it opens, but all wet and wide open so its repeat is easy to find.
    let mut values = Values::default();
    values.0[delay::position(id::MIX).unwrap()] = 1.0;
    values.0[delay::position(id::TONE).unwrap()] = 1.0;
    let heard = play_values(values, 40_000, &[1_000], Some(120.0), None);
    assert_eq!(loudest(&heard, 6_000..20_000), 13_000, "at 120 an eighth is 12,000 frames");
    let heard = play_values(values, 40_000, &[1_000], Some(90.0), None);
    assert_eq!(loudest(&heard, 6_000..24_000), 17_000, "at 90, 16,000");
}

/// A bucket-brigade delay holds 80 to 800 ms: a quarter at 70 bpm is 857,
/// so it plays the eighth, 429, not 800, which is no note of the song. The
/// same when the host has no transport and writes the note's time itself.
#[test]
fn a_note_too_long_for_the_machine_plays_its_half() {
    let mut values = quarter_note();
    let analog = delay::profiles::PROFILES
        .iter()
        .position(|p| p.style == delay::DelayStyle::Bbd)
        .expect("a bucket-brigade profile");
    values.0[delay::position(id::PROFILE).unwrap()] = analog as f64;
    let quarter = 60_000.0 / 70.0;
    let first = |tempo, values: &Values| crate::repeats(values, tempo, 3_000.0, 1)[0].time_ms[0];
    assert!((first(Some(70.0), &values) - quarter / 2.0).abs() < 1.0);
    values.0[delay::position(id::TIME_LEFT).unwrap()] = quarter;
    assert!((first(None, &values) - quarter / 2.0).abs() < 1.0);
    // A free time stays the time that was dialled, held to the machine's.
    values.0[delay::position(id::TIME_SYNC).unwrap()] = 0.0;
    assert!((first(None, &values) - 800.0).abs() < 1.0);
}

/// What a panel draws: the sound, then a row for every repeat where it
/// plays; as long whatever it does, and nothing measured until it is asked.
#[test]
fn the_feeds_have_every_repeat_at_the_songs_tempo() {
    use delay::live::{REPEATS, ROW, rows};
    let (controller, mut delay) = Delay::with_values(quarter_note(), RATE, FRAMES);
    let mut rig = Rig::new(&delay, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut run = |blocks: usize| {
        for _ in 0..blocks {
            rig.clear_inputs(FRAMES);
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[..FRAMES as usize].fill(0.5);
            }
            rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
                offset: 0,
                position: Samples(block.start as i64),
                playing: true,
                bpm: 100.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            });
            rig.run(&mut delay, &block);
            block = block.next();
        }
    };
    run(4);
    let feed = |name: &str| {
        let feeds = controller.feeds();
        feeds
            .into_iter()
            .find(|(id, _)| id == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .1
    };
    let first = feed("repeats");
    assert_eq!(first.len(), REPEATS * ROW);
    // Asked for: from here on it is measured.
    run(60);
    let feed_now = feed("repeats");
    let shown: Vec<_> = rows(&feed_now).collect();
    assert_eq!(shown[0].time_ms, [0.0, 0.0]);
    assert!((shown[0].lit_db[0] + 6.0).abs() < 3.5, "the sound now: {:?}", shown[0]);
    // A quarter note at 100, and at half the level each time round.
    for (n, repeat) in shown[1..5].iter().enumerate() {
        let trip = n as f64 + 1.0;
        assert_eq!(repeat.trip, trip);
        assert!((repeat.time_ms[0] - 600.0 * trip).abs() < 1.0, "{repeat:?}");
        assert!((repeat.level_db[0] + 6.02 * n as f64).abs() < 0.1, "{repeat:?}");
    }
    assert!(shown.len() < 12, "a repeat too quiet to see is none");
    assert_eq!(feed("loop_left").len(), crate::meters::BINS);
    let loudest = |values: Vec<f64>| values.into_iter().fold(f64::NEG_INFINITY, f64::max);
    assert!(loudest(feed("spectrum_wet")) > -30.0);
    // The track isn't played any more, another being soloed: nothing of it
    // stays on the picture.
    for _ in 0..40 {
        let _ = controller.feeds();
    }
    assert_eq!(loudest(feed("spectrum_wet")), -120.0);
    assert!(rows(&feed("repeats")).all(|r| r.lit_db[0] < -60.0));
    run(60);
    let _ = controller.feeds();
    run(60);
    assert!(loudest(feed("spectrum_wet")) > -30.0, "and it is back");
}
