//! The document player's fixture, shared by the tests that drive it: a
//! synthetic CSS-shaped legato patch (sines) written to a folder for the
//! life of the test, and the two-line song played on it.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sampler_bank::document::{DocumentRenderOptions, render_schedule};
use sampler_bank::{DocCc, DocNote, SamplerBank, Schedule, TrackDocument, annotate};

pub const SR: u32 = 48_000;
pub const ID: &str = "fixture";
/// The fixture's slow legato delay (velocities 0–64).
pub const SLOW_DELAY_FRAMES: i64 = 333 * SR as i64 / 1000;

fn write_sine_wav(path: &Path, frames: usize, freq: f64, amp: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).expect("create wav");
    for i in 0..frames {
        let t = i as f64 / f64::from(SR);
        let s = (t * freq * std::f64::consts::TAU).sin() as f32 * amp;
        w.write_sample(s).expect("write sample");
    }
    w.finalize().expect("finalize wav");
}

fn build_fixture(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).expect("mkdir");
    write_sine_wav(&dir.join("sus.wav"), SR as usize, 220.0, 0.5);
    let mut zones = String::from(
        "    { file sus.wav, key_min 0, key_max 127, root_key 60, articulation Sus }\n",
    );
    for rr in 0..4u32 {
        for dirn in ["up", "down"] {
            let f = format!("leg_{dirn}_{rr}.wav");
            write_sine_wav(
                &dir.join(&f),
                SR as usize,
                40.0f64.mul_add(f64::from(rr), 300.0),
                0.4,
            );
            let _ = writeln!(
                zones,
                "    {{ file {f}, key_min 0, key_max 127, root_key 64, articulation Leg, direction {dirn}, rr_index {rr} }}"
            );
        }
        let f = format!("stac_{rr}.wav");
        write_sine_wav(
            &dir.join(&f),
            SR as usize / 4,
            60.0f64.mul_add(f64::from(rr), 500.0),
            0.4,
        );
        let _ = writeln!(
            zones,
            "    {{ file {f}, key_min 0, key_max 127, root_key 60, articulation Stac, rr_index {rr} }}"
        );
    }
    let styx = format!(
        r#"
name DocFixture
articulations (
    {{ id Sus,  label Sustain,  kind @Sustain, rr 1 }}
    {{ id Leg,  label Legato,   kind @Legato,  rr 4, directional true }}
    {{ id Stac, label Staccato, kind @Short,   rr 4 }}
)
legato_engine {{
    expressive {{
        zones (
            {{vel_range (0 64),   label slow, delay_ms 333}}
            {{vel_range (65 127), label fast, delay_ms 100}}
        )
    }}
    low_latency {{
        zones ( {{vel_range (0 127), label fast, delay_ms 100}} )
    }}
}}
short_note_timing {{ pre_delay_ms 60 }}
keyswitch {{
    cc58_map {{
        0-5   "Sustain: Low Latency Legato"
        21-25 Staccato
    }}
}}
zones (
{zones})
"#
    );
    let spec_path = dir.join("lib.styx");
    std::fs::write(&spec_path, styx).expect("write styx");
    spec_path
}

/// The fixture library on disk for the life of the test.
pub struct Fixture {
    dir: PathBuf,
    spec: PathBuf,
}

impl Fixture {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "signal-document-player-{tag}-{}",
            std::process::id()
        ));
        let spec = build_fixture(&dir);
        Self { dir, spec }
    }

    pub fn bank(&self) -> SamplerBank {
        let mut bank = SamplerBank::new(SR);
        bank.load_instrument(ID, &self.spec, Some(&self.dir), "", "")
            .expect("load fixture instrument");
        bank.preload_instrument(ID).expect("preload");
        bank
    }

    pub fn schedule(&self, doc: &TrackDocument) -> Arc<Schedule> {
        let spec = self.bank().instrument_spec(ID).expect("spec");
        Arc::new(annotate(doc, &spec, SR))
    }

    /// The offline full render (the bounce every start is held to).
    pub fn full(&self, sched: &Schedule) -> Vec<f32> {
        let full = render_schedule(
            &mut self.bank(),
            ID,
            sched,
            &DocumentRenderOptions {
                tail_sec: 1.0,
                ..Default::default()
            },
        );
        assert_eq!(full.reactive_fallbacks, 0);
        full.audio
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub const fn note(start_qn: f64, end_qn: f64, chan: u8, pitch: u8, vel: u8) -> DocNote {
    DocNote {
        start_qn,
        end_qn,
        chan,
        pitch,
        vel,
    }
}

/// Two legato lines on two channels, each with its own pre-starts: line 0
/// slow (333 ms) then fast (100 ms), line 1 fast.
pub fn song() -> TrackDocument {
    TrackDocument {
        seed: 0xC1A9_5EED,
        notes: vec![
            note(0.0, 2.1, 0, 60, 90),
            note(2.0, 4.1, 0, 62, 30),
            note(4.0, 6.0, 0, 65, 110),
            note(1.0, 3.1, 1, 48, 80),
            note(3.0, 5.0, 1, 50, 100),
        ],
        ccs: vec![DocCc {
            qn: 0.0,
            chan: 0,
            cc: 1,
            val: 96,
        }],
        ..Default::default()
    }
}
