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

/// An instance's own live transition length (its saved setting) replaces
/// the patch's: each transition still starts at the key, and arrives that
/// long after it.
#[test]
fn an_instances_live_transition_length_replaces_the_patchs() {
    let patch = Patch::new("live-override");
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    player.set_live_version(
        true,
        sampler_dsp::LiveOverride {
            transition_ms: Some(90),
            legato_interval_max: None,
        },
    );
    let audio = run(&mut player, None, false, &played_live(), 9 * QN as usize);
    let h = heard(&audio);
    report("live (instance: 90 ms)", &h);
    let live = 90 * i64::from(RATE) / 1000;
    assert_eq!(h.arrivals.len(), 3, "{:?}", h.arrivals);
    for ((key, start), arrival) in grid().iter().zip(&h.starts).zip(&h.arrivals) {
        assert!(
            (0..=DECLICK).contains(&(start - key)),
            "the transition starts at the key: {start} for {key}"
        );
        assert!((arrival - key - live).abs() <= 1, "arrives {} ms after the key", ms(arrival - key));
    }
}

/// The live version switched off for an instance: live input plays the
/// historical reactive path, late.
#[test]
fn an_instance_with_the_live_version_off_plays_live_input_reactively() {
    let patch = Patch::new("live-off");
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    player.set_live_version(false, sampler_dsp::LiveOverride::default());
    let audio = run(&mut player, None, false, &played_live(), 9 * QN as usize);
    let h = heard(&audio);
    let live = i64::from(LIVE_TRANSITION_MS) * i64::from(RATE) / 1000;
    assert_eq!(h.arrivals.len(), 3, "{:?}", h.arrivals);
    for (key, arrival) in grid().iter().zip(&h.arrivals) {
        assert!(arrival - key > 2 * live, "late: {} ms after the key", ms(arrival - key));
    }
}

/// A leap of four semitones played live: past the patch's legato interval
/// (2) it's a fresh attack, no transition; an instance that allows four
/// joins it to its line.
#[test]
fn an_instances_live_legato_interval_decides_whether_a_leap_joins_its_line() {
    let patch = Patch::new("live-interval");
    let leap: Vec<(i64, LiveEvent)> = vec![
        (0, LiveEvent::Cc { cc: 1, value: CC1 }),
        (0, LiveEvent::NoteOn { note: 60, velocity: 100 }),
        (QN, LiveEvent::NoteOn { note: 64, velocity: 100 }),
        (QN + QN / 20, LiveEvent::NoteOff { note: 60 }),
        (3 * QN, LiveEvent::NoteOff { note: 64 }),
    ];
    let transitions = |over: sampler_dsp::LiveOverride| {
        let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
        player.set_live_version(true, over);
        legato::arrivals(&run(&mut player, None, false, &leap, 4 * QN as usize)).len()
    };
    assert_eq!(
        transitions(sampler_dsp::LiveOverride::default()),
        0,
        "the patch's 2: a fresh attack"
    );
    assert_eq!(
        transitions(sampler_dsp::LiveOverride {
            transition_ms: None,
            legato_interval_max: Some(4)
        }),
        1,
        "the instance's 4: legato"
    );
}

/// Playing along: the phrase on the timeline, and the same phrase an octave
/// up played live into the same player while it plays, a quarter of a
/// second behind. The timeline lands every transition on its grid; each key
/// plays the live version, arriving its live length after the key. Each is
/// read in its own window (the timeline's tone runs up to 333 ms before its
/// note, a key's 40 ms after it: they never overlap), so neither is read
/// against the other's level.
#[test]
fn live_input_played_along_with_the_timeline_plays_the_live_version_beside_it() {
    let patch = Patch::new("along");
    let spec = patch.bank(true).instrument_spec(ID).expect("spec");
    let schedule = Arc::new(annotate(&phrase(), &spec, RATE));
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let behind = QN / 2;
    let keys: Vec<(i64, LiveEvent)> = played_live()
        .into_iter()
        .map(|(at, e)| {
            let e = match e {
                LiveEvent::NoteOn { note, velocity } => LiveEvent::NoteOn { note: note + 12, velocity },
                LiveEvent::NoteOff { note } => LiveEvent::NoteOff { note: note + 12 },
                other => other,
            };
            (at + behind, e)
        })
        .collect();
    let audio = run(&mut player, Some(&schedule), true, &keys, 9 * QN as usize);
    let within = |from: i64, to: i64| -> Vec<i64> {
        legato::arrivals(&audio[from as usize * 2..to as usize * 2])
            .into_iter()
            .map(|a| from + a as i64)
            .collect()
    };
    let length = i64::from(LIVE_TRANSITION_MS) * i64::from(RATE) / 1000;
    for grid in grid() {
        let timeline = within(grid - 4 * QN / 5, grid + QN / 5);
        let key = grid + behind;
        let live = within(key, key + 2 * QN / 5);
        println!(
            "playing along: the timeline's arrives {:?} ms from its note, the key's {:?} ms from the key",
            timeline.iter().map(|a| ms(a - grid)).collect::<Vec<_>>(),
            live.iter().map(|a| ms(a - key)).collect::<Vec<_>>()
        );
        assert_eq!(timeline.len(), 1, "one timeline transition before {grid}: {timeline:?}");
        assert!((timeline[0] - grid).abs() <= 1, "on its grid: {timeline:?} for {grid}");
        assert_eq!(live.len(), 1, "one live transition after {key}: {live:?}");
        assert!(
            (live[0] - (key + length)).abs() <= 1,
            "its live length after the key: {live:?} for {key}"
        );
    }
}

/// A host that marks live events itself but never handed over its
/// playback: it sends the track's own notes (unmarked) and the keys
/// played along (marked live) together. It sounds sample for sample as a
/// host that handed over playback and sent only the keys: the unmarked
/// copies are dropped, the track plays once from the document, and the
/// keys play the live version beside it.
#[test]
fn a_host_that_marks_live_events_gets_the_keys_live_and_the_track_once() {
    let patch = Patch::new("marked");
    let spec = patch.bank(true).instrument_spec(ID).expect("spec");
    let schedule = Arc::new(annotate(&phrase(), &spec, RATE));
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let behind = QN / 2;
    let track = played_live();
    let keys: Vec<(i64, LiveEvent)> = track
        .iter()
        .map(|(at, e)| {
            let e = match *e {
                LiveEvent::NoteOn { note, velocity } => LiveEvent::NoteOn { note: note + 12, velocity },
                LiveEvent::NoteOff { note } => LiveEvent::NoteOff { note: note + 12 },
                other => other,
            };
            (at + behind, e)
        })
        .collect();
    let frames = 9 * QN as usize;
    let mut audio = Vec::with_capacity(frames * 2);
    let mut buf = vec![0.0f32; BLOCK * 2];
    let mut pos = 0i64;
    while (pos as usize) < frames {
        let n = BLOCK.min(frames - pos as usize);
        let within = |list: &[(i64, LiveEvent)]| -> Vec<(u32, LiveEvent)> {
            list.iter()
                .filter(|(at, _)| *at >= pos && *at < pos + n as i64)
                .map(|(at, e)| ((at - pos) as u32, *e))
                .collect()
        };
        let live = within(&keys);
        let mut all: Vec<(u32, LiveEvent)> = within(&track).into_iter().chain(live.iter().copied()).collect();
        all.sort_by_key(|(at, _)| *at);
        let t = BlockTransport {
            playing: true,
            pos_frame: pos,
            tempo_bpm: Some(120.0),
        };
        player.process_marked(Some(&schedule), &t, &all, &live, &mut buf[..n * 2]);
        audio.extend_from_slice(&buf[..n * 2]);
        pos += n as i64;
    }
    let mut claimed = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let reference = run(&mut claimed, Some(&schedule), true, &keys, frames);
    // The reference: the track on its grid, each key its live length after it.
    let length = i64::from(LIVE_TRANSITION_MS) * i64::from(RATE) / 1000;
    let mut expected: Vec<usize> = grid().iter().flat_map(|g| [*g, g + behind + length]).map(|f| f as usize).collect();
    expected.sort_unstable();
    assert_eq!(legato::arrivals(&reference), expected, "the reference plays the track and the keys");
    let differ = audio.iter().zip(&reference).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 0, "{differ} samples differ from the claimed host's");
}

/// A live transition arrives at the level the timeline's does: the live
/// version plays the last stretch of the same recording, and its amp
/// envelope runs on the recording's clock (the legato envelope's 80 ms
/// attack, started at a 40 ms live entry, had it arrive at half level).
#[test]
fn a_live_transition_arrives_as_loud_as_the_timelines() {
    let patch = Patch::new("live-level");
    let spec = patch.bank(true).instrument_spec(ID).expect("spec");
    let schedule = Arc::new(annotate(&phrase(), &spec, RATE));
    let spikes = |audio: &[f32]| -> Vec<f32> {
        let left: Vec<f32> = audio.iter().step_by(2).copied().collect();
        legato::arrivals(audio).into_iter().map(|a| left[a]).collect()
    };
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let timeline = spikes(&run(&mut player, Some(&schedule), true, &[], 9 * QN as usize));
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let live = spikes(&run(&mut player, None, false, &played_live(), 9 * QN as usize));
    assert_eq!(timeline.len(), 3, "{timeline:?}");
    assert_eq!(live.len(), 3, "{live:?}");
    for (t, l) in timeline.iter().zip(&live) {
        assert!((l / t - 1.0).abs() < 1e-3, "the live arrival {l} against the timeline's {t}");
    }
}

/// REAPER: a host that neither hands over its playback nor marks live
/// input sends the track's notes (a frame late, as a host rounds its own
/// times) and the keys played along, here on the very same pitches a
/// quarter second behind, all unmarked. What the document plays at a frame
/// is the track's; the rest is live. It sounds sample for sample as a host
/// that handed over playback and sent only the keys.
#[test]
fn a_host_that_marks_nothing_gets_the_keys_live_by_what_the_document_plays() {
    let patch = Patch::new("unmarked");
    let spec = patch.bank(true).instrument_spec(ID).expect("spec");
    let schedule = Arc::new(annotate(&phrase(), &spec, RATE));
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let behind = QN / 2;
    let track: Vec<(i64, LiveEvent)> = played_live()
        .into_iter()
        .map(|(at, e)| (if at == 0 { 0 } else { at + 1 }, e))
        .collect();
    let keys: Vec<(i64, LiveEvent)> = played_live()
        .into_iter()
        .filter(|(_, e)| !matches!(e, LiveEvent::Cc { .. }))
        .map(|(at, e)| (at + behind, e))
        .collect();
    let frames = 9 * QN as usize;
    let mut audio = Vec::with_capacity(frames * 2);
    let mut buf = vec![0.0f32; BLOCK * 2];
    let mut pos = 0i64;
    while (pos as usize) < frames {
        let n = BLOCK.min(frames - pos as usize);
        let within = |list: &[(i64, LiveEvent)]| -> Vec<(u32, LiveEvent)> {
            list.iter()
                .filter(|(at, _)| *at >= pos && *at < pos + n as i64)
                .map(|(at, e)| ((at - pos) as u32, *e))
                .collect()
        };
        let mut all: Vec<(u32, LiveEvent)> = within(&track).into_iter().chain(within(&keys)).collect();
        all.sort_by_key(|(at, _)| *at);
        let t = BlockTransport {
            playing: true,
            pos_frame: pos,
            tempo_bpm: Some(120.0),
        };
        player.process_unclaimed(Some(&schedule), &t, &all, &[], &mut buf[..n * 2]);
        audio.extend_from_slice(&buf[..n * 2]);
        pos += n as i64;
    }
    let mut claimed = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let reference = run(&mut claimed, Some(&schedule), true, &keys, frames);
    let length = i64::from(LIVE_TRANSITION_MS) * i64::from(RATE) / 1000;
    let mut expected: Vec<usize> = grid().iter().flat_map(|g| [*g, g + behind + length]).map(|f| f as usize).collect();
    expected.sort_unstable();
    assert_eq!(legato::arrivals(&reference), expected, "the reference plays the track and the keys");
    let differ = audio.iter().zip(&reference).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 0, "{differ} samples differ from the claimed host's");
}

/// A key held over the timeline, let go after it stopped: the note ends.
#[test]
fn a_key_held_when_the_timeline_stops_is_let_go_of_after_it() {
    let patch = Patch::new("held");
    let spec = patch.bank(true).instrument_spec(ID).expect("spec");
    // A timeline with nothing on it.
    let empty = TrackDocument {
        notes: Vec::new(),
        ..phrase()
    };
    let schedule = Arc::new(annotate(&empty, &spec, RATE));
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let key = phrase().notes[0].pitch;
    let press = [
        (0, LiveEvent::Cc { cc: 1, value: CC1 }),
        (0, LiveEvent::NoteOn { note: key, velocity: 100 }),
    ];
    let _ = run(&mut player, Some(&schedule), true, &press, QN as usize / 2);
    let _ = run(&mut player, Some(&schedule), false, &[], QN as usize / 4);
    assert!(player.sounding().1 > 0, "it sounds while it's held");
    let _ = run(
        &mut player,
        Some(&schedule),
        false,
        &[(0, LiveEvent::NoteOff { note: key })],
        2 * QN as usize,
    );
    assert_eq!(player.sounding(), (0, 0), "let go of, it ends");
}

/// The pedal pressed before the timeline starts, and still down when it has
/// stopped: a key let go of then is held by it.
#[test]
fn a_pedal_held_through_the_timeline_is_down_after_it() {
    let patch = Patch::new("through");
    let spec = patch.bank(true).instrument_spec(ID).expect("spec");
    let schedule = Arc::new(annotate(&phrase(), &spec, RATE));
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let pedal = [(0, LiveEvent::Cc { cc: 1, value: CC1 }), (0, LiveEvent::Cc { cc: 64, value: 127 })];
    let _ = run(&mut player, Some(&schedule), false, &pedal, QN as usize / 4);
    let _ = run(&mut player, Some(&schedule), true, &[], QN as usize / 2);
    let _ = run(&mut player, Some(&schedule), false, &[], 3 * QN as usize);
    let key = phrase().notes[0].pitch;
    let _ = run(
        &mut player,
        Some(&schedule),
        false,
        &[(0, LiveEvent::NoteOn { note: key, velocity: 100 })],
        QN as usize / 4,
    );
    let _ = run(
        &mut player,
        Some(&schedule),
        false,
        &[(0, LiveEvent::NoteOff { note: key })],
        QN as usize,
    );
    assert!(player.sounding().0 > 0, "the pedal holds it");
}

/// Reset All Controllers lets the pedal up: what it held ends.
#[test]
fn a_reset_of_the_controllers_lets_the_pedal_up() {
    let patch = Patch::new("reset");
    let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
    let key = phrase().notes[0].pitch;
    let struck = [
        (0, LiveEvent::Cc { cc: 1, value: CC1 }),
        (0, LiveEvent::Cc { cc: 64, value: 127 }),
        (0, LiveEvent::NoteOn { note: key, velocity: 100 }),
    ];
    let _ = run(&mut player, None, false, &struck, QN as usize / 4);
    let _ = run(&mut player, None, false, &[(0, LiveEvent::NoteOff { note: key })], QN as usize);
    assert!(player.sounding().0 > 0, "the pedal holds it");
    let _ = run(
        &mut player,
        None,
        false,
        &[(0, LiveEvent::Cc { cc: 121, value: 0 })],
        2 * QN as usize,
    );
    assert_eq!(player.sounding(), (0, 0));
}

/// A patch loaded under a held pedal knows it's down.
#[test]
fn a_new_player_knows_the_pedal_is_down() {
    let patch = Patch::new("pedal");
    let mut heard = [0; 2];
    for (down, heard) in heard.iter_mut().enumerate() {
        let mut player = DocumentPlayer::new(ID, patch.bank(true), Some(patch.bank(true)), BLOCK).with_live_version();
        let mut controllers = [crate::UNMOVED; 120];
        (controllers[1], controllers[64]) = (CC1, if down == 1 { 127 } else { 0 });
        player.meet(&controllers, 8192);
        let key = phrase().notes[0].pitch;
        let _ = run(
            &mut player,
            None,
            false,
            &[(0, LiveEvent::NoteOn { note: key, velocity: 100 })],
            QN as usize / 4,
        );
        let _ = run(&mut player, None, false, &[(0, LiveEvent::NoteOff { note: key })], QN as usize);
        *heard = player.sounding().0;
    }
    assert!(heard[0] == 0 && heard[1] > 0, "without the pedal, with it: {heard:?}");
}
