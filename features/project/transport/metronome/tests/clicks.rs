//! The metronome, called by hand: the timeline written into its input,
//! every frame of its output compared with clicks computed here.

use audio::Audio;
use metronome::{LEVEL, Metronome, PITCH, SECONDS};
use processor::{Format, Processor, Rig, conformance};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 8,
};
const FRAMES: u32 = 512;

/// The click, computed again here from its definition.
fn click() -> Vec<f32> {
    let length = (SECONDS * 48_000.0) as usize;
    (0..length)
        .map(|n| {
            let fade = 1.0 - n as f64 / length as f64;
            (f64::from(LEVEL) * fade * (std::f64::consts::TAU * PITCH * n as f64 / 48_000.0).cos()) as f32
        })
        .collect()
}

/// Silence `frames` long with a click starting on each frame of `onsets`.
fn expected(frames: usize, onsets: &[usize]) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    for onset in onsets {
        for (n, sample) in click().iter().enumerate() {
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
        metronome: true,
    }
}

/// Run `blocks` blocks; `timeline(n)` gives block `n`'s timeline events.
/// Returns the left channel, and checks the right is the same.
fn render(blocks: u32, timeline: impl Fn(u32) -> Vec<TimelineEvent>) -> Vec<f32> {
    let mut metronome = Metronome::new(RATE);
    let mut rig = Rig::new(&metronome, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut left = vec![];
    for n in 0..blocks {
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

/// `left` is `frames` long, silent but for a click on each of `onsets`.
/// A failure names the first frame that's wrong, not every sample.
fn assert_clicks(left: &[f32], frames: usize, onsets: &[usize]) {
    let expected = expected(frames, onsets);
    assert_eq!(left.len(), frames);
    let wrong = left.iter().zip(&expected).position(|(got, want)| got != want);
    assert_eq!(
        wrong.map(|n| (n, left[n], expected[n])),
        None,
        "(frame, got, wanted): clicks wanted on {onsets:?}"
    );
}

/// The frames where a click starts: the output is the expected one exactly.
fn onsets(left: &[f32]) -> Vec<usize> {
    (0..left.len())
        .filter(|n| left[*n] == LEVEL && (*n == 0 || left[n - 1] == 0.0 || left[*n] != left[n - 1]))
        .collect()
}

#[test]
fn it_passes_the_processor_checks() {
    assert_eq!(conformance(&mut Metronome::new(RATE), &FORMAT), Ok(()));
}

#[test]
fn every_beat_clicks_on_its_own_frame() {
    // 120 bpm at 48 kHz: a beat every 24,000 samples. Two seconds of blocks.
    let left = render(188, |n| vec![playing(0, i64::from(n * FRAMES), 120.0)]);
    assert_clicks(&left, 188 * 512, &[0, 24_000, 48_000, 72_000, 96_000]);
}

#[test]
fn its_measured_latency_is_its_declared_latency() {
    // From a beat in the middle of a block, measured in the output.
    let beat: i64 = 24_000;
    let left = render(4, |n| vec![playing(0, beat - 100 - 512 + i64::from(n * FRAMES), 120.0)]);
    let first = left.iter().position(|sample| *sample != 0.0).expect("it clicked");
    assert_eq!(
        first,
        512 + 100 + Metronome::new(RATE).latency() as usize,
        "the beat's frame, plus the latency it declares"
    );
    assert_eq!(Metronome::new(RATE).latency(), 0);
}

#[test]
fn a_beat_between_samples_clicks_on_the_frame_after() {
    // 130 bpm: 22,153.846… samples a beat, so beat 1 clicks on 22,154 and beat 2 on 44,308.
    let left = render(100, |n| vec![playing(0, i64::from(n * FRAMES), 130.0)]);
    assert_clicks(&left, 100 * 512, &[0, 22_154, 44_308]);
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
    assert_clicks(&left, 1_024, &[310]);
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
    assert_clicks(&left, 1_536, &[0]);
    assert_eq!(onsets(&left), [0]);
}
