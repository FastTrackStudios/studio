//! An offline render is the same bits every time, whatever blocks the host
//! asks for: what an instrument null test between two hosts (Session and
//! REAPER) needs from the sampler. The proof patch (`test_plugins::legato`)
//! plays a line with slow and fast transitions and a leap.

use std::sync::Arc;

use test_plugins::legato::{self, RATE};

use crate::{BlockTransport, DocCc, DocNote, DocumentPlayer, Input, SamplerBank, TrackDocument, annotate};

const ID: &str = "proof";
const QN: f64 = RATE as f64 / 2.0;
/// The largest block any render here asks for.
const MAX_BLOCK: usize = 1024;

struct Patch {
    folder: std::path::PathBuf,
    spec: std::path::PathBuf,
}

impl Patch {
    fn new(tag: &str) -> Patch {
        let folder = std::env::temp_dir().join(format!("signal-offline-{tag}-{}", std::process::id()));
        let written = legato::write(&folder).expect("the proof patch writes");
        Patch {
            folder,
            spec: written.spec,
        }
    }

    fn bank(&self) -> SamplerBank {
        let mut bank = SamplerBank::new(RATE);
        bank.load_instrument(ID, &self.spec, Some(&self.folder), "", "")
            .expect("the proof patch loads");
        bank.preload_instrument(ID).expect("preload");
        bank.set_live_profile(ID, true);
        bank
    }
}

impl Drop for Patch {
    fn drop(&mut self) {
        // A temp folder: nothing to report if it's already gone.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A line: slow, fast and soft transitions, a leap past the live interval,
/// a rest and a fresh attack, the dynamics moving.
fn part() -> TrackDocument {
    let note = |start_qn: f64, end_qn: f64, pitch: u8, vel: u8| DocNote {
        start_qn,
        end_qn,
        chan: 0,
        pitch,
        vel,
    };
    let cc = |qn: f64, val: u8| DocCc { qn, chan: 0, cc: 1, val };
    TrackDocument {
        seed: 7,
        notes: vec![
            note(0.0, 2.05, 60, 90),
            note(2.0, 3.05, 62, 30),
            note(3.0, 4.05, 64, 110),
            note(4.0, 5.05, 69, 100),
            note(5.0, 6.0, 67, 60),
            note(7.0, 8.05, 65, 80),
            note(8.0, 10.0, 64, 120),
        ],
        ccs: vec![cc(0.0, 100), cc(3.0, 70), cc(6.0, 110), cc(8.5, 50)],
        ..TrackDocument::default()
    }
}

/// The part played from frame 0, in blocks of the sizes in `blocks` (in
/// turn, repeating), interleaved stereo.
fn render(patch: &Patch, blocks: &[usize]) -> Vec<f32> {
    let spec = patch.bank().instrument_spec(ID).expect("spec");
    let schedule = Arc::new(annotate(&part(), &spec, RATE));
    let mut player = DocumentPlayer::new(ID, patch.bank(), Some(patch.bank()), MAX_BLOCK).with_live_version();
    let frames = (12.0 * QN) as usize;
    let mut audio = Vec::with_capacity(frames * 2);
    let mut buf = vec![0.0f32; MAX_BLOCK * 2];
    let mut pos = 0usize;
    for size in blocks.iter().cycle() {
        if pos >= frames {
            break;
        }
        let n = (*size).min(frames - pos);
        let t = BlockTransport {
            playing: true,
            pos_frame: pos as i64,
            tempo_bpm: Some(120.0),
        };
        player.process(Some(&schedule), &t, Input::Live, &[], &mut buf[..n * 2]);
        audio.extend_from_slice(&buf[..n * 2]);
        pos += n;
    }
    audio
}

/// Where two renders first differ, and how many samples do.
fn differences(a: &[f32], b: &[f32]) -> (Option<usize>, usize) {
    assert_eq!(a.len(), b.len(), "the same length");
    let differ: Vec<usize> = a
        .iter()
        .zip(b)
        .enumerate()
        .filter(|(_, (x, y))| x.to_bits() != y.to_bits())
        .map(|(i, _)| i / 2)
        .collect();
    (differ.first().copied(), differ.len())
}

#[test]
fn the_same_part_rendered_again_from_fresh_is_the_same_bits() {
    let patch = Patch::new("again");
    let first = render(&patch, &[256]);
    assert!(first.iter().any(|s| *s != 0.0), "it sounds");
    assert_eq!(legato::arrivals(&first).len(), 5, "the part's five connected transitions");
    for run in 1..4 {
        let (at, count) = differences(&first, &render(&patch, &[256]));
        assert_eq!(count, 0, "run {run}: {count} samples differ, the first at frame {at:?}");
    }
}

#[test]
fn any_block_size_renders_the_same_bits() {
    let patch = Patch::new("blocks");
    let reference = render(&patch, &[256]);
    for blocks in [&[64][..], &[512], &[1024], &[1], &[97, 333, 1, 1024, 480, 13]] {
        let (at, count) = differences(&reference, &render(&patch, blocks));
        assert_eq!(
            count, 0,
            "blocks {blocks:?}: {count} samples differ from 256's, the first at frame {at:?}"
        );
    }
}
