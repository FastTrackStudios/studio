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
        (control, Bench { processor, rig, now: 0 })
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
        .position(|parameter| parameter.id.as_str() == id)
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
