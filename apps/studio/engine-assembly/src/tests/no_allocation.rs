//! No allocation or free on the audio thread, for every built-in the
//! registry makes (`registry::built_ins`), while another thread sets its
//! parameters, on a loaded machine.
//!
//! Each built-in is made alone, as the engine makes it. A control thread
//! sets every parameter of its contract to every step (a choice, a toggle)
//! or to five values across its range, under every value of its first
//! choice (the profile, algorithm or model), each as a slot's whole list
//! of values: first paced (it waits for a block between sets, so each value
//! is heard), then as fast as it can (so a value lands between any two
//! moments of a block). Meanwhile this thread plays blocks into it: sound
//! on every sound input, a storm of notes and note-offs on every MIDI
//! input, the transport's timeline with its tempo moving. Threads spinning
//! load the machine throughout (one a core, at most eight;
//! `NO_ALLOCATION_LOAD` says how many), so the two threads are preempted at
//! any point. Any allocation or free on this thread while a
//! block is processed is a failure, reported with the call site (its
//! backtrace, our frames).
//!
//! A strip's fader playing automation is swept on its own
//! ([`sweep_fader`]): every envelope moving, through loop wraps and locates
//! (many runs a block), while the control thread hands it edited envelopes
//! again and again (each a crossfade, the old set given back). A track's
//! fader, its pre-FX node and a send are all this processor.
//!
//! The metronome is swept on its own ([`sweep_metronome`]): clicking on the
//! golden session's tempo map (a ramp-free map with tempo and meter changes)
//! through seeks and loops going round, while the control thread publishes
//! that map edited (every tempo moved, a change added) again and again.
//!
//! A Signal fx holding patches (a live rig) is swept on its own
//! ([`sweep_rig`]): built from a made-up profile of the engine's effects, while the control thread
//! switches patches (each switch a fade, the patch left ringing; and this
//! thread moves the `patch` value inside blocks, as a patch change item's
//! lane does), moves
//! every parameter of every block of every patch, bypasses blocks, mutes
//! the input (the tuner's) and rebuilds patches, the playing one too (the
//! old one swapped out and handed back on the audio thread).
//!
//! `NO_ALLOCATION_ROUNDS` repeats the whole sweep (1 by default; the
//! report gives the count run clean). The mic modeller is swept only with
//! `NO_ALLOCATION_SLOW=1`, and only where its models are installed: each
//! set that changes a mic loads a model on the control side (about a
//! second under load), so its sweep takes minutes. Its own tests
//! (`mic-modeling-engine`) sweep its parameters on the audio thread.

use super::studio_parts;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

use audio::Audio;
use std::collections::BTreeMap;

use crate::registry;
use effect_making::Making;
use midi::{Midi, MidiEvent};
use note_effects::NoteEffect;
use parameters::{Parameter, Steps, Unit};
use processor::{Format, Rig};
use signal::Block as Effect;
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

// ── an allocator that keeps the first call site on a watched thread ─────

use super::watching::{FOUND, WATCHED};

/// Run `work` watched: the call site of its first allocation or free, if any.
fn watched(work: impl FnOnce()) -> Option<&'static str> {
    FOUND.with(|found| found.set(None));
    WATCHED.with(|watched| watched.set(true));
    work();
    WATCHED.with(|watched| watched.set(false));
    FOUND.with(Cell::get)
}

/// A backtrace's frames that are ours (the engines, the DSP, the processor
/// contract, architect), as a call site.
fn ours(trace: &str) -> String {
    let frames: Vec<&str> = trace
        .lines()
        .map(str::trim)
        .filter(|line| line.contains("::") && !line.starts_with("at "))
        .filter(|line| {
            [
                "_engine",
                "_dsp",
                "dsp_core",
                "signal",
                "processor::",
                "architect::",
                "sampler",
                "synth",
                "nam",
                "rig",
                "metronome",
            ]
            .iter()
            .any(|ours| line.contains(ours))
        })
        .filter(|line| !line.contains("no_allocation::"))
        .take(10)
        .collect();
    frames.join("\n      ")
}

// ── what is swept ───────────────────────────────────────────────────────

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 256,
};

/// A built-in's parameters, its contract's list; `None` for a signal
/// chain's (numbered as the Signal plug-in: swept by number instead).
/// Every built-in is here, or the test says which isn't.
fn parameters_of(name: &str) -> Result<Option<Vec<Parameter>>, String> {
    if let Some(effect) = NoteEffect::named(name) {
        return Ok(Some(effect.parameters()));
    }
    Ok(Some(match name {
        "reverb" => reverb::parameters(),
        "delay" => delay::parameters(),
        "eq" => eq::parameters(),
        "comp" => comp::parameters(),
        "gate" => gate::parameters(),
        "de-esser" => deesser::parameters(),
        "limiter" => limiter::parameters(),
        "master-limiter" => limiter::master_parameters(),
        "saturation" => saturation::parameters(),
        "modulation" => modulation::parameters(),
        "pitch" => pitch::parameters(),
        "unison" => unison::parameters(),
        "pitch-correction" => pitch_correction::parameters(),
        "transient" => transient::parameters(),
        "bass-enhancer" => bass_enhancer::parameters(),
        "bass-channel" => bass_channel::parameters(),
        "mic-modeling" => mic_modeling::parameters(),
        "drum-trigger" => drum_trigger::parameters(),
        "nam" => nam::parameters(),
        "amp-sim" => amp_sim::parameters(),
        "synth" => synth::parameters(),
        "sampler" => sampler::parameters(),
        // A kit's controls are in its state ([`Files::states`]).
        "layers" => Vec::new(),
        name if name == "signal" || registry::BLOCKS.contains(&name) => return Ok(None),
        other => return Err(format!("{other}: no parameter list in this test's table")),
    }))
}

/// The plain-to-normalized values a parameter is set to: every step of a
/// choice or toggle (or anything stepped finely enough), else five across.
fn values_of(parameter: &Parameter) -> Vec<f64> {
    let steps = match (&parameter.unit, parameter.steps) {
        (Unit::Choice(names), _) => names.len(),
        (Unit::Toggle, _) => 2,
        (_, Steps::Count(n)) if (n as usize) <= 24 => n as usize,
        _ => 5,
    };
    (0..steps).map(|k| k as f64 / (steps.max(2) - 1) as f64).collect()
}

/// The lists of values the control thread sets, each a slot's whole list:
/// every mode (each value of the first choice: the profile, algorithm or
/// model) alone, then every parameter at each of its values, under the
/// modes in turn, eight sets each (a new mode's rebuild meets parameter
/// changes; a mic model's load takes a second, so not every set).
/// One numbered value: a parameter's place, and its position.
#[derive(Debug, Clone, Copy)]
struct ParamValue {
    index: u32,
    value: f64,
}

/// A list of values as a block holds them: by number, as text.
fn values(list: &[ParamValue]) -> BTreeMap<String, f64> {
    list.iter().map(|value| (value.index.to_string(), value.value)).collect()
}

fn sweep(parameters: Option<&[Parameter]>) -> Vec<Vec<ParamValue>> {
    let value = |index: usize, value: f64| ParamValue {
        index: index as u32,
        value,
    };
    let Some(parameters) = parameters else {
        // By number: the first 64, five values each.
        return (0..64)
            .flat_map(|n| (0..5).map(move |k| vec![value(n, f64::from(k) / 4.0)]))
            .collect();
    };
    let mode = parameters.iter().position(|p| matches!(p.unit, Unit::Choice(_)));
    let modes: Vec<Option<ParamValue>> = match mode {
        Some(at) => values_of(&parameters[at]).into_iter().map(|v| Some(value(at, v))).collect(),
        None => vec![None],
    };
    let mut lists: Vec<Vec<ParamValue>> = modes.iter().map(|mode| mode.iter().copied().collect()).collect();
    let others = parameters.iter().enumerate().filter(|(at, _)| Some(*at) != mode);
    for (n, (at, v)) in others
        .flat_map(|(at, parameter)| values_of(parameter).into_iter().map(move |v| (at, v)))
        .enumerate()
    {
        lists.push(modes[(n / 8) % modes.len()].iter().copied().chain([value(at, v)]).collect());
    }
    lists
}

/// What a built-in needs beside its id: a capture, a rig, an instrument, a chain.
struct Files {
    folder: tempfile::TempDir,
    pack: super::kit::Pack,
}

impl Files {
    fn new() -> Files {
        let folder = tempfile::tempdir().expect("a folder");
        // A small LSTM capture (as tests/effects.rs makes).
        const HIDDEN: usize = 3;
        let count = 4 * HIDDEN * (1 + HIDDEN) + 4 * HIDDEN + 2 * HIDDEN + HIDDEN + 1;
        let weights: Vec<String> = (0..count).map(|k| format!("{:.6}", (k as f64 * 0.37).sin() * 0.6)).collect();
        std::fs::write(
            folder.path().join("amp.nam"),
            format!(
                r#"{{"version": "0.5.4", "architecture": "LSTM", "sample_rate": 48000, "config": {{"num_layers": 1, "input_size": 1, "hidden_size": {HIDDEN}}}, "weights": [{}]}}"#,
                weights.join(", ")
            ),
        )
        .expect("write the capture");
        // A sine the sampler plays on every key (as tests/instruments.rs makes).
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE.hz(),
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(folder.path().join("sine.wav"), spec).expect("create the wav");
        for i in 0..RATE.hz() {
            let t = f64::from(i) / f64::from(RATE.hz());
            writer
                .write_sample((t * 220.0 * std::f64::consts::TAU).sin() as f32 * 0.5)
                .expect("write");
        }
        writer.finalize().expect("finish the wav");
        std::fs::write(
            folder.path().join("library.styx"),
            "name Sine\narticulations (\n    { id Sus, label Sustain, kind @Sustain, rr 1 }\n)\nzones (\n    { file sine.wav, key_min 0, key_max 127, root_key 60, articulation Sus }\n)\n",
        )
        .expect("write the spec");
        Files {
            folder,
            pack: super::kit::Pack::new(),
        }
    }

    /// The states a built-in is given as it plays, beside its parameters: a
    /// kit's layer with each of its controls at each of a few values.
    fn states(&self, name: &str) -> Vec<String> {
        use sound_layers::LayerChange as To;
        if name != "layers" {
            return Vec::new();
        }
        let across = |from: f32, to: f32| (0..5_u8).map(move |k| from + (to - from) * f32::from(k) / 4.0);
        let cuts = || [None, Some(80.0), Some(2_000.0)];
        let changes = across(-24.0, 6.0)
            .map(To::LevelDb)
            .chain(across(-1.0, 1.0).map(To::Pan))
            .chain(across(-12.0, 12.0).map(To::TuneSemitones))
            .chain(across(0.0, 200.0).map(To::StartMs))
            .chain(across(0.0, 20.0).map(To::ShiftMs))
            .chain(cuts().map(To::LowCutHz))
            .chain(cuts().map(To::HighCutHz))
            .chain([false, true].map(To::On))
            .chain([true, false].map(To::Soloed))
            .chain([true, false].map(To::Inverted));
        let kit = self.pack.kit();
        changes.map(|change| super::kit::text(&super::kit::set(&kit, change))).collect()
    }

    fn state(&self, name: &str) -> Option<String> {
        let path = |file: &str| self.folder.path().join(file).display().to_string();
        match name {
            "nam" => Some(path("amp.nam")),
            "amp-sim" => Some(
                serde_json::to_string(&amp_sim::Rig {
                    amp: path("amp.nam"),
                    cab: None,
                })
                .expect("a rig"),
            ),
            "sampler" => Some(path("library.styx")),
            "layers" => Some(super::kit::text(&self.pack.kit())),
            "signal" => Some(serde_json::to_string(&registry::one_block("drive")).expect("a chain")),
            _ => None,
        }
    }
}

// ── the run ─────────────────────────────────────────────────────────────

/// Fill every input of the block that starts at `start`: sound, notes, the timeline.
fn feed(rig: &mut Rig, start: u64) {
    rig.clear_inputs(FRAMES);
    for input in 0..4 {
        if let Some(sound) = rig.input::<Audio>(input) {
            for channel in 0..sound.channels() {
                for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                    let n = start as usize + k;
                    // Bursts (a drum for the trigger and the gate) over a ramp.
                    let burst = if n % 6_000 < 400 {
                        (-((n % 6_000) as f32) / 60.0).exp()
                    } else {
                        0.0
                    };
                    *sample =
                        burst * if n.is_multiple_of(2) { 0.9 } else { -0.9 } + (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.2;
                }
            }
        }
        if let Some(notes) = rig.input::<Midi>(input) {
            // A storm: eight notes on, then all of them off, in turn.
            let on = (start / u64::from(FRAMES)).is_multiple_of(2);
            for (k, note) in (36..44_u8).enumerate() {
                let at = (k as u32 * 29) % FRAMES;
                let _ = notes.push(if on {
                    MidiEvent::note_on(at, 0, note, 100)
                } else {
                    MidiEvent::note_off(at, 0, note)
                });
            }
        }
        if let Some(timeline) = rig.input::<Timeline>(input) {
            // The tempo moves every 40 blocks, and once in the middle of one.
            let bpm = |block: u64| if (block / 40).is_multiple_of(2) { 120.0 } else { 93.0 };
            let block = start / u64::from(FRAMES);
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
            timeline.push(event(0, bpm(block)));
            if block % 40 == 39 {
                timeline.push(event(FRAMES / 2, bpm(block + 1)));
            }
        }
    }
}

/// A made-up profile's patches: three scenes of the engine's own effects
/// and the signal blocks, as a rig's are.
fn made_up_rig() -> signal::Patches {
    let patch =
        |blocks: &[(&str, &str)]| signal::Chain::serial("scene", blocks.iter().map(|(id, kind)| Effect::signal(*id, *kind)).collect());
    signal::Patches {
        patches: vec![
            (
                "clean/one".into(),
                patch(&[("gate", "gate"), ("comp", "comp"), ("eq", "eq"), ("limit", "limiter")]),
            ),
            (
                "dirty/one".into(),
                patch(&[("drive", "drive"), ("sat", "saturation"), ("echo", "delay")]),
            ),
            (
                "wide/one".into(),
                patch(&[("gain", "gain"), ("mod", "modulation"), ("room", "reverb")]),
            ),
        ],
        playing: "clean/one".into(),
    }
}

/// What the control thread does to the rig, in order.
enum RigMove {
    Play(String),
    Set {
        patch: String,
        block: String,
        key: String,
        value: f64,
    },
    Bypass {
        patch: String,
        block: String,
        bypass: bool,
    },
    Mute(bool),
    Rebuild {
        patch: String,
        chain: signal::Chain,
    },
}

/// Sweep the live rig: `None` when nothing allocated on this thread, else the call site.
fn sweep_rig() -> Result<Option<String>, String> {
    let patches = made_up_rig();
    let making = Making {
        rate: RATE,
        max_frames: FRAMES,
        channels: 2,
        rendering: effect_making::Rendering::Live,
    };
    let (control, mut processor) =
        studio_parts::signal::build(&patches, making, crate::rig::make_block(studio_parts::built_in_effects::all()))
            .map_err(|why| format!("signal patches: not built: {why}"))?;
    let mut moves = Vec::new();
    for (id, chain) in &patches.patches {
        moves.push(RigMove::Play(id.clone()));
        for block in chain.lanes.iter().flat_map(|lane| &lane.blocks) {
            let parameters = crate::rig::parameters_of(block, &studio_parts::built_in_effects::all()).unwrap_or_default();
            for parameter in &parameters {
                for v in values_of(parameter) {
                    let value = parameter.plain(parameters::Normalized::new(v));
                    moves.push(RigMove::Set {
                        patch: id.clone(),
                        block: block.id.clone(),
                        key: signal::parameter_key(&parameter.id),
                        value,
                    });
                }
            }
            moves.push(RigMove::Bypass {
                patch: id.clone(),
                block: block.id.clone(),
                bypass: true,
            });
            moves.push(RigMove::Bypass {
                patch: id.clone(),
                block: block.id.clone(),
                bypass: false,
            });
        }
        moves.push(RigMove::Mute(true));
        moves.push(RigMove::Mute(false));
    }
    // Rebuilt: one not playing, then the playing one (its old one rings out).
    let (first, second) = (&patches.patches[0], &patches.patches[1]);
    moves.push(RigMove::Rebuild {
        patch: second.0.clone(),
        chain: second.1.clone(),
    });
    moves.push(RigMove::Play(first.0.clone()));
    moves.push(RigMove::Rebuild {
        patch: first.0.clone(),
        chain: first.1.clone(),
    });
    let count = moves.len();
    let started = std::time::Instant::now();
    let blocks = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let thread = {
        let (blocks, done, control) = (blocks.clone(), done.clone(), control.clone());
        thread::spawn(move || -> Result<(), String> {
            let apply = |change: &RigMove| -> Result<(), String> {
                match change {
                    RigMove::Play(id) => control.play(id).then_some(()).ok_or(format!("signal patches: no patch {id}")),
                    RigMove::Set { patch, block, key, value } => control
                        .set(patch, block, key, *value)
                        .then_some(())
                        .ok_or(format!("signal patches: no block {block}")),
                    RigMove::Bypass { patch, block, bypass } => control
                        .bypass(patch, block, *bypass)
                        .then_some(())
                        .ok_or(format!("signal patches: no block {block}")),
                    RigMove::Mute(muted) => {
                        control.mute_input(*muted);
                        Ok(())
                    }
                    RigMove::Rebuild { patch, chain } => loop {
                        match control.replace_patch(patch, chain) {
                            // The audio thread hasn't taken the last swaps yet.
                            Err(signal::PatchesError::Busy) => thread::yield_now(),
                            other => break other.map_err(|why| format!("signal patches: {why}")),
                        }
                    },
                }
            };
            // Paced: each move heard for a block at least.
            for change in &moves {
                apply(change)?;
                let seen = blocks.load(Ordering::Acquire);
                while blocks.load(Ordering::Acquire) < seen + 2 && !done.load(Ordering::Relaxed) {
                    thread::yield_now();
                }
            }
            // As fast as it can.
            for change in moves.iter().rev() {
                apply(change)?;
            }
            // The tuner's reading, as the screen takes it: control side.
            let _heard = control.heard();
            done.store(true, Ordering::Release);
            Ok(())
        })
    };
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut found = None;
    let mut n = 0_u64;
    while !done.load(Ordering::Acquire) {
        feed(&mut rig, block.start);
        n += 1;
        // A patch change landing inside the block (as its item's lane does):
        // the block split there, on this thread.
        let moved = n.is_multiple_of(5).then(|| ((n / 5) % 3) as f64 / signal::LAST_PATCH);
        if let Some(trace) = watched(|| {
            if let Some(value) = moved {
                processor::Processor::automate(&mut processor, block.start + 37, 0, value);
            }
            rig.run(&mut processor, &block);
        }) {
            found = Some(ours(trace));
            done.store(true, Ordering::Release);
        }
        block = block.next();
        blocks.fetch_add(1, Ordering::Release);
    }
    // Ringing out what was rebuilt: the old patches go back to be freed here.
    for _ in 0..(RATE.hz() * 5 / FRAMES) {
        feed(&mut rig, block.start);
        if let Some(trace) = watched(|| rig.run(&mut processor, &block)) {
            found.get_or_insert_with(|| ours(trace));
        }
        block = block.next();
    }
    thread
        .join()
        .map_err(|_| "signal patches: the control thread panicked".to_owned())??;
    if control.blocks() == 0 {
        return Err("signal patches: it never ran".into());
    }
    eprintln!(
        "signal patches: {count} moves, {} blocks, {:.1} s",
        block.start / u64::from(FRAMES),
        started.elapsed().as_secs_f64()
    );
    Ok(found)
}

/// Sweep `name`: `None` when nothing allocated on this thread, else the call site.
fn sweep_one(name: &str, files: &Files) -> Result<Option<String>, String> {
    let parameters = parameters_of(name)?;
    let lists: Vec<BTreeMap<String, f64>> = sweep(parameters.as_deref()).iter().map(|list| values(list)).collect();
    let mut slot = Effect::signal("1", name);
    slot.state = files.state(name);
    let making = Making {
        rate: RATE,
        max_frames: FRAMES,
        channels: 2,
        rendering: effect_making::Rendering::Live,
    };
    let made =
        registry::make(&slot, &studio_parts::built_in_effects::all(), None, making).map_err(|why| format!("{name}: not made: {why:?}"))?;
    let states = files.states(name);
    let (count, started) = (lists.len() + states.len(), std::time::Instant::now());
    let mut processor = made.processor;
    let set = made.parameters;
    let takes = made.state;
    let blocks = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let sounds = Arc::new(AtomicBool::new(false));
    let has_states = !states.is_empty();
    let control = {
        let (blocks, done, sounds) = (blocks.clone(), done.clone(), sounds.clone());
        thread::spawn(move || {
            // Paced: each list is heard for a block at least.
            for list in &lists {
                set(list);
                let seen = blocks.load(Ordering::Acquire);
                while blocks.load(Ordering::Acquire) < seen + 2 && !done.load(Ordering::Relaxed) {
                    thread::yield_now();
                }
            }
            let take = |state: &String| takes.as_ref().is_some_and(|takes| takes(Some(state.as_str())));
            // Once its sounds are loaded, or there is nothing to change.
            let begun = std::time::Instant::now();
            while !states.is_empty() && !sounds.load(Ordering::Acquire) && begun.elapsed().as_secs() < 30 {
                thread::yield_now();
            }
            let mut refused = 0;
            for state in &states {
                refused += usize::from(!take(state));
                // Another thread loads it and hands it over.
                let seen = blocks.load(Ordering::Acquire);
                while blocks.load(Ordering::Acquire) < seen + 200 && !done.load(Ordering::Relaxed) {
                    thread::yield_now();
                }
            }
            // As fast as it can.
            for list in lists.iter().rev() {
                set(list);
            }
            refused += states.iter().rev().filter(|state| !take(state)).count();
            set(&BTreeMap::new());
            done.store(true, Ordering::Release);
            refused
        })
    };
    let mut rig = Rig::new(&*processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut found = None;
    while !done.load(Ordering::Acquire) {
        feed(&mut rig, block.start);
        if let Some(trace) = watched(|| rig.run(&mut *processor, &block)) {
            found = Some(ours(trace));
            done.store(true, Ordering::Release);
        }
        if has_states
            && !sounds.load(Ordering::Relaxed)
            && let Some(out) = rig.output::<Audio>(0)
        {
            let is_heard = out.channel(0).iter().any(|sample| sample.abs() > 0.001);
            sounds.store(is_heard, Ordering::Release);
        }
        block = block.next();
        blocks.fetch_add(1, Ordering::Release);
    }
    let refused = control.join().map_err(|_| format!("{name}: the control thread panicked"))?;
    if found.is_none() && has_states && (refused > 0 || !sounds.load(Ordering::Relaxed)) {
        return Err(format!("{name}: {refused} states refused, or it never sounded"));
    }
    eprintln!(
        "{name}: {count} lists, {} blocks, {:.1} s",
        block.start / u64::from(FRAMES),
        started.elapsed().as_secs_f64()
    );
    Ok(found)
}

/// A strip's fader with every envelope moving, through loop wraps and
/// locates, while the control thread sends edited envelopes: `None` when
/// nothing allocated on this thread, else the call site.
fn sweep_fader() -> Option<String> {
    use curve::{Point, Shape};
    use strip_fader::{Lane, Lanes, Settings, StripFader};
    let shapes = [
        Shape::Linear,
        Shape::Square,
        Shape::SlowStartEnd,
        Shape::FastStart,
        Shape::FastEnd,
        Shape::Bezier,
    ];
    let lanes = |n: u32| -> Lanes {
        let lane = |scale: f64, offset: f64| {
            Some(Lane {
                points: (0..400)
                    .map(|k| Point {
                        shape: shapes[(k + n as usize) % shapes.len()],
                        tension: 0.3,
                        ..Point::new(f64::from(k as u32) * 0.05, offset + scale * (f64::from(k as u32 + n) * 0.7).sin())
                    })
                    .collect(),
                // The volume and trim along the fader, as REAPER's are.
                scaling: curve::Scaling::Fader,
            })
        };
        Lanes {
            volume: lane(0.5, 1.0),
            trim: lane(0.2, 0.8),
            pan: lane(0.9, 0.0),
            pan_pre_fx: lane(0.1, 0.0),
            mute: lane(0.6, 0.0),
            volume_replaces: n.is_multiple_of(2),
            pan_replaces: n.is_multiple_of(3),
            ..Lanes::default()
        }
    };
    let sets: Vec<Lanes> = (0..200).map(lanes).collect();
    let settings = Settings {
        gain: 0.8,
        pan: 0.1,
        ..Settings::UNITY
    };
    let (controller, mut fader) = StripFader::new(settings, RATE);
    let blocks = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let started = std::time::Instant::now();
    let control = {
        let (blocks, done) = (blocks.clone(), done.clone());
        thread::spawn(move || {
            for (n, set) in sets.into_iter().enumerate() {
                // Busy while sets are still on their way: freed and tried again.
                let mut set = Some(set);
                while let Some(next) = set.take() {
                    controller.collect();
                    if controller.play(next.clone()).is_err() && !done.load(Ordering::Relaxed) {
                        set = Some(next);
                        thread::yield_now();
                    }
                }
                let seen = blocks.load(Ordering::Acquire);
                while n < 100 && blocks.load(Ordering::Acquire) < seen + 2 && !done.load(Ordering::Relaxed) {
                    thread::yield_now();
                }
            }
            controller.collect();
            done.store(true, Ordering::Release);
        })
    };
    let mut rig = Rig::new(&fader, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut found = None;
    let mut n: i64 = 0;
    while !done.load(Ordering::Acquire) || n < 4_000 {
        rig.clear_inputs(FRAMES);
        if let Some(input) = rig.input::<Audio>(0) {
            for channel in 0..input.channels() {
                input.channel_mut(channel)[..FRAMES as usize].fill(0.25);
            }
        }
        if let Some(timeline) = rig.input::<Timeline>(1) {
            // Playing along, sought every 300 blocks, and a loop going round
            // every 4 frames in every 37th block (as many runs as fit).
            let position = (n / 300) * 1_200_017 % 900_000 + (n % 300) * i64::from(FRAMES);
            let event = |offset: u32, position: i64| TimelineEvent {
                offset,
                position: Samples(position),
                playing: true,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            };
            let _ = timeline.push(event(0, position));
            if n % 37 == 36 {
                for k in 1..FRAMES / 4 {
                    let _ = timeline.push(event(k * 4, position - 2_000));
                }
            }
        }
        if let Some(trace) = watched(|| rig.run(&mut fader, &block)) {
            found = Some(ours(trace));
            done.store(true, Ordering::Release);
        }
        block = block.next();
        n += 1;
        blocks.fetch_add(1, Ordering::Release);
    }
    let _ = control.join();
    eprintln!("fader: 200 envelope sets, {n} blocks, {:.1} s", started.elapsed().as_secs_f64());
    found
}

/// The metronome, clicking on the golden session's tempo map, through seeks
/// and loops going round, while the control thread follows that map edited:
/// `None` when nothing allocated on this thread, else the call site.
fn sweep_metronome() -> Option<String> {
    use tempo_map::{TempoAction, TempoMap, TempoPoint, TempoShape};
    let golden = golden_session::project().tempo.clone();
    // Each tempo moved, and a ramp added: what an edit publishes.
    let edited = |n: u32| -> TempoMap {
        let faster = 0.8 + f64::from(n % 7) * 0.07;
        let points = golden.points().iter().map(|point| TempoPoint {
            bpm: point.bpm * faster,
            ..*point
        });
        let map = TempoMap::from_points(golden.bpm * faster, golden.signature, points);
        let ramp = TempoPoint {
            shape: TempoShape::Linear,
            ..TempoPoint::new(10.0 + f64::from(n % 5), 90.0)
        };
        map.apply(&TempoAction::AddTempoPoint { point: ramp }).unwrap_or(map)
    };
    let maps: Vec<TempoMap> = (0..200).map(edited).collect();
    let (controller, mut metronome) = metronome::metronome(RATE);
    controller.follow(&golden);
    let blocks = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let started = std::time::Instant::now();
    let control = {
        let (blocks, done) = (blocks.clone(), done.clone());
        thread::spawn(move || {
            // Paced: each map heard for a block at least, then as fast as it can.
            for (n, map) in maps.iter().enumerate() {
                controller.follow(map);
                let seen = blocks.load(Ordering::Acquire);
                while n < 100 && blocks.load(Ordering::Acquire) < seen + 2 && !done.load(Ordering::Relaxed) {
                    thread::yield_now();
                }
            }
            controller.follow(&golden);
            done.store(true, Ordering::Release);
        })
    };
    let mut rig = Rig::new(&metronome, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut found = None;
    let mut n: i64 = 0;
    while !done.load(Ordering::Acquire) || n < 4_000 {
        rig.clear_inputs(FRAMES);
        if let Some(timeline) = rig.input::<Timeline>(0) {
            // Sought somewhere in the song every 500 blocks (before the start
            // too); a loop going round mid-block every 61st.
            let position = (n / 500) * 2_400_017 % 17_000_000 - 96_000 + (n % 500) * i64::from(FRAMES);
            let event = |offset: u32, position: i64| TimelineEvent {
                offset,
                position: Samples(position),
                playing: true,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: true,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            };
            // Room for 256 events: two always fit.
            let _ = timeline.push(event(0, position));
            if n % 61 == 60 {
                let _ = timeline.push(event(FRAMES / 2, position - 50_000));
            }
        }
        if let Some(trace) = watched(|| rig.run(&mut metronome, &block)) {
            found = Some(ours(trace));
            done.store(true, Ordering::Release);
        }
        block = block.next();
        n += 1;
        blocks.fetch_add(1, Ordering::Release);
    }
    // A panic on the control thread is the tempo map's, reported by its own tests.
    let _ = control.join();
    eprintln!("metronome: 200 maps, {n} blocks, {:.1} s", started.elapsed().as_secs_f64());
    found
}

/// How many threads spin: a core each, but no more than [`MOST_SPINNERS`],
/// unless `NO_ALLOCATION_LOAD` says.
fn spinners() -> usize {
    let asked = std::env::var("NO_ALLOCATION_LOAD").ok().and_then(|n| n.parse().ok());
    asked.unwrap_or_else(|| thread::available_parallelism().map_or(4, usize::from).min(MOST_SPINNERS))
}

/// With one on each of 32 cores, in a full run on a shared computer, the
/// sweep went past 17 minutes and held most of the machine for all of it.
const MOST_SPINNERS: usize = 8;

#[test]
fn no_built_in_allocates_or_frees_on_the_audio_thread_while_every_parameter_moves_under_load() {
    let rounds: usize = std::env::var("NO_ALLOCATION_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    let stop = Arc::new(AtomicBool::new(false));
    let load: Vec<_> = (0..spinners())
        .map(|_| {
            let stop = stop.clone();
            thread::spawn(move || {
                let mut x = 1_u64;
                while !stop.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
                }
            })
        })
        .collect();
    let files = Files::new();
    let mut failures = Vec::new();
    let mut not_swept = Vec::new();
    for round in 0..rounds {
        for name in registry::built_ins(&studio_parts::built_in_effects::all()) {
            if name == "mic-modeling" && std::env::var_os("NO_ALLOCATION_SLOW").is_none() {
                if round == 0 {
                    not_swept.push("mic-modeling: its models load on every change (NO_ALLOCATION_SLOW=1 sweeps it)".into());
                }
                continue;
            }
            if failures.iter().any(|(failed, _): &(String, String)| failed == name) {
                continue;
            }
            match sweep_one(name, &files) {
                Ok(None) => {}
                Ok(Some(site)) => failures.push((name.to_string(), format!("round {round}:\n      {site}"))),
                Err(why) if round == 0 && why.contains("not made") && name == "mic-modeling" => not_swept.push(why),
                Err(why) if why.contains("not made") && name == "mic-modeling" => {}
                Err(why) => failures.push((name.to_string(), why)),
            }
        }
    }
    // A Signal fx holding patches: its own sweep, every round.
    for round in 0..rounds {
        match sweep_rig() {
            Ok(None) => {}
            Ok(Some(site)) => failures.push(("signal patches".into(), format!("round {round}:\n      {site}"))),
            Err(why) => failures.push(("signal patches".into(), why)),
        }
    }
    // A strip's fader playing automation, every round.
    for round in 0..rounds {
        if let Some(site) = sweep_fader() {
            failures.push(("strip fader".into(), format!("round {round}:\n      {site}")));
        }
    }
    // The metronome on the song's tempo map, every round.
    for round in 0..rounds {
        if let Some(site) = sweep_metronome() {
            failures.push(("metronome".into(), format!("round {round}:\n      {site}")));
        }
    }
    stop.store(true, Ordering::Relaxed);
    for spinner in load {
        spinner.join().unwrap();
    }
    for why in &not_swept {
        eprintln!("not swept: {why}");
    }
    let report: Vec<String> = failures.iter().map(|(name, site)| format!("{name}: {site}")).collect();
    assert!(
        failures.is_empty(),
        "allocated or freed on the audio thread:\n{}",
        report.join("\n")
    );
    eprintln!("clean: {rounds} round(s) of every built-in and the metronome under load");
}
