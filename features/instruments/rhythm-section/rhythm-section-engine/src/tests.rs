//! The bass and the kit by hand: struck, heard, and never too loud.

use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

use crate::RhythmSection;

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 128;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 64,
};
const DRUMS: [u8; 8] = [36, 37, 38, 42, 43, 48, 49, 51];

processor_conformance::suite!(|| RhythmSection::new(RATE));

/// `seconds` of both sides, handed `events` by the frame each is on.
fn heard(events: &[(u64, MidiEvent)], seconds: f64) -> Vec<[f32; 2]> {
    let mut section = RhythmSection::new(RATE);
    let mut rig = Rig::new(&section, &FORMAT);
    let blocks = (seconds * 48_000.0) as u64 / u64::from(FRAMES);
    let mut out = Vec::with_capacity((blocks * u64::from(FRAMES)) as usize);
    let mut block = Block::new(0, FRAMES, RATE);
    architect::rt::assert_no_alloc(|| {
        for n in 0..blocks {
            let from = n * u64::from(FRAMES);
            rig.clear_inputs(FRAMES);
            if let Some(input) = rig.input::<Midi>(0) {
                for (at, event) in events.iter().filter(|(at, _)| (from..from + u64::from(FRAMES)).contains(at)) {
                    input.push(MidiEvent {
                        offset: (at - from) as u32,
                        ..*event
                    });
                }
            }
            rig.run(&mut section as &mut dyn Processor, &block);
            block = block.next();
            if let Some(audio) = rig.output::<Audio>(0) {
                out.extend(
                    audio
                        .channel(0)
                        .iter()
                        .zip(audio.channel(1))
                        .take(FRAMES as usize)
                        .map(|(l, r)| [*l, *r]),
                );
            }
        }
    });
    out
}

fn peak(heard: &[[f32; 2]]) -> f32 {
    heard.iter().flatten().fold(0.0, |peak, sample| peak.max(sample.abs()))
}

/// The left side's own pitch, hertz: the lag it is most like itself at.
fn pitch(heard: &[[f32; 2]]) -> f64 {
    let left: Vec<f64> = heard.iter().map(|sides| f64::from(sides[0])).collect();
    let alike = |lag: usize| left.iter().zip(&left[lag..]).map(|(a, b)| a * b).sum::<f64>() / (left.len() - lag) as f64;
    let best = (300..1_400).max_by(|a, b| alike(*a).total_cmp(&alike(*b))).expect("a lag");
    48_000.0 / best as f64
}

#[test]
fn a_bass_note_is_in_tune_and_stops_when_let_go() {
    let played = [(100, MidiEvent::note_on(0, 0, 33, 100)), (24_000, MidiEvent::note_off(0, 0, 33))];
    let heard = heard(&played, 1.0);
    assert!(peak(&heard[..100]) == 0.0, "not before its frame");
    assert!(peak(&heard[2_000..20_000]) > 0.05);
    let hz = pitch(&heard[4_000..12_000]);
    assert!((hz - 55.0).abs() < 1.0, "an A: {hz}");
    assert!(peak(&heard[36_000..]) < 0.001, "let go");
}

#[test]
fn every_drum_sounds_and_dies_away() {
    for note in DRUMS {
        let heard = heard(&[(10, MidiEvent::note_on(0, 9, note, 110))], 2.5);
        assert!(peak(&heard[..10]) == 0.0 && peak(&heard) > 0.05, "{note} is heard");
        assert!(peak(&heard[100_000..]) == 0.0, "{note} dies away");
    }
    assert!(
        peak(&heard(&[(0, MidiEvent::note_on(0, 9, 60, 110))], 0.5)) == 0.0,
        "no drum has that note"
    );
}

#[test]
fn harder_is_louder() {
    for (channel, note) in [(0, 33), (9, 36), (9, 42)] {
        let at = |velocity| peak(&heard(&[(0, MidiEvent::note_on(0, channel, note, velocity))], 0.5));
        assert!(at(120) > at(80) && at(80) > at(40), "{channel} {note}");
    }
}

#[test]
fn a_downbeat_with_everything_on_it_leaves_room_for_the_piano() {
    let on = |channel, note| (0, MidiEvent::note_on(0, channel, note, 110));
    let loudest = peak(&heard(&[on(0, 28), on(9, 36), on(9, 49), on(9, 51)], 1.0));
    assert!((0.2..0.8).contains(&loudest), "{loudest}");
}

#[test]
fn more_strokes_than_it_holds_are_still_a_block() {
    let roll: Vec<(u64, MidiEvent)> = (0..400_u64)
        .map(|n| (n * 60, MidiEvent::note_on(0, 9, DRUMS[n as usize % 8], 100)))
        .collect();
    assert!(heard(&roll, 1.0).iter().flatten().all(|sample| sample.is_finite()));
}
