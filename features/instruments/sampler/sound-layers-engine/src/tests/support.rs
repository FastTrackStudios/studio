//! Sound packs made of sums, and a player to strike.

use std::path::{Path, PathBuf};

use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Format, Rig};
use sound_layers::{Action, Cut, Hit, Instrument, LayerChange, LayerId, LayerSettings, Part, PartChange, PartId, Source};
use time::{Block, SampleRate};

use crate::{Setup, SoundLayers, SoundLayersController, SoundLayersProcessor, Trouble};

pub const RATE: u32 = 48_000;
pub const FRAMES: u32 = 256;

pub const HEAD: u8 = 38;
pub const RIM: u8 = 40;

/// The packs of one test, gone with it:
///
/// - `thud` and `crack`: a head on 38 and a rim on 40, two mics (`Top`,
///   `Under`), one recording a key and mic, half a second.
/// - `other`: as `thud`, another sound.
/// - `halves`: as `thud`, its head called `Half` and its rim `Edge`.
/// - `both`: two sounds of the head, `Open` and `Shut`, and no rim.
/// - `tone`: one recording under all the keys, held while the key is, no
///   mics named.
/// - `rounds`: a drum on 38 with alternates, three for a soft hit and four
///   for a hard one, each a steady level of its own. `zones`: the same,
///   its articulation not described, which the sampler plays another way.
///   `at-random`: as `rounds`, drawn, only never the last one again.
pub struct Packs {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Packs {
    pub fn new() -> Packs {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().to_path_buf();
        for (name, hz) in [("thud", 90.0), ("crack", 410.0), ("other", 700.0)] {
            drum(&root, name, hz, [(HEAD, "Hit"), (RIM, "Hit")]);
        }
        drum(&root, "halves", 90.0, [(HEAD, "Half"), (RIM, "Edge")]);
        drum(&root, "both", 90.0, [(HEAD, "Open"), (HEAD, "Shut")]);
        tone(&root);
        let hit = |more: &str| format!("articulations (\n    {{ id Hit, label Hit, kind @OneShot, rr 4{more} }}\n)\n");
        rounds(&root, "rounds", &hit(""));
        rounds(&root, "at-random", &hit(", rr_random_avoid_last 1"));
        rounds(&root, "zones", "");
        Packs { _dir: dir, root }
    }

    pub fn player(&self) -> Player {
        Player::new(setup(self.root.clone(), FRAMES))
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

pub fn setup(root: PathBuf, max_frames: u32) -> Setup {
    let find = move |name: &str| Some(root.join(format!("{name}.signalpack"))).filter(|path| path.exists());
    Setup {
        rate: RATE,
        max_frames,
        find: Box::new(find),
    }
}

fn drum(root: &Path, name: &str, hz: f64, sounds: [(u8, &str); 2]) {
    let mut files = Vec::new();
    let mut zones = String::new();
    for ((key, called), up) in sounds.into_iter().zip([1.0, 1.5]) {
        for (mic, down) in [("Top", 0.4), ("Under", 0.15)] {
            let file = format!("{name}-{key}-{called}-{mic}.wav");
            wave(&root.join(&file), RATE as usize / 2, |t| {
                down * (t * hz * up * std::f64::consts::TAU).cos() * (-t * 9.0).exp()
            });
            zones += &format!(
                "    {{ file {file}, key_min {key}, key_max {key}, root_key {key}, vel_min 0, vel_max 127, mic {mic}, articulation {called} }}\n"
            );
            files.push(root.join(file));
        }
    }
    let spec = format!(
        "name {name}\ncategory drum-kit\nmics (\n    {{ id Top, label Top }}\n    {{ id Under, label Under }}\n)\nzones (\n{zones})\n"
    );
    pack(root, name, &spec, &files);
}

fn tone(root: &Path) {
    let file = root.join("tone.wav");
    wave(&file, RATE as usize * 2, |t| 0.4 * (t * 261.6 * std::f64::consts::TAU).sin());
    let spec = "name tone\nperformance { release_ms 50, sustain_noteoff_ms 50 }\narticulations (\n    { id Sus, label Sustain, kind @Sustain, rr 1 }\n)\nzones (\n    { file tone.wav, key_min 0, key_max 127, root_key 60, vel_min 0, vel_max 127, articulation Sus }\n)\n";
    pack(root, "tone", spec, &[file]);
}

fn rounds(root: &Path, name: &str, articulations: &str) {
    let mut files = Vec::new();
    let mut zones = String::new();
    for (strength, low, high, alternates) in [("soft", 0, 63, 3), ("hard", 64, 127, 4)] {
        for n in 0..alternates {
            let file = format!("{name}-{strength}-{n}.wav");
            // A hard hit of `rounds` sounds a soft one's recording as well:
            // no two of them together are as loud as another two.
            let level = f64::from(low / 8 + 3 * n + 1) * 0.01;
            wave(&root.join(&file), 1_000, |_| level);
            zones += &format!(
                "    {{ file {file}, key_min {HEAD}, key_max {HEAD}, root_key {HEAD}, vel_min {low}, vel_max {high}, articulation Hit, rr_index {n}, rr_mode cycle }}\n"
            );
            files.push(root.join(file));
        }
    }
    let spec = format!("name {name}\n{articulations}zones (\n{zones})\n");
    pack(root, name, &spec, &files);
}

fn wave(path: &Path, frames: usize, at: impl Fn(f64) -> f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create wav");
    for frame in 0..frames {
        writer.write_sample(at(frame as f64 / f64::from(RATE)) as f32).expect("write");
    }
    writer.finalize().expect("finalize wav");
}

fn pack(root: &Path, name: &str, spec: &str, files: &[PathBuf]) {
    let written = root.join(format!("{name}.styx"));
    std::fs::write(&written, spec).expect("write spec");
    let pack = root.join(format!("{name}.signalpack"));
    sample_stream::cache::create_signal_pack(&pack, &written, root, files.iter().map(PathBuf::as_path)).expect("pack");
}

/// A player and what it has played, both sides of every output.
pub struct Player {
    pub controller: SoundLayersController,
    pub processor: SoundLayersProcessor,
    rig: Rig,
    block: Block,
}

/// What one output played: left, right.
pub type Sound = [Vec<f32>; 2];

impl Player {
    pub fn new(setup: Setup) -> Player {
        let max_frames = setup.max_frames;
        let (controller, mut processor) = SoundLayers::new(setup);
        // As an export plays: a sample that isn't in memory yet is waited for.
        processor.set_offline(true);
        Player::with(controller, processor, max_frames)
    }

    pub fn with(controller: SoundLayersController, processor: SoundLayersProcessor, max_frames: u32) -> Player {
        let rig = Rig::new(
            &processor,
            &Format {
                max_frames,
                channels: 2,
                events: 64,
            },
        );
        Player {
            controller,
            processor,
            rig,
            block: Block::new(0, max_frames, SampleRate::constant(RATE)),
        }
    }

    /// Hand it `instrument`, all of whose sounds are there.
    pub fn play(&self, instrument: &Instrument) {
        assert_eq!(self.controller.play(instrument), Ok(Vec::<Trouble>::new()));
    }

    /// One block with `events` in it: every output's sound.
    pub fn block(&mut self, events: &[MidiEvent]) -> Vec<Sound> {
        self.rig.clear_inputs(self.block.frames);
        let input = self.rig.input::<Midi>(0).expect("a midi input");
        for event in events {
            assert!(input.push(*event));
        }
        self.rig.run(&mut self.processor, &self.block);
        self.block = self.block.next();
        self.controller.collect();
        let sides = |output| {
            let out = self.rig.output::<Audio>(output).expect("an audio output");
            [out.channel(0).to_vec(), out.channel(1).to_vec()]
        };
        (0..16).map(sides).collect()
    }

    /// `frames` frames of output `output`, with `events` counted from their
    /// beginning.
    pub fn output(&mut self, output: usize, frames: usize, events: &[MidiEvent]) -> Sound {
        let mut sound = Sound::default();
        let size = self.block.frames as usize;
        for from in (0..frames).step_by(size) {
            let here: Vec<MidiEvent> = events
                .iter()
                .filter(|event| (from..from + size).contains(&(event.offset as usize)))
                .map(|event| MidiEvent {
                    offset: event.offset - from as u32,
                    ..*event
                })
                .collect();
            let block = self.block(&here);
            for (side, played) in sound.iter_mut().zip(&block[output]) {
                side.extend_from_slice(played);
            }
        }
        sound
    }

    /// The left side of the main output.
    pub fn main(&mut self, frames: usize, events: &[MidiEvent]) -> Vec<f32> {
        let [left, _] = self.output(0, frames, events);
        left
    }
}

pub fn strike(offset: u32, key: u8, velocity: u8) -> MidiEvent {
    MidiEvent::note_on(offset, 0, key, velocity)
}

pub fn hit(name: &str, key: u8) -> Hit {
    Hit {
        name: name.into(),
        low_key: key,
        high_key: key,
        cut: Cut::Nothing,
    }
}

pub fn pack_named(name: &str) -> Source {
    Source {
        pack: name.into(),
        ..Source::default()
    }
}

pub const DRUM: PartId = PartId(0);
pub const FIRST: LayerId = LayerId(1);
pub const SECOND: LayerId = LayerId(2);

pub fn done(instrument: &Instrument, action: &Action) -> Instrument {
    instrument.apply(action).expect("an action it allows")
}

/// One drum, head and rim, with a layer for each of `packs`.
pub fn drum_of(packs: &[&str]) -> Instrument {
    let part = Part {
        name: "Drum".into(),
        hits: vec![hit("Head", HEAD), hit("Rim", RIM)],
        ..Part::default()
    };
    let drum = done(&Instrument::default(), &Action::AddPart { at: 0, part });
    packs.iter().fold(drum, |drum, name| {
        let add = Action::AddLayer {
            part: DRUM,
            at: usize::MAX,
            source: pack_named(name),
            settings: LayerSettings::default(),
        };
        done(&drum, &add)
    })
}

pub fn set(instrument: &Instrument, layer: LayerId, change: LayerChange) -> Instrument {
    done(instrument, &Action::SetLayer { layer, change })
}

pub fn set_part(instrument: &Instrument, change: PartChange) -> Instrument {
    done(instrument, &Action::SetPart { part: DRUM, change })
}

/// What `instrument` plays for one strike of the head at frame 10, from new.
pub fn struck(packs: &Packs, instrument: &Instrument, velocity: u8) -> Vec<f32> {
    let mut player = packs.player();
    player.play(instrument);
    player.main(LONG, &[strike(10, HEAD, velocity)])
}

/// Longer than every recording here.
pub const LONG: usize = 26_000;

pub fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |peak, sample| peak.max(sample.abs()))
}

/// How far `sound` is from `wanted` at most.
pub fn off_by(sound: &[f32], wanted: impl IntoIterator<Item = f32>) -> f32 {
    sound.iter().zip(wanted).fold(0.0, |most, (a, b)| most.max((a - b).abs()))
}
