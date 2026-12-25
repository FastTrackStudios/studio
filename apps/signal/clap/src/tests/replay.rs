//! Effect tails at a start: a rig with a delay and a reverb, after the
//! sampler, on the proof legato patch. From a start inside their tails:
//!
//! - replayed from the song's start (offline), the rig plays on exactly as
//!   the play-through from the top does, sample for sample;
//! - replayed over Signal's tail length only (live), the same tail at the
//!   same level (its modulation at another phase: not the same samples);
//! - not replayed (a fresh rig, as the setting off gives on a first start),
//!   the tails are missing.

use std::sync::Arc;

use sampler_bank::{BlockTransport, DocCc, DocNote, RealtimeScheduler, SamplerBank, Schedule, TrackDocument, annotate};
use signal::{Block, Chain, Patches};
use test_plugins::legato;

use crate::replay::Replayer;
use crate::rig::{Rig, Switches};

const RATE: u32 = 48_000;
const BLOCK: usize = 512;
const ID: &str = "proof";
const QN: i64 = RATE as i64 / 2;

struct Patch {
    folder: std::path::PathBuf,
    spec: std::path::PathBuf,
}

impl Patch {
    fn new() -> Patch {
        let folder = std::env::temp_dir().join(format!("signal-clap-replay-{}", std::process::id()));
        let spec = legato::write(&folder).expect("the proof patch writes").spec;
        Patch { folder, spec }
    }

    fn bank(&self) -> SamplerBank {
        let mut bank = SamplerBank::new(RATE);
        bank.load_instrument(ID, &self.spec, Some(&self.folder), "", "")
            .expect("the proof patch loads");
        bank.preload_instrument(ID).expect("preload");
        bank
    }
}

impl Drop for Patch {
    fn drop(&mut self) {
        // A temp folder: nothing to report if it's already gone.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A delay and a plate after the sampler.
fn patches() -> Patches {
    let chain = Chain::serial(
        "ambience",
        vec![
            Block::signal("delay", "delay")
                .algorithm("clean")
                .param("time", 375.0)
                .param("mix", 0.5),
            Block::signal("reverb", "reverb").algorithm("plate").param("mix", 0.3),
        ],
    );
    Patches {
        patches: vec![("ambience".into(), chain)],
        playing: "ambience".into(),
    }
}

/// A legato line for 12 s, longer than Signal's tail length, then its tails.
fn schedule(bank: &SamplerBank) -> Arc<Schedule> {
    let note = |start_qn: f64, end_qn: f64, pitch: u8, vel: u8| DocNote {
        start_qn,
        end_qn,
        chan: 0,
        pitch,
        vel,
    };
    let doc = TrackDocument {
        seed: 3,
        notes: (0..12u8)
            .map(|i| note(f64::from(i) * 2.0, f64::from(i) * 2.0 + 2.05, 60 + 2 * (i % 3), 100))
            .collect(),
        ccs: vec![DocCc {
            qn: 0.0,
            chan: 0,
            cc: 1,
            val: 100,
        }],
        ..TrackDocument::default()
    };
    Arc::new(annotate(&doc, &bank.instrument_spec(ID).expect("spec"), RATE))
}

/// What the plug-in plays from `from` to `to` with `rig` (as it stands),
/// in its blocks (multiples of [`BLOCK`] from 0): interleaved stereo.
fn play(bank: &mut SamplerBank, schedule: &Arc<Schedule>, rig: &mut Rig, switches: &Switches, from: i64, to: i64) -> Vec<f32> {
    let mut scheduler = RealtimeScheduler::new(ID);
    scheduler.set_schedule(Some(Arc::clone(schedule)));
    let mut out = Vec::new();
    let mut buffer = vec![0.0f32; BLOCK * 2];
    let mut pos = from;
    while pos < to {
        let frames = ((to - pos).min(BLOCK as i64 - pos % BLOCK as i64)) as usize;
        let t = BlockTransport {
            playing: true,
            pos_frame: pos,
            tempo_bpm: None,
        };
        scheduler.process_block(bank, &t, &mut buffer[..frames * 2]);
        let (mut left, mut right): (Vec<f32>, Vec<f32>) = buffer[..frames * 2].chunks(2).map(|f| (f[0], f[1])).unzip();
        rig.play(&mut left, &mut right, pos, switches);
        out.extend(left.iter().zip(&right).flat_map(|(l, r)| [*l, *r]));
        pos += frames as i64;
    }
    out
}

fn rms_db(x: &[f32]) -> f64 {
    let mean = x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / x.len().max(1) as f64;
    10.0 * mean.max(1e-24).log10()
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

#[test]
fn a_start_inside_the_effects_tails_hears_them_as_a_play_through_does() {
    let patch = Patch::new();
    let mut bank = patch.bank();
    let schedule = schedule(&bank);
    let switches = Switches::new();
    let end = 28 * QN;
    let mut through = Rig::build(&patches(), RATE as f32, BLOCK).expect("a delay and a plate run anywhere");
    let top = play(&mut bank, &schedule, &mut through, &switches, 0, end);
    assert!(top.iter().any(|s| *s != 0.0));
    // Inside the tails: 0.2 s after the last note ended (12.2 s in, past
    // Signal's 4 s tail length, so the live replay starts after the top).
    let start = 24 * QN + RATE as i64 / 5;
    let after = &top[start as usize * 2..];

    let mut replayer = Replayer::new(patches(), ID, patch.bank(), RATE, BLOCK);
    let mut exact = replayer.rig_at(&schedule, (&switches, 0), 0, start, BLOCK).expect("replayed");
    let heard = play(&mut patch.bank(), &schedule, &mut exact, &switches, start, end);
    println!("replayed from the start: largest difference {:e}", worst(&heard, after));
    assert_eq!(worst(&heard, after), 0.0, "sample for sample");

    let window = start - (signal::TAIL_SECONDS * f64::from(RATE)) as i64;
    let mut live = replayer.rig_at(&schedule, (&switches, 0), window, start, BLOCK).expect("replayed");
    let heard = play(&mut patch.bank(), &schedule, &mut live, &switches, start, end);
    // Its blocks keep time from when they were built (a plate's
    // modulation), so a rig replayed from the window rings with the same
    // tail at another phase: the same level over the first second, not
    // the same samples.
    let second = RATE as usize * 2;
    let live_db = rms_db(&heard[..second]) - rms_db(&after[..second]);
    println!("replayed over the tail only: its first second {live_db:+.2} dB from the play-through's");
    assert!(live_db.abs() < 0.5, "the same tail: {live_db} dB");
    let mut empty = Rig::build(&patches(), RATE as f32, BLOCK).expect("built");
    let heard = play(&mut patch.bank(), &schedule, &mut empty, &switches, start, end);
    let missing = rms_db(&heard[..second]) - rms_db(&after[..second]);
    println!("not replayed (the setting off): its first second {missing:+.2} dB from the play-through's");
    assert!(missing < -3.0, "the tails are really there to miss: {missing} dB");
}
