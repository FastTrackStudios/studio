//! A copy that reads apart (a window's): `latest` answers at once, with the
//! last read while the reader makes the next; once made, it's the project
//! as a copy reading in place has it, and taken as the copy's own read.

use mixer::MixerAction;
use project::{Latest, ProjectState};
use project_document::ProjectDocument;
use sync::{SharedDocument, Version};
use track::{Track, TrackId};

const VERB: TrackId = TrackId(1);

fn song() -> ProjectState {
    ProjectState::from_parts([Track::new(VERB, "Verb"), Track::new(TrackId(2), "Hall")], [])
}

/// `copy`'s latest, asked until it's of now (the reader is a thread: it's
/// given a few seconds, though it takes microseconds).
fn caught_up(copy: &ProjectDocument) -> Latest {
    let from = std::time::Instant::now();
    loop {
        let latest = copy.latest();
        if latest.current || from.elapsed() > std::time::Duration::from_secs(5) {
            return latest;
        }
        std::thread::yield_now();
    }
}

#[test]
fn a_copy_reading_apart_answers_at_once_and_catches_up_to_a_read_in_place() {
    let elsewhere = ProjectDocument::new(1);
    elsewhere.execute_all(&song().building_actions()).expect("written");
    let window = ProjectDocument::new(2);
    window.read_apart(2);
    let everything = elsewhere.updates_since(Version::NOTHING).expect("a version").expect("something");
    window.receive(vec![everything]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current, "the reader read what arrived");
    assert_eq!(latest.project, elsewhere.state(), "the reader's read is the project");

    // A change from elsewhere: the latest is the last read until the
    // reader has read it, then the change.
    elsewhere.execute_all(&[MixerAction::SetVolume { id: VERB.into(), gain: 0.5 }.into()]).expect("a volume");
    let update = elsewhere.updates_since(SharedDocument::version(&window)).expect("a version").expect("the volume");
    window.receive(vec![update]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current);
    assert_eq!(latest.project.mixer.strip(VERB).gain, 0.5);
    assert_eq!(window.state(), latest.project, "taken as the copy's own read");

    // An edit of its own is read at once (what the rules made of it), and
    // the reader is sent it: the next change from elsewhere reads on it.
    window.execute_all(&[MixerAction::SetVolume { id: VERB.into(), gain: 0.25 }.into()]).expect("a volume");
    assert_eq!(window.latest(), Latest::now(window.state()));
    assert_eq!(window.latest().project.mixer.strip(VERB).gain, 0.25);
    let back = window.updates_since(SharedDocument::version(&elsewhere)).expect("a version").expect("ours");
    elsewhere.receive(vec![back]).expect("taken in");
    elsewhere.execute_all(&[MixerAction::SetMute { id: VERB.into(), muted: true }.into()]).expect("a mute");
    let update = elsewhere.updates_since(SharedDocument::version(&window)).expect("a version").expect("the mute");
    window.receive(vec![update]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current);
    assert_eq!(latest.project, elsewhere.state(), "both edits, read apart");
}
