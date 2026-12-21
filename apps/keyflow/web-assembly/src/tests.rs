//! The made-up charts read, and each has a document that undoes.

use project::{HistoryAction, Project as _, ProjectAction};

#[test]
fn every_made_up_chart_reads_and_has_its_document() {
    let library = super::made_up();
    assert_eq!(library.len(), library_bundle::MADE_UP.len());
    for entry in &library {
        assert!(entry.opened().page().is_ok_and(|page| !page.sections.is_empty()), "{}", entry.title);
        let live = super::live::live(entry).expect("its document");
        let undone = live.project.execute(ProjectAction::History(HistoryAction::Undo));
        assert!(undone.is_err(), "{}: opening isn't a step to undo", entry.title);
    }
}

mod account {
    use drive_access::{DocPath, OrgId};
    use drive_access_fake::FakeDrive;
    use keyflow_drive::Account;
    use keyflow_pages::state::Entry;
    use keyflow_pages::supply::Banner;

    const CHART: &str = "Harbor Lights\n#G 92bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\nEm\n";

    fn org() -> OrgId {
        OrgId("band".to_owned())
    }

    /// An account with two songs on Drive, listed and ready to be read.
    fn account() -> (FakeDrive, Account<FakeDrive>, Vec<Entry>) {
        let drive = FakeDrive::new();
        drive.add_org(org());
        let account = Account::new(drive.clone(), org());
        for title in ["Harbor Lights", "Anchor"] {
            let created = account.create(title, |_| CHART.to_owned(), |_| false).expect("a song");
            drive.put(&org(), &created.held.path, session_text::to_text(&created.held.state));
        }
        let account = Account::new(drive.clone(), org());
        let listed = pollster::block_on(account.songs(|_| {})).expect("listed");
        (drive, account, super::super::library::entries(&listed))
    }

    fn banner() -> Banner {
        Banner { text: "Your songs".to_owned(), offer: None }
    }

    #[test]
    fn home_lists_the_songs_unread_and_opening_one_reads_it() {
        let (_drive, account, entries) = account();
        assert_eq!(entries.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(), ["Anchor", "Harbor Lights"]);
        assert!(entries.iter().all(|entry| entry.unread && entry.text.is_empty() && entry.song.is_none()), "listed, not read");
        let supply = super::super::library::supply(&account, banner());
        let reader = supply.read.expect("it can read a listed song");
        let read = pollster::block_on((reader.0)(&entries[1])).expect("it reads");
        assert!(!read.unread && read.song.is_some());
        assert_eq!(read.from, "Studio/Songs/Harbor Lights/Harbor Lights.session");
        assert!(read.text.contains("Harbor Lights"), "the chart's text: {}", read.text);
        assert!(read.opened().page().is_ok_and(|page| !page.sections.is_empty()), "it engraves");
    }

    #[test]
    fn a_song_that_doesnt_read_is_said_not_opened() {
        let (drive, account, _) = account();
        drive.put(&org(), &DocPath::new("Studio/Songs/Broken/Broken.session").unwrap(), "((");
        let listed = pollster::block_on(account.songs(|_| {})).expect("listed");
        let entries = super::super::library::entries(&listed);
        let broken = entries.iter().find(|entry| entry.title == "Broken").expect("listed all the same");
        let reader = super::super::library::supply(&account, banner()).read.expect("a reader");
        let why = pollster::block_on((reader.0)(broken)).expect_err("it doesn't read");
        assert!(why.contains("doesn't read as a song"), "{why}");
    }

    #[test]
    fn a_new_chart_is_the_next_free_name_among_the_library_and_a_song() {
        let (_drive, account, mut library) = account();
        let supply = super::super::library::supply(&account, banner());
        let place = supply.place.expect("it says where a new chart goes");
        let first = (place.0)(&library).expect("placed");
        assert_eq!((first.title.as_str(), first.from.as_str()), ("Untitled", "Studio/Songs/Untitled/Untitled.session"));
        let song = first.song.as_ref().expect("a song, never `.kf` text alone");
        assert!(session_text::to_text(song).contains("chart-sections"), "the chart is the typed document");
        assert!(first.text.starts_with("Untitled\n"));
        library.push(first);
        let second = (place.0)(&library).expect("placed");
        assert_eq!(second.title, "Untitled 2", "a name taken gets a number");
    }
}

/// The songs `tests/web/keyflow-drive.sh` puts in a throwaway Drive node:
/// `Harbor Lights.session`, and `Harbor Lights.elsewhere.session`, the same
/// song with a track added (a change made elsewhere that doesn't touch the chart).
/// Run by that script with `KEYFLOW_FIXTURE_OUT` set to an empty folder.
#[test]
#[ignore = "writes the browser check's songs: tests/web/keyflow-drive.sh runs it"]
fn write_the_browser_checks_songs_out() {
    let Some(out) = std::env::var_os("KEYFLOW_FIXTURE_OUT") else { return };
    let created = keyflow_drive::Account::new(drive_access_fake::FakeDrive::new(), drive_access::OrgId("fixture".into()))
        .create("Harbor Lights", |_| "Harbor Lights\n#G 92bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\nEm\n".to_owned(), |_| false)
        .expect("a song");
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("the folder");
    std::fs::write(out.join("Harbor Lights.session"), session_text::to_text(&created.held.state)).expect("written");
    let with_a_track = created
        .held
        .state
        .apply_all(&[project::ProjectAction::Track(track::TrackAction::AddTrack { track: track::Track::new(track::TrackId(7), "Keys") })])
        .expect("a track");
    std::fs::write(out.join("Harbor Lights.elsewhere.session"), session_text::to_text(&with_a_track)).expect("written");
}
