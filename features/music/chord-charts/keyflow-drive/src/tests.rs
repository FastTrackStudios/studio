//! The account's songs over the fake Drive: listed unread, read when opened,
//! made where none is, saved over the version read, and a change made
//! elsewhere never lost.

use chart::ChartAction;
use drive_access::{DocPath, DriveAccess as _, DriveError, OrgId};
use drive_access_fake::FakeDrive;
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

use super::*;

const CHART: &str = "Harbor Lights\n#G 92bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\nEm\n";

fn org() -> OrgId {
    OrgId("band".to_owned())
}

fn drive() -> FakeDrive {
    let drive = FakeDrive::new();
    drive.add_org(org());
    drive
}

fn path(text: &str) -> DocPath {
    DocPath::new(text).expect("a path")
}

/// A song with `CHART` made as the page makes one, and its file put on Drive.
fn put_song(drive: &FakeDrive, title: &str) -> Held {
    let created = new_song(title, |_| CHART.to_owned(), |_| false).expect("a song");
    drive.put(&org(), &created.held.path, session_text::to_text(&created.held.state));
    pollster::block_on(read(drive, &org(), &created.held.path)).expect("it reads")
}

/// `state` with `action` done to its chart, as an edit on the page does it.
fn edited(state: &ProjectState, action: &ChartAction) -> ProjectState {
    let actions = session_chart::edit(state, action).expect("the chart takes it");
    state.apply_all(&actions).expect("the song takes it")
}

fn chord(bar: u32, symbol: &str) -> ChartAction {
    ChartAction::SetChord {
        bar,
        beat: 1,
        chord: symbol.to_owned(),
    }
}

fn chart_text(state: &ProjectState) -> String {
    session_chart::text_of(state, &session_chart::open(state).expect("a chart"))
}

fn stored(drive: &FakeDrive, at: &DocPath) -> ProjectState {
    let bytes = pollster::block_on(drive.read(&org(), at)).expect("it's there");
    session_text::from_text(&String::from_utf8(bytes).expect("text")).expect("it reads")
}

/// A track added: a change to the song that isn't the chart's.
fn with_a_track(state: &ProjectState) -> ProjectState {
    state
        .apply_all(&[ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(7), "Keys"),
        })])
        .expect("a track")
}

#[test]
fn the_songs_are_listed_by_name_from_the_walk_and_none_is_read() {
    let drive = drive();
    put_song(&drive, "Harbor Lights");
    put_song(&drive, "Anchor");
    // A song that can't be read is listed all the same: the list reads nothing.
    drive.put(&org(), &path("Studio/Songs/Broken/Broken.session"), "this is not a session ((");
    // Its Media, and what isn't a song's, are not songs.
    drive.put(&org(), &path("Studio/Songs/Anchor/Media/take.wav"), vec![0_u8; 4]);
    drive.put(&org(), &path("Studio/Songs/Notes.txt"), "hello");
    // A song inside a folder of songs.
    drive.put(&org(), &path("Studio/Songs/Album/Tide/Tide.session"), "x");
    let listed = pollster::block_on(list(&drive, &org(), |_| {})).expect("listed");
    let names: Vec<&str> = listed.iter().map(|song| song.title.as_str()).collect();
    assert_eq!(names, ["Anchor", "Broken", "Harbor Lights", "Tide"]);
    assert!(listed.iter().all(|song| song.hash.is_some()), "each with the version listed");
    assert_eq!(listed[0].path.as_str(), "Studio/Songs/Anchor/Anchor.session");
}

#[test]
fn an_org_with_no_songs_folder_has_no_songs() {
    assert!(pollster::block_on(list(&drive(), &org(), |_| {})).expect("listed").is_empty());
}

#[test]
fn a_song_is_read_when_it_is_opened_with_the_version_it_was_read_at() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    assert_eq!(held.path.as_str(), "Studio/Songs/Harbor Lights/Harbor Lights.session");
    assert_eq!(
        held.hash.as_deref(),
        Some(drive_access_fake::hash_of(&drive_bytes(&drive, &held.path)).as_str())
    );
    assert!(chart_text(&held.state).contains("Harbor Lights"), "the chart is inside it");
}

fn drive_bytes(drive: &FakeDrive, at: &DocPath) -> Vec<u8> {
    pollster::block_on(drive.read(&org(), at)).expect("it's there")
}

#[test]
fn a_song_that_does_not_read_says_why_and_holds_nothing() {
    let drive = drive();
    drive.put(&org(), &path("Studio/Songs/Broken/Broken.session"), "this is not a session ((");
    drive.put(&org(), &path("Studio/Songs/Binary/Binary.session"), vec![0xff_u8, 0xfe, 0x00]);
    let broken = pollster::block_on(read(&drive, &org(), &path("Studio/Songs/Broken/Broken.session")));
    assert!(matches!(broken, Err(ReadError::Unreadable(_))), "{broken:?}");
    assert!(broken.unwrap_err().to_string().starts_with("it doesn't read as a song"));
    let binary = pollster::block_on(read(&drive, &org(), &path("Studio/Songs/Binary/Binary.session")));
    assert_eq!(binary, Err(ReadError::NotText));
    let gone = pollster::block_on(read(&drive, &org(), &path("Studio/Songs/Gone/Gone.session")));
    assert!(matches!(gone, Err(ReadError::Drive(DriveError::NotFound { .. }))), "{gone:?}");
    // What didn't read is as it was: nothing was written.
    assert_eq!(
        drive_bytes(&drive, &path("Studio/Songs/Broken/Broken.session")),
        b"this is not a session (("
    );
}

#[test]
fn a_new_chart_is_a_song_with_its_chart_as_the_typed_document() {
    let created = new_song(
        "Untitled",
        |title| format!("{title}\n#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n"),
        |_| false,
    )
    .expect("a song");
    assert_eq!(created.title, "Untitled");
    assert_eq!(created.held.path.as_str(), "Studio/Songs/Untitled/Untitled.session");
    assert_eq!(created.held.hash, None, "not on Drive yet");
    let text = session_text::to_text(&created.held.state);
    assert!(
        text.contains("chart-sections"),
        "the typed document is stored, not `.kf` text alone:\n{text}"
    );
    assert!(created.held.state.chart.document.is_some());
    // Laid over the song as every chart edit is: its sections are the song's regions.
    assert!(
        !created.held.state.marks.regions().is_empty(),
        "the sections are the song's regions"
    );
}

#[test]
fn a_name_already_taken_gets_a_number_and_an_empty_name_is_refused() {
    let taken = |at: &DocPath| {
        [
            "Studio/Songs/Untitled/Untitled.session",
            "Studio/Songs/Untitled 2/Untitled 2.session",
        ]
        .contains(&at.as_str())
    };
    let created = new_song("Untitled", |title| format!("{title}\n#C 120bpm 4/4\n\nVS 1\nr1\n"), taken).expect("a song");
    assert_eq!(created.title, "Untitled 3");
    assert_eq!(created.held.path.as_str(), "Studio/Songs/Untitled 3/Untitled 3.session");
    assert_eq!(new_song("  ", |_| String::new(), |_| false), Err(SongError::NoName));
    assert_eq!(
        new_song("a/b", |_| String::new(), |_| false),
        Err(SongError::NoName),
        "a name is no path"
    );
}

#[test]
fn a_new_chart_is_written_where_nothing_is_and_never_over_a_song_made_meanwhile() {
    let drive = drive();
    let mut created = new_song("Untitled", |title| format!("{title}\n#C 120bpm 4/4\n\nVS 2\nr1\nr1\n"), |_| false)
        .expect("a song")
        .held;
    // Somebody makes a song of that name first, on another device.
    let theirs = put_song(&drive, "Untitled");
    let mine = created.state.clone();
    let saved = pollster::block_on(save(&drive, &org(), &mut created, &mine)).expect("saved");
    let Saved::Copied { path, title } = saved else {
        panic!("{saved:?}")
    };
    assert_eq!(title, "Untitled (your changes)");
    assert_eq!(created.path, path, "the page now holds the copy");
    assert_eq!(
        chart_text(&stored(&drive, &theirs.path)),
        chart_text(&theirs.state),
        "theirs is as they left it"
    );
    assert_eq!(chart_text(&stored(&drive, &path)), chart_text(&mine), "mine is kept whole");
}

#[test]
fn a_saved_song_is_written_over_the_version_read_and_reads_back_with_the_same_chart() {
    let drive = drive();
    let mut held = put_song(&drive, "Harbor Lights");
    let read_at = held.hash.clone();
    let mine = edited(&held.state, &chord(1, "Am"));
    assert_ne!(chart_text(&mine), chart_text(&held.state), "the edit changed the chart");
    assert_eq!(pollster::block_on(save(&drive, &org(), &mut held, &mine)), Ok(Saved::Written));
    assert_ne!(held.hash, read_at, "the version moved on");
    // Read back: the same song, the same chart.
    let back = pollster::block_on(read(&drive, &org(), &held.path)).expect("it reads");
    assert_eq!(chart_text(&back.state), chart_text(&mine));
    assert_eq!(session_chart::open(&back.state), session_chart::open(&mine));
    assert_eq!(session_text::to_text(&back.state), session_text::to_text(&mine));
    assert_eq!(back.hash, held.hash);
    // Nothing changed since: nothing is written.
    assert_eq!(pollster::block_on(save(&drive, &org(), &mut held, &mine)), Ok(Saved::Unchanged));
}

#[test]
fn a_new_song_saved_is_there_for_the_list_and_for_session() {
    let drive = drive();
    let mut created = new_song("Untitled", |title| format!("{title}\n#C 120bpm 4/4\n\nVS 2\nr1\nr1\n"), |_| false)
        .expect("a song")
        .held;
    let mine = created.state.clone();
    assert_eq!(pollster::block_on(save(&drive, &org(), &mut created, &mine)), Ok(Saved::Written));
    let listed = pollster::block_on(list(&drive, &org(), |_| {})).expect("listed");
    assert_eq!(listed.iter().map(|song| song.title.as_str()).collect::<Vec<_>>(), ["Untitled"]);
    // The file Session reads is the song itself, its chart inside.
    assert_eq!(session_text::to_text(&stored(&drive, &created.path)), session_text::to_text(&mine));
}

#[test]
fn a_change_elsewhere_to_something_else_is_merged_and_neither_is_lost() {
    let drive = drive();
    let mut held = put_song(&drive, "Harbor Lights");
    let base = held.state.clone();
    // Session, elsewhere, adds a track and saves.
    let theirs = with_a_track(&base);
    drive.put(&org(), &held.path, session_text::to_text(&theirs));
    // Here, the chart is edited.
    let mine = edited(&base, &chord(1, "Am"));
    let saved = pollster::block_on(save(&drive, &org(), &mut held, &mine)).expect("saved");
    let Saved::Merged { actions } = saved else { panic!("{saved:?}") };
    assert!(!actions.is_empty(), "their change, for this page's copy to do");
    // Nothing was written over theirs; the page's copy takes their change in and saves again.
    assert_eq!(stored(&drive, &held.path).tracks.len(), base.tracks.len() + 1);
    let merged = mine.apply_all(&actions).expect("theirs on mine");
    assert_eq!(pollster::block_on(save(&drive, &org(), &mut held, &merged)), Ok(Saved::Written));
    let after = stored(&drive, &held.path);
    assert_eq!(after.tracks.len(), base.tracks.len() + 1, "their track is kept");
    assert_eq!(chart_text(&after), chart_text(&mine), "my edit is kept");
}

#[test]
fn a_change_elsewhere_to_the_same_chart_keeps_mine_as_a_second_named_song() {
    let drive = drive();
    let mut held = put_song(&drive, "Harbor Lights");
    let base = held.state.clone();
    let theirs = edited(&base, &chord(1, "F"));
    drive.put(&org(), &held.path, session_text::to_text(&theirs));
    let mine = edited(&base, &chord(1, "Am"));
    let saved = pollster::block_on(save(&drive, &org(), &mut held, &mine)).expect("saved");
    let Saved::Copied { path, title } = saved else {
        panic!("{saved:?}")
    };
    assert_eq!(title, "Harbor Lights (your changes)");
    assert_eq!(
        path.as_str(),
        "Studio/Songs/Harbor Lights (your changes)/Harbor Lights (your changes).session"
    );
    assert_eq!(chart_text(&stored(&drive, &path)), chart_text(&mine));
    let original = path_of("Studio/Songs/Harbor Lights/Harbor Lights.session");
    assert_eq!(chart_text(&stored(&drive, &original)), chart_text(&theirs), "theirs untouched");
    // The page now holds the copy: its next save is the copy's, over its own version.
    assert_eq!(held.path, path);
    let more = edited(&mine, &chord(2, "Em"));
    assert_eq!(pollster::block_on(save(&drive, &org(), &mut held, &more)), Ok(Saved::Written));
    assert_eq!(chart_text(&stored(&drive, &original)), chart_text(&theirs), "still untouched");
    // A second conflict makes a second copy, never overwrites the first.
    let mut again = Held {
        path: original.clone(),
        hash: Some("stale".to_owned()),
        state: base.clone(),
    };
    let saved = pollster::block_on(save(&drive, &org(), &mut again, &edited(&base, &chord(1, "Dm")))).expect("saved");
    let Saved::Copied { title, .. } = saved else { panic!("{saved:?}") };
    assert_eq!(title, "Harbor Lights (your changes 2)");
}

fn path_of(text: &str) -> DocPath {
    path(text)
}

#[test]
fn a_song_changed_elsewhere_in_a_way_that_does_not_read_is_never_written_over() {
    let drive = drive();
    let mut held = put_song(&drive, "Harbor Lights");
    drive.put(&org(), &held.path, "somebody's half-written notes ((");
    let mine = edited(&held.state, &chord(1, "Am"));
    let saved = pollster::block_on(save(&drive, &org(), &mut held, &mine)).expect("saved");
    assert!(matches!(saved, Saved::Copied { .. }), "{saved:?}");
    assert_eq!(
        drive_bytes(&drive, &path("Studio/Songs/Harbor Lights/Harbor Lights.session")),
        b"somebody's half-written notes (("
    );
}

#[test]
fn a_song_deleted_elsewhere_is_written_again_over_nothing() {
    let drive = drive();
    let mut held = put_song(&drive, "Harbor Lights");
    drive.remove(&org(), &held.path);
    let mine = edited(&held.state, &chord(1, "Am"));
    assert_eq!(pollster::block_on(save(&drive, &org(), &mut held, &mine)), Ok(Saved::Written));
    assert_eq!(chart_text(&stored(&drive, &held.path)), chart_text(&mine));
}

#[test]
fn a_song_that_is_not_ours_to_change_is_refused_and_held_as_it_was() {
    // An org this account isn't in: Drive denies the write.
    let drive = drive();
    let mut held = put_song(&drive, "Harbor Lights");
    let before = held.clone();
    let mine = edited(&held.state, &chord(1, "Am"));
    let other = OrgId("someone-else".to_owned());
    let saved = pollster::block_on(save(&drive, &other, &mut held, &mine));
    assert_eq!(saved, Err(DriveError::Denied));
    assert_eq!(held, before, "nothing is held of a write that didn't happen");
    assert_eq!(
        chart_text(&stored(&drive, &held.path)),
        chart_text(&before.state),
        "nothing was written"
    );
}

#[test]
fn what_is_not_theirs_to_merge_is_told_by_the_change_it_leaves() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let base = held.state.clone();
    let theirs_text = session_text::to_text(&with_a_track(&base));
    // Different things: merged, and theirs comes out as their song.
    let (song, actions) = merge(&base, &edited(&base, &chord(1, "Am")), &theirs_text).expect("they don't overlap");
    assert_eq!(song.tracks.len(), base.tracks.len() + 1);
    assert!(!actions.is_empty());
    // The same field: the later would win in one order and the earlier in the other.
    let same = session_text::to_text(&edited(&base, &chord(1, "F")));
    assert!(merge(&base, &edited(&base, &chord(1, "Am")), &same).is_none());
    // Theirs doesn't read.
    assert!(merge(&base, &base, "((").is_none());
    // The very same change on both sides is nothing to lose.
    assert!(merge(&base, &edited(&base, &chord(1, "F")), &same).is_some());
}

fn account(drive: &FakeDrive) -> Account<FakeDrive> {
    Account::new(drive.clone(), org())
}

#[test]
fn the_account_holds_the_version_of_each_song_it_opened_and_writes_over_it() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let account = account(&drive);
    let song = pollster::block_on(account.open(&held.path)).expect("it opens");
    let mine = edited(&song, &chord(1, "Am"));
    let saved = pollster::block_on(account.write(&held.path, mine.clone(), &mut |_, _| None));
    assert_eq!(saved, Ok(Saved::Written));
    assert_eq!(chart_text(&stored(&drive, &held.path)), chart_text(&mine));
    // A song it never opened is not its to write.
    let other = path("Studio/Songs/Other/Other.session");
    assert!(matches!(
        pollster::block_on(account.write(&other, mine, &mut |_, _| None)),
        Err(DriveError::Unexpected { .. })
    ));
}

#[test]
fn the_account_merges_a_change_made_elsewhere_through_the_pages_copy_and_writes_both() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let account = account(&drive);
    let song = pollster::block_on(account.open(&held.path)).expect("it opens");
    drive.put(&org(), &held.path, session_text::to_text(&with_a_track(&song)));
    let mine = edited(&song, &chord(1, "Am"));
    let page = std::cell::RefCell::new(mine.clone());
    let mut done = 0;
    let saved = pollster::block_on(account.write(&held.path, mine.clone(), &mut |actions, _| {
        done += 1;
        // The page's copy does theirs, and is then what's written.
        let next = page.borrow().apply_all(&actions).ok()?;
        *page.borrow_mut() = next.clone();
        Some(next)
    }));
    assert_eq!(saved, Ok(Saved::Merged { actions: Vec::new() }), "one save, merged in");
    assert_eq!(done, 1);
    let after = stored(&drive, &held.path);
    assert_eq!(after.tracks.len(), song.tracks.len() + 1, "their change is kept");
    assert_eq!(chart_text(&after), chart_text(&mine), "mine is kept");
}

#[test]
fn a_merge_the_page_cannot_do_keeps_its_version_as_a_copy_and_holds_that_from_then_on() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let account = account(&drive);
    let song = pollster::block_on(account.open(&held.path)).expect("it opens");
    drive.put(&org(), &held.path, session_text::to_text(&with_a_track(&song)));
    let mine = edited(&song, &chord(1, "Am"));
    let saved = pollster::block_on(account.write(&held.path, mine.clone(), &mut |_, _| None)).expect("saved");
    let Saved::Copied { path: copy, .. } = saved else {
        panic!("{saved:?}")
    };
    assert_eq!(chart_text(&stored(&drive, &copy)), chart_text(&mine));
    assert_eq!(
        stored(&drive, &held.path).tracks.len(),
        song.tracks.len() + 1,
        "theirs is as they left it"
    );
    // The page's next edit is the copy's.
    let more = edited(&mine, &chord(2, "Em"));
    assert_eq!(
        pollster::block_on(account.write(&copy, more.clone(), &mut |_, _| None)),
        Ok(Saved::Written)
    );
    assert!(
        pollster::block_on(account.write(&held.path, more, &mut |_, _| None)).is_err(),
        "the original is no longer held"
    );
}

#[test]
fn a_song_it_may_not_change_stays_as_it_was_and_the_edit_stays_with_the_page() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    // Opened through an account of an org this person isn't in: reads are by another route here.
    let account = Account::new(drive.clone(), OrgId("someone-else".to_owned()));
    let created = account
        .create("Untitled", |title| format!("{title}\n#C 120bpm 4/4\n\nVS 1\nr1\n"), |_| false)
        .expect("made");
    let saved = pollster::block_on(account.write(&created.held.path, created.held.state.clone(), &mut |_, _| None));
    assert_eq!(saved, Err(DriveError::Denied));
    // Still held: the next try writes over the same (not yet written) version.
    assert_eq!(
        pollster::block_on(account.write(&created.held.path, created.held.state, &mut |_, _| None)),
        Err(DriveError::Denied)
    );
    assert_eq!(chart_text(&stored(&drive, &held.path)), chart_text(&held.state));
}

#[test]
fn a_change_made_while_a_song_is_being_read_is_a_conflict_not_written_over() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let theirs = with_a_track(&held.state);
    let (elsewhere, at, text) = (drive.clone(), held.path.clone(), session_text::to_text(&theirs));
    drive.after_next_read(move || elsewhere.put(&org(), &at, text));
    let account = account(&drive);
    let song = pollster::block_on(account.open(&held.path)).expect("it opens");
    assert_eq!(song.tracks.len(), held.state.tracks.len(), "read before their change");
    let mine = edited(&song, &chord(1, "Am"));
    let page = mine.clone();
    let saved = pollster::block_on(account.write(&held.path, mine, &mut |actions, _| page.apply_all(&actions).ok()));
    assert_eq!(saved, Ok(Saved::Merged { actions: Vec::new() }));
    assert_eq!(stored(&drive, &held.path).tracks.len(), theirs.tracks.len(), "their track is kept");
}

/// Read again as this page's own write lands: what comes is from before it.
#[test]
fn a_song_read_again_too_late_undoes_nothing() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let account = account(&drive);
    let song = pollster::block_on(account.open(&held.path)).expect("it opens");
    let mine = edited(&song, &chord(1, "Am"));
    let (writer, at, written) = (account.clone(), held.path.clone(), mine.clone());
    drive.after_next_read(move || {
        let saved = pollster::block_on(writer.write(&at, written, &mut |_, _| None));
        assert_eq!(saved, Ok(Saved::Written));
    });
    let looked = pollster::block_on(account.look(&held.path, &mine, &|_| false, &mut |_, _| panic!("nothing is news")));
    assert_eq!(looked.ok(), Some(crate::Looked::Nothing));
    assert_eq!(account.base(&held.path).map(|base| chart_text(&base)), Some(chart_text(&mine)));
}

#[test]
fn a_song_changed_elsewhere_at_every_try_ends_as_a_copy() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let account = account(&drive);
    let song = pollster::block_on(account.open(&held.path)).expect("it opens");
    let mine = edited(&song, &chord(1, "Am"));
    let (mut page, mut theirs, mut tries) = (mine.clone(), with_a_track(&song), 0_u64);
    drive.put(&org(), &held.path, session_text::to_text(&theirs));
    let saved = pollster::block_on(account.write(&held.path, mine.clone(), &mut |actions, _| {
        tries += 1;
        assert!(tries < 50, "it gives up");
        page = page.apply_all(&actions).ok()?;
        // Somebody saves again before this one's write.
        theirs = theirs
            .apply_all(&[ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(100 + tries), "More"),
            })])
            .ok()?;
        drive.put(&org(), &held.path, session_text::to_text(&theirs));
        Some(page.clone())
    }))
    .expect("saved");
    let Saved::Copied { path: copy, .. } = saved else {
        panic!("{saved:?}")
    };
    assert_eq!(chart_text(&stored(&drive, &copy)), chart_text(&mine));
}

#[test]
fn only_the_latest_change_writes_and_one_write_runs_at_a_time() {
    let song = |text: &'static str| Some(("a".to_owned(), text));
    let debounce: Debounce<&str> = Debounce::default();
    let first = debounce.changed("a", "1");
    let second = debounce.changed("a", "12");
    assert!(!debounce.due(first), "a later change moved the wait");
    assert!(debounce.due(second));
    assert_eq!(debounce.begin(), song("12"));
    assert!(debounce.writing("a"));
    // Typing on while it writes: the write that runs takes it when it ends.
    let third = debounce.changed("a", "123");
    assert!(debounce.due(third));
    assert_eq!(debounce.begin(), None, "one at a time");
    assert!(!debounce.settled());
    assert_eq!(debounce.done(), song("123"));
    assert_eq!(debounce.done(), None, "that one over: nothing waits");
    assert!(debounce.settled() && !debounce.writing("a"));
    assert_eq!(debounce.begin(), None);
    debounce.changed("a", "1234");
    assert_eq!(debounce.begin(), song("1234"), "free to write again");
}

#[test]
fn a_change_to_another_song_never_takes_the_place_of_one_that_waits() {
    let debounce: Debounce<&str> = Debounce::default();
    debounce.changed("a", "A");
    let last = debounce.changed("b", "B");
    assert!(debounce.due(last));
    assert_eq!(debounce.waiting("a"), Some("A"));
    assert_eq!(debounce.begin(), Some(("a".to_owned(), "A")));
    assert!(!debounce.settled(), "b still waits: not saved yet");
    assert_eq!(debounce.done(), Some(("b".to_owned(), "B")));
    assert_eq!(debounce.done(), None);
}

#[test]
fn a_write_that_failed_waits_again_unless_the_song_changed_since() {
    let debounce: Debounce<&str> = Debounce::default();
    debounce.changed("a", "old");
    debounce.begin();
    debounce.failed();
    assert_eq!(debounce.waiting("a"), Some("old"));
    debounce.begin();
    debounce.changed("a", "new");
    debounce.failed();
    assert_eq!(debounce.begin(), Some(("a".to_owned(), "new")));
    assert_eq!(debounce.done(), None, "the old one is not written after it");
    // Kept as a copy from here on: what waits goes there.
    debounce.changed("a", "newer");
    debounce.moved("a", "a copy");
    assert_eq!(debounce.waiting("a"), None);
    assert_eq!(debounce.waiting("a copy"), Some("newer"));
}

#[test]
fn a_refused_write_stays_the_latest_and_waits_for_nothing() {
    let debounce = Debounce::default();
    debounce.changed("a", "refused");
    debounce.changed("b", "b");
    assert_eq!(debounce.begin(), Some(("a".to_owned(), "refused")));
    assert_eq!(debounce.refuse(), Some(("b".to_owned(), "b")), "the next goes on");
    assert_eq!(debounce.done(), None);
    assert!(debounce.settled() && !debounce.writing("a"));
    assert_eq!(debounce.latest("a"), Some("refused"), "it is there still");
    // Changed again, it's written again; and refused for good, let go of.
    debounce.changed("a", "newer");
    assert_eq!(debounce.begin(), Some(("a".to_owned(), "newer")));
    assert_eq!(debounce.refuse(), None);
    debounce.forget_refused();
    assert_eq!(debounce.latest("a"), None);
}

// ---- a chart brought in from a file is kept as written ----

const FIXTURES: [(&str, &str); 4] = [
    (
        "harbor-lights",
        include_str!("../../../keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf"),
    ),
    (
        "paper-boats",
        include_str!("../../../keyflow/keyflow-lang/fixtures/charts/paper-boats.kf"),
    ),
    (
        "steady-ground",
        include_str!("../../../keyflow/keyflow-lang/fixtures/charts/steady-ground.kf"),
    ),
    (
        "two-roads",
        include_str!("../../../keyflow/keyflow-lang/fixtures/charts/two-roads.kf"),
    ),
];

#[test]
fn a_kf_made_a_song_engraves_as_the_file_does() {
    for (name, text) in FIXTURES {
        let made = new_song(name, |_| text.to_owned(), |_| false).expect("a song");
        let changes = what_changed(text, &made.held.state, name);
        assert!(changes.lost.is_empty(), "{name}: {:?}", changes.lost);
        // The song plays at the chart's tempo, not the default.
        let wrote = chart_editing::page_of(text, &made.held.state.tempo, name).expect("the file reads");
        assert_eq!(made.held.state.tempo.bpm, wrote.tempo.expect("a tempo"), "{name}");
    }
}

#[test]
fn what_the_typed_document_writes_differently_is_a_note_and_the_music_is_the_same() {
    let text = "Notes\n#C 100bpm 4/4\n\nVS 4\n; a comment of the author's\nC G Am F\n";
    let made = new_song("Notes", |_| text.to_owned(), |_| false).expect("a song");
    let changes = what_changed(text, &made.held.state, "Notes");
    // Its one-bar-a-line form is said; the comment is kept; nothing is lost.
    assert_eq!(changes.notes.len(), 1, "{changes:?}");
    assert!(changes.lost.is_empty(), "{changes:?}");
    // A chart already in the typed document's form changes nothing.
    let plain = "Plain\n#C 100bpm 4/4\n\nVS 2\nC\nG\n";
    let made = new_song("Plain", |_| plain.to_owned(), |_| false).expect("a song");
    assert_eq!(what_changed(plain, &made.held.state, "Plain"), Changes::default());
}

#[test]
fn a_recording_beside_the_song_is_signed_by_the_hash_its_folder_lists() {
    let drive = drive();
    let held = put_song(&drive, "Harbor Lights");
    let take = path("Studio/Songs/Harbor Lights/Media/take.mp3");
    drive.put(&org(), &take, vec![1_u8, 2, 3, 4]);
    let account = Account::new(drive.clone(), org());
    let url = pollster::block_on(account.media_url(&take)).expect("signed");
    assert!(
        url.ends_with(&drive_access_fake::hash_of(&[1, 2, 3, 4])),
        "the file's own hash: {url}"
    );
    // A file that isn't there, a folder, and no folder at all are not recordings.
    let missing = pollster::block_on(account.media_url(&path("Studio/Songs/Harbor Lights/Media/gone.mp3")));
    assert!(matches!(missing, Err(DriveError::NotFound { .. })), "{missing:?}");
    let folder = pollster::block_on(account.media_url(&path("Studio/Songs/Harbor Lights/Media")));
    assert!(matches!(folder, Err(DriveError::NotFound { .. })), "{folder:?}");
    drop(held);
}

mod marks {
    use annotations::{Anchor, AnnotationAction, Annotations, Colour, Kind, Mark, Point};

    use super::*;

    fn drawn(on: &Annotations, id: u64) -> Annotations {
        let kind = Kind::Ink {
            points: vec![Point { across: 0.5, down: 0.0 }],
        };
        let mark = Mark {
            id,
            on: Anchor {
                section: "Verse".into(),
                bar: 1,
            },
            colour: Colour::Red,
            kind,
        };
        on.apply(&AnnotationAction::Draw { mark }).expect("drawn").annotations
    }

    #[test]
    fn a_persons_marks_are_beside_the_song_and_two_devices_come_together() {
        let drive = drive();
        let song = put_song(&drive, "Harbor Lights").path;
        let (phone, tablet) = (Account::new(drive.clone(), org()), Account::new(drive.clone(), org()));
        let keep =
            |on: &Account<FakeDrive>, who: &str, mine: &Annotations| pollster::block_on(on.keep_marks(&song, who, mine)).expect("kept");
        let none = Annotations::default();
        assert_eq!(keep(&phone, "ann", &none), none);
        let file = marks_path(&song, "ann").expect("a place");
        assert_eq!(file.as_str(), "Studio/Songs/Harbor Lights/Harbor Lights.ann.annotations.json");
        assert!(
            matches!(pollster::block_on(drive.read(&org(), &file)), Err(DriveError::NotFound { .. })),
            "nothing marked: no file"
        );
        keep(&phone, "ann", &drawn(&none, 1));
        assert_eq!(keep(&tablet, "ann", &drawn(&none, 2)).marks().len(), 2);
        assert_eq!(keep(&phone, "ann", &none).marks().len(), 2, "the phone reads the tablet's");
        assert_eq!(keep(&phone, "ben", &none), none, "nobody else's");
        // The song is as it was, and still the only one listed.
        let listed = pollster::block_on(list(&drive, &org(), |_| {})).expect("listed");
        assert_eq!(listed.len(), 1);
    }

    #[test]
    fn a_file_that_isnt_marks_is_never_written_over() {
        let drive = drive();
        let song = put_song(&drive, "Harbor Lights").path;
        let file = marks_path(&song, "ann").expect("a place");
        drive.put(&org(), &file, "not marks".to_owned());
        let account = Account::new(drive.clone(), org());
        assert!(pollster::block_on(account.keep_marks(&song, "ann", &drawn(&Annotations::default(), 1))).is_err());
        assert_eq!(pollster::block_on(drive.read(&org(), &file)).expect("there"), b"not marks");
    }
}
