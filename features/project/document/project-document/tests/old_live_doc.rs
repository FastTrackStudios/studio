//! Old Studio's shallow host, ported: `6985ad98f
//! crates/studio-core/session/live-doc/tests/sync.rs`, its
//! `a_shallow_host_seeds_a_joiner_and_takes_its_edits`. The other six tests
//! of that file are `apps/studio`'s `tests/old_live_doc.rs`, over the
//! loopback carrier.
//!
//! Why this one is here and not over a carrier: a shallow copy (a song
//! folded at its open, holding no history before it) is made from
//! `loro-project`'s shallow snapshot, which only the document crates reach;
//! the app's tests don't depend on it. What a carrier adds (frames, a
//! version said and answered) is `session-link`'s and is tested there and in
//! the app; the question here is the document's: can a shallow copy answer
//! a newcomer's version and take its edits.
//!
//! What changed in the meaning: old `DocSyncHost` seeded an empty joiner
//! with its shallow snapshot (so the history a shallow copy lacks was never
//! asked of it). Now a newcomer says [`Version::NOTHING`] and the host
//! answers `updates_since`, whatever the host holds; the two copies swap
//! versions by hand here as `session-link`'s `Link` does over a carrier.
//! The song's title is a track's name.

use project::ProjectState;
use project_document::ProjectDocument;
use sync::{SharedDocument, Version};
use track::{Track, TrackAction, TrackId};

const SONG: TrackId = TrackId(1);

fn title(copy: &ProjectDocument) -> Option<String> {
    copy.state().tracks.get(SONG).map(|track| track.name.clone())
}

fn rename(name: &str) -> project::ProjectAction {
    TrackAction::RenameTrack {
        id: SONG,
        name: name.into(),
    }
    .into()
}

#[test]
fn a_shallow_host_seeds_a_joiner_and_takes_its_edits() {
    let mut full = loro_project::LoroProject::new(1);
    full.execute_all(&ProjectState::from_parts([Track::new(SONG, "zero")], []).building_actions())
        .expect("the song");
    for take in ["one", "two", "three"] {
        full.execute_all(&[rename(take)]).expect("a take");
    }
    // The song as it is opened: folded shallow at its latest.
    let host = ProjectDocument::new(2);
    host.import_all(&[full.shallow_snapshot()]);
    assert_eq!(title(&host).as_deref(), Some("three"));

    // A joiner with nothing says so; the host answers with what it lacks.
    let joiner = ProjectDocument::new(3);
    let seed = host
        .updates_since(Version::NOTHING)
        .expect("the empty version")
        .expect("something to seed");
    joiner.receive(vec![seed]).expect("seeded");
    assert_eq!(title(&joiner).as_deref(), Some("three"), "the joiner is seeded");

    joiner.execute_all(&[rename("four")]).expect("an edit");
    let edit = joiner
        .updates_since(SharedDocument::version(&host))
        .expect("the host's version")
        .expect("the joiner is ahead");
    host.receive(vec![edit]).expect("its edit");
    assert_eq!(title(&host).as_deref(), Some("four"), "its edit reaches the host");
}
