//! A passage of drum samples is the same passage in the whole song, on its
//! own, from the middle, round a loop and without the drums' own mics: the
//! same hits, as hard.

use std::path::Path;

use audio_item::AudioItem;
use comping::{CompingAction, Lane, LaneId};
use editing::{ClassLabel, EditGroup, EditGroupId, EditLanes, EditingAction, Event, EventId, GroupTrack, Preset};
use item::{Item, ItemAction, ItemId};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::lanes::{LaneAction, Owner};
use project::{Project as _, ProjectAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

use super::instruments::{add_block, effect_block, left};
use super::render::{render_mix, samples, session, write};
use crate::Engine;

const DRUM: u8 = 38;
const SAMPLES: TrackId = TrackId(10);
const MIC: TrackId = TrackId(11);
/// From a hit to the next: an eighth at 120.
const APART: f64 = 0.25;
const HITS: usize = 80;

/// How hard hit `n` is: every fifth a hard one.
fn hard(n: usize) -> bool {
    n.is_multiple_of(5)
}

/// A drum with three recordings of a soft hit and four of a hard one, each a
/// steady level of its own, louder the harder it is struck; where its spec is.
fn drum(dir: &Path) -> String {
    let mut zones = String::new();
    for (name, low, high, alternates) in [("soft", 0, 63, 3), ("hard", 64, 127, 4)] {
        for n in 0..alternates {
            let level = (low / 8 + 3 * n + 1) as f32 * 0.03;
            write(&dir.join(format!("{name}{n}.wav")), &[level; 4_000]);
            zones += &format!(
                "    {{ file {name}{n}.wav, key_min {DRUM}, key_max {DRUM}, root_key {DRUM}, vel_min {low}, vel_max {high}, articulation Hit, rr_index {n}, rr_mode cycle }}\n"
            );
        }
    }
    let spec = dir.join("library.styx");
    let text = format!("name Drum\narticulations (\n    {{ id Hit, label Hit, kind @OneShot, rr 4 }}\n)\nzones (\n{zones})\n");
    std::fs::write(&spec, text).expect("write the spec");
    spec.display().to_string()
}

/// A session with the drum on a track of its own, following `key`.
fn song(dir: &Path, key: Option<&str>, more: Vec<ProjectAction>) -> Engine {
    let engine = session(dir);
    let track = |id, name: &str| {
        TrackAction::AddTrack {
            track: Track::new(id, name),
        }
        .into()
    };
    let block = signal::Block {
        state: Some(drum(dir)),
        key: key.map(str::to_owned),
        ..effect_block(10, "fts:sampler", "Drum")
    };
    let mut actions: Vec<ProjectAction> = vec![track(SAMPLES, "Samples"), track(MIC, "Mic")];
    // Its own two tones out of the way.
    actions.extend([1, 2].map(|id| ItemAction::RemoveItem { id: ItemId(id) }.into()));
    actions.push(add_block(effect_chains::Owner::Track(SAMPLES), block));
    actions.extend(more);
    engine.project.execute_all(actions).expect("the song");
    engine
}

/// The hits as written notes, in two items, one after the other.
fn written(dir: &Path) -> Engine {
    let half = |id: u64, from: usize| {
        let mut content = MidiItem::new();
        for n in 0..HITS / 2 {
            let velocity = if hard(from + n) { 110 } else { 40 } + (n % 9) as u8;
            content
                .notes
                .insert(NoteId((from + n) as u64), Note::new(n as i64 * Q / 2, Q / 4, DRUM, velocity));
        }
        let item = content.item(ItemId(id), SAMPLES, from as f64 * APART, HITS as f64 / 2.0 * APART);
        ItemAction::AddItem { item }.into()
    };
    song(dir, None, vec![half(100, 0), half(101, HITS / 2)])
}

/// The hits as an edit's, on a mic's recording cut at every one.
fn marked(dir: &Path) -> Engine {
    let recording = dir.join("mic.wav");
    write(&recording, &vec![0.0; (HITS as f64 * APART * 48_000.0) as usize]);
    let (source, edit) = (LaneId(1), LaneId(2));
    let kick = ClassLabel::new("Hit");
    let mut group = EditGroup::new(EditGroupId(7), "Kit", Preset::plain());
    group.note_map.insert(kick.clone(), DRUM);
    let mut mic = GroupTrack::new(MIC, [kick.clone()]);
    mic.lanes = Some(EditLanes { source, edit });
    group.tracks.push(mic);
    let mut actions: Vec<ProjectAction> = [(source, "Recording"), (edit, "Edit")]
        .map(|(id, name)| {
            let lane = Lane::new(id, name);
            let action = CompingAction::AddLane { lane, at: None };
            ProjectAction::Lanes(LaneAction {
                owner: Owner::Track(MIC),
                action,
            })
        })
        .into();
    for n in 0..HITS {
        let at = n as f64 * APART;
        let mut event = Event::new(EventId::new(format!("hit {n}")), kick.clone(), at + 0.01);
        // Louder and louder, so that a part's loudest and softest, which say
        // how hard the rest are struck, aren't the song's.
        event.peak_db = if hard(n) { -6.0 } else { -40.0 } + n as f64 * 0.05 + (n % 9) as f64 * 0.7;
        group.events.push(event);
        for lane in [source, edit] {
            let id = ItemId(1_000 + 2 * n as u64 + u64::from(lane == edit));
            let piece = Item {
                offset: at,
                lane: Some(lane),
                ..AudioItem::new(recording.display().to_string()).item(id, MIC, at, APART)
            };
            actions.push(ItemAction::AddItem { item: piece }.into());
        }
    }
    actions.push(ProjectAction::Editing(EditingAction::AddEditGroup { group }));
    song(dir, Some("hits:7"), actions)
}

/// The master from `from` to `to` seconds as it is exported, one side.
fn exported(engine: &Engine, folder: &Path, name: &str, range: render::Range) -> Vec<f32> {
    let files = render_mix(
        engine,
        render::RenderRequest {
            range,
            naming: render::Naming {
                folder: name.into(),
                pattern: "$project".into(),
            },
            ..render::RenderRequest::default()
        },
    );
    samples(&folder.join(&files[0].path)).into_iter().step_by(2).collect()
}

/// The level in the middle of each hit of `sound`, which begins on one:
/// which recording it was, and how hard.
fn levels(sound: &[f32], first: f64) -> Vec<f32> {
    let apart = (APART * 48_000.0) as usize;
    sound
        .iter()
        .skip((first * 48_000.0) as usize + 2_000)
        .step_by(apart)
        .copied()
        .collect()
}

/// `make`'s song exported whole, a passage of it exported, played from its
/// middle and round a loop. `first`: where its first hit is.
fn the_same_everywhere(make: fn(&Path) -> Engine, first: f64) {
    let dir = tempfile::tempdir().expect("a temp dir");
    let folder = dir.path().join("Song");
    let engine = make(dir.path());
    let whole = exported(&engine, &folder, "Whole", render::Range::default());
    let all = levels(&whole, first);
    assert!(all.len() >= HITS && all[..HITS].iter().all(|level| *level > 0.0), "{all:?}");
    let at = |seconds: f64| (seconds * 48_000.0) as usize;
    for (from, to) in [(8.0, 12.0), (0.0, 3.0), (17.5, 19.0)] {
        let passage = exported(&engine, &folder, &format!("From {from}"), render::Range::Span { from, to });
        assert!(
            passage == whole[at(from)..at(to)],
            "{from} to {to} s: {:?}",
            levels(&passage, first)
        );
    }
    // Played: from the middle, then twice round a loop.
    let transport = |action| engine.transport.execute(action).expect("a transport action");
    transport(TransportAction::SetMetronome { on: false });
    let played = |from: f64, seconds: f64| {
        transport(TransportAction::Seek { seconds: from });
        transport(TransportAction::Play);
        let sound = left(engine.render_wav((seconds * 48_000.0) as u64).expect("sound"));
        transport(TransportAction::Stop);
        levels(&sound, first)
    };
    assert!(
        all[..HITS].windows(2).all(|pair| pair[0] != pair[1]),
        "each as hard as it is: {all:?}"
    );
    let hits = |from: f64, to: f64| &all[(from / APART) as usize..(to / APART) as usize];
    assert_eq!(played(9.0, 4.0), hits(9.0, 13.0), "played from 9 s");
    transport(TransportAction::SetLoopRange { start: 6.0, end: 8.0 });
    transport(TransportAction::SetLooping { on: true });
    let round = played(6.0, 4.0);
    assert_eq!(round[..8], *hits(6.0, 8.0), "once round");
    assert_eq!(round[8..], *hits(6.0, 8.0), "twice");
}

#[test]
fn written_hits_are_the_same_everywhere() {
    the_same_everywhere(written, 0.0);
}

#[test]
fn an_edits_hits_are_the_same_everywhere() {
    the_same_everywhere(marked, 0.01);
}

/// The samples alone: the mic their hits come from isn't heard in them, and
/// says where they are all the same.
#[test]
fn a_stem_of_an_edits_hits_has_them_all() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let engine = marked(dir.path());
    let whole = exported(&engine, &dir.path().join("Song"), "Whole", render::Range::default());
    let stems = render_mix(
        &engine,
        render::RenderRequest {
            source: render::Source::Stems { tracks: [SAMPLES].into() },
            ..render::RenderRequest::default()
        },
    );
    let stem: Vec<f32> = samples(&dir.path().join("Song").join(&stems[0].path))
        .into_iter()
        .step_by(2)
        .collect();
    let span = exported(
        &engine,
        &dir.path().join("Song"),
        "Explicit",
        render::Range::Span { from: 0., to: 20. },
    );
    assert_eq!(levels(&span, 0.01).len(), HITS);
    assert!(whole == span, "the whole export must reach the end of the final edit slice");
    assert_eq!(levels(&stem, 0.01), levels(&whole, 0.01));
}

/// A part written for the sampler takes over from the edit's hits, in all of
/// the song: also in a passage far from it.
#[test]
fn a_passage_far_from_a_written_part_doesnt_go_back_to_the_hits() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let folder = dir.path().join("Song");
    let engine = marked(dir.path());
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, Q / 4, DRUM, 100));
    let item = content.item(ItemId(100), SAMPLES, 18.0, 1.0);
    engine.project.execute(ItemAction::AddItem { item }.into()).expect("a part");
    let whole = exported(&engine, &folder, "Whole", render::Range::default());
    let passage = exported(&engine, &folder, "Passage", render::Range::Span { from: 2.0, to: 4.0 });
    assert!(whole[18 * 48_000..].iter().any(|sample| *sample > 0.0), "the part is heard");
    assert!(
        passage.iter().chain(&whole[..18 * 48_000]).all(|sample| *sample == 0.0),
        "and the hits aren't"
    );
}
