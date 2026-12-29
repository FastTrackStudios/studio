//! Instruments at the head of a track's chain: a MIDI item on a track whose
//! first slot is the synth (`fts:synth`), or the sampler (`fts:sampler`, on
//! a tiny sine generated here, no library), renders offline to exactly what
//! that instrument plays when it's handed the same notes by hand on the
//! frames worked out here; an edit to a note is heard from the next block;
//! the synth's and the sampler's parameters follow their slot's values;
//! and an effect after
//! the instrument takes its sound.

use super::studio_parts;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, EngineAction, Output};
use audio::Audio;
use effect_making::EffectStatus;
use item::{ItemAction, ItemId};
use midi::{Midi, MidiEvent};
use midi_item::{MidiItem, MidiItemAction, Note, NoteId, TICKS_PER_QUARTER as Q};
use processor::{Format, Processor, Rig};
use project::{Project, ProjectAction};
use time::{Block, SampleRate};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
pub(super) const RATE: SampleRate = SampleRate::constant(48_000);
const FORMAT: Format = Format {
    max_frames: BLOCK,
    channels: 2,
    events: 64,
};

/// Two notes at 120 bpm: middle C on beat 1 (24,000) for half a beat
/// (to 36,000), and E on beat 3 (72,000) to 84,000.
fn notes() -> MidiItem {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(Q, Q / 2, 60, 100));
    content.notes.insert(NoteId(2), Note::new(3 * Q, Q / 2, 64, 90));
    content
}

/// The same notes as (frame, message), as worked out above; `moved` puts
/// the E on beat 2.5 (60,000 to 72,000) instead.
pub(super) fn by_frame(moved: bool) -> Vec<(u64, MidiEvent)> {
    let e = if moved { 60_000 } else { 72_000 };
    vec![
        (24_000, MidiEvent::note_on(0, 0, 60, 100)),
        (36_000, MidiEvent::note_off(0, 0, 60)),
        (e, MidiEvent::note_on(0, 0, 64, 90)),
        (e + 12_000, MidiEvent::note_off(0, 0, 64)),
    ]
}

pub(super) fn engine_with(effect: &str, state: Option<String>) -> Engine {
    with_block(effect, state, BLOCK)
}

fn with_block(effect: &str, state: Option<String>, block: u32) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: block,
        ..Config::default()
    })
    .unwrap();
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Keys"),
            }
            .into(),
            ItemAction::AddItem {
                item: if effect == "fts:guide" {
                    let mut notes = MidiItem::new();
                    notes
                        .notes
                        .insert(NoteId(1), Note::new(Q, Q / 2, midi_conventions::click::BEAT, 127));
                    notes.item(ItemId(1), TrackId(1), 0.0, 2.0)
                } else {
                    notes().item(ItemId(1), TrackId(1), 0.0, 2.0)
                },
            }
            .into(),
            add_block(
                effect_chains::Owner::Track(TrackId(1)),
                signal::Block {
                    state,
                    ..effect_block(10, effect, effect)
                },
            ),
        ])
        .unwrap();
    engine
}

/// The left channel of a rendered WAV file.
pub(super) fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// Start playing from 0 with the metronome off.
pub(super) fn play(engine: &Engine) {
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
}

/// `instrument` run by hand in blocks of 512 for `frames`, handed `events`
/// on their frames; its left channel.
pub(super) fn by_hand(instrument: &mut dyn Processor, events: &[(u64, MidiEvent)], frames: u64) -> Vec<f32> {
    let mut rig = Rig::new(instrument, &FORMAT);
    let mut block = Block::new(0, BLOCK, RATE);
    let mut out = Vec::new();
    while block.start < frames {
        rig.clear_inputs(BLOCK);
        let midi = rig.input::<Midi>(0).expect("a MIDI input");
        for (frame, event) in events {
            if let Some(offset) = block.offset_of(*frame) {
                assert!(midi.push(MidiEvent { offset, ..*event }));
            }
        }
        rig.run(instrument, &block);
        out.extend_from_slice(rig.output::<Audio>(0).expect("a sound out").channel(0));
        block = block.next();
    }
    out.truncate(frames as usize);
    out
}

fn first_sound(samples: &[f32], from: usize) -> Option<usize> {
    samples[from..].iter().position(|sample| *sample != 0.0).map(|k| from + k)
}

fn synth() -> Box<dyn Processor> {
    let (controller, processor) = synth_engine::Synth::new(BLOCK, RATE.hz() as f32);
    controller.play(Box::new(synth_dsp::NativeOscillator::new(RATE.hz()))).unwrap();
    Box::new(processor)
}

/// Block `id` running `effect` (`fts:synth`, `clap:…`), called `name`.
pub(super) fn effect_block(id: u64, effect: &str, name: &str) -> signal::Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = name.into();
    block
}

/// `block` added at the end of `owner`'s chain.
pub(super) fn add_block(owner: effect_chains::Owner, block: signal::Block) -> ProjectAction {
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(effect_chains::EffectsAction { owner, action })
}

/// Block `id`'s value number `index` set (normalized), on `owner`'s chain.
fn set_value(owner: effect_chains::Owner, id: u64, index: u32, value: f64) -> ProjectAction {
    let action = signal::ChainAction::SetBlockParameter {
        layer: signal::MAIN.into(),
        block: id.to_string(),
        parameter: index.to_string(),
        value,
    };
    ProjectAction::Effects(effect_chains::EffectsAction { owner, action })
}

#[test]
fn a_midi_item_into_the_synth_renders_what_the_synth_plays_on_the_frames_worked_out_by_hand() {
    let engine = engine_with("fts:synth", None);
    assert_eq!(engine.effects()[0].status, EffectStatus::Ready { name: "synth", latency: 0 });
    play(&engine);
    let heard = left(engine.render_wav(96_000).unwrap());
    let expected = by_hand(&mut *synth(), &by_frame(false), 96_000);
    assert!(heard.iter().any(|sample| *sample != 0.0), "it sounds");
    assert_eq!(
        heard[..24_000].iter().filter(|s| **s != 0.0).count(),
        0,
        "silent before the first note"
    );
    let onset = first_sound(&heard, 0).unwrap();
    assert!((24_000..24_004).contains(&onset), "the first note starts on 24,000 ({onset})");
    assert_eq!(heard, expected, "frame for frame the synth handed the notes on their frames");
}

#[test]
fn the_synths_parameters_follow_its_slots_values_by_number_in_the_synth_contract() {
    let engine = engine_with("fts:synth", None);
    let set = [
        (synth::number::WAVE, 1.0),
        (synth::number::CUTOFF, 0.5),
        (synth::number::RESONANCE, 0.6),
    ];
    for (index, value) in set {
        engine
            .project
            .execute(set_value(effect_chains::Owner::Track(TrackId(1)), 10, index, value))
            .unwrap();
    }
    play(&engine);
    let heard = left(engine.render_wav(48_000).unwrap());
    let (controller, processor) = synth_engine::Synth::new(BLOCK, RATE.hz() as f32);
    controller.play(Box::new(synth_dsp::NativeOscillator::new(RATE.hz()))).unwrap();
    controller.set_all(set.map(|(index, value)| (index, parameters::Normalized::new(value))));
    let expected = by_hand(&mut *(Box::new(processor) as Box<dyn Processor>), &by_frame(false), 48_000);
    assert_ne!(
        heard,
        by_hand(&mut *synth(), &by_frame(false), 48_000),
        "not the synth at its defaults"
    );
    assert_eq!(heard, expected, "the triangle, half shut, resonant");
}

#[test]
fn an_edit_to_a_note_is_heard_from_the_next_block() {
    let engine = engine_with("fts:synth", None);
    play(&engine);
    // Up to the block that starts at 40,960 (80 × 512): the C has played, the E hasn't.
    let first = left(engine.render_wav(80 * 512).unwrap());
    engine
        .execute(EngineAction::MidiItem(MidiItemAction::MoveNotes {
            id: ItemId(1),
            notes: vec![NoteId(2)].into(),
            ticks: -(Q / 2),
            semitones: 0,
        }))
        .unwrap();
    let second = left(engine.render_wav(96_000 - 80 * 512).unwrap());
    let heard: Vec<f32> = first.into_iter().chain(second).collect();
    assert_eq!(
        heard,
        by_hand(&mut *synth(), &by_frame(true), 96_000),
        "the E on 60,000, not 72,000"
    );
}

/// A folder holding `sine.wav` (a second of 220 Hz) and `library.styx`, one
/// sustain zone across the keyboard rooted at middle C: the sampler's own
/// test instrument, made here.
pub(super) struct Sine {
    _dir: tempfile::TempDir,
    pub(super) spec: PathBuf,
}

impl Sine {
    pub(super) fn new() -> Sine {
        let dir = tempfile::tempdir().expect("a temp dir");
        let spec = dir.path().join("library.styx");
        write_sine(&dir.path().join("sine.wav"));
        std::fs::write(
            &spec,
            "name Sine\narticulations (\n    { id Sus, label Sustain, kind @Sustain, rr 1 }\n)\nzones (\n    { file sine.wav, key_min 0, key_max 127, root_key 60, articulation Sus }\n)\n",
        )
        .expect("write the spec");
        Sine { _dir: dir, spec }
    }

    pub(super) fn sampler(&self) -> Box<dyn Processor> {
        let mut bank = sampler_bank::SamplerBank::new(RATE.hz());
        bank.load_instrument("slot", &self.spec, self.spec.parent(), "", "").unwrap();
        bank.preload_instrument("slot").unwrap();
        let (controller, processor) = sampler_engine::Sampler::new(BLOCK);
        controller.play(bank).unwrap();
        Box::new(processor)
    }
}

fn write_sine(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE.hz(),
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create the wav");
    for i in 0..RATE.hz() {
        let t = f64::from(i) / f64::from(RATE.hz());
        writer
            .write_sample((t * 220.0 * std::f64::consts::TAU).sin() as f32 * 0.5)
            .expect("write");
    }
    writer.finalize().expect("finish the wav");
}

#[test]
fn a_midi_item_into_the_sampler_renders_what_the_sampler_plays_on_the_frames_worked_out_by_hand() {
    let sine = Sine::new();
    let engine = engine_with("fts:sampler", Some(sine.spec.display().to_string()));
    assert_eq!(
        engine.effects()[0].status,
        EffectStatus::Ready {
            name: "sampler",
            latency: 0
        }
    );
    play(&engine);
    let heard = left(engine.render_wav(96_000).unwrap());
    let expected = by_hand(&mut *sine.sampler(), &by_frame(false), 96_000);
    assert!(heard.iter().any(|sample| sample.abs() > 0.01), "it sounds");
    assert_eq!(
        heard[..24_000].iter().filter(|s| **s != 0.0).count(),
        0,
        "silent before the first note"
    );
    let onset = first_sound(&heard, 0).unwrap();
    assert!((24_000..24_004).contains(&onset), "the first note starts on 24,000 ({onset})");
    assert_eq!(heard, expected, "frame for frame the sampler handed the notes on their frames");
}

#[test]
fn the_samplers_parameters_follow_its_slots_values_by_number_in_the_sampler_contract() {
    let sine = Sine::new();
    let engine = engine_with("fts:sampler", Some(sine.spec.display().to_string()));
    let set = [
        (sampler::number::GAIN, 0.75),
        (sampler::number::PAN, 0.2),
        (sampler::number::TUNE, 0.75),
    ];
    for (index, value) in set {
        engine
            .project
            .execute(set_value(effect_chains::Owner::Track(TrackId(1)), 10, index, value))
            .unwrap();
    }
    play(&engine);
    let heard = left(engine.render_wav(48_000).unwrap());
    let mut bank = sampler_bank::SamplerBank::new(RATE.hz());
    bank.load_instrument("slot", &sine.spec, sine.spec.parent(), "", "").unwrap();
    bank.preload_instrument("slot").unwrap();
    let (controller, processor) = sampler_engine::Sampler::new(BLOCK);
    controller.play(bank).unwrap();
    controller.set_all(set.map(|(index, value)| (index, parameters::Normalized::new(value))));
    let expected = by_hand(&mut *(Box::new(processor) as Box<dyn Processor>), &by_frame(false), 48_000);
    assert_ne!(
        heard,
        by_hand(&mut *sine.sampler(), &by_frame(false), 48_000),
        "not the sampler as it ships"
    );
    assert_eq!(heard, expected, "louder, to the left, an octave up");
}

#[test]
fn a_sampler_with_no_instrument_is_unavailable_and_silent() {
    let engine = engine_with("fts:sampler", Some("/no/such/library.styx".into()));
    assert!(matches!(engine.effects()[0].status, EffectStatus::Unavailable { .. }));
    play(&engine);
    assert!(left(engine.render_wav(48_000).unwrap()).iter().all(|sample| *sample == 0.0));
}

#[test]
fn an_effect_after_the_instrument_takes_its_sound() {
    // The synth, then the reverb: the reverb rings on after the C ends.
    let engine = engine_with("fts:synth", None);
    engine
        .project
        .execute(add_block(
            effect_chains::Owner::Track(TrackId(1)),
            effect_block(11, "fts:reverb", "Reverb"),
        ))
        .unwrap();
    play(&engine);
    let heard = left(engine.render_wav(96_000).unwrap());
    let dry = by_hand(&mut *synth(), &by_frame(false), 96_000);
    assert_ne!(heard, dry, "the reverb is heard");
    let names: Vec<&str> = engine.meters().iter().map(|meter| meter.name).collect();
    let (synth, reverb) = (names.iter().position(|n| *n == "synth"), names.iter().position(|n| *n == "reverb"));
    assert!(synth < reverb, "the synth runs before the reverb that hears it: {names:?}");
}

#[test]
fn muting_a_track_mutes_its_midi_so_a_held_note_doesnt_come_back_when_unmuted() {
    use std::sync::Arc;

    use mixer::{MixerAction, StripId};
    // The fake host's tone: silent the moment its note ends (no release),
    // so what it plays shows exactly whether the note was ended.
    let host = Arc::new(plugin_host_fake::FakeHost::new());
    let sound = Arc::clone(&host);
    let engine = studio_parts::start_hosting(
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            ..Config::default()
        },
        Some(effect_making::Hosting {
            host: Arc::clone(&host) as plugin_host::PluginHostRef,
            sound: Box::new(move |instance, rate, _| sound.processor(instance, rate)),
            reloading: None,
            feed: None,
            catalog: None,
            prepare_apart: None,
            late_answers: None,
            rescan: None,
            offline_failure: None,
        }),
    )
    .unwrap();
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 4 * Q, 69, 127));
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Tone"),
            }
            .into(),
            ItemAction::AddItem {
                item: content.item(ItemId(1), TrackId(1), 0.0, 2.0),
            }
            .into(),
            add_block(effect_chains::Owner::Track(TrackId(1)), effect_block(10, "fts:test-tone", "Tone")),
        ])
        .unwrap();
    let mute = |muted| {
        engine
            .project
            .execute(ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(TrackId(1)),
                muted,
            }))
            .unwrap();
    };
    play(&engine);
    let before = left(engine.render_wav(47 * 512).unwrap());
    mute(true);
    let muted = left(engine.render_wav(47 * 512).unwrap());
    mute(false);
    let after = left(engine.render_wav(94 * 512).unwrap());
    assert!(before[1_000..].iter().any(|sample| sample.abs() > 0.1), "the note sounds");
    assert!(muted[4_800..].iter().all(|sample| *sample == 0.0), "muted");
    // The note was ended when the track was muted, and nothing starts it
    // again (no chasing): silent after unmuting, while the note is still
    // in the item.
    assert!(after.iter().all(|sample| *sample == 0.0), "a held note came back");
}

#[test]
fn moving_a_hit_moves_the_sampler_attack_without_a_midi_item() {
    use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId, Preset, Shift};
    let sine = Sine::new();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .unwrap();
    let track = TrackId(1);
    let id = EditGroupId(7);
    let mut group = EditGroup::new(id, "Kit", Preset::plain());
    let class = ClassLabel::new("Hit");
    group.note_map.insert(class.clone(), 60);
    let event = EventId::new("first");
    group.events.push(Event::new(event.clone(), class, 12003.0 / 48000.0));
    let mut block = effect_block(10, "fts:sampler", "Kit");
    block.state = Some(sine.spec.display().to_string());
    block.key = Some("hits:7".into());
    block.params.insert("align_ms_60".into(), -0.5);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(track, "Samples"),
            }
            .into(),
            ProjectAction::Editing(EditingAction::AddEditGroup { group }),
            add_block(effect_chains::Owner::Track(track), block),
        ])
        .unwrap();
    play(&engine);
    let attack = || {
        assert!(engine.project.state().items.all().is_empty());
        first_sound(&left(engine.render_wav(48000).unwrap()), 0).expect("sample plays")
    };
    let before = attack();
    assert!((11979..11983).contains(&before), "{before}");
    engine
        .project
        .execute(ProjectAction::Editing(EditingAction::MoveEvent {
            id,
            event,
            to: Shift::To {
                seconds: 23456.0 / 48000.0,
            },
        }))
        .unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    assert_eq!(attack(), before + 23456 - 12003);
}

#[test]
fn midi_items_and_instruments_sound_the_same_across_blocks() {
    let sine = Sine::new();
    let pack = super::kit::Pack::new();
    for &name in studio_parts::built_in_effects::INSTRUMENTS {
        let effect = format!("fts:{name}");
        let state = match name {
            "sampler" => Some(sine.spec.display().to_string()),
            "layers" => Some(super::kit::text(&pack.kit())),
            _ => None,
        };
        super::audio_across_blocks(name, |block| {
            let engine = with_block(&effect, state.clone(), block);
            assert!(matches!(engine.effects()[0].status, EffectStatus::Ready { .. }), "{effect}");
            engine
        });
    }
}
