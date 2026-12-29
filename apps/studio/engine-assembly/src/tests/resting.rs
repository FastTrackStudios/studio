//! A stopped song rests with an amp model in it ([`crate::idle`]): what the
//! model puts out when it hears nothing doesn't keep the mix running, and
//! whatever wakes it is heard from its first block, as by a mix that never
//! rested. Offline, stepped block by block.

use super::{
    midi_in::{add_block, effect_block, keys},
    recording::{click_and_mic, engine},
};
use crate::Engine;
use effect_chains::Owner;
use midi_ports::Clock;
use mixer::{MixerAction, Monitoring};
use processor::sleep::SILENCE;
use project::{Project as _, ProjectAction};
use std::{path::Path, sync::atomic::Ordering};
use track::TrackId;
use transport::{Transport as _, TransportAction};

const BLOCK: usize = 512;
const SECOND: usize = 48_000 / BLOCK;

/// An amp model at the end of `track`'s chain, a low cut after it, as a DI's
/// is; then `more`.
fn amp(engine: &Engine, folder: &Path, track: u64, more: &[&str]) {
    let weights: Vec<String> = (0..70).map(|k| format!("{:.6}", (f64::from(k) * 0.37).sin() * 0.6)).collect();
    let file = folder.join("amp.nam");
    std::fs::write(
        &file,
        format!(
            r#"{{"version": "0.5.4", "architecture": "LSTM", "sample_rate": 48000, "config": {{"num_layers": 1, "input_size": 1, "hidden_size": 3}}, "weights": [{}]}}"#,
            weights.join(", ")
        ),
    )
    .unwrap();
    let mut model = effect_block(30, "fts:nam", "Amp");
    model.asset = Some(signal::AssetRef::path(file.display().to_string()));
    let mut cut = effect_block(31, "fts:eq", "Low cut");
    for (name, value) in [("freq_1", 140.), ("on_1", 1.), ("q_1", 0.7), ("slope_1", 4.), ("type_1", 3.)] {
        cut.params.insert(name.into(), value);
    }
    let more = (32..).zip(more).map(|(id, effect)| effect_block(id, effect, effect));
    let blocks = [model, cut].into_iter().chain(more);
    engine
        .project
        .execute_all(blocks.map(|block| add_block(Owner::Track(TrackId(track)), block)).collect())
        .unwrap();
}

/// `blocks` blocks: what the device was given, and how many the mix rested through.
fn step(engine: &Engine, blocks: usize) -> (Vec<f32>, u64) {
    let before = engine.wake.rested.load(Ordering::Relaxed);
    let mut samples = Vec::new();
    engine.render_into((blocks * BLOCK) as u64, &mut samples).unwrap();
    (samples, engine.wake.rested.load(Ordering::Relaxed) - before)
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0., |most, sample| sample.abs().max(most))
}

/// The same `song` woken by `wake` after half a second (it hasn't rested)
/// and after eight (it has: the model settling is sound, and three seconds of
/// quiet follow any): the same sound from the first block on, and nothing at
/// the device before it.
fn wakes_as_if_it_never_rested(song: impl Fn(&Path) -> (Engine, Box<dyn FnMut(&Engine)>)) {
    let heard = |wait: usize| {
        let folder = tempfile::tempdir().unwrap();
        let (engine, mut wake) = song(folder.path());
        step(&engine, SECOND / 2);
        let (still, rested) = step(&engine, wait);
        assert!(loudest(&still) <= SILENCE, "going to rest is heard: {}", loudest(&still));
        wake(&engine);
        let (samples, asleep) = step(&engine, 8);
        assert_eq!(asleep, 0, "it slept on");
        (samples, rested)
    };
    let ((awake, none), (woken, rested)) = (heard(1), heard(8 * SECOND));
    assert_eq!(none, 0, "half a second is too short to rest");
    assert!(rested > 4 * SECOND as u64, "it rested through {rested} blocks");
    // The little model turns a note down a long way; it is still 50 dB over
    // what the two may differ by.
    println!("heard at {:.6}", loudest(&awake));
    assert!(loudest(&awake) > 1e-5, "nothing is heard: {}", loudest(&awake));
    let off: Vec<f32> = awake.iter().zip(&woken).map(|(a, b)| a - b).collect();
    assert!(loudest(&off) <= SILENCE, "waking differs by {}", loudest(&off));
}

#[test]
fn play_and_a_jump_are_heard_from_their_first_block() {
    for from in [None, Some(0.49)] {
        wakes_as_if_it_never_rested(|folder| {
            let engine = engine(folder);
            click_and_mic(&engine);
            amp(&engine, folder, 1, &[]);
            let wake = move |engine: &Engine| {
                if let Some(seconds) = from {
                    engine.transport.execute(TransportAction::Seek { seconds }).unwrap();
                    assert_eq!(step(engine, 1).1, 0, "a jump wakes it");
                    assert!((engine.transport.state().position_at(engine.transport.now()).0 - 23_520).abs() < 2);
                }
                engine.transport.execute(TransportAction::Play).unwrap();
            };
            (engine, Box::new(wake))
        });
    }
}

#[test]
fn a_note_is_heard_from_its_first_block() {
    wakes_as_if_it_never_rested(|folder| {
        let clock = Clock::manual(0);
        let (engine, ports, mut keyboard) = keys(Monitoring::On, &clock);
        amp(&engine, folder, 1, &[]);
        let wake = move |engine: &Engine| {
            clock.set(1_000);
            step(engine, 1);
            clock.set(3_500);
            keyboard.send(&[0x90, 60, 100]);
            assert_eq!(ports.arrived(), 1);
            clock.set(11_000);
        };
        (engine, Box::new(wake))
    });
}

#[test]
fn an_armed_monitored_input_is_heard_from_its_first_block() {
    wakes_as_if_it_never_rested(|folder| {
        let engine = engine(folder);
        click_and_mic(&engine);
        amp(&engine, folder, 2, &[]);
        let monitoring = MixerAction::SetMonitoring {
            id: TrackId(2),
            monitoring: Monitoring::On,
        };
        engine.project.execute(ProjectAction::Mixer(monitoring)).unwrap();
        let wake = |engine: &Engine| {
            let tone: Vec<f32> = (0..BLOCK).map(|k| (k as f32 / 24.).sin() * 0.25).collect();
            engine.play_at_inputs(vec![tone.clone(), tone]).unwrap();
        };
        (engine, Box::new(wake))
    });
}

#[test]
fn a_long_quiet_tail_is_heard_to_its_end() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    amp(&engine, folder.path(), 1, &["fts:reverb"]);
    engine.transport.execute(TransportAction::Play).unwrap();
    step(&engine, SECOND);
    engine.transport.execute(TransportAction::Stop).unwrap();
    let blocks: Vec<_> = (0..40 * SECOND).map(|_| step(&engine, 1)).collect();
    let rests = blocks.iter().position(|(_, rested)| *rested > 0).expect("it rests in the end");
    let ends = blocks.iter().rposition(|(samples, _)| loudest(samples) > SILENCE).expect("a tail");
    println!(
        "the tail ends after {:.1} s, the mix rests after {:.1} s",
        ends as f64 / SECOND as f64,
        rests as f64 / SECOND as f64
    );
    assert!(ends > SECOND, "a long one: {ends} blocks");
    assert!(rests >= ends + 3 * SECOND, "it rests at {rests}, the tail ends at {ends}");
}
