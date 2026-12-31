//! Old Studio's relay between two documents of one song, ported to two
//! copies of the project: `6985ad98f
//! crates/studio-core/session/session-sync/src/relay/tests.rs`, its four
//! document-level tests. The other two (a relay held by the lock, and a
//! hosted set held both ways) need a session host and a carrier, so they're
//! `apps/studio`'s `tests/old_session_sync.rs`.
//!
//! What changed in the meaning: old `relay` kept a song's document and a
//! live set's copy of it in step on one device: `seed` (the whole history
//! in frames, or a shallow song's snapshot), `missing` (what one has that
//! the other lacks, `None` when nothing) and `exchange` (each passed what
//! it lacks). Now every copy is a [`ProjectDocument`] and does those
//! through `sync`'s [`SharedDocument`]: `updates_since(Version::NOTHING)`
//! is the seed, `updates_since(their version)` is `missing`, and
//! `receive` takes it in. Frames of at most 8 MiB were the relay's; here
//! nothing is framed (a carrier's message limit is the session's,
//! `apps/studio`'s `tests/old_live_doc.rs`).
//!
//! The old song was a track with one effect (ReaVerb), and "nothing made
//! twice" counted effects (the #316 regression: two bridges re-adding each
//! other's chains). This crate's tests don't depend on the effects
//! contract, so the song is two tracks and the count is tracks: the track
//! order is a movable list, as an effect chain's order is, so a change
//! taken in twice would show there the same way.
//!
//! `same_lineage`, the check that two documents share a history, is now what a
//! change begins that rests on nothing the song has (`loro_project::Begun`):
//! whoever shares a session asks it of each copy's first change, and refuses
//! another song (`session_link::door`).

use crate::ProjectDocument;
use mixer::MixerAction;
use project::ProjectState;
use sync::{SharedDocument, Version};
use track::{Track, TrackId};

const VERB: TrackId = TrackId(1);

fn song() -> ProjectState {
    ProjectState::from_parts([Track::new(VERB, "Verb"), Track::new(TrackId(2), "Hall")], [])
}

fn volume(copy: &ProjectDocument) -> f64 {
    copy.state().mixer.strip(VERB).gain
}

fn set_volume(copy: &ProjectDocument, gain: f64) {
    copy.execute_all(&[MixerAction::SetVolume { id: VERB.into(), gain }.into()])
        .expect("a volume");
}

/// Old `seed`: a new copy is given everything `from` has.
fn seed(from: &ProjectDocument, into: &ProjectDocument) {
    let everything = from.updates_since(Version::NOTHING).expect("a version").expect("something to seed");
    into.receive(vec![everything]).expect("seeded");
}

/// Old `missing(from, to)`: what `from` has that `to` lacks, or `None`.
fn missing(from: &ProjectDocument, to: &ProjectDocument) -> Option<sync::Update> {
    from.updates_since(SharedDocument::version(to)).expect("a version")
}

/// Old `exchange`: each passed what it lacks. How many moved (0, 1 or 2).
fn exchange(a: &ProjectDocument, b: &ProjectDocument) -> usize {
    let mut moved = 0;
    if let Some(update) = missing(a, b) {
        b.receive(vec![update]).expect("taken in");
        moved += 1;
    }
    if let Some(update) = missing(b, a) {
        a.receive(vec![update]).expect("taken in");
        moved += 1;
    }
    moved
}

/// A song copy with history (built, then louder), and a live copy seeded
/// from it.
fn seeded() -> (ProjectDocument, ProjectDocument) {
    let song_doc = ProjectDocument::new(1);
    song_doc.execute_all(&song().building_actions()).expect("written");
    set_volume(&song_doc, 0.8);
    set_volume(&song_doc, 0.9);
    let live = ProjectDocument::new(2);
    seed(&song_doc, &live);
    (song_doc, live)
}

const NOBODY: [u64; 0] = [];

/// What `copy` says when its first change is looked at by whoever shares the
/// session (`session_link::door`): who began something the song has nothing of.
fn begins_in(song: &ProjectDocument, copy: &ProjectDocument) -> Vec<u64> {
    let everything = |copy: &ProjectDocument| Some(copy.updates_since(Version::NOTHING).expect("a version")?.0);
    let mut home = loro_project::LoroProject::new(90);
    home.import_all(&Vec::from_iter(everything(song))).expect("the song's history");
    everything(copy).map_or(Vec::new(), |change| home.begun().begins(&change).authors)
}

#[test]
fn a_seeded_doc_is_the_song_and_of_its_lineage() {
    let (song_doc, live) = seeded();
    assert_eq!(live.state(), song_doc.state());
    assert!(missing(&song_doc, &live).is_none());
    let apart = ProjectDocument::new(3);
    apart.execute_all(&song().building_actions()).expect("written");
    assert_eq!(apart.state().tracks, song_doc.state().tracks, "the same song, written apart");

    set_volume(&live, 0.2);
    assert_eq!(begins_in(&song_doc, &live), NOBODY, "a copy that went on");
    assert_eq!(begins_in(&live, &song_doc), NOBODY);
    assert_eq!(begins_in(&song_doc, &apart), [3], "another lineage");
    assert_eq!(
        begins_in(&song_doc, &ProjectDocument::new(4)),
        NOBODY,
        "an empty copy begins nothing"
    );
}

/// A song folded shallow at its open (no history before it) seeds a live
/// copy: the same song, with every change the song has, and what either
/// writes after passes across.
#[test]
fn a_shallow_song_seeds_a_live_doc_of_its_lineage() {
    let (song_doc, _) = seeded();
    let mut full = loro_project::LoroProject::new(4);
    full.import_all(&[song_doc.updates_since(Version::NOTHING).expect("a version").expect("the song").0])
        .expect("the song's history");
    let folded = ProjectDocument::new(5);
    folded.import_all(&[full.shallow_snapshot()]);
    assert_eq!(folded.state(), song_doc.state(), "folded shallow");

    let live = ProjectDocument::new(6);
    seed(&folded, &live);
    assert_eq!(live.state(), song_doc.state());
    assert_eq!(
        SharedDocument::version(&live),
        SharedDocument::version(&folded),
        "every change the song has (old: of its lineage)"
    );
    assert!(missing(&folded, &live).is_none());

    set_volume(&live, 0.3);
    let across = missing(&live, &folded).expect("the set is ahead");
    folded.receive(vec![across]).expect("passed across");
    assert_eq!(volume(&folded), 0.3);
}

/// A fresh copy of a seeded copy (a peer joining the set later, its
/// version empty) gets the whole song from it, as a host sends it.
#[test]
fn a_fresh_replica_of_a_seeded_doc_gets_the_whole_song() {
    let (song_doc, live) = seeded();
    let fresh = ProjectDocument::new(7);
    seed(&live, &fresh);
    assert_eq!(fresh.state(), song_doc.state());
    assert_eq!(
        SharedDocument::version(&fresh),
        SharedDocument::version(&song_doc),
        "every change the song has (old: of its lineage)"
    );
}

/// The regression's shape at the document level: edits on either side,
/// passed across many times over, leave one of each track on both.
#[test]
fn edits_passed_back_and_forth_make_nothing_twice() {
    let (song_doc, live) = seeded();
    for round in 0..40_u32 {
        let side = if round % 2 == 0 { &song_doc } else { &live };
        set_volume(side, f64::from(round) / 40.0);
        exchange(&song_doc, &live);
        // Passed again, as a relay woken twice would: nothing moves.
        assert_eq!(exchange(&song_doc, &live), 0);
    }
    assert_eq!(song_doc.state(), live.state());
    assert_eq!(song_doc.state().tracks.all().len(), 2);
    assert_eq!(live.state().tracks.all().len(), 2);
}
