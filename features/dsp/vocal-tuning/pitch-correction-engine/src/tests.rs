use super::*;
use processor::{Format, Rig};

architect::rt::count_allocations!();

mod conformance {
    processor_conformance::suite!(|| crate::PitchCorrection::new(time::SampleRate::constant(48_000)).1);
}

const RATE: u32 = 48_000;
const FRAMES: u32 = 128;

/// A voice of a kind: a buzz at `hz`.
fn buzz(hz: f64, n: usize) -> f32 {
    let phase = hz * n as f64 / f64::from(RATE) * std::f64::consts::TAU;
    (1..=8)
        .map(|partial| (phase * f64::from(partial)).sin() / f64::from(partial))
        .sum::<f64>() as f32
        * 0.3
}

struct Bench {
    processor: PitchCorrectionProcessor,
    rig: Rig,
    now: usize,
    midi: Vec<MidiEvent>,
    place: Option<TimelineEvent>,
}

impl Bench {
    fn new() -> (PitchCorrectionController, Bench) {
        let (control, processor) = PitchCorrection::new(SampleRate::constant(RATE));
        let rig = Rig::new(
            &processor,
            &Format {
                max_frames: FRAMES,
                channels: 2,
                events: 8,
            },
        );
        (
            control,
            Bench {
                processor,
                rig,
                now: 0,
                midi: Vec::with_capacity(8),
                place: None,
            },
        )
    }

    fn sing(&mut self, hz: f64, blocks: usize) -> Vec<f32> {
        let mut heard = Vec::with_capacity(blocks * FRAMES as usize);
        for _ in 0..blocks {
            self.rig.clear_inputs(FRAMES);
            let input = self.rig.input::<Audio>(0).unwrap();
            for channel in 0..2 {
                for (n, sample) in input.channel_mut(channel).iter_mut().enumerate() {
                    *sample = buzz(hz, self.now + n);
                }
            }
            let keys = self.rig.input::<Midi>(1).unwrap();
            self.midi.drain(..).for_each(|event| {
                keys.push(event);
            });
            if let Some(place) = self.place.take() {
                self.rig.input::<Timeline>(2).unwrap().push(place);
            }
            let block = Block::new(self.now as u64, FRAMES, SampleRate::constant(RATE));
            architect::rt::assert_no_alloc(|| self.rig.run(&mut self.processor, &block));
            heard.extend_from_slice(self.rig.output::<Audio>(0).unwrap().channel(0));
            self.now += FRAMES as usize;
        }
        heard
    }
}

fn slot(id: &str) -> u32 {
    pitch_correction::parameters()
        .iter()
        .position(|parameter| parameter.id == id.into())
        .unwrap() as u32
}

fn at(id: &str, plain: f64) -> (u32, Normalized) {
    let slot = slot(id);
    (slot, pitch_correction::parameters()[slot as usize].normalize(plain))
}

fn feed(control: &PitchCorrectionController, name: &str) -> Vec<f64> {
    control.heard().feeds().into_iter().find(|(feed, _)| feed == name).unwrap().1
}

#[test]
fn a_flat_note_is_brought_up_and_the_page_shows_both() {
    let (control, mut bench) = Bench::new();
    control.set_all([at("speed", 0.0)]);
    // 30 cents under A3.
    bench.sing(220.0 * 2f64.powf(-0.3 / 12.0), 200);
    let (sung, played) = (feed(&control, "pitch_sung"), feed(&control, "pitch_played"));
    assert_eq!((sung.len(), played.len()), (POINTS, POINTS));
    assert!((sung[POINTS - 1] + 30.0).abs() < 2.0, "{}", sung[POINTS - 1]);
    assert!(played[POINTS - 1].abs() < 2.0, "{}", played[POINTS - 1]);
    let note = feed(&control, "pitch_note");
    assert_eq!((note[0], note[1]), (57.0, sung[POINTS - 1]));
}

#[test]
fn a_note_outside_the_key_goes_to_the_keys_nearest() {
    let (control, mut bench) = Bench::new();
    control.set_all([at("speed", 0.0), at("key", 0.0), at("scale", 1.0)]);
    // A little under A flat, in C major: G.
    bench.sing(440.0 * 2f64.powf((55.9 - 69.0) / 12.0), 200);
    assert_eq!(feed(&control, "pitch_note")[0], 55.0);
}

#[test]
fn a_new_delay_waits_for_the_graph_to_make_room() {
    let (control, mut bench) = Bench::new();
    let first = control.latency();
    bench.processor.compensate(first);
    control.set_all([at("latency", 1.0)]);
    bench.sing(220.0, 1);
    assert!(control.latency() < 48, "under a millisecond");
    assert_eq!(bench.processor.latency(), first);
    bench.processor.compensate(control.latency());
    assert_eq!(bench.processor.latency(), control.latency());
    assert!(control.most_latency() >= first);
}

#[test]
fn unmixed_its_the_input_as_late_as_it_says() {
    let (control, mut bench) = Bench::new();
    control.set_all([at("mix", 0.0)]);
    let out = bench.sing(200.0, 50);
    let late = bench.processor.latency() as usize;
    assert!(
        out[late..]
            .iter()
            .enumerate()
            .all(|(n, sample)| (sample - buzz(200.0, n)).abs() < 1e-6)
    );
}

#[test]
fn every_control_turned_while_it_plays_allocates_nothing() {
    let (control, mut bench) = Bench::new();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for n in 0..500_u32 {
                control.set_all((0..COUNT as u32).map(|slot| (slot, Normalized::new(f64::from((n * 7 + slot * 13) % 101) / 100.0))));
            }
        });
        bench.sing(180.0, 400);
    });
}

/// The note it goes to.
fn note(control: &PitchCorrectionController) -> f64 {
    feed(control, "pitch_note")[0]
}

fn hz(note: f64) -> f64 {
    440.0 * 2f64.powf((note - 69.0) / 12.0)
}

#[test]
fn notes_held_on_midi_are_where_it_goes_and_the_key_when_none_is() {
    let (control, mut bench) = Bench::new();
    control.set_all([at("speed", 0.0), at("scale", 1.0), at("target", 1.0)]);
    bench.sing(hz(57.1), 60);
    assert_eq!(note(&control), 57.0, "nothing held: the key's A");
    bench.midi.push(MidiEvent::note_on(5, 0, 71, 100));
    bench.midi.push(MidiEvent::note_on(5, 0, 68, 100));
    bench.sing(hz(57.1), 60);
    assert_eq!(note(&control), 56.0, "the G sharp held, two octaves down");
    bench.midi.push(MidiEvent::note_off(0, 0, 71));
    bench.midi.push(MidiEvent::note_off(0, 0, 68));
    bench.sing(hz(57.1), 60);
    assert_eq!(note(&control), 57.0);
}

#[test]
fn the_songs_chord_bends_the_key_while_it_lasts() {
    let (control, mut bench) = Bench::new();
    control.set_all([at("speed", 0.0), at("scale", 1.0), at("target", 2.0)]);
    let a = pitch_correction::Chord {
        root: 9,
        notes: Notes(1 << 9 | 1 << 1 | 1 << 4),
    };
    assert!(control.set_chords(vec![ChordSpan {
        start: 1.0,
        end: 2.0,
        chord: a
    }]));
    let song = |seconds: f64| TimelineEvent {
        position: time::Samples((seconds * f64::from(RATE)) as i64),
        playing: true,
        ..TimelineEvent::default()
    };
    // C4, a little sharp: C in the key, C sharp over an A chord.
    bench.place = Some(song(0.0));
    bench.sing(hz(60.4), 60);
    assert_eq!(note(&control), 60.0);
    let half_second = RATE as usize / FRAMES as usize / 2;
    bench.place = Some(song(0.9));
    bench.sing(hz(60.4), half_second);
    assert_eq!(note(&control), 61.0);
    let keys = [0, 1, 2].map(|key| feed(&control, &format!("pitch_key_{key}"))[0]);
    assert_eq!(keys, [0.0, 1.0, 0.4], "the page shows C off, C sharp aimed at");
    bench.sing(hz(60.4), 2 * half_second);
    assert_eq!(note(&control), 60.0, "after it, the key again");
    // Lists replaced come back to be freed.
    assert!(control.set_chords(Vec::new()));
    bench.sing(hz(60.4), 1);
    assert!(control.collect() > 0);
}

#[test]
fn a_note_switched_off_is_never_gone_to() {
    let (control, mut bench) = Bench::new();
    control.set_all([at("speed", 0.0), at("scale", 1.0), at("note-a", 2.0), at("note-gs", 1.0)]);
    bench.sing(hz(57.2), 60);
    assert_eq!(note(&control), 56.0);
}

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::PitchCorrection::new(time::SampleRate::constant(48_000)),
        |controller, index, value| controller.set_all([(index, value)]),
        &pitch_correction::parameters(),
        &[("output", 0.2), ("mix", 0.0)],
        &["voice", "latency"],
    );
}
