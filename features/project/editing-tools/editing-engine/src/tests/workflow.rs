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

mod by_hand;
mod judging;
mod no_hit;
mod pattern;

use super::support;

use std::time::Instant;

use crate::{EditingEngine, audio};
use editing::{
    ClassLabel, ClassSpec, EditGroup, EditGroupId, EditOutcome, EditRequest, Editing, EditingAction, Editor, GroupTrack, Patch, Preset,
    Song, Target, Where,
};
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
    let outcome = engine
        .edit(song.clone(), request.clone())
        .unwrap_or_else(|why| panic!("{request:?}: {why}: {why:?}"));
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
        assert_eq!(
            cuts(song, t),
            first,
            "track {} is cut as track {} is",
            t.track.0,
            g.tracks[0].track.0
        );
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
    // Outside the kit: a shaker 15 ms behind every line, a groove to play with.
    let mut shaker = silence(9.0, 4);
    for (n, line) in lines.iter().enumerate() {
        strike(&mut shaker, line + 0.015, 900.0, 0.6, 0.08, 90 + n as u64);
    }
    let media = Memory::with([
        ("kick.wav", close_kick),
        ("snare.wav", close_snare),
        ("overheads.wav", overhead),
        ("shaker.wav", shaker),
    ]);
    let mut drums = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    drums.tracks = vec![
        GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")]),
        GroupTrack::new(TrackId(2), [ClassLabel::new("Snare")]),
        GroupTrack::new(TrackId(3), []),
    ];
    let song = Song {
        editing: Editing::default().apply(&EditingAction::AddEditGroup { group: drums }).unwrap(),
        tracks: Tracks::from_tracks([
            Track::new(TrackId(1), "Kick In"),
            Track::new(TrackId(2), "Snare Top"),
            Track::new(TrackId(3), "Overheads"),
        ]),
        items: Items::from_items([
            audio_item(1, 1, "kick.wav", 9.0),
            audio_item(2, 2, "snare.wav", 9.0),
            audio_item(3, 3, "overheads.wav", 9.0),
        ]),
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
    // What it would do is known before the mics have their lanes.
    let tried = editing::EditQuery::Preview {
        request: Box::new(quantize(16)),
        items: false,
        limit: Some(0),
        moves: None,
    };
    let editing::EditAnswer::Preview(tried) = engine.read(song.clone(), tried).unwrap() else {
        panic!("a preview")
    };
    assert_eq!(tried.report.moved, 14, "{:?}", tried.report);
    let (song, lanes, _) = run(
        &engine,
        &song,
        EditRequest::SetUpLanes {
            group: GROUP,
            reset: false,
        },
    );
    assert_eq!(
        lanes.comping.len(),
        9,
        "each track: a source lane, an edit lane, the edit lane playing"
    );
    let (edited, outcome, quantize_ms) = run(&engine, &song, quantize(16));
    assert_eq!(outcome.report.moved, 14, "every stroke moved: {:?}", outcome.report);
    let worst = guarantees(
        &media,
        &edited,
        &[
            (TrackId(1), kick.iter().map(|k| k.0).collect()),
            (TrackId(2), snare.iter().map(|s| s.0).collect()),
        ],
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
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::Detect {
            group: GROUP,
            span: None,
            classes: Vec::new(),
            all_takes: false,
            settings: editing::DetectPatch::default(),
        },
    );
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::SetUpLanes {
            group: GROUP,
            reset: false,
        },
    );
    let g = group(&song);
    let third = g.events.iter().filter(|e| e.class.0 == "Kick").nth(2).unwrap().clone();
    let (deleted, ..) = run(
        &engine,
        &song,
        EditRequest::Delete {
            group: GROUP,
            ids: vec![third.id.clone()],
        },
    );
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
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::Detect {
            group: GROUP,
            span: None,
            classes: Vec::new(),
            all_takes: false,
            settings: editing::DetectPatch::default(),
        },
    );
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::SetUpLanes {
            group: GROUP,
            reset: false,
        },
    );
    let (edited, ..) = run(&engine, &song, quantize(16));
    let (back, outcome, _) = run(
        &engine,
        &edited,
        EditRequest::Revert {
            group: GROUP,
            place: Where::span(2.5, 4.75),
            hold: true,
            keep_manual: false,
        },
    );
    let g = group(&back);
    for e in &g.events {
        let plays = back.plays(&g, e).unwrap();
        if e.at > 2.6 && e.at < 4.7 {
            assert!((plays - e.at).abs() < 1e-9, "{} plays at {plays}, recorded at {}", e.id.0, e.at);
        }
    }
    assert!(
        outcome.editing.iter().any(|a| matches!(a, EditingAction::AddZone { .. })),
        "held: a protect zone over it"
    );
}

#[test]
fn a_stretch_put_back_from_a_moved_hit_has_that_hit_whole_and_not_the_one_it_ends_at() {
    let (song, _, _, engine) = prepared();
    let (edited, ..) = run(&engine, &song, quantize(16));
    let g = group(&edited);
    let mut hits: Vec<(f64, &editing::Event)> = g.events.iter().map(|e| (plays(&edited, &e.id), e)).collect();
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    // From one that was recorded before its line, to one a while after it.
    let first = hits
        .iter()
        .position(|(plays, e)| *plays > 1.0 && plays - e.at > 0.004)
        .expect("a hit moved later");
    let (from, moved) = hits[first];
    let (to, next) = *hits[first..].iter().find(|(plays, _)| *plays > from + 1.0).expect("one after it");
    let (back, ..) = run(
        &engine,
        &edited,
        EditRequest::Revert {
            group: GROUP,
            place: Where::span(from, to),
            hold: false,
            keep_manual: false,
        },
    );
    let heard = |event: &editing::Event| back.plays_all(&group(&back), event.at, &event.class);
    let once = |heard: Vec<f64>, at: f64| assert!(matches!(heard[..], [one] if (one - at).abs() < 1e-6), "{heard:?}, not {at}");
    once(heard(moved), moved.at);
    once(heard(next), to);
}

#[test]
fn a_revert_keeps_what_a_hand_placed_only_when_asked() {
    let (song, _, _, engine) = prepared();
    let (edited, ..) = run(&engine, &song, quantize(16));
    let chosen = group(&edited).events.iter().find(|e| e.at > 2.6 && e.at < 4.7).unwrap().clone();
    let to = plays(&edited, &chosen.id) + 0.02;
    let placing = EditRequest::Place {
        group: GROUP,
        ids: vec![chosen.id.clone()],
        to: editing::Shift::To { seconds: to },
        snap: false,
    };
    let (placed, ..) = run(&engine, &edited, placing);
    let revert = |keep_manual| EditRequest::Revert {
        group: GROUP,
        place: Where::span(2.5, 4.75),
        hold: false,
        keep_manual,
    };
    let (kept, ..) = run(&engine, &placed, revert(true));
    assert!((plays(&kept, &chosen.id) - to).abs() < 1e-6, "where the hand put it");
    let g = group(&kept);
    let others = g
        .events
        .iter()
        .filter(|e| e.at > 2.6 && e.at < 4.7 && (e.at - chosen.at).abs() > 0.05);
    for e in others {
        assert!((plays(&kept, &e.id) - e.at).abs() < 1e-6, "{} as recorded", e.id.0);
    }
    let (back, ..) = run(&engine, &placed, revert(false));
    assert!((plays(&back, &chosen.id) - chosen.at).abs() < 1e-6, "as recorded");
    assert_eq!(group(&back).event(&chosen.id).unwrap().placed, None, "and forgotten");
}

/// The silences an edit leaves are listed, then filled on every track with
/// no hit moved, or accepted as they are and not listed again.
#[test]
fn gaps_are_filled_or_accepted() {
    let (song, _, _, engine) = prepared();
    let (edited, ..) = run(&engine, &song, quantize(16));
    let g = group(&edited);
    let was: Vec<f64> = g.events.iter().map(|e| plays(&edited, &e.id)).collect();
    // 60 ms of ring taken out of every track, away from any hit.
    let at = was.windows(2).find(|w| w[1] - w[0] > 0.2).map(|w| w[0] + 0.1).expect("a ring");
    let span = editing::Span { from: at, to: at + 0.06 };
    let (gapped, ..) = run(
        &engine,
        &edited,
        EditRequest::RemoveSpan {
            group: GROUP,
            span,
            tracks: Vec::new(),
        },
    );
    let gaps = |song: &Song| {
        let query = editing::EditQuery::Judge {
            group: GROUP,
            place: Where::everywhere(),
            settings: Patch::default(),
            kinds: vec![editing::SpotKind::Gap],
            limit: None,
        };
        let editing::EditAnswer::Judge(judged) = engine.read(song.clone(), query).unwrap() else {
            panic!("judged")
        };
        judged.spots.iter().map(|spot| spot.at).collect::<Vec<_>>()
    };
    let listed = gaps(&gapped);
    assert_eq!(listed.len(), 1, "{listed:?}");

    let (filled, ..) = run(
        &engine,
        &gapped,
        EditRequest::FillGaps {
            group: GROUP,
            place: Where::everywhere(),
        },
    );
    assert_eq!(gaps(&filled), Vec::<f64>::new());
    let cut = cuts(&filled, &g.tracks[0]);
    for t in &g.tracks[1..] {
        assert_eq!(cuts(&filled, t), cut, "every track alike");
    }
    for (e, was) in g.events.iter().zip(&was) {
        assert!((plays(&filled, &e.id) - was).abs() < 1e-6, "{} moved", e.id.0);
    }
    let (elsewhere, ..) = run(
        &engine,
        &gapped,
        EditRequest::FillGaps {
            group: GROUP,
            place: Where::span(at + 1.0, at + 1.5),
        },
    );
    assert_eq!(gaps(&elsewhere), listed, "only where asked");

    let mut kept = gapped;
    let places = vec![editing::Accepted {
        kind: editing::SpotKind::Gap,
        at: listed[0],
    }];
    kept.editing = kept
        .editing
        .apply(&EditingAction::AcceptPlaces {
            id: GROUP,
            places,
            again: false,
        })
        .unwrap();
    assert_eq!(gaps(&kept), Vec::<f64>::new());
}

#[test]
fn detecting_on_every_take_reuses_the_source_ranges() {
    let (song, _, _, engine) = prepared();
    let every = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: true,
        settings: editing::DetectPatch::default(),
    };
    let first = song.after(&engine.edit(song.clone(), every.clone()).unwrap()).unwrap();
    let group = first.group(GROUP).unwrap();
    assert!(!group.events.is_empty());
    assert!(!group.passes.is_empty());
    let empty = EditingEngine::new(Memory::with([]));
    let again = first.after(&empty.edit(first.clone(), every.clone()).unwrap()).unwrap();
    let mut different = first.clone();
    different.items = item::Items::from_items(first.items.all().iter().cloned().map(|mut i| {
        i.offset += 0.1;
        i
    }));
    assert!(empty.edit(different, every).is_err(), "a changed source range requires audio");
    assert_eq!(again.group(GROUP).unwrap(), group);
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
    let (song, _, detect_ms) = run(
        &engine,
        &song,
        EditRequest::Detect {
            group: GROUP,
            span: None,
            classes: Vec::new(),
            all_takes: false,
            settings: editing::DetectPatch::default(),
        },
    );
    // Found where the amp (the signal track) hears each attack.
    let late = AMP as f64 / f64::from(RATE);
    found_within(&song, "Note", &struck.iter().map(|s| s + late).collect::<Vec<_>>(), 0.001);
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::SetUpLanes {
            group: GROUP,
            reset: false,
        },
    );
    let (edited, outcome, quantize_ms) = run(&engine, &song, quantize(8));
    assert_eq!(outcome.report.moved, 14, "{:?}", outcome.report);
    // The amp's attacks on the lines; the DI keeps its lead on the amp.
    let worst = guarantees(&media, &edited, &[(TrackId(2), lines.clone())], &[]);
    let g = group(&edited);
    let render = |t: usize| audio::hear(&media, &edited.edit_items(&g.tracks[t]), (0.0, 9.0)).unwrap().samples;
    let (di, amp) = (render(0), render(1));
    for line in &lines {
        assert_eq!(
            lag(&di, &amp, line - late),
            AMP as i64,
            "the amp is {AMP} samples behind the DI at {line} s"
        );
    }
    eprintln!(
        "pluck: worst landing {:.3} ms (tolerance {:.1}), detect {detect_ms:.1} ms, quantize {quantize_ms:.1} ms",
        worst * 1000.0,
        TOLERANCE * 1000.0
    );
}

// ── each request and read ───────────────────────────────────────────────

/// The kit, detected and set up.
fn prepared() -> (Song, MediaStoreRef, Vec<(f64, f64)>, EditingEngine) {
    let Kit { song, media, kick, .. } = kit();
    let engine = EditingEngine::new(media.clone());
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::Detect {
            group: GROUP,
            span: None,
            classes: Vec::new(),
            all_takes: false,
            settings: editing::DetectPatch::default(),
        },
    );
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::SetUpLanes {
            group: GROUP,
            reset: false,
        },
    );
    (song, media, kick, engine)
}

fn first_kick(song: &Song) -> editing::Event {
    group(song).events.iter().find(|e| e.class.0 == "Kick").unwrap().clone()
}

fn plays(song: &Song, id: &editing::EventId) -> f64 {
    let g = group(song);
    song.plays(&g, g.event(id).unwrap()).unwrap()
}

#[test]
fn an_event_placed_by_hand_snaps_to_the_attack_it_is_near() {
    let (found, _, kick, engine) = prepared();
    // One the detector missed.
    let missed = EditingAction::RemoveEditEvents {
        id: GROUP,
        ids: vec![first_kick(&found).id],
    };
    let song = Song {
        editing: found.editing.apply(&missed).unwrap(),
        ..found.clone()
    };
    let add = |snap| EditRequest::AddSnappedEvent {
        group: GROUP,
        class: ClassLabel::new("Kick"),
        at: kick[0].1 + 0.008,
        now: false,
        snap,
        note: "by hand".into(),
    };
    let at = |outcome: EditOutcome| match &outcome.editing[0] {
        EditingAction::AddEvent { event, .. } => (event.at, event.origin),
        other => panic!("{other:?}"),
    };
    let (snapped, origin) = at(engine.edit(song.clone(), add(true)).unwrap());
    assert!((snapped - kick[0].1).abs() < 0.001, "snapped to {snapped}, struck at {}", kick[0].1);
    assert_eq!(origin, editing::Origin::Manual);
    assert_eq!(at(engine.edit(song.clone(), add(false)).unwrap()).0, kick[0].1 + 0.008);
    let loud = |outcome: EditOutcome| match &outcome.editing[0] {
        EditingAction::AddEvent { event, .. } => event.peak_db,
        other => panic!("{other:?}"),
    };
    let (by_hand, heard) = (loud(engine.edit(song.clone(), add(true)).unwrap()), first_kick(&found).peak_db);
    assert!(
        (by_hand - heard).abs() < 1.5,
        "as loud as the detector hears it: {by_hand}, {heard}"
    );
    // Where one is marked already there is no second.
    let again = engine.edit(found.clone(), add(true));
    assert!(
        matches!(
            again,
            Err(editing::RequestError::Editing(editing::EditingError::EventExists { .. }))
        ),
        "{again:?}"
    );
    // Its marker moved away, the stroke is marked again, under a name of its own.
    let away = EditingAction::MoveEvent {
        id: GROUP,
        event: first_kick(&found).id,
        to: editing::Shift::By { ms: 60.0 },
    };
    let moved = Song {
        editing: found.editing.apply(&away).unwrap(),
        ..found.clone()
    };
    let outcome = engine.edit(moved.clone(), add(true)).unwrap();
    assert!((at(outcome.clone()).0 - kick[0].1).abs() < 0.001);
    moved.after(&outcome).expect("both are kept");
    // A soft stroke 20 ms before a marked one isn't that one again.
    let before = EditRequest::AddSnappedEvent {
        group: GROUP,
        class: ClassLabel::new("Kick"),
        at: kick[0].1 - 0.020,
        now: false,
        snap: true,
        note: String::new(),
    };
    let grace = at(engine.edit(found.clone(), before).unwrap()).0;
    assert!(grace < kick[0].1 - 0.009, "{grace} beside {}", kick[0].1);
}

#[test]
fn an_apply_moves_what_it_targets_and_refuses_what_it_cant_do_without_a_choice() {
    let (song, ..) = prepared();
    let engine = EditingEngine::new(Memory::with([]));
    let kick = first_kick(&song);
    let now = plays(&song, &kick.id);
    let mut decisions = editing::request::Decisions::default();
    decisions.targets.insert(kick.id.clone(), now + 0.010);
    let (moved, ..) = run(
        &engine,
        &song,
        EditRequest::Apply {
            group: GROUP,
            decisions: decisions.clone(),
            list: None,
        },
    );
    assert!((plays(&moved, &kick.id) - (now + 0.010)).abs() < 1e-6);
    // Sent past the next stroke: an order the solve won't choose for you.
    decisions.targets.insert(kick.id.clone(), now + 0.75);
    let refused = engine.edit(
        song,
        EditRequest::Apply {
            group: GROUP,
            decisions,
            list: None,
        },
    );
    assert!(matches!(refused, Err(editing::RequestError::Conflicts { .. })), "{refused:?}");
}

#[test]
fn a_place_moves_events_and_snaps_them_to_a_near_line() {
    let (song, _, kick, engine) = prepared();
    let first = first_kick(&song);
    let (placed, outcome, _) = run(
        &engine,
        &song,
        EditRequest::Place {
            group: GROUP,
            ids: vec![first.id.clone()],
            to: editing::Shift::By { ms: 2.0 },
            snap: true,
        },
    );
    assert!((plays(&placed, &first.id) - kick[0].0).abs() < 1e-6, "snapped onto its line");
    assert!(
        outcome.editing.iter().any(|a| matches!(a, EditingAction::SetPlaced { .. })),
        "the hand's placement kept"
    );
}

#[test]
fn a_fix_by_bar_and_beat_moves_the_event_there() {
    let (song, _, _, engine) = prepared();
    let first = first_kick(&song);
    let now = plays(&song, &first.id);
    // Bar 1 beat 3 is 1 s at 120 in 4/4: the first kick.
    let (fixed, ..) = run(
        &engine,
        &song,
        EditRequest::Fix {
            group: GROUP,
            fixes: vec![editing::request::Fix::Move {
                at: "1.3".into(),
                to: editing::request::FixTo::Ms(5.0),
                class: Some(ClassLabel::new("Kick")),
            }],
        },
    );
    assert!((plays(&fixed, &first.id) - (now + 0.005)).abs() < 1e-6);
    let placed = group(&fixed).event(&first.id).unwrap().placed;
    assert!(
        placed.is_some_and(|at| (at - now - 0.005).abs() < 1e-6),
        "a hand's, as a place is: {placed:?}"
    );
    // One that is no hit goes, and only its marker.
    let (without, ..) = run(
        &engine,
        &song,
        EditRequest::Fix {
            group: GROUP,
            fixes: vec![editing::request::Fix::Remove {
                at: "1.3".into(),
                class: Some(ClassLabel::new("Kick")),
            }],
        },
    );
    assert!(group(&without).event(&first.id).is_none());
    assert_eq!(without.items, song.items, "the sound stays");
    let decided = EditRequest::Apply {
        group: GROUP,
        decisions: editing::request::Decisions {
            remove: vec![first.id.clone()],
            ..Default::default()
        },
        list: None,
    };
    let (decided, ..) = run(&engine, &song, decided);
    assert!(group(&decided).event(&first.id).is_none(), "a decision takes a marker away too");
    let nowhere = engine.edit(
        song,
        EditRequest::Fix {
            group: GROUP,
            fixes: vec![editing::request::Fix::Remove {
                at: "x.y".into(),
                class: None,
            }],
        },
    );
    assert!(matches!(nowhere, Err(editing::RequestError::BadAddress { .. })), "{nowhere:?}");
}

#[test]
fn a_requantize_starts_again_from_the_recording_and_keeps_its_plan() {
    let (song, _, kick, engine) = prepared();
    let (edited, ..) = run(&engine, &song, quantize(16));
    let plan = vec![editing::PlanStep {
        place: Where::everywhere(),
        settings: Patch {
            grid: Some(4),
            target: Some(Target::Grid),
            tolerance_ms: Some(0.5),
            ..Patch::default()
        },
        lock: None,
    }];
    let (again, outcome, _) = run(
        &engine,
        &edited,
        EditRequest::Requantize {
            group: GROUP,
            plan: Some(plan.clone()),
            keep_manual: false,
        },
    );
    assert!(outcome.editing.contains(&EditingAction::SetPlan { id: GROUP, steps: plan }));
    let first = first_kick(&again);
    assert!((plays(&again, &first.id) - kick[0].0).abs() < 0.0015, "on its quarter");
}

#[test]
fn a_stretch_taken_out_leaves_nothing_there_and_fades_its_ends() {
    let (song, _, _, engine) = prepared();
    let (cut, ..) = run(
        &engine,
        &song,
        EditRequest::RemoveSpan {
            group: GROUP,
            span: editing::Span { from: 2.0, to: 2.4 },
            tracks: Vec::new(),
        },
    );
    for t in &group(&cut).tracks {
        let items = cut.edit_items(t);
        assert!(!items.iter().any(|i| i.position < 2.3 && i.end() > 2.1), "track {}", t.track.0);
        let before = items.iter().find(|i| (i.end() - 2.0).abs() < 1e-9).expect("cut at the start");
        assert!((before.fade_out.seconds - 0.002).abs() < 1e-9);
    }
    let outside = engine.edit(
        song,
        EditRequest::RemoveSpan {
            group: GROUP,
            span: editing::Span { from: 2.0, to: 2.4 },
            tracks: vec![TrackId(9)],
        },
    );
    assert!(matches!(
        outside,
        Err(editing::RequestError::Editing(editing::EditingError::NotInGroup { .. }))
    ));
}

#[test]
fn a_leveling_reports_each_class_for_the_envelope_writer() {
    let (mut song, _, _, engine) = prepared();
    let mut g = group(&song);
    for (n, e) in g.events.iter_mut().filter(|e| e.class.0 == "Kick").enumerate() {
        e.peak_db = if n % 2 == 0 { -6.0 } else { -12.0 };
    }
    song.editing = Editing::from_groups([g]);
    let outcome = engine
        .edit(
            song.clone(),
            EditRequest::Level {
                group: GROUP,
                place: Where::everywhere(),
                classes: vec![ClassLabel::new("Kick")],
                consistency: Some(100.0),
                range_db: 6.0,
                whole_song: true,
            },
        )
        .unwrap();
    assert!(
        !outcome.levels.is_empty() && outcome.levels.iter().all(|l| l.track == TrackId(1)),
        "{:?}",
        outcome.levels
    );
    assert!(outcome.levels.iter().any(|step| step.db != 0.0));
    let refused = engine.edit(
        song,
        EditRequest::Level {
            group: GROUP,
            place: Where::everywhere(),
            classes: Vec::new(),
            consistency: Some(150.0),
            range_db: 6.0,
            whole_song: false,
        },
    );
    assert_eq!(refused, Err(editing::RequestError::BadConsistency { percent: 150.0 }));
}

#[test]
fn events_become_notes_on_each_class_s_note_and_a_dead_key_track_gets_its_own() {
    let (song, _, kick, engine) = prepared();
    let outcome = engine
        .edit(
            song.clone(),
            EditRequest::EventsToNotes {
                group: GROUP,
                track: TrackId(4),
                classes: Vec::new(),
            },
        )
        .unwrap();
    let [item::ItemAction::AddItem { item }] = outcome.items.as_slice() else {
        panic!("{:?}", outcome.items)
    };
    let written = midi_item::MidiItem::of(item).expect("a MIDI item");
    assert_eq!((item.track, written.notes.len()), (TrackId(4), 14), "written on the track asked");
    // Written again it is the same item, its notes not twice; the kick's
    // alone leave the snare's and what a hand added.
    let mut once = apply(&song, &outcome);
    let mut by_hand = item.clone();
    by_hand.data = {
        let mut content = written.clone();
        content.notes.insert(midi_item::NoteId(99), midi_item::Note::new(0, 100, 60, 90));
        content
            .notes
            .insert(midi_item::NoteId(98), midi_item::Note::new(12 * 960, 100, 61, 90));
        content.write_into(&item.data)
    };
    once.items = item::Items::from_items(once.items.all().iter().filter(|i| i.id != item.id).cloned().chain([by_hand]));
    for classes in [Vec::new(), vec![ClassLabel::new("Kick")]] {
        let (again, ..) = run(
            &engine,
            &once,
            EditRequest::EventsToNotes {
                group: GROUP,
                track: TrackId(4),
                classes,
            },
        );
        let items: Vec<&item::Item> = again.items.on(TrackId(4)).collect();
        let [now] = items[..] else { panic!("{items:?}") };
        assert_eq!(now.id, item.id);
        assert_eq!(midi_item::MidiItem::of(now).unwrap().notes.len(), 16);
    }
    // Named, then split, and written again: both halves keep the hand's note,
    // the first its name, and no hit is there twice.
    let hand = once.items.on(TrackId(4)).next().unwrap().clone();
    let split = item::ItemAction::SplitItem {
        id: hand.id,
        at: hand.end() / 2.0,
        new_id: item::ItemId(9_000),
    };
    let named = item::ItemAction::SetItemNotes {
        id: hand.id,
        notes: "Kick and snare".into(),
    };
    let mut cut = once.clone();
    cut.items = cut.items.apply(&named).unwrap().apply(&split).unwrap();
    let (again, ..) = run(
        &engine,
        &cut,
        EditRequest::EventsToNotes {
            group: GROUP,
            track: TrackId(4),
            classes: Vec::new(),
        },
    );
    let notes_of = |id| midi_item::MidiItem::of(again.items.get(id).unwrap()).unwrap().notes.len();
    assert_eq!((notes_of(hand.id), notes_of(item::ItemId(9_000))), (15, 2));
    assert_eq!(again.items.get(hand.id).unwrap().notes, "Kick and snare");
    let notes = outcome.notes;
    assert_eq!(notes.len(), 14);
    assert_eq!(notes.iter().filter(|n| n.pitch == 36).count(), 7, "the drums preset's kick note");
    assert_eq!(notes.iter().filter(|n| n.pitch == 38).count(), 7, "and its snare's");
    // A kick key track that heard nothing: its notes made from the mic.
    let mut tracks = group(&song).tracks;
    let mut key = GroupTrack::new(TrackId(4), [ClassLabel::new("Kick")]);
    key.key = true;
    tracks.push(key);
    let keyed = Song {
        editing: song.editing.apply(&EditingAction::SetGroupTracks { id: GROUP, tracks }).unwrap(),
        ..song
    };
    let made = engine
        .edit(
            keyed,
            EditRequest::KeyFromEvents {
                group: GROUP,
                classes: Vec::new(),
            },
        )
        .unwrap()
        .notes;
    assert_eq!(made.len(), kick.len(), "{made:?}");
    assert!(made.iter().all(|n| n.track == TrackId(4) && n.pitch == 36));
}

#[test]
fn ids_are_renewed_from_their_takes() {
    let (song, _, _, engine) = prepared();
    let outcome = engine.edit(song.clone(), EditRequest::RenewIds { group: GROUP }).unwrap();
    let [EditingAction::RenameEvents { renames, .. }] = outcome.editing.as_slice() else {
        panic!("{:?}", outcome.editing)
    };
    assert_eq!(renames.len(), 14);
    assert!(renames.values().all(|id| id.take().is_some()), "each new id ends in its take's tag");
    let renamed = apply(&song, &outcome);
    assert!(
        engine
            .edit(renamed, EditRequest::RenewIds { group: GROUP })
            .unwrap()
            .editing
            .is_empty(),
        "renewing again changes nothing"
    );
}

#[test]
fn a_bench_times_the_pipeline_and_keeps_its_result_only_when_asked() {
    let (song, _, _, engine) = prepared();
    let bench = |keep| EditRequest::Bench {
        group: GROUP,
        from: editing::request::BenchFrom::Events,
        list: None,
        repeat: 2,
        keep,
    };
    let timed = engine.edit(song.clone(), bench(false)).unwrap();
    assert!(timed.items.is_empty());
    assert_eq!(
        timed.report.took_ms.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>(),
        ["quantize 1", "quantize 2", "total"]
    );
    assert!(
        !engine.edit(song, bench(true)).unwrap().items.is_empty(),
        "kept: the quantize's cut"
    );
}

#[test]
fn explain_and_fundamental_hear_the_tracks() {
    let (song, _, _, engine) = prepared();
    let first = first_kick(&song);
    let editing::EditAnswer::Explain(explained) = engine
        .read(
            song.clone(),
            editing::EditQuery::Explain {
                group: GROUP,
                id: Some(first.id.clone()),
                at: None,
                class: None,
                window_ms: None,
                points: Some(40),
            },
        )
        .unwrap()
    else {
        panic!("explain")
    };
    assert_eq!(explained.tracks.len(), 3);
    assert!(explained.tracks.iter().all(|t| t.peaks_db.len() == 40));
    let editing::EditAnswer::Fundamental(fundamental) = engine
        .read(
            song,
            editing::EditQuery::Fundamental {
                group: GROUP,
                class: ClassLabel::new("Kick"),
                key: TrackId(1),
                sources: vec![TrackId(1)],
                band_hz: None,
            },
        )
        .unwrap()
    else {
        panic!("fundamental")
    };
    let hz = fundamental.hz.unwrap();
    assert!(
        (hz - 60.0).abs() <= 1.0,
        "the kick rings at 60 Hz, heard {hz} in the preset's band {:?}",
        fundamental.band_hz
    );
}

/// The planner on a kit with no written part: every stroke planned to its
/// line (none written, so none by a note), and with `apply` the plan cut
/// into the edit lanes as an apply.
#[test]
fn a_plan_is_made_without_a_written_part_and_applied() {
    let (song, _, _, engine) = prepared();
    let plan = |apply| EditRequest::Plan {
        group: GROUP,
        place: Where::everywhere(),
        settings: editing::plan::Settings::default(),
        apply,
    };
    let looked = engine.edit(song.clone(), plan(false)).unwrap();
    let planned = looked.report.plan.clone().expect("the plan is the answer");
    assert_eq!(planned.hits.len(), 14, "every stroke planned");
    assert!(
        planned.hits.iter().all(|h| h.reason != editing::plan::Reason::Midi),
        "no stroke goes to a written note: none is written"
    );
    assert!(looked.items.is_empty(), "a plan alone cuts nothing");
    let (_, applied, _) = run(&engine, &song, plan(true));
    assert!(
        !applied.items.is_empty() && applied.report.plan.is_some(),
        "applied: {:?}",
        applied.report
    );
}

/// A stroke moved later by stretching: it plays where it's sent, the
/// stroke after stays where it played, and the gap is the slice before
/// drawn out (a rate below 1, its attack as it was), where a place fills
/// the same gap with the recording's own audio at speed. Nothing waits.
#[test]
fn a_stroke_stretched_later_lands_with_the_slice_before_drawn_out() {
    let (song, _, _, engine) = prepared();
    // The second kick: the snare before it plays on as it was, so there's a
    // slice before to draw (the first stroke has none: the song's opening
    // takes its shift).
    let kick = group(&song)
        .events
        .iter()
        .filter(|e| e.class.0 == "Kick")
        .nth(1)
        .cloned()
        .expect("a second kick");
    let before = plays(&song, &kick.id);
    let next = group(&song)
        .events
        .iter()
        .filter(|e| plays(&song, &e.id) > before + 0.05)
        .min_by(|a, b| plays(&song, &a.id).total_cmp(&plays(&song, &b.id)))
        .cloned()
        .expect("a stroke after");
    let next_before = plays(&song, &next.id);
    let shift = editing::Shift::By { ms: 8.0 };
    let (stretched, outcome, _) = run(
        &engine,
        &song,
        EditRequest::Stretch {
            group: GROUP,
            id: kick.id.clone(),
            to: shift,
        },
    );
    assert!((plays(&stretched, &kick.id) - (before + 0.008)).abs() < 1e-4, "it lands 8 ms later");
    assert!((plays(&stretched, &next.id) - next_before).abs() < 1e-4, "the stroke after stays");
    let (lo, _) = outcome.report.rates.expect("its pieces' rates");
    assert!((0.5..1.0).contains(&lo), "the slice before drawn out: {lo}");
    let (_, placed, _) = run(
        &engine,
        &song,
        EditRequest::Place {
            group: GROUP,
            ids: vec![kick.id.clone()],
            to: shift,
            snap: false,
        },
    );
    assert_eq!(placed.report.rates.map(|r| r.0), Some(1.0), "a place fills the gap at speed");
    assert!(crate::WAITING.is_empty(), "nothing waits");
    // Sent most of the way to the stroke after: the whole decay before is
    // drawn (from just past the attack before it), never slower than half
    // its speed.
    let far = editing::Shift::By {
        ms: (next_before - before) * 1000.0 - 20.0,
    };
    let (_, long, _) = run(
        &engine,
        &song,
        EditRequest::Stretch {
            group: GROUP,
            id: kick.id.clone(),
            to: far,
        },
    );
    let (lo, _) = long.report.rates.expect("its pieces' rates");
    assert!((0.5..1.0).contains(&lo), "a long move drawn no slower than half speed: {lo}");
}

/// Jobs that ask every job to stop as soon as it starts.
struct StopAtOnce(jobs_fake::BoardJobs);

impl jobs::Jobs for StopAtOnce {
    fn start(&self, label: String, total: u64, cancellable: bool) -> jobs::JobId {
        let id = self.0.start(label, total, cancellable);
        self.0.cancel(id).unwrap();
        id
    }
    fn progress(&self, id: jobs::JobId, done: u64, total: u64) -> Result<(), jobs::JobError> {
        self.0.progress(id, done, total)
    }
    fn finish(&self, id: jobs::JobId) {
        self.0.finish(id);
    }
    fn is_cancelled(&self, id: jobs::JobId) -> bool {
        self.0.is_cancelled(id)
    }
    fn list(&self) -> Vec<jobs::Job> {
        self.0.list()
    }
    fn cancel(&self, id: jobs::JobId) -> Result<(), jobs::JobError> {
        self.0.cancel(id)
    }
}

#[test]
fn a_request_is_a_job_that_finishes_and_one_asked_to_stop_changes_nothing() {
    let (song, media, ..) = prepared();
    let board = std::sync::Arc::new(jobs_fake::BoardJobs::new());
    let engine = EditingEngine::new(media.clone()).with_jobs(board.clone());
    assert!(!engine.edit(song.clone(), quantize(16)).unwrap().items.is_empty());
    assert!(jobs::Jobs::list(&*board).is_empty(), "finished: off the board");
    let stopping = std::sync::Arc::new(StopAtOnce(jobs_fake::BoardJobs::new()));
    let engine = EditingEngine::new(media).with_jobs(stopping.clone());
    assert_eq!(engine.edit(song, quantize(16)), Err(editing::RequestError::Cancelled));
    assert!(jobs::Jobs::list(&*stopping).is_empty(), "a stopped job is off the board too");
}

/// Jobs that ask one to stop once it's `at` steps on.
struct StopLater(jobs_fake::BoardJobs, u64);

impl jobs::Jobs for StopLater {
    fn start(&self, label: String, total: u64, cancellable: bool) -> jobs::JobId {
        self.0.start(label, total, cancellable)
    }
    fn progress(&self, id: jobs::JobId, done: u64, total: u64) -> Result<(), jobs::JobError> {
        self.0.progress(id, done, total)?;
        assert!(done <= total, "{done} of {total}");
        if done == self.1 { self.0.cancel(id) } else { Ok(()) }
    }
    fn finish(&self, id: jobs::JobId) {
        self.0.finish(id);
    }
    fn is_cancelled(&self, id: jobs::JobId) -> bool {
        self.0.is_cancelled(id)
    }
    fn list(&self) -> Vec<jobs::Job> {
        self.0.list()
    }
    fn cancel(&self, id: jobs::JobId) -> Result<(), jobs::JobError> {
        self.0.cancel(id)
    }
}

/// Stopped between two microphones, no drum is said not to have been heard.
#[test]
fn finding_hits_stops_between_two_microphones() {
    let Kit { song, media, .. } = kit();
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let stops_at = |at| {
        let jobs = std::sync::Arc::new(StopLater(jobs_fake::BoardJobs::new(), at));
        EditingEngine::new(media.clone()).with_jobs(jobs).edit(song.clone(), detect.clone())
    };
    for at in [1, 2] {
        assert_eq!(stops_at(at), Err(editing::RequestError::Cancelled), "at {at}");
    }
    assert!(stops_at(u64::MAX).unwrap().report.events > 0);
}

#[test]
fn quantise_reads_the_strokes_once_for_targets_conflicts_and_cuts() {
    let (song, _, _, engine) = prepared();
    let before = crate::cut::STROKE_READS.get();
    let _ = run(&engine, &song, quantize(16));
    assert_eq!(crate::cut::STROKE_READS.get() - before, 1);
}
