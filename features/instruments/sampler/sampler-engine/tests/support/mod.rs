//! A one-zone sine instrument on disk, as a bank and as a bare voice engine.

use std::path::{Path, PathBuf};

use sampler_bank::SamplerBank;
use sampler_dsp::{PlayerPatch, SampleEngine};

pub const SR: u32 = 48_000;
pub const ID: &str = "sine";

/// A folder holding `sine.wav` (one second of 220 Hz) and `library.styx`,
/// one sustain zone across the keyboard rooted at middle C.
pub struct Fixture {
    _dir: tempfile::TempDir,
    pub root: PathBuf,
    pub spec: PathBuf,
}

impl Fixture {
    pub fn new() -> Fixture {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().to_path_buf();
        write_sine(&root.join("sine.wav"));
        let spec = root.join("library.styx");
        std::fs::write(
            &spec,
            "name Sine\narticulations (\n    { id Sus, label Sustain, kind @Sustain, rr 1 }\n)\nzones (\n    { file sine.wav, key_min 0, key_max 127, root_key 60, articulation Sus }\n)\n",
        )
        .expect("write spec");
        Fixture { _dir: dir, root, spec }
    }

    /// The instrument loaded into a bank, its samples resident.
    pub fn bank(&self) -> SamplerBank {
        let mut bank = SamplerBank::new(SR);
        bank.load_instrument(ID, &self.spec, Some(&self.root), "", "")
            .expect("load instrument");
        bank.preload_instrument(ID).expect("preload");
        bank
    }

    /// The same instrument as sampler-dsp's voice engine, called directly.
    #[allow(dead_code)] // shared by the test targets; not every one calls it
    pub fn engine(&self) -> SampleEngine {
        let patch = PlayerPatch::load(&self.spec, &self.root).expect("load patch");
        let mut engine = SampleEngine::new(patch, SR, "", "");
        engine.preload_samples();
        engine
    }
}

fn write_sine(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create wav");
    for i in 0..SR {
        let t = f64::from(i) / f64::from(SR);
        writer
            .write_sample((t * 220.0 * std::f64::consts::TAU).sin() as f32 * 0.5)
            .expect("write");
    }
    writer.finalize().expect("finalize wav");
}
