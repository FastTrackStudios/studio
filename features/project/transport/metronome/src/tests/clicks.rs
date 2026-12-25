//! The metronome, called by hand: the timeline written into its input,
//! every frame of its output compared with clicks computed here.

use crate::{ACCENT_PITCH, LEVEL, MetronomeController, PITCH, SECONDS};
use audio::Audio;
use processor::{Format, Processor, Rig};
use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};
use time::{Beats, Block, SampleRate, Samples, Seconds};
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 8,
};
const FRAMES: u32 = 512;

/// A click at `pitch`, computed again here from its definition.
fn click(pitch: f64) -> Vec<f32> {
    let length = (SECONDS * 48_000.0) as usize;
    (0..length)
        .map(|n| {
            let fade = 1.0 - n as f64 / length as f64;
            (f64::from(LEVEL) * fade * (std::f64::consts::TAU * pitch * n as f64 / 48_000.0).cos()) as f32
        })
        .collect()
}

/// Silence `frames` long with a click starting on each frame of `onsets`,
/// accented where it says so.
fn expected(frames: usize, onsets: &[(usize, bool)]) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    for (onset, accent) in onsets {
        for (n, sample) in click(if *accent { ACCENT_PITCH } else { PITCH }).iter().enumerate() {
            if let Some(out) = out.get_mut(onset + n) {
                *out += sample;
            }
        }
    }
    out
}

fn playing(offset: u32, position: i64, bpm: f64) -> TimelineEvent {
    TimelineEvent {
        offset,
        position: Samples(position),
        playing: true,
        bpm,
        quarters_past: 0.0,
        metronome: true,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    }
}

/// Playing on from `start`, one event a block.
fn from(start: i64) -> impl Fn(u32) -> Vec<TimelineEvent> {
    move |n| vec![playing(0, start + i64::from(n * FRAMES), 120.0)]
}

/// Run `blocks` blocks, following `map` if there is one; `timeline(n)`
/// gives block `n`'s timeline events, and `before(n, controller)` runs
/// before block `n`. Returns the left channel, and checks the right is the
/// same.
fn render_with(
    map: Option<&TempoMap>,
    blocks: u32,
    timeline: impl Fn(u32) -> Vec<TimelineEvent>,
    mut before: impl FnMut(u32, &MetronomeController),
) -> Vec<f32> {
    let (controller, mut metronome) = crate::metronome(RATE);
    if let Some(map) = map {
        controller.follow(map);
    }
    let mut rig = Rig::new(&metronome, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut left = vec![];
    for n in 0..blocks {
        before(n, &controller);
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Timeline>(0).expect("a timeline input");
        timeline(n).into_iter().for_each(|event| assert!(input.push(event)));
        rig.run(&mut metronome, &block);
        let out = rig.output::<Audio>(0).expect("an audio output");
        assert_eq!(
            out.channel(0)[..FRAMES as usize],
            out.channel(1)[..FRAMES as usize],
            "every channel clicks"
        );
        left.extend_from_slice(&out.channel(0)[..FRAMES as usize]);
        block = block.next();
    }
    left
}

/// No project followed: the transport's tempo.
fn render(blocks: u32, timeline: impl Fn(u32) -> Vec<TimelineEvent>) -> Vec<f32> {
    render_with(None, blocks, timeline, |_, _| {})
}

/// Following `map`.
fn render_map(map: &TempoMap, blocks: u32, timeline: impl Fn(u32) -> Vec<TimelineEvent>) -> Vec<f32> {
    render_with(Some(map), blocks, timeline, |_, _| {})
}

/// `left` is `frames` long, silent but for a click on each of `onsets`.
/// A failure names the first frame that's wrong, not every sample.
fn assert_clicks(left: &[f32], frames: usize, onsets: &[(usize, bool)]) {
    let expected = expected(frames, onsets);
    assert_eq!(left.len(), frames);
    let wrong = left.iter().zip(&expected).position(|(got, want)| got != want);
    assert_eq!(
        wrong.map(|n| (n, left[n], expected[n])),
        None,
        "(frame, got, wanted): clicks wanted on {onsets:?}"
    );
}

/// The frames where a click starts, and whether it's accented: a click
/// starts at full level and the frame before is silent or a different
/// sample (one click cut off by the next).
fn onsets(left: &[f32]) -> Vec<(usize, bool)> {
    let accent = click(ACCENT_PITCH);
    (0..left.len())
        .filter(|n| left[*n] == LEVEL && (*n == 0 || left[n - 1] == 0.0 || left[*n] != left[n - 1]))
        .map(|n| (n, left.get(n + 1) == accent.get(1)))
        .collect()
}

/// `bpm` from 0, in `signature`, changing at each of `points`.
fn map(bpm: f64, signature: TimeSignature, points: impl IntoIterator<Item = TempoPoint>) -> TempoMap {
    TempoMap::from_points(bpm, signature, points)
}

fn meter(at: f64, bpm: f64, numerator: u32, denominator: u32) -> TempoPoint {
    TempoPoint {
        signature: Some(TimeSignature::new(numerator, denominator)),
        ..TempoPoint::new(at, bpm)
    }
}

// ── no project: the transport's tempo, 4/4 ──────────────────────────────

#[test]
fn every_beat_clicks_on_its_own_frame() {
    // 120 bpm at 48 kHz: a beat every 24,000 samples. Two seconds of blocks.
    let left = render(188, from(0));
    assert_clicks(
        &left,
        188 * 512,
        &[(0, true), (24_000, false), (48_000, false), (72_000, false), (96_000, true)],
    );
}

#[test]
fn its_measured_latency_is_its_declared_latency() {
    // From a beat in the middle of a block, measured in the output.
    let beat: i64 = 24_000;
    let left = render(4, from(beat - 100 - 512));
    let first = left.iter().position(|sample| *sample != 0.0).expect("it clicked");
    let (_, metronome) = crate::metronome(RATE);
    assert_eq!(
        first,
        512 + 100 + metronome.latency() as usize,
        "the beat's frame, plus the latency it declares"
    );
    assert_eq!(metronome.latency(), 0);
}

#[test]
fn a_beat_between_samples_clicks_on_the_frame_after() {
    // 130 bpm: 22,153.846… samples a beat, so beat 1 clicks on 22,154 and beat 2 on 44,308.
    let left = render(100, |n| vec![playing(0, i64::from(n * FRAMES), 130.0)]);
    assert_clicks(&left, 100 * 512, &[(0, true), (22_154, false), (44_308, false)]);
}

#[test]
fn it_follows_a_jump_inside_a_block() {
    // A loop jumping back to 23,990 on frame 300 of the first block: the
    // beat at 24,000 clicks 10 frames after the jump.
    let left = render(2, |n| {
        if n == 0 {
            vec![playing(0, 30_000, 120.0), playing(300, 23_990, 120.0)]
        } else {
            vec![]
        }
    });
    assert_clicks(&left, 1_024, &[(310, false)]);
}

#[test]
fn stopped_or_turned_off_it_is_silent() {
    let stopped = render(100, |_| {
        vec![TimelineEvent {
            playing: false,
            ..playing(0, 0, 120.0)
        }]
    });
    assert!(stopped.iter().all(|sample| *sample == 0.0));
    let off = render(100, |n| {
        vec![TimelineEvent {
            metronome: false,
            ..playing(0, i64::from(n * FRAMES), 120.0)
        }]
    });
    assert!(off.iter().all(|sample| *sample == 0.0));
}

#[test]
fn a_click_sounding_when_the_transport_stops_dies_away_as_usual() {
    let left = render(3, |n| {
        vec![TimelineEvent {
            playing: n == 0,
            ..playing(0, i64::from(n * FRAMES), 120.0)
        }]
    });
    assert_clicks(&left, 1_536, &[(0, true)]);
    assert_eq!(onsets(&left), [(0, true)]);
}

#[test]
fn before_the_start_it_counts_back_in_the_opening_meter() {
    // From 100 frames before beat −1: beat −1 (not a downbeat), then bar 1.
    let left = render(100, from(-24_100));
    assert_clicks(&left, 100 * 512, &[(100, false), (24_100, true), (48_100, false)]);
}

// ── following the project's tempo map ───────────────────────────────────

#[test]
fn a_project_at_another_tempo_clicks_at_its_tempo_not_the_transports() {
    // 90 bpm in 3/4: a beat every 32,000 samples, a bar every 96,000. The
    // transport says 120 throughout; the project's map wins.
    let left = render_map(&TempoMap::constant(90.0, TimeSignature::new(3, 4)), 200, from(0));
    assert_clicks(&left, 200 * 512, &[(0, true), (32_000, false), (64_000, false), (96_000, true)]);
}

#[test]
fn a_tempo_change_mid_song_moves_the_beats_after_it() {
    // 120 bpm, then 60 from 0.6 s (beat 1.2): beat 2 is 0.8 of a 60 bpm
    // beat later, 1.4 s; then a beat a second.
    let song = map(120.0, TimeSignature::COMMON, [TempoPoint::new(0.6, 60.0)]);
    let left = render_map(&song, 330, from(0));
    assert_clicks(
        &left,
        330 * 512,
        &[(0, true), (24_000, false), (67_200, false), (115_200, false), (163_200, true)],
    );
}

#[test]
fn a_ramp_clicks_where_the_tempo_map_puts_each_beat() {
    // 60 to 180 bpm along a straight line over 4 s: each beat where the
    // map's own `seconds_at` says, on the first frame at or after it.
    let song = map(
        60.0,
        TimeSignature::COMMON,
        [
            TempoPoint {
                shape: TempoShape::Linear,
                ..TempoPoint::new(0.0, 60.0)
            },
            TempoPoint::new(4.0, 180.0),
        ],
    );
    let blocks = 500;
    let left = render_map(&song, blocks, from(0));
    let wanted: Vec<(usize, bool)> = (0..)
        .map(|beat: u32| {
            let frame = (song.seconds_at(Beats(f64::from(beat))).0 * 48_000.0 - 1e-6).ceil() as usize;
            (frame, beat.is_multiple_of(4))
        })
        .take_while(|(frame, _)| *frame < (blocks * FRAMES) as usize)
        .collect();
    assert!(wanted.len() > 8, "{wanted:?}");
    assert_clicks(&left, (blocks * FRAMES) as usize, &wanted);
}

#[test]
fn a_meter_change_moves_the_accent() {
    // 120 bpm: 4/4, 3/4 from bar 2 (2 s), 6/8 from bar 4 (3.5 s): its
    // beats are eighths, 12,000 apart, six to the bar.
    let song = map(120.0, TimeSignature::COMMON, [meter(2.0, 120.0, 3, 4), meter(3.5, 120.0, 6, 8)]);
    let left = render_map(&song, 500, from(0));
    let mut wanted = vec![(0, true), (24_000, false), (48_000, false), (72_000, false)];
    wanted.extend([(96_000, true), (120_000, false), (144_000, false)]);
    wanted.extend((0..8).map(|eighth| (168_000 + eighth * 12_000, eighth % 6 == 0)));
    assert_eq!(onsets(&left), wanted);
    assert_clicks(&left, 500 * 512, &wanted);
}

#[test]
fn a_meter_change_inside_a_bar_starts_a_bar_there() {
    // 4/4 at 120, 3/4 from 1.25 s, half way through beat 3 of bar 1: the
    // tempo map starts bar 2 there, so its downbeat is on 60,000.
    let song = map(120.0, TimeSignature::COMMON, [meter(1.25, 120.0, 3, 4)]);
    let left = render_map(&song, 300, from(0));
    assert_eq!(
        onsets(&left),
        [
            (0, true),
            (24_000, false),
            (48_000, false),
            (60_000, true),
            (84_000, false),
            (108_000, false),
            (132_000, true)
        ]
    );
}

/// A jump while playing lands a fade past where it was sent: the beat it was
/// sent to still clicks.
#[test]
fn a_jump_to_a_beat_clicks_it() {
    let left = render(3, |n| {
        let position = if n == 0 {
            1_000
        } else {
            96_000 + 256 + i64::from((n - 1) * FRAMES)
        };
        vec![playing(0, position, 120.0)]
    });
    assert_eq!(onsets(&left), [(FRAMES as usize, true)]);
}

#[test]
fn a_seek_across_a_tempo_change_clicks_on_the_beats_after_it() {
    // 120, then 60 from 1 s (beat 2): beat 3 is on 96,000. Playing from 0
    // for a block, then sought to 100 frames before it.
    let song = map(120.0, TimeSignature::COMMON, [TempoPoint::new(1.0, 60.0)]);
    let left = render_map(&song, 100, |n| {
        let position = if n == 0 { 0 } else { 95_900 - 512 + i64::from(n * FRAMES) };
        vec![playing(0, position, 120.0)]
    });
    // Beat 3, then beat 4 a 60 bpm beat later: bar 2's downbeat.
    assert_eq!(onsets(&left), [(0, true), (512 + 100, false), (512 + 100 + 48_000, true)]);
    let left = render_map(&song, 100, |n| {
        let position = if n == 0 { 0 } else { 143_900 - 512 + i64::from(n * FRAMES) };
        vec![playing(0, position, 120.0)]
    });
    assert_eq!(
        onsets(&left),
        [(0, true), (512 + 100, true), (512 + 100 + 48_000, false)],
        "beat 4 is bar 2's downbeat"
    );
}

#[test]
fn a_loop_across_a_tempo_change_clicks_on_every_beat_each_time_round() {
    // 120, then 60 from 1 s (beat 2 on 48,000; beat 3 on 96,000). A loop
    // from 40,000 to 100,000, three times round: each time 48,000 and
    // 96,000 click, and the jump back (mid-block) clicks nothing itself.
    let song = map(120.0, TimeSignature::COMMON, [TempoPoint::new(1.0, 60.0)]);
    let (start, end) = (40_000_i64, 100_000_i64);
    let length = end - start;
    let at = |frame: i64| start + frame % length;
    let blocks = (3 * length / i64::from(FRAMES)) as u32;
    let left = render_map(&song, blocks, |n| {
        let first = i64::from(n * FRAMES);
        let mut events = vec![playing(0, at(first), 120.0)];
        let wraps = (first / length + 1) * length;
        if wraps < first + i64::from(FRAMES) {
            events.push(playing((wraps - first) as u32, start, 120.0));
        }
        events
    });
    let wanted: Vec<(usize, bool)> = (0..3)
        .flat_map(|round| [(round * 60_000 + 8_000, false), (round * 60_000 + 56_000, false)])
        .collect();
    assert_eq!(onsets(&left), wanted);
}

#[test]
fn an_edit_to_the_tempo_map_is_heard_from_the_next_block() {
    // At 120 in 4/4 until block 10, when the map becomes 60: from then on
    // a beat a second, counted from the song's start.
    let left = render_with(Some(&TempoMap::default()), 200, from(0), |n, controller| {
        if n == 10 {
            controller.follow(&TempoMap::constant(60.0, TimeSignature::COMMON));
        }
    });
    assert_clicks(&left, 200 * 512, &[(0, true), (48_000, false), (96_000, false)]);
}

#[test]
fn the_grid_lists_the_maps_beats_then_steps_on_for_ever() {
    // A change at 2 s; from bar 2 (2 s) on, 90 bpm in 4/4.
    let song = map(120.0, TimeSignature::COMMON, [TempoPoint::new(2.0, 90.0)]);
    let grid = crate::Grid::of(&song, RATE);
    let clicks: Vec<(i64, bool)> = grid
        .between(0, 96_000 + 5 * 32_000)
        .map(|click| (click.frame, click.accent))
        .collect();
    assert_eq!(
        clicks,
        [
            (0, true),
            (24_000, false),
            (48_000, false),
            (72_000, false),
            (96_000, true),
            (128_000, false),
            (160_000, false),
            (192_000, false),
            (224_000, true)
        ]
    );
    // An hour in, still on the map's beats.
    let hour = 3_600 * 48_000;
    let next = grid.between(hour, hour + 32_000).next().expect("a beat in the hour's first beat");
    let beats = song.beats_at(time::Seconds(next.frame as f64 / 48_000.0)).0;
    assert!((beats - beats.round()).abs() < 1e-6, "{beats}");
}

// ── a count-in: only the beats between two times ────────────────────────

#[test]
fn a_count_in_clicks_its_own_beats_and_not_the_downbeat_after_it() {
    let song = map(120.0, TimeSignature::new(4, 4), []);
    let count = Some((Seconds(0.0), Seconds(2.0)));
    let left = render_with(Some(&song), 282, from(0), |_, metronome| metronome.only_between(count));
    assert_clicks(&left, 282 * 512, &[(0, true), (24_000, false), (48_000, false), (72_000, false)]);
    // Played from inside it: what's left of it. From after it: nothing.
    let left = render_with(Some(&song), 188, from(30_000), |_, metronome| metronome.only_between(count));
    assert_clicks(&left, 188 * 512, &[(18_000, false), (42_000, false)]);
    let left = render_with(Some(&song), 94, from(96_000), |_, metronome| metronome.only_between(count));
    assert_clicks(&left, 94 * 512, &[]);
}

#[test]
fn a_count_in_that_starts_later_waits_for_its_first_beat_and_none_is_every_beat() {
    let song = map(120.0, TimeSignature::new(4, 4), []);
    let left = render_with(Some(&song), 188, from(0), |_, metronome| {
        metronome.only_between(Some((Seconds(1.0), Seconds(1.5))))
    });
    assert_clicks(&left, 188 * 512, &[(48_000, false)]);
    let left = render_with(Some(&song), 188, from(0), |n, metronome| {
        metronome.only_between(if n < 10 { Some((Seconds(0.0), Seconds(0.0))) } else { None });
    });
    assert_clicks(
        &left,
        188 * 512,
        &[(24_000, false), (48_000, false), (72_000, false), (96_000, true)],
    );
}

/// The count-in to a recording clicks with the metronome off, up to where
/// the recording starts; with it on, it adds nothing to the click there is.
#[test]
fn a_recording_is_counted_in_with_the_metronome_off() {
    let song = map(120.0, TimeSignature::new(4, 4), []);
    let count = |_: u32, metronome: &MetronomeController| metronome.count_in(Some((Seconds(0.0), Seconds(1.0))));
    let off = |n: u32| {
        vec![TimelineEvent {
            metronome: false,
            ..playing(0, i64::from(n * FRAMES), 120.0)
        }]
    };
    let left = render_with(Some(&song), 188, off, count);
    assert_clicks(&left, 188 * 512, &[(0, true), (24_000, false)]);
    let left = render_with(Some(&song), 188, from(0), count);
    assert_clicks(
        &left,
        188 * 512,
        &[(0, true), (24_000, false), (48_000, false), (72_000, false), (96_000, true)],
    );
}
