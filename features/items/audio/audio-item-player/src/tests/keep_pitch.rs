//! Following an outside player, the transport's play rate is a correction:
//! with [`KeepPitch`] on, a tone item keeps its pitch at that rate, its
//! timing still follows the playhead, and the splices that keep it up
//! never click. Off (a person's varispeed), pitch moves with speed as
//! before. `process` by hand; no device, thread or sleep.

use std::sync::Arc;

use crate::{AudioItemPlayer, KeepPitch, clip};
use audio::Audio;
use audio_item::AudioItem;
use item::ItemId;
use media::Decoded;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const HZ: f64 = 48_000.0;
const BLOCK: u32 = 128;
const FORMAT: Format = Format {
    max_frames: BLOCK,
    channels: 2,
    events: 8,
};
const TONE: f64 = 440.0;

fn tone(seconds: usize) -> Arc<Decoded> {
    let left: Vec<f32> = (0..seconds * 48_000)
        .map(|n| (0.5 * (std::f64::consts::TAU * TONE * n as f64 / HZ).sin()) as f32)
        .collect();
    Arc::new(Decoded::new(48_000, 48_000, vec![left.clone(), left]))
}

/// `seconds` of a 440 Hz item at play `rate`, keeping pitch or not: the
/// left channel, and where the playhead was on each frame.
fn render(rate: f64, keep: bool, seconds: f64) -> (Vec<f32>, Vec<f64>) {
    render_media(tone(12), rate, keep, seconds)
}

/// A media where every frame says which it is: `n / 1e6`.
fn ramp(seconds: usize) -> Arc<Decoded> {
    let left: Vec<f32> = (0..seconds * 48_000).map(|n| n as f32 / 1e6).collect();
    Arc::new(Decoded::new(48_000, 48_000, vec![left.clone(), left]))
}

fn render_media(media: Arc<Decoded>, rate: f64, keep: bool, seconds: f64) -> (Vec<f32>, Vec<f64>) {
    let item = AudioItem::new("tone.wav").item(ItemId(1), TrackId(1), 0.0, 12.0);
    let (controller, processor) = AudioItemPlayer::pair();
    let flag = KeepPitch::default();
    flag.set(keep);
    let mut processor = processor.keeping_pitch(&flag);
    controller.play(clip(&item, RATE, |_| Some(media.clone())));
    let mut rig = Rig::new(&processor, &FORMAT);
    let (mut out, mut places) = (Vec::new(), Vec::new());
    let mut place = 0.0f64;
    let mut block = Block::new(0, BLOCK, RATE);
    while (out.len() as f64) < seconds * HZ {
        rig.clear_inputs(BLOCK);
        let whole = place.floor();
        let event = TimelineEvent {
            offset: 0,
            position: Samples(whole as i64),
            playing: true,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate,
            fraction: place - whole,
            looping: Default::default(),
            meter: Default::default(),
        };
        assert!(rig.input::<Timeline>(0).unwrap().push(event));
        rig.run(&mut processor, &block);
        out.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..BLOCK as usize]);
        places.extend((0..BLOCK).map(|n| place + f64::from(n) * rate));
        place += f64::from(BLOCK) * rate;
        block = block.next();
    }
    (out, places)
}

/// The tone's frequency in each 4,800-frame window, from its rising zero
/// crossings (placed between samples linearly).
fn frequencies(out: &[f32]) -> Vec<f64> {
    out.as_chunks::<4_800>()
        .0
        .iter()
        .filter_map(|window| {
            let crossings: Vec<f64> = window
                .windows(2)
                .enumerate()
                .filter(|(_, pair)| pair[0] < 0.0 && pair[1] >= 0.0)
                .map(|(k, pair)| k as f64 + f64::from(pair[0]) / f64::from(pair[0] - pair[1]))
                .collect();
            let (first, last) = (crossings.first()?, crossings.last()?);
            Some((crossings.len() - 1) as f64 * HZ / (last - first))
        })
        .collect()
}

fn cents(hz: f64) -> f64 {
    1_200.0 * (hz / TONE).log2()
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

#[test]
fn a_correction_of_a_tenth_of_a_percent_keeps_440_hz() {
    for rate in [1.001, 0.999] {
        let (out, _) = render(rate, true, 10.0);
        let found = frequencies(&out[4_800..]);
        let pitch = cents(median(found.clone()));
        assert!(pitch.abs() < 0.05, "at {rate}: {pitch:.4} cents off 440 Hz");
        // Every window but those a splice falls in is the tone exactly.
        let exact = found.iter().filter(|hz| cents(**hz).abs() < 0.05).count();
        assert!(
            exact * 10 >= found.len() * 8,
            "at {rate}: only {exact} of {} windows at 440 Hz",
            found.len()
        );
    }
}

#[test]
fn a_correction_still_follows_the_playhead() {
    // Each frame heard is the media's frame within a splice's reach (2 ms)
    // of the playhead, all 10 s at +0.1 % or -0.1 % (10 ms pulled either
    // way by the end).
    for rate in [1.001, 0.999] {
        let (out, places) = render_media(ramp(12), rate, true, 10.0);
        let worst = out
            .iter()
            .zip(&places)
            .skip(1)
            .map(|(heard, place)| (f64::from(*heard) * 1e6 - place).abs())
            .fold(0.0, f64::max);
        assert!(worst <= 98.0, "at {rate}: heard {worst:.1} frames off the playhead");
        let pulled = places[out.len() - 1] - (out.len() - 1) as f64;
        assert!(pulled.abs() > 400.0, "at {rate}: the playhead moved {pulled:.0} frames off rate 1");
    }
}

#[test]
fn the_splices_never_click() {
    // A 0.5 sine at 440 Hz moves at most 0.029 a sample; a splice's
    // crossfade adds next to nothing to that.
    let steepest = 0.5 * std::f64::consts::TAU * TONE / HZ;
    for rate in [1.001, 0.999, 1.01, 0.99] {
        let (out, _) = render(rate, true, 4.0);
        let jump = out
            .windows(2)
            .skip(1)
            .map(|pair| f64::from((pair[1] - pair[0]).abs()))
            .fold(0.0, f64::max);
        assert!(
            jump <= steepest * 1.05,
            "at {rate}: a step of {jump:.4} (the tone's steepest {steepest:.4})"
        );
    }
}

#[test]
fn a_persons_varispeed_moves_pitch_with_speed_as_before() {
    let (out, _) = render(1.01, false, 2.0);
    let pitch = cents(median(frequencies(&out[4_800..])));
    let wanted = cents(TONE * 1.01);
    assert!((pitch - wanted).abs() < 0.5, "{pitch:.3} cents, not {wanted:.3}");
}

/// The cost, `TRACKS` tracks (default 100) of one stem each for 10 s:
/// rate 1 as it is, a correction with pitch kept, and the same rate as a
/// varispeed (sinc). The recital's biggest song plays 36 tracks of audio;
/// the whole setlist, 288.
/// `TRACKS=36 cargo test -p audio-item-player --test keep_pitch -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn cost_of_keeping_pitch_on_100_stems() {
    let media = tone(12);
    let tracks: usize = std::env::var("TRACKS").ok().and_then(|n| n.parse().ok()).unwrap_or(100);
    for (name, rate, keep) in [
        ("rate 1", 1.0, true),
        ("kept 1.001", 1.001, true),
        ("varispeed 1.001", 1.001, false),
    ] {
        let mut players: Vec<_> = (0..tracks)
            .map(|_| {
                let (controller, processor) = AudioItemPlayer::pair();
                let flag = KeepPitch::default();
                flag.set(keep);
                let item = AudioItem::new("tone.wav").item(ItemId(1), TrackId(1), 0.0, 12.0);
                controller.play(clip(&item, RATE, |_| Some(media.clone())));
                let processor = processor.keeping_pitch(&flag);
                let rig = Rig::new(&processor, &FORMAT);
                (controller, processor, rig)
            })
            .collect();
        let started = std::time::Instant::now();
        let (mut place, mut block) = (0.0f64, Block::new(0, BLOCK, RATE));
        let blocks = (10.0 * HZ) as u32 / BLOCK;
        for _ in 0..blocks {
            let whole = place.floor();
            let event = TimelineEvent {
                offset: 0,
                position: Samples(whole as i64),
                playing: true,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate,
                fraction: place - whole,
                looping: Default::default(),
                meter: Default::default(),
            };
            for (_, processor, rig) in &mut players {
                rig.clear_inputs(BLOCK);
                rig.input::<Timeline>(0).unwrap().push(event);
                rig.run(processor, &block);
            }
            place += f64::from(BLOCK) * rate;
            block = block.next();
        }
        let spent = started.elapsed().as_secs_f64();
        println!(
            "{tracks} tracks, {name}: {:.1} ms for 10 s ({:.2} % of one core)",
            spent * 1e3,
            spent / 10.0 * 100.0
        );
    }
}
