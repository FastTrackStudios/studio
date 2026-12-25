//! An offline render is the same bits every time, whatever blocks the host
//! asks for: what an instrument null test between two hosts (Session and
//! REAPER) needs from the sampler. The proof patch (`test_plugins::legato`)
//! plays a line with slow and fast transitions and a leap.

use std::sync::Arc;

use test_plugins::legato::{self, RATE};

use crate::{BlockTransport, DocCc, DocNote, DocumentPlayer, Input, LiveEvent, SamplerBank, TrackDocument, annotate};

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
        let mut bank = self.cold_bank();
        bank.preload_instrument(ID).expect("preload");
        bank
    }

    /// Loaded, nothing decoded: as a plug-in has it just after activating.
    fn cold_bank(&self) -> SamplerBank {
        let mut bank = SamplerBank::new(RATE);
        bank.load_instrument(ID, &self.spec, Some(&self.folder), "", "")
            .expect("the proof patch loads");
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

/// The part as a host without the timeline extension sends it (REAPER):
/// every note an event at its frame, played live.
fn as_events() -> Vec<(usize, LiveEvent)> {
    let mut events = Vec::new();
    for n in part().notes {
        events.push((
            (n.start_qn * QN).round() as usize,
            LiveEvent::NoteOn {
                note: n.pitch,
                velocity: n.vel,
            },
        ));
        events.push(((n.end_qn * QN).round() as usize, LiveEvent::NoteOff { note: n.pitch }));
    }
    for c in part().ccs {
        events.push(((c.qn * QN).round() as usize, LiveEvent::Cc { cc: c.cc, value: c.val }));
    }
    events.sort_by_key(|(at, e)| (*at, !matches!(e, LiveEvent::Cc { .. }), matches!(e, LiveEvent::NoteOn { .. })));
    events
}

/// The part's events played through `player` from frame 0, while the host
/// plays, in blocks of 512.
fn render_events(mut player: DocumentPlayer) -> Vec<f32> {
    let events = as_events();
    let frames = (12.0 * QN) as usize;
    let mut audio = Vec::with_capacity(frames * 2);
    let mut buf = vec![0.0f32; MAX_BLOCK * 2];
    let mut pos = 0usize;
    while pos < frames {
        let n = 512.min(frames - pos);
        let block: Vec<(u32, LiveEvent)> = events
            .iter()
            .filter(|(at, _)| (pos..pos + n).contains(at))
            .map(|(at, e)| ((at - pos) as u32, *e))
            .collect();
        let t = BlockTransport {
            playing: true,
            pos_frame: pos as i64,
            tempo_bpm: Some(120.0),
        };
        player.process(None, &t, Input::Track, &block, &mut buf[..n * 2]);
        audio.extend_from_slice(&buf[..n * 2]);
        pos += n;
    }
    audio
}

/// A host renders the moment it has activated the plug-in, before any
/// sample is resident (REAPER's bounce lost the first note and the first
/// transition this way). Offline, a cold patch plays every note, the same
/// bits as a patch decoded in advance; live, the first notes still drop
/// while they warm (decoding would miss the deadline).
#[test]
fn an_offline_render_of_a_cold_patch_plays_every_note() {
    let patch = Patch::new("cold");
    let warm = render_events(DocumentPlayer::new(ID, patch.bank(), Some(patch.bank()), MAX_BLOCK).with_live_version());
    // Live, the leap of five is a fresh attack (past the live interval of 2).
    assert_eq!(legato::arrivals(&warm).len(), 4, "the part's four live transitions");
    let mut offline = DocumentPlayer::new(ID, patch.cold_bank(), Some(patch.cold_bank()), MAX_BLOCK).with_live_version();
    offline.set_offline(true);
    let (at, count) = differences(&warm, &render_events(offline));
    assert_eq!(
        count, 0,
        "offline, cold: {count} samples differ from the warm render, the first at frame {at:?}"
    );
    let live = render_events(DocumentPlayer::new(ID, patch.cold_bank(), Some(patch.cold_bank()), MAX_BLOCK).with_live_version());
    assert!(
        legato::arrivals(&live).len() < 4,
        "live, cold: the first notes drop while they warm"
    );
}

/// A gain turned under a sounding note glides: no step at the block's edge.
#[test]
fn a_gain_turned_glides() {
    const FRAMES: usize = 256;
    let patch = Patch::new("gain");
    // A legato transition, the proof patch's tone; the gain turned at `turned`.
    let played = |turned: Option<usize>| {
        let mut bank = patch.bank();
        let mut heard = Vec::new();
        for block in 0..80 {
            match block {
                0 => bank.note_on_instrument(ID, 60, 100),
                20 => bank.note_on_instrument(ID, 62, 100),
                _ => {}
            }
            if turned == Some(block) {
                bank.set_playback(&crate::Playback {
                    gain_db: -60.0,
                    ..crate::Playback::default()
                });
            }
            let mut out = vec![0.0f32; FRAMES * 2];
            bank.render(&mut out);
            heard.extend(out.as_chunks::<2>().0.iter().map(|frame| frame[0]));
        }
        heard
    };
    let as_it_was = played(None);
    let sounds = |block: &[f32]| block.iter().filter(|s| s.abs() > 1e-3).count() > FRAMES / 2;
    let blocks: Vec<bool> = as_it_was.chunks(FRAMES).map(sounds).collect();
    let at = blocks.windows(3).position(|three| three == [true; 3]).expect("a transition sounds");
    let turned = played(Some(at));
    let gain = |i: usize| (as_it_was[i].abs() > 1e-3).then(|| turned[i] / as_it_was[i]);
    for i in 0..FRAMES {
        let glided = (1.0 - (i + 1) as f32 / 256.0).max(0.001);
        if let Some(gain) = gain(at * FRAMES + i) {
            assert!((gain - glided).abs() < 0.01, "{gain} at frame {i}, not {glided}");
        }
    }
    let after: Vec<f32> = (FRAMES..2 * FRAMES).filter_map(|i| gain(at * FRAMES + i)).collect();
    assert!(!after.is_empty() && after.iter().all(|gain| (gain - 0.001).abs() < 1e-4));
}
