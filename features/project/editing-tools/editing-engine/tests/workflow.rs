//! Whole edits on generated recordings, through the general tools only.
//!
//! - **A drum kit**: a kick and a snare close mic and an overhead hearing
//!   both 37 samples later, each stroke a few ms off its sixteenth; edited
//!   with the drums preset: detect, set up lanes, quantize.
//! - **A plucked part on a DI and its amp** (the amp 64 samples late and
//!   driven), no drum names or labels anywhere: the same tools, a preset of
//!   its own, the same guarantees.
//!
//! The guarantees, measured on the audio the edit lanes play: every edited
//! event lands within [`TOLERANCE`] of its grid line; every track of the
//! group is cut by the same pieces (the same item positions, lengths,
//! offsets and fades, exactly), and the delay between the mics is what it
//! was, to the sample.

mod support;

use std::time::Instant;

use editing::{
    ClassLabel, ClassSpec, EditGroup, EditGroupId, EditOutcome, EditRequest, Editing, EditingAction, Editor, GroupTrack, Patch, Preset, Song,
    Target, Where,
};
use editing_engine::{EditingEngine, audio};
use item::{Item, ItemId, Items, KindData, KindValue};
use media::MediaStoreRef;
use support::{Memory, RATE, silence, strike};
use track::{Track, TrackId, Tracks};

/// How far an edited event may land from its line: what detection's
/// placing of an attack and the check's own onset reading leave, s.
const TOLERANCE: f64 = 0.0015;
const GROUP: EditGroupId = EditGroupId(1);

/// Each stroke's error from its line, ms: small, both ways.
const ERRORS_MS: [f64; 14] = [4.0, -7.0, 9.0, -3.0, 11.0, -10.0, 6.0, -5.0, 2.5, -8.5, 7.5, -11.5, 3.5, -6.5];

fn audio_item(id: u64, track: u64, source: &str, length: f64) -> Item {
    let mut item = Item::new(ItemId(id), TrackId(track), "audio", 0.0, length);
    item.data = KindData::from([("source".to_string(), KindValue::Text(source.to_string()))]);
    item
}

/// What applying `outcome` does to `song`, as the project applies it:
/// comping, then items, then editing.
fn apply(song: &Song, outcome: &EditOutcome) -> Song {
    let mut next = song.clone();
    for (track, action) in &outcome.comping {
        let comping = next.lanes.entry(*track).or_default();
        *comping = comping.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    for action in &outcome.items {
        next.items = next.items.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    for action in &outcome.editing {
        next.editing = next.editing.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    next
}

/// Run `request`, apply it, say how long it took.
fn run(engine: &EditingEngine, song: &Song, request: EditRequest) -> (Song, EditOutcome, f64) {
    let t = Instant::now();
    let outcome = engine.edit(song.clone(), request.clone()).unwrap_or_else(|why| panic!("{request:?}: {why}"));
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    (apply(song, &outcome), outcome, ms)
}

/// Where the attack nearest `near` starts in `samples` (from 0 s): the
/// first sample past a quarter of the loudest within 30 ms either side.
fn onset(samples: &[f32], near: f64) -> f64 {
    let rate = f64::from(RATE);
    let (a, b) = (((near - 0.03) * rate) as usize, ((near + 0.03) * rate) as usize);
    let window = &samples[a..b.min(samples.len())];
    let loudest = window.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    let first = window.iter().position(|s| s.abs() > loudest * 0.25).expect("an attack");
    (a + first) as f64 / rate
}

/// The lag (samples, `later` behind `earlier`) that best lines up two
/// renders around `at`, within ±100 samples.
fn lag(earlier: &[f32], later: &[f32], at: f64) -> i64 {
    let start = ((at - 0.005) * f64::from(RATE)) as usize;
    let n = (0.040 * f64::from(RATE)) as usize;
    (-100_i64..=100)
        .map(|d| {
            let sum: f64 = (0..n)
                .map(|i| {
                    let j = (start + i) as i64 + d;
                    f64::from(earlier[start + i]) * f64::from(later.get(j as usize).copied().unwrap_or(0.0))
                })
                .sum();
            (d, sum)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(d, _)| d)
        .unwrap()
}

/// Each edit-lane item of a track as the pieces it was cut into: where,
/// how long, from where in its recording, how fast, its fades.
fn cuts(song: &Song, track: &GroupTrack) -> Vec<[f64; 6]> {
    song.edit_items(track)
        .iter()
        .map(|i| [i.position, i.length, i.offset, i.rate, i.fade_in.seconds, i.fade_out.seconds])
        .collect()
}

fn group(song: &Song) -> EditGroup {
    song.editing.group(GROUP).unwrap().clone()
}

/// What every guarantee checks after an edit: `lines` are the true
/// strokes' lines, `heard` the track each is checked on; `pairs` the
/// tracks whose delay is kept, with that delay in samples.
fn guarantees(engine_media: &MediaStoreRef, song: &Song, checks: &[(TrackId, Vec<f64>)], pairs: &[(TrackId, TrackId, i64)]) -> f64 {
    let g = group(song);
    let track = |id: TrackId| g.tracks.iter().find(|t| t.track == id).unwrap();
    let render = |id: TrackId| audio::hear(engine_media, &song.edit_items(track(id)), (0.0, 9.0)).unwrap().samples;
    // Every track cut by the same pieces, exactly.
    let first = cuts(song, &g.tracks[0]);
    assert!(first.len() > 1, "the edit lane was cut");
    for t in &g.tracks[1..] {
        assert_eq!(cuts(song, t), first, "track {} is cut as track {} is", t.track.0, g.tracks[0].track.0);
    }
    // Every event on its line.
    let mut worst: f64 = 0.0;
    for (id, lines) in checks {
        let heard = render(*id);
        for line in lines {
            let off = onset(&heard, *line) - line;
            worst = worst.max(off.abs());
            assert!(off.abs() <= TOLERANCE, "track {} at {line} s: {:.2} ms off", id.0, off * 1000.0);
        }
    }
    // The delay between the mics, to the sample.
    for (earlier, later, delay) in pairs {
        let (e, l) = (render(*earlier), render(*later));
        for line in &checks.iter().find(|(id, _)| id == earlier).unwrap().1 {
            assert_eq!(lag(&e, &l, *line), *delay, "tracks {} and {} at {line} s", earlier.0, later.0);
        }
    }
    worst
}

/// What a detection found, against the truth.
fn found_within(song: &Song, class: &str, truth: &[f64], within: f64) {
    let g = group(song);
    let found: Vec<f64> = g.events.iter().filter(|e| e.class.0 == class).map(|e| e.at).collect();
    assert_eq!(found.len(), truth.len(), "{class}: {found:?}");
    for (f, t) in found.iter().zip(truth) {
        assert!((f - t).abs() <= within, "{class} found at {f}, struck at {t}");
    }
}

// ── a drum kit ──────────────────────────────────────────────────────────

/// The overhead's distance from the close mics, in samples.
const OVERHEAD: usize = 37;

struct Kit {
    song: Song,
    media: MediaStoreRef,
    /// (line, struck) per kick and snare stroke.
    kick: Vec<(f64, f64)>,
    snare: Vec<(f64, f64)>,
}

fn kit() -> Kit {
    let lines: Vec<f64> = (0..14).map(|n| 1.0 + n as f64 * 0.5).collect();
    let struck: Vec<(f64, f64)> = lines.iter().zip(ERRORS_MS).map(|(l, e)| (*l, l + e / 1000.0)).collect();
    let kick: Vec<(f64, f64)> = struck.iter().copied().step_by(2).collect();
    let snare: Vec<(f64, f64)> = struck.iter().copied().skip(1).step_by(2).collect();
    let (mut close_kick, mut close_snare, mut overhead) = (silence(9.0, 1), silence(9.0, 2), silence(9.0, 3));
    let late = OVERHEAD as f64 / f64::from(RATE);
    for (n, (_, at)) in kick.iter().enumerate() {
        strike(&mut close_kick, *at, 60.0, 0.8, 0.30, 10 + n as u64);
        strike(&mut close_snare, *at, 60.0, 0.06, 0.30, 10 + n as u64);
        strike(&mut overhead, at + late, 60.0, 0.3, 0.30, 10 + n as u64);
    }
    for (n, (_, at)) in snare.iter().enumerate() {
        strike(&mut close_snare, *at, 200.0, 0.7, 0.20, 50 + n as u64);
        strike(&mut close_kick, *at, 200.0, 0.06, 0.20, 50 + n as u64);
        strike(&mut overhead, at + late, 200.0, 0.3, 0.20, 50 + n as u64);
    }
    let media = Memory::with([("kick.wav", close_kick), ("snare.wav", close_snare), ("overheads.wav", overhead)]);
    let mut drums = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    drums.tracks = vec![
        GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")]),
        GroupTrack::new(TrackId(2), [ClassLabel::new("Snare")]),
        GroupTrack::new(TrackId(3), []),
    ];
    let song = Song {
        editing: Editing::default().apply(&EditingAction::AddEditGroup { group: drums }).unwrap(),
        tracks: Tracks::from_tracks([Track::new(TrackId(1), "Kick In"), Track::new(TrackId(2), "Snare Top"), Track::new(TrackId(3), "Overheads")]),
        items: Items::from_items([audio_item(1, 1, "kick.wav", 9.0), audio_item(2, 2, "snare.wav", 9.0), audio_item(3, 3, "overheads.wav", 9.0)]),
        ..Song::default()
    };
    Kit { song, media, kick, snare }
}

fn quantize(grid: u32) -> EditRequest {
    EditRequest::QuantizeEvents {
        group: GROUP,
        place: Where::everywhere(),
        settings: Patch {
            grid: Some(grid),
            target: Some(Target::Grid),
            strength: Some(1.0),
            // Every stroke edited (the settings' 3 ms would leave a 3 ms one).
            tolerance_ms: Some(0.5),
            ..Patch::default()
        },
        lock: None,
        plan: Vec::new(),
    }
}

#[test]
fn a_drum_kit_is_detected_grouped_and_quantized_phase_locked() {
    let Kit { song, media, kick, snare } = kit();
    let engine = EditingEngine::new(media.clone());
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let (song, _, detect_ms) = run(&engine, &song, detect);
    found_within(&song, "Kick", &kick.iter().map(|k| k.1).collect::<Vec<_>>(), 0.001);
    found_within(&song, "Snare", &snare.iter().map(|s| s.1).collect::<Vec<_>>(), 0.001);
    let (song, lanes, _) = run(&engine, &song, EditRequest::SetUpLanes { group: GROUP, reset: false });
    assert_eq!(lanes.comping.len(), 9, "each track: a source lane, an edit lane, the edit lane playing");
    let (edited, outcome, quantize_ms) = run(&engine, &song, quantize(16));
    assert_eq!(outcome.report.moved, 14, "every stroke moved: {:?}", outcome.report);
    let worst = guarantees(
        &media,
        &edited,
        &[(TrackId(1), kick.iter().map(|k| k.0).collect()), (TrackId(2), snare.iter().map(|s| s.0).collect())],
        &[(TrackId(1), TrackId(3), OVERHEAD as i64), (TrackId(2), TrackId(3), OVERHEAD as i64)],
    );
    eprintln!(
        "drums: worst landing {:.3} ms (tolerance {:.1}), detect {detect_ms:.1} ms, quantize {quantize_ms:.1} ms, {} pieces",
        worst * 1000.0,
        TOLERANCE * 1000.0,
        outcome.report.pieces
    );
    // Quantizing again moves nothing: every event is on its line.
    let again = engine.edit(edited.clone(), quantize(16)).unwrap();
    assert!(again.items.is_empty() && again.report.moved == 0, "{:?}", again.report);
}

#[test]
fn a_deleted_stroke_is_gone_from_every_track_and_the_rest_stay_put() {
    let Kit { song, media, kick, .. } = kit();
    let engine = EditingEngine::new(media.clone());
    let (song, ..) = run(&engine, &song, EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    });
    let (song, ..) = run(&engine, &song, EditRequest::SetUpLanes { group: GROUP, reset: false });
    let g = group(&song);
    let third = g.events.iter().filter(|e| e.class.0 == "Kick").nth(2).unwrap().clone();
    let (deleted, ..) = run(&engine, &song, EditRequest::Delete {
        group: GROUP,
        ids: vec![third.id.clone()],
    });
    let g = group(&deleted);
    assert_eq!(deleted.plays(&g, &third), None, "its sound has gone");
    for e in g.events.iter().filter(|e| e.id != third.id) {
        let plays = deleted.plays(&g, e).expect("every other stroke still plays");
        assert!((plays - e.at).abs() < 1e-9, "{} moved to {plays}", e.id.0);
    }
    let render = audio::hear(&media, &deleted.edit_items(&g.tracks[0]), (0.0, 9.0)).unwrap().samples;
    let at = (kick[2].1 * f64::from(RATE)) as usize;
    let loudest = render[at..at + 2400].iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    assert!(loudest < 0.1, "the deleted kick is still heard: {loudest}");
    let cut = cuts(&deleted, &g.tracks[0]);
    for t in &g.tracks[1..] {
        assert_eq!(cuts(&deleted, t), cut, "every track loses it alike");
    }
}

#[test]
fn a_reverted_stretch_plays_as_recorded_again() {
    let Kit { song, media, .. } = kit();
    let engine = EditingEngine::new(media);
    let (song, ..) = run(&engine, &song, EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    });
    let (song, ..) = run(&engine, &song, EditRequest::SetUpLanes { group: GROUP, reset: false });
    let (edited, ..) = run(&engine, &song, quantize(16));
    let (back, outcome, _) = run(&engine, &edited, EditRequest::Revert {
        group: GROUP,
        place: Where::span(2.5, 4.75),
        hold: true,
        keep_manual: false,
    });
    let g = group(&back);
    for e in &g.events {
        let plays = back.plays(&g, e).unwrap();
        if e.at > 2.6 && e.at < 4.7 {
            assert!((plays - e.at).abs() < 1e-9, "{} plays at {plays}, recorded at {}", e.id.0, e.at);
        }
    }
    assert!(outcome.editing.iter().any(|a| matches!(a, EditingAction::AddZone { .. })), "held: a protect zone over it");
}

// ── a plucked part, no drums anywhere ───────────────────────────────────

/// The amp's latency behind the DI, samples.
const AMP: usize = 64;

#[test]
fn a_plucked_part_on_a_di_and_its_amp_is_edited_by_the_same_tools() {
    // Eighth notes at 120 (0.25 s), each a little off.
    let lines: Vec<f64> = (0..14).map(|n| 1.0 + n as f64 * 0.25).collect();
    let struck: Vec<f64> = lines.iter().zip(ERRORS_MS).map(|(l, e)| l + e / 1000.0).collect();
    let mut di = silence(9.0, 4);
    for (n, at) in struck.iter().enumerate() {
        strike(&mut di, *at, 110.0 * (1.0 + (n % 3) as f64 * 0.25), 0.5, 0.22, 100 + n as u64);
    }
    // The amp: the DI driven, 64 samples late.
    let mut amp = silence(9.0, 5);
    for (n, s) in di.iter().enumerate() {
        if let Some(out) = amp.get_mut(n + AMP) {
            *out += (3.0 * s).tanh() * 0.6;
        }
    }
    let media = Memory::with([("di.wav", di), ("amp.wav", amp)]);
    let note = ClassLabel::new("Note");
    let preset = Preset {
        name: "plucked".into(),
        classes: vec![ClassSpec::new("Note")],
        // A plucked string rings: its key track's next attack is a note
        // away, not a stroke's 40 ms.
        detect: editing::DetectPatch {
            retrig_ms: Some(120.0),
            ..editing::DetectPatch::default()
        },
        ..Preset::default()
    };
    let mut part = EditGroup::new(GROUP, "Part", preset);
    let mut key = GroupTrack::new(TrackId(1), [note.clone()]);
    key.key = true;
    part.tracks = vec![key, GroupTrack::new(TrackId(2), [note])];
    let song = Song {
        editing: Editing::default().apply(&EditingAction::AddEditGroup { group: part }).unwrap(),
        tracks: Tracks::from_tracks([Track::new(TrackId(1), "Line"), Track::new(TrackId(2), "Cab")]),
        items: Items::from_items([audio_item(1, 1, "di.wav", 9.0), audio_item(2, 2, "amp.wav", 9.0)]),
        ..Song::default()
    };
    let engine = EditingEngine::new(media.clone());
    let (song, _, detect_ms) = run(&engine, &song, EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    });
    // Found where the amp (the signal track) hears each attack.
    let late = AMP as f64 / f64::from(RATE);
    found_within(&song, "Note", &struck.iter().map(|s| s + late).collect::<Vec<_>>(), 0.001);
    let (song, ..) = run(&engine, &song, EditRequest::SetUpLanes { group: GROUP, reset: false });
    let (edited, outcome, quantize_ms) = run(&engine, &song, quantize(8));
    assert_eq!(outcome.report.moved, 14, "{:?}", outcome.report);
    // The amp's attacks on the lines; the DI keeps its lead on the amp.
    let worst = guarantees(&media, &edited, &[(TrackId(2), lines.clone())], &[]);
    let g = group(&edited);
    let render = |t: usize| audio::hear(&media, &edited.edit_items(&g.tracks[t]), (0.0, 9.0)).unwrap().samples;
    let (di, amp) = (render(0), render(1));
    for line in &lines {
        assert_eq!(lag(&di, &amp, line - late), AMP as i64, "the amp is {AMP} samples behind the DI at {line} s");
    }
    eprintln!(
        "pluck: worst landing {:.3} ms (tolerance {:.1}), detect {detect_ms:.1} ms, quantize {quantize_ms:.1} ms",
        worst * 1000.0,
        TOLERANCE * 1000.0
    );
}
