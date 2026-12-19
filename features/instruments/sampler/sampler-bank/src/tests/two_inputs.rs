//! Two inputs, two versions (`docs/specs/clap-timeline-notes.md`): the
//! same legato phrase played back from the timeline and played live, on
//! the proof patch (`test_plugins::legato`), whose transitions spike where
//! they arrive. Read off the audio:
//!
//! - **Playback**: each transition starts before its note, by its own
//!   lead, and arrives ON the note's grid frame. Nothing is delayed:
//!   latency 0.
//! - **Live, the live version**: each transition starts AT the key and
//!   arrives the live version's transition (40 ms) later. Nothing waits:
//!   latency 0.
//! - **Live, without it** (the historical reactive path): the transition
//!   waits its velocity delay, then plays its whole lead-in: late.

use std::sync::Arc;

use test_plugins::legato::{self, LIVE_TRANSITION_MS, RATE, TRANSITION_ARRIVAL_MS};

use crate::{BlockTransport, DocCc, DocNote, DocumentPlayer, Input, LiveEvent, SamplerBank, TrackDocument, annotate};

/// The part's dynamics (CC1), as a real part has them.
const CC1: u8 = 100;

const ID: &str = "proof";
const BLOCK: usize = 256;
/// A transition's tone is heard from −80 dB of its spike; a voice's
/// declick ramp takes it there within a millisecond of its start.
const DECLICK: i64 = RATE as i64 / 1000;
/// 120 bpm: a quarter note is half a second.
const QN: i64 = RATE as i64 / 2;

fn ms(frames: i64) -> f64 {
    frames as f64 * 1000.0 / f64::from(RATE)
}

struct Patch {
    folder: std::path::PathBuf,
    spec: std::path::PathBuf,
}

impl Patch {
    fn new(tag: &str) -> Patch {
        let folder = std::env::temp_dir().join(format!("signal-two-inputs-{tag}-{}", std::process::id()));
        let written = legato::write(&folder).expect("the proof patch writes");
        Patch {
            folder,
            spec: written.spec,
        }
    }

    fn bank(&self, live_version: bool) -> SamplerBank {
        let mut bank = SamplerBank::new(RATE);
        bank.load_instrument(ID, &self.spec, Some(&self.folder), "", "")
            .expect("the proof patch loads");
        bank.preload_instrument(ID).expect("preload");
        bank.set_live_profile(ID, live_version);
        bank
    }
}

impl Drop for Patch {
    fn drop(&mut self) {
        // A temp folder: nothing to report if it's already gone.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// One line, legato throughout: slow (vel 30: the 333 ms zone), fast,
/// fast. Steps of two semitones at most: live auto-divisi plays a wider
/// leap as a fresh attack (`live_legato_interval_max`, 2 by default).
fn phrase() -> TrackDocument {
    let note = |start_qn: f64, end_qn: f64, pitch: u8, vel: u8| DocNote {
        start_qn,
        end_qn,
        chan: 0,
        pitch,
        vel,
    };
    TrackDocument {
        seed: 7,
        notes: vec![
            note(0.0, 2.05, 60, 90),
            note(2.0, 4.05, 62, 30),
            note(4.0, 6.05, 64, 110),
            note(6.0, 8.0, 65, 100),
        ],
        ccs: vec![DocCc {
            qn: 0.0,
            chan: 0,
            cc: 1,
            val: CC1,
        }],
        ..TrackDocument::default()
    }
}

/// The legato notes' grid frames (every note after the first).
fn grid() -> Vec<i64> {
    phrase()
        .notes
        .iter()
        .skip(1)
        .map(|n| (n.start_qn * QN as f64).round() as i64)
        .collect()
}

/// `frames` of the player from frame 0, playing (`playing`) or stopped,
/// `live` events at their frames.
fn run(
    player: &mut DocumentPlayer,
    schedule: Option<&Arc<crate::Schedule>>,
    playing: bool,
    live: &[(i64, LiveEvent)],
    frames: usize,
) -> Vec<f32> {
    let mut audio = Vec::with_capacity(frames * 2);
    let mut buf = vec![0.0f32; BLOCK * 2];
    let mut pos = 0i64;
    while (pos as usize) < frames {
        let n = BLOCK.min(frames - pos as usize);
        let events: Vec<(u32, LiveEvent)> = live
            .iter()
            .filter(|(at, _)| *at >= pos && *at < pos + n as i64)
            .map(|(at, e)| ((at - pos) as u32, *e))
            .collect();
        let t = BlockTransport {
            playing,
            pos_frame: pos,
            tempo_bpm: Some(120.0),
        };
        player.process(schedule, &t, Input::Live, &events, &mut buf[..n * 2]);
        audio.extend_from_slice(&buf[..n * 2]);
        pos += n as i64;
    }
    audio
}

/// The phrase as a player would hear it from a keyboard: each note-on at
/// its grid frame, each note-off at its end.
fn played_live() -> Vec<(i64, LiveEvent)> {
    let mut events: Vec<(i64, LiveEvent)> = vec![(0, LiveEvent::Cc { cc: 1, value: CC1 })];
    for n in phrase().notes {
        events.push((
            (n.start_qn * QN as f64).round() as i64,
            LiveEvent::NoteOn {
                note: n.pitch,
                velocity: n.vel,
            },
        ));
        events.push(((n.end_qn * QN as f64).round() as i64, LiveEvent::NoteOff { note: n.pitch }));
    }
    events.sort_by_key(|(at, _)| *at);
    events
}

struct Heard {
    starts: Vec<i64>,
    arrivals: Vec<i64>,
}

fn heard(audio: &[f32]) -> Heard {
    let to = |v: Vec<usize>| v.into_iter().map(|f| f as i64).collect();
    Heard {
        starts: to(legato::transition_starts(audio)),
        arrivals: to(legato::arrivals(audio)),
    }
}

fn report(what: &str, h: &Heard) {
    for ((grid, start), arrival) in grid().iter().zip(&h.starts).zip(&h.arrivals) {
        println!(
            "{what:<28} note at {:>7.1} ms: transition starts {:>+7.1} ms, arrives {:>+6.1} ms from the note",
            ms(*grid),
            ms(start - grid),
            ms(arrival - grid)
        );
    }
}

#[test]
fn playback_starts_each_transition_early_and_lands_it_on_the_grid() {
    let patch = Patch::new("playback");
    let spec = patch.bank(true).instrument_spec(ID).expect("spec");
    let schedule = Arc::new(annotate(&phrase(), &spec, RATE));
    assert_eq!(schedule.legato_count, 3);
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let audio = run(&mut player, Some(&schedule), true, &[], 9 * QN as usize);
    let h = heard(&audio);
    report("playback (timeline)", &h);
    assert_eq!(h.arrivals.len(), 3, "three transitions: {:?}", h.arrivals);
    for ((grid, start), arrival) in grid().iter().zip(&h.starts).zip(&h.arrivals) {
        assert!((arrival - grid).abs() <= 1, "arrival {arrival} for the note at {grid}");
        assert!(start < grid, "the transition starts before its note: {start} for {grid}");
    }
    // The slow (333 ms zone) transition starts earliest: each by its own lead.
    let leads: Vec<i64> = grid().iter().zip(&h.starts).map(|(g, s)| g - s).collect();
    assert!(leads[0] > leads[1] && leads[0] > leads[2], "{leads:?}");
}

#[test]
fn live_input_on_the_live_version_starts_at_the_key_and_arrives_its_live_length_later() {
    let patch = Patch::new("live");
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let audio = run(&mut player, None, false, &played_live(), 9 * QN as usize);
    let h = heard(&audio);
    report("live (live version)", &h);
    let live = i64::from(LIVE_TRANSITION_MS) * i64::from(RATE) / 1000;
    assert_eq!(h.arrivals.len(), 3, "{:?}", h.arrivals);
    for ((key, start), arrival) in grid().iter().zip(&h.starts).zip(&h.arrivals) {
        assert!(
            (0..=DECLICK).contains(&(start - key)),
            "the transition starts at the key: {start} for {key}"
        );
        assert!((arrival - key - live).abs() <= 1, "arrives {} ms after the key", ms(arrival - key));
    }
}

#[test]
fn live_input_without_the_live_version_arrives_late() {
    let patch = Patch::new("reactive");
    let mut player = DocumentPlayer::new(ID, patch.bank(false), Some(patch.bank(false)), BLOCK);
    let audio = run(&mut player, None, false, &played_live(), 9 * QN as usize);
    let h = heard(&audio);
    report("live (historical reactive)", &h);
    let live = i64::from(LIVE_TRANSITION_MS) * i64::from(RATE) / 1000;
    assert_eq!(h.arrivals.len(), 3, "{:?}", h.arrivals);
    for (key, arrival) in grid().iter().zip(&h.arrivals) {
        // The low-latency zone's 100 ms wait, then what's left of the
        // transition's lead-in past its script offset.
        assert!(arrival - key > 2 * live, "late: {} ms after the key", ms(arrival - key));
        assert!(arrival - key <= i64::from(TRANSITION_ARRIVAL_MS + 100) * i64::from(RATE) / 1000);
    }
}
